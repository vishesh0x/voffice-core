//! The shapes of PowerPoint that the menus of the app do not offer still have their own outline, as the standard gives it.

use documents_core::slides::geom::{outline, Outline, PathCmd};

const BOX: (f32, f32) = (200.0, 100.0);

const ALL: &str = "accentBorderCallout1 accentBorderCallout2 accentBorderCallout3 accentCallout2 accentCallout3 borderCallout3 callout2 callout3 \
    actionButtonBackPrevious actionButtonBeginning actionButtonBlank actionButtonDocument actionButtonEnd actionButtonForwardNext actionButtonHelp \
    actionButtonHome actionButtonInformation actionButtonMovie actionButtonReturn actionButtonSound bentConnector5 curvedConnector4 curvedConnector5 \
    chartPlus chartStar chartX cornerTabs squareTabs plaqueTabs ellipseRibbon ribbon flowChartOfflineStorage funnel gear6 gear9 leftCircularArrow \
    leftRightCircularArrow leftRightArrowCallout upDownArrowCallout quadArrowCallout leftRightRibbon mathDivide mathEqual mathMinus mathMultiply \
    mathNotEqual mathPlus nonIsoscelesTrapezoid pieWedge round2DiagRect snip2DiagRect snipRoundRect swooshArrow";

fn at(c: &PathCmd) -> Option<(f32, f32)> {
    match *c {
        PathCmd::Move(x, y) | PathCmd::Line(x, y) | PathCmd::Cubic(_, _, _, _, x, y) | PathCmd::Quad(_, _, x, y) => Some((x, y)),
        PathCmd::Close => None,
    }
}

/// Whether a point is in the area of a shape, by the turns of its outline around the point (with curves cut in short lines).
fn inside(o: &Outline, x: f32, y: f32) -> bool {
    o.paths.iter().filter(|p| p.fill).any(|p| {
        let (mut turns, mut first, mut last) = (0, (0.0, 0.0), (0.0, 0.0));
        let mut go = |a: (f32, f32), b: (f32, f32)| {
            let side = (b.0 - a.0) * (y - a.1) - (x - a.0) * (b.1 - a.1);
            if a.1 <= y && b.1 > y && side > 0.0 {
                turns += 1;
            } else if a.1 > y && b.1 <= y && side < 0.0 {
                turns -= 1;
            }
        };
        for c in &p.cmds {
            match *c {
                PathCmd::Move(a, b) => {
                    go(last, first);
                    (first, last) = ((a, b), (a, b));
                }
                PathCmd::Line(a, b) => {
                    go(last, (a, b));
                    last = (a, b);
                }
                PathCmd::Cubic(a, b, c, d, e, f) => {
                    let p0 = last;
                    for i in 1..=16 {
                        let t = i as f32 / 16.0;
                        let u = 1.0 - t;
                        let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                        let n = (k[0] * p0.0 + k[1] * a + k[2] * c + k[3] * e, k[0] * p0.1 + k[1] * b + k[2] * d + k[3] * f);
                        go(last, n);
                        last = n;
                    }
                }
                PathCmd::Quad(a, b, e, f) => {
                    let p0 = last;
                    for i in 1..=16 {
                        let t = i as f32 / 16.0;
                        let u = 1.0 - t;
                        let n = (u * u * p0.0 + 2.0 * u * t * a + t * t * e, u * u * p0.1 + 2.0 * u * t * b + t * t * f);
                        go(last, n);
                        last = n;
                    }
                }
                PathCmd::Close => {
                    go(last, first);
                    last = first;
                }
            }
        }
        go(last, first);
        turns != 0
    })
}

#[test]
fn each_has_an_outline_of_its_own_in_each_box() {
    let plain = outline("rect", BOX.0, BOX.1, &[]);
    for n in ALL.split_whitespace() {
        assert_ne!(outline(n, BOX.0, BOX.1, &[]), plain, "{n}");
        for (w, h) in [BOX, (100.0, 200.0), (0.0, 0.0), (0.0, 50.0), (1e-3, 1e5)] {
            for adj in [&[][..], &[0.0; 8], &[1e9; 8], &[-1e9; 8], &[f32::NAN; 8], &[50_000.0, 50_000.0, 50_000.0, 50_000.0, 50_000.0]] {
                let o = outline(n, w, h, adj);
                let pts: Vec<(f32, f32)> = o.paths.iter().flat_map(|p| &p.cmds).filter_map(at).collect();
                assert!(!pts.is_empty() && pts.iter().all(|p| p.0.is_finite() && p.1.is_finite()), "{n} {w}x{h} {adj:?}");
                // Only the lines of call-outs and connectors go out of the box.
                if adj.is_empty() && !["allout", "onnector", "NotEqual"].iter().any(|k| n.contains(k)) || n.contains("ArrowCallout") && adj.is_empty() {
                    assert!(pts.iter().all(|p| p.0 >= -0.01 * w - 0.01 && p.0 <= w * 1.01 + 0.01 && p.1 >= -0.01 * h - 0.01 && p.1 <= h * 1.01 + 0.01), "{n} {w}x{h}: {pts:?}");
                }
            }
        }
    }
}

#[test]
fn signs_of_mathematics_have_their_places() {
    let has = |n: &str, adj: &[f32], yes: &[(f32, f32)], no: &[(f32, f32)]| {
        let o = outline(n, BOX.0, BOX.1, adj);
        yes.iter().for_each(|p| assert!(inside(&o, p.0, p.1), "{n} has {p:?}"));
        no.iter().for_each(|p| assert!(!inside(&o, p.0, p.1), "{n} does not have {p:?}"));
    };
    // The bars go from 13.3 % to 86.7 % of the width. Two bars of 23.5 % of the height, with 11.8 % between them.
    has("mathEqual", &[], &[(30.0, 35.0), (170.0, 35.0), (100.0, 64.0)], &[(20.0, 35.0), (100.0, 50.0), (100.0, 18.0), (100.0, 82.0)]);
    has("mathEqual", &[10_000.0, 50_000.0], &[(100.0, 20.0), (100.0, 80.0)], &[(100.0, 30.0)]);
    has("mathMinus", &[], &[(30.0, 50.0), (100.0, 61.0)], &[(100.0, 63.0), (20.0, 50.0)]);
    has("mathPlus", &[], &[(30.0, 50.0), (100.0, 15.0), (100.0, 85.0)], &[(80.0, 30.0), (100.0, 10.0)]);
    has("mathMultiply", &[], &[(100.0, 50.0), (60.0, 30.0), (140.0, 70.0), (60.0, 70.0)], &[(100.0, 20.0), (40.0, 50.0), (160.0, 50.0)]);
    has("mathDivide", &[], &[(100.0, 50.0), (100.0, 23.0), (100.0, 77.0), (30.0, 50.0)], &[(100.0, 36.7), (60.0, 23.0)]);
    // The line through the equal sign leans to the right.
    has("mathNotEqual", &[], &[(30.0, 35.0), (170.0, 64.0), (100.0, 50.0), (114.0, 10.0), (86.0, 90.0)], &[(60.0, 50.0), (86.0, 10.0), (114.0, 90.0)]);
}

#[test]
fn a_funnel_has_a_hole_and_ribbons_have_tails() {
    let f = outline("funnel", BOX.0, BOX.1, &[]);
    assert!(inside(&f, 3.0, 25.0) && !inside(&f, 100.0, 25.0) && inside(&f, 100.0, 70.0) && !inside(&f, 30.0, 80.0));
    // The ribbon whose middle is lower than its tails is the other one upside down.
    let (a, b) = (outline("ribbon", BOX.0, BOX.1, &[]), outline("ribbon2", BOX.0, BOX.1, &[]));
    for p in [(100.0, 5.0), (100.0, 95.0), (10.0, 5.0), (10.0, 95.0), (3.0, 50.0)] {
        assert_eq!(inside(&a, p.0, p.1), inside(&b, p.0, 100.0 - p.1), "{p:?}");
    }
    assert!((a.text.1 - (100.0 - b.text.3)).abs() < 0.01 && (a.text.3 - (100.0 - b.text.1)).abs() < 0.01);
}

#[test]
fn corners_are_cut_or_round_as_the_file_says() {
    // 16.667 % of the shorter side: 16.7 points at the top left and the bottom right.
    let r = outline("round2DiagRect", BOX.0, BOX.1, &[]);
    assert!(!inside(&r, 2.0, 2.0) && !inside(&r, 198.0, 98.0) && inside(&r, 198.0, 2.0) && inside(&r, 2.0, 98.0));
    let s = outline("snip2DiagRect", BOX.0, BOX.1, &[]);
    assert!(inside(&s, 2.0, 2.0) && inside(&s, 198.0, 98.0) && !inside(&s, 194.0, 4.0) && !inside(&s, 6.0, 96.0));
    let m = outline("snipRoundRect", BOX.0, BOX.1, &[]);
    assert!(!inside(&m, 2.0, 2.0) && !inside(&m, 194.0, 4.0) && inside(&m, 2.0, 98.0) && inside(&m, 6.0, 6.0));
}

#[test]
fn a_button_has_its_sign_on_it() {
    for n in ALL.split_whitespace().filter(|n| n.starts_with("actionButton") && !n.ends_with("Blank")) {
        let o = outline(n, BOX.0, BOX.1, &[]);
        assert!(inside(&o, 2.0, 2.0) && inside(&o, 198.0, 98.0), "{n} has its ground");
        assert!(o.paths.len() > 1 && o.paths[1..].iter().any(|p| p.fill && p.shade != 0), "{n} has a darker sign");
        // The sign stands in the middle, in three quarters of the shorter side.
        let pts = o.paths[1..].iter().flat_map(|p| &p.cmds).filter_map(at);
        pts.for_each(|(x, y)| assert!((62.4..=137.6).contains(&x) && (12.4..=87.6).contains(&y), "{n}: {x} {y}"));
    }
}

#[test]
fn arrows_go_both_ways() {
    let has = |n: &str, yes: &[(f32, f32)], no: &[(f32, f32)]| {
        let o = outline(n, BOX.0, BOX.1, &[]);
        yes.iter().for_each(|p| assert!(inside(&o, p.0, p.1), "{n} has {p:?}"));
        no.iter().for_each(|p| assert!(!inside(&o, p.0, p.1), "{n} does not have {p:?}"));
    };
    has("leftRightArrowCallout", &[(3.0, 50.0), (197.0, 50.0), (100.0, 3.0), (100.0, 97.0), (35.0, 50.0)], &[(3.0, 40.0), (35.0, 20.0)]);
    has("upDownArrowCallout", &[(100.0, 3.0), (100.0, 97.0), (3.0, 50.0)], &[(3.0, 10.0)]);
    has("quadArrowCallout", &[(100.0, 2.0), (100.0, 98.0), (2.0, 50.0), (198.0, 50.0), (60.0, 30.0)], &[(5.0, 5.0), (195.0, 95.0)]);
    has("leftRightRibbon", &[(20.0, 35.0), (180.0, 65.0), (100.0, 50.0), (3.0, 41.7)], &[(5.0, 90.0), (195.0, 10.0)]);
    // A quarter of a circle with its point at the right and bottom.
    has("pieWedge", &[(190.0, 95.0), (100.0, 50.0)], &[(5.0, 5.0)]);
}
