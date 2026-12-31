//! A person writes and changes macros, and a save puts them into the file.
use documents_core::file::{open_bytes, prepare, Origin, Problem};
use documents_core::macros::edit::{shown, shown_line};
use documents_core::macros::policy::Policy;
use documents_core::macros::store::{empty, format_for, language, Refusal};
use documents_core::macros::{self, Language, ModuleKind, Project};
use documents_core::platform_logic::zip_read;
use std::sync::Arc;

/// Opens a file, gives it these macros and saves it under a name.
fn saved(name: &str, bytes: &[u8], p: &Project, to: &str) -> Result<Vec<u8>, Problem> {
    let (mut content, mut origin): (_, Origin) = open_bytes(name, bytes.to_vec(), None)?;
    origin.macros = Some(Arc::new(p.clone()));
    let made = prepare(&mut content, &origin, to)?;
    assert!(!made.losses.iter().any(|l| l.id == "macros"), "{:?}", made.losses);
    Ok(made.bytes)
}

/// A new document of this kind, by way of a text or a table.
fn new_file(ext: &str) -> Vec<u8> {
    let from: (&str, &[u8]) = if ext.contains('x') && !ext.starts_with('d') || ext == "ods" { ("a.csv", b"1,2\n3,4\n") } else { ("a.txt", b"Hello") };
    let (mut content, origin) = open_bytes(from.0, from.1.to_vec(), None).unwrap();
    prepare(&mut content, &origin, &format!("a.{ext}")).unwrap().bytes
}

fn part(file: &[u8], name: &str) -> String {
    zip_read(file).unwrap().into_iter().find(|(n, _)| n == name).map(|(_, b)| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

fn names(p: &Project) -> Vec<&str> {
    p.modules.iter().map(|m| m.name.as_str()).collect()
}

#[test]
fn a_new_file_gets_its_first_macro() {
    for (ext, to, all) in [("docx", "docm", "ThisDocument Module1"), ("xlsx", "xlsm", "ThisWorkbook Sheet1 Module1"), ("odt", "odt", "Module1"), ("ods", "ods", "Module1")] {
        assert_eq!(format_for(ext), Some(to));
        let mut p = empty(ext).unwrap();
        assert_eq!(p.add().as_deref(), Some("Module1"));
        let lib = p.modules[0].library.clone();
        assert!(p.change(&lib, "Module1", "Sub Hello()\n    MsgBox \"A < B & \"\"Grüße\"\"\"\nEnd Sub\n"));
        let file = saved(&format!("a.{ext}"), &new_file(ext), &p, &format!("a.{to}")).unwrap();
        let back = macros::read(&file).unwrap();
        assert_eq!(names(&back).join(" "), all, "{ext}");
        assert_eq!(back.language, language(&format!("a.{to}")).unwrap());
        assert!(!back.locked && !back.damaged);
        let m = back.modules.last().unwrap();
        assert_eq!(shown(&back, m).trim_end(), "Sub Hello()\n    MsgBox \"A < B & \"\"Grüße\"\"\"\nEnd Sub");
        assert_eq!(macros::list(&back)[0].name, "Hello");
        // The file opens, and one more save keeps the macros.
        let (mut c, o) = open_bytes(&format!("a.{to}"), file, None).unwrap();
        let again = prepare(&mut c, &o, &format!("b.{to}")).unwrap();
        assert_eq!(macros::read(&again.bytes).unwrap(), back, "{ext}");
    }
    assert_eq!((format_for("pdf"), language("a.docx")), (None, None));
}

#[test]
fn a_workbook_names_its_sheets_for_the_macros() {
    let mut p = empty("xlsx").unwrap();
    p.add();
    let file = saved("a.xlsx", &new_file("xlsx"), &p, "a.xlsm").unwrap();
    assert!(part(&file, "xl/workbook.xml").contains("codeName=\"ThisWorkbook\""));
    let sheet = part(&file, "xl/worksheets/sheet1.xml");
    assert_eq!(sheet.matches("codeName=\"Sheet1\"").count(), 1);
    assert_eq!(sheet.matches("<sheetPr").count(), 1);
    let types = part(&file, "[Content_Types].xml");
    assert!(types.contains("sheet.macroEnabled.main+xml") && types.contains("/xl/vbaProject.bin"));
    assert_eq!(part(&file, "xl/_rels/workbook.xml.rels").matches("/vbaProject\"").count(), 1);
}

#[test]
fn modules_change_get_names_and_go() {
    for (ext, own) in [("xlsm", 2), ("docm", 1), ("ods", 0)] {
        let lib = if ext == "ods" { "Standard" } else { "" };
        let mut p = empty(ext).unwrap();
        for _ in 0..3 {
            p.add();
        }
        assert_eq!(macros::list(&p).iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Macro1", "Macro2", "Macro3"]);
        let first = saved(&format!("a.{ext}"), &new_file(ext), &p, &format!("a.{ext}")).unwrap();
        let mut p = macros::read(&first).unwrap();
        assert_eq!(p.modules.len(), 3 + own, "{ext}");
        assert!(p.change(lib, "Module2", "Sub Two()\n    x = 2\nEnd Sub"));
        assert!(!p.change(lib, "Module1", &shown(&p, &p.modules[own])), "the same text is no change");
        assert!(p.remove(lib, "Module1") && !p.remove(lib, "Module1"));
        assert!(!p.rename(lib, "Module3", "module2") && !p.rename(lib, "Module3", "3a") && !p.rename(lib, "Module3", "a b"));
        assert!(p.rename(lib, "Module3", "Tools"));
        assert_eq!(p.add().as_deref(), Some("Module1"));
        let second = saved(&format!("a.{ext}"), &first, &p, &format!("a.{ext}")).unwrap();
        let back = macros::read(&second).unwrap();
        assert_eq!(names(&back)[own..], ["Module2", "Tools", "Module1"], "{ext}");
        assert!(shown(&back, &back.modules[own]).contains("x = 2"));
        assert_eq!(macros::list(&back).len(), 3);
        if ext != "ods" {
            assert!(back.modules[own + 1].text.starts_with("Attribute VB_Name = \"Tools\"\n"));
            assert!(!p.remove("", &back.modules[0].name), "the code of the document stays");
        } else {
            let list = part(&second, "Basic/Standard/script-lb.xml");
            assert!(list.contains("\"Tools\"") && !list.contains("\"Module3\""));
            let all = part(&second, "META-INF/manifest.xml");
            assert_eq!(all.matches("Basic/Standard/Module1.xml").count(), 1);
            assert!(!all.contains("Module3.xml"));
        }
    }
}

#[test]
fn lines_that_office_hides_stay_at_their_procedure() {
    let mut p = empty("xlsm").unwrap();
    p.add();
    p.modules[0].text = "Attribute VB_Name = \"Module1\"\nSub One()\nAttribute One.VB_ProcData.VB_Invoke_Func = \"k\\n14\"\n    a = 1\nEnd Sub\nFunction Two(a, _\n  b)\nAttribute Two.VB_Description = \"Adds\"\n    Two = a + b\nEnd Function\n".into();
    let m = p.modules[0].clone();
    let eye = shown(&p, &m);
    assert_eq!(eye, "Sub One()\n    a = 1\nEnd Sub\nFunction Two(a, _\n  b)\n    Two = a + b\nEnd Function\n");
    assert_eq!((shown_line(&p, &m, 4), shown_line(&p, &m, 9)), (2, 6));
    assert!(!p.change("", "Module1", &eye));
    assert!(p.change("", "Module1", &eye.replace("Sub One()", "Dim z\n\nSub One()").replace("a = 1", "a = 2")));
    assert_eq!(p.modules[0].text, m.text.replace("Sub One()", "Dim z\n\nSub One()").replace("a = 1", "a = 2"));
    assert_eq!(macros::list(&p)[0].key, Some('k'));
    // A procedure that is gone takes its line with it.
    assert!(p.change("", "Module1", "Sub One()\nEnd Sub\n"));
    assert_eq!(p.modules[0].text.matches("Attribute").count(), 2);
}

#[test]
fn letters_go_in_the_code_page_of_the_project() {
    let mut p = empty("xlsm").unwrap();
    p.add();
    p.change("", "Module1", "Sub A()\n    MsgBox \"Привет\"\nEnd Sub");
    let file = saved("a.xlsx", &new_file("xlsx"), &p, "a.xlsm").unwrap();
    let mut back = macros::read(&file).unwrap();
    assert!(back.modules[2].text.contains("Привет"));
    assert_eq!((p.foreign("你"), back.foreign("Привет ok"), back.foreign("a你")), (None, None, Some('你')));
    // Another alphabet has no place in this project, and the save says which letter it is.
    back.change("", "Module1", "Sub A()\n    MsgBox \"你\"\nEnd Sub");
    let Err(Problem::Message(why)) = saved("a.xlsm", &file, &back, "a.xlsm") else { panic!("no refusal") };
    assert!(why.contains('你'), "{why}");
    assert_ne!(Refusal::Letter('你'), Refusal::Damaged);
}

#[test]
fn a_file_that_holds_no_macros_says_that_they_are_lost() {
    let mut p = empty("docx").unwrap();
    p.add();
    let (mut c, mut o) = open_bytes("a.docx", new_file("docx"), None).unwrap();
    o.macros = Some(Arc::new(p));
    for to in ["a.docx", "a.odt", "a.pdf", "a.txt"] {
        let Ok(made) = prepare(&mut c, &o, to) else { continue };
        assert!(made.losses.iter().any(|l| l.id == "macros"), "{to}");
    }
}

#[test]
fn the_yes_goes_on_after_a_change_by_the_person() {
    let mut own = empty("xlsm").unwrap();
    let none = own.clone();
    own.add();
    let mut y = Policy::default();
    y.changed(&none, &own);
    assert!(y.permit(&own).is_some(), "the person wrote it");
    // Macros of someone else stay off, also after a change.
    let mut other = own.clone();
    other.change("", "Module1", "Sub X()\nEnd Sub");
    let mut y = Policy::default();
    let mut changed = other.clone();
    changed.add();
    y.changed(&other, &changed);
    assert!(y.permit(&changed).is_none());
    y.allow(&other, false);
    y.changed(&other, &changed);
    assert!(y.permit(&changed).is_some() && y.kept() == 0);
}

#[test]
fn a_project_with_a_password_stays_closed() {
    let mut p = empty("xlsm").unwrap();
    p.add();
    p.locked = true;
    let text = p.modules[0].text.clone();
    assert!(!p.change("", "Module1", "x") && !p.remove("", "Module1") && !p.rename("", "Module1", "A") && p.add().is_none());
    assert_eq!((p.modules[0].text.clone(), p.modules[0].kind, p.language), (text, ModuleKind::Code, Language::Vba));
}

#[test]
fn printer_settings_are_no_locked_macros() {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, b) in zip_read(&new_file("xlsx")).unwrap().into_iter().chain([("xl/printerSettings/printerSettings1.bin".to_string(), vec![1, 2])]) {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(&b).unwrap();
    }
    assert_eq!(macros::read(&z.finish().unwrap().into_inner()), None);
}
