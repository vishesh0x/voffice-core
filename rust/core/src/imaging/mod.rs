//! Image processing for the scanner, in pure Rust: replaces the OpenCV calls the app made (document edge detection, shadow
//! removal, black-and-white clean-up). Only the handful of operations the app needs are implemented, and each one follows the
//! OpenCV behaviour closely enough that results can be compared against it (see `tests/imaging_parity.py` in the repo docs).

mod contour;
mod edit;
mod enhance;
mod filter;
mod scan;
mod table;

pub use contour::{approx_poly_dp_closed, arc_length_closed, contour_area, find_contours, is_convex, Pt};
pub use filter::{adaptive_threshold_gauss, canny, close, dilate, erode, gaussian5, median_blur, otsu_threshold, threshold};
pub use edit::{
    adjust, apply_filter, auto_enhance, deskew_angle, grayscale, lighten, process, remove_glare, remove_shadows, rotate90, rotate_by,
    warp_perspective, EditParams, Rgba, ScanFilter,
};
pub use enhance::{clean_paper, magic_color, scan_kind, whiteboard, ScanKind};
pub use scan::{detect_quad, detect_quad_frame, find_quad, Quad};
pub use table::{detect_table_grid, detect_table_grid_rgba, RuleLine, TableCell, TableGrid};

/// 8-bit single-channel image, row-major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Gray {
    pub fn new(w: usize, h: usize) -> Self {
        Gray { w, h, data: vec![0; w * h] }
    }

    pub fn from_vec(w: usize, h: usize, data: Vec<u8>) -> Self {
        assert_eq!(data.len(), w * h, "buffer does not match the size");
        Gray { w, h, data }
    }

    #[inline]
    pub fn at(&self, x: usize, y: usize) -> u8 {
        self.data[y * self.w + x]
    }
}

/// RGBA (4 bytes per pixel) to gray, with OpenCV's fixed-point weights for 0.299 R + 0.587 G + 0.114 B.
pub fn rgba_to_gray(rgba: &[u8], w: usize, h: usize) -> Gray {
    let mut g = Gray::new(w, h);
    for (o, p) in g.data.iter_mut().zip(rgba.chunks_exact(4)) {
        *o = ((p[0] as u32 * 4899 + p[1] as u32 * 9617 + p[2] as u32 * 1868 + 8192) >> 14) as u8;
    }
    g
}

/// One colour channel (0 = R, 1 = G, 2 = B) of an RGBA buffer.
pub fn channel(rgba: &[u8], w: usize, h: usize, c: usize) -> Gray {
    Gray::from_vec(w, h, rgba.chunks_exact(4).map(|p| p[c]).collect())
}

/// Rotates clockwise by 0, 90, 180 or 270 degrees (other angles are treated as 0).
pub fn rotate(g: &Gray, degrees: i32) -> Gray {
    let (w, h) = (g.w, g.h);
    match degrees.rem_euclid(360) {
        90 => {
            let mut o = Gray::new(h, w);
            for y in 0..h {
                for x in 0..w {
                    o.data[x * h + (h - 1 - y)] = g.data[y * w + x];
                }
            }
            o
        }
        180 => Gray { w, h, data: g.data.iter().rev().copied().collect() },
        270 => {
            let mut o = Gray::new(h, w);
            for y in 0..h {
                for x in 0..w {
                    o.data[(w - 1 - x) * h + y] = g.data[y * w + x];
                }
            }
            o
        }
        _ => g.clone(),
    }
}

/// Shrinks (or grows) by area averaging, like `INTER_AREA`.
pub fn resize_area(g: &Gray, nw: usize, nh: usize) -> Gray {
    let (nw, nh) = (nw.max(1), nh.max(1));
    if nw == g.w && nh == g.h {
        return g.clone();
    }
    fn weights(src: usize, dst: usize) -> Vec<Vec<(usize, f32)>> {
        let scale = src as f64 / dst as f64;
        (0..dst)
            .map(|i| {
                let (a, b) = (i as f64 * scale, (i + 1) as f64 * scale);
                let (first, last) = (a.floor() as usize, (b.ceil() as usize).min(src));
                let mut v: Vec<(usize, f32)> = (first..last.max(first + 1))
                    .map(|k| {
                        let overlap = (b.min(k as f64 + 1.0) - a.max(k as f64)).max(0.0);
                        (k.min(src - 1), (overlap / scale) as f32)
                    })
                    .collect();
                let sum: f32 = v.iter().map(|e| e.1).sum();
                if sum > 0.0 {
                    v.iter_mut().for_each(|e| e.1 /= sum);
                }
                v
            })
            .collect()
    }
    let (wx, wy) = (weights(g.w, nw), weights(g.h, nh));
    let mut tmp = vec![0f32; nw * g.h];
    for y in 0..g.h {
        for (x, ws) in wx.iter().enumerate() {
            tmp[y * nw + x] = ws.iter().map(|&(k, wt)| g.data[y * g.w + k] as f32 * wt).sum();
        }
    }
    let mut o = Gray::new(nw, nh);
    for (y, ws) in wy.iter().enumerate() {
        for x in 0..nw {
            let v: f32 = ws.iter().map(|&(k, wt)| tmp[k * nw + x] * wt).sum();
            o.data[y * nw + x] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
    o
}

/// `dst = saturate(round(src * alpha + beta))`.
pub fn convert_scale(g: &Gray, alpha: f64, beta: f64) -> Gray {
    let lut: Vec<u8> = (0..256).map(|v| (v as f64 * alpha + beta).round_ties_even().clamp(0.0, 255.0) as u8).collect();
    Gray { w: g.w, h: g.h, data: g.data.iter().map(|&v| lut[v as usize]).collect() }
}

/// `dst = saturate(round(a * 255 / b))`, 0 where `b` is 0. Uses a 256 x 256 table, so it costs one lookup per pixel.
pub fn divide255(a: &Gray, b: &Gray) -> Gray {
    let mut lut = vec![0u8; 256 * 256];
    for d in 1..256usize {
        for n in 0..256usize {
            lut[d * 256 + n] = ((n as f64 * 255.0) / d as f64).round_ties_even().clamp(0.0, 255.0) as u8;
        }
    }
    Gray { w: a.w, h: a.h, data: a.data.iter().zip(&b.data).map(|(&n, &d)| lut[d as usize * 256 + n as usize]).collect() }
}

/// Enlarges by bilinear interpolation (pixel centres aligned, like OpenCV's `INTER_LINEAR`), in 8-bit fixed point.
pub fn resize_bilinear(g: &Gray, nw: usize, nh: usize) -> Gray {
    let (nw, nh) = (nw.max(1), nh.max(1));
    if nw == g.w && nh == g.h {
        return g.clone();
    }
    let axis = |n: usize, src: usize| -> Vec<(usize, usize, u32)> {
        let scale = src as f64 / n as f64;
        (0..n)
            .map(|i| {
                let p = ((i as f64 + 0.5) * scale - 0.5).max(0.0);
                let a = (p.floor() as usize).min(src - 1);
                (a, (a + 1).min(src - 1), ((p - a as f64).clamp(0.0, 1.0) * 256.0).round() as u32)
            })
            .collect()
    };
    let (xs, ys) = (axis(nw, g.w), axis(nh, g.h));
    let mut o = Gray::new(nw, nh);
    for (y, &(y0, y1, fy)) in ys.iter().enumerate() {
        let (r0, r1) = (&g.data[y0 * g.w..(y0 + 1) * g.w], &g.data[y1 * g.w..(y1 + 1) * g.w]);
        for (dst, &(x0, x1, fx)) in o.data[y * nw..(y + 1) * nw].iter_mut().zip(&xs) {
            let top = r0[x0] as u32 * (256 - fx) + r0[x1] as u32 * fx;
            let bot = r1[x0] as u32 * (256 - fx) + r1[x1] as u32 * fx;
            *dst = ((top * (256 - fy) + bot * fy + 32768) >> 16) as u8;
        }
    }
    o
}

/// Shrinks by an integer factor keeping the brightest pixel of each block (a dilation and a downscale in one step).
pub fn shrink_max(g: &Gray, f: usize) -> Gray {
    let (nw, nh) = (g.w.div_ceil(f), g.h.div_ceil(f));
    let mut o = Gray::new(nw, nh);
    for y in 0..nh {
        for x in 0..nw {
            let mut m = 0u8;
            for yy in y * f..((y + 1) * f).min(g.h) {
                m = g.data[yy * g.w + x * f..yy * g.w + ((x + 1) * f).min(g.w)].iter().fold(m, |a, &b| a.max(b));
            }
            o.data[y * nw + x] = m;
        }
    }
    o
}
