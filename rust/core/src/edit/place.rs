//! Places in a document, and what every layout asks about its paragraphs. The drawing code of an app and the editor use
//! the same types, so a click on a page is a place that the editor understands.

use crate::doc::{notes, Look, Looks, PStyle, Para, Table};

/// Which paragraph: of the body, or number `sub` in a cell of the table that body paragraph `para` holds.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Addr {
    pub para: usize,
    pub cell: Option<(usize, usize)>,
    pub sub: usize,
}

impl Addr {
    pub fn body(para: usize) -> Addr {
        Addr { para, cell: None, sub: 0 }
    }
    pub fn cell(para: usize, r: usize, c: usize, sub: usize) -> Addr {
        Addr { para, cell: Some((r, c)), sub }
    }
    /// Whether two paragraphs are in the same text: both in the body, or both in one cell.
    pub fn same_story(&self, o: &Addr) -> bool {
        self.cell == o.cell && (self.cell.is_none() || self.para == o.para)
    }
}

/// A place between two characters: `off` counts bytes of the paragraph's text. For a picture or a table, 0 is before it
/// and 1 is after it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Pos {
    pub at: Addr,
    pub off: usize,
}

impl Pos {
    pub fn new(at: Addr, off: usize) -> Pos {
        Pos { at, off }
    }
}

/// The paragraphs of a table cell: the formatted ones of the file, or plain ones made from the cell's text.
pub fn cell_paras(t: &Table, r: usize, c: usize) -> Vec<Para> {
    if let Some(ps) = t.rich_at(r, c).filter(|ps| !ps.is_empty()) {
        return ps.clone();
    }
    let s = t.rows.get(r).and_then(|row| row.get(c)).map_or("", String::as_str);
    s.split('\n').map(|l| Para::text_para(PStyle::Body, l)).collect()
}

/// Whether two paragraphs have one style, for the rule that leaves out the space between two of one style.
pub fn one_style(p: &Para, look: &Look, o: &Para, looks: &Looks) -> bool {
    !o.is_block() && (o.style_id == p.style_id && (o.style == p.style || p.style_id.is_some()) || look.kin != 0 && looks.of(o).kin == look.kin)
}

/// The space over and under a paragraph, with the rule of styles that leave it out between two of their own. Where the document
/// counts only the larger of two spaces, the space over a paragraph is what it adds to that under the paragraph before it. A page break
/// parts the two.
pub fn spaces(ps: &[Para], i: usize, look: &Look, looks: &Looks) -> (f64, f64) {
    let p = &ps[i];
    let same = |o: Option<&Para>| o.is_some_and(|o| one_style(p, look, o, looks));
    let tight = p.geo.as_ref().and_then(|g| g.tight).unwrap_or(look.contextual);
    let before = if tight && i > 0 && same(ps.get(i - 1)) { 0.0 } else { p.before.unwrap_or(look.before) };
    let after = if tight && same(ps.get(i + 1)) { 0.0 } else { p.after.unwrap_or(look.after) };
    let last = |o: &Para| o.after.unwrap_or_else(|| looks.of(o).after);
    let before = match i.checked_sub(1).map(|k| &ps[k]) {
        Some(o) if before > 0.0 && !looks.add_space && !o.is_block() && !o.section_break && !p.page_break => (before - last(o).max(0.0)).max(0.0),
        _ => before,
    };
    (f64::from(before.clamp(0.0, 1600.0)), f64::from(after.clamp(0.0, 1600.0)))
}

/// Footnote marks in a text: (byte position, note number).
pub fn note_marks(text: &str, count: usize) -> Vec<(usize, usize)> {
    if !text.contains(notes::is_sup) {
        return Vec::new();
    }
    let mut at = 0;
    let mut out = Vec::new();
    for (piece, n) in notes::split(text, count) {
        if n > 0 {
            out.push((at, n));
        }
        at += piece.len();
    }
    out
}
