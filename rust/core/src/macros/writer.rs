//! The objects that macros in LibreOffice Basic work with in a text document: `ThisComponent`, its lists, the window and the
//! objects that `createInstance` makes. `writer_text` has the text, its cursors and its look, `writer_table` the tables, and
//! `writer_command` the search and the recorded commands. The work itself is in the objects of Word: here are the names, numbers
//! and units of LibreOffice.

use super::calc::{ask, at, box_of, list, long, made, outside, property, unknown, whole, words};
use super::run::{no_files, Args, Host, Machine, Obj, Thing};
use super::syntax::ProcKind;
use super::uno::{Path, ROOT};
use super::value::*;
use super::word::{fail, style_name, Held, Item, List, Part, Side, Span, State, What};
use super::word_look::Of;
use super::writer_command::Finder;
use super::Message;
use crate::doc::PStyle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The names that need no object before them.
const NAMES: [&str; 14] = [
    "thiscomponent", "stardesktop", "createunoservice", "createunostruct", "createunovalue", "createunolistener", "createunodialog", "basiclibraries", "dialoglibraries", "globalscope", "com", "thisdatabasedocument", "getprocessservicemanager", "isunostruct",
];

/// What stands in the document under a name or a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Which {
    Tables,
    Marks,
    Notes(bool),
    Fields,
    Pictures,
    /// Kinds of things that Voffice does not give to a macro: there are none of them.
    None(&'static str),
    Families,
    ParaStyles,
    PageStyles,
}

/// An object that a macro made and that is not in the document yet.
#[derive(Debug, Default)]
pub(super) struct New {
    pub service: String,
    pub props: Vec<(String, Value)>,
    /// What it is once it is in the document.
    pub live: Option<Kind>,
}

#[derive(Clone, Debug)]
pub(super) enum Kind {
    Doc,
    /// The text of the document, or that of the cell in which the held part is.
    Text(Option<Rc<Held>>),
    Range(Rc<Held>),
    /// A cursor, and whether its start is the end that moves.
    Cursor(Rc<Held>, Rc<Cell<bool>>),
    View,
    Para(Rc<Held>),
    Portion(Rc<Held>, &'static str),
    Enum(Rc<Vec<Value>>, Rc<Cell<usize>>),
    /// Some parts that belong together: the selection, or the hits of a search.
    Some(Rc<Vec<Value>>),
    List(Which),
    Table(Rc<Held>),
    Cell(Rc<Held>),
    /// The cells from one row and column to another one.
    Cells(Rc<Held>, [usize; 4]),
    /// The place of the cursor in the grid, and the cell where its selection started.
    TableCursor(Rc<Held>, Rc<Cell<[usize; 4]>>),
    /// The rows (true) or the columns of a table, and one of them.
    Lines(Rc<Held>, bool),
    Line(Rc<Held>, bool, usize),
    Mark(String),
    Note(bool, usize),
    Remark(usize),
    Field(Rc<Held>),
    Picture(Rc<Held>),
    New(Rc<RefCell<New>>),
    Style(PStyle, Option<String>),
    Page(usize),
    /// A header, a footer or a note, and a cursor in it: the letters where it starts and where it is.
    Side(Side),
    SideCursor(Side, Rc<Cell<(usize, usize)>>),
    Finder(Rc<RefCell<Finder>>),
    Controller,
    Frame,
    Desktop,
    Dispatcher,
    Libraries,
    Toolkit,
    Box(Rc<Message>),
    Script(String, String),
    Quiet(&'static str),
}

#[derive(Clone, Debug)]
pub(super) struct Uno {
    pub st: Rc<State>,
    /// The names that macros gave to tables. A file has none that Voffice knows.
    pub names: Rc<RefCell<Vec<(Rc<Held>, String)>>>,
    pub kind: Kind,
}

/// What macros in LibreOffice Basic see around them.
pub(super) fn host(st: &Rc<State>) -> Rc<dyn Host> {
    Rc::new(Writer(Uno { st: st.clone(), names: Rc::default(), kind: Kind::Doc }))
}

struct Writer(Uno);

impl Host for Writer {
    fn knows(&self, n: &str) -> bool {
        NAMES.contains(&n)
    }

    fn first(&self, n: &str) -> bool {
        NAMES.contains(&n)
    }

    fn get(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let u = &self.0;
        if let Some(v) = super::uno_dialog::name(m, n, a)? {
            return Ok(v);
        }
        Ok(match n {
            "thiscomponent" | "thisdatabasedocument" => u.give(Kind::Doc),
            "stardesktop" => u.give(Kind::Desktop),
            "getprocessservicemanager" => u.give(Kind::Quiet("ServiceManager")),
            "com" => Path::start(),
            "createunostruct" => {
                let name = words(m, a, 0)?.to_lowercase();
                return m.structure(&name).map_or_else(|| fault_with(429, format!("Voffice does not know the structure \"{name}\"")), Ok);
            }
            "createunovalue" => at(m, a, 1)?,
            "isunostruct" => Value::Bool(matches!(a.items.first(), Some(Value::Fields(_)))),
            "createunoservice" => {
                let name = words(m, a, 0)?;
                return super::uno_dialog::service(m, &name).map_or_else(|| u.service(&name), Ok);
            }
            _ => return fault(423),
        })
    }

    fn set(&self, _m: &mut Machine, n: &str, _a: &Args, _v: Value) -> Res<()> {
        fault_with(450, format!("\"{n}\" cannot take a value"))
    }

    fn module(&self, _name: &str) -> Option<Value> {
        None
    }

    fn square(&self, _m: &mut Machine, _text: &str) -> Res<Value> {
        fault(438)
    }
}

/// The styles that have another name in LibreOffice than in Word.
const STYLES: [(&str, &str); 6] = [("Normal", "Standard"), ("Body Text", "Text body"), ("Quote", "Quotations"), ("HTML Preformatted", "Preformatted Text"), ("List Bullet", "List 1"), ("List Number", "Numbering 1")];

pub(super) fn style_told(s: PStyle, id: Option<&str>) -> String {
    let n = style_name(s, id);
    STYLES.iter().find(|x| x.0 == n).map_or(n, |x| x.1.to_string())
}

/// Not in Voffice yet.
pub(super) fn later<T>(what: &str) -> Res<T> {
    fail(format!("Macros in Voffice cannot use \"{what}\" yet"))
}

/// The object itself, also a new one that is in the document already.
pub(super) fn raw(v: &Value) -> Option<Uno> {
    let Value::Object(Obj::Thing(t)) = v else { return None };
    t.any().downcast_ref::<Uno>().cloned()
}

/// The object, or what it is in the document.
pub(super) fn uno_of(v: &Value) -> Option<Uno> {
    let u = raw(v)?;
    let live = if let Kind::New(n) = &u.kind { n.borrow().live.clone() } else { None };
    Some(match live {
        Some(kind) => Uno { kind, ..u },
        None => u,
    })
}

impl Uno {
    pub fn give(&self, kind: Kind) -> Value {
        Value::Object(Obj::Thing(Rc::new(Uno { kind, ..self.clone() })))
    }

    pub fn over(&self, g: Span) -> Value {
        self.give(Kind::Range(self.st.held(g)))
    }

    pub fn word(&self, what: What) -> Item {
        Item { st: self.st.clone(), what }
    }

    /// Lets an object of Word do the work.
    pub fn ask(&self, m: &mut Machine, what: What, n: &str, l: Vec<Value>) -> Res<Value> {
        self.word(what).get(m, n, &Args::of(l))
    }

    pub fn tell(&self, m: &mut Machine, what: What, n: &str, v: Value) -> Res<()> {
        self.word(what).set(m, n, &Args::default(), v)
    }

    pub fn selection(&self) -> What {
        What::Range(self.st.sel.clone())
    }

    pub fn all(&self) -> Span {
        Span { s: 0, e: self.st.total() }
    }

    /// The style that a name of LibreOffice means.
    pub fn style(&self, name: &str) -> Res<(PStyle, Option<String>)> {
        if ["standard", "default paragraph style", "default style"].contains(&name.to_lowercase().as_str()) {
            return self.st.style(&Value::text("Normal"));
        }
        self.st.style(&Value::text(name)).or_else(|e| match STYLES.iter().find(|x| x.1.eq_ignore_ascii_case(name)) {
            // LibreOffice always has this style. A file without it shows it like the text of the document.
            Some(x) => self.st.style(&Value::text(x.0)).or_else(|_| self.st.style(&Value::text("Normal"))),
            None => Err(e),
        })
    }

    pub fn service(&self, name: &str) -> Res<Value> {
        let n = name.to_lowercase();
        let short = n.strip_prefix(ROOT).unwrap_or(&n);
        const MADE: [&str; 12] = [
            "text.texttable", "text.bookmark", "text.footnote", "text.endnote", "text.textfield.pagenumber", "text.textfield.pagecount", "text.textfield.datetime", "text.textfield.filename", "text.textfield.author", "text.textfield.docinfo.title",
            "text.textfield.annotation", "text.textfield.url",
        ];
        if MADE.contains(&short) {
            return Ok(self.give(Kind::New(Rc::new(RefCell::new(New { service: short.into(), ..New::default() })))));
        }
        Ok(self.give(match short {
            "frame.dispatchhelper" => Kind::Dispatcher,
            "frame.desktop" => Kind::Desktop,
            "awt.toolkit" => Kind::Toolkit,
            "ucb.simplefileaccess" | "system.systemshellexecute" | "system.simplesystemmail" | "script.provider.masterscriptproviderfactory" | "io.textinputstream" | "io.textoutputstream" | "configuration.configurationprovider" | "ui.dialogs.filepicker" | "ui.dialogs.folderpicker" | "util.pathsettings" | "util.pathsubstitution" | "bridge.oleobjectfactory" | "sdb.databasecontext" => return no_files(name),
            s if s.starts_with("text.") || s.starts_with("drawing.") || s.starts_with("style.") => return later(name),
            _ => return fault_with(429, format!("Voffice does not know the service \"{name}\"")),
        }))
    }

    // ------------------------------------------------------------ the document

    fn doc(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        let none = |n: &'static str| self.give(Kind::List(Which::None(n)));
        Ok(match n {
            "text" => self.give(Kind::Text(None)),
            "currentcontroller" => self.give(Kind::Controller),
            "currentselection" => return self.controller(m, "selection", a),
            "texttables" => self.give(Kind::List(Which::Tables)),
            "bookmarks" => self.give(Kind::List(Which::Marks)),
            "footnotes" => self.give(Kind::List(Which::Notes(false))),
            "endnotes" => self.give(Kind::List(Which::Notes(true))),
            "textfields" => self.give(Kind::List(Which::Fields)),
            "graphicobjects" => self.give(Kind::List(Which::Pictures)),
            "textframes" => none("TextFrames"),
            "embeddedobjects" => none("EmbeddedObjects"),
            "textsections" => none("TextSections"),
            "documentindexes" => none("DocumentIndexes"),
            "referencemarks" => none("ReferenceMarks"),
            "stylefamilies" => self.give(Kind::List(Which::Families)),
            "createsearchdescriptor" | "createreplacedescriptor" => self.give(Kind::Finder(Rc::default())),
            "findall" | "findfirst" | "findnext" | "replaceall" => return self.find(m, n, a),
            "title" => Value::text(&*st.name),
            "url" | "location" => Value::text(format!("file:///{}", st.name)),
            "haslocation" | "ismodified" | "modified" => Value::Bool(true),
            "isreadonly" | "hascontrollerslocked" | "recordchanges" => Value::Bool(n == "recordchanges" && st.ed.borrow().track),
            "store" => {
                st.save.set(true);
                Value::Empty
            }
            "lockcontrollers" | "unlockcontrollers" | "reformat" | "refresh" | "updatelinks" | "connectcontroller" | "addactionlock" | "removeactionlock" => Value::Empty,
            "wordcount" | "charactercount" | "paragraphcount" => {
                let k = match n {
                    "wordcount" => 0,
                    "charactercount" => 5,
                    _ => return Ok(long(st.cut(Part::Paras, self.all()).len() as i64)),
                };
                self.ask(m, What::Doc, "computestatistics", vec![Value::Long(k)])?
            }
            "supportsservice" => {
                let t = words(m, a, 0)?.to_lowercase();
                Value::Bool(["text.textdocument", "text.generictextdocument", "document.officedocument"].iter().any(|s| t == format!("{ROOT}{s}")))
            }
            "implementationname" => Value::text("SwXTextDocument"),
            "createinstance" => return self.service(&words(m, a, 0)?),
            "scriptprovider" => self.give(Kind::Quiet("ScriptProvider")),
            "undomanager" => self.give(Kind::Quiet("UndoManager")),
            "documentproperties" | "documentinfo" => self.give(Kind::Quiet("DocumentProperties")),
            "charlocale" => made(m, "locale", &[("language", Value::text("en")), ("country", Value::text("US"))]),
            "basiclibraries" | "dialoglibraries" => self.give(Kind::Libraries),
            "storetourl" | "storeasurl" | "print" | "printer" | "close" | "dispose" | "load" => return no_files(&format!("ThisComponent.{n}")),
            "drawpage" | "drawpages" | "textfieldmasters" | "numberformats" | "autotextcontainer" | "chapternumberingrules" | "numberingrules" | "footnotesettings" | "endnotesettings" | "linenumberingproperties" | "redlines" => return later(&format!("ThisComponent.{n}")),
            _ => return unknown("ThisComponent", n),
        })
    }

    fn controller(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        let st = &self.st;
        Ok(match n {
            "viewcursor" => self.give(Kind::View),
            "selection" => self.give(Kind::Some(Rc::new(vec![self.over(st.span(&st.sel))]))),
            "select" => {
                let v = a.need(0, "")?;
                let v = match uno_of(v).map(|u| u.kind) {
                    Some(Kind::Some(l)) => l.first().cloned(),
                    _ => Some(v.clone()),
                };
                let Some(h) = v.and_then(|v| self.held_of(&v)) else { return Ok(Value::Bool(false)) };
                st.left.set(false);
                st.put(&st.sel, st.span(&h));
                Value::Bool(true)
            }
            "frame" => self.give(Kind::Frame),
            "model" => self.give(Kind::Doc),
            "viewsettings" => self.give(Kind::Quiet("ViewSettings")),
            "statusindicator" => self.give(Kind::Quiet("StatusIndicator")),
            "pagecount" => return fail("Macros in Voffice cannot tell pages and lines yet"),
            "supportsservice" => Value::Bool(false),
            _ => {
                let _ = m;
                return unknown("CurrentController", n);
            }
        })
    }

    // ------------------------------------------------------------ lists

    fn names_of(&self, w: Which) -> Vec<String> {
        let st = &self.st;
        match w {
            Which::Tables => (0..st.cut(Part::Tables, self.all()).len()).map(|i| self.table_name(i)).collect(),
            Which::Marks => st.bookmark_names(),
            Which::Pictures => (1..=self.pictures().len()).map(|i| format!("Image{i}")).collect(),
            Which::Families => ["CharacterStyles", "ParagraphStyles", "PageStyles", "FrameStyles", "NumberingStyles", "TableStyles", "CellStyles"].map(String::from).to_vec(),
            Which::ParaStyles => {
                let mut l: Vec<String> = self.word(What::Styles).styles().iter().filter_map(|w| if let What::Style(s, id) = w { Some(style_told(*s, id.as_deref())) } else { None }).collect();
                l.dedup();
                l
            }
            Which::PageStyles => (0..st.section_ends().len()).map(|i| if i == 0 { "Standard".into() } else { format!("Converted{i}") }).collect(),
            Which::Notes(_) | Which::Fields | Which::None(_) => Vec::new(),
        }
    }

    fn pictures(&self) -> Vec<Rc<Held>> {
        let all = self.st.held(self.all());
        let l = self.word(What::Doc).items(List::Pictures, &all).unwrap_or_default();
        l.iter()
            .filter_map(|v| match super::word::what_of(v)? {
                What::Picture(h) => Some(h),
                _ => None,
            })
            .collect()
    }

    fn count(&self, w: Which) -> usize {
        match w {
            Which::Notes(end) => {
                let ed = self.st.ed.borrow();
                if end { ed.doc.endnotes.len() } else { ed.doc.footnotes.len() }
            }
            Which::Fields => self.fields().len(),
            w => self.names_of(w).len(),
        }
    }

    fn nth(&self, w: Which, i: usize) -> Res<Value> {
        let st = &self.st;
        if i >= self.count(w) {
            return Err(outside());
        }
        Ok(match w {
            Which::Tables => self.give(Kind::Table(st.held(st.cut(Part::Tables, self.all())[i]))),
            Which::Marks => self.give(Kind::Mark(st.bookmark_names().swap_remove(i))),
            Which::Notes(end) => self.give(Kind::Note(end, i)),
            Which::Fields => self.fields().swap_remove(i),
            Which::Pictures => self.give(Kind::Picture(self.pictures().swap_remove(i))),
            Which::PageStyles => self.give(Kind::Page(i)),
            Which::ParaStyles | Which::Families => {
                let n = self.names_of(w).swap_remove(i);
                return self.by_name(w, &n);
            }
            Which::None(_) => return Err(outside()),
        })
    }

    fn by_name(&self, w: Which, name: &str) -> Res<Value> {
        let none = || fault_with(1, format!("There is no \"{name}\" in this list"));
        match w {
            Which::Families => match name.to_lowercase().as_str() {
                "paragraphstyles" => Ok(self.give(Kind::List(Which::ParaStyles))),
                "pagestyles" => Ok(self.give(Kind::List(Which::PageStyles))),
                "characterstyles" | "framestyles" | "numberingstyles" | "tablestyles" | "cellstyles" => later(name),
                _ => none(),
            },
            Which::ParaStyles => self.style(name).map(|(s, id)| self.give(Kind::Style(s, id))).or_else(|_| none()),
            Which::PageStyles if ["default page style", "default style"].contains(&name.to_lowercase().as_str()) => Ok(self.give(Kind::Page(0))),
            w => match self.names_of(w).iter().position(|n| n == name).or_else(|| self.names_of(w).iter().position(|n| w == Which::Marks && n.eq_ignore_ascii_case(name))) {
                Some(i) => self.nth(w, i),
                None => none(),
            },
        }
    }

    fn list(&self, m: &mut Machine, w: Which, n: &str, a: &Args) -> Res<Value> {
        Ok(match n {
            "count" => long(self.count(w) as i64),
            "haselements" => Value::Bool(self.count(w) > 0),
            "" | "getbyindex" => {
                if let Value::Text(t) = at(m, a, 0)? {
                    return self.by_name(w, &t);
                }
                let i = whole(m, a, 0)?;
                return self.nth(w, usize::try_from(i).map_err(|_| outside())?);
            }
            "getbyname" => return self.by_name(w, &words(m, a, 0)?),
            "hasbyname" => {
                let t = words(m, a, 0)?;
                Value::Bool(match w {
                    Which::ParaStyles | Which::PageStyles => self.by_name(w, &t).is_ok(),
                    w => self.names_of(w).contains(&t),
                })
            }
            "elementnames" => list(self.names_of(w).into_iter().map(Value::text).collect()),
            "createenumeration" => self.several((0..self.count(w)).map(|i| self.nth(w, i)).collect::<Res<Vec<_>>>()?),
            "refresh" => Value::Empty,
            "supportsservice" => Value::Bool(false),
            "insertbyname" | "removebyname" | "replacebyname" => return later(n),
            _ => return unknown("List", n),
        })
    }

    pub fn several(&self, l: Vec<Value>) -> Value {
        self.give(Kind::Enum(Rc::new(l), Rc::default()))
    }

    // ------------------------------------------------------------ styles and pages

    fn style_member(&self, m: &mut Machine, s: PStyle, id: &Option<String>, n: &str) -> Res<Value> {
        let name = style_told(s, id.as_deref());
        Ok(match n {
            "name" | "displayname" | "parastylename" => Value::text(name),
            "followstyle" => Value::text(name),
            "parentstyle" => Value::text(if name == "Standard" { "" } else { "Standard" }),
            "isuserdefined" => Value::Bool(id.as_deref().is_some_and(|i| i.starts_with("VofficeCustom:"))),
            "isinuse" => Value::Bool(self.st.ed.borrow().doc.paras.iter().any(|p| (p.style, &p.style_id) == (s, id))),
            _ => match self.look(m, &Of::Style(s, id.clone()), n)? {
                Some(v) => v,
                None => return unknown("ParagraphStyle", n),
            },
        })
    }

    /// The parts of the header (false) or the footer of a page style: all pages, the first page, left pages.
    fn heads(n: &str) -> Option<(bool, i32)> {
        let footer = n.starts_with("footer");
        Some((footer, match n.strip_prefix(if footer { "footertext" } else { "headertext" })? {
            "" | "right" => 1,
            "first" => 2,
            "left" => 3,
            _ => return None,
        }))
    }

    fn page_length(&self, i: usize, n: &str) -> Option<&'static str> {
        let on = |f: bool| self.word(What::Doc).has_head(i, f, 1);
        Some(match n {
            "width" => "pagewidth",
            "height" => "pageheight",
            "leftmargin" => "leftmargin",
            "rightmargin" => "rightmargin",
            // With a header, LibreOffice counts from the edge of the paper to the header.
            "topmargin" => if on(false) { "headerdistance" } else { "topmargin" },
            "bottommargin" => if on(true) { "footerdistance" } else { "bottommargin" },
            _ => return None,
        })
    }

    fn page(&self, m: &mut Machine, i: usize, n: &str) -> Res<Value> {
        if let Some((footer, kind)) = Self::heads(n) {
            return Ok(self.give(Kind::Side(Side::Head(i, footer, kind))));
        }
        if let Some(k) = self.page_length(i, n) {
            return Ok(super::writer_text::millis(&self.ask(m, What::Page(Some(i)), k, vec![])?));
        }
        let on = |f: bool| Value::Bool(self.word(What::Doc).has_head(i, f, 1));
        Ok(match n {
            "name" | "displayname" => Value::text(self.names_of(Which::PageStyles).swap_remove(i)),
            "headerison" => on(false),
            "footerison" => on(true),
            "headerisshared" | "footerisshared" => Value::Bool(!self.st.ed.borrow().doc.even_odd),
            "firstisshared" => Value::Bool(!self.ask(m, What::Page(Some(i)), "differentfirstpageheaderfooter", vec![])?.to_bool()?),
            "islandscape" => Value::Bool(self.ask(m, What::Page(Some(i)), "orientation", vec![])?.to_i32()? == 1),
            "isuserdefined" => Value::Bool(i > 0),
            "isinuse" => Value::Bool(true),
            "size" => {
                let l = [self.page(m, i, "width")?, self.page(m, i, "height")?];
                let [w, h] = l;
                made(m, "size", &[("width", w), ("height", h)])
            }
            _ => match self.word(What::Quiet("PageStyle")).kept(n) {
                Some(v) => v,
                None => return later(&format!("PageStyle.{n}")),
            },
        })
    }

    fn set_page(&self, m: &mut Machine, i: usize, n: &str, v: Value) -> Res<()> {
        let page = What::Page(Some(i));
        if let Some(k) = self.page_length(i, n) {
            return self.tell(m, page, k, Value::Double(v.to_f64()? / super::calc::MM));
        }
        match n {
            "headerison" | "footerison" => {
                let x = self.word(What::Doc);
                let footer = n == "footerison";
                if !v.to_bool()? && x.has_head(i, footer, 1) {
                    x.put_side(Side::Head(i, footer, 1), "")?;
                }
                Ok(())
            }
            "headerisshared" | "footerisshared" => {
                let on = !v.to_bool()?;
                self.tell(m, page, "oddandevenpagesheaderfooter", Value::Bool(on))
            }
            "firstisshared" => {
                let on = !v.to_bool()?;
                self.tell(m, page, "differentfirstpageheaderfooter", Value::Bool(on))
            }
            // The macro changes width and height too.
            "islandscape" => Ok(()),
            "headerheight" | "footerheight" | "headerbodydistance" | "footerbodydistance" | "headerisdynamicheight" | "footerisdynamicheight" | "pagestylelayout" => {
                self.word(What::Quiet("PageStyle")).keep(n, v);
                Ok(())
            }
            _ => later(&format!("PageStyle.{n}")),
        }
    }

    // ------------------------------------------------------------ notes, bookmarks and fields

    /// Deletes what an object stands for.
    pub fn remove(&self, m: &mut Machine, k: &Kind) -> Res<()> {
        match k {
            Kind::Table(h) => _ = self.ask(m, What::Table(h.clone()), "delete", vec![])?,
            Kind::Mark(n) => _ = self.ask(m, What::Bookmark(n.clone()), "delete", vec![])?,
            Kind::Note(end, i) => _ = self.ask(m, What::Note(*end, *i), "delete", vec![])?,
            Kind::Remark(i) => _ = self.ask(m, What::Comment(*i), "delete", vec![])?,
            Kind::Field(h) | Kind::Picture(h) => self.st.delete(self.st.span(h))?,
            Kind::Para(h) => self.st.delete(self.st.span(h))?,
            Kind::New(n) => {
                let live = n.borrow_mut().live.take();
                match live {
                    Some(k) => self.remove(m, &k)?,
                    None => return fault(5),
                }
            }
            _ => return fault(5),
        }
        Ok(())
    }

    fn new_member(&self, m: &mut Machine, k: &Rc<RefCell<New>>, n: &str, a: &Args) -> Res<Value> {
        let live = k.borrow().live.clone();
        if let Some(kind) = live {
            return Uno { kind, ..self.clone() }.get(m, n, a);
        }
        let service = k.borrow().service.clone();
        Ok(match n {
            "initialize" => {
                let (r, c) = (whole(m, a, 0)?, whole(m, a, 1)?);
                k.borrow_mut().props.extend([("rows".into(), Value::Long(r)), ("columns".into(), Value::Long(c))]);
                Value::Empty
            }
            "supportsservice" => Value::Bool(words(m, a, 0)?.to_lowercase() == format!("{ROOT}{service}")),
            "getcellbyname" | "getcellbyposition" | "getcellrangebyname" => return fail("The table is not in the document yet: the macro must use insertTextContent first"),
            "attach" => {
                let r = a.need(0, "")?.clone();
                self.insert_content(m, &r, k, false)?;
                Value::Empty
            }
            // The text of a note, which goes in with it.
            "text" | "start" | "end" | "createtextcursor" if service.ends_with("note") => return later("Footnote.Text before the note is in the document"),
            _ => k.borrow().props.iter().find(|p| p.0 == n).map_or(Value::Empty, |p| p.1.clone()),
        })
    }

    fn note(&self, m: &mut Machine, end: bool, i: usize, n: &str, a: &Args) -> Res<Value> {
        Ok(match n {
            "label" => Value::text(""),
            "anchor" => {
                let mark = if end { crate::doc::endnotes::sup(i + 1) } else { crate::doc::notes::sup(i + 1) };
                let units = self.st.with(|m| m.units.clone());
                let hit = units.iter().find_map(|u| {
                    let t = self.st.text(u.inner());
                    let k = t.find(&mark)?;
                    let s = u.at + t[..k].encode_utf16().count() as u32;
                    Some(Span { s, e: s + mark.encode_utf16().count() as u32 })
                });
                hit.map_or(Value::Nothing, |g| self.over(g))
            }
            "dispose" => {
                self.remove(m, &Kind::Note(end, i))?;
                Value::Empty
            }
            "supportsservice" => {
                let t = words(m, a, 0)?.to_lowercase();
                Value::Bool(t == format!("{ROOT}text.{}", if end { "endnote" } else { "footnote" }) || !end && t.ends_with("text.basefootnote"))
            }
            _ => return Uno { kind: Kind::Side(Side::Note(end, i)), ..self.clone() }.get(m, n, a),
        })
    }

    fn mark(&self, m: &mut Machine, name: &str, n: &str) -> Res<Value> {
        let Some(g) = self.st.bookmark(name) else { return fault_with(1, format!("There is no bookmark \"{name}\"")) };
        Ok(match n {
            "name" => Value::text(name),
            "anchor" => self.over(g),
            "dispose" => {
                self.remove(m, &Kind::Mark(name.into()))?;
                Value::Empty
            }
            "supportsservice" => Value::Bool(true),
            _ => return unknown("Bookmark", n),
        })
    }

    /// The fields of the document and its comments, which are fields in LibreOffice too.
    fn fields(&self) -> Vec<Value> {
        let st = &self.st;
        let key = |r: &crate::doc::Run| match (&r.code, &r.field) {
            (Some(c), _) if c.ruby_text().is_none() => Some(std::sync::Arc::as_ptr(c) as usize),
            (_, Some(f)) => Some(std::sync::Arc::as_ptr(f) as usize),
            _ => None,
        };
        let mut l: Vec<Value> = st.stretches(self.all(), key).into_iter().map(|x| self.give(Kind::Field(st.held(x.0)))).collect();
        l.extend((0..st.ed.borrow().doc.comments.len()).map(|i| self.give(Kind::Remark(i))));
        l
    }

    /// What a field does, as Word writes it.
    fn command_of(&self, h: &Held) -> String {
        let xml = |x: &str| {
            let k = x.trim_start_matches('<').trim_start_matches("text:");
            match k.split([' ', '>', '/']).next().unwrap_or("") {
                "page-number" => "PAGE",
                "page-count" => "NUMPAGES",
                "date" | "time" => "DATE",
                "file-name" => "FILENAME",
                "title" => "TITLE",
                "author-name" | "initial-creator" => "AUTHOR",
                _ => "",
            }
            .to_string()
        };
        let g = self.st.span(h);
        self.st.stretches(g, |r| r.code.as_ref().map(|c| c.instr.clone()).or_else(|| r.field.as_ref().map(|f| xml(&f.xml)))).into_iter().next().map(|x| x.1).unwrap_or_default()
    }

    fn field(&self, m: &mut Machine, h: &Rc<Held>, n: &str, a: &Args) -> Res<Value> {
        let g = self.st.span(h);
        Ok(match n {
            "getpresentation" | "currentpresentation" | "content" | "string" => {
                let code = !a.is_empty() && at(m, a, 0)?.to_bool()?;
                Value::text(if code { self.command_of(h) } else { self.string(g) })
            }
            "anchor" => self.over(g),
            "update" => Value::Empty,
            "dispose" => {
                self.remove(m, &Kind::Field(h.clone()))?;
                Value::Empty
            }
            "supportsservice" => {
                let t = words(m, a, 0)?.to_lowercase();
                let name = match self.command_of(h).split_whitespace().next().unwrap_or("").to_uppercase().as_str() {
                    "PAGE" => "pagenumber",
                    "NUMPAGES" => "pagecount",
                    "DATE" | "TIME" | "CREATEDATE" | "SAVEDATE" => "datetime",
                    "FILENAME" => "filename",
                    "TITLE" => "docinfo.title",
                    "AUTHOR" => "author",
                    "REF" | "PAGEREF" | "NOTEREF" => "getreference",
                    "SEQ" => "setexpression",
                    "FILLIN" | "ASK" => "input",
                    "MERGEFIELD" => "database",
                    _ => "",
                };
                Value::Bool(!name.is_empty() && t.trim_start_matches(ROOT) == format!("text.textfield.{name}") || t == format!("{ROOT}text.textfield"))
            }
            _ => self.word(What::Quiet("Field")).kept(n).unwrap_or(Value::Empty),
        })
    }

    fn remark(&self, m: &mut Machine, i: usize, n: &str, a: &Args) -> Res<Value> {
        let what = What::Comment(i);
        Ok(match n {
            "content" | "getpresentation" => self.ask(m, what, "text", vec![])?,
            "author" => self.ask(m, what, "author", vec![])?,
            "initials" => self.ask(m, what, "initial", vec![])?,
            "resolved" => self.ask(m, what, "done", vec![])?,
            "anchor" => {
                let v = self.ask(m, what, "scope", vec![])?;
                match super::word::what_of(&v) {
                    Some(What::Range(h)) => self.give(Kind::Range(h)),
                    _ => Value::Nothing,
                }
            }
            "dispose" => {
                self.remove(m, &Kind::Remark(i))?;
                Value::Empty
            }
            "supportsservice" => {
                let t = words(m, a, 0)?.to_lowercase();
                Value::Bool(t == format!("{ROOT}text.textfield.annotation") || t == format!("{ROOT}text.textfield"))
            }
            "date" | "datetimevalue" => {
                let d = self.ask(m, what, "date", vec![])?;
                let part = |m: &mut Machine, n: &str| m.builtin(n, &Args::of(vec![d.clone()]));
                let l = [("day", part(m, "day")?), ("month", part(m, "month")?), ("year", part(m, "year")?)];
                if n == "date" {
                    made(m, "date", &l)
                } else {
                    let t = [("hours", part(m, "hour")?), ("minutes", part(m, "minute")?), ("seconds", part(m, "second")?)];
                    made(m, "datetime", &[l.as_slice(), t.as_slice()].concat())
                }
            }
            _ => return unknown("Annotation", n),
        })
    }
}

impl Thing for Uno {
    fn type_name(&self) -> String {
        "Object".into()
    }

    fn get(&self, m: &mut Machine, n: &str, a: &Args) -> Res<Value> {
        if n.is_empty() && a.is_empty() {
            return fault_with(13, "The macro uses an object where a value must be");
        }
        let n = property(n, a);
        match n {
            "setpropertyvalue" => {
                let p = words(m, a, 0)?.to_lowercase();
                self.set(m, &p, &Args::default(), a.need(1, "")?.clone())?;
                return Ok(Value::Empty);
            }
            "setpropertyvalues" => {
                let (Value::Array(k), Value::Array(v)) = (at(m, a, 0)?, at(m, a, 1)?) else { return fault(13) };
                let (k, v) = (k.borrow().items.clone(), v.borrow().items.clone());
                for (k, v) in k.iter().zip(v) {
                    self.set(m, &k.to_text()?.to_lowercase(), &Args::default(), v)?;
                }
                return Ok(Value::Empty);
            }
            "getpropertyvalue" => {
                let p = words(m, a, 0)?.to_lowercase();
                return self.get(m, &p, &Args::default());
            }
            "addeventlistener" | "removeeventlistener" | "addmodifylistener" | "removemodifylistener" | "addrefreshlistener" => return Ok(Value::Empty),
            "propertysetinfo" => return Ok(self.give(Kind::Quiet("PropertySetInfo"))),
            // ElementNames(2) is an item of the list.
            "elementnames" | "getelementnames" | "dataarray" | "data" | "cellnames" | "tablecolumnseparators" if !a.is_empty() => {
                let l = self.get(m, n.strip_prefix("get").unwrap_or(n), &Args::default())?;
                return m.item(&l, a);
            }
            _ => {}
        }
        // setString("a") is String = "a".
        if let Some(p) = n.strip_prefix("set").filter(|p| !p.is_empty() && a.items.len() == 1 && *p != "propertytodefault") {
            self.set(m, p, &Args::default(), a.items[0].clone())?;
            return Ok(Value::Empty);
        }
        match &self.kind {
            Kind::Doc => self.doc(m, n, a),
            Kind::Controller => self.controller(m, n, a),
            Kind::Text(_) | Kind::Range(_) | Kind::Cursor(..) | Kind::View | Kind::Para(_) | Kind::Portion(..) => self.text_member(m, n, a),
            Kind::Side(s) => self.side(m, *s, None, n, a),
            Kind::SideCursor(s, k) => self.side(m, *s, Some(k), n, a),
            Kind::Table(_) | Kind::Cell(_) | Kind::Cells(..) | Kind::TableCursor(..) | Kind::Lines(..) | Kind::Line(..) => self.table_member(m, n, a),
            Kind::Enum(l, i) => match n {
                "hasmoreelements" => Ok(Value::Bool(i.get() < l.len())),
                "nextelement" => {
                    let v = l.get(i.get()).cloned().ok_or_else(outside)?;
                    i.set(i.get() + 1);
                    Ok(v)
                }
                _ => unknown("Enumeration", n),
            },
            Kind::Some(l) => match n {
                "count" => Ok(long(l.len() as i64)),
                "" | "getbyindex" => usize::try_from(whole(m, a, 0)?).ok().and_then(|i| l.get(i)).cloned().ok_or_else(outside),
                "createenumeration" => Ok(self.several(l.to_vec())),
                "haselements" => Ok(Value::Bool(!l.is_empty())),
                "supportsservice" => Ok(Value::Bool(words(m, a, 0)?.to_lowercase() == format!("{ROOT}text.textranges"))),
                "implementationname" => Ok(Value::text("SwXTextRanges")),
                _ => unknown("TextRanges", n),
            },
            Kind::List(w) => self.list(m, *w, n, a),
            Kind::Mark(t) => self.mark(m, t, n),
            Kind::Note(end, i) => self.note(m, *end, *i, n, a),
            Kind::Remark(i) => self.remark(m, *i, n, a),
            Kind::Field(h) => self.field(m, h, n, a),
            Kind::Picture(h) => match n {
                "anchor" => Ok(self.over(self.st.span(h))),
                "dispose" => self.remove(m, &self.kind).map(|()| Value::Empty),
                "supportsservice" => Ok(Value::Bool(words(m, a, 0)?.to_lowercase() == format!("{ROOT}text.textgraphicobject"))),
                _ => later(&format!("TextGraphicObject.{n}")),
            },
            Kind::New(k) => self.new_member(m, k, n, a),
            Kind::Style(s, id) => self.style_member(m, *s, id, n),
            Kind::Page(i) => self.page(m, *i, n),
            Kind::Finder(f) => f.borrow().get(n),
            Kind::Frame => match n {
                "controller" => Ok(self.give(Kind::Controller)),
                "title" | "name" => Ok(Value::text(&*self.st.name)),
                "containerwindow" | "componentwindow" => Ok(self.give(Kind::Quiet("Window"))),
                "activate" | "setfocus" => Ok(Value::Empty),
                "close" | "dispose" => no_files("Frame.close"),
                _ => unknown("Frame", n),
            },
            Kind::Desktop => match n {
                "currentcomponent" => Ok(self.give(Kind::Doc)),
                "currentframe" | "activeframe" => Ok(self.give(Kind::Frame)),
                _ => no_files(&format!("StarDesktop.{n}")),
            },
            Kind::Dispatcher => match n {
                "executedispatch" => self.dispatch(m, a),
                _ => unknown("DispatchHelper", n),
            },
            Kind::Libraries => match n {
                "loadlibrary" => Ok(Value::Empty),
                "islibraryloaded" | "hasbyname" | "islibrarypasswordverified" => Ok(Value::Bool(true)),
                "islibrarypasswordprotected" | "islibraryreadonly" | "islibrarylink" => Ok(Value::Bool(false)),
                "basiclibraries" | "dialoglibraries" => Ok(self.give(Kind::Libraries)),
                _ => fault_with(70, format!("\"BasicLibraries.{n}\" is not allowed: macros in Voffice cannot change macros")),
            },
            Kind::Toolkit => match n {
                "createmessagebox" => Ok(self.give(Kind::Box(Rc::new(box_of(m, a)?)))),
                _ => Ok(self.give(Kind::Quiet("Toolkit"))),
            },
            Kind::Box(q) => match n {
                "execute" => Ok(Value::Long(ask(m, q))),
                "messagetext" => Ok(Value::text(&*q.text)),
                "captiontext" => Ok(Value::text(&*q.title)),
                _ => Ok(Value::Empty),
            },
            Kind::Script(module, name) => match n {
                "invoke" => {
                    let l = match a.items.first() {
                        Some(Value::Array(l)) => l.borrow().items.clone(),
                        _ => Vec::new(),
                    };
                    let kinds = [ProcKind::Function, ProcKind::Sub];
                    let hit = (0..m.units.len()).filter(|u| module.is_empty() || m.units[*u].name.eq_ignore_ascii_case(module)).find_map(|u| m.find(u, name, &kinds).map(|p| (u, p)));
                    match hit {
                        Some((u, p)) => m.call_in(u, p, l),
                        None => fault_with(35, format!("There is no macro with the name \"{name}\"")),
                    }
                }
                _ => unknown("Script", n),
            },
            Kind::Quiet("ScriptProvider") => {
                let url = words(m, a, 0)?;
                let low = url.to_lowercase();
                let own = low.contains("language=basic") && low.contains("location=document");
                let Some(path) = low.strip_prefix("vnd.sun.star.script:").filter(|_| own && n == "getscript") else { return no_files(&url) };
                let mut l = path.split('?').next().unwrap_or("").rsplit('.');
                let (name, module) = (l.next().unwrap_or("").to_string(), l.next().unwrap_or("").to_string());
                Ok(self.give(Kind::Script(module, name)))
            }
            Kind::Quiet("StatusIndicator") if matches!(n, "start" | "settext") => {
                let t = words(m, a, 0)?;
                m.screen.status(&t);
                Ok(Value::Empty)
            }
            Kind::Quiet("PropertySetInfo") => match n {
                "haspropertybyname" => Ok(Value::Bool(true)),
                _ => later(&format!("PropertySetInfo.{n}")),
            },
            Kind::Quiet(k) => {
                let x = self.word(What::Quiet(k));
                match x.kept(n) {
                    Some(v) => Ok(v),
                    None if *k == "Window" && n == "toolkit" => Ok(self.give(Kind::Toolkit)),
                    None if *k == "ServiceManager" && n.starts_with("createinstance") => self.service(&words(m, a, 0)?),
                    None if *k == "DocumentProperties" => Ok(Value::text("")),
                    None => Ok(Value::Empty),
                }
            }
        }
    }

    fn set(&self, m: &mut Machine, n: &str, a: &Args, v: Value) -> Res<()> {
        if n.is_empty() || !a.is_empty() {
            return fault(423);
        }
        match &self.kind {
            Kind::Text(_) | Kind::Range(_) | Kind::Cursor(..) | Kind::View | Kind::Para(_) | Kind::Portion(..) => self.set_text(m, n, v),
            Kind::Side(s) => self.set_side(m, *s, None, n, v),
            Kind::SideCursor(s, k) => self.set_side(m, *s, Some(k), n, v),
            Kind::Note(end, i) => self.set_side(m, Side::Note(*end, *i), None, n, v),
            Kind::Table(_) | Kind::Cell(_) | Kind::Cells(..) | Kind::TableCursor(..) | Kind::Lines(..) | Kind::Line(..) => self.set_table(m, n, v),
            Kind::Some(l) => {
                for x in l.iter() {
                    m.set_member(x, n, a, v.clone(), false)?;
                }
                Ok(())
            }
            Kind::New(k) => {
                let live = k.borrow().live.clone();
                if let Some(kind) = live {
                    return Uno { kind, ..self.clone() }.set(m, n, a, v);
                }
                let l = &mut k.borrow_mut().props;
                l.retain(|p| p.0 != n);
                l.push((n.into(), v));
                Ok(())
            }
            Kind::Style(s, id) => {
                let of = Of::Style(*s, id.clone());
                if self.set_look(m, &of, n, v)? { Ok(()) } else { later(&format!("ParagraphStyle.{n}")) }
            }
            Kind::Page(i) => self.set_page(m, *i, n, v),
            Kind::Finder(f) => {
                let v = if matches!(v, Value::Array(_)) { v } else { m.plain(v)? };
                f.borrow_mut().set(n, &v)
            }
            Kind::Remark(i) => {
                let to = match n {
                    "content" => "text",
                    "author" => "author",
                    "resolved" => "done",
                    _ => return later(&format!("Annotation.{n}")),
                };
                self.tell(m, What::Comment(*i), to, v)
            }
            Kind::Field(_) => {
                self.word(What::Quiet("Field")).keep(n, v);
                Ok(())
            }
            Kind::Picture(_) => later(&format!("TextGraphicObject.{n}")),
            Kind::Mark(old) if n == "name" => {
                let to = v.to_text()?.to_string();
                let Some(g) = self.st.bookmark(old) else { return fault(5) };
                self.remove(m, &self.kind)?;
                self.word(What::Doc).mark(self.mark_name(&to), g).map(|_| ())
            }
            Kind::Doc if n == "recordchanges" => {
                self.st.ed.borrow_mut().track = v.to_bool()?;
                Ok(())
            }
            Kind::Quiet(k) => {
                if *k == "StatusIndicator" && n == "text" {
                    m.screen.status(&v.to_text()?);
                }
                self.word(What::Quiet(k)).keep(n, v);
                Ok(())
            }
            Kind::Doc | Kind::Frame | Kind::Desktop | Kind::Controller => {
                self.word(What::Quiet("Document")).keep(n, v);
                Ok(())
            }
            _ => fault(423),
        }
    }

    fn each(&self, m: &mut Machine) -> Res<Vec<Value>> {
        match &self.kind {
            Kind::Enum(l, i) => Ok(l[i.replace(l.len()).min(l.len())..].to_vec()),
            Kind::Some(l) => Ok(l.to_vec()),
            Kind::List(_) | Kind::Text(_) | Kind::Para(_) => {
                let l = self.get(m, "createenumeration", &Args::default())?;
                match uno_of(&l).map(|u| u.kind) {
                    Some(Kind::Enum(l, _)) => Ok(l.to_vec()),
                    _ => fault(423),
                }
            }
            Kind::Lines(..) => {
                let n = self.get(m, "count", &Args::default())?.to_i32()?;
                (0..n).map(|i| self.get(m, "getbyindex", &Args::of(vec![Value::Long(i)]))).collect()
            }
            _ => fault(423),
        }
    }

    fn identity(&self) -> String {
        match &self.kind {
            Kind::Doc => "doc".into(),
            Kind::New(k) => format!("new {:?}", Rc::as_ptr(k)),
            k => format!("{k:?}"),
        }
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }
}
