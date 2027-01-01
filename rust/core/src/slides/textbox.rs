//! The text of a shape as one text, for an app whose text field holds a whole text and says only what it is now. Between two
//! paragraphs is a "\n", and a line break inside a paragraph is a "\n" too; this knows which one is which. Places are bytes.

use super::model::{DeckEditor, LineFmt, ParaEdit, SLine, SObject, SShape};
use crate::edit::text::word_at;

/// The words of the lines as one text, and where each line starts in it.
pub fn flat(lines: &[SLine]) -> (String, Vec<usize>) {
    let mut t = String::new();
    let mut at = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            t.push('\n');
        }
        at.push(t.len());
        t.push_str(l.words());
    }
    (t, at)
}

/// The line of a place, and the place in its words.
pub fn place(starts: &[usize], at: usize) -> (usize, usize) {
    let i = starts.partition_point(|s| *s <= at).saturating_sub(1);
    (i, at - starts.get(i).copied().unwrap_or(0))
}

/// How many bytes two texts have in common at the start.
fn same_start(a: &str, b: &str) -> usize {
    a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum()
}

/// The paragraphs that make the text of `lines` into `new`. `caret` is where the user is in `new`: it says which one of two
/// equal letters or line ends is the new one. New line ends start paragraphs, and the line breaks that stay are still line
/// breaks. A new paragraph looks like the one it was cut from.
pub fn edits(lines: &[SLine], new: &str, caret: usize) -> Vec<ParaEdit> {
    let (old, starts) = flat(lines);
    // What is after the caret did not change, when the old text ends with it.
    let tail = new.get(caret..).filter(|t| old.ends_with(t)).map(str::len);
    let (from, tail) = match tail {
        Some(tail) => (same_start(&old[..old.len() - tail], &new[..caret]), tail),
        None => {
            let from = same_start(&old, new);
            let tail = old[from..].chars().rev().zip(new[from..].chars().rev()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
            (from, tail)
        }
    };
    // The rest that follows the change can start before its first new letter; then all letters up to the caret are new.
    let (mid, to) = (new.len() - tail, old.len() - tail);
    let is_start = |at: usize| starts.binary_search(&at).ok();
    let mut out: Vec<ParaEdit> = Vec::new();
    let mut start = 0;
    let mut close = |start: usize, end: usize| {
        let look = if start > mid {
            place(&starts, start - mid + to).0
        } else if start == from && mid == from && to > from && is_start(from).is_some() && is_start(to).is_some() {
            // Whole paragraphs went away: the one after them keeps its own look.
            place(&starts, to).0
        } else {
            place(&starts, start.min(from)).0
        };
        out.push(ParaEdit { from: look, text: new[start..end].to_string() });
    };
    for (i, _) in new.match_indices('\n') {
        let paragraph = if i < from {
            is_start(i + 1).is_some()
        } else if i >= mid {
            is_start(i - mid + to + 1).is_some()
        } else {
            true
        };
        if paragraph {
            close(start, i);
            start = i + 1;
        }
    }
    close(start, new.len());
    out
}

/// Whether text can be typed into a drawn shape: it has a paragraph of the file.
fn ready(s: &SShape) -> bool {
    s.key.is_some() && s.lines.iter().any(|l| l.ref_id.is_some()) && takes_text(s)
}

/// Whether an empty place is one for words. A place for a picture, a table or a chart takes only that.
pub fn takes_text(s: &SShape) -> bool {
    !matches!(s.place.as_deref(), Some("pic" | "tbl" | "chart" | "dgm" | "media" | "clipArt"))
}

/// Which of the drawn shapes of an object takes the text of a tap at `at` (shares of the slide). A group has more than one:
/// the one under the finger, else the nearest one.
pub fn pick(shapes: &[SShape], of: &[usize], at: Option<(f32, f32)>) -> Option<usize> {
    let mut l = of.iter().copied().filter(|k| shapes.get(*k).is_some_and(ready));
    let Some((x, y)) = at else { return l.next() };
    let far = |k: usize| {
        let s = &shapes[k];
        // Undo the turn of the shape around its middle. The slide is near enough to square units for a choice.
        let (cx, cy) = (s.x + s.w / 2.0, s.y + s.h / 2.0);
        let a = -s.rotation.to_radians();
        let (dx, dy) = (x - cx, y - cy);
        let (px, py) = (dx * a.cos() - dy * a.sin(), dx * a.sin() + dy * a.cos());
        (px.abs() - s.w / 2.0).max(0.0).hypot((py.abs() - s.h / 2.0).max(0.0))
    };
    // Of two shapes at the same distance the upper one, but words win over an empty shape.
    let words = |k: usize| shapes[k].lines.iter().any(|l| !l.words().trim().is_empty()) || shapes[k].place.is_some();
    l.map(|k| (k, far(k), words(k))).reduce(|a, b| if b.1 < a.1 - 1e-6 || ((b.1 - a.1).abs() <= 1e-6 && (b.2 || !a.2)) { b } else { a }).map(|x| x.0)
}

/// The shapes of a slide that belong to an object.
fn shapes_of(e: &mut dyn DeckEditor, shapes: &[SShape], slide: i32, id: i32) -> Vec<usize> {
    let key = e.key_of(slide, id);
    shapes.iter().enumerate().filter(|(_, s)| s.key.is_some() && s.key == key).map(|(k, _)| k).collect()
}

/// Opens the text of an object for typing: the place of its shape in `SlideM::shapes`. A shape without a text gets an empty
/// one. None for an object that holds no text. The editor must give exact lines (`DeckEditor::set_exact`).
pub fn open(e: &mut dyn DeckEditor, slide: i32, id: i32, at: Option<(f32, f32)>) -> Option<usize> {
    let shapes = e.slide(slide)?.shapes;
    let of = shapes_of(e, &shapes, slide, id);
    if let Some(k) = pick(&shapes, &of, at) {
        return Some(k);
    }
    let kind = e.objects(slide).into_iter().find(|o| o.id == id)?.kind;
    if !holds_text(&kind) || !of.iter().all(|k| takes_text(&shapes[*k])) || !e.ensure_text(slide, id) {
        return None;
    }
    let shapes = e.slide(slide)?.shapes;
    let of = shapes_of(e, &shapes, slide, id);
    pick(&shapes, &of, at)
}

/// Whether an object of this kind can hold a text of its own. ("flowChartConnector" is a circle, not a line.)
pub fn holds_text(kind: &str) -> bool {
    !matches!(kind, "group" | "picture" | "image" | "table" | "chart" | "media" | "audio" | "video" | "line" | "lineInv" | "connector")
        && !["straightConnector", "bentConnector", "curvedConnector"].iter().any(|k| kind.starts_with(k))
}

/// Puts `with` in the place of parts of the text of a drawn shape (bytes of [`flat`], in order). The new words look as the
/// words that go. Says how many parts it replaced.
pub fn replace(e: &mut dyn DeckEditor, slide: i32, shape: usize, hits: &[(usize, usize)], with: &str) -> usize {
    let first = lines(e, slide, shape);
    let (text, starts) = flat(&first);
    let mut words: Vec<String> = first.iter().map(|l| l.words().to_string()).collect();
    let mut set = |words: &[String], i: usize, text: String| {
        // Each change makes a new paragraph in the file, so its name is read again.
        let Some(r) = lines(e, slide, shape).iter().find_map(|l| l.ref_id) else { return false };
        let new: Vec<ParaEdit> = words.iter().enumerate().map(|(from, t)| ParaEdit { from, text: if from == i { text.clone() } else { t.clone() } }).collect();
        e.set_paras(r, &new)
    };
    let mut n = 0;
    let mut end = text.len() + 1;
    for &(a, b) in hits.iter().rev().filter(|h| h.0 < h.1) {
        let (i, from) = place(&starts, a);
        let to = from + (b - a);
        if b > end || first.get(i).is_none_or(|l| l.ref_id.is_none()) || words[i].get(from..to).is_none() {
            continue;
        }
        // One change for each part: then the words between two parts keep their look. The new words come after the old ones
        // first, because new words take the look of the letter before them.
        let (head, old, tail) = (&words[i][..from], &words[i][from..to], &words[i][to..]);
        let both = format!("{head}{old}{with}{tail}");
        let new = format!("{head}{with}{tail}");
        if !set(&words, i, both) || !set(&words, i, new.clone()) {
            continue;
        }
        words[i] = new;
        end = a;
        n += 1;
    }
    n
}

/// The match that an arrow of the Find bar goes to. Places are (slide, shape, letter), in order, and `me` is the last match, or
/// (slide, -1, -1) for the start of a slide. Step 1 is the next one, -1 the one before, 0 the one here or else the next. It
/// goes round at the ends.
pub fn next_hit(hits: &[(i32, i32, i32)], me: (i32, i32, i32), step: i32) -> Option<usize> {
    if step < 0 {
        return hits.iter().rposition(|h| *h < me).or(hits.len().checked_sub(1));
    }
    hits.iter().position(|h| if step == 0 { *h >= me } else { *h > me }).or(if hits.is_empty() { None } else { Some(0) })
}

/// The lines of a shape, or of one cell (row, column) of its table.
pub fn lines_of(s: &SShape, cell: Option<(usize, usize)>) -> &[SLine] {
    match cell {
        Some((r, c)) => s.grid.as_ref().and_then(|g| g.cells.get(r)?.get(c)).map_or(&[], |c| &c.lines),
        None => &s.lines,
    }
}

/// The object that a drawn shape belongs to.
fn object_of(e: &mut dyn DeckEditor, slide: i32, s: &SShape) -> Option<SObject> {
    let key = s.key?;
    e.objects(slide).into_iter().find(|o| e.key_of(slide, o.id) == Some(key))
}

/// Opens a cell of the table that is a drawn shape, for typing. False when there is no such cell, or another one covers it.
pub fn open_cell(e: &mut dyn DeckEditor, slide: i32, shape: usize, row: usize, col: usize) -> bool {
    let Some(s) = e.slide(slide).and_then(|s| s.shapes.into_iter().nth(shape)) else { return false };
    object_of(e, slide, &s).is_some_and(|o| e.open_cell(slide, o.id, row, col))
}

/// The box of a shape that grows with its text, after the text went from the size `before` to `after`. All are points: the box is
/// left, top, width and height, and the sizes are those of the text with the space around it. `anchor` and `align` say where the
/// text starts (0 top or left, 1 middle, 2 bottom or right): that side of the box stays where it is, also when the box is turned.
/// The width follows only a text that does not wrap.
pub fn grown(b: [f32; 4], anchor: i32, align: i32, wrap: bool, turn: f32, before: (f32, f32), after: (f32, f32)) -> [f32; 4] {
    // The box keeps the room that it had around its text, and holds all of it. So fonts that differ between apps do not matter.
    let side = |old: f32, was: f32, now: f32| now.max(old + now - was).max(1.0);
    let h = side(b[3], before.1, after.1);
    let w = if wrap { b[2] } else { side(b[2], before.0, after.0) };
    let share = |k: i32| [0.5, 0.0, -0.5][k.clamp(0, 2) as usize];
    let (dx, dy) = ((w - b[2]) * share(align), (h - b[3]) * share(anchor));
    let (sin, cos) = turn.to_radians().sin_cos();
    let (cx, cy) = (b[0] + b[2] / 2.0 + dx * cos - dy * sin, b[1] + b[3] / 2.0 + dx * sin + dy * cos);
    [cx - w / 2.0, cy - h / 2.0, w, h]
}

/// Makes a text box as large as its text needs, see [`grown`]. Only for a shape whose file says that it grows with its text, and
/// that is not in a group. False when nothing changed.
pub fn fit_box(e: &mut dyn DeckEditor, slide: i32, shape: usize, before: (f32, f32), after: (f32, f32)) -> bool {
    let Some(s) = e.slide(slide).and_then(|s| s.shapes.into_iter().nth(shape)) else { return false };
    let level = (s.text_turn.rem_euclid(180.0)).min(180.0 - s.text_turn.rem_euclid(180.0)) < 1.0;
    let sane = [before.0, before.1, after.0, after.1].iter().all(|v| v.is_finite());
    if s.text_fit != 2 || !level || !sane {
        return false;
    }
    let Some(o) = object_of(e, slide, &s).filter(|o| o.kind != "group") else { return false };
    let (w, h) = e.size();
    let anchor = if s.anchor >= 0 { s.anchor } else { i32::from(s.center) };
    let align = s.lines.first().map_or(0, |l| if l.align >= 0 { l.align } else { i32::from(s.center) });
    let old = [o.x * w, o.y * h, o.w * w, o.h * h];
    let new = grown(old, anchor, align, s.wrap, o.rotation, before, after);
    if old.iter().zip(&new).all(|(a, b)| (a - b).abs() < 0.05) {
        return false;
    }
    e.update_object(slide, o.id, new[0] / w, new[1] / h, new[2] / w, new[3] / h, None);
    true
}

/// Gives the table that is a drawn shape the heights of its rows, see `DeckEditor::fit_rows`.
pub fn fit_rows(e: &mut dyn DeckEditor, slide: i32, shape: usize, heights: &[f32]) -> bool {
    let Some(s) = e.slide(slide).and_then(|s| s.shapes.into_iter().nth(shape)) else { return false };
    object_of(e, slide, &s).is_some_and(|o| e.fit_rows(slide, o.id, heights))
}

/// The lines of a drawn shape.
pub fn lines(e: &mut dyn DeckEditor, slide: i32, shape: usize) -> Vec<SLine> {
    e.slide(slide).and_then(|s| s.shapes.into_iter().nth(shape)).map_or(Vec::new(), |s| s.lines)
}

/// Gives a shape the text `new`; `caret` is where the user is in it and `was` where the user was before, when known. Enter in an
/// empty list item ends the list, and Backspace at the start of a list item takes it out of the list. So the text can be
/// another one than `new`: read it again. False when nothing changed.
pub fn set(e: &mut dyn DeckEditor, slide: i32, shape: usize, new: &str, caret: usize, was: Option<usize>) -> bool {
    let lines = lines(e, slide, shape);
    set_lines(e, &lines, new, caret, was)
}

/// Like [`set`], for a caller that has the lines of the shape already: a slide is not read twice for a letter.
pub fn set_lines(e: &mut dyn DeckEditor, lines: &[SLine], new: &str, caret: usize, was: Option<usize>) -> bool {
    let new = new.replace("\r\n", "\n").replace('\r', "\n");
    let caret = crate::edit::text::fit(&new, caret);
    let (old, starts) = flat(lines);
    let Some(r) = lines.iter().find_map(|l| l.ref_id).filter(|_| old != new) else { return false };
    let no_list = LineFmt { list: Some(0), ..Default::default() };
    if let Some(l) = was.and_then(|w| lines.get(place(&starts, w).0).filter(|_| starts.contains(&w) && w <= old.len())).filter(|l| l.list > 0) {
        let w = was.unwrap_or(0);
        let enter = l.words().is_empty() && new.len() == old.len() + 1 && caret == w + 1 && new[..w] == old[..w] && new[w..].starts_with('\n') && new[w + 1..] == old[w..];
        let back = w > 0 && caret == w - 1 && new.len() + 1 == old.len() && new[..w - 1] == old[..w - 1] && new[w - 1..] == old[w..];
        if let (true, Some(r)) = (enter || back, l.ref_id) {
            e.format_line(r, &no_list);
            return true;
        }
    }
    e.set_paras(r, &edits(lines, &new, caret))
}

/// Gives the letters between two places a look. Alignment, lists, levels and line spacing are for the whole paragraphs. With
/// no letters between them it is the word there, or an empty paragraph.
pub fn format(e: &mut dyn DeckEditor, slide: i32, shape: usize, from: usize, to: usize, f: &LineFmt) {
    let lines = lines(e, slide, shape);
    format_lines(e, &lines, from, to, f);
}

/// Like [`format`], for a caller that has the lines already, also those of a cell.
pub fn format_lines(e: &mut dyn DeckEditor, lines: &[SLine], from: usize, to: usize, f: &LineFmt) {
    let (text, starts) = flat(lines);
    let (a, b) = (place(&starts, crate::edit::text::fit(&text, from.min(to))), place(&starts, crate::edit::text::fit(&text, from.max(to))));
    let paragraph = LineFmt { align: f.align, list: f.list, level: f.level, spacing: f.spacing, ..Default::default() };
    let letters = LineFmt { align: None, list: None, level: None, spacing: None, ..f.clone() };
    // From the end: a list in an .odp file can move the paragraphs after it.
    for i in (a.0..=b.0).rev() {
        let Some((l, r)) = lines.get(i).and_then(|l| Some((l, l.ref_id?))) else { continue };
        let n = l.words().len();
        if letters != LineFmt::default() {
            let (x, y) = if a == b { word_at(l.words(), a.1) } else { (if i == a.0 { a.1 } else { 0 }, if i == b.0 { b.1 } else { n }) };
            if n == 0 {
                e.format_line(r, &letters);
            } else if x < y {
                e.format_text(r, x, y, &letters);
            }
        }
        if paragraph != LineFmt::default() {
            e.format_line(r, &paragraph);
        }
    }
}

/// The look at a place, for the buttons of an app: that of the letter before the caret, or of the first selected letter.
pub fn look(lines: &[SLine], from: usize, to: usize) -> Option<SLine> {
    let (_, starts) = flat(lines);
    let at = place(&starts, from.min(to));
    let mut l = lines.get(at.0)?.clone();
    let p = if from == to { at.1 } else { at.1 + 1 };
    if let Some(r) = l.runs.iter().find(|r| p <= r.end).or(l.runs.last()).cloned() {
        (l.size_pt, l.bold, l.italic, l.underline, l.color, l.font) = (r.size_pt, r.bold, r.italic, r.underline, r.color, r.font);
    }
    Some(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(l: &[&str]) -> Vec<SLine> {
        l.iter().map(|t| SLine::new(*t, 18.0)).collect()
    }
    fn to(l: &[&str], new: &str, caret: usize) -> Vec<(usize, String)> {
        edits(&lines(l), new, caret).into_iter().map(|e| (e.from, e.text)).collect()
    }
    fn v(l: &[(usize, &str)]) -> Vec<(usize, String)> {
        l.iter().map(|(i, t)| (*i, (*t).into())).collect()
    }

    #[test]
    fn one_text_becomes_paragraphs_again() {
        let l = ["ab", "cd", "e\nf"];
        assert_eq!(to(&l, "ab\ncd\ne\nf", 0), v(&[(0, "ab"), (1, "cd"), (2, "e\nf")]));
        // Enter at the end of the first, at the start of the second, and in the middle.
        assert_eq!(to(&l, "ab\n\ncd\ne\nf", 3), v(&[(0, "ab"), (0, ""), (1, "cd"), (2, "e\nf")]));
        assert_eq!(to(&l, "ab\n\ncd\ne\nf", 4), v(&[(0, "ab"), (1, ""), (1, "cd"), (2, "e\nf")]));
        assert_eq!(to(&l, "a\nb\ncd\ne\nf", 2), v(&[(0, "a"), (0, "b"), (1, "cd"), (2, "e\nf")]));
        // A line break stays one, and Enter next to it starts a paragraph.
        assert_eq!(to(&l, "ab\ncd\ne\nxf", 9), v(&[(0, "ab"), (1, "cd"), (2, "e\nxf")]));
        assert_eq!(to(&l, "ab\ncd\ne\n\nf", 8), v(&[(0, "ab"), (1, "cd"), (2, "e"), (2, "\nf")]));
        // Backspace at a start joins, and a whole paragraph that goes away leaves the next one as it was.
        assert_eq!(to(&l, "abcd\ne\nf", 2), v(&[(0, "abcd"), (2, "e\nf")]));
        assert_eq!(to(&l, "ab\ne\nf", 3), v(&[(0, "ab"), (2, "e\nf")]));
        assert_eq!(to(&l, "", 0), v(&[(0, "")]));
        assert_eq!(to(&l, "ab\nx\ny\ncd\ne\nf", 7), v(&[(0, "ab"), (1, "x"), (1, "y"), (1, "cd"), (2, "e\nf")]));
        // A change away from the caret, as an autocorrection makes it.
        assert_eq!(to(&l, "ab\ncde\ne\nf", 1), v(&[(0, "ab"), (1, "cde"), (2, "e\nf")]));
        assert_eq!(to(&["é", ""], "éè\n", 4), v(&[(0, "éè"), (1, "")]));
    }

    #[test]
    fn every_edit_gives_the_text_that_was_asked() {
        // All ways to replace a part of a small text: the paragraphs hold exactly the new text, and paragraphs that the change
        // does not touch are the old ones.
        let l = ["a", "", "bb\nb", "b"];
        let (old, starts) = flat(&lines(&l));
        for a in 0..=old.len() {
            for b in a..=old.len() {
                for put in ["", "b", "\n", "b\n", "\nb", "b\nb"] {
                    let new = format!("{}{put}{}", &old[..a], &old[b..]);
                    let e = edits(&lines(&l), &new, a + put.len());
                    let t: Vec<&str> = e.iter().map(|p| p.text.as_str()).collect();
                    assert_eq!(t.join("\n"), new, "{a}..{b} {put:?}");
                    let (pa, pb) = (place(&starts, a).0, place(&starts, b).0);
                    assert!((0..pa).all(|i| e[i] == ParaEdit { from: i, text: l[i].into() }), "{a}..{b} {put:?} {e:?}");
                    let after = l.len() - 1 - pb;
                    assert!((0..after).all(|k| e[e.len() - 1 - k] == ParaEdit { from: l.len() - 1 - k, text: l[l.len() - 1 - k].into() }), "{a}..{b} {put:?} {e:?}");
                }
            }
        }
    }
}
