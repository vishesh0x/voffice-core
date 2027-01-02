//! The code maps of Chinese, Japanese and Korean fonts in PDF files that have no map to letters of their own: how the bytes of a string
//! make codes, which letter a code is, and the number of its sign in Adobe's four sets (the widths of a font go by that number).
//!
//! There are no tables here. The signs of a set stand in the order of the national standard that it began with (JIS X 0208, GB 2312,
//! Big5, KS X 1001), so the order is made from the letters of that standard and a few exceptions.

use encoding_rs::{Encoding, BIG5, EUC_JP, EUC_KR, GB18030, SHIFT_JIS};
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Set {
    Japan,
    China,
    Taiwan,
    Korea,
}

impl Set {
    pub fn of(ordering: &[u8]) -> Option<Set> {
        Some(match ordering {
            b"Japan1" | b"Japan2" => Set::Japan,
            b"GB1" => Set::China,
            b"CNS1" => Set::Taiwan,
            b"Korea1" | b"KR" => Set::Korea,
            _ => return None,
        })
    }

    /// The number of the space of half an em, and that of "!" after it.
    fn half(self) -> (u32, u32) {
        match self {
            Set::Japan => (231, 232),
            Set::China => (7716, 814),
            Set::Taiwan => (13648, 13649),
            Set::Korea => (8094, 8095),
        }
    }

    /// The letters by the number of their sign, and back.
    fn signs(self) -> &'static (HashMap<u32, char>, HashMap<char, u32>) {
        static ALL: [OnceLock<(HashMap<u32, char>, HashMap<char, u32>)>; 4] = [OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new()];
        ALL[self as usize].get_or_init(|| signs(self))
    }

    pub fn letter(self, sign: u32) -> Option<char> {
        self.signs().0.get(&sign).copied()
    }
}

/// The letter of a code of two bytes.
fn letter2(e: &'static Encoding, code: u32) -> Option<char> {
    let t = e.decode_without_bom_handling_and_without_replacement(&[(code >> 8) as u8, code as u8])?.into_owned();
    let mut c = t.chars();
    c.next().filter(|_| c.next().is_none())
}

fn signs(set: Set) -> (HashMap<u32, char>, HashMap<char, u32>) {
    let mut by_sign = HashMap::new();
    let mut to_sign = HashMap::new();
    if set == Set::Japan {
        by_sign.insert(61, '¥');
    }
    let mut add = |sign: u32, c: char| {
        // Not a letter, but a place for one of the program's own.
        if ('\u{E000}'..='\u{F8FF}').contains(&c) {
            return;
        }
        by_sign.entry(sign).or_insert(c);
        to_sign.entry(c).or_insert(sign);
    };
    for c in 0x20..0x7Fu32 {
        let l = char::from(c as u8);
        add(c - 31, l);
        let (space, first) = set.half();
        add(if c == 0x20 { space } else { first + c - 0x21 }, l);
    }
    // The rows of a standard with 94 rows of 94 signs, as codes of two bytes.
    let rows = |from: u32, to: u32| (from..=to).flat_map(|r| (1..=94).map(move |k| (r + 0xA0) << 8 | (k + 0xA0)));
    let big5 = |from: u32, to: u32| (0xA1..=0xF9u32).flat_map(|l| (0x40..=0x7Eu32).chain(0xA1..=0xFE).map(move |t| l << 8 | t)).filter(move |c| (from..=to).contains(c));
    match set {
        Set::Japan => {
            for k in 0..63u32 {
                add(327 + k, char::from_u32(0xFF61 + k).unwrap_or(' '));
            }
            let known = |c: &u32| letter2(EUC_JP, *c).is_some();
            for (first, from, to) in [(633, 1, 7), (1125, 16, 47), (4090, 48, 84)] {
                // The last two signs of the standard came later and stand elsewhere.
                for (k, c) in rows(from, to).filter(known).take_while(|c| *c < 0xF4A5).enumerate() {
                    letter2(EUC_JP, c).into_iter().for_each(|l| add(first + k as u32, l));
                }
            }
        }
        Set::China => {
            // The signs for text from top to bottom (row 6) and six letters with marks (row 8) are later than the standard.
            let ends = [0xA2A0, 0xA2E2, 0xA2EE, 0xA2FC, 0xA3FE, 0xA4F3, 0xA5F6, 0xA6B8, 0xA6D8, 0xA6F5, 0xA7C1, 0xA7F1, 0xA8C0, 0xA8EA, 0xA9EF];
            let there = |c: &u32| {
                let gaps = [(0xA2A1, 0xA2B0), (0xA2E3, 0xA2E4), (0xA2EF, 0xA2F0), (0xA2FD, 0xA2FE), (0xA4F4, 0xA4FE), (0xA5F7, 0xA5FE), (0xA6B9, 0xA6C0), (0xA6F6, 0xA6FE), (0xA7C2, 0xA7D0), (0xA7F2, 0xA7FE), (0xA8C1, 0xA8C4), (0xA8EB, 0xA8FE), (0xA9A1, 0xA9A3)];
                *c <= ends[ends.len() - 1] && !gaps.iter().any(|(a, b)| (a..=b).contains(&c))
            };
            for (k, c) in rows(1, 9).filter(there).enumerate() {
                letter2(GB18030, c).into_iter().for_each(|l| add(96 + k as u32, l));
            }
            for (k, c) in rows(16, 87).filter(|c| !(0xD7FA..=0xD7FE).contains(c)).enumerate() {
                letter2(GB18030, c).into_iter().for_each(|l| add(940 + k as u32, l));
            }
        }
        Set::Taiwan => {
            // The set follows CNS 11643, which puts some signs in another place than Big5: the code, and the one that it stands before.
            const MOVED: [(u32, u32); 25] = [
                (0xA1F7, 0xA1F6), (0xA3BC, 0), (0xACFE, 0xAFD0), (0xBE52, 0xBBC8), (0xC2CB, 0xC1AB), (0xC3BA, 0xC3B9), (0xC456, 0xC361), (0xC94A, 0), (0xC9BE, 0xC96C), (0xCAF7, 0xC9ED), (0xD6CC, 0xDAE0), (0xD77A, 0xDBA7),
                (0xDADF, 0xD6CD), (0xDDFC, 0), (0xEBF1, 0xE8A3), (0xECDE, 0xE976), (0xEEEB, 0xF163), (0xF056, 0xEDAA), (0xF0CB, 0xEB5B), (0xF16B, 0xF375), (0xF268, 0xF466), (0xF4B5, 0xF2C3), (0xF663, 0xF4FD), (0xF9C4, 0xF977), (0xF9C6, 0xF9D2),
            ];
            let mut put = |first: u32, list: Vec<u32>| {
                for (k, c) in list.into_iter().enumerate() {
                    letter2(BIG5, c).into_iter().for_each(|l| add(first + k as u32, l));
                }
            };
            for (first, from, to) in [(99, 0xA140, 0xA3BF), (595, 0xA440, 0xC67E), (5996, 0xC940, 0xF9D5)] {
                let mut l: Vec<u32> = big5(from, to).collect();
                for (code, before) in MOVED {
                    if let Some(k) = l.iter().position(|c| *c == code) {
                        l.remove(k);
                        if let Some(k) = l.iter().position(|c| *c == before) {
                            l.insert(k, code);
                        }
                    }
                }
                put(first, l);
            }
        }
        Set::Korea => {
            // The euro and the sign of a trade mark came later, and the set has no empty letter. A sign that the standard has twice stands in the set once.
            let twice = |c: char| ('\u{F900}'..='\u{FAFF}').contains(&c);
            for (first, from, to) in [(101, 1, 12), (1086, 16, 40), (3436, 42, 93)] {
                for (k, l) in rows(from, to).filter(|c| !matches!(c, 0xA2E6 | 0xA2E7 | 0xA4D4)).filter_map(|c| letter2(EUC_KR, c)).filter(|l| !twice(*l)).enumerate() {
                    add(first + k as u32, l);
                }
            }
        }
    }
    (by_sign, to_sign)
}

/// How the bytes of a string make codes.
#[derive(Clone, Debug)]
enum Codes {
    /// Two bytes, and nothing known of the letters but the set of the signs.
    Signs,
    /// The letters themselves.
    Utf16,
    Utf8,
    Utf32,
    /// A code page with codes of one and more bytes.
    Page(&'static Encoding),
    /// The two bytes of a national standard without their high bits.
    Low(&'static Encoding),
    /// A map in the file.
    Own(Box<Map>),
}

#[derive(Clone, Debug, Default)]
struct Map {
    /// The length of a code, with the lowest and the highest value of each byte.
    spaces: Vec<(Vec<u8>, Vec<u8>)>,
    /// The first and last code with its length, and the number of the first sign.
    ranges: Vec<(usize, u32, u32, u32)>,
}

/// The code map of a font with two bytes.
#[derive(Clone, Debug)]
pub(crate) struct CodeMap {
    codes: Codes,
    set: Option<Set>,
    /// Letters of one byte are half an em wide.
    half: bool,
    /// The text goes from top to bottom.
    pub down: bool,
    /// Nothing is known of this map.
    pub guessed: bool,
}

impl Default for CodeMap {
    fn default() -> CodeMap {
        CodeMap { codes: Codes::Signs, set: None, half: false, down: false, guessed: false }
    }
}

impl CodeMap {
    /// For a font that names no map.
    pub fn unknown() -> CodeMap {
        CodeMap { guessed: true, ..CodeMap::default() }
    }

    /// A map by its name; `set`: that of the signs of the font.
    pub fn named(name: &[u8], set: Option<Set>) -> CodeMap {
        let name = String::from_utf8_lossy(name);
        let (base, down) = match name.as_ref() {
            "V" => ("", true),
            "H" => ("", false),
            n => match (n.strip_suffix("-V"), n.strip_suffix("-H")) {
                (Some(b), _) => (b, true),
                (_, Some(b)) => (b, false),
                _ => (n, false),
            },
        };
        let mut guessed = false;
        let codes = if base == "Identity" {
            Codes::Signs
        } else if base.is_empty() || matches!(base, "78" | "Add" | "Ext") {
            Codes::Low(EUC_JP)
        } else if base.ends_with("UTF32") {
            Codes::Utf32
        } else if base.ends_with("UTF8") {
            Codes::Utf8
        } else if base.ends_with("UCS2") || base.ends_with("UTF16") || base.ends_with("UCS2-HW") {
            Codes::Utf16
        } else if base.contains("RKSJ") {
            Codes::Page(SHIFT_JIS)
        } else if matches!(base, "EUC" | "78-EUC") {
            Codes::Page(EUC_JP)
        } else if base == "GB" {
            Codes::Low(GB18030)
        } else if base.starts_with("GB") && !base.starts_with("GBT") {
            Codes::Page(GB18030)
        } else if base.contains("B5") {
            Codes::Page(BIG5)
        } else if base == "KSC" {
            Codes::Low(EUC_KR)
        } else if base.starts_with("KSC") && !base.contains("Johab") {
            Codes::Page(EUC_KR)
        } else {
            guessed = true;
            Codes::Signs
        };
        let own = match &codes {
            _ if base.starts_with("UniJIS") => Some(Set::Japan),
            _ if base.starts_with("UniGB") => Some(Set::China),
            _ if base.starts_with("UniCNS") => Some(Set::Taiwan),
            _ if base.starts_with("UniKS") => Some(Set::Korea),
            Codes::Page(e) | Codes::Low(e) if *e == GB18030 => Some(Set::China),
            Codes::Page(e) if *e == BIG5 => Some(Set::Taiwan),
            Codes::Page(e) | Codes::Low(e) if *e == EUC_KR => Some(Set::Korea),
            Codes::Page(_) | Codes::Low(_) => Some(Set::Japan),
            _ => None,
        };
        let half = base.ends_with("-HW") || matches!(base, "90ms-RKSJ" | "78ms-RKSJ" | "RKSJ" | "78-RKSJ" | "Ext-RKSJ" | "Add-RKSJ" | "EUC" | "78-EUC" | "GBK-EUC" | "GB-EUC" | "ETen-B5" | "B5" | "KSC-EUC");
        CodeMap { codes, set: own.or(set), half, down, guessed }
    }

    /// A map that the file has, from its text.
    pub fn of_file(text: &[u8], set: Option<Set>) -> CodeMap {
        use crate::pdf_text::{be_int, cmap_tokens, Tok};
        let toks = cmap_tokens(text);
        let mut m = Map::default();
        let mut down = false;
        let mut i = 0;
        while i < toks.len() {
            let Tok::Word(w) = &toks[i] else {
                i += 1;
                continue;
            };
            i += 1;
            match w.as_str() {
                "WMode" => down = toks.get(i) == Some(&Tok::Number(1)),
                "begincodespacerange" => {
                    while let (Some(Tok::Hex(a)), Some(Tok::Hex(b))) = (toks.get(i), toks.get(i + 1)) {
                        if a.len() == b.len() && (1..=4).contains(&a.len()) && m.spaces.len() < 1_000 {
                            m.spaces.push((a.clone(), b.clone()));
                        }
                        i += 2;
                    }
                }
                "begincidrange" => {
                    while let (Some(Tok::Hex(a)), Some(Tok::Hex(b)), Some(Tok::Number(n))) = (toks.get(i), toks.get(i + 1), toks.get(i + 2)) {
                        m.ranges.push((a.len(), be_int(a), be_int(b), *n));
                        i += 3;
                    }
                }
                "begincidchar" => {
                    while let (Some(Tok::Hex(a)), Some(Tok::Number(n))) = (toks.get(i), toks.get(i + 1)) {
                        m.ranges.push((a.len(), be_int(a), be_int(a), *n));
                        i += 2;
                    }
                }
                _ => {}
            }
        }
        m.ranges.sort_unstable();
        let guessed = m.ranges.is_empty();
        let codes = if m.spaces.is_empty() || guessed { Codes::Signs } else { Codes::Own(Box::new(m)) };
        CodeMap { codes, set, half: false, down, guessed }
    }

    /// How many bytes the next code of a string has.
    pub fn length(&self, s: &[u8]) -> usize {
        let b = s.first().copied().unwrap_or(0);
        let second = s.get(1).copied().unwrap_or(0);
        let n = match &self.codes {
            Codes::Signs | Codes::Low(_) => 2,
            Codes::Utf16 if (0xD8..0xDC).contains(&b) => 4,
            Codes::Utf16 => 2,
            Codes::Utf32 => 4,
            Codes::Utf8 => match b {
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                0xF0..=0xFF => 4,
                _ => 1,
            },
            Codes::Page(e) => match b {
                _ if *e == SHIFT_JIS => usize::from((0x81..=0x9F).contains(&b) || (0xE0..=0xFC).contains(&b)) + 1,
                0x8F if *e == EUC_JP => 3,
                0x8E | 0xA1..=0xFE if *e == EUC_JP => 2,
                0x81..=0xFE if *e == GB18030 && (0x30..=0x39).contains(&second) => 4,
                0x81..=0xFE if *e != EUC_JP => 2,
                _ => 1,
            },
            Codes::Own(m) => {
                let fits = |(a, z): &&(Vec<u8>, Vec<u8>)| s.len() >= a.len() && a.iter().zip(z).zip(s).all(|((a, z), b)| (a..=z).contains(&b));
                // No code begins with these bytes: as many as the shortest code has.
                m.spaces.iter().find(fits).map(|r| r.0.len()).or_else(|| m.spaces.iter().map(|r| r.0.len()).min()).unwrap_or(1)
            }
        };
        n.min(s.len()).max(1)
    }

    /// The letters of a code.
    pub fn text(&self, code: &[u8]) -> Option<String> {
        let whole = |e: &'static Encoding, b: &[u8]| e.decode_without_bom_handling_and_without_replacement(b).map(|t| t.into_owned());
        match &self.codes {
            Codes::Signs | Codes::Own(_) => self.set?.letter(self.sign(code)).map(String::from),
            Codes::Utf16 => {
                let units: Vec<u16> = code.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                String::from_utf16(&units).ok()
            }
            Codes::Utf32 => char::from_u32(crate::pdf_text::be_int(code)).map(String::from),
            Codes::Utf8 => std::str::from_utf8(code).ok().map(str::to_string),
            Codes::Page(e) => whole(e, code),
            Codes::Low(e) => whole(e, &code.iter().map(|b| b | 0x80).collect::<Vec<_>>()),
        }
    }

    /// The number of the sign of a code, for its width.
    pub fn sign(&self, code: &[u8]) -> u32 {
        let value = crate::pdf_text::be_int(code);
        match &self.codes {
            Codes::Signs => value,
            Codes::Own(m) => {
                let k = m.ranges.partition_point(|r| (r.0, r.1) <= (code.len(), value));
                m.ranges.get(k.wrapping_sub(1)).filter(|r| r.0 == code.len() && value <= r.2).map_or(0, |r| r.3.saturating_add(value - r.1))
            }
            _ => {
                let (Some(set), Some(t)) = (self.set, self.text(code)) else { return 0 };
                let Some(c) = t.chars().next() else { return 0 };
                match c {
                    ' '..='~' if self.half => {
                        let (space, first) = set.half();
                        if c == ' ' { space } else { first + c as u32 - 0x21 }
                    }
                    ' '..='~' => c as u32 - 31,
                    c => set.signs().1.get(&c).copied().unwrap_or(0),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Set;

    /// Each of the four sets has every letter of its first standard, each at one number.
    #[test]
    fn the_sets_are_complete() {
        for (set, last, count) in [(Set::Japan, 7477, 7098), (Set::China, 7716, 7670), (Set::Taiwan, 13742, 13648), (Set::Korea, 8188, 8145)] {
            let (letters, signs) = set.signs();
            assert_eq!((letters.keys().max().copied(), letters.len()), (Some(last), count), "{set:?}");
            for (sign, c) in letters.iter().filter(|l| *l.0 > 96 && !l.1.is_ascii()) {
                assert!(signs[c] <= *sign);
            }
        }
    }
}
