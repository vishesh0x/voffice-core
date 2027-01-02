//! Legacy binary Office readers (read-only, as the Kotlin `Legacy.kt` / `PptRead.kt` were): the OLE2 / Compound File
//! container, Word 97-2003 (.doc, and .wps by the same route), Excel 97-2003 (.xls, BIFF8) and PowerPoint 97-2003
//! (.ppt: an outline of titles and bodies, and the full deck of shapes the slide editor opens). Saving writes a
//! modern copy, so there are no writers here.
//!
//! A faithful port: offsets, caps and fallbacks match the Kotlin readers, including where a corrupt file is read
//! partially instead of refused. Where Kotlin threw an index error (which the app turned into "this file is
//! damaged"), these return `Err` with a message instead. Text is decoded as Java's charset decoders decode it
//! (unpaired surrogates and the five undefined Windows-1252 bytes become U+FFFD); the .doc reader and the .ppt
//! style runs count UTF-16 code units, as the Kotlin strings did.

use crate::doc::{kt, Doc, Looks, PStyle, Para, Run};
use crate::sheet::{CellFmt, Sheet};
use crate::value::Value;
use crate::slides::model::{Deck, Picture, SLine, SShape, SlideM};
use std::collections::{BTreeMap, HashMap};

// ---------------------------------------------------------------- small helpers

/// A little-endian u16 as the Kotlin readers read it (an `Int` 0..=65535); `None` past the end.
fn u16_at(b: &[u8], o: usize) -> Option<i32> {
    Some(*b.get(o)? as i32 | ((*b.get(o + 1)? as i32) << 8))
}

/// A little-endian i32; `None` past the end.
fn i32_at(b: &[u8], o: usize) -> Option<i32> {
    Some(u16_at(b, o)? | (u16_at(b, o + 2)? << 16))
}

/// Windows-1252 as Java decodes it (the five undefined bytes become U+FFFD).
fn cp1252(b: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
        '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{FFFD}', '\u{017D}', '\u{FFFD}',
        '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
        '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{FFFD}', '\u{017E}', '\u{0178}',
    ];
    b.iter().map(|&x| if (0x80..=0x9F).contains(&x) { HIGH[(x - 0x80) as usize] } else { x as char }).collect()
}

/// ISO-8859-1: each byte is the code point of the same value.
fn latin1(b: &[u8]) -> String {
    b.iter().map(|&x| x as char).collect()
}

/// UTF-16LE as Java decodes it: unpaired surrogates and a trailing odd byte become U+FFFD.
fn utf16le(b: &[u8]) -> String {
    let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let mut s = String::from_utf16_lossy(&units);
    if b.len() % 2 == 1 {
        s.push('\u{FFFD}');
    }
    s
}

/// Kotlin `Char.isWhitespace()`: Java's whitespace plus the Unicode space / line / paragraph separators
/// (so a non-breaking space trims, and U+0085 does not).
fn kt_ws(c: char) -> bool {
    matches!(c, '\u{9}'..='\u{D}' | '\u{1C}'..='\u{1F}' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

/// Kotlin `String.trim()`.
fn kt_trim(s: &str) -> &str {
    s.trim_matches(kt_ws)
}

/// Kotlin `String.isBlank()`.
fn kt_blank(s: &str) -> bool {
    s.chars().all(kt_ws)
}

// ---------------------------------------------------------------- OLE2 / Compound File

struct Ent {
    name: String,
    /// The folders that hold it and its name ("Macros/VBA/dir").
    path: String,
    kind: i8,
    start: i32,
    size: i32,
}

/// Minimal OLE2 / Compound File reader (enough to pull streams out of .doc / .xls / .ppt).
pub struct Cfb {
    b: Vec<u8>,
    ssz: usize,
    msz: usize,
    cutoff: i32,
    fat: Vec<i32>,
    mini_fat: Vec<i32>,
    mini: Vec<u8>,
    ents: Vec<Ent>,
    /// How many of `ents`, from the first, stand at the top of the file.
    own: usize,
}

impl Cfb {
    pub fn new(b: Vec<u8>) -> Result<Cfb, String> {
        if b.len() < 512 || b[0] != 0xD0 || b[1] != 0xCF {
            return Err("Not a legacy Office file".into());
        }
        let broken = || "Broken legacy Office file".to_string();
        // The format allows 512- or 4096-byte sectors and 64-byte mini sectors only; anything else is corrupt (or hostile).
        let s_shift = u16_at(&b, 0x1E).ok_or_else(broken)?;
        let m_shift = u16_at(&b, 0x20).ok_or_else(broken)?;
        if s_shift != 9 && s_shift != 12 || m_shift != 6 {
            return Err("Unsupported legacy Office file".into());
        }
        let ssz = 1usize << s_shift;
        let msz = 1usize << m_shift;
        let sectors = b.len() / ssz; // upper bound for the length of any valid chain
        let dir_start = i32_at(&b, 0x30).ok_or_else(broken)?;
        let cutoff = i32_at(&b, 0x38).ok_or_else(broken)?;
        let mini_start = i32_at(&b, 0x3C).ok_or_else(broken)?;
        let n_difat = i32_at(&b, 0x48).ok_or_else(broken)?;
        let mut fat_secs: Vec<i32> = Vec::new();
        for i in 0..109 {
            let s = i32_at(&b, 0x4C + i * 4).ok_or_else(broken)?;
            if s >= 0 {
                fat_secs.push(s);
            }
        }
        let mut d = i32_at(&b, 0x44).ok_or_else(broken)?;
        let mut guard: i64 = 0;
        while d >= 0 && guard < (n_difat as i64).min(sectors as i64) + 1 {
            guard += 1;
            let off = (d as i64 + 1) * ssz as i64;
            if off + ssz as i64 > b.len() as i64 {
                break;
            }
            let off = off as usize;
            for i in 0..ssz / 4 - 1 {
                let s = i32_at(&b, off + i * 4).ok_or_else(broken)?;
                if s >= 0 {
                    fat_secs.push(s);
                }
            }
            d = i32_at(&b, off + ssz - 4).ok_or_else(broken)?;
        }
        // Only the first `sectors` FAT entries can ever be followed (a chain step to a sector past the file ends
        // the chain), so stop there: a hostile DIFAT naming the same FAT sector over and over cannot expand the
        // table without bound, and every chain reads exactly as it did uncapped.
        let mut fat: Vec<i32> = Vec::new();
        for s in fat_secs {
            if fat.len() >= sectors {
                break;
            }
            let off = (s as i64 + 1) * ssz as i64;
            if off + ssz as i64 > b.len() as i64 {
                continue;
            }
            let off = off as usize;
            for i in 0..ssz / 4 {
                if fat.len() >= sectors {
                    break;
                }
                fat.push(i32_at(&b, off + i * 4).ok_or_else(broken)?);
            }
        }
        let mut cfb = Cfb { b, ssz, msz, cutoff, fat, mini_fat: Vec::new(), mini: Vec::new(), ents: Vec::new(), own: 0 };
        let dir = cfb.chain(dir_start);
        let mut next: Vec<[i32; 3]> = Vec::new();
        for o in 0..dir.len() / 128 {
            let e = o * 128;
            let nl = u16_at(&dir, e + 0x40).unwrap_or(0).clamp(0, 64) as usize;
            let name = utf16le(&dir[e..e + nl.saturating_sub(2)]);
            let di = |x: usize| i32_at(&dir, e + x).unwrap_or(0);
            cfb.ents.push(Ent { name, path: String::new(), kind: dir[e + 0x42] as i8, start: di(0x74), size: di(0x78) });
            next.push([di(0x44), di(0x48), di(0x4C)]);
        }
        // The streams of the document itself come first: a document in it has streams with the same names.
        if let Some(root) = cfb.ents.iter().position(|e| e.kind == 5) {
            let mut seen = vec![false; next.len()];
            let mut todo = vec![(next[root][2], String::new())];
            while let Some((k, folder)) = todo.pop() {
                let Some(k) = usize::try_from(k).ok().filter(|k| seen.get(*k) == Some(&false)) else { continue };
                seen[k] = true;
                cfb.ents[k].path = format!("{folder}{}", cfb.ents[k].name);
                if folder.len() < 2_000 {
                    todo.push((next[k][2], format!("{}/", cfb.ents[k].path)));
                }
                todo.extend([(next[k][0], folder.clone()), (next[k][1], folder)]);
            }
            let mut own = vec![false; next.len()];
            let mut todo = vec![next[root][2]];
            while let Some(k) = todo.pop().and_then(|k| usize::try_from(k).ok()) {
                if own.get(k) == Some(&false) {
                    own[k] = true;
                    todo.extend(next[k][..2].iter().filter(|k| **k >= 0));
                }
            }
            let mut k = 0;
            let (mut first, mut rest) = (Vec::new(), Vec::new());
            for e in std::mem::take(&mut cfb.ents) {
                if own[k] { first.push(e) } else { rest.push(e) }
                k += 1;
            }
            cfb.own = first.len();
            first.append(&mut rest);
            cfb.ents = first;
        }
        if let Some(root) = cfb.ents.iter().find(|e| e.kind == 5) {
            let start = root.start;
            cfb.mini = cfb.chain(start);
        }
        let mf = cfb.chain(mini_start);
        cfb.mini_fat = (0..mf.len() / 4).map(|k| i32_at(&mf, k * 4).unwrap_or(0)).collect();
        Ok(cfb)
    }

    /// Follows a sector chain. Each sector is visited at most once, so a looping chain in a corrupt file cannot grow without bound.
    fn chain(&self, start: i32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut seen = vec![false; self.fat.len()];
        let mut s = start;
        while s >= 0 && (s as usize) < self.fat.len() && !seen[s as usize] {
            seen[s as usize] = true;
            let off = (s as i64 + 1) * self.ssz as i64;
            if off >= self.b.len() as i64 {
                break;
            }
            let off = off as usize;
            let take = self.ssz.min(self.b.len() - off);
            out.extend_from_slice(&self.b[off..off + take]);
            s = self.fat[s as usize];
        }
        out
    }

    /// Whether the document itself has a stream called `name`, not only a document in it.
    pub fn has_own(&self, name: &str) -> bool {
        self.ents[..self.own].iter().any(|e| e.kind == 2 && e.name.eq_ignore_ascii_case(name))
    }

    /// The stream called `name` and true when all its bytes are in the file (false when the file is cut short).
    pub fn open_checked(&self, name: &str) -> Option<(Vec<u8>, bool)> {
        let size = self.ents.iter().find(|e| e.kind == 2 && e.name.to_lowercase() == name.to_lowercase())?.size;
        let out = self.open(name)?;
        let full = size < 0 || out.len() >= size as usize;
        Some((out, full))
    }

    /// The sectors that start a chain: in use, and named by no other FAT entry. A lost directory named these.
    fn chain_heads(&self) -> Vec<i32> {
        let n = self.fat.len().min(self.b.len() / self.ssz);
        let mut pointed = vec![false; n];
        for &v in &self.fat[..n] {
            if v >= 0 && (v as usize) < n {
                pointed[v as usize] = true;
            }
        }
        // -1 is a free sector, -3 a FAT sector, -4 a DIFAT sector.
        (0..n).filter(|&s| !pointed[s] && self.fat[s] != -1 && self.fat[s] != -3 && self.fat[s] != -4).map(|s| s as i32).collect()
    }

    /// The stream that starts at sector `s`: its FAT chain, or the rest of the file when the FAT does not name it.
    fn stream_at(&self, s: usize) -> Vec<u8> {
        let out = if s < self.fat.len() { self.chain(s as i32) } else { Vec::new() };
        if !out.is_empty() {
            return out;
        }
        let off = (s + 1) * self.ssz;
        self.b.get(off..).map(|r| r.to_vec()).unwrap_or_default()
    }

    /// A Word text stream found without the directory (a file cut short loses the directory, which is often last):
    /// the first sector that starts with a Word 6, 95 or 97-2003 file header. A stream under 4 KB is in the mini
    /// stream, whose root entry was in the directory too: then each chain is searched at 64-byte steps, and the
    /// mini FAT (named by the file header) gives the rest of the stream.
    fn find_word_stream(&self) -> Option<(usize, Vec<u8>)> {
        fn is_fib(b: &[u8], off: usize) -> bool {
            let (Some(id), Some(nfib)) = (u16_at(b, off), u16_at(b, off + 2)) else { return false };
            let ok = match id {
                0xA5EC => (0x00C1..=0x0200).contains(&nfib),
                0xA5DC => (101..=105).contains(&nfib),
                _ => false,
            };
            // fcMin and fcMac: the text starts after the header and does not end before it starts.
            let (Some(lo), Some(hi)) = (i32_at(b, off + 0x18), i32_at(b, off + 0x1C)) else { return false };
            ok && lo >= 0x100 && hi >= lo
        }
        let sectors = self.b.len() / self.ssz;
        if let Some(s) = (0..sectors.saturating_sub(1)).find(|&s| is_fib(&self.b, (s + 1) * self.ssz)) {
            return Some((s, self.stream_at(s)));
        }
        for h in self.chain_heads() {
            let data = self.chain(h);
            let Some(off) = (0..data.len()).step_by(self.msz).find(|&o| is_fib(&data, o)) else { continue };
            let mut out = Vec::new();
            let mut seen = vec![false; self.mini_fat.len()];
            let mut m = (off / self.msz) as i32;
            while m >= 0 && (m as usize) < self.mini_fat.len() && !seen[m as usize] {
                seen[m as usize] = true;
                let at = m as usize * self.msz;
                let Some(chunk) = data.get(at..(at + self.msz).min(data.len())) else { break };
                out.extend_from_slice(chunk);
                m = self.mini_fat[m as usize];
            }
            if out.len() < 0x200 {
                out = data[off..].to_vec();
            }
            return Some((usize::MAX, out));
        }
        let off = (self.ssz..self.b.len()).step_by(self.msz).find(|&o| is_fib(&self.b, o))?;
        Some((usize::MAX, self.b[off..].to_vec()))
    }

    /// The table stream found without the directory: a chain whose bytes at `fc_clx` hold a piece table
    /// of exactly `lcb_clx` bytes.
    fn find_table_stream(&self, not: usize, fc_clx: i32, lcb_clx: i32) -> Option<Vec<u8>> {
        if fc_clx <= 0 || lcb_clx < 21 {
            return None;
        }
        self.chain_heads().into_iter().filter(|&s| s as usize != not).find_map(|s| {
            let t = self.chain(s);
            let end = clx_end(&t, fc_clx as usize)?;
            if end - fc_clx as usize == lcb_clx as usize { Some(t) } else { None }
        })
    }

    /// The sectors of a chain, as places in the file.
    fn places(&self, start: i32) -> Vec<usize> {
        let mut out = Vec::new();
        let mut seen = vec![false; self.fat.len()];
        let mut s = start;
        while s >= 0 && (s as usize) < self.fat.len() && !seen[s as usize] {
            seen[s as usize] = true;
            out.push((s as usize + 1) * self.ssz);
            s = self.fat[s as usize];
        }
        out
    }

    /// Writes new bytes over a stream, which keeps its length.
    pub(crate) fn put(&mut self, name: &str, data: &[u8]) {
        let Some(e) = self.ents.iter().find(|e| e.kind == 2 && e.name.eq_ignore_ascii_case(name)) else { return };
        let small = e.size < self.cutoff;
        let places = if small {
            // A small stream is in parts of the stream of the root.
            let root = self.ents.iter().find(|e| e.kind == 5).map_or(Vec::new(), |r| self.places(r.start));
            let mut out = Vec::new();
            let mut seen = vec![false; self.mini_fat.len()];
            let mut s = e.start;
            while s >= 0 && (s as usize) < self.mini_fat.len() && !seen[s as usize] {
                seen[s as usize] = true;
                let at = s as usize * self.msz;
                let Some(p) = root.get(at / self.ssz) else { break };
                out.push(p + at % self.ssz);
                s = self.mini_fat[s as usize];
            }
            out
        } else {
            self.places(e.start)
        };
        for (at, part) in places.into_iter().zip(data.chunks(if small { self.msz } else { self.ssz })) {
            if let Some(b) = self.b.get_mut(at..) {
                let n = part.len().min(b.len());
                b[..n].copy_from_slice(&part[..n]);
            }
        }
    }

    /// The whole file.
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.b
    }

    /// The stream called `name` (without case), or `None` when the file has no such stream.
    pub fn open(&self, name: &str) -> Option<Vec<u8>> {
        self.stream(self.ents.iter().find(|e| e.kind == 2 && e.name.to_lowercase() == name.to_lowercase())?)
    }

    /// The names of all streams with their folders ("Macros/VBA/dir").
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.ents.iter().filter(|e| e.kind == 2).map(|e| e.path.as_str())
    }

    /// A stream by its name with its folders.
    pub fn open_path(&self, path: &str) -> Option<Vec<u8>> {
        self.stream(self.ents.iter().find(|e| e.kind == 2 && e.path.eq_ignore_ascii_case(path))?)
    }

    fn stream(&self, e: &Ent) -> Option<Vec<u8>> {
        if e.size < 0 {
            return None;
        }
        if e.size < self.cutoff {
            let mut out = Vec::new();
            let mut seen = vec![false; self.mini_fat.len()];
            let mut s = e.start;
            while s >= 0 && (s as usize) < self.mini_fat.len() && !seen[s as usize] {
                seen[s as usize] = true;
                let off = s as i64 * self.msz as i64;
                if off >= self.mini.len() as i64 {
                    break;
                }
                let off = off as usize;
                let take = self.msz.min(self.mini.len() - off);
                out.extend_from_slice(&self.mini[off..off + take]);
                s = self.mini_fat[s as usize];
            }
            out.truncate((e.size as usize).min(out.len()));
            return Some(out);
        }
        let mut out = self.chain(e.start);
        out.truncate((e.size as usize).min(out.len()));
        Some(out)
    }
}

// ---------------------------------------------------------------- .doc

/// Upper bound on the text taken from one .doc file (about 20 MB of UTF-16), far above any real document.
const MAX_DOC_CHARS: i32 = 10_000_000;

/// A piece of the document text: where it lands (UTF-16 units), where its bytes are, and its bytes per character.
struct Piece {
    cp_start: usize,
    cp_end: usize,
    byte_start: i64,
    bytes_per_char: i64,
}

/// The end of a piece table (Clx) that starts at `pos`: the grpprl entries (type 1) and then one Pcdt (type 2)
/// whose PlcPcd is whole. None when the bytes there are not a piece table.
fn clx_end(tbl: &[u8], mut pos: usize) -> Option<usize> {
    while *tbl.get(pos)? == 1 {
        pos += 3 + u16_at(tbl, pos + 1)? as usize;
    }
    if *tbl.get(pos)? != 2 {
        return None;
    }
    let lcb = i32_at(tbl, pos + 1)?;
    if lcb < 16 || (lcb - 4) % 12 != 0 || pos as i64 + 5 + lcb as i64 > tbl.len() as i64 {
        return None;
    }
    if i32_at(tbl, pos + 5)? != 0 {
        return None;
    }
    Some(pos + 5 + lcb as usize)
}

/// Reads a Word document: Word 97-2003, or Word 6 and Word 95. Paragraphs of runs with bold / italic / underline.
/// A file cut short gives the text that is left, marked damaged.
pub fn read_doc(bytes: &[u8]) -> Result<Doc, String> {
    if matches!(u16_at(bytes, 0), Some(0xA59B | 0xA5DB)) {
        return read_doc2(bytes);
    }
    let cfb = Cfb::new(bytes.to_vec())?;
    let mut damaged = false;
    let mut wd_sector = usize::MAX;
    let wd = match cfb.open_checked("WordDocument") {
        Some((w, full)) => {
            damaged |= !full;
            w
        }
        None => {
            // With no directory left (the file is cut short), say that it is damaged, not that it is another kind of file.
            let lost = !cfb.ents.iter().any(|e| e.kind == 5);
            let (s, w) = cfb.find_word_stream().ok_or(if lost { DOC_DAMAGED } else { "Not a Word document" })?;
            damaged = true;
            wd_sector = s;
            w
        }
    };
    let broken = || "Broken Word document".to_string();
    match u16_at(&wd, 0).ok_or_else(broken)? {
        0xA5EC => {}
        0xA59B | 0xA5DB => return read_doc2(&wd),
        // Word 6 and 95, and those for East Asia.
        0xA5DC | 0xA697 | 0xA699 => {
            let mut d = read_doc6(&wd)?;
            if !d.paras.iter().all(|p| p.text().trim().is_empty()) {
                if let Some(n) = crate::ww8::package(&wd, &wd, &wd).and_then(|p| crate::doc::docx::read_whole(&p, false, true).ok()) {
                    d = n;
                }
            }
            d.damaged |= damaged;
            if damaged && d.paras.iter().all(|p| p.text().trim().is_empty()) {
                return Err(DOC_DAMAGED.into());
            }
            return Ok(d);
        }
        _ => return Err("Unsupported Word version".into()),
    }
    // fEncrypted (a password): the text is encrypted, and reading it would show garbage.
    if u16_at(&wd, 0x0A).ok_or_else(broken)? & 0x0100 != 0 {
        return Err(PASSWORD.into());
    }
    let table_name = if u16_at(&wd, 0x0A).ok_or_else(broken)? & 0x0200 != 0 { "1Table" } else { "0Table" };
    let fc_clx = i32_at(&wd, 0x1A2).ok_or_else(broken)?;
    let lcb_clx = i32_at(&wd, 0x1A6).unwrap_or(0);
    let tbl = match cfb.open_checked(table_name) {
        Some((t, full)) => {
            damaged |= !full;
            Some(t)
        }
        None if damaged => cfb.find_table_stream(wd_sector, fc_clx, lcb_clx),
        None => return Err("Broken Word document".into()),
    };
    // ccpText from the file, capped: pieces may point at the same bytes, so without a cap a crafted file could expand without bound.
    let ccp = i32_at(&wd, 0x4C).ok_or_else(broken)?;
    let limit = if ccp <= 0 { MAX_DOC_CHARS } else { ccp.min(MAX_DOC_CHARS) } as usize;
    let parsed = match &tbl {
        Some(tbl) => doc_pieces(&wd, tbl, fc_clx, limit, damaged),
        None => Err("Unsupported Word document".to_string()),
    };
    let (sb, pieces) = match parsed {
        Ok(v) => v,
        // A damaged file with no piece table left: the text bytes from fcMin to fcMac, as one piece.
        Err(_) if damaged => doc_plain_text(&wd, limit).ok_or(DOC_DAMAGED)?,
        Err(e) => return Err(e),
    };
    // The whole document, with its looks. The simple way below is for files where this finds no text.
    let whole = tbl.as_deref().and_then(|t| crate::ww8::package(&wd, t, &cfb.open("Data").unwrap_or_default()));
    if let Some(mut d) = whole.and_then(|p| crate::doc::docx::read_whole(&p, false, true).ok()).filter(|d| !damaged || d.paras.iter().any(|p| p.table.is_some() || !p.text().trim().is_empty())) {
        d.damaged = damaged;
        return Ok(d);
    }
    let empty: Vec<u8> = Vec::new();
    let flags = doc_char_flags(&wd, tbl.as_deref().unwrap_or(&empty), &pieces, sb.len()).unwrap_or_else(|| vec![0u8; sb.len()]);
    let mut d = doc_from_units(&sb, &flags);
    d.damaged = damaged;
    if damaged && d.paras.iter().all(|p| p.text().trim().is_empty()) {
        return Err(DOC_DAMAGED.into());
    }
    Ok(d)
}

/// The message for a .doc file that is cut short or damaged so that none of its text is left.
pub const DOC_DAMAGED: &str = "This file is damaged and none of its text can be read";

/// The text (UTF-16 units) and pieces of a Word 97-2003 document from its piece table. With `cut`, a piece that
/// runs past the end of a stream cut short keeps the bytes that are left.
fn doc_pieces(wd: &[u8], tbl: &[u8], fc_clx: i32, limit: usize, cut: bool) -> Result<(Vec<u16>, Vec<Piece>), String> {
    let broken = || "Broken Word document".to_string();
    let mut pos = fc_clx as i64;
    if fc_clx <= 0 || fc_clx as i64 >= tbl.len() as i64 {
        return Err("Unsupported Word document".into());
    }
    while pos < tbl.len() as i64 && tbl[pos as usize] == 1 {
        pos += 3 + u16_at(tbl, pos as usize + 1).ok_or_else(broken)? as i64;
    }
    if pos >= tbl.len() as i64 || tbl[pos as usize] != 2 {
        return Err("Unsupported Word document".into());
    }
    let pos = pos as usize;
    let lcb = i32_at(tbl, pos + 1).ok_or_else(broken)?;
    let plc = pos + 5;
    if lcb < 16 || plc as i64 + lcb as i64 > tbl.len() as i64 {
        return Err("Broken Word document".into());
    }
    let n = ((lcb - 4) / 12) as usize;
    // The text as UTF-16 units, as the Kotlin string held it: piece positions and the cap count units.
    let mut sb: Vec<u16> = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    for i in 0..n {
        let cs = i32_at(tbl, plc + 4 * i).ok_or_else(broken)?;
        let ce = i32_at(tbl, plc + 4 * (i + 1)).ok_or_else(broken)?;
        let fc_raw = i32_at(tbl, plc + 4 * (n + 1) + 8 * i + 2).ok_or_else(broken)?;
        let compressed = fc_raw & 0x4000_0000 != 0;
        let fc = (fc_raw & 0x3FFF_FFFF) as i64;
        let mut len = ce.wrapping_sub(cs).max(0) as i64;
        let bpc = if compressed { 1 } else { 2 };
        let o = if compressed { fc / 2 } else { fc };
        if cut && o < wd.len() as i64 && o + len * bpc > wd.len() as i64 {
            len = (wd.len() as i64 - o) / bpc;
        }
        if o + len * bpc <= wd.len() as i64 {
            let bytes = &wd[o as usize..(o + len * bpc) as usize];
            pieces.push(Piece { cp_start: sb.len(), cp_end: sb.len() + len as usize, byte_start: o, bytes_per_char: bpc });
            if compressed {
                sb.extend(cp1252(bytes).encode_utf16());
            } else {
                sb.extend(utf16le(bytes).encode_utf16());
            }
        }
        if sb.len() >= limit {
            break;
        }
    }
    sb.truncate(limit);
    Ok((sb, pieces))
}

/// The text of a Word 97-2003 document with no piece table: the bytes from fcMin to fcMac, UTF-16 when they are
/// two bytes for each character of ccpText, else Windows-1252.
fn doc_plain_text(wd: &[u8], limit: usize) -> Option<(Vec<u16>, Vec<Piece>)> {
    let fc_min = i32_at(wd, 0x18)?.max(0) as usize;
    let fc_mac = (i32_at(wd, 0x1C)?.max(0) as usize).min(wd.len());
    if fc_min >= fc_mac {
        return None;
    }
    let bytes = &wd[fc_min..fc_mac];
    let ccp = i32_at(wd, 0x4C)?.max(0) as usize;
    let wide = bytes.len() + 2 >= 2 * ccp.min(limit).max(1);
    let mut sb: Vec<u16> = if wide { utf16le(bytes).encode_utf16().collect() } else { cp1252(bytes).encode_utf16().collect() };
    sb.truncate(limit.min(if ccp > 0 { ccp } else { usize::MAX }));
    let piece = Piece { cp_start: 0, cp_end: sb.len(), byte_start: fc_min as i64, bytes_per_char: if wide { 2 } else { 1 } };
    Some((sb, vec![piece]))
}

/// Paragraphs of runs from the document text (UTF-16 units) and the bold (1), italic (2), underline (4) and hidden (8) flags
/// of each unit. Field codes are left out; cell marks become tabs.
fn doc_from_units(sb: &[u16], flags: &[u8]) -> Doc {
    let mut out: Vec<u16> = Vec::new();
    let mut out_flags: Vec<u8> = Vec::new();
    let mut in_field = false;
    for (i, &ch) in sb.iter().enumerate() {
        let f = flags.get(i).copied().unwrap_or(0);
        match ch {
            0x0013 => in_field = true,
            0x0014 => in_field = false,
            0x0015 => {}
            _ if in_field => {}
            0x0007 => {
                out.push('\t' as u16);
                out_flags.push(f);
            }
            0x000B => {
                out.push(' ' as u16);
                out_flags.push(f);
            }
            0x000D => {
                out.push('\n' as u16);
                out_flags.push(f);
            }
            0x000C => {}
            c if c < 32 && c != '\t' as u16 && c != '\n' as u16 => {}
            c => {
                out.push(c);
                out_flags.push(f);
            }
        }
    }
    // Split into paragraphs, grouping characters with identical bold/italic/underline into runs.
    let mut paras: Vec<Para> = Vec::new();
    let mut start = 0usize;
    loop {
        let end = out[start..].iter().position(|&c| c == '\n' as u16).map(|p| start + p).unwrap_or(out.len());
        let mut runs: Vec<Run> = Vec::new();
        let mut k = start;
        while k < end {
            let f = out_flags[k];
            let mut m = k + 1;
            while m < end && out_flags[m] == f {
                m += 1;
            }
            runs.push(Run {
                text: String::from_utf16_lossy(&out[k..m]),
                b: f & 1 != 0,
                i: f & 2 != 0,
                u: f & 4 != 0,
                hidden: f & 8 != 0,
                ..Run::default()
            });
            k = m;
        }
        paras.push(Para::new(PStyle::Body, runs));
        if end >= out.len() {
            break;
        }
        start = end + 1;
        if start > out.len() {
            break;
        }
    }
    Doc::new(paras, Looks::default_looks())
}

/// The Windows code page of a Word language id (lid), for text whose font names no character set.
pub(crate) fn lid_code_page(lid: i32) -> u32 {
    match lid & 0x3FF {
        0x19 | 0x22 | 0x02 | 0x23 | 0x2F | 0x3F | 0x40 | 0x43 | 0x44 | 0x50 => 1251,
        0x05 | 0x0E | 0x15 | 0x18 | 0x1B | 0x1C | 0x24 => 1250,
        0x1A if lid == 0x0C1A => 1251,
        0x1A => 1250,
        0x08 => 1253,
        0x1F | 0x2C => 1254,
        0x0D => 1255,
        0x01 | 0x20 | 0x29 => 1256,
        0x25 | 0x26 | 0x27 => 1257,
        0x2A => 1258,
        0x1E => 874,
        0x11 => 932,
        0x04 if lid == 0x0404 || lid == 0x0C04 || lid == 0x1404 => 950,
        0x04 => 936,
        0x12 => 949,
        _ => 1252,
    }
}

/// The operand size of a Word 6 / Word 95 sprm (a one-byte code), or None for a code that has a length byte
/// (the caller reads it) or an unknown code.
fn sprm6_size(op: u8) -> Option<usize> {
    Some(match op {
        0 | 82 | 83 => 0,
        65 | 66 | 67 | 71 | 75 | 85..=92 | 94 | 98 | 100 | 102 | 104 | 117 | 118 => 1,
        69 | 72 | 80 | 93 | 96 | 97 | 99 | 101 | 107 | 109 | 110 => 2,
        73 | 95 => 3,
        70 => 4,
        _ => return None,
    })
}

/// The code page of a document before Word 97, where the font of its text says none. Word 1 has the telephone code of a
/// country where later versions have a language.
pub(crate) fn usual_page(b: &[u8]) -> u32 {
    let v = u16_at(b, 6).unwrap_or(0x409);
    if u16_at(b, 0) == Some(0xA59B) && v < 0x400 {
        return match v {
            7 => 1251,
            30 => 1253,
            90 => 1254,
            36 | 42 | 48 => 1250,
            _ => 1252,
        };
    }
    lid_code_page(v)
}

/// Reads a Word 1 or Word 2 document, which is one plain stream.
fn read_doc2(b: &[u8]) -> Result<Doc, String> {
    let d = read_words2(b)?;
    if !d.paras.iter().all(|p| p.text().trim().is_empty()) {
        if let Some(mut n) = crate::ww8::package(b, b, b).and_then(|p| crate::doc::docx::read_whole(&p, false, true).ok()) {
            n.damaged |= d.damaged;
            return Ok(n);
        }
    }
    Ok(d)
}

/// Only the words of such a document, for one without its other parts.
fn read_words2(b: &[u8]) -> Result<Doc, String> {
    let broken = || DOC_DAMAGED.to_string();
    if u16_at(b, 0x0A).ok_or_else(broken)? & 0x0100 != 0 {
        return Err(PASSWORD.into());
    }
    let from = usize::try_from(i32_at(b, 0x18).ok_or_else(broken)?).map_err(|_| broken())?;
    let count = usize::try_from(i32_at(b, 0x34).ok_or_else(broken)?).map_err(|_| broken())?.min(MAX_DOC_CHARS as usize);
    let text = b.get(from..).ok_or_else(broken)?;
    let damaged = text.len() < count;
    let page = usual_page(b);
    // The codes of fields go away, and their results stay.
    let (mut out, mut open) = (String::new(), 0i32);
    for c in &text[..count.min(text.len())] {
        match c {
            0x13 => open += 1,
            0x14 | 0x15 => open = (open - 1).max(0),
            _ if open > 0 => {}
            7 => out.push('\t'),
            9 | 13 => out.push(char::from(*c)),
            11 => out.push('\n'),
            0..=31 => {}
            _ => out.push(crate::doc::codepage::decode(page, *c).unwrap_or(char::from(*c))),
        }
    }
    let paras = out.split('\r').map(|t| Para::new(PStyle::Body, vec![Run { text: t.trim_end_matches('\t').to_string(), ..Run::default() }])).collect();
    let mut d = Doc::new(paras, Looks::default_looks());
    d.damaged = damaged;
    Ok(d)
}

/// Reads a Word 6 or Word 95 document. Its text is 8-bit, in the code page of each run's font (or of the
/// document's language), with the piece table and formats in the WordDocument stream itself.
fn read_doc6(wd: &[u8]) -> Result<Doc, String> {
    let broken = || "Broken Word document".to_string();
    if u16_at(wd, 0x0A).ok_or_else(broken)? & 0x0100 != 0 {
        return Err(PASSWORD.into());
    }
    let fc_min = i32_at(wd, 0x18).ok_or_else(broken)?.max(0) as i64;
    let ccp = i32_at(wd, 0x34).ok_or_else(broken)?;
    let limit = if ccp <= 0 { MAX_DOC_CHARS } else { ccp.min(MAX_DOC_CHARS) } as usize;
    let fc_clx = i32_at(wd, 0x160).unwrap_or(0);
    let lcb_clx = i32_at(wd, 0x164).unwrap_or(0);
    // The pieces: (first character, character count, byte offset). A file that was not fast saved has none,
    // and its text is ccpText bytes from fcMin.
    let mut spans: Vec<(usize, usize, i64)> = Vec::new();
    if lcb_clx > 0 && fc_clx > 0 {
        if let Some(end) = clx_end(wd, fc_clx as usize) {
            let mut pos = fc_clx as usize;
            while wd[pos] == 1 {
                pos += 3 + u16_at(wd, pos + 1).unwrap_or(0) as usize;
            }
            let lcb = i32_at(wd, pos + 1).unwrap_or(0);
            let plc = pos + 5;
            let n = ((lcb - 4) / 12) as usize;
            let _ = end;
            let mut at = 0usize;
            for i in 0..n {
                let cs = i32_at(wd, plc + 4 * i).unwrap_or(0);
                let ce = i32_at(wd, plc + 4 * (i + 1)).unwrap_or(0);
                let fc = i32_at(wd, plc + 4 * (n + 1) + 8 * i + 2).unwrap_or(0) as i64;
                let len = ce.wrapping_sub(cs).max(0) as usize;
                spans.push((at, len, fc));
                at += len;
                if at >= limit {
                    break;
                }
            }
        }
    }
    if spans.is_empty() {
        spans.push((0, limit, fc_min));
    }
    // The bytes of the text, and the byte offset in the stream of each.
    let mut raw: Vec<u8> = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    for &(_, len, fc) in &spans {
        if fc < 0 || fc >= wd.len() as i64 {
            continue;
        }
        let take = len.min(wd.len() - fc as usize).min(limit - raw.len());
        pieces.push(Piece { cp_start: raw.len(), cp_end: raw.len() + take, byte_start: fc, bytes_per_char: 1 });
        raw.extend_from_slice(&wd[fc as usize..fc as usize + take]);
        if raw.len() >= limit {
            break;
        }
    }
    // The character set of each font, from the font table (SttbfFfn: a 2-byte total, then FFN records).
    let mut font_pages: Vec<Option<u32>> = Vec::new();
    if let (Some(ff), Some(lf)) = (i32_at(wd, 0xD0), i32_at(wd, 0xD4)) {
        if ff > 0 && lf > 2 && ff as i64 + lf as i64 <= wd.len() as i64 {
            let tbl = &wd[ff as usize..(ff + lf) as usize];
            let mut p = 2usize;
            while p < tbl.len() && font_pages.len() < 4096 {
                let cb = tbl[p] as usize + 1;
                font_pages.push(tbl.get(p + 4).and_then(|&c| crate::doc::codepage::of_charset(c as i32)));
                p += cb;
            }
        }
    }
    let lid_cp = lid_code_page(u16_at(wd, 0x06).unwrap_or(0x409));
    // Formats of each character: bold, italic, underline and font, from the CHPX pages (bin table of 2-byte page numbers).
    let total = raw.len();
    let mut flags = vec![0u8; total];
    let mut fonts: Vec<u16> = vec![0; total];
    if let (Some(fc), Some(lcb)) = (i32_at(wd, 0xB8), i32_at(wd, 0xBC)) {
        if fc > 0 && lcb >= 6 && fc as i64 + lcb as i64 <= wd.len() as i64 {
            let fc = fc as usize;
            let n = ((lcb - 4) / 6) as usize;
            for k in 0..n {
                let Some(pn) = u16_at(wd, fc + 4 * (n + 1) + 2 * k) else { continue };
                let page = pn as usize * 512;
                if page + 512 > wd.len() {
                    continue;
                }
                let crun = wd[page + 511] as usize;
                for j in 0..crun {
                    let (Some(fs), Some(fe)) = (i32_at(wd, page + 4 * j), i32_at(wd, page + 4 * (j + 1))) else { break };
                    let off = wd.get(page + 4 * (crun + 1) + j).copied().unwrap_or(0) as usize * 2;
                    if off == 0 || off >= 511 {
                        continue;
                    }
                    let cb = wd[page + off] as usize;
                    let mut q = page + off + 1;
                    let end = (q + cb).min(page + 511);
                    let (mut f, mut ftc): (u8, Option<u16>) = (0, None);
                    while q < end {
                        let op = wd[q];
                        q += 1;
                        let size = match sprm6_size(op) {
                            Some(z) => z,
                            None if matches!(op, 68 | 74 | 81 | 103 | 105 | 106 | 108) && q < end => {
                                let z = wd[q] as usize;
                                q += 1;
                                z
                            }
                            None => break,
                        };
                        if q + size > end {
                            break;
                        }
                        let v = if size > 0 { wd[q] } else { 0 };
                        match op {
                            85 => f = if v == 1 { f | 1 } else if v == 0 { f & !1 } else { f },
                            86 => f = if v == 1 { f | 2 } else if v == 0 { f & !2 } else { f },
                            92 => f = if v == 1 { f | 8 } else if v == 0 { f & !8 } else { f },
                            94 => f = if v != 0 { f | 4 } else { f & !4 },
                            93 => ftc = u16_at(wd, q).map(|x| x as u16),
                            _ => {}
                        }
                        q += size;
                    }
                    if f == 0 && ftc.is_none() {
                        continue;
                    }
                    for pc in &pieces {
                        let ps = pc.byte_start;
                        let pe = ps + (pc.cp_end - pc.cp_start) as i64;
                        let a = (fs as i64).max(ps);
                        let b = (fe as i64).min(pe);
                        for x in a..b {
                            let i = pc.cp_start + (x - ps) as usize;
                            flags[i] |= f;
                            if let Some(t) = ftc {
                                fonts[i] = t;
                            }
                        }
                    }
                }
            }
        }
    }
    // Decode each byte in its font's code page; a two-byte code page takes the next byte as well.
    let mut sb: Vec<u16> = Vec::with_capacity(total);
    let mut sb_flags: Vec<u8> = Vec::with_capacity(total);
    let mut i = 0usize;
    while i < total {
        let b = raw[i];
        let cp = font_pages.get(fonts[i] as usize).copied().flatten().unwrap_or(lid_cp);
        let (c, used) = if b < 0x80 {
            (b as char, 1)
        } else if crate::doc::codepage::is_lead(cp, b) && i + 1 < total {
            (crate::doc::codepage::decode2(cp, b, raw[i + 1]).unwrap_or('\u{FFFD}'), 2)
        } else {
            let one = crate::doc::codepage::decode(cp, b).unwrap_or_else(|| cp1252(&[b]).chars().next().unwrap_or('\u{FFFD}'));
            (one, 1)
        };
        let mut buf = [0u16; 2];
        for &u in c.encode_utf16(&mut buf).iter() {
            sb.push(u);
            sb_flags.push(flags[i]);
        }
        i += used;
    }
    Ok(doc_from_units(&sb, &sb_flags))
}

/// Character formatting from the CHPX bin tables: bold (sprmCFBold), italic, underline per character position.
/// `None` when the tables point outside the streams (the Kotlin reader caught that and used no formatting).
fn doc_char_flags(wd: &[u8], tbl: &[u8], pieces: &[Piece], total: usize) -> Option<Vec<u8>> {
    let mut flags = vec![0u8; total];
    let fc = i32_at(wd, 0xFA)?;
    let lcb = i32_at(wd, 0xFE)?;
    if fc <= 0 || lcb < 12 || fc as i64 + lcb as i64 > tbl.len() as i64 {
        return Some(flags);
    }
    let fc = fc as usize;
    let n = ((lcb - 4) / 8) as usize;
    for k in 0..n {
        let page = ((i32_at(tbl, fc + 4 * (n + 1) + 4 * k)? & 0x3F_FFFF) as i64) * 512;
        if page + 512 > wd.len() as i64 {
            continue;
        }
        let page = page as usize;
        let crun = wd[page + 511] as usize;
        for j in 0..crun {
            let fs = i32_at(wd, page + 4 * j)? as i64;
            let fe = i32_at(wd, page + 4 * (j + 1))? as i64;
            let off = (*wd.get(page + 4 * (crun + 1) + j)? as usize) * 2;
            if off == 0 || page + off >= page + 511 {
                continue;
            }
            let cb = wd[page + off] as usize;
            let mut f: u8 = 0;
            let mut q = page + off + 1;
            let end = (q + cb).min(page + 511);
            while q + 2 <= end {
                let op = u16_at(wd, q)?;
                q += 2;
                let size = match op >> 13 {
                    0 | 1 => 1,
                    2 | 4 | 5 => 2,
                    3 => 4,
                    7 => 3,
                    _ => {
                        if q >= end {
                            break;
                        }
                        wd[q] as usize + 1
                    }
                };
                if q + size > end {
                    break;
                }
                let v = wd[q];
                match op {
                    0x0835 => f = if v == 1 { f | 1 } else if v == 0 { f & !1 } else { f },
                    0x0836 => f = if v == 1 { f | 2 } else if v == 0 { f & !2 } else { f },
                    0x083C => f = if v == 1 { f | 8 } else if v == 0 { f & !8 } else { f },
                    0x2A3E => f = if v != 0 { f | 4 } else { f & !4 },
                    _ => {}
                }
                q += size;
            }
            if f == 0 {
                continue;
            }
            for pc in pieces {
                let ps = pc.byte_start;
                let pe = ps + (pc.cp_end - pc.cp_start) as i64 * pc.bytes_per_char;
                let a = fs.max(ps);
                let b = fe.min(pe);
                if a >= b {
                    continue;
                }
                let from = pc.cp_start as i64 + (a - ps) / pc.bytes_per_char;
                let to = pc.cp_start as i64 + (b - ps) / pc.bytes_per_char;
                let mut x = from;
                while x < to.min(total as i64) {
                    if x >= 0 {
                        flags[x as usize] |= f;
                    }
                    x += 1;
                }
            }
        }
    }
    Some(flags)
}

// ---------------------------------------------------------------- .xls (BIFF8)

/// The shared-string table being read across CONTINUE records.
struct Sst {
    /// The fonts of the last text: the letter, the font.
    runs: Vec<(usize, usize)>,
    chunks: Vec<Vec<u8>>,
    ci: usize,
    p: usize,
}

impl Sst {
    fn ensure(&mut self) {
        if self.p >= self.chunks[self.ci].len() && self.ci + 1 < self.chunks.len() {
            self.ci += 1;
            self.p = 0;
        }
    }
    fn u8(&mut self) -> Option<i32> {
        self.ensure();
        let v = *self.chunks[self.ci].get(self.p)? as i32;
        self.p += 1;
        Some(v)
    }
    fn u16(&mut self) -> Option<i32> {
        Some(self.u8()? | (self.u8()? << 8))
    }
    fn u32(&mut self) -> Option<i32> {
        Some(self.u16()? | (self.u16()? << 16))
    }
    fn skip(&mut self, n0: i64) {
        let mut n = n0;
        while n > 0 {
            if self.p >= self.chunks[self.ci].len() {
                if self.ci + 1 >= self.chunks.len() {
                    return;
                }
                self.ci += 1;
                self.p = 0;
            }
            let k = n.min((self.chunks[self.ci].len() - self.p) as i64);
            self.p += k as usize;
            n -= k;
        }
    }
    fn string(&mut self) -> Option<String> {
        let cch = self.u16()?;
        let flags = self.u8()?;
        let rich = if flags & 8 != 0 { self.u16()? } else { 0 };
        let ext = if flags & 4 != 0 { self.u32()? } else { 0 };
        let mut hi = flags & 1 != 0;
        let mut left = cch;
        let mut sb = String::new();
        while left > 0 {
            if self.p >= self.chunks[self.ci].len() {
                if self.ci + 1 >= self.chunks.len() {
                    break;
                }
                self.ci += 1;
                self.p = 0;
                hi = (*self.chunks[self.ci].get(self.p)? & 1) != 0;
                self.p += 1;
            }
            let per = if hi { 2 } else { 1 };
            let take = left.min(((self.chunks[self.ci].len() - self.p) / per) as i32).max(0);
            if take == 0 {
                self.p = self.chunks[self.ci].len();
                continue;
            }
            let bytes = &self.chunks[self.ci][self.p..self.p + take as usize * per];
            sb.push_str(&if hi { utf16le(bytes) } else { latin1(bytes) });
            self.p += take as usize * per;
            left -= take;
        }
        self.runs = (0..rich).map_while(|_| Some((self.u16()? as usize, self.u16()? as usize))).collect();
        self.skip(ext as i64);
        Some(sb)
    }
}

pub(crate) fn rk(v: i32) -> f64 {
    let mut d = if v & 2 != 0 {
        (v >> 2) as f64
    } else {
        f64::from_bits(((v as i64 & 0xFFFF_FFFC) as u64) << 32)
    };
    if v & 1 != 0 {
        d /= 100.0;
    }
    d
}

/// A formula of an .xls file as text. None when it names something of the workbook, or a part of it cannot be read here:
/// `read_xls` knows the sheets and the names.
pub fn decode_xls_formula(b: &[u8], start: i32, cce: i32) -> Option<String> {
    crate::xls_formula::Links::default().formula(b.get(usize::try_from(start).ok()?..)?, usize::try_from(cce).ok()?, (0, 0))
}

/// BIFF error codes; an error cell keeps its code as text, as the .xlsx reader does.
pub(crate) fn xls_error(code: i32) -> Option<&'static str> {
    Some(match code {
        0x00 => "#NULL!",
        0x07 => "#DIV/0!",
        0x0F => "#VALUE!",
        0x17 => "#REF!",
        0x1D => "#NAME?",
        0x24 => "#NUM!",
        0x2A => "#N/A",
        _ => return None,
    })
}

/// A format id (and its custom code) as a `CellFmt.num` code: the same rules as the .xlsx reader (`xlsx.rs` num_code).
pub fn xls_num_code(id: i32, code: Option<&str>) -> i32 {
    match id {
        2 => return 1,
        9 | 10 => return 2,
        3 => return 3,
        4 => return 4,
        14..=17 | 22 => return 5,
        _ => {}
    }
    let Some(code) = code else { return 0 };
    let mut plain = String::new();
    let (mut quoted, mut bracket, mut esc) = (false, false, false);
    for ch in code.chars() {
        if esc {
            esc = false;
            continue;
        }
        match ch {
            '\\' => esc = true,
            '"' => quoted = !quoted,
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            _ if !quoted && !bracket => plain.extend(ch.to_lowercase()),
            _ => {}
        }
    }
    if plain.contains('y') || plain.contains('d') {
        return 5;
    }
    let c = kt_trim(code);
    if c.contains('%') {
        2
    } else if c.replace('"', "") == "0.00" {
        1
    } else if c == "#,##0" {
        3
    } else if c == "#,##0.00" {
        4
    } else {
        0
    }
}

/// Reads an Excel 97-2003 workbook: sheets of raw cells (formulas as text where the tokens decode), with the
/// number formats and error cells the Kotlin reader kept. At least one sheet, as there.
pub fn read_xls(bytes: &[u8]) -> Result<Vec<Sheet>, String> {
    // Web sites often give an .xls name to XML Spreadsheet 2003 files or to tab-separated text.
    if !bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        if let Some(sheets) = crate::spreadsheetml::read_text_sheets(bytes) {
            return Ok(sheets);
        }
    }
    // Very old programs, and some new ones, write the records without the package around them.
    let wbs = if crate::xls_old::is_bare(bytes) {
        bytes.to_vec()
    } else {
        let cfb = Cfb::new(bytes.to_vec())?;
        cfb.open("Workbook").or_else(|| cfb.open("Book")).ok_or("Not an Excel workbook")?
    };
    // Excel 2 to 5 and 95 have other forms of the records.
    let wbs = crate::xls_old::modern(&wbs).unwrap_or(wbs);
    let broken = || "Broken Excel workbook".to_string();
    // Sheets from BOUNDSHEET: offset of their BOF, name, hidden, kind (0 worksheet, 1 macro sheet, 2 chart, 6 VB module).
    let mut very_hidden: Vec<usize> = Vec::new();
    let mut bounds: Vec<(usize, String, bool, u8)> = Vec::new();
    let mut used_bounds: Vec<bool> = Vec::new();
    let mut date1904 = false;
    let mut sst: Vec<String> = Vec::new();
    // The fonts of the pieces of a text (the letter that each starts at, the font), and the cells that have one.
    let mut runs: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    let mut rich_cells: Vec<(usize, u32, u32, usize)> = Vec::new();
    let mut sheets: Vec<Sheet> = Vec::new();
    let mut bound_of: Vec<Option<usize>> = Vec::new();
    let mut pages = crate::xls_page::XlsPages::default();
    let mut drawings = crate::xls_draw::XlsDraw::default();
    // The names of the workbook, and the formulas that more than one cell has: by sheet and first cell.
    let mut links = crate::xls_formula::Links::default();
    let mut more = crate::xls_more::XlsMore::default();
    // The sheets that are only a chart.
    let mut chart_sheets: Vec<(usize, crate::xls_chart::Chart)> = Vec::new();
    let mut names: Option<(std::sync::Arc<Vec<(String, String)>>, Vec<(usize, String, String)>)> = None;
    let mut shared: HashMap<(usize, u32, u32), (usize, usize)> = HashMap::new();
    let mut filled: HashMap<(usize, u32, u32), [u32; 4]> = HashMap::new();
    let mut stack: Vec<i32> = Vec::new();
    let mut cur: Option<usize> = None;
    let mut pending: Option<(usize, u32, u32, bool)> = None;
    // Fonts, number formats and cell styles, and the cells with their style: (sheet, row, column, style, has a value).
    let mut looks = crate::xls_look::Looks::default();
    let mut styled: Vec<(usize, u32, u32, u16, bool)> = Vec::new();
    // Whole rows (true) and columns with a look: (sheet, row, first, last, style).
    let mut lines: Vec<(usize, bool, u32, u32, u16)> = Vec::new();

    // A BIFF8 string at `o` (u16 count, flags byte, then the characters); reads may run past the record, as the
    // Kotlin reader's did, but not past the stream.
    let str8 = |o: usize| -> Result<String, String> {
        let cch = u16_at(&wbs, o).ok_or_else(broken)? as usize;
        let fl = *wbs.get(o + 2).ok_or_else(broken)?;
        let from = o + 3;
        let len = if fl & 1 != 0 { cch * 2 } else { cch };
        let bytes = wbs.get(from..from + len).ok_or_else(broken)?;
        Ok(if fl & 1 != 0 { utf16le(bytes) } else { latin1(bytes) })
    };
    let double_at = |o: usize| -> Result<f64, String> {
        let lo = i32_at(&wbs, o).ok_or_else(broken)? as i64 & 0xFFFF_FFFF;
        let hi = i32_at(&wbs, o + 4).ok_or_else(broken)? as i64;
        Ok(f64::from_bits((lo | (hi << 32)) as u64))
    };

    let mut pos = 0usize;
    while pos + 4 <= wbs.len() {
        let (Some(op), Some(len)) = (u16_at(&wbs, pos), u16_at(&wbs, pos + 2)) else { break };
        let len = len as usize;
        let d = pos + 4;
        if d + len > wbs.len() {
            break;
        }
        let in_sheet = cur.is_some() && stack.last() == Some(&0x0010);
        // The current sheet; only read in arms guarded by `in_sheet`, where `cur` is set.
        let ci = cur.unwrap_or(0);
        if in_sheet || stack.len() == 1 || stack == [0x0010, 0x0020] {
            if in_sheet || stack.len() == 1 {
                drawings.record(cur.filter(|_| in_sheet), op, &wbs[d..d + len]);
            }
            if stack.last() == Some(&0x0020) {
                let chart = if stack.len() == 1 { chart_sheets.last_mut().map(|c| &mut c.1) } else { cur.and_then(|s| drawings.chart(s, false)) };
                if let Some(c) = chart {
                    c.record(op, &wbs[d..d + len], &links, &looks.formats);
                }
            } else if !in_sheet {
                links.record(op, &wbs[d..d + len]);
            } else {
                more.record(ci, op, &wbs[d..d + len], &links, &looks);
            }
        }
        match op {
            0x0809 => {
                let t = u16_at(&wbs, d + 2).ok_or_else(broken)?;
                stack.push(t);
                if t == 0x0020 {
                    if let Some(s) = cur {
                        drawings.chart(s, true);
                    }
                }
                let alone = t == 0x0020 && stack.len() == 1;
                if t == 0x0010 || alone {
                    // The BOUNDSHEET that points at this BOF names the sheet; else the next worksheet in the list.
                    // Chart and macro sheets have their own BOUNDSHEET, so counting all of them would shift the names.
                    let k = bounds.iter().position(|b| b.0 == pos).or_else(|| (0..bounds.len()).find(|&k| !used_bounds[k] && bounds[k].3 == if alone { 2 } else { 0 }));
                    let mut sh = match k {
                        Some(k) => {
                            used_bounds[k] = true;
                            let mut sh = Sheet::named(&bounds[k].1);
                            sh.hidden = bounds[k].2;
                            sh.very_hidden = very_hidden.contains(&k);
                            sh
                        }
                        None => Sheet::named(&format!("Sheet{}", sheets.len() + 1)),
                    };
                    if sh.name.is_empty() {
                        sh.name = format!("Sheet{}", sheets.len() + 1);
                    }
                    let (all, own) = names.get_or_insert_with(|| {
                        links.tabs = bounds.iter().map(|b| b.1.clone()).collect();
                        let (all, own) = links.names();
                        (std::sync::Arc::new(all), own)
                    });
                    sh.names = all.clone();
                    sh.own_names = own.iter().filter(|n| Some(n.0) == k).map(|n| (n.1.clone(), n.2.clone())).collect();
                    sheets.push(sh);
                    bound_of.push(k);
                    if alone {
                        chart_sheets.push((sheets.len() - 1, Default::default()));
                    } else {
                        cur = Some(sheets.len() - 1);
                    }
                }
            }
            0x000A => {
                stack.pop();
                if stack.last() != Some(&0x0010) {
                    cur = None;
                }
            }
            0x0085 => {
                let offset = i32_at(&wbs, d).ok_or_else(broken)? as u32 as usize;
                let hidden = wbs.get(d + 4).ok_or_else(broken)? & 3 != 0;
                let kind = *wbs.get(d + 5).ok_or_else(broken)?;
                let cch = *wbs.get(d + 6).ok_or_else(broken)? as usize;
                let name = {
                    let fl = *wbs.get(d + 7).ok_or_else(broken)?;
                    let from = d + 8;
                    let n = if fl & 1 != 0 { cch * 2 } else { cch };
                    let bytes = wbs.get(from..from + n).ok_or_else(broken)?;
                    if fl & 1 != 0 { utf16le(bytes) } else { latin1(bytes) }
                };
                if wbs[d + 4] & 3 == 2 {
                    very_hidden.push(bounds.len());
                }
                bounds.push((offset, name, hidden, kind));
                used_bounds.push(false);
            }
            // FILEPASS: the workbook is encrypted.
            0x002F if cur.is_none() => return Err(PASSWORD.to_string()),
            // DATEMODE: 1 when dates count from 1904-01-01 (old Mac Excel).
            0x0022 if cur.is_none() => date1904 = u16_at(&wbs, d) == Some(1),
            // A note of an old file (see `xls_old`).
            crate::xls_old::NOTE if in_sheet && len > 4 => {
                let (r, c) = (u16_at(&wbs, d).unwrap_or(0) as u32, u16_at(&wbs, d + 2).unwrap_or(0) as u32);
                sheets[ci].comments.insert((r, c), String::from_utf8_lossy(&wbs[d + 4..d + len]).into_owned());
            }
            // MERGEDCELLS: ranges of (first row, last row, first column, last column).
            0x00E5 if in_sheet => {
                let n = u16_at(&wbs, d).unwrap_or(0) as usize;
                for k in 0..n {
                    let o = d + 2 + k * 8;
                    if o + 8 > d + len {
                        break;
                    }
                    let v = |i: usize| u16_at(&wbs, o + i * 2).unwrap_or(0) as u32;
                    let (r1, r2, c1, c2) = (v(0), v(1), v(2), v(3));
                    if r1 <= r2 && c1 <= c2 && (r1 != r2 || c1 != c2) {
                        sheets[ci].merges.push([r1, c1, r2, c2]);
                    }
                }
            }
            // COLINFO: width (1/256 of a character), hidden, outline level of a run of columns.
            0x007D if in_sheet && len >= 10 => {
                let (a, b) = (u16_at(&wbs, d).unwrap_or(0) as u32, u16_at(&wbs, d + 2).unwrap_or(0) as u32);
                let width = u16_at(&wbs, d + 4).unwrap_or(0) as f32 / 256.0;
                let flags = u16_at(&wbs, d + 8).unwrap_or(0);
                let sh = &mut sheets[ci];
                if a <= b.min(16_383) {
                    // The last column of these files is 255; a look up to there is that of all the columns behind it too.
                    lines.push((ci, false, a, if b >= 255 { 16_383 } else { b }, u16_at(&wbs, d + 6).unwrap_or(0) as u16));
                }
                for c in a..=b.min(16_383) {
                    if width > 0.0 {
                        sh.set_col_width(c, Some(width.min(255.0)));
                    }
                    if flags & 1 != 0 {
                        sh.hidden_cols.insert(c);
                    }
                    let outline = ((flags >> 8) & 7) as u8;
                    if outline > 0 {
                        sh.col_outline.insert(c, outline);
                    }
                }
            }
            // ROW: height in twips (custom when flag 0x40), hidden (0x20), outline level (bits 0-2).
            0x0208 if in_sheet && len >= 14 => {
                let r = u16_at(&wbs, d).unwrap_or(0) as u32;
                let height = u16_at(&wbs, d + 6).unwrap_or(0) & 0x7FFF;
                let flags = u16_at(&wbs, d + 12).unwrap_or(0);
                let sh = &mut sheets[ci];
                if flags & 0x80 != 0 {
                    lines.push((ci, true, r, r, (u16_at(&wbs, d + 14).unwrap_or(0) & 0x0FFF) as u16));
                }
                if flags & 0x20 != 0 {
                    sh.hidden_rows.insert(r);
                }
                if flags & 0x40 != 0 && height > 0 {
                    sh.row_heights.insert(r, (height as f32 / 20.0).min(409.0));
                }
                if flags & 7 != 0 {
                    sh.row_outline.insert(r, (flags & 7) as u8);
                }
            }
            0x00FC => {
                if len < 8 {
                    return Err(broken());
                }
                let mut chunks: Vec<Vec<u8>> = vec![wbs[d + 8..d + len].to_vec()];
                let mut q = d + len;
                while q + 4 <= wbs.len() && u16_at(&wbs, q) == Some(0x003C) {
                    let l2 = u16_at(&wbs, q + 2).unwrap_or(0) as usize;
                    // copyOfRange past the end padded with zeros in Kotlin; keep that.
                    let mut chunk = vec![0u8; l2];
                    let avail = wbs.len().saturating_sub(q + 4).min(l2);
                    chunk[..avail].copy_from_slice(&wbs[q + 4..q + 4 + avail]);
                    chunks.push(chunk);
                    q += 4 + l2;
                }
                let total = i32_at(&wbs, d + 4).ok_or_else(broken)?;
                let mut r = Sst { chunks, ci: 0, p: 0, runs: Vec::new() };
                if total > 0 {
                    for _ in 0..total {
                        match r.string() {
                            Some(s) => {
                                if !r.runs.is_empty() {
                                    runs.insert(sst.len(), std::mem::take(&mut r.runs));
                                }
                                sst.push(s);
                            }
                            None => break,
                        }
                    }
                }
                pos = q;
                continue;
            }
            0x041E => {
                if len >= 5 {
                    looks.formats.insert(u16_at(&wbs, d).ok_or_else(broken)?, str8(d + 2)?);
                }
            }
            0x00E0 => {
                if len >= 4 {
                    looks.xf(&wbs[d..d + len]);
                }
            }
            0x003D if stack.len() == 1 => more.window(&wbs[d..d + len]),
            0x0018 => pages.name(&wbs[d..d + len]),
            // DEFCOLWIDTH and STANDARDWIDTH: characters, and 1/256 of a character. DEFAULTROWHEIGHT: twips.
            0x0055 if in_sheet && len >= 2 && sheets[ci].usual_col.is_none() => {
                let w = u16_at(&wbs, d).unwrap_or(8);
                if w != 8 && (1..=255).contains(&w) {
                    sheets[ci].usual_col = Some(w as f32 + 5.0 / 7.0);
                }
            }
            0x0099 if in_sheet && len >= 2 => {
                let w = u16_at(&wbs, d).unwrap_or(0) as f32 / 256.0;
                if (0.1..=255.0).contains(&w) {
                    sheets[ci].usual_col = Some(w);
                }
            }
            0x0225 if in_sheet && len >= 4 => {
                let h = u16_at(&wbs, d + 2).unwrap_or(0) as f32 / 20.0;
                if (1.0..=409.0).contains(&h) {
                    sheets[ci].usual_row = Some(h);
                }
            }
            0x0031 | 0x0231 if len >= 6 => looks.font(&wbs[d..d + len]),
            0x0092 if len >= 2 => looks.palette(&wbs[d..d + len]),
            // BLANK and MULBLANK: cells with a look and no value.
            0x0201 if in_sheet && len >= 6 => {
                let v = |o: usize| u16_at(&wbs, d + o).unwrap_or(0);
                styled.push((ci, v(0) as u32, v(2) as u32, v(4) as u16, false));
            }
            0x00BE if in_sheet && len >= 8 => {
                let v = |o: usize| u16_at(&wbs, d + o).unwrap_or(0);
                for k in 0..(len - 6) / 2 {
                    styled.push((ci, v(0) as u32, (v(2) as u32).saturating_add(k as u32), v(4 + k * 2) as u16, false));
                }
            }
            0x00FD if in_sheet => {
                let (r, c) = (u16_at(&wbs, d).ok_or_else(broken)? as u32, u16_at(&wbs, d + 2).ok_or_else(broken)? as u32);
                let idx = i32_at(&wbs, d + 6).ok_or_else(broken)?;
                let text = if idx >= 0 { sst.get(idx as usize).cloned().unwrap_or_default() } else { String::new() };
                sheets[ci].set_text(r, c, &text);
                if runs.contains_key(&(idx as usize)) {
                    rich_cells.push((ci, r, c, idx as usize));
                }
                styled.push((ci, r, c, u16_at(&wbs, d + 4).unwrap_or(0) as u16, true));
            }
            0x0203 if in_sheet => {
                let (r, c) = (u16_at(&wbs, d).ok_or_else(broken)? as u32, u16_at(&wbs, d + 2).ok_or_else(broken)? as u32);
                set_num(&mut sheets[ci], r, c, double_at(d + 6)?);
                styled.push((ci, r, c, u16_at(&wbs, d + 4).ok_or_else(broken)? as u16, true));
            }
            0x027E if in_sheet => {
                let (r, c) = (u16_at(&wbs, d).ok_or_else(broken)? as u32, u16_at(&wbs, d + 2).ok_or_else(broken)? as u32);
                set_num(&mut sheets[ci], r, c, rk(i32_at(&wbs, d + 6).ok_or_else(broken)?));
                styled.push((ci, r, c, u16_at(&wbs, d + 4).ok_or_else(broken)? as u16, true));
            }
            0x00BD if in_sheet => {
                let r = u16_at(&wbs, d).ok_or_else(broken)? as u32;
                let mut c = u16_at(&wbs, d + 2).ok_or_else(broken)? as u32;
                let mut o = d + 4;
                while o + 6 <= d + len.saturating_sub(2) {
                    set_num(&mut sheets[ci], r, c, rk(i32_at(&wbs, o + 2).ok_or_else(broken)?));
                    styled.push((ci, r, c, u16_at(&wbs, o).ok_or_else(broken)? as u16, true));
                    c += 1;
                    o += 6;
                }
            }
            // LABEL, and RSTRING (a label with font runs).
            0x0204 | 0x00D6 if in_sheet => {
                let (r, c) = (u16_at(&wbs, d).ok_or_else(broken)? as u32, u16_at(&wbs, d + 2).ok_or_else(broken)? as u32);
                let text = str8(d + 6)?;
                sheets[ci].set_text(r, c, &text);
                styled.push((ci, r, c, u16_at(&wbs, d + 4).unwrap_or(0) as u16, true));
            }
            0x0205 if in_sheet => {
                let (r, c) = (u16_at(&wbs, d).ok_or_else(broken)? as u32, u16_at(&wbs, d + 2).ok_or_else(broken)? as u32);
                styled.push((ci, r, c, u16_at(&wbs, d + 4).unwrap_or(0) as u16, true));
                let v = *wbs.get(d + 6).ok_or_else(broken)?;
                if *wbs.get(d + 7).ok_or_else(broken)? == 0 {
                    sheets[ci].set(r, c, if v != 0 { "TRUE" } else { "FALSE" });
                } else if let Some(e) = xls_error(v as i32) {
                    sheets[ci].set(r, c, e);
                }
            }
            0x0006 if in_sheet => {
                let (r, c) = (u16_at(&wbs, d).ok_or_else(broken)? as u32, u16_at(&wbs, d + 2).ok_or_else(broken)? as u32);
                let cce = if len >= 22 { u16_at(&wbs, d + 20).ok_or_else(broken)? } else { 0 };
                let cce = usize::try_from(cce).unwrap_or(0);
                let mut array = None;
                let ftxt = if cce == 0 || 22 + cce > len {
                    None
                } else if let (1, 5, Some(r1), Some(c1)) = (wbs[d + 22], cce, u16_at(&wbs, d + 23), u16_at(&wbs, d + 25)) {
                    // The formula is with the first cell: SHRFMLA or ARRAY, after the FORMULA record.
                    let key = (ci, r1 as u32, c1 as u32);
                    let next = d + len;
                    if let (Some(op @ (0x04BC | 0x0221)), Some(n)) = (u16_at(&wbs, next), u16_at(&wbs, next + 2)) {
                        let (o, n) = (next + 4, n as usize);
                        let at = if op == 0x04BC { 8 } else { 12 };
                        if let Some(rec) = wbs.get(o..o + n).filter(|_| n > at + 2) {
                            shared.insert(key, (o + at, o + n));
                            if op == 0x0221 {
                                let v = |k: usize| u16_at(rec, k).unwrap_or(0) as u32;
                                filled.insert(key, [v(0), u32::from(rec[4]), v(2), u32::from(rec[5])]);
                            }
                        }
                    }
                    array = filled.get(&key).copied();
                    shared.get(&key).and_then(|&(from, to)| links.formula(&wbs[from + 2..to], u16_at(&wbs, from)? as usize, (r, c)))
                } else {
                    links.formula(&wbs[d + 22..d + len], cce, (r, c))
                };
                styled.push((ci, r, c, u16_at(&wbs, d + 4).ok_or_else(broken)? as u16, true));
                // The saved result: a number, or (when bytes 6 and 12-13 say so) text in a STRING record that follows,
                // a Boolean or an error.
                let result: Option<Value> = if *wbs.get(d + 12).ok_or_else(broken)? == 0xFF && *wbs.get(d + 13).ok_or_else(broken)? == 0xFF {
                    match *wbs.get(d + 6).ok_or_else(broken)? as i8 {
                        0 => None,
                        1 => Some(Value::Bool(*wbs.get(d + 8).ok_or_else(broken)? != 0)),
                        2 => xls_error(*wbs.get(d + 8).ok_or_else(broken)? as i32).map(|e| Value::Error(e.to_string())),
                        3 => Some(Value::Text(String::new())),
                        _ => None,
                    }
                } else {
                    Some(Value::Number(double_at(d + 6)?))
                };
                let text_follows = *wbs.get(d + 12).ok_or_else(broken)? == 0xFF && *wbs.get(d + 13).ok_or_else(broken)? == 0xFF && *wbs.get(d + 6).ok_or_else(broken)? == 0;
                let sh = &mut sheets[ci];
                pending = None;
                if let Some(ftxt) = ftxt {
                    match array {
                        Some([r1, c1, r2, c2]) if (r, c) == (r1, c1) => sh.set_array_formula(r, c, &format!("={ftxt}"), r2.saturating_sub(r1) + 1, c2.saturating_sub(c1) + 1),
                        // The other cells of an array have only their value.
                        Some(_) => {}
                        None => sh.set_plain_formula(r, c, &format!("={ftxt}"), false),
                    }
                    if let Some(v) = result {
                        sh.saved_values.insert((r, c), v);
                    }
                    if text_follows {
                        pending = Some((ci, r, c, true));
                    }
                } else if text_follows {
                    pending = Some((ci, r, c, false));
                } else {
                    match result {
                        Some(Value::Number(n)) => set_num(sh, r, c, n),
                        Some(Value::Bool(b)) => sh.set(r, c, if b { "TRUE" } else { "FALSE" }),
                        Some(Value::Error(e)) => sh.set(r, c, &e),
                        _ => {}
                    }
                }
            }
            0x0207 => {
                if let Some((sheet, r, c, formula)) = pending {
                    let text = str8(d)?;
                    if formula {
                        sheets[sheet].saved_values.insert((r, c), Value::Text(text));
                    } else {
                        sheets[sheet].set_text(r, c, &text);
                    }
                }
                pending = None;
            }
            // The name that the macros have for the sheet.
            0x01BA if in_sheet => sheets[ci].code_name = str8(d).unwrap_or_default(),
            _ if in_sheet || stack == [0x0020] => pages.record(if in_sheet { ci } else { sheets.len() - 1 }, op, &wbs[d..d + len], || {
                if len == 0 {
                    return None;
                }
                str8(d).ok()
            }),
            _ => {}
        }
        pos = d + len;
    }
    if sheets.is_empty() {
        sheets.push(Sheet::named("Sheet1"));
    }
    let read = looks;
    let (looks, usual) = read.resolve();
    sheets.iter_mut().for_each(|s| s.usual_look = usual);
    for (sheet, row, a, b, xf) in lines {
        if let Some((fmt, custom)) = looks.get(usize::from(xf)).filter(|l| !l.0.is_plain() || l.1.is_some()) {
            sheets[sheet].bands.add(row, a, b, *fmt, custom.clone());
        }
    }
    for (sheet, r, c, xf, filled) in styled {
        let Some((fmt, custom)) = looks.get(usize::from(xf)) else { continue };
        // In a row or column with a look, a plain cell says that it has none.
        if sheets[sheet].bands.covers(r, c) {
            sheets[sheet].set_fmt(r, c, *fmt);
            if let Some(code) = custom {
                sheets[sheet].num_fmt_text.insert((r, c), code.clone());
            }
            continue;
        }
        // An empty cell keeps only a look that shows.
        if fmt.is_plain() || (!filled && fmt.fill == 0 && fmt.border == CellFmt::default().border) {
            continue;
        }
        sheets[sheet].set_fmt(r, c, *fmt);
        if let Some(code) = custom {
            sheets[sheet].num_fmt_text.insert((r, c), code.clone());
        }
    }
    if date1904 {
        sheets.iter_mut().for_each(Sheet::from_1904_dates);
    }
    let mut kept: HashMap<usize, std::sync::Arc<crate::sheet_extra::Rich>> = HashMap::new();
    for (sheet, r, c, i) in rich_cells {
        let k = kept.entry(i).or_insert_with(|| std::sync::Arc::new(crate::sheet_extra::Rich::of(&sst[i], runs[&i].iter().map(|(at, f)| (*at, read.text_font(*f)))))).clone();
        sheets[sheet].extras.entry((r, c)).or_default().rich = Some(k);
    }
    more.put(&mut sheets, &bound_of, &links, &read);
    drawings.put(&mut sheets, &read, &links, &|| crate::macros::read(bytes));
    let chart_lies = std::mem::take(&mut pages.lies);
    pages.put(&mut sheets, &bound_of);
    for (i, c) in chart_sheets {
        let s = &mut sheets[i];
        s.hide_gridlines = true;
        let place = crate::xls_chart::whole_page(s, chart_lies.contains(&i));
        c.put(s, place, &read);
    }
    sheets.iter_mut().for_each(Sheet::keep_in_range);
    Ok(sheets)
}

/// The message for an encrypted workbook.
pub const PASSWORD: &str = "This file is protected with a password. Voffice cannot open password-protected files yet.";

/// A numeric cell as the Kotlin reader stored it: integers plain, everything else `Double.toString()`.
fn set_num(sheet: &mut Sheet, r: u32, c: u32, v: f64) {
    let text = if v == (v as i64) as f64 && v.abs() < 1e15 {
        (v as i64).to_string()
    } else {
        kt::double(v)
    };
    sheet.set(r, c, &text);
}

// ---------------------------------------------------------------- .ppt outline

/// One slide of the outline reader: its title and body text.
#[derive(Debug, Clone, PartialEq)]
pub struct BSlide {
    pub title: String,
    pub body: String,
}

/// Text atoms (with their TextHeaderAtom type) of every slide's drawing, slides in presentation order.
/// `None` when a record points outside the stream (the Kotlin reader caught that and used the outline alone).
fn ppt_drawing_text(s: &[u8]) -> Option<Vec<Vec<(i32, String)>>> {
    let mut offsets: HashMap<i32, i32> = HashMap::new(); // persist id -> stream offset; later directories (incremental saves) win
    let mut slide_refs: Vec<i32> = Vec::new();
    fn scan(s: &[u8], start: usize, end: usize, depth: i32, offsets: &mut HashMap<i32, i32>, slide_refs: &mut Vec<i32>) -> Option<()> {
        let mut pos = start;
        while pos + 8 <= end {
            let vi = u16_at(s, pos)?;
            let kind = u16_at(s, pos + 2)?;
            let len = i32_at(s, pos + 4)?;
            let body = pos + 8;
            if len < 0 || body as i64 + len as i64 > end as i64 {
                return Some(());
            }
            let len = len as usize;
            if kind == 0x1772 {
                // PersistDirectoryAtom
                let mut q = body;
                while q + 4 <= body + len {
                    let h = i32_at(s, q)?;
                    let id = h & 0xF_FFFF;
                    let n = ((h as u32 >> 20) & 0xFFF) as i32;
                    q += 4;
                    for k in 0..n {
                        if q + 4 > body + len {
                            break;
                        }
                        offsets.insert(id + k, i32_at(s, q)?);
                        q += 4;
                    }
                }
            } else if kind == 0x0FF0 && (vi >> 4) == 0 {
                // SlideListWithText for slides: one SlidePersistAtom per slide, in order
                let mut q = body;
                while q + 8 <= body + len {
                    let t = u16_at(s, q + 2)?;
                    let l = i32_at(s, q + 4)?;
                    if l < 0 {
                        break;
                    }
                    if t == 0x03F3 && l >= 4 {
                        slide_refs.push(i32_at(s, q + 8)?);
                    }
                    q += 8 + l as usize;
                }
            } else if vi & 0xF == 0xF && depth < 4 && kind != 0x03EE {
                scan(s, body, body + len, depth + 1, offsets, slide_refs)?;
            }
            pos = body + len;
        }
        Some(())
    }
    scan(s, 0, s.len(), 0, &mut offsets, &mut slide_refs)?;
    let text = |kind: i32, o: usize, len: usize| -> String {
        if kind == 0x0FA0 { utf16le(&s[o..o + (len & !1)]) } else { cp1252(&s[o..o + len]) }
    };
    let mut out_slides = Vec::new();
    for r in slide_refs {
        let Some(&off) = offsets.get(&r) else { continue };
        let mut out: Vec<(i32, String)> = Vec::new();
        if off < 0 {
            return None; // the Kotlin reader indexed before the stream and fell back to the outline
        }
        let off = off as usize;
        if off + 8 <= s.len() && u16_at(s, off + 2) == Some(0x03EE) {
            let mut head = 4i32;
            fn texts(s: &[u8], start: usize, end: usize, depth: i32, head: &mut i32, out: &mut Vec<(i32, String)>, text: &dyn Fn(i32, usize, usize) -> String) {
                let mut pos = start;
                while pos + 8 <= end {
                    let vi = u16_at(s, pos).unwrap_or(0);
                    let kind = u16_at(s, pos + 2).unwrap_or(0);
                    let len = i32_at(s, pos + 4).unwrap_or(-1);
                    let body = pos + 8;
                    if len < 0 || body as i64 + len as i64 > end as i64 {
                        return;
                    }
                    let len = len as usize;
                    match kind {
                        0x0F9F => {
                            if len >= 4 {
                                *head = i32_at(s, body).unwrap_or(0);
                            }
                        }
                        0x0FA0 | 0x0FA8 => out.push((*head, text(kind, body, len))),
                        _ => {
                            if vi & 0xF == 0xF && depth < 16 {
                                texts(s, body, body + len, depth + 1, head, out, text);
                            }
                        }
                    }
                    pos = body + len;
                }
            }
            let end = (s.len() as i64).min(off as i64 + 8 + i32_at(s, off + 4)? as i64);
            if end > 0 {
                texts(s, off + 8, end as usize, 0, &mut head, &mut out, &text);
            }
        }
        out_slides.push(out);
    }
    Some(out_slides)
}

/// Reads a PowerPoint 97-2003 presentation as an outline of titles and bodies.
pub fn read_ppt_outline(bytes: &[u8]) -> Result<Vec<BSlide>, String> {
    let cfb = Cfb::new(bytes.to_vec())?;
    if ppt_encrypted(&cfb) {
        return Err(crate::slides::model::PASSWORD_MESSAGE.into());
    }
    let s = cfb.open("PowerPoint Document").ok_or("Not a PowerPoint presentation")?;
    let mut slides: Vec<Vec<(i32, String)>> = Vec::new();
    fn text(s: &[u8], kind: i32, o: usize, len: usize) -> String {
        if kind == 0x0FA0 { utf16le(&s[o..o + (len & !1)]) } else { cp1252(&s[o..o + len]) }
    }
    fn walk(s: &[u8], start: usize, end: usize, depth: i32, slides: &mut Vec<Vec<(i32, String)>>) -> Result<(), String> {
        let mut pos = start;
        while pos + 8 <= end {
            let vi = u16_at(s, pos).unwrap_or(0);
            let kind = u16_at(s, pos + 2).unwrap_or(0);
            let len = i32_at(s, pos + 4).unwrap_or(-1);
            let body = pos + 8;
            if len < 0 || body as i64 + len as i64 > end as i64 {
                return Ok(());
            }
            let len = len as usize;
            if kind == 0x0FF0 && (vi >> 4) == 0 {
                let mut q = body;
                let mut head = 1i32;
                while q + 8 <= body + len {
                    let t = u16_at(s, q + 2).unwrap_or(0);
                    let l = i32_at(s, q + 4).unwrap_or(-1);
                    if l < 0 || q as i64 + 8 + l as i64 > (body + len) as i64 {
                        break;
                    }
                    let l = l as usize;
                    match t {
                        0x03F3 => slides.push(Vec::new()),
                        0x0F9F => head = i32_at(s, q + 8).ok_or("Broken PowerPoint presentation")?,
                        0x0FA0 | 0x0FA8 => {
                            if let Some(last) = slides.last_mut() {
                                last.push((head, text(s, t, q + 8, l)));
                            }
                        }
                        _ => {}
                    }
                    q += 8 + l;
                }
            } else if vi & 0xF == 0xF && depth < 12 {
                walk(s, body, body + len, depth + 1, slides)?;
            }
            pos = body + len;
        }
        Ok(())
    }
    walk(&s, 0, s.len(), 0, &mut slides)?;
    // Many writers (LibreOffice, and PowerPoint for anything that is not a plain placeholder) keep slide text in the slide's own
    // drawing instead of the SlideListWithText summary. Follow the persist directory to each slide record, in presentation order,
    // and take the text atoms of its drawing when the summary had none for that slide.
    if let Some(from_drawings) = ppt_drawing_text(&s) {
        if !from_drawings.is_empty() {
            for (i, drawing) in from_drawings.into_iter().enumerate() {
                if i >= slides.len() {
                    slides.push(Vec::new());
                }
                if slides[i].iter().all(|(_, t)| kt_blank(t)) {
                    slides[i].extend(drawing);
                }
            }
        }
    }
    let out: Vec<BSlide> = slides
        .into_iter()
        .map(|items| {
            let title = items
                .iter()
                .find(|(h, _)| *h == 0 || *h == 6)
                .map(|(_, t)| kt_trim(&t.replace('\r', " ")).to_string())
                .unwrap_or_default();
            let body = items
                .iter()
                .filter(|(h, _)| *h != 0 && *h != 6 && *h != 2)
                .flat_map(|(_, t)| t.split(['\r', '\u{B}']).collect::<Vec<_>>())
                .map(|t| kt_trim(t).to_string())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            BSlide { title, body }
        })
        .filter(|s| !kt_blank(&s.title) || !kt_blank(&s.body))
        .collect();
    Ok(if out.is_empty() { vec![BSlide { title: "Empty presentation".into(), body: String::new() }] } else { out })
}

// ---------------------------------------------------------------- .ppt as real slides

/// Legacy PowerPoint 97-2003 (.ppt, .pps, .pot) read as real slides: every shape with its place, size, rotation,
/// fill and outline, text with its paragraph and character formatting, pictures (PNG, JPEG, BMP), the master's
/// artwork and background, speaker notes, hidden slides, transitions and click animations. Follows [MS-PPT] and
/// [MS-ODRAW]. Pictures in WMF / EMF / PICT cannot be drawn and are left out, like charts and OLE objects (their
/// cached pictures are usually metafiles); the count of those is returned with the deck.
/// True when the "Current User" stream says that the presentation is encrypted (saved with a password): its
/// header token is 0xF3D1C4DF instead of 0xE391C05F ([MS-PPT] 2.3.2). The slides are then unreadable bytes.
fn ppt_encrypted(cfb: &Cfb) -> bool {
    cfb.open("Current User").is_some_and(|u| u.get(12..16) == Some(&0xF3D1_C4DFu32.to_le_bytes()[..]))
}

pub fn read_ppt(bytes: &[u8]) -> Result<(Deck, i32), String> {
    if let Some(d) = ppt_package(bytes)?.and_then(|p| crate::slides::pptx::read(&p).ok()) {
        return Ok((d, 0));
    }
    read_ppt_simply(bytes)
}

/// The presentation as a .pptx package, with its masters, styles and effects. None when only the simple reader can find
/// something in the file.
pub(crate) fn ppt_package(bytes: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let cfb = Cfb::new(bytes.to_vec())?;
    if ppt_encrypted(&cfb) {
        return Err(crate::slides::model::PASSWORD_MESSAGE.into());
    }
    let s = cfb.open("PowerPoint Document").ok_or("Not a PowerPoint presentation")?;
    Ok(crate::ppt97::package(&s, cfb.open("Pictures").as_deref()))
}

/// Reads the slides as they look, without what the masters and the styles say.
fn read_ppt_simply(bytes: &[u8]) -> Result<(Deck, i32), String> {
    let cfb = Cfb::new(bytes.to_vec())?;
    if ppt_encrypted(&cfb) {
        return Err(crate::slides::model::PASSWORD_MESSAGE.into());
    }
    let s = cfb.open("PowerPoint Document").ok_or("Not a PowerPoint presentation")?;
    let pics = cfb.open("Pictures");
    PptReader::new(s, pics).deck()
}

#[derive(Clone, Copy)]
struct Rec {
    ver: i32,
    inst: i32,
    kind: i32,
    body: usize,
    len: usize,
}

impl Rec {
    fn end(&self) -> usize {
        self.body + self.len
    }
    fn container(&self) -> bool {
        self.ver == 0xF
    }
}

/// Paragraph and character runs of a StyleTextPropAtom, as one entry per character of the text.
#[derive(Clone)]
struct ParaStyle {
    level: i32,
    bullet: Option<bool>,
    bullet_char: Option<u16>,
    align: Option<i32>,
    spacing: Option<f32>,
}

#[derive(Clone)]
struct ChrStyle {
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    font: Option<i32>,
    size: Option<i32>,
    color: Option<i32>,
}

#[derive(Clone)]
struct TextBlock {
    kind: i32,
    /// The text as UTF-16 units, as the Kotlin string held it: style run counts are in units.
    text: Vec<u16>,
    style: Option<(Vec<(i32, ParaStyle)>, Vec<(i32, ChrStyle)>)>,
}

struct PptReader {
    s: Vec<u8>,
    pics: Option<Vec<u8>>,
    persist: HashMap<i32, i32>,
    slide_w: i32,
    slide_h: i32,
    fonts: Vec<String>,
    blips: Vec<i32>, // BSE foDelay offsets into the Pictures stream, 1-based by position
    dgg_opt: BTreeMap<i32, i32>,
    /// Slide list (instance 0), masters (1), notes (2): persist id refs with their slide ids, and the slides' outline text.
    slide_refs: Vec<i32>,
    id_to_persist: HashMap<i32, i32>, // slideId (masters, notes) -> persist id
    outline_text: HashMap<i32, Vec<TextBlock>>, // slide persist id -> text blocks of the slide list
    undrawable: i32,
}

impl PptReader {
    fn new(s: Vec<u8>, pics: Option<Vec<u8>>) -> PptReader {
        PptReader {
            s,
            pics,
            persist: HashMap::new(),
            slide_w: 5760,
            slide_h: 4320, // master units (576 per inch): 10 x 7.5 in
            fonts: Vec::new(),
            blips: Vec::new(),
            dgg_opt: BTreeMap::new(),
            slide_refs: Vec::new(),
            id_to_persist: HashMap::new(),
            outline_text: HashMap::new(),
            undrawable: 0,
        }
    }

    fn u8(&self, o: usize) -> i32 {
        self.s[o] as i32
    }
    fn u16(&self, o: usize) -> i32 {
        u16_at(&self.s, o).unwrap_or(0)
    }
    fn i16(&self, o: usize) -> i32 {
        self.u16(o) as u16 as i16 as i32
    }
    fn i32(&self, o: usize) -> i32 {
        i32_at(&self.s, o).unwrap_or(0)
    }
    fn rec(&self, o: i64, limit: usize) -> Option<Rec> {
        if o < 0 || o + 8 > limit as i64 {
            return None;
        }
        let o = o as usize;
        let vi = self.u16(o);
        let len = self.i32(o + 4);
        if len < 0 || o as i64 + 8 + len as i64 > limit as i64 {
            return None;
        }
        Some(Rec { ver: vi & 0xF, inst: vi >> 4, kind: self.u16(o + 2), body: o + 8, len: len as usize })
    }
    fn kids(&self, r: &Rec) -> Vec<Rec> {
        let mut out = Vec::new();
        let mut p = r.body as i64;
        while let Some(k) = self.rec(p, r.end()) {
            out.push(k);
            p = k.end() as i64;
        }
        out
    }
    fn kid(&self, r: &Rec, kind: i32) -> Option<Rec> {
        self.kids(r).into_iter().find(|k| k.kind == kind)
    }
    fn find(&self, r: &Rec, kind: i32, depth: i32) -> Option<Rec> {
        for k in self.kids(r) {
            if k.kind == kind {
                return Some(k);
            }
            if k.container() && depth < 12 {
                if let Some(found) = self.find(&k, kind, depth + 1) {
                    return Some(found);
                }
            }
        }
        None
    }

    fn deck(mut self) -> Result<(Deck, i32), String> {
        // Persist directories (later ones, from incremental saves, win) and the top-level records.
        let mut p: i64 = 0;
        let mut doc: Option<Rec> = None;
        while let Some(r) = self.rec(p, self.s.len()) {
            match r.kind {
                0x1772 => {
                    let mut q = r.body;
                    while q + 4 <= r.end() {
                        let h = self.i32(q);
                        let id = h & 0xF_FFFF;
                        let n = ((h as u32 >> 20) & 0xFFF) as i32;
                        q += 4;
                        for k in 0..n {
                            if q + 4 > r.end() {
                                break;
                            }
                            self.persist.insert(id + k, self.i32(q));
                            q += 4;
                        }
                    }
                }
                0x03E8 => doc = Some(r),
                _ => {}
            }
            p = r.end() as i64;
        }
        let d = doc.ok_or("Not a PowerPoint presentation")?;
        for k in self.kids(&d) {
            match k.kind {
                0x03E9 => {
                    if k.len >= 8 {
                        self.slide_w = self.i32(k.body);
                        self.slide_h = self.i32(k.body + 4);
                    }
                }
                0x03F2 => {
                    if let Some(fc) = self.find(&k, 0x07D5, 0) {
                        for f in self.kids(&fc) {
                            if f.kind == 0x0FB7 && f.len >= 64 {
                                let name = utf16le(&self.s[f.body..f.body + 64]);
                                self.fonts.push(name.split('\0').next().unwrap_or("").to_string());
                            }
                        }
                    }
                }
                0x040B => {
                    if let Some(dgg) = self.find(&k, 0xF000, 0) {
                        if let Some(bs) = self.kid(&dgg, 0xF001) {
                            for b in self.kids(&bs) {
                                if b.kind == 0xF007 && b.len >= 32 {
                                    self.blips.push(self.i32(b.body + 28));
                                } else {
                                    self.blips.push(-1);
                                }
                            }
                        }
                        if let Some(o) = self.kid(&dgg, 0xF00B) {
                            self.dgg_opt = self.opt(&o);
                        }
                    }
                }
                0x0FF0 => self.slide_list(&k),
                _ => {}
            }
        }
        if self.slide_w <= 0 || self.slide_h <= 0 {
            self.slide_w = 5760;
            self.slide_h = 4320;
        }
        let refs = self.slide_refs.clone();
        let mut slides = Vec::new();
        for r in refs {
            if let Some(&off) = self.persist.get(&r) {
                if let Some(slide) = self.slide(off, r) {
                    slides.push(slide);
                }
            }
        }
        if slides.is_empty() {
            slides.push(SlideM::default());
        }
        let mut d = Deck { slides, w_pt: self.slide_w as f32 / 8.0, h_pt: self.slide_h as f32 / 8.0 };
        crate::slides::model::sanitize(&mut d);
        Ok((d, self.undrawable))
    }

    fn slide_list(&mut self, r: &Rec) {
        let mut cur: Option<i32> = None;
        let mut head = 4i32;
        let mut text: Option<Vec<u16>> = None;
        let mut blocks: Vec<TextBlock> = Vec::new();
        let mut pending_style: Option<Rec> = None;
        // push() and flush() as macros would borrow the locals; the loop below inlines their exact order.
        for k in self.kids(r) {
            match k.kind {
                0x03F3 => {
                    if let Some(t) = text.take() {
                        let style = pending_style.take().and_then(|st| self.style(&st, t.len()));
                        blocks.push(TextBlock { kind: head, text: t, style });
                    }
                    if r.inst == 0 {
                        if let Some(c) = cur {
                            self.outline_text.insert(c, std::mem::take(&mut blocks));
                        }
                    }
                    if k.len >= 16 {
                        let reference = self.i32(k.body);
                        let id = self.i32(k.body + 12);
                        if r.inst == 0 {
                            self.slide_refs.push(reference);
                            cur = Some(reference);
                        } else {
                            self.id_to_persist.insert(id, reference);
                        }
                    }
                }
                0x0F9F => {
                    if let Some(t) = text.take() {
                        let style = pending_style.take().and_then(|st| self.style(&st, t.len()));
                        blocks.push(TextBlock { kind: head, text: t, style });
                    }
                    head = if k.len >= 4 { self.i32(k.body) } else { 4 };
                }
                0x0FA0 => {
                    if let Some(t) = text.take() {
                        let style = pending_style.take().and_then(|st| self.style(&st, t.len()));
                        blocks.push(TextBlock { kind: head, text: t, style });
                    }
                    text = Some(utf16le(&self.s[k.body..k.body + (k.len & !1)]).encode_utf16().collect());
                }
                0x0FA8 => {
                    if let Some(t) = text.take() {
                        let style = pending_style.take().and_then(|st| self.style(&st, t.len()));
                        blocks.push(TextBlock { kind: head, text: t, style });
                    }
                    text = Some(cp1252(&self.s[k.body..k.body + k.len]).encode_utf16().collect());
                }
                0x0FA1 => {
                    pending_style = Some(k);
                    if let Some(t) = text.take() {
                        let style = pending_style.take().and_then(|st| self.style(&st, t.len()));
                        blocks.push(TextBlock { kind: head, text: t, style });
                    }
                }
                _ => {}
            }
        }
        if let Some(t) = text.take() {
            let style = pending_style.take().and_then(|st| self.style(&st, t.len()));
            blocks.push(TextBlock { kind: head, text: t, style });
        }
        if r.inst == 0 {
            if let Some(c) = cur {
                self.outline_text.insert(c, blocks);
            }
        }
    }

    /// Shape properties (OfficeArtFOPT): property id -> value; complex data is not needed here.
    fn opt(&self, r: &Rec) -> BTreeMap<i32, i32> {
        let mut m = BTreeMap::new();
        for i in 0..r.inst {
            let o = r.body + i as usize * 6;
            if o + 6 > r.end() {
                break;
            }
            m.insert(self.u16(o) & 0x3FFF, self.i32(o + 2));
        }
        m
    }

    /// A colour from a slide's scheme (8 entries) or literal RGB; None for system colours this reader cannot resolve.
    fn color(&self, v: Option<i32>, scheme: &[i32; 8]) -> Option<i32> {
        let v = v?;
        let flags = ((v as u32 >> 24) & 0xFF) as i32;
        if flags & 0x08 != 0 {
            scheme.get((v & 0xFF) as usize).copied()
        } else if flags & 0x10 != 0 {
            None
        } else {
            Some(swap_rb(v))
        }
    }

    fn text_color(&self, v: i32, scheme: &[i32; 8]) -> Option<i32> {
        match ((v as u32 >> 24) & 0xFF) as i32 {
            0xFE => Some(swap_rb(v)),
            idx @ 0..=7 => Some(scheme[idx as usize]),
            _ => None,
        }
    }

    fn scheme(&self, r: Option<&Rec>) -> Option<[i32; 8]> {
        let r = r?;
        let a = self.kids(r).into_iter().find(|k| k.kind == 0x07F0 && k.inst == 1 && k.len >= 32)?;
        let mut out = [0i32; 8];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = swap_rb(self.i32(a.body + i * 4));
        }
        Some(out)
    }

    fn picture(&mut self, index: i32) -> Option<Picture> {
        let off = *self.blips.get(usize::try_from(index.checked_sub(1)?).ok()?)?;
        let ps = self.pics.as_ref()?;
        if off < 0 || off as i64 + 8 > ps.len() as i64 {
            return None;
        }
        let off = off as usize;
        let vi = u16_at(ps, off)?;
        let inst = vi >> 4;
        let kind = u16_at(ps, off + 2)?;
        let len = i32_at(ps, off + 4)?;
        if len < 0 || off as i64 + 8 + len as i64 > ps.len() as i64 {
            return None;
        }
        let uids = match inst {
            0x46B | 0x6E3 | 0x6E1 | 0x7A9 => 2,
            _ => 1,
        };
        let start = off + 8 + 16 * uids + 1;
        if start >= off + 8 + len as usize {
            return None;
        }
        let data = ps[start..off + 8 + len as usize].to_vec();
        match kind {
            0xF01D | 0xF02A | 0xF01E => Picture::of(data),
            0xF01F => Picture::of(bmp(&data)),
            _ => {
                self.undrawable += 1;
                None
            }
        }
    }
}

/// A stored BGR colour as ARGB.
fn swap_rb(v: i32) -> i32 {
    ((0xFFu32 << 24) | ((v as u32 & 0xFF) << 16) | (v as u32 & 0xFF00) | ((v as u32 >> 16) & 0xFF)) as i32
}

/// A device-independent bitmap as a .bmp file (adds the 14-byte file header).
pub(crate) fn bmp(d: &[u8]) -> Vec<u8> {
    if d.len() < 40 {
        return d.to_vec();
    }
    let le = |o: usize| i32_at(d, o).unwrap_or(0);
    let hs = le(0);
    let bits = u16_at(d, 14).unwrap_or(0);
    let used = le(32);
    let comp = le(16);
    let pal = (if used != 0 { used } else if bits <= 8 { 1 << bits } else { 0 })
        .wrapping_mul(4)
        .wrapping_add(if comp == 3 && hs == 40 { 12 } else { 0 });
    let total = 14 + d.len() as i32;
    let off_bits = 14i32.wrapping_add(hs).wrapping_add(pal);
    let mut h = vec![b'B', b'M'];
    h.extend_from_slice(&total.to_le_bytes());
    h.extend_from_slice(&[0, 0, 0, 0]);
    h.extend_from_slice(&off_bits.to_le_bytes());
    h.extend_from_slice(d);
    h
}

impl PptReader {
    fn style(&self, r: &Rec, text_len: usize) -> Option<(Vec<(i32, ParaStyle)>, Vec<(i32, ChrStyle)>)> {
        // Reads may run past the record into the stream, as the Kotlin reader's did; past the stream the whole
        // style is dropped (it caught the index error).
        let u16s = |o: usize| u16_at(&self.s, o);
        let i32s = |o: usize| i32_at(&self.s, o);
        let mut o = r.body;
        let end = r.end();
        let mut paras: Vec<(i32, ParaStyle)> = Vec::new();
        let mut chars: Vec<(i32, ChrStyle)> = Vec::new();
        let mut got: i32 = 0;
        while got < text_len as i32 + 1 && o + 10 <= end {
            let count = i32s(o)?;
            let level = u16s(o + 4)?;
            let m = i32s(o + 6)?;
            o += 10;
            let (mut bullet, mut bch, mut align, mut spacing) = (None, None, None, None);
            if m & 0xF != 0 {
                let f = u16s(o)?;
                o += 2;
                if m & 0x1 != 0 {
                    bullet = Some(f & 0x1 != 0);
                }
            }
            if m & 0x80 != 0 {
                bch = Some(u16s(o)? as u16);
                o += 2;
            }
            if m & 0x10 != 0 {
                o += 2;
            }
            if m & 0x40 != 0 {
                o += 2;
            }
            if m & 0x20 != 0 {
                o += 4;
            }
            if m & 0x800 != 0 {
                align = Some(u16s(o)?);
                o += 2;
            }
            if m & 0x1000 != 0 {
                let v = u16s(o)? as u16 as i16 as i32;
                if (1..=1000).contains(&v) {
                    spacing = Some(v as f32 / 100.0);
                }
                o += 2;
            }
            if m & 0x2000 != 0 {
                o += 2;
            }
            if m & 0x4000 != 0 {
                o += 2;
            }
            if m & 0x100 != 0 {
                o += 2;
            }
            if m & 0x400 != 0 {
                o += 2;
            }
            if m & 0x8000 != 0 {
                o += 2;
            }
            if m & 0x10_0000 != 0 {
                let n = u16s(o)?;
                o += 2 + 4 * n as usize;
            }
            if m & 0x1_0000 != 0 {
                o += 2;
            }
            if m & 0xE_0000 != 0 {
                o += 2;
            }
            if m & 0x20_0000 != 0 {
                o += 2;
            }
            paras.push((count, ParaStyle { level: level.clamp(0, 4), bullet, bullet_char: bch, align, spacing }));
            got = got.wrapping_add(count);
            if count <= 0 {
                break;
            }
        }
        got = 0;
        while got < text_len as i32 + 1 && o + 8 <= end {
            let count = i32s(o)?;
            let m = i32s(o + 4)?;
            o += 8;
            let (mut bold, mut italic, mut und, mut font, mut size, mut col) = (None, None, None, None, None, None);
            if m & 0x3FFF != 0 {
                let f = u16s(o)?;
                o += 2;
                if m & 1 != 0 {
                    bold = Some(f & 1 != 0);
                }
                if m & 2 != 0 {
                    italic = Some(f & 2 != 0);
                }
                if m & 4 != 0 {
                    und = Some(f & 4 != 0);
                }
            }
            if m & 0x1_0000 != 0 {
                font = Some(u16s(o)?);
                o += 2;
            }
            if m & 0x20_0000 != 0 {
                o += 2;
            }
            if m & 0x40_0000 != 0 {
                o += 2;
            }
            if m & 0x80_0000 != 0 {
                o += 2;
            }
            if m & 0x2_0000 != 0 {
                size = Some(u16s(o)?);
                o += 2;
            }
            if m & 0x4_0000 != 0 {
                col = Some(i32s(o)?);
                o += 4;
            }
            if m & 0x8_0000 != 0 {
                o += 2;
            }
            if m & 0x10_0000 != 0 {
                o += 4;
            }
            if m & 0x100_0000 != 0 {
                o += 2;
            }
            if m & 0x200_0000 != 0 {
                o += 2;
            }
            if m & 0x400_0000 != 0 {
                o += 4;
            }
            chars.push((count, ChrStyle { bold, italic, underline: und, font, size, color: col }));
            got = got.wrapping_add(count);
            if count <= 0 {
                break;
            }
        }
        Some((paras, chars))
    }

    /// SlideAtom fields of a Slide or MainMaster record: (masterId, notesId, flags).
    fn atom(&self, r: &Rec) -> Option<(i32, i32, i32)> {
        let a = self.kid(r, 0x03EF).filter(|a| a.len >= 22)?;
        Some((self.i32(a.body + 12), self.i32(a.body + 16), self.u16(a.body + 20)))
    }

    fn slide(&mut self, off: i32, reference: i32) -> Option<SlideM> {
        let r = self.rec(off as i64, self.s.len())?;
        let a = self.atom(&r);
        let master = a.and_then(|(master_id, _, _)| self.id_to_persist.get(&master_id).copied())
            .and_then(|p| self.persist.get(&p).copied())
            .and_then(|o| self.rec(o as i64, self.s.len()));
        let master_atom = master.as_ref().and_then(|m| self.atom(m));
        let master2 = master_atom.and_then(|(master_id, _, _)| self.id_to_persist.get(&master_id).copied())
            .and_then(|p| self.persist.get(&p).copied())
            .and_then(|o| self.rec(o as i64, self.s.len())); // a title master's main master
        let flags = a.map(|(_, _, f)| f).unwrap_or(0x7);
        let sch = (if flags & 0x2 == 0 { self.scheme(Some(&r)) } else { None })
            .or_else(|| self.scheme(master.as_ref()))
            .or_else(|| self.scheme(master2.as_ref()))
            .unwrap_or([
                0xFFFF_FFFFu32 as i32,
                0xFF00_0000u32 as i32,
                0xFF80_8080u32 as i32,
                0xFF00_0000u32 as i32,
                0xFFBB_E0E3u32 as i32,
                0xFF33_3399u32 as i32,
                0xFF00_9999u32 as i32,
                0xFF99_CC00u32 as i32,
            ]);
        let mut shapes: Vec<SShape> = Vec::new();
        let mut bg: Option<i32> = None;
        // The master's background and artwork first, unless the slide has its own.
        let mut masters: Vec<Rec> = Vec::new();
        if let (Some(m2), Some((_, _, mf))) = (master2, master_atom) {
            if mf & 0x1 != 0 {
                masters.push(m2);
            }
        }
        if let Some(m) = master {
            masters.push(m);
        }
        if flags & 0x4 != 0 {
            for m in masters.iter().rev() {
                let b = self.background(m, &sch, &mut shapes);
                if b.is_some() || !shapes.is_empty() {
                    bg = b;
                    break;
                }
            }
        } else {
            bg = self.background(&r, &sch, &mut shapes);
        }
        if flags & 0x1 != 0 {
            for m in &masters {
                self.drawing(m, &sch, &mut shapes, true, &[]);
            }
        }
        let outline = self.outline_text.get(&reference).cloned().unwrap_or_default();
        self.drawing(&r, &sch, &mut shapes, false, &outline);
        let notes = a
            .and_then(|(_, notes_id, _)| if notes_id != 0 { Some(notes_id) } else { None })
            .and_then(|id| self.id_to_persist.get(&id).copied())
            .and_then(|p| self.persist.get(&p).copied())
            .and_then(|o| self.rec(o as i64, self.s.len()))
            .map(|n| self.notes_text(&n))
            .unwrap_or_default();
        let info = self.kid(&r, 0x03F9).filter(|i| i.len >= 12);
        let hidden = info.map(|i| self.u16(i.body + 10) & 0x4 != 0).unwrap_or(false);
        let transition = match info.map(|i| self.u8(i.body + 9)) {
            Some(5 | 6 | 23) => 1,   // fade
            Some(20) => 2,           // push
            Some(10 | 9 | 13) => 3,  // wipe
            Some(4 | 7) => 4,        // cover
            Some(11 | 27) => 5,      // zoom
            _ => 0,
        };
        Some(SlideM { shapes, bg, notes, transition, hidden, fx: None, anims: Vec::new() })
    }

    fn notes_text(&self, r: &Rec) -> String {
        let mut out: Vec<String> = Vec::new();
        fn walk(reader: &PptReader, x: &Rec, depth: i32, head: &mut i32, out: &mut Vec<String>) {
            for k in reader.kids(x) {
                match k.kind {
                    0x0F9F => {
                        if k.len >= 4 {
                            *head = reader.i32(k.body);
                        }
                    }
                    0x0FA0 => {
                        if *head == 2 {
                            out.push(utf16le(&reader.s[k.body..k.body + (k.len & !1)]));
                        }
                    }
                    0x0FA8 => {
                        if *head == 2 {
                            out.push(cp1252(&reader.s[k.body..k.body + k.len]));
                        }
                    }
                    _ => {
                        if k.container() && depth < 16 {
                            walk(reader, &k, depth + 1, head, out);
                        }
                    }
                }
            }
        }
        walk(self, r, 0, &mut -1, &mut out);
        let joined = out
            .iter()
            .map(|t| t.replace(['\r', '\u{B}'], "\n"))
            .collect::<Vec<_>>()
            .join("\n");
        kt_trim(&joined).to_string()
    }

    /// The background shape of a drawing: its fill colour (a picture fill becomes a full-slide picture in `shapes`).
    fn background(&mut self, r: &Rec, sch: &[i32; 8], shapes: &mut Vec<SShape>) -> Option<i32> {
        let dg = self.find(r, 0xF002, 0)?;
        let bg_sp = self.kids(&dg).into_iter().find(|k| {
            k.kind == 0xF004
                && self.kid(k, 0xF00A).map(|f| f.len >= 8 && self.i32(f.body + 4) & 0x400 != 0).unwrap_or(false)
        })?;
        let o = self.props(&bg_sp, false);
        let fill_type = o.get(&0x0180).copied().unwrap_or(0);
        if (2..=3).contains(&fill_type) {
            if let Some(pic) = o.get(&0x0186).copied().and_then(|i| self.picture(i)) {
                shapes.push(SShape { x: 0.0, y: 0.0, w: 1.0, h: 1.0, image: Some(pic), ..SShape::default() });
                return None;
            }
        }
        Some(self.color(o.get(&0x0181).copied(), sch).unwrap_or(sch[0]))
    }

    /// A shape's properties over the file's defaults. A placeholder takes no fill or line from the defaults: it
    /// follows its master placeholder, which PowerPoint draws unfilled unless the slide's own shape says otherwise
    /// (POI's SampleShow.ppt has a blue default fill that covered its titles).
    fn props(&self, sp: &Rec, placeholder: bool) -> BTreeMap<i32, i32> {
        let mut m = self.dgg_opt.clone();
        if placeholder {
            m.retain(|k, _| !(0x0180..=0x01FF).contains(k));
        }
        for k in self.kids(sp) {
            if k.kind == 0xF00B || k.kind == 0xF122 {
                m.extend(self.opt(&k));
            }
        }
        m
    }

    fn drawing(&mut self, r: &Rec, sch: &[i32; 8], out: &mut Vec<SShape>, artwork_only: bool, outline: &[TextBlock]) {
        let Some(dg) = self.find(r, 0xF002, 0) else { return };
        let Some(top) = self.kid(&dg, 0xF003) else { return };
        self.group(&top, None, None, sch, out, artwork_only, outline, 0);
    }

    /// Shapes of a group; `from` is the group's own coordinate box and `to` where it lands on the slide (None at the top level).
    #[allow(clippy::too_many_arguments)]
    fn group(&mut self, g: &Rec, from: Option<Box2>, to: Option<Box2>, sch: &[i32; 8], out: &mut Vec<SShape>, artwork_only: bool, outline: &[TextBlock], depth: i32) {
        let map = |b: Box2| -> Box2 {
            let (Some(from), Some(to)) = (from, to) else { return b };
            let sx = (to.r - to.l) / if from.r - from.l == 0.0 { 1.0 } else { from.r - from.l };
            let sy = (to.b - to.t) / if from.b - from.t == 0.0 { 1.0 } else { from.b - from.t };
            Box2 {
                l: to.l + (b.l - from.l) * sx,
                t: to.t + (b.t - from.t) * sy,
                r: to.l + (b.r - from.l) * sx,
                b: to.t + (b.b - from.t) * sy,
            }
        };
        for (i, k) in self.kids(g).into_iter().enumerate() {
            if k.kind == 0xF003 && depth < 8 {
                let Some(head) = self.kids(&k).into_iter().find(|c| c.kind == 0xF004) else { continue };
                let spgr = self.kid(&head, 0xF009).filter(|a| a.len >= 16).map(|a| Box2 {
                    l: self.i32(a.body) as f32,
                    t: self.i32(a.body + 4) as f32,
                    r: self.i32(a.body + 8) as f32,
                    b: self.i32(a.body + 12) as f32,
                });
                let at = self.anchor(&head).map(map);
                self.group(&k, spgr, at, sch, out, artwork_only, outline, depth + 1);
                continue;
            }
            if k.kind != 0xF004 || (i == 0 && depth == 0) {
                continue; // the first shape of the top group is the patriarch
            }
            if depth > 0 && i == 0 {
                continue; // a nested group's own record
            }
            self.shape(&k, &map, sch, out, artwork_only, outline);
        }
    }

    fn anchor(&self, sp: &Rec) -> Option<Box2> {
        if let Some(a) = self.kid(sp, 0xF010) {
            return if a.len >= 16 {
                Some(Box2 {
                    l: self.i32(a.body + 4) as f32,
                    t: self.i32(a.body) as f32,
                    r: self.i32(a.body + 8) as f32,
                    b: self.i32(a.body + 12) as f32,
                })
            } else if a.len >= 8 {
                Some(Box2 {
                    l: self.i16(a.body + 2) as f32,
                    t: self.i16(a.body) as f32,
                    r: self.i16(a.body + 4) as f32,
                    b: self.i16(a.body + 6) as f32,
                })
            } else {
                None
            };
        }
        self.kid(sp, 0xF00F).filter(|a| a.len >= 16).map(|a| Box2 {
            l: self.i32(a.body) as f32,
            t: self.i32(a.body + 4) as f32,
            r: self.i32(a.body + 8) as f32,
            b: self.i32(a.body + 12) as f32,
        })
    }

    fn shape(&mut self, sp: &Rec, map: &dyn Fn(Box2) -> Box2, sch: &[i32; 8], out: &mut Vec<SShape>, artwork_only: bool, outline: &[TextBlock]) {
        let Some(fsp) = self.kid(sp, 0xF00A) else { return };
        let kind = fsp.inst;
        let fl = if fsp.len >= 8 { self.i32(fsp.body + 4) } else { 0 };
        if fl & 0x8 != 0 || fl & 0x400 != 0 {
            return; // deleted, background
        }
        let client = self.kid(sp, 0xF011);
        let ph_type = client
            .as_ref()
            .and_then(|c| self.find(c, 0x0BC3, 0))
            .filter(|p| p.len >= 8)
            .map(|p| self.u8(p.body + 4));
        if artwork_only && ph_type.map(|p| p != 0).unwrap_or(false) {
            return; // master placeholders are templates for the slide's own
        }
        let Some(raw) = self.anchor(sp) else { return };
        let b0 = map(raw);
        let o = self.props(sp, ph_type.is_some());
        let mut rot = o.get(&0x0004).copied().unwrap_or(0) as f32 / 65536.0;
        rot = ((rot % 360.0) + 360.0) % 360.0;
        // PowerPoint stores the anchor of a shape turned near 90° with its width and height swapped.
        let b = if (45.0..=135.0).contains(&rot) || (225.0..=315.0).contains(&rot) {
            let cx = (b0.l + b0.r) / 2.0;
            let cy = (b0.t + b0.b) / 2.0;
            let hw = (b0.b - b0.t) / 2.0;
            let hh = (b0.r - b0.l) / 2.0;
            Box2 { l: cx - hw, t: cy - hh, r: cx + hw, b: cy + hh }
        } else {
            b0
        };
        if fl & 0x40 != 0 && fl & 0x80 != 0 {
            rot = (rot + 180.0) % 360.0;
        }
        let (mut x, mut y) = (b.l / self.slide_w as f32, b.t / self.slide_h as f32);
        let (mut w, mut h) = ((b.r - b.l) / self.slide_w as f32, (b.b - b.t) / self.slide_h as f32);
        if w < 0.0 {
            x += w;
            w = -w;
        }
        if h < 0.0 {
            y += h;
            h = -h;
        }
        let blip_id = o.get(&0x0104).copied();
        if kind == 75 || (blip_id.map(|i| i > 0).unwrap_or(false) && kind != 202) {
            let Some(blip_id) = blip_id else { return };
            if let Some(pic) = self.picture(blip_id) {
                out.push(SShape { x, y, w, h, image: Some(pic), rotation: rot, ..SShape::default() });
            }
            return;
        }
        let fill_bools = o.get(&0x01BF).copied().unwrap_or(0);
        let filled = if fill_bools & 0x10_0000 != 0 {
            fill_bools & 0x10 != 0
        } else {
            kind != 202 && kind != 20 && ph_type.is_none()
        };
        let line_bools = o.get(&0x01FF).copied().unwrap_or(0);
        let lined = if line_bools & 0x8_0000 != 0 {
            line_bools & 0x8 != 0
        } else {
            kind != 202 && ph_type.is_none()
        };
        let fill_type = o.get(&0x0180).copied().unwrap_or(0);
        if filled && (2..=3).contains(&fill_type) {
            if let Some(pic) = o.get(&0x0186).copied().and_then(|i| self.picture(i)) {
                out.push(SShape { x, y, w, h, image: Some(pic), rotation: rot, ..SShape::default() });
            }
        }
        let fill = if filled && !(2..=3).contains(&fill_type) && kind != 20 && kind != 32 {
            self.color(Some(o.get(&0x0181).copied().unwrap_or(0xFF_FFFF)), sch)
        } else {
            None
        };
        let line = if lined { self.color(Some(o.get(&0x01C0).copied().unwrap_or(0)), sch) } else { None };
        let geom = match kind {
            1 | 202 => "rect",
            2 => "roundRect",
            3 => "ellipse",
            4 => "diamond",
            5 => "triangle",
            7 => "parallelogram",
            9 => "hexagon",
            10 => "octagon",
            11 => "plus",
            12 => "star5",
            13 => "rightArrow",
            15 | 56 => "pentagon",
            55 => "chevron",
            61 | 62 => "wedgeRectCallout",
            66 => "leftArrow",
            67 => "downArrow",
            68 => "upArrow",
            74 => "heart",
            20 | 32 => {
                if (fl & 0x40 != 0) != (fl & 0x80 != 0) {
                    "lineInv"
                } else {
                    "line"
                }
            }
            _ => "rect",
        };
        // Text: in the shape's own text box, or a reference into the slide list's outline text.
        let mut block: Option<TextBlock> = None;
        if let Some(tb) = self.kid(sp, 0xF00D) {
            let mut head = 4i32;
            let mut text: Option<Vec<u16>> = None;
            let mut st: Option<Rec> = None;
            for k in self.kids(&tb) {
                match k.kind {
                    0x0F9F => {
                        if k.len >= 4 {
                            head = self.i32(k.body);
                        }
                    }
                    0x0FA0 => text = Some(utf16le(&self.s[k.body..k.body + (k.len & !1)]).encode_utf16().collect()),
                    0x0FA8 => text = Some(cp1252(&self.s[k.body..k.body + k.len]).encode_utf16().collect()),
                    0x0FA1 => st = Some(k),
                    0x0F9E => {
                        if k.len >= 4 {
                            block = outline.get(self.i32(k.body) as usize).cloned();
                        }
                    }
                    _ => {}
                }
            }
            if block.is_none() {
                if let Some(text) = text {
                    let style = st.and_then(|st| self.style(&st, text.len()));
                    block = Some(TextBlock { kind: head, text, style });
                }
            }
        }
        let kind_of_text = block.as_ref().map(|b| b.kind).unwrap_or(match ph_type {
            Some(0x0D | 0x0F | 0x11) => 0,
            Some(0x0E | 0x10 | 0x12) => 1,
            _ => 4,
        });
        let lines = block.as_ref().map(|b| self.lines(b, sch)).unwrap_or_default();
        if lines.is_empty() && fill.is_none() && line.is_none() {
            return;
        }
        let anchor_text = o.get(&0x0087).copied().unwrap_or(if kind_of_text == 0 || kind_of_text == 6 { 1 } else { 0 }) % 3;
        let mut shp = SShape {
            x,
            y,
            w,
            h,
            lines,
            fill,
            geom: geom.to_string(),
            anchor: anchor_text,
            line,
            rotation: rot,
            ..SShape::default()
        };
        if let Some(ai) = client.as_ref().and_then(|c| self.find(c, 0x0FF1, 0)).filter(|a| a.len >= 24) {
            let order = self.i16(ai.body + 16);
            if order > 0 {
                shp.build = order;
                shp.effect = match self.u8(ai.body + 21) {
                    0 => 1,        // appear
                    12 => 2,       // fly in
                    10 | 9 | 13 => 4, // wipe
                    11 | 27 => 3,  // zoom
                    _ => 0,        // fade
                };
            }
        }
        out.push(shp);
    }

    fn lines(&self, tb: &TextBlock, sch: &[i32; 8]) -> Vec<SLine> {
        let title = tb.kind == 0 || tb.kind == 6;
        let body = matches!(tb.kind, 1 | 5 | 7 | 8);
        let mut para_at: Vec<Option<ParaStyle>> = Vec::new();
        let mut chr_at: Vec<Option<ChrStyle>> = Vec::new();
        if let Some((paras, chars)) = &tb.style {
            for (n, p) in paras {
                let take = (*n as i64).min(tb.text.len() as i64 + 1 - para_at.len() as i64).max(0);
                for _ in 0..take {
                    para_at.push(Some(p.clone()));
                }
            }
            for (n, c) in chars {
                let take = (*n as i64).min(tb.text.len() as i64 + 1 - chr_at.len() as i64).max(0);
                for _ in 0..take {
                    chr_at.push(Some(c.clone()));
                }
            }
        }
        let mut out = Vec::new();
        let txt = &tb.text;
        let mut start = 0usize;
        let mut i = 0usize;
        while i <= txt.len() {
            if i == txt.len() || txt[i] == '\r' as u16 || txt[i] == '\u{B}' as u16 {
                let para = para_at.get(start).cloned().flatten();
                let ch = chr_at.get(start).cloned().flatten();
                let words_units: Vec<u16> = txt[start..i]
                    .iter()
                    .map(|&u| if u == '\t' as u16 { ' ' as u16 } else { u })
                    .filter(|&u| u >= ' ' as u16)
                    .collect();
                let words = String::from_utf16_lossy(&words_units);
                let lvl = para.as_ref().map(|p| p.level).unwrap_or(0);
                let size = ch
                    .as_ref()
                    .and_then(|c| c.size)
                    .map(|s| s as f32)
                    .filter(|s| (1.0..=4000.0).contains(s))
                    .unwrap_or(if title {
                        44.0
                    } else if body {
                        [32.0, 28.0, 24.0, 20.0, 20.0][lvl.clamp(0, 4) as usize]
                    } else {
                        18.0
                    });
                let bullet = para.as_ref().and_then(|p| p.bullet).unwrap_or(body && tb.kind == 1);
                let bch = para
                    .as_ref()
                    .and_then(|p| p.bullet_char)
                    .filter(|c| *c >= 0x20)
                    .map(map_bullet)
                    .unwrap_or_else(|| "•".to_string());
                let color = ch
                    .as_ref()
                    .and_then(|c| c.color)
                    .and_then(|c| self.text_color(c, sch))
                    .unwrap_or(if title { sch[3] } else { sch[1] });
                if !kt_blank(&words) {
                    out.push(SLine {
                        text: words,
                        size_pt: size,
                        bold: ch.as_ref().and_then(|c| c.bold).unwrap_or(false),
                        bullet,
                        color: Some(color),
                        italic: ch.as_ref().and_then(|c| c.italic).unwrap_or(false),
                        align: match para.as_ref().and_then(|p| p.align) {
                            Some(0) => 0,
                            Some(1) => 1,
                            Some(2) => 2,
                            Some(3 | 4) => 0,
                            _ => {
                                if tb.kind == 5 || tb.kind == 6 {
                                    1
                                } else {
                                    -1
                                }
                            }
                        },
                        level: lvl,
                        bullet_char: bch,
                        underline: ch.as_ref().and_then(|c| c.underline).unwrap_or(false),
                        font: ch
                            .as_ref()
                            .and_then(|c| c.font)
                            .and_then(|f| self.fonts.get(f as usize))
                            .filter(|f| !kt_blank(f))
                            .cloned(),
                        spacing: para.as_ref().and_then(|p| p.spacing).unwrap_or(1.0).clamp(0.5, 3.0),
                        ..SLine::default()
                    });
                }
                start = i + 1;
            }
            i += 1;
        }
        out
    }
}

/// A rectangle in slide master units.
#[derive(Clone, Copy)]
struct Box2 {
    l: f32,
    t: f32,
    r: f32,
    b: f32,
}

fn map_bullet(c: u16) -> String {
    match c {
        0x00A7 => "▪".into(), // §
        0x00D8 => "➢".into(), // Ø
        0x00FC => "✓".into(), // ü
        0x0071 => "❑".into(), // q
        0x0076 => "❖".into(), // v
        0x006E => "■".into(), // n
        0x006C => "●".into(), // l
        0xF0A7 => "▪".into(),
        0xF0D8 => "➢".into(),
        0xF0FC => "✓".into(),
        0xF06C => "●".into(),
        0xF06E => "■".into(),
        0xF000..=0xF0FF => "•".into(),
        _ => char::from_u32(c as u32).map(|c| c.to_string()).unwrap_or_else(|| "\u{FFFD}".into()),
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn corpus(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/corpus/{name}", env!("CARGO_MANIFEST_DIR"))).expect("corpus file")
    }
    fn complex(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/complex/{name}", env!("CARGO_MANIFEST_DIR"))).expect("complex file")
    }
    fn doc_text(d: &Doc) -> String {
        d.paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n")
    }
    fn deck_text(d: &Deck) -> String {
        d.slides
            .iter()
            .flat_map(|s| s.shapes.iter().flat_map(|sh| sh.lines.iter().map(|l| l.text.clone())))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A 512-byte-sector compound file whose directory chain points at itself forever (HostileInputTest).
    fn cyclic_cfb(sector_shift: u16) -> Vec<u8> {
        let ssz = 512;
        let mut b = vec![0u8; ssz * 3];
        let put32 = |b: &mut Vec<u8>, o: usize, v: i32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        let put16 = |b: &mut Vec<u8>, o: usize, v: u16| b[o..o + 2].copy_from_slice(&v.to_le_bytes());
        b[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
        put16(&mut b, 0x1E, sector_shift);
        put16(&mut b, 0x20, 6);
        put32(&mut b, 0x30, 1); // directory starts at sector 1
        put32(&mut b, 0x38, 4096);
        put32(&mut b, 0x3C, -2);
        put32(&mut b, 0x44, -2);
        put32(&mut b, 0x48, 0);
        for i in 0..109 {
            put32(&mut b, 0x4C + i * 4, -1);
        }
        put32(&mut b, 0x4C, 0); // FAT lives in sector 0 (file offset 512)
        for i in 0..ssz / 4 {
            put32(&mut b, ssz + i * 4, -1);
        }
        put32(&mut b, ssz + 4, 1); // FAT[1] = 1 -> the directory chain loops on itself
        b
    }

    #[test]
    fn cfb_streams_and_hostile_files() {
        let cfb = Cfb::new(corpus("report.doc")).unwrap();
        assert!(cfb.open("WordDocument").is_some());
        assert!(cfb.open("worddocument").is_some(), "stream names match without case");
        assert!(cfb.open("NoSuchStream").is_none());
        // Before the fix this looped a million times, writing ~512 MB. Now each sector is read once.
        assert_eq!(Cfb::new(cyclic_cfb(9)).unwrap().open("WordDocument"), None);
        assert!(Cfb::new(cyclic_cfb(31)).is_err(), "invalid sector size is refused");
        assert!(read_doc(&cyclic_cfb(9)).is_err(), "truncated legacy doc gives an error");
        assert_eq!(read_doc(b"hello").unwrap_err(), "Not a legacy Office file");
        assert!(read_xls(&vec![0u8; 600]).is_err());
        assert!(read_ppt_outline(&vec![0u8; 600]).is_err());
        assert!(read_ppt(&vec![0u8; 600]).is_err());
    }

    #[test]
    fn doc_corpus_and_complex() {
        let report = read_doc(&corpus("report.doc")).unwrap();
        assert_eq!(report.paras.len(), 14);
        assert_eq!(report.paras[0].text(), "Quarterly report");
        let runs = &report.paras[2].runs;
        assert!(runs.iter().any(|r| r.text == "bold" && r.b && !r.i && !r.u), "bold run: {runs:?}");
        assert!(runs.iter().any(|r| r.text == "italic" && r.i), "italic run: {runs:?}");
        assert!(runs.iter().any(|r| r.text == "underlined" && r.u), "underlined run: {runs:?}");

        // ComplexFilesTest.legacyDocOpensAndSavesModern
        let m = read_doc(&complex("complex.doc")).unwrap();
        let t = doc_text(&m);
        assert!(t.contains("COMPLEX-DOCX-TITLE"), "doc title");
        assert!(t.contains("COMPLEX-FILLER-50"), "doc filler");
        assert!(m.paras.len() > 100, "doc paras {}", m.paras.len());
        assert_eq!(m.paras.len(), 180);
        assert!(m.paras.iter().any(|p| p.table.is_some()));
    }

    #[test]
    fn xls_formula_tokens() {
        // LegacyFormulaTest, case for case.
        let dec = |v: &[u8]| decode_xls_formula(v, 0, v.len() as i32);
        let a1: [u8; 5] = [0x24, 0, 0, 0x00, 0xC0];
        let cat = |parts: &[&[u8]]| parts.concat();
        assert_eq!(dec(&cat(&[&a1, &[0x1E, 2, 0, 0x03]])).as_deref(), Some("A1+2"));
        assert_eq!(dec(&[0x24, 0, 0, 0, 0]).as_deref(), Some("$A$1"));
        assert_eq!(dec(&[0x25, 0, 0, 1, 0, 0x00, 0xC0, 0x01, 0xC0, 0x22, 1, 4, 0]).as_deref(), Some("SUM(A1:B2)"));
        assert_eq!(dec(&cat(&[&a1, &[0x19, 0x10, 0, 0]])).as_deref(), Some("SUM(A1)"));
        assert_eq!(dec(&cat(&[&a1, &[0x1E, 2, 0, 0x03, 0x15, 0x1E, 3, 0, 0x05]])).as_deref(), Some("(A1+2)*3"));
        assert_eq!(dec(&[0x1E, 2, 0, 0x1E, 3, 0, 0x05, 0x1E, 1, 0, 0x03]).as_deref(), Some("2*3+1"));
        assert_eq!(dec(&[0x1E, 1, 0, 0x1E, 2, 0, 0x1E, 3, 0, 0x03, 0x04]).as_deref(), Some("1-(2+3)"));
        assert_eq!(dec(&cat(&[&a1, &[0x17, 2, 0, b'h', b'i', 0x0C]])).as_deref(), Some("A1>=\"hi\""));
        assert_eq!(dec(&cat(&[&a1, &[0x1E, 2, 0, 0x21, 27, 0]])).as_deref(), Some("ROUND(A1,2)"));
        assert_eq!(dec(&[0x01, 0, 0, 0, 0]), None);
        assert_eq!(dec(&[0x39, 0, 0, 0, 0]), None);
        assert_eq!(dec(&[0x24, 0]), None, "truncated input does not throw");
    }

    #[test]
    fn xls_number_format_codes() {
        // XlsFormatsTest.formatCodes
        assert_eq!(xls_num_code(164, Some("[\\$-409]mmmm d, yyyy")), 5);
        assert_eq!(xls_num_code(165, Some("\"day\" 0")), 0);
        assert_eq!(xls_num_code(166, Some("0.000%")), 2);
        assert_eq!(xls_num_code(167, Some("h:mm")), 0);
        assert_eq!(xls_num_code(14, None), 5);
    }

    #[test]
    fn xls_corpus_and_complex() {
        // XlsFormatsTest: number formats and error cells of formats-errors.xls.
        let sheets = read_xls(&corpus("formats-errors.xls")).unwrap();
        let sheet = &sheets[0];
        // Formats that are not built in keep their own code.
        assert_eq!((sheet.fmt_of(0, 0).num, sheet.num_fmt_text.get(&(0, 0)).map(String::as_str)), (16, Some("0.0%")));
        assert_eq!((sheet.fmt_of(1, 0).num, sheet.num_fmt_text.get(&(1, 0)).map(String::as_str)), (16, Some("dd/mm/yyyy")));
        assert_eq!(sheet.fmt_of(2, 0).num, 4); // #,##0.00
        assert_eq!(sheet.fmt_of(3, 0).num, 1); // 0.00
        assert_eq!(sheet.fmt_of(4, 0).num, 0); // General
        assert_eq!(sheet.raw(0, 0), "0.065");
        assert_eq!(sheet.shown(0, 0), "6.5%");
        assert_eq!(sheet.shown(2, 0), "1,234.50");
        assert_eq!(sheet.shown(3, 0), "3.14");
        let codes = ["#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A"];
        for (i, code) in codes.iter().enumerate() {
            assert_eq!(sheet.shown(5, i as u32), *code);
        }
        assert_eq!(sheet.shown(6, 0), "TRUE");

        let sales = read_xls(&corpus("sales.xls")).unwrap();
        assert_eq!(sales.len(), 2);
        assert_eq!(sales[0].name, "Sales");
        assert!(!sales[0].entries().is_empty());

        // ComplexFilesTest: the complex workbook.
        let xls = read_xls(&complex("complex.xls")).unwrap();
        assert!(xls.len() >= 3, "xls sheets {}", xls.len());
        assert_eq!(xls[0].raw(0, 0), "Id");
        assert!(xls[0].rows() >= 300, "xls rows {}", xls[0].rows());
        assert!(xls[0].entries().iter().any(|(_, _, v)| v.contains("COMPLEX-XLS-TOTAL")), "xls total marker");
    }

    #[test]
    fn ppt_outline_corpus_and_complex() {
        let launch = read_ppt_outline(&corpus("launch.ppt")).unwrap();
        assert_eq!(launch.len(), 5);
        assert_eq!(launch[0].title, "Product launch");
        assert_eq!(launch[1].title, "Agenda");
        assert!(launch[1].body.contains("Details for the second level"));
        for name in ["lo-shapes.ppt", "lo-notes.ppt", "lo-classic.ppt", "poi-sampleshow.ppt"] {
            let slides = read_ppt_outline(&corpus(name)).unwrap();
            assert!(!slides.is_empty(), "{name} outline");
            assert!(slides.iter().any(|s| !s.title.is_empty() || !s.body.is_empty()), "{name} text");
        }
        let complex = read_ppt_outline(&complex("complex.ppt")).unwrap();
        assert!(complex.len() >= 20, "complex ppt outline slides {}", complex.len());
    }

    #[test]
    fn ppt_deck_corpus() {
        // PptReadTest.readsLayoutTextAndPictures
        let (d, _) = read_ppt(&corpus("launch.ppt")).unwrap();
        assert_eq!(d.slides.len(), 5);
        assert!((d.w_pt - 960.0).abs() < 1.0 && (d.h_pt - 540.0).abs() < 1.0, "size {}x{}", d.w_pt, d.h_pt);
        let title = d.slides[0].shapes.iter().find(|sh| sh.lines.iter().any(|l| l.text == "Product launch")).expect("title shape");
        assert!((title.lines[0].size_pt - 44.0).abs() < 0.1);
        assert_eq!(title.lines[0].font.as_deref(), Some("Calibri"));
        assert!((0.2..=0.5).contains(&title.y) && title.w > 0.5, "title sits in the upper half");
        let agenda: Vec<&SLine> = d.slides[1].shapes.iter().flat_map(|sh| sh.lines.iter()).collect();
        assert!(agenda.iter().find(|l| l.text == "Where we are").unwrap().bullet);
        assert_eq!(agenda.iter().find(|l| l.text == "Details for the second level").unwrap().level, 1);
        assert_eq!(d.slides[2].shapes.iter().filter(|sh| sh.image.is_some()).count(), 1);
        assert!(
            d.slides[2].shapes.iter().any(|sh| sh.fill == Some(0xFFFDE99Bu32 as i32) && sh.lines.iter().any(|l| l.text == "Rounded box")),
            "filled box"
        );
        let table: Vec<&str> = d.slides[3].shapes.iter().flat_map(|sh| sh.lines.iter().map(|l| l.text.as_str())).skip(1).collect();
        assert_eq!(table, ["Region", "Units", "North", "120", "South", "95"], "table cells");
        assert_eq!(d.slides[4].shapes.iter().flat_map(|sh| sh.lines.iter()).count(), 1);
        assert_eq!(
            d.slides[4].shapes.iter().flat_map(|sh| sh.lines.iter()).next().unwrap().text,
            "Thank you — धन्यवाद"
        );
        assert_eq!(read_ppt(&corpus("lo-notes.ppt")).unwrap().0.slides[0].notes, "Remember to thank the team.");

        // PptReadTest.placeholdersIgnoreTheDefaultFill
        let (d, _) = read_ppt(&corpus("poi-sampleshow.ppt")).unwrap();
        let title = d.slides[0]
            .shapes
            .iter()
            .find(|sh| sh.lines.iter().any(|l| l.text.starts_with("Title of the first slide")))
            .expect("poi title");
        assert_eq!(title.fill, None);
        let sub = d.slides[0].shapes.iter().find(|sh| sh.lines.iter().any(|l| l.text.starts_with("Subtitle"))).expect("poi subtitle");
        assert_eq!(sub.fill, None);
        assert!(
            d.slides[1].shapes.iter().flat_map(|sh| sh.lines.iter()).any(|l| l.text == "It has bullet points on it" && l.bullet),
            "second slide has its bullets"
        );

        for name in ["lo-shapes.ppt", "lo-notes.ppt", "lo-classic.ppt"] {
            let (d, _) = read_ppt(&corpus(name)).unwrap();
            assert!(!d.slides.is_empty(), "{name} slides");
            assert!(deck_text(&d).chars().any(|c| c.is_alphanumeric()), "{name} text");
        }
    }

    #[test]
    fn ppt_deck_complex() {
        // ComplexFilesTest.odpFodpAndLegacyPpt (the legacy half)
        let (legacy, _) = read_ppt(&complex("complex.ppt")).unwrap();
        assert!(legacy.slides.len() >= 20, "ppt slides {}", legacy.slides.len());
        assert!(deck_text(&legacy).contains("COMPLEX-PPTX-TITLE"), "ppt title");
    }
}
