//! Reading a slide as PowerPoint lays it out: placeholders inherited from layout and master, text styles, tables and charts.

use super::text::{on, TextFrom};
use super::*;

pub(super) struct Ctx {
    pub(super) th: ThemeInfo,
    pub(super) chain: Vec<Node>,
    /// The part of each node of the chain, and last the one of the text style.
    pub(super) parts: Vec<String>,
    pub(super) tx_style: Option<Node>,
    pub(super) is_title: bool,
    pub(super) is_ph: bool,
    pub(super) style_node: Option<Node>,
    pub(super) artwork: bool,
}

pub(super) enum TreeMode<'a> {
    Artwork,
    Slide { layout_tree: Option<&'a Node>, master_tree: Option<&'a Node>, master_tx: Option<&'a Node>, layout: &'a str, master: &'a str },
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
    /// The parts of the slides in their order, for links from slide to slide.
    pub(super) order: Vec<String>,
    /// The addresses outside the file that a part names.
    pub(super) outside: HashMap<String, HashMap<String, String>>,
    /// Every paragraph is a line, also an empty one (see `DeckEditor::set_exact`).
    pub(super) exact: bool,
    /// Shape node address -> (cNvPr id, occurrence among shapes with that id) on the current slide.
    pub(super) ptr_map: HashMap<usize, (Option<i32>, usize)>,
    /// The table cell whose text is read.
    pub(super) cell: Option<(usize, usize)>,
    /// Groups inside groups being read now (see MAX_GROUP_DEPTH).
    pub(super) group_depth: usize,
    /// The picture or pattern of the shape about to be read.
    pub(super) pic_fill: Option<PicFill>,
    /// The fill of the group around it (for a:grpFill).
    pub(super) group_fill: Option<Node>,
    /// The number that the slide shows; 0: not known.
    pub(super) number: i32,
    /// How many slides the deck has; 0: not known.
    pub(super) count: usize,
    /// The ground of the slide that is read: its colour, and the shape over the whole slide that shows a gradient or a picture.
    pub(super) ground: (Option<i32>, Option<SShape>),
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
            order: Vec::new(),
            outside: HashMap::new(),
            exact: false,
            ptr_map: HashMap::new(),
            cell: None,
            group_depth: 0,
            pic_fill: None,
            group_fill: None,
            number: 0,
            count: 0,
            ground: (None, None),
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
    /// Where a click on the words or the shape with this a:hlinkClick goes (see [`crate::slides::click`]).
    pub(super) fn click(&mut self, part: &str, h: Option<&Node>) -> Option<String> {
        let h = h?;
        let id = h.attr("r:id").unwrap_or("");
        let found = click_of(h, || {
            let to = self.rel_target(part, Some(id))?;
            self.order.iter().position(|k| *k == to)
        });
        if let Some(l) = found {
            return l;
        }
        if !self.outside.contains_key(part) {
            let all = self.xml(Some(&rel_key_of(part))).map(|r| r.kids("Relationship").filter(|r| r.attr("Type").is_none_or(|t| t.ends_with("/hyperlink"))).filter_map(|r| Some((r.attr("Id")?.to_string(), r.attr("Target")?.to_string()))).collect());
            self.outside.insert(part.to_string(), all.unwrap_or_default());
        }
        self.outside[part].get(id).filter(|t| !t.trim().is_empty()).cloned()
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
        let face = |t: &str| {
            let f = first_all(theme.as_ref()?, "a:fontScheme")?.child(t)?.child("a:latin")?.attr("typeface")?;
            Some(f.to_string()).filter(|f| !f.trim().is_empty())
        };
        let fonts = [face("a:majorFont"), face("a:minorFont")];
        let fmt = theme.as_ref().and_then(|t| first_all(t, "a:fmtScheme")).cloned().map(std::sync::Arc::new);
        ThemeInfo { scheme, map, fonts, fmt, part: theme_key }
    }

    /// The text style of the file for text that has no other (p:defaultTextStyle).
    pub(super) fn default_text(&mut self) -> Option<Node> {
        self.xml(Some("ppt/presentation.xml"))?.child("p:defaultTextStyle").cloned()
    }

    /// The colours for one slide or layout: its own colour map, when it has one.
    fn mapped_theme(&self, th: &ThemeInfo, part: Option<&Node>) -> ThemeInfo {
        let mut th = th.clone();
        if let Some(m) = part.and_then(|p| p.child("p:clrMapOvr")).and_then(|o| o.child("a:overrideClrMapping")) {
            th.map = m.attrs.iter().cloned().collect();
        }
        th
    }

    pub(super) fn picture(&mut self, part: &str, rid: Option<&str>) -> Option<Picture> {
        let target = self.rel_target(part, rid)?;
        if !self.imgs.contains_key(&target) {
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
                if holds_words(c) {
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
        let base = self.theme_for(master_key.as_deref());
        let th_layout = self.mapped_theme(&base, layout.as_ref());
        let th = self.mapped_theme(if layout.as_ref().is_some_and(|l| l.child("p:clrMapOvr").is_some()) { &th_layout } else { &base }, Some(root));
        let mut shapes: Vec<SShape> = Vec::new();

        // Background: slide, else layout, else master.
        let mut bg: Option<i32> = None;
        self.ground = (None, None);
        let layers = [(Some(root), Some(slide_key)), (layout.as_ref(), layout_key.as_deref()), (master.as_ref(), master_key.as_deref())];
        for (n, part) in layers {
            let (Some(b), Some(part)) = (n.and_then(|n| n.child("p:cSld")).and_then(|c| c.child("p:bg")), part) else { continue };
            let (color, shape) = self.background(b, part, &th);
            bg = color;
            self.ground = (color, shape.clone());
            shapes.extend(shape);
            if bg.is_some() || !shapes.is_empty() {
                break;
            }
        }

        let master_tx = master.as_ref().and_then(|m| m.child("p:txStyles")).cloned();
        // Artwork of master and layout (not their placeholders, which are only templates).
        let shows = |n: &Node| !matches!(n.attr("showMasterSp"), Some("0" | "false"));
        let show_layout = shows(root);
        let show_master = show_layout && root.child("p:cSld").is_some() && layout.as_ref().is_none_or(shows);
        if show_master {
            if let (Some(tree), Some(mk)) = (master.as_ref().and_then(|m| m.child("p:cSld")).and_then(|c| c.child("p:spTree")), master_key.as_deref()) {
                let tree = tree.clone();
                self.tree(&tree, mk, &base, IDENTITY, &mut shapes, true, &TreeMode::Artwork, None);
            }
        }
        if let (Some(tree), Some(lk), true) = (layout.as_ref().and_then(|l| l.child("p:cSld")).and_then(|c| c.child("p:spTree")), layout_key.as_deref(), show_layout) {
            let tree = tree.clone();
            self.tree(&tree, lk, &th_layout, IDENTITY, &mut shapes, true, &TreeMode::Artwork, None);
        }

        let builds = click_builds(root);
        if let Some(tree) = root.child("p:cSld").and_then(|c| c.child("p:spTree")) {
            let layout_tree = layout.as_ref().and_then(|l| l.child("p:cSld")).and_then(|c| c.child("p:spTree"));
            let master_tree = master.as_ref().and_then(|m| m.child("p:cSld")).and_then(|c| c.child("p:spTree"));
            let mode = TreeMode::Slide { layout_tree, master_tree, master_tx: master_tx.as_ref(), layout: layout_key.as_deref().unwrap_or(""), master: master_key.as_deref().unwrap_or("") };
            self.tree(tree, slide_key, &th, IDENTITY, &mut shapes, false, &mode, Some(&builds));
        }
        // The controls of a form stand beside the shapes; the file has a picture of each.
        if let Some(c) = root.child("p:cSld").and_then(|c| c.child("p:controls")) {
            self.tree(c, slide_key, &th, IDENTITY, &mut shapes, true, &TreeMode::Artwork, None);
        }
        SlideM { shapes, bg, ..Default::default() }
    }

    pub(super) fn ctx_for(&self, n: &Node, part: &str, th: &ThemeInfo, artwork: bool, mode: &TreeMode) -> Ctx {
        match mode {
            TreeMode::Slide { layout_tree, master_tree, master_tx, layout, master } => {
                let ph = ph_of(n);
                let lay = ph.as_ref().and_then(|p| find_ph(*layout_tree, p, true));
                let mas = ph.as_ref().and_then(|p| find_ph(*master_tree, p, false));
                let mut chain = vec![n.clone()];
                let mut parts = vec![part.to_string()];
                for (n, p) in [(lay, layout), (mas, master)] {
                    if let Some(n) = n {
                        chain.push(n);
                        parts.push(p.to_string());
                    }
                }
                parts.push(master.to_string());
                let tx_style = match &ph {
                    None => master_tx.and_then(|t| t.child("p:otherStyle")).cloned(),
                    Some(p) if norm_ph(&p.ty) == "title" => master_tx.and_then(|t| t.child("p:titleStyle")).cloned(),
                    Some(p) if norm_ph(&p.ty) == "body" => master_tx.and_then(|t| t.child("p:bodyStyle")).cloned(),
                    Some(_) => master_tx.and_then(|t| t.child("p:otherStyle")).cloned(),
                };
                Ctx {
                    th: th.clone(),
                    chain,
                    parts,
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
                parts: vec![part.to_string()],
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
            // A hidden object stays in the file and does not show.
            if is_hidden(n) {
                continue;
            }
            match n.name.as_str() {
                "p:sp" | "p:cxnSp" => {
                    if !(artwork && ph_of(n).is_some()) {
                        let ctx = self.ctx_for(n, part, th, artwork, mode);
                        // The shape with what its style takes from the theme and what a group gives to it.
                        let (own, fill_part) = props_with_layout(&ctx, part);
                        let mut full = ctx.th.with_style(own.as_ref(), ctx.style_node.as_ref());
                        if let (Some(f), Some(p)) = (&self.group_fill, full.as_mut().filter(|p| p.child("a:grpFill").is_some())) {
                            p.retain_children(|c| c.name != "a:grpFill");
                            p.add(f.clone());
                        }
                        let on_ground = matches!(n.attr("useBgFill"), Some("1" | "true"));
                        if on_ground {
                            // Any fill will do here: the one of the slide takes its place below.
                            let p = full.get_or_insert_with(|| Node::new("p:spPr", &[]));
                            p.retain_children(|c| !FILLS.contains(&c.name.as_str()));
                            let mut f = Node::new("a:solidFill", &[]);
                            f.add(Node::new("a:srgbClr", &[("val", "FFFFFF")]));
                            p.add(f);
                        }
                        // A shape filled with a picture shows the picture, cut to the shape (before: not drawn at all).
                        self.pic_fill = full.as_ref().and_then(|p| self.pic_fill_of(p, &fill_part, &ctx.th));
                        self.shape(n, full.as_ref(), &ctx, xf, out);
                        self.pic_fill = None;
                        if on_ground {
                            out[from..].iter_mut().for_each(|sh| self.fill_with_ground(sh));
                        }
                    }
                }
                "p:pic" => {
                    if !(artwork && ph_of(n).is_some()) {
                        // A picture in a place of the layout can take its box and its outline from there.
                        let ctx = self.ctx_for(n, part, th, artwork, mode);
                        if let Some(b) = self.box_of(&ctx.chain, xf, false) {
                            let own = props_with_layout(&ctx, part).0;
                            let rid = first_all(n, "a:blip").and_then(|bl| bl.attr("r:embed")).map(|s| s.to_string());
                            let poster = self.picture(part, rid.as_deref());
                            let media = self.media_of(part, n, poster.clone());
                            if poster.is_none() && media.is_none() {
                                // A picture that cannot be drawn (EMF, WMF, damaged or missing) is shown as a grey box
                                // at its place, so the slide keeps its layout and the gap does not look like a mistake.
                                out.push(picture_gap(b, n));
                            } else {
                                // The picture is cut to its shape (a rounded box, a circle, its own outline), as in PowerPoint.
                                let geom = geom_of(own.as_ref());
                                let mut sh = SShape { x: b[0], y: b[1], w: b[2], h: b[3], image: poster, rotation: b[4], geom, ..Default::default() };
                                if let Some(x) = n.child("p:spPr").and_then(|p| p.child("a:xfrm")) {
                                    sh.flip_h = x.attr("flipH") == Some("1");
                                    sh.flip_v = x.attr("flipV") == Some("1");
                                }
                                sh.media = media;
                                sh.recolor = first_all(n, "a:blip").map_or(Vec::new(), |b| recolor_of(b, th));
                                sh.look = look_of(own.as_ref(), th, None);
                                sh.adj = adjust_values(own.as_ref());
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
                        let pr = n.child("p:grpSpPr");
                        let own = pr.and_then(|p| p.children.iter().find(|c| matches!(c.name.as_str(), "a:solidFill" | "a:gradFill" | "a:blipFill" | "a:pattFill" | "a:noFill")));
                        let keep = self.group_fill.clone();
                        if pr.is_none_or(|p| p.child("a:grpFill").is_none()) {
                            self.group_fill = own.cloned();
                        }
                        self.tree(n, part, th, inner, out, artwork, mode, None);
                        self.group_fill = keep;
                        self.turn_group(g, xf, &mut out[from..]);
                        self.group_depth -= 1;
                    }
                }
                "p:graphicFrame" => self.frame(n, part, th, xf, out),
                "p:control" if artwork => self.tree(n, part, th, xf, out, artwork, mode, None),
                "mc:AlternateContent" => {
                    // Programs that do not know the newer form show the other one; a file without it has only the newer.
                    let shown = n.child("mc:Fallback").filter(|f| !f.children.is_empty()).or_else(|| n.child("mc:Choice"));
                    if let Some(s) = shown {
                        self.tree(s, part, th, xf, out, artwork, mode, None);
                    }
                }
                _ => {}
            }
            // A click on an object in a group goes where that object says, else where the group says.
            let about = n.children.first().and_then(|c| c.child("p:cNvPr")).and_then(|p| p.child("a:hlinkClick"));
            if let Some(link) = self.click(part, about) {
                for sh in &mut out[from..] {
                    sh.link.get_or_insert_with(|| link.clone());
                }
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

    /// The shape shows the ground of the slide at its place, and so it hides what is under it.
    fn fill_with_ground(&self, sh: &mut SShape) {
        let (color, over) = &self.ground;
        let color = color.unwrap_or(0xFFFF_FFFFu32 as i32);
        let mut fill = Fill::Solid(color as u32);
        if let Some(g) = over {
            if let (Some(p), None, None) = (&g.image, &g.tile, &g.crop) {
                sh.image = Some(p.clone());
                sh.recolor = g.recolor.clone();
                sh.opacity = g.opacity;
                sh.crop = Some(SCrop { left: sh.x, top: sh.y, right: 1.0 - sh.x - sh.w, bottom: 1.0 - sh.y - sh.h });
            }
            if let Some(f) = g.look.as_ref().and_then(|l| l.fill.clone()) {
                fill = part_of_gradient(f, sh);
            }
        }
        sh.fill = Some(color);
        sh.look.get_or_insert_with(Default::default).fill = Some(fill);
    }

    pub(super) fn frame(&mut self, n: &Node, part: &str, th: &ThemeInfo, xf: Xf, out: &mut Vec<SShape>) {
        let Some(b) = self.box_of(std::slice::from_ref(n), xf, true) else { return };
        let Some(data) = first_all(n, "a:graphicData") else { return };
        if let Some(tbl) = data.child("a:tbl") {
            if let Some(mut sh) = self.table(tbl, part, th, b, n) {
                sh.alt_text = alt_of(n);
                out.push(sh);
            }
            return;
        }
        if let Some(ids) = data.all_local("relIds").first() {
            self.smart_art(ids, part, th, b, out);
            return;
        }
        if first_all(data, "p:oleObj").is_some() {
            self.object(n, data, part, b, out);
            return;
        }
        let chart_rid = first_all(data, "c:chart").and_then(|c| c.attr("r:id")).map(|s| s.to_string());
        let chart_key = self.rel_target(part, chart_rid.as_deref());
        let Some(chart_xml) = self.xml(chart_key.as_deref()) else { return };
        // A chart can have its own names of the theme colours.
        let mut own = th.clone();
        if let Some(m) = chart_xml.child("c:clrMapOvr").filter(|m| !m.attrs.is_empty()) {
            own.map = m.attrs.iter().cloned().collect();
        }
        let th = &own;
        let colors = |n: &Node| color_el(n, th, None).map(|c| c as u32);
        let accents = (1..=6).filter_map(|i| th.scheme.get(&format!("accent{i}")).map(|c| *c as u32)).collect();
        let mut look = crate::plot::read(&chart_xml, &colors, accents);
        let back = chart_xml.child("c:spPr").and_then(|p| self.pic_fill_of(p, chart_key.as_deref()?, th));
        if let (Some(l), true) = (&mut look, back.is_some()) {
            l.back = crate::plot::Ink::None;
        }
        let look = look.map(std::sync::Arc::new);
        // A kind that only the look knows (a scatter chart, a radar) has no plain values.
        let plain = chart_of_node(&chart_xml).or_else(|| look.as_ref().filter(|l| !l.groups.is_empty()).map(|_| SChart::default()));
        if let Some(mut chart) = plain {
            chart.look = look;
            let mut sh = SShape { x: b[0], y: b[1], w: b[2], h: b[3], chart: Some(chart), ..Default::default() };
            if let Some(p) = back {
                p.put(&mut sh);
            }
            sh.alt_text = alt_of(n);
            out.push(sh);
        }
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
    style::fill_with(&mapped(&sp, th), &th.color_scheme())
}

impl<'a> Reader<'a> {
    /// `sp_pr` is the p:spPr of the shape with what its style takes from the theme.
    pub(super) fn shape(&mut self, sp: &Node, sp_pr: Option<&Node>, c: &Ctx, xf: Xf, out: &mut Vec<SShape>) {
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
        let font_ref = style.and_then(|s| s.child("a:fontRef")).and_then(|f| f.attr("idx")).and_then(|i| match i {
            "major" => c.th.fonts[0].clone(),
            "minor" => c.th.fonts[1].clone(),
            _ => None,
        });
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
        let (scale, less) = Self::fit_of(&bodies);
        let default = if c.is_ph { None } else { self.default_text() };
        let from = TextFrom {
            th: &c.th,
            styles: c.tx_style.iter().chain(&default).collect(),
            is_title: c.is_title,
            is_ph: c.is_ph,
            artwork: c.artwork,
            color: font_ref_color,
            font: font_ref,
            bold: None,
            italic: None,
            scale,
            less,
            // The bodies are the ones of the chain, each with its part.
            parts: &c.chain.iter().zip(&c.parts).filter(|x| x.0.child("p:txBody").is_some()).map(|x| x.1.clone()).chain(c.parts.last().cloned()).collect::<Vec<_>>(),
            bodies: if sp.child("p:txBody").is_some() { bodies.clone() } else { Vec::new() },
        };
        let lines = self.paras(&from, Some(sp));
        let pic_fill = self.pic_fill.take();
        // A shape of a Word drawing has its text elsewhere, and says so in its description.
        let words = sp.child("p:nvSpPr").and_then(|n| n.child("p:cNvPr")).and_then(|n| n.attr("descr")).is_some_and(|d| d.starts_with('\u{1}'));
        // An editor shows an empty place of the layout, so that a person can fill it. All others leave it out.
        let place = if self.exact && c.is_ph && !c.artwork && pic_fill.is_none() && lines.iter().all(|l| l.words().trim().is_empty()) { place_of(&c.chain) } else { None };
        if lines.is_empty() && fill.is_none() && line.is_none() && pic_fill.is_none() && !words && place.is_none() {
            return;
        }
        let mut sh = SShape {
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
            prompt: place.as_ref().and_then(|_| prompt_of(&c.chain)),
            place,
            ..Default::default()
        };
        Self::body_of(&mut sh, &bodies);
        sh.text_box = text_box_of(sp_pr);
        // The text of a SmartArt shape has a place of its own.
        if let Some(t) = sp.child("p:txXfrm") {
            let v = |n: &str, a: &str| t.child(n).and_then(|n| attr_f(n, a));
            if let (Some(x), Some(y), Some(w), Some(h), true) = (v("a:off", "x"), v("a:off", "y"), v("a:ext", "cx"), v("a:ext", "cy"), b[2] > 0.0 && b[3] > 0.0) {
                let (bw, bh) = (b[2] * self.w_e, b[3] * self.h_e);
                let (mut w, mut h) = (w * xf.sx, h * xf.sy);
                // The place is that on the page. The one in the shape turns with the shape.
                let (sx, sy) = ((b[0] * self.w_e) + bw / 2.0, (b[1] * self.h_e) + bh / 2.0);
                let (dx, dy) = (xf.x(x) + w / 2.0 - sx, xf.y(y) + h / 2.0 - sy);
                let (sin, cos) = (-b[4]).to_radians().sin_cos();
                let (cx, cy) = (bw / 2.0 + dx * cos - dy * sin, bh / 2.0 + dx * sin + dy * cos);
                let turn = (attr_f(t, "rot").unwrap_or(0.0) / 60_000.0).rem_euclid(180.0);
                if (turn - 90.0).abs() < 45.0 {
                    (w, h) = (h, w);
                }
                sh.text_box = Some([(cx - w / 2.0) / bw, (cy - h / 2.0) / bh, w / bw, h / bh]);
            }
            sh.text_turn += attr_f(t, "rot").unwrap_or(0.0) / 60_000.0;
        }
        sh.flip_h = xfo.is_some_and(|x| x.attr("flipH") == Some("1"));
        sh.flip_v = xfo.is_some_and(|x| x.attr("flipV") == Some("1"));
        sh.adj = adjust_values(sp_pr);
        sh.head = line_end(ln.and_then(|l| l.child("a:headEnd")));
        sh.tail = line_end(ln.and_then(|l| l.child("a:tailEnd")));
        sh.line_w = ln.and_then(|l| attr_f(l, "w")).unwrap_or(0.0) / EMU;
        sh.alt_text = alt_of(sp);
        sh.connector = connector_of_node(sp);
        if let Some(p) = pic_fill {
            p.put(&mut sh);
        }
        out.push(sh);
    }
}

/// The p:ph of a shape or a picture.
fn ph_node(n: &Node) -> Option<&Node> {
    ["p:nvSpPr", "p:nvPicPr", "p:nvGraphicFramePr"].iter().find_map(|h| n.child(h)?.child("p:nvPr")?.child("p:ph"))
}

/// The kind of an empty place: what its slide says, else its layout. A place without a type takes any content.
fn place_of(chain: &[Node]) -> Option<String> {
    ph_node(chain.first()?)?;
    Some(chain.iter().find_map(|n| ph_node(n)?.attr("type")).unwrap_or("obj").to_string())
}

/// The words that a layout shows in an empty place, when they are its own (hasCustomPrompt).
fn prompt_of(chain: &[Node]) -> Option<String> {
    let up = chain.iter().skip(1).find(|n| ph_node(n).is_some_and(|p| on(p.attr("hasCustomPrompt")) == Some(true)))?;
    let words = |p: &Node| -> String {
        p.children
            .iter()
            .map(|r| match r.name.as_str() {
                "a:br" => "\n",
                "a:r" | "a:fld" => r.child("a:t").map_or("", |t| t.text.as_str()),
                _ => "",
            })
            .collect()
    };
    let text = up.child("p:txBody")?.kids("a:p").map(words).collect::<Vec<_>>().join("\n");
    Some(text.trim().to_string()).filter(|t| !t.is_empty())
}

/// The p:spPr of a shape with the outline, fill, line and effects that a place takes from its layout and its master where
/// it says nothing itself, and the part that the fill is in.
fn props_with_layout(c: &Ctx, part: &str) -> (Option<Node>, String) {
    let mut out = c.chain[0].child("p:spPr").cloned();
    let mut fill_part = part.to_string();
    for (up, up_part) in c.chain.iter().zip(&c.parts).skip(1) {
        let Some(pr) = up.child("p:spPr") else { continue };
        let own = out.get_or_insert_with(|| Node::new("p:spPr", &[]));
        for tags in [&["a:custGeom", "a:prstGeom"][..], &FILLS[..], &["a:ln"][..], &["a:effectLst", "a:effectDag"][..]] {
            let there = |n: &Node| tags.iter().any(|t| n.child(t).is_some());
            if there(own) || !there(pr) {
                continue;
            }
            if tags.len() == FILLS.len() {
                fill_part = up_part.clone();
            }
            pr.children.iter().filter(|x| tags.contains(&x.name.as_str())).for_each(|x| own.add(x.clone()));
        }
    }
    (out, fill_part)
}

/// Whether an object is switched off in the file.
fn is_hidden(n: &Node) -> bool {
    let nv = n.children.iter().find(|c| c.name.starts_with("p:nv"));
    nv.and_then(|v| v.child("p:cNvPr")).is_some_and(|p| matches!(p.attr("hidden"), Some("1" | "true")))
}

/// The adjust values of a preset shape, in the order of the file.
fn adjust_values(sp_pr: Option<&Node>) -> Vec<f32> {
    let av = sp_pr.and_then(|p| p.child("a:prstGeom")).and_then(|g| g.child("a:avLst"));
    av.map_or(Vec::new(), |av| av.kids("a:gd").filter_map(|gd| gd.attr("fmla").and_then(|f| f.strip_prefix("val ")).and_then(|v| v.trim().parse().ok())).collect())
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
        || sp_pr.child("a:effectLst").and_then(|e| e.children.iter().find(|c| matches!(c.name.as_str(), "a:outerShdw" | "a:glow" | "a:softEdge" | "a:innerShdw" | "a:reflection"))).is_some();
    if !rich {
        return None;
    }
    let mut s = style::style_from_sppr_with(node_xml(&mapped(sp_pr, th)).as_bytes(), &th.color_scheme());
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

/// The part of a gradient over the whole slide that is behind a shape. One that goes across or down is cut; another one stays whole.
fn part_of_gradient(f: Fill, sh: &SShape) -> Fill {
    let Fill::Linear { angle_deg, stops } = &f else { return f };
    let (from, to) = match angle_deg.rem_euclid(360.0) {
        0.0 => (sh.x, sh.x + sh.w),
        90.0 => (sh.y, sh.y + sh.h),
        180.0 => (1.0 - sh.x - sh.w, 1.0 - sh.x),
        270.0 => (1.0 - sh.y - sh.h, 1.0 - sh.y),
        _ => return f,
    };
    if sh.rotation != 0.0 || to - from < 1e-3 || stops.is_empty() {
        return f;
    }
    let at = |p: f32| -> u32 {
        let next = stops.iter().position(|s| s.0 >= p).unwrap_or(stops.len() - 1);
        let (a, b) = (stops[next.saturating_sub(1)], stops[next]);
        let t = if b.0 > a.0 { ((p - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 1.0 };
        [24, 16, 8, 0].iter().fold(0, |c, s| {
            let (x, y) = (((a.1 >> s) & 255) as f32, ((b.1 >> s) & 255) as f32);
            c | ((x + (y - x) * t).round() as u32) << s
        })
    };
    let mut out = vec![(0.0, at(from))];
    out.extend(stops.iter().filter(|s| s.0 > from && s.0 < to).map(|s| ((s.0 - from) / (to - from), s.1)));
    out.push((1.0, at(to)));
    Fill::Linear { angle_deg: *angle_deg, stops: out }
}
