//! The text of a document as Word counts it for a macro: every letter is one place, and so is the end of each paragraph, of each
//! cell and of each table row. Changes go through here, so that the ranges that a macro holds move with the text.

use super::value::*;
use crate::doc::{Doc, Look, Para, Run};
use crate::edit::place::{cell_paras, Addr, Pos};
use crate::edit::text;
use crate::edit::word::{self, owner, set_cell, slice_runs, Kind, WordEdit};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// From one place to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) struct Span {
    pub s: u32,
    pub e: u32,
}

impl Span {
    pub fn new(s: u32, e: u32) -> Span {
        Span { s: s.min(e), e: s.max(e) }
    }

    pub fn at(p: u32) -> Span {
        Span { s: p, e: p }
    }

    pub fn len(self) -> u32 {
        self.e - self.s
    }

    pub fn empty(self) -> bool {
        self.s == self.e
    }

    pub fn holds(self, o: Span) -> bool {
        self.s <= o.s && o.e <= self.e
    }
}

/// What stands at the end of a paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    Para,
    Cell,
    /// The end of a table row, which is a unit of its own.
    Row,
}

/// One paragraph, or the end of a table row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Unit {
    pub at: u32,
    /// With its end.
    pub len: u32,
    pub addr: Addr,
    pub end: End,
}

impl Unit {
    pub fn span(&self) -> Span {
        Span { s: self.at, e: self.at + self.len }
    }

    /// Without its end.
    pub fn inner(&self) -> Span {
        Span { s: self.at, e: self.at + self.len - 1 }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Map {
    pub units: Vec<Unit>,
    pub total: u32,
}

fn units16(t: &str) -> u32 {
    if t.is_ascii() { t.len() as u32 } else { t.encode_utf16().count() as u32 }
}

fn length(p: &Para) -> u32 {
    1 + if p.is_block() { 1 } else { p.runs.iter().map(|r| units16(&r.text)).sum() }
}

/// The units of one paragraph of the body, from the place 0.
fn units_of(p: &Para, i: usize, out: &mut Vec<Unit>) {
    let mut at = 0;
    let mut put = |len: u32, addr: Addr, end: End| {
        out.push(Unit { at, len, addr, end });
        at += len;
    };
    let Some(t) = &p.table else { return put(length(p), Addr::body(i), End::Para) };
    for r in 0..t.rows.len() {
        for c in 0..t.rows[r].len() {
            if owner(t, r, c) != (r, c) {
                continue;
            }
            // Plain cells need no paragraphs of their own.
            if t.rich_at(r, c).is_none_or(|l| l.is_empty()) {
                let l = t.rows[r][c].split('\n');
                let n = t.rows[r][c].matches('\n').count();
                l.enumerate().for_each(|(k, l)| put(1 + units16(l), Addr::cell(i, r, c, k), if k == n { End::Cell } else { End::Para }));
                continue;
            }
            let l = cell_paras(t, r, c);
            l.iter().enumerate().for_each(|(k, p)| put(length(p), Addr::cell(i, r, c, k), if k + 1 == l.len() { End::Cell } else { End::Para }));
        }
        put(1, Addr::cell(i, r, t.col_count(), 0), End::Row);
    }
}

impl Map {
    pub fn of(d: &Doc) -> Map {
        let mut m = Map::default();
        m.patch(d, 0, 0, d.paras.len());
        m
    }

    /// The body paragraphs `lo..hi` became `lo..new`.
    fn patch(&mut self, d: &Doc, lo: usize, hi: usize, new: usize) {
        let a = self.units.partition_point(|u| u.addr.para < lo);
        let b = self.units.partition_point(|u| u.addr.para < hi);
        let start = self.units.get(a).map_or(self.total, |u| u.at);
        let old = self.units.get(b).map_or(self.total, |u| u.at);
        let (mut l, mut at) = (Vec::new(), start);
        for i in lo..new {
            let n = l.len();
            units_of(&d.paras[i], i, &mut l);
            l[n..].iter_mut().for_each(|u| u.at += at);
            at = l.last().map_or(at, |u: &Unit| u.at + u.len);
        }
        for u in &mut self.units[b..] {
            u.at = u.at - old + at;
            u.addr.para = u.addr.para - hi + new;
        }
        self.total = self.total - old + at;
        self.units.splice(a..b, l);
    }

    /// The unit that a place is in. The place after the last one is in the last unit.
    pub fn index(&self, p: u32) -> usize {
        self.units.partition_point(|u| u.at <= p).saturating_sub(1)
    }

    pub fn unit(&self, p: u32) -> Unit {
        self.units[self.index(p)]
    }

    /// The units that a span touches; for an empty one the unit that it is in.
    pub fn touched(&self, g: Span) -> &[Unit] {
        let a = self.index(g.s);
        let b = if g.empty() { a } else { self.index(g.e - 1) };
        &self.units[a..=b.max(a)]
    }
}

/// Letters that others took the place of.
#[derive(Clone, Copy, Debug)]
struct Edit {
    at: u32,
    gone: u32,
    new: u32,
}

impl Edit {
    fn of(&self, g: Span) -> Span {
        let p = |p: u32| {
            if p <= self.at {
                p
            } else if p >= self.at + self.gone {
                p - self.gone + self.new
            } else {
                self.at
            }
        };
        Span::new(p(g.s), p(g.e))
    }
}

/// A part of the text that an object of the macro stands for. It moves with the text.
#[derive(Debug, Default)]
pub(super) struct Held {
    span: Cell<Span>,
    seen: Cell<usize>,
    /// The search that belongs to the range.
    pub find: RefCell<Option<Rc<RefCell<super::word_find::Finder>>>>,
}

/// The document that a macro works on.
pub(super) struct State {
    pub ed: RefCell<WordEdit>,
    map: RefCell<Option<Map>>,
    log: RefCell<Vec<Edit>>,
    pub name: String,
    /// The selection of the person, and whether its start is the end that moves.
    pub sel: Rc<Held>,
    pub left: Cell<bool>,
    /// The format of the next letters at a place, when the macro set it there.
    typing: RefCell<Option<(u32, Run)>>,
    pub clip: RefCell<Vec<Para>>,
    /// Where bookmarks without a text are.
    pub points: RefCell<Vec<(String, Rc<Held>)>>,
    /// The searches in headers, notes and comments.
    pub finders: RefCell<Vec<(super::word::Side, Rc<RefCell<super::word_find::Finder>>)>>,
    /// The content controls that the macro has seen. Their number in this list is what an object keeps.
    pub controls: RefCell<Vec<std::sync::Arc<crate::doc::Control>>>,
    /// The settings that have no effect here, as the macro left them.
    pub settings: RefCell<Vec<(String, Value)>>,
    pub save: Cell<bool>,
    /// The words, sentences or letters of a span, as they were asked for last.
    pub parts: RefCell<Option<(super::word::Part, Span, usize, Rc<Vec<Span>>)>>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("State")
    }
}

pub(super) fn fail<T>(text: impl Into<String>) -> Res<T> {
    fault_with(4605, text)
}

impl State {
    pub fn new(ed: WordEdit, name: &str) -> Rc<State> {
        let st = State {
            map: RefCell::new(Some(Map::of(&ed.doc))),
            ed: RefCell::new(ed),
            log: RefCell::default(),
            name: name.into(),
            sel: Rc::default(),
            left: Cell::new(false),
            typing: RefCell::default(),
            clip: RefCell::default(),
            points: RefCell::default(),
            finders: RefCell::default(),
            controls: RefCell::default(),
            settings: RefCell::default(),
            save: Cell::new(false),
            parts: RefCell::default(),
        };
        let (a, b) = {
            let ed = st.ed.borrow();
            st.left.set(ed.anchor != ed.head && ed.range().0 == ed.head);
            ed.range()
        };
        st.sel.span.set(Span::new(st.place(a), st.place(b)));
        Rc::new(st)
    }

    /// The editor with the selection that the macro leaves.
    pub fn end(&self) {
        let (a, b) = self.sides(self.span(&self.sel));
        let mut ed = self.ed.borrow_mut();
        if self.left.get() { ed.select(b, a) } else { ed.select(a, b) };
    }

    // ---------------------------------------------------------------- places

    pub fn with<T>(&self, f: impl FnOnce(&Map) -> T) -> T {
        if self.map.borrow().is_none() {
            let m = Map::of(&self.ed.borrow().doc);
            *self.map.borrow_mut() = Some(m);
        }
        let m = self.map.borrow();
        f(m.as_ref().unwrap_or(&Map::default()))
    }

    pub fn total(&self) -> u32 {
        self.with(|m| m.total)
    }

    /// How many changes of the text there were.
    pub fn edits(&self) -> usize {
        self.log.borrow().len()
    }

    pub fn held(&self, g: Span) -> Rc<Held> {
        Rc::new(Held { span: Cell::new(g), seen: Cell::new(self.edits()), find: RefCell::default() })
    }

    /// Where a part of the text is now.
    pub fn span(&self, h: &Held) -> Span {
        let l = self.log.borrow();
        if h.seen.get() < l.len() {
            h.span.set(l[h.seen.get()..].iter().fold(h.span.get(), |g, e| e.of(g)));
            h.seen.set(l.len());
        }
        h.span.get()
    }

    pub fn put(&self, h: &Held, g: Span) {
        let n = self.total();
        h.span.set(Span::new(g.s.min(n), g.e.min(n)));
        h.seen.set(self.edits());
    }

    /// The place of a caret of the editor.
    pub fn place(&self, p: Pos) -> u32 {
        let ed = self.ed.borrow();
        self.with(|m| {
            let i = m.units.partition_point(|u| u.addr < p.at);
            let Some(u) = m.units.get(i) else { return m.total.saturating_sub(1) };
            if u.addr.cell.is_some() && p.at.cell.is_none() {
                // Before or after a table.
                return if p.off == 0 { u.at } else { m.units.get(m.units.partition_point(|u| u.addr.para <= p.at.para)).map_or(m.total - 1, |u| u.at) };
            }
            let block = u.addr.cell.is_none() && ed.doc.paras[u.addr.para].is_block();
            u.at + if block { p.off as u32 } else { text::units(&ed.text_at(&u.addr), p.off) as u32 }.min(u.len - 1)
        })
    }

    fn pos_in(ed: &WordEdit, u: &Unit, p: u32) -> Pos {
        let k = (p - u.at).min(u.len - 1) as usize;
        let block = match u.addr.cell {
            None => ed.doc.paras.get(u.addr.para).is_some_and(Para::is_block),
            Some(_) => ed.para(&u.addr).is_some_and(|p| p.is_block()),
        };
        Pos::new(u.addr, if block { k } else { text::bytes(&ed.text_at(&u.addr), k) })
    }

    /// The two carets of a span. Where it goes over the edge of a table it takes the whole table.
    pub fn sides(&self, g: Span) -> (Pos, Pos) {
        let ed = self.ed.borrow();
        self.with(|m| {
            let row = |i: usize| if m.units[i].end == End::Row { i.saturating_sub(1) } else { i };
            let i = m.index(g.s);
            let (a, first) = (row(i), m.units[row(i)]);
            let k = m.index(g.e);
            let last = m.units[k];
            let x = Self::pos_in(&ed, &first, if a == i { g.s } else { first.at + first.len - 1 });
            if g.empty() {
                return (x, x);
            }
            if first.addr.same_story(&last.addr) && last.end != End::Row {
                return (x, Self::pos_in(&ed, &last, g.e));
            }
            let up = |u: &Unit, end: bool| Pos::new(Addr::body(u.addr.para), usize::from(end));
            let x = if first.addr.cell.is_some() { up(&first, false) } else { x };
            // The end at the start of a table, or of the paragraph after one.
            let y = match last.addr.cell {
                Some(_) => up(&last, g.e != m.units[m.units.partition_point(|u| u.addr.para < last.addr.para)].at),
                None if g.e == last.at && k > 0 && m.units[k - 1].addr.cell.is_some() => up(&m.units[k - 1], true),
                None => Self::pos_in(&ed, &last, g.e),
            };
            (x, y)
        })
    }

    /// The span without what a change of the text cannot take: the last end of the document, and the end of a cell.
    pub fn inside(&self, g: Span) -> Span {
        self.with(|m| {
            let e = g.e.min(m.total.saturating_sub(1));
            let s = g.s.min(e);
            if e > s {
                let (a, b) = (m.unit(s), m.unit(e - 1));
                let one = a.addr.cell.is_some() && a.addr.same_story(&b.addr);
                if one && b.end == End::Cell && e == b.at + b.len {
                    return Span { s, e: e - 1 };
                }
            }
            Span { s, e }
        })
    }

    /// Whether a span is only in cells of one table, and in more than one of them.
    pub fn cells(&self, g: Span) -> bool {
        !g.empty()
            && self.with(|m| {
                let (a, b) = (m.unit(g.s), m.unit(g.e - 1));
                a.addr.cell.is_some() && b.addr.cell.is_some() && a.addr.para == b.addr.para && !a.addr.same_story(&b.addr)
            })
    }

    // ---------------------------------------------------------------- text

    pub fn text(&self, g: Span) -> String {
        let ed = self.ed.borrow();
        let mut out = String::new();
        self.with(|m| {
            if g.empty() || m.units.is_empty() {
                return;
            }
            for u in m.touched(g) {
                let (a, b) = (g.s.max(u.at) - u.at, g.e.min(u.at + u.len) - u.at);
                let body = u.addr.cell.is_none().then(|| ed.doc.paras.get(u.addr.para)).flatten();
                let n = u.len - 1;
                if a < n && u.end != End::Row {
                    if body.map_or_else(|| ed.para(&u.addr).is_some_and(|p| p.is_block()), Para::is_block) {
                        out.push('\u{1}');
                    } else {
                        let t = ed.text_at(&u.addr);
                        let part = &t[text::bytes(&t, a as usize)..text::bytes(&t, b.min(n) as usize)];
                        out.extend(part.chars().map(|c| if c == '\n' { '\u{b}' } else { c }));
                    }
                }
                if b > n {
                    out.push_str(match u.end {
                        End::Para if body.is_some_and(|p| p.section_break) => "\u{c}",
                        End::Para => "\r",
                        _ => "\r\u{7}",
                    });
                }
            }
        });
        out
    }

    /// Changes the text of a span with the editor, and moves everything that stands behind it. Gives the span of what is there now.
    pub fn change(&self, g: Span, f: impl FnOnce(&mut WordEdit)) -> Res<Span> {
        let (a, b) = self.sides(g);
        let before = self.total();
        {
            let mut ed = self.ed.borrow_mut();
            let ed = &mut *ed;
            let notes = |d: &Doc| d.footnotes.len() + d.endnotes.len();
            let (n, k) = (ed.doc.paras.len(), notes(&ed.doc));
            ed.select(a, b);
            f(ed);
            let m = ed.doc.paras.len();
            let (lo, hi) = (a.at.para.min(b.at.para), a.at.para.max(b.at.para) + 1);
            let mut map = self.map.borrow_mut();
            // Notes that went away change the marks of all others.
            if notes(&ed.doc) != k || hi + m < n + lo {
                *map = None;
            } else if let Some(map) = map.as_mut() {
                map.patch(&ed.doc, lo, hi, hi + m - n);
            }
        }
        Ok(self.log(g, before))
    }

    /// Notes that the text of a span changed.
    fn log(&self, g: Span, before: u32) -> Span {
        let now = self.total();
        let new = (i64::from(now) - i64::from(before) + i64::from(g.len())).max(0) as u32;
        if (g.len(), new) != (0, 0) {
            self.log.borrow_mut().push(Edit { at: g.s, gone: g.len(), new });
        }
        Span { s: g.s, e: g.s + new }
    }

    /// Something other than text changed the whole document.
    pub fn afresh(&self, g: Span, before: u32) {
        *self.map.borrow_mut() = None;
        self.log(g, before);
    }

    /// Puts a text in place of a span.
    pub fn put_text(&self, g: Span, t: &str) -> Res<Span> {
        if self.cells(g) {
            self.delete(g)?;
            return self.put_text(Span::at(g.s), t);
        }
        let g = self.inside(g);
        room(t.len())?;
        let mut pages = Vec::new();
        let mut t = t.replace('\u{7}', "").replace("\r\n", "\n").replace('\r', "\n");
        if t.contains('\u{c}') {
            // A page break starts a new paragraph.
            let mut n = 0;
            for c in t.chars() {
                n += usize::from(c == '\n' || c == '\u{c}');
                if c == '\u{c}' {
                    pages.push(n);
                }
            }
            t = t.replace('\u{c}', "\n");
        }
        if t.is_empty() {
            self.delete(g)?;
            return Ok(Span::at(g.s));
        }
        // Beside a picture the text gets a paragraph of its own.
        let beside = {
            let at = self.sides(g).0.at;
            g.empty() && self.ed.borrow().para(&at).is_some_and(|p| p.is_block())
        };
        let t = if beside { t.strip_suffix('\n').unwrap_or(&t).to_string() } else { t };
        let typing = self.typing.borrow_mut().take().filter(|k| k.0 == g.s && g.empty());
        let new = self.change(g, |ed| {
            if let Some((_, f)) = typing {
                ed.pending = Some(f);
            }
            ed.insert(&t, Kind::Other);
        })?;
        if !pages.is_empty() {
            let i = self.with(|m| m.unit(new.s).addr);
            for n in pages {
                let at = if i.cell.is_some() { Addr { sub: i.sub + n, ..i } } else { Addr::body(i.para + n) };
                if at.cell.is_none() {
                    self.ed.borrow_mut().change_para(at.para, Kind::Other, |p| (p.page_break, p.col_break) = (true, false));
                }
            }
        }
        Ok(new)
    }

    pub fn put_paras(&self, g: Span, new: Vec<Para>) -> Res<Span> {
        let g = self.inside(g);
        self.change(g, |ed| ed.insert_paras(new, Kind::Other))
    }

    pub fn delete(&self, g: Span) -> Res<()> {
        if self.cells(g) {
            // The cells stay, and their text goes.
            let l: Vec<Span> = self.with(|m| {
                let mut l: Vec<(Addr, Span)> = Vec::new();
                for u in m.touched(g).iter().filter(|u| u.end != End::Row) {
                    let part = Span { s: u.at.max(g.s), e: (u.at + u.len).min(g.e).min(if u.end == End::Cell { u.at + u.len - 1 } else { u32::MAX }) };
                    match l.last_mut() {
                        Some((a, p)) if a.same_story(&u.addr) => p.e = part.e,
                        _ => l.push((u.addr, part)),
                    }
                }
                l.into_iter().map(|x| x.1).collect()
            });
            for g in l.into_iter().rev().filter(|g| !g.empty()) {
                self.change(g, |ed| ed.delete_selection())?;
            }
            return Ok(());
        }
        let g = self.inside(g);
        if !g.empty() {
            self.change(g, |ed| ed.delete_selection())?;
        }
        Ok(())
    }

    /// Changes one table. `at` is where rows or cells come in or go away.
    pub fn table<T>(&self, para: usize, at: u32, f: impl FnOnce(&mut WordEdit) -> T) -> T {
        let before = self.total();
        let out = {
            let mut ed = self.ed.borrow_mut();
            let out = f(&mut ed);
            if let Some(m) = self.map.borrow_mut().as_mut() {
                m.patch(&ed.doc, para, para + 1, para + 1);
            }
            out
        };
        let gone = before.saturating_sub(self.total());
        self.log(Span { s: at, e: at + gone }, before);
        out
    }

    // ---------------------------------------------------------------- formats

    /// Changes the paragraphs that a span touches: `f` gets each one with the bytes of its text that are in the span. The text stays
    /// the same.
    pub fn reshape(&self, g: Span, f: &mut dyn FnMut(&mut Para, &Look, usize, usize)) {
        let units: Vec<Unit> = self.with(|m| m.touched(g).iter().filter(|u| u.end != End::Row).copied().collect());
        let mut ed = self.ed.borrow_mut();
        let looks = ed.doc.looks.clone();
        let (Some(lo), Some(hi)) = (units.first().map(|u| u.addr.para), units.last().map(|u| u.addr.para)) else { return };
        let mut new = ed.doc.paras[lo..=hi].to_vec();
        let mut one = |p: &mut Para, u: &Unit| {
            let (a, b) = (g.s.max(u.at) - u.at, (g.e.min(u.at + u.len - 1).max(u.at) - u.at));
            let (x, y) = if p.is_block() {
                (0, 0)
            } else {
                let t = p.text();
                (text::bytes(&t, a as usize), text::bytes(&t, b.max(a) as usize))
            };
            let look = looks.of(p);
            f(p, &look, x, y);
        };
        let mut i = 0;
        while i < units.len() {
            let u = units[i];
            let p = &mut new[u.addr.para - lo];
            let Some((r, c)) = u.addr.cell else {
                one(p, &u);
                i += 1;
                continue;
            };
            let Some(t) = p.table.as_mut() else { break };
            let mut l = cell_paras(t, r, c);
            while let Some(u) = units.get(i).filter(|v| v.addr.same_story(&u.addr)) {
                if let Some(p) = l.get_mut(u.addr.sub) {
                    one(p, u);
                }
                i += 1;
            }
            set_cell(t, r, c, l);
        }
        let sel = (ed.anchor, ed.head);
        ed.replace(lo, hi + 1 - lo, new, sel, Kind::Other);
    }

    /// Changes the letters of a span. At a single place: the format of the next letters there.
    pub fn letters(&self, h: &Held, f: &dyn Fn(&mut Run, &Look)) {
        let g = self.span(h);
        if g.empty() {
            let (mut r, look) = self.next_letters(g.s);
            f(&mut r, &look);
            *self.typing.borrow_mut() = Some((g.s, r));
            return;
        }
        self.reshape(g, &mut |p, look, x, y| {
            if y > x {
                let (a, rest) = word::split_runs(&p.runs, x);
                let (mut m, b) = word::split_runs(&rest, y - x);
                m.iter_mut().for_each(|r| f(r, look));
                p.runs = crate::doc::runs::norm(a.into_iter().chain(m).chain(b).collect());
            }
        });
        // An empty paragraph keeps the format for its next letters.
        if self.with(|m| m.unit(g.s).len == 1) && g.len() == 1 {
            let (mut r, look) = self.next_letters(g.s);
            f(&mut r, &look);
            *self.typing.borrow_mut() = Some((g.s, r));
        }
    }

    /// The format that letters get at a place.
    pub fn next_letters(&self, at: u32) -> (Run, Look) {
        let pos = self.sides(Span::at(at)).0;
        let mut ed = self.ed.borrow_mut();
        let old = (ed.anchor, ed.head);
        ed.select(pos, pos);
        let r = match &*self.typing.borrow() {
            Some((p, r)) if *p == at => r.clone(),
            _ => ed.typing_format(),
        };
        let look = ed.para(&pos.at).map(|p| ed.doc.looks.of(&p)).unwrap_or_default();
        (ed.anchor, ed.head) = old;
        (r, look)
    }

    /// Looks at the paragraphs that a span touches, with the bytes of their text that are in it. False ends the look.
    pub fn look(&self, g: Span, f: &mut dyn FnMut(&Para, &Look, usize, usize, &Unit) -> bool) {
        let ed = self.ed.borrow();
        self.with(|m| {
            if m.units.is_empty() {
                return;
            }
            for u in m.touched(g).iter().filter(|u| u.end != End::Row) {
                let own;
                let p = match u.addr.cell {
                    None => &ed.doc.paras[u.addr.para],
                    Some(_) => {
                        let Some(p) = ed.para(&u.addr) else { continue };
                        own = p;
                        &own
                    }
                };
                let (a, b) = (g.s.max(u.at) - u.at, g.e.min(u.at + u.len - 1).max(u.at) - u.at);
                let t = if p.is_block() { String::new() } else { p.text() };
                let (x, y) = (text::bytes(&t, a as usize), text::bytes(&t, b.max(a) as usize));
                if !f(p, &ed.doc.looks.of(p), x, y, u) {
                    return;
                }
            }
        });
    }

    /// Looks at the letters of a span. False ends the look.
    pub fn each_run(&self, h: &Held, f: &mut dyn FnMut(&Run, &Look) -> bool) {
        let g = self.span(h);
        let mut any = false;
        if !g.empty() {
            self.look(g, &mut |p, look, x, y, _| {
                p.is_block()
                    || slice_runs(&p.runs, x, y).iter().filter(|r| !r.text.is_empty()).all(|r| {
                        any = true;
                        f(r, look)
                    })
            });
        }
        if !any {
            let (r, look) = self.next_letters(g.s);
            f(&r, &look);
        }
    }
}
