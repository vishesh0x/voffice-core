//! Charts as commands: what stands where, with letters that are half as wide as they are high.

use documents_core::metafile::{Fill, Op, Words};
use documents_core::plot::{Cells, Group, Kind, Labels, Legend, Plot, Series};
use documents_core::plot_draw::{play, Font, Measure, Style};
use documents_core::slides::geom::PathCmd;

struct Half;

impl Measure for Half {
    fn widths(&self, texts: &[String], f: &Font) -> Vec<f64> {
        texts.iter().map(|t| t.chars().count() as f64 * f.size / 2.0).collect()
    }

    fn height(&self, f: &Font) -> f64 {
        f.size * 1.2
    }
}

const STYLE: Style = Style { ink: 0xFF00_0000, font: None, size: Some(10.0), back: None, frame: None };

fn cells(v: &[&str]) -> Cells {
    Cells { values: v.iter().map(|v| Some(v.to_string())).collect(), ..Cells::default() }
}

fn plot(kind: Kind, series: &[(&str, &[&str])], cats: &[&str]) -> Plot {
    let series = series.iter().enumerate().map(|(order, (n, v))| Series { name: cells(&[n]), cats: cells(cats), vals: cells(v), order, ..Series::default() }).collect();
    Plot { groups: vec![Group { kind, series, gap: 100.0, ..Group::default() }], ..Plot::default() }
}

fn ops(p: &Plot) -> Vec<Op> {
    play(p, STYLE, (0.0, 0.0, 400.0, 300.0), &Half)
}

/// Left, top, right, bottom.
fn around(path: &[PathCmd]) -> [f32; 4] {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for c in path {
        let (x, y) = match *c {
            PathCmd::Move(x, y) | PathCmd::Line(x, y) | PathCmd::Cubic(_, _, _, _, x, y) | PathCmd::Quad(_, _, x, y) => (x, y),
            PathCmd::Close => continue,
        };
        b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    b
}

fn areas(ops: &[Op], color: u32) -> Vec<[f32; 4]> {
    ops.iter().filter_map(|o| match o { Op::Shape { path, fill: Some(Fill::Solid(c)), .. } if *c == color => Some(around(path)), _ => None }).collect()
}

fn words(ops: &[Op]) -> Vec<&Words> {
    ops.iter().filter_map(|o| match o { Op::Text(t) => Some(t), _ => None }).collect()
}

const BLUE: u32 = 0xFF44_72C4;
const ORANGE: u32 = 0xFFED_7D31;

#[test]
fn columns_are_as_high_as_their_values() {
    let o = ops(&plot(Kind::Column, &[("A", &["2", "4"]), ("B", &["1", "3"])], &["x", "y"]));
    let (a, b) = (areas(&o, BLUE), areas(&o, ORANGE));
    assert_eq!((a.len(), b.len()), (2, 2));
    let h = |r: &[f32; 4]| r[3] - r[1];
    assert!((h(&a[1]) / h(&a[0]) - 2.0).abs() < 0.01 && (h(&b[1]) / h(&b[0]) - 3.0).abs() < 0.01);
    // All stand on one line, one beside the other.
    assert!([a[1], b[0], b[1]].iter().all(|r| (r[3] - a[0][3]).abs() < 0.01));
    assert!(a[0][2] <= b[0][0] + 0.01 && b[0][2] < a[1][0] && a[1][2] <= b[1][0] + 0.01);
    // The names stand under the middle of their places, the numbers beside the axis.
    let w = words(&o);
    let x = w.iter().find(|t| t.text == "x").unwrap();
    assert!((x.x + 2.5 - (a[0][0] + b[0][2]) / 2.0).abs() < 0.1 && x.y > a[0][3] && (x.size, x.hold, x.align) == (10.0, 1, 0), "{x:?}");
    let zero = w.iter().find(|t| t.text == "0").unwrap();
    assert!(zero.x < a[0][0] && (zero.y + 6.0 - a[0][3]).abs() < 0.1, "{zero:?}");
}

#[test]
fn parts_of_100_per_cent_beside_plain_values_show_their_values() {
    let mut p = plot(Kind::Column, &[("A", &["2", "4"]), ("B", &["3", "3"])], &["x", "y"]);
    p.groups[0].stack = 2;
    assert!(words(&ops(&p)).iter().any(|t| t.text == "100%"));
    // A group on the same axis has plain values: both stand on one scale.
    let mut line = plot(Kind::Line, &[("C", &["5", "6"])], &["x", "y"]).groups.remove(0);
    line.series[0].order = 2;
    p.groups.push(line);
    let o = ops(&p);
    assert!(words(&o).iter().all(|t| !t.text.contains('%')));
    let (a, b) = (areas(&o, BLUE), areas(&o, ORANGE));
    let h = |r: &[f32; 4]| r[3] - r[1];
    assert!((h(&a[1]) / h(&a[0]) - 2.0).abs() < 0.01 && (h(&b[0]) / h(&a[0]) - 1.5).abs() < 0.01);
    // On the second axis the line does not count.
    p.groups[1].second = true;
    assert!(words(&ops(&p)).iter().any(|t| t.text == "100%"));
}

#[test]
fn a_ring_has_a_hole_and_a_pie_has_its_parts() {
    let mut p = plot(Kind::Pie, &[("A", &["3", "1"])], &["x", "y"]);
    p.groups[0].vary = true;
    p.groups[0].series[0].labels = Some(Labels { percent: true, ..Labels::default() });
    let o = ops(&p);
    assert_eq!(words(&o).iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["75%", "25%"]);
    // The second part is the quarter at the left of the top.
    let (all, part) = (areas(&o, BLUE)[0], areas(&o, ORANGE)[0]);
    let r = (all[3] - all[1]) / 2.0;
    assert!((part[2] - 200.0).abs() < 0.1 && (part[2] - part[0] - r).abs() < 0.1 && (part[3] - 150.0).abs() < 0.1 && (part[1] - all[1]).abs() < 0.1, "{part:?} {all:?}");
    let mut p = plot(Kind::Doughnut, &[("A", &["3", "1"])], &["x", "y"]);
    p.groups[0].vary = true;
    p.groups[0].hole = 50.0;
    let ring = areas(&ops(&p), ORANGE)[0];
    // From the outer circle to the half of the radius.
    assert!((ring[2] - 200.0).abs() < 0.1 && (ring[3] - 150.0).abs() < 0.1);
    let has = |path: &[PathCmd], x: f32, y: f32| path.iter().any(|c| matches!(c, PathCmd::Line(a, b) | PathCmd::Cubic(_, _, _, _, a, b) if (a - x).abs() < 0.1 && (b - y).abs() < 0.1));
    let o = ops(&p);
    let Some(Op::Shape { path, .. }) = o.iter().find(|o| matches!(o, Op::Shape { fill: Some(Fill::Solid(ORANGE)), .. })) else { panic!() };
    assert!(has(path, 200.0, 150.0 - r / 2.0) || has(path, 200.0 - r / 2.0, 150.0), "{path:?}");
}

#[test]
fn a_legend_takes_its_room_and_long_names_are_cut() {
    let long = "A very long name that no chart of this size can show in one line of its legend because it has too many words";
    let mut p = plot(Kind::Line, &[(long, &["1", "2"]), ("B", &["2", "1"])], &["x", "y"]);
    p.legend = Some(Legend { side: "r".into(), ..Legend::default() });
    let o = ops(&p);
    let w = words(&o);
    let name = w.iter().find(|t| t.text.starts_with("A very")).unwrap();
    assert!(name.text.ends_with('…') && name.x + name.text.chars().count() as f32 * 5.0 <= 400.0, "{name:?}");
    let b = w.iter().find(|t| t.text == "B").unwrap();
    assert!(b.x > 200.0 && (b.y - name.y - 15.5).abs() < 0.1);
    // Nothing of the plot is under the legend.
    for o in &o {
        if let Op::Shape { path, line: Some(l), .. } = o {
            let r = around(path);
            assert!(r[2] <= b.x || l.color == BLUE || l.color == ORANGE, "{r:?}");
        }
    }
}

#[test]
fn names_that_are_too_wide_go_on_more_lines() {
    let o = ops(&plot(Kind::Column, &[("A", &["2", "4", "1", "1", "1", "1"])], &["First of the names", "b", "c", "d", "e", "f"]));
    let l: Vec<(&str, f32, f32)> = words(&o).iter().filter(|t| t.text.contains(|c: char| c.is_alphabetic())).map(|t| (t.text.as_str(), t.x + t.text.chars().count() as f32 * 2.5, t.y)).collect();
    assert_eq!(l.iter().take(2).map(|l| l.0).collect::<Vec<_>>(), ["First of", "the names"]);
    // The lines have one middle, and stand under each other.
    assert!((l[0].1 - l[1].1).abs() < 0.01 && (l[1].2 - l[0].2 - 12.0).abs() < 0.01, "{l:?}");
}

#[test]
fn a_turned_word_turns_around_its_middle() {
    let mut p = plot(Kind::Column, &[("A", &["2"])], &["x"]);
    p.val.title = Some(documents_core::plot::Words { text: "Sum".into(), ..Default::default() });
    let o = ops(&p);
    let t = *words(&o).iter().find(|t| t.text == "Sum").unwrap();
    assert_eq!(t.turn, -90.0);
    // Its start is under its end, in the middle of the height of the plot.
    let column = areas(&o, BLUE)[0];
    assert!(t.x < column[0] && t.y > 100.0 && t.y < 220.0, "{t:?}");
}

#[test]
fn no_values_and_no_room_make_no_fault() {
    for kind in [Kind::Column, Kind::Bar, Kind::Line, Kind::Area, Kind::Pie, Kind::Doughnut, Kind::Scatter, Kind::Bubble, Kind::Radar, Kind::Stock] {
        for values in [&[][..], &["x", "NaN", "inf"], &["0", "0"], &["-5", "1e300", "-1e300"], &["1", "2", "3", "4"]] {
            for stack in 0..3 {
                let mut p = plot(kind, &[("A", values), ("B", values)], &["x", "y"]);
                p.groups[0].stack = stack;
                p.legend = Some(Legend::default());
                for (w, h) in [(0.0, 0.0), (12.0, 12.0), (f64::NAN, 20.0), (300.0, 11.0), (400.0, 300.0)] {
                    for o in play(&p, STYLE, (0.0, 0.0, w, h), &Half) {
                        if let Op::Shape { path, .. } = o {
                            assert!(around(&path).iter().all(|v| v.is_finite()), "{kind:?} {values:?} {stack} {w}x{h}: {path:?}");
                        }
                    }
                }
            }
        }
    }
}
