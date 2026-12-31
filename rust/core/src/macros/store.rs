//! Puts macros that the person wrote or changed into the file at a save.
//!
//! The rest of the macros (dialogs, scripts in other languages, references) stays as the file has it. A signature goes away,
//! because it says that nobody changed the macros.

use super::{vba_file, Language, Module, ModuleKind, Project};
use crate::legacy::Cfb;
use crate::save_loss::{add_override, add_rel, get, has, holds_macros, insert_before_close, main_part, rel_entries, rels_of, resolve, set, text, PkgKind};
use crate::slides::model::Entries;
use crate::xml::{esc, parse_lenient};

const VBA_REL: &str = "http://schemas.microsoft.com/office/2006/relationships/vbaProject";
const VBA_TYPE: &str = "application/vnd.ms-office.vbaProject";
const LIBRARY: &str = "http://openoffice.org/2000/library";

/// Why macros cannot go into a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A password locks the project.
    Locked,
    /// The project of this file has no way to write this letter.
    Letter(char),
    /// The macros that are in the file cannot be read.
    Damaged,
}

/// The language of macros for a file of this name. None: such a file holds no macros.
pub fn language(name: &str) -> Option<Language> {
    match PkgKind::from_name(name)? {
        PkgKind::Odt | PkgKind::Ods | PkgKind::Odp => Some(Language::Basic),
        _ => holds_macros(name).then_some(Language::Vba),
    }
}

/// The ending of a file of the same kind that can hold macros ("docx" gives "docm"). None: there is none.
pub fn format_for(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "docx" | "docm" | "dotx" | "doc" | "dot" | "rtf" => "docm",
        "dotm" => "dotm",
        "xlsx" | "xlsm" | "xltx" | "xls" | "xlt" | "xlsb" | "csv" => "xlsm",
        "xltm" => "xltm",
        "pptx" | "pptm" | "potx" | "ppsx" | "ppt" | "pps" | "pot" => "pptm",
        "potm" => "potm",
        "ppsm" => "ppsm",
        "odt" | "ott" | "txt" | "md" => "odt",
        "ods" | "ots" => "ods",
        "odp" | "otp" => "odp",
        _ => return None,
    })
}

/// The project for a new document of this format, without a macro.
pub fn empty(ext: &str) -> Option<Project> {
    let to = format_for(ext)?;
    let (language, name) = match language(&format!("a.{to}"))? {
        Language::Basic => (Language::Basic, "Standard"),
        Language::Vba if to.starts_with("do") => (Language::Vba, "Project"),
        Language::Vba => (Language::Vba, "VBAProject"),
    };
    Some(Project { language, name: name.into(), ..Default::default() })
}

/// The saved file with the macros. `first`: the file that was opened, when it can have macros that the save did not bring
/// over (.doc and .xls). None: nothing has to change.
pub(crate) fn finish(saved: &[u8], name: &str, first: &[u8], changed: Option<&Project>) -> Result<Option<Vec<u8>>, Refusal> {
    let (Some(kind), Some(language)) = (PkgKind::from_name(name), language(name)) else { return Ok(None) };
    let changed = changed.filter(|p| p.language == language);
    let old = (language == Language::Vba && first.starts_with(&[0xD0, 0xCF])).then(|| Cfb::new(first.to_vec()).ok()).flatten();
    let own = old.as_ref().filter(|_| changed.is_none()).and_then(super::source::vba);
    let Some(p) = changed.or(own.as_ref()) else { return Ok(None) };
    let Ok(mut parts) = crate::platform_logic::zip_read(saved) else { return Ok(None) };
    if language == Language::Basic {
        basic(&mut parts, p)?;
    } else {
        office(kind, &mut parts, p, old.as_ref())?;
    }
    Ok(Some(crate::doc::odt::write_package(&parts)))
}

fn office(kind: PkgKind, parts: &mut Entries, p: &Project, old: Option<&Cfb>) -> Result<(), Refusal> {
    let (main, main_rels) = main_part(kind);
    let dir = main.split('/').next().unwrap_or("");
    let at = get(parts, main_rels).and_then(|b| rel_entries(b).into_iter().find(|r| r.kind.ends_with("/vbaProject"))).and_then(|r| resolve(dir, &r.target));
    let inner = at.as_ref().and_then(|a| get(parts, a)).map(|b| Cfb::new(b.clone()).map_err(|_| Refusal::Damaged)).transpose()?;
    let from = inner.as_ref().or(old);
    let was = from.and_then(super::source::vba);
    if was.as_ref().is_some_and(|w| w.locked && w.modules != p.modules) {
        return Err(Refusal::Locked);
    }
    let bytes = if was.is_none() {
        let mut p = p.clone();
        let mut pages = documents(kind, parts);
        pages.retain(|m| !p.modules.iter().any(|x| x.name.eq_ignore_ascii_case(&m.name)));
        p.modules.splice(0..0, pages);
        p.modules.iter_mut().for_each(finished);
        vba_file::build(None, &p)?
    } else {
        let mut p = p.clone();
        p.modules.iter_mut().filter(|m| !was.iter().any(|w| w.modules.contains(m))).for_each(finished);
        // The code of a sheet or of the document goes only with the sheet.
        for (i, m) in was.iter().flat_map(|w| &w.modules).filter(|m| m.kind == ModuleKind::Document).enumerate() {
            if !p.modules.iter().any(|x| x.name.eq_ignore_ascii_case(&m.name)) {
                p.modules.insert(i.min(p.modules.len()), m.clone());
            }
        }
        vba_file::build(from, &p)?
    };
    let part = at.unwrap_or_else(|| format!("{dir}/vbaProject.bin"));
    set(parts, &part, bytes);
    add_rel_once(parts, main_rels, &part[dir.len() + 1..]);
    add_override(parts, &part, VBA_TYPE);
    unsign(parts, &part);
    Ok(())
}

fn add_rel_once(parts: &mut Entries, rels: &str, target: &str) {
    if !get(parts, rels).is_some_and(|b| rel_entries(b).iter().any(|r| r.kind.ends_with("/vbaProject"))) {
        add_rel(parts, rels, VBA_REL, target);
    }
}

/// Takes the signatures of the macros out of the package.
fn unsign(parts: &mut Entries, part: &str) {
    let rels = rels_of(part);
    let Some(list) = get(parts, &rels).map(|b| rel_entries(b)) else { return };
    let dir = part.rsplit_once('/').map_or("", |x| x.0);
    let (gone, stay): (Vec<_>, Vec<_>) = list.into_iter().partition(|r| r.kind.contains("vbaProjectSignature"));
    if gone.is_empty() {
        return;
    }
    let gone: Vec<String> = gone.iter().filter_map(|r| resolve(dir, &r.target)).collect();
    parts.retain(|(n, _)| *n != rels && !gone.contains(n));
    for r in &stay {
        add_rel(parts, &rels, &r.kind, &r.target);
    }
    if let Some(types) = get(parts, "[Content_Types].xml").map(|b| text(b).into_owned()) {
        let keep = |t: &str| !gone.iter().any(|g| t.contains(&format!("PartName=\"/{g}\"")));
        let mut out = String::new();
        for (i, t) in types.split("<Override").enumerate() {
            let whole = if i == 0 { t.to_string() } else { format!("<Override{t}") };
            // What stands behind the entry stays.
            out.push_str(if i == 0 || keep(t) { &whole } else { t.split_once("/>").map_or("", |x| x.1) });
        }
        set(parts, "[Content_Types].xml", out.into_bytes());
    }
}

/// A module for the document and for each sheet, which a project of Office must have. The parts get the names of them.
fn documents(kind: PkgKind, parts: &mut Entries) -> Vec<Module> {
    let page = |name: &str, base: &str| Module {
        name: name.into(),
        kind: ModuleKind::Document,
        text: format!("Attribute VB_Name = \"{name}\"\nAttribute VB_Base = \"{base}\"\nAttribute VB_GlobalNameSpace = False\nAttribute VB_Creatable = False\nAttribute VB_PredeclaredId = True\nAttribute VB_Exposed = True\nAttribute VB_TemplateDerived = {}\nAttribute VB_Customizable = True\n", if kind == PkgKind::Docx { "True" } else { "False" }),
        ..Default::default()
    };
    match kind {
        PkgKind::Docx => vec![page("ThisDocument", "1Normal.ThisDocument")],
        PkgKind::Xlsx => {
            let (main, main_rels) = main_part(kind);
            let mut out = Vec::new();
            let book = named(parts, main, "workbookPr", &["<workbookProtection", "<bookViews", "<sheets"], "ThisWorkbook");
            out.push(page(&book, "0{00020819-0000-0000-C000-000000000046}"));
            let list = get(parts, main_rels).map(|b| rel_entries(b)).unwrap_or_default();
            let order: Vec<String> = get(parts, main).and_then(|b| parse_lenient(b).ok()).map(|r| r.all_local("sheet").iter().filter_map(|s| s.attr_local("id").map(str::to_string)).collect()).unwrap_or_default();
            let mut n = 0;
            for r in order.iter().filter_map(|id| list.iter().find(|r| r.id == *id)).filter(|r| r.kind.ends_with("/worksheet")) {
                let Some(part) = resolve("xl", &r.target).filter(|p| has(parts, p)) else { continue };
                let mut free = String::new();
                while free.is_empty() || out.iter().any(|m: &Module| m.name.eq_ignore_ascii_case(&free)) {
                    n += 1;
                    free = format!("Sheet{n}");
                }
                let name = named(parts, &part, "sheetPr", &["<dimension", "<sheetViews", "<sheetFormatPr", "<cols", "<sheetData"], &free);
                if !out.iter().any(|m| m.name.eq_ignore_ascii_case(&name)) {
                    out.push(page(&name, "0{00020820-0000-0000-C000-000000000046}"));
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// The name that macros have for the workbook or for a sheet; the part gets `name` when it has none.
fn named(parts: &mut Entries, part: &str, element: &str, before: &[&str], name: &str) -> String {
    let now = get(parts, part).and_then(|b| parse_lenient(b).ok()).and_then(|r| Some(r.all_local(element).first()?.attr("codeName")?.to_string()));
    if let Some(n) = now.filter(|n| !n.is_empty()) {
        return n;
    }
    let add = format!("<{element} codeName=\"{}\"", esc(name));
    let has_one = get(parts, part).map(|b| text(b).into_owned()).and_then(|t| Some((t.find(&format!("<{element}"))?, t)));
    match has_one {
        Some((at, t)) => set(parts, part, format!("{}{add}{}", &t[..at], &t[at + element.len() + 1..]).into_bytes()),
        None => {
            crate::save_loss::insert_in_part(parts, part, before, "</worksheet>", &format!("{add}/>"));
        }
    }
    name.into()
}

/// Gives a module the lines that Office needs at its start.
fn finished(m: &mut Module) {
    let name = format!("Attribute VB_Name = \"{}\"", m.name);
    let has = |l: &str| l.to_ascii_lowercase().starts_with("attribute vb_name");
    if let Some(l) = m.text.lines().take_while(|l| l.to_ascii_lowercase().starts_with("attribute ")).find(|l| has(l)).map(str::to_string) {
        m.text = m.text.replacen(&l, &name, 1);
    } else {
        let more = if m.kind == ModuleKind::Class { "\nAttribute VB_GlobalNameSpace = False\nAttribute VB_Creatable = False\nAttribute VB_PredeclaredId = False\nAttribute VB_Exposed = False" } else { "" };
        m.text = format!("{name}{more}\n{}", m.text);
    }
    if !m.text.ends_with('\n') {
        m.text.push('\n');
    }
}

// -------------------------------------------------------------------- OpenDocument

fn basic(parts: &mut Entries, p: &Project) -> Result<(), Refusal> {
    let was = super::source::basic(parts);
    let old = was.as_ref().map_or(&[][..], |w| &w.modules);
    if was.as_ref().is_some_and(|w| w.locked) && old != p.modules {
        return Err(Refusal::Locked);
    }
    let same = |a: &Module, b: &Module| a.library == b.library && a.name.eq_ignore_ascii_case(&b.name);
    let mut libraries: Vec<&str> = Vec::new();
    for l in old.iter().chain(&p.modules).map(|m| library(m)) {
        if !libraries.contains(&l) {
            libraries.push(l);
        }
    }
    let mut new = Vec::new();
    for m in old.iter().filter(|m| !p.modules.iter().any(|x| same(x, m))) {
        if let Some(path) = place(parts, m) {
            parts.retain(|(n, _)| *n != path);
            drop_entry(parts, &path);
        }
    }
    for m in &p.modules {
        if old.contains(m) {
            continue;
        }
        let path = place(parts, m).unwrap_or_else(|| {
            let path = format!("Basic/{}/{}.xml", library(m), m.name);
            new.push(path.clone());
            path
        });
        let kind = match m.kind {
            ModuleKind::Code => "",
            ModuleKind::Class => " script:moduleType=\"class\"",
            ModuleKind::Document => " script:moduleType=\"document\"",
            ModuleKind::Form => " script:moduleType=\"form\"",
        };
        let x = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE script:module PUBLIC \"-//OpenOffice.org//DTD OfficeDocument 1.0//EN\" \"module.dtd\">\n<script:module xmlns:script=\"http://openoffice.org/2000/script\" script:name=\"{}\" script:language=\"StarBasic\"{kind}>{}</script:module>",
            esc(&m.name),
            esc(&m.text)
        );
        set(parts, &path, x.into_bytes());
    }
    for l in &libraries {
        let path = format!("Basic/{l}/script-lb.xml");
        let root = get(parts, &path).and_then(|b| parse_lenient(b).ok());
        let read_only = root.as_ref().and_then(|r| r.attr_local("readonly")).unwrap_or("false").to_string();
        let names: String = p.modules.iter().filter(|m| library(m) == *l).map(|m| format!("\n <library:element library:name=\"{}\"/>", esc(&m.name))).collect();
        let x = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE library:library PUBLIC \"-//OpenOffice.org//DTD OfficeDocument 1.0//EN\" \"library.dtd\">\n<library:library xmlns:library=\"{LIBRARY}\" library:name=\"{}\" library:readonly=\"{}\" library:passwordprotected=\"false\">{names}\n</library:library>",
            esc(l),
            esc(&read_only)
        );
        if root.is_none() {
            new.push(path.clone());
        }
        set(parts, &path, x.into_bytes());
    }
    let index = "Basic/script-lc.xml";
    let line = |l: &str| format!("\n <library:library library:name=\"{}\" library:link=\"false\"/>", esc(l));
    match get(parts, index).map(|b| text(b).into_owned()).filter(|t| t.contains("</library:libraries>")) {
        Some(t) => {
            let have: Vec<String> = parse_lenient(t.as_bytes()).map(|r| r.all_local("library").iter().filter_map(|x| x.attr_local("name").map(str::to_string)).collect()).unwrap_or_default();
            let add: String = libraries.iter().filter(|l| !have.iter().any(|h| h == *l)).map(|l| line(l)).collect();
            if !add.is_empty() {
                set(parts, index, insert_before_close(&t, "</library:libraries>", &add).into_bytes());
            }
        }
        None => {
            let all: String = libraries.iter().map(|l| line(l)).collect();
            let x = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE library:libraries PUBLIC \"-//OpenOffice.org//DTD OfficeDocument 1.0//EN\" \"libraries.dtd\">\n<library:libraries xmlns:library=\"{LIBRARY}\" xmlns:xlink=\"http://www.w3.org/1999/xlink\">{all}\n</library:libraries>");
            set(parts, index, x.into_bytes());
            new.push(index.into());
        }
    }
    let signed = "META-INF/macrosignatures.xml";
    parts.retain(|(n, _)| n != signed);
    drop_entry(parts, signed);
    let list = "META-INF/manifest.xml";
    if let Some(t) = get(parts, list).map(|b| text(b).into_owned()) {
        let add: String = new.iter().map(|n| esc(n)).filter(|n| !t.contains(&format!("manifest:full-path=\"{n}\""))).map(|n| format!("<manifest:file-entry manifest:full-path=\"{n}\" manifest:media-type=\"text/xml\"/>")).collect();
        set(parts, list, insert_before_close(&t, "</manifest:manifest>", &add).into_bytes());
    }
    Ok(())
}

fn library(m: &Module) -> &str {
    if m.library.is_empty() { "Standard" } else { &m.library }
}

/// The part that holds a module now.
fn place(parts: &Entries, m: &Module) -> Option<String> {
    let start = format!("Basic/{}/", library(m));
    parts
        .iter()
        .filter(|(n, _)| n.starts_with(&start) && n.ends_with(".xml"))
        .find(|(_, b)| parse_lenient(b).ok().filter(|r| r.name.ends_with("module")).is_some_and(|r| r.attr_local("name").is_some_and(|n| n.eq_ignore_ascii_case(&m.name))))
        .map(|x| x.0.clone())
}

/// Takes a part out of the list of the package.
fn drop_entry(parts: &mut Entries, path: &str) {
    let list = "META-INF/manifest.xml";
    let Some(t) = get(parts, list).map(|b| text(b).into_owned()) else { return };
    let Some(name) = t.find(&format!("manifest:full-path=\"{}\"", esc(path))) else { return };
    let (Some(from), Some(end)) = (t[..name].rfind('<'), t[name..].find("/>")) else { return };
    set(parts, list, format!("{}{}", &t[..from], &t[name + end + 2..]).into_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(names: &[&str]) -> Project {
        let modules = names.iter().map(|n| Module { name: (*n).into(), text: format!("Attribute VB_Name = \"{n}\"\nSub In{n}()\nEnd Sub\n"), ..Default::default() }).collect();
        Project { name: "VBAProject".into(), modules, ..Default::default() }
    }

    /// A project in an old Office file, with the parts of a dialog.
    fn old_file(folder: &str) -> Vec<u8> {
        let mut p = project(&["Module1", "Box"]);
        p.modules[1].kind = ModuleKind::Class;
        let inner = Cfb::new(vba_file::build(None, &p).unwrap()).unwrap();
        let mut all: Vec<(String, Vec<u8>)> = inner.paths().map(|x| (format!("{folder}/{x}"), inner.open_path(x).unwrap())).collect();
        let list = all.iter_mut().find(|x| x.0.ends_with("/PROJECT")).unwrap();
        list.1 = String::from_utf8(list.1.clone()).unwrap().replace("Class=Box", "BaseClass=Box").into_bytes();
        all.push((format!("{folder}/Box/f"), b"form".to_vec()));
        all.push((format!("{folder}/VBA/__SRP_0"), b"old".to_vec()));
        all.push(("Workbook".into(), vec![0; 5000]));
        crate::office_crypto::compound(&all)
    }

    fn package() -> Entries {
        let e = |n: &str, t: &str| (n.to_string(), t.as_bytes().to_vec());
        vec![
            e("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"></Types>"),
            e("xl/workbook.xml", "<workbook><sheets/></workbook>"),
            e("xl/_rels/workbook.xml.rels", "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>"),
        ]
    }

    #[test]
    fn macros_of_an_old_file_go_into_a_new_one() {
        let old = old_file("_VBA_PROJECT_CUR");
        let new = crate::doc::odt::write_package(&package());
        assert_eq!(finish(&new, "a.xlsx", &old, None), Ok(None));
        let made = finish(&new, "a.xlsm", &old, None).unwrap().unwrap();
        let p = super::super::read(&made).unwrap();
        assert_eq!(p.modules, super::super::read(&old).unwrap().modules);
        let bin = crate::platform_logic::zip_read(&made).unwrap().into_iter().find(|x| x.0 == "xl/vbaProject.bin").unwrap().1;
        let f = Cfb::new(bin).unwrap();
        assert_eq!(f.open_path("Box/f").as_deref(), Some(&b"form"[..]));
        assert!(!f.paths().any(|x| x.contains("SRP") || x == "Workbook"));
        // A dialog that goes takes its parts with it.
        let mut p = p;
        assert!(p.remove("", "Box"));
        let made = finish(&made, "a.xlsm", &[], Some(&p)).unwrap().unwrap();
        let bin = crate::platform_logic::zip_read(&made).unwrap().into_iter().find(|x| x.0 == "xl/vbaProject.bin").unwrap().1;
        let f = Cfb::new(bin).unwrap();
        assert!(!f.paths().any(|x| x.starts_with("Box")));
        assert!(!String::from_utf8(f.open_path("PROJECT").unwrap()).unwrap().contains("Box"));
    }

    #[test]
    fn a_signature_goes_when_the_macros_change() {
        let mut parts = package();
        office(PkgKind::Xlsx, &mut parts, &project(&["Module1"]), None).unwrap();
        let sign = "http://schemas.microsoft.com/office/2006/relationships/vbaProjectSignature";
        add_rel(&mut parts, "xl/_rels/vbaProject.bin.rels", sign, "sign.bin");
        parts.push(("xl/sign.bin".into(), vec![1]));
        add_override(&mut parts, "xl/sign.bin", "application/vnd.ms-office.vbaProjectSignature");
        add_override(&mut parts, "xl/last.xml", "application/xml");
        office(PkgKind::Xlsx, &mut parts, &project(&["Module2"]), None).unwrap();
        assert!(!parts.iter().any(|x| x.0.contains("sign") || x.0.ends_with("vbaProject.bin.rels")));
        let types = String::from_utf8(get(&parts, "[Content_Types].xml").unwrap().clone()).unwrap();
        assert!(!types.contains("sign.bin") && types.contains("xl/last.xml") && types.ends_with("</Types>"));
    }

    #[test]
    fn a_locked_project_stays_as_it_is() {
        let mut parts = package();
        let p = project(&["Module1"]);
        office(PkgKind::Xlsx, &mut parts, &p, None).unwrap();
        let bin = parts.iter_mut().find(|x| x.0 == "xl/vbaProject.bin").unwrap();
        let f = Cfb::new(bin.1.clone()).unwrap();
        let mut all: Vec<(String, Vec<u8>)> = f.paths().map(|x| (x.to_string(), f.open_path(x).unwrap())).collect();
        let list = all.iter_mut().find(|x| x.0 == "PROJECT").unwrap();
        list.1 = String::from_utf8(list.1.clone()).unwrap().replace("DPB=\"", &format!("DPB=\"{}", "0".repeat(60))).into_bytes();
        bin.1 = crate::office_crypto::compound(&all);
        assert_eq!(office(PkgKind::Xlsx, &mut parts, &project(&["Other"]), None), Err(Refusal::Locked));
    }
}
