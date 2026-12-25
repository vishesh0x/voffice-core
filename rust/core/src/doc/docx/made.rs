//! Shapes that did not come from a Word file, as the XML of a Word drawing.
use super::*;
use crate::doc::art::Drawing;
use crate::doc::object::ObjectKind;
use crate::slides::model::{Deck, SlideM};

const WPS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
const WPG: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";
const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const PICTURE: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

impl Keeper {
    /// The a:graphic of a drawing. The writer of presentations makes its shapes, and `text` writes the paragraphs in them.
    pub(super) fn graphic(&self, d: &Drawing, w: f32, h: f32, text: &dyn Fn(&[Para]) -> String) -> String {
        let mut slide = SlideM::default();
        for (k, p) in d.parts.iter().enumerate() {
            let mut s = p.shape.clone();
            s.lines = Vec::new();
            s.alt_text = Some(format!("{k}"));
            slide.shapes.push(s);
        }
        let deck = Deck { slides: vec![slide], w_pt: w, h_pt: h };
        let Ok((z, _)) = read::read_zip_marked(&crate::slides::pptx::write_deck(&deck)) else { return String::new() };
        const SLIDE: &str = "ppt/slides/slide1.xml";
        let Some(root) = z.get(SLIDE).and_then(|b| xml::parse(b).ok()) else { return String::new() };
        let Some(tree) = root.child("p:cSld").and_then(|c| c.child("p:spTree")) else { return String::new() };
        let mut kids: Vec<Node> = tree.children.iter().filter_map(|n| word_node(n, d, tree.children.len() == 3)).collect();
        let (uri, top) = match kids.as_mut_slice() {
            [k] => (
                match k.name.as_str() {
                    "wps:wsp" => WPS,
                    "c:chart" => CHART,
                    _ => PICTURE,
                },
                std::mem::take(k),
            ),
            _ => {
                let v = |f: f32| format!("{}", (f * EMU_PER_PT).round() as i64);
                let (cx, cy) = (v(w), v(h));
                let mut g = Node::new("wpg:wgp", &[]);
                g.children.push(Node::new("wpg:cNvGrpSpPr", &[]));
                let mut x = Node::new("a:xfrm", &[]);
                for (off, ext) in [("a:off", "a:ext"), ("a:chOff", "a:chExt")] {
                    x.children.push(Node::new(off, &[("x", "0"), ("y", "0")]));
                    x.children.push(Node::new(ext, &[("cx", &cx), ("cy", &cy)]));
                }
                let mut pr = Node::new("wpg:grpSpPr", &[]);
                pr.children.push(x);
                g.children.push(pr);
                g.children.append(&mut kids);
                (WPG, g)
            }
        };
        let mut data = Node::new("a:graphicData", &[("uri", uri)]);
        data.children.push(top);
        let mut all = Node::new("a:graphic", &[]);
        all.children.push(data);
        let art = Art { node: &all, rev: 0, kind: ObjectKind::Shape, floating: false, size: Some((w, h)), both: None };
        let lists = Lists { shapes: HashMap::new(), styled: HashMap::new() };
        let Some(own) = Source::of(&z, SLIDE, &root).object(&art, &lists, false, 1) else { return String::new() };
        let mut out = self.xml(&own, "");
        self.made.borrow_mut().push(own);
        for (k, p) in d.parts.iter().enumerate() {
            let mark = format!("{TEXT_MARK}{k}{TEXT_MARK}");
            if out.contains(&mark) {
                out = out.replace(&mark, &text(&p.text));
            }
        }
        out
    }
}

/// The mark that stands for the text of a shape until it is written.
const TEXT_MARK: char = '\u{E0FE}';

/// An element of a slide under the names of a Word drawing.
fn word_node(n: &Node, d: &Drawing, alone: bool) -> Option<Node> {
    let renamed = |n: &Node, name: &str| Node { name: name.into(), ..n.clone() };
    let descr = |nv: &str| n.child(nv).and_then(|v| v.child("p:cNvPr")).and_then(|c| c.attr("descr")).and_then(|t| t.parse::<usize>().ok());
    let at_corner = |mut pr: Node| {
        if alone {
            for x in pr.children.iter_mut().filter(|c| c.name == "a:xfrm") {
                for o in x.children.iter_mut().filter(|c| c.name == "a:off") {
                    o.attrs = vec![("x".into(), "0".into()), ("y".into(), "0".into())];
                }
            }
        }
        pr
    };
    match n.name.as_str() {
        "p:sp" | "p:cxnSp" => {
            let k = descr("p:nvSpPr").or_else(|| descr("p:nvCxnSpPr"));
            let mut out = Node::new("wps:wsp", &[]);
            out.children.push(Node::new(if n.name == "p:sp" { "wps:cNvSpPr" } else { "wps:cNvCnPr" }, &[]));
            out.children.push(at_corner(renamed(n.child("p:spPr")?, "wps:spPr")));
            let part = k.and_then(|k| Some((k, d.parts.get(k)?))).filter(|p| !p.1.text.is_empty());
            let v = |f: f32| format!("{}", (f * EMU_PER_PT).round() as i64);
            let mut body = Node::new("wps:bodyPr", &[]);
            if let Some((k, p)) = part {
                let mut c = Node::new("w:txbxContent", &[]);
                c.text = format!("{TEXT_MARK}{k}{TEXT_MARK}");
                let mut t = Node::new("wps:txbx", &[]);
                t.children.push(c);
                out.children.push(t);
                for (a, i) in ["lIns", "tIns", "rIns", "bIns"].iter().zip(p.insets) {
                    body.attrs.push((a.to_string(), v(i)));
                }
                body.attrs.push(("anchor".into(), ["t", "ctr", "b"][p.anchor.clamp(0, 2) as usize].into()));
                match p.turn {
                    90 => body.attrs.push(("vert".into(), "vert".into())),
                    270 => body.attrs.push(("vert".into(), "vert270".into())),
                    _ => {}
                }
            }
            out.children.push(body);
            Some(out)
        }
        "p:pic" => {
            let mut out = Node::new("pic:pic", &[]);
            let mut nv = Node::new("pic:nvPicPr", &[]);
            nv.children = vec![Node::new("pic:cNvPr", &[("id", "1"), ("name", "Picture")]), Node::new("pic:cNvPicPr", &[])];
            out.children = vec![nv, renamed(n.child("p:blipFill")?, "pic:blipFill"), at_corner(renamed(n.child("p:spPr")?, "pic:spPr"))];
            Some(out)
        }
        "p:graphicFrame" => {
            if alone {
                return n.child("a:graphic")?.child("a:graphicData")?.child("c:chart").cloned();
            }
            let mut out = Node::new("wpg:graphicFrame", &[]);
            out.children = vec![Node::new("wpg:cNvFrPr", &[]), renamed(n.child("p:xfrm")?, "wpg:xfrm"), n.child("a:graphic")?.clone()];
            Some(out)
        }
        _ => None,
    }
}
