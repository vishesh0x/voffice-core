//! The presets that the menus do not offer: signs of mathematics, buttons, call-outs, tabs, gears and the less usual arrows.
//! The measures are those of `presetShapeDefinitions.xml` of ECMA-376; gears and the signs of some buttons are simpler.

use super::{ell_text, fo, fs, o, poly, polar_at, rect, rectp, ribbon, rrect, shd, so, tf, Cx, Outline, Pen, Pt, Rect, SubPath, EPS};

/// What goes beyond the box stays in it, for values that make no sense.
fn cap(v: f32, lo: f32, hi: f32) -> f32 {
    v.max(lo).min(hi.max(lo))
}

pub(super) fn more(n: &str, x: &Cx) -> Option<Outline> {
    connectors(n, x).or_else(|| callouts(n, x)).or_else(|| math(n, x)).or_else(|| button(n, x)).or_else(|| arrows(n, x)).or_else(|| others(n, x))
}

fn connectors(n: &str, x: &Cx) -> Option<Outline> {
    let (w, h) = (x.w, x.h);
    let (a, b, c) = (w * x.a(0, 50000.0), h * x.a(1, 50000.0), w * x.a(2, 50000.0));
    let p = Pen::default().m(0.0, 0.0);
    // Each curve ends in the middle of a part of the bent line.
    let mid = |p: f32, q: f32| (p + q) / 2.0;
    let p = match n {
        "bentConnector5" => p.l(a, 0.0).l(a, b).l(c, b).l(c, h).l(w, h),
        "curvedConnector4" => {
            let (y1, x3) = (b / 2.0, mid(a, w));
            p.c(a / 2.0, 0.0, a, y1 / 2.0, a, y1).c(a, mid(y1, b), mid(a, x3), b, x3, b).c(mid(x3, w), b, w, mid(b, h), w, h)
        }
        "curvedConnector5" => {
            let (y1, xm, y5) = (b / 2.0, mid(a, c), mid(b, h));
            p.c(a / 2.0, 0.0, a, y1 / 2.0, a, y1).c(a, mid(y1, b), mid(a, xm), b, xm, b).c(mid(xm, c), b, c, mid(b, y5), c, y5).c(c, mid(y5, h), mid(c, w), h, w, h)
        }
        _ => return None,
    };
    Some(Outline { paths: vec![so(p.v())], text: x.full(), open: true })
}

/// A box with a line to the thing that it speaks of. "accent" has a line beside the box, "border" one around it.
fn callouts(n: &str, x: &Cx) -> Option<Outline> {
    let (w, h) = (x.w, x.h);
    let (rest, accent) = n.strip_prefix("accent").map_or((n, false), |r| (r, true));
    let (rest, border) = rest.strip_prefix("Border").or_else(|| rest.strip_prefix("border")).map_or((rest, false), |r| (r, true));
    let defs: &[Pt] = match rest.strip_prefix("Callout").or_else(|| rest.strip_prefix("callout"))? {
        "1" => &[(18750.0, -8333.0), (112500.0, -38333.0)],
        "2" => &[(18750.0, -8333.0), (18750.0, -16667.0), (112500.0, -46667.0)],
        "3" => &[(18750.0, -8333.0), (18750.0, -16667.0), (100000.0, -16667.0), (112963.0, -8333.0)],
        _ => return None,
    };
    let at: Vec<Pt> = defs.iter().enumerate().map(|(i, &(dy, dx))| (w * x.a(2 * i + 1, dx), h * x.a(2 * i, dy))).collect();
    let mut paths = vec![if border { fs(rect(w, h)) } else { fo(rect(w, h)) }];
    if accent {
        paths.push(so(Pen::default().m(at[0].0, 0.0).l(at[0].0, h).v()));
    }
    paths.push(so(Pen::default().pts(&at).v()));
    Some(o(paths, x.full()))
}

/// Half of the width of the bars of a sign, as a share of its box.
const BAR: f32 = 0.36745;

fn math(n: &str, x: &Cx) -> Option<Outline> {
    let (w, h, hc, vc, ss) = (x.w, x.h, x.hc, x.vc, x.ss);
    let dx = w * BAR;
    let bar = |y0: f32, y1: f32| rectp(hc - dx, y0, hc + dx, y1);
    Some(match n {
        "mathMinus" => {
            let d = h * cap(x.a(0, 23520.0), 0.0, 1.0) / 2.0;
            o(vec![fs(poly(&bar(vc - d, vc + d)))], (hc - dx, vc - d, hc + dx, vc + d))
        }
        "mathPlus" => {
            let d = ss * cap(x.a(0, 23520.0), 0.0, 2.0 * BAR) / 2.0;
            let dy = h * BAR;
            let c = poly(&[
                (hc - dx, vc - d), (hc - d, vc - d), (hc - d, vc - dy), (hc + d, vc - dy), (hc + d, vc - d), (hc + dx, vc - d),
                (hc + dx, vc + d), (hc + d, vc + d), (hc + d, vc + dy), (hc - d, vc + dy), (hc - d, vc + d), (hc - dx, vc + d),
            ]);
            o(vec![fs(c)], (hc - dx, vc - d, hc + dx, vc + d))
        }
        "mathMultiply" => {
            let th = ss * cap(x.a(0, 23520.0), 0.0, 0.51965);
            let a = h.max(EPS).atan2(w.max(EPS));
            let (s, c, t) = (a.sin(), a.cos(), a.tan());
            let len = w.hypot(h) * (1.0 - 0.51965) / 2.0;
            let (xa, ya) = (c * len - s * th / 2.0, s * len + c * th / 2.0);
            let (xb, yb) = (c * len + s * th / 2.0, s * len - c * th / 2.0);
            let yc = (hc - xb) * t + yb;
            let xl = xa + (vc - ya) / t;
            let p = [(xa, ya), (xb, yb), (hc, yc), (w - xb, yb), (w - xa, ya), (w - xl, vc), (w - xa, h - ya), (w - xb, h - yb), (hc, h - yc), (xb, h - yb), (xa, h - ya), (xl, vc)];
            // In a very thin box the ends would go out of it.
            o(vec![fs(poly(&p.map(|p| (cap(p.0, 0.0, w), cap(p.1, 0.0, h)))))], (xa, yb, w - xa, h - yb))
        }
        "mathDivide" => {
            let a1 = cap(x.a(0, 23520.0), 0.01, BAR);
            let most = ((2.0 * BAR - a1) / 4.0).min(BAR * w / h.max(EPS));
            let a3 = cap(x.a(2, 11760.0), most.min(0.01), most);
            let a2 = cap(x.a(1, 5880.0), 0.0, 2.0 * BAR - 4.0 * a3 - a1);
            let (d, r) = (h * a1 / 2.0, h * a3);
            let y = vc - d - h * a2 - r;
            let dot = |y: f32| fs(Pen::default().ell(hc, y, r, r, false).v());
            o(vec![dot(y), dot(h - y), fs(poly(&bar(vc - d, vc + d)))], (hc - dx, vc - d, hc + dx, vc + d))
        }
        "mathEqual" | "mathNotEqual" => {
            let equal = n == "mathEqual";
            let a1 = cap(x.a(0, 23520.0), 0.0, if equal { BAR } else { 0.5 });
            let a2 = cap(x.a(if equal { 1 } else { 2 }, 11760.0), 0.0, 1.0 - 2.0 * a1);
            let (high, d) = (h * a1, h * a2 / 2.0);
            let (y1, y2, y3, y4) = (vc - d - high, vc - d, vc + d, vc + d + high);
            let text = (hc - dx, y1, hc + dx, y4);
            if equal {
                return Some(o(vec![fs(poly(&bar(y1, y2))), fs(poly(&bar(y3, y4)))], text));
            }
            let lean = (cap(x.deg(1, 6_600_000.0), 70.0, 110.0) - 90.0).to_radians();
            let top = lean.tan() * vc;
            let len = top.hypot(vc).max(EPS);
            let half = len * high / vc.max(EPS) / 2.0;
            // The line in its height, at its left and its right side.
            let left = |y: f32| hc + top * (1.0 - y / vc.max(EPS)) - half;
            let right = |y: f32| left(y) + 2.0 * half;
            // Its ends are at right angles to it.
            let (cut, rise) = (high * vc / len, high * top / len);
            let (lx, ly, rx, ry) = if lean > 0.0 { (left(0.0), 0.0, left(0.0) + cut, rise) } else { (right(0.0) - cut, -rise, right(0.0), 0.0) };
            let p = [
                (hc - dx, y1), (left(y1), y1), (lx, ly), (rx, ry), (right(y1), y1), (hc + dx, y1), (hc + dx, y2), (right(y2), y2), (right(y3), y3), (hc + dx, y3),
                (hc + dx, y4), (right(y4), y4), (w - lx, h - ly), (w - rx, h - ry), (left(y4), y4), (hc - dx, y4), (hc - dx, y3), (left(y3), y3), (left(y2), y2), (hc - dx, y2),
            ];
            o(vec![fs(poly(&p))], text)
        }
        _ => return None,
    })
}

/// A button with a sign on it, which is three quarters of the shorter side.
fn button(n: &str, x: &Cx) -> Option<Outline> {
    let sign = n.strip_prefix("actionButton")?;
    let s = x.ss * 0.75;
    let (l, t) = (x.hc - s / 2.0, x.vc - s / 2.0);
    // Places in the square of the sign, from 0 to 1.
    let all = |p: &[Pt]| -> Vec<Pt> { p.iter().map(|p| (l + p.0 * s, t + p.1 * s)).collect() };
    let dark = |p: &[Pt]| shd(poly(&all(p)), -1);
    let light = |p: &[Pt]| shd(poly(&all(p)), 1);
    let round = |x: f32, y: f32, r: f32, shade: i8| shd(Pen::default().ell(l + x * s, t + y * s, r * s, r * s, false).v(), shade);
    let line = |p: &[Pt]| so(Pen::default().pts(&all(p)).v());
    let mirror = |p: &[Pt]| -> Vec<Pt> { p.iter().map(|p| (1.0 - p.0, p.1)).collect() };
    const BACK: [Pt; 3] = [(0.0, 0.5), (1.0, 0.0), (1.0, 1.0)];
    const FIRST: [Pt; 3] = [(0.25, 0.5), (1.0, 0.0), (1.0, 1.0)];
    const STOP: [Pt; 4] = [(0.0, 0.0), (0.125, 0.0), (0.125, 1.0), (0.0, 1.0)];
    let parts: Vec<SubPath> = match sign {
        "Blank" => vec![so(poly(&rectp(x.ss / 50.0, x.ss / 50.0, x.w - x.ss / 50.0, x.h - x.ss / 50.0)))],
        "BackPrevious" => vec![dark(&BACK)],
        "ForwardNext" => vec![dark(&mirror(&BACK))],
        "Beginning" => vec![dark(&FIRST), dark(&STOP)],
        "End" => vec![dark(&mirror(&FIRST)), dark(&mirror(&STOP))],
        "Home" => {
            let k = |v: f32| v / 16.0;
            vec![
                dark(&[(k(2.0), 0.5), (k(14.0), 0.5), (k(14.0), 1.0), (k(2.0), 1.0)]),
                dark(&[(0.5, 0.0), (k(11.0), k(3.0)), (k(11.0), k(1.0)), (k(13.0), k(1.0)), (k(13.0), k(5.0)), (1.0, 0.5), (0.0, 0.5)]),
                light(&[(k(7.0), 0.75), (k(9.0), 0.75), (k(9.0), 1.0), (k(7.0), 1.0)]),
            ]
        }
        "Document" => vec![
            dark(&[(0.125, 0.0), (0.625, 0.0), (0.875, 0.25), (0.875, 1.0), (0.125, 1.0)]),
            light(&[(0.625, 0.0), (0.625, 0.25), (0.875, 0.25)]),
        ],
        "Sound" => vec![
            dark(&[(0.0, 0.3125), (0.3125, 0.3125), (0.625, 0.0), (0.625, 1.0), (0.3125, 0.6875), (0.0, 0.6875)]),
            line(&[(0.75, 0.3125), (1.0, 0.125)]),
            line(&[(0.75, 0.5), (1.0, 0.5)]),
            line(&[(0.75, 0.6875), (1.0, 0.875)]),
        ],
        "Movie" => vec![
            dark(&[(0.0, 0.3), (0.7, 0.3), (0.7, 0.42), (0.85, 0.3), (1.0, 0.3), (1.0, 0.7), (0.85, 0.7), (0.7, 0.58), (0.7, 0.72), (0.0, 0.72)]),
            round(0.17, 0.2, 0.1, -1),
            round(0.47, 0.2, 0.1, -1),
        ],
        "Return" => {
            let c = |px: f32, py: f32| (l + px * s, t + py * s);
            let (q, r, far) = (c(0.5, 0.625), c(0.375, 0.625), 0.375 * s);
            let p = Pen::default().pts(&[c(0.875, 0.25), c(0.6875, 0.0), c(0.5, 0.25), c(0.625, 0.25)]).arc(q.0, q.1, 0.125 * s, 0.125 * s, 0.0, 90.0);
            let p = p.arc(r.0, r.1, 0.125 * s, 0.125 * s, 90.0, 90.0).lp(c(0.25, 0.25)).lp(c(0.0, 0.25)).lp(c(0.0, 0.625));
            vec![shd(p.arc(r.0, r.1, far, far, 180.0, -90.0).arc(r.0, r.1, far, far, 90.0, -90.0).lp(c(0.75, 0.25)).z().v(), -1)]
        }
        "Information" => vec![
            round(0.5, 0.5, 0.5, -1),
            round(0.5, 0.2, 0.09, 1),
            light(&[(0.36, 0.36), (0.58, 0.36), (0.58, 0.77), (0.66, 0.77), (0.66, 0.85), (0.34, 0.85), (0.34, 0.77), (0.42, 0.77), (0.42, 0.44), (0.36, 0.44)]),
        ],
        "Help" => {
            let c = |px: f32, py: f32| (l + px * s, t + py * s);
            let m = c(0.5, 0.28);
            // The hook from its left end over the top to the stem, and back on its inner side.
            let p = Pen::default().arc(m.0, m.1, 0.28 * s, 0.28 * s, 180.0, 235.0).lp(c(0.57, 0.6)).lp(c(0.57, 0.74)).lp(c(0.43, 0.74)).lp(c(0.43, 0.53));
            vec![shd(p.arc(m.0, m.1, 0.14 * s, 0.14 * s, 55.0, -235.0).z().v(), -1), round(0.5, 0.9, 0.09, -1)]
        }
        _ => return None,
    };
    Some(o([vec![fs(rect(x.w, x.h))], parts].concat(), x.full()))
}

fn arrows(n: &str, x: &Cx) -> Option<Outline> {
    let (w, h, hc, vc, ss) = (x.w, x.h, x.hc, x.vc, x.ss);
    let both = |w: f32, h: f32| -> (Vec<Pt>, Rect) {
        let (hc, vc) = (w / 2.0, h / 2.0);
        let d2 = cap(ss * x.a(1, 25000.0), 0.0, vc);
        let d1 = cap(ss * x.a(0, 25000.0) / 2.0, 0.0, d2);
        let x1 = cap(ss * x.a(2, 25000.0), 0.0, hc);
        let d = cap(w * x.a(3, 48123.0) / 2.0, 0.0, hc - x1);
        let p = vec![
            (0.0, vc), (x1, vc - d2), (x1, vc - d1), (hc - d, vc - d1), (hc - d, 0.0), (hc + d, 0.0), (hc + d, vc - d1), (w - x1, vc - d1), (w - x1, vc - d2),
            (w, vc), (w - x1, vc + d2), (w - x1, vc + d1), (hc + d, vc + d1), (hc + d, h), (hc - d, h), (hc - d, vc + d1), (x1, vc + d1), (x1, vc + d2),
        ];
        (p, (hc - d, 0.0, hc + d, h))
    };
    Some(match n {
        "leftRightArrowCallout" => {
            let (p, text) = both(w, h);
            o(vec![fs(poly(&p))], text)
        }
        "upDownArrowCallout" => {
            let (p, t) = both(h, w);
            o(vec![fs(poly(&p.iter().map(|p| (p.1, p.0)).collect::<Vec<_>>()))], (t.1, t.0, t.3, t.2))
        }
        "quadArrowCallout" => {
            let a2 = cap(x.a(1, 18515.0), 0.0, 0.5);
            let a1 = cap(x.a(0, 18515.0), 0.0, 2.0 * a2);
            let a3 = cap(x.a(2, 18515.0), 0.0, 0.5 - a2);
            let a4 = cap(x.a(3, 48123.0), a1, 1.0 - 2.0 * a3);
            let (d2, d3, head, dx, dy) = (ss * a2, ss * a1 / 2.0, ss * a3, w * a4 / 2.0, h * a4 / 2.0);
            // A quarter of the outline, from the point at the left to the one at the top; the others are its mirror pictures.
            let q = [(0.0, vc), (head, vc - d2), (head, vc - d3), (hc - dx, vc - d3), (hc - dx, vc - dy), (hc - d3, vc - dy), (hc - d3, head), (hc - d2, head), (hc, 0.0)];
            let mut p: Vec<Pt> = q.to_vec();
            p.extend(q.iter().rev().skip(1).map(|p| (w - p.0, p.1)));
            p.extend(q.iter().skip(1).map(|p| (w - p.0, h - p.1)));
            p.extend(q.iter().rev().skip(1).take(7).map(|p| (p.0, h - p.1)));
            o(vec![fs(poly(&p))], (hc - dx, vc - dy, hc + dx, vc + dy))
        }
        "leftRightRibbon" => {
            let a3 = cap(x.a(2, 16667.0), 0.0, 0.33333);
            let a1 = cap(x.a(0, 50000.0), 0.0, 1.0 - a3);
            let wd = w / 32.0;
            let x1 = ss * cap(x.a(1, 50000.0), 0.0, (hc - wd).max(0.0) / ss.max(EPS));
            let (d1, d2) = (h * a1 / 2.0, -h * a3 / 2.0);
            let (l1, l2) = (vc + d2 - d1, vc + d2);
            let (l4, r4) = (2.0 * l2, vc + d1 - d2);
            let (l3, r1, r3) = (l4 - l1, h - l4, h - l2);
            let r2 = h - l3;
            let (hr, x2, x3, x4) = (ss * a3 / 4.0, hc - wd, hc + wd, w - x1);
            let c = Pen::default().pts(&[(0.0, l2), (x1, 0.0), (x1, l1), (hc, l1)]);
            let c = c.arc(hc, l1 + hr, wd, hr, 270.0, 180.0).arc(hc, l1 + 3.0 * hr, wd, hr, 270.0, -180.0);
            let c = c.lp((x4, r2)).lp((x4, r1)).lp((w, r3)).lp((x4, h)).lp((x4, r4)).lp((hc, r4)).arc(hc, r4 - hr, wd, hr, 90.0, 90.0).lp((x2, l3)).lp((x1, l3)).lp((x1, l4)).z();
            let fold = Pen::default().m(x3, l1 + hr).arc(hc, l1 + hr, wd, hr, 0.0, 90.0).arc(hc, l1 + 3.0 * hr, wd, hr, 270.0, -180.0).lp((x3, r2)).z();
            o(vec![fs(c.v()), shd(fold.v(), -1)], (x1, l1, x4, r4))
        }
        "leftCircularArrow" => {
            // The arrow that goes the other way around is the usual one upside down.
            let d = |i: usize, v: f32| x.adj.get(i).copied().filter(|v| v.is_finite()).unwrap_or(v);
            let adj = [d(0, 12500.0), -d(1, -1_142_319.0), 21_600_000.0 - d(2, 1_142_319.0), 21_600_000.0 - d(3, 10_800_000.0), d(4, 12500.0)];
            let r = super::outline("circularArrow", w, h, &adj);
            let t = r.text;
            o(r.paths.into_iter().map(|p| SubPath { cmds: tf(&p.cmds, |x, y| (x, h - y)), ..p }).collect(), (t.0, h - t.3, t.2, h - t.1))
        }
        "leftRightCircularArrow" => {
            let head = cap(x.a(4, 12500.0), 0.0, 0.25);
            let thick = ss * cap(x.a(0, 12500.0), 0.0, 2.0 * head);
            let point = cap(x.deg(1, 1_142_319.0), 0.0, 90.0);
            let (end, start) = (x.deg(2, 20_457_681.0).rem_euclid(360.0), x.deg(3, 11_942_319.0).rem_euclid(360.0));
            let mid = ss * head;
            let (rx, ry) = ((hc - mid).max(0.0), (vc - mid).max(0.0));
            let (out, inn) = ((rx + thick / 2.0, ry + thick / 2.0), ((rx - thick / 2.0).max(0.0), (ry - thick / 2.0).max(0.0)));
            let sw = (end - start).rem_euclid(360.0);
            let at = |a: f32, d: f32| polar_at(hc, vc, (rx + d).max(0.0), (ry + d).max(0.0), a);
            let c = Pen::default().pts(&[at(start, mid), at(start, thick / 2.0)]).arc(hc, vc, out.0, out.1, start, sw).lp(at(end, mid)).lp(at(end + point, 0.0)).lp(at(end, -mid));
            let c = c.lp(at(end, -thick / 2.0)).arc(hc, vc, inn.0, inn.1, end, -sw).lp(at(start, -mid)).lp(at(start - point, 0.0)).z();
            // A point of a head does not go out of the box.
            o(vec![fs(tf(&c.v(), |px, py| (cap(px, 0.0, w), cap(py, 0.0, h))))], ell_text(w, h))
        }
        "swooshArrow" => {
            let (a, b) = (h * cap(x.a(0, 25000.0), 0.01, 0.75), cap(ss * x.a(1, 16667.0), 0.0, 0.7 * w));
            let (xb, yb) = (w - b, ss / 8.0);
            let lean = (90.0f32 / 14.0).to_radians().tan();
            let (xc, yf, xf) = (xb - lean * yb, yb + a, xb + lean * a);
            let (xe, ye) = (xf + lean * yb, yf + yb);
            let c = Pen::default().m(0.0, h).q(w / 6.0, h / 3.0, xb, yb).l(xc, 0.0).l(w, ye / 2.0 - h / 20.0).l(xe, ye).l(xf, yf).q(w / 4.0, yf + h / 12.0, 0.0, h).z();
            // A thick arrow in a low box stays in it.
            o(vec![fs(tf(&c.v(), |px, py| (cap(px, 0.0, w), cap(py, 0.0, h))))], x.full())
        }
        _ => return None,
    })
}

fn others(n: &str, x: &Cx) -> Option<Outline> {
    let (w, h, hc, vc, ss) = (x.w, x.h, x.hc, x.vc, x.ss);
    let half = |i: usize, d: f32| ss * cap(x.a(i, d), 0.0, 0.5);
    let line = |a: Pt, b: Pt| so(Pen::default().pts(&[a, b]).v());
    Some(match n {
        "chartPlus" | "chartX" | "chartStar" => {
            let mut p = vec![fo(rect(w, h))];
            if n != "chartPlus" {
                p.extend([line((0.0, 0.0), (w, h)), line((w, 0.0), (0.0, h))]);
            }
            if n != "chartX" {
                p.push(line((hc, 0.0), (hc, h)));
            }
            if n == "chartPlus" {
                p.push(line((0.0, vc), (w, vc)));
            }
            o(p, x.full())
        }
        "cornerTabs" | "squareTabs" | "plaqueTabs" => {
            let d = (w.hypot(h) / 20.0).min(ss / 2.0);
            // The part at the top left corner, and its mirror pictures.
            let one = match n {
                "cornerTabs" => poly(&[(0.0, 0.0), (d, 0.0), (0.0, d)]),
                "squareTabs" => poly(&rectp(0.0, 0.0, d, d)),
                _ => Pen::default().m(0.0, 0.0).l(d, 0.0).arc(0.0, 0.0, d, d, 0.0, 90.0).z().v(),
            };
            let at = |fx: bool, fy: bool| fs(tf(&one, |px, py| (if fx { w - px } else { px }, if fy { h - py } else { py })));
            o(vec![at(false, false), at(true, false), at(true, true), at(false, true)], (d, d, w - d, h - d))
        }
        "ribbon" | "ellipseRibbon" => {
            let r = ribbon(x, n == "ellipseRibbon");
            let t = r.text;
            o(r.paths.into_iter().map(|p| SubPath { cmds: tf(&p.cmds, |x, y| (x, h - y)), ..p }).collect(), (t.0, h - t.3, t.2, h - t.1))
        }
        "flowChartOfflineStorage" => o(vec![fs(poly(&[(0.0, 0.0), (w, 0.0), (hc, h)])), line((w * 0.4, h * 0.8), (w * 0.6, h * 0.8))], (w / 4.0, 0.0, w * 0.75, vc)),
        "funnel" => {
            let (d, a) = (ss / 20.0, 8.0);
            let (rx, ry) = (w / 8.0, h / 16.0);
            let c = Pen::default().arc(hc, h / 4.0, hc, h / 4.0, 180.0 - a, 180.0 + 2.0 * a).arc(hc, h - ry, rx, ry, a, 180.0 - 2.0 * a).z();
            o(vec![fs(c.ell(hc, h / 4.0, (hc - d).max(0.0), (h / 4.0 - d).max(0.0), true).v())], x.full())
        }
        "gear6" | "gear9" => {
            let (count, first, tooth, flat) = if n == "gear6" { (6, 330.0, 15000.0, 3526.0) } else { (9, 310.0, 10000.0, 1763.0) };
            let th = ss * cap(x.a(0, tooth), 0.0, 0.2);
            let fl = ss * cap(x.a(1, flat), 0.0, 0.05358);
            let (rx, ry) = ((hc - th).max(0.0), (vc - th).max(0.0));
            // Half of a tooth at its foot and at its top, as angles.
            let r = ((rx + ry) / 2.0).max(EPS);
            let (foot, top) = ((((th + fl) / 2.0) / r).to_degrees().min(150.0 / count as f32), ((th / 4.0 + fl / 2.0) / (r + th)).to_degrees());
            let step = 360.0 / count as f32;
            let c = (0..count).fold(Pen::default(), |p, i| {
                let a = first + step * i as f32;
                let p = p.arc(hc, vc, rx, ry, a - step + foot, step - 2.0 * foot);
                p.lp(polar_at(hc, vc, rx + th, ry + th, a - top)).lp(polar_at(hc, vc, rx + th, ry + th, a + top))
            });
            o(vec![fs(c.z().v())], (hc - rx * 0.7, vc - ry * 0.7, hc + rx * 0.7, vc + ry * 0.7))
        }
        "nonIsoscelesTrapezoid" => {
            let (a, b) = (cap(ss * x.a(0, 25000.0), 0.0, w), cap(ss * x.a(1, 25000.0), 0.0, w));
            let (l, r) = (a.min(w - b), (w - b).max(a).min(w));
            o(vec![fs(poly(&[(0.0, h), (l, 0.0), (r, 0.0), (w, h)]))], (l / 2.0, h / 3.0, (w + r) / 2.0, h))
        }
        "pieWedge" => {
            let k = 1.0 - std::f32::consts::FRAC_1_SQRT_2;
            o(vec![fs(Pen::default().m(0.0, h).arc(w, h, w, h, 180.0, 90.0).l(w, h).z().v())], (w * k, h * k, w, h))
        }
        "round2DiagRect" => {
            let (a, b) = (half(0, 16667.0), half(1, 0.0));
            let d = a.max(b) * 0.29289;
            o(vec![fs(rrect(0.0, 0.0, w, h, [(a, a), (b, b), (a, a), (b, b)]).v())], (d, d, w - d, h - d))
        }
        "snip2DiagRect" => {
            let (a, b) = (half(0, 0.0), half(1, 16667.0));
            let d = a.max(b) / 2.0;
            o(vec![fs(poly(&[(a, 0.0), (w - b, 0.0), (w, b), (w, h - a), (w - a, h), (b, h), (0.0, h - b), (0.0, a)]))], (d, d, w - d, h - d))
        }
        "snipRoundRect" => {
            let (a, b) = (half(0, 16667.0), half(1, 16667.0));
            let c = Pen::default().m(0.0, h).l(0.0, a).arc(a, a, a, a, 180.0, 90.0).l(w - b, 0.0).l(w, b).l(w, h).z();
            o(vec![fs(c.v())], (a * 0.29289, a * 0.29289, w - b / 2.0, h))
        }
        _ => return None,
    })
}
