//! Contours of binary images: border following (Suzuki and Abe), polygon simplification and shape tests.

use super::Gray;

/// A pixel position (x, y).
pub type Pt = (i32, i32);

/// Neighbour offsets (dy, dx) in clockwise order on screen, starting at west.
const D: [(isize, isize); 8] = [(0, -1), (-1, -1), (-1, 0), (-1, 1), (0, 1), (1, 1), (1, 0), (1, -1)];

/// Every outer and hole border of the non-zero regions (like `findContours` with `RETR_LIST`), with runs of
/// straight segments reduced to their end points (`CHAIN_APPROX_SIMPLE`).
pub fn find_contours(bin: &Gray) -> Vec<Vec<Pt>> {
    let (w, h) = (bin.w, bin.h);
    let pw = w + 2;
    let mut f = vec![0i32; (h + 2) * pw];
    for y in 0..h {
        for x in 0..w {
            if bin.data[y * w + x] != 0 {
                f[(y + 1) * pw + x + 1] = 1;
            }
        }
    }
    let at = |f: &Vec<i32>, i: isize, j: isize| f[i as usize * pw + j as usize];
    let mut nbd = 1;
    let mut out = Vec::new();
    for i in 1..=h as isize {
        for j in 1..=w as isize {
            let fij = at(&f, i, j);
            if fij == 0 {
                continue;
            }
            let start_dir = if fij == 1 && at(&f, i, j - 1) == 0 {
                0 // outer border, start looking from the west
            } else if fij >= 1 && at(&f, i, j + 1) == 0 {
                4 // hole border, start looking from the east
            } else {
                continue;
            };
            nbd += 1;
            // Step 3.1: first non-zero neighbour, clockwise from the start direction.
            let first = (0..8).map(|k| (start_dir + k) % 8).map(|d| (i + D[d].0, j + D[d].1)).find(|&(a, b)| at(&f, a, b) != 0);
            let Some((i1, j1)) = first else {
                f[i as usize * pw + j as usize] = -nbd;
                out.push(vec![(j as i32 - 1, i as i32 - 1)]);
                continue;
            };
            let (mut i2, mut j2) = (i1, j1);
            let (mut i3, mut j3) = (i, j);
            let mut pts: Vec<Pt> = Vec::new();
            loop {
                // Step 3.3: counter-clockwise from the neighbour after (i2, j2).
                let d2 = D.iter().position(|&(a, b)| (a, b) == (i2 - i3, j2 - j3)).unwrap_or(0);
                let mut east_zero = false;
                let mut next = (i3, j3);
                for k in 1..=8 {
                    let d = (d2 + 8 - k) % 8;
                    let (ni, nj) = (i3 + D[d].0, j3 + D[d].1);
                    if at(&f, ni, nj) != 0 {
                        next = (ni, nj);
                        break;
                    } else if d == 4 {
                        east_zero = true;
                    }
                }
                pts.push((j3 as i32 - 1, i3 as i32 - 1));
                let cell = &mut f[i3 as usize * pw + j3 as usize];
                if east_zero {
                    *cell = -nbd;
                } else if *cell == 1 {
                    *cell = nbd;
                }
                if next == (i, j) && (i3, j3) == (i1, j1) {
                    break;
                }
                i2 = i3;
                j2 = j3;
                (i3, j3) = next;
                if pts.len() > 4 * (w + 2) * (h + 2) {
                    break; // cannot happen on valid input; keeps a bug from looping forever
                }
            }
            out.push(simplify_chain(pts));
        }
    }
    out
}

/// Keeps only the points where the direction of travel changes.
fn simplify_chain(pts: Vec<Pt>) -> Vec<Pt> {
    let n = pts.len();
    if n < 3 {
        return pts;
    }
    let dir = |a: Pt, b: Pt| ((b.0 - a.0).signum(), (b.1 - a.1).signum());
    let keep: Vec<Pt> = (0..n).filter(|&i| dir(pts[(i + n - 1) % n], pts[i]) != dir(pts[i], pts[(i + 1) % n])).map(|i| pts[i]).collect();
    if keep.is_empty() { vec![pts[0]] } else { keep }
}

/// Area enclosed by a closed polygon (always positive).
pub fn contour_area(c: &[Pt]) -> f64 {
    let n = c.len();
    if n < 3 {
        return 0.0;
    }
    let mut s = 0i64;
    for i in 0..n {
        let (a, b) = (c[i], c[(i + 1) % n]);
        s += a.0 as i64 * b.1 as i64 - b.0 as i64 * a.1 as i64;
    }
    (s as f64 / 2.0).abs()
}

/// Perimeter of a closed polygon.
pub fn arc_length_closed(c: &[Pt]) -> f64 {
    let n = c.len();
    (0..n).map(|i| dist2(c[i], c[(i + 1) % n]).sqrt()).sum()
}

fn dist2(a: Pt, b: Pt) -> f64 {
    let (dx, dy) = ((a.0 - b.0) as f64, (a.1 - b.1) as f64);
    dx * dx + dy * dy
}

/// Squared distance from `p` to the line through `a` and `b` (to `a` when they coincide).
fn line_dist2(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = ((b.0 - a.0) as f64, (b.1 - a.1) as f64);
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 {
        return dist2(p, a);
    }
    let cross = (p.0 - a.0) as f64 * dy - (p.1 - a.1) as f64 * dx;
    cross * cross / len2
}

/// Douglas-Peucker on the open chain `c`: pushes the kept points strictly between its ends.
fn douglas_peucker(c: &[Pt], eps2: f64, out: &mut Vec<Pt>) {
    if c.len() < 3 {
        return;
    }
    let (a, b) = (c[0], c[c.len() - 1]);
    let (mut best, mut at) = (-1.0, 0);
    for (i, &p) in c.iter().enumerate().take(c.len() - 1).skip(1) {
        let d = line_dist2(p, a, b);
        if d > best {
            best = d;
            at = i;
        }
    }
    if best > eps2 {
        douglas_peucker(&c[..=at], eps2, out);
        out.push(c[at]);
        douglas_peucker(&c[at..], eps2, out);
    }
}

/// Simplifies a closed polygon. Starts from two far-apart points (found by three farthest-point sweeps, as OpenCV does).
pub fn approx_poly_dp_closed(c: &[Pt], eps: f64) -> Vec<Pt> {
    let n = c.len();
    if n < 3 {
        return c.to_vec();
    }
    let farthest = |from: usize| -> (usize, f64) {
        let mut best = (from, 0.0);
        for (j, &p) in c.iter().enumerate() {
            let d = dist2(p, c[from]);
            if d > best.1 {
                best = (j, d);
            }
        }
        best
    };
    let (mut ia, mut ib) = (0usize, 0usize);
    let mut far = 0.0;
    for _ in 0..3 {
        let (j, d) = farthest(ia);
        ib = j;
        far = d;
        std::mem::swap(&mut ia, &mut ib);
    }
    if far == 0.0 {
        return vec![c[0]];
    }
    let chain = |from: usize, to: usize| -> Vec<Pt> {
        let len = (to + n - from) % n;
        (0..=len).map(|k| c[(from + k) % n]).collect()
    };
    let eps2 = eps * eps;
    let mut out = vec![c[ia]];
    douglas_peucker(&chain(ia, ib), eps2, &mut out);
    out.push(c[ib]);
    douglas_peucker(&chain(ib, ia), eps2, &mut out);
    out
}

/// True when every turn of the closed polygon goes the same way (collinear points are allowed).
pub fn is_convex(c: &[Pt]) -> bool {
    let n = c.len();
    if n < 3 {
        return false;
    }
    let (mut pos, mut neg) = (false, false);
    for i in 0..n {
        let (a, b, d) = (c[i], c[(i + 1) % n], c[(i + 2) % n]);
        let cross = (b.0 - a.0) as i64 * (d.1 - b.1) as i64 - (b.1 - a.1) as i64 * (d.0 - b.0) as i64;
        pos |= cross > 0;
        neg |= cross < 0;
        if pos && neg {
            return false;
        }
    }
    true
}
