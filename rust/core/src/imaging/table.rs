//! Table ruling-line detection on a scanned page: finds the horizontal and vertical rules of a ruled table and the
//! grid of cells they make, so OCR lines can be put in cells by the printed borders instead of by guesswork from
//! empty bands (see `scan_export::table_with_grid`).
//!
//! How it works, in plain terms:
//!
//! 1. The page is binarised against its local paper colour (a pixel clearly darker than the mean of its
//!    neighbourhood is ink), which copes with shadows and uneven light better than one global threshold. Otsu's
//!    threshold is used as a sanity check that ink and paper are far enough apart to mean anything.
//! 2. A ruling line is a long, almost unbroken run of ink. Each row is scanned for clusters of ink runs separated
//!    by small gaps (a broken or faintly printed rule); a cluster counts as a rule only when it is long relative
//!    to the page, dense (most of its span is ink, unlike a line of text, whose span is mostly gaps between
//!    letters), and contains one long unbroken stretch (unlike text, whose longest stretch is one letter stroke).
//!    Columns are scanned the same way on the transposed image. Adjacent candidate rows merge into one line, and
//!    a merged band that is too thick (a shaded header, a photograph, a shadow edge) is thrown away.
//! 3. A page that is a degree or two off level spreads a thin rule over many rows and hides it from step 2, so
//!    when no strong grid is found at 0 degrees the scan is retried on sheared copies of the ink at small angles
//!    (a shear levels one set of rules while keeping the other set straight). A tilted result is only accepted
//!    when it is clearly better than the level one. Reported positions are where the rule crosses the page
//!    centre, and cells are the axis-aligned rectangles between them, which is close enough to assign OCR lines
//!    by their centres at these small angles.
//! 4. Lines that cross no line of the other direction (a footer rule, an underlined title) are pruned when a
//!    real grid remains without them.
//!
//! What comes back is honest about partial structure: a single header rule is reported as one horizontal line
//! with no cells and low confidence, and a borderless page (a typical receipt, dashed separators included)
//! reports no lines at all. Cells exist only when at least two rules of each direction were found. One dominant
//! grid per page is assumed; two separate tables side by side are merged into one set of coordinates.

use super::{otsu_threshold, resize_area, rgba_to_gray, Gray};

/// One detected ruling line. For a horizontal line `pos` is its y and `start..=end` its x extent; for a vertical
/// line `pos` is its x and `start..=end` its y extent. All in page pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuleLine {
    pub pos: i32,
    pub start: i32,
    pub end: i32,
    /// How thick the printed rule is, in pixels.
    pub thickness: i32,
    /// Fraction of the span that is ink (1.0 = unbroken).
    pub density: f32,
}

impl RuleLine {
    /// Length of the rule in pixels.
    pub fn span(&self) -> i32 {
        (self.end - self.start + 1).max(0)
    }
}

/// One cell of the grid, in page pixels (`l..r`, `t..b` are the ruling lines around it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableCell {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

/// The ruling lines found on a page and the cells between them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TableGrid {
    /// Sorted x coordinates of the vertical rules.
    pub xs: Vec<i32>,
    /// Sorted y coordinates of the horizontal rules.
    pub ys: Vec<i32>,
    /// Horizontal rules, top to bottom.
    pub horizontal: Vec<RuleLine>,
    /// Vertical rules, left to right.
    pub vertical: Vec<RuleLine>,
    /// Cells in row-major order; empty unless there are at least two rules of each direction.
    pub cells: Vec<TableCell>,
    /// 0..1: how grid-like the result is (line coverage and how well the two directions cross). A lone rule
    /// scores low, a full ruled grid high. This is about geometry, not about whether the grid is useful as a
    /// table (an outer box alone scores high but makes one cell); `scan_export` decides that.
    pub confidence: f32,
    /// Tilt of the rules in degrees (positive = clockwise), 0 when the page was level enough. Positions are
    /// where each rule crosses the page centre.
    pub angle_deg: f32,
}

impl TableGrid {
    /// No rules at all.
    pub fn is_empty(&self) -> bool {
        self.horizontal.is_empty() && self.vertical.is_empty()
    }

    /// Number of cell columns (0 when there are no cells).
    pub fn cols(&self) -> usize {
        self.xs.len().saturating_sub(1)
    }

    /// Number of cell rows (0 when there are no cells).
    pub fn rows(&self) -> usize {
        self.ys.len().saturating_sub(1)
    }

    /// The cell at (`row`, `col`), if there is one.
    pub fn cell(&self, row: usize, col: usize) -> Option<TableCell> {
        if col >= self.cols() || row >= self.rows() {
            return None;
        }
        self.cells.get(row * self.cols() + col).copied()
    }
}

/// Longest side the detector works at; bigger pages are shrunk (area-averaged, so thin rules survive as grey)
/// and the coordinates scaled back. Keeps the angle search cheap on large scans.
const MAX_SIDE: usize = 2000;

/// Detects the ruling lines of a table on a gray page. Empty grid when there is no real ruling.
pub fn detect_table_grid(gray: &Gray) -> TableGrid {
    if gray.w < 40 || gray.h < 40 || gray.data.len() < gray.w * gray.h {
        return TableGrid::default();
    }
    let scale = (MAX_SIDE as f64 / gray.w.max(gray.h) as f64).min(1.0);
    let work = if scale < 1.0 {
        resize_area(gray, ((gray.w as f64 * scale).round() as usize).max(1), ((gray.h as f64 * scale).round() as usize).max(1))
    } else {
        gray.clone()
    };
    let Some(ink) = binarize(&work) else {
        return TableGrid::default();
    };
    let (w, h) = (work.w, work.h);
    let (mut horiz, mut vert) = detect_at(&ink, w, h, 0.0);
    let mut angle = 0.0f32;
    let score0 = grid_score(&horiz, &vert, w, h);
    let strong = horiz.len() >= 2 && vert.len() >= 2 && score0 >= 2.2;
    if !strong {
        // Retry sheared at small tilts; accept only a clearly better result, so a level page cannot gain
        // phantom lines from some angle that happens to line letter strokes up.
        let (mut best, mut best_angle) = (score0, 0.0f64);
        let mut best_pair = None;
        for deg in [0.5f64, -0.5, 1.0, -1.0, 1.5, -1.5, 2.0, -2.0, 2.5, -2.5, 3.0, -3.0] {
            let (hh, vv) = detect_at(&ink, w, h, deg.to_radians().tan());
            let s = grid_score(&hh, &vv, w, h);
            if s > best {
                best = s;
                best_angle = deg;
                best_pair = Some((hh, vv));
            }
        }
        if best > score0 * 1.25 + 0.4 && best >= 0.8 {
            if let Some((hh, vv)) = best_pair {
                horiz = hh;
                vert = vv;
                angle = best_angle as f32;
            }
        }
    }
    prune_uncrossed(&mut horiz, &mut vert);
    let confidence = confidence(&horiz, &vert, w, h);
    // Back to page pixels.
    let (sx, sy) = (gray.w as f64 / w as f64, gray.h as f64 / h as f64);
    let scale_h = |l: &RuleLine| RuleLine {
        pos: (l.pos as f64 * sy).round() as i32,
        start: (l.start as f64 * sx).round() as i32,
        end: (l.end as f64 * sx).round() as i32,
        thickness: ((l.thickness as f64 * sy).round() as i32).max(1),
        density: l.density,
    };
    let scale_v = |l: &RuleLine| RuleLine {
        pos: (l.pos as f64 * sx).round() as i32,
        start: (l.start as f64 * sy).round() as i32,
        end: (l.end as f64 * sy).round() as i32,
        thickness: ((l.thickness as f64 * sx).round() as i32).max(1),
        density: l.density,
    };
    let horizontal: Vec<RuleLine> = horiz.iter().map(scale_h).collect();
    let vertical: Vec<RuleLine> = vert.iter().map(scale_v).collect();
    let xs: Vec<i32> = vertical.iter().map(|l| l.pos).collect();
    let ys: Vec<i32> = horizontal.iter().map(|l| l.pos).collect();
    let mut cells = Vec::new();
    if xs.len() >= 2 && ys.len() >= 2 {
        for r in 0..ys.len() - 1 {
            for c in 0..xs.len() - 1 {
                cells.push(TableCell { l: xs[c], t: ys[r], r: xs[c + 1], b: ys[r + 1] });
            }
        }
    }
    TableGrid { xs, ys, horizontal, vertical, cells, confidence, angle_deg: angle }
}

/// Detects the ruling lines on an RGBA page (`w * h * 4` bytes). Empty grid when the buffer does not match.
pub fn detect_table_grid_rgba(rgba: &[u8], w: usize, h: usize) -> TableGrid {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return TableGrid::default();
    }
    detect_table_grid(&rgba_to_gray(&rgba[..w * h * 4], w, h))
}

/// Ink mask: pixels clearly darker than their local paper. None when ink and paper are not clearly apart
/// (a blank, uniform or photographic page), or when almost everything or almost nothing is ink.
fn binarize(g: &Gray) -> Option<Vec<bool>> {
    let (w, h) = (g.w, g.h);
    // A dark page with light print is inverted first, so "ink is dark" holds below.
    let mut hist = [0u32; 256];
    g.data.iter().for_each(|&v| hist[v as usize] += 1);
    let half = (w * h / 2) as u32;
    let (mut acc, mut median) = (0u32, 0usize);
    for (v, &c) in hist.iter().enumerate() {
        acc += c;
        if acc >= half {
            median = v;
            break;
        }
    }
    let owned;
    let g = if median < 128 {
        owned = Gray { w, h, data: g.data.iter().map(|&v| 255 - v).collect() };
        &owned
    } else {
        g
    };
    // Contrast sanity via Otsu: the two classes must be well separated.
    let t = otsu_threshold(g) as u32;
    let (mut dark_n, mut dark_sum, mut light_n, mut light_sum) = (0u64, 0u64, 0u64, 0u64);
    for &v in &g.data {
        if (v as u32) <= t {
            dark_n += 1;
            dark_sum += v as u64;
        } else {
            light_n += 1;
            light_sum += v as u64;
        }
    }
    if dark_n == 0 || light_n == 0 {
        return None;
    }
    let separation = light_sum as f64 / light_n as f64 - dark_sum as f64 / dark_n as f64;
    if separation < 30.0 {
        return None;
    }
    // Local paper mean from an integral image.
    let r = (w.min(h) / 36).clamp(8, 24);
    let mut integ = vec![0u32; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut run = 0u32;
        for x in 0..w {
            run += g.data[y * w + x] as u32;
            integ[(y + 1) * (w + 1) + x + 1] = integ[y * (w + 1) + x + 1] + run;
        }
    }
    let mut ink = vec![false; w * h];
    let mut ink_n = 0usize;
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(r), (y + r + 1).min(h));
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(r), (x + r + 1).min(w));
            let sum = integ[y1 * (w + 1) + x1] + integ[y0 * (w + 1) + x0] - integ[y0 * (w + 1) + x1] - integ[y1 * (w + 1) + x0];
            let mean = sum as f64 / ((x1 - x0) * (y1 - y0)) as f64;
            let v = g.data[y * w + x] as f64;
            if v < mean - (14.0f64).max(0.10 * mean) {
                ink[y * w + x] = true;
                ink_n += 1;
            }
        }
    }
    let frac = ink_n as f64 / (w * h) as f64;
    if !(0.0005..=0.40).contains(&frac) {
        return None;
    }
    Some(ink)
}

/// Horizontal and vertical rules when the page is tilted with slope `m` (rise over run of the horizontal rules).
/// Positions are at the page centre.
fn detect_at(ink: &[bool], w: usize, h: usize, m: f64) -> (Vec<RuleLine>, Vec<RuleLine>) {
    let horiz = detect_rows(ink, w, h, m);
    // Transposed, a vertical rule x = x0 - m*(y - cy) is a "horizontal" rule of slope -m.
    let mut transposed = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            transposed[x * h + y] = ink[y * w + x];
        }
    }
    let vert = detect_rows(&transposed, h, w, -m);
    (horiz, vert)
}

/// One row-scan candidate: a dense, long ink cluster in a single row.
#[derive(Clone, Copy)]
struct Cand {
    pos: i32,
    start: i32,
    end: i32,
    ink: i32,
}

/// Rules parallel to the rows of `ink` (w x h), allowing slope `m`: the ink is sheared by `-m` first, which
/// levels rules of slope `m` without breaking them (each column keeps its pixels, shifted).
fn detect_rows(ink: &[bool], w: usize, h: usize, m: f64) -> Vec<RuleLine> {
    let (buf, bh, pad) = if m == 0.0 {
        (ink.to_vec(), h, 0isize)
    } else {
        let pad = (m.abs() * w as f64 / 2.0).ceil() as isize + 2;
        let bh = h + 2 * pad as usize;
        let mut buf = vec![false; w * bh];
        let cx = w as f64 / 2.0;
        for y in 0..h {
            for x in 0..w {
                if ink[y * w + x] {
                    let y2 = y as isize - (m * (x as f64 - cx)).round() as isize + pad;
                    if y2 >= 0 && (y2 as usize) < bh {
                        buf[y2 as usize * w + x] = true;
                    }
                }
            }
        }
        (buf, bh, pad)
    };
    // Thresholds relative to the page: a rule is long, dense, and has one long unbroken stretch.
    let min_span = ((0.13 * w as f64) as i32).max(36);
    let min_run = ((0.028 * w as f64) as i32).clamp(14, 40);
    let max_gap = ((w / 32) as i32).clamp(6, 28);
    let max_thick = ((0.014 * h as f64) as i32).clamp(5, 16);
    let mut cands: Vec<Cand> = Vec::new();
    for y in 0..bh {
        let row = &buf[y * w..(y + 1) * w];
        // Clusters of ink runs whose gaps are at most max_gap (bridges breaks in a rule; a text line also
        // clusters, but its density and longest run give it away below).
        let (mut c_start, mut c_end, mut c_ink, mut c_run) = (-1i32, -1i32, 0i32, 0i32);
        let finish = |cands: &mut Vec<Cand>, start: i32, end: i32, ink_n: i32, longest: i32| {
            let span = end - start + 1;
            if start >= 0 && span >= min_span && longest >= min_run && ink_n as f64 >= 0.76 * span as f64 {
                cands.push(Cand { pos: y as i32 - pad as i32, start, end, ink: ink_n });
            }
        };
        let mut x = 0usize;
        while x < w {
            if !row[x] {
                x += 1;
                continue;
            }
            let run_start = x;
            while x < w && row[x] {
                x += 1;
            }
            let (rs, re) = (run_start as i32, x as i32 - 1); // inclusive
            if c_start < 0 {
                (c_start, c_end, c_ink, c_run) = (rs, re, re - rs + 1, re - rs + 1);
            } else if rs - c_end - 1 <= max_gap {
                c_ink += re - rs + 1;
                c_run = c_run.max(re - rs + 1);
                c_end = re;
            } else {
                finish(&mut cands, c_start, c_end, c_ink, c_run);
                (c_start, c_end, c_ink, c_run) = (rs, re, re - rs + 1, re - rs + 1);
            }
        }
        finish(&mut cands, c_start, c_end, c_ink, c_run);
    }
    // Merge candidates on neighbouring rows with overlapping extents into one line (the rows of one printed
    // rule, or the staircase of a slightly tilted one).
    struct Cluster {
        rows: Vec<Cand>,
    }
    let mut clusters: Vec<Cluster> = Vec::new();
    for cand in cands {
        let mut best: Option<(usize, i32)> = None;
        for (i, cl) in clusters.iter().enumerate() {
            let Some(last) = cl.rows.last() else { continue };
            if cand.pos - last.pos > 2 || cand.pos < last.pos {
                continue;
            }
            let overlap = (cand.end.min(last.end) - cand.start.max(last.start) + 1).max(0);
            let need = 0.45 * (cand.end - cand.start + 1).min(last.end - last.start + 1) as f64;
            if overlap as f64 >= need && best.is_none_or(|(_, o)| overlap > o) {
                best = Some((i, overlap));
            }
        }
        match best {
            Some((i, _)) => clusters[i].rows.push(cand),
            None => clusters.push(Cluster { rows: vec![cand] }),
        }
    }
    let median = |mut v: Vec<i32>| -> i32 {
        v.sort_unstable();
        v[v.len() / 2]
    };
    let mut lines: Vec<RuleLine> = Vec::new();
    for cl in clusters {
        let (Some(first), Some(last)) = (cl.rows.first().map(|r| r.pos), cl.rows.last().map(|r| r.pos)) else { continue };
        let thickness = last - first + 1;
        if thickness > max_thick {
            continue; // a shaded band, a photo, a shadow edge: not a rule
        }
        let ink_total: i32 = cl.rows.iter().map(|c| c.ink).sum();
        let pos = (cl.rows.iter().map(|c| c.pos as f64 * c.ink as f64).sum::<f64>() / ink_total.max(1) as f64).round() as i32;
        if pos < 3 || pos > h as i32 - 4 {
            continue; // the edge of the scan itself
        }
        let start = median(cl.rows.iter().map(|c| c.start).collect());
        let end = median(cl.rows.iter().map(|c| c.end).collect());
        if end - start + 1 < min_span {
            continue;
        }
        // Density of the best row of the rule: a broken rule still has rows that are mostly ink.
        let density = cl.rows.iter().map(|c| c.ink as f32 / (c.end - c.start + 1) as f32).fold(0.0f32, f32::max);
        lines.push(RuleLine { pos, start, end, thickness, density });
    }
    lines.sort_by_key(|l| l.pos);
    // Double rules and near-duplicates become one line (the longer one).
    let min_sep = ((0.008 * h as f64) as i32).clamp(4, 10);
    let mut out: Vec<RuleLine> = Vec::new();
    for line in lines {
        match out.last_mut() {
            Some(prev) if line.pos - prev.pos <= min_sep && line.start <= prev.end && prev.start <= line.end => {
                if line.span() > prev.span() {
                    *prev = line;
                }
            }
            _ => out.push(line),
        }
    }
    out.truncate(120);
    out
}

/// How grid-like a pair of line sets is, for choosing between tilt angles.
fn grid_score(horiz: &[RuleLine], vert: &[RuleLine], w: usize, h: usize) -> f64 {
    let sum = |lines: &[RuleLine], dim: usize| -> f64 {
        lines.iter().map(|l| (l.span() as f64 / dim as f64).min(1.0) * l.density as f64).sum()
    };
    let mut s = sum(horiz, w) + sum(vert, h);
    if horiz.len() >= 2 && vert.len() >= 2 {
        s += 1.0;
    }
    if horiz.len() >= 3 || vert.len() >= 3 {
        s += 0.5;
    }
    s
}

/// Drops lines that cross no line of the other direction, as long as a grid (2+ of each) remains.
fn prune_uncrossed(horiz: &mut Vec<RuleLine>, vert: &mut Vec<RuleLine>) {
    loop {
        if horiz.len() < 2 || vert.len() < 2 {
            return;
        }
        let crosses = |h: &RuleLine, v: &RuleLine| v.pos >= h.start - 2 && v.pos <= h.end + 2 && h.pos >= v.start - 2 && h.pos <= v.end + 2;
        let bad_h: Vec<usize> = (0..horiz.len()).filter(|&i| !vert.iter().any(|v| crosses(&horiz[i], v))).collect();
        let bad_v: Vec<usize> = (0..vert.len()).filter(|&i| !horiz.iter().any(|h| crosses(h, &vert[i]))).collect();
        if (bad_h.is_empty() && bad_v.is_empty()) || horiz.len() - bad_h.len() < 2 || vert.len() - bad_v.len() < 2 {
            return;
        }
        for &i in bad_h.iter().rev() {
            horiz.remove(i);
        }
        for &i in bad_v.iter().rev() {
            vert.remove(i);
        }
    }
}

fn confidence(horiz: &[RuleLine], vert: &[RuleLine], w: usize, h: usize) -> f32 {
    if horiz.is_empty() && vert.is_empty() {
        return 0.0;
    }
    let mean_span = |lines: &[RuleLine], dim: usize| -> f64 {
        if lines.is_empty() {
            0.0
        } else {
            lines.iter().map(|l| (l.span() as f64 / dim as f64).min(1.0)).sum::<f64>() / lines.len() as f64
        }
    };
    if horiz.len() >= 2 && vert.len() >= 2 {
        let mut crossed = 0usize;
        for hh in horiz {
            for vv in vert {
                if vv.pos >= hh.start - 2 && vv.pos <= hh.end + 2 && hh.pos >= vv.start - 2 && hh.pos <= vv.end + 2 {
                    crossed += 1;
                }
            }
        }
        let support = crossed as f64 / (horiz.len() * vert.len()) as f64;
        let coverage = (mean_span(horiz, w) + mean_span(vert, h)) / 2.0;
        (0.35 + 0.35 * support + 0.30 * coverage).min(0.95) as f32
    } else if horiz.len() + vert.len() >= 2 {
        (0.15 + 0.35 * mean_span(horiz, w).max(mean_span(vert, h))) as f32
    } else {
        (0.25 * mean_span(horiz, w).max(mean_span(vert, h))) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(w: usize, h: usize) -> Gray {
        Gray::from_vec(w, h, vec![255; w * h])
    }

    fn rect(g: &mut Gray, x0: i32, y0: i32, x1: i32, y1: i32, v: u8) {
        for y in y0.max(0)..=y1.min(g.h as i32 - 1) {
            for x in x0.max(0)..=x1.min(g.w as i32 - 1) {
                g.data[y as usize * g.w + x as usize] = v;
            }
        }
    }

    fn hline(g: &mut Gray, y: i32, x0: i32, x1: i32, thick: i32, v: u8) {
        rect(g, x0, y, x1, y + thick - 1, v);
    }

    fn vline(g: &mut Gray, x: i32, y0: i32, y1: i32, thick: i32, v: u8) {
        rect(g, x, y0, x + thick - 1, y1, v);
    }

    /// Pseudo-text: solid glyph blocks in words. Denser than real letters, so a harder test than real text.
    fn text_line(g: &mut Gray, x0: i32, y: i32, words: usize) {
        let mut x = x0;
        for word in 0..words {
            let glyphs = 3 + (word * 7) % 5;
            for _ in 0..glyphs {
                rect(g, x, y, x + 6, y + 11, 30);
                x += 10;
            }
            x += 8;
        }
    }

    fn ruled_table() -> Gray {
        let mut g = page(800, 1000);
        for &y in &[100, 200, 300, 400] {
            hline(&mut g, y, 100, 700, 2, 20);
        }
        for &x in &[100, 300, 500, 700] {
            vline(&mut g, x, 100, 400, 2, 20);
        }
        for r in 0..3 {
            for c in 0..3 {
                text_line(&mut g, 120 + c * 200, 140 + r * 100, 2);
            }
        }
        g
    }

    fn near(got: &[i32], want: &[i32], tol: i32) {
        assert_eq!(got.len(), want.len(), "got {got:?}, want {want:?}");
        for (a, b) in got.iter().zip(want) {
            assert!((a - b).abs() <= tol, "got {got:?}, want {want:?}");
        }
    }

    #[test]
    fn full_grid_is_found_with_cells() {
        let grid = detect_table_grid(&ruled_table());
        near(&grid.xs, &[100, 300, 500, 700], 2);
        near(&grid.ys, &[100, 200, 300, 400], 2);
        assert_eq!((grid.rows(), grid.cols(), grid.cells.len()), (3, 3, 9));
        assert_eq!(grid.cell(1, 2), Some(TableCell { l: grid.xs[2], t: grid.ys[1], r: grid.xs[3], b: grid.ys[2] }));
        assert!(grid.confidence > 0.7, "{}", grid.confidence);
        assert_eq!(grid.angle_deg, 0.0);
        assert!(grid.horizontal.iter().all(|l| l.span() > 550 && l.density > 0.9));
    }

    #[test]
    fn header_rule_only_and_outer_box_are_partial() {
        // Booktabs header rule: one horizontal line, no cells, low confidence.
        let mut g = page(800, 1000);
        text_line(&mut g, 100, 80, 6);
        hline(&mut g, 110, 100, 700, 2, 20);
        for r in 0..4 {
            text_line(&mut g, 100, 140 + r * 40, 6);
        }
        let grid = detect_table_grid(&g);
        assert_eq!(grid.horizontal.len(), 1, "{grid:?}");
        assert!(grid.vertical.is_empty() && grid.cells.is_empty());
        assert!(grid.confidence < 0.4);

        // Outer box only: a 1x1 grid.
        let mut g = page(800, 1000);
        hline(&mut g, 100, 100, 700, 3, 20);
        hline(&mut g, 400, 100, 700, 3, 20);
        vline(&mut g, 100, 100, 400, 3, 20);
        vline(&mut g, 700, 100, 400, 3, 20);
        text_line(&mut g, 150, 200, 5);
        let grid = detect_table_grid(&g);
        near(&grid.xs, &[100, 700], 2);
        near(&grid.ys, &[100, 400], 2);
        assert_eq!(grid.cells.len(), 1);
    }

    #[test]
    fn borderless_receipt_text_has_no_grid() {
        let mut g = page(600, 900);
        text_line(&mut g, 180, 40, 3); // shop name
        for r in 0..10 {
            text_line(&mut g, 60, 110 + r * 42, 4); // item
            text_line(&mut g, 470, 110 + r * 42, 1); // amount
        }
        // Dashed separator, as receipts print: not a solid rule.
        let mut x = 40;
        while x < 550 {
            hline(&mut g, 560, x, x + 9, 2, 20);
            x += 16;
        }
        text_line(&mut g, 60, 600, 3);
        text_line(&mut g, 470, 600, 1);
        let grid = detect_table_grid(&g);
        assert!(grid.is_empty(), "{grid:?}");
        assert!(grid.cells.is_empty() && grid.confidence == 0.0);
    }

    #[test]
    fn solid_receipt_separators_make_no_cells() {
        // Two solid separators are real lines but not a grid; scan_export must fall back (tested there).
        let mut g = page(600, 900);
        for r in 0..6 {
            text_line(&mut g, 60, 110 + r * 42, 4);
            text_line(&mut g, 470, 110 + r * 42, 1);
        }
        hline(&mut g, 90, 40, 560, 2, 20);
        hline(&mut g, 380, 40, 560, 2, 20);
        let grid = detect_table_grid(&g);
        assert!(grid.cells.is_empty(), "{grid:?}");
        assert!(grid.vertical.is_empty());
        assert!(grid.confidence < 0.55, "{}", grid.confidence);
    }

    #[test]
    fn broken_thin_faint_lines_are_found() {
        let mut g = page(800, 1000);
        // 1px, light grey, with 12px breaks every ~90px in both directions.
        for &y in &[100, 220, 340] {
            let mut x = 100;
            while x < 700 {
                hline(&mut g, y, x, (x + 78).min(700), 1, 165);
                x += 90;
            }
        }
        for &x in &[100, 400, 700] {
            let mut y = 100;
            while y < 340 {
                vline(&mut g, x, y, (y + 78).min(340), 1, 165);
                y += 90;
            }
        }
        for r in 0..2 {
            text_line(&mut g, 130, 150 + r * 120, 3);
            text_line(&mut g, 430, 150 + r * 120, 3);
        }
        let grid = detect_table_grid(&g);
        near(&grid.xs, &[100, 400, 700], 2);
        near(&grid.ys, &[100, 220, 340], 2);
        assert_eq!(grid.cells.len(), 4);
    }

    #[test]
    fn slightly_skewed_grid_is_found() {
        let (w, h) = (800, 1000);
        let mut g = page(w, h);
        let m = 1.5f64.to_radians().tan();
        let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
        for &y0 in &[200, 350, 500, 650] {
            for x in 100..=700 {
                let y = (y0 as f64 + m * (x as f64 - cx)).round() as i32;
                rect(&mut g, x, y, x, y + 1, 20);
            }
        }
        for &x0 in &[100, 300, 500, 700] {
            for y in 200..=650 {
                let x = (x0 as f64 - m * (y as f64 - cy)).round() as i32;
                rect(&mut g, x, y, x + 1, y, 20);
            }
        }
        let grid = detect_table_grid(&g);
        near(&grid.xs, &[100, 300, 500, 700], 5);
        near(&grid.ys, &[200, 350, 500, 650], 5);
        assert_eq!(grid.cells.len(), 9, "{grid:?}");
        assert!((grid.angle_deg - 1.5).abs() <= 0.6, "angle {}", grid.angle_deg);
    }

    #[test]
    fn shaded_band_and_blank_pages_have_no_rules() {
        let mut g = page(800, 1000);
        rect(&mut g, 100, 100, 700, 170, 40); // filled header band / photo
        for r in 0..5 {
            text_line(&mut g, 100, 220 + r * 40, 6);
        }
        assert!(detect_table_grid(&g).is_empty());
        assert!(detect_table_grid(&page(800, 1000)).is_empty());
        assert!(detect_table_grid(&Gray::from_vec(200, 200, vec![128; 40_000])).is_empty());
        assert!(detect_table_grid(&Gray::new(4, 4)).is_empty());
        assert!(detect_table_grid_rgba(&[0; 12], 100, 100).is_empty());
    }

    #[test]
    fn footer_rule_is_pruned_from_a_grid() {
        let mut g = ruled_table();
        hline(&mut g, 900, 100, 700, 2, 20); // page footer rule, crosses no vertical
        text_line(&mut g, 100, 850, 4);
        let grid = detect_table_grid(&g);
        near(&grid.ys, &[100, 200, 300, 400], 2);
    }

    #[test]
    fn rgba_entry_point_matches_gray() {
        let g = ruled_table();
        let mut rgba = Vec::with_capacity(g.w * g.h * 4);
        for &v in &g.data {
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
        let grid = detect_table_grid_rgba(&rgba, g.w, g.h);
        near(&grid.xs, &[100, 300, 500, 700], 2);
        assert_eq!(grid.cells.len(), 9);
    }
}
