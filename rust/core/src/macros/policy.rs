//! Who may start the macros of a file. A file never starts its macros by itself, and Voffice runs none before the person
//! said yes for that file.
//!
//! The yes belongs to the text of the macros: when one letter of it changes, Voffice asks again.

use super::lexer::{self, Token};
use super::{Language, Project};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt::Write;

/// The yes of the person for the macros of one file. Only a [`Policy`] makes one, and a macro does not run without it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permit(String);

impl Permit {
    pub(super) fn covers(&self, p: &Project) -> bool {
        self.0 == mark(p)
    }
}

/// What the app does with the macros of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answered {
    /// The file has no macros that Voffice could run.
    Nothing,
    /// The macros are off. The person can look at them, and gets the question when a macro is to start.
    Off,
    /// The person said yes, until the file closes or for always.
    Allowed,
}

/// What the person allowed. It starts empty: all macros are off.
#[derive(Clone, Debug, Default)]
pub struct Policy {
    always: BTreeSet<String>,
    now: BTreeSet<String>,
}

/// The most files that a policy keeps.
const MOST: usize = 2_000;

impl Policy {
    /// Reads the files that are allowed for always, as `to_text` wrote them. Lines that are nothing of this are left out.
    pub fn from_text(text: &str) -> Policy {
        let good = |l: &&str| l.len() == 64 && l.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        Policy { always: text.lines().map(str::trim).filter(good).take(MOST).map(str::to_string).collect(), now: BTreeSet::new() }
    }

    /// What the app keeps for the next time. It holds no name of a file.
    pub fn to_text(&self) -> String {
        self.always.iter().fold(String::new(), |s, l| s + l + "\n")
    }

    pub fn answered(&self, p: &Project) -> Answered {
        if p.modules.is_empty() {
            Answered::Nothing
        } else if self.permit(p).is_some() {
            Answered::Allowed
        } else {
            Answered::Off
        }
    }

    /// The yes for these macros, when the person gave it.
    pub fn permit(&self, p: &Project) -> Option<Permit> {
        let m = mark(p);
        (self.always.contains(&m) || self.now.contains(&m)).then_some(Permit(m))
    }

    /// The person said yes: for as long as the file is open, or for always.
    pub fn allow(&mut self, p: &Project, always: bool) -> Permit {
        let m = mark(p);
        if always && self.always.len() < MOST {
            self.always.insert(m.clone());
        } else {
            self.now.insert(m.clone());
        }
        Permit(m)
    }

    /// The person changed the macros in Voffice, from `old` to `new`: a yes for the old text holds for the new one. A person who
    /// wrote the first macro of a file needs no question about it.
    pub fn changed(&mut self, old: &Project, new: &Project) {
        let own = old.modules.is_empty() && old.others.is_empty() && !old.damaged && !old.locked;
        if own || self.permit(old).is_some() {
            let always = self.always.contains(&mark(old));
            self.allow(new, always);
        }
    }

    /// The file closed: a yes for this time ends.
    pub fn closed(&mut self, p: &Project) {
        self.now.remove(&mark(p));
    }

    /// The person takes the yes back.
    pub fn forget(&mut self, p: &Project) {
        let m = mark(p);
        self.now.remove(&m);
        self.always.remove(&m);
    }

    pub fn forget_all(&mut self) {
        *self = Policy::default();
    }

    /// How many files are allowed for always.
    pub fn kept(&self) -> usize {
        self.always.len()
    }
}

/// A number for the text of all macros together.
fn mark(p: &Project) -> String {
    let mut h = Sha256::new();
    let mut put = |t: &str| {
        // The length keeps two texts apart that are cut at another place.
        h.update((t.len() as u64).to_le_bytes());
        h.update(t.as_bytes());
    };
    put(if p.language == Language::Vba { "vba" } else { "basic" });
    for m in &p.modules {
        put(&m.library);
        put(&m.name);
        put(&format!("{:?}", m.kind));
        put(&m.text);
    }
    // What a button of a dialog starts is a part of the program.
    for d in &p.dialogs {
        put(&d.library);
        put(&d.name);
        for (name, e) in d.controls.iter().map(|c| (&c.name, &c.events)).chain([(&d.name, &d.events)]).filter(|c| !c.1.is_empty()) {
            put(name);
            e.iter().for_each(|(k, v)| {
                put(k);
                put(v);
            });
        }
    }
    h.finalize().iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Something outside the document that a macro asks for. Voffice stops all of it. The question for the person shows the list,
/// because a macro that wants such things is often a harmful one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Want {
    /// It wants to start when the file opens or closes.
    Start,
    /// It reads, writes or deletes files.
    Files,
    /// It starts other programs or uses their objects.
    Programs,
    /// It calls functions of the system.
    System,
    /// It connects to other computers.
    Network,
    /// It reads settings of the computer or of the account.
    Settings,
    /// It presses keys for the person.
    Keys,
    /// It changes the text of macros.
    Macros,
    /// Its text hides what it does.
    Hidden,
}

const STARTS: [&str; 24] = [
    "autoopen", "auto_open", "autoexec", "autonew", "autoclose", "auto_close", "autoexit", "auto_activate", "auto_deactivate", "document_open", "document_new", "document_close", "workbook_open", "workbook_activate", "workbook_beforeclose",
    "workbook_beforesave", "workbook_deactivate", "presentation_open", "onslideshowpagechange", "slideshowbegin", "worksheet_activate", "onload", "onunload", "document_beforeclose",
];

/// Words of the program.
const WORDS: [(&str, Want); 41] = [
    ("open", Want::Files),
    ("kill", Want::Files),
    ("filecopy", Want::Files),
    ("mkdir", Want::Files),
    ("rmdir", Want::Files),
    ("chdir", Want::Files),
    ("dir", Want::Files),
    ("setattr", Want::Files),
    ("filesystemobject", Want::Files),
    ("savetofile", Want::Files),
    ("createtextfile", Want::Files),
    ("opentextfile", Want::Files),
    ("deletefile", Want::Files),
    ("storetourl", Want::Files),
    ("storeasurl", Want::Files),
    ("shell", Want::Programs),
    ("shellexecute", Want::Programs),
    ("createobject", Want::Programs),
    ("getobject", Want::Programs),
    ("declare", Want::System),
    ("virtualalloc", Want::System),
    ("rtlmovememory", Want::System),
    ("createthread", Want::System),
    ("urldownloadtofilea", Want::Network),
    ("urldownloadtofile", Want::Network),
    ("followhyperlink", Want::Network),
    ("loadcomponentfromurl", Want::Network),
    ("environ", Want::Settings),
    ("getsetting", Want::Settings),
    ("savesetting", Want::Settings),
    ("deletesetting", Want::Settings),
    ("regread", Want::Settings),
    ("regwrite", Want::Settings),
    ("sendkeys", Want::Keys),
    ("vbproject", Want::Macros),
    ("vbcomponents", Want::Macros),
    ("codemodule", Want::Macros),
    ("insertlines", Want::Macros),
    ("executeexcel4macro", Want::Macros),
    ("strreverse", Want::Hidden),
    ("frombase64string", Want::Hidden),
];

/// What a text in the program can hold.
const TEXTS: [(&str, Want); 18] = [
    ("scripting.filesystemobject", Want::Files),
    ("adodb.stream", Want::Files),
    ("com.sun.star.ucb.simplefileaccess", Want::Files),
    ("wscript.", Want::Programs),
    ("shell.application", Want::Programs),
    (".application", Want::Programs),
    ("systemshellexecute", Want::Programs),
    ("powershell", Want::Programs),
    ("cmd.exe", Want::Programs),
    ("cmd /c", Want::Programs),
    ("mshta", Want::Programs),
    ("winmgmts:", Want::Programs),
    ("xmlhttp", Want::Network),
    ("winhttp", Want::Network),
    ("adodb.connection", Want::Network),
    ("http://", Want::Network),
    ("https://", Want::Network),
    ("hkey_", Want::Settings),
];

/// What the macros of a file ask for, from their text only.
pub fn wants(p: &Project) -> Vec<Want> {
    let mut out = BTreeSet::new();
    if p.damaged {
        out.insert(Want::Hidden);
    }
    for m in &p.modules {
        // Words of the program, and texts in it: a name such as "WScript.Shell" stands in a text.
        let words: Vec<(String, bool)> = match lexer::lex(&m.text) {
            Ok(l) => l
                .tokens
                .iter()
                .filter_map(|t| match t {
                    Token::Word(w, _) => Some((w.to_lowercase(), false)),
                    Token::Text(w) => Some((w.to_lowercase(), true)),
                    _ => None,
                })
                .collect(),
            // What cannot be read as a program can still be looked at word by word.
            Err(_) => m.text.split(|c: char| !c.is_alphanumeric() && c != '_').map(|w| (w.to_lowercase(), false)).collect(),
        };
        let mut letters = 0;
        for (i, (w, text)) in words.iter().enumerate() {
            if *text {
                out.extend(TEXTS.iter().filter(|(k, _)| w.contains(k)).map(|x| x.1));
                continue;
            }
            // A procedure of the person can have such a name.
            if i > 0 && matches!(words[i - 1].0.as_str(), "sub" | "function" | "property" | "dim" | "end" | "exit") {
                if STARTS.contains(&w.as_str()) {
                    out.insert(Want::Start);
                }
                continue;
            }
            out.extend(WORDS.iter().find(|(k, _)| k == w).map(|x| x.1));
            letters += usize::from(matches!(w.as_str(), "chr" | "chrw" | "chrb"));
        }
        // A program that writes its texts letter by letter hides them.
        if letters > 40 {
            out.insert(Want::Hidden);
        }
    }
    out.into_iter().collect()
}
