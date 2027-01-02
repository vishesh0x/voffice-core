//! The layouts that a file has itself: a new slide with one, and another one for a slide.

use super::*;

/// The places of a layout or a slide: its p:sp, p:pic and p:graphicFrame with a p:ph.
fn places(root: &Node) -> Vec<&Node> {
    let tree = first_all(root, "p:spTree");
    tree.map_or(Vec::new(), |t| t.children.iter().filter(|n| ph(n).is_some()).collect())
}

fn ph(n: &Node) -> Option<&Node> {
    ["p:nvSpPr", "p:nvPicPr", "p:nvGraphicFramePr"].iter().find_map(|h| n.child(h)?.child("p:nvPr")?.child("p:ph"))
}

fn kind(n: &Node) -> &str {
    ph(n).and_then(|p| p.attr("type")).unwrap_or("obj")
}

fn idx(n: &Node) -> Option<&str> {
    ph(n).and_then(|p| p.attr("idx"))
}

/// Footer, date and number: a slide has them only when a person wants them.
fn is_foot(kind: &str) -> bool {
    matches!(kind, "dt" | "ftr" | "sldNum" | "hdr")
}

/// Whether something for one place can go into the other.
fn same_use(a: &str, b: &str) -> bool {
    let title = |k: &str| matches!(k, "title" | "ctrTitle");
    let text = |k: &str| matches!(k, "body" | "subTitle" | "obj");
    a == b || (title(a) && title(b)) || (text(a) && text(b)) || (a == "obj" && !title(b) && !is_foot(b)) || (b == "obj" && !title(a) && !is_foot(a))
}

/// An empty place as a slide has it: all that it looks like is in the layout.
fn empty_place(from: &Node, id: i32) -> Node {
    let k = kind(from);
    let name = first_all(from, "p:cNvPr").and_then(|c| c.attr("name")).filter(|n| !n.trim().is_empty()).unwrap_or("Placeholder");
    let attrs: String = ph(from).map_or(String::new(), |p| p.attrs.iter().filter(|(a, _)| a != "hasCustomPrompt").map(|(a, v)| format!(" {a}=\"{}\"", esc(v))).collect());
    let body = if matches!(k, "pic" | "tbl" | "chart" | "dgm" | "media" | "clipArt") { "" } else { "<p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody>" };
    parse_frag(&format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph{attrs}/></p:nvPr></p:nvSpPr><p:spPr/>{body}</p:sp>",
        esc(name)
    ))
}

/// Whether nobody put anything into a place.
fn is_empty(n: &Node) -> bool {
    n.name == "p:sp" && n.all("a:t").iter().all(|t| t.text.trim().is_empty()) && n.all("a:fld").is_empty()
}

impl PptxDoc {
    pub(super) fn part(&self, key: &str) -> Option<Node> {
        entry(&self.entries, key).and_then(|b| xml::parse_lenient(b).ok()).map(canonical_prefixes)
    }

    /// The parts that `list` of the part `key` names, in its order: the masters of a file, or the layouts of a master.
    fn listed(&self, key: &str, root: &Node, list: &str, item: &str, ty: &str) -> Vec<String> {
        let rels = if key == "ppt/presentation.xml" { Some(self.pres_rels.clone()) } else { self.part(&rel_key_of(key)) };
        let Some(rels) = rels else { return Vec::new() };
        let of = |id: &str| rels.kids("Relationship").find(|r| r.attr("Id") == Some(id)).and_then(|r| r.attr("Target")).map(|t| resolve(key, t));
        let named: Vec<String> = first_all(root, list).map_or(Vec::new(), |l| l.kids(item).filter_map(|n| of(n.attr("r:id")?)).collect());
        let l = if named.is_empty() { rels.kids("Relationship").filter(|r| r.attr("Type").is_some_and(|t| t.ends_with(ty))).filter_map(|r| r.attr("Target").map(|t| resolve(key, t))).collect() } else { named };
        l.iter().filter_map(|k| real_name(&self.entries, k)).collect()
    }

    pub(super) fn own_layouts_impl(&mut self) -> Vec<OwnLayout> {
        let (w, h) = (self.w_e, self.h_e);
        let mut out: Vec<OwnLayout> = Vec::new();
        for m in self.listed("ppt/presentation.xml", &self.pres, "p:sldMasterIdLst", "p:sldMasterId", "/slideMaster") {
            let Some(master) = self.part(&m) else { continue };
            for part in self.listed(&m, &master, "p:sldLayoutIdLst", "p:sldLayoutId", "/slideLayout") {
                let Some(root) = self.part(&part).filter(|_| out.iter().all(|o| o.part != part)) else { continue };
                let over = places(&master);
                let boxes = places(&root)
                    .into_iter()
                    .filter(|n| !is_foot(kind(n)))
                    .filter_map(|n| {
                        let r = rect_of(n).or_else(|| rect_of(over.iter().find(|m| same_use(kind(m), kind(n)))?))?;
                        Some((kind(n).to_string(), [r.x / w, r.y / h, r.w / w, r.h / h]))
                    })
                    .collect();
                let name = root.child("p:cSld").and_then(|c| c.attr("name")).unwrap_or("").trim().to_string();
                let name = if name.is_empty() { format!("{}", out.len() + 1) } else { name };
                out.push(OwnLayout { part, name, boxes });
            }
        }
        out
    }

    pub(super) fn layout_for_next_impl(&mut self, after: i32) -> Option<String> {
        let all = self.own_layouts_impl();
        let key = &self.slides.get(usize::try_from(after).ok()?)?.key;
        let rels = self.part(&rel_key_of(key))?;
        let target = rels.kids("Relationship").find(|r| r.attr("Type").is_some_and(|t| t.ends_with("/slideLayout")))?.attr("Target")?;
        let now = real_name(&self.entries, &resolve(key, target))?;
        let at = all.iter().position(|l| l.part == now)?;
        let root = self.part(&now)?;
        let first = |l: &OwnLayout, k: &[&str]| l.boxes.iter().any(|b| k.contains(&b.0.as_str()));
        // Templates that people make seldom say that a layout is for the cover. The first layout on the first slide is one.
        if !all.iter().any(|l| first(l, &["title", "ctrTitle"])) {
            // Only empty paper, as in the files that Voffice makes: its own layouts are of more use.
            return None;
        }
        let cover = root.attr("type") == Some("title") || first(&all[at], &["ctrTitle"]) || (after == 0 && at == 0);
        let next = all.iter().find(|l| l.part != now && first(l, &["title"]) && first(l, &["body", "obj"]));
        Some(next.filter(|_| cover).map_or(now, |l| l.part.clone()))
    }

    pub(super) fn add_slide_of_impl(&mut self, after: i32, part: &str) -> bool {
        let Some(layout) = self.part(part) else { return false };
        let at = (after.max(0) as usize).min(self.slides.len().saturating_sub(1));
        // A footer goes on when the new layout has a place for it: that of the slide before, or of the nearest slide that has one
        // (a cover has none).
        let feet_of = |s: &Src| -> Vec<Node> { places(&s.root).into_iter().filter(|n| is_foot(kind(n)) && !is_empty(n)).cloned().collect() };
        let mut near: Vec<usize> = (0..self.slides.len()).collect();
        near.sort_by_key(|i| (i.abs_diff(at), i > &at));
        let feet: Vec<Node> = near.into_iter().map(|i| feet_of(&self.slides[i])).find(|f| !f.is_empty()).unwrap_or_default();
        // A blank slide gives the parts of the package that each slide has; then it gets the layout and its places.
        if !self.add_slide_impl(after, layout::BLANK as i32, &[]) {
            return false;
        }
        let new = (at + 1).min(self.slides.len() - 1);
        self.link_layout(new, part);
        let mut id = 2;
        for l in places(&layout) {
            let node = if is_foot(kind(l)) {
                let Some(mut f) = feet.iter().find(|f| kind(f) == kind(l)).cloned() else { continue };
                if let Some(c) = first_all_mut(&mut f, "p:cNvPr") {
                    c.set_attr("id", Some(&id.to_string()));
                }
                put_ph(&mut f, l);
                f
            } else {
                empty_place(l, id)
            };
            if let Some(t) = self.tree_of_mut(new) {
                t.add(node);
            }
            id += 1;
        }
        self.touch(Some(new));
        true
    }

    /// Makes a slide use a layout of the file.
    fn link_layout(&mut self, slide: usize, part: &str) {
        let Some(key) = self.slides.get(slide).map(|s| rel_key_of(&s.key)) else { return };
        let mut rels = entry(&self.entries, &key).and_then(|b| xml::parse(b).ok()).unwrap_or_else(|| Node::new("Relationships", &[("xmlns", REL_NS)]));
        let target = format!("/{part}");
        let target = part.strip_prefix("ppt/").map_or(target, |p| format!("../{p}"));
        match rels.children.iter_mut().find(|r| r.attr("Type").is_some_and(|t| t.ends_with("/slideLayout"))) {
            Some(r) => r.set_attr("Target", Some(&target)),
            None => rels.add(Node::new("Relationship", &[("Id", "rIdVofLayout"), ("Type", &format!("{REL_TYPE}/slideLayout")), ("Target", &target)])),
        }
        set_entry(&mut self.entries, &key, head(&rels).into_bytes());
    }

    pub(super) fn set_layout_of_impl(&mut self, slide: i32, part: &str) -> bool {
        let i = slide as usize;
        let (Some(layout), Some(s)) = (self.part(part), self.slides.get(i)) else { return false };
        let news: Vec<&Node> = places(&layout);
        let olds: Vec<(i32, String, Option<String>, bool)> = places(&s.root).iter().filter_map(|n| Some((id_of(n)?, kind(n).to_string(), idx(n).map(str::to_string), is_empty(n)))).collect();
        // Which new place each old one gets: first the very same one, then one for the same use, in the order of the slide.
        // What a person filled chooses before an empty place.
        let mut to: Vec<Option<usize>> = vec![None; olds.len()];
        for (exact, filled) in [(true, true), (false, true), (true, false), (false, false)] {
            for (k, (_, t, x, empty)) in olds.iter().enumerate().filter(|(_, o)| o.3 != filled) {
                debug_assert_eq!(*empty, !filled);
                if to[k].is_none() {
                    let free = |j: &usize| !to.contains(&Some(*j));
                    to[k] = (0..news.len()).filter(free).find(|j| if exact { kind(news[*j]) == t && idx(news[*j]) == x.as_deref() } else { same_use(t, kind(news[*j])) });
                }
            }
        }
        for (k, (id, _, _, empty)) in olds.iter().enumerate() {
            match to[k] {
                None if *empty => self.remove_object(slide, *id),
                // What finds no place stays where it was.
                None => _ = self.ensure_xfrm(i, *id),
                Some(j) => {
                    if let Some(n) = self.node_of_mut(i, *id) {
                        put_ph(n, news[j]);
                    }
                }
            }
        }
        for (j, n) in news.iter().enumerate().filter(|(j, n)| !to.contains(&Some(*j)) && !is_foot(kind(n))) {
            let _ = j;
            let id = self.next_id(i);
            self.add_node(i, empty_place(n, id));
        }
        self.link_layout(i, part);
        self.touch(Some(i));
        true
    }
}

/// Gives an object of a slide the role of a place of a layout.
fn put_ph(n: &mut Node, of: &Node) {
    let Some(p) = ph(of) else { return };
    let new = Node { attrs: p.attrs.iter().filter(|(a, _)| a != "hasCustomPrompt").cloned().collect(), ..Node::new("p:ph", &[]) };
    let holder = n.children.iter().find(|c| c.name.starts_with("p:nv")).map(|c| c.name.clone());
    if let Some(pr) = holder.and_then(|h| n.child_mut(&h)).and_then(|h| h.child_mut("p:nvPr")) {
        pr.retain_children(|c| c.name != "p:ph");
        pr.insert(0, new);
    }
}
