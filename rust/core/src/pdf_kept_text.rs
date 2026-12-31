//! The text that stays on a redacted page. The page becomes a picture, so its text is written again over the picture without being
//! drawn, as on a scan: it can be selected, searched and read aloud. What a black box covers is not written.

use crate::pdf::{f2, unseen_font, unseen_font_map};
use crate::pdf_text::{page_marks, PageMarks, Rect};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use std::collections::BTreeMap;

/// The picture of a page in grey, small: one byte for each point, row by row.
#[derive(Debug, Clone, Default)]
pub struct Gray {
    pub px: Vec<u8>,
    pub w: usize,
    pub h: usize,
}

impl Gray {
    /// The picture `rgba` (four bytes for each point) in grey, at most `wide` points wide.
    pub fn of_rgba(rgba: &[u8], w: usize, h: usize, wide: usize) -> Gray {
        if w == 0 || h == 0 || rgba.len() < w * h * 4 {
            return Gray::default();
        }
        let step = w.div_ceil(wide.max(1));
        let (ow, oh) = (w.div_ceil(step), h.div_ceil(step));
        let mut px = Vec::with_capacity(ow * oh);
        for y in 0..oh {
            for x in 0..ow {
                let (mut sum, mut n) = (0u32, 0u32);
                for yy in y * step..((y + 1) * step).min(h) {
                    for xx in x * step..((x + 1) * step).min(w) {
                        let p = &rgba[(yy * w + xx) * 4..];
                        sum += (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000;
                        n += 1;
                    }
                }
                px.push((sum / n.max(1)) as u8);
            }
        }
        Gray { px, w: ow, h: oh }
    }

    /// Something shows in `r`: it is not one plain colour. White text on white, and all that is under a black box, does not show.
    fn shows(&self, r: &Rect) -> bool {
        const LEAST: u8 = 32;
        if self.px.len() < self.w * self.h || self.w == 0 || self.h == 0 {
            return false;
        }
        let span = |a: f32, b: f32, n: usize| {
            let from = ((a * n as f32).floor().max(0.0) as usize).min(n - 1);
            (from, ((b * n as f32).ceil().max(0.0) as usize).clamp(from + 1, n))
        };
        let ((x0, x1), (y0, y1)) = (span(r.l, r.r, self.w), span(r.t, r.b, self.h));
        let (mut lo, mut hi) = (255u8, 0u8);
        for y in y0..y1 {
            for &v in &self.px[y * self.w + x0..y * self.w + x1] {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        hi.saturating_sub(lo) >= LEAST
    }
}

/// A word that stays: its characters, each with its place, and whether a space or a new line is before it.
struct Word {
    chars: Vec<(char, Rect)>,
    apart: bool,
}

/// The way a line of text runs on the page as displayed.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Along,
    Up,
    Down,
}

fn way_of(line: &[(char, Rect)]) -> Way {
    let (Some((_, a)), Some((_, b))) = (line.first(), line.last()) else { return Way::Along };
    let (dx, dy) = ((b.l + b.r - a.l - a.r).abs(), b.t + b.b - a.t - a.b);
    // The page is taller than wide or the reverse, so the two are not in the same unit: only a clear case counts.
    if dy.abs() < dx * 3.0 || dy == 0.0 {
        Way::Along
    } else if dy < 0.0 {
        Way::Up
    } else {
        Way::Down
    }
}

/// Writing without spaces between the words: each character counts alone, or a box over one name takes the whole line away.
fn alone(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF)
}

/// The words of a page that no box touches, line by line.
///
/// A word goes as a whole when a box is over a part of it. The place of a word that the page draws is known from the file. The place
/// of a word in the text layer of a scan is only near its picture, so there a box takes the whole line away. Only what shows
/// in `picture` (the page with its boxes) stays, so the page gives no text that the reader does not see.
fn words_left(marks: &PageMarks, boxes: &[Rect], picture: &Gray) -> Vec<Vec<Word>> {
    if marks.guessed {
        return Vec::new();
    }
    let chars = &marks.text.chars;
    let mut out = Vec::new();
    let mut from = 0;
    while from < chars.len() {
        let to = chars[from..].iter().position(|c| c.0 == '\n').map_or(chars.len(), |n| from + n);
        let unseen = marks.unseen[from..to].iter().any(|u| *u);
        let mut words: Vec<Word> = Vec::new();
        let mut apart = true;
        for (c, r) in &chars[from..to] {
            match r {
                Some(r) if !c.is_whitespace() && !c.is_control() && *c != '\u{FFFD}' => {
                    let joins = !apart && !alone(*c) && words.last().is_some_and(|w| w.chars.last().is_some_and(|(p, _)| !alone(*p)));
                    match words.last_mut().filter(|_| joins) {
                        Some(w) => w.chars.push((*c, *r)),
                        None => words.push(Word { chars: vec![(*c, *r)], apart }),
                    }
                    apart = false;
                }
                _ => apart = true,
            }
        }
        from = to + 1;
        let all: Vec<(char, Rect)> = words.iter().flat_map(|w| w.chars.iter().copied()).collect();
        let way = way_of(&all);
        if unseen && boxes.iter().any(|b| all.iter().any(|(_, r)| beside(r, b, way))) {
            continue;
        }
        words.retain(|w| {
            let hit = w.chars.iter().any(|(_, r)| boxes.iter().any(|b| touches(r, b, way)));
            !hit && w.chars.iter().filter(|(_, r)| picture.shows(r)).count() * 2 >= w.chars.len()
        });
        if !words.is_empty() {
            out.push(words);
        }
    }
    out
}

/// A range on one side of the page: from, to.
type Span = (f32, f32);

fn spans(r: &Rect, way: Way) -> (Span, Span) {
    if way == Way::Along { ((r.l, r.r), (r.t, r.b)) } else { ((r.t, r.b), (r.l, r.r)) }
}

/// How much of `a` and `b` is the same range (below 0: how far they are apart).
fn common(a: Span, b: Span) -> f32 {
    a.1.min(b.1) - a.0.max(b.0)
}

/// Box `b` is over character `r`, with a small margin at its sides. A box that only reaches into the space over or under the line
/// does not count: the word can still be read there.
fn touches(r: &Rect, b: &Rect, way: Way) -> bool {
    let ((along, across), (b_along, b_across)) = (spans(r, way), spans(b, way));
    let height = across.1 - across.0;
    let over = common(across, b_across);
    common(along, b_along) > -height * 0.1 && over > 0.0 && (over > height * 0.15 || over >= (b_across.1 - b_across.0) * 0.9)
}

/// Box `b` is on the line of character `r` of a text layer, or nearly.
fn beside(r: &Rect, b: &Rect, way: Way) -> bool {
    let (across, b_across) = (spans(r, way).1, spans(b, way).1);
    common(across, b_across) > -(across.1 - across.0) * 0.5
}

/// Writes the text layers of the redacted pages of one file. They share one font.
#[derive(Default)]
pub(crate) struct Layers {
    codes: BTreeMap<u32, u32>,
    font: Option<ObjectId>,
}

impl Layers {
    /// What to add to the content of the page that replaces page `id`, `pw` by `ph` points: the text that no box touches, not drawn. Empty: none.
    pub fn text(&mut self, doc: &Document, id: ObjectId, boxes: &[Rect], picture: &Gray, pw: f32, ph: f32) -> String {
        let mut out = String::new();
        for line in words_left(&page_marks(doc, id), boxes, picture) {
            let all: Vec<(char, Rect)> = line.iter().flat_map(|w| w.chars.iter().copied()).collect();
            self.line(&line, way_of(&all), pw, ph, &mut out);
        }
        if out.is_empty() { out } else { format!("BT 3 Tr\n{out}ET\n") }
    }

    fn line(&mut self, words: &[Word], way: Way, pw: f32, ph: f32, out: &mut String) {
        let mut now = Pen::default();
        for (k, word) in words.iter().enumerate() {
            // The space between two words that were next to each other reaches from one to the other, for programs that copy text.
            if let Some(last) = k.checked_sub(1).and_then(|p| words[p].chars.last()).filter(|_| word.apart && way == Way::Along) {
                let gap = Rect { l: last.1.r, r: word.chars[0].1.l, ..last.1 };
                if gap.r > gap.l && gap.r - gap.l < (gap.b - gap.t) * 2.0 {
                    self.glyph(' ', &gap, way, pw, ph, &mut now, out);
                }
            }
            for (n, (c, r)) in word.chars.iter().enumerate() {
                // One letter of the font can stand for two characters (fi): each gets its part.
                let same = |d: &(char, Rect)| d.1 == *r;
                let before = word.chars[..n].iter().rev().take_while(|d| same(d)).count();
                let count = before + word.chars[n..].iter().take_while(|d| same(d)).count();
                let part = |a: f32, b: f32, i: usize| a + (b - a) * i as f32 / count as f32;
                let cut = match way {
                    Way::Along => Rect { l: part(r.l, r.r, before), r: part(r.l, r.r, before + 1), ..*r },
                    Way::Down => Rect { t: part(r.t, r.b, before), b: part(r.t, r.b, before + 1), ..*r },
                    Way::Up => Rect { b: part(r.b, r.t, before), t: part(r.b, r.t, before + 1), ..*r },
                };
                self.glyph(*c, &cut, way, pw, ph, &mut now, out);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn glyph(&mut self, c: char, r: &Rect, way: Way, pw: f32, ph: f32, now: &mut Pen, out: &mut String) {
        let next = self.codes.len() as u32 + 1;
        let code = *self.codes.entry(c as u32).or_insert(next);
        if code > 0xFFFF {
            return;
        }
        // In points, y up. A character reaches from 0.21 under its line to 0.8 over it (see `pdf_text`).
        let (l, right, top, bottom) = (r.l * pw, r.r * pw, ph - r.t * ph, ph - r.b * ph);
        let (tall, wide) = if way == Way::Along { (top - bottom, right - l) } else { (right - l, top - bottom) };
        let size = (tall / 1.01).max(1.0);
        let (x, y, turn) = match way {
            Way::Along => (l, bottom + size * 0.21, "1 0 0 1"),
            Way::Up => (right - size * 0.21, bottom, "0 1 -1 0"),
            Way::Down => (l + size * 0.21, top, "0 -1 1 0"),
        };
        if (size - now.size).abs() > 0.05 {
            now.size = size;
            out.push_str(&format!("/F0 {} Tf\n", f2(size)));
        }
        let stretch = (wide.max(0.01) / now.size * 100.0).max(0.01);
        if (stretch - now.stretch).abs() > 0.05 {
            now.stretch = stretch;
            out.push_str(&format!("{} Tz\n", f2(stretch)));
        }
        if (x - now.x).abs() > 0.05 || (y - now.y).abs() > 0.05 {
            out.push_str(&format!("{turn} {} {} Tm\n", f2(x), f2(y)));
            (now.x, now.y) = (x, y);
        }
        out.push_str(&format!("<{code:04X}> Tj\n"));
        let step = now.size * now.stretch / 100.0;
        match way {
            Way::Along => now.x += step,
            Way::Up => now.y += step,
            Way::Down => now.y -= step,
        }
    }

    /// The font of the layers, for the page resources.
    pub fn font(&mut self, doc: &mut Document) -> ObjectId {
        *self.font.get_or_insert_with(|| unseen_font(doc))
    }

    /// Writes what the codes of the font mean, after the last page.
    pub fn finish(self, doc: &mut Document) {
        let Some(font) = self.font else { return };
        let mut map = Stream::new(Dictionary::new(), unseen_font_map(&self.codes).into_bytes());
        let _ = map.compress();
        let map = doc.add_object(map);
        if let Ok(Object::Dictionary(f)) = doc.get_object_mut(font) {
            f.set("ToUnicode", Object::Reference(map));
        }
    }
}

/// Where the next letter goes without a move, and the size and stretch in use.
struct Pen {
    x: f32,
    y: f32,
    size: f32,
    stretch: f32,
}

impl Default for Pen {
    fn default() -> Self {
        Pen { x: f32::MIN, y: f32::MIN, size: 0.0, stretch: 0.0 }
    }
}
