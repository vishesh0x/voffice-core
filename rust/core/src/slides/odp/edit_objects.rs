//! In-place edits of the objects on a slide: pictures, shapes, lines, groups, order, links, fills, crops and connectors.

use super::*;
use crate::slides::click::Jump;


impl OdpDoc {
    pub(super) fn objects_impl(&mut self, slide: i32) -> Vec<SObject> {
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
                            link: self.link_of_node(n),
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
                        link: self.link_of_node(n),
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
                    link: self.link_of_node(n),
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

    pub(super) fn add_picture_impl(&mut self, slide: i32, img: &ImageInput) -> bool {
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

    pub(super) fn add_shape_impl(&mut self, slide: i32, kind: &str, color: i32) -> bool {
        if self.page(slide).is_none() {
            return false;
        }
        let id = self.next_id();
        let (w, h) = (self.page_w * 0.3, self.page_h * 0.3);
        self.add_style(&format!(
            "<style:style style:name=\"DocShape{id}\" style:family=\"graphic\"><style:graphic-properties draw:fill=\"solid\" draw:fill-color=\"{}\" draw:stroke=\"none\"/>{}</style:style>",
            hex(color),
            // The text of a dark shape is white.
            if crate::slides::theme::white_on(color as u32) { "<style:text-properties fo:color=\"#FFFFFF\"/>" } else { "" }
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

    pub(super) fn update_object_impl(&mut self, slide: i32, id: i32, x: f32, y: f32, w: f32, h: f32, color: Option<i32>) {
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

    pub(super) fn remove_object_impl(&mut self, slide: i32, id: i32) {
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

    pub(super) fn add_text_box_impl(&mut self, slide: i32, text: &str) -> bool {
        if self.page(slide).is_none() {
            return false;
        }
        let id = self.next_id();
        let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
        // A new text box is as high as its text and grows with it, as in Impress.
        let high = (lines.len().max(1) as f32 * 24.0 * 1.2 + 7.2) / self.page_h;
        let fixed = self.frame_style(false);
        let xml = self.text_frame_xml(id, 0.25, 0.4, 0.5, high, &lines, 24.0, false, false, false).replace(&format!("\"{fixed}\""), &format!("\"{}\"", self.growing_style()));
        self.add_to_page(slide, &xml)
    }

    pub(super) fn reorder_object_impl(&mut self, slide: i32, id: i32, forward: bool) {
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

    pub(super) fn duplicate_object_impl(&mut self, slide: i32, id: i32) -> Option<i32> {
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

    pub(super) fn set_fill_impl(&mut self, slide: i32, id: i32, color: Option<i32>) {
        let attrs = match color {
            None => vec![("draw:fill".to_string(), Some("none".to_string()))],
            Some(c) => vec![("draw:fill".to_string(), Some("solid".to_string())), ("draw:fill-color".to_string(), Some(hex(c)))],
        };
        self.set_graphic(slide, id, &attrs);
    }

    pub(super) fn set_outline_impl(&mut self, slide: i32, id: i32, color: Option<i32>, width_pt: f32) {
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

    pub(super) fn link_of_impl(&mut self, slide: i32, id: i32) -> Option<String> {
        self.node_at_id(slide, id).and_then(|(_, n)| self.link_of_node(n))
    }

    pub(super) fn set_link_impl(&mut self, slide: i32, id: i32, url: Option<&str>) {
        let Some(page) = self.page(slide).cloned() else { return };
        let Some(i) = Self::index_of(&page, id) else { return };
        let link = url.map(|u| u.trim()).filter(|u| !u.is_empty());
        let jump = link.and_then(Jump::of);
        let to = match jump {
            Some(Jump::Slide(k)) => match self.page_mut(k as i32) {
                Some(p) => {
                    let name = p.attr("draw:name").filter(|n| !n.is_empty()).map_or_else(|| format!("page{}", k + 1), str::to_string);
                    p.set_attr("draw:name", Some(&name));
                    Some(format!("#{name}"))
                }
                None => return,
            },
            Some(_) => None,
            None => link.map(str::to_string),
        };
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
            remove_children(n, false, read::is_click);
            if let Some(l) = n.child_mut("office:event-listeners") {
                remove_children(l, false, read::is_click);
            }
            remove_children(n, false, |l| l.name == "office:event-listeners" && l.children.is_empty());
            if link.is_some() {
                let mut l = Node::new("presentation:event-listener", &[("script:event-name", "dom:click"), ("presentation:action", jump.and_then(Jump::odp).unwrap_or("show"))]);
                if let Some(to) = &to {
                    for (k, v) in [("xlink:href", to.as_str()), ("xlink:type", "simple"), ("xlink:show", "embed"), ("xlink:actuate", "onRequest")] {
                        l.set_attr(k, Some(v));
                    }
                }
                match n.child_mut("office:event-listeners") {
                    Some(all) => all.insert(0, l),
                    None => {
                        let mut all = Node::new("office:event-listeners", &[]);
                        all.add(l);
                        n.insert(0, all);
                    }
                }
            }
        }
        self.bump();
    }

    pub(super) fn add_line_impl(&mut self, slide: i32, kind: &str, color: i32, head: i32, tail: i32) -> Option<i32> {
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

    pub(super) fn set_line_ends_impl(&mut self, slide: i32, id: i32, head: i32, tail: i32) {
        let attrs = self.end_attrs(head, tail);
        self.set_graphic(slide, id, &attrs);
    }

    pub(super) fn flip_object_impl(&mut self, slide: i32, id: i32, horizontal: bool) {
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

    pub(super) fn order_objects_impl(&mut self, slide: i32, ids: &[i32], how: i32) {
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

    pub(super) fn group_objects_impl(&mut self, slide: i32, ids: &[i32]) -> Option<i32> {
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
            let at = idx.last().map_or(0, |i| i + 1);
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

    pub(super) fn ungroup_object_impl(&mut self, slide: i32, id: i32) -> Vec<i32> {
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

    pub(super) fn shape_style_impl(&mut self, slide: i32, id: i32) -> Option<ShapeStyle> {
        let (_, n) = self.node_at_id(slide, id)?;
        let n = n.clone();
        Reader::new(&self.entries, &self.root).look_of_node(&n)
    }

    pub(super) fn set_shape_style_impl(&mut self, slide: i32, id: i32, style: &ShapeStyle) {
        let (changes, defs) = look_odf(style, &Self::gradient_name(style.fill.as_ref()));
        if !defs.is_empty() {
            self.edit_styles(|st| add_defs(st, &defs));
        }
        declare_odf_namespaces(&mut self.root);
        self.set_graphic(slide, id, &changes);
    }

    pub(super) fn connect_shapes_impl(&mut self, slide: i32, start_id: i32, end_id: i32, start_side: i32, end_side: i32, color: i32, kind: &str) -> Option<i32> {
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

    pub(super) fn connector_of_impl(&mut self, slide: i32, id: i32) -> Option<SConnector> {
        let page = self.page(slide)?.clone();
        let (_, n) = self.node_at_id(slide, id)?;
        Self::connector_of_node(&page, n)
    }

    pub(super) fn set_connector_ends_impl(&mut self, slide: i32, id: i32, start_id: Option<i32>, start_side: i32, end_id: Option<i32>, end_side: i32) -> bool {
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

    pub(super) fn alt_text_of_impl(&mut self, slide: i32, id: i32) -> Option<String> {
        self.node_at_id(slide, id).and_then(|(_, n)| alt_of(n))
    }

    pub(super) fn set_alt_text_impl(&mut self, slide: i32, id: i32, text: Option<&str>) {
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

    pub(super) fn crop_of_impl(&mut self, slide: i32, id: i32) -> Option<SCrop> {
        let (_, n) = self.node_at_id(slide, id)?;
        if n.child("draw:image").is_none() {
            return None;
        }
        let n = n.clone();
        self.crop_of_node(&n)
    }

    pub(super) fn set_crop_impl(&mut self, slide: i32, id: i32, crop: Option<SCrop>) -> bool {
        let Some((_, n)) = self.node_at_id(slide, id) else { return false };
        if n.child("draw:image").is_none() {
            return false;
        }
        let whole = self.picture_points(n);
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
                let clip = odf_geom::clip_rect([t, r, b, l], whole);
                self.set_graphic(slide, id, &[("fo:clip".into(), Some(clip))]);
                true
            }
        }
    }

    pub(super) fn replace_picture_impl(&mut self, slide: i32, id: i32, img: &ImageInput) -> bool {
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
}
