//! The `.pptx` codec: a port of the Kotlin `Pptx` / `PptxReader` / `PptxDoc`
//! (`shared/.../office/Pptx.kt`, `PptxPart2.kt`, `PptxPart3.kt`, `PptxRead.kt`, with `SlideFx.kt` /
//! `SlideLook.kt` replaced by direct calls into [`super::fx`] / [`super::style`] / [`super::theme`]).
//!
//! [`read`] and [`PptxDoc::deck`] read a slide the way PowerPoint lays it out: a slide only stores what
//! differs from its slide layout, and the layout only what differs from the slide master. Positions, font
//! sizes, alignment, bullets, vertical anchoring, colours (through the theme) and backgrounds are looked up
//! along slide -> layout -> master -> master text styles, and the artwork of the master and layout (bands,
//! logos, shapes) is drawn under the slide's own shapes. Tables are drawn as grids (with their table
//! style's fills) and charts from their cached values.
//!
//! [`PptxDoc`] edits the original package in place: text, slide order, objects, tables, charts, media,
//! connectors, animations and the rest are applied to the original XML parts, so masters, layouts, themes,
//! notes, comments, ink and untouched parts of the source file survive a save. [`write_deck`] is the
//! from-scratch writer (`Pptx.write`) for a deck built in the app.
//!
//! Positions and sizes are fractions of the slide; colours are ARGB `i32`. A line's `ref_id` names its
//! paragraph inside the editor (the Kotlin `SLine.ref` node): ids are handed out by `deck()` and stay
//! valid for the life of the editor, resolving by slide part + shape id + paragraph index.

use super::arrange::{self, Rect as ARect, ZMove};
use super::fx::{self, Anim, EffectClass, Transition, Trigger};
use super::layout::{self, LayoutBox, Role};
use super::model::{sanitize, sanitize_objects, MAX_GROUP_DEPTH, 
    connectors, effects, media, read_entries, set_entry, write_entries, Caps, Deck, DeckEditor,
    Entries, ImageInput, LineFmt, Picture, SChart, SConnector, SCrop, SLine, SMedia, SObject, SShape, SlideM,
};
use super::size::{self, Fit};
use super::style::{self, Fill, Line as StyleLine, ShapeStyle};
use super::theme::{self, ColorScheme, Theme};
use crate::xml::{self, esc, Node};
use std::collections::{HashMap, HashSet};

const NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";
const HDR: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
const EMU: f32 = 12700.0;
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL_TYPE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

// ------------------------------------------------------------------ small helpers

fn parse_frag(s: &str) -> Node {
    xml::parse(s.as_bytes()).unwrap_or_default()
}
fn node_xml(n: &Node) -> String {
    let mut s = String::new();
    n.to_xml(&mut s);
    s
}
/// An XML part as written back: the declaration, a newline, then the element (the Kotlin `head`).
fn head(n: &Node) -> String {
    format!("{HDR}\n{}", node_xml(n))
}
fn hex(c: i32) -> String {
    format!("{:06X}", c & 0xFF_FFFF)
}
fn attr_f(n: &Node, k: &str) -> Option<f32> {
    n.attr(k).and_then(ooxml_num)
}
/// A number as OOXML writes it. Transitional files use plain numbers (EMU, 1/1000 %). Strict files may also write a
/// measure with its unit ("1in", "2.54cm", "12pt": ST_UniversalMeasure, given here in EMU) or a percentage
/// ("62.5%": given in 1/1000 %, the transitional unit). Before, such a shape was dropped.
fn ooxml_num(v: &str) -> Option<f32> {
    let v = v.trim();
    if let Ok(f) = v.parse::<f32>() {
        return Some(f);
    }
    if let Some(p) = v.strip_suffix('%') {
        return p.trim().parse::<f32>().ok().map(|f| f * 1000.0);
    }
    let (n, emu_per) = [("mm", 36_000.0), ("cm", 360_000.0), ("in", 914_400.0), ("pt", 12_700.0), ("pc", 152_400.0), ("pi", 152_400.0)]
        .iter()
        .find_map(|(u, e)| v.strip_suffix(u).map(|n| (n, *e)))?;
    n.trim().parse::<f32>().ok().map(|f| f * emu_per)
}
fn attr_i(n: &Node, k: &str) -> Option<i32> {
    n.attr(k).and_then(|v| v.parse().ok())
}
fn first_all<'a>(n: &'a Node, name: &str) -> Option<&'a Node> {
    n.all(name).into_iter().next()
}
fn set_node_text(n: &mut Node, t: &str) {
    n.text = t.to_string();
    n.order = if t.is_empty() { Vec::new() } else { vec![xml::Item::Text(t.to_string())] };
}
fn walk_mut(n: &mut Node, f: &mut impl FnMut(&mut Node)) {
    f(n);
    for c in &mut n.children {
        walk_mut(c, f);
    }
}
fn walk_ref<'a>(n: &'a Node, f: &mut impl FnMut(&'a Node)) {
    f(n);
    for c in &n.children {
        walk_ref(c, f);
    }
}
/// Kotlin `substringBeforeLast(d)`: the whole string when `d` is absent.
fn before_last<'a>(s: &'a str, d: char) -> &'a str {
    s.rfind(d).map_or(s, |i| &s[..i])
}
/// Kotlin `substringAfterLast(d)`: the whole string when `d` is absent.
fn after_last<'a>(s: &'a str, d: char) -> &'a str {
    s.rfind(d).map_or(s, |i| &s[i + d.len_utf8()..])
}
fn rel_key_of(key: &str) -> String {
    format!("{}/_rels/{}.rels", before_last(key, '/'), after_last(key, '/'))
}
/// Resolves a relationship target against the folder of `base`
/// ("../media/a.png" from ppt/slides/slide1.xml -> ppt/media/a.png).
fn resolve(base: &str, target: &str) -> String {
    if let Some(t) = target.strip_prefix('/') {
        return t.to_string();
    }
    let mut parts: Vec<&str> = before_last(base, '/').split('/').filter(|s| !s.is_empty()).collect();
    for seg in target.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}
fn entry<'a>(entries: &'a Entries, name: &str) -> Option<&'a [u8]> {
    match entries.iter().find(|(n, _)| n == name) {
        Some((_, b)) => Some(b.as_slice()),
        None => loose_entry(entries, name).map(|i| entries[i].1.as_slice()),
    }
}
/// A part name as other producers may write it, made comparable: "\\" as "/", "%20" decoded, "." and ".." resolved,
/// no leading "/", lower case. Office itself treats part names this way (they are URIs and case-insensitive).
fn loose_name(name: &str) -> String {
    let name = name.replace('\\', "/");
    let bytes = name.as_bytes();
    let mut dec = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(v) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                dec.push(v);
                i += 3;
                continue;
            }
        }
        dec.push(bytes[i]);
        i += 1;
    }
    let dec = String::from_utf8_lossy(&dec).to_lowercase();
    let mut parts: Vec<&str> = Vec::new();
    for seg in dec.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}
/// The index of the part that `name` means when no part has exactly that name (see [loose_name]).
fn loose_entry(entries: &Entries, name: &str) -> Option<usize> {
    let want = loose_name(name);
    if want.is_empty() {
        return None;
    }
    // Only names that end the same way are compared in full: this runs for every part that is looked up and absent.
    let last = want.rsplit('/').next().unwrap_or(&want).as_bytes();
    entries.iter().position(|(n, _)| {
        let b = n.as_bytes();
        b.len() >= last.len() && b[b.len() - last.len()..].eq_ignore_ascii_case(last) && loose_name(n) == want
    })
}
/// The real name of the part that `name` means, so that a save replaces it instead of adding a second copy.
fn real_name(entries: &Entries, name: &str) -> Option<String> {
    if entries.iter().any(|(n, _)| n == name) {
        return Some(name.to_string());
    }
    loose_entry(entries, name).map(|i| entries[i].0.clone())
}
fn remove_entry(entries: &mut Entries, name: &str) {
    entries.retain(|(n, _)| n != name);
}
/// The largest N in part names `prefix` + N + `suffix` (the Kotlin numbering regexes), or 0.
fn max_numbered(entries: &Entries, prefix: &str, suffix: &str) -> i32 {
    let mut best = 0;
    for (name, _) in entries {
        if let Some(rest) = name.strip_prefix(prefix).and_then(|r| r.strip_suffix(suffix)) {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                best = best.max(rest.parse().unwrap_or(0));
            }
        }
    }
    best
}
/// The largest N in `ppt/media/imageN.<ext>` (the Kotlin `image(\d+)\.\w+`).
fn max_image_number(entries: &Entries) -> i32 {
    let mut best = 0;
    for (name, _) in entries {
        if let Some(rest) = name.strip_prefix("ppt/media/image") {
            if let Some((num, ext)) = rest.split_once('.') {
                if !num.is_empty()
                    && num.bytes().all(|b| b.is_ascii_digit())
                    && !ext.is_empty()
                    && ext.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    best = best.max(num.parse().unwrap_or(0));
                }
            }
        }
    }
    best
}
/// The largest N in `ppt/media/mediaN.<anything>`.
fn max_media_number(entries: &Entries) -> i32 {
    let mut best = 0;
    for (name, _) in entries {
        if let Some(rest) = name.strip_prefix("ppt/media/media") {
            if let Some((num, ext)) = rest.split_once('.') {
                if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) && !ext.is_empty() {
                    best = best.max(num.parse().unwrap_or(0));
                }
            }
        }
    }
    best
}
fn ct_add(entries: &mut Entries, part: &str, content_type: &str) {
    if let Some(b) = entry(entries, "[Content_Types].xml").map(|b| b.to_vec()) {
        if let Ok(mut ct) = xml::parse(&b) {
            if !ct.children.iter().any(|c| c.attr("PartName") == Some(&format!("/{part}"))) {
                ct.children.push(Node::new("Override", &[("PartName", &format!("/{part}")), ("ContentType", content_type)]));
            }
            set_entry(entries, "[Content_Types].xml", head(&ct).into_bytes());
        }
    }
}
fn ct_add_default(entries: &mut Entries, ext: &str, content_type: &str) {
    if let Some(b) = entry(entries, "[Content_Types].xml").map(|b| b.to_vec()) {
        if let Ok(mut ct) = xml::parse(&b) {
            if !ct.children.iter().any(|c| c.name == "Default" && c.attr("Extension") == Some(ext)) {
                ct.insert(0, Node::new("Default", &[("Extension", ext), ("ContentType", content_type)]));
            }
            set_entry(entries, "[Content_Types].xml", head(&ct).into_bytes());
        }
    }
}
/// Kotlin `Double.toString` closely enough for chart caches and the embedded sheet.
fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{v}");
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}
fn col_name(col: i32) -> String {
    // 1 = A, 27 = AA (the embedded sheet's columns)
    let mut c = col;
    let mut sb = String::new();
    while c > 0 {
        sb.push((b'A' + ((c - 1) % 26) as u8) as char);
        c = (c - 1) / 26;
    }
    sb.chars().rev().collect()
}
fn line_end(e: Option<&Node>) -> i32 {
    match e.and_then(|n| n.attr("type")) {
        Some("triangle") => 1,
        Some("stealth") => 2,
        Some("diamond") => 3,
        Some("oval") => 4,
        Some("arrow") => 5,
        _ => 0,
    }
}
fn rgb_of(n: Option<&Node>) -> Option<i32> {
    let v = n?.child("a:srgbClr")?.attr("val")?;
    i64::from_str_radix(v, 16).ok().map(|x| (0xFF00_0000i64 | x) as i32)
}
fn hex_color(v: &str) -> Option<i32> {
    i64::from_str_radix(v, 16).ok().map(|x| (0xFF00_0000i64 | x) as i32)
}

// ------------------------------------------------------------------ paragraph references

#[derive(Clone)]
struct RefLoc {
    slide_key: String,
    shape_id: Option<i32>,
    /// Which shape with that id, in document order (ids are unique in a well-formed file).
    occ: usize,
    /// Index among the shape's `a:p` paragraphs.
    para: usize,
}

#[derive(Default)]
struct RefRegistry {
    next: i64,
    map: HashMap<i64, RefLoc>,
}

impl RefRegistry {
    fn assign(&mut self, loc: RefLoc) -> i64 {
        self.next += 1;
        self.map.insert(self.next, loc);
        self.next
    }
}

// ------------------------------------------------------------------ the reader

#[derive(Clone)]
struct Rel {
    id: String,
    ty: String,
    target: String,
}

#[derive(Clone, Default)]
struct ThemeInfo {
    scheme: HashMap<String, i32>,
    map: HashMap<String, String>,
}

impl ThemeInfo {
    /// The scheme as a Rust [`ColorScheme`] for the style reader; the Office scheme when a slot is
    /// missing (the Kotlin `SlideLook.slotsOf` gives an empty list then, which the core reads as Office).
    fn color_scheme(&self) -> ColorScheme {
        let mut slots = [0u32; 12];
        for (i, name) in theme::SLOT_NAMES.iter().enumerate() {
            match self.scheme.get(*name) {
                Some(c) => slots[i] = *c as u32,
                None => return theme::builtin().swap_remove(0).colors,
            }
        }
        ColorScheme::from_slots("", slots)
    }
}

const PRESET_COLORS: &[(&str, i32)] = &[
    ("black", 0xFF00_0000u32 as i32),
    ("white", -1),
    ("red", 0xFFFF_0000u32 as i32),
    ("green", 0xFF00_8000u32 as i32),
    ("blue", 0xFF00_00FFu32 as i32),
    ("yellow", 0xFFFF_FF00u32 as i32),
    ("gray", 0xFF80_8080u32 as i32),
    ("grey", 0xFF80_8080u32 as i32),
    ("orange", 0xFFFF_A500u32 as i32),
];

/// RGB <-> HSL, the same conversion as AndroidX ColorUtils (h 0..360, s and l 0..1; alpha kept opaque).
fn hsl_from_color(c: i32) -> (f32, f32, f32) {
    let r = ((c >> 16) & 0xFF) as f32 / 255.0;
    let g = ((c >> 8) & 0xFF) as f32 / 255.0;
    let b = (c & 0xFF) as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let l = (max + min) / 2.0;
    let (mut h, s) = if max == min {
        (0.0, 0.0)
    } else {
        let h = if max == r {
            ((g - b) / d) % 6.0
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (h, d / (1.0 - (2.0 * l - 1.0).abs()))
    };
    h = (h * 60.0) % 360.0;
    if h < 0.0 {
        h += 360.0;
    }
    (h.clamp(0.0, 360.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}
fn hsl_to_color(h: f32, s: f32, l: f32) -> i32 {
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let m = l - 0.5 * c;
    let x = c * (1.0 - ((h / 60.0 % 2.0) - 1.0).abs());
    let (r, g, b) = match (h as i32) / 60 {
        0 => (c + m, x + m, m),
        1 => (x + m, c + m, m),
        2 => (m, c + m, x + m),
        3 => (m, x + m, c + m),
        4 => (x + m, m, c + m),
        _ => (c + m, m, x + m),
    };
    let ch = |v: f32| ((v * 255.0).round() as i32).clamp(0, 255);
    (0xFF << 24) | (ch(r) << 16) | (ch(g) << 8) | ch(b)
}
fn mix_color(a: i32, b: i32, t: f32) -> i32 {
    let ch = |x: i32, sh: i32| (x >> sh) & 255;
    let m = |sh: i32| (ch(a, sh) as f32 + (ch(b, sh) - ch(a, sh)) as f32 * t) as i32;
    let m = |sh: i32| m(sh).clamp(0, 255);
    (0xFF << 24) | (m(16) << 16) | (m(8) << 8) | m(0)
}

/// A colour element (srgbClr, schemeClr, sysClr, prstClr) with its lumMod / lumOff / tint / shade
/// modifiers applied.
fn color_el(e: &Node, th: &ThemeInfo, ph: Option<i32>) -> Option<i32> {
    let mut c = match e.name.as_str() {
        "a:srgbClr" => e.attr("val").and_then(hex_color),
        "a:sysClr" => hex_color(e.attr("lastClr").unwrap_or(if e.attr("val") == Some("window") { "FFFFFF" } else { "000000" })),
        "a:prstClr" => e.attr("val").and_then(|v| PRESET_COLORS.iter().find(|(n, _)| *n == v).map(|(_, c)| *c)),
        "a:schemeClr" => e.attr("val").and_then(|v| {
            if v == "phClr" {
                ph
            } else {
                th.scheme.get(th.map.get(v).map_or(v, |s| s.as_str())).copied().or_else(|| th.scheme.get(v).copied())
            }
        }),
        _ => None,
    }?;
    for m in &e.children {
        let Some(v) = attr_f(m, "val").map(|v| v / 100000.0) else { continue };
        c = match m.name.as_str() {
            "a:lumMod" => {
                let (h, s, l) = hsl_from_color(c);
                hsl_to_color(h, s, l * v)
            }
            "a:lumOff" => {
                let (h, s, l) = hsl_from_color(c);
                hsl_to_color(h, s, (l + v).min(1.0))
            }
            "a:tint" => mix_color(c, -1, 1.0 - v),
            "a:shade" => mix_color(c, 0xFF00_0000u32 as i32, 1.0 - v),
            _ => c,
        };
    }
    Some(c)
}

/// The colour of a fill container (spPr, a:ln, rPr, bgPr...): solid, first gradient stop, or null for
/// none / not set.
fn fill_color_of(n: Option<&Node>, th: &ThemeInfo) -> Option<i32> {
    let n = n?;
    if let Some(c) = n.child("a:solidFill").and_then(|f| f.children.first()) {
        return color_el(c, th, None);
    }
    if let Some(c) = n.child("a:gradFill").and_then(|g| first_all(g, "a:gs")).and_then(|gs| gs.children.first()) {
        return color_el(c, th, None);
    }
    None
}
fn has_fill_spec(n: Option<&Node>) -> bool {
    n.is_some_and(|n| {
        ["a:solidFill", "a:gradFill", "a:noFill", "a:blipFill", "a:pattFill"].iter().any(|t| n.child(t).is_some())
    })
}

/// Alternative text of a shape: p:cNvPr descr (PowerPoint's alt text), else its title.
fn alt_of(n: &Node) -> Option<String> {
    let c = first_all(n, "p:cNvPr")?;
    c.attr("descr").or_else(|| c.attr("title")).filter(|t| !t.trim().is_empty()).map(|t| t.to_string())
}
/// The geometry of a shape from its spPr: the preset's name (a:prstGeom), or its own outline (a:custGeom) as a
/// [`geom::CUSTOM`] name, so that it is drawn as it is and not as a box. A custom outline that cannot be read is "rect".
fn geom_of(sp_pr: Option<&Node>) -> String {
    let Some(sp_pr) = sp_pr else { return "rect".into() };
    if let Some(p) = sp_pr.child("a:prstGeom").and_then(|g| g.attr("prst")) {
        return p.to_string();
    }
    let Some(cg) = sp_pr.child("a:custGeom") else { return "rect".into() };
    let ext = sp_pr.child("a:xfrm").and_then(|x| x.child("a:ext"));
    let (ew, eh) = (ext.and_then(|e| attr_f(e, "cx")).unwrap_or(0.0), ext.and_then(|e| attr_f(e, "cy")).unwrap_or(0.0));
    custom_geom(cg, ew, eh).unwrap_or_else(|| "rect".into())
}

/// A custom geometry's paths as a [`geom::CUSTOM`] name; `ew` x `eh` is the shape's size in EMU (the paths' own size when they
/// give none). Values may be numbers or guides of the form "val N"; other formulas are not read (None: drawn as a box).
fn custom_geom(cg: &Node, ew: f32, eh: f32) -> Option<String> {
    use super::geom::{PathCmd, SubPath};
    let mut guides: HashMap<String, f32> = HashMap::new();
    for list in ["a:avLst", "a:gdLst"] {
        for gd in cg.child(list).into_iter().flat_map(|l| l.kids("a:gd")) {
            let f = gd.attr("fmla").unwrap_or("");
            if let (Some(n), Some(v)) = (gd.attr("name"), f.strip_prefix("val ").and_then(|v| v.trim().parse::<f32>().ok())) {
                guides.insert(n.to_string(), v);
            }
        }
    }
    let val = |s: Option<&str>| -> Option<f32> {
        let s = s?.trim();
        s.parse::<f32>().ok().or_else(|| guides.get(s).copied()).filter(|v| v.is_finite())
    };
    let mut parts = Vec::new();
    for path in cg.child("a:pathLst")?.kids("a:path") {
        let pw = val(path.attr("w")).filter(|v| *v > 0.0).unwrap_or(ew);
        let ph = val(path.attr("h")).filter(|v| *v > 0.0).unwrap_or(eh);
        if pw <= 0.0 || ph <= 0.0 {
            return None;
        }
        let pt = |n: &Node| -> Option<(f32, f32)> { Some((val(n.attr("x"))?, val(n.attr("y"))?)) };
        let mut cmds = Vec::new();
        let mut cur = (0.0f32, 0.0f32);
        let mut start = cur;
        for c in &path.children {
            let pts: Vec<&Node> = c.kids("a:pt").collect();
            match c.name.as_str() {
                "a:moveTo" => {
                    cur = pt(pts.first()?)?;
                    start = cur;
                    cmds.push(PathCmd::Move(cur.0 / pw, cur.1 / ph));
                }
                "a:lnTo" => {
                    cur = pt(pts.first()?)?;
                    cmds.push(PathCmd::Line(cur.0 / pw, cur.1 / ph));
                }
                "a:cubicBezTo" if pts.len() >= 3 => {
                    let (a, b, e) = (pt(pts[0])?, pt(pts[1])?, pt(pts[2])?);
                    cur = e;
                    cmds.push(PathCmd::Cubic(a.0 / pw, a.1 / ph, b.0 / pw, b.1 / ph, e.0 / pw, e.1 / ph));
                }
                "a:quadBezTo" if pts.len() >= 2 => {
                    let (a, e) = (pt(pts[0])?, pt(pts[1])?);
                    cur = e;
                    cmds.push(PathCmd::Quad(a.0 / pw, a.1 / ph, e.0 / pw, e.1 / ph));
                }
                "a:arcTo" => {
                    let (wr, hr) = (val(c.attr("wR"))?, val(c.attr("hR"))?);
                    let (st, sw) = (val(c.attr("stAng"))? / 60000.0, val(c.attr("swAng"))? / 60000.0);
                    if wr <= 0.0 || hr <= 0.0 || sw == 0.0 {
                        continue;
                    }
                    let (curves, end) = super::geom::arc_cubics(cur, wr, hr, st, sw);
                    for k in curves {
                        if let PathCmd::Cubic(a, b, c2, d, e, f) = k {
                            cmds.push(PathCmd::Cubic(a / pw, b / ph, c2 / pw, d / ph, e / pw, f / ph));
                        }
                    }
                    cur = end;
                }
                "a:close" => {
                    cmds.push(PathCmd::Close);
                    cur = start;
                }
                _ => {}
            }
            if cmds.len() > 100_000 {
                return None;
            }
        }
        let fill = path.attr("fill") != Some("none");
        let stroke = !matches!(path.attr("stroke"), Some("0") | Some("false"));
        if !cmds.is_empty() {
            parts.push(SubPath { cmds, fill, stroke, shade: 0 });
        }
    }
    (!parts.is_empty()).then(|| super::geom::custom_spec(&parts))
}

/// How opaque a picture is drawn: a:alphaModFix amt in its a:blip, in 100000ths (1 when it has none).
fn opacity_of_fill(bf: &Node) -> f32 {
    bf.child("a:blip").and_then(|b| b.child("a:alphaModFix")).and_then(|a| attr_f(a, "amt")).map_or(1.0, |v| (v / 100000.0).clamp(0.0, 1.0))
}
/// How a picture fill is cropped: its a:srcRect.
fn crop_of_fill(bf: &Node) -> Option<SCrop> {
    let r = bf.child("a:srcRect")?;
    let v = |k: &str| attr_f(r, k).unwrap_or(0.0) / 100000.0;
    let crop = SCrop { left: v("l"), top: v("t"), right: v("r"), bottom: v("b") };
    (!crop.is_empty()).then_some(crop)
}
/// How a picture is cropped: a:srcRect in 100000ths of the whole picture.
fn crop_of_node(n: &Node) -> Option<SCrop> {
    let r = n.child("p:blipFill")?.child("a:srcRect")?;
    let v = |k: &str| attr_f(r, k).unwrap_or(0.0) / 100000.0;
    let crop = SCrop { left: v("l"), top: v("t"), right: v("r"), bottom: v("b") };
    (!crop.is_empty()).then_some(crop)
}
/// What a connector shape is attached to (a:stCxn / a:endCxn in p:cNvCxnSpPr), or null for other shapes.
fn connector_of_node(n: &Node) -> Option<SConnector> {
    if n.name != "p:cxnSp" {
        return None;
    }
    let Some(pr) = n.child("p:nvCxnSpPr").and_then(|p| p.child("p:cNvCxnSpPr")) else {
        return Some(SConnector::default());
    };
    let end = |tag: &str| -> (Option<i32>, i32) {
        match pr.child(tag) {
            Some(e) => (attr_i(e, "id"), connectors::side_of(attr_i(e, "idx").unwrap_or(3))),
            None => (None, 1), // Sides.RIGHT
        }
    };
    let (sid, s_side) = end("a:stCxn");
    let (eid, e_side) = end("a:endCxn");
    Some(SConnector {
        start_id: sid,
        start_side: if sid.is_none() { 1 } else { s_side },
        end_id: eid,
        end_side: if eid.is_none() { 3 } else { e_side },
    })
}

/// Shape id -> the click (1, 2...) on which an entrance effect shows it, from the slide's main animation
/// sequence. Effects that start with or after the previous one belong to the same click.
fn click_builds(root: &Node) -> HashMap<i32, (i32, i32)> {
    let mut out = HashMap::new();
    let Some(main) = root.child("p:timing").and_then(|t| t.all("p:cTn").into_iter().find(|c| c.attr("nodeType") == Some("mainSeq"))) else {
        return out;
    };
    if let Some(lst) = main.child("p:childTnLst") {
        for (i, click) in lst.kids("p:par").enumerate() {
            for eff in click.all("p:cTn").into_iter().filter(|c| c.attr("presetClass") == Some("entr")) {
                for t in eff.all("p:spTgt") {
                    if let Some(id) = attr_i(t, "spid") {
                        out.entry(id).or_insert((i as i32 + 1, effects::from_pptx(attr_i(eff, "presetID"))));
                    }
                }
            }
        }
    }
    out
}

/// A chart part read from its cached values.
fn chart_of_node(root: &Node) -> Option<SChart> {
    let plot = first_all(root, "c:plotArea")?;
    let (kind, node) = plot.children.iter().find_map(|ch| match ch.name.as_str() {
        "c:barChart" | "c:bar3DChart" => Some((if ch.child("c:barDir").and_then(|d| d.attr("val")) == Some("bar") { 1 } else { 0 }, ch)),
        "c:lineChart" | "c:line3DChart" | "c:areaChart" => Some((2, ch)),
        "c:pieChart" | "c:pie3DChart" | "c:doughnutChart" => Some((3, ch)),
        _ => None,
    })?;
    fn pts(n: Option<&Node>) -> Vec<String> {
        let Some(n) = n else { return Vec::new() };
        let mut v: Vec<&Node> = n.all("c:pt");
        v.sort_by_key(|p| attr_i(p, "idx").unwrap_or(0));
        v.iter().map(|p| p.child("c:v").map_or(String::new(), |v| v.text.clone())).collect()
    }
    let sers: Vec<&Node> = node.kids("c:ser").collect();
    if sers.is_empty() {
        return None;
    }
    let cats = pts(sers[0].child("c:cat"));
    let series = sers
        .iter()
        .map(|s| {
            (
                pts(s.child("c:tx")).into_iter().next().unwrap_or_default(),
                pts(s.child("c:val")).iter().map(|v| v.parse().unwrap_or(0.0)).collect(),
            )
        })
        .collect();
    let title = first_all(root, "c:title").map_or(String::new(), |t| t.all("a:t").iter().map(|x| x.text.as_str()).collect());
    Some(SChart { kind, categories: cats, series, title })
}

#[derive(Clone, Copy)]
struct Xf {
    ox: f32,
    oy: f32,
    sx: f32,
    sy: f32,
}
impl Xf {
    fn x(&self, v: f32) -> f32 {
        self.ox + v * self.sx
    }
    fn y(&self, v: f32) -> f32 {
        self.oy + v * self.sy
    }
}
const IDENTITY: Xf = Xf { ox: 0.0, oy: 0.0, sx: 1.0, sy: 1.0 };

#[derive(Clone)]
struct Ph {
    ty: String,
    idx: Option<String>,
}
fn ph_of(sp: &Node) -> Option<Ph> {
    for holder in ["p:nvSpPr", "p:nvPicPr"] {
        if let Some(ph) = sp.child(holder).and_then(|h| h.child("p:nvPr")).and_then(|p| p.child("p:ph")) {
            return Some(Ph { ty: ph.attr("type").unwrap_or("body").to_string(), idx: ph.attr("idx").map(|s| s.to_string()) });
        }
    }
    None
}
fn norm_ph(t: &str) -> &str {
    match t {
        "ctrTitle" => "title",
        "subTitle" | "obj" | "body" => "body",
        other => other,
    }
}
fn find_ph(tree: Option<&Node>, ph: &Ph, by_idx: bool) -> Option<Node> {
    let sps = tree?.all("p:sp");
    if by_idx {
        if let Some(idx) = &ph.idx {
            if let Some(s) = sps.iter().find(|s| ph_of(s).and_then(|p| p.idx).as_deref() == Some(idx.as_str())) {
                return Some((*s).clone());
            }
        }
    }
    sps.iter()
        .find(|s| ph_of(s).is_some_and(|p| p.ty == ph.ty))
        .or_else(|| sps.iter().find(|s| ph_of(s).is_some_and(|p| norm_ph(&p.ty) == norm_ph(&ph.ty))))
        .map(|s| (*s).clone())
}

struct Ctx {
    th: ThemeInfo,
    chain: Vec<Node>,
    tx_style: Option<Node>,
    is_title: bool,
    is_ph: bool,
    style_node: Option<Node>,
    artwork: bool,
}

enum TreeMode<'a> {
    Artwork,
    Slide { layout_tree: Option<&'a Node>, master_tree: Option<&'a Node>, master_tx: Option<&'a Node> },
}

struct Reader<'a> {
    entries: &'a Entries,
    w_e: f32,
    h_e: f32,
    imgs: &'a mut HashMap<String, Option<Picture>>,
    xml_cache: HashMap<String, Option<Node>>,
    rel_cache: HashMap<String, Vec<Rel>>,
    refs: Option<&'a mut RefRegistry>,
    cur_slide: String,
    /// Shape node address -> (cNvPr id, occurrence among shapes with that id) on the current slide.
    ptr_map: HashMap<usize, (Option<i32>, usize)>,
    /// Groups inside groups being read now (see MAX_GROUP_DEPTH).
    group_depth: usize,
    /// The picture fill (a:blipFill) of the shape about to be read, with its crop and opacity.
    pic_fill: Option<(Picture, Option<SCrop>, f32)>,
}

impl<'a> Reader<'a> {
    fn new(
        entries: &'a Entries,
        w_e: f32,
        h_e: f32,
        imgs: &'a mut HashMap<String, Option<Picture>>,
        refs: Option<&'a mut RefRegistry>,
    ) -> Reader<'a> {
        Reader {
            entries,
            w_e,
            h_e,
            imgs,
            xml_cache: HashMap::new(),
            rel_cache: HashMap::new(),
            refs,
            cur_slide: String::new(),
            ptr_map: HashMap::new(),
            group_depth: 0,
            pic_fill: None,
        }
    }

    fn xml(&mut self, key: Option<&str>) -> Option<Node> {
        let key = key?;
        if !self.xml_cache.contains_key(key) {
            let parsed = entry(self.entries, key).and_then(|b| xml::parse_lenient(b).ok()).map(canonical_prefixes);
            self.xml_cache.insert(key.to_string(), parsed);
        }
        self.xml_cache.get(key).cloned().flatten()
    }

    fn rels(&mut self, part: &str) -> Vec<Rel> {
        if !self.rel_cache.contains_key(part) {
            let rels = self
                .xml(Some(&rel_key_of(part)))
                .map(|root| {
                    root.kids("Relationship")
                        .filter_map(|r| {
                            let id = r.attr("Id")?;
                            let target = r.attr("Target")?;
                            if r.attr("TargetMode") == Some("External") {
                                None
                            } else {
                                Some(Rel { id: id.into(), ty: r.attr("Type").unwrap_or("").into(), target: resolve(part, target) })
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.rel_cache.insert(part.to_string(), rels);
        }
        self.rel_cache.get(part).cloned().unwrap_or_default()
    }
    fn rel_target(&mut self, part: &str, id: Option<&str>) -> Option<String> {
        let id = id?;
        self.rels(part).into_iter().find(|r| r.id == id).map(|r| r.target)
    }
    fn rel_of_type(&mut self, part: &str, ty: &str) -> Option<String> {
        self.rels(part).into_iter().find(|r| r.ty.ends_with(&format!("/{ty}"))).map(|r| r.target)
    }

    fn theme_for(&mut self, master_key: Option<&str>) -> ThemeInfo {
        let master = self.xml(master_key);
        let theme_key = master_key.and_then(|k| self.rel_of_type(k, "theme"));
        let theme = self.xml(theme_key.as_deref());
        let mut scheme: HashMap<String, i32> = HashMap::new();
        if let Some(clr) = theme.as_ref().and_then(|t| first_all(t, "a:clrScheme")) {
            for c in &clr.children {
                let name = after_last(&c.name, ':').to_string();
                let v = c
                    .child("a:srgbClr")
                    .and_then(|n| n.attr("val"))
                    .or_else(|| c.child("a:sysClr").and_then(|n| n.attr("lastClr").or(Some(if n.attr("val") == Some("window") { "FFFFFF" } else { "000000" }))));
                if let Some(col) = v.and_then(hex_color) {
                    scheme.insert(name, col);
                }
            }
        }
        if scheme.is_empty() {
            for (k, v) in [
                ("dk1", 0xFF00_0000u32 as i32),
                ("lt1", -1),
                ("dk2", 0xFF44_546Au32 as i32),
                ("lt2", 0xFFE7_E6E6u32 as i32),
                ("accent1", 0xFF44_72C4u32 as i32),
                ("accent2", 0xFFED_7D31u32 as i32),
                ("accent3", 0xFFA5_A5A5u32 as i32),
                ("accent4", 0xFFFF_C000u32 as i32),
                ("accent5", 0xFF5B_9BD5u32 as i32),
                ("accent6", 0xFF70_AD47u32 as i32),
            ] {
                scheme.insert(k.into(), v);
            }
        }
        let map = master
            .as_ref()
            .and_then(|m| first_all(m, "p:clrMap"))
            .map(|n| n.attrs.iter().cloned().collect())
            .unwrap_or_else(|| {
                [("bg1", "lt1"), ("tx1", "dk1"), ("bg2", "lt2"), ("tx2", "dk2")]
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect()
            });
        ThemeInfo { scheme, map }
    }

    fn picture(&mut self, part: &str, rid: Option<&str>) -> Option<Picture> {
        let target = self.rel_target(part, rid)?;
        if !self.imgs.contains_key(&target) {
            // EMF / WMF / SVG: no size, not drawn
            let pic = entry(self.entries, &target).and_then(|b| Picture::of(b.to_vec()));
            self.imgs.insert(target.clone(), pic);
        }
        self.imgs.get(&target).cloned().flatten()
    }

    /// Embedded audio/video of a picture shape: a:videoFile / a:audioFile in its p:nvPr (PowerPoint also
    /// names the same part in a p14:media extension), resolved through the slide's relationships.
    fn media_of(&mut self, part: &str, n: &Node, poster: Option<Picture>) -> Option<SMedia> {
        let nv_pr = first_all(n, "p:nvPr")?;
        let mut kind: Option<i32> = None;
        let mut rid: Option<String> = None;
        if let Some(v) = nv_pr.child("a:videoFile") {
            kind = Some(media::VIDEO);
            rid = v.attr("r:link").map(|s| s.to_string());
        }
        if let Some(v) = nv_pr.child("a:audioFile") {
            kind = Some(media::AUDIO);
            rid = v.attr("r:link").map(|s| s.to_string());
        }
        if rid.is_none() {
            let ext = nv_pr.all("p:ext").into_iter().find(|e| e.children.iter().any(|c| c.name.ends_with(":media")));
            rid = ext.and_then(|e| e.children.iter().find(|c| c.name.ends_with(":media"))).and_then(|m| m.attr("r:embed")).map(|s| s.to_string());
        }
        let rid = rid?;
        let rel = self.rels(part).into_iter().find(|r| r.id == rid)?;
        let bytes = entry(self.entries, &rel.target)?.to_vec();
        let ext = after_last(&rel.target, '.').to_string();
        let k = kind.unwrap_or_else(|| if rel.ty.contains("audio") { media::AUDIO } else { media::kind_of("", &ext) });
        Some(SMedia {
            kind: k,
            mime: media::mime_of(&ext, k),
            bytes,
            poster,
            name: after_last(&rel.target, '/').to_string(),
        })
    }

    /// Box of a shape: its own xfrm, else the first one up the placeholder chain.
    /// Returns slide fractions (x, y, w, h, rotation).
    fn box_of(&self, chain: &[Node], xf: Xf, frame: bool) -> Option<[f32; 5]> {
        for (i, n) in chain.iter().enumerate() {
            let x = if frame {
                n.child("p:xfrm")
            } else {
                n.child("p:spPr").or_else(|| n.child("p:grpSpPr")).and_then(|p| p.child("a:xfrm"))
            };
            let Some(x) = x else { continue };
            let (Some(off), Some(ext)) = (x.child("a:off"), x.child("a:ext")) else { continue };
            let (Some(ox), Some(oy), Some(cx), Some(cy)) =
                (attr_f(off, "x"), attr_f(off, "y"), attr_f(ext, "cx"), attr_f(ext, "cy"))
            else {
                continue;
            };
            let t = if i == 0 { xf } else { IDENTITY }; // layout / master boxes are already in slide space
            return Some([
                t.x(ox) / self.w_e,
                t.y(oy) / self.h_e,
                cx * t.sx / self.w_e,
                cy * t.sy / self.h_e,
                attr_f(x, "rot").unwrap_or(0.0) / 60000.0,
            ]);
        }
        None
    }

    fn set_ptr_map(&mut self, root: &Node) {
        self.ptr_map.clear();
        let mut counts: HashMap<Option<i32>, usize> = HashMap::new();
        fn walk(n: &Node, map: &mut HashMap<usize, (Option<i32>, usize)>, counts: &mut HashMap<Option<i32>, usize>) {
            for c in &n.children {
                if c.name == "p:sp" || c.name == "p:cxnSp" {
                    let id = first_all(c, "p:cNvPr").and_then(|p| attr_i(p, "id"));
                    let occ = {
                        let e = counts.entry(id).or_insert(0);
                        let o = *e;
                        *e += 1;
                        o
                    };
                    map.insert(c as *const Node as usize, (id, occ));
                }
                walk(c, map, counts);
            }
        }
        walk(root, &mut self.ptr_map, &mut counts);
    }

    fn slide(&mut self, slide_key: &str, root: &Node) -> SlideM {
        let layout_key = self.rel_of_type(slide_key, "slideLayout");
        let master_key = layout_key.as_deref().and_then(|k| self.rel_of_type(k, "slideMaster"));
        let layout = self.xml(layout_key.as_deref());
        let master = self.xml(master_key.as_deref());
        let th = self.theme_for(master_key.as_deref());
        let mut shapes: Vec<SShape> = Vec::new();

        // Background: slide, else layout, else master.
        let mut bg: Option<i32> = None;
        let layers: Vec<(Option<&Node>, Option<&str>)> = vec![
            (Some(root), Some(slide_key)),
            (layout.as_ref(), layout_key.as_deref()),
            (master.as_ref(), master_key.as_deref()),
        ];
        for (n, part) in layers {
            let Some(b) = n.and_then(|n| n.child("p:cSld")).and_then(|c| c.child("p:bg")) else { continue };
            if let Some(pr) = b.child("p:bgPr") {
                if let (Some(rid), Some(part)) = (
                    pr.child("a:blipFill").and_then(|f| f.child("a:blip")).and_then(|bl| bl.attr("r:embed")).map(|s| s.to_string()),
                    part,
                ) {
                    if let Some(pic) = self.picture(part, Some(&rid)) {
                        shapes.push(SShape { x: 0.0, y: 0.0, w: 1.0, h: 1.0, image: Some(pic), ..Default::default() });
                    }
                }
                bg = fill_color_of(Some(pr), &th);
                // A gradient is drawn as a shape over the whole slide (bg keeps its first colour).
                if pr.child("a:gradFill").is_some() {
                    if let Some(f) = fill_of_holder(pr, &th) {
                        shapes.push(SShape {
                            x: 0.0,
                            y: 0.0,
                            w: 1.0,
                            h: 1.0,
                            fill: bg,
                            look: Some(ShapeStyle { fill: Some(f), line: None, shadow: None, flip_h: false, flip_v: false }),
                            ..Default::default()
                        });
                    }
                }
            }
            if let Some(c) = b.child("p:bgRef").and_then(|r| r.children.first()) {
                bg = color_el(c, &th, None);
            }
            if bg.is_some() || !shapes.is_empty() {
                break;
            }
        }

        let master_tx = master.as_ref().and_then(|m| m.child("p:txStyles")).cloned();
        // Artwork of master and layout (not their placeholders, which are only templates).
        let show_master = root.child("p:cSld").is_some()
            && root.attr("showMasterSp") != Some("0")
            && layout.as_ref().and_then(|l| l.attr("showMasterSp")) != Some("0");
        if show_master {
            if let (Some(tree), Some(mk)) = (master.as_ref().and_then(|m| m.child("p:cSld")).and_then(|c| c.child("p:spTree")), master_key.as_deref()) {
                let tree = tree.clone();
                self.tree(&tree, mk, &th, IDENTITY, &mut shapes, true, &TreeMode::Artwork, None);
            }
        }
        if let (Some(tree), Some(lk)) = (layout.as_ref().and_then(|l| l.child("p:cSld")).and_then(|c| c.child("p:spTree")), layout_key.as_deref()) {
            let tree = tree.clone();
            self.tree(&tree, lk, &th, IDENTITY, &mut shapes, true, &TreeMode::Artwork, None);
        }

        let builds = click_builds(root);
        if let Some(tree) = root.child("p:cSld").and_then(|c| c.child("p:spTree")) {
            let layout_tree = layout.as_ref().and_then(|l| l.child("p:cSld")).and_then(|c| c.child("p:spTree"));
            let master_tree = master.as_ref().and_then(|m| m.child("p:cSld")).and_then(|c| c.child("p:spTree"));
            let mode = TreeMode::Slide { layout_tree, master_tree, master_tx: master_tx.as_ref() };
            self.tree(tree, slide_key, &th, IDENTITY, &mut shapes, false, &mode, Some(&builds));
        }
        SlideM { shapes, bg, ..Default::default() }
    }

    fn ctx_for(&self, n: &Node, th: &ThemeInfo, artwork: bool, mode: &TreeMode) -> Ctx {
        match mode {
            TreeMode::Slide { layout_tree, master_tree, master_tx } => {
                let ph = ph_of(n);
                let lay = ph.as_ref().and_then(|p| find_ph(*layout_tree, p, true));
                let mas = ph.as_ref().and_then(|p| find_ph(*master_tree, p, false));
                let mut chain = vec![n.clone()];
                if let Some(l) = lay {
                    chain.push(l);
                }
                if let Some(m) = mas {
                    chain.push(m);
                }
                let tx_style = match &ph {
                    None => master_tx.and_then(|t| t.child("p:otherStyle")).cloned(),
                    Some(p) if norm_ph(&p.ty) == "title" => master_tx.and_then(|t| t.child("p:titleStyle")).cloned(),
                    Some(p) if norm_ph(&p.ty) == "body" => master_tx.and_then(|t| t.child("p:bodyStyle")).cloned(),
                    Some(_) => master_tx.and_then(|t| t.child("p:otherStyle")).cloned(),
                };
                Ctx {
                    th: th.clone(),
                    chain,
                    tx_style,
                    is_title: ph.as_ref().is_some_and(|p| norm_ph(&p.ty) == "title"),
                    is_ph: ph.is_some(),
                    style_node: n.child("p:style").cloned(),
                    artwork,
                }
            }
            TreeMode::Artwork => Ctx {
                th: th.clone(),
                chain: vec![n.clone()],
                tx_style: None,
                is_title: false,
                is_ph: false,
                style_node: n.child("p:style").cloned(),
                artwork,
            },
        }
    }

    fn tree(
        &mut self,
        t: &Node,
        part: &str,
        th: &ThemeInfo,
        xf: Xf,
        out: &mut Vec<SShape>,
        artwork: bool,
        mode: &TreeMode,
        builds: Option<&HashMap<i32, (i32, i32)>>,
    ) {
        for n in &t.children {
            let from = out.len();
            match n.name.as_str() {
                "p:sp" | "p:cxnSp" => {
                    if !(artwork && ph_of(n).is_some()) {
                        let ctx = self.ctx_for(n, th, artwork, mode);
                        // A shape filled with a picture shows the picture, cut to the shape (before: not drawn at all).
                        self.pic_fill = n.child("p:spPr").and_then(|p| p.child("a:blipFill")).and_then(|bf| {
                            let rid = bf.child("a:blip").and_then(|b| b.attr("r:embed")).map(|s| s.to_string());
                            let pic = self.picture(part, rid.as_deref())?;
                            Some((pic, crop_of_fill(bf), opacity_of_fill(bf)))
                        });
                        self.shape(n, &ctx, xf, out);
                        self.pic_fill = None;
                    }
                }
                "p:pic" => {
                    if !(artwork && ph_of(n).is_some()) {
                        if let Some(b) = self.box_of(std::slice::from_ref(n), xf, false) {
                            let rid = first_all(n, "a:blip").and_then(|bl| bl.attr("r:embed")).map(|s| s.to_string());
                            let poster = self.picture(part, rid.as_deref());
                            let media = self.media_of(part, n, poster.clone());
                            if poster.is_none() && media.is_none() {
                                // A picture that cannot be drawn (EMF, WMF, damaged or missing) is shown as a grey box
                                // at its place, so the slide keeps its layout and the gap does not look like a mistake.
                                out.push(picture_gap(b, n));
                            } else {
                                // The picture is cut to its shape (a rounded box, a circle, its own outline), as in PowerPoint.
                                let geom = geom_of(n.child("p:spPr"));
                                let mut sh = SShape { x: b[0], y: b[1], w: b[2], h: b[3], image: poster, rotation: b[4], geom, ..Default::default() };
                                if let Some(x) = n.child("p:spPr").and_then(|p| p.child("a:xfrm")) {
                                    sh.flip_h = x.attr("flipH") == Some("1");
                                    sh.flip_v = x.attr("flipV") == Some("1");
                                }
                                sh.media = media;
                                sh.alt_text = alt_of(n);
                                sh.crop = crop_of_node(n);
                                sh.opacity = n.child("p:blipFill").map_or(1.0, opacity_of_fill);
                                out.push(sh);
                            }
                        }
                    }
                }
                "p:grpSp" => {
                    let g = n.child("p:grpSpPr").and_then(|p| p.child("a:xfrm"));
                    let off = g.and_then(|g| g.child("a:off"));
                    let ext = g.and_then(|g| g.child("a:ext"));
                    let c_off = g.and_then(|g| g.child("a:chOff"));
                    let c_ext = g.and_then(|g| g.child("a:chExt"));
                    let f = |e: Option<&Node>, a: &str| e.and_then(|e| attr_f(e, a));
                    let sx = f(ext, "cx").unwrap_or(1.0) / f(c_ext, "cx").filter(|v| *v != 0.0).unwrap_or_else(|| f(ext, "cx").unwrap_or(1.0));
                    let sy = f(ext, "cy").unwrap_or(1.0) / f(c_ext, "cy").filter(|v| *v != 0.0).unwrap_or_else(|| f(ext, "cy").unwrap_or(1.0));
                    let inner = Xf {
                        ox: xf.x(f(off, "x").unwrap_or(0.0) - f(c_off, "x").unwrap_or(0.0) * sx),
                        oy: xf.y(f(off, "y").unwrap_or(0.0) - f(c_off, "y").unwrap_or(0.0) * sy),
                        sx: xf.sx * sx,
                        sy: xf.sy * sy,
                    };
                    // Groups deeper than MAX_GROUP_DEPTH are left out: each level is one more call, and a crafted
                    // file with hundreds of levels used up a worker thread's stack.
                    if self.group_depth < MAX_GROUP_DEPTH {
                        self.group_depth += 1;
                        self.tree(n, part, th, inner, out, artwork, mode, None);
                        self.group_depth -= 1;
                    }
                }
                "p:graphicFrame" => self.frame(n, part, th, xf, out),
                "mc:AlternateContent" => {
                    if let Some(fb) = n.child("mc:Fallback") {
                        self.tree(fb, part, th, xf, out, artwork, mode, None);
                    }
                }
                _ => {}
            }
            if let Some(builds) = builds {
                let id = first_all(n, "p:cNvPr").and_then(|p| attr_i(p, "id"));
                let b = id.and_then(|i| builds.get(&i));
                let name = first_all(n, "p:cNvPr").and_then(|p| p.attr("name")).map(|s| s.to_string());
                for sh in &mut out[from..] {
                    sh.key = id;
                    sh.build = b.map_or(0, |b| b.0);
                    sh.effect = b.map_or(effects::FADE, |b| b.1);
                    sh.name = name.clone();
                }
            }
        }
    }

    fn frame(&mut self, n: &Node, part: &str, th: &ThemeInfo, xf: Xf, out: &mut Vec<SShape>) {
        let Some(b) = self.box_of(std::slice::from_ref(n), xf, true) else { return };
        let Some(data) = first_all(n, "a:graphicData") else { return };
        if let Some(tbl) = data.child("a:tbl") {
            let rows: Vec<Vec<String>> = tbl
                .kids("a:tr")
                .map(|tr| tr.kids("a:tc").map(|tc| tc.all("a:t").iter().map(|t| t.text.as_str()).collect()).collect())
                .collect();
            if rows.is_empty() {
                return;
            }
            let style = self.table_style(tbl, th);
            let n_rows = rows.len();
            let n_cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
            let fills: Vec<Vec<Option<i32>>> = tbl
                .kids("a:tr")
                .enumerate()
                .map(|(r, tr)| {
                    tr.kids("a:tc")
                        .enumerate()
                        .map(|(c, tc)| {
                            let pr = tc.child("a:tcPr");
                            if has_fill_spec(pr) {
                                fill_color_of(pr, th)
                            } else {
                                style.as_ref().and_then(|s| s.fill(r, c, n_rows, n_cols))
                            }
                        })
                        .collect()
                })
                .collect();
            let edge = first_all(tbl, "a:tcPr")
                .and_then(|pr| pr.child("a:lnL"))
                .and_then(|ln| fill_color_of(Some(ln), th))
                .or_else(|| style.as_ref().and_then(|s| s.line));
            let mut sh = SShape {
                x: b[0],
                y: b[1],
                w: b[2],
                h: b[3],
                table: Some(rows),
                line: Some(edge.or_else(|| th.scheme.get("dk1").copied()).unwrap_or(0xFF00_0000u32 as i32)),
                table_fill: fills.iter().any(|r| r.iter().any(|f| f.is_some())).then_some(fills),
                ..Default::default()
            };
            sh.alt_text = alt_of(n);
            out.push(sh);
            return;
        }
        let chart_rid = first_all(data, "c:chart").and_then(|c| c.attr("r:id")).map(|s| s.to_string());
        let chart_key = self.rel_target(part, chart_rid.as_deref());
        let Some(chart_xml) = self.xml(chart_key.as_deref()) else { return };
        if let Some(chart) = chart_of_node(&chart_xml) {
            let mut sh = SShape { x: b[0], y: b[1], w: b[2], h: b[3], chart: Some(chart), ..Default::default() };
            sh.alt_text = alt_of(n);
            out.push(sh);
        }
    }

    fn table_style(&mut self, tbl: &Node, th: &ThemeInfo) -> Option<TblStyle> {
        let pr = tbl.child("a:tblPr")?;
        let lst = self.xml(Some("ppt/tableStyles.xml"));
        let id = pr.child("a:tableStyleId").map(|n| n.text.trim().to_string()).filter(|s| !s.is_empty())?;
        let st = lst.as_ref()?.kids("a:tblStyle").find(|s| s.attr("styleId") == Some(id.as_str()))?;
        let mut parts: HashMap<String, i32> = HashMap::new();
        for p in &st.children {
            if let Some(f) = p.child("a:tcStyle").and_then(|t| t.child("a:fill")) {
                if let Some(c) = fill_color_of(Some(f), th) {
                    parts.insert(p.name.strip_prefix("a:").unwrap_or(&p.name).to_string(), c);
                }
            }
        }
        let flags: HashSet<String> = ["firstRow", "lastRow", "firstCol", "lastCol", "bandRow", "bandCol"]
            .iter()
            .filter(|f| matches!(pr.attr(f), Some("1" | "true")))
            .map(|f| f.to_string())
            .collect();
        let bdr = st.child("a:wholeTbl").and_then(|w| w.child("a:tcStyle")).and_then(|t| t.child("a:tcBdr"));
        let line = bdr
            .and_then(|b| b.child("a:insideH").or_else(|| b.child("a:top")))
            .and_then(|e| e.child("a:ln"))
            .and_then(|ln| fill_color_of(Some(ln), th));
        Some(TblStyle { parts, flags, line })
    }
}

/// A table style from ppt/tableStyles.xml, turned on by the table's firstRow / bandRow / ... flags.
struct TblStyle {
    parts: HashMap<String, i32>,
    flags: HashSet<String>,
    line: Option<i32>,
}
impl TblStyle {
    fn fill(&self, r: usize, c: usize, n_rows: usize, n_cols: usize) -> Option<i32> {
        let on = |f: &str| self.flags.contains(f);
        let mut out = self.parts.get("wholeTbl").copied();
        if on("bandCol") {
            let k = c as i32 - if on("firstCol") { 1 } else { 0 };
            if k >= 0 {
                if let Some(v) = self.parts.get(if k % 2 == 0 { "band1V" } else { "band2V" }) {
                    out = Some(*v);
                }
            }
        }
        if on("bandRow") {
            let k = r as i32 - if on("firstRow") { 1 } else { 0 };
            if k >= 0 {
                if let Some(v) = self.parts.get(if k % 2 == 0 { "band1H" } else { "band2H" }) {
                    out = Some(*v);
                }
            }
        }
        if on("lastCol") && c + 1 == n_cols {
            if let Some(v) = self.parts.get("lastCol") {
                out = Some(*v);
            }
        }
        if on("firstCol") && c == 0 {
            if let Some(v) = self.parts.get("firstCol") {
                out = Some(*v);
            }
        }
        if on("lastRow") && r + 1 == n_rows {
            if let Some(v) = self.parts.get("lastRow") {
                out = Some(*v);
            }
        }
        if on("firstRow") && r == 0 {
            if let Some(v) = self.parts.get("firstRow") {
                out = Some(*v);
            }
        }
        out
    }
}

/// A fill element of `holder` (p:bgPr, p:spPr) read with the theme (the Kotlin `SlideLook.fillOf`).
fn fill_of_holder(holder: &Node, th: &ThemeInfo) -> Option<Fill> {
    let mut sp = Node::new("p:spPr", &[]);
    for c in &holder.children {
        if ["a:noFill", "a:solidFill", "a:gradFill", "a:blipFill", "a:pattFill"].contains(&c.name.as_str()) {
            sp.add(c.clone());
        }
    }
    style::fill_with(&sp, &th.color_scheme())
}

impl<'a> Reader<'a> {
    fn shape(&mut self, sp: &Node, c: &Ctx, xf: Xf, out: &mut Vec<SShape>) {
        let b = match self.box_of(&c.chain, xf, false) {
            Some(b) => b,
            None if c.is_ph => {
                if c.is_title {
                    [0.06, 0.06, 0.88, 0.18, 0.0]
                } else {
                    [0.06, 0.27, 0.88, 0.64, 0.0]
                }
            }
            None => return,
        };
        let sp_pr = sp.child("p:spPr");
        let style = c.style_node.as_ref();
        let fill = if has_fill_spec(sp_pr) {
            fill_color_of(sp_pr, &c.th)
        } else if let Some(style) = style {
            style
                .child("a:fillRef")
                .filter(|f| f.attr("idx") != Some("0"))
                .and_then(|f| f.children.first())
                .and_then(|e| color_el(e, &c.th, None))
        } else {
            None
        };
        let ln = sp_pr.and_then(|p| p.child("a:ln"));
        let line = if ln.is_some_and(|l| l.child("a:noFill").is_some()) {
            None
        } else if ln.is_some() && has_fill_spec(ln) {
            fill_color_of(ln, &c.th)
        } else if let Some(style) = style {
            style
                .child("a:lnRef")
                .filter(|f| f.attr("idx") != Some("0"))
                .and_then(|f| f.children.first())
                .and_then(|e| color_el(e, &c.th, None))
        } else {
            None
        };
        let font_ref_color = style
            .and_then(|s| s.child("a:fontRef"))
            .and_then(|f| f.children.first())
            .and_then(|e| color_el(e, &c.th, None));
        let geom = geom_of(sp_pr);
        let xfo = sp_pr.and_then(|p| p.child("a:xfrm"));

        let bodies: Vec<&Node> = c.chain.iter().filter_map(|n| n.child("p:txBody")).collect();
        let anchor = bodies
            .iter()
            .find_map(|b| b.child("a:bodyPr").and_then(|p| p.attr("anchor")))
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                if c.is_title {
                    "ctr".into()
                } else if !c.is_ph && geom != "rect" {
                    "ctr".into()
                } else {
                    "t".into()
                }
            });
        let font_scale = bodies
            .iter()
            .find_map(|b| {
                b.child("a:bodyPr")
                    .and_then(|p| p.child("a:normAutofit"))
                    .and_then(|n| attr_f(n, "fontScale"))
            })
            // PowerPoint shrinks text to 1 to 100 %. A scale of 0, a negative one or one that is not a number is a
            // damaged file: the text keeps its own size (before: size 0, then the 18 pt fallback for every line).
            .map_or(1.0, |v| {
                let f = v / 100000.0;
                if f.is_finite() && f > 0.0 { f.clamp(0.01, 1.0) } else { 1.0 }
            });
        let mut lines: Vec<SLine> = Vec::new();
        let mut counters = [0i32; 10];
        let paras: Vec<&Node> = sp.child("p:txBody").map_or(Vec::new(), |b| b.kids("a:p").collect());
        for (para_idx, p) in paras.iter().enumerate() {
            let runs: Vec<&Node> = p.children.iter().filter(|r| r.name == "a:r" || r.name == "a:fld").collect();
            let mut text = String::new();
            for r in &p.children {
                match r.name.as_str() {
                    "a:r" | "a:fld" => text.push_str(r.child("a:t").map_or("", |t| t.text.as_str())),
                    "a:br" => text.push('\n'),
                    _ => {}
                }
            }
            let p_pr = p.child("a:pPr");
            let lvl = p_pr.and_then(|n| attr_i(n, "lvl")).unwrap_or(0).clamp(0, 8);
            if text.trim().is_empty() {
                for x in &mut counters[(lvl as usize + 1)..] {
                    *x = 0;
                }
                continue;
            }
            let lp = format!("a:lvl{}pPr", lvl + 1);
            // pChain: the paragraph's own pPr, each body's list style for this level, the master text style.
            let mut p_chain: Vec<&Node> = Vec::new();
            if let Some(p_pr) = p_pr {
                p_chain.push(p_pr);
            }
            for body in &bodies {
                if let Some(n) = body.child("a:lstStyle").and_then(|l| l.child(&lp)) {
                    p_chain.push(n);
                }
            }
            let shape_chain_len = p_chain.len();
            if let Some(n) = c.tx_style.as_ref().and_then(|t| t.child(&lp)) {
                p_chain.push(n);
            }
            let r_pr = runs.first().and_then(|r| r.child("a:rPr"));
            let defs: Vec<&Node> = p_chain.iter().filter_map(|n| n.child("a:defRPr")).collect();
            let r_attr = |a: &str| -> Option<&str> {
                r_pr.and_then(|r| r.attr(a)).or_else(|| defs.iter().find_map(|d| d.attr(a)))
            };
            let size = (r_attr("sz").and_then(|v| v.parse::<f32>().ok()).map_or(if c.is_title { 44.0 } else { 18.0 }, |v| v / 100.0)) * font_scale;
            // Precedence: the run, the shape's own list styles, the shape style's font colour, then the
            // master text styles.
            let shape_defs: Vec<&Node> = p_chain[..shape_chain_len].iter().filter_map(|n| n.child("a:defRPr")).collect();
            let color = r_pr
                .and_then(|r| fill_color_of(Some(r), &c.th))
                .or_else(|| shape_defs.iter().find_map(|d| fill_color_of(Some(d), &c.th)))
                .or(font_ref_color)
                .or_else(|| {
                    c.tx_style
                        .as_ref()
                        .and_then(|t| t.child(&lp))
                        .and_then(|n| n.child("a:defRPr"))
                        .and_then(|d| fill_color_of(Some(d), &c.th))
                })
                .or_else(|| {
                    if c.is_ph {
                        c.th.scheme.get(c.th.map.get("tx1").map_or("dk1", |s| s.as_str())).copied()
                    } else {
                        None
                    }
                });
            let algn = p_chain.iter().find_map(|n| n.attr("algn"));
            // Bullets: the nearest level that says anything decides (buNone switches them off).
            let bu = p_chain.iter().find(|n| {
                n.child("a:buNone").is_some() || n.child("a:buChar").is_some() || n.child("a:buAutoNum").is_some()
            });
            let mut bullet = false;
            let mut ch = "•".to_string();
            let mut prefix = String::new();
            if let Some(bu_char) = bu.and_then(|b| b.child("a:buChar")) {
                bullet = true;
                ch = bu_char.attr("char").map(map_bullet).unwrap_or_else(|| "•".into());
            } else if let Some(auto) = bu.and_then(|b| b.child("a:buAutoNum")) {
                counters[lvl as usize] += 1;
                for x in &mut counters[(lvl as usize + 1)..] {
                    *x = 0;
                }
                prefix = format!("{} ", auto_num(auto.attr("type").unwrap_or("arabicPeriod"), counters[lvl as usize]));
            }
            if bu.is_none_or(|b| b.child("a:buAutoNum").is_none()) {
                for x in &mut counters[(lvl as usize)..] {
                    *x = 0;
                }
            }
            let font = r_pr
                .and_then(|r| r.child("a:latin"))
                .or_else(|| defs.iter().find_map(|d| d.child("a:latin")))
                .and_then(|l| l.attr("typeface"))
                .filter(|t| !t.starts_with('+'))
                .map(|s| s.to_string());
            // Space before / after: points (spcPts, 1/100 pt) or a share of the font size (spcPct); -1 when no level says.
            let para_space = |name: &str| -> f32 {
                p_chain
                    .iter()
                    .find_map(|n| n.child(name))
                    .and_then(|sp| {
                        if let Some(v) = sp.child("a:spcPts").and_then(|v| attr_f(v, "val")) {
                            Some(v / 100.0)
                        } else {
                            sp.child("a:spcPct").and_then(|v| attr_f(v, "val")).map(|v| v / 100000.0 * size)
                        }
                    })
                    .filter(|v| v.is_finite())
                    .map_or(-1.0, |v| v.clamp(0.0, 1000.0))
            };
            let spacing = p_chain
                .iter()
                .find_map(|n| {
                    n.child("a:lnSpc")
                        .and_then(|l| l.child("a:spcPct"))
                        .and_then(|s| attr_f(s, "val"))
                })
                .map_or(1.0, |v| v / 100000.0);
            // A field (slide number, date) is kept, not typed over; artwork lines are not editable.
            let ref_id = if c.artwork || p.child("a:fld").is_some() {
                None
            } else if let Some(refs) = self.refs.as_deref_mut() {
                let (shape_id, occ) = self.ptr_map.get(&(sp as *const Node as usize)).copied().unwrap_or((None, 0));
                Some(refs.assign(RefLoc { slide_key: self.cur_slide.clone(), shape_id, occ, para: para_idx }))
            } else {
                None
            };
            lines.push(SLine {
                text: format!("{prefix}{text}"),
                size_pt: size,
                bold: r_attr("b") == Some("1"),
                bullet,
                color,
                ref_id,
                italic: r_attr("i") == Some("1"),
                align: match algn {
                    Some("ctr") => 1,
                    Some("r") => 2,
                    Some("l" | "just" | "dist") => 0,
                    _ => -1,
                },
                level: lvl,
                bullet_char: ch,
                underline: r_attr("u").is_some_and(|u| u != "none"),
                prefix,
                font,
                spacing: spacing.clamp(0.5, 3.0),
                space_before: para_space("a:spcBef"),
                space_after: para_space("a:spcAft"),
            });
        }
        let pic_fill = self.pic_fill.take();
        if lines.is_empty() && fill.is_none() && line.is_none() && pic_fill.is_none() {
            return;
        }
        // How the text sits in the box (the first bodyPr up the placeholder chain that says).
        let body_attr = |k: &str| bodies.iter().find_map(|b| b.child("a:bodyPr").and_then(|p| attr_f(p, k)));
        let text_fit = bodies
            .iter()
            .find_map(|b| {
                let p = b.child("a:bodyPr")?;
                if p.child("a:normAutofit").is_some() {
                    Some(1)
                } else if p.child("a:spAutoFit").is_some() {
                    Some(2)
                } else if p.child("a:noAutofit").is_some() {
                    Some(0)
                } else {
                    None
                }
            })
            .unwrap_or(0);
        let insets = vec![
            body_attr("lIns").unwrap_or(91440.0) / EMU,
            body_attr("tIns").unwrap_or(45720.0) / EMU,
            body_attr("rIns").unwrap_or(91440.0) / EMU,
            body_attr("bIns").unwrap_or(45720.0) / EMU,
        ];
        let wrap = bodies.iter().find_map(|b| b.child("a:bodyPr").and_then(|p| p.attr("wrap"))) != Some("none");
        let mut sh = SShape {
            text_fit,
            insets,
            wrap,
            x: b[0],
            y: b[1],
            w: b[2],
            h: b[3],
            lines,
            fill,
            center: false,
            geom,
            anchor: match anchor.as_str() {
                "ctr" => 1,
                "b" => 2,
                _ => 0,
            },
            line,
            rotation: b[4],
            look: look_of(sp_pr, &c.th, line),
            ..Default::default()
        };
        sh.flip_h = xfo.is_some_and(|x| x.attr("flipH") == Some("1"));
        sh.flip_v = xfo.is_some_and(|x| x.attr("flipV") == Some("1"));
        sh.adj = sp_pr
            .and_then(|p| p.child("a:prstGeom"))
            .and_then(|g| g.child("a:avLst"))
            .map_or(Vec::new(), |av| {
                av.kids("a:gd")
                    .filter_map(|gd| gd.attr("fmla").and_then(|f| f.strip_prefix("val ")).and_then(|v| v.trim().parse().ok()))
                    .collect()
            });
        sh.head = line_end(ln.and_then(|l| l.child("a:headEnd")));
        sh.tail = line_end(ln.and_then(|l| l.child("a:tailEnd")));
        sh.line_w = ln.and_then(|l| attr_f(l, "w")).unwrap_or(0.0) / EMU;
        sh.alt_text = alt_of(sp);
        sh.connector = connector_of_node(sp);
        if let Some((pic, crop, opacity)) = pic_fill {
            sh.image = Some(pic);
            sh.crop = crop;
            sh.opacity = opacity;
        }
        out.push(sh);
    }
}

/// The full look of a shape (gradient, transparency, outline width / dash / ends, shadow), read in Rust;
/// null when the shape's own spPr says nothing beyond plain colours. An outline whose colour comes from
/// the shape style keeps `line`.
fn look_of(sp_pr: Option<&Node>, th: &ThemeInfo, line: Option<i32>) -> Option<ShapeStyle> {
    let sp_pr = sp_pr?;
    let ln = sp_pr.child("a:ln");
    let rich = sp_pr.child("a:gradFill").is_some()
        || !sp_pr.all("a:alpha").is_empty()
        || ln.is_some()
        || sp_pr.child("a:effectLst").and_then(|e| e.child("a:outerShdw")).is_some();
    if !rich {
        return None;
    }
    let mut s = style::style_from_sppr_with(node_xml(sp_pr).as_bytes(), &th.color_scheme());
    if let (Some(l), Some(ln)) = (&mut s.line, ln) {
        if !has_fill_spec(Some(ln)) {
            l.color = line.map(|c| c as u32);
        }
    }
    Some(s)
}

/// Wingdings and Symbol bullet characters mapped to ordinary Unicode ones.
fn map_bullet(c: &str) -> String {
    match c {
        "§" => "▪".into(),
        "Ø" => "➢".into(),
        "ü" => "✓".into(),
        "q" => "❑".into(),
        "v" => "❖".into(),
        "n" => "■".into(),
        "l" => "●".into(),
        "" => "•".into(),
        other => other.to_string(),
    }
}

fn auto_num(ty: &str, n: i32) -> String {
    fn alpha(k: i32) -> String {
        let mut x = k;
        let mut sb = String::new();
        while x > 0 {
            sb.insert(0, (b'a' + ((x - 1) % 26) as u8) as char);
            x = (x - 1) / 26;
        }
        sb
    }
    fn roman(k: i32) -> String {
        let mut x = k;
        let v = [1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1];
        let s = ["m", "cm", "d", "cd", "c", "xc", "l", "xl", "x", "ix", "v", "iv", "i"];
        let mut sb = String::new();
        for i in 0..v.len() {
            while x >= v[i] {
                sb.push_str(s[i]);
                x -= v[i];
            }
        }
        sb
    }
    let core = if ty.starts_with("alphaLc") {
        alpha(n)
    } else if ty.starts_with("alphaUc") {
        alpha(n).to_uppercase()
    } else if ty.starts_with("romanLc") {
        roman(n)
    } else if ty.starts_with("romanUc") {
        roman(n).to_uppercase()
    } else {
        n.to_string()
    };
    if ty.ends_with("ParenBoth") {
        format!("({core})")
    } else if ty.ends_with("ParenR") {
        format!("{core})")
    } else if ty.ends_with("Plain") {
        core
    } else {
        format!("{core}.")
    }
}

/// The legacy simple slide reader (`Pptx.parseSlide`), kept as the fallback for packages the
/// layout-aware reader cannot follow. Only called from tests and as a safety net.
#[allow(dead_code)]
fn parse_slide(
    root: &Node,
    rels: &HashMap<String, String>,
    entries: &Entries,
    w_e: f32,
    h_e: f32,
    imgs: &mut HashMap<String, Option<Picture>>,
) -> SlideM {
    fn color(n: Option<&Node>) -> Option<i32> {
        n.and_then(|n| n.child("a:solidFill")).and_then(|f| rgb_of(Some(f)))
    }
    let bg = first_all(root, "p:bg")
        .and_then(|b| first_all(b, "a:srgbClr"))
        .and_then(|c| c.attr("val"))
        .and_then(hex_color);
    let mut shapes = Vec::new();
    if let Some(t) = first_all(root, "p:spTree") {
        let nodes: Vec<&Node> = t.all("p:sp").into_iter().chain(t.all("p:pic")).collect();
        for n in nodes {
            let sp_pr = n.child("p:spPr");
            let xf = sp_pr.and_then(|p| p.child("a:xfrm"));
            let off = xf.and_then(|x| x.child("a:off"));
            let ext = xf.and_then(|x| x.child("a:ext"));
            let ph = first_all(n, "p:ph").and_then(|p| p.attr("type"));
            let mut x = off.and_then(|o| attr_f(o, "x")).unwrap_or(f32::NAN) / w_e;
            let mut y = off.and_then(|o| attr_f(o, "y")).unwrap_or(f32::NAN) / h_e;
            let mut w = ext.and_then(|e| attr_f(e, "cx")).unwrap_or(f32::NAN) / w_e;
            let mut h = ext.and_then(|e| attr_f(e, "cy")).unwrap_or(f32::NAN) / h_e;
            let is_title = ph == Some("title") || ph == Some("ctrTitle");
            if x.is_nan() || w.is_nan() {
                if is_title {
                    x = 0.06;
                    y = 0.06;
                    w = 0.88;
                    h = 0.2;
                } else {
                    x = 0.06;
                    y = 0.28;
                    w = 0.88;
                    h = 0.64;
                }
            }
            if n.name == "p:pic" {
                let rid = first_all(n, "a:blip").and_then(|b| b.attr("r:embed"));
                let target = rid.and_then(|r| rels.get(r)).map(|t| {
                    if let Some(t) = t.strip_prefix('/') {
                        t.to_string()
                    } else {
                        format!("ppt/{}", t.strip_prefix("../").unwrap_or(t))
                    }
                });
                if let Some(target) = target {
                    if !imgs.contains_key(&target) {
                        let pic = entry(entries, &target).and_then(|b| Picture::of(b.to_vec()));
                        imgs.insert(target.clone(), pic);
                    }
                    if let Some(bm) = imgs.get(&target).cloned().flatten() {
                        shapes.push(SShape { x, y, w, h, image: Some(bm), ..Default::default() });
                    }
                }
                continue;
            }
            let mut lines = Vec::new();
            if let Some(body) = n.child("p:txBody") {
                for p in body.kids("a:p") {
                    let rs: Vec<&Node> = p.kids("a:r").collect();
                    let txt: String = rs.iter().map(|r| r.child("a:t").map_or("", |t| t.text.as_str())).collect();
                    if txt.trim().is_empty() {
                        continue;
                    }
                    let rpr = rs.first().and_then(|r| r.child("a:rPr"));
                    let size = rpr
                        .and_then(|r| attr_f(r, "sz"))
                        .map_or(if is_title { 36.0 } else if ph == Some("body") { 20.0 } else { 18.0 }, |v| v / 100.0);
                    lines.push(SLine {
                        text: txt,
                        size_pt: size,
                        bold: rpr.is_some_and(|r| r.attr("b") == Some("1")) || is_title,
                        bullet: p.child("a:pPr").and_then(|p| p.child("a:buChar")).is_some() || (ph == Some("body") && xf.is_none()),
                        color: color(rpr),
                        ..Default::default()
                    });
                }
            }
            let fill = color(sp_pr);
            if !lines.is_empty() || fill.is_some() {
                shapes.push(SShape {
                    x,
                    y,
                    w,
                    h,
                    lines,
                    fill,
                    center: is_title && ph == Some("ctrTitle"),
                    geom: geom_of(sp_pr),
                    ..Default::default()
                });
            }
        }
    }
    SlideM { shapes, bg, ..Default::default() }
}

// ------------------------------------------------------------------ the in-place editor

struct Src {
    key: String,
    root: Node,
    id_node: Node,
}

/// An opened `.pptx` package edited in place (the Kotlin `PptxDoc`).
pub struct PptxDoc {
    entries: Entries,
    pres: Node,
    pres_rels: Node,
    w_e: f32,
    h_e: f32,
    slides: Vec<Src>,
    dirty: HashSet<String>,
    imgs: HashMap<String, Option<Picture>>,
    rels_dirty: bool,
    version: i32,
    refs: RefRegistry,
}

impl PptxDoc {
    /// Opens a package from its entries. Like the Kotlin constructor this expects a presentation part,
    /// its relationships and at least one slide; use [`PptxDoc::try_new`] / [`PptxDoc::from_bytes`] to
    /// hear about a broken package instead of getting an empty editor.
    pub fn new(entries: Entries) -> PptxDoc {
        Self::try_new(entries).unwrap_or_else(|_| PptxDoc {
            entries: Vec::new(),
            pres: Node::new("p:presentation", &[]),
            pres_rels: Node::new("Relationships", &[("xmlns", REL_NS)]),
            w_e: 12192000.0,
            h_e: 6858000.0,
            slides: Vec::new(),
            dirty: HashSet::new(),
            imgs: HashMap::new(),
            rels_dirty: false,
            version: 0,
            refs: RefRegistry::default(),
        })
    }

    pub fn try_new(mut entries: Entries) -> Result<PptxDoc, String> {
        // Part names as other producers write them ("PPT/Presentation.xml", "ppt\\presentation.xml") are given the
        // standard names the rest of the reader uses.
        for std_name in ["ppt/presentation.xml", "ppt/_rels/presentation.xml.rels", "[Content_Types].xml", "_rels/.rels"] {
            if let Some(real) = real_name(&entries, std_name) {
                if real != std_name {
                    if let Some(e) = entries.iter_mut().find(|(n, _)| *n == real) {
                        e.0 = std_name.to_string();
                    }
                }
            }
        }
        // Slide parts that are in the package, in number order: the slides to show when the list of slides is
        // missing or names none that can be read.
        let mut found: Vec<(u32, String)> = entries
            .iter()
            .filter_map(|(n, _)| {
                let l = loose_name(n);
                let num = l.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?;
                Some((num.parse().ok()?, n.clone()))
            })
            .collect();
        found.sort();
        let pres = match entry(&entries, "ppt/presentation.xml").map(xml::parse_lenient) {
            Some(Ok(p)) if p.name.ends_with("presentation") => p,
            // A package with slides but no readable presentation part: the slides are shown, and a save writes a new
            // presentation part for them.
            _ if !found.is_empty() => xml::parse(format!("<p:presentation {NS}><p:sldIdLst/></p:presentation>").as_bytes())?,
            _ => return Err("Not a .pptx file".to_string()),
        };
        let mut pres_rels = match entry(&entries, "ppt/_rels/presentation.xml.rels").map(xml::parse_lenient) {
            Some(Ok(r)) => r,
            _ if !found.is_empty() => xml::parse(format!("<Relationships xmlns=\"{REL_NS}\"/>").as_bytes())?,
            _ => return Err("Broken .pptx (no relationships)".to_string()),
        };
        let mut pres = pres;
        if first_all(&pres, "p:sldIdLst").is_none() {
            pres.add(Node::new("p:sldIdLst", &[]));
        }
        let (w_e, h_e) = slide_size_emu(first_all(&pres, "p:sldSz"));
        let rel: HashMap<Option<String>, Option<String>> = pres_rels
            .kids("Relationship")
            .map(|r| (r.attr("Id").map(|s| s.to_string()), r.attr("Target").map(|s| s.to_string())))
            .collect();
        let mut slides: Vec<Src> = Vec::new();
        let mut rels_dirty = false;
        if let Some(lst) = first_all(&pres, "p:sldIdLst") {
            for id in lst.kids("p:sldId") {
                let Some(Some(t)) = rel.get(&id.attr("r:id").map(|s| s.to_string())) else { continue };
                let Some(key) = real_name(&entries, &resolve("ppt/presentation.xml", t)) else { continue };
                // The same slide listed twice is shown once: editing or deleting one copy would break the other.
                if slides.iter().any(|s| s.key == key) {
                    rels_dirty = true;
                    continue;
                }
                if let Some(root) = entry(&entries, &key).and_then(|b| xml::parse_lenient(b).ok()).map(canonical_prefixes) {
                    slides.push(Src { key, root, id_node: id.clone() });
                }
            }
        }
        if slides.is_empty() {
            // The list of slides is missing, empty or names no slide that can be read: the slide parts in the package
            // are shown in number order, and a save lists them again.
            let mut next_id = 256u32;
            for (i, (_, key)) in found.iter().enumerate() {
                let Some(root) = entry(&entries, key).and_then(|b| xml::parse_lenient(b).ok()).map(canonical_prefixes) else { continue };
                let rid = format!("rIdVofSlide{}", i + 1);
                let target = key.strip_prefix("ppt/").map_or_else(|| format!("/{key}"), |t| t.to_string());
                pres_rels.add(Node::new("Relationship", &[("Id", &rid), ("Type", &format!("{REL_TYPE}/slide")), ("Target", &target)]));
                let id_node = Node::new("p:sldId", &[("id", &next_id.to_string()), ("r:id", &rid)]);
                next_id += 1;
                slides.push(Src { key: key.clone(), root, id_node });
                rels_dirty = true;
            }
        }
        if slides.is_empty() {
            return Err("This presentation has no slides.".into());
        }
        let mut doc = PptxDoc {
            entries,
            pres,
            pres_rels,
            w_e,
            h_e,
            slides,
            dirty: HashSet::new(),
            imgs: HashMap::new(),
            rels_dirty,
            version: 0,
            refs: RefRegistry::default(),
        };
        if rels_dirty {
            doc.sync_sld_id_lst();
        }
        Ok(doc)
    }

    pub fn from_bytes(data: &[u8]) -> Result<PptxDoc, String> {
        Self::try_new(read_entries(data)?)
    }

    pub fn w_pt(&self) -> f32 {
        self.w_e / EMU
    }
    pub fn h_pt(&self) -> f32 {
        self.h_e / EMU
    }

    fn touch(&mut self, slide: Option<usize>) {
        if let Some(i) = slide {
            if let Some(s) = self.slides.get(i) {
                self.dirty.insert(s.key.clone());
            }
        }
        self.version += 1;
    }

    fn sync_sld_id_lst(&mut self) {
        let ids: Vec<Node> = self.slides.iter().map(|s| s.id_node.clone()).collect();
        fn find_mut<'a>(n: &'a mut Node, name: &str) -> Option<&'a mut Node> {
            for c in &mut n.children {
                if c.name == name {
                    return Some(c);
                }
                if let Some(found) = find_mut(c, name) {
                    return Some(found);
                }
            }
            None
        }
        if let Some(lst) = find_mut(&mut self.pres, "p:sldIdLst") {
            lst.children.clear();
            lst.order.clear();
            for id in ids {
                lst.add(id);
            }
        }
    }

    fn rels_of(&self, key: &str) -> HashMap<String, String> {
        entry(&self.entries, &rel_key_of(key))
            .and_then(|b| xml::parse(b).ok())
            .map(|root| {
                root.kids("Relationship")
                    .filter_map(|r| Some((r.attr("Id")?.to_string(), r.attr("Target")?.to_string())))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The slide's relationships: id to (target, type).
    fn slide_rels(&self, slide: usize) -> HashMap<String, (String, Option<String>)> {
        let Some(s) = self.slides.get(slide) else { return HashMap::new() };
        entry(&self.entries, &rel_key_of(&s.key))
            .and_then(|b| xml::parse(b).ok())
            .map(|root| {
                root.kids("Relationship")
                    .filter_map(|r| {
                        Some((
                            r.attr("Id")?.to_string(),
                            (r.attr("Target").unwrap_or("").to_string(), r.attr("Type").map(|t| t.to_string())),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }


    fn transition_of(root: &Node) -> i32 {
        let Some(t) = first_all(root, "p:transition") else { return 0 };
        let Some(k) = t.children.first().map(|c| after_last(&c.name, ':')) else { return 1 };
        match k {
            "fade" | "dissolve" => 1,
            "push" | "pull" => 2,
            "wipe" | "split" | "strips" | "blinds" | "checker" | "randomBar" => 3,
            "cover" => 4,
            "zoom" | "newsflash" | "circle" => 5,
            _ => 1,
        }
    }

    fn tree_of(&self, slide: usize) -> Option<&Node> {
        first_all(&self.slides.get(slide)?.root, "p:spTree")
    }
    fn tree_of_mut(&mut self, slide: usize) -> Option<&mut Node> {
        fn find_mut<'a>(n: &'a mut Node, name: &str) -> Option<&'a mut Node> {
            for c in &mut n.children {
                if c.name == name {
                    return Some(c);
                }
                if let Some(found) = find_mut(c, name) {
                    return Some(found);
                }
            }
            None
        }
        find_mut(&mut self.slides.get_mut(slide)?.root, "p:spTree")
    }
    fn node_of(&self, slide: usize, id: i32) -> Option<&Node> {
        self.tree_of(slide)?.children.iter().find(|n| editable(n) && id_of(n) == Some(id))
    }
    fn node_of_mut(&mut self, slide: usize, id: i32) -> Option<&mut Node> {
        self.tree_of_mut(slide)?.children.iter_mut().find(|n| editable(n) && id_of(n) == Some(id))
    }
    fn next_id(&self, slide: usize) -> i32 {
        self.slides
            .get(slide)
            .map_or(2, |s| s.root.all("p:cNvPr").iter().filter_map(|n| attr_i(n, "id")).max().unwrap_or(1) + 1)
    }
    fn add_node(&mut self, slide: usize, node: Node) -> bool {
        let Some(key) = self.slides.get(slide).map(|s| s.key.clone()) else { return false };
        let Some(tree) = self.tree_of_mut(slide) else { return false };
        tree.add(node);
        self.dirty.insert(key);
        self.version += 1;
        true
    }
    fn add_xml(&mut self, slide: usize, xml_text: &str) -> bool {
        self.add_node(slide, parse_frag(xml_text))
    }

    /// Resolves a paragraph reference to (slide index, shape occurrence path) and runs `f` on the `a:p`.
    fn with_para<R>(&mut self, ref_id: i64, f: impl FnOnce(&mut Node) -> R) -> Option<(usize, R)> {
        let loc = self.refs.map.get(&ref_id)?.clone();
        let slide = self.slides.iter().position(|s| s.key == loc.slide_key)?;
        // Find the shape (p:sp / p:cxnSp with that id, the occ-th) as a child-index path from the root.
        fn find_path(n: &Node, id: Option<i32>, occ: usize, path: &mut Vec<usize>, seen: &mut usize) -> bool {
            for (i, c) in n.children.iter().enumerate() {
                if (c.name == "p:sp" || c.name == "p:cxnSp")
                    && first_all(c, "p:cNvPr").and_then(|p| attr_i(p, "id")) == id
                {
                    if *seen == occ {
                        path.push(i);
                        return true;
                    }
                    *seen += 1;
                }
                path.push(i);
                if find_path(c, id, occ, path, seen) {
                    return true;
                }
                path.pop();
            }
            false
        }
        let mut path = Vec::new();
        if !find_path(&self.slides[slide].root, loc.shape_id, loc.occ, &mut path, &mut 0) {
            return None;
        }
        let mut node = &mut self.slides[slide].root;
        for i in path {
            node = &mut node.children[i];
        }
        let body = node.child_mut("p:txBody")?;
        let para = body.children.iter_mut().filter(|c| c.name == "a:p").nth(loc.para)?;
        Some((slide, f(para)))
    }
}

fn editable(n: &Node) -> bool {
    matches!(n.name.as_str(), "p:sp" | "p:pic" | "p:graphicFrame" | "p:grpSp" | "p:cxnSp")
}
fn id_of(n: &Node) -> Option<i32> {
    first_all(n, "p:cNvPr").and_then(|p| attr_i(p, "id"))
}
fn is_mine(n: &Node) -> bool {
    matches!(n.name.as_str(), "p:sp" | "p:pic" | "p:cxnSp" | "p:grpSp")
        && first_all(n, "p:cNvPr")
            .and_then(|p| p.attr("name"))
            .is_some_and(|name| name.starts_with("Voffice ") || name.starts_with("VOffice ") || name.starts_with("Documents "))
}
fn props_of(n: &Node) -> Option<&Node> {
    match n.name.as_str() {
        "p:graphicFrame" => Some(n),
        "p:grpSp" => n.child("p:grpSpPr"),
        _ => n.child("p:spPr"),
    }
}
fn xfrm_of(n: &Node) -> Option<&Node> {
    if n.name == "p:graphicFrame" {
        n.child("p:xfrm")
    } else {
        props_of(n).and_then(|p| p.child("a:xfrm"))
    }
}
fn xfrm_xml(x: i64, y: i64, cx: i64, cy: i64) -> String {
    format!("<a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>")
}
const FILLS: [&str; 6] = ["a:noFill", "a:solidFill", "a:gradFill", "a:blipFill", "a:pattFill", "a:grpFill"];

/// The slide size in EMU from `p:sldSz`. A size that is missing, not a number, zero, negative or far outside what
/// PowerPoint allows (1 to 56 inches) cannot be the real one: shapes would be drawn at infinite or near-zero size.
/// Such a size is replaced by the standard 16:9 one (13.333 x 7.5 inches).
fn slide_size_emu(sz: Option<&Node>) -> (f32, f32) {
    const DEFAULT: (f32, f32) = (12_192_000.0, 6_858_000.0);
    // 0.1 inch to 200 inches: wider than PowerPoint's own limits, so files from other producers keep their size.
    let ok = |v: f32| v.is_finite() && (91_440.0..=182_880_000.0).contains(&v);
    let w = sz.and_then(|s| attr_f(s, "cx"));
    let h = sz.and_then(|s| attr_f(s, "cy"));
    match (w, h) {
        (Some(w), Some(h)) if ok(w) && ok(h) => (w, h),
        _ => DEFAULT,
    }
}

/// The grey box drawn in place of a picture that cannot be shown.
pub const PICTURE_GAP_FILL: i32 = 0xFFE8_E8E8_u32 as i32;
pub const PICTURE_GAP_LINE: i32 = 0xFF9E_9E9E_u32 as i32;

/// Adds [Content_Types].xml and _rels/.rels when a damaged file had none, so the saved file opens in PowerPoint
/// (it refuses a package without them). The content types are named from the part names; a list that exists is kept.
fn repair_package_lists(all: &mut Entries) {
    if !all.iter().any(|(n, _)| n == "_rels/.rels") {
        let rels = format!(
            "{HDR}\n<Relationships xmlns=\"{REL_NS}\"><Relationship Id=\"rId1\" Type=\"{REL_TYPE}/officeDocument\" Target=\"ppt/presentation.xml\"/></Relationships>"
        );
        all.push(("_rels/.rels".into(), rels.into_bytes()));
    }
    if all.iter().any(|(n, _)| n == "[Content_Types].xml") {
        return;
    }
    const OX: &str = "application/vnd.openxmlformats-officedocument";
    let defaults = [
        ("rels", "application/vnd.openxmlformats-package.relationships+xml".to_string()),
        ("xml", "application/xml".to_string()),
        ("png", "image/png".to_string()),
        ("jpeg", "image/jpeg".to_string()),
        ("jpg", "image/jpeg".to_string()),
        ("gif", "image/gif".to_string()),
        ("bmp", "image/bmp".to_string()),
        ("tiff", "image/tiff".to_string()),
        ("emf", "image/x-emf".to_string()),
        ("wmf", "image/x-wmf".to_string()),
        ("svg", "image/svg+xml".to_string()),
        ("xlsx", format!("{OX}.spreadsheetml.sheet")),
        ("bin", format!("{OX}.oleObject")),
        ("mp4", "video/mp4".to_string()),
        ("mp3", "audio/mpeg".to_string()),
    ];
    let overrides: [(&str, String); 11] = [
        ("ppt/presentation.xml", format!("{OX}.presentationml.presentation.main+xml")),
        ("ppt/slides/", format!("{OX}.presentationml.slide+xml")),
        ("ppt/slideLayouts/", format!("{OX}.presentationml.slideLayout+xml")),
        ("ppt/slideMasters/", format!("{OX}.presentationml.slideMaster+xml")),
        ("ppt/notesSlides/", format!("{OX}.presentationml.notesSlide+xml")),
        ("ppt/notesMasters/", format!("{OX}.presentationml.notesMaster+xml")),
        ("ppt/theme/", format!("{OX}.theme+xml")),
        ("ppt/charts/", format!("{OX}.drawingml.chart+xml")),
        ("ppt/presProps.xml", format!("{OX}.presentationml.presProps+xml")),
        ("ppt/viewProps.xml", format!("{OX}.presentationml.viewProps+xml")),
        ("ppt/tableStyles.xml", format!("{OX}.presentationml.tableStyles+xml")),
    ];
    let mut ct = format!("{HDR}\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">");
    for (ext, t) in &defaults {
        ct.push_str(&format!("<Default Extension=\"{ext}\" ContentType=\"{t}\"/>"));
    }
    for (name, _) in all.iter() {
        if !name.ends_with(".xml") || name.contains("/_rels/") {
            continue;
        }
        let t = overrides.iter().find(|(p, _)| if p.ends_with('/') { name.starts_with(p) && !name[p.len()..].contains('/') } else { name == p });
        if let Some((_, t)) = t {
            ct.push_str(&format!("<Override PartName=\"/{}\" ContentType=\"{t}\"/>", xml::esc(name)));
        }
    }
    ct.push_str("</Types>");
    all.push(("[Content_Types].xml".into(), ct.into_bytes()));
}

/// The namespaces whose elements the reader knows by a fixed prefix, transitional and Strict.
const CANONICAL_NS: [(&str, &str); 6] = [
    ("http://schemas.openxmlformats.org/presentationml/2006/main", "p"),
    ("http://purl.oclc.org/ooxml/presentationml/main", "p"),
    ("http://schemas.openxmlformats.org/drawingml/2006/main", "a"),
    ("http://purl.oclc.org/ooxml/drawingml/main", "a"),
    ("http://schemas.openxmlformats.org/officeDocument/2006/relationships", "r"),
    ("http://purl.oclc.org/ooxml/officeDocument/relationships", "r"),
];

/// A part whose root names the slide namespaces with other prefixes ("pml:sld", or a default namespace and "<sld>"),
/// renamed to the prefixes the reader looks for ("p:", "a:", "r:"); the root then also declares them, so a save stays
/// valid. XML allows any prefix, and the reader found no shapes in such a slide before. Parts with the usual
/// prefixes are returned as they are.
fn canonical_prefixes(mut root: Node) -> Node {
    let mut map: Vec<(String, &str, &str)> = Vec::new();
    for (k, v) in &root.attrs {
        let pre = if k == "xmlns" {
            ""
        } else if let Some(p) = k.strip_prefix("xmlns:") {
            p
        } else {
            continue;
        };
        if let Some((uri, c)) = CANONICAL_NS.iter().find(|(u, _)| u == v) {
            if pre != *c {
                map.push((pre.to_string(), *c, *uri));
            }
        }
    }
    if map.is_empty() {
        return root;
    }
    let rename = |name: &str, attr: bool| -> Option<String> {
        let (pre, local) = match name.split_once(':') {
            Some((p, l)) => (p, l),
            // An attribute without a prefix is in no namespace; an element without one is in the default namespace.
            None if attr => return None,
            None => ("", name),
        };
        if pre == "xmlns" || (name == "xmlns") {
            return None;
        }
        map.iter().find(|(p, _, _)| p == pre).map(|(_, c, _)| format!("{c}:{local}"))
    };
    let mut stack: Vec<&mut Node> = vec![&mut root];
    while let Some(n) = stack.pop() {
        if let Some(new) = rename(&n.name, false) {
            n.name = new;
        }
        for (k, _) in n.attrs.iter_mut() {
            if let Some(new) = rename(k, true) {
                *k = new;
            }
        }
        stack.extend(n.children.iter_mut());
    }
    for (_, c, uri) in &map {
        let decl = format!("xmlns:{c}");
        if root.attr(&decl).is_none() {
            root.attrs.push((decl, uri.to_string()));
        }
    }
    root
}

/// The grey box for picture `n` in box `b` (x, y, w, h, rotation). Kept out of the tree walk: the walk recurses once per
/// group level, and a larger frame there overflowed the stack on deeply grouped slides.
#[inline(never)]
fn picture_gap(b: [f32; 5], n: &Node) -> SShape {
    SShape {
        x: b[0],
        y: b[1],
        w: b[2],
        h: b[3],
        rotation: b[4],
        fill: Some(PICTURE_GAP_FILL),
        line: Some(PICTURE_GAP_LINE),
        alt_text: alt_of(n),
        ..Default::default()
    }
}

/// Reads a whole `.pptx` package (the Kotlin `Pptx.read`).
pub fn read(data: &[u8]) -> Result<Deck, String> {
    Ok(PptxDoc::from_bytes(data)?.deck())
}

impl DeckEditor for PptxDoc {
    fn version(&self) -> i32 {
        self.version
    }
    fn changed(&self) -> bool {
        !self.dirty.is_empty() || self.rels_dirty
    }
    fn caps(&self) -> Caps {
        Caps {
            supports_objects: true,
            edits_all_objects: true,
            supports_rotation: true,
            supports_builds: true,
            has_slide_numbers: self.has_slide_numbers(),
            supports_tables: true,
            supports_links: true,
            supports_charts: true,
            supports_flip: true,
            supports_groups: true,
            supports_styles: true,
            supports_media: true,
            supports_connectors: true,
            supports_chart_edit: true,
            supports_layout_change: true,
        }
    }

    fn deck(&mut self) -> Deck {
        let Self { entries, imgs, refs, slides, w_e, h_e, .. } = self;
        let (w_e, h_e) = (*w_e, *h_e);
        let mut reader = Reader::new(entries, w_e, h_e, imgs, Some(refs));
        let mut out = Vec::new();
        for s in slides.iter() {
            reader.cur_slide = s.key.clone();
            reader.set_ptr_map(&s.root);
            let mut m = reader.slide(&s.key, &s.root);
            // Hyperlinks are resolved through the slide's relationships.
            let rels: HashMap<String, (String, Option<String>)> = entry(entries, &rel_key_of(&s.key))
                .and_then(|b| xml::parse(b).ok())
                .map(|root| {
                    root.kids("Relationship")
                        .filter_map(|r| {
                            Some((
                                r.attr("Id")?.to_string(),
                                (r.attr("Target").unwrap_or("").to_string(), r.attr("Type").map(|t| t.to_string())),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            // Shape id to its node, made once: a search per shape took minutes on a slide with 30,000 shapes.
            let mut by_id: HashMap<i32, &Node> = HashMap::new();
            if let Some(t) = first_all(&s.root, "p:spTree") {
                for n in t.children.iter().filter(|n| editable(n)) {
                    if let Some(id) = id_of(n) {
                        by_id.entry(id).or_insert(n);
                    }
                }
            }
            for sh in &mut m.shapes {
                if let Some(id) = sh.key {
                    if let Some(n) = by_id.get(&id) {
                        sh.link = link_of_node(&rels, n);
                    }
                }
            }
            let fx = pptx_transition(&s.root);
            let transition = fx.map_or_else(|| Self::transition_of(&s.root), |t| t.kind.id() as i32);
            let notes = {
                // notes_of needs &self; inline it against entries
                notes_of_entries(entries, &s.key)
            };
            out.push(SlideM {
                shapes: m.shapes,
                bg: m.bg,
                notes,
                transition,
                hidden: s.root.attr("show") == Some("0"),
                fx,
                anims: pptx_anims(&s.root),
            });
        }
        let mut d = Deck { slides: out, w_pt: w_e / EMU, h_pt: h_e / EMU };
        sanitize(&mut d);
        d
    }

    fn set_text(&mut self, ref_id: i64, text: &str) {
        let text = text.to_string();
        let done = self.with_para(ref_id, |p| {
            if !p.children.iter().any(|c| c.name == "a:r") {
                return false;
            }
            let mut first = true;
            p.retain_children(|c| {
                if c.name == "a:r" {
                    if first {
                        first = false;
                        true
                    } else {
                        false
                    }
                } else {
                    true
                }
            });
            if let Some(run) = p.children.iter_mut().find(|c| c.name == "a:r") {
                if let Some(t) = run.child_mut("a:t") {
                    set_node_text(t, &text);
                }
            }
            true
        });
        if let Some((slide, true)) = done {
            self.touch(Some(slide));
        }
    }

    fn move_slide(&mut self, i: i32, to: i32) {
        let (i, to) = (i as usize, to as usize);
        if i >= self.slides.len() || to >= self.slides.len() || i == to {
            return;
        }
        let s = self.slides.remove(i);
        self.slides.insert(to, s);
        self.sync_sld_id_lst();
        self.rels_dirty = true;
        self.version += 1;
    }

    fn delete(&mut self, i: i32) {
        let i = i as usize;
        if self.slides.len() <= 1 || i >= self.slides.len() {
            return;
        }
        let s = self.slides.remove(i);
        let rid = s.id_node.attr("r:id").map(|r| r.to_string());
        self.pres_rels.retain_children(|c| Some(c.attr("Id").map(|x| x.to_string())) != Some(rid.clone()) || rid.is_none());
        // (retain above keeps everything when rid is None, as the Kotlin removeAll { Id == null } would
        // only drop relationships without an Id; those do not occur in practice)
        remove_entry(&mut self.entries, &s.key);
        remove_entry(&mut self.entries, &rel_key_of(&s.key));
        if let Some(b) = entry(&self.entries, "[Content_Types].xml").map(|b| b.to_vec()) {
            if let Ok(mut ct) = xml::parse(&b) {
                ct.retain_children(|c| c.attr("PartName") != Some(&format!("/{}", s.key)));
                set_entry(&mut self.entries, "[Content_Types].xml", head(&ct).into_bytes());
            }
        }
        self.dirty.remove(&s.key);
        self.sync_sld_id_lst();
        self.rels_dirty = true;
        self.version += 1;
    }

    fn duplicate(&mut self, i: i32) {
        let i = i as usize;
        let Some(src) = self.slides.get(i) else { return };
        let (src_key, src_root) = (src.key.clone(), src.root.clone());
        let n = max_numbered(&self.entries, "ppt/slides/slide", ".xml") + 1;
        let key = format!("ppt/slides/slide{n}.xml");
        set_entry(&mut self.entries, &key, head(&src_root).into_bytes());
        if let Some(b) = entry(&self.entries, &rel_key_of(&src_key)).map(|b| b.to_vec()) {
            if let Ok(mut r) = xml::parse(&b) {
                r.retain_children(|c| !c.attr("Type").is_some_and(|t| t.ends_with("/notesSlide")));
                set_entry(&mut self.entries, &format!("ppt/slides/_rels/slide{n}.xml.rels"), head(&r).into_bytes());
            }
        }
        ct_add(&mut self.entries, &key, "application/vnd.openxmlformats-officedocument.presentationml.slide+xml");
        let rid = format!("rIdDup{n}");
        self.pres_rels.add(Node::new(
            "Relationship",
            &[("Id", &rid), ("Type", &format!("{REL_TYPE}/slide")), ("Target", &format!("slides/slide{n}.xml"))],
        ));
        let next_id = self
            .slides
            .iter()
            .filter_map(|s| s.id_node.attr("id").and_then(|v| v.parse::<i64>().ok()))
            .max()
            .unwrap_or(255)
            + 1;
        let id_node = Node::new("p:sldId", &[("id", &next_id.to_string()), ("r:id", &rid)]);
        let root = entry(&self.entries, &key).and_then(|b| xml::parse(b).ok()).unwrap_or_default();
        self.slides.insert(i + 1, Src { key, root, id_node });
        self.sync_sld_id_lst();
        self.rels_dirty = true;
        self.version += 1;
    }

    fn write(&mut self) -> Vec<u8> {
        let mut all = self.entries.clone();
        for s in &self.slides {
            if self.dirty.contains(&s.key) {
                set_entry(&mut all, &s.key, head(&s.root).into_bytes());
            }
        }
        set_entry(&mut all, "ppt/presentation.xml", head(&self.pres).into_bytes());
        set_entry(&mut all, "ppt/_rels/presentation.xml.rels", head(&self.pres_rels).into_bytes());
        repair_package_lists(&mut all);
        write_entries(&all, false)
    }

    fn objects(&mut self, slide: i32) -> Vec<SObject> {
        // Boxes from the file are made safe to draw and move (see model::sanitize).
        let mut objs = (|| -> Vec<SObject> {
            let slide = slide as usize;
            let Self { entries, imgs, slides, w_e, h_e, .. } = self;
            let (w_e, h_e) = (*w_e, *h_e);
            let Some(s) = slides.get(slide) else { return Vec::new() };
            let Some(tree) = first_all(&s.root, "p:spTree") else { return Vec::new() };
            let nodes: Vec<Node> = tree.children.iter().filter(|n| editable(n)).cloned().collect();
            let needs_drawn = nodes.iter().any(|n| {
                xfrm_of(n).and_then(|x| x.child("a:ext")).and_then(|e| attr_f(e, "cx")).is_none()
            });
            let drawn: Vec<SShape> = if needs_drawn {
                let mut reader = Reader::new(entries, w_e, h_e, imgs, None);
                reader.slide(&s.key, &s.root).shapes
            } else {
                Vec::new()
            };
            let rels: HashMap<String, (String, Option<String>)> = entry(entries, &rel_key_of(&s.key))
                .and_then(|b| xml::parse(b).ok())
                .map(|root| {
                    root.kids("Relationship")
                        .filter_map(|r| {
                            Some((
                                r.attr("Id")?.to_string(),
                                (r.attr("Target").unwrap_or("").to_string(), r.attr("Type").map(|t| t.to_string())),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut out = Vec::new();
            for n in &nodes {
                let Some(id) = id_of(n) else { continue };
                let xf = xfrm_of(n);
                let off = xf.and_then(|x| x.child("a:off"));
                let ext = xf.and_then(|x| x.child("a:ext"));
                // A placeholder without its own position sits where its layout puts it: use the drawn box.
                let bx: [f32; 4] = match ext.and_then(|e| attr_f(e, "cx")) {
                    Some(cx) => {
                        let cy = ext.and_then(|e| attr_f(e, "cy")).unwrap_or(0.0);
                        [
                            off.and_then(|o| attr_f(o, "x")).unwrap_or(0.0) / w_e,
                            off.and_then(|o| attr_f(o, "y")).unwrap_or(0.0) / h_e,
                            cx / w_e,
                            cy / h_e,
                        ]
                    }
                    None => {
                        let g: Vec<&SShape> = drawn.iter().filter(|sh| sh.key == Some(id)).collect();
                        if g.is_empty() {
                            continue;
                        }
                        let x0 = g.iter().map(|sh| sh.x).fold(f32::INFINITY, f32::min);
                        let y0 = g.iter().map(|sh| sh.y).fold(f32::INFINITY, f32::min);
                        let x1 = g.iter().map(|sh| sh.x + sh.w).fold(f32::NEG_INFINITY, f32::max);
                        let y1 = g.iter().map(|sh| sh.y + sh.h).fold(f32::NEG_INFINITY, f32::max);
                        [x0, y0, x1 - x0, y1 - y0]
                    }
                };
                let ph = n.child("p:nvSpPr").and_then(|p| p.child("p:nvPr")).and_then(|p| p.child("p:ph"));
                let media = if n.name == "p:pic" {
                    let poster = poster_of(entries, &s.key, n);
                    media_of_entries(entries, &s.key, n, poster)
                } else {
                    None
                };
                let kind = if let Some(m) = &media {
                    if m.kind == media::AUDIO { "audio".into() } else { "video".into() }
                } else if n.name == "p:pic" {
                    "picture".into()
                } else if n.name == "p:grpSp" {
                    "group".into()
                } else if n.name == "p:cxnSp" {
                    n.child("p:spPr")
                        .and_then(|p| p.child("a:prstGeom"))
                        .and_then(|g| g.attr("prst"))
                        .unwrap_or("line")
                        .to_string()
                } else if n.name == "p:graphicFrame" {
                    if n.all("a:tbl").is_empty() { "chart".into() } else { "table".into() }
                } else if ph.is_some() || first_all(n, "p:cNvSpPr").and_then(|p| p.attr("txBox")) == Some("1") {
                    "text".into()
                } else {
                    n.child("p:spPr")
                        .and_then(|p| p.child("a:prstGeom"))
                        .and_then(|g| g.attr("prst"))
                        .unwrap_or("custom")
                        .to_string()
                };
                let sp_pr = n.child("p:spPr");
                let label: String = n.all("a:t").iter().map(|t| t.text.as_str()).collect::<String>().trim().chars().take(40).collect();
                let ar = if bx[3] > 0.0 { bx[2] * w_e / (bx[3] * h_e) } else { 1.0 };
                out.push(SObject {
                    id,
                    kind,
                    x: bx[0],
                    y: bx[1],
                    w: bx[2],
                    h: bx[3],
                    color: rgb_of(sp_pr.and_then(|p| p.child("a:solidFill"))),
                    aspect: ar,
                    outline: rgb_of(sp_pr.and_then(|p| p.child("a:ln")).and_then(|l| l.child("a:solidFill"))),
                    rotation: xf.and_then(|x| attr_f(x, "rot")).unwrap_or(0.0) / 60000.0,
                    from_file: !is_mine(n),
                    label,
                    flip_h: xf.is_some_and(|x| x.attr("flipH") == Some("1")),
                    flip_v: xf.is_some_and(|x| x.attr("flipV") == Some("1")),
                    head: line_end(sp_pr.and_then(|p| p.child("a:ln")).and_then(|l| l.child("a:headEnd"))),
                    tail: line_end(sp_pr.and_then(|p| p.child("a:ln")).and_then(|l| l.child("a:tailEnd"))),
                    link: link_of_node(&rels, n),
                    media,
                    alt_text: alt_of(n),
                    crop: if n.name == "p:pic" { crop_of_node(n) } else { None },
                    connector: connector_of_node(n),
                });
            }
            out
        })();
        sanitize_objects(&mut objs);
        objs
    }

    fn add_picture(&mut self, slide: i32, img: &ImageInput) -> bool {
        let slide = slide as usize;
        let Some(s) = self.slides.get(slide) else { return false };
        let s_key = s.key.clone();
        let n = max_image_number(&self.entries) + 1;
        let media_part = format!("ppt/media/image{n}.{}", img.ext);
        set_entry(&mut self.entries, &media_part, img.bytes.clone());
        ct_add_default(&mut self.entries, &img.ext, if img.ext == "png" { "image/png" } else { "image/jpeg" });
        let rel_key = rel_key_of(&s_key);
        let mut rels = entry(&self.entries, &rel_key)
            .and_then(|b| xml::parse(b).ok())
            .unwrap_or_else(|| Node::new("Relationships", &[("xmlns", REL_NS)]));
        let rid = format!("rIdDocImg{n}");
        rels.add(Node::new(
            "Relationship",
            &[("Id", &rid), ("Type", &format!("{REL_TYPE}/image")), ("Target", &format!("../media/image{n}.{}", img.ext))],
        ));
        set_entry(&mut self.entries, &rel_key, head(&rels).into_bytes());
        let aspect = img.w_px as f32 / img.h_px as f32;
        let mut cx = self.w_e * 0.4;
        let mut cy = cx / aspect;
        if cy > self.h_e * 0.7 {
            cy = self.h_e * 0.7;
            cx = cy * aspect;
        }
        let id = self.next_id(slide);
        let xml_text = format!(
            "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Voffice picture {id}\"/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr>\
             <p:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
            xfrm_xml(((self.w_e - cx) / 2.0) as i64, ((self.h_e - cy) / 2.0) as i64, cx as i64, cy as i64)
        );
        self.rels_dirty = true;
        self.add_xml(slide, &xml_text)
    }

    fn add_shape(&mut self, slide: i32, kind: &str, color: i32) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let id = self.next_id(slide);
        let cx = self.w_e * 0.3;
        let cy = self.h_e * 0.3;
        let xml_text = format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Voffice shape {id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}\
             <a:prstGeom prst=\"{}\"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:ln><a:noFill/></a:ln></p:spPr>\
             <p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\"/></a:p></p:txBody></p:sp>",
            xfrm_xml(((self.w_e - cx) / 2.0) as i64, ((self.h_e - cy) / 2.0) as i64, cx as i64, cy as i64),
            esc(kind),
            hex(color)
        );
        self.add_xml(slide, &xml_text)
    }

    fn add_line(&mut self, slide: i32, kind: &str, color: i32, head: i32, tail: i32) -> Option<i32> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        let id = self.next_id(slide);
        let cx = self.w_e * 0.3;
        let cy = self.h_e * 0.2;
        let ln = style::line_xml(&StyleLine {
            color: Some(color as u32),
            width_pt: 2.0,
            dash: style::Dash::Solid,
            head: head as u8,
            tail: tail as u8,
        });
        let xml_text = format!(
            "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"Voffice line {id}\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr>{}\
             <a:prstGeom prst=\"{}\"><a:avLst/></a:prstGeom>{ln}</p:spPr></p:cxnSp>",
            xfrm_xml(((self.w_e - cx) / 2.0) as i64, ((self.h_e - cy) / 2.0) as i64, cx as i64, cy as i64),
            esc(kind)
        );
        if self.add_xml(slide, &xml_text) {
            Some(id)
        } else {
            None
        }
    }

    fn set_line_ends(&mut self, slide: i32, id: i32, head: i32, tail: i32) {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() || self.node_of(slide, id).is_none() {
            return;
        }
        let Some(n) = self.node_of_mut(slide, id) else { return };
        let Some(sp_pr) = n.child_mut("p:spPr") else { return };
        if sp_pr.child("a:ln").is_none() {
            let at = sp_pr
                .children
                .iter()
                .rposition(|c| FILLS.contains(&c.name.as_str()) || c.name == "a:xfrm" || c.name == "a:prstGeom" || c.name == "a:custGeom")
                .map_or(0, |i| i + 1);
            sp_pr.insert(at, Node::new("a:ln", &[]));
        }
        let ln = sp_pr.child_mut("a:ln").unwrap();
        ln.retain_children(|c| c.name != "a:headEnd" && c.name != "a:tailEnd");
        let names = ["none", "triangle", "stealth", "diamond", "oval", "arrow"];
        let at = ln.children.iter().position(|c| c.name == "a:extLst").unwrap_or(ln.children.len());
        let mut ends = Vec::new();
        if head > 0 {
            if let Some(name) = names.get(head as usize) {
                ends.push(Node::new("a:headEnd", &[("type", name)]));
            }
        }
        if tail > 0 {
            if let Some(name) = names.get(tail as usize) {
                ends.push(Node::new("a:tailEnd", &[("type", name)]));
            }
        }
        for (k, e) in ends.into_iter().enumerate() {
            ln.insert(at + k, e);
        }
        self.touch(Some(slide));
    }

    fn flip_object(&mut self, slide: i32, id: i32, horizontal: bool) {
        let slide = slide as usize;
        let Some(n) = self.node_of(slide, id) else { return };
        if n.name == "p:graphicFrame" || n.name == "p:grpSp" {
            return;
        }
        if !self.ensure_xfrm(slide, id) {
            return;
        }
        let Some(n) = self.node_of_mut(slide, id) else { return };
        let Some(xf) = xfrm_of_mut(n) else { return };
        let (rot, fh, fv) = arrange::flip(
            attr_f(xf, "rot").unwrap_or(0.0) / 60000.0,
            xf.attr("flipH") == Some("1"),
            xf.attr("flipV") == Some("1"),
            horizontal,
        );
        let rot_v = (rot * 60000.0) as i64;
        let rot_s = rot_v.to_string();
        xf.set_attr("rot", if rot_v == 0 { None } else { Some(&rot_s) });
        xf.set_attr("flipH", if fh { Some("1") } else { None });
        xf.set_attr("flipV", if fv { Some("1") } else { None });
        self.touch(Some(slide));
    }

    fn order_objects(&mut self, slide: i32, ids: &[i32], how: i32) {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return;
        }
        let drawn = ["p:sp", "p:pic", "p:grpSp", "p:graphicFrame", "p:cxnSp", "mc:AlternateContent"];
        let Some(tree) = self.tree_of(slide) else { return };
        let slots: Vec<usize> = tree.children.iter().enumerate().filter(|(_, c)| drawn.contains(&c.name.as_str())).map(|(i, _)| i).collect();
        let nodes: Vec<Node> = slots.iter().map(|i| tree.children[*i].clone()).collect();
        let sel: Vec<u32> = nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| id_of(n).is_some_and(|id| ids.contains(&id)))
            .map(|(i, _)| i as u32)
            .collect();
        if sel.is_empty() {
            return;
        }
        let how = match how {
            1 => ZMove::Backward,
            2 => ZMove::ToFront,
            3 => ZMove::ToBack,
            _ => ZMove::Forward,
        };
        let order = arrange::reorder(&(0..nodes.len() as u32).collect::<Vec<_>>(), &sel, how);
        let Some(tree) = self.tree_of_mut(slide) else { return };
        for (k, from) in order.iter().enumerate() {
            tree.children[slots[k]] = nodes[*from as usize].clone();
        }
        self.touch(Some(slide));
    }

    fn group_objects(&mut self, slide: i32, ids: &[i32]) -> Option<i32> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        let tree = self.tree_of(slide)?;
        let nodes: Vec<Node> = tree.children.iter().filter(|n| editable(n) && id_of(n).is_some_and(|id| ids.contains(&id))).cloned().collect();
        // PowerPoint groups neither placeholders nor tables.
        if nodes.len() < 2 || nodes.iter().any(|n| !n.all("p:ph").is_empty() || !n.all("a:tbl").is_empty()) {
            return None;
        }
        let mut rects = Vec::new();
        for n in &nodes {
            rects.push(rect_of(n)?);
        }
        let b = arrange::bounds(&rects);
        self.drop_builds(slide, ids);
        let id = self.next_id(slide);
        let l = |v: f32| (v as i64).to_string();
        let off = format!("x=\"{}\" y=\"{}\"", l(b.x), l(b.y));
        let ext = format!("cx=\"{}\" cy=\"{}\"", l(b.w), l(b.h));
        let mut g = parse_frag(&format!(
            "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"Voffice group {id}\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
             <p:grpSpPr><a:xfrm><a:off {off}/><a:ext {ext}/><a:chOff {off}/><a:chExt {ext}/></a:xfrm></p:grpSpPr></p:grpSp>"
        ));
        for n in &nodes {
            g.add(n.clone());
        }
        let tree = self.tree_of_mut(slide)?;
        // The group goes where the last grouped node was: insert it after that node, then take the
        // grouped nodes out (the group itself stays).
        let last_id = id_of(nodes.last().unwrap());
        let at = tree
            .children
            .iter()
            .position(|c| editable(c) && id_of(c) == last_id)
            .unwrap_or(tree.children.len().saturating_sub(1));
        tree.insert(at + 1, g);
        tree.retain_children(|c| !(editable(c) && id_of(c).is_some_and(|cid| ids.contains(&cid))));
        self.touch(Some(slide));
        Some(id)
    }

    fn ungroup_object(&mut self, slide: i32, id: i32) -> Vec<i32> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return Vec::new();
        }
        let Some(g) = self.node_of(slide, id).filter(|n| n.name == "p:grpSp").cloned() else {
            return Vec::new();
        };
        let Some(frame) = rect_of(&g) else { return Vec::new() };
        let xf = xfrm_of(&g);
        let ch = xf
            .and_then(|x| {
                let o = x.child("a:chOff")?;
                let e = x.child("a:chExt")?;
                Some(ARect::new(
                    attr_f(o, "x").unwrap_or(0.0),
                    attr_f(o, "y").unwrap_or(0.0),
                    attr_f(e, "cx").unwrap_or(0.0),
                    attr_f(e, "cy").unwrap_or(0.0),
                ))
            })
            .unwrap_or(frame);
        let rot = xf.and_then(|x| attr_f(x, "rot")).unwrap_or(0.0) / 60000.0;
        let gh = xf.is_some_and(|x| x.attr("flipH") == Some("1"));
        let gv = xf.is_some_and(|x| x.attr("flipV") == Some("1"));
        let mut kids: Vec<Node> = g.children.iter().filter(|c| editable(c) || c.name == "mc:AlternateContent").cloned().collect();
        self.drop_builds(slide, &[id]);
        for k in &mut kids {
            let Some(r0) = rect_of(k) else { continue };
            let r = arrange::child_on_slide(r0, ch, frame);
            let Some(kx) = xfrm_of_mut(k) else { continue };
            let mut kr = attr_f(kx, "rot").unwrap_or(0.0) / 60000.0;
            let mut kh = kx.attr("flipH") == Some("1");
            let mut kv = kx.attr("flipV") == Some("1");
            // The group's own flips and turn now belong to each child: mirrored and turned about the
            // group's centre.
            let gcx = frame.x + frame.w / 2.0;
            let gcy = frame.y + frame.h / 2.0;
            let mut cx = r.x + r.w / 2.0;
            let mut cy = r.y + r.h / 2.0;
            if gh {
                cx = 2.0 * gcx - cx;
                kh = !kh;
                kr = 360.0 - kr;
            }
            if gv {
                cy = 2.0 * gcy - cy;
                kv = !kv;
                kr = 360.0 - kr;
            }
            if rot != 0.0 {
                let a = (rot as f64).to_radians();
                let dx = (cx - gcx) as f64;
                let dy = (cy - gcy) as f64;
                cx = gcx + (dx * a.cos() - dy * a.sin()) as f32;
                cy = gcy + (dx * a.sin() + dy * a.cos()) as f32;
                kr += rot;
            }
            set_rect(kx, ARect::new(cx - r.w / 2.0, cy - r.h / 2.0, r.w, r.h));
            let turn = (((kr % 360.0) + 360.0) % 360.0 * 60000.0) as i64;
            let turn_s = turn.to_string();
            kx.set_attr("rot", if turn == 0 { None } else { Some(&turn_s) });
            kx.set_attr("flipH", if kh { Some("1") } else { None });
            kx.set_attr("flipV", if kv { Some("1") } else { None });
        }
        let Some(tree) = self.tree_of_mut(slide) else { return Vec::new() };
        let Some(at) = tree.children.iter().position(|c| editable(c) && id_of(c) == Some(id) && c.name == "p:grpSp") else {
            return Vec::new();
        };
        tree.children.remove(at);
        tree.order.retain(|item| !matches!(item, xml::Item::Child(i) if *i == at));
        for item in &mut tree.order {
            if let xml::Item::Child(i) = item {
                if *i > at {
                    *i -= 1;
                }
            }
        }
        for (k, kid) in kids.iter().enumerate() {
            tree.insert(at + k, kid.clone());
        }
        self.touch(Some(slide));
        kids.iter().filter_map(|k| id_of(k)).collect()
    }

    fn set_hidden(&mut self, slide: i32, hidden: bool) {
        let slide = slide as usize;
        let Some(s) = self.slides.get_mut(slide) else { return };
        s.root.set_attr("show", if hidden { Some("0") } else { None });
        self.touch(Some(slide));
    }

    fn set_slide_numbers(&mut self, on: bool) {
        for i in 0..self.slides.len() {
            let removed = match self.tree_of_mut(i) {
                Some(tree) => {
                    let before = tree.children.len();
                    tree.retain_children(|c| !is_number_box(c));
                    tree.children.len() != before
                }
                None => false,
            };
            if removed {
                self.touch(Some(i));
            }
            if on {
                let id = self.next_id(i);
                let x = (self.w_e * 0.80) as i64;
                let y = (self.h_e * 0.91) as i64;
                let cx = (self.w_e * 0.16) as i64;
                let cy = (self.h_e * 0.07) as i64;
                let guid = format!("{{{}}}", uuid_upper());
                let xml_text = format!(
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Voffice slide number {id}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr>\
                     <p:txBody><a:bodyPr wrap=\"none\" anchor=\"b\"/><a:lstStyle/><a:p><a:pPr algn=\"r\"/><a:fld id=\"{guid}\" type=\"slidenum\"><a:rPr lang=\"en-US\" sz=\"1200\"><a:solidFill><a:srgbClr val=\"7F7F7F\"/></a:solidFill></a:rPr><a:t>{}</a:t></a:fld><a:endParaRPr lang=\"en-US\" sz=\"1200\"/></a:p></p:txBody></p:sp>",
                    xfrm_xml(x, y, cx, cy),
                    i + 1
                );
                self.add_xml(i, &xml_text);
            }
        }
        self.version += 1;
    }

    fn add_table(&mut self, slide: i32, rows: i32, cols: i32) -> Option<i32> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        let r = rows.clamp(1, 30);
        let c = cols.clamp(1, 12);
        let id = self.next_id(slide);
        let cx = (self.w_e * 0.8) as i64;
        let rh = ((self.h_e * 0.08) as i64).max(370840);
        let cw = cx / c as i64;
        let head = "4F7CAC";
        let ln = |tag: &str| format!("<a:{tag} w=\"12700\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:{tag}>");
        let cell = |row: i32| {
            format!(
                "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\" sz=\"1600\"{}>{}</a:endParaRPr></a:p></a:txBody>\
                 <a:tcPr>{}{}{}{}<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:tcPr></a:tc>",
                if row == 0 { " b=\"1\"" } else { "" },
                if row == 0 {
                    "<a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill>"
                } else {
                    "<a:solidFill><a:srgbClr val=\"1F1F1F\"/></a:solidFill>"
                },
                ln("lnL"),
                ln("lnR"),
                ln("lnT"),
                ln("lnB"),
                if row == 0 { head } else if row % 2 == 1 { "E3EAF3" } else { "F2F5F9" }
            )
        };
        let xml_text = format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Voffice table {id}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>\
             <p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{cx}\" cy=\"{}\"/></p:xfrm>\
             <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"1\" bandRow=\"1\"/><a:tblGrid>{}</a:tblGrid>{}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
            ((self.w_e - cx as f32) / 2.0) as i64,
            (self.h_e * 0.28) as i64,
            rh * r as i64,
            (0..c).map(|_| format!("<a:gridCol w=\"{cw}\"/>")).collect::<String>(),
            (0..r)
                .map(|row| format!("<a:tr h=\"{rh}\">{}</a:tr>", (0..c).map(|_| cell(row)).collect::<String>()))
                .collect::<String>()
        );
        if self.add_xml(slide, &xml_text) {
            Some(id)
        } else {
            None
        }
    }

    fn table_cells(&mut self, slide: i32, id: i32) -> Option<Vec<Vec<String>>> {
        let slide = slide as usize;
        let t = self.tbl_of(slide, id)?;
        Some(
            t.kids("a:tr")
                .map(|tr| {
                    tr.kids("a:tc")
                        .map(|tc| {
                            tc.child("a:txBody").map_or(String::new(), |body| {
                                body.kids("a:p")
                                    .map(|p| p.all("a:t").iter().map(|t| t.text.as_str()).collect::<String>())
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            })
                        })
                        .collect()
                })
                .collect(),
        )
    }

    fn set_table(&mut self, slide: i32, id: i32, cells: &[Vec<String>]) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() || cells.is_empty() || cells.iter().all(|r| r.is_empty()) {
            return false;
        }
        let Some(t) = self.tbl_of(slide, id).cloned() else { return false };
        let rows: Vec<Node> = t.kids("a:tr").cloned().collect();
        if rows.is_empty() {
            return false;
        }
        let merged = merged_in(&t);
        let r = if merged { rows.len() } else { cells.len() };
        let c = if merged {
            rows.iter().map(|row| row.kids("a:tc").count()).max().unwrap_or(0)
        } else {
            cells.iter().map(|row| row.len()).max().unwrap_or(0).max(1)
        };
        if t.child("a:tblGrid").is_none() {
            return false;
        }
        let mut new_tbl = t.clone();
        if !merged {
            // columns: drop the extra, copy the last; the table keeps its width
            let grid = new_tbl.child_mut("a:tblGrid").unwrap();
            let cols: Vec<Node> = grid.kids("a:gridCol").cloned().collect();
            let total: i64 = cols.iter().filter_map(|col| col.attr("w").and_then(|v| v.parse::<i64>().ok())).sum();
            let total = if total > 0 { total } else { (self.w_e * 0.8) as i64 };
            if cols.len() != c {
                grid.retain_children(|ch| ch.name != "a:gridCol");
                for i in 0..c {
                    let mut col = cols.get(i).or_else(|| cols.last()).cloned().unwrap_or_else(|| Node::new("a:gridCol", &[]));
                    col.set_attr("w", Some(&(total / c as i64).to_string()));
                    grid.add(col);
                }
            }
            let keep: Vec<Node> = new_tbl.children.iter().filter(|ch| ch.name != "a:tr").cloned().collect();
            let mut new_rows: Vec<Node> = Vec::new();
            for ri in 0..r {
                let src = rows.get(ri).cloned().unwrap_or_else(|| rows.last().unwrap().clone());
                let tcs: Vec<Node> = src.kids("a:tc").cloned().collect();
                let mut out = src.clone();
                out.children.clear();
                out.order.clear();
                for ch in src.children.iter().filter(|ch| ch.name != "a:tc") {
                    out.add(ch.clone());
                }
                for ci in 0..c {
                    out.add(tcs.get(ci).or_else(|| tcs.last()).cloned().unwrap_or_else(|| Node::new("a:tc", &[])));
                }
                new_rows.push(out);
            }
            new_tbl.children.clear();
            new_tbl.order.clear();
            for ch in keep {
                new_tbl.add(ch);
            }
            let frame_h: i64 = new_rows.iter().filter_map(|row| row.attr("h").and_then(|v| v.parse::<i64>().ok())).sum();
            for row in new_rows {
                new_tbl.add(row);
            }
            // the frame's height follows the rows
            if frame_h > 0 {
                if let Some(n) = self.node_of_mut(slide, id) {
                    if let Some(ext) = n.child_mut("p:xfrm").and_then(|x| x.child_mut("a:ext")) {
                        ext.set_attr("cy", Some(&frame_h.to_string()));
                    }
                }
            }
        }
        for (ri, tr) in new_tbl.children.iter_mut().filter(|ch| ch.name == "a:tr").enumerate() {
            for (ci, tc) in tr.children.iter_mut().filter(|ch| ch.name == "a:tc").enumerate() {
                let text = cells.get(ri).and_then(|row| row.get(ci)).map_or("", |s| s.as_str());
                set_cell_text(tc, text);
            }
        }
        // Put the rebuilt table back into the frame.
        let Some(n) = self.node_of_mut(slide, id) else { return false };
        fn replace_tbl(n: &mut Node, new_tbl: &Node) -> bool {
            for c in &mut n.children {
                if c.name == "a:tbl" {
                    *c = new_tbl.clone();
                    return true;
                }
                if replace_tbl(c, new_tbl) {
                    return true;
                }
            }
            false
        }
        if !replace_tbl(n, &new_tbl) {
            return false;
        }
        self.touch(Some(slide));
        true
    }

    fn table_has_merged_cells(&mut self, slide: i32, id: i32) -> bool {
        let slide = slide as usize;
        self.tbl_of(slide, id).is_some_and(merged_in)
    }
    fn link_of(&mut self, slide: i32, id: i32) -> Option<String> {
        let slide = slide as usize;
        let rels = self.slide_rels(slide);
        link_of_node(&rels, self.node_of(slide, id)?)
    }

    fn set_link(&mut self, slide: i32, id: i32, url: Option<&str>) {
        let slide = slide as usize;
        let Some(s_key) = self.slides.get(slide).map(|s| s.key.clone()) else { return };
        let Some(n) = self.node_of(slide, id) else { return };
        let Some(c_nv_pr) = first_all(n, "p:cNvPr") else { return };
        let old_rid = c_nv_pr.child("a:hlinkClick").and_then(|h| h.attr("r:id")).map(|s| s.to_string());
        if let Some(n) = self.node_of_mut(slide, id) {
            if let Some(c) = first_all_mut(n, "p:cNvPr") {
                c.retain_children(|ch| ch.name != "a:hlinkClick");
            }
        }
        if let Some(old_rid) = &old_rid {
            if self.slide_rels(slide).get(old_rid).and_then(|(_, t)| t.as_deref()).is_some_and(|t| t.ends_with("/hyperlink")) {
                // The old relationship goes too, unless another shape still clicks through it.
                let mut used: HashSet<String> = HashSet::new();
                walk_ref(&self.slides[slide].root, &mut |x| {
                    for (k, v) in &x.attrs {
                        if k == "r:id" || k == "r:embed" || k == "r:link" {
                            used.insert(v.clone());
                        }
                    }
                });
                if !used.contains(old_rid) {
                    let rel_key = rel_key_of(&s_key);
                    if let Some(b) = entry(&self.entries, &rel_key).map(|b| b.to_vec()) {
                        if let Ok(mut rels) = xml::parse(&b) {
                            rels.retain_children(|c| c.attr("Id") != Some(old_rid.as_str()));
                            set_entry(&mut self.entries, &rel_key, head(&rels).into_bytes());
                        }
                    }
                }
            }
        }
        if let Some(link) = url.map(|u| u.trim()).filter(|u| !u.is_empty()) {
            let rid = self.add_slide_rel(slide, "hyperlink", link, &format!("rIdVofLink{id}"), true);
            if let Some(n) = self.node_of_mut(slide, id) {
                if let Some(c) = first_all_mut(n, "p:cNvPr") {
                    // Schema order inside p:cNvPr: a:hlinkClick, a:hlinkMouseOver, a:extLst.
                    c.insert(0, Node::new("a:hlinkClick", &[("r:id", &rid)]));
                }
            }
        }
        self.rels_dirty = true;
        self.touch(Some(slide));
    }

    fn add_chart(
        &mut self,
        slide: i32,
        kind: i32,
        categories: &[String],
        series: &[(String, Vec<f64>)],
        title: &str,
    ) -> Option<i32> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        let cats: Vec<String> = categories.iter().map(|c| c.trim().to_string()).take(200).collect();
        let sers: Vec<(String, Vec<f64>)> = series
            .iter()
            .take(20)
            .map(|(name, values)| {
                let name = name.trim();
                (if name.is_empty() { "Series".to_string() } else { name.to_string() }, values.clone())
            })
            .collect();
        if cats.is_empty() || sers.is_empty() || sers.iter().all(|s| s.1.is_empty()) {
            return None;
        }
        let k = kind.clamp(0, 3);
        // The embedded workbook behind "Edit Data" (Sheet1, as the c:f references name it).
        let book = embedded_workbook(&cats, &sers);
        let n = max_numbered(&self.entries, "ppt/charts/chart", ".xml") + 1;
        let part = format!("ppt/charts/chart{n}.xml");
        set_entry(&mut self.entries, &part, chart_xml(k, &cats, &sers, title.trim(), book.is_some()).into_bytes());
        ct_add(&mut self.entries, &part, "application/vnd.openxmlformats-officedocument.drawingml.chart+xml");
        if let Some(book) = book {
            let e = max_numbered(&self.entries, "ppt/embeddings/Microsoft_Excel_Sheet", ".xlsx") + 1;
            set_entry(&mut self.entries, &format!("ppt/embeddings/Microsoft_Excel_Sheet{e}.xlsx"), book);
            ct_add_default(&mut self.entries, "xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
            let rels = format!(
                "<Relationships xmlns=\"{REL_NS}\"><Relationship Id=\"rId1\" Type=\"{REL_TYPE}/package\" Target=\"../embeddings/Microsoft_Excel_Sheet{e}.xlsx\"/></Relationships>"
            );
            set_entry(&mut self.entries, &format!("ppt/charts/_rels/chart{n}.xml.rels"), head(&parse_frag(&rels)).into_bytes());
        }
        let rid = self.add_slide_rel(slide, "chart", &format!("../charts/chart{n}.xml"), &format!("rIdVofChart{n}"), false);
        let id = self.next_id(slide);
        let cx = (self.w_e * 0.8) as i64;
        let cy = (self.h_e * 0.62) as i64;
        let xml_text = format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Voffice chart {id}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>\
             <p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></p:xfrm>\
             <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"{rid}\"/></a:graphicData></a:graphic></p:graphicFrame>",
            ((self.w_e - cx as f32) / 2.0) as i64,
            (self.h_e * 0.22) as i64
        );
        if self.add_xml(slide, &xml_text) {
            Some(id)
        } else {
            None
        }
    }

    fn update_object(&mut self, slide: i32, id: i32, x: f32, y: f32, w: f32, h: f32, color: Option<i32>) {
        let slide_i = slide;
        let slide = slide as usize;
        let Some(node) = self.node_of(slide, id).cloned() else { return };
        let Some(old) = self.objects(slide_i).into_iter().find(|o| o.id == id) else { return };
        if !self.ensure_xfrm(slide, id) {
            return;
        }
        let cx = w.clamp(0.01, 1.0) * self.w_e;
        let cy = if node.name == "p:pic" { cx / old.aspect } else { h.clamp(0.01, 1.0) * self.h_e };
        let px = (x.clamp(-0.5, 1.0) * self.w_e) as i64;
        let py = (y.clamp(-0.5, 1.0) * self.h_e) as i64;
        let Some(n) = self.node_of_mut(slide, id) else { return };
        let Some(xf) = xfrm_of_mut(n) else { return };
        // A group keeps its children's own coordinate space (chOff / chExt), so they move and scale with it.
        let old_off = xf.child("a:off").cloned();
        let old_ext = xf.child("a:ext").cloned();
        let ch: Vec<Node> = if node.name == "p:grpSp" {
            vec![
                xf.child("a:chOff").cloned().unwrap_or_else(|| {
                    Node::new("a:chOff", &[("x", old_off.as_ref().and_then(|o| o.attr("x")).unwrap_or("0")), ("y", old_off.as_ref().and_then(|o| o.attr("y")).unwrap_or("0"))])
                }),
                xf.child("a:chExt").cloned().unwrap_or_else(|| {
                    Node::new("a:chExt", &[("cx", old_ext.as_ref().and_then(|o| o.attr("cx")).unwrap_or("1")), ("cy", old_ext.as_ref().and_then(|o| o.attr("cy")).unwrap_or("1"))])
                }),
            ]
        } else {
            Vec::new()
        };
        xf.children.clear();
        xf.order.clear();
        xf.add(Node::new("a:off", &[("x", &px.to_string()), ("y", &py.to_string())]));
        xf.add(Node::new("a:ext", &[("cx", &(cx as i64).to_string()), ("cy", &(cy as i64).to_string())]));
        for c in ch {
            xf.add(c);
        }
        if let Some(color) = color {
            if let Some(n) = self.node_of_mut(slide, id) {
                set_fill_node(n, Some(color));
            }
        }
        // An attached connector keeps its ends on their shapes; shapes take their connectors with them.
        if node.name == "p:cxnSp" {
            self.reroute_connector(slide, id);
        } else {
            self.reroute_attached(slide, id);
        }
        let key = self.slides[slide].key.clone();
        self.dirty.insert(key);
        self.version += 1;
    }

    fn remove_object(&mut self, slide: i32, id: i32) {
        let slide_i = slide;
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return;
        }
        let mut removed = false;
        if let Some(tree) = self.tree_of_mut(slide) {
            let before = tree.children.len();
            let mut done = false;
            tree.retain_children(|c| {
                if !done && editable(c) && id_of(c) == Some(id) {
                    done = true;
                    false
                } else {
                    true
                }
            });
            removed = tree.children.len() != before;
        }
        if removed {
            let key = self.slides[slide].key.clone();
            self.dirty.insert(key);
            self.version += 1;
        }
        // Connectors that were attached to it keep their geometry with that end free.
        let mut detached = false;
        if let Some(tree) = self.tree_of_mut(slide) {
            for n in tree.children.iter_mut().filter(|c| c.name == "p:cxnSp") {
                if let Some(pr) = n.child_mut("p:nvCxnSpPr").and_then(|p| p.child_mut("p:cNvCxnSpPr")) {
                    let before = pr.children.len();
                    pr.retain_children(|c| !((c.name == "a:stCxn" || c.name == "a:endCxn") && attr_i(c, "id") == Some(id)));
                    if pr.children.len() != before {
                        detached = true;
                    }
                }
            }
        }
        if detached {
            let key = self.slides[slide].key.clone();
            self.dirty.insert(key);
        }
        // An animation of a shape that is gone makes PowerPoint offer to repair the file: drop it.
        let anims = pptx_anims(&self.slides[slide].root);
        if anims.iter().any(|a| a.key as i32 == id) {
            let rest: Vec<Anim> = anims.into_iter().filter(|a| a.key as i32 != id).collect();
            self.set_anims(slide_i, &rest);
        }
    }

    fn set_fill(&mut self, slide: i32, id: i32, color: Option<i32>) {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() || self.node_of(slide, id).is_none() {
            return;
        }
        if let Some(n) = self.node_of_mut(slide, id) {
            set_fill_node(n, color);
        }
        self.touch(Some(slide));
    }

    fn set_outline(&mut self, slide: i32, id: i32, color: Option<i32>, width_pt: f32) {
        let slide = slide as usize;
        let Some(n) = self.node_of(slide, id) else { return };
        if !matches!(n.name.as_str(), "p:sp" | "p:pic" | "p:cxnSp") || n.child("p:spPr").is_none() {
            return;
        }
        let Some(n) = self.node_of_mut(slide, id) else { return };
        let Some(sp_pr) = n.child_mut("p:spPr") else { return };
        // a line keeps its arrows
        let ends: Vec<Node> = sp_pr
            .child("a:ln")
            .map_or(Vec::new(), |ln| ln.children.iter().filter(|c| c.name == "a:headEnd" || c.name == "a:tailEnd").cloned().collect());
        sp_pr.retain_children(|c| c.name != "a:ln");
        let mut ln = if color.is_none() {
            Node::new("a:ln", &[])
        } else {
            Node::new("a:ln", &[("w", &((width_pt * EMU) as i64).to_string())])
        };
        match color {
            None => ln.add(Node::new("a:noFill", &[])),
            Some(c) => {
                let mut fill = Node::new("a:solidFill", &[]);
                fill.add(Node::new("a:srgbClr", &[("val", &hex(c))]));
                ln.add(fill);
            }
        }
        for e in ends {
            ln.add(e);
        }
        let at = sp_pr
            .children
            .iter()
            .rposition(|c| FILLS.contains(&c.name.as_str()) || c.name == "a:xfrm" || c.name == "a:prstGeom" || c.name == "a:custGeom")
            .map_or(0, |i| i + 1);
        sp_pr.insert(at, ln);
        self.touch(Some(slide));
    }

    fn set_rotation(&mut self, slide: i32, id: i32, degrees: f32) {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() || self.node_of(slide, id).is_none() {
            return;
        }
        if !self.ensure_xfrm(slide, id) {
            return;
        }
        let Some(n) = self.node_of_mut(slide, id) else { return };
        let Some(xf) = xfrm_of_mut(n) else { return };
        let r = ((degrees % 360.0) + 360.0) % 360.0;
        let rot_s = ((r * 60000.0) as i64).to_string();
        xf.set_attr("rot", if r == 0.0 { None } else { Some(&rot_s) });
        self.touch(Some(slide));
    }

    fn duplicate_object(&mut self, slide: i32, id: i32) -> Option<i32> {
        let slide_i = slide;
        let slide = slide as usize;
        if self.slides.get(slide).is_none() || self.node_of(slide, id).is_none() {
            return None;
        }
        self.ensure_xfrm(slide, id); // the copy is placed by its own position
        let mut copy = self.node_of(slide, id)?.clone();
        let new_id = self.next_id(slide);
        // Every id inside (a group has one per child) must be new; the first one is the copy's own.
        let mut next = new_id;
        walk_mut(&mut copy, &mut |x| {
            if x.name == "p:cNvPr" {
                x.set_attr("id", Some(&next.to_string()));
                x.set_attr("name", Some(&format!("Voffice copy {next}")));
                next += 1;
            }
        });
        // A placeholder's copy stays one, so its text keeps the layout's look.
        let tree = self.tree_of_mut(slide)?;
        let at = tree.children.iter().position(|c| editable(c) && id_of(c) == Some(id))?;
        tree.insert(at + 1, copy);
        let o = self.objects(slide_i).into_iter().find(|o| o.id == id);
        if let Some(o) = &o {
            self.update_object(slide_i, new_id, (o.x + 0.03).min(0.95), (o.y + 0.03).min(0.95), o.w, o.h, None);
        }
        if let Some(m) = o.and_then(|o| o.media) {
            self.add_media_timing(slide, new_id, m.kind);
        }
        self.touch(Some(slide));
        Some(new_id)
    }

    fn reorder_object(&mut self, slide: i32, id: i32, forward: bool) {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return;
        }
        let drawn = ["p:sp", "p:pic", "p:grpSp", "p:graphicFrame", "p:cxnSp", "mc:AlternateContent"];
        let Some(tree) = self.tree_of(slide) else { return };
        let Some(i) = tree.children.iter().position(|c| editable(c) && id_of(c) == Some(id)) else { return };
        let j = if forward {
            (i + 1..tree.children.len()).find(|k| drawn.contains(&tree.children[*k].name.as_str()))
        } else {
            (0..i).rev().find(|k| drawn.contains(&tree.children[*k].name.as_str()))
        };
        let Some(j) = j else { return };
        let Some(tree) = self.tree_of_mut(slide) else { return };
        let n = tree.children.remove(i);
        tree.children.insert(j, n);
        // Keep the mixed-content order in step (to_xml does not use it, but stay consistent).
        tree.order.clear();
        for k in 0..tree.children.len() {
            tree.order.push(xml::Item::Child(k));
        }
        self.touch(Some(slide));
    }
    fn add_slide(&mut self, after: i32, layout_id: i32, texts: &[String]) -> bool {
        if self.slides.is_empty() {
            return false;
        }
        let src_idx = (after.max(0) as usize).min(self.slides.len() - 1);
        let src_key = self.slides[src_idx].key.clone();
        let n = max_numbered(&self.entries, "ppt/slides/slide", ".xml") + 1;
        let key = format!("ppt/slides/slide{n}.xml");
        let boxes = layout::boxes(layout_id.max(0) as u32);
        let shapes: String = boxes
            .iter()
            .enumerate()
            .map(|(i, b)| {
                self.text_box_xml(i as i32 + 2, b.x, b.y, b.w, b.h, &text_for(layout_id, b, texts).lines().map(|s| s.to_string()).collect::<Vec<_>>(), b.size_pt, b.bold, b.center, b.bullet)
            })
            .collect();
        let xml_text = format!(
            "<p:sld {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
        );
        set_entry(&mut self.entries, &key, head(&parse_frag(&xml_text)).into_bytes());
        // The new slide uses the layout (and so the master, theme and background) of the slide it follows.
        let layout_rel = entry(&self.entries, &rel_key_of(&src_key))
            .and_then(|b| xml::parse(b).ok())
            .and_then(|root| {
                root.kids("Relationship")
                    .find(|r| r.attr("Type").is_some_and(|t| t.ends_with("/slideLayout")))
                    .map(|r| (r.attr("Type").unwrap_or("").to_string(), r.attr("Target").unwrap_or("").to_string()))
            });
        let rels = format!(
            "<Relationships xmlns=\"{REL_NS}\">{}</Relationships>",
            layout_rel.map_or(String::new(), |(ty, target)| format!(
                "<Relationship Id=\"rId1\" Type=\"{}\" Target=\"{}\"/>",
                esc(&ty),
                esc(&target)
            ))
        );
        set_entry(&mut self.entries, &format!("ppt/slides/_rels/slide{n}.xml.rels"), head(&parse_frag(&rels)).into_bytes());
        ct_add(&mut self.entries, &key, "application/vnd.openxmlformats-officedocument.presentationml.slide+xml");
        let rid = format!("rIdNew{n}");
        self.pres_rels.add(Node::new(
            "Relationship",
            &[("Id", &rid), ("Type", &format!("{REL_TYPE}/slide")), ("Target", &format!("slides/slide{n}.xml"))],
        ));
        let next_sld_id = self
            .slides
            .iter()
            .filter_map(|s| s.id_node.attr("id").and_then(|v| v.parse::<i64>().ok()))
            .max()
            .unwrap_or(255)
            + 1;
        let id_node = Node::new("p:sldId", &[("id", &next_sld_id.to_string()), ("r:id", &rid)]);
        let root = entry(&self.entries, &key).and_then(|b| xml::parse(b).ok()).unwrap_or_default();
        let at = ((after + 1).max(0) as usize).min(self.slides.len());
        self.slides.insert(at, Src { key, root, id_node });
        self.sync_sld_id_lst();
        self.rels_dirty = true;
        self.version += 1;
        true
    }

    fn add_text_box(&mut self, slide: i32, text: &str) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let id = self.next_id(slide);
        let lines: Vec<String> = text.lines().map(|s| s.to_string()).collect();
        let xml_text = self.text_box_xml(id, 0.25, 0.4, 0.5, 0.18, &lines, 24.0, false, false, false);
        self.add_xml(slide, &xml_text)
    }

    fn format_line(&mut self, ref_id: i64, f: &LineFmt) {
        let f = f.clone();
        let done = self.with_para(ref_id, |p| {
            // The line's current level / bullet state (the Kotlin SLine fields).
            let cur_level = p.child("a:pPr").and_then(|n| attr_i(n, "lvl")).unwrap_or(0);
            let cur_bullet = p.child("a:pPr").is_some_and(|n| n.child("a:buChar").is_some() || n.child("a:buAutoNum").is_some());
            for r in p.children.iter_mut().filter(|c| c.name == "a:r") {
                if r.child("a:rPr").is_none() {
                    r.insert(0, Node::new("a:rPr", &[("lang", "en-US")]));
                }
                let rpr = r.child_mut("a:rPr").unwrap();
                if let Some(b) = f.bold {
                    rpr.set_attr("b", Some(if b { "1" } else { "0" }));
                }
                if let Some(i) = f.italic {
                    rpr.set_attr("i", Some(if i { "1" } else { "0" }));
                }
                if let Some(u) = f.underline {
                    rpr.set_attr("u", Some(if u { "sng" } else { "none" }));
                }
                if let Some(sz) = f.size_pt {
                    rpr.set_attr("sz", Some(&((sz * 100.0) as i32).to_string()));
                }
                if let Some(color) = f.color {
                    rpr.retain_children(|c| !["a:solidFill", "a:noFill", "a:gradFill", "a:pattFill", "a:grpFill"].contains(&c.name.as_str()));
                    let at = if rpr.children.first().is_some_and(|c| c.name == "a:ln") { 1 } else { 0 };
                    let mut fill = Node::new("a:solidFill", &[]);
                    fill.add(Node::new("a:srgbClr", &[("val", &hex(color))]));
                    rpr.insert(at, fill);
                }
            }
            if let Some(font) = &f.font {
                for r in p.children.iter_mut().filter(|c| c.name == "a:r") {
                    if r.child("a:rPr").is_none() {
                        r.insert(0, Node::new("a:rPr", &[("lang", "en-US")]));
                    }
                    let rpr = r.child_mut("a:rPr").unwrap();
                    rpr.retain_children(|c| c.name != "a:latin" && c.name != "a:cs");
                    // a:latin comes after the fills and effects, before ea / cs / sym / links
                    let at = rpr
                        .children
                        .iter()
                        .position(|c| ["a:ea", "a:sym", "a:hlinkClick", "a:hlinkMouseOver", "a:rtl", "a:extLst"].contains(&c.name.as_str()))
                        .unwrap_or(rpr.children.len());
                    rpr.insert(at, Node::new("a:latin", &[("typeface", font)]));
                    rpr.insert(at + 1, Node::new("a:cs", &[("typeface", font)]));
                }
            }
            if f.align.is_some() || f.level.is_some() || f.list.is_some() || f.spacing.is_some() {
                if p.child("a:pPr").is_none() {
                    p.insert(0, Node::new("a:pPr", &[]));
                }
                let ppr = p.child_mut("a:pPr").unwrap();
                if let Some(align) = f.align {
                    ppr.set_attr("algn", Some(match align {
                        1 => "ctr",
                        2 => "r",
                        _ => "l",
                    }));
                }
                let lvl = f.level.map(|l| l.clamp(0, 4)).unwrap_or_else(|| attr_i(ppr, "lvl").unwrap_or(cur_level));
                if f.level.is_some() {
                    let lvl_s = lvl.to_string();
                    ppr.set_attr("lvl", if lvl > 0 { Some(&lvl_s) } else { None });
                }
                if let Some(list) = f.list {
                    // the hanging indent that keeps wrapped lines clear of the bullet, deeper by level
                    if list == 0 {
                        ppr.set_attr("marL", Some(&(lvl * 457200).to_string()));
                        ppr.set_attr("indent", Some("0"));
                    } else {
                        ppr.set_attr("marL", Some(&((lvl + 1) * 342900).to_string()));
                        ppr.set_attr("indent", Some("-342900"));
                    }
                    ppr.retain_children(|c| {
                        !["a:buNone", "a:buChar", "a:buAutoNum", "a:buBlip", "a:buFont", "a:buFontTx"].contains(&c.name.as_str())
                    });
                    let bu: Vec<Node> = match list {
                        1 => vec![
                            Node::new("a:buFont", &[("typeface", "Arial")]),
                            Node::new("a:buChar", &[("char", if lvl % 2 == 0 { "•" } else { "–" })]),
                        ],
                        2 => vec![
                            Node::new("a:buFont", &[("typeface", "+mj-lt")]),
                            Node::new(
                                "a:buAutoNum",
                                &[("type", match lvl % 3 {
                                    1 => "alphaLcPeriod",
                                    2 => "romanLcPeriod",
                                    _ => "arabicPeriod",
                                })],
                            ),
                        ],
                        _ => vec![Node::new("a:buNone", &[])],
                    };
                    // after lnSpc / spcBef / spcAft / buClr / buSz, before tabLst / defRPr / extLst
                    let at = ppr
                        .children
                        .iter()
                        .position(|c| ["a:tabLst", "a:defRPr", "a:extLst"].contains(&c.name.as_str()))
                        .unwrap_or(ppr.children.len());
                    for (k, b) in bu.into_iter().enumerate() {
                        ppr.insert(at + k, b);
                    }
                } else if f.level.is_some() && cur_bullet && ppr.attr("marL").is_some() {
                    ppr.set_attr("marL", Some(&((lvl + 1) * 342900).to_string()));
                }
                if let Some(spacing) = f.spacing {
                    ppr.retain_children(|c| c.name != "a:lnSpc");
                    if spacing != 1.0 {
                        let mut ln_spc = Node::new("a:lnSpc", &[]);
                        ln_spc.add(Node::new("a:spcPct", &[("val", &((spacing * 100000.0) as i32).to_string())]));
                        ppr.insert(0, ln_spc);
                    }
                }
            }
        });
        if let Some((slide, _)) = done {
            self.touch(Some(slide));
        }
    }

    fn set_background(&mut self, slide: i32, color: Option<i32>) {
        let slide = slide as usize;
        let Some(s) = self.slides.get_mut(slide) else { return };
        let Some(csld) = s.root.child_mut("p:cSld") else { return };
        csld.retain_children(|c| c.name != "p:bg");
        if let Some(color) = color {
            let mut bg = Node::new("p:bg", &[]);
            let mut pr = Node::new("p:bgPr", &[]);
            let mut fill = Node::new("a:solidFill", &[]);
            fill.add(Node::new("a:srgbClr", &[("val", &hex(color))]));
            pr.add(fill);
            pr.add(Node::new("a:effectLst", &[]));
            bg.add(pr);
            csld.insert(0, bg);
        }
        self.touch(Some(slide));
    }

    fn set_notes(&mut self, slide: i32, text: &str) {
        let slide = slide as usize;
        let Some(s_key) = self.slides.get(slide).map(|s| s.key.clone()) else { return };
        let paras: String = text
            .trim_end()
            .lines()
            .map(|l| {
                if l.is_empty() {
                    "<a:p><a:endParaRPr lang=\"en-US\"/></a:p>".to_string()
                } else {
                    format!("<a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t>{}</a:t></a:r></a:p>", esc(l))
                }
            })
            .collect();
        let rel_key = rel_key_of(&s_key);
        let mut rels = entry(&self.entries, &rel_key)
            .and_then(|b| xml::parse(b).ok())
            .unwrap_or_else(|| Node::new("Relationships", &[("xmlns", REL_NS)]));
        let target = rels
            .kids("Relationship")
            .find(|r| r.attr("Type").is_some_and(|t| t.ends_with("/notesSlide")))
            .and_then(|r| r.attr("Target"))
            .map(|t| t.to_string());
        if let Some(target) = target {
            let path = resolve(&s_key, &target);
            let Some(mut root) = entry(&self.entries, &path).and_then(|b| xml::parse(b).ok()) else { return };
            // Find the body placeholder shape and replace its paragraphs.
            fn find_body<'a>(n: &'a mut Node) -> Option<&'a mut Node> {
                for c in &mut n.children {
                    if c.name == "p:sp" && c.all("p:ph").iter().any(|ph| ph.attr("type") == Some("body")) {
                        return Some(c);
                    }
                    if let Some(found) = find_body(c) {
                        return Some(found);
                    }
                }
                None
            }
            if let Some(body) = find_body(&mut root) {
                if body.child("p:txBody").is_none() {
                    body.add(Node::new("p:txBody", &[]));
                }
                let tx = body.child_mut("p:txBody").unwrap();
                tx.retain_children(|c| c.name != "a:p");
                if tx.child("a:bodyPr").is_none() {
                    tx.insert(0, Node::new("a:bodyPr", &[]));
                }
                let wrapper = parse_frag(&format!("<x {NS}>{paras}</x>"));
                for p in wrapper.children {
                    tx.add(p);
                }
            } else if let Some(tree) = first_all_mut(&mut root, "p:spTree") {
                tree.add(parse_frag(&format!(
                    "<p:sp {NS}><p:nvSpPr><p:cNvPr id=\"90\" name=\"Notes Placeholder\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp>"
                )));
            }
            set_entry(&mut self.entries, &path, head(&root).into_bytes());
            self.version += 1;
            self.rels_dirty = true;
            return;
        }
        if text.trim().is_empty() {
            return;
        }
        // A new notes page needs the presentation's notes master; one is added when the file has none.
        let master = self.ensure_notes_master();
        let n = max_numbered(&self.entries, "ppt/notesSlides/notesSlide", ".xml") + 1;
        let key = format!("ppt/notesSlides/notesSlide{n}.xml");
        let notes_xml = format!(
            "<p:notes {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>\
             <p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Notes Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/>\
             <p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"
        );
        set_entry(&mut self.entries, &key, head(&parse_frag(&notes_xml)).into_bytes());
        let notes_rels = format!(
            "<Relationships xmlns=\"{REL_NS}\">\
             <Relationship Id=\"rId1\" Type=\"{REL_TYPE}/notesMaster\" Target=\"../{}\"/>\
             <Relationship Id=\"rId2\" Type=\"{REL_TYPE}/slide\" Target=\"../slides/{}\"/></Relationships>",
            master.strip_prefix("ppt/").unwrap_or(&master),
            after_last(&s_key, '/')
        );
        set_entry(&mut self.entries, &format!("ppt/notesSlides/_rels/notesSlide{n}.xml.rels"), head(&parse_frag(&notes_rels)).into_bytes());
        ct_add(&mut self.entries, &key, "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml");
        rels.add(Node::new(
            "Relationship",
            &[("Id", &format!("rIdNotes{n}")), ("Type", &format!("{REL_TYPE}/notesSlide")), ("Target", &format!("../notesSlides/notesSlide{n}.xml"))],
        ));
        set_entry(&mut self.entries, &rel_key, head(&rels).into_bytes());
        self.rels_dirty = true;
        self.version += 1;
    }

    fn set_transition(&mut self, slide: i32, kind: i32) {
        let slide = slide as usize;
        let Some(s) = self.slides.get_mut(slide) else { return };
        s.root.retain_children(|c| !is_transition(c));
        if kind != 0 {
            let inner = match kind {
                2 => "<p:push dir=\"l\"/>",
                3 => "<p:wipe dir=\"r\"/>",
                4 => "<p:cover dir=\"l\"/>",
                5 => "<p:zoom/>",
                _ => "<p:fade/>",
            };
            let node = parse_frag(&format!("<p:transition spd=\"med\">{inner}</p:transition>"));
            // Schema order: cSld, clrMapOvr, transition, timing, extLst.
            let after = s.root.children.iter().rposition(|c| c.name == "p:cSld" || c.name == "p:clrMapOvr").map_or(0, |i| i + 1);
            s.root.insert(after, node);
        }
        self.touch(Some(slide));
    }

    fn set_builds(&mut self, slide: i32, keys: &[i32], effects: &[i32]) {
        // Entrance-only on-click animations, one click per shape (distinct keys, in order).
        let mut seen: Vec<i32> = Vec::new();
        for k in keys {
            if !seen.contains(k) {
                seen.push(*k);
            }
        }
        let anims: Vec<Anim> = seen
            .iter()
            .enumerate()
            .map(|(i, k)| Anim::new(*k as u32, EffectClass::Entrance, effects.get(i).copied().unwrap_or(effects::FADE) as u16, Trigger::OnClick, 0, 0))
            .collect();
        self.set_anims(slide, &anims);
    }

    fn set_anims(&mut self, slide: i32, anims: &[Anim]) {
        let slide_i = slide;
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return;
        }
        let media = self.media_timing_pars(slide);
        self.set_pptx_anims(slide, anims);
        if !media.is_empty() {
            // The timing tree was replaced: the media click nodes go back beside the new animations.
            if self.slides[slide].root.child("p:timing").is_none() {
                for par in &media {
                    if let Some(spid) = first_all(par, "p:spTgt").and_then(|t| attr_i(t, "spid")) {
                        let kind = self.media_of(slide_i, spid).map_or(media::VIDEO, |m| m.kind);
                        self.add_media_timing(slide, spid, kind);
                    }
                }
            } else if let Some(lst) = self.slides[slide]
                .root
                .child_mut("p:timing")
                .and_then(|t| first_all_mut(t, "p:cTn").filter(|c| c.attr("nodeType") == Some("tmRoot")))
                .and_then(|c| c.child_mut("p:childTnLst"))
            {
                for par in media {
                    lst.add(par);
                }
            }
        }
        self.touch(Some(slide));
    }

    fn set_transition_fx(&mut self, slide: i32, t: &Transition) {
        let slide = slide as usize;
        let Some(s) = self.slides.get_mut(slide) else { return };
        s.root.retain_children(|c| !is_transition(c));
        let xml_text = fx::transition_pptx_xml(t);
        if !xml_text.is_empty() {
            let node = parse_frag(&xml_text);
            let after = s.root.children.iter().rposition(|c| c.name == "p:cSld" || c.name == "p:clrMapOvr").map_or(0, |i| i + 1);
            s.root.insert(after, node);
        }
        self.touch(Some(slide));
    }
    fn shape_style(&mut self, slide: i32, id: i32) -> Option<ShapeStyle> {
        let slide = slide as usize;
        let sp_pr = self.node_of(slide, id)?.child("p:spPr")?.clone();
        let scheme = self.theme().map_or_else(|| theme::builtin().swap_remove(0).colors, |t| t.colors);
        Some(style::style_from_sppr_with(node_xml(&sp_pr).as_bytes(), &scheme))
    }

    fn set_shape_style(&mut self, slide: i32, id: i32, style: &ShapeStyle) {
        let slide = slide as usize;
        let Some(n) = self.node_of(slide, id) else { return };
        if !matches!(n.name.as_str(), "p:sp" | "p:cxnSp" | "p:pic") {
            return;
        }
        let Some(sp_pr) = n.child("p:spPr").cloned() else { return };
        let applied = parse_frag(&style::apply_sppr(&node_xml(&sp_pr), style));
        if let Some(n) = self.node_of_mut(slide, id) {
            if let Some(slot) = n.children.iter_mut().find(|c| c.name == "p:spPr") {
                *slot = applied;
            }
        }
        self.touch(Some(slide));
    }

    fn set_background_fill(&mut self, slide: i32, fill: Option<&Fill>) {
        let slide_usize = slide as usize;
        if self.slides.get(slide_usize).is_none() {
            return;
        }
        match fill {
            None => self.set_background(slide, None),
            Some(Fill::Solid(c)) => self.set_background(slide, Some(*c as i32)),
            Some(f) => {
                let bg = parse_frag(&style::bg_xml(f));
                self.put_bg(slide_usize, Some(bg));
            }
        }
    }

    fn set_background_picture(&mut self, slide: i32, img: &ImageInput) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let rid = self.add_image_rel(slide, img, "rIdVofBg");
        let bg = parse_frag(&style::bg_xml(&Fill::Picture { rel_id: rid, tile: false }));
        self.put_bg(slide, Some(bg));
        true
    }

    fn apply_background_to_all(&mut self, from: i32) {
        let from = from as usize;
        let Some(src) = self.slides.get(from) else { return };
        let bg = src.root.child("p:cSld").and_then(|c| c.child("p:bg")).cloned();
        let rid = bg.as_ref().and_then(|b| first_all(b, "a:blip")).and_then(|bl| bl.attr("r:embed")).map(|s| s.to_string());
        let target = rid.and_then(|r| self.rels_of(&self.slides[from].key).get(&r).cloned());
        for i in 0..self.slides.len() {
            if i == from {
                continue;
            }
            let mut copy = bg.clone();
            if let (Some(copy), Some(target)) = (&mut copy, &target) {
                // a picture background needs its own relationship on every slide
                let new_rid = self.add_rel(i, target, "rIdVofBg");
                walk_mut(copy, &mut |x| {
                    if x.name == "a:blip" {
                        x.set_attr("r:embed", Some(&new_rid));
                    }
                });
            }
            self.put_bg(i, copy);
        }
    }

    fn theme(&mut self) -> Option<Theme> {
        for k in self.theme_keys() {
            if let Some(bytes) = entry(&self.entries, &k) {
                if let Some(t) = theme::scheme_from_theme_xml(bytes) {
                    return Some(t);
                }
            }
        }
        None
    }

    fn apply_theme(&mut self, theme: &Theme) {
        for k in self.theme_keys() {
            if let Some(bytes) = entry(&self.entries, &k).map(|b| b.to_vec()) {
                let xml_text = String::from_utf8_lossy(&bytes);
                set_entry(&mut self.entries, &k, theme::apply_to_theme_xml(&xml_text, theme).into_bytes());
            }
        }
        self.rels_dirty = true;
        self.version += 1;
    }

    fn set_slide_size(&mut self, w_pt: f32, h_pt: f32, fit: i32) {
        let ow = self.w_pt();
        let oh = self.h_pt();
        if w_pt <= 0.0 || h_pt <= 0.0 || ((ow - w_pt).abs() < 0.01 && (oh - h_pt).abs() < 0.01) {
            return;
        }
        let nw = w_pt * EMU;
        let nh = h_pt * EMU;
        let fit = match fit {
            1 => Fit::Ensure,
            2 => Fit::Maximize,
            _ => Fit::Stretch,
        };
        let font = size::font_scale((ow, oh), (w_pt, h_pt), fit);
        let (w_e, h_e) = (self.w_e, self.h_e);
        let mut keys = Vec::new();
        for s in &mut self.slides {
            rescale_root(&mut s.root, w_e, h_e, nw, nh, ow, oh, w_pt, h_pt, fit, font);
            keys.push(s.key.clone());
        }
        for k in keys {
            self.dirty.insert(k);
        }
        let layout_keys: Vec<String> = self
            .entries
            .iter()
            .map(|(n, _)| n.clone())
            .filter(|n| {
                (n.starts_with("ppt/slideLayouts/") || n.starts_with("ppt/slideMasters/"))
                    && n.ends_with(".xml")
                    && !n[4..].contains("/_rels/")
                    && after_last(n, '/').contains('.')
                    && !n.contains("/_rels/")
            })
            .collect();
        for k in layout_keys {
            if let Some(bytes) = entry(&self.entries, &k).map(|b| b.to_vec()) {
                if let Ok(mut root) = xml::parse(&bytes) {
                    rescale_root(&mut root, w_e, h_e, nw, nh, ow, oh, w_pt, h_pt, fit, font);
                    set_entry(&mut self.entries, &k, head(&root).into_bytes());
                }
            }
        }
        if let Some(slot) = self.pres.children.iter_mut().find(|c| c.name == "p:sldSz") {
            *slot = parse_frag(&size::sld_sz_xml(w_pt, h_pt));
        }
        self.w_e = nw;
        self.h_e = nh;
        self.rels_dirty = true;
        self.version += 1;
    }

    fn add_media(
        &mut self,
        slide: i32,
        bytes: &[u8],
        mime: &str,
        kind: i32,
        poster: Option<&ImageInput>,
        name: &str,
    ) -> Option<i32> {
        let slide = slide as usize;
        let s_key = self.slides.get(slide)?.key.clone();
        if bytes.is_empty() {
            return None;
        }
        let k = kind.clamp(0, 1);
        let ty = if mime.trim().is_empty() {
            if k == media::AUDIO { "audio/mpeg" } else { "video/mp4" }.to_string()
        } else {
            mime.trim().to_string()
        };
        let ext = media::ext_of(&ty, name);
        let n = max_media_number(&self.entries) + 1;
        let part = format!("ppt/media/media{n}.{ext}");
        set_entry(&mut self.entries, &part, bytes.to_vec());
        ct_add_default(&mut self.entries, &ext, &ty);
        let poster_img = poster.cloned().unwrap_or(ImageInput { bytes: media::placeholder_poster(), ext: "png".into(), w_px: 1, h_px: 1 });
        let poster_rid = self.add_image_rel(slide, &poster_img, "rIdVofPoster");
        let file_rid = self.add_slide_rel(
            slide,
            if k == media::AUDIO { "audio" } else { "video" },
            &format!("../media/media{n}.{ext}"),
            &format!("rIdVofMedia{n}"),
            false,
        );
        // PowerPoint also names the part through a p14:media extension with a Microsoft media relationship.
        let rel_key = rel_key_of(&s_key);
        let mut rels = entry(&self.entries, &rel_key)
            .and_then(|b| xml::parse(b).ok())
            .unwrap_or_else(|| Node::new("Relationships", &[("xmlns", REL_NS)]));
        let mut media_rid = format!("rIdVofMediaExt{n}");
        let mut kk = 1;
        while rels.children.iter().any(|c| c.attr("Id") == Some(media_rid.as_str())) {
            media_rid = format!("rIdVofMediaExt{n}_{kk}");
            kk += 1;
        }
        rels.add(Node::new(
            "Relationship",
            &[
                ("Id", &media_rid),
                ("Type", "http://schemas.microsoft.com/office/2007/relationships/media"),
                ("Target", &format!("../media/media{n}.{ext}")),
            ],
        ));
        set_entry(&mut self.entries, &rel_key, head(&rels).into_bytes());
        self.rels_dirty = true;
        {
            let root = &mut self.slides[slide].root;
            if root.attr("xmlns:p14").is_none() {
                root.set_attr("xmlns:p14", Some("http://schemas.microsoft.com/office/powerpoint/2010/main"));
                root.set_attr("xmlns:mc", Some("http://schemas.openxmlformats.org/markup-compatibility/2006"));
                root.set_attr("mc:Ignorable", Some("p14"));
            }
        }
        let id = self.next_id(slide);
        let aspect = if let Some(p) = poster.filter(|p| p.h_px > 0) {
            p.w_px as f32 / p.h_px as f32
        } else if k == media::VIDEO {
            16.0 / 9.0
        } else {
            1.0
        };
        let mut cx = self.w_e * if k == media::VIDEO { 0.5 } else { 0.14 };
        let mut cy = cx / aspect;
        if cy > self.h_e * 0.62 {
            cy = self.h_e * 0.62;
            cx = cy * aspect;
        }
        let file_tag = if k == media::AUDIO { "a:audioFile" } else { "a:videoFile" };
        let label = if k == media::AUDIO { "audio" } else { "video" };
        let xml_text = format!(
            "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Voffice {label} {id}\"{}/>\
             <p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr>\
             <p:nvPr><{file_tag} r:link=\"{file_rid}\"/><p:extLst><p:ext uri=\"{{DAA4B4D4-6D71-4841-9C94-3DE7FCFB9230}}\">\
             <p14:media xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\" r:embed=\"{media_rid}\"/></p:ext></p:extLst></p:nvPr></p:nvPicPr>\
             <p:blipFill><a:blip r:embed=\"{poster_rid}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
             <p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
            if name.trim().is_empty() { String::new() } else { format!(" descr=\"{}\"", esc(name)) },
            xfrm_xml(((self.w_e - cx) / 2.0) as i64, ((self.h_e - cy) / 2.0) as i64, cx as i64, cy as i64)
        );
        if !self.add_xml(slide, &xml_text) {
            return None;
        }
        self.add_media_timing(slide, id, k);
        self.touch(Some(slide));
        Some(id)
    }

    fn media_of(&mut self, slide: i32, id: i32) -> Option<SMedia> {
        let slide = slide as usize;
        let s = self.slides.get(slide)?;
        let n = self.node_of(slide, id)?.clone();
        let poster = poster_of(&self.entries, &s.key, &n);
        media_of_entries(&self.entries, &s.key, &n, poster)
    }

    fn alt_text_of(&mut self, slide: i32, id: i32) -> Option<String> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        alt_of(self.node_of(slide, id)?)
    }

    fn set_alt_text(&mut self, slide: i32, id: i32, text: Option<&str>) {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() || self.node_of(slide, id).is_none() {
            return;
        }
        let t = text.map(|t| t.trim()).filter(|t| !t.is_empty()).map(|t| t.to_string());
        if let Some(n) = self.node_of_mut(slide, id) {
            if let Some(c) = first_all_mut(n, "p:cNvPr") {
                c.set_attr("descr", t.as_deref());
            }
        }
        self.touch(Some(slide));
    }

    fn crop_of(&mut self, slide: i32, id: i32) -> Option<SCrop> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        crop_of_node(self.node_of(slide, id).filter(|n| n.name == "p:pic")?)
    }

    fn set_crop(&mut self, slide: i32, id: i32, crop: Option<SCrop>) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let Some(n) = self.node_of(slide, id).filter(|n| n.name == "p:pic") else { return false };
        if n.child("p:blipFill").is_none() {
            return false;
        }
        let Some(n) = self.node_of_mut(slide, id) else { return false };
        let Some(fill) = n.child_mut("p:blipFill") else { return false };
        fill.retain_children(|c| c.name != "a:srcRect");
        if let Some(crop) = crop.filter(|c| !c.is_empty()) {
            let v = |f: f32| ((f.clamp(0.0, 0.9) * 100000.0) as i32).to_string();
            let at = fill.children.iter().position(|c| c.name == "a:stretch" || c.name == "a:tile").unwrap_or(fill.children.len());
            fill.insert(
                at,
                Node::new("a:srcRect", &[("l", &v(crop.left)), ("t", &v(crop.top)), ("r", &v(crop.right)), ("b", &v(crop.bottom))]),
            );
        }
        self.touch(Some(slide));
        true
    }

    fn replace_picture(&mut self, slide: i32, id: i32, img: &ImageInput) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let Some(n) = self.node_of(slide, id).filter(|n| n.name == "p:pic") else { return false };
        if n.child("p:blipFill").and_then(|f| f.child("a:blip")).is_none() {
            return false;
        }
        let rid = self.add_image_rel(slide, img, "rIdVofRepl");
        if let Some(n) = self.node_of_mut(slide, id) {
            if let Some(blip) = n.child_mut("p:blipFill").and_then(|f| f.child_mut("a:blip")) {
                blip.set_attr("r:link", None);
                blip.set_attr("r:embed", Some(&rid));
            }
        }
        self.touch(Some(slide));
        true
    }
    fn connect_shapes(
        &mut self,
        slide: i32,
        start_id: i32,
        end_id: i32,
        start_side: i32,
        end_side: i32,
        color: i32,
        kind: &str,
    ) -> Option<i32> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none()
            || start_id == end_id
            || self.node_of(slide, start_id).is_none()
            || self.node_of(slide, end_id).is_none()
        {
            return None;
        }
        let id = self.next_id(slide);
        let ln = style::line_xml(&StyleLine { color: Some(color as u32), width_pt: 2.0, dash: style::Dash::Solid, head: 0, tail: 0 });
        let xml_text = format!(
            "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"Voffice connector {id}\"/><p:cNvCxnSpPr>\
             <a:stCxn id=\"{start_id}\" idx=\"{}\"/><a:endCxn id=\"{end_id}\" idx=\"{}\"/>\
             </p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr><p:spPr>{}\
             <a:prstGeom prst=\"{}\"><a:avLst/></a:prstGeom>{ln}</p:spPr></p:cxnSp>",
            connectors::site_of(start_side),
            connectors::site_of(end_side),
            xfrm_xml((self.w_e * 0.35) as i64, (self.h_e * 0.4) as i64, (self.w_e * 0.3) as i64, (self.h_e * 0.2) as i64),
            esc(kind)
        );
        if !self.add_xml(slide, &xml_text) {
            return None;
        }
        self.reroute_connector(slide, id);
        self.touch(Some(slide));
        Some(id)
    }

    fn connector_of(&mut self, slide: i32, id: i32) -> Option<SConnector> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        connector_of_node(self.node_of(slide, id)?)
    }

    fn set_connector_ends(
        &mut self,
        slide: i32,
        id: i32,
        start_id: Option<i32>,
        start_side: i32,
        end_id: Option<i32>,
        end_side: i32,
    ) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let Some(n) = self.node_of(slide, id).filter(|n| n.name == "p:cxnSp") else { return false };
        if n.child("p:nvCxnSpPr").and_then(|p| p.child("p:cNvCxnSpPr")).is_none() {
            return false;
        }
        if start_id.is_some_and(|s| self.node_of(slide, s).is_none()) {
            return false;
        }
        if end_id.is_some_and(|e| self.node_of(slide, e).is_none()) {
            return false;
        }
        let Some(n) = self.node_of_mut(slide, id) else { return false };
        let Some(pr) = n.child_mut("p:nvCxnSpPr").and_then(|p| p.child_mut("p:cNvCxnSpPr")) else { return false };
        pr.retain_children(|c| c.name != "a:stCxn" && c.name != "a:endCxn");
        let at = pr.children.iter().position(|c| c.name == "a:extLst").unwrap_or(pr.children.len());
        let mut ends = Vec::new();
        if let Some(s) = start_id {
            ends.push(Node::new("a:stCxn", &[("id", &s.to_string()), ("idx", &connectors::site_of(start_side).to_string())]));
        }
        if let Some(e) = end_id {
            ends.push(Node::new("a:endCxn", &[("id", &e.to_string()), ("idx", &connectors::site_of(end_side).to_string())]));
        }
        for (k, e) in ends.into_iter().enumerate() {
            pr.insert(at + k, e);
        }
        self.reroute_connector(slide, id);
        self.touch(Some(slide));
        true
    }

    fn chart_of(&mut self, slide: i32, id: i32) -> Option<SChart> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        let n = self.node_of(slide, id)?.clone();
        let part = self.chart_part_of(slide, &n)?;
        chart_of_node(&xml::parse(entry(&self.entries, &part)?).ok()?)
    }

    fn update_chart(
        &mut self,
        slide: i32,
        id: i32,
        categories: &[String],
        series: &[(String, Vec<f64>)],
        title: &str,
    ) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let Some(n) = self.node_of(slide, id).cloned() else { return false };
        let Some(part) = self.chart_part_of(slide, &n) else { return false };
        let Some(mut root) = entry(&self.entries, &part).and_then(|b| xml::parse(b).ok()) else { return false };
        let cats: Vec<String> = categories.iter().map(|c| c.trim().to_string()).take(200).collect();
        let sers: Vec<(String, Vec<f64>)> = series
            .iter()
            .take(20)
            .map(|(name, values)| {
                let name = name.trim();
                (if name.is_empty() { "Series".to_string() } else { name.to_string() }, values.clone())
            })
            .collect();
        if cats.is_empty() || sers.is_empty() || sers.iter().all(|s| s.1.is_empty()) {
            return false;
        }
        let chart_types = [
            "c:barChart", "c:bar3DChart", "c:lineChart", "c:line3DChart", "c:areaChart", "c:pieChart",
            "c:pie3DChart", "c:doughnutChart", "c:scatterChart", "c:radarChart",
        ];
        let Some(chart_el) = root.child_mut("c:chart") else { return false };
        let Some(plot) = chart_el.child_mut("c:plotArea") else { return false };
        if !plot.children.iter().any(|c| chart_types.contains(&c.name.as_str())) {
            return false;
        }
        let last = cats.len() + 1;
        // Existing series in order, as (host index, series index) into the plot's children.
        let mut existing: Vec<(usize, usize)> = Vec::new();
        for (hi, host) in plot.children.iter().enumerate() {
            if chart_types.contains(&host.name.as_str()) {
                for (si, ser) in host.children.iter().enumerate() {
                    if ser.name == "c:ser" {
                        existing.push((hi, si));
                    }
                }
            }
        }
        let template = existing.first().map(|(hi, si)| plot.children[*hi].children[*si].clone());
        for (i, (name, values)) in sers.iter().enumerate() {
            let (hi, si) = match existing.get(i) {
                Some(&(hi, si)) => (hi, si),
                None => {
                    let extra = template
                        .clone()
                        .unwrap_or_else(|| parse_frag(&format!("<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/></c:ser>")));
                    let host_idx = plot.children.iter().position(|c| chart_types.contains(&c.name.as_str())).unwrap();
                    let host = &mut plot.children[host_idx];
                    let at = host
                        .children
                        .iter()
                        .position(|c| ["c:dLbls", "c:gapWidth", "c:overlap", "c:axId", "c:extLst"].contains(&c.name.as_str()))
                        .unwrap_or(host.children.len());
                    host.insert(at, extra);
                    (host_idx, at)
                }
            };
            let ser = &mut plot.children[hi].children[si];
            set_ser(ser, i, name, values, &cats, last);
        }
        // Drop series beyond the new count (from the back so indices stay valid).
        for (hi, si) in existing.iter().skip(sers.len()).rev() {
            plot.children[*hi].children.remove(*si);
        }
        // Title: set, make or remove, with autoTitleDeleted saying which.
        let t = title.trim().to_string();
        let chart_el = root.child_mut("c:chart").unwrap();
        chart_el.retain_children(|c| c.name != "c:title");
        if !t.is_empty() {
            chart_el.insert(
                0,
                parse_frag(&format!(
                    "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1800\" b=\"1\"/></a:pPr>\
                     <a:r><a:rPr lang=\"en-US\" sz=\"1800\" b=\"1\"/><a:t>{}</a:t></a:r><a:endParaRPr lang=\"en-US\"/></a:p></c:rich></c:tx>\
                     <c:overlay val=\"0\"/></c:title>",
                    esc(&t)
                )),
            );
        }
        if let Some(auto) = chart_el.child_mut("c:autoTitleDeleted") {
            auto.attrs = vec![("val".into(), if t.is_empty() { "1".into() } else { "0".into() })];
        } else {
            chart_el.insert(
                if t.is_empty() { 0 } else { 1 },
                Node::new("c:autoTitleDeleted", &[("val", if t.is_empty() { "1" } else { "0" })]),
            );
        }
        // The embedded workbook is rewritten with the same table (or added when the chart had none).
        if let Some(book) = embedded_workbook(&cats, &sers) {
            let chart_rel_key = rel_key_of(&part);
            let mut chart_rels = entry(&self.entries, &chart_rel_key)
                .and_then(|b| xml::parse(b).ok())
                .unwrap_or_else(|| Node::new("Relationships", &[("xmlns", REL_NS)]));
            let old_target = root
                .child("c:externalData")
                .and_then(|e| e.attr("r:id"))
                .and_then(|rid| chart_rels.kids("Relationship").find(|r| r.attr("Id") == Some(rid)))
                .and_then(|r| r.attr("Target"))
                .map(|t| t.to_string());
            if let Some(old_target) = old_target {
                set_entry(&mut self.entries, &resolve(&part, &old_target), book);
            } else {
                let e = max_numbered(&self.entries, "ppt/embeddings/Microsoft_Excel_Sheet", ".xlsx") + 1;
                set_entry(&mut self.entries, &format!("ppt/embeddings/Microsoft_Excel_Sheet{e}.xlsx"), book);
                ct_add_default(&mut self.entries, "xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
                let mut rid = "rId1".to_string();
                let mut kk = 1;
                while chart_rels.children.iter().any(|c| c.attr("Id") == Some(rid.as_str())) {
                    rid = format!("rId{kk}");
                    kk += 1;
                }
                chart_rels.add(Node::new(
                    "Relationship",
                    &[
                        ("Id", &rid),
                        ("Type", &format!("{REL_TYPE}/package")),
                        ("Target", &format!("../embeddings/Microsoft_Excel_Sheet{e}.xlsx")),
                    ],
                ));
                set_entry(&mut self.entries, &chart_rel_key, head(&chart_rels).into_bytes());
                if let Some(ext) = root.child_mut("c:externalData") {
                    ext.set_attr("r:id", Some(&rid));
                } else {
                    let mut node = Node::new("c:externalData", &[("r:id", &rid)]);
                    node.add(Node::new("c:autoUpdate", &[("val", "0")]));
                    let at = root
                        .children
                        .iter()
                        .position(|c| ["c:printSettings", "c:userShapes", "c:extLst"].contains(&c.name.as_str()))
                        .unwrap_or(root.children.len());
                    root.insert(at, node);
                }
            }
        }
        set_entry(&mut self.entries, &part, head(&root).into_bytes());
        self.rels_dirty = true;
        self.touch(Some(slide));
        true
    }

    fn change_layout(&mut self, slide: i32, layout_id: i32) -> bool {
        let slide_i = slide;
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        if !layout::ALL.contains(&(layout_id.max(0) as u32)) || layout_id < 0 {
            return false;
        }
        if layout_id == layout::BLANK as i32 {
            self.touch(Some(slide));
            return true;
        }
        let Some(tree) = self.tree_of(slide).cloned() else { return false };
        fn ph_type(n: &Node) -> Option<&str> {
            n.child("p:nvSpPr").and_then(|p| p.child("p:nvPr")).and_then(|p| p.child("p:ph")).and_then(|p| p.attr("type"))
        }
        fn is_text(n: &Node) -> bool {
            n.name == "p:sp"
                && n.child("p:txBody").is_some()
                && (n.child("p:nvSpPr").and_then(|p| p.child("p:nvPr")).and_then(|p| p.child("p:ph")).is_some()
                    || first_all(n, "p:cNvSpPr").and_then(|p| p.attr("txBox")) == Some("1")
                    || first_all(n, "p:cNvPr").and_then(|p| p.attr("name")).is_some_and(|name| name.starts_with("Voffice text")))
        }
        let texts: Vec<Node> = tree.children.iter().filter(|n| is_text(n)).cloned().collect();
        let title = texts
            .iter()
            .find(|n| matches!(ph_type(n), Some("title" | "ctrTitle")))
            .or_else(|| texts.first())
            .cloned();
        let title_id = title.as_ref().and_then(|n| id_of(n));
        let subtitle = texts
            .iter()
            .find(|n| id_of(n) != title_id && matches!(ph_type(n), Some("subTitle" | "subtitle")))
            .cloned();
        let subtitle_id = subtitle.as_ref().and_then(|n| id_of(n));
        let mut body: Vec<Node> = texts.iter().cloned().collect();
        body.retain(|n| id_of(n) != title_id && id_of(n) != subtitle_id);
        let boxes = layout::boxes(layout_id as u32);
        let mut placed: Vec<(i32, LayoutBox)> = Vec::new();
        // Title, subtitle and the body columns first; headings and the picture take what is left.
        for which in 0..=6u8 {
            let Some(bx) = boxes.iter().find(|b| b.role as u8 == which) else { continue };
            let node_id: Option<i32> = match which {
                0 => title_id,
                1 => subtitle_id.or_else(|| {
                    if body.is_empty() {
                        None
                    } else {
                        id_of(&body.remove(0))
                    }
                }),
                6 => tree
                    .children
                    .iter()
                    .find(|n| n.name == "p:pic" && id_of(n).is_some_and(|id| self.media_of(slide_i, id).is_none()))
                    .and_then(|n| id_of(n)),
                _ => {
                    if body.is_empty() {
                        None
                    } else {
                        id_of(&body.remove(0))
                    }
                }
            };
            match node_id {
                Some(id) => placed.push((id, *bx)),
                None => {
                    let id = self.next_id(slide);
                    let xml_text = self.text_box_xml(
                        id,
                        bx.x,
                        bx.y,
                        bx.w,
                        bx.h,
                        &[if which == 6 { "Picture".to_string() } else { String::new() }],
                        bx.size_pt,
                        bx.bold,
                        bx.center,
                        bx.bullet,
                    );
                    if self.add_xml(slide, &xml_text) && self.node_of(slide, id).is_some() {
                        placed.push((id, *bx));
                    }
                }
            }
        }
        for (id, bx) in &placed {
            self.set_box_fractions(slide, *id, bx.x, bx.y, bx.w, bx.h, None, None);
        }
        // The moved text takes the layout's sizes (its words are untouched).
        let deck = self.deck();
        if let Some(slide_m) = deck.slides.get(slide) {
            for sh in &slide_m.shapes {
                let Some(bx) = sh.key.and_then(|k| placed.iter().find(|(id, _)| *id == k).map(|(_, b)| b)) else {
                    continue;
                };
                if bx.role != Role::Picture {
                    for line in &sh.lines {
                        if let Some(ref_id) = line.ref_id {
                            self.format_line(ref_id, &LineFmt { bold: Some(bx.bold), size_pt: Some(bx.size_pt), ..Default::default() });
                        }
                    }
                }
            }
        }
        self.touch(Some(slide));
        true
    }

    fn merge_table_cells(&mut self, slide: i32, id: i32, r1: i32, c1: i32, r2: i32, c2: i32) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let Some(t) = self.tbl_of(slide, id).cloned() else { return false };
        let rows: Vec<Node> = t.kids("a:tr").cloned().collect();
        let (ra, rb, ca, cb) = (r1.min(r2), r1.max(r2), c1.min(c2), c1.max(c2));
        if ra < 0 || ca < 0 || rb as usize >= rows.len() || (ra == rb && ca == cb) {
            return false;
        }
        let grid: Vec<Vec<Node>> = rows.iter().map(|tr| tr.kids("a:tc").cloned().collect()).collect();
        if grid.iter().any(|row| cb as usize >= row.len()) {
            return false;
        }
        for r in ra..=rb {
            for c in ca..=cb {
                let tc = &grid[r as usize][c as usize];
                if tc.attr("hMerge").is_some() || tc.attr("vMerge").is_some() {
                    return false;
                }
                let (gs, rs) = cell_span(tc);
                if (gs > 1 || rs > 1) && !(r == ra && c == ca) {
                    return false;
                }
            }
        }
        let mut new_tbl = t.clone();
        let mut extra: Vec<String> = Vec::new();
        for r in ra..=rb {
            for c in ca..=cb {
                if r == ra && c == ca {
                    continue;
                }
                let tc = &grid[r as usize][c as usize];
                if let Some(text) = tc.child("a:txBody").map(|body| {
                    body.kids("a:p")
                        .map(|p| p.all("a:t").iter().map(|t| t.text.as_str()).collect::<String>())
                        .collect::<Vec<_>>()
                        .join("\n")
                }) {
                    if !text.trim().is_empty() {
                        extra.push(text);
                    }
                }
                if let Some(cell) = tbl_cell_mut(&mut new_tbl, r as usize, c as usize) {
                    set_cell_text(cell, "");
                    if c > ca {
                        cell.set_attr("hMerge", Some("1"));
                    }
                    if r > ra {
                        cell.set_attr("vMerge", Some("1"));
                    }
                }
            }
        }
        if let Some(anchor) = tbl_cell_mut(&mut new_tbl, ra as usize, ca as usize) {
            anchor.set_attr("hMerge", None);
            anchor.set_attr("vMerge", None);
            if cb > ca {
                anchor.set_attr("gridSpan", Some(&(cb - ca + 1).to_string()));
            }
            if rb > ra {
                anchor.set_attr("rowSpan", Some(&(rb - ra + 1).to_string()));
            }
        }
        if !extra.is_empty() {
            let own = grid[ra as usize][ca as usize]
                .child("a:txBody")
                .map_or(String::new(), |body| {
                    body.kids("a:p")
                        .map(|p| p.all("a:t").iter().map(|t| t.text.as_str()).collect::<String>())
                        .collect::<Vec<_>>()
                        .join("\n")
                });
            let text = std::iter::once(own).chain(extra).filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join("\n");
            if let Some(anchor) = tbl_cell_mut(&mut new_tbl, ra as usize, ca as usize) {
                set_cell_text(anchor, &text);
            }
        }
        if !self.replace_tbl(slide, id, &new_tbl) {
            return false;
        }
        self.touch(Some(slide));
        true
    }

    fn split_table_cell(&mut self, slide: i32, id: i32, row: i32, col: i32) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let Some(t) = self.tbl_of(slide, id).cloned() else { return false };
        let grid: Vec<Vec<Node>> = t.kids("a:tr").map(|tr| tr.kids("a:tc").cloned().collect()).collect();
        for r in 0..grid.len() {
            for c in 0..grid[r].len() {
                let (gs, rs) = cell_span(&grid[r][c]);
                if (gs > 1 || rs > 1) && row >= r as i32 && row < r as i32 + rs && col >= c as i32 && col < c as i32 + gs {
                    let mut new_tbl = t.clone();
                    if let Some(cell) = tbl_cell_mut(&mut new_tbl, r, c) {
                        cell.set_attr("gridSpan", None);
                        cell.set_attr("rowSpan", None);
                    }
                    for rr in r..(r + rs as usize).min(grid.len()) {
                        for cc in c..(c + gs as usize).min(grid[rr].len()) {
                            if let Some(cell) = tbl_cell_mut(&mut new_tbl, rr, cc) {
                                cell.set_attr("hMerge", None);
                                cell.set_attr("vMerge", None);
                            }
                        }
                    }
                    if !self.replace_tbl(slide, id, &new_tbl) {
                        return false;
                    }
                    self.touch(Some(slide));
                    return true;
                }
            }
        }
        false
    }

    fn table_style_of(&mut self, slide: i32, id: i32) -> Option<String> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        let t = self.tbl_of(slide, id)?;
        let guid = t.child("a:tblPr")?.child("a:tableStyleId").map(|n| n.text.trim().to_string()).filter(|s| !s.is_empty())?;
        Some(
            TABLE_STYLES
                .iter()
                .find(|(_, def)| def[0].eq_ignore_ascii_case(&guid))
                .map_or(guid, |(name, _)| name.to_string()),
        )
    }

    fn set_table_style(&mut self, slide: i32, id: i32, style: &str) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let Some(t) = self.tbl_of(slide, id).cloned() else { return false };
        let def = TABLE_STYLES.iter().find(|(name, _)| *name == style.to_lowercase()).map(|(_, d)| *d);
        if def.is_none() && style != "none" && !style.starts_with('{') {
            return false;
        }
        let mut new_tbl = t.clone();
        if new_tbl.child("a:tblPr").is_none() {
            new_tbl.insert(0, Node::new("a:tblPr", &[]));
        }
        {
            let pr = new_tbl.child_mut("a:tblPr").unwrap();
            pr.retain_children(|c| c.name != "a:tableStyleId");
            if style == "none" {
                pr.set_attr("firstRow", None);
                pr.set_attr("bandRow", None);
            } else {
                pr.set_attr("firstRow", Some("1"));
                pr.set_attr("bandRow", Some("1"));
                let mut id_node = Node::new("a:tableStyleId", &[]);
                set_node_text(&mut id_node, def.map_or(style, |d| d[0]));
                pr.add(id_node);
            }
        }
        // The style's fills replace any the cells carry themselves.
        walk_mut(&mut new_tbl, &mut |x| {
            if x.name == "a:tcPr" {
                x.retain_children(|c| !FILLS.contains(&c.name.as_str()));
            }
        });
        if !self.replace_tbl(slide, id, &new_tbl) {
            return false;
        }
        if let Some([guid, head_c, band1, band2]) = def {
            let part = |tag: &str, fill: &str, bold: bool| {
                format!(
                    "<a:{tag}><a:tcStyle><a:tcBdr>{}</a:tcBdr><a:fill><a:solidFill><a:srgbClr val=\"{fill}\"/></a:solidFill></a:fill></a:tcStyle>{}</a:{tag}>",
                    ["top", "left", "bottom", "right", "insideH", "insideV"]
                        .iter()
                        .map(|e| format!("<a:{e}><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:ln></a:{e}>"))
                        .collect::<String>(),
                    if bold {
                        "<a:tcTxStyle><a:fontRef idx=\"minor\"><a:schemeClr val=\"lt1\"/></a:fontRef></a:tcTxStyle>"
                    } else {
                        ""
                    }
                )
            };
            let style_xml = format!(
                "<a:tblStyle styleId=\"{guid}\" styleName=\"Voffice {}\">{}{}{}{}</a:tblStyle>",
                style.to_lowercase(),
                part("wholeTbl", band2, false),
                part("band1H", band1, false),
                part("band2H", band2, false),
                part("firstRow", head_c, true)
            );
            let part_name = "ppt/tableStyles.xml";
            let mut lst = entry(&self.entries, part_name)
                .and_then(|b| xml::parse(b).ok())
                .unwrap_or_else(|| {
                    Node::new(
                        "a:tblStyleLst",
                        &[("xmlns:a", "http://schemas.openxmlformats.org/drawingml/2006/main"), ("def", guid)],
                    )
                });
            lst.retain_children(|c| !(c.name == "a:tblStyle" && c.attr("styleId").is_some_and(|s| s.eq_ignore_ascii_case(guid))));
            lst.add(parse_frag(&style_xml));
            set_entry(&mut self.entries, part_name, head(&lst).into_bytes());
            ct_add(&mut self.entries, part_name, "application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml");
            if !self.pres_rels.kids("Relationship").any(|r| r.attr("Type").is_some_and(|t| t.ends_with("/tableStyles"))) {
                let mut rid = "rIdVofTableStyles".to_string();
                let mut kk = 1;
                while self.pres_rels.children.iter().any(|c| c.attr("Id") == Some(rid.as_str())) {
                    rid = format!("rIdVofTableStyles{kk}");
                    kk += 1;
                }
                self.pres_rels.add(Node::new(
                    "Relationship",
                    &[("Id", &rid), ("Type", &format!("{REL_TYPE}/tableStyles")), ("Target", "tableStyles.xml")],
                ));
                self.rels_dirty = true;
            }
        }
        self.touch(Some(slide));
        true
    }
}

/// The hyperlink of a shape: a:hlinkClick inside its p:cNvPr, resolved through the slide's relationships.
/// A click that jumps to another slide is not a web link and gives null.
fn link_of_node(rels: &HashMap<String, (String, Option<String>)>, n: &Node) -> Option<String> {
    let rid = first_all(n, "p:cNvPr")?.child("a:hlinkClick")?.attr("r:id")?;
    let (target, ty) = rels.get(rid)?;
    if !target.trim().is_empty() && (ty.is_none() || ty.as_deref().is_some_and(|t| t.ends_with("/hyperlink"))) {
        Some(target.clone())
    } else {
        None
    }
}

fn notes_of_entries(entries: &Entries, key: &str) -> String {
    let Some(rel) = entry(entries, &rel_key_of(key)).and_then(|b| xml::parse(b).ok()) else {
        return String::new();
    };
    let Some(target) = rel
        .kids("Relationship")
        .find(|r| r.attr("Type").is_some_and(|t| t.ends_with("/notesSlide")))
        .and_then(|r| r.attr("Target"))
    else {
        return String::new();
    };
    let path = resolve(key, target);
    let Some(root) = entry(entries, &path).and_then(|b| xml::parse(b).ok()) else {
        return String::new();
    };
    let Some(body) = root.all("p:sp").into_iter().find(|sp| sp.all("p:ph").iter().any(|ph| ph.attr("type") == Some("body"))) else {
        return String::new();
    };
    body.all("a:p")
        .iter()
        .map(|p| p.all("a:t").iter().map(|t| t.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn poster_of(entries: &Entries, slide_key: &str, n: &Node) -> Option<Picture> {
    let rid = first_all(n, "a:blip")?.attr("r:embed")?;
    let rels = entry(entries, &rel_key_of(slide_key)).and_then(|b| xml::parse(b).ok())?;
    let target = rels.kids("Relationship").find(|r| r.attr("Id") == Some(rid))?.attr("Target")?;
    entry(entries, &resolve(slide_key, target)).and_then(|b| Picture::of(b.to_vec()))
}

/// [`Reader::media_of`] against raw entries (external relationships excluded, as in the reader).
fn media_of_entries(entries: &Entries, part: &str, n: &Node, poster: Option<Picture>) -> Option<SMedia> {
    let nv_pr = first_all(n, "p:nvPr")?;
    let mut kind: Option<i32> = None;
    let mut rid: Option<String> = None;
    if let Some(v) = nv_pr.child("a:videoFile") {
        kind = Some(media::VIDEO);
        rid = v.attr("r:link").map(|s| s.to_string());
    }
    if let Some(v) = nv_pr.child("a:audioFile") {
        kind = Some(media::AUDIO);
        rid = v.attr("r:link").map(|s| s.to_string());
    }
    if rid.is_none() {
        let ext = nv_pr.all("p:ext").into_iter().find(|e| e.children.iter().any(|c| c.name.ends_with(":media")));
        rid = ext
            .and_then(|e| e.children.iter().find(|c| c.name.ends_with(":media")))
            .and_then(|m| m.attr("r:embed"))
            .map(|s| s.to_string());
    }
    let rid = rid?;
    let rels = entry(entries, &rel_key_of(part)).and_then(|b| xml::parse(b).ok())?;
    let rel = rels
        .kids("Relationship")
        .find(|r| r.attr("Id") == Some(rid.as_str()) && r.attr("TargetMode") != Some("External"))?;
    let target = resolve(part, rel.attr("Target")?);
    let bytes = entry(entries, &target)?.to_vec();
    let ext = after_last(&target, '.').to_string();
    let k = kind.unwrap_or_else(|| {
        if rel.attr("Type").is_some_and(|t| t.contains("audio")) {
            media::AUDIO
        } else {
            media::kind_of("", &ext)
        }
    });
    Some(SMedia { kind: k, mime: media::mime_of(&ext, k), bytes, poster, name: after_last(&target, '/').to_string() })
}

/// The slide's transition, from its p:transition (alone or in mc:AlternateContent); null when it has none.
fn pptx_transition(sld: &Node) -> Option<Transition> {
    let parts: Vec<&Node> = sld.children.iter().filter(|n| is_transition(n)).collect();
    if parts.is_empty() {
        return None;
    }
    let xml_text = format!("<p:sld>{}</p:sld>", parts.iter().map(|p| node_xml(p)).collect::<String>());
    fx::transition_from_pptx(xml_text.as_bytes())
}
fn is_transition(n: &Node) -> bool {
    n.name == "p:transition" || (n.name == "mc:AlternateContent" && !n.all("p:transition").is_empty())
}
fn is_timing(n: &Node) -> bool {
    n.name == "p:timing" || (n.name == "mc:AlternateContent" && !n.all("p:timing").is_empty())
}
/// The slide's animations, in sequence order.
fn pptx_anims(sld: &Node) -> Vec<Anim> {
    let parts: Vec<&Node> = sld.children.iter().filter(|n| is_timing(n)).collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let xml_text = format!("<p:sld>{}</p:sld>", parts.iter().map(|p| node_xml(p)).collect::<String>());
    fx::timing_from_pptx(xml_text.as_bytes())
}

// ------------------------------------------------------------------ editor internals

fn first_all_mut<'a>(n: &'a mut Node, name: &str) -> Option<&'a mut Node> {
    for c in &mut n.children {
        if c.name == name {
            return Some(c);
        }
        if let Some(found) = first_all_mut(c, name) {
            return Some(found);
        }
    }
    None
}
fn xfrm_of_mut(n: &mut Node) -> Option<&mut Node> {
    if n.name == "p:graphicFrame" {
        n.child_mut("p:xfrm")
    } else if n.name == "p:grpSp" {
        n.child_mut("p:grpSpPr").and_then(|p| p.child_mut("a:xfrm"))
    } else {
        n.child_mut("p:spPr").and_then(|p| p.child_mut("a:xfrm"))
    }
}
/// A shape's frame in EMU (null: it has none of its own).
fn rect_of(n: &Node) -> Option<ARect> {
    let xf = xfrm_of(n)?;
    let off = xf.child("a:off")?;
    let ext = xf.child("a:ext")?;
    Some(ARect::new(
        attr_f(off, "x").unwrap_or(0.0),
        attr_f(off, "y").unwrap_or(0.0),
        attr_f(ext, "cx").unwrap_or(0.0),
        attr_f(ext, "cy").unwrap_or(0.0),
    ))
}
fn set_rect(xf: &mut Node, r: ARect) {
    let l = |v: f32| (v as i64).to_string();
    if let Some(off) = xf.child_mut("a:off") {
        off.set_attr("x", Some(&l(r.x)));
        off.set_attr("y", Some(&l(r.y)));
    }
    if let Some(ext) = xf.child_mut("a:ext") {
        ext.set_attr("cx", Some(&l(r.w.max(0.0))));
        ext.set_attr("cy", Some(&l(r.h.max(0.0))));
    }
}
fn is_number_box(n: &Node) -> bool {
    n.name == "p:sp"
        && first_all(n, "p:cNvPr").and_then(|p| p.attr("name")).is_some_and(|name| name.starts_with("Voffice slide number"))
}
fn merged_in(t: &Node) -> bool {
    t.all("a:tc").iter().any(|tc| ["gridSpan", "rowSpan", "hMerge", "vMerge"].iter().any(|a| tc.attr(a).is_some()))
}
fn cell_span(tc: &Node) -> (i32, i32) {
    (attr_i(tc, "gridSpan").unwrap_or(1), attr_i(tc, "rowSpan").unwrap_or(1))
}
fn tbl_cell_mut(t: &mut Node, r: usize, c: usize) -> Option<&mut Node> {
    t.children
        .iter_mut()
        .filter(|ch| ch.name == "a:tr")
        .nth(r)?
        .children
        .iter_mut()
        .filter(|ch| ch.name == "a:tc")
        .nth(c)
}
/// Writes `text` into a cell, one paragraph per line, keeping the first paragraph's and run's formatting.
fn set_cell_text(tc: &mut Node, text: &str) {
    if tc.child("a:txBody").is_none() {
        let mut body = Node::new("a:txBody", &[]);
        body.add(Node::new("a:bodyPr", &[]));
        body.add(Node::new("a:lstStyle", &[]));
        tc.insert(0, body);
    }
    let body = tc.child_mut("a:txBody").unwrap();
    let p0 = body.child("a:p").cloned();
    let p_pr = p0.as_ref().and_then(|p| p.child("a:pPr")).cloned();
    let r_pr = p0
        .as_ref()
        .and_then(|p| first_all(p, "a:rPr").cloned())
        .or_else(|| {
            p0.as_ref().and_then(|p| p.child("a:endParaRPr")).map(|e| {
                let mut r = Node::new("a:rPr", &[]);
                r.attrs = e.attrs.clone();
                for c in &e.children {
                    r.add(c.clone());
                }
                r
            })
        });
    let end = p0.as_ref().and_then(|p| p.child("a:endParaRPr")).cloned();
    body.retain_children(|c| c.name != "a:p");
    for line in text.split('\n') {
        let mut p = Node::new("a:p", &[]);
        if let Some(p_pr) = &p_pr {
            p.add(p_pr.clone());
        }
        if !line.is_empty() {
            let mut r = Node::new("a:r", &[]);
            if let Some(r_pr) = &r_pr {
                r.add(r_pr.clone());
            }
            let mut t = Node::new("a:t", &[]);
            set_node_text(&mut t, line);
            r.add(t);
            p.add(r);
        }
        let end_node = end.clone().or_else(|| {
            r_pr.as_ref().map(|r| {
                let mut e = Node::new("a:endParaRPr", &[]);
                e.attrs = r.attrs.clone();
                for c in &r.children {
                    e.add(c.clone());
                }
                e
            })
        });
        if let Some(e) = end_node {
            p.add(e);
        }
        body.add(p);
    }
}
/// Replaces a shape's fill, in schema order (after the geometry, before the outline).
fn set_fill_node(n: &mut Node, color: Option<i32>) {
    if n.name != "p:sp" {
        return;
    }
    if n.child("p:spPr").is_none() {
        let at = n.children.iter().position(|c| c.name.starts_with("p:nv")).map_or(0, |i| i + 1);
        n.insert(at, Node::new("p:spPr", &[]));
    }
    let sp_pr = n.child_mut("p:spPr").unwrap();
    sp_pr.retain_children(|c| !FILLS.contains(&c.name.as_str()));
    let at = sp_pr
        .children
        .iter()
        .rposition(|c| c.name == "a:xfrm" || c.name == "a:prstGeom" || c.name == "a:custGeom")
        .map_or(0, |i| i + 1);
    let fill = match color {
        None => Node::new("a:noFill", &[]),
        Some(c) => {
            let mut f = Node::new("a:solidFill", &[]);
            f.add(Node::new("a:srgbClr", &[("val", &hex(c))]));
            f
        }
    };
    sp_pr.insert(at, fill);
}
fn uuid_upper() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut x = t ^ (n.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let (a, b) = (next(), next());
    format!(
        "{:08X}-{:04X}-4{:03X}-{:04X}-{:012X}",
        a as u32,
        (a >> 32) as u16,
        (a >> 48) as u16 & 0x0FFF,
        0x8000 | ((b as u16) & 0x3FFF),
        b >> 16
    )
}

/// The text for a layout box from `texts` (the Kotlin `SlideLayouts.textFor`): callers that only have
/// title/subtitle/body still fill the new layouts sensibly.
fn text_for(layout_id: i32, bx: &LayoutBox, texts: &[String]) -> String {
    let which = bx.role as usize;
    if let Some(t) = texts.get(which) {
        return t.clone();
    }
    let body: Vec<&str> = texts.get(2).map_or(Vec::new(), |t| t.lines().filter(|l| !l.trim().is_empty()).collect());
    match which {
        3 => body.iter().skip((body.len() + 1) / 2).copied().collect::<Vec<_>>().join("\n"),
        2 => {
            if layout_id == layout::TWO_CONTENT as i32 || layout_id == layout::COMPARISON as i32 {
                body.iter().take((body.len() + 1) / 2).copied().collect::<Vec<_>>().join("\n")
            } else {
                texts.get(2).cloned().unwrap_or_default()
            }
        }
        4 | 5 => texts.get(1).cloned().unwrap_or_default(),
        6 => "Picture".into(),
        _ => String::new(),
    }
}

/// Our table styles: name to (style id, header, band 1, band 2) colours; the definition is written into
/// the package.
const TABLE_STYLES: [(&str, [&str; 4]); 4] = [
    ("blue", ["{A7C4E2F0-1B3D-4E5A-9C6F-2D8B0A41F001}", "4F7CAC", "E3EAF3", "F2F5F9"]),
    ("orange", ["{A7C4E2F0-1B3D-4E5A-9C6F-2D8B0A41F002}", "ED7D31", "FBE5D6", "FDF2E9"]),
    ("green", ["{A7C4E2F0-1B3D-4E5A-9C6F-2D8B0A41F003}", "70AD47", "E2EFDA", "F2F7ED"]),
    ("grey", ["{A7C4E2F0-1B3D-4E5A-9C6F-2D8B0A41F004}", "595959", "D9D9D9", "F2F2F2"]),
];

fn str_cache(values: &[String]) -> String {
    format!(
        "<c:strCache><c:ptCount val=\"{}\"/>{}</c:strCache>",
        values.len(),
        values.iter().enumerate().map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(v))).collect::<String>()
    )
}

/// A chart part (ppt/charts/chartN.xml) with the data cached in it (c:strCache / c:numCache), so
/// PowerPoint, LibreOffice and this reader draw it as inserted. When `embedded` the part also points at
/// an embedded workbook holding the same table, which is what "Edit Data" opens.
fn chart_xml(kind: i32, categories: &[String], series: &[(String, Vec<f64>)], title: &str, embedded: bool) -> String {
    let palette = ["4F7CAC", "ED7D31", "A5A5A5", "FFC000", "5B9BD5", "70AD47"];
    let fill = |i: usize| {
        format!(
            "<c:spPr><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:ln><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:ln></c:spPr>",
            palette[i % palette.len()],
            palette[i % palette.len()]
        )
    };
    let last = categories.len() + 1;
    let ser = |i: usize, name: &str, values: &[f64]| -> String {
        let col = col_name(i as i32 + 2);
        let vals: Vec<f64> = (0..categories.len()).map(|j| values.get(j).copied().unwrap_or(0.0)).collect();
        let mut sb = format!("<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>");
        sb.push_str(&format!("<c:tx><c:strRef><c:f>Sheet1!${col}$1</c:f>{}</c:strRef></c:tx>", str_cache(&[name.to_string()])));
        match kind {
            2 => {
                sb.push_str(&format!(
                    "<c:spPr><a:ln w=\"28575\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:ln></c:spPr>",
                    palette[i % palette.len()]
                ));
                sb.push_str(&format!(
                    "<c:marker><c:symbol val=\"circle\"/><c:size val=\"7\"/><c:spPr><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:ln><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:ln></c:spPr></c:marker>",
                    palette[i % palette.len()],
                    palette[i % palette.len()]
                ));
            }
            3 => {
                sb.push_str(&fill(i));
                for j in 0..categories.len() {
                    sb.push_str(&format!("<c:dPt><c:idx val=\"{j}\"/><c:invertIfNegative val=\"0\"/>{}</c:dPt>", fill(j)));
                }
                sb.push_str("<c:dLbls><c:showLegendKey val=\"0\"/><c:showVal val=\"0\"/><c:showCatName val=\"0\"/><c:showSerName val=\"0\"/><c:showPercent val=\"1\"/><c:showBubbleSize val=\"0\"/><c:showLeaderLines val=\"1\"/></c:dLbls>");
            }
            _ => sb.push_str(&fill(i)),
        }
        sb.push_str(&format!("<c:cat><c:strRef><c:f>Sheet1!$A$2:$A${last}</c:f>{}</c:strRef></c:cat>", str_cache(categories)));
        sb.push_str(&format!(
            "<c:val><c:numRef><c:f>Sheet1!${col}$2:${col}${last}</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"{}\"/>",
            vals.len()
        ));
        for (j, v) in vals.iter().enumerate() {
            sb.push_str(&format!("<c:pt idx=\"{j}\"><c:v>{}</c:v></c:pt>", num(*v)));
        }
        sb.push_str("</c:numCache></c:numRef></c:val>");
        if kind == 2 {
            sb.push_str("<c:smooth val=\"0\"/>");
        }
        sb.push_str("</c:ser>");
        sb
    };
    let sers: String = series.iter().enumerate().map(|(i, (name, values))| ser(i, name, values)).collect();
    let (cat_ax, val_ax) = (111111111, 222222222);
    let plot = match kind {
        1 => format!("<c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>{sers}<c:gapWidth val=\"150\"/><c:overlap val=\"-27\"/><c:axId val=\"{cat_ax}\"/><c:axId val=\"{val_ax}\"/></c:barChart>"),
        2 => format!("<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{sers}<c:marker val=\"1\"/><c:smooth val=\"0\"/><c:axId val=\"{cat_ax}\"/><c:axId val=\"{val_ax}\"/></c:lineChart>"),
        3 => format!("<c:pieChart><c:varyColors val=\"1\"/>{sers}<c:firstSliceAng val=\"0\"/></c:pieChart>"),
        _ => format!("<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>{sers}<c:gapWidth val=\"150\"/><c:overlap val=\"-27\"/><c:axId val=\"{cat_ax}\"/><c:axId val=\"{val_ax}\"/></c:barChart>"),
    };
    let axes = if kind == 3 {
        String::new()
    } else {
        format!(
            "<c:catAx><c:axId val=\"{cat_ax}\"/><c:scaling><c:orientation val=\"{}\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{}\"/><c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"{val_ax}\"/><c:crosses val=\"autoZero\"/><c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/></c:catAx>\
             <c:valAx><c:axId val=\"{val_ax}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{}\"/><c:majorGridlines/><c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"{cat_ax}\"/><c:crosses val=\"autoZero\"/><c:crossBetween val=\"between\"/></c:valAx>",
            if kind == 1 { "maxMin" } else { "minMax" },
            if kind == 1 { "l" } else { "b" },
            if kind == 1 { "b" } else { "l" }
        )
    };
    let title_xml = if title.trim().is_empty() {
        String::new()
    } else {
        format!(
            "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1800\" b=\"1\"/></a:pPr>\
             <a:r><a:rPr lang=\"en-US\" sz=\"1800\" b=\"1\"/><a:t>{}</a:t></a:r><a:endParaRPr lang=\"en-US\"/></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title>",
            esc(title)
        )
    };
    let legend = if series.len() > 1 || kind == 3 {
        "<c:legend><c:legendPos val=\"b\"/><c:layout/><c:overlay val=\"0\"/></c:legend>"
    } else {
        ""
    };
    format!(
        "{HDR}\n<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
         <c:date1904 val=\"0\"/><c:style val=\"2\"/><c:chart>{title_xml}<c:autoTitleDeleted val=\"{}\"/>\
         <c:plotArea><c:layout/>{plot}{axes}</c:plotArea>{legend}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart>\
         <c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1200\"/></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr>{}</c:chartSpace>",
        if title.trim().is_empty() { 1 } else { 0 },
        if embedded { "<c:externalData r:id=\"rId1\"><c:autoUpdate val=\"0\"/></c:externalData>" } else { "" }
    )
}

/// Rewrites one chart series' name, categories and values in place (keeping its look).
fn set_ser(ser: &mut Node, i: usize, name: &str, values: &[f64], cats: &[String], last: usize) {
    let col = col_name(i as i32 + 2);
    if let Some(idx) = ser.child_mut("c:idx") {
        idx.attrs = vec![("val".into(), i.to_string())];
    }
    if let Some(order) = ser.child_mut("c:order") {
        order.attrs = vec![("val".into(), i.to_string())];
    }
    let tx = parse_frag(&format!("<c:tx><c:strRef><c:f>Sheet1!${col}$1</c:f>{}</c:strRef></c:tx>", str_cache(&[name.to_string()])));
    let cat = parse_frag(&format!("<c:cat><c:strRef><c:f>Sheet1!$A$2:$A${last}</c:f>{}</c:strRef></c:cat>", str_cache(cats)));
    let vals: Vec<f64> = (0..cats.len()).map(|j| values.get(j).copied().unwrap_or(0.0)).collect();
    let val_node = parse_frag(&format!(
        "<c:val><c:numRef><c:f>Sheet1!${col}$2:${col}${last}</c:f><c:numCache><c:formatCode>General</c:formatCode>\
         <c:ptCount val=\"{}\"/>{}</c:numCache></c:numRef></c:val>",
        vals.len(),
        vals.iter().enumerate().map(|(j, v)| format!("<c:pt idx=\"{j}\"><c:v>{}</c:v></c:pt>", num(*v))).collect::<String>()
    ));
    fn put(ser: &mut Node, tag: &str, node: Node, before: &[&str]) {
        if let Some(slot) = ser.children.iter_mut().find(|c| c.name == tag) {
            *slot = node;
        } else {
            let at = ser.children.iter().position(|c| before.contains(&c.name.as_str())).unwrap_or(ser.children.len());
            ser.insert(at, node);
        }
    }
    put(ser, "c:tx", tx, &["c:spPr", "c:marker", "c:dPt", "c:dLbls", "c:cat", "c:val", "c:smooth", "c:extLst"]);
    put(ser, "c:cat", cat, &["c:val", "c:smooth", "c:extLst"]);
    put(ser, "c:val", val_node, &["c:smooth", "c:extLst"]);
}

/// The embedded workbook behind a chart's "Edit Data" (Sheet1: categories in column A, one series per
/// column), written by the Rust xlsx writer as the Kotlin `RustCore.writeXlsx` did.
fn embedded_workbook(categories: &[String], series: &[(String, Vec<f64>)]) -> Option<Vec<u8>> {
    let mut sheet = crate::sheet::Sheet::named("Sheet1");
    let cell = |sheet: &mut crate::sheet::Sheet, r: u32, c: u32, v: &str| {
        if let Some(rest) = v.strip_prefix('=') {
            sheet.set(r, c, &format!("'={rest}"));
        } else {
            sheet.set(r, c, v);
        }
    };
    for (i, (name, values)) in series.iter().enumerate() {
        cell(&mut sheet, 0, i as u32 + 1, name);
        for j in 0..categories.len() {
            cell(&mut sheet, j as u32 + 1, i as u32 + 1, &num(values.get(j).copied().unwrap_or(0.0)));
        }
    }
    for (j, c) in categories.iter().enumerate() {
        cell(&mut sheet, j as u32 + 1, 0, c);
    }
    crate::xlsx::write(&crate::xlsx::Workbook { sheets: vec![sheet] })
        .ok()
        .filter(|b| b.len() > 4 && b[0] == b'P' && b[1] == b'K')
}

/// Rescales the top-level shapes of a slide/layout/master part for a new slide size.
#[allow(clippy::too_many_arguments)]
fn rescale_root(
    root: &mut Node,
    w_e: f32,
    h_e: f32,
    nw: f32,
    nh: f32,
    ow: f32,
    oh: f32,
    w_pt: f32,
    h_pt: f32,
    fit: Fit,
    font: f32,
) {
    if let Some(tree) = first_all_mut(root, "p:spTree") {
        for n in &mut tree.children {
            let Some(xf) = xfrm_of_mut(n) else { continue };
            let (Some(off), Some(ext)) = (xf.child("a:off").cloned(), xf.child("a:ext").cloned()) else { continue };
            let v = |e: &Node, a: &str| attr_f(e, a).unwrap_or(0.0);
            let r = size::rescale(
                ARect::new(v(&off, "x") / w_e, v(&off, "y") / h_e, v(&ext, "cx") / w_e, v(&ext, "cy") / h_e),
                (ow, oh),
                (w_pt, h_pt),
                fit,
            );
            if let Some(off) = xf.child_mut("a:off") {
                off.set_attr("x", Some(&((r.x * nw) as i64).to_string()));
                off.set_attr("y", Some(&((r.y * nh) as i64).to_string()));
            }
            if let Some(ext) = xf.child_mut("a:ext") {
                ext.set_attr("cx", Some(&((r.w * nw) as i64).to_string()));
                ext.set_attr("cy", Some(&((r.h * nh) as i64).to_string()));
            }
        }
    }
    if (font - 1.0).abs() > 0.01 {
        walk_mut(root, &mut |n| {
            if ["a:rPr", "a:defRPr", "a:endParaRPr"].contains(&n.name.as_str()) {
                if let Some(sz) = attr_f(n, "sz") {
                    n.set_attr("sz", Some(&(((sz * font) as i32).clamp(100, 400000)).to_string()));
                }
            }
        });
    }
}

impl PptxDoc {
    fn has_slide_numbers(&self) -> bool {
        self.slides.iter().any(|s| {
            first_all(&s.root, "p:spTree").is_some_and(|t| t.children.iter().any(is_number_box))
        })
    }

    /// The shape's xfrm, made when it has none (a placeholder placed by its layout) so it can be moved.
    fn ensure_xfrm(&mut self, slide: usize, id: i32) -> bool {
        let Some(n) = self.node_of(slide, id) else { return false };
        if xfrm_of(n).is_some() {
            return true;
        }
        let Some(o) = self.objects(slide as i32).into_iter().find(|o| o.id == id) else { return false };
        let is_frame = self.node_of(slide, id).is_some_and(|n| n.name == "p:graphicFrame");
        let is_group = self.node_of(slide, id).is_some_and(|n| n.name == "p:grpSp");
        let mut xf = Node::new(if is_frame { "p:xfrm" } else { "a:xfrm" }, &[]);
        xf.add(Node::new("a:off", &[("x", &((o.x * self.w_e) as i64).to_string()), ("y", &((o.y * self.h_e) as i64).to_string())]));
        xf.add(Node::new("a:ext", &[("cx", &((o.w * self.w_e) as i64).to_string()), ("cy", &((o.h * self.h_e) as i64).to_string())]));
        let Some(n) = self.node_of_mut(slide, id) else { return false };
        if is_frame {
            let at = n.children.iter().position(|c| c.name == "p:nvGraphicFramePr").map_or(0, |i| i + 1);
            n.insert(at, xf);
        } else {
            let holder_name = if is_group { "p:grpSpPr" } else { "p:spPr" };
            if n.child(holder_name).is_none() {
                let at = n.children.iter().position(|c| c.name.starts_with("p:nv")).map_or(0, |i| i + 1);
                n.insert(at, Node::new(holder_name, &[]));
            }
            n.child_mut(holder_name).unwrap().insert(0, xf);
        }
        true
    }

    /// Drops the click animations of shapes that are about to be grouped or ungrouped (PowerPoint repairs
    /// a file whose timing names a shape inside a group).
    fn drop_builds(&mut self, slide: usize, ids: &[i32]) {
        let builds = click_builds(&self.slides[slide].root);
        if ids.iter().any(|id| builds.contains_key(id)) {
            let mut rest: Vec<(i32, (i32, i32))> = builds.into_iter().filter(|(k, _)| !ids.contains(k)).collect();
            rest.sort_by_key(|(_, v)| v.0);
            let keys: Vec<i32> = rest.iter().map(|(k, _)| *k).collect();
            let effects: Vec<i32> = rest.iter().map(|(_, v)| v.1).collect();
            self.set_builds(slide as i32, &keys, &effects);
        }
    }

    /// A text box ("Voffice text N", so it can be moved, resized and reordered).
    #[allow(clippy::too_many_arguments)]
    fn text_box_xml(
        &self,
        id: i32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        lines: &[String],
        size_pt: f32,
        bold: bool,
        center: bool,
        bullet: bool,
    ) -> String {
        let lines: Vec<String> = if lines.is_empty() { vec![String::new()] } else { lines.to_vec() };
        let ps: String = lines
            .iter()
            .map(|t| {
                let ppr = if center {
                    "<a:pPr algn=\"ctr\"><a:buNone/></a:pPr>"
                } else if bullet {
                    "<a:pPr marL=\"342900\" indent=\"-342900\"><a:buFont typeface=\"Arial\"/><a:buChar char=\"•\"/></a:pPr>"
                } else {
                    "<a:pPr><a:buNone/></a:pPr>"
                };
                format!(
                    "<a:p>{ppr}<a:r><a:rPr lang=\"en-US\" sz=\"{}\"{} dirty=\"0\"/><a:t>{}</a:t></a:r></a:p>",
                    (size_pt * 100.0) as i32,
                    if bold { " b=\"1\"" } else { "" },
                    esc(t)
                )
            })
            .collect();
        format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Voffice text {id}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{}\
             <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap=\"square\" rtlCol=\"0\" anchor=\"{}\"><a:normAutofit/></a:bodyPr><a:lstStyle/>{ps}</p:txBody></p:sp>",
            xfrm_xml((x * self.w_e) as i64, (y * self.h_e) as i64, (w * self.w_e) as i64, (h * self.h_e) as i64),
            if center { "ctr" } else { "t" }
        )
    }

    /// The notes master's part name, creating a plain one (with its own theme) when the presentation has none.
    fn ensure_notes_master(&mut self) -> String {
        if let Some(target) = self
            .pres_rels
            .kids("Relationship")
            .find(|r| r.attr("Type").is_some_and(|t| t.ends_with("/notesMaster")))
            .and_then(|r| r.attr("Target"))
        {
            return if let Some(t) = target.strip_prefix('/') { t.to_string() } else { format!("ppt/{target}") };
        }
        let key = "ppt/notesMasters/notesMaster1.xml".to_string();
        let theme_n = max_numbered(&self.entries, "ppt/theme/theme", ".xml") + 1;
        let theme_bytes = self
            .entries
            .iter()
            .find(|(n, _)| n.starts_with("ppt/theme/theme"))
            .map(|(_, b)| b.clone());
        if let Some(bytes) = &theme_bytes {
            set_entry(&mut self.entries, &format!("ppt/theme/theme{theme_n}.xml"), bytes.clone());
            ct_add(&mut self.entries, &format!("ppt/theme/theme{theme_n}.xml"), "application/vnd.openxmlformats-officedocument.theme+xml");
        }
        let master_xml = format!(
            "<p:notesMaster {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld>\
             <p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/></p:notesMaster>"
        );
        set_entry(&mut self.entries, &key, head(&parse_frag(&master_xml)).into_bytes());
        let rels = format!(
            "<Relationships xmlns=\"{REL_NS}\">{}</Relationships>",
            if theme_bytes.is_some() {
                format!("<Relationship Id=\"rId1\" Type=\"{REL_TYPE}/theme\" Target=\"../theme/theme{theme_n}.xml\"/>")
            } else {
                String::new()
            }
        );
        set_entry(&mut self.entries, "ppt/notesMasters/_rels/notesMaster1.xml.rels", head(&parse_frag(&rels)).into_bytes());
        ct_add(&mut self.entries, &key, "application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml");
        self.pres_rels.add(Node::new(
            "Relationship",
            &[("Id", "rIdNotesMaster"), ("Type", &format!("{REL_TYPE}/notesMaster")), ("Target", "notesMasters/notesMaster1.xml")],
        ));
        // p:notesMasterIdLst goes right after p:sldMasterIdLst.
        let mut lst = Node::new("p:notesMasterIdLst", &[]);
        lst.add(Node::new("p:notesMasterId", &[("r:id", "rIdNotesMaster")]));
        let at = self.pres.children.iter().position(|c| c.name == "p:sldMasterIdLst").map_or(0, |i| i + 1);
        self.pres.insert(at, lst);
        key
    }

    /// Adds a relationship to a slide and returns its id (unique on that slide).
    fn add_slide_rel(&mut self, slide: usize, ty: &str, target: &str, id_prefix: &str, external: bool) -> String {
        let s_key = self.slides[slide].key.clone();
        let rel_key = rel_key_of(&s_key);
        let mut rels = entry(&self.entries, &rel_key)
            .and_then(|b| xml::parse(b).ok())
            .unwrap_or_else(|| Node::new("Relationships", &[("xmlns", REL_NS)]));
        let mut rid = id_prefix.to_string();
        let mut k = 1;
        while rels.children.iter().any(|c| c.attr("Id") == Some(rid.as_str())) {
            rid = format!("{id_prefix}_{k}");
            k += 1;
        }
        let mut rel = Node::new(
            "Relationship",
            &[("Id", &rid), ("Type", &format!("{REL_TYPE}/{ty}")), ("Target", target)],
        );
        if external {
            rel.set_attr("TargetMode", Some("External"));
        }
        rels.add(rel);
        set_entry(&mut self.entries, &rel_key, head(&rels).into_bytes());
        self.rels_dirty = true;
        rid
    }

    fn add_rel(&mut self, slide: usize, target: &str, id: &str) -> String {
        let s_key = self.slides[slide].key.clone();
        let rel_key = rel_key_of(&s_key);
        let mut rels = entry(&self.entries, &rel_key)
            .and_then(|b| xml::parse(b).ok())
            .unwrap_or_else(|| Node::new("Relationships", &[("xmlns", REL_NS)]));
        let mut rid = id.to_string();
        let mut k = 1;
        while rels.children.iter().any(|c| c.attr("Id") == Some(rid.as_str())) {
            rid = format!("{id}_{k}");
            k += 1;
        }
        rels.add(Node::new(
            "Relationship",
            &[("Id", &rid), ("Type", &format!("{REL_TYPE}/image")), ("Target", target)],
        ));
        set_entry(&mut self.entries, &rel_key, head(&rels).into_bytes());
        self.rels_dirty = true;
        rid
    }

    /// Stores a picture in ppt/media and relates it to a slide; returns the relationship id.
    fn add_image_rel(&mut self, slide: usize, img: &ImageInput, prefix: &str) -> String {
        let n = max_image_number(&self.entries) + 1;
        set_entry(&mut self.entries, &format!("ppt/media/image{n}.{}", img.ext), img.bytes.clone());
        ct_add_default(&mut self.entries, &img.ext, if img.ext == "png" { "image/png" } else { "image/jpeg" });
        self.add_rel(slide, &format!("../media/image{n}.{}", img.ext), &format!("{prefix}{n}"))
    }

    fn put_bg(&mut self, slide: usize, bg: Option<Node>) {
        let Some(s) = self.slides.get_mut(slide) else { return };
        let Some(csld) = s.root.child_mut("p:cSld") else { return };
        csld.retain_children(|c| c.name != "p:bg");
        if let Some(bg) = bg {
            csld.insert(0, bg);
        }
        self.touch(Some(slide));
    }

    fn rel_targets(&self, part: &str, ty: &str) -> Vec<String> {
        let root = if part == "ppt/presentation.xml" {
            Some(self.pres_rels.clone())
        } else {
            entry(&self.entries, &rel_key_of(part)).and_then(|b| xml::parse(b).ok())
        };
        root.map_or(Vec::new(), |root| {
            root.kids("Relationship")
                .filter(|r| r.attr("Type").is_some_and(|t| t.ends_with(&format!("/{ty}"))))
                .filter_map(|r| r.attr("Target").map(|t| resolve(part, t)))
                .collect()
        })
    }
    /// The theme parts of the slide masters (the notes master's theme is left alone).
    fn theme_keys(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for master in self.rel_targets("ppt/presentation.xml", "slideMaster") {
            for theme in self.rel_targets(&master, "theme") {
                if entry(&self.entries, &theme).is_some() && !out.contains(&theme) {
                    out.push(theme);
                }
            }
        }
        out
    }

    fn tbl_of(&self, slide: usize, id: i32) -> Option<&Node> {
        let n = self.node_of(slide, id).filter(|n| n.name == "p:graphicFrame")?;
        first_all(n, "a:tbl")
    }
    fn replace_tbl(&mut self, slide: usize, id: i32, new_tbl: &Node) -> bool {
        fn replace(n: &mut Node, new_tbl: &Node) -> bool {
            for c in &mut n.children {
                if c.name == "a:tbl" {
                    *c = new_tbl.clone();
                    return true;
                }
                if replace(c, new_tbl) {
                    return true;
                }
            }
            false
        }
        match self.node_of_mut(slide, id) {
            Some(n) => replace(n, new_tbl),
            None => false,
        }
    }
    fn chart_part_of(&self, slide: usize, n: &Node) -> Option<String> {
        let rid = first_all(n, "c:chart")?.attr("r:id")?;
        let (target, _) = self.slide_rels(slide).get(rid)?.clone();
        Some(resolve(&self.slides[slide].key, &target))
    }

    /// The click-to-play timing node PowerPoint writes for a media shape, added beside any animations.
    fn add_media_timing(&mut self, slide: usize, id: i32, kind: i32) {
        let mut next = self.slides[slide].root.all("p:cTn").iter().filter_map(|n| attr_i(n, "id")).max().unwrap_or(2) + 1;
        let mut nid = move || {
            let v = next;
            next += 1;
            v
        };
        let media_tag = if kind == media::AUDIO { "p:audio" } else { "p:video" };
        let par = parse_frag(&format!(
            "<p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\" evt=\"onClick\">\
             <p:tgtEl><p:spTgt spid=\"{id}\"/></p:tgtEl></p:cond></p:stCondLst><p:childTnLst>\
             <p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
             <p:par><p:cTn id=\"{}\" presetID=\"1\" presetClass=\"mediacall\" presetSubtype=\"0\" fill=\"hold\" grpId=\"0\" nodeType=\"clickEffect\">\
             <p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
             <p:cTn id=\"{}\" dur=\"indefinite\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
             <{media_tag}><p:cMediaNode vol=\"80000\"><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst/></p:cTn>\
             <p:tgtEl><p:spTgt spid=\"{id}\"/></p:tgtEl></p:cMediaNode></{media_tag}>\
             </p:childTnLst></p:cTn></p:childTnLst></p:cTn></p:par>\
             </p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>",
            nid(),
            nid(),
            nid(),
            nid(),
            nid()
        ));
        let root = &mut self.slides[slide].root;
        if root.child("p:timing").is_none() {
            let t = parse_frag(
                "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst>\
                 <p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst/></p:cTn>\
                 <p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>\
                 <p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>\
                 </p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>",
            );
            let after = root
                .children
                .iter()
                .rposition(|c| c.name == "p:cSld" || c.name == "p:clrMapOvr" || c.name == "p:transition")
                .map_or(0, |i| i + 1);
            root.insert(after, t);
        }
        let root = &mut self.slides[slide].root;
        if let Some(lst) = root
            .child_mut("p:timing")
            .and_then(|t| first_all_mut(t, "p:cTn"))
            .and_then(|c| c.child_mut("p:childTnLst"))
        {
            lst.add(par);
        }
    }

    /// The media timing nodes of shapes still on the slide, so replacing the animations does not stop
    /// media playing.
    fn media_timing_pars(&self, slide: usize) -> Vec<Node> {
        let root = &self.slides[slide].root;
        let Some(timing) = root.child("p:timing") else { return Vec::new() };
        let Some(root_tn) = timing.all("p:cTn").into_iter().find(|c| c.attr("nodeType") == Some("tmRoot")) else {
            return Vec::new();
        };
        let Some(lst) = root_tn.child("p:childTnLst") else { return Vec::new() };
        lst.children
            .iter()
            .filter(|par| {
                par.name == "p:par"
                    && (!par.all("p:video").is_empty() || !par.all("p:audio").is_empty())
                    && par.all("p:spTgt").iter().any(|t| attr_i(t, "spid").is_some_and(|id| self.node_of(slide, id).is_some()))
            })
            .cloned()
            .collect()
    }

    /// Replaces the timing of a slide part. A p:bldP is kept only for shapes with a text body, as
    /// PowerPoint writes them.
    fn set_pptx_anims(&mut self, slide: usize, anims: &[Anim]) {
        let live: Vec<Anim> = anims.iter().copied().filter(|a| self.node_of(slide, a.key as i32).is_some()).collect();
        let build_ids: HashSet<u32> = live
            .iter()
            .map(|a| a.key)
            .filter(|k| {
                self.node_of(slide, *k as i32)
                    .is_some_and(|n| n.name == "p:sp" && n.child("p:txBody").is_some())
            })
            .collect();
        let root = &mut self.slides[slide].root;
        root.retain_children(|c| !is_timing(c));
        let xml_text = fx::timing_pptx_xml_for(&live, |k| build_ids.contains(&k));
        if xml_text.is_empty() {
            return;
        }
        let node = parse_frag(&xml_text);
        let after = root
            .children
            .iter()
            .rposition(|c| c.name == "p:cSld" || c.name == "p:clrMapOvr" || is_transition(c))
            .map_or(0, |i| i + 1);
        root.insert(after, node);
    }

    /// An object's box as slide fractions (x, y, w, h), as `objects` reports it.
    fn box_fractions(&mut self, slide: usize, id: i32) -> Option<[f32; 4]> {
        self.objects(slide as i32).into_iter().find(|o| o.id == id).map(|o| [o.x, o.y, o.w, o.h])
    }

    /// Sets a shape's frame from slide fractions, with the flips a connector running left or up needs.
    fn set_box_fractions(
        &mut self,
        slide: usize,
        id: i32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        flip_h: Option<bool>,
        flip_v: Option<bool>,
    ) {
        if !self.ensure_xfrm(slide, id) {
            return;
        }
        let (w_e, h_e) = (self.w_e, self.h_e);
        let Some(n) = self.node_of_mut(slide, id) else { return };
        let Some(xf) = xfrm_of_mut(n) else { return };
        if xf.child("a:off").is_none() {
            xf.insert(0, Node::new("a:off", &[]));
        }
        if let Some(off) = xf.child_mut("a:off") {
            off.set_attr("x", Some(&((x * w_e) as i64).to_string()));
            off.set_attr("y", Some(&((y * h_e) as i64).to_string()));
        }
        if xf.child("a:ext").is_none() {
            xf.add(Node::new("a:ext", &[]));
        }
        if let Some(ext) = xf.child_mut("a:ext") {
            ext.set_attr("cx", Some(&((w * w_e) as i64).max(1).to_string()));
            ext.set_attr("cy", Some(&((h * h_e) as i64).max(1).to_string()));
        }
        if let Some(fh) = flip_h {
            xf.set_attr("flipH", if fh { Some("1") } else { None });
        }
        if let Some(fv) = flip_v {
            xf.set_attr("flipV", if fv { Some("1") } else { None });
        }
    }

    /// Re-routes a connector between the shapes its ends are attached to (the elbow route).
    fn reroute_connector(&mut self, slide: usize, id: i32) -> bool {
        let Some(conn) = self.node_of(slide, id).and_then(connector_of_node) else { return false };
        if conn.start_id.is_none() && conn.end_id.is_none() {
            return false;
        }
        let cur = self.box_fractions(slide, id).unwrap_or([0.35, 0.4, 0.3, 0.2]);
        let from = conn
            .start_id
            .and_then(|s| self.box_fractions(slide, s))
            .unwrap_or([cur[0], cur[1] + cur[3] / 2.0, 0.0, 0.0]);
        let to = conn
            .end_id
            .and_then(|e| self.box_fractions(slide, e))
            .unwrap_or([cur[0] + cur[2], cur[1] + cur[3] / 2.0, 0.0, 0.0]);
        let pts = connectors::route(from, conn.start_side, to, conn.end_side);
        let x0 = pts.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
        let x1 = pts.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max);
        let y0 = pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
        let y1 = pts.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
        self.set_box_fractions(
            slide,
            id,
            x0,
            y0,
            (x1 - x0).max(0.001),
            (y1 - y0).max(0.001),
            Some(pts.last().unwrap().0 < pts.first().unwrap().0),
            Some(pts.last().unwrap().1 < pts.first().unwrap().1),
        );
        // The elbow sits where the route turns: bentConnector3's adj1 is that x as a fraction of the width.
        if pts.len() >= 3 && x1 > x0 {
            if let Some(n) = self.node_of_mut(slide, id) {
                if let Some(geom) = n.child_mut("p:spPr").and_then(|p| p.child_mut("a:prstGeom")) {
                    if geom.attr("prst").is_some_and(|p| p.starts_with("bentConnector")) {
                        let adj = (((pts[1].0 - x0) / (x1 - x0)).clamp(0.0, 1.0) * 100000.0) as i32;
                        if geom.child("a:avLst").is_none() {
                            geom.add(Node::new("a:avLst", &[]));
                        }
                        let av = geom.child_mut("a:avLst").unwrap();
                        av.retain_children(|c| !(c.name == "a:gd" && c.attr("name") == Some("adj1")));
                        av.insert(0, Node::new("a:gd", &[("name", "adj1"), ("fmla", &format!("val {adj}"))]));
                    }
                }
            }
        }
        true
    }

    /// Every connector attached to object `id` follows it.
    fn reroute_attached(&mut self, slide: usize, id: i32) {
        let Some(tree) = self.tree_of(slide).cloned() else { return };
        for n in tree.children.iter().filter(|c| c.name == "p:cxnSp") {
            if let (Some(cid), Some(conn)) = (id_of(n), connector_of_node(n)) {
                if conn.start_id == Some(id) || conn.end_id == Some(id) {
                    self.reroute_connector(slide, cid);
                }
            }
        }
    }
}

// ------------------------------------------------------------------ the from-scratch writer

fn rels_xml(rels: &[(&str, &str, &str)]) -> String {
    format!(
        "{HDR}<Relationships xmlns=\"{REL_NS}\">{}</Relationships>",
        rels.iter()
            .map(|(id, ty, target)| format!("<Relationship Id=\"{id}\" Type=\"{REL_TYPE}/{ty}\" Target=\"{target}\"/>"))
            .collect::<String>()
    )
}

/// One shape of [`write_deck`] as DrawingML: a picture (its bytes stored through `media`, which returns
/// the relationship id) or a preset shape with fill, outline, rotation and fully formatted paragraphs.
/// `id` is its cNvPr id, which is also its key.
fn shape_xml(
    sh: &SShape,
    id: i32,
    cx: i64,
    cy: i64,
    id_of_key: &dyn Fn(Option<i32>) -> Option<i32>,
    media: &mut dyn FnMut(&Picture) -> String,
    media_file: &mut dyn FnMut(&SMedia) -> String,
) -> String {
    let inv = sh.geom == "lineInv";
    let rot = if sh.rotation != 0.0 { format!(" rot=\"{}\"", (sh.rotation * 60000.0) as i64) } else { String::new() };
    let xfrm = format!(
        "<a:xfrm{rot}{}{}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
        if sh.flip_h { " flipH=\"1\"" } else { "" },
        if inv != sh.flip_v { " flipV=\"1\"" } else { "" },
        (sh.x * cx as f32) as i64,
        (sh.y * cy as f32) as i64,
        ((sh.w * cx as f32) as i64).max(0),
        ((sh.h * cy as f32) as i64).max(0)
    );
    let descr = sh
        .alt_text
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .map_or(String::new(), |t| format!(" descr=\"{}\"", esc(t)));
    if sh.image.is_some() || sh.media.is_some() {
        let poster = sh.image.clone().unwrap_or(Picture { bytes: media::placeholder_poster(), width: 1, height: 1 });
        let rid = media(&poster);
        let nv_pr = match &sh.media {
            None => "<p:nvPr/>".to_string(),
            Some(m) => {
                let file_rid = media_file(m);
                let tag = if m.kind == media::AUDIO { "a:audioFile" } else { "a:videoFile" };
                format!("<p:nvPr><{tag} r:link=\"{file_rid}\"/></p:nvPr>")
            }
        };
        let crop = sh.crop.filter(|c| !c.is_empty()).map_or(String::new(), |c| {
            let v = |f: f32| (f.clamp(0.0, 0.9) * 100000.0) as i32;
            format!("<a:srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>", v(c.left), v(c.top), v(c.right), v(c.bottom))
        });
        let name = match &sh.media {
            None => "Picture",
            Some(m) if m.kind == media::AUDIO => "Audio",
            Some(_) => "Video",
        };
        return format!(
            "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"{name} {}\"{descr}/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr>{nv_pr}</p:nvPicPr>\
             <p:blipFill><a:blip r:embed=\"{rid}\"/>{crop}<a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{xfrm}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
            id - 1
        );
    }
    if let Some(conn) = &sh.connector {
        let st = id_of_key(conn.start_id).map_or(String::new(), |i| {
            format!("<a:stCxn id=\"{i}\" idx=\"{}\"/>", connectors::site_of(conn.start_side))
        });
        let en = id_of_key(conn.end_id).map_or(String::new(), |i| {
            format!("<a:endCxn id=\"{i}\" idx=\"{}\"/>", connectors::site_of(conn.end_side))
        });
        let ends = ["none", "triangle", "stealth", "diamond", "oval", "arrow"];
        let head = if sh.head > 0 {
            ends.get(sh.head as usize).map_or(String::new(), |t| format!("<a:headEnd type=\"{t}\"/>"))
        } else {
            String::new()
        };
        let tail = if sh.tail > 0 {
            ends.get(sh.tail as usize).map_or(String::new(), |t| format!("<a:tailEnd type=\"{t}\"/>"))
        } else {
            String::new()
        };
        let ln = match sh.line {
            Some(line) => format!(
                "<a:ln w=\"{}\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>{head}{tail}</a:ln>",
                ((if sh.line_w > 0.0 { sh.line_w } else { 1.5 }) * EMU) as i64,
                hex(line)
            ),
            None => format!("<a:ln>{head}{tail}</a:ln>"),
        };
        return format!(
            "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"Connector {}\"{descr}/><p:cNvCxnSpPr>{st}{en}</p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr>\
             <p:spPr>{xfrm}<a:prstGeom prst=\"{}\"><a:avLst/></a:prstGeom>{ln}</p:spPr></p:cxnSp>",
            id - 1,
            esc(&sh.geom)
        );
    }
    let prst = match sh.geom.as_str() {
        "line" | "lineInv" => "line",
        g if g.starts_with(super::geom::CUSTOM) => "rect",
        other => other,
    };
    let mut sb = format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Shape {}\"{descr}/><p:cNvSpPr{}/><p:nvPr/></p:nvSpPr><p:spPr>{xfrm}<a:prstGeom prst=\"{prst}\"><a:avLst/></a:prstGeom>",
        id - 1,
        if !sh.lines.is_empty() && sh.fill.is_none() && sh.line.is_none() { " txBox=\"1\"" } else { "" }
    );
    sb.push_str(&match sh.fill {
        Some(fill) => format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(fill)),
        None => "<a:noFill/>".into(),
    });
    sb.push_str(&match sh.line {
        Some(line) => format!("<a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:ln>", hex(line)),
        None => "<a:ln><a:noFill/></a:ln>".into(),
    });
    let anchor = match if sh.anchor >= 0 { sh.anchor } else if sh.center { 1 } else { 0 } {
        1 => "ctr",
        2 => "b",
        _ => "t",
    };
    sb.push_str(&format!("</p:spPr><p:txBody><a:bodyPr wrap=\"square\" anchor=\"{anchor}\"><a:normAutofit/></a:bodyPr><a:lstStyle/>"));
    if sh.lines.is_empty() {
        sb.push_str("<a:p><a:endParaRPr lang=\"en-US\"/></a:p>");
    }
    for l in &sh.lines {
        let algn = match if l.align >= 0 { l.align } else if sh.center { 1 } else { -1 } {
            0 => " algn=\"l\"",
            1 => " algn=\"ctr\"",
            2 => " algn=\"r\"",
            _ => "",
        };
        let lvl = if l.level > 0 { format!(" lvl=\"{}\"", l.level) } else { String::new() };
        let mar_l = if l.bullet || l.numbered() {
            format!(" marL=\"{}\" indent=\"-285750\"", 285750 + 457200 * l.level)
        } else if l.level > 0 {
            format!(" marL=\"{}\" indent=\"0\"", 457200 * l.level)
        } else {
            String::new()
        };
        sb.push_str(&format!("<a:p><a:pPr{mar_l}{lvl}{algn}>"));
        if l.spacing != 1.0 {
            sb.push_str(&format!("<a:lnSpc><a:spcPct val=\"{}\"/></a:lnSpc>", (l.spacing * 100000.0) as i32));
        }
        if l.numbered() {
            sb.push_str("<a:buFont typeface=\"+mj-lt\"/><a:buAutoNum type=\"arabicPeriod\"/>");
        } else if l.bullet {
            sb.push_str(&format!("<a:buChar char=\"{}\"/>", esc(&l.bullet_char)));
        } else {
            sb.push_str("<a:buNone/>");
        }
        sb.push_str("</a:pPr>");
        if l.words().is_empty() {
            sb.push_str(&format!("<a:endParaRPr lang=\"en-US\" sz=\"{}\"/></a:p>", (l.size_pt * 100.0) as i32));
            continue;
        }
        sb.push_str(&format!(
            "<a:r><a:rPr lang=\"en-US\" sz=\"{}\"{}{}{} dirty=\"0\">",
            (l.size_pt * 100.0) as i32,
            if l.bold { " b=\"1\"" } else { "" },
            if l.italic { " i=\"1\"" } else { "" },
            if l.underline { " u=\"sng\"" } else { "" }
        ));
        if let Some(color) = l.color {
            sb.push_str(&format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(color)));
        }
        if let Some(font) = &l.font {
            sb.push_str(&format!("<a:latin typeface=\"{}\"/><a:cs typeface=\"{}\"/>", esc(font), esc(font)));
        }
        sb.push_str(&format!("</a:rPr><a:t>{}</a:t></a:r></a:p>", esc(l.words())));
    }
    sb.push_str("</p:txBody></p:sp>");
    sb
}

const THEME_XML: &str = "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Voffice\"><a:themeElements><a:clrScheme name=\"Voffice\"><a:dk1><a:srgbClr val=\"181816\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1><a:dk2><a:srgbClr val=\"3A372F\"/></a:dk2><a:lt2><a:srgbClr val=\"FFF3E7\"/></a:lt2><a:accent1><a:srgbClr val=\"FDE99B\"/></a:accent1><a:accent2><a:srgbClr val=\"9BD8A9\"/></a:accent2><a:accent3><a:srgbClr val=\"B8CAF5\"/></a:accent3><a:accent4><a:srgbClr val=\"EDFE5E\"/></a:accent4><a:accent5><a:srgbClr val=\"3D5FA8\"/></a:accent5><a:accent6><a:srgbClr val=\"2F5D3D\"/></a:accent6><a:hlink><a:srgbClr val=\"3D5FA8\"/></a:hlink><a:folHlink><a:srgbClr val=\"666666\"/></a:folHlink></a:clrScheme><a:fontScheme name=\"Voffice\"><a:majorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme><a:fmtScheme name=\"Voffice\"><a:fillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w=\"6350\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln><a:ln w=\"6350\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln><a:ln w=\"6350\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>";

/// Writes a deck from scratch (the Kotlin `Pptx.write`): one blank layout, the Voffice theme, notes
/// pages for slides with notes, media with click-to-play timing.
pub fn write_deck(deck: &Deck) -> Vec<u8> {
    let cx = (deck.w_pt * EMU) as i64;
    let cy = (deck.h_pt * EMU) as i64;
    let mut entries: Entries = Vec::new();
    let put = |entries: &mut Entries, name: &str, bytes: Vec<u8>| entries.push((name.to_string(), bytes));
    let n = deck.slides.len();
    let noted: Vec<usize> = deck.slides.iter().enumerate().filter(|(_, s)| !s.notes.trim().is_empty()).map(|(i, _)| i).collect();
    let mut media_defaults_map: Vec<(String, String)> = Vec::new();
    for s in &deck.slides {
        for sh in &s.shapes {
            if let Some(m) = &sh.media {
                let ext = media::ext_of(&m.mime, &m.name);
                if let Some(slot) = media_defaults_map.iter_mut().find(|(e, _)| *e == ext) {
                    slot.1 = m.mime.clone();
                } else {
                    media_defaults_map.push((ext, m.mime.clone()));
                }
            }
        }
    }
    let media_defaults: String = media_defaults_map
        .iter()
        .map(|(ext, mime)| format!("<Default Extension=\"{ext}\" ContentType=\"{}\"/>", esc(mime)))
        .collect();
    put(
        &mut entries,
        "[Content_Types].xml",
        format!(
            "{HDR}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/>\
             <Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/>\
             <Default Extension=\"bmp\" ContentType=\"image/bmp\"/><Default Extension=\"webp\" ContentType=\"image/webp\"/>{media_defaults}\
             <Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>\
             <Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/>\
             <Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/>\
             <Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>{}{}</Types>",
            (1..=n)
                .map(|i| format!("<Override PartName=\"/ppt/slides/slide{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"))
                .collect::<String>(),
            if noted.is_empty() {
                String::new()
            } else {
                format!(
                    "<Override PartName=\"/ppt/notesMasters/notesMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml\"/>\
                     <Override PartName=\"/ppt/theme/theme2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>{}",
                    noted
                        .iter()
                        .map(|i| format!(
                            "<Override PartName=\"/ppt/notesSlides/notesSlide{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>",
                            i + 1
                        ))
                        .collect::<String>()
                )
            }
        )
        .into_bytes(),
    );
    put(&mut entries, "_rels/.rels", rels_xml(&[("rId1", "officeDocument", "ppt/presentation.xml")]).into_bytes());
    put(
        &mut entries,
        "ppt/presentation.xml",
        format!(
            "{HDR}<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>{}\
             <p:sldIdLst>{}</p:sldIdLst><p:sldSz cx=\"{cx}\" cy=\"{cy}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>",
            if noted.is_empty() {
                String::new()
            } else {
                format!("<p:notesMasterIdLst><p:notesMasterId r:id=\"rId{}\"/></p:notesMasterIdLst>", n + 2)
            },
            (1..=n).map(|i| format!("<p:sldId id=\"{}\" r:id=\"rId{}\"/>", 255 + i, i + 1)).collect::<String>()
        )
        .into_bytes(),
    );
    {
        let mut rels: Vec<(String, String, String)> = vec![("rId1".into(), "slideMaster".into(), "slideMasters/slideMaster1.xml".into())];
        for i in 1..=n {
            rels.push((format!("rId{}", i + 1), "slide".into(), format!("slides/slide{i}.xml")));
        }
        if !noted.is_empty() {
            rels.push((format!("rId{}", n + 2), "notesMaster".into(), "notesMasters/notesMaster1.xml".into()));
        }
        let refs: Vec<(&str, &str, &str)> = rels.iter().map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str())).collect();
        put(&mut entries, "ppt/_rels/presentation.xml.rels", rels_xml(&refs).into_bytes());
    }
    let empty = "<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld>";
    put(
        &mut entries,
        "ppt/slideMasters/slideMaster1.xml",
        format!(
            "{HDR}<p:sldMaster {NS}>{empty}<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst></p:sldMaster>"
        )
        .into_bytes(),
    );
    put(
        &mut entries,
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        rels_xml(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"), ("rId2", "theme", "../theme/theme1.xml")]).into_bytes(),
    );
    put(
        &mut entries,
        "ppt/slideLayouts/slideLayout1.xml",
        format!(
            "{HDR}<p:sldLayout {NS} type=\"blank\" preserve=\"1\">{}<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>",
            empty.replacen("<p:cSld>", "<p:cSld name=\"Blank\">", 1)
        )
        .into_bytes(),
    );
    put(
        &mut entries,
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        rels_xml(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")]).into_bytes(),
    );
    put(&mut entries, "ppt/theme/theme1.xml", format!("{HDR}{THEME_XML}").into_bytes());
    if !noted.is_empty() {
        // Notes pages need a notes master (with a theme of its own, as PowerPoint writes it).
        put(&mut entries, "ppt/theme/theme2.xml", format!("{HDR}{THEME_XML}").into_bytes());
        put(
            &mut entries,
            "ppt/notesMasters/notesMaster1.xml",
            format!(
                "{HDR}<p:notesMaster {NS}>{empty}<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/></p:notesMaster>"
            )
            .into_bytes(),
        );
        put(
            &mut entries,
            "ppt/notesMasters/_rels/notesMaster1.xml.rels",
            rels_xml(&[("rId1", "theme", "../theme/theme2.xml")]).into_bytes(),
        );
    }
    for (si, s) in deck.slides.iter().enumerate() {
        let mut sb = format!("{HDR}<p:sld {NS}{}><p:cSld>", if s.hidden { " show=\"0\"" } else { "" });
        if let Some(bg) = s.bg {
            sb.push_str(&format!("<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>", hex(bg)));
        }
        sb.push_str("<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>");
        // rel id, relationship type, media path
        let mut pics: Vec<(String, String, String)> = Vec::new();
        let key_to_id: HashMap<i32, i32> = s
            .shapes
            .iter()
            .enumerate()
            .filter_map(|(i, sh)| sh.key.map(|k| (k, i as i32 + 2)))
            .collect();
        for (i, sh) in s.shapes.iter().enumerate() {
            let shared = std::cell::RefCell::new((std::mem::take(&mut pics), Vec::<(String, Vec<u8>)>::new()));
            let shape = shape_xml(
                sh,
                i as i32 + 2,
                cx,
                cy,
                &|key| key.and_then(|k| key_to_id.get(&k).copied()),
                &mut |pic| {
                    let ext = match crate::office_logic::picture_type(&pic.bytes) {
                        Some("jpeg") => "jpeg",
                        Some("gif") => "gif",
                        Some("bmp") => "bmp",
                        Some("webp") => "webp",
                        _ => "png",
                    };
                    let mut g = shared.borrow_mut();
                    let path = format!("ppt/media/s{}i{}.{ext}", si + 1, g.0.len() + 1);
                    g.1.push((path.clone(), pic.bytes.clone()));
                    let rid = format!("rIdP{}", g.0.len() + 1);
                    g.0.push((rid.clone(), "image".into(), path));
                    rid
                },
                &mut |m| {
                    let ext = media::ext_of(&m.mime, &m.name);
                    let mut g = shared.borrow_mut();
                    let path = format!("ppt/media/s{}m{}.{ext}", si + 1, g.0.len() + 1);
                    g.1.push((path.clone(), m.bytes.clone()));
                    let rid = format!("rIdM{}", g.0.len() + 1);
                    g.0.push((rid.clone(), if m.kind == media::AUDIO { "audio".into() } else { "video".into() }, path));
                    rid
                },
            );
            let (pics_back, media_entries) = shared.into_inner();
            pics = pics_back;
            for (name, bytes) in media_entries {
                put(&mut entries, &name, bytes);
            }
            sb.push_str(&shape);
        }
        sb.push_str("</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>");
        // Click-to-play timing for the slide's media shapes.
        let media_shapes: Vec<(usize, &SShape)> = s.shapes.iter().enumerate().filter(|(_, sh)| sh.media.is_some()).collect();
        if !media_shapes.is_empty() {
            let mut tn = 3;
            let mut nid = move || {
                let v = tn;
                tn += 1;
                v
            };
            sb.push_str("<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst>");
            sb.push_str("<p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst/></p:cTn>");
            sb.push_str("<p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>");
            sb.push_str("<p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>");
            for (i, sh) in &media_shapes {
                let spid = i + 2;
                let tag = if sh.media.as_ref().unwrap().kind == media::AUDIO { "p:audio" } else { "p:video" };
                sb.push_str(&format!(
                    "<p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\" evt=\"onClick\"><p:tgtEl><p:spTgt spid=\"{spid}\"/></p:tgtEl></p:cond></p:stCondLst><p:childTnLst>",
                    nid()
                ));
                sb.push_str(&format!(
                    "<p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>",
                    nid()
                ));
                sb.push_str(&format!(
                    "<p:par><p:cTn id=\"{}\" presetID=\"1\" presetClass=\"mediacall\" presetSubtype=\"0\" fill=\"hold\" grpId=\"0\" nodeType=\"clickEffect\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>",
                    nid()
                ));
                sb.push_str(&format!(
                    "<p:cTn id=\"{}\" dur=\"indefinite\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>",
                    nid()
                ));
                sb.push_str(&format!(
                    "<{tag}><p:cMediaNode vol=\"80000\"><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst/></p:cTn><p:tgtEl><p:spTgt spid=\"{spid}\"/></p:tgtEl></p:cMediaNode></{tag}>",
                    nid()
                ));
                sb.push_str("</p:childTnLst></p:cTn></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>");
            }
            sb.push_str("</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>");
        }
        sb.push_str("</p:sld>");
        put(&mut entries, &format!("ppt/slides/slide{}.xml", si + 1), sb.into_bytes());
        if !s.notes.trim().is_empty() {
            let paras: String = s
                .notes
                .lines()
                .map(|l| {
                    if l.is_empty() {
                        "<a:p><a:endParaRPr lang=\"en-US\"/></a:p>".to_string()
                    } else {
                        format!("<a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t>{}</a:t></a:r></a:p>", esc(l))
                    }
                })
                .collect();
            put(
                &mut entries,
                &format!("ppt/notesSlides/notesSlide{}.xml", si + 1),
                format!(
                    "{HDR}<p:notes {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>\
                     <p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Notes Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/>\
                     <p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"
                )
                .into_bytes(),
            );
            put(
                &mut entries,
                &format!("ppt/notesSlides/_rels/notesSlide{}.xml.rels", si + 1),
                rels_xml(&[
                    ("rId1", "notesMaster", "../notesMasters/notesMaster1.xml"),
                    ("rId2", "slide", &format!("../slides/slide{}.xml", si + 1)),
                ])
                .into_bytes(),
            );
        }
        let mut rels: Vec<(String, String, String)> =
            vec![("rId1".into(), "slideLayout".into(), "../slideLayouts/slideLayout1.xml".into())];
        for (rid, ty, path) in &pics {
            rels.push((rid.clone(), ty.clone(), format!("../media/{}", after_last(path, '/'))));
        }
        if !s.notes.trim().is_empty() {
            rels.push(("rId2".into(), "notesSlide".into(), format!("../notesSlides/notesSlide{}.xml", si + 1)));
        }
        let refs: Vec<(&str, &str, &str)> = rels.iter().map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str())).collect();
        put(&mut entries, &format!("ppt/slides/_rels/slide{}.xml.rels", si + 1), rels_xml(&refs).into_bytes());
    }
    write_entries(&entries, false)
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::fx::{Dir, TransitionKind};
    use super::super::style::{Dash, Line as StyleLine};

    fn corpus(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/corpus/{name}", env!("CARGO_MANIFEST_DIR")))
            .expect("corpus file")
    }
    fn complex() -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/complex/complex.pptx", env!("CARGO_MANIFEST_DIR")))
            .expect("complex file")
    }
    fn open(name: &str) -> PptxDoc {
        PptxDoc::from_bytes(&corpus(name)).expect("open corpus pptx")
    }
    fn reopen(d: &mut PptxDoc) -> PptxDoc {
        PptxDoc::from_bytes(&d.write()).expect("reopen written pptx")
    }
    fn texts(s: &SlideM) -> Vec<String> {
        s.shapes.iter().flat_map(|sh| sh.lines.iter().map(|l| l.text.clone())).collect()
    }
    fn all_texts(d: &Deck) -> Vec<String> {
        d.slides.iter().flat_map(texts).collect()
    }
    fn png() -> ImageInput {
        ImageInput { bytes: media::placeholder_poster(), ext: "png".into(), w_px: 1, h_px: 1 }
    }

    /// Slide 1 of launch.pptx with `shapes` added to its tree and a PNG as rId900.
    fn with_shapes(shapes: &str) -> Deck {
        let mut e = read_entries(&corpus("launch.pptx")).unwrap();
        let slide = String::from_utf8(e.iter().find(|(n, _)| n == "ppt/slides/slide1.xml").unwrap().1.clone()).unwrap();
        set_entry(&mut e, "ppt/slides/slide1.xml", slide.replacen("</p:spTree>", &format!("{shapes}</p:spTree>"), 1).into_bytes());
        let rels = String::from_utf8(e.iter().find(|(n, _)| n == "ppt/slides/_rels/slide1.xml.rels").unwrap().1.clone()).unwrap();
        let rel = "<Relationship Id=\"rId900\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/v900.png\"/>";
        set_entry(&mut e, "ppt/slides/_rels/slide1.xml.rels", rels.replacen("</Relationships>", &format!("{rel}</Relationships>"), 1).into_bytes());
        set_entry(&mut e, "ppt/media/v900.png", png().bytes);
        read(&write_entries(&e, false)).unwrap()
    }

    #[test]
    fn custom_outlines_picture_fills_transparency_and_text_boxes() {
        let xf = "<a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"914400\" cy=\"914400\"/></a:xfrm>";
        let d = with_shapes(&format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"901\" name=\"Dot\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{xf}<a:custGeom><a:avLst/><a:gdLst/>\
             <a:pathLst><a:path w=\"100\" h=\"100\"><a:moveTo><a:pt x=\"100\" y=\"50\"/></a:moveTo><a:arcTo wR=\"50\" hR=\"50\" stAng=\"0\" swAng=\"21600000\"/><a:close/></a:path></a:pathLst>\
             </a:custGeom><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></p:spPr></p:sp>\
             <p:sp><p:nvSpPr><p:cNvPr id=\"902\" name=\"Photo frame\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{xf}<a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom>\
             <a:blipFill><a:blip r:embed=\"rId900\"><a:alphaModFix amt=\"50000\"/></a:blip><a:srcRect l=\"10000\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill></p:spPr></p:sp>\
             <p:pic><p:nvPicPr><p:cNvPr id=\"903\" name=\"Hidden\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"rId900\"><a:alphaModFix amt=\"0\"/></a:blip>\
             <a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{xf}<a:prstGeom prst=\"roundRect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>\
             <p:sp><p:nvSpPr><p:cNvPr id=\"904\" name=\"Big title\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{xf}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
             <p:txBody><a:bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\"><a:spAutoFit/></a:bodyPr><a:p><a:pPr><a:spcBef><a:spcPts val=\"600\"/></a:spcBef><a:spcAft><a:spcPct val=\"50000\"/></a:spcAft></a:pPr><a:r><a:rPr sz=\"7200\"/><a:t>Introduction</a:t></a:r></a:p></p:txBody></p:sp>"
        ));
        let s = &d.slides[0].shapes;
        let dot = s.iter().find(|sh| sh.fill == Some(0xFFFF0000u32 as i32) && sh.geom.starts_with("cust:")).expect("custom outline read");
        let o = super::super::geom::outline(&dot.geom, 100.0, 100.0, &[]);
        assert!(o.paths[0].cmds.len() >= 5, "a circle of curves: {:?}", o.paths[0].cmds);
        let frame = s.iter().find(|sh| sh.geom == "ellipse" && sh.image.is_some()).expect("picture fill read");
        assert!((frame.opacity - 0.5).abs() < 0.001 && frame.crop.is_some_and(|c| (c.left - 0.1).abs() < 0.001));
        let hidden = s.iter().find(|sh| sh.geom == "roundRect" && sh.image.is_some()).expect("picture cut to its shape");
        assert_eq!(hidden.opacity, 0.0);
        let title = s.iter().find(|sh| sh.lines.iter().any(|l| l.text == "Introduction")).unwrap();
        assert_eq!((title.text_fit, title.wrap), (2, false));
        assert_eq!(title.insets, vec![0.0; 4]);
        assert_eq!((title.lines[0].space_before, title.lines[0].space_after), (6.0, 36.0));
        // Shapes of the file keep the defaults: PowerPoint does not shrink text that has no autofit.
        assert!(d.slides[0].shapes.iter().filter(|sh| !sh.lines.is_empty()).all(|sh| sh.text_fit >= 0 && sh.insets.len() == 4));
    }

    #[test]
    fn corpus_and_complex_read_and_round_trip() {
        for name in ["launch.pptx", "lo-launch.pptx", "classic-4x3.pptx", "notes.pptx", "poi-table_test.pptx"] {
            let deck = read(&corpus(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!deck.slides.is_empty(), "{name} has slides");
            assert!(deck.w_pt > 0.0 && deck.h_pt > 0.0, "{name} size");
            let has_table = deck.slides.iter().any(|s| s.shapes.iter().any(|sh| sh.table.is_some()));
            assert!(!all_texts(&deck).is_empty() || has_table, "{name} has text/table: {:?}", all_texts(&deck));
            if name == "poi-table_test.pptx" {
                assert!(has_table, "poi table grid read");
            }
            let mut doc = open(name);
            assert_eq!(doc.version(), 0);
            assert!(!doc.changed());
            let back = reopen(&mut doc).deck();
            assert_eq!(back.slides.len(), deck.slides.len(), "{name} slide count after round trip");
            assert_eq!(all_texts(&back), all_texts(&deck), "{name} texts after round trip");
        }
        let deck = read(&complex()).expect("complex.pptx reads");
        assert!(!deck.slides.is_empty());
        assert!(!all_texts(&deck).is_empty(), "complex texts: {:?}", all_texts(&deck));
        let mut doc = PptxDoc::from_bytes(&complex()).unwrap();
        let back = reopen(&mut doc).deck();
        assert_eq!(back.slides.len(), deck.slides.len());
        assert_eq!(all_texts(&back), all_texts(&deck));
        // Tables and charts of the complex deck survive being read.
        let _ = deck.slides.iter().flat_map(|s| &s.shapes).filter(|sh| sh.table.is_some() || sh.chart.is_some()).count();
    }

    #[test]
    fn table_style_gives_header_and_bands() {
        // PptxTableStyleTest: Medium Style 2 - Accent 1.
        let deck = open("poi-table_test.pptx").deck();
        let t = deck.slides.iter().flat_map(|s| &s.shapes).find(|sh| sh.table.is_some()).expect("a table");
        let fills = t.table_fill.as_ref().expect("table fills");
        assert_eq!(fills[0][0], Some(0xFF5B_9BD5u32 as i32));
        assert!(fills[1][0].is_some() && fills[2][0].is_some());
        assert_ne!(fills[1][0], fills[2][0]);
        assert_eq!(fills[1][0], fills[3][0]);
        assert_eq!(t.line, Some(-1), "white lines between cells");
    }

    #[test]
    fn slide_edits_survive_saving() {
        // SlideEditTest.everything, on a PowerPoint-like and a notes-master-less file.
        for name in ["launch.pptx", "classic-4x3.pptx"] {
            let mut d = open(name);
            let n0 = d.deck().slides.len();
            assert!(d.add_slide(0, layout::CONTENT as i32, &["Agenda".into(), String::new(), "Plan\nBuild\nShip".into()]));
            let s = d.deck().slides.into_iter().nth(1).unwrap();
            assert_eq!(texts(&s), ["Agenda", "Plan", "Build", "Ship"], "{name}");
            assert!(s.shapes.iter().flat_map(|sh| &sh.lines).skip(1).all(|l| l.bullet), "{name} body bullets");
            assert!(d.add_text_box(1, "Note this"));
            let line = d
                .deck()
                .slides
                .into_iter()
                .nth(1)
                .unwrap()
                .shapes
                .into_iter()
                .flat_map(|sh| sh.lines)
                .find(|l| l.text == "Note this")
                .unwrap();
            d.format_line(
                line.ref_id.unwrap(),
                &LineFmt { bold: Some(true), italic: Some(true), size_pt: Some(32.0), color: Some(0xFFC0_0000u32 as i32), align: Some(1), ..Default::default() },
            );
            let bx = d.objects(1).into_iter().find(|o| o.kind == "text").unwrap();
            d.update_object(1, bx.id, 0.1, 0.7, 0.6, 0.2, None);
            d.reorder_object(1, bx.id, false);
            d.set_background(1, Some(0xFF20_3040u32 as i32));
            d.set_notes(1, "Speak slowly.\nThen demo.");
            d.set_transition(1, 2);
            d.set_transition(0, 1);
            assert!(d.changed());
            let mut back = reopen(&mut d);
            let deck = back.deck();
            assert_eq!(deck.slides.len(), n0 + 1, "{name}");
            let s = &deck.slides[1];
            let f = s.shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.text == "Note this").unwrap();
            assert!(f.bold && f.italic, "{name}");
            assert!((f.size_pt - 32.0).abs() < 0.6, "{name} size {}", f.size_pt);
            assert_eq!(f.color, Some(0xFFC0_0000u32 as i32), "{name}");
            assert_eq!(f.align, 1, "{name}");
            let o = back.objects(1).into_iter().find(|o| o.kind == "text").unwrap();
            assert!((o.x - 0.1).abs() < 0.01 && (o.y - 0.7).abs() < 0.01 && (o.w - 0.6).abs() < 0.01, "{name} box {o:?}");
            assert_eq!(s.bg, Some(0xFF20_3040u32 as i32), "{name}");
            assert_eq!(s.notes, "Speak slowly.\nThen demo.", "{name}");
            assert_eq!(s.transition, 2, "{name}");
            assert_eq!(deck.slides[0].transition, 1, "{name}");
            back.set_transition(1, 0);
            back.set_background(1, None);
            back.set_notes(1, "Changed");
            let again = reopen(&mut back).deck().slides.into_iter().nth(1).unwrap();
            assert_eq!(again.transition, 0, "{name}");
            assert_eq!(again.notes, "Changed", "{name}");
        }
    }

    #[test]
    fn set_text_and_format_line_by_ref() {
        let mut d = open("launch.pptx");
        let line = d
            .deck()
            .slides
            .into_iter()
            .flat_map(|s| s.shapes)
            .flat_map(|sh| sh.lines)
            .find(|l| l.ref_id.is_some() && !l.words().trim().is_empty())
            .expect("an editable line");
        let ref_id = line.ref_id.unwrap();
        d.set_text(ref_id, "Replaced words");
        assert!(all_texts(&d.deck()).iter().any(|t| t.contains("Replaced words")));
        d.format_line(
            ref_id,
            &LineFmt {
                underline: Some(true),
                font: Some("Georgia".into()),
                list: Some(2),
                level: Some(1),
                spacing: Some(1.5),
                ..Default::default()
            },
        );
        let back = reopen(&mut d).deck();
        let l = back
            .slides
            .iter()
            .flat_map(|s| &s.shapes)
            .flat_map(|sh| &sh.lines)
            .find(|l| l.words().contains("Replaced words"))
            .expect("replaced line after reopen");
        assert!(l.underline);
        assert_eq!(l.font.as_deref(), Some("Georgia"));
        assert!(l.numbered(), "numbered prefix: {:?}", l.text);
        assert_eq!(l.level, 1);
        assert!((l.spacing - 1.5).abs() < 0.01);
        // The same ref still edits after other deck() calls.
        d.set_text(ref_id, "Again");
        assert!(all_texts(&d.deck()).iter().any(|t| t.contains("Again")));
    }

    #[test]
    fn slide_order_duplicate_delete_add_layouts() {
        let mut d = open("launch.pptx");
        let n0 = d.deck().slides.len();
        let first_texts = texts(&d.deck().slides[0]);
        d.duplicate(0);
        assert_eq!(d.deck().slides.len(), n0 + 1);
        assert_eq!(texts(&d.deck().slides[1]), first_texts);
        d.move_slide(1, (n0) as i32);
        assert_eq!(texts(&d.deck().slides[n0 as usize]), first_texts);
        d.delete(n0 as i32);
        assert_eq!(d.deck().slides.len(), n0);
        for layout_id in layout::ALL {
            assert!(d.add_slide(0, layout_id as i32, &["T".into(), "Sub".into(), "One\nTwo".into(), "Three".into(), "H1".into(), "H2".into(), "Pic".into()]), "layout {layout_id}");
            d.delete(1);
        }
        assert_eq!(reopen(&mut d).deck().slides.len(), n0);
        // change_layout keeps the words and moves the boxes.
        assert!(d.add_slide(0, layout::CONTENT as i32, &["Head".into(), String::new(), "Body line".into()]));
        assert!(d.change_layout(1, layout::TITLE as i32));
        let s = d.deck().slides.into_iter().nth(1).unwrap();
        assert!(texts(&s).iter().any(|t| t == "Head"));
        assert!(texts(&s).iter().any(|t| t == "Body line"));
        assert!(d.change_layout(1, layout::BLANK as i32));
        assert!(!d.change_layout(1, 99));
        let back = reopen(&mut d).deck();
        assert!(texts(&back.slides[1]).iter().any(|t| t == "Head"));
    }

    #[test]
    fn objects_shapes_pictures_groups_and_order() {
        let mut d = open("launch.pptx");
        assert!(d.add_slide(0, layout::BLANK as i32, &[]));
        assert!(d.add_shape(1, "ellipse", 0xFF4F_7CACu32 as i32));
        assert!(d.add_shape(1, "rightArrow", 0xFFED_7D31u32 as i32));
        assert!(d.add_picture(1, &png()));
        let objs = d.objects(1);
        assert_eq!(objs.len(), 3, "{objs:?}");
        assert_eq!(objs[0].kind, "ellipse");
        assert_eq!(objs[2].kind, "picture");
        let (a, b) = (objs[0].id, objs[1].id);
        d.update_object(1, a, 0.05, 0.05, 0.2, 0.2, Some(0xFF00_8000u32 as i32));
        d.set_fill(1, b, Some(0xFFFF_0000u32 as i32));
        d.set_outline(1, b, Some(0xFF00_0000u32 as i32), 2.5);
        d.set_rotation(1, b, 30.0);
        d.flip_object(1, b, true);
        let o = d.objects(1).into_iter().find(|o| o.id == b).unwrap();
        assert_eq!(o.color, Some(0xFFFF_0000u32 as i32));
        assert_eq!(o.outline, Some(0xFF00_0000u32 as i32));
        assert!((o.rotation - 330.0).abs() < 0.1, "flip mirrors rotation: {}", o.rotation);
        assert!(o.flip_h);
        // Drawing order, grouping, ungrouping, duplicating, removing.
        d.order_objects(1, &[a], 2);
        assert_eq!(d.objects(1).last().unwrap().id, a);
        d.order_objects(1, &[a], 3);
        assert_eq!(d.objects(1).first().unwrap().id, a);
        let group = d.group_objects(1, &[a, b]).expect("group");
        assert_eq!(d.objects(1).iter().find(|o| o.id == group).unwrap().kind, "group");
        assert!(d.deck().slides[1].shapes.iter().any(|sh| sh.geom == "ellipse"));
        let kids = d.ungroup_object(1, group);
        assert_eq!(kids.len(), 2);
        let copy = d.duplicate_object(1, a).expect("duplicate object");
        assert!(d.objects(1).iter().any(|o| o.id == copy));
        d.remove_object(1, copy);
        assert!(!d.objects(1).iter().any(|o| o.id == copy));
        // A line with ends.
        let line = d.add_line(1, "straightConnector1", 0xFF40_4040u32 as i32, 0, 1).expect("line");
        let o = d.objects(1).into_iter().find(|o| o.id == line).unwrap();
        assert_eq!(o.tail, 1);
        d.set_line_ends(1, line, 3, 0);
        let o = d.objects(1).into_iter().find(|o| o.id == line).unwrap();
        assert_eq!((o.head, o.tail), (3, 0));
        let mut back = reopen(&mut d);
        assert!(back.objects(1).iter().any(|o| o.kind == "ellipse"));
        assert!(back.objects(1).iter().any(|o| o.kind == "picture"));
        assert!(back.deck().slides[1].shapes.iter().any(|sh| sh.image.is_some()));
    }

    #[test]
    fn tables_insert_edit_merge_split_style() {
        let mut d = open("launch.pptx");
        let id = d.add_table(0, 3, 2).expect("table");
        assert_eq!(d.table_cells(0, id).unwrap(), vec![vec!["", ""], vec!["", ""], vec!["", ""]]);
        assert!(!d.table_has_merged_cells(0, id));
        let cells = vec![
            vec!["Region".into(), "Sales".into()],
            vec!["North".into(), "120".into()],
            vec!["South\nEast".into(), "95".into()],
        ];
        assert!(d.set_table(0, id, &cells));
        let mut back = reopen(&mut d);
        assert_eq!(back.table_cells(0, id).unwrap(), cells);
        let drawn = back.deck().slides[0].shapes.iter().find(|sh| sh.table.is_some()).unwrap().clone();
        assert_eq!(drawn.table.as_ref().unwrap()[0][0], "Region");
        assert!(drawn.table_fill.is_some());
        // Wider, then shorter.
        let wider = vec![
            vec!["Region".into(), "Sales".into(), "Growth".into()],
            vec!["North".into(), "120".into(), "4%".into()],
            vec!["South\nEast".into(), "95".into(), "2%".into()],
            vec!["West".into(), "80".into(), "1%".into()],
        ];
        assert!(back.set_table(0, id, &wider));
        let mut back = reopen(&mut back);
        assert_eq!(back.table_cells(0, id).unwrap(), wider);
        let h = back.objects(0).into_iter().find(|o| o.id == id).unwrap().h;
        assert!(back.set_table(0, id, &wider[..2]));
        let mut back = reopen(&mut back);
        assert_eq!(back.table_cells(0, id).unwrap(), wider[..2]);
        assert!(back.objects(0).into_iter().find(|o| o.id == id).unwrap().h < h);
        // Merge, split, style.
        assert!(back.set_table(0, id, &wider));
        assert!(back.merge_table_cells(0, id, 0, 0, 0, 1));
        assert!(back.table_has_merged_cells(0, id));
        let merged_cells = back.table_cells(0, id).unwrap();
        assert!(merged_cells[0][0].contains("Region") && merged_cells[0][0].contains("Sales"), "{merged_cells:?}");
        let mut back = reopen(&mut back);
        assert!(back.table_has_merged_cells(0, id));
        assert!(back.split_table_cell(0, id, 0, 1));
        assert!(!back.table_has_merged_cells(0, id));
        assert!(back.set_table_style(0, id, "green"));
        assert_eq!(back.table_style_of(0, id).as_deref(), Some("green"));
        let mut back = reopen(&mut back);
        assert_eq!(back.table_style_of(0, id).as_deref(), Some("green"));
        let drawn = back.deck().slides[0].shapes.iter().find(|sh| sh.table.is_some()).unwrap().clone();
        assert_eq!(drawn.table_fill.as_ref().unwrap()[0][0], Some(0xFF70_AD47u32 as i32));
        assert!(back.set_table_style(0, id, "none"));
        assert_eq!(back.table_style_of(0, id), None);
        assert!(!back.set_table_style(0, id, "plaid"));
    }

    #[test]
    fn links_alt_crop_replace_picture() {
        let mut d = open("launch.pptx");
        assert!(d.add_slide(0, layout::BLANK as i32, &[]));
        assert!(d.add_picture(1, &png()));
        assert!(d.add_shape(1, "rect", 0xFF4F_7CACu32 as i32));
        let objs = d.objects(1);
        let (pic, shape) = (objs[0].id, objs[1].id);
        d.set_link(1, shape, Some("https://example.com/page"));
        assert_eq!(d.link_of(1, shape).as_deref(), Some("https://example.com/page"));
        assert_eq!(d.deck().slides[1].shapes.iter().find(|sh| sh.key == Some(shape)).unwrap().link.as_deref(), Some("https://example.com/page"));
        d.set_alt_text(1, pic, Some("A tiny picture"));
        assert_eq!(d.alt_text_of(1, pic).as_deref(), Some("A tiny picture"));
        assert!(d.set_crop(1, pic, Some(SCrop { left: 0.1, top: 0.2, right: 0.1, bottom: 0.0 })));
        let crop = d.crop_of(1, pic).unwrap();
        assert!((crop.left - 0.1).abs() < 0.001 && (crop.top - 0.2).abs() < 0.001);
        assert!(d.replace_picture(1, pic, &png()));
        let mut back = reopen(&mut d);
        assert_eq!(back.link_of(1, shape).as_deref(), Some("https://example.com/page"));
        assert_eq!(back.alt_text_of(1, pic).as_deref(), Some("A tiny picture"));
        assert!(back.crop_of(1, pic).is_some());
        back.set_link(1, shape, None);
        assert_eq!(back.link_of(1, shape), None);
        back.set_alt_text(1, pic, Some("  "));
        assert_eq!(back.alt_text_of(1, pic), None);
        assert!(back.set_crop(1, pic, None));
        assert_eq!(back.crop_of(1, pic), None);
        assert!(!back.set_crop(1, shape, Some(SCrop::default())));
    }

    #[test]
    fn charts_insert_edit_and_embedded_workbook() {
        let mut d = open("launch.pptx");
        let id = d
            .add_chart(0, 0, &["Q1".into(), "Q2".into()], &[("Sales".into(), vec![10.0, 20.0]), ("Costs".into(), vec![4.0, 6.0])], "Results")
            .expect("chart");
        let chart = d.chart_of(0, id).expect("chart data");
        assert_eq!(chart.kind, 0);
        assert_eq!(chart.categories, ["Q1", "Q2"]);
        assert_eq!(chart.series[0], ("Sales".into(), vec![10.0, 20.0]));
        assert_eq!(chart.title, "Results");
        assert!(d.objects(0).iter().any(|o| o.id == id && o.kind == "chart"));
        assert!(d.deck().slides[0].shapes.iter().any(|sh| sh.chart.as_ref().is_some_and(|c| c.title == "Results")));
        // The embedded workbook is in the package and is a real xlsx.
        let bytes = d.write();
        let entries = read_entries(&bytes).unwrap();
        let book = entries.iter().find(|(n, _)| n.starts_with("ppt/embeddings/")).expect("embedded workbook");
        assert_eq!(&book.1[..2], b"PK");
        let wb = crate::xlsx::read(&book.1).expect("embedded xlsx reads");
        assert_eq!(wb.sheets.len(), 1);
        // Edit the data; kind and look stay.
        assert!(d.update_chart(0, id, &["Jan".into(), "Feb".into(), "Mar".into()], &[("Only".into(), vec![1.0, 2.0, 3.0])], "New title"));
        let mut back = reopen(&mut d);
        let chart = back.chart_of(0, id).expect("chart after edit");
        assert_eq!(chart.categories, ["Jan", "Feb", "Mar"]);
        assert_eq!(chart.series, vec![("Only".to_string(), vec![1.0, 2.0, 3.0])]);
        assert_eq!(chart.title, "New title");
        for kind in 0..=3 {
            let cid = back.add_chart(0, kind, &["A".into()], &[("S".into(), vec![1.0])], "").expect("chart kind");
            assert_eq!(back.chart_of(0, cid).unwrap().kind, kind);
        }
        assert!(back.add_chart(0, 0, &[], &[("S".into(), vec![1.0])], "").is_none());
    }

    #[test]
    fn media_and_connectors() {
        let mut d = open("launch.pptx");
        assert!(d.add_slide(0, layout::BLANK as i32, &[]));
        assert!(d.add_shape(1, "rect", 0xFF4F_7CACu32 as i32));
        assert!(d.add_shape(1, "ellipse", 0xFFED_7D31u32 as i32));
        let objs = d.objects(1);
        let (a, b) = (objs[0].id, objs[1].id);
        d.update_object(1, a, 0.05, 0.4, 0.2, 0.2, None);
        d.update_object(1, b, 0.75, 0.4, 0.2, 0.2, None);
        let conn = d.connect_shapes(1, a, b, 1, 3, 0xFF40_4040u32 as i32, "bentConnector3").expect("connector");
        let c = d.connector_of(1, conn).expect("connector ends");
        assert_eq!((c.start_id, c.start_side, c.end_id, c.end_side), (Some(a), 1, Some(b), 3));
        let before = d.objects(1).into_iter().find(|o| o.id == conn).unwrap();
        assert!(before.x <= 0.26 && before.x + before.w >= 0.74, "routed between shapes: {before:?}");
        // Moving a shape re-routes its connector.
        d.update_object(1, b, 0.75, 0.05, 0.2, 0.2, None);
        let after = d.objects(1).into_iter().find(|o| o.id == conn).unwrap();
        assert!(after.y < before.y, "connector follows: {before:?} -> {after:?}");
        assert!(d.set_connector_ends(1, conn, Some(a), 0, None, 3));
        let c = d.connector_of(1, conn).unwrap();
        assert_eq!((c.start_id, c.start_side, c.end_id), (Some(a), 0, None));
        // Media: inserted, reported, kept through animations and saving.
        let media_id = d.add_media(1, b"fake-mp4-bytes", "video/mp4", media::VIDEO, None, "clip.mp4").expect("media");
        let m = d.media_of(1, media_id).expect("media data");
        assert_eq!(m.kind, media::VIDEO);
        assert_eq!(m.bytes, b"fake-mp4-bytes");
        assert!(m.poster.is_some());
        assert_eq!(d.objects(1).into_iter().find(|o| o.id == media_id).unwrap().kind, "video");
        assert!(d.deck().slides[1].shapes.iter().any(|sh| sh.media.as_ref().is_some_and(|m| m.bytes == b"fake-mp4-bytes")));
        d.set_builds(1, &[a], &[effects::FLY_IN]);
        let mut back = reopen(&mut d);
        assert!(back.media_of(1, media_id).is_some(), "media survives set_builds + save");
        assert_eq!(back.connector_of(1, conn).unwrap().start_id, Some(a));
        assert!(back.add_media(1, b"", "video/mp4", media::VIDEO, None, "").is_none());
        let audio = back.add_media(1, b"fake-mp3", "audio/mpeg", media::AUDIO, Some(&png()), "song.mp3").expect("audio");
        assert_eq!(back.media_of(1, audio).unwrap().kind, media::AUDIO);
        // Removing a shape frees its connector ends and drops its animations.
        back.remove_object(1, a);
        assert_eq!(back.connector_of(1, conn).unwrap().start_id, None);
        assert!(back.deck().slides[1].anims.iter().all(|an| an.key as i32 != a));
    }

    #[test]
    fn transitions_builds_anims_hidden_numbers() {
        let mut d = open("launch.pptx");
        d.set_transition_fx(0, &Transition { kind: TransitionKind::Morph, duration_ms: 1500, direction: Dir::Left, advance_after_ms: Some(3000) });
        let deck = d.deck();
        assert_eq!(deck.slides[0].transition, TransitionKind::Morph.id() as i32);
        let fx = deck.slides[0].fx.expect("transition fx");
        assert_eq!(fx.kind, TransitionKind::Morph);
        assert_eq!(fx.advance_after_ms, Some(3000));
        // Builds: shapes appear on click.
        assert!(d.add_slide(0, layout::BLANK as i32, &[]));
        assert!(d.add_shape(1, "rect", 0xFF4F_7CACu32 as i32));
        assert!(d.add_shape(1, "ellipse", 0xFFED_7D31u32 as i32));
        let objs = d.objects(1);
        d.set_builds(1, &[objs[0].id, objs[1].id], &[effects::APPEAR, effects::ZOOM]);
        let s = d.deck().slides.into_iter().nth(1).unwrap();
        let builds: Vec<(i32, i32)> = s.shapes.iter().filter(|sh| sh.key.is_some()).map(|sh| (sh.build, sh.effect)).collect();
        assert_eq!(builds, [(1, effects::APPEAR), (2, effects::ZOOM)]);
        assert_eq!(s.anims.len(), 2);
        // Full animations incl. emphasis and a motion path.
        let anims = vec![
            Anim::new(objs[0].id as u32, EffectClass::Entrance, effects::FADE as u16, Trigger::OnClick, 0, 0),
            Anim::new(objs[0].id as u32, EffectClass::Emphasis, 0, Trigger::WithPrevious, 100, 800),
            Anim::new(objs[1].id as u32, EffectClass::Motion, 0, Trigger::AfterPrevious, 0, 2000),
        ];
        d.set_anims(1, &anims);
        let s = reopen(&mut d).deck().slides.into_iter().nth(1).unwrap();
        assert_eq!(s.anims.len(), 3, "{:?}", s.anims);
        assert_eq!(s.anims[1].class, EffectClass::Emphasis);
        assert_eq!(s.anims[2].class, EffectClass::Motion);
        d.set_anims(1, &[]);
        assert!(d.deck().slides[1].anims.is_empty());
        // Hidden + slide numbers.
        d.set_hidden(1, true);
        assert!(d.deck().slides[1].hidden);
        assert!(!d.caps().has_slide_numbers);
        d.set_slide_numbers(true);
        assert!(d.caps().has_slide_numbers);
        let mut back = reopen(&mut d);
        assert!(back.deck().slides[1].hidden);
        assert!(back.caps().has_slide_numbers);
        back.set_slide_numbers(false);
        assert!(!back.caps().has_slide_numbers);
        back.set_hidden(1, false);
        assert!(!reopen(&mut back).deck().slides[1].hidden);
    }

    #[test]
    fn backgrounds_theme_and_slide_size() {
        let mut d = open("launch.pptx");
        let gradient = Fill::Linear { angle_deg: 90.0, stops: vec![(0.0, 0xFF20_3040), (1.0, 0xFF80_90A0)] };
        d.set_background_fill(0, Some(&gradient));
        let s = d.deck().slides.into_iter().next().unwrap();
        assert_eq!(s.bg, Some(0xFF20_3040u32 as i32));
        assert!(s.shapes.iter().any(|sh| sh.look.as_ref().is_some_and(|l| matches!(l.fill, Some(Fill::Linear { .. })))));
        assert!(d.set_background_picture(0, &png()));
        assert!(d.deck().slides[0].shapes.iter().any(|sh| sh.image.is_some() && sh.w == 1.0 && sh.h == 1.0));
        d.apply_background_to_all(0);
        let back = reopen(&mut d).deck();
        assert!(back.slides.iter().all(|s| s.shapes.iter().any(|sh| sh.image.is_some() && sh.w == 1.0)));
        // Theme read + apply.
        let mut d = open("launch.pptx");
        let theme = d.theme().expect("theme");
        let mut changed = theme.clone();
        changed.colors.accent[0] = 0xFF12_3456;
        changed.major_font = "Georgia".into();
        d.apply_theme(&changed);
        let back_theme = reopen(&mut d).theme().expect("theme after apply");
        assert_eq!(back_theme.colors.accent[0], 0xFF12_3456);
        assert_eq!(back_theme.major_font, "Georgia");
        // Shape style round trip.
        assert!(d.add_slide(0, layout::BLANK as i32, &[]));
        assert!(d.add_shape(1, "roundRect", 0xFF4F_7CACu32 as i32));
        let id = d.objects(1)[0].id;
        let style = ShapeStyle {
            fill: Some(Fill::Linear { angle_deg: 45.0, stops: vec![(0.0, 0xFFFF_0000), (1.0, 0xFF00_00FF)] }),
            line: Some(StyleLine { color: Some(0xFF00_0000), width_pt: 3.0, dash: Dash::Dash, head: 0, tail: 0 }),
            shadow: None,
            flip_h: true,
            flip_v: false,
        };
        d.set_shape_style(1, id, &style);
        let read_back = d.shape_style(1, id).expect("shape style");
        assert!(matches!(read_back.fill, Some(Fill::Linear { .. })));
        assert_eq!(read_back.line.as_ref().unwrap().dash, Dash::Dash);
        assert!(read_back.flip_h);
        assert!(d.deck().slides[1].shapes.iter().any(|sh| sh.look.is_some()));
        // Slide size: 16:9 -> 4:3 ensure-fit rescales and reopens at the new size.
        let mut d = open("launch.pptx");
        let (w0, h0) = (d.w_pt(), d.h_pt());
        d.set_slide_size(720.0, 540.0, 1);
        assert!((d.w_pt() - 720.0).abs() < 0.1 && (d.h_pt() - 540.0).abs() < 0.1);
        let back = reopen(&mut d).deck();
        assert!((back.w_pt - 720.0).abs() < 0.1 && (back.h_pt - 540.0).abs() < 0.1, "{}x{} (was {w0}x{h0})", back.w_pt, back.h_pt);
        assert!(!all_texts(&back).is_empty());
    }

    #[test]
    fn write_deck_reopens() {
        let mut title = SShape { x: 0.08, y: 0.3, w: 0.84, h: 0.2, center: true, key: Some(10), ..Default::default() };
        title.lines = vec![SLine { text: "Hello".into(), size_pt: 44.0, bold: true, color: Some(0xFF18_1816u32 as i32), ..Default::default() }];
        let mut body = SShape { x: 0.06, y: 0.33, w: 0.88, h: 0.6, key: Some(11), ..Default::default() };
        body.lines = vec![
            SLine { text: "First".into(), size_pt: 24.0, bullet: true, ..Default::default() },
            SLine { text: "2. Second".into(), size_pt: 24.0, prefix: "2. ".into(), ..Default::default() },
        ];
        let pic = SShape {
            x: 0.7,
            y: 0.05,
            w: 0.2,
            h: 0.2,
            image: Picture::of(media::placeholder_poster()),
            alt_text: Some("dot".into()),
            crop: Some(SCrop { left: 0.1, ..Default::default() }),
            key: Some(12),
            ..Default::default()
        };
        let conn = SShape {
            x: 0.1,
            y: 0.8,
            w: 0.5,
            h: 0.05,
            geom: "straightConnector1".into(),
            line: Some(0xFF40_4040u32 as i32),
            tail: 1,
            connector: Some(SConnector { start_id: Some(10), start_side: 2, end_id: Some(11), end_side: 0 }),
            key: Some(13),
            ..Default::default()
        };
        let media_shape = SShape {
            x: 0.8,
            y: 0.8,
            w: 0.15,
            h: 0.1,
            media: Some(SMedia { kind: media::AUDIO, mime: "audio/mpeg".into(), bytes: b"mp3".to_vec(), poster: None, name: "a.mp3".into() }),
            key: Some(14),
            ..Default::default()
        };
        let deck = Deck {
            slides: vec![
                SlideM { shapes: vec![title, body, pic, conn, media_shape], bg: Some(0xFFFF_F3E7u32 as i32), notes: "Note one\nNote two".into(), ..Default::default() },
                SlideM { shapes: vec![], hidden: true, ..Default::default() },
            ],
            w_pt: 960.0,
            h_pt: 540.0,
        };
        let bytes = write_deck(&deck);
        let back = read(&bytes).expect("written deck reads");
        assert_eq!(back.slides.len(), 2);
        assert!((back.w_pt - 960.0).abs() < 0.1);
        let texts = texts(&back.slides[0]);
        assert!(texts.iter().any(|t| t == "Hello"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "First"), "{texts:?}");
        assert_eq!(back.slides[0].bg, Some(0xFFFF_F3E7u32 as i32));
        assert_eq!(back.slides[0].notes, "Note one\nNote two");
        assert!(back.slides[1].hidden);
        assert!(back.slides[0].shapes.iter().any(|sh| sh.image.is_some()));
        assert!(back.slides[0].shapes.iter().any(|sh| sh.media.as_ref().is_some_and(|m| m.kind == media::AUDIO)));
        let conn_back = back.slides[0].shapes.iter().find(|sh| sh.connector.is_some()).expect("connector back");
        assert!(conn_back.connector.unwrap().start_id.is_some());
        // And it opens as an editor.
        let mut doc = PptxDoc::from_bytes(&bytes).unwrap();
        assert_eq!(doc.objects(0).len(), 5);
        assert!(doc.add_text_box(0, "More"));
        assert!(all_texts(&reopen(&mut doc).deck()).iter().any(|t| t == "More"));
    }

    #[test]
    fn errors_and_caps() {
        assert!(read(b"not a zip").is_err());
        assert!(PptxDoc::from_bytes(b"PK\x03\x04 garbage").is_err());
        let empty = PptxDoc::new(Vec::new());
        assert_eq!(empty.version(), 0);
        let caps = open("launch.pptx").caps();
        assert!(caps.supports_objects && caps.edits_all_objects && caps.supports_tables && caps.supports_charts);
        assert!(caps.supports_media && caps.supports_connectors && caps.supports_chart_edit && caps.supports_layout_change);
        assert!(caps.supports_styles && caps.supports_groups && caps.supports_flip && caps.supports_links);
    }

    #[test]
    fn libreoffice_opens_written_files() {
        // Validation only: skipped when soffice is absent.
        let Ok(soffice) = std::process::Command::new("which").arg("soffice").output() else { return };
        if !soffice.status.success() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pptx-rs-lo-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut d = open("launch.pptx");
        assert!(d.add_slide(0, layout::CONTENT as i32, &["Agenda".into(), String::new(), "Plan".into()]));
        let _ = d.add_table(1, 2, 2);
        let _ = d.add_chart(1, 0, &["A".into()], &[("S".into(), vec![1.0])], "T");
        std::fs::write(dir.join("edited.pptx"), d.write()).unwrap();
        std::fs::write(dir.join("written.pptx"), write_deck(&d.deck())).unwrap();
        for name in ["edited.pptx", "written.pptx"] {
            let out = std::process::Command::new("soffice")
                .arg(format!("-env:UserInstallation=file://{}", dir.join("profile").display()))
                .args(["--headless", "--convert-to", "pdf", "--outdir"])
                .arg(&dir)
                .arg(dir.join(name))
                .output()
                .expect("run soffice");
            assert!(out.status.success(), "soffice {name}: {}", String::from_utf8_lossy(&out.stderr));
            assert!(dir.join(name.replace(".pptx", ".pdf")).exists(), "pdf for {name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
