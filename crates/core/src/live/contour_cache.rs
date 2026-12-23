use super::{evaluate_now_with_contour, Effect, Evaluated, Shape, ShapeKind};
use crate::geometry::{BezPath, PathEl};
use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const MAX_CONTOURS: usize = 4096;
const PATH_BUDGET: usize = 16 << 20;

type Paths = Arc<[BezPath]>;

#[derive(Default)]
struct Slot {
    inside: Mutex<Option<Paths>>,
    outside: Mutex<Option<Paths>>,
    over_budget: AtomicBool,
}

/// Exact local contour paths for immutable shapes in one prepared page.
/// Paint attributes and raster pixels remain with their existing owners.
pub struct ContourCache {
    slots: HashMap<usize, Slot>,
    remaining: AtomicUsize,
}

impl Default for ContourCache {
    fn default() -> Self {
        Self {
            slots: HashMap::new(),
            remaining: AtomicUsize::new(PATH_BUDGET),
        }
    }
}

thread_local! {
    static ACTIVE: RefCell<Option<Arc<ContourCache>>> = const { RefCell::new(None) };
}

pub struct ContourScope {
    previous: Option<Arc<ContourCache>>,
    _thread: PhantomData<Rc<()>>,
}

impl Drop for ContourScope {
    fn drop(&mut self) {
        ACTIVE.set(self.previous.take());
    }
}

impl ContourCache {
    /// Register a shape borrowed from layers owned by the render snapshot.
    /// Keep those layers alive and immutable whenever this cache is active.
    pub fn register(cache: &mut Option<Arc<Self>>, shape: &Shape) {
        if !matches!(shape.effects.as_slice(), [Effect::Contour { .. }])
            || !matches!(
                shape.kind,
                ShapeKind::Rect { .. }
                    | ShapeKind::Ellipse { .. }
                    | ShapeKind::Polygon { .. }
                    | ShapeKind::Path { .. }
            )
        {
            return;
        }
        let cache = cache.get_or_insert_with(|| Arc::new(Self::default()));
        if let Some(cache) = Arc::get_mut(cache) {
            if cache.slots.len() < MAX_CONTOURS {
                cache.slots.entry(address(shape)).or_default();
            }
        }
    }

    pub fn enter(self: &Arc<Self>) -> ContourScope {
        ContourScope {
            previous: ACTIVE.replace(Some(Arc::clone(self))),
            _thread: PhantomData,
        }
    }
}

fn address(shape: &Shape) -> usize {
    std::ptr::from_ref(shape).addr()
}

pub(super) fn evaluate(shape: &Shape) -> Option<Evaluated> {
    let cache = ACTIVE.with_borrow(Clone::clone)?;
    let slot = cache.slots.get(&address(shape))?;
    if slot.over_budget.load(Ordering::Relaxed) {
        return None;
    }
    Some(evaluate_now_with_contour(
        shape,
        Some(PreparedContour {
            cache: &cache,
            slot,
        }),
    ))
}

pub(super) struct PreparedContour<'a> {
    cache: &'a ContourCache,
    slot: &'a Slot,
}

impl PreparedContour<'_> {
    pub(super) fn paths(&self, outside: bool, compute: impl FnOnce() -> Vec<BezPath>) -> Paths {
        let slot = if outside {
            &self.slot.outside
        } else {
            &self.slot.inside
        };
        let mut kept = slot.lock().ok();
        if let Some(paths) = kept.as_deref().and_then(Option::as_ref) {
            return Arc::clone(paths);
        }

        let paths: Paths = compute().into();

        if let Some(kept) = kept.as_deref_mut() {
            let bytes = paths.iter().fold(32usize, |total, path| {
                total
                    .saturating_add(std::mem::size_of::<BezPath>() + 32)
                    .saturating_add(
                        path.elements()
                            .len()
                            .saturating_mul(std::mem::size_of::<PathEl>()),
                    )
            });
            if self
                .cache
                .remaining
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                    left.checked_sub(bytes)
                })
                .is_ok()
            {
                *kept = Some(Arc::clone(&paths));
            } else {
                self.slot.over_budget.store(true, Ordering::Relaxed);
            }
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;
    use crate::style::Fill;
    use crate::{Color, ShapeId};

    fn contour(offset: f64) -> Shape {
        let mut shape = Shape::new(
            ShapeId(1),
            ShapeKind::Rect {
                rect: Rect::new(0.0, 0.0, 40.0, 20.0),
                radius: 0.0,
                corners: None,
            },
        );
        shape.fill = Fill::Solid(Color::WHITE);
        shape.effects.push(Effect::Contour {
            steps: 2,
            offset,
            outside: true,
            to_center: false,
            both: true,
            fill_to: Color::BLACK,
            outline_to: None,
            fill_end_to: None,
            color_blend: 0,
            corners: None,
            accel_objects: 0.0,
            accel_colors: 0.0,
        });
        shape
    }

    #[test]
    fn both_sides_reuse_exact_paths_only_for_the_registered_snapshot() {
        let original = contour(0.75);
        let edited = contour(1.5);
        let expected = super::super::evaluate_now(&original);
        let mut cache = None;
        ContourCache::register(&mut cache, &original);
        let cache = cache.expect("prepared cache");
        let _scope = cache.enter();
        let first = evaluate(&original).expect("registered contour");
        let again = evaluate(&original).expect("registered contour");
        assert_eq!(expected.below.len(), 2);
        assert_eq!(expected.above.len(), 2);
        assert_eq!(first.below, expected.below);
        assert_eq!(first.above, expected.above);
        assert_eq!(again.below, expected.below);
        assert_eq!(again.above, expected.above);
        let slot = &cache.slots[&address(&original)];
        assert!(slot.inside.lock().unwrap().is_some());
        assert!(slot.outside.lock().unwrap().is_some());
        assert!(evaluate(&edited).is_none());
        let edited_result = super::super::evaluate(&edited);
        assert_ne!(edited_result.below, expected.below);
    }

    #[test]
    fn path_budget_falls_back_to_the_same_geometry() {
        let shape = contour(0.75);
        let expected = super::super::evaluate_now(&shape);
        let mut cache = None;
        ContourCache::register(&mut cache, &shape);
        let cache = cache.expect("prepared cache");
        cache.remaining.store(0, Ordering::Relaxed);
        let _scope = cache.enter();
        let first = evaluate(&shape).expect("registered contour");
        assert_eq!(first.below, expected.below);
        assert_eq!(first.above, expected.above);
        assert!(evaluate(&shape).is_none());
        let fallback = super::super::evaluate(&shape);
        assert_eq!(fallback.below, expected.below);
        assert_eq!(fallback.above, expected.above);
    }
}
