//! Macros of a document for the apps: what the file has, the yes of the person, and a run that talks with the window.
//!
//! The engine and its limits are in the core: nothing starts by itself, and a macro has no way to files, the network or other
//! programs. Here are only the types that go over to the apps.

use crate::doc::{doc_out_kept, doc_whole, DocData};
use crate::{BookEngine, SheetEngine};
use documents_core::edit::sheet::SheetEdit;
use documents_core::edit::word::WordEdit;
use documents_core::file::workbook::Workbook;
use documents_core::macros as m;
use m::dialog as dl;
use m::press::{Missing, Press};
use m::policy::{Answered, Policy, Want};
use m::remote::{remote, Remote, Reply, Talk};
use std::sync::{Arc, Mutex};

/// A macro that a person can start.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MacroItem {
    pub library: String,
    pub module: String,
    pub name: String,
    /// The key that starts it with Ctrl; a capital letter: with Shift too. Empty: none.
    pub key: String,
}

#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq)]
pub enum MacroModuleKind {
    Code,
    Class,
    /// The code of a sheet, of the workbook or of the document: it cannot be deleted.
    Document,
    /// The code of a dialog.
    Form,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MacroModule {
    pub library: String,
    pub name: String,
    pub kind: MacroModuleKind,
    /// The text for the eye, without the lines that Office keeps for itself.
    pub text: String,
}

/// Something outside the document that the text of the macros asks for. Voffice stops all of it, and the question shows it.
#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq)]
pub enum MacroWant {
    Start,
    Files,
    Programs,
    System,
    Network,
    Settings,
    Keys,
    Macros,
    Hidden,
}

/// The macros of a file. It does not change: each change gives a new one.
#[derive(uniffi::Object, Debug, PartialEq)]
pub struct MacroProject {
    pub(crate) inner: m::Project,
}

impl MacroProject {
    fn with(&self, f: impl FnOnce(&mut m::Project) -> bool) -> Option<Arc<MacroProject>> {
        let mut p = self.inner.clone();
        f(&mut p).then(|| Arc::new(MacroProject { inner: p }))
    }
}

/// The macros in the bytes of a file. None: it has none.
#[uniffi::export]
pub fn read_macros(data: Vec<u8>) -> Option<Arc<MacroProject>> {
    m::read(&data).filter(|p| !p.modules.is_empty() || !p.others.is_empty()).map(|p| Arc::new(MacroProject { inner: p }))
}

/// A button, a shape or a field that starts a macro: what the file says about it.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MacroPress {
    pub kind: MacroPressKind,
    /// The name of the macro, of the control, or the address of the script, as the file has it.
    pub text: String,
    /// The code name of the sheet; empty in a text document.
    pub module: String,
    /// The name and the words of the button, for the macro.
    pub name: String,
    pub words: String,
}

#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq)]
pub enum MacroPressKind {
    Named,
    Control,
    Script,
}

/// The macro of a button.
#[derive(uniffi::Enum, Debug, Clone, PartialEq)]
pub enum MacroFound {
    Start { start: MacroStart },
    /// It is in another file, or it is in another language.
    Elsewhere,
    /// The file has no macro with this name.
    Unknown { name: String },
    /// No macro belongs to the button.
    Nothing,
}

pub(crate) fn press_out(p: &Press, module: &str, name: &str, words: String) -> MacroPress {
    let (kind, text) = match p {
        Press::Named(t) => (MacroPressKind::Named, t),
        Press::Control(t) => (MacroPressKind::Control, t),
        Press::Script(t) => (MacroPressKind::Script, t),
    };
    MacroPress { kind, text: text.clone(), module: module.into(), name: name.into(), words }
}

/// Why changed macros cannot go into a file.
#[derive(uniffi::Enum, Debug, Clone, PartialEq)]
pub enum MacroRefusal {
    /// A password locks them.
    Locked,
    /// The file has no way to write this letter.
    Letter { letter: String },
    Damaged,
}

/// A saved file with its macros. Without bytes, nothing had to change or `refusal` says why not.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MacroSaved {
    pub bytes: Option<Vec<u8>>,
    pub refusal: Option<MacroRefusal>,
}

/// Puts macros into a file that was saved as `name`. `original`: the file that was opened; it can be empty.
#[uniffi::export]
pub fn save_macros(name: String, original: Vec<u8>, saved: Vec<u8>, project: Arc<MacroProject>) -> MacroSaved {
    use m::store::Refusal;
    match m::store::finish(&saved, &name, &original, Some(&project.inner)) {
        Ok(bytes) => MacroSaved { bytes, refusal: None },
        Err(r) => MacroSaved {
            bytes: None,
            refusal: Some(match r {
                Refusal::Locked => MacroRefusal::Locked,
                Refusal::Letter(c) => MacroRefusal::Letter { letter: c.into() },
                Refusal::Damaged => MacroRefusal::Damaged,
            }),
        },
    }
}

/// The ending of a file of the same kind as `ext` that can hold macros ("docx" gives "docm"). None: there is none.
#[uniffi::export]
pub fn macro_format(ext: String) -> Option<String> {
    m::store::format_for(&ext).map(Into::into)
}

/// Whether a file of this name can hold these macros.
#[uniffi::export]
pub fn can_hold_macros(name: String, project: Arc<MacroProject>) -> bool {
    m::store::language(&name) == Some(project.inner.language)
}

/// Macros for a new document of this kind ("docx", "xlsm"...), without a module. None: such a file cannot hold macros.
#[uniffi::export]
pub fn no_macros(ext: String) -> Option<Arc<MacroProject>> {
    m::store::empty(&ext).map(|p| Arc::new(MacroProject { inner: p }))
}

#[uniffi::export]
impl MacroProject {
    /// The macros that a person can start.
    pub fn list(&self) -> Vec<MacroItem> {
        m::list(&self.inner).into_iter().map(|x| MacroItem { library: x.library, module: x.module, name: x.name, key: x.key.map(String::from).unwrap_or_default() }).collect()
    }

    /// The modules with their text. Empty for a project with a password: its text stays closed.
    pub fn modules(&self) -> Vec<MacroModule> {
        let p = &self.inner;
        if p.locked {
            return Vec::new();
        }
        let kind = |k| match k {
            m::ModuleKind::Code => MacroModuleKind::Code,
            m::ModuleKind::Class => MacroModuleKind::Class,
            m::ModuleKind::Document => MacroModuleKind::Document,
            m::ModuleKind::Form => MacroModuleKind::Form,
        };
        p.modules.iter().map(|x| MacroModule { library: x.library.clone(), name: x.name.clone(), kind: kind(x.kind), text: m::edit::shown(p, x) }).collect()
    }

    /// Scripts in other languages, by their names in the file. They never run.
    pub fn others(&self) -> Vec<String> {
        self.inner.others.clone()
    }

    /// The macro that a button starts.
    pub fn find(&self, press: MacroPress) -> MacroFound {
        let p = match press.kind {
            MacroPressKind::Named => Press::Named(press.text),
            MacroPressKind::Control => Press::Control(press.text),
            MacroPressKind::Script => Press::Script(press.text),
        };
        match p.find(&self.inner, &press.module) {
            Ok(f) => MacroFound::Start { start: MacroStart { module: f.start.module, name: f.start.name, args: f.args, button: vec![press.name, press.words] } },
            Err(Missing::Elsewhere) => MacroFound::Elsewhere,
            Err(Missing::Name(name)) => MacroFound::Unknown { name },
            Err(Missing::Nothing) => MacroFound::Nothing,
        }
    }

    /// Whether a module can have this name.
    pub fn good_name(&self, library: String, name: String) -> bool {
        self.inner.good_name(&library, &name)
    }

    /// A password keeps the text closed.
    pub fn locked(&self) -> bool {
        self.inner.locked
    }

    /// Some text could not be read.
    pub fn damaged(&self) -> bool {
        self.inner.damaged
    }

    /// What the text of the macros asks for outside the document.
    pub fn wants(&self) -> Vec<MacroWant> {
        let one = |w| match w {
            Want::Start => MacroWant::Start,
            Want::Files => MacroWant::Files,
            Want::Programs => MacroWant::Programs,
            Want::System => MacroWant::System,
            Want::Network => MacroWant::Network,
            Want::Settings => MacroWant::Settings,
            Want::Keys => MacroWant::Keys,
            Want::Macros => MacroWant::Macros,
            Want::Hidden => MacroWant::Hidden,
        };
        m::policy::wants(&self.inner).into_iter().map(one).collect()
    }

    /// The line of the text for the eye that stands for a line of the module. Both start at 1.
    pub fn shown_line(&self, module: String, line: u32) -> u32 {
        self.inner.modules.iter().find(|x| x.name.eq_ignore_ascii_case(&module)).map_or(line, |x| m::edit::shown_line(&self.inner, x, line))
    }

    /// The person can write in these macros.
    pub fn can_change(&self) -> bool {
        self.inner.can_change()
    }

    /// With the new text of a module. None: nothing changed.
    pub fn change(&self, library: String, module: String, text: String) -> Option<Arc<MacroProject>> {
        self.with(|p| p.change(&library, &module, &text))
    }

    /// With a new module, the last one in the list, that has an empty macro.
    pub fn add(&self) -> Option<Arc<MacroProject>> {
        self.with(|p| p.add().is_some())
    }

    /// Without a module.
    pub fn remove(&self, library: String, module: String) -> Option<Arc<MacroProject>> {
        self.with(|p| p.remove(&library, &module))
    }

    /// With another name for a module. None: the name is not good, or the module keeps its name.
    pub fn rename(&self, library: String, module: String, to: String) -> Option<Arc<MacroProject>> {
        self.with(|p| p.rename(&library, &module, &to))
    }

    /// The first letter of a text that the macros of this file cannot hold. Empty: all can stay.
    pub fn foreign(&self, text: String) -> String {
        self.inner.foreign(&text).map(String::from).unwrap_or_default()
    }

    /// The first fault in the text of the modules.
    pub fn check(&self) -> Option<MacroFailure> {
        m::check(&self.inner).map(failure)
    }
}

/// What the app does with the macros of a file.
#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq)]
pub enum MacroAnswered {
    /// There is nothing that Voffice could run.
    Nothing,
    Off,
    Allowed,
}

/// Which files may run their macros. It starts empty: all macros are off.
#[derive(uniffi::Object)]
pub struct MacroPolicy {
    inner: Mutex<Policy>,
}

impl MacroPolicy {
    fn with<R>(&self, f: impl FnOnce(&mut Policy) -> R) -> R {
        f(&mut self.inner.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

#[uniffi::export]
impl MacroPolicy {
    /// From the text that the app kept.
    #[uniffi::constructor]
    pub fn new(text: String) -> Arc<Self> {
        Arc::new(Self { inner: Mutex::new(Policy::from_text(&text)) })
    }

    /// What the app keeps for the next time. It holds no name of a file.
    pub fn to_text(&self) -> String {
        self.with(|p| p.to_text())
    }

    pub fn answered(&self, project: Arc<MacroProject>) -> MacroAnswered {
        match self.with(|p| p.answered(&project.inner)) {
            Answered::Nothing => MacroAnswered::Nothing,
            Answered::Off => MacroAnswered::Off,
            Answered::Allowed => MacroAnswered::Allowed,
        }
    }

    /// The person said yes: until the file closes, or for always.
    pub fn allow(&self, project: Arc<MacroProject>, always: bool) {
        self.with(|p| _ = p.allow(&project.inner, always))
    }

    /// The person changed the macros: a yes for the old text holds for the new one.
    pub fn changed(&self, old: Arc<MacroProject>, new: Arc<MacroProject>) {
        self.with(|p| p.changed(&old.inner, &new.inner))
    }

    /// The file closed: a yes for this time ends.
    pub fn closed(&self, project: Arc<MacroProject>) {
        self.with(|p| p.closed(&project.inner))
    }

    /// The person takes the yes for one file back.
    pub fn forget(&self, project: Arc<MacroProject>) {
        self.with(|p| p.forget(&project.inner))
    }

    pub fn forget_all(&self) {
        self.with(Policy::forget_all)
    }

    /// How many files may always run their macros.
    pub fn kept(&self) -> u32 {
        self.with(|p| p.kept() as u32)
    }
}

/// The functions of the macros of a file, for the formulas of its cells: `=Discount(B2, 5)` where a module has "Function Discount".
#[derive(uniffi::Object)]
pub struct MacroFunctions {
    pub(crate) inner: Arc<m::cells::Functions>,
}

/// The functions that formulas can use. None: the file has none, or there is no yes of the person for it.
#[uniffi::export]
pub fn macro_functions(project: Arc<MacroProject>, policy: Arc<MacroPolicy>, file: String) -> Option<Arc<MacroFunctions>> {
    let permit = policy.with(|p| p.permit(&project.inner))?;
    m::cells::Functions::new(&project.inner, &permit, &file).map(|f| Arc::new(MacroFunctions { inner: Arc::new(f) }))
}

#[uniffi::export]
impl BookEngine {
    /// Lets the formulas use the functions of the macros, also those of the sheets that come later. None takes them away.
    pub fn use_functions(&self, functions: Option<Arc<MacroFunctions>>) {
        self.with(|b| b.use_functions(functions.map(|f| f.inner.clone())))
    }
}

#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq)]
pub enum MacroButtons {
    Ok,
    OkCancel,
    AbortRetryIgnore,
    YesNoCancel,
    YesNo,
    RetryCancel,
}

#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq)]
pub enum MacroAnswer {
    Ok,
    Cancel,
    Abort,
    Retry,
    Ignore,
    Yes,
    No,
}

#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq)]
pub enum MacroSign {
    None,
    Stop,
    Question,
    Warning,
    Info,
}

/// What a macro says to the window. It comes on the thread of the macro: the window takes it over to its own.
#[derive(uniffi::Enum, Debug, Clone, PartialEq)]
pub enum MacroTalk {
    /// A message. The macro waits for [`MacroRun::answer`]. `first`: the button that Enter presses, from 0.
    Message { text: String, title: String, buttons: MacroButtons, sign: MacroSign, first: u8 },
    /// A question for a text. The macro waits for [`MacroRun::write`].
    Ask { text: String, title: String, now: String },
    /// A text for the status bar; empty: the usual one again.
    Status { text: String },
    /// A line of Debug.Print.
    Print { text: String },
    /// A dialog of the macro opens. What the person does in it goes to [`MacroRun::event`].
    Open { id: u32, dialog: MacroDialog },
    Change { id: u32, change: MacroDialogChange },
    Close { id: u32 },
}

#[uniffi::export(callback_interface)]
pub trait MacroWindow: Send + Sync {
    fn say(&self, talk: MacroTalk);
}

/// Why a macro stopped. `number` below 0: a limit, or the person stopped it. `line` is a line of the module, from 1; 0: none.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MacroFailure {
    pub number: i32,
    pub text: String,
    pub module: String,
    pub procedure: String,
    pub line: u32,
}

fn failure(f: m::Failure) -> MacroFailure {
    MacroFailure { number: f.number, text: f.text, module: f.module, procedure: f.procedure, line: f.line }
}

/// Which macro starts. `module` empty: the first module that has it. `button`: the name and the words of the button.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MacroStart {
    pub module: String,
    pub name: String,
    pub args: Vec<String>,
    pub button: Vec<String>,
}

/// The selection of a workbook: the sheet, the active cell and the opposite corner.
#[derive(uniffi::Record, Debug, Clone, Copy, PartialEq)]
pub struct MacroCells {
    pub sheet: u32,
    pub row: u32,
    pub col: u32,
    pub row2: u32,
    pub col2: u32,
}

#[derive(uniffi::Record)]
pub struct MacroBookEnd {
    pub failure: Option<MacroFailure>,
    /// The macro asked to save the file.
    pub save: bool,
    /// The sheets after the macro; empty: it changed nothing.
    pub sheets: Vec<Arc<SheetEngine>>,
    pub at: MacroCells,
}

#[derive(uniffi::Record)]
pub struct MacroDocEnd {
    pub failure: Option<MacroFailure>,
    pub save: bool,
    /// The document after the macro. None: it changed nothing.
    pub doc: Option<DocData>,
}

/// One run of a macro: the window has it, hears what the macro says, and gives the answers. When it goes away, the macro stops.
#[derive(uniffi::Object)]
pub struct MacroRun {
    remote: Mutex<Remote>,
    screen: Mutex<Option<Box<dyn m::Screen>>>,
}

impl MacroRun {
    fn far<R>(&self, f: impl FnOnce(&Remote) -> R) -> R {
        f(&self.remote.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn start(&self, work: &mut m::remote::Work, project: &MacroProject, policy: &MacroPolicy, start: &MacroStart, file: &str) -> m::Outcome {
        let refused = |text: &str| m::Outcome { failure: Some(m::Failure { number: 70, text: text.into(), ..Default::default() }), ..Default::default() };
        let Some(permit) = policy.with(|p| p.permit(&project.inner)) else { return refused("The macros of this file are off") };
        let Some(screen) = self.screen.lock().unwrap_or_else(|e| e.into_inner()).take() else { return refused("This run is over") };
        let args: Vec<&str> = start.args.iter().map(String::as_str).collect();
        let pressed = start.button.first().map(|n| (n.as_str(), start.button.get(1).map_or("", String::as_str)));
        work.run(&m::Start { args: &args, pressed, ..m::Start::new(&project.inner, &permit, &start.module, &start.name) }, file, screen)
    }
}

#[uniffi::export]
impl MacroRun {
    #[uniffi::constructor]
    pub fn new(window: Box<dyn MacroWindow>) -> Arc<Self> {
        let (far, screen) = remote(move |t| window.say(talk(t)));
        Arc::new(Self { remote: Mutex::new(far), screen: Mutex::new(Some(screen)) })
    }

    pub fn answer(&self, a: MacroAnswer) {
        let a = match a {
            MacroAnswer::Ok => m::Answer::Ok,
            MacroAnswer::Cancel => m::Answer::Cancel,
            MacroAnswer::Abort => m::Answer::Abort,
            MacroAnswer::Retry => m::Answer::Retry,
            MacroAnswer::Ignore => m::Answer::Ignore,
            MacroAnswer::Yes => m::Answer::Yes,
            MacroAnswer::No => m::Answer::No,
        };
        self.far(|r| r.answer(Reply::Button(a)))
    }

    /// The text that the person wrote. None: Cancel.
    pub fn write(&self, text: Option<String>) {
        self.far(|r| r.answer(Reply::Text(text)))
    }

    pub fn event(&self, e: MacroDialogEvent) {
        let to = e.control.map(|c| c as usize);
        let e = match (e.act, e.given) {
            (MacroAct::Change, Some(MacroGiven::Text { before, now })) => dl::Event::text(e.dialog, to.unwrap_or_default(), &before, &now),
            (MacroAct::Change, Some(g)) => dl::Event::change(
                e.dialog,
                to.unwrap_or_default(),
                match g {
                    MacroGiven::On { on } => dl::Given::On(on),
                    MacroGiven::Picked { rows } => dl::Given::Picked(rows.into_iter().map(|r| r as usize).collect()),
                    MacroGiven::Number { now } => dl::Given::Number(now),
                    MacroGiven::Text { now, .. } => dl::Given::Text(now),
                },
            ),
            (a, _) => dl::Event::new(
                e.dialog,
                to,
                match a {
                    MacroAct::Click => dl::Act::Click,
                    MacroAct::Double => dl::Act::Double,
                    MacroAct::Change => dl::Act::Change,
                    MacroAct::Enter => dl::Act::Enter,
                    MacroAct::Leave => dl::Act::Leave,
                    MacroAct::Up => dl::Act::Up,
                    MacroAct::Down => dl::Act::Down,
                    MacroAct::Close => dl::Act::Close,
                },
            ),
        };
        self.far(|r| r.event(e))
    }

    /// The person stops the macro. An open question counts as Cancel.
    pub fn stop(&self) {
        self.far(Remote::stop)
    }

    /// Runs a macro on copies of the sheets of a workbook, and comes back when it is done. Not on the thread of the window.
    pub fn on_book(&self, project: Arc<MacroProject>, policy: Arc<MacroPolicy>, start: MacroStart, file: String, sheets: Vec<Arc<SheetEngine>>, at: MacroCells) -> MacroBookEnd {
        let mut book = documents_core::Book::new(false);
        book.sheets = sheets.iter().map(|s| s.with(|s| s.clone())).collect();
        if let Some(names) = book.sheets.first().map(|s| s.names.to_vec()) {
            book.set_names(names);
        }
        let current = (at.sheet as usize).min(book.sheets.len().saturating_sub(1));
        let mut ed = SheetEdit::new(Workbook { book, current, fonts: Default::default(), form: None });
        (ed.active, ed.corner) = ((at.row, at.col), (at.row2, at.col2));
        let mut work = m::remote::Work::Sheet(Box::new(ed));
        let out = self.start(&mut work, &project, &policy, &start, &file);
        let m::remote::Work::Sheet(ed) = work else { unreachable!("a workbook went in") };
        let changed = ed.can_undo();
        let at = MacroCells { sheet: ed.wb.current as u32, row: ed.active.0, col: ed.active.1, row2: ed.corner.0, col2: ed.corner.1 };
        let sheets = if changed { ed.wb.book.sheets.into_iter().map(|s| Arc::new(SheetEngine::of(s))).collect() } else { Vec::new() };
        MacroBookEnd { failure: out.failure.map(failure), save: out.save, sheets, at }
    }

    /// Runs a macro on a copy of a document. The caret is at its start.
    pub fn on_doc(&self, project: Arc<MacroProject>, policy: Arc<MacroPolicy>, start: MacroStart, file: String, doc: DocData) -> MacroDocEnd {
        let mut work = m::remote::Work::Word(Box::new(WordEdit::new(doc_whole(doc))));
        let out = self.start(&mut work, &project, &policy, &start, &file);
        let m::remote::Work::Word(ed) = work else { unreachable!("a document went in") };
        let doc = ed.can_undo().then(|| doc_out_kept(ed.doc));
        MacroDocEnd { failure: out.failure.map(failure), save: out.save, doc }
    }
}

fn talk(t: Talk) -> MacroTalk {
    match t {
        Talk::Message(x) => MacroTalk::Message {
            text: x.text,
            title: x.title,
            buttons: match x.buttons {
                m::Buttons::Ok => MacroButtons::Ok,
                m::Buttons::OkCancel => MacroButtons::OkCancel,
                m::Buttons::AbortRetryIgnore => MacroButtons::AbortRetryIgnore,
                m::Buttons::YesNoCancel => MacroButtons::YesNoCancel,
                m::Buttons::YesNo => MacroButtons::YesNo,
                m::Buttons::RetryCancel => MacroButtons::RetryCancel,
            },
            sign: match x.sign {
                m::Sign::None => MacroSign::None,
                m::Sign::Stop => MacroSign::Stop,
                m::Sign::Question => MacroSign::Question,
                m::Sign::Warning => MacroSign::Warning,
                m::Sign::Info => MacroSign::Info,
            },
            first: x.first,
        },
        Talk::Ask { text, title, now } => MacroTalk::Ask { text, title, now },
        Talk::Status(text) => MacroTalk::Status { text },
        Talk::Print(text) => MacroTalk::Print { text },
        Talk::Open(id, d) => MacroTalk::Open { id, dialog: dialog_out(*d) },
        Talk::Change(id, c) => {
            let basic = !c.dialog.library.is_empty();
            let controls = c.controls.into_iter().map(|(at, c)| MacroControlAt { at: at as u32, control: control_out(c, basic) }).collect();
            MacroTalk::Change { id, change: MacroDialogChange { dialog: dialog_out(c.dialog), controls, focus: c.focus.map(|f| f as u32) } }
        }
        Talk::Close(id) => MacroTalk::Close { id },
    }
}

// -------------------------------------------------------------------- dialogs

#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq)]
pub enum MacroControlKind {
    Label,
    Text,
    Button,
    Check,
    Radio,
    Toggle,
    List,
    Combo,
    Frame,
    /// A page of a control with tabs: the parent is the control, the text is the title.
    Page,
    Tabs,
    Picture,
    Spin,
    Scroll,
    Progress,
    Line,
}

/// A control of a dialog. Places are in 1/100 mm, from the corner of its parent.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MacroControl {
    pub name: String,
    pub kind: MacroControlKind,
    /// The frame or the page that holds it, by its place in the list.
    pub parent: Option<u32>,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub text: String,
    pub value: String,
    /// Whether a box or a button is on; None: between the two.
    pub on: Option<bool>,
    pub three: bool,
    pub items: Vec<Vec<String>>,
    pub picked: Vec<u32>,
    pub columns: u32,
    pub enabled: bool,
    pub visible: bool,
    pub locked: bool,
    pub lines: bool,
    pub password: bool,
    pub many: bool,
    pub typed: bool,
    pub limit: u32,
    pub min: i32,
    pub max: i32,
    pub now: i32,
    pub step: i32,
    pub big_step: i32,
    pub upright: bool,
    pub group: String,
    pub tip: String,
    /// Enter presses this button, Escape presses that one.
    pub default: bool,
    pub cancel: bool,
    pub bold: bool,
    pub italic: bool,
    /// In points; 0: the usual size.
    pub size: f32,
    pub align: u8,
    /// RGB; none: the usual colour.
    pub ink: Option<i32>,
    pub fill: Option<i32>,
    pub picture: Vec<u8>,
    /// The step of the dialog that shows it; 0: all.
    pub page: i32,
    pub order: i32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MacroDialog {
    pub name: String,
    pub title: String,
    pub w: i32,
    pub h: i32,
    pub fill: Option<i32>,
    pub controls: Vec<MacroControl>,
    /// The step that shows now; 0: all.
    pub page: i32,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MacroControlAt {
    /// The place in the list; one after the last is new.
    pub at: u32,
    pub control: MacroControl,
}

#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MacroDialogChange {
    /// The dialog without its controls.
    pub dialog: MacroDialog,
    pub controls: Vec<MacroControlAt>,
    pub focus: Option<u32>,
}

#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq)]
pub enum MacroAct {
    Click,
    Double,
    Change,
    Enter,
    Leave,
    Up,
    Down,
    /// The close button of the dialog itself. The dialog closes only when the macro lets it.
    Close,
}

#[derive(uniffi::Enum, Debug, Clone, PartialEq)]
pub enum MacroGiven {
    Text { before: String, now: String },
    On { on: Option<bool> },
    Picked { rows: Vec<u32> },
    Number { now: i32 },
}

/// What the person did in a dialog. `control` none: the dialog itself.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MacroDialogEvent {
    pub dialog: u32,
    pub control: Option<u32>,
    pub act: MacroAct,
    pub given: Option<MacroGiven>,
}

fn dialog_out(d: dl::Dialog) -> MacroDialog {
    let basic = !d.library.is_empty();
    MacroDialog { name: d.name, title: d.title, w: d.w, h: d.h, fill: d.fill.map(|c| c as i32), controls: d.controls.into_iter().map(|c| control_out(c, basic)).collect(), page: d.page }
}

/// A control of a dialog, or a group of some, on a narrow screen (see `flow` in the core).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct MacroPiece {
    /// The piece that holds this one, by its place in the list.
    pub parent: Option<u32>,
    /// A group whose pieces stand side by side.
    pub across: bool,
    /// The left side and the width, as parts of the width of what holds it.
    pub from: f32,
    pub share: f32,
    pub control: Option<u32>,
}

/// The controls of a dialog that show now, in lines and columns.
#[uniffi::export]
pub fn macro_flow(dialog: MacroDialog) -> Vec<MacroPiece> {
    let back = |c: MacroControl| dl::Control {
        kind: kind_in(c.kind),
        parent: c.parent.map(|p| p as usize),
        x: c.x,
        y: c.y,
        w: c.w,
        h: c.h,
        visible: c.visible,
        now: c.now,
        page: c.page,
        ..dl::Control::new(&c.name, dl::Kind::Label)
    };
    let d = dl::Dialog { w: dialog.w, h: dialog.h, page: dialog.page, controls: dialog.controls.into_iter().map(back).collect(), ..Default::default() };
    let n = |v: Option<usize>| v.map(|v| v as u32);
    m::flow::flow(&d).into_iter().map(|p| MacroPiece { parent: n(p.parent), across: p.across, from: p.from, share: p.share, control: n(p.control) }).collect()
}

fn kind_in(k: MacroControlKind) -> dl::Kind {
    match k {
        MacroControlKind::Label => dl::Kind::Label,
        MacroControlKind::Text => dl::Kind::Text,
        MacroControlKind::Button => dl::Kind::Button,
        MacroControlKind::Check => dl::Kind::Check,
        MacroControlKind::Radio => dl::Kind::Radio,
        MacroControlKind::Toggle => dl::Kind::Toggle,
        MacroControlKind::List => dl::Kind::List,
        MacroControlKind::Combo => dl::Kind::Combo,
        MacroControlKind::Frame => dl::Kind::Frame,
        MacroControlKind::Page => dl::Kind::Page,
        MacroControlKind::Tabs => dl::Kind::Tabs,
        MacroControlKind::Picture => dl::Kind::Picture,
        MacroControlKind::Spin => dl::Kind::Spin,
        MacroControlKind::Scroll => dl::Kind::Scroll,
        MacroControlKind::Progress => dl::Kind::Progress,
        MacroControlKind::Line => dl::Kind::Line,
    }
}

/// In a dialog of LibreOffice (`basic`) "~" stands before the letter that opens a control with Alt.
fn control_out(c: dl::Control, basic: bool) -> MacroControl {
    let words = |t: String| if basic && matches!(c.kind, dl::Kind::Button | dl::Kind::Toggle | dl::Kind::Check | dl::Kind::Radio | dl::Kind::Label) { t.replacen('~', "", 1) } else { t };
    let kind = match c.kind {
        dl::Kind::Label => MacroControlKind::Label,
        dl::Kind::Text => MacroControlKind::Text,
        dl::Kind::Button => MacroControlKind::Button,
        dl::Kind::Check => MacroControlKind::Check,
        dl::Kind::Radio => MacroControlKind::Radio,
        dl::Kind::Toggle => MacroControlKind::Toggle,
        dl::Kind::List => MacroControlKind::List,
        dl::Kind::Combo => MacroControlKind::Combo,
        dl::Kind::Frame => MacroControlKind::Frame,
        dl::Kind::Page => MacroControlKind::Page,
        dl::Kind::Tabs => MacroControlKind::Tabs,
        dl::Kind::Picture => MacroControlKind::Picture,
        dl::Kind::Spin => MacroControlKind::Spin,
        dl::Kind::Scroll => MacroControlKind::Scroll,
        dl::Kind::Progress => MacroControlKind::Progress,
        dl::Kind::Line => MacroControlKind::Line,
    };
    MacroControl {
        // A name that starts with this letter is one of the core's own, for a control that the file gave no name.
        name: c.name,
        kind,
        parent: c.parent.map(|p| p as u32),
        x: c.x,
        y: c.y,
        w: c.w,
        h: c.h,
        text: words(c.text),
        value: c.value,
        on: c.on,
        three: c.three,
        items: c.items,
        picked: c.picked.into_iter().map(|p| p as u32).collect(),
        columns: c.columns as u32,
        enabled: c.enabled,
        visible: c.visible,
        locked: c.locked,
        lines: c.lines,
        password: c.password,
        many: c.many,
        typed: c.typed,
        limit: u32::try_from(c.limit).unwrap_or(0),
        min: c.min,
        max: c.max,
        now: c.now,
        step: c.step,
        big_step: c.big_step,
        upright: c.upright,
        group: c.group,
        tip: c.tip,
        default: c.default,
        cancel: c.cancel,
        bold: c.bold,
        italic: c.italic,
        size: c.size as f32 / 20.0,
        align: c.align,
        ink: c.ink.map(|c| c as i32),
        fill: c.fill.map(|c| c as i32),
        picture: c.picture,
        page: c.page,
        order: c.order,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver, Sender};

    struct Window(Mutex<Sender<MacroTalk>>);

    impl MacroWindow for Window {
        fn say(&self, talk: MacroTalk) {
            let _ = self.0.lock().unwrap().send(talk);
        }
    }

    fn window() -> (Arc<MacroRun>, Receiver<MacroTalk>) {
        let (to, from) = channel();
        (MacroRun::new(Box::new(Window(Mutex::new(to)))), from)
    }

    fn project(text: &str) -> Arc<MacroProject> {
        let p = m::Project { name: "VBAProject".into(), modules: vec![m::Module { name: "Module1".into(), text: text.into(), ..Default::default() }], ..Default::default() };
        Arc::new(MacroProject { inner: p })
    }

    fn start(name: &str) -> MacroStart {
        MacroStart { module: String::new(), name: name.into(), args: vec![], button: vec![] }
    }

    const AT: MacroCells = MacroCells { sheet: 0, row: 1, col: 1, row2: 2, col2: 1 };

    fn sheets() -> Vec<Arc<SheetEngine>> {
        ["Data", "Other"]
            .map(|n| {
                let s = SheetEngine::new();
                s.set_name(n.into());
                s
            })
            .to_vec()
    }

    #[test]
    fn nothing_runs_without_a_yes() {
        let p = project("Sub Main()\n  Range(\"A1\").Value = 1\nEnd Sub\n");
        let y = MacroPolicy::new(String::new());
        assert_eq!(y.answered(p.clone()), MacroAnswered::Off);
        let (run, _) = window();
        let out = run.on_book(p.clone(), y.clone(), start("Main"), "a.xlsm".into(), sheets(), AT);
        assert!(out.failure.is_some() && out.sheets.is_empty());
        y.allow(p.clone(), false);
        assert_eq!((y.answered(p.clone()), y.kept()), (MacroAnswered::Allowed, 0));
        let (run, _) = window();
        let out = run.on_book(p.clone(), y.clone(), start("Main"), "a.xlsm".into(), sheets(), AT);
        assert_eq!(out.failure, None);
        assert_eq!(out.sheets[0].raw(0, 0), "1");
        // The yes ends with the file, and one for always is in the text that the app keeps.
        y.closed(p.clone());
        assert_eq!(y.answered(p.clone()), MacroAnswered::Off);
        y.allow(p.clone(), true);
        assert_eq!(MacroPolicy::new(y.to_text()).answered(p.clone()), MacroAnswered::Allowed);
        // Another letter in the text: a new question.
        let q = p.change(String::new(), "Module1".into(), "Sub Main()\n  Range(\"A1\").Value = 2\nEnd Sub\n".into()).unwrap();
        assert_eq!(y.answered(q.clone()), MacroAnswered::Off);
        y.changed(p, q.clone());
        assert_eq!(y.answered(q), MacroAnswered::Allowed, "the person wrote it in Voffice");
        y.forget_all();
        assert_eq!(y.to_text(), "");
    }

    #[test]
    fn a_macro_works_on_the_selection_and_on_all_sheets() {
        let p = project("Sub Main()\n  Selection.Value = \"x\"\n  Sheets(\"Other\").Range(\"B2\").Formula = \"=Data!B2&\"\"y\"\"\"\n  Sheets.Add(After:=Sheets(2)).Name = \"New\"\n  Range(\"C5\").Select\nEnd Sub\n");
        let y = MacroPolicy::new(String::new());
        y.allow(p.clone(), false);
        let out = window().0.on_book(p, y, start("main"), "a.xlsm".into(), sheets(), AT);
        assert_eq!(out.failure, None);
        let names: Vec<String> = out.sheets.iter().map(|s| s.name()).collect();
        assert_eq!(names, ["Data", "Other", "New"]);
        assert_eq!((out.sheets[0].raw(1, 1), out.sheets[0].raw(2, 1), out.sheets[1].raw(1, 1)), ("x".into(), "x".into(), "=Data!B2&\"y\"".into()));
        assert_eq!((out.at.sheet, out.at.row, out.at.col), (2, 4, 2));
    }

    #[test]
    fn a_macro_asks_and_waits() {
        let p = project("Sub Main()\n  If MsgBox(\"Go on?\", vbYesNo + vbQuestion + vbDefaultButton2, \"Ask\") = vbYes Then Range(\"A1\").Value = InputBox(\"Name\", , \"Ann\")\n  Debug.Print \"done\"\nEnd Sub\n");
        let y = MacroPolicy::new(String::new());
        y.allow(p.clone(), false);
        let (run, talk) = window();
        let (r, q, z) = (run.clone(), p.clone(), y.clone());
        let t = std::thread::spawn(move || r.on_book(q, z, start("Main"), "a.xlsm".into(), sheets(), AT));
        assert_eq!(talk.recv().unwrap(), MacroTalk::Message { text: "Go on?".into(), title: "Ask".into(), buttons: MacroButtons::YesNo, sign: MacroSign::Question, first: 1 });
        run.answer(MacroAnswer::Yes);
        assert!(matches!(talk.recv().unwrap(), MacroTalk::Ask { text, now, .. } if text == "Name" && now == "Ann"));
        run.write(Some("Eve".into()));
        assert_eq!(talk.recv().unwrap(), MacroTalk::Print { text: "done".into() });
        assert_eq!(t.join().unwrap().sheets[0].raw(0, 0), "Eve");
        // A run is for one time, and the person can stop a macro that waits.
        let out = run.on_book(p.clone(), y.clone(), start("Main"), "a.xlsm".into(), sheets(), AT);
        assert!(out.failure.is_some());
        let p = project("Sub Main()\n  Do\n    MsgBox \"Again\"\n  Loop\nEnd Sub\n");
        y.allow(p.clone(), false);
        let (run, talk) = window();
        let r = run.clone();
        let t = std::thread::spawn(move || r.on_book(p, y, start("Main"), "a.xlsm".into(), sheets(), AT));
        talk.recv().unwrap();
        run.stop();
        assert!(t.join().unwrap().failure.is_some_and(|f| f.number < 0));
    }

    #[test]
    fn a_macro_changes_a_document() {
        let p = project("Sub Main()\n  ActiveDocument.Paragraphs(1).Range.Font.Bold = True\n  ActiveDocument.Content.InsertAfter \" end\"\nEnd Sub\nSub Look()\n  Dim n: n = ActiveDocument.Paragraphs.Count\nEnd Sub\n");
        let y = MacroPolicy::new(String::new());
        y.allow(p.clone(), false);
        let doc = || crate::doc::read_rtf(b"{\\rtf1 One\\par Two}".to_vec()).unwrap();
        let out = window().0.on_doc(p.clone(), y.clone(), start("Main"), "a.docm".into(), doc());
        assert_eq!(out.failure, None);
        let d = out.doc.unwrap();
        assert!(d.paras[0].runs[0].b && d.paras[0].runs[0].text == "One");
        assert_eq!(d.paras[1].runs.iter().map(|r| r.text.as_str()).collect::<String>(), "Two end");
        assert!(window().0.on_doc(p, y, start("Look"), "a.docm".into(), doc()).doc.is_none(), "a macro that only reads changes nothing");
    }

    #[test]
    fn a_dialog_goes_to_the_window_and_back() {
        let c = |n: &str, k, y| dl::Control { x: 100, y, w: 800, h: 300, text: format!("~{n}"), ..dl::Control::new(n, k) };
        let form = |library: &str| dl::Dialog { name: "Form1".into(), library: library.into(), title: "T".into(), w: 1000, h: 2000, controls: vec![c("Ok", dl::Kind::Button, 900), c("Name", dl::Kind::Text, 100)], ..Default::default() };
        assert_eq!((dialog_out(form("Standard")).controls[0].text.as_str(), dialog_out(form("")).controls[0].text.as_str()), ("Ok", "~Ok"));
        // The field is over the button, though the file names it last.
        let l = macro_flow(dialog_out(form("")));
        assert_eq!(l.iter().map(|p| p.control).collect::<Vec<_>>(), [Some(1), Some(0)]);
        let mut p = m::Project { name: "VBAProject".into(), ..Default::default() };
        p.modules = vec![
            m::Module { name: "Module1".into(), text: "Sub Main()\n  Form1.Show\nEnd Sub\n".into(), ..Default::default() },
            m::Module { name: "Form1".into(), kind: m::ModuleKind::Form, text: "Private Sub Ok_Click()\n  Range(\"A1\").Value = Name.Text\n  Unload Me\nEnd Sub\n".into(), ..Default::default() },
        ];
        p.dialogs = vec![form("")];
        let p = Arc::new(MacroProject { inner: p });
        let y = MacroPolicy::new(String::new());
        y.allow(p.clone(), false);
        let (run, talk) = window();
        let r = run.clone();
        let t = std::thread::spawn(move || r.on_book(p, y, start("Main"), "a.xlsm".into(), sheets(), AT));
        let id = match talk.recv().unwrap() {
            MacroTalk::Open { id, dialog } if dialog.controls.len() == 2 => id,
            x => panic!("{x:?}"),
        };
        run.event(MacroDialogEvent { dialog: id, control: Some(1), act: MacroAct::Change, given: Some(MacroGiven::Text { before: String::new(), now: "Eve".into() }) });
        run.event(MacroDialogEvent { dialog: id, control: Some(0), act: MacroAct::Click, given: None });
        assert!(matches!(talk.recv().unwrap(), MacroTalk::Close { .. }));
        let out = t.join().unwrap();
        assert_eq!((out.failure, out.sheets[0].raw(0, 0)), (None, "Eve".into()));
    }

    #[test]
    fn a_button_finds_its_macro() {
        let p = project("Sub Main(a)\nEnd Sub\n");
        let press = |kind, text: &str| MacroPress { kind, text: text.into(), module: "Sheet1".into(), name: "Button 1".into(), words: "Go".into() };
        let at = |k, t: &str| p.find(press(k, t));
        assert_eq!(at(MacroPressKind::Named, "'Main \"x\"'"), MacroFound::Start { start: MacroStart { module: "Module1".into(), name: "Main".into(), args: vec!["x".into()], button: vec!["Button 1".into(), "Go".into()] } });
        assert_eq!(at(MacroPressKind::Named, "[0]!Gone"), MacroFound::Unknown { name: "Gone".into() });
        assert_eq!(at(MacroPressKind::Named, "[1]!Main"), MacroFound::Elsewhere);
        assert_eq!(at(MacroPressKind::Control, "CommandButton1"), MacroFound::Nothing);
    }

    #[test]
    fn changed_macros_go_into_the_saved_file() {
        for (name, new) in [("a.ods", "ods"), ("a.xlsm", "xlsx")] {
            let saved = if name == "a.ods" { crate::write_ods(sheets()) } else { crate::write_xlsx(sheets()) }.unwrap();
            let p = no_macros(new.into()).unwrap().add().unwrap();
            let p = p.change(p.modules()[0].library.clone(), p.modules()[0].name.clone(), "Sub Main\nEnd Sub\n".into()).unwrap();
            assert!(can_hold_macros(name.into(), p.clone()) && !can_hold_macros("a.xlsx".into(), p.clone()));
            let out = save_macros(name.into(), vec![], saved.clone(), p.clone());
            assert_eq!(out.refusal, None);
            let again = read_macros(out.bytes.unwrap()).unwrap();
            assert_eq!(again.list().iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Main"], "{name}");
            assert_eq!(save_macros("a.csv".into(), vec![], saved, p), MacroSaved { bytes: None, refusal: None });
        }
        assert_eq!((macro_format("docx".into()).as_deref(), macro_format("png".into())), (Some("docm"), None));
    }

    #[test]
    fn formulas_use_the_functions_after_a_yes() {
        let p = project("Function Twice(x)\n  Twice = x * 2\nEnd Function\n");
        let y = MacroPolicy::new(String::new());
        assert!(macro_functions(p.clone(), y.clone(), "a.xlsm".into()).is_none());
        y.allow(p.clone(), false);
        let f = macro_functions(p, y.clone(), "a.xlsm".into()).unwrap();
        let s = SheetEngine::new();
        s.load(vec![crate::CellEntry { row: 0, col: 0, raw: "21".into() }, crate::CellEntry { row: 0, col: 1, raw: "=Twice(A1)".into() }]);
        let b = crate::BookEngine::new(false);
        b.reset(vec!["A".into()]);
        b.put_sheet(0, s.clone());
        for (f, want) in [(Some(f), "42"), (None, "#NAME?")] {
            b.use_functions(f);
            assert_eq!(b.shown(0, 0, 1), want);
            // A sheet that comes again has them too.
            b.put_sheet(0, s.clone());
            assert_eq!(b.shown(0, 0, 1), want);
            b.reset(vec!["A".into()]);
            b.put_sheet(0, s.clone());
            assert_eq!(b.shown(0, 0, 1), want);
        }
        let none = project("Sub Main()\nEnd Sub\n");
        y.allow(none.clone(), false);
        assert!(macro_functions(none, y, "a.xlsm".into()).is_none());
    }

    #[test]
    fn the_list_and_the_text() {
        let p = project("Attribute VB_Name = \"Module1\"\nSub First()\n  Shell \"x\"\nEnd Sub\nPrivate Sub Own()\nEnd Sub\nSub Fault()\n  Dim a(2)\n  a(9) = 1\nEnd Sub\n");
        assert_eq!(p.list().iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["First", "Fault"]);
        assert!(p.modules()[0].text.starts_with("Sub First()"));
        assert_eq!(p.wants(), [MacroWant::Programs]);
        let y = MacroPolicy::new(String::new());
        y.allow(p.clone(), false);
        let f = window().0.on_book(p.clone(), y, start("Fault"), "a.xlsm".into(), sheets(), AT).failure.unwrap();
        assert_eq!((f.number, f.module.as_str(), p.shown_line(f.module.clone(), f.line)), (9, "Module1", 8));
        let q = p.add().unwrap();
        assert_eq!(q.modules().len(), 2);
        assert_eq!(q.remove(String::new(), q.modules()[1].name.clone()).unwrap().modules().len(), 1);
        assert!(q.rename(String::new(), "Module1".into(), "1 bad".into()).is_none());
    }
}
