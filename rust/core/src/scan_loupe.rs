//! The magnified view of the scan crop screen: where it sits, and which part of the picture is in it.
//!
//! The point under its cross is always the corner that the crop uses, also on an edge of the picture: the view then shows the
//! empty space next to the picture, it does not stop at the edge. The finger covers the corner, so the view sits on the other
//! side of the page, and goes to the lower half where the upper half has no free place.

/// All lengths are in the pixels of the shown picture, from its top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loupe {
    /// Top left of the round view, and its diameter.
    pub left: f32,
    pub top: f32,
    pub size: f32,
    /// The whole picture as the view shows it, from the top left of the view. The view cuts off all outside its circle.
    pub picture_left: f32,
    pub picture_top: f32,
    pub picture_width: f32,
    pub picture_height: f32,
}

/// The view for a corner at (`x`, `y`), each 0 to 1 of a picture that is shown `width` by `height`. `size` is the diameter to
/// use where the picture is large enough, `margin` the space to its edges, `finger` the space that the finger covers around the
/// corner, and `zoom` how much larger than the shown picture.
#[allow(clippy::too_many_arguments)]
pub fn loupe(x: f32, y: f32, width: f32, height: f32, size: f32, margin: f32, finger: f32, zoom: f32) -> Loupe {
    let (w, h) = (width.max(1.0), height.max(1.0));
    let (px, py) = (x * w, y * h);
    let size = size.min(w.min(h) * 0.45);
    let margin = margin.min((w - size) / 2.0).min((h - size) / 2.0).max(0.0);
    let left = if px < w / 2.0 { w - margin - size } else { margin };
    // Space between the finger and the edge of the round view.
    let free = |top: f32| (left + size / 2.0 - px).hypot(top + size / 2.0 - py) - size / 2.0 - finger;
    let (up, down) = (margin, h - margin - size);
    let top = if free(up) >= 0.0 || free(up) >= free(down) { up } else { down };
    Loupe {
        left,
        top,
        size,
        picture_left: size / 2.0 - px * zoom,
        picture_top: size / 2.0 - py * zoom,
        picture_width: w * zoom,
        picture_height: h * zoom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Phone, phone on its side, tablet, a wide page and a narrow receipt.
    const VIEWS: [(f32, f32); 6] = [(1000.0, 1414.0), (380.0, 540.0), (2200.0, 1500.0), (1400.0, 1980.0), (1080.0, 400.0), (260.0, 1500.0)];

    fn each(mut check: impl FnMut(f32, f32, f32, f32, Loupe)) {
        for (w, h) in VIEWS {
            for i in 0..=20 {
                for j in 0..=20 {
                    let (x, y) = (i as f32 / 20.0, j as f32 / 20.0);
                    check(x, y, w, h, loupe(x, y, w, h, 396.0, 36.0, 72.0, 2.5));
                }
            }
        }
    }

    #[test]
    fn the_cross_is_on_the_corner_everywhere_also_on_the_edges() {
        each(|x, y, w, h, l| {
            // The place in the picture that is under the middle of the view.
            let at = ((l.size / 2.0 - l.picture_left) / l.picture_width, (l.size / 2.0 - l.picture_top) / l.picture_height);
            assert!((at.0 - x).abs() < 1e-4 && (at.1 - y).abs() < 1e-4, "{w}x{h}: cross on {at:?}, corner on {:?}", (x, y));
            // Same shape as the picture: nothing is stretched.
            assert!((l.picture_width / l.picture_height - w / h).abs() < 1e-3);
        });
    }

    #[test]
    fn each_small_move_moves_the_view_the_same_way() {
        for (w, h) in VIEWS {
            for i in 0..100 {
                let (a, b) = (i as f32 / 100.0, (i + 1) as f32 / 100.0);
                let (p, q) = (loupe(a, 0.5, w, h, 396.0, 36.0, 72.0, 2.5), loupe(b, 0.5, w, h, 396.0, 36.0, 72.0, 2.5));
                assert!((p.picture_left - q.picture_left - w * 0.025).abs() < 0.05, "left and right, {a}");
                let (p, q) = (loupe(0.5, a, w, h, 396.0, 36.0, 72.0, 2.5), loupe(0.5, b, w, h, 396.0, 36.0, 72.0, 2.5));
                assert!((p.picture_top - q.picture_top - h * 0.025).abs() < 0.05, "up and down, {a}");
            }
        }
    }

    #[test]
    fn the_view_is_on_the_picture_and_not_under_the_finger() {
        each(|x, y, w, h, l| {
            assert!(l.left >= 0.0 && l.top >= 0.0 && l.left + l.size <= w + 0.01 && l.top + l.size <= h + 0.01, "{w}x{h} {l:?}");
            let gap = (l.left + l.size / 2.0 - x * w).hypot(l.top + l.size / 2.0 - y * h) - l.size / 2.0;
            assert!(gap >= 0.0, "{w}x{h}: the corner {:?} is under the view", (x, y));
        });
        // On a phone the finger has its full space too.
        for i in 0..=20 {
            for j in 0..=20 {
                let (x, y) = (i as f32 / 20.0, j as f32 / 20.0);
                let l = loupe(x, y, 1000.0, 1414.0, 396.0, 36.0, 72.0, 2.5);
                let gap = (l.left + l.size / 2.0 - x * 1000.0).hypot(l.top + l.size / 2.0 - y * 1414.0) - l.size / 2.0;
                assert!(gap >= 71.9, "{gap} at {:?}", (x, y));
            }
        }
    }

    #[test]
    fn a_view_without_a_size_yet_gives_no_nonsense() {
        let l = loupe(0.0, 1.0, 0.0, 0.0, 396.0, 36.0, 72.0, 2.5);
        assert!(l.size > 0.0 && [l.left, l.top, l.picture_left, l.picture_top].iter().all(|v| v.is_finite()));
    }
}
