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
use super::model::{clean_crop, sanitize, sanitize_objects, MAX_GROUP_DEPTH, 
    connectors, effects, media, read_entries, set_entry, write_entries, Caps, Deck, DeckEditor,
    Entries, ImageInput, LineFmt, ObjClip, OwnLayout, ParaEdit, Picture, SChart, SConnector, SCrop, SLine, SMedia, SObject, SRun, SShape, SlideM,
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
    /// The row and the column of a table cell, for the text of a table.
    cell: Option<(usize, usize)>,
    /// Index among the shape's `a:p` paragraphs.
    para: usize,
}

#[derive(Clone, Default)]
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

    /// Forgets the oldest references when an editor reads its slides again and again: the ones in use are the newest.
    fn trim(&mut self) {
        const KEEP: i64 = 200_000;
        if self.map.len() as i64 > 2 * KEEP {
            let from = self.next - KEEP;
            self.map.retain(|k, _| *k > from);
        }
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
    /// The fonts of headings and of text.
    fonts: [Option<String>; 2],
    /// a:fmtScheme: the fills, lines and effects that shape styles name.
    fmt: Option<std::sync::Arc<Node>>,
    /// The theme's part.
    part: Option<String>,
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
/// A colour element (srgbClr, schemeClr, sysClr, prstClr) with its lumMod / lumOff / tint / shade
/// modifiers applied.
fn color_el(e: &Node, th: &ThemeInfo, ph: Option<i32>) -> Option<i32> {
    let mut c = match e.name.as_str() {
        "a:srgbClr" => e.attr("val").and_then(hex_color),
        "a:sysClr" => hex_color(e.attr("lastClr").unwrap_or(if e.attr("val") == Some("window") { "FFFFFF" } else { "000000" })),
        "a:prstClr" => e.attr("val").and_then(theme::named).map(|c| c as i32),
        "a:scrgbClr" | "a:hslClr" => style::color_of(&Node { children: Vec::new(), ..e.clone() }, &th.color_scheme()).map(|c| c as i32),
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
        if matches!(m.name.as_str(), "a:comp" | "a:inv" | "a:gray") {
            c = theme::change(c as u32, after_last(&m.name, ':'), None) as i32;
            continue;
        }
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
            // PowerPoint mixes with white and with black in linear light, not in the numbers of the colour.
            "a:tint" => theme::adjust(c as u32, None, None, Some((v * 100_000.0) as i32), None, None) as i32,
            "a:shade" => theme::adjust(c as u32, None, None, None, Some((v * 100_000.0) as i32), None) as i32,
            "a:satMod" => {
                let (h, s, l) = hsl_from_color(c);
                hsl_to_color(h, (s * v).clamp(0.0, 1.0), l)
            }
            // The colours of a slide are opaque here; the look of a shape has its transparency.
            "a:alpha" | "a:alphaMod" | "a:alphaOff" => c,
            n => theme::change(c as u32, after_last(n, ':'), Some((v * 100_000.0).round() as i32)) as i32,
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
    let (ew, eh) = size_of(sp_pr);
    custom_geom(cg, ew, eh).unwrap_or_else(|| "rect".into())
}

/// The size of a shape in EMU, as its a:xfrm gives it.
fn size_of(sp_pr: &Node) -> (f32, f32) {
    let ext = sp_pr.child("a:xfrm").and_then(|x| x.child("a:ext"));
    (ext.and_then(|e| attr_f(e, "cx")).unwrap_or(0.0), ext.and_then(|e| attr_f(e, "cy")).unwrap_or(0.0))
}

/// The place for the text in a shape with its own outline; None: the whole shape.
fn text_box_of(sp_pr: Option<&Node>) -> Option<[f32; 4]> {
    let p = sp_pr?;
    let cg = p.child("a:custGeom")?;
    let (w, h) = size_of(p);
    guides::Guides::of(cg, w, h).text_box(cg)
}

/// A custom geometry's paths as a [`geom::CUSTOM`] name; `ew` x `eh` is the shape's size in EMU (the paths' own size when they
/// give none). A value can be a number or a guide; None (a box) when one has no value.
fn custom_geom(cg: &Node, ew: f32, eh: f32) -> Option<String> {
    use super::geom::{PathCmd, SubPath};
    let guides = guides::Guides::of(cg, ew, eh);
    let val = |s: Option<&str>| -> Option<f32> { guides.value(s?).map(|v| v as f32) };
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
            let shade = match path.attr("fill") { Some("darken" | "darkenLess") => -1, Some("lighten" | "lightenLess") => 1, _ => 0 };
            parts.push(SubPath { cmds, fill, stroke, shade });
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
    clean_crop((!crop.is_empty()).then_some(crop))
}
/// How a picture is cropped: a:srcRect in 100000ths of the whole picture.
fn crop_of_node(n: &Node) -> Option<SCrop> {
    let r = n.child("p:blipFill")?.child("a:srcRect")?;
    let v = |k: &str| attr_f(r, k).unwrap_or(0.0) / 100000.0;
    let crop = SCrop { left: v("l"), top: v("t"), right: v("r"), bottom: v("b") };
    clean_crop((!crop.is_empty()).then_some(crop))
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

/// The chart of a chart part (c:chartSpace), with the values that the file saved with it.
pub fn chart_of_part(xml: &[u8]) -> Option<SChart> {
    chart_of_node(&crate::xml::parse(xml).ok()?)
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
    Some(SChart { kind, categories: cats, series, title, look: None })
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


// ------------------------------------------------------------------ the in-place editor

#[derive(Clone)]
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
    exact: bool,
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
            exact: false,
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
            exact: false,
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
        let (slide, r) = self.with_body(ref_id, |body, para| body.children.iter_mut().filter(|c| c.name == "a:p").nth(para).map(f))?;
        Some((slide, r?))
    }

    /// The same for the text of the whole shape (p:txBody) and the number of the paragraph.
    fn with_body<R>(&mut self, ref_id: i64, f: impl FnOnce(&mut Node, usize) -> R) -> Option<(usize, R)> {
        let loc = self.refs.map.get(&ref_id)?.clone();
        let slide = self.slides.iter().position(|s| s.key == loc.slide_key)?;
        // Find the shape (p:sp, p:cxnSp or p:graphicFrame with that id, the occ-th) as a child-index path from the root.
        fn find_path(n: &Node, id: Option<i32>, occ: usize, path: &mut Vec<usize>, seen: &mut usize) -> bool {
            for (i, c) in n.children.iter().enumerate() {
                if holds_words(c)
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
        let body = match loc.cell {
            Some((r, c)) => cell_mut(first_all_mut(node, "a:tbl")?, r, c)?.child_mut("a:txBody")?,
            None => node.child_mut("p:txBody")?,
        };
        Some((slide, f(body, loc.para)))
    }
}

/// A shape whose paragraphs have references.
fn holds_words(n: &Node) -> bool {
    matches!(n.name.as_str(), "p:sp" | "p:cxnSp" | "p:graphicFrame")
}
fn cell_mut(tbl: &mut Node, r: usize, c: usize) -> Option<&mut Node> {
    let tr = tbl.children.iter_mut().filter(|n| n.name == "a:tr").nth(r)?;
    tr.children.iter_mut().filter(|n| n.name == "a:tc").nth(c)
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
        self.deck_impl()
    }

    fn set_text(&mut self, ref_id: i64, text: &str) {
        self.set_text_impl(ref_id, text)
    }

    fn set_exact(&mut self, on: bool) {
        self.exact = on;
    }

    fn slide(&mut self, i: i32) -> Option<SlideM> {
        self.read_slides(Some(usize::try_from(i).ok()?)).slides.into_iter().next()
    }

    fn set_paras(&mut self, ref_id: i64, paras: &[ParaEdit]) -> bool {
        self.set_paras_impl(ref_id, paras)
    }

    fn format_text(&mut self, ref_id: i64, from: usize, to: usize, f: &LineFmt) {
        self.format_text_impl(ref_id, from, to, f)
    }

    fn ensure_text(&mut self, slide: i32, id: i32) -> bool {
        self.ensure_text_impl(slide, id)
    }

    fn open_cell(&mut self, slide: i32, id: i32, row: usize, col: usize) -> bool {
        self.open_cell_impl(slide as usize, id, row, col)
    }

    fn fit_rows(&mut self, slide: i32, id: i32, heights: &[f32]) -> bool {
        self.fit_rows_impl(slide as usize, id, heights)
    }

    fn take_place(&mut self, slide: i32, id: i32, new: i32) -> Option<i32> {
        self.take_place_impl(slide, id, new).then_some(id)
    }

    fn size(&self) -> (f32, f32) {
        (self.w_pt(), self.h_pt())
    }

    fn own_layouts(&mut self) -> Vec<OwnLayout> {
        self.own_layouts_impl()
    }

    fn add_slide_of(&mut self, after: i32, part: &str) -> bool {
        self.add_slide_of_impl(after, part)
    }

    fn layout_for_next(&mut self, after: i32) -> Option<String> {
        self.layout_for_next_impl(after)
    }

    fn set_layout_of(&mut self, slide: i32, part: &str) -> bool {
        self.set_layout_of_impl(slide, part)
    }

    fn copy_object(&mut self, slide: i32, id: i32) -> Option<ObjClip> {
        self.copy_object_impl(slide, id)
    }

    fn paste_object(&mut self, slide: i32, clip: &ObjClip) -> Option<i32> {
        self.paste_object_impl(slide, clip)
    }

    fn parts(&mut self) -> &mut Entries {
        &mut self.entries
    }

    fn copy(&self) -> Box<dyn DeckEditor + Send> {
        Box::new(PptxDoc {
            entries: self.entries.clone(),
            pres: self.pres.clone(),
            pres_rels: self.pres_rels.clone(),
            slides: self.slides.clone(),
            dirty: self.dirty.clone(),
            // Read again when they are needed.
            imgs: HashMap::new(),
            refs: self.refs.clone(),
            ..*self
        })
    }

    fn move_slide(&mut self, i: i32, to: i32) {
        self.move_slide_impl(i, to)
    }

    fn delete(&mut self, i: i32) {
        self.delete_impl(i)
    }

    fn duplicate(&mut self, i: i32) {
        self.duplicate_impl(i)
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
        self.objects_impl(slide)
    }

    fn add_picture(&mut self, slide: i32, img: &ImageInput) -> bool {
        self.add_picture_impl(slide, img)
    }

    fn add_shape(&mut self, slide: i32, kind: &str, color: i32) -> bool {
        self.add_shape_impl(slide, kind, color)
    }

    fn add_line(&mut self, slide: i32, kind: &str, color: i32, head: i32, tail: i32) -> Option<i32> {
        self.add_line_impl(slide, kind, color, head, tail)
    }

    fn set_line_ends(&mut self, slide: i32, id: i32, head: i32, tail: i32) {
        self.set_line_ends_impl(slide, id, head, tail)
    }

    fn flip_object(&mut self, slide: i32, id: i32, horizontal: bool) {
        self.flip_object_impl(slide, id, horizontal)
    }

    fn order_objects(&mut self, slide: i32, ids: &[i32], how: i32) {
        self.order_objects_impl(slide, ids, how)
    }

    fn group_objects(&mut self, slide: i32, ids: &[i32]) -> Option<i32> {
        self.group_objects_impl(slide, ids)
    }

    fn ungroup_object(&mut self, slide: i32, id: i32) -> Vec<i32> {
        self.ungroup_object_impl(slide, id)
    }

    fn set_hidden(&mut self, slide: i32, hidden: bool) {
        self.set_hidden_impl(slide, hidden)
    }

    fn set_slide_numbers(&mut self, on: bool) {
        self.set_slide_numbers_impl(on)
    }

    fn add_table(&mut self, slide: i32, rows: i32, cols: i32) -> Option<i32> {
        self.add_table_impl(slide, rows, cols)
    }

    fn table_cells(&mut self, slide: i32, id: i32) -> Option<Vec<Vec<String>>> {
        self.table_cells_impl(slide, id)
    }

    fn set_table(&mut self, slide: i32, id: i32, cells: &[Vec<String>]) -> bool {
        self.set_table_impl(slide, id, cells)
    }

    fn table_has_merged_cells(&mut self, slide: i32, id: i32) -> bool {
        self.table_has_merged_cells_impl(slide, id)
    }
    fn link_of(&mut self, slide: i32, id: i32) -> Option<String> {
        self.link_of_impl(slide, id)
    }

    fn set_link(&mut self, slide: i32, id: i32, url: Option<&str>) {
        self.set_link_impl(slide, id, url)
    }

    fn add_chart(
        &mut self,
        slide: i32,
        kind: i32,
        categories: &[String],
        series: &[(String, Vec<f64>)],
        title: &str,
    ) -> Option<i32> {
        self.add_chart_impl(slide, kind, categories, series, title)
    }

    fn update_object(&mut self, slide: i32, id: i32, x: f32, y: f32, w: f32, h: f32, color: Option<i32>) {
        self.update_object_impl(slide, id, x, y, w, h, color)
    }

    fn remove_object(&mut self, slide: i32, id: i32) {
        self.remove_object_impl(slide, id)
    }

    fn set_fill(&mut self, slide: i32, id: i32, color: Option<i32>) {
        self.set_fill_impl(slide, id, color)
    }

    fn set_outline(&mut self, slide: i32, id: i32, color: Option<i32>, width_pt: f32) {
        self.set_outline_impl(slide, id, color, width_pt)
    }

    fn set_rotation(&mut self, slide: i32, id: i32, degrees: f32) {
        self.set_rotation_impl(slide, id, degrees)
    }

    fn duplicate_object(&mut self, slide: i32, id: i32) -> Option<i32> {
        self.duplicate_object_impl(slide, id)
    }

    fn reorder_object(&mut self, slide: i32, id: i32, forward: bool) {
        self.reorder_object_impl(slide, id, forward)
    }
    fn add_slide(&mut self, after: i32, layout_id: i32, texts: &[String]) -> bool {
        self.add_slide_impl(after, layout_id, texts)
    }

    fn add_text_box(&mut self, slide: i32, text: &str) -> bool {
        self.add_text_box_impl(slide, text)
    }

    fn format_line(&mut self, ref_id: i64, f: &LineFmt) {
        self.format_line_impl(ref_id, f)
    }

    fn set_background(&mut self, slide: i32, color: Option<i32>) {
        self.set_background_impl(slide, color)
    }

    fn set_notes(&mut self, slide: i32, text: &str) {
        self.set_notes_impl(slide, text)
    }

    fn slide_count(&self) -> usize {
        self.slides.len()
    }

    fn comments(&self, slide: i32) -> Vec<crate::slides::comments::SlideComment> {
        self.comments_impl(slide)
    }

    fn put_comment(&mut self, slide: i32, c: &crate::slides::comments::SlideComment) -> Option<String> {
        self.put_comment_impl(slide, c)
    }

    fn remove_comment(&mut self, slide: i32, id: &str) -> bool {
        self.remove_comment_impl(slide, id)
    }

    fn comment_states(&self, slide: i32) -> bool {
        self.comment_states_impl(slide)
    }

    fn set_transition(&mut self, slide: i32, kind: i32) {
        self.set_transition_impl(slide, kind)
    }

    fn set_builds(&mut self, slide: i32, keys: &[i32], effects: &[i32]) {
        self.set_builds_impl(slide, keys, effects)
    }

    fn set_anims(&mut self, slide: i32, anims: &[Anim]) {
        self.set_anims_impl(slide, anims)
    }

    fn set_transition_fx(&mut self, slide: i32, t: &Transition) {
        self.set_transition_fx_impl(slide, t)
    }
    fn shape_style(&mut self, slide: i32, id: i32) -> Option<ShapeStyle> {
        self.shape_style_impl(slide, id)
    }

    fn set_shape_style(&mut self, slide: i32, id: i32, style: &ShapeStyle) {
        self.set_shape_style_impl(slide, id, style)
    }

    fn set_background_fill(&mut self, slide: i32, fill: Option<&Fill>) {
        self.set_background_fill_impl(slide, fill)
    }

    fn set_background_picture(&mut self, slide: i32, img: &ImageInput) -> bool {
        self.set_background_picture_impl(slide, img)
    }

    fn apply_background_to_all(&mut self, from: i32) {
        self.apply_background_to_all_impl(from)
    }

    fn theme(&mut self) -> Option<Theme> {
        self.theme_impl()
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.apply_theme_impl(theme)
    }

    fn set_slide_size(&mut self, w_pt: f32, h_pt: f32, fit: i32) {
        self.set_slide_size_impl(w_pt, h_pt, fit)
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
        self.add_media_impl(slide, bytes, mime, kind, poster, name)
    }

    fn media_of(&mut self, slide: i32, id: i32) -> Option<SMedia> {
        self.media_of_impl(slide, id)
    }

    fn alt_text_of(&mut self, slide: i32, id: i32) -> Option<String> {
        self.alt_text_of_impl(slide, id)
    }

    fn set_alt_text(&mut self, slide: i32, id: i32, text: Option<&str>) {
        self.set_alt_text_impl(slide, id, text)
    }

    fn crop_of(&mut self, slide: i32, id: i32) -> Option<SCrop> {
        self.crop_of_impl(slide, id)
    }

    fn set_crop(&mut self, slide: i32, id: i32, crop: Option<SCrop>) -> bool {
        self.set_crop_impl(slide, id, crop)
    }

    fn replace_picture(&mut self, slide: i32, id: i32, img: &ImageInput) -> bool {
        self.replace_picture_impl(slide, id, img)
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
        self.connect_shapes_impl(slide, start_id, end_id, start_side, end_side, color, kind)
    }

    fn connector_of(&mut self, slide: i32, id: i32) -> Option<SConnector> {
        self.connector_of_impl(slide, id)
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
        self.set_connector_ends_impl(slide, id, start_id, start_side, end_id, end_side)
    }

    fn chart_of(&mut self, slide: i32, id: i32) -> Option<SChart> {
        self.chart_of_impl(slide, id)
    }

    fn update_chart(
        &mut self,
        slide: i32,
        id: i32,
        categories: &[String],
        series: &[(String, Vec<f64>)],
        title: &str,
    ) -> bool {
        self.update_chart_impl(slide, id, categories, series, title)
    }

    fn change_layout(&mut self, slide: i32, layout_id: i32) -> bool {
        self.change_layout_impl(slide, layout_id)
    }

    fn merge_table_cells(&mut self, slide: i32, id: i32, r1: i32, c1: i32, r2: i32, c2: i32) -> bool {
        self.merge_table_cells_impl(slide, id, r1, c1, r2, c2)
    }

    fn split_table_cell(&mut self, slide: i32, id: i32, row: i32, col: i32) -> bool {
        self.split_table_cell_impl(slide, id, row, col)
    }

    fn table_style_of(&mut self, slide: i32, id: i32) -> Option<String> {
        self.table_style_of_impl(slide, id)
    }

    fn set_table_style(&mut self, slide: i32, id: i32, style: &str) -> bool {
        self.set_table_style_impl(slide, id, style)
    }
}

mod art;
mod guides;
mod clip;
mod comments;
mod edit_layouts;
mod edit_objects;
mod edit_slides;
mod edit_tables;
mod edit_util;
mod look;
mod read;
mod table;
mod text;
mod write;
#[cfg(test)]
mod tests;

use edit_util::*;
use look::*;
use read::*;
pub use write::write_deck;
pub(crate) use read::drawing_shapes;
#[allow(unused_imports)]
use write::*;
