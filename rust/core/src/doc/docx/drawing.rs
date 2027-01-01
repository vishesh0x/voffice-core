//! The drawings of a Word file: pictures, shapes with text, groups and charts, in a line or on the page. DrawingML and the
//! older VML both become the shapes of the slides module, so that one program draws them all.
use super::*;
use crate::doc::art::{Art, Drawing, Float, Inline, Part, Spot, TextLink, Wrap};
use crate::doc::around::Side;
use crate::slides::pptx::drawing_shapes;
use std::sync::Arc;

/// A thing that a run of the file draws.
pub(super) enum Shown {
    Line(Inline),
    Page(Float),
}

const EMU: f32 = 12_700.0;
/// Shapes in the text of shapes: deeper ones are left out.
const DEEPEST: usize = 4;
/// The mark in the description of a shape that gives the number of its text.
const TEXT_NO: &str = "\u{1}text:";

fn emu(n: &Node, a: &str) -> Option<f32> {
    f32_of(n.attr(a)).map(|v| v / EMU)
}

fn node(name: &str, attrs: &[(&str, &str)], children: Vec<Node>) -> Node {
    let mut n = Node::new(name, attrs);
    n.children = children;
    n
}

fn renamed(n: &Node, name: &str) -> Node {
    Node { name: name.into(), ..n.clone() }
}

fn xfrm(name: &str, x: f32, y: f32, w: f32, h: f32) -> Node {
    let v = |f: f32| format!("{}", f.round() as i64);
    node(name, &[], vec![Node::new("a:off", &[("x", &v(x)), ("y", &v(y))]), Node::new("a:ext", &[("cx", &v(w)), ("cy", &v(h))])])
}

/// The text of one shape, with the room around it.
#[derive(Default)]
struct Words {
    paras: Vec<Para>,
    insets: [f32; 4],
    anchor: i32,
    turn: i32,
    grow: bool,
    link: Option<Arc<TextLink>>,
}

fn sized(v: f32) -> f32 {
    v.clamp(0.5, 4000.0)
}

impl<'a> Reader<'a> {
    /// What a w:drawing, w:pict or w:object shows.
    #[inline(never)]
    pub(super) fn shown(&mut self, n: &'a Node) -> Option<Shown> {
        if self.art_depth >= DEEPEST {
            return None;
        }
        self.art_depth += 1;
        let r = match first_drawing(n, 0) {
            Some(d) if matches!(d.name.as_str(), "wp:inline" | "wp:anchor") => self.drawing_ml(d),
            _ => self.vml(n),
        };
        self.art_depth -= 1;
        r
    }

    fn part_of(&self, id: Option<&str>) -> Option<&'a [u8]> {
        self.rels.get(id?).and_then(|t| part_bytes(self.z, t))
    }

    /// The paragraphs in a shape.
    fn paras_in(&mut self, n: &'a Node) -> Vec<Para> {
        let outer = (std::mem::take(&mut self.out), std::mem::take(&mut self.para_of), self.block.take(), std::mem::take(&mut self.break_next));
        let inline = self.inline.replace(None);
        // The fields and bookmarks of a box are its own.
        let codes = std::mem::replace(&mut self.codes, Codes::of(n, self.in_header, &[]));
        self.table_depth += 1;
        // This text only shows, so its own objects are drawn with it.
        let objects = std::mem::replace(&mut self.objects, true);
        for c in &n.children {
            self.walk(c, 0);
        }
        self.objects = objects;
        self.table_depth -= 1;
        self.inline.replace(inline);
        self.codes = codes;
        let ps = std::mem::take(&mut self.out);
        (self.out, self.para_of, self.block, self.break_next) = outer;
        ps
    }

    fn drawing_ml(&mut self, d: &'a Node) -> Option<Shown> {
        let extent = d.child("wp:extent")?;
        let (w, h) = (emu(extent, "cx")?, emu(extent, "cy")?);
        // A size can be a share of the page, or of a part of it.
        let (w, h) = (sized(self.share_of(d, true).unwrap_or(w)), sized(self.share_of(d, false).unwrap_or(h)));
        let doc_pr = d.child("wp:docPr");
        if doc_pr.is_some_and(not_shown) {
            return None;
        }
        let data = d.child("a:graphic")?.child("a:graphicData")?;
        let alone = data.child("pic:pic").filter(|_| data.children.len() == 1);
        let picture = alone.and_then(|p| self.picture_of(p));
        let art = match picture {
            Some(p) => Art::Picture(p),
            None => {
                let mut words = Vec::new();
                let mut tree = Node::new("p:spTree", &[]);
                for c in &data.children {
                    tree.children.extend(self.slide_node(c, Some((w * EMU, h * EMU)), &mut words, 0));
                }
                let alt = doc_pr.and_then(|p| p.attr("descr")).unwrap_or("").to_string();
                match self.shapes(&tree, w, h, words, alt) {
                    Some(a) => a,
                    // A picture that stands in the drawing without its own element.
                    None => Art::Picture(Image::from_raw(self.part_of(data.all("a:blip").first()?.attr("r:embed"))?.to_vec(), 1.0)?),
                }
            }
        };
        if d.name == "wp:inline" {
            return Some(Shown::Line(Inline { art, w, h }));
        }
        let size = (w, h);
        let simple = d.child("wp:simplePos").filter(|_| matches!(d.attr("simplePos"), Some("1" | "true")));
        let spot = |tag: &str| -> Spot {
            if let Some(s) = simple {
                return Spot { from: 0, by: emu(s, if tag == "wp:positionH" { "x" } else { "y" }).unwrap_or(0.0).clamp(-1e4, 1e4), align: 0 };
            }
            // Newer files give a share of the page here, with the place in points beside it for old programs.
            let of = |n: &'a Node| n.child(tag);
            let Some(p) = of(d).or_else(|| d.kids("mc:AlternateContent").find_map(|a| a.children.iter().find_map(of))) else { return Spot { from: 2, ..Spot::default() } };
            let place = Spot {
                from: match p.attr("relativeFrom") {
                    Some("page") => 0,
                    Some("margin") => 1,
                    Some("rightMargin" | "bottomMargin" | "outsideMargin") => 3,
                    _ => 2,
                },
                by: match p.children.iter().find(|c| c.name.ends_with("pctPosHOffset") || c.name.ends_with("pctPosVOffset")) {
                    Some(v) => {
                        let whole = self.part_of_page(p.attr("relativeFrom").unwrap_or(""), tag == "wp:positionH");
                        f32_of(Some(v.text.trim())).unwrap_or(0.0).clamp(-1e6, 1e6) / 100_000.0 * whole
                    }
                    None => p.child("wp:posOffset").and_then(|v| f32_of(Some(v.text.trim()))).unwrap_or(0.0).clamp(-1e8, 1e8) / EMU,
                },
                align: match p.child("wp:align").map(|a| a.text.trim()) {
                    Some("left" | "top" | "inside") => 1,
                    Some("center") => 2,
                    Some("right" | "bottom" | "outside") => 3,
                    _ => 0,
                },
            };
            match (p.attr("relativeFrom"), tag) {
                (Some("leftMargin" | "insideMargin"), "wp:positionH") => near_margin(place, self.looks.page.left, size.0),
                (Some("topMargin" | "insideMargin"), _) => near_margin(place, self.looks.page.top, size.1),
                _ => place,
            }
        };
        let wrap = if d.child("wp:wrapTopAndBottom").is_some() {
            Wrap::TopBottom
        } else if ["wp:wrapSquare", "wp:wrapTight", "wp:wrapThrough"].iter().any(|w| d.child(w).is_some()) {
            Wrap::Square
        } else {
            Wrap::None
        };
        let side = side_of(d.children.iter().find(|c| matches!(c.name.as_str(), "wp:wrapSquare" | "wp:wrapTight" | "wp:wrapThrough")).and_then(|w| w.attr("wrapText")));
        let room = ["distL", "distT", "distR", "distB"].map(|a| emu(d, a).unwrap_or(0.0).clamp(0.0, 400.0));
        Some(Shown::Page(Float { art, w, h, x: spot("wp:positionH"), y: spot("wp:positionV"), behind: (wrap == Wrap::None || d.child("wp:wrapThrough").is_some()) && matches!(d.attr("behindDoc"), Some("1" | "true")), wrap, side, room, kept: None }))
    }

    /// The width or the height of a drawing that is a share of the page or of a part of it.
    fn share_of(&self, d: &Node, across: bool) -> Option<f32> {
        let (tag, value) = if across { ("wp14:sizeRelH", "wp14:pctWidth") } else { ("wp14:sizeRelV", "wp14:pctHeight") };
        let n = d.child(tag)?;
        let share = f32_of(Some(n.child(value)?.text.trim())).filter(|v| *v > 0.0)? / 100_000.0;
        Some(share.min(10.0) * self.part_of_page(n.attr("relativeFrom").unwrap_or("page"), across))
    }

    /// How wide or high the page or a part of it is.
    fn part_of_page(&self, name: &str, across: bool) -> f32 {
        let page = &self.looks.page;
        let (all, near, far) = if across { (page.w, page.left, page.right) } else { (page.h, page.top, page.bottom) };
        match name {
            "page" => all,
            "leftMargin" | "topMargin" | "insideMargin" | "left-margin-area" | "top-margin-area" | "inner-margin-area" => near,
            "rightMargin" | "bottomMargin" | "outsideMargin" | "right-margin-area" | "bottom-margin-area" | "outer-margin-area" => far,
            _ => all - near - far,
        }
    }

    /// The picture of a pic:pic whose data can be shown as it is. Its outline and its own shape need [`Self::shapes`].
    fn picture_of(&self, p: &Node) -> Option<Image> {
        let fill = blip_fill(p)?;
        let blip = fill.child("a:blip")?;
        // A picture with other colours, or that one can see through, is drawn as a shape.
        if blip.children.iter().any(|c| matches!(c.name.as_str(), "a:lum" | "a:grayscl" | "a:biLevel" | "a:duotone" | "a:clrChange" | "a:alphaModFix")) {
            return None;
        }
        let bytes = self.part_of(blip.attr("r:embed"))?;
        let mut pic = Image::from_raw(bytes.to_vec(), 1.0)?;
        if let Some(sr) = fill.child("a:srcRect") {
            let f = |a: &str| (f32_of(sr.attr(a)).unwrap_or(0.0) / 100_000.0).clamp(0.0, 0.9);
            (pic.crop_l, pic.crop_t, pic.crop_r, pic.crop_b) = (f("l"), f("t"), f("r"), f("b"));
        }
        let pr = p.child("pic:spPr");
        let x = pr.and_then(|p| p.child("a:xfrm"));
        let odd = pr.is_some_and(|p| {
            p.child("a:prstGeom").and_then(|g| g.attr("prst")).is_some_and(|g| g != "rect") || p.child("a:custGeom").is_some() || p.child("a:ln").is_some_and(|l| l.child("a:noFill").is_none() && !l.children.is_empty())
        }) || x.is_some_and(|x| ["rot", "flipH", "flipV"].iter().any(|a| !matches!(x.attr(a), None | Some("0" | "false"))));
        (!odd).then_some(pic)
    }

    /// A shape of a Word drawing under the names of a slide. `alone`: the shape is the whole drawing, and this is its size.
    fn slide_node(&mut self, n: &'a Node, alone: Option<(f32, f32)>, words: &mut Vec<Words>, depth: usize) -> Option<Node> {
        if depth > 12 {
            return None;
        }
        // A drawing of one shape starts at its corner.
        let placed = |pr: &Node, name: &str| -> Node {
            let mut pr = renamed(pr, name);
            if let Some((w, h)) = alone {
                match pr.children.iter_mut().find(|c| c.name == "a:xfrm") {
                    Some(x) => {
                        for c in x.children.iter_mut().filter(|c| c.name == "a:off") {
                            c.attrs = vec![("x".into(), "0".into()), ("y".into(), "0".into())];
                        }
                    }
                    None => pr.children.insert(0, xfrm("a:xfrm", 0.0, 0.0, w, h)),
                }
            }
            pr
        };
        match n.name.as_str() {
            "wps:wsp" => {
                let text = n.child("wps:txbx").and_then(|t| t.child("w:txbxContent"));
                // The text of a box can go on in others, which have the number of the first one and their place after it.
                let goes_on = n.child("wps:linkedTxbx");
                let link = goes_on.or(n.child("wps:txbx")).and_then(|t| {
                    let (id, seq) = (t.attr("id")?, goes_on.and_then(|l| l.attr("seq")).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0));
                    let name = |k: u32| format!("{id}.{k}");
                    Some(Arc::new(TextLink { name: name(seq), next: Some(name(seq.saturating_add(1))) }))
                });
                let descr = match text.map(Some).or(goes_on.map(|_| None)) {
                    Some(t) => {
                        let body = n.child("wps:bodyPr");
                        let inset = |a: &str, usual: f32| body.and_then(|b| emu(b, a)).unwrap_or(usual).clamp(0.0, 400.0);
                        let paras = t.map_or_else(Vec::new, |t| self.paras_in(t));
                        words.push(Words {
                            grow: body.is_some_and(|b| b.child("a:spAutoFit").is_some()),
                            link,
                            paras,
                            insets: [inset("lIns", 7.2), inset("tIns", 3.6), inset("rIns", 7.2), inset("bIns", 3.6)],
                            anchor: match body.and_then(|b| b.attr("anchor")) { Some("ctr") => 1, Some("b") => 2, _ => 0 },
                            turn: match body.and_then(|b| b.attr("vert")) { Some("vert" | "eaVert") => 90, Some("vert270") => 270, _ => 0 },
                        });
                        format!("{TEXT_NO}{}", words.len() - 1)
                    }
                    None => String::new(),
                };
                let mut kids = vec![node("p:nvSpPr", &[], vec![Node::new("p:cNvPr", &[("id", "1"), ("descr", &descr)])]), placed(n.child("wps:spPr")?, "p:spPr")];
                kids.extend(n.child("wps:style").map(|s| renamed(s, "p:style")));
                Some(node("p:sp", &[], kids))
            }
            "pic:pic" => {
                let mut kids: Vec<Node> = blip_fill(n).map(|b| renamed(b, "p:blipFill")).into_iter().collect();
                kids.push(placed(n.child("pic:spPr")?, "p:spPr"));
                Some(node("p:pic", &[], kids))
            }
            "wpg:wgp" | "wpg:grpSp" | "wpc:wpc" | "lc:lockedCanvas" => {
                let mut kids: Vec<Node> = n.child("wpg:grpSpPr").map(|p| {
                    let mut pr = placed(p, "p:grpSpPr");
                    // The box of a group that says none is that of its shapes.
                    if let (Some((w, h)), Some(x)) = (alone, pr.children.iter_mut().find(|c| c.name == "a:xfrm")) {
                        if x.child("a:chExt").is_none() && x.child("a:ext").is_none() {
                            *x = xfrm("a:xfrm", 0.0, 0.0, w, h);
                        }
                    }
                    pr
                }).into_iter().collect();
                kids.extend(alone.filter(|_| n.name == "wpc:wpc").and_then(|size| canvas_back(n, size)));
                for c in &n.children {
                    kids.extend(self.slide_node(c, None, words, depth + 1));
                }
                Some(node("p:grpSp", &[], kids))
            }
            // A diagram (SmartArt).
            "c:chart" | "dgm:relIds" => {
                let (w, h) = alone?;
                let data = node("a:graphicData", &[], vec![n.clone()]);
                Some(node("p:graphicFrame", &[], vec![xfrm("p:xfrm", 0.0, 0.0, w, h), node("a:graphic", &[], vec![data])]))
            }
            "wpg:graphicFrame" => {
                let mut kids: Vec<Node> = n.child("wpg:xfrm").map(|x| renamed(x, "p:xfrm")).into_iter().collect();
                kids.extend(n.child("a:graphic").cloned());
                Some(node("p:graphicFrame", &[], kids))
            }
            "mc:AlternateContent" | "mc:Choice" => {
                let kids: Vec<Node> = n.children.iter().filter_map(|c| self.slide_node(c, alone, words, depth + 1)).collect();
                match kids.len() {
                    0 => None,
                    1 => kids.into_iter().next(),
                    _ => Some(node("p:grpSp", &[], kids)),
                }
            }
            _ => None,
        }
    }

    /// The shapes of a tree of slide names, with the pictures, charts and colours that they use.
    fn shapes(&self, tree: &Node, w: f32, h: f32, mut words: Vec<Words>, alt: String) -> Option<Art> {
        // The parts that the drawing names, and the theme.
        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        let mut rels = String::from("<Relationships>");
        fn ids<'n>(n: &'n Node, out: &mut Vec<&'n str>, depth: usize) {
            if depth < 400 {
                out.extend(n.attrs.iter().filter(|(k, _)| k == "r:embed" || k == "r:id" || k == "r:dm" || k == "r:cs").map(|(_, v)| v.as_str()));
                n.children.iter().for_each(|c| ids(c, out, depth + 1));
            }
        }
        let mut named = Vec::new();
        ids(tree, &mut named, 0);
        named.sort_unstable();
        named.dedup();
        // The drawing that Word saved of a diagram: its data has the name of that.
        let diagrams: Vec<String> = named.iter().filter_map(|id| self.part_of(Some(id))).filter(|b| b.len() < 50_000_000 && b.windows(12).any(|w| w == b"dataModelExt")).filter_map(|b| parse_part(b).ok()?.all_local("dataModelExt").first()?.attr("relId").map(str::to_string)).collect();
        for (k, id) in diagrams.iter().enumerate() {
            let Some(bytes) = self.part_of(Some(id)) else { continue };
            entries.push((format!("word/g{k}"), bytes.to_vec()));
            rels.push_str(&format!("<Relationship Id=\"{}\" Type=\"/diagramDrawing\" Target=\"g{k}\"/>", esc(id)));
            // The pictures in it are its own.
            let path = self.rels.get(id.as_str()).map(|t| path_from("word", t)).unwrap_or_default();
            let (dir, name) = path.rsplit_once('/').unwrap_or(("", &path));
            let Some(own) = self.z.get(&format!("{dir}/_rels/{name}.rels")).and_then(|b| parse_part(b).ok()) else { continue };
            let mut of = String::from("<Relationships>");
            for (n, r) in own.all("Relationship").into_iter().enumerate() {
                let (Some(rid), Some(t)) = (r.attr("Id"), r.attr("Target")) else { continue };
                if let Some(b) = self.z.get(&path_from(dir, t)) {
                    entries.push((format!("word/g{k}p{n}"), b.clone()));
                    of.push_str(&format!("<Relationship Id=\"{}\" Type=\"/x\" Target=\"g{k}p{n}\"/>", esc(rid)));
                }
            }
            entries.push((format!("word/_rels/g{k}.rels"), (of + "</Relationships>").into_bytes()));
        }
        for (k, id) in named.into_iter().enumerate() {
            if let Some(bytes) = self.part_of(Some(id)) {
                // A picture that Windows drew with commands often has a bitmap in it.
                let bytes = if Image::from_raw(bytes.to_vec(), 1.0).is_some() || bytes.starts_with(b"<") { bytes.to_vec() } else { crate::slides::metafile::embedded_bitmap(bytes).unwrap_or_else(|| bytes.to_vec()) };
                entries.push((format!("word/a{k}"), bytes));
                rels.push_str(&format!("<Relationship Id=\"{}\" Type=\"/x\" Target=\"a{k}\"/>", esc(id)));
            }
        }
        if let Some(t) = self.z.get("word/theme/theme1.xml") {
            entries.push(("word/theme".into(), t.to_vec()));
            rels.push_str("<Relationship Id=\"\u{1}theme\" Type=\"/theme\" Target=\"theme\"/>");
        }
        rels.push_str("</Relationships>");
        entries.push(("word/_rels/d.xml.rels".into(), rels.into_bytes()));
        let parts: Vec<Part> = drawing_shapes(&entries, "word/d.xml", tree, w * EMU, h * EMU)
            .into_iter()
            .map(|mut shape| {
                let no = shape.alt_text.take_if(|t| t.starts_with(TEXT_NO)).and_then(|t| t[TEXT_NO.len()..].parse::<usize>().ok());
                let t = no.and_then(|k| words.get_mut(k)).map(std::mem::take).unwrap_or_default();
                Part { shape, text: t.paras, insets: t.insets, anchor: t.anchor, turn: t.turn, grow: t.grow, link: t.link }
            })
            .collect();
        if parts.is_empty() {
            return None;
        }
        Some(Art::Shapes(Arc::new(Drawing { parts, alt, control: None })))
    }

    // -------------------------------------------------------------- the older form

    fn vml(&mut self, n: &'a Node) -> Option<Shown> {
        let types: HashMap<&str, &Node> = n.kids("v:shapetype").filter_map(|t| Some((t.attr("id")?, t))).collect();
        let top = n.children.iter().find(|c| is_vml(c))?;
        let style = Style::of(top);
        if style.get("visibility") == Some("hidden") {
            return None;
        }
        let real_line = top.name == "v:line";
        let line = real_line;
        let (from, to) = (pair(top.attr("from")), pair(top.attr("to")));
        // A connector is a shape that can have no height.
        let line = line || top.attr("type").is_some_and(|t| t.trim_end_matches(|c: char| c.is_ascii_digit()).ends_with("_t") && matches!(t.rsplit("_t").next(), Some("20" | "32")));
        let (mut w, mut h) = (style.len("width").unwrap_or(0.0), style.len("height").unwrap_or(0.0));
        let (mut x, mut y) = (style.len("margin-left").or(style.len("left")).unwrap_or(0.0), style.len("margin-top").or(style.len("top")).unwrap_or(0.0));
        if real_line {
            (x, y) = (x + from.0.min(to.0), y + from.1.min(to.1));
            (w, h) = ((from.0 - to.0).abs(), (from.1 - to.1).abs());
        }
        if (w <= 0.0 && h <= 0.0) || (!line && (w <= 0.0 || h <= 0.0)) {
            return None;
        }
        // The size can be a share of the page, in tenths of a percent.
        let share = |axis: &str, across: bool| {
            let v = style.get(&format!("mso-{axis}-percent")).and_then(|v| f32_of(Some(v))).filter(|v| *v > 0.0)?;
            Some((v / 1000.0).min(10.0) * self.part_of_page(style.get(&format!("mso-{axis}-relative")).unwrap_or("margin"), across))
        };
        let (w, h) = (sized(share("width", true).unwrap_or(w)), sized(share("height", false).unwrap_or(h)));
        let mut words = Vec::new();
        let kids: Vec<Node> = self.vml_node(top, &types, Boxed { x: 0.0, y: 0.0, w, h }, &mut words, 0);
        let picture = match kids.as_slice() {
            [p] if p.name == "p:pic" => {
                let fill = p.child("p:blipFill");
                let crop = fill.and_then(|f| f.child("a:srcRect")).is_some();
                fill.filter(|_| !crop).and_then(|f| f.child("a:blip")).filter(|b| b.children.is_empty()).and_then(|b| self.part_of(b.attr("r:embed"))).and_then(|b| Image::from_raw(b.to_vec(), 1.0))
            }
            _ => None,
        };
        // The picture of an ActiveX control is made of commands of Windows; its data say how it looks.
        let data = n.child("w:control").and_then(|c| self.source.link(c.attr("r:id")?)).map(|l| l.to);
        let control = if let Some(crate::doc::object::Target::Part(p)) = &data { crate::macros::dialog::of_active_x(p).and_then(|c| crate::sheet_controls::of_active(&c)) } else { None };
        let art = match (control, picture) {
            (Some(c), _) => Art::Shapes(Arc::new(crate::doc::art::of_control(&c, w, h))),
            (_, Some(p)) => Art::Picture(p),
            _ => {
                let mut tree = Node::new("p:spTree", &[]);
                tree.children = kids;
                self.shapes(&tree, w, h, words, top.attr("alt").unwrap_or("").to_string())?
            }
        };
        if !matches!(style.get("position"), Some("absolute")) {
            return Some(Shown::Line(Inline { art, w, h }));
        }
        let spot = |axis: &str, by: f32| {
            let from = style.get(&format!("mso-position-{axis}-relative"));
            let place = Spot {
            from: match from {
                Some("page") => 0,
                Some("margin") => 1,
                Some("right-margin-area" | "bottom-margin-area" | "outer-margin-area") => 3,
                _ => 2,
            },
            by,
            align: match style.get(&format!("mso-position-{axis}")) {
                Some("left" | "top" | "inside") => 1,
                Some("center") => 2,
                Some("right" | "bottom" | "outside") => 3,
                _ => 0,
            },
            };
            match (from, axis) {
                (Some("left-margin-area" | "inner-margin-area"), "horizontal") => near_margin(place, self.looks.page.left, w),
                (Some("top-margin-area" | "inner-margin-area"), _) => near_margin(place, self.looks.page.top, h),
                _ => place,
            }
        };
        let wrap = match top.child("w10:wrap").and_then(|w| w.attr("type")) {
            Some("topAndBottom") => Wrap::TopBottom,
            Some("square" | "tight" | "through") => Wrap::Square,
            _ => Wrap::None,
        };
        let side = side_of(top.child("w10:wrap").and_then(|w| w.attr("side")));
        let far = |k: &str, usual: f32| style.len(k).unwrap_or(usual).clamp(0.0, 400.0);
        let room = [far("mso-wrap-distance-left", 9.0), far("mso-wrap-distance-top", 0.0), far("mso-wrap-distance-right", 9.0), far("mso-wrap-distance-bottom", 0.0)];
        let behind = wrap == Wrap::None && style.get("z-index").is_some_and(|z| z.starts_with('-'));
        Some(Shown::Page(Float { art, w, h, x: spot("horizontal", x), y: spot("vertical", y), behind, wrap, side, room, kept: None }))
    }

    /// A VML shape in its box (points from the corner of the drawing) under the names of a slide.
    fn vml_node(&mut self, n: &'a Node, types: &HashMap<&str, &'a Node>, b: Boxed, words: &mut Vec<Words>, depth: usize) -> Vec<Node> {
        if depth > 12 {
            return Vec::new();
        }
        let style = Style::of(n);
        if n.name == "v:group" {
            let (ox, oy) = pair(n.attr("coordorigin"));
            let (sw, sh) = n.attr("coordsize").map_or((1000.0, 1000.0), |s| pair(Some(s)));
            let (kx, ky) = (b.w / if sw > 0.0 { sw } else { 1000.0 }, b.h / if sh > 0.0 { sh } else { 1000.0 });
            let types: HashMap<&str, &Node> = types.iter().map(|(k, v)| (*k, *v)).chain(n.kids("v:shapetype").filter_map(|t| Some((t.attr("id")?, t)))).collect();
            return n
                .children
                .iter()
                .filter(|c| is_vml(c))
                .flat_map(|c| {
                    let s = Style::of(c);
                    let v = |a: &str| s.get(a).and_then(|v| f32_of(Some(v.trim_end_matches("pt")))).unwrap_or(0.0);
                    let inner = if c.name == "v:line" {
                        let (f, t) = (pair(c.attr("from")), pair(c.attr("to")));
                        [f.0.min(t.0), f.1.min(t.1), (f.0 - t.0).abs(), (f.1 - t.1).abs()]
                    } else {
                        [v("left"), v("top"), v("width"), v("height")]
                    };
                    self.vml_node(c, &types, Boxed { x: b.x + (inner[0] - ox) * kx, y: b.y + (inner[1] - oy) * ky, w: inner[2] * kx, h: inner[3] * ky }, words, depth + 1)
                })
                .collect();
        }
        let kind = n.attr("type").map(|t| t.trim_start_matches('#')).and_then(|t| types.get(t).copied());
        // What the shape says, else its type.
        let say = |a: &str| n.attr(a).or_else(|| kind.and_then(|k| k.attr(a)));
        let no = |a: &str| matches!(say(a), Some("f" | "false" | "0"));
        let number = kind.and_then(|k| k.attr("o:spt")).or_else(|| n.attr("type").and_then(|t| t.rsplit("_t").next())).and_then(|t| f32_of(Some(t))).unwrap_or(0.0) as i32;
        let mut frame = xfrm("a:xfrm", b.x * EMU, b.y * EMU, b.w.max(0.0) * EMU, b.h.max(0.0) * EMU);
        if let Some(r) = style.get("rotation").and_then(|r| if let Some(f) = r.strip_suffix("fd") { f32_of(Some(f)).map(|v| v / 65536.0) } else { f32_of(Some(r)) }) {
            frame.attrs.push(("rot".into(), format!("{}", (f64::from(r) * 60000.0) as i64)));
        }
        let flip = style.get("flip").unwrap_or("");
        let slope = n.name == "v:line" && {
            let (f, t) = (pair(n.attr("from")), pair(n.attr("to")));
            (f.0 <= t.0) != (f.1 <= t.1)
        };
        for (c, a) in [('x', "flipH"), ('y', "flipV")] {
            if flip.contains(c) || (c == 'y' && slope) {
                frame.attrs.push((a.into(), "1".into()));
            }
        }
        if let Some(im) = n.child("v:imagedata") {
            let Some(id) = im.attr("r:id") else { return Vec::new() };
            let share = |a: &str| im.attr(a).and_then(|v| if let Some(f) = v.strip_suffix('f') { f32_of(Some(f)).map(|v| v / 65536.0) } else { f32_of(Some(v)) });
            let cut = |a: &str| share(a).unwrap_or(0.0);
            let mut blip = Node::new("a:blip", &[("r:embed", id)]);
            let on = |a: &str| matches!(im.attr(a), Some("t" | "true" | "1"));
            if on("grayscale") {
                blip.children.push(Node::new(if on("bilevel") { "a:biLevel" } else { "a:grayscl" }, &[("thresh", "50000")]));
            }
            // The steepness of the colours and their shift, as Word has them for a picture behind the text.
            let (gain, black) = (share("gain").unwrap_or(1.0).max(0.0), share("blacklevel").unwrap_or(0.0));
            let contrast = if gain <= 1.0 { gain - 1.0 } else { 1.0 - 1.0 / gain };
            if contrast != 0.0 || black != 0.0 {
                let part = |v: f32| format!("{}", (v.clamp(-1.0, 1.0) * 100_000.0).round() as i64);
                blip.children.push(Node::new("a:lum", &[("bright", &part(black * 2.0)), ("contrast", &part(contrast))]));
            }
            let mut fill = node("p:blipFill", &[], vec![blip]);
            let cuts = [("l", "cropleft"), ("t", "croptop"), ("r", "cropright"), ("b", "cropbottom")].map(|(k, a)| (k, format!("{}", (cut(a) * 100_000.0) as i64)));
            if cuts.iter().any(|c| c.1 != "0") {
                fill.children.push(Node::new("a:srcRect", &cuts.iter().map(|(k, v)| (*k, v.as_str())).collect::<Vec<_>>()));
            }
            let mut pr = node("p:spPr", &[], vec![frame]);
            if !no("stroked") && n.attr("stroked").is_some() {
                pr.children.extend(stroke(n, &say));
            }
            return vec![node("p:pic", &[], vec![fill, pr])];
        }
        // The frame of a picture or of a canvas, without a picture.
        if number == 75 && n.child("v:textbox").is_none() {
            return Vec::new();
        }
        let mut pr = node("p:spPr", &[], vec![frame]);
        let word_art = n.child("v:textpath").or_else(|| kind.and_then(|k| k.child("v:textpath")).filter(|_| n.child("v:textpath").is_some()));
        let fill = say("fillcolor").and_then(color).unwrap_or(0xFF_FFFF);
        let mut descr = String::new();
        if let Some(t) = word_art {
            // The letters fill the box. A watermark is read on its own.
            let text = t.attr("string").unwrap_or("").to_string();
            if self.in_header || trim(&text).is_empty() {
                return Vec::new();
            }
            pr.children.push(preset("rect"));
            pr.children.push(Node::new("a:noFill", &[]));
            // The letters never go on to a next line by themselves.
            let text = text.trim().replace(' ', "\u{A0}");
            let lines: Vec<&str> = text.lines().collect();
            // Letters from white to a colour have that colour, so that they show.
            let to = n.child("v:fill").and_then(|f| f.attr("color2")).and_then(color);
            let fill = if fill == 0xFF_FFFF { to.unwrap_or(fill) } else { fill };
            let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(1).max(1) as f32;
            let size = (b.h / lines.len().max(1) as f32 / 1.2).min(b.w / longest / 0.5).clamp(1.0, 400.0);
            let own = Style::text(t.attr("style").unwrap_or(""));
            let font = own.get("font-family").map(|f| f.trim_matches(['"', '\'']).to_string()).filter(|f| !f.is_empty());
            let on = |k: &str, v: &str| own.get(k) == Some(v);
            let paras = lines
                .iter()
                .map(|l| {
                    let r = Run { text: l.to_string(), size, color: (0xFF00_0000u32 | fill) as i32, font: font.clone(), b: on("font-weight", "bold"), i: on("font-style", "italic"), ..Run::default() };
                    let mut p = Para::new(PStyle::Body, vec![r]);
                    (p.align, p.before, p.after, p.line) = (1, Some(0.0), Some(0.0), Some(1.0));
                    p
                })
                .collect();
            words.push(Words { paras, anchor: 1, ..Words::default() });
            descr = format!("{TEXT_NO}{}", words.len() - 1);
        } else {
            let path = n.attr("path").or_else(|| kind.and_then(|k| k.attr("path")).filter(|_| shape_name(number).is_none()));
            let own = path.filter(|_| n.name == "v:shape").and_then(|p| outline(p, pair(say("coordsize").or(Some("21600,21600"))), pair(say("coordorigin"))));
            match (n.name.as_str(), own) {
                (_, Some(g)) => pr.children.push(g),
                ("v:roundrect", _) => pr.children.push(preset("roundRect")),
                ("v:oval", _) => pr.children.push(preset("ellipse")),
                ("v:line", _) => pr.children.push(preset("line")),
                _ => pr.children.push(preset(shape_name(number).unwrap_or("rect"))),
            }
            let open = n.name == "v:line" || matches!(number, 20 | 32..=40);
            if no("filled") || open {
                pr.children.push(Node::new("a:noFill", &[]));
            } else {
                pr.children.push(filled(n, fill));
            }
            pr.children.push(if no("stroked") { node("a:ln", &[], vec![Node::new("a:noFill", &[])]) } else { stroke(n, &say).unwrap_or_default() });
            if let Some(t) = n.child("v:textbox") {
                if let Some(c) = t.child("w:txbxContent") {
                    let mut insets = [7.2, 3.6, 7.2, 3.6];
                    for (k, v) in t.attr("inset").unwrap_or("").split(',').take(4).enumerate() {
                        if let Some(v) = length(v) {
                            insets[k] = v.clamp(0.0, 400.0);
                        }
                    }
                    let own = Style::text(t.attr("style").unwrap_or(""));
                    let turn = if own.get("layout-flow") == Some("vertical") { if own.get("mso-layout-flow-alt") == Some("bottom-to-top") { 270 } else { 90 } } else { 0 };
                    let paras = self.paras_in(c);
                    let name = |v: &str| v.trim_start_matches('#').to_string();
                    let next = own.get("mso-next-textbox").map(name);
                    let link = n.attr("id").map(name).map(|name| Arc::new(TextLink { next: next.filter(|n| *n != name), name }));
                    let grow = matches!(own.get("mso-fit-shape-to-text"), Some("t" | "true"));
                    let anchor = match style.get("v-text-anchor") { Some("middle" | "middle-center") => 1, Some("bottom" | "bottom-center") => 2, _ => 0 };
                    words.push(Words { paras, insets, anchor, turn, grow, link });
                    descr = format!("{TEXT_NO}{}", words.len() - 1);
                }
            }
        }
        vec![node("p:sp", &[], vec![node("p:nvSpPr", &[], vec![Node::new("p:cNvPr", &[("id", "1"), ("descr", &descr)])]), pr])]
    }
}

/// The picture of a pic:pic. Word for the Mac puts it in an mc:AlternateContent.
fn blip_fill(p: &Node) -> Option<&Node> {
    p.child("pic:blipFill").or_else(|| p.child("mc:AlternateContent")?.children.iter().find_map(|c| c.child("pic:blipFill")))
}

#[derive(Clone, Copy)]
struct Boxed {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// The first drawing in an element: a wp:inline or a wp:anchor, or a shape of the older form. What stands in the text of a shape
/// is not looked at.
fn first_drawing(n: &Node, depth: usize) -> Option<&Node> {
    if depth > 12 {
        return None;
    }
    n.children.iter().find_map(|c| if is_vml(c) || matches!(c.name.as_str(), "wp:inline" | "wp:anchor") { Some(c) } else { first_drawing(c, depth + 1) })
}

/// A place that counts from the margin at the near side of the page, which starts at the edge of the page and is `room` wide.
/// Where the text stands beside an object.
fn side_of(name: Option<&str>) -> Side {
    match name {
        Some("left") => Side::Left,
        Some("right") => Side::Right,
        Some("largest") => Side::Larger,
        _ => Side::Both,
    }
}

fn near_margin(s: Spot, room: f32, size: f32) -> Spot {
    let by = match s.align {
        2 => (room - size) / 2.0,
        3 => room - size,
        1 => 0.0,
        _ => s.by,
    };
    Spot { from: 0, by, align: 0 }
}

/// The background and the line of a drawing canvas, as the first shape on it.
fn canvas_back(n: &Node, (w, h): (f32, f32)) -> Option<Node> {
    let fill = n.child("wpc:bg").and_then(|b| b.children.iter().find(|c| c.name.ends_with("Fill") && c.name != "a:noFill")).cloned();
    let line = n.child("wpc:whole").and_then(|b| b.child("a:ln")).filter(|l| l.child("a:noFill").is_none() && !l.children.is_empty()).cloned();
    if fill.is_none() && line.is_none() {
        return None;
    }
    let kids = vec![xfrm("a:xfrm", 0.0, 0.0, w, h), preset("rect"), fill.unwrap_or_else(|| Node::new("a:noFill", &[])), line.unwrap_or_else(|| node("a:ln", &[], vec![Node::new("a:noFill", &[])]))];
    Some(node("p:sp", &[], vec![node("p:nvSpPr", &[], vec![Node::new("p:cNvPr", &[("id", "1")])]), node("p:spPr", &[], kids)]))
}

fn is_vml(n: &Node) -> bool {
    matches!(n.name.as_str(), "v:shape" | "v:rect" | "v:roundrect" | "v:oval" | "v:line" | "v:group" | "v:polyline" | "v:image")
}

fn preset(name: &str) -> Node {
    Node::new("a:prstGeom", &[("prst", name)])
}

/// The style attribute of a VML element.
struct Style(Vec<(String, String)>);

impl Style {
    fn of(n: &Node) -> Style {
        Style::text(n.attr("style").unwrap_or(""))
    }
    fn text(s: &str) -> Style {
        Style(s.split(';').filter_map(|p| p.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect())
    }
    fn get(&self, k: &str) -> Option<&str> {
        self.0.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    fn len(&self, k: &str) -> Option<f32> {
        self.get(k).and_then(length)
    }
}

/// A length of VML in points. A number without a unit is in pixels.
fn length(v: &str) -> Option<f32> {
    let v = v.trim();
    let units = [("pt", 1.0), ("in", 72.0), ("cm", 28.346), ("mm", 2.8346), ("px", 0.75), ("pc", 12.0), ("emu", 1.0 / EMU), ("pi", 12.0)];
    let (n, k) = units.iter().find_map(|(u, k)| v.strip_suffix(u).map(|n| (n, *k))).unwrap_or((v, 0.75));
    f32_of(Some(n.trim())).map(|x| (x * k).clamp(-1e5, 1e5))
}

/// Two numbers or lengths with a comma between them.
fn pair(v: Option<&str>) -> (f32, f32) {
    let mut it = v.unwrap_or("").split([',', ' ']).map(|p| {
        let p = p.trim();
        f32_of(Some(p)).or_else(|| length(p)).unwrap_or(0.0)
    });
    (it.next().unwrap_or(0.0), it.next().unwrap_or(0.0))
}

/// A colour of VML ("#4472c4 [3204]", "red", "window") as RRGGBB.
fn color(v: &str) -> Option<u32> {
    let v = v.split([' ', '[']).next()?.trim();
    if let Some(h) = v.strip_prefix('#') {
        let h: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
        return u32::from_str_radix(&h, 16).ok().filter(|_| h.len() == 6);
    }
    Some(match v.to_ascii_lowercase().as_str() {
        "black" | "windowtext" => 0,
        "white" | "window" => 0xFF_FFFF,
        "red" => 0xFF_0000,
        "green" => 0x00_8000,
        "lime" => 0x00_FF00,
        "blue" => 0x00_00FF,
        "yellow" => 0xFF_FF00,
        "navy" => 0x00_0080,
        "maroon" => 0x80_0000,
        "olive" => 0x80_8000,
        "purple" => 0x80_0080,
        "teal" => 0x00_8080,
        "aqua" => 0x00_FFFF,
        "fuchsia" => 0xFF_00FF,
        "gray" | "grey" => 0x80_8080,
        "silver" => 0xC0_C0C0,
        "orange" => 0xFF_A500,
        _ => return None,
    })
}

fn solid(c: u32) -> Node {
    node("a:solidFill", &[], vec![Node::new("a:srgbClr", &[("val", &format!("{c:06X}"))])])
}

fn filled(n: &Node, c: u32) -> Node {
    let f = n.child("v:fill");
    let second = f.and_then(|f| f.attr("color2")).and_then(color);
    match (f.and_then(|f| f.attr("type")), second) {
        (Some("gradient" | "gradientRadial"), Some(to)) => {
            let stop = |p: &str, c: u32| node("a:gs", &[("pos", p)], vec![Node::new("a:srgbClr", &[("val", &format!("{c:06X}"))])]);
            node("a:gradFill", &[], vec![node("a:gsLst", &[], vec![stop("0", c), stop("100000", to)]), Node::new("a:lin", &[("ang", "5400000"), ("scaled", "0")])])
        }
        _ => {
            let mut s = solid(c);
            if let Some(o) = f.and_then(|f| f.attr("opacity")).and_then(|o| if let Some(v) = o.strip_suffix('f') { f32_of(Some(v)).map(|v| v / 65536.0) } else { f32_of(Some(o)) }).filter(|o| *o < 1.0) {
                s.children[0].children.push(Node::new("a:alpha", &[("val", &format!("{}", (o.max(0.0) * 100_000.0) as i64))]));
            }
            s
        }
    }
}

fn stroke<'n>(n: &Node, say: &dyn Fn(&str) -> Option<&'n str>) -> Option<Node> {
    let c = say("strokecolor").and_then(color).unwrap_or(0);
    let w = say("strokeweight").and_then(length).unwrap_or(0.75).clamp(0.0, 100.0);
    let mut kids = vec![solid(c)];
    let s = n.child("v:stroke");
    if let Some(d) = s.and_then(|s| s.attr("dashstyle")).filter(|d| *d != "solid") {
        kids.push(Node::new("a:prstDash", &[("val", match d { "1 1" | "dot" => "sysDot", "dash" => "dash", "longDash" => "lgDash", "dashDot" => "dashDot", _ => "sysDash" })]));
    }
    for (a, e) in [("startarrow", "a:headEnd"), ("endarrow", "a:tailEnd")] {
        if s.and_then(|s| s.attr(a)).is_some_and(|v| v != "none") {
            kids.push(Node::new(e, &[("type", "triangle")]));
        }
    }
    Some(node("a:ln", &[("w", &format!("{}", (w * EMU) as i64))], kids))
}

/// The name of a shape type of the older Office programs.
fn shape_name(t: i32) -> Option<&'static str> {
    Some(match t {
        1 | 75 | 202 => "rect",
        2 => "roundRect",
        3 => "ellipse",
        4 => "diamond",
        5 => "triangle",
        6 => "rtTriangle",
        7 => "parallelogram",
        8 => "trapezoid",
        9 => "hexagon",
        10 => "octagon",
        11 => "plus",
        12 => "star5",
        13 => "rightArrow",
        15 => "homePlate",
        16 => "cube",
        20 => "line",
        22 => "can",
        23 => "donut",
        32 => "straightConnector1",
        33 => "bentConnector2",
        34 => "bentConnector3",
        38 => "curvedConnector3",
        53 => "ribbon",
        54 => "ribbon2",
        55 => "chevron",
        56 => "pentagon",
        57 => "noSmoking",
        58 => "star8",
        59 => "star16",
        60 => "star32",
        61 => "wedgeRectCallout",
        62 => "wedgeRoundRectCallout",
        63 => "wedgeEllipseCallout",
        64 => "wave",
        65 => "foldedCorner",
        66 => "leftArrow",
        67 => "downArrow",
        68 => "upArrow",
        69 => "leftRightArrow",
        70 => "upDownArrow",
        71 => "irregularSeal1",
        72 => "irregularSeal2",
        73 => "lightningBolt",
        74 => "heart",
        84 => "bevel",
        85 => "leftBracket",
        86 => "rightBracket",
        87 => "leftBrace",
        88 => "rightBrace",
        90 => "bentUpArrow",
        91 => "bentArrow",
        92 => "star24",
        93 => "stripedRightArrow",
        94 => "notchedRightArrow",
        95 => "blockArc",
        96 => "smileyFace",
        97 => "verticalScroll",
        98 => "horizontalScroll",
        106 => "cloudCallout",
        107 => "ellipseRibbon",
        108 => "ellipseRibbon2",
        109 => "flowChartProcess",
        110 => "flowChartDecision",
        111 => "flowChartInputOutput",
        112 => "flowChartPredefinedProcess",
        113 => "flowChartInternalStorage",
        114 => "flowChartDocument",
        115 => "flowChartMultidocument",
        116 => "flowChartTerminator",
        117 => "flowChartPreparation",
        118 => "flowChartManualInput",
        119 => "flowChartManualOperation",
        120 => "flowChartConnector",
        176 => "flowChartAlternateProcess",
        177 => "flowChartOffpageConnector",
        183 => "sun",
        184 => "moon",
        185 => "bracketPair",
        186 => "bracePair",
        187 => "star4",
        188 => "doubleWave",
        _ => return None,
    })
}

/// The outline of a VML path, as the custom geometry of a shape. None: the path uses formulas.
fn outline(path: &str, (sw, sh): (f32, f32), (ox, oy): (f32, f32)) -> Option<Node> {
    if sw <= 0.0 || sh <= 0.0 || path.contains('@') || path.len() > 200_000 {
        return None;
    }
    let mut list: Vec<Node> = Vec::new();
    let mut at = (0.0f32, 0.0f32);
    let v = |f: f32| format!("{}", f.round() as i64);
    let pt = |x: f32, y: f32| Node::new("a:pt", &[("x", &v(x - ox)), ("y", &v(y - oy))]);
    let mut rest = path;
    while let Some(c) = rest.chars().next() {
        if !c.is_ascii_alphabetic() {
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let two = ["qx", "qy", "qb", "nf", "ns", "ae", "al", "at", "ar", "wa", "wr", "ha", "hb", "hc", "hd", "he", "hf", "hg", "hh", "hi"].iter().find(|k| rest.starts_with(**k));
        let cmd = two.map_or(&rest[..1], |k| k);
        rest = &rest[cmd.len()..];
        let end = rest.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let args = &rest[..end];
        rest = &rest[end..];
        // A number that is left out between two commas is 0.
        let nums: Vec<f32> = if args.trim().is_empty() { Vec::new() } else { numbers(args) };
        let rel = matches!(cmd, "t" | "r" | "v");
        match cmd {
            "m" | "t" | "l" | "r" => {
                for (k, p) in nums.chunks(2).filter(|p| p.len() == 2).enumerate() {
                    at = if rel { (at.0 + p[0], at.1 + p[1]) } else { (p[0], p[1]) };
                    let name = if matches!(cmd, "m" | "t") && k == 0 { "a:moveTo" } else { "a:lnTo" };
                    list.push(node(name, &[], vec![pt(at.0, at.1)]));
                }
            }
            "c" | "v" => {
                for p in nums.chunks(6).filter(|p| p.len() == 6) {
                    let o = if rel { at } else { (0.0, 0.0) };
                    list.push(node("a:cubicBezTo", &[], p.chunks(2).map(|q| pt(o.0 + q[0], o.1 + q[1])).collect()));
                    at = (o.0 + p[4], o.1 + p[5]);
                }
            }
            "qx" | "qy" => {
                // A quarter of an ellipse, first along x or along y.
                let mut along = cmd == "qx";
                for p in nums.chunks(2).filter(|p| p.len() == 2) {
                    let (x, y) = (p[0], p[1]);
                    const K: f32 = 0.5523;
                    let (a, b) = if along { ((at.0 + (x - at.0) * K, at.1), (x, y - (y - at.1) * K)) } else { ((at.0, at.1 + (y - at.1) * K), (x - (x - at.0) * K, y)) };
                    list.push(node("a:cubicBezTo", &[], vec![pt(a.0, a.1), pt(b.0, b.1), pt(x, y)]));
                    at = (x, y);
                    along = !along;
                }
            }
            "x" => list.push(Node::new("a:close", &[])),
            "e" | "nf" | "ns" => {}
            _ => return None,
        }
    }
    (list.len() > 1).then(|| node("a:custGeom", &[], vec![node("a:pathLst", &[], vec![node("a:path", &[("w", &v(sw)), ("h", &v(sh))], list)])]))
}

fn numbers(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    for part in s.trim().split(',') {
        let part = part.trim();
        if part.is_empty() {
            out.push(0.0);
        }
        // A minus sign starts the next number too.
        let mut from = 0;
        let cut = |out: &mut Vec<f32>, t: &str| out.extend(t.split_whitespace().filter_map(|t| f32_of(Some(t))));
        for (i, c) in part.char_indices() {
            if c == '-' && i > from {
                cut(&mut out, &part[from..i]);
                from = i;
            }
        }
        cut(&mut out, &part[from..]);
    }
    out
}

/// Whether the properties of a drawing say that it does not show.
fn not_shown(doc_pr: &Node) -> bool {
    matches!(doc_pr.attr("hidden"), Some("1" | "true"))
}

/// Whether a drawing or a shape of the older form does not show.
pub(super) fn is_hidden(n: &Node) -> bool {
    match n.name.as_str() {
        "mc:AlternateContent" => n.children.first().and_then(|c| c.children.first()).is_some_and(is_hidden),
        "w:drawing" => n.children.first().and_then(|c| c.child("wp:docPr")).is_some_and(not_shown),
        "w:pict" => n.children.iter().find(|c| is_vml(c)).is_some_and(|c| Style::of(c).get("visibility") == Some("hidden")),
        _ => false,
    }
}
