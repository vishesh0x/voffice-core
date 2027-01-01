//! Fonts, paragraph formats, lines, colours and lists of a document for a macro.

use super::excel::{int_at, plain_at};
use super::excel_look::{to_argb, to_long};
use super::run::{Args, Machine};
use super::value::*;
use super::word::{fail, missing, style_name, what_of, yes, Held, Item, Span, What};
use super::word_find::Finder;
use crate::doc::geo::{self, Geo, LineRule, Rule, Stop, StopKind, TablePlace};
use crate::doc::{lists, Edge, Look, PStyle, Para, Run, Table};
use crate::edit::word::Kind;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// Word's answer when the parts of a range differ.
pub(super) const MIXED: i32 = 9_999_999;
const TOGGLE: i32 = 9_999_998;
const AUTOMATIC: i32 = -16_777_216;

/// What a format belongs to.
#[derive(Clone, Debug)]
pub(super) enum Of {
    Held(Rc<Held>),
    /// The cells of a table that a part of the text covers.
    Cells(Rc<Held>),
    Style(PStyle, Option<String>),
    /// A format that a macro made with New or copied.
    Own(Rc<RefCell<(Run, Para)>>),
    /// The format that a search looks for (false) or puts in.
    Kept(Rc<RefCell<Finder>>, bool),
}

/// The 16 colours that Word counts, from 1.
const COLORS: [u32; 16] = [0x000000, 0x0000FF, 0x00FFFF, 0x00FF00, 0xFF00FF, 0xFF0000, 0xFFFF00, 0xFFFFFF, 0x000080, 0x008080, 0x008000, 0x800080, 0x800000, 0x808000, 0x808080, 0xC0C0C0];

/// The number of the colour that is the nearest one.
fn index_of(argb: i32) -> i32 {
    let part = |c: u32, s: u32| i64::from(c >> s & 0xFF);
    let far = |c: u32| [16, 8, 0].iter().map(|s| (part(c, *s) - part(argb as u32, *s)).pow(2)).sum::<i64>();
    COLORS.iter().enumerate().min_by_key(|(_, c)| far(**c)).map_or(0, |(i, _)| i as i32 + 1)
}

fn color_of(v: &Value) -> Res<i32> {
    let c = v.to_i32()?;
    Ok(if c == AUTOMATIC { 0 } else { to_argb(c) as i32 })
}

fn color_at(i: i32) -> i32 {
    usize::try_from(i64::from(i) - 1).ok().and_then(|i| COLORS.get(i)).map_or(0, |c| (0xFF00_0000 | c) as i32)
}

fn told(c: i32) -> Value {
    Value::Long(if c == 0 { AUTOMATIC } else { to_long(c as u32) })
}

/// Word keeps lengths in twentieths of a point.
fn twips(v: f64) -> f32 {
    ((v * 20.0).round() / 20.0) as f32
}

/// The kinds of underline: Word's number, and that of `Run::u_style`.
const UNDERLINES: [(i32, i32); 11] = [(1, 0), (2, 0), (3, 1), (4, 2), (6, 0), (7, 4), (9, 4), (10, 4), (11, 3), (27, 3), (43, 3)];

pub(super) fn font_value(r: &Run, l: &Look, n: &str) -> Res<Value> {
    Ok(match n {
        "" | "name" | "nameascii" | "nameother" | "namefareast" | "namebi" => Value::text(r.font.clone().unwrap_or_else(|| l.font.clone())),
        "size" | "sizebi" => Value::Single(if r.size > 0.0 { r.size } else { l.size_pt }),
        "bold" | "boldbi" => yes(r.bold(l)),
        "italic" | "italicbi" => yes(r.italic(l)),
        "underline" => Value::Long(if r.u { UNDERLINES.iter().find(|u| u.1 == r.u_style).map_or(1, |u| u.0) } else { 0 }),
        "color" => told(if r.color != 0 { r.color } else { l.color }),
        "colorindex" => Value::Long(match if r.color != 0 { r.color } else { l.color } {
            0 => 0,
            c => index_of(c),
        }),
        "highlightcolorindex" => Value::Long(if r.hl == 0 { 0 } else { index_of(r.hl) }),
        "strikethrough" => yes(r.strike && !r.double_strike),
        "doublestrikethrough" => yes(r.double_strike),
        "superscript" => yes(r.va == 1),
        "subscript" => yes(r.va == 2),
        "smallcaps" => yes(r.small_caps),
        "allcaps" => yes(r.caps),
        "hidden" => yes(r.hidden),
        "spacing" => Value::Single(r.spacing),
        "scaling" => Value::Long(100),
        "underlinecolor" | "diacriticcolor" => Value::Long(AUTOMATIC),
        "position" | "kerning" | "shadow" | "outline" | "emboss" | "engrave" | "animation" | "ligatures" | "emphasismark" | "disablecharacterspacegrid" => Value::Long(0),
        _ => return fault(438),
    })
}

/// A change of the letters. None: the member has no effect here.
fn font_change(n: &str, v: &Value) -> Res<Option<Box<dyn Fn(&mut Run, &Look)>>> {
    let on = |v: &Value| -> Res<bool> { Ok(matches!(v, Value::Bool(true)) || v.to_i32()? != 0) };
    macro_rules! make {
        ($f:expr) => {
            Some(Box::new($f) as Box<dyn Fn(&mut Run, &Look)>)
        };
    }
    Ok(match n {
        "" | "name" | "nameascii" => {
            let f = v.to_text()?.to_string();
            make!(move |r: &mut Run, l: &Look| r.font = (f != l.font).then(|| f.clone()))
        }
        "nameother" | "namefareast" | "namebi" | "sizebi" | "boldbi" | "italicbi" => None,
        "size" => {
            let s = v.to_f64()?;
            if !(1.0..=1638.0).contains(&s) {
                return fail("The size of a font is from 1 to 1638 points");
            }
            let s = ((s * 2.0).round() / 2.0) as f32;
            make!(move |r: &mut Run, l: &Look| r.size = if s == l.size_pt { 0.0 } else { s })
        }
        "bold" => {
            let b = on(v)?;
            make!(move |r: &mut Run, l: &Look| (r.b, r.off) = (b && !l.bold, if b || !l.bold { r.off & !Run::NOT_BOLD } else { r.off | Run::NOT_BOLD }))
        }
        "italic" => {
            let b = on(v)?;
            make!(move |r: &mut Run, l: &Look| (r.i, r.off) = (b && !l.italic, if b || !l.italic { r.off & !Run::NOT_ITALIC } else { r.off | Run::NOT_ITALIC }))
        }
        "underline" => {
            let k = if matches!(v, Value::Bool(true)) { 1 } else { v.to_i32()? };
            let s = UNDERLINES.iter().find(|u| u.0 == k).map_or(0, |u| u.1);
            make!(move |r: &mut Run, _: &Look| (r.u, r.u_style) = (k != 0, s))
        }
        "color" | "colorindex" | "themecolor" | "textcolor" => {
            let c = if n == "colorindex" { color_at(v.to_i32()?) } else { color_of(v)? };
            // The colour of the letters where the style has another one is black by itself.
            make!(move |r: &mut Run, l: &Look| r.color = if c == 0 && l.color != 0 { 0xFF00_0000u32 as i32 } else if c == l.color { 0 } else { c })
        }
        "highlightcolorindex" => {
            let c = color_at(v.to_i32()?);
            make!(move |r: &mut Run, _: &Look| r.hl = c)
        }
        "strikethrough" => {
            let b = on(v)?;
            make!(move |r: &mut Run, _: &Look| (r.strike, r.double_strike) = (b, false))
        }
        "doublestrikethrough" => {
            let b = on(v)?;
            make!(move |r: &mut Run, _: &Look| (r.strike, r.double_strike) = (r.strike && !b, b))
        }
        "superscript" | "subscript" => {
            let (b, k) = (on(v)?, if n == "superscript" { 1 } else { 2 });
            make!(move |r: &mut Run, _: &Look| r.va = if b { k } else if r.va == k { 0 } else { r.va })
        }
        "smallcaps" => {
            let b = on(v)?;
            make!(move |r: &mut Run, _: &Look| (r.small_caps, r.caps) = (b, r.caps && !b))
        }
        "allcaps" => {
            let b = on(v)?;
            make!(move |r: &mut Run, _: &Look| (r.caps, r.small_caps) = (b, r.small_caps && !b))
        }
        "hidden" => {
            let b = on(v)?;
            make!(move |r: &mut Run, _: &Look| r.hidden = b)
        }
        "spacing" => {
            let s = twips(v.to_f64()?).clamp(-100.0, 1584.0);
            make!(move |r: &mut Run, _: &Look| r.spacing = s)
        }
        "scaling" | "underlinecolor" | "diacriticcolor" | "position" | "kerning" | "shadow" | "outline" | "emboss" | "engrave" | "animation" | "ligatures" | "emphasismark" | "contextualalternates" | "numberform" | "numberspacing"
        | "stylisticset" | "disablecharacterspacegrid" => None,
        _ => return fault(438),
    })
}

/// The names of the members that a copy of a font takes over.
const FONT: [&str; 14] = ["name", "size", "bold", "italic", "underline", "color", "strikethrough", "doublestrikethrough", "superscript", "subscript", "smallcaps", "allcaps", "hidden", "spacing"];

fn geo_of(p: &mut Para) -> &mut Geo {
    Arc::make_mut(p.geo.get_or_insert_with(Default::default))
}

/// How high a line is, as Word tells it: its rule and the points.
fn line_of(p: &Para, l: &Look) -> (i32, f32) {
    let at = geo::place(p, l);
    match at.line {
        Some(LineRule::AtLeast(v)) => (3, v),
        Some(LineRule::Exact(v)) => (4, v),
        None => {
            let k = [(1.0, 0), (1.5, 1), (2.0, 2)].iter().find(|x| x.0 == at.spacing).map_or(5, |x| x.1);
            (k, at.spacing * 12.0)
        }
    }
}

pub(super) fn format_value(p: &Para, l: &Look, n: &str) -> Res<Value> {
    let at = geo::place(p, l);
    let keeps = p.keeps(l);
    Ok(match n {
        "alignment" => Value::Long(p.align.max(0)),
        "leftindent" => Value::Single(at.left),
        "rightindent" => Value::Single(at.right),
        "firstlineindent" => Value::Single(at.first),
        "spacebefore" => Value::Single(p.before.unwrap_or(l.before)),
        "spaceafter" => Value::Single(p.after.unwrap_or(l.after)),
        "linespacing" => Value::Single(line_of(p, l).1),
        "linespacingrule" => Value::Long(line_of(p, l).0),
        "keepwithnext" => yes(keeps.0),
        "keeptogether" => yes(keeps.1),
        "widowcontrol" => yes(keeps.2),
        "pagebreakbefore" => yes(p.page_break && !p.col_break),
        "nolinenumber" => yes(p.no_line_numbers || l.no_line_numbers),
        "outlinelevel" => Value::Long(match p.style.outline() {
            0 => 10,
            k => k,
        }),
        "readingorder" => Value::Long(i32::from(at.rtl != Some(true))),
        _ => return fault(438),
    })
}

type Change = Box<dyn Fn(&mut Para, &Look)>;

fn format_change(n: &str, v: &Value) -> Res<Option<Change>> {
    let on = |v: &Value| -> Res<bool> { Ok(matches!(v, Value::Bool(true)) || v.to_i32()? != 0) };
    macro_rules! make {
        ($f:expr) => {
            Some(Box::new($f) as Change)
        };
    }
    let length = |v: &Value| -> Res<f32> {
        let x = v.to_f64()?;
        if x.abs() <= 1584.0 { Ok(twips(x)) } else { fail("The length is from -1584 to 1584 points") }
    };
    Ok(match n {
        "alignment" => {
            let k = v.to_i32()?;
            // The other kinds of "both sides" are for Asian text.
            let k = if (0..=3).contains(&k) { k } else { 3 };
            make!(move |p: &mut Para, _: &Look| p.align = k)
        }
        "leftindent" => {
            let x = length(v)?;
            make!(move |p: &mut Para, _: &Look| {
                p.indent = x;
                geo_of(p).left = Some(x);
            })
        }
        "rightindent" => {
            let x = length(v)?;
            make!(move |p: &mut Para, _: &Look| geo_of(p).right = Some(x))
        }
        "firstlineindent" => {
            let x = length(v)?;
            make!(move |p: &mut Para, _: &Look| {
                p.first_line = x;
                geo_of(p).first = Some(x);
            })
        }
        "spacebefore" | "spaceafter" => {
            let x = length(v)?.max(0.0);
            let before = n == "spacebefore";
            make!(move |p: &mut Para, _: &Look| if before { p.before = Some(x) } else { p.after = Some(x) })
        }
        "linespacingrule" => {
            let k = v.to_i32()?;
            make!(move |p: &mut Para, l: &Look| {
                let (_, now) = line_of(p, l);
                match k {
                    0..=2 => p.set_line(Some([1.0, 1.5, 2.0][k as usize])),
                    3 => geo_of(p).line = Some(LineRule::AtLeast(now)),
                    4 => geo_of(p).line = Some(LineRule::Exact(now)),
                    _ => p.set_line(Some(now / 12.0)),
                }
            })
        }
        "linespacing" => {
            let x = v.to_f64()?;
            if !(0.7..=1584.0).contains(&x) {
                return fail("The height of a line is from 0.7 to 1584 points");
            }
            make!(move |p: &mut Para, l: &Look| match line_of(p, l).0 {
                3 => geo_of(p).line = Some(LineRule::AtLeast(twips(x))),
                4 => geo_of(p).line = Some(LineRule::Exact(twips(x))),
                _ => p.set_line(Some(((x / 12.0 * 240.0).round() / 240.0) as f32)),
            })
        }
        "keepwithnext" => {
            let b = on(v)?;
            make!(move |p: &mut Para, l: &Look| p.keep_next = (b != l.keep_next).then_some(b))
        }
        "keeptogether" => {
            let b = on(v)?;
            make!(move |p: &mut Para, l: &Look| p.keep_lines = (b != l.keep_lines).then_some(b))
        }
        "widowcontrol" => {
            let b = on(v)?;
            make!(move |p: &mut Para, l: &Look| p.widow = (b != l.widow).then_some(b))
        }
        "pagebreakbefore" => {
            let b = on(v)?;
            make!(move |p: &mut Para, _: &Look| (p.page_break, p.col_break) = (b, false))
        }
        "nolinenumber" => {
            let b = on(v)?;
            make!(move |p: &mut Para, _: &Look| p.no_line_numbers = b)
        }
        "readingorder" => {
            let b = v.to_i32()? == 0;
            make!(move |p: &mut Para, _: &Look| geo_of(p).rtl = Some(b))
        }
        "outlinelevel" | "spacebeforeauto" | "spaceafterauto" | "hyphenation" | "characterunitleftindent" | "characterunitrightindent" | "characterunitfirstlineindent" | "lineunitbefore" | "lineunitafter" | "mirrorindents"
        | "textboxtightwrap" | "collapsedbydefault" | "autoadjustrightindent" | "disablelineheightgrid" | "fareastlinebreakcontrol" | "wordwrap" | "hangingpunctuation" | "halfwidthpunctuationontopofline"
        | "addspacebetweenfareastandalpha" | "addspacebetweenfareastanddigit" | "baselinealignment" => None,
        _ => return fault(438),
    })
}

/// A paragraph with everything that shows said on it, so that it can go to one with another style.
fn spoken(p: &Para, l: &Look) -> Para {
    let at = geo::place(p, l);
    let keeps = p.keeps(l);
    let mut out = Para { align: p.align, before: Some(p.before.unwrap_or(l.before)), after: Some(p.after.unwrap_or(l.after)), line: Some(at.spacing), indent: at.left, first_line: at.first, page_break: p.page_break, ..Para::default() };
    (out.keep_next, out.keep_lines, out.widow) = (Some(keeps.0), Some(keeps.1), Some(keeps.2));
    let own = |r: Rule| (r.width > 0.0).then_some(r);
    out.geo = Geo { left: Some(at.left), first: Some(at.first), right: Some(at.right), stops: at.stops, line: at.line, rules: at.rules.map(own), shade: (at.shade != 0).then_some(at.shade), ..Default::default() }.packed();
    out
}

/// Gives a paragraph the format of another one.
fn take(p: &mut Para, from: &Para) {
    (p.align, p.before, p.after, p.line, p.indent, p.first_line, p.page_break) = (from.align, from.before, from.after, from.line, from.indent, from.first_line, from.page_break);
    (p.keep_next, p.keep_lines, p.widow) = (from.keep_next, from.keep_lines, from.widow);
    let f = from.geo.as_deref().cloned().unwrap_or_default();
    let g = geo_of(p);
    (g.left, g.first, g.right, g.stops, g.line, g.rules, g.shade) = (f.left.or(Some(from.indent)), f.first.or(Some(from.first_line)), f.right, f.stops, f.line, f.rules, f.shade);
}

/// The sides in Word's numbers from -1: top, left, bottom, right.
const SIDES: [usize; 4] = [geo::TOP, geo::LEFT, geo::BOTTOM, geo::RIGHT];

/// One line: how wide, its colour and its kind (0 one line, 1 double, 2 dashed, 3 dotted).
type Line = (f32, i32, u8);

/// The place of a table that has none yet, with the room that its cells have now.
pub(super) fn place_of(t: &mut Table) -> &mut TablePlace {
    let pad = t.cell_pad;
    Arc::make_mut(t.place.get_or_insert_with(|| Arc::new(TablePlace { pads: [pad; 4], ..Default::default() })))
}

impl Item {
    /// The one value that all parts have, or the answer for parts that differ.
    fn same(l: &[Value], mixed: Value) -> Value {
        let text = |v: &Value| v.to_text().map(|t| t.to_string()).unwrap_or_default();
        match l.split_first() {
            Some((a, rest)) if rest.iter().all(|b| text(a) == text(b)) => a.clone(),
            Some(_) => mixed,
            None => Value::Empty,
        }
    }

    pub fn font(&self, m: &mut Machine, of: &Of, n: &str) -> Res<Value> {
        let _ = m;
        match n {
            "duplicate" => return Ok(self.give(What::Font(Of::Own(Rc::new(RefCell::new((self.font_of(of), Para::default()))))))),
            "reset" => {
                if let Of::Held(h) | Of::Cells(h) = of {
                    self.st.letters(h, &|r, _| {
                        let r0 = std::mem::take(r);
                        let Run { text, rev, by, link, math, field, control, object, art, code, marks, .. } = r0;
                        *r = Run { text, rev, by, link, math, field, control, object, art, code, marks, ..Run::default() };
                    });
                }
                return Ok(Value::Empty);
            }
            "grow" | "shrink" => {
                let v = self.font(m, of, "size")?.to_f64()?;
                const STEPS: [f64; 16] = [8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 36.0, 48.0, 72.0];
                let to = if n == "grow" { STEPS.iter().find(|s| **s > v) } else { STEPS.iter().rev().find(|s| **s < v) };
                if let (Some(to), true) = (to, v < 2000.0) {
                    self.set_font(of, "size", Value::Double(*to))?;
                }
                return Ok(Value::Empty);
            }
            "borders" => return Ok(self.give(What::Borders(of.clone()))),
            "shading" => return Ok(self.give(What::Shading(of.clone()))),
            _ => {}
        }
        match of {
            Of::Held(h) | Of::Cells(h) => {
                let mut l: Vec<Value> = Vec::new();
                let mut bad = None;
                self.st.each_run(h, &mut |r, look| match font_value(r, look, n) {
                    Ok(v) => {
                        let new = l.first().is_none_or(|a| matches!(Self::same(&[a.clone(), v.clone()], Value::Empty), Value::Empty));
                        if new {
                            l.push(v);
                        }
                        l.len() < 2
                    }
                    Err(e) => {
                        bad = Some(e);
                        false
                    }
                });
                match bad {
                    Some(e) => self.kept(n).map_or(Err(e), Ok),
                    None if matches!(n, "" | "name" | "nameascii") => Ok(Self::same(&l, Value::text(""))),
                    None => match (l.len(), self.kept(n)) {
                        // What has no effect here tells what the macro put in.
                        (_, Some(v)) if font_change(n, &v).is_ok_and(|c| c.is_none()) => Ok(v),
                        _ => Ok(Self::same(&l, Value::Long(MIXED))),
                    },
                }
            }
            Of::Style(s, id) => font_value(&Run::default(), &self.style_look(*s, id.as_deref()), n),
            Of::Own(o) => font_value(&o.borrow().0, &Look::default(), n),
            Of::Kept(f, to) => Ok(f.borrow().looks(*to).iter().find(|x| x.0 == n && !x.2).map_or(Value::Long(MIXED), |x| x.1.clone())),
        }
    }

    /// The format of the first letters.
    fn font_of(&self, of: &Of) -> Run {
        let plain = Look::default();
        let mut out = Run::default();
        let full = |r: &Run, l: &Look| Run {
            font: Some(r.font.clone().unwrap_or_else(|| l.font.clone())),
            size: if r.size > 0.0 { r.size } else { l.size_pt },
            b: r.bold(l),
            i: r.italic(l),
            color: if r.color != 0 { r.color } else { l.color },
            u: r.u,
            u_style: r.u_style,
            strike: r.strike,
            double_strike: r.double_strike,
            va: r.va,
            small_caps: r.small_caps,
            caps: r.caps,
            hidden: r.hidden,
            spacing: r.spacing,
            ..Default::default()
        };
        match of {
            Of::Held(h) | Of::Cells(h) => self.st.each_run(h, &mut |r, l| {
                out = full(r, l);
                false
            }),
            Of::Style(s, id) => out = full(&out, &self.style_look(*s, id.as_deref())),
            Of::Own(o) => out = full(&o.borrow().0, &plain),
            Of::Kept(..) => {}
        }
        out
    }

    pub fn copy_font(&self, to: &Of, from: &Of) -> Res<()> {
        let r = self.font_of(from);
        for n in FONT {
            self.set_font(to, n, font_value(&r, &Look::default(), n)?)?;
        }
        Ok(())
    }

    pub fn set_font(&self, of: &Of, n: &str, v: Value) -> Res<()> {
        if let (Of::Kept(f, to), false) = (of, v.is_object()) {
            font_change(n, &v)?;
            f.borrow_mut().put_look(*to, n, v, false);
            return Ok(());
        }
        let v = match v.whole() {
            Some(k) if k == i64::from(TOGGLE) => {
                let now = match of {
                    Of::Held(h) | Of::Cells(h) => {
                        let mut all = true;
                        self.st.each_run(h, &mut |r, l| {
                            all = font_value(r, l, n).is_ok_and(|v| v.to_i32().is_ok_and(|x| x != 0));
                            all
                        });
                        all
                    }
                    _ => false,
                };
                Value::Bool(!now)
            }
            Some(k) if k == i64::from(MIXED) => return Ok(()),
            _ => v,
        };
        let Some(f) = font_change(n, &v)? else {
            self.keep(n, v);
            return Ok(());
        };
        match of {
            Of::Held(h) | Of::Cells(h) => self.st.letters(h, &*f),
            Of::Own(o) => f(&mut o.borrow_mut().0, &Look::default()),
            Of::Style(s, id) => {
                let mut r = Run::default();
                f(&mut r, &Look { font: String::new(), size_pt: 0.0, ..Default::default() });
                let n = n.to_string();
                self.change_style(*s, id.as_deref(), &move |l| match n.as_str() {
                    "" | "name" | "nameascii" => l.font = r.font.clone().unwrap_or_default(),
                    "size" => l.size_pt = r.size,
                    "bold" => l.bold = r.b,
                    "italic" => l.italic = r.i,
                    "color" | "colorindex" => l.color = r.color,
                    _ => {}
                });
            }
            Of::Kept(..) => {}
        }
        Ok(())
    }

    // ---------------------------------------------------------------- styles

    fn style_look(&self, s: PStyle, id: Option<&str>) -> Look {
        let ed = self.st.ed.borrow();
        let p = Para { style: s, style_id: id.map(Into::into), ..Para::default() };
        ed.doc.looks.of(&p)
    }

    /// Changes the look of a style. Styles that stand on it keep theirs.
    fn change_style(&self, s: PStyle, id: Option<&str>, f: &dyn Fn(&mut Look)) {
        let name = style_name(s, id);
        self.st.ed.borrow_mut().set_rest(Kind::Other, |d| {
            let l = &mut d.looks;
            if id.is_none() || name != style_name(PStyle::Body, id) || s != PStyle::Body {
                match l.by_style.iter_mut().find(|x| x.0 == s) {
                    Some(x) => f(&mut x.1),
                    None => {
                        let mut k = l.body();
                        f(&mut k);
                        l.by_style.push((s, k));
                    }
                }
            }
            for x in l.by_id.iter_mut().filter(|x| Some(x.0.as_str()) == id || style_name(PStyle::Body, Some(&x.0)) == name) {
                f(&mut x.1);
            }
            if let Some(id) = id.filter(|i| l.id(i).is_none()) {
                let mut k = l.body();
                f(&mut k);
                l.by_id.push((id.into(), k));
            }
        });
    }

    // ---------------------------------------------------------------- paragraphs

    pub fn format(&self, m: &mut Machine, of: &Of, n: &str, a: &Args) -> Res<Value> {
        let set = |n: &str, v: Value| self.change_paras(of, n, v).map(|()| Value::Empty);
        match n {
            "borders" => {
                let l = self.give(What::Borders(of.clone()));
                return if a.is_empty() { Ok(l) } else { m.member(&l, "", a) };
            }
            "shading" => return Ok(self.give(What::Shading(of.clone()))),
            "tabstops" => {
                let l = self.give(What::Stops(of.clone()));
                return if a.is_empty() { Ok(l) } else { m.member(&l, "", a) };
            }
            "space1" => return set("linespacingrule", Value::Long(0)),
            "space15" => return set("linespacingrule", Value::Long(1)),
            "space2" => return set("linespacingrule", Value::Long(2)),
            "openup" => return set("spacebefore", Value::Long(12)),
            "closeup" => return set("spacebefore", Value::Long(0)),
            "openorcloseup" => {
                let now = self.format(m, of, "spacebefore", a)?.to_f64()?;
                return set("spacebefore", Value::Long(if now > 0.0 { 0 } else { 12 }));
            }
            "tabindent" => {
                let k = f64::from(int_at(m, a, 0, "count")?.unwrap_or(1));
                let now = self.format(m, of, "leftindent", &Args::default())?.to_f64()?;
                return set("leftindent", Value::Double(now + 36.0 * k));
            }
            "tabhangingindent" => {
                let k = f64::from(int_at(m, a, 0, "count")?.unwrap_or(1));
                set("leftindent", Value::Double(36.0 * k))?;
                return set("firstlineindent", Value::Double(-36.0 * k));
            }
            "reset" => {
                let looks = self.st.ed.borrow().doc.looks.clone();
                if let Of::Held(h) | Of::Cells(h) = of {
                    self.st.reshape(self.st.span(h), &mut |p, _, _, _| {
                        let align = looks.of(p).align.max(0);
                        let floats = p.floats().to_vec();
                        let g = p.geo.as_deref().cloned().unwrap_or_default();
                        take(p, &Para { align, ..Para::default() });
                        p.geo = Geo { list: g.list, numbered: g.numbered, end_size: g.end_size, frame: g.frame, rtl: g.rtl, ..Default::default() }.packed();
                        p.set_floats(floats);
                    });
                }
                return Ok(Value::Empty);
            }
            "duplicate" => return Ok(self.give(What::Format(Of::Own(Rc::new(RefCell::new((Run::default(), self.format_of(of)))))))),
            "style" => {
                if let Of::Held(h) | Of::Cells(h) = of {
                    return self.range(m, h, n, a);
                }
            }
            _ => {}
        }
        // What has no effect here tells what the macro put in.
        let quiet = |n: &str| {
            Ok(match n {
                "hyphenation" | "wordwrap" | "autoadjustrightindent" => yes(true),
                "characterunitleftindent" | "characterunitrightindent" | "characterunitfirstlineindent" | "lineunitbefore" | "lineunitafter" => Value::Single(0.0),
                "spacebeforeauto" | "spaceafterauto" | "mirrorindents" | "textboxtightwrap" | "collapsedbydefault" | "disablelineheightgrid" => Value::Long(0),
                _ => return fault(438),
            })
        };
        if let Some(v) = self.kept(n).filter(|_| format_change(n, &Value::Long(0)).is_ok_and(|c| c.is_none())) {
            if n != "outlinelevel" {
                return Ok(v);
            }
        }
        match of {
            Of::Held(h) | Of::Cells(h) => {
                let mut l: Vec<Value> = Vec::new();
                self.st.look(self.st.span(h), &mut |p, look, _, _, _| {
                    match format_value(p, look, n) {
                        Ok(v) => l.push(v),
                        Err(_) => return false,
                    }
                    l.len() < 3 || !matches!(Self::same(&l, Value::Empty), Value::Empty)
                });
                if l.is_empty() { quiet(n) } else { Ok(Self::same(&l, Value::Long(MIXED))) }
            }
            Of::Style(s, id) => {
                let l = self.style_look(*s, id.as_deref());
                format_value(&Para { style: *s, align: l.align, ..Para::default() }, &l, n).or_else(|_| quiet(n))
            }
            Of::Own(o) => format_value(&o.borrow().1, &Look::default(), n).or_else(|_| quiet(n)),
            Of::Kept(f, to) => Ok(f.borrow().looks(*to).iter().find(|x| x.0 == n && x.2).map_or(Value::Long(MIXED), |x| x.1.clone())),
        }
    }

    fn format_of(&self, of: &Of) -> Para {
        let mut out = Para::default();
        match of {
            Of::Held(h) | Of::Cells(h) => self.st.look(self.st.span(h), &mut |p, l, _, _, _| {
                out = spoken(p, l);
                false
            }),
            Of::Style(s, id) => {
                let l = self.style_look(*s, id.as_deref());
                out = spoken(&Para { style: *s, align: l.align.max(0), ..Para::default() }, &l);
            }
            Of::Own(o) => out = o.borrow().1.clone(),
            Of::Kept(..) => {}
        }
        out
    }

    /// `Paragraph.Format = ...`: takes over the whole format.
    pub fn set_whole_format(&self, of: &Of, v: &Value) -> Res<()> {
        let Some(What::Format(from)) = what_of(v) else { return fault(13) };
        let f = self.format_of(&from);
        match of {
            Of::Held(h) | Of::Cells(h) => self.st.reshape(self.st.span(h), &mut |p, _, _, _| take(p, &f)),
            Of::Own(o) => take(&mut o.borrow_mut().1, &f),
            Of::Style(s, id) => self.change_style(*s, id.as_deref(), &|l| shape(l, &f)),
            Of::Kept(..) => {}
        }
        Ok(())
    }

    fn change_paras(&self, of: &Of, n: &str, v: Value) -> Res<()> {
        if v.whole() == Some(i64::from(MIXED)) {
            return Ok(());
        }
        let Some(f) = format_change(n, &v)? else {
            self.keep(n, v);
            return Ok(());
        };
        match of {
            Of::Held(h) | Of::Cells(h) => self.st.reshape(self.st.span(h), &mut |p, l, _, _| f(p, l)),
            Of::Own(o) => f(&mut o.borrow_mut().1, &Look::default()),
            Of::Style(s, id) => {
                let l = self.style_look(*s, id.as_deref());
                let mut p = spoken(&Para { style: *s, align: l.align.max(0), ..Para::default() }, &l);
                f(&mut p, &l);
                (p.keep_next, p.keep_lines, p.widow) = (Some(p.keep_next.unwrap_or(l.keep_next)), Some(p.keep_lines.unwrap_or(l.keep_lines)), Some(p.widow.unwrap_or(l.widow)));
                self.change_style(*s, id.as_deref(), &|l| shape(l, &p));
            }
            Of::Kept(..) => {}
        }
        Ok(())
    }

    pub fn set_format(&self, m: &mut Machine, of: &Of, n: &str, v: Value) -> Res<()> {
        if let Of::Kept(f, to) = of {
            format_change(n, &v)?;
            f.borrow_mut().put_look(*to, n, v, true);
            return Ok(());
        }
        match (n, of) {
            ("borders" | "tabstops", _) => Ok(()),
            ("style", Of::Held(h) | Of::Cells(h)) => self.set_range(m, h, n, &Args::default(), v),
            _ => self.change_paras(of, n, v),
        }
    }

    // ---------------------------------------------------------------- lines and colours

    pub fn borders(&self, m: &mut Machine, of: &Of, n: &str, a: &Args) -> Res<Value> {
        match n {
            "" | "item" if !a.is_empty() => {
                let k = int_at(m, a, 0, "index")?.unwrap_or(-1);
                if (-8..=-1).contains(&k) { Ok(self.give(What::Border(of.clone(), k))) } else { missing() }
            }
            "count" => Ok(Value::Long(4)),
            "enable" => {
                let l: Vec<Value> = (1..=4).map(|k| self.border(of, -k, "visible")).collect::<Res<_>>()?;
                Ok(match Self::same(&l, Value::Long(MIXED)) {
                    Value::Bool(b) => yes(b),
                    v => v,
                })
            }
            "shadow" | "distancefrom" | "distancefromtop" | "distancefrombottom" | "distancefromleft" | "distancefromright" | "alwaysinfront" => Ok(self.kept(n).unwrap_or(Value::Long(0))),
            "insidelinestyle" | "insidelinewidth" | "insidecolor" => self.border(of, -5, &n[6..]),
            "outsidelinestyle" | "outsidelinewidth" | "outsidecolor" => self.border(of, -1, &n[7..]),
            "applypagebordersto allsections" => Ok(Value::Empty),
            _ => fault(438),
        }
    }

    pub fn set_borders(&self, of: &Of, n: &str, v: Value) -> Res<()> {
        const OUT: [i32; 4] = [-1, -2, -3, -4];
        const IN: [i32; 2] = [-5, -6];
        match n {
            "enable" => {
                let on = matches!(v, Value::Bool(true)) || v.to_i32()? != 0;
                let all: &[i32] = if matches!(of, Of::Cells(_)) { &[-1, -2, -3, -4, -5, -6] } else { &OUT };
                self.set_border(of, all, "linestyle", Value::Long(i32::from(on)))
            }
            "insidelinestyle" | "insidelinewidth" | "insidecolor" | "insidecolorindex" => self.set_border(of, &IN, &n[6..], v),
            "outsidelinestyle" | "outsidelinewidth" | "outsidecolor" | "outsidecolorindex" => self.set_border(of, &OUT, &n[7..], v),
            _ => {
                self.keep(n, v);
                Ok(())
            }
        }
    }

    /// The table, and the first and the last row and column that a part of the text covers.
    pub fn block(&self, h: &Held) -> Res<(usize, usize, usize, usize, usize)> {
        let g = self.st.span(h);
        self.st.with(|m| {
            let l = m.touched(g);
            let Some((t, (r, c))) = l.first().and_then(|u| Some((u.addr.para, u.addr.cell?))) else { return missing() };
            let (mut b, mut d, mut a) = (r, c, c);
            for (r, c) in l.iter().filter(|u| u.addr.para == t && u.end != super::word::End::Row).filter_map(|u| u.addr.cell) {
                (a, b, d) = (a.min(c), b.max(r), d.max(c));
            }
            Ok((t, r, a, b, d))
        })
    }

    /// The line at a side of the cells.
    fn cell_line(&self, h: &Held, side: i32) -> Res<Line> {
        let (t, r1, c1, r2, c2) = self.block(h)?;
        let ed = self.st.ed.borrow();
        let Some(t) = ed.doc.paras[t].table.as_ref() else { return missing() };
        let (rows, cols) = (t.rows.len(), t.col_count());
        let (r, c, k) = match side {
            -1 => (r1, c1, 0),
            -2 => (r1, c1, 1),
            -3 => (r2, c1, 2),
            -4 => (r1, c2, 3),
            -5 => (r1, c1, 2),
            _ => (r1, c1, 3),
        };
        let own = t.place.as_ref().and_then(|p| p.edges.iter().find(|e| e.0 == (r as u32, c as u32))).and_then(|e| e.1[k]);
        let whole = [r == 0, c == 0, r + 1 == rows, c + 1 == cols][k];
        let e = own.or_else(|| t.lines.get(if whole { k } else { 4 + k % 2 }).copied()).unwrap_or(Edge { width: if t.borders { 0.5 } else { 0.0 }, color: 0 });
        Ok((e.width, e.color, t.border_style.clamp(0, 3) as u8))
    }

    fn line(&self, of: &Of, side: i32) -> Res<Line> {
        let rule = |p: &Para, l: &Look| {
            let r = SIDES.get((-1 - side) as usize).map(|k| geo::place(p, l).rules[*k]).unwrap_or_default();
            (r.width, r.color, r.kind)
        };
        Ok(match of {
            Of::Cells(h) => self.cell_line(h, side)?,
            Of::Held(h) => {
                let mut out = (0.0, 0, 0);
                self.st.look(self.st.span(h), &mut |p, l, _, _, _| {
                    out = rule(p, l);
                    false
                });
                out
            }
            Of::Own(o) => rule(&o.borrow().1, &Look::default()),
            Of::Style(s, id) => rule(&Para::default(), &self.style_look(*s, id.as_deref())),
            Of::Kept(..) => return fault(438),
        })
    }

    pub fn border(&self, of: &Of, side: i32, n: &str) -> Res<Value> {
        let (w, c, k) = self.line(of, side)?;
        Ok(match n {
            "" | "linestyle" => Value::Long(if w <= 0.0 { 0 } else { [1, 7, 4, 2][usize::from(k.min(3))] }),
            "linewidth" => Value::Long((w * 8.0).round() as i32),
            "color" => told(c),
            "colorindex" => Value::Long(if c == 0 { 0 } else { index_of(c) }),
            "visible" => Value::Bool(w > 0.0),
            "inside" => Value::Bool(side < -4),
            _ => return fault(438),
        })
    }

    pub fn set_border(&self, of: &Of, sides: &[i32], n: &str, v: Value) -> Res<()> {
        let x = if let Value::Bool(b) = v { i32::from(b) } else { v.to_i32()? };
        let color = match n {
            "color" => color_of(&v)?,
            "colorindex" => color_at(x),
            _ => 0,
        };
        let one = move |l: Line| -> Line {
            let (w, c, k) = l;
            // A line that did not show before gets half a point.
            let shown = if w > 0.0 { w } else { 0.5 };
            match n {
                "" | "linestyle" | "visible" if x == 0 => (0.0, c, k),
                "" | "linestyle" | "visible" => (shown, c, match x {
                    7 => 1,
                    2 => 3,
                    3..=6 => 2,
                    _ => 0,
                }),
                "linewidth" => (x as f32 / 8.0, c, k),
                _ => (shown, color, k),
            }
        };
        if !matches!(n, "" | "linestyle" | "visible" | "linewidth" | "color" | "colorindex") {
            self.keep(n, v);
            return Ok(());
        }
        let shape = |p: &mut Para, l: &Look| {
            for s in sides.iter().filter_map(|s| SIDES.get((-1 - s) as usize)) {
                let r = geo::place(p, l).rules[*s];
                let (width, color, kind) = one((r.width, r.color, r.kind));
                geo_of(p).rules[*s] = Some(Rule { width, color, kind, space: if r.space > 0.0 { r.space } else { 1.0 } });
            }
        };
        match of {
            Of::Held(h) => self.st.reshape(self.st.span(h), &mut |p, l, _, _| shape(p, l)),
            Of::Own(o) => shape(&mut o.borrow_mut().1, &Look::default()),
            Of::Cells(h) => {
                let (at, r1, c1, r2, c2) = self.block(h)?;
                let mut now = [(0.0, 0, 0); 6];
                for s in sides {
                    if let Some(x) = usize::try_from(-1 - s).ok().and_then(|k| now.get_mut(k)) {
                        *x = one(self.cell_line(h, *s)?);
                    }
                }
                let sides = sides.to_vec();
                self.st.ed.borrow_mut().change_para(at, Kind::Other, |p| {
                    let Some(t) = &mut p.table else { return };
                    let whole = (r1, c1) == (0, 0) && r2 + 1 == t.rows.len() && c2 + 1 == t.col_count();
                    if whole {
                        if t.lines.len() != 6 {
                            t.lines = vec![Edge { width: if t.borders { 0.5 } else { 0.0 }, color: 0 }; 6];
                        }
                        for s in &sides {
                            let k = (-1 - s) as usize;
                            if let Some(l) = t.lines.get_mut(k) {
                                *l = Edge { width: now[k].0, color: now[k].1 };
                            }
                        }
                        t.border_style = i32::from(now.iter().map(|l| l.2).max().unwrap_or(0));
                        t.borders = t.lines.iter().any(|l| l.width > 0.0);
                    }
                    let edges = &mut place_of(t).edges;
                    for r in r1..=r2 {
                        for c in c1..=c2 {
                            let key = (r as u32, c as u32);
                            for s in &sides {
                                let k = match s {
                                    -1 if r == r1 => vec![0],
                                    -2 if c == c1 => vec![1],
                                    -3 if r == r2 => vec![2],
                                    -4 if c == c2 => vec![3],
                                    -5 => [(0, r > r1), (2, r < r2)].iter().filter(|x| x.1).map(|x| x.0).collect(),
                                    -6 => [(1, c > c1), (3, c < c2)].iter().filter(|x| x.1).map(|x| x.0).collect(),
                                    _ => continue,
                                };
                                let l = now[(-1 - s) as usize];
                                for k in k {
                                    let i = match edges.iter().position(|e| e.0 == key) {
                                        Some(i) => i,
                                        None if whole => continue,
                                        None => {
                                            edges.push((key, [None; 4]));
                                            edges.len() - 1
                                        }
                                    };
                                    edges[i].1[k] = (!whole).then_some(Edge { width: l.0, color: l.1 });
                                }
                            }
                        }
                    }
                    edges.sort_by_key(|e| e.0);
                    edges.retain(|e| e.1.iter().any(Option::is_some));
                });
            }
            Of::Style(..) | Of::Kept(..) => return fail("Macros in Voffice cannot change the lines of a style yet"),
        }
        Ok(())
    }

    pub fn shading(&self, of: &Of, n: &str) -> Res<Value> {
        let c = match of {
            Of::Cells(h) => {
                let (t, r, c, ..) = self.block(h)?;
                let ed = self.st.ed.borrow();
                ed.doc.paras[t].table.as_ref().and_then(|t| t.shading.iter().find(|x| x.0 == (r as u32, c as u32))).map_or(0, |x| x.1)
            }
            Of::Held(h) => {
                let mut out = 0;
                self.st.look(self.st.span(h), &mut |p, l, _, _, _| {
                    out = geo::place(p, l).shade;
                    false
                });
                out
            }
            Of::Own(o) => geo::place(&o.borrow().1, &Look::default()).shade,
            Of::Style(s, id) => geo::place(&Para::default(), &self.style_look(*s, id.as_deref())).shade,
            Of::Kept(..) => 0,
        };
        Ok(match n {
            "" | "backgroundpatterncolor" => told(c),
            "backgroundpatterncolorindex" => Value::Long(if c == 0 { 0 } else { index_of(c) }),
            "foregroundpatterncolor" => self.kept(n).unwrap_or(Value::Long(AUTOMATIC)),
            "foregroundpatterncolorindex" | "texture" => self.kept(n).unwrap_or(Value::Long(0)),
            _ => return fault(438),
        })
    }

    pub fn set_shading(&self, of: &Of, n: &str, v: Value) -> Res<()> {
        let c = match n {
            "backgroundpatterncolor" => color_of(&v)?,
            "backgroundpatterncolorindex" => color_at(v.to_i32()?),
            "foregroundpatterncolor" | "foregroundpatterncolorindex" | "texture" => {
                self.keep(n, v);
                return Ok(());
            }
            _ => return fault(438),
        };
        match of {
            Of::Cells(h) => {
                let (at, r1, c1, r2, c2) = self.block(h)?;
                self.st.ed.borrow_mut().change_para(at, Kind::Other, |p| {
                    let Some(t) = &mut p.table else { return };
                    t.shading.retain(|((r, k), _)| !(r1..=r2).contains(&(*r as usize)) || !(c1..=c2).contains(&(*k as usize)));
                    if c != 0 {
                        t.shading.extend((r1..=r2).flat_map(|r| (c1..=c2).map(move |k| ((r as u32, k as u32), c))));
                        t.shading.sort_unstable();
                    }
                });
            }
            Of::Held(h) => self.st.reshape(self.st.span(h), &mut |p, _, _, _| geo_of(p).shade = Some(c)),
            Of::Own(o) => geo_of(&mut o.borrow_mut().1).shade = Some(c),
            Of::Style(..) | Of::Kept(..) => return fail("Macros in Voffice cannot change the colour behind a style yet"),
        }
        Ok(())
    }

    // ---------------------------------------------------------------- tab stops

    pub fn stop_places(&self, of: &Of) -> Vec<Stop> {
        let mut out = Vec::new();
        match of {
            Of::Held(h) | Of::Cells(h) => self.st.look(self.st.span(h), &mut |p, l, _, _, _| {
                out = geo::place(p, l).stops;
                false
            }),
            Of::Own(o) => out = geo::place(&o.borrow().1, &Look::default()).stops,
            Of::Style(s, id) => out = geo::place(&Para::default(), &self.style_look(*s, id.as_deref())).stops,
            Of::Kept(..) => {}
        }
        out
    }

    fn change_stops(&self, of: &Of, f: &dyn Fn(&mut Geo, &Look)) -> Res<()> {
        match of {
            Of::Held(h) | Of::Cells(h) => self.st.reshape(self.st.span(h), &mut |p, l, _, _| f(geo_of(p), l)),
            Of::Own(o) => f(geo_of(&mut o.borrow_mut().1), &Look::default()),
            _ => return fail("Macros in Voffice cannot change the tab stops of a style yet"),
        }
        Ok(())
    }

    pub fn stops(&self, m: &mut Machine, of: &Of, n: &str, a: &Args) -> Res<Value> {
        Ok(match n {
            "count" => Value::Long(self.stop_places(of).len() as i32),
            "" | "item" => {
                let i = plain_at(m, a, 0, "index")?.unwrap_or_default().to_f64()?;
                let l = self.stop_places(of);
                match usize::try_from(i as i64 - 1).ok().and_then(|i| l.get(i)).or_else(|| l.iter().find(|s| (f64::from(s.at) - i).abs() < 0.6)) {
                    Some(s) => self.give(What::Stop(of.clone(), s.at)),
                    None => return missing(),
                }
            }
            "add" => {
                let at = twips(a.need(0, "position")?.to_f64()?);
                let kind = match int_at(m, a, 1, "alignment")?.unwrap_or(0) {
                    1 => StopKind::Centre,
                    2 => StopKind::Right,
                    3 => StopKind::Decimal,
                    _ => StopKind::Left,
                };
                let lead = match int_at(m, a, 2, "leader")?.unwrap_or(0) {
                    1 => Some('.'),
                    2 => Some('-'),
                    3 | 4 => Some('_'),
                    5 => Some('\u{b7}'),
                    _ => None,
                };
                self.change_stops(of, &|g, _| g.add_stops(&[Stop { at, kind, lead }]))?;
                self.give(What::Stop(of.clone(), at))
            }
            "clearall" => {
                self.change_stops(of, &|g, l| {
                    // Those of the style go by a stop that takes them away.
                    let l = l.geo.as_ref().map(|g| g.stops.clone()).unwrap_or_default();
                    g.stops = l.into_iter().filter(|s| s.kind != StopKind::Clear).map(|s| Stop { kind: StopKind::Clear, ..s }).collect();
                })?;
                Value::Empty
            }
            _ => return fault(438),
        })
    }

    pub fn stop(&self, of: &Of, at: f32, n: &str) -> Res<Value> {
        let Some(s) = self.stop_places(of).into_iter().find(|s| (s.at - at).abs() < 0.6) else { return missing() };
        Ok(match n {
            "" | "position" => Value::Single(s.at),
            "alignment" => Value::Long(match s.kind {
                StopKind::Centre => 1,
                StopKind::Right => 2,
                StopKind::Decimal => 3,
                _ => 0,
            }),
            "leader" => Value::Long(match s.lead {
                Some('.') => 1,
                Some('-') => 2,
                Some('_') => 3,
                Some(_) => 5,
                None => 0,
            }),
            "customtab" => Value::Bool(true),
            "clear" => {
                self.change_stops(of, &|g, l| {
                    g.stops.retain(|s| (s.at - at).abs() > 0.6);
                    if l.geo.as_ref().is_some_and(|g| g.stops.iter().any(|s| (s.at - at).abs() <= 0.6)) {
                        g.add_stops(&[Stop { at, kind: StopKind::Clear, lead: None }]);
                    }
                })?;
                Value::Empty
            }
            _ => return fault(438),
        })
    }

    // ---------------------------------------------------------------- lists

    pub fn list_format(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let g = st.span(h);
        let mut first: Option<(Para, usize)> = None;
        st.look(g, &mut |p, _, _, _, u| {
            first = Some((p.clone(), u.addr.para));
            false
        });
        let Some((p, at)) = first else { return missing() };
        let is = lists::is_list(&p) || geo::shape_of(&p).is_some();
        let set = |s: PStyle| {
            let looks = st.ed.borrow().doc.looks.clone();
            let id = if s == PStyle::Body { looks.id("Normal").map(|_| "Normal".to_string()) } else { None };
            st.reshape(g, &mut |p, _, _, _| {
                if p.is_block() || p.style == s && s != PStyle::Body || s == PStyle::Body && !lists::is_list(p) && geo::shape_of(p).is_none() {
                    return;
                }
                let floats = p.floats().to_vec();
                (p.geo, p.level, p.start, p.indent, p.first_line) = (None, 0, 0, 0.0, 0.0);
                p.set_floats(floats);
                if lists::is_list(p) || s != PStyle::Body {
                    (p.style, p.style_id) = (s, id.clone());
                }
            });
        };
        let mut all = false;
        if n.starts_with("apply") && n.ends_with("default") {
            let s = if n.contains("bullet") { PStyle::Bullet } else { PStyle::Number };
            all = true;
            st.look(g, &mut |p, _, _, _, _| {
                all = p.is_block() || p.style == s;
                all
            });
        }
        Ok(match n {
            "applybulletdefault" | "applynumberdefault" | "applyoutlinenumberdefault" => {
                set(if all { PStyle::Body } else if n.contains("bullet") { PStyle::Bullet } else { PStyle::Number });
                Value::Empty
            }
            "applylisttemplate" | "applylisttemplatewithlevel" => {
                let k = match a.need(0, "listtemplate").map(what_of)? {
                    Some(What::Template(k)) => k,
                    _ => 2,
                };
                set(if k == 1 { PStyle::Bullet } else { PStyle::Number });
                Value::Empty
            }
            "removenumbers" | "convertnumberstotext" => {
                set(PStyle::Body);
                Value::Empty
            }
            "" | "listtype" => Value::Long(match p.style {
                _ if !is => 0,
                PStyle::Bullet => 2,
                PStyle::Number if p.level == 0 && geo::shape_of(&p).is_none() => 3,
                _ => 4,
            }),
            "listlevelnumber" => Value::Long(p.level.max(0) + 1),
            "liststring" | "listvalue" => {
                let ed = st.ed.borrow();
                let labels = geo::labels(&ed.doc.paras, &|l| ed.doc.looks.bullet(l));
                let t = labels.get(at).cloned().unwrap_or_default();
                if n == "liststring" { Value::text(t) } else { Value::Long(lists::numbers(&ed.doc.paras).get(at).copied().unwrap_or(0)) }
            }
            "countnumbereditems" => {
                let mut k = 0;
                st.look(g, &mut |p, _, _, _, _| {
                    k += i32::from(lists::is_list(p));
                    true
                });
                Value::Long(k)
            }
            "listindent" | "listoutdent" => {
                let by = if n == "listindent" { 1 } else { -1 };
                st.reshape(g, &mut |p, _, _, _| p.level = if lists::is_list(p) { (p.level + by).clamp(0, lists::MAX) } else { p.level });
                Value::Empty
            }
            "listtemplate" => if is { self.give(What::Template(if p.style == PStyle::Bullet { 1 } else { 2 })) } else { Value::Nothing },
            "singlelist" | "singlelisttemplate" => Value::Bool(true),
            "cancontinuepreviouslist" => Value::Long(0),
            _ => {
                let _ = m;
                return fault(438);
            }
        })
    }

    /// Whether a part of the text is only cells of one table.
    pub fn in_table(&self, g: Span) -> bool {
        self.st.with(|m| !m.units.is_empty() && m.touched(g).iter().all(|u| u.addr.cell.is_some()))
    }
}

/// Puts the format of a paragraph into a style.
fn shape(l: &mut Look, p: &Para) {
    l.align = p.align;
    (l.before, l.after, l.line) = (p.before.unwrap_or(l.before), p.after.unwrap_or(l.after), p.line.unwrap_or(l.line));
    (l.keep_next, l.keep_lines, l.widow) = (p.keep_next.unwrap_or(l.keep_next), p.keep_lines.unwrap_or(l.keep_lines), p.widow.unwrap_or(l.widow));
    let f = p.geo.as_deref().cloned().unwrap_or_default();
    let g = Arc::make_mut(l.geo.get_or_insert_with(Default::default));
    (g.left, g.first, g.right, g.stops, g.line, g.rules, g.shade) = (Some(p.indent), Some(p.first_line), f.right, f.stops, f.line, f.rules, f.shade);
}
