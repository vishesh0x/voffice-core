//! Scan clean-up that adapts to the page: how the paper is lit is learnt from the parts of the photo that look like paper, so
//! shadows, uneven light and a colour cast are removed without bleaching photos, coloured boxes or dark areas printed on it.

use super::*;

/// The light falling on the paper, on a coarse grid (cell centres), as linear 0..1 RGB.
struct Light {
    cs: usize,
    gw: usize,
    gh: usize,
    bg: Vec<[f32; 3]>,
    /// Share of the grid that looked like bare paper: low for photos of things that are not documents.
    paper: f32,
    /// How bright that paper is (0..1).
    paper_lum: f32,
}

fn lum(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

fn chroma(c: [f32; 3]) -> (f32, f32) {
    let s = c[0] + c[1] + c[2] + 1e-4;
    (c[0] / s, c[1] / s)
}

fn light(rgba: &[u8], w: usize, h: usize) -> Option<Light> {
    if w < 16 || h < 16 {
        return None;
    }
    let cs = (w.max(h) / 48).max(4);
    let (gw, gh) = (w.div_ceil(cs), h.div_ceil(cs));
    let step = (cs / 10).max(1);
    // Per cell: the colour of its brightest tenth, which is the paper between the ink when the cell holds any paper.
    let mut cell = vec![[0f32; 3]; gw * gh];
    let mut samples: Vec<(u16, usize)> = Vec::with_capacity((cs / step + 1).pow(2));
    for gy in 0..gh {
        for gx in 0..gw {
            samples.clear();
            for y in (gy * cs..((gy + 1) * cs).min(h)).step_by(step) {
                for x in (gx * cs..((gx + 1) * cs).min(w)).step_by(step) {
                    let i = (y * w + x) * 4;
                    samples.push(((rgba[i] as u16 * 77 + rgba[i + 1] as u16 * 150 + rgba[i + 2] as u16 * 29) >> 8, i));
                }
            }
            let k = (samples.len() * 9 / 10).min(samples.len() - 1);
            samples.select_nth_unstable_by_key(k, |s| s.0);
            let top = &samples[k..];
            let mut acc = [0f32; 3];
            for &(_, i) in top {
                for c in 0..3 {
                    acc[c] += rgba[i + c] as f32;
                }
            }
            cell[gy * gw + gx] = acc.map(|v| v / (top.len() as f32 * 255.0));
        }
    }
    // The paper: the brighter cells' typical colour.
    let mut by_lum: Vec<usize> = (0..cell.len()).collect();
    by_lum.sort_by(|&a, &b| lum(cell[b]).total_cmp(&lum(cell[a])));
    let top = &by_lum[..(by_lum.len() * 2 / 5).max(1)];
    let med = |f: &dyn Fn(usize) -> f32| {
        let mut v: Vec<f32> = top.iter().map(|&i| f(i)).collect();
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let (pr, pg) = (med(&|i| chroma(cell[i]).0), med(&|i| chroma(cell[i]).1));
    let pl = med(&|i| lum(cell[i]));
    if pl < 0.25 {
        return None;
    }
    // Paper-coloured and not too dark: shadows keep the paper's hue, coloured print and photos do not.
    let mut ok: Vec<bool> = cell.iter().map(|&c| {
        let (r, g) = chroma(c);
        (r - pr).abs() + (g - pg).abs() < 0.035 && lum(c) > 0.3 * pl
    }).collect();
    // A grey patch inside a picture has the paper's hue too, but it is much darker than the paper right around it; a shadow fades in.
    let first = ok.clone();
    for gy in 0..gh {
        for gx in 0..gw {
            if !first[gy * gw + gx] {
                continue;
            }
            let mut around = Vec::new();
            for y in gy.saturating_sub(2)..(gy + 3).min(gh) {
                for x in gx.saturating_sub(2)..(gx + 3).min(gw) {
                    if first[y * gw + x] && (x, y) != (gx, gy) {
                        around.push(lum(cell[y * gw + x]));
                    }
                }
            }
            if around.len() >= 3 {
                around.sort_by(f32::total_cmp);
                if lum(cell[gy * gw + gx]) < 0.82 * around[around.len() * 3 / 4] {
                    ok[gy * gw + gx] = false;
                }
            }
        }
    }
    // Paper is one sheet: small islands cut off from it (a light patch inside a picture) are not paper.
    let mut comp = vec![usize::MAX; gw * gh];
    let mut sizes = Vec::new();
    for start in 0..gw * gh {
        if !ok[start] || comp[start] != usize::MAX {
            continue;
        }
        let id = sizes.len();
        let (mut stack, mut n) = (vec![start], 0usize);
        comp[start] = id;
        while let Some(i) = stack.pop() {
            n += 1;
            let (x, y) = (i % gw, i / gw);
            let mut push = |j: usize| if ok[j] && comp[j] == usize::MAX { comp[j] = id; stack.push(j); };
            if x > 0 { push(i - 1); }
            if x + 1 < gw { push(i + 1); }
            if y > 0 { push(i - gw); }
            if y + 1 < gh { push(i + gw); }
        }
        sizes.push(n);
    }
    let biggest = sizes.iter().copied().max().unwrap_or(0);
    for i in 0..gw * gh {
        if ok[i] && sizes[comp[i]] * 4 < biggest {
            ok[i] = false;
        }
    }
    let good = ok.iter().filter(|&&b| b).count();
    if good < 4 {
        return None;
    }
    // Fill the rest from the paper around it, ring by ring, then smooth.
    let mut bg = cell.clone();
    let mut filled = ok.clone();
    loop {
        let mut next = Vec::new();
        for gy in 0..gh {
            for gx in 0..gw {
                if filled[gy * gw + gx] {
                    continue;
                }
                let (mut acc, mut n) = ([0f32; 3], 0f32);
                for y in gy.saturating_sub(1)..(gy + 2).min(gh) {
                    for x in gx.saturating_sub(1)..(gx + 2).min(gw) {
                        if filled[y * gw + x] {
                            for c in 0..3 {
                                acc[c] += bg[y * gw + x][c];
                            }
                            n += 1.0;
                        }
                    }
                }
                if n > 0.0 {
                    next.push((gy * gw + gx, acc.map(|v| v / n)));
                }
            }
        }
        if next.is_empty() {
            break;
        }
        for (i, v) in next {
            bg[i] = v;
            filled[i] = true;
        }
    }
    for _ in 0..2 {
        let src = bg.clone();
        for gy in 0..gh {
            for gx in 0..gw {
                let (mut acc, mut n) = ([0f32; 3], 0f32);
                for y in gy.saturating_sub(1)..(gy + 2).min(gh) {
                    for x in gx.saturating_sub(1)..(gx + 2).min(gw) {
                        for c in 0..3 {
                            acc[c] += src[y * gw + x][c];
                        }
                        n += 1.0;
                    }
                }
                bg[gy * gw + gx] = acc.map(|v| (v / n).max(0.04));
            }
        }
    }
    Some(Light { cs, gw, gh, bg, paper: good as f32 / (gw * gh) as f32, paper_lum: pl })
}

/// The light on the paper for other scanner steps: `(cell size, grid width, grid height, per-cell RGB 0..1 at cell centres, share of
/// the grid that is paper)`. `None` when the picture holds no page.
#[allow(clippy::type_complexity)]
pub(super) fn paper_light(rgba: &[u8], w: usize, h: usize) -> Option<(usize, usize, usize, Vec<[f32; 3]>, f32)> {
    light(rgba, w, h).map(|l| (l.cs, l.gw, l.gh, l.bg, l.paper))
}

/// Every pixel divided by the light on it (bilinear between cell centres): 1.0 is clean paper. Without a page, a plain white balance.
fn normalised(rgba: &[u8], w: usize, h: usize) -> (Vec<[f32; 3]>, f32) {
    let px = |i: usize| [rgba[i * 4] as f32 / 255.0, rgba[i * 4 + 1] as f32 / 255.0, rgba[i * 4 + 2] as f32 / 255.0];
    let Some(l) = light(rgba, w, h) else {
        return ((0..w * h).map(px).collect(), 0.0);
    };
    if l.paper < 0.3 {
        // Not a document (a photo, a scene): keep its light, only lift it so its brightest part is white.
        let mut white = [0f32; 3];
        let mut v: Vec<f32> = Vec::new();
        for c in 0..3 {
            v.clear();
            v.extend((0..w * h).step_by(7).map(|i| px(i)[c]));
            let k = (v.len() * 995 / 1000).min(v.len() - 1);
            v.select_nth_unstable_by(k, f32::total_cmp);
            white[c] = v[k].max(0.3);
        }
        let m = white.iter().cloned().fold(0f32, f32::max);
        let white = white.map(|v| v.max(m * 0.85));
        return ((0..w * h).map(|i| { let p = px(i); [p[0] / white[0], p[1] / white[1], p[2] / white[2]] }).collect(), l.paper);
    }
    let axis = |n: usize, cells: usize| -> Vec<(usize, usize, f32)> {
        (0..n).map(|i| {
            let p = ((i as f32 + 0.5) / l.cs as f32 - 0.5).max(0.0);
            let a = (p.floor() as usize).min(cells - 1);
            (a, (a + 1).min(cells - 1), (p - a as f32).clamp(0.0, 1.0))
        }).collect()
    };
    let (xs, ys) = (axis(w, l.gw), axis(h, l.gh));
    let mut out = Vec::with_capacity(w * h);
    for &(y0, y1, fy) in &ys {
        for (x, &(x0, x1, fx)) in xs.iter().enumerate() {
            let _ = x;
            let (a, b, c, d) = (l.bg[y0 * l.gw + x0], l.bg[y0 * l.gw + x1], l.bg[y1 * l.gw + x0], l.bg[y1 * l.gw + x1]);
            let i = out.len();
            let p = px(i);
            let mut o = [0f32; 3];
            for k in 0..3 {
                let bgk = (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy;
                o[k] = p[k] / bgk;
            }
            out.push(o);
        }
    }
    (out, l.paper)
}

/// The value below which `q` (0..1) of the samples' luminance falls.
fn lum_quantile(px: &[[f32; 3]], q: f32) -> f32 {
    let mut v: Vec<f32> = px.iter().step_by((px.len() / 60_000).max(1)).map(|&p| lum(p)).collect();
    if v.is_empty() {
        return 0.0;
    }
    let k = ((v.len() as f32 * q) as usize).min(v.len() - 1);
    v.select_nth_unstable_by(k, f32::total_cmp);
    v[k]
}

fn to_u8(v: f32) -> u8 {
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Shadow and colour-cast removal that keeps colour (photos and coloured print included), then levels and a little saturation.
pub fn magic_color(rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (n, paper) = normalised(rgba, w, h);
    // A page gets a firm black point; a photo only a light one, so its shadows keep their detail.
    let bp = if paper >= 0.3 { lum_quantile(&n, 0.005).min(0.3) * 0.9 } else { lum_quantile(&n, 0.002).min(0.15) * 0.5 };
    let wp = if paper >= 0.3 { 0.93 } else { 1.0 };
    let sat = if paper >= 0.3 { 1.15 } else { 1.08 };
    let mut out = vec![255u8; w * h * 4];
    for (i, p) in n.iter().enumerate() {
        let lv = p.map(|v| ((v - bp) / (wp - bp)).max(0.0));
        let l = lum(lv);
        for c in 0..3 {
            out[i * 4 + c] = to_u8(l + (lv[c] - l) * sat);
        }
    }
    out
}

/// Whiteboard: glare, shadows and the grey ghosts of old marker wiped to pure white; marker strokes made darker and their colour stronger,
/// so blue, red and green ink stay apart.
pub fn whiteboard(rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (n, _) = normalised(rgba, w, h);
    let bp = lum_quantile(&n, 0.003).min(0.4) * 0.85;
    // A board is rarely clean: everything within 18 % of the board colour is board.
    let wp = 0.82;
    let mut out = vec![255u8; w * h * 4];
    for (i, p) in n.iter().enumerate() {
        let lv = p.map(|v| ((v - bp) / (wp - bp)).clamp(0.0, 1.0));
        let l = lum(lv);
        let (mx, mn) = (lv[0].max(lv[1]).max(lv[2]), lv[0].min(lv[1]).min(lv[2]));
        // How much this pixel is ink: dark, or clearly coloured. A soft step, so stroke edges stay smooth.
        let ink = ((1.0 - l) * 2.2).max((mx - mn) * 2.5).clamp(0.0, 1.0);
        let ink = ink * ink * (3.0 - 2.0 * ink);
        for c in 0..3 {
            let col = (l * 0.8 + (lv[c] - l) * 1.6).clamp(0.0, 1.0);
            out[i * 4 + c] = to_u8(1.0 - ink + col * ink);
        }
    }
    out
}

/// Clean paper: the page white and even, the ink dark (faint print such as receipts darkened); `bw` makes it pure black and white.
pub fn clean_paper(rgba: &[u8], w: usize, h: usize, bw: bool) -> Vec<u8> {
    let (n, _) = normalised(rgba, w, h);
    let bp = lum_quantile(&n, 0.01).min(0.55);
    let g: Vec<u8> = if bw {
        // Half-smoothed: grain on the paper does not turn into specks, and one-pixel strokes are not blurred away.
        let raw = Gray::from_vec(w, h, n.iter().map(|&p| to_u8(lum(p))).collect());
        let smooth = gaussian5(&raw);
        let t = (bp + 0.55 * (0.95 - bp)) * 510.0;
        raw.data.iter().zip(&smooth.data).map(|(&a, &b)| if (a as f32 + b as f32) > t { 255 } else { 0 }).collect()
    } else {
        n.iter().map(|&p| to_u8(((lum(p) - bp) / (0.9 - bp)).max(0.0).powf(1.15))).collect()
    };
    g.iter().flat_map(|&v| [v, v, v, 255]).collect()
}

/// Which filter suits a photo: [ScanKind::Photo] when it is not a page, [ScanKind::Colour] for pages with coloured print,
/// photos or coloured ink, [ScanKind::Text] for black-on-white pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanKind {
    Photo,
    Colour,
    Text,
}

pub fn scan_kind(rgba: &[u8], w: usize, h: usize) -> ScanKind {
    // The camera exposes for the frame, so a sheet of paper filling it comes out light; a uniformly dark surface (a desk, a wall) is not paper.
    if light(rgba, w, h).is_none_or(|l| l.paper_lum < 0.4) {
        return ScanKind::Photo;
    }
    let (n, paper) = normalised(rgba, w, h);
    if paper < 0.3 {
        return ScanKind::Photo;
    }
    let s: Vec<[f32; 3]> = n.iter().copied().step_by((n.len() / 80_000).max(1)).collect();
    let coloured = s.iter().filter(|p| {
        let (mx, mn) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
        mx - mn > 0.2 && lum(**p) < 0.9
    }).count();
    if coloured as f32 > 0.003 * s.len() as f32 { ScanKind::Colour } else { ScanKind::Text }
}
