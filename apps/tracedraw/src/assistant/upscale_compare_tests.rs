use super::*;

const INK: [u8; 4] = [12, 24, 36, 255];
const PAPER: [u8; 4] = [255; 4];

fn bitmap(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Bitmap {
    let mut bytes = Vec::new();
    for y in 0..h {
        for x in 0..w {
            bytes.extend_from_slice(&pixel(x, y));
        }
    }
    Bitmap::new(w, h, bytes).unwrap()
}

#[test]
fn text_stroke_starts_at_the_top_left_with_a_floor_half_split() {
    // A T-shaped glyph with a thinner crossbar and stem after enlargement.
    let before = bitmap(3, 3, |x, y| if y == 0 || x == 1 { INK } else { PAPER });
    let after = bitmap(6, 6, |x, y| if y == 0 || x == 3 { INK } else { PAPER });
    let compare = Compare::new(&before, &after, [5, 4]).unwrap();
    for (x, color) in [INK, INK, PAPER, INK, PAPER].into_iter().enumerate() {
        assert_eq!(compare.pixel(Detail::Text, [x as u32, 1]), Some(color));
    }
}

#[test]
fn moving_the_split_reveals_a_one_pixel_edge_shift() {
    let before = bitmap(3, 2, |x, _| if x < 1 { PAPER } else { INK });
    let after = bitmap(6, 4, |x, _| if x < 3 { PAPER } else { INK });
    let mut compare = Compare::new(&before, &after, [4, 2]).unwrap();
    compare.move_to(Detail::Edge, [1, 1]);
    assert_eq!(compare.pixel(Detail::Edge, [1, 0]), Some(INK));
    compare.split_at(Detail::Edge, 1);
    assert_eq!(compare.pixel(Detail::Edge, [1, 0]), Some(PAPER));
    assert_eq!(compare.pixel(Detail::Edge, [2, 0]), Some(INK));
}

#[test]
fn unaligned_pan_uses_absolute_coordinates_and_keeps_views_independent() {
    let before = bitmap(3, 2, |x, y| [x as u8, y as u8, 10, 255]);
    let after = bitmap(9, 6, |x, y| [x as u8, y as u8, 20, 255]);
    let mut compare = Compare::new(&before, &after, [4, 3]).unwrap();
    compare.move_to(Detail::Text, [2, 2]);
    compare.split_at(Detail::Text, 3);
    assert_eq!(compare.pixel(Detail::Text, [0, 0]), Some([0, 0, 10, 255]));
    assert_eq!(compare.pixel(Detail::Text, [1, 1]), Some([1, 1, 10, 255]));
    assert_eq!(compare.pixel(Detail::Text, [2, 0]), Some([1, 0, 10, 255]));
    assert_eq!(compare.pixel(Detail::Text, [3, 1]), Some([5, 3, 20, 255]));
    assert_eq!(compare.pixel(Detail::Edge, [2, 0]), Some([2, 0, 20, 255]));
}

#[test]
fn transparent_pixels_retain_hidden_rgb_on_both_sides() {
    let left = [31, 42, 53, 0];
    let right = [99, 88, 77, 0];
    let before = Bitmap::solid(1, 1, left).unwrap();
    let after = Bitmap::solid(2, 2, right).unwrap();
    let compare = Compare::new(&before, &after, [2, 2]).unwrap();
    assert_eq!(compare.pixel(Detail::Edge, [0, 1]), Some(left));
    assert_eq!(compare.pixel(Detail::Edge, [1, 1]), Some(right));
}

#[test]
fn pan_and_split_clamp_but_outside_pixels_are_not_sampled() {
    let before = Bitmap::solid(4, 3, INK).unwrap();
    let after = bitmap(8, 6, |x, y| [x as u8, y as u8, 0, 255]);
    let mut compare = Compare::new(&before, &after, [3, 2]).unwrap();
    assert_eq!(compare.pixel(Detail::Edge, [3, 0]), None);
    assert_eq!(compare.pixel(Detail::Edge, [0, 2]), None);
    compare.move_to(Detail::Edge, [u32::MAX, u32::MAX]);
    compare.split_at(Detail::Edge, 0);
    assert_eq!(compare.pixel(Detail::Edge, [0, 0]), Some([5, 4, 0, 255]));
    assert_eq!(compare.pixel(Detail::Edge, [2, 1]), Some([7, 5, 0, 255]));
    assert_eq!(compare.pixel(Detail::Edge, [u32::MAX, 0]), None);
    compare.split_at(Detail::Edge, u32::MAX);
    assert_eq!(compare.position(Detail::Edge), ([5, 4], 3));
    assert_eq!(compare.pixel(Detail::Edge, [2, 1]), Some(INK));
}

#[test]
fn rejects_empty_images_invalid_scales_and_invalid_viewports() {
    let before = Bitmap::solid(2, 2, INK).unwrap();
    let after = Bitmap::solid(4, 4, PAPER).unwrap();
    assert!(Compare::new(&Bitmap::EMPTY, &after, [1, 1]).is_none());
    assert!(Compare::new(&before, &Bitmap::EMPTY, [1, 1]).is_none());
    for [w, h] in [[1, 1], [2, 2], [5, 5], [4, 5], [5, 4], [4, 6]] {
        let invalid = Bitmap::solid(w, h, PAPER).unwrap();
        assert!(Compare::new(&before, &invalid, [1, 1]).is_none(), "{w}x{h}");
    }
    for size in [[0, 1], [1, 0], [5, 4], [4, 5]] {
        assert!(Compare::new(&before, &after, size).is_none(), "{size:?}");
    }
}

#[test]
fn inspecting_both_views_leaves_the_original_unchanged() {
    let before = bitmap(2, 2, |x, y| [15, x as u8, y as u8, 128]);
    let original = before.clone();
    let after = Bitmap::solid(4, 4, PAPER).unwrap();
    let mut compare = Compare::new(&before, &after, [2, 2]).unwrap();
    compare.move_to(Detail::Text, [2, 2]);
    compare.split_at(Detail::Edge, 0);
    assert_eq!(compare.pixel(Detail::Text, [0, 0]), Some([15, 1, 1, 128]));
    assert_eq!(compare.pixel(Detail::Edge, [0, 0]), Some(PAPER));
    assert_eq!(before, original);
}
