//! Workbooks of Excel 2 to 5 and 95. Their records, texts and formulas have other forms than those of Excel 97, so the stream is
//! written again in the form of Excel 97, and the reader of `legacy.rs` needs to know only that one.

use crate::macros::decoded;
use std::collections::HashMap;

/// The number of the record with the text of a note in the new stream. Excel 97 keeps that text in a drawing, which old files do
/// not have. The record: row and column, then the text.
pub(crate) const NOTE: i32 = 0xFF1C;

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?]))
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    let v = |o| u32::from(u16_at(b, o).unwrap_or(0));
    v(o) | v(o + 2) << 16
}

fn put(out: &mut Vec<u8>, n: u16) {
    out.extend(n.to_le_bytes());
}

fn rec(out: &mut Vec<u8>, op: u16, b: &[u8]) {
    let b = &b[..b.len().min(8224)];
    put(out, op);
    put(out, b.len() as u16);
    out.extend(b);
}

/// A text as Excel 97 has it, after its number of letters.
fn letters(out: &mut Vec<u8>, t: &[u16]) {
    out.push(1);
    t.iter().for_each(|u| put(out, *u));
}

/// The sheets that formulas of the workbook name: first and last one.
#[derive(Default)]
struct Refs(Vec<(u16, u16)>);

impl Refs {
    fn number(&mut self, a: u16, b: u16) -> u16 {
        let k = self.0.iter().position(|r| *r == (a, b)).unwrap_or_else(|| {
            self.0.push((a, b));
            self.0.len() - 1
        });
        k.min(0xFFFF) as u16
    }
}

/// What a formula can name.
struct Around<'a> {
    /// The version of the file: 2 to 5.
    v: u8,
    page: u32,
    /// The names of the sheets, and the list of sheets that the formulas of version 5 count in: None is another workbook.
    tabs: &'a [String],
    named: &'a [Option<String>],
}

impl Around<'_> {
    fn text(&self, b: &[u8]) -> Vec<u16> {
        decoded(b, self.page).encode_utf16().collect()
    }

    /// The tokens of a formula in the form of Excel 97: the bytes, and how many are tokens; the lists of values come after these.
    /// None: something in it has no such form.
    fn tokens(&self, b: &[u8], len: usize, refs: &mut Refs) -> Option<(Vec<u8>, usize)> {
        let v = self.v;
        let all = b.get(..len)?;
        let (mut out, mut lists) = (Vec::with_capacity(len * 2), Vec::new());
        let mut rest = len;
        let mut p = 0;
        while p < all.len() {
            let t = all[p];
            p += 1;
            let kind = if t >= 0x40 { t & 0x1F | 0x20 } else { t };
            // The size of the token, and what it becomes.
            let size = match kind {
                0x01 | 0x02 => {
                    out.push(t);
                    put(&mut out, u16_at(all, p)?);
                    put(&mut out, if v == 2 { u16::from(*all.get(p + 2)?) } else { u16_at(all, p + 2)? });
                    if v == 2 { 3 } else { 4 }
                }
                0x03..=0x16 => {
                    out.push(t);
                    0
                }
                0x17 => {
                    let n = usize::from(*all.get(p)?);
                    let s = self.text(all.get(p + 1..p + 1 + n)?);
                    out.extend([t, u8::try_from(s.len()).ok()?]);
                    letters(&mut out, &s);
                    1 + n
                }
                0x19 => {
                    let how = *all.get(p)?;
                    let n = if v == 2 { u16::from(*all.get(p + 1)?) } else { u16_at(all, p + 1)? };
                    out.extend([t, how]);
                    put(&mut out, n);
                    let jumps = if how & 4 != 0 { usize::from(n) + 1 } else { 0 };
                    out.extend(std::iter::repeat_n(0, jumps * 2));
                    if v == 2 { 2 + jumps } else { 3 + jumps * 2 }
                }
                0x1C | 0x1D => {
                    out.extend([t, *all.get(p)?]);
                    1
                }
                0x1E | 0x1F => {
                    let n = if kind == 0x1E { 2 } else { 8 };
                    out.push(t);
                    out.extend(all.get(p..p + n)?);
                    n
                }
                0x20 => {
                    out.push(t);
                    out.extend([0; 7]);
                    rest = self.list(b, rest, &mut lists)?;
                    if v == 2 { 6 } else { 7 }
                }
                0x21 | 0x22 => {
                    out.push(t);
                    let at = if kind == 0x22 { 1 } else { 0 };
                    if at == 1 {
                        out.push(*all.get(p)?);
                    }
                    put(&mut out, if v < 4 { u16::from(*all.get(p + at)?) } else { u16_at(all, p + at)? });
                    at + if v < 4 { 1 } else { 2 }
                }
                0x23 => {
                    out.push(t);
                    put(&mut out, u16_at(all, p)?);
                    out.extend([0; 2]);
                    match v {
                        2 => 7,
                        3 | 4 => 10,
                        _ => 14,
                    }
                }
                0x24 | 0x2C => {
                    out.push(t);
                    place(&mut out, all, p, kind == 0x2C)?;
                    3
                }
                0x25 | 0x2D => {
                    out.push(t);
                    area(&mut out, all, p, kind == 0x2D)?;
                    6
                }
                // Marks around parts that stand in the formula too.
                0x26..=0x28 => {
                    if kind == 0x26 {
                        rest += 2 + usize::from(u16_at(b, rest)?) * 6;
                    }
                    if v == 2 { 3 } else { 6 }
                }
                0x29 | 0x2E | 0x2F => if v == 2 { 1 } else { 2 },
                0x2A | 0x2B => {
                    out.push(t);
                    out.extend(std::iter::repeat_n(0, if kind == 0x2A { 4 } else { 8 }));
                    if kind == 0x2A { 3 } else { 6 }
                }
                // A name of a sheet: a name of this workbook has the number that it has without the sheet.
                0x39 if v == 5 => {
                    let link = u16_at(all, p)? as i16;
                    if link > 0 && self.named.get(link as usize - 1).is_none_or(Option::is_none) {
                        return None;
                    }
                    out.push(t & 0x60 | 0x03);
                    put(&mut out, u16_at(all, p + 10)?);
                    out.extend([0; 2]);
                    24
                }
                0x3A..=0x3D if v == 5 => {
                    let link = u16_at(all, p)? as i16;
                    let (a, z) = if link > 0 {
                        let name = self.named.get(link as usize - 1)?.as_ref()?;
                        let k = self.tabs.iter().position(|t| t == name)? as u16;
                        (k, k)
                    } else {
                        (u16_at(all, p + 10)?, u16_at(all, p + 12)?)
                    };
                    out.push(t);
                    put(&mut out, refs.number(a, z));
                    match kind {
                        0x3A => place(&mut out, all, p + 14, false)?,
                        0x3B => area(&mut out, all, p + 14, false)?,
                        0x3C => out.extend([0; 4]),
                        _ => out.extend([0; 8]),
                    }
                    if kind & 1 == 0 { 17 } else { 20 }
                }
                _ => return None,
            };
            p += size;
        }
        if p != all.len() {
            return None;
        }
        let n = out.len();
        out.extend(lists);
        Some((out, n))
    }

    /// The values of {1,2;3,4}.
    fn list(&self, b: &[u8], mut p: usize, out: &mut Vec<u8>) -> Option<usize> {
        let cols = match *b.get(p)? {
            0 => 256,
            n => usize::from(n),
        };
        let rows = usize::from(u16_at(b, p + 1)?);
        out.push((cols - 1) as u8);
        put(out, rows.checked_sub(1)? as u16);
        p += 3;
        for _ in 0..rows * cols {
            let kind = *b.get(p)?;
            out.push(kind);
            p += 1;
            if kind == 2 {
                let n = usize::from(*b.get(p)?);
                let t = self.text(b.get(p + 1..p + 1 + n)?);
                put(out, t.len() as u16);
                letters(out, &t);
                p += 1 + n;
            } else {
                out.extend(b.get(p..p + 8)?);
                p += 8;
            }
        }
        Some(p)
    }

    /// The end of a FORMULA or ARRAY record: its length, the tokens and the lists. An empty formula when it cannot be read.
    fn end(&self, out: &mut Vec<u8>, b: &[u8], len: usize, refs: &mut Refs) {
        let (t, n) = self.tokens(b, len, refs).filter(|t| t.0.len() < 8000).unwrap_or_default();
        put(out, n as u16);
        out.extend(t);
    }
}

/// Row and column of a reference: the marks for "no $" stand at the row in old files, and at the column in newer ones. `shared`:
/// the ones without "$" count from the cell of the formula.
fn cell(row: u16, col: u8, shared: bool) -> (u16, u16) {
    let marks = row & 0xC000;
    let mut r = row & 0x3FFF;
    if shared && marks & 0x8000 != 0 && r & 0x2000 != 0 {
        r |= 0xC000;
    }
    (r, marks | u16::from(col))
}

fn place(out: &mut Vec<u8>, b: &[u8], p: usize, shared: bool) -> Option<()> {
    let (r, c) = cell(u16_at(b, p)?, *b.get(p + 2)?, shared);
    put(out, r);
    put(out, c);
    Some(())
}

fn area(out: &mut Vec<u8>, b: &[u8], p: usize, shared: bool) -> Option<()> {
    let (r1, c1) = cell(u16_at(b, p)?, *b.get(p + 4)?, shared);
    let (r2, c2) = cell(u16_at(b, p + 2)?, *b.get(p + 5)?, shared);
    // These sheets have 16,384 rows: a whole column stays one.
    let r2 = if !shared && (r1, r2) == (0, 0x3FFF) { 0xFFFF } else { r2 };
    [r1, r2, c1, c2].iter().for_each(|n| put(out, *n));
    Some(())
}

/// A cell style: font, number format, protection and parent, alignment with wrap and vertical place, turn, the kinds and colours of
/// the lines (left, right, top, bottom), and pattern with its two colours.
#[derive(Clone, PartialEq, Default)]
struct Style {
    font: u16,
    format: u16,
    kind: u16,
    align: u8,
    turn: u8,
    lines: [(u32, u32); 4],
    fill: (u32, u32, u32),
}

impl Style {
    fn write(&self, out: &mut Vec<u8>) {
        let mut b = Vec::with_capacity(20);
        [self.font, self.format, self.kind].iter().for_each(|n| put(&mut b, *n));
        b.extend([self.align, self.turn, 0, 0xFC]);
        let l = &self.lines;
        b.extend((l[0].0 | l[1].0 << 4 | l[2].0 << 8 | l[3].0 << 12 | l[0].1 << 16 | l[1].1 << 23).to_le_bytes());
        b.extend((l[2].1 | l[3].1 << 7 | self.fill.0 << 26).to_le_bytes());
        put(&mut b, (self.fill.1 | self.fill.2 << 7) as u16);
        rec(out, 0xE0, &b);
    }

    /// The style of a file of version 3, 4 or 5.
    fn read(b: &[u8], v: u8) -> Option<Style> {
        if v == 5 {
            let (a, c) = (u32_at(b, 8), u32_at(b, 12));
            return Some(Style {
                font: u16_at(b, 0)?,
                format: u16_at(b, 2)?,
                kind: u16_at(b, 4)?,
                align: *b.get(6)?,
                turn: turn(b.get(7)? & 3),
                lines: [(c >> 3 & 7, c >> 16 & 0x7F), (c >> 6 & 7, c >> 23 & 0x7F), (c & 7, c >> 9 & 0x7F), (a >> 22 & 7, a >> 25 & 0x7F)],
                fill: (a >> 16 & 0x3F, a & 0x7F, a >> 7 & 0x7F),
            });
        }
        // Two of the colours here mean "that of the window".
        let ink = |c: u32| match c & 31 {
            24 => 64,
            25 => 65,
            c => c,
        };
        let (fill, l) = (u32::from(u16_at(b, 6)?), u32_at(b, 8));
        let line = |s: u32| (l >> s & 7, ink(l >> (s + 3)));
        let low = b.get(4)?;
        Some(Style {
            font: u16::from(*b.first()?),
            format: u16::from(*b.get(1)?),
            kind: u16::from(b.get(2)? & 7),
            align: low & 15 | if v == 4 { (low >> 4 & 3) << 4 } else { 0x20 },
            turn: if v == 4 { turn(low >> 6) } else { 0 },
            lines: [line(8), line(24), line(0), line(16)],
            fill: (fill & 0x3F, ink(fill >> 6), ink(fill >> 11)),
        })
    }

    /// The three bytes that each cell of version 2 has.
    fn short(b: &[u8]) -> Style {
        let v = |i: usize| b.get(i).copied().unwrap_or(0);
        let line = |bit: u8| (u32::from(v(2) >> bit & 1), if v(2) >> bit & 1 != 0 { 64 } else { 0 });
        Style {
            font: u16::from(v(1) >> 6),
            format: u16::from(v(1) & 0x3F),
            kind: u16::from(v(0) >> 6 & 3),
            align: v(2) & 7 | 0x20,
            turn: 0,
            lines: [line(3), line(4), line(5), line(6)],
            fill: if v(2) & 0x80 != 0 { (17, 64, 65) } else { (0, 64, 65) },
        }
    }
}

fn turn(n: u8) -> u8 {
    [0, 255, 90, 180][usize::from(n & 3)]
}

/// The parts of the new stream.
#[derive(Default)]
struct New {
    head: Vec<u8>,
    fonts: u16,
    formats: u16,
    styles: Vec<Style>,
    tabs: Vec<String>,
    /// Where the record with the place of a sheet is in `head`, and the place that the old stream has.
    places: Vec<(usize, u32)>,
    names: Vec<u8>,
    refs: Refs,
    /// The place in the old stream, and the records.
    sheets: Vec<(u32, Vec<u8>)>,
}

impl New {
    fn tab(&mut self, name: &[u16], state: u8, kind: u8, old: u32) {
        let mut b = vec![0, 0, 0, 0, state, kind, name.len().min(255) as u8];
        letters(&mut b, &name[..name.len().min(255)]);
        self.places.push((self.head.len() + 4, old));
        self.tabs.push(String::from_utf16_lossy(name));
        rec(&mut self.head, 0x85, &b);
    }

    fn style(&mut self, s: Style) -> u16 {
        let k = self.styles.iter().position(|o| *o == s).unwrap_or_else(|| {
            self.styles.push(s);
            self.styles.len() - 1
        });
        k.min(0xFFF) as u16
    }

    fn whole(mut self) -> Vec<u8> {
        let mut out = std::mem::take(&mut self.head);
        self.styles.iter().for_each(|s| s.write(&mut out));
        let mut own = Vec::new();
        put(&mut own, self.tabs.len() as u16);
        own.extend([1, 4]);
        rec(&mut out, 0x1AE, &own);
        for part in self.refs.0.chunks(1000) {
            let mut b = Vec::new();
            put(&mut b, part.len() as u16);
            for (a, z) in part {
                [0, *a, *z].iter().for_each(|n| put(&mut b, *n));
            }
            rec(&mut out, 0x17, &b);
        }
        out.extend(&self.names);
        rec(&mut out, 0x0A, &[]);
        for (old, b) in &self.sheets {
            let here = (out.len() as u32).to_le_bytes();
            for (at, _) in self.places.iter().filter(|p| p.1 == *old) {
                out[*at..*at + 4].copy_from_slice(&here);
            }
            out.extend(b);
        }
        out
    }
}

fn start(kind: u8) -> Vec<u8> {
    let mut b = vec![0, 6, kind, 0];
    b.extend([0; 12]);
    let mut out = Vec::new();
    rec(&mut out, 0x0809, &b);
    out
}

/// The version of a stream: 2 to 5, 8, or None when it does not start as a workbook.
fn version(b: &[u8]) -> Option<u8> {
    match (u16_at(b, 0)?, u16_at(b, 2)?) {
        (0x0009, 4..=16) => Some(2),
        (0x0209, 6..=16) => Some(3),
        (0x0409, 6..=16) => Some(4),
        (0x0809, 4..=16) => Some(if u16_at(b, 4)? < 0x0600 { 5 } else { 8 }),
        _ => None,
    }
}

/// Whether the bytes are the records of a workbook without the package around them, as very old programs and some new ones write.
pub(crate) fn is_bare(b: &[u8]) -> bool {
    // The kind of the first part: sheet, workbook, chart, macros or a set of sheets.
    version(b).is_some() && matches!(u16_at(b, 6), Some(0x05 | 0x10 | 0x20 | 0x40 | 0x100 | 0x1000))
}

/// The stream in the form of Excel 97; None when it has that form, or when it is no workbook.
pub(crate) fn modern(b: &[u8]) -> Option<Vec<u8>> {
    let v = version(b).filter(|v| *v < 8)?;
    let mut new = New { head: start(5), ..New::default() };
    // The records with their places, up to the first damaged one.
    let mut list: Vec<(u32, u16, &[u8])> = Vec::new();
    let mut at = 0;
    while let (Some(op), Some(n)) = (u16_at(b, at), u16_at(b, at + 2)) {
        let Some(d) = b.get(at + 4..at + 4 + usize::from(n)) else { break };
        list.push((at as u32, op, d));
        at += 4 + d.len();
    }
    let page = list.iter().find(|r| r.1 == 0x42).and_then(|r| u16_at(r.2, 0)).map_or(1252, |p| match p {
        0x8000 => 10000,
        0x8001 => 1252,
        p => u32::from(p),
    });
    if v == 5 {
        five(&list, page, &mut new);
    } else {
        single(&list, v, page, &mut new)?;
    }
    Some(new.whole())
}

/// The records that have the same form in both versions.
fn same(op: u16) -> bool {
    matches!(
        op,
        0x0C..=0x13 | 0x19 | 0x1D | 0x22 | 0x26..=0x2B | 0x2F | 0x3D | 0x41 | 0x55 | 0x63 | 0x7D | 0x81..=0x84 | 0x92 | 0x99 | 0x9B | 0x9D | 0xA0 | 0xA1 | 0xDD | 0x201 | 0x203 | 0x205 | 0x208 | 0x225 | 0x27E | 0xBD | 0xBE
    )
}

/// The records of a sheet whose text or formula has another form. `out` gets the new one.
fn sheet_record(op: u16, d: &[u8], a: &Around, refs: &mut Refs, out: &mut Vec<u8>) -> Option<()> {
    let v = a.v;
    let count = |o: usize| if v == 2 { d.get(o).map(|n| (usize::from(*n), o + 1)) } else { u16_at(d, o).map(|n| (usize::from(n), o + 2)) };
    match op {
        // LABEL, and the one with fonts in its text.
        0x204 | 0xD6 => {
            let (n, from) = count(6)?;
            let t = a.text(d.get(from..(from + n).min(d.len()))?);
            let mut r = d[..6].to_vec();
            put(&mut r, t.len() as u16);
            letters(&mut r, &t);
            rec(out, 0x204, &r);
        }
        0x207 => {
            let (n, from) = count(0)?;
            let t = a.text(d.get(from..(from + n).min(d.len()))?);
            let mut r = Vec::new();
            put(&mut r, t.len() as u16);
            letters(&mut r, &t);
            rec(out, 0x207, &r);
        }
        0x14 | 0x15 => {
            let n = usize::from(*d.first()?);
            let t = a.text(d.get(1..(1 + n).min(d.len()))?);
            let mut r = Vec::new();
            put(&mut r, t.len() as u16);
            letters(&mut r, &t);
            rec(out, op, &r);
        }
        // Page breaks.
        0x1A | 0x1B => {
            let n = u16_at(d, 0)?;
            let mut r = Vec::new();
            put(&mut r, n);
            for k in 0..usize::from(n) {
                [u16_at(d, 2 + k * 2)?, 0, 255].iter().for_each(|x| put(&mut r, *x));
            }
            rec(out, op, &r);
        }
        // SHRFMLA and ARRAY.
        0x4BC => {
            let mut r = d.get(..8)?.to_vec();
            a.end(&mut r, d.get(10..)?, usize::from(u16_at(d, 8)?), refs);
            rec(out, op, &r);
        }
        0x221 => {
            let (n, from) = match v {
                2 => (usize::from(*d.get(7)?), 8),
                5 => (usize::from(u16_at(d, 12)?), 14),
                _ => (usize::from(u16_at(d, 8)?), 10),
            };
            let mut r = d.get(..6)?.to_vec();
            r.extend([0; 6]);
            a.end(&mut r, d.get(from..)?, n, refs);
            rec(out, op, &r);
        }
        0x9E => {
            // The two tests of a filter, and after them their texts.
            let mut r = d.get(..24)?.to_vec();
            let mut p = 24;
            for o in [4, 14] {
                if d[o] == 6 {
                    let n = usize::from(d[o + 6]);
                    let t = a.text(d.get(p..p + n)?);
                    r[o + 6] = t.len().min(255) as u8;
                    letters(&mut r, &t);
                    p += n;
                }
            }
            rec(out, op, &r);
        }
        0x23E | 0x3E => {
            let mut r = if v == 2 {
                let on = |i: usize, bit: u16| if d.get(i).is_some_and(|x| *x != 0) { bit } else { 0 };
                let mut r = Vec::new();
                put(&mut r, on(0, 1) | on(1, 2) | on(2, 4) | on(3, 8) | on(4, 16));
                r.extend(d.get(5..9)?);
                r
            } else {
                d.get(..6)?.to_vec()
            };
            r.resize(18, 0);
            rec(out, 0x23E, &r);
        }
        _ if v > 2 && same(op) => rec(out, op, d),
        _ => {}
    }
    Some(())
}

/// The notes of a sheet: a long one has more records, which name no row.
#[derive(Default)]
struct Notes(Vec<(u16, u16, Vec<u8>)>);

impl Notes {
    fn take(&mut self, d: &[u8]) {
        let (Some(r), Some(c), Some(t)) = (u16_at(d, 0), u16_at(d, 2), d.get(6..)) else { return };
        match self.0.last_mut() {
            Some(l) if r == 0xFFFF => l.2.extend(t),
            _ => self.0.push((r, c, t.to_vec())),
        }
    }

    fn write(&self, a: &Around, out: &mut Vec<u8>) {
        for (r, c, t) in &self.0 {
            let mut b = Vec::new();
            put(&mut b, *r);
            put(&mut b, *c);
            b.extend(decoded(t, a.page).replace("\r\n", "\n").replace('\r', "\n").into_bytes());
            rec(out, NOTE as u16, &b);
        }
    }
}

fn name(d: &[u8], a: &Around, refs: &mut Refs, out: &mut Vec<u8>) {
    let read = || {
        let (flags, n, len, sheet, from) = match a.v {
            2 => (0, *d.get(3)?, u16::from(*d.get(4)?), 0, 5),
            5 => (u16_at(d, 0)?, *d.get(3)?, u16_at(d, 4)?, u16_at(d, 8)?, 14),
            _ => (u16_at(d, 0)?, *d.get(3)?, u16_at(d, 4)?, 0, 6),
        };
        let end = from + usize::from(n);
        let t = a.text(d.get(from..end)?);
        Some((flags, sheet, t, d.get(end..)?, usize::from(len)))
    };
    // A name that cannot be read keeps its number: it is one of a macro.
    let (flags, sheet, t, f, len) = read().unwrap_or((0x0E, 0, Vec::new(), &[][..], 0));
    let mut b = Vec::new();
    put(&mut b, flags);
    b.extend([0, t.len().min(255) as u8]);
    let (f, n) = a.tokens(f, len, refs).filter(|t| t.0.len() < 7000).unwrap_or_default();
    [n as u16, 0, sheet].iter().for_each(|x| put(&mut b, *x));
    b.extend([0; 4]);
    letters(&mut b, &t[..t.len().min(255)]);
    b.extend(f);
    rec(out, 0x18, &b);
}

/// The name of the sheet in an EXTERNSHEET record; None for another workbook or program.
fn outer(d: &[u8], page: u32) -> Option<String> {
    let n = usize::from(*d.first()?);
    (*d.get(1)? == 3).then(|| decoded(d.get(2..2 + n).or(d.get(2..)).unwrap_or(&[]), page))
}

/// Excel 5 and 95.
fn five(list: &[(u32, u16, &[u8])], page: u32, new: &mut New) {
    let mut tabs: Vec<String> = Vec::new();
    for (_, _, d) in list.iter().filter(|r| r.1 == 0x85) {
        let n = usize::from(d.get(6).copied().unwrap_or(0));
        tabs.push(decoded(d.get(7..7 + n).unwrap_or(&[]), page));
    }
    // The sheets that the formulas of a part name, and those of the part for the whole workbook.
    let globals = list.iter().take_while(|r| r.1 != 0x0A).filter(|r| r.1 == 0x17).map(|r| outer(r.2, page)).collect::<Vec<_>>();
    let mut k = 0;
    while k < list.len() {
        let (at, op, d) = list[k];
        if op != 0x0809 {
            k += 1;
            continue;
        }
        // The records of this part, without the charts and the macros in it.
        let mut depth = 0;
        let mut part: Vec<(u16, &[u8])> = Vec::new();
        while let Some((_, op, d)) = list.get(k) {
            match op {
                0x0809 => depth += 1,
                0x0A => depth -= 1,
                _ if depth == 1 => part.push((*op, d)),
                _ => {}
            }
            k += 1;
            if depth == 0 {
                break;
            }
        }
        let own: Vec<Option<String>> = part.iter().filter(|r| r.0 == 0x17).map(|r| outer(r.1, page)).collect();
        let around = Around { v: 5, page, tabs: &tabs, named: if own.is_empty() { &globals } else { &own } };
        match u16_at(d, 2) {
            Some(0x05) => {
                for (op, d) in part {
                    match op {
                        0x31 => {
                            let mut b = d.get(..14).unwrap_or(&[]).to_vec();
                            b.resize(14, 0);
                            let n = usize::from(d.get(14).copied().unwrap_or(0));
                            let t = around.text(d.get(15..15 + n).unwrap_or(&[]));
                            b.push(t.len().min(255) as u8);
                            letters(&mut b, &t);
                            rec(&mut new.head, 0x31, &b);
                        }
                        0x41E => {
                            let n = usize::from(d.get(2).copied().unwrap_or(0));
                            let t = around.text(d.get(3..3 + n).unwrap_or(&[]));
                            let mut b = d.get(..2).unwrap_or(&[0, 0]).to_vec();
                            put(&mut b, t.len() as u16);
                            letters(&mut b, &t);
                            rec(&mut new.head, 0x41E, &b);
                        }
                        0xE0 => new.styles.push(Style::read(d, 5).unwrap_or_default()),
                        0x85 => {
                            let t: Vec<u16> = tabs.get(new.tabs.len()).map(|t| t.encode_utf16().collect()).unwrap_or_default();
                            new.tab(&t, d.get(4).copied().unwrap_or(0), d.get(5).copied().unwrap_or(0), u32_at(d, 0));
                        }
                        0x18 => name(d, &around, &mut new.refs, &mut new.names),
                        _ if same(op) => rec(&mut new.head, op, d),
                        _ => {}
                    }
                }
            }
            // 0x1000: a program of today that writes only the cells.
            Some(0x10 | 0x1000) => {
                let mut out = start(0x10);
                let mut notes = Notes::default();
                for (op, d) in part {
                    match op {
                        0x06 => {
                            let Some(head) = d.get(..20) else { continue };
                            let mut b = head.to_vec();
                            around.end(&mut b, d.get(22..).unwrap_or(&[]), usize::from(u16_at(d, 20).unwrap_or(0)), &mut new.refs);
                            rec(&mut out, 0x06, &b);
                        }
                        0x1C => notes.take(d),
                        _ => {
                            let _ = sheet_record(op, d, &around, &mut new.refs, &mut out);
                        }
                    }
                }
                notes.write(&around, &mut out);
                rec(&mut out, 0x0A, &[]);
                new.sheets.push((at, out));
            }
            _ => {}
        }
    }
}

/// Excel 2 to 4: a file is one sheet, or in version 4 also a set of sheets, each with its own fonts and styles.
fn single(list: &[(u32, u16, &[u8])], v: u8, page: u32, new: &mut New) -> Option<()> {
    let around = Around { v, page, tabs: &[], named: &[] };
    let (mut open, mut depth) = (None::<(u32, Vec<u8>, Notes)>, 0);
    // The numbers of fonts, formats and styles of a sheet, in the new lists.
    let (mut fonts, mut formats, mut styles): (Vec<u16>, Vec<u16>, Vec<u16>) = Default::default();
    let mut names: Vec<Vec<u16>> = Vec::new();
    let mut colors = HashMap::<usize, u16>::new();
    new.styles.push(Style { font: 0, align: 0x20, kind: 1, fill: (0, 64, 65), ..Style::default() });
    // In version 2 the colour of a font is in the record after it.
    let mut n = 0;
    for r in list {
        match r.1 {
            0x31 | 0x231 => n += 1,
            0x45 if n > 0 => {
                colors.insert(n - 1, u16_at(r.2, 0).unwrap_or(0x7FFF));
            }
            _ => {}
        }
    }
    let mut seen_fonts = 0;
    for (at, op, d) in list {
        let new_style = |new: &mut New, s: Style, fonts: &[u16], formats: &[u16]| {
            // There is no font with the number 4.
            let k = usize::from(s.font);
            let font = fonts.get(if k > 4 { k - 1 } else { k }).copied().unwrap_or(0);
            let format = formats.get(usize::from(s.format)).copied().unwrap_or(0);
            new.style(Style { font, format, ..s })
        };
        match *op {
            0x0009 | 0x0209 | 0x0409 => {
                depth += 1;
                if u16_at(d, 2) == Some(0x10) && open.is_none() {
                    open = Some((*at, start(0x10), Notes::default()));
                    fonts.clear();
                    formats.clear();
                    styles.clear();
                }
                continue;
            }
            0x0A => {
                depth -= 1;
                if let Some((at, mut out, notes)) = open.take_if(|_| depth <= 1) {
                    notes.write(&around, &mut out);
                    rec(&mut out, 0x0A, &[]);
                    let t = names.pop().unwrap_or_else(|| format!("Sheet{}", new.sheets.len() + 1).encode_utf16().collect());
                    new.tab(&t, 0, 0, at);
                    new.sheets.push((at, out));
                }
                continue;
            }
            // The name of the next sheet of a set.
            0x8F => names.push(around.text(d.get(5..5 + usize::from(*d.get(4)?)).unwrap_or(&[]))),
            0x31 | 0x231 => {
                let from = if *op == 0x31 { 4 } else { 6 };
                let len = usize::from(d.get(from).copied().unwrap_or(0));
                let t = around.text(d.get(from + 1..from + 1 + len).unwrap_or(&[]));
                let flags = u16_at(d, 2).unwrap_or(0);
                let color = if *op == 0x31 { colors.get(&seen_fonts).copied().unwrap_or(0x7FFF) } else { u16_at(d, 4).unwrap_or(0x7FFF) };
                seen_fonts += 1;
                let mut b = Vec::new();
                [u16_at(d, 0).unwrap_or(200), flags & 0x0A, if color == 24 { 0x7FFF } else { color }, if flags & 1 != 0 { 700 } else { 400 }, 0].iter().for_each(|x| put(&mut b, *x));
                b.extend([if flags & 4 != 0 { 1 } else { 0 }, 0, 0, 0, t.len().min(255) as u8]);
                letters(&mut b, &t);
                rec(&mut new.head, 0x31, &b);
                fonts.push(new.fonts + u16::from(new.fonts >= 4));
                new.fonts += 1;
            }
            0x1E | 0x41E => {
                let from = if *op == 0x1E { 0 } else { 2 };
                let len = usize::from(d.get(from).copied().unwrap_or(0));
                let t = around.text(d.get(from + 1..from + 1 + len).unwrap_or(&[]));
                if String::from_utf16_lossy(&t).eq_ignore_ascii_case("general") {
                    formats.push(0);
                    continue;
                }
                let id = 164 + new.formats;
                new.formats = (new.formats + 1).min(4000);
                let mut b = Vec::new();
                put(&mut b, id);
                put(&mut b, t.len() as u16);
                letters(&mut b, &t);
                rec(&mut new.head, 0x41E, &b);
                formats.push(id);
            }
            0x243 | 0x443 => {
                let s = Style::read(d, v).unwrap_or_default();
                let k = new_style(new, s, &fonts, &formats);
                styles.push(k);
            }
            0x92 | 0x22 if new.sheets.is_empty() => rec(&mut new.head, *op, d),
            0x2F => return None,
            0x18 | 0x218 if names.is_empty() && new.sheets.is_empty() => name(d, &around, &mut new.refs, &mut new.names),
            _ => {}
        }
        let Some((_, out, notes)) = open.as_mut().filter(|_| depth <= 2) else { continue };
        if *op == 0x1C {
            notes.take(d);
            continue;
        }
        // The start of a cell: row, column and style. Version 2 has the look itself in three bytes.
        let cell = |new: &mut New| -> Option<(Vec<u8>, usize)> {
            let mut b = d.get(..4)?.to_vec();
            let (k, from) = if v == 2 { (new_style(new, Style::short(d.get(4..7)?), &fonts, &formats), 7) } else { (styles.get(usize::from(u16_at(d, 4)?)).copied().unwrap_or(0), 6) };
            put(&mut b, k);
            Some((b, from))
        };
        match (*op, v) {
            // Blank, whole number, number, text, truth or error.
            (0x01..=0x05, 2) | (0x201 | 0x203..=0x205 | 0x27E, 3 | 4) => {
                let Some((mut b, from)) = cell(new) else { continue };
                let rest = d.get(from..).unwrap_or(&[]);
                match *op {
                    0x02 => {
                        b.extend(f64::from(u16_at(rest, 0).unwrap_or(0)).to_le_bytes());
                        rec(out, 0x203, &b);
                    }
                    0x04 | 0x204 => {
                        let (n, at) = if v == 2 { (usize::from(rest.first().copied().unwrap_or(0)), 1) } else { (usize::from(u16_at(rest, 0).unwrap_or(0)), 2) };
                        let t = around.text(rest.get(at..(at + n).min(rest.len())).unwrap_or(&[]));
                        put(&mut b, t.len() as u16);
                        letters(&mut b, &t);
                        rec(out, 0x204, &b);
                    }
                    _ => {
                        b.extend(rest);
                        rec(out, 0x200 | op, &b);
                    }
                }
            }
            (0x06, 2) | (0x206 | 0x406, _) => {
                let Some((mut b, from)) = cell(new) else { continue };
                let Some(value) = d.get(from..from + 8) else { continue };
                b.extend(value);
                b.extend([0; 6]);
                let (n, at) = if v == 2 { (usize::from(d.get(16).copied().unwrap_or(0)), 17) } else { (usize::from(u16_at(d, 16).unwrap_or(0)), 18) };
                around.end(&mut b, d.get(at..).unwrap_or(&[]), n, &mut new.refs);
                rec(out, 0x06, &b);
            }
            // COLWIDTH, and COLINFO with a style.
            (0x24, 2) => {
                let mut b = Vec::new();
                [u16::from(*d.first()?), u16::from(*d.get(1)?), u16_at(d, 2)?, 0, 0, 0].iter().for_each(|x| put(&mut b, *x));
                rec(out, 0x7D, &b);
            }
            (0x7D, _) if d.len() >= 10 => {
                let mut b = d.to_vec();
                b[6..8].copy_from_slice(&styles.get(usize::from(u16_at(d, 6)?)).copied().unwrap_or(0).to_le_bytes());
                rec(out, 0x7D, &b);
            }
            (0x08, 2) | (0x208, _) => {
                let height = u16_at(d, 6)?;
                let mut b = d.get(..8)?.to_vec();
                b.extend([0; 4]);
                let flags = if v == 2 { 0 } else { u16_at(d, 12).unwrap_or(0) };
                let style = if v == 2 { 0 } else { styles.get(usize::from(u16_at(d, 14).unwrap_or(0) & 0xFFF)).copied().unwrap_or(0) };
                put(&mut b, flags & 0xFF | if height & 0x8000 == 0 && v == 2 { 0x40 } else { 0 });
                put(&mut b, style);
                rec(out, 0x208, &b);
            }
            (0x25, 2) => {
                let mut b = vec![0, 0];
                put(&mut b, u16_at(d, 0)? & 0x7FFF);
                rec(out, 0x225, &b);
            }
            (0x07, 2) => {
                let _ = sheet_record(0x207, d, &around, &mut new.refs, out);
            }
            (0x21, 2) => {
                let _ = sheet_record(0x221, d, &around, &mut new.refs, out);
            }
            (0x31 | 0x231 | 0x22 | 0x92 | 0x9E, _) => {}
            (op, _) => {
                let plain = v == 2 && matches!(op, 0x26..=0x2B | 0x41 | 0x55 | 0x1D | 0x12);
                if plain {
                    rec(out, op, d);
                } else {
                    let _ = sheet_record(op, d, &around, &mut new.refs, out);
                }
            }
        }
    }
    (!new.sheets.is_empty()).then_some(())
}
