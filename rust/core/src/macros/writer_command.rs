//! The search of LibreOffice (`createSearchDescriptor`, `findNext`, `replaceAll`) and its recorded commands (`.uno:Bold`) in a
//! text document.

use super::calc::{field_of, long, unknown, words};
use super::run::{Args, Machine};
use super::value::*;
use super::word::{fail, what_of, End, List, Part, Side, Span, What};
use super::word_look::Of;
use super::writer::{later, uno_of, Kind, Uno};
use super::writer_text::{color_for_word, is_style, same};
use crate::funcs::text_regex::{expand, Regex};
use std::rc::Rc;

/// What `createSearchDescriptor` gives.
#[derive(Clone, Debug, Default)]
pub(super) struct Finder {
    pub what: String,
    pub with: String,
    pub words: bool,
    pub case: bool,
    pub back: bool,
    pub regular: bool,
    /// The search text is the name of a paragraph style.
    pub styles: bool,
    /// The look that a hit must have, and the one that the new text gets.
    pub looks: Vec<(String, Value)>,
    pub new_looks: Vec<(String, Value)>,
}

struct Hit {
    span: Span,
    with: String,
}

/// The properties of a list of `PropertyValue`.
fn properties(v: &Value) -> Res<Vec<(String, Value)>> {
    let l = match v {
        Value::Array(l) => l.borrow().items.clone(),
        Value::Fields(_) => vec![v.clone()],
        _ => return Ok(Vec::new()),
    };
    let mut out = Vec::new();
    for p in l {
        if let (Some(n), Some(v)) = (field_of(&p, "name"), field_of(&p, "value")) {
            out.push((n.to_text()?.to_lowercase(), v));
        }
    }
    Ok(out)
}

impl Finder {
    pub fn get(&self, n: &str) -> Res<Value> {
        Ok(match n {
            "searchstring" => Value::text(&*self.what),
            "replacestring" => Value::text(&*self.with),
            "searchwords" => Value::Bool(self.words),
            "searchcasesensitive" => Value::Bool(self.case),
            "searchbackwards" => Value::Bool(self.back),
            "searchregularexpression" => Value::Bool(self.regular),
            "searchstyles" => Value::Bool(self.styles),
            "searchsimilarity" | "searchwildcard" | "valuesearch" => Value::Bool(false),
            "supportsservice" => Value::Bool(true),
            _ => return unknown("SearchDescriptor", n),
        })
    }

    pub fn set(&mut self, n: &str, v: &Value) -> Res<()> {
        match n {
            "searchstring" => self.what = v.to_text()?.to_string(),
            "replacestring" => self.with = v.to_text()?.to_string(),
            "searchwords" => self.words = v.to_bool()?,
            "searchcasesensitive" => self.case = v.to_bool()?,
            "searchbackwards" => self.back = v.to_bool()?,
            "searchregularexpression" => self.regular = v.to_bool()?,
            "searchstyles" => self.styles = v.to_bool()?,
            "searchattributes" => self.looks = properties(v)?,
            "replaceattributes" => self.new_looks = properties(v)?,
            "searchsimilarity" | "searchwildcard" if v.to_bool()? => return later(&format!("SearchDescriptor.{n}")),
            "searchsimilarity" | "searchwildcard" | "valuesearch" | "searchsimilarityrelax" | "searchsimilarityadd" | "searchsimilarityremove" | "searchsimilarityexchange" => {}
            _ => return unknown("SearchDescriptor", n),
        }
        Ok(())
    }

    fn pattern(&self) -> Res<Regex> {
        let own: String = if self.regular { self.what.clone() } else { self.what.chars().flat_map(|c| [Some('\\').filter(|_| c.is_ascii_punctuation()), Some(c)]).flatten().collect() };
        Regex::new(&own, !self.case).ok_or_else(|| Fault { number: 5, text: "The regular expression has a fault".into() })
    }

    /// The hits in one text, as places of its letters, each with its new text.
    fn in_text(&self, re: &Regex, t: &[char]) -> Res<Vec<(usize, usize, String)>> {
        let slow = |()| Fault { number: 5, text: "The regular expression needs too much time".into() };
        let word = |i: usize| t.get(i).is_some_and(|c| c.is_alphanumeric() || *c == '_');
        let mut out = Vec::new();
        for c in re.find_all(t).map_err(slow)? {
            let Some((a, b)) = c[0].filter(|h| h.1 > h.0) else { continue };
            if self.words && (word(a) && a > 0 && word(a - 1) || word(b) && word(b - 1)) {
                continue;
            }
            let mut with = String::new();
            if self.regular {
                let rep = self.replacement();
                expand(re, &rep, t, &c, &mut with).ok_or_else(|| Fault { number: 5, text: "The new text names a group that the search does not have".into() })?;
            } else {
                with.clone_from(&self.with);
            }
            out.push((a, b, with));
        }
        Ok(out)
    }

    /// The new text of a regular expression: "&" is the hit, "\n" a new paragraph and "\t" a tab.
    fn replacement(&self) -> Vec<char> {
        let mut out = Vec::new();
        let mut l = self.with.chars().peekable();
        while let Some(c) = l.next() {
            match (c, l.peek()) {
                ('\\', Some(k)) => {
                    match k {
                        'n' => out.push('\r'),
                        't' => out.push('\t'),
                        '$' => out.extend(['$', '$']),
                        k => out.push(*k),
                    }
                    l.next();
                }
                ('&', _) => out.extend("${0}".chars()),
                (c, _) => out.push(c),
            }
        }
        out
    }
}

impl Uno {
    /// The parts of the text that a search finds, from the start to the end of the document.
    fn hits(&self, m: &mut Machine, f: &Finder) -> Res<Vec<Hit>> {
        let st = &self.st;
        let units: Vec<_> = st.with(|m| m.units.iter().filter(|u| u.end != End::Row).copied().collect());
        let mut out: Vec<Hit> = Vec::new();
        if f.styles {
            for u in units {
                let mut is = false;
                st.look(u.span(), &mut |p, _, _, _, _| {
                    is = is_style(p.style, p.style_id.as_deref(), &f.what);
                    false
                });
                if is {
                    out.push(Hit { span: u.inner(), with: f.with.clone() });
                }
            }
            return Ok(out);
        }
        if f.what.is_empty() {
            if f.looks.is_empty() {
                return Ok(out);
            }
            // Only a look: the parts of the text that have it.
            for u in units {
                let mut l: Vec<Span> = Vec::new();
                st.look(u.span(), &mut |p, _, _, _, _| {
                    let mut at = u.at;
                    for r in p.runs.iter().filter(|_| !p.is_block()) {
                        let e = at + r.text.encode_utf16().count() as u32;
                        if e > at {
                            l.push(Span { s: at, e });
                        }
                        at = e;
                    }
                    false
                });
                let mut last: Option<Span> = None;
                for g in l {
                    if !self.has_look(m, g, &f.looks)? {
                        continue;
                    }
                    match last.as_mut().filter(|x| x.e == g.s) {
                        Some(x) => x.e = g.e,
                        None => out.extend(last.replace(g).map(|span| Hit { span, with: f.with.clone() })),
                    }
                }
                out.extend(last.map(|span| Hit { span, with: f.with.clone() }));
            }
            return Ok(out);
        }
        let last = st.total();
        // "$" is the end of a paragraph and "^$" an empty one.
        if f.regular && matches!(f.what.as_str(), "$" | "^$") {
            for u in units.iter().filter(|u| u.at + u.len < last && u.end == End::Para && (f.what == "$" || u.len == 1)) {
                out.push(Hit { span: Span { s: u.inner().e, e: u.at + u.len }, with: f.replacement().iter().collect::<String>().replace("${0}", "\r") });
            }
            return Ok(out);
        }
        let re = f.pattern()?;
        for u in units.iter().filter(|u| u.len > 1) {
            let t: Vec<char> = st.text(u.inner()).chars().map(|c| if c == '\u{b}' { '\n' } else { c }).collect();
            for (a, b, with) in f.in_text(&re, &t)? {
                let place = |k: usize| u.at + t[..k].iter().map(|c| c.len_utf16() as u32).sum::<u32>();
                let span = Span { s: place(a), e: place(b) };
                if f.looks.is_empty() || self.has_look(m, span, &f.looks)? {
                    out.push(Hit { span, with });
                }
            }
        }
        Ok(out)
    }

    fn has_look(&self, m: &mut Machine, g: Span, l: &[(String, Value)]) -> Res<bool> {
        let of = Of::Held(self.st.held(g));
        for (n, v) in l {
            if !self.look(m, &of, n)?.is_some_and(|x| same(&x, v)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub fn find(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let d = a.need(usize::from(n == "findnext"), "")?;
        let Some(Kind::Finder(f)) = uno_of(d).map(|u| u.kind) else { return fault(13) };
        let f = f.borrow().clone();
        if n == "replaceall" {
            return Ok(long(self.replace_all(m, &f)? as i64));
        }
        let mut l: Vec<Span> = self.hits(m, &f)?.into_iter().map(|h| h.span).collect();
        if f.back {
            l.reverse();
        }
        if n == "findall" {
            return Ok(self.give(Kind::Some(Rc::new(l.into_iter().map(|g| self.over(g)).collect()))));
        }
        let hit = if n == "findnext" {
            let Some(from) = self.held_of(a.need(0, "")?) else { return fault(13) };
            let g = self.st.span(&from);
            l.into_iter().find(|h| if f.back { h.e <= g.s } else { h.s >= g.e })
        } else {
            l.into_iter().next()
        };
        Ok(hit.map_or(Value::Nothing, |g| self.over(g)))
    }

    /// Replaces all hits, and gives their number.
    fn replace_all(&self, m: &mut Machine, f: &Finder) -> Res<usize> {
        let l = self.hits(m, f)?;
        let mut n = l.len();
        for h in l.into_iter().rev() {
            let g = self.st.held(h.span);
            if f.styles {
                self.set_look(m, &Of::Held(g), "parastylename", Value::text(&*f.with))?;
                continue;
            }
            // Only a new look, without a new text.
            if !(f.what.is_empty() && f.with.is_empty()) {
                self.insert(&g, &h.with, true)?;
            }
            for (k, v) in &f.new_looks {
                self.set_look(m, &Of::Held(g.clone()), k, v.clone())?;
            }
        }
        if !f.styles && !f.what.is_empty() && f.looks.is_empty() {
            n += self.replace_beside(m, f)?;
        }
        Ok(n)
    }

    /// The same in headers, footers, notes and comments.
    fn replace_beside(&self, m: &mut Machine, f: &Finder) -> Res<usize> {
        let doc = self.word(What::Doc);
        let mut sides: Vec<Side> = Vec::new();
        {
            let ed = self.st.ed.borrow();
            sides.extend((0..ed.doc.footnotes.len()).map(|i| Side::Note(false, i)));
            sides.extend((0..ed.doc.endnotes.len()).map(|i| Side::Note(true, i)));
        }
        for s in 0..self.st.section_ends().len() {
            for (footer, kind) in [(false, 1), (true, 1), (false, 2), (true, 2), (false, 3), (true, 3)] {
                // A section without a header of its own shows that of the section before.
                let own = s == 0 || self.st.ed.borrow().doc.sections.get(s - 1).is_some_and(|p| p.heads.is_some() || ![&p.header, &p.footer][usize::from(footer)].is_empty());
                if own && doc.has_head(s, footer, kind) {
                    sides.push(Side::Head(s, footer, kind));
                }
            }
        }
        if f.regular && matches!(f.what.as_str(), "$" | "^$") {
            return Ok(0);
        }
        let re = f.pattern()?;
        let mut n = 0;
        for s in sides {
            let t: Vec<char> = doc.side_text(s).chars().collect();
            let l = f.in_text(&re, &t)?;
            if l.is_empty() {
                continue;
            }
            n += l.len();
            if f.regular {
                let (mut new, mut last) = (String::new(), 0);
                for (a, b, with) in l {
                    new.extend(&t[last..a]);
                    new.push_str(&with.replace('\r', "\n"));
                    last = b;
                }
                new.extend(&t[last..]);
                doc.put_side(s, &new)?;
                continue;
            }
            // Word's search keeps the look of a header. A "^" starts a code there.
            let find = What::TextFind(s);
            let code = |t: &str| t.replace('^', "^^");
            for (k, v) in [("text", Value::text(code(&f.what))), ("matchcase", Value::Bool(f.case)), ("matchwholeword", Value::Bool(f.words)), ("matchwildcards", Value::Bool(false))] {
                self.tell(m, find.clone(), k, v)?;
            }
            self.tell(m, What::TextWith(s), "text", Value::text(code(&f.with)))?;
            let a = Args { items: Vec::new(), names: vec![("replace".into(), Value::Long(2))] };
            m.member(&super::word::thing(&self.st, find), "execute", &a)?;
        }
        Ok(n)
    }

    // ------------------------------------------------------------ recorded commands

    /// `dispatcher.executeDispatch(frame, ".uno:Bold", "", 0, args)`.
    pub fn dispatch(&self, m: &mut Machine, a: &Args) -> Res<Value> {
        let url = words(m, a, 1)?;
        let name = url.strip_prefix(".uno:").unwrap_or(&url).to_lowercase();
        let l = a.items.get(4).map_or(Ok(Vec::new()), properties)?;
        let st = self.st.clone();
        let get = |n: &str| l.iter().find(|x| x.0 == n || x.0.rsplit('.').next() == Some(n)).map(|x| x.1.clone());
        let first = l.first().map(|x| x.1.clone());
        let need = |n: &str| get(n).or_else(|| first.clone()).map_or_else(|| fault(5), Ok);
        let sel = st.sel.clone();
        let range = self.selection();
        let of = Of::Held(sel.clone());
        let g = st.span(&sel);
        let count = get("count").map_or(Ok(1), |v| v.to_i32())?;
        let extend = get("select").map_or(Ok(false), |v| v.to_bool())?;
        let to = |n: &str| Value::Long(i32::from(n.ends_with("sel") || extend));
        let toggle = |m: &mut Machine, n: &str, key: &str| -> Res<()> {
            let on = match get(n).or_else(|| first.clone()) {
                Some(v) => v.to_bool()?,
                None => self.ask(m, What::Font(of.clone()), key, vec![])?.to_i32()? == 0,
            };
            self.tell(m, What::Font(of.clone()), key, Value::Bool(on))
        };
        let look = |m: &mut Machine, n: &str, v: Value| self.set_look(m, &of, n, v).map(|_| ());
        // Word's units: 1 letter, 2 word, 3 sentence, 4 paragraph, 5 line, 6 document.
        let step = |m: &mut Machine, n: &str, unit: i32, k: i32, to: Value| self.ask(m, range.clone(), n, vec![Value::Long(unit), Value::Long(k), to]).map(|_| ());
        let jump = |m: &mut Machine, n: &str, unit: i32, to: Value| self.ask(m, range.clone(), n, vec![Value::Long(unit), to]).map(|_| ());
        let table = || {
            let u = self.unit(g.s);
            u.addr.cell.map(|_| u.addr.para).map_or_else(|| fail("The cursor is not in a table"), Ok)
        };
        let n = name.as_str();
        match n {
            "inserttext" => {
                let t = need("text")?.to_text()?;
                self.insert(&sel, &t, true)?;
                st.left.set(false);
                st.put(&sel, Span::at(st.span(&sel).e));
            }
            "insertpara" => _ = self.ask(m, range, "typeparagraph", vec![])?,
            "insertlinebreak" | "inserthardspace" | "insertnonbreakingspace" | "insertsofthyphen" | "inserthardhyphen" | "insertsymbol" => {
                let t = match n {
                    "insertlinebreak" => "\n".into(),
                    "insertsofthyphen" => "\u{ad}".into(),
                    "inserthardhyphen" => "\u{2011}".into(),
                    "insertsymbol" => need("symbols")?.to_text()?.to_string(),
                    _ => "\u{a0}".to_string(),
                };
                self.insert(&sel, &t, true)?;
                st.put(&sel, Span::at(st.span(&sel).e));
            }
            "insertpagebreak" => _ = self.ask(m, range, "insertbreak", vec![Value::Long(7)])?,
            "insertbreak" => match get("kind").map_or(Ok(3), |v| v.to_i32())? {
                1 => {
                    self.insert(&sel, "\n", true)?;
                    st.put(&sel, Span::at(st.span(&sel).e));
                }
                3 => _ = self.ask(m, range, "insertbreak", vec![Value::Long(7)])?,
                _ => return later("InsertBreak for columns"),
            },
            "gotostartofdoc" | "startofdocumentsel" | "gotostartofdocument" => jump(m, "homekey", 6, to(n))?,
            "gotoendofdoc" | "endofdocumentsel" | "gotoendofdocument" => jump(m, "endkey", 6, to(n))?,
            "gotostartofline" | "startoflinesel" => jump(m, "homekey", 5, to(n))?,
            "gotoendofline" | "endoflinesel" => jump(m, "endkey", 5, to(n))?,
            "gotostartofpara" | "startofparasel" => jump(m, "homekey", 4, to(n))?,
            "gotoendofpara" | "endofparasel" => {
                let end = self.unit(if st.left.get() { g.s } else { g.e }).inner().e;
                st.put(&sel, if n.ends_with("sel") || extend { Span::new(g.s, end) } else { Span::at(end) });
            }
            "goright" | "charrightsel" => step(m, "moveright", 1, count, to(n))?,
            "goleft" | "charleftsel" => step(m, "moveleft", 1, count, to(n))?,
            "godown" | "linedownsel" => step(m, "movedown", 5, count, to(n))?,
            "goup" | "lineupsel" => step(m, "moveup", 5, count, to(n))?,
            "gotonextword" | "wordrightsel" => step(m, "moveright", 2, count, to(n))?,
            "gotoprevword" | "wordleftsel" => step(m, "moveleft", 2, count, to(n))?,
            "gotonextpara" => step(m, "movedown", 4, count, to(n))?,
            "gotoprevpara" => step(m, "moveup", 4, count, to(n))?,
            "gotonextsentence" => step(m, "moveright", 3, count, to(n))?,
            "gotoprevsentence" => step(m, "moveleft", 3, count, to(n))?,
            "selectall" => st.put(&sel, Span { s: 0, e: st.total() - 1 }),
            "selectword" => {
                if let Some(w) = st.part_at(Part::Words, g.s) {
                    let k = Uno { kind: Kind::Cursor(st.held(Span::at(w.s)), Rc::default()), ..self.clone() };
                    k.text_member(m, "gotoendofword", &Args::of(vec![Value::Bool(true)]))?;
                    if let Kind::Cursor(h, _) = &k.kind {
                        st.put(&sel, st.span(h));
                    }
                }
            }
            "selectsentence" => _ = st.part_at(Part::Sentences, g.s).map(|w| st.put(&sel, w)),
            "delete" | "swbackspace" => {
                if n == "delete" {
                    self.ask(m, range, "delete", vec![])?;
                } else {
                    self.ask(m, range, "typebackspace", vec![])?;
                }
            }
            "deltoendofpara" | "deltoendofline" | "deltostartofpara" | "deltostartofline" => {
                let k = if n.ends_with("line") { st.part_at(Part::Lines, g.s).map_or(g, |l| Span { s: l.s, e: l.e.max(l.s + 1) - 1 }) } else { self.unit(g.s).inner() };
                st.delete(if n.contains("end") { Span::new(g.s, k.e) } else { Span::new(k.s, g.s) })?;
            }
            "deltoendofword" | "deltostartofword" => _ = self.ask(m, range, "delete", vec![Value::Long(2), Value::Long(if n.contains("end") { 1 } else { -1 })])?,
            "cut" | "copy" | "paste" => _ = self.ask(m, range, n, vec![])?,
            "pasteunformatted" => _ = self.ask(m, range, "pasteandformat", vec![Value::Long(22)])?,
            "bold" | "italic" => toggle(m, n, n)?,
            "strikeout" => toggle(m, n, "strikethrough")?,
            "superscript" | "subscript" => toggle(m, n, n)?,
            "smallcaps" => toggle(m, n, "smallcaps")?,
            "underline" | "underlinedouble" | "underlinesingle" => {
                let now = self.ask(m, What::Font(of.clone()), "underline", vec![])?.to_i32()?;
                let k = match get("underlinestyle").or_else(|| get("underline")) {
                    Some(v) if n == "underline" => v.to_i32()?,
                    _ if now != 0 => 0,
                    _ => if n == "underlinedouble" { 2 } else { 1 },
                };
                look(m, "charunderline", Value::Long(k))?;
            }
            "fontheight" => look(m, "charheight", need("height")?)?,
            "grow" | "shrink" => _ = self.ask(m, What::Font(of.clone()), n, vec![])?,
            "charfontname" => look(m, "charfontname", need("familyname")?)?,
            "color" | "fontcolor" => look(m, "charcolor", need("color")?)?,
            "charbackcolor" | "backcolor" | "charactercolor" | "charbackgroundext" => look(m, "charbackcolor", need("backcolor")?)?,
            "backgroundcolor" => {
                let c = color_for_word(&need("backgroundcolor")?)?;
                self.tell(m, What::Shading(of.clone()), "backgroundpatterncolor", c)?;
            }
            "leftpara" | "commonalignleft" => look(m, "paraadjust", Value::Long(0))?,
            "rightpara" | "commonalignright" => look(m, "paraadjust", Value::Long(1))?,
            "centerpara" | "commonalignhorizontalcenter" => look(m, "paraadjust", Value::Long(3))?,
            "justifypara" | "commonalignjustified" => look(m, "paraadjust", Value::Long(2))?,
            "spacepara1" | "spacepara15" | "spacepara2" => {
                let k = [("spacepara1", 0), ("spacepara15", 1), ("spacepara2", 2)].iter().find(|x| x.0 == n).map_or(0, |x| x.1);
                self.tell(m, What::Format(of.clone()), "linespacingrule", Value::Long(k))?;
            }
            "paraspaceincrease" | "paraspacedecrease" => {
                // LibreOffice goes by 0.1 cm.
                for k in ["paratopmargin", "parabottommargin"] {
                    let now = self.look(m, &of, k)?.map_or(Ok(0.0), |v| v.to_f64())?;
                    look(m, k, Value::Double((now + if n.ends_with("increase") { 100.0 } else { -100.0 }).max(0.0)))?;
                }
            }
            "incrementindent" | "decrementindent" => {
                let now = self.look(m, &of, "paraleftmargin")?.map_or(Ok(0.0), |v| v.to_f64())?;
                let step = 1251.0;
                look(m, "paraleftmargin", Value::Double((now + if n.starts_with("inc") { step } else { -step }).max(0.0)))?;
            }
            "defaultbullet" => _ = self.ask(m, What::ListFormat(sel), "applybulletdefault", vec![])?,
            "defaultnumbering" => _ = self.ask(m, What::ListFormat(sel), "applynumberdefault", vec![])?,
            "removebullets" => _ = self.ask(m, What::ListFormat(sel), "removenumbers", vec![])?,
            "decrementlevel" | "incrementlevel" => _ = self.ask(m, What::ListFormat(sel), if n.starts_with("inc") { "listindent" } else { "listoutdent" }, vec![])?,
            "styleapply" => {
                let family = get("familyname").map_or(Ok("ParagraphStyles".into()), |v| v.to_text())?;
                if !family.eq_ignore_ascii_case("ParagraphStyles") {
                    return later(&format!("StyleApply with {}", &*family));
                }
                look(m, "parastylename", need("style")?)?;
            }
            "resetattributes" => {
                let u = Uno { kind: Kind::View, ..self.clone() };
                u.text_member(m, "setallpropertiestodefault", &Args::default())?;
            }
            "uppercase" | "changecasetoupper" => self.tell(m, range, "case", Value::Long(1))?,
            "lowercase" | "changecasetolower" => self.tell(m, range, "case", Value::Long(0))?,
            "changecasetotitlecase" => self.tell(m, range, "case", Value::Long(2))?,
            "changecasetosentencecase" => self.tell(m, range, "case", Value::Long(4))?,
            "changecasetotogglecase" => self.tell(m, range, "case", Value::Long(5))?,
            "inserttable" => {
                let (r, c) = (get("rows").map_or(Ok(2), |v| v.to_i32())?, get("columns").map_or(Ok(2), |v| v.to_i32())?);
                let v = self.ask(m, What::List(List::Part(Part::Tables), st.held(self.all())), "add", vec![super::word::thing(&st, range), Value::Long(r), Value::Long(c), Value::Long(1)])?;
                if let Some(What::Table(t)) = what_of(&v) {
                    st.put(&sel, Span::at(st.span(&t).s));
                }
            }
            "insertrowsbefore" => _ = self.ask(m, range, "insertrowsabove", vec![Value::Long(1)])?,
            "insertrowsafter" => _ = self.ask(m, range, "insertrowsbelow", vec![Value::Long(1)])?,
            "insertrows" => _ = self.ask(m, range, if get("after").map_or(Ok(true), |v| v.to_bool())? { "insertrowsbelow" } else { "insertrowsabove" }, vec![Value::Long(get("amount").map_or(Ok(1), |v| v.to_i32())?)])?,
            "insertcolumnsbefore" => _ = self.ask(m, range, "insertcolumns", vec![])?,
            "insertcolumnsafter" | "insertcolumns" => _ = self.ask(m, range, "insertcolumnsright", vec![])?,
            "deleterows" => {
                table()?;
                self.ask(m, What::Row(sel), "delete", vec![])?;
            }
            "deletecolumns" => {
                let t = table()?;
                let (_, _, c1, _, c2) = self.word(What::Doc).block(&sel)?;
                self.ask(m, What::Col(st.held(st.table_span(t)), c1, c2), "delete", vec![])?;
            }
            "deletetable" => {
                let t = table()?;
                self.ask(m, What::Table(st.held(st.table_span(t))), "delete", vec![])?;
            }
            "mergecells" => {
                table()?;
                self.ask(m, What::List(List::Part(Part::Cells), sel), "merge", vec![])?;
            }
            "jumptonextcell" | "jumptoprevcell" => {
                let t = table()?;
                let all = st.cut(Part::Cells, st.table_span(t));
                let i = all.partition_point(|x| x.e <= g.s);
                let k = if n.contains("next") { Some(i + 1) } else { i.checked_sub(1) };
                if let Some(c) = k.and_then(|k| all.get(k)) {
                    st.put(&sel, Span::at(c.s));
                }
            }
            "insertfootnote" | "insertendnote" => {
                let word = super::word::thing(&st, range);
                self.ask(m, What::List(List::Notes(n == "insertendnote"), st.held(self.all())), "add", vec![word, Value::Missing, Value::text("")])?;
            }
            "insertbookmark" => {
                let t = need("bookmark")?;
                let word = super::word::thing(&st, range);
                self.ask(m, What::List(List::Bookmarks, st.held(self.all())), "add", vec![t, word])?;
            }
            "insertannotation" => {
                let word = super::word::thing(&st, range);
                self.ask(m, What::List(List::Comments, st.held(self.all())), "add", vec![word, need("text")?])?;
            }
            "insertpagenumberfield" | "insertpagecountfield" | "insertdatefield" | "inserttimefield" | "insertauthorfield" | "inserttitlefield" => {
                let k = match n {
                    "insertpagenumberfield" => "PageNumber",
                    "insertpagecountfield" => "PageCount",
                    "insertauthorfield" => "Author",
                    "inserttitlefield" => "docinfo.Title",
                    _ => "DateTime",
                };
                let f = self.service(&format!("com.sun.star.text.TextField.{k}"))?;
                if n == "inserttimefield" {
                    m.set_member(&f, "isdate", &Args::default(), Value::Bool(false), false)?;
                }
                let Some(Uno { kind: Kind::New(f), .. }) = super::writer::raw(&f) else { return fault(5) };
                self.insert_content(m, &self.give(Kind::View), &f, true)?;
            }
            "sethyperlink" | "inserthyperlink" => {
                let to = get("hyperlink.url").or_else(|| get("url")).map_or_else(|| fault(5), Ok)?.to_text()?.to_string();
                let text = get("hyperlink.text").or_else(|| get("text")).map_or(Ok("".into()), |v| v.to_text())?;
                let h = if text.is_empty() && !g.empty() { sel.clone() } else { st.held(self.insert(&sel, if text.is_empty() { &to } else { &text }, true)?) };
                st.letters(&h, &|r, _| r.link = Some(to.clone()));
            }
            "executesearch" => return self.recorded_search(m, &l),
            "trackchanges" => {
                let on = need("trackchanges")?.to_bool()?;
                st.ed.borrow_mut().track = on;
            }
            "acceptalltrackedchanges" | "rejectalltrackedchanges" => _ = self.ask(m, What::List(List::Changes, st.held(self.all())), if n.starts_with("acc") { "acceptall" } else { "rejectall" }, vec![])?,
            "save" => st.save.set(true),
            "undo" | "redo" => return later(&format!(".uno:{name}")),
            "controlcodes" | "ruler" | "spellonline" | "zoom" | "zoompage" | "updateall" | "updatefields" | "updateallindexes" | "repaginate" | "escape" => {}
            _ => return fail(format!("Voffice does not know the recorded command \"{url}\"")),
        }
        Ok(Value::Empty)
    }

    /// The search window as the recorder writes it.
    fn recorded_search(&self, m: &mut Machine, l: &[(String, Value)]) -> Res<Value> {
        let st = &self.st;
        let get = |n: &str| l.iter().find(|x| x.0.rsplit('.').next() == Some(n)).map(|x| x.1.clone());
        let on = |n: &str| get(n).map_or(Ok(false), |v| v.to_bool());
        let text = |n: &str| get(n).map_or(Ok(String::new()), |v| v.to_text().map(|t| t.to_string()));
        let flags = get("transliterateflags").map_or(Ok(1280), |v| v.to_i32())?;
        let kind = get("algorithmtype").map_or(Ok(0), |v| v.to_i32())?;
        if kind > 1 {
            return later("this kind of search");
        }
        // 256: small and capital letters are the same.
        let f = Finder { what: text("searchstring")?, with: text("replacestring")?, words: on("wordonly")?, case: flags & 256 == 0, back: on("backward")?, regular: kind == 1, styles: on("pattern")?, ..Finder::default() };
        let g = st.span(&st.sel);
        match get("command").map_or(Ok(0), |v| v.to_i32())? {
            3 => {
                self.replace_all(m, &f)?;
                return Ok(Value::Bool(true));
            }
            k => {
                let l = self.hits(m, &f)?;
                if k == 2 {
                    // The selected hit goes, and the next one is selected.
                    if let Some(h) = l.iter().find(|h| h.span == g) {
                        self.insert(&st.sel, &h.with, true)?;
                    }
                }
                let g = st.span(&st.sel);
                let l: Vec<Span> = self.hits(m, &f)?.into_iter().map(|h| h.span).collect();
                let hit = if f.back { l.iter().rev().find(|h| h.e <= g.s) } else { l.iter().find(|h| h.s >= g.e) };
                if let Some(h) = hit {
                    st.left.set(false);
                    st.put(&st.sel, *h);
                }
                Ok(Value::Bool(hit.is_some()))
            }
        }
    }
}
