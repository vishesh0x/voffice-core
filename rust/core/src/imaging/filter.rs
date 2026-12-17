//! Filters on [`Gray`] images.

use super::Gray;

/// Mirror at the edge without repeating the edge pixel (OpenCV's BORDER_REFLECT_101).
#[inline]
fn reflect101(i: isize, n: usize) -> usize {
    if n == 1 {
        return 0;
    }
    let n = n as isize;
    let mut i = i;
    while i < 0 || i >= n {
        i = if i < 0 { -i } else { 2 * n - 2 - i };
    }
    i as usize
}

/// 5x5 Gaussian blur with the fixed kernel [1 4 6 4 1] / 16 (what `GaussianBlur(ksize = 5, sigma = 0)` uses).
pub fn gaussian5(g: &Gray) -> Gray {
    const K: [u32; 5] = [16, 64, 96, 64, 16]; // sums to 256
    let (w, h) = (g.w, g.h);
    let mut tmp = vec![0u32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0;
            for (k, kw) in K.iter().enumerate() {
                s += kw * g.data[y * w + reflect101(x as isize + k as isize - 2, w)] as u32;
            }
            tmp[y * w + x] = s;
        }
    }
    let mut o = Gray::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let mut s = 0u64;
            for (k, kw) in K.iter().enumerate() {
                s += *kw as u64 * tmp[reflect101(y as isize + k as isize - 2, h) * w + x] as u64;
            }
            o.data[y * w + x] = ((s + 32768) >> 16) as u8;
        }
    }
    o
}

/// Gaussian blur with any odd kernel size and sigma (sigma <= 0 picks OpenCV's default for the size).
fn gaussian(g: &Gray, ksize: usize, sigma: f64) -> Gray {
    let sigma = if sigma > 0.0 { sigma } else { 0.3 * ((ksize as f64 - 1.0) * 0.5 - 1.0) + 0.8 };
    let r = (ksize / 2) as isize;
    let mut k: Vec<f64> = (-r..=r).map(|i| (-(i * i) as f64 / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f64 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= sum);
    let (w, h) = (g.w, g.h);
    let mut tmp = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            for (i, kw) in k.iter().enumerate() {
                s += kw * g.data[y * w + reflect101(x as isize + i as isize - r, w)] as f64;
            }
            tmp[y * w + x] = s as f32;
        }
    }
    let mut o = Gray::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            for (i, kw) in k.iter().enumerate() {
                s += kw * tmp[reflect101(y as isize + i as isize - r, h) * w + x] as f64;
            }
            o.data[y * w + x] = s.round().clamp(0.0, 255.0) as u8;
        }
    }
    o
}

/// Separable rectangular max (`max = true`, dilation) or min (erosion); pixels outside the image do not take part.
fn extreme(g: &Gray, k: usize, max: bool) -> Gray {
    let (w, h) = (g.w, g.h);
    let r = (k / 2) as isize;
    let pick = |a: u8, b: u8| if max { a.max(b) } else { a.min(b) };
    let init = if max { 0u8 } else { 255u8 };
    let mut tmp = Gray::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let (lo, hi) = ((x as isize - r).max(0) as usize, ((x as isize + r) as usize).min(w - 1));
            tmp.data[y * w + x] = g.data[y * w + lo..=y * w + hi].iter().fold(init, |a, &b| pick(a, b));
        }
    }
    let mut o = Gray::new(w, h);
    for y in 0..h {
        let (lo, hi) = ((y as isize - r).max(0) as usize, ((y as isize + r) as usize).min(h - 1));
        for x in 0..w {
            o.data[y * w + x] = (lo..=hi).fold(init, |a, yy| pick(a, tmp.data[yy * w + x]));
        }
    }
    o
}

/// Dilation with a `k` x `k` square.
pub fn dilate(g: &Gray, k: usize) -> Gray {
    extreme(g, k, true)
}

/// Erosion with a `k` x `k` square.
pub fn erode(g: &Gray, k: usize) -> Gray {
    extreme(g, k, false)
}

/// Morphological closing (dilate, then erode) with a `k` x `k` square.
pub fn close(g: &Gray, k: usize) -> Gray {
    erode(&dilate(g, k), k)
}

/// Binary threshold: 255 where the pixel is greater than `t`, else 0.
pub fn threshold(g: &Gray, t: u8) -> Gray {
    Gray { w: g.w, h: g.h, data: g.data.iter().map(|&v| if v > t { 255 } else { 0 }).collect() }
}

/// Otsu's threshold, computed the way OpenCV does.
pub fn otsu_threshold(g: &Gray) -> u8 {
    let mut hist = [0u32; 256];
    g.data.iter().for_each(|&v| hist[v as usize] += 1);
    let scale = 1.0 / (g.w * g.h).max(1) as f64;
    let mu: f64 = hist.iter().enumerate().map(|(i, &c)| i as f64 * c as f64 * scale).sum();
    let (mut max_sigma, mut best) = (-1.0f64, 0u8);
    let (mut q1, mut mu1) = (0.0f64, 0.0f64);
    for (i, &c) in hist.iter().enumerate() {
        let p = c as f64 * scale;
        mu1 *= q1;
        q1 += p;
        let q2 = 1.0 - q1;
        if q1.min(q2) < f32::EPSILON as f64 || q1.max(q2) > 1.0 - f32::EPSILON as f64 {
            continue;
        }
        mu1 = (mu1 + i as f64 * p) / q1;
        let mu2 = (mu - q1 * mu1) / q2;
        let sigma = q1 * q2 * (mu1 - mu2) * (mu1 - mu2);
        if sigma > max_sigma {
            max_sigma = sigma;
            best = i as u8;
        }
    }
    best
}

/// Median filter with an odd `k` x `k` window; edges are replicated. Uses a sliding two-level histogram.
pub fn median_blur(g: &Gray, k: usize) -> Gray {
    let (w, h) = (g.w, g.h);
    let r = k / 2;
    let (pw, ph) = (w + 2 * r, h + 2 * r);
    let mut pad = vec![0u8; pw * ph];
    for y in 0..ph {
        let sy = y.saturating_sub(r).min(h - 1);
        for x in 0..pw {
            pad[y * pw + x] = g.data[sy * w + x.saturating_sub(r).min(w - 1)];
        }
    }
    let need = (k * k / 2 + 1) as u32;
    let mut o = Gray::new(w, h);
    for y in 0..h {
        let mut fine = [0u16; 256];
        let mut coarse = [0u16; 16];
        for yy in y..y + k {
            for xx in 0..k {
                let v = pad[yy * pw + xx] as usize;
                fine[v] += 1;
                coarse[v >> 4] += 1;
            }
        }
        for x in 0..w {
            let mut acc = 0u32;
            let mut c = 0;
            while (acc + coarse[c] as u32) < need {
                acc += coarse[c] as u32;
                c += 1;
            }
            let mut v = c * 16;
            while (acc + fine[v] as u32) < need {
                acc += fine[v] as u32;
                v += 1;
            }
            o.data[y * w + x] = v as u8;
            if x + 1 < w {
                for yy in y..y + k {
                    let old = pad[yy * pw + x] as usize;
                    fine[old] -= 1;
                    coarse[old >> 4] -= 1;
                    let new = pad[yy * pw + x + k] as usize;
                    fine[new] += 1;
                    coarse[new >> 4] += 1;
                }
            }
        }
    }
    o
}

/// Gaussian adaptive threshold (binary): 255 where the pixel is brighter than the local mean minus `c`.
pub fn adaptive_threshold_gauss(g: &Gray, ksize: usize, c: f64) -> Gray {
    let mean = gaussian(g, ksize, 0.0);
    let idelta = c.round() as i32;
    Gray { w: g.w, h: g.h, data: g.data.iter().zip(&mean.data).map(|(&s, &m)| if s as i32 - m as i32 > -idelta { 255 } else { 0 }).collect() }
}

/// Canny edges with 3x3 Sobel and the L1 gradient norm, like `Imgproc.Canny(src, dst, low, high)`.
pub fn canny(g: &Gray, low: f64, high: f64) -> Gray {
    let (w, h) = (g.w, g.h);
    let (low, high) = if low > high { (high, low) } else { (low, high) };
    let (low, high) = (low.floor() as i32, high.floor() as i32);
    let px = |x: isize, y: isize| g.data[y.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize] as i32;
    let mut dx = vec![0i32; w * h];
    let mut dy = vec![0i32; w * h];
    let mut mag = vec![0i32; w * h];
    for y in 0..h as isize {
        for x in 0..w as isize {
            let gx = -px(x - 1, y - 1) + px(x + 1, y - 1) - 2 * px(x - 1, y) + 2 * px(x + 1, y) - px(x - 1, y + 1) + px(x + 1, y + 1);
            let gy = -px(x - 1, y - 1) - 2 * px(x, y - 1) - px(x + 1, y - 1) + px(x - 1, y + 1) + 2 * px(x, y + 1) + px(x + 1, y + 1);
            let i = y as usize * w + x as usize;
            dx[i] = gx;
            dy[i] = gy;
            mag[i] = gx.abs() + gy.abs();
        }
    }
    let m_at = |x: isize, y: isize| if x < 0 || y < 0 || x >= w as isize || y >= h as isize { 0 } else { mag[y as usize * w + x as usize] };
    const TG22: i64 = 13573;
    // 0 = not an edge, 1 = candidate (above low), 2 = strong (above high)
    let mut state = vec![0u8; w * h];
    for y in 0..h as isize {
        for x in 0..w as isize {
            let i = y as usize * w + x as usize;
            let m = mag[i];
            if m <= low {
                continue;
            }
            let (xs, ys) = (dx[i] as i64, dy[i] as i64);
            let ax = xs.abs();
            let ay = ys.abs() << 15;
            let tg22x = ax * TG22;
            let keep = if ay < tg22x {
                m > m_at(x - 1, y) && m >= m_at(x + 1, y)
            } else {
                let tg67x = tg22x + (ax << 16);
                if ay > tg67x {
                    m > m_at(x, y - 1) && m >= m_at(x, y + 1)
                } else {
                    let s: isize = if (xs ^ ys) < 0 { -1 } else { 1 };
                    m > m_at(x - s, y - 1) && m > m_at(x + s, y + 1)
                }
            };
            if keep {
                state[i] = if m > high { 2 } else { 1 };
            }
        }
    }
    let mut out = Gray::new(w, h);
    let mut stack: Vec<usize> = Vec::new();
    for i in 0..w * h {
        if state[i] == 2 && out.data[i] == 0 {
            out.data[i] = 255;
            stack.push(i);
            while let Some(p) = stack.pop() {
                let (px, py) = ((p % w) as isize, (p / w) as isize);
                for (ox, oy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                    let (nx, ny) = (px + ox, py + oy);
                    if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                        continue;
                    }
                    let n = ny as usize * w + nx as usize;
                    if state[n] == 1 && out.data[n] == 0 {
                        out.data[n] = 255;
                        stack.push(n);
                    }
                }
            }
        }
    }
    out
}
