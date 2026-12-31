//! Writing: the package after in-place edits, and the from-scratch writer for a deck built in the app ([write_deck]).

use super::*;

impl PptxDoc {
    pub(super) fn has_slide_numbers(&self) -> bool {
        self.slides.iter().any(|s| {
            first_all(&s.root, "p:spTree").is_some_and(|t| t.children.iter().any(is_number_box))
        })
    }

    /// The shape's xfrm, made when it has none (a placeholder placed by its layout) so it can be moved.
    pub(super) fn ensure_xfrm(&mut self, slide: usize, id: i32) -> bool {
        let Some(n) = self.node_of(slide, id) else { return false };
        if xfrm_of(n).is_some() {
            return true;
        }
        let Some(o) = self.objects(slide as i32).into_iter().find(|o| o.id == id) else { return false };
        let is_frame = self.node_of(slide, id).is_some_and(|n| n.name == "p:graphicFrame");
        let is_group = self.node_of(slide, id).is_some_and(|n| n.name == "p:grpSp");
        let mut xf = Node::new(if is_frame { "p:xfrm" } else { "a:xfrm" }, &[]);
        xf.add(Node::new("a:off", &[("x", &((o.x * self.w_e) as i64).to_string()), ("y", &((o.y * self.h_e) as i64).to_string())]));
        xf.add(Node::new("a:ext", &[("cx", &((o.w * self.w_e) as i64).to_string()), ("cy", &((o.h * self.h_e) as i64).to_string())]));
        let Some(n) = self.node_of_mut(slide, id) else { return false };
        if is_frame {
            let at = n.children.iter().position(|c| c.name == "p:nvGraphicFramePr").map_or(0, |i| i + 1);
            n.insert(at, xf);
        } else {
            let holder_name = if is_group { "p:grpSpPr" } else { "p:spPr" };
            if n.child(holder_name).is_none() {
                let at = n.children.iter().position(|c| c.name.starts_with("p:nv")).map_or(0, |i| i + 1);
                n.insert(at, Node::new(holder_name, &[]));
            }
            if let Some(holder) = n.child_mut(holder_name) {
                holder.insert(0, xf);
            }
        }
        true
    }

    /// Drops the click animations of shapes that are about to be grouped or ungrouped (PowerPoint repairs
    /// a file whose timing names a shape inside a group).
    pub(super) fn drop_builds(&mut self, slide: usize, ids: &[i32]) {
        let anims = pptx_anims(&self.slides[slide].root);
        let rest: Vec<Anim> = anims.iter().copied().filter(|a| ![Some(a.key), a.on].into_iter().flatten().any(|k| ids.contains(&(k as i32)))).collect();
        if rest.len() < anims.len() {
            self.set_anims(slide as i32, &rest);
        }
    }

    /// A text box ("Voffice text N", so it can be moved, resized and reordered).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn text_box_xml(
        &self,
        id: i32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        lines: &[String],
        size_pt: f32,
        bold: bool,
        center: bool,
        bullet: bool,
    ) -> String {
        let lines: Vec<String> = if lines.is_empty() { vec![String::new()] } else { lines.to_vec() };
        let ps: String = lines
            .iter()
            .map(|t| {
                let ppr = if center {
                    "<a:pPr algn=\"ctr\"><a:buNone/></a:pPr>"
                } else if bullet {
                    "<a:pPr marL=\"342900\" indent=\"-342900\"><a:buFont typeface=\"Arial\"/><a:buChar char=\"•\"/></a:pPr>"
                } else {
                    "<a:pPr><a:buNone/></a:pPr>"
                };
                format!(
                    "<a:p>{ppr}<a:r><a:rPr lang=\"en-US\" sz=\"{}\"{} dirty=\"0\"/><a:t>{}</a:t></a:r></a:p>",
                    (size_pt * 100.0) as i32,
                    if bold { " b=\"1\"" } else { "" },
                    esc(t)
                )
            })
            .collect();
        format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Voffice text {id}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{}\
             <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap=\"square\" rtlCol=\"0\" anchor=\"{}\"><a:normAutofit/></a:bodyPr><a:lstStyle/>{ps}</p:txBody></p:sp>",
            xfrm_xml((x * self.w_e) as i64, (y * self.h_e) as i64, (w * self.w_e) as i64, (h * self.h_e) as i64),
            if center { "ctr" } else { "t" }
        )
    }

    /// The notes master's part name, creating a plain one (with its own theme) when the presentation has none.
    pub(super) fn ensure_notes_master(&mut self) -> String {
        if let Some(target) = self
            .pres_rels
            .kids("Relationship")
            .find(|r| r.attr("Type").is_some_and(|t| t.ends_with("/notesMaster")))
            .and_then(|r| r.attr("Target"))
        {
            return if let Some(t) = target.strip_prefix('/') { t.to_string() } else { format!("ppt/{target}") };
        }
        let key = "ppt/notesMasters/notesMaster1.xml".to_string();
        let theme_n = max_numbered(&self.entries, "ppt/theme/theme", ".xml") + 1;
        let theme_bytes = self
            .entries
            .iter()
            .find(|(n, _)| n.starts_with("ppt/theme/theme"))
            .map(|(_, b)| b.clone());
        if let Some(bytes) = &theme_bytes {
            set_entry(&mut self.entries, &format!("ppt/theme/theme{theme_n}.xml"), bytes.clone());
            ct_add(&mut self.entries, &format!("ppt/theme/theme{theme_n}.xml"), "application/vnd.openxmlformats-officedocument.theme+xml");
        }
        let master_xml = format!(
            "<p:notesMaster {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld>\
             <p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/></p:notesMaster>"
        );
        set_entry(&mut self.entries, &key, head(&parse_frag(&master_xml)).into_bytes());
        let rels = format!(
            "<Relationships xmlns=\"{REL_NS}\">{}</Relationships>",
            if theme_bytes.is_some() {
                format!("<Relationship Id=\"rId1\" Type=\"{REL_TYPE}/theme\" Target=\"../theme/theme{theme_n}.xml\"/>")
            } else {
                String::new()
            }
        );
        set_entry(&mut self.entries, "ppt/notesMasters/_rels/notesMaster1.xml.rels", head(&parse_frag(&rels)).into_bytes());
        ct_add(&mut self.entries, &key, "application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml");
        self.pres_rels.add(Node::new(
            "Relationship",
            &[("Id", "rIdNotesMaster"), ("Type", &format!("{REL_TYPE}/notesMaster")), ("Target", "notesMasters/notesMaster1.xml")],
        ));
        // p:notesMasterIdLst goes right after p:sldMasterIdLst.
        let mut lst = Node::new("p:notesMasterIdLst", &[]);
        lst.add(Node::new("p:notesMasterId", &[("r:id", "rIdNotesMaster")]));
        let at = self.pres.children.iter().position(|c| c.name == "p:sldMasterIdLst").map_or(0, |i| i + 1);
        self.pres.insert(at, lst);
        key
    }

    /// Adds a relationship to a slide and returns its id (unique on that slide).
    pub(super) fn add_slide_rel(&mut self, slide: usize, ty: &str, target: &str, id_prefix: &str, external: bool) -> String {
        let s_key = self.slides[slide].key.clone();
        let rel_key = rel_key_of(&s_key);
        let mut rels = entry(&self.entries, &rel_key)
            .and_then(|b| xml::parse(b).ok())
            .unwrap_or_else(|| Node::new("Relationships", &[("xmlns", REL_NS)]));
        let mut rid = id_prefix.to_string();
        let mut k = 1;
        while rels.children.iter().any(|c| c.attr("Id") == Some(rid.as_str())) {
            rid = format!("{id_prefix}_{k}");
            k += 1;
        }
        let mut rel = Node::new(
            "Relationship",
            &[("Id", &rid), ("Type", &format!("{REL_TYPE}/{ty}")), ("Target", target)],
        );
        if external {
            rel.set_attr("TargetMode", Some("External"));
        }
        rels.add(rel);
        set_entry(&mut self.entries, &rel_key, head(&rels).into_bytes());
        self.rels_dirty = true;
        rid
    }

    pub(super) fn add_rel(&mut self, slide: usize, target: &str, id: &str) -> String {
        let s_key = self.slides[slide].key.clone();
        let rel_key = rel_key_of(&s_key);
        let mut rels = entry(&self.entries, &rel_key)
            .and_then(|b| xml::parse(b).ok())
            .unwrap_or_else(|| Node::new("Relationships", &[("xmlns", REL_NS)]));
        let mut rid = id.to_string();
        let mut k = 1;
        while rels.children.iter().any(|c| c.attr("Id") == Some(rid.as_str())) {
            rid = format!("{id}_{k}");
            k += 1;
        }
        rels.add(Node::new(
            "Relationship",
            &[("Id", &rid), ("Type", &format!("{REL_TYPE}/image")), ("Target", target)],
        ));
        set_entry(&mut self.entries, &rel_key, head(&rels).into_bytes());
        self.rels_dirty = true;
        rid
    }

    /// Stores a picture in ppt/media and relates it to a slide; returns the relationship id.
    pub(super) fn add_image_rel(&mut self, slide: usize, img: &ImageInput, prefix: &str) -> String {
        let n = max_image_number(&self.entries) + 1;
        set_entry(&mut self.entries, &format!("ppt/media/image{n}.{}", img.ext), img.bytes.clone());
        ct_add_default(&mut self.entries, &img.ext, if img.ext == "png" { "image/png" } else { "image/jpeg" });
        self.add_rel(slide, &format!("../media/image{n}.{}", img.ext), &format!("{prefix}{n}"))
    }

    pub(super) fn put_bg(&mut self, slide: usize, bg: Option<Node>) {
        let Some(s) = self.slides.get_mut(slide) else { return };
        let Some(csld) = s.root.child_mut("p:cSld") else { return };
        csld.retain_children(|c| c.name != "p:bg");
        if let Some(bg) = bg {
            csld.insert(0, bg);
        }
        self.touch(Some(slide));
    }

    pub(super) fn rel_targets(&self, part: &str, ty: &str) -> Vec<String> {
        let root = if part == "ppt/presentation.xml" {
            Some(self.pres_rels.clone())
        } else {
            entry(&self.entries, &rel_key_of(part)).and_then(|b| xml::parse(b).ok())
        };
        root.map_or(Vec::new(), |root| {
            root.kids("Relationship")
                .filter(|r| r.attr("Type").is_some_and(|t| t.ends_with(&format!("/{ty}"))))
                .filter_map(|r| r.attr("Target").map(|t| resolve(part, t)))
                .collect()
        })
    }
    /// The theme parts of the slide masters (the notes master's theme is left alone).
    pub(super) fn theme_keys(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for master in self.rel_targets("ppt/presentation.xml", "slideMaster") {
            for theme in self.rel_targets(&master, "theme") {
                if entry(&self.entries, &theme).is_some() && !out.contains(&theme) {
                    out.push(theme);
                }
            }
        }
        out
    }

    pub(super) fn tbl_of(&self, slide: usize, id: i32) -> Option<&Node> {
        let n = self.node_of(slide, id).filter(|n| n.name == "p:graphicFrame")?;
        first_all(n, "a:tbl")
    }
    pub(super) fn replace_tbl(&mut self, slide: usize, id: i32, new_tbl: &Node) -> bool {
        fn replace(n: &mut Node, new_tbl: &Node) -> bool {
            for c in &mut n.children {
                if c.name == "a:tbl" {
                    *c = new_tbl.clone();
                    return true;
                }
                if replace(c, new_tbl) {
                    return true;
                }
            }
            false
        }
        match self.node_of_mut(slide, id) {
            Some(n) => replace(n, new_tbl),
            None => false,
        }
    }
    pub(super) fn chart_part_of(&self, slide: usize, n: &Node) -> Option<String> {
        let rid = first_all(n, "c:chart")?.attr("r:id")?;
        let (target, _) = self.slide_rels(slide).get(rid)?.clone();
        Some(resolve(&self.slides[slide].key, &target))
    }

    /// The click-to-play timing node PowerPoint writes for a media shape, added beside any animations.
    pub(super) fn add_media_timing(&mut self, slide: usize, id: i32, kind: i32) {
        let mut next = self.slides[slide].root.all("p:cTn").iter().filter_map(|n| attr_i(n, "id")).max().unwrap_or(2) + 1;
        let mut nid = move || {
            let v = next;
            next += 1;
            v
        };
        let media_tag = if kind == media::AUDIO { "p:audio" } else { "p:video" };
        let par = parse_frag(&format!(
            "<p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\" evt=\"onClick\">\
             <p:tgtEl><p:spTgt spid=\"{id}\"/></p:tgtEl></p:cond></p:stCondLst><p:childTnLst>\
             <p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
             <p:par><p:cTn id=\"{}\" presetID=\"1\" presetClass=\"mediacall\" presetSubtype=\"0\" fill=\"hold\" grpId=\"0\" nodeType=\"clickEffect\">\
             <p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
             <p:cTn id=\"{}\" dur=\"indefinite\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
             <{media_tag}><p:cMediaNode vol=\"80000\"><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst/></p:cTn>\
             <p:tgtEl><p:spTgt spid=\"{id}\"/></p:tgtEl></p:cMediaNode></{media_tag}>\
             </p:childTnLst></p:cTn></p:childTnLst></p:cTn></p:par>\
             </p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>",
            nid(),
            nid(),
            nid(),
            nid(),
            nid()
        ));
        let root = &mut self.slides[slide].root;
        if root.child("p:timing").is_none() {
            let t = parse_frag(
                "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst>\
                 <p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst/></p:cTn>\
                 <p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>\
                 <p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>\
                 </p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>",
            );
            let after = root
                .children
                .iter()
                .rposition(|c| c.name == "p:cSld" || c.name == "p:clrMapOvr" || c.name == "p:transition")
                .map_or(0, |i| i + 1);
            root.insert(after, t);
        }
        let root = &mut self.slides[slide].root;
        if let Some(lst) = root
            .child_mut("p:timing")
            .and_then(|t| first_all_mut(t, "p:cTn"))
            .and_then(|c| c.child_mut("p:childTnLst"))
        {
            lst.add(par);
        }
    }

    /// The media timing nodes of shapes still on the slide, so replacing the animations does not stop
    /// media playing.
    pub(super) fn media_timing_pars(&self, slide: usize) -> Vec<Node> {
        let root = &self.slides[slide].root;
        let Some(timing) = root.child("p:timing") else { return Vec::new() };
        let Some(root_tn) = timing.all("p:cTn").into_iter().find(|c| c.attr("nodeType") == Some("tmRoot")) else {
            return Vec::new();
        };
        let Some(lst) = root_tn.child("p:childTnLst") else { return Vec::new() };
        lst.children
            .iter()
            .filter(|par| {
                par.name == "p:par"
                    && (!par.all("p:video").is_empty() || !par.all("p:audio").is_empty())
                    && par.all("p:spTgt").iter().any(|t| attr_i(t, "spid").is_some_and(|id| self.node_of(slide, id).is_some()))
            })
            .cloned()
            .collect()
    }

    /// Replaces the timing of a slide part. A p:bldP is kept only for shapes with a text body, as
    /// PowerPoint writes them.
    pub(super) fn set_pptx_anims(&mut self, slide: usize, anims: &[Anim]) {
        let there = |k: u32| self.node_of(slide, k as i32).is_some();
        let live: Vec<Anim> = anims.iter().copied().filter(|a| there(a.key) && a.on.is_none_or(there)).collect();
        // The time of what comes after text by word or by letter needs the number of words or letters.
        let texts = if live.iter().any(|a| a.by.is_some()) { self.deck().slides.get(slide).map(|s| fx::texts_of(&s.shapes)).unwrap_or_default() } else { Vec::new() };
        let build_ids: HashSet<u32> = live
            .iter()
            .map(|a| a.key)
            .filter(|k| {
                self.node_of(slide, *k as i32)
                    .is_some_and(|n| n.name == "p:sp" && n.child("p:txBody").is_some())
            })
            .collect();
        let root = &mut self.slides[slide].root;
        root.retain_children(|c| !is_timing(c));
        let xml_text = fx::timing_pptx_xml_for(&live, &texts, |k| build_ids.contains(&k));
        if xml_text.is_empty() {
            return;
        }
        let node = parse_frag(&xml_text);
        let after = root
            .children
            .iter()
            .rposition(|c| c.name == "p:cSld" || c.name == "p:clrMapOvr" || is_transition(c))
            .map_or(0, |i| i + 1);
        root.insert(after, node);
    }

    /// An object's box as slide fractions (x, y, w, h), as `objects` reports it.
    pub(super) fn box_fractions(&mut self, slide: usize, id: i32) -> Option<[f32; 4]> {
        self.objects(slide as i32).into_iter().find(|o| o.id == id).map(|o| [o.x, o.y, o.w, o.h])
    }

    /// Sets a shape's frame from slide fractions, with the flips a connector running left or up needs.
    pub(super) fn set_box_fractions(
        &mut self,
        slide: usize,
        id: i32,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        flip_h: Option<bool>,
        flip_v: Option<bool>,
    ) {
        if !self.ensure_xfrm(slide, id) {
            return;
        }
        let (w_e, h_e) = (self.w_e, self.h_e);
        let Some(n) = self.node_of_mut(slide, id) else { return };
        let Some(xf) = xfrm_of_mut(n) else { return };
        if xf.child("a:off").is_none() {
            xf.insert(0, Node::new("a:off", &[]));
        }
        if let Some(off) = xf.child_mut("a:off") {
            off.set_attr("x", Some(&((x * w_e) as i64).to_string()));
            off.set_attr("y", Some(&((y * h_e) as i64).to_string()));
        }
        if xf.child("a:ext").is_none() {
            xf.add(Node::new("a:ext", &[]));
        }
        if let Some(ext) = xf.child_mut("a:ext") {
            ext.set_attr("cx", Some(&((w * w_e) as i64).max(1).to_string()));
            ext.set_attr("cy", Some(&((h * h_e) as i64).max(1).to_string()));
        }
        if let Some(fh) = flip_h {
            xf.set_attr("flipH", if fh { Some("1") } else { None });
        }
        if let Some(fv) = flip_v {
            xf.set_attr("flipV", if fv { Some("1") } else { None });
        }
    }

    /// Re-routes a connector between the shapes its ends are attached to (the elbow route).
    pub(super) fn reroute_connector(&mut self, slide: usize, id: i32) -> bool {
        let Some(conn) = self.node_of(slide, id).and_then(connector_of_node) else { return false };
        if conn.start_id.is_none() && conn.end_id.is_none() {
            return false;
        }
        let cur = self.box_fractions(slide, id).unwrap_or([0.35, 0.4, 0.3, 0.2]);
        let from = conn
            .start_id
            .and_then(|s| self.box_fractions(slide, s))
            .unwrap_or([cur[0], cur[1] + cur[3] / 2.0, 0.0, 0.0]);
        let to = conn
            .end_id
            .and_then(|e| self.box_fractions(slide, e))
            .unwrap_or([cur[0] + cur[2], cur[1] + cur[3] / 2.0, 0.0, 0.0]);
        let pts = connectors::route(from, conn.start_side, to, conn.end_side);
        let x0 = pts.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
        let x1 = pts.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max);
        let y0 = pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
        let y1 = pts.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
        self.set_box_fractions(
            slide,
            id,
            x0,
            y0,
            (x1 - x0).max(0.001),
            (y1 - y0).max(0.001),
            pts.last().zip(pts.first()).map(|(l, f)| l.0 < f.0),
            pts.last().zip(pts.first()).map(|(l, f)| l.1 < f.1),
        );
        // The elbow sits where the route turns: bentConnector3's adj1 is that x as a fraction of the width.
        if pts.len() >= 3 && x1 > x0 {
            if let Some(n) = self.node_of_mut(slide, id) {
                if let Some(geom) = n.child_mut("p:spPr").and_then(|p| p.child_mut("a:prstGeom")) {
                    if geom.attr("prst").is_some_and(|p| p.starts_with("bentConnector")) {
                        let adj = (((pts[1].0 - x0) / (x1 - x0)).clamp(0.0, 1.0) * 100000.0) as i32;
                        let av = geom.child_or_add("a:avLst");
                        av.retain_children(|c| !(c.name == "a:gd" && c.attr("name") == Some("adj1")));
                        av.insert(0, Node::new("a:gd", &[("name", "adj1"), ("fmla", &format!("val {adj}"))]));
                    }
                }
            }
        }
        true
    }

    /// Every connector attached to object `id` follows it.
    pub(super) fn reroute_attached(&mut self, slide: usize, id: i32) {
        let Some(tree) = self.tree_of(slide).cloned() else { return };
        for n in tree.children.iter().filter(|c| c.name == "p:cxnSp") {
            if let (Some(cid), Some(conn)) = (id_of(n), connector_of_node(n)) {
                if conn.start_id == Some(id) || conn.end_id == Some(id) {
                    self.reroute_connector(slide, cid);
                }
            }
        }
    }
}

// ------------------------------------------------------------------ the from-scratch writer

pub(super) fn rels_xml(rels: &[(&str, &str, &str)]) -> String {
    format!(
        "{HDR}<Relationships xmlns=\"{REL_NS}\">{}</Relationships>",
        rels.iter()
            .map(|(id, ty, target)| format!("<Relationship Id=\"{id}\" Type=\"{REL_TYPE}/{ty}\" Target=\"{target}\"/>"))
            .collect::<String>()
    )
}

/// One shape of [`write_deck`] as DrawingML: a picture (its bytes stored through `media`, which returns
/// the relationship id) or a preset shape with fill, outline, rotation and fully formatted paragraphs.
/// `id` is its cNvPr id, which is also its key.
pub(super) fn shape_xml(
    sh: &SShape,
    id: i32,
    cx: i64,
    cy: i64,
    id_of_key: &dyn Fn(Option<i32>) -> Option<i32>,
    media: &mut dyn FnMut(&Picture) -> String,
    media_file: &mut dyn FnMut(&SMedia) -> String,
) -> String {
    let inv = sh.geom == "lineInv";
    let rot = if sh.rotation != 0.0 { format!(" rot=\"{}\"", (sh.rotation * 60000.0) as i64) } else { String::new() };
    let xfrm = format!(
        "<a:xfrm{rot}{}{}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
        if sh.flip_h { " flipH=\"1\"" } else { "" },
        if inv != sh.flip_v { " flipV=\"1\"" } else { "" },
        (sh.x * cx as f32) as i64,
        (sh.y * cy as f32) as i64,
        ((sh.w * cx as f32) as i64).max(0),
        ((sh.h * cy as f32) as i64).max(0)
    );
    let descr = sh
        .alt_text
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .map_or(String::new(), |t| format!(" descr=\"{}\"", esc(t)));
    if sh.image.is_some() || sh.media.is_some() {
        let poster = sh.image.clone().unwrap_or(Picture { bytes: media::placeholder_poster(), width: 1, height: 1 });
        let rid = media(&poster);
        let nv_pr = match &sh.media {
            None => "<p:nvPr/>".to_string(),
            Some(m) => {
                let file_rid = media_file(m);
                let tag = if m.kind == media::AUDIO { "a:audioFile" } else { "a:videoFile" };
                format!("<p:nvPr><{tag} r:link=\"{file_rid}\"/></p:nvPr>")
            }
        };
        let crop = sh.crop.filter(|c| !c.is_empty()).map_or(String::new(), |c| {
            let v = |f: f32| (f.clamp(0.0, 0.9) * 100000.0) as i32;
            format!("<a:srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>", v(c.left), v(c.top), v(c.right), v(c.bottom))
        });
        let name = match &sh.media {
            None => "Picture",
            Some(m) if m.kind == media::AUDIO => "Audio",
            Some(_) => "Video",
        };
        return format!(
            "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"{name} {}\"{descr}/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr>{nv_pr}</p:nvPicPr>\
             <p:blipFill><a:blip r:embed=\"{rid}\"/>{crop}<a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{xfrm}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
            id - 1
        );
    }
    if let Some(conn) = &sh.connector {
        let st = id_of_key(conn.start_id).map_or(String::new(), |i| {
            format!("<a:stCxn id=\"{i}\" idx=\"{}\"/>", connectors::site_of(conn.start_side))
        });
        let en = id_of_key(conn.end_id).map_or(String::new(), |i| {
            format!("<a:endCxn id=\"{i}\" idx=\"{}\"/>", connectors::site_of(conn.end_side))
        });
        let ends = ["none", "triangle", "stealth", "diamond", "oval", "arrow"];
        let head = if sh.head > 0 {
            ends.get(sh.head as usize).map_or(String::new(), |t| format!("<a:headEnd type=\"{t}\"/>"))
        } else {
            String::new()
        };
        let tail = if sh.tail > 0 {
            ends.get(sh.tail as usize).map_or(String::new(), |t| format!("<a:tailEnd type=\"{t}\"/>"))
        } else {
            String::new()
        };
        let ln = match sh.line {
            Some(line) => format!(
                "<a:ln w=\"{}\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>{head}{tail}</a:ln>",
                ((if sh.line_w > 0.0 { sh.line_w } else { 1.5 }) * EMU) as i64,
                hex(line)
            ),
            None => format!("<a:ln>{head}{tail}</a:ln>"),
        };
        return format!(
            "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"Connector {}\"{descr}/><p:cNvCxnSpPr>{st}{en}</p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr>\
             <p:spPr>{xfrm}<a:prstGeom prst=\"{}\"><a:avLst/></a:prstGeom>{ln}</p:spPr></p:cxnSp>",
            id - 1,
            esc(&sh.geom)
        );
    }
    let prst = match sh.geom.as_str() {
        "line" | "lineInv" => "line",
        g if g.starts_with(super::super::geom::CUSTOM) => "rect",
        other => other,
    };
    let mut sb = format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Shape {}\"{descr}/><p:cNvSpPr{}/><p:nvPr/></p:nvSpPr><p:spPr>{xfrm}<a:prstGeom prst=\"{prst}\"><a:avLst/></a:prstGeom>",
        id - 1,
        if !sh.lines.is_empty() && sh.fill.is_none() && sh.line.is_none() { " txBox=\"1\"" } else { "" }
    );
    sb.push_str(&match sh.fill {
        Some(fill) => format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(fill)),
        None => "<a:noFill/>".into(),
    });
    sb.push_str(&match sh.line {
        Some(line) => format!("<a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:ln>", hex(line)),
        None => "<a:ln><a:noFill/></a:ln>".into(),
    });
    let anchor = match if sh.anchor >= 0 { sh.anchor } else if sh.center { 1 } else { 0 } {
        1 => "ctr",
        2 => "b",
        _ => "t",
    };
    sb.push_str(&format!("</p:spPr><p:txBody><a:bodyPr wrap=\"square\" anchor=\"{anchor}\"><a:normAutofit/></a:bodyPr><a:lstStyle/>"));
    if sh.lines.is_empty() {
        sb.push_str("<a:p><a:endParaRPr lang=\"en-US\"/></a:p>");
    }
    for l in &sh.lines {
        let algn = match if l.align >= 0 { l.align } else if sh.center { 1 } else { -1 } {
            0 => " algn=\"l\"",
            1 => " algn=\"ctr\"",
            2 => " algn=\"r\"",
            _ => "",
        };
        let lvl = if l.level > 0 { format!(" lvl=\"{}\"", l.level) } else { String::new() };
        let mar_l = if l.bullet || l.numbered() {
            format!(" marL=\"{}\" indent=\"-285750\"", 285750 + 457200 * l.level)
        } else if l.level > 0 {
            format!(" marL=\"{}\" indent=\"0\"", 457200 * l.level)
        } else {
            String::new()
        };
        sb.push_str(&format!("<a:p><a:pPr{mar_l}{lvl}{algn}>"));
        if l.spacing != 1.0 {
            sb.push_str(&format!("<a:lnSpc><a:spcPct val=\"{}\"/></a:lnSpc>", (l.spacing * 100000.0) as i32));
        }
        if l.numbered() {
            sb.push_str("<a:buFont typeface=\"+mj-lt\"/><a:buAutoNum type=\"arabicPeriod\"/>");
        } else if l.bullet {
            sb.push_str(&format!("<a:buChar char=\"{}\"/>", esc(&l.bullet_char)));
        } else {
            sb.push_str("<a:buNone/>");
        }
        sb.push_str("</a:pPr>");
        if l.words().is_empty() {
            sb.push_str(&format!("<a:endParaRPr lang=\"en-US\" sz=\"{}\"/></a:p>", (l.size_pt * 100.0) as i32));
            continue;
        }
        for (words, r) in l.parts() {
            let mut look = format!(
                "<a:rPr lang=\"en-US\" sz=\"{}\"{}{}{} dirty=\"0\">",
                (r.size_pt * 100.0) as i32,
                if r.bold { " b=\"1\"" } else { "" },
                if r.italic { " i=\"1\"" } else { "" },
                if r.underline { " u=\"sng\"" } else { "" }
            );
            if let Some(color) = r.color {
                look.push_str(&format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(color)));
            }
            if let Some(font) = &r.font {
                look.push_str(&format!("<a:latin typeface=\"{}\"/><a:cs typeface=\"{}\"/>", esc(font), esc(font)));
            }
            look.push_str("</a:rPr>");
            if words == "\n" {
                sb.push_str(&format!("<a:br>{look}</a:br>"));
            } else {
                sb.push_str(&format!("<a:r>{look}<a:t>{}</a:t></a:r>", esc(words)));
            }
        }
        sb.push_str("</a:p>");
    }
    sb.push_str("</p:txBody></p:sp>");
    sb
}

pub(super) const THEME_XML: &str = "<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Voffice\"><a:themeElements><a:clrScheme name=\"Voffice\"><a:dk1><a:srgbClr val=\"181816\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1><a:dk2><a:srgbClr val=\"3A372F\"/></a:dk2><a:lt2><a:srgbClr val=\"FFF3E7\"/></a:lt2><a:accent1><a:srgbClr val=\"FDE99B\"/></a:accent1><a:accent2><a:srgbClr val=\"9BD8A9\"/></a:accent2><a:accent3><a:srgbClr val=\"B8CAF5\"/></a:accent3><a:accent4><a:srgbClr val=\"EDFE5E\"/></a:accent4><a:accent5><a:srgbClr val=\"3D5FA8\"/></a:accent5><a:accent6><a:srgbClr val=\"2F5D3D\"/></a:accent6><a:hlink><a:srgbClr val=\"3D5FA8\"/></a:hlink><a:folHlink><a:srgbClr val=\"666666\"/></a:folHlink></a:clrScheme><a:fontScheme name=\"Voffice\"><a:majorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"Calibri\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme><a:fmtScheme name=\"Voffice\"><a:fillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w=\"6350\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln><a:ln w=\"6350\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln><a:ln w=\"6350\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>";

/// Writes a deck from scratch (the Kotlin `Pptx.write`): one blank layout, the Voffice theme, notes
/// pages for slides with notes, media with click-to-play timing.
pub fn write_deck(deck: &Deck) -> Vec<u8> {
    let cx = (deck.w_pt * EMU) as i64;
    let cy = (deck.h_pt * EMU) as i64;
    let mut entries: Entries = Vec::new();
    let put = |entries: &mut Entries, name: &str, bytes: Vec<u8>| entries.push((name.to_string(), bytes));
    let n = deck.slides.len();
    let noted: Vec<usize> = deck.slides.iter().enumerate().filter(|(_, s)| !s.notes.trim().is_empty()).map(|(i, _)| i).collect();
    let mut media_defaults_map: Vec<(String, String)> = Vec::new();
    for s in &deck.slides {
        for sh in &s.shapes {
            if let Some(m) = &sh.media {
                let ext = media::ext_of(&m.mime, &m.name);
                if let Some(slot) = media_defaults_map.iter_mut().find(|(e, _)| *e == ext) {
                    slot.1 = m.mime.clone();
                } else {
                    media_defaults_map.push((ext, m.mime.clone()));
                }
            }
        }
    }
    let media_defaults: String = media_defaults_map
        .iter()
        .map(|(ext, mime)| format!("<Default Extension=\"{ext}\" ContentType=\"{}\"/>", esc(mime)))
        .collect();
    put(
        &mut entries,
        "[Content_Types].xml",
        format!(
            "{HDR}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/>\
             <Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/>\
             <Default Extension=\"bmp\" ContentType=\"image/bmp\"/><Default Extension=\"webp\" ContentType=\"image/webp\"/>\
             <Default Extension=\"emf\" ContentType=\"image/x-emf\"/><Default Extension=\"wmf\" ContentType=\"image/x-wmf\"/>{media_defaults}\
             <Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>\
             <Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/>\
             <Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/>\
             <Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>{}{}</Types>",
            (1..=n)
                .map(|i| format!("<Override PartName=\"/ppt/slides/slide{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>"))
                .collect::<String>(),
            if noted.is_empty() {
                String::new()
            } else {
                format!(
                    "<Override PartName=\"/ppt/notesMasters/notesMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml\"/>\
                     <Override PartName=\"/ppt/theme/theme2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>{}",
                    noted
                        .iter()
                        .map(|i| format!(
                            "<Override PartName=\"/ppt/notesSlides/notesSlide{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>",
                            i + 1
                        ))
                        .collect::<String>()
                )
            }
        )
        .into_bytes(),
    );
    put(&mut entries, "_rels/.rels", rels_xml(&[("rId1", "officeDocument", "ppt/presentation.xml")]).into_bytes());
    put(
        &mut entries,
        "ppt/presentation.xml",
        format!(
            "{HDR}<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>{}\
             <p:sldIdLst>{}</p:sldIdLst><p:sldSz cx=\"{cx}\" cy=\"{cy}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>",
            if noted.is_empty() {
                String::new()
            } else {
                format!("<p:notesMasterIdLst><p:notesMasterId r:id=\"rId{}\"/></p:notesMasterIdLst>", n + 2)
            },
            (1..=n).map(|i| format!("<p:sldId id=\"{}\" r:id=\"rId{}\"/>", 255 + i, i + 1)).collect::<String>()
        )
        .into_bytes(),
    );
    {
        let mut rels: Vec<(String, String, String)> = vec![("rId1".into(), "slideMaster".into(), "slideMasters/slideMaster1.xml".into())];
        for i in 1..=n {
            rels.push((format!("rId{}", i + 1), "slide".into(), format!("slides/slide{i}.xml")));
        }
        if !noted.is_empty() {
            rels.push((format!("rId{}", n + 2), "notesMaster".into(), "notesMasters/notesMaster1.xml".into()));
        }
        let refs: Vec<(&str, &str, &str)> = rels.iter().map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str())).collect();
        put(&mut entries, "ppt/_rels/presentation.xml.rels", rels_xml(&refs).into_bytes());
    }
    let empty = "<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld>";
    put(
        &mut entries,
        "ppt/slideMasters/slideMaster1.xml",
        format!(
            "{HDR}<p:sldMaster {NS}>{empty}<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst></p:sldMaster>"
        )
        .into_bytes(),
    );
    put(
        &mut entries,
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        rels_xml(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"), ("rId2", "theme", "../theme/theme1.xml")]).into_bytes(),
    );
    put(
        &mut entries,
        "ppt/slideLayouts/slideLayout1.xml",
        format!(
            "{HDR}<p:sldLayout {NS} type=\"blank\" preserve=\"1\">{}<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>",
            empty.replacen("<p:cSld>", "<p:cSld name=\"Blank\">", 1)
        )
        .into_bytes(),
    );
    put(
        &mut entries,
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        rels_xml(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")]).into_bytes(),
    );
    put(&mut entries, "ppt/theme/theme1.xml", format!("{HDR}{THEME_XML}").into_bytes());
    if !noted.is_empty() {
        // Notes pages need a notes master (with a theme of its own, as PowerPoint writes it).
        put(&mut entries, "ppt/theme/theme2.xml", format!("{HDR}{THEME_XML}").into_bytes());
        put(
            &mut entries,
            "ppt/notesMasters/notesMaster1.xml",
            format!(
                "{HDR}<p:notesMaster {NS}>{empty}<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/></p:notesMaster>"
            )
            .into_bytes(),
        );
        put(
            &mut entries,
            "ppt/notesMasters/_rels/notesMaster1.xml.rels",
            rels_xml(&[("rId1", "theme", "../theme/theme2.xml")]).into_bytes(),
        );
    }
    for (si, s) in deck.slides.iter().enumerate() {
        let mut sb = format!("{HDR}<p:sld {NS}{}><p:cSld>", if s.hidden { " show=\"0\"" } else { "" });
        if let Some(bg) = s.bg {
            sb.push_str(&format!("<p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>", hex(bg)));
        }
        sb.push_str("<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>");
        // rel id, relationship type, media path
        let mut pics: Vec<(String, String, String)> = Vec::new();
        let key_to_id: HashMap<i32, i32> = s
            .shapes
            .iter()
            .enumerate()
            .filter_map(|(i, sh)| sh.key.map(|k| (k, i as i32 + 2)))
            .collect();
        for (i, sh) in s.shapes.iter().enumerate() {
            let shared = std::cell::RefCell::new((std::mem::take(&mut pics), Vec::<(String, Vec<u8>)>::new()));
            let shape = shape_xml(
                sh,
                i as i32 + 2,
                cx,
                cy,
                &|key| key.and_then(|k| key_to_id.get(&k).copied()),
                &mut |pic| {
                    let ext = match crate::office_logic::picture_type(&pic.bytes) {
                        Some("jpeg") => "jpeg",
                        Some("gif") => "gif",
                        Some("bmp") => "bmp",
                        Some("webp") => "webp",
                        Some("emf") => "emf",
                        Some("wmf") => "wmf",
                        _ => "png",
                    };
                    let mut g = shared.borrow_mut();
                    let path = format!("ppt/media/s{}i{}.{ext}", si + 1, g.0.len() + 1);
                    g.1.push((path.clone(), pic.bytes.clone()));
                    let rid = format!("rIdP{}", g.0.len() + 1);
                    g.0.push((rid.clone(), "image".into(), path));
                    rid
                },
                &mut |m| {
                    let ext = media::ext_of(&m.mime, &m.name);
                    let mut g = shared.borrow_mut();
                    let path = format!("ppt/media/s{}m{}.{ext}", si + 1, g.0.len() + 1);
                    g.1.push((path.clone(), m.bytes.clone()));
                    let rid = format!("rIdM{}", g.0.len() + 1);
                    g.0.push((rid.clone(), if m.kind == media::AUDIO { "audio".into() } else { "video".into() }, path));
                    rid
                },
            );
            let (pics_back, media_entries) = shared.into_inner();
            pics = pics_back;
            for (name, bytes) in media_entries {
                put(&mut entries, &name, bytes);
            }
            sb.push_str(&shape);
        }
        sb.push_str("</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>");
        // Click-to-play timing for the slide's media shapes.
        let media_shapes: Vec<(usize, &SShape)> = s.shapes.iter().enumerate().filter(|(_, sh)| sh.media.is_some()).collect();
        if !media_shapes.is_empty() {
            let mut tn = 3;
            let mut nid = move || {
                let v = tn;
                tn += 1;
                v
            };
            sb.push_str("<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst>");
            sb.push_str("<p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst/></p:cTn>");
            sb.push_str("<p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>");
            sb.push_str("<p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>");
            for (i, sh) in &media_shapes {
                let spid = i + 2;
                let tag = if sh.media.as_ref().is_some_and(|m| m.kind == media::AUDIO) { "p:audio" } else { "p:video" };
                sb.push_str(&format!(
                    "<p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\" evt=\"onClick\"><p:tgtEl><p:spTgt spid=\"{spid}\"/></p:tgtEl></p:cond></p:stCondLst><p:childTnLst>",
                    nid()
                ));
                sb.push_str(&format!(
                    "<p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>",
                    nid()
                ));
                sb.push_str(&format!(
                    "<p:par><p:cTn id=\"{}\" presetID=\"1\" presetClass=\"mediacall\" presetSubtype=\"0\" fill=\"hold\" grpId=\"0\" nodeType=\"clickEffect\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>",
                    nid()
                ));
                sb.push_str(&format!(
                    "<p:cTn id=\"{}\" dur=\"indefinite\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>",
                    nid()
                ));
                sb.push_str(&format!(
                    "<{tag}><p:cMediaNode vol=\"80000\"><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst/></p:cTn><p:tgtEl><p:spTgt spid=\"{spid}\"/></p:tgtEl></p:cMediaNode></{tag}>",
                    nid()
                ));
                sb.push_str("</p:childTnLst></p:cTn></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>");
            }
            sb.push_str("</p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>");
        }
        sb.push_str("</p:sld>");
        put(&mut entries, &format!("ppt/slides/slide{}.xml", si + 1), sb.into_bytes());
        if !s.notes.trim().is_empty() {
            let paras: String = s
                .notes
                .lines()
                .map(|l| {
                    if l.is_empty() {
                        "<a:p><a:endParaRPr lang=\"en-US\"/></a:p>".to_string()
                    } else {
                        format!("<a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t>{}</a:t></a:r></a:p>", esc(l))
                    }
                })
                .collect();
            put(
                &mut entries,
                &format!("ppt/notesSlides/notesSlide{}.xml", si + 1),
                format!(
                    "{HDR}<p:notes {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>\
                     <p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Notes Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/>\
                     <p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"
                )
                .into_bytes(),
            );
            put(
                &mut entries,
                &format!("ppt/notesSlides/_rels/notesSlide{}.xml.rels", si + 1),
                rels_xml(&[
                    ("rId1", "notesMaster", "../notesMasters/notesMaster1.xml"),
                    ("rId2", "slide", &format!("../slides/slide{}.xml", si + 1)),
                ])
                .into_bytes(),
            );
        }
        let mut rels: Vec<(String, String, String)> =
            vec![("rId1".into(), "slideLayout".into(), "../slideLayouts/slideLayout1.xml".into())];
        for (rid, ty, path) in &pics {
            rels.push((rid.clone(), ty.clone(), format!("../media/{}", after_last(path, '/'))));
        }
        if !s.notes.trim().is_empty() {
            rels.push(("rId2".into(), "notesSlide".into(), format!("../notesSlides/notesSlide{}.xml", si + 1)));
        }
        let refs: Vec<(&str, &str, &str)> = rels.iter().map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str())).collect();
        put(&mut entries, &format!("ppt/slides/_rels/slide{}.xml.rels", si + 1), rels_xml(&refs).into_bytes());
    }
    write_entries(&entries, false)
}
