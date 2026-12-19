//! DOCX reader/writer: a port of the Kotlin `Docx` codec (`DocxPart2.kt`, read/write only) and `DocxLooks`
//! (`DocLook.kt`), onto the Rust document model in `super`.
//!
//! Parity notes where the Rust model differs from the Kotlin one:
//! - Pictures are kept as the file holds them. A picture whose header Rust cannot read (EMF, TIFF, damaged)
//!   is kept with empty `ext` and zero size for the platform to re-encode; when it is the only content of
//!   its paragraph a `stand_in` empty paragraph precedes it, which the caller keeps only when none of the
//!   pictures after it can be shown (the outcome the Kotlin reader produced by dropping the picture and
//!   keeping the empty paragraph). Several pictures in one paragraph each become a picture paragraph
//!   (Kotlin kept only the first).
//! - Table rows are grid-indexed: a cell covered by a merge holds "" at its grid position, so spans,
//!   shading, text direction and rich cells all key by grid (row, column). (The Kotlin reader indexed
//!   cells by their `w:tc` position while keying spans by grid column, which lost the text after a
//!   horizontally merged cell on save.)
//! - Custom styles round-trip: a `VofficeCustom_<id>` style in the file reads back as the model's
//!   `VofficeCustom:<name>` (from the style's `w:name`), and a standard-prefixed own style the writer
//!   made (`Heading1_P2`) reads back as `P2`, so write -> read is stable.
//! - Equations (`m:oMath`) read as plain text (fractions as `a/b`, scripts with `^`/`_`, roots with `√`);
//!   checkbox content controls read as ☐/☑. The Kotlin reader dropped equation text; checkbox glyphs it
//!   kept only as the literal run text Word writes.

use super::{lists, notes, rich_text, runs, Bookmark, Comment, Doc, DocError, Image, Look, Looks, PStyle, PageSetup, Para, Run, SectionProps, Table, TextBox, Edge, HfArt, DocFont};
use crate::xml::{self, esc, Node};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};

const TEXT_WIDTH_EMU: f32 = 5_731_510.0; // A4 with 1" margins
const CUSTOM_PREFIX: &str = "VofficeCustom:";
const CAPTION_ID: &str = "Caption";

fn on(n: Option<&Node>) -> bool {
    match n {
        None => false,
        Some(n) => match n.attr("w:val") {
            None => true,
            Some(v) => v != "0" && v != "false" && v != "none",
        },
    }
}

fn on_opt(n: Option<&Node>) -> Option<bool> {
    n.map(|n| match n.attr("w:val") {
        None => true,
        Some(v) => v != "0" && v != "false" && v != "none",
    })
}

fn f32_of(s: Option<&str>) -> Option<f32> {
    s.and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite())
}

fn i32_of(s: Option<&str>) -> Option<i32> {
    s.and_then(|v| v.parse::<i32>().ok())
}

/// A 6-digit hex colour as ARGB, or 0.
fn hex_color(s: &str) -> i32 {
    if s.len() == 6 && s != "auto" {
        i64::from_str_radix(s, 16).map(|v| (0xFF00_0000i64 | v) as i32).unwrap_or(0)
    } else {
        0
    }
}

fn hex(c: i32) -> String {
    format!("{:06X}", c & 0xFF_FFFF)
}

/// Kotlin `String.trim()` (Unicode whitespace plus U+001C..U+001F).
fn trim(s: &str) -> &str {
    super::kt::trim(s)
}

fn round(v: f32) -> i32 {
    super::kt::round(v)
}

// ------------------------------------------------------------------ looks (DocxLooks)

struct DocxLooks {
    major: String,
    minor: String,
    para_styles: Vec<(String, Node)>,
    char_styles: Vec<(String, Node)>,
    default_id: Option<String>,
    base: Look,
    page: PageSetup,
}

impl DocxLooks {
    fn new(z: &HashMap<String, Vec<u8>>, document: &Node) -> DocxLooks {
        let styles = z.get("word/styles.xml").and_then(|b| parse_part(b).ok());
        let theme = z.get("word/theme/theme1.xml").and_then(|b| parse_part(b).ok());
        let theme_font = |tag: &str, dflt: &str| -> String {
            theme
                .as_ref()
                .and_then(|t| t.all(tag).into_iter().next())
                .and_then(|n| n.child("a:latin"))
                .and_then(|n| n.attr("typeface"))
                .filter(|s| !trim(s).is_empty())
                .unwrap_or(dflt)
                .to_string()
        };
        let major = theme_font("a:majorFont", "Calibri Light");
        let minor = theme_font("a:minorFont", "Calibri");
        let mut para_styles: Vec<(String, Node)> = Vec::new();
        let mut char_styles: Vec<(String, Node)> = Vec::new();
        if let Some(s) = &styles {
            for st in s.kids("w:style") {
                let id = st.attr("w:styleId").unwrap_or("").to_string();
                let list = match st.attr("w:type") {
                    Some("paragraph") => &mut para_styles,
                    Some("character") => &mut char_styles,
                    _ => continue,
                };
                if let Some(e) = list.iter_mut().find(|(k, _)| *k == id) {
                    e.1 = st.clone();
                } else {
                    list.push((id, st.clone()));
                }
            }
        }
        let default_id = para_styles
            .iter()
            .find(|(_, n)| matches!(n.attr("w:default"), Some("1") | Some("true")))
            .map(|(id, _)| id.clone())
            .or_else(|| para_styles.iter().find(|(id, _)| id == "Normal").map(|(id, _)| id.clone()));
        let mut looks = DocxLooks { major, minor, para_styles, char_styles, default_id, base: Look::default(), page: PageSetup::default() };
        // Document defaults over Word's built-in defaults (10 pt minor font, no spacing).
        let mut base = Look { font: looks.minor.clone(), size_pt: 10.0, after: 0.0, line: 1.0, ..Look::default() };
        if let Some(d) = styles.as_ref().and_then(|s| s.child("w:docDefaults")) {
            base = looks.apply_run(base, d.child("w:rPrDefault").and_then(|n| n.child("w:rPr")));
            base = looks.apply_para(base, d.child("w:pPrDefault").and_then(|n| n.child("w:pPr")));
        }
        looks.base = base;
        looks.page = page_of(document);
        looks
    }

    fn para_style(&self, id: &str) -> Option<&Node> {
        self.para_styles.iter().find(|(k, _)| k == id).map(|(_, n)| n)
    }

    fn char_style(&self, id: &str) -> Option<&Node> {
        self.char_styles.iter().find(|(k, _)| k == id).map(|(_, n)| n)
    }

    fn font(&self, r_fonts: Option<&Node>) -> Option<String> {
        let r = r_fonts?;
        if let Some(v) = r.attr("w:ascii") {
            return Some(v.to_string());
        }
        if let Some(v) = r.attr("w:hAnsi") {
            return Some(v.to_string());
        }
        let t = r.attr("w:asciiTheme").or_else(|| r.attr("w:hAnsiTheme"))?;
        Some(if t.starts_with("major") { self.major.clone() } else { self.minor.clone() })
    }

    fn color(&self, n: Option<&Node>) -> Option<i32> {
        let v = n?.attr("w:val")?;
        if v != "auto" && v.len() == 6 {
            i64::from_str_radix(v, 16).ok().map(|x| (0xFF00_0000i64 | x) as i32)
        } else {
            None
        }
    }

    fn apply_run(&self, mut l: Look, r: Option<&Node>) -> Look {
        let Some(r) = r else { return l };
        if let Some(f) = self.font(r.child("w:rFonts")) {
            l.font = f;
        }
        if let Some(v) = f32_of(r.child("w:sz").and_then(|n| n.attr("w:val"))) {
            l.size_pt = v / 2.0;
        }
        if let Some(c) = r.child("w:color") {
            l.color = self.color(Some(c)).unwrap_or(0);
        }
        if let Some(b) = on_opt(r.child("w:b")) {
            l.bold = b;
        }
        if let Some(i) = on_opt(r.child("w:i")) {
            l.italic = i;
        }
        l
    }

    fn apply_para(&self, mut l: Look, p: Option<&Node>) -> Look {
        let Some(p) = p else { return l };
        if let Some(sp) = p.child("w:spacing") {
            if let Some(v) = f32_of(sp.attr("w:before")) {
                l.before = v / 20.0;
            }
            if let Some(v) = f32_of(sp.attr("w:after")) {
                l.after = v / 20.0;
            }
            if let Some(line) = f32_of(sp.attr("w:line")) {
                l.line = match sp.attr("w:lineRule") {
                    Some("exact") | Some("atLeast") => ((line / 20.0) / (l.size_pt * 1.17)).clamp(0.8, 3.0),
                    _ => (line / 240.0).clamp(0.8, 3.0),
                };
            }
        }
        if let Some(v) = p.child("w:jc").and_then(|n| n.attr("w:val")) {
            l.align = jc(v);
        }
        if let Some(b) = p.child("w:pBdr").and_then(|n| n.child("w:bottom")) {
            if !matches!(b.attr("w:val"), Some("nil") | Some("none")) {
                l.rule_below = b.attr("w:color").filter(|c| c.len() == 6).map(hex_color).filter(|&c| c != 0).unwrap_or(0xFF00_0000u32 as i32);
            }
        }
        if p.child("w:contextualSpacing").is_some() {
            l.contextual = on_opt(p.child("w:contextualSpacing")) == Some(true);
        }
        l
    }

    /// The look of a paragraph style, following basedOn to the root.
    fn look(&self, id: Option<&str>) -> Look {
        let key = match id.or(self.default_id.as_deref()) {
            Some(k) => k.to_string(),
            None => return self.base.clone(),
        };
        let mut chain: Vec<&Node> = Vec::new();
        let mut cur = self.para_style(&key);
        let mut guard = 0;
        while let Some(st) = cur {
            if guard >= 20 {
                break;
            }
            guard += 1;
            chain.insert(0, st);
            cur = st.child("w:basedOn").and_then(|n| n.attr("w:val")).and_then(|b| self.para_style(b));
        }
        if chain.is_empty() && Some(key.as_str()) != self.default_id.as_deref() {
            return self.look(self.default_id.as_deref());
        }
        let mut l = self.base.clone();
        for st in chain {
            // Run properties first: an exact line height is turned into a multiple of the style's own font size.
            l = self.apply_run(l, st.child("w:rPr"));
            l = self.apply_para(l, st.child("w:pPr"));
        }
        l
    }

    /// Effective run formatting from a character style chain and direct w:rPr.
    fn char_look(&self, style_id: Option<&str>, direct: Option<&Node>) -> RunFmt {
        let mut chain: Vec<&Node> = Vec::new();
        let mut cur = style_id.and_then(|id| self.char_style(id));
        let mut guard = 0;
        while let Some(st) = cur {
            if guard >= 10 {
                break;
            }
            guard += 1;
            chain.insert(0, st);
            cur = st.child("w:basedOn").and_then(|n| n.attr("w:val")).and_then(|b| self.char_style(b));
        }
        let mut fmt = RunFmt::default();
        let rprs: Vec<Option<&Node>> = chain.iter().map(|st| st.child("w:rPr")).chain(std::iter::once(direct)).collect();
        for r in rprs.into_iter().flatten() {
            if let Some(b) = on_opt(r.child("w:b")) {
                fmt.bold = Some(b);
            }
            if let Some(i) = on_opt(r.child("w:i")) {
                fmt.italic = Some(i);
            }
            if let Some(v) = f32_of(r.child("w:sz").and_then(|n| n.attr("w:val"))) {
                fmt.size = Some(v / 2.0);
            }
            if let Some(c) = self.color(r.child("w:color")) {
                fmt.color = Some(c);
            }
            if let Some(f) = self.font(r.child("w:rFonts")) {
                fmt.font = Some(f);
            }
        }
        fmt
    }

    /// The file's style id for an app style, by the conventional ids and names Word and LibreOffice use.
    fn id_for(&self, s: PStyle) -> Option<String> {
        let find = |names: &[&str]| -> Option<String> {
            self.para_styles
                .iter()
                .find(|(id, n)| {
                    let name = n.child("w:name").and_then(|x| x.attr("w:val")).unwrap_or("");
                    names.iter().any(|w| w.eq_ignore_ascii_case(id) || w.eq_ignore_ascii_case(name))
                })
                .map(|(id, _)| id.clone())
        };
        match s {
            PStyle::Body => self.default_id.clone(),
            PStyle::Title => find(&["Title"]),
            PStyle::H1 => find(&["Heading1", "heading 1"]),
            PStyle::H2 => find(&["Heading2", "heading 2"]),
            PStyle::H3 => find(&["Heading3", "heading 3"]),
            PStyle::Quote => find(&["Quote"]),
            PStyle::Subtitle => find(&["Subtitle"]),
            PStyle::H4 => find(&["Heading4", "heading 4"]),
            PStyle::H5 => find(&["Heading5", "heading 5"]),
            PStyle::H6 => find(&["Heading6", "heading 6"]),
            PStyle::Code => find(&["HTMLPreformatted", "HTML Preformatted", "SourceCode", "Source Code", "Code"]),
            PStyle::Bullet => find(&["ListBullet", "List Bullet", "ListParagraph", "List Paragraph"]),
            PStyle::Number => find(&["ListNumber", "List Number", "ListParagraph", "List Paragraph"]),
        }
    }

    /// A file style id as the model keeps it: custom styles under `VofficeCustom:<name>`, and an own style
    /// the writer prefixed with its standard id (`Heading1_P2`) back to the own id (`P2`).
    fn remap_id(&self, id: &str) -> String {
        if let Some(rest) = id.strip_prefix("VofficeCustom_") {
            let name = self
                .para_style(id)
                .and_then(|n| n.child("w:name"))
                .and_then(|n| n.attr("w:val"))
                .filter(|s| !trim(s).is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| rest.replace('_', " "));
            return format!("{CUSTOM_PREFIX}{name}");
        }
        for std in ["Heading1", "Heading2", "Heading3", "Heading4", "Heading5", "Heading6", "Title", "Subtitle", "Quote", "HTMLPreformatted", "ListParagraph"] {
            if let Some(rest) = id.strip_prefix(std).and_then(|r| r.strip_prefix('_')) {
                if !rest.is_empty() {
                    return rest.to_string();
                }
            }
        }
        id.to_string()
    }

    fn looks(&self) -> Looks {
        let defaults = Looks::default_looks();
        let mut by_id: Vec<(String, Look)> = Vec::new();
        for (id, _) in &self.para_styles {
            let key = self.remap_id(id);
            if !by_id.iter().any(|(k, _)| *k == key) {
                by_id.push((key, self.look(Some(id))));
            }
        }
        let by_style = PStyle::ALL
            .iter()
            .map(|&s| {
                let look = match self.id_for(s) {
                    Some(id) if self.para_style(&id).is_some() => self.look(Some(&id)),
                    _ => {
                        if s == PStyle::Body {
                            self.look(None)
                        } else {
                            defaults.style(s).cloned().unwrap_or_default()
                        }
                    }
                };
                (s, look)
            })
            .collect();
        Looks { by_style, by_id, page: self.page.clone(), bullets: Vec::new() }
    }
}

#[derive(Default)]
struct RunFmt {
    bold: Option<bool>,
    italic: Option<bool>,
    size: Option<f32>,
    color: Option<i32>,
    font: Option<String>,
}

/// Whether a picture (`w:drawing` / `w:pict`) comes before the first text of paragraph `p`.
/// The largest picture (width and height, EMU) that stays on its text line as a mark: a quarter inch.
const MARK_MAX_EMU: f32 = 228_600.0;

fn picture_first(p: &Node) -> bool {
    fn walk(n: &Node, depth: usize) -> Option<bool> {
        if depth > 500 {
            return None;
        }
        for c in &n.children {
            match c.name.as_str() {
                "w:pPr" | "mc:Fallback" => {}
                "w:drawing" | "w:pict" => return Some(true),
                "w:t" if !c.text.is_empty() => return Some(false),
                _ => {
                    if let Some(v) = walk(c, depth + 1) {
                        return Some(v);
                    }
                }
            }
        }
        None
    }
    walk(p, 0).unwrap_or(false)
}

fn jc(v: &str) -> i32 {
    match v {
        "center" => 1,
        "right" | "end" => 2,
        "both" | "distribute" => 3,
        _ => 0,
    }
}

/// The page from the last section properties, made sane for a renderer (`PageSetup.sane` in Kotlin).
fn page_of(document: &Node) -> PageSetup {
    let sect = document.all("w:sectPr").into_iter().last();
    let tw = |n: Option<&Node>, a: &str| n.and_then(|n| f32_of(n.attr(a))).map(|v| v / 20.0);
    let sz = sect.and_then(|s| s.child("w:pgSz"));
    let mar = sect.and_then(|s| s.child("w:pgMar"));
    let cols = sect.and_then(|s| s.child("w:cols"));
    let d = PageSetup::default();
    sane_page(PageSetup {
        w: tw(sz, "w:w").unwrap_or(d.w),
        h: tw(sz, "w:h").unwrap_or(d.h),
        left: tw(mar, "w:left").unwrap_or(d.left),
        right: tw(mar, "w:right").unwrap_or(d.right),
        top: tw(mar, "w:top").unwrap_or(d.top),
        bottom: tw(mar, "w:bottom").unwrap_or(d.bottom),
        cols: cols.and_then(|c| i32_of(c.attr("w:num"))).map(|n| n.clamp(1, 4)).unwrap_or(1),
        col_gap: tw(cols, "w:space").unwrap_or(d.col_gap),
        line_numbers: false,
    })
}

fn sane_page(p: PageSetup) -> PageSetup {
    fn ok(v: f32, d: f32, lo: f32, hi: f32) -> f32 {
        if v.is_nan() || v.is_infinite() {
            d
        } else {
            v.clamp(lo, hi)
        }
    }
    let w = ok(p.w, 595.3, 72.0, 4320.0);
    let h = ok(p.h, 841.9, 72.0, 4320.0);
    let (mut l, mut r) = (ok(p.left, 72.0, 0.0, w), ok(p.right, 72.0, 0.0, w));
    if w - l - r < 72.0 {
        let k = ((w - 72.0) / (l + r).max(1.0)).clamp(0.0, 1.0);
        l *= k;
        r *= k;
    }
    let (mut t, mut b) = (ok(p.top, 72.0, 0.0, h), ok(p.bottom, 72.0, 0.0, h));
    if h - t - b < 72.0 {
        let k = ((h - 72.0) / (t + b).max(1.0)).clamp(0.0, 1.0);
        t *= k;
        b *= k;
    }
    let cols = p.cols.clamp(1, 4);
    let gap = ok(p.col_gap, 36.0, 0.0, (w - l - r) / 3.0);
    PageSetup { w, h, left: l, right: r, top: t, bottom: b, cols, col_gap: gap, line_numbers: p.line_numbers }
}

// ------------------------------------------------------------------ reading

/// The namespaces the reader knows, with the prefix it looks for (Transitional and Strict OOXML). A part that uses other
/// prefixes is renamed to these (xml::canon_prefixes).
const DOCX_NS: &[(&str, &str)] = &[
    ("http://schemas.openxmlformats.org/wordprocessingml/2006/main", "w"),
    ("http://purl.oclc.org/ooxml/wordprocessingml/main", "w"),
    ("http://schemas.openxmlformats.org/officeDocument/2006/relationships", "r"),
    ("http://purl.oclc.org/ooxml/officeDocument/relationships", "r"),
    ("http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing", "wp"),
    ("http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing", "wp"),
    ("http://schemas.openxmlformats.org/drawingml/2006/main", "a"),
    ("http://purl.oclc.org/ooxml/drawingml/main", "a"),
    ("http://schemas.openxmlformats.org/drawingml/2006/picture", "pic"),
    ("http://purl.oclc.org/ooxml/drawingml/picture", "pic"),
    ("http://schemas.openxmlformats.org/officeDocument/2006/math", "m"),
    ("http://purl.oclc.org/ooxml/officeDocument/math", "m"),
    ("http://schemas.openxmlformats.org/markup-compatibility/2006", "mc"),
    ("http://schemas.microsoft.com/office/word/2010/wordprocessingShape", "wps"),
    ("http://schemas.microsoft.com/office/word/2010/wordml", "w14"),
    ("urn:schemas-microsoft-com:vml", "v"),
    // Word 2003 XML uses the same names for paragraphs, runs and tables.
    ("http://schemas.microsoft.com/office/word/2003/wordml", "w"),
    ("http://schemas.openxmlformats.org/package/2006/relationships", ""),
];

/// A part of the package as a tree, with the usual prefixes and one branch of each mc:AlternateContent.
fn parse_part(b: &[u8]) -> Result<xml::Node, String> {
    let mut n = xml::parse(b)?;
    xml::canon_prefixes(&mut n, DOCX_NS);
    select_alternates(&mut n, 0);
    Ok(n)
}

/// The namespaces that Word understands in an mc:Choice's Requires (the newer drawing, shape and Word 2010 to 2019 parts).
const KNOWN_REQUIRES: &[&str] = &[
    "wps", "wpg", "wpc", "wpi", "w14", "w15", "w16", "w16se", "w16cid", "w16cex", "w16sdtdh", "wp14", "a14", "a15", "a16", "m", "v", "cx", "cx1",
    "cx2", "cx3", "cx4", "cx5", "cx6", "cx7", "cx8", "aink", "am3d", "o", "w10",
];

/// Keeps one branch of each mc:AlternateContent, as Word does: the first mc:Choice whose Requires it understands, else the
/// mc:Fallback. The kept branch is named mc:Choice, which the readers walk into; the others are dropped. Before, the readers
/// always walked the Choice and never the Fallback, so text that a file kept only in the Fallback was lost.
fn select_alternates(n: &mut xml::Node, depth: usize) {
    if depth > xml::MAX_DEPTH + 2 {
        return;
    }
    if n.name == "mc:AlternateContent" {
        let pick = n
            .children
            .iter()
            .position(|c| c.name == "mc:Choice" && c.attr("Requires").is_some_and(|r| r.split_whitespace().all(|p| KNOWN_REQUIRES.contains(&p))))
            .or_else(|| n.children.iter().position(|c| c.name == "mc:Fallback"))
            .or_else(|| n.children.iter().position(|c| c.name == "mc:Choice"));
        if let Some(k) = pick {
            let mut i = 0;
            n.retain_children(|_| {
                let keep = i == k;
                i += 1;
                keep
            });
            if let Some(c) = n.children.first_mut() {
                c.name = "mc:Choice".into();
            }
        }
    }
    for c in n.children.iter_mut() {
        select_alternates(c, depth + 1);
    }
}

/// The widest cell span kept. Word itself has at most 63 columns; a span of 2,000,000,000 asked for 48 GB and stopped the app.
const MAX_SPAN: i32 = 64;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Accept,
    Reject,
    Keep,
}

/// Reads a .docx; tracked changes are accepted, or rejected with `reject` (the document as it was before
/// them), or kept marked in the runs with `keep` (in tables they are accepted, as in Kotlin).
pub fn read(data: &[u8], reject: bool, keep: bool) -> Result<Doc, DocError> {
    // A .docx with a password is not a zip: Word keeps it encrypted inside an OLE file (EncryptedPackage).
    if data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        let cfb = crate::legacy::Cfb::new(data.to_vec()).ok();
        let locked = cfb.as_ref().is_some_and(|c| c.open("EncryptedPackage").is_some() || c.open("EncryptionInfo").is_some());
        return Err(DocError(if locked { super::odt::ENCRYPTED.into() } else { "This is an old Word (.doc) file, not a .docx file".into() }));
    }
    let (z, bad_parts) = match flat_word_parts(data) {
        Some(z) => (z, Vec::new()),
        None => read_zip_marked(data)?,
    };
    let z = normalize_package(z);
    let Some(document_xml) = z.get("word/document.xml") else {
        return Err(DocError(if data.starts_with(b"PK") { "This file is damaged: its main part is missing".into() } else { "Not a .docx file".into() }));
    };
    // The main part is read even when it is damaged: the text up to the fault is shown, and the document is marked damaged.
    let (document, bad_xml) = xml::parse_marked(document_xml).map(|(mut n, bad)| {
        xml::canon_prefixes(&mut n, DOCX_NS);
        select_alternates(&mut n, 0);
        (n, bad)
    }).map_err(|_| DocError("This file is damaged: its main part cannot be read".into()))?;
    let damaged = bad_xml || bad_parts.iter().any(|p| p.eq_ignore_ascii_case("word/document.xml") || p.ends_with("document.xml"));
    let Some(body) = document.child("w:body") else {
        let mut d = Doc::new(Vec::new(), Looks::default_looks());
        d.damaged = damaged;
        return Ok(d);
    };
    let rels: HashMap<String, String> = z
        .get("word/_rels/document.xml.rels")
        .and_then(|b| parse_part(b).ok())
        .map(|r| {
            r.all("Relationship")
                .iter()
                .filter_map(|n| Some((n.attr("Id")?.to_string(), n.attr("Target")?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    let looks = DocxLooks::new(&z, &document);
    // Notes: footnotes and endnotes become footnotes numbered in the order they are referenced.
    let note_texts = |part: &str, tag: &str| -> HashMap<String, String> {
        z.get(part)
            .and_then(|b| parse_part(b).ok())
            .map(|root| {
                root.all(tag)
                    .iter()
                    .filter(|n| n.attr("w:type").is_none())
                    .map(|n| {
                        let text = n
                            .all("w:p")
                            .iter()
                            .map(|p| p.all("w:t").iter().map(|t| t.text.as_str()).collect::<String>())
                            .collect::<Vec<_>>()
                            .join("\n");
                        (n.attr("w:id").unwrap_or("").to_string(), trim(&text).to_string())
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let foot_src = note_texts("word/footnotes.xml", "w:footnote");
    let end_src = note_texts("word/endnotes.xml", "w:endnote");
    // Comments: their text from comments.xml; the paragraph and the words they cover from the markers.
    struct Src {
        author: String,
        date: String,
        text: String,
    }
    let comment_src: Vec<(String, Src)> = z
        .get("word/comments.xml")
        .and_then(|b| parse_part(b).ok())
        .map(|root| {
            root.all("w:comment")
                .iter()
                .map(|c| {
                    let text = c
                        .all("w:p")
                        .iter()
                        .map(|p| p.all("w:t").iter().map(|t| t.text.as_str()).collect::<String>())
                        .collect::<Vec<_>>()
                        .join("\n");
                    (
                        c.attr("w:id").unwrap_or("").to_string(),
                        Src {
                            author: c.attr("w:author").unwrap_or("").to_string(),
                            date: c.attr("w:date").unwrap_or("").to_string(),
                            text: trim(&text).to_string(),
                        },
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    // Anchor (the w:p node, by address: the tree is not mutated while reading) and quoted words per comment.
    let mut anchor_of: HashMap<String, usize> = HashMap::new();
    let mut quote_of: HashMap<String, String> = HashMap::new();
    if !comment_src.is_empty() {
        fn scan(n: &Node, p: Option<usize>, open: &mut Vec<String>, anchor_of: &mut HashMap<String, usize>, quote_of: &mut HashMap<String, String>, depth: usize) {
            if depth > 500 {
                return;
            }
            for c in &n.children {
                match c.name.as_str() {
                    "w:commentRangeStart" => {
                        if let Some(id) = c.attr("w:id") {
                            if !open.iter().any(|o| o == id) {
                                open.push(id.to_string());
                            }
                            quote_of.entry(id.to_string()).or_default();
                            if let Some(p) = p {
                                anchor_of.entry(id.to_string()).or_insert(p);
                            }
                        }
                    }
                    "w:commentRangeEnd" => {
                        if let Some(id) = c.attr("w:id") {
                            open.retain(|o| o != id);
                        }
                    }
                    "w:commentReference" => {
                        if let (Some(id), Some(p)) = (c.attr("w:id"), p) {
                            anchor_of.entry(id.to_string()).or_insert(p);
                        }
                    }
                    "w:t" => {
                        for id in open.iter() {
                            if let Some(q) = quote_of.get_mut(id) {
                                q.push_str(&c.text);
                            }
                        }
                    }
                    "w:p" => scan(c, Some(c as *const Node as usize), open, anchor_of, quote_of, depth + 1),
                    _ => scan(c, p, open, anchor_of, quote_of, depth + 1),
                }
            }
        }
        scan(body, None, &mut Vec::new(), &mut anchor_of, &mut quote_of, 0);
    }
    let tracked = (body.all("w:ins").len() + body.all("w:del").len() + body.all("w:moveFrom").len() + body.all("w:moveTo").len()) as i32;
    let mode = if reject {
        Mode::Reject
    } else if keep {
        Mode::Keep
    } else {
        Mode::Accept
    };
    let author = if tracked > 0 && mode == Mode::Keep {
        body.all("w:ins")
            .into_iter()
            .next()
            .or_else(|| body.all("w:del").into_iter().next())
            .and_then(|n| n.attr("w:author"))
            .map(|s| s.to_string())
    } else {
        None
    };
    // Lists: numbering.xml says whether a list level is a bullet or a number; a paragraph is in a list
    // through its own w:numPr or through its style's.
    let numbering = z.get("word/numbering.xml").and_then(|b| parse_part(b).ok());
    let mut abstract_fmt: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut abstract_text: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut num_to_abstract: HashMap<String, String> = HashMap::new();
    if let Some(num) = &numbering {
        for a in num.kids("w:abstractNum") {
            if let Some(id) = a.attr("w:abstractNumId") {
                abstract_text.insert(
                    id.to_string(),
                    a.kids("w:lvl")
                        .filter_map(|l| {
                            let t = l.child("w:lvlText").and_then(|n| n.attr("w:val"))?;
                            Some((l.attr("w:ilvl").unwrap_or("0").to_string(), t.to_string()))
                        })
                        .collect(),
                );
                abstract_fmt.insert(
                    id.to_string(),
                    a.kids("w:lvl")
                        .map(|l| {
                            (
                                l.attr("w:ilvl").unwrap_or("0").to_string(),
                                l.child("w:numFmt").and_then(|n| n.attr("w:val")).unwrap_or("bullet").to_string(),
                            )
                        })
                        .collect(),
                );
            }
        }
        for n in num.kids("w:num") {
            num_to_abstract.insert(
                n.attr("w:numId").unwrap_or("").to_string(),
                n.child("w:abstractNumId").and_then(|x| x.attr("w:val")).unwrap_or("").to_string(),
            );
        }
    }
    let mut style_num: HashMap<String, (String, Option<String>)> = HashMap::new();
    if let Some(styles) = z.get("word/styles.xml").and_then(|b| parse_part(b).ok()) {
        for st in styles.kids("w:style") {
            let np = st.child("w:pPr").and_then(|p| p.child("w:numPr"));
            if let (Some(np), Some(id)) = (np, st.attr("w:styleId")) {
                style_num.insert(
                    id.to_lowercase(),
                    (
                        np.child("w:numId").and_then(|n| n.attr("w:val")).unwrap_or("").to_string(),
                        np.child("w:ilvl").and_then(|n| n.attr("w:val")).map(|s| s.to_string()),
                    ),
                );
            }
        }
    }

    let mut reader = Reader {
        z: &z,
        rels: &rels,
        looks: &looks,
        foot_src: &foot_src,
        end_src: &end_src,
        abstract_fmt: &abstract_fmt,
        num_to_abstract: &num_to_abstract,
        style_num: &style_num,
        mode,
        notes: Vec::new(),
        out: Vec::new(),
        para_of: HashMap::new(),
        bookmark_src: Vec::new(),
        section_src: Vec::new(),
        break_next: false,
        table_depth: 0,
        bullet_uses: HashMap::new(),
    };
    for child in &body.children {
        reader.walk(child, 0);
    }
    let Reader { notes, out, para_of, bookmark_src, section_src, bullet_uses, .. } = reader;

    let mut doc = Doc::new(out, looks.looks());
    doc.looks.bullets = file_bullets(&bullet_uses, &abstract_fmt, &abstract_text);
    doc.footnotes = notes;
    doc.tracked_changes = tracked;
    if let Some(a) = author {
        doc.rev_author = a;
    }
    for (id, c) in &comment_src {
        let para = anchor_of.get(id).and_then(|p| para_of.get(p)).copied().or_else(|| doc.paras.len().checked_sub(1));
        doc.comments.push(Comment {
            author: c.author.clone(),
            date: c.date.clone(),
            text: c.text.clone(),
            para,
            quote: quote_of.get(id).map(|q| trim(q).to_string()).unwrap_or_default(),
        });
    }
    for (name, node) in &bookmark_src {
        if let Some(&para) = para_of.get(node) {
            doc.bookmarks.push(Bookmark { name: name.clone(), para: Some(para) });
        }
    }
    // Header and footer of the (last) section: the default ones, else the first given.
    let sect = body.all("w:sectPr").into_iter().last();
    let part = |tag: &str| -> String {
        let Some(sect) = sect else { return String::new() };
        let refs: Vec<&Node> = sect.kids(tag).collect();
        let Some(r) = refs.iter().find(|r| r.attr("w:type") == Some("default")).or_else(|| refs.iter().find(|r| r.attr("w:type") != Some("first"))) else {
            return String::new();
        };
        hf_text(&z, &rels, r)
    };
    let part_of = |tag: &str, ty: &str| -> Option<String> {
        let r = body.all("w:sectPr").iter().find_map(|s| s.kids(tag).find(|r| r.attr("w:type") == Some(ty)))?;
        Some(hf_text(&z, &rels, r))
    };
    doc.header = part("w:headerReference");
    doc.footer = part("w:footerReference");
    // The logo and the line of the default header and footer.
    let art = |tag: &str, header: bool| -> HfArt {
        let Some(sect) = sect else { return HfArt::default() };
        let refs: Vec<&Node> = sect.kids(tag).collect();
        match refs.iter().find(|r| r.attr("w:type") == Some("default")).or_else(|| refs.iter().find(|r| r.attr("w:type") != Some("first"))) {
            Some(r) => hf_art(&z, &rels, r, header),
            None => HfArt::default(),
        }
    };
    doc.header_art = art("w:headerReference", true);
    doc.footer_art = art("w:footerReference", false);
    // Earlier sections: each ending sectPr carries its own header/footer; the model's header/footer are
    // section 0's when there are section breaks, and sections[i] is section i+1's.
    if !section_src.is_empty() {
        let part_in = |s: &Node, tag: &str| -> String {
            let refs: Vec<&Node> = s.kids(tag).collect();
            match refs.iter().find(|r| r.attr("w:type") == Some("default")).or_else(|| refs.first()) {
                Some(r) => hf_text(&z, &rels, r),
                None => String::new(),
            }
        };
        let heads: Vec<(String, String)> = section_src.iter().map(|s| (part_in(s, "w:headerReference"), part_in(s, "w:footerReference"))).collect();
        doc.header = heads[0].0.clone();
        doc.footer = heads[0].1.clone();
        for h in heads.iter().skip(1) {
            doc.sections.push(SectionProps { header: h.0.clone(), footer: h.1.clone() });
        }
        doc.sections.push(SectionProps { header: part("w:headerReference"), footer: part("w:footerReference") });
    }
    if sect.and_then(|s| s.child("w:lnNumType")).is_some() {
        doc.looks.page.line_numbers = true;
    }
    doc.first_page = body.all("w:sectPr").iter().any(|s| {
        s.child("w:titlePg").is_some_and(|t| matches!(t.attr("w:val"), None | Some("1") | Some("true") | Some("on")))
    });
    if doc.first_page {
        doc.first_header = part_of("w:headerReference", "first").unwrap_or_default();
        doc.first_footer = part_of("w:footerReference", "first").unwrap_or_default();
    }
    // A watermark is a WordArt shape in a header: its text is the textpath's string.
    doc.watermark = sect
        .map(|s| s.kids("w:headerReference").collect::<Vec<_>>())
        .unwrap_or_default()
        .iter()
        .find_map(|r| {
            let target = rels.get(r.attr("r:id")?)?;
            let bytes = part_bytes(&z, target)?;
            let root = parse_part(bytes).ok()?;
            root.all("v:textpath")
                .iter()
                .find_map(|t| t.attr("string").filter(|s| !trim(s).is_empty()).map(|s| s.to_string()))
        })
        .unwrap_or_default();
    doc.fonts = read_fonts(&z);
    doc.damaged = damaged;
    Ok(doc)
}

/// The parts of a Word document written as one XML file, or None for any other file. Word 2007 flat XML (pkg:package) holds
/// each part in a pkg:part, as XML (pkg:xmlData) or base64 (pkg:binaryData). Word 2003 XML (w:wordDocument) is one part with
/// the same paragraphs, runs and tables, so it is read as the main part (its own styles and pictures are not read).
fn flat_word_parts(data: &[u8]) -> Option<HashMap<String, Vec<u8>>> {
    crate::office_logic::flat_word_kind(data)?;
    let root = xml::parse_marked(data).ok()?.0;
    let mut out: HashMap<String, Vec<u8>> = HashMap::new();
    if root.name.ends_with("package") {
        for part in root.all_local("part") {
            let Some(name) = part.attr_local("name") else { continue };
            let name = name.trim_start_matches('/').to_string();
            if let Some(x) = part.children.iter().find(|c| c.name.ends_with("xmlData")).and_then(|x| x.children.first()) {
                let mut s = String::new();
                x.to_mixed_xml(&mut s);
                out.insert(name, s.into_bytes());
            } else if let Some(b) = part.children.iter().find(|c| c.name.ends_with("binaryData")) {
                if let Some(bytes) = crate::docs::html::base64_decode(&b.text.split_whitespace().collect::<String>()) {
                    out.insert(name, bytes);
                }
            }
        }
    } else {
        out.insert("word/document.xml".into(), data.to_vec());
    }
    Some(out)
}

/// The package with its parts where the reader looks for them. Some programs write the main part somewhere else
/// ("word/document2.xml", "document.xml" at the top, "Word/Document.xml"), or zip names with back slashes. The package's own
/// list (_rels/.rels) says where the main part is; it and the parts beside it are moved under word/, and the usual part names
/// get their usual letter case.
fn normalize_package(z: HashMap<String, Vec<u8>>) -> HashMap<String, Vec<u8>> {
    let mut z: HashMap<String, Vec<u8>> =
        z.into_iter().map(|(k, v)| (k.replace('\\', "/").trim_start_matches('/').to_string(), v)).collect();
    if z.contains_key("word/document.xml") {
        return z;
    }
    let find = |z: &HashMap<String, Vec<u8>>, name: &str| z.keys().find(|k| k.eq_ignore_ascii_case(name)).cloned();
    // The main part named by the package's relationships, else the usual name in any letter case.
    let target = find(&z, "_rels/.rels")
        .and_then(|k| parse_part(&z[&k]).ok())
        .and_then(|r| {
            r.all("Relationship")
                .iter()
                .find(|n| n.attr("Type").is_some_and(|t| t.ends_with("/officeDocument")))
                .and_then(|n| n.attr("Target"))
                .map(|t| t.trim_start_matches('/').replace('\\', "/"))
        })
        .and_then(|t| find(&z, &t))
        .or_else(|| find(&z, "word/document.xml"));
    let Some(main) = target else { return z };
    let (dir, file) = match main.rsplit_once('/') {
        Some((d, f)) => (d.to_string(), f.to_string()),
        None => (String::new(), main.clone()),
    };
    let mut out: HashMap<String, Vec<u8>> = HashMap::new();
    for (k, v) in z.drain() {
        let rest = if dir.is_empty() {
            if k.eq_ignore_ascii_case("[Content_Types].xml") || k.eq_ignore_ascii_case("_rels/.rels") || k.starts_with("docProps/") {
                out.insert(k, v);
                continue;
            }
            Some(k.clone())
        } else if k.len() > dir.len() && k[..dir.len()].eq_ignore_ascii_case(&dir) && k.as_bytes()[dir.len()] == b'/' {
            Some(k[dir.len() + 1..].to_string())
        } else {
            None
        };
        let Some(rest) = rest else {
            out.insert(k, v);
            continue;
        };
        let rest = if rest.eq_ignore_ascii_case(&file) {
            "document.xml".to_string()
        } else if rest.eq_ignore_ascii_case(&format!("_rels/{file}.rels")) {
            "_rels/document.xml.rels".to_string()
        } else {
            const KNOWN: [&str; 9] = ["styles.xml", "numbering.xml", "footnotes.xml", "endnotes.xml", "comments.xml", "fontTable.xml", "settings.xml", "theme/theme1.xml", "_rels/fontTable.xml.rels"];
            KNOWN.iter().find(|n| n.eq_ignore_ascii_case(&rest)).map(|n| n.to_string()).unwrap_or(rest)
        };
        out.insert(format!("word/{rest}"), v);
    }
    out
}

/// The most fonts kept from one file, and the largest size of one font.
const FONTS_MAX: usize = 32;
const FONT_BYTES_MAX: usize = 16 * 1024 * 1024;

/// The key of an obfuscated font (ECMA-376 part 2, 17.8.1): the 16 bytes of the font's GUID, last byte first.
fn font_key(guid: &str) -> Option<[u8; 16]> {
    let hex: String = guid.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 32 {
        return None;
    }
    let mut k = [0u8; 16];
    for i in 0..16 {
        k[15 - i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(k)
}

/// Removes (or adds: the operation is its own inverse) the obfuscation of the first 32 bytes of a font.
fn xor_font(data: &mut [u8], key: &[u8; 16]) {
    for (i, b) in data.iter_mut().take(32).enumerate() {
        *b ^= key[i % 16];
    }
}

/// True for bytes that start like a TrueType, OpenType or TrueType collection font.
fn is_font(b: &[u8]) -> bool {
    b.len() > 12 && (b.starts_with(&[0, 1, 0, 0]) || b.starts_with(b"OTTO") || b.starts_with(b"true") || b.starts_with(b"ttcf"))
}

/// The fonts that word/fontTable.xml embeds. A font whose part is missing or is not a font is left out:
/// the text then shows in the fallback font for its family name.
fn read_fonts(z: &HashMap<String, Vec<u8>>) -> Vec<DocFont> {
    let Some(table) = z.get("word/fontTable.xml").and_then(|b| parse_part(b).ok()) else { return Vec::new() };
    let rels: HashMap<String, String> = z
        .get("word/_rels/fontTable.xml.rels")
        .and_then(|b| parse_part(b).ok())
        .map(|r| r.all("Relationship").iter().filter_map(|n| Some((n.attr("Id")?.to_string(), n.attr("Target")?.to_string()))).collect())
        .unwrap_or_default();
    let mut out: Vec<DocFont> = Vec::new();
    for f in table.all("w:font") {
        let Some(family) = f.attr("w:name").map(trim).filter(|n| !n.is_empty()) else { continue };
        for (tag, bold, italic) in [("w:embedRegular", false, false), ("w:embedBold", true, false), ("w:embedItalic", false, true), ("w:embedBoldItalic", true, true)] {
            let Some(e) = f.child(tag) else { continue };
            let Some(bytes) = e.attr("r:id").and_then(|id| rels.get(id)).and_then(|t| part_bytes(z, t)) else { continue };
            if bytes.len() > FONT_BYTES_MAX || out.len() >= FONTS_MAX {
                continue;
            }
            let mut data = bytes.to_vec();
            if !is_font(&data) {
                if let Some(k) = e.attr("w:fontKey").and_then(font_key) {
                    xor_font(&mut data, &k);
                }
            }
            if is_font(&data) {
                out.push(DocFont { family: family.to_string(), bold, italic, data });
            }
        }
    }
    out
}

/// A key for a font that the writer obfuscates: made from the font's bytes, so the same font gives the same file.
fn font_guid(data: &[u8], n: usize) -> String {
    let mut h: [u64; 2] = [0xcbf2_9ce4_8422_2325, 0x8422_2325_cbf2_9ce4 ^ n as u64];
    for (i, b) in data.iter().enumerate() {
        let k = i & 1;
        h[k] = (h[k] ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    let x = format!("{:016X}{:016X}", h[0], h[1]);
    format!("{{{}-{}-{}-{}-{}}}", &x[0..8], &x[8..12], &x[12..16], &x[16..20], &x[20..32])
}

/// word/fontTable.xml, its relationships and the obfuscated font parts, for the fonts a document carries.
fn fonts_parts(fonts: &[DocFont]) -> (String, String, Vec<(String, Vec<u8>)>) {
    let mut table = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:fonts xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">",
    );
    let mut rels = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
    let mut parts = Vec::new();
    let mut families: Vec<&str> = Vec::new();
    for f in fonts {
        if !families.contains(&f.family.as_str()) {
            families.push(&f.family);
        }
    }
    let mut n = 0;
    for fam in families {
        table.push_str(&format!("<w:font w:name=\"{}\">", esc(fam)));
        for (tag, bold, italic) in [("embedRegular", false, false), ("embedBold", true, false), ("embedItalic", false, true), ("embedBoldItalic", true, true)] {
            let Some(f) = fonts.iter().find(|f| f.family == fam && f.bold == bold && f.italic == italic) else { continue };
            n += 1;
            let guid = font_guid(&f.data, n);
            let mut data = f.data.clone();
            if let Some(k) = font_key(&guid) {
                xor_font(&mut data, &k);
            }
            table.push_str(&format!("<w:{tag} r:id=\"rIdFont{n}\" w:fontKey=\"{guid}\"/>"));
            rels.push_str(&format!(
                "<Relationship Id=\"rIdFont{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/font\" Target=\"fonts/font{n}.odttf\"/>"
            ));
            parts.push((format!("word/fonts/font{n}.odttf"), data));
        }
        table.push_str("</w:font>");
    }
    table.push_str("</w:fonts>");
    rels.push_str("</Relationships>");
    (table, rels, parts)
}

/// A package part by relationship target ("media/image1.png" is under word/, "/word/..." is absolute). Targets with
/// "./" and "../", back slashes or %-escapes ("b%20c.png" for "b c.png") are found too.
fn part_bytes<'a>(z: &'a HashMap<String, Vec<u8>>, target: &str) -> Option<&'a [u8]> {
    let path = |t: &str| -> String {
        let t = t.replace('\\', "/");
        let full = match t.strip_prefix('/') {
            Some(abs) => abs.to_string(),
            None => format!("word/{t}"),
        };
        let mut parts: Vec<&str> = Vec::new();
        for seg in full.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                s => parts.push(s),
            }
        }
        parts.join("/")
    };
    let p = path(target);
    if let Some(v) = z.get(&p) {
        return Some(v.as_slice());
    }
    let decoded = percent_decode(target);
    if decoded != target {
        if let Some(v) = z.get(&path(&decoded)) {
            return Some(v.as_slice());
        }
    }
    z.iter().find(|(k, _)| k.eq_ignore_ascii_case(&p)).map(|(_, v)| v.as_slice())
}

/// "%20" and the like as the bytes they stand for (a relationship target is a URI).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            let hex = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
            out.push(hex(b[i + 1]) * 16 + hex(b[i + 2]));
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The text of a header/footer part referenced by `r`, with PAGE/NUMPAGES fields as {PAGE}/{PAGES}.
fn hf_text(z: &HashMap<String, Vec<u8>>, rels: &HashMap<String, String>, r: &Node) -> String {
    let Some(target) = r.attr("r:id").and_then(|id| rels.get(id)) else {
        return String::new();
    };
    let Some(bytes) = part_bytes(z, target) else {
        return String::new();
    };
    let Ok(root) = parse_part(bytes) else {
        return String::new();
    };
    let text = root.all("w:p").iter().map(|p| field_text(p)).collect::<Vec<_>>().join("\n");
    // Tabs stay: they put the text at the left, centre or right (a logo before a tab is not kept).
    let text = text.trim_matches(|c: char| c != '\t' && c.is_whitespace());
    if text.chars().all(|c| c.is_whitespace()) { String::new() } else { text.to_string() }
}

/// The picture and the line of a header or footer part: the first picture with its tab place, and the line under the
/// header's last paragraph (or over the footer's first paragraph).
fn hf_art(z: &HashMap<String, Vec<u8>>, rels: &HashMap<String, String>, r: &Node, header: bool) -> HfArt {
    let mut art = HfArt::default();
    let Some(target) = r.attr("r:id").and_then(|id| rels.get(id)) else { return art };
    let Some(root) = part_bytes(z, target).and_then(|b| parse_part(b).ok()) else { return art };
    let paras = root.all("w:p");
    // The line: a paragraph border under the header or over the footer.
    let edge = if header { paras.last().and_then(|p| p.child("w:pPr")?.child("w:pBdr")?.child("w:bottom")) } else { paras.first().and_then(|p| p.child("w:pPr")?.child("w:pBdr")?.child("w:top")) };
    if let Some(e) = edge {
        if !matches!(e.attr("w:val"), None | Some("none") | Some("nil")) {
            let c = e.attr("w:color").unwrap_or("auto");
            art.rule = if c.len() == 6 && c.chars().all(|ch| ch.is_ascii_hexdigit()) { c.to_uppercase() } else { "000000".to_string() };
        }
    }
    // The part's own relationships ("header1.xml" has "_rels/header1.xml.rels" beside it).
    let (dir, name) = match target.trim_start_matches('/').rsplit_once('/') { Some((d, n)) => (format!("{d}/"), n.to_string()), None => (String::new(), target.to_string()) };
    let rels_path = if target.starts_with('/') { format!("{}_rels/{name}.rels", dir) } else { format!("word/{dir}_rels/{name}.rels") };
    let part_rels: HashMap<String, String> = z
        .get(&rels_path)
        .and_then(|b| parse_part(b).ok())
        .map(|r| r.all("Relationship").iter().filter_map(|n| Some((n.attr("Id")?.to_string(), n.attr("Target")?.to_string()))).collect())
        .unwrap_or_default();
    // The look of the text: the first run that has text gives it.
    if let Some(rpr) = paras.iter().flat_map(|p| p.all("w:r")).find(|r| r.all("w:t").iter().any(|t| !trim(&t.text).is_empty())).and_then(|r| r.child("w:rPr")) {
        if let Some(f) = rpr.child("w:rFonts").and_then(|f| f.attr("w:ascii").or(f.attr("w:hAnsi"))) {
            art.font = f.to_string();
        }
        if let Some(c) = rpr.child("w:color").and_then(|c| c.attr("w:val")).filter(|c| c.len() == 6 && c.chars().all(|ch| ch.is_ascii_hexdigit())) {
            art.color = c.to_uppercase();
        }
        if let Some(sz) = rpr.child("w:sz").and_then(|s| s.attr("w:val")).and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0 && *v < 400.0) {
            art.size = sz / 2.0;
        }
    }
    for p in &paras {
        // Tabs before the picture and in the whole paragraph give its tab place.
        fn walk<'a>(n: &'a Node, tabs: &mut usize, found: &mut Option<(&'a Node, &'a Node, usize)>, container: Option<&'a Node>, depth: usize) {
            if depth > 200 { return; }
            for c in &n.children {
                match c.name.as_str() {
                    "w:pPr" | "w:rPr" | "mc:Fallback" => {}
                    "w:tab" | "w:ptab" => *tabs += 1,
                    // A tab can also be a tab character in the text.
                    "w:t" => *tabs += c.text.matches('\t').count(),
                    "wp:inline" | "wp:anchor" => walk(c, tabs, found, Some(c), depth + 1),
                    "a:blip" => {
                        if found.is_none() {
                            if let Some(cn) = container { *found = Some((c, cn, *tabs)); }
                        }
                    }
                    _ => walk(c, tabs, found, container, depth + 1),
                }
            }
        }
        let mut tabs = 0;
        let mut found = None;
        walk(p, &mut tabs, &mut found, None, 0);
        let Some((blip, container, before)) = found else { continue };
        let Some(bytes) = blip.attr("r:embed").and_then(|id| part_rels.get(id)).and_then(|t| {
            if let Some(abs) = t.strip_prefix('/') { z.get(abs) } else { z.get(&format!("word/{dir}{t}")) }
        }) else { continue };
        let cx = container.child("wp:extent").and_then(|e| e.attr("cx")).and_then(|v| v.parse::<f32>().ok());
        let frac = cx.map(|cx| (cx / TEXT_WIDTH_EMU).clamp(0.01, 1.0)).unwrap_or(0.2);
        let Some(im) = Image::from_raw(bytes.clone(), frac) else { continue };
        art.pic = Some(im);
        art.slot = match tabs {
            0 => 1,
            1 => if before == 0 { 0 } else { 2 },
            _ => before.min(2) as i32,
        };
        break;
    }
    art
}

/// A header / footer paragraph as text, with PAGE / NUMPAGES fields (simple or complex) as {PAGE} / {PAGES}.
fn field_text(p: &Node) -> String {
    fn token(instr: &str) -> Option<&'static str> {
        match trim(instr).split(' ').next().unwrap_or("").to_uppercase().as_str() {
            "PAGE" => Some(notes::PAGE),
            "NUMPAGES" | "SECTIONPAGES" => Some(notes::PAGES),
            _ => None,
        }
    }
    fn walk(n: &Node, sb: &mut String, in_field: &mut i32, shown: &mut bool, depth: usize) {
        if depth > 500 {
            return;
        }
        for c in &n.children {
            match c.name.as_str() {
                // Tab stops in the paragraph's properties are not tabs in the text.
                "w:pPr" | "w:rPr" => {}
                "w:fldSimple" => match token(c.attr("w:instr").unwrap_or("")) {
                    Some(t) => sb.push_str(t),
                    None => walk(c, sb, in_field, shown, depth + 1),
                },
                "w:fldChar" => match c.attr("w:fldCharType") {
                    Some("begin") => {
                        *in_field += 1;
                        *shown = false;
                    }
                    Some("end") => {
                        *in_field = (*in_field - 1).max(0);
                        *shown = *in_field == 0;
                    }
                    _ => {}
                },
                "w:instrText" => {
                    if let Some(t) = token(&c.text) {
                        sb.push_str(t);
                    }
                }
                "w:t" => {
                    if *shown {
                        sb.push_str(&c.text);
                    }
                }
                "w:tab" | "w:ptab" => {
                    if *shown {
                        sb.push('\t');
                    }
                }
                _ => walk(c, sb, in_field, shown, depth + 1),
            }
        }
    }
    let mut sb = String::new();
    walk(p, &mut sb, &mut 0, &mut true, 0);
    sb
}

/// Every file of a zip package, with the Kotlin `readZip` limits (a zip bomb fails instead of exhausting memory).
/// The reader uses [read_zip_marked]; the tests use this one to look inside a saved package.
#[cfg(test)]
fn read_zip(data: &[u8]) -> Result<HashMap<String, Vec<u8>>, DocError> {
    read_zip_marked(data).map(|(z, _)| z)
}

/// Every file of a zip package (with the same limits), and the names of the parts whose bytes were damaged (a bad checksum or bad compressed data). Such a part keeps
/// the bytes that could be read: one damaged picture no longer refuses the whole document.
fn read_zip_marked(data: &[u8]) -> Result<(HashMap<String, Vec<u8>>, Vec<String>), DocError> {
    // The list at the end of the package (the central directory) names every file. When that list is damaged, as in a cut
    // or corrupted download, the files are read one after another from their own headers instead, as the old Kotlin reader did.
    let mut files = ZipFiles::default();
    let listed = (|| -> Result<Result<(), DocError>, zip::result::ZipError> {
        let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().map(|n| n.into_owned()).unwrap_or_default();
            if let Err(e) = files.add(name, &mut entry) {
                return Ok(Err(e));
            }
        }
        Ok(Ok(()))
    })();
    match listed {
        Ok(Ok(())) => return Ok((files.out, files.damaged)),
        Ok(Err(e)) => return Err(e),
        Err(_) => {}
    }
    let mut files = ZipFiles::default();
    for (name, bytes) in crate::zip_salvage::salvage(data) {
        files.add(name, &mut bytes.as_slice())?;
    }
    if files.out.is_empty() {
        return Err(DocError(if data.starts_with(b"PK") { DAMAGED.into() } else { "Not a .docx file".into() }));
    }
    Ok((files.out, files.damaged))
}

/// The message for a package that is too damaged to show anything.
const DAMAGED: &str = "This file is damaged and has no part that can be read";

/// The files read from a package so far, and the limits that stop a zip bomb.
#[derive(Default)]
struct ZipFiles {
    out: HashMap<String, Vec<u8>>,
    total: u64,
    damaged: Vec<String>,
}

impl ZipFiles {
    const MAX_ENTRY: u64 = 64_000_000;
    const MAX_TOTAL: u64 = 256_000_000;
    const MAX_ENTRIES: usize = 20_000;

    fn add(&mut self, name: String, entry: &mut dyn Read) -> Result<(), DocError> {
        if self.out.len() >= Self::MAX_ENTRIES && !self.out.contains_key(&name) {
            return Err(DocError("Too many files inside the package".into()));
        }
        let mut bytes = Vec::new();
        // On a bad checksum or bad compressed data the bytes read up to the fault are kept (read_to_end keeps them).
        if entry.take(Self::MAX_ENTRY + 1).read_to_end(&mut bytes).is_err() {
            self.damaged.push(name.clone());
        }
        if bytes.len() as u64 > Self::MAX_ENTRY {
            return Err(DocError(format!("“{name}” inside the package is too large to open")));
        }
        self.total += bytes.len() as u64;
        if self.total > Self::MAX_TOTAL {
            return Err(DocError("The package is too large to open".into()));
        }
        self.out.insert(name, bytes);
        Ok(())
    }
}

struct Reader<'a> {
    z: &'a HashMap<String, Vec<u8>>,
    rels: &'a HashMap<String, String>,
    looks: &'a DocxLooks,
    foot_src: &'a HashMap<String, String>,
    end_src: &'a HashMap<String, String>,
    abstract_fmt: &'a HashMap<String, HashMap<String, String>>,
    num_to_abstract: &'a HashMap<String, String>,
    style_num: &'a HashMap<String, (String, Option<String>)>,
    mode: Mode,
    notes: Vec<String>,
    out: Vec<Para>,
    para_of: HashMap<usize, usize>,
    bookmark_src: Vec<(String, usize)>,
    section_src: Vec<&'a Node>,
    break_next: bool,
    table_depth: usize,
    /// How many bullet paragraphs use each abstract list, to find the file's main bullet marks.
    bullet_uses: HashMap<String, usize>,
}

/// One piece of a paragraph's inline content, with the hyperlink it sits in and its tracked-change mark.
enum Item<'a> {
    Run(&'a Node, Option<String>, i32),
    Text(String, Option<String>, i32),
}

impl<'a> Reader<'a> {
    /// Kept changes stay marked in the body; in tables they are accepted.
    fn eff_mode(&self) -> Mode {
        if self.table_depth > 0 && self.mode == Mode::Keep {
            Mode::Accept
        } else {
            self.mode
        }
    }

    fn rev_visible(&self, rev: i32) -> bool {
        match self.eff_mode() {
            Mode::Accept => rev != 2,
            Mode::Reject => rev != 1,
            Mode::Keep => true,
        }
    }

    fn rev_out(&self, rev: i32) -> i32 {
        if self.eff_mode() == Mode::Keep {
            rev
        } else {
            0
        }
    }

    fn list_kind(&mut self, num_id: Option<&str>, ilvl: Option<&str>) -> Option<PStyle> {
        let num_id = num_id?;
        if num_id == "0" {
            return None;
        }
        let abs = self.num_to_abstract.get(num_id);
        let fmt = abs
            .and_then(|a| self.abstract_fmt.get(a))
            .and_then(|m| m.get(ilvl.unwrap_or("0")))
            .map(|s| s.as_str())
            .unwrap_or("bullet");
        let bullet = fmt == "bullet" || fmt == "none";
        if bullet {
            if let Some(a) = abs {
                *self.bullet_uses.entry(a.clone()).or_insert(0) += 1;
            }
        }
        Some(if bullet { PStyle::Bullet } else { PStyle::Number })
    }

    fn walk(&mut self, n: &'a Node, depth: usize) {
        if depth > 500 {
            return;
        }
        match n.name.as_str() {
            "w:p" => self.para(n),
            "w:tbl" => self.table(n),
            "w:altChunk" => self.alt_chunk(n),
            "w:sectPr" | "w:pPr" | "w:tblPr" | "w:sdtPr" | "mc:Fallback" => {}
            _ => {
                for c in &n.children {
                    self.walk(c, depth + 1);
                }
            }
        }
    }

    /// An imported part (w:altChunk): some programs and mail merges put a piece of HTML or RTF into the document this way,
    /// and Word shows it in place. Its paragraphs are read with the HTML or RTF reader; it showed nothing before.
    #[inline(never)]
    fn alt_chunk(&mut self, n: &'a Node) {
        let Some(target) = n.attr("r:id").and_then(|id| self.rels.get(id)) else { return };
        let Some(bytes) = part_bytes(self.z, target) else { return };
        let lower = target.to_ascii_lowercase();
        let doc = if lower.ends_with(".rtf") || bytes.starts_with(b"{\\rtf") {
            super::rtf::read(bytes).ok()
        } else if lower.ends_with(".htm") || lower.ends_with(".html") || lower.ends_with(".xhtml") || bytes.trim_ascii_start().starts_with(b"<") {
            let html = String::from_utf8_lossy(bytes);
            Some(crate::docs::bridge::to_doc(&crate::docs::html::from_html(&html), None))
        } else {
            None
        };
        if let Some(d) = doc {
            self.out.extend(d.paras.into_iter().filter(|p| !(p.text().trim().is_empty() && !p.is_block())));
        }
    }

    /// The runs of a paragraph in order, each with its hyperlink and tracked-change mark. Content controls,
    /// smart tags and simple fields are transparent; equations and checkbox controls become text.
    fn linked(&self, n: &'a Node, link: &Option<String>, rev: i32, out: &mut Vec<Item<'a>>, depth: usize) {
        if depth > 500 {
            return;
        }
        for c in &n.children {
            match c.name.as_str() {
                "w:r" => out.push(Item::Run(c, link.clone(), rev)),
                "w:hyperlink" => {
                    let l = c
                        .attr("r:id")
                        .and_then(|id| self.rels.get(id).cloned())
                        .or_else(|| c.attr("w:anchor").map(|a| format!("#{a}")))
                        .or_else(|| link.clone());
                    self.linked(c, &l, rev, out, depth + 1);
                }
                "w:ins" | "w:moveTo" => self.linked(c, link, 1, out, depth + 1),
                "w:del" | "w:moveFrom" => self.linked(c, link, 2, out, depth + 1),
                "w:pPr" | "w:rPr" | "w:sdtPr" => {}
                "m:oMath" | "m:oMathPara" => {
                    let t = omml_text(c);
                    if !t.is_empty() {
                        out.push(Item::Text(t, link.clone(), rev));
                    }
                }
                "w:sdt" => {
                    if let Some(glyph) = checkbox_glyph(c) {
                        // Word writes the glyph as the control's content too; keep one canonical glyph.
                        let content = c.child("w:sdtContent");
                        let text: String = content.map(|x| x.all("w:t").iter().map(|t| t.text.as_str()).collect()).unwrap_or_default();
                        if text.chars().all(|ch| "☐☑☒□■✓✔✗ ".contains(ch)) {
                            out.push(Item::Text(glyph.to_string(), link.clone(), rev));
                        } else {
                            out.push(Item::Text(glyph.to_string(), link.clone(), rev));
                            if let Some(content) = content {
                                self.linked(content, link, rev, out, depth + 1);
                            }
                        }
                    } else {
                        self.linked(c, link, rev, out, depth + 1);
                    }
                }
                _ => self.linked(c, link, rev, out, depth + 1),
            }
        }
    }

    fn para(&mut self, p: &'a Node) {
        let ppr = p.child("w:pPr");
        let style_raw = ppr.and_then(|x| x.child("w:pStyle")).and_then(|x| x.attr("w:val"));
        let sty = style_raw.unwrap_or("").to_lowercase();
        let num_pr = ppr.and_then(|x| x.child("w:numPr"));
        let list = if let Some(np) = num_pr {
            self.list_kind(np.child("w:numId").and_then(|n| n.attr("w:val")), np.child("w:ilvl").and_then(|n| n.attr("w:val")))
        } else if let Some((id, lvl)) = self.style_num.get(&sty).cloned() {
            self.list_kind(Some(&id), lvl.as_deref())
        } else if sty.contains("listbullet") || sty.contains("list bullet") {
            Some(PStyle::Bullet)
        } else if sty.contains("listnumber") || sty.contains("list number") {
            Some(PStyle::Number)
        } else {
            None
        };
        let style = if sty == "title" || sty.starts_with("title_") {
            PStyle::Title
        } else if sty.starts_with("heading1") || sty == "h1" {
            PStyle::H1
        } else if sty == "subtitle" || sty.starts_with("subtitle_") {
            PStyle::Subtitle
        } else if sty.starts_with("heading2") || sty == "h2" {
            PStyle::H2
        } else if sty.starts_with("heading3") || sty == "h3" {
            PStyle::H3
        } else if sty.starts_with("heading4") || sty == "h4" {
            PStyle::H4
        } else if sty.starts_with("heading5") || sty == "h5" {
            PStyle::H5
        } else if sty.starts_with("heading6") || sty == "h6" {
            PStyle::H6
        } else if sty.starts_with("heading") {
            PStyle::H6
        } else if sty.starts_with("htmlpreformatted") || sty == "code" || sty.starts_with("sourcecode") {
            PStyle::Code
        } else if sty.contains("quote") {
            PStyle::Quote
        } else if sty.starts_with("listparagraph_") && list.is_none() {
            PStyle::Body
        } else if let Some(l) = list {
            l
        } else {
            PStyle::Body
        };

        let mut items = Vec::new();
        self.linked(p, &None, 0, &mut items, 0);
        let mut run_list: Vec<Run> = Vec::new();
        let mut break_after = false;
        for item in items {
            let (node, link, rev) = match item {
                Item::Text(t, link, rev) => {
                    if self.rev_visible(rev) && !t.is_empty() {
                        run_list.push(Run { text: t, link, rev: self.rev_out(rev), ..Run::default() });
                    }
                    continue;
                }
                Item::Run(n, link, rev) => (n, link, rev),
            };
            if !self.rev_visible(rev) {
                continue;
            }
            let rpr = node.child("w:rPr");
            let ch = self.looks.char_look(rpr.and_then(|r| r.child("w:rStyle")).and_then(|n| n.attr("w:val")), rpr);
            let mut sb = String::new();
            for c in &node.children {
                match c.name.as_str() {
                    "w:t" | "w:delText" => sb.push_str(&c.text),
                    "w:tab" => sb.push('\t'),
                    "w:br" => {
                        if c.attr("w:type") == Some("page") {
                            if sb.is_empty() && run_list.is_empty() {
                                self.break_next = true;
                            } else {
                                break_after = true;
                            }
                        } else {
                            sb.push('\n');
                        }
                    }
                    "w:cr" => sb.push('\n'),
                    "w:footnoteReference" | "w:endnoteReference" => {
                        let src = if c.name == "w:footnoteReference" { self.foot_src } else { self.end_src };
                        self.notes.push(c.attr("w:id").and_then(|id| src.get(id)).cloned().unwrap_or_default());
                        sb.push_str(&notes::sup(self.notes.len()));
                    }
                    "w:sym" => {
                        if let Some(g) = sym_glyph(c) {
                            sb.push(g);
                        }
                    }
                    _ => {}
                }
            }
            if !sb.is_empty() {
                run_list.push(Run {
                    text: sb,
                    b: ch.bold == Some(true),
                    i: ch.italic == Some(true),
                    u: on(rpr.and_then(|r| r.child("w:u"))),
                    size: ch.size.unwrap_or(0.0),
                    color: ch.color.unwrap_or(0),
                    font: ch.font,
                    strike: on(rpr.and_then(|r| r.child("w:strike"))) || on(rpr.and_then(|r| r.child("w:dstrike"))),
                    hl: highlight_of(rpr),
                    va: match rpr.and_then(|r| r.child("w:vertAlign")).and_then(|n| n.attr("w:val")) {
                        Some("superscript") => 1,
                        Some("subscript") => 2,
                        _ => 0,
                    },
                    link,
                    rev: self.rev_out(rev),
                    u_style: match rpr.and_then(|r| r.child("w:u")).and_then(|n| n.attr("w:val")) {
                        Some("double") => 1,
                        Some("dotted") | Some("dottedHeavy") => 2,
                        Some("wave") | Some("wavyHeavy") | Some("wavyDouble") => 3,
                        Some("dash") | Some("dashedHeavy") | Some("dashLong") => 4,
                        _ => 0,
                    },
                    spacing: f32_of(rpr.and_then(|r| r.child("w:spacing")).and_then(|n| n.attr("w:val"))).unwrap_or(0.0) / 20.0,
                    small_caps: on(rpr.and_then(|r| r.child("w:smallCaps"))),
                });
            }
        }

        let images = self.images_of(p);
        let text_box = self.text_box_of(p);
        let has_text_box = text_box.is_some();
        let sect_pr = ppr.and_then(|x| x.child("w:sectPr"));
        if self.table_depth == 0 {
            if let Some(s) = sect_pr {
                self.section_src.push(s);
            }
        }
        // A paragraph that is only a page break: the break carries to the next paragraph.
        if run_list.is_empty()
            && images.is_empty()
            && text_box.is_none()
            && self.break_next
            && p.all("w:br").iter().any(|b| b.attr("w:type") == Some("page"))
        {
            return;
        }
        let page_break = self.break_next || on(ppr.and_then(|x| x.child("w:pageBreakBefore")));
        let mut first_index: Option<usize> = None;
        let mut last_index: Option<usize> = None;
        let text_emitted = !run_list.is_empty() || (images.is_empty() && text_box.is_none());
        if text_emitted {
            let mut para = Para::new(style, runs::norm(run_list));
            if style == PStyle::Bullet || style == PStyle::Number {
                // No ilvl anywhere (python-docx's List Bullet 2/3 styles carry only a numId): the level
                // is the style name's digit.
                let suffix = ["listbullet", "listnumber", "list"].iter().find_map(|pre| {
                    sty.strip_prefix(pre)
                        .and_then(|rest| rest.strip_suffix(|c: char| ('2'..='9').contains(&c)).map(|_| rest))
                        .and_then(|rest| rest.chars().last())
                        .and_then(|c| c.to_digit(10))
                        .map(|d| d as i32 - 1)
                        .filter(|_| sty.len() == pre.len() + 1)
                });
                para.level = num_pr
                    .and_then(|np| np.child("w:ilvl"))
                    .and_then(|n| i32_of(n.attr("w:val")))
                    .or_else(|| self.style_num.get(&sty).and_then(|(_, lvl)| i32_of(lvl.as_deref())))
                    .or(suffix)
                    .unwrap_or(0)
                    .clamp(0, lists::MAX);
            }
            para.style_id = style_raw.map(|s| self.looks.remap_id(s)).or_else(|| self.looks.default_id.as_deref().map(|s| self.looks.remap_id(s)));
            let look = self.looks.look(style_raw.or(self.looks.default_id.as_deref()));
            para.align = ppr
                .and_then(|x| x.child("w:jc"))
                .and_then(|n| n.attr("w:val"))
                .map(jc)
                .or_else(|| if look.align >= 0 { Some(look.align) } else { None })
                .unwrap_or(0);
            if let Some(sp) = ppr.and_then(|x| x.child("w:spacing")) {
                if let Some(v) = f32_of(sp.attr("w:before")) {
                    para.before = Some(v / 20.0);
                }
                if let Some(v) = f32_of(sp.attr("w:after")) {
                    para.after = Some(v / 20.0);
                }
                if matches!(sp.attr("w:lineRule"), None | Some("auto")) {
                    if let Some(v) = f32_of(sp.attr("w:line")) {
                        para.line = Some((v / 240.0).clamp(0.8, 3.0));
                    }
                }
            }
            if let Some(ind) = ppr.and_then(|x| x.child("w:ind")) {
                if let Some(v) = f32_of(ind.attr("w:left").or_else(|| ind.attr("w:start"))) {
                    para.indent = v / 20.0;
                }
                if let Some(v) = f32_of(ind.attr("w:firstLine")) {
                    para.first_line = v / 20.0;
                }
                if let Some(v) = f32_of(ind.attr("w:hanging")) {
                    para.first_line = -v / 20.0;
                }
            }
            if page_break {
                para.page_break = true;
                self.break_next = false;
            }
            if ppr.and_then(|x| x.child("w:framePr")).and_then(|n| n.attr("w:dropCap")).is_some_and(|v| v != "none") {
                para.drop_cap = true;
            }
            first_index = Some(self.out.len());
            last_index = first_index;
            self.out.push(para);
        }
        if let Some(tb) = text_box {
            let mut para = Para::default();
            para.text_box = Some(tb);
            if first_index.is_none() && page_break {
                para.page_break = true;
                self.break_next = false;
            }
            if first_index.is_none() {
                first_index = Some(self.out.len());
            }
            last_index = Some(self.out.len());
            self.out.push(para);
        }
        // A small inline picture before the text (a coloured square before "PROPOSAL") stays on the text's line as the
        // paragraph's mark, as Word shows it, and is not split off into a picture block.
        let mut images = images;
        if images.len() == 1 && text_emitted && !has_text_box && picture_first(p) {
            if let Some(t) = first_index {
                let im = &images[0];
                let cx = im.frac * TEXT_WIDTH_EMU;
                let cy = cx / image_aspect(im).max(0.05);
                if im.wrap == 0 && im.ready() && cx <= MARK_MAX_EMU && cy <= MARK_MAX_EMU && self.out[t].image.is_none() {
                    self.out[t].mark = images.pop();
                }
            }
        }
        if !images.is_empty() {
            // A picture-only paragraph that may lose its pictures on the platform gets a stand-in empty
            // paragraph (kept only when none of the pictures is shown); with text, the text paragraph
            // is what remains, as in Kotlin.
            if !text_emitted && images.iter().any(|im| !im.ready()) {
                let mut stand = Para::new(style, Vec::new());
                stand.stand_in = true;
                stand.style_id = style_raw.map(|s| self.looks.remap_id(s));
                stand.page_break = page_break;
                self.out.push(stand);
            }
            // A picture before the text of its paragraph (a mark before a label) comes first, and every picture takes the
            // paragraph's alignment, as Word lays it out.
            let align = ppr.and_then(|x| x.child("w:jc")).and_then(|n| n.attr("w:val")).map(jc).unwrap_or(0);
            for (k, im) in images.into_iter().enumerate() {
                let mut para = Para::default();
                para.image = Some(im);
                para.align = align;
                if k == 0 && first_index.is_none() && page_break {
                    para.page_break = true;
                    self.break_next = false;
                }
                if first_index.is_none() {
                    first_index = Some(self.out.len());
                }
                last_index = Some(self.out.len());
                self.out.push(para);
            }
        }
        if let (Some(t), true) = (first_index.filter(|_| text_emitted && !has_text_box), picture_first(p)) {
            let n = self.out.len() - t - 1;
            if n > 0 && self.out.len() > t + 1 && self.out[t + 1..].iter().all(|q| q.image.is_some()) {
                let page_break = std::mem::take(&mut self.out[t].page_break);
                self.out[t..].rotate_right(n);
                self.out[t].page_break = page_break;
            }
        }
        if sect_pr.is_some() && self.table_depth == 0 {
            if let Some(i) = last_index.or_else(|| self.out.len().checked_sub(1)) {
                self.out[i].section_break = true;
            }
        }
        if let Some(i) = first_index {
            self.para_of.insert(p as *const Node as usize, i);
        }
        for bm in p.all("w:bookmarkStart") {
            if let Some(name) = bm.attr("w:name").filter(|n| !n.starts_with('_')) {
                self.bookmark_src.push((name.to_string(), p as *const Node as usize));
            }
        }
        if break_after {
            self.break_next = true;
        }
    }

    /// The pictures of a paragraph (each `a:blip`), with crop, rotation and wrap.
    fn images_of(&self, p: &'a Node) -> Vec<Image> {
        struct Cand<'a> {
            embed: &'a str,
            rev: i32,
            container: Option<&'a Node>,
        }
        fn collect<'a>(n: &'a Node, rev: i32, container: Option<&'a Node>, out: &mut Vec<Cand<'a>>, depth: usize) {
            if depth > 500 {
                return;
            }
            for c in &n.children {
                match c.name.as_str() {
                    "mc:Fallback" | "w:txbxContent" | "w:pPr" => {}
                    "w:ins" | "w:moveTo" => collect(c, 1, container, out, depth + 1),
                    "w:del" | "w:moveFrom" => collect(c, 2, container, out, depth + 1),
                    "wp:inline" | "wp:anchor" => collect(c, rev, Some(c), out, depth + 1),
                    "a:blip" => {
                        if let Some(embed) = c.attr("r:embed") {
                            out.push(Cand { embed, rev, container });
                        }
                        collect(c, rev, container, out, depth + 1);
                    }
                    _ => collect(c, rev, container, out, depth + 1),
                }
            }
        }
        let mut cands = Vec::new();
        collect(p, 0, None, &mut cands, 0);
        let mut images = Vec::new();
        for cand in cands {
            if !self.rev_visible(cand.rev) {
                continue;
            }
            let Some(target) = self.rels.get(cand.embed) else { continue };
            let Some(bytes) = part_bytes(self.z, target) else { continue };
            let cx = cand
                .container
                .and_then(|c| c.child("wp:extent"))
                .or_else(|| p.all("wp:extent").into_iter().next())
                .and_then(|e| e.attr("cx"))
                .and_then(|v| v.parse::<f32>().ok());
            // A small mark or icon keeps its own size: only a picture wider than the text is made smaller.
            let frac = cx.map(|cx| (cx / TEXT_WIDTH_EMU).clamp(0.01, 1.0)).unwrap_or(0.6);
            let mut im = match Image::from_raw(bytes.to_vec(), frac) {
                Some(im) => im,
                None => Image {
                    bytes: bytes.to_vec(),
                    ext: String::new(),
                    w: 0,
                    h: 0,
                    frac,
                    crop_l: 0.0,
                    crop_t: 0.0,
                    crop_r: 0.0,
                    crop_b: 0.0,
                    rotation: 0,
                    wrap: 0,
                },
            };
            let scope = cand.container.unwrap_or(p);
            if let Some(sr) = scope.all("a:srcRect").into_iter().next() {
                let f = |a: &str| (f32_of(sr.attr(a)).unwrap_or(0.0) / 100_000.0).clamp(0.0, 0.9);
                im.crop_l = f("l");
                im.crop_t = f("t");
                im.crop_r = f("r");
                im.crop_b = f("b");
            }
            if let Some(rot) = scope.all("a:xfrm").into_iter().next().and_then(|x| x.attr("rot")).and_then(|v| v.parse::<i64>().ok()) {
                im.rotation = (((rot / 60_000) % 360 + 360) % 360) as i32;
            }
            if let Some(anchor) = cand.container.filter(|c| c.name == "wp:anchor") {
                im.wrap = if anchor.attr("behindDoc") == Some("1") {
                    3
                } else if anchor.child("wp:wrapNone").is_some() {
                    4
                } else if anchor.child("wp:wrapSquare").and_then(|w| w.attr("wrapText")) == Some("right") {
                    1
                } else if anchor.child("wp:wrapSquare").and_then(|w| w.attr("wrapText")) == Some("left") {
                    2
                } else {
                    1
                };
            }
            images.push(im);
        }
        images
    }

    /// A text box / shape in a paragraph: its text (paragraphs joined) and shape kind.
    fn text_box_of(&self, p: &'a Node) -> Option<TextBox> {
        fn find<'a>(n: &'a Node, rev: i32, container: Option<&'a Node>, depth: usize) -> Option<(&'a Node, i32, Option<&'a Node>)> {
            if depth > 500 {
                return None;
            }
            for c in &n.children {
                let found = match c.name.as_str() {
                    "mc:Fallback" | "w:pPr" => None,
                    "w:txbxContent" => Some((c, rev, container)),
                    "w:ins" | "w:moveTo" => find(c, 1, container, depth + 1),
                    "w:del" | "w:moveFrom" => find(c, 2, container, depth + 1),
                    "wp:inline" | "wp:anchor" => find(c, rev, Some(c), depth + 1),
                    _ => find(c, rev, container, depth + 1),
                };
                if found.is_some() {
                    return found;
                }
            }
            None
        }
        let (tx, rev, container) = find(p, 0, None, 0)?;
        if !self.rev_visible(rev) {
            return None;
        }
        let text = tx
            .all("w:p")
            .iter()
            .map(|q| q.all("w:t").iter().map(|t| t.text.as_str()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        let text = trim(&text).to_string();
        let scope = container.unwrap_or(p);
        let geom = scope.all("a:prstGeom").into_iter().next().and_then(|g| g.attr("prst")).unwrap_or("");
        let shape = if geom.contains("ellipse") || geom.contains("oval") {
            2
        } else if geom.contains("round") {
            1
        } else if geom == "line" {
            3
        } else {
            0
        };
        let fill = scope
            .all("a:solidFill")
            .into_iter()
            .next()
            .and_then(|f| f.child("a:srgbClr"))
            .and_then(|c| c.attr("val"))
            .map(hex_color)
            .unwrap_or(0);
        if text.is_empty() && shape != 3 {
            None
        } else {
            Some(TextBox { text, shape, fill })
        }
    }

    fn table(&mut self, t: &'a Node) {
        let start = self.out.len();
        let keep_break = self.break_next;
        self.table_depth += 1;
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut rich: Vec<((u32, u32), Vec<Para>)> = Vec::new();
        let mut grid_ends: Vec<usize> = Vec::new();
        for (r, tr) in t.kids("w:tr").enumerate() {
            let mut row: Vec<String> = Vec::new();
            let mut c = 0usize;
            for tc in tr.kids("w:tc") {
                let gs = tc
                    .child("w:tcPr")
                    .and_then(|x| x.child("w:gridSpan"))
                    .and_then(|n| i32_of(n.attr("w:val")))
                    .unwrap_or(1)
                    .clamp(1, MAX_SPAN) as usize;
                let n0 = self.out.len();
                self.in_cell(tc, 0);
                let ps: Vec<Para> = self.out.drain(n0..).collect();
                if ps.iter().any(|p| p.image.is_none() && !p.text().is_empty()) {
                    rich.push(((r as u32, c as u32), ps.clone()));
                }
                while row.len() <= c {
                    row.push(String::new());
                }
                row[c] = rich_text(&ps);
                c += gs;
            }
            grid_ends.push(c);
            rows.push(row);
        }
        self.table_depth -= 1;
        self.break_next = keep_break;
        let cols = grid_ends.iter().copied().max().unwrap_or(0);
        if rows.is_empty() || cols == 0 {
            return;
        }
        for row in &mut rows {
            row.resize(cols, String::new());
        }
        // Lines: the table's own borders (or a "Grid" table style), unless every cell turns all four
        // of its sides off.
        fn visible(side: Option<&Node>) -> bool {
            side.is_some_and(|s| !matches!(s.attr("w:val"), Some("nil") | Some("none")) && s.attr("w:sz") != Some("0"))
        }
        let tbl_pr = t.child("w:tblPr");
        let table_lines = match tbl_pr.and_then(|x| x.child("w:tblBorders")) {
            Some(b) => b.children.iter().any(|s| visible(Some(s))),
            None => tbl_pr
                .and_then(|x| x.child("w:tblStyle"))
                .and_then(|n| n.attr("w:val"))
                .is_some_and(|v| v.to_lowercase().contains("grid")),
        };
        let tcs: Vec<&Node> = t.kids("w:tr").flat_map(|tr| tr.kids("w:tc")).collect();
        let cells_off = !tcs.is_empty()
            && tcs.iter().all(|tc| {
                tc.child("w:tcPr").and_then(|x| x.child("w:tcBorders")).is_some_and(|b| {
                    ["w:top", "w:left", "w:bottom", "w:right"].iter().all(|side| !visible(b.child(side)))
                })
            });
        let widths: Option<Vec<f32>> = t
            .child("w:tblGrid")
            .map(|g| g.kids("w:gridCol").filter_map(|c| f32_of(c.attr("w:w"))).collect());
        // Merges and cell properties: gridSpan / vMerge, shading, padding, border style, header row,
        // text direction.
        let mut spans: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
        let mut shading: Vec<((u32, u32), i32)> = Vec::new();
        let mut text_dir: Vec<((u32, u32), i32)> = Vec::new();
        let mut repeat_header = false;
        let mut cell_pad: Option<f32> = None;
        // The row of the merge or span that starts at each column, while it can still grow down.
        let mut merge_top: HashMap<usize, usize> = HashMap::new();
        for (r, tr) in t.kids("w:tr").enumerate() {
            if on(tr.child("w:trPr").and_then(|x| x.child("w:tblHeader"))) {
                repeat_header = true;
            }
            let mut c = 0usize;
            for tc in tr.kids("w:tc") {
                let tc_pr = tc.child("w:tcPr");
                let gs = tc_pr
                    .and_then(|x| x.child("w:gridSpan"))
                    .and_then(|n| i32_of(n.attr("w:val")))
                    .unwrap_or(1)
                    .clamp(1, MAX_SPAN) as usize;
                let vm = tc_pr.and_then(|x| x.child("w:vMerge"));
                if vm.is_some_and(|v| v.attr("w:val") != Some("restart")) {
                    // Covered by the merge above: grow its row span. The merge that is open in this column is kept by
                    // column, so a long merge is not looked for again row by row (20,000 rows took 6 s).
                    if let Some(&sr) = merge_top.get(&c) {
                        if let Some(s) = spans.get_mut(&(sr as u32, c as u32)) {
                            s.0 = (r - sr + 1) as u32;
                        }
                    }
                } else {
                    merge_top.remove(&c);
                    if gs > 1 || vm.is_some() {
                        spans.insert((r as u32, c as u32), (1, gs as u32));
                        merge_top.insert(c, r);
                    }
                }
                if let Some(fill) = tc_pr.and_then(|x| x.child("w:shd")).and_then(|n| n.attr("w:fill")) {
                    let color = hex_color(fill);
                    if color != 0 {
                        shading.push(((r as u32, c as u32), color));
                    }
                }
                if let Some(d) = tc_pr.and_then(|x| x.child("w:textDirection")).and_then(|n| n.attr("w:val")) {
                    let dir = match d {
                        "btLr" => 1,
                        "tbRl" => 2,
                        _ => 0,
                    };
                    if dir != 0 {
                        text_dir.push(((r as u32, c as u32), dir));
                    }
                }
                if let Some(w) = tc_pr
                    .and_then(|x| x.child("w:tcMar"))
                    .and_then(|x| x.child("w:left"))
                    .and_then(|n| f32_of(n.attr("w:w")))
                {
                    cell_pad = Some(w / 20.0);
                }
                c += gs;
            }
        }
        if let Some(w) = tbl_pr
            .and_then(|x| x.child("w:tblCellMar"))
            .and_then(|x| x.child("w:left"))
            .and_then(|n| f32_of(n.attr("w:w")))
        {
            cell_pad = Some(w / 20.0);
        }
        let border_val = tbl_pr.and_then(|x| x.child("w:tblBorders")).and_then(|b| b.child("w:top")).and_then(|n| n.attr("w:val"));
        // Each line as the file draws it (the Virek kit: a dark top rule, light lines inside, no outer sides).
        let lines: Vec<Edge> = match tbl_pr.and_then(|x| x.child("w:tblBorders")) {
            Some(b) if !cells_off => [("w:top", "w:top"), ("w:left", "w:start"), ("w:bottom", "w:bottom"), ("w:right", "w:end"), ("w:insideH", "w:insideH"), ("w:insideV", "w:insideV")]
                .iter()
                .map(|(a, alt)| {
                    let side = b.child(a).or_else(|| b.child(alt));
                    if !visible(side) {
                        return Edge::default();
                    }
                    let side = side.unwrap();
                    let eighths = f32_of(side.attr("w:sz")).unwrap_or(4.0);
                    Edge { width: (eighths / 8.0).clamp(0.25, 6.0), color: side.attr("w:color").map(hex_color).unwrap_or(0) }
                })
                .collect(),
            _ => Vec::new(),
        };
        let mut table = Table::new(rows, table_lines && !cells_off, widths);
        table.lines = lines;
        table.rich = rich;
        table.spans = spans.into_iter().filter(|(_, s)| s.0 > 1 || s.1 > 1).collect();
        table.spans.sort();
        table.fit_spans();
        table.shading = shading;
        table.text_dir = text_dir;
        table.repeat_header = repeat_header;
        if let Some(pad) = cell_pad {
            table.cell_pad = pad;
        }
        table.border_style = match border_val {
            Some("double") => 1,
            Some("dashed") | Some("dashSmallGap") => 2,
            Some("dotted") => 3,
            Some("single") => {
                let sz = tbl_pr
                    .and_then(|x| x.child("w:tblBorders"))
                    .and_then(|b| b.child("w:top"))
                    .and_then(|n| i32_of(n.attr("w:sz")))
                    .unwrap_or(4);
                if sz >= 12 {
                    4
                } else {
                    0
                }
            }
            _ => 0,
        };
        let mut para = Para::default();
        para.table = Some(table);
        let table_index = self.out.len();
        self.out.push(para);
        // Comments and bookmarks anchored inside the table belong to the table block.
        for idx in self.para_of.values_mut() {
            if *idx >= start && *idx != table_index {
                *idx = table_index;
            }
        }
    }

    /// Paragraphs anywhere in a cell: directly, in content controls (w:sdt) or in a nested table.
    fn in_cell(&mut self, n: &'a Node, depth: usize) {
        if depth > 500 {
            return;
        }
        for k in &n.children {
            match k.name.as_str() {
                "w:p" => self.para(k),
                "w:tcPr" | "w:tblPr" | "w:trPr" | "w:sdtPr" | "mc:Fallback" => {}
                _ => self.in_cell(k, depth + 1),
            }
        }
    }
}

/// Word's named highlight colours, and a cell-style shading behind the text.
fn highlight_of(rpr: Option<&Node>) -> i32 {
    const HIGHLIGHTS: &[(&str, u32)] = &[
        ("yellow", 0xFFFFFF00),
        ("green", 0xFF00FF00),
        ("cyan", 0xFF00FFFF),
        ("magenta", 0xFFFF00FF),
        ("blue", 0xFF0000FF),
        ("red", 0xFFFF0000),
        ("darkBlue", 0xFF000080),
        ("darkCyan", 0xFF008080),
        ("darkGreen", 0xFF008000),
        ("darkMagenta", 0xFF800080),
        ("darkRed", 0xFF800000),
        ("darkYellow", 0xFF808000),
        ("darkGray", 0xFF808080),
        ("lightGray", 0xFFC0C0C0),
        ("black", 0xFF000000),
        ("white", 0xFFFFFFFF),
    ];
    if let Some(v) = rpr.and_then(|r| r.child("w:highlight")).and_then(|n| n.attr("w:val")) {
        if let Some((_, c)) = HIGHLIGHTS.iter().find(|(name, _)| *name == v) {
            return *c as i32;
        }
    }
    rpr.and_then(|r| r.child("w:shd")).and_then(|n| n.attr("w:fill")).map(hex_color).unwrap_or(0)
}

/// The glyph of a checkbox content control (w14:checkbox in w:sdtPr), if this control is one.
fn checkbox_glyph(sdt: &Node) -> Option<char> {
    let pr = sdt.child("w:sdtPr")?;
    let cb = pr.children.iter().find(|c| c.name == "w14:checkbox" || c.name == "w:checkbox")?;
    let checked = cb
        .children
        .iter()
        .find(|c| c.name == "w14:checked" || c.name == "w:checked")
        .and_then(|c| c.attr("w14:val").or_else(|| c.attr("w:val")))
        .is_some_and(|v| v == "1" || v == "true" || v == "on");
    Some(if checked { '☑' } else { '☐' })
}

/// A symbol-font character (w:sym) as the glyph it shows, for the common checkbox/bullet codes.
fn sym_glyph(n: &Node) -> Option<char> {
    let code = n.attr("w:char")?;
    let v = u32::from_str_radix(code, 16).ok()?;
    match v {
        0xF0FE | 0xFE => Some('☑'),
        0xF0A8 | 0xA8 => Some('☐'),
        0xF0FC | 0xFC => Some('✓'),
        0xF0FB | 0xFB => Some('✗'),
        0xF0A7 | 0xA7 => Some('▪'),
        0xF0B7 | 0xB7 => Some('•'),
        _ => char::from_u32(v & 0xFF).filter(|c| !c.is_control()),
    }
}

/// Office Math as plain text: runs in order, fractions as a/b, scripts with ^ and _, roots with √,
/// delimiters kept, matrix rows separated by "; ". Property elements (m:*Pr) contribute nothing.
fn omml_text(n: &Node) -> String {
    fn kids(n: &Node, depth: usize) -> String {
        n.children.iter().map(|c| node(c, depth + 1)).collect()
    }
    fn child(n: &Node, name: &str, depth: usize) -> String {
        n.child(name).map(|c| kids(c, depth)).unwrap_or_default()
    }
    fn node(n: &Node, depth: usize) -> String {
        if depth > 200 {
            return String::new();
        }
        let local = n.name.rsplit(':').next().unwrap_or("");
        if local.ends_with("Pr") {
            return String::new();
        }
        match n.name.as_str() {
            "m:t" | "w:t" => n.text.clone(),
            "m:f" => {
                let num = child(n, "m:num", depth);
                let den = child(n, "m:den", depth);
                let wrap = |s: &str| {
                    if s.chars().count() > 1 && !s.starts_with('(') {
                        format!("({s})")
                    } else {
                        s.to_string()
                    }
                };
                format!("{}/{}", wrap(&num), wrap(&den))
            }
            "m:sSup" => format!("{}^{}", child(n, "m:e", depth), child(n, "m:sup", depth)),
            "m:sSub" => format!("{}_{}", child(n, "m:e", depth), child(n, "m:sub", depth)),
            "m:sSubSup" => format!("{}_{}^{}", child(n, "m:e", depth), child(n, "m:sub", depth), child(n, "m:sup", depth)),
            "m:sPre" => format!("{}_{}^{}", child(n, "m:e", depth), child(n, "m:sub", depth), child(n, "m:sup", depth)),
            "m:rad" => {
                let deg = child(n, "m:deg", depth);
                if deg.is_empty() {
                    format!("√({})", child(n, "m:e", depth))
                } else {
                    format!("√[{deg}]({})", child(n, "m:e", depth))
                }
            }
            "m:d" => {
                let pr = n.child("m:dPr");
                let beg = pr.and_then(|p| p.child("m:begChr")).and_then(|c| c.attr("m:val")).unwrap_or("(");
                let end = pr.and_then(|p| p.child("m:endChr")).and_then(|c| c.attr("m:val")).unwrap_or(")");
                let sep = pr.and_then(|p| p.child("m:sepChr")).and_then(|c| c.attr("m:val")).unwrap_or("|");
                let parts: Vec<String> = n.kids("m:e").map(|e| kids(e, depth)).collect();
                format!("{beg}{}{end}", parts.join(sep))
            }
            "m:nary" => {
                let chr = n
                    .child("m:naryPr")
                    .and_then(|p| p.child("m:chr"))
                    .and_then(|c| c.attr("m:val"))
                    .unwrap_or("∫");
                let sub = child(n, "m:sub", depth);
                let sup = child(n, "m:sup", depth);
                let mut s = chr.to_string();
                if !sub.is_empty() {
                    s.push_str(&format!("_{sub}"));
                }
                if !sup.is_empty() {
                    s.push_str(&format!("^{sup}"));
                }
                s.push_str(&child(n, "m:e", depth));
                s
            }
            "m:m" => n
                .kids("m:mr")
                .map(|row| row.kids("m:e").map(|e| kids(e, depth)).collect::<Vec<_>>().join(" "))
                .collect::<Vec<_>>()
                .join("; "),
            "m:eqArr" => n.kids("m:e").map(|e| kids(e, depth)).collect::<Vec<_>>().join("; "),
            "m:limLow" => format!("{}_{}", child(n, "m:e", depth), child(n, "m:lim", depth)),
            "m:limUpp" => format!("{}^{}", child(n, "m:e", depth), child(n, "m:lim", depth)),
            "m:func" => format!("{}{}", child(n, "m:fName", depth), child(n, "m:e", depth)),
            "m:acc" => {
                let chr = n
                    .child("m:accPr")
                    .and_then(|p| p.child("m:chr"))
                    .and_then(|c| c.attr("m:val"))
                    .unwrap_or("");
                format!("{}{}", child(n, "m:e", depth), chr)
            }
            "m:bar" => child(n, "m:e", depth),
            "m:groupChr" => child(n, "m:e", depth),
            "m:borderBox" | "m:box" | "m:phant" => child(n, "m:e", depth),
            _ => kids(n, depth),
        }
    }
    kids(n, 0)
}

// ------------------------------------------------------------------ writing

fn std_id(s: PStyle) -> &'static str {
    match s {
        PStyle::Body => "Normal",
        PStyle::Title => "Title",
        PStyle::H1 => "Heading1",
        PStyle::H2 => "Heading2",
        PStyle::H3 => "Heading3",
        PStyle::Subtitle => "Subtitle",
        PStyle::H4 => "Heading4",
        PStyle::H5 => "Heading5",
        PStyle::H6 => "Heading6",
        PStyle::Code => "HTMLPreformatted",
        PStyle::Quote => "Quote",
        PStyle::Bullet | PStyle::Number => "ListParagraph",
    }
}

fn std_name(id: &str) -> &'static str {
    match id {
        "Title" => "Title",
        "Heading1" => "heading 1",
        "Heading2" => "heading 2",
        "Heading3" => "heading 3",
        "Subtitle" => "Subtitle",
        "Heading4" => "heading 4",
        "Heading5" => "heading 5",
        "Heading6" => "heading 6",
        "HTMLPreformatted" => "HTML Preformatted",
        "Quote" => "Quote",
        "ListParagraph" => "List Paragraph",
        "Caption" => "Caption",
        _ => "Normal",
    }
}

/// A custom style's id in the file (the model keeps it under `VofficeCustom:`).
fn custom_id(id: &str) -> String {
    let rest = id.strip_prefix(CUSTOM_PREFIX).unwrap_or(id);
    format!("VofficeCustom_{}", rest.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect::<String>())
}

/// The style a paragraph is saved with: the file's own style while it still has that look, else the
/// standard one for its app style.
fn style_id_for(m: &Doc, p: &Para) -> String {
    if let Some(own) = &p.style_id {
        if own.starts_with(CUSTOM_PREFIX) {
            return custom_id(own);
        }
        if own == CAPTION_ID {
            return "Caption".to_string();
        }
    }
    let std = std_id(p.style);
    let Some(own) = &p.style_id else {
        return std.to_string();
    };
    if m.looks.id(own).is_none() || PStyle::ALL.iter().any(|&s| std_id(s) == own) {
        return std.to_string();
    }
    // Body text keeps the file's own style; headings, titles, quotes and lists get the standard id as a
    // prefix ("Heading1_P2"), so the exact look is kept and Word / this app still read the kind.
    if p.style == PStyle::Body {
        own.clone()
    } else {
        format!("{std}_{own}")
    }
}

/// One paragraph style with every property of its look written out.
fn style_xml(id: &str, name: &str, l: &Look, default: bool) -> String {
    let mut sb = format!(
        "<w:style w:type=\"paragraph\"{} w:styleId=\"{}\"><w:name w:val=\"{}\"/>",
        if default { " w:default=\"1\"" } else { "" },
        esc(id),
        esc(name)
    );
    if !default {
        sb.push_str("<w:basedOn w:val=\"Normal\"/>");
    }
    sb.push_str(&format!(
        "<w:qFormat/><w:pPr><w:spacing w:before=\"{}\" w:after=\"{}\" w:line=\"{}\" w:lineRule=\"auto\"/>",
        round(l.before * 20.0),
        round(l.after * 20.0),
        round(l.line * 240.0)
    ));
    if l.contextual {
        sb.push_str("<w:contextualSpacing/>");
    }
    if l.rule_below != 0 {
        sb.push_str(&format!("<w:pBdr><w:bottom w:val=\"single\" w:sz=\"8\" w:space=\"4\" w:color=\"{}\"/></w:pBdr>", hex(l.rule_below)));
    }
    match l.align {
        1 => sb.push_str("<w:jc w:val=\"center\"/>"),
        2 => sb.push_str("<w:jc w:val=\"right\"/>"),
        3 => sb.push_str("<w:jc w:val=\"both\"/>"),
        _ => {}
    }
    sb.push_str(&format!(
        "</w:pPr><w:rPr><w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\" w:cs=\"{0}\"/>",
        esc(&l.font)
    ));
    sb.push_str(if l.bold { "<w:b/>" } else { "<w:b w:val=\"0\"/>" });
    sb.push_str(if l.italic { "<w:i/>" } else { "<w:i w:val=\"0\"/>" });
    sb.push_str(&format!(
        "<w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/></w:rPr></w:style>",
        if l.color != 0 { hex(l.color) } else { "auto".to_string() },
        round(l.size_pt * 2.0),
        round(l.size_pt * 2.0)
    ));
    sb
}

fn styles_xml(m: &Doc) -> String {
    let lk = &m.looks;
    let body = lk.body();
    let mut sb = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    );
    sb.push_str(&format!(
        "<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\" w:cs=\"{0}\"/><w:sz w:val=\"{1}\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr/></w:pPrDefault></w:docDefaults>",
        esc(&body.font),
        round(body.size_pt * 2.0)
    ));
    let mut written: HashSet<String> = HashSet::new();
    // The standard styles, in the Kotlin writer's order (ListParagraph once, with the bullet look).
    for s in [
        PStyle::Body,
        PStyle::Title,
        PStyle::H1,
        PStyle::H2,
        PStyle::H3,
        PStyle::Subtitle,
        PStyle::H4,
        PStyle::H5,
        PStyle::H6,
        PStyle::Code,
        PStyle::Quote,
        PStyle::Bullet,
        PStyle::Number,
    ] {
        let id = std_id(s);
        if written.insert(id.to_string()) {
            let look = lk.style(s).cloned().unwrap_or_else(|| body.clone());
            sb.push_str(&style_xml(id, std_name(id), &look, id == "Normal"));
        }
    }
    // Custom styles and the caption style, with their looks.
    for (id, l) in &lk.by_id {
        if id.starts_with(CUSTOM_PREFIX) && written.insert(custom_id(id)) {
            sb.push_str(&style_xml(&custom_id(id), id.strip_prefix(CUSTOM_PREFIX).unwrap_or(id), l, false));
        }
    }
    let all_paras: Vec<&Para> = m
        .paras
        .iter()
        .chain(m.paras.iter().filter_map(|p| p.table.as_ref()).flat_map(|t| t.rich.iter().flat_map(|(_, ps)| ps.iter())))
        .collect();
    if all_paras.iter().any(|p| p.style_id.as_deref() == Some(CAPTION_ID)) && written.insert("Caption".to_string()) {
        let look = lk.id(CAPTION_ID).cloned().unwrap_or(Look { size_pt: 10.0, italic: true, align: 1, ..body.clone() });
        sb.push_str(&style_xml("Caption", "Caption", &look, false));
    }
    // The file's own styles that paragraphs still use (Subtitle, Intense Quote...), with their looks.
    for p in all_paras {
        let Some(own) = &p.style_id else { continue };
        let Some(l) = lk.id(own) else { continue };
        let id = style_id_for(m, p);
        if !PStyle::ALL.iter().any(|&s| std_id(s) == id) && written.insert(id.clone()) {
            let name = if id == *own {
                own.clone()
            } else {
                format!("{} ({})", std_name(std_id(p.style)), own)
            };
            sb.push_str(&style_xml(&id, &name, l, false));
        }
    }
    sb.push_str("</w:styles>");
    sb
}

fn run_xml(r: &Run) -> String {
    let mut pr = String::new();
    if let Some(f) = &r.font {
        pr.push_str(&format!("<w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\" w:cs=\"{0}\"/>", esc(f)));
    }
    if r.b {
        pr.push_str("<w:b/>");
    }
    if r.i {
        pr.push_str("<w:i/>");
    }
    if r.strike {
        pr.push_str("<w:strike/>");
    }
    if r.color != 0 {
        pr.push_str(&format!("<w:color w:val=\"{}\"/>", hex(r.color)));
    }
    if r.size > 0.0 {
        pr.push_str(&format!("<w:sz w:val=\"{0}\"/><w:szCs w:val=\"{0}\"/>", (r.size * 2.0) as i32));
    }
    if r.u {
        pr.push_str(&format!("<w:u w:val=\"{}\"/>", ["single", "double", "dotted", "wave", "dash"][r.u_style.clamp(0, 4) as usize]));
    }
    if r.spacing != 0.0 {
        pr.push_str(&format!("<w:spacing w:val=\"{}\"/>", round(r.spacing * 20.0)));
    }
    if r.small_caps {
        pr.push_str("<w:smallCaps/>");
    }
    if r.hl != 0 {
        pr.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(r.hl)));
    }
    if r.va != 0 {
        pr.push_str(&format!("<w:vertAlign w:val=\"{}\"/>", if r.va == 1 { "superscript" } else { "subscript" }));
    }
    let mut body = String::new();
    let parts: Vec<&str> = r.text.split('\n').collect();
    for (k, line) in parts.iter().enumerate() {
        for (t, seg) in line.split('\t').enumerate() {
            if t > 0 {
                body.push_str("<w:tab/>");
            }
            if !seg.is_empty() {
                body.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", esc(seg)));
            }
        }
        if k + 1 < parts.len() {
            body.push_str("<w:br/>");
        }
    }
    format!("<w:r><w:rPr>{pr}</w:rPr>{body}</w:r>")
}

/// A run whose footnote marks (¹, ²...) of notes 1..`notes` become footnote references.
fn marked_runs_xml(r: &Run, notes_count: usize) -> String {
    notes::split(&r.text, notes_count)
        .iter()
        .map(|(t, n)| {
            if *n != 0 {
                format!("<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteReference w:id=\"{n}\"/></w:r>")
            } else if t.is_empty() {
                String::new()
            } else {
                run_xml(&Run { text: t.clone(), ..r.clone() })
            }
        })
        .collect()
}

/// A run whose «Field» placeholders are written as MERGEFIELD fields (showing «Field», as Word does).
fn field_runs_xml(r: &Run) -> String {
    if !r.text.contains('«') {
        return run_xml(r);
    }
    // MailMerge.FIELD = «([^«»\n]{1,64})»
    let mut matches: Vec<(usize, usize, String)> = Vec::new();
    let bytes = r.text.as_bytes();
    let mut i = 0;
    while i < r.text.len() {
        if r.text[i..].starts_with('«') {
            let start = i;
            let inner_start = i + '«'.len_utf8();
            let mut j = inner_start;
            let mut count = 0usize;
            let mut ok = false;
            while j < r.text.len() {
                let ch = r.text[j..].chars().next().unwrap();
                if ch == '»' {
                    ok = (1..=64).contains(&count);
                    break;
                }
                if ch == '«' || ch == '\n' || count >= 64 {
                    break;
                }
                count += 1;
                j += ch.len_utf8();
            }
            if ok {
                matches.push((start, j + '»'.len_utf8(), r.text[inner_start..j].to_string()));
                i = j + '»'.len_utf8();
                continue;
            }
        }
        i += r.text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        let _ = bytes;
    }
    if matches.is_empty() {
        return run_xml(r);
    }
    let mut sb = String::new();
    let mut at = 0;
    for (start, end, name) in matches {
        if start > at {
            sb.push_str(&run_xml(&Run { text: r.text[at..start].to_string(), ..r.clone() }));
        }
        let name = trim(&name);
        let q = if name.contains(' ') {
            format!("&quot;{}&quot;", esc(name).replace('"', "&quot;"))
        } else {
            esc(name).replace('"', "&quot;")
        };
        sb.push_str(&format!(
            "<w:fldSimple w:instr=\" MERGEFIELD {q} \\* MERGEFORMAT \">{}</w:fldSimple>",
            run_xml(&Run { text: r.text[start..end].to_string(), ..r.clone() })
        ));
        at = end;
    }
    if at < r.text.len() {
        sb.push_str(&run_xml(&Run { text: r.text[at..].to_string(), ..r.clone() }));
    }
    sb
}

/// A formatted paragraph inside a table cell: its style, alignment, spacing and runs.
fn cell_para_xml(m: &Doc, p: &Para) -> String {
    let mut sb = format!("<w:p><w:pPr><w:pStyle w:val=\"{}\"/>", esc(&style_id_for(m, p)));
    match p.style {
        PStyle::Bullet => sb.push_str(&format!("<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"1\"/></w:numPr>", p.level.clamp(0, lists::MAX))),
        PStyle::Number => sb.push_str(&format!("<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"2\"/></w:numPr>", p.level.clamp(0, lists::MAX))),
        _ => {}
    }
    if p.before.is_some() || p.after.is_some() || p.line.is_some() {
        sb.push_str("<w:spacing");
        if let Some(v) = p.before {
            sb.push_str(&format!(" w:before=\"{}\"", round(v * 20.0)));
        }
        if let Some(v) = p.after {
            sb.push_str(&format!(" w:after=\"{}\"", round(v * 20.0)));
        }
        if let Some(v) = p.line {
            sb.push_str(&format!(" w:line=\"{}\" w:lineRule=\"auto\"", (v * 240.0) as i32));
        }
        sb.push_str("/>");
    }
    if p.indent != 0.0 {
        sb.push_str(&format!("<w:ind w:left=\"{}\"/>", (p.indent * 20.0) as i32));
    }
    match p.align {
        1 => sb.push_str("<w:jc w:val=\"center\"/>"),
        2 => sb.push_str("<w:jc w:val=\"right\"/>"),
        3 => sb.push_str("<w:jc w:val=\"both\"/>"),
        _ => {}
    }
    sb.push_str("</w:pPr>");
    for r in &p.runs {
        if !r.text.is_empty() {
            sb.push_str(&marked_runs_xml(&Run { link: None, rev: 0, ..r.clone() }, m.footnotes.len()));
        }
    }
    sb.push_str("</w:p>");
    sb
}

fn image_ext(im: &Image) -> String {
    let ext: String = im.ext.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
    if !ext.is_empty() {
        ext
    } else {
        super::picture::type_of(&im.bytes).unwrap_or("bin").to_string()
    }
}

fn image_aspect(im: &Image) -> f32 {
    if im.w <= 0 || im.h <= 0 {
        return 1.0;
    }
    let cl = im.crop_l.clamp(0.0, 0.9);
    let cr = im.crop_r.clamp(0.0, 0.9);
    let ct = im.crop_t.clamp(0.0, 0.9);
    let cb = im.crop_b.clamp(0.0, 0.9);
    let a = (im.w as f32 * (1.0 - cl - cr)) / (im.h as f32 * (1.0 - ct - cb)).max(1.0);
    let rot = ((im.rotation % 360) + 360) % 360;
    if rot % 180 == 90 {
        1.0 / a
    } else {
        a
    }
}

fn image_xml(im: &Image, n: usize, ppr: &str, markers: (&str, &str)) -> String {
    let cx = (im.frac * TEXT_WIDTH_EMU) as i64;
    let cy = (cx as f32 / image_aspect(im).max(0.05)) as i64;
    let cropped = im.crop_l > 0.0 || im.crop_t > 0.0 || im.crop_r > 0.0 || im.crop_b > 0.0;
    let crop = if cropped {
        format!(
            "<a:srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>",
            round(im.crop_l.clamp(0.0, 0.9) * 100_000.0),
            round(im.crop_t.clamp(0.0, 0.9) * 100_000.0),
            round(im.crop_r.clamp(0.0, 0.9) * 100_000.0),
            round(im.crop_b.clamp(0.0, 0.9) * 100_000.0)
        )
    } else {
        String::new()
    };
    let rot_norm = ((im.rotation % 360) + 360) % 360;
    let rot = if rot_norm != 0 { format!(" rot=\"{}\"", rot_norm as i64 * 60_000) } else { String::new() };
    let pic = format!(
        "<a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
         <pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"image{n}.{ext}\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"rIdImg{n}\"/>{crop}<a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr><a:xfrm{rot}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
         </a:graphicData></a:graphic>",
        ext = image_ext(im)
    );
    if im.wrap == 0 {
        return format!(
            "<w:p>{ppr}{pre}<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"Picture {n}\"/>{pic}</wp:inline></w:drawing></w:r>{post}</w:p>", pre = markers.0, post = markers.1
        );
    }
    let wrap = match im.wrap {
        3 | 4 => "<wp:wrapNone/>",
        2 => "<wp:wrapSquare wrapText=\"left\"/>",
        _ => "<wp:wrapSquare wrapText=\"right\"/>",
    };
    let align = if im.wrap == 2 { "right" } else { "left" };
    format!(
        "<w:p>{ppr}{pre}<w:r><w:drawing><wp:anchor simplePos=\"0\" relativeHeight=\"251659264\" behindDoc=\"{}\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\">\
         <wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"margin\"><wp:align>{align}</wp:align></wp:positionH>\
         <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx=\"{cx}\" cy=\"{cy}\"/>\
         <wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>{wrap}<wp:docPr id=\"{n}\" name=\"Picture {n}\"/><wp:cNvGraphicFramePr/>{pic}</wp:anchor></w:drawing></w:r>{post}</w:p>",
        if im.wrap == 3 { 1 } else { 0 },
        post = markers.1,
        pre = markers.0
    )
}

/// A paragraph's mark: an inline picture run at the start of its text.
fn mark_run(im: &Image, n: usize) -> String {
    let cx = (im.frac * TEXT_WIDTH_EMU).round() as i64;
    let cy = (cx as f32 / image_aspect(im).max(0.05)).round() as i64;
    format!(
        "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"Mark {n}\"/>\
         <a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
         <pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"image{n}.{ext}\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"rIdImg{n}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
         </a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
        ext = image_ext(im)
    )
}

/// A text box / shape block as a DrawingML shape with a text body.
fn text_box_xml(tb: &TextBox, n: usize, ppr: &str, markers: (&str, &str)) -> String {
    let geom = ["rect", "roundRect", "ellipse", "line"][tb.shape.clamp(0, 3) as usize];
    let cx = (0.7 * TEXT_WIDTH_EMU) as i64;
    let cy = cx / 3;
    let fill = if tb.fill != 0 {
        format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(tb.fill))
    } else {
        "<a:noFill/>".to_string()
    };
    let paras: String = tb
        .text
        .split('\n')
        .map(|line| format!("<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", esc(line)))
        .collect();
    format!(
        "<w:p>{ppr}{pre}<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"TextBox {n}\"/>\
         <a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
         <wps:wsp xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:cNvSpPr><a:spLocks noChangeAspect=\"1\"/></wps:cNvSpPr>\
         <wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"{geom}\"><a:avLst/></a:prstGeom>{fill}\
         <a:ln><a:solidFill><a:srgbClr val=\"808080\"/></a:solidFill></a:ln></wps:spPr>\
         <wps:txbx><w:txbxContent>{paras}</w:txbxContent></wps:txbx>\
         <wps:bodyPr rot=\"0\" vert=\"horz\"><a:noAutofit/></wps:bodyPr></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>{post}</w:p>",
        pre = markers.0,
        post = markers.1
    )
}

fn span_at(t: &Table, r: usize, c: usize) -> (u32, u32) {
    t.spans.iter().find(|(k, _)| *k == (r as u32, c as u32)).map(|(_, s)| *s).unwrap_or((1, 1))
}

/// The top-left cell covering (r, c), or None when (r, c) is not covered by a merge.
fn covered_by(t: &Table, r: usize, c: usize) -> Option<(usize, usize)> {
    for ((sr, sc), s) in &t.spans {
        let (sr, sc) = (*sr as usize, *sc as usize);
        if (sr != r || sc != c) && r >= sr && r < sr + s.0 as usize && c >= sc && c < sc + s.1 as usize {
            return Some((sr, sc));
        }
    }
    None
}

fn table_xml(m: &Doc, t: &Table) -> String {
    let total = round(m.looks.page.text_width() * 20.0);
    let cols = t.col_count().max(1);
    let ws: Vec<i32> = t.fractions().iter().map(|f| round(f * total as f32)).collect();
    let style_val = ["single", "double", "dashed", "dotted", "single"][t.border_style.clamp(0, 4) as usize];
    let sz = if t.border_style == 4 { 18 } else { 4 };
    let line = if t.borders {
        format!("w:val=\"{style_val}\" w:sz=\"{sz}\" w:space=\"0\" w:color=\"000000\"")
    } else {
        "w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"".to_string()
    };
    let pad = round(t.cell_pad * 20.0);
    let pad_v = round(t.cell_pad * 10.0);
    let mut sb = format!("<w:tbl><w:tblPr><w:tblW w:w=\"{total}\" w:type=\"dxa\"/><w:tblBorders>");
    for (k, side) in ["top", "left", "bottom", "right", "insideH", "insideV"].iter().enumerate() {
        match t.lines.get(k).filter(|_| t.borders && t.lines.len() == 6) {
            // The table's own line for this side.
            Some(e) if e.width > 0.0 => {
                let color = if e.color == 0 { "auto".to_string() } else { hex(e.color) };
                sb.push_str(&format!("<w:{side} w:val=\"{style_val}\" w:sz=\"{}\" w:space=\"0\" w:color=\"{color}\"/>", round(e.width * 8.0).max(2)));
            }
            Some(_) => sb.push_str(&format!("<w:{side} w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>")),
            None => sb.push_str(&format!("<w:{side} {line}/>")),
        }
    }
    sb.push_str(&format!(
        "</w:tblBorders><w:tblCellMar><w:top w:w=\"{pad_v}\" w:type=\"dxa\"/><w:left w:w=\"{pad}\" w:type=\"dxa\"/><w:bottom w:w=\"{pad_v}\" w:type=\"dxa\"/><w:right w:w=\"{pad}\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid>"
    ));
    for c in 0..cols {
        sb.push_str(&format!("<w:gridCol w:w=\"{}\"/>", ws.get(c).copied().unwrap_or(total / cols as i32)));
    }
    sb.push_str("</w:tblGrid>");
    for (r, row) in t.rows.iter().enumerate() {
        sb.push_str("<w:tr>");
        if r == 0 && t.repeat_header {
            sb.push_str("<w:trPr><w:tblHeader/></w:trPr>");
        }
        let mut c = 0usize;
        while c < cols {
            let covered = covered_by(t, r, c);
            // Horizontally covered cells have no w:tc of their own in the file.
            if let Some((sr, _)) = covered {
                if sr == r {
                    c += 1;
                    continue;
                }
            }
            let span = if let Some((sr, sc)) = covered { span_at(t, sr, sc) } else { span_at(t, r, c) };
            let wsum: i32 = (c..(c + span.1 as usize).min(cols)).map(|k| ws.get(k).copied().unwrap_or(total / cols as i32)).sum();
            sb.push_str(&format!("<w:tc><w:tcPr><w:tcW w:w=\"{wsum}\" w:type=\"dxa\"/>"));
            if span.1 > 1 {
                sb.push_str(&format!("<w:gridSpan w:val=\"{}\"/>", span.1));
            }
            if covered.is_some() {
                sb.push_str("<w:vMerge/>");
            } else if span.0 > 1 {
                sb.push_str("<w:vMerge w:val=\"restart\"/>");
            }
            if let Some((_, color)) = t.shading.iter().find(|(k, _)| *k == (r as u32, c as u32)) {
                sb.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(*color)));
            }
            match t.text_dir.iter().find(|(k, _)| *k == (r as u32, c as u32)).map(|(_, v)| *v) {
                Some(1) => sb.push_str("<w:textDirection w:val=\"btLr\"/>"),
                Some(2) => sb.push_str("<w:textDirection w:val=\"tbRl\"/>"),
                _ => {}
            }
            sb.push_str("</w:tcPr>");
            if covered.is_none() {
                match t.rich_at(r, c) {
                    Some(ps) => {
                        for p in ps.iter().filter(|p| p.image.is_none() && p.table.is_none()) {
                            sb.push_str(&cell_para_xml(m, p));
                        }
                    }
                    None => {
                        let text = row.get(c).map(|s| s.as_str()).unwrap_or("");
                        for ln in text.split('\n') {
                            sb.push_str(&format!(
                                "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>{}</w:p>",
                                marked_runs_xml(&Run::plain(ln), m.footnotes.len())
                            ));
                        }
                    }
                }
            } else {
                sb.push_str("<w:p/>");
            }
            sb.push_str("</w:tc>");
            c += span.1.max(1) as usize;
        }
        sb.push_str("</w:tr>");
    }
    sb.push_str("</w:tbl>");
    sb
}

/// A header / footer as WordprocessingML paragraphs: centred lines, {PAGE} / {PAGES} as fields.
fn hf_xml(tag: &str, text: &str, watermark: &str, width_tw: i32) -> String {
    hf_xml_art(tag, text, watermark, width_tw, &HfArt::default())
}

/// The place of a header or footer picture in the text: a character the runs turn into the picture.
const HF_PIC: char = '\u{E000}';

/// A header or footer part with its picture (relationship "rIdHfPic") and its line.
fn hf_xml_art(tag: &str, text: &str, watermark: &str, width_tw: i32, art: &HfArt) -> String {
    let mut ps = String::new();
    let mut lines: Vec<String> = text.split('\n').map(|l| l.to_string()).collect();
    if art.pic.is_some() {
        // The picture goes at the start of the text of its tab place on the first line.
        let line = &lines[0];
        let tabs = line.matches('\t').count();
        let seg = match tabs { 0 => 0, 1 => if art.slot <= 0 { 0 } else { 1 }, n => (art.slot.max(0) as usize).min(n).min(2) };
        let mut parts: Vec<String> = line.split('\t').map(|p| p.to_string()).collect();
        parts[seg].insert(0, HF_PIC);
        lines[0] = parts.join("\t");
    }
    let rule = |top: bool| -> String {
        if art.rule.is_empty() { return String::new(); }
        let side = if top { "top" } else { "bottom" };
        format!("<w:pBdr><w:{side} w:val=\"single\" w:color=\"{}\" w:sz=\"4\" w:space=\"6\"/></w:pBdr>", esc(&art.rule))
    };
    let n_lines = lines.len();
    for (k, line) in lines.iter().enumerate() {
        let line = line.as_str();
        // The line goes under the header's last paragraph and over the footer's first.
        let bdr = if tag == "hdr" && k + 1 == n_lines { rule(false) } else if tag == "ftr" && k == 0 { rule(true) } else { String::new() };
        // Text at tab stops: left, then centre and right stops, as notes::tab_parts reads it back.
        match line.matches('\t').count() {
            0 => ps.push_str(&format!("<w:p><w:pPr>{bdr}<w:jc w:val=\"center\"/></w:pPr>")),
            1 => ps.push_str(&format!("<w:p><w:pPr>{bdr}<w:tabs><w:tab w:val=\"right\" w:pos=\"{width_tw}\"/></w:tabs></w:pPr>")),
            _ => ps.push_str(&format!(
                "<w:p><w:pPr>{bdr}<w:tabs><w:tab w:val=\"center\" w:pos=\"{}\"/><w:tab w:val=\"right\" w:pos=\"{width_tw}\"/></w:tabs></w:pPr>",
                width_tw / 2
            )),
        }
        let mut rest = line;
        loop {
            let page_at = rest.find(notes::PAGE);
            let pages_at = rest.find(notes::PAGES);
            let (at, tok, instr) = match (page_at, pages_at) {
                (Some(a), Some(b)) if b < a => (b, notes::PAGES, "NUMPAGES"),
                (Some(a), _) => (a, notes::PAGE, "PAGE"),
                (None, Some(b)) => (b, notes::PAGES, "NUMPAGES"),
                (None, None) => break,
            };
            if at > 0 {
                ps.push_str(&hf_run_art(&rest[..at], art, width_tw));
            }
            ps.push_str(&format!("<w:fldSimple w:instr=\" {instr} \"><w:r><w:t>1</w:t></w:r></w:fldSimple>"));
            rest = &rest[at + tok.len()..];
        }
        if !rest.is_empty() {
            ps.push_str(&hf_run_art(rest, art, width_tw));
        }
        ps.push_str("</w:p>");
    }
    let mark = if trim(watermark).is_empty() { String::new() } else { watermark_xml(watermark) };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:{tag} xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">{mark}{ps}</w:{tag}>"
    )
}

/// Word's text watermark: a WordArt shape behind the text, silver and half transparent, at 315°.
/// A header or footer run, with its tabs as Word tabs.
/// A header or footer run in which HF_PIC becomes the picture of `art`.
fn hf_run_art(t: &str, art: &HfArt, width_tw: i32) -> String {
    let Some(im) = art.pic.as_ref().filter(|_| t.contains(HF_PIC)) else { return hf_run_look(t, art) };
    let cx = ((width_tw as f32 * 635.0) * im.frac.clamp(0.01, 1.0)).round() as i64;
    let cy = (cx as f32 / image_aspect(im).max(0.01)).round() as i64;
    let draw = format!(
        "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"9001\" name=\"Logo\"/>\
         <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"0\" name=\"Logo\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"rIdHfPic\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
    );
    t.split(HF_PIC).map(|p| if p.is_empty() { String::new() } else { hf_run_look(p, art) }).collect::<Vec<_>>().join(&draw)
}

/// A header or footer run, with the font, colour and size of the header's text where the file gave them.
fn hf_run_look(t: &str, art: &HfArt) -> String {
    let inner = t.split('\t').map(|p| if p.is_empty() { String::new() } else { format!("<w:t xml:space=\"preserve\">{}</w:t>", esc(p)) }).collect::<Vec<_>>().join("<w:tab/>");
    let mut rpr = String::new();
    if !art.font.is_empty() {
        let f = esc(&art.font);
        rpr.push_str(&format!("<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\" w:eastAsia=\"{f}\"/>"));
    }
    if !art.color.is_empty() {
        rpr.push_str(&format!("<w:color w:val=\"{}\"/>", esc(&art.color)));
    }
    if art.size > 0.0 {
        let hp = (art.size * 2.0).round() as i32;
        rpr.push_str(&format!("<w:sz w:val=\"{hp}\"/><w:szCs w:val=\"{hp}\"/>"));
    }
    if rpr.is_empty() { format!("<w:r>{inner}</w:r>") } else { format!("<w:r><w:rPr>{rpr}</w:rPr>{inner}</w:r>") }
}

fn watermark_xml(text: &str) -> String {
    let formulas: String = [
        "sum #0 0 10800",
        "prod #0 2 1",
        "sum 21600 0 @1",
        "sum 0 0 @2",
        "sum 21600 0 @3",
        "if @0 @3 0",
        "if @0 21600 @1",
        "if @0 0 @2",
        "if @0 @4 21600",
        "mid @5 @6",
        "mid @8 @5",
        "mid @7 @8",
        "mid @6 @7",
        "sum @6 0 @5",
    ]
    .iter()
    .map(|f| format!("<v:f eqn=\"{f}\"/>"))
    .collect();
    let w = (text.chars().count() as i64 * 52).clamp(150, 468);
    format!(
        "<w:p><w:pPr><w:pStyle w:val=\"Header\"/></w:pPr><w:r><w:pict>\
         <v:shapetype id=\"_x0000_t136\" coordsize=\"21600,21600\" o:spt=\"136\" adj=\"10800\" path=\"m@7,l@8,m@5,21600l@6,21600e\"><v:formulas>{formulas}</v:formulas>\
         <v:path textpathok=\"t\" o:connecttype=\"custom\" o:connectlocs=\"@9,0;@10,10800;@11,21600;@12,10800\" o:connectangles=\"270,180,90,0\"/><v:textpath on=\"t\" fitshape=\"t\"/>\
         <o:lock v:ext=\"edit\" text=\"t\" shapetype=\"t\"/></v:shapetype>\
         <v:shape id=\"PowerPlusWaterMarkObject\" o:spid=\"_x0000_s2049\" type=\"#_x0000_t136\" style=\"position:absolute;margin-left:0;margin-top:0;width:{w}pt;height:{}pt;rotation:315;z-index:-251657216;\
         mso-position-horizontal:center;mso-position-horizontal-relative:margin;mso-position-vertical:center;mso-position-vertical-relative:margin\" o:allowincell=\"f\" fillcolor=\"silver\" stroked=\"f\">\
         <v:fill opacity=\".5\"/><v:textpath style=\"font-family:&quot;Calibri&quot;;font-size:1pt\" string=\"{}\"/></v:shape></w:pict></w:r></w:p>",
        w / 4,
        esc(text)
    )
}

/// The bullet marks of the list that most bullet paragraphs use, one for each level ("" where the
/// file gives no mark). Symbol-font marks become the Unicode mark that looks the same. Empty when no
/// paragraph is a bullet.
fn file_bullets(
    uses: &HashMap<String, usize>,
    fmt: &HashMap<String, HashMap<String, String>>,
    text: &HashMap<String, HashMap<String, String>>,
) -> Vec<String> {
    let Some((main, _)) = uses.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))) else {
        return Vec::new();
    };
    (0..=lists::MAX)
        .map(|l| {
            let k = l.to_string();
            let is_bullet = fmt.get(main).and_then(|m| m.get(&k)).map_or(false, |f| f == "bullet");
            let t = text.get(main).and_then(|m| m.get(&k)).map(|t| t.as_str()).unwrap_or("");
            if is_bullet { bullet_mark(t) } else { String::new() }
        })
        .collect()
}

/// A list mark as Unicode: Word's Symbol and Wingdings marks are private-use characters or plain
/// letters that only look like bullets in those fonts.
pub(crate) fn bullet_mark(t: &str) -> String {
    let t = t.trim();
    let mut cs = t.chars();
    let (Some(c), None) = (cs.next(), cs.next()) else {
        return t.chars().take(4).collect();
    };
    match c as u32 {
        0xF0B7 | 0xF06C | 0xF09F | 0xF0A1 => "•".into(),
        0xF0A7 | 0xF06E | 0xF0A2 => "▪".into(),
        0xF0D8 => "➢".into(),
        0xF0FC => "✓".into(),
        0xF076 => "❖".into(),
        0xF0A8 | 0xF071 => "□".into(),
        0xF0E0 => "➔".into(),
        0xF02D => "–".into(),
        0xF000..=0xF0FF => "•".into(),
        _ if c == 'o' => "◦".into(),
        _ if c == '§' => "▪".into(),
        _ => c.to_string(),
    }
}

fn numbering_xml(looks: &Looks) -> String {
    let mut sb = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    );
    sb.push_str("<w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>");
    for l in 0..=lists::MAX {
        sb.push_str(&format!(
            "<w:lvl w:ilvl=\"{l}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"{}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>",
            esc(&looks.bullet(l)),
            720 + 360 * l
        ));
    }
    sb.push_str("</w:abstractNum><w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"hybridMultilevel\"/>");
    for l in 0..=lists::MAX {
        sb.push_str(&format!(
            "<w:lvl w:ilvl=\"{l}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{}\"/><w:lvlText w:val=\"%{}.\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>",
            ["decimal", "lowerLetter", "lowerRoman"][(l % 3) as usize],
            l + 1,
            720 + 360 * l
        ));
    }
    sb.push_str("</w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num><w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/></w:num></w:numbering>");
    sb
}

/// The current UTC time as ISO 8601 seconds, for tracked-change dates.
fn now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// Writes a .docx file, with the same parts and structure as the Kotlin writer.
pub fn write(m: &Doc) -> Vec<u8> {
    // Marks and block pictures share one numbering, in the order the paragraphs write them.
    let images: Vec<&Image> = m.paras.iter().flat_map(|p| p.mark.iter().chain(p.image.iter())).collect();
    // External links get a relationship each (rIdLink1...); "#name" links point at a bookmark.
    let mut links: Vec<&str> = Vec::new();
    for p in &m.paras {
        for r in &p.runs {
            if let Some(l) = &r.link {
                if !l.starts_with('#') && !links.contains(&l.as_str()) {
                    links.push(l.as_str());
                }
            }
        }
    }
    let mut sec_heads: Vec<(&str, &str)> = vec![(m.header.as_str(), m.footer.as_str())];
    sec_heads.extend(m.sections.iter().map(|s| (s.header.as_str(), s.footer.as_str())));
    let breaks = m.paras.iter().filter(|p| p.section_break).count();
    let n_sec = sec_heads.len().max(breaks + 1);
    let multi_sec = n_sec > 1;
    let art_used = |a: &HfArt| !multi_sec && (a.pic.is_some() || !a.rule.is_empty());
    let has_header = sec_heads.iter().any(|h| !trim(h.0).is_empty()) || !trim(&m.watermark).is_empty() || art_used(&m.header_art);
    let has_footer = sec_heads.iter().any(|h| !trim(h.1).is_empty()) || art_used(&m.footer_art);
    let first = m.first_page;
    let comments: Vec<&Comment> = m.comments.iter().filter(|c| c.para.is_some_and(|i| i < m.paras.len())).collect();
    let ln_num = if m.looks.page.line_numbers { "<w:lnNumType w:countBy=\"1\" w:restart=\"newPage\"/>" } else { "" };
    let sec_refs = |i: usize| -> String {
        if !multi_sec {
            return format!(
                "{}{}",
                if has_header { "<w:headerReference w:type=\"default\" r:id=\"rIdHdr\"/>" } else { "" },
                if has_footer { "<w:footerReference w:type=\"default\" r:id=\"rIdFtr\"/>" } else { "" }
            );
        }
        let (h, f) = sec_heads.get(i).copied().unwrap_or(("", ""));
        format!(
            "{}{}",
            if !trim(h).is_empty() || !trim(&m.watermark).is_empty() {
                format!("<w:headerReference w:type=\"default\" r:id=\"rIdHdrS{i}\"/>")
            } else {
                String::new()
            },
            if !trim(f).is_empty() {
                format!("<w:footerReference w:type=\"default\" r:id=\"rIdFtrS{i}\"/>")
            } else {
                String::new()
            }
        )
    };
    let first_refs = "<w:headerReference w:type=\"first\" r:id=\"rIdHdr1\"/><w:footerReference w:type=\"first\" r:id=\"rIdFtr1\"/>";

    // [Content_Types].xml
    let mut content_types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>",
    );
    let mut exts: Vec<String> = Vec::new();
    for im in &images {
        let e = image_ext(im);
        if e != "png" && e != "jpeg" && !exts.contains(&e) {
            exts.push(e);
        }
    }
    for a in [&m.header_art, &m.footer_art] {
        if let Some(im) = a.pic.as_ref().filter(|_| !multi_sec) {
            let e = image_ext(im);
            if e != "png" && e != "jpeg" && !exts.contains(&e) {
                exts.push(e);
            }
        }
    }
    for e in &exts {
        let mime = match e.as_str() {
            "jpg" => "image/jpeg",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "webp" => "image/webp",
            "tif" | "tiff" => "image/tiff",
            "emf" => "image/x-emf",
            "wmf" => "image/x-wmf",
            "svg" => "image/svg+xml",
            _ => "application/octet-stream",
        };
        content_types.push_str(&format!("<Default Extension=\"{e}\" ContentType=\"{mime}\"/>"));
    }
    content_types.push_str(
        "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
         <Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
         <Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>",
    );
    if !m.fonts.is_empty() {
        content_types.push_str(
            "<Default Extension=\"odttf\" ContentType=\"application/vnd.openxmlformats-officedocument.obfuscatedFont\"/>\
             <Override PartName=\"/word/fontTable.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml\"/>",
        );
    }
    if has_header {
        content_types.push_str("<Override PartName=\"/word/header1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>");
    }
    if has_footer {
        content_types.push_str("<Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>");
    }
    if first {
        content_types.push_str(
            "<Override PartName=\"/word/header2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>\
             <Override PartName=\"/word/footer2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>",
        );
    }
    if !m.footnotes.is_empty() {
        content_types.push_str("<Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/>");
    }
    if !comments.is_empty() {
        content_types.push_str("<Override PartName=\"/word/comments.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml\"/>");
    }
    if multi_sec {
        for i in 0..n_sec {
            let (h, f) = sec_heads.get(i).copied().unwrap_or(("", ""));
            if !trim(h).is_empty() || !trim(&m.watermark).is_empty() {
                content_types.push_str(&format!(
                    "<Override PartName=\"/word/headerS{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>"
                ));
            }
            if !trim(f).is_empty() {
                content_types.push_str(&format!(
                    "<Override PartName=\"/word/footerS{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>"
                ));
            }
        }
    }
    content_types.push_str("</Types>");

    // word/_rels/document.xml.rels
    let mut rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
         <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>",
    );
    for (k, im) in images.iter().enumerate() {
        rels.push_str(&format!(
            "<Relationship Id=\"rIdImg{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/image{}.{}\"/>",
            k + 1,
            k + 1,
            image_ext(im)
        ));
    }
    if has_header {
        rels.push_str("<Relationship Id=\"rIdHdr\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header1.xml\"/>");
    }
    if has_footer {
        rels.push_str("<Relationship Id=\"rIdFtr\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer1.xml\"/>");
    }
    if first {
        rels.push_str(
            "<Relationship Id=\"rIdHdr1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header2.xml\"/>\
             <Relationship Id=\"rIdFtr1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer2.xml\"/>",
        );
    }
    if !m.fonts.is_empty() {
        rels.push_str("<Relationship Id=\"rIdFontTable\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/fontTable\" Target=\"fontTable.xml\"/>");
    }
    if !m.footnotes.is_empty() {
        rels.push_str("<Relationship Id=\"rIdNotes\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes\" Target=\"footnotes.xml\"/>");
    }
    if !comments.is_empty() {
        rels.push_str("<Relationship Id=\"rIdComments\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"comments.xml\"/>");
    }
    for (k, l) in links.iter().enumerate() {
        rels.push_str(&format!(
            "<Relationship Id=\"rIdLink{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
            k + 1,
            esc(l)
        ));
    }
    if multi_sec {
        for i in 0..n_sec {
            let (h, f) = sec_heads.get(i).copied().unwrap_or(("", ""));
            if !trim(h).is_empty() || !trim(&m.watermark).is_empty() {
                rels.push_str(&format!(
                    "<Relationship Id=\"rIdHdrS{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"headerS{i}.xml\"/>"
                ));
            }
            if !trim(f).is_empty() {
                rels.push_str(&format!(
                    "<Relationship Id=\"rIdFtrS{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footerS{i}.xml\"/>"
                ));
            }
        }
    }
    rels.push_str("</Relationships>");

    // word/document.xml
    let mut sb = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><w:body>",
    );
    let rev_date = now_iso();
    let mut rev_id = 0usize;
    let mut image_no = 0usize;
    let mut sec_idx = 0usize;
    for (pi, p) in m.paras.iter().enumerate() {
        // A section break on a block paragraph rides in its w:pPr (a table gets a following empty
        // paragraph with the sectPr, the only place Word allows it after a table).
        let block_ppr = |sec_idx: usize| -> String {
            let mut inner = String::new();
            if p.page_break {
                inner.push_str("<w:pageBreakBefore/>");
            }
            if p.section_break && multi_sec {
                inner.push_str(&format!("<w:sectPr>{}{ln_num}</w:sectPr>", sec_refs(sec_idx)));
            }
            if inner.is_empty() {
                String::new()
            } else {
                format!("<w:pPr>{inner}</w:pPr>")
            }
        };
        // Bookmark and comment markers of this paragraph (a comment covers its whole paragraph).
        let my_bookmarks: Vec<(usize, &Bookmark)> = m.bookmarks.iter().enumerate().filter(|(_, b)| b.para == Some(pi)).collect();
        let mine: Vec<usize> = comments.iter().enumerate().filter(|(_, c)| c.para == Some(pi)).map(|(k, _)| k).collect();
        let mut marker_pre = String::new();
        for (bi, b) in &my_bookmarks {
            marker_pre.push_str(&format!("<w:bookmarkStart w:id=\"{}\" w:name=\"{}\"/>", 700 + bi, esc(&b.name)));
        }
        for k in &mine {
            marker_pre.push_str(&format!("<w:commentRangeStart w:id=\"{k}\"/>"));
        }
        let mut marker_post = String::new();
        for k in &mine {
            marker_post.push_str(&format!("<w:commentRangeEnd w:id=\"{k}\"/><w:r><w:commentReference w:id=\"{k}\"/></w:r>"));
        }
        for (bi, _) in &my_bookmarks {
            marker_post.push_str(&format!("<w:bookmarkEnd w:id=\"{}\"/>", 700 + bi));
        }
        if let Some(im) = &p.image {
            image_no += 1;
            sb.push_str(&image_xml(im, image_no, &block_ppr(sec_idx), (&marker_pre, &marker_post)));
            if p.section_break {
                sec_idx += 1;
            }
            continue;
        }
        if let Some(tb) = &p.text_box {
            sb.push_str(&text_box_xml(tb, 500 + pi, &block_ppr(sec_idx), (&marker_pre, &marker_post)));
            if p.section_break {
                sec_idx += 1;
            }
            continue;
        }
        if let Some(t) = &p.table {
            if p.page_break {
                sb.push_str("<w:p><w:pPr><w:pageBreakBefore/></w:pPr></w:p>");
            }
            sb.push_str(&table_xml(m, t));
            if p.section_break && multi_sec {
                sb.push_str(&format!("<w:p><w:pPr><w:sectPr>{}{ln_num}</w:sectPr></w:pPr></w:p>", sec_refs(sec_idx)));
            }
            if p.section_break {
                sec_idx += 1;
            }
            continue;
        }
        sb.push_str("<w:p><w:pPr>");
        sb.push_str(&format!("<w:pStyle w:val=\"{}\"/>", esc(&style_id_for(m, p))));
        match p.style {
            PStyle::Bullet => sb.push_str(&format!("<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"1\"/></w:numPr>", p.level.clamp(0, lists::MAX))),
            PStyle::Number => sb.push_str(&format!("<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"2\"/></w:numPr>", p.level.clamp(0, lists::MAX))),
            _ => {}
        }
        if p.page_break {
            sb.push_str("<w:pageBreakBefore/>");
        }
        if p.before.is_some() || p.after.is_some() || p.line.is_some() {
            sb.push_str("<w:spacing");
            if let Some(v) = p.before {
                sb.push_str(&format!(" w:before=\"{}\"", round(v * 20.0)));
            }
            if let Some(v) = p.after {
                sb.push_str(&format!(" w:after=\"{}\"", round(v * 20.0)));
            }
            if let Some(v) = p.line {
                sb.push_str(&format!(" w:line=\"{}\" w:lineRule=\"auto\"", (v * 240.0) as i32));
            }
            sb.push_str("/>");
        }
        if p.indent != 0.0 || p.first_line != 0.0 {
            sb.push_str(&format!("<w:ind w:left=\"{}\"", (p.indent * 20.0) as i32));
            if p.first_line > 0.0 {
                sb.push_str(&format!(" w:firstLine=\"{}\"", (p.first_line * 20.0) as i32));
            } else if p.first_line < 0.0 {
                sb.push_str(&format!(" w:hanging=\"{}\"", (-p.first_line * 20.0) as i32));
            }
            sb.push_str("/>");
        }
        match p.align {
            1 => sb.push_str("<w:jc w:val=\"center\"/>"),
            2 => sb.push_str("<w:jc w:val=\"right\"/>"),
            3 => sb.push_str("<w:jc w:val=\"both\"/>"),
            _ => {}
        }
        if p.drop_cap {
            sb.push_str("<w:framePr w:dropCap=\"drop\" w:lines=\"3\" w:wrap=\"around\" w:vAnchor=\"text\" w:hAnchor=\"text\"/>");
        }
        if p.section_break && multi_sec {
            let first_here = if first && sec_idx == 0 { first_refs } else { "" };
            let title_pg = if first && sec_idx == 0 { "<w:titlePg/>" } else { "" };
            sb.push_str(&format!("<w:sectPr>{}{first_here}{ln_num}{title_pg}</w:sectPr>", sec_refs(sec_idx)));
        }
        sb.push_str("</w:pPr>");
        sb.push_str(&marker_pre);
        if let Some(im) = &p.mark {
            image_no += 1;
            sb.push_str(&mark_run(im, image_no));
        }
        let mut open_link: Option<String> = None;
        for r in &p.runs {
            if r.text.is_empty() {
                continue;
            }
            for (t, n) in notes::split(&r.text, m.footnotes.len()) {
                let want_link = if n == 0 { r.link.clone() } else { None };
                if want_link != open_link {
                    if open_link.is_some() {
                        sb.push_str("</w:hyperlink>");
                    }
                    if let Some(l) = &want_link {
                        if let Some(anchor) = l.strip_prefix('#') {
                            sb.push_str(&format!("<w:hyperlink w:anchor=\"{}\">", esc(anchor)));
                        } else {
                            let k = links.iter().position(|x| *x == l.as_str()).map(|k| k + 1).unwrap_or(1);
                            sb.push_str(&format!("<w:hyperlink r:id=\"rIdLink{k}\" w:history=\"1\">"));
                        }
                    }
                    open_link = want_link;
                }
                if n == 0 && r.rev != 0 && !t.is_empty() {
                    // A tracked change: Word's w:ins / w:del around the run, deleted text as w:delText.
                    rev_id += 1;
                    let attrs = format!("w:id=\"{}\" w:author=\"{}\" w:date=\"{rev_date}\"", 1000 + rev_id, esc(&m.rev_author));
                    let run = run_xml(&Run { text: t.clone(), ..r.clone() });
                    if r.rev == 1 {
                        sb.push_str(&format!("<w:ins {attrs}>{run}</w:ins>"));
                    } else {
                        sb.push_str(&format!(
                            "<w:del {attrs}>{}</w:del>",
                            run.replace("<w:t ", "<w:delText ").replace("</w:t>", "</w:delText>")
                        ));
                    }
                } else if n == 0 {
                    if !t.is_empty() {
                        sb.push_str(&field_runs_xml(&Run { text: t, ..r.clone() }));
                    }
                } else {
                    sb.push_str(&format!(
                        "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteReference w:id=\"{n}\"/></w:r>"
                    ));
                }
            }
        }
        if open_link.is_some() {
            sb.push_str("</w:hyperlink>");
        }
        sb.push_str(&marker_post);
        sb.push_str("</w:p>");
        if p.section_break {
            sec_idx += 1;
        }
    }
    if m.paras.is_empty() || m.paras.last().is_some_and(|p| p.table.is_some()) {
        sb.push_str("<w:p/>");
    }
    let pg = &m.looks.page;
    let tw = |v: f32| round(v * 20.0);
    let first_final = first && (!multi_sec || breaks == 0);
    sb.push_str(&format!(
        "<w:sectPr>{}{}{}<w:pgSz w:w=\"{}\" w:h=\"{}\"{} /><w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/>{}{}{}</w:sectPr></w:body></w:document>",
        sec_refs(n_sec - 1),
        if first_final { first_refs } else { "" },
        "",
        tw(pg.w),
        tw(pg.h),
        if pg.w > pg.h { " w:orient=\"landscape\"" } else { "" },
        tw(pg.top),
        tw(pg.right),
        tw(pg.bottom),
        tw(pg.left),
        if pg.cols > 1 { format!("<w:cols w:num=\"{}\" w:space=\"{}\"/>", pg.cols, tw(pg.col_gap)) } else { String::new() },
        ln_num,
        if first_final { "<w:titlePg/>" } else { "" }
    ));

    // Assemble the package in the Kotlin writer's entry order.
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    macro_rules! put {
        ($name:expr, $body:expr) => {
            entries.push(($name.to_string(), $body.into_bytes()))
        };
    }
    put!("[Content_Types].xml", content_types);
    put!(
        "_rels/.rels",
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
            .to_string()
    );
    put!("word/_rels/document.xml.rels", rels);
    if !m.fonts.is_empty() {
        let (table, font_rels, parts) = fonts_parts(&m.fonts);
        put!("word/fontTable.xml", table);
        put!("word/_rels/fontTable.xml.rels", font_rels);
        entries.extend(parts);
    }
    if !comments.is_empty() {
        let mut c = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:comments xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
        );
        for (k, comment) in comments.iter().enumerate() {
            let initials: String = comment.author.split(' ').filter(|s| !s.is_empty()).filter_map(|s| s.chars().next()).take(3).collect();
            c.push_str(&format!(
                "<w:comment w:id=\"{k}\" w:author=\"{}\"{} w:initials=\"{}\">",
                esc(&comment.author),
                if trim(&comment.date).is_empty() { String::new() } else { format!(" w:date=\"{}\"", esc(&comment.date)) },
                esc(&initials)
            ));
            for line in comment.text.split('\n') {
                c.push_str(&format!("<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", esc(line)));
            }
            c.push_str("</w:comment>");
        }
        c.push_str("</w:comments>");
        put!("word/comments.xml", c);
    }
    let tw = (m.looks.page.text_width() * 20.0).round() as i32;
    if !multi_sec && has_header {
        put!("word/header1.xml", hf_xml_art("hdr", &m.header, &m.watermark, tw, &m.header_art));
    }
    if !multi_sec && has_footer {
        put!("word/footer1.xml", hf_xml_art("ftr", &m.footer, "", tw, &m.footer_art));
    }
    // A header or footer picture is a part of its own, named in the header's or footer's relationships.
    for (part, a, name) in [("header1", &m.header_art, "hdrpic"), ("footer1", &m.footer_art, "ftrpic")] {
        let Some(im) = a.pic.as_ref() else { continue };
        if multi_sec || (part == "header1" && !has_header) || (part == "footer1" && !has_footer) {
            continue;
        }
        let ext = image_ext(im);
        put!(&format!("word/_rels/{part}.xml.rels"), format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             <Relationship Id=\"rIdHfPic\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/{name}.{ext}\"/></Relationships>"
        ));
        entries.push((format!("word/media/{name}.{ext}"), im.bytes.clone()));
    }
    if multi_sec {
        for i in 0..n_sec {
            let (h, f) = sec_heads.get(i).copied().unwrap_or(("", ""));
            if !trim(h).is_empty() || !trim(&m.watermark).is_empty() {
                put!(&format!("word/headerS{i}.xml"), hf_xml("hdr", h, &m.watermark, tw));
            }
            if !trim(f).is_empty() {
                put!(&format!("word/footerS{i}.xml"), hf_xml("ftr", f, "", tw));
            }
        }
    }
    if first {
        put!("word/header2.xml", hf_xml("hdr", &m.first_header, &m.watermark, tw));
        put!("word/footer2.xml", hf_xml("ftr", &m.first_footer, "", tw));
    }
    if !m.footnotes.is_empty() {
        let mut f = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:footnotes xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
             <w:footnote w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>\
             <w:footnote w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>",
        );
        for (k, t) in m.footnotes.iter().enumerate() {
            f.push_str(&format!(
                "<w:footnote w:id=\"{}\"><w:p><w:pPr><w:spacing w:after=\"0\"/></w:pPr><w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space=\"preserve\"> {}</w:t></w:r></w:p></w:footnote>",
                k + 1,
                esc(t)
            ));
        }
        f.push_str("</w:footnotes>");
        put!("word/footnotes.xml", f);
    }
    put!("word/styles.xml", styles_xml(m));
    put!("word/numbering.xml", numbering_xml(&m.looks));
    for (k, im) in images.iter().enumerate() {
        entries.push((format!("word/media/image{}.{}", k + 1, image_ext(im)), im.bytes.clone()));
    }
    put!("word/document.xml", sb);

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, body) in &entries {
        if zip.start_file(name, opts).is_err() || zip.write_all(body).is_err() {
            return Vec::new();
        }
    }
    zip.finish().map(|c| c.into_inner()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &[u8] = include_bytes!("../../tests/fixtures/corpus/report.docx");
    const LO_REPORT: &[u8] = include_bytes!("../../tests/fixtures/corpus/lo-report.docx");
    const COMMENTS: &[u8] = include_bytes!("../../tests/fixtures/corpus/comments.docx");
    const HF_NOTES: &[u8] = include_bytes!("../../tests/fixtures/corpus/hf-notes.docx");
    const COMPLEX: &[u8] = include_bytes!("../../tests/fixtures/complex/complex.docx");

    fn text_of(d: &Doc) -> String {
        let mut s = String::new();
        for p in &d.paras {
            s.push_str(&p.text());
            s.push('\n');
            if let Some(t) = &p.table {
                for row in &t.rows {
                    s.push_str(&row.join("\t"));
                    s.push('\n');
                }
            }
            if let Some(tb) = &p.text_box {
                s.push_str(&tb.text);
                s.push('\n');
            }
        }
        s
    }

    fn tiny_png() -> Vec<u8> {
        vec![
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65,
            84, 120, 218, 99, 252, 95, 15, 0, 3, 3, 2, 0, 239, 162, 167, 91, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ]
    }

    /// A minimal .docx package around `body` (plus extra parts), for reader features no fixture covers.
    fn make_docx(body: &str, extra: &[(&str, &str)], rels_extra: &str) -> Vec<u8> {
        let document = format!(
            "<?xml version=\"1.0\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
             xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
             xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\" \
             xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" \
             xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
             xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><w:body>{body}</w:body></w:document>"
        );
        let rels = format!(
            "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels_extra}</Relationships>"
        );
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, body) in [("word/document.xml", document.as_str()), ("word/_rels/document.xml.rels", rels.as_str())]
            .into_iter()
            .chain(extra.iter().copied())
        {
            zip.start_file(name, opts).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// The Virek kit's header puts "VS-PRO · V1.0" after a tab (at the right) and its footer has text left and right of a
    /// tab. The app showed both centred and ran the footer's two parts together. The tabs are kept, also in a saved copy.
    #[test]
    fn header_footer_tabs_are_kept() {
        let w = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
        let hdr = format!("<w:hdr {w}><w:p><w:r><w:t xml:space=\"preserve\">\tVS-PRO \u{B7} V1.0</w:t></w:r></w:p></w:hdr>");
        let ftr = format!(
            "<w:ftr {w}><w:p><w:r><w:t>Virek Studio</w:t></w:r><w:r><w:t xml:space=\"preserve\">\tPage </w:t></w:r>\
             <w:fldSimple w:instr=\" PAGE \"><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p></w:ftr>"
        );
        let body = "<w:p><w:r><w:t>Body</w:t></w:r></w:p><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rH\"/>\
            <w:footerReference w:type=\"default\" r:id=\"rF\"/></w:sectPr>";
        let rels = "<Relationship Id=\"rH\" Target=\"header1.xml\"/><Relationship Id=\"rF\" Target=\"footer1.xml\"/>";
        let d = read(&make_docx(body, &[("word/header1.xml", &hdr), ("word/footer1.xml", &ftr)], rels), false, false).unwrap();
        assert_eq!(d.header, "\tVS-PRO \u{B7} V1.0");
        assert_eq!(d.footer, "Virek Studio\tPage {PAGE}");
        assert_eq!(notes::tab_parts(&d.header), [String::new(), String::new(), "VS-PRO \u{B7} V1.0".to_string()]);
        assert_eq!(notes::tab_parts(&d.footer), ["Virek Studio".to_string(), String::new(), "Page {PAGE}".to_string()]);
        assert_eq!(notes::tab_parts("a\tb\tc"), ["a".to_string(), "b".to_string(), "c".to_string()]);
        assert_eq!(notes::tab_parts("Only"), [String::new(), "Only".to_string(), String::new()]);
        let back = read(&write(&d), false, false).unwrap();
        assert_eq!(back.header, d.header);
        assert_eq!(back.footer, d.footer);
    }

    /// The Virek kit's header has a logo picture before a tab and a thin line under it; its footer has a line over it. The
    /// app showed neither. Both are read, with the logo's tab place, and kept through a save.
    /// Adds a picture part to a package that make_docx built (make_docx takes text parts only).
    fn with_part(base: Vec<u8>, name: &str, bytes: &[u8]) -> Vec<u8> {
        let mut zin = zip::ZipArchive::new(Cursor::new(base)).unwrap();
        let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        for i in 0..zin.len() {
            let mut f = zin.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            let n = f.name().unwrap().to_string();
            zout.start_file(n, opts).unwrap();
            zout.write_all(&b).unwrap();
        }
        zout.start_file(name, opts).unwrap();
        zout.write_all(bytes).unwrap();
        zout.finish().unwrap().into_inner()
    }

    fn fake_font(seed: u8) -> Vec<u8> {
        let mut f = vec![0u8, 1, 0, 0];
        f.extend((0..96u8).map(|i| i.wrapping_mul(7).wrapping_add(seed)));
        f
    }

    /// A download that was cut or changed at the end damages the list of files at the end of the package. The old Kotlin
    /// reader read each file from its own header and opened such a file; the Rust reader said "Not a .docx file".
    #[test]
    fn a_damaged_file_list_still_opens() {
        let good = make_docx("<w:p><w:r><w:t>Still here</w:t></w:r></w:p>", &[], "");
        let text = |d: &Doc| d.paras.iter().flat_map(|p| p.runs.iter().map(|r| r.text.clone())).collect::<String>();
        // The end record's signature is broken: no central directory can be found.
        let mut bad = good.clone();
        let end = bad.windows(4).rposition(|w| w == b"PK\x05\x06").unwrap();
        bad[end + 1] = b'X';
        assert_eq!(text(&read(&bad, false, false).unwrap()), "Still here");
        // The end of the package is cut off.
        let cut = &good[..good.len() - 30];
        assert_eq!(text(&read(cut, false, false).unwrap()), "Still here");
        // A package written as a stream (sizes after each part, as LibreOffice writes) with a damaged list.
        let mut streamed = Vec::new();
        {
            let mut w = zip::ZipWriter::new_stream(&mut streamed);
            let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            for (name, part) in read_zip(&good).unwrap() {
                w.start_file(name, opt).unwrap();
                w.write_all(&part).unwrap();
            }
            w.finish().unwrap();
        }
        assert_eq!(text(&read(&streamed, false, false).unwrap()), "Still here");
        let cd = streamed.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        streamed[cd + 1] = b'X';
        assert_eq!(text(&read(&streamed, false, false).unwrap()), "Still here");
        // Bytes that are no package at all are still refused.
        assert!(read(b"not a zip", false, false).is_err());
    }

    /// The Virek kit embeds its fonts (Funnel Sans, Funnel Display, IBM Plex Mono). The app did not read them, so
    /// all the text showed in the phone's fallback font. The embedded fonts are now read, made plain, and kept on save.
    #[test]
    fn embedded_fonts_are_read_and_kept() {
        let guid = "{50D73B1B-3CA3-47EC-9A0B-D7D79AA5602D}";
        let plain = fake_font(3);
        let mut odttf = plain.clone();
        xor_font(&mut odttf, &font_key(guid).unwrap());
        assert!(!is_font(&odttf));
        let table = format!(
            "<?xml version=\"1.0\"?><w:fonts xmlns:w=\"w\" xmlns:r=\"r\"><w:font w:name=\"Funnel Sans\"><w:embedRegular r:id=\"rIdFont1\" w:fontKey=\"{guid}\"/>\
             <w:embedBold r:id=\"rIdFont2\" w:fontKey=\"{guid}\"/></w:font><w:font w:name=\"MS Gothic\"/></w:fonts>"
        );
        let rels = "<?xml version=\"1.0\"?><Relationships><Relationship Id=\"rIdFont1\" Target=\"fonts/font1.odttf\"/>\
            <Relationship Id=\"rIdFont2\" Target=\"fonts/font2.odttf\"/></Relationships>";
        let base = make_docx("<w:p><w:r><w:t>Hi</w:t></w:r></w:p>", &[], "");
        let base = with_part(base, "word/fontTable.xml", table.as_bytes());
        let base = with_part(base, "word/_rels/fontTable.xml.rels", rels.as_bytes());
        // font2.odttf is named but not in the file: that font is left out, and the rest still loads.
        let bytes = with_part(base, "word/fonts/font1.odttf", &odttf);
        let d = read(&bytes, false, false).unwrap();
        assert_eq!(d.fonts, vec![DocFont { family: "Funnel Sans".into(), bold: false, italic: false, data: plain.clone() }]);
        let saved = write(&d);
        let z = read_zip(&saved).unwrap();
        let part = z.get("word/fonts/font1.odttf").expect("the font is written");
        assert!(!is_font(part), "the written font is obfuscated, as Word writes it");
        assert!(String::from_utf8_lossy(z.get("[Content_Types].xml").unwrap()).contains("obfuscatedFont"));
        assert_eq!(read(&saved, false, false).unwrap().fonts, d.fonts);
    }

    #[test]
    fn a_font_part_that_is_not_a_font_is_left_out() {
        let table = "<?xml version=\"1.0\"?><w:fonts xmlns:w=\"w\" xmlns:r=\"r\"><w:font w:name=\"X\"><w:embedRegular r:id=\"f\" w:fontKey=\"{00000000-0000-0000-0000-000000000000}\"/></w:font></w:fonts>";
        let rels = "<?xml version=\"1.0\"?><Relationships><Relationship Id=\"f\" Target=\"fonts/x.odttf\"/></Relationships>";
        let base = make_docx("<w:p><w:r><w:t>Hi</w:t></w:r></w:p>", &[], "");
        let base = with_part(base, "word/fontTable.xml", table.as_bytes());
        let base = with_part(base, "word/_rels/fontTable.xml.rels", rels.as_bytes());
        let bytes = with_part(base, "word/fonts/x.odttf", b"this is not a font at all, only some text bytes");
        let d = read(&bytes, false, false).unwrap();
        assert!(d.fonts.is_empty());
        assert!(!read_zip(&write(&d)).unwrap().contains_key("word/fontTable.xml"));
    }

    /// The kit's own files, when KIT_DIR points at them: every embedded font loads.
    #[test]
    fn kit_fonts_load() {
        let Ok(dir) = std::env::var("KIT_DIR") else { return };
        let path = std::path::Path::new(&dir).join("01-Proposal-and-Quote.docx");
        let Ok(bytes) = std::fs::read(path) else { return };
        let d = read(&bytes, false, false).unwrap();
        let names: Vec<(String, bool)> = d.fonts.iter().map(|f| (f.family.clone(), f.bold)).collect();
        assert_eq!(names.len(), 6, "{names:?}");
        assert!(names.contains(&("IBM Plex Mono".into(), false)));
    }

    /// The Virek kit puts a 6 pt square before "PROPOSAL" in one paragraph. The app showed the square on a line of its own
    /// above the label. A small inline picture before the text is now the paragraph's mark, also after a save.
    #[test]
    fn small_picture_before_text_stays_on_its_line() {
        let body = "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"76200\" cy=\"76200\"/><a:graphic><a:graphicData><a:blip r:embed=\"rM\"/>\
            </a:graphicData></a:graphic></wp:inline></w:drawing></w:r><w:r><w:t xml:space=\"preserve\">  PROPOSAL</w:t></w:r></w:p>\
            <w:p><w:r><w:t>Next</w:t></w:r></w:p>";
        let rels = "<Relationship Id=\"rM\" Target=\"media/mark.png\"/>";
        let bytes = with_part(make_docx(body, &[], rels), "word/media/mark.png", &tiny_png());
        for d in [read(&bytes, false, false).unwrap(), read(&write(&read(&bytes, false, false).unwrap()), false, false).unwrap()] {
            assert_eq!(d.paras.len(), 2, "the mark must not become a paragraph of its own");
            assert_eq!(d.paras[0].text(), "  PROPOSAL");
            let mark = d.paras[0].mark.as_ref().expect("mark");
            assert_eq!(mark.bytes, tiny_png());
            assert!((mark.frac - 76_200.0 / TEXT_WIDTH_EMU).abs() < 0.001);
            assert!(d.paras[0].image.is_none());
        }
    }

    /// A large picture before text is still a picture block of its own.
    #[test]
    fn large_picture_before_text_is_a_block() {
        let body = "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"2000000\" cy=\"2000000\"/><a:graphic><a:graphicData><a:blip r:embed=\"rM\"/>\
            </a:graphicData></a:graphic></wp:inline></w:drawing></w:r><w:r><w:t>Caption</w:t></w:r></w:p>";
        let rels = "<Relationship Id=\"rM\" Target=\"media/big.png\"/>";
        let d = read(&with_part(make_docx(body, &[], rels), "word/media/big.png", &tiny_png()), false, false).unwrap();
        assert_eq!(d.paras.len(), 2);
        assert!(d.paras[0].image.is_some() && d.paras[0].mark.is_none());
        assert!(d.paras.iter().all(|p| p.mark.is_none()));
    }

    /// The kit's header text "VS-PRO · V1.0" is 7 pt IBM Plex Mono in grey. The page drew it in the app's default font.
    #[test]
    fn header_text_look_is_kept() {
        let hdr = "<w:hdr xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:p><w:r><w:rPr><w:rFonts w:ascii=\"IBM Plex Mono\" w:hAnsi=\"IBM Plex Mono\"/>\
            <w:color w:val=\"6e6a60\"/><w:sz w:val=\"14\"/></w:rPr><w:t>VS-PRO</w:t></w:r></w:p></w:hdr>";
        let body = "<w:p><w:r><w:t>Body</w:t></w:r></w:p><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rH\"/></w:sectPr>";
        let d = read(&make_docx(body, &[("word/header1.xml", hdr)], "<Relationship Id=\"rH\" Target=\"header1.xml\"/>"), false, false).unwrap();
        for d in [d.clone(), read(&write(&d), false, false).unwrap()] {
            assert_eq!(d.header, "VS-PRO");
            assert_eq!((d.header_art.font.as_str(), d.header_art.color.as_str(), d.header_art.size), ("IBM Plex Mono", "6E6A60", 7.0));
        }
    }

    #[test]
    fn header_logo_and_lines_are_kept() {
        let w = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
            xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
            xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
            xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"";
        let hdr = format!(
            "<w:hdr {w}><w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:color=\"D9D5CB\" w:sz=\"4\" w:space=\"8\"/></w:pBdr>\
             <w:tabs><w:tab w:val=\"right\" w:pos=\"9638\"/></w:tabs></w:pPr>\
             <w:r><w:drawing><wp:inline><wp:extent cx=\"1114425\" cy=\"171450\"/><a:graphic><a:graphicData><a:blip r:embed=\"rId0\"/>\
             </a:graphicData></a:graphic></wp:inline></w:drawing></w:r><w:r><w:t xml:space=\"preserve\">\tVS-PRO</w:t></w:r></w:p></w:hdr>"
        );
        let ftr = format!("<w:ftr {w}><w:p><w:pPr><w:pBdr><w:top w:val=\"single\" w:color=\"auto\" w:sz=\"4\"/></w:pBdr></w:pPr><w:r><w:t>Virek</w:t></w:r></w:p></w:ftr>");
        let body = "<w:p><w:r><w:t>Body</w:t></w:r></w:p><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rH\"/>\
            <w:footerReference w:type=\"default\" r:id=\"rF\"/></w:sectPr>";
        let rels = "<Relationship Id=\"rH\" Target=\"header1.xml\"/><Relationship Id=\"rF\" Target=\"footer1.xml\"/>";
        let hrels = "<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
            <Relationship Id=\"rId0\" Target=\"media/logo.png\"/></Relationships>";
        // make_docx takes text parts; the picture is added to the package afterwards.
        let base = make_docx(body, &[("word/header1.xml", &hdr), ("word/footer1.xml", &ftr), ("word/_rels/header1.xml.rels", hrels)], rels);
        let mut zin = zip::ZipArchive::new(Cursor::new(base)).unwrap();
        let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        for i in 0..zin.len() {
            let mut f = zin.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            let name = f.name().unwrap().to_string();
            zout.start_file(name, opts).unwrap();
            zout.write_all(&b).unwrap();
        }
        zout.start_file("word/media/logo.png", opts).unwrap();
        zout.write_all(&tiny_png()).unwrap();
        let bytes = zout.finish().unwrap().into_inner();
        let d = read(&bytes, false, false).unwrap();
        assert_eq!(d.header, "\tVS-PRO");
        let pic = d.header_art.pic.as_ref().expect("header logo");
        assert_eq!(pic.bytes, tiny_png());
        assert!((pic.frac - 1_114_425.0 / TEXT_WIDTH_EMU).abs() < 0.001);
        assert_eq!(d.header_art.slot, 0);
        assert_eq!(d.header_art.rule, "D9D5CB");
        assert!(d.footer_art.pic.is_none());
        assert_eq!(d.footer_art.rule, "000000");
        let back = read(&write(&d), false, false).unwrap();
        assert_eq!(back.header, d.header);
        assert_eq!(back.header_art.slot, 0);
        assert_eq!(back.header_art.rule, "D9D5CB");
        assert_eq!(back.header_art.pic.as_ref().map(|p| p.bytes.clone()), Some(tiny_png()));
        assert_eq!(back.footer_art.rule, "000000");
        // A picture with no text after it is still kept.
        let mut only = d.clone();
        only.header = String::new();
        let back = read(&write(&only), false, false).unwrap();
        assert!(back.header_art.pic.is_some());
    }

    /// Each table line as the file draws it (the Virek kit: a dark 1 pt top rule, light lines inside, no outer sides), kept
    /// through a save.
    #[test]
    fn table_lines_read_per_side_and_round_trip() {
        let body = "<w:tbl><w:tblPr><w:tblBorders><w:top w:val=\"single\" w:color=\"15140F\" w:sz=\"8\"/>\
            <w:left w:val=\"none\" w:color=\"FFFFFF\" w:sz=\"0\"/><w:bottom w:val=\"single\" w:color=\"D9D5CB\" w:sz=\"4\"/>\
            <w:right w:val=\"nil\"/><w:insideH w:val=\"none\" w:sz=\"0\"/><w:insideV w:val=\"single\" w:color=\"auto\" w:sz=\"4\"/>\
            </w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid>\
            <w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr></w:tbl>";
        let d = read(&make_docx(body, &[], ""), false, false).unwrap();
        let t = d.paras.iter().find_map(|p| p.table.as_ref()).unwrap();
        assert!(t.borders);
        let want = [
            Edge { width: 1.0, color: 0xFF15_140Fu32 as i32 },
            Edge::default(),
            Edge { width: 0.5, color: 0xFFD9_D5CBu32 as i32 },
            Edge::default(),
            Edge::default(),
            Edge { width: 0.5, color: 0 },
        ];
        assert_eq!(t.lines, want);
        let back = read(&write(&d), false, false).unwrap();
        assert_eq!(back.paras.iter().find_map(|p| p.table.as_ref()).unwrap().lines, want);
    }

    /// The Virek kit's title style has a 26 pt font and an exact 31 pt line. The line was taken against the 10 pt body
    /// size (2.6 lines), so a title that wraps on a phone had a large gap between its lines.
    #[test]
    fn exact_line_uses_the_styles_own_font_size() {
        let styles = "<?xml version=\"1.0\"?><w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
            <w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val=\"20\"/></w:rPr></w:rPrDefault></w:docDefaults>\
            <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>\
            <w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/>\
            <w:pPr><w:spacing w:line=\"620\" w:lineRule=\"exact\"/></w:pPr><w:rPr><w:sz w:val=\"52\"/></w:rPr></w:style></w:styles>";
        let body = "<w:p><w:pPr><w:pStyle w:val=\"Title\"/></w:pPr><w:r><w:t>Project brief and onboarding</w:t></w:r></w:p>";
        let d = read(&make_docx(body, &[("word/styles.xml", styles)], ""), false, false).unwrap();
        let l = d.looks.of(&d.paras[0]);
        assert_eq!(l.size_pt, 26.0);
        assert!((l.line - 31.0 / (26.0 * 1.17)).abs() < 0.01, "line {}", l.line);
    }

    /// The Virek kit's lists use "–" and "·" marks; the app showed its own "•". The marks of the list that most
    /// bullet paragraphs use are kept, also in a saved copy, and Symbol-font marks become Unicode.
    #[test]
    fn file_bullet_marks_are_kept() {
        let numbering = "<?xml version=\"1.0\"?><w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
            <w:abstractNum w:abstractNumId=\"1\"><w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{25CF}\"/></w:lvl></w:abstractNum>\
            <w:abstractNum w:abstractNumId=\"2\"><w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{2013}\"/></w:lvl>\
            <w:lvl w:ilvl=\"1\"><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{F0B7}\"/></w:lvl>\
            <w:lvl w:ilvl=\"2\"><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%3.\"/></w:lvl></w:abstractNum>\
            <w:num w:numId=\"1\"><w:abstractNumId w:val=\"1\"/></w:num><w:num w:numId=\"2\"><w:abstractNumId w:val=\"2\"/></w:num></w:numbering>";
        let item = |num: u32, lvl: u32, t: &str| {
            format!("<w:p><w:pPr><w:numPr><w:ilvl w:val=\"{lvl}\"/><w:numId w:val=\"{num}\"/></w:numPr></w:pPr><w:r><w:t>{t}</w:t></w:r></w:p>")
        };
        let body = format!("{}{}{}{}", item(2, 0, "a"), item(2, 0, "b"), item(2, 1, "c"), item(1, 0, "d"));
        let d = read(&make_docx(&body, &[("word/numbering.xml", numbering)], ""), false, false).unwrap();
        assert_eq!(d.looks.bullet(0), "\u{2013}");
        assert_eq!(d.looks.bullet(1), "\u{2022}");
        // Level 2 is a number in the file: the app's own mark stands in.
        assert_eq!(d.looks.bullet(2), lists::bullet(2));
        let back = read(&write(&d), false, false).unwrap();
        assert_eq!(back.looks.bullet(0), "\u{2013}");
        assert_eq!(back.looks.bullet(1), "\u{2022}");
        assert_eq!(bullet_mark("o"), "\u{25E6}");
        assert_eq!(bullet_mark("\u{F0A7}"), "\u{25AA}");
        // A file with no bullets keeps the app's marks.
        assert!(read(&make_docx(&item(9, 0, "x"), &[], ""), false, false).unwrap().looks.bullets.is_empty());
    }

    /// A small mark before a label (the Virek kit's "PROPOSAL" line): the picture keeps its own size, comes before the
    /// text, and takes the paragraph's alignment.
    #[test]
    fn small_picture_before_text_keeps_size_and_order() {
        let pic = |cx: u32| {
            format!(
                "<w:r><w:drawing><wp:inline><wp:extent cx=\"{cx}\" cy=\"{cx}\"/><a:graphic><a:graphicData><a:blip r:embed=\"rIdP\"/>\
                 </a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
            )
        };
        let body = format!(
            "<w:p>{}<w:r><w:t>PROPOSAL</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:t>After</w:t></w:r>{}</w:p>",
            pic(76200),
            pic(2_000_000)
        );
        let base = make_docx(&body, &[], "<Relationship Id=\"rIdP\" Target=\"media/p.png\"/>");
        // Add the picture part to the package.
        let mut zr = zip::ZipArchive::new(Cursor::new(base)).unwrap();
        let mut zw = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        for i in 0..zr.len() {
            let mut f = zr.by_index(i).unwrap();
            let mut b = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut b).unwrap();
            zw.start_file(f.name().unwrap().to_string(), opts).unwrap();
            zw.write_all(&b).unwrap();
        }
        zw.start_file("word/media/p.png", opts).unwrap();
        zw.write_all(&tiny_png()).unwrap();
        let d = read(&zw.finish().unwrap().into_inner(), false, false).unwrap();
        let kinds: Vec<&str> = d.paras.iter().map(|p| if p.image.is_some() { "pic" } else { "text" }).collect();
        // The small picture before "PROPOSAL" is that paragraph's mark, on its line; the large one is a block.
        assert_eq!(kinds, ["text", "text", "pic"]);
        let small = d.paras[0].mark.as_ref().unwrap();
        assert!(small.frac < 0.05, "a 6 pt mark stays small: {}", small.frac);
        assert_eq!(d.paras[0].align, 0);
        assert_eq!(d.paras[2].align, 1, "picture takes the paragraph's centre alignment");
    }

    #[test]
    fn corpus_report_reads_and_round_trips() {
        for bytes in [REPORT, LO_REPORT] {
            let d = read(bytes, false, false).unwrap();
            let t = text_of(&d);
            for marker in ["Quarterly report", "Summary", "bold", "First bullet", "Step one", "Pens", "Second page"] {
                assert!(t.contains(marker), "missing {marker} in {t}");
            }
            assert!(d.paras.iter().any(|p| p.style == PStyle::Title || p.style == PStyle::H1));
            assert!(d.paras.iter().any(|p| p.style == PStyle::Bullet));
            assert!(d.paras.iter().any(|p| p.style == PStyle::Number));
            assert!(d.paras.iter().any(|p| p.image.is_some()), "picture kept");
            let table = d.paras.iter().find_map(|p| p.table.as_ref()).expect("table");
            assert_eq!(table.rows[0], vec!["Item", "Q1", "Q2"]);
            assert_eq!(table.rows[1][0], "Pens");
            let back = read(&write(&d), false, false).unwrap();
            let bt = text_of(&back);
            for marker in ["Quarterly report", "First bullet", "Pens", "Second page"] {
                assert!(bt.contains(marker), "round trip missing {marker}");
            }
            assert!(back.paras.iter().any(|p| p.table.is_some()));
            assert!(back.paras.iter().any(|p| p.image.is_some()));
        }
    }

    #[test]
    fn corpus_comments_and_tracked_changes() {
        let d = read(COMMENTS, false, true).unwrap();
        assert_eq!(d.comments.len(), 1);
        assert!(d.comments[0].text.contains("Please check the travel line."));
        assert!(!d.comments[0].author.is_empty());
        assert!(d.comments[0].para.is_some());
        assert!(d.tracked_changes >= 1, "tracked count {}", d.tracked_changes);
        let runs: Vec<&Run> = d.paras.iter().flat_map(|p| p.runs.iter()).collect();
        assert!(runs.iter().any(|r| r.rev == 1), "insertion kept marked");
        assert!(runs.iter().any(|r| r.rev == 2), "deletion kept marked");
        assert_eq!(d.comments[0].quote, "The budget needs review before Friday.");
        assert_eq!(d.rev_author, "Ravi");
        let accepted = read(COMMENTS, false, false).unwrap();
        assert!(text_of(&accepted).contains("added"), "accepted keeps insertion");
        assert!(!text_of(&accepted).contains("removed"), "accepted drops deletion: {}", text_of(&accepted));
        let rejected = read(COMMENTS, true, false).unwrap();
        assert!(text_of(&rejected).contains("removed"), "rejected restores deletion");
        assert!(!text_of(&rejected).contains("added"), "rejected drops insertion");
        // Comments survive a save with quote and anchor.
        let back = read(&write(&d), false, true).unwrap();
        assert_eq!(back.comments.len(), 1);
        assert!(back.comments[0].text.contains("Please check"));
        assert!(!back.comments[0].quote.is_empty());
    }

    #[test]
    fn corpus_header_footer_footnote() {
        let d = read(HF_NOTES, false, false).unwrap();
        assert!(d.header.contains("Acme Ltd"), "header {:?}", d.header);
        assert!(d.footer.contains("{PAGE}"), "footer {:?}", d.footer);
        assert_eq!(d.footnotes.len(), 1);
        assert!(d.footnotes[0].contains("A footnote from LibreOffice."));
        assert!(text_of(&d).contains('¹'), "footnote mark in text");
        let back = read(&write(&d), false, false).unwrap();
        assert!(back.header.contains("Acme Ltd"));
        assert!(back.footer.contains("{PAGE}"));
        assert_eq!(back.footnotes, d.footnotes);
    }

    #[test]
    fn complex_docx_structure_and_round_trip() {
        let d = read(COMPLEX, false, true).unwrap();
        let t = text_of(&d);
        for marker in [
            "COMPLEX-DOCX-TITLE",
            "COMPLEX-DOCX-SUBTITLE",
            "COMPLEX-H1",
            "COMPLEX-H4",
            "COMPLEX-LINK",
            "COMPLEX-QUOTE",
            "COMPLEX-CODE",
            "COMPLEX-BULLET-0",
            "COMPLEX-NUM-7",
            "COMPLEX-TABLE-H0",
            "COMPLEX-MERGED-CELL",
            "COMPLEX-NESTED-HOST",
            "COMPLEX-FIGURE-CAPTION",
            "COMPLEX-EQUATION",
            "COMPLEX-FILLER-119",
            "नमस्ते",
        ] {
            assert!(t.contains(marker), "missing {marker}");
        }
        assert!(d.paras.len() > 150, "paras {}", d.paras.len());
        assert!(d.paras.iter().filter(|p| p.style.is_heading()).count() >= 6);
        assert!(d.paras.iter().any(|p| p.style == PStyle::Title));
        assert!(d.paras.iter().filter(|p| p.style == PStyle::Bullet).count() >= 18);
        assert!(d.paras.iter().filter(|p| p.style == PStyle::Number).count() >= 16);
        assert!(d.paras.iter().any(|p| p.level >= 2));
        assert!(d.paras.iter().any(|p| p.style_id.as_deref() == Some("Caption")), "caption style id");
        let runs: Vec<&Run> = d.paras.iter().flat_map(|p| p.runs.iter()).collect();
        assert!(runs.iter().any(|r| r.text.contains("bold-run") && r.b));
        assert!(runs.iter().any(|r| r.text.contains("italic-run") && r.i));
        assert!(runs.iter().any(|r| r.text.contains("underline-run") && r.u));
        assert!(runs.iter().any(|r| r.text.contains("strike-run") && r.strike));
        assert!(runs.iter().any(|r| r.text.contains("red-run") && r.color != 0));
        assert!(runs.iter().any(|r| r.link.as_deref().is_some_and(|l| l.contains("example.org"))));
        assert!(runs.iter().any(|r| r.va == 1));
        assert!(runs.iter().any(|r| r.rev == 1 && r.text.contains("COMPLEX-INSERTED")));
        assert!(runs.iter().any(|r| r.rev == 2 && r.text.contains("COMPLEX-DELETED")));
        assert!(d.paras.iter().any(|p| p.image.is_some()));
        let table = d.paras.iter().find_map(|p| p.table.as_ref()).expect("table");
        assert!(table.rows.len() >= 14, "rows {}", table.rows.len());
        assert_eq!(table.col_count(), 4);
        assert_eq!(table.rows[0][0], "COMPLEX-TABLE-H0");
        // The merged row: text after the span sits at its grid column and survives a save.
        let merged_row = table.rows.iter().position(|r| r.iter().any(|c| c.contains("COMPLEX-MERGED-CELL"))).expect("merged row");
        assert_eq!(table.rows[merged_row][3], "999");
        assert!(table.spans.iter().any(|(k, s)| *k == (merged_row as u32, 0) && *s == (1, 3)), "spans {:?}", table.spans);
        assert!(d.header.contains("COMPLEX-HEADER"), "header {:?}", d.header);
        assert!(d.footer.contains("COMPLEX-FOOTER"), "footer {:?}", d.footer);
        assert!(d.first_header.contains("COMPLEX-FIRST-HEADER"), "first header {:?}", d.first_header);
        assert!(d.footnotes.iter().any(|f| f.contains("COMPLEX-FOOTNOTE-TEXT")));
        assert!(d.comments.iter().any(|c| c.text.contains("COMPLEX-COMMENT-TEXT")));
        assert!(d.comments.iter().any(|c| c.quote.contains("commented words")), "quotes {:?}", d.comments);

        let back = read(&write(&d), false, true).unwrap();
        let bt = text_of(&back);
        for marker in ["COMPLEX-DOCX-TITLE", "COMPLEX-MERGED-CELL", "999", "COMPLEX-FIGURE-CAPTION", "COMPLEX-FILLER-119"] {
            assert!(bt.contains(marker), "round trip missing {marker}");
        }
        assert!(back.paras.iter().any(|p| p.table.is_some()));
        assert!(back.paras.iter().any(|p| p.image.is_some()));
        assert!(back.header.contains("COMPLEX-HEADER"));
        assert!(back.first_header.contains("COMPLEX-FIRST-HEADER"));
        assert!(back.footnotes.iter().any(|f| f.contains("COMPLEX-FOOTNOTE-TEXT")));
    }

    #[test]
    fn synthetic_full_round_trip() {
        let mut looks = Looks::default_looks();
        let custom_look = Look { font: "Georgia".into(), size_pt: 14.0, color: 0xFF112233u32 as i32, bold: true, before: 6.0, after: 6.0, line: 1.5, align: 1, ..Look::default() };
        looks.by_id.push(("VofficeCustom:My Style".into(), custom_look.clone()));
        let own_look = Look { font: "Verdana".into(), size_pt: 18.0, color: 0xFF445566u32 as i32, ..Look::default() };
        looks.by_id.push(("P2".into(), own_look.clone()));
        looks.page = PageSetup { w: 841.9, h: 595.3, left: 54.0, right: 54.0, top: 54.0, bottom: 54.0, cols: 2, col_gap: 24.0, line_numbers: true };

        let mut paras: Vec<Para> = Vec::new();
        paras.push(Para::text_para(PStyle::Title, "My Title"));
        let mut own = Para::text_para(PStyle::H1, "Own heading");
        own.style_id = Some("P2".into());
        paras.push(own);
        let mut custom = Para::text_para(PStyle::Body, "Custom styled");
        custom.style_id = Some("VofficeCustom:My Style".into());
        paras.push(custom);
        let mut caption = Para::new(PStyle::Body, vec![Run { text: "Figure 1".into(), b: true, ..Run::default() }, Run::plain(": A caption")]);
        caption.style_id = Some("Caption".into());
        caption.align = 1;
        paras.push(caption);
        let mut rich = Para::new(
            PStyle::Body,
            vec![
                Run::plain("Plain "),
                Run { text: "boldred".into(), b: true, color: 0xFFFF0000u32 as i32, size: 14.0, font: Some("Courier New".into()), hl: 0xFFFFFF00u32 as i32, u: true, u_style: 3, spacing: 1.5, small_caps: true, ..Run::default() },
                Run { text: " link".into(), link: Some("https://example.org/x".into()), ..Run::default() },
                Run { text: " jump".into(), link: Some("#Target".into()), ..Run::default() },
                Run { text: " «First Name»".into(), ..Run::default() },
                Run::plain(" note¹"),
                Run { text: " inserted".into(), rev: 1, ..Run::default() },
                Run { text: " deleted".into(), rev: 2, ..Run::default() },
            ],
        );
        rich.align = 3;
        rich.before = Some(6.0);
        rich.after = Some(3.0);
        rich.line = Some(1.5);
        rich.indent = 18.0;
        rich.first_line = -9.0;
        rich.drop_cap = true;
        let rich_index = paras.len();
        paras.push(rich);
        let mut bullet = Para::text_para(PStyle::Bullet, "Bullet two");
        bullet.level = 2;
        paras.push(bullet);
        let mut number = Para::text_para(PStyle::Number, "Number one");
        number.level = 1;
        paras.push(number);

        let mut table = Table::new(
            vec![
                vec!["Head".into(), "B".into(), "".into()],
                vec!["x".into(), "y".into(), "z".into()],
                vec!["".into(), "w".into(), "v".into()],
            ],
            true,
            Some(vec![2.0, 1.0, 1.0]),
        );
        table.spans = vec![((0, 1), (1, 2)), ((1, 0), (2, 1))];
        table.shading = vec![((0, 0), 0xFFD9E2F3u32 as i32)];
        table.text_dir = vec![((1, 1), 2)];
        table.cell_pad = 9.0;
        table.border_style = 1;
        table.repeat_header = true;
        let mut cell_para = Para::new(PStyle::Body, vec![Run { text: "Head".into(), b: true, color: 0xFF0000FFu32 as i32, ..Run::default() }]);
        cell_para.align = 1;
        table.rich = vec![((0, 0), vec![cell_para])];
        let mut table_para = Para::default();
        table_para.table = Some(table);
        paras.push(table_para);

        let mut image = Image::from_raw(tiny_png(), 0.5).unwrap();
        image.crop_l = 0.1;
        image.crop_t = 0.2;
        image.rotation = 90;
        image.wrap = 2;
        let mut image_para = Para::default();
        image_para.image = Some(image);
        paras.push(image_para);

        let mut box_para = Para::default();
        box_para.text_box = Some(TextBox { text: "Boxed\ntext".into(), shape: 1, fill: 0xFF00FF00u32 as i32 });
        paras.push(box_para);

        let mut section_end = Para::text_para(PStyle::Body, "End of section one");
        section_end.section_break = true;
        paras.push(section_end);
        let mut page2 = Para::text_para(PStyle::Body, "Section two");
        page2.page_break = true;
        paras.push(page2);

        let mut doc = Doc::new(paras, looks);
        doc.header = "Head {PAGE}".into();
        doc.footer = "Foot {PAGES}".into();
        doc.first_page = true;
        doc.first_header = "First head".into();
        doc.first_footer = "First foot".into();
        doc.watermark = "DRAFT".into();
        doc.footnotes = vec!["The note text".into()];
        doc.rev_author = "Tester".into();
        doc.sections = vec![SectionProps { header: "Second head".into(), footer: "Second foot".into() }];
        let image_index = doc.paras.iter().position(|p| p.image.is_some()).unwrap();
        doc.bookmarks = vec![
            Bookmark { name: "Target".into(), para: Some(rich_index) },
            Bookmark { name: "FigureMark".into(), para: Some(image_index) },
        ];
        doc.comments = vec![
            Comment {
                author: "Ann Author".into(),
                date: "2026-01-02T03:04:05Z".into(),
                text: "A comment".into(),
                para: Some(rich_index),
                quote: String::new(),
            },
            Comment { author: "Bob".into(), date: String::new(), text: "On the picture".into(), para: Some(image_index), quote: String::new() },
        ];

        let bytes = write(&doc);
        assert!(bytes.starts_with(b"PK"));
        let back = read(&bytes, false, true).unwrap();
        let t = text_of(&back);
        for marker in ["My Title", "Own heading", "Custom styled", "Figure 1: A caption", "boldred", "«First Name»", "Bullet two", "Number one", "Boxed", "End of section one", "Section two"] {
            assert!(t.contains(marker), "missing {marker} in {t}");
        }
        assert_eq!(back.paras.len(), doc.paras.len(), "para count");
        assert_eq!(back.paras[1].style, PStyle::H1);
        assert_eq!(back.paras[1].style_id.as_deref(), Some("P2"));
        assert_eq!(back.looks.id("P2").map(|l| l.font.as_str()), Some("Verdana"));
        assert_eq!(back.paras[2].style_id.as_deref(), Some("VofficeCustom:My Style"));
        let cl = back.looks.id("VofficeCustom:My Style").expect("custom look");
        assert_eq!(cl.font, "Georgia");
        assert_eq!(cl.size_pt, 14.0);
        assert!(cl.bold);
        assert_eq!(back.paras[3].style_id.as_deref(), Some("Caption"));
        let rich_back = &back.paras[rich_index];
        assert_eq!(rich_back.align, 3);
        assert_eq!(rich_back.before, Some(6.0));
        assert_eq!(rich_back.after, Some(3.0));
        assert!(rich_back.drop_cap);
        let bold = rich_back.runs.iter().find(|r| r.text.contains("boldred")).expect("bold run");
        assert!(bold.b && bold.u && bold.u_style == 3 && bold.small_caps);
        assert_eq!(bold.color, 0xFFFF0000u32 as i32);
        assert_eq!(bold.hl, 0xFFFFFF00u32 as i32);
        assert_eq!(bold.font.as_deref(), Some("Courier New"));
        assert!(rich_back.runs.iter().any(|r| r.link.as_deref() == Some("https://example.org/x")));
        assert!(rich_back.runs.iter().any(|r| r.link.as_deref() == Some("#Target")));
        assert!(rich_back.runs.iter().any(|r| r.rev == 1 && r.text.contains("inserted")));
        assert!(rich_back.runs.iter().any(|r| r.rev == 2 && r.text.contains("deleted")));
        assert_eq!(back.tracked_changes, 2);
        assert_eq!(back.rev_author, "Tester");
        assert_eq!(back.footnotes, vec!["The note text".to_string()]);
        let bullet_back = back.paras.iter().find(|p| p.text() == "Bullet two").unwrap();
        assert_eq!((bullet_back.style, bullet_back.level), (PStyle::Bullet, 2));
        let number_back = back.paras.iter().find(|p| p.text() == "Number one").unwrap();
        assert_eq!((number_back.style, number_back.level), (PStyle::Number, 1));

        let table_back = back.paras.iter().find_map(|p| p.table.as_ref()).expect("table back");
        assert_eq!(table_back.rows, doc.paras.iter().find_map(|p| p.table.as_ref()).unwrap().rows);
        assert!(table_back.borders && table_back.repeat_header);
        assert_eq!(table_back.border_style, 1);
        assert_eq!(table_back.cell_pad, 9.0);
        assert!(table_back.spans.contains(&((0, 1), (1, 2))), "spans {:?}", table_back.spans);
        assert!(table_back.spans.contains(&((1, 0), (2, 1))), "spans {:?}", table_back.spans);
        assert!(table_back.shading.contains(&((0, 0), 0xFFD9E2F3u32 as i32)));
        assert!(table_back.text_dir.contains(&((1, 1), 2)));
        let rich_cell = table_back.rich_at(0, 0).expect("rich cell");
        assert!(rich_cell[0].runs[0].b);
        assert_eq!(rich_cell[0].align, 1);

        let image_back = back.paras.iter().find_map(|p| p.image.as_ref()).expect("image back");
        assert_eq!(image_back.ext, "png");
        assert!((image_back.frac - 0.5).abs() < 0.01, "frac {}", image_back.frac);
        assert!((image_back.crop_l - 0.1).abs() < 0.001 && (image_back.crop_t - 0.2).abs() < 0.001);
        assert_eq!(image_back.rotation, 90);
        assert_eq!(image_back.wrap, 2);

        let box_back = back.paras.iter().find_map(|p| p.text_box.as_ref()).expect("text box back");
        assert_eq!(box_back.text, "Boxed\ntext");
        assert_eq!(box_back.shape, 1);
        assert_eq!(box_back.fill, 0xFF00FF00u32 as i32);

        assert!(back.paras.iter().any(|p| p.section_break && p.text() == "End of section one"));
        assert!(back.paras.iter().any(|p| p.page_break && p.text() == "Section two"));
        assert_eq!(back.header, "Head {PAGE}");
        assert_eq!(back.footer, "Foot {PAGES}");
        assert!(back.first_page);
        assert_eq!(back.first_header, "First head");
        assert_eq!(back.first_footer, "First foot");
        assert_eq!(back.watermark, "DRAFT");
        assert_eq!(back.sections.len(), 1);
        assert_eq!(back.sections[0].header, "Second head");
        assert_eq!(back.sections[0].footer, "Second foot");
        assert_eq!(back.looks.page.cols, 2);
        assert!(back.looks.page.line_numbers);
        assert!(back.looks.page.w > back.looks.page.h, "landscape kept");
        assert_eq!(back.bookmarks.len(), 2);
        assert_eq!(back.bookmarks[0].name, "Target");
        assert_eq!(back.bookmarks[0].para, Some(rich_index));
        assert_eq!(back.bookmarks[1].name, "FigureMark");
        assert_eq!(back.bookmarks[1].para, Some(image_index));
        assert_eq!(back.comments.len(), 2);
        assert_eq!(back.comments[0].author, "Ann Author");
        assert_eq!(back.comments[0].para, Some(rich_index));
        assert!(back.comments[0].quote.contains("boldred"), "quote {:?}", back.comments[0].quote);
        assert_eq!(back.comments[1].para, Some(image_index));

        // Accept / reject of the same written file.
        let accepted = read(&bytes, false, false).unwrap();
        assert!(text_of(&accepted).contains("inserted"));
        assert!(!text_of(&accepted).contains("deleted"));
        let rejected = read(&bytes, true, false).unwrap();
        assert!(!text_of(&rejected).contains("inserted"));
        assert!(text_of(&rejected).contains("deleted"));
    }

    #[test]
    fn omml_checkbox_sdt_and_notes_merge() {
        let body = concat!(
            "<w:p><w:r><w:t>Eq </w:t></w:r><m:oMath><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num>",
            "<m:den><m:r><m:t>b</m:t></m:r></m:den></m:f><m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e>",
            "<m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:oMath></w:p>",
            "<w:p><w:sdt><w:sdtPr><w14:checkbox><w14:checked w14:val=\"1\"/></w14:checkbox></w:sdtPr>",
            "<w:sdtContent><w:r><w:t>☑</w:t></w:r></w:sdtContent></w:sdt><w:r><w:t> done</w:t></w:r></w:p>",
            "<w:p><w:sdt><w:sdtPr><w14:checkbox><w14:checked w14:val=\"0\"/></w14:checkbox></w:sdtPr>",
            "<w:sdtContent><w:r><w:t>☐</w:t></w:r></w:sdtContent></w:sdt><w:r><w:t> todo</w:t></w:r></w:p>",
            "<w:p><w:sdt><w:sdtPr/><w:sdtContent><w:r><w:t>controlled</w:t></w:r></w:sdtContent></w:sdt></w:p>",
            "<w:p><w:r><w:t>foot</w:t></w:r><w:r><w:footnoteReference w:id=\"5\"/></w:r>",
            "<w:r><w:t> end</w:t></w:r><w:r><w:endnoteReference w:id=\"7\"/></w:r></w:p>",
        );
        let footnotes = "<?xml version=\"1.0\"?><w:footnotes xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
                         <w:footnote w:type=\"separator\" w:id=\"-1\"><w:p/></w:footnote>\
                         <w:footnote w:id=\"5\"><w:p><w:r><w:t>Foot text</w:t></w:r></w:p></w:footnote></w:footnotes>";
        let endnotes = "<?xml version=\"1.0\"?><w:endnotes xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
                        <w:endnote w:id=\"7\"><w:p><w:r><w:t>End text</w:t></w:r></w:p></w:endnote></w:endnotes>";
        let d = read(&make_docx(body, &[("word/footnotes.xml", footnotes), ("word/endnotes.xml", endnotes)], ""), false, false).unwrap();
        let t = text_of(&d);
        assert!(t.contains("Eq a/bx^2"), "equation text: {t}");
        assert!(t.contains("☑ done"), "checked box: {t}");
        assert!(t.contains("☐ todo"), "unchecked box: {t}");
        assert!(t.contains("controlled"));
        assert_eq!(d.footnotes, vec!["Foot text".to_string(), "End text".to_string()]);
        assert!(t.contains('¹') && t.contains('²'), "note marks: {t}");
        // Glyphs and equation text survive a save as ordinary text.
        let back = read(&write(&d), false, false).unwrap();
        let bt = text_of(&back);
        assert!(bt.contains('☑') && bt.contains('☐') && bt.contains("a/b"), "round trip: {bt}");
    }

    #[test]
    fn undecodable_picture_gets_stand_in() {
        // An EMF the platform may or may not decode: kept as bytes, with a stand-in before it.
        let body = concat!(
            "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"2865755\" cy=\"1000000\"/>",
            "<a:graphic><a:graphicData><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">",
            "<pic:blipFill><a:blip r:embed=\"rId1\"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>",
            "</wp:inline></w:drawing></w:r></w:p>",
            "<w:p><w:r><w:t>after</w:t></w:r></w:p>",
        );
        let rels = "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/image1.emf\"/>";
        let bytes = make_docx(body, &[("word/media/image1.emf", "not really an emf")], rels);
        let d = read(&bytes, false, false).unwrap();
        assert_eq!(d.paras.len(), 3, "paras {:?}", d.paras.iter().map(|p| p.text()).collect::<Vec<_>>());
        assert!(d.paras[0].stand_in && d.paras[0].text().is_empty());
        let im = d.paras[1].image.as_ref().expect("image kept");
        assert_eq!(im.ext, "");
        assert_eq!((im.w, im.h), (0, 0));
        assert!((im.frac - 0.5).abs() < 0.01);
        assert_eq!(d.paras[2].text(), "after");
    }

    #[test]
    fn invalid_and_empty() {
        assert!(read(b"plain words, not a word file", false, false).is_err());
        assert!(read(&make_docx("", &[], ""), false, false).is_ok());
        let empty = Doc::new(Vec::new(), Looks::default_looks());
        let back = read(&write(&empty), false, false).unwrap();
        assert_eq!(back.paras.len(), 1);
        assert!(back.paras[0].text().is_empty());
    }

}
