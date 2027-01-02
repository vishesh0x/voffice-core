//! The objects of Word for a macro: the program, the document and its lists. `word_text` counts the places of the text,
//! `word_range` has the members of a range and of the selection, `word_look` those of formats, `word_find` those of the search and
//! `word_table` those of tables and sections.

use super::excel::{int_at, plain_at, text_at};
use super::run::{no_files, Args, Host, Machine, Obj, Thing};
use super::value::*;
use super::word_look::Of;
use super::word_names::WD;
pub(super) use super::word_text::{fail, End, Held, Span, State};
use crate::doc::{PStyle, Para};
use crate::edit::word::Kind;
use std::cell::RefCell;
use std::rc::Rc;

/// The parts that a text can be cut into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Chars,
    Words,
    Sentences,
    Paras,
    /// To the next line end that the text itself has: how a paragraph breaks on the page is not known here.
    Lines,
    Sections,
    Tables,
    Rows,
    Cells,
    Story,
}

/// A text that is not in the body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    /// The section, whether it is a footer, and its kind: 1 all pages, 2 the first, 3 even pages.
    Head(usize, bool, i32),
    /// A footnote (false) or an endnote, and all of them.
    Note(bool, usize),
    Notes(bool),
    Comment(usize),
}

/// The lists of a document or of a range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum List {
    Part(Part),
    Cols,
    Bookmarks,
    Comments,
    /// Footnotes (false) and endnotes.
    Notes(bool),
    Links,
    Fields,
    Changes,
    Pictures,
    Controls,
    Forms,
}

#[derive(Clone, Debug)]
pub(super) enum What {
    App,
    Docs,
    Doc,
    Window,
    /// The selection and ranges are the same thing: a held part of the text.
    Range(Rc<Held>),
    Para(Rc<Held>),
    Table(Rc<Held>),
    Row(Rc<Held>),
    Cell(Rc<Held>),
    /// The columns `a..=b` of a table.
    Col(Rc<Held>, usize, usize),
    List(List, Rc<Held>),
    Bookmark(String),
    Section(usize),
    Comment(usize),
    Note(bool, usize),
    Link(Rc<Held>),
    Field(Rc<Held>),
    Change(Rc<Held>),
    Picture(Rc<Held>),
    Stories,
    Styles,
    Style(PStyle, Option<String>),
    Font(Of),
    Format(Of),
    Borders(Of),
    Border(Of, i32),
    Shading(Of),
    Stops(Of),
    Stop(Of, f32),
    ListFormat(Rc<Held>),
    /// The kind of a list that a macro takes from a gallery: 1 bullets, 2 numbers, 3 levels.
    Template(i32),
    Find(Rc<Held>),
    /// What the search puts in place of a hit.
    With(Rc<Held>),
    Page(Option<usize>),
    Columns(Option<usize>),
    /// The headers (false) or footers of a section, and one of them: 1 all pages, 2 the first, 3 even pages.
    Heads(usize, bool),
    Head(usize, bool, i32),
    /// A text beside that of the document: a header, a note, a comment.
    Text(Side),
    TextFind(Side),
    TextWith(Side),
    Control(u32),
    /// Some controls, as a search by tag or title gives them.
    SomeControls(Rc<[u32]>),
    Choices(super::word_form::Form),
    Choice(super::word_form::Form, Rc<std::cell::Cell<usize>>),
    Form(Rc<Held>),
    /// The check box, the text or the list of a form field.
    FormPart(Rc<Held>, &'static str),
    /// A variable of the document, by its name in small letters.
    Variable(String),
    /// A thing whose settings are kept for the macro and have no effect.
    Quiet(&'static str),
}

#[derive(Clone, Debug)]
pub(super) struct Item {
    pub st: Rc<State>,
    pub what: What,
}

/// The program that the macros see.
pub(super) struct Word(pub Rc<State>);

pub(super) fn what_of(v: &Value) -> Option<What> {
    let Value::Object(Obj::Thing(t)) = v else { return None };
    Some(t.any().downcast_ref::<Item>()?.what.clone())
}

pub(super) fn missing<T>() -> Res<T> {
    fault_with(5941, "The part of the document that the macro asks for does not exist")
}

pub(super) fn yes(b: bool) -> Value {
    // Word tells True as a number, so that it can also tell "some of it".
    Value::Long(if b { -1 } else { 0 })
}

/// The words of a text, with the spaces behind them. Marks are words too.
fn words(t: &[char]) -> Vec<usize> {
    let kind = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            1
        } else if matches!(c, ' ' | '\u{a0}') {
            0
        } else if matches!(c, '\r' | '\u{7}' | '\t' | '\u{b}' | '\u{c}' | '\u{1}') {
            2
        } else {
            3
        }
    };
    let mut out = Vec::new();
    for (i, c) in t.iter().enumerate() {
        let k = kind(*c);
        let Some(b) = i.checked_sub(1).map(|i| t[i]) else {
            out.push(0);
            continue;
        };
        let before = kind(b);
        // An apostrophe or a point between letters is a part of the word.
        let next = t.get(i + 1).is_some_and(|c| kind(*c) == 1);
        let glue = matches!(c, '\'' | '\u{2019}') && before == 1 && next || matches!(b, '\'' | '\u{2019}') && k == 1 && i > 1 && kind(t[i - 2]) == 1;
        if k != 0 && k != 2 && (before != k || before == 0) && !glue || k == 2 && *c != '\u{7}' {
            out.push(i);
        }
    }
    out
}

/// Where the sentences of a text start.
fn sentences(t: &[char]) -> Vec<usize> {
    let mut out = vec![0];
    let mut ended = false;
    let mut space = false;
    for (i, c) in t.iter().enumerate() {
        if ended && space && !c.is_whitespace() {
            out.push(i);
            (ended, space) = (false, false);
        }
        if matches!(c, '.' | '!' | '?' | '\u{964}' | '\u{61f}') {
            ended = true;
            space = false;
        } else if *c == ' ' || *c == '\u{a0}' {
            space = true;
        } else if matches!(c, '\u{3002}' | '\u{ff01}' | '\u{ff1f}') {
            (ended, space) = (true, true);
        } else if !matches!(c, '"' | '\'' | ')' | ']' | '\u{201d}' | '\u{2019}') && *c != '\r' {
            (ended, space) = (false, false);
        }
    }
    out
}

impl State {
    /// The parts of a kind that a span touches.
    pub fn cut(&self, k: Part, g: Span) -> Rc<Vec<Span>> {
        let now = self.edits();
        if let Some((part, of, n, l)) = &*self.parts.borrow() {
            if (*part, *of, *n) == (k, g, now) {
                return l.clone();
            }
        }
        let l = Rc::new(self.cut_afresh(k, g));
        *self.parts.borrow_mut() = Some((k, g, now, l.clone()));
        l
    }

    fn cut_afresh(&self, k: Part, g: Span) -> Vec<Span> {
        let group = |same: &dyn Fn(&super::word_text::Unit, &super::word_text::Unit) -> bool, keep: &dyn Fn(&super::word_text::Unit) -> bool| -> Vec<Span> {
            self.with(|m| {
                let mut out: Vec<(super::word_text::Unit, Span)> = Vec::new();
                // The first part starts before the span too.
                let l = m.touched(g);
                let Some(first) = l.first() else { return Vec::new() };
                let mut a = m.index(first.at);
                while a > 0 && same(&m.units[a - 1], first) {
                    a -= 1;
                }
                let mut b = m.index(l[l.len() - 1].at);
                while b + 1 < m.units.len() && same(&m.units[b], &m.units[b + 1]) {
                    b += 1;
                }
                for u in m.units[a..=b].iter().filter(|u| keep(u)) {
                    match out.last_mut() {
                        Some((v, s)) if same(v, u) => s.e = u.at + u.len,
                        _ => out.push((*u, u.span())),
                    }
                }
                out.into_iter().map(|x| x.1).collect()
            })
        };
        match k {
            Part::Story => vec![Span { s: 0, e: self.total() }],
            Part::Paras => self.with(|m| m.touched(g).iter().filter(|u| u.end != End::Row).map(|u| u.span()).collect()),
            Part::Tables => group(&|a, b| a.addr.para == b.addr.para, &|u| u.addr.cell.is_some()),
            Part::Rows => group(&|a, b| a.addr.para == b.addr.para && a.addr.cell.map(|c| c.0) == b.addr.cell.map(|c| c.0), &|u| u.addr.cell.is_some()),
            Part::Cells => group(&|a, b| a.addr.same_story(&b.addr) && a.end != End::Row && b.end != End::Row && a.addr.cell.is_some(), &|u| u.addr.cell.is_some() && u.end != End::Row),
            Part::Sections => {
                let ends = self.section_ends();
                let mut s = 0;
                let all = ends.into_iter().map(|e| Span { s: std::mem::replace(&mut s, e), e });
                all.filter(|p| if g.empty() { p.s <= g.s && g.s < p.e } else { p.s < g.e && p.e > g.s }).collect()
            }
            Part::Chars => (g.s..g.e.max(g.s + 1).min(self.total())).map(|i| Span { s: i, e: i + 1 }).collect(),
            Part::Words | Part::Sentences | Part::Lines => {
                let mut out = Vec::new();
                for u in self.with(|m| m.touched(g).to_vec()).into_iter().filter(|u| u.end != End::Row) {
                    let t: Vec<char> = self.text(u.span()).chars().filter(|c| *c != '\u{7}').collect();
                    let starts = match k {
                        Part::Words => words(&t),
                        Part::Sentences => sentences(&t),
                        _ => std::iter::once(0).chain(t.iter().enumerate().filter(|x| *x.1 == '\u{b}').map(|x| x.0 + 1)).collect(),
                    };
                    let mut at = Vec::with_capacity(starts.len() + 1);
                    let (mut n, mut next) = (u.at, starts.iter().peekable());
                    for (i, c) in t.iter().enumerate() {
                        if next.peek() == Some(&&i) {
                            next.next();
                            at.push(n);
                        }
                        n += c.len_utf16() as u32;
                    }
                    at.push(u.at + u.len);
                    out.extend(at.windows(2).map(|w| Span { s: w[0], e: w[1] }).filter(|p| if g.empty() { p.s <= g.s && g.s < p.e } else { p.s < g.e && p.e > g.s }));
                }
                out
            }
        }
    }

    /// The part of a kind that a place is in.
    pub fn part_at(&self, k: Part, p: u32) -> Option<Span> {
        let p = p.min(self.total().saturating_sub(1));
        self.cut_afresh(k, Span::at(p)).into_iter().find(|g| g.s <= p && p < g.e)
    }

    /// Where each section ends.
    pub fn section_ends(&self) -> Vec<u32> {
        let ed = self.ed.borrow();
        self.with(|m| {
            let mut l: Vec<u32> = m.units.iter().filter(|u| u.addr.cell.is_none() && ed.doc.paras[u.addr.para].section_break).map(|u| u.at + u.len).collect();
            l.push(m.total);
            l
        })
    }

    /// The parts of the text whose letters have a thing (a link, a field), from one letter to the last one with the same thing.
    pub fn stretches<K: PartialEq>(&self, g: Span, key: impl Fn(&crate::doc::Run) -> Option<K>) -> Vec<(Span, K)> {
        let mut out: Vec<(Span, K)> = Vec::new();
        self.look(g, &mut |p, _, _, _, u| {
            let mut at = u.at;
            for r in p.runs.iter().filter(|_| !p.is_block()) {
                let e = at + r.text.encode_utf16().count() as u32;
                if let Some(k) = key(r).filter(|_| at < g.e.max(g.s + 1) && e > g.s && e > at) {
                    match out.last_mut() {
                        Some((s, o)) if s.e == at && *o == k => s.e = e,
                        _ => out.push((Span { s: at, e }, k)),
                    }
                }
                at = e;
            }
            true
        });
        out
    }

    /// Where a bookmark is.
    pub fn bookmark(&self, name: &str) -> Option<Span> {
        let all = Span { s: 0, e: self.total() };
        let hits = self.stretches(all, |r| r.marks.as_ref()?.iter().any(|m| m.eq_ignore_ascii_case(name)).then_some(()));
        if let (Some(a), Some(b)) = (hits.first(), hits.last()) {
            return Some(Span { s: a.0.s, e: b.0.e });
        }
        let i = self.ed.borrow().doc.bookmarks.iter().find(|b| b.name.eq_ignore_ascii_case(name))?.para?;
        if let Some(p) = self.points.borrow().iter().rev().find(|p| p.0.eq_ignore_ascii_case(name)) {
            return Some(self.span(&p.1));
        }
        self.with(|m| m.units.get(m.units.partition_point(|u| u.addr.para < i)).map(|u| Span::at(u.at)))
    }

    /// The names of the bookmarks that a person made, in the order of their names.
    pub fn bookmark_names(&self) -> Vec<String> {
        let ed = self.ed.borrow();
        let mut l: Vec<String> = ed.doc.bookmarks.iter().map(|b| b.name.clone()).collect();
        for p in &ed.doc.paras {
            l.extend(p.runs.iter().filter_map(|r| r.marks.as_ref()).flat_map(|m| m.iter().cloned()));
        }
        l.retain(|n| !n.starts_with('_'));
        l.sort_by_key(|n| n.to_lowercase());
        l.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        l
    }
}

/// The built-in styles: the name, Word's number, the style of Voffice, and the id that files use.
const STYLES: &[(&str, i32, PStyle, &str)] = &[
    ("Normal", -1, PStyle::Body, ""),
    ("Heading 1", -2, PStyle::H1, "Heading1"),
    ("Heading 2", -3, PStyle::H2, "Heading2"),
    ("Heading 3", -4, PStyle::H3, "Heading3"),
    ("Heading 4", -5, PStyle::H4, "Heading4"),
    ("Heading 5", -6, PStyle::H5, "Heading5"),
    ("Heading 6", -7, PStyle::H6, "Heading6"),
    ("Title", -63, PStyle::Title, "Title"),
    ("Subtitle", -75, PStyle::Subtitle, "Subtitle"),
    ("Quote", -181, PStyle::Quote, "Quote"),
    ("List Bullet", -49, PStyle::Bullet, "ListBullet"),
    ("List Number", -50, PStyle::Number, "ListNumber"),
    ("List Paragraph", -180, PStyle::Body, "ListParagraph"),
    ("HTML Preformatted", -102, PStyle::Code, "HTMLPreformatted"),
    ("Caption", -35, PStyle::Body, "Caption"),
];

/// A style name or id without what differs between the two.
fn key(s: &str) -> String {
    s.replace("_20_", " ").chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

impl State {
    /// The style with a name, or with Word's number.
    pub fn style(&self, v: &Value) -> Res<(PStyle, Option<String>)> {
        if let Some(What::Style(s, id)) = what_of(v) {
            return Ok((s, id));
        }
        let no = |n: &str| fault_with(5834, format!("There is no style with the name \"{n}\""));
        let ed = self.ed.borrow();
        let of_file = |k: &str| ed.doc.looks.by_id.iter().find(|(id, _)| key(id.strip_prefix("VofficeCustom:").unwrap_or(id)) == k).map(|x| x.0.clone());
        let built = |x: &(&str, i32, PStyle, &str)| {
            let id = of_file(&key(x.0)).or_else(|| (x.2 == PStyle::Body && !x.3.is_empty()).then(|| x.3.to_string()));
            (x.2, id)
        };
        if let Some(n) = v.whole().filter(|_| !matches!(v, Value::Text(_))) {
            return STYLES.iter().find(|x| i64::from(x.1) == n).map(built).map_or_else(|| no(&n.to_string()), Ok);
        }
        let name = v.to_text()?;
        let k = key(&name);
        if let Some(x) = STYLES.iter().find(|x| key(x.0) == k) {
            return Ok(built(x));
        }
        let Some(id) = of_file(&k) else { return no(&name) };
        // What the style of the file is for the app is seen where it is in use.
        let used = ed.doc.paras.iter().find(|p| p.style_id.as_deref() == Some(&id)).map_or(PStyle::Body, |p| p.style);
        Ok((used, Some(id)))
    }
}

/// The name that Word shows for a style.
pub(super) fn style_name(s: PStyle, id: Option<&str>) -> String {
    let own = id.map(|i| i.strip_prefix("VofficeCustom:").unwrap_or(i)).filter(|i| !i.is_empty() && !i.eq_ignore_ascii_case("standard"));
    match own {
        Some(i) => STYLES.iter().find(|x| key(x.0) == key(i)).map_or_else(|| i.replace("_20_", " "), |x| x.0.to_string()),
        None => STYLES.iter().find(|x| x.2 == s).map_or("Normal", |x| x.0).to_string(),
    }
}

pub(super) fn thing(st: &Rc<State>, what: What) -> Value {
    Value::Object(Obj::Thing(Rc::new(Item { st: st.clone(), what })))
}

/// The names that need no object before them.
const APP: &[&str] = &[
    "application", "activedocument", "documents", "selection", "activewindow", "windows", "options", "wordbasic", "system", "normaltemplate", "templates", "dialogs", "tasks", "listgalleries", "commandbars", "statusbar",
    "centimeterstopoints", "inchestopoints", "millimeterstopoints", "picastopoints", "linestopoints", "pixelstopoints", "pointstocentimeters", "pointstoinches", "pointstomillimeters", "pointstopicas", "pointstolines",
    "pointstopixels", "autocorrect", "cleanstring", "macrocontainer",
];

/// The members of the document that its own module uses without an object.
const DOC: &[&str] = &[
    "range", "content", "paragraphs", "tables", "bookmarks", "sections", "styles", "words", "sentences", "characters", "inlineshapes", "shapes", "fields", "formfields", "contentcontrols", "hyperlinks", "comments", "footnotes",
    "endnotes", "revisions", "variables", "pagesetup", "save", "saveas", "saveas2", "close", "fullname", "path", "printout", "acceptallrevisions", "rejectallrevisions", "computestatistics", "builtindocumentproperties",
    "customdocumentproperties", "trackrevisions", "undo", "goto", "storyranges", "selectcontentcontrolsbytag", "selectcontentcontrolsbytitle", "protect", "unprotect", "protectiontype", "saved",
];

impl Host for Word {
    fn knows(&self, n: &str) -> bool {
        APP.contains(&n) || WD.binary_search_by(|x| x.0.cmp(n)).is_ok()
    }

    fn get(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        if let Ok(i) = WD.binary_search_by(|x| x.0.cmp(n)) {
            return Ok(Value::Long(WD[i].1));
        }
        let app = Item { st: self.0.clone(), what: What::App };
        if n == "application" { Ok(app.give(What::App)) } else { app.app(m, n, a) }
    }

    fn set(&self, m: &mut Machine, n: &str, a: &Args, v: Value) -> Res<()> {
        if n == "statusbar" {
            return Item { st: self.0.clone(), what: What::App }.set(m, n, a, v);
        }
        let o = self.get(m, n, a)?;
        m.set_member(&o, "", &Args::default(), v, false)
    }

    fn own(&self, module: &str, name: &str) -> bool {
        module.eq_ignore_ascii_case("thisdocument") && DOC.contains(&name)
    }

    fn module(&self, name: &str) -> Option<Value> {
        name.eq_ignore_ascii_case("thisdocument").then(|| thing(&self.0, What::Doc))
    }

    fn square(&self, _m: &mut Machine, _text: &str) -> Res<Value> {
        fault(438)
    }

    fn make(&self, name: &str) -> Option<Value> {
        let own = || Of::Own(Rc::new(RefCell::new((crate::doc::Run::default(), Para::default()))));
        match name.strip_prefix("word.").unwrap_or(name) {
            "paragraphformat" => Some(thing(&self.0, What::Format(own()))),
            "font" => Some(thing(&self.0, What::Font(own()))),
            _ => None,
        }
    }
}

impl Thing for Item {
    fn type_name(&self) -> String {
        match &self.what {
            What::App => "Application",
            What::Docs => "Documents",
            What::Doc => "Document",
            What::Window => "Window",
            What::Range(h) if Rc::ptr_eq(h, &self.st.sel) => "Selection",
            What::Range(_) | What::Text(_) => "Range",
            What::Para(_) => "Paragraph",
            What::Table(_) => "Table",
            What::Row(_) => "Row",
            What::Cell(_) => "Cell",
            What::Col(..) => "Column",
            What::List(l, _) => match l {
                List::Part(Part::Chars) => "Characters",
                List::Part(Part::Words) => "Words",
                List::Part(Part::Sentences) => "Sentences",
                List::Part(Part::Paras) => "Paragraphs",
                List::Part(Part::Sections) => "Sections",
                List::Part(Part::Tables) => "Tables",
                List::Part(Part::Rows) => "Rows",
                List::Part(Part::Cells) => "Cells",
                List::Part(_) => "Range",
                List::Cols => "Columns",
                List::Bookmarks => "Bookmarks",
                List::Comments => "Comments",
                List::Notes(false) => "Footnotes",
                List::Notes(true) => "Endnotes",
                List::Links => "Hyperlinks",
                List::Fields => "Fields",
                List::Changes => "Revisions",
                List::Pictures => "InlineShapes",
                List::Controls => "ContentControls",
                List::Forms => "FormFields",
            },
            What::Bookmark(_) => "Bookmark",
            What::Section(_) => "Section",
            What::Comment(_) => "Comment",
            What::Note(false, _) => "Footnote",
            What::Note(true, _) => "Endnote",
            What::Link(_) => "Hyperlink",
            What::Field(_) => "Field",
            What::Change(_) => "Revision",
            What::Picture(_) => "InlineShape",
            What::Stories => "StoryRanges",
            What::Styles => "Styles",
            What::Style(..) => "Style",
            What::Font(_) => "Font",
            What::Format(_) => "ParagraphFormat",
            What::Borders(_) => "Borders",
            What::Border(..) => "Border",
            What::Shading(_) => "Shading",
            What::Stops(_) => "TabStops",
            What::Stop(..) => "TabStop",
            What::ListFormat(_) => "ListFormat",
            What::Template(_) => "ListTemplate",
            What::Find(_) | What::TextFind(_) => "Find",
            What::With(_) | What::TextWith(_) => "Replacement",
            What::Page(_) => "PageSetup",
            What::Columns(_) => "TextColumns",
            What::Heads(..) => "HeadersFooters",
            What::Head(..) => "HeaderFooter",
            What::Control(_) => "ContentControl",
            What::SomeControls(_) => "ContentControls",
            What::Choices(_) => "ListEntries",
            What::Choice(..) => "ListEntry",
            What::Form(_) => "FormField",
            What::FormPart(_, n) => n,
            What::Variable(_) => "Variable",
            What::Quiet(n) => n,
        }
        .into()
    }

    fn get(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        match n {
            "application" => return Ok(self.give(What::App)),
            "creator" => return Ok(Value::Long(0)),
            "document" if !matches!(self.what, What::App) => return Ok(self.give(What::Doc)),
            _ => {}
        }
        match &self.what {
            What::App => self.app(m, n, a),
            What::Docs => match n {
                "count" => Ok(Value::Long(1)),
                "" | "item" => Ok(self.give(What::Doc)),
                _ => no_files(&format!("Documents.{n}")),
            },
            What::Doc => self.doc(m, n, a),
            What::Window => match n {
                "selection" => Ok(self.give(What::Range(self.st.sel.clone()))),
                "caption" | "" => Ok(Value::text(self.st.name.clone())),
                "count" => Ok(Value::Long(1)),
                "item" => Ok(self.give(What::Window)),
                "close" | "printout" | "newwindow" => no_files(&format!("Window.{n}")),
                _ => self.quiet(n),
            },
            What::Range(h) => self.range(m, h, n, a),
            What::Para(h) => self.para(m, h, n, a),
            What::Table(h) => self.table(m, h, n, a),
            What::Row(h) => self.row(m, h, n, a),
            What::Cell(h) => self.cell(m, h, n, a),
            What::Col(h, a1, b) => self.col(m, h, (*a1, *b), n, a),
            What::List(l, h) => self.list(m, *l, h, n, a),
            What::Bookmark(name) => self.one_bookmark(m, name, n, a),
            What::Section(i) => self.section(m, *i, n, a),
            What::Comment(i) => self.comment(*i, n),
            What::Note(end, i) => self.note(*end, *i, n),
            What::Link(h) => self.link(m, h, n, a),
            What::Field(h) => self.field(h, n),
            What::Change(h) => self.one_change(h, n),
            What::Picture(h) => self.picture(h, n),
            What::Stories => match n {
                "count" => Ok(Value::Long(self.stories().len() as i32)),
                _ => self.doc(m, "storyranges", a),
            },
            What::Styles => match n {
                "count" => Ok(Value::Long(self.styles().len() as i32)),
                "" | "item" => {
                    let v = plain_at(m, a, 0, "index")?.unwrap_or_default();
                    // A number above 0 counts the list, one below 0 is a built-in style.
                    if let Some(i) = v.whole().filter(|i| *i > 0 && !matches!(v, Value::Text(_))) {
                        return self.styles().into_iter().nth(i as usize - 1).map_or_else(missing, |w| Ok(self.give(w)));
                    }
                    let (s, id) = self.st.style(&v).map_err(|e| Fault { number: 5941, ..e })?;
                    Ok(self.give(What::Style(s, id)))
                }
                "add" => fail("Macros in Voffice cannot make styles yet"),
                _ => fault(438),
            },
            What::Style(s, id) => self.style(*s, id.as_deref(), n),
            What::Font(of) => self.font(m, of, n),
            What::Format(of) => self.format(m, of, n, a),
            What::Borders(of) => self.borders(m, of, n, a),
            What::Border(of, side) => self.border(of, *side, n),
            What::Shading(of) => self.shading(of, n),
            What::Stops(of) => self.stops(m, of, n, a),
            What::Stop(of, at) => self.stop(of, *at, n),
            What::ListFormat(h) => self.list_format(m, h, n, a),
            What::Template(k) => match n {
                "listtemplates" | "listlevels" | "" | "item" => Ok(self.give(What::Template(*k))),
                _ => self.quiet(n),
            },
            What::Find(h) => self.find(m, h, n, a),
            What::With(h) => self.with(h, n),
            What::Page(s) => self.page(*s, n),
            What::Columns(s) => match n {
                "count" => Ok(Value::Long(self.st.page(*s).cols.max(1))),
                "spacing" => Ok(Value::Single(self.st.page(*s).col_gap)),
                "setcount" => self.set_page(*s, "columns", a.need(0, "numcolumns")?.clone()).map(|()| Value::Empty),
                _ => self.quiet(n),
            },
            What::Heads(s, f) => match n {
                "count" => Ok(Value::Long(3)),
                "" | "item" => match int_at(m, a, 0, "index")?.unwrap_or(1) {
                    k @ 1..=3 => Ok(self.give(What::Head(*s, *f, k))),
                    _ => missing(),
                },
                _ => fault(438),
            },
            What::Head(s, f, k) => self.head(*s, *f, *k, n),
            What::Text(s) => self.side(m, *s, n, a),
            What::TextFind(s) => self.side_find(m, *s, n, a),
            What::TextWith(s) => self.finder_with(&self.st.side_finder(*s), n),
            What::Control(i) => self.control(m, *i, n, a),
            What::SomeControls(l) => self.controls(m, l.to_vec(), n, a),
            What::Choices(f) => self.choice_list(m, f, n, a),
            What::Choice(f, i) => self.choice(f, i, n),
            What::Form(h) => self.form(h, n),
            What::FormPart(h, k) => self.form_part(m, h, k, n, a),
            What::Variable(v) => self.variable(v, n),
            What::Quiet(k) => self.quiet_member(m, k, n, a),
        }
    }

    fn set(&self, m: &mut Machine, n: &str, a: &Args, v: Value) -> Res<()> {
        let object = matches!(v, Value::Object(_));
        let v = if object { v } else { m.plain(v)? };
        match &self.what {
            What::App => match n {
                "statusbar" => {
                    let t = if matches!(v, Value::Bool(false)) { String::new() } else { v.to_text()?.to_string() };
                    m.screen.status(&t);
                    Ok(())
                }
                "selection" | "activedocument" | "documents" | "name" | "version" => fault(383),
                _ => {
                    self.keep(n, v);
                    Ok(())
                }
            },
            What::Doc => self.set_doc(m, n, v),
            What::Range(h) => self.set_range(m, h, n, a, v),
            What::Para(h) => match n {
                "range" => self.set_range(m, h, "text", a, v),
                "style" => self.set_range(m, h, n, a, v),
                "format" => self.set_whole_format(&Of::Held(h.clone()), &v),
                _ => self.set_format(m, &Of::Held(h.clone()), n, v),
            },
            What::Table(h) => self.set_table(m, h, n, v),
            What::Row(h) | What::Cell(h) => self.set_cells(m, h, n, v),
            What::Col(h, x, y) => self.set_col(h, (*x, *y), n, v),
            What::List(List::Part(p), h) => match (p, n) {
                (Part::Rows, "alignment" | "leftindent" | "headingformat" | "height" | "heightrule" | "allowbreakacrosspages" | "spacebetweencolumns") => self.set_cells(m, h, n, v),
                (Part::Cells, _) => self.set_cells(m, h, n, v),
                _ => self.set_format(m, &Of::Held(h.clone()), n, v),
            },
            What::List(List::Cols, h) => self.set_col(h, (0, usize::MAX), n, v),
            What::Bookmark(name) => match self.st.bookmark(name) {
                Some(g) => self.set_range(m, &self.st.held(g), if n == "range" { "text" } else { n }, a, v),
                None => missing(),
            },
            What::Section(i) => match n {
                "pagesetup" => fault(438),
                _ => self.set_page(Some(*i), n, v),
            },
            What::Comment(i) => self.set_comment(*i, n, v),
            What::Note(end, i) => match n {
                "range" | "text" => {
                    let (end, i, t) = (*end, *i, v.to_text()?);
                    self.st.ed.borrow_mut().set_note(end, i, &t);
                    Ok(())
                }
                _ => fault(438),
            },
            What::Link(h) => self.set_link(m, h, n, a, v),
            What::Style(s, id) => self.set_style_member(*s, id.as_deref(), n, v),
            What::Font(of) => self.set_font(of, n, v),
            What::Format(of) => self.set_format(m, of, n, v),
            What::Borders(of) => self.set_borders(of, n, v),
            What::Border(of, side) => self.set_border(of, &[*side], n, v),
            What::Shading(of) => self.set_shading(of, n, v),
            What::ListFormat(h) => match n {
                "listlevelnumber" => {
                    let l = v.to_i32()?.clamp(1, 9) - 1;
                    self.st.reshape(self.st.span(h), &mut |p, _, _, _| p.level = if crate::doc::lists::is_list(p) { l } else { p.level });
                    Ok(())
                }
                _ => fault(438),
            },
            What::Find(h) => self.set_find(h, n, v),
            What::With(h) => self.set_with(h, n, v),
            What::Page(s) => self.set_page(*s, n, v),
            What::Head(s, f, k) => match n {
                "range" => self.put_side(Side::Head(*s, *f, *k), &v.to_text()?),
                _ => {
                    self.keep(n, v);
                    Ok(())
                }
            },
            What::Text(s) => match n {
                "" | "text" => self.put_side(*s, &v.to_text()?),
                _ => fail(format!("Macros in Voffice cannot change \"{n}\" of a header, a note or a comment yet")),
            },
            What::TextFind(s) => self.set_finder(&self.st.side_finder(*s), n, v),
            What::TextWith(s) => self.set_finder_with(&self.st.side_finder(*s), n, v),
            What::Field(_) | What::Change(_) | What::Docs | What::Styles | What::Stories | What::Stops(_) | What::Stop(..) | What::List(..) | What::Heads(..) => fault(438),
            What::Control(i) => self.set_control(*i, n, v),
            What::Choice(f, i) => self.set_choice(f, i, n, &v),
            What::Form(h) => self.set_form(h, n, v),
            What::FormPart(h, k) => self.set_form_part(h, k, n, v),
            What::SomeControls(_) | What::Choices(_) => fault(438),
            What::Variable(name) => match n {
                "" | "value" => {
                    self.put_variable(name, v);
                    Ok(())
                }
                _ => fault(438),
            },
            What::Window | What::Quiet(_) | What::Template(_) | What::Picture(_) | What::Columns(_) => {
                self.keep(n, v);
                Ok(())
            }
        }
    }

    fn each(&self, m: &mut Machine) -> Res<Vec<Value>> {
        let st = &self.st;
        Ok(match &self.what {
            What::List(l, h) => self.items(*l, h)?,
            What::Docs => vec![self.give(What::Doc)],
            What::SomeControls(l) => l.iter().map(|i| self.give(What::Control(*i))).collect(),
            What::Choices(f) => {
                let n = self.get(m, "count", &Args::default())?.to_i32()?;
                (0..n as usize).map(|i| self.give(What::Choice(f.clone(), Rc::new(std::cell::Cell::new(i))))).collect()
            }
            What::Stories => self.stories().into_iter().map(|s| s.1).collect(),
            What::Styles => self.styles().into_iter().map(|s| self.give(s)).collect(),
            What::Heads(s, f) => (1..=3).map(|k| self.give(What::Head(*s, *f, k))).collect(),
            What::Borders(of) => (-4..=-1).rev().map(|k| self.give(What::Border(of.clone(), k))).collect(),
            What::Stops(of) => self.stop_places(of).into_iter().map(|s| self.give(What::Stop(of.clone(), s.at))).collect(),
            What::Quiet("Variables") => st.settings.borrow().iter().filter_map(|x| x.0.strip_prefix("Variable.")).map(|n| self.give(What::Variable(n.into()))).collect(),
            What::Quiet(_) | What::Window => Vec::new(),
            // For Each over a row or a range goes through its cells or its letters.
            What::Row(_) => {
                let l = self.get(m, "cells", &Args::default())?;
                return m.each(l);
            }
            _ => return fault(438),
        })
    }

    fn identity(&self) -> String {
        match &self.what {
            What::Range(h) => format!("{:p}", Rc::as_ptr(h)),
            What::Para(h) | What::Table(h) | What::Row(h) | What::Cell(h) | What::Link(h) | What::Field(h) | What::Change(h) | What::Picture(h) => {
                let g = self.st.span(h);
                format!("{} {} {}", self.type_name(), g.s, g.e)
            }
            w => format!("{w:?}"),
        }
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

impl Item {
    pub fn give(&self, what: What) -> Value {
        thing(&self.st, what)
    }

    /// A new range over a part of the text.
    pub fn over(&self, g: Span) -> Value {
        self.give(What::Range(self.st.held(g)))
    }

    /// A list, or one of its items when the call has values.
    pub fn list_of(&self, m: &mut Machine, l: List, h: &Rc<Held>, a: &Args) -> Res<Value> {
        let l = self.give(What::List(l, h.clone()));
        if a.is_empty() { Ok(l) } else { m.member(&l, "", a) }
    }

    /// Keeps a setting that has no effect here, so that the macro can read it again.
    pub fn keep(&self, n: &str, v: Value) {
        let key = format!("{}.{n}", self.type_name());
        let mut l = self.st.settings.borrow_mut();
        l.retain(|x| x.0 != key);
        l.push((key, v));
    }

    pub fn kept(&self, n: &str) -> Option<Value> {
        let key = format!("{}.{n}", self.type_name());
        self.st.settings.borrow().iter().find(|x| x.0 == key).map(|x| x.1.clone())
    }

    pub fn quiet(&self, n: &str) -> Res<Value> {
        Ok(self.kept(n).unwrap_or_else(|| self.give(What::Quiet("Object"))))
    }

    fn quiet_member(&self, m: &mut Machine, k: &str, n: &str, a: &Args) -> Res<Value> {
        match (k, n) {
            ("Variables", "" | "item") => {
                let name = text_at(m, a, 0, "index")?.unwrap_or_default().to_lowercase();
                Ok(self.give(What::Variable(name)))
            }
            ("Variables", "count") => Ok(Value::Long(self.st.settings.borrow().iter().filter(|x| x.0.starts_with("Variable.")).count() as i32)),
            ("Variables", "add") => {
                let name = text_at(m, a, 0, "name")?.unwrap_or_default().to_lowercase();
                let v = plain_at(m, a, 1, "value")?.unwrap_or_else(|| Value::text(""));
                self.put_variable(&name, v);
                Ok(self.give(What::Variable(name)))
            }
            ("WordBasic", "msgbox") => m.member(&self.give(What::App), "msgbox", a),
            ("WordBasic", "screenupdating" | "screenrefresh" | "disableautomacros") => Ok(Value::Empty),
            ("WordBasic", "insert") => {
                let t = text_at(m, a, 0, "text")?.unwrap_or_default();
                self.range(m, &self.st.sel.clone(), "typetext", &Args::of(vec![Value::text(t)]))
            }
            ("WordBasic", _) => fail(format!("Macros in Voffice cannot use \"WordBasic.{n}\" yet")),
            (_, "count") => Ok(Value::Long(0)),
            ("Object", "") if a.is_empty() => Ok(Value::text("")),
            ("Options", "defaultborderlinestyle") => Ok(self.kept(n).unwrap_or(Value::Long(1))),
            ("Options", "defaultborderlinewidth") => Ok(self.kept(n).unwrap_or(Value::Long(4))),
            ("Options", "defaultbordercolor") => Ok(self.kept(n).unwrap_or(Value::Long(-16_777_216))),
            ("Options" | "View", _) => Ok(self.kept(n).unwrap_or(Value::Bool(false))),
            ("Property", "" | "value") => Ok(self.kept("value").unwrap_or_else(|| Value::text(""))),
            _ => self.quiet(n),
        }
    }

    fn put_variable(&self, name: &str, v: Value) {
        let key = format!("Variable.{name}");
        let mut l = self.st.settings.borrow_mut();
        l.retain(|x| x.0 != key);
        l.push((key, v));
    }

    fn variable(&self, name: &str, n: &str) -> Res<Value> {
        let key = format!("Variable.{name}");
        match n {
            "" | "value" => Ok(self.st.settings.borrow().iter().find(|x| x.0 == key).map_or_else(|| Value::text(""), |x| x.1.clone())),
            "name" => Ok(Value::text(name)),
            "delete" => {
                self.st.settings.borrow_mut().retain(|x| x.0 != key);
                Ok(Value::Empty)
            }
            _ => fault(438),
        }
    }

    pub fn app(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let turn = |m: &mut Machine, by: f64, back: bool| -> Res<Value> {
            let v = plain_at(m, a, 0, "value")?.unwrap_or_default().to_f64()?;
            Ok(Value::Single(if back { v / by } else { v * by } as f32))
        };
        Ok(match n {
            "" | "name" => Value::text("Microsoft Word"),
            "activedocument" | "macrocontainer" => self.give(What::Doc),
            "documents" => if a.is_empty() { self.give(What::Docs) } else { self.give(What::Doc) },
            "selection" => self.give(What::Range(st.sel.clone())),
            "activewindow" | "windows" => self.give(What::Window),
            "centimeterstopoints" => turn(m, 72.0 / 2.54, false)?,
            "millimeterstopoints" => turn(m, 72.0 / 25.4, false)?,
            "inchestopoints" => turn(m, 72.0, false)?,
            "picastopoints" | "linestopoints" => turn(m, 12.0, false)?,
            "pixelstopoints" => turn(m, 0.75, false)?,
            "pointstocentimeters" => turn(m, 72.0 / 2.54, true)?,
            "pointstomillimeters" => turn(m, 72.0 / 25.4, true)?,
            "pointstoinches" => turn(m, 72.0, true)?,
            "pointstopicas" | "pointstolines" => turn(m, 12.0, true)?,
            "pointstopixels" => turn(m, 0.75, true)?,
            "version" => Value::text("16.0"),
            "build" => Value::text("16.0.0"),
            // The name of the person stays private.
            "username" | "userinitials" | "useraddress" => self.kept(n).unwrap_or_else(|| Value::text("")),
            "path" | "startuppath" | "activeprinter" => Value::text(""),
            "pathseparator" => Value::text("/"),
            "screenupdating" | "visible" | "displaystatusbar" => self.kept(n).unwrap_or(Value::Bool(true)),
            "displayalerts" => self.kept(n).unwrap_or(Value::Long(-1)),
            "statusbar" => Value::text(""),
            "screenrefresh" | "activate" | "undobreak" | "repeat" => Value::Empty,
            "international" | "language" => self.kept(n).unwrap_or(Value::Long(1033)),
            "listgalleries" => self.give(What::Template(int_at(m, a, 0, "index")?.unwrap_or(1).clamp(1, 3))),
            "cleanstring" => {
                let t = text_at(m, a, 0, "string")?.unwrap_or_default();
                Value::text(t.chars().filter(|c| !c.is_control() || matches!(c, '\r' | '\t' | '\n')).collect::<String>())
            }
            "run" => m.run_by_name(a)?,
            "msgbox" => m.builtin("msgbox", a)?,
            "options" => self.give(What::Quiet("Options")),
            "wordbasic" => self.give(What::Quiet("WordBasic")),
            "autocorrect" | "commandbars" | "normaltemplate" | "templates" | "customizationcontext" | "keybindings" => self.give(What::Quiet("Object")),
            "quit" | "ontime" | "printout" | "filedialog" | "dialogs" | "tasks" | "system" | "shell" | "mailmessage" | "getaddress" | "changefileopendirectory" | "addins" | "comaddins" => return no_files(&format!("Application.{n}")),
            _ => match self.kept(n) {
                Some(v) => v,
                None => return fault(438),
            },
        })
    }

    fn doc(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let all = Span { s: 0, e: st.total() };
        let whole = || st.held(all);
        let part = |m: &mut Machine, p: Part| self.list_of(m, List::Part(p), &whole(), a);
        Ok(match n {
            "" | "name" => Value::text(st.name.clone()),
            "fullname" => Value::text(st.name.clone()),
            "path" => Value::text(""),
            "range" => {
                let s = int_at(m, a, 0, "start")?.unwrap_or(0);
                let e = int_at(m, a, 1, "end")?.unwrap_or(all.e as i32);
                if s < 0 || e < s || s as u32 > all.e {
                    return fault_with(4608, "The value is outside the document");
                }
                self.over(Span::new(s as u32, (e as u32).min(all.e)))
            }
            "content" => self.over(all),
            "paragraphs" => part(m, Part::Paras)?,
            "words" => part(m, Part::Words)?,
            "sentences" => part(m, Part::Sentences)?,
            "characters" => part(m, Part::Chars)?,
            "tables" => part(m, Part::Tables)?,
            "sections" => part(m, Part::Sections)?,
            "bookmarks" => self.list_of(m, List::Bookmarks, &whole(), a)?,
            "comments" => self.list_of(m, List::Comments, &whole(), a)?,
            "footnotes" => self.list_of(m, List::Notes(false), &whole(), a)?,
            "endnotes" => self.list_of(m, List::Notes(true), &whole(), a)?,
            "hyperlinks" => self.list_of(m, List::Links, &whole(), a)?,
            "fields" => self.list_of(m, List::Fields, &whole(), a)?,
            "revisions" => self.list_of(m, List::Changes, &whole(), a)?,
            "inlineshapes" => self.list_of(m, List::Pictures, &whole(), a)?,
            "contentcontrols" => self.list_of(m, List::Controls, &whole(), a)?,
            "formfields" => self.list_of(m, List::Forms, &whole(), a)?,
            "selectcontentcontrolsbytag" => self.give(What::SomeControls(self.controls_with("w:tag", &text_at(m, a, 0, "tag")?.unwrap_or_default()).into())),
            "selectcontentcontrolsbytitle" => self.give(What::SomeControls(self.controls_with("w:alias", &text_at(m, a, 0, "title")?.unwrap_or_default()).into())),
            "styles" => {
                let l = self.give(What::Styles);
                if a.is_empty() { l } else { m.member(&l, "", a)? }
            }
            "pagesetup" => self.give(What::Page(None)),
            "storyranges" => match int_at(m, a, 0, "index")? {
                None => self.give(What::Stories),
                Some(k) => match self.stories().into_iter().find(|s| s.0 == k) {
                    Some(s) => s.1,
                    None => return missing(),
                },
            },
            "select" => {
                st.put(&st.sel, all);
                Value::Empty
            }
            "activewindow" | "windows" => self.give(What::Window),
            "activate" | "repaginate" | "updatestyles" | "undoclear" | "resetformfields" => Value::Empty,
            "save" => {
                st.save.set(true);
                Value::Empty
            }
            "saved" => self.kept(n).unwrap_or_else(|| Value::Bool(st.edits() == 0)),
            "trackrevisions" => Value::Bool(st.ed.borrow().track),
            "showrevisions" | "printrevisions" => self.kept(n).unwrap_or(Value::Bool(true)),
            "acceptallrevisions" | "rejectallrevisions" => {
                let before = st.total();
                st.ed.borrow_mut().resolve(n.starts_with('a'), true);
                st.afresh(all, before);
                Value::Empty
            }
            "computestatistics" => self.count(all, int_at(m, a, 0, "statistic")?.unwrap_or(0))?,
            "type" => Value::Long(0),
            "protectiontype" => Value::Long(-1),
            "readonly" | "hasvbproject" | "hasmailer" => Value::Bool(n == "hasvbproject"),
            "defaulttabstop" => Value::Single(Some(st.ed.borrow().doc.looks.tab).filter(|t| *t > 0.0).unwrap_or(36.0)),
            "variables" => {
                let l = self.give(What::Quiet("Variables"));
                if a.is_empty() { l } else { m.member(&l, "", a)? }
            }
            "builtindocumentproperties" | "customdocumentproperties" => self.give(What::Quiet("Property")),
            "goto" => self.goto(m, &whole(), a)?,
            "undo" | "redo" => Value::Bool(false),
            "shapes" | "frames" | "tablesofcontents" | "tablesoffigures" | "indexes" | "mailmerge" | "lists" | "listparagraphs" | "listtemplates" | "protect" | "unprotect" | "background" => {
                return fail(format!("Macros in Voffice cannot use \"Document.{n}\" yet"));
            }
            "close" | "saveas" | "saveas2" | "saveasquickstyleset" | "exportasfixedformat" | "exportasfixedformat2" | "printout" | "printpreview" | "sendmail" | "followhyperlink" | "sendfax" | "reload" | "attachedtemplate" | "copystylesfromtemplate" | "insertfile" => return no_files(&format!("Document.{n}")),
            _ => match self.kept(n) {
                Some(v) => v,
                None => return fault(438),
            },
        })
    }

    fn set_doc(&self, _m: &mut Machine, n: &str, v: Value) -> Res<()> {
        match n {
            "trackrevisions" => self.st.ed.borrow_mut().track = v.to_bool()?,
            "content" | "range" => {
                self.st.put_text(Span { s: 0, e: self.st.total() }, &v.to_text()?)?;
            }
            "defaulttabstop" => {
                let t = v.to_f64()? as f32;
                self.st.ed.borrow_mut().set_rest(Kind::Other, |d| d.looks.tab = t.clamp(1.0, 1600.0));
            }
            "name" | "fullname" | "path" => return fault(383),
            _ => self.keep(n, v),
        }
        Ok(())
    }

    /// Counts words and letters, in Word's numbers.
    pub fn count(&self, g: Span, kind: i32) -> Res<Value> {
        let mut texts = Vec::new();
        self.st.look(g, &mut |p, _, x, y, _| {
            if !p.is_block() {
                texts.push(p.text()[x..y].to_string());
            }
            true
        });
        let c = crate::edit::text::counts(&texts);
        Ok(Value::Long(match kind {
            0 => c.words,
            3 => c.without_spaces,
            4 => c.paragraphs,
            5 => c.characters,
            _ => return fail("Macros in Voffice cannot count the pages and lines yet"),
        } as i32))
    }

    pub fn styles(&self) -> Vec<What> {
        let ed = self.st.ed.borrow();
        let mut l: Vec<What> = STYLES.iter().map(|x| What::Style(x.2, (x.2 == PStyle::Body && !x.3.is_empty()).then(|| x.3.to_string()))).collect();
        l.extend(ed.doc.looks.by_id.iter().filter(|(id, _)| !STYLES.iter().any(|x| key(x.0) == key(id))).map(|(id, _)| What::Style(PStyle::Body, Some(id.clone()))));
        l
    }

    fn style(&self, s: PStyle, id: Option<&str>, n: &str) -> Res<Value> {
        let name = style_name(s, id);
        Ok(match n {
            "" | "namelocal" => Value::text(name),
            "type" => Value::Long(1),
            "builtin" => Value::Bool(STYLES.iter().any(|x| x.0 == name)),
            "inuse" => Value::Bool(true),
            "font" => self.give(What::Font(Of::Style(s, id.map(Into::into)))),
            "paragraphformat" => self.give(What::Format(Of::Style(s, id.map(Into::into)))),
            "delete" | "linktolisttemplate" => return fail(format!("Macros in Voffice cannot use \"Style.{n}\" yet")),
            _ => return self.quiet(n),
        })
    }

    fn set_style_member(&self, s: PStyle, id: Option<&str>, n: &str, v: Value) -> Res<()> {
        let of = Of::Style(s, id.map(Into::into));
        match (n, what_of(&v)) {
            ("font", Some(What::Font(o))) => self.copy_font(&of, &o),
            ("paragraphformat", Some(What::Format(_))) => self.set_whole_format(&of, &v),
            _ => {
                self.keep(n, v);
                Ok(())
            }
        }
    }

    /// The items of a list.
    pub fn items(&self, l: List, h: &Rc<Held>) -> Res<Vec<Value>> {
        let st = &self.st;
        let g = st.span(h);
        let held = |s: Span| st.held(s);
        Ok(match l {
            List::Part(p) => {
                let l = st.cut(p, g);
                if l.len() > 2_000_000 {
                    return fail("The list is too long");
                }
                l.iter().enumerate().map(|(i, s)| self.give(self.part(p, i, held(*s)))).collect()
            }
            List::Cols => {
                let n = self.columns(h)?;
                (0..n).map(|c| self.give(What::Col(h.clone(), c, c))).collect()
            }
            List::Bookmarks => self.bookmarks_in(g).into_iter().map(|b| self.give(What::Bookmark(b))).collect(),
            List::Comments => (0..st.ed.borrow().doc.comments.len()).map(|i| self.give(What::Comment(i))).collect(),
            List::Notes(end) => {
                let n = if end { st.ed.borrow().doc.endnotes.len() } else { st.ed.borrow().doc.footnotes.len() };
                (0..n).map(|i| self.give(What::Note(end, i))).collect()
            }
            List::Links => st.stretches(g, |r| r.link.clone()).into_iter().map(|s| self.give(What::Link(held(s.0)))).collect(),
            List::Fields => st.stretches(g, |r| r.code.as_ref().map(|c| std::sync::Arc::as_ptr(c) as usize)).into_iter().map(|s| self.give(What::Field(held(s.0)))).collect(),
            List::Changes => st.stretches(g, |r| (r.rev != 0).then(|| (r.rev, r.by.clone()))).into_iter().map(|s| self.give(What::Change(held(s.0)))).collect(),
            List::Controls => st.controls_in(g).into_iter().map(|c| self.give(What::Control(c.0))).collect(),
            List::Forms => st.forms_in(g).into_iter().map(|s| self.give(What::Form(held(s)))).collect(),
            List::Pictures => {
                let mut l = Vec::new();
                st.look(g, &mut |p, _, _, _, u| {
                    if p.image.is_some() {
                        l.push(Span { s: u.at, e: u.at + 1 });
                    }
                    true
                });
                l.extend(st.stretches(g, |r| r.is_object().then(|| r as *const crate::doc::Run)).into_iter().map(|s| s.0));
                l.sort_by_key(|s| s.s);
                l.into_iter().map(|s| self.give(What::Picture(held(s)))).collect()
            }
        })
    }

    fn part(&self, p: Part, i: usize, h: Rc<Held>) -> What {
        match p {
            Part::Paras => What::Para(h),
            Part::Tables => What::Table(h),
            Part::Rows => What::Row(h),
            Part::Cells => What::Cell(h),
            Part::Sections => {
                let s = self.st.span(&h).s;
                What::Section(self.st.section_ends().iter().position(|e| s < *e).unwrap_or(i))
            }
            _ => What::Range(h),
        }
    }

    fn bookmarks_in(&self, g: Span) -> Vec<String> {
        let all = g.holds(Span { s: 0, e: self.st.total() });
        let l = self.st.bookmark_names();
        if all {
            return l;
        }
        l.into_iter().filter(|b| self.st.bookmark(b).is_some_and(|s| g.holds(s) || s.s < g.e && g.s < s.e)).collect()
    }

    pub fn list(&self, m: &mut Machine, l: List, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let g = st.span(h);
        if l == List::Controls {
            return self.controls(m, st.controls_in(g).into_iter().map(|c| c.0).collect(), n, a);
        }
        match n {
            "count" => {
                if let List::Part(p) = l {
                    return Ok(Value::Long(st.cut(p, g).len() as i32));
                }
                Ok(Value::Long(self.items(l, h)?.len() as i32))
            }
            "" | "item" | "first" | "last" => {
                let i = match n {
                    "first" => Value::Long(1),
                    "last" => Value::Long(-1),
                    _ => m.plain(a.need(0, "index")?.clone())?,
                };
                if let (List::Bookmarks, Value::Text(t)) = (l, &i) {
                    return match st.bookmark(t) {
                        Some(_) => Ok(self.give(What::Bookmark(t.to_string()))),
                        None => missing(),
                    };
                }
                if let (List::Forms, Value::Text(t)) = (l, &i) {
                    return self.form_named(t).map_or_else(missing, |g| Ok(self.give(What::Form(st.held(g)))));
                }
                let i = i.to_i32()?;
                if let List::Part(p) = l {
                    let all = st.cut(p, g);
                    let k = if n == "last" { all.len().checked_sub(1) } else { usize::try_from(i64::from(i) - 1).ok() };
                    let Some((k, s)) = k.and_then(|k| Some((k, *all.get(k)?))) else { return missing() };
                    return Ok(self.give(self.part(p, k, st.held(s))));
                }
                let mut all = self.items(l, h)?;
                let k = if n == "last" { all.len().checked_sub(1) } else { usize::try_from(i64::from(i) - 1).ok() };
                match k.filter(|k| *k < all.len()) {
                    Some(k) => Ok(all.swap_remove(k)),
                    None => missing(),
                }
            }
            "parent" => Ok(self.give(What::Doc)),
            _ => match l {
                List::Bookmarks => match n {
                    "exists" => {
                        let t = text_at(m, a, 0, "name")?.unwrap_or_default();
                        Ok(Value::Bool(st.bookmark(&t).is_some()))
                    }
                    "add" => {
                        let t = text_at(m, a, 0, "name")?.unwrap_or_default();
                        let g = match a.at(1, "range").and_then(what_of) {
                            Some(What::Range(h)) => st.span(&h),
                            _ => if g.holds(Span { s: 0, e: st.total() }) { st.span(&st.sel) } else { g },
                        };
                        self.add_bookmark(&t, g)
                    }
                    "showhidden" | "defaultsorting" => Ok(Value::Bool(false)),
                    _ => fault(438),
                },
                List::Comments if n == "add" => {
                    let g = self.range_arg(a, 0, "range")?;
                    let t = text_at(m, a, 1, "text")?.unwrap_or_default();
                    let (x, y) = st.sides(st.inside(g));
                    let mut ed = st.ed.borrow_mut();
                    let old = (ed.anchor, ed.head);
                    ed.select(x, y);
                    let who = ed.author.clone();
                    ed.add_comment(&t, &who, &crate::doc::docx::now_iso(), None);
                    (ed.anchor, ed.head) = old;
                    let n = ed.doc.comments.len();
                    drop(ed);
                    Ok(self.give(What::Comment(n - 1)))
                }
                List::Notes(end) if n == "add" => {
                    let g = self.range_arg(a, 0, "range")?;
                    let t = text_at(m, a, 2, "text")?.unwrap_or_default();
                    let g = Span::at(st.inside(g).e);
                    st.change(g, |ed| ed.add_note(end, &t))?;
                    let i = {
                        let ed = st.ed.borrow();
                        let l = if end { &ed.doc.endnotes } else { &ed.doc.footnotes };
                        l.iter().position(|x| *x == t).unwrap_or(l.len() - 1)
                    };
                    Ok(self.give(What::Note(end, i)))
                }
                List::Links if n == "add" => {
                    let g = self.range_arg(a, 0, "anchor")?;
                    let to = text_at(m, a, 1, "address")?.unwrap_or_default();
                    let sub = text_at(m, a, 2, "subaddress")?.unwrap_or_default();
                    let to = if sub.is_empty() { to } else { format!("{to}#{sub}") };
                    let show = text_at(m, a, 4, "texttodisplay")?;
                    let g = match show {
                        Some(t) if !t.is_empty() => st.put_text(g, &t)?,
                        _ if g.empty() => st.put_text(g, &to)?,
                        _ => st.inside(g),
                    };
                    let h = st.held(g);
                    st.letters(&h, &|r, _| r.link = Some(to.clone()));
                    Ok(self.give(What::Link(h)))
                }
                List::Fields => match n {
                    "update" | "unlink" | "updatesource" | "togglecodes" | "showcodes" | "locked" => {
                        if n == "unlink" {
                            st.letters(h, &|r, _| r.code = None);
                        }
                        if n == "update" {
                            self.new_fields(st.span(h));
                        }
                        Ok(Value::Long(0))
                    }
                    _ => fail(format!("Macros in Voffice cannot use \"Fields.{n}\" yet")),
                },
                List::Changes if matches!(n, "acceptall" | "rejectall") => {
                    let (x, y) = st.sides(g);
                    let before = st.total();
                    {
                        let mut ed = st.ed.borrow_mut();
                        ed.select(x, y);
                        ed.resolve(n == "acceptall", g.e >= before && g.s == 0);
                    }
                    st.afresh(g, before);
                    Ok(Value::Empty)
                }
                List::Pictures => fail(format!("Macros in Voffice cannot use \"InlineShapes.{n}\" yet")),
                List::Part(Part::Tables) if n == "add" => self.add_table(m, a),
                List::Part(Part::Sections) if n == "add" => {
                    let g = match a.at(0, "range") {
                        Some(_) => self.range_arg(a, 0, "range")?,
                        None => Span::at(st.total() - 1),
                    };
                    let h = st.held(Span::at(g.s));
                    self.range(m, &h, "insertbreak", &Args::of(vec![Value::Long(2)]))?;
                    let i = st.section_ends().iter().position(|e| st.span(&h).s < *e).unwrap_or(0);
                    Ok(self.give(What::Section(i)))
                }
                List::Part(Part::Sections) if n == "pagesetup" => Ok(self.give(What::Page(None))),
                List::Part(Part::Paras) if n == "add" => {
                    let g = match a.at(0, "range") {
                        Some(_) => self.range_arg(a, 0, "range")?,
                        None => Span::at(st.total()),
                    };
                    let new = st.put_text(Span::at(g.s), "\r")?;
                    let at = if a.is_empty() { st.total() - 1 } else { new.s };
                    let s = st.part_at(Part::Paras, at).unwrap_or(new);
                    Ok(self.give(What::Para(st.held(s))))
                }
                List::Part(Part::Rows) => self.rows(m, h, n, a),
                List::Part(Part::Cells) => self.cells(m, h, n, a),
                List::Cols => self.col(m, h, (0, usize::MAX), n, a),
                // The paragraphs of a range together have the members of their format.
                List::Part(Part::Paras) => self.para(m, h, n, a),
                _ => fault(438),
            },
        }
    }

    /// The range that a call names.
    pub fn range_arg(&self, a: &Args, i: usize, name: &str) -> Res<Span> {
        match a.need(i, name).map(what_of)? {
            Some(What::Range(h) | What::Para(h) | What::Cell(h) | What::Table(h) | What::Row(h) | What::Picture(h) | What::Link(h)) => Ok(self.st.span(&h)),
            _ => fault(13),
        }
    }

    fn add_bookmark(&self, name: &str, g: Span) -> Res<Value> {
        let clean = crate::core_more::bookmark_clean(name);
        if clean.is_empty() || clean != name {
            return fault_with(5828, format!("\"{name}\" is no name for a bookmark"));
        }
        self.mark(clean, g)
    }

    /// Puts a bookmark over a part of the text. One with the same name goes.
    pub fn mark(&self, clean: String, g: Span) -> Res<Value> {
        let name = clean.as_str();
        self.drop_bookmark(name);
        let st = &self.st;
        let g = st.inside(g);
        let at = st.with(|m| m.unit(g.s).addr.para);
        let kept = clean.clone();
        st.ed.borrow_mut().set_rest(Kind::Other, |d| d.bookmarks.push(crate::doc::Bookmark { name: kept, para: Some(at) }));
        if g.empty() {
            st.points.borrow_mut().push((clean.clone(), st.held(g)));
        } else {
            st.letters(&st.held(g), &|r, _| {
                let mut l = r.marks.as_deref().cloned().unwrap_or_default();
                l.push(clean.clone());
                r.marks = Some(std::sync::Arc::new(l));
            });
        }
        Ok(self.give(What::Bookmark(name.into())))
    }

    fn drop_bookmark(&self, name: &str) {
        let st = &self.st;
        st.points.borrow_mut().retain(|p| !p.0.eq_ignore_ascii_case(name));
        let all = Span { s: 0, e: st.total() };
        if !st.stretches(all, |r| r.marks.as_ref()?.iter().any(|m| m.eq_ignore_ascii_case(name)).then_some(())).is_empty() {
            st.letters(&st.held(all), &|r, _| {
                if let Some(l) = r.marks.take() {
                    let l: Vec<String> = l.iter().filter(|m| !m.eq_ignore_ascii_case(name)).cloned().collect();
                    r.marks = (!l.is_empty()).then(|| std::sync::Arc::new(l));
                }
            });
        }
        st.ed.borrow_mut().set_rest(Kind::Other, |d| d.bookmarks.retain(|b| !b.name.eq_ignore_ascii_case(name)));
    }

    fn one_bookmark(&self, m: &mut Machine, name: &str, n: &str, a: &Args) -> Res<Value> {
        let Some(g) = self.st.bookmark(name) else { return missing() };
        Ok(match n {
            "" | "name" => Value::text(name),
            "range" => self.over(g),
            "delete" => {
                self.drop_bookmark(name);
                Value::Empty
            }
            "empty" => Value::Bool(g.empty()),
            "column" => Value::Bool(false),
            "start" | "end" | "select" => return self.range(m, &self.st.held(g), n, a),
            _ => return fault(438),
        })
    }

    fn comment(&self, i: usize, n: &str) -> Res<Value> {
        let st = &self.st;
        let Some(c) = st.ed.borrow().doc.comments.get(i).cloned() else { return missing() };
        Ok(match n {
            "range" => self.give(What::Text(Side::Comment(i))),
            "" | "text" => Value::text(c.text),
            "author" => Value::text(c.author),
            "initial" => Value::text(c.author.split_whitespace().filter_map(|w| w.chars().next()).collect::<String>()),
            "date" => date_of(c.date.replace('T', " ").trim_end_matches('Z')).map_or(Value::text(c.date), Value::Date),
            "index" => Value::Long(i as i32 + 1),
            "done" => Value::Bool(c.done),
            "scope" | "reference" => {
                let p = c.para.unwrap_or(0);
                let Some(g) = st.with(|m| m.units.get(m.units.partition_point(|u| u.addr.para < p)).map(|u| u.inner())) else { return missing() };
                // The words that the comment is about.
                let t = st.text(g);
                let at = t.find(&c.quote).filter(|_| !c.quote.is_empty());
                self.over(at.map_or(g, |k| {
                    let s = g.s + t[..k].encode_utf16().count() as u32;
                    Span { s, e: s + c.quote.encode_utf16().count() as u32 }
                }))
            }
            "delete" | "deleterecursively" => {
                st.ed.borrow_mut().delete_comment(i);
                Value::Empty
            }
            _ => return fault(438),
        })
    }

    fn set_comment(&self, i: usize, n: &str, v: Value) -> Res<()> {
        let mut ed = self.st.ed.borrow_mut();
        if i >= ed.doc.comments.len() {
            return missing();
        }
        match n {
            "range" | "text" | "" => {
                let t = v.to_text()?.to_string();
                ed.set_rest(Kind::Other, |d| d.comments[i].text = t);
            }
            "author" => {
                let t = v.to_text()?.to_string();
                ed.set_rest(Kind::Other, |d| d.comments[i].author = t);
            }
            "done" => {
                let b = v.to_bool()?;
                ed.set_rest(Kind::Other, |d| d.comments[i].done = b);
            }
            "initial" => {}
            _ => return fault(438),
        }
        Ok(())
    }

    fn note(&self, end: bool, i: usize, n: &str) -> Res<Value> {
        let st = &self.st;
        let t = {
            let ed = st.ed.borrow();
            let l = if end { &ed.doc.endnotes } else { &ed.doc.footnotes };
            let Some(t) = l.get(i) else { return missing() };
            t.clone()
        };
        Ok(match n {
            "range" => self.give(What::Text(Side::Note(end, i))),
            "" | "text" => Value::text(t.replace('\n', "\r")),
            "index" => Value::Long(i as i32 + 1),
            "delete" => {
                let before = st.total();
                st.ed.borrow_mut().remove_note(end, i + 1);
                st.afresh(Span::at(0), before);
                Value::Empty
            }
            _ => return fault(438),
        })
    }

    fn link(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let g = self.st.span(h);
        let to = self.st.stretches(g, |r| r.link.clone()).into_iter().next().map(|x| x.1).unwrap_or_default();
        let (address, sub) = to.split_once('#').map_or((to.as_str(), ""), |x| x);
        Ok(match n {
            "" | "address" | "name" => Value::text(address),
            "subaddress" => Value::text(sub),
            "texttodisplay" => Value::text(self.st.text(g)),
            "range" => self.over(g),
            "screentip" | "target" | "emailsubject" => Value::text(""),
            "type" => Value::Long(0),
            "delete" => {
                self.st.letters(h, &|r, _| r.link = None);
                Value::Empty
            }
            "follow" => return no_files("Hyperlink.Follow"),
            _ => return self.range(m, h, n, a),
        })
    }

    fn set_link(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args, v: Value) -> Res<()> {
        match n {
            "address" | "subaddress" => {
                let old = self.st.stretches(self.st.span(h), |r| r.link.clone()).into_iter().next().map(|x| x.1).unwrap_or_default();
                let (address, sub) = old.split_once('#').map_or((old.as_str(), ""), |x| x);
                let t = v.to_text()?.to_string();
                let (x, y) = if n == "address" { (t.as_str(), sub) } else { (address, t.as_str()) };
                let to = if y.is_empty() { x.to_string() } else { format!("{x}#{y}") };
                self.st.letters(h, &|r, _| r.link = Some(to.clone()));
                Ok(())
            }
            "texttodisplay" => self.set_range(m, h, "text", a, v),
            _ => {
                self.keep(n, v);
                Ok(())
            }
        }
    }

    /// "Update fields" for the fields in a part of the text. A macro does not know the pages, so the numbers of pages stay.
    fn new_fields(&self, g: Span) {
        use crate::doc::fields::{address, update, Facts, Which};
        let (st, now) = (&self.st, super::value::now());
        let text = super::value::date_text;
        let facts = Facts { now, file: st.name.clone(), short_date: text(now.floor()), short_time: text(now.fract()), ..Default::default() };
        // The result of one can be a part of the calculation of another.
        for _ in 0..8 {
            let l = st.stretches(st.inside(g), address);
            let all = Which::These(l.iter().map(|x| x.1).collect());
            let new = update(&st.ed.borrow().doc, &facts, &all).1;
            if new.is_empty() {
                break;
            }
            for (at, id) in l.into_iter().rev().filter(|x| new.contains(&x.1)) {
                let before = st.total();
                st.ed.borrow_mut().update_some_fields(&facts, &Which::These([id].into()));
                st.afresh(at, before);
            }
        }
    }

    fn field(&self, h: &Rc<Held>, n: &str) -> Res<Value> {
        let g = self.st.span(h);
        let Some(code) = self.st.stretches(g, |r| r.code.as_ref().map(|c| c.instr.clone())).into_iter().next().map(|x| x.1) else { return missing() };
        Ok(match n {
            "code" => Value::text(format!(" {code} ")),
            "" | "result" => self.over(g),
            "type" => {
                let name = code.split_whitespace().next().unwrap_or("").to_lowercase();
                Value::Long(WD.binary_search_by(|x| x.0.cmp(&format!("wdfield{name}"))).map_or(-1, |i| WD[i].1))
            }
            "update" => {
                self.new_fields(g);
                Value::Bool(true)
            }
            "unlink" => {
                self.st.letters(h, &|r, _| r.code = None);
                Value::Empty
            }
            "delete" => {
                self.st.delete(g)?;
                Value::Empty
            }
            "select" => {
                self.st.put(&self.st.sel, g);
                Value::Empty
            }
            "locked" | "showcodes" => Value::Bool(false),
            _ => return fault(438),
        })
    }

    fn one_change(&self, h: &Rc<Held>, n: &str) -> Res<Value> {
        let st = &self.st;
        let g = st.span(h);
        let Some((rev, by)) = st.stretches(g, |r| (r.rev != 0).then(|| (r.rev, r.by.clone()))).into_iter().next().map(|x| x.1) else { return missing() };
        Ok(match n {
            "type" => Value::Long(rev),
            "range" | "" => self.over(g),
            "author" => Value::text(by.map_or_else(|| st.ed.borrow().doc.rev_author.clone(), |b| b.author.clone())),
            "date" => by.and_then(|b| date_of(b.date.replace('T', " ").trim_end_matches('Z'))).map_or(Value::Empty, Value::Date),
            "accept" | "reject" => {
                let (x, y) = st.sides(g);
                let before = st.total();
                {
                    let mut ed = st.ed.borrow_mut();
                    ed.select(x, y);
                    ed.resolve(n == "accept", false);
                }
                st.afresh(g, before);
                Value::Empty
            }
            _ => return fault(438),
        })
    }

    fn picture(&self, h: &Rc<Held>, n: &str) -> Res<Value> {
        let g = self.st.span(h);
        Ok(match n {
            "range" => self.over(g),
            "type" => Value::Long(3),
            "delete" => {
                self.st.delete(g)?;
                Value::Empty
            }
            "select" => {
                self.st.put(&self.st.sel, g);
                Value::Empty
            }
            _ => return fail(format!("Macros in Voffice cannot use \"InlineShape.{n}\" yet")),
        })
    }
}
