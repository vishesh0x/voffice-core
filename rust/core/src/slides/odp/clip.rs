//! Copy and paste of objects between slides and presentations.

use super::*;

fn walk(n: &Node, f: &mut impl FnMut(&Node)) {
    f(n);
    n.children.iter().for_each(|c| walk(c, f));
}

fn walk_mut(n: &mut Node, f: &mut impl FnMut(&mut Node)) {
    f(n);
    n.children.iter_mut().for_each(|c| walk_mut(c, f));
}

fn names_style(key: &str) -> bool {
    key.ends_with("style-name") || key == "style:data-style-name"
}

impl OdpDoc {
    pub(super) fn copy_object_impl(&mut self, slide: i32, id: i32) -> Option<ObjClip> {
        let node = self.node_at_id(slide, id)?.1.clone();
        let mut clip = ObjClip { odp: true, node: node.clone(), rels: Vec::new(), parts: Vec::new(), styles: Vec::new() };
        let mut hrefs: Vec<String> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        walk(&node, &mut |n| {
            names.extend(n.attrs.iter().filter(|(k, _)| names_style(k)).map(|(_, v)| v.clone()));
            hrefs.extend(n.attr("xlink:href").filter(|h| !h.contains("://") && !h.starts_with('#')).map(|h| h.trim_start_matches("./").to_string()));
        });
        // A style can name another one (its parent, its list).
        let own = self.styles_path().and_then(|p| node_at(&self.root, &p)).map(|s| s.children.clone()).unwrap_or_default();
        while let Some(name) = names.pop() {
            for s in own.iter().filter(|s| s.attr("style:name") == Some(name.as_str())) {
                let family = s.attr("style:family");
                if clip.styles.iter().any(|x| x.attr("style:name") == Some(name.as_str()) && x.attr("style:family") == family && x.name == s.name) {
                    continue;
                }
                walk(s, &mut |n| names.extend(n.attrs.iter().filter(|(k, _)| names_style(k)).map(|(_, v)| v.clone())));
                clip.styles.push(s.clone());
            }
        }
        for h in hrefs {
            // A picture is one part; a chart is a folder.
            for (n, b) in self.entries.iter().filter(|(n, _)| *n == h || n.strip_prefix(h.as_str()).is_some_and(|r| r.starts_with('/'))) {
                if !clip.parts.iter().any(|p| p.0 == *n) {
                    clip.parts.push((n.clone(), b.clone(), self.manifest_type(n)));
                }
            }
        }
        Some(clip)
    }

    fn manifest_type(&self, part: &str) -> String {
        entry(&self.entries, "META-INF/manifest.xml")
            .and_then(|b| parse_xml(b).ok())
            .and_then(|m| m.children.iter().find(|c| c.attr("manifest:full-path") == Some(part)).and_then(|c| c.attr("manifest:media-type")).map(str::to_string))
            .unwrap_or_default()
    }

    pub(super) fn paste_object_impl(&mut self, slide: i32, clip: &ObjClip) -> Option<i32> {
        self.page(slide)?;
        if !clip.odp {
            return None;
        }
        let mut node = clip.node.clone();
        let id = self.next_id();
        // Parts: the same ones are used again, others get a free name. All parts of a chart's folder go together.
        let top = |n: &str| if n.starts_with("Pictures/") || n.starts_with("Media/") { n.to_string() } else { n.split('/').next().unwrap_or(n).to_string() };
        let mut moved: HashMap<String, String> = HashMap::new();
        for (name, _, _) in &clip.parts {
            let t = top(name);
            if moved.contains_key(&t) {
                continue;
            }
            let group: Vec<_> = clip.parts.iter().filter(|p| top(&p.0) == t).collect();
            let folder = group.len() > 1 || t != *name;
            let same = !folder && group.iter().all(|p| entry(&self.entries, &p.0) == Some(p.1.as_slice()));
            let taken = |n: &str| self.entries.iter().any(|(e, _)| top(e) == n);
            let new = if same || !taken(&t) {
                t.clone()
            } else if folder {
                (1..).map(|k| format!("{t} {k}")).map(|n| n.replace(' ', "_")).find(|n| !taken(n))?
            } else {
                let (stem, ext) = t.rsplit_once('.').unwrap_or((&t, "bin"));
                (1..).map(|k| format!("{stem}-{k}.{ext}")).find(|n| !taken(n))?
            };
            for (n, b, ty) in group {
                let to = format!("{new}{}", &n[t.len()..]);
                if entry(&self.entries, &to).is_none() {
                    set_entry(&mut self.entries, &to, b.clone());
                    self.add_manifest(&to, if ty.is_empty() { "application/octet-stream" } else { ty });
                }
            }
            if folder && !new.is_empty() {
                self.add_manifest(&format!("{new}/"), "application/vnd.oasis.opendocument.chart");
            }
            moved.insert(t, new);
        }
        // Styles: one that is here with the same content is used, one with another content gets a new name.
        let mut renamed: Vec<(String, String)> = Vec::new();
        for s in &clip.styles {
            let Some(name) = s.attr("style:name").map(str::to_string) else { continue };
            let styles = self.styles_path().and_then(|p| node_at(&self.root, &p));
            let here = styles.and_then(|st| st.children.iter().find(|c| c.name == s.name && c.attr("style:name") == Some(&name) && c.attr("style:family") == s.attr("style:family")));
            let mut s = s.clone();
            match here {
                Some(h) if mixed_xml(h) == mixed_xml(&s) => continue,
                Some(_) => {
                    let new = self.fresh_style("VofC");
                    s.set_attr("style:name", Some(&new));
                    renamed.push((name, new));
                }
                None => {}
            }
            let xml = mixed_xml(&s);
            self.add_style(&xml);
        }
        walk_mut(&mut node, &mut |n| {
            for (k, v) in &mut n.attrs {
                if names_style(k) {
                    if let Some(r) = renamed.iter().find(|r| r.0 == *v) {
                        *v = r.1.clone();
                    }
                } else if k == "xlink:href" {
                    let h = v.trim_start_matches("./");
                    let t = top(h);
                    if let Some(new) = moved.get(&t) {
                        *v = format!("{new}{}", &h[t.len()..]);
                    }
                }
            }
            n.attrs.retain(|(k, _)| k != "xml:id" && k != "draw:id");
        });
        for k in ["presentation:class", "presentation:placeholder", "presentation:user-transformed"] {
            node.set_attr(k, None);
        }
        node.set_attr("draw:name", Some(&format!("Voffice copy {id}")));
        // The notes of the page stay its last element.
        let page = self.page_mut(slide)?;
        let at = page.children.iter().position(|c| c.name == "presentation:notes").unwrap_or(page.children.len());
        page.insert(at, node);
        let i = at as i32;
        self.bump();
        // Rectangles and ellipses of other programs have no name of ours: their id is their place.
        self.page(slide).and_then(|p| Self::id_for(p, i as usize))
    }
}
