//! In-place edits of whole slides: text, order, notes, transitions and animations, backgrounds, theme, size and layout.

use super::*;


impl OdpDoc {
    pub(super) fn deck_impl(&mut self) -> Deck {
        self.read_slides(None)
    }

    /// All slides, or a deck with only slide `one`.
    pub(super) fn read_slides(&mut self, one: Option<usize>) -> Deck {
        let pages: Vec<(Option<Vec<usize>>, Node)> = self
            .page_slots()
            .into_iter()
            .enumerate()
            .filter(|x| one.is_none_or(|k| k == x.0))
            .map(|(_, slot)| {
                let mut p = self.holder_path.clone();
                p.push(slot);
                let node = node_at(&self.root, &p).cloned().unwrap_or_else(|| Node::new("draw:page", &[]));
                (Some(p), node)
            })
            .collect();
        let page_refs: Vec<(Option<Vec<usize>>, &Node)> = pages.iter().map(|(p, n)| (p.clone(), n)).collect();
        let (mut deck, refs) = odp_deck(&self.entries, &self.root, &page_refs, self.exact);
        // Register the paragraph paths under fresh ref_ids for this reading.
        // The oldest ones go when an editor reads its slides again and again: the ones in use are the newest.
        const KEEP: usize = 200_000;
        if self.refs.len() > 2 * KEEP {
            let gone = self.refs.len() - KEEP;
            self.refs.drain(..gone);
            self.refs_from += gone as i64;
        }
        let offset = self.refs_from + self.refs.len() as i64;
        self.refs.extend(refs);
        if offset > 0 {
            for slide in &mut deck.slides {
                for shape in &mut slide.shapes {
                    let cells = shape.grid.as_mut().map(std::sync::Arc::make_mut).into_iter().flat_map(|g| g.cells.iter_mut().flatten()).flat_map(|c| &mut c.lines);
                    for line in shape.lines.iter_mut().chain(cells) {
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

    pub(super) fn set_text_impl(&mut self, ref_id: i64, text: &str) {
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
        self.filled(&path);
        self.bump();
    }

    pub(super) fn move_slide_impl(&mut self, i: i32, to: i32) {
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

    pub(super) fn delete_impl(&mut self, i: i32) {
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

    pub(super) fn duplicate_impl(&mut self, i: i32) {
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

    pub(super) fn add_slide_impl(&mut self, after: i32, layout_id: i32, texts: &[String]) -> bool {
        let count = self.page_count();
        if count == 0 {
            return false;
        }
        let src_idx = after.clamp(0, count as i32 - 1);
        let Some(src) = self.page(src_idx).cloned() else { return false };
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

    /// A new text style: the one named `base` with the changes. Gives its name.
    pub(super) fn letter_style(&mut self, base: Option<&str>, f: &LineFmt) -> String {
        let mut a: Vec<(String, String)> = base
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
        name
    }

    pub(super) fn format_line_impl(&mut self, ref_id: i64, f: &LineFmt) {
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
                let Some(p) = node_at(&self.root, &p_path).cloned() else { return };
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
            let name = self.letter_style(span_style.as_deref(), f);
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

    pub(super) fn set_background_impl(&mut self, slide: i32, color: Option<i32>) {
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

    pub(super) fn set_notes_impl(&mut self, slide: i32, text: &str) {
        if self.page(slide).is_none() {
            return;
        }
        let paras: Vec<Node> = text.trim_end().lines().map(|l| text_el("text:p", &[], l)).collect();
        let paras = if paras.is_empty() { vec![text_el("text:p", &[], "")] } else { paras };
        let Some(page) = self.page_mut(slide) else { return };
        let notes = page.child_or_add("presentation:notes");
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

    pub(super) fn set_transition_impl(&mut self, slide: i32, kind: i32) {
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

    pub(super) fn set_builds_impl(&mut self, slide: i32, keys: &[i32], effects_list: &[i32]) {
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

    pub(super) fn set_anims_impl(&mut self, slide: i32, anims: &[Anim]) {
        let Some(page) = self.page(slide).cloned() else { return };
        let live: Vec<Anim> = anims
            .iter()
            .copied()
            .filter(|a| [Some(a.key), a.on].into_iter().flatten().all(|k| page.children.get(k as usize).is_some_and(|n| n.name.starts_with("draw:"))))
            .collect();
        // The time of what comes after text by word or by letter needs the number of words or letters.
        let texts = if live.iter().any(|a| a.by.is_some()) { self.deck().slides.get(slide as usize).map(|s| fx::texts_of(&s.shapes)).unwrap_or_default() } else { Vec::new() };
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
        for k in live.iter().flat_map(|a| [Some(a.key), a.on]).flatten() {
            if !keys.contains(&k) {
                keys.push(k);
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
        // The paragraphs that come in on their own need an id too.
        for a in fx::one_by_one(&live) {
            let Some((at, _)) = a.paras.filter(|p| *p != fx::NO_PART) else { continue };
            let Some(path) = self.page(slide).and_then(|p| p.children.get(a.key as usize)).and_then(|n| {
                let base = n.children.iter().position(|c| c.name == "draw:text-box").map_or(Vec::new(), |i| vec![i]);
                let p = paragraphs(text_node(n), &Some(base)).into_iter().nth(usize::from(at))?;
                (p.node.attr("xml:id").is_none() && p.node.attr("text:id").is_none()).then_some(p.path).flatten()
            }) else {
                continue;
            };
            while taken.contains(&format!("vo-anim{next}")) {
                next += 1;
            }
            let id = format!("vo-anim{next}");
            taken.insert(id.clone());
            let mut node = self.page_mut(slide).and_then(|p| p.children.get_mut(a.key as usize));
            for i in path {
                node = node.and_then(|n| n.children.get_mut(i));
            }
            if let Some(n) = node {
                n.set_attr("xml:id", Some(&id));
            }
        }
        // Out with the old sequences; transitions stay where they are.
        if let Some(page) = self.page_mut(slide) {
            for tr in page.children.iter_mut().filter(|c| c.name == "anim:par") {
                remove_children(tr, false, |c| c.name == "anim:seq" && matches!(c.attr("presentation:node-type"), Some("main-sequence" | "interactive-sequence")));
            }
            remove_children(page, false, |c| c.name == "anim:par" && c.children.is_empty());
        }
        let ids: HashMap<(u32, Option<u16>), String> = self.page(slide).map(|page| anim_ids(page).into_iter().map(|(id, at)| (at, id)).collect()).unwrap_or_default();
        let xml = fx::timing_odf_xml_for(&live, &texts, |key, para| ids.get(&(key, para)).or_else(|| ids.get(&(key, None))).cloned().unwrap_or_default());
        let seqs: Vec<Node> = if xml.is_empty() {
            Vec::new()
        } else {
            parse_xml(xml.as_bytes()).map(|root| root.kids("anim:seq").cloned().collect()).unwrap_or_default()
        };
        if !seqs.is_empty() {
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
                            Some(notes) => {
                                page.insert(notes, tr);
                                notes
                            }
                            None => {
                                page.add(tr);
                                page.children.len() - 1
                            }
                        }
                    }
                };
                for seq in seqs {
                    page.children[idx].add(seq);
                }
            }
        }
        self.bump();
    }

    pub(super) fn set_transition_fx_impl(&mut self, slide: i32, t: &Transition) {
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

    pub(super) fn set_hidden_impl(&mut self, slide: i32, hidden: bool) {
        if self.page(slide).is_none() {
            return;
        }
        self.set_page_props(slide, &[("presentation:visibility".into(), if hidden { Some("hidden".into()) } else { None })]);
        self.bump();
    }

    pub(super) fn set_slide_numbers_impl(&mut self, on: bool) {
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

    pub(super) fn set_background_fill_impl(&mut self, slide: i32, fill: Option<&Fill>) {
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

    pub(super) fn set_background_picture_impl(&mut self, slide: i32, img: &ImageInput) -> bool {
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

    pub(super) fn apply_background_to_all_impl(&mut self, from: i32) {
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

    pub(super) fn theme_impl(&mut self) -> Option<Theme> {
        entry(&self.entries, "styles.xml").and_then(theme::theme_from_odf_xml)
    }

    pub(super) fn apply_theme_impl(&mut self, theme: &Theme) {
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
                        let pr = dp.child_or_add("style:drawing-page-properties");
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
                    let tp = ps.child_or_add("style:text-properties");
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

    pub(super) fn set_slide_size_impl(&mut self, w_pt: f32, h_pt: f32, fit: i32) {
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
                        let pr = pl.child_or_add("style:page-layout-properties");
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

    pub(super) fn change_layout_impl(&mut self, slide: i32, layout_id: i32) -> bool {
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
}
