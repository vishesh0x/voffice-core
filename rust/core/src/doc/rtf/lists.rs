//! The lists of an RTF file: the table of lists with its levels, the overrides that paragraphs point to, and the paragraph
//! numbering of the programs before Word 97 (`\pn`).

use super::read::St;
use crate::doc::docx::bullet_mark;
use crate::doc::geo::{ListLevel, ListShape};
use crate::doc::numerals;
use std::collections::HashMap;
use std::sync::Arc;

/// The numbering of one paragraph as old programs write it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Pn {
    /// 1 a bullet, 2 a number, 3 no number (the item goes on).
    kind: u8,
    level: i32,
    format: &'static str,
    before: String,
    after: String,
    start: Option<i32>,
}

/// What the list says about one paragraph.
pub(super) struct Item {
    pub shape: Arc<ListShape>,
    pub level: i32,
    pub bullet: bool,
    pub number: i32,
    /// The level has a number or a mark.
    pub shows: bool,
}

#[derive(Default)]
struct Over {
    id: i32,
    ls: i32,
    levels: Vec<OverLevel>,
}

#[derive(Default, Clone)]
struct OverLevel {
    start: Option<i32>,
    level: Option<ListLevel>,
}

struct Known {
    id: i32,
    shape: Arc<ListShape>,
    /// The numbers that the levels start with at the first item of this override.
    starts: Vec<Option<i32>>,
    used: [bool; 9],
}

#[derive(Default)]
pub(super) struct Lists {
    defs: HashMap<i32, Vec<ListLevel>>,
    known: HashMap<i32, Known>,
    counts: HashMap<i32, [Option<i32>; 9]>,
    /// What is being read, with the group that it stands in.
    list: Option<(usize, i32, Vec<ListLevel>)>,
    level: Option<(usize, ListLevel)>,
    over: Option<(usize, Over)>,
    over_level: Option<(usize, OverLevel, bool)>,
    pn: Vec<(usize, Pn)>,
    last_pn: Option<(Pn, Arc<ListShape>, i32)>,
}

/// The text of a level that has no `\leveltext` yet.
const NO_TEXT: &str = "\0";

/// Word's name of a number format by its number in the file.
fn format_name(n: i32) -> &'static str {
    match n {
        0 => "decimal",
        1 => "upperRoman",
        2 => "lowerRoman",
        3 => "upperLetter",
        4 => "lowerLetter",
        5 => "ordinal",
        6 => "cardinalText",
        7 => "ordinalText",
        8 => "hex",
        9 => "chicago",
        10 => "ideographDigital",
        11 => "japaneseCounting",
        12 => "aiueo",
        13 => "iroha",
        14 | 19 => "decimalFullWidth",
        15 => "decimalHalfWidth",
        16 => "japaneseLegal",
        17 => "japaneseDigitalTenThousand",
        18 => "decimalEnclosedCircle",
        20 => "aiueoFullWidth",
        21 => "irohaFullWidth",
        22 => "decimalZero",
        62 => "decimalZero3",
        63 => "decimalZero4",
        64 => "decimalZero5",
        23 => "bullet",
        24 => "ganada",
        25 => "chosung",
        26 => "decimalEnclosedFullstop",
        27 => "decimalEnclosedParen",
        28 => "decimalEnclosedCircleChinese",
        29 => "ideographEnclosedCircle",
        30 => "ideographTraditional",
        31 => "ideographZodiac",
        32 => "ideographZodiacTraditional",
        33 => "taiwaneseCounting",
        34 => "ideographLegalTraditional",
        35 => "taiwaneseCountingThousand",
        36 => "taiwaneseDigital",
        37 => "chineseCounting",
        38 => "chineseLegalSimplified",
        39 => "chineseCountingThousand",
        41 => "koreanDigital",
        42 => "koreanCounting",
        43 => "koreanLegal",
        44 => "koreanDigital2",
        45 => "hebrew1",
        46 => "arabicAlpha",
        47 => "hebrew2",
        48 => "arabicAbjad",
        49 => "hindiVowels",
        50 => "hindiConsonants",
        51 => "hindiNumbers",
        52 => "hindiCounting",
        53 => "thaiLetters",
        54 => "thaiNumbers",
        55 => "thaiCounting",
        56 => "vietnameseCounting",
        57 => "numberInDash",
        58 => "russianLower",
        59 => "russianUpper",
        255 => "none",
        _ => "decimal",
    }
}

/// The number that stands for a format in the file.
pub(super) fn format_number(name: &str) -> i32 {
    let find = |name: &str| (0..65).chain([255]).find(|n| format_name(*n) == name);
    find(name).or_else(|| find(numerals::word_format(name).0)).unwrap_or(0)
}

impl Lists {
    /// A control word in the tables of lists. False: it is not one of theirs.
    pub(super) fn word(&mut self, w: &str, n: Option<i32>, depth: usize) -> bool {
        let v = n.unwrap_or(0);
        if let Some((_, p)) = self.pn.last_mut() {
            match w {
                "pnlvlblt" => p.kind = 1,
                "pnlvlbody" => p.kind = 2,
                "pnlvl" => (p.kind, p.level) = (2, (v - 1).clamp(0, 8)),
                "pnlvlcont" => p.kind = 3,
                "pnstart" => p.start = n,
                "pncard" => p.format = "cardinalText",
                "pndec" => p.format = "decimal",
                "pnucltr" => p.format = "upperLetter",
                "pnucrm" => p.format = "upperRoman",
                "pnlcltr" => p.format = "lowerLetter",
                "pnlcrm" => p.format = "lowerRoman",
                "pnord" => p.format = "ordinal",
                "pnordt" => p.format = "ordinalText",
                _ => {}
            }
            return true;
        }
        match w {
            "list" => self.list = Some((depth, 0, Vec::new())),
            "listlevel" => self.level = Some((depth, ListLevel { format: "decimal".into(), text: NO_TEXT.into(), start: 1, ..Default::default() })),
            "listid" => {
                if let Some((_, o)) = &mut self.over {
                    o.id = v;
                } else if let Some((_, id, _)) = &mut self.list {
                    *id = v;
                }
            }
            "listoverride" => self.over = Some((depth, Over::default())),
            "ls" => {
                if let Some((_, o)) = &mut self.over {
                    o.ls = v;
                }
            }
            "lfolevel" => self.over_level = Some((depth, OverLevel::default(), false)),
            "listoverridestartat" => {
                if let Some((_, _, on)) = &mut self.over_level {
                    *on = true;
                }
            }
            "levelstartat" => {
                if let Some((_, l)) = &mut self.level {
                    l.start = v;
                } else if let Some((_, o, _)) = &mut self.over_level {
                    o.start = Some(v);
                }
            }
            "levelnfc" | "levelnfcn" | "leveljc" | "leveljcn" | "levelfollow" => {
                if let Some((_, l)) = &mut self.level {
                    match w {
                        "levelnfc" | "levelnfcn" => l.format = format_name(v).into(),
                        "levelfollow" => l.after = v.clamp(0, 2) as u8,
                        _ => l.align = v.clamp(0, 2),
                    }
                }
            }
            "levellegal" => {
                if let Some((_, l)) = &mut self.level {
                    l.legal = v != 0;
                }
            }
            _ => return false,
        }
        true
    }

    /// The text of a level: its length, then the text with a byte 0 to 8 for the number of each level, then a semicolon.
    pub(super) fn level_text(&mut self, t: String) {
        let Some((_, l)) = &mut self.level else { return };
        let mut c = t.chars();
        c.next();
        let body = c.as_str();
        l.text.clear();
        for c in body.strip_suffix(';').unwrap_or(body).chars() {
            match c as u32 {
                k @ 0..=8 => l.text.push_str(&format!("%{}", k + 1)),
                0..=31 => {}
                _ => l.text.push(c),
            }
        }
    }

    pub(super) fn close(&mut self, depth: usize, st: &St, (font, color): (Option<String>, i32)) {
        if self.level.as_ref().is_some_and(|l| l.0 == depth) {
            if let Some((_, mut l)) = self.level.take() {
                if l.text == NO_TEXT {
                    l.text = if l.format == "bullet" { "\u{2022}".into() } else { String::new() };
                }
                l.left = st.pf.left.unwrap_or(0.0);
                l.first = st.pf.first.unwrap_or(0.0);
                l.stop = st.pf.stops.first().map(|s| s.at);
                l.size = st.ch.fs as f32 / 2.0;
                l.color = color;
                l.bold = st.ch.b.then_some(true);
                l.italic = st.ch.i.then_some(true);
                if l.format == "bullet" {
                    l.text = bullet_mark(&l.text);
                } else {
                    l.font = font.unwrap_or_default();
                }
                match (&mut self.over_level, &mut self.list) {
                    (Some((_, o, _)), _) => o.level = Some(l),
                    (None, Some((_, _, ls))) if ls.len() < 9 => ls.push(l),
                    _ => {}
                }
            }
        }
        if self.over_level.as_ref().is_some_and(|l| l.0 == depth) {
            if let (Some((_, mut l, starts)), Some((_, o))) = (self.over_level.take(), &mut self.over) {
                if !starts {
                    l.start = None;
                }
                o.levels.push(l);
            }
        }
        if self.list.as_ref().is_some_and(|l| l.0 == depth) {
            if let Some((_, id, levels)) = self.list.take() {
                self.defs.insert(id, levels);
            }
        }
        if self.over.as_ref().is_some_and(|l| l.0 == depth) {
            if let Some((_, o)) = self.over.take() {
                self.add(o);
            }
        }
    }

    fn add(&mut self, o: Over) {
        let Some(mut levels) = self.defs.get(&o.id).cloned().filter(|l| !l.is_empty()) else { return };
        let mut own = false;
        let mut starts = vec![None; levels.len()];
        for (k, l) in o.levels.iter().enumerate().take(levels.len()) {
            if let Some(new) = &l.level {
                levels[k] = new.clone();
                own = true;
            }
            starts[k] = l.start.or(l.level.as_ref().map(|n| n.start));
        }
        // Overrides of one list share its definition, so that the numbers go on from one to the other.
        let same = self.known.values().find(|k| !own && k.id == o.id && k.shape.levels == levels).map(|k| k.shape.clone());
        let shape = same.unwrap_or_else(|| Arc::new(ListShape { levels }));
        self.known.insert(o.ls, Known { id: o.id, shape, starts, used: [false; 9] });
    }

    pub(super) fn pn_open(&mut self, depth: usize) {
        self.pn.push((depth, Pn { format: "decimal", ..Default::default() }));
    }

    pub(super) fn pn_text(&mut self, before: bool, t: String) {
        if let Some((_, p)) = self.pn.last_mut() {
            *if before { &mut p.before } else { &mut p.after } = t;
        }
    }

    pub(super) fn pn_done(&mut self, depth: usize) -> Option<Pn> {
        self.pn.last().is_some_and(|p| p.0 == depth).then(|| self.pn.pop().map(|p| p.1))?
    }

    /// The list item that a paragraph is, with its number.
    pub(super) fn item(&mut self, ls: Option<i32>, ilvl: i32, pn: Option<&Pn>) -> Option<Item> {
        let Some(k) = ls.and_then(|n| self.known.get_mut(&n)) else { return pn.and_then(|p| self.old_item(p)) };
        let at = (ilvl.max(0) as usize).min(k.shape.levels.len() - 1);
        let l = &k.shape.levels[at];
        let bullet = l.format == "bullet";
        let shows = !(l.text.is_empty() && matches!(l.format.as_str(), "none" | "bullet"));
        let c = self.counts.entry(k.id).or_insert([None; 9]);
        for (j, up) in c.iter_mut().enumerate().take(at) {
            up.get_or_insert(k.shape.levels[j].start);
        }
        let first = !std::mem::replace(&mut k.used[at], true);
        let next = match k.starts[at].filter(|_| first) {
            Some(s) => s,
            None => c[at].map_or(l.start, |n| n.saturating_add(1)),
        };
        c[at] = Some(next);
        c.iter_mut().skip(at + 1).for_each(|v| *v = None);
        Some(Item { shape: k.shape.clone(), level: at as i32, bullet, number: if bullet { 0 } else { next.max(0) }, shows })
    }

    fn old_item(&mut self, p: &Pn) -> Option<Item> {
        if p.kind == 0 {
            return None;
        }
        let same = self.last_pn.as_ref().filter(|(l, _, _)| Pn { start: None, ..l.clone() } == Pn { start: None, ..p.clone() });
        let (shape, number) = match same {
            Some((_, s, n)) => (s.clone(), n.saturating_add(1)),
            None => {
                let level = match p.kind {
                    1 => ListLevel { format: "bullet".into(), text: bullet_mark(&p.before), start: 1, ..Default::default() },
                    _ => ListLevel { format: p.format.into(), text: format!("{}%{}{}", p.before, p.level + 1, p.after), start: p.start.unwrap_or(0).max(0), ..Default::default() },
                };
                (Arc::new(ListShape { levels: vec![level; p.level as usize + 1] }), p.start.unwrap_or(0).max(0))
            }
        };
        self.last_pn = Some((p.clone(), shape.clone(), number));
        Some(Item { shape, level: p.level, bullet: p.kind == 1, number: if p.kind == 1 { 0 } else { number }, shows: p.kind != 3 })
    }
}
