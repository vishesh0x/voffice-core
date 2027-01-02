//! Editing of documents: the text, the selection, and undo.
//!
//! Every change goes through [`WordEdit::replace`] (some body paragraphs become others) or [`WordEdit::set_rest`]
//! (notes, comments, headers, page setup), so that one list of steps can undo all of them.

use super::text;
use crate::doc::{endnotes, fields, geo, notes, object, runs, Bookmark, Comment, Doc, Image, PStyle, PageSetup, Para, RevBy, Run, Table, TextBox};
use std::time::{Duration, Instant};
use super::place::{cell_paras, Addr, Pos};

/// What a step does, so that letters typed one after the other become one step.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Typing,
    Deleting,
    /// Changes of the same control in a row (a colour, a width) are one step.
    Live(u32),
    Other,
}

struct Step {
    at: usize,
    old: Vec<Para>,
    new: Vec<Para>,
    /// The places of comments and bookmarks before and after, when the number of paragraphs changes.
    marks: Option<(Marks, Marks)>,
    /// The document without its paragraphs, before and after.
    rest: Option<(Box<Doc>, Box<Doc>)>,
    before: (Pos, Pos),
    after: (Pos, Pos),
    revs: (u64, u64),
    kind: Kind,
    when: Instant,
}

type Marks = (Vec<Option<usize>>, Vec<Option<usize>>);

pub struct WordEdit {
    pub doc: Doc,
    /// Where the selection starts, and where the caret is.
    pub anchor: Pos,
    pub head: Pos,
    /// The format for the next letters, when it was set with no selection.
    pub pending: Option<Run>,
    /// Record changes for review.
    pub track: bool,
    pub author: String,
    /// Hidden text shows, and the caret goes into it.
    pub show_hidden: bool,
    undo: Vec<Step>,
    redo: Vec<Step>,
    rev: u64,
    count: u64,
    /// Steps that become one step in the end must all stay (see `as_one`).
    whole: bool,
    /// A macro works: its changes are no steps, and the whole run is one (see `one_step`).
    quiet: bool,
}

const MAX_STEPS: usize = 500;

/// Cuts runs at a byte offset.
pub fn split_runs(l: &[Run], at: usize) -> (Vec<Run>, Vec<Run>) {
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let mut o = 0;
    for r in l {
        let n = r.text.len();
        if o + n <= at {
            a.push(r.clone());
        } else if o >= at {
            b.push(r.clone());
        } else {
            let k = text::fit(&r.text, at - o);
            a.push(Run { text: r.text[..k].into(), ..r.clone() });
            b.push(Run { text: r.text[k..].into(), ..r.clone() });
        }
        o += n;
    }
    (a, b)
}

pub fn slice_runs(l: &[Run], from: usize, to: usize) -> Vec<Run> {
    split_runs(&split_runs(l, to).0, from).1
}

/// The format of the letter before a place (or after it, at the start).
pub(crate) fn format_at(l: &[Run], at: usize) -> Run {
    let mut o = 0;
    for r in l {
        o += r.text.len();
        if at <= o && !r.text.is_empty() {
            return Run { text: String::new(), ..r.clone() };
        }
    }
    l.last().map(|r| Run { text: String::new(), ..r.clone() }).unwrap_or_default()
}

/// Whether the run shows as an equation: nobody changed its text.
fn is_equation(r: &Run) -> bool {
    r.math.as_ref().is_some_and(|m| m.text == r.text) && !r.text.is_empty()
}

/// A place inside an equation goes to its end (`Some(true)`), its start (`Some(false)`) or the nearest of the two: an equation
/// is one thing for a person, as a picture is.
fn over_equation(p: &Para, off: usize, forward: Option<bool>) -> usize {
    let mut at = 0;
    for r in &p.runs {
        let end = at + r.text.len();
        if at < off && off < end && is_equation(r) {
            return if forward.unwrap_or(off - at > end - off) { end } else { at };
        }
        at = end;
    }
    off
}

fn same_place(p: &Pos) -> (usize, usize, usize) {
    (p.at.para, p.at.sub, p.off)
}

impl WordEdit {
    pub fn new(mut doc: Doc) -> WordEdit {
        if doc.paras.is_empty() {
            doc.paras.push(Para::default());
        }
        let author = if doc.rev_author.is_empty() { "Author".into() } else { doc.rev_author.clone() };
        let mut e = WordEdit {
            doc,
            anchor: Pos::default(),
            head: Pos::default(),
            pending: None,
            track: false,
            author,
            show_hidden: false,
            undo: Vec::new(),
            redo: Vec::new(),
            rev: 0,
            count: 0,
            whole: false,
            quiet: false,
        };
        e.head = e.start_of(0);
        e.anchor = e.head;
        e
    }

    // ---------------------------------------------------------------- places

    /// The paragraphs of the story (the body, or one table cell) that a place is in.
    pub fn story(&self, at: &Addr) -> std::borrow::Cow<'_, [Para]> {
        match at.cell {
            None => (&self.doc.paras[..]).into(),
            Some((r, c)) => self.doc.paras.get(at.para).and_then(|p| p.table.as_ref()).map(|t| cell_paras(t, r, c)).unwrap_or_default().into(),
        }
    }

    fn index(at: &Addr) -> usize {
        if at.cell.is_some() { at.sub } else { at.para }
    }

    fn addr(at: &Addr, i: usize) -> Addr {
        if at.cell.is_some() { Addr { sub: i, ..*at } } else { Addr::body(i) }
    }

    pub fn para(&self, at: &Addr) -> Option<Para> {
        self.story(at).get(Self::index(at)).cloned()
    }

    pub fn text_at(&self, at: &Addr) -> String {
        if at.cell.is_none() {
            return self.doc.paras.get(at.para).map(Para::text).unwrap_or_default();
        }
        self.para(at).map(|p| p.text()).unwrap_or_default()
    }

    /// Text length, or 1 for a picture, a table or a text box: before it is 0 and after it is 1.
    pub(crate) fn len_of(p: &Para) -> usize {
        if p.is_block() { 1 } else { p.runs.iter().map(|r| r.text.len()).sum() }
    }

    /// The first place in a body paragraph: in the first cell for a table.
    pub fn start_of(&self, para: usize) -> Pos {
        match self.doc.paras.get(para) {
            Some(p) if p.table.is_some() => Pos::new(Addr::cell(para, 0, 0, 0), 0),
            _ => Pos::new(Addr::body(para), 0),
        }
    }

    /// A place that exists, near to this one.
    pub fn fit(&self, p: Pos) -> Pos {
        let mut p = p;
        p.at.para = p.at.para.min(self.doc.paras.len() - 1);
        let body = &self.doc.paras[p.at.para];
        if let Some((r, c)) = p.at.cell {
            match &body.table {
                Some(t) if !t.rows.is_empty() => {
                    let r = r.min(t.rows.len() - 1);
                    let c = c.min(t.col_count().saturating_sub(1));
                    let ps = cell_paras(t, r, c);
                    let sub = p.at.sub.min(ps.len() - 1);
                    let off = if ps[sub].is_block() { p.off.min(1) } else { over_equation(&ps[sub], text::fit(&ps[sub].text(), p.off), None) };
                    return Pos::new(Addr::cell(p.at.para, r, c, sub), off);
                }
                _ => p.at = Addr::body(p.at.para),
            }
        }
        p.at.sub = 0;
        p.off = if body.is_block() { p.off.min(1) } else { over_equation(body, text::fit(&body.text(), p.off), None) };
        p
    }

    /// The selection from its start to its end, in one story. A selection that goes out of a table takes the whole table.
    pub fn range(&self) -> (Pos, Pos) {
        let (a, b) = (self.anchor, self.head);
        if a.at.same_story(&b.at) {
            return if same_place(&a) <= same_place(&b) { (a, b) } else { (b, a) };
        }
        if a.at.para == b.at.para {
            return (Pos::new(Addr::body(a.at.para), 0), Pos::new(Addr::body(a.at.para), 1));
        }
        let (a, b) = if a.at.para < b.at.para { (a, b) } else { (b, a) };
        let up = |p: Pos, end: bool| if p.at.cell.is_some() { Pos::new(Addr::body(p.at.para), usize::from(end)) } else { p };
        (up(a, false), up(b, true))
    }

    pub fn has_selection(&self) -> bool {
        self.anchor != self.head
    }

    pub fn select(&mut self, anchor: Pos, head: Pos) {
        self.pending = None;
        self.anchor = self.fit(anchor);
        self.head = self.fit(head);
        // The next letters start a new step.
        if let Some(s) = self.undo.last_mut() {
            if s.after != (self.anchor, self.head) && s.kind != Kind::Other {
                s.kind = Kind::Other;
            }
        }
    }

    pub fn select_all(&mut self) {
        let last = self.doc.paras.len() - 1;
        if self.head.at.cell.is_some() {
            // First all of the cell, then all of the document.
            let n = self.story(&self.head.at).len() - 1;
            let end = Self::addr(&self.head.at, n);
            let (a, b) = (Pos::new(Self::addr(&self.head.at, 0), 0), Pos::new(end, self.para(&end).map_or(0, |p| Self::len_of(&p))));
            if self.range() != (a, b) {
                self.select(a, b);
                return;
            }
        }
        self.pending = None;
        self.anchor = Pos::new(Addr::body(0), 0);
        self.head = Pos::new(Addr::body(last), Self::len_of(&self.doc.paras[last]));
    }

    /// The place one letter or word before or after.
    pub fn step(&self, p: Pos, forward: bool, word: bool) -> Pos {
        let mut p = self.step_in(p, forward, word);
        // Over paragraphs that do not show, except when there is nothing behind them.
        for _ in 0..self.doc.paras.len() {
            if self.show_hidden || !self.para(&p.at).is_some_and(|q| q.is_hidden()) {
                break;
            }
            let edge = Pos::new(p.at, if forward { self.para(&p.at).map_or(0, |q| Self::len_of(&q)) } else { 0 });
            let next = self.step_in(edge, forward, false);
            if next == edge {
                break;
            }
            p = next;
        }
        p
    }

    /// The place on the other side of hidden text, when `p` is in front of some.
    fn over_hidden(&self, p: Pos, forward: bool) -> Pos {
        if self.show_hidden {
            return p;
        }
        let Some(q) = self.para(&p.at).filter(|q| !q.is_block() && q.runs.iter().any(|r| r.hidden)) else { return p };
        let (a, b) = split_runs(&q.runs, p.off);
        let n = |r: &&Run| r.hidden || r.text.is_empty();
        let off = if forward { p.off + b.iter().take_while(n).map(|r| r.text.len()).sum::<usize>() } else { p.off - a.iter().rev().take_while(n).map(|r| r.text.len()).sum::<usize>() };
        Pos::new(p.at, off)
    }

    fn step_in(&self, p: Pos, forward: bool, word: bool) -> Pos {
        let p = self.over_hidden(p, forward);
        let story = self.story(&p.at);
        let i = Self::index(&p.at);
        let Some(para) = story.get(i) else { return self.fit(p) };
        let len = Self::len_of(para);
        let stay = |off| Pos::new(p.at, off);
        if forward && p.off < len {
            if para.is_block() {
                return stay(1);
            }
            let t = para.text();
            return stay(over_equation(para, self.before_hidden(para, p.off, if word { text::next_word(&t, p.off) } else { text::next(&t, p.off) }), Some(true)));
        }
        if !forward && p.off > 0 {
            if para.is_block() {
                return stay(0);
            }
            let t = para.text();
            return stay(over_equation(para, self.before_hidden(para, p.off, if word { text::prev_word(&t, p.off) } else { text::prev(&t, p.off) }), Some(false)));
        }
        let to = if forward { (i + 1 < story.len()).then_some(i + 1) } else { i.checked_sub(1) };
        if let Some(k) = to {
            // A table in the body: into its first or last cell.
            if p.at.cell.is_none() {
                if let Some(t) = &story[k].table {
                    let (r, c) = if forward { (0, 0) } else { (t.rows.len().saturating_sub(1), t.col_count().saturating_sub(1)) };
                    let ps = cell_paras(t, r, c);
                    let sub = if forward { 0 } else { ps.len() - 1 };
                    return Pos::new(Addr::cell(k, r, c, sub), if forward { 0 } else { Self::len_of(&ps[sub]) });
                }
            }
            return Pos::new(Self::addr(&p.at, k), if forward { 0 } else { Self::len_of(&story[k]) });
        }
        // Out of a cell: to the next one, then out of the table.
        if let (Some((r, c)), Some(t)) = (p.at.cell, self.doc.paras[p.at.para].table.as_ref()) {
            if let Some((r, c)) = Self::next_cell(t, r, c, forward) {
                let ps = cell_paras(t, r, c);
                let sub = if forward { 0 } else { ps.len() - 1 };
                return Pos::new(Addr::cell(p.at.para, r, c, sub), if forward { 0 } else { Self::len_of(&ps[sub]) });
            }
            let k = if forward { p.at.para + 1 } else { p.at.para.wrapping_sub(1) };
            if let Some(q) = self.doc.paras.get(k) {
                return if forward { self.start_of(k) } else { Pos::new(Addr::body(k), Self::len_of(q)) };
            }
        }
        p
    }

    /// The end of a step from `from` to `to`, or the first hidden letter on the way: a word stops there, so that hidden text
    /// is never deleted with it unseen.
    fn before_hidden(&self, para: &Para, from: usize, to: usize) -> usize {
        if self.show_hidden {
            return to;
        }
        let mut at = 0;
        let mut out = to;
        for r in &para.runs {
            let (a, b) = (at, at + r.text.len());
            at = b;
            if r.hidden && from < to && a >= from && a < out {
                out = a;
            }
            if r.hidden && from > to && b <= from && b > out {
                out = b;
            }
        }
        out
    }

    /// The cell after or before, without the ones that a merged cell covers.
    pub fn next_cell(t: &Table, r: usize, c: usize, forward: bool) -> Option<(usize, usize)> {
        let (rows, cols) = (t.rows.len(), t.col_count());
        let mut k = r * cols + c;
        loop {
            k = if forward { k + 1 } else { k.checked_sub(1)? };
            if k >= rows * cols {
                return None;
            }
            let (r, c) = (k / cols, k % cols);
            if owner(t, r, c) == (r, c) {
                return Some((r, c));
            }
        }
    }

    // ---------------------------------------------------------------- steps

    pub fn revision(&self) -> u64 {
        self.rev
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn marks(&self) -> Marks {
        (self.doc.comments.iter().map(|c| c.para).collect(), self.doc.bookmarks.iter().map(|b| b.para).collect())
    }

    fn put_marks(&mut self, m: &Marks) {
        self.doc.comments.iter_mut().zip(&m.0).for_each(|(c, p)| c.para = *p);
        self.doc.bookmarks.iter_mut().zip(&m.1).for_each(|(b, p)| b.para = *p);
    }

    fn push(&mut self, mut s: Step) {
        self.count += 1;
        let old = std::mem::replace(&mut self.rev, self.count);
        s.revs = (old, self.rev);
        if self.quiet {
            return;
        }
        self.redo.clear();
        if let Some(last) = self.undo.last_mut() {
            let close = s.when.duration_since(last.when) < Duration::from_secs(3) || matches!(s.kind, Kind::Live(_));
            let simple = |s: &Step| s.old.len() == 1 && s.new.len() == 1 && s.rest.is_none();
            let live = matches!(s.kind, Kind::Live(_)) && last.new.len() == s.old.len() && last.rest.is_none() && s.rest.is_none();
            if last.kind == s.kind && s.kind != Kind::Other && close && last.at == s.at && last.after == s.before && (live || (simple(last) && simple(&s))) {
                last.new = s.new;
                last.after = s.after;
                last.revs.1 = s.revs.1;
                last.when = s.when;
                return;
            }
        }
        self.undo.push(s);
        if self.undo.len() > MAX_STEPS && !self.whole {
            self.undo.remove(0);
        }
    }

    /// Body paragraphs `at..at + n` become `new`, and the selection goes to `sel`. The only way to change the text.
    pub fn replace(&mut self, at: usize, n: usize, new: Vec<Para>, sel: (Pos, Pos), kind: Kind) {
        self.replace_to(at, n, new, None, sel, kind);
    }

    /// [Self::replace], where `places` gives the place among the new paragraphs for each of the `n` old ones.
    fn replace_to(&mut self, at: usize, n: usize, mut new: Vec<Para>, places: Option<&[usize]>, sel: (Pos, Pos), kind: Kind) {
        if new.is_empty() && n == self.doc.paras.len() {
            new.push(Para::default());
        }
        let before = (self.anchor, self.head);
        let marks_before = (new.len() != n).then(|| self.marks());
        let old: Vec<Para> = self.doc.paras.splice(at..at + n, new.iter().cloned()).collect();
        let marks = marks_before.map(|m| {
            let last = self.doc.paras.len() - 1;
            let place = |p: Option<usize>| {
                p.map(|p| {
                    let known = p.checked_sub(at).and_then(|k| places?.get(k));
                    let q = if let Some(k) = known { at + k } else if p >= at + n { p - n + new.len() } else if p > at { p.min(at + new.len().max(1) - 1) } else { p };
                    q.min(last)
                })
            };
            let after = (m.0.iter().map(|p| place(*p)).collect(), m.1.iter().map(|p| place(*p)).collect());
            self.put_marks(&after);
            (m, after)
        });
        self.anchor = self.fit(sel.0);
        self.head = self.fit(sel.1);
        self.pending = None;
        let after = (self.anchor, self.head);
        self.push(Step { at, old, new, marks, rest: None, before, after, revs: (0, 0), kind, when: Instant::now() });
    }

    fn rest(&mut self) -> Doc {
        let ps = std::mem::take(&mut self.doc.paras);
        let d = self.doc.clone();
        self.doc.paras = ps;
        d
    }

    fn put_rest(&mut self, d: &Doc) {
        let ps = std::mem::take(&mut self.doc.paras);
        self.doc = d.clone();
        self.doc.paras = ps;
    }

    /// Changes what is not a paragraph: notes, comments, headers, page setup, styles.
    pub fn set_rest(&mut self, kind: Kind, f: impl FnOnce(&mut Doc)) {
        let old = self.rest();
        let ps = std::mem::take(&mut self.doc.paras);
        f(&mut self.doc);
        self.doc.paras = ps;
        let new = self.rest();
        if old == new {
            return;
        }
        let sel = (self.anchor, self.head);
        self.push(Step { at: 0, old: Vec::new(), new: Vec::new(), marks: None, rest: Some((Box::new(old), Box::new(new))), before: sel, after: sel, revs: (0, 0), kind, when: Instant::now() });
    }

    /// The steps that `f` makes become one step.
    pub fn as_one<T>(&mut self, f: impl FnOnce(&mut WordEdit) -> T) -> T {
        let n = self.undo.len();
        let before = (self.anchor, self.head);
        let rev = self.rev;
        // A step of its own at the start, so that nothing joins the step before.
        if let Some(s) = self.undo.last_mut() {
            s.kind = Kind::Other;
        }
        let whole = std::mem::replace(&mut self.whole, true);
        let out = f(self);
        self.whole = whole;
        if self.quiet || self.undo.len() <= n + 1 {
            return out;
        }
        // One step with every changed paragraph.
        let steps: Vec<Step> = self.undo.drain(n..).collect();
        let mut old_doc = std::mem::take(&mut self.doc.paras);
        let new_doc = old_doc.clone();
        let marks_after = self.marks();
        let mut old_rest = None;
        let mut marks_before = None;
        for s in steps.iter().rev() {
            if let Some((o, _)) = &s.rest {
                old_rest = Some(o.clone());
            }
            old_doc.splice(s.at..s.at + s.new.len(), s.old.iter().cloned());
            if let Some((m, _)) = &s.marks {
                marks_before = Some(m.clone());
            }
        }
        let head = old_doc.iter().zip(&new_doc).take_while(|(a, b)| a == b).count();
        let tail = old_doc[head..].iter().rev().zip(new_doc[head..].iter().rev()).take_while(|(a, b)| a == b).count();
        self.doc.paras = new_doc;
        let after = (self.anchor, self.head);
        let revs = (rev, self.rev);
        let when = Instant::now();
        let rest = old_rest.map(|o| (o, Box::new(self.rest())));
        self.undo.push(Step {
            at: head,
            old: old_doc[head..old_doc.len() - tail].to_vec(),
            new: self.doc.paras[head..self.doc.paras.len() - tail].to_vec(),
            // With `rest` the comments come back whole.
            marks: marks_before.filter(|_| rest.is_none()).map(|m| (m, marks_after)),
            rest,
            before,
            after,
            revs,
            kind: Kind::Other,
            when,
        });
        if self.undo.len() > MAX_STEPS && !self.whole {
            self.undo.remove(0);
        }
        out
    }

    /// A second editor with the same document and selection, without the steps of this one. It can work on another thread, and
    /// `one_step(|_| Some(twin))` takes over what it did.
    pub fn twin(&self) -> WordEdit {
        let mut e = WordEdit::new(self.doc.clone());
        (e.anchor, e.head, e.track, e.author, e.show_hidden) = (self.anchor, self.head, self.track, self.author.clone(), self.show_hidden);
        e
    }

    /// Lets `f` work with the document, and makes one step of all that it changes. None: the work is lost, and the document is as
    /// it was.
    pub fn one_step(&mut self, f: impl FnOnce(WordEdit) -> Option<WordEdit>) -> bool {
        let before = (self.anchor, self.head);
        let old = self.doc.clone();
        let mut e = WordEdit::new(std::mem::replace(&mut self.doc, Doc::new(Vec::new(), Default::default())));
        (e.anchor, e.head, e.track, e.author, e.show_hidden, e.quiet) = (before.0, before.1, self.track, self.author.clone(), self.show_hidden, true);
        let Some(e) = f(e) else {
            self.doc = old;
            return false;
        };
        self.doc = e.doc;
        self.track = e.track;
        self.anchor = self.fit(e.anchor);
        self.head = self.fit(e.head);
        self.pending = None;
        if self.doc == old {
            return true;
        }
        let head = old.paras.iter().zip(&self.doc.paras).take_while(|(a, b)| a == b).count();
        let tail = old.paras[head..].iter().rev().zip(self.doc.paras[head..].iter().rev()).take_while(|(a, b)| a == b).count();
        let (n, m) = (old.paras.len(), self.doc.paras.len());
        let mut rest = old;
        let gone = std::mem::take(&mut rest.paras);
        let new = self.doc.paras[head..m - tail].to_vec();
        let after = (self.anchor, self.head);
        let now = Box::new(self.rest());
        self.push(Step { at: head, old: gone[head..n - tail].to_vec(), new, marks: None, rest: Some((Box::new(rest), now)), before, after, revs: (0, 0), kind: Kind::Other, when: Instant::now() });
        true
    }

    pub fn undo(&mut self) -> bool {
        let Some(s) = self.undo.pop() else { return false };
        self.doc.paras.splice(s.at..s.at + s.new.len(), s.old.iter().cloned());
        if let Some((o, _)) = &s.rest {
            self.put_rest(o);
        }
        if let Some((m, _)) = &s.marks {
            self.put_marks(m);
        }
        self.rev = s.revs.0;
        self.pending = None;
        self.anchor = self.fit(s.before.0);
        self.head = self.fit(s.before.1);
        self.redo.push(s);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(s) = self.redo.pop() else { return false };
        self.doc.paras.splice(s.at..s.at + s.old.len(), s.new.iter().cloned());
        if let Some((_, n)) = &s.rest {
            self.put_rest(n);
        }
        if let Some((_, m)) = &s.marks {
            self.put_marks(m);
        }
        self.rev = s.revs.1;
        self.pending = None;
        self.anchor = self.fit(s.after.0);
        self.head = self.fit(s.after.1);
        self.undo.push(s);
        true
    }

    /// Paragraphs `lo..hi` of a story become `new`. Places in `sel` are places in the story after the change.
    fn put(&mut self, at: &Addr, lo: usize, hi: usize, mut new: Vec<Para>, sel: (Pos, Pos), kind: Kind) {
        // A paragraph that became two has its floating shapes once, at the first.
        let mut seen: Vec<std::sync::Arc<object::Object>> = Vec::new();
        for p in new.iter_mut().filter(|p| !p.objects.is_empty()) {
            p.objects.retain(|h| {
                let twice = h.shown == object::Shown::Not && seen.iter().any(|o| std::sync::Arc::ptr_eq(o, &h.object));
                seen.push(h.object.clone());
                !twice
            });
        }
        let Some((r, c)) = at.cell else {
            return self.replace(lo, hi - lo, new, sel, kind);
        };
        let mut p = self.doc.paras[at.para].clone();
        let Some(t) = &mut p.table else { return };
        let mut ps = cell_paras(t, r, c);
        ps.splice(lo..hi, new);
        set_cell(t, r, c, ps);
        self.replace(at.para, 1, vec![p], sel, kind);
    }

    // ---------------------------------------------------------------- text

    /// The format that the next letters get.
    pub fn typing_format(&self) -> Run {
        if let Some(p) = &self.pending {
            return p.clone();
        }
        let (a, b) = self.range();
        let Some(p) = self.para(&a.at) else { return Run::default() };
        let mut f = format_at(&p.runs, if a != b { a.off + 1 } else { a.off });
        // New letters after a content control are not in it.
        if a.off > 0 && a == b && f.control.is_some() {
            let next = split_runs(&p.runs, a.off).1.into_iter().next();
            if !next.is_some_and(|n| crate::doc::same_control(&n.control, &f.control)) {
                f.control = None;
            }
        }
        // New letters after a link, or after a note mark, are plain again.
        if a.off >= Self::len_of(&p) || !self.link_goes_on(&p, a.off) {
            f.link = None;
        }
        f.math = None;
        f.field = None;
        (f.object, f.art) = (None, None);
        // A text field of a form keeps what people write in it; new letters belong to other fields and bookmarks only inside.
        if f.code.as_ref().is_none_or(|c| c.name() != "FORMTEXT" || c.made.is_some()) {
            (f.code, f.marks) = self.between(a, b);
        }
        f.hidden &= self.show_hidden;
        if f.rev == 2 {
            f.rev = 0;
            f.by = None;
        }
        f
    }

    /// The field and the bookmarks that go on over a place, or over a selection.
    fn between(&self, a: Pos, b: Pos) -> (Option<std::sync::Arc<crate::doc::Code>>, Option<std::sync::Arc<Vec<String>>>) {
        let (l, m) = (self.story(&a.at), self.story(&b.at));
        let runs = |p: &Para| if p.is_block() { Vec::new() } else { p.runs.clone() };
        let before = l.get(Self::index(&a.at)).map(|p| split_runs(&runs(p), a.off).0).unwrap_or_default();
        let after = m.get(Self::index(&b.at)).map(|p| split_runs(&runs(p), b.off).1).unwrap_or_default();
        let has = |r: &&Run| !r.text.is_empty();
        let x = before.iter().rev().find(has).or_else(|| l[..Self::index(&a.at).min(l.len())].iter().rev().flat_map(|p| p.runs.iter().rev()).find(has));
        let y = after.iter().find(has).or_else(|| m.get(Self::index(&b.at) + 1..).unwrap_or_default().iter().flat_map(|p| &p.runs).find(has));
        let (Some(x), Some(y)) = (x, y) else { return (None, None) };
        let up = |c: &Option<std::sync::Arc<crate::doc::Code>>| std::iter::successors(c.clone(), |c| c.parent.clone());
        let code = up(&x.code).find(|c| c.made.is_none() && up(&y.code).any(|d| std::sync::Arc::ptr_eq(c, &d)));
        let marks = match (&x.marks, &y.marks) {
            (Some(m), Some(n)) => Some(m.iter().filter(|k| n.contains(k)).cloned().collect::<Vec<_>>()).filter(|l| !l.is_empty()).map(std::sync::Arc::new),
            _ => None,
        };
        (code, marks)
    }

    fn link_goes_on(&self, p: &Para, off: usize) -> bool {
        let (a, b) = split_runs(&p.runs, off);
        match (a.last(), b.first()) {
            (Some(x), Some(y)) => x.link.is_some() && x.link == y.link,
            _ => false,
        }
    }

    /// The author and the time for a change that is made now. Letters of one minute share it, so that they stay one run.
    fn mine(&self) -> Option<std::sync::Arc<RevBy>> {
        let now = crate::doc::docx::now_iso();
        let date = format!("{}:00Z", now.get(..16).unwrap_or(&now));
        Some(std::sync::Arc::new(RevBy { author: self.author.clone(), date }))
    }

    /// The marks of new text: its `rev` and `by`.
    pub fn tracked(&self) -> (i32, Option<std::sync::Arc<RevBy>>) {
        if self.track { (1, self.mine()) } else { (0, None) }
    }

    /// Takes a part out of runs. With change tracking the letters stay, marked as deleted.
    fn cut(&self, l: &[Run], from: usize, to: usize) -> (Vec<Run>, Vec<Run>, Vec<Run>) {
        let a = split_runs(l, from).0;
        let b = split_runs(l, to).1;
        let kept = if self.track { slice_runs(l, from, to).into_iter().filter(|r| r.rev != 1).map(|r| if r.rev == 2 { r } else { Run { rev: 2, by: self.mine(), ..r } }).collect() } else { Vec::new() };
        (a, kept, b)
    }

    /// Puts text in place of the selection. A line end starts a new paragraph.
    pub fn insert(&mut self, s: &str, kind: Kind) {
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        let mut f = self.typing_format();
        (f.rev, f.by) = self.tracked();
        let base = self.para(&self.range().0.at).unwrap_or_default();
        let mut ps: Vec<Para> = Vec::new();
        for (i, line) in s.split('\n').enumerate() {
            let line: String = line.chars().filter(|c| *c == '\t' || *c == '\u{b}' || !c.is_control()).map(|c| if c == '\u{b}' { '\n' } else { c }).collect();
            let runs = if line.is_empty() { Vec::new() } else { vec![Run { text: line, ..f.clone() }] };
            let mut p = if i == 0 || base.is_block() { Para::default() } else { next_like(&base) };
            (p.end_rev, p.end_by) = (0, None);
            p.runs = runs;
            ps.push(p);
        }
        self.insert_paras(ps, kind);
        if kind == Kind::Typing {
            // The format stays for the letters after this one.
            let mine = f.by.clone();
            let next = Run { rev: 0, by: None, ..f };
            if self.para(&self.head.at).is_some_and(|p| format_at(&p.runs, self.head.off).same_fmt(&Run { rev: i32::from(self.track), by: mine, ..next.clone() })) {
                self.pending = None;
            } else {
                self.pending = Some(next);
            }
        }
    }

    /// Puts paragraphs in place of the selection: the first one joins the text before, the last one the text after.
    pub fn insert_paras(&mut self, new: Vec<Para>, kind: Kind) {
        if new.is_empty() {
            return self.delete_selection();
        }
        if self.has_selection() {
            self.as_one(|e| {
                let end = e.range().1;
                let before: usize = e.new_letters(e.range());
                e.delete_selection();
                if e.track && end.at == e.head.at {
                    // New text goes after the text that it replaces.
                    e.head = e.fit(Pos::new(end.at, end.off - before));
                    e.anchor = e.head;
                }
                e.insert_paras(new, kind);
            });
            return;
        }
        let at = self.head;
        let i = Self::index(&at.at);
        let Some(p) = self.para(&at.at) else { return };
        // What goes in the middle of a field or a bookmark becomes a part of it.
        let mut new = new;
        let (code, marks) = self.between(at, at);
        if code.is_some() || marks.is_some() {
            for r in new.iter_mut().flat_map(|p| &mut p.runs) {
                r.code = r.code.take().or_else(|| code.clone());
                r.marks = r.marks.take().or_else(|| marks.clone());
            }
        }
        let single = new.len() == 1 && !new[0].is_block();
        if p.is_block() {
            // Next to a picture or a table: paragraphs of their own.
            let k = if at.off == 0 { i } else { i + 1 };
            let end = Self::addr(&at.at, k + new.len() - 1);
            let off = Self::len_of(&new[new.len() - 1]);
            let to = Pos::new(end, off);
            return self.put(&at.at, k, k, new, (to, to), if kind == Kind::Typing { Kind::Other } else { kind });
        }
        let (a, b) = split_runs(&p.runs, at.off);
        if single {
            let added: usize = new[0].runs.iter().map(|r| r.text.len()).sum();
            let mut q = p.clone();
            q.runs = runs::norm(a.into_iter().chain(new.into_iter().flat_map(|n| n.runs)).chain(b).collect());
            let to = Pos::new(at.at, at.off + added);
            return self.put(&at.at, i, i + 1, vec![q], (to, to), kind);
        }
        let mut out = new;
        let n = out.len();
        // The text before the caret keeps its own paragraph format.
        if !out[0].is_block() && !(a.is_empty() && p.style == PStyle::Body) {
            let runs = std::mem::take(&mut out[0].runs);
            out[0] = Para { runs, ..Para { page_break: p.page_break, col_break: p.col_break, ..p.clone() } };
            out[0].section_break = false;
        }
        let first_block = out[0].is_block();
        // The ends of the new paragraphs are new; the last one has the end that was there.
        for q in out.iter_mut().filter(|q| !q.is_block()) {
            (q.end_rev, q.end_by) = self.tracked();
        }
        let end_off;
        if first_block && !a.is_empty() {
            let (end_rev, end_by) = self.tracked();
            out.insert(0, Para { runs: a, section_break: false, end_rev, end_by, ..p.clone() });
        } else if !first_block {
            let own = std::mem::take(&mut out[0].runs);
            out[0].runs = runs::norm(a.into_iter().chain(own).collect());
        }
        let last = out.len() - 1;
        if out[last].is_block() {
            end_off = 0;
            let mut tail = Para { runs: b, page_break: false, col_break: false, drop_cap: false, ..p.clone() };
            if tail.runs.is_empty() && p.style.is_heading() {
                tail.style = PStyle::Body;
                tail.style_id = None;
            }
            out.push(tail);
        } else {
            end_off = Self::len_of(&out[last]);
            let own = std::mem::take(&mut out[last].runs);
            out[last].runs = runs::norm(own.into_iter().chain(b).collect());
            (out[last].section_break, out[last].section_page) = (p.section_break, p.section_page.clone());
            (out[last].end_rev, out[last].end_by) = (p.end_rev, p.end_by.clone());
        }
        debug_assert!(out.len() >= n);
        let to = Pos::new(Self::addr(&at.at, i + out.len() - 1), end_off);
        self.put(&at.at, i, i + 1, out, (to, to), Kind::Other);
    }

    pub fn delete_selection(&mut self) {
        self.delete_range(Kind::Other);
    }

    fn delete_range(&mut self, kind: Kind) {
        let (a, b) = self.range();
        if a == b {
            return;
        }
        let gone = self.notes_in(a, b);
        if !gone.is_empty() && !self.track {
            self.as_one(|e| {
                e.delete_plain(a, b, Kind::Other);
                for (end, k) in gone.into_iter().rev() {
                    e.drop_note(end, k);
                }
            });
            return;
        }
        self.delete_plain(a, b, kind);
    }

    fn delete_plain(&mut self, a: Pos, b: Pos, kind: Kind) {
        let story = self.story(&a.at).into_owned();
        let (i, k) = (Self::index(&a.at), Self::index(&b.at));
        let (Some(p), Some(q)) = (story.get(i), story.get(k)) else { return };
        // Whole objects at the ends go; a caret beside one leaves it.
        let keep_first = !p.is_block() || a.off > 0;
        let keep_last = !q.is_block() || b.off == 0;
        if i == k {
            if p.is_block() {
                let mut rest = Para::default();
                (rest.section_break, rest.section_page) = (p.section_break, p.section_page.clone());
                let to = Pos::new(a.at, 0);
                // The document, or a cell, always has one paragraph; between others the object just goes.
                let new = if story.len() == 1 { vec![rest] } else { Vec::new() };
                let gone = new.is_empty();
                self.put(&a.at, i, i + 1, new, (to, to), Kind::Other);
                if gone && i > 0 && i >= self.story(&a.at).len() {
                    let last = Self::addr(&a.at, i - 1);
                    let end = Pos::new(last, self.para(&last).map_or(0, |p| Self::len_of(&p)));
                    self.anchor = end;
                    self.head = end;
                }
                return;
            }
            let (x, kept, y) = self.cut(&p.runs, a.off, b.off);
            let mut n = p.clone();
            n.runs = runs::norm(x.into_iter().chain(kept).chain(y).collect());
            return self.put(&a.at, i, i + 1, vec![n], (a, a), kind);
        }
        let mut out: Vec<Para> = Vec::new();
        let to;
        if self.track {
            // The marked text stays in its own paragraphs, with their ends marked too; only objects and new text go.
            let mut gone = Vec::new();
            for (j, m) in story.iter().enumerate().take(k + 1).skip(i) {
                if m.is_block() {
                    if (j == i && keep_first) || (j == k && keep_last) {
                        out.push(m.clone());
                        gone.push(false);
                    }
                    continue;
                }
                let n = Self::len_of(m);
                let (x, kept, y) = self.cut(&m.runs, if j == i { a.off } else { 0 }, if j == k { b.off } else { n });
                let was_new = n > 0 && x.is_empty() && y.is_empty() && kept.is_empty();
                if was_new && j != k && j != i {
                    continue;
                }
                let mut n = Para { runs: runs::norm(x.into_iter().chain(kept).chain(y).collect()), ..m.clone() };
                gone.push(j != k && m.end_rev == 1);
                if j != k && m.end_rev == 0 {
                    (n.end_rev, n.end_by) = (2, self.mine());
                }
                out.push(n);
            }
            out = crate::doc::changes::join(out, &gone).0;
            to = a;
        } else {
            let head = if p.is_block() { None } else { Some(split_runs(&p.runs, a.off).0) };
            let tail = if q.is_block() { None } else { Some(split_runs(&q.runs, b.off).1) };
            match (head, tail) {
                (Some(x), Some(y)) => {
                    // An empty start takes the look of the text that comes up to it.
                    let look = if x.is_empty() && !y.is_empty() { Para { page_break: p.page_break, col_break: p.col_break, ..q.clone() } } else { p.clone() };
                    let mut one = Para {
                        runs: runs::norm(x.into_iter().chain(y).collect()),
                        section_break: q.section_break,
                        section_page: q.section_page.clone(),
                        end_rev: q.end_rev,
                        end_by: q.end_by.clone(),
                        objects: if i == k { p.objects.clone() } else { p.objects.iter().chain(&q.objects).cloned().collect() },
                        ..look
                    };
                    one.set_floats(p.floats().iter().chain(q.floats()).cloned().collect());
                    out.push(one);
                    to = a;
                }
                (Some(x), None) => {
                    out.push(Para { runs: x, ..p.clone() });
                    if keep_last {
                        out.push(q.clone());
                    }
                    to = a;
                }
                (None, y) => {
                    if keep_first {
                        out.push(p.clone());
                    }
                    let at = out.len();
                    if let Some(y) = y {
                        out.push(Para { runs: y, ..q.clone() });
                    } else if keep_last {
                        out.push(q.clone());
                    }
                    to = Pos::new(Self::addr(&a.at, i + at), 0);
                }
            }
        }
        if out.is_empty() && k + 1 - i == story.len() {
            out.push(Para::default());
        }
        self.put(&a.at, i, k + 1, out, (to, to), Kind::Other);
    }

    /// How many bytes of a selection in one paragraph are new since tracking started: a tracked delete takes these away.
    fn new_letters(&self, (a, b): (Pos, Pos)) -> usize {
        let Some(p) = self.para(&a.at).filter(|p| a.at == b.at && !p.is_block()) else { return 0 };
        slice_runs(&p.runs, a.off, b.off).iter().filter(|r| r.rev == 1).map(|r| r.text.len()).sum()
    }

    /// Backspace, or Delete with `forward`; `word` for the whole word.
    pub fn erase(&mut self, forward: bool, word: bool) {
        if self.has_selection() {
            return self.delete_selection();
        }
        let at = self.over_hidden(self.head, forward);
        let Some(p) = self.para(&at.at) else { return };
        let i = Self::index(&at.at);
        // Backspace at the start of an item takes its mark first, then its indent.
        if !forward && at.off == 0 && !p.is_block() {
            if matches!(p.style, PStyle::Bullet | PStyle::Number) {
                return if p.level > 0 { self.indent(false) } else { self.set_style(PStyle::Body, None) };
            }
            if p.indent > 0.0 || p.first_line > 0.0 {
                return self.format_paras(Kind::Other, |p| {
                    p.indent = 0.0;
                    p.first_line = 0.0;
                });
            }
            if p.page_break {
                return self.format_paras(Kind::Other, |p| (p.page_break, p.col_break) = (false, false));
            }
        }
        let to = self.step_in(at, forward, word);
        if to == at {
            return;
        }
        if !to.at.same_story(&at.at) {
            // An empty paragraph after a table goes; else only the caret moves.
            if p.runs.is_empty() && !p.is_block() && at.at.cell.is_none() && self.doc.paras.len() > 1 && !(forward && i == 0) {
                self.replace(i, 1, Vec::new(), (to, to), Kind::Other);
                return;
            }
            self.anchor = to;
            self.head = to;
            return;
        }
        let same = to.at == at.at;
        let story = self.story(&at.at);
        let other = &story[Self::index(&to.at)];
        // Beside a picture: select it first, so that nobody deletes one by mistake with a held key.
        if !same && other.is_block() {
            let k = Self::index(&to.at);
            let empty = p.runs.is_empty() && !p.is_block();
            drop(story);
            if empty {
                self.put(&at.at, i, i + 1, Vec::new(), (to, to), Kind::Other);
                self.head = self.fit(Pos::new(Self::addr(&at.at, if forward { i } else { k }), usize::from(!forward)));
                self.anchor = self.head;
                return;
            }
            self.anchor = Pos::new(Self::addr(&at.at, k), 0);
            self.head = Pos::new(Self::addr(&at.at, k), 1);
            return;
        }
        drop(story);
        // Letters, or the end of a paragraph, that are already marked as deleted: only step over them.
        if self.track {
            let marked = if same {
                let (a, b) = if forward { (at.off, to.off) } else { (to.off, at.off) };
                slice_runs(&p.runs, a, b).iter().all(|r| r.rev == 2)
            } else {
                let first = if forward { at } else { to };
                (forward || to.off == Self::len_of(&self.para(&to.at).unwrap_or_default())) && self.para(&first.at).is_some_and(|q| q.end_rev == 2)
            };
            if marked {
                self.anchor = to;
                self.head = to;
                return;
            }
        }
        self.anchor = if forward { at } else { to };
        self.head = if forward { to } else { at };
        let (a, b) = self.range();
        if p.is_block() {
            return self.delete_plain(a, b, Kind::Other);
        }
        let back = at;
        self.head = back;
        self.anchor = back;
        // `delete_range` reads the selection; the step must remember the caret alone.
        let gone = self.notes_in(a, b);
        if gone.is_empty() || self.track {
            self.delete_plain(a, b, if same { Kind::Deleting } else { Kind::Other });
        } else {
            self.as_one(|e| {
                e.delete_plain(a, b, Kind::Other);
                for (end, k) in gone.into_iter().rev() {
                    e.drop_note(end, k);
                }
            });
        }
        if self.track && forward && (same || self.para(&a.at).is_some_and(|q| q.end_rev == 2)) {
            self.anchor = b;
            self.head = self.anchor;
            if let Some(s) = self.undo.last_mut() {
                s.after = (self.anchor, self.head);
            }
        }
    }

    /// Enter: a new paragraph.
    pub fn enter(&mut self) {
        if self.has_selection() {
            self.as_one(|e| {
                e.delete_selection();
                e.enter();
            });
            return;
        }
        let at = self.head;
        let Some(p) = self.para(&at.at) else { return };
        let i = Self::index(&at.at);
        if p.is_block() {
            let k = if at.off == 0 { i } else { i + 1 };
            let to = Pos::new(Self::addr(&at.at, k), 0);
            return self.put(&at.at, k, k, vec![Para::default()], (to, to), Kind::Other);
        }
        let item = matches!(p.style, PStyle::Bullet | PStyle::Number);
        if item && p.runs.is_empty() {
            // An empty item ends the list.
            return if p.level > 0 { self.indent(false) } else { self.set_style(PStyle::Body, None) };
        }
        let (a, b) = split_runs(&p.runs, at.off);
        let mut next = next_like(&p);
        if b.is_empty() && (p.style.is_heading() || matches!(p.style, PStyle::Title | PStyle::Subtitle)) {
            next = Para { align: 0, ..Para::default() };
        }
        let keep = self.typing_format();
        if at.off == 0 && !p.runs.is_empty() {
            // At the start: an empty paragraph over the text, which keeps everything.
            let (end_rev, end_by) = self.tracked();
            let mut over = Para { runs: Vec::new(), section_break: false, end_rev, end_by, ..p.clone() };
            over.set_floats(Vec::new());
            if p.style.is_heading() {
                over.style = PStyle::Body;
                over.style_id = None;
            }
            let mut p = p;
            (p.page_break, p.col_break) = (false, false);
            p.start = 0;
            let to = Pos::new(Self::addr(&at.at, i + 1), 0);
            return self.put(&at.at, i, i + 1, vec![over, p], (to, to), Kind::Other);
        }
        (next.section_break, next.section_page) = (p.section_break, p.section_page.clone());
        (next.end_rev, next.end_by) = (p.end_rev, p.end_by.clone());
        let plain = b.is_empty();
        next.runs = b;
        let (end_rev, end_by) = self.tracked();
        let first = Para { runs: a, section_break: false, end_rev, end_by, ..p };
        let same_look = next.style == first.style && next.style_id == first.style_id;
        let to = Pos::new(Self::addr(&at.at, i + 1), 0);
        self.put(&at.at, i, i + 1, vec![first, next], (to, to), Kind::Other);
        // Bold, a colour and so on go on in the next line.
        if plain && same_look && !keep.same_fmt(&Run::default()) {
            self.pending = Some(Run { link: None, va: 0, rev: 0, by: None, ..keep });
        }
    }

    /// Shift+Enter: a new line in the same paragraph.
    pub fn line_break(&mut self) {
        self.insert("\u{b}", Kind::Other);
    }

    /// "- " and "1. " at the start of a paragraph make a list. Call after a typed space.
    pub fn auto_list(&mut self) -> bool {
        let at = self.head;
        if self.has_selection() || self.track {
            return false;
        }
        let Some(p) = self.para(&at.at).filter(|p| p.style == PStyle::Body && !p.is_block()) else { return false };
        let t = p.text();
        let Some(mark) = t.get(..at.off) else { return false };
        let (style, start) = match mark {
            "- " | "* " | "• " => (PStyle::Bullet, 0),
            m => match m.strip_suffix(". ").or(m.strip_suffix(") ")).and_then(|n| n.parse::<i32>().ok()) {
                Some(n) if (1..=99).contains(&n) => (PStyle::Number, n),
                _ => return false,
            },
        };
        let i = Self::index(&at.at);
        let before_is_list = i > 0 && self.story(&at.at).get(i - 1).is_some_and(|q| q.style == PStyle::Number);
        let mut n = p.clone();
        n.runs = split_runs(&p.runs, at.off).1;
        n.style = style;
        n.style_id = None;
        n.start = if style == PStyle::Number && !(before_is_list && start > 1) { start } else { 0 };
        let to = Pos::new(at.at, 0);
        self.put(&at.at, i, i + 1, vec![n], (to, to), Kind::Other);
        true
    }

    // ---------------------------------------------------------------- formats

    /// Every paragraph that the selection touches, with the part of its text that is selected.
    fn touched(&self) -> Vec<(usize, usize, usize)> {
        let (a, b) = self.range();
        let story = self.story(&a.at);
        let (i, k) = (Self::index(&a.at), Self::index(&b.at));
        (i..=k.min(story.len().saturating_sub(1)))
            .map(|j| {
                let n = Self::len_of(&story[j]);
                (j, if j == i { a.off.min(n) } else { 0 }, if j == k { b.off.min(n) } else { n })
            })
            .collect()
    }

    /// The runs of the selection.
    pub fn selected_runs(&self) -> Vec<Run> {
        let (a, _) = self.range();
        let story = self.story(&a.at);
        let mut out = Vec::new();
        for (j, x, y) in self.touched() {
            let p = &story[j];
            if let Some(t) = &p.table {
                for (r, row) in t.rows.iter().enumerate() {
                    for c in 0..row.len() {
                        out.extend(cell_paras(t, r, c).into_iter().flat_map(|p| p.runs));
                    }
                }
            } else if !p.is_block() {
                out.extend(slice_runs(&p.runs, x, y));
            }
        }
        out
    }

    /// Whether all of the selection (or the next letters) has a format.
    pub fn all(&self, f: impl Fn(&Run) -> bool) -> bool {
        if !self.has_selection() {
            return f(&self.typing_format());
        }
        let l = self.selected_runs();
        !l.is_empty() && l.iter().all(f)
    }

    /// Changes the letters of the selection, or the format of the next letters.
    pub fn format(&mut self, kind: Kind, f: impl Fn(&mut Run)) {
        if !self.has_selection() {
            let mut p = self.typing_format();
            f(&mut p);
            self.pending = Some(p);
            return;
        }
        let (a, _) = self.range();
        let story = self.story(&a.at).into_owned();
        let parts = self.touched();
        let new: Vec<Para> = parts
            .iter()
            .map(|(j, x, y)| {
                let mut p = story[*j].clone();
                if let Some(t) = &mut p.table {
                    each_cell(t, |ps| ps.iter_mut().filter(|p| !p.is_block()).for_each(|p| p.runs.iter_mut().for_each(&f)));
                } else if !p.is_block() {
                    let (h, rest) = split_runs(&p.runs, *x);
                    let (mut m, t) = split_runs(&rest, y - x);
                    m.iter_mut().for_each(&f);
                    p.runs = runs::norm(h.into_iter().chain(m).chain(t).collect());
                }
                p
            })
            .collect();
        let (lo, hi) = (parts[0].0, parts[parts.len() - 1].0 + 1);
        if new[..] == story[lo..hi] {
            return;
        }
        let sel = (self.anchor, self.head);
        self.put(&a.at, lo, hi, new, sel, kind);
    }

    /// Bold and the like: off when all of the selection has it, else on.
    pub fn toggle(&mut self, get: impl Fn(&Run) -> bool, set: impl Fn(&mut Run, bool)) {
        let on = !self.all(get);
        self.format(Kind::Other, |r| set(r, on));
    }

    /// Changes the paragraphs of the selection.
    pub fn format_paras(&mut self, kind: Kind, f: impl Fn(&mut Para)) {
        let (a, _) = self.range();
        let story = self.story(&a.at).into_owned();
        let parts = self.touched();
        let (lo, hi) = (parts[0].0, parts[parts.len() - 1].0 + 1);
        let mut new = story[lo..hi].to_vec();
        for p in &mut new {
            match &mut p.table {
                Some(t) if a != self.range().1 => each_cell(t, |ps| ps.iter_mut().for_each(&f)),
                _ => f(p),
            }
        }
        if new[..] == story[lo..hi] {
            return;
        }
        let sel = (self.anchor, self.head);
        let pending = self.pending.clone();
        self.put(&a.at, lo, hi, new, sel, kind);
        self.pending = pending;
    }

    /// Whether the lines of the paragraph at the cursor start at the right.
    pub fn is_right_to_left(&self) -> bool {
        let p = self.para(&self.range().0.at).unwrap_or_default();
        geo::from_right(&p, &self.doc.looks.of(&p), self.doc.looks.told_sides)
    }

    /// The side on which the paragraph at the cursor stands: 0 left, 1 centre, 2 right, 3 both. The model counts from the side
    /// where the lines start.
    pub fn side(&self) -> i32 {
        let a = self.para(&self.range().0.at).unwrap_or_default().align.clamp(0, 3);
        if a % 2 == 0 && self.is_right_to_left() { 2 - a } else { a }
    }

    /// Puts the paragraphs of the selection on a side, as [`Self::side`] counts them.
    pub fn set_side(&mut self, side: i32) {
        let looks = self.doc.looks.clone();
        self.format_paras(Kind::Other, |p| p.align = if side % 2 == 0 && geo::from_right(p, &looks.of(p), looks.told_sides) { 2 - side } else { side });
    }

    /// The lines of the paragraphs of the selection start at the right, or at the left. Text at the start of its lines goes to
    /// the other side with them.
    pub fn set_right_to_left(&mut self, on: bool) {
        self.format_paras(Kind::Other, |p| {
            let mut g = p.geo.as_deref().cloned().unwrap_or_default();
            g.rtl = Some(on);
            p.geo = g.packed();
        });
    }

    pub fn set_style(&mut self, s: PStyle, id: Option<&str>) {
        let looks = self.doc.looks.clone();
        self.format_paras(Kind::Other, |p| {
            if p.is_block() {
                return;
            }
            let old = looks.of(p).align.max(0);
            let list = matches!(s, PStyle::Bullet | PStyle::Number);
            if !list {
                p.level = 0;
                p.start = 0;
            }
            if s != p.style || !list {
                // Its place came from the style or the list that it had in the file.
                let floats = p.floats().to_vec();
                p.geo = None;
                p.set_floats(floats);
            }
            p.style = s;
            p.style_id = id.map(Into::into);
            // The side of the old style goes with it; a side that a person picked stays.
            if p.align == old {
                p.align = looks.of(p).align.max(0);
            }
            // A style sets its own look; sizes and colours that were set by hand on the whole paragraph go.
            if !list {
                p.before = None;
                p.after = None;
                p.line = None;
                p.first_line = 0.0;
                p.indent = 0.0;
                if s != PStyle::Body {
                    for r in &mut p.runs {
                        r.size = 0.0;
                        r.color = 0;
                        r.font = None;
                    }
                }
            }
        });
    }

    /// A list on the selection, or off when all of it is that list already.
    pub fn toggle_list(&mut self, s: PStyle) {
        let (a, _) = self.range();
        let story = self.story(&a.at);
        let on = self.touched().iter().map(|t| &story[t.0]).filter(|p| !p.is_block()).all(|p| p.style == s);
        drop(story);
        self.set_style(if on { PStyle::Body } else { s }, None);
    }

    /// Tab and Shift+Tab: the level of a list item, or the indent of a paragraph.
    pub fn indent(&mut self, more: bool) {
        self.format_paras(Kind::Other, |p| {
            if matches!(p.style, PStyle::Bullet | PStyle::Number) {
                p.level = (p.level + if more { 1 } else { -1 }).clamp(0, 8);
            } else if !p.is_block() {
                p.indent = (p.indent + if more { 36.0 } else { -36.0 }).clamp(0.0, 360.0);
            }
        });
    }

    /// Takes every format off the selected letters.
    pub fn clear_format(&mut self) {
        self.format(Kind::Other, |r| {
            let r0 = std::mem::take(r);
            // Its format goes. What the text is (a link, a field, an equation) stays.
            let Run { text, rev, by, link, math, field, control, object, code, marks, .. } = r0;
            *r = Run { text, rev, by, link, math, field, control, object, code, marks, ..Run::default() };
        });
    }

    /// Sentence, lower, UPPER, Title and tOGGLE case, by the core's numbers.
    pub fn change_case(&mut self, mode: i32) {
        use crate::core_more::{text_case_change, utf16_len};
        if !self.has_selection() {
            let t = self.text_at(&self.head.at);
            let (a, b) = text::word_at(&t, self.head.off);
            if a == b {
                return;
            }
            let (x, y) = (self.anchor, self.head);
            let at = self.head.at;
            self.anchor = Pos::new(at, a);
            self.head = Pos::new(at, b);
            self.change_case(mode);
            self.anchor = self.fit(x);
            self.head = self.fit(y);
            return;
        }
        let (a, _) = self.range();
        let story = self.story(&a.at).into_owned();
        let parts = self.touched();
        let new: Vec<Para> = parts
            .iter()
            .map(|(j, x, y)| {
                let mut p = story[*j].clone();
                if !p.is_block() {
                    let t = p.text();
                    p.runs = text_case_change(&p.runs, utf16_len(&t[..*x]), utf16_len(&t[..*y]), mode);
                }
                p
            })
            .collect();
        let sel = (self.anchor, self.head);
        self.put(&a.at, parts[0].0, parts[parts.len() - 1].0 + 1, new, sel, Kind::Other);
    }

    // ---------------------------------------------------------------- copy

    /// The selection as paragraphs.
    pub fn copy(&self) -> Vec<Para> {
        let (a, b) = self.range();
        if a == b {
            return Vec::new();
        }
        let story = self.story(&a.at);
        self.touched()
            .into_iter()
            .filter(|(j, x, y)| !story[*j].is_block() || x < y)
            .map(|(j, x, y)| {
                let mut p = story[j].clone();
                if !p.is_block() {
                    p.runs = runs::resolve(&slice_runs(&p.runs, x, y), true);
                }
                // A bookmark is one place, and its text stays there.
                p.runs.iter_mut().for_each(|r| r.marks = None);
                p.section_break = false;
                (p.end_rev, p.end_by) = (0, None);
                p
            })
            .collect()
    }

    // ---------------------------------------------------------------- notes, comments, objects

    /// Notes with their mark between two places: (endnote, number).
    fn notes_in(&self, a: Pos, b: Pos) -> Vec<(bool, usize)> {
        let (f, e) = (self.doc.footnotes.len(), self.doc.endnotes.len());
        if f + e == 0 || a == b {
            return Vec::new();
        }
        let mut out = Vec::new();
        let story = self.story(&a.at);
        let (i, k) = (Self::index(&a.at), Self::index(&b.at));
        for j in i..=k.min(story.len() - 1) {
            let p = &story[j];
            if p.is_block() {
                continue;
            }
            let n = Self::len_of(p);
            let (x, y) = (if j == i { a.off } else { 0 }, if j == k { b.off.min(n) } else { n });
            let mut at = 0;
            for (piece, r) in endnotes::split_all(&p.text(), f, e) {
                let (s, t) = (at, at + piece.len());
                at = t;
                let hit = s < y && t > x;
                match r {
                    endnotes::NoteRef::Foot(n) if hit => out.push((false, n)),
                    endnotes::NoteRef::End(n) if hit => out.push((true, n)),
                    _ => {}
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Removes a note: its text, its mark, and the numbers of the notes after it move.
    fn drop_note(&mut self, end: bool, k: usize) {
        let count = if end { self.doc.endnotes.len() } else { self.doc.footnotes.len() };
        if k == 0 || k > count {
            return;
        }
        let fix = |t: &str| {
            if end {
                return endnotes::remove_mark(t, count, k);
            }
            notes::split(t, count).into_iter().map(|(s, n)| if n == k { String::new() } else if n > k { notes::sup(n - 1) } else { s }).collect()
        };
        self.renumber(fix);
        self.set_rest(Kind::Other, |d| {
            let l = if end { &mut d.endnotes } else { &mut d.footnotes };
            l.remove(k - 1);
        });
    }

    fn renumber(&mut self, fix: impl Fn(&str) -> String) {
        let mark = |t: &str| t.chars().any(|c| notes::is_sup(c) || endnotes::is_mark_char(c));
        let change = |ps: &mut [Para]| {
            for r in ps.iter_mut().flat_map(|p| p.runs.iter_mut()).filter(|r| mark(&r.text)) {
                r.text = notes::tidy(&fix(&r.text));
            }
        };
        let mut new = self.doc.paras.clone();
        change(&mut new);
        for t in new.iter_mut().filter_map(|p| p.table.as_mut()) {
            if t.rows.iter().flatten().any(|s| mark(s)) {
                each_cell(t, |ps| change(ps));
            }
        }
        for p in &mut new {
            p.runs.retain(|r| !r.text.is_empty());
        }
        let Some(lo) = new.iter().zip(&self.doc.paras).position(|(a, b)| a != b) else { return };
        let hi = new.iter().zip(&self.doc.paras).rposition(|(a, b)| a != b).unwrap_or(lo) + 1;
        let sel = (self.anchor, self.head);
        self.replace(lo, hi - lo, new[lo..hi].to_vec(), sel, Kind::Other);
    }

    /// "Update fields": the dates, pages, references, numbers of figures and calculations are new. Gives how many changed.
    pub fn update_fields(&mut self, facts: &fields::Facts) -> usize {
        self.update_some_fields(facts, &fields::Which::All)
    }

    pub fn update_some_fields(&mut self, facts: &fields::Facts, which: &fields::Which) -> usize {
        let (new, n) = fields::update(&self.doc, facts, which);
        let changed = |(a, b): (&Para, &Para)| a != b;
        let Some(lo) = new.iter().zip(&self.doc.paras).position(changed) else { return 0 };
        let hi = new.iter().zip(&self.doc.paras).rposition(changed).unwrap_or(lo) + 1;
        let sel = (self.anchor, self.head);
        self.replace(lo, hi - lo, new[lo..hi].to_vec(), sel, Kind::Other);
        n.len()
    }

    /// The dates of today in a file that opens now. It is no change of the document: there is nothing to undo or to save.
    pub fn update_dates(&mut self, facts: &fields::Facts) -> usize {
        if self.can_undo() || !fields::any_date(&self.doc.paras) {
            return 0;
        }
        let (new, n) = fields::update(&self.doc, facts, &fields::Which::Dates);
        self.doc.paras = new;
        n.len()
    }

    /// A footnote or endnote at the caret.
    pub fn add_note(&mut self, end: bool, text: &str) {
        let at = self.range().1;
        self.as_one(|e| {
            e.anchor = at;
            e.head = at;
            // The number: one more than the notes before this place.
            let all = if end { e.doc.endnotes.len() } else { e.doc.footnotes.len() };
            let before = e.notes_before(at, end);
            let k = before + 1;
            let fix = |t: &str| -> String {
                if end {
                    let split = endnotes::split(t, all);
                    return split.into_iter().map(|(s, n)| if n >= k { endnotes::sup(n + 1) } else { s }).collect();
                }
                notes::split(t, all).into_iter().map(|(s, n)| if n >= k { notes::sup(n + 1) } else { s }).collect()
            };
            if k <= all {
                e.renumber(fix);
            }
            let text = text.to_string();
            e.set_rest(Kind::Other, |d| (if end { &mut d.endnotes } else { &mut d.footnotes }).insert(k - 1, text));
            let track = std::mem::replace(&mut e.track, false);
            let mut f = e.typing_format();
            f.link = None;
            f.va = 0;
            f.text = if end { endnotes::sup(k) } else { notes::sup(k) };
            // Beside the mark of another note the two stay apart.
            let near = e.story(&at.at).get(Self::index(&at.at)).map(|p| p.text()).unwrap_or_default();
            let (before, after) = near.split_at_checked(at.off).unwrap_or_default();
            let mark = notes::beside(before.chars().last(), std::mem::take(&mut f.text));
            f.text = match after.chars().next() {
                Some(c) => {
                    let next = notes::beside(mark.chars().last(), c.to_string());
                    format!("{mark}{}", &next[..next.len() - c.len_utf8()])
                }
                None => mark,
            };
            e.insert_paras(vec![Para::new(PStyle::Body, vec![f])], Kind::Other);
            e.track = track;
        });
    }

    /// The highest note number before a place (a mark that was typed twice counts once).
    fn notes_before(&self, at: Pos, end: bool) -> usize {
        let (f, e) = (self.doc.footnotes.len(), self.doc.endnotes.len());
        let top = |t: &str| {
            endnotes::split_all(t, f, e)
                .iter()
                .map(|(_, r)| match (r, end) {
                    (endnotes::NoteRef::Foot(n), false) | (endnotes::NoteRef::End(n), true) => *n,
                    _ => 0,
                })
                .max()
                .unwrap_or(0)
        };
        let mut n = 0;
        for (i, p) in self.doc.paras.iter().enumerate().take(at.at.para + 1) {
            if let Some(t) = &p.table {
                for (r, row) in t.rows.iter().enumerate() {
                    for (c, s) in row.iter().enumerate() {
                        if i < at.at.para || at.at.cell.is_some_and(|x| (r, c) < x) {
                            n = n.max(top(s));
                        }
                    }
                }
            } else if i < at.at.para {
                n = n.max(top(&p.text()));
            }
        }
        let story = self.story(&at.at);
        let i = Self::index(&at.at);
        if at.at.cell.is_some() {
            n = story[..i].iter().map(|p| top(&p.text())).fold(n, usize::max);
        }
        n.max(story.get(i).filter(|p| !p.is_block()).map_or(0, |p| top(&p.text()[..at.off])))
    }

    pub fn set_note(&mut self, end: bool, k: usize, text: &str) {
        self.set_rest(Kind::Live(900 + k as u32), |d| {
            if let Some(n) = (if end { &mut d.endnotes } else { &mut d.footnotes }).get_mut(k - 1) {
                *n = text.into();
            }
        });
    }

    pub fn remove_note(&mut self, end: bool, k: usize) {
        self.as_one(|e| e.drop_note(end, k));
    }

    pub fn add_comment(&mut self, text: &str, author: &str, date: &str, parent: Option<usize>) {
        let (a, b) = self.range();
        let quote: String = self.copy().iter().map(Para::text).collect::<Vec<_>>().join(" ").chars().take(120).collect();
        let _ = b;
        let c = Comment {
            author: author.into(),
            date: date.into(),
            text: text.into(),
            para: parent.and_then(|p| self.doc.comments.get(p)?.para).or(Some(a.at.para)),
            quote: if parent.is_some() { String::new() } else { quote },
            parent,
            ..Default::default()
        };
        self.set_rest(Kind::Other, |d| d.comments.push(c));
    }

    pub fn delete_comment(&mut self, k: usize) {
        self.set_rest(Kind::Other, |d| {
            let parents: Vec<Option<usize>> = d.comments.iter().map(|c| c.parent).collect();
            let kept = crate::doc::threads::delete(&parents, k);
            let map: Vec<Option<usize>> = (0..d.comments.len()).scan(0, |n, i| Some(if kept.contains(&i) { *n += 1; Some(*n - 1) } else { None })).collect();
            let old = std::mem::take(&mut d.comments);
            for (i, mut c) in old.into_iter().enumerate() {
                if map[i].is_some() {
                    c.parent = c.parent.and_then(|p| map.get(p).copied().flatten());
                    d.comments.push(c);
                }
            }
        });
    }

    pub fn add_bookmark(&mut self, name: &str) {
        let b = Bookmark { name: crate::core_more::bookmark_clean(name), para: Some(self.range().0.at.para) };
        if !b.name.is_empty() {
            self.set_rest(Kind::Other, |d| {
                d.bookmarks.retain(|o| o.name != b.name);
                d.bookmarks.push(b);
            });
        }
    }

    pub fn insert_image(&mut self, im: Image) {
        self.insert_block(Para { image: Some(im), ..Para::default() });
    }

    pub fn insert_table(&mut self, rows: usize, cols: usize) {
        let mut t = Table::new(vec![vec![String::new(); cols.max(1)]; rows.max(1)], true, None);
        t.cell_pad = 5.0;
        self.insert_block(Para { table: Some(t), ..Para::default() });
        // The caret goes into the first cell.
        if let Some(k) = (0..=self.head.at.para).rev().find(|k| self.doc.paras[*k].table.is_some()) {
            self.anchor = Pos::new(Addr::cell(k, 0, 0, 0), 0);
            self.head = self.anchor;
        }
    }

    pub fn insert_text_box(&mut self, text: &str) {
        self.insert_block(Para { text_box: Some(TextBox { text: text.into(), shape: 0, fill: 0 }), ..Para::default() });
    }

    fn insert_block(&mut self, p: Para) {
        // Tables inside cells cannot be edited yet, so a table goes after the table.
        if p.table.is_some() && self.head.at.cell.is_some() {
            let k = self.head.at.para + 1;
            let to = Pos::new(Addr::body(k), 1);
            let mut new = vec![p];
            if self.doc.paras.get(k).is_none_or(|q| q.is_block()) {
                new.push(Para::default());
            }
            // Two tables side by side would become one in the file.
            new.insert(0, Para::default());
            return self.replace(k, 0, new, (Pos::new(Addr::body(k + 1), 1), to), Kind::Other);
        }
        self.insert_paras(vec![p], Kind::Other);
        // There is always a line to write on after the object.
        if self.head.at.cell.is_none() && self.head.at.para + 1 == self.doc.paras.len() && self.doc.paras[self.head.at.para].is_block() {
            let k = self.doc.paras.len();
            let to = Pos::new(Addr::body(k), 0);
            self.replace(k, 0, vec![Para::default()], (to, to), Kind::Other);
        }
    }

    pub fn page_break(&mut self) {
        self.as_one(|e| {
            let p = e.para(&e.head.at).unwrap_or_default();
            if e.head.off > 0 || p.runs.is_empty() || e.has_selection() {
                e.enter();
            }
            e.format_paras(Kind::Other, |p| (p.page_break, p.col_break) = (true, false));
        });
    }

    /// Changes one body paragraph (a picture's width, a text box's words, a table).
    pub fn change_para(&mut self, i: usize, kind: Kind, f: impl FnOnce(&mut Para)) {
        let Some(old) = self.doc.paras.get(i) else { return };
        let mut p = old.clone();
        f(&mut p);
        if p != *old {
            let sel = (self.anchor, self.head);
            self.replace(i, 1, vec![p], sel, kind);
        }
    }

    // ---------------------------------------------------------------- tables

    /// The table that the caret is in: (body paragraph, row, column).
    pub fn cell(&self) -> Option<(usize, usize, usize)> {
        self.head.at.cell.map(|(r, c)| (self.head.at.para, r, c))
    }

    /// The rows and columns that the selection touches.
    pub fn cells(&self) -> Option<(usize, usize, usize, usize, usize)> {
        let (p, r, c) = self.cell()?;
        match self.anchor.at.cell {
            Some((r2, c2)) if self.anchor.at.para == p => Some((p, r.min(r2), c.min(c2), r.max(r2), c.max(c2))),
            _ => Some((p, r, c, r, c)),
        }
    }

    pub fn insert_row(&mut self, below: bool) {
        let Some((p, r1, _, r2, _)) = self.cells() else { return };
        let at = if below { r2 + 1 } else { r1 };
        let cols = self.doc.paras[p].table.as_ref().map_or(1, Table::col_count);
        self.change_para(p, Kind::Other, |p| {
            if let Some(t) = &mut p.table {
                t.rows.insert(at.min(t.rows.len()), vec![String::new(); cols]);
                shift(t, true, at as u32, 1);
            }
        });
        self.go_cell(p, at, 0);
    }

    pub fn insert_col(&mut self, after: bool) {
        let Some((p, r, c1, _, c2)) = self.cells() else { return };
        let at = if after { c2 + 1 } else { c1 };
        self.change_para(p, Kind::Other, |p| {
            if let Some(t) = &mut p.table {
                let cols = t.col_count();
                t.widths = crate::core_more::table_col_width_insert(&t.widths, at as i32, cols as i32).unwrap_or_default();
                for row in &mut t.rows {
                    row.resize(cols, String::new());
                    row.insert(at.min(cols), String::new());
                }
                shift(t, false, at as u32, 1);
            }
        });
        self.go_cell(p, r, at);
    }

    pub fn delete_rows(&mut self) {
        let Some((p, r1, c, r2, _)) = self.cells() else { return };
        if self.doc.paras[p].table.as_ref().is_some_and(|t| r2 + 1 - r1 >= t.rows.len()) {
            return self.delete_table();
        }
        self.anchor = self.head;
        self.change_para(p, Kind::Other, |p| {
            if let Some(t) = &mut p.table {
                for r in (r1..=r2).rev() {
                    t.rows.remove(r);
                    shift(t, true, r as u32, -1);
                }
            }
        });
        self.go_cell(p, r1, c);
    }

    pub fn delete_cols(&mut self) {
        let Some((p, r, c1, _, c2)) = self.cells() else { return };
        if self.doc.paras[p].table.as_ref().is_some_and(|t| c2 + 1 - c1 >= t.col_count()) {
            return self.delete_table();
        }
        self.anchor = self.head;
        self.change_para(p, Kind::Other, |p| {
            if let Some(t) = &mut p.table {
                for c in (c1..=c2).rev() {
                    for row in t.rows.iter_mut().filter(|row| c < row.len()) {
                        row.remove(c);
                    }
                    if c < t.widths.len() {
                        t.widths.remove(c);
                    }
                    shift(t, false, c as u32, -1);
                }
            }
        });
        self.go_cell(p, r, c1);
    }

    pub fn delete_table(&mut self) {
        let Some((p, ..)) = self.cell() else { return };
        let to = Pos::new(Addr::body(p), 0);
        // The text around it keeps a line where the table was.
        self.replace(p, 1, vec![Para::default()], (to, to), Kind::Other);
    }

    pub fn go_cell(&mut self, p: usize, r: usize, c: usize) {
        let (r, c) = self.doc.paras[p].table.as_ref().map_or((r, c), |t| owner(t, r.min(t.rows.len().saturating_sub(1)), c.min(t.col_count().saturating_sub(1))));
        self.head = self.fit(Pos::new(Addr::cell(p, r, c, 0), 0));
        self.anchor = self.head;
        self.pending = None;
    }

    /// Tab in a table: the next cell; after the last one, a new row.
    pub fn tab(&mut self, forward: bool) {
        let Some((p, r, c)) = self.cell() else { return };
        let Some(t) = &self.doc.paras[p].table else { return };
        match Self::next_cell(t, r, c, forward) {
            Some((r, c)) => {
                let ps = cell_paras(t, r, c);
                let sub = ps.len() - 1;
                self.anchor = Pos::new(Addr::cell(p, r, c, 0), 0);
                self.head = Pos::new(Addr::cell(p, r, c, sub), Self::len_of(&ps[sub]));
                self.pending = None;
            }
            None if forward => {
                self.anchor = self.head;
                self.insert_row(true);
            }
            None => {}
        }
    }

    pub fn merge_cells(&mut self) {
        let Some((p, r1, c1, r2, c2)) = self.cells() else { return };
        if (r1, c1) == (r2, c2) {
            return;
        }
        self.change_para(p, Kind::Other, |p| {
            let Some(t) = &mut p.table else { return };
            let mut all: Vec<Para> = Vec::new();
            for r in r1..=r2 {
                for c in c1..=c2 {
                    if owner(t, r, c) == (r, c) {
                        all.extend(cell_paras(t, r, c).into_iter().filter(|p| p.is_block() || !p.runs.is_empty()));
                    }
                    if (r, c) != (r1, c1) {
                        set_cell(t, r, c, vec![Para::default()]);
                    }
                }
            }
            if all.is_empty() {
                all.push(Para::default());
            }
            set_cell(t, r1, c1, all);
            t.spans.retain(|((r, c), _)| !((r1..=r2).contains(&(*r as usize)) && (c1..=c2).contains(&(*c as usize))));
            t.spans.push(((r1 as u32, c1 as u32), ((r2 - r1 + 1) as u32, (c2 - c1 + 1) as u32)));
            t.spans.sort_unstable();
        });
        self.go_cell(p, r1, c1);
    }

    pub fn split_cell(&mut self) {
        let Some((p, r, c)) = self.cell() else { return };
        self.change_para(p, Kind::Other, |p| {
            if let Some(t) = &mut p.table {
                t.spans.retain(|(k, _)| *k != (r as u32, c as u32));
            }
        });
    }

    /// Colour behind the selected cells (0: none), or their place from top to bottom.
    pub fn set_cells(&mut self, shade: Option<i32>, valign: Option<i32>) {
        let Some((p, r1, c1, r2, c2)) = self.cells() else { return };
        self.change_para(p, Kind::Live(20), |p| {
            let Some(t) = &mut p.table else { return };
            for k in (r1..=r2).flat_map(|r| (c1..=c2).map(move |c| (r as u32, c as u32))) {
                for (list, v) in [(&mut t.shading, shade), (&mut t.v_align, valign)] {
                    if let Some(v) = v {
                        list.retain(|(q, _)| *q != k);
                        if v != 0 {
                            list.push((k, v));
                        }
                        list.sort_unstable();
                    }
                }
            }
        });
    }

    // ---------------------------------------------------------------- tracked changes

    /// The next tracked change from the caret, as a selection.
    pub fn next_change(&mut self, forward: bool) -> bool {
        fn add(ps: &[Para], at: impl Fn(usize) -> Addr, all: &mut Vec<(Pos, Pos)>) {
            let mut put = |a: Pos, b: Pos| match all.last_mut() {
                Some((_, end)) if *end == a => *end = b,
                _ => all.push((a, b)),
            };
            for (i, p) in ps.iter().enumerate() {
                let mut o = 0;
                for r in &p.runs {
                    let e = o + r.text.len();
                    if r.rev != 0 {
                        put(Pos::new(at(i), o), Pos::new(at(i), e));
                    }
                    o = e;
                }
                // The end of a paragraph: up to the start of the next one.
                if p.end_rev != 0 && i + 1 < ps.len() {
                    put(Pos::new(at(i), o), Pos::new(at(i + 1), 0));
                }
            }
        }
        let mut all: Vec<(Pos, Pos)> = Vec::new();
        add(&self.doc.paras, Addr::body, &mut all);
        for (i, p) in self.doc.paras.iter().enumerate() {
            let Some(t) = &p.table else { continue };
            for r in 0..t.rows.len() {
                for c in 0..t.col_count() {
                    add(&cell_paras(t, r, c), |s| Addr::cell(i, r, c, s), &mut all);
                }
            }
        }
        let key = |p: &Pos| (p.at.para, p.at.cell, p.at.sub, p.off);
        all.sort_by_key(|x| key(&x.0));
        let (a, b) = self.range();
        let hit = if forward {
            all.iter().find(|x| key(&x.0) >= key(&b) && (*x != &(a, b))).or(all.first())
        } else {
            all.iter().rev().find(|x| key(&x.1) <= key(&a) && (*x != &(a, b))).or(all.last())
        };
        let Some((a, b)) = hit.copied() else { return false };
        self.select(a, b);
        true
    }

    /// Accepts or rejects the changes in the selection, or all of them.
    pub fn resolve(&mut self, accept: bool, all: bool) {
        use crate::doc::changes;
        let drop = if accept { 2 } else { 1 };
        if !all && self.has_selection() {
            let (a, b) = self.range();
            let story = self.story(&a.at).into_owned();
            let parts = self.touched();
            let mut gone = Vec::new();
            let new: Vec<Para> = parts
                .iter()
                .map(|(j, x, y)| {
                    let mut p = story[*j].clone();
                    let with_end = *j < Self::index(&b.at);
                    gone.push(with_end && p.end_rev == drop);
                    if with_end {
                        (p.end_rev, p.end_by) = (0, None);
                    }
                    if p.table.is_some() {
                        return changes::settle(vec![p], accept).0.remove(0);
                    }
                    if !p.is_block() {
                        let (h, rest) = split_runs(&p.runs, *x);
                        let (m, t) = split_runs(&rest, y - x);
                        p.runs = runs::norm(h.into_iter().chain(runs::resolve(&m, accept)).chain(t).collect());
                    }
                    p
                })
                .collect();
            let (new, places) = changes::join(new, &gone);
            let (lo, hi) = (parts[0].0, parts[parts.len() - 1].0 + 1);
            if a.at.cell.is_some() {
                self.put(&a.at, lo, hi, new, (a, a), Kind::Other);
            } else {
                self.replace_to(lo, hi - lo, new, Some(&places), (a, a), Kind::Other);
            }
            return;
        }
        if !all || !self.any_changes() {
            return;
        }
        let mut ps = self.doc.paras.clone();
        if ps.iter().all(|p| p.end_rev == 0) {
            // No ends are marked: a paragraph that was only the change goes with it.
            for p in ps.iter_mut().filter(|p| !p.is_block() && !p.runs.is_empty() && p.runs.iter().all(|r| r.rev == drop)) {
                p.end_rev = drop;
            }
        }
        let (new, places) = changes::settle(ps, accept);
        let sel = [self.anchor, self.head].map(|mut p| {
            p.at.para = places.get(p.at.para).copied().unwrap_or(p.at.para);
            p
        });
        let n = self.doc.paras.len();
        self.replace_to(0, n, new, Some(&places), (sel[0], sel[1]), Kind::Other);
    }

    pub fn any_changes(&self) -> bool {
        self.doc.has_revisions()
    }

    // ---------------------------------------------------------------- equations

    /// The equation at a place, or the one that is selected: its start, its end and its source as [`crate::docs::math::parse`]
    /// reads it.
    pub fn equation(&self) -> Option<(Pos, Pos, String)> {
        let (a, b) = self.range();
        let p = self.para(&a.at).filter(|p| !p.is_block() && a.at == b.at)?;
        let mut at = 0;
        for r in &p.runs {
            let end = at + r.text.len();
            let here = if a == b { at <= a.off && a.off <= end } else { at <= a.off && b.off <= end };
            if here && is_equation(r) {
                let src = crate::docs::math::from_omml(&r.math.as_ref()?.xml);
                return (!src.trim().is_empty()).then(|| (Pos::new(a.at, at), Pos::new(a.at, end), src));
            }
            at = end;
        }
        None
    }

    /// Puts an equation in place of the selection. In an empty paragraph it stands alone, in the middle of the line.
    pub fn insert_equation(&mut self, src: &str) {
        use crate::docs::math;
        let node = math::parse(src);
        let (a, b) = self.range();
        let alone = a.at == b.at && self.para(&a.at).is_some_and(|p| !p.is_block() && a.off == 0 && b.off == Self::len_of(&p));
        let xml = if alone { math::to_omml_para(&node) } else { math::to_omml(&node) };
        // The same text as after a save.
        let text = crate::xml::parse(xml.as_bytes()).map(|n| crate::doc::docx::math_text(&n)).unwrap_or_default();
        if text.trim().is_empty() {
            return;
        }
        let mut f = self.typing_format();
        (f.rev, f.by) = self.tracked();
        let run = Run { text: text.clone(), math: Some(std::sync::Arc::new(crate::doc::Equation { text, xml })), link: None, control: None, ..f };
        self.insert_paras(vec![Para { runs: vec![run], ..Para::default() }], Kind::Other);
    }

    // ---------------------------------------------------------------- find

    /// The text of a paragraph for a check of its words: each letter keeps its place, and spaces stand for equations, objects and
    /// letters that are marked as deleted.
    pub fn words_at(&self, at: &Addr) -> String {
        self.para(at).map(|p| Self::checked(&p)).unwrap_or_default()
    }

    fn checked(p: &Para) -> String {
        let mut out = String::new();
        for r in &p.runs {
            if is_equation(r) || r.is_object() || r.rev == 2 {
                out.extend(std::iter::repeat_n(' ', r.text.len()));
            } else {
                out += &r.text;
            }
        }
        out
    }

    /// The text of each paragraph for a check of its words, also of those in cells, in reading order.
    pub fn texts(&self) -> Vec<(Addr, String)> {
        let mut out = Vec::new();
        for (i, p) in self.doc.paras.iter().enumerate() {
            if let Some(t) = &p.table {
                for r in 0..t.rows.len() {
                    for c in (0..t.rows[r].len()).filter(|c| !t.rows[r][*c].is_empty()) {
                        out.extend(cell_paras(t, r, c).iter().enumerate().map(|(s, q)| (Addr::cell(i, r, c, s), Self::checked(q))));
                    }
                }
            } else if !p.is_block() {
                out.push((Addr::body(i), Self::checked(p)));
            }
        }
        out
    }

    /// Every match, in reading order.
    pub fn find(&self, what: &str, case: bool, whole: bool) -> Vec<(Pos, Pos)> {
        let mut out = Vec::new();
        for (i, p) in self.doc.paras.iter().enumerate() {
            let mut add = |at: Addr, p: &Para| {
                let found = text::find(&p.text(), what, case, whole).into_iter();
                // A match in hidden text cannot be shown.
                let seen = found.filter(|&(a, b)| self.show_hidden || !slice_runs(&p.runs, a, b).iter().any(|r| r.hidden));
                out.extend(seen.map(|(a, b)| (Pos::new(at, a), Pos::new(at, b))));
            };
            if let Some(t) = &p.table {
                for r in 0..t.rows.len() {
                    for c in 0..t.rows[r].len() {
                        if text::find(&t.rows[r][c], what, case, whole).is_empty() {
                            continue;
                        }
                        for (s, q) in cell_paras(t, r, c).iter().enumerate() {
                            add(Addr::cell(i, r, c, s), q);
                        }
                    }
                }
            } else {
                add(Addr::body(i), p);
            }
        }
        out
    }

    pub fn replace_all(&mut self, what: &str, with: &str, case: bool, whole: bool) -> usize {
        let hits = self.find(what, case, whole);
        let n = hits.len();
        self.as_one(|e| {
            // From the end, so that the places before stay right.
            for (a, b) in hits.into_iter().rev() {
                e.anchor = a;
                e.head = b;
                e.pending = None;
                if with.is_empty() {
                    e.delete_selection();
                } else {
                    let f = e.typing_format();
                    e.pending = Some(f);
                    e.insert(with, Kind::Other);
                }
            }
        });
        n
    }

    /// The section that a paragraph of the body is in, from 0.
    pub fn section_of(&self, para: usize) -> usize {
        self.doc.paras.iter().take(para).filter(|p| p.section_break).count()
    }

    /// The page of the section with the caret.
    pub fn page_here(&self) -> PageSetup {
        self.doc.section_pages().into_iter().nth(self.section_of(self.head.at.para)).unwrap_or_else(|| self.doc.looks.page.clone())
    }

    /// Gives the section with the caret, or the whole document, another page.
    pub fn set_page(&mut self, new: PageSetup, whole: bool) {
        let ends: Vec<usize> = (0..self.doc.paras.len()).filter(|i| self.doc.paras[*i].section_break).collect();
        let here = self.section_of(self.head.at.para);
        self.as_one(|e| {
            for (_, i) in ends.iter().enumerate().filter(|(k, _)| whole || *k == here) {
                let page = std::sync::Arc::new(new.clone());
                e.change_para(*i, Kind::Other, |p| p.section_page = Some(page));
            }
            if whole || here >= ends.len() {
                // A section without a page of its own has the page of the document, and it keeps the one it has now.
                let old = std::sync::Arc::new(e.doc.looks.page.clone());
                for i in ends.iter().filter(|_| !whole) {
                    if e.doc.paras[*i].section_page.is_none() {
                        e.change_para(*i, Kind::Other, |p| p.section_page = Some(old.clone()));
                    }
                }
                e.set_rest(Kind::Other, |d| d.looks.page = new);
            }
        });
    }

    /// Ends the section after the paragraph with the caret. The next paragraph starts on a new page, and the new section has
    /// the same page and the headers of the document.
    pub fn end_section(&mut self) {
        let page = std::sync::Arc::new(self.page_here());
        self.as_one(|e| {
            let last = e.range().1;
            e.select(last, last);
            let i = last.at.para;
            if e.doc.paras.get(i).is_none_or(|p| p.section_break) {
                return;
            }
            let here = e.section_of(i);
            e.change_para(i, Kind::Other, |p| (p.section_break, p.section_page) = (true, Some(page)));
            // The new section starts on a page of its own and goes on with the numbers: that was said of the section before.
            let next = (i + 1..e.doc.paras.len()).find(|k| e.doc.paras[*k].section_break);
            let plain = |pg: &mut PageSetup| pg.more = pg.more.take().and_then(|m| crate::doc::docx::without(&m, &["type", "pgNumType"]));
            match next {
                Some(k) => e.change_para(k, Kind::Other, |p| p.section_page.iter_mut().for_each(|pg| plain(std::sync::Arc::make_mut(pg)))),
                None => e.set_rest(Kind::Other, |d| plain(&mut d.looks.page)),
            }
            e.set_rest(Kind::Other, |d| {
                // The parts of a section that is cut in two are the same on both sides.
                let own = here.checked_sub(1).and_then(|k| d.sections.get(k)).cloned().unwrap_or_default();
                while d.sections.len() < here {
                    d.sections.push(Default::default());
                }
                d.sections.insert(here, own);
            });
            if i + 1 == e.doc.paras.len() {
                let to = Pos::new(Addr::body(i + 1), 0);
                e.replace(i + 1, 0, vec![Para::default()], (to, to), Kind::Other);
            } else if !e.doc.paras[i + 1].is_block() {
                let to = Pos::new(Addr::body(i + 1), 0);
                e.select(to, to);
            }
        });
    }

    /// Headings: (paragraph, level from 1, text).
    pub fn outline(&self) -> Vec<(usize, i32, String)> {
        self.doc.paras.iter().enumerate().filter(|(_, p)| p.style.outline() > 0).map(|(i, p)| (i, p.style.outline(), p.text())).filter(|h| !h.2.trim().is_empty()).collect()
    }

    pub fn words(&self) -> i32 {
        let texts: Vec<String> = self.doc.paras.iter().map(|p| p.table.as_ref().map_or_else(|| p.shown_text(), |t| crate::core_more::table_plain(&t.rows))).collect();
        crate::core_more::doc_word_count(&texts)
    }
}

/// A new paragraph after this one, with the same look.
fn next_like(p: &Para) -> Para {
    let mut next = Para {
        runs: Vec::new(),
        page_break: false,
        col_break: false,
        drop_cap: false,
        section_break: false,
        hidden: false,
        end_rev: 0,
        end_by: None,
        start: 0,
        joined: false,
        stand_in: false,
        mark: None,
        image: None,
        table: None,
        text_box: None,
        ..p.clone()
    };
    next.set_floats(Vec::new());
    next
}

/// The cell that shows at a place: the merged cell over it, or itself.
pub fn owner(t: &Table, r: usize, c: usize) -> (usize, usize) {
    t.spans
        .iter()
        .find(|((a, b), (rs, cs))| (*a as usize..(*a + *rs) as usize).contains(&r) && (*b as usize..(*b + *cs) as usize).contains(&c))
        .map_or((r, c), |((a, b), _)| (*a as usize, *b as usize))
}

pub fn set_cell(t: &mut Table, r: usize, c: usize, ps: Vec<Para>) {
    let cols = t.col_count();
    let Some(row) = t.rows.get_mut(r) else { return };
    row.resize(cols, String::new());
    if c >= cols {
        return;
    }
    row[c] = crate::doc::rich_text(&ps);
    let k = (r as u32, c as u32);
    t.rich.retain(|(q, _)| *q != k);
    // Plain text needs no paragraphs of its own.
    let plain = ps.iter().all(|p| *p == Para::text_para(PStyle::Body, &p.text()));
    if !plain {
        let at = t.rich.partition_point(|(q, _)| *q < k);
        t.rich.insert(at, (k, ps));
    }
}

fn each_cell(t: &mut Table, f: impl Fn(&mut Vec<Para>)) {
    for r in 0..t.rows.len() {
        for c in 0..t.rows[r].len() {
            let old = cell_paras(t, r, c);
            let mut ps = old.clone();
            f(&mut ps);
            if ps != old {
                set_cell(t, r, c, ps);
            }
        }
    }
}

/// Moves what belongs to cells when a row or a column is added (`by` = 1) or removed (-1) at `at`.
fn shift(t: &mut Table, rows: bool, at: u32, by: i32) {
    let mv = |k: (u32, u32)| -> Option<(u32, u32)> {
        let v = if rows { k.0 } else { k.1 };
        let n = if by > 0 {
            if v >= at { v + 1 } else { v }
        } else {
            match v.cmp(&at) {
                std::cmp::Ordering::Less => v,
                std::cmp::Ordering::Equal => return None,
                std::cmp::Ordering::Greater => v - 1,
            }
        };
        Some(if rows { (n, k.1) } else { (k.0, n) })
    };
    fn go<T: Clone>(l: &mut Vec<((u32, u32), T)>, mv: &impl Fn((u32, u32)) -> Option<(u32, u32)>) {
        *l = l.drain(..).filter_map(|(k, v)| mv(k).map(|k| (k, v))).collect();
        l.sort_by_key(|e| e.0);
    }
    // A merged cell over the place grows or shrinks.
    let spans = std::mem::take(&mut t.spans);
    for ((r, c), (rs, cs)) in spans {
        let (start, size) = if rows { (r, rs) } else { (c, cs) };
        let (mut k, mut n) = ((r, c), size);
        let inside = if by > 0 { at > start && at < start + size } else { at >= start && at < start + size };
        if inside {
            n = (size as i32 + by) as u32;
        }
        let moves = if by > 0 { start >= at } else { start > at };
        if moves {
            let s = (start as i32 + by) as u32;
            k = if rows { (s, c) } else { (r, s) };
        }
        let v = if rows { (n, cs) } else { (rs, n) };
        if v.0 > 0 && v.1 > 0 && (v.0 > 1 || v.1 > 1) {
            t.spans.push((k, v));
        }
    }
    t.spans.sort_unstable();
    go(&mut t.rich, &mv);
    go(&mut t.shading, &mv);
    go(&mut t.text_dir, &mv);
    go(&mut t.v_align, &mv);
    if let Some(p) = &mut t.place {
        std::sync::Arc::make_mut(p).remap(&|r, c| mv((r, c)));
    }
}
