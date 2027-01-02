//! Charts, SmartArt, embedded objects, shapes and pictures of a .docx file as the file has them (see [`crate::doc::object`]):
//! read with the parts of the package that they need, and written back.
use super::*;
use crate::doc::geo::ListShape;
use crate::doc::object::{Held, Link, Object, ObjectKind, Part, Shown, Target};
use std::cell::{Cell, RefCell};
use std::sync::Arc;

const EMU: f32 = 12_700.0;
/// Parts that name other parts, no deeper than this.
const DEEP: usize = 6;

/// The namespace of a prefix, for the XML of an object that stands alone. The reader gives the known ones these prefixes.
fn namespace(prefix: &str) -> Option<&'static str> {
    const MORE: &[(&str, &str)] = &[
        ("o", "urn:schemas-microsoft-com:office:office"),
        ("w10", "urn:schemas-microsoft-com:office:word"),
        ("wpg", "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"),
        ("wpc", "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas"),
        ("wpi", "http://schemas.microsoft.com/office/word/2010/wordprocessingInk"),
        ("wp14", "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing"),
        ("c", "http://schemas.openxmlformats.org/drawingml/2006/chart"),
        ("dgm", "http://schemas.openxmlformats.org/drawingml/2006/diagram"),
        ("a14", "http://schemas.microsoft.com/office/drawing/2010/main"),
        ("mc", "http://schemas.openxmlformats.org/markup-compatibility/2006"),
    ];
    let known = read::DOCX_NS.iter().find(|(u, p)| *p == prefix && u.starts_with("http://schemas.") || *p == prefix && u.starts_with("urn:"));
    known.map(|(u, _)| *u).or_else(|| MORE.iter().find(|(p, _)| *p == prefix).map(|(_, u)| *u))
}

/// "../embeddings/a.xlsx" from the folder "word/charts", as a path in the package.
pub(super) fn path_from(dir: &str, target: &str) -> String {
    let t = percent_decode(&target.replace('\\', "/"));
    let full = match t.strip_prefix('/') { Some(abs) => abs.to_string(), None => format!("{dir}/{t}") };
    let mut out: Vec<&str> = Vec::new();
    for s in full.split('/') {
        match s {
            "" | "." => {}
            ".." => drop(out.pop()),
            s => out.push(s),
        }
    }
    out.join("/")
}

type Rels = HashMap<String, (String, String, bool)>;

fn rels_of(z: &HashMap<String, Vec<u8>>, path: &str) -> Rels {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let Some(root) = z.get(&format!("{dir}/_rels/{name}.rels")).and_then(|b| parse_part(b).ok()) else { return HashMap::new() };
    root.all("Relationship")
        .iter()
        .filter_map(|n| Some((n.attr("Id")?.to_string(), (n.attr("Type").unwrap_or("").to_string(), n.attr("Target")?.to_string(), n.attr("TargetMode") == Some("External")))))
        .collect()
}

/// What the objects of one part (the document, a header) can need from the package.
pub(crate) struct Source<'a> {
    z: &'a HashMap<String, Vec<u8>>,
    dir: String,
    rels: Rels,
    /// The types of the parts: by name, and by the end of the name.
    mimes: (HashMap<String, String>, HashMap<String, String>),
    /// The namespaces that the part declares.
    spaces: HashMap<String, String>,
    parts: RefCell<HashMap<String, Arc<Part>>>,
}

impl<'a> Source<'a> {
    pub(crate) fn of(z: &'a HashMap<String, Vec<u8>>, path: &str, root: &Node) -> Source<'a> {
        let mut mimes = (HashMap::new(), HashMap::new());
        if let Some(t) = z.get("[Content_Types].xml").and_then(|b| parse_part(b).ok()) {
            for n in &t.children {
                let Some(mime) = n.attr("ContentType") else { continue };
                if let Some(p) = n.attr("PartName") {
                    mimes.0.insert(p.trim_start_matches('/').to_lowercase(), mime.to_string());
                } else if let Some(e) = n.attr("Extension") {
                    mimes.1.insert(e.to_lowercase(), mime.to_string());
                }
            }
        }
        let mut spaces = HashMap::new();
        fn declared(n: &Node, out: &mut HashMap<String, String>, depth: usize) {
            for (k, v) in &n.attrs {
                if let Some(p) = k.strip_prefix("xmlns:") {
                    out.entry(p.to_string()).or_insert_with(|| v.clone());
                }
            }
            if depth < 60 {
                n.children.iter().for_each(|c| declared(c, out, depth + 1));
            }
        }
        declared(root, &mut spaces, 0);
        Source { z, dir: path.rsplit_once('/').map_or(String::new(), |p| p.0.to_string()), rels: rels_of(z, path), mimes, spaces, parts: RefCell::default() }
    }

    fn part(&self, path: &str, depth: usize) -> Option<Arc<Part>> {
        if let Some(p) = self.parts.borrow().get(path) {
            return Some(p.clone());
        }
        let (name, bytes) = self.z.get_key_value(path).or_else(|| self.z.iter().find(|(k, _)| k.eq_ignore_ascii_case(path)))?;
        let end = name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase());
        let mime = self.mimes.0.get(&name.to_lowercase()).or_else(|| self.mimes.1.get(&end)).cloned().unwrap_or_else(|| "application/octet-stream".into());
        let dir = name.rsplit_once('/').map_or("", |p| p.0);
        let mut links: Vec<(String, Link)> = rels_of(self.z, name)
            .into_iter()
            .filter_map(|(id, (kind, target, outside))| {
                let to = if outside { Target::Outside(target) } else if depth < DEEP { Target::Part(self.part(&path_from(dir, &target), depth + 1)?) } else { return None };
                Some((id, Link { kind, to }))
            })
            .collect();
        links.sort_by(|a, b| a.0.cmp(&b.0));
        let part = Arc::new(Part { path: name.clone(), mime, bytes: bytes.clone(), names_links: false, links });
        self.parts.borrow_mut().insert(path.to_string(), part.clone());
        Some(part)
    }

    pub(super) fn theme(&self) -> Option<Arc<Part>> {
        let (_, target, _) = self.rels.values().find(|r| r.0.ends_with("/theme"))?;
        self.part(&path_from(&self.dir, target), 0)
    }

    /// The namespace that the part gives to a prefix.
    pub(crate) fn space(&self, prefix: &str) -> Option<String> {
        self.spaces.get(prefix).cloned()
    }

    /// The prefixes that elements use, without those that they declare themselves.
    fn prefixes(n: &Node, out: &mut Vec<String>) {
        for name in std::iter::once(&n.name).chain(n.attrs.iter().map(|a| &a.0)) {
            if let Some((p, _)) = name.split_once(':').filter(|(p, _)| *p != "xml" && *p != "xmlns") {
                if !out.iter().any(|o| o == p) {
                    out.push(p.to_string());
                }
            }
        }
        if let Some(r) = n.attr("Requires").filter(|_| n.name.ends_with(":Choice")) {
            out.extend(r.split_whitespace().map(str::to_string));
        }
        n.children.iter().for_each(|c| Self::prefixes(c, out));
    }

    /// Declares the namespaces that an element of the part uses, so that it can stand alone.
    pub(crate) fn declare(&self, n: &mut Node) {
        let mut used = Vec::new();
        Self::prefixes(n, &mut used);
        used.sort_unstable();
        used.dedup();
        for p in used {
            let key = format!("xmlns:{p}");
            if n.attr(&key).is_none() {
                if let Some(uri) = self.space(&p).or_else(|| namespace(&p).map(str::to_string)) {
                    n.attrs.push((key, uri));
                }
            }
        }
    }

    pub(crate) fn link(&self, id: &str) -> Option<Link> {
        let (kind, target, outside) = self.rels.get(id)?;
        let to = if *outside { Target::Outside(target.clone()) } else { Target::Part(self.part(&path_from(&self.dir, target), 0)?) };
        Some(Link { kind: kind.clone(), to })
    }
}

/// The value of one property in the style of an old shape ("width:12pt;position:absolute"), in points.
pub(super) fn style_len(style: &str, name: &str) -> Option<f32> {
    let v = style.split(';').filter_map(|p| p.split_once(':')).find(|(n, _)| n.trim() == name)?.1.trim();
    let at = v.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))).unwrap_or(v.len());
    let k = match v[at..].trim() { "pt" => 1.0, "in" => 72.0, "cm" => 72.0 / 2.54, "mm" => 72.0 / 25.4, "pc" => 12.0, _ => 0.75 };
    v[..at].parse::<f32>().ok().map(|x| x * k).filter(|x| x.is_finite())
}

/// What a w:drawing, w:pict or w:object holds.
pub(super) struct Art<'a> {
    pub(super) node: &'a Node,
    pub(super) rev: i32,
    pub(super) kind: ObjectKind,
    pub(super) floating: bool,
    pub(super) size: Option<(f32, f32)>,
    /// A chart of the newer kind with the picture that stands for it, which is `node`: both go back into the file.
    pub(super) both: Option<Node>,
}

impl<'a> Art<'a> {
    pub(super) fn with(self, both: Option<Node>) -> Art<'a> {
        Art { both, ..self }
    }

    pub(super) fn of(node: &'a Node, rev: i32) -> Art<'a> {
        if let Some(d) = node.children.iter().find(|c| matches!(c.name.as_str(), "wp:inline" | "wp:anchor")) {
            let uri = d.all_local("graphicData").first().and_then(|g| g.attr("uri")).unwrap_or("");
            let kind = if uri.contains("/chart") {
                ObjectKind::Chart
            } else if uri.ends_with("/diagram") {
                ObjectKind::Diagram
            } else if uri.ends_with("/picture") {
                ObjectKind::Picture
            } else {
                ObjectKind::Shape
            };
            let emu = |a: &str| d.child("wp:extent").and_then(|e| f32_of(e.attr(a))).map(|v| (v / EMU).clamp(0.0, 4000.0));
            return Art { node, rev, kind, floating: d.name == "wp:anchor", size: emu("cx").zip(emu("cy")), both: None };
        }
        let shape = node.children.iter().find(|c| c.name.starts_with("v:") && c.name != "v:shapetype");
        let style = shape.and_then(|s| s.attr("style")).unwrap_or("");
        let kind = if node.child("w:control").is_some() {
            ObjectKind::Control
        } else if node.name == "w:object" || !node.all_local("OLEObject").is_empty() {
            ObjectKind::Embedded
        } else if shape.is_some_and(|s| s.child("v:imagedata").is_some()) {
            ObjectKind::Picture
        } else {
            ObjectKind::Shape
        };
        let size = style_len(style, "width").zip(style_len(style, "height")).or_else(|| {
            let tw = |a: &str| f32_of(node.attr(a)).map(|v| v / 20.0);
            tw("w:dxaOrig").zip(tw("w:dyaOrig"))
        });
        let apart = node.name != "w:object" && style.split(';').any(|p| p.split_once(':').is_some_and(|(k, v)| k.trim() == "position" && v.trim() == "absolute"));
        Art { node, rev, kind, floating: apart, size: size.map(|(w, h)| (w.clamp(0.0, 4000.0), h.clamp(0.0, 4000.0))), both: None }
    }

    /// It is a character of the text here. A shape that floats, a picture and a text box are not.
    pub(super) fn in_text(&self) -> bool {
        match self.kind {
            ObjectKind::Chart | ObjectKind::Diagram | ObjectKind::Embedded | ObjectKind::Control => true,
            ObjectKind::Picture | ObjectKind::Field | ObjectKind::Place => false,
            ObjectKind::Shape => !self.floating && self.pictures().is_empty() && self.text().is_empty(),
        }
    }

    /// How text goes around it: 1 at the left, 2 at the right, 3 the picture is behind the text, 4 in front of it.
    pub(super) fn wrap(&self) -> i32 {
        if let Some(d) = self.node.child("wp:anchor") {
            let square = d.child("wp:wrapSquare").and_then(|w| w.attr("wrapText"));
            return if d.attr("behindDoc") == Some("1") { 3 } else if d.child("wp:wrapNone").is_some() { 4 } else if square == Some("left") { 2 } else { 1 };
        }
        let behind = self.node.children.iter().filter_map(|c| c.attr("style")).any(|s| s.split(';').any(|p| p.trim().strip_prefix("z-index:").is_some_and(|z| z.trim().starts_with('-'))));
        if behind { 3 } else if self.node.all_local("wrap").is_empty() { 4 } else { 1 }
    }

    /// The kind of a text box as the app has them (0 a box, 1 round corners, 2 an ellipse, 3 a line) and its fill.
    pub(super) fn look(&self) -> (i32, i32) {
        let geom = self.node.all("a:prstGeom").into_iter().next().and_then(|g| g.attr("prst")).unwrap_or("");
        let old = self.node.children.iter().find(|c| c.name.starts_with("v:") && c.name != "v:shapetype");
        let shape = if geom.contains("ellipse") || geom.contains("oval") || old.is_some_and(|o| o.name == "v:oval") {
            2
        } else if geom.contains("round") || old.is_some_and(|o| o.name == "v:roundrect") {
            1
        } else if geom == "line" {
            3
        } else {
            0
        };
        let fill = self.node.all("a:solidFill").into_iter().next().and_then(|f| f.child("a:srgbClr")).and_then(|c| c.attr("val")).map(hex_color);
        let old = old.filter(|o| !matches!(o.attr("filled"), Some("f" | "false"))).and_then(|o| o.attr("fillcolor")).and_then(|c| c.strip_prefix('#')).map(|c| hex_color(c.get(..6).unwrap_or(c)));
        (shape, fill.or(old).unwrap_or(0))
    }

    /// The text of its boxes, one paragraph on a line.
    pub(super) fn text(&self) -> String {
        fn boxes(n: &Node, out: &mut Vec<String>, depth: usize) {
            if n.name == "w:txbxContent" {
                out.extend(n.all("w:p").iter().map(|q| q.all("w:t").iter().map(|t| t.text.as_str()).collect::<String>()));
            } else if depth < 100 {
                n.children.iter().filter(|c| c.name != "mc:Fallback").for_each(|c| boxes(c, out, depth + 1));
            }
        }
        let mut out = Vec::new();
        boxes(self.node, &mut out, 0);
        trim(&out.join("\n")).to_string()
    }

    /// The names of its pictures in the relationships, those in its text boxes left out.
    pub(super) fn pictures(&self) -> Vec<&'a str> {
        fn go<'a>(n: &'a Node, out: &mut Vec<&'a str>, depth: usize) {
            for c in &n.children {
                match c.name.as_str() {
                    "w:txbxContent" | "mc:Fallback" => {}
                    "a:blip" => out.extend(c.attr("r:embed")),
                    "v:imagedata" => out.extend(c.attr("r:id").or_else(|| c.attr("o:relid"))),
                    _ if depth < 100 => go(c, out, depth + 1),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        go(self.node, &mut out, 0);
        out
    }

    fn name(&self) -> String {
        let doc = self.node.all("wp:docPr").into_iter().next();
        let old = || self.node.children.iter().find(|c| c.name.starts_with("v:") && c.name != "v:shapetype").and_then(|s| s.attr("alt"));
        let one = |a: &str| doc.and_then(|d| d.attr(a)).filter(|t| !t.trim().is_empty());
        one("descr").or_else(|| one("title")).or_else(old).or_else(|| one("name")).unwrap_or("").to_string()
    }
}

/// A watermark in a header, which the model has as text.
pub(super) fn is_watermark(n: &Node) -> bool {
    n.children.iter().any(|c| c.attr("id").is_some_and(|i| i.contains("WaterMark")) || !c.all("v:textpath").is_empty())
}

/// The drawings of a paragraph in their order, with the recorded change that they stand in (1 put in, 2 taken out).
pub(super) fn arts(p: &Node) -> Vec<Art<'_>> {
    fn go<'a>(n: &'a Node, rev: i32, out: &mut Vec<Art<'a>>, depth: usize) {
        for c in &n.children {
            match c.name.as_str() {
                "w:drawing" | "w:pict" | "w:object" => out.push(Art::of(c, rev)),
                "mc:Fallback" | "w:pPr" | "w:rPr" | "w:txbxContent" => {}
                _ if depth > 100 => {}
                "mc:AlternateContent" => match both_branches(c) {
                    Some(both) => out.extend(c.children[0].children.iter().filter(|n| matches!(n.name.as_str(), "w:drawing" | "w:pict" | "w:object")).map(|n| Art::of(n, rev).with(Some(both.clone())))),
                    None => go(c, rev, out, depth + 1),
                },
                "w:ins" | "w:moveTo" => go(c, 1, out, depth + 1),
                "w:del" | "w:moveFrom" => go(c, 2, out, depth + 1),
                _ => go(c, rev, out, depth + 1),
            }
        }
    }
    let mut out = Vec::new();
    go(p, 0, &mut out, 0);
    out
}

impl Source<'_> {
    /// The object of a drawing. None: its XML names something that the file does not have. `own_picture`: the picture is that of
    /// the paragraph, which holds its bytes.
    pub(super) fn object(&self, art: &Art, lists: &Lists, own_picture: bool, pieces: usize) -> Option<Arc<Object>> {
        struct Out<'b> {
            src: &'b Source<'b>,
            lists_of: &'b Lists,
            own_picture: bool,
            links: Vec<Link>,
            ids: Vec<String>,
            lists: Vec<Arc<ListShape>>,
            spaces: HashMap<String, String>,
            broken: bool,
        }
        impl Out<'_> {
            fn clean(&mut self, n: &Node, depth: usize) -> Vec<Node> {
                // Notes, comments and marks of the text around an object have their own numbers in a new file.
                const GONE: &[&str] = &["w:footnoteReference", "w:endnoteReference", "w:commentReference", "w:commentRangeStart", "w:commentRangeEnd", "w:bookmarkStart", "w:bookmarkEnd", "mc:Fallback"];
                if depth > 200 || GONE.contains(&n.name.as_str()) {
                    return Vec::new();
                }
                let newer = n.name == "mc:AlternateContent" && n.child("mc:Choice").is_some_and(|c| c.attr("Requires").is_some_and(|r| r.starts_with("cx")));
                if matches!(n.name.as_str(), "mc:AlternateContent" | "mc:Choice") && !newer {
                    return n.children.iter().flat_map(|c| self.clean(c, depth + 1)).collect();
                }
                let mut new = Node { name: n.name.clone(), ..Default::default() };
                if newer {
                    for c in &n.children {
                        let inside: Vec<Node> = c.children.iter().flat_map(|c| self.clean(c, depth + 1)).collect();
                        new.children.push(Node { name: c.name.clone(), attrs: c.attrs.iter().filter(|a| a.0 == "Requires").cloned().collect(), children: inside, ..Default::default() });
                        self.spaces.extend(c.attrs.iter().filter_map(|(k, v)| Some((k.strip_prefix("xmlns:")?.to_string(), v.clone()))));
                    }
                    return vec![new];
                }
                for (k, v) in &n.attrs {
                    if let Some(p) = k.strip_prefix("xmlns:") {
                        self.spaces.entry(p.to_string()).or_insert_with(|| v.clone());
                        continue;
                    }
                    if matches!(k.as_str(), "mc:Ignorable" | "wp14:anchorId" | "wp14:editId" | "w14:paraId" | "w14:textId" | "w14:anchorId") {
                        continue;
                    }
                    let relation = k.starts_with("r:") || k == "o:relid";
                    let v = if relation && !v.is_empty() {
                        match self.link(v, n.name == "a:blip" && k == "r:embed" || n.name == "v:imagedata") {
                            Some(i) => format!("{{rel:{i}}}"),
                            None => {
                                // A link that goes nowhere is left out; an object without its content is none.
                                self.broken |= !matches!(k.as_str(), "r:link" | "r:href") && !n.name.contains("link") && !n.name.starts_with("a:hlink");
                                continue;
                            }
                        }
                    } else if n.name == "w:numId" && k == "w:val" && v != "0" {
                        match self.lists_of.shapes.get(v) {
                            Some(s) => {
                                let at = self.lists.iter().position(|o| Arc::ptr_eq(o, s)).unwrap_or_else(|| {
                                    self.lists.push(s.clone());
                                    self.lists.len() - 1
                                });
                                format!("{{list:{at}}}")
                            }
                            None => "0".into(),
                        }
                    } else {
                        // "{rel:" of a file is text.
                        v.replace("{rel:", "{ rel:").replace("{list:", "{ list:")
                    };
                    new.attrs.push((k.clone(), v));
                }
                if n.order.is_empty() {
                    // A part that this program made.
                    new.text = n.text.clone();
                    new.children = n.children.iter().flat_map(|c| self.clean(c, depth + 1)).collect();
                }
                for item in &n.order {
                    match item {
                        xml::Item::Text(t) => {
                            let t = if t.contains('{') { t.replace("{rel:", "{ rel:").replace("{list:", "{ list:") } else { t.clone() };
                            new.text.push_str(&t);
                            new.order.push(xml::Item::Text(t));
                        }
                        xml::Item::Child(i) => {
                            for c in n.children.get(*i).map(|c| self.clean(c, depth + 1)).unwrap_or_default() {
                                new.order.push(xml::Item::Child(new.children.len()));
                                new.children.push(c);
                            }
                        }
                    }
                }
                vec![new]
            }

            fn link(&mut self, id: &str, picture: bool) -> Option<usize> {
                if let Some(i) = self.ids.iter().position(|o| o == id) {
                    return Some(i);
                }
                let mut l = self.src.link(id)?;
                if picture && self.own_picture {
                    l.to = Target::Picture;
                }
                self.ids.push(id.to_string());
                self.links.push(l);
                Some(self.links.len() - 1)
            }
        }
        let mut out = Out { src: self, lists_of: lists, own_picture, links: Vec::new(), ids: Vec::new(), lists: Vec::new(), spaces: HashMap::new(), broken: false };
        let mut node = out.clean(art.both.as_ref().unwrap_or(art.node), 0).into_iter().next()?;
        if out.broken || node.children.is_empty() {
            return None;
        }
        // The data of SmartArt names the drawing that shows it, which is a relationship of the document.
        for i in 0..out.links.len() {
            let Target::Part(p) = out.links[i].to.clone() else { continue };
            if !out.links[i].kind.ends_with("/diagramData") {
                continue;
            }
            let text = String::from_utf8_lossy(&p.bytes).into_owned();
            let Some(id) = text.split("relId=\"").nth(1).and_then(|t| t.split('"').next()).map(str::to_string) else { continue };
            let new = match out.link(&id, false) {
                Some(k) => text.replace(&format!("relId=\"{id}\""), &format!("relId=\"{{rel:{k}}}\"")),
                None => continue,
            };
            let part = Part { bytes: new.into_bytes(), names_links: true, ..(*p).clone() };
            out.links[i].to = Target::Part(Arc::new(part));
        }
        // The namespaces that it uses.
        let mut used = Vec::new();
        Self::prefixes(&node, &mut used);
        for p in used {
            let uri = namespace(&p).map(str::to_string).or_else(|| out.spaces.get(&p).cloned()).or_else(|| self.spaces.get(&p).cloned())?;
            node.attrs.push((format!("xmlns:{p}"), uri));
        }
        let mut xml = String::new();
        node.to_mixed_xml(&mut xml);
        let picture = if own_picture || art.kind == ObjectKind::Picture {
            None
        } else {
            art.pictures().first().and_then(|id| self.link(id)).and_then(|l| match l.to {
                Target::Part(p) => Some(Image::from_raw(p.bytes.clone(), 1.0).unwrap_or(Image { bytes: p.bytes.clone(), ext: String::new(), w: 0, h: 0, frac: 1.0, crop_l: 0.0, crop_t: 0.0, crop_r: 0.0, crop_b: 0.0, rotation: 0, wrap: 0 })),
                _ => None,
            })
        };
        let (w, h) = art.size.unwrap_or((0.0, 0.0));
        Some(Arc::new(Object { kind: art.kind, floating: art.floating, w, h, name: art.name(), picture, pieces, xml, links: out.links, lists: out.lists, sight: None, order: 0 }))
    }
}

/// Puts the objects of a new part back, with what they need from the package.
#[derive(Default)]
pub(super) struct Keeper {
    /// The start of the names of its relationships.
    prefix: &'static str,
    /// The header or footer that it is for, a part of the names of its parts.
    part: String,
    count: Cell<usize>,
    rels: RefCell<String>,
    /// Where each part of an object is in the new file (by its address), and the parts.
    at: RefCell<HashMap<usize, String>>,
    parts: RefCell<Vec<(String, String, Vec<u8>)>>,
    /// The numbers of the lists that text boxes use, by the address of their definition.
    lists: HashMap<usize, u32>,
    /// How many paragraphs show each object as the file had it.
    intact: HashMap<usize, usize>,
    done: RefCell<HashMap<usize, usize>>,
    /// The objects that a save made itself, which stay as long as their addresses are in use.
    pub(super) made: RefCell<Vec<Arc<Object>>>,
    /// The bookmarks without text that are written.
    names: RefCell<std::collections::HashSet<String>>,
}

fn address(o: &Arc<Object>) -> usize {
    Arc::as_ptr(o) as usize
}

/// Every paragraph, also those in tables.
pub(super) fn each_para<'a>(ps: &'a [Para], f: &mut dyn FnMut(&'a Para)) {
    for p in ps {
        f(p);
        p.table.iter().flat_map(|t| &t.rich).for_each(|(_, ps)| each_para(ps, f));
    }
}

/// What a paragraph with a picture or a text box is in the new file.
pub(super) enum Whole<'a> {
    /// As the app writes it.
    Own,
    /// The object as the file had it.
    Object(&'a Arc<Object>),
    /// Another paragraph writes the object that this is a piece of.
    Written,
}

impl Keeper {
    pub(super) fn of(prefix: &'static str, ps: &[Para], lists: HashMap<usize, u32>) -> Keeper {
        let mut intact = HashMap::new();
        each_para(ps, &mut |p| {
            if let Some(o) = p.intact() {
                *intact.entry(address(o)).or_insert(0) += 1;
            }
        });
        Keeper { prefix, intact, lists, ..Default::default() }
    }

    pub(super) fn in_part(self, name: &str) -> Keeper {
        Keeper { part: name.to_string(), ..self }
    }

    /// Whether all pieces of its object are there, so that the app writes no picture of its own for this paragraph.
    pub(super) fn whole<'a>(&self, p: &'a Para) -> Option<&'a Arc<Object>> {
        p.intact().filter(|o| self.intact.get(&address(o)).is_some_and(|n| *n > 0 && n % o.pieces.max(1) == 0))
    }

    /// The same, for the paragraph that is now written.
    pub(super) fn next<'a>(&self, p: &'a Para) -> Whole<'a> {
        let Some(o) = self.whole(p) else { return Whole::Own };
        let mut done = self.done.borrow_mut();
        let n = done.entry(address(o)).or_insert(0);
        *n += 1;
        if (*n - 1) % o.pieces.max(1) == 0 { Whole::Object(o) } else { Whole::Written }
    }

    /// A number for one more drawing.
    pub(super) fn number(&self) -> usize {
        self.count.set(self.count.get() + 1);
        20_000 + self.count.get()
    }

    /// The XML of an object, for a run. `picture`: the relationship of the picture of its paragraph.
    pub(super) fn xml(&self, o: &Object, picture: &str) -> String {
        let names: Vec<String> = o
            .links
            .iter()
            .map(|l| match &l.to {
                Target::Picture => picture.to_string(),
                _ => {
                    self.count.set(self.count.get() + 1);
                    format!("{}{}", self.prefix, self.count.get())
                }
            })
            .collect();
        let fill = |t: &str| names.iter().enumerate().fold(t.to_string(), |t, (i, n)| t.replace(&format!("{{rel:{i}}}"), n));
        for (l, name) in o.links.iter().zip(&names) {
            let (target, mode) = match &l.to {
                Target::Picture => continue,
                Target::Outside(t) => (t.clone(), " TargetMode=\"External\""),
                Target::Part(p) => (format!("/{}", self.part(p, &fill)), ""),
            };
            self.rels.borrow_mut().push_str(&format!("<Relationship Id=\"{name}\" Type=\"{}\" Target=\"{}\"{mode}/>", esc(&l.kind), esc(&target)));
        }
        let mut xml = fill(&o.xml);
        for (i, s) in o.lists.iter().enumerate() {
            xml = xml.replace(&format!("{{list:{i}}}"), &self.lists.get(&(Arc::as_ptr(s) as usize)).copied().unwrap_or(0).to_string());
        }
        // Each drawing of a file has a number of its own.
        if let Some(at) = xml.find("<wp:docPr ").map(|i| i + 10) {
            if let Some((a, b)) = xml[at..].find("id=\"").map(|i| at + i + 4).and_then(|a| xml[a..].find('"').map(|e| (a, a + e))) {
                xml.replace_range(a..b, &self.number().to_string());
            }
        }
        xml
    }

    /// Writes a part once and gives its place.
    fn part(&self, p: &Arc<Part>, fill: &dyn Fn(&str) -> String) -> String {
        let key = Arc::as_ptr(p) as usize;
        if let Some(at) = self.at.borrow().get(&key) {
            return at.clone();
        }
        let (dir, file) = p.path.rsplit_once('/').unwrap_or(("word", &p.path));
        let (stem, end) = file.rsplit_once('.').unwrap_or((file, "bin"));
        // The pictures of the app are media/image1.png and so on, and a header can have parts with the names of others.
        // The writer of presentations makes the objects of other formats.
        let dir = &dir.replacen("ppt/", "word/", 1);
        let start = if dir == "word/media" { "kept_" } else { "" };
        let more = if self.part.is_empty() { String::new() } else { format!("_{}", self.part) };
        // A part that has such a name from an earlier save keeps it.
        let stem = stem.trim_start_matches("kept_");
        let stem = stem.strip_suffix(more.as_str()).filter(|s| !s.is_empty()).unwrap_or(stem);
        let mut at = format!("{dir}/{start}{stem}{more}.{end}");
        let mut n = 1;
        while self.parts.borrow().iter().any(|q| q.0.eq_ignore_ascii_case(&at)) {
            n += 1;
            at = format!("{dir}/{start}{stem}{more}_{n}.{end}");
        }
        let bytes = if p.names_links { fill(&String::from_utf8_lossy(&p.bytes)).into_bytes() } else { p.bytes.clone() };
        self.at.borrow_mut().insert(key, at.clone());
        self.parts.borrow_mut().push((at.clone(), p.mime.clone(), bytes));
        if !p.links.is_empty() {
            let mut rels = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
            for (id, l) in &p.links {
                let (target, mode) = match &l.to {
                    Target::Picture => continue,
                    Target::Outside(t) => (t.clone(), " TargetMode=\"External\""),
                    Target::Part(q) => (format!("/{}", self.part(q, fill)), ""),
                };
                rels.push_str(&format!("<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"{mode}/>", esc(id), esc(&l.kind), esc(&target)));
            }
            rels.push_str("</Relationships>");
            let (dir, file) = at.rsplit_once('/').unwrap_or(("", &at));
            self.parts.borrow_mut().push((format!("{dir}/_rels/{file}.rels"), String::new(), rels.into_bytes()));
        }
        at
    }

    /// The shapes that go with a paragraph and do not show, as runs.
    pub(super) fn hidden(&self, p: &Para) -> String {
        p.hidden_objects()
            .map(|o| match o.kind {
                ObjectKind::Field => o.xml.clone(),
                ObjectKind::Place => {
                    let mut names = self.names.borrow_mut();
                    if !names.insert(o.name.clone()) {
                        return String::new();
                    }
                    let id = 100_000 + names.len();
                    format!("<w:bookmarkStart w:id=\"{id}\" w:name=\"{}\"/><w:bookmarkEnd w:id=\"{id}\"/>", esc(&o.name))
                }
                _ => format!("<w:r>{}</w:r>", self.xml(o, "")),
            })
            .collect()
    }

    /// The theme of the document, a relationship of its own.
    pub(super) fn theme(&self, p: &Arc<Part>) {
        let at = self.part(p, &|t| t.to_string());
        self.rels.borrow_mut().push_str(&format!("<Relationship Id=\"rIdTheme\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"/{}\"/>", esc(&at)));
    }

    pub(super) fn rels(&self) -> String {
        self.rels.borrow().clone()
    }

    /// The types of the parts, for [Content_Types].xml.
    pub(super) fn types(&self) -> String {
        self.parts.borrow().iter().filter(|p| !p.1.is_empty()).map(|(at, mime, _)| format!("<Override PartName=\"/{}\" ContentType=\"{}\"/>", esc(at), esc(mime))).collect()
    }

    pub(super) fn take_parts(&self) -> Vec<(String, Vec<u8>)> {
        self.parts.take().into_iter().map(|(at, _, bytes)| (at, bytes)).collect()
    }
}

/// The start of the relationships of the objects of the document itself.
pub(super) const KEPT: &str = "rIdKept";

/// The definitions of the lists in the text boxes of the objects of these paragraphs.
pub(super) fn lists_in(ps: &[Para]) -> Vec<Arc<ListShape>> {
    let mut out: Vec<Arc<ListShape>> = Vec::new();
    each_para(ps, &mut |p| {
        for o in p.runs.iter().filter_map(|r| r.object.as_ref()).chain(p.objects.iter().map(|h| &h.object)).chain(p.floats().iter().filter_map(|f| f.kept.as_ref())) {
            for s in &o.lists {
                if !out.iter().any(|q| Arc::ptr_eq(q, s)) {
                    out.push(s.clone());
                }
            }
        }
    });
    out
}

pub(super) fn held(object: Option<Arc<Object>>, shown: Shown) -> Option<Held> {
    object.map(|object| Held { object, shown })
}
