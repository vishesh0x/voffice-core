//! The members of a range of a document and of the selection.

use super::excel::{int_at, plain_at, text_at};
use super::run::{no_files, Args, Machine};
use super::value::*;
use super::word::{fail, missing, style_name, what_of, Held, Item, List, Part, Side, Span, What};
use super::word_look::Of;
use crate::doc::Para;
use crate::edit::word::Kind;
use std::rc::Rc;

/// The parts that Word's units stand for.
fn part_of(unit: i32) -> Res<Part> {
    Ok(match unit {
        1 => Part::Chars,
        2 => Part::Words,
        3 => Part::Sentences,
        4 => Part::Paras,
        5 | 7 | 11 => Part::Lines,
        6 => Part::Story,
        8 => Part::Sections,
        10 => Part::Rows,
        12 => Part::Cells,
        15 => Part::Tables,
        _ => return fail(format!("Macros in Voffice cannot count in the unit {unit} yet")),
    })
}

impl Item {
    fn is_sel(&self, h: &Rc<Held>) -> bool {
        Rc::ptr_eq(h, &self.st.sel)
    }

    /// The place some parts further on, and how many parts there were.
    fn walk(&self, part: Part, from: u32, count: i32) -> (u32, i32) {
        let st = &self.st;
        let total = st.total();
        let last = total.saturating_sub(1);
        let (mut p, mut n) = (from, 0);
        if part == Part::Chars {
            let to = (i64::from(from) + i64::from(count)).clamp(0, i64::from(total)) as u32;
            return (to, (i64::from(to) - i64::from(from)) as i32);
        }
        while n != count {
            let next = if count > 0 {
                st.part_at(part, p).map_or(total, |g| g.e)
            } else {
                match st.part_at(part, p) {
                    Some(g) if g.s < p => g.s,
                    _ if p == 0 => 0,
                    _ => st.part_at(part, p - 1).map_or(p - 1, |g| g.s),
                }
            };
            if next == p {
                break;
            }
            p = next;
            n += count.signum();
            if count > 0 && p > last {
                break;
            }
        }
        (p, n)
    }

    /// Lets the selection start or end at another place; `extend` keeps the other end.
    fn go(&self, h: &Rc<Held>, to: u32, extend: bool) {
        let st = &self.st;
        if !extend {
            let to = to.min(st.total().saturating_sub(1));
            st.left.set(false);
            return st.put(h, Span::at(to));
        }
        let g = st.span(h);
        let other = if st.left.get() && !g.empty() { g.e } else { g.s };
        st.left.set(to < other);
        st.put(h, Span::new(other, to));
    }

    fn count_and_unit(&self, m: &mut Machine, a: &Args, unit: i32) -> Res<(Part, i32)> {
        let unit = int_at(m, a, 0, "unit")?.unwrap_or(unit);
        let count = int_at(m, a, 1, "count")?.unwrap_or(1);
        Ok((part_of(unit)?, count))
    }

    /// What the members of the selection alone do. None: a member that ranges have too.
    fn selection(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Option<Value>> {
        let st = &self.st;
        let g = st.span(h);
        Ok(Some(match n {
            "typetext" => {
                let t = text_at(m, a, 0, "text")?.unwrap_or_default();
                let new = st.put_text(g, &t)?;
                self.go(h, new.e, false);
                Value::Empty
            }
            "typeparagraph" => {
                let inside = st.inside(g);
                let new = st.change(inside, |ed| ed.enter())?;
                self.go(h, new.e, false);
                Value::Empty
            }
            "typebackspace" => {
                if g.empty() {
                    if g.s > 0 {
                        st.delete(Span { s: g.s - 1, e: g.s })?;
                    }
                } else {
                    st.delete(g)?;
                }
                let s = st.span(h).s;
                self.go(h, s, false);
                Value::Empty
            }
            "moveright" | "moveleft" | "moveup" | "movedown" => {
                let default = if matches!(n, "moveright" | "moveleft") { 1 } else { 5 };
                let (part, count) = self.count_and_unit(m, a, default)?;
                let extend = int_at(m, a, 2, "extend")?.unwrap_or(0) == 1 || self.kept("extendmode").is_some_and(|v| matches!(v, Value::Bool(true)));
                let back = matches!(n, "moveleft" | "moveup") != (count < 0);
                let mut left = count.unsigned_abs() as i32;
                let from = if extend {
                    if st.left.get() && !g.empty() { g.s } else { g.e }
                } else if g.empty() {
                    g.s
                } else {
                    // The first step only leaves the selected text.
                    left -= i32::from(part == Part::Chars || part == Part::Words);
                    if back { g.s } else { g.e }
                };
                // Down and up keep the place in the line.
                if matches!(part, Part::Lines | Part::Paras) && matches!(n, "moveup" | "movedown") && part == Part::Lines {
                    let line = st.part_at(part, from).unwrap_or(Span::at(from));
                    let column = from - line.s;
                    let (to, done) = self.walk(part, line.s, if back { -left } else { left });
                    let to = if done == 0 { if back { 0 } else { st.total() - 1 } } else { st.part_at(part, to).map_or(to, |l| (l.s + column).min(l.e.max(l.s + 1) - 1)) };
                    self.go(h, to, extend);
                    return Ok(Some(Value::Long(done.abs())));
                }
                let (to, done) = self.walk(part, from, if back { -left } else { left });
                self.go(h, to, extend);
                Value::Long(done.abs() + if left < count.abs() { 1 } else { 0 })
            }
            "homekey" | "endkey" => {
                let part = part_of(int_at(m, a, 0, "unit")?.unwrap_or(5))?;
                let extend = int_at(m, a, 1, "extend")?.unwrap_or(0) == 1;
                let from = if st.left.get() || n == "homekey" { g.s } else { g.e.max(g.s + 1) - 1 };
                let from = if g.empty() { g.s } else { from };
                let l = st.part_at(part, from).unwrap_or(Span::at(from));
                let to = if n == "homekey" { l.s } else { l.e.max(l.s + 1) - 1 };
                self.go(h, to, extend);
                Value::Long(to as i32 - from as i32)
            }
            "extend" => {
                self.keep("extendmode", Value::Bool(true));
                Value::Empty
            }
            "escapekey" => {
                self.keep("extendmode", Value::Bool(false));
                Value::Empty
            }
            "extendmode" => self.kept(n).unwrap_or(Value::Bool(false)),
            "type" => Value::Long(if g.empty() { 1 } else if self.in_table(g) && st.cells(g) { 5 } else { 2 }),
            "active" | "ipatendofline" | "columnselectmode" => Value::Bool(n == "active"),
            "startisactive" => Value::Bool(st.left.get()),
            "clearformatting" => {
                self.font(m, &Of::Held(h.clone()), "reset")?;
                self.format(m, &Of::Held(h.clone()), "reset", &Args::default())?;
                self.set_range(m, h, "style", &Args::default(), Value::Long(-1))?;
                Value::Empty
            }
            "clearcharacteralldirectformatting" | "clearcharacterdirectformatting" | "clearcharacterallformatting" => self.font(m, &Of::Held(h.clone()), "reset")?,
            "clearparagraphalldirectformatting" | "clearparagraphdirectformatting" => self.format(m, &Of::Held(h.clone()), "reset", &Args::default())?,
            "selectrow" | "selectcolumn" | "selectcell" => {
                let part = if n == "selectrow" { Part::Rows } else { Part::Cells };
                let (Some(x), Some(y)) = (st.part_at(part, g.s), st.part_at(part, g.e.max(g.s + 1) - 1)) else { return fail("The selection is not in a table") };
                if n == "selectcolumn" {
                    return fail("Macros in Voffice cannot select a column yet: it uses Table.Columns instead");
                }
                st.put(h, Span { s: x.s, e: y.e });
                Value::Empty
            }
            "insertrowsabove" | "insertrowsbelow" | "insertrows" | "insertcolumns" | "insertcolumnsright" | "splittable" => return self.grow(m, h, n, a).map(Some),
            "boldrun" | "italicrun" => {
                self.set_font(&Of::Held(h.clone()), if n == "boldrun" { "bold" } else { "italic" }, Value::Long(9_999_998))?;
                Value::Empty
            }
            "shrink" => {
                self.go(h, g.s, false);
                Value::Empty
            }
            _ => return Ok(None),
        }))
    }

    pub fn range(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let g = st.span(h);
        if self.is_sel(h) {
            if let Some(v) = self.selection(m, h, n, a)? {
                return Ok(v);
            }
        }
        let sub = |m: &mut Machine, p: Part| self.list_of(m, List::Part(p), h, a);
        let done = |g: Span| {
            st.put(h, g);
            Ok(Value::Empty)
        };
        Ok(match n {
            "" | "text" => Value::text(st.text(g)),
            "start" => Value::Long(g.s as i32),
            "end" => Value::Long(g.e as i32),
            "storylength" => Value::Long(st.total() as i32),
            "storytype" => Value::Long(1),
            "range" | "formattedtext" => self.over(g),
            "duplicate" => self.over(g),
            "paragraphs" => sub(m, Part::Paras)?,
            "words" => sub(m, Part::Words)?,
            "sentences" => sub(m, Part::Sentences)?,
            "characters" => sub(m, Part::Chars)?,
            "tables" => sub(m, Part::Tables)?,
            "rows" => sub(m, Part::Rows)?,
            "cells" => sub(m, Part::Cells)?,
            "columns" => self.list_of(m, List::Cols, h, a)?,
            "sections" => sub(m, Part::Sections)?,
            "bookmarks" => self.list_of(m, List::Bookmarks, h, a)?,
            "comments" => self.list_of(m, List::Comments, h, a)?,
            "footnotes" => self.list_of(m, List::Notes(false), h, a)?,
            "endnotes" => self.list_of(m, List::Notes(true), h, a)?,
            "hyperlinks" => self.list_of(m, List::Links, h, a)?,
            "fields" => self.list_of(m, List::Fields, h, a)?,
            "revisions" => self.list_of(m, List::Changes, h, a)?,
            "contentcontrols" => self.list_of(m, List::Controls, h, a)?,
            "formfields" => self.list_of(m, List::Forms, h, a)?,
            "inlineshapes" => self.list_of(m, List::Pictures, h, a)?,
            "font" => self.give(What::Font(Of::Held(h.clone()))),
            "paragraphformat" => self.give(What::Format(Of::Held(h.clone()))),
            "listformat" => self.give(What::ListFormat(h.clone())),
            "borders" => {
                let of = if self.in_table(g) && !g.empty() { Of::Cells(h.clone()) } else { Of::Held(h.clone()) };
                let l = self.give(What::Borders(of));
                if a.is_empty() { l } else { m.member(&l, "", a)? }
            }
            "shading" => self.give(What::Shading(if self.in_table(g) && !g.empty() { Of::Cells(h.clone()) } else { Of::Held(h.clone()) })),
            "find" => self.give(What::Find(h.clone())),
            "pagesetup" => {
                let i = st.section_ends().iter().position(|e| g.s < *e).unwrap_or(0);
                self.give(What::Page(Some(i)))
            }
            "bold" | "italic" | "underline" | "highlightcolorindex" => self.font(m, &Of::Held(h.clone()), n)?,
            "style" => {
                let mut l: Vec<(crate::doc::PStyle, Option<String>)> = Vec::new();
                st.look(g, &mut |p, _, _, _, _| {
                    if !l.iter().any(|(s, i)| style_name(*s, i.as_deref()) == style_name(p.style, p.style_id.as_deref())) {
                        l.push((p.style, p.style_id.clone()));
                    }
                    l.len() < 2
                });
                match (l.pop(), l.is_empty()) {
                    (Some((s, id)), true) => self.give(What::Style(s, id)),
                    _ => Value::Nothing,
                }
            }
            "case" => Value::Long(9_999_999),
            "select" => {
                st.left.set(false);
                st.put(&st.sel, g);
                Value::Empty
            }
            "setrange" => {
                let s = int_at(m, a, 0, "start")?.unwrap_or(0).max(0) as u32;
                let e = int_at(m, a, 1, "end")?.unwrap_or(0).max(0) as u32;
                return done(Span::new(s, e.max(s)));
            }
            "collapse" => {
                let to = int_at(m, a, 0, "direction")?.unwrap_or(1);
                // The place after the last end of the document is before that end.
                let p = if to == 0 { g.e.min(st.total().saturating_sub(1)) } else { g.s };
                st.left.set(false);
                return done(Span::at(p));
            }
            "wholestory" => return done(Span { s: 0, e: st.total() }),
            "insertbefore" => {
                let t = text_at(m, a, 0, "text")?.unwrap_or_default();
                let new = st.put_text(Span::at(g.s), &t)?;
                return done(Span { s: g.s, e: g.e + new.len() });
            }
            "insertafter" => {
                let t = text_at(m, a, 0, "text")?.unwrap_or_default();
                let at = st.inside(g).e.max(g.s);
                let new = st.put_text(Span::at(at), &t)?;
                return done(Span { s: g.s, e: g.e + new.len() });
            }
            "insertparagraph" => {
                let new = st.put_text(g, "\r")?;
                return done(Span::at(new.e));
            }
            "insertparagraphbefore" => {
                let new = st.put_text(Span::at(g.s), "\r")?;
                return done(Span { s: g.s, e: g.e + new.len() });
            }
            "insertparagraphafter" => {
                let at = st.inside(g).e.max(g.s);
                let new = st.put_text(Span::at(at), "\r")?;
                return done(Span { s: g.s, e: g.e + new.len() });
            }
            "insertsymbol" => {
                let k = int_at(m, a, 0, "characternumber")?.unwrap_or(63);
                let c = char::from_u32((k as u32) & 0xFFFF).unwrap_or('?');
                let new = st.put_text(g, &c.to_string())?;
                if self.is_sel(h) {
                    self.go(h, new.e, false);
                }
                Value::Empty
            }
            "insertdatetime" => {
                let f = text_at(m, a, 0, "datetimeformat")?.unwrap_or_else(|| "dd/MM/yyyy".into());
                // Word writes months as M and minutes as m, the function Format takes both.
                let t = m.builtin("format", &Args::of(vec![Value::Date(super::value::now()), Value::text(f)]))?;
                st.put_text(g, &t.to_text()?)?;
                Value::Empty
            }
            "insertbreak" => {
                let kind = int_at(m, a, 0, "type")?.unwrap_or(7);
                let at = st.inside(g);
                let new = match kind {
                    7 | 8 => st.change(at, |ed| ed.page_break())?,
                    6 | 11 => st.put_text(at, "\u{b}")?,
                    2..=5 => {
                        // The text behind the place starts the new section.
                        let new = st.put_text(at, "\r")?;
                        let p = st.with(|m| m.unit(new.s).addr);
                        if p.cell.is_some() {
                            return fail("A section cannot end in a table");
                        }
                        let before = st.total();
                        {
                            let mut ed = st.ed.borrow_mut();
                            let to = crate::edit::place::Pos::new(p, 0);
                            ed.select(to, to);
                            ed.end_section();
                        }
                        st.afresh(Span::at(new.e), before);
                        new
                    }
                    _ => return fail(format!("Macros in Voffice cannot insert a break of the kind {kind} yet")),
                };
                if self.is_sel(h) {
                    self.go(h, new.e, false);
                } else {
                    st.put(h, Span::at(new.e));
                }
                Value::Empty
            }
            "delete" => {
                let unit = int_at(m, a, 0, "unit")?;
                let count = int_at(m, a, 1, "count")?;
                let area = if g.empty() || unit.is_some() && count.is_some_and(|c| c.abs() > 1) {
                    let part = part_of(unit.unwrap_or(1))?;
                    let c = count.unwrap_or(1);
                    let (to, _) = self.walk(part, if c < 0 || !g.empty() { g.s } else { g.e }, c);
                    Span::new(g.s, to)
                } else {
                    g
                };
                let gone = st.inside(area).len();
                st.delete(area)?;
                if self.is_sel(h) {
                    let s = st.span(h).s;
                    self.go(h, s, false);
                }
                Value::Long(if g.empty() { gone.min(1) as i32 } else { 1 })
            }
            "cut" | "copy" => {
                let (x, y) = st.sides(g);
                let l = {
                    let mut ed = st.ed.borrow_mut();
                    let old = (ed.anchor, ed.head);
                    ed.select(x, y);
                    let mut l = ed.copy();
                    (ed.anchor, ed.head) = old;
                    // With its end, a paragraph starts a new one where it goes.
                    if g.e == st.with(|m| m.unit(g.e.max(1) - 1).span().e) && y.at.para == x.at.para && x.at.cell.is_none() && !l.is_empty() {
                        l.push(Para::default());
                    }
                    l
                };
                *st.clip.borrow_mut() = l;
                if n == "cut" {
                    st.delete(g)?;
                }
                Value::Empty
            }
            "copyformat" | "pasteformat" => return fail(format!("Macros in Voffice cannot use \"Selection.{n}\" yet")),
            "paste" | "pastespecial" | "pasteandformat" | "pastedestinationformatting" | "pasteexceltable" => {
                let l = st.clip.borrow().clone();
                if l.is_empty() {
                    return fault_with(4605, "Nothing was copied");
                }
                // 2: only the text (PasteSpecial); 22: the same (PasteAndFormat).
                let kind = match n {
                    "pastespecial" => int_at(m, a, 4, "datatype")?.unwrap_or(0) == 2,
                    "pasteandformat" => int_at(m, a, 0, "type")?.unwrap_or(0) == 22,
                    _ => false,
                };
                let new = if kind {
                    let t = l.iter().map(|p| p.text().replace('\n', "\u{b}")).collect::<Vec<_>>().join("\r");
                    st.put_text(g, &t)?
                } else {
                    st.put_paras(g, l)?
                };
                if self.is_sel(h) {
                    self.go(h, new.e, false);
                } else {
                    st.put(h, new);
                }
                Value::Empty
            }
            "move" | "movestart" | "moveend" | "next" | "previous" => {
                let unit = if self.is_sel(h) && self.in_table(g) && !g.empty() && st.cells(g) { 12 } else { 1 };
                let (part, count) = self.count_and_unit(m, a, unit)?;
                match n {
                    "movestart" => {
                        let (to, k) = self.walk(part, g.s, count);
                        st.put(h, Span { s: to, e: g.e.max(to) });
                        Value::Long(k)
                    }
                    "moveend" => {
                        let (to, k) = self.walk(part, g.e, count);
                        st.put(h, Span { s: g.s.min(to), e: to });
                        Value::Long(k)
                    }
                    "move" => {
                        let (to, k) = self.walk(part, if count < 0 { g.s } else { g.e }, count);
                        st.put(h, Span::at(to.min(st.total().saturating_sub(1))));
                        Value::Long(k)
                    }
                    _ => {
                        let l = if n == "next" {
                            let from = st.part_at(part, g.e.max(g.s + 1) - 1).map_or(g.e, |p| p.e);
                            let (at, k) = self.walk(part, from, count - 1);
                            if k < count - 1 || at >= st.total() { None } else { st.part_at(part, at) }
                        } else {
                            let from = st.part_at(part, g.s).map_or(g.s, |p| p.s);
                            let (at, k) = self.walk(part, from, -count);
                            if k > -count { None } else { st.part_at(part, at) }
                        };
                        match l {
                            Some(p) => self.over(p),
                            None => Value::Nothing,
                        }
                    }
                }
            }
            "movewhile" | "moveuntil" | "movestartwhile" | "movestartuntil" | "moveendwhile" | "moveenduntil" => {
                let set = text_at(m, a, 0, "cset")?.unwrap_or_default();
                let count = int_at(m, a, 1, "count")?.unwrap_or(i32::MAX);
                let (stay, back) = (n.ends_with("while"), count < 0);
                let from = if n.starts_with("movestart") || n.starts_with("move") && !n.starts_with("moveend") && back { g.s } else { g.e };
                let t = if back { st.text(Span { s: 0, e: from }) } else { st.text(Span { s: from, e: st.total() }) };
                let t = t.replace("\r\u{7}", "\r");
                let mut k = 0u32;
                let mut hit = stay;
                let mut look = |c: char| {
                    if set.contains(c) != stay || k >= count.unsigned_abs() {
                        hit = true;
                        return false;
                    }
                    k += c.len_utf16() as u32;
                    true
                };
                if back {
                    t.chars().rev().take_while(|c| look(*c)).count();
                } else {
                    t.chars().take_while(|c| look(*c)).count();
                }
                if !hit {
                    k = 0;
                }
                let to = if back { from - k } else { from + k };
                st.put(h, if n.starts_with("movestart") { Span { s: to, e: g.e.max(to) } } else if n.starts_with("moveend") { Span { s: g.s.min(to), e: to } } else { Span::at(to) });
                Value::Long(if back { -(k as i32) } else { k as i32 })
            }
            "expand" => {
                let part = part_of(int_at(m, a, 0, "unit")?.unwrap_or(2))?;
                let s = st.part_at(part, g.s).map_or(g.s, |p| p.s);
                let e = st.part_at(part, g.e.max(g.s + 1) - 1).map_or(g.e, |p| p.e);
                st.put(h, Span { s, e });
                Value::Long((e - s) as i32 - g.len() as i32)
            }
            "startof" | "endof" => {
                let part = part_of(int_at(m, a, 0, "unit")?.unwrap_or(2))?;
                let extend = int_at(m, a, 1, "extend")?.unwrap_or(0) == 1;
                let p = st.part_at(part, if n == "startof" { g.s } else { g.e.max(g.s + 1) - 1 }).unwrap_or(g);
                let new = match (n, extend) {
                    ("startof", true) => Span { s: p.s, e: g.e },
                    ("startof", false) => Span::at(p.s),
                    (_, true) => Span { s: g.s, e: p.e },
                    _ => Span::at(p.e.min(st.total().saturating_sub(1))),
                };
                st.put(h, new);
                Value::Long(new.e as i32 - g.e as i32 + new.s as i32 - g.s as i32)
            }
            "inrange" | "instory" | "isequal" => {
                let o = self.range_arg(a, 0, "range")?;
                Value::Bool(match n {
                    "inrange" => o.holds(g),
                    "isequal" => o == g,
                    _ => true,
                })
            }
            "goto" | "gotonext" | "gotoprevious" => self.goto(m, h, a)?,
            "computestatistics" => self.count(g, int_at(m, a, 0, "statistic")?.unwrap_or(0))?,
            "information" => self.information(h, int_at(m, a, 0, "type")?.unwrap_or(0))?,
            "sort" => {
                let back = int_at(m, a, 3, "sortorder")?.unwrap_or(0) == 1;
                self.sort(g, back)?;
                Value::Empty
            }
            "convertttotable" | "converttotable" => return self.to_table(m, h, a),
            "nextstoryrange" => Value::Nothing,
            "languageid" | "languageidfareast" | "languageidother" | "noproofing" | "languagedetected" | "characterwidth" | "orientation" | "showall" | "textretrievalmode" | "endnoteoptions" | "footnoteoptions" => {
                return self.quiet(n);
            }
            "calculate" => Value::Single(number_of(st.text(g).trim()).unwrap_or(0.0) as f32),
            "autoformat" | "checkspelling" | "checkgrammar" | "detectlanguage" => return fail(format!("Macros in Voffice cannot use \"Range.{n}\" yet")),
            "shaperange" | "insertcaption" | "insertcrossreference" | "insertformula" | "insertcells" | "xml" | "wordopenxml" | "insertxml" | "autotext" | "insertautotext" | "smarttags" | "omaths" | "spellingerrors" | "grammaticalerrors" => {
                return fail(format!("Macros in Voffice cannot use \"Range.{n}\" yet"));
            }
            "insertfile" | "insertdatabase" | "printout" | "exportfragment" | "importfragment" | "exportasfixedformat" => return no_files(&format!("Range.{n}")),
            "parent" => self.give(What::Doc),
            _ => match self.kept(n) {
                Some(v) => v,
                None => return fault(438),
            },
        })
    }

    pub fn set_range(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args, v: Value) -> Res<()> {
        let st = &self.st;
        let g = st.span(h);
        match n {
            "" | "text" => {
                // An object with a text, as another range.
                let t = m.plain(v)?.to_text()?;
                st.no_hint(g);
                let new = st.put_text(g, &t)?;
                st.plain_look(new);
                // What stands at the end of a cell or of the document stays in the range.
                st.put(h, new);
            }
            "start" => {
                let s = v.to_i32()?.max(0) as u32;
                st.put(h, Span { s, e: g.e.max(s) });
            }
            "end" => {
                let e = v.to_i32()?.max(0) as u32;
                st.put(h, Span { s: g.s.min(e), e });
            }
            "formattedtext" => {
                let from = match what_of(&v) {
                    Some(What::Range(f) | What::Para(f) | What::Cell(f)) => f,
                    _ => return fault(13),
                };
                let old = st.clip.borrow().clone();
                self.range(m, &from, "copy", a)?;
                let l = std::mem::replace(&mut *st.clip.borrow_mut(), old);
                let new = st.put_paras(g, l)?;
                st.put(h, new);
            }
            "bold" | "italic" | "underline" | "highlightcolorindex" => self.set_font(&Of::Held(h.clone()), n, v)?,
            "font" => match what_of(&v) {
                Some(What::Font(from)) => self.copy_font(&Of::Held(h.clone()), &from)?,
                _ => return fault(13),
            },
            "paragraphformat" => self.set_whole_format(&Of::Held(h.clone()), &v)?,
            "style" => {
                let v = match what_of(&v) {
                    Some(What::Style(..)) => v,
                    _ => m.plain(v)?,
                };
                let (s, id) = st.style(&v)?;
                let spans: Vec<Span> = if st.cells(g) || self.in_table(g) { st.cut(Part::Paras, g).to_vec() } else { vec![st.inside(g)] };
                for g in spans {
                    let (x, y) = st.sides(st.inside(g));
                    let mut ed = st.ed.borrow_mut();
                    let old = (ed.anchor, ed.head);
                    ed.select(x, y);
                    ed.set_style(s, id.as_deref());
                    (ed.anchor, ed.head) = old;
                }
            }
            "case" => {
                let mode = match v.to_i32()? {
                    0 => 1,
                    1 => 2,
                    2 => 3,
                    4 => 0,
                    5 => 4,
                    _ => return fail("Macros in Voffice cannot use this kind of letter case yet"),
                };
                st.change(st.inside(g), |ed| ed.change_case(mode))?;
                st.put(h, g);
            }
            "extendmode" => self.keep(n, v),
            "listformat" | "borders" | "shading" | "characters" | "words" | "paragraphs" => return fault(438),
            _ => self.keep(n, v),
        }
        Ok(())
    }

    /// What Word knows about a place.
    fn information(&self, h: &Rc<Held>, kind: i32) -> Res<Value> {
        let g = self.st.span(h);
        let last = Span::at(if g.empty() { g.s } else { g.e - 1 });
        let table = self.in_table(last);
        Ok(match kind {
            12 => Value::Bool(table),
            13..=18 if !table => Value::Long(-1),
            13 | 14 | 16 | 17 | 15 | 18 => {
                let (t, r1, c1, r2, c2) = self.block(h)?;
                let ed = self.st.ed.borrow();
                let Some(t) = ed.doc.paras[t].table.as_ref() else { return missing() };
                Value::Long(match kind {
                    13 => r1 + 1,
                    14 => r2 + 1,
                    15 => t.rows.len(),
                    16 => c1 + 1,
                    17 => c2 + 1,
                    _ => t.col_count(),
                } as i32)
            }
            2 => Value::Long(self.st.section_ends().iter().position(|e| last.s < *e).unwrap_or(0) as i32 + 1),
            _ => return fail("Macros in Voffice cannot tell pages and lines yet"),
        })
    }

    /// Goes to a bookmark, a table, a section, a heading or a comment.
    pub fn goto(&self, m: &mut Machine, h: &Rc<Held>, a: &Args) -> Res<Value> {
        let st = &self.st;
        let what = plain_at(m, a, 0, "what")?.map_or(Ok(-1), |v| if let Value::Text(_) = v { Ok(-1) } else { v.to_i32() })?;
        let which = int_at(m, a, 1, "which")?.unwrap_or(1);
        let count = int_at(m, a, 2, "count")?.unwrap_or(1);
        let name = text_at(m, a, 3, "name")?;
        let all = Span { s: 0, e: st.total() };
        let places: Vec<u32> = match what {
            -1 => {
                let name = name.or(match a.items.first() {
                    Some(Value::Text(t)) => Some(t.to_string()),
                    _ => None,
                });
                let Some(g) = name.as_deref().and_then(|n| st.bookmark(n)) else { return fault_with(5101, "This bookmark does not exist") };
                return self.went(h, g);
            }
            0 => st.cut(Part::Sections, all).iter().map(|g| g.s).collect(),
            2 => st.cut(Part::Tables, all).iter().map(|g| g.s).collect(),
            3 => st.cut(Part::Lines, all).iter().map(|g| g.s).collect(),
            4 | 5 => {
                let marks = |r: &crate::doc::Run| r.text.chars().all(|c| if what == 4 { crate::doc::notes::is_sup(c) } else { crate::doc::endnotes::is_mark_char(c) }).then_some(());
                st.stretches(all, marks).into_iter().map(|x| x.0.s).collect()
            }
            6 => {
                let l: Vec<usize> = st.ed.borrow().doc.comments.iter().filter_map(|c| c.para).collect();
                st.with(|m| l.iter().filter_map(|p| m.units.get(m.units.partition_point(|u| u.addr.para < *p)).map(|u| u.at)).collect())
            }
            11 => {
                let mut l = Vec::new();
                st.look(all, &mut |p, _, _, _, u| {
                    if p.style.is_heading() {
                        l.push(u.at);
                    }
                    true
                });
                l
            }
            _ => return fail("Macros in Voffice cannot go to pages and to this kind of object yet"),
        };
        let g = st.span(h);
        let i = match which {
            // First and absolute, last, next, previous.
            -1 => places.len() as i64 - 1,
            2 => places.iter().filter(|p| **p <= g.s).count() as i64 + i64::from(count) - 1,
            3 => places.iter().filter(|p| **p < g.s).count() as i64 - i64::from(count),
            _ => i64::from(count) - 1,
        };
        match usize::try_from(i).ok().and_then(|i| places.get(i)) {
            Some(p) => self.went(h, Span::at(*p)),
            None if places.is_empty() => self.went(h, Span::at(g.s)),
            None => self.went(h, Span::at(if i < 0 { places[0] } else { places[places.len() - 1] })),
        }
    }

    fn went(&self, h: &Rc<Held>, g: Span) -> Res<Value> {
        if self.is_sel(h) {
            self.st.left.set(false);
            self.st.put(h, g);
        }
        Ok(self.over(g))
    }

    /// Puts the paragraphs of a range in the order of their text.
    fn sort(&self, g: Span, back: bool) -> Res<()> {
        let st = &self.st;
        if self.in_table(g) {
            return fail("Macros in Voffice sort a table with Table.Sort");
        }
        let units: Vec<_> = st.with(|m| m.touched(st.inside(g)).to_vec());
        let (Some(a), Some(b)) = (units.first(), units.last()) else { return Ok(()) };
        let (lo, hi) = (a.addr.para, b.addr.para + 1);
        let mut l = st.ed.borrow().doc.paras[lo..hi].to_vec();
        if l.iter().any(|p| p.is_block() || p.section_break) {
            return fail("Voffice can sort only paragraphs with text");
        }
        let key = |p: &Para| {
            let t = p.text();
            (number_of(t.trim()), t)
        };
        l.sort_by(|a, b| {
            let (x, y) = (key(a), key(b));
            let o = match (x.0, y.0) {
                (Some(x), Some(y)) => x.total_cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                _ => text_order(&x.1, &y.1, true),
            };
            if back { o.reverse() } else { o }
        });
        let area = Span { s: a.at, e: b.at + b.len };
        st.change(Span { s: area.s, e: area.e - 1 }, |ed| {
            let sel = (ed.anchor, ed.head);
            ed.replace(lo, hi - lo, l, sel, Kind::Other);
        })?;
        Ok(())
    }

    // ---------------------------------------------------------------- one paragraph

    pub fn para(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let g = st.span(h);
        Ok(match n {
            "range" => self.over(g),
            "format" => self.give(What::Format(Of::Held(h.clone()))),
            "style" => return self.range(m, h, n, a),
            "next" | "previous" => {
                let count = int_at(m, a, 0, "count")?.unwrap_or(1);
                let units = st.cut(Part::Paras, Span { s: 0, e: st.total() });
                let i = units.partition_point(|u| u.s <= g.s) as i64 - 1 + if n == "next" { i64::from(count) } else { -i64::from(count) };
                match usize::try_from(i).ok().and_then(|i| units.get(i)) {
                    Some(p) => self.give(What::Para(st.held(*p))),
                    None => Value::Nothing,
                }
            }
            "isstyleseparator" => Value::Bool(false),
            "dropcap" => self.give(What::Quiet("Object")),
            "listnumberoriginal" => return fault(438),
            "outlinepromote" | "outlinedemote" | "outlinedemotetobody" => {
                let mut s = crate::doc::PStyle::Body;
                st.look(g, &mut |p, _, _, _, _| {
                    s = p.style;
                    false
                });
                let to = match (n, s.outline()) {
                    ("outlinepromote", 0) => 1,
                    ("outlinepromote", k) => (k - 1).max(1),
                    ("outlinedemote", k) => (k + 1).min(6),
                    _ => 0,
                };
                self.set_range(m, h, "style", a, Value::Long(-1 - to))?;
                Value::Empty
            }
            "parent" => self.give(What::Doc),
            "selectnumber" | "joinlist" | "separatelist" => return fail(format!("Macros in Voffice cannot use \"Paragraph.{n}\" yet")),
            _ => return self.format(m, &Of::Held(h.clone()), n, a),
        })
    }

    // ---------------------------------------------------------------- the other texts

    /// The stories of the document: its text, and the notes, headers and footers that it has.
    pub fn stories(&self) -> Vec<(i32, Value)> {
        let st = &self.st;
        let mut l = vec![(1, self.over(Span { s: 0, e: st.total() }))];
        let (foot, end) = {
            let d = &st.ed.borrow().doc;
            (!d.footnotes.is_empty(), !d.endnotes.is_empty())
        };
        for (k, on, e) in [(2, foot, false), (3, end, true)] {
            if on {
                l.push((k, self.give(What::Text(Side::Notes(e)))));
            }
        }
        for (story, footer, kind) in [(6, false, 3), (7, false, 1), (8, true, 3), (9, true, 1), (10, false, 2), (11, true, 2)] {
            let first = (0..st.section_ends().len()).find(|s| self.has_head(*s, footer, kind));
            if let Some(s) = first {
                l.push((story, self.give(What::Text(Side::Head(s, footer, kind)))));
            }
        }
        l
    }
}
