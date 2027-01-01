//! How a shape's look is painted on a screen: dash patterns, the line a linear gradient runs along, the radius of a
//! radial gradient, the outline widths the editor offers and the default drop shadow. Shared by every app that draws
//! slides, so they paint the same look the same way.

use super::style::{Dash, Shadow, DASHES};

/// On and off lengths of a dash pattern, in multiples of the line width (PowerPoint's preset dashes); empty for a
/// solid line.
pub fn dash_pattern(d: Dash) -> Vec<f32> {
    match d {
        Dash::Solid => vec![],
        Dash::Dot => vec![1.0, 1.0],
        Dash::Dash => vec![4.0, 3.0],
        Dash::LongDash => vec![8.0, 3.0],
        Dash::DashDot => vec![4.0, 3.0, 1.0, 3.0],
        Dash::LongDashDot => vec![8.0, 3.0, 1.0, 3.0],
        Dash::LongDashDotDot => vec![8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
    }
}

/// The dash pattern by its number in [`DASHES`] (0 solid .. 6 long dash dot dot); unknown numbers are solid.
pub fn dash_pattern_of(i: u8) -> Vec<f32> {
    DASHES.get(i as usize).map_or(vec![], |d| dash_pattern(*d))
}

/// Start and end point `[x0, y0, x1, y1]` of a linear gradient at `angle_deg` (clockwise from left to right, as
/// DrawingML `a:lin` with scaled="0") over a `w` x `h` box: the first stop touches one corner, the last stop the
/// opposite one.
pub fn gradient_line(angle_deg: f32, w: f32, h: f32) -> [f32; 4] {
    let a = (angle_deg as f64).to_radians();
    let (c, s) = (a.cos(), a.sin());
    let half = ((w as f64 * c).abs() + (h as f64 * s).abs()) / 2.0;
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    [(cx - half * c) as f32, (cy - half * s) as f32, (cx + half * c) as f32, (cy + half * s) as f32]
}

/// Radius of a radial gradient from the middle of a `w` x `h` box: the last stop reaches the corners.
pub fn radial_radius(w: f32, h: f32) -> f32 {
    ((w as f64).hypot(h as f64) / 2.0).max(0.5) as f32
}

/// Middle and radius of a radial gradient whose middle is a share of a `w` x `h` box: the last stop reaches the farthest
/// corner.
pub fn radial(center: (f32, f32), w: f32, h: f32) -> (f32, f32, f32) {
    let (x, y) = (center.0 * w, center.1 * h);
    let r = f64::from(x.max(w - x)).hypot(f64::from(y.max(h - y)));
    (x, y, r.max(0.5) as f32)
}

/// Outline widths in points the shape editor offers (PowerPoint's list).
pub const LINE_WIDTHS: [f32; 9] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0];

/// The drop shadow a shape gets when it is switched on: black at 40%, 4 pt blur, 3 pt down and to the right
/// (PowerPoint's "Offset: Bottom Right").
pub fn default_shadow() -> Shadow {
    Shadow { color: 0x6600_0000, blur_pt: 4.0, dist_pt: 3.0, dir_deg: 45.0, ..Default::default() }
}

/// Offset `(dx, dy)` in points of a shadow.
pub fn shadow_offset(s: &Shadow) -> (f32, f32) {
    let r = (s.dir_deg as f64).to_radians();
    ((s.dist_pt as f64 * r.cos()) as f32, (s.dist_pt as f64 * r.sin()) as f32)
}

/// `color` with its alpha set to `alpha` (0..1).
pub fn with_alpha(color: u32, alpha: f32) -> u32 {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    (color & 0x00FF_FFFF) | (a << 24)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn dashes_scale_with_the_line() {
        assert!(dash_pattern(Dash::Solid).is_empty());
        assert_eq!(dash_pattern_of(1), vec![1.0, 1.0]);
        assert_eq!(dash_pattern_of(6).len(), 6);
        assert!(dash_pattern_of(99).is_empty());
        for d in DASHES.iter().skip(1) {
            assert_eq!(dash_pattern(*d).len() % 2, 0);
        }
    }

    #[test]
    fn gradient_line_runs_corner_to_corner() {
        let g = gradient_line(0.0, 100.0, 50.0);
        assert!(near(g[0], 0.0) && near(g[1], 25.0) && near(g[2], 100.0) && near(g[3], 25.0));
        let g = gradient_line(90.0, 100.0, 50.0);
        assert!(near(g[0], 50.0) && near(g[1], 0.0) && near(g[2], 50.0) && near(g[3], 50.0));
        let g = gradient_line(45.0, 100.0, 100.0);
        assert!(near(g[0], 0.0) && near(g[1], 0.0) && near(g[2], 100.0) && near(g[3], 100.0));
        let g = gradient_line(180.0, 10.0, 10.0);
        assert!(near(g[0], 10.0) && near(g[2], 0.0));
    }

    #[test]
    fn radial_reaches_corners_and_shadow_defaults() {
        assert!(near(radial_radius(6.0, 8.0), 5.0));
        let s = default_shadow();
        assert_eq!(s.color >> 24, 0x66);
        let (dx, dy) = shadow_offset(&s);
        assert!(dx > 2.0 && dy > 2.0 && near(dx, dy));
        assert_eq!(with_alpha(0xFF12_3456, 0.5), 0x8012_3456);
        assert_eq!(with_alpha(0x0012_3456, 1.0), 0xFF12_3456);
        assert!(LINE_WIDTHS.windows(2).all(|w| w[0] < w[1]));
    }
}
