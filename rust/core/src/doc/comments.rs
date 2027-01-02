//! The words that a comment is about. Each run in the range of a comment has the mark of the comment among `Run::marks`, so the
//! range stays on its words when the text changes, also in the cells of a table and over more than one paragraph.

use super::{Comment, Doc, Para, Run};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The mark of the comment with this key. No bookmark can have such a name.
pub(crate) fn mark_of(key: &str) -> String {
    format!("\u{1}{key}")
}

pub(crate) fn is_mark(name: &str) -> bool {
    name.starts_with('\u{1}')
}

pub(crate) fn add_mark(r: &mut Run, mark: &str) {
    let mut l = r.marks.as_deref().cloned().unwrap_or_default();
    if !l.iter().any(|m| m == mark) {
        l.push(mark.to_string());
        r.marks = Some(Arc::new(l));
    }
}

fn each_story<'a>(ps: &'a [Para], f: &mut dyn FnMut(&'a [Para])) {
    f(ps);
    for p in ps {
        p.table.iter().flat_map(|t| &t.rich).for_each(|(_, ps)| each_story(ps, f));
    }
}

/// The comments that stand on a paragraph of the document, with the number that each has in a Word file: its own when it has one.
pub(crate) fn numbers(doc: &Doc) -> Vec<(usize, u32)> {
    let there: Vec<usize> = (0..doc.comments.len()).filter(|i| doc.comments[*i].para.is_some_and(|p| p < doc.paras.len())).collect();
    let own = |i: usize| doc.comments[i].key.parse::<u32>().ok().filter(|n| *n < 1_000_000);
    let mut used: HashSet<u32> = HashSet::new();
    let first: Vec<Option<u32>> = there.iter().map(|i| own(*i).filter(|n| used.insert(*n))).collect();
    let mut next = used.iter().max().map_or(0, |n| n + 1);
    there
        .into_iter()
        .zip(first)
        .map(|(i, n)| {
            (i, n.unwrap_or_else(|| {
                next += 1;
                next - 1
            }))
        })
        .collect()
}

/// The document with a mark for each comment that has its words only as a text (one that an app made), or that stands on a table.
pub(crate) fn placed(doc: &Doc) -> Cow<'_, Doc> {
    let mut have: HashSet<&str> = HashSet::new();
    each_story(&doc.paras, &mut |ps| ps.iter().flat_map(|p| &p.runs).filter(|r| !r.text.is_empty()).flat_map(|r| r.marks.iter().flat_map(|m| m.iter())).filter(|m| is_mark(m)).for_each(|m| _ = have.insert(m)));
    let waits = |c: &Comment| {
        let Some(p) = c.para.and_then(|i| doc.paras.get(i)) else { return false };
        (c.key.is_empty() || !have.contains(mark_of(&c.key).as_str())) && (p.table.is_some() || !p.is_block() && !c.quote.trim().is_empty())
    };
    let all: Vec<usize> = (0..doc.comments.len()).filter(|i| waits(&doc.comments[*i])).collect();
    if all.is_empty() {
        return Cow::Borrowed(doc);
    }
    let mut out = doc.clone();
    for i in all {
        let c = &mut out.comments[i];
        if c.key.is_empty() {
            c.key = format!("new{i}");
        }
        let (mark, quote) = (mark_of(&c.key), c.quote.trim().to_string());
        let Some(p) = c.para.and_then(|k| out.paras.get_mut(k)) else { continue };
        let Some(t) = &mut p.table else {
            put_on(&mut p.runs, &quote, &mark);
            continue;
        };
        if t.rich.iter_mut().flat_map(|(_, ps)| ps.iter_mut()).any(|p| put_on(&mut p.runs, &quote, &mark)) {
            continue;
        }
        // Nothing says where: the first text of the table.
        if let Some(r) = t.rich.iter_mut().flat_map(|(_, ps)| ps.iter_mut()).flat_map(|p| p.runs.iter_mut()).find(|r| !r.text.is_empty()) {
            add_mark(r, &mark);
        }
    }
    Cow::Owned(out)
}

/// Marks `quote` in these runs, where they have it.
fn put_on(rs: &mut Vec<Run>, quote: &str, mark: &str) -> bool {
    let text: String = rs.iter().map(|r| r.text.as_str()).collect();
    let Some(a) = text.find(quote).filter(|_| !quote.is_empty()) else { return false };
    let b = a + quote.len();
    let mut at = 0;
    let mut out = Vec::with_capacity(rs.len() + 2);
    for r in rs.drain(..) {
        let (from, to) = (at, at + r.text.len());
        at = to;
        let (s, e) = (a.clamp(from, to) - from, b.clamp(from, to) - from);
        if s == e {
            out.push(r);
        } else if r.code.is_some() || r.field.is_some() || r.math.is_some() {
            // The result of a field is one piece.
            out.push(r);
            out.last_mut().into_iter().for_each(|r| add_mark(r, mark));
        } else {
            let part = |t: &str| Run { text: t.to_string(), ..r.clone() };
            let mut mid = part(&r.text[s..e]);
            add_mark(&mut mid, mark);
            out.extend([part(&r.text[..s]), mid, part(&r.text[e..])].into_iter().filter(|r| !r.text.is_empty()));
        }
    }
    *rs = out;
    true
}

/// A place holder for the start (`on`) or the end of comment number `k` in a text.
pub(crate) fn holder(k: usize, on: bool) -> String {
    format!("{}{k}\u{FDD1}", if on { '\u{FDD0}' } else { '\u{FDD2}' })
}

/// The document with a place holder at the start and at the end of each range, and the comments that have one.
pub(crate) fn held(doc: &Doc) -> (Cow<'_, Doc>, HashSet<usize>) {
    let by: HashMap<String, usize> = doc.comments.iter().enumerate().filter(|(_, c)| !c.key.is_empty() && c.para.is_some()).map(|(i, c)| (mark_of(&c.key), i)).collect();
    let mut done = HashSet::new();
    if by.is_empty() {
        return (Cow::Borrowed(doc), done);
    }
    /// The first stretch of each mark in a story: from the run with this number to that one.
    fn go(ps: &mut [Para], by: &HashMap<String, usize>, done: &mut HashSet<usize>) {
        let mut at: HashMap<usize, (usize, usize)> = HashMap::new();
        let mut n = 0;
        for r in ps.iter().flat_map(|p| &p.runs).filter(|r| !r.text.is_empty()) {
            for k in r.marks.iter().flat_map(|m| m.iter()).filter_map(|m| by.get(m)).filter(|k| !done.contains(k)) {
                let e = at.entry(*k).or_insert((n, n));
                if e.1 + 1 == n {
                    e.1 = n;
                }
            }
            n += 1;
        }
        let mut n = 0;
        for p in ps {
            if !at.is_empty() {
                let mut out = Vec::with_capacity(p.runs.len());
                for r in std::mem::take(&mut p.runs) {
                    if r.text.is_empty() {
                        out.push(r);
                        continue;
                    }
                    // Deleted text is in another place of the file, and a comment in it would be lost.
                    let (rev, by) = if r.rev == 2 { (0, None) } else { (r.rev, r.by.clone()) };
                    let own = |text: String| Run { text, code: r.code.clone().filter(|c| c.ruby_text().is_some()), hl: r.hl, rev, by: by.clone(), ..Run::default() };
                    let edge = |on: bool| {
                        let mut l: Vec<usize> = at.iter().filter(|(_, e)| if on { e.0 == n } else { e.1 == n }).map(|(k, _)| *k).collect();
                        l.sort_unstable();
                        l.iter().map(|k| holder(*k, on)).collect::<String>()
                    };
                    let (a, b) = (edge(true), edge(false));
                    if !a.is_empty() {
                        out.push(own(a));
                    }
                    let end = (!b.is_empty()).then(|| own(b));
                    out.push(r);
                    out.extend(end);
                    n += 1;
                }
                p.runs = out;
            }
            let Some(t) = &mut p.table else { continue };
            for ((r, c), ps) in &mut t.rich {
                // The text of a cell says whether its paragraphs still count.
                let text = t.rows.get_mut(*r as usize).and_then(|l| l.get_mut(*c as usize)).filter(|t| **t == super::rich_text(ps));
                go(ps, by, done);
                if let Some(t) = text {
                    *t = super::rich_text(ps);
                }
            }
        }
        done.extend(at.into_keys());
    }
    let mut out = doc.clone();
    go(&mut out.paras, &by, &mut done);
    (Cow::Owned(out), done)
}

/// The comments of an app get back what the file says of them and the app does not hold.
pub(crate) fn restore(old: &[Comment], new: &mut [Comment]) {
    let mut free: Vec<&Comment> = old.iter().collect();
    for c in new.iter_mut().filter(|c| c.key.is_empty()) {
        if let Some(k) = free.iter().position(|o| o.author == c.author && o.date == c.date && o.text == c.text) {
            let o = free.remove(k);
            (c.key, c.body) = (o.key.clone(), o.body.clone());
        }
    }
}
