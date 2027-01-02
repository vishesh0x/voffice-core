//! Macros of office files: the text of the modules, and an engine that can run it.
//!
//! Nothing in a file starts a macro. The app shows the macros that a file has, asks the person for this file, and then names the
//! procedure to run. The engine has no way to the disk, the network, other programs or the settings of the system: such a
//! statement gives an error that the person sees. A run also has limits for time and memory, and the app can stop it.

mod builtins;
pub mod edit;
mod excel;
mod forms;
mod excel_book;
mod excel_look;
mod excel_names;
mod excel_page;
mod excel_range;
mod lexer;
mod objects;
mod parser;
mod calc;
pub mod cells;
pub mod dialog;
pub mod flow;
pub mod policy;
pub mod press;
pub mod remote;
mod run;
mod source;
pub(crate) use source::decoded;
pub mod store;
mod syntax;
mod uno;
mod uno_dialog;
mod word;
mod word_find;
mod word_form;
mod word_look;
mod word_names;
mod word_range;
mod word_table;
mod word_text;
mod writer;
mod writer_command;
mod writer_table;
mod writer_text;
mod value;
mod vba_file;

pub use source::read;

use crate::edit::sheet::SheetEdit;
use crate::edit::word::WordEdit;
use crate::file::workbook::Workbook;

/// Which Basic a project is written in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    /// Visual Basic for Applications of Microsoft Office.
    #[default]
    Vba,
    /// The Basic of LibreOffice and OpenOffice.
    Basic,
}

/// What a module belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModuleKind {
    #[default]
    Code,
    Class,
    /// The code of a sheet, of the workbook or of the document.
    Document,
    /// The code of a dialog.
    Form,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    /// The library that holds it; empty in a VBA project.
    pub library: String,
    pub kind: ModuleKind,
    pub text: String,
}

/// The macros of a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Project {
    pub language: Language,
    pub name: String,
    pub modules: Vec<Module>,
    pub dialogs: Vec<dialog::Dialog>,
    /// Scripts in other languages (Python, JavaScript, BeanShell), by their names in the file. They never run.
    pub others: Vec<String>,
    /// A password keeps the text from being seen in other programs.
    pub locked: bool,
    /// Some text could not be read.
    pub damaged: bool,
    /// The code page of a VBA project that is in a file. 0: the text can hold all letters.
    pub page: u32,
}

/// What stops a macro that does not end by itself.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The seconds that it may work. The time that a message waits for its answer does not count.
    pub seconds: u32,
    /// The bytes that its texts and arrays may hold.
    pub memory: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { seconds: 300, memory: 256 * 1024 * 1024 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Buttons {
    Ok,
    OkCancel,
    AbortRetryIgnore,
    YesNoCancel,
    YesNo,
    RetryCancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Ok,
    Cancel,
    Abort,
    Retry,
    Ignore,
    Yes,
    No,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    None,
    Stop,
    Question,
    Warning,
    Info,
}

/// A message that a macro shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub title: String,
    pub buttons: Buttons,
    pub sign: Sign,
    /// The button that Enter presses, from 0.
    pub first: u8,
}

/// What the app does for a macro that runs. The macro runs on a thread of its own, so an app hands the calls to its window.
pub trait Screen: Send {
    fn message(&mut self, m: &Message) -> Answer;
    /// Asks for a text. None: the person said Cancel.
    fn ask(&mut self, text: &str, title: &str, now: &str) -> Option<String>;
    /// A line of Debug.Print.
    fn print(&mut self, _line: &str) {}
    /// A text for the status bar; empty: the usual one again.
    fn status(&mut self, _text: &str) {}
    /// Shows a dialog of the macro. False: this app has no dialogs for macros.
    fn dialog_open(&mut self, _id: u32, _d: &dialog::Dialog) -> bool {
        false
    }
    fn dialog_change(&mut self, _id: u32, _c: &dialog::Change) {}
    fn dialog_close(&mut self, _id: u32) {}
    /// The next thing that the person did in a dialog. `wait`: until there is one; None then means that the macro must stop.
    fn dialog_event(&mut self, _wait: bool) -> Option<dialog::Event> {
        None
    }
    /// Called about ten times in a second. False stops the macro.
    fn go_on(&mut self) -> bool {
        true
    }
}

/// Why a macro stopped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Failure {
    /// The error number of Visual Basic; below 0: a limit, or the person stopped it.
    pub number: i32,
    pub text: String,
    pub module: String,
    pub procedure: String,
    pub line: u32,
}

/// What a macro left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub failure: Option<Failure>,
    /// What a function gave, as a text.
    pub result: Option<String>,
    /// The lines of Debug.Print.
    pub printed: Vec<String>,
    /// The macro asked to save the document. The app does it, or asks the person.
    pub save: bool,
}

/// The stack of the thread that runs a macro.
pub(crate) const STACK: usize = 128 * 1024 * 1024;

/// A procedure that a person can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Macro {
    pub library: String,
    pub module: String,
    pub name: String,
    /// The key that starts it with Ctrl; a capital letter: with Shift too.
    pub key: Option<char>,
}

/// Reads the text of all modules. An error names the module and the line.
fn units(p: &Project) -> Result<Vec<syntax::Unit>, Failure> {
    p.modules
        .iter()
        .map(|m| {
            let class = m.kind != ModuleKind::Code;
            parser::parse(&m.name, &m.text, &parser::Options { vba: p.language == Language::Vba, class }).map_err(|(line, text)| Failure { module: m.name.clone(), line, text, number: 1, ..Default::default() })
        })
        .collect()
}

/// The macros of a project: procedures without values, in modules of code and of the document. A module with a fault in its
/// text gives none.
pub fn list(p: &Project) -> Vec<Macro> {
    let mut out = Vec::new();
    for m in p.modules.iter().filter(|m| matches!(m.kind, ModuleKind::Code | ModuleKind::Document)) {
        let o = parser::Options { vba: p.language == Language::Vba, class: m.kind != ModuleKind::Code };
        let Ok(u) = parser::parse(&m.name, &m.text, &o) else { continue };
        for q in u.procs.iter().filter(|q| q.kind == syntax::ProcKind::Sub && q.public && q.params.iter().all(|p| p.optional || p.rest)) {
            let name = written(&m.text, &q.name);
            let key = u.keys.iter().find(|k| k.0 == q.name).map(|k| k.1);
            out.push(Macro { library: m.library.clone(), module: m.name.clone(), name, key });
        }
    }
    out
}

/// A name with the letter case of the text.
fn written(text: &str, low: &str) -> String {
    let words = |l: &str| l.split(|c: char| !c.is_alphanumeric() && c != '_').map(str::to_string).collect::<Vec<_>>();
    text.lines()
        .filter(|l| l.to_ascii_lowercase().contains("sub "))
        .flat_map(words)
        .find(|w| w.to_lowercase() == low)
        .unwrap_or_else(|| low.to_string())
}

/// Checks the text of a project. None: all modules can be read.
pub fn check(p: &Project) -> Option<Failure> {
    units(p).err()
}

/// Which procedure starts, and the yes of the person for it.
#[derive(Clone, Debug)]
pub struct Start<'a> {
    pub project: &'a Project,
    pub permit: &'a policy::Permit,
    /// Empty: the first module that has the procedure.
    pub module: &'a str,
    pub name: &'a str,
    pub args: &'a [&'a str],
    /// The button that starts it: its name, and its words. The macro can ask for it.
    pub pressed: Option<(&'a str, &'a str)>,
    pub limits: Limits,
}

impl<'a> Start<'a> {
    pub fn new(project: &'a Project, permit: &'a policy::Permit, module: &'a str, name: &'a str) -> Start<'a> {
        Start { project, permit, module, name, args: &[], pressed: None, limits: Limits::default() }
    }
}

/// Runs a procedure without a document.
pub fn run(s: &Start, screen: Box<dyn Screen>) -> Outcome {
    with_machine(s, screen, |m| {
        m.start()?;
        start(m, s)
    })
}

/// Runs a procedure that works on a workbook. All that it changes is one step for undo. A macro that stops with an error leaves
/// what it did until then, as in Excel.
pub fn run_on_sheet(s: &Start, ed: &mut SheetEdit, file: &str, screen: Box<dyn Screen>) -> Outcome {
    let p = s.project;
    let mut out = Outcome::default();
    let mut place = None;
    ed.one_step(|e| {
        let (mut back, mut save) = (None, false);
        out = with_machine(s, screen, |m| {
            let documents: Vec<String> = p.modules.iter().filter(|m| m.kind == ModuleKind::Document).map(|m| m.name.clone()).collect();
            let st = excel::State::new(e, file, &documents);
            st.button.replace(s.pressed.map(|b| b.0.to_string()));
            m.host = Some(calc::host(p.language, &st));
            let done = m.start().and_then(|()| start(m, s));
            // The objects that end now can still work on the sheets.
            m.finish();
            save = st.save.get();
            let mut ed = st.ed.borrow_mut();
            let empty = Workbook { book: Default::default(), current: 0, fonts: Default::default(), form: None };
            let e = std::mem::replace(&mut ed.0, SheetEdit::new(empty));
            if st.touched.get() {
                back = Some(e);
            } else {
                place = Some((e.wb.current, e.active, e.corner));
            }
            done
        });
        out.save = save;
        back
    });
    // A macro that only read, or only selected, leaves nothing to undo.
    if let Some(p) = place {
        (ed.wb.current, ed.active, ed.corner) = p;
    }
    out
}

/// Runs a procedure that works on a document. All that it changes is one step for undo.
pub fn run_on_text(s: &Start, ed: &mut WordEdit, file: &str, screen: Box<dyn Screen>) -> Outcome {
    let mut out = Outcome::default();
    ed.one_step(|e| {
        let (mut back, mut save) = (None, false);
        out = with_machine(s, screen, |m| {
            let st = word_text::State::new(e, file);
            m.host = Some(if s.project.language == Language::Vba { std::rc::Rc::new(word::Word(st.clone())) } else { writer::host(&st) });
            let done = m.start().and_then(|()| start(m, s));
            m.finish();
            st.end();
            save = st.save.get();
            back = Some(std::mem::replace(&mut *st.ed.borrow_mut(), WordEdit::new(crate::doc::Doc::new(Vec::new(), Default::default()))));
            done
        });
        out.save = save;
        back
    });
    out
}

fn start(m: &mut run::Machine, s: &Start) -> value::Res<Option<String>> {
    use syntax::{low, ProcKind};
    let (module, name) = (s.module, low(s.name));
    let found = (0..m.units.len()).filter(|u| module.is_empty() || m.units[*u].name.eq_ignore_ascii_case(module)).find_map(|u| m.find(u, &name, &[ProcKind::Sub, ProcKind::Function]).map(|p| (u, p)));
    let Some((u, p)) = found else { return value::fault_with(35, format!("There is no macro with the name \"{name}\"")) };
    let mut args: Vec<value::Value> = s.args.iter().map(|a| value::Value::text(*a)).collect();
    // LibreOffice gives the event to a macro that takes a value.
    if let Some((name, text)) = s.pressed.filter(|_| s.project.language == Language::Basic && args.is_empty()) {
        if m.units[u].procs[p].params.first().is_some_and(|p| !p.rest) {
            args.push(uno_dialog::pressed(m, name, text));
        }
    }
    let done = m.call_in(u, p, args).and_then(|v| forms::rest(m).map(|()| v));
    while let Some(id) = m.open_forms.last().map(|h| h.form().id) {
        forms::shut(m, id);
    }
    let v = done?;
    Ok(match v {
        value::Value::Empty => None,
        v => m.plain(v).ok().and_then(|v| v.to_text().ok()).map(|t| t.to_string()),
    })
}

/// The names of the libraries, in small letters.
fn libraries(p: &Project) -> Vec<std::rc::Rc<str>> {
    let mut l: Vec<std::rc::Rc<str>> = p.modules.iter().filter(|m| !m.library.is_empty()).map(|m| syntax::low(&m.library)).collect();
    l.dedup();
    l
}

/// Makes the machine on a thread with a large stack and lets `f` work with it.
fn with_machine(s: &Start, screen: Box<dyn Screen>, f: impl FnOnce(&mut run::Machine) -> value::Res<Option<String>> + Send) -> Outcome {
    let (p, limits) = (s.project, s.limits);
    if !s.permit.covers(p) {
        return Outcome { failure: Some(Failure { number: 70, text: "The macros of this file are off".into(), ..Default::default() }), ..Default::default() };
    }
    let work = move || {
        let units = match units(p) {
            Ok(u) => u,
            Err(e) => return Outcome { failure: Some(e), ..Default::default() },
        };
        let mut m = run::Machine::new(units, &p.name, limits, screen);
        m.libraries = libraries(p);
        m.library_dialogs = p.dialogs.iter().filter(|d| !d.library.is_empty()).cloned().collect();
        let form = |x: &Module| p.dialogs.iter().find(|d| x.kind == ModuleKind::Form && d.library.is_empty() && d.name.eq_ignore_ascii_case(&x.name)).cloned().map(std::rc::Rc::new);
        m.dialogs = p.modules.iter().map(form).collect();
        let done = f(&mut m);
        let (failure, result) = match done {
            Ok(r) => (None, r),
            Err(e) if e.number == value::ENDED => (None, None),
            Err(e) => (Some(m.failure(e)), None),
        };
        m.finish();
        Outcome { failure, result, printed: std::mem::take(&mut m.printed), save: false }
    };
    let failed = |text: &str| Outcome { failure: Some(Failure { number: 51, text: text.into(), ..Default::default() }), ..Default::default() };
    std::thread::scope(|s| match std::thread::Builder::new().name("macro".into()).stack_size(STACK).spawn_scoped(s, work) {
        Ok(h) => h.join().unwrap_or_else(|_| failed("The macro engine has a fault")),
        Err(_) => failed("The macro cannot start"),
    })
}
