//! Lengths that have a unit. The strict form of the format writes "28.35pt" where Word writes 567 twentieths of a point; both
//! forms allow both. The readers know numbers only, so a part gets these in place of the units when it is read.
use crate::xml::Node;

/// Points in "28.35pt", "2cm", "1in"... None: no number with a unit.
fn points(v: &str) -> Option<f64> {
    let v = v.trim();
    let cut = v.len().checked_sub(2).filter(|k| v.is_char_boundary(*k))?;
    let one = match &v[cut..] {
        "pt" => 1.0,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "pc" | "pi" => 12.0,
        _ => return None,
    };
    v[..cut].parse::<f64>().ok().map(|n| n * one).filter(|n| n.abs() < 1e6)
}

/// How many of the units of this attribute are in a point (None: it is no length).
fn per_point(element: &str, attribute: &str) -> Option<f64> {
    Some(match (element, attribute) {
        ("w:sz" | "w:szCs" | "w:kern" | "w:position", "w:val") => 2.0,
        ("w:spacing" | "w:trHeight" | "w:defaultTabStop" | "w:hyphenationZone" | "w:fitText", "w:val") => 20.0,
        ("w:trHeight" | "w:rFonts" | "w:lang" | "w:t", _) | (_, "w:val") => return None,
        (_, "w:w" | "w:h" | "w:top" | "w:bottom" | "w:left" | "w:right" | "w:start" | "w:end" | "w:header" | "w:footer" | "w:gutter" | "w:pos" | "w:before" | "w:after" | "w:line" | "w:firstLine" | "w:hanging" | "w:x" | "w:y" | "w:hSpace" | "w:vSpace" | "w:distance") => 20.0,
        ("w:cols" | "w:col", "w:space") => 20.0,
        ("w:tblpPr", "w:leftFromText" | "w:rightFromText" | "w:topFromText" | "w:bottomFromText" | "w:tblpX" | "w:tblpY") => 20.0,
        _ => return None,
    })
}

/// Puts plain numbers in the place of lengths and parts that have a unit.
pub(super) fn plain(root: &mut Node) {
    let mut open = vec![root];
    while let Some(n) = open.pop() {
        if n.name.starts_with("w:") {
            for (a, v) in &mut n.attrs {
                // Most values end in a digit.
                match v.as_bytes().last() {
                    Some(b'%') => {
                        let part = v.trim_end_matches('%').trim().parse::<f64>().ok().filter(|p| p.abs() < 1e6);
                        // A part of the width of a table counts fiftieths of a percent.
                        match (n.name.as_str(), a.as_str(), part) {
                            ("w:w", "w:val", Some(p)) => *v = format!("{}", p.round()),
                            (_, "w:w", Some(p)) => *v = format!("{}", (p * 50.0).round()),
                            _ => {}
                        }
                    }
                    Some(b't' | b'n' | b'm' | b'c' | b'i') => {
                        if let Some(p) = per_point(&n.name, a).and_then(|k| points(v).map(|p| p * k)) {
                            *v = format!("{}", p.round());
                        }
                    }
                    _ => {}
                }
            }
        }
        open.extend(n.children.iter_mut());
    }
}
