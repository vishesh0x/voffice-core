//! StarView metafiles: the pictures that OpenOffice and LibreOffice keep for formulas, charts and embedded files.

use super::*;

/// Reads the numbers of the file, one after another.
struct Bytes<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let out = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(out)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Option<f32> {
        self.u32().map(|v| v as i32 as f32)
    }
    fn point(&mut self) -> Option<(f32, f32)> {
        Some((self.i32()?, self.i32()?))
    }
    /// A part with its version and its length. The reader goes on after it.
    fn part(&mut self) -> Option<(u16, Bytes<'a>)> {
        let v = self.u16()?;
        let n = self.u32()? as usize;
        let n = n.min(self.b.len().saturating_sub(self.at));
        Some((v, Bytes { b: self.take(n)?, at: 0 }))
    }
    /// left, top, right, bottom. A rectangle with nothing in it says -32767.
    fn rect(&mut self) -> Option<[f32; 4]> {
        let r = [self.i32()?, self.i32()?, self.i32()?, self.i32()?];
        Some(if r[2] == -32767.0 || r[3] == -32767.0 { [r[0], r[1], r[0], r[1]] } else { r })
    }
    fn poly(&mut self) -> Option<Vec<(f32, f32)>> {
        let n = usize::from(self.u16()?);
        (0..n).map(|_| self.point()).collect()
    }
    /// A polygon that can have curves.
    fn curved(&mut self) -> Option<Vec<PathCmd>> {
        let (_, mut b) = self.part()?;
        let p = b.poly()?;
        let flags = if b.u8()? != 0 { b.take(p.len())? } else { &[] };
        Some(path_of(&p, flags))
    }
    fn polys(&mut self) -> Option<Vec<PathCmd>> {
        let n = self.u16()?;
        let mut out = Vec::new();
        for _ in 0..n {
            out.extend(path_of(&self.poly()?, &[]));
            out.push(PathCmd::Close);
        }
        Some(out)
    }
    /// The polygons of an action of version 2: those with curves come once more after the plain ones.
    fn polys2(&mut self, version: u16) -> Option<Vec<PathCmd>> {
        let n = usize::from(self.u16()?);
        let mut all = Vec::with_capacity(n);
        for _ in 0..n {
            all.push(path_of(&self.poly()?, &[]));
        }
        if version >= 2 {
            for _ in 0..self.u16().unwrap_or(0) {
                let (Some(i), Some(p)) = (self.u16(), self.curved()) else { break };
                if let Some(a) = all.get_mut(usize::from(i)) {
                    *a = p;
                }
            }
        }
        Some(all.into_iter().flat_map(|mut p| {
            p.push(PathCmd::Close);
            p
        }).collect())
    }
    fn old_text(&mut self) -> Option<&'a [u8]> {
        let n = usize::from(self.u16()?);
        self.take(n)
    }
    fn new_text(&mut self) -> Option<Vec<u16>> {
        let n = usize::from(self.u16()?);
        (0..n).map(|_| self.u16()).collect()
    }
    /// The colour of a gradient: three numbers of 16 bits.
    fn wide_color(&mut self) -> Option<u32> {
        let name = self.u16()?;
        if name & 0x8000 == 0 {
            // One of the old named colours.
            const NAMED: [u32; 16] = [0, 0x80, 0x8000, 0x8080, 0x80_0000, 0x80_0080, 0x80_8000, 0x80_8080, 0xC0_C0C0, 0xFF, 0xFF00, 0xFFFF, 0xFF_0000, 0xFF_00FF, 0xFF_FF00, 0xFF_FFFF];
            return Some(0xFF00_0000 | NAMED.get(usize::from(name)).copied().unwrap_or(0));
        }
        let c = [self.u16()?, self.u16()?, self.u16()?];
        Some(0xFF00_0000 | c.iter().fold(0, |a, v| a << 8 | u32::from(v >> 8)))
    }
}

fn path_of(p: &[(f32, f32)], flags: &[u8]) -> Vec<PathCmd> {
    let mut out = Vec::with_capacity(p.len());
    let mut i = 0;
    while i < p.len() {
        let control = |k: usize| flags.get(k) == Some(&2);
        if i > 0 && control(i) && i + 2 < p.len() + usize::from(control(i + 1)) && control(i + 1) {
            // The curve of a closed figure can end at its first point.
            let e = p.get(i + 2).copied().unwrap_or(p[0]);
            out.push(PathCmd::Cubic(p[i].0, p[i].1, p[i + 1].0, p[i + 1].1, e.0, e.1));
            i += 3;
            continue;
        }
        out.push(if i == 0 { PathCmd::Move(p[0].0, p[0].1) } else { PathCmd::Line(p[i].0, p[i].1) });
        i += 1;
    }
    out
}

#[derive(Clone)]
struct Face {
    size: (f32, f32),
    name: String,
    charset: i32,
    turn: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

#[derive(Clone)]
struct Now {
    /// Points of a unit across and down, and where 0 is.
    scale: (f32, f32),
    zero: (f32, f32),
    line: Option<u32>,
    fill: Option<u32>,
    ink: u32,
    align: u16,
    face: Face,
    /// How many clip areas there are.
    clips: Vec<Vec<PathCmd>>,
}

struct Play {
    now: Now,
    kept: Vec<(u16, Now)>,
    ops: Vec<Op>,
    steps: usize,
}

pub(super) fn is_svm(b: &[u8]) -> bool {
    b.starts_with(b"VCLMTF")
}

/// Points of one unit of a map mode.
fn unit(u: u16) -> f32 {
    match u {
        0 => 72.0 / 2540.0,
        1 => 72.0 / 254.0,
        2 => 72.0 / 25.4,
        3 => 72.0 / 2.54,
        4 => 0.072,
        5 => 0.72,
        6 => 7.2,
        7 => 72.0,
        8 => 1.0,
        9 => 0.05,
        _ => 0.75,
    }
}

/// The unit, the origin and the scale of a map mode.
fn map_mode(b: &mut Bytes) -> Option<(u16, (f32, f32), (f32, f32))> {
    let (_, mut p) = b.part()?;
    let u = p.u16()?;
    let zero = p.point()?;
    let mut share = || -> Option<f32> {
        let (a, b) = (p.i32()?, p.i32()?);
        Some(if a != 0.0 && b != 0.0 { a / b } else { 1.0 })
    };
    Some((u, zero, (share()?, share()?)))
}

/// The start of the file: its size in points, the first map mode and the count of the actions.
fn head<'a>(b: &'a [u8]) -> Option<((f32, f32), Now, u32, Bytes<'a>)> {
    let mut r = Bytes { b, at: 6 };
    let (version, mut p) = r.part()?;
    p.u32()?;
    let (u, zero, k) = map_mode(&mut p)?;
    let (w, h) = p.point()?;
    let count = p.u32()?;
    let _ = version;
    let scale = (unit(u) * k.0, unit(u) * k.1);
    let face = Face { size: (0.0, 12.0 / scale.1.max(1e-6)), name: String::new(), charset: 0, turn: 0.0, bold: false, italic: false, underline: false, strike: false };
    let now = Now { scale, zero, line: Some(0xFF00_0000), fill: Some(0xFFFF_FFFF), ink: 0xFF00_0000, align: 0, face, clips: Vec::new() };
    Some(((w * scale.0, h * scale.1), now, count, r))
}

pub(super) fn size(b: &[u8]) -> Option<(f32, f32)> {
    let (s, ..) = head(b)?;
    Some((s.0.abs(), s.1.abs()))
}

pub(super) fn play(b: &[u8]) -> Option<Played> {
    let ((w, h), now, count, r) = head(b)?;
    if !(w > 0.0 && h > 0.0 && w < 100_000.0 && h < 100_000.0) {
        return None;
    }
    let mut me = Play { now, kept: Vec::new(), ops: Vec::new(), steps: 0 };
    me.run(r, count, 0);
    Some(Played { w, h, ops: me.ops })
}

impl Play {
    fn on(&self, p: (f32, f32)) -> (f32, f32) {
        ((p.0 + self.now.zero.0) * self.now.scale.0, (p.1 + self.now.zero.1) * self.now.scale.1)
    }

    fn path(&self, p: &[PathCmd]) -> Vec<PathCmd> {
        p.iter()
            .map(|c| match *c {
                PathCmd::Move(x, y) => {
                    let p = self.on((x, y));
                    PathCmd::Move(p.0, p.1)
                }
                PathCmd::Line(x, y) => {
                    let p = self.on((x, y));
                    PathCmd::Line(p.0, p.1)
                }
                PathCmd::Cubic(a, b, c, d, x, y) => {
                    let (p, q, r) = (self.on((a, b)), self.on((c, d)), self.on((x, y)));
                    PathCmd::Cubic(p.0, p.1, q.0, q.1, r.0, r.1)
                }
                PathCmd::Quad(a, b, x, y) => {
                    let (p, r) = (self.on((a, b)), self.on((x, y)));
                    PathCmd::Quad(p.0, p.1, r.0, r.1)
                }
                PathCmd::Close => PathCmd::Close,
            })
            .collect()
    }

    fn pen(&self, width: f32, dash: Vec<f32>) -> Option<Line> {
        let k = self.now.scale.0.abs();
        Some(Line { color: self.now.line?, width: (width * k).max(0.25), dash: dash.iter().map(|d| d * k).collect(), round: false })
    }

    fn shape(&mut self, path: &[PathCmd], fill: Option<Fill>, line: Option<Line>) {
        if path.len() > 1 && (fill.is_some() || line.is_some()) {
            let path = self.path(path);
            self.ops.push(Op::Shape { path, even_odd: true, fill, line });
        }
    }

    fn area(&mut self, path: &[PathCmd]) {
        let (fill, line) = (self.now.fill.map(Fill::Solid), self.pen(0.0, Vec::new()));
        self.shape(path, fill, line);
    }

    fn clip(&mut self) {
        self.ops.push(Op::Unclip);
        for path in self.now.clips.clone() {
            self.ops.push(Op::Clip { path, even_odd: true });
        }
    }

    /// A line with the width and the dashes that follow it in the file.
    fn line_info(b: &mut Bytes) -> Option<(u16, f32, Vec<f32>)> {
        let (v, mut p) = b.part()?;
        let (style, width) = (p.u16()?, p.i32()?);
        let mut dash = Vec::new();
        if v >= 2 && style == 2 {
            let (n1, l1, n2, l2, gap) = (p.u16()?, p.i32()?, p.u16()?, p.i32()?, p.i32()?);
            for (n, l) in [(n1, l1), (n2, l2)] {
                for _ in 0..n.min(10) {
                    dash.extend([l.max(1.0), gap.max(1.0)]);
                }
            }
        }
        Some((style, width, dash))
    }

    fn run(&mut self, mut r: Bytes, count: u32, depth: usize) {
        // The steps of a gradient stand between two notes; the gradient itself is among them.
        let mut skip = false;
        for _ in 0..count.min(MAX_RECORDS as u32) {
            self.steps += 1;
            if self.steps > MAX_RECORDS || self.ops.len() > MAX_OPS {
                return;
            }
            let Some(kind) = r.u16() else { return };
            let Some((v, mut p)) = r.part() else { return };
            if kind == 512 {
                match p.old_text() {
                    Some(b"XGRAD_SEQ_BEGIN") => skip = true,
                    Some(b"XGRAD_SEQ_END") => skip = false,
                    _ => {}
                }
                continue;
            }
            if skip && !matches!(kind, 128..=135 | 137..=141 | 148) {
                continue;
            }
            let _ = self.action(kind, v, &mut p, depth);
        }
    }

    fn action(&mut self, kind: u16, v: u16, p: &mut Bytes, depth: usize) -> Option<()> {
        let boxed = |r: [f32; 4]| vec![PathCmd::Move(r[0], r[1]), PathCmd::Line(r[2], r[1]), PathCmd::Line(r[2], r[3]), PathCmd::Line(r[0], r[3]), PathCmd::Close];
        match kind {
            102 => {
                let (a, b) = (p.point()?, p.point()?);
                let (style, width, dash) = if v >= 2 { Self::line_info(p)? } else { (1, 0.0, Vec::new()) };
                let pen = if style == 0 { None } else { self.pen(width, dash) };
                self.shape(&[PathCmd::Move(a.0, a.1), PathCmd::Line(b.0, b.1)], None, pen);
            }
            103 => {
                let r = p.rect()?;
                self.area(&boxed(r));
            }
            104 => {
                let r = p.rect()?;
                let (rx, ry) = (p.i32()?.min((r[2] - r[0]).abs() / 2.0), p.i32()?.min((r[3] - r[1]).abs() / 2.0));
                const K: f32 = 0.447_715_2;
                let c = [
                    PathCmd::Move(r[0] + rx, r[1]),
                    PathCmd::Line(r[2] - rx, r[1]),
                    PathCmd::Cubic(r[2] - rx * K, r[1], r[2], r[1] + ry * K, r[2], r[1] + ry),
                    PathCmd::Line(r[2], r[3] - ry),
                    PathCmd::Cubic(r[2], r[3] - ry * K, r[2] - rx * K, r[3], r[2] - rx, r[3]),
                    PathCmd::Line(r[0] + rx, r[3]),
                    PathCmd::Cubic(r[0] + rx * K, r[3], r[0], r[3] - ry * K, r[0], r[3] - ry),
                    PathCmd::Line(r[0], r[1] + ry),
                    PathCmd::Cubic(r[0], r[1] + ry * K, r[0] + rx * K, r[1], r[0] + rx, r[1]),
                    PathCmd::Close,
                ];
                self.area(&c);
            }
            105..=108 => {
                let r = p.rect()?;
                let (mid, half) = (((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0), ((r[2] - r[0]).abs() / 2.0, (r[3] - r[1]).abs() / 2.0));
                let angle = |q: (f32, f32)| ((q.1 - mid.1) * half.0).atan2((q.0 - mid.0) * half.1);
                let whole = 2.0 * std::f32::consts::PI;
                let (t, sweep) = if kind == 105 {
                    (0.0, whole)
                } else {
                    let (a, b) = (angle(p.point()?), angle(p.point()?));
                    // Against the clock.
                    let s = (a - b).rem_euclid(whole);
                    (a, -if s == 0.0 { whole } else { s })
                };
                let start = (mid.0 + half.0 * t.cos(), mid.1 + half.1 * t.sin());
                let mut c = vec![PathCmd::Move(start.0, start.1)];
                crate::odf_geom::ellipse(mid, half, t, sweep, &mut c);
                if kind == 107 {
                    c.push(PathCmd::Line(mid.0, mid.1));
                }
                if kind == 106 {
                    let pen = self.pen(0.0, Vec::new());
                    self.shape(&c, None, pen);
                } else {
                    c.push(PathCmd::Close);
                    self.area(&c);
                }
            }
            109 => {
                let mut c = path_of(&p.poly()?, &[]);
                let (style, width, dash) = if v >= 2 { Self::line_info(p)? } else { (1, 0.0, Vec::new()) };
                if v >= 3 && p.u8()? != 0 {
                    c = p.curved()?;
                }
                let pen = if style == 0 { None } else { self.pen(width, dash) };
                self.shape(&c, None, pen);
            }
            110 => {
                let mut c = path_of(&p.poly()?, &[]);
                if v >= 2 && p.u8()? != 0 {
                    c = p.curved()?;
                }
                c.push(PathCmd::Close);
                self.area(&c);
            }
            111 => {
                let c = p.polys2(v)?;
                self.area(&c);
            }
            112..=115 => {
                let at = if kind == 115 { let r = p.rect()?; (r[0], r[1]) } else { p.point()? };
                let old = p.old_text()?;
                let width = if kind == 114 { p.u32()? as f32 } else { 0.0 };
                let (from, len) = if kind == 115 { p.u16()?; (0, usize::MAX) } else { (usize::from(p.u16()?), usize::from(p.u16()?)) };
                let mut places = Vec::new();
                if kind == 113 {
                    let n = p.u32()? as usize;
                    places = (0..n.min(65_536)).map(|_| p.i32()).collect::<Option<Vec<f32>>>()?;
                }
                let text: Vec<u16> = match (v >= 2).then(|| p.new_text()).flatten() {
                    Some(t) => t,
                    None => words_of(old, self.now.face.charset).encode_utf16().collect(),
                };
                let part = text.get(from.min(text.len())..from.saturating_add(len).min(text.len()))?;
                let text = String::from_utf16_lossy(part);
                let _ = width;
                // The places count from the start of the text; one letter can take two of them.
                let k = self.now.scale.0;
                let mut steps = Vec::new();
                if places.len() >= part.len() && !part.is_empty() {
                    let (mut i, mut before) = (0, 0.0);
                    for c in text.chars() {
                        i += c.len_utf16();
                        let e = places[i - 1] * k;
                        steps.push(e - before);
                        before = e;
                    }
                }
                if text.trim().is_empty() {
                    return None;
                }
                let (x, y) = self.on(at);
                let f = &self.now.face;
                self.ops.push(Op::Text(Words {
                    text,
                    x,
                    y,
                    align: 0,
                    hold: match self.now.align {
                        0 => 1,
                        2 => 2,
                        _ => 0,
                    },
                    size: (f.size.1 * self.now.scale.1).abs(),
                    stretch: 1.0,
                    turn: -f.turn / 10.0,
                    font: f.name.clone(),
                    bold: f.bold,
                    italic: f.italic,
                    underline: f.underline,
                    strike: f.strike,
                    color: self.now.ink,
                    steps,
                }));
            }
            116..=121 => self.bitmap(kind, p)?,
            125 => {
                let r = p.rect()?;
                let f = self.gradient(p, &boxed(r))?;
                self.shape(&boxed(r), Some(f), None);
            }
            148 => {
                let c = p.polys()?;
                let f = self.gradient(p, &c)?;
                self.shape(&c, Some(f), None);
            }
            126 => {
                let c = p.polys()?;
                let (_, mut h) = p.part()?;
                let (style, color, _distance, angle) = (h.u16()?, h.wide_color()?, h.i32()?, h.u16()?);
                let slope = match (angle / 450) % 4 {
                    0 => 0,
                    2 => 1,
                    1 => 3,
                    _ => 2,
                };
                let kind = if style == 0 { slope } else if slope < 2 { 4 } else { 5 };
                self.shape(&c, Some(Fill::Hatch { kind, color, under: None }), None);
            }
            128 | 130 => {
                let area = Self::region(p);
                let on = kind == 130 || p.u8().unwrap_or(1) != 0;
                if kind == 128 {
                    self.now.clips.clear();
                }
                if let Some(a) = area.flatten().filter(|_| on) {
                    let a = self.path(&a);
                    self.now.clips.push(a);
                }
                self.clip();
            }
            129 => {
                let r = p.rect()?;
                let a = self.path(&boxed(r));
                self.now.clips.push(a);
                self.clip();
            }
            131 => {}
            132 | 133 | 135 => {
                let c = 0xFF00_0000 | (p.u32()? & 0xFF_FFFF);
                let on = p.u8()? != 0;
                match kind {
                    132 => self.now.line = on.then_some(c),
                    133 => self.now.fill = on.then_some(c),
                    _ => {}
                }
            }
            134 => self.now.ink = 0xFF00_0000 | (p.u32()? & 0xFF_FFFF),
            136 => self.now.align = p.u16()?,
            137 => {
                let (u, zero, k) = map_mode(p)?;
                if u == 13 {
                    // This one counts on the mode before it.
                    self.now.zero = ((self.now.zero.0 / k.0) + zero.0, (self.now.zero.1 / k.1) + zero.1);
                    self.now.scale = (self.now.scale.0 * k.0, self.now.scale.1 * k.1);
                } else {
                    self.now.zero = zero;
                    self.now.scale = (unit(u) * k.0, unit(u) * k.1);
                }
            }
            138 => {
                let (_, mut f) = p.part()?;
                let name = words_of(f.old_text()?, 0);
                f.old_text()?;
                let size = f.point()?;
                let charset = f.u16()?;
                let (_family, _pitch, weight, underline, strike, italic) = (f.u16()?, f.u16()?, f.u16()?, f.u16()?, f.u16()?, f.u16()?);
                let (_language, _width) = (f.u16()?, f.u16()?);
                let turn = f32::from(f.u16()? as i16);
                self.now.face = Face {
                    size,
                    name: name.split(';').next().unwrap_or("").trim().to_string(),
                    charset: i32::from(charset == 10) * 2,
                    turn,
                    bold: weight >= 7,
                    italic: matches!(italic, 1 | 2),
                    underline: (1..=18).contains(&underline),
                    strike: (1..=6).contains(&strike),
                };
            }
            139 => {
                let flags = p.u16()?;
                if self.kept.len() < 1000 {
                    self.kept.push((flags, self.now.clone()));
                }
            }
            140 => {
                let (flags, was) = self.kept.pop()?;
                let on = |bit: u16| flags & bit != 0;
                let clipped = on(0x10) && was.clips.len() != self.now.clips.len();
                let now = &mut self.now;
                if on(1) {
                    now.line = was.line;
                }
                if on(2) {
                    now.fill = was.fill;
                }
                if on(4) {
                    now.face = was.face;
                }
                if on(8) {
                    now.ink = was.ink;
                }
                if on(0x10) {
                    now.clips = was.clips;
                }
                if on(0x20) {
                    (now.scale, now.zero) = (was.scale, was.zero);
                }
                if on(0x100) {
                    now.align = was.align;
                }
                if clipped {
                    self.clip();
                }
            }
            142 => {
                let c = p.polys()?;
                let a = 255 - u32::from(p.u16()?.min(100)) * 255 / 100;
                let faded = |c: u32| (c & 0xFF_FFFF) | a << 24;
                let (fill, mut line) = (self.now.fill.map(|c| Fill::Solid(faded(c))), self.pen(0.0, Vec::new()));
                if let Some(l) = &mut line {
                    l.color = faded(l.color);
                }
                self.shape(&c, fill, line);
            }
            146 => {
                let at = p.point()?;
                let width = p.i32()?;
                let (strike, under) = (p.u32()?, p.u32()?);
                let size = self.now.face.size.1;
                let color = self.now.ink;
                for (on, up) in [(strike != 0, 0.3), (under != 0, -0.1)] {
                    if on {
                        let y = at.1 - size * up;
                        let pen = Line { color, width: (size * 0.05 * self.now.scale.1).abs().max(0.25), dash: Vec::new(), round: false };
                        self.shape(&[PathCmd::Move(at.0, y), PathCmd::Line(at.0 + width, y)], None, Some(pen));
                    }
                }
            }
            143 | 147 => {
                // A picture in the picture. The one of a PostScript file comes after the file.
                if depth > 6 {
                    return None;
                }
                let inner = if kind == 147 { p.at } else { p.b.windows(6).position(|w| w == b"VCLMTF")? };
                let b = p.b.get(inner..)?;
                let (size, now, count, r) = head(b)?;
                let end = {
                    let mut q = Bytes { b, at: r.at };
                    for _ in 0..count {
                        q.u16()?;
                        q.part()?;
                    }
                    q.at
                };
                let (at, side) = if kind == 147 {
                    let mut q = Bytes { b, at: end };
                    (q.point()?, q.point()?)
                } else {
                    let mut q = Bytes { b: p.b, at: inner.checked_sub(16)? };
                    (q.point()?, q.point()?)
                };
                let corner = self.on(at);
                let k = (side.0 * self.now.scale.0 / size.0, side.1 * self.now.scale.1 / size.1);
                if !(k.0.is_finite() && k.1.is_finite()) {
                    return None;
                }
                let mut inside = Play { now, kept: Vec::new(), ops: Vec::new(), steps: self.steps };
                // The picture stands with its corner at the given place.
                inside.now.scale = (inside.now.scale.0 * k.0, inside.now.scale.1 * k.1);
                let s = inside.now.scale;
                inside.now.zero = (inside.now.zero.0 + corner.0 / s.0, inside.now.zero.1 + corner.1 / s.1);
                inside.run(r, count, depth + 1);
                self.steps = inside.steps;
                self.ops.extend(inside.ops);
                self.clip();
            }
            _ => {}
        }
        Some(())
    }

    fn gradient(&self, p: &mut Bytes, area: &[PathCmd]) -> Option<Fill> {
        let (_, mut g) = p.part()?;
        let style = g.u16()?;
        let (a, b) = (g.wide_color()?, g.wide_color()?);
        let angle = f32::from(g.u16()?) / 10.0;
        let border = f32::from(g.u16()?.min(100)) / 100.0;
        let (_, _, ia, ib) = (g.u16()?, g.u16()?, g.u16().unwrap_or(100), g.u16().unwrap_or(100));
        let dim = |c: u32, k: u16| [16, 8, 0].iter().fold(0xFF, |o, s| o << 8 | ((c >> s) & 255) * u32::from(k.min(100)) / 100);
        let (a, b) = (dim(a, ia), dim(b, ib));
        if style > 1 {
            // A round one has the mean colour, as nearly all of it is far from the middle.
            return Some(Fill::Solid([24, 16, 8, 0].iter().fold(0, |o, s| o << 8 | (((a >> s) & 255) + ((b >> s) & 255)) / 2)));
        }
        let all = self.path(area);
        let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for c in &all {
            if let PathCmd::Move(x, y) | PathCmd::Line(x, y) | PathCmd::Cubic(.., x, y) | PathCmd::Quad(.., x, y) = *c {
                r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
            }
        }
        let (mid, half) = (((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0), ((r[2] - r[0]) / 2.0, (r[3] - r[1]) / 2.0));
        let (s, c) = (-angle).to_radians().sin_cos();
        // Down at the angle 0.
        let far = (half.0 * s).abs() + (half.1 * c).abs();
        let way = (-s * far, c * far);
        let from = (mid.0 - way.0 * (1.0 - 2.0 * border), mid.1 - way.1 * (1.0 - 2.0 * border));
        Some(Fill::Linear { from, to: (mid.0 + way.0, mid.1 + way.1), a, b })
    }

    /// The outline of a region. The outer None: it cannot be read; the inner one: there is no limit.
    fn region(p: &mut Bytes) -> Option<Option<Vec<PathCmd>>> {
        let (v, mut p) = p.part()?;
        p.u16()?;
        let kind = p.u16()?;
        if kind == 0 {
            return Some(None);
        }
        let mut out = Vec::new();
        // 1: nothing shows. 2 and 3: one rectangle or more, in bands.
        if kind >= 2 {
            let mut band = (0.0, 0.0);
            loop {
                match p.u16()? {
                    0 => band = p.point()?,
                    1 => {
                        let (l, r) = p.point()?;
                        // The last line and column belong to the region.
                        let (r, b) = (r + 1.0, band.1 + 1.0);
                        out.extend([PathCmd::Move(l, band.0), PathCmd::Line(r, band.0), PathCmd::Line(r, b), PathCmd::Line(l, b), PathCmd::Close]);
                    }
                    _ => break,
                }
                if out.len() > MAX_OPS {
                    break;
                }
            }
        }
        if v >= 2 && p.u8().unwrap_or(0) != 0 {
            if let Some(c) = p.polys() {
                out = c;
            }
        }
        if out.is_empty() {
            // Nothing shows.
            out.push(PathCmd::Move(0.0, 0.0));
        }
        Some(Some(out))
    }

    fn bitmap(&mut self, kind: u16, p: &mut Bytes) -> Option<()> {
        let (w, h, mut px) = dib(p)?;
        if kind >= 119 {
            // The picture has a mask, or one colour of it is clear.
            if p.u32()? == 0x2509_1962 && p.u32()? == 0xACB2_0201 {
                match p.u8()? {
                    2 => {
                        let (mw, mh, mask) = dib(p)?;
                        if (mw, mh) == (w, h) {
                            for (c, m) in px.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                                c[3] = 255 - m[0];
                            }
                        }
                    }
                    1 => {
                        let c = p.u32()?;
                        let rgb = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
                        px.chunks_exact_mut(4).filter(|x| x[..3] == rgb).for_each(|x| x[3] = 0);
                    }
                    _ => {}
                }
            }
        }
        let at = p.point()?;
        let mut size = (w as f32 * 0.75 / self.now.scale.0, h as f32 * 0.75 / self.now.scale.1);
        if !matches!(kind, 116 | 119) {
            size = p.point()?;
        }
        let (mut w, mut h) = (w, h);
        if matches!(kind, 118 | 121) {
            let (from, part) = (p.point()?, p.point()?);
            let (x0, y0) = ((from.0.max(0.0) as u32).min(w), (from.1.max(0.0) as u32).min(h));
            let (x1, y1) = ((x0 + part.0.max(0.0) as u32).min(w), (y0 + part.1.max(0.0) as u32).min(h));
            if x1 > x0 && y1 > y0 {
                px = (y0..y1).flat_map(|y| px[((y * w + x0) * 4) as usize..((y * w + x1) * 4) as usize].iter().copied()).collect();
                (w, h) = (x1 - x0, y1 - y0);
            }
        }
        let c = self.on(at);
        self.ops.push(Op::Bitmap { w, h, rgba: px, at: [c.0, c.1, size.0 * self.now.scale.0, 0.0, 0.0, size.1 * self.now.scale.1] });
        Some(())
    }
}

/// A bitmap with the header of a BMP file. Its pixels can be packed.
fn dib(p: &mut Bytes) -> Option<(u32, u32, Vec<u8>)> {
    let start = p.at;
    if p.take(2)? != b"BM" {
        return None;
    }
    p.take(8)?;
    let off = p.u32()? as usize;
    let d = p.b.get(p.at..)?;
    let comp = u32_at(d, 16)?;
    let (w, h, bits) = (i32_at(d, 4)?.unsigned_abs() as usize, i32_at(d, 8)?.unsigned_abs() as usize, usize::from(u16_at(d, 14)?));
    if comp == 0x0100_5A53 || comp == 0x0100_4453 || comp & 0xFF00_0000 == 0x0100_0000 {
        // The header says how the pixels were, after it come both sizes and the packed data: colours and pixels.
        let head = u32_at(d, 0)? as usize;
        let (packed, plain, was) = (u32_at(d, head)? as usize, u32_at(d, head + 4)? as usize, u32_at(d, head + 8)?);
        if plain > MAX_PIXELS * 4 {
            return None;
        }
        let data = d.get(head + 12..head + 12 + packed.min(d.len().saturating_sub(head + 12)))?;
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, plain.max(1)).ok()?;
        p.at += head + 12 + packed;
        let mut all = d.get(..head)?.to_vec();
        all[16..20].copy_from_slice(&was.to_le_bytes());
        all.extend(raw);
        return Dib::packed(&all)?.pixels();
    }
    let n = head_len(d)?;
    let from = (start + off).saturating_sub(p.at).max(n);
    let used = u32_at(d, 20)? as usize;
    let len = if matches!(comp, 1 | 2) && used > 0 { used } else { (w * bits).div_ceil(32).checked_mul(4)?.checked_mul(h)? };
    let out = Dib { head: d.get(..n)?, bits: d.get(from..)? }.pixels();
    p.at += (from + len).min(d.len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(v: u16, body: &[u8]) -> Vec<u8> {
        [&v.to_le_bytes()[..], &(body.len() as u32).to_le_bytes(), body].concat()
    }
    fn ints(v: &[i32]) -> Vec<u8> {
        v.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
    fn map() -> Vec<u8> {
        part(1, &[&0u16.to_le_bytes()[..], &ints(&[0, 0, 1, 1, 1, 1]), &[1]].concat())
    }
    fn file(actions: &[(u16, Vec<u8>)]) -> Vec<u8> {
        let head = [&ints(&[0])[..], &map(), &ints(&[2540, 1270]), &(actions.len() as u32).to_le_bytes()].concat();
        let mut out = [&b"VCLMTF"[..], &part(1, &head)].concat();
        for (k, a) in actions {
            out.extend(k.to_le_bytes());
            out.extend(a);
        }
        out
    }

    #[test]
    fn the_shapes_and_words_of_a_picture_come_out() {
        let text: Vec<u8> = [&ints(&[254, 508])[..], &1u16.to_le_bytes(), b"?", &0u16.to_le_bytes(), &1u16.to_le_bytes(), &1u16.to_le_bytes(), &'π'.encode_utf16(&mut [0; 2])[0].to_le_bytes()].concat();
        let b = file(&[
            (139, part(1, &0xFFFFu16.to_le_bytes())),
            (133, part(1, &[&0xFF_0000u32.to_le_bytes()[..], &[1]].concat())),
            (132, part(1, &[&0u32.to_le_bytes()[..], &[0]].concat())),
            (103, part(1, &ints(&[0, 0, 2540, 1270]))),
            (140, part(1, &[])),
            (129, part(1, &ints(&[0, 0, 1270, 1270]))),
            (112, part(2, &text)),
        ]);
        assert!(is_metafile(&b) && size_of(&b) == Some((72.0, 36.0)));
        let p = super::super::play(&b).unwrap();
        let Op::Shape { path, fill, line, .. } = &p.ops[0] else { panic!("{:?}", p.ops) };
        assert_eq!((fill, line, path[2].clone()), (&Some(Fill::Solid(0xFFFF_0000)), &None, PathCmd::Line(72.0, 36.0)));
        assert!(matches!(&p.ops[2], Op::Clip { .. }));
        let Some(Op::Text(w)) = p.ops.last() else { panic!("{:?}", p.ops) };
        assert_eq!((w.text.as_str(), w.hold), ("π", 1));
        assert!((w.x - 7.2).abs() < 0.01 && (w.y - 14.4).abs() < 0.01);
    }

    #[test]
    fn curves_regions_and_relative_measures() {
        let u = |v: &[u16]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        // One polygon of two points, and once more as a curve; its flags come with their own length.
        let curve = part(1, &[&u(&[4])[..], &ints(&[0, 0, 0, 1270, 2540, 1270, 2540, 0]), &[1, 0, 2, 2, 0]].concat());
        let shape = [&u(&[1, 2])[..], &ints(&[0, 0, 9, 9]), &u(&[1, 0]), &curve].concat();
        // A region of the kind 3 with its outline and no bands.
        let region = part(2, &[&u(&[2, 3, 2])[..], &[1], &u(&[1, 3]), &ints(&[0, 0, 2540, 0, 0, 1270])].concat());
        let relative = part(1, &[&u(&[13])[..], &ints(&[1270, 0, 1, 2, 1, 1]), &[0]].concat());
        let p = super::super::play(&file(&[(128, part(1, &[&region[..], &[1]].concat())), (137, part(1, &relative)), (111, part(2, &shape))])).unwrap();
        assert!(matches!(&p.ops[1], Op::Clip { path, .. } if path[1] == PathCmd::Line(72.0, 0.0)));
        let Op::Shape { path, .. } = &p.ops[2] else { panic!("{:?}", p.ops) };
        assert_eq!(path[..2], [PathCmd::Move(18.0, 0.0), PathCmd::Cubic(18.0, 36.0, 54.0, 36.0, 54.0, 0.0)]);
    }

    #[test]
    fn a_damaged_picture_does_no_harm() {
        let b = file(&[(111, part(2, &[255; 40])), (121, part(1, &[b'B'; 60])), (147, part(1, b"VCLMTF\0\0\0\0")), (138, part(1, &[1, 0])), (128, part(1, &[2; 30]))]);
        for n in 0..b.len() {
            super::super::play(&b[..n]);
            let mut c = b.clone();
            c[n] ^= 0xFF;
            super::super::play(&c);
        }
    }
}
