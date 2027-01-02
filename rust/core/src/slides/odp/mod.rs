//! The `.odp` / `.fodp` codec: reading a presentation the way LibreOffice Impress lays it out, editing the
//! original package in place ([`OdpDoc`], the Kotlin `OdpDoc` + `OdpReader`), and writing a deck from scratch
//! ([`write_deck`], the Kotlin `Odp.write`). Formatting lives in a chain of styles (a span's automatic style,
//! its paragraph style, the frame's presentation/graphic style and that style's parents, often in styles.xml);
//! every property is looked up along that chain. The page size comes from the page layout of the master pages
//! the slides actually use. Master artwork is drawn under each slide but is not editable; a slide's own shapes
//! keep their place on the page as [`SShape::key`], and editable paragraphs carry a `ref_id` naming the
//! paragraph (or, after a line break, the span) inside the editor that [`DeckEditor::set_text`] rewrites.
//!
//! A flat `.fodp` is converted to the package entries it stands for ([`entries_of`], the Kotlin `FlatOdf`), so
//! [`read`], [`OdpDoc::from_bytes`] and [`OdpDoc::new`] all take either form; saving always writes a zipped
//! `.odp` package, as the Kotlin editor does.

use crate::odf_geom;
use super::arrange::{bounds, reorder, resize_group, Rect, ZMove};
use super::fx::{self, Anim, EffectClass, Transition, Trigger};
use super::geom;
use super::layout::{self, LayoutBox, Role};
use super::model::{sanitize, sanitize_objects, MAX_GROUP_DEPTH, 
    connectors, effects, entry_map, fill_color, media, read_entries, set_entry, write_entries, Caps, Deck,
    DeckEditor, Entries, ImageInput, LineFmt, ObjClip, ParaEdit, Picture, SChart, SConnector, SCrop, SLine, SMedia, SObject, SRun, SShape,
    SlideM,
};
use super::shapes;
use super::size::{self, Fit};
use super::style::{self, Fill, ShapeStyle};
use super::theme::{self, Theme};
use crate::xml::{esc, odf_line, odf_text, parse as parse_xml, Item, Node};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

// ------------------------------------------------------------------ small helpers (Odf.kt)

/// An ODF length in points ("1.5cm", "2mm", "1in", "12pt", "16px"); a bare number is points.
fn pt(s: Option<&str>) -> Option<f32> {
    let s = s?.trim();
    let (num, unit) = match s.find(|c: char| c.is_ascii_alphabetic()) {
        Some(i) => s.split_at(i),
        None => (s, ""),
    };
    let num = num.trim();
    if num.is_empty() || !num.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-') {
        return None;
    }
    let v: f32 = num.parse().ok()?;
    Some(match unit.trim() {
        "cm" => v * 28.3465,
        "mm" => v * 2.83465,
        "in" => v * 72.0,
        "px" => v * 0.75,
        "pt" | "" => v,
        _ => return None,
    })
}

/// Points as an ODF length in centimetres, as the Kotlin editor writes them.
fn cm(pt: f32) -> String {
    format!("{:.3}cm", pt / 28.3465)
}

fn hex(c: i32) -> String {
    format!("#{:06x}", c & 0xFF_FFFF)
}

/// A `#rrggbb` colour as opaque ARGB.
fn color(v: Option<&str>) -> Option<i32> {
    let v = v?.strip_prefix('#')?;
    i64::from_str_radix(v, 16).ok().map(|n| (0xFF00_0000_i64 | n) as i32)
}

fn rgb(v: &str) -> Option<i32> {
    i64::from_str_radix(v.strip_prefix('#').unwrap_or(v), 16).ok().map(|n| (0xFF00_0000_i64 | n) as i32)
}

/// The words of a paragraph.
pub(crate) fn words_of(n: &Node) -> String {
    plain(n)
}

/// Plain text of a paragraph-like node (keeps spaces/tabs; notes, annotations and alt text are not text).
fn plain(n: &Node) -> String {
    fn walk(n: &Node, sb: &mut String) {
        if n.order.is_empty() {
            sb.push_str(&n.text);
            for c in &n.children {
                child(c, sb);
            }
            return;
        }
        for item in &n.order {
            match item {
                Item::Text(t) => sb.push_str(t),
                Item::Child(i) => {
                    if let Some(c) = n.children.get(*i) {
                        child(c, sb);
                    }
                }
            }
        }
    }
    fn child(c: &Node, sb: &mut String) {
        match c.name.as_str() {
            "#text" => sb.push_str(&c.text),
            "text:s" => {
                let k = c.attr("text:c").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1);
                for _ in 0..k.min(10_000) {
                    sb.push(' ');
                }
            }
            "text:tab" => sb.push('\t'),
            "text:line-break" => sb.push(' '),
            "text:note" | "office:annotation" | "svg:desc" | "svg:title" => {}
            _ => walk(c, sb),
        }
    }
    let mut sb = String::new();
    walk(n, &mut sb);
    sb
}

/// The label of item `n` of a numbered list level (style:num-format 1 / a / A / i / I, with prefix and suffix).
fn list_number(level: &Node, n: i32) -> String {
    fn roman(v: i32) -> String {
        let vals = [1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1];
        let syms = ["m", "cm", "d", "cd", "c", "xc", "l", "xl", "x", "ix", "v", "iv", "i"];
        let mut x = v;
        let mut sb = String::new();
        for k in 0..vals.len() {
            while x >= vals[k] {
                sb.push_str(syms[k]);
                x -= vals[k];
            }
        }
        sb
    }
    fn alpha(v: i32) -> String {
        let mut x = v;
        let mut sb = String::new();
        while x > 0 {
            x -= 1;
            sb.insert(0, (b'a' + (x % 26) as u8) as char);
            x /= 26;
        }
        sb
    }
    let core = match level.attr("style:num-format") {
        Some("a") => alpha(n),
        Some("A") => alpha(n).to_uppercase(),
        Some("i") => roman(n),
        Some("I") => roman(n).to_uppercase(),
        Some("") => String::new(),
        _ => n.to_string(),
    };
    format!("{}{}{}", level.attr("style:num-prefix").unwrap_or(""), core, level.attr("style:num-suffix").unwrap_or(""))
}

/// Element id -> the click (1, 2...) on which an entrance effect of the page's main sequence shows it, and its effect.
fn click_builds(page: &Node) -> HashMap<String, (i32, i32)> {
    let mut out = HashMap::new();
    let Some(main) = page.all("anim:seq").into_iter().find(|s| s.attr("presentation:node-type") == Some("main-sequence")) else {
        return out;
    };
    for (i, click) in main.kids("anim:par").enumerate() {
        for eff in click.all("anim:par").into_iter().filter(|e| e.attr("presentation:preset-class") == Some("entrance")) {
            fn walk(n: &Node, out: &mut HashMap<String, (i32, i32)>, v: (i32, i32)) {
                for c in &n.children {
                    if let Some(t) = c.attr("smil:targetElement") {
                        out.entry(t.to_string()).or_insert(v);
                    }
                    walk(c, out, v);
                }
            }
            walk(eff, &mut out, (i as i32 + 1, effects::from_odf(eff.attr("presentation:preset-id"))));
        }
    }
    out
}

/// Solid fill colour (ARGB) of a graphic style in content.xml, or null.
fn style_fill(root: &Node, name: Option<&str>) -> Option<i32> {
    let name = name?;
    let c = root
        .all("style:style")
        .into_iter()
        .find(|s| s.attr("style:name") == Some(name))?
        .child("style:graphic-properties")?
        .attr("draw:fill-color")?;
    rgb(c)
}

pub(crate) fn mixed_xml(n: &Node) -> String {
    let mut s = String::new();
    n.to_mixed_xml(&mut s);
    s
}

fn parse_fragment(xml: &str) -> Node {
    parse_xml(xml.as_bytes()).unwrap_or_else(|_| Node::new("empty", &[]))
}

// ------------------------------------------------------------------ node editing helpers
// The Kotlin DOM keeps "#text" children; here mixed content is Node::order, so structural edits rebuild the
// order from the children (dropping whitespace runs) and text edits set the order explicitly.

fn set_node_text(n: &mut Node, s: &str) {
    n.children.clear();
    n.text = s.to_string();
    n.order = if s.is_empty() { Vec::new() } else { vec![Item::Text(s.to_string())] };
}

fn text_el(name: &str, attrs: &[(&str, &str)], s: &str) -> Node {
    let mut n = Node::new(name, attrs);
    set_node_text(&mut n, s);
    n
}

fn rebuild_order(n: &mut Node) {
    n.order = (0..n.children.len()).map(Item::Child).collect();
    n.text.clear();
}

fn set_children(n: &mut Node, kids: Vec<Node>) {
    n.children = kids;
    rebuild_order(n);
}

fn insert_children(n: &mut Node, at: usize, kids: Vec<Node>) {
    let at = at.min(n.children.len());
    let tail = n.children.split_off(at);
    n.children.extend(kids);
    n.children.extend(tail);
    rebuild_order(n);
}

/// Removes the children matching `f`; `clear_text` also drops the node's own text runs (cell/paragraph rewrites).
fn remove_children(n: &mut Node, clear_text: bool, mut f: impl FnMut(&Node) -> bool) {
    n.retain_children(|c| !f(c));
    if clear_text {
        n.order.retain(|i| matches!(i, Item::Child(_)));
        n.text.clear();
    }
}

fn node_at<'a>(root: &'a Node, path: &[usize]) -> Option<&'a Node> {
    let mut n = root;
    for &i in path {
        n = n.children.get(i)?;
    }
    Some(n)
}

fn node_at_mut<'a>(root: &'a mut Node, path: &[usize]) -> Option<&'a mut Node> {
    let mut n = root;
    for &i in path {
        n = n.children.get_mut(i)?;
    }
    Some(n)
}

/// The path of the first descendant (or self) with this name, in document order.
fn find_path(root: &Node, name: &str) -> Option<Vec<usize>> {
    fn walk(n: &Node, name: &str, path: &mut Vec<usize>) -> bool {
        if n.name == name {
            return true;
        }
        for (i, c) in n.children.iter().enumerate() {
            path.push(i);
            if walk(c, name, path) {
                return true;
            }
            path.pop();
        }
        false
    }
    let mut path = Vec::new();
    walk(root, name, &mut path).then_some(path)
}

/// Paths of every descendant with this name, in document order.
fn all_paths(root: &Node, name: &str) -> Vec<Vec<usize>> {
    fn walk(n: &Node, name: &str, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        for (i, c) in n.children.iter().enumerate() {
            path.push(i);
            if c.name == name {
                out.push(path.clone());
            }
            walk(c, name, path, out);
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(root, name, &mut Vec::new(), &mut out);
    out
}

fn strip_ids(n: &mut Node) {
    n.set_attr("xml:id", None);
    n.set_attr("draw:id", None);
    for c in &mut n.children {
        strip_ids(c);
    }
}

fn declare_ns(root: &mut Node, pairs: &[(&str, &str)]) {
    for (k, v) in pairs {
        if root.attr(k).is_none() {
            root.attrs.push((k.to_string(), v.to_string()));
        }
    }
}

/// The namespaces the look attributes use (LibreOffice's loext for shadow blur and gradient steps).
fn declare_odf_namespaces(root: &mut Node) {
    declare_ns(
        root,
        &[
            ("xmlns:loext", "urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0"),
            ("xmlns:draw", "urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"),
            ("xmlns:svg", "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"),
            ("xmlns:xlink", "http://www.w3.org/1999/xlink"),
        ],
    );
}

/// The page size in points. A size that is missing, not a number, zero, negative or outside 0.1 to 200 inches cannot
/// be the real one (shapes would get infinite or near-zero boxes): Impress's own default, 28 x 15.75 cm, is used.
fn page_dims(w: Option<f32>, h: Option<f32>) -> (f32, f32) {
    let ok = |v: f32| v.is_finite() && (7.2..=14_400.0).contains(&v);
    match (w, h) {
        (Some(w), Some(h)) if ok(w) && ok(h) => (w, h),
        _ => (794.0, 446.0),
    }
}

/// True when the package's manifest says that content.xml is encrypted (a file saved with a password).
fn encrypted(entries: &Entries) -> bool {
    entry(entries, "META-INF/manifest.xml").and_then(|b| parse_xml(b).ok()).is_some_and(|m| {
        m.all("manifest:file-entry")
            .iter()
            .any(|e| matches!(e.attr("manifest:full-path"), Some("content.xml" | "encrypted-package")) && e.child("manifest:encryption-data").is_some())
    })
}

fn entry<'a>(entries: &'a Entries, name: &str) -> Option<&'a [u8]> {
    entries.iter().rev().find(|(n, _)| n == name).map(|(_, b)| b.as_slice())
}

// ------------------------------------------------------------------ the reader (OdpRead.kt)


// ------------------------------------------------------------------ packages (zip or flat .fodp)


// ------------------------------------------------------------------ reading a whole deck

/// Reads an .odp/.fodp deck (the Kotlin `Odf.readOdp`): the full reader, with the simple fallback when the
/// full one cannot make sense of the file.
pub fn read(data: &[u8]) -> Result<Deck, String> {
    let entries = entries_of(data)?;
    if encrypted(&entries) {
        return Err(crate::office_crypto::PASSWORD_NEEDED.into());
    }
    let mut root = crate::xml::parse_lenient(entry(&entries, "content.xml").ok_or("Not an OpenDocument file")?)?;
    crate::xml::odf_spaces(&mut root);
    let pages: Vec<(Option<Vec<usize>>, &Node)> =
        all_paths(&root, "draw:page").into_iter().filter_map(|p| node_at(&root, &p).map(|n| (Some(p), n))).collect();
    Ok(odp_deck(&entries, &root, &pages, false).0)
}

/// Gives the look of single elements of an OpenDocument drawing.
pub(crate) struct Drawer<'a>(Reader<'a>);

impl<'a> Drawer<'a> {
    pub(crate) fn new(entries: &'a Entries, content: &Node) -> Drawer<'a> {
        Drawer(Reader::new(entries, content))
    }

    /// The shapes of an element, in a box (left, top, width, height in points) that is its whole page.
    pub(crate) fn shapes(&self, n: &Node, [x, y, w, h]: [f32; 4]) -> Vec<SShape> {
        let mut out = Vec::new();
        if w > 0.0 && h > 0.0 {
            self.0.shape(n, &None, w, h, &mut out);
            for s in &mut out {
                s.x -= x / w;
                s.y -= y / h;
            }
        }
        out
    }
}

/// How elements of an OpenDocument drawing look, each one in its box.
pub(crate) fn drawing_shapes(entries: &Entries, root: &Node, elements: &[(&Node, [f32; 4])]) -> Vec<Vec<SShape>> {
    let drawer = Drawer::new(entries, root);
    elements.iter().map(|(n, b)| drawer.shapes(n, *b)).collect()
}

/// The deck plus the paragraph paths its lines' `ref_id`s name (1-based, in registration order).
fn odp_deck(entries: &Entries, root: &Node, pages: &[(Option<Vec<usize>>, &Node)], exact: bool) -> (Deck, Vec<Vec<usize>>) {
    let mut reader = Reader::new(entries, root);
    reader.exact = exact;
    let deck = reader.deck(pages);
    let refs = reader.refs.borrow().clone();
    // The simple fallback stands in when the full reader finds no slide at all in a file that has pages
    // with frames (the Kotlin runCatching around OdpReader).
    if !pages.is_empty() && deck.slides.iter().all(|s| s.shapes.is_empty()) && pages.iter().any(|(_, p)| !p.all("draw:frame").is_empty()) {
        let reader = Reader::new(entries, root);
        let deck = simple_deck(entries, root, pages, &reader);
        let refs = reader.refs.borrow().clone();
        if deck.slides.iter().any(|s| !s.shapes.is_empty()) {
            return (deck, refs);
        }
    }
    (deck, refs)
}

/// The fallback reading: frames and custom shapes at face value, no style chains.
fn simple_deck(entries: &Entries, root: &Node, pages: &[(Option<Vec<usize>>, &Node)], reader: &Reader) -> Deck {
    let pl = entry(entries, "styles.xml")
        .and_then(|b| parse_xml(b).ok())
        .and_then(|st| st.all("style:page-layout-properties").into_iter().next().cloned());
    let (w, h) = page_dims(pt(pl.as_ref().and_then(|p| p.attr("fo:page-width"))), pt(pl.as_ref().and_then(|p| p.attr("fo:page-height"))));
    let map = entry_map(entries);
    let mut slides: Vec<SlideM> = Vec::new();
    for (page_path, page) in pages {
        let mut shapes: Vec<SShape> = Vec::new();
        for fr_path in all_paths(page, "draw:frame") {
            let Some(fr) = node_at(page, &fr_path) else { continue };
            let x = pt(fr.attr("svg:x")).unwrap_or(0.0) / w;
            let y = pt(fr.attr("svg:y")).unwrap_or(0.0) / h;
            let fw = pt(fr.attr("svg:width")).unwrap_or(w) / w;
            let fh = pt(fr.attr("svg:height")).unwrap_or(h) / h;
            let cls = fr.attr("presentation:class").unwrap_or("");
            if let Some(tb) = fr.child("draw:text-box") {
                let size = match cls {
                    "title" => 34.0,
                    "subtitle" => 24.0,
                    "outline" => 20.0,
                    _ => 18.0,
                };
                let tb_path = page_path.as_ref().map(|p| {
                    let mut p = p.clone();
                    p.extend(fr_path.iter());
                    p.push(fr.children.iter().position(|c| std::ptr::eq(c, tb)).unwrap_or(0));
                    p
                });
                let lines: Vec<SLine> = all_paths(tb, "text:p")
                    .into_iter()
                    .filter_map(|pp| {
                        let p = node_at(tb, &pp)?;
                        let text = plain(p);
                        if text.trim().is_empty() {
                            return None;
                        }
                        let full = tb_path.as_ref().map(|base| {
                            let mut f = base.clone();
                            f.extend(pp.iter());
                            f
                        });
                        Some(SLine {
                            text: text.trim().to_string(),
                            size_pt: size,
                            bold: cls == "title",
                            bullet: cls == "outline",
                            ref_id: reader.register(&full),
                            ..Default::default()
                        })
                    })
                    .collect();
                if !lines.is_empty() {
                    shapes.push(SShape { x, y, w: fw, h: fh, lines, center: cls == "title" && slides.is_empty(), ..Default::default() });
                }
            }
            if let Some(href) = fr.child("draw:image").and_then(|i| i.attr("xlink:href")) {
                if let Some(bytes) = map.get(href) {
                    if let Some(pic) = Picture::of(bytes.to_vec()) {
                        shapes.push(SShape { x, y, w: fw, h: fh, image: Some(pic), ..Default::default() });
                    }
                }
            }
        }
        for cs in page.all("draw:custom-shape") {
            let x = pt(cs.attr("svg:x")).unwrap_or(0.0) / w;
            let y = pt(cs.attr("svg:y")).unwrap_or(0.0) / h;
            let fw = pt(cs.attr("svg:width")).unwrap_or(w) / w;
            let fh = pt(cs.attr("svg:height")).unwrap_or(h) / h;
            let geom_name = match cs.child("draw:enhanced-geometry").and_then(|e| e.attr("draw:type")) {
                Some("ellipse") => "ellipse",
                Some("round-rectangle") => "roundRect",
                Some("isosceles-triangle") => "triangle",
                Some("right-arrow") => "rightArrow",
                Some("star5") => "star5",
                _ => "rect",
            };
            shapes.push(SShape {
                x,
                y,
                w: fw,
                h: fh,
                fill: style_fill(root, cs.attr("draw:style-name")),
                geom: geom_name.to_string(),
                ..Default::default()
            });
        }
        slides.push(SlideM { shapes, ..Default::default() });
    }
    Deck { slides: if slides.is_empty() { vec![SlideM::default()] } else { slides }, w_pt: w, h_pt: h }
}

// ------------------------------------------------------------------ the in-place editor (Odp.kt)

/// An opened .odp edited **in place**: text, slide order, duplicate and delete are applied to content.xml, so
/// images, master pages, styles and transitions of the source file are kept untouched.
#[derive(Clone)]
pub struct OdpDoc {
    entries: Entries,
    root: Node,
    holder_path: Vec<usize>,
    version: i32,
    changed: bool,
    page_w: f32,
    page_h: f32,
    /// Paragraph paths issued as line `ref_id`s (1-based index into this list).
    refs: Vec<Vec<usize>>,
    /// How many older ones were forgotten.
    refs_from: i64,
    exact: bool,
    styles_root: Option<Node>,
    /// False when the entries were not a presentation at all: the deck is one empty slide and saving writes
    /// the original entries back unchanged (the Kotlin constructor throws; `from_bytes` reports the error).
    valid: bool,
}

impl OdpDoc {
    /// Opens the package entries (a flat .fodp already converted, or use [`OdpDoc::from_bytes`]).
    pub fn new(entries: Entries) -> OdpDoc {
        match Self::try_new(entries.clone()) {
            Ok(doc) => doc,
            Err(_) => OdpDoc {
                entries,
                root: parse_fragment(
                    "<office:document-content><office:body><office:presentation><draw:page draw:name=\"page1\"/></office:presentation></office:body></office:document-content>",
                ),
                holder_path: vec![0, 0],
                version: 0,
                changed: false,
                page_w: 794.0,
                page_h: 446.0,
                refs: Vec::new(),
            refs_from: 0,
            exact: false,
                styles_root: None,
                valid: false,
            },
        }
    }

    /// Opens .odp or .fodp bytes.
    pub fn from_bytes(data: &[u8]) -> Result<OdpDoc, String> {
        Self::try_new(entries_of(data)?)
    }

    pub fn try_new(entries: Entries) -> Result<OdpDoc, String> {
        if encrypted(&entries) {
            return Err(crate::office_crypto::PASSWORD_NEEDED.into());
        }
        // A content part that is cut short or damaged keeps the pages before the damage.
        let mut root = crate::xml::parse_lenient(entry(&entries, "content.xml").ok_or("Not an .odp file")?)?;
        crate::xml::odf_spaces(&mut root);
        let holder_path = find_path(&root, "office:presentation").ok_or("This presentation has no slides.")?;
        let holder = node_at(&root, &holder_path).ok_or("This presentation has no slides.")?;
        let pages: Vec<&Node> = holder.children.iter().filter(|c| c.name == "draw:page").collect();
        if pages.is_empty() {
            return Err("This presentation has no slides.".into());
        }
        // The slide size of the master page, as the reader draws it.
        let (page_w, page_h) = Reader::new(&entries, &root).page_size(&pages);
        Ok(OdpDoc {
            entries,
            root,
            holder_path,
            version: 0,
            changed: false,
            page_w,
            page_h,
            refs: Vec::new(),
            refs_from: 0,
            exact: false,
            styles_root: None,
            valid: true,
        })
    }

    fn bump(&mut self) {
        self.changed = true;
        self.version += 1;
    }

    fn holder(&self) -> &Node {
        node_at(&self.root, &self.holder_path).unwrap_or(&self.root)
    }

    fn holder_mut(&mut self) -> &mut Node {
        // A holder path that no longer points at a node falls back to the root, as holder() does.
        let path = if node_at(&self.root, &self.holder_path).is_some() { self.holder_path.clone() } else { Vec::new() };
        let mut n = &mut self.root;
        for i in path {
            n = &mut n.children[i];
        }
        n
    }

    /// Child indices of the pages inside the holder, in slide order.
    fn page_slots(&self) -> Vec<usize> {
        self.holder().children.iter().enumerate().filter(|(_, c)| c.name == "draw:page").map(|(i, _)| i).collect()
    }

    fn page_count(&self) -> usize {
        self.page_slots().len()
    }

    fn page_path(&self, slide: i32) -> Option<Vec<usize>> {
        let slot = *self.page_slots().get(usize::try_from(slide).ok()?)?;
        let mut p = self.holder_path.clone();
        p.push(slot);
        Some(p)
    }

    fn page(&self, slide: i32) -> Option<&Node> {
        node_at(&self.root, &self.page_path(slide)?)
    }

    fn page_mut(&mut self, slide: i32) -> Option<&mut Node> {
        let path = self.page_path(slide)?;
        node_at_mut(&mut self.root, &path)
    }

    fn ref_path(&self, ref_id: i64) -> Option<Vec<usize>> {
        self.refs.get(usize::try_from(ref_id - 1 - self.refs_from).ok()?).cloned()
    }

    // -------------------------------------------------------------- styles in content.xml

    fn styles_path(&self) -> Option<Vec<usize>> {
        find_path(&self.root, "office:automatic-styles")
    }

    fn style_node(&self, name: Option<&str>) -> Option<&Node> {
        let name = name?;
        let styles = node_at(&self.root, &self.styles_path()?)?;
        styles.children.iter().find(|c| c.name == "style:style" && c.attr("style:name") == Some(name))
    }

    fn add_style(&mut self, xml: &str) {
        let node = parse_fragment(xml);
        if let Some(path) = self.styles_path() {
            if let Some(styles) = node_at_mut(&mut self.root, &path) {
                styles.add(node);
            }
        }
    }

    /// An unused automatic style name with `prefix`.
    fn fresh_style(&self, prefix: &str) -> String {
        let used: HashSet<String> = self
            .styles_path()
            .and_then(|p| node_at(&self.root, &p))
            .map(|s| s.children.iter().filter_map(|c| c.attr("style:name")).map(|n| n.to_string()).collect())
            .unwrap_or_default();
        let mut k = 1;
        while used.contains(&format!("{prefix}{k}")) {
            k += 1;
        }
        format!("{prefix}{k}")
    }

    fn text_style(&mut self, size: f32, bold: bool) -> String {
        let name = format!("VofT{}{}", size as i32, if bold { "b" } else { "" });
        if self.style_node(Some(&name)).is_none() {
            self.add_style(&format!(
                "<style:style style:name=\"{name}\" style:family=\"text\"><style:text-properties fo:font-size=\"{}pt\"{}/></style:style>",
                size as i32,
                if bold { " fo:font-weight=\"bold\" style:font-weight-asian=\"bold\" style:font-weight-complex=\"bold\"" } else { "" }
            ));
        }
        name
    }

    fn para_style(&mut self, center: bool) -> String {
        let name = if center { "VofPc" } else { "VofPl" };
        if self.style_node(Some(name)).is_none() {
            self.add_style(&format!(
                "<style:style style:name=\"{name}\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"{}\"/></style:style>",
                if center { "center" } else { "start" }
            ));
        }
        name.to_string()
    }

    fn frame_style(&mut self, center: bool) -> String {
        let name = if center { "VofGc" } else { "VofGt" };
        if self.style_node(Some(name)).is_none() {
            self.add_style(&format!(
                "<style:style style:name=\"{name}\" style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\" \
                 draw:textarea-vertical-align=\"{}\" draw:auto-grow-height=\"false\" fo:min-height=\"0cm\"/></style:style>",
                if center { "middle" } else { "top" }
            ));
        }
        name.to_string()
    }

    /// Like `frame_style`, for a box that grows with its text.
    fn growing_style(&mut self) -> String {
        let name = "VofGg";
        if self.style_node(Some(name)).is_none() {
            self.add_style(&format!(
                "<style:style style:name=\"{name}\" style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\" \
                 draw:textarea-vertical-align=\"top\" draw:auto-grow-height=\"true\" fo:min-height=\"0cm\"/></style:style>"
            ));
        }
        name.to_string()
    }

    fn list_style(&mut self) -> String {
        let name = "VofL";
        let present = self
            .styles_path()
            .and_then(|p| node_at(&self.root, &p))
            .map(|s| s.children.iter().any(|c| c.attr("style:name") == Some(name)))
            .unwrap_or(false);
        if !present {
            self.add_style(
                "<text:list-style style:name=\"VofL\"><text:list-level-style-bullet text:level=\"1\" text:bullet-char=\"•\">\
                 <style:list-level-properties text:space-before=\"0cm\" text:min-label-width=\"0.9cm\"/></text:list-level-style-bullet></text:list-style>",
            );
        }
        name.to_string()
    }

    fn text_frame_xml(&mut self, id: i32, x: f32, y: f32, w: f32, h: f32, lines: &[String], size: f32, bold: bool, center: bool, bullet: bool) -> String {
        let ts = self.text_style(size, bold);
        let ps = self.para_style(center);
        let empty = vec![String::new()];
        let lines = if lines.is_empty() { &empty } else { lines };
        let body = if bullet {
            let ls = self.list_style();
            format!(
                "<text:list text:style-name=\"{ls}\">{}</text:list>",
                lines
                    .iter()
                    .map(|l| format!("<text:list-item><text:p text:style-name=\"{ps}\"><text:span text:style-name=\"{ts}\">{}</text:span></text:p></text:list-item>", odf_line(l)))
                    .collect::<String>()
            )
        } else {
            lines
                .iter()
                .map(|l| format!("<text:p text:style-name=\"{ps}\"><text:span text:style-name=\"{ts}\">{}</text:span></text:p>", odf_line(l)))
                .collect::<String>()
        };
        let fs = self.frame_style(center);
        format!(
            "<draw:frame draw:name=\"Voffice text {id}\" draw:style-name=\"{fs}\" draw:layer=\"layout\" svg:width=\"{}\" svg:height=\"{}\" svg:x=\"{}\" svg:y=\"{}\"><draw:text-box>{body}</draw:text-box></draw:frame>",
            cm(w * self.page_w),
            cm(h * self.page_h),
            cm(x * self.page_w),
            cm(y * self.page_h)
        )
    }

    // -------------------------------------------------------------- objects

    fn is_mine(n: &Node) -> bool {
        matches!(n.name.as_str(), "draw:frame" | "draw:custom-shape" | "draw:g" | "draw:connector")
            && n.attr("draw:name")
                .map(|name| name.starts_with("Voffice ") || name.starts_with("VOffice ") || name.starts_with("Documents "))
                .unwrap_or(false)
    }

    fn id_of(n: &Node) -> Option<i32> {
        n.attr("draw:name")?.rsplit(' ').next()?.parse().ok()
    }

    fn next_id(&self) -> i32 {
        let mut max = 0;
        for slot in self.page_slots() {
            for n in &self.holder().children[slot].children {
                if Self::is_mine(n) {
                    if let Some(id) = Self::id_of(n) {
                        max = max.max(id);
                    }
                }
            }
        }
        max + 1
    }

    fn kind_of(&self, n: &Node) -> String {
        match n.name.as_str() {
            "draw:connector" => {
                if n.attr("draw:type") == Some("line") { "straightConnector1".into() } else { "bentConnector3".into() }
            }
            "draw:frame" if n.child("draw:plugin").is_some() => {
                match media_of(&self.entries, n, None) {
                    Some(m) if m.kind == media::AUDIO => "audio".into(),
                    _ => "video".into(),
                }
            }
            "draw:frame" => {
                if n.child("draw:text-box").is_some() { "text".into() } else { "picture".into() }
            }
            _ => geom::from_odf(n.child("draw:enhanced-geometry").and_then(|e| e.attr("draw:type")).unwrap_or("")),
        }
    }

    /// Shapes placed by position and size (rotated ones, lines and groups are drawn but not moved here).
    fn editable(n: &Node) -> bool {
        (matches!(n.name.as_str(), "draw:frame" | "draw:custom-shape" | "draw:rect" | "draw:ellipse")
            && n.attr("svg:width").is_some()
            && n.attr("svg:height").is_some()
            && n.attr("draw:transform").is_none())
            || (n.name == "draw:g" && group_box(n).is_some())
            || (n.name == "draw:connector" && n.attr("svg:x1").is_some() && n.attr("svg:x2").is_some())
    }

    /// Shapes added here keep the number in their name; others are numbered by their place on the page.
    fn id_for(page: &Node, i: usize) -> Option<i32> {
        let n = &page.children[i];
        if Self::is_mine(n) { Self::id_of(n) } else { Some(100_000 + i as i32) }
    }

    fn index_of(page: &Node, id: i32) -> Option<usize> {
        page.children.iter().enumerate().find(|(i, n)| Self::editable(n) && Self::id_for(page, *i) == Some(id)).map(|(i, _)| i)
    }

    fn node_at_id(&self, slide: i32, id: i32) -> Option<(usize, &Node)> {
        let page = self.page(slide)?;
        let i = Self::index_of(page, id)?;
        Some((i, &page.children[i]))
    }

    fn style_key(n: &Node) -> &'static str {
        if n.attr("presentation:style-name").is_some() { "presentation:style-name" } else { "draw:style-name" }
    }

    fn graphic_props(&self, n: &Node) -> Option<&Node> {
        self.style_node(n.attr(Self::style_key(n)))?.child("style:graphic-properties")
    }

    /// A style of the shape's own, so changing it does not change other shapes that shared it. Returns its name.
    fn own_graphic_style(&mut self, slide: i32, i: usize) -> Option<String> {
        let page = self.page(slide)?.clone();
        let n = page.children.get(i)?;
        let key = Self::style_key(n);
        let cur = n.attr(key).map(|s| s.to_string());
        fn uses(x: &Node, key: &str, cur: &str) -> usize {
            (if x.attr(key) == Some(cur) { 1 } else { 0 }) + x.children.iter().map(|c| uses(c, key, cur)).sum::<usize>()
        }
        let users = match &cur {
            None => 0,
            Some(cur) => self.page_slots().iter().map(|&slot| uses(&self.holder().children[slot], key, cur)).sum(),
        };
        let existing = cur.as_deref().and_then(|name| self.style_node(Some(name))).cloned();
        let name = if let (Some(st), Some(cur)) = (&existing, &cur) {
            if users <= 1 {
                let _ = st;
                cur.clone()
            } else {
                self.copy_style(st, key)
            }
        } else {
            let name = self.fresh_style("VofGr");
            let family = if key == "draw:style-name" { "graphic" } else { "presentation" };
            let mut st = Node::new("style:style", &[("style:family", family), ("style:name", &name)]);
            if let Some(path) = self.styles_path() {
                if let Some(styles) = node_at_mut(&mut self.root, &path) {
                    styles.add(std::mem::replace(&mut st, Node::new("empty", &[])));
                }
            }
            name
        };
        // point the shape at it and make sure it has graphic properties
        if let Some(page) = self.page_mut(slide) {
            if let Some(shape) = page.children.get_mut(i) {
                shape.set_attr(key, Some(&name));
            }
        }
        if let Some(st) = self.style_node_mut(&name) {
            if st.child("style:graphic-properties").is_none() {
                st.insert(0, Node::new("style:graphic-properties", &[]));
            }
        }
        Some(name)
    }

    fn copy_style(&mut self, st: &Node, _key: &str) -> String {
        let name = self.fresh_style("VofGr");
        let mut copy = st.clone();
        copy.set_attr("style:name", Some(&name));
        if let Some(path) = self.styles_path() {
            if let Some(styles) = node_at_mut(&mut self.root, &path) {
                styles.add(copy);
            }
        }
        name
    }

    fn style_node_mut(&mut self, name: &str) -> Option<&mut Node> {
        let path = self.styles_path()?;
        let styles = node_at_mut(&mut self.root, &path)?;
        styles.children.iter_mut().find(|c| c.name == "style:style" && c.attr("style:name") == Some(name))
    }

    fn set_graphic(&mut self, slide: i32, id: i32, attrs: &[(String, Option<String>)]) {
        let Some(page) = self.page(slide) else { return };
        let Some(i) = Self::index_of(page, id) else { return };
        // LibreOffice also keeps a fill on the frame's text style, which wins over the shape's.
        if attrs.iter().any(|(k, _)| k == "draw:fill") {
            let text_style = self.page(slide).and_then(|p| p.children[i].attr("draw:text-style-name")).map(|s| s.to_string());
            if let Some(name) = text_style {
                if let Some(st) = self.style_node_mut(&name) {
                    remove_children(st, false, |c| c.name == "loext:graphic-properties");
                }
            }
        }
        let Some(style_name) = self.own_graphic_style(slide, i) else { return };
        let Some(st) = self.style_node_mut(&style_name) else { return };
        let Some(g) = st.child_mut("style:graphic-properties") else { return };
        // The new values go first, and "fill with the slide background" goes.
        let keys: HashSet<&str> = attrs.iter().map(|(k, _)| k.as_str()).collect();
        let drop_bg = keys.contains("draw:fill");
        let rest: Vec<(String, String)> = g
            .attrs
            .iter()
            .filter(|(k, _)| !keys.contains(k.as_str()) && !(drop_bg && k == "loext:fill-use-slide-background"))
            .cloned()
            .collect();
        let mut new_attrs: Vec<(String, String)> =
            attrs.iter().filter_map(|(k, v)| v.as_ref().map(|v| (k.clone(), v.clone()))).collect();
        new_attrs.extend(rest);
        g.attrs = new_attrs;
        self.bump();
    }

    fn add_to_page(&mut self, slide: i32, xml: &str) -> bool {
        let node = parse_fragment(xml);
        let Some(page) = self.page_mut(slide) else { return false };
        page.add(node);
        self.bump();
        true
    }

    fn add_manifest(&mut self, path: &str, mime: &str) {
        let Some(bytes) = entry(&self.entries, "META-INF/manifest.xml").map(|b| b.to_vec()) else { return };
        let Ok(mut man) = parse_xml(&bytes) else { return };
        remove_children(&mut man, false, |c| c.attr("manifest:full-path") == Some(path));
        man.add(Node::new("manifest:file-entry", &[("manifest:full-path", path), ("manifest:media-type", mime)]));
        let xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}", mixed_xml(&man));
        set_entry(&mut self.entries, "META-INF/manifest.xml", xml.into_bytes());
    }

    /// The name of the line end marker `kind`, added to styles.xml when it is not there yet (null: none).
    fn marker(&mut self, kind: i32) -> Option<String> {
        let (name, xml) = style::odf_marker_xml(u8::try_from(kind).ok()?)?;
        let bytes = entry(&self.entries, "styles.xml")?.to_vec();
        let mut st = parse_xml(&bytes).ok()?;
        let office_path = find_path(&st, "office:styles")?;
        let office = node_at_mut(&mut st, &office_path)?;
        if !office.children.iter().any(|c| c.name == "draw:marker" && c.attr("draw:name") == Some(name.as_str())) {
            office.insert(0, parse_fragment(&xml));
            let out = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}", mixed_xml(&st));
            set_entry(&mut self.entries, "styles.xml", out.into_bytes());
            self.styles_root = None;
        }
        Some(name)
    }

    fn end_attrs(&mut self, head: i32, tail: i32) -> Vec<(String, Option<String>)> {
        let h = if head > 0 { self.marker(head) } else { None };
        let t = if tail > 0 { self.marker(tail) } else { None };
        vec![
            ("draw:marker-start".into(), h.clone()),
            ("draw:marker-start-width".into(), h.map(|_| "0.3cm".to_string())),
            ("draw:marker-end".into(), t.clone()),
            ("draw:marker-end-width".into(), t.map(|_| "0.3cm".to_string())),
        ]
    }

    fn geometry_xml(kind: &str, w: f32, h: f32, flip_h: bool, flip_v: bool) -> String {
        shapes::geometry_xml(kind, w, h, flip_h, flip_v)
    }

    // -------------------------------------------------------------- page style / backgrounds

    /// The page's own drawing-page style, made private to it first when other pages share it. Returns its name.
    fn own_page_style(&mut self, slide: i32) -> Option<String> {
        let cur = self.page(slide)?.attr("draw:style-name").map(|s| s.to_string());
        let shared = cur.as_deref().map(|cur| self.page_slots().iter().filter(|&&s| self.holder().children[s].attr("draw:style-name") == Some(cur)).count() > 1).unwrap_or(false);
        let existing = cur.as_deref().and_then(|name| self.style_node(Some(name))).cloned();
        let name = if let (Some(existing), Some(cur)) = (&existing, &cur) {
            if !shared {
                cur.clone()
            } else {
                let name = self.fresh_style("VofDp");
                let mut copy = existing.clone();
                copy.set_attr("style:name", Some(&name));
                if let Some(path) = self.styles_path() {
                    if let Some(styles) = node_at_mut(&mut self.root, &path) {
                        styles.add(copy);
                    }
                }
                name
            }
        } else {
            let name = self.fresh_style("VofDp");
            let mut copy = Node::new("style:style", &[("style:family", "drawing-page"), ("style:name", &name)]);
            copy.add(Node::new("style:drawing-page-properties", &[]));
            if let Some(path) = self.styles_path() {
                if let Some(styles) = node_at_mut(&mut self.root, &path) {
                    styles.add(copy);
                }
            }
            name
        };
        if let Some(page) = self.page_mut(slide) {
            page.set_attr("draw:style-name", Some(&name));
        }
        if let Some(st) = self.style_node_mut(&name) {
            if st.child("style:drawing-page-properties").is_none() {
                st.add(Node::new("style:drawing-page-properties", &[]));
            }
        }
        Some(name)
    }

    fn set_page_props(&mut self, slide: i32, changes: &[(String, Option<String>)]) {
        let Some(name) = self.own_page_style(slide) else { return };
        let Some(st) = self.style_node_mut(&name) else { return };
        let props = st.child_or_add("style:drawing-page-properties");
        for (k, v) in changes {
            props.set_attr(k, v.as_deref());
        }
    }

    /// Changes styles.xml (office:styles holds gradients, dashes, markers and fill images; the master pages
    /// and page layouts live there).
    fn edit_styles(&mut self, f: impl FnOnce(&mut Node)) {
        if self.styles_root.is_none() {
            self.styles_root = entry(&self.entries, "styles.xml").and_then(|b| parse_xml(b).ok());
        }
        let Some(mut r) = self.styles_root.take() else { return };
        f(&mut r);
        declare_odf_namespaces(&mut r);
        let xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}", mixed_xml(&r));
        set_entry(&mut self.entries, "styles.xml", xml.into_bytes());
        self.styles_root = Some(r);
        self.bump();
    }

    fn gradient_name(fill: Option<&Fill>) -> String {
        // A stable name for this gradient (the Kotlin hash of kind/angle/stops).
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in format!("{fill:?}").bytes() {
            hash = (hash ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        format!("Voffice_Gradient_{hash:x}")
    }
}


impl DeckEditor for OdpDoc {
    fn version(&self) -> i32 {
        self.version
    }

    fn changed(&self) -> bool {
        self.changed
    }

    fn caps(&self) -> Caps {
        Caps {
            supports_objects: true,
            edits_all_objects: true,
            supports_rotation: false,
            supports_builds: true,
            has_slide_numbers: self.page_slots().iter().any(|&s| self.holder().children[s].children.iter().any(is_number_box)),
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

    fn key_of(&mut self, slide: i32, id: i32) -> Option<i32> {
        self.node_at_id(slide, id).map(|(i, _)| i as i32)
    }

    fn open_cell(&mut self, slide: i32, id: i32, row: usize, col: usize) -> bool {
        self.open_cell_impl(slide, id, row, col)
    }

    fn fit_rows(&mut self, slide: i32, id: i32, heights: &[f32]) -> bool {
        self.fit_rows_impl(slide, id, heights)
    }

    fn slide(&mut self, i: i32) -> Option<SlideM> {
        if usize::try_from(i).ok()? >= self.page_count() {
            return None;
        }
        self.read_slides(Some(usize::try_from(i).ok()?)).slides.into_iter().next()
    }

    fn set_paras(&mut self, ref_id: i64, paras: &[ParaEdit]) -> bool {
        self.set_paras_impl(ref_id, paras)
    }

    fn format_text(&mut self, ref_id: i64, from: usize, to: usize, f: &LineFmt) {
        self.format_text_impl(ref_id, from, to, f)
    }

    fn size(&self) -> (f32, f32) {
        (self.page_w, self.page_h)
    }

    fn ensure_text(&mut self, slide: i32, id: i32) -> bool {
        self.ensure_text_impl(slide, id)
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
        Box::new(self.clone())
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
        if !self.valid {
            return write_entries(&self.entries, true);
        }
        let mut all = self.entries.clone();
        let xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}", mixed_xml(&self.root));
        set_entry(&mut all, "content.xml", xml.into_bytes());
        write_entries(&all, true)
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

    fn update_object(&mut self, slide: i32, id: i32, x: f32, y: f32, w: f32, h: f32, color: Option<i32>) {
        self.update_object_impl(slide, id, x, y, w, h, color)
    }

    fn remove_object(&mut self, slide: i32, id: i32) {
        self.remove_object_impl(slide, id)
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
        self.page_count()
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

    fn comment_states(&self, _slide: i32) -> bool {
        true
    }

    fn reorder_object(&mut self, slide: i32, id: i32, forward: bool) {
        self.reorder_object_impl(slide, id, forward)
    }

    fn duplicate_object(&mut self, slide: i32, id: i32) -> Option<i32> {
        self.duplicate_object_impl(slide, id)
    }

    fn set_fill(&mut self, slide: i32, id: i32, color: Option<i32>) {
        self.set_fill_impl(slide, id, color)
    }

    fn set_outline(&mut self, slide: i32, id: i32, color: Option<i32>, width_pt: f32) {
        self.set_outline_impl(slide, id, color, width_pt)
    }

    fn set_transition(&mut self, slide: i32, kind: i32) {
        self.set_transition_impl(slide, kind)
    }

    fn set_builds(&mut self, slide: i32, keys: &[i32], effects_list: &[i32]) {
        self.set_builds_impl(slide, keys, effects_list)
    }

    fn set_anims(&mut self, slide: i32, anims: &[Anim]) {
        self.set_anims_impl(slide, anims)
    }

    fn set_transition_fx(&mut self, slide: i32, t: &Transition) {
        self.set_transition_fx_impl(slide, t)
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

    fn add_chart(&mut self, slide: i32, kind: i32, categories: &[String], series: &[(String, Vec<f64>)], title: &str) -> Option<i32> {
        self.add_chart_impl(slide, kind, categories, series, title)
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

    fn add_media(&mut self, slide: i32, bytes: &[u8], mime: &str, kind: i32, poster: Option<&ImageInput>, name: &str) -> Option<i32> {
        self.add_media_impl(slide, bytes, mime, kind, poster, name)
    }

    fn media_of(&mut self, slide: i32, id: i32) -> Option<SMedia> {
        self.media_of_impl(slide, id)
    }

    fn connect_shapes(&mut self, slide: i32, start_id: i32, end_id: i32, start_side: i32, end_side: i32, color: i32, kind: &str) -> Option<i32> {
        self.connect_shapes_impl(slide, start_id, end_id, start_side, end_side, color, kind)
    }

    fn connector_of(&mut self, slide: i32, id: i32) -> Option<SConnector> {
        self.connector_of_impl(slide, id)
    }

    fn set_connector_ends(&mut self, slide: i32, id: i32, start_id: Option<i32>, start_side: i32, end_id: Option<i32>, end_side: i32) -> bool {
        self.set_connector_ends_impl(slide, id, start_id, start_side, end_id, end_side)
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

    fn chart_of(&mut self, slide: i32, id: i32) -> Option<SChart> {
        self.chart_of_impl(slide, id)
    }

    fn update_chart(&mut self, slide: i32, id: i32, categories: &[String], series: &[(String, Vec<f64>)], title: &str) -> bool {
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

    fn set_table_style(&mut self, slide: i32, id: i32, style_name: &str) -> bool {
        self.set_table_style_impl(slide, id, style_name)
    }
}


// ------------------------------------------------------------------ writing from scratch (Odp.write)

mod clip;
mod comments;
mod edit_objects;
mod edit_slides;
mod edit_text;
mod edit_tables;
mod edit_util;
mod flat;
mod read;
mod table;
mod text;
mod write;
#[cfg(test)]
mod tests;

use edit_util::*;
pub use flat::entries_of;
#[allow(unused_imports)]
use flat::*;
use read::*;
pub use write::write_deck;
#[allow(unused_imports)]
use write::*;
