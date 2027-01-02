//! In-place edits of the objects on a slide: pictures, shapes, lines, groups, order, links, fills, crops and connectors.

use super::*;
use crate::slides::click::Jump;


impl PptxDoc {
    pub(super) fn objects_impl(&mut self, slide: i32) -> Vec<SObject> {
        // Boxes from the file are made safe to draw and move (see model::sanitize).
        let mut objs = (|| -> Vec<SObject> {
            let slide = slide as usize;
            let Self { entries, imgs, slides, w_e, h_e, .. } = self;
            let (w_e, h_e) = (*w_e, *h_e);
            let Some(s) = slides.get(slide) else { return Vec::new() };
            let order: Vec<String> = slides.iter().map(|s| s.key.clone()).collect();
            let Some(tree) = first_all(&s.root, "p:spTree") else { return Vec::new() };
            let nodes: Vec<Node> = tree.children.iter().filter(|n| editable(n)).cloned().collect();
            let needs_drawn = nodes.iter().any(|n| {
                xfrm_of(n).and_then(|x| x.child("a:ext")).and_then(|e| attr_f(e, "cx")).is_none()
            });
            let drawn: Vec<SShape> = if needs_drawn {
                let mut reader = Reader::new(entries, w_e, h_e, imgs, None);
                // An empty place of the layout is an object too, although a show does not draw it.
                reader.exact = true;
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
                    link: link_of_node(&rels, n, &s.key, &order),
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

    pub(super) fn add_picture_impl(&mut self, slide: i32, img: &ImageInput) -> bool {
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

    pub(super) fn add_shape_impl(&mut self, slide: i32, kind: &str, color: i32) -> bool {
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
             <p:txBody><a:bodyPr/>{}<a:p><a:endParaRPr lang=\"en-US\"/></a:p></p:txBody></p:sp>",
            xfrm_xml(((self.w_e - cx) / 2.0) as i64, ((self.h_e - cy) / 2.0) as i64, cx as i64, cy as i64),
            esc(kind),
            hex(color),
            // The text of a dark shape is white, as in PowerPoint.
            if theme::white_on(color as u32) {
                "<a:lstStyle><a:lvl1pPr><a:defRPr><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:defRPr></a:lvl1pPr></a:lstStyle>"
            } else {
                "<a:lstStyle/>"
            }
        );
        self.add_xml(slide, &xml_text)
    }

    pub(super) fn add_line_impl(&mut self, slide: i32, kind: &str, color: i32, head: i32, tail: i32) -> Option<i32> {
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

    pub(super) fn set_line_ends_impl(&mut self, slide: i32, id: i32, head: i32, tail: i32) {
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
        let Some(ln) = sp_pr.child_mut("a:ln") else { return };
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

    pub(super) fn flip_object_impl(&mut self, slide: i32, id: i32, horizontal: bool) {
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

    pub(super) fn order_objects_impl(&mut self, slide: i32, ids: &[i32], how: i32) {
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

    pub(super) fn group_objects_impl(&mut self, slide: i32, ids: &[i32]) -> Option<i32> {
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
        let last_id = nodes.last().and_then(id_of);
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

    pub(super) fn ungroup_object_impl(&mut self, slide: i32, id: i32) -> Vec<i32> {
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

    pub(super) fn link_of_impl(&mut self, slide: i32, id: i32) -> Option<String> {
        let slide = slide as usize;
        let rels = self.slide_rels(slide);
        link_of_node(&rels, self.node_of(slide, id)?, &self.slides.get(slide)?.key, &self.order())
    }

    /// The parts of the slides in their order.
    pub(super) fn order(&self) -> Vec<String> {
        self.slides.iter().map(|s| s.key.clone()).collect()
    }

    pub(super) fn set_link_impl(&mut self, slide: i32, id: i32, url: Option<&str>) {
        let slide = slide as usize;
        let jump = url.and_then(Jump::of);
        let to = match jump {
            Some(Jump::Slide(i)) => match self.slides.get(i) {
                Some(s) => Some(s.key.clone()),
                None => return,
            },
            _ => None,
        };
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
            if self.slide_rels(slide).get(old_rid).and_then(|(_, t)| t.as_deref()).is_some_and(|t| t.ends_with("/hyperlink") || t.ends_with("/slide")) {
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
            let action = match jump {
                Some(Jump::Slide(_)) => Some("ppaction://hlinksldjump".to_string()),
                Some(j) => j.pptx().map(|n| format!("ppaction://hlinkshowjump?jump={n}")),
                None => None,
            };
            let rid = match (jump, &to) {
                (_, Some(key)) => self.add_slide_rel(slide, "slide", key.rsplit('/').next().unwrap_or(key), &format!("rIdVofLink{id}"), false),
                (Some(_), None) => String::new(),
                _ => self.add_slide_rel(slide, "hyperlink", link, &format!("rIdVofLink{id}"), true),
            };
            if let Some(n) = self.node_of_mut(slide, id) {
                if let Some(c) = first_all_mut(n, "p:cNvPr") {
                    // Schema order inside p:cNvPr: a:hlinkClick, a:hlinkMouseOver, a:extLst.
                    let mut h = Node::new("a:hlinkClick", &[("r:id", &rid)]);
                    h.set_attr("action", action.as_deref());
                    c.insert(0, h);
                }
            }
        }
        self.rels_dirty = true;
        self.touch(Some(slide));
    }

    pub(super) fn update_object_impl(&mut self, slide: i32, id: i32, x: f32, y: f32, w: f32, h: f32, color: Option<i32>) {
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
        let (w_e, h_e) = (self.w_e, self.h_e);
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
        // The columns and rows of a table say its size, not its frame: without them a table stays as large as it was.
        if let Some(tbl) = first_all_mut(n, "a:tbl") {
            scale_table(tbl, cx, cy, old.w * w_e, old.h * h_e);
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

    pub(super) fn remove_object_impl(&mut self, slide: i32, id: i32) {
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
        if anims.iter().any(|a| a.key as i32 == id || a.on == Some(id as u32)) {
            let rest: Vec<Anim> = anims.into_iter().filter(|a| a.key as i32 != id && a.on != Some(id as u32)).collect();
            self.set_anims(slide_i, &rest);
        }
    }

    pub(super) fn set_fill_impl(&mut self, slide: i32, id: i32, color: Option<i32>) {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() || self.node_of(slide, id).is_none() {
            return;
        }
        if let Some(n) = self.node_of_mut(slide, id) {
            set_fill_node(n, color);
        }
        self.touch(Some(slide));
    }

    pub(super) fn set_outline_impl(&mut self, slide: i32, id: i32, color: Option<i32>, width_pt: f32) {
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

    pub(super) fn set_rotation_impl(&mut self, slide: i32, id: i32, degrees: f32) {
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

    pub(super) fn duplicate_object_impl(&mut self, slide: i32, id: i32) -> Option<i32> {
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

    pub(super) fn reorder_object_impl(&mut self, slide: i32, id: i32, forward: bool) {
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

    pub(super) fn add_text_box_impl(&mut self, slide: i32, text: &str) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let id = self.next_id(slide);
        let lines: Vec<String> = text.lines().map(|s| s.to_string()).collect();
        // A new text box is as high as its text and grows with it, as in PowerPoint.
        let high = (lines.len().max(1) as f32 * 24.0 * 1.2 + 7.2) * EMU / self.h_e;
        let xml_text = self.text_box_xml(id, 0.25, 0.4, 0.5, high, &lines, 24.0, false, false, false).replace("<a:normAutofit/>", "<a:spAutoFit/>");
        self.add_xml(slide, &xml_text)
    }

    pub(super) fn shape_style_impl(&mut self, slide: i32, id: i32) -> Option<ShapeStyle> {
        let slide = slide as usize;
        let sp_pr = self.node_of(slide, id)?.child("p:spPr")?.clone();
        let scheme = self.theme().map_or_else(|| theme::builtin().swap_remove(0).colors, |t| t.colors);
        Some(style::style_from_sppr_with(node_xml(&sp_pr).as_bytes(), &scheme))
    }

    pub(super) fn set_shape_style_impl(&mut self, slide: i32, id: i32, style: &ShapeStyle) {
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

    pub(super) fn alt_text_of_impl(&mut self, slide: i32, id: i32) -> Option<String> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        alt_of(self.node_of(slide, id)?)
    }

    pub(super) fn set_alt_text_impl(&mut self, slide: i32, id: i32, text: Option<&str>) {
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

    pub(super) fn crop_of_impl(&mut self, slide: i32, id: i32) -> Option<SCrop> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        crop_of_node(self.node_of(slide, id).filter(|n| n.name == "p:pic")?)
    }

    pub(super) fn set_crop_impl(&mut self, slide: i32, id: i32, crop: Option<SCrop>) -> bool {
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
            let v = |f: f32| ((f.clamp(-10.0, 0.9) * 100000.0).round() as i32).to_string();
            let at = fill.children.iter().position(|c| c.name == "a:stretch" || c.name == "a:tile").unwrap_or(fill.children.len());
            fill.insert(
                at,
                Node::new("a:srcRect", &[("l", &v(crop.left)), ("t", &v(crop.top)), ("r", &v(crop.right)), ("b", &v(crop.bottom))]),
            );
        }
        self.touch(Some(slide));
        true
    }

    pub(super) fn replace_picture_impl(&mut self, slide: i32, id: i32, img: &ImageInput) -> bool {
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

    pub(super) fn connect_shapes_impl(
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

    pub(super) fn connector_of_impl(&mut self, slide: i32, id: i32) -> Option<SConnector> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        connector_of_node(self.node_of(slide, id)?)
    }

    pub(super) fn set_connector_ends_impl(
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
}

/// Makes the columns and rows of a table fit a frame of `cx` x `cy` that was `ow` x `oh`. A side that stays is not touched.
fn scale_table(tbl: &mut Node, cx: f32, cy: f32, ow: f32, oh: f32) {
    let scale = |nodes: Vec<&mut Node>, attr: &str, new: f32, old: f32| {
        if (new - old).abs() < 1000.0 {
            return;
        }
        let sum: f32 = nodes.iter().filter_map(|n| attr_f(n, attr)).sum();
        if sum > 0.0 {
            for n in nodes {
                let v = attr_f(n, attr).unwrap_or(0.0) * new / sum;
                n.set_attr(attr, Some(&(v.max(1.0) as i64).to_string()));
            }
        }
    };
    if let Some(g) = tbl.child_mut("a:tblGrid") {
        scale(g.children.iter_mut().filter(|c| c.name == "a:gridCol").collect(), "w", cx, ow);
    }
    scale(tbl.children.iter_mut().filter(|c| c.name == "a:tr").collect(), "h", cy, oh);
}

impl PptxDoc {
    /// See `DeckEditor::take_place`.
    pub(super) fn take_place_impl(&mut self, slide: i32, id: i32, new: i32) -> bool {
        let i = slide as usize;
        let Some(place) = self.node_of(i, id).cloned() else { return false };
        let Some(ph) = place.child("p:nvSpPr").and_then(|p| p.child("p:nvPr")).and_then(|p| p.child("p:ph")).cloned() else { return false };
        // Words that a person typed do not go away.
        if id == new || place.all("a:t").iter().any(|t| !t.text.trim().is_empty()) {
            return false;
        }
        let Some(b) = self.objects(slide).into_iter().find(|o| o.id == id) else { return false };
        let Some(node) = self.node_of(i, new) else { return false };
        let picture = node.name == "p:pic";
        let holder = match node.name.as_str() {
            "p:pic" => "p:nvPicPr",
            "p:graphicFrame" => "p:nvGraphicFramePr",
            _ => return false,
        };
        let table = !node.all("a:tbl").is_empty();
        if !picture {
            // A table keeps the height of its rows when they fit.
            let h = self.objects(slide).into_iter().find(|o| o.id == new).map_or(b.h, |o| if table { o.h.min(b.h) } else { b.h });
            self.update_object(slide, new, b.x, b.y, b.w, h, None);
        }
        // How much of the picture the box shows.
        let crop = picture.then(|| self.objects(slide).into_iter().find(|o| o.id == new)).flatten().map(|o| {
            let (pic, frame) = (o.aspect, if b.h > 0.0 { b.w * self.w_e / (b.h * self.h_e) } else { o.aspect });
            let (x, y) = if pic > frame { ((1.0 - frame / pic) / 2.0, 0.0) } else { (0.0, (1.0 - pic / frame) / 2.0) };
            SCrop { left: x, top: y, right: x, bottom: y }
        });
        let Some(mut n) = self.node_of(i, new).cloned() else { return false };
        if let Some(pr) = n.child_mut(holder).and_then(|h| h.child_mut("p:nvPr")) {
            pr.retain_children(|c| c.name != "p:ph");
            pr.insert(0, ph);
        }
        if let Some(c) = first_all_mut(&mut n, "p:cNvPr") {
            c.set_attr("id", Some(&id.to_string()));
        }
        if picture {
            // The box and the outline come from the layout, or from the place itself when it was moved.
            let own = place.child("p:spPr").cloned().unwrap_or_else(|| Node::new("p:spPr", &[]));
            n.retain_children(|c| c.name != "p:spPr");
            let at = n.children.iter().position(|c| c.name == "p:blipFill").map_or(n.children.len(), |k| k + 1);
            n.insert(at, own);
            if let Some(l) = first_all_mut(&mut n, "a:picLocks") {
                l.set_attr("noGrp", Some("1"));
            }
        }
        let Some(tree) = self.tree_of_mut(i) else { return false };
        tree.retain_children(|c| !(editable(c) && id_of(c) == Some(new)));
        let Some(slot) = tree.children.iter_mut().find(|c| editable(c) && id_of(c) == Some(id)) else { return false };
        *slot = n;
        if let Some(c) = crop.filter(|c| !c.is_empty()) {
            self.set_crop_impl(slide, id, Some(c));
        }
        self.touch(Some(i));
        true
    }
}
