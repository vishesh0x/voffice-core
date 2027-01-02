//! An app with a document model of its own (Android) holds the text, its formats and what a person can change. A file has
//! more: fields, content controls, tab stops, frames, nested tables, charts and shapes, the headers with their pictures, the
//! theme. The document that was read stays here, and before a save its parts go back into the document of the app: whole for
//! a paragraph that nobody changed, and as far as they still fit for one that somebody changed.

use super::{runs, Doc, Look, Looks, Para, PageSetup, Run, SectionProps, Table};
use std::collections::HashSet;

/// What the model of the app can hold: each function gives what is left of its argument after a way through that model.
pub struct Seen<'a> {
    pub para: &'a dyn Fn(&Para) -> Para,
    pub look: &'a dyn Fn(&Look) -> Look,
}

/// `new`: the document of the app. `from[i]`: the paragraph of `old` that paragraph i of `new` was, counted from 1 (0: none).
/// `left_out`: paragraphs of `old`, counted from 0, that the app could not show (a picture of a kind that it cannot read);
/// they go back after the paragraph that was before them.
pub fn put_back(old: &Doc, mut new: Doc, from: &[u32], left_out: &[u32], seen: &Seen) -> Doc {
    let changes = new.paras.iter().any(|p| p.runs.iter().any(|r| r.rev != 0));
    let mut used: HashSet<u32> = HashSet::new();
    let paras: Vec<Para> = std::mem::take(&mut new.paras)
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            let k = from.get(i).copied().unwrap_or(0);
            match old.paras.get((k as usize).wrapping_sub(1)) {
                Some(o) => para(o, p, used.insert(k), changes, seen),
                None => p,
            }
        })
        .collect();
    let (paras, place) = with_left_out(old, paras, from, left_out);
    super::comments::restore(&old.comments, &mut new.comments);
    for c in &mut new.comments {
        c.para = c.para.and_then(|i| place.get(i).copied());
    }
    for b in &mut new.bookmarks {
        b.para = b.para.and_then(|i| place.get(i).copied());
    }
    new.paras = paras;
    new.looks = looks(&old.looks, new.looks, seen);
    new.hf_bodies = old.hf_bodies.clone();
    new.note_bodies = old.note_bodies.clone();
    new.theme = old.theme.clone();
    new.field_decls = old.field_decls.clone();
    if new.sections.len() == old.sections.len() {
        for (n, o) in new.sections.iter_mut().zip(&old.sections) {
            *n = SectionProps { header: std::mem::take(&mut n.header), footer: std::mem::take(&mut n.footer), heads: o.heads.clone() };
        }
    }
    new
}

/// The paragraphs with those that the app left out, and where each paragraph of the app is now.
fn with_left_out(old: &Doc, paras: Vec<Para>, from: &[u32], left_out: &[u32]) -> (Vec<Para>, Vec<usize>) {
    let mut add: Vec<(usize, Para)> = Vec::new();
    for &k in left_out {
        let Some(p) = old.paras.get(k as usize) else { continue };
        // After the last paragraph that was before it in the file. A person who deleted all of that part deleted this too.
        let near = from.iter().enumerate().filter(|(_, f)| **f > 0 && **f <= k).max_by_key(|(_, f)| **f).map(|(i, _)| i + 1);
        let first = from.iter().position(|f| *f > k + 1);
        if let Some(at) = near.or(first) {
            add.push((at, p.clone()));
        }
    }
    if add.is_empty() {
        let n = paras.len();
        return (paras, (0..n).collect());
    }
    add.sort_by_key(|a| a.0);
    let mut out = Vec::with_capacity(paras.len() + add.len());
    let mut place = Vec::with_capacity(paras.len());
    let mut add = add.into_iter().peekable();
    for (i, p) in paras.into_iter().enumerate() {
        while let Some((_, q)) = add.next_if(|a| a.0 <= i) {
            out.push(q);
        }
        place.push(out.len());
        out.push(p);
    }
    out.extend(add.map(|a| a.1));
    (out, place)
}

fn looks(old: &Looks, new: Looks, seen: &Seen) -> Looks {
    let of = |o: Option<&Look>, n: Look| match o {
        Some(o) if (seen.look)(o) == n => o.clone(),
        Some(o) => Look { no_line_numbers: o.no_line_numbers, geo: o.geo.clone(), ..n },
        None => n,
    };
    let p = new.page;
    Looks {
        by_style: new.by_style.into_iter().map(|(s, l)| (s, of(old.style(s), l))).collect(),
        by_id: new.by_id.into_iter().map(|(s, l)| { let l = of(old.id(&s), l); (s, l) }).collect(),
        page: PageSetup {
            w: p.w, h: p.h, left: p.left, right: p.right, top: p.top, bottom: p.bottom, cols: p.cols, col_gap: p.col_gap,
            line_numbers: p.line_numbers, color: p.color, ..old.page.clone()
        },
        bullets: new.bullets,
        ..old.clone()
    }
}

/// The paragraph as the app has it, with its runs joined, so that two ways to cut the same text are equal.
fn joined(p: &Para) -> Para {
    Para { runs: runs::norm(p.runs.clone()), ..p.clone() }
}

fn para(old: &Para, new: Para, first: bool, changes: bool, seen: &Seen) -> Para {
    if joined(&(seen.para)(old)) == joined(&new) {
        let mut p = old.clone();
        if !changes {
            // Each change is settled: so are those at the ends of paragraphs.
            (p.end_rev, p.end_by) = (0, None);
        }
        if !first {
            // A copy of a paragraph has no second copy of its objects: two objects with one identity need a repair in Word.
            p.objects.clear();
            p.runs.retain(|r| !r.is_object());
            p.set_floats(Vec::new());
        }
        return p;
    }
    let mut p = new;
    if p.table.is_none() && !p.is_block() {
        p.runs = dressed(&old.runs, std::mem::take(&mut p.runs), first);
    }
    let same_level = p.level == old.level;
    let list = old.geo.as_ref().is_some_and(|g| g.list.is_some());
    let same_style = (p.style, &p.style_id) == (old.style, &old.style_id) && (same_level || list);
    if same_style {
        p.geo = old.geo.clone();
        if !same_level {
            // The item stays in its list, and its new level says where it stands.
            let was = (seen.para)(old);
            if let Some(g) = &mut p.geo {
                let g = std::sync::Arc::make_mut(g);
                (g.left, g.first) = (None, None);
            }
            if p.indent == was.indent {
                p.indent = 0.0;
            }
            if p.first_line == was.first_line {
                p.first_line = 0.0;
            }
        }
        if p.line != (seen.para)(old).line {
            let times = p.line;
            p.set_line(times);
        }
    } else if first {
        p.set_floats(old.floats().to_vec());
    }
    if first {
        p.objects = old.objects.clone();
    } else {
        p.set_floats(Vec::new());
    }
    p.more = old.more.clone();
    p.region = old.region.clone();
    p.control = old.control.clone();
    p.no_line_numbers = old.no_line_numbers;
    if p.section_break && old.section_break {
        p.section_page = old.section_page.clone();
    }
    if changes {
        (p.end_rev, p.end_by) = (old.end_rev, old.end_by.clone());
    }
    if let (Some(n), Some(o)) = (p.table.take(), &old.table) {
        p.table = Some(table(o, n, first, changes, seen));
    }
    p
}

fn table(old: &Table, mut new: Table, first: bool, changes: bool, seen: &Seen) -> Table {
    let size = |t: &Table| (t.rows.len(), t.col_count());
    if size(old) != size(&new) {
        return new;
    }
    // What the app saw of the old table: its cells without tables in them.
    let mut plain = old.clone();
    plain.flatten_cells();
    new.place = old.place.clone();
    for (at, cell) in &mut new.rich {
        let Some(text) = new.rows.get_mut(at.0 as usize).and_then(|row| row.get_mut(at.1 as usize)) else { continue };
        // The paragraphs do not count for a cell whose text the app changed.
        if *text != super::rich_text(cell) {
            continue;
        }
        let Some((_, was)) = old.rich.iter().find(|c| c.0 == *at) else { continue };
        let shown = plain.rich.iter().find(|c| c.0 == *at).map(|c| &c.1);
        let same = shown.is_some_and(|s| s.len() == cell.len() && s.iter().zip(&*cell).all(|(a, b)| joined(&(seen.para)(a)) == joined(b)));
        if same && first {
            *cell = was.clone();
        } else if was.len() == cell.len() && was.iter().all(|p| p.table.is_none()) {
            let got = std::mem::take(cell);
            *cell = was.iter().zip(got).map(|(o, n)| para(o, n, first, changes, seen)).collect();
        }
        *text = super::rich_text(cell);
    }
    new
}

/// The runs of the app with what those of the file say besides: each letter that is still there has it again. `objects`: put
/// the objects in the line back too, at their places between the letters.
fn dressed(old: &[Run], new: Vec<Run>, objects: bool) -> Vec<Run> {
    let mut was: Vec<(char, usize)> = Vec::new();
    let mut things: Vec<(usize, &Run)> = Vec::new();
    for (k, r) in old.iter().enumerate() {
        if r.is_object() {
            things.push((was.len(), r));
        } else {
            was.extend(r.text.chars().map(|c| (c, k)));
        }
    }
    let now: Vec<char> = new.iter().flat_map(|r| r.text.chars()).collect();
    let most = was.len().min(now.len());
    let head = (0..most).take_while(|&i| was[i].0 == now[i]).count();
    let tail = (0..most - head).take_while(|&i| was[was.len() - 1 - i].0 == now[now.len() - 1 - i]).count();
    let end = now.len() - tail;
    // The run that typed letters stand in: the one around them.
    let left = head.checked_sub(1).map(|i| was[i].1);
    let right = was.get(was.len() - tail).map(|w| w.1);
    let around = match (left, right) {
        (Some(a), Some(b)) if a == b => Some(a),
        (Some(a), Some(b)) if old[a].code.is_some() && matches!((&old[a].code, &old[b].code), (Some(x), Some(y)) if std::sync::Arc::ptr_eq(x, y)) => Some(a),
        _ => None,
    };
    let source = |i: usize| -> Option<usize> {
        if i < head {
            Some(was[i].1)
        } else if i >= end {
            Some(was[was.len() - (now.len() - i)].1)
        } else {
            around
        }
    };
    let mut things: std::collections::VecDeque<(usize, &Run)> = things
        .into_iter()
        .filter(|_| objects)
        .map(|(at, r)| (if at <= head { at } else if at >= was.len() - tail { now.len() - (was.len() - at) } else { head }, r))
        .collect();
    let mut out: Vec<Run> = Vec::with_capacity(new.len() + things.len());
    let mut i = 0;
    for r in new {
        let mut from: Option<Option<usize>> = None;
        for c in r.text.chars() {
            let mut cut = false;
            while things.front().is_some_and(|t| t.0 <= i) {
                if let Some((_, t)) = things.pop_front() {
                    out.push(t.clone());
                    cut = true;
                }
            }
            let s = source(i);
            if cut || from != Some(s) {
                let mut q = Run { text: String::new(), ..r.clone() };
                match s {
                    Some(k) => dress(&mut q, &old[k]),
                    // The language and the like go on in what a person types.
                    None => {
                        if let Some(k) = left {
                            q.more = old[k].more.clone();
                            q.off = old[k].off;
                        }
                        // Small letters over it: the app says which ones, and the file how they look.
                        if let Some(t) = q.code.as_ref().and_then(|c| c.ruby_text()) {
                            q.code = old.iter().filter_map(|o| o.code.as_ref()).find(|c| c.ruby_text() == Some(t)).cloned().or(q.code);
                        }
                    }
                }
                out.push(q);
                from = Some(s);
            }
            if let Some(q) = out.last_mut() {
                q.text.push(c);
            }
            i += 1;
        }
    }
    out.extend(things.into_iter().map(|t| t.1.clone()));
    runs::norm(out)
}

fn dress(q: &mut Run, o: &Run) {
    if q.rev != 0 && q.rev == o.rev {
        q.by = o.by.clone();
    }
    q.math = o.math.clone();
    q.field = o.field.clone();
    q.control = o.control.clone();
    q.code = o.code.clone();
    q.marks = o.marks.clone();
    q.off = o.off;
    q.more = o.more.clone();
}
