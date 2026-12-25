//! Reading a slide as PowerPoint lays it out: placeholders inherited from layout and master, text styles, tables and charts.

use super::*;

pub(super) struct Ctx {
    pub(super) th: ThemeInfo,
    pub(super) chain: Vec<Node>,
    pub(super) tx_style: Option<Node>,
    pub(super) is_title: bool,
    pub(super) is_ph: bool,
    pub(super) style_node: Option<Node>,
    pub(super) artwork: bool,
}

pub(super) enum TreeMode<'a> {
    Artwork,
    Slide { layout_tree: Option<&'a Node>, master_tree: Option<&'a Node>, master_tx: Option<&'a Node> },
}

pub(super) struct Reader<'a> {
    pub(super) entries: &'a Entries,
    pub(super) w_e: f32,
    pub(super) h_e: f32,
    pub(super) imgs: &'a mut HashMap<String, Option<Picture>>,
    pub(super) xml_cache: HashMap<String, Option<Node>>,
    pub(super) rel_cache: HashMap<String, Vec<Rel>>,
    pub(super) refs: Option<&'a mut RefRegistry>,
    pub(super) cur_slide: String,
    /// Every paragraph is a line, also an empty one (see `DeckEditor::set_exact`).
    pub(super) exact: bool,
    /// Shape node address -> (cNvPr id, occurrence among shapes with that id) on the current slide.
    pub(super) ptr_map: HashMap<usize, (Option<i32>, usize)>,
    /// Groups inside groups being read now (see MAX_GROUP_DEPTH).
    pub(super) group_depth: usize,
    /// The picture fill (a:blipFill) of the shape about to be read, with its crop and opacity.
    pub(super) pic_fill: Option<(Picture, Option<SCrop>, f32)>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(
        entries: &'a Entries,
        w_e: f32,
        h_e: f32,
        imgs: &'a mut HashMap<String, Option<Picture>>,
        refs: Option<&'a mut RefRegistry>,
    ) -> Reader<'a> {
        Reader {
            entries,
            w_e,
            h_e,
            imgs,
            xml_cache: HashMap::new(),
            rel_cache: HashMap::new(),
            refs,
            cur_slide: String::new(),
            exact: false,
            ptr_map: HashMap::new(),
            group_depth: 0,
            pic_fill: None,
        }
    }

    pub(super) fn xml(&mut self, key: Option<&str>) -> Option<Node> {
        let key = key?;
        if !self.xml_cache.contains_key(key) {
            let parsed = entry(self.entries, key).and_then(|b| xml::parse_lenient(b).ok()).map(canonical_prefixes);
            self.xml_cache.insert(key.to_string(), parsed);
        }
        self.xml_cache.get(key).cloned().flatten()
    }

    pub(super) fn rels(&mut self, part: &str) -> Vec<Rel> {
        if !self.rel_cache.contains_key(part) {
            let rels = self
                .xml(Some(&rel_key_of(part)))
                .map(|root| {
                    root.kids("Relationship")
                        .filter_map(|r| {
                            let id = r.attr("Id")?;
                            let target = r.attr("Target")?;
                            if r.attr("TargetMode") == Some("External") {
                                None
                            } else {
                                Some(Rel { id: id.into(), ty: r.attr("Type").unwrap_or("").into(), target: resolve(part, target) })
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.rel_cache.insert(part.to_string(), rels);
        }
        self.rel_cache.get(part).cloned().unwrap_or_default()
    }
    pub(super) fn rel_target(&mut self, part: &str, id: Option<&str>) -> Option<String> {
        let id = id?;
        self.rels(part).into_iter().find(|r| r.id == id).map(|r| r.target)
    }
    pub(super) fn rel_of_type(&mut self, part: &str, ty: &str) -> Option<String> {
        self.rels(part).into_iter().find(|r| r.ty.ends_with(&format!("/{ty}"))).map(|r| r.target)
    }

    pub(super) fn theme_for(&mut self, master_key: Option<&str>) -> ThemeInfo {
        let master = self.xml(master_key);
        let theme_key = master_key.and_then(|k| self.rel_of_type(k, "theme"));
        let theme = self.xml(theme_key.as_deref());
        let mut scheme: HashMap<String, i32> = HashMap::new();
        if let Some(clr) = theme.as_ref().and_then(|t| first_all(t, "a:clrScheme")) {
            for c in &clr.children {
                let name = after_last(&c.name, ':').to_string();
                let v = c
                    .child("a:srgbClr")
                    .and_then(|n| n.attr("val"))
                    .or_else(|| c.child("a:sysClr").and_then(|n| n.attr("lastClr").or(Some(if n.attr("val") == Some("window") { "FFFFFF" } else { "000000" }))));
                if let Some(col) = v.and_then(hex_color) {
                    scheme.insert(name, col);
                }
            }
        }
        if scheme.is_empty() {
            for (k, v) in [
                ("dk1", 0xFF00_0000u32 as i32),
                ("lt1", -1),
                ("dk2", 0xFF44_546Au32 as i32),
                ("lt2", 0xFFE7_E6E6u32 as i32),
                ("accent1", 0xFF44_72C4u32 as i32),
                ("accent2", 0xFFED_7D31u32 as i32),
                ("accent3", 0xFFA5_A5A5u32 as i32),
                ("accent4", 0xFFFF_C000u32 as i32),
                ("accent5", 0xFF5B_9BD5u32 as i32),
                ("accent6", 0xFF70_AD47u32 as i32),
            ] {
                scheme.insert(k.into(), v);
            }
        }
        let map = master
            .as_ref()
            .and_then(|m| first_all(m, "p:clrMap"))
            .map(|n| n.attrs.iter().cloned().collect())
            .unwrap_or_else(|| {
                [("bg1", "lt1"), ("tx1", "dk1"), ("bg2", "lt2"), ("tx2", "dk2")]
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect()
            });
        ThemeInfo { scheme, map }
    }

    pub(super) fn picture(&mut self, part: &str, rid: Option<&str>) -> Option<Picture> {
        let target = self.rel_target(part, rid)?;
        if !self.imgs.contains_key(&target) {
            // EMF / WMF / SVG: no size, not drawn
            let pic = entry(self.entries, &target).and_then(|b| Picture::of(b.to_vec()));
            self.imgs.insert(target.clone(), pic);
        }
        self.imgs.get(&target).cloned().flatten()
    }

    /// Embedded audio/video of a picture shape: a:videoFile / a:audioFile in its p:nvPr (PowerPoint also
    /// names the same part in a p14:media extension), resolved through the slide's relationships.
    pub(super) fn media_of(&mut self, part: &str, n: &Node, poster: Option<Picture>) -> Option<SMedia> {
        let nv_pr = first_all(n, "p:nvPr")?;
        let mut kind: Option<i32> = None;
        let mut rid: Option<String> = None;
        if let Some(v) = nv_pr.child("a:videoFile") {
            kind = Some(media::VIDEO);
            rid = v.attr("r:link").map(|s| s.to_string());
        }
        if let Some(v) = nv_pr.child("a:audioFile") {
            kind = Some(media::AUDIO);
            rid = v.attr("r:link").map(|s| s.to_string());
        }
        if rid.is_none() {
            let ext = nv_pr.all("p:ext").into_iter().find(|e| e.children.iter().any(|c| c.name.ends_with(":media")));
            rid = ext.and_then(|e| e.children.iter().find(|c| c.name.ends_with(":media"))).and_then(|m| m.attr("r:embed")).map(|s| s.to_string());
        }
        let rid = rid?;
        let rel = self.rels(part).into_iter().find(|r| r.id == rid)?;
        let bytes = entry(self.entries, &rel.target)?.to_vec();
        let ext = after_last(&rel.target, '.').to_string();
        let k = kind.unwrap_or_else(|| if rel.ty.contains("audio") { media::AUDIO } else { media::kind_of("", &ext) });
        Some(SMedia {
            kind: k,
            mime: media::mime_of(&ext, k),
            bytes,
            poster,
            name: after_last(&rel.target, '/').to_string(),
        })
    }

    /// Box of a shape: its own xfrm, else the first one up the placeholder chain.
    /// Returns slide fractions (x, y, w, h, rotation).
    pub(super) fn box_of(&self, chain: &[Node], xf: Xf, frame: bool) -> Option<[f32; 5]> {
        for (i, n) in chain.iter().enumerate() {
            let x = if frame {
                n.child("p:xfrm")
            } else {
                n.child("p:spPr").or_else(|| n.child("p:grpSpPr")).and_then(|p| p.child("a:xfrm"))
            };
            let Some(x) = x else { continue };
            let (Some(off), Some(ext)) = (x.child("a:off"), x.child("a:ext")) else { continue };
            let (Some(ox), Some(oy), Some(cx), Some(cy)) =
                (attr_f(off, "x"), attr_f(off, "y"), attr_f(ext, "cx"), attr_f(ext, "cy"))
            else {
                continue;
            };
            let t = if i == 0 { xf } else { IDENTITY }; // layout / master boxes are already in slide space
            return Some([
                t.x(ox) / self.w_e,
                t.y(oy) / self.h_e,
                cx * t.sx / self.w_e,
                cy * t.sy / self.h_e,
                attr_f(x, "rot").unwrap_or(0.0) / 60000.0,
            ]);
        }
        None
    }

    pub(super) fn set_ptr_map(&mut self, root: &Node) {
        self.ptr_map.clear();
        let mut counts: HashMap<Option<i32>, usize> = HashMap::new();
        fn walk(n: &Node, map: &mut HashMap<usize, (Option<i32>, usize)>, counts: &mut HashMap<Option<i32>, usize>) {
            for c in &n.children {
                if c.name == "p:sp" || c.name == "p:cxnSp" {
                    let id = first_all(c, "p:cNvPr").and_then(|p| attr_i(p, "id"));
                    let occ = {
                        let e = counts.entry(id).or_insert(0);
                        let o = *e;
                        *e += 1;
                        o
                    };
                    map.insert(c as *const Node as usize, (id, occ));
                }
                walk(c, map, counts);
            }
        }
        walk(root, &mut self.ptr_map, &mut counts);
    }

    pub(super) fn slide(&mut self, slide_key: &str, root: &Node) -> SlideM {
        let layout_key = self.rel_of_type(slide_key, "slideLayout");
        let master_key = layout_key.as_deref().and_then(|k| self.rel_of_type(k, "slideMaster"));
        let layout = self.xml(layout_key.as_deref());
        let master = self.xml(master_key.as_deref());
        let th = self.theme_for(master_key.as_deref());
        let mut shapes: Vec<SShape> = Vec::new();

        // Background: slide, else layout, else master.
        let mut bg: Option<i32> = None;
        let layers: Vec<(Option<&Node>, Option<&str>)> = vec![
            (Some(root), Some(slide_key)),
            (layout.as_ref(), layout_key.as_deref()),
            (master.as_ref(), master_key.as_deref()),
        ];
        for (n, part) in layers {
            let Some(b) = n.and_then(|n| n.child("p:cSld")).and_then(|c| c.child("p:bg")) else { continue };
            if let Some(pr) = b.child("p:bgPr") {
                if let (Some(rid), Some(part)) = (
                    pr.child("a:blipFill").and_then(|f| f.child("a:blip")).and_then(|bl| bl.attr("r:embed")).map(|s| s.to_string()),
                    part,
                ) {
                    if let Some(pic) = self.picture(part, Some(&rid)) {
                        shapes.push(SShape { x: 0.0, y: 0.0, w: 1.0, h: 1.0, image: Some(pic), ..Default::default() });
                    }
                }
                bg = fill_color_of(Some(pr), &th);
                // A gradient is drawn as a shape over the whole slide (bg keeps its first colour).
                if pr.child("a:gradFill").is_some() {
                    if let Some(f) = fill_of_holder(pr, &th) {
                        shapes.push(SShape {
                            x: 0.0,
                            y: 0.0,
                            w: 1.0,
                            h: 1.0,
                            fill: bg,
                            look: Some(ShapeStyle { fill: Some(f), line: None, shadow: None, flip_h: false, flip_v: false }),
                            ..Default::default()
                        });
                    }
                }
            }
            if let Some(c) = b.child("p:bgRef").and_then(|r| r.children.first()) {
                bg = color_el(c, &th, None);
            }
            if bg.is_some() || !shapes.is_empty() {
                break;
            }
        }

        let master_tx = master.as_ref().and_then(|m| m.child("p:txStyles")).cloned();
        // Artwork of master and layout (not their placeholders, which are only templates).
        let show_master = root.child("p:cSld").is_some()
            && root.attr("showMasterSp") != Some("0")
            && layout.as_ref().and_then(|l| l.attr("showMasterSp")) != Some("0");
        if show_master {
            if let (Some(tree), Some(mk)) = (master.as_ref().and_then(|m| m.child("p:cSld")).and_then(|c| c.child("p:spTree")), master_key.as_deref()) {
                let tree = tree.clone();
                self.tree(&tree, mk, &th, IDENTITY, &mut shapes, true, &TreeMode::Artwork, None);
            }
        }
        if let (Some(tree), Some(lk)) = (layout.as_ref().and_then(|l| l.child("p:cSld")).and_then(|c| c.child("p:spTree")), layout_key.as_deref()) {
            let tree = tree.clone();
            self.tree(&tree, lk, &th, IDENTITY, &mut shapes, true, &TreeMode::Artwork, None);
        }

        let builds = click_builds(root);
        if let Some(tree) = root.child("p:cSld").and_then(|c| c.child("p:spTree")) {
            let layout_tree = layout.as_ref().and_then(|l| l.child("p:cSld")).and_then(|c| c.child("p:spTree"));
            let master_tree = master.as_ref().and_then(|m| m.child("p:cSld")).and_then(|c| c.child("p:spTree"));
            let mode = TreeMode::Slide { layout_tree, master_tree, master_tx: master_tx.as_ref() };
            self.tree(tree, slide_key, &th, IDENTITY, &mut shapes, false, &mode, Some(&builds));
        }
        SlideM { shapes, bg, ..Default::default() }
    }

    pub(super) fn ctx_for(&self, n: &Node, th: &ThemeInfo, artwork: bool, mode: &TreeMode) -> Ctx {
        match mode {
            TreeMode::Slide { layout_tree, master_tree, master_tx } => {
                let ph = ph_of(n);
                let lay = ph.as_ref().and_then(|p| find_ph(*layout_tree, p, true));
                let mas = ph.as_ref().and_then(|p| find_ph(*master_tree, p, false));
                let mut chain = vec![n.clone()];
                if let Some(l) = lay {
                    chain.push(l);
                }
                if let Some(m) = mas {
                    chain.push(m);
                }
                let tx_style = match &ph {
                    None => master_tx.and_then(|t| t.child("p:otherStyle")).cloned(),
                    Some(p) if norm_ph(&p.ty) == "title" => master_tx.and_then(|t| t.child("p:titleStyle")).cloned(),
                    Some(p) if norm_ph(&p.ty) == "body" => master_tx.and_then(|t| t.child("p:bodyStyle")).cloned(),
                    Some(_) => master_tx.and_then(|t| t.child("p:otherStyle")).cloned(),
                };
                Ctx {
                    th: th.clone(),
                    chain,
                    tx_style,
                    is_title: ph.as_ref().is_some_and(|p| norm_ph(&p.ty) == "title"),
                    is_ph: ph.is_some(),
                    style_node: n.child("p:style").cloned(),
                    artwork,
                }
            }
            TreeMode::Artwork => Ctx {
                th: th.clone(),
                chain: vec![n.clone()],
                tx_style: None,
                is_title: false,
                is_ph: false,
                style_node: n.child("p:style").cloned(),
                artwork,
            },
        }
    }

    pub(super) fn tree(
        &mut self,
        t: &Node,
        part: &str,
        th: &ThemeInfo,
        xf: Xf,
        out: &mut Vec<SShape>,
        artwork: bool,
        mode: &TreeMode,
        builds: Option<&HashMap<i32, (i32, i32)>>,
    ) {
        for n in &t.children {
            let from = out.len();
            match n.name.as_str() {
                "p:sp" | "p:cxnSp" => {
                    if !(artwork && ph_of(n).is_some()) {
                        let ctx = self.ctx_for(n, th, artwork, mode);
                        // A shape filled with a picture shows the picture, cut to the shape (before: not drawn at all).
                        self.pic_fill = n.child("p:spPr").and_then(|p| p.child("a:blipFill")).and_then(|bf| {
                            let rid = bf.child("a:blip").and_then(|b| b.attr("r:embed")).map(|s| s.to_string());
                            let pic = self.picture(part, rid.as_deref())?;
                            Some((pic, crop_of_fill(bf), opacity_of_fill(bf)))
                        });
                        self.shape(n, &ctx, xf, out);
                        self.pic_fill = None;
                    }
                }
                "p:pic" => {
                    if !(artwork && ph_of(n).is_some()) {
                        if let Some(b) = self.box_of(std::slice::from_ref(n), xf, false) {
                            let rid = first_all(n, "a:blip").and_then(|bl| bl.attr("r:embed")).map(|s| s.to_string());
                            let poster = self.picture(part, rid.as_deref());
                            let media = self.media_of(part, n, poster.clone());
                            if poster.is_none() && media.is_none() {
                                // A picture that cannot be drawn (EMF, WMF, damaged or missing) is shown as a grey box
                                // at its place, so the slide keeps its layout and the gap does not look like a mistake.
                                out.push(picture_gap(b, n));
                            } else {
                                // The picture is cut to its shape (a rounded box, a circle, its own outline), as in PowerPoint.
                                let geom = geom_of(n.child("p:spPr"));
                                let mut sh = SShape { x: b[0], y: b[1], w: b[2], h: b[3], image: poster, rotation: b[4], geom, ..Default::default() };
                                if let Some(x) = n.child("p:spPr").and_then(|p| p.child("a:xfrm")) {
                                    sh.flip_h = x.attr("flipH") == Some("1");
                                    sh.flip_v = x.attr("flipV") == Some("1");
                                }
                                sh.media = media;
                                sh.alt_text = alt_of(n);
                                sh.crop = crop_of_node(n);
                                sh.opacity = n.child("p:blipFill").map_or(1.0, opacity_of_fill);
                                out.push(sh);
                            }
                        }
                    }
                }
                "p:grpSp" => {
                    let g = n.child("p:grpSpPr").and_then(|p| p.child("a:xfrm"));
                    let off = g.and_then(|g| g.child("a:off"));
                    let ext = g.and_then(|g| g.child("a:ext"));
                    let c_off = g.and_then(|g| g.child("a:chOff"));
                    let c_ext = g.and_then(|g| g.child("a:chExt"));
                    let f = |e: Option<&Node>, a: &str| e.and_then(|e| attr_f(e, a));
                    let sx = f(ext, "cx").unwrap_or(1.0) / f(c_ext, "cx").filter(|v| *v != 0.0).unwrap_or_else(|| f(ext, "cx").unwrap_or(1.0));
                    let sy = f(ext, "cy").unwrap_or(1.0) / f(c_ext, "cy").filter(|v| *v != 0.0).unwrap_or_else(|| f(ext, "cy").unwrap_or(1.0));
                    let inner = Xf {
                        ox: xf.x(f(off, "x").unwrap_or(0.0) - f(c_off, "x").unwrap_or(0.0) * sx),
                        oy: xf.y(f(off, "y").unwrap_or(0.0) - f(c_off, "y").unwrap_or(0.0) * sy),
                        sx: xf.sx * sx,
                        sy: xf.sy * sy,
                    };
                    // Groups deeper than MAX_GROUP_DEPTH are left out: each level is one more call, and a crafted
                    // file with hundreds of levels used up a worker thread's stack.
                    if self.group_depth < MAX_GROUP_DEPTH {
                        self.group_depth += 1;
                        self.tree(n, part, th, inner, out, artwork, mode, None);
                        self.group_depth -= 1;
                    }
                }
                "p:graphicFrame" => self.frame(n, part, th, xf, out),
                "mc:AlternateContent" => {
                    if let Some(fb) = n.child("mc:Fallback") {
                        self.tree(fb, part, th, xf, out, artwork, mode, None);
                    }
                }
                _ => {}
            }
            if let Some(builds) = builds {
                let id = first_all(n, "p:cNvPr").and_then(|p| attr_i(p, "id"));
                let b = id.and_then(|i| builds.get(&i));
                let name = first_all(n, "p:cNvPr").and_then(|p| p.attr("name")).map(|s| s.to_string());
                for sh in &mut out[from..] {
                    sh.key = id;
                    sh.build = b.map_or(0, |b| b.0);
                    sh.effect = b.map_or(effects::FADE, |b| b.1);
                    sh.name = name.clone();
                }
            }
        }
    }

    pub(super) fn frame(&mut self, n: &Node, part: &str, th: &ThemeInfo, xf: Xf, out: &mut Vec<SShape>) {
        let Some(b) = self.box_of(std::slice::from_ref(n), xf, true) else { return };
        let Some(data) = first_all(n, "a:graphicData") else { return };
        if let Some(tbl) = data.child("a:tbl") {
            let rows: Vec<Vec<String>> = tbl
                .kids("a:tr")
                .map(|tr| tr.kids("a:tc").map(|tc| tc.all("a:t").iter().map(|t| t.text.as_str()).collect()).collect())
                .collect();
            if rows.is_empty() {
                return;
            }
            let style = self.table_style(tbl, th);
            let n_rows = rows.len();
            let n_cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
            let fills: Vec<Vec<Option<i32>>> = tbl
                .kids("a:tr")
                .enumerate()
                .map(|(r, tr)| {
                    tr.kids("a:tc")
                        .enumerate()
                        .map(|(c, tc)| {
                            let pr = tc.child("a:tcPr");
                            if has_fill_spec(pr) {
                                fill_color_of(pr, th)
                            } else {
                                style.as_ref().and_then(|s| s.fill(r, c, n_rows, n_cols))
                            }
                        })
                        .collect()
                })
                .collect();
            let edge = first_all(tbl, "a:tcPr")
                .and_then(|pr| pr.child("a:lnL"))
                .and_then(|ln| fill_color_of(Some(ln), th))
                .or_else(|| style.as_ref().and_then(|s| s.line));
            let mut sh = SShape {
                x: b[0],
                y: b[1],
                w: b[2],
                h: b[3],
                table: Some(rows),
                line: Some(edge.or_else(|| th.scheme.get("dk1").copied()).unwrap_or(0xFF00_0000u32 as i32)),
                table_fill: fills.iter().any(|r| r.iter().any(|f| f.is_some())).then_some(fills),
                ..Default::default()
            };
            sh.alt_text = alt_of(n);
            out.push(sh);
            return;
        }
        let chart_rid = first_all(data, "c:chart").and_then(|c| c.attr("r:id")).map(|s| s.to_string());
        let chart_key = self.rel_target(part, chart_rid.as_deref());
        let Some(chart_xml) = self.xml(chart_key.as_deref()) else { return };
        let colors = |n: &Node| color_el(n, th, None).map(|c| c as u32);
        let accents = (1..=6).filter_map(|i| th.scheme.get(&format!("accent{i}")).map(|c| *c as u32)).collect();
        let look = crate::plot::read(&chart_xml, &colors, accents).map(std::sync::Arc::new);
        // A kind that only the look knows (a scatter chart, a radar) has no plain values.
        let plain = chart_of_node(&chart_xml).or_else(|| look.as_ref().filter(|l| !l.groups.is_empty()).map(|_| SChart::default()));
        if let Some(mut chart) = plain {
            chart.look = look;
            let mut sh = SShape { x: b[0], y: b[1], w: b[2], h: b[3], chart: Some(chart), ..Default::default() };
            sh.alt_text = alt_of(n);
            out.push(sh);
        }
    }

    pub(super) fn table_style(&mut self, tbl: &Node, th: &ThemeInfo) -> Option<TblStyle> {
        let pr = tbl.child("a:tblPr")?;
        let lst = self.xml(Some("ppt/tableStyles.xml"));
        let id = pr.child("a:tableStyleId").map(|n| n.text.trim().to_string()).filter(|s| !s.is_empty())?;
        let st = lst.as_ref()?.kids("a:tblStyle").find(|s| s.attr("styleId") == Some(id.as_str()))?;
        let mut parts: HashMap<String, i32> = HashMap::new();
        for p in &st.children {
            if let Some(f) = p.child("a:tcStyle").and_then(|t| t.child("a:fill")) {
                if let Some(c) = fill_color_of(Some(f), th) {
                    parts.insert(p.name.strip_prefix("a:").unwrap_or(&p.name).to_string(), c);
                }
            }
        }
        let flags: HashSet<String> = ["firstRow", "lastRow", "firstCol", "lastCol", "bandRow", "bandCol"]
            .iter()
            .filter(|f| matches!(pr.attr(f), Some("1" | "true")))
            .map(|f| f.to_string())
            .collect();
        let bdr = st.child("a:wholeTbl").and_then(|w| w.child("a:tcStyle")).and_then(|t| t.child("a:tcBdr"));
        let line = bdr
            .and_then(|b| b.child("a:insideH").or_else(|| b.child("a:top")))
            .and_then(|e| e.child("a:ln"))
            .and_then(|ln| fill_color_of(Some(ln), th));
        Some(TblStyle { parts, flags, line })
    }
}

/// A table style from ppt/tableStyles.xml, turned on by the table's firstRow / bandRow / ... flags.
pub(super) struct TblStyle {
    pub(super) parts: HashMap<String, i32>,
    pub(super) flags: HashSet<String>,
    pub(super) line: Option<i32>,
}
impl TblStyle {
    pub(super) fn fill(&self, r: usize, c: usize, n_rows: usize, n_cols: usize) -> Option<i32> {
        let on = |f: &str| self.flags.contains(f);
        let mut out = self.parts.get("wholeTbl").copied();
        if on("bandCol") {
            let k = c as i32 - if on("firstCol") { 1 } else { 0 };
            if k >= 0 {
                if let Some(v) = self.parts.get(if k % 2 == 0 { "band1V" } else { "band2V" }) {
                    out = Some(*v);
                }
            }
        }
        if on("bandRow") {
            let k = r as i32 - if on("firstRow") { 1 } else { 0 };
            if k >= 0 {
                if let Some(v) = self.parts.get(if k % 2 == 0 { "band1H" } else { "band2H" }) {
                    out = Some(*v);
                }
            }
        }
        if on("lastCol") && c + 1 == n_cols {
            if let Some(v) = self.parts.get("lastCol") {
                out = Some(*v);
            }
        }
        if on("firstCol") && c == 0 {
            if let Some(v) = self.parts.get("firstCol") {
                out = Some(*v);
            }
        }
        if on("lastRow") && r + 1 == n_rows {
            if let Some(v) = self.parts.get("lastRow") {
                out = Some(*v);
            }
        }
        if on("firstRow") && r == 0 {
            if let Some(v) = self.parts.get("firstRow") {
                out = Some(*v);
            }
        }
        out
    }
}

/// A fill element of `holder` (p:bgPr, p:spPr) read with the theme (the Kotlin `SlideLook.fillOf`).
pub(super) fn fill_of_holder(holder: &Node, th: &ThemeInfo) -> Option<Fill> {
    let mut sp = Node::new("p:spPr", &[]);
    for c in &holder.children {
        if ["a:noFill", "a:solidFill", "a:gradFill", "a:blipFill", "a:pattFill"].contains(&c.name.as_str()) {
            sp.add(c.clone());
        }
    }
    style::fill_with(&sp, &th.color_scheme())
}

impl<'a> Reader<'a> {
    pub(super) fn shape(&mut self, sp: &Node, c: &Ctx, xf: Xf, out: &mut Vec<SShape>) {
        let b = match self.box_of(&c.chain, xf, false) {
            Some(b) => b,
            None if c.is_ph => {
                if c.is_title {
                    [0.06, 0.06, 0.88, 0.18, 0.0]
                } else {
                    [0.06, 0.27, 0.88, 0.64, 0.0]
                }
            }
            None => return,
        };
        let sp_pr = sp.child("p:spPr");
        let style = c.style_node.as_ref();
        let fill = if has_fill_spec(sp_pr) {
            fill_color_of(sp_pr, &c.th)
        } else if let Some(style) = style {
            style
                .child("a:fillRef")
                .filter(|f| f.attr("idx") != Some("0"))
                .and_then(|f| f.children.first())
                .and_then(|e| color_el(e, &c.th, None))
        } else {
            None
        };
        let ln = sp_pr.and_then(|p| p.child("a:ln"));
        let line = if ln.is_some_and(|l| l.child("a:noFill").is_some()) {
            None
        } else if ln.is_some() && has_fill_spec(ln) {
            fill_color_of(ln, &c.th)
        } else if let Some(style) = style {
            style
                .child("a:lnRef")
                .filter(|f| f.attr("idx") != Some("0"))
                .and_then(|f| f.children.first())
                .and_then(|e| color_el(e, &c.th, None))
        } else {
            None
        };
        let font_ref_color = style
            .and_then(|s| s.child("a:fontRef"))
            .and_then(|f| f.children.first())
            .and_then(|e| color_el(e, &c.th, None));
        let geom = geom_of(sp_pr);
        let xfo = sp_pr.and_then(|p| p.child("a:xfrm"));

        let bodies: Vec<&Node> = c.chain.iter().filter_map(|n| n.child("p:txBody")).collect();
        let anchor = bodies
            .iter()
            .find_map(|b| b.child("a:bodyPr").and_then(|p| p.attr("anchor")))
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                if c.is_title {
                    "ctr".into()
                } else if !c.is_ph && geom != "rect" {
                    "ctr".into()
                } else {
                    "t".into()
                }
            });
        let font_scale = bodies
            .iter()
            .find_map(|b| {
                b.child("a:bodyPr")
                    .and_then(|p| p.child("a:normAutofit"))
                    .and_then(|n| attr_f(n, "fontScale"))
            })
            // PowerPoint shrinks text to 1 to 100 %. A scale of 0, a negative one or one that is not a number is a
            // damaged file: the text keeps its own size (before: size 0, then the 18 pt fallback for every line).
            .map_or(1.0, |v| {
                let f = v / 100000.0;
                if f.is_finite() && f > 0.0 { f.clamp(0.01, 1.0) } else { 1.0 }
            });
        let mut lines: Vec<SLine> = Vec::new();
        let mut counters = [0i32; 10];
        let paras: Vec<&Node> = sp.child("p:txBody").map_or(Vec::new(), |b| b.kids("a:p").collect());
        for (para_idx, p) in paras.iter().enumerate() {
            let runs: Vec<&Node> = p.children.iter().filter(|r| r.name == "a:r" || r.name == "a:fld").collect();
            let mut text = String::new();
            for r in &p.children {
                match r.name.as_str() {
                    "a:r" | "a:fld" => text.push_str(r.child("a:t").map_or("", |t| t.text.as_str())),
                    "a:br" => text.push('\n'),
                    _ => {}
                }
            }
            let p_pr = p.child("a:pPr");
            let lvl = p_pr.and_then(|n| attr_i(n, "lvl")).unwrap_or(0).clamp(0, 8);
            let blank = text.trim().is_empty();
            if blank && (!self.exact || c.artwork) {
                for x in &mut counters[(lvl as usize + 1)..] {
                    *x = 0;
                }
                continue;
            }
            let lp = format!("a:lvl{}pPr", lvl + 1);
            // pChain: the paragraph's own pPr, each body's list style for this level, the master text style.
            let mut p_chain: Vec<&Node> = Vec::new();
            if let Some(p_pr) = p_pr {
                p_chain.push(p_pr);
            }
            for body in &bodies {
                if let Some(n) = body.child("a:lstStyle").and_then(|l| l.child(&lp)) {
                    p_chain.push(n);
                }
            }
            let shape_chain_len = p_chain.len();
            if let Some(n) = c.tx_style.as_ref().and_then(|t| t.child(&lp)) {
                p_chain.push(n);
            }
            let r_pr = runs.first().map_or_else(|| p.child("a:endParaRPr"), |r| r.child("a:rPr"));
            let defs: Vec<&Node> = p_chain.iter().filter_map(|n| n.child("a:defRPr")).collect();
            let attr_of = |r_pr: Option<&Node>, a: &str| -> Option<String> {
                r_pr.and_then(|r| r.attr(a)).or_else(|| defs.iter().find_map(|d| d.attr(a))).map(Into::into)
            };
            let size_of = |r_pr: Option<&Node>| (attr_of(r_pr, "sz").and_then(|v| v.parse::<f32>().ok()).map_or(if c.is_title { 44.0 } else { 18.0 }, |v| v / 100.0)) * font_scale;
            let size = size_of(r_pr);
            // Precedence: the run, the shape's own list styles, the shape style's font colour, then the
            // master text styles.
            let shape_defs: Vec<&Node> = p_chain[..shape_chain_len].iter().filter_map(|n| n.child("a:defRPr")).collect();
            let color_of = |r_pr: Option<&Node>| r_pr
                .and_then(|r| fill_color_of(Some(r), &c.th))
                .or_else(|| shape_defs.iter().find_map(|d| fill_color_of(Some(d), &c.th)))
                .or(font_ref_color)
                .or_else(|| {
                    c.tx_style
                        .as_ref()
                        .and_then(|t| t.child(&lp))
                        .and_then(|n| n.child("a:defRPr"))
                        .and_then(|d| fill_color_of(Some(d), &c.th))
                })
                .or_else(|| {
                    if c.is_ph {
                        c.th.scheme.get(c.th.map.get("tx1").map_or("dk1", |s| s.as_str())).copied()
                    } else {
                        None
                    }
                });
            let algn = p_chain.iter().find_map(|n| n.attr("algn"));
            // Bullets: the nearest level that says anything decides (buNone switches them off).
            let bu = p_chain.iter().find(|n| {
                n.child("a:buNone").is_some() || n.child("a:buChar").is_some() || n.child("a:buAutoNum").is_some()
            });
            let list = bu.map_or(0, |b| if b.child("a:buChar").is_some() { 1 } else if b.child("a:buAutoNum").is_some() { 2 } else { 0 });
            // An empty paragraph shows none.
            let bu = bu.filter(|_| !blank);
            let mut bullet = false;
            let mut ch = "•".to_string();
            let mut prefix = String::new();
            if let Some(bu_char) = bu.and_then(|b| b.child("a:buChar")) {
                bullet = true;
                ch = bu_char.attr("char").map(map_bullet).unwrap_or_else(|| "•".into());
            } else if let Some(auto) = bu.and_then(|b| b.child("a:buAutoNum")) {
                counters[lvl as usize] += 1;
                for x in &mut counters[(lvl as usize + 1)..] {
                    *x = 0;
                }
                prefix = format!("{} ", auto_num(auto.attr("type").unwrap_or("arabicPeriod"), counters[lvl as usize]));
            }
            if bu.is_none_or(|b| b.child("a:buAutoNum").is_none()) {
                for x in &mut counters[(lvl as usize)..] {
                    *x = 0;
                }
            }
            let font_of = |r_pr: Option<&Node>| r_pr
                .and_then(|r| r.child("a:latin"))
                .or_else(|| defs.iter().find_map(|d| d.child("a:latin")))
                .and_then(|l| l.attr("typeface"))
                .filter(|t| !t.starts_with('+'))
                .map(|s| s.to_string());
            // Space before / after: points (spcPts, 1/100 pt) or a share of the font size (spcPct); -1 when no level says.
            let para_space = |name: &str| -> f32 {
                p_chain
                    .iter()
                    .find_map(|n| n.child(name))
                    .and_then(|sp| {
                        if let Some(v) = sp.child("a:spcPts").and_then(|v| attr_f(v, "val")) {
                            Some(v / 100.0)
                        } else {
                            sp.child("a:spcPct").and_then(|v| attr_f(v, "val")).map(|v| v / 100000.0 * size)
                        }
                    })
                    .filter(|v| v.is_finite())
                    .map_or(-1.0, |v| v.clamp(0.0, 1000.0))
            };
            let spacing = p_chain
                .iter()
                .find_map(|n| {
                    n.child("a:lnSpc")
                        .and_then(|l| l.child("a:spcPct"))
                        .and_then(|s| attr_f(s, "val"))
                })
                .map_or(1.0, |v| v / 100000.0);
            // A field (slide number, date) is kept, not typed over; artwork lines are not editable.
            let ref_id = if c.artwork || p.child("a:fld").is_some() {
                None
            } else if let Some(refs) = self.refs.as_deref_mut() {
                let (shape_id, occ) = self.ptr_map.get(&(sp as *const Node as usize)).copied().unwrap_or((None, 0));
                Some(refs.assign(RefLoc { slide_key: self.cur_slide.clone(), shape_id, occ, para: para_idx }))
            } else {
                None
            };
            let look = |r_pr: Option<&Node>, end: usize| SRun {
                end,
                size_pt: size_of(r_pr),
                bold: attr_of(r_pr, "b").as_deref() == Some("1"),
                italic: attr_of(r_pr, "i").as_deref() == Some("1"),
                underline: attr_of(r_pr, "u").is_some_and(|u| u != "none"),
                color: color_of(r_pr),
                font: font_of(r_pr),
            };
            let first = look(r_pr, 0);
            let mut parts: Vec<SRun> = Vec::new();
            let mut end = 0;
            for r in &p.children {
                match r.name.as_str() {
                    "a:r" | "a:fld" => {
                        let n = r.child("a:t").map_or(0, |t| t.text.len());
                        end += n;
                        let l = look(r.child("a:rPr"), end);
                        match parts.last_mut() {
                            Some(last) if (SRun { end, ..last.clone() }) == l => last.end = end,
                            _ if n > 0 => parts.push(l),
                            _ => {}
                        }
                    }
                    "a:br" => {
                        end += 1;
                        if let Some(l) = parts.last_mut() {
                            l.end = end;
                        }
                    }
                    _ => {}
                }
            }
            if parts.len() < 2 {
                parts.clear();
            }
            lines.push(SLine {
                runs: parts,
                list,
                text: format!("{prefix}{text}"),
                size_pt: size,
                bold: first.bold,
                bullet,
                color: first.color,
                ref_id,
                italic: first.italic,
                align: match algn {
                    Some("ctr") => 1,
                    Some("r") => 2,
                    Some("l" | "just" | "dist") => 0,
                    _ => -1,
                },
                level: lvl,
                bullet_char: ch,
                underline: first.underline,
                prefix,
                font: first.font,
                spacing: spacing.clamp(0.5, 3.0),
                space_before: para_space("a:spcBef"),
                space_after: para_space("a:spcAft"),
            });
        }
        let pic_fill = self.pic_fill.take();
        // A shape of a Word drawing has its text elsewhere, and says so in its description.
        let words = sp.child("p:nvSpPr").and_then(|n| n.child("p:cNvPr")).and_then(|n| n.attr("descr")).is_some_and(|d| d.starts_with('\u{1}'));
        if lines.is_empty() && fill.is_none() && line.is_none() && pic_fill.is_none() && !words {
            return;
        }
        // How the text sits in the box (the first bodyPr up the placeholder chain that says).
        let body_attr = |k: &str| bodies.iter().find_map(|b| b.child("a:bodyPr").and_then(|p| attr_f(p, k)));
        let text_fit = bodies
            .iter()
            .find_map(|b| {
                let p = b.child("a:bodyPr")?;
                if p.child("a:normAutofit").is_some() {
                    Some(1)
                } else if p.child("a:spAutoFit").is_some() {
                    Some(2)
                } else if p.child("a:noAutofit").is_some() {
                    Some(0)
                } else {
                    None
                }
            })
            .unwrap_or(0);
        let insets = vec![
            body_attr("lIns").unwrap_or(91440.0) / EMU,
            body_attr("tIns").unwrap_or(45720.0) / EMU,
            body_attr("rIns").unwrap_or(91440.0) / EMU,
            body_attr("bIns").unwrap_or(45720.0) / EMU,
        ];
        let wrap = bodies.iter().find_map(|b| b.child("a:bodyPr").and_then(|p| p.attr("wrap"))) != Some("none");
        let mut sh = SShape {
            text_fit,
            insets,
            wrap,
            x: b[0],
            y: b[1],
            w: b[2],
            h: b[3],
            lines,
            fill,
            center: false,
            geom,
            anchor: match anchor.as_str() {
                "ctr" => 1,
                "b" => 2,
                _ => 0,
            },
            line,
            rotation: b[4],
            look: look_of(sp_pr, &c.th, line),
            ..Default::default()
        };
        sh.flip_h = xfo.is_some_and(|x| x.attr("flipH") == Some("1"));
        sh.flip_v = xfo.is_some_and(|x| x.attr("flipV") == Some("1"));
        sh.adj = sp_pr
            .and_then(|p| p.child("a:prstGeom"))
            .and_then(|g| g.child("a:avLst"))
            .map_or(Vec::new(), |av| {
                av.kids("a:gd")
                    .filter_map(|gd| gd.attr("fmla").and_then(|f| f.strip_prefix("val ")).and_then(|v| v.trim().parse().ok()))
                    .collect()
            });
        sh.head = line_end(ln.and_then(|l| l.child("a:headEnd")));
        sh.tail = line_end(ln.and_then(|l| l.child("a:tailEnd")));
        sh.line_w = ln.and_then(|l| attr_f(l, "w")).unwrap_or(0.0) / EMU;
        sh.alt_text = alt_of(sp);
        sh.connector = connector_of_node(sp);
        if let Some((pic, crop, opacity)) = pic_fill {
            sh.image = Some(pic);
            sh.crop = crop;
            sh.opacity = opacity;
        }
        out.push(sh);
    }
}

/// The full look of a shape (gradient, transparency, outline width / dash / ends, shadow), read in Rust;
/// null when the shape's own spPr says nothing beyond plain colours. An outline whose colour comes from
/// the shape style keeps `line`.
pub(super) fn look_of(sp_pr: Option<&Node>, th: &ThemeInfo, line: Option<i32>) -> Option<ShapeStyle> {
    let sp_pr = sp_pr?;
    let ln = sp_pr.child("a:ln");
    let rich = sp_pr.child("a:gradFill").is_some()
        || !sp_pr.all("a:alpha").is_empty()
        || ln.is_some()
        || sp_pr.child("a:effectLst").and_then(|e| e.child("a:outerShdw")).is_some();
    if !rich {
        return None;
    }
    let mut s = style::style_from_sppr_with(node_xml(sp_pr).as_bytes(), &th.color_scheme());
    if let (Some(l), Some(ln)) = (&mut s.line, ln) {
        if !has_fill_spec(Some(ln)) {
            l.color = line.map(|c| c as u32);
        }
    }
    Some(s)
}

/// Wingdings and Symbol bullet characters mapped to ordinary Unicode ones.
pub(super) fn map_bullet(c: &str) -> String {
    match c {
        "§" => "▪".into(),
        "Ø" => "➢".into(),
        "ü" => "✓".into(),
        "q" => "❑".into(),
        "v" => "❖".into(),
        "n" => "■".into(),
        "l" => "●".into(),
        "" => "•".into(),
        other => other.to_string(),
    }
}

pub(super) fn auto_num(ty: &str, n: i32) -> String {
    fn alpha(k: i32) -> String {
        let mut x = k;
        let mut sb = String::new();
        while x > 0 {
            sb.insert(0, (b'a' + ((x - 1) % 26) as u8) as char);
            x = (x - 1) / 26;
        }
        sb
    }
    fn roman(k: i32) -> String {
        let mut x = k;
        let v = [1000, 900, 500, 400, 100, 90, 50, 40, 10, 9, 5, 4, 1];
        let s = ["m", "cm", "d", "cd", "c", "xc", "l", "xl", "x", "ix", "v", "iv", "i"];
        let mut sb = String::new();
        for i in 0..v.len() {
            while x >= v[i] {
                sb.push_str(s[i]);
                x -= v[i];
            }
        }
        sb
    }
    let core = if ty.starts_with("alphaLc") {
        alpha(n)
    } else if ty.starts_with("alphaUc") {
        alpha(n).to_uppercase()
    } else if ty.starts_with("romanLc") {
        roman(n)
    } else if ty.starts_with("romanUc") {
        roman(n).to_uppercase()
    } else {
        n.to_string()
    };
    if ty.ends_with("ParenBoth") {
        format!("({core})")
    } else if ty.ends_with("ParenR") {
        format!("{core})")
    } else if ty.ends_with("Plain") {
        core
    } else {
        format!("{core}.")
    }
}

/// The legacy simple slide reader (`Pptx.parseSlide`), kept as the fallback for packages the
/// layout-aware reader cannot follow. Only called from tests and as a safety net.
#[allow(dead_code)]
pub(super) fn parse_slide(
    root: &Node,
    rels: &HashMap<String, String>,
    entries: &Entries,
    w_e: f32,
    h_e: f32,
    imgs: &mut HashMap<String, Option<Picture>>,
) -> SlideM {
    fn color(n: Option<&Node>) -> Option<i32> {
        n.and_then(|n| n.child("a:solidFill")).and_then(|f| rgb_of(Some(f)))
    }
    let bg = first_all(root, "p:bg")
        .and_then(|b| first_all(b, "a:srgbClr"))
        .and_then(|c| c.attr("val"))
        .and_then(hex_color);
    let mut shapes = Vec::new();
    if let Some(t) = first_all(root, "p:spTree") {
        let nodes: Vec<&Node> = t.all("p:sp").into_iter().chain(t.all("p:pic")).collect();
        for n in nodes {
            let sp_pr = n.child("p:spPr");
            let xf = sp_pr.and_then(|p| p.child("a:xfrm"));
            let off = xf.and_then(|x| x.child("a:off"));
            let ext = xf.and_then(|x| x.child("a:ext"));
            let ph = first_all(n, "p:ph").and_then(|p| p.attr("type"));
            let mut x = off.and_then(|o| attr_f(o, "x")).unwrap_or(f32::NAN) / w_e;
            let mut y = off.and_then(|o| attr_f(o, "y")).unwrap_or(f32::NAN) / h_e;
            let mut w = ext.and_then(|e| attr_f(e, "cx")).unwrap_or(f32::NAN) / w_e;
            let mut h = ext.and_then(|e| attr_f(e, "cy")).unwrap_or(f32::NAN) / h_e;
            let is_title = ph == Some("title") || ph == Some("ctrTitle");
            if x.is_nan() || w.is_nan() {
                if is_title {
                    x = 0.06;
                    y = 0.06;
                    w = 0.88;
                    h = 0.2;
                } else {
                    x = 0.06;
                    y = 0.28;
                    w = 0.88;
                    h = 0.64;
                }
            }
            if n.name == "p:pic" {
                let rid = first_all(n, "a:blip").and_then(|b| b.attr("r:embed"));
                let target = rid.and_then(|r| rels.get(r)).map(|t| {
                    if let Some(t) = t.strip_prefix('/') {
                        t.to_string()
                    } else {
                        format!("ppt/{}", t.strip_prefix("../").unwrap_or(t))
                    }
                });
                if let Some(target) = target {
                    if !imgs.contains_key(&target) {
                        let pic = entry(entries, &target).and_then(|b| Picture::of(b.to_vec()));
                        imgs.insert(target.clone(), pic);
                    }
                    if let Some(bm) = imgs.get(&target).cloned().flatten() {
                        shapes.push(SShape { x, y, w, h, image: Some(bm), ..Default::default() });
                    }
                }
                continue;
            }
            let mut lines = Vec::new();
            if let Some(body) = n.child("p:txBody") {
                for p in body.kids("a:p") {
                    let rs: Vec<&Node> = p.kids("a:r").collect();
                    let txt: String = rs.iter().map(|r| r.child("a:t").map_or("", |t| t.text.as_str())).collect();
                    if txt.trim().is_empty() {
                        continue;
                    }
                    let rpr = rs.first().and_then(|r| r.child("a:rPr"));
                    let size = rpr
                        .and_then(|r| attr_f(r, "sz"))
                        .map_or(if is_title { 36.0 } else if ph == Some("body") { 20.0 } else { 18.0 }, |v| v / 100.0);
                    lines.push(SLine {
                        text: txt,
                        size_pt: size,
                        bold: rpr.is_some_and(|r| r.attr("b") == Some("1")) || is_title,
                        bullet: p.child("a:pPr").and_then(|p| p.child("a:buChar")).is_some() || (ph == Some("body") && xf.is_none()),
                        color: color(rpr),
                        ..Default::default()
                    });
                }
            }
            let fill = color(sp_pr);
            if !lines.is_empty() || fill.is_some() {
                shapes.push(SShape {
                    x,
                    y,
                    w,
                    h,
                    lines,
                    fill,
                    center: is_title && ph == Some("ctrTitle"),
                    geom: geom_of(sp_pr),
                    ..Default::default()
                });
            }
        }
    }
    SlideM { shapes, bg, ..Default::default() }
}

/// The shapes of a drawing in a Word or Excel file. `tree` holds them under the names of a slide (p:sp, p:pic, p:grpSp,
/// p:graphicFrame), `entries` the parts that they name, and `part` is the part whose relationships give the names.
/// `w` and `h` are the size of the drawing in EMU; the places of the shapes are shares of it.
pub(crate) fn drawing_shapes(entries: &Entries, part: &str, tree: &Node, w: f32, h: f32) -> Vec<SShape> {
    let mut imgs = HashMap::new();
    let mut r = Reader::new(entries, w.max(1.0), h.max(1.0), &mut imgs, None);
    r.exact = true;
    let th = r.theme_for(Some(part));
    let mut out = Vec::new();
    r.tree(tree, part, &th, IDENTITY, &mut out, false, &TreeMode::Artwork, None);
    out
}
