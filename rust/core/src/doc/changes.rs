//! Recorded changes over whole paragraphs: accept or reject them, also where the end of a paragraph was put in or taken out.
//!
//! A run knows its change in `rev`; the end of a paragraph in `end_rev`. When a deleted end goes, the paragraph and the next
//! one become one.

use super::{runs, Para};

/// Joins each paragraph whose end goes (`gone`) with the next one. Gives the paragraphs, and the new place of each old one.
pub fn join(ps: Vec<Para>, gone: &[bool]) -> (Vec<Para>, Vec<usize>) {
    let mut out: Vec<Para> = Vec::with_capacity(ps.len());
    let mut place = Vec::with_capacity(ps.len());
    // The last paragraph of `out` waits for the next one.
    let mut open = false;
    for (i, p) in ps.into_iter().enumerate() {
        let ends = !gone.get(i).copied().unwrap_or(false) || p.is_block();
        match out.last_mut().filter(|_| open) {
            Some(first) if !p.is_block() => {
                let objects = first.objects.iter().chain(&p.objects).cloned().collect();
                let (section_break, section_page) = (p.section_break, p.section_page.clone());
                let floats: Vec<_> = first.floats().iter().chain(p.floats()).cloned().collect();
                if runs::plain(&first.runs).is_empty() {
                    let (page_break, col_break) = if first.page_break { (true, first.col_break) } else { (p.page_break, p.col_break) };
                    *first = Para { page_break, col_break, ..p };
                } else {
                    let mut l = std::mem::take(&mut first.runs);
                    l.extend(p.runs);
                    first.runs = runs::norm(l);
                    (first.end_rev, first.end_by, first.hidden) = (p.end_rev, p.end_by, p.hidden);
                }
                (first.section_break, first.section_page, first.objects) = (section_break, section_page, objects);
                first.set_floats(floats);
            }
            Some(first) => {
                // A table or a picture follows: nothing to join with, so only an empty paragraph goes.
                if first.runs.is_empty() && !first.section_break && first.floats().is_empty() {
                    *first = p;
                } else {
                    out.push(p);
                }
            }
            None => out.push(p),
        }
        place.push(out.len() - 1);
        open = !ends;
    }
    if open && out.len() > 1 && out.last().is_some_and(|p| p.runs.is_empty() && !p.section_break && p.floats().is_empty()) {
        out.pop();
        let last = out.len() - 1;
        place.iter_mut().for_each(|k| *k = (*k).min(last));
    }
    (out, place)
}

/// All changes of a story accepted or rejected.
pub fn settle(mut ps: Vec<Para>, accept: bool) -> (Vec<Para>, Vec<usize>) {
    let drop = if accept { 2 } else { 1 };
    let gone: Vec<bool> = ps.iter().map(|p| p.end_rev == drop).collect();
    for p in &mut ps {
        (p.end_rev, p.end_by) = (0, None);
        if p.runs.iter().any(|r| r.rev != 0) {
            p.runs = runs::resolve(&p.runs, accept);
        }
        let Some(t) = &mut p.table else { continue };
        for k in 0..t.rich.len() {
            let ((r, c), cell) = &t.rich[k];
            let (r, c) = (*r as usize, *c as usize);
            if !any(cell) || t.rich_at(r, c).is_none() {
                continue;
            }
            let new = settle(std::mem::take(&mut t.rich[k].1), accept).0;
            t.rows[r][c] = super::rich_text(&new);
            t.rich[k].1 = new;
        }
    }
    join(ps, &gone)
}

/// Whether a story has recorded changes, also in the cells of its tables.
pub fn any(ps: &[Para]) -> bool {
    ps.iter().any(|p| p.end_rev != 0 || p.runs.iter().any(|r| r.rev != 0) || p.table.as_ref().is_some_and(|t| t.rich.iter().any(|(_, c)| any(c))))
}
