//! A macro on another thread, with a window that answers it.

use documents_core::doc::{Doc, Para};
use documents_core::edit::word::WordEdit;
use documents_core::macros::policy::Policy;
use documents_core::macros::remote::{remote, Reply, Talk, Work};
use documents_core::macros::{Answer, Language, Module, Outcome, Project, Start};
use std::sync::mpsc::channel;

fn project(body: &str) -> Project {
    Project { language: Language::Vba, name: "P".into(), modules: vec![Module { name: "M".into(), text: format!("Sub Main()\n{body}\nEnd Sub\n"), ..Default::default() }], ..Default::default() }
}

/// Runs a macro on a thread, and gives each thing that it says to `window`, which can answer or stop it.
fn go(body: &str, mut window: impl FnMut(Talk) -> Option<Reply>) -> (Outcome, Work) {
    let p = project(body);
    let permit = Policy::default().allow(&p, false);
    let (say, hear) = channel();
    let (end, screen) = remote(move |t| _ = say.send(t));
    let mut work = Work::on_text(&WordEdit::new(Doc::new(vec![Para::default()], Default::default())));
    let h = std::thread::spawn(move || {
        let out = work.run(&Start::new(&p, &permit, "", "Main"), "a.docm", screen);
        (out, work)
    });
    for t in hear {
        match window(t) {
            Some(r) => end.answer(r),
            None => end.stop(),
        }
    }
    h.join().unwrap()
}

fn text(w: &Work) -> String {
    match w {
        Work::Word(e) => e.doc.paras.iter().map(Para::text).collect::<Vec<_>>().join("|"),
        Work::Sheet(_) => String::new(),
    }
}

#[test]
fn the_window_answers() {
    let mut said = Vec::new();
    let (out, work) = go("If MsgBox(\"Go on?\", vbYesNo) = vbYes Then Selection.TypeText InputBox(\"Name\", \"Title\", \"Ada\")\nDebug.Print \"done\"", |t| {
        said.push(t.clone());
        match t {
            Talk::Message(_) => Some(Reply::Button(Answer::Yes)),
            _ => Some(Reply::Text(Some("Bo".into()))),
        }
    });
    assert_eq!((out.failure, text(&work)), (None, "Bo".into()));
    assert!(matches!(&said[0], Talk::Message(m) if m.text == "Go on?"));
    assert_eq!(said[1..], [Talk::Ask { text: "Name".into(), title: "Title".into(), now: "Ada".into() }, Talk::Print("done".into())]);
}

#[test]
fn the_person_stops_it() {
    // In a question, and in a loop without an end.
    let (out, work) = go("Selection.TypeText \"x\"\nMsgBox \"a\"\nDo\nLoop", |_| None);
    assert!(out.failure.is_some_and(|f| f.number < 0));
    assert_eq!(text(&work), "x");
}

#[test]
fn the_window_takes_the_work_back_as_one_step() {
    let mut e = WordEdit::new(Doc::new(vec![Para::default()], Default::default()));
    e.insert("before", documents_core::edit::word::Kind::Typing);
    let (p, mut work) = (project("Selection.TypeText \" and\"\nSelection.TypeText \" after\""), Work::on_text(&e));
    let permit = Policy::default().allow(&p, false);
    let (_end, screen) = remote(|_| ());
    assert_eq!(work.run(&Start::new(&p, &permit, "", "Main"), "a.docm", screen).failure, None);
    let Work::Word(done) = work else { panic!() };
    assert!(e.one_step(|_| Some(*done)));
    assert_eq!(e.doc.paras[0].text(), "before and after");
    assert!(e.undo());
    assert_eq!(e.doc.paras[0].text(), "before");
}
