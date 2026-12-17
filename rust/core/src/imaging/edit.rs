//! The scanner's page editor on RGBA pictures: quarter turns, perspective crop, deskew, shadow and glare removal, the scan
//! filters and the brightness / contrast / sharpness sliders. Replaces the Android `Bitmap` / `ColorMatrix` / `Matrix` code.
//!
//! All buffers are `w * h * 4` bytes, R, G, B, A, row-major. Every output has alpha 255.

use super::enhance::paper_light;
use super::*;

/// An RGBA picture (`w * h * 4` bytes, row-major).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Rgba {
    /// An opaque black picture.
    pub fn new(w: usize, h: usize) -> Self {
        let mut data = vec![0u8; w * h * 4];
        data.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        Rgba { w, h, data }
    }

    pub fn from_vec(w: usize, h: usize, data: Vec<u8>) -> Self {
        assert_eq!(data.len(), w * h * 4, "buffer does not match the size");
        Rgba { w, h, data }
    }

    #[inline]
    fn px(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.w + x) * 4;
        [
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ]
    }
}

/// The scan filters of the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScanFilter {
    #[default]
    Original,
    AutoEnhance,
    MagicColor,
    CleanPaper,
    Gray,
    BlackWhite,
    Whiteboard,
    Lighten,
}

/// Everything the editor applies to one page, in the order [`process`] applies it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditParams {
    /// Clockwise quarter turn (0, 90, 180, 270), applied first.
    pub rotation: i32,
    /// Page corners TL, TR, BR, BL in 0..1 of the rotated picture; the full frame means no warp.
    pub corners: [(f32, f32); 4],
    /// Straighten a small text tilt after the warp.
    pub deskew: bool,
    pub remove_shadows: bool,
    pub remove_glare: bool,
    pub filter: ScanFilter,
    /// -1..1, 0 = none.
    pub brightness: f32,
    /// -1..1, 0 = none.
    pub contrast: f32,
    /// 0..1, 0 = none.
    pub sharpness: f32,
    /// Cap on the output's long side, 0 = no cap.
    pub max_side: usize,
}

const FULL_FRAME: [(f32, f32); 4] = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];

impl Default for EditParams {
    fn default() -> Self {
        EditParams {
            rotation: 0,
            corners: FULL_FRAME,
            deskew: false,
            remove_shadows: false,
            remove_glare: false,
            filter: ScanFilter::Original,
            brightness: 0.0,
            contrast: 0.0,
            sharpness: 0.0,
            max_side: 0,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Small helpers

fn opaque(mut img: Rgba) -> Rgba {
    img.data.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    img
}

/// Integer luminance 0..255 (0.299 / 0.587 / 0.114 in 8-bit fixed point).
#[inline]
fn luma(r: u8, g: u8, b: u8) -> u32 {
    (r as u32 * 77 + g as u32 * 150 + b as u32 * 29 + 128) >> 8
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Bilinear blend of four pixels with 8-bit weights into `out`; alpha 255.
#[inline(always)]
fn bilerp(p00: &[u8], p10: &[u8], p01: &[u8], p11: &[u8], fx: u32, fy: u32, out: &mut [u8]) {
    let (gx, gy) = (256 - fx, 256 - fy);
    for c in 0..3 {
        let top = p00[c] as u32 * gx + p10[c] as u32 * fx;
        let bot = p01[c] as u32 * gx + p11[c] as u32 * fx;
        out[c] = ((top * gy + bot * fy + 32768) >> 16) as u8;
    }
    out[3] = 255;
}

/// Bilinear sample at a pixel-centre position (pixel `i` has its centre at `i`), edges clamped, written into `out`.
#[inline(always)]
fn sample_clamp(src: &Rgba, u: f32, v: f32, out: &mut [u8]) {
    let u = u.clamp(0.0, (src.w - 1) as f32);
    let v = v.clamp(0.0, (src.h - 1) as f32);
    let (x0, y0) = (u as usize, v as usize);
    let fx = (((u - x0 as f32) * 256.0) as u32).min(256);
    let fy = (((v - y0 as f32) * 256.0) as u32).min(256);
    let i00 = (y0 * src.w + x0) * 4;
    let dx = if x0 + 1 < src.w { 4 } else { 0 };
    let dy = if y0 + 1 < src.h { src.w * 4 } else { 0 };
    let d = &src.data;
    bilerp(
        &d[i00..i00 + 4],
        &d[i00 + dx..i00 + dx + 4],
        &d[i00 + dy..i00 + dy + 4],
        &d[i00 + dx + dy..i00 + dx + dy + 4],
        fx,
        fy,
        out,
    );
}

/// Bilinear sample at a pixel-centre position written into `out`; outside the picture the `fill` colour is used.
#[inline(always)]
fn sample_fill(src: &Rgba, u: f32, v: f32, fill: &[u8; 4], out: &mut [u8]) {
    let (xf, yf) = (u.floor(), v.floor());
    if xf < -1.0 || yf < -1.0 || xf >= src.w as f32 || yf >= src.h as f32 {
        out.copy_from_slice(fill);
        return;
    }
    let (xi, yi) = (xf as isize, yf as isize);
    let fx = (((u - xf) * 256.0) as u32).min(256);
    let fy = (((v - yf) * 256.0) as u32).min(256);
    let (w, h) = (src.w as isize, src.h as isize);
    let d = &src.data;
    if xi >= 0 && yi >= 0 && xi + 1 < w && yi + 1 < h {
        let i00 = (yi as usize * src.w + xi as usize) * 4;
        let i01 = i00 + src.w * 4;
        bilerp(
            &d[i00..i00 + 4],
            &d[i00 + 4..i00 + 8],
            &d[i01..i01 + 4],
            &d[i01 + 4..i01 + 8],
            fx,
            fy,
            out,
        );
        return;
    }
    let get = |x: isize, y: isize| -> &[u8] {
        if x >= 0 && y >= 0 && x < w && y < h {
            let i = (y as usize * src.w + x as usize) * 4;
            &d[i..i + 4]
        } else {
            fill
        }
    };
    bilerp(
        get(xi, yi),
        get(xi + 1, yi),
        get(xi, yi + 1),
        get(xi + 1, yi + 1),
        fx,
        fy,
        out,
    );
}

/// Shrinks (or grows) by area averaging, per channel; alpha 255.
fn resize_rgba_area(src: &Rgba, nw: usize, nh: usize) -> Rgba {
    let (nw, nh) = (nw.max(1), nh.max(1));
    if nw == src.w && nh == src.h {
        return opaque(src.clone());
    }
    let ch: Vec<Gray> = (0..3)
        .map(|c| resize_area(&channel(&src.data, src.w, src.h, c), nw, nh))
        .collect();
    let mut o = Rgba::new(nw, nh);
    for (i, p) in o.data.chunks_exact_mut(4).enumerate() {
        p[0] = ch[0].data[i];
        p[1] = ch[1].data[i];
        p[2] = ch[2].data[i];
    }
    o
}

/// Size scaled down so the long side is at most `max_side` (0 = no cap), aspect kept.
fn capped_size(w: usize, h: usize, max_side: usize) -> (usize, usize) {
    let long = w.max(h);
    if max_side == 0 || long <= max_side {
        return (w, h);
    }
    let s = max_side as f64 / long as f64;
    (
        ((w as f64 * s).round() as usize).max(1),
        ((h as f64 * s).round() as usize).max(1),
    )
}

fn cap_owned(src: Rgba, max_side: usize) -> Rgba {
    let (nw, nh) = capped_size(src.w, src.h, max_side);
    if (nw, nh) == (src.w, src.h) {
        opaque(src)
    } else {
        resize_rgba_area(&src, nw, nh)
    }
}

fn map_lut(src: &Rgba, lut: &[u8; 256]) -> Rgba {
    let mut out = src.data.clone();
    for p in out.chunks_exact_mut(4) {
        p[0] = lut[p[0] as usize];
        p[1] = lut[p[1] as usize];
        p[2] = lut[p[2] as usize];
        p[3] = 255;
    }
    Rgba {
        w: src.w,
        h: src.h,
        data: out,
    }
}

/// Unsharp mask with a 5x5 Gaussian ([1 4 6 4 1] squared / 256): `v + amount * (v - blur)`. Keeps only five blurred rows in memory.
fn unsharp(src: &Rgba, amount: f32) -> Rgba {
    let (w, h) = (src.w, src.h);
    if amount <= 0.0 || w < 3 || h < 3 {
        return opaque(src.clone());
    }
    const K: [u32; 5] = [1, 4, 6, 4, 1];
    let q = (amount * 256.0).round() as i32;
    let mut rows: Vec<Vec<u16>> = vec![vec![0u16; w * 3]; 5];
    let mut tag = [usize::MAX; 5];
    let hblur = |y: usize, out: &mut [u16]| {
        let r = &src.data[y * w * 4..(y + 1) * w * 4];
        let edge = |x: usize, out: &mut [u16]| {
            let xs = [
                x.saturating_sub(2),
                x.saturating_sub(1),
                x,
                (x + 1).min(w - 1),
                (x + 2).min(w - 1),
            ];
            for c in 0..3 {
                let mut s = 0u32;
                for (k, &xx) in K.iter().zip(&xs) {
                    s += k * r[xx * 4 + c] as u32;
                }
                out[x * 3 + c] = s as u16;
            }
        };
        for x in (0..w.min(2)).chain(w.saturating_sub(2).max(2)..w) {
            edge(x, out);
        }
        // Interior: the five taps are a plain window.
        for (x, o) in out
            .chunks_exact_mut(3)
            .enumerate()
            .take(w.saturating_sub(2))
            .skip(2)
        {
            let win = &r[(x - 2) * 4..(x + 3) * 4];
            for c in 0..3 {
                o[c] = (win[c] as u32
                    + 4 * win[4 + c] as u32
                    + 6 * win[8 + c] as u32
                    + 4 * win[12 + c] as u32
                    + win[16 + c] as u32) as u16;
            }
        }
    };
    let mut out = vec![255u8; w * h * 4];
    for y in 0..h {
        let ys = [
            y.saturating_sub(2),
            y.saturating_sub(1),
            y,
            (y + 1).min(h - 1),
            (y + 2).min(h - 1),
        ];
        for &yy in &ys {
            let slot = yy % 5;
            if tag[slot] != yy {
                hblur(yy, &mut rows[slot]);
                tag[slot] = yy;
            }
        }
        let rs: [&[u16]; 5] = [
            &rows[ys[0] % 5],
            &rows[ys[1] % 5],
            &rows[ys[2] % 5],
            &rows[ys[3] % 5],
            &rows[ys[4] % 5],
        ];
        let srow = &src.data[y * w * 4..(y + 1) * w * 4];
        let orow = &mut out[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            for c in 0..3 {
                let j = x * 3 + c;
                let s = rs[0][j] as u32
                    + 4 * rs[1][j] as u32
                    + 6 * rs[2][j] as u32
                    + 4 * rs[3][j] as u32
                    + rs[4][j] as u32;
                let v = srow[x * 4 + c] as i32;
                let d = v * 256 - s as i32;
                orow[x * 4 + c] = (v + ((q * d + 32768) >> 16)).clamp(0, 255) as u8;
            }
        }
    }
    Rgba { w, h, data: out }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Geometry

/// Rotates clockwise by a quarter turn (0, 90, 180, 270; other values are rounded to the nearest quarter turn).
pub fn rotate90(src: &Rgba, degrees: i32) -> Rgba {
    rotate90_owned(src.clone(), degrees)
}

fn rotate90_owned(src: Rgba, degrees: i32) -> Rgba {
    let turn = ((degrees as f32 / 90.0).round() as i32).rem_euclid(4);
    let (w, h) = (src.w, src.h);
    if turn == 0 || w == 0 || h == 0 {
        return opaque(src);
    }
    if turn == 2 {
        let mut data = vec![0u8; w * h * 4];
        for (d, s) in data.chunks_exact_mut(4).zip(src.data.chunks_exact(4).rev()) {
            d.copy_from_slice(s);
            d[3] = 255;
        }
        return Rgba { w, h, data };
    }
    // Tiled, so both the reads and the writes stay in cache.
    let (nw, nh) = (h, w);
    let mut data = vec![0u8; w * h * 4];
    const T: usize = 64;
    for ty in (0..h).step_by(T) {
        for tx in (0..w).step_by(T) {
            for y in ty..(ty + T).min(h) {
                for x in tx..(tx + T).min(w) {
                    let (ox, oy) = if turn == 1 {
                        (h - 1 - y, x)
                    } else {
                        (y, w - 1 - x)
                    };
                    let (si, di) = ((y * w + x) * 4, (oy * nw + ox) * 4);
                    data[di..di + 3].copy_from_slice(&src.data[si..si + 3]);
                    data[di + 3] = 255;
                }
            }
        }
    }
    Rgba { w: nw, h: nh, data }
}

fn is_full_frame(c: &[(f32, f32); 4]) -> bool {
    c.iter()
        .zip(FULL_FRAME.iter())
        .all(|(a, b)| (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4)
}

/// Solves `a x = b` (n x n, row-major) by Gaussian elimination with partial pivoting. `None` when singular.
fn solve(mut a: Vec<f64>, mut b: Vec<f64>, n: usize) -> Option<Vec<f64>> {
    for col in 0..n {
        let piv =
            (col..n).max_by(|&i, &j| a[i * n + col].abs().total_cmp(&a[j * n + col].abs()))?;
        if a[piv * n + col].abs() < 1e-12 {
            return None;
        }
        if piv != col {
            for k in 0..n {
                a.swap(piv * n + k, col * n + k);
            }
            b.swap(piv, col);
        }
        for r in col + 1..n {
            let f = a[r * n + col] / a[col * n + col];
            if f != 0.0 {
                for k in col..n {
                    a[r * n + k] -= f * a[col * n + k];
                }
                b[r] -= f * b[col];
            }
        }
    }
    let mut x = vec![0f64; n];
    for r in (0..n).rev() {
        let s: f64 = (r + 1..n).map(|k| a[r * n + k] * x[k]).sum();
        x[r] = (b[r] - s) / a[r * n + r];
    }
    Some(x)
}

/// The homography `[h0..h7, 1]` taking each `from` point to the matching `to` point.
fn homography(from: [(f64, f64); 4], to: [(f64, f64); 4]) -> Option<[f64; 9]> {
    let mut a = vec![0f64; 64];
    let mut b = vec![0f64; 8];
    for i in 0..4 {
        let ((x, y), (u, v)) = (from[i], to[i]);
        let r = 2 * i;
        a[r * 8..r * 8 + 8].copy_from_slice(&[x, y, 1.0, 0.0, 0.0, 0.0, -x * u, -y * u]);
        b[r] = u;
        a[(r + 1) * 8..(r + 1) * 8 + 8].copy_from_slice(&[
            0.0,
            0.0,
            0.0,
            x,
            y,
            1.0,
            -x * v,
            -y * v,
        ]);
        b[r + 1] = v;
    }
    let s = solve(a, b, 8)?;
    Some([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7], 1.0])
}

/// Perspective crop of the quad `corners` (TL, TR, BR, BL in 0..1) to an upright rectangle, like Android's
/// `Matrix.setPolyToPoly` + `drawBitmap` with filtering. The output is as wide as the longer of the top and bottom edges and as
/// tall as the longer of the left and right edges (in source pixels), scaled down to `max_side` when set, at least 32 px a side.
/// The full frame is a plain copy (area-averaged down to `max_side` when larger).
pub fn warp_perspective(src: &Rgba, corners: [(f32, f32); 4], max_side: usize) -> Rgba {
    if is_full_frame(&corners) || src.w == 0 || src.h == 0 {
        return cap_owned(src.clone(), max_side);
    }
    let q: [(f64, f64); 4] =
        corners.map(|(x, y)| (x as f64 * src.w as f64, y as f64 * src.h as f64));
    let d = |a: (f64, f64), b: (f64, f64)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
    let ow = d(q[0], q[1]).max(d(q[3], q[2])).round().max(1.0) as usize;
    let oh = d(q[0], q[3]).max(d(q[1], q[2])).round().max(1.0) as usize;
    let (ow, oh) = capped_size(ow, oh, max_side);
    let (ow, oh) = (ow.max(32), oh.max(32));
    let rect = [
        (0.0, 0.0),
        (ow as f64, 0.0),
        (ow as f64, oh as f64),
        (0.0, oh as f64),
    ];
    let Some(m) = homography(rect, q) else {
        return cap_owned(src.clone(), max_side);
    };
    let mut out = vec![0u8; ow * oh * 4];
    for (y, row) in out.chunks_exact_mut(ow * 4).enumerate() {
        let yc = y as f64 + 0.5;
        let (bu, bv, bw) = (
            (m[1] * yc + m[2]) as f32,
            (m[4] * yc + m[5]) as f32,
            (m[7] * yc + m[8]) as f32,
        );
        let (m0, m3, m6) = (m[0] as f32, m[3] as f32, m[6] as f32);
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            let xc = x as f32 + 0.5;
            let iw = 1.0 / (m6 * xc + bw);
            let u = (m0 * xc + bu) * iw - 0.5;
            let v = (m3 * xc + bv) * iw - 0.5;
            sample_clamp(src, u, v, p);
        }
    }
    Rgba {
        w: ow,
        h: oh,
        data: out,
    }
}

/// Per-channel median of the pixels on the picture's border: the paper colour around the page.
fn border_colour(src: &Rgba) -> [u8; 4] {
    let (w, h) = (src.w, src.h);
    let mut hist = [[0u32; 256]; 3];
    let mut n = 0u32;
    let mut add = |x: usize, y: usize| {
        let p = src.px(x, y);
        for c in 0..3 {
            hist[c][p[c] as usize] += 1;
        }
        n += 1;
    };
    for x in 0..w {
        add(x, 0);
        if h > 1 {
            add(x, h - 1);
        }
    }
    for y in 1..h.saturating_sub(1) {
        add(0, y);
        if w > 1 {
            add(w - 1, y);
        }
    }
    let mut o = [0u8, 0, 0, 255];
    for c in 0..3 {
        let mut acc = 0u32;
        for (v, &k) in hist[c].iter().enumerate() {
            acc += k;
            if acc * 2 >= n {
                o[c] = v as u8;
                break;
            }
        }
    }
    o
}

/// Rotates by any angle about the centre, **clockwise for positive degrees** (as on screen, y down), on the same canvas,
/// bilinear; the corners it uncovers get the border's paper colour (median of the edge pixels).
pub fn rotate_by(src: &Rgba, degrees: f32) -> Rgba {
    if degrees.abs() < 1e-3 || src.w == 0 || src.h == 0 {
        return opaque(src.clone());
    }
    let fill = border_colour(src);
    let (w, h) = (src.w, src.h);
    let (s, c) = (degrees.to_radians() as f64).sin_cos();
    let (cx, cy) = ((w as f64 - 1.0) / 2.0, (h as f64 - 1.0) / 2.0);
    let mut out = vec![0u8; w * h * 4];
    for (y, row) in out.chunks_exact_mut(w * 4).enumerate() {
        let dy = y as f64 - cy;
        // Inverse map: source = R(-angle) * (dest - centre) + centre.
        let u0 = (cx - cx * c + dy * s) as f32;
        let v0 = (cy + cx * s + dy * c) as f32;
        let (cf, sf) = (c as f32, s as f32);
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            let xf = x as f32;
            sample_fill(src, u0 + xf * cf, v0 - xf * sf, &fill, p);
        }
    }
    Rgba { w, h, data: out }
}

/// The angle in degrees to give [`rotate_by`] (positive = clockwise) so that text lines come out level; about -15..15.
/// 0.0 when there is no text, the tilt is under 0.2 degrees, or no angle is clearly better than leaving the page as it is.
pub fn deskew_angle(src: &Rgba) -> f32 {
    if src.w < 32 || src.h < 32 {
        return 0.0;
    }
    let full = rgba_to_gray(&src.data, src.w, src.h);
    let s = (1000.0 / src.w.max(src.h) as f64).min(1.0);
    let g = if s < 1.0 {
        resize_area(
            &full,
            ((src.w as f64 * s).round() as usize).max(1),
            ((src.h as f64 * s).round() as usize).max(1),
        )
    } else {
        full
    };
    let (w, h) = (g.w, g.h);
    // Dark ink against the local paper: a pixel clearly darker than the mean of its 31 x 31 neighbourhood (integral image).
    let mut integ = vec![0u32; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut run = 0u32;
        for x in 0..w {
            run += g.data[y * w + x] as u32;
            integ[(y + 1) * (w + 1) + x + 1] = integ[y * (w + 1) + x + 1] + run;
        }
    }
    let r = 15usize;
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let mut pts: Vec<(f32, f32)> = Vec::new();
    let mut dark_sum = 0u64;
    let mut light_sum = 0u64;
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(r), (y + r + 1).min(h));
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(r), (x + r + 1).min(w));
            let sum = integ[y1 * (w + 1) + x1] + integ[y0 * (w + 1) + x0]
                - integ[y0 * (w + 1) + x1]
                - integ[y1 * (w + 1) + x0];
            let mean = sum as f32 / ((x1 - x0) * (y1 - y0)) as f32;
            let v = g.data[y * w + x] as f32;
            if v < mean - (12.0f32).max(0.12 * mean) {
                pts.push((x as f32 - cx, y as f32 - cy));
                dark_sum += v as u64;
            } else {
                light_sum += v as u64;
            }
        }
    }
    let n = pts.len();
    let total = w * h;
    if n < 200 || n * 10 > total * 3 || n == total {
        return 0.0;
    }
    // Ink and paper must be clearly apart, or these are specks of noise.
    if (light_sum as f32 / (total - n) as f32) - (dark_sum as f32 / n as f32) < 40.0 {
        return 0.0;
    }
    if n > 300_000 {
        let step = n.div_ceil(300_000);
        pts = pts.into_iter().step_by(step).collect();
    }
    let half_diag = ((w * w + h * h) as f32).sqrt() / 2.0 + 2.0;
    let bins = (half_diag * 2.0) as usize + 2;
    let mut hist = vec![0u32; bins];
    // Sharpness of the horizontal projection after rotating the ink by `a` degrees (clockwise): sum of squared row counts.
    let mut score = |a: f32| -> f64 {
        hist.iter_mut().for_each(|v| *v = 0);
        let (s, c) = a.to_radians().sin_cos();
        for &(x, y) in &pts {
            let yr = x * s + y * c + half_diag;
            hist[yr as usize] += 1;
        }
        hist.iter().map(|&v| (v as f64) * (v as f64)).sum()
    };
    let base = score(0.0);
    let (mut best_a, mut best) = (0.0f32, base);
    for i in -30..=30 {
        let a = i as f32 * 0.5;
        let sc = score(a);
        if sc > best {
            best = sc;
            best_a = a;
        }
    }
    let coarse = best_a;
    for i in -5..=5 {
        let a = coarse + i as f32 * 0.1;
        let sc = score(a);
        if sc > best {
            best = sc;
            best_a = a;
        }
    }
    if best < base * 1.05 || best_a.abs() < 0.2 {
        return 0.0;
    }
    (best_a * 10.0).round() / 10.0
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Tone and colour

/// Levels stretch (0.5 % / 99.5 % of luminance, one scale for all channels so colour stays), a small saturation lift and a light
/// sharpen.
pub fn auto_enhance(src: &Rgba) -> Rgba {
    let mut hist = [0u32; 256];
    for p in src.data.chunks_exact(4) {
        hist[luma(p[0], p[1], p[2]) as usize] += 1;
    }
    let n: u32 = hist.iter().sum();
    let quant = |q: f64| -> usize {
        let target = (n as f64 * q).ceil().max(1.0) as u32;
        let mut acc = 0;
        for (v, &k) in hist.iter().enumerate() {
            acc += k;
            if acc >= target {
                return v;
            }
        }
        255
    };
    let (lo, hi) = (quant(0.005) as f32, quant(0.995) as f32);
    let mut lut = [0u8; 256];
    for (v, o) in lut.iter_mut().enumerate() {
        *o = if hi - lo >= 8.0 {
            let scale = (255.0 / (hi - lo)).min(4.0);
            ((v as f32 - lo) * scale).round().clamp(0.0, 255.0) as u8
        } else {
            v as u8
        };
    }
    let mut out = map_lut(src, &lut);
    // Saturation x 1.1 around the luminance.
    for p in out.data.chunks_exact_mut(4) {
        let l = luma(p[0], p[1], p[2]) as i32;
        for c in &mut p[..3] {
            let v = *c as i32;
            *c = (v + (((v - l) * 26 + 128) >> 8)).clamp(0, 255) as u8;
        }
    }
    unsharp(&out, 0.35)
}

/// Gray like Android's `ColorMatrix.setSaturation(0)` (0.213 / 0.715 / 0.072), then contrast 1.2 around 128.
pub fn grayscale(src: &Rgba) -> Rgba {
    let mut lut = [0u8; 256];
    for (v, o) in lut.iter_mut().enumerate() {
        *o = ((v as f32 - 128.0) * 1.2 + 128.0).round().clamp(0.0, 255.0) as u8;
    }
    let mut out = src.data.clone();
    for p in out.chunks_exact_mut(4) {
        let l = (p[0] as u32 * 218 + p[1] as u32 * 732 + p[2] as u32 * 74 + 512) >> 10;
        let v = lut[l.min(255) as usize];
        p[0] = v;
        p[1] = v;
        p[2] = v;
        p[3] = 255;
    }
    Rgba {
        w: src.w,
        h: src.h,
        data: out,
    }
}

/// Brighter with the shadows lifted (gamma 0.7 on luminance), colours kept: every channel gets the same gain, limited so no
/// channel clips, so highlights do not turn into flat white blocks.
pub fn lighten(src: &Rgba) -> Rgba {
    // Gain in 8.8 fixed point by luminance, and the largest gain that keeps a channel of value m at or under 255.
    let mut gain = [0u32; 256];
    for (l, g) in gain.iter_mut().enumerate() {
        let lf = (l.max(1)) as f32 / 255.0;
        *g = (lf.powf(0.7) / lf * 256.0).round() as u32;
    }
    let mut limit = [u32::MAX; 256];
    for (m, lim) in limit.iter_mut().enumerate().skip(1) {
        *lim = 255 * 256 / m as u32;
    }
    let mut out = src.data.clone();
    for p in out.chunks_exact_mut(4) {
        let l = luma(p[0], p[1], p[2]).min(255) as usize;
        let m = p[0].max(p[1]).max(p[2]) as usize;
        let g = gain[l].min(limit[m]);
        for c in &mut p[..3] {
            *c = ((*c as u32 * g + 128) >> 8).min(255) as u8;
        }
        p[3] = 255;
    }
    Rgba {
        w: src.w,
        h: src.h,
        data: out,
    }
}

/// Bilinear sampling positions between cell centres, as `enhance.rs` lays them out: `(cell a, cell b, weight of b)` per pixel.
fn cell_axis(n: usize, cs: f32, cells: usize) -> Vec<(usize, usize, f32)> {
    (0..n)
        .map(|i| {
            let p = ((i as f32 + 0.5) / cs - 0.5).max(0.0);
            let a = (p.floor() as usize).min(cells - 1);
            (a, (a + 1).min(cells - 1), (p - a as f32).clamp(0.0, 1.0))
        })
        .collect()
}

/// Evens out the light on the paper (shadows, a dim corner) with the paper-light model of the scan filters, but otherwise keeps
/// colours and contrast: each channel is multiplied by how much darker the paper is there than the best-lit paper.
/// A picture that is not a page comes back unchanged.
pub fn remove_shadows(src: &Rgba) -> Rgba {
    let (w, h) = (src.w, src.h);
    let Some((cs, gw, gh, bg, paper)) = paper_light(&src.data, w, h) else {
        return opaque(src.clone());
    };
    if paper < 0.3 {
        return opaque(src.clone());
    }
    // The lit paper: per-channel median of the brightest tenth of the cells.
    let lum = |c: [f32; 3]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    let mut order: Vec<usize> = (0..bg.len()).collect();
    order.sort_by(|&a, &b| lum(bg[b]).total_cmp(&lum(bg[a])));
    let top = &order[..(order.len() / 10).max(1)];
    let mut target = [0f32; 3];
    for (c, t) in target.iter_mut().enumerate() {
        let mut v: Vec<f32> = top.iter().map(|&i| bg[i][c]).collect();
        v.sort_by(f32::total_cmp);
        *t = v[v.len() / 2];
    }
    let gains: Vec<[f32; 3]> = bg
        .iter()
        .map(|b| [0, 1, 2].map(|c| (target[c] / b[c].max(0.04)).clamp(0.85, 3.5)))
        .collect();
    let xs = cell_axis(w, cs as f32, gw);
    let ys = cell_axis(h, cs as f32, gh);
    let mut row_gain = vec![[0f32; 3]; gw];
    let mut out = src.data.clone();
    for (y, row) in out.chunks_exact_mut(w * 4).enumerate() {
        let (y0, y1, fy) = ys[y];
        for (gx, rg) in row_gain.iter_mut().enumerate() {
            let (a, b) = (gains[y0 * gw + gx], gains[y1 * gw + gx]);
            *rg = [0, 1, 2].map(|c| a[c] + (b[c] - a[c]) * fy);
        }
        for (p, &(x0, x1, fx)) in row.chunks_exact_mut(4).zip(&xs) {
            let (a, b) = (row_gain[x0], row_gain[x1]);
            for c in 0..3 {
                let g = a[c] + (b[c] - a[c]) * fx;
                p[c] = (p[c] as f32 * g + 0.5).min(255.0) as u8;
            }
            p[3] = 255;
        }
    }
    Rgba { w, h, data: out }
}

/// Removes glare: small blown-out, near-white, colourless spots brighter than the paper around them are blended down to the
/// local paper colour with a feathered edge. Only the part of a pixel above the paper is taken away, so ink next to (or inside)
/// a spot keeps its darkness.
pub fn remove_glare(src: &Rgba) -> Rgba {
    let (w, h) = (src.w, src.h);
    if w < 16 || h < 16 {
        return opaque(src.clone());
    }
    // Work on a copy with a long side of about 400.
    let s = (400.0 / w.max(h) as f32).min(1.0);
    let (sw, sh) = (
        ((w as f32 * s).round() as usize).max(1),
        ((h as f32 * s).round() as usize).max(1),
    );
    let small = resize_rgba_area(src, sw, sh);
    // The paper: per cell and channel the upper quartile (paper between the ink), then the median of the 13 x 13 cells around it
    // (a spot covering under half of that window, up to about a quarter of the picture across, drops out), then a 3 x 3 smoothing.
    let cs = (sw.max(sh) / 40).max(2);
    let (gw, gh) = (sw.div_ceil(cs), sh.div_ceil(cs));
    let mut grid = vec![vec![0f32; gw * gh]; 3];
    let mut buf: Vec<u8> = Vec::with_capacity(cs * cs);
    for gy in 0..gh {
        for gx in 0..gw {
            for (c, gc) in grid.iter_mut().enumerate() {
                buf.clear();
                for y in gy * cs..((gy + 1) * cs).min(sh) {
                    for x in gx * cs..((gx + 1) * cs).min(sw) {
                        buf.push(small.data[(y * sw + x) * 4 + c]);
                    }
                }
                let k = buf.len() * 3 / 4;
                buf.select_nth_unstable(k);
                gc[gy * gw + gx] = buf[k] as f32;
            }
        }
    }
    let mut win: Vec<f32> = Vec::with_capacity(169);
    for gc in grid.iter_mut() {
        let mut med = vec![0f32; gw * gh];
        for y in 0..gh {
            for x in 0..gw {
                win.clear();
                for yy in y.saturating_sub(6)..(y + 7).min(gh) {
                    win.extend_from_slice(
                        &gc[yy * gw + x.saturating_sub(6)..yy * gw + (x + 7).min(gw)],
                    );
                }
                let k = win.len() / 2;
                win.select_nth_unstable_by(k, f32::total_cmp);
                med[y * gw + x] = win[k];
            }
        }
        let mut sm = vec![0f32; gw * gh];
        for y in 0..gh {
            for x in 0..gw {
                let (mut acc, mut n) = (0f32, 0f32);
                for yy in y.saturating_sub(1)..(y + 2).min(gh) {
                    for xx in x.saturating_sub(1)..(x + 2).min(gw) {
                        acc += med[yy * gw + xx];
                        n += 1.0;
                    }
                }
                sm[y * gw + x] = acc / n;
            }
        }
        *gc = sm;
    }
    let paper_at = |xs: &(usize, usize, f32), ys: &(usize, usize, f32)| -> [f32; 3] {
        let (x0, x1, fx) = *xs;
        let (y0, y1, fy) = *ys;
        [0, 1, 2].map(|c| {
            let g = &grid[c];
            let top = g[y0 * gw + x0] + (g[y0 * gw + x1] - g[y0 * gw + x0]) * fx;
            let bot = g[y1 * gw + x0] + (g[y1 * gw + x1] - g[y1 * gw + x0]) * fx;
            top + (bot - top) * fy
        })
    };
    // Glare mask on the small copy: well above the paper, near white, colourless.
    let sxs = cell_axis(sw, cs as f32, gw);
    let sys = cell_axis(sh, cs as f32, gh);
    let mut mask = Gray::new(sw, sh);
    let mut any = false;
    for (y, sy) in sys.iter().enumerate() {
        for (x, sx) in sxs.iter().enumerate() {
            let p = &small.data[(y * sw + x) * 4..(y * sw + x) * 4 + 3];
            let pp = paper_at(sx, sy);
            let lp = 0.299 * pp[0] + 0.587 * pp[1] + 0.114 * pp[2];
            let l = luma(p[0], p[1], p[2]) as f32;
            let sat = (p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2])) as f32;
            let m = smoothstep(6.0, 24.0, l - lp)
                * smoothstep(175.0, 215.0, l)
                * (1.0 - smoothstep(25.0, 50.0, sat));
            if m > 0.0 {
                any = true;
            }
            mask.data[y * sw + x] = (m * 255.0).round() as u8;
        }
    }
    if !any {
        return opaque(src.clone());
    }
    // Feather: grow a little, then blur.
    let mask = gaussian5(&gaussian5(&dilate(&mask, 3)));
    let full = if (sw, sh) == (w, h) {
        mask
    } else {
        resize_bilinear(&mask, w, h)
    };
    let scale = sw as f32 / w as f32;
    let fcs = cs as f32 / scale;
    let xs = cell_axis(w, fcs, gw);
    let ys = cell_axis(h, fcs, gh);
    let mut out = src.data.clone();
    for (y, row) in out.chunks_exact_mut(w * 4).enumerate() {
        let mrow = &full.data[y * w..(y + 1) * w];
        for (x, p) in row.chunks_exact_mut(4).enumerate() {
            p[3] = 255;
            let m = mrow[x];
            if m == 0 {
                continue;
            }
            let m = m as f32 / 255.0;
            let pp = paper_at(&xs[x], &ys[y]);
            for c in 0..3 {
                let v = p[c] as f32;
                p[c] = (v - m * (v - pp[c]).max(0.0) + 0.5) as u8;
            }
        }
    }
    Rgba { w, h, data: out }
}

/// Brightness (-1..1, adds up to +-128 levels), contrast (-1..1: 0 flat, 1 none, 3 strong, around 128) and sharpness (0..1,
/// unsharp mask with an amount of up to 2).
pub fn adjust(src: &Rgba, brightness: f32, contrast: f32, sharpness: f32) -> Rgba {
    let (b, c, s) = (
        brightness.clamp(-1.0, 1.0),
        contrast.clamp(-1.0, 1.0),
        sharpness.clamp(0.0, 1.0),
    );
    let mut out = if b != 0.0 || c != 0.0 {
        let k = if c >= 0.0 { 1.0 + 2.0 * c } else { 1.0 + c };
        let mut lut = [0u8; 256];
        for (v, o) in lut.iter_mut().enumerate() {
            *o = ((v as f32 - 128.0) * k + 128.0 + b * 128.0)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
        map_lut(src, &lut)
    } else {
        opaque(src.clone())
    };
    if s > 0.0 {
        out = unsharp(&out, s * 2.0);
    }
    out
}

/// One of the scan filters.
pub fn apply_filter(src: &Rgba, f: ScanFilter) -> Rgba {
    let (w, h) = (src.w, src.h);
    let wrap = |data: Vec<u8>| Rgba { w, h, data };
    match f {
        ScanFilter::Original => opaque(src.clone()),
        ScanFilter::AutoEnhance => auto_enhance(src),
        ScanFilter::MagicColor => wrap(magic_color(&src.data, w, h)),
        ScanFilter::CleanPaper => wrap(clean_paper(&src.data, w, h, false)),
        ScanFilter::BlackWhite => wrap(clean_paper(&src.data, w, h, true)),
        ScanFilter::Whiteboard => wrap(whiteboard(&src.data, w, h)),
        ScanFilter::Gray => grayscale(src),
        ScanFilter::Lighten => lighten(src),
    }
}

/// The whole editor: quarter turn, perspective crop (skipped for the full frame), cap to `max_side`, deskew, shadows, glare,
/// filter, then brightness / contrast / sharpness.
pub fn process(src: &Rgba, p: &EditParams) -> Rgba {
    let mut cur = rotate90_owned(src.clone(), p.rotation);
    cur = if is_full_frame(&p.corners) {
        cap_owned(cur, p.max_side)
    } else {
        warp_perspective(&cur, p.corners, p.max_side)
    };
    if p.deskew {
        let a = deskew_angle(&cur);
        if a != 0.0 {
            cur = rotate_by(&cur, a);
        }
    }
    if p.remove_shadows {
        cur = remove_shadows(&cur);
    }
    if p.remove_glare {
        cur = remove_glare(&cur);
    }
    if p.filter != ScanFilter::Original {
        cur = apply_filter(&cur, p.filter);
    }
    if p.brightness != 0.0 || p.contrast != 0.0 || p.sharpness > 0.0 {
        cur = adjust(&cur, p.brightness, p.contrast, p.sharpness);
    }
    cur
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(w: usize, h: usize, c: [u8; 3]) -> Rgba {
        let mut img = Rgba::new(w, h);
        for p in img.data.chunks_exact_mut(4) {
            p[..3].copy_from_slice(&c);
        }
        img
    }

    fn fill(img: &mut Rgba, x0: usize, y0: usize, x1: usize, y1: usize, c: [u8; 3]) {
        for y in y0..y1.min(img.h) {
            for x in x0..x1.min(img.w) {
                let i = (y * img.w + x) * 4;
                img.data[i..i + 3].copy_from_slice(&c);
            }
        }
    }

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }
    }

    fn noise(w: usize, h: usize, seed: u64) -> Rgba {
        let mut r = Lcg(seed);
        let mut img = Rgba::new(w, h);
        for p in img.data.chunks_exact_mut(4) {
            for c in &mut p[..3] {
                *c = (r.next() & 255) as u8;
            }
        }
        img
    }

    fn lum_at(img: &Rgba, x: usize, y: usize) -> u32 {
        let p = img.px(x, y);
        luma(p[0], p[1], p[2])
    }

    fn mean_lum(img: &Rgba, x0: usize, y0: usize, x1: usize, y1: usize) -> f32 {
        let mut s = 0u64;
        for y in y0..y1 {
            for x in x0..x1 {
                s += lum_at(img, x, y) as u64;
            }
        }
        s as f32 / ((x1 - x0) * (y1 - y0)) as f32
    }

    /// A page with lines of word-like black bars.
    fn text_page(w: usize, h: usize) -> Rgba {
        let mut img = page(w, h, [245, 245, 240]);
        let mut r = Lcg(7);
        let mut y = 60;
        while y + 12 < h - 50 {
            let mut x = 60;
            while x < w - 60 {
                let len = 20 + (r.next() % 40) as usize;
                fill(&mut img, x, y, (x + len).min(w - 60), y + 10, [20, 20, 25]);
                x += len + 10;
            }
            y += 32;
        }
        img
    }

    #[test]
    fn rotate90_positions_and_round_trip() {
        // 3 x 2, each pixel its own colour.
        let mut img = Rgba::new(3, 2);
        for (i, p) in img.data.chunks_exact_mut(4).enumerate() {
            p[0] = i as u8 * 10;
        }
        let r = rotate90(&img, 90);
        assert_eq!((r.w, r.h), (2, 3));
        // Clockwise: the top-left goes to the top-right, the bottom-left to the top-left.
        assert_eq!(r.px(1, 0)[0], 0);
        assert_eq!(r.px(0, 0)[0], 30);
        assert_eq!(r.px(1, 2)[0], 20);
        let r270 = rotate90(&img, 270);
        assert_eq!((r270.w, r270.h), (2, 3));
        assert_eq!(r270.px(0, 2)[0], 0); // top-left goes to the bottom-left
        assert!(rotate90(&r, 270) == img);
        assert!(rotate90(&rotate90(&img, 180), 180) == img);
        assert!(rotate90(&rotate90(&rotate90(&rotate90(&img, 90), 90), 90), 90) == img);
        assert!(rotate90(&img, -90) == r270);
        let big = noise(150, 70, 3);
        assert!(rotate90(&rotate90(&big, 90), -90) == big);
    }

    #[test]
    fn warp_recovers_a_known_quad() {
        // Render a 200 x 100 page (white, black box over its middle half) into a 400 x 300 photo through a known quad.
        let quad = [(60.0, 40.0), (330.0, 70.0), (310.0, 230.0), (80.0, 200.0)];
        let rect = [(0.0, 0.0), (200.0, 0.0), (200.0, 100.0), (0.0, 100.0)];
        let to_page = homography(quad, rect).unwrap();
        let mut photo = page(400, 300, [100, 100, 100]);
        for y in 0..300 {
            for x in 0..400 {
                let (xc, yc) = (x as f64 + 0.5, y as f64 + 0.5);
                let d = to_page[6] * xc + to_page[7] * yc + 1.0;
                let u = (to_page[0] * xc + to_page[1] * yc + to_page[2]) / d;
                let v = (to_page[3] * xc + to_page[4] * yc + to_page[5]) / d;
                if (0.0..200.0).contains(&u) && (0.0..100.0).contains(&v) {
                    let black = (50.0..150.0).contains(&u) && (25.0..75.0).contains(&v);
                    fill(
                        &mut photo,
                        x,
                        y,
                        x + 1,
                        y + 1,
                        if black { [0, 0, 0] } else { [255, 255, 255] },
                    );
                }
            }
        }
        let corners = quad.map(|(x, y)| ((x / 400.0) as f32, (y / 300.0) as f32));
        let out = warp_perspective(&photo, corners, 0);
        assert_eq!((out.w, out.h), (272, 161));
        let at = |fx: f32, fy: f32| {
            lum_at(
                &out,
                (fx * out.w as f32) as usize,
                (fy * out.h as f32) as usize,
            )
        };
        for (fx, fy) in [(0.5, 0.5), (0.3, 0.3), (0.7, 0.7), (0.3, 0.7)] {
            assert!(
                at(fx, fy) < 10,
                "inside the box at {fx},{fy}: {}",
                at(fx, fy)
            );
        }
        for (fx, fy) in [(0.1, 0.1), (0.9, 0.9), (0.1, 0.9), (0.9, 0.1), (0.5, 0.1)] {
            assert!(at(fx, fy) > 245, "paper at {fx},{fy}: {}", at(fx, fy));
        }
        // The box's left edge sits at a quarter of the width.
        let y = out.h / 2;
        let edge = (0..out.w).find(|&x| lum_at(&out, x, y) < 128).unwrap() as f32;
        assert!((edge - 0.25 * out.w as f32).abs() <= 2.0, "edge at {edge}");
        let top = (0..out.h)
            .find(|&yy| lum_at(&out, out.w / 2, yy) < 128)
            .unwrap() as f32;
        assert!(
            (top - 0.25 * out.h as f32).abs() <= 2.0,
            "top edge at {top}"
        );
        // A cap keeps the aspect.
        let capped = warp_perspective(&photo, corners, 100);
        assert_eq!((capped.w, capped.h), (100, 59));
        // Tiny quads still give 32 px.
        let tiny = warp_perspective(
            &photo,
            [(0.5, 0.5), (0.51, 0.5), (0.51, 0.51), (0.5, 0.51)],
            0,
        );
        assert_eq!((tiny.w, tiny.h), (32, 32));
    }

    #[test]
    fn full_frame_warp_is_identity_and_caps() {
        let img = noise(120, 80, 11);
        assert!(warp_perspective(&img, FULL_FRAME, 0) == img);
        assert!(warp_perspective(&img, FULL_FRAME, 500) == img);
        let c = warp_perspective(&img, FULL_FRAME, 60);
        assert_eq!((c.w, c.h), (60, 40));
        // Area averaging: a 2 x 2 checker of 0 / 200 halves to a flat 100.
        let mut chk = Rgba::new(64, 64);
        for y in 0..64 {
            for x in 0..64 {
                let v = if (x + y) % 2 == 0 { 0 } else { 200 };
                fill(&mut chk, x, y, x + 1, y + 1, [v, v, v]);
            }
        }
        let half = warp_perspective(&chk, FULL_FRAME, 32);
        assert!(half
            .data
            .chunks_exact(4)
            .all(|p| p[0] == 100 && p[3] == 255));
    }

    #[test]
    fn deskew_finds_a_known_tilt() {
        let level = text_page(800, 600);
        assert_eq!(deskew_angle(&level), 0.0);
        let tilted = rotate_by(&level, 3.0);
        let a = deskew_angle(&tilted);
        assert!((a + 3.0).abs() <= 0.3, "found {a}");
        let tilted = rotate_by(&level, -2.0);
        let a = deskew_angle(&tilted);
        assert!((a - 2.0).abs() <= 0.3, "found {a}");
        // Big photos are worked on downscaled.
        let big = rotate_by(&text_page(2000, 1500), 4.5);
        let a = deskew_angle(&big);
        assert!((a + 4.5).abs() <= 0.3, "found {a}");
        // Straightening with the answer gives a level page again.
        let back = rotate_by(&tilted, deskew_angle(&tilted));
        assert_eq!(deskew_angle(&back), 0.0);
    }

    #[test]
    fn deskew_is_zero_without_text() {
        assert_eq!(deskew_angle(&page(600, 400, [240, 240, 235])), 0.0);
        assert_eq!(deskew_angle(&noise(600, 400, 5)), 0.0);
        // A plain page with faint grain.
        let mut grain = page(600, 400, [230, 230, 230]);
        let mut r = Lcg(9);
        for p in grain.data.chunks_exact_mut(4) {
            let d = (r.next() % 9) as u8;
            p[0] -= d;
            p[1] -= d;
            p[2] -= d;
        }
        assert_eq!(deskew_angle(&grain), 0.0);
    }

    #[test]
    fn rotate_by_round_trip_and_fill() {
        // Smooth content (bilinear twice blurs a little), with a few blocks.
        let mut img = Rgba::new(300, 200);
        for y in 0..200 {
            for x in 0..300 {
                fill(
                    &mut img,
                    x,
                    y,
                    x + 1,
                    y + 1,
                    [(x * 255 / 300) as u8, (y * 255 / 200) as u8, 128],
                );
            }
        }
        fill(&mut img, 100, 60, 180, 120, [250, 20, 20]);
        let back = rotate_by(&rotate_by(&img, 7.0), -7.0);
        let mut diff = 0u64;
        let mut n = 0u64;
        for y in 50..150 {
            for x in 75..225 {
                let (a, b) = (img.px(x, y), back.px(x, y));
                for c in 0..3 {
                    diff += (a[c] as i32 - b[c] as i32).unsigned_abs() as u64;
                    n += 1;
                }
            }
        }
        assert!(
            (diff as f64 / n as f64) < 4.0,
            "mean diff {}",
            diff as f64 / n as f64
        );
        // Uncovered corners get the border colour.
        let p = page(200, 100, [200, 190, 180]);
        let r = rotate_by(&p, 20.0);
        assert_eq!(r.px(0, 0), [200, 190, 180, 255]);
        assert_eq!(r.px(199, 99), [200, 190, 180, 255]);
        // Clockwise for positive angles: a dot right of the centre moves down.
        let mut dot = page(101, 101, [255, 255, 255]);
        fill(&mut dot, 88, 48, 93, 53, [0, 0, 0]);
        let r = rotate_by(&dot, 90.0);
        assert!(lum_at(&r, 50, 90) < 60, "dot not below the centre");
        assert!(lum_at(&r, 90, 50) > 200);
    }

    #[test]
    fn grayscale_is_neutral() {
        let g = grayscale(&noise(64, 64, 1));
        assert!(g
            .data
            .chunks_exact(4)
            .all(|p| p[0] == p[1] && p[1] == p[2] && p[3] == 255));
        // Contrast 1.2 around 128.
        let g = grayscale(&page(4, 4, [200, 200, 200]));
        assert_eq!(g.px(0, 0)[0], 214);
        let g = grayscale(&page(4, 4, [50, 50, 50]));
        assert_eq!(g.px(0, 0)[0], 34);
    }

    #[test]
    fn lighten_brightens_and_keeps_white_and_colour() {
        let src = noise(80, 80, 21);
        let out = lighten(&src);
        assert!(mean_lum(&out, 0, 0, 80, 80) > mean_lum(&src, 0, 0, 80, 80) + 10.0);
        assert_eq!(
            lighten(&page(4, 4, [255, 255, 255])).px(0, 0),
            [255, 255, 255, 255]
        );
        // Shadows lifted, hue kept, no channel clipped flat.
        let p = lighten(&page(4, 4, [60, 30, 20])).px(0, 0);
        assert!(p[0] > 75 && p[0] < 255);
        let ratio = p[1] as f32 / p[0] as f32;
        assert!((ratio - 0.5).abs() < 0.03, "{p:?}");
        let p = lighten(&page(4, 4, [240, 120, 60])).px(0, 0);
        assert!(
            p[0] >= 250 && (p[1] as f32 / p[0] as f32 - 0.5).abs() < 0.03,
            "{p:?}"
        );
    }

    #[test]
    fn auto_enhance_stretches() {
        let mut img = Rgba::new(100, 100);
        for y in 0..100 {
            for x in 0..100 {
                let v = 80 + x as u8;
                fill(&mut img, x, y, x + 1, y + 1, [v, v, (v as f32 * 0.9) as u8]);
            }
        }
        let out = auto_enhance(&img);
        let lums: Vec<u32> = (0..100).map(|x| lum_at(&out, x, 50)).collect();
        assert!(lums[2] < 15, "dark end {}", lums[2]);
        assert!(lums[97] > 240, "light end {}", lums[97]);
        // Colour stays: blue is still the lowest channel in the middle.
        let p = out.px(50, 50);
        assert!(p[2] < p[0] && p[2] < p[1]);
    }

    #[test]
    fn remove_glare_flattens_a_spot_and_keeps_text() {
        let mut img = page(200, 200, [150, 150, 150]);
        // A glare spot, radius 22, with a soft rim.
        for y in 0..200 {
            for x in 0..200 {
                let d = ((x as f32 - 90.0).powi(2) + (y as f32 - 100.0).powi(2)).sqrt();
                if d < 22.0 {
                    let t = ((22.0 - d) / 4.0).clamp(0.0, 1.0);
                    let v = (150.0 + 100.0 * t) as u8;
                    fill(&mut img, x, y, x + 1, y + 1, [v, v, v]);
                }
            }
        }
        // A text bar right next to it, and one far away.
        fill(&mut img, 115, 95, 175, 105, [20, 20, 20]);
        fill(&mut img, 20, 20, 80, 30, [20, 20, 20]);
        let out = remove_glare(&img);
        assert!(
            lum_at(&out, 90, 100) < 175,
            "spot centre still {}",
            lum_at(&out, 90, 100)
        );
        assert!(mean_lum(&out, 80, 90, 100, 110) < 175.0);
        for x in 115..175 {
            assert!(
                lum_at(&out, x, 100) <= 30,
                "bar at {x}: {}",
                lum_at(&out, x, 100)
            );
        }
        assert!(lum_at(&out, 50, 25) <= 25);
        // Paper away from the spot is untouched.
        assert!((lum_at(&out, 170, 170) as i32 - 150).abs() <= 2);
        // A page without glare comes back unchanged.
        let plain = text_page(300, 200);
        assert!(remove_glare(&plain) == plain, "plain page changed");
    }

    #[test]
    fn remove_shadows_evens_the_light_and_keeps_hue() {
        let (w, h) = (300, 240);
        let mut img = text_page(w, h);
        let patch = [200u8, 60, 50];
        fill(&mut img, 40, 120, 80, 160, patch);
        fill(&mut img, 220, 120, 260, 160, patch);
        // Soft shadow over the right half: light falls from 1.0 to 0.55 between x 130 and 170.
        for y in 0..h {
            for x in 0..w {
                let k = 1.0 - 0.45 * ((x as f32 - 130.0) / 40.0).clamp(0.0, 1.0);
                let i = (y * w + x) * 4;
                for c in 0..3 {
                    img.data[i + c] = (img.data[i + c] as f32 * k).round() as u8;
                }
            }
        }
        // Paper strips between the text lines (y 40..55 holds no text).
        let lit_before = mean_lum(&img, 20, 40, 100, 55);
        let dark_before = mean_lum(&img, 200, 40, 280, 55);
        let out = remove_shadows(&img);
        let lit_after = mean_lum(&out, 20, 40, 100, 55);
        let dark_after = mean_lum(&out, 200, 40, 280, 55);
        assert!((lit_before - dark_before) > 80.0);
        assert!(
            (lit_after - dark_after).abs() < 15.0,
            "lit {lit_after} shadow {dark_after}"
        );
        assert!(
            (lit_after - lit_before).abs() < 8.0,
            "lit paper changed: {lit_before} -> {lit_after}"
        );
        // The patch in the shadow keeps its hue and comes back near the lit patch.
        let q = out.px(240, 140);
        let lit = out.px(60, 140);
        assert!((q[1] as f32 / q[0] as f32 - 0.3).abs() < 0.05, "{q:?}");
        assert!((q[2] as f32 / q[0] as f32 - 0.25).abs() < 0.05, "{q:?}");
        assert!((q[0] as i32 - lit[0] as i32).abs() < 30, "{q:?} vs {lit:?}");
        // Text in the shadow stays dark.
        assert!(lum_at(&out, 230, 65) < 60);
        // Not a page: unchanged.
        let n = noise(100, 100, 4);
        assert!(remove_shadows(&n) == n);
    }

    #[test]
    fn adjust_directions_and_sharpness() {
        let img = page(32, 32, [100, 120, 140]);
        assert!(
            mean_lum(&adjust(&img, 0.3, 0.0, 0.0), 0, 0, 32, 32)
                > mean_lum(&img, 0, 0, 32, 32) + 20.0
        );
        assert!(
            mean_lum(&adjust(&img, -0.3, 0.0, 0.0), 0, 0, 32, 32)
                < mean_lum(&img, 0, 0, 32, 32) - 20.0
        );
        let mut two = page(32, 32, [90, 90, 90]);
        fill(&mut two, 16, 0, 32, 32, [170, 170, 170]);
        let more = adjust(&two, 0.0, 0.5, 0.0);
        assert!(lum_at(&more, 30, 5) as i32 - lum_at(&more, 2, 5) as i32 > 80 + 40);
        let less = adjust(&two, 0.0, -0.5, 0.0);
        assert!((lum_at(&less, 30, 5) as i32 - lum_at(&less, 2, 5) as i32) < 60);
        // Sharpness: a soft edge gets steeper.
        let mut soft = page(64, 16, [60, 60, 60]);
        for x in 28..36 {
            let v = 60 + ((x - 27) * 15) as u8;
            fill(&mut soft, x, 0, x + 1, 16, [v, v, v]);
        }
        fill(&mut soft, 36, 0, 64, 16, [180, 180, 180]);
        let sharp = adjust(&soft, 0.0, 0.0, 0.8);
        let span = |img: &Rgba| {
            let row: Vec<u32> = (20..44).map(|x| lum_at(img, x, 8)).collect();
            *row.iter().max().unwrap() as i32 - *row.iter().min().unwrap() as i32
        };
        assert!(
            span(&sharp) > span(&soft) + 10,
            "{} vs {}",
            span(&sharp),
            span(&soft)
        );
        assert!(adjust(&soft, 0.0, 0.0, 0.0) == soft);
    }

    #[test]
    fn apply_filter_covers_every_filter() {
        let img = text_page(120, 100);
        for f in [
            ScanFilter::Original,
            ScanFilter::AutoEnhance,
            ScanFilter::MagicColor,
            ScanFilter::CleanPaper,
            ScanFilter::Gray,
            ScanFilter::BlackWhite,
            ScanFilter::Whiteboard,
            ScanFilter::Lighten,
        ] {
            let o = apply_filter(&img, f);
            assert_eq!((o.w, o.h, o.data.len()), (120, 100, 120 * 100 * 4), "{f:?}");
            assert!(o.data.chunks_exact(4).all(|p| p[3] == 255), "{f:?}");
        }
        let bw = apply_filter(&img, ScanFilter::BlackWhite);
        assert!(bw.data.chunks_exact(4).all(|p| p[0] == 0 || p[0] == 255));
    }

    #[test]
    fn process_defaults_and_cap() {
        let img = noise(90, 60, 8);
        assert!(process(&img, &EditParams::default()) == img);
        let p = EditParams {
            max_side: 45,
            ..Default::default()
        };
        let o = process(&img, &p);
        assert_eq!((o.w, o.h), (45, 30));
        let p = EditParams {
            rotation: 90,
            max_side: 30,
            ..Default::default()
        };
        let o = process(&img, &p);
        assert_eq!((o.w, o.h), (20, 30));
        let p = EditParams {
            corners: [(0.1, 0.1), (0.9, 0.1), (0.9, 0.9), (0.1, 0.9)],
            max_side: 50,
            deskew: true,
            remove_shadows: true,
            remove_glare: true,
            filter: ScanFilter::MagicColor,
            brightness: 0.1,
            contrast: 0.1,
            sharpness: 0.3,
            ..Default::default()
        };
        let o = process(&text_page(400, 300), &p);
        assert_eq!((o.w, o.h), (50, 38));
    }

    /// `cargo test --release -p documents-core bench_process -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_process_12mp() {
        let mut img = rotate_by(&text_page(4000, 3000), 2.5);
        for y in 0..3000 {
            for x in 2000..4000 {
                let i = (y * 4000 + x) * 4;
                for c in 0..3 {
                    img.data[i + c] = (img.data[i + c] as u32 * 7 / 10) as u8;
                }
            }
        }
        let t = std::time::Instant::now();
        let a = deskew_angle(&img);
        eprintln!("deskew_angle: {:?} ({a})", t.elapsed());
        for (name, f) in [
            ("rotate_by", 0),
            ("remove_shadows", 1),
            ("remove_glare", 2),
            ("auto_enhance", 3),
            ("warp", 4),
            ("adjust", 5),
        ] {
            let t = std::time::Instant::now();
            let _ = match f {
                0 => rotate_by(&img, a),
                1 => remove_shadows(&img),
                2 => remove_glare(&img),
                3 => auto_enhance(&img),
                4 => warp_perspective(
                    &img,
                    [(0.05, 0.04), (0.96, 0.06), (0.94, 0.95), (0.03, 0.97)],
                    0,
                ),
                _ => adjust(&img, 0.1, 0.1, 0.5),
            };
            eprintln!("{name}: {:?}", t.elapsed());
        }
        for filter in [ScanFilter::MagicColor, ScanFilter::BlackWhite] {
            let p = EditParams {
                corners: [(0.05, 0.04), (0.96, 0.06), (0.94, 0.95), (0.03, 0.97)],
                deskew: true,
                remove_shadows: true,
                filter,
                ..Default::default()
            };
            let t = std::time::Instant::now();
            let o = process(&img, &p);
            eprintln!(
                "process ({filter:?}, warp + deskew + shadows) -> {}x{}: {:?}",
                o.w,
                o.h,
                t.elapsed()
            );
        }
    }
}
