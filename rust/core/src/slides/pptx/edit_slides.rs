//! In-place edits of whole slides: text, order, notes, transitions and animations, backgrounds, theme, size and layout.

use super::super::retext::{cut, retext, Piece};
use super::*;

/// Whether a change is about letters, and not only about the paragraph.
fn has_letters(f: &LineFmt) -> bool {
    f.bold.is_some() || f.italic.is_some() || f.underline.is_some() || f.size_pt.is_some() || f.color.is_some() || f.font.is_some()
}

fn format_run(r: &mut Node, f: &LineFmt) {
    if !has_letters(f) {
        return;
    }
    format_props(r.child_or_insert(0, "a:rPr"), f);
}

/// Changes the letters in an a:rPr or a:endParaRPr.
fn format_props(rpr: &mut Node, f: &LineFmt) {
    if rpr.attrs.is_empty() {
        rpr.set_attr("lang", Some("en-US"));
    }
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
    if let Some(font) = &f.font {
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

/// The words of a paragraph as pieces. The properties at its start and end are not pieces.
fn pieces_of(p: &Node) -> Vec<Piece<Node>> {
    p.children
        .iter()
        .filter(|c| c.name != "a:pPr" && c.name != "a:endParaRPr")
        .map(|c| match c.name.as_str() {
            "a:br" => Piece { text: "\n".into(), atom: true, data: c.clone() },
            "a:r" | "a:fld" => Piece { text: c.child("a:t").map(|t| t.text.clone()).unwrap_or_default(), atom: c.name == "a:fld", data: c.clone() },
            _ => Piece { text: String::new(), atom: true, data: c.clone() },
        })
        .collect()
}

/// Puts pieces back between the properties of the paragraph.
fn put_pieces(p: &mut Node, pieces: Vec<Piece<Node>>) {
    let first = p.child("a:pPr").cloned();
    let last = p.child("a:endParaRPr").cloned();
    p.children.clear();
    p.order.clear();
    p.text.clear();
    if let Some(n) = first {
        p.add(n);
    }
    for q in pieces {
        let mut n = q.data;
        if !q.atom {
            set_node_text(n.child_or_add("a:t"), &q.text);
        }
        p.add(n);
    }
    if let Some(n) = last {
        p.add(n);
    }
}

/// The same properties under another name: a:rPr and a:endParaRPr hold the same things.
fn renamed(n: &Node, name: &str) -> Node {
    Node { name: name.into(), ..n.clone() }
}

fn set_words(p: &mut Node, text: &str) {
    let mut old = pieces_of(p);
    let mut fresh = Node::new("a:r", &[]);
    if let Some(end) = p.child("a:endParaRPr") {
        // An empty run does not say how the first letter looks: the end of the paragraph does.
        if old.iter().all(|q| q.text.is_empty()) {
            old.retain(|q| q.atom);
        }
        fresh.add(renamed(end, "a:rPr"));
    } else {
        fresh.add(Node::new("a:rPr", &[("lang", "en-US")]));
    }
    let look = old.iter().rev().find(|q| !q.atom).and_then(|q| q.data.child("a:rPr")).map(|r| renamed(r, "a:endParaRPr"));
    let new = retext(old, text, fresh, |r| {
        let mut br = Node::new("a:br", &[]);
        if let Some(rpr) = r.child("a:rPr") {
            br.add(rpr.clone());
        }
        br
    });
    // An empty paragraph remembers how its words looked.
    let empty = !new.iter().any(|q| !q.atom);
    put_pieces(p, new);
    if let (true, Some(look)) = (empty, look) {
        p.retain_children(|c| c.name != "a:endParaRPr");
        p.add(look);
    }
}

impl PptxDoc {
    pub(super) fn set_paras_impl(&mut self, ref_id: i64, paras: &[ParaEdit]) -> bool {
        let done = self.with_body(ref_id, |body, _| {
            let old: Vec<Node> = body.kids("a:p").cloned().collect();
            let Some(last) = old.last().cloned() else { return false };
            body.retain_children(|c| c.name != "a:p");
            for e in paras {
                let mut p = old.get(e.from).unwrap_or(&last).clone();
                set_words(&mut p, &e.text);
                body.add(p);
            }
            if paras.is_empty() {
                let mut p = last;
                set_words(&mut p, "");
                body.add(p);
            }
            true
        });
        match done {
            Some((slide, true)) => {
                self.touch(Some(slide));
                true
            }
            _ => false,
        }
    }

    pub(super) fn format_text_impl(&mut self, ref_id: i64, from: usize, to: usize, f: &LineFmt) {
        let done = self.with_para(ref_id, |p| {
            let parts = cut(pieces_of(p), from, to);
            let all = parts.iter().all(|(q, inside)| *inside || q.text.is_empty());
            let new = parts
                .into_iter()
                .map(|(mut q, inside)| {
                    if inside && !q.atom {
                        format_run(&mut q.data, f);
                    }
                    q
                })
                .collect();
            put_pieces(p, new);
            if let (true, Some(end)) = (all, p.child_mut("a:endParaRPr")) {
                format_props(end, f);
            } else if has_letters(f) && !p.children.iter().any(|c| c.name != "a:pPr") {
                // An empty paragraph keeps the look for the words to come.
                let mut end = Node::new("a:endParaRPr", &[("lang", "en-US")]);
                format_props(&mut end, f);
                p.add(end);
            }
        });
        if let Some((slide, _)) = done {
            self.touch(Some(slide));
        }
    }

    pub(super) fn ensure_text_impl(&mut self, slide: i32, id: i32) -> bool {
        let slide = slide as usize;
        let Some(n) = self.node_of_mut(slide, id).filter(|n| n.name == "p:sp") else { return false };
        // A place of the layout takes all from there.
        let place = ph_of(n).is_some();
        if n.child("p:txBody").is_none() {
            // Text in a drawn shape is in its middle, as PowerPoint does it.
            let body = parse_frag(if place { "<p:txBody><a:bodyPr/><a:lstStyle/></p:txBody>" } else { "<p:txBody><a:bodyPr rtlCol=\"0\" anchor=\"ctr\"/><a:lstStyle/></p:txBody>" });
            let at = n.children.iter().position(|c| c.name == "p:extLst").unwrap_or(n.children.len());
            n.insert(at, body);
        }
        if let Some(b) = n.child_mut("p:txBody").filter(|b| b.child("a:p").is_none()) {
            b.add(parse_frag(if place { "<a:p/>" } else { "<a:p><a:pPr algn=\"ctr\"/><a:endParaRPr lang=\"en-US\"/></a:p>" }));
            self.touch(Some(slide));
        }
        true
    }

    pub(super) fn deck_impl(&mut self) -> Deck {
        self.read_slides(None)
    }

    /// All slides, or a deck with only slide `one`.
    pub(super) fn read_slides(&mut self, one: Option<usize>) -> Deck {
        let Self { entries, imgs, refs, slides, w_e, h_e, exact, pres, .. } = self;
        refs.trim();
        let (w_e, h_e) = (*w_e, *h_e);
        let mut reader = Reader::new(entries, w_e, h_e, imgs, Some(refs));
        reader.exact = *exact;
        reader.count = slides.len();
        let mut out = Vec::new();
        let first = attr_i(pres, "firstSlideNum").unwrap_or(1);
        for (i, s) in slides.iter().enumerate().filter(|x| one.is_none_or(|k| k == x.0)) {
            reader.number = first + i as i32;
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

    /// New words for one paragraph, also for an empty one. Words that stay keep their look.
    pub(super) fn set_text_impl(&mut self, ref_id: i64, text: &str) {
        if let Some((slide, _)) = self.with_para(ref_id, |p| set_words(p, text)) {
            self.touch(Some(slide));
        }
    }

    pub(super) fn move_slide_impl(&mut self, i: i32, to: i32) {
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

    pub(super) fn delete_impl(&mut self, i: i32) {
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

    pub(super) fn duplicate_impl(&mut self, i: i32) {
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

    pub(super) fn set_hidden_impl(&mut self, slide: i32, hidden: bool) {
        let slide = slide as usize;
        let Some(s) = self.slides.get_mut(slide) else { return };
        s.root.set_attr("show", if hidden { Some("0") } else { None });
        self.touch(Some(slide));
    }

    pub(super) fn set_slide_numbers_impl(&mut self, on: bool) {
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

    pub(super) fn add_slide_impl(&mut self, after: i32, layout_id: i32, texts: &[String]) -> bool {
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

    pub(super) fn format_line_impl(&mut self, ref_id: i64, f: &LineFmt) {
        let f = f.clone();
        let done = self.with_para(ref_id, |p| {
            // The line's current level / bullet state (the Kotlin SLine fields).
            let cur_level = p.child("a:pPr").and_then(|n| attr_i(n, "lvl")).unwrap_or(0);
            let cur_bullet = p.child("a:pPr").is_some_and(|n| n.child("a:buChar").is_some() || n.child("a:buAutoNum").is_some());
            p.children.iter_mut().filter(|c| c.name == "a:r").for_each(|r| format_run(r, &f));
            // What is typed after the end, or into an empty paragraph, looks the same.
            if let Some(end) = p.child_mut("a:endParaRPr") {
                format_props(end, &f);
            } else if !p.children.iter().any(|c| c.name == "a:r") && has_letters(&f) {
                let mut end = Node::new("a:endParaRPr", &[("lang", "en-US")]);
                format_props(&mut end, &f);
                p.add(end);
            }
            if f.align.is_some() || f.level.is_some() || f.list.is_some() || f.spacing.is_some() {
                let ppr = p.child_or_insert(0, "a:pPr");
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

    pub(super) fn set_background_impl(&mut self, slide: i32, color: Option<i32>) {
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

    pub(super) fn set_notes_impl(&mut self, slide: i32, text: &str) {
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
                let tx = body.child_or_add("p:txBody");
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

    pub(super) fn set_transition_impl(&mut self, slide: i32, kind: i32) {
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

    pub(super) fn set_builds_impl(&mut self, slide: i32, keys: &[i32], effects: &[i32]) {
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

    pub(super) fn set_anims_impl(&mut self, slide: i32, anims: &[Anim]) {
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

    pub(super) fn set_transition_fx_impl(&mut self, slide: i32, t: &Transition) {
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

    pub(super) fn set_background_fill_impl(&mut self, slide: i32, fill: Option<&Fill>) {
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

    pub(super) fn set_background_picture_impl(&mut self, slide: i32, img: &ImageInput) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let rid = self.add_image_rel(slide, img, "rIdVofBg");
        let bg = parse_frag(&style::bg_xml(&Fill::Picture { rel_id: rid, tile: false }));
        self.put_bg(slide, Some(bg));
        true
    }

    pub(super) fn apply_background_to_all_impl(&mut self, from: i32) {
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

    pub(super) fn theme_impl(&mut self) -> Option<Theme> {
        for k in self.theme_keys() {
            if let Some(bytes) = entry(&self.entries, &k) {
                if let Some(t) = theme::scheme_from_theme_xml(bytes) {
                    return Some(t);
                }
            }
        }
        None
    }

    pub(super) fn apply_theme_impl(&mut self, theme: &Theme) {
        for k in self.theme_keys() {
            if let Some(bytes) = entry(&self.entries, &k).map(|b| b.to_vec()) {
                let xml_text = String::from_utf8_lossy(&bytes);
                set_entry(&mut self.entries, &k, theme::apply_to_theme_xml(&xml_text, theme).into_bytes());
            }
        }
        self.rels_dirty = true;
        self.version += 1;
    }

    pub(super) fn set_slide_size_impl(&mut self, w_pt: f32, h_pt: f32, fit: i32) {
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

    pub(super) fn change_layout_impl(&mut self, slide: i32, layout_id: i32) -> bool {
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
}
