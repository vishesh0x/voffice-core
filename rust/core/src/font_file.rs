//! Font files inside office files: the compressed fonts of PowerPoint (.fntdata: an Embedded OpenType file, usually with
//! MicroType Express compression), the plain ones of OpenDocument, and the name that a font answers to.
//!
//! The compression follows the W3C member submission "MicroType Express (MTX) Font Format". Voffice needs only the shapes
//! and the widths, so the hinting programs (blocks 2 and 3, and the tables cvt, fpgm, prep, hdmx, VDMX and LTSH) are left out.

use crate::doc::DocFont;
use crate::xml;

/// The most fonts read from one file, and the largest size of one font.
const FONTS_MAX: usize = 64;
const FONT_BYTES_MAX: usize = 24 * 1024 * 1024;
/// The largest part that is unpacked to look for fonts.
const PART_MAX: u64 = 256 * 1024 * 1024;

/// True for bytes that start like a TrueType or OpenType font.
pub fn is_font(b: &[u8]) -> bool {
    b.len() > 12 && (b.starts_with(&[0, 1, 0, 0]) || b.starts_with(b"OTTO") || b.starts_with(b"true") || b.starts_with(b"ttcf"))
}

// -------------------------------------------------------------------- Embedded OpenType

/// The font of an Embedded OpenType file as a TrueType file. None when it is damaged.
pub fn from_eot(b: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |i: usize| b.get(i..i + 4).map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]));
    if b.get(34..36)? != *b"LP" {
        return None;
    }
    let (size, flags) = (u32_at(4)? as usize, u32_at(12)?);
    let mut data = b.get(b.len().checked_sub(size)?..)?.to_vec();
    if data.len() > FONT_BYTES_MAX {
        return None;
    }
    if flags & 0x1000_0000 != 0 {
        data.iter_mut().for_each(|x| *x ^= 0x50);
    }
    let out = if flags & 4 != 0 { from_mtx(&data)? } else { data };
    is_font(&out).then_some(out)
}

/// Bits, from the highest of each byte. Some writers cut the last code short, so a few zeros follow the data; then None.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<usize> {
        let b = match self.data.get(self.at >> 3) {
            Some(b) => *b,
            None if (self.at >> 3) < self.data.len() + 8 => 0,
            None => return None,
        };
        let v = (b >> (7 - (self.at & 7))) & 1;
        self.at += 1;
        Some(v.into())
    }

    fn value(&mut self, n: u32) -> Option<usize> {
        (0..n).try_fold(0, |v, _| Some(v << 1 | self.bit()?))
    }
}

#[derive(Clone, Copy, Default)]
struct Leaf {
    up: usize,
    left: usize,
    right: usize,
    /// The symbol of a leaf, or -1.
    code: i32,
    weight: u32,
}

/// An adaptive Huffman tree: symbols that come often get shorter codes while the data is read.
struct Tree {
    nodes: Vec<Leaf>,
    place: Vec<usize>,
}

impl Tree {
    fn new(n: usize) -> Tree {
        let mut t = Tree { nodes: vec![Leaf::default(); 2 * n], place: (0..n).map(|i| n + i).collect() };
        for i in 2..2 * n {
            t.nodes[i].up = i / 2;
            t.nodes[i].weight = 1;
        }
        for i in 1..n {
            t.nodes[i].left = 2 * i;
            t.nodes[i].right = 2 * i + 1;
            t.nodes[i].code = -1;
        }
        for i in 0..n {
            t.nodes[n + i].code = i as i32;
        }
        for i in (1..n).rev() {
            t.nodes[i].weight = t.nodes[2 * i].weight + t.nodes[2 * i + 1].weight;
        }
        if n > 256 && n < 512 {
            t.count(t.place[256]);
            t.count(t.place[257]);
            for _ in 0..12 {
                t.count(t.place[n - 3]);
            }
            for _ in 0..6 {
                t.count(t.place[n - 2]);
            }
        } else {
            for i in (0..n).chain(0..n) {
                t.count(t.place[i]);
            }
        }
        t
    }

    fn swap(&mut self, a: usize, b: usize) {
        let (ua, ub) = (self.nodes[a].up, self.nodes[b].up);
        self.nodes.swap(a, b);
        self.nodes[a].up = ua;
        self.nodes[b].up = ub;
        for k in [a, b] {
            let n = self.nodes[k];
            if n.code < 0 {
                self.nodes[n.left].up = k;
                self.nodes[n.right].up = k;
            } else {
                self.place[n.code as usize] = k;
            }
        }
    }

    /// Counts a symbol. The nodes stay sorted by weight.
    fn count(&mut self, from: usize) {
        let mut a = from;
        while a != 1 {
            let w = self.nodes[a].weight;
            let mut b = a - 1;
            if self.nodes[b].weight == w {
                while self.nodes[b].weight == w {
                    b -= 1;
                }
                b += 1;
                if b > 1 {
                    self.swap(a, b);
                    a = b;
                }
            }
            self.nodes[a].weight = w + 1;
            a = self.nodes[a].up;
        }
        self.nodes[1].weight += 1;
    }

    fn read(&mut self, bits: &mut Bits) -> Option<usize> {
        let mut a = 1;
        while self.nodes[a].code < 0 {
            a = if bits.bit()? == 1 { self.nodes[a].right } else { self.nodes[a].left };
        }
        let s = self.nodes[a].code as usize;
        self.count(a);
        Some(s)
    }
}

/// Undoes LZCOMP: copies of earlier bytes and single bytes, both with adaptive Huffman codes.
fn unpack(data: &[u8], version: u8) -> Option<Vec<u8>> {
    let mut bits = Bits { data, at: 0 };
    let runs = version != 1 && bits.bit()? == 1;
    let (mut dists, mut lens) = (Tree::new(8), Tree::new(8));
    let size = bits.value(24)?;
    if size > FONT_BYTES_MAX {
        return None;
    }
    let mut ranges = 1;
    while 1usize << (3 * ranges) < size {
        ranges += 1;
    }
    let dup = 256 + 8 * ranges;
    let mut codes = Tree::new(dup + 3);
    // Text that both sides know from the start: it makes copies possible at once.
    let mut out: Vec<u8> = Vec::with_capacity(PRELOAD + size);
    for i in 0..32u8 {
        for j in 0..96u8 {
            out.extend([i, j]);
        }
    }
    (0..=255u8).for_each(|j| out.extend([j; 4]));
    let end = PRELOAD + size;
    while out.len() < end {
        let s = codes.read(&mut bits)?;
        if s < 256 {
            out.push(s as u8);
        } else if s >= dup {
            let back = 2 * (s - dup) + 2;
            out.push(*out.get(out.len().checked_sub(back)?)?);
        } else {
            let k = s - 256;
            let mut f = k % 8;
            let mut len = f & 3;
            while f & 4 != 0 {
                f = lens.read(&mut bits)?;
                len = len.checked_mul(4)? | (f & 3);
            }
            let mut off = 0usize;
            for _ in 0..k / 8 + 1 {
                off = off << 3 | dists.read(&mut bits)?;
            }
            off += 1;
            len += if off >= 512 { 3 } else { 2 };
            // The distance is to the end of the copied piece, so a copy never reaches into itself.
            let from = out.len().checked_sub(off + len - 1)?;
            if len > end - out.len() {
                return None;
            }
            out.extend_from_within(from..from + len);
        }
    }
    out.drain(..PRELOAD);
    if !runs {
        return Some(out);
    }
    // Runs of one byte: the first byte is the mark; mark, count, byte. A count of 0 is the mark itself.
    let mut it = out.into_iter();
    let mark = it.next()?;
    let mut plain = Vec::new();
    while let Some(b) = it.next() {
        if b != mark {
            plain.push(b);
            continue;
        }
        match it.next()? {
            0 => plain.push(mark),
            n => {
                let v = it.next()?;
                plain.extend(std::iter::repeat_n(v, n.into()));
            }
        }
        if plain.len() > FONT_BYTES_MAX {
            return None;
        }
    }
    Some(plain)
}

const PRELOAD: usize = 2 * 32 * 96 + 4 * 256;

/// Big-endian numbers from a table.
struct In<'a> {
    b: &'a [u8],
    at: usize,
}

impl In<'_> {
    fn u8(&mut self) -> Option<u8> {
        self.at += 1;
        self.b.get(self.at - 1).copied()
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes([self.u8()?, self.u8()?]))
    }

    fn i16(&mut self) -> Option<i16> {
        self.u16().map(|v| v as i16)
    }

    /// A small number in one byte, a larger one in two or three.
    fn short(&mut self) -> Option<u16> {
        match self.u8()? {
            253 => self.u16(),
            254 => Some(506 + u16::from(self.u8()?)),
            255 => Some(253 + u16::from(self.u8()?)),
            v => Some(v.into()),
        }
    }
}

/// Undoes MicroType Express: the packed tables of block 1 as a TrueType file without hinting.
fn from_mtx(b: &[u8]) -> Option<Vec<u8>> {
    let u24 = |i: usize| b.get(i..i + 3).map(|v| usize::from(v[0]) << 16 | usize::from(v[1]) << 8 | usize::from(v[2]));
    let first = unpack(b.get(10..u24(4)?.min(b.len()))?, *b.first()?)?;
    let mut tables = tables_of(&first)?;
    let of = |l: &[(u32, Vec<u8>)], n: &[u8; 4]| l.iter().find(|(t, _)| *t == u32::from_be_bytes(*n)).map(|(_, b)| b.clone());
    let glyphs = usize::from(In { b: &of(&tables, b"maxp")?, at: 4 }.u16()?);
    if let Some(packed) = of(&tables, b"glyf") {
        let (glyf, places) = unpack_glyphs(&packed, glyphs)?;
        let long = glyf.len() > 0x1_FFFE;
        let loca: Vec<u8> = places.iter().flat_map(|p| if long { (*p as u32).to_be_bytes().to_vec() } else { ((*p / 2) as u16).to_be_bytes().to_vec() }).collect();
        for (t, data) in &mut tables {
            match &t.to_be_bytes() {
                b"glyf" => *data = glyf.clone(),
                b"loca" => *data = loca.clone(),
                b"head" => *data.get_mut(51)? = u8::from(long),
                _ => {}
            }
        }
        if of(&tables, b"loca").is_none() {
            tables.push((u32::from_be_bytes(*b"loca"), loca));
        }
    }
    // The hinting is gone, so its tables and the limits in maxp are not true any more.
    tables.retain(|(t, _)| ![b"cvt ", b"fpgm", b"prep", b"hdmx", b"VDMX", b"LTSH"].contains(&&t.to_be_bytes()));
    Some(file_of(first.get(..4)?, tables))
}

/// The points and contours of all glyphs in the usual form, and where each glyph starts.
fn unpack_glyphs(b: &[u8], count: usize) -> Option<(Vec<u8>, Vec<usize>)> {
    let mut r = In { b, at: 0 };
    let mut out: Vec<u8> = Vec::with_capacity(b.len() * 2);
    let mut places = Vec::with_capacity(count + 1);
    for _ in 0..count {
        places.push(out.len());
        let mut contours = r.i16()?;
        if contours == 0 {
            continue;
        }
        if contours < 0 {
            // A glyph made of other glyphs.
            out.extend(contours.to_be_bytes());
            for _ in 0..4 {
                out.extend(r.u16()?.to_be_bytes());
            }
            let mut hints = false;
            loop {
                let flags = r.u16()?;
                hints |= flags & 0x100 != 0;
                out.extend((flags & !0x100).to_be_bytes());
                let more = 2 + if flags & 1 != 0 { 4 } else { 2 } + if flags & 8 != 0 { 2 } else if flags & 0x40 != 0 { 4 } else if flags & 0x80 != 0 { 8 } else { 0 };
                for _ in 0..more {
                    out.push(r.u8()?);
                }
                if flags & 0x20 == 0 {
                    break;
                }
            }
            if hints {
                r.short()?;
                r.short()?;
            }
        } else {
            let mut own: Option<[i16; 4]> = None;
            if contours == 0x7FFF {
                contours = r.i16()?;
                own = Some([r.i16()?, r.i16()?, r.i16()?, r.i16()?]);
            }
            let mut ends: Vec<u16> = Vec::new();
            for k in 0..contours.max(0) {
                let v = r.short()?;
                ends.push(if k == 0 { v } else { ends.last()?.checked_add(v)? });
            }
            let points = ends.last().map_or(0, |e| usize::from(*e) + 1);
            let flags: Vec<u8> = (0..points).map(|_| r.u8()).collect::<Option<_>>()?;
            let (mut x, mut y) = (0i32, 0i32);
            let mut steps: Vec<(i16, i16)> = Vec::with_capacity(points);
            let mut all = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
            for f in &flags {
                let (dx, dy) = step(f & 0x7F, &mut r)?;
                x += dx;
                y += dy;
                all = [all[0].min(x), all[1].min(y), all[2].max(x), all[3].max(y)];
                steps.push((dx as i16, dy as i16));
            }
            r.short()?;
            r.short()?;
            if points == 0 {
                continue;
            }
            out.extend(contours.to_be_bytes());
            own.unwrap_or(all.map(|v| v as i16)).iter().for_each(|v| out.extend(v.to_be_bytes()));
            ends.iter().for_each(|e| out.extend(e.to_be_bytes()));
            out.extend([0, 0]);
            // Points as words, with one flag byte each: larger than needed, but right and simple.
            for (f, (dx, dy)) in flags.iter().zip(&steps) {
                let on = u8::from(f & 0x80 == 0);
                let (sx, sy) = (dx.unsigned_abs() < 256, dy.unsigned_abs() < 256);
                let x = if *dx == 0 { 0x10 } else if sx { 0x02 | if *dx > 0 { 0x10 } else { 0 } } else { 0 };
                let y = if *dy == 0 { 0x20 } else if sy { 0x04 | if *dy > 0 { 0x20 } else { 0 } } else { 0 };
                out.push(on | x | y);
            }
            for d in steps.iter().map(|s| s.0).chain(steps.iter().map(|s| s.1)).filter(|d| *d != 0) {
                if d.unsigned_abs() < 256 { out.push(d.unsigned_abs() as u8) } else { out.extend(d.to_be_bytes()) }
            }
        }
        while out.len() % 4 != 0 {
            out.push(0);
        }
        if out.len() > FONT_BYTES_MAX {
            return None;
        }
    }
    places.push(out.len());
    Some((out, places))
}

/// The way to the next point, from its flag and one to four bytes.
fn step(f: u8, r: &mut In) -> Option<(i32, i32)> {
    let f = i32::from(f);
    let sign = |on: i32, v: i32| if on & 1 == 1 { v } else { -v };
    let mut b = || r.u8().map(i32::from);
    Some(match f {
        0..=9 => (0, sign(f, (f / 2) * 256 + b()?)),
        10..=19 => (sign(f, ((f - 10) / 2) * 256 + b()?), 0),
        20..=83 => {
            let (k, v) = (f - 20, b()?);
            (sign(k, 1 + 16 * (k / 16) + (v >> 4)), sign(k / 2, 1 + 16 * (k / 4 % 4) + (v & 15)))
        }
        84..=119 => {
            let k = f - 84;
            (sign(k, 1 + 256 * (k / 12) + b()?), sign(k / 2, 1 + 256 * (k / 4 % 3) + b()?))
        }
        120..=123 => {
            let v = b()? << 16 | b()? << 8 | b()?;
            (sign(f, v >> 12), sign(f / 2, v & 0xFFF))
        }
        _ => {
            let x = b()? << 8 | b()?;
            (sign(f, x), sign(f / 2, b()? << 8 | b()?))
        }
    })
}

// -------------------------------------------------------------------- tables

/// The tables of a font file by tag. A table that reaches past the end is cut.
fn tables_of(b: &[u8]) -> Option<Vec<(u32, Vec<u8>)>> {
    let n = usize::from(In { b, at: 4 }.u16()?);
    let at = |i: usize| b.get(i..i + 4).map(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]));
    (0..n.min(80))
        .map(|i| {
            let r = 12 + 16 * i;
            let (from, len) = (at(r + 8)? as usize, at(r + 12)? as usize);
            Some((at(r)?, b.get(from.min(b.len())..from.saturating_add(len).min(b.len()))?.to_vec()))
        })
        .collect()
}

fn sum(b: &[u8]) -> u32 {
    b.chunks(4).fold(0u32, |s, c| s.wrapping_add(c.iter().enumerate().fold(0, |v, (i, x)| v | u32::from(*x) << (24 - 8 * i))))
}

/// A font file of these tables, with its checksums.
fn file_of(kind: &[u8], mut tables: Vec<(u32, Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|t| t.0);
    tables.dedup_by_key(|t| t.0);
    let n = tables.len() as u16;
    let top = n.checked_ilog2().unwrap_or(0) as u16;
    let mut out = kind.to_vec();
    for v in [n, 16 << top, top, (16 * n).saturating_sub(16 << top)] {
        out.extend(v.to_be_bytes());
    }
    let mut at = 12 + 16 * tables.len();
    let mut head = None;
    for (t, b) in &mut tables {
        if t.to_be_bytes() == *b"head" && b.len() >= 12 {
            b[8..12].fill(0);
            head = Some(at + 8);
        }
        for v in [*t, sum(b), at as u32, b.len() as u32] {
            out.extend(v.to_be_bytes());
        }
        at += b.len().next_multiple_of(4);
    }
    for (_, b) in &tables {
        out.extend(b);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    if let Some(h) = head {
        let v = 0xB1B0_AFBAu32.wrapping_sub(sum(&out));
        out[h..h + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

/// The font with this family name, weight and slant in its tables. A file can call a font by a name that the font itself
/// does not have ("Inter SemiBold" for a cut of "Inter"), and the system finds fonts by the name inside them.
pub fn with_name(data: &[u8], family: &str, bold: bool, italic: bool) -> Vec<u8> {
    let made = || -> Option<Vec<u8>> {
        if data.starts_with(b"ttcf") {
            return None;
        }
        let mut tables = tables_of(data)?;
        let style = match (bold, italic) {
            (false, false) => "Regular",
            (true, false) => "Bold",
            (false, true) => "Italic",
            (true, true) => "Bold Italic",
        };
        let full = if style == "Regular" { family.to_string() } else { format!("{family} {style}") };
        let post: String = full.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let names = [(1u16, family), (2, style), (3, full.as_str()), (4, full.as_str()), (6, post.as_str())];
        let (mut list, mut text) = (Vec::new(), Vec::new());
        for (id, s) in names {
            let b: Vec<u8> = s.encode_utf16().flat_map(u16::to_be_bytes).collect();
            for v in [3u16, 1, 0x409, id, b.len() as u16, text.len() as u16] {
                list.extend(v.to_be_bytes());
            }
            text.extend(b);
        }
        let mut name: Vec<u8> = [0u16, names.len() as u16, 6 + 12 * names.len() as u16].iter().flat_map(|v| v.to_be_bytes()).collect();
        name.extend(list);
        name.extend(text);
        tables.retain(|(t, _)| t.to_be_bytes() != *b"name");
        tables.push((u32::from_be_bytes(*b"name"), name));
        for (t, b) in &mut tables {
            match &t.to_be_bytes() {
                b"OS/2" if b.len() >= 64 => {
                    b[4..6].copy_from_slice(&(if bold { 700u16 } else { 400 }).to_be_bytes());
                    let old = u16::from_be_bytes([b[62], b[63]]) & !0x0261;
                    let new = old | u16::from(italic) | if bold { 0x20 } else { 0 } | if bold || italic { 0 } else { 0x40 };
                    b[62..64].copy_from_slice(&new.to_be_bytes());
                }
                b"head" if b.len() >= 46 => b[45] = b[45] & !3 | u8::from(bold) | u8::from(italic) << 1,
                _ => {}
            }
        }
        // A font with axes would show its default cut; the styles of the axes have names of their own.
        Some(file_of(data.get(..4)?, tables))
    };
    made().unwrap_or_else(|| data.to_vec())
}

// -------------------------------------------------------------------- fonts of a package

/// The fonts that a presentation or an OpenDocument file carries, ready for use. `part` gives a part of the package.
pub(crate) fn in_package(part: &dyn Fn(&str) -> Option<Vec<u8>>) -> Vec<DocFont> {
    let mut out: Vec<DocFont> = Vec::new();
    let mut add = |family: &str, bold: bool, italic: bool, b: &dyn Fn() -> Option<Vec<u8>>| {
        let known = |l: &[DocFont]| l.iter().any(|f| f.family == family && f.bold == bold && f.italic == italic);
        if family.is_empty() || out.len() >= FONTS_MAX || known(&out) {
            return;
        }
        let Some(b) = b().filter(|b| b.len() <= FONT_BYTES_MAX) else { return };
        if let Some(data) = if is_font(&b) { Some(b) } else { from_eot(&b) } {
            out.push(DocFont { family: family.to_string(), bold, italic, data });
        }
    };
    if let Some(p) = part("ppt/presentation.xml").and_then(|b| xml::parse_lenient(&b).ok()) {
        let rels = part("ppt/_rels/presentation.xml.rels").and_then(|b| xml::parse_lenient(&b).ok()).unwrap_or_default();
        for f in p.all_local("embeddedFont") {
            let Some(family) = f.all_local("font").first().and_then(|n| n.attr("typeface")) else { continue };
            for (tag, bold, italic) in [("regular", false, false), ("bold", true, false), ("italic", false, true), ("boldItalic", true, true)] {
                let id = f.children.iter().find(|c| c.name.rsplit(':').next() == Some(tag)).and_then(|c| c.attr_local("id"));
                let target = rels.all_local("Relationship").into_iter().find(|r| id.is_some() && r.attr("Id") == id).and_then(|r| r.attr("Target"));
                let Some(t) = target else { continue };
                add(family, bold, italic, &|| part(&t.strip_prefix('/').map_or(format!("ppt/{t}"), str::to_string)));
            }
        }
    }
    for n in ["styles.xml", "content.xml"] {
        let Some(x) = part(n).filter(|b| find(b, b"font-face-uri")).and_then(|b| xml::parse_lenient(&b).ok()) else { continue };
        for f in x.all("style:font-face") {
            let family = f.attr("svg:font-family").or(f.attr("style:name")).unwrap_or("").trim_matches(['\'', '"']);
            for u in f.all("svg:font-face-uri") {
                let Some(b) = u.attr("xlink:href").and_then(|h| part(h.trim_start_matches("./"))) else { continue };
                let own = style_of(&b);
                let bold = u.attr("loext:font-weight").map_or(own.0, |v| v == "bold");
                let italic = u.attr("loext:font-style").map_or(own.1, |v| v != "normal");
                add(family, bold, italic, &|| Some(b.clone()));
            }
        }
    }
    out
}

/// The fonts of a presentation or an OpenDocument package from its bytes. Only the parts that hold fonts are unpacked.
pub fn in_zip(bytes: &[u8]) -> Vec<DocFont> {
    use std::io::Read;
    let Ok(z) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else { return Vec::new() };
    let z = std::cell::RefCell::new(z);
    in_package(&|name| {
        let mut z = z.borrow_mut();
        let mut out = Vec::new();
        z.by_name(name).ok()?.take(PART_MAX).read_to_end(&mut out).ok()?;
        Some(out)
    })
}

fn find(b: &[u8], what: &[u8]) -> bool {
    b.windows(what.len()).any(|w| w == what)
}

/// Whether a font file says that it is bold, and italic.
fn style_of(b: &[u8]) -> (bool, bool) {
    let v = tables_of(b).and_then(|t| t.into_iter().find(|(t, _)| t.to_be_bytes() == *b"OS/2")).and_then(|(_, b)| In { b: &b, at: 62 }.u16()).unwrap_or(0);
    (v & 0x20 != 0, v & 1 != 0)
}
