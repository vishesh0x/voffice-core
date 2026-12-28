//! What a person does with the macros of a file: write, change, name and delete modules. Nothing here runs or saves them.

use super::{Language, Module, ModuleKind, Project};

/// The most letters of the name of a module.
const LONGEST: usize = 31;

fn is_hidden(line: &str) -> bool {
    line.get(..10).is_some_and(|s| s.eq_ignore_ascii_case("Attribute "))
}

/// The text of a module for the eye: without the lines that Office keeps for itself ("Attribute VB_Name = ...").
pub fn shown(p: &Project, m: &Module) -> String {
    if p.language == Language::Basic {
        return m.text.clone();
    }
    let mut out: String = m.text.lines().filter(|l| !is_hidden(l)).fold(String::new(), |s, l| s + l + "\n");
    if !m.text.ends_with('\n') {
        out.pop();
    }
    out
}

/// The line of the text for the eye that stands for a line of the module. Both start at 1.
pub fn shown_line(p: &Project, m: &Module, line: u32) -> u32 {
    if p.language == Language::Basic {
        return line;
    }
    let hidden = m.text.lines().take(line as usize).filter(|l| is_hidden(l)).count() as u32;
    line.saturating_sub(hidden).max(1)
}

/// The name of the procedure or variable that a line of the program makes.
fn made(line: &str) -> Option<String> {
    let low = line.trim_start().to_lowercase();
    let mut words = low.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty());
    let mut first = words.next()?;
    while matches!(first, "public" | "private" | "friend" | "static" | "dim" | "global" | "withevents" | "const") {
        first = words.next()?;
    }
    let name = match first {
        "sub" | "function" | "event" => words.next()?,
        "property" => words.nth(1)?,
        "end" | "exit" | "declare" | "option" => return None,
        n => n,
    };
    Some(name.into())
}

/// The text of a module after the person changed the text for the eye: the hidden lines come back, each at its procedure.
fn whole(old: &str, new: &str) -> String {
    let mut lines = old.lines().peekable();
    let mut out = String::new();
    while let Some(l) = lines.next_if(|l| is_hidden(l)) {
        out += l;
        out.push('\n');
    }
    // "Attribute Main.VB_Description = ..." belongs to Main.
    let of = |l: &str| l[10..].split(['.', ' ', '=']).next().unwrap_or("").trim().to_lowercase();
    let mut rest: Vec<(String, &str)> = lines.filter(|l| is_hidden(l)).map(|l| (of(l), l)).collect();
    let mut waits: Option<String> = None;
    for l in new.lines().filter(|l| !is_hidden(l)) {
        out += l;
        out.push('\n');
        let name = waits.take().or_else(|| made(l));
        // A long line goes on in the next one.
        if l.ends_with(" _") {
            waits = name;
            continue;
        }
        if let Some(n) = name {
            rest.retain(|(k, x)| {
                if *k == n {
                    out += x;
                    out.push('\n');
                }
                *k != n
            });
        }
    }
    out
}

impl Project {
    fn at(&self, library: &str, name: &str) -> Option<usize> {
        self.modules.iter().position(|m| m.library == library && m.name.eq_ignore_ascii_case(name))
    }

    /// Whether a module can have this name.
    pub fn good_name(&self, library: &str, name: &str) -> bool {
        let letters = name.starts_with(char::is_alphabetic) && name.chars().all(|c| c.is_alphanumeric() || c == '_') && name.chars().count() <= LONGEST;
        letters && self.at(library, name).is_none() && !(self.language == Language::Vba && self.name.eq_ignore_ascii_case(name))
    }

    /// The person can change this module. The text of a project with a password stays closed.
    pub fn can_change(&self) -> bool {
        !self.locked && !self.damaged
    }

    /// The first letter of a text that the macros of this file cannot hold. An Office file keeps one alphabet for all of them.
    pub fn foreign(&self, text: &str) -> Option<char> {
        (self.page != 0).then(|| super::source::encoded(text, self.page).err()).flatten()
    }

    /// The new text of a module, as [`shown`] gave it and the person changed it. True: it is another text now.
    pub fn change(&mut self, library: &str, name: &str, text: &str) -> bool {
        let Some(i) = self.at(library, name).filter(|_| self.can_change()) else { return false };
        let vba = self.language == Language::Vba;
        let m = &mut self.modules[i];
        let new = if vba { whole(&m.text, text) } else { text.to_string() };
        let same = new.trim_end_matches('\n') == m.text.trim_end_matches('\n');
        if !same {
            m.text = new;
        }
        !same
    }

    /// A new module with an empty macro. It gives the name of the module.
    pub fn add(&mut self) -> Option<String> {
        if !self.can_change() {
            return None;
        }
        let library = if self.language == Language::Basic { "Standard" } else { "" };
        let name = (1..).map(|n| format!("Module{n}")).find(|n| self.good_name(library, n))?;
        let macros: Vec<String> = super::list(self).into_iter().map(|m| m.name.to_lowercase()).collect();
        let free = (1..).map(|n| format!("Macro{n}")).find(|n| !macros.contains(&n.to_lowercase()))?;
        let start = if self.language == Language::Vba { String::new() } else { "REM  *****  BASIC  *****\n\n".into() };
        self.modules.push(Module { name: name.clone(), library: library.into(), kind: ModuleKind::Code, text: format!("{start}Sub {free}()\n\nEnd Sub\n") });
        Some(name)
    }

    /// Deletes a module. The code of a sheet and of the document stays, because the file needs it.
    pub fn remove(&mut self, library: &str, name: &str) -> bool {
        let Some(i) = self.at(library, name).filter(|_| self.can_change()) else { return false };
        let m = &self.modules[i];
        if m.kind == ModuleKind::Document {
            return false;
        }
        if m.kind == ModuleKind::Form {
            self.dialogs.retain(|d| !d.name.eq_ignore_ascii_case(name));
        }
        self.modules.remove(i);
        true
    }

    /// Gives a module of code another name.
    pub fn rename(&mut self, library: &str, name: &str, to: &str) -> bool {
        let Some(i) = self.at(library, name).filter(|_| self.can_change()) else { return false };
        let free = self.good_name(library, to) || name.eq_ignore_ascii_case(to) && name != to;
        if !free || !matches!(self.modules[i].kind, ModuleKind::Code | ModuleKind::Class) {
            return false;
        }
        self.modules[i].name = to.into();
        true
    }
}
