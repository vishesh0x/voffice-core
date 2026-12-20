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

use super::arrange::{bounds, reorder, resize_group, Rect, ZMove};
use super::fx::{self, Anim, EffectClass, Transition, Trigger};
use super::geom;
use super::layout::{self, LayoutBox, Role};
use super::model::{sanitize, sanitize_objects, MAX_GROUP_DEPTH, 
    connectors, effects, entry_map, fill_color, media, read_entries, set_entry, write_entries, Caps, Deck,
    DeckEditor, Entries, ImageInput, LineFmt, Picture, SChart, SConnector, SCrop, SLine, SMedia, SObject, SShape,
    SlideM,
};
use super::shapes;
use super::size::{self, Fit};
use super::style::{self, Fill, ShapeStyle};
use super::theme::{self, Theme};
use crate::xml::{esc, parse as parse_xml, Item, Node};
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

fn mixed_xml(n: &Node) -> String {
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
            .any(|e| e.attr("manifest:full-path") == Some("content.xml") && e.child("manifest:encryption-data").is_some())
    })
}

/// The message for a presentation that was saved with a password.
pub use super::model::PASSWORD_MESSAGE;

fn entry<'a>(entries: &'a Entries, name: &str) -> Option<&'a [u8]> {
    entries.iter().rev().find(|(n, _)| n == name).map(|(_, b)| b.as_slice())
}

// ------------------------------------------------------------------ the reader (OdpRead.kt)

/// Reads .odp pages; style/master/gradient nodes are cloned out of styles.xml + content.xml so the reader
/// borrows only the package and the content tree. Editable paragraphs register their path in `refs`.
struct Reader<'a> {
    entries: &'a Entries,
    by_name: HashMap<String, Node>,
    page_layouts: HashMap<String, Node>,
    masters: HashMap<String, Node>,
    gradients: HashMap<String, Node>,
    list_styles: HashMap<String, Node>,
    fill_images: HashMap<String, Node>,
    imgs: RefCell<HashMap<String, Option<Picture>>>,
    refs: RefCell<Vec<Vec<usize>>>,
    /// Groups inside groups being read now (see MAX_GROUP_DEPTH).
    group_depth: std::cell::Cell<usize>,
}

impl<'a> Reader<'a> {
    fn new(entries: &'a Entries, content: &Node) -> Reader<'a> {
        let styles = entry(entries, "styles.xml").and_then(|b| parse_xml(b).ok());
        let mut r = Reader {
            group_depth: std::cell::Cell::new(0),
            entries,
            by_name: HashMap::new(),
            page_layouts: HashMap::new(),
            masters: HashMap::new(),
            gradients: HashMap::new(),
            list_styles: HashMap::new(),
            fill_images: HashMap::new(),
            imgs: RefCell::new(HashMap::new()),
            refs: RefCell::new(Vec::new()),
        };
        // content.xml last: its automatic styles win on a name clash
        for root in styles.iter().chain([content]) {
            for s in root.all("style:style") {
                if let Some(name) = s.attr("style:name") {
                    r.by_name.insert(format!("{}:{name}", s.attr("style:family").unwrap_or("")), s.clone());
                    r.by_name.insert(format!(":{name}"), s.clone());
                }
            }
            for l in root.all("style:page-layout") {
                if let Some(name) = l.attr("style:name") {
                    r.page_layouts.insert(name.to_string(), l.clone());
                }
            }
            for m in root.all("style:master-page") {
                if let Some(name) = m.attr("style:name") {
                    r.masters.insert(name.to_string(), m.clone());
                }
            }
            for g in root.all("draw:gradient") {
                if let Some(name) = g.attr("draw:name") {
                    r.gradients.insert(name.to_string(), g.clone());
                }
            }
            for l in root.all("text:list-style") {
                if let Some(name) = l.attr("style:name") {
                    r.list_styles.insert(name.to_string(), l.clone());
                }
            }
            for f in root.all("draw:fill-image") {
                if let Some(name) = f.attr("draw:name") {
                    r.fill_images.insert(name.to_string(), f.clone());
                }
            }
        }
        r
    }

    fn style(&self, name: Option<&str>, family: Option<&str>) -> Option<&Node> {
        let name = name?;
        self.by_name.get(&format!("{}:{name}", family.unwrap_or(""))).or_else(|| self.by_name.get(&format!(":{name}")))
    }

    /// A property of `props_el` (e.g. style:text-properties) on the style `name` or its parents.
    fn prop(&self, name: Option<&str>, family: Option<&str>, props_el: &str, attr: &str) -> Option<String> {
        let mut s = self.style(name, family);
        let mut guard = 0;
        while let Some(st) = s {
            if guard >= 20 {
                break;
            }
            guard += 1;
            if let Some(v) = st.child(props_el).and_then(|p| p.attr(attr)) {
                return Some(v.to_string());
            }
            s = self.style(st.attr("style:parent-style-name"), st.attr("style:family"));
        }
        None
    }

    fn page_size(&self, pages: &[&Node]) -> (f32, f32) {
        let master = pages
            .iter()
            .find_map(|p| p.attr("draw:master-page-name").and_then(|n| self.masters.get(n)))
            .or_else(|| self.masters.values().next());
        let props = master
            .and_then(|m| m.attr("style:page-layout-name"))
            .and_then(|n| self.page_layouts.get(n))
            .and_then(|l| l.child("style:page-layout-properties"))
            .or_else(|| {
                self.page_layouts
                    .values()
                    .find(|l| {
                        l.child("style:page-layout-properties").and_then(|p| p.attr("style:print-orientation")) == Some("landscape")
                    })
                    .and_then(|l| l.child("style:page-layout-properties"))
            });
        page_dims(pt(props.and_then(|p| p.attr("fo:page-width"))), pt(props.and_then(|p| p.attr("fo:page-height"))))
    }

    fn picture(&self, href: &str) -> Option<Picture> {
        let key = href.strip_prefix("./").unwrap_or(href).to_string();
        if let Some(p) = self.imgs.borrow().get(&key) {
            return p.clone();
        }
        let pic = entry(self.entries, &key).and_then(|b| Picture::of(b.to_vec()));
        self.imgs.borrow_mut().insert(key, pic.clone());
        pic
    }

    fn register(&self, path: &Option<Vec<usize>>) -> Option<i64> {
        let path = path.as_ref()?;
        let mut refs = self.refs.borrow_mut();
        refs.push(path.clone());
        Some(refs.len() as i64)
    }

    fn deck(&self, pages: &[(Option<Vec<usize>>, &Node)]) -> Deck {
        let page_nodes: Vec<&Node> = pages.iter().map(|(_, p)| *p).collect();
        let (w, h) = self.page_size(&page_nodes);
        let slides = pages
            .iter()
            .map(|(page_path, page)| {
                let mut out: Vec<SShape> = Vec::new();
                let fill = |style_name: Option<&str>| {
                    color(
                        self.prop(style_name, Some("drawing-page"), "style:drawing-page-properties", "draw:fill-color")
                            .as_deref()
                            .filter(|_| {
                                self.prop(style_name, Some("drawing-page"), "style:drawing-page-properties", "draw:fill").as_deref()
                                    == Some("solid")
                            }),
                    )
                };
                let master = page.attr("draw:master-page-name").and_then(|n| self.masters.get(n));
                let bg = fill(page.attr("draw:style-name")).or_else(|| fill(master.and_then(|m| m.attr("draw:style-name"))));
                // A gradient or picture background is drawn as a shape over the whole page (the page's own, else the master's).
                let bg_shape = self.bg_shape(page.attr("draw:style-name")).or_else(|| {
                    master
                        .and_then(|m| m.attr("draw:style-name"))
                        .filter(|_| self.page_fill(page.attr("draw:style-name"), "draw:fill").is_none())
                        .and_then(|n| self.bg_shape(Some(n)))
                });
                if let Some(s) = bg_shape {
                    out.push(s);
                }
                // The master page's own artwork sits under every slide; its placeholders are templates, left out.
                // Master text is drawn but not editable (it lives in styles.xml).
                if let Some(master) = master {
                    let mut art: Vec<SShape> = Vec::new();
                    for n in &master.children {
                        if n.attr("presentation:class").is_some() {
                            continue;
                        }
                        match n.name.as_str() {
                            "draw:frame" | "draw:custom-shape" | "draw:rect" | "draw:ellipse" | "draw:line" | "draw:connector" => {
                                self.element(n, &None, w, h, 0.0, 0.0, &mut art)
                            }
                            "draw:g" => self.children(n, &None, w, h, 0.0, 0.0, &mut art),
                            _ => {}
                        }
                    }
                    for mut sh in art {
                        for l in &mut sh.lines {
                            l.ref_id = None;
                        }
                        out.push(sh);
                    }
                }
                // The slide's own shapes: each keeps its place on the page (for set_builds) and its click.
                let builds = click_builds(page);
                for (k, n) in page.children.iter().enumerate() {
                    let from = out.len();
                    let path = page_path.as_ref().map(|p| {
                        let mut p = p.clone();
                        p.push(k);
                        p
                    });
                    match n.name.as_str() {
                        "draw:frame" | "draw:custom-shape" | "draw:rect" | "draw:ellipse" | "draw:line" | "draw:connector" => {
                            self.element(n, &path, w, h, 0.0, 0.0, &mut out)
                        }
                        "draw:g" => self.children(n, &path, w, h, 0.0, 0.0, &mut out),
                        _ => continue,
                    }
                    let b = n.attr("xml:id").or_else(|| n.attr("draw:id")).and_then(|id| builds.get(id));
                    for sh in &mut out[from..] {
                        sh.key = Some(k as i32);
                        sh.build = b.map(|x| x.0).unwrap_or(0);
                        sh.effect = b.map(|x| x.1).unwrap_or(effects::FADE);
                        sh.name = n.attr("draw:name").map(|s| s.to_string());
                    }
                }
                // Speaker notes: the text frames of presentation:notes.
                let notes = page
                    .child("presentation:notes")
                    .map(|notes| {
                        notes
                            .all("draw:frame")
                            .into_iter()
                            .filter(|f| {
                                matches!(f.attr("presentation:class"), None | Some("notes")) && f.child("draw:image").is_none()
                            })
                            .flat_map(|f| f.all("text:p"))
                            .map(plain)
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let t_type = self
                    .prop(page.attr("draw:style-name"), Some("drawing-page"), "style:drawing-page-properties", "smil:type")
                    .or_else(|| page.all("anim:transitionFilter").first().and_then(|t| t.attr("smil:type")).map(|s| s.to_string()));
                let transition = match t_type.as_deref() {
                    None => 0,
                    Some("fade") => 1,
                    Some("pushWipe") => 2,
                    Some("slideWipe") => 4,
                    Some("ellipseWipe" | "irisWipe" | "zoom") => 5,
                    Some(
                        "barWipe" | "fourBoxWipe" | "clockWipe" | "waterfallWipe" | "snakeWipe" | "spiralWipe" | "barnDoorWipe"
                        | "blindsWipe" | "checkerBoardWipe" | "randomBarWipe",
                    ) => 3,
                    Some(_) => 1,
                };
                let attrs: Vec<(String, String)> = fx::ODF_TRANSITION_ATTRS
                    .iter()
                    .filter_map(|k| {
                        self.prop(page.attr("draw:style-name"), Some("drawing-page"), "style:drawing-page-properties", k)
                            .map(|v| (k.to_string(), v))
                    })
                    .collect();
                let trans_fx = fx::transition_from_odf(&attrs);
                let hidden = self
                    .prop(page.attr("draw:style-name"), Some("drawing-page"), "style:drawing-page-properties", "presentation:visibility")
                    .as_deref()
                    == Some("hidden");
                SlideM {
                    shapes: out,
                    bg,
                    notes,
                    transition: trans_fx.map(|t| t.kind.id() as i32).unwrap_or(transition),
                    hidden,
                    fx: trans_fx,
                    anims: odf_anims(page),
                }
            })
            .collect::<Vec<_>>();
        Deck { slides: if slides.is_empty() { vec![SlideM::default()] } else { slides }, w_pt: w, h_pt: h }
    }

    fn page_fill(&self, style_name: Option<&str>, attr: &str) -> Option<String> {
        self.prop(style_name, Some("drawing-page"), "style:drawing-page-properties", attr)
    }

    fn bg_shape(&self, style_name: Option<&str>) -> Option<SShape> {
        match self.page_fill(style_name, "draw:fill").as_deref() {
            Some("gradient") => {
                let g = self.gradients.get(self.page_fill(style_name, "draw:fill-gradient-name")?.as_str())?;
                let f = style::gradient_from_odf(mixed_xml(g).as_bytes())?;
                Some(SShape {
                    x: 0.0,
                    y: 0.0,
                    w: 1.0,
                    h: 1.0,
                    fill: fill_color(&f),
                    look: Some(ShapeStyle { fill: Some(f), ..Default::default() }),
                    ..Default::default()
                })
            }
            Some("bitmap") => {
                let href = self.fill_images.get(self.page_fill(style_name, "draw:fill-image-name")?.as_str())?.attr("xlink:href")?;
                let pic = self.picture(href)?;
                Some(SShape { x: 0.0, y: 0.0, w: 1.0, h: 1.0, image: Some(pic), ..Default::default() })
            }
            _ => None,
        }
    }

    /// Every graphic property of style `name` and its parents (the nearest wins).
    fn graphic_chain(&self, name: Option<&str>, family: Option<&str>) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut s = self.style(name, family);
        let mut guard = 0;
        while let Some(st) = s {
            if guard >= 20 {
                break;
            }
            guard += 1;
            if let Some(g) = st.child("style:graphic-properties") {
                for (k, v) in &g.attrs {
                    if !out.iter().any(|(n, _)| n == k) {
                        out.push((k.clone(), v.clone()));
                    }
                }
            }
            s = self.style(st.attr("style:parent-style-name"), st.attr("style:family"));
        }
        out
    }

    fn style_of_odf(&self, props: &[(String, String)]) -> ShapeStyle {
        let mut s = style::style_from_odf(props);
        let get = |k: &str| props.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        if get("draw:fill") == Some("gradient") {
            if let Some(g) = get("draw:fill-gradient-name").and_then(|n| self.gradients.get(n)) {
                if let Some(f) = style::gradient_from_odf(mixed_xml(g).as_bytes()) {
                    s.fill = Some(f);
                }
            }
        }
        s
    }

    /// The full look of a shape when its styles give more than plain colours.
    fn look_of(&self, name: Option<&str>, family: Option<&str>, fill: Option<i32>, stroke: Option<i32>) -> Option<ShapeStyle> {
        let g = self.graphic_chain(name, family);
        let get = |k: &str| g.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        const LOOK_KEYS: [&str; 6] = ["draw:opacity", "svg:stroke-width", "draw:stroke-dash", "draw:marker-start", "draw:marker-end", "svg:stroke-opacity"];
        if get("draw:fill") != Some("gradient") && get("draw:shadow") != Some("visible") && !g.iter().any(|(k, _)| LOOK_KEYS.contains(&k.as_str())) {
            return None;
        }
        let mut s = self.style_of_odf(&g);
        if fill.is_none() {
            s.fill = None;
        }
        if stroke.is_none() {
            s.line = None;
        }
        Some(s)
    }

    /// The look of shape `n` (for the editor).
    fn look_of_node(&self, n: &Node) -> Option<ShapeStyle> {
        let (g_name, g_family) = graphic_style_of(n);
        let g = self.graphic_chain(g_name, Some(g_family));
        if g.is_empty() {
            return None;
        }
        Some(self.style_of_odf(&g))
    }

    fn children(&self, parent: &Node, path: &Option<Vec<usize>>, w: f32, h: f32, dx: f32, dy: f32, out: &mut Vec<SShape>) {
        for (i, n) in parent.children.iter().enumerate() {
            let p = path.as_ref().map(|p| {
                let mut p = p.clone();
                p.push(i);
                p
            });
            match n.name.as_str() {
                "draw:frame" | "draw:custom-shape" | "draw:rect" | "draw:ellipse" | "draw:line" | "draw:connector" => {
                    self.element(n, &p, w, h, dx, dy, out)
                }
                // Groups deeper than MAX_GROUP_DEPTH are left out (each level is one more call on a small stack).
                "draw:g" if self.group_depth.get() < MAX_GROUP_DEPTH => {
                    self.group_depth.set(self.group_depth.get() + 1);
                    self.children(n, &p, w, h, dx, dy, out);
                    self.group_depth.set(self.group_depth.get() - 1);
                }
                _ => {}
            }
        }
    }

    fn element(&self, n: &Node, path: &Option<Vec<usize>>, w: f32, h: f32, dx: f32, dy: f32, out: &mut Vec<SShape>) {
        let mut x = (pt(n.attr("svg:x")).unwrap_or(0.0) + dx) / w;
        let mut y = (pt(n.attr("svg:y")).unwrap_or(0.0) + dy) / h;
        let mut fw = pt(n.attr("svg:width")).unwrap_or(0.0) / w;
        let mut fh = pt(n.attr("svg:height")).unwrap_or(0.0) / h;
        let cls = n.attr("presentation:class");
        let (g_name, g_family) = graphic_style_of(n);
        let g = |attr: &str| self.prop(g_name, Some(g_family), "style:graphic-properties", attr);
        // A line or connector runs from (x1, y1) to (x2, y2): its box, mirrored when it runs left or up.
        let mut line_flip: Option<(bool, bool)> = None;
        if n.name == "draw:line" || n.name == "draw:connector" {
            let x1 = pt(n.attr("svg:x1")).unwrap_or(0.0);
            let y1 = pt(n.attr("svg:y1")).unwrap_or(0.0);
            let x2 = pt(n.attr("svg:x2")).unwrap_or(0.0);
            let y2 = pt(n.attr("svg:y2")).unwrap_or(0.0);
            x = (x1.min(x2) + dx) / w;
            y = (y1.min(y2) + dy) / h;
            fw = (x2 - x1).abs() / w;
            fh = (y2 - y1).abs() / h;
            line_flip = Some((x2 < x1, y2 < y1));
        }
        let fill = match g("draw:fill").as_deref() {
            Some("solid") => color(g("draw:fill-color").as_deref()),
            Some("gradient") => g("draw:fill-gradient-name")
                .and_then(|name| self.gradients.get(&name))
                .and_then(|gr| color(gr.attr("draw:start-color")))
                .or_else(|| color(g("draw:fill-color").as_deref())),
            None => {
                if n.name != "draw:frame" {
                    color(g("draw:fill-color").as_deref())
                } else {
                    None
                }
            }
            _ => None,
        };
        let stroke = if g("draw:stroke").is_some() && g("draw:stroke").as_deref() != Some("none") {
            color(g("svg:stroke-color").as_deref())
        } else if line_flip.is_some() && g("draw:stroke").is_none() {
            color(g("svg:stroke-color").as_deref()).or(Some(0xFF00_0000_u32 as i32))
        } else {
            None
        };
        let anchor = match g("draw:textarea-vertical-align").as_deref() {
            Some("middle") => 1,
            Some("bottom") => 2,
            _ => 0,
        };

        if n.name == "draw:frame" {
            if n.child("draw:plugin").is_some() {
                let poster = n.child("draw:image").and_then(|i| i.attr("xlink:href")).and_then(|href| self.picture(href));
                if let Some(media) = media_of(self.entries, n, poster.clone()) {
                    let mut sh = SShape { x, y, w: fw, h: fh, image: poster, ..Default::default() };
                    sh.media = Some(media);
                    sh.alt_text = alt_of(n);
                    out.push(sh);
                    return;
                }
            }
            if let Some(href) = n.child("draw:object").and_then(|o| o.attr("xlink:href")) {
                if let Some(chart) = self.chart(href.strip_prefix("./").unwrap_or(href)) {
                    let mut sh = SShape { x, y, w: fw, h: fh, chart: Some(chart), ..Default::default() };
                    sh.alt_text = alt_of(n);
                    out.push(sh);
                    return;
                }
            }
            if let Some(t) = n.child("table:table") {
                let trs: Vec<&Node> = t.all("table:table-row");
                fn cells_of<'x>(r: &'x Node) -> Vec<&'x Node> {
                    r.children.iter().filter(|c| c.name == "table:table-cell" || c.name == "table:covered-table-cell").collect()
                }
                let rows: Vec<Vec<String>> = trs
                    .iter()
                    .map(|r| {
                        cells_of(r)
                            .iter()
                            .map(|c| {
                                if c.name == "table:covered-table-cell" {
                                    String::new()
                                } else {
                                    c.all("text:p").iter().map(|p| plain(p)).collect::<Vec<_>>().join("\n")
                                }
                            })
                            .collect()
                    })
                    .collect();
                // a cell's fill: its own style, else the row's default cell style
                let cell_fill = |st: Option<&str>| -> Option<i32> {
                    let f = self
                        .prop(st, Some("table-cell"), "loext:graphic-properties", "draw:fill")
                        .or_else(|| self.prop(st, Some("table-cell"), "style:graphic-properties", "draw:fill"));
                    if f.as_deref() != Some("solid") {
                        return None;
                    }
                    color(
                        self.prop(st, Some("table-cell"), "loext:graphic-properties", "draw:fill-color")
                            .or_else(|| self.prop(st, Some("table-cell"), "style:graphic-properties", "draw:fill-color"))
                            .as_deref(),
                    )
                };
                let fills: Vec<Vec<Option<i32>>> = trs
                    .iter()
                    .map(|r| cells_of(r).iter().map(|c| cell_fill(c.attr("table:style-name").or_else(|| r.attr("table:default-cell-style-name")))).collect())
                    .collect();
                let edge = trs
                    .first()
                    .and_then(|r| {
                        r.kids("table:table-cell").next().and_then(|c| c.attr("table:style-name")).or_else(|| r.attr("table:default-cell-style-name"))
                    })
                    .and_then(|st| self.prop(Some(st), Some("table-cell"), "style:paragraph-properties", "fo:border"))
                    .and_then(|b| b.rsplit(' ').next().and_then(|c| color(Some(c))));
                if !rows.is_empty() {
                    let mut sh = SShape {
                        x,
                        y,
                        w: fw,
                        h: fh,
                        table: Some(rows),
                        line: edge.or(Some(0xFF33_3333_u32 as i32)),
                        table_fill: if fills.iter().any(|r| r.iter().any(|c| c.is_some())) { Some(fills) } else { None },
                        ..Default::default()
                    };
                    sh.alt_text = alt_of(n);
                    out.push(sh);
                }
                return;
            }
            if let Some(href) = n.child("draw:image").and_then(|i| i.attr("xlink:href")) {
                if let Some(pic) = self.picture(href) {
                    let mut sh = SShape { x, y, w: fw, h: fh, image: Some(pic), ..Default::default() };
                    sh.alt_text = alt_of(n);
                    sh.crop = self.crop_of(n, fw * w, fh * h);
                    out.push(sh);
                    return;
                }
                // A picture (or a chart's replacement picture) that cannot be drawn: a grey box at its place.
                if n.child("draw:text-box").is_none() {
                    let mut sh = SShape { x, y, w: fw, h: fh, ..Default::default() };
                    sh.fill = Some(super::pptx::PICTURE_GAP_FILL);
                    sh.line = Some(super::pptx::PICTURE_GAP_LINE);
                    sh.alt_text = alt_of(n);
                    out.push(sh);
                    return;
                }
            }
        }
        let geom_name = match n.name.as_str() {
            "draw:ellipse" => "ellipse".to_string(),
            "draw:line" => "line".to_string(),
            "draw:connector" => match n.attr("draw:type") {
                Some("curve") => "curvedConnector3".to_string(),
                Some("line" | "lines") => "straightConnector1".to_string(),
                _ => "bentConnector3".to_string(),
            },
            "draw:custom-shape" => geom::from_odf(n.child("draw:enhanced-geometry").and_then(|e| e.attr("draw:type")).unwrap_or("")),
            _ => "rect".to_string(),
        };
        let (text_root, text_path) = match n.child("draw:text-box") {
            Some(tb) => {
                let i = n.children.iter().position(|c| std::ptr::eq(c, tb)).unwrap_or(0);
                (tb, path.as_ref().map(|p| {
                    let mut p = p.clone();
                    p.push(i);
                    p
                }))
            }
            None => (n, path.clone()),
        };
        let mut lines: Vec<SLine> = Vec::new();
        let mut counters = [0i32; 10];
        for para in paragraphs(text_root, &text_path) {
            // a numbered level counts its paragraphs; deeper levels start again
            let num = if para.in_list {
                para.style
                    .as_deref()
                    .and_then(|s| self.list_styles.get(s))
                    .and_then(|ls| ls.kids("text:list-level-style-number").find(|l| l.attr("text:level") == Some(&format!("{}", para.level + 1))))
            } else {
                None
            };
            let prefix = if let Some(num) = num {
                let lv = para.level.clamp(0, 9) as usize;
                counters[lv] += 1;
                for c in &mut counters[lv + 1..] {
                    *c = 0;
                }
                format!("{} ", list_number(num, counters[lv]))
            } else {
                let lv = para.level.clamp(0, 10) as usize;
                for c in &mut counters[lv..] {
                    *c = 0;
                }
                String::new()
            };
            for seg in segments(&para.node, &para.path) {
                let text = seg.text.trim_end().to_string();
                if text.trim().is_empty() {
                    continue;
                }
                let span = seg.span_style.as_deref();
                let p_style = para.node.attr("text:style-name");
                let t = |attr: &str| {
                    self.prop(span, Some("text"), "style:text-properties", attr)
                        .or_else(|| self.prop(p_style, Some("paragraph"), "style:text-properties", attr))
                        .or_else(|| self.prop(n.attr("draw:text-style-name"), Some("paragraph"), "style:text-properties", attr))
                        .or_else(|| self.prop(g_name, Some(g_family), "style:text-properties", attr))
                };
                let size = pt(t("fo:font-size").as_deref()).unwrap_or(match cls {
                    Some("title") => 44.0,
                    Some("subtitle") => 32.0,
                    Some("outline") => 28.0,
                    _ => 18.0,
                });
                let align = self
                    .prop(p_style, Some("paragraph"), "style:paragraph-properties", "fo:text-align")
                    .or_else(|| self.prop(g_name, Some(g_family), "style:paragraph-properties", "fo:text-align"));
                let lh = self
                    .prop(p_style, Some("paragraph"), "style:paragraph-properties", "fo:line-height")
                    .or_else(|| self.prop(g_name, Some(g_family), "style:paragraph-properties", "fo:line-height"))
                    .filter(|v| v.ends_with('%'))
                    .and_then(|v| v.trim_end_matches('%').parse::<f32>().ok())
                    .map(|v| v / 100.0)
                    .unwrap_or(1.0);
                let weight = t("fo:font-weight");
                lines.push(SLine {
                    text: format!("{prefix}{text}"),
                    size_pt: size,
                    bold: weight.as_deref() == Some("bold") || weight.as_deref().and_then(|v| v.parse::<i32>().ok()).unwrap_or(0) >= 600,
                    bullet: para.in_list && cls != Some("title") && prefix.is_empty(),
                    color: color(t("fo:color").as_deref()),
                    ref_id: self.register(&seg.ref_path),
                    italic: t("fo:font-style").as_deref() == Some("italic"),
                    align: match align.as_deref() {
                        Some("center") => 1,
                        Some("end" | "right") => 2,
                        Some("start" | "left" | "justify") => 0,
                        _ => -1,
                    },
                    level: para.level,
                    bullet_char: if para.level == 0 { "•".into() } else { "–".into() },
                    underline: t("style:text-underline-style").map(|v| v != "none").unwrap_or(false),
                    prefix: prefix.clone(),
                    font: t("fo:font-family").or_else(|| t("style:font-name")).map(|f| f.trim_matches(|c| c == '\'' || c == '"').to_string()),
                    spacing: lh.clamp(0.5, 3.0),
                    space_before: -1.0,
                    space_after: -1.0,
                });
            }
        }
        if lines.is_empty() && fill.is_none() && stroke.is_none() {
            return;
        }
        let open = line_flip.is_some();
        let mut sh = SShape {
            x,
            y,
            w: fw,
            h: fh,
            lines,
            fill: if open { None } else { fill },
            geom: geom_name,
            anchor,
            line: stroke,
            look: self.look_of(g_name, Some(g_family), if open { None } else { fill }, stroke),
            ..Default::default()
        };
        let eg = n.child("draw:enhanced-geometry");
        sh.flip_h = line_flip.map(|f| f.0).unwrap_or_else(|| eg.and_then(|e| e.attr("draw:mirror-horizontal")) == Some("true"));
        sh.flip_v = line_flip.map(|f| f.1).unwrap_or_else(|| eg.and_then(|e| e.attr("draw:mirror-vertical")) == Some("true"));
        sh.line_w = pt(g("svg:stroke-width").as_deref()).unwrap_or(0.0);
        sh.alt_text = alt_of(n);
        sh.connector = connector_of(n);
        let ends: Vec<(String, String)> = ["draw:marker-start", "draw:marker-end"]
            .iter()
            .filter_map(|k| g(k).map(|v| (k.to_string(), v)))
            .collect();
        if !ends.is_empty() {
            let mut props = vec![("draw:stroke".to_string(), "solid".to_string())];
            props.extend(ends);
            if let Some(line) = style::style_from_odf(&props).line {
                sh.head = line.head as i32;
                sh.tail = line.tail as i32;
            }
        }
        out.push(sh);
    }

    /// How a picture frame is cropped: fo:clip rect(top right bottom left) in its graphic style.
    fn crop_of(&self, n: &Node, frame_w: f32, frame_h: f32) -> Option<SCrop> {
        let (g_name, g_family) = graphic_style_of(n);
        let clip = self.prop(g_name, Some(g_family), "style:graphic-properties", "fo:clip")?;
        crop_from_clip(&clip, frame_w, frame_h)
    }

    /// An embedded chart object: its kind from chart:class, values from the chart's own data table.
    fn chart(&self, dir: &str) -> Option<SChart> {
        let root = parse_xml(entry(self.entries, &format!("{dir}/content.xml"))?).ok()?;
        chart_of_doc(&root, |name| self.style(name, Some("chart")).cloned())
    }
}

/// The style that carries a shape's graphic properties: a placeholder's presentation style, else its graphic style.
fn graphic_style_of(n: &Node) -> (Option<&str>, &'static str) {
    match n.attr("presentation:style-name") {
        Some(s) => (Some(s), "presentation"),
        None => (n.attr("draw:style-name"), "graphic"),
    }
}

/// Alternative text of a shape: its svg:desc (Impress's alt text), else its svg:title.
fn alt_of(n: &Node) -> Option<String> {
    let t = plain(n.child("svg:desc").or_else(|| n.child("svg:title"))?);
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

fn crop_from_clip(clip: &str, frame_w: f32, frame_h: f32) -> Option<SCrop> {
    let inner = clip.strip_prefix("rect(").unwrap_or(clip).strip_suffix(')').unwrap_or(clip);
    let parts: Vec<&str> = inner.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).collect();
    if parts.len() != 4 {
        return None;
    }
    let frac = |v: &str, frame: f32, other: &str| -> f32 {
        if let Some(p) = v.strip_suffix('%') {
            return p.parse::<f32>().unwrap_or(0.0) / 100.0;
        }
        let len = pt(Some(v)).unwrap_or(0.0);
        let other_len = if other.ends_with('%') { 0.0 } else { pt(Some(other)).unwrap_or(0.0) };
        let whole = frame + len + other_len;
        if whole > 0.0 { len / whole } else { 0.0 }
    };
    let crop = SCrop {
        left: frac(parts[3], frame_w, parts[1]),
        top: frac(parts[0], frame_h, parts[2]),
        right: frac(parts[1], frame_w, parts[3]),
        bottom: frac(parts[2], frame_h, parts[0]),
    };
    (!crop.is_empty()).then_some(crop)
}

/// Embedded audio/video of a frame: its draw:plugin, with the frame's draw:image as the poster.
fn media_of(entries: &Entries, n: &Node, poster: Option<Picture>) -> Option<SMedia> {
    let plugin = n.child("draw:plugin")?;
    let href = plugin.attr("xlink:href")?.strip_prefix("./").unwrap_or(plugin.attr("xlink:href")?);
    let bytes = entry(entries, href)?.to_vec();
    let ext = href.rsplit('.').next().unwrap_or("");
    let mime = plugin
        .attr("draw:mime-type")
        .filter(|m| !m.trim().is_empty())
        .map(|m| m.to_string())
        .unwrap_or_else(|| media::mime_of(ext, media::VIDEO));
    Some(SMedia {
        kind: media::kind_of(&mime, ext),
        mime,
        bytes,
        poster,
        name: href.rsplit('/').next().unwrap_or(href).to_string(),
    })
}

/// What a connector is attached to; the shape ids are resolved by the editor, which knows the page's objects.
fn connector_of(n: &Node) -> Option<SConnector> {
    if n.name != "draw:connector" {
        return None;
    }
    let side = |key: &str, fallback: i32| {
        n.attr(key).and_then(|v| v.parse::<i32>().ok()).map(connectors::side_of).unwrap_or(fallback)
    };
    Some(SConnector { start_id: None, start_side: side("draw:start-glue-point", 1), end_id: None, end_side: side("draw:end-glue-point", 3) })
}

/// The page's animations, in sequence order (from its main sequence); keys are places on the page.
fn odf_anims(page: &Node) -> Vec<Anim> {
    let parts: Vec<&Node> = page.children.iter().filter(|c| c.name == "anim:par" || c.name == "anim:seq").collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let xml = format!("<draw:page>{}</draw:page>", parts.iter().map(|p| mixed_xml(p)).collect::<String>());
    let ids: HashMap<String, u32> = page
        .children
        .iter()
        .enumerate()
        .filter_map(|(k, n)| n.attr("xml:id").or_else(|| n.attr("draw:id")).map(|id| (id.to_string(), k as u32)))
        .collect();
    fx::timing_from_odf(xml.as_bytes(), |id| ids.get(id).copied())
}

struct Para {
    node: Node,
    path: Option<Vec<usize>>,
    level: i32,
    in_list: bool,
    style: Option<String>,
}

/// Paragraphs in document order with their list nesting level and list style.
fn paragraphs(root: &Node, path: &Option<Vec<usize>>) -> Vec<Para> {
    fn walk(n: &Node, path: &Option<Vec<usize>>, level: i32, in_list: bool, style: &Option<String>, out: &mut Vec<Para>) {
        for (i, c) in n.children.iter().enumerate() {
            let p = path.as_ref().map(|p| {
                let mut p = p.clone();
                p.push(i);
                p
            });
            match c.name.as_str() {
                "text:p" | "text:h" => out.push(Para {
                    node: c.clone(),
                    path: p,
                    level: if in_list { level } else { 0 },
                    in_list,
                    style: style.clone(),
                }),
                "text:list" => {
                    let st = c.attr("text:style-name").map(|s| s.to_string()).or_else(|| style.clone());
                    for (j, item) in c.children.iter().enumerate() {
                        let ip = p.as_ref().map(|p| {
                            let mut p = p.clone();
                            p.push(j);
                            p
                        });
                        match item.name.as_str() {
                            "text:list-item" => walk(item, &ip, if in_list { level + 1 } else { 0 }, true, &st, out),
                            // a list's unnumbered heading line
                            "text:list-header" => walk(item, &ip, if in_list { level + 1 } else { 0 }, false, &st, out),
                            _ => {}
                        }
                    }
                }
                "text:list-item" | "text:section" => walk(c, &p, level, in_list, style, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(root, path, 0, false, &None, &mut out);
    out
}

struct Seg {
    text: String,
    span_style: Option<String>,
    ref_path: Option<Vec<usize>>,
}

/// A paragraph as lines. Without a line break it is one line; a text:line-break starts a new line with its own
/// span style, editable when it is exactly one span.
fn segments(p: &Node, path: &Option<Vec<usize>>) -> Vec<Seg> {
    if p.all("text:line-break").is_empty() {
        return vec![Seg {
            text: plain(p),
            span_style: p.all("text:span").first().and_then(|s| s.attr("text:style-name")).map(|s| s.to_string()),
            ref_path: path.clone(),
        }];
    }
    // (text, span index) pieces per line; spans: (path, style, has break/page-number/date inside)
    let mut spans: Vec<(Option<Vec<usize>>, Option<String>, bool)> = Vec::new();
    let mut groups: Vec<Vec<(String, Option<usize>)>> = vec![Vec::new()];
    fn walk(
        n: &Node,
        path: &Option<Vec<usize>>,
        span: Option<usize>,
        spans: &mut Vec<(Option<Vec<usize>>, Option<String>, bool)>,
        groups: &mut Vec<Vec<(String, Option<usize>)>>,
    ) {
        for item in &n.order {
            match item {
                Item::Text(t) => groups.last_mut().unwrap().push((t.clone(), span)),
                Item::Child(i) => {
                    let Some(c) = n.children.get(*i) else { continue };
                    let cp = path.as_ref().map(|p| {
                        let mut p = p.clone();
                        p.push(*i);
                        p
                    });
                    match c.name.as_str() {
                        "text:line-break" => groups.push(Vec::new()),
                        "text:span" => {
                            let bad = !c.all("text:line-break").is_empty()
                                || !c.all("text:page-number").is_empty()
                                || !c.all("text:date").is_empty();
                            spans.push((cp.clone(), c.attr("text:style-name").map(|s| s.to_string()), bad));
                            let idx = spans.len() - 1;
                            walk(c, &cp, Some(idx), spans, groups);
                        }
                        "text:s" | "text:tab" => {
                            let mut holder = Node::new("text:p", &[]);
                            holder.children.push(c.clone());
                            rebuild_order(&mut holder);
                            groups.last_mut().unwrap().push((plain(&holder), span));
                        }
                        "text:note" | "office:annotation" => {}
                        _ => walk(c, &cp, span, spans, groups),
                    }
                }
            }
        }
        if n.order.is_empty() && !n.text.is_empty() {
            groups.last_mut().unwrap().push((n.text.clone(), span));
        }
    }
    walk(p, path, None, &mut spans, &mut groups);
    groups
        .iter()
        .map(|g| {
            let mut distinct: Vec<Option<usize>> = Vec::new();
            for (_, s) in g {
                if !distinct.contains(s) {
                    distinct.push(*s);
                }
            }
            let only = if distinct.len() == 1 { distinct[0] } else { None };
            // editable only when this line is the whole of one span (no break inside it)
            let ref_path = only.and_then(|idx| {
                let (sp, _, bad) = &spans[idx];
                if *bad || groups.iter().filter(|gg| gg.iter().any(|(_, s)| *s == Some(idx))).count() != 1 {
                    None
                } else {
                    sp.clone()
                }
            });
            Seg {
                text: g.iter().map(|(t, _)| t.as_str()).collect(),
                span_style: g
                    .iter()
                    .find(|(t, _)| !t.trim().is_empty())
                    .and_then(|(_, s)| *s)
                    .and_then(|idx| spans[idx].1.clone()),
                ref_path,
            }
        })
        .collect()
}

/// A chart document's data: kind from chart:class, values from its internal table (first row = series names).
fn chart_of_doc(root: &Node, outer_style: impl Fn(Option<&str>) -> Option<Node>) -> Option<SChart> {
    let c = root.all("chart:chart").into_iter().next()?;
    let chart_style = |name: Option<&str>| -> Option<Node> {
        name.and_then(|n| root.all("style:style").into_iter().find(|s| s.attr("style:name") == Some(n)).cloned())
            .or_else(|| outer_style(name))
    };
    let kind = match c.attr("chart:class") {
        Some("chart:line" | "chart:area") => 2,
        Some("chart:circle" | "chart:ring") => 3,
        _ => {
            let vertical = root
                .all("chart:plot-area")
                .into_iter()
                .next()
                .and_then(|pa| chart_style(pa.attr("chart:style-name")))
                .and_then(|st| st.child("style:chart-properties").and_then(|p| p.attr("chart:vertical")).map(|v| v.to_string()));
            if vertical.as_deref() == Some("true") { 1 } else { 0 }
        }
    };
    let rows: Vec<Vec<(String, Option<String>)>> = root
        .all("table:table-row")
        .iter()
        .map(|r| {
            r.kids("table:table-cell")
                .map(|cell| (cell.all("text:p").iter().map(|p| plain(p)).collect::<String>(), cell.attr("office:value").map(|v| v.to_string())))
                .collect()
        })
        .collect();
    if rows.len() < 2 {
        return None;
    }
    let names: Vec<String> = rows[0].iter().skip(1).map(|c| c.0.clone()).collect();
    let cats: Vec<String> = rows.iter().skip(1).map(|r| r.first().map(|c| c.0.clone()).unwrap_or_default()).collect();
    let series = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            (
                name.clone(),
                rows.iter()
                    .skip(1)
                    .map(|r| {
                        r.get(i + 1)
                            .and_then(|v| v.1.as_deref().and_then(|x| x.parse::<f64>().ok()).or_else(|| v.0.parse::<f64>().ok()))
                            .unwrap_or(0.0)
                    })
                    .collect(),
            )
        })
        .collect();
    let title = root
        .all("chart:title")
        .first()
        .map(|t| t.all("text:p").iter().map(|p| plain(p)).collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    Some(SChart { kind, categories: cats, series, title })
}

// ------------------------------------------------------------------ packages (zip or flat .fodp)

/// The entries of a package, as the Kotlin `readZip`: a flat OpenDocument file is read as the package it
/// stands for, and zip entries are read with the shared bounds.
pub fn entries_of(data: &[u8]) -> Result<Entries, String> {
    let xml_head = data.first() == Some(&b'<') || (data.len() >= 4 && data[0] == 0xEF && data[3] == b'<');
    if xml_head {
        if crate::office_logic::flat_odf_kind(data).is_some() {
            return flat_to_package(data);
        }
        return Err("Not a document package".into());
    }
    read_entries(data)
}

/// Base64 as Java's MIME decoder reads it (anything outside the alphabet is skipped), or None when damaged.
fn base64_mime(s: &str) -> Option<Vec<u8>> {
    let mut vals: Vec<u8> = Vec::new();
    let mut pad = 0usize;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                pad += 1;
                continue;
            }
            _ => continue,
        };
        if pad > 0 {
            return None;
        }
        vals.push(v);
    }
    if vals.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(vals.len() / 4 * 3 + 3);
    for chunk in vals.chunks(4) {
        let n = chunk.len();
        let mut acc: u32 = 0;
        for k in 0..4 {
            acc = (acc << 6) | *chunk.get(k).unwrap_or(&0) as u32;
        }
        out.push((acc >> 16) as u8);
        if n > 2 {
            out.push((acc >> 8) as u8);
        }
        if n > 3 {
            out.push(acc as u8);
        }
    }
    Some(out)
}

/// Removes ` name="…"` (either quote) from a tag's attribute text (FlatOdf's attribute strips).
fn strip_attr(attrs: &str, name: &str) -> String {
    let mut s = attrs.to_string();
    loop {
        let Some(at) = s.find(name) else { break };
        if at == 0 || !s.as_bytes()[at - 1].is_ascii_whitespace() {
            break;
        }
        let rest = s[at + name.len()..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { break };
        let rest = rest.trim_start();
        let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
        let Some(end) = rest[1..].find(q) else { break };
        let consumed = s.len() - rest.len() + 1 + end + 1;
        s.replace_range(at - 1..consumed, "");
    }
    s
}

/// Flat OpenDocument to the entries a zipped package would have (`FlatOdf.toPackage`, manifest included, so
/// the editor can save it back as a package): embedded pictures become package files the readers find through
/// xlink:href, embedded objects (charts) become their own folders, and the one office:document is split into
/// content.xml / styles.xml / meta.xml / settings.xml.
fn flat_to_package(data: &[u8]) -> Result<Entries, String> {
    let kind = crate::office_logic::flat_odf_kind(data).ok_or("Not an OpenDocument file")?;
    let mime = format!(
        "application/vnd.oasis.opendocument.{}",
        match kind {
            "odt" => "text",
            "odp" => "presentation",
            _ => "spreadsheet",
        }
    );
    let mut out: Entries = vec![("mimetype".into(), mime.clone().into_bytes())];
    let text = String::from_utf8_lossy(data).into_owned();
    // Embedded pictures: <draw:image …><office:binary-data>base64</office:binary-data>
    let mut xml = String::with_capacity(text.len());
    let mut pos = 0usize;
    let mut n = 0usize;
    loop {
        let Some(rel) = text[pos..].find("<draw:image") else {
            xml.push_str(&text[pos..]);
            break;
        };
        let at = pos + rel;
        let after = at + "<draw:image".len();
        let boundary = text[after..].chars().next().map_or(false, |c| !(c.is_alphanumeric() || c == '_'));
        let Some(gt) = text[after..].find('>').map(|k| after + k) else {
            xml.push_str(&text[pos..]);
            break;
        };
        if !boundary {
            xml.push_str(&text[pos..gt + 1]);
            pos = gt + 1;
            continue;
        }
        let mut attrs = &text[after..gt];
        if let Some(a) = attrs.strip_suffix('/') {
            attrs = a;
        }
        let rest = text[gt + 1..].trim_start();
        let bin = rest.strip_prefix("<office:binary-data>").and_then(|r| {
            let end = r.find('<')?;
            r[end..].strip_prefix("</office:binary-data>").map(|tail| (&r[..end], text.len() - tail.len()))
        });
        let Some((b64, end)) = bin else {
            xml.push_str(&text[pos..gt + 1]);
            pos = gt + 1;
            continue;
        };
        xml.push_str(&text[pos..at]);
        match base64_mime(b64) {
            None => xml.push_str(&format!("<draw:image{attrs}>")),
            Some(bytes) => {
                let ext = if bytes.len() > 3 && bytes[0] == 0x89 && bytes[1] == b'P' {
                    "png"
                } else if bytes.len() > 2 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
                    "jpg"
                } else if bytes.len() > 3 && bytes[0] == b'G' && bytes[1] == b'I' {
                    "gif"
                } else {
                    "bin"
                };
                n += 1;
                let path = format!("Pictures/flat{n}.{ext}");
                set_entry(&mut out, &path, bytes);
                xml.push_str(&format!("<draw:image{} xlink:href=\"{path}\">", strip_attr(attrs, "xlink:href")));
            }
        }
        pos = end;
    }
    // Embedded objects (charts) are whole documents inside a draw:object; in a package each is its own folder.
    let mut body = String::with_capacity(xml.len());
    let mut pos = 0usize;
    let mut objects = 0usize;
    loop {
        let mut search = pos;
        let found = loop {
            match xml[search..].find("<draw:object") {
                Some(rel) => {
                    let o = search + rel;
                    if xml[o..].starts_with("<draw:object-ole") {
                        search = o + 1;
                    } else {
                        break Some(o);
                    }
                }
                None => break None,
            }
        };
        let Some(o) = found else { break };
        let Some(tag_end) = xml[o..].find('>').map(|k| o + k) else { break };
        let close = xml[tag_end..].find("</draw:object>").map(|k| tag_end + k);
        let inner = xml[tag_end..].find("<office:document").map(|k| tag_end + k);
        let (Some(close), Some(inner)) = (close, inner) else {
            body.push_str(&xml[pos..tag_end + 1]);
            pos = tag_end + 1;
            continue;
        };
        if xml.as_bytes()[tag_end - 1] == b'/' || inner > close {
            body.push_str(&xml[pos..tag_end + 1]);
            pos = tag_end + 1;
            continue;
        }
        let Some(doc_end) = matching_document_end(&xml, inner) else { break };
        objects += 1;
        let name = format!("Object {objects}");
        split_flat(&xml[inner..doc_end], &format!("{name}/"), &mut out)?;
        let attrs = strip_attr(&xml[o + "<draw:object".len()..tag_end], "xlink:href");
        body.push_str(&xml[pos..o]);
        body.push_str(&format!("<draw:object{attrs} xlink:href=\"./{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\">"));
        pos = xml[doc_end..].find("</draw:object>").map_or(doc_end, |k| doc_end + k);
    }
    body.push_str(&xml[pos..]);
    split_flat(&body, "", &mut out)?;
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    let mut manifest = format!(
        "{head}<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">\
         <manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{mime}\"/>"
    );
    for (name, _) in &out {
        if name.starts_with("Object ") && name.ends_with("/content.xml") {
            manifest.push_str(&format!(
                "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"application/vnd.oasis.opendocument.chart\"/>",
                esc(name.strip_suffix("content.xml").unwrap_or(name))
            ));
        }
    }
    for (name, _) in &out {
        if name == "mimetype" {
            continue;
        }
        let mt = if name.ends_with(".xml") {
            "text/xml".to_string()
        } else {
            format!("image/{}", name.rsplit('.').next().unwrap_or("").replace("jpg", "jpeg"))
        };
        manifest.push_str(&format!("<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\"/>", esc(name), esc(&mt)));
    }
    manifest.push_str("</manifest:manifest>");
    set_entry(&mut out, "META-INF/manifest.xml", manifest.into_bytes());
    Ok(out)
}

/// Index just past the </office:document> that closes the one opening at `start`, counting nested documents.
fn matching_document_end(xml: &str, start: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = start;
    while i < xml.len() {
        let open = xml[i..].find("<office:document").map_or(usize::MAX, |k| i + k);
        let shut = i + xml[i..].find("</office:document>")?;
        if open < shut {
            if matches!(xml[open + "<office:document".len()..].chars().next(), Some(' ' | '>' | '\n' | '\t' | '\r')) {
                depth += 1;
            }
            i = open + 1;
        } else {
            depth -= 1;
            i = shut + "</office:document>".len();
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Writes `xml` (one office:document) as content.xml, styles.xml, meta.xml and settings.xml under `prefix`.
fn split_flat(xml: &str, prefix: &str, out: &mut Entries) -> Result<(), String> {
    let mut search = 0usize;
    let attrs = loop {
        let at = xml[search..].find("<office:document").map(|k| search + k).ok_or("Not an OpenDocument file")?;
        let after = at + "<office:document".len();
        if xml[after..].chars().next().map_or(false, |c| !(c.is_alphanumeric() || c == '_')) {
            let gt = xml[after..].find('>').map(|k| after + k).ok_or("Not an OpenDocument file")?;
            break strip_attr(&xml[after..gt], "office:mimetype");
        }
        search = after;
    };
    let part = |tag: &str| -> String {
        let open = format!("<office:{tag}");
        let Some(a) = xml.find(&open) else { return String::new() };
        let Some(gt) = xml[a..].find('>').map(|k| a + k) else { return String::new() };
        if xml.as_bytes()[gt - 1] == b'/' {
            return xml[a..gt + 1].to_string();
        }
        let close = format!("</office:{tag}>");
        match xml[a..].find(&close) {
            Some(k) => xml[a..a + k + close.len()].to_string(),
            None => String::new(),
        }
    };
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    let fonts = part("font-face-decls");
    let auto = part("automatic-styles");
    set_entry(
        out,
        &format!("{prefix}content.xml"),
        format!("{head}<office:document-content{attrs}>{}{fonts}{auto}{}</office:document-content>", part("scripts"), part("body")).into_bytes(),
    );
    set_entry(
        out,
        &format!("{prefix}styles.xml"),
        format!("{head}<office:document-styles{attrs}>{fonts}{}{auto}{}</office:document-styles>", part("styles"), part("master-styles")).into_bytes(),
    );
    let meta = part("meta");
    if !meta.is_empty() {
        set_entry(out, &format!("{prefix}meta.xml"), format!("{head}<office:document-meta{attrs}>{meta}</office:document-meta>").into_bytes());
    }
    let settings = part("settings");
    if !settings.is_empty() {
        set_entry(
            out,
            &format!("{prefix}settings.xml"),
            format!("{head}<office:document-settings{attrs}>{settings}</office:document-settings>").into_bytes(),
        );
    }
    Ok(())
}

// ------------------------------------------------------------------ reading a whole deck

/// Reads an .odp/.fodp deck (the Kotlin `Odf.readOdp`): the full reader, with the simple fallback when the
/// full one cannot make sense of the file.
pub fn read(data: &[u8]) -> Result<Deck, String> {
    let entries = entries_of(data)?;
    if encrypted(&entries) {
        return Err(PASSWORD_MESSAGE.into());
    }
    let root = crate::xml::parse_lenient(entry(&entries, "content.xml").ok_or("Not an OpenDocument file")?)?;
    let pages: Vec<(Option<Vec<usize>>, &Node)> =
        all_paths(&root, "draw:page").into_iter().filter_map(|p| node_at(&root, &p).map(|n| (Some(p), n))).collect();
    Ok(odp_deck(&entries, &root, &pages).0)
}

/// The deck plus the paragraph paths its lines' `ref_id`s name (1-based, in registration order).
fn odp_deck(entries: &Entries, root: &Node, pages: &[(Option<Vec<usize>>, &Node)]) -> (Deck, Vec<Vec<usize>>) {
    let reader = Reader::new(entries, root);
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
            return Err(PASSWORD_MESSAGE.into());
        }
        // A content part that is cut short or damaged keeps the pages before the damage.
        let root = crate::xml::parse_lenient(entry(&entries, "content.xml").ok_or("Not an .odp file")?)?;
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
        let path = self.holder_path.clone();
        node_at_mut(&mut self.root, &path).expect("holder")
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
        self.refs.get(usize::try_from(ref_id - 1).ok()?).cloned()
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
                    .map(|l| format!("<text:list-item><text:p text:style-name=\"{ps}\"><text:span text:style-name=\"{ts}\">{}</text:span></text:p></text:list-item>", esc(l)))
                    .collect::<String>()
            )
        } else {
            lines
                .iter()
                .map(|l| format!("<text:p text:style-name=\"{ps}\"><text:span text:style-name=\"{ts}\">{}</text:span></text:p>", esc(l)))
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
        let name = if let (Some(_), Some(cur)) = (&existing, &cur) {
            if !shared {
                cur.clone()
            } else {
                let name = self.fresh_style("VofDp");
                let mut copy = existing.clone().unwrap();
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
        if st.child("style:drawing-page-properties").is_none() {
            st.add(Node::new("style:drawing-page-properties", &[]));
        }
        let props = st.child_mut("style:drawing-page-properties").unwrap();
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

/// A shape's box in points (null: it is not placed by svg:x / y / width / height).
fn box_of(n: &Node) -> Option<Rect> {
    Some(Rect::new(pt(n.attr("svg:x")).unwrap_or(0.0), pt(n.attr("svg:y")).unwrap_or(0.0), pt(n.attr("svg:width"))?, pt(n.attr("svg:height"))?))
}

/// The box around a group's shapes, in points.
fn group_box(g: &Node) -> Option<Rect> {
    let mut boxes = Vec::new();
    fn walk(n: &Node, boxes: &mut Vec<Rect>) {
        for c in &n.children {
            if c.name == "draw:g" {
                walk(c, boxes);
            } else if c.name.starts_with("draw:") {
                if let Some(b) = box_of(c) {
                    boxes.push(b);
                }
            }
        }
    }
    walk(g, &mut boxes);
    if boxes.is_empty() { None } else { Some(bounds(&boxes)) }
}

/// Moves and scales every shape of group `g` from its box `old` to `new` (points).
fn refit(g: &mut Node, old: Rect, new: Rect) {
    for c in &mut g.children {
        if c.name == "draw:g" {
            refit(c, old, new);
        } else if c.name.starts_with("draw:") {
            if let Some(r) = box_of(c) {
                let n = resize_group(&[r], old, new)[0];
                c.set_attr("svg:x", Some(&cm(n.x)));
                c.set_attr("svg:y", Some(&cm(n.y)));
                c.set_attr("svg:width", Some(&cm(n.w)));
                c.set_attr("svg:height", Some(&cm(n.h)));
            }
        }
    }
}

/// The ODF form of a shape look: graphic-property changes (null removes) and the office:styles definitions.
fn look_odf(style: &ShapeStyle, gradient_name: &str) -> (Vec<(String, Option<String>)>, Vec<(String, String)>) {
    let (props, gradient_xml) = style::odf_graphic_props(style, gradient_name);
    const ODF_KEYS: [&str; 21] = [
        "draw:fill", "draw:fill-color", "draw:opacity", "draw:fill-gradient-name", "draw:fill-image-name", "style:repeat",
        "draw:stroke", "draw:stroke-dash", "svg:stroke-color", "svg:stroke-width", "svg:stroke-opacity",
        "draw:marker-start", "draw:marker-start-width", "draw:marker-end", "draw:marker-end-width",
        "draw:shadow", "draw:shadow-offset-x", "draw:shadow-offset-y", "draw:shadow-color", "draw:shadow-opacity",
        "loext:shadow-blur",
    ];
    // style:mirror is written by odf_graphic_props too; it is cleared with the shadow group.
    let mut clear: Vec<&str> = Vec::new();
    if style.fill.is_some() {
        clear.extend(&ODF_KEYS[..6]);
    }
    if style.line.is_some() {
        clear.extend(&ODF_KEYS[6..15]);
    }
    clear.extend(&ODF_KEYS[15..]);
    clear.push("style:mirror");
    let mut changes: Vec<(String, Option<String>)> = clear.iter().map(|k| (k.to_string(), None)).collect();
    for (k, v) in props {
        if let Some(slot) = changes.iter_mut().find(|(n, _)| *n == k) {
            slot.1 = Some(v);
        } else {
            changes.push((k, Some(v)));
        }
    }
    let mut defs: Vec<(String, String)> = Vec::new();
    if let Some(xml) = gradient_xml {
        defs.push((gradient_name.to_string(), xml));
    }
    if let Some(line) = &style.line {
        if line.color.is_some() {
            if let Some(d) = style::odf_dash_xml(line.dash) {
                defs.push(d);
            }
            if let Some(d) = style::odf_marker_xml(line.head) {
                defs.push(d);
            }
            if let Some(d) = style::odf_marker_xml(line.tail) {
                defs.push(d);
            }
        }
    }
    (changes, defs)
}

/// Puts each definition into office:styles unless one of that name is there.
fn add_defs(styles_root: &mut Node, defs: &[(String, String)]) {
    if styles_root.child("office:styles").is_none() {
        styles_root.insert(0, Node::new("office:styles", &[]));
    }
    let office = styles_root.child_mut("office:styles").unwrap();
    for (name, xml) in defs {
        let el = parse_fragment(xml);
        remove_children(office, false, |c| c.name == el.name && c.attr("draw:name") == Some(name.as_str()) && name.starts_with("Voffice"));
        if !office.children.iter().any(|c| c.name == el.name && c.attr("draw:name") == Some(name.as_str())) {
            office.add(el);
        }
    }
}

const BG_KEYS: [&str; 8] = [
    "draw:fill", "draw:fill-color", "draw:fill-gradient-name", "draw:fill-image-name", "style:repeat", "draw:opacity",
    "presentation:background-visible", "draw:background-size",
];

impl OdpDoc {
    // -------------------------------------------------------------- lists

    fn list_style_node(&self, name: Option<&str>) -> Option<Node> {
        let name = name?;
        if let Some(path) = self.styles_path() {
            if let Some(styles) = node_at(&self.root, &path) {
                if let Some(n) = styles.children.iter().find(|c| c.name == "text:list-style" && c.attr("style:name") == Some(name)) {
                    return Some(n.clone());
                }
            }
        }
        self.root.all("text:list-style").into_iter().find(|c| c.attr("style:name") == Some(name)).cloned()
    }

    fn kind_at(&self, style: Option<&str>, level: i32) -> i32 {
        // Lists: 0 none, 1 bullet, 2 number.
        match self.list_style_node(style) {
            Some(ls) if ls.kids("text:list-level-style-number").any(|l| l.attr("text:level") == Some(&format!("{}", level + 1))) => 2,
            _ => 1,
        }
    }

    /// A list style of this file's own for `kind`, made once: numbers 1. / a. / i. by level, or bullets • / –.
    fn own_list_style(&mut self, kind: i32) -> String {
        let name = if kind == 2 { "VofNum" } else { "VofBul" };
        if self.list_style_node(Some(name)).is_none() {
            let levels: String = (1..=9)
                .map(|lv| {
                    let props = format!(
                        "<style:list-level-properties text:space-before=\"{:.2}cm\" text:min-label-width=\"0.9cm\"/><style:text-properties fo:font-size=\"100%\"/>",
                        (lv - 1) as f32 * 0.9
                    );
                    if kind == 2 {
                        format!(
                            "<text:list-level-style-number text:level=\"{lv}\" style:num-format=\"{}\" style:num-suffix=\".\">{props}</text:list-level-style-number>",
                            ["1", "a", "i"][(lv - 1) % 3]
                        )
                    } else {
                        format!(
                            "<text:list-level-style-bullet text:level=\"{lv}\" text:bullet-char=\"{}\">{props}</text:list-level-style-bullet>",
                            if lv % 2 == 1 { "•" } else { "–" }
                        )
                    }
                })
                .collect();
            self.add_style(&format!("<text:list-style style:name=\"{name}\">{levels}</text:list-style>"));
        }
        name.to_string()
    }

    /// Puts paragraph `target` in or out of a list, or at another level, by rewriting its text box's lists.
    fn relist(&mut self, target: &[usize], kind: Option<i32>, level: Option<i32>) {
        // The box: the outermost draw:text-box holding the paragraph, else its custom shape.
        let mut box_path: Option<Vec<usize>> = None;
        for len in 1..target.len() {
            let prefix = &target[..len];
            if node_at(&self.root, prefix).map(|n| n.name.as_str()) == Some("draw:text-box") {
                box_path = Some(prefix.to_vec());
                break;
            }
        }
        if box_path.is_none() {
            // a custom shape that is a direct page child
            for slot in self.page_slots() {
                let mut p = self.holder_path.clone();
                p.push(slot);
                let page = node_at(&self.root, &p).cloned();
                if let Some(page) = page {
                    for (i, sh) in page.children.iter().enumerate() {
                        let mut sp = p.clone();
                        sp.push(i);
                        if sh.name == "draw:custom-shape" && target.starts_with(&sp) {
                            box_path = Some(sp);
                        }
                    }
                }
            }
        }
        let Some(box_path) = box_path else { return };
        let outline = self.page_slots().iter().any(|&slot| {
            self.holder().children[slot].children.iter().enumerate().any(|(i, f)| {
                if f.attr("presentation:class") != Some("outline") {
                    return false;
                }
                let mut p = self.holder_path.clone();
                p.push(slot);
                p.push(i);
                f.children.iter().position(|c| c.name == "draw:text-box").map(|j| {
                    let mut tp = p.clone();
                    tp.push(j);
                    tp == box_path
                }) == Some(true)
            })
        });
        struct Item {
            p: Node,
            path: Vec<usize>,
            level: i32,
            kind: i32,
            style: Option<String>,
        }
        fn walk(
            this: &OdpDoc,
            n: &Node,
            path: &[usize],
            lv: i32,
            in_list: bool,
            style: &Option<String>,
            items: &mut Vec<Item>,
        ) {
            for (i, c) in n.children.iter().enumerate() {
                let mut cp = path.to_vec();
                cp.push(i);
                match c.name.as_str() {
                    "text:p" | "text:h" => items.push(Item {
                        p: c.clone(),
                        path: cp,
                        level: if in_list { lv } else { 0 },
                        kind: if in_list { this.kind_at(style.as_deref(), lv) } else { 0 },
                        style: style.clone(),
                    }),
                    "text:list" => {
                        let st = c.attr("text:style-name").map(|s| s.to_string()).or_else(|| style.clone());
                        for (j, li) in c.children.iter().enumerate() {
                            let mut lp = cp.clone();
                            lp.push(j);
                            match li.name.as_str() {
                                "text:list-item" => walk(this, li, &lp, if in_list { lv + 1 } else { 0 }, true, &st, items),
                                "text:list-header" => walk(this, li, &lp, if in_list { lv + 1 } else { 0 }, false, &st, items),
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let Some(box_node) = node_at(&self.root, &box_path).cloned() else { return };
        let mut items: Vec<Item> = Vec::new();
        walk(self, &box_node, &box_path, 0, false, &None, &mut items);
        let Some(at_item) = items.iter().position(|it| it.path == target) else { return };
        if let Some(level) = level {
            items[at_item].level = level.clamp(0, 4);
        }
        if let Some(kind) = kind {
            items[at_item].kind = kind;
            items[at_item].style = match kind {
                0 => None,
                1 if outline => None,
                _ => Some(self.own_list_style(kind)),
            };
        }
        if items[at_item].kind == 0 {
            items[at_item].level = 0;
        }
        // rebuild: plain paragraphs as they are; a run of list paragraphs with one style becomes one list
        let mut out: Vec<Node> = Vec::new();
        let mut top: Option<usize> = None;
        let mut top_style: Option<Option<String>> = None;
        for item in items {
            if item.kind == 0 {
                top = None;
                top_style = None;
                out.push(item.p);
                continue;
            }
            if top.is_none() || top_style.as_ref() != Some(&item.style) {
                let mut list = Node::new("text:list", &[]);
                if let Some(s) = &item.style {
                    list.set_attr("text:style-name", Some(s));
                }
                out.push(list);
                top = Some(out.len() - 1);
                top_style = Some(item.style.clone());
            }
            // descend `level` nested lists under the top list, creating the way as needed
            let mut holder = Node::new("holder", &[]);
            set_children(&mut holder, std::mem::take(&mut out));
            let mut list_path = vec![top.unwrap()];
            for _ in 0..item.level {
                let list = node_at_mut(&mut holder, &list_path).unwrap();
                let li_idx = match list.children.iter().rposition(|c| c.name == "text:list-item") {
                    Some(i) => i,
                    None => {
                        list.add(Node::new("text:list-item", &[]));
                        list.children.len() - 1
                    }
                };
                list_path.push(li_idx);
                let li = node_at_mut(&mut holder, &list_path).unwrap();
                let sub_idx = match li.children.iter().rposition(|c| c.name == "text:list") {
                    Some(i) => i,
                    None => {
                        li.add(Node::new("text:list", &[]));
                        li.children.len() - 1
                    }
                };
                list_path.push(sub_idx);
            }
            let list = node_at_mut(&mut holder, &list_path).unwrap();
            let mut li = Node::new("text:list-item", &[]);
            li.add(item.p);
            list.add(li);
            out = holder.children;
        }
        if let Some(box_node) = node_at_mut(&mut self.root, &box_path) {
            let at = box_node
                .children
                .iter()
                .position(|c| matches!(c.name.as_str(), "text:p" | "text:h" | "text:list"))
                .unwrap_or(0);
            remove_children(box_node, true, |c| matches!(c.name.as_str(), "text:p" | "text:h" | "text:list"));
            insert_children(box_node, at, out);
        }
    }

    // -------------------------------------------------------------- tables

    fn table_of(&self, slide: i32, id: i32) -> Option<(usize, Node)> {
        let (i, frame) = self.node_at_id(slide, id)?;
        frame.child("table:table").map(|t| (i, t.clone()))
    }

    /// Cell fills sit in loext:graphic-properties in LibreOffice's files.
    fn cell_graphic(&self) -> &'static str {
        if self.root.attr("xmlns:loext").is_some() { "loext:graphic-properties" } else { "style:graphic-properties" }
    }

    fn cell_style(&mut self, fill: &str) -> String {
        let name = self.fresh_style("VofCe");
        let cg = self.cell_graphic();
        self.add_style(&format!(
            "<style:style style:name=\"{name}\" style:family=\"table-cell\"><{cg} draw:fill=\"solid\" draw:fill-color=\"#{fill}\" \
             draw:textarea-vertical-align=\"middle\" fo:padding-left=\"0.254cm\" fo:padding-right=\"0.254cm\"/>\
             <style:paragraph-properties fo:border=\"0.48pt solid #ffffff\"/></style:style>"
        ));
        name
    }

    // -------------------------------------------------------------- links, connectors, media details

    fn link_of_node(n: &Node) -> Option<String> {
        if n.name == "draw:a" {
            return n.attr("xlink:href").filter(|h| !h.trim().is_empty()).map(|h| h.to_string());
        }
        n.kids("presentation:event-listener")
            .find(|l| {
                matches!(l.attr("script:event-name"), None | Some("dom:click"))
                    && matches!(l.attr("presentation:action"), None | Some("show"))
                    && l.attr("xlink:href").map(|h| !h.trim().is_empty()).unwrap_or(false)
            })
            .and_then(|l| l.attr("xlink:href"))
            .map(|h| h.to_string())
    }

    fn media_of_node(&self, n: &Node) -> Option<SMedia> {
        let poster = n
            .child("draw:image")
            .and_then(|i| i.attr("xlink:href"))
            .and_then(|href| entry(&self.entries, href.strip_prefix("./").unwrap_or(href)))
            .and_then(|b| Picture::of(b.to_vec()));
        media_of(&self.entries, n, poster)
    }

    fn crop_of_node(&self, n: &Node) -> Option<SCrop> {
        let clip = self.graphic_props(n)?.attr("fo:clip")?.to_string();
        crop_from_clip(&clip, pt(n.attr("svg:width"))?, pt(n.attr("svg:height"))?)
    }

    fn xml_id_of(n: &Node) -> Option<String> {
        n.attr("xml:id").or_else(|| n.attr("draw:id")).map(|s| s.to_string())
    }

    fn resolve_shape_id(page: &Node, xml_id: Option<&str>) -> Option<i32> {
        let xml_id = xml_id?;
        let i = page.children.iter().position(|c| Self::xml_id_of(c).as_deref() == Some(xml_id))?;
        Self::id_for(page, i)
    }

    fn connector_of_node(page: &Node, n: &Node) -> Option<SConnector> {
        if n.name != "draw:connector" {
            return None;
        }
        let side = |key: &str, fallback: i32| n.attr(key).and_then(|v| v.parse::<i32>().ok()).map(connectors::side_of).unwrap_or(fallback);
        Some(SConnector {
            start_id: Self::resolve_shape_id(page, n.attr("draw:start-shape")),
            start_side: side("draw:start-glue-point", 1),
            end_id: Self::resolve_shape_id(page, n.attr("draw:end-shape")),
            end_side: side("draw:end-glue-point", 3),
        })
    }

    /// Gives the shape at `index` an xml:id a connector can name it by, when it has none.
    fn ensure_xml_id(&mut self, slide: i32, index: usize, object_id: i32) -> String {
        if let Some(id) = self.page(slide).and_then(|p| p.children.get(index)).and_then(Self::xml_id_of) {
            return id;
        }
        let mut taken: HashSet<String> = HashSet::new();
        fn walk(n: &Node, taken: &mut HashSet<String>) {
            if let Some(id) = OdpDoc::xml_id_of(n) {
                taken.insert(id);
            }
            for c in &n.children {
                walk(c, taken);
            }
        }
        walk(&self.root, &mut taken);
        let mut id = format!("vo-shape-{object_id}");
        let mut k = 1;
        while taken.contains(&id) {
            id = format!("vo-shape-{object_id}-{k}");
            k += 1;
        }
        if let Some(page) = self.page_mut(slide) {
            if let Some(shape) = page.children.get_mut(index) {
                shape.set_attr("xml:id", Some(&id));
                shape.set_attr("draw:id", Some(&id));
            }
        }
        id
    }

    fn box_fractions(&mut self, slide: i32, id: i32) -> Option<[f32; 4]> {
        self.objects(slide).into_iter().find(|o| o.id == id).map(|o| [o.x, o.y, o.w, o.h])
    }

    /// Re-routes the connector at child `index` between the shapes its ends are attached to.
    fn reroute_connector(&mut self, slide: i32, index: usize) -> bool {
        let Some(page) = self.page(slide).cloned() else { return false };
        let Some(n) = page.children.get(index) else { return false };
        let Some(conn) = Self::connector_of_node(&page, n) else { return false };
        if conn.start_id.is_none() && conn.end_id.is_none() {
            return false;
        }
        let cur = Self::id_for(&page, index)
            .and_then(|id| self.box_fractions(slide, id))
            .unwrap_or([0.35, 0.4, 0.3, 0.2]);
        let from = conn.start_id.and_then(|id| self.box_fractions(slide, id)).unwrap_or([cur[0], cur[1] + cur[3] / 2.0, 0.0, 0.0]);
        let to = conn.end_id.and_then(|id| self.box_fractions(slide, id)).unwrap_or([cur[0] + cur[2], cur[1] + cur[3] / 2.0, 0.0, 0.0]);
        let pts = connectors::route(from, conn.start_side, to, conn.end_side);
        if pts.is_empty() {
            return false;
        }
        let (pw, ph) = (self.page_w, self.page_h);
        if let Some(page) = self.page_mut(slide) {
            if let Some(n) = page.children.get_mut(index) {
                n.set_attr("svg:x1", Some(&cm(pts.first().unwrap().0 * pw)));
                n.set_attr("svg:y1", Some(&cm(pts.first().unwrap().1 * ph)));
                n.set_attr("svg:x2", Some(&cm(pts.last().unwrap().0 * pw)));
                n.set_attr("svg:y2", Some(&cm(pts.last().unwrap().1 * ph)));
            }
        }
        true
    }

    fn reroute_attached(&mut self, slide: i32, xml_id: Option<&str>) {
        let Some(xml_id) = xml_id else { return };
        let indices: Vec<usize> = match self.page(slide) {
            Some(page) => page
                .children
                .iter()
                .enumerate()
                .filter(|(_, n)| {
                    n.name == "draw:connector" && (n.attr("draw:start-shape") == Some(xml_id) || n.attr("draw:end-shape") == Some(xml_id))
                })
                .map(|(i, _)| i)
                .collect(),
            None => return,
        };
        for i in indices {
            self.reroute_connector(slide, i);
        }
    }

    // -------------------------------------------------------------- charts

    fn chart_dir_of(&self, n: &Node) -> Option<String> {
        let href = n.child("draw:object")?.attr("xlink:href")?;
        let dir = href.strip_prefix("./").unwrap_or(href).to_string();
        entry(&self.entries, &format!("{dir}/content.xml")).map(|_| dir)
    }
}

fn cell_text(c: &Node) -> String {
    c.kids("text:p").map(plain).collect::<Vec<_>>().join("\n")
}

/// One text:p per line, each keeping the first paragraph's style and the first span's.
fn set_cell_text(c: &mut Node, text: &str) {
    let p0 = c.child("text:p").cloned();
    let span = p0.as_ref().and_then(|p| p.all("text:span").into_iter().next().cloned());
    remove_children(c, true, |n| n.name == "text:p");
    for line in text.split('\n') {
        let mut p = Node::new("text:p", &[]);
        if let Some(p0) = &p0 {
            p.attrs = p0.attrs.clone();
        }
        if let Some(span) = &span {
            let mut sp = Node::new("text:span", &[]);
            sp.attrs = span.attrs.clone();
            set_node_text(&mut sp, line);
            p.add(sp);
        } else {
            set_node_text(&mut p, line);
        }
        c.add(p);
    }
}

fn table_grid(t: &Node) -> Vec<Vec<Node>> {
    t.kids("table:table-row")
        .map(|r| r.children.iter().filter(|c| c.name == "table:table-cell" || c.name == "table:covered-table-cell").cloned().collect())
        .collect()
}

/// Merged cells, or row groups this editor does not rebuild: the table then keeps its size.
fn merged_in(t: &Node) -> bool {
    !t.all("table:covered-table-cell").is_empty()
        || t.all("table:table-cell")
            .iter()
            .any(|c| c.attr("table:number-columns-spanned").is_some() || c.attr("table:number-rows-spanned").is_some())
        || t.children.iter().any(|c| c.name == "table:table-header-rows" || c.name == "table:table-rows")
}

fn chart_table_xml(categories: &[String], series: &[(String, Vec<f64>)]) -> String {
    fn num(v: f64) -> String {
        if v.is_finite() { format!("{v}") } else { "0".into() }
    }
    let mut out = String::from("<table:table table:name=\"local-table\">");
    for _ in 0..series.len() + 1 {
        out.push_str("<table:table-column/>");
    }
    out.push_str("<table:table-row><table:table-cell/>");
    for (name, _) in series {
        out.push_str(&format!("<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>", esc(name)));
    }
    out.push_str("</table:table-row>");
    for (j, c) in categories.iter().enumerate() {
        out.push_str(&format!("<table:table-row><table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>", esc(c)));
        for (_, values) in series {
            let v = values.get(j).copied().unwrap_or(0.0);
            out.push_str(&format!(
                "<table:table-cell office:value-type=\"float\" office:value=\"{}\"><text:p>{}</text:p></table:table-cell>",
                num(v),
                num(v)
            ));
        }
        out.push_str("</table:table-row>");
    }
    out.push_str("</table:table>");
    out
}

fn chart_series_xml(categories: &[String], series: &[(String, Vec<f64>)]) -> String {
    let last = categories.len() + 1;
    fn col(i: usize) -> String {
        let mut c = i;
        let mut sb = String::new();
        while c > 0 {
            sb.push((b'A' + ((c - 1) % 26) as u8) as char);
            c = (c - 1) / 26;
        }
        sb.chars().rev().collect()
    }
    series
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let c = col(i + 2);
            format!(
                "<chart:series chart:style-name=\"chSer{i}\" chart:values-cell-range-address=\"local-table.${c}$2:local-table.${c}${last}\" \
                 chart:label-cell-address=\"local-table.${c}$1\"><chart:data-point chart:repeated=\"{}\"/></chart:series>",
                categories.len()
            )
        })
        .collect()
}

const CHART_PALETTE: [&str; 6] = ["4f7cac", "ed7d31", "a5a5a5", "ffc000", "5b9bd5", "70ad47"];

/// A whole embedded chart document (Object N/content.xml) over its own internal table.
fn chart_content_xml(kind: i32, categories: &[String], series: &[(String, Vec<f64>)], title: &str) -> String {
    let cls = match kind {
        2 => "chart:line",
        3 => "chart:circle",
        _ => "chart:bar",
    };
    let ser_styles: String = (0..series.len())
        .map(|i| {
            format!(
                "<style:style style:name=\"chSer{i}\" style:family=\"chart\"><style:graphic-properties draw:fill=\"solid\" \
                 draw:fill-color=\"#{}\" draw:stroke=\"solid\" svg:stroke-color=\"#{}\"/></style:style>",
                CHART_PALETTE[i % CHART_PALETTE.len()],
                CHART_PALETTE[i % CHART_PALETTE.len()]
            )
        })
        .collect();
    let title_xml = if title.trim().is_empty() {
        String::new()
    } else {
        format!("<chart:title chart:style-name=\"chTitle\"><text:p>{}</text:p></chart:title>", esc(title))
    };
    let legend = if series.len() > 1 || kind == 3 { "<chart:legend chart:legend-position=\"bottom\"/>" } else { "" };
    let axes = if kind == 3 {
        String::new()
    } else {
        format!(
            "<chart:axis chart:dimension=\"x\" chart:name=\"primary-x\"><chart:categories chart:cell-range-address=\"local-table.$A$2:local-table.$A${}\"/></chart:axis>\
             <chart:axis chart:dimension=\"y\" chart:name=\"primary-y\"><chart:grid chart:style-name=\"chGrid\"/></chart:axis>",
            categories.len() + 1
        )
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
         xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
         xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
         xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" office:version=\"1.3\">\
         <office:automatic-styles>\
         <style:style style:name=\"chTitle\" style:family=\"chart\"><style:text-properties fo:font-size=\"18pt\" fo:font-weight=\"bold\"/></style:style>\
         <style:style style:name=\"chPlot\" style:family=\"chart\"><style:chart-properties chart:vertical=\"{}\" chart:data-source-has-labels=\"both\"/></style:style>\
         <style:style style:name=\"chGrid\" style:family=\"chart\"><style:graphic-properties draw:stroke=\"solid\" svg:stroke-color=\"#d9d9d9\"/></style:style>\
         {ser_styles}</office:automatic-styles><office:body><office:chart>\
         <chart:chart chart:class=\"{cls}\" svg:width=\"16cm\" svg:height=\"9cm\">{title_xml}{legend}\
         <chart:plot-area chart:style-name=\"chPlot\" chart:data-source-has-labels=\"both\">{}{axes}</chart:plot-area>{}\
         </chart:chart></office:chart></office:body></office:document-content>",
        kind == 1,
        chart_series_xml(categories, series),
        chart_table_xml(categories, series)
    )
}

/// The text for a layout box from `texts` (the Kotlin `SlideLayouts.textFor`).
fn layout_text(layout: i32, role: Role, texts: &[String]) -> String {
    let which = role as usize;
    if let Some(t) = texts.get(which) {
        return t.clone();
    }
    let body: Vec<&str> = texts.get(2).map(|t| t.lines().filter(|l| !l.trim().is_empty()).collect()).unwrap_or_default();
    match which {
        3 => body.iter().skip(body.len().div_ceil(2)).copied().collect::<Vec<_>>().join("\n"),
        2 => {
            if layout == layout::TWO_CONTENT as i32 || layout == layout::COMPARISON as i32 {
                body.iter().take(body.len().div_ceil(2)).copied().collect::<Vec<_>>().join("\n")
            } else {
                texts.get(2).cloned().unwrap_or_default()
            }
        }
        4 | 5 => texts.get(1).cloned().unwrap_or_default(),
        6 => "Picture".into(),
        _ => String::new(),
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
        let pages: Vec<(Option<Vec<usize>>, Node)> = self
            .page_slots()
            .into_iter()
            .map(|slot| {
                let mut p = self.holder_path.clone();
                p.push(slot);
                let node = node_at(&self.root, &p).cloned().unwrap_or_else(|| Node::new("draw:page", &[]));
                (Some(p), node)
            })
            .collect();
        let page_refs: Vec<(Option<Vec<usize>>, &Node)> = pages.iter().map(|(p, n)| (p.clone(), n)).collect();
        let (mut deck, refs) = odp_deck(&self.entries, &self.root, &page_refs);
        // Register the paragraph paths under fresh ref_ids for this reading.
        let offset = self.refs.len() as i64;
        self.refs.extend(refs);
        if offset > 0 {
            for slide in &mut deck.slides {
                for shape in &mut slide.shapes {
                    for line in &mut shape.lines {
                        if let Some(id) = line.ref_id {
                            line.ref_id = Some(id + offset);
                        }
                    }
                }
            }
        }
        // A drawn shape's key is its place on the page, which is where its link lives.
        for (i, slide) in deck.slides.iter_mut().enumerate() {
            let Some(page) = pages.get(i).map(|(_, n)| n) else { continue };
            for sh in &mut slide.shapes {
                if let Some(k) = sh.key {
                    if let Some(n) = page.children.get(k as usize) {
                        sh.link = Self::link_of_node(n);
                        if let Some(conn) = Self::connector_of_node(page, n) {
                            sh.connector = Some(conn);
                        }
                    }
                }
            }
        }
        sanitize(&mut deck);
        deck
    }

    fn set_text(&mut self, ref_id: i64, text: &str) {
        let Some(path) = self.ref_path(ref_id) else { return };
        let Some(p) = node_at_mut(&mut self.root, &path) else { return };
        if !matches!(p.name.as_str(), "text:p" | "text:h" | "text:span") {
            return;
        }
        match p.children.iter().position(|c| c.name == "text:span") {
            Some(i) => {
                let mut span = p.children[i].clone();
                set_node_text(&mut span, text);
                set_children(p, vec![span]);
            }
            None => set_node_text(p, text),
        }
        self.bump();
    }

    fn move_slide(&mut self, i: i32, to: i32) {
        let slots = self.page_slots();
        let (Ok(i), Ok(to)) = (usize::try_from(i), usize::try_from(to)) else { return };
        if i >= slots.len() || to >= slots.len() || i == to {
            return;
        }
        let holder = self.holder_mut();
        let mut pages: Vec<Node> = slots.iter().map(|&s| holder.children[s].clone()).collect();
        let page = pages.remove(i);
        pages.insert(to, page);
        for (k, &slot) in slots.iter().enumerate() {
            holder.children[slot] = pages[k].clone();
        }
        self.bump();
    }

    fn delete(&mut self, i: i32) {
        let slots = self.page_slots();
        let Ok(i) = usize::try_from(i) else { return };
        if slots.len() <= 1 || i >= slots.len() {
            return;
        }
        let slot = slots[i];
        let holder = self.holder_mut();
        holder.children.remove(slot);
        rebuild_order(holder);
        self.bump();
    }

    fn duplicate(&mut self, i: i32) {
        let Some(src) = self.page(i).cloned() else { return };
        let names: HashSet<String> = self
            .page_slots()
            .iter()
            .filter_map(|&s| self.holder().children[s].attr("draw:name"))
            .map(|n| n.to_string())
            .collect();
        let base = src.attr("draw:name").unwrap_or("page").to_string();
        let mut k = 2;
        while names.contains(&format!("{base}-{k}")) {
            k += 1;
        }
        let mut copy = src;
        strip_ids(&mut copy);
        copy.set_attr("draw:name", Some(&format!("{base}-{k}")));
        let slot = self.page_slots()[i as usize];
        let holder = self.holder_mut();
        holder.insert(slot + 1, copy);
        self.bump();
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
        // Boxes from the file are made safe to draw and move (see model::sanitize).
        let mut objs = (|| -> Vec<SObject> {
            let Some(page) = self.page(slide).cloned() else { return Vec::new() };
            let (pw, ph) = (self.page_w, self.page_h);
            let mut out = Vec::new();
            for i in 0..page.children.len() {
                let n = &page.children[i];
                if !Self::editable(n) {
                    continue;
                }
                let Some(id) = Self::id_for(&page, i) else { continue };
                if n.name == "draw:g" {
                    if let Some(b) = group_box(n) {
                        out.push(SObject {
                            id,
                            kind: "group".into(),
                            x: b.x / pw,
                            y: b.y / ph,
                            w: b.w / pw,
                            h: b.h / ph,
                            color: None,
                            aspect: if b.h > 0.0 { b.w / b.h } else { 1.0 },
                            outline: None,
                            rotation: 0.0,
                            from_file: !Self::is_mine(n),
                            label: n.all("text:p").iter().map(|p| plain(p)).collect::<Vec<_>>().join(" ").trim().chars().take(40).collect(),
                            flip_h: false,
                            flip_v: false,
                            head: 0,
                            tail: 0,
                            link: Self::link_of_node(n),
                            media: None,
                            alt_text: None,
                            crop: None,
                            connector: None,
                        });
                    }
                    continue;
                }
                if n.name == "draw:connector" {
                    let x1 = pt(n.attr("svg:x1")).unwrap_or(0.0);
                    let y1 = pt(n.attr("svg:y1")).unwrap_or(0.0);
                    let x2 = pt(n.attr("svg:x2")).unwrap_or(0.0);
                    let y2 = pt(n.attr("svg:y2")).unwrap_or(0.0);
                    let g = self.graphic_props(n).cloned();
                    out.push(SObject {
                        id,
                        kind: self.kind_of(n),
                        x: x1.min(x2) / pw,
                        y: y1.min(y2) / ph,
                        w: (x2 - x1).abs() / pw,
                        h: (y2 - y1).abs() / ph,
                        color: g.as_ref().and_then(|g| g.attr("svg:stroke-color")).and_then(rgb),
                        aspect: 1.0,
                        outline: None,
                        rotation: 0.0,
                        from_file: !Self::is_mine(n),
                        label: String::new(),
                        flip_h: x2 < x1,
                        flip_v: y2 < y1,
                        head: 0,
                        tail: 0,
                        link: Self::link_of_node(n),
                        media: None,
                        alt_text: alt_of(n),
                        crop: None,
                        connector: Self::connector_of_node(&page, n),
                    });
                    continue;
                }
                let (Some(w), Some(h)) = (pt(n.attr("svg:width")), pt(n.attr("svg:height"))) else { continue };
                let g = self.graphic_props(n).cloned();
                let kind = if n.name == "draw:frame" && n.child("table:table").is_some() {
                    "table".to_string()
                } else if n.name == "draw:frame" && n.child("draw:object").is_some() {
                    "chart".to_string()
                } else if n.name == "draw:frame" && n.attr("presentation:class").is_some() && n.child("draw:image").is_none() {
                    "text".to_string()
                } else if n.name == "draw:ellipse" {
                    "ellipse".to_string()
                } else {
                    self.kind_of(n)
                };
                let line_end = |key: &str| -> i32 {
                    g.as_ref()
                        .and_then(|g| g.attr(key))
                        .map(|name| {
                            let props = vec![("draw:stroke".to_string(), "solid".to_string()), (key.to_string(), name.to_string())];
                            style::style_from_odf(&props)
                                .line
                                .map(|l| if key == "draw:marker-start" { l.head } else { l.tail } as i32)
                                .unwrap_or(0)
                        })
                        .unwrap_or(0)
                };
                out.push(SObject {
                    id,
                    kind,
                    x: pt(n.attr("svg:x")).unwrap_or(0.0) / pw,
                    y: pt(n.attr("svg:y")).unwrap_or(0.0) / ph,
                    w: w / pw,
                    h: h / ph,
                    color: g
                        .as_ref()
                        .filter(|g| g.attr("draw:fill") == Some("solid"))
                        .and_then(|g| g.attr("draw:fill-color"))
                        .and_then(rgb)
                        .or_else(|| style_fill(&self.root, n.attr("draw:style-name"))),
                    aspect: if h > 0.0 { w / h } else { 1.0 },
                    outline: g
                        .as_ref()
                        .filter(|g| g.attr("draw:stroke") == Some("solid"))
                        .and_then(|g| g.attr("svg:stroke-color"))
                        .and_then(rgb),
                    rotation: 0.0,
                    from_file: !Self::is_mine(n),
                    label: n.all("text:p").iter().map(|p| plain(p)).collect::<Vec<_>>().join(" ").trim().chars().take(40).collect(),
                    flip_h: n.child("draw:enhanced-geometry").and_then(|e| e.attr("draw:mirror-horizontal")) == Some("true"),
                    flip_v: n.child("draw:enhanced-geometry").and_then(|e| e.attr("draw:mirror-vertical")) == Some("true"),
                    head: line_end("draw:marker-start"),
                    tail: line_end("draw:marker-end"),
                    link: Self::link_of_node(n),
                    media: self.media_of_node(n),
                    alt_text: alt_of(n),
                    crop: if n.child("draw:image").is_some() { self.crop_of_node(n) } else { None },
                    connector: None,
                });
            }
            out
        })();
        sanitize_objects(&mut objs);
        objs
    }

    fn add_picture(&mut self, slide: i32, img: &ImageInput) -> bool {
        if self.page(slide).is_none() {
            return false;
        }
        let id = self.next_id();
        let path = format!("Pictures/documents-image{id}.{}", img.ext);
        set_entry(&mut self.entries, &path, img.bytes.clone());
        self.add_manifest(&path, if img.ext == "png" { "image/png" } else { "image/jpeg" });
        let aspect = img.w_px as f32 / img.h_px as f32;
        let mut w = self.page_w * 0.4;
        let mut h = w / aspect;
        if h > self.page_h * 0.7 {
            h = self.page_h * 0.7;
            w = h * aspect;
        }
        let xml = format!(
            "<draw:frame draw:name=\"Voffice picture {id}\" draw:layer=\"layout\" svg:width=\"{}\" svg:height=\"{}\" svg:x=\"{}\" svg:y=\"{}\">\
             <draw:image xlink:href=\"{path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>",
            cm(w),
            cm(h),
            cm((self.page_w - w) / 2.0),
            cm((self.page_h - h) / 2.0)
        );
        self.add_to_page(slide, &xml)
    }

    fn add_shape(&mut self, slide: i32, kind: &str, color: i32) -> bool {
        if self.page(slide).is_none() {
            return false;
        }
        let id = self.next_id();
        let (w, h) = (self.page_w * 0.3, self.page_h * 0.3);
        self.add_style(&format!(
            "<style:style style:name=\"DocShape{id}\" style:family=\"graphic\"><style:graphic-properties draw:fill=\"solid\" draw:fill-color=\"{}\" draw:stroke=\"none\"/></style:style>",
            hex(color)
        ));
        let xml = format!(
            "<draw:custom-shape draw:name=\"Voffice shape {id}\" draw:style-name=\"DocShape{id}\" draw:layer=\"layout\" svg:width=\"{}\" svg:height=\"{}\" svg:x=\"{}\" svg:y=\"{}\">{}</draw:custom-shape>",
            cm(w),
            cm(h),
            cm((self.page_w - w) / 2.0),
            cm((self.page_h - h) / 2.0),
            Self::geometry_xml(kind, w, h, false, false)
        );
        self.add_to_page(slide, &xml)
    }

    fn update_object(&mut self, slide: i32, id: i32, x: f32, y: f32, w: f32, h: f32, color: Option<i32>) {
        let Some(page) = self.page(slide).cloned() else { return };
        let Some(i) = Self::index_of(&page, id) else { return };
        let n = page.children[i].clone();
        let Some(old) = self.objects(slide).into_iter().find(|o| o.id == id) else { return };
        if n.name == "draw:g" {
            let Some(box_) = group_box(&n) else { return };
            let new = Rect::new(
                x.clamp(0.0, 1.0) * self.page_w,
                y.clamp(0.0, 1.0) * self.page_h,
                w.clamp(0.03, 1.0) * self.page_w,
                h.clamp(0.03, 1.0) * self.page_h,
            );
            if let Some(page) = self.page_mut(slide) {
                refit(&mut page.children[i], box_, new);
            }
            let xml_id = Self::xml_id_of(&n);
            self.reroute_attached(slide, xml_id.as_deref());
            self.bump();
            return;
        }
        if n.name == "draw:connector" {
            let x1 = pt(n.attr("svg:x1")).unwrap_or(0.0);
            let x2 = pt(n.attr("svg:x2")).unwrap_or(0.0);
            let y1 = pt(n.attr("svg:y1")).unwrap_or(0.0);
            let y2 = pt(n.attr("svg:y2")).unwrap_or(0.0);
            let (pw, ph) = (self.page_w, self.page_h);
            if let Some(page) = self.page_mut(slide) {
                let n = &mut page.children[i];
                n.set_attr("svg:x1", Some(&cm((if x2 < x1 { x + w } else { x }) * pw)));
                n.set_attr("svg:x2", Some(&cm((if x2 < x1 { x } else { x + w }) * pw)));
                n.set_attr("svg:y1", Some(&cm((if y2 < y1 { y + h } else { y }) * ph)));
                n.set_attr("svg:y2", Some(&cm((if y2 < y1 { y } else { y + h }) * ph)));
            }
            self.reroute_connector(slide, i); // attached ends snap back onto their shapes
            self.bump();
            return;
        }
        let wp = w.clamp(0.03, 1.0) * self.page_w;
        let hp = if n.name == "draw:frame" && n.child("draw:image").is_some() {
            wp / old.aspect
        } else {
            h.clamp(0.03, 1.0) * self.page_h
        };
        let (pw, ph) = (self.page_w, self.page_h);
        if let Some(page) = self.page_mut(slide) {
            let shape = &mut page.children[i];
            shape.set_attr("svg:x", Some(&cm(x.clamp(0.0, 1.0) * pw)));
            shape.set_attr("svg:y", Some(&cm(y.clamp(0.0, 1.0) * ph)));
            shape.set_attr("svg:width", Some(&cm(wp)));
            shape.set_attr("svg:height", Some(&cm(hp)));
        }
        if let (Some(color), true) = (color, n.name == "draw:custom-shape") {
            if let Some(style_name) = n.attr("draw:style-name").map(|s| s.to_string()) {
                if let Some(st) = self.style_node_mut(&style_name) {
                    if let Some(g) = st.child_mut("style:graphic-properties") {
                        g.set_attr("draw:fill", Some("solid"));
                        g.set_attr("draw:fill-color", Some(&hex(color)));
                    }
                }
            }
        }
        let xml_id = Self::xml_id_of(&n);
        self.reroute_attached(slide, xml_id.as_deref());
        self.bump();
    }

    fn remove_object(&mut self, slide: i32, id: i32) {
        let Some(page) = self.page(slide).cloned() else { return };
        let Some(i) = Self::index_of(&page, id) else { return };
        let n = page.children[i].clone();
        let gone_xml_id = Self::xml_id_of(&n);
        if let Some(page) = self.page_mut(slide) {
            page.children.remove(i);
            rebuild_order(page);
            if let Some(gone) = &gone_xml_id {
                for c in page.children.iter_mut().filter(|c| c.name == "draw:connector") {
                    if c.attr("draw:start-shape") == Some(gone.as_str()) {
                        c.set_attr("draw:start-shape", None);
                        c.set_attr("draw:start-glue-point", None);
                    }
                    if c.attr("draw:end-shape") == Some(gone.as_str()) {
                        c.set_attr("draw:end-shape", None);
                        c.set_attr("draw:end-glue-point", None);
                    }
                }
            }
        }
        if Self::is_mine(&n) {
            if let Some(style_name) = n.attr("draw:style-name").map(|s| s.to_string()) {
                if let Some(path) = self.styles_path() {
                    if let Some(styles) = node_at_mut(&mut self.root, &path) {
                        if let Some(at) = styles.children.iter().position(|c| c.name == "style:style" && c.attr("style:name") == Some(style_name.as_str())) {
                            styles.children.remove(at);
                            rebuild_order(styles);
                        }
                    }
                }
            }
        }
        // Its animation goes with it (a click naming a missing shape).
        if let Some(target) = n.attr("xml:id").or_else(|| n.attr("draw:id")).map(|s| s.to_string()) {
            fn targets(x: &Node, id: &str) -> bool {
                x.attr("smil:targetElement") == Some(id) || x.children.iter().any(|c| targets(c, id))
            }
            if let Some(page) = self.page_mut(slide) {
                let seq_paths: Vec<Vec<usize>> = all_paths(page, "anim:seq")
                    .into_iter()
                    .filter(|p| node_at(page, p).and_then(|s| s.attr("presentation:node-type")) == Some("main-sequence"))
                    .collect();
                for path in seq_paths {
                    if let Some(seq) = node_at_mut(page, &path) {
                        remove_children(seq, false, |c| c.name == "anim:par" && targets(c, &target));
                    }
                }
            }
        }
        self.bump();
    }

    fn add_slide(&mut self, after: i32, layout_id: i32, texts: &[String]) -> bool {
        let count = self.page_count();
        if count == 0 {
            return false;
        }
        let src_idx = after.clamp(0, count as i32 - 1);
        let src = self.page(src_idx).cloned().unwrap();
        let names: HashSet<String> = self
            .page_slots()
            .iter()
            .filter_map(|&s| self.holder().children[s].attr("draw:name"))
            .map(|n| n.to_string())
            .collect();
        let mut k = count + 1;
        while names.contains(&format!("page{k}")) {
            k += 1;
        }
        let mut page = Node::new("draw:page", &[("draw:name", &format!("page{k}"))]);
        if let Some(m) = src.attr("draw:master-page-name") {
            page.set_attr("draw:master-page-name", Some(m));
        }
        if let Some(s) = src.attr("draw:style-name") {
            page.set_attr("draw:style-name", Some(s));
        }
        let mut id = self.next_id();
        for b in layout::boxes(u32::try_from(layout_id).unwrap_or(u32::MAX)) {
            let text = layout_text(layout_id, b.role, texts);
            let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
            let xml = self.text_frame_xml(id, b.x, b.y, b.w, b.h, &lines, b.size_pt, b.bold, b.center, b.bullet);
            id += 1;
            page.add(parse_fragment(&xml));
        }
        let at = (after + 1).clamp(0, count as i32) as usize;
        let slots = self.page_slots();
        let holder = self.holder_mut();
        if at == 0 {
            holder.insert(0, page);
        } else {
            holder.insert(slots[at - 1] + 1, page);
        }
        self.bump();
        true
    }

    fn add_text_box(&mut self, slide: i32, text: &str) -> bool {
        if self.page(slide).is_none() {
            return false;
        }
        let id = self.next_id();
        let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
        let xml = self.text_frame_xml(id, 0.25, 0.4, 0.5, 0.18, &lines, 24.0, false, false, false);
        self.add_to_page(slide, &xml)
    }

    fn format_line(&mut self, ref_id: i64, f: &LineFmt) {
        let Some(path) = self.ref_path(ref_id) else { return };
        let Some(node) = node_at(&self.root, &path).cloned() else { return };
        // The paragraph holding the line (the node itself, or the span's paragraph).
        let p_path: Vec<usize> = if matches!(node.name.as_str(), "text:p" | "text:h") {
            path.clone()
        } else {
            let mut found = None;
            for len in (1..path.len()).rev() {
                if matches!(node_at(&self.root, &path[..len]).map(|n| n.name.as_str()), Some("text:p" | "text:h")) {
                    found = Some(path[..len].to_vec());
                    break;
                }
            }
            match found {
                Some(p) => p,
                None => return,
            }
        };
        if f.bold.is_some() || f.italic.is_some() || f.underline.is_some() || f.size_pt.is_some() || f.color.is_some() || f.font.is_some() {
            // The line's text gets one span with a new style: a copy of its current span style with the changes.
            let span_path: Vec<usize> = if node.name == "text:span" {
                path.clone()
            } else {
                let p = node_at(&self.root, &p_path).cloned().unwrap();
                let spans: Vec<usize> = p.children.iter().enumerate().filter(|(_, c)| c.name == "text:span").map(|(i, _)| i).collect();
                if spans.len() == 1 {
                    let mut sp = p_path.clone();
                    sp.push(spans[0]);
                    sp
                } else {
                    // wrap the paragraph's content in a span
                    if let Some(p) = node_at_mut(&mut self.root, &p_path) {
                        let mut span = Node::new("text:span", &[]);
                        span.children = std::mem::take(&mut p.children);
                        span.order = std::mem::take(&mut p.order);
                        span.text = std::mem::take(&mut p.text);
                        set_children(p, vec![span]);
                    }
                    let mut sp = p_path.clone();
                    sp.push(0);
                    sp
                }
            };
            let span_style = node_at(&self.root, &span_path).and_then(|s| s.attr("text:style-name")).map(|s| s.to_string());
            let mut a: Vec<(String, String)> = span_style
                .as_deref()
                .and_then(|name| self.style_node(Some(name)))
                .and_then(|st| st.child("style:text-properties"))
                .map(|tp| tp.attrs.clone())
                .unwrap_or_default();
            let set = |a: &mut Vec<(String, String)>, k: &str, v: &str| {
                if let Some(slot) = a.iter_mut().find(|(n, _)| n == k) {
                    slot.1 = v.to_string();
                } else {
                    a.push((k.to_string(), v.to_string()));
                }
            };
            if let Some(v) = f.bold {
                for k in ["fo:font-weight", "style:font-weight-asian", "style:font-weight-complex"] {
                    set(&mut a, k, if v { "bold" } else { "normal" });
                }
            }
            if let Some(v) = f.italic {
                for k in ["fo:font-style", "style:font-style-asian", "style:font-style-complex"] {
                    set(&mut a, k, if v { "italic" } else { "normal" });
                }
            }
            if let Some(v) = f.underline {
                set(&mut a, "style:text-underline-style", if v { "solid" } else { "none" });
                if v {
                    set(&mut a, "style:text-underline-width", "auto");
                    set(&mut a, "style:text-underline-color", "font-color");
                }
            }
            if let Some(v) = f.size_pt {
                set(&mut a, "fo:font-size", &format!("{v:.1}pt"));
            }
            if let Some(v) = f.color {
                set(&mut a, "fo:color", &hex(v));
            }
            if let Some(v) = &f.font {
                // a named font face (style:font-name) would win over fo:font-family, so it goes
                a.retain(|(k, _)| !matches!(k.as_str(), "style:font-name" | "style:font-name-asian" | "style:font-name-complex"));
                let fam = if v.contains(' ') { format!("'{v}'") } else { v.clone() };
                set(&mut a, "fo:font-family", &fam);
                set(&mut a, "style:font-family-complex", &fam);
            }
            let name = self.fresh_style("VofT");
            let mut st = Node::new("style:style", &[("style:name", &name), ("style:family", "text")]);
            let mut tp = Node::new("style:text-properties", &[]);
            tp.attrs = a;
            st.add(tp);
            if let Some(path) = self.styles_path() {
                if let Some(styles) = node_at_mut(&mut self.root, &path) {
                    styles.add(st);
                }
            }
            if let Some(span) = node_at_mut(&mut self.root, &span_path) {
                span.set_attr("text:style-name", Some(&name));
            }
        }
        if f.align.is_some() || f.spacing.is_some() {
            let p_style = node_at(&self.root, &p_path).and_then(|p| p.attr("text:style-name")).map(|s| s.to_string());
            let old = p_style.as_deref().and_then(|name| self.style_node(Some(name))).cloned();
            let name = self.fresh_style("VofP");
            let mut st = Node::new("style:style", &[]);
            st.attrs = old.as_ref().map(|o| o.attrs.clone()).unwrap_or_default();
            st.set_attr("style:name", Some(&name));
            st.set_attr("style:family", Some("paragraph"));
            let mut props: Vec<(String, String)> = old
                .as_ref()
                .and_then(|o| o.child("style:paragraph-properties"))
                .map(|pp| pp.attrs.clone())
                .unwrap_or_default();
            let set = |props: &mut Vec<(String, String)>, k: &str, v: &str| {
                if let Some(slot) = props.iter_mut().find(|(n, _)| n == k) {
                    slot.1 = v.to_string();
                } else {
                    props.push((k.to_string(), v.to_string()));
                }
            };
            if let Some(align) = f.align {
                set(&mut props, "fo:text-align", match align { 1 => "center", 2 => "end", _ => "start" });
            }
            if let Some(spacing) = f.spacing {
                set(&mut props, "fo:line-height", &format!("{}%", (spacing * 100.0).round() as i32));
            }
            let mut pp = Node::new("style:paragraph-properties", &[]);
            pp.attrs = props;
            st.add(pp);
            if let Some(old) = &old {
                for c in old.children.iter().filter(|c| c.name != "style:paragraph-properties") {
                    st.add(c.clone());
                }
            }
            if let Some(path) = self.styles_path() {
                if let Some(styles) = node_at_mut(&mut self.root, &path) {
                    styles.add(st);
                }
            }
            if let Some(p) = node_at_mut(&mut self.root, &p_path) {
                p.set_attr("text:style-name", Some(&name));
            }
        }
        if f.list.is_some() || f.level.is_some() {
            self.relist(&p_path, f.list, f.level);
        }
        self.bump();
    }

    fn set_background(&mut self, slide: i32, color: Option<i32>) {
        if self.page(slide).is_none() {
            return;
        }
        let changes: Vec<(String, Option<String>)> = match color {
            None => vec![
                ("draw:fill".into(), None),
                ("draw:fill-color".into(), None),
                ("presentation:background-visible".into(), None),
            ],
            Some(c) => vec![
                ("draw:fill".into(), Some("solid".into())),
                ("draw:fill-color".into(), Some(hex(c))),
                ("presentation:background-visible".into(), Some("true".into())),
                ("draw:background-size".into(), Some("full".into())),
            ],
        };
        self.set_page_props(slide, &changes);
        self.bump();
    }

    fn set_notes(&mut self, slide: i32, text: &str) {
        if self.page(slide).is_none() {
            return;
        }
        let paras: Vec<Node> = text.trim_end().lines().map(|l| text_el("text:p", &[], l)).collect();
        let paras = if paras.is_empty() { vec![text_el("text:p", &[], "")] } else { paras };
        let Some(page) = self.page_mut(slide) else { return };
        if page.child("presentation:notes").is_none() {
            page.add(Node::new("presentation:notes", &[]));
        }
        let notes = page.child_mut("presentation:notes").unwrap();
        let frame_idx = match notes.all("draw:frame").into_iter().position(|f| f.attr("presentation:class") == Some("notes")) {
            Some(_) => {
                // find its path under notes
                all_paths(notes, "draw:frame")
                    .into_iter()
                    .find(|p| node_at(notes, p).and_then(|f| f.attr("presentation:class")) == Some("notes"))
            }
            None => None,
        };
        let frame_path = match frame_idx {
            Some(p) => p,
            None => {
                let mut frame = Node::new(
                    "draw:frame",
                    &[
                        ("presentation:class", "notes"),
                        ("svg:width", "16.8cm"),
                        ("svg:height", "13.4cm"),
                        ("svg:x", "2.1cm"),
                        ("svg:y", "14.1cm"),
                    ],
                );
                frame.add(Node::new("draw:text-box", &[]));
                notes.add(frame);
                vec![notes.children.len() - 1]
            }
        };
        if let Some(frame) = node_at_mut(notes, &frame_path) {
            remove_children(frame, false, |c| c.name == "draw:text-box");
            let mut tb = Node::new("draw:text-box", &[]);
            set_children(&mut tb, paras);
            frame.add(tb);
        }
        self.bump();
    }

    fn reorder_object(&mut self, slide: i32, id: i32, forward: bool) {
        let Some(page) = self.page(slide).cloned() else { return };
        let Some(i) = Self::index_of(&page, id) else { return };
        let j = if forward {
            (i + 1..page.children.len()).find(|&j| page.children[j].name.starts_with("draw:"))
        } else {
            (0..i).rev().find(|&j| page.children[j].name.starts_with("draw:"))
        };
        let Some(j) = j else { return };
        if let Some(page) = self.page_mut(slide) {
            let n = page.children.remove(i);
            page.children.insert(j, n);
            rebuild_order(page);
        }
        self.bump();
    }

    fn duplicate_object(&mut self, slide: i32, id: i32) -> Option<i32> {
        let page = self.page(slide)?.clone();
        let i = Self::index_of(&page, id)?;
        let n = &page.children[i];
        let mut copy = n.clone();
        let new_id = self.next_id();
        let o = self.objects(slide).into_iter().find(|o| o.id == id);
        copy.set_attr("xml:id", None);
        copy.set_attr("draw:id", None);
        copy.set_attr("presentation:class", None);
        copy.set_attr("presentation:placeholder", None);
        copy.set_attr("presentation:user-transformed", None);
        copy.set_attr("draw:name", Some(&format!("Voffice copy {new_id}")));
        if let Some(o) = o {
            if n.name != "draw:g" {
                copy.set_attr("svg:x", Some(&cm((o.x + 0.03).min(0.95) * self.page_w)));
                copy.set_attr("svg:y", Some(&cm((o.y + 0.03).min(0.95) * self.page_h)));
            }
        }
        if let Some(page) = self.page_mut(slide) {
            page.insert(i + 1, copy);
        }
        self.bump();
        Some(new_id)
    }

    fn set_fill(&mut self, slide: i32, id: i32, color: Option<i32>) {
        let attrs = match color {
            None => vec![("draw:fill".to_string(), Some("none".to_string()))],
            Some(c) => vec![("draw:fill".to_string(), Some("solid".to_string())), ("draw:fill-color".to_string(), Some(hex(c)))],
        };
        self.set_graphic(slide, id, &attrs);
    }

    fn set_outline(&mut self, slide: i32, id: i32, color: Option<i32>, width_pt: f32) {
        let attrs = match color {
            None => vec![("draw:stroke".to_string(), Some("none".to_string()))],
            Some(c) => vec![
                ("draw:stroke".to_string(), Some("solid".to_string())),
                ("svg:stroke-color".to_string(), Some(hex(c))),
                ("svg:stroke-width".to_string(), Some(cm(width_pt))),
            ],
        };
        self.set_graphic(slide, id, &attrs);
    }

    fn set_transition(&mut self, slide: i32, kind: i32) {
        if self.page(slide).is_none() {
            return;
        }
        let (ty, sub): (Option<&str>, Option<&str>) = match kind {
            1 => (Some("fade"), Some("crossfade")),
            2 => (Some("pushWipe"), Some("fromRight")),
            3 => (Some("barWipe"), Some("leftToRight")),
            4 => (Some("slideWipe"), Some("fromRight")),
            5 => (Some("ellipseWipe"), Some("circle")),
            _ => (None, None),
        };
        // LibreOffice also keeps the transition as a transitionFilter in the page's timing tree: drop it.
        fn is_main(n: &Node) -> bool {
            n.name == "anim:seq" && n.attr("presentation:node-type") == Some("main-sequence")
        }
        if let Some(page) = self.page_mut(slide) {
            remove_children(page, false, |c| {
                c.name == "anim:par"
                    && !c.all("anim:transitionFilter").is_empty()
                    && !c.all("anim:seq").iter().any(|s| is_main(s))
                    && c.all("anim:animate").is_empty()
            });
            for tr in page.children.iter_mut().filter(|c| c.name == "anim:par") {
                remove_children(tr, false, |c| !is_main(c) && !c.all("anim:transitionFilter").is_empty());
            }
            let filters: Vec<Vec<usize>> = page
                .children
                .iter()
                .enumerate()
                .filter(|(_, c)| c.name == "anim:transitionFilter")
                .map(|(i, _)| vec![i])
                .collect();
            for path in filters.into_iter().rev() {
                page.children.remove(path[0]);
            }
            rebuild_order(page);
        }
        if ty.is_some() {
            declare_ns(&mut self.root, &[("xmlns:smil", "urn:oasis:names:tc:opendocument:xmlns:smil-compatible:1.0")]);
        }
        self.set_page_props(
            slide,
            &[
                ("smil:type".into(), ty.map(|s| s.to_string())),
                ("smil:subtype".into(), sub.map(|s| s.to_string())),
                ("smil:direction".into(), None),
                ("presentation:transition-speed".into(), ty.map(|_| "medium".to_string())),
                ("presentation:transition-type".into(), None),
                ("smil:fadeColor".into(), None),
            ],
        );
        self.bump();
    }

    fn set_builds(&mut self, slide: i32, keys: &[i32], effects_list: &[i32]) {
        let mut seen: Vec<i32> = Vec::new();
        for k in keys {
            if !seen.contains(k) {
                seen.push(*k);
            }
        }
        let anims: Vec<Anim> = seen
            .iter()
            .enumerate()
            .map(|(i, k)| {
                Anim::new(
                    u32::try_from(*k).unwrap_or(0),
                    EffectClass::Entrance,
                    u16::try_from(effects_list.get(i).copied().unwrap_or(effects::FADE)).unwrap_or(0),
                    Trigger::OnClick,
                    0,
                    0,
                )
            })
            .collect();
        self.set_anims(slide, &anims);
    }

    fn set_anims(&mut self, slide: i32, anims: &[Anim]) {
        let Some(page) = self.page(slide).cloned() else { return };
        let live: Vec<Anim> = anims
            .iter()
            .copied()
            .filter(|a| page.children.get(a.key as usize).map(|n| n.name.starts_with("draw:")).unwrap_or(false))
            .collect();
        // Shapes are named by id in the timing tree: give the ones without an id one.
        let mut taken: HashSet<String> = HashSet::new();
        fn walk(n: &Node, taken: &mut HashSet<String>) {
            if let Some(id) = n.attr("xml:id") {
                taken.insert(id.to_string());
            }
            if let Some(id) = n.attr("draw:id") {
                taken.insert(id.to_string());
            }
            for c in &n.children {
                walk(c, taken);
            }
        }
        walk(&self.root, &mut taken);
        let mut keys: Vec<u32> = Vec::new();
        for a in &live {
            if !keys.contains(&a.key) {
                keys.push(a.key);
            }
        }
        let mut next = 1;
        for k in keys {
            let needs = self
                .page(slide)
                .and_then(|p| p.children.get(k as usize))
                .map(|n| n.attr("xml:id").is_none() && n.attr("draw:id").is_none())
                .unwrap_or(false);
            if needs {
                while taken.contains(&format!("vo-anim{next}")) {
                    next += 1;
                }
                let id = format!("vo-anim{next}");
                taken.insert(id.clone());
                if let Some(page) = self.page_mut(slide) {
                    if let Some(n) = page.children.get_mut(k as usize) {
                        n.set_attr("xml:id", Some(&id));
                        n.set_attr("draw:id", Some(&id));
                    }
                }
            }
        }
        // Out with the old main sequence; transitions stay where they are.
        if let Some(page) = self.page_mut(slide) {
            for tr in page.children.iter_mut().filter(|c| c.name == "anim:par") {
                remove_children(tr, false, |c| c.name == "anim:seq" && c.attr("presentation:node-type") == Some("main-sequence"));
            }
            remove_children(page, false, |c| c.name == "anim:par" && c.children.is_empty());
        }
        let ids: HashMap<u32, String> = self
            .page(slide)
            .map(|page| {
                page.children
                    .iter()
                    .enumerate()
                    .filter_map(|(k, n)| n.attr("xml:id").or_else(|| n.attr("draw:id")).map(|id| (k as u32, id.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        let xml = fx::timing_odf_xml(&live, |key| ids.get(&key).cloned().unwrap_or_default());
        let seq = if xml.is_empty() {
            None
        } else {
            parse_xml(xml.as_bytes()).ok().and_then(|root| root.child("anim:seq").cloned())
        };
        if let Some(seq) = seq {
            declare_ns(
                &mut self.root,
                &[
                    ("xmlns:anim", "urn:oasis:names:tc:opendocument:xmlns:animation:1.0"),
                    ("xmlns:smil", "urn:oasis:names:tc:opendocument:xmlns:smil-compatible:1.0"),
                    ("xmlns:svg", "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"),
                ],
            );
            if let Some(page) = self.page_mut(slide) {
                let root_par = page
                    .children
                    .iter()
                    .position(|c| c.name == "anim:par" && c.attr("presentation:node-type") == Some("timing-root"));
                let idx = match root_par {
                    Some(i) => i,
                    None => {
                        let tr = Node::new("anim:par", &[("presentation:node-type", "timing-root")]);
                        match page.children.iter().position(|c| c.name == "presentation:notes") {
                            Some(notes) => page.insert(notes, tr),
                            None => page.add(tr),
                        }
                        page.children.iter().position(|c| c.name == "anim:par" && c.attr("presentation:node-type") == Some("timing-root")).unwrap()
                    }
                };
                page.children[idx].add(seq);
            }
        }
        self.bump();
    }

    fn set_transition_fx(&mut self, slide: i32, t: &Transition) {
        if self.page(slide).is_none() {
            return;
        }
        self.set_transition(slide, 0);
        declare_ns(&mut self.root, &[("xmlns:smil", "urn:oasis:names:tc:opendocument:xmlns:smil-compatible:1.0")]);
        let mut changes: Vec<(String, Option<String>)> =
            fx::ODF_TRANSITION_ATTRS.iter().map(|k| (k.to_string(), None)).collect();
        for (k, v) in fx::transition_odf_attrs(t) {
            if let Some(slot) = changes.iter_mut().find(|(n, _)| *n == k) {
                slot.1 = Some(v);
            } else {
                changes.push((k, Some(v)));
            }
        }
        self.set_page_props(slide, &changes);
        self.bump();
    }

    fn set_hidden(&mut self, slide: i32, hidden: bool) {
        if self.page(slide).is_none() {
            return;
        }
        self.set_page_props(slide, &[("presentation:visibility".into(), if hidden { Some("hidden".into()) } else { None })]);
        self.bump();
    }

    fn set_slide_numbers(&mut self, on: bool) {
        for slot in self.page_slots() {
            let mut p = self.holder_path.clone();
            p.push(slot);
            if let Some(page) = node_at_mut(&mut self.root, &p) {
                remove_children(page, false, is_number_box);
            }
        }
        if on {
            let pst = self.fresh_style("VofP");
            self.add_style(&format!(
                "<style:style style:name=\"{pst}\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"end\"/></style:style>"
            ));
            let tst = self.fresh_style("VofT");
            self.add_style(&format!(
                "<style:style style:name=\"{tst}\" style:family=\"text\"><style:text-properties fo:font-size=\"12pt\" fo:color=\"#7f7f7f\"/></style:style>"
            ));
            let gst = self.fresh_style("VofGr");
            self.add_style(&format!(
                "<style:style style:name=\"{gst}\" style:family=\"graphic\"><style:graphic-properties draw:stroke=\"none\" draw:fill=\"none\" draw:textarea-vertical-align=\"bottom\"/></style:style>"
            ));
            let count = self.page_count();
            for i in 0..count {
                let id = self.next_id();
                let mut frame = Node::new(
                    "draw:frame",
                    &[
                        ("draw:name", &format!("Voffice slide number {id}")),
                        ("draw:style-name", &gst),
                        ("draw:layer", "layout"),
                        ("svg:width", &cm(self.page_w * 0.16)),
                        ("svg:height", &cm(self.page_h * 0.07)),
                        ("svg:x", &cm(self.page_w * 0.80)),
                        ("svg:y", &cm(self.page_h * 0.91)),
                    ],
                );
                let mut tb = Node::new("draw:text-box", &[]);
                let mut p = Node::new("text:p", &[("text:style-name", &pst)]);
                let mut span = Node::new("text:span", &[("text:style-name", &tst)]);
                span.add(text_el("text:page-number", &[("text:select-page", "current")], &format!("{}", i + 1)));
                p.add(span);
                tb.add(p);
                frame.add(tb);
                if let Some(page) = self.page_mut(i as i32) {
                    page.add(frame);
                }
            }
        }
        self.bump();
    }

    fn add_table(&mut self, slide: i32, rows: i32, cols: i32) -> Option<i32> {
        self.page(slide)?;
        let r = rows.clamp(1, 30);
        let c = cols.clamp(1, 12);
        let id = self.next_id();
        let w = self.page_w * 0.8;
        let rh = (self.page_h * 0.08).max(28.8);
        let co = self.fresh_style("VofCo");
        self.add_style(&format!(
            "<style:style style:name=\"{co}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{}\" style:use-optimal-column-width=\"false\"/></style:style>",
            cm(w / c as f32)
        ));
        let ro = self.fresh_style("VofRo");
        self.add_style(&format!(
            "<style:style style:name=\"{ro}\" style:family=\"table-row\"><style:table-row-properties style:row-height=\"{}\" style:use-optimal-row-height=\"false\"/></style:style>",
            cm(rh)
        ));
        let head = self.cell_style("4f7cac");
        let odd = self.cell_style("e3eaf3");
        let even = self.cell_style("f2f5f9");
        let t_head = self.fresh_style("VofTc");
        self.add_style(&format!(
            "<style:style style:name=\"{t_head}\" style:family=\"text\"><style:text-properties fo:color=\"#ffffff\" fo:font-weight=\"bold\" fo:font-size=\"16pt\"/></style:style>"
        ));
        let t_body = self.fresh_style("VofTc");
        self.add_style(&format!(
            "<style:style style:name=\"{t_body}\" style:family=\"text\"><style:text-properties fo:color=\"#1f1f1f\" fo:font-size=\"16pt\"/></style:style>"
        ));
        let body: String = (0..r)
            .map(|ri| {
                format!(
                    "<table:table-row table:style-name=\"{ro}\" table:default-cell-style-name=\"{}\">{}</table:table-row>",
                    if ri == 0 { &head } else if ri % 2 == 1 { &odd } else { &even },
                    (0..c)
                        .map(|_| format!(
                            "<table:table-cell><text:p><text:span text:style-name=\"{}\"></text:span></text:p></table:table-cell>",
                            if ri == 0 { &t_head } else { &t_body }
                        ))
                        .collect::<String>()
                )
            })
            .collect();
        let xml = format!(
            "<draw:frame draw:name=\"Voffice table {id}\" draw:layer=\"layout\" svg:width=\"{}\" svg:height=\"{}\" svg:x=\"{}\" svg:y=\"{}\">\
             <table:table>{}{body}</table:table></draw:frame>",
            cm(w),
            cm(rh * r as f32),
            cm((self.page_w - w) / 2.0),
            cm(self.page_h * 0.28),
            (0..c).map(|_| format!("<table:table-column table:style-name=\"{co}\"/>")).collect::<String>()
        );
        if self.add_to_page(slide, &xml) { Some(id) } else { None }
    }

    fn table_cells(&mut self, slide: i32, id: i32) -> Option<Vec<Vec<String>>> {
        let (_, t) = self.table_of(slide, id)?;
        Some(
            table_grid(&t)
                .iter()
                .map(|row| row.iter().map(|c| if c.name == "table:covered-table-cell" { String::new() } else { cell_text(c) }).collect())
                .collect(),
        )
    }

    fn set_table(&mut self, slide: i32, id: i32, cells: &[Vec<String>]) -> bool {
        let Some((frame_idx, t)) = self.table_of(slide, id) else { return false };
        if cells.is_empty() || cells.iter().all(|r| r.is_empty()) {
            return false;
        }
        let rows: Vec<Node> = t.kids("table:table-row").cloned().collect();
        if rows.is_empty() {
            return false;
        }
        let frame = self.page(slide).map(|p| p.children[frame_idx].clone()).unwrap();
        let mut table = t;
        if !merged_in(&table) {
            let r = cells.len();
            let c = cells.iter().map(|row| row.len()).max().unwrap_or(1).max(1);
            let cols: Vec<Node> = table
                .kids("table:table-column")
                .flat_map(|col| {
                    let n = col.attr("table:number-columns-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 64);
                    (0..n)
                        .map(|_| {
                            let mut col = col.clone();
                            col.set_attr("table:number-columns-repeated", None);
                            col
                        })
                        .collect::<Vec<_>>()
                })
                .collect();
            if cols.len() != c || table.kids("table:table-column").count() != c {
                let fw = pt(frame.attr("svg:width")).unwrap_or(self.page_w * 0.8);
                let co = self.fresh_style("VofCo");
                self.add_style(&format!(
                    "<style:style style:name=\"{co}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{}\" style:use-optimal-column-width=\"false\"/></style:style>",
                    cm(fw / c as f32)
                ));
                let base = cols.last().cloned().unwrap_or_else(|| Node::new("table:table-column", &[]));
                let at = table.children.iter().position(|n| n.name == "table:table-column").unwrap_or(0);
                remove_children(&mut table, false, |n| n.name == "table:table-column");
                let new_cols: Vec<Node> = (0..c)
                    .map(|_| {
                        let mut col = base.clone();
                        col.set_attr("table:style-name", Some(&co));
                        col
                    })
                    .collect();
                insert_children(&mut table, at, new_cols);
            }
            let new_rows: Vec<Node> = (0..r)
                .map(|ri| {
                    let src = rows.get(ri).unwrap_or_else(|| rows.last().unwrap());
                    let tcs: Vec<Node> = src.kids("table:table-cell").cloned().collect();
                    let mut out = Node::new(&src.name, &[]);
                    out.attrs = src.attrs.clone();
                    for ci in 0..c {
                        let cell = match tcs.get(ci) {
                            Some(cell) => cell.clone(),
                            None => {
                                let mut cell = tcs.last().cloned().unwrap_or_else(|| Node::new("table:table-cell", &[]));
                                cell.set_attr("table:number-columns-repeated", None);
                                cell
                            }
                        };
                        out.add(cell);
                    }
                    out
                })
                .collect();
            let at = table.children.iter().position(|n| n.name == "table:table-row").unwrap_or(table.children.len());
            remove_children(&mut table, false, |n| n.name == "table:table-row");
            // the frame's height follows the rows, where their heights are known
            let hs: Vec<Option<f32>> = new_rows
                .iter()
                .map(|rw| {
                    rw.attr("table:style-name")
                        .and_then(|name| self.style_node(Some(name)))
                        .and_then(|st| st.child("style:table-row-properties"))
                        .and_then(|p| pt(p.attr("style:row-height")))
                })
                .collect();
            insert_children(&mut table, at, new_rows);
            if hs.iter().all(|h| h.is_some()) {
                let total: f32 = hs.iter().map(|h| h.unwrap()).sum();
                if let Some(page) = self.page_mut(slide) {
                    page.children[frame_idx].set_attr("svg:height", Some(&cm(total)));
                }
            }
        }
        // write the cell texts into the (possibly rebuilt) grid
        let grid_rows: Vec<usize> = table.children.iter().enumerate().filter(|(_, n)| n.name == "table:table-row").map(|(i, _)| i).collect();
        for (ri, &row_idx) in grid_rows.iter().enumerate() {
            let cell_idx: Vec<usize> = table.children[row_idx]
                .children
                .iter()
                .enumerate()
                .filter(|(_, n)| n.name == "table:table-cell" || n.name == "table:covered-table-cell")
                .map(|(i, _)| i)
                .collect();
            for (ci, &idx) in cell_idx.iter().enumerate() {
                let cell = &mut table.children[row_idx].children[idx];
                if cell.name != "table:covered-table-cell" {
                    let text = cells.get(ri).and_then(|row| row.get(ci)).cloned().unwrap_or_default();
                    set_cell_text(cell, &text);
                }
            }
        }
        if let Some(page) = self.page_mut(slide) {
            if let Some(frame) = page.children.get_mut(frame_idx) {
                if let Some(slot) = frame.children.iter_mut().find(|c| c.name == "table:table") {
                    *slot = table;
                }
            }
        }
        self.bump();
        true
    }

    fn table_has_merged_cells(&mut self, slide: i32, id: i32) -> bool {
        self.table_of(slide, id).map(|(_, t)| merged_in(&t)).unwrap_or(false)
    }

    fn link_of(&mut self, slide: i32, id: i32) -> Option<String> {
        self.node_at_id(slide, id).and_then(|(_, n)| Self::link_of_node(n))
    }

    fn set_link(&mut self, slide: i32, id: i32, url: Option<&str>) {
        let Some(page) = self.page(slide).cloned() else { return };
        let Some(i) = Self::index_of(&page, id) else { return };
        let link = url.map(|u| u.trim()).filter(|u| !u.is_empty()).map(|u| u.to_string());
        if link.is_some() {
            declare_ns(
                &mut self.root,
                &[
                    ("xmlns:script", "urn:oasis:names:tc:opendocument:xmlns:script:1.0"),
                    ("xmlns:presentation", "urn:oasis:names:tc:opendocument:xmlns:presentation:1.0"),
                    ("xmlns:xlink", "http://www.w3.org/1999/xlink"),
                ],
            );
        }
        if let Some(page) = self.page_mut(slide) {
            let n = &mut page.children[i];
            // Only the link interaction goes; other click actions on the shape stay.
            remove_children(n, false, |l| {
                l.name == "presentation:event-listener"
                    && matches!(l.attr("script:event-name"), None | Some("dom:click"))
                    && matches!(l.attr("presentation:action"), None | Some("show"))
                    && l.attr("xlink:href").map(|h| !h.trim().is_empty()).unwrap_or(false)
            });
            if let Some(link) = link {
                n.insert(
                    0,
                    Node::new(
                        "presentation:event-listener",
                        &[
                            ("script:event-name", "dom:click"),
                            ("presentation:action", "show"),
                            ("xlink:href", &link),
                            ("xlink:type", "simple"),
                            ("xlink:show", "new"),
                        ],
                    ),
                );
            }
        }
        self.bump();
    }

    fn add_chart(&mut self, slide: i32, kind: i32, categories: &[String], series: &[(String, Vec<f64>)], title: &str) -> Option<i32> {
        self.page(slide)?;
        let cats: Vec<String> = categories.iter().map(|c| c.trim().to_string()).take(200).collect();
        let sers: Vec<(String, Vec<f64>)> = series
            .iter()
            .take(20)
            .map(|(name, values)| {
                let name = name.trim();
                (if name.is_empty() { "Series".to_string() } else { name.to_string() }, values.clone())
            })
            .collect();
        if cats.is_empty() || sers.is_empty() || sers.iter().all(|(_, v)| v.is_empty()) {
            return None;
        }
        let k = kind.clamp(0, 3);
        let obj = self
            .entries
            .iter()
            .filter_map(|(name, _)| {
                let rest = name.strip_prefix("Object ")?.strip_suffix("/content.xml")?;
                rest.parse::<i32>().ok()
            })
            .max()
            .unwrap_or(0)
            + 1;
        let dir = format!("Object {obj}");
        set_entry(&mut self.entries, &format!("{dir}/content.xml"), chart_content_xml(k, &cats, &sers, title.trim()).into_bytes());
        set_entry(
            &mut self.entries,
            &format!("{dir}/styles.xml"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-styles xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" office:version=\"1.3\"><office:styles/></office:document-styles>"
                .as_bytes()
                .to_vec(),
        );
        set_entry(
            &mut self.entries,
            &format!("{dir}/meta.xml"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-meta xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" office:version=\"1.3\"><office:meta/></office:document-meta>"
                .as_bytes()
                .to_vec(),
        );
        self.add_manifest(&format!("{dir}/"), "application/vnd.oasis.opendocument.chart");
        self.add_manifest(&format!("{dir}/content.xml"), "text/xml");
        self.add_manifest(&format!("{dir}/styles.xml"), "text/xml");
        self.add_manifest(&format!("{dir}/meta.xml"), "text/xml");
        let id = self.next_id();
        let (w, h) = (self.page_w * 0.8, self.page_h * 0.62);
        let mut frame = Node::new(
            "draw:frame",
            &[
                ("draw:name", &format!("Voffice chart {id}")),
                ("draw:layer", "layout"),
                ("svg:width", &cm(w)),
                ("svg:height", &cm(h)),
                ("svg:x", &cm((self.page_w - w) / 2.0)),
                ("svg:y", &cm(self.page_h * 0.22)),
            ],
        );
        frame.add(Node::new(
            "draw:object",
            &[("xlink:href", &format!("./{dir}")), ("xlink:type", "simple"), ("xlink:show", "embed"), ("xlink:actuate", "onLoad")],
        ));
        if let Some(page) = self.page_mut(slide) {
            page.add(frame);
        }
        self.bump();
        Some(id)
    }

    fn add_line(&mut self, slide: i32, kind: &str, color: i32, head: i32, tail: i32) -> Option<i32> {
        self.page(slide)?;
        let id = self.next_id();
        let (w, h) = (self.page_w * 0.3, self.page_h * 0.2);
        let ends: String = self
            .end_attrs(head, tail)
            .iter()
            .filter_map(|(k, v)| v.as_ref().map(|v| format!(" {k}=\"{}\"", esc(v))))
            .collect();
        self.add_style(&format!(
            "<style:style style:name=\"DocShape{id}\" style:family=\"graphic\"><style:graphic-properties draw:fill=\"none\" draw:stroke=\"solid\" svg:stroke-color=\"{}\" svg:stroke-width=\"{}\"{ends}/></style:style>",
            hex(color),
            cm(2.0)
        ));
        let xml = format!(
            "<draw:custom-shape draw:name=\"Voffice line {id}\" draw:style-name=\"DocShape{id}\" draw:layer=\"layout\" svg:width=\"{}\" svg:height=\"{}\" svg:x=\"{}\" svg:y=\"{}\">{}</draw:custom-shape>",
            cm(w),
            cm(h),
            cm((self.page_w - w) / 2.0),
            cm((self.page_h - h) / 2.0),
            Self::geometry_xml(kind, w, h, false, false)
        );
        if self.add_to_page(slide, &xml) { Some(id) } else { None }
    }

    fn set_line_ends(&mut self, slide: i32, id: i32, head: i32, tail: i32) {
        let attrs = self.end_attrs(head, tail);
        self.set_graphic(slide, id, &attrs);
    }

    fn flip_object(&mut self, slide: i32, id: i32, horizontal: bool) {
        let Some(page) = self.page(slide).cloned() else { return };
        let Some(i) = Self::index_of(&page, id) else { return };
        if page.children[i].child("draw:enhanced-geometry").is_none() {
            return; // custom shapes and lines only
        }
        let key = if horizontal { "draw:mirror-horizontal" } else { "draw:mirror-vertical" };
        if let Some(page) = self.page_mut(slide) {
            if let Some(geo) = page.children[i].child_mut("draw:enhanced-geometry") {
                let on = geo.attr(key) == Some("true");
                geo.set_attr(key, if on { None } else { Some("true") });
            }
        }
        self.bump();
    }

    fn order_objects(&mut self, slide: i32, ids: &[i32], how: i32) {
        let Some(page) = self.page(slide).cloned() else { return };
        let slots: Vec<usize> = page.children.iter().enumerate().filter(|(_, n)| n.name.starts_with("draw:")).map(|(i, _)| i).collect();
        let sel: Vec<u32> = slots
            .iter()
            .enumerate()
            .filter(|(_, &slot)| Self::editable(&page.children[slot]) && Self::id_for(&page, slot).map(|id| ids.contains(&id)).unwrap_or(false))
            .map(|(k, _)| k as u32)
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
        let order = reorder(&(0..slots.len() as u32).collect::<Vec<_>>(), &sel, how);
        if let Some(page) = self.page_mut(slide) {
            let nodes: Vec<Node> = slots.iter().map(|&s| page.children[s].clone()).collect();
            for (k, &from) in order.iter().enumerate() {
                page.children[slots[k]] = nodes[from as usize].clone();
            }
        }
        self.bump();
    }

    fn group_objects(&mut self, slide: i32, ids: &[i32]) -> Option<i32> {
        let page = self.page(slide)?.clone();
        let idx: Vec<usize> = page
            .children
            .iter()
            .enumerate()
            .filter(|(i, n)| Self::editable(n) && Self::id_for(&page, *i).map(|id| ids.contains(&id)).unwrap_or(false))
            .map(|(i, _)| i)
            .collect();
        let nodes: Vec<Node> = idx.iter().map(|&i| page.children[i].clone()).collect();
        // placeholders stay on their own
        if nodes.len() < 2 || nodes.iter().any(|n| n.attr("presentation:class").is_some()) {
            return None;
        }
        let id = self.next_id();
        let mut g = Node::new("draw:g", &[("draw:name", &format!("Voffice group {id}"))]);
        set_children(&mut g, nodes);
        if let Some(page) = self.page_mut(slide) {
            let at = idx.last().unwrap() + 1;
            page.insert(at, g);
            // remove the originals (now shifted by the insert when they were before it)
            let mut remove: Vec<usize> = idx.clone();
            remove.sort_unstable_by(|a, b| b.cmp(a));
            for i in remove {
                page.children.remove(i);
            }
            rebuild_order(page);
        }
        self.bump();
        Some(id)
    }

    fn ungroup_object(&mut self, slide: i32, id: i32) -> Vec<i32> {
        let Some(page) = self.page(slide).cloned() else { return Vec::new() };
        let Some(at) = Self::index_of(&page, id).filter(|&i| page.children[i].name == "draw:g") else { return Vec::new() };
        let kids = page.children[at].children.clone();
        let count = kids.len();
        if let Some(page) = self.page_mut(slide) {
            page.children.remove(at);
            insert_children(page, at, kids);
        }
        self.bump();
        let Some(page) = self.page(slide) else { return Vec::new() };
        (0..count)
            .filter_map(|k| {
                let i = at + k;
                if Self::editable(&page.children[i]) { Self::id_for(page, i) } else { None }
            })
            .collect()
    }

    fn shape_style(&mut self, slide: i32, id: i32) -> Option<ShapeStyle> {
        let (_, n) = self.node_at_id(slide, id)?;
        let n = n.clone();
        Reader::new(&self.entries, &self.root).look_of_node(&n)
    }

    fn set_shape_style(&mut self, slide: i32, id: i32, style: &ShapeStyle) {
        let (changes, defs) = look_odf(style, &Self::gradient_name(style.fill.as_ref()));
        if !defs.is_empty() {
            self.edit_styles(|st| add_defs(st, &defs));
        }
        declare_odf_namespaces(&mut self.root);
        self.set_graphic(slide, id, &changes);
    }

    fn set_background_fill(&mut self, slide: i32, fill: Option<&Fill>) {
        if self.page(slide).is_none() {
            return;
        }
        let gradient = matches!(fill, Some(Fill::Linear { .. } | Fill::Radial { .. }));
        if !gradient {
            self.set_background(slide, fill.and_then(fill_color));
            return;
        }
        let name = Self::gradient_name(fill);
        let look = ShapeStyle { fill: fill.cloned(), ..Default::default() };
        let (changes, defs) = look_odf(&look, &name);
        self.edit_styles(|st| add_defs(st, &defs));
        let mut props: Vec<(String, Option<String>)> = BG_KEYS.iter().map(|k| (k.to_string(), None)).collect();
        for (k, v) in changes {
            if BG_KEYS.contains(&k.as_str()) {
                if let Some(slot) = props.iter_mut().find(|(n, _)| *n == k) {
                    slot.1 = v;
                }
            }
        }
        for (k, v) in [("presentation:background-visible", "true"), ("draw:background-size", "full")] {
            if let Some(slot) = props.iter_mut().find(|(n, _)| n == k) {
                slot.1 = Some(v.to_string());
            }
        }
        self.set_page_props(slide, &props);
        self.bump();
    }

    fn set_background_picture(&mut self, slide: i32, img: &ImageInput) -> bool {
        if self.page(slide).is_none() {
            return false;
        }
        let n = self
            .entries
            .iter()
            .filter_map(|(name, _)| {
                let rest = name.strip_prefix("Pictures/voffice-bg")?;
                let (num, _) = rest.split_once('.')?;
                num.parse::<i32>().ok()
            })
            .max()
            .unwrap_or(0)
            + 1;
        let path = format!("Pictures/voffice-bg{n}.{}", img.ext);
        let name = format!("Voffice_Background_{n}");
        set_entry(&mut self.entries, &path, img.bytes.clone());
        self.add_manifest(&path, if img.ext == "png" { "image/png" } else { "image/jpeg" });
        let def = format!(
            "<draw:fill-image draw:name=\"{name}\" xlink:href=\"{path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>"
        );
        let defs = vec![(name.clone(), def)];
        self.edit_styles(|st| add_defs(st, &defs));
        let mut props: Vec<(String, Option<String>)> = BG_KEYS.iter().map(|k| (k.to_string(), None)).collect();
        for (k, v) in [
            ("draw:fill", "bitmap"),
            ("draw:fill-image-name", name.as_str()),
            ("style:repeat", "stretch"),
            ("presentation:background-visible", "true"),
            ("draw:background-size", "full"),
        ] {
            if let Some(slot) = props.iter_mut().find(|(n, _)| n == k) {
                slot.1 = Some(v.to_string());
            }
        }
        self.set_page_props(slide, &props);
        self.bump();
        true
    }

    fn apply_background_to_all(&mut self, from: i32) {
        let Some(src) = self.page(from).cloned() else { return };
        let props: Vec<(String, String)> = src
            .attr("draw:style-name")
            .and_then(|name| self.style_node(Some(name)))
            .and_then(|st| st.child("style:drawing-page-properties"))
            .map(|p| p.attrs.clone())
            .unwrap_or_default();
        let bg: Vec<(String, Option<String>)> = BG_KEYS
            .iter()
            .map(|k| (k.to_string(), props.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone())))
            .collect();
        for i in 0..self.page_count() as i32 {
            if i != from {
                self.set_page_props(i, &bg);
            }
        }
        self.bump();
    }

    fn theme(&mut self) -> Option<Theme> {
        entry(&self.entries, "styles.xml").and_then(theme::theme_from_odf_xml)
    }

    fn apply_theme(&mut self, theme: &Theme) {
        let slots = theme.colors.slots();
        let dk = hex(slots[0] as i32);
        let lt = hex(slots[1] as i32);
        let theme = theme.clone();
        self.edit_styles(|st| {
            let el = parse_fragment(&theme::odf_theme_xml(&theme));
            // the theme goes into each master page; its colours and fonts also into the master
            // backgrounds and presentation text styles, so every version shows the change
            let master_paths = all_paths(st, "style:master-page");
            let style_paths = all_paths(st, "style:style");
            for mp in &master_paths {
                let master_style = node_at(st, mp).and_then(|m| m.attr("draw:style-name")).map(|s| s.to_string());
                if let Some(m) = node_at_mut(st, mp) {
                    remove_children(m, false, |c| c.name == "loext:theme");
                    m.insert(0, el.clone());
                }
                if let Some(dp_path) = style_paths.iter().find(|p| {
                    node_at(st, p)
                        .map(|s| s.attr("style:name") == master_style.as_deref() && s.attr("style:family") == Some("drawing-page"))
                        .unwrap_or(false)
                }) {
                    if let Some(dp) = node_at_mut(st, dp_path) {
                        if dp.child("style:drawing-page-properties").is_none() {
                            dp.add(Node::new("style:drawing-page-properties", &[]));
                        }
                        let pr = dp.child_mut("style:drawing-page-properties").unwrap();
                        pr.attrs.retain(|(k, _)| !BG_KEYS.contains(&k.as_str()));
                        pr.set_attr("draw:fill", Some("solid"));
                        pr.set_attr("draw:fill-color", Some(&lt));
                    }
                }
            }
            for p in &style_paths {
                let is_presentation = node_at(st, p).map(|s| s.attr("style:family") == Some("presentation")).unwrap_or(false);
                if !is_presentation {
                    continue;
                }
                let name = node_at(st, p).and_then(|s| s.attr("style:name")).unwrap_or("").to_string();
                if let Some(ps) = node_at_mut(st, p) {
                    if ps.child("style:text-properties").is_none() {
                        ps.add(Node::new("style:text-properties", &[]));
                    }
                    let tp = ps.child_mut("style:text-properties").unwrap();
                    tp.set_attr("style:font-name", None);
                    tp.set_attr("fo:color", Some(&dk));
                    let font = if name.to_lowercase().contains("title") { &theme.major_font } else { &theme.minor_font };
                    if !font.trim().is_empty() {
                        tp.set_attr("fo:font-family", Some(font));
                    }
                }
            }
        });
    }

    fn set_slide_size(&mut self, w_pt: f32, h_pt: f32, fit: i32) {
        let (ow, oh) = (self.page_w, self.page_h);
        if w_pt <= 0.0 || h_pt <= 0.0 || ((ow - w_pt).abs() < 0.01 && (oh - h_pt).abs() < 0.01) {
            return;
        }
        let page_props = size::odf_page_props(w_pt, h_pt);
        let fit = match fit {
            1 => Fit::Ensure,
            2 => Fit::Maximize,
            _ => Fit::Stretch,
        };
        self.edit_styles(|st| {
            let masters = all_paths(st, "style:master-page");
            let used: HashSet<String> = masters
                .iter()
                .filter_map(|p| node_at(st, p).and_then(|m| m.attr("style:page-layout-name")).map(|s| s.to_string()))
                .collect();
            for p in all_paths(st, "style:page-layout") {
                let name = node_at(st, &p).and_then(|l| l.attr("style:name")).map(|s| s.to_string());
                if name.map(|n| used.contains(&n)).unwrap_or(false) {
                    if let Some(pl) = node_at_mut(st, &p) {
                        if pl.child("style:page-layout-properties").is_none() {
                            pl.add(Node::new("style:page-layout-properties", &[]));
                        }
                        let pr = pl.child_mut("style:page-layout-properties").unwrap();
                        for (k, v) in &page_props {
                            pr.set_attr(k, Some(v));
                        }
                    }
                }
            }
            for p in &masters {
                if let Some(m) = node_at_mut(st, p) {
                    rescale_children(m, ow, oh, w_pt, h_pt, fit);
                }
            }
        });
        for slot in self.page_slots() {
            let mut p = self.holder_path.clone();
            p.push(slot);
            if let Some(page) = node_at_mut(&mut self.root, &p) {
                rescale_children(page, ow, oh, w_pt, h_pt, fit);
            }
        }
        self.page_w = w_pt;
        self.page_h = h_pt;
        self.bump();
    }

    fn add_media(&mut self, slide: i32, bytes: &[u8], mime: &str, kind: i32, poster: Option<&ImageInput>, name: &str) -> Option<i32> {
        self.page(slide)?;
        if bytes.is_empty() {
            return None;
        }
        let k = kind.clamp(0, 1);
        let mime = mime.trim();
        let mime = if mime.is_empty() { if k == media::AUDIO { "audio/mpeg" } else { "video/mp4" } } else { mime };
        let ext = media::ext_of(mime, name);
        let id = self.next_id();
        let n = self
            .entries
            .iter()
            .filter_map(|(name, _)| {
                let rest = name.strip_prefix("Media/media")?;
                let (num, _) = rest.split_once('.')?;
                num.parse::<i32>().ok()
            })
            .max()
            .unwrap_or(0)
            + 1;
        let path = format!("Media/media{n}.{ext}");
        set_entry(&mut self.entries, &path, bytes.to_vec());
        self.add_manifest(&path, mime);
        let placeholder = ImageInput { bytes: media::placeholder_poster(), ext: "png".into(), w_px: 1, h_px: 1 };
        let poster_img = poster.unwrap_or(&placeholder);
        let poster_path = format!("Pictures/voffice-poster{id}.{}", poster_img.ext);
        set_entry(&mut self.entries, &poster_path, poster_img.bytes.clone());
        self.add_manifest(&poster_path, if poster_img.ext == "png" { "image/png" } else { "image/jpeg" });
        let aspect = match poster {
            Some(p) if p.h_px > 0 => p.w_px as f32 / p.h_px as f32,
            _ if k == media::VIDEO => 16.0 / 9.0,
            _ => 1.0,
        };
        let mut w = self.page_w * if k == media::VIDEO { 0.5 } else { 0.14 };
        let mut h = w / aspect;
        if h > self.page_h * 0.62 {
            h = self.page_h * 0.62;
            w = h * aspect;
        }
        let label = if k == media::AUDIO { "audio" } else { "video" };
        let mut frame = Node::new(
            "draw:frame",
            &[
                ("draw:name", &format!("Voffice {label} {id}")),
                ("draw:layer", "layout"),
                ("svg:width", &cm(w)),
                ("svg:height", &cm(h)),
                ("svg:x", &cm((self.page_w - w) / 2.0)),
                ("svg:y", &cm((self.page_h - h) / 2.0)),
            ],
        );
        frame.add(Node::new(
            "draw:plugin",
            &[
                ("xlink:href", &path),
                ("xlink:type", "simple"),
                ("xlink:show", "embed"),
                ("xlink:actuate", "onLoad"),
                ("draw:mime-type", mime),
            ],
        ));
        frame.add(Node::new(
            "draw:image",
            &[("xlink:href", &poster_path), ("xlink:type", "simple"), ("xlink:show", "embed"), ("xlink:actuate", "onLoad")],
        ));
        if !name.trim().is_empty() {
            frame.add(text_el("svg:desc", &[], name));
        }
        if let Some(page) = self.page_mut(slide) {
            page.add(frame);
        }
        self.bump();
        Some(id)
    }

    fn media_of(&mut self, slide: i32, id: i32) -> Option<SMedia> {
        let (_, n) = self.node_at_id(slide, id)?;
        let n = n.clone();
        self.media_of_node(&n)
    }

    fn connect_shapes(&mut self, slide: i32, start_id: i32, end_id: i32, start_side: i32, end_side: i32, color: i32, kind: &str) -> Option<i32> {
        self.page(slide)?;
        if start_id == end_id {
            return None;
        }
        let (si, _) = self.node_at_id(slide, start_id)?;
        let (ei, _) = self.node_at_id(slide, end_id)?;
        let start_xml = self.ensure_xml_id(slide, si, start_id);
        let end_xml = self.ensure_xml_id(slide, ei, end_id);
        let id = self.next_id();
        let st = self.fresh_style("VofCn");
        self.add_style(&format!(
            "<style:style style:name=\"{st}\" style:family=\"graphic\"><style:graphic-properties draw:fill=\"none\" draw:stroke=\"solid\" svg:stroke-color=\"{}\" svg:stroke-width=\"{}\"/></style:style>",
            hex(color),
            cm(2.0)
        ));
        let conn = Node::new(
            "draw:connector",
            &[
                ("draw:name", &format!("Voffice connector {id}")),
                ("draw:style-name", &st),
                ("draw:layer", "layout"),
                ("draw:type", if kind.starts_with("straight") { "line" } else { "standard" }),
                ("draw:start-shape", &start_xml),
                ("draw:start-glue-point", &connectors::site_of(start_side).to_string()),
                ("draw:end-shape", &end_xml),
                ("draw:end-glue-point", &connectors::site_of(end_side).to_string()),
                ("svg:x1", &cm(self.page_w * 0.35)),
                ("svg:y1", &cm(self.page_h * 0.4)),
                ("svg:x2", &cm(self.page_w * 0.65)),
                ("svg:y2", &cm(self.page_h * 0.6)),
            ],
        );
        let index = match self.page_mut(slide) {
            Some(page) => {
                page.add(conn);
                page.children.len() - 1
            }
            None => return None,
        };
        self.reroute_connector(slide, index);
        self.bump();
        Some(id)
    }

    fn connector_of(&mut self, slide: i32, id: i32) -> Option<SConnector> {
        let page = self.page(slide)?.clone();
        let (_, n) = self.node_at_id(slide, id)?;
        Self::connector_of_node(&page, n)
    }

    fn set_connector_ends(&mut self, slide: i32, id: i32, start_id: Option<i32>, start_side: i32, end_id: Option<i32>, end_side: i32) -> bool {
        let Some(page) = self.page(slide).cloned() else { return false };
        let Some(i) = Self::index_of(&page, id) else { return false };
        if page.children[i].name != "draw:connector" {
            return false;
        }
        let start_xml = match start_id {
            None => None,
            Some(start_id) => {
                let Some((si, _)) = self.node_at_id(slide, start_id) else { return false };
                Some(self.ensure_xml_id(slide, si, start_id))
            }
        };
        let end_xml = match end_id {
            None => None,
            Some(end_id) => {
                let Some((ei, _)) = self.node_at_id(slide, end_id) else { return false };
                Some(self.ensure_xml_id(slide, ei, end_id))
            }
        };
        if let Some(page) = self.page_mut(slide) {
            let n = &mut page.children[i];
            n.set_attr("draw:start-shape", start_xml.as_deref());
            n.set_attr("draw:start-glue-point", start_xml.as_ref().map(|_| connectors::site_of(start_side).to_string()).as_deref());
            n.set_attr("draw:end-shape", end_xml.as_deref());
            n.set_attr("draw:end-glue-point", end_xml.as_ref().map(|_| connectors::site_of(end_side).to_string()).as_deref());
        }
        self.reroute_connector(slide, i);
        self.bump();
        true
    }

    fn alt_text_of(&mut self, slide: i32, id: i32) -> Option<String> {
        self.node_at_id(slide, id).and_then(|(_, n)| alt_of(n))
    }

    fn set_alt_text(&mut self, slide: i32, id: i32, text: Option<&str>) {
        let Some(page) = self.page(slide).cloned() else { return };
        let Some(i) = Self::index_of(&page, id) else { return };
        let t = text.map(|t| t.trim()).filter(|t| !t.is_empty()).map(|t| t.to_string());
        if t.is_some() {
            declare_ns(&mut self.root, &[("xmlns:svg", "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0")]);
        }
        if let Some(page) = self.page_mut(slide) {
            let n = &mut page.children[i];
            remove_children(n, false, |c| c.name == "svg:desc" || c.name == "svg:title");
            if let Some(t) = t {
                n.add(text_el("svg:desc", &[], &t));
            }
        }
        self.bump();
    }

    fn crop_of(&mut self, slide: i32, id: i32) -> Option<SCrop> {
        let (_, n) = self.node_at_id(slide, id)?;
        if n.child("draw:image").is_none() {
            return None;
        }
        let n = n.clone();
        self.crop_of_node(&n)
    }

    fn set_crop(&mut self, slide: i32, id: i32, crop: Option<SCrop>) -> bool {
        let Some((_, n)) = self.node_at_id(slide, id) else { return false };
        if n.child("draw:image").is_none() {
            return false;
        }
        let (Some(fw), Some(fh)) = (pt(n.attr("svg:width")), pt(n.attr("svg:height"))) else { return false };
        match crop {
            None => {
                self.set_graphic(slide, id, &[("fo:clip".into(), None)]);
                true
            }
            Some(crop) if crop.is_empty() => {
                self.set_graphic(slide, id, &[("fo:clip".into(), None)]);
                true
            }
            Some(crop) => {
                let l = crop.left.clamp(0.0, 0.9);
                let r = crop.right.clamp(0.0, 0.9);
                let t = crop.top.clamp(0.0, 0.9);
                let b = crop.bottom.clamp(0.0, 0.9);
                let orig_w = fw / (1.0 - l - r).max(0.05);
                let orig_h = fh / (1.0 - t - b).max(0.05);
                // fo:clip rect(top right bottom left), as lengths of the whole picture cut away.
                let clip = format!("rect({} {} {} {})", cm(t * orig_h), cm(r * orig_w), cm(b * orig_h), cm(l * orig_w));
                self.set_graphic(slide, id, &[("fo:clip".into(), Some(clip))]);
                true
            }
        }
    }

    fn replace_picture(&mut self, slide: i32, id: i32, img: &ImageInput) -> bool {
        let Some(page) = self.page(slide).cloned() else { return false };
        let Some(i) = Self::index_of(&page, id) else { return false };
        let n = &page.children[i];
        if n.name != "draw:frame" || n.child("draw:image").is_none() {
            return false;
        }
        let path = format!("Pictures/voffice-repl{}.{}", self.next_id(), img.ext);
        set_entry(&mut self.entries, &path, img.bytes.clone());
        self.add_manifest(&path, if img.ext == "png" { "image/png" } else { "image/jpeg" });
        if let Some(page) = self.page_mut(slide) {
            let frame = &mut page.children[i];
            match frame.children.iter_mut().find(|c| c.name == "draw:image") {
                Some(image) => image.set_attr("xlink:href", Some(&path)),
                None => frame.add(Node::new(
                    "draw:image",
                    &[("xlink:href", &path), ("xlink:type", "simple"), ("xlink:show", "embed"), ("xlink:actuate", "onLoad")],
                )),
            }
        }
        self.bump();
        true
    }

    fn chart_of(&mut self, slide: i32, id: i32) -> Option<SChart> {
        let (_, n) = self.node_at_id(slide, id)?;
        let dir = self.chart_dir_of(n)?;
        Reader::new(&self.entries, &self.root).chart(&dir)
    }

    fn update_chart(&mut self, slide: i32, id: i32, categories: &[String], series: &[(String, Vec<f64>)], title: &str) -> bool {
        let Some((_, n)) = self.node_at_id(slide, id) else { return false };
        let Some(dir) = self.chart_dir_of(n) else { return false };
        let cats: Vec<String> = categories.iter().map(|c| c.trim().to_string()).take(200).collect();
        let sers: Vec<(String, Vec<f64>)> = series
            .iter()
            .take(20)
            .map(|(name, values)| {
                let name = name.trim();
                (if name.is_empty() { "Series".to_string() } else { name.to_string() }, values.clone())
            })
            .collect();
        if cats.is_empty() || sers.is_empty() || sers.iter().all(|(_, v)| v.is_empty()) {
            return false;
        }
        let Some(bytes) = entry(&self.entries, &format!("{dir}/content.xml")).map(|b| b.to_vec()) else { return false };
        let Ok(mut doc) = parse_xml(&bytes) else { return false };
        let Some(chart_path) = find_path(&doc, "chart:chart") else { return false };
        let kind = self.chart_of(slide, id).map(|c| c.kind).unwrap_or(0);
        let _ = kind;
        // The internal table is replaced whole; the chart's own styles and axes stay.
        if let Some(chart) = node_at_mut(&mut doc, &chart_path) {
            let new_table = parse_fragment(&chart_table_xml(&cats, &sers));
            match chart.children.iter().position(|c| c.name == "table:table") {
                Some(at) => chart.children[at] = new_table,
                None => chart.add(new_table),
            }
            if let Some(plot) = chart.child_mut("chart:plot-area") {
                let fresh: Vec<Node> = parse_fragment(&format!("<chart:plot-area>{}</chart:plot-area>", chart_series_xml(&cats, &sers)))
                    .kids("chart:series")
                    .cloned()
                    .collect();
                let at = plot.children.iter().position(|c| c.name == "chart:series").unwrap_or(0);
                remove_children(plot, false, |c| c.name == "chart:series");
                insert_children(plot, at, fresh);
                for c in plot.all("chart:categories") {
                    let _ = c;
                }
                fn fix_cats(n: &mut Node, range: &str) {
                    if n.name == "chart:categories" {
                        n.set_attr("chart:cell-range-address", Some(range));
                    }
                    for c in &mut n.children {
                        fix_cats(c, range);
                    }
                }
                fix_cats(plot, &format!("local-table.$A$2:local-table.$A${}", cats.len() + 1));
            }
            remove_children(chart, false, |c| c.name == "chart:title");
            let t = title.trim();
            if !t.is_empty() {
                chart.insert(0, parse_fragment(&format!("<chart:title><text:p>{}</text:p></chart:title>", esc(t))));
            }
        }
        if let Some(styles_path) = find_path(&doc, "office:automatic-styles") {
            if let Some(styles) = node_at_mut(&mut doc, &styles_path) {
                for i in 0..sers.len() {
                    if !styles.children.iter().any(|c| c.attr("style:name") == Some(&format!("chSer{i}"))) {
                        styles.add(parse_fragment(&format!(
                            "<style:style style:name=\"chSer{i}\" style:family=\"chart\"><style:graphic-properties draw:fill=\"solid\" \
                             draw:fill-color=\"#{}\" draw:stroke=\"solid\" svg:stroke-color=\"#{}\"/></style:style>",
                            CHART_PALETTE[i % CHART_PALETTE.len()],
                            CHART_PALETTE[i % CHART_PALETTE.len()]
                        )));
                    }
                }
            }
        }
        let xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}", mixed_xml(&doc));
        set_entry(&mut self.entries, &format!("{dir}/content.xml"), xml.into_bytes());
        self.bump();
        true
    }

    fn change_layout(&mut self, slide: i32, layout_id: i32) -> bool {
        let Some(page) = self.page(slide).cloned() else { return false };
        if !layout::ALL.contains(&u32::try_from(layout_id).unwrap_or(u32::MAX)) {
            return false;
        }
        if layout_id == layout::BLANK as i32 {
            self.bump();
            return true;
        }
        let is_text = |n: &Node| {
            (n.name == "draw:frame" && n.child("draw:text-box").is_some())
                || (n.name == "draw:custom-shape" && !n.all("text:p").is_empty())
        };
        let texts: Vec<usize> = page.children.iter().enumerate().filter(|(_, n)| is_text(n)).map(|(i, _)| i).collect();
        let cls = |i: usize| page.children[i].attr("presentation:class");
        let title = texts.iter().copied().find(|&i| cls(i) == Some("title")).or_else(|| texts.first().copied());
        let subtitle = texts.iter().copied().find(|&i| Some(i) != title && cls(i) == Some("subtitle"));
        let mut body: Vec<usize> = texts.iter().copied().filter(|&i| Some(i) != title && Some(i) != subtitle).collect();
        let boxes = layout::boxes(layout_id as u32);
        let mut placed: Vec<(usize, LayoutBox)> = Vec::new();
        for which in 0..=6u32 {
            let Some(box_) = boxes.iter().find(|b| b.role as u32 == which).copied() else { continue };
            let node_idx: Option<usize> = match which {
                0 => title,
                1 => subtitle.or_else(|| if body.is_empty() { None } else { Some(body.remove(0)) }),
                6 => page
                    .children
                    .iter()
                    .position(|n| n.name == "draw:frame" && n.child("draw:image").is_some() && n.child("draw:plugin").is_none()),
                _ => {
                    if body.is_empty() { None } else { Some(body.remove(0)) }
                }
            };
            match node_idx {
                Some(i) => placed.push((i, box_)),
                None => {
                    let id = self.next_id();
                    let lines = vec![if which == 6 { "Picture".to_string() } else { String::new() }];
                    let xml = self.text_frame_xml(id, box_.x, box_.y, box_.w, box_.h, &lines, box_.size_pt, box_.bold, box_.center, box_.bullet);
                    let idx = match self.page_mut(slide) {
                        Some(page) => {
                            page.add(parse_fragment(&xml));
                            page.children.len() - 1
                        }
                        None => return false,
                    };
                    placed.push((idx, box_));
                }
            }
        }
        let (pw, ph) = (self.page_w, self.page_h);
        if let Some(page) = self.page_mut(slide) {
            for (i, box_) in &placed {
                if let Some(n) = page.children.get_mut(*i) {
                    n.set_attr("svg:x", Some(&cm(box_.x * pw)));
                    n.set_attr("svg:y", Some(&cm(box_.y * ph)));
                    n.set_attr("svg:width", Some(&cm(box_.w * pw)));
                    n.set_attr("svg:height", Some(&cm(box_.h * ph)));
                }
            }
        }
        // The moved text takes the layout's sizes (its words are untouched).
        let by_index: HashMap<usize, LayoutBox> = placed.into_iter().collect();
        let deck = self.deck();
        if let Some(slide_m) = deck.slides.get(slide as usize) {
            for sh in &slide_m.shapes {
                let Some(box_) = sh.key.and_then(|k| by_index.get(&(k as usize))) else { continue };
                if box_.role == Role::Picture {
                    continue;
                }
                for line in &sh.lines {
                    if let Some(ref_id) = line.ref_id {
                        self.format_line(ref_id, &LineFmt { bold: Some(box_.bold), size_pt: Some(box_.size_pt), ..Default::default() });
                    }
                }
            }
        }
        self.bump();
        true
    }

    fn merge_table_cells(&mut self, slide: i32, id: i32, r1: i32, c1: i32, r2: i32, c2: i32) -> bool {
        let Some((frame_idx, t)) = self.table_of(slide, id) else { return false };
        if t.children.iter().any(|c| c.name == "table:table-header-rows" || c.name == "table:table-rows") {
            return false;
        }
        let grid = table_grid(&t);
        let (ra, rb) = (r1.min(r2), r1.max(r2));
        let (ca, cb) = (c1.min(c2), c1.max(c2));
        if ra < 0 || ca < 0 || rb as usize >= grid.len() || (ra == rb && ca == cb) || grid.iter().any(|row| cb as usize >= row.len()) {
            return false;
        }
        for r in ra..=rb {
            for c in ca..=cb {
                let cell = &grid[r as usize][c as usize];
                if cell.name == "table:covered-table-cell" {
                    return false;
                }
                let spanned = cell.attr("table:number-columns-spanned").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1) > 1
                    || cell.attr("table:number-rows-spanned").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1) > 1;
                if spanned && !(r == ra && c == ca) {
                    return false;
                }
            }
        }
        let mut table = t;
        let row_idx: Vec<usize> = table.children.iter().enumerate().filter(|(_, n)| n.name == "table:table-row").map(|(i, _)| i).collect();
        let cell_pos = |table: &Node, r: i32, c: i32| -> Option<usize> {
            table.children[row_idx[r as usize]]
                .children
                .iter()
                .enumerate()
                .filter(|(_, n)| n.name == "table:table-cell" || n.name == "table:covered-table-cell")
                .map(|(i, _)| i)
                .nth(c as usize)
        };
        let mut extra: Vec<String> = Vec::new();
        for r in ra..=rb {
            for c in ca..=cb {
                if r == ra && c == ca {
                    continue;
                }
                let Some(at) = cell_pos(&table, r, c) else { continue };
                let cell = &mut table.children[row_idx[r as usize]].children[at];
                let text = cell_text(cell);
                if !text.trim().is_empty() {
                    extra.push(text);
                }
                set_cell_text(cell, "");
                cell.name = "table:covered-table-cell".into();
            }
        }
        if let Some(at) = cell_pos(&table, ra, ca) {
            let anchor = &mut table.children[row_idx[ra as usize]].children[at];
            anchor.set_attr(
                "table:number-columns-spanned",
                if cb > ca { Some((cb - ca + 1).to_string()) } else { None }.as_deref(),
            );
            anchor.set_attr(
                "table:number-rows-spanned",
                if rb > ra { Some((rb - ra + 1).to_string()) } else { None }.as_deref(),
            );
            if !extra.is_empty() {
                let mut parts = vec![cell_text(anchor)];
                parts.extend(extra);
                let joined = parts.iter().filter(|p| !p.trim().is_empty()).cloned().collect::<Vec<_>>().join("\n");
                set_cell_text(anchor, &joined);
            }
        }
        self.replace_table(slide, frame_idx, table);
        self.bump();
        true
    }

    fn split_table_cell(&mut self, slide: i32, id: i32, row: i32, col: i32) -> bool {
        let Some((frame_idx, t)) = self.table_of(slide, id) else { return false };
        let grid = table_grid(&t);
        for r in 0..grid.len() {
            for c in 0..grid[r].len() {
                let cell = &grid[r][c];
                let gs = cell.attr("table:number-columns-spanned").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1);
                let rs = cell.attr("table:number-rows-spanned").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1);
                if (gs > 1 || rs > 1) && row >= r as i32 && row < r as i32 + rs && col >= c as i32 && col < c as i32 + gs {
                    let mut table = t.clone();
                    let row_idx: Vec<usize> =
                        table.children.iter().enumerate().filter(|(_, n)| n.name == "table:table-row").map(|(i, _)| i).collect();
                    let cell_pos = |table: &Node, rr: usize, cc: usize| -> Option<usize> {
                        table.children[row_idx[rr]]
                            .children
                            .iter()
                            .enumerate()
                            .filter(|(_, n)| n.name == "table:table-cell" || n.name == "table:covered-table-cell")
                            .map(|(i, _)| i)
                            .nth(cc)
                    };
                    if let Some(at) = cell_pos(&table, r, c) {
                        let cell = &mut table.children[row_idx[r]].children[at];
                        cell.set_attr("table:number-columns-spanned", None);
                        cell.set_attr("table:number-rows-spanned", None);
                    }
                    for rr in r..(r + rs as usize).min(grid.len()) {
                        for cc in c..(c + gs as usize).min(grid[rr].len()) {
                            if grid[rr][cc].name == "table:covered-table-cell" {
                                if let Some(at) = cell_pos(&table, rr, cc) {
                                    table.children[row_idx[rr]].children[at].name = "table:table-cell".into();
                                }
                            }
                        }
                    }
                    self.replace_table(slide, frame_idx, table);
                    self.bump();
                    return true;
                }
            }
        }
        false
    }

    fn table_style_of(&mut self, slide: i32, id: i32) -> Option<String> {
        let (_, t) = self.table_of(slide, id)?;
        let name = t.attr("table:style-name")?.to_string();
        let bare = name.strip_prefix("VofTableStyle-").unwrap_or(&name);
        if ["blue", "orange", "green", "grey", "none"].contains(&bare) {
            Some(bare.to_string())
        } else {
            Some(name)
        }
    }

    fn set_table_style(&mut self, slide: i32, id: i32, style_name: &str) -> bool {
        let Some((frame_idx, t)) = self.table_of(slide, id) else { return false };
        let colors: [&str; 3] = match style_name.to_lowercase().as_str() {
            "blue" => ["4f7cac", "e3eaf3", "f2f5f9"],
            "orange" => ["ed7d31", "fbe5d6", "fdf2e9"],
            "green" => ["70ad47", "e2efda", "f2f7ed"],
            "grey" => ["595959", "d9d9d9", "f2f2f2"],
            "none" => ["ffffff", "ffffff", "ffffff"],
            _ => return false,
        };
        let head = self.cell_style(colors[0]);
        let band1 = self.cell_style(colors[1]);
        let band2 = self.cell_style(colors[2]);
        let mut table = t;
        let row_idx: Vec<usize> = table.children.iter().enumerate().filter(|(_, n)| n.name == "table:table-row").map(|(i, _)| i).collect();
        for (r, &ri) in row_idx.iter().enumerate() {
            let st = if r == 0 { &head } else if r % 2 == 1 { &band1 } else { &band2 };
            let row = &mut table.children[ri];
            row.set_attr("table:default-cell-style-name", Some(st));
            for cell in row.children.iter_mut().filter(|c| c.name == "table:table-cell" || c.name == "table:covered-table-cell") {
                cell.set_attr("table:style-name", Some(st));
            }
        }
        if style_name == "none" {
            table.set_attr("table:style-name", None);
        } else {
            let marker = format!("VofTableStyle-{}", style_name.to_lowercase());
            let present = self
                .styles_path()
                .and_then(|p| node_at(&self.root, &p))
                .map(|s| s.children.iter().any(|c| c.attr("style:name") == Some(marker.as_str())))
                .unwrap_or(false);
            if !present {
                self.add_style(&format!("<style:style style:name=\"{marker}\" style:family=\"table\"/>"));
            }
            table.set_attr("table:style-name", Some(&marker));
        }
        self.replace_table(slide, frame_idx, table);
        self.bump();
        true
    }
}

impl OdpDoc {
    fn replace_table(&mut self, slide: i32, frame_idx: usize, table: Node) {
        if let Some(page) = self.page_mut(slide) {
            if let Some(frame) = page.children.get_mut(frame_idx) {
                if let Some(slot) = frame.children.iter_mut().find(|c| c.name == "table:table") {
                    *slot = table;
                }
            }
        }
    }
}

fn is_number_box(n: &Node) -> bool {
    n.name == "draw:frame" && n.attr("draw:name").map(|name| name.starts_with("Voffice slide number")).unwrap_or(false)
}

/// Rescales a node's children when the slide size changes (notes pages keep their size).
fn rescale_children(parent: &mut Node, ow: f32, oh: f32, w_pt: f32, h_pt: f32, fit: Fit) {
    for n in &mut parent.children {
        if n.name == "presentation:notes" {
            continue;
        }
        let (x, y, w, h) = (pt(n.attr("svg:x")), pt(n.attr("svg:y")), pt(n.attr("svg:width")), pt(n.attr("svg:height")));
        if let (Some(x), Some(y), Some(w), Some(h)) = (x, y, w, h) {
            let r = size::rescale(Rect::new(x / ow, y / oh, w / ow, h / oh), (ow, oh), (w_pt, h_pt), fit);
            n.set_attr("svg:x", Some(&cm(r.x * w_pt)));
            n.set_attr("svg:y", Some(&cm(r.y * h_pt)));
            n.set_attr("svg:width", Some(&cm(r.w * w_pt)));
            n.set_attr("svg:height", Some(&cm(r.h * h_pt)));
        } else if n.name == "draw:g" {
            rescale_children(n, ow, oh, w_pt, h_pt, fit);
        } else if n.name == "draw:line" {
            for k in ["1", "2"] {
                let (Some(px), Some(py)) = (pt(n.attr(&format!("svg:x{k}"))), pt(n.attr(&format!("svg:y{k}")))) else { continue };
                let r = size::rescale(Rect::new(px / ow, py / oh, 0.0, 0.0), (ow, oh), (w_pt, h_pt), fit);
                n.set_attr(&format!("svg:x{k}"), Some(&cm(r.x * w_pt)));
                n.set_attr(&format!("svg:y{k}"), Some(&cm(r.y * h_pt)));
            }
        }
    }
}

// ------------------------------------------------------------------ writing from scratch (Odp.write)

const ODP_NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
    xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
    xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
    xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
    xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:presentation=\"urn:oasis:names:tc:opendocument:xmlns:presentation:1.0\" \
    xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\" office:version=\"1.3\"";

fn picture_type(bytes: &[u8]) -> &'static str {
    if bytes.len() > 3 && bytes[0] == 0x89 && bytes[1] == b'P' {
        "png"
    } else if bytes.len() > 2 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        "jpeg"
    } else if bytes.len() > 3 && bytes[0] == b'G' && bytes[1] == b'I' {
        "gif"
    } else if bytes.len() > 2 && &bytes[..2] == b"BM" {
        "bmp"
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        "png"
    }
}

/// Writes a deck as a new .odp package from scratch: text boxes and shapes with their fills and outlines,
/// pictures, tables, charts, embedded media, connectors, speaker notes, slide backgrounds and hidden slides.
/// The package is a plain OpenDocument presentation Impress opens, and [`OdpDoc`] reopens it for editing.
pub fn write_deck(deck: &Deck) -> Vec<u8> {
    let w_pt = deck.w_pt.max(72.0);
    let h_pt = deck.h_pt.max(72.0);
    let mut files: Entries = Vec::new();
    let mut manifest: Vec<(String, String)> = vec![("/".into(), "application/vnd.oasis.opendocument.presentation".into())];
    let mut styles: Vec<String> = Vec::new();
    let mut style_cache: HashMap<String, String> = HashMap::new();
    let mut style_seq = 0usize;
    macro_rules! style {
        ($key:expr, $xml:expr) => {{
            let key: String = $key;
            if let Some(name) = style_cache.get(&key) {
                name.clone()
            } else {
                style_seq += 1;
                let name = format!("VofW{style_seq}");
                styles.push(($xml)(&name));
                style_cache.insert(key, name.clone());
                name
            }
        }};
    }
    let mut pic_seq = 0usize;
    let mut media_seq = 0usize;
    let mut chart_seq = 0usize;
    let mut pages = String::new();
    for (si, slide) in deck.slides.iter().enumerate() {
        let page_style = style!(format!("page|{:?}|{}", slide.bg, slide.hidden), |name: &str| format!(
            "<style:style style:name=\"{name}\" style:family=\"drawing-page\"><style:drawing-page-properties {}{}/></style:style>",
            slide
                .bg
                .map(|bg| format!("draw:fill=\"solid\" draw:fill-color=\"{}\" presentation:background-visible=\"true\" draw:background-size=\"full\" ", hex(bg)))
                .unwrap_or_default(),
            if slide.hidden { "presentation:visibility=\"hidden\" " } else { "" }
        ));
        pages.push_str(&format!("<draw:page draw:name=\"page{}\" draw:style-name=\"{page_style}\" draw:master-page-name=\"Default\">", si + 1));
        let key_to_index: HashMap<i32, usize> = slide.shapes.iter().enumerate().filter_map(|(i, sh)| sh.key.map(|k| (k, i))).collect();
        for (i, sh) in slide.shapes.iter().enumerate() {
            let (x, y, w, h) = (cm(sh.x * w_pt), cm(sh.y * h_pt), cm(sh.w * w_pt), cm(sh.h * h_pt));
            let id_attrs = format!("xml:id=\"shape{}\" draw:id=\"shape{}\" draw:name=\"Shape {}\" draw:layer=\"layout\"", i + 1, i + 1, i + 1);
            let box_ = format!("svg:width=\"{w}\" svg:height=\"{h}\" svg:x=\"{x}\" svg:y=\"{y}\"");
            let alt = sh
                .alt_text
                .as_deref()
                .filter(|t| !t.trim().is_empty())
                .map(|t| format!("<svg:desc>{}</svg:desc>", esc(t)))
                .unwrap_or_default();
            // style helpers, as closures over the caches
            macro_rules! text_style {
                ($l:expr) => {{
                    let l = $l;
                    style!(
                        format!("t|{}|{}|{}|{:?}|{:?}|{}", l.size_pt, l.bold, l.italic, l.color, l.font, l.underline),
                        |name: &str| format!(
                            "<style:style style:name=\"{name}\" style:family=\"text\"><style:text-properties fo:font-size=\"{}pt\"{}{}{}{}{}/></style:style>",
                            l.size_pt,
                            if l.bold { " fo:font-weight=\"bold\"" } else { "" },
                            if l.italic { " fo:font-style=\"italic\"" } else { "" },
                            l.color.map(|c| format!(" fo:color=\"{}\"", hex(c))).unwrap_or_default(),
                            l.font.as_ref().map(|f| format!(" fo:font-family=\"{}\"", esc(f))).unwrap_or_default(),
                            if l.underline { " style:text-underline-style=\"solid\"" } else { "" }
                        )
                    )
                }};
            }
            macro_rules! graphic_style {
                () => {{
                    let crop = sh.crop.filter(|c| !c.is_empty());
                    let clip = crop
                        .map(|c| {
                            let (fw, fh) = (sh.w * w_pt, sh.h * h_pt);
                            let ow = fw / (1.0 - c.left - c.right).max(0.05);
                            let oh = fh / (1.0 - c.top - c.bottom).max(0.05);
                            format!(" fo:clip=\"rect({} {} {} {})\"", cm(c.top * oh), cm(c.right * ow), cm(c.bottom * oh), cm(c.left * ow))
                        })
                        .unwrap_or_default();
                    style!(format!("g|{:?}|{:?}|{}|{}|{clip}", sh.fill, sh.line, sh.line_w, sh.anchor), |name: &str| format!(
                        "<style:style style:name=\"{name}\" style:family=\"graphic\"><style:graphic-properties {}{}draw:textarea-vertical-align=\"{}\"{clip}/></style:style>",
                        sh.fill.map(|f| format!("draw:fill=\"solid\" draw:fill-color=\"{}\" ", hex(f))).unwrap_or_else(|| "draw:fill=\"none\" ".into()),
                        sh.line
                            .map(|l| format!(
                                "draw:stroke=\"solid\" svg:stroke-color=\"{}\" svg:stroke-width=\"{}\" ",
                                hex(l),
                                cm(if sh.line_w > 0.0 { sh.line_w } else { 1.0 })
                            ))
                            .unwrap_or_else(|| "draw:stroke=\"none\" ".into()),
                        match sh.anchor { 1 => "middle", 2 => "bottom", _ => "top" }
                    ))
                }};
            }
            macro_rules! paras {
                () => {{
                    let empty = vec![SLine::new("", 18.0)];
                    let lines = if sh.lines.is_empty() { &empty } else { &sh.lines };
                    lines
                        .iter()
                        .map(|l| {
                            let align = if l.align >= 0 { l.align } else if sh.center { 1 } else { 0 };
                            let ps = style!(format!("p|{align}"), |name: &str| format!(
                                "<style:style style:name=\"{name}\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"{}\"/></style:style>",
                                match align { 1 => "center", 2 => "end", _ => "start" }
                            ));
                            let ts = text_style!(l);
                            format!("<text:p text:style-name=\"{ps}\"><text:span text:style-name=\"{ts}\">{}</text:span></text:p>", esc(l.words()))
                        })
                        .collect::<String>()
                }};
            }
            macro_rules! picture_file {
                ($pic:expr) => {{
                    let pic = $pic;
                    let ext = match picture_type(&pic.bytes) {
                        "jpeg" => "jpg",
                        "gif" => "gif",
                        "bmp" => "bmp",
                        "webp" => "webp",
                        _ => "png",
                    };
                    pic_seq += 1;
                    let path = format!("Pictures/voffice{pic_seq}.{ext}");
                    set_entry(&mut files, &path, pic.bytes.clone());
                    manifest.push((path.clone(), format!("image/{}", if ext == "jpg" { "jpeg" } else { ext })));
                    path
                }};
            }
            if let Some(media) = &sh.media {
                let ext = media::ext_of(&media.mime, &media.name);
                media_seq += 1;
                let path = format!("Media/media{media_seq}.{ext}");
                set_entry(&mut files, &path, media.bytes.clone());
                manifest.push((path.clone(), media.mime.clone()));
                pages.push_str(&format!(
                    "<draw:frame {id_attrs} {box_}><draw:plugin xlink:href=\"{path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"{}\"/>",
                    esc(&media.mime)
                ));
                if let Some(poster) = media.poster.as_ref().or(sh.image.as_ref()) {
                    let poster_path = picture_file!(poster);
                    pages.push_str(&format!(
                        "<draw:image xlink:href=\"{poster_path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>"
                    ));
                }
                pages.push_str(&alt);
                pages.push_str("</draw:frame>");
            } else if let Some(chart) = &sh.chart {
                chart_seq += 1;
                let dir = format!("Object {chart_seq}");
                let content = chart_content_xml(chart.kind, &chart.categories, &chart.series, &chart.title);
                set_entry(&mut files, &format!("{dir}/content.xml"), content.into_bytes());
                set_entry(
                    &mut files,
                    &format!("{dir}/styles.xml"),
                    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-styles {ODP_NS}><office:styles/></office:document-styles>").into_bytes(),
                );
                set_entry(
                    &mut files,
                    &format!("{dir}/meta.xml"),
                    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-meta {ODP_NS}><office:meta/></office:document-meta>").into_bytes(),
                );
                manifest.push((format!("{dir}/"), "application/vnd.oasis.opendocument.chart".into()));
                manifest.push((format!("{dir}/content.xml"), "text/xml".into()));
                manifest.push((format!("{dir}/styles.xml"), "text/xml".into()));
                manifest.push((format!("{dir}/meta.xml"), "text/xml".into()));
                pages.push_str(&format!(
                    "<draw:frame {id_attrs} {box_}><draw:object xlink:href=\"./{dir}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>"
                ));
                pages.push_str(&alt);
                pages.push_str("</draw:frame>");
            } else if let Some(rows) = &sh.table {
                let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
                let col_style = style!(format!("col|{}|{cols}", sh.w), |name: &str| format!(
                    "<style:style style:name=\"{name}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{}\" style:use-optimal-column-width=\"false\"/></style:style>",
                    cm(sh.w * w_pt / cols.max(1) as f32)
                ));
                let row_style = style!(format!("row|{}|{}", sh.h, rows.len()), |name: &str| format!(
                    "<style:style style:name=\"{name}\" style:family=\"table-row\"><style:table-row-properties style:row-height=\"{}\" style:use-optimal-row-height=\"false\"/></style:style>",
                    cm(sh.h * h_pt / rows.len().max(1) as f32)
                ));
                pages.push_str(&format!("<draw:frame {id_attrs} {box_}><table:table>"));
                for _ in 0..cols {
                    pages.push_str(&format!("<table:table-column table:style-name=\"{col_style}\"/>"));
                }
                for (r, row) in rows.iter().enumerate() {
                    pages.push_str(&format!("<table:table-row table:style-name=\"{row_style}\">"));
                    for (c, text) in row.iter().enumerate() {
                        let fill = sh
                            .table_fill
                            .as_ref()
                            .and_then(|f| f.get(r))
                            .and_then(|row| row.get(c).copied().flatten())
                            .unwrap_or(if r == 0 {
                                0xFF4F_7CAC_u32 as i32
                            } else if r % 2 == 1 {
                                0xFFE3_EAF3_u32 as i32
                            } else {
                                0xFFF2_F5F9_u32 as i32
                            });
                        let cell_style = style!(format!("cell|{fill}"), |name: &str| format!(
                            "<style:style style:name=\"{name}\" style:family=\"table-cell\"><style:graphic-properties draw:fill=\"solid\" draw:fill-color=\"{}\" draw:textarea-vertical-align=\"middle\" fo:padding-left=\"0.254cm\" fo:padding-right=\"0.254cm\"/><style:paragraph-properties fo:border=\"0.48pt solid #ffffff\"/></style:style>",
                            hex(fill)
                        ));
                        let line = SLine {
                            text: text.clone(),
                            size_pt: 16.0,
                            bold: r == 0,
                            color: Some(if r == 0 && sh.table_fill.is_none() { -1 } else { 0xFF1F_1F1F_u32 as i32 }),
                            ..Default::default()
                        };
                        let ts = text_style!(&line);
                        pages.push_str(&format!("<table:table-cell table:style-name=\"{cell_style}\">"));
                        for part in text.split('\n') {
                            pages.push_str(&format!("<text:p><text:span text:style-name=\"{ts}\">{}</text:span></text:p>", esc(part)));
                        }
                        pages.push_str("</table:table-cell>");
                    }
                    pages.push_str("</table:table-row>");
                }
                pages.push_str("</table:table>");
                pages.push_str(&alt);
                pages.push_str("</draw:frame>");
            } else if sh.connector.is_some() || sh.geom == "line" || sh.geom == "lineInv" || sh.geom.contains("Connector") {
                let conn = sh.connector;
                let anchor_of = |id: Option<i32>, side: i32| -> Option<(f32, f32)> {
                    let idx = key_to_index.get(&id?)?;
                    let t = &slide.shapes[*idx];
                    Some(connectors::anchor([t.x, t.y, t.w, t.h], side))
                };
                let a = anchor_of(conn.and_then(|c| c.start_id), conn.map(|c| c.start_side).unwrap_or(1)).unwrap_or((sh.x, sh.y + sh.h / 2.0));
                let b = anchor_of(conn.and_then(|c| c.end_id), conn.map(|c| c.end_side).unwrap_or(3)).unwrap_or((sh.x + sh.w, sh.y + sh.h / 2.0));
                let start_ref = conn
                    .and_then(|c| c.start_id)
                    .and_then(|id| key_to_index.get(&id))
                    .map(|idx| format!(" draw:start-shape=\"shape{}\" draw:start-glue-point=\"{}\"", idx + 1, connectors::site_of(conn.unwrap().start_side)))
                    .unwrap_or_default();
                let end_ref = conn
                    .and_then(|c| c.end_id)
                    .and_then(|id| key_to_index.get(&id))
                    .map(|idx| format!(" draw:end-shape=\"shape{}\" draw:end-glue-point=\"{}\"", idx + 1, connectors::site_of(conn.unwrap().end_side)))
                    .unwrap_or_default();
                let tag = if conn.is_some() { "draw:connector" } else { "draw:line" };
                let ty = if conn.is_some() {
                    format!(" draw:type=\"{}\"", if sh.geom.starts_with("straight") { "line" } else { "standard" })
                } else {
                    String::new()
                };
                let gs = graphic_style!();
                pages.push_str(&format!(
                    "<{tag} {id_attrs} draw:style-name=\"{gs}\"{ty}{start_ref}{end_ref} svg:x1=\"{}\" svg:y1=\"{}\" svg:x2=\"{}\" svg:y2=\"{}\">",
                    cm(a.0 * w_pt),
                    cm(a.1 * h_pt),
                    cm(b.0 * w_pt),
                    cm(b.1 * h_pt)
                ));
                pages.push_str(&alt);
                pages.push_str(&format!("</{tag}>"));
            } else if let Some(image) = &sh.image {
                let gs = graphic_style!();
                let path = picture_file!(image);
                pages.push_str(&format!(
                    "<draw:frame {id_attrs} draw:style-name=\"{gs}\" {box_}><draw:image xlink:href=\"{path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>"
                ));
                pages.push_str(&alt);
                pages.push_str("</draw:frame>");
            } else if sh.geom == "rect" && sh.fill.is_none() && sh.line.is_none() && !sh.lines.is_empty() {
                let gs = graphic_style!();
                let body = paras!();
                pages.push_str(&format!("<draw:frame {id_attrs} draw:style-name=\"{gs}\" {box_}><draw:text-box>{body}</draw:text-box>"));
                pages.push_str(&alt);
                pages.push_str("</draw:frame>");
            } else {
                let gs = graphic_style!();
                let body = paras!();
                pages.push_str(&format!("<draw:custom-shape {id_attrs} draw:style-name=\"{gs}\" {box_}>{body}"));
                pages.push_str(&format!(
                    "<draw:enhanced-geometry svg:viewBox=\"0 0 21600 21600\" draw:type=\"{}\"{}{}/>",
                    geom::odf_type(&sh.geom),
                    if sh.flip_h { " draw:mirror-horizontal=\"true\"" } else { "" },
                    if sh.flip_v { " draw:mirror-vertical=\"true\"" } else { "" }
                ));
                pages.push_str(&alt);
                pages.push_str("</draw:custom-shape>");
            }
        }
        if !slide.notes.trim().is_empty() {
            pages.push_str(
                "<presentation:notes><draw:frame presentation:class=\"notes\" svg:width=\"16.8cm\" svg:height=\"13.4cm\" svg:x=\"2.1cm\" svg:y=\"14.1cm\"><draw:text-box>",
            );
            for line in slide.notes.lines() {
                pages.push_str(&format!("<text:p>{}</text:p>", esc(line)));
            }
            pages.push_str("</draw:text-box></draw:frame></presentation:notes>");
        }
        pages.push_str("</draw:page>");
    }
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-content {ODP_NS}><office:automatic-styles>{}</office:automatic-styles>\
         <office:body><office:presentation>{pages}</office:presentation></office:body></office:document-content>",
        styles.concat()
    );
    let styles_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-styles {ODP_NS}>\
         <office:automatic-styles><style:page-layout style:name=\"PM1\"><style:page-layout-properties \
         fo:page-width=\"{}\" fo:page-height=\"{}\" style:print-orientation=\"landscape\" \
         fo:margin-top=\"0cm\" fo:margin-bottom=\"0cm\" fo:margin-left=\"0cm\" fo:margin-right=\"0cm\"/></style:page-layout></office:automatic-styles>\
         <office:styles/><office:master-styles><style:master-page style:name=\"Default\" style:page-layout-name=\"PM1\"/></office:master-styles>\
         </office:document-styles>",
        cm(w_pt),
        cm(h_pt)
    );
    set_entry(&mut files, "content.xml", content.into_bytes());
    set_entry(&mut files, "styles.xml", styles_xml.into_bytes());
    set_entry(
        &mut files,
        "meta.xml",
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-meta {ODP_NS}><office:meta/></office:document-meta>").into_bytes(),
    );
    manifest.push(("content.xml".into(), "text/xml".into()));
    manifest.push(("styles.xml".into(), "text/xml".into()));
    manifest.push(("meta.xml".into(), "text/xml".into()));
    let manifest_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">{}</manifest:manifest>",
        manifest
            .iter()
            .map(|(path, mime)| format!("<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\"/>", esc(path), esc(mime)))
            .collect::<String>()
    );
    set_entry(&mut files, "META-INF/manifest.xml", manifest_xml.into_bytes());
    let mut all: Entries = vec![("mimetype".into(), "application/vnd.oasis.opendocument.presentation".as_bytes().to_vec())];
    all.extend(files);
    write_entries(&all, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slides::fx::{Dir, TransitionKind};
    use crate::slides::style::{Dash, Line, Shadow};

    fn res(dir: &str, name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/{dir}/{name}", env!("CARGO_MANIFEST_DIR"))).expect("fixture")
    }
    fn corpus(name: &str) -> Vec<u8> {
        res("corpus", name)
    }
    fn open(name: &str) -> OdpDoc {
        OdpDoc::from_bytes(&corpus(name)).unwrap()
    }
    fn reopen(doc: &mut OdpDoc) -> OdpDoc {
        OdpDoc::from_bytes(&doc.write()).unwrap()
    }
    fn text(deck: &Deck) -> String {
        let mut out = String::new();
        for s in &deck.slides {
            for sh in &s.shapes {
                for l in &sh.lines {
                    out.push_str(&l.text);
                    out.push('\n');
                }
                if let Some(t) = &sh.table {
                    for row in t {
                        out.push_str(&row.join(" | "));
                        out.push('\n');
                    }
                }
                if let Some(c) = &sh.chart {
                    out.push_str(&c.title);
                    out.push('\n');
                }
            }
            out.push_str(&s.notes);
            out.push('\n');
        }
        out
    }
    fn png() -> ImageInput {
        ImageInput { bytes: media::placeholder_poster(), ext: "png".into(), w_px: 1, h_px: 1 }
    }

    #[test]
    fn corpus_and_complex_read() {
        let deck = read(&corpus("launch.odp")).unwrap();
        assert_eq!(deck.slides.len(), 5);
        assert!(text(&deck).contains("Product launch"), "{}", text(&deck));
        assert!(deck.w_pt > deck.h_pt, "{}x{}", deck.w_pt, deck.h_pt);
        // a chart and a picture are in there somewhere
        assert!(deck.slides.iter().any(|s| s.shapes.iter().any(|sh| sh.chart.is_some())), "chart");
        assert!(deck.slides.iter().any(|s| s.shapes.iter().any(|sh| sh.image.is_some())), "picture");

        let notes = read(&corpus("notes.odp")).unwrap();
        assert_eq!(notes.slides.len(), 2);
        assert!(notes.slides[0].notes.contains("Remember to thank the team."), "{:?}", notes.slides[0].notes);

        // the flat form reads as the same deck
        let flat = read(&corpus("launch.fodp")).unwrap();
        assert_eq!(flat.slides.len(), deck.slides.len());
        assert!(text(&flat).contains("Product launch"));

        for name in ["complex.odp", "complex.fodp"] {
            let mut doc = OdpDoc::from_bytes(&res("complex", name)).unwrap();
            let d = doc.deck();
            assert!(d.slides.len() >= 20, "{name} slides {}", d.slides.len());
            let t = text(&d);
            for marker in ["COMPLEX-ODP-TITLE", "COMPLEX-ODP-BULLETS", "COMPLEX-ODP-SHAPES", "COMPLEX-ODP-IMAGE", "COMPLEX-ODP-SLIDE-20"] {
                assert!(t.contains(marker), "{name} contains {marker}");
            }
            assert!(d.slides[0].notes.contains("COMPLEX-ODP-NOTES-1"), "{name} notes");
            assert!(doc.add_slide(0, layout::CONTENT as i32, &["COMPLEX-ODP-NEW".into(), "".into(), "Alpha".into()]));
            doc.set_notes(1, "COMPLEX-ODP-NEW-NOTES");
            let back = reopen(&mut doc).deck();
            assert!(text(&back).contains("COMPLEX-ODP-NEW"), "{name} round-trip");
            assert_eq!(back.slides[1].notes, "COMPLEX-ODP-NEW-NOTES");
        }

        // LibreOffice's builds survive the read
        let builds = read(&res("fixtures", "lo-builds-from-pptx.odp")).unwrap();
        assert!(
            builds.slides.iter().any(|s| !s.anims.is_empty() || s.shapes.iter().any(|sh| sh.build > 0)),
            "builds/anims read"
        );
    }

    #[test]
    fn master_artwork_and_line_breaks() {
        let ns = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
                  xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
                  xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
                  xmlns:presentation=\"urn:oasis:names:tc:opendocument:xmlns:presentation:1.0\"";
        let styles = format!(
            "<office:document-styles {ns}><office:styles><style:style style:name=\"band\" style:family=\"graphic\">\
             <style:graphic-properties draw:fill=\"solid\" draw:fill-color=\"#e91e63\"/></style:style></office:styles>\
             <office:automatic-styles><style:page-layout style:name=\"PM1\"><style:page-layout-properties fo:page-width=\"25.4cm\" fo:page-height=\"14.29cm\" style:print-orientation=\"landscape\"/></style:page-layout></office:automatic-styles>\
             <office:master-styles><style:master-page style:name=\"HEADER\" style:page-layout-name=\"PM1\">\
             <draw:custom-shape draw:style-name=\"band\" svg:width=\"25.4cm\" svg:height=\"5cm\" svg:x=\"0cm\" svg:y=\"4cm\"><text:p/><draw:enhanced-geometry draw:type=\"ooxml-rect\"/></draw:custom-shape>\
             <draw:frame presentation:class=\"title\" presentation:placeholder=\"true\" svg:width=\"20cm\" svg:height=\"4cm\" svg:x=\"1cm\" svg:y=\"5cm\"><draw:text-box><text:p>Click to add title</text:p></draw:text-box></draw:frame>\
             </style:master-page></office:master-styles></office:document-styles>"
        );
        let content = format!(
            "<office:document-content {ns}><office:automatic-styles>\
             <style:style style:name=\"big\" style:family=\"text\"><style:text-properties fo:font-size=\"40pt\" fo:color=\"#ffffff\"/></style:style>\
             <style:style style:name=\"small\" style:family=\"text\"><style:text-properties fo:font-size=\"14pt\" fo:font-style=\"italic\"/></style:style>\
             </office:automatic-styles><office:body><office:presentation>\
             <draw:page draw:name=\"One\" draw:master-page-name=\"HEADER\"><draw:frame presentation:class=\"title\" svg:width=\"20cm\" svg:height=\"4cm\" svg:x=\"1cm\" svg:y=\"5cm\"><draw:text-box>\
             <text:p><text:span text:style-name=\"big\">Award recipient</text:span><text:span text:style-name=\"big\"><text:line-break/></text:span><text:span text:style-name=\"small\">Parker campaign</text:span></text:p>\
             </draw:text-box></draw:frame></draw:page></office:presentation></office:body></office:document-content>"
        );
        let entries: Entries = vec![
            ("mimetype".into(), b"application/vnd.oasis.opendocument.presentation".to_vec()),
            ("styles.xml".into(), styles.into_bytes()),
            ("content.xml".into(), content.into_bytes()),
        ];
        let mut doc = OdpDoc::new(entries);
        let slide = doc.deck().slides.into_iter().next().unwrap();
        let band = &slide.shapes[0];
        assert_eq!(band.fill, Some(0xFFE9_1E63_u32 as i32));
        assert!(band.w > 0.99, "band spans the slide: {}", band.w);
        assert!(slide.shapes.iter().all(|sh| sh.lines.iter().all(|l| !l.text.contains("Click to add"))));
        assert!(band.lines.iter().all(|l| l.ref_id.is_none()), "master shapes are not editable");

        let lines = slide.shapes.last().unwrap().lines.clone();
        assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Award recipient", "Parker campaign"]);
        assert_eq!(lines.iter().map(|l| l.size_pt).collect::<Vec<_>>(), [40.0, 14.0]);
        assert_eq!(lines.iter().map(|l| l.italic).collect::<Vec<_>>(), [false, true]);
        doc.set_text(lines[1].ref_id.unwrap(), "Acme campaign");
        let again = reopen(&mut doc).deck().slides[0].shapes.last().unwrap().lines.clone();
        assert_eq!(again.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Award recipient", "Acme campaign"]);
        assert_eq!(again[1].size_pt, 14.0);
    }

    #[test]
    fn edit_round_trip() {
        let mut d = open("launch.odp");
        let n0 = d.deck().slides.len();
        assert!(d.add_slide(0, layout::CONTENT as i32, &["Agenda".into(), "".into(), "Plan\nBuild\nShip".into()]));
        let s = d.deck().slides[1].clone();
        let texts: Vec<&str> = s.shapes.iter().flat_map(|sh| sh.lines.iter().map(|l| l.text.as_str())).collect();
        assert_eq!(texts, ["Agenda", "Plan", "Build", "Ship"]);
        assert!(s.shapes.iter().flat_map(|sh| &sh.lines).skip(1).all(|l| l.bullet), "body lines are bullets");

        assert!(d.add_text_box(1, "Note this"));
        let line = d.deck().slides[1].shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.text == "Note this").unwrap().clone();
        d.format_line(
            line.ref_id.unwrap(),
            &LineFmt { bold: Some(true), italic: Some(true), size_pt: Some(32.0), color: Some(0xFFC0_0000_u32 as i32), align: Some(1), ..Default::default() },
        );
        let box_ = d.objects(1).into_iter().find(|o| o.kind == "text").unwrap();
        d.update_object(1, box_.id, 0.1, 0.7, 0.6, 0.2, None);
        d.reorder_object(1, box_.id, false);
        d.set_background(1, Some(0xFF20_3040_u32 as i32));
        d.set_notes(1, "Speak slowly.\nThen demo.");
        d.set_transition(1, 2);
        d.set_transition(0, 1);
        assert!(d.changed() && d.version() > 0);

        let mut back = reopen(&mut d);
        let deck = back.deck();
        assert_eq!(deck.slides.len(), n0 + 1);
        let s = &deck.slides[1];
        let f = s.shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.text == "Note this").unwrap();
        assert!(f.bold && f.italic);
        assert!((f.size_pt - 32.0).abs() < 0.6);
        assert_eq!(f.color, Some(0xFFC0_0000_u32 as i32));
        assert_eq!(f.align, 1);
        let o = back.objects(1).into_iter().find(|o| o.kind == "text").unwrap();
        assert!((o.x - 0.1).abs() < 0.01 && (o.y - 0.7).abs() < 0.01 && (o.w - 0.6).abs() < 0.01, "{o:?}");
        assert_eq!(s.bg, Some(0xFF20_3040_u32 as i32));
        assert_eq!(s.notes, "Speak slowly.\nThen demo.");
        assert_eq!(s.transition, 2);
        assert_eq!(deck.slides[0].transition, 1);

        back.set_transition(1, 0);
        back.set_background(1, None);
        back.set_notes(1, "Changed");
        let again = reopen(&mut back).deck().slides[1].clone();
        assert_eq!(again.transition, 0);
        assert_eq!(again.notes, "Changed");
    }

    #[test]
    fn slide_operations() {
        let mut d = open("launch.odp");
        let n0 = d.deck().slides.len();
        d.duplicate(0);
        assert_eq!(d.deck().slides.len(), n0 + 1);
        d.move_slide(1, 0);
        d.delete(0);
        assert_eq!(d.deck().slides.len(), n0);
        for layout_id in layout::ALL {
            assert!(d.add_slide(0, layout_id as i32, &["T".into(), "S".into(), "B1\nB2".into()]), "layout {layout_id}");
        }
        let mut back = reopen(&mut d);
        assert_eq!(back.deck().slides.len(), n0 + layout::ALL.len());
        back.set_hidden(1, true);
        back.set_slide_numbers(true);
        assert!(back.caps().has_slide_numbers);
        let mut back = reopen(&mut back);
        assert!(back.deck().slides[1].hidden);
        assert!(back.caps().has_slide_numbers);
        back.set_slide_numbers(false);
        assert!(!reopen(&mut back).caps().has_slide_numbers);

        // backgrounds: gradient, picture, apply to all
        let grad = Fill::Linear { angle_deg: 45.0, stops: vec![(0.0, 0xFF11_2233), (1.0, 0xFF44_5566)] };
        back.set_background_fill(0, Some(&grad));
        assert!(back.set_background_picture(1, &png()));
        back.apply_background_to_all(0);
        let deck = reopen(&mut back).deck();
        assert!(deck.slides[0].shapes.iter().any(|sh| matches!(sh.look.as_ref().and_then(|l| l.fill.as_ref()), Some(Fill::Linear { .. }))), "gradient bg");
        assert!(deck.slides[2].shapes.iter().any(|sh| matches!(sh.look.as_ref().and_then(|l| l.fill.as_ref()), Some(Fill::Linear { .. }))), "bg on all");

        // theme + slide size
        let theme = theme::builtin()[1].clone();
        back.apply_theme(&theme);
        let mut back = reopen(&mut back);
        let read_theme = back.theme().expect("theme");
        assert_eq!(read_theme.colors.slots(), theme.colors.slots());
        let (ow, oh) = (back.deck().w_pt, back.deck().h_pt);
        back.set_slide_size(720.0, 540.0, 1);
        let deck = reopen(&mut back).deck();
        assert!((deck.w_pt - 720.0).abs() < 2.0 && (deck.h_pt - 540.0).abs() < 2.0, "{}x{} (was {ow}x{oh})", deck.w_pt, deck.h_pt);
    }

    #[test]
    fn objects_shapes_and_groups() {
        let mut d = open("launch.odp");
        assert!(d.add_slide(0, layout::BLANK as i32, &[]));
        for kind in ["rect", "ellipse", "triangle", "star5"] {
            assert!(d.add_shape(1, kind, 0xFF44_72C4_u32 as i32), "{kind}");
        }
        assert!(d.add_picture(1, &png()));
        let line_id = d.add_line(1, "straightConnector1", 0xFF00_0000_u32 as i32, 0, 5).expect("line");
        let kinds: Vec<String> = d.objects(1).iter().map(|o| o.kind.clone()).collect();
        assert_eq!(kinds, ["rect", "ellipse", "triangle", "star5", "picture", "straightConnector1"]);
        let star = d.objects(1).into_iter().find(|o| o.kind == "star5").unwrap().id;
        d.order_objects(1, &[star], 3); // to the back
        let mut back = reopen(&mut d);
        let kinds: Vec<String> = back.objects(1).iter().map(|o| o.kind.clone()).collect();
        assert_eq!(kinds[0], "star5", "{kinds:?}");
        let rect = back.objects(1).into_iter().find(|o| o.kind == "rect").unwrap().id;
        back.order_objects(1, &[rect], 2); // to the front
        back.set_fill(1, rect, Some(0xFFC0_0000_u32 as i32));
        back.set_outline(1, rect, Some(0xFF00_8000_u32 as i32), 2.5);
        back.flip_object(1, rect, true);
        back.set_link(1, rect, Some("https://example.org/"));
        back.set_alt_text(1, rect, Some("A red rectangle"));
        let copy = back.duplicate_object(1, rect).expect("copy");
        assert_ne!(copy, rect);
        let mut back = reopen(&mut back);
        let rect_obj = back.objects(1).into_iter().find(|o| o.id == rect).unwrap();
        assert_eq!(rect_obj.color, Some(0xFFC0_0000_u32 as i32));
        assert_eq!(rect_obj.outline, Some(0xFF00_8000_u32 as i32));
        assert!(rect_obj.flip_h);
        assert_eq!(back.link_of(1, rect).as_deref(), Some("https://example.org/"));
        assert_eq!(back.alt_text_of(1, rect).as_deref(), Some("A red rectangle"));
        assert!(back.deck().slides[1].shapes.iter().any(|sh| sh.link.as_deref() == Some("https://example.org/")));
        back.set_link(1, rect, None);
        assert_eq!(back.link_of(1, rect), None);
        back.remove_object(1, copy);
        assert!(back.objects(1).iter().all(|o| o.id != copy));

        // shape look: gradient + dash + shadow + line ends
        let look = ShapeStyle {
            fill: Some(Fill::Radial { stops: vec![(0.0, 0xFFFF_FFFF), (1.0, 0xFF44_72C4)] }),
            line: Some(Line { color: Some(0xFF00_0000), width_pt: 1.5, dash: Dash::Dash, head: 1, tail: 5 }),
            shadow: Some(Shadow { color: 0x8080_8080, blur_pt: 4.0, dist_pt: 3.0, dir_deg: 45.0 }),
            flip_h: false,
            flip_v: false,
        };
        back.set_shape_style(1, rect, &look);
        let mut back = reopen(&mut back);
        let read_look = back.shape_style(1, rect).expect("look");
        assert!(matches!(read_look.fill, Some(Fill::Radial { .. })), "{read_look:?}");
        assert_eq!(read_look.line.as_ref().map(|l| l.dash), Some(Dash::Dash));
        assert!(read_look.shadow.is_some());
        let _ = line_id;

        // group / ungroup
        let objs = back.objects(1);
        let a = objs.iter().find(|o| o.kind == "ellipse").unwrap().id;
        let b = objs.iter().find(|o| o.kind == "triangle").unwrap().id;
        back.update_object(1, a, 0.1, 0.1, 0.2, 0.2, None);
        back.update_object(1, b, 0.5, 0.4, 0.2, 0.3, None);
        let g = back.group_objects(1, &[a, b]).expect("group");
        let mut back = reopen(&mut back);
        let go = back.objects(1).into_iter().find(|o| o.kind == "group").expect("group object");
        assert!((go.x - 0.1).abs() < 0.01 && (go.w - 0.6).abs() < 0.01, "{go:?}");
        back.update_object(1, go.id, 0.2, 0.2, 0.3, 0.3, None);
        let kids = back.ungroup_object(1, go.id);
        assert_eq!(kids.len(), 2);
        let _ = g;
    }

    #[test]
    fn tables_charts_media_connectors() {
        let mut d = open("launch.odp");
        assert!(d.add_slide(0, layout::BLANK as i32, &[]));
        let table = d.add_table(1, 3, 3).expect("table");
        assert!(d.set_table(1, table, &[vec!["H1".into(), "H2".into(), "H3".into()], vec!["a".into(), "b".into(), "c".into()], vec!["d".into(), "e".into(), "f".into()]]));
        assert_eq!(d.table_cells(1, table).unwrap()[1], ["a", "b", "c"]);
        assert!(d.set_table_style(1, table, "green"));
        assert_eq!(d.table_style_of(1, table).as_deref(), Some("green"));
        assert!(d.merge_table_cells(1, table, 1, 0, 1, 1));
        assert!(d.table_has_merged_cells(1, table));
        let mut back = reopen(&mut d);
        assert_eq!(back.table_cells(1, table).unwrap()[1][0], "a\nb");
        assert!(back.split_table_cell(1, table, 1, 1));
        assert!(!back.table_has_merged_cells(1, table));

        let chart = back
            .add_chart(1, 0, &["Q1".into(), "Q2".into()], &[("Sales".into(), vec![3.0, 5.0]), ("Costs".into(), vec![1.0, 2.0])], "Results")
            .expect("chart");
        let read = back.chart_of(1, chart).expect("chart read");
        assert_eq!(read.title, "Results");
        assert_eq!(read.categories, ["Q1", "Q2"]);
        assert_eq!(read.series[0], ("Sales".to_string(), vec![3.0, 5.0]));
        assert!(back.update_chart(1, chart, &["A".into(), "B".into(), "C".into()], &[("Only".into(), vec![9.0, 8.0, 7.0])], "New"));
        let mut back = reopen(&mut back);
        let read = back.chart_of(1, chart).expect("chart after reopen");
        assert_eq!(read.title, "New");
        assert_eq!(read.series.len(), 1);
        assert_eq!(read.series[0].1, vec![9.0, 8.0, 7.0]);

        let audio = back.add_media(1, b"fake-mp3-bytes", "audio/mpeg", media::AUDIO, None, "clip.mp3").expect("audio");
        let video = back.add_media(1, b"fake-mp4-bytes", "video/mp4", media::VIDEO, Some(&png()), "movie.mp4").expect("video");
        assert_eq!(back.media_of(1, audio).map(|m| m.kind), Some(media::AUDIO));
        assert_eq!(back.media_of(1, video).map(|m| m.bytes), Some(b"fake-mp4-bytes".to_vec()));
        let mut back = reopen(&mut back);
        assert_eq!(back.media_of(1, audio).map(|m| m.mime), Some("audio/mpeg".to_string()));
        assert!(back.deck().slides[1].shapes.iter().any(|sh| sh.media.as_ref().map(|m| m.kind) == Some(media::VIDEO)));

        // connectors between two shapes follow them when they move
        assert!(back.add_shape(1, "rect", 0xFF44_72C4_u32 as i32));
        let a = back.objects(1).last().unwrap().id;
        back.update_object(1, a, 0.05, 0.4, 0.15, 0.2, None);
        assert!(back.add_shape(1, "ellipse", 0xFFED_7D31_u32 as i32));
        let b = back.objects(1).last().unwrap().id;
        back.update_object(1, b, 0.8, 0.4, 0.15, 0.2, None);
        let conn = back.connect_shapes(1, a, b, 1, 3, 0xFF00_0000_u32 as i32, "bentConnector3").expect("connector");
        let c = back.connector_of(1, conn).expect("connector read");
        assert_eq!((c.start_id, c.end_id), (Some(a), Some(b)));
        let before = back.objects(1).into_iter().find(|o| o.id == conn).unwrap();
        back.update_object(1, a, 0.05, 0.05, 0.15, 0.2, None);
        let after = back.objects(1).into_iter().find(|o| o.id == conn).unwrap();
        assert!(after.y < before.y, "connector rerouted: {before:?} -> {after:?}");
        let mut back = reopen(&mut back);
        assert_eq!(back.connector_of(1, conn).map(|c| c.start_id), Some(Some(a)));
        assert!(back.set_connector_ends(1, conn, Some(b), 3, Some(a), 1));
        assert_eq!(back.connector_of(1, conn).map(|c| c.start_id), Some(Some(b)));

        // picture crop / replace / alt
        assert!(back.add_picture(1, &png()));
        let pic = back.objects(1).last().unwrap().id;
        assert!(back.set_crop(1, pic, Some(SCrop { left: 0.1, top: 0.2, right: 0.1, bottom: 0.2 })));
        let crop = back.crop_of(1, pic).expect("crop");
        assert!((crop.left - 0.1).abs() < 0.02 && (crop.top - 0.2).abs() < 0.02, "{crop:?}");
        back.set_alt_text(1, pic, Some("poster"));
        assert!(back.replace_picture(1, pic, &png()));
        let mut back = reopen(&mut back);
        assert_eq!(back.alt_text_of(1, pic).as_deref(), Some("poster"));
        assert!(back.crop_of(1, pic).is_some());
    }

    #[test]
    fn builds_anims_and_lists() {
        let mut d = open("launch.odp");
        assert!(d.add_slide(0, layout::CONTENT as i32, &["Title".into(), "".into(), "One\nTwo\nThree".into()]));
        let deck = d.deck();
        let keys: Vec<i32> = deck.slides[1].shapes.iter().filter_map(|sh| sh.key).collect();
        assert!(keys.len() >= 2);
        d.set_builds(1, &keys, &[effects::FLY_IN, effects::ZOOM]);
        let deck = reopen(&mut d).deck();
        let built: Vec<i32> = deck.slides[1].shapes.iter().map(|sh| sh.build).filter(|b| *b > 0).collect();
        assert_eq!(built.len(), keys.len(), "{built:?}");
        assert!(!deck.slides[1].anims.is_empty());

        // a full animation list and a rich transition
        let anims = vec![
            Anim::new(keys[0] as u32, EffectClass::Entrance, 0, Trigger::OnClick, 0, 0),
            Anim::new(keys[1] as u32, EffectClass::Emphasis, 2, Trigger::WithPrevious, 100, 800),
            Anim::new(keys[1] as u32, EffectClass::Exit, 0, Trigger::OnClick, 0, 0),
        ];
        d.set_anims(1, &anims);
        d.set_transition_fx(1, &Transition { kind: TransitionKind::Push, duration_ms: 1500, direction: Dir::Right, advance_after_ms: Some(5000) });
        let deck = reopen(&mut d).deck();
        assert_eq!(deck.slides[1].anims.len(), 3, "{:?}", deck.slides[1].anims);
        let fx = deck.slides[1].fx.expect("transition fx");
        assert_eq!(fx.kind, TransitionKind::Push);
        assert_eq!(fx.advance_after_ms, Some(5000));

        // list formatting: number, level, then none
        let line = d.deck().slides[1].shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.words() == "Two").unwrap().clone();
        d.format_line(line.ref_id.unwrap(), &LineFmt { list: Some(2), level: Some(1), ..Default::default() });
        let deck = reopen(&mut d).deck();
        let two = deck.slides[1].shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.words() == "Two").unwrap();
        assert!(two.numbered(), "numbered: {:?}", two.text);
        assert_eq!(two.level, 1);
        let line = d.deck().slides[1].shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.words() == "Two").unwrap().clone();
        d.format_line(line.ref_id.unwrap(), &LineFmt { list: Some(0), ..Default::default() });
        let deck = reopen(&mut d).deck();
        let two = deck.slides[1].shapes.iter().flat_map(|sh| &sh.lines).find(|l| l.words() == "Two").unwrap();
        assert!(!two.bullet && !two.numbered(), "{two:?}");
    }

    #[test]
    fn change_layout_keeps_words() {
        let mut d = open("launch.odp");
        assert!(d.add_slide(0, layout::CONTENT as i32, &["Head".into(), "".into(), "Alpha\nBeta".into()]));
        assert!(d.change_layout(1, layout::TWO_CONTENT as i32));
        assert!(d.change_layout(1, layout::PICTURE_CAPTION as i32));
        assert!(!d.change_layout(1, 99));
        let deck = reopen(&mut d).deck();
        let t = text(&Deck { slides: vec![deck.slides[1].clone()], ..deck.clone() });
        assert!(t.contains("Head") && t.contains("Alpha"), "{t}");
    }

    #[test]
    fn write_deck_round_trip() {
        let mut title = SShape { x: 0.08, y: 0.3, w: 0.84, h: 0.2, center: true, ..Default::default() };
        title.lines = vec![SLine { text: "Written deck".into(), size_pt: 44.0, bold: true, align: 1, ..Default::default() }];
        title.alt_text = Some("the title".into());
        let mut shape = SShape {
            x: 0.1,
            y: 0.6,
            w: 0.3,
            h: 0.2,
            fill: Some(0xFF44_72C4_u32 as i32),
            line: Some(0xFF00_0000_u32 as i32),
            geom: "star5".into(),
            key: Some(1),
            ..Default::default()
        };
        shape.lines = vec![SLine::new("Star", 18.0)];
        let mut table = SShape { x: 0.5, y: 0.55, w: 0.4, h: 0.25, key: Some(2), ..Default::default() };
        table.table = Some(vec![vec!["A".into(), "B".into()], vec!["1".into(), "2".into()]]);
        let mut chart = SShape { x: 0.1, y: 0.1, w: 0.5, h: 0.4, key: Some(0), ..Default::default() };
        chart.chart = Some(SChart { kind: 3, categories: vec!["x".into(), "y".into()], series: vec![("S".into(), vec![1.0, 2.0])], title: "Pie".into() });
        let mut media_shape = SShape { x: 0.7, y: 0.1, w: 0.2, h: 0.2, ..Default::default() };
        media_shape.media = Some(SMedia { kind: media::AUDIO, mime: "audio/mpeg".into(), bytes: b"mp3".to_vec(), poster: None, name: "a.mp3".into() });
        let mut conn = SShape { x: 0.4, y: 0.65, w: 0.1, h: 0.05, geom: "bentConnector3".into(), line: Some(0xFF00_0000_u32 as i32), ..Default::default() };
        conn.connector = Some(SConnector { start_id: Some(1), start_side: 1, end_id: Some(2), end_side: 3 });
        let deck = Deck {
            slides: vec![
                SlideM { shapes: vec![title, shape, table], bg: Some(0xFFF2_F2F2_u32 as i32), notes: "hello notes".into(), ..Default::default() },
                SlideM { shapes: vec![chart, media_shape, conn], hidden: true, ..Default::default() },
            ],
            w_pt: 960.0,
            h_pt: 540.0,
        };
        let bytes = write_deck(&deck);
        let back = read(&bytes).unwrap();
        assert_eq!(back.slides.len(), 2);
        assert!((back.w_pt - 960.0).abs() < 2.0);
        let t = text(&back);
        assert!(t.contains("Written deck") && t.contains("Star") && t.contains("Pie"), "{t}");
        assert_eq!(back.slides[0].bg, Some(0xFFF2_F2F2_u32 as i32));
        assert_eq!(back.slides[0].notes, "hello notes");
        assert!(back.slides[1].hidden);
        assert!(back.slides[0].shapes.iter().any(|sh| sh.table.as_ref().map(|t| t[1][0].as_str()) == Some("1")));
        assert!(back.slides[1].shapes.iter().any(|sh| sh.media.as_ref().map(|m| m.kind) == Some(media::AUDIO)));
        // and the editor reopens it like any other .odp
        let mut doc = OdpDoc::from_bytes(&bytes).unwrap();
        assert!(!doc.objects(0).is_empty());
        assert!(doc.add_text_box(0, "more"));
        assert!(text(&reopen(&mut doc).deck()).contains("more"));
    }

    #[test]
    fn edges_do_not_panic() {
        let mut d = open("launch.odp");
        for _ in 0..d.deck().slides.len() + 2 {
            d.delete(0);
        }
        d.move_slide(0, 5);
        d.move_slide(-1, 0);
        d.duplicate(3);
        d.set_notes(0, "x\u{1} <b> & 👩‍💻");
        d.set_notes(9, "x");
        assert!(d.add_text_box(0, "x\u{1} <b> & 👩‍💻"));
        assert!(!d.add_text_box(9, "x"));
        d.set_transition(9, 1);
        assert!(d.add_slide(50, layout::TITLE as i32, &["t <&>".into(), "s".into(), "b".into()]));
        let count = d.deck().slides.len();
        assert!(count >= 1);
        assert_eq!(read(&d.write()).unwrap().slides.len(), count);

        assert!(read(b"not a package").is_err());
        assert!(OdpDoc::from_bytes(b"<html/>").is_err());
        let mut invalid = OdpDoc::new(vec![("content.xml".into(), b"<x/>".to_vec())]);
        assert_eq!(invalid.deck().slides.len(), 1);
        assert!(!invalid.write().is_empty());
    }

    #[test]
    fn libreoffice_opens_written_and_edited() {
        if std::process::Command::new("soffice").arg("--version").output().map(|o| !o.status.success()).unwrap_or(true) {
            return; // no LibreOffice here
        }
        let dir = std::env::temp_dir().join(format!("voffice-odp-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut d = open("launch.odp");
        assert!(d.add_slide(0, layout::CONTENT as i32, &["LO check".into(), "".into(), "One\nTwo".into()]));
        let _ = d.add_table(1, 2, 2);
        let _ = d.add_chart(1, 0, &["A".into()], &[("S".into(), vec![1.0])], "T");
        std::fs::write(dir.join("edited.odp"), d.write()).unwrap();
        std::fs::write(dir.join("written.odp"), write_deck(&d.deck())).unwrap();
        for name in ["edited.odp", "written.odp"] {
            let out = std::process::Command::new("soffice")
                .arg(format!("-env:UserInstallation=file://{}", dir.join("profile").display()))
                .args(["--headless", "--convert-to", "pdf", "--outdir"])
                .arg(&dir)
                .arg(dir.join(name))
                .output()
                .expect("soffice runs");
            assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
            let pdf = dir.join(name.replace(".odp", ".pdf"));
            assert!(std::fs::metadata(&pdf).map(|m| m.len() > 0).unwrap_or(false), "{name} pdf");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
