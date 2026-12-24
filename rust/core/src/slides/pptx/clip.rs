//! Copy and paste of objects between slides and presentations.

use super::*;

/// The number at the end of the stem of a part name, and what is around it: "ppt/media/image12.png".
fn numbered(name: &str) -> (String, String) {
    let (stem, ext) = match name.rfind('.') {
        Some(i) => (&name[..i], &name[i..]),
        None => (name, ""),
    };
    (stem.trim_end_matches(|c: char| c.is_ascii_digit()).into(), ext.into())
}

impl PptxDoc {
    fn content_type(&self, part: &str) -> String {
        let ct = entry(&self.entries, "[Content_Types].xml").and_then(|b| xml::parse(b).ok());
        let own = ct.as_ref().and_then(|c| c.children.iter().find(|c| c.attr("PartName") == Some(&format!("/{part}"))));
        let ext = after_last(part, '.');
        own.or_else(|| ct.as_ref().and_then(|c| c.children.iter().find(|c| c.attr("Extension").is_some_and(|e| e.eq_ignore_ascii_case(ext)))))
            .and_then(|n| n.attr("ContentType"))
            .unwrap_or("application/octet-stream")
            .into()
    }

    /// A part and all parts that it needs.
    fn with_needs(&self, name: &str, out: &mut Vec<(String, Vec<u8>, String)>) {
        if out.len() > 200 || out.iter().any(|p| p.0 == name) {
            return;
        }
        let Some(b) = entry(&self.entries, name) else { return };
        out.push((name.into(), b.to_vec(), self.content_type(name)));
        let rels = rel_key_of(name);
        let Some(b) = entry(&self.entries, &rels) else { return };
        out.push((rels, b.to_vec(), String::new()));
        for r in xml::parse(b).map(|r| r.children).unwrap_or_default() {
            if let (Some(t), false) = (r.attr("Target"), r.attr("TargetMode") == Some("External")) {
                self.with_needs(&resolve(name, t), out);
            }
        }
    }

    pub(super) fn copy_object_impl(&mut self, slide: i32, id: i32) -> Option<ObjClip> {
        let s = usize::try_from(slide).ok()?;
        self.node_of(s, id)?;
        self.ensure_xfrm(s, id);
        let node = self.node_of(s, id)?.clone();
        let key = self.slides.get(s)?.key.clone();
        let mut named: HashSet<String> = HashSet::new();
        walk_ref(&node, &mut |n| named.extend(n.attrs.iter().filter(|(k, _)| k.starts_with("r:")).map(|(_, v)| v.clone())));
        let mut clip = ObjClip { odp: false, node, rels: Vec::new(), parts: Vec::new(), styles: Vec::new() };
        let rels = entry(&self.entries, &rel_key_of(&key)).and_then(|b| xml::parse(b).ok());
        for r in rels.iter().flat_map(|r| &r.children) {
            let (Some(rid), Some(ty), Some(t)) = (r.attr("Id"), r.attr("Type"), r.attr("Target")) else { continue };
            if !named.contains(rid) {
                continue;
            }
            let external = r.attr("TargetMode") == Some("External");
            let target = if external { t.to_string() } else { resolve(&key, t) };
            // A link to a slide goes to that slide of this presentation; another one does not have it.
            if !external && !ty.ends_with("/slide") {
                self.with_needs(&target, &mut clip.parts);
            }
            clip.rels.push((rid.into(), ty.into(), target, external));
        }
        Some(clip)
    }

    pub(super) fn paste_object_impl(&mut self, slide: i32, clip: &ObjClip) -> Option<i32> {
        let s = usize::try_from(slide).ok()?;
        let key = self.slides.get(s)?.key.clone();
        if clip.odp {
            return None;
        }
        // Parts that are here already are used again, but a chart gets its own copy: an edit must not change two charts.
        let mut names: HashMap<&str, String> = HashMap::new();
        for (name, bytes, _) in clip.parts.iter().filter(|p| !p.0.ends_with(".rels")) {
            let here = entry(&self.entries, name);
            let new = match here {
                None => name.clone(),
                Some(b) if b == bytes.as_slice() && !name.starts_with("ppt/charts/") => name.clone(),
                Some(_) => {
                    let (stem, ext) = numbered(name);
                    let free = |n: &String| entry(&self.entries, n).is_none() && !names.values().any(|v| v == n);
                    (1..).map(|k| format!("{stem}{k}{ext}")).find(free)?
                }
            };
            names.insert(name, new);
        }
        for (name, bytes, ty) in &clip.parts {
            if name.ends_with(".rels") {
                // "ppt/charts/_rels/chart1.xml.rels" belongs to "ppt/charts/chart1.xml".
                let owner = name.replacen("_rels/", "", 1);
                let owner = owner.trim_end_matches(".rels");
                let (Some(new), Ok(mut r)) = (names.get(owner), xml::parse(bytes)) else { continue };
                for c in r.children.iter_mut().filter(|c| c.attr("TargetMode") != Some("External")) {
                    if let Some(t) = c.attr("Target").and_then(|t| names.get(resolve(owner, t).as_str())) {
                        let t = format!("/{t}");
                        c.set_attr("Target", Some(&t));
                    }
                }
                set_entry(&mut self.entries, &rel_key_of(new), head(&r).into_bytes());
                continue;
            }
            let Some(new) = names.get(name.as_str()) else { continue };
            if entry(&self.entries, new).is_none() {
                set_entry(&mut self.entries, new, bytes.clone());
                if new.ends_with(".xml") {
                    ct_add(&mut self.entries, new, ty);
                } else {
                    ct_add_default(&mut self.entries, after_last(new, '.'), ty);
                }
            }
        }
        let mut ids: HashMap<&str, String> = HashMap::new();
        for (rid, ty, target, external) in &clip.rels {
            let short = ty.rsplit('/').next().unwrap_or("image");
            let to = if *external {
                target.clone()
            } else {
                match names.get(target.as_str()) {
                    Some(n) => format!("/{n}"),
                    None if self.slides.iter().any(|s| s.key == *target) => format!("/{target}"),
                    None => continue,
                }
            };
            // Types from later versions of Office (video in "schemas.microsoft.com") keep their whole name.
            let new = self.add_slide_rel(s, short, &to, "rIdVofClip", *external);
            if !ty.starts_with(REL_TYPE) {
                let k = rel_key_of(&key);
                if let Some(Ok(mut r)) = entry(&self.entries, &k).map(xml::parse) {
                    r.children.iter_mut().filter(|c| c.attr("Id") == Some(&new)).for_each(|c| c.set_attr("Type", Some(ty)));
                    set_entry(&mut self.entries, &k, head(&r).into_bytes());
                }
            }
            ids.insert(rid, new);
        }
        let mut node = clip.node.clone();
        let id = self.next_id(s);
        let mut next = id;
        walk_mut(&mut node, &mut |x| {
            if x.name == "p:cNvPr" {
                x.set_attr("id", Some(&next.to_string()));
                next += 1;
            }
            for (k, v) in x.attrs.iter_mut().filter(|(k, _)| k.starts_with("r:")) {
                match ids.get(v.as_str()) {
                    Some(n) => *v = n.clone(),
                    // What it named is not here: an empty id is allowed for pictures and links.
                    None if !k.is_empty() => v.clear(),
                    None => {}
                }
            }
        });
        self.add_node(s, node).then_some(id)
    }
}
