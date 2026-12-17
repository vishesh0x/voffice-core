//! Document detection and scan clean-up, ported from the Kotlin `Detector` (which used OpenCV).

use super::*;

/// Corners of a page, clockwise from the top left, in pixels.
pub type Quad = [(f64, f64); 4];

fn max_cos(p: &[Pt]) -> f64 {
    let mut m: f64 = 0.0;
    for i in 0..4 {
        let (a, b, c) = (p[i], p[(i + 1) % 4], p[(i + 2) % 4]);
        let (v1x, v1y) = ((a.0 - b.0) as f64, (a.1 - b.1) as f64);
        let (v2x, v2y) = ((c.0 - b.0) as f64, (c.1 - b.1) as f64);
        let cos = ((v1x * v2x + v1y * v2y) / ((v1x * v1x + v1y * v1y).sqrt() * (v2x * v2x + v2y * v2y).sqrt() + 1e-9)).abs();
        m = m.max(cos);
    }
    m
}

fn order(p: &[Pt]) -> Quad {
    let f = |q: Pt| (q.0 as f64, q.1 as f64);
    let tl = p.iter().min_by_key(|q| q.0 + q.1).unwrap();
    let br = p.iter().max_by_key(|q| q.0 + q.1).unwrap();
    let tr = p.iter().min_by_key(|q| q.1 - q.0).unwrap();
    let bl = p.iter().max_by_key(|q| q.1 - q.0).unwrap();
    [f(*tl), f(*tr), f(*br), f(*bl)]
}

/// The largest convex, nearly right-angled quadrilateral found by several edge and brightness passes: the page.
pub fn find_quad(gray: &Gray) -> Option<Quad> {
    if gray.w < 8 || gray.h < 8 {
        return None;
    }
    let area = gray.w as f64 * gray.h as f64;
    let mut best: Option<Vec<Pt>> = None;
    let mut best_area = 0.0;
    let mut consider = |bin: &Gray| {
        for c in find_contours(bin) {
            if c.len() < 4 {
                continue;
            }
            let a = contour_area(&c);
            if a < area * 0.12 || a > area * 0.985 {
                continue;
            }
            let approx = approx_poly_dp_closed(&c, 0.02 * arc_length_closed(&c));
            if approx.len() != 4 || !is_convex(&approx) || max_cos(&approx) > 0.42 {
                continue;
            }
            if a > best_area {
                best_area = a;
                best = Some(approx);
            }
        }
    };
    let blur = gaussian5(gray);
    for t in [25.0, 55.0, 90.0] {
        consider(&dilate(&canny(&blur, t, t * 3.0), 3));
    }
    for th in [140u8, 170, 200] {
        consider(&close(&threshold(&blur, th), 7));
    }
    consider(&close(&threshold(&blur, otsu_threshold(&blur)), 7));
    best.map(|q| order(&q))
}

fn norm(q: Quad, w: usize, h: usize) -> [(f32, f32); 4] {
    q.map(|(x, y)| (((x / w as f64) as f32).clamp(0.0, 1.0), ((y / h as f64) as f32).clamp(0.0, 1.0)))
}

/// Page corners (TL, TR, BR, BL; 0..1) in an RGBA photo.
pub fn detect_quad(rgba: &[u8], w: usize, h: usize) -> Option<[(f32, f32); 4]> {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return None;
    }
    let gray = rgba_to_gray(rgba, w, h);
    let s = 480.0 / w.max(h) as f64;
    let small = if s < 1.0 { resize_area(&gray, ((w as f64 * s) as usize).max(1), ((h as f64 * s) as usize).max(1)) } else { gray };
    find_quad(&small).map(|q| norm(q, small.w, small.h))
}

/// Live-preview variant on a camera Y plane. Returns corners in the rotated frame plus that frame's size.
pub fn detect_quad_frame(y: &[u8], w: usize, h: usize, row_stride: usize, rotation: i32) -> Option<(Option<[(f32, f32); 4]>, usize, usize)> {
    if w == 0 || h == 0 || row_stride < w || y.len() < (h - 1) * row_stride + w {
        return None;
    }
    let mut packed = Gray::new(w, h);
    for r in 0..h {
        packed.data[r * w..(r + 1) * w].copy_from_slice(&y[r * row_stride..r * row_stride + w]);
    }
    let rot = rotate(&packed, rotation);
    let sc = 320.0 / rot.w.max(rot.h) as f64;
    let small = resize_area(&rot, ((rot.w as f64 * sc) as usize).max(1), ((rot.h as f64 * sc) as usize).max(1));
    Some((find_quad(&small).map(|q| norm(q, small.w, small.h)), small.w, small.h))
}
