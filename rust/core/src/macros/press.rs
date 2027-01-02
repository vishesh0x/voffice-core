//! Which macro starts when a person presses a button, a shape or a field. The files say it in several ways; all of them lead
//! here to one procedure of the project. Nothing starts by itself: an app asks first, as for each macro.

use crate::doc::art::{Art, Float};
use crate::doc::object::Object;
use crate::doc::Run;
use super::{parser, syntax, Language, Macro, ModuleKind, Project};

/// What a file says about the macro of an object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    /// A name as Excel and Word write it: `Module1.Print_All`, `[0]!Print_All`, `'Print_One "A1", 2'`.
    Named(String),
    /// An ActiveX control with this name: its `Click` procedure is in the module of the sheet or of the document.
    Control(String),
    /// The address of a script in an OpenDocument file: `vnd.sun.star.script:Standard.Module1.Main?language=Basic&location=document`.
    Script(String),
}

/// A macro and the values that the file gives to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub start: Macro,
    pub args: Vec<String>,
}

/// Why nothing can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    /// The macro is in another file or in the settings of another program, or it is in another language.
    Elsewhere,
    /// The project has no macro with this name.
    Name(String),
    /// A control without a procedure for a press.
    Nothing,
}

impl Press {
    /// Reads the words of a file. None: the object has no macro.
    pub(crate) fn named(t: &str) -> Option<Press> {
        Some(t.trim()).filter(|t| !t.is_empty()).map(|t| Press::Named(t.to_string()))
    }

    /// The macro of a piece of text: a button or another control in the line, or a MACROBUTTON field.
    pub fn of_run(r: &Run) -> Option<Press> {
        if let Some(p) = r.art.as_ref().and_then(|a| Press::of_art(&a.art)) {
            return Some(p);
        }
        if let Some(o) = &r.object {
            return Press::of_object(o);
        }
        let instr = &r.code.as_ref()?.instr;
        let (field, rest) = instr.trim().split_once(char::is_whitespace)?;
        // This name stands in templates for a place where the person writes, and there is no macro.
        let name = rest.split_whitespace().next().filter(|n| !n.eq_ignore_ascii_case("nomacro"))?;
        field.eq_ignore_ascii_case("MACROBUTTON").then(|| Press::Named(name.to_string()))
    }

    /// The macro of an object on the page.
    pub fn of_float(f: &Float) -> Option<Press> {
        Press::of_art(&f.art).or_else(|| Press::of_object(f.kept.as_ref()?))
    }

    fn of_art(a: &Art) -> Option<Press> {
        match a {
            Art::Shapes(d) => d.control.as_ref()?.press.clone(),
            Art::Picture(_) => None,
        }
    }

    /// An ActiveX control of Word.
    pub(crate) fn of_object(o: &Object) -> Option<Press> {
        let (_, t) = o.xml.split_once("<w:control ")?;
        let (_, name) = t.split('>').next()?.split_once("w:name=\"")?;
        Some(Press::Control(name.split('"').next()?.to_string()))
    }

    /// The macro in the project of the file. `module`: the code name of the sheet; empty: that of a text document.
    pub fn find(&self, p: &Project, module: &str) -> Result<Found, Missing> {
        match self {
            Press::Named(t) => {
                let (name, args) = words(t).ok_or(Missing::Elsewhere)?;
                look(p, &name, args.len()).map(|start| Found { start, args }).ok_or(Missing::Name(name))
            }
            Press::Control(c) => {
                let want = format!("{c}_Click");
                let documents = p.modules.iter().filter(|m| m.kind == ModuleKind::Document);
                let own = if module.is_empty() { documents.filter(|m| m.name.eq_ignore_ascii_case("ThisDocument")).chain(p.modules.iter().filter(|m| m.kind == ModuleKind::Document)).collect::<Vec<_>>() } else { documents.filter(|m| m.name.eq_ignore_ascii_case(module)).collect() };
                own.into_iter().find_map(|m| sub(p, m, &want, 0)).map(|start| Found { start, args: Vec::new() }).ok_or(Missing::Nothing)
            }
            Press::Script(a) => {
                let name = script(a).ok_or(Missing::Elsewhere)?;
                look(p, &name, usize::MAX).map(|start| Found { start, args: Vec::new() }).ok_or(Missing::Name(name))
            }
        }
    }
}

/// The name in the words of Excel, and its values. None: the macro is in another workbook.
fn words(t: &str) -> Option<(String, Vec<String>)> {
    let mut t = t.trim();
    // [0] is the file itself; Excel also writes the name of the file.
    if let Some(r) = t.strip_prefix('[') {
        let (n, r) = r.split_once(']')?;
        if n != "0" {
            return None;
        }
        t = r.trim_start_matches('!');
    } else if let Some(i) = end_of_book(t) {
        t = &t[i..];
    }
    let t = t.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')).map_or_else(|| t.to_string(), |t| t.replace("''", "'"));
    let t = t.trim();
    let Some((name, rest)) = t.split_once(char::is_whitespace) else { return Some((t.to_string(), Vec::new())) };
    let mut args = Vec::new();
    let (mut one, mut inside) = (String::new(), false);
    for c in rest.chars() {
        match c {
            '"' => {
                // Two of them in a text are one.
                if !inside && one.ends_with('\u{1}') {
                    one.pop();
                    one.push('"');
                } else if inside {
                    one.push('\u{1}');
                }
                inside = !inside;
            }
            ',' if !inside => args.push(std::mem::take(&mut one)),
            c => one.push(c),
        }
    }
    args.push(one);
    let args = args.into_iter().map(|a| a.trim().replace('\u{1}', "")).collect();
    Some((name.to_string(), args))
}

/// Where the name of the workbook before a name ends: `Book.xlsm!Main`, `'My book.xls'!Main`.
fn end_of_book(t: &str) -> Option<usize> {
    if let Some(r) = t.strip_prefix('\'') {
        return r.find("'!").map(|i| i + 3).filter(|i| !t[..*i].contains('"'));
    }
    let i = t.find('!')?;
    (!t[..i].contains([' ', '"'])).then_some(i + 1)
}

/// Library, module and name in the address of a script of the document.
fn script(a: &str) -> Option<String> {
    let r = a.trim().strip_prefix("vnd.sun.star.script:").or_else(|| a.trim().strip_prefix("macro:///"))?;
    let (name, how) = r.split_once('?').unwrap_or((r, "language=Basic&location=document"));
    let get = |k: &str| how.split('&').find_map(|p| p.split_once('=').filter(|p| p.0 == k)).map(|p| p.1);
    let ours = get("language").is_none_or(|l| l.eq_ignore_ascii_case("Basic")) && get("location").is_some_and(|l| l == "document");
    // The old form of the address has brackets after the name.
    ours.then(|| String::from_utf8_lossy(&crate::docs::html::percent_decode(name)).trim_end_matches("()").to_string())
}

/// Finds `Name`, `Module.Name` or `Library.Module.Name`. `args`: how many values it gets; more than any: it can take one.
fn look(p: &Project, name: &str, args: usize) -> Option<Macro> {
    let mut parts = name.rsplit('.');
    let (name, module, library) = (parts.next()?, parts.next(), parts.next());
    let fits = |m: &&super::Module| module.is_none_or(|n| m.name.eq_ignore_ascii_case(n)) && library.is_none_or(|l| m.library.is_empty() || m.library.eq_ignore_ascii_case(l) || p.name.eq_ignore_ascii_case(l));
    // Code first, then the modules of the document.
    [ModuleKind::Code, ModuleKind::Document].into_iter().find_map(|k| p.modules.iter().filter(|m| m.kind == k).filter(fits).find_map(|m| sub(p, m, name, args)))
}

/// A procedure of one module, also one that only the module itself can call.
fn sub(p: &Project, m: &super::Module, name: &str, args: usize) -> Option<Macro> {
    let vba = p.language == Language::Vba;
    let u = parser::parse(&m.name, &m.text, &parser::Options { vba, class: vba && m.kind != ModuleKind::Code }).ok()?;
    let low = syntax::low(name);
    let q = u.procs.iter().find(|q| q.name == low && matches!(q.kind, syntax::ProcKind::Sub | syntax::ProcKind::Function))?;
    let need = q.params.iter().filter(|p| !p.optional && !p.rest).count();
    let most = if q.params.iter().any(|p| p.rest) { usize::MAX } else { q.params.len() };
    let good = if args == usize::MAX { need <= 1 } else { (need..=most).contains(&args) };
    good.then(|| Macro { library: m.library.clone(), module: m.name.clone(), name: super::written(&m.text, &q.name), key: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_excel_have_books_and_values() {
        let w = |t: &str| words(t).map(|(n, a)| format!("{n}|{}", a.join("|")));
        assert_eq!(w("[0]!Button1_Click").as_deref(), Some("Button1_Click|"));
        assert_eq!(w("Module1.Main").as_deref(), Some("Module1.Main|"));
        assert_eq!(w("Book1.xlsm!Main").as_deref(), Some("Main|"));
        assert_eq!(w("'My book.xls'!Module1.Main").as_deref(), Some("Module1.Main|"));
        assert_eq!(w("[0]!'Show \"A, \"\"B\"\"\", 2'").as_deref(), Some("Show|A, \"B\"|2"));
        assert_eq!(w("[1]!Main"), None);
        assert_eq!(script("vnd.sun.star.script:Standard.Module1.Main?language=Basic&location=document").as_deref(), Some("Standard.Module1.Main"));
        assert_eq!(script("vnd.sun.star.script:Tools.Misc.Main?language=Basic&location=application"), None);
        assert_eq!(script("vnd.sun.star.script:a.py$x?language=Python&location=document"), None);
    }
}
