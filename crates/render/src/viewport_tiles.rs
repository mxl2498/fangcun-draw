//! Device-pixel tiles shared by successive views of an immutable page.

use super::{blur_margin, page_bounds_in, page_reach_in, render_memory, render_page_whole_layers};
use super::{Document, PageId, Pixmap, ProgressivePage, RenderOptions};
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tiny_skia::IntRect;

const SIDE: i64 = 256;
const KEPT_TILES: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
struct TileKey {
    origin: [i64; 2],
    zoom: u64,
    margin: u32,
    flags: [bool; 9],
}

#[derive(Default)]
pub(super) struct TileCache(Mutex<VecDeque<(TileKey, Arc<Pixmap>)>>);

impl TileCache {
    fn get(&self, key: TileKey) -> Option<Arc<Pixmap>> {
        let mut tiles = self.0.lock().ok()?;
        let index = tiles.iter().position(|(other, _)| *other == key)?;
        let entry = tiles.remove(index)?;
        let pixels = Arc::clone(&entry.1);
        tiles.push_back(entry);
        Some(pixels)
    }

    fn keep(&self, key: TileKey, pixels: &Arc<Pixmap>) {
        if let Ok(mut tiles) = self.0.lock() {
            if tiles.iter().any(|(other, _)| *other == key) {
                return;
            }
            if tiles.len() == KEPT_TILES {
                tiles.pop_front();
            }
            tiles.push_back((key, Arc::clone(pixels)));
        }
    }
}

/// Render the visible surface on a page-aligned device grid. Publish each
/// completed row of tiles before starting the next. Callers snap the page
/// origin to the physical pixel grid and use the same mapping for later views.
/// Return `None` when the scene needs a whole surface or the job is cancelled.
pub fn render_page_viewport_tiles(
    doc: &Document,
    page: PageId,
    opts: &RenderOptions,
    cancel: &AtomicBool,
    band: &dyn Fn(u32, &Pixmap),
    prepared: &ProgressivePage,
) -> Option<Pixmap> {
    let view = opts.view;
    let cancelled = || cancel.load(Ordering::Relaxed);
    if cancelled()
        || !prepared.matches(doc, page)
        || opts.preview.is_some()
        || opts.focus.is_some()
        || opts.width == 0
        || opts.height == 0
        || u64::from(opts.width) * u64::from(opts.height) > 8 * 1024 * 1024
        || view.stretch_y != 1.0
        || !view.zoom.is_finite()
        || view.zoom <= 0.0
        || [view.origin_x, view.origin_y].into_iter().any(|origin| {
            !origin.is_finite() || origin.abs() >= 16_000_000.0 || origin.fract() != 0.0
        })
    {
        return None;
    }
    let layers = doc.layers_drawn_for_page(page).ok()?;
    let (lens, blur) = *prepared.reach.get_or_init(|| page_reach_in(doc, &layers));
    let margin = blur_margin(blur, view.zoom);
    if lens || margin > 128 || cancelled() {
        return None;
    }
    let bounds = prepared
        .bounds
        .get_or_init(|| page_bounds_in(&layers, &doc.symbols));
    let tile_side = SIDE as u32 + 2 * margin;
    let bytes = render_memory::surface_bytes(opts.width, opts.height)?
        .checked_add(render_memory::surface_bytes(tile_side, tile_side)?)?
        .checked_add(render_memory::surface_bytes(
            opts.width,
            opts.height.min(SIDE as u32),
        )?)?;
    let _memory = render_memory::reserve(bytes)?;
    let mut output = render_memory::pixmap(opts.width, opts.height)?;
    let left = -(view.origin_x as i64);
    let top = -(view.origin_y as i64);
    let right = left + i64::from(opts.width);
    let bottom = top + i64::from(opts.height);
    let flags = [
        opts.wireframe,
        opts.simulate_overprints,
        opts.complex_effects,
        opts.anti_alias,
        opts.draft,
        opts.paper,
        opts.smooth_bitmaps,
        super::fine_resampling(),
        super::sharpen_reduced(),
    ];
    let core = IntRect::from_xywh(margin as i32, margin as i32, SIDE as u32, SIDE as u32)?;
    let stride = opts.width as usize * 4;
    let tile_stride = SIDE as usize * 4;
    for y in (top.div_euclid(SIDE) * SIDE..bottom).step_by(SIDE as usize) {
        let from_y = y.max(top);
        let to_y = (y + SIDE).min(bottom);
        for x in (left.div_euclid(SIDE) * SIDE..right).step_by(SIDE as usize) {
            if cancelled() {
                return None;
            }
            let key = TileKey {
                origin: [x, y],
                zoom: view.zoom.to_bits(),
                margin,
                flags,
            };
            let pixels = if let Some(kept) = prepared.tiles.get(key) {
                kept
            } else {
                let mut tile = opts.clone();
                tile.width = tile_side;
                tile.height = tile_side;
                tile.view.origin_x = f64::from(margin) - x as f64;
                tile.view.origin_y = f64::from(margin) - y as f64;
                let surface = render_page_whole_layers(
                    doc,
                    page,
                    &tile,
                    Some(cancel),
                    Some(bounds),
                    Some(&layers),
                )?;
                if cancelled() {
                    return None;
                }
                let pixels = Arc::new(surface.clone_rect(core)?);
                prepared.tiles.keep(key, &pixels);
                pixels
            };
            let from_x = x.max(left);
            let bytes = ((x + SIDE).min(right) - from_x) as usize * 4;
            for row in from_y..to_y {
                let src = (row - y) as usize * tile_stride + (from_x - x) as usize * 4;
                let dst = (row - top) as usize * stride + (from_x - left) as usize * 4;
                output
                    .data_mut()
                    .get_mut(dst..dst + bytes)?
                    .copy_from_slice(pixels.data().get(src..src + bytes)?);
            }
        }
        if cancelled() {
            return None;
        }
        let row = (from_y - top) as u32;
        let clip = IntRect::from_xywh(0, row as i32, opts.width, (to_y - from_y) as u32)?;
        band(row, &output.clone_rect(clip)?);
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ViewTransform;
    use tracedraw_core::{
        geometry::{Rect, Size},
        Color, Fill, Shape, ShapeId, ShapeKind,
    };

    #[test]
    fn a_cold_tiled_view_publishes_rows_and_preserves_rgba_in_a_pan() {
        let mut doc = Document::new("tiles", Size::new(500.0, 300.0));
        let page = doc.pages[0].id;
        let layer = doc.pages[0].layers[0].id;
        let mut shape = Shape::new(
            ShapeId(11),
            ShapeKind::Rect {
                rect: Rect::new(15.0, 40.0, 240.0, 285.0),
                radius: 12.0,
                corners: None,
            },
        );
        shape.fill = Fill::Solid(Color::rgb8(20, 60, 240));
        doc.layer_mut(layer).expect("layer").shapes.push(shape);
        let doc = Arc::new(doc);
        let prepared = ProgressivePage::new(Arc::clone(&doc), page);
        let cancel = AtomicBool::new(false);
        let mut opts = RenderOptions {
            width: 389,
            height: 311,
            view: ViewTransform {
                zoom: 1.75,
                origin_x: 23.0,
                origin_y: 501.0,
                stretch_y: 1.0,
            },
            ..Default::default()
        };
        let collected = std::cell::RefCell::new(Vec::new());
        let first = render_page_viewport_tiles(
            &doc,
            page,
            &opts,
            &cancel,
            &|y, pixels| {
                collected.borrow_mut().push((y, pixels.height()));
            },
            &prepared,
        )
        .expect("cold tiles");
        let repeat = render_page_viewport_tiles(&doc, page, &opts, &cancel, &|_, _| {}, &prepared)
            .expect("cached tiles");
        let rows = collected.into_inner();
        assert_eq!(first.data(), repeat.data());
        assert!(rows.len() > 1);
        assert_eq!(rows.iter().map(|(_, h)| h).sum::<u32>(), opts.height);
        opts.view.origin_x -= 139.0;
        let moved = render_page_viewport_tiles(&doc, page, &opts, &cancel, &|_, _| {}, &prepared)
            .expect("panned tiles");
        for (early, later) in first
            .data()
            .chunks_exact(389 * 4)
            .zip(moved.data().chunks_exact(389 * 4))
        {
            assert_eq!(&early[139 * 4..], &later[..250 * 4]);
        }
    }
}
