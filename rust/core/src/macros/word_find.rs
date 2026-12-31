//! Find and replace of Word for a macro: its codes (^p, ^t, ^#), its patterns (`[A-Z]@`, `<word>`, `{2,}`) and formats.

use super::excel::plain_at;
use super::run::{Args, Machine};
use super::value::*;
use super::word::{fail, style_name, What, End, Held, Item, Span};
use super::word_look::{font_value, format_value, Of};
use crate::edit::text;
use crate::funcs::text_regex::Regex;
use std::cell::RefCell;
use std::rc::Rc;

/// The settings of a search.
#[derive(Clone, Debug)]
pub(super) struct Finder {
    pub text: String,
    pub with: String,
    pub back: bool,
    /// What happens at the end of the text: 0 stop, 1 go on at the other end, 2 ask.
    pub wrap: i32,
    pub case: bool,
    pub whole: bool,
    pub wild: bool,
    pub format: bool,
    pub found: bool,
    /// The formats to look for and those to put in: the member, its value, and whether it belongs to the paragraph.
    looks: Vec<(String, Value, bool)>,
    to: Vec<(String, Value, bool)>,
    /// The last hit: the search goes on after it.
    hit: Option<Rc<Held>>,
    others: Vec<(String, Value)>,
}

impl Default for Finder {
    fn default() -> Finder {
        Finder { text: String::new(), with: String::new(), back: false, wrap: 0, case: false, whole: false, wild: false, format: false, found: false, looks: Vec::new(), to: Vec::new(), hit: None, others: Vec::new() }
    }
}

impl Finder {
    pub fn looks(&self, to: bool) -> &Vec<(String, Value, bool)> {
        if to { &self.to } else { &self.looks }
    }

    pub fn put_look(&mut self, to: bool, n: &str, v: Value, para: bool) {
        let l = if to { &mut self.to } else { &mut self.looks };
        l.retain(|x| x.0 != n);
        l.push((n.into(), v, para));
        // A format that a macro sets counts, as Word turns the setting on by itself.
        self.format = true;
    }
}

/// What to look for.
enum Pattern {
    Plain { what: String, case: bool, whole: bool },
    /// The expression, and whether a hit can go over the end of a paragraph.
    Regex(Regex, bool),
    /// Any text with the format.
    Any,
}

/// A hit in a text (bytes), and what its brackets caught.
type Hit = (usize, usize, Vec<String>);

fn quoted(c: char, out: &mut String) {
    if !c.is_alphanumeric() && c.is_ascii() && !c.is_control() && c != ' ' && c != '_' {
        out.push('\\');
    }
    out.push(c);
}

/// The letter that a code after ^ stands for.
fn code(c: char) -> Option<char> {
    Some(match c {
        'p' | 'v' => '\r',
        't' => '\t',
        'l' | 'n' => '\u{b}',
        'm' | 'b' => '\u{c}',
        's' => '\u{a0}',
        '-' => '\u{ad}',
        '~' => '\u{2011}',
        '+' => '\u{2014}',
        '=' => '\u{2013}',
        '^' => '^',
        'g' => '\u{1}',
        _ => return None,
    })
}

/// Reads a number after ^: ^13, ^0065, ^u8364.
fn number(t: &[char], i: &mut usize) -> Option<char> {
    let mut k = *i;
    if t.get(k).is_some_and(|c| matches!(c, 'u' | 'U')) {
        k += 1;
    }
    let d: String = t[k..].iter().take_while(|c| c.is_ascii_digit()).take(5).collect();
    let n: u32 = d.parse().ok()?;
    *i = k + d.len();
    char::from_u32(if n == 11 { 0xb } else { n })
}

impl Pattern {
    fn of(f: &Finder) -> Res<Pattern> {
        if f.text.is_empty() {
            return Ok(Pattern::Any);
        }
        let t: Vec<char> = f.text.chars().collect();
        if f.wild {
            let (e, cross) = wildcards(&t).ok_or(Fault { number: 5560, text: "The pattern of the search has a mistake".into() })?;
            let r = Regex::new(&e, false).ok_or(Fault { number: 5560, text: "The pattern of the search has a mistake".into() })?;
            return Ok(Pattern::Regex(r, cross));
        }
        if !t.contains(&'^') && !t.contains(&'\r') && !t.contains(&'\n') {
            return Ok(Pattern::Plain { what: f.text.clone(), case: f.case, whole: f.whole });
        }
        let (mut e, mut cross, mut i) = (String::from("(?s)"), false, 0);
        while i < t.len() {
            let c = t[i];
            i += 1;
            if c != '^' || i == t.len() {
                cross |= c == '\r';
                quoted(if c == '\n' { '\r' } else { c }, &mut e);
                continue;
            }
            if let Some(c) = number(&t, &mut i) {
                cross |= c == '\r';
                quoted(c, &mut e);
                continue;
            }
            let c = t[i];
            i += 1;
            match c {
                '?' => e.push_str("[^\\r]"),
                '#' => e.push_str("[0-9]"),
                '$' => e.push_str("[^\\W0-9_]"),
                'w' => e.push_str("[ \\t\u{a0}]+"),
                c => match code(c) {
                    Some(c) => {
                        cross |= matches!(c, '\r' | '\u{c}');
                        quoted(c, &mut e);
                    }
                    None => return fault_with(5561, format!("The search has no code \"^{c}\"")),
                },
            }
        }
        if f.whole {
            e = format!("(?<![\\w]){e}(?![\\w])");
        }
        Regex::new(&e, !f.case).map(|r| Pattern::Regex(r, cross)).ok_or(Fault { number: 5560, text: "The pattern of the search has a mistake".into() })
    }

    fn find(&self, t: &str) -> Res<Vec<Hit>> {
        Ok(match self {
            Pattern::Plain { what, case, whole } => text::find(t, what, *case, *whole).into_iter().map(|(a, b)| (a, b, Vec::new())).collect(),
            Pattern::Any => Vec::new(),
            Pattern::Regex(r, _) => {
                let c: Vec<char> = t.chars().collect();
                let Ok(l) = r.find_all(&c) else { return fail("The search takes too long") };
                let mut bytes: Vec<usize> = t.char_indices().map(|x| x.0).collect();
                bytes.push(t.len());
                l.into_iter()
                    .filter_map(|g| {
                        let (a, b) = (*g.first()?)?;
                        let caught = g[1..].iter().map(|g| g.map(|(a, b)| c[a..b].iter().collect()).unwrap_or_default()).collect();
                        (b > a).then(|| (bytes[a], bytes[b], caught))
                    })
                    .collect()
            }
        })
    }
}

/// Word's pattern as a regular expression, and whether it can go over the end of a paragraph.
fn wildcards(t: &[char]) -> Option<(String, bool)> {
    let (mut e, mut cross, mut i) = (String::from("(?s)"), false, 0);
    while i < t.len() {
        let c = t[i];
        i += 1;
        match c {
            '?' => {
                cross = true;
                e.push('.');
            }
            '*' => {
                cross = true;
                e.push_str(".*?");
            }
            '@' => e.push_str("+?"),
            '<' => e.push_str("\\b(?=\\w)"),
            '>' => e.push_str("\\b(?<=\\w)"),
            '(' | ')' => e.push(c),
            '\\' => {
                let c = *t.get(i)?;
                i += 1;
                // \1 stands for what the first brackets caught.
                if c.is_ascii_digit() { e.extend(['\\', c]) } else { quoted(c, &mut e) }
            }
            '{' => {
                let end = i + t[i..].iter().position(|c| *c == '}')?;
                // Some languages write ";" between the two numbers.
                let inner: String = t[i..end].iter().map(|c| if *c == ';' { ',' } else { *c }).filter(|c| *c != ' ').collect();
                if inner.is_empty() || !inner.chars().all(|c| c.is_ascii_digit() || c == ',') {
                    return None;
                }
                e.push_str(&format!("{{{inner}}}"));
                i = end + 1;
            }
            '[' => {
                e.push('[');
                if t.get(i) == Some(&'!') {
                    cross = true;
                    e.push('^');
                    i += 1;
                }
                let from = i;
                loop {
                    let mut c = *t.get(i)?;
                    i += 1;
                    if c == ']' && i > from + 1 {
                        break;
                    }
                    if c == '\\' {
                        c = *t.get(i)?;
                        i += 1;
                    } else if c == '^' {
                        c = number(t, &mut i).or_else(|| {
                            i += 1;
                            code(*t.get(i - 1)?)
                        })?;
                        cross |= c == '\r';
                    } else if c == '-' && i > from + 1 && t.get(i) != Some(&']') {
                        e.push('-');
                        continue;
                    }
                    if matches!(c, '[' | ']' | '\\' | '^' | '-') {
                        e.push('\\');
                    }
                    e.push(c);
                }
                e.push(']');
            }
            '^' => {
                let c = match number(t, &mut i) {
                    Some(c) => c,
                    None => {
                        i += 1;
                        code(*t.get(i - 1)?)?
                    }
                };
                cross |= c == '\r';
                quoted(c, &mut e);
            }
            c => quoted(c, &mut e),
        }
    }
    Some((e, cross))
}

/// The text that takes the place of a hit.
fn replacement(f: &Finder, hit: &str, caught: &[String]) -> Res<String> {
    let t: Vec<char> = f.with.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < t.len() {
        let c = t[i];
        i += 1;
        if c == '\\' && f.wild {
            let d = t.get(i).copied().unwrap_or('\\');
            i += 1;
            match d.to_digit(10) {
                Some(0) => out.push_str(hit),
                Some(k) => match caught.get(k as usize - 1) {
                    Some(s) => out.push_str(s),
                    None => return fault_with(5623, "The replacement names brackets that the pattern does not have"),
                },
                None => out.push(d),
            }
            continue;
        }
        if c != '^' || i == t.len() {
            out.push(c);
            continue;
        }
        if let Some(c) = number(&t, &mut i) {
            out.push(c);
            continue;
        }
        let c = t[i];
        i += 1;
        match c {
            '&' => out.push_str(hit),
            c => match code(c) {
                Some(c) => out.push(c),
                None => return fail(format!("Macros in Voffice cannot put \"^{c}\" in a replacement yet")),
            },
        }
    }
    // Word keeps the capitals of the text that goes, unless the search looks at the case.
    if !f.case && !f.wild && !f.with.contains('^') {
        let letters: Vec<char> = hit.chars().filter(|c| c.is_alphabetic()).collect();
        let small = !out.chars().any(char::is_uppercase);
        if small && letters.len() > 1 && letters.iter().all(|c| c.is_uppercase()) {
            out = out.to_uppercase();
        } else if small && hit.chars().next().is_some_and(char::is_uppercase) {
            let mut l = out.chars();
            out = l.next().map(|c| c.to_uppercase().chain(l).collect()).unwrap_or_default();
        }
    }
    Ok(out)
}

/// The places in a text where a search finds something, and what comes there.
pub(super) fn swaps(f: &Finder, t: &str) -> Res<Vec<(usize, usize, String)>> {
    Pattern::of(f)?.find(t)?.into_iter().map(|(a, b, c)| Ok((a, b, replacement(f, &t[a..b], &c)?))).collect()
}

/// Puts replacements in a text.
pub(super) fn swapped(t: &str, l: &[(usize, usize, String)]) -> String {
    let (mut out, mut at) = (String::new(), 0);
    for (a, b, s) in l {
        out.push_str(&t[at..*a]);
        out.push_str(s);
        at = *b;
    }
    out.push_str(&t[at..]);
    out
}

impl Item {
    fn finder(&self, h: &Held) -> Rc<RefCell<Finder>> {
        h.find.borrow_mut().get_or_insert_with(Default::default).clone()
    }

    pub fn find(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let f = self.finder(h);
        if n == "execute" {
            let all = self.settings(m, &f, a)?;
            let hit = self.execute(m, h, &f, all)?;
            return Ok(Value::Bool(hit));
        }
        if n == "replacement" {
            return Ok(self.give(What::With(h.clone())));
        }
        self.finder_value(&f, n)
    }

    /// Takes the values of `Execute`, and gives the kind of replacement: 0 none, 1 the next hit, 2 all.
    pub fn settings(&self, m: &mut Machine, f: &Rc<RefCell<Finder>>, a: &Args) -> Res<i32> {
        const NAMES: [&str; 11] = ["findtext", "matchcase", "matchwholeword", "matchwildcards", "matchsoundslike", "matchallwordforms", "forward", "wrap", "format", "replacewith", "replace"];
        let mut all = 0;
        for (i, n) in NAMES.iter().enumerate() {
            let Some(v) = plain_at(m, a, i, n)? else { continue };
            match *n {
                "replace" => all = v.to_i32()?,
                "findtext" => self.set_finder(f, "text", v)?,
                "replacewith" => f.borrow_mut().with = v.to_text()?.to_string(),
                n => self.set_finder(f, n, v)?,
            }
        }
        Ok(all)
    }

    pub fn finder_value(&self, f: &Rc<RefCell<Finder>>, n: &str) -> Res<Value> {
        let k = f.borrow();
        Ok(match n {
            "" | "text" => Value::text(k.text.clone()),
            "found" => Value::Bool(k.found),
            "forward" => Value::Bool(!k.back),
            "wrap" => Value::Long(k.wrap),
            "matchcase" => Value::Bool(k.case),
            "matchwholeword" => Value::Bool(k.whole),
            "matchwildcards" => Value::Bool(k.wild),
            "format" => Value::Bool(k.format),
            "font" => self.give(What::Font(Of::Kept(f.clone(), false))),
            "paragraphformat" => self.give(What::Format(Of::Kept(f.clone(), false))),
            "clearformatting" => {
                drop(k);
                let mut k = f.borrow_mut();
                k.looks.clear();
                k.format = !k.to.is_empty();
                Value::Empty
            }
            "clearallfuzzyoptions" | "clearhithighlight" => Value::Empty,
            "style" | "highlight" => k.looks.iter().find(|x| x.0 == n).map_or(Value::Empty, |x| x.1.clone()),
            _ => match k.others.iter().find(|x| x.0 == n) {
                Some(x) => x.1.clone(),
                None if n.starts_with("match") || n.starts_with("ignore") || n == "correcthangulendings" => Value::Bool(false),
                None => return fault(438),
            },
        })
    }

    pub fn set_find(&self, h: &Rc<Held>, n: &str, v: Value) -> Res<()> {
        self.set_finder(&self.finder(h), n, v)
    }

    pub fn set_finder(&self, f: &Rc<RefCell<Finder>>, n: &str, v: Value) -> Res<()> {
        let on = |v: &Value| -> Res<bool> { Ok(matches!(v, Value::Bool(true)) || v.to_i32()? != 0) };
        let mut k = f.borrow_mut();
        match n {
            "" | "text" => k.text = v.to_text()?.to_string(),
            "forward" => k.back = !on(&v)?,
            "wrap" => k.wrap = v.to_i32()?,
            "matchcase" => k.case = on(&v)?,
            "matchwholeword" => k.whole = on(&v)?,
            "matchwildcards" => k.wild = on(&v)?,
            "format" => k.format = on(&v)?,
            "matchsoundslike" | "matchallwordforms" if on(&v)? => return fail(format!("Macros in Voffice cannot search with \"{n}\" yet")),
            "highlight" => k.put_look(false, n, v, false),
            "style" => {
                let (s, id) = self.st.style(&v)?;
                k.put_look(false, n, Value::text(style_name(s, id.as_deref())), true);
            }
            "found" => return fault(383),
            _ if n.starts_with("match") || n.starts_with("ignore") || n == "correcthangulendings" => {
                k.others.retain(|x| x.0 != n);
                k.others.push((n.into(), v));
            }
            _ => return fault(438),
        }
        Ok(())
    }

    pub fn with(&self, h: &Rc<Held>, n: &str) -> Res<Value> {
        self.finder_with(&self.finder(h), n)
    }

    pub fn finder_with(&self, f: &Rc<RefCell<Finder>>, n: &str) -> Res<Value> {
        Ok(match n {
            "" | "text" => Value::text(f.borrow().with.clone()),
            "font" => self.give(What::Font(Of::Kept(f.clone(), true))),
            "paragraphformat" => self.give(What::Format(Of::Kept(f.clone(), true))),
            "clearformatting" => {
                let mut k = f.borrow_mut();
                k.to.clear();
                k.format = !k.looks.is_empty();
                Value::Empty
            }
            "style" | "highlight" => f.borrow().to.iter().find(|x| x.0 == n).map_or(Value::Empty, |x| x.1.clone()),
            _ => return fault(438),
        })
    }

    pub fn set_with(&self, h: &Rc<Held>, n: &str, v: Value) -> Res<()> {
        self.set_finder_with(&self.finder(h), n, v)
    }

    pub fn set_finder_with(&self, f: &Rc<RefCell<Finder>>, n: &str, v: Value) -> Res<()> {
        match n {
            "" | "text" => f.borrow_mut().with = v.to_text()?.to_string(),
            "highlight" => f.borrow_mut().put_look(true, n, v, false),
            "style" => {
                let (s, id) = self.st.style(&v)?;
                f.borrow_mut().put_look(true, n, Value::text(style_name(s, id.as_deref())), true);
            }
            _ => return fault(438),
        }
        Ok(())
    }

    /// Whether all letters of a hit have the formats of the search.
    fn fits(&self, f: &Finder, g: Span) -> bool {
        if !f.format || f.looks.is_empty() {
            return true;
        }
        let same = |a: &Value, b: &Value| match (a, b) {
            (Value::Text(x), Value::Text(y)) => x.eq_ignore_ascii_case(y),
            (a, b) => match (a.to_f64(), b.to_f64()) {
                (Ok(x), Ok(y)) => (x - y).abs() < 0.01 || matches!(b, Value::Bool(_)) && (x != 0.0) == (y != 0.0),
                _ => false,
            },
        };
        let mut ok = true;
        self.st.each_run(&self.st.held(g), &mut |r, l| {
            ok = f.looks.iter().filter(|x| !x.2).all(|(n, v, _)| if n == "highlight" { (r.hl != 0) == v.to_i32().is_ok_and(|v| v != 0) } else { font_value(r, l, n).is_ok_and(|k| same(&k, v)) });
            ok
        });
        if ok {
            self.st.look(g, &mut |p, l, _, _, _| {
                ok = f.looks.iter().filter(|x| x.2).all(|(n, v, _)| if n == "style" { same(&Value::text(style_name(p.style, p.style_id.as_deref())), v) } else { format_value(p, l, n).is_ok_and(|k| same(&k, v)) });
                ok
            });
        }
        ok
    }

    /// The hits in a part of the text. `first`: only the first one (true) or the last one.
    fn hits(&self, f: &Finder, p: &Pattern, g: Span, first: Option<bool>) -> Res<Vec<(Span, Vec<String>)>> {
        let st = &self.st;
        if g.empty() {
            return Ok(Vec::new());
        }
        if let Pattern::Any = p {
            // Text with a format alone: as far as the format goes in a paragraph.
            if !f.format || f.looks.is_empty() {
                return Ok(Vec::new());
            }
            let mut out: Vec<Span> = Vec::new();
            for (s, _) in st.stretches(g, |r| Some(r as *const _)) {
                let s = Span { s: s.s.max(g.s), e: s.e.min(g.e) };
                if self.fits(f, s) {
                    match out.last_mut() {
                        Some(o) if o.e == s.s => o.e = s.e,
                        _ => out.push(s),
                    }
                }
            }
            let one = |s: Option<Span>| s.map(|s| (s, Vec::new())).into_iter().collect();
            return Ok(match first {
                Some(true) => one(out.first().copied()),
                Some(false) => one(out.last().copied()),
                None => out.into_iter().map(|s| (s, Vec::new())).collect(),
            });
        }
        let mut out = Vec::new();
        let mut search = |t: &str, at: u32| -> Res<bool> {
            let (mut byte, mut place) = (0, at);
            let mut l = Vec::new();
            for (a, b, c) in p.find(t)? {
                let s = place + t[byte..a].encode_utf16().count() as u32;
                let e = s + t[a..b].encode_utf16().count() as u32;
                (byte, place) = (b, e);
                let hit = Span { s, e };
                if g.holds(hit) && self.fits(f, hit) {
                    l.push((hit, c));
                    if first == Some(true) {
                        break;
                    }
                }
            }
            if first == Some(false) && l.len() > 1 {
                l = l.split_off(l.len() - 1);
            }
            out.extend(l);
            Ok(first.is_some() && !out.is_empty())
        };
        if matches!(p, Pattern::Regex(_, true)) {
            // The end of a cell is one place, as every other end.
            search(&st.text(g).replace("\r\u{7}", "\r"), g.s)?;
            return Ok(out);
        }
        let mut units: Vec<_> = st.with(|m| m.touched(g).iter().filter(|u| u.end != End::Row).copied().collect());
        if first == Some(false) {
            units.reverse();
        }
        for u in units {
            // The whole paragraph, so that a word that goes on outside is no whole word.
            if u.len > 1 && search(&st.text(u.inner()), u.at)? {
                break;
            }
        }
        Ok(out)
    }

    /// Puts the replacement in place of a hit.
    fn swap(&self, m: &mut Machine, f: &Finder, g: Span, caught: &[String]) -> Res<Span> {
        let st = &self.st;
        let now = if f.with.is_empty() && f.format && !f.to.is_empty() || f.with == "^&" {
            g
        } else {
            let old = st.text(g);
            let new = replacement(f, &old, caught)?;
            if new == old { g } else { st.put_text(g, &new)? }
        };
        if f.format && !now.empty() {
            let h = st.held(now);
            for (n, v, para) in &f.to {
                match (n.as_str(), para) {
                    ("style", _) => self.set_range(m, &h, n, &Args::default(), v.clone())?,
                    ("highlight", _) => {
                        let on = v.to_i32()? != 0;
                        st.letters(&h, &|r, _| r.hl = if on { 0xFFFF_FF00u32 as i32 } else { 0 });
                    }
                    (n, true) => self.set_format(m, &Of::Held(h.clone()), n, v.clone())?,
                    (n, false) => self.set_font(&Of::Held(h.clone()), n, v.clone())?,
                }
            }
        }
        Ok(now)
    }

    fn execute(&self, m: &mut Machine, h: &Rc<Held>, f: &Rc<RefCell<Finder>>, all: i32) -> Res<bool> {
        let st = &self.st;
        let k = f.borrow().clone();
        let p = Pattern::of(&k)?;
        let g = st.span(h);
        let total = st.total();
        let whole = Span { s: 0, e: total };
        let after = Span { s: g.e, e: total };
        let before = Span { s: 0, e: g.s };
        let next = if k.back { before } else { after };
        if all == 2 {
            // Over the end of the range the search goes on in the whole document, as Word does with wdFindContinue.
            let area = if k.wrap == 1 { whole } else if g.empty() { next } else { g };
            let hits = self.hits(&k, &p, area, None)?;
            let any = !hits.is_empty();
            for (g, c) in hits.iter().rev() {
                self.swap(m, &k, *g, c)?;
                m.memory()?;
            }
            f.borrow_mut().found = any;
            return Ok(any);
        }
        let on = k.hit.as_ref().is_some_and(|x| st.span(x) == g);
        let mut areas = if g.empty() || on { vec![next] } else { vec![g] };
        if k.wrap != 0 {
            if !g.empty() && !on {
                areas.push(next);
            }
            areas.push(if k.back { after } else { Span { s: 0, e: g.e } });
        }
        for area in areas {
            let Some((g, c)) = self.hits(&k, &p, area, Some(!k.back))?.pop() else { continue };
            let g = if all == 1 { self.swap(m, &k, g, &c)? } else { g };
            st.put(h, g);
            let mut f = f.borrow_mut();
            f.hit = Some(st.held(g));
            f.found = true;
            return Ok(true);
        }
        f.borrow_mut().found = false;
        Ok(false)
    }
}
