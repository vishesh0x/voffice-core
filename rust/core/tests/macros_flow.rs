//! The controls of a dialog of a macro in lines and columns, for a narrow screen where the places of the file do not fit.

use documents_core::macros::dialog::{Control, Dialog, Kind};
use documents_core::macros::flow::{flow, Piece};

fn c(name: &str, kind: Kind, x: i32, y: i32, w: i32, h: i32) -> Control {
    Control { x, y, w, h, ..Control::new(name, kind) }
}

fn dialog(controls: Vec<Control>) -> Dialog {
    Dialog { w: 1000, h: 800, controls, ..Dialog::default() }
}

/// The pieces as text: `[a b]` side by side, `(a b)` under each other, `name:(…)` what a control holds.
fn text(d: &Dialog) -> String {
    fn one(d: &Dialog, l: &[Piece], i: usize) -> String {
        let inside: Vec<String> = (0..l.len()).filter(|k| l[*k].parent == Some(i)).map(|k| one(d, l, k)).collect();
        let held = inside.join(" ");
        match l[i].control {
            Some(c) if inside.is_empty() => d.controls[c].name.clone(),
            Some(c) => format!("{}:({held})", d.controls[c].name),
            None if l[i].across => format!("[{held}]"),
            None => format!("({held})"),
        }
    }
    let l = flow(d);
    (0..l.len()).filter(|i| l[*i].parent.is_none()).map(|i| one(d, &l, i)).collect::<Vec<_>>().join(" ")
}

#[test]
fn a_name_and_its_field_are_one_line() {
    let d = dialog(vec![
        c("ok", Kind::Button, 500, 600, 200, 100),
        c("cancel", Kind::Button, 750, 600, 200, 100),
        c("field", Kind::Text, 300, 90, 600, 80),
        c("name", Kind::Label, 50, 100, 200, 60),
        c("more", Kind::Check, 50, 300, 600, 60),
    ]);
    assert_eq!(text(&d), "[name field] more [ok cancel]");
    let l = flow(&d);
    let field = l.iter().find(|p| p.control == Some(2)).unwrap();
    assert!((field.from - 0.3).abs() < 0.001 && (field.share - 0.6).abs() < 0.001, "{field:?}");
}

#[test]
fn a_list_with_buttons_beside_it() {
    let d = dialog(vec![
        c("title", Kind::Label, 0, 0, 1000, 60),
        c("list", Kind::List, 0, 100, 600, 500),
        c("add", Kind::Button, 700, 100, 200, 90),
        c("remove", Kind::Button, 700, 220, 200, 90),
        c("close", Kind::Button, 700, 510, 200, 90),
    ]);
    assert_eq!(text(&d), "title [list (add remove close)]");
    let l = flow(&d);
    let (group, add) = (l.iter().find(|p| !p.across && p.control.is_none()).unwrap(), l.iter().find(|p| p.control == Some(2)).unwrap());
    // The place of a piece counts in what holds it.
    assert!((group.from - 0.7).abs() < 0.001 && (group.share - 0.2).abs() < 0.001 && add.from == 0.0 && (add.share - 1.0).abs() < 0.001);
}

#[test]
fn frames_hold_what_is_in_them() {
    let inside = |n: &str, x, y| Control { parent: Some(0), ..c(n, Kind::Radio, x, y, 300, 60) };
    let d = dialog(vec![c("frame", Kind::Frame, 0, 0, 900, 300), inside("a", 20, 20), inside("b", 20, 100), c("ok", Kind::Button, 0, 400, 200, 90)]);
    assert_eq!(text(&d), "frame:(a b) ok");
    // A frame of LibreOffice only stands around them, and so does a picture behind the controls.
    for k in [Kind::Frame, Kind::Picture, Kind::Label] {
        let d = dialog(vec![c("around", k, 0, 0, 900, 300), c("a", Kind::Radio, 20, 40, 300, 60), c("b", Kind::Radio, 400, 40, 300, 60), c("ok", Kind::Button, 0, 400, 200, 90)]);
        assert_eq!(text(&d), "around:([a b]) ok", "{k:?}");
    }
}

#[test]
fn only_what_shows_has_a_place() {
    let page = |n: &str| Control { parent: Some(0), ..c(n, Kind::Page, 0, 0, 0, 0) };
    let on = |n: &str, p| Control { parent: Some(p), ..c(n, Kind::Label, 20, 20, 300, 60) };
    let mut d = dialog(vec![Control { now: 1, ..c("tabs", Kind::Tabs, 0, 0, 900, 600) }, page("one"), page("two"), on("first", 1), on("second", 2), c("gone", Kind::Label, 0, 700, 200, 60)]);
    d.controls[5].visible = false;
    assert_eq!(text(&d), "tabs:(second)");
    d.controls[0].now = 0;
    assert_eq!(text(&d), "tabs:(first)");
    assert!(flow(&Dialog::default()).is_empty());
}

#[test]
fn controls_over_each_other_all_stay() {
    // Letters that touch a little are still two lines, and two controls at one place are both there.
    let d = dialog(vec![c("a", Kind::Label, 0, 0, 300, 70), c("b", Kind::Label, 0, 60, 300, 70), c("x", Kind::Button, 0, 300, 300, 90), c("y", Kind::Button, 100, 320, 300, 90)]);
    assert_eq!(text(&d), "a b (x y)");
    // Damaged numbers end too.
    let d = dialog((0..50).map(|i| c(&format!("c{i}"), Kind::Label, i32::MAX, i32::MIN + i, i32::MAX, -5)).collect());
    let l = flow(&d);
    assert_eq!(l.iter().filter(|p| p.control.is_some()).count(), 50);
    assert!(l.iter().all(|p| p.from.is_finite() && (0.0..=1.0).contains(&p.from) && p.share > 0.0 && p.from + p.share <= 1.001));
    // One that holds itself, or a long chain.
    let d = dialog(vec![Control { parent: Some(1), ..c("p", Kind::Frame, 0, 0, 9, 9) }, Control { parent: Some(0), ..c("q", Kind::Frame, 0, 0, 9, 9) }]);
    assert!(flow(&d).len() <= 4);
}
