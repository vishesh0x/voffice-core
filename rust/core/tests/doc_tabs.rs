//! Where a tab of a paragraph ends.

use documents_core::doc::geo::{tab_end, Place, Stop, StopKind, TabEnd};

fn at(stops: &[(f32, StopKind, Option<char>)], left: f32, first: f32, right: f32) -> Place {
    Place { left, first, right, stops: stops.iter().map(|s| Stop { at: s.0, kind: s.1, lead: s.2 }).collect(), ..Place::default() }
}

fn to(p: &Place, x: f32, rest: f32, whole: f32) -> (f32, Option<char>) {
    let TabEnd { to, lead } = tab_end(p, x, 0.0, 400.0, rest, whole);
    (to, lead)
}

#[test]
fn a_tab_goes_to_the_next_stop() {
    use StopKind::*;
    let p = at(&[(100.0, Left, None), (200.0, Centre, None), (300.0, Right, Some('.')), (350.0, Decimal, Some('-'))], 0.0, 0.0, 0.0);
    assert_eq!(to(&p, 10.0, 50.0, 50.0), (100.0, None));
    // On a stop: to the one after it.
    assert_eq!(to(&p, 100.0, 50.0, 50.0), (175.0, None));
    assert_eq!(to(&p, 210.0, 50.0, 50.0), (250.0, Some('.')));
    assert_eq!(to(&p, 310.0, 40.0, 25.0), (325.0, Some('-')));
    // No room before a right stop: the text goes on at once.
    assert_eq!(to(&p, 280.0, 50.0, 50.0), (280.0, Some('.')));
}

#[test]
fn without_stops_there_is_one_every_half_inch() {
    let p = at(&[], 0.0, 0.0, 0.0);
    assert_eq!([0.0, 10.0, 36.0, 71.0].map(|x| to(&p, x, 9.0, 9.0).0), [36.0, 36.0, 72.0, 72.0]);
    assert_eq!(tab_end(&p, 50.0, 20.0, 400.0, 0.0, 0.0).to, 60.0);
    // After the last own stop too.
    assert_eq!(to(&at(&[(50.0, StopKind::Left, None)], 0.0, 0.0, 0.0), 51.0, 9.0, 9.0).0, 72.0);
}

#[test]
fn a_hanging_indent_is_a_stop() {
    let p = at(&[(120.0, StopKind::Left, None)], 60.0, -40.0, 0.0);
    assert_eq!(to(&p, 30.0, 9.0, 9.0).0, 60.0);
    assert_eq!(to(&p, 60.0, 9.0, 9.0).0, 120.0);
    // An own stop before the indent is first.
    assert_eq!(to(&at(&[(50.0, StopKind::Left, None)], 60.0, -40.0, 0.0), 30.0, 9.0, 9.0).0, 50.0);
}

#[test]
fn a_right_stop_past_the_column_counts_as_its_edge() {
    let p = at(&[(500.0, StopKind::Right, Some('.'))], 0.0, 0.0, 30.0);
    assert_eq!(to(&p, 100.0, 20.0, 20.0), (350.0, Some('.')));
}
