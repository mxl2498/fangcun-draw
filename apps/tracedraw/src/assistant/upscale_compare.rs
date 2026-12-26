use super::nondestruct_edit::Bitmap;

#[path = "upscale_compare_panel.rs"]
pub mod panel;

#[derive(Clone, Copy)]
pub enum Detail {
    Text,
    Edge,
}

#[derive(Clone, Copy)]
struct View {
    origin: [u32; 2],
    max_origin: [u32; 2],
    width: u32,
    split: u32,
}

pub struct Compare<'a> {
    before: &'a Bitmap,
    after: &'a Bitmap,
    scale: u32,
    size: [u32; 2],
    text: View,
    edge: View,
}

impl<'a> Compare<'a> {
    pub fn new(before: &'a Bitmap, after: &'a Bitmap, size: [u32; 2]) -> Option<Self> {
        let scale = after.width().checked_div(before.width())?;
        let [width, height] = size;
        if scale < 2
            || before.width().checked_mul(scale)? != after.width()
            || before.height().checked_mul(scale)? != after.height()
            || width == 0
            || height == 0
        {
            return None;
        }
        let view = View {
            origin: [0, 0],
            max_origin: [
                after.width().checked_sub(width)?,
                after.height().checked_sub(height)?,
            ],
            width,
            split: width / 2,
        };
        Some(Self {
            before,
            after,
            scale,
            size,
            text: view,
            edge: view,
        })
    }

    fn view_mut(&mut self, detail: Detail) -> &mut View {
        match detail {
            Detail::Text => &mut self.text,
            Detail::Edge => &mut self.edge,
        }
    }

    pub fn move_to(&mut self, detail: Detail, [x, y]: [u32; 2]) {
        let view = self.view_mut(detail);
        let [right, bottom] = view.max_origin;
        view.origin = [x.min(right), y.min(bottom)];
    }

    pub fn split_at(&mut self, detail: Detail, column: u32) {
        let view = self.view_mut(detail);
        view.split = column.min(view.width);
    }

    pub fn position(&self, detail: Detail) -> ([u32; 2], u32) {
        let view = match detail {
            Detail::Text => &self.text,
            Detail::Edge => &self.edge,
        };
        (view.origin, view.split)
    }

    /// One viewport pixel per output pixel. Align the original before cropping.
    pub fn pixel(&self, detail: Detail, [x, y]: [u32; 2]) -> Option<[u8; 4]> {
        let [width, height] = self.size;
        if x >= width || y >= height {
            return None;
        }
        let ([left, top], split) = self.position(detail);
        let column = left.checked_add(x)?;
        let row = top.checked_add(y)?;
        if x < split {
            self.before.pixel(column / self.scale, row / self.scale)
        } else {
            self.after.pixel(column, row)
        }
    }
}

#[cfg(test)]
#[path = "upscale_compare_tests.rs"]
mod tests;
