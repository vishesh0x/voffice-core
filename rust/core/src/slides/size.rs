//! Slide size (aspect ratio): the presets office suites offer, and how objects move when the size changes.

use super::arrange::Rect;

/// One point in EMU (DrawingML units).
pub const EMU_PER_PT: f64 = 12700.0;

/// A named slide size in points (1/72 inch), with the PresentationML p:sldSz type.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SizePreset { pub id: &'static str, pub w_pt: f32, pub h_pt: f32, pub ooxml: &'static str }

/// The sizes offered in the app: widescreen 16:9 first (PowerPoint's default), standard 4:3, 16:10, A4 and Letter paper.
pub const PRESETS: [SizePreset; 6] = [
    SizePreset { id: "16:9", w_pt: 960.0, h_pt: 540.0, ooxml: "custom" },   // 13.333 x 7.5 in, what PowerPoint writes for "Widescreen"
    SizePreset { id: "4:3", w_pt: 720.0, h_pt: 540.0, ooxml: "screen4x3" },
    SizePreset { id: "16:10", w_pt: 720.0, h_pt: 450.0, ooxml: "screen16x10" },
    SizePreset { id: "16:9-screen", w_pt: 720.0, h_pt: 405.0, ooxml: "screen16x9" },
    SizePreset { id: "A4", w_pt: 780.0, h_pt: 540.0, ooxml: "A4" },
    SizePreset { id: "letter", w_pt: 720.0, h_pt: 540.0, ooxml: "letter" },
];

/// The preset with this id.
pub fn preset(id: &str) -> Option<SizePreset> { PRESETS.iter().copied().find(|p| p.id == id) }

/// The preset that matches a size (within half a point), if any. Letter and 4:3 have the same size; 4:3 is given.
pub fn match_size(w_pt: f32, h_pt: f32) -> Option<SizePreset> {
    PRESETS.iter().copied().find(|p| (p.w_pt - w_pt).abs() < 0.5 && (p.h_pt - h_pt).abs() < 0.5)
}

/// A short label for a size: "16:9", "4:3", or the ratio reduced (e.g. "3:2"), or "1.85:1" when there is no small ratio.
pub fn ratio_label(w_pt: f32, h_pt: f32) -> String {
    if w_pt <= 0.0 || h_pt <= 0.0 { return String::new() }
    let r = w_pt / h_pt;
    for (a, b) in [(16u32, 9u32), (16, 10), (4, 3)] { if (r - a as f32 / b as f32).abs() < 0.005 { return format!("{a}:{b}") } }
    for d in 1..=16u32 {
        let n = r * d as f32;
        if (n - n.round()).abs() < 0.02 && n.round() >= 1.0 { return format!("{}:{}", n.round() as u32, d) }
    }
    format!("{:.2}:1", r)
}

/// How objects are placed when the slide size changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// Objects keep their place relative to the slide and stretch with it.
    Stretch,
    /// Objects keep their shape and are scaled down or up so all of them fit; the content is centred (PowerPoint's "Ensure fit").
    Ensure,
    /// Objects keep their shape and are scaled to fill the new slide; some can go past the edges (PowerPoint's "Maximize").
    Maximize,
}

fn scale(old: (f32, f32), new: (f32, f32), fit: Fit) -> f32 {
    let (sx, sy) = (new.0 / old.0, new.1 / old.1);
    match fit { Fit::Stretch => 1.0, Fit::Ensure => sx.min(sy), Fit::Maximize => sx.max(sy) }
}

/// The new place of an object (fractions of the slide) after the slide goes from `old` to `new` (points).
pub fn rescale(r: Rect, old: (f32, f32), new: (f32, f32), fit: Fit) -> Rect {
    if fit == Fit::Stretch || old.0 <= 0.0 || old.1 <= 0.0 || new.0 <= 0.0 || new.1 <= 0.0 { return r }
    let s = scale(old, new, fit);
    let (ox, oy) = ((new.0 - old.0 * s) / 2.0, (new.1 - old.1 * s) / 2.0);
    Rect::new((r.x * old.0 * s + ox) / new.0, (r.y * old.1 * s + oy) / new.1, r.w * old.0 * s / new.0, r.h * old.1 * s / new.1)
}

/// The factor for font sizes and line widths when the slide size changes (1 when stretching).
pub fn font_scale(old: (f32, f32), new: (f32, f32), fit: Fit) -> f32 {
    if old.0 <= 0.0 || old.1 <= 0.0 { 1.0 } else { scale(old, new, fit) }
}

/// The p:sldSz element for a size.
pub fn sld_sz_xml(w_pt: f32, h_pt: f32) -> String {
    let t = match_size(w_pt, h_pt).map(|p| p.ooxml).unwrap_or("custom");
    let (cx, cy) = ((w_pt as f64 * EMU_PER_PT).round() as i64, (h_pt as f64 * EMU_PER_PT).round() as i64);
    if t == "custom" { format!("<p:sldSz cx=\"{cx}\" cy=\"{cy}\"/>") } else { format!("<p:sldSz cx=\"{cx}\" cy=\"{cy}\" type=\"{t}\"/>") }
}

/// The style:page-layout-properties attributes of an .odp slide size (fo:page-width, fo:page-height in cm, landscape).
pub fn odf_page_props(w_pt: f32, h_pt: f32) -> Vec<(String, String)> {
    let cm = |p: f32| format!("{:.3}cm", p / 72.0 * 2.54);
    vec![("fo:page-width".into(), cm(w_pt)), ("fo:page-height".into(), cm(h_pt)),
         ("style:print-orientation".into(), if w_pt >= h_pt { "landscape" } else { "portrait" }.into())]
}

#[cfg(test)]
mod tests {
    use super::*;
    fn near(a: f32, b: f32) -> bool { (a - b).abs() < 1e-4 }

    #[test]
    fn presets_and_labels() {
        assert_eq!(ratio_label(960.0, 540.0), "16:9");
        assert_eq!(ratio_label(720.0, 540.0), "4:3");
        assert_eq!(ratio_label(720.0, 450.0), "16:10");
        assert_eq!(ratio_label(720.0, 480.0), "3:2");
        assert_eq!(ratio_label(1000.0, 540.0), "1.85:1");
        assert_eq!(match_size(720.0, 540.0).unwrap().id, "4:3");
        assert_eq!(preset("A4").unwrap().w_pt, 780.0);
        assert!(match_size(100.0, 100.0).is_none());
    }

    #[test]
    fn rescale_modes() {
        let r = Rect::new(0.0, 0.0, 1.0, 1.0);
        assert_eq!(rescale(r, (960.0, 540.0), (720.0, 540.0), Fit::Stretch), r);
        // Ensure fit: 16:9 content in 4:3 keeps its shape and is centred down the slide.
        let e = rescale(r, (960.0, 540.0), (720.0, 540.0), Fit::Ensure);
        assert!(near(e.x, 0.0) && near(e.w, 1.0) && near(e.h, 0.75) && near(e.y, 0.125));
        // Maximize: fills the height, goes past the sides.
        let m = rescale(r, (960.0, 540.0), (720.0, 540.0), Fit::Maximize);
        assert!(near(m.h, 1.0) && m.w > 1.0 && m.x < 0.0);
        assert!(near(font_scale((960.0, 540.0), (720.0, 540.0), Fit::Ensure), 0.75));
        assert!(near(font_scale((960.0, 540.0), (720.0, 540.0), Fit::Stretch), 1.0));
    }

    #[test]
    fn xml() {
        assert_eq!(sld_sz_xml(960.0, 540.0), "<p:sldSz cx=\"12192000\" cy=\"6858000\"/>");
        assert_eq!(sld_sz_xml(720.0, 540.0), "<p:sldSz cx=\"9144000\" cy=\"6858000\" type=\"screen4x3\"/>");
        let p = odf_page_props(960.0, 540.0);
        assert_eq!(p[0].1, "33.867cm");
        assert_eq!(p[2].1, "landscape");
    }
}
