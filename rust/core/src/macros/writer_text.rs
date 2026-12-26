//! Texts, cursors and looks of a text document for a macro in LibreOffice Basic: `insertString`, `goRight`, `CharWeight`.

use super::calc::{argb, color, field_of, made, unknown, whole, words, yes, MM};
use super::run::{Args, Machine};
use super::uno::ROOT;
use super::value::*;
use super::word::{fail, style_name, what_of, End, Held, List, Part, Side, Span, What};
use super::word_look::{Of, MIXED};
use super::word_text::Unit;
use super::writer::{later, style_told, uno_of, Kind, New, Uno};
use crate::doc::{Code, Equation, Run};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

/// Points as 1/100 mm.
pub(super) fn millis(v: &Value) -> Value {
    v.to_f64().map_or(Value::Empty, |x| Value::Long((x * MM).round() as i32))
}

/// Word tells the colour with red as its lowest part, LibreOffice with blue. -1 is the automatic colour.
fn color_told(v: &Value) -> Value {
    match v.to_i32() {
        Ok(c) if c >= 0 => Value::Long((c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF),
        _ => Value::Long(-1),
    }
}

pub(super) fn color_for_word(v: &Value) -> Res<Value> {
    let c = v.to_i32()?;
    Ok(Value::Long(if c < 0 { -16_777_216 } else { (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF }))
}

/// The kinds of underline: LibreOffice's number and Word's.
const UNDERLINES: [(i32, i32); 11] = [(0, 0), (1, 1), (2, 3), (3, 4), (5, 7), (6, 7), (7, 9), (8, 10), (9, 11), (10, 11), (12, 6)];
/// The same for the sides of a paragraph: left, right, block, centre, stretched.
const SIDES: [(i32, i32); 5] = [(0, 0), (1, 2), (2, 3), (3, 1), (4, 3)];

fn pair(l: &[(i32, i32)], k: i32, to_word: bool) -> i32 {
    if to_word { l.iter().find(|x| x.0 == k).map_or(1, |x| x.1) } else { l.iter().find(|x| x.1 == k).map_or(1, |x| x.0) }
}

impl Uno {
    // ------------------------------------------------------------ places

    /// The part of the text that an object stands for.
    pub fn held_of(&self, v: &Value) -> Option<Rc<Held>> {
        self.held_in(&uno_of(v)?.kind)
    }

    pub fn held_in(&self, k: &Kind) -> Option<Rc<Held>> {
        let st = &self.st;
        Some(match k {
            Kind::Range(h) | Kind::Cursor(h, _) | Kind::Para(h) | Kind::Portion(h, _) | Kind::Table(h) | Kind::Field(h) | Kind::Picture(h) => h.clone(),
            Kind::Cell(h) => st.held(self.inner(h)),
            Kind::View => st.sel.clone(),
            Kind::Text(h) => st.held(self.area(h.as_ref().map_or(0, |h| st.span(h).s), h.is_some())),
            Kind::Mark(n) => st.held(st.bookmark(n)?),
            Kind::Some(l) => return self.held_of(l.first()?),
            _ => return None,
        })
    }

    /// The text of a cell, without its end.
    pub fn inner(&self, h: &Held) -> Span {
        let g = self.st.span(h);
        Span { s: g.s, e: g.e.max(g.s + 1) - 1 }
    }

    pub fn unit(&self, p: u32) -> Unit {
        self.st.with(|m| m.unit(p.min(m.total.saturating_sub(1))))
    }

    /// The text that a place is in: its cell, or the whole document.
    fn area(&self, p: u32, cell: bool) -> Span {
        if cell {
            if let Some((r, c)) = self.unit(p).addr.cell {
                if let Some(g) = self.st.cell_span(self.unit(p).addr.para, r, c) {
                    return Span { s: g.s, e: g.e - 1 };
                }
            }
        }
        // A table at the start of the document is before the text.
        let s = self.st.with(|m| m.units.iter().find(|u| u.addr.cell.is_none()).map_or(0, |u| u.at));
        Span { s, e: self.st.total().saturating_sub(1) }
    }

    /// The words of the paragraph at a place, as places of the text. A full stop behind a word is a part of it, as in LibreOffice.
    fn words_at(&self, u: &Unit) -> Vec<Span> {
        let t: Vec<char> = self.st.text(u.inner()).chars().collect();
        let is = |i: usize| t.get(i).is_some_and(|c| c.is_alphanumeric() || *c == '_');
        let mut out: Vec<Span> = Vec::new();
        let (mut at, mut start) = (u.at, None);
        for (i, c) in t.iter().enumerate() {
            let inner = matches!(c, '\'' | '\u{2019}' | '.' | ',' | ':') && i > 0 && is(i - 1) && is(i + 1);
            let stop = *c == '.' && start.is_some() && i > 0 && is(i - 1);
            if is(i) || inner && start.is_some() || stop {
                start.get_or_insert(at);
            } else if let Some(s) = start.take() {
                out.push(Span { s, e: at });
            }
            at += c.len_utf16() as u32;
        }
        out.extend(start.map(|s| Span { s, e: at }));
        out
    }

    fn area_of(&self, g: Span) -> Span {
        self.area(g.s, self.unit(g.s).addr.cell.is_some())
    }

    /// The text of a span as LibreOffice gives it: with a line feed between paragraphs.
    pub fn string(&self, g: Span) -> String {
        if g.empty() {
            return String::new();
        }
        let mut out = String::new();
        for u in self.st.with(|m| m.touched(g).to_vec()).into_iter().filter(|u| u.end != End::Row) {
            let k = u.inner();
            let part = Span { s: g.s.max(k.s), e: g.e.min(k.e) };
            if part.s < part.e {
                out.extend(self.st.text(part).chars().filter(|c| *c != '\u{1}').map(|c| if c == '\u{b}' { '\n' } else { c }));
            }
            if g.e > k.e {
                out.push('\n');
            }
        }
        out
    }

    /// Puts a text at the start of a part of the text, or in its place. The object stands behind the new text, or for it.
    pub fn insert(&self, h: &Held, t: &str, absorb: bool) -> Res<Span> {
        let st = &self.st;
        let g = st.span(h);
        let g = Span { e: g.e.min(self.area_of(g).e).max(g.s), ..g };
        let t = t.replace('\n', "\u{b}");
        if absorb {
            // A bookmark around the whole old text goes around the new one, as in LibreOffice.
            let mut marks: Option<Vec<String>> = None;
            if !g.empty() {
                st.each_run(&st.held(g), &mut |r, _| {
                    let l = r.marks.as_deref().cloned().unwrap_or_default();
                    marks = Some(match marks.take() {
                        Some(k) => k.into_iter().filter(|x| l.contains(x)).collect(),
                        None => l,
                    });
                    true
                });
            }
            if g.empty() && !t.is_empty() {
                let mut l = st.points.borrow_mut();
                let at: Vec<String> = l.iter().filter(|p| st.span(&p.1) == g).map(|p| p.0.clone()).collect();
                l.retain(|p| !at.contains(&p.0));
                marks = Some(at);
            }
            let new = st.put_text(g, &t)?;
            st.put(h, new);
            if let Some(l) = marks.filter(|l| !l.is_empty()) {
                let all = Arc::new(l);
                if new.empty() {
                    st.points.borrow_mut().extend(all.iter().map(|n| (n.clone(), st.held(new))));
                } else {
                    st.letters(&st.held(new), &|r, _| r.marks = Some(all.clone()));
                }
            }
            return Ok(new);
        }
        let new = st.put_text(Span::at(g.s), &t)?;
        st.put(h, Span { s: new.e, e: g.e + new.len() });
        Ok(new)
    }

    fn go(&self, h: &Held, left: &Cell<bool>, to: u32, expand: bool) -> bool {
        let st = &self.st;
        let g = st.span(h);
        let area = self.area_of(g);
        let to = to.clamp(area.s, area.e);
        let (fixed, now) = if left.get() { (g.e, g.s) } else { (g.s, g.e) };
        if expand {
            left.set(to < fixed);
            st.put(h, Span::new(fixed, to));
        } else {
            left.set(false);
            st.put(h, Span::at(to));
        }
        to != now
    }

    /// The end of a word or a sentence, without the spaces behind it.
    fn trimmed(&self, g: Span) -> u32 {
        let t = self.st.text(g);
        g.e - t.chars().rev().take_while(|c| matches!(c, ' ' | '\r' | '\u{a0}' | '\u{7}')).count() as u32
    }

    /// The moves that text cursors and the cursor of the window have.
    fn moves(&self, m: &mut Machine, h: &Rc<Held>, left: &Cell<bool>, n: &str, a: &Args) -> Res<Option<Value>> {
        let st = &self.st;
        let g = st.span(h);
        let p = if left.get() { g.s } else { g.e };
        let area = self.area_of(g);
        let part = Part::Sentences;
        let go = |to: u32, expand: bool| Value::Bool(self.go(h, left, to, expand));
        let unit = self.unit(p);
        let shown = |p: u32| st.text(Span { s: p, e: (p + 1).min(st.total()) }).chars().next().is_some_and(|c| !c.is_whitespace());
        Ok(Some(match n {
            "collapsetostart" => {
                go(g.s, false);
                Value::Empty
            }
            "collapsetoend" => {
                go(g.e, false);
                Value::Empty
            }
            "iscollapsed" => Value::Bool(g.empty()),
            "goleft" | "goright" => {
                let (count, expand) = (i64::from(whole(m, a, 0)?), yes(m, a, 1)?);
                let mut to = p;
                let mut left = count;
                while left > 0 && if n == "goright" { to < area.e } else { to > area.s } {
                    to = if n == "goright" { to + 1 } else { to - 1 };
                    // The end of a table row is no place in LibreOffice.
                    left -= i64::from(self.unit(to).end != End::Row);
                }
                go(to, expand);
                Value::Bool(left == 0)
            }
            "goup" | "godown" => {
                let (count, expand) = (whole(m, a, 0)?, yes(m, a, 1)?);
                let line = st.part_at(Part::Lines, p).unwrap_or(Span::at(p));
                let column = p - line.s;
                let (mut to, mut done) = (line, 0);
                while done < count {
                    let next = if n == "godown" { st.part_at(Part::Lines, to.e).filter(|x| x.s > to.s) } else { to.s.checked_sub(1).and_then(|p| st.part_at(Part::Lines, p)) };
                    let Some(next) = next else { break };
                    to = next;
                    done += 1;
                }
                go(if done == 0 { p } else { (to.s + column).min(to.e.max(to.s + 1) - 1) }, expand);
                Value::Bool(done == count)
            }
            "gotostart" | "jumptofirstpage" => {
                go(area.s, yes(m, a, 0)?);
                Value::Bool(true)
            }
            "gotoend" | "jumptolastpage" => {
                go(area.e, yes(m, a, 0)?);
                Value::Bool(true)
            }
            "gotorange" => {
                let Some(to) = self.held_of(a.need(0, "")?) else { return fault(13) };
                let to = st.span(&to);
                if yes(m, a, 1)? {
                    let fixed = if left.get() { g.e } else { g.s };
                    go(if to.s < fixed { to.s } else { to.e }, true);
                } else {
                    left.set(false);
                    st.put(h, to);
                }
                Value::Empty
            }
            "gotostartofline" | "gotoendofline" => {
                let l = st.part_at(Part::Lines, p).unwrap_or(Span::at(p));
                go(if n == "gotostartofline" { l.s } else { l.e.max(l.s + 1) - 1 }, yes(m, a, 0)?);
                Value::Empty
            }
            "isatstartofline" => Value::Bool(st.part_at(Part::Lines, p).is_some_and(|l| l.s == p)),
            "isatendofline" => Value::Bool(st.part_at(Part::Lines, p).is_some_and(|l| l.e == p + 1)),
            "isstartofparagraph" => Value::Bool(unit.at == p),
            "isendofparagraph" => Value::Bool(unit.inner().e == p),
            "gotostartofparagraph" => {
                go(unit.at, yes(m, a, 0)?);
                Value::Bool(true)
            }
            "gotoendofparagraph" => {
                go(unit.inner().e, yes(m, a, 0)?);
                Value::Bool(true)
            }
            "gotonextparagraph" | "gotopreviousparagraph" => {
                let expand = yes(m, a, 0)?;
                let to = st.with(|m| {
                    let i = m.index(unit.at);
                    let same = |u: &&Unit| u.addr.same_story(&unit.addr) || u.addr.cell.is_none() && unit.addr.cell.is_none();
                    if n == "gotonextparagraph" { m.units[i + 1..].iter().find(same).map(|u| u.at) } else { m.units[..i].iter().rev().find(same).map(|u| u.at) }
                });
                if let Some(to) = to {
                    go(to, expand);
                }
                Value::Bool(to.is_some())
            }
            "isstartofword" => Value::Bool(self.words_at(&unit).iter().any(|w| w.s == p)),
            "isendofword" => Value::Bool(self.words_at(&unit).iter().any(|w| w.e == p)),
            "gotostartofword" | "gotoendofword" => {
                let w = self.words_at(&unit).into_iter().find(|w| w.s <= p && (p < w.e || p == w.e && n == "gotostartofword"));
                go(w.map_or(p, |w| if n == "gotostartofword" { w.s } else { w.e }), yes(m, a, 0)?);
                Value::Bool(true)
            }
            "gotonextword" => {
                let next = self.words_at(&unit).into_iter().find(|w| w.s > p).map(|w| w.s).filter(|_| p < unit.inner().e);
                Value::Bool(self.go(h, left, next.unwrap_or(unit.at + unit.len), yes(m, a, 0)?))
            }
            "gotopreviousword" => {
                // From the start of a paragraph it goes to the end of the one before.
                let next = if p == unit.at { p.saturating_sub(1) } else { self.words_at(&unit).into_iter().rev().find(|w| w.s < p).map_or(unit.at, |w| w.s) };
                Value::Bool(self.go(h, left, if next == unit.at { next.saturating_sub(1) } else { next }, yes(m, a, 0)?))
            }
            "isstartofsentence" => Value::Bool(st.part_at(part, p).is_some_and(|w| w.s == p) && shown(p)),
            "isendofsentence" => Value::Bool(p > area.s && st.part_at(part, p - 1).is_some_and(|w| self.trimmed(w) == p) && shown(p - 1)),
            "gotostartofsentence" => {
                let w = st.part_at(part, p).unwrap_or(Span::at(p));
                go(w.s, yes(m, a, 0)?);
                Value::Bool(true)
            }
            "gotoendofsentence" => {
                let w = st.part_at(part, p).unwrap_or(Span::at(p));
                go(self.trimmed(w).max(p), yes(m, a, 0)?);
                Value::Bool(true)
            }
            "gotonextsentence" => {
                let expand = yes(m, a, 0)?;
                let mut to = st.part_at(part, p).map_or(area.e, |w| w.e);
                // The end of a paragraph is no word.
                while to < area.e && self.unit(to).inner().e == to && self.unit(to).len > 1 {
                    to += 1;
                }
                go(to, expand);
                Value::Bool(to < area.e)
            }
            "gotoprevioussentence" => {
                let expand = yes(m, a, 0)?;
                let mut to = p;
                while to > area.s {
                    to = st.part_at(part, to - 1).map_or(area.s, |w| w.s);
                    if shown(to) {
                        break;
                    }
                }
                go(to, expand);
                Value::Bool(to < p)
            }
            "isvisible" => Value::Bool(true),
            "page" | "jumptopage" | "jumptonextpage" | "jumptopreviouspage" | "jumptostartofpage" | "jumptoendofpage" | "screendown" | "screenup" | "position" => return fail("Macros in Voffice cannot tell pages and lines yet"),
            _ => return Ok(None),
        }))
    }

    // ------------------------------------------------------------ the members of a text

    pub fn text_member(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let Some(h) = self.held_in(&self.kind) else { return fault(5) };
        match &self.kind {
            Kind::Cursor(h, left) => {
                if let Some(v) = self.moves(m, h, left, n, a)? {
                    return Ok(v);
                }
            }
            Kind::View => {
                if let Some(v) = self.moves(m, &st.sel, &st.left, n, a)? {
                    return Ok(v);
                }
            }
            _ => {}
        }
        let g = st.span(&h);
        let kind = |s: &str| format!("{ROOT}text.{s}");
        let is_text = matches!(self.kind, Kind::Text(_));
        let inner = if let Kind::Para(_) = self.kind { self.unit(g.s).inner() } else { g };
        // Without a cursor, the call works at the end of the text.
        let place = |a: &Args| -> Res<Rc<Held>> { self.held_of(a.need(0, "")?).map_or_else(|| fault(13), Ok) };
        Ok(match n {
            "string" => Value::text(self.string(inner)),
            "start" => self.over(Span::at(inner.s)),
            "end" => self.over(Span::at(inner.e)),
            "anchor" => self.over(inner),
            "text" => match self.unit(g.s).addr.cell {
                _ if is_text => self.give(self.kind.clone()),
                Some(_) => self.give(Kind::Text(Some(st.held(Span::at(g.s))))),
                None => self.give(Kind::Text(None)),
            },
            "createtextcursor" => self.give(Kind::Cursor(st.held(Span::at(g.s)), Rc::default())),
            "createtextcursorbyrange" => self.give(Kind::Cursor(st.held(st.span(&*place(a)?)), Rc::default())),
            "insertstring" => {
                let to = place(a)?;
                let (t, absorb) = (words(m, a, 1)?, yes(m, a, 2)?);
                self.insert(&to, &t, absorb)?;
                Value::Empty
            }
            "insertcontrolcharacter" => {
                let to = place(a)?;
                let (k, absorb) = (whole(m, a, 1)?, yes(m, a, 2)?);
                let t = match k {
                    0 => "\r",
                    1 => "\n",
                    2 => "\u{2011}",
                    3 => "\u{ad}",
                    4 => "\u{a0}",
                    5 => {
                        let at = self.unit(st.span(&to).s).inner().e;
                        let new = st.put_text(Span::at(at), "\r")?;
                        st.put(&to, Span::at(new.e));
                        return Ok(Value::Empty);
                    }
                    _ => return fault(5),
                };
                self.insert(&to, t, absorb)?;
                Value::Empty
            }
            "inserttextcontent" => {
                let r = a.need(0, "")?.clone();
                let Some(super::writer::Uno { kind: Kind::New(k), .. }) = super::writer::raw(a.need(1, "")?) else { return fail("The object is in the document already, or Voffice cannot insert it") };
                let absorb = yes(m, a, 2)?;
                self.insert_content(m, &r, &k, absorb)?;
                Value::Empty
            }
            "removetextcontent" => {
                let Some(u) = uno_of(a.need(0, "")?) else { return fault(13) };
                self.remove(m, &u.kind)?;
                Value::Empty
            }
            "copytext" | "inserttextcontentbefore" | "inserttextcontentafter" | "removetextcontentbefore" | "removetextcontentafter" | "converttotable" | "inserttextportion" | "appendparagraph" | "finishparagraph" | "sort" => return later(&format!("Text.{n}")),
            "compareregionstarts" | "compareregionends" => {
                let (x, y) = (st.span(&*place(a)?), self.held_of(a.need(1, "")?).map_or_else(|| fault(13), |h| Ok(st.span(&h)))?);
                let (x, y) = if n == "compareregionstarts" { (x.s, y.s) } else { (x.e, y.e) };
                Value::Long(match y.cmp(&x) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                })
            }
            "createenumeration" => self.several(if is_text || !matches!(self.kind, Kind::Para(_)) { self.blocks(if let Kind::Text(None) = self.kind { self.all() } else { g }) } else { self.portions(g) }),
            "createcontentenumeration" => self.several(Vec::new()),
            "haselements" => Value::Bool(true),
            "dispose" if matches!(self.kind, Kind::Para(_)) => {
                self.remove(m, &self.kind)?;
                Value::Empty
            }
            "gettextportiontype" | "textportiontype" => Value::text(if let Kind::Portion(_, t) = self.kind { t } else { "Text" }),
            "textfield" => {
                let l = self.portions(g);
                l.into_iter()
                    .find_map(|v| match uno_of(&v)?.kind {
                        Kind::Portion(h, "TextField") => Some(self.give(Kind::Field(h))),
                        _ => None,
                    })
                    .unwrap_or(Value::Nothing)
            }
            "footnote" => Value::Nothing,
            "texttable" => match self.unit(g.s).addr.cell {
                Some(_) => self.give(Kind::Table(st.held(st.table_span(self.unit(g.s).addr.para)))),
                None => Value::Nothing,
            },
            "cell" => {
                let u = self.unit(g.s).addr;
                match u.cell.and_then(|c| st.cell_span(u.para, c.0, c.1)) {
                    Some(g) => self.give(Kind::Cell(st.held(g))),
                    None => Value::Nothing,
                }
            }
            "supportsservice" => {
                let t = words(m, a, 0)?.to_lowercase();
                Value::Bool(match self.kind {
                    Kind::Para(_) => [kind("paragraph"), kind("textcontent")].contains(&t) || t.starts_with(&format!("{ROOT}style.")),
                    Kind::Text(_) => t == kind("text"),
                    Kind::Portion(..) => t == kind("textportion"),
                    Kind::Cursor(..) | Kind::View => [kind("textcursor"), kind("textrange")].contains(&t),
                    _ => t == kind("textrange"),
                })
            }
            "implementationname" => Value::text(match self.kind {
                Kind::Para(_) => "SwXParagraph",
                Kind::Text(_) => "SwXBodyText",
                Kind::Cursor(..) => "SwXTextCursor",
                Kind::View => "SwXTextViewCursor",
                _ => "SwXTextRange",
            }),
            "setpropertytodefault" => {
                let p = words(m, a, 0)?.to_lowercase();
                self.reset(&h, &p)?;
                Value::Empty
            }
            "setallpropertiestodefault" => {
                self.ask(m, What::Font(Of::Held(h.clone())), "reset", vec![])?;
                self.ask(m, What::Format(Of::Held(h.clone())), "reset", vec![])?;
                Value::Empty
            }
            "getpropertystate" => {
                let p = words(m, a, 0)?.to_lowercase();
                let now = self.look(m, &Of::Held(h.clone()), &p)?;
                let mut style = None;
                st.look(g, &mut |p, _, _, _, _| {
                    style = Some((p.style, p.style_id.clone()));
                    false
                });
                let plain = match style {
                    Some((s, id)) => self.look(m, &Of::Style(s, id), &p)?,
                    None => None,
                };
                Value::Long(match (now, plain) {
                    (Some(Value::Empty), _) => 2,
                    (Some(x), Some(y)) if same(&x, &y) => 1,
                    _ => 0,
                })
            }
            _ => match self.look(m, &Of::Held(h.clone()), n)? {
                Some(v) => v,
                None => match self.word(What::Quiet("TextRange")).kept(n) {
                    Some(v) => v,
                    None => return unknown("TextRange", n),
                },
            },
        })
    }

    pub fn set_text(&self, m: &mut Machine, n: &str, v: Value) -> Res<()> {
        let st = &self.st;
        let Some(h) = self.held_in(&self.kind) else { return fault(5) };
        if n == "string" {
            let v = m.plain(v)?;
            let t = v.to_text()?;
            if let Kind::Para(_) = self.kind {
                let k = st.held(self.unit(st.span(&h).s).inner());
                self.insert(&k, &t, true)?;
                let u = self.unit(st.span(&k).s);
                st.put(&h, u.span());
                return Ok(());
            }
            self.insert(&h, &t, true)?;
            if let Kind::View = self.kind {
                st.left.set(false);
            }
            return Ok(());
        }
        if n == "visible" {
            return Ok(());
        }
        // The look of a paragraph goes over all its letters, also over an empty one.
        let h = if let Kind::Para(_) = self.kind { st.held(self.unit(st.span(&h).s).inner()) } else { h };
        if self.set_look(m, &Of::Held(h), n, v.clone())? {
            return Ok(());
        }
        const QUIET: [&str; 21] = [
            "charlocale", "charlocaleasian", "charlocalecomplex", "charautokerning", "charcontoured", "charshadowed", "charflash", "charrelief", "charescapementheight", "charwordmode", "hyperlinkname", "hyperlinktarget", "unvisitedcharstylename",
            "visitedcharstylename", "charunderlinehascolor", "pagenumberoffset", "paraishyphenation", "paraisnumberingrestart", "numberingstartvalue", "paraishangingpunctuation", "paraisautofirstlineindent",
        ];
        if QUIET.contains(&n) {
            self.word(What::Quiet("TextRange")).keep(n, v);
            return Ok(());
        }
        later(&format!("TextRange.{n}"))
    }

    /// The paragraphs and tables of a part of the text.
    fn blocks(&self, g: Span) -> Vec<Value> {
        let st = &self.st;
        let mut out = Vec::new();
        let mut table = None;
        let in_cell = !matches!(self.kind, Kind::Text(None)) && self.unit(g.s).addr.cell.is_some();
        for u in st.with(|m| m.touched(g).to_vec()) {
            if u.addr.cell.is_some() && !in_cell {
                if table != Some(u.addr.para) {
                    table = Some(u.addr.para);
                    out.push(self.give(Kind::Table(st.held(st.table_span(u.addr.para)))));
                }
            } else if u.end != End::Row {
                out.push(self.give(Kind::Para(st.held(u.span()))));
            }
        }
        out
    }

    /// The parts of a paragraph that have one look.
    fn portions(&self, g: Span) -> Vec<Value> {
        let mut l: Vec<(Span, &'static str)> = Vec::new();
        self.st.look(g, &mut |p, _, _, _, u| {
            let mut at = u.at;
            for r in p.runs.iter().filter(|_| !p.is_block()) {
                let e = at + r.text.encode_utf16().count() as u32;
                let kind = if r.is_object() {
                    "Frame"
                } else if r.code.as_ref().is_some_and(|c| c.ruby_text().is_none()) || r.field.is_some() {
                    "TextField"
                } else if !r.text.is_empty() && r.text.chars().all(crate::doc::notes::is_sup) {
                    "Footnote"
                } else {
                    "Text"
                };
                if e > at {
                    l.push((Span { s: at, e }, kind));
                }
                at = e;
            }
            false
        });
        if l.is_empty() {
            l.push((Span::at(g.s), "Text"));
        }
        l.into_iter().map(|(g, k)| self.give(Kind::Portion(self.st.held(g), k))).collect()
    }

    /// Puts a new object into the text.
    pub fn insert_content(&self, m: &mut Machine, range: &Value, k: &Rc<RefCell<New>>, absorb: bool) -> Res<()> {
        let st = &self.st;
        if k.borrow().live.is_some() {
            return fail("The object is in the document already");
        }
        let service = k.borrow().service.clone();
        let prop = |n: &str| k.borrow().props.iter().find(|p| p.0 == n).map(|p| p.1.clone());
        let told = |n: &str| prop(n).map_or(Ok(String::new()), |v| v.to_text().map(|t| t.to_string()));
        if let Some(Uno { kind: Kind::SideCursor(s, c), .. }) = uno_of(range) {
            let t = match service.as_str() {
                "text.textfield.pagenumber" => crate::doc::notes::PAGE,
                "text.textfield.pagecount" => crate::doc::notes::PAGES,
                _ => return fail("Macros in Voffice can add only page numbers to a header"),
            };
            return self.put_in_side(s, &c, t, absorb);
        }
        let Some(h) = self.held_of(range) else { return fault(13) };
        // A bookmark goes around the text.
        if absorb && service != "text.bookmark" {
            self.insert(&h, "", true)?;
        }
        let g = st.span(&h);
        let word = |g: Span| super::word::thing(st, What::Range(st.held(g)));
        let live = match service.as_str() {
            "text.texttable" => {
                let (r, c) = (prop("rows").map_or(Ok(2), |v| v.to_i32())?, prop("columns").map_or(Ok(2), |v| v.to_i32())?);
                let v = self.ask(m, What::List(List::Part(Part::Tables), st.held(self.all())), "add", vec![word(Span::at(g.s)), Value::Long(r), Value::Long(c), Value::Long(1)])?;
                let Some(What::Table(t)) = what_of(&v) else { return fault(5) };
                self.name_tables(&t)?;
                // The cursor goes behind the table.
                let after = st.table_span(st.table_of(&t)?).e.min(st.total() - 1);
                st.put(&h, Span::at(after));
                Kind::Table(t)
            }
            "text.bookmark" => {
                let mut name = told("name")?;
                if name.is_empty() {
                    name = "Bookmark".into();
                }
                // A second bookmark gets a number.
                let all = st.bookmark_names();
                let base = name.clone();
                let mut i = 0;
                while all.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                    i += 1;
                    name = format!("{base} Copy {i}");
                }
                let name = self.mark_name(&name);
                self.word(What::Doc).mark(name.clone(), g)?;
                Kind::Mark(name)
            }
            "text.footnote" | "text.endnote" => {
                let end = service.ends_with("endnote");
                let t = told("string")?;
                let v = self.ask(m, What::List(List::Notes(end), st.held(self.all())), "add", vec![word(Span::at(g.s)), Value::Missing, Value::text(t)])?;
                let Some(What::Note(end, i)) = what_of(&v) else { return fault(5) };
                st.put(&h, Span::at((g.s + 1).min(st.total() - 1)));
                Kind::Note(end, i)
            }
            "text.textfield.annotation" => {
                self.ask(m, What::List(List::Comments, st.held(self.all())), "add", vec![word(g), Value::text(told("content")?)])?;
                let i = st.ed.borrow().doc.comments.len() - 1;
                if prop("author").is_some() {
                    self.tell(m, What::Comment(i), "author", Value::text(told("author")?))?;
                }
                Kind::Remark(i)
            }
            "text.textfield.url" => {
                let (to, mut t) = (told("url")?, told("representation")?);
                if t.is_empty() {
                    t.clone_from(&to);
                }
                let new = self.insert(&h, &t, false)?;
                let f = st.held(new);
                st.letters(&f, &|r, _| r.link = Some(to.clone()));
                Kind::Field(f)
            }
            s => {
                let (code, xml, t) = match s.trim_start_matches("text.textfield.") {
                    "pagenumber" => ("PAGE", "<text:page-number text:select-page=\"current\">{}</text:page-number>", "1".to_string()),
                    "pagecount" => ("NUMPAGES", "<text:page-count>{}</text:page-count>", "1".to_string()),
                    "datetime" => {
                        let only_time = prop("isdate").is_some_and(|v| matches!(v, Value::Bool(false)));
                        let t = m.builtin("format", &Args::of(vec![Value::Date(now()), Value::text(if only_time { "hh:nn:ss" } else { "mm/dd/yyyy" })]))?.to_text()?.to_string();
                        if only_time { ("TIME", "<text:time>{}</text:time>", t) } else { ("DATE", "<text:date>{}</text:date>", t) }
                    }
                    "filename" => ("FILENAME", "<text:file-name text:display=\"name-and-extension\">{}</text:file-name>", st.name.clone()),
                    "author" => ("AUTHOR", "<text:author-name>{}</text:author-name>", st.ed.borrow().author.clone()),
                    _ => ("TITLE", "<text:title>{}</text:title>", st.name.rsplit_once('.').map_or(st.name.clone(), |x| x.0.to_string())),
                };
                // A field without a text would not be there.
                let t = if t.is_empty() { " ".to_string() } else { t };
                let new = self.insert(&h, &t, false)?;
                let f = st.held(new);
                let word = format!("<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r>");
                let code = Arc::new(Code { instr: code.into(), xml: word, ..Code::default() });
                let own = Arc::new(Equation { xml: xml.replace("{}", &crate::xml::esc(&t)), text: t });
                st.letters(&f, &|r: &mut Run, _| (r.code, r.field) = (Some(code.clone()), Some(own.clone())));
                Kind::Field(f)
            }
        };
        // What the macro set before counts now.
        let u = Uno { kind: live.clone(), ..self.clone() };
        let props = std::mem::take(&mut k.borrow_mut().props);
        k.borrow_mut().live = Some(live);
        if service == "text.texttable" {
            for (n, v) in props.into_iter().filter(|p| !matches!(p.0.as_str(), "rows" | "columns")) {
                u.set_table(m, &n, v)?;
            }
        }
        Ok(())
    }

    /// The name of a bookmark in this file. LibreOffice takes almost any name, a Word file only letters, digits and "_".
    pub fn mark_name(&self, name: &str) -> String {
        let low = self.st.name.to_lowercase();
        if low.ends_with(".docx") || low.ends_with(".docm") || low.ends_with(".doc") {
            return crate::core_more::bookmark_clean(name);
        }
        name.chars().filter(|c| !c.is_control() && !"/\\@*?\";,#".contains(*c)).collect()
    }

    // ------------------------------------------------------------ looks

    /// A property of letters or paragraphs. None: there is no property of this name. An empty value: the parts differ.
    pub fn look(&self, m: &mut Machine, of: &Of, n: &str) -> Res<Option<Value>> {
        let st = &self.st;
        // The names for Asian and other scripts follow the Western ones.
        let n = n.strip_suffix("asian").or_else(|| n.strip_suffix("complex")).unwrap_or(n);
        let mut font = |n: &str| -> Res<Value> {
            let v = self.ask(m, What::Font(of.clone()), n, vec![])?;
            Ok(if v.whole() == Some(i64::from(MIXED)) { Value::Empty } else { v })
        };
        let or = |v: Value, f: &dyn Fn(Value) -> Res<Value>| if matches!(v, Value::Empty) { Ok(v) } else { f(v) };
        if n.starts_with("char") {
            return Ok(Some(match n {
                "charfontname" => or(font("name")?, &|v| Ok(if v.to_text()?.is_empty() { Value::Empty } else { v }))?,
                "charheight" => font("size")?,
                "charweight" => or(font("bold")?, &|v| Ok(Value::Single(if v.to_i32()? != 0 { 150.0 } else { 100.0 })))?,
                "charposture" => or(font("italic")?, &|v| Ok(Value::Long(if v.to_i32()? != 0 { 2 } else { 0 })))?,
                "charunderline" => or(font("underline")?, &|v| Ok(Value::Long(pair(&UNDERLINES, v.to_i32()?, false))))?,
                "charstrikeout" | "charcrossedout" => {
                    let (x, y) = (font("strikethrough")?, font("doublestrikethrough")?);
                    let k = if y.to_i32()? != 0 { 2 } else { i32::from(x.to_i32()? != 0) };
                    if n == "charcrossedout" { Value::Bool(k > 0) } else { Value::Long(k) }
                }
                "charcolor" => or(font("color")?, &|v| Ok(color_told(&v)))?,
                "charbackcolor" | "charhighlight" => {
                    let mut l: Vec<i32> = Vec::new();
                    if let Of::Held(h) = of {
                        st.each_run(h, &mut |r, _| {
                            l.push(r.hl);
                            l.windows(2).all(|w| w[0] == w[1])
                        });
                    }
                    if l.windows(2).any(|w| w[0] != w[1]) { Value::Empty } else { color(l.first().copied().unwrap_or(0) as u32) }
                }
                "charbacktransparent" => Value::Bool(self.look(m, of, "charbackcolor")?.is_some_and(|v| v.whole() == Some(-1))),
                "charescapement" => {
                    let (x, y) = (font("superscript")?, font("subscript")?);
                    if gone(&x) || gone(&y) { Value::Empty } else { Value::Long(if x.to_i32()? != 0 { 33 } else if y.to_i32()? != 0 { -33 } else { 0 }) }
                }
                "charescapementheight" => {
                    let k = self.look(m, of, "charescapement")?.map_or(Ok(0), |v| v.to_i32())?;
                    Value::Long(if k == 0 { 100 } else { 58 })
                }
                "charcasemap" => {
                    let (x, y) = (font("allcaps")?, font("smallcaps")?);
                    Value::Long(if x.to_i32()? != 0 { 1 } else if y.to_i32()? != 0 { 4 } else { 0 })
                }
                "charkerning" => millis(&font("spacing")?),
                "charhidden" => or(font("hidden")?, &|v| Ok(Value::Bool(v.to_i32()? != 0)))?,
                "charstylename" => {
                    let mut l: Vec<String> = Vec::new();
                    if let Of::Held(h) = of {
                        st.each_run(h, &mut |r, _| {
                            l.push(r.more.as_ref().and_then(|m| m.style.as_ref()).map_or(String::new(), |s| s.id.clone()));
                            false
                        });
                    }
                    Value::text(l.pop().unwrap_or_default())
                }
                "charlocale" => match self.word(What::Quiet("TextRange")).kept(n) {
                    Some(v) => v,
                    None => made(m, "locale", &[("language", Value::text("en")), ("country", Value::text("US"))]),
                },
                "charautokerning" | "charcontoured" | "charshadowed" | "charflash" | "charwordmode" => Value::Bool(false),
                "charrelief" | "charscalewidth" => Value::Long(if n == "charrelief" { 0 } else { 100 }),
                "charunderlinecolor" => Value::Long(-1),
                "charunderlinehascolor" => Value::Bool(false),
                _ => return Ok(None),
            }));
        }
        let mut format = |n: &str| -> Res<Value> {
            let v = self.ask(m, What::Format(of.clone()), n, vec![])?;
            Ok(if v.whole() == Some(i64::from(MIXED)) { Value::Empty } else { v })
        };
        Ok(Some(match n {
            "paraadjust" | "paralastlineadjust" => or(format("alignment")?, &|v| Ok(Value::Long(pair(&SIDES, v.to_i32()?, false))))?,
            "paraleftmargin" => or(format("leftindent")?, &|v| Ok(millis(&v)))?,
            "pararightmargin" => or(format("rightindent")?, &|v| Ok(millis(&v)))?,
            "parafirstlineindent" => or(format("firstlineindent")?, &|v| Ok(millis(&v)))?,
            "paratopmargin" => or(format("spacebefore")?, &|v| Ok(millis(&v)))?,
            "parabottommargin" => or(format("spaceafter")?, &|v| Ok(millis(&v)))?,
            "paralinespacing" => {
                let (k, x) = (format("linespacingrule")?, format("linespacing")?);
                if gone(&k) || gone(&x) {
                    return Ok(Some(Value::Empty));
                }
                let (k, x) = (k.to_i32()?, x.to_f64()?);
                let (mode, height) = match k {
                    3 => (1, (x * MM).round()),
                    4 => (3, (x * MM).round()),
                    _ => (0, (x / 12.0 * 100.0).round()),
                };
                made(m, "linespacing", &[("mode", Value::Long(mode)), ("height", Value::Long(height as i32))])
            }
            "parakeeptogether" => or(format("keepwithnext")?, &|v| Ok(Value::Bool(v.to_i32()? != 0)))?,
            "parasplit" => or(format("keeptogether")?, &|v| Ok(Value::Bool(v.to_i32()? == 0)))?,
            "parawidows" | "paraorphans" => or(format("widowcontrol")?, &|v| Ok(Value::Long(if v.to_i32()? != 0 { 2 } else { 0 })))?,
            "parabackcolor" => {
                let v = self.ask(m, What::Shading(of.clone()), "backgroundpatterncolor", vec![])?;
                color_told(&v)
            }
            "parabacktransparent" => Value::Bool(self.look(m, of, "parabackcolor")?.is_some_and(|v| v.whole() == Some(-1))),
            "breaktype" => or(format("pagebreakbefore")?, &|v| Ok(Value::Long(if v.to_i32()? != 0 { 4 } else { 0 })))?,
            "pagedescname" => Value::Empty,
            "outlinelevel" => or(format("outlinelevel")?, &|v| Ok(Value::Long(v.to_i32()? % 10)))?,
            "parastylename" | "paraconditionalstylename" => match of {
                Of::Style(s, id) => Value::text(style_told(*s, id.as_deref())),
                Of::Held(h) => {
                    let mut l: Vec<String> = Vec::new();
                    st.look(st.span(h), &mut |p, _, _, _, _| {
                        l.push(style_told(p.style, p.style_id.as_deref()));
                        l.windows(2).all(|w| w[0] == w[1])
                    });
                    if l.windows(2).any(|w| w[0] != w[1]) { Value::Empty } else { Value::text(l.pop().unwrap_or_default()) }
                }
                _ => return Ok(None),
            },
            "numberingstylename" | "numberingisnumber" | "numberinglevel" | "listlabelstring" => {
                let Of::Held(h) = of else { return Ok(Some(Value::text(""))) };
                let k = self.ask(m, What::ListFormat(h.clone()), "listtype", vec![])?.to_i32()?;
                match n {
                    "numberingisnumber" => Value::Bool(k != 0),
                    "numberinglevel" => Value::Long(self.ask(m, What::ListFormat(h.clone()), "listlevelnumber", vec![])?.to_i32()? - 1),
                    "listlabelstring" => self.ask(m, What::ListFormat(h.clone()), "liststring", vec![])?,
                    _ => Value::text(match k {
                        0 => "",
                        2 => "List 1",
                        _ => "Numbering 123",
                    }),
                }
            }
            "hyperlinkurl" => {
                let mut l: Vec<String> = Vec::new();
                if let Of::Held(h) = of {
                    st.each_run(h, &mut |r, _| {
                        l.push(r.link.clone().unwrap_or_default());
                        l.windows(2).all(|w| w[0] == w[1])
                    });
                }
                if l.windows(2).any(|w| w[0] != w[1]) { Value::Empty } else { Value::text(l.pop().unwrap_or_default()) }
            }
            "leftborder" | "rightborder" | "topborder" | "bottomborder" => self.border(m, of, n)?,
            _ => return Ok(None),
        }))
    }

    /// Whether the property has an effect here.
    pub fn set_look(&self, m: &mut Machine, of: &Of, n: &str, v: Value) -> Res<bool> {
        let st = &self.st;
        if n.starts_with("char") && (n.ends_with("asian") || n.ends_with("complex")) {
            // Letters of other scripts have the look of the Western ones here.
            return Ok(true);
        }
        let on = |v: &Value| -> Res<bool> { Ok(matches!(v, Value::Bool(true)) || v.to_f64()? != 0.0) };
        let mut font = |n: &str, v: Value| self.tell(m, What::Font(of.clone()), n, v).map(|()| true);
        let points = |v: &Value| Ok::<Value, Fault>(Value::Double(v.to_f64()? / MM));
        match n {
            "charfontname" => {
                let t = v.to_text()?;
                // "Arial;Helvetica" is a list, the first one counts.
                return font("name", Value::text(t.split(';').next().unwrap_or("").trim()));
            }
            "charheight" => return font("size", v),
            "charweight" => {
                let b = v.to_f64()? > 105.0;
                return font("bold", Value::Bool(b));
            }
            "charposture" => {
                let b = matches!(v.to_i32()?, 1 | 2);
                return font("italic", Value::Bool(b));
            }
            "charunderline" => {
                let k = pair(&UNDERLINES, v.to_i32()?, true);
                return font("underline", Value::Long(k));
            }
            "charstrikeout" => {
                let k = v.to_i32()?;
                return if k == 2 { font("doublestrikethrough", Value::Bool(true)) } else { font("strikethrough", Value::Bool(k != 0 && k != 3)) };
            }
            "charcrossedout" => {
                let b = on(&v)?;
                return font("strikethrough", Value::Bool(b));
            }
            "charcolor" => {
                let c = color_for_word(&v)?;
                return font("color", c);
            }
            "charescapement" => {
                let k = v.to_i32()?;
                return if k < 0 { font("subscript", Value::Bool(true)) } else { font("subscript", Value::Bool(false)).and(font("superscript", Value::Bool(k > 0))) };
            }
            "charcasemap" => {
                let k = v.to_i32()?;
                font("smallcaps", Value::Bool(k == 4))?;
                return font("allcaps", Value::Bool(k == 1));
            }
            "charkerning" => {
                let x = points(&v)?;
                return font("spacing", x);
            }
            "charhidden" => {
                let b = on(&v)?;
                return font("hidden", Value::Bool(b));
            }
            "charbackcolor" | "charhighlight" | "charbacktransparent" => {
                if n == "charbacktransparent" && !on(&v)? {
                    return Ok(true);
                }
                let c = if n == "charbacktransparent" { 0 } else { argb(&v)? as i32 };
                let Of::Held(h) = of else { return Ok(false) };
                st.letters(h, &|r, _| r.hl = c);
                return Ok(true);
            }
            "hyperlinkurl" => {
                let t = v.to_text()?.to_string();
                let Of::Held(h) = of else { return Ok(false) };
                st.letters(h, &|r, _| r.link = (!t.is_empty()).then(|| t.clone()));
                return Ok(true);
            }
            _ => {}
        }
        let mut format = |n: &str, v: Value| self.tell(m, What::Format(of.clone()), n, v).map(|()| true);
        match n {
            "paraadjust" => {
                let k = pair(&SIDES, v.to_i32()?, true);
                format("alignment", Value::Long(k))
            }
            "paraleftmargin" => format("leftindent", points(&v)?),
            "pararightmargin" => format("rightindent", points(&v)?),
            "parafirstlineindent" => format("firstlineindent", points(&v)?),
            "paratopmargin" => format("spacebefore", points(&v)?),
            "parabottommargin" => format("spaceafter", points(&v)?),
            "paralinespacing" => {
                let part = |n: &str| field_of(&v, n).map_or_else(|| fault(13), |v| v.to_f64());
                let (mode, height) = (part("mode")? as i32, part("height")?);
                let (rule, x) = match mode {
                    0 => (5, height / 100.0 * 12.0),
                    1 => (3, height / MM),
                    3 => (4, height / MM),
                    _ => return fail("Macros in Voffice cannot use this kind of line distance yet"),
                };
                format("linespacingrule", Value::Long(rule))?;
                format("linespacing", Value::Double(x))
            }
            "parakeeptogether" => {
                let b = on(&v)?;
                format("keepwithnext", Value::Bool(b))
            }
            "parasplit" => {
                let b = !on(&v)?;
                format("keeptogether", Value::Bool(b))
            }
            "parawidows" | "paraorphans" => {
                let b = on(&v)?;
                format("widowcontrol", Value::Bool(b))
            }
            "parabackcolor" => {
                let c = color_for_word(&v)?;
                self.tell(m, What::Shading(of.clone()), "backgroundpatterncolor", c)?;
                Ok(true)
            }
            "breaktype" => match v.to_i32()? {
                0 => format("pagebreakbefore", Value::Bool(false)),
                4 => format("pagebreakbefore", Value::Bool(true)),
                _ => fail("Macros in Voffice can put a page break only before a paragraph"),
            },
            // A page style that a paragraph starts means a new page.
            "pagedescname" => {
                let b = !v.to_text()?.is_empty();
                format("pagebreakbefore", Value::Bool(b))
            }
            "parastylename" => {
                let name = v.to_text()?;
                let (s, id) = self.style(&name)?;
                let Of::Held(h) = of else { return Ok(false) };
                self.clear_for_style(h);
                let style = super::word::thing(st, What::Style(s, id));
                self.tell(m, What::Range(h.clone()), "style", style)?;
                Ok(true)
            }
            "numberingstylename" | "numberingisnumber" | "numberinglevel" => {
                let Of::Held(h) = of else { return Ok(false) };
                let l = What::ListFormat(h.clone());
                let now = self.ask(m, l.clone(), "listtype", vec![])?.to_i32()?;
                match n {
                    "numberinglevel" => {
                        let old = self.ask(m, l.clone(), "listlevelnumber", vec![])?.to_i32()? - 1;
                        let to = v.to_i32()?.clamp(0, 9);
                        for _ in 0..(to - old).abs() {
                            self.ask(m, l.clone(), if to > old { "listindent" } else { "listoutdent" }, vec![])?;
                        }
                    }
                    "numberingisnumber" => {
                        if !on(&v)? && now != 0 {
                            self.ask(m, l, "removenumbers", vec![])?;
                        }
                    }
                    _ => {
                        let t = v.to_text()?.to_lowercase();
                        let want = if t.is_empty() || t == "no list" { 0 } else if t.starts_with("list") || t.starts_with("bullet") { 2 } else { 3 };
                        if want == 0 && now != 0 {
                            self.ask(m, l, "removenumbers", vec![])?;
                        } else if want == 2 && now != 2 {
                            self.ask(m, l, "applybulletdefault", vec![])?;
                        } else if want == 3 && (now == 0 || now == 2) {
                            self.ask(m, l, "applynumberdefault", vec![])?;
                        }
                    }
                }
                Ok(true)
            }
            "leftborder" | "rightborder" | "topborder" | "bottomborder" => {
                self.set_border(m, of, n, &v)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// A new style takes the paragraph's own format away, and the look that all its letters have. The look of some letters and
    /// a page break stay.
    fn clear_for_style(&self, h: &Held) {
        self.st.reshape(self.st.span(h), &mut |p, _, _, _| {
            let floats = p.floats().to_vec();
            let old = std::mem::take(p);
            let geo = old.geo.as_deref().map(|g| crate::doc::geo::Geo { list: g.list.clone(), numbered: g.numbered, end_size: g.end_size, frame: g.frame.clone(), rtl: g.rtl, ..Default::default() });
            *p = crate::doc::Para {
                geo: None,
                align: 0,
                indent: 0.0,
                first_line: 0.0,
                before: None,
                after: None,
                keep_next: None,
                keep_lines: None,
                widow: None,
                ..old
            };
            p.set_line(None);
            p.geo = geo.and_then(crate::doc::geo::Geo::packed);
            p.set_floats(floats);
            macro_rules! whole {
                ($($f:ident),*) => { $(
                    if p.runs.iter().all(|r| r.$f == p.runs[0].$f) {
                        p.runs.iter_mut().for_each(|r| r.$f = Default::default());
                    }
                )* };
            }
            if !p.runs.is_empty() {
                whole!(b, i, u, u_style, size, color, font, strike, double_strike, hl, va, spacing, small_caps, caps, off);
            }
        });
    }

    /// Takes one property of the letters or of the paragraphs back to that of the style.
    fn reset(&self, h: &Held, n: &str) -> Res<()> {
        let f: fn(&mut Run) = match n {
            "charweight" => |r| (r.b, r.off) = (false, r.off & !Run::NOT_BOLD),
            "charposture" => |r| (r.i, r.off) = (false, r.off & !Run::NOT_ITALIC),
            "charunderline" => |r| (r.u, r.u_style) = (false, 0),
            "charstrikeout" => |r| (r.strike, r.double_strike) = (false, false),
            "charcolor" => |r| r.color = 0,
            "charbackcolor" | "charhighlight" => |r| r.hl = 0,
            "charheight" => |r| r.size = 0.0,
            "charfontname" => |r| r.font = None,
            "charescapement" | "charescapementheight" => |r| r.va = 0,
            "charkerning" => |r| r.spacing = 0.0,
            "charcasemap" => |r| (r.caps, r.small_caps) = (false, false),
            "charhidden" => |r| r.hidden = false,
            "charstylename" => |r| r.more = None,
            "hyperlinkurl" => |r| r.link = None,
            _ if n.starts_with("char") => return Ok(()),
            _ => return later(&format!("setPropertyToDefault(\"{n}\")")),
        };
        self.st.letters(h, &|r, _| f(r));
        Ok(())
    }

    /// The numbers of Word for the sides of a border property.
    pub fn border_side(n: &str) -> i32 {
        match n.as_bytes().first() {
            Some(b't') => -1,
            Some(b'l') => -2,
            Some(b'b') => -3,
            _ => -4,
        }
    }

    pub fn border(&self, m: &mut Machine, of: &Of, n: &str) -> Res<Value> {
        self.line_at(m, of, Self::border_side(n), "borderline2")
    }

    pub fn line_at(&self, m: &mut Machine, of: &Of, side: i32, record: &str) -> Res<Value> {
        let b = What::Border(of.clone(), side);
        let width = self.ask(m, b.clone(), "linewidth", vec![])?.to_f64()? / 8.0 * MM;
        let c = self.ask(m, b, "color", vec![])?;
        let w = Value::Long(width.round() as i32);
        let Value::Long(c) = color_told(&c) else { return fault(13) };
        Ok(made(m, record, &[("color", Value::Long(c.max(0))), ("outerlinewidth", w.clone()), ("linewidth", w)]))
    }

    pub fn set_border(&self, m: &mut Machine, of: &Of, n: &str, v: &Value) -> Res<()> {
        let b = What::Border(of.clone(), Self::border_side(n));
        let part = |n: &str| field_of(v, n).map_or(Ok(0.0), |v| v.to_f64());
        let one = part("linewidth")?;
        let (inner, outer) = (part("innerlinewidth")?, part("outerlinewidth")?);
        let width = if one > 0.0 { one } else { inner + outer };
        if width <= 0.0 {
            return self.tell(m, b, "linestyle", Value::Long(0));
        }
        let style = match part("linestyle")? as i32 {
            1 => 2,
            2 => 7,
            _ if inner > 0.0 && outer > 0.0 => 7,
            _ => 1,
        };
        let c = color_for_word(&Value::Long(part("color")? as i32))?;
        // Word counts the width in eighths of a point.
        let w = (width / MM * 8.0).round().max(1.0);
        self.tell(m, b.clone(), "linestyle", Value::Long(style))?;
        self.tell(m, b.clone(), "linewidth", Value::Long(w as i32))?;
        self.tell(m, b, "color", c)
    }

    // ------------------------------------------------------------ headers, footers and notes

    fn put_in_side(&self, s: Side, k: &Cell<(usize, usize)>, t: &str, absorb: bool) -> Res<()> {
        let x = self.word(What::Doc);
        let old: Vec<char> = x.side_text(s).chars().collect();
        let (a, b) = k.get();
        let (a, b) = (a.min(b).min(old.len()), a.max(b).min(old.len()));
        let end = if absorb { b } else { a };
        let t = t.replace('\r', "\n");
        let new: String = old[..a].iter().copied().chain(t.chars()).chain(old[end..].iter().copied()).collect();
        x.put_side(s, &new)?;
        let n = t.chars().count();
        k.set(if absorb { (a, a + n) } else { (a + n, b + n) });
        Ok(())
    }

    pub fn side(&self, m: &mut Machine, s: Side, cursor: Option<&Rc<Cell<(usize, usize)>>>, n: &str, a: &Args) -> Res<Value> {
        let x = self.word(What::Doc);
        let all: Vec<char> = x.side_text(s).chars().collect();
        let len = all.len();
        let (from, to) = cursor.map_or((0, len), |k| (k.get().0.min(len), k.get().1.min(len)));
        let (lo, hi) = (from.min(to), from.max(to));
        let at = |a: usize, b: usize| self.give(Kind::SideCursor(s, Rc::new(Cell::new((a, b)))));
        let go = |p: usize, expand: bool| {
            if let Some(k) = cursor {
                k.set((if expand { from } else { p }, p));
            }
            Value::Bool(true)
        };
        let place = |v: &Value| match uno_of(v).map(|u| u.kind) {
            Some(Kind::SideCursor(t, k)) if t == s => Ok(k),
            _ => fail("The place is not in this text"),
        };
        Ok(match n {
            "string" => Value::text(all[lo..hi].iter().collect::<String>()),
            "text" => self.give(Kind::Side(s)),
            "start" => at(lo, lo),
            "end" => at(hi, hi),
            "createtextcursor" => at(0, 0),
            "createtextcursorbyrange" => {
                let k = place(a.need(0, "")?)?.get();
                at(k.0, k.1)
            }
            "insertstring" => {
                let k = place(a.need(0, "")?)?;
                let (t, absorb) = (words(m, a, 1)?, yes(m, a, 2)?);
                self.put_in_side(s, &k, &t, absorb)?;
                Value::Empty
            }
            "insertcontrolcharacter" => {
                let k = place(a.need(0, "")?)?;
                let t = ["\n", "\n", "\u{2011}", "\u{ad}", "\u{a0}", "\n"].get(whole(m, a, 1)?.max(0) as usize).copied().unwrap_or("");
                let absorb = yes(m, a, 2)?;
                self.put_in_side(s, &k, t, absorb)?;
                Value::Empty
            }
            "inserttextcontent" => {
                let r = a.need(0, "")?.clone();
                let Some(Uno { kind: Kind::New(k), .. }) = super::writer::raw(a.need(1, "")?) else { return fault(13) };
                let absorb = yes(m, a, 2)?;
                self.insert_content(m, &r, &k, absorb)?;
                Value::Empty
            }
            "gotostart" | "gotostartofparagraph" if cursor.is_some() => go(0, yes(m, a, 0)?),
            "gotoend" | "gotoendofparagraph" if cursor.is_some() => go(len, yes(m, a, 0)?),
            "goright" if cursor.is_some() => go((to + whole(m, a, 0)?.max(0) as usize).min(len), yes(m, a, 1)?),
            "goleft" if cursor.is_some() => go(to.saturating_sub(whole(m, a, 0)?.max(0) as usize), yes(m, a, 1)?),
            "collapsetostart" => go(lo, false),
            "collapsetoend" => go(hi, false),
            "iscollapsed" => Value::Bool(lo == hi),
            "supportsservice" => Value::Bool(words(m, a, 0)?.to_lowercase() == format!("{ROOT}text.text")),
            _ => return fail(format!("Macros in Voffice cannot use \"{n}\" of a header or a note yet")),
        })
    }

    pub fn set_side(&self, m: &mut Machine, s: Side, cursor: Option<&Rc<Cell<(usize, usize)>>>, n: &str, v: Value) -> Res<()> {
        if n != "string" {
            return fail(format!("Macros in Voffice cannot change \"{n}\" of a header or a note yet"));
        }
        let v = m.plain(v)?;
        let t = v.to_text()?;
        match cursor {
            Some(k) => self.put_in_side(s, k, &t, true),
            None => self.word(What::Doc).put_side(s, &t),
        }
    }
}

/// Whether the parts of the text differ in a property.
fn gone(v: &Value) -> bool {
    matches!(v, Value::Empty)
}

/// Whether two values of a property say the same.
pub(super) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Text(x), y) | (y, Value::Text(x)) => y.to_text().is_ok_and(|y| **x == *y),
        (Value::Fields(x), Value::Fields(y)) => {
            let (x, y) = (x.borrow(), y.borrow());
            x.values.len() == y.values.len() && x.values.iter().zip(&y.values).all(|(a, b)| same(a, b))
        }
        _ => matches!((a.to_f64(), b.to_f64()), (Ok(x), Ok(y)) if x == y),
    }
}

/// The names in Word and here of what a list of styles is asked for.
pub(super) fn is_style(s: crate::doc::PStyle, id: Option<&str>, name: &str) -> bool {
    style_told(s, id).eq_ignore_ascii_case(name) || style_name(s, id).eq_ignore_ascii_case(name)
}
