//! Placing objects on a slide: align, distribute, snap to guides, drawing order, groups and flips.
//!
//! Every rectangle is (x, y, w, h) in fractions of the slide, so the slide is (0, 0, 1, 1).

/// A box on the slide: left, top, width, height (fractions of the slide).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

impl Rect {
    pub const SLIDE: Rect = Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect { Rect { x, y, w, h } }
    pub fn right(&self) -> f32 { self.x + self.w }
    pub fn bottom(&self) -> f32 { self.y + self.h }
    pub fn cx(&self) -> f32 { self.x + self.w / 2.0 }
    pub fn cy(&self) -> f32 { self.y + self.h / 2.0 }
}

/// How to line objects up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align { Left, Center, Right, Top, Middle, Bottom }

/// The smallest box around all `rects` (the slide when empty).
pub fn bounds(rects: &[Rect]) -> Rect {
    if rects.is_empty() { return Rect::SLIDE }
    let l = rects.iter().map(|r| r.x).fold(f32::INFINITY, f32::min);
    let t = rects.iter().map(|r| r.y).fold(f32::INFINITY, f32::min);
    let r = rects.iter().map(|r| r.right()).fold(f32::NEG_INFINITY, f32::max);
    let b = rects.iter().map(|r| r.bottom()).fold(f32::NEG_INFINITY, f32::max);
    Rect::new(l, t, r - l, b - t)
}

/// Lines the objects up on one edge or centre line: of the slide when `to_slide` or when only one object is given,
/// else of the selection's bounds (as office suites do). Sizes do not change.
pub fn align(rects: &[Rect], how: Align, to_slide: bool) -> Vec<Rect> {
    let f = if to_slide || rects.len() < 2 { Rect::SLIDE } else { bounds(rects) };
    rects.iter().map(|r| {
        let mut n = *r;
        match how {
            Align::Left => n.x = f.x,
            Align::Center => n.x = f.cx() - r.w / 2.0,
            Align::Right => n.x = f.right() - r.w,
            Align::Top => n.y = f.y,
            Align::Middle => n.y = f.cy() - r.h / 2.0,
            Align::Bottom => n.y = f.bottom() - r.h,
        }
        n
    }).collect()
}

/// Spaces the objects with equal gaps across (`horizontal`) or down. Between the outer objects of the selection, or across
/// the whole slide when `to_slide` (needed for fewer than 3 objects). Results are in the input order.
pub fn distribute(rects: &[Rect], horizontal: bool, to_slide: bool) -> Vec<Rect> {
    let n = rects.len();
    if n == 0 || (n < 3 && !to_slide) { return rects.to_vec() }
    let pos = |r: &Rect| if horizontal { r.x } else { r.y };
    let len = |r: &Rect| if horizontal { r.w } else { r.h };
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| (pos(&rects[a]) + len(&rects[a]) / 2.0).total_cmp(&(pos(&rects[b]) + len(&rects[b]) / 2.0)));
    let (start, end) = if to_slide { (0.0, 1.0) } else {
        let f = bounds(rects);
        if horizontal { (f.x, f.right()) } else { (f.y, f.bottom()) }
    };
    let total: f32 = rects.iter().map(len).sum();
    let gaps = if to_slide { n + 1 } else { n - 1 } as f32;
    let gap = (end - start - total) / gaps;
    let mut at = if to_slide { start + gap } else { start };
    let mut out = rects.to_vec();
    for &i in &order {
        if horizontal { out[i].x = at } else { out[i].y = at }
        at += len(&rects[i]) + gap;
    }
    out
}

/// A guide line shown while an object snaps: vertical lines have an x position, horizontal ones a y position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guide { pub vertical: bool, pub pos: f32 }

/// Where a dragged object lands and which guides to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct Snap { pub rect: Rect, pub guides: Vec<Guide> }

fn snap_axis(edges: [f32; 3], targets: &[f32], tol: f32) -> Option<(f32, f32)> {
    let mut best: Option<(f32, f32)> = None; // (shift, line)
    for e in edges {
        for &t in targets {
            let d = t - e;
            if d.abs() <= tol && best.is_none_or(|(s, _)| d.abs() < s.abs()) { best = Some((d, t)) }
        }
    }
    best
}

/// Snaps a dragged box: its edges and centre lines go to the slide's edges and centre and to the edges and centres of
/// `others` when they are within `tol` (a fraction of the slide); otherwise, with `grid` (a fraction), its top-left corner
/// goes to the grid. The size never changes.
pub fn snap(moving: Rect, others: &[Rect], grid: Option<f32>, tol: f32) -> Snap {
    let mut xs = vec![0.0, 0.5, 1.0];
    let mut ys = vec![0.0, 0.5, 1.0];
    for o in others { xs.extend([o.x, o.cx(), o.right()]); ys.extend([o.y, o.cy(), o.bottom()]); }
    let mut r = moving;
    let mut guides = Vec::new();
    match snap_axis([r.x, r.cx(), r.right()], &xs, tol) {
        Some((d, line)) => { r.x += d; guides.push(Guide { vertical: true, pos: line }) }
        None => if let Some(g) = grid.filter(|g| *g > 0.0) { r.x = (r.x / g).round() * g },
    }
    match snap_axis([r.y, r.cy(), r.bottom()], &ys, tol) {
        Some((d, line)) => { r.y += d; guides.push(Guide { vertical: false, pos: line }) }
        None => if let Some(g) = grid.filter(|g| *g > 0.0) { r.y = (r.y / g).round() * g },
    }
    Snap { rect: r, guides }
}

/// Snaps the moving corner of a box that is being resized (the opposite corner stays): right/bottom when `from_end`, else left/top.
pub fn snap_resize(r: Rect, others: &[Rect], grid: Option<f32>, tol: f32, from_end: (bool, bool)) -> Snap {
    let mut xs = vec![0.0, 0.5, 1.0];
    let mut ys = vec![0.0, 0.5, 1.0];
    for o in others { xs.extend([o.x, o.cx(), o.right()]); ys.extend([o.y, o.cy(), o.bottom()]); }
    let mut out = r;
    let mut guides = Vec::new();
    let one = |v: f32, ts: &[f32]| ts.iter().map(|&t| (t - v, t)).filter(|(d, _)| d.abs() <= tol).min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
    let ex = if from_end.0 { r.right() } else { r.x };
    let nx = match one(ex, &xs) { Some((_, t)) => { guides.push(Guide { vertical: true, pos: t }); t } None => grid.map_or(ex, |g| (ex / g).round() * g) };
    if from_end.0 { out.w = (nx - r.x).max(0.0) } else { out.w = (r.right() - nx).max(0.0); out.x = nx }
    let ey = if from_end.1 { r.bottom() } else { r.y };
    let ny = match one(ey, &ys) { Some((_, t)) => { guides.push(Guide { vertical: false, pos: t }); t } None => grid.map_or(ey, |g| (ey / g).round() * g) };
    if from_end.1 { out.h = (ny - r.y).max(0.0) } else { out.h = (r.bottom() - ny).max(0.0); out.y = ny }
    Snap { rect: out, guides }
}

/// Changes to the drawing order (back to front).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZMove { Forward, Backward, ToFront, ToBack }

/// The new drawing order (back to front) after moving the objects in `sel` (they keep their order among themselves).
pub fn reorder(order: &[u32], sel: &[u32], how: ZMove) -> Vec<u32> {
    let is_sel = |id: &u32| sel.contains(id);
    match how {
        ZMove::ToFront => order.iter().copied().filter(|i| !is_sel(i)).chain(order.iter().copied().filter(is_sel)).collect(),
        ZMove::ToBack => order.iter().copied().filter(is_sel).chain(order.iter().copied().filter(|i| !is_sel(i))).collect(),
        ZMove::Forward => {
            let mut v = order.to_vec();
            for i in (0..v.len().saturating_sub(1)).rev() { if is_sel(&v[i]) && !is_sel(&v[i + 1]) { v.swap(i, i + 1) } }
            v
        }
        ZMove::Backward => {
            let mut v = order.to_vec();
            for i in 1..v.len() { if is_sel(&v[i]) && !is_sel(&v[i - 1]) { v.swap(i, i - 1) } }
            v
        }
    }
}

/// A group's frame: the bounds of its children.
pub fn group_frame(children: &[Rect]) -> Rect { bounds(children) }

/// Where a child of a group is on the slide. DrawingML stores children in the group's own space (`ch` = chOff/chExt) and
/// the group's place on the slide in `frame` (off/ext); the child is mapped from one to the other.
pub fn child_on_slide(child: Rect, ch: Rect, frame: Rect) -> Rect {
    let sx = if ch.w > 0.0 { frame.w / ch.w } else { 1.0 };
    let sy = if ch.h > 0.0 { frame.h / ch.h } else { 1.0 };
    Rect::new(frame.x + (child.x - ch.x) * sx, frame.y + (child.y - ch.y) * sy, child.w * sx, child.h * sy)
}

/// Moves and resizes every child when its group's frame changes from `old` to `new`.
pub fn resize_group(children: &[Rect], old: Rect, new: Rect) -> Vec<Rect> {
    children.iter().map(|c| child_on_slide(*c, old, new)).collect()
}

/// The object's state after a flip: flipping across the vertical axis (`horizontal`) or the horizontal one toggles that flip
/// flag and mirrors the rotation (r -> 360 - r), as office suites do. Returns (rotation, flip_h, flip_v).
pub fn flip(rotation_deg: f32, flip_h: bool, flip_v: bool, horizontal: bool) -> (f32, bool, bool) {
    let r = (360.0 - rotation_deg).rem_euclid(360.0);
    if horizontal { (r, !flip_h, flip_v) } else { (r, flip_h, !flip_v) }
}

/// The axis-aligned box around `r` turned by `deg` (clockwise) about its centre, in slide units of `aspect` = width / height.
pub fn rotated_bounds(r: Rect, deg: f32, aspect: f32) -> Rect {
    let a = deg.to_radians();
    let (s, c) = (a.sin().abs(), a.cos().abs());
    let (w, h) = (r.w * aspect, r.h); // to square units
    let (bw, bh) = (w * c + h * s, w * s + h * c);
    let (bw, bh) = (bw / aspect, bh);
    Rect::new(r.cx() - bw / 2.0, r.cy() - bh / 2.0, bw, bh)
}

/// Keeps a box on the slide (moved, not resized, unless it is larger than the slide).
pub fn keep_on_slide(r: Rect) -> Rect {
    let w = r.w.min(1.0);
    let h = r.h.min(1.0);
    Rect::new(r.x.clamp(0.0, 1.0 - w), r.y.clamp(0.0, 1.0 - h), w, h)
}

/// Moves objects by a step (arrow keys): `big` moves 10 times further. `step` is a fraction of the slide.
pub fn nudge(r: Rect, dx: i32, dy: i32, step: f32, big: bool) -> Rect {
    let k = if big { step * 10.0 } else { step };
    Rect::new(r.x + dx as f32 * k, r.y + dy as f32 * k, r.w, r.h)
}

/// A point on the slide (fractions of the slide, like [`Rect`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point { pub x: f32, pub y: f32 }

impl Point {
    pub fn new(x: f32, y: f32) -> Point { Point { x, y } }
}

/// A compass side of a box, where a connector attaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side { Top, Right, Bottom, Left }

impl Side {
    /// The side for an id: 0 top, 1 right, 2 bottom, 3 left (anything else is top).
    pub fn from_id(id: u8) -> Side {
        match id { 1 => Side::Right, 2 => Side::Bottom, 3 => Side::Left, _ => Side::Top }
    }
    pub fn id(&self) -> u8 {
        match self { Side::Top => 0, Side::Right => 1, Side::Bottom => 2, Side::Left => 3 }
    }
    /// The unit vector pointing out of this side.
    fn normal(&self) -> Point {
        match self {
            Side::Top => Point::new(0.0, -1.0),
            Side::Right => Point::new(1.0, 0.0),
            Side::Bottom => Point::new(0.0, 1.0),
            Side::Left => Point::new(-1.0, 0.0),
        }
    }
    fn horizontal(&self) -> bool { matches!(self, Side::Left | Side::Right) }
}

/// A usable copy of `r` for connector maths: non-finite fields become 0, sizes are not negative,
/// and everything is kept far from overflow, so routes never contain NaN or infinity.
fn sane(r: Rect) -> Rect {
    let pos = |v: f32| if v.is_finite() { v.clamp(-1e30, 1e30) } else { 0.0 };
    let len = |v: f32| if v.is_finite() { v.clamp(0.0, 1e30) } else { 0.0 };
    Rect::new(pos(r.x), pos(r.y), len(r.w), len(r.h))
}

/// Where a connector attaches to `r`: on `side`, `fraction` of the way along it (0 at the
/// top-left end of the side, 1 at the other end; clamped to 0..1, non-finite means the middle).
pub fn anchor_point(r: Rect, side: Side, fraction: f32) -> Point {
    let r = sane(r);
    let f = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.5 };
    match side {
        Side::Top => Point::new(r.x + f * r.w, r.y),
        Side::Right => Point::new(r.right(), r.y + f * r.h),
        Side::Bottom => Point::new(r.x + f * r.w, r.bottom()),
        Side::Left => Point::new(r.x, r.y + f * r.h),
    }
}

/// The elbow (orthogonal) route of a connector from an anchor on `from` to an anchor on `to`:
/// the polyline points to draw, starting at the `from` anchor and ending at the `to` anchor.
///
/// The line leaves each box straight out of its side for `stub` (a fraction of the slide;
/// non-finite means 0.02, negative means 0), then turns at right angles: a Z through the middle
/// when the sides face each other, a C around the stub ends when they are the same side, an L
/// when they are adjacent, and a detour around the nearer end of both boxes when the boxes
/// overlap the way the connector would have to double back (facing sides with the target behind
/// the source, or same-side anchors at the same height). Aligned anchors facing each other give
/// a straight line. Consecutive duplicate and collinear points are removed. The route is a
/// drawing aid, not obstacle avoidance: apart from the detour cases it may cross other objects.
pub fn connector_route(from: Rect, from_side: Side, from_fraction: f32, to: Rect, to_side: Side, to_fraction: f32, stub: f32) -> Vec<Point> {
    let (fr, tr) = (sane(from), sane(to));
    let stub = if stub.is_finite() { stub.clamp(0.0, 1e30) } else { 0.02 };
    // Detours keep at least this much clear of the boxes, even with no stub.
    let clear = stub.max(0.01);
    let a = anchor_point(fr, from_side, from_fraction);
    let b = anchor_point(tr, to_side, to_fraction);
    let da = from_side.normal(); // direction of travel leaving `from`
    let db = to_side.normal(); // out of `to`; travel into `to` is the opposite
    let a2 = Point::new(a.x + da.x * stub, a.y + da.y * stub);
    let b2 = Point::new(b.x + db.x * stub, b.y + db.y * stub);
    // A channel line beyond both boxes, on the nearer side, for detours.
    let detour_y = || {
        let (above, below) = (fr.y.min(tr.y) - clear, fr.bottom().max(tr.bottom()) + clear);
        let mid = (a.y + b.y) / 2.0;
        if (above - mid).abs() <= (below - mid).abs() { above } else { below }
    };
    let detour_x = || {
        let (left, right) = (fr.x.min(tr.x) - clear, fr.right().max(tr.right()) + clear);
        let mid = (a.x + b.x) / 2.0;
        if (left - mid).abs() <= (right - mid).abs() { left } else { right }
    };
    let eps = 1e-6;
    let pts: Vec<Point> = match (from_side.horizontal(), to_side.horizontal()) {
        (true, true) if da.x == db.x => {
            // Same side: a C whose upright is at the further stub end, unless the anchors are
            // level, when the C would collapse onto the stub line and the route loops around.
            if (a.y - b.y).abs() <= eps {
                let cy = detour_y();
                vec![a, a2, Point::new(a2.x, cy), Point::new(b2.x, cy), b2, b]
            } else {
                let cx = if da.x > 0.0 { a2.x.max(b2.x) } else { a2.x.min(b2.x) };
                vec![a, a2, Point::new(cx, a.y), Point::new(cx, b.y), b2, b]
            }
        }
        (true, true) => {
            // Facing sides: a Z through the middle, or a detour when the target is behind.
            if (b2.x - a2.x) * da.x >= 0.0 {
                let cx = (a2.x + b2.x) / 2.0;
                vec![a, a2, Point::new(cx, a.y), Point::new(cx, b.y), b2, b]
            } else {
                let cy = detour_y();
                vec![a, a2, Point::new(a2.x, cy), Point::new(b2.x, cy), b2, b]
            }
        }
        (false, false) if da.y == db.y => {
            // Same side (top/bottom), the C turned on its side.
            if (a.x - b.x).abs() <= eps {
                let cx = detour_x();
                vec![a, a2, Point::new(cx, a2.y), Point::new(cx, b2.y), b2, b]
            } else {
                let cy = if da.y > 0.0 { a2.y.max(b2.y) } else { a2.y.min(b2.y) };
                vec![a, a2, Point::new(a.x, cy), Point::new(b.x, cy), b2, b]
            }
        }
        (false, false) => {
            // Facing sides (top to bottom or the reverse).
            if (b2.y - a2.y) * da.y >= 0.0 {
                let cy = (a2.y + b2.y) / 2.0;
                vec![a, a2, Point::new(a.x, cy), Point::new(b.x, cy), b2, b]
            } else {
                let cx = detour_x();
                vec![a, a2, Point::new(cx, a2.y), Point::new(cx, b2.y), b2, b]
            }
        }
        (true, false) => {
            // Adjacent sides: an L through the corner level with `a` and under/over `b`, when
            // that corner is ahead of the stub and the last leg runs into `to`; else a Z that
            // goes past `b`, across behind it, and in.
            let corner = Point::new(b2.x, a.y);
            if (corner.x - a2.x) * da.x >= 0.0 && (b2.y - corner.y) * -db.y >= 0.0 {
                vec![a, a2, corner, b2, b]
            } else {
                let cx = if da.x > 0.0 { a2.x.max(b2.x) + clear } else { a2.x.min(b2.x) - clear };
                let cy = b2.y - -db.y * clear;
                vec![a, a2, Point::new(cx, a.y), Point::new(cx, cy), Point::new(b2.x, cy), b2, b]
            }
        }
        (false, true) => {
            let corner = Point::new(a.x, b2.y);
            if (corner.y - a2.y) * da.y >= 0.0 && (b2.x - corner.x) * -db.x >= 0.0 {
                vec![a, a2, corner, b2, b]
            } else {
                let cy = if da.y > 0.0 { a2.y.max(b2.y) + clear } else { a2.y.min(b2.y) - clear };
                let cx = b2.x - -db.x * clear;
                vec![a, a2, Point::new(a.x, cy), Point::new(cx, cy), Point::new(cx, b2.y), b2, b]
            }
        }
    };
    tidy(pts)
}

/// Drops consecutive duplicates and points that lie on the straight run between their neighbours.
fn tidy(pts: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(pts.len());
    for p in pts {
        if out.last() != Some(&p) { out.push(p) }
    }
    let mut i = 1;
    while i + 1 < out.len() {
        let (p, q, r) = (out[i - 1], out[i], out[i + 1]);
        let straight = (p.x == q.x && q.x == r.x && (q.y - p.y) * (r.y - q.y) >= 0.0)
            || (p.y == q.y && q.y == r.y && (q.x - p.x) * (r.x - q.x) >= 0.0);
        if straight { out.remove(i); } else { i += 1 }
    }
    out
}

/// The box of an object after a pull of one of its handles. All lengths are in units that are the same across and down
/// (points of the slide). `side` is where the handle is: -1 left or top, 0 in the middle, 1 right or bottom. `d` is how far
/// the pointer went. The object can be turned by `deg`: then the pull counts along its own sides, and the side across from
/// the handle stays in place. `keep`: the shape of the box stays. `centred`: the middle stays in place.
pub fn pull(r: Rect, deg: f32, side: (i32, i32), d: (f32, f32), keep: bool, centred: bool) -> Rect {
    let (s, c) = deg.to_radians().sin_cos();
    let (dx, dy) = (d.0 * c + d.1 * s, d.1 * c - d.0 * s);
    let twice = if centred { 2.0 } else { 1.0 };
    let least = 2.0f32;
    let mut w = (r.w + side.0 as f32 * dx * twice).max(least);
    let mut h = (r.h + side.1 as f32 * dy * twice).max(least);
    if keep && r.w > 0.0 && r.h > 0.0 {
        let k = match side {
            (0, _) => h / r.h,
            (_, 0) => w / r.w,
            _ => (w / r.w).max(h / r.h),
        };
        w = (r.w * k).max(least);
        h = (r.h * k).max(least);
    }
    let (mx, my) = if centred { (0.0, 0.0) } else { (side.0 as f32 * (w - r.w) / 2.0, side.1 as f32 * (h - r.h) / 2.0) };
    let (cx, cy) = (r.cx() + mx * c - my * s, r.cy() + mx * s + my * c);
    Rect::new(cx - w / 2.0, cy - h / 2.0, w, h)
}

/// The box and the flips (across, down) of a straight line from one point to another.
pub fn line_box(from: Point, to: Point) -> (Rect, bool, bool) {
    (Rect::new(from.x.min(to.x), from.y.min(to.y), (to.x - from.x).abs(), (to.y - from.y).abs()), to.x < from.x, to.y < from.y)
}

/// The two ends of a line with this box and these flips.
pub fn line_ends(r: Rect, flip_h: bool, flip_v: bool) -> (Point, Point) {
    let (x0, x1) = if flip_h { (r.right(), r.x) } else { (r.x, r.right()) };
    let (y0, y1) = if flip_v { (r.bottom(), r.y) } else { (r.y, r.bottom()) };
    (Point::new(x0, y0), Point::new(x1, y1))
}

/// The turn (0 to 360 degrees) of an object whose handle over its middle is pulled to a point, in square units.
/// `steps`: only turns of 15 degrees. Near a quarter turn it goes to exactly that.
pub fn turn_to(r: Rect, p: Point, steps: bool) -> f32 {
    let a = (p.x - r.cx()).atan2(r.cy() - p.y).to_degrees();
    let a = if steps { (a / 15.0).round() * 15.0 } else { a };
    let quarter = (a / 90.0).round() * 90.0;
    (if (a - quarter).abs() < 3.0 { quarter } else { a }).rem_euclid(360.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn near(a: f32, b: f32) -> bool { (a - b).abs() < 1e-5 }
    fn rs() -> Vec<Rect> { vec![Rect::new(0.1, 0.1, 0.2, 0.1), Rect::new(0.5, 0.3, 0.1, 0.2), Rect::new(0.3, 0.6, 0.3, 0.1)] }

    #[test]
    fn align_selection_and_slide() {
        let a = align(&rs(), Align::Left, false);
        assert!(a.iter().all(|r| near(r.x, 0.1)));
        let a = align(&rs(), Align::Right, false);
        assert!(a.iter().all(|r| near(r.right(), 0.6)));
        let a = align(&rs(), Align::Middle, true);
        assert!(a.iter().all(|r| near(r.cy(), 0.5)));
        let one = align(&[Rect::new(0.1, 0.1, 0.2, 0.2)], Align::Center, false);
        assert!(near(one[0].cx(), 0.5));
        let b = align(&rs(), Align::Bottom, false);
        assert!(b.iter().all(|r| near(r.bottom(), 0.7)));
    }

    #[test]
    fn distribute_equal_gaps() {
        let d = distribute(&rs(), true, false);
        let mut v = d.clone();
        v.sort_by(|a, b| a.x.total_cmp(&b.x));
        let g1 = v[1].x - v[0].right();
        let g2 = v[2].x - v[1].right();
        assert!(near(g1, g2));
        assert!(near(v[0].x, 0.1) && near(v[2].right(), 0.6));
        let s = distribute(&[Rect::new(0.0, 0.0, 0.2, 0.2)], true, true);
        assert!(near(s[0].x, 0.4));
        assert_eq!(distribute(&rs()[..2], true, false), rs()[..2].to_vec());
    }

    #[test]
    fn snap_to_centre_and_others() {
        let s = snap(Rect::new(0.395, 0.0, 0.2, 0.2), &[], None, 0.01);
        assert!(near(s.rect.cx(), 0.5));
        assert_eq!(s.guides.len(), 2); // x to centre, y to top edge
        let other = Rect::new(0.7, 0.4, 0.1, 0.1);
        let s = snap(Rect::new(0.2, 0.505, 0.1, 0.1), &[other], None, 0.01);
        assert!(near(s.rect.y, 0.5) || near(s.rect.y, 0.4));
        let s = snap(Rect::new(0.123, 0.234, 0.1, 0.1), &[], Some(0.05), 0.001);
        assert!(near(s.rect.x, 0.1) && near(s.rect.y, 0.25));
        assert!(s.guides.is_empty());
    }

    #[test]
    fn snap_resize_corner() {
        let s = snap_resize(Rect::new(0.1, 0.1, 0.395, 0.2), &[], None, 0.01, (true, true));
        assert!(near(s.rect.right(), 0.5) && near(s.rect.x, 0.1));
    }

    #[test]
    fn z_order() {
        let o = [1, 2, 3, 4];
        assert_eq!(reorder(&o, &[2], ZMove::ToFront), vec![1, 3, 4, 2]);
        assert_eq!(reorder(&o, &[3], ZMove::ToBack), vec![3, 1, 2, 4]);
        assert_eq!(reorder(&o, &[2], ZMove::Forward), vec![1, 3, 2, 4]);
        assert_eq!(reorder(&o, &[2], ZMove::Backward), vec![2, 1, 3, 4]);
        assert_eq!(reorder(&o, &[4], ZMove::Forward), vec![1, 2, 3, 4]);
        assert_eq!(reorder(&o, &[2, 3], ZMove::Forward), vec![1, 4, 2, 3]);
    }

    #[test]
    fn groups_and_flips() {
        let kids = rs();
        let f = group_frame(&kids);
        assert!(near(f.x, 0.1) && near(f.right(), 0.6) && near(f.bottom(), 0.7));
        let big = Rect::new(0.0, 0.0, f.w * 2.0, f.h * 2.0);
        let moved = resize_group(&kids, f, big);
        assert!(near(moved[0].x, 0.0) && near(moved[0].w, 0.4));
        assert_eq!(flip(30.0, false, false, true), (330.0, true, false));
        assert_eq!(flip(0.0, false, true, false), (0.0, false, false));
    }

    #[test]
    fn rotation_bounds_and_limits() {
        let b = rotated_bounds(Rect::new(0.4, 0.4, 0.2, 0.2), 90.0, 1.0);
        assert!(near(b.w, 0.2) && near(b.h, 0.2));
        let b = rotated_bounds(Rect::new(0.4, 0.4, 0.2, 0.1), 90.0, 1.0);
        assert!(near(b.w, 0.1) && near(b.h, 0.2));
        let k = keep_on_slide(Rect::new(0.9, -0.1, 0.2, 0.2));
        assert!(near(k.x, 0.8) && near(k.y, 0.0));
        let n = nudge(Rect::new(0.5, 0.5, 0.1, 0.1), 1, -1, 0.01, true);
        assert!(near(n.x, 0.6) && near(n.y, 0.4));
    }

    fn pt(p: Point, x: f32, y: f32) -> bool { near(p.x, x) && near(p.y, y) }
    fn orthogonal(pts: &[Point]) -> bool {
        pts.windows(2).all(|w| near(w[0].x, w[1].x) || near(w[0].y, w[1].y))
            && pts.iter().all(|p| p.x.is_finite() && p.y.is_finite())
    }

    #[test]
    fn anchor_points() {
        let r = Rect::new(0.1, 0.2, 0.4, 0.2);
        assert!(pt(anchor_point(r, Side::Top, 0.5), 0.3, 0.2));
        assert!(pt(anchor_point(r, Side::Right, 0.25), 0.5, 0.25));
        assert!(pt(anchor_point(r, Side::Bottom, 1.0), 0.5, 0.4));
        assert!(pt(anchor_point(r, Side::Left, 0.0), 0.1, 0.2));
        // Fractions clamp; non-finite means the middle of the side.
        assert!(pt(anchor_point(r, Side::Top, 7.0), 0.5, 0.2));
        assert!(pt(anchor_point(r, Side::Left, f32::NAN), 0.1, 0.3));
        assert_eq!(Side::from_id(3), Side::Left);
        assert_eq!(Side::from_id(99), Side::Top);
    }

    #[test]
    fn connector_opposite_sides() {
        let a = Rect::new(0.1, 0.1, 0.2, 0.2);
        let b = Rect::new(0.7, 0.6, 0.2, 0.2);
        let r = connector_route(a, Side::Right, 0.5, b, Side::Left, 0.5, 0.05);
        // Out of a's right side, a Z through the middle of the stubs, into b's left side
        // (the collinear stub ends are tidied away; the turns are past them).
        assert_eq!(r.len(), 4);
        assert!(pt(r[0], 0.3, 0.2) && pt(r[1], 0.5, 0.2));
        assert!(pt(r[2], 0.5, 0.7) && pt(r[3], 0.7, 0.7));
        assert!(orthogonal(&r));

        // Top to bottom is the same shape turned.
        let r = connector_route(a, Side::Bottom, 0.5, b, Side::Top, 0.5, 0.05);
        assert!(pt(r[0], 0.2, 0.3) && pt(r[r.len() - 1], 0.8, 0.6) && orthogonal(&r));
    }

    #[test]
    fn connector_aligned_is_straight() {
        let a = Rect::new(0.1, 0.4, 0.2, 0.2);
        let b = Rect::new(0.7, 0.4, 0.2, 0.2);
        let r = connector_route(a, Side::Right, 0.5, b, Side::Left, 0.5, 0.05);
        assert_eq!(r.len(), 2);
        assert!(pt(r[0], 0.3, 0.5) && pt(r[1], 0.7, 0.5));
    }

    #[test]
    fn connector_same_side() {
        let a = Rect::new(0.1, 0.1, 0.2, 0.2);
        let b = Rect::new(0.1, 0.6, 0.2, 0.2);
        let r = connector_route(a, Side::Right, 0.5, b, Side::Right, 0.5, 0.05);
        // A C: out of both right sides, joined at the stub ends.
        assert_eq!(r.len(), 4);
        assert!(pt(r[0], 0.3, 0.2) && pt(r[1], 0.35, 0.2) && pt(r[2], 0.35, 0.7) && pt(r[3], 0.3, 0.7));
        assert!(orthogonal(&r));

        // Same side and level: the route loops around the nearer end instead of doubling back.
        let b = Rect::new(0.7, 0.1, 0.2, 0.2);
        let r = connector_route(a, Side::Right, 0.5, b, Side::Right, 0.5, 0.05);
        assert!(orthogonal(&r) && r.len() >= 5);
        assert!(r.iter().any(|p| p.y < 0.1 || p.y > 0.3), "detours clear of the boxes: {r:?}");
        assert!(pt(r[0], 0.3, 0.2) && pt(r[r.len() - 1], 0.9, 0.2));
    }

    #[test]
    fn connector_adjacent_and_backwards() {
        let a = Rect::new(0.1, 0.1, 0.2, 0.2);
        let b = Rect::new(0.6, 0.6, 0.2, 0.2);
        // Right side into the top: a single L corner.
        let r = connector_route(a, Side::Right, 0.5, b, Side::Top, 0.5, 0.05);
        assert_eq!(r.len(), 3);
        assert!(pt(r[1], 0.7, 0.2) && pt(r[2], 0.7, 0.6) && orthogonal(&r));

        // Facing sides but the target is behind the source: detour around both boxes.
        let r = connector_route(b, Side::Right, 0.5, a, Side::Left, 0.5, 0.05);
        assert!(orthogonal(&r));
        assert!(pt(r[0], 0.8, 0.7) && pt(r[r.len() - 1], 0.1, 0.2));
        assert!(r.iter().any(|p| p.y < 0.1 || p.y > 0.8), "detours clear of the boxes: {r:?}");

        // Adjacent sides where an L would double back into the target.
        let r = connector_route(b, Side::Right, 0.5, a, Side::Top, 0.5, 0.05);
        assert!(orthogonal(&r) && pt(r[r.len() - 1], 0.2, 0.1));
    }

    #[test]
    fn connector_never_nan() {
        let bad = Rect::new(f32::NAN, f32::INFINITY, -1.0, f32::NAN);
        for from in 0..4 {
            for to in 0..4 {
                let r = connector_route(bad, Side::from_id(from), f32::NAN, bad, Side::from_id(to), 2.0, f32::NAN);
                assert!(r.len() >= 2 && orthogonal(&r), "sides {from} {to}: {r:?}");
            }
        }
        // Zero stub and identical anchors still give a route.
        let a = Rect::new(0.4, 0.4, 0.2, 0.2);
        let r = connector_route(a, Side::Right, 0.5, a, Side::Right, 0.5, 0.0);
        assert!(orthogonal(&r) && pt(r[0], 0.6, 0.5) && pt(r[r.len() - 1], 0.6, 0.5));
    }

    #[test]
    fn a_pull_keeps_the_other_side_in_place() {
        let r = Rect::new(100.0, 100.0, 50.0, 40.0);
        assert_eq!(pull(r, 0.0, (1, 1), (10.0, 20.0), false, false), Rect::new(100.0, 100.0, 60.0, 60.0));
        assert_eq!(pull(r, 0.0, (-1, 0), (10.0, 20.0), false, false), Rect::new(110.0, 100.0, 40.0, 40.0));
        assert_eq!(pull(r, 0.0, (1, 0), (10.0, 0.0), false, true), Rect::new(90.0, 100.0, 70.0, 40.0));
        let k = pull(r, 0.0, (1, 1), (50.0, 0.0), true, false);
        assert!((k.w - 100.0).abs() < 0.01 && (k.h - 80.0).abs() < 0.01);
        // A quarter turn: its right side points down.
        let t = pull(r, 90.0, (1, 0), (0.0, 10.0), false, false);
        assert!((t.w - 60.0).abs() < 0.01 && (t.h - 40.0).abs() < 0.01);
        assert!((t.cx() - r.cx()).abs() < 0.01 && (t.cy() - r.cy() - 5.0).abs() < 0.01);
    }

    #[test]
    fn lines_go_from_end_to_end_and_turns_stop_at_quarters() {
        let (a, b) = (Point::new(0.8, 0.1), Point::new(0.2, 0.5));
        let (r, h, v) = line_box(a, b);
        assert!(h && !v);
        let (x, y) = line_ends(r, h, v);
        assert!((x.x - a.x).abs() < 1e-6 && (x.y - a.y).abs() < 1e-6 && (y.x - b.x).abs() < 1e-6 && (y.y - b.y).abs() < 1e-6);
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert_eq!(turn_to(r, Point::new(5.0, -20.0), false), 0.0);
        assert_eq!(turn_to(r, Point::new(40.0, 5.5), false), 90.0);
        assert_eq!(turn_to(r, Point::new(20.0, -9.0), true), 45.0);
    }
}
