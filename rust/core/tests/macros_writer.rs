//! Macros in LibreOffice Basic that work on a text document. Each program of `fixtures/writer_macros.txt` ran in LibreOffice 24.2
//! too: what it says there is what it must say here, but for the lengths that LibreOffice rounds in another way.

use documents_core::doc::{odt, Doc, Para};
use documents_core::edit::word::WordEdit;
use documents_core::macros::policy::Policy;
use documents_core::macros::{run_on_text, Answer, Language, Message, Module, Project, Screen, Start};

struct Person;

impl Screen for Person {
    fn message(&mut self, _: &Message) -> Answer {
        Answer::Yes
    }
    fn ask(&mut self, _: &str, _: &str, _: &str) -> Option<String> {
        None
    }
}

fn run(e: &mut WordEdit, body: &str) -> String {
    let text = format!("Global gOut As String\nSub P(x)\ngOut = gOut & x & Chr(10)\nEnd Sub\nFunction Main\nBody(ThisComponent)\nMain = gOut\nEnd Function\nSub Body(oDoc)\n{body}\nEnd Sub\n");
    let p = Project { language: Language::Basic, name: "Standard".into(), modules: vec![Module { name: "Module1".into(), text, ..Default::default() }], ..Default::default() };
    let o = run_on_text(&Start::new(&p, &Policy::default().allow(&p, false), "", "Main"), e, "Test.odt", Box::new(Person));
    if let Some(f) = o.failure {
        panic!("{f:?}\n{body}");
    }
    o.result.unwrap_or_default()
}

fn blank() -> WordEdit {
    WordEdit::new(Doc::new(vec![Para::default()], Default::default()))
}

#[test]
fn says_the_same_as_libreoffice() {
    let mut bad = String::new();
    for part in include_str!("fixtures/writer_macros.txt").split("'=== ").skip(1) {
        let (name, rest) = part.split_once('\n').unwrap();
        let (body, want) = rest.split_once("'---\n").unwrap();
        let mut e = blank();
        let got = run(&mut e, body);
        if got.trim_end() != want.trim_end() {
            bad += &format!("== {name}\n{got}\n-- not\n{want}\n");
        }
        // One undo takes the whole macro back.
        while e.undo() {}
        assert_eq!((e.doc.paras.len(), e.doc.paras[0].text()), (1, String::new()), "{name}");
    }
    assert!(bad.is_empty(), "{bad}");
}

#[test]
fn a_macro_is_one_step_and_its_text_is_saved() {
    let mut e = blank();
    run(
        &mut e,
        r#"
        t = oDoc.Text
        c = t.createTextCursor()
        t.insertString(c, "Report" & Chr(13) & "See ", False)
        f = oDoc.createInstance("com.sun.star.text.TextField.PageCount")
        t.insertTextContent(c, f, False)
        t.insertString(c, " pages", False)
        c.gotoStart(False)
        c.gotoEndOfWord(True)
        c.CharWeight = 150
        c.ParaAdjust = 3
        x = oDoc.createInstance("com.sun.star.text.TextTable")
        x.initialize(2, 2)
        t.insertTextContent(t.End, x, False)
        x.DataArray = Array(Array("a", "b"), Array(1, 2.5))
        x.getCellByName("A1").BackColor = RGB(255, 0, 0)
        n = oDoc.createInstance("com.sun.star.text.Footnote")
        t.insertTextContent(c.End, n, False)
        n.String = "a note"
        z = oDoc.StyleFamilies.getByName("PageStyles").getByIndex(0)
        z.FooterIsOn = True
        z.FooterText.String = "foot"
        z.LeftMargin = 3000"#,
    );
    let back = odt::read(&odt::write(&e.doc), false).unwrap();
    let texts: Vec<String> = back.paras.iter().filter(|p| !p.is_block()).map(Para::text).collect();
    assert_eq!(texts, ["Report\u{b9}", "See 1 pages", ""]);
    assert!(back.paras[0].runs[0].b && back.paras[0].align == 1);
    let t = back.paras.iter().find_map(|p| p.table.as_ref()).unwrap();
    assert_eq!(t.rows, [["a", "b"], ["1", "2.5"]]);
    assert_eq!(t.shading, [((0, 0), 0xFFFF_0000u32 as i32)]);
    assert_eq!((back.footnotes.as_slice(), back.footer.as_str()), (["a note".to_string()].as_slice(), "foot"));
    assert!((back.looks.page.left - 85.05).abs() < 0.1);
    let mut again = WordEdit::new(back);
    assert_eq!(run(&mut again, "e = oDoc.TextFields.createEnumeration()\nP e.nextElement().supportsService(\"com.sun.star.text.TextField.PageCount\")\nP oDoc.Footnotes.getByIndex(0).String"), "True\na note\n");
    assert!(e.undo() && !e.can_undo());
}

#[test]
fn stays_in_the_document() {
    let mut e = blank();
    let out = run(
        &mut e,
        r#"
        On Error Resume Next
        oDoc.storeToURL("file:///tmp/x.odt", Array())
        P Err
        Err = 0
        StarDesktop.loadComponentFromURL("file:///tmp/x.odt", "_blank", 0, Array())
        P Err
        createUnoService("com.sun.star.ucb.SimpleFileAccess")
        P Err"#,
    );
    assert_eq!(out, "70\n70\n70\n");
}
