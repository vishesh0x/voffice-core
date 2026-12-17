//! Preset shapes in OpenDocument: the `draw:enhanced-geometry` element an `.odp` writes for a preset.
//!
//! LibreOffice draws its own native types (for example "right-arrow") from the type alone. The other presets carry LibreOffice's
//! "ooxml-" type name and their outline as a `draw:enhanced-path` made from [`geom::outline`], so LibreOffice draws them
//! without knowing the preset and a reader maps the type back with [`geom::from_odf`].

use super::geom::{self, PathCmd};
use std::fmt::Write;

/// The longer side of the `svg:viewBox` an enhanced path is written in (the unit LibreOffice uses for its own shapes).
const VIEW: f32 = 21600.0;

/// True when LibreOffice draws `name` from its `draw:type` alone.
pub fn odf_native(name: &str) -> bool {
    !geom::odf_type(name).starts_with("ooxml-")
}

/// The outline as an ODF `draw:enhanced-path`: each part ends with "N"; a part without fill starts with "F", one without line with "S".
pub fn enhanced_path(o: &geom::Outline) -> String {
    let mut s = String::new();
    let n = |v: f32| v.round() as i64;
    for p in &o.paths {
        if !p.fill || o.open {
            s.push_str("F ");
        }
        if !p.stroke {
            s.push_str("S ");
        }
        for c in &p.cmds {
            let _ = match *c {
                PathCmd::Move(x, y) => write!(s, "M {} {} ", n(x), n(y)),
                PathCmd::Line(x, y) => write!(s, "L {} {} ", n(x), n(y)),
                PathCmd::Cubic(a, b, c, d, e, f) => write!(s, "C {} {} {} {} {} {} ", n(a), n(b), n(c), n(d), n(e), n(f)),
                PathCmd::Quad(a, b, c, d) => write!(s, "Q {} {} {} {} ", n(a), n(b), n(c), n(d)),
                PathCmd::Close => write!(s, "Z "),
            };
        }
        s.push('N');
        s.push(' ');
    }
    s.trim_end().to_string()
}

/// The `draw:enhanced-geometry` element for preset `name` in a `w` x `h` box (any unit; only the ratio matters), mirrored
/// left to right (`flip_h`) or top to bottom (`flip_v`).
pub fn geometry_xml(name: &str, w: f32, h: f32, flip_h: bool, flip_v: bool) -> String {
    let t = geom::odf_type(name);
    let mut a = String::new();
    if flip_h {
        a.push_str(r#" draw:mirror-horizontal="true""#);
    }
    if flip_v {
        a.push_str(r#" draw:mirror-vertical="true""#);
    }
    if odf_native(name) {
        return format!(r#"<draw:enhanced-geometry svg:viewBox="0 0 21600 21600" draw:type="{t}"{a}/>"#);
    }
    let (w, h) = (if w.is_finite() && w > 0.0 { w } else { 1.0 }, if h.is_finite() && h > 0.0 { h } else { 1.0 });
    let k = VIEW / w.max(h);
    let (vw, vh) = ((w * k).round().max(1.0), (h * k).round().max(1.0));
    let o = geom::outline(name, vw, vh, &[]);
    let (l, tt, r, b) = o.text;
    format!(
        r#"<draw:enhanced-geometry svg:viewBox="0 0 {} {}" draw:type="{t}"{a} draw:text-areas="{} {} {} {}" draw:enhanced-path="{}"/>"#,
        vw as i64,
        vh as i64,
        l.round() as i64,
        tt.round() as i64,
        r.round() as i64,
        b.round() as i64,
        enhanced_path(&o)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_types_carry_only_their_type() {
        assert_eq!(geometry_xml("rightArrow", 3.0, 1.0, false, false), r#"<draw:enhanced-geometry svg:viewBox="0 0 21600 21600" draw:type="right-arrow"/>"#);
        assert!(geometry_xml("star5", 1.0, 1.0, true, true).contains(r#"draw:mirror-horizontal="true" draw:mirror-vertical="true""#));
    }

    #[test]
    fn other_presets_carry_their_outline() {
        let x = geometry_xml("snip1Rect", 2.0, 1.0, false, false);
        assert!(x.contains(r#"draw:type="ooxml-snip1Rect""#), "{x}");
        assert!(x.contains(r#"svg:viewBox="0 0 21600 10800""#), "{x}");
        assert!(x.contains("draw:enhanced-path=\"M "), "{x}");
        assert!(x.ends_with(" N\"/>"), "{x}");
    }

    #[test]
    fn lines_have_no_fill() {
        let x = geometry_xml("bentConnector3", 1.0, 1.0, false, true);
        assert!(x.contains(r#"draw:enhanced-path="F "#), "{x}");
        assert!(x.contains("draw:mirror-vertical"), "{x}");
    }

    #[test]
    fn every_menu_shape_maps_back() {
        for (_, names) in geom::menu() {
            for n in names {
                let x = geometry_xml(n, 4.0, 3.0, false, false);
                let t = x.split("draw:type=\"").nth(1).unwrap().split('"').next().unwrap();
                assert_eq!(geom::from_odf(t), n, "{x}");
                if !odf_native(n) {
                    assert!(x.contains("draw:enhanced-path"), "{n}");
                }
            }
        }
    }
}
