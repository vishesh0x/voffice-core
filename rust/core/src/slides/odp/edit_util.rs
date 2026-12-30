//! Helpers of the in-place editor: boxes and groups, looks, backgrounds, table cells and chart parts.

use super::*;

/// A shape's box in points (null: it is not placed by svg:x / y / width / height).
pub(super) fn box_of(n: &Node) -> Option<Rect> {
    Some(Rect::new(pt(n.attr("svg:x")).unwrap_or(0.0), pt(n.attr("svg:y")).unwrap_or(0.0), pt(n.attr("svg:width"))?, pt(n.attr("svg:height"))?))
}

/// The box around a group's shapes, in points.
pub(super) fn group_box(g: &Node) -> Option<Rect> {
    let mut boxes = Vec::new();
    fn walk(n: &Node, boxes: &mut Vec<Rect>) {
        for c in &n.children {
            if c.name == "draw:g" {
                walk(c, boxes);
            } else if c.name.starts_with("draw:") {
                if let Some(b) = box_of(c) {
                    boxes.push(b);
                }
            }
        }
    }
    walk(g, &mut boxes);
    if boxes.is_empty() { None } else { Some(bounds(&boxes)) }
}

/// Moves and scales every shape of group `g` from its box `old` to `new` (points).
pub(super) fn refit(g: &mut Node, old: Rect, new: Rect) {
    for c in &mut g.children {
        if c.name == "draw:g" {
            refit(c, old, new);
        } else if c.name.starts_with("draw:") {
            if let Some(r) = box_of(c) {
                let n = resize_group(&[r], old, new)[0];
                c.set_attr("svg:x", Some(&cm(n.x)));
                c.set_attr("svg:y", Some(&cm(n.y)));
                c.set_attr("svg:width", Some(&cm(n.w)));
                c.set_attr("svg:height", Some(&cm(n.h)));
            }
        }
    }
}

/// The ODF form of a shape look: graphic-property changes (null removes) and the office:styles definitions.
pub(super) fn look_odf(style: &ShapeStyle, gradient_name: &str) -> (Vec<(String, Option<String>)>, Vec<(String, String)>) {
    let (props, gradient_xml) = style::odf_graphic_props(style, gradient_name);
    const ODF_KEYS: [&str; 21] = [
        "draw:fill", "draw:fill-color", "draw:opacity", "draw:fill-gradient-name", "draw:fill-image-name", "style:repeat",
        "draw:stroke", "draw:stroke-dash", "svg:stroke-color", "svg:stroke-width", "svg:stroke-opacity",
        "draw:marker-start", "draw:marker-start-width", "draw:marker-end", "draw:marker-end-width",
        "draw:shadow", "draw:shadow-offset-x", "draw:shadow-offset-y", "draw:shadow-color", "draw:shadow-opacity",
        "loext:shadow-blur",
    ];
    // style:mirror is written by odf_graphic_props too; it is cleared with the shadow group.
    let mut clear: Vec<&str> = Vec::new();
    if style.fill.is_some() {
        clear.extend(&ODF_KEYS[..6]);
    }
    if style.line.is_some() {
        clear.extend(&ODF_KEYS[6..15]);
    }
    clear.extend(&ODF_KEYS[15..]);
    clear.push("style:mirror");
    let mut changes: Vec<(String, Option<String>)> = clear.iter().map(|k| (k.to_string(), None)).collect();
    for (k, v) in props {
        if let Some(slot) = changes.iter_mut().find(|(n, _)| *n == k) {
            slot.1 = Some(v);
        } else {
            changes.push((k, Some(v)));
        }
    }
    let mut defs: Vec<(String, String)> = Vec::new();
    if let Some(xml) = gradient_xml {
        defs.push((gradient_name.to_string(), xml));
    }
    if let Some(line) = &style.line {
        if line.color.is_some() {
            if let Some(d) = style::odf_dash_xml(line.dash) {
                defs.push(d);
            }
            if let Some(d) = style::odf_marker_xml(line.head) {
                defs.push(d);
            }
            if let Some(d) = style::odf_marker_xml(line.tail) {
                defs.push(d);
            }
        }
    }
    (changes, defs)
}

/// Puts each definition into office:styles unless one of that name is there.
pub(super) fn add_defs(styles_root: &mut Node, defs: &[(String, String)]) {
    let office = styles_root.child_or_insert(0, "office:styles");
    for (name, xml) in defs {
        let el = parse_fragment(xml);
        remove_children(office, false, |c| c.name == el.name && c.attr("draw:name") == Some(name.as_str()) && name.starts_with("Voffice"));
        if !office.children.iter().any(|c| c.name == el.name && c.attr("draw:name") == Some(name.as_str())) {
            office.add(el);
        }
    }
}

pub(super) const BG_KEYS: [&str; 8] = [
    "draw:fill", "draw:fill-color", "draw:fill-gradient-name", "draw:fill-image-name", "style:repeat", "draw:opacity",
    "presentation:background-visible", "draw:background-size",
];

/// The list styles that Voffice writes: numbers (kind 2) or bullets.
pub(super) fn own_list_name(kind: i32) -> &'static str {
    if kind == 2 { "VofNum" } else { "VofBul" }
}

/// Numbers 1. / a. / i. by level, or bullets • / –.
pub(super) fn own_list_xml(kind: i32) -> String {
    let name = own_list_name(kind);
    let levels: String = (1..=9)
        .map(|lv| {
            let props = format!(
                "<style:list-level-properties text:space-before=\"{:.2}cm\" text:min-label-width=\"0.9cm\"/><style:text-properties fo:font-size=\"100%\"/>",
                (lv - 1) as f32 * 0.9
            );
            if kind == 2 {
                format!(
                    "<text:list-level-style-number text:level=\"{lv}\" style:num-format=\"{}\" style:num-suffix=\".\">{props}</text:list-level-style-number>",
                    ["1", "a", "i"][(lv - 1) % 3]
                )
            } else {
                format!(
                    "<text:list-level-style-bullet text:level=\"{lv}\" text:bullet-char=\"{}\">{props}</text:list-level-style-bullet>",
                    if lv % 2 == 1 { "•" } else { "–" }
                )
            }
        })
        .collect();
    format!("<text:list-style style:name=\"{name}\">{levels}</text:list-style>")
}

impl OdpDoc {
    // -------------------------------------------------------------- lists

    pub(super) fn list_style_node(&self, name: Option<&str>) -> Option<Node> {
        let name = name?;
        if let Some(path) = self.styles_path() {
            if let Some(styles) = node_at(&self.root, &path) {
                if let Some(n) = styles.children.iter().find(|c| c.name == "text:list-style" && c.attr("style:name") == Some(name)) {
                    return Some(n.clone());
                }
            }
        }
        self.root.all("text:list-style").into_iter().find(|c| c.attr("style:name") == Some(name)).cloned()
    }

    pub(super) fn kind_at(&self, style: Option<&str>, level: i32) -> i32 {
        // Lists: 0 none, 1 bullet, 2 number.
        match self.list_style_node(style) {
            Some(ls) if ls.kids("text:list-level-style-number").any(|l| l.attr("text:level") == Some(&format!("{}", level + 1))) => 2,
            _ => 1,
        }
    }

    /// A list style of this file's own for `kind`, made once: numbers 1. / a. / i. by level, or bullets • / –.
    pub(super) fn own_list_style(&mut self, kind: i32) -> String {
        let name = own_list_name(kind);
        if self.list_style_node(Some(name)).is_none() {
            self.add_style(&own_list_xml(kind));
        }
        name.to_string()
    }

    /// Puts paragraph `target` in or out of a list, or at another level, by rewriting its text box's lists.
    pub(super) fn relist(&mut self, target: &[usize], kind: Option<i32>, level: Option<i32>) {
        // The box: the outermost draw:text-box holding the paragraph, else its custom shape.
        let mut box_path: Option<Vec<usize>> = None;
        for len in 1..target.len() {
            let prefix = &target[..len];
            if node_at(&self.root, prefix).map(|n| n.name.as_str()) == Some("draw:text-box") {
                box_path = Some(prefix.to_vec());
                break;
            }
        }
        if box_path.is_none() {
            // a custom shape that is a direct page child
            for slot in self.page_slots() {
                let mut p = self.holder_path.clone();
                p.push(slot);
                let page = node_at(&self.root, &p).cloned();
                if let Some(page) = page {
                    for (i, sh) in page.children.iter().enumerate() {
                        let mut sp = p.clone();
                        sp.push(i);
                        if sh.name == "draw:custom-shape" && target.starts_with(&sp) {
                            box_path = Some(sp);
                        }
                    }
                }
            }
        }
        let Some(box_path) = box_path else { return };
        let outline = self.page_slots().iter().any(|&slot| {
            self.holder().children[slot].children.iter().enumerate().any(|(i, f)| {
                if f.attr("presentation:class") != Some("outline") {
                    return false;
                }
                let mut p = self.holder_path.clone();
                p.push(slot);
                p.push(i);
                f.children.iter().position(|c| c.name == "draw:text-box").map(|j| {
                    let mut tp = p.clone();
                    tp.push(j);
                    tp == box_path
                }) == Some(true)
            })
        });
        struct Item {
            p: Node,
            path: Vec<usize>,
            level: i32,
            kind: i32,
            style: Option<String>,
        }
        fn walk(
            this: &OdpDoc,
            n: &Node,
            path: &[usize],
            lv: i32,
            in_list: bool,
            style: &Option<String>,
            items: &mut Vec<Item>,
        ) {
            for (i, c) in n.children.iter().enumerate() {
                let mut cp = path.to_vec();
                cp.push(i);
                match c.name.as_str() {
                    "text:p" | "text:h" => items.push(Item {
                        p: c.clone(),
                        path: cp,
                        level: if in_list { lv } else { 0 },
                        kind: if in_list { this.kind_at(style.as_deref(), lv) } else { 0 },
                        style: style.clone(),
                    }),
                    "text:list" => {
                        let st = c.attr("text:style-name").map(|s| s.to_string()).or_else(|| style.clone());
                        for (j, li) in c.children.iter().enumerate() {
                            let mut lp = cp.clone();
                            lp.push(j);
                            match li.name.as_str() {
                                "text:list-item" => walk(this, li, &lp, if in_list { lv + 1 } else { 0 }, true, &st, items),
                                "text:list-header" => walk(this, li, &lp, if in_list { lv + 1 } else { 0 }, false, &st, items),
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let Some(box_node) = node_at(&self.root, &box_path).cloned() else { return };
        let mut items: Vec<Item> = Vec::new();
        walk(self, &box_node, &box_path, 0, false, &None, &mut items);
        let Some(at_item) = items.iter().position(|it| it.path == target) else { return };
        if let Some(level) = level {
            items[at_item].level = level.clamp(0, 4);
        }
        if let Some(kind) = kind {
            items[at_item].kind = kind;
            items[at_item].style = match kind {
                0 => None,
                1 if outline => None,
                _ => Some(self.own_list_style(kind)),
            };
        }
        if items[at_item].kind == 0 {
            items[at_item].level = 0;
        }
        // rebuild: plain paragraphs as they are; a run of list paragraphs with one style becomes one list
        let mut out: Vec<Node> = Vec::new();
        let mut top: Option<usize> = None;
        let mut top_style: Option<Option<String>> = None;
        for item in items {
            if item.kind == 0 {
                top = None;
                top_style = None;
                out.push(item.p);
                continue;
            }
            if top.is_none() || top_style.as_ref() != Some(&item.style) {
                let mut list = Node::new("text:list", &[]);
                if let Some(s) = &item.style {
                    list.set_attr("text:style-name", Some(s));
                }
                out.push(list);
                top = Some(out.len() - 1);
                top_style = Some(item.style.clone());
            }
            // descend `level` nested lists under the top list, creating the way as needed
            // The last child with this name, appended when there is none.
            fn last_or_add<'a>(n: &'a mut Node, name: &str) -> &'a mut Node {
                let i = match n.children.iter().rposition(|c| c.name == name) {
                    Some(i) => i,
                    None => {
                        n.add(Node::new(name, &[]));
                        n.children.len() - 1
                    }
                };
                &mut n.children[i]
            }
            let mut li = Node::new("text:list-item", &[]);
            li.add(item.p);
            match top.and_then(|t| out.get_mut(t)) {
                Some(top_list) => {
                    let mut list = top_list;
                    for _ in 0..item.level {
                        let item_node = last_or_add(list, "text:list-item");
                        list = last_or_add(item_node, "text:list");
                    }
                    list.add(li);
                }
                None => out.push(li),
            }
        }
        if let Some(box_node) = node_at_mut(&mut self.root, &box_path) {
            let at = box_node
                .children
                .iter()
                .position(|c| matches!(c.name.as_str(), "text:p" | "text:h" | "text:list"))
                .unwrap_or(0);
            remove_children(box_node, true, |c| matches!(c.name.as_str(), "text:p" | "text:h" | "text:list"));
            insert_children(box_node, at, out);
        }
    }

    // -------------------------------------------------------------- tables

    pub(super) fn table_of(&self, slide: i32, id: i32) -> Option<(usize, Node)> {
        let (i, frame) = self.node_at_id(slide, id)?;
        frame.child("table:table").map(|t| (i, t.clone()))
    }

    /// Cell fills sit in loext:graphic-properties in LibreOffice's files.
    pub(super) fn cell_graphic(&self) -> &'static str {
        if self.root.attr("xmlns:loext").is_some() { "loext:graphic-properties" } else { "style:graphic-properties" }
    }

    pub(super) fn cell_style(&mut self, fill: &str) -> String {
        let name = self.fresh_style("VofCe");
        let cg = self.cell_graphic();
        self.add_style(&format!(
            "<style:style style:name=\"{name}\" style:family=\"table-cell\"><{cg} draw:fill=\"solid\" draw:fill-color=\"#{fill}\" \
             draw:textarea-vertical-align=\"middle\" fo:padding-left=\"0.254cm\" fo:padding-right=\"0.254cm\"/>\
             <style:paragraph-properties fo:border=\"0.48pt solid #ffffff\"/></style:style>"
        ));
        name
    }

    // -------------------------------------------------------------- links, connectors, media details

    pub(super) fn link_of_node(n: &Node) -> Option<String> {
        if n.name == "draw:a" {
            return n.attr("xlink:href").filter(|h| !h.trim().is_empty()).map(|h| h.to_string());
        }
        n.kids("presentation:event-listener")
            .find(|l| {
                matches!(l.attr("script:event-name"), None | Some("dom:click"))
                    && matches!(l.attr("presentation:action"), None | Some("show"))
                    && l.attr("xlink:href").map(|h| !h.trim().is_empty()).unwrap_or(false)
            })
            .and_then(|l| l.attr("xlink:href"))
            .map(|h| h.to_string())
    }

    pub(super) fn media_of_node(&self, n: &Node) -> Option<SMedia> {
        let poster = n
            .child("draw:image")
            .and_then(|i| i.attr("xlink:href"))
            .and_then(|href| entry(&self.entries, href.strip_prefix("./").unwrap_or(href)))
            .and_then(|b| Picture::of(b.to_vec()));
        media_of(&self.entries, n, poster)
    }

    pub(super) fn crop_of_node(&self, n: &Node) -> Option<SCrop> {
        let clip = self.graphic_props(n)?.attr("fo:clip")?.to_string();
        crop_from_clip(&clip, self.picture_points(n))
    }

    /// The own size of the picture of a frame, in points.
    pub(super) fn picture_points(&self, n: &Node) -> (f32, f32) {
        own_size(&self.entries, n)
    }

    pub(super) fn xml_id_of(n: &Node) -> Option<String> {
        n.attr("xml:id").or_else(|| n.attr("draw:id")).map(|s| s.to_string())
    }

    pub(super) fn resolve_shape_id(page: &Node, xml_id: Option<&str>) -> Option<i32> {
        let xml_id = xml_id?;
        let i = page.children.iter().position(|c| Self::xml_id_of(c).as_deref() == Some(xml_id))?;
        Self::id_for(page, i)
    }

    pub(super) fn connector_of_node(page: &Node, n: &Node) -> Option<SConnector> {
        if n.name != "draw:connector" {
            return None;
        }
        let side = |key: &str, fallback: i32| n.attr(key).and_then(|v| v.parse::<i32>().ok()).map(connectors::side_of).unwrap_or(fallback);
        Some(SConnector {
            start_id: Self::resolve_shape_id(page, n.attr("draw:start-shape")),
            start_side: side("draw:start-glue-point", 1),
            end_id: Self::resolve_shape_id(page, n.attr("draw:end-shape")),
            end_side: side("draw:end-glue-point", 3),
        })
    }

    /// Gives the shape at `index` an xml:id a connector can name it by, when it has none.
    pub(super) fn ensure_xml_id(&mut self, slide: i32, index: usize, object_id: i32) -> String {
        if let Some(id) = self.page(slide).and_then(|p| p.children.get(index)).and_then(Self::xml_id_of) {
            return id;
        }
        let mut taken: HashSet<String> = HashSet::new();
        fn walk(n: &Node, taken: &mut HashSet<String>) {
            if let Some(id) = OdpDoc::xml_id_of(n) {
                taken.insert(id);
            }
            for c in &n.children {
                walk(c, taken);
            }
        }
        walk(&self.root, &mut taken);
        let mut id = format!("vo-shape-{object_id}");
        let mut k = 1;
        while taken.contains(&id) {
            id = format!("vo-shape-{object_id}-{k}");
            k += 1;
        }
        if let Some(page) = self.page_mut(slide) {
            if let Some(shape) = page.children.get_mut(index) {
                shape.set_attr("xml:id", Some(&id));
                shape.set_attr("draw:id", Some(&id));
            }
        }
        id
    }

    pub(super) fn box_fractions(&mut self, slide: i32, id: i32) -> Option<[f32; 4]> {
        self.objects(slide).into_iter().find(|o| o.id == id).map(|o| [o.x, o.y, o.w, o.h])
    }

    /// Re-routes the connector at child `index` between the shapes its ends are attached to.
    pub(super) fn reroute_connector(&mut self, slide: i32, index: usize) -> bool {
        let Some(page) = self.page(slide).cloned() else { return false };
        let Some(n) = page.children.get(index) else { return false };
        let Some(conn) = Self::connector_of_node(&page, n) else { return false };
        if conn.start_id.is_none() && conn.end_id.is_none() {
            return false;
        }
        let cur = Self::id_for(&page, index)
            .and_then(|id| self.box_fractions(slide, id))
            .unwrap_or([0.35, 0.4, 0.3, 0.2]);
        let from = conn.start_id.and_then(|id| self.box_fractions(slide, id)).unwrap_or([cur[0], cur[1] + cur[3] / 2.0, 0.0, 0.0]);
        let to = conn.end_id.and_then(|id| self.box_fractions(slide, id)).unwrap_or([cur[0] + cur[2], cur[1] + cur[3] / 2.0, 0.0, 0.0]);
        let pts = connectors::route(from, conn.start_side, to, conn.end_side);
        if pts.is_empty() {
            return false;
        }
        let (pw, ph) = (self.page_w, self.page_h);
        let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else { return false };
        if let Some(page) = self.page_mut(slide) {
            if let Some(n) = page.children.get_mut(index) {
                n.set_attr("svg:x1", Some(&cm(first.0 * pw)));
                n.set_attr("svg:y1", Some(&cm(first.1 * ph)));
                n.set_attr("svg:x2", Some(&cm(last.0 * pw)));
                n.set_attr("svg:y2", Some(&cm(last.1 * ph)));
            }
        }
        true
    }

    pub(super) fn reroute_attached(&mut self, slide: i32, xml_id: Option<&str>) {
        let Some(xml_id) = xml_id else { return };
        let indices: Vec<usize> = match self.page(slide) {
            Some(page) => page
                .children
                .iter()
                .enumerate()
                .filter(|(_, n)| {
                    n.name == "draw:connector" && (n.attr("draw:start-shape") == Some(xml_id) || n.attr("draw:end-shape") == Some(xml_id))
                })
                .map(|(i, _)| i)
                .collect(),
            None => return,
        };
        for i in indices {
            self.reroute_connector(slide, i);
        }
    }

    // -------------------------------------------------------------- charts

    pub(super) fn chart_dir_of(&self, n: &Node) -> Option<String> {
        let href = n.child("draw:object")?.attr("xlink:href")?;
        let dir = href.strip_prefix("./").unwrap_or(href).to_string();
        entry(&self.entries, &format!("{dir}/content.xml")).map(|_| dir)
    }
}

pub(super) fn cell_text(c: &Node) -> String {
    c.kids("text:p").map(plain).collect::<Vec<_>>().join("\n")
}

/// One text:p per line, each keeping the first paragraph's style and the first span's.
pub(super) fn set_cell_text(c: &mut Node, text: &str) {
    let p0 = c.child("text:p").cloned();
    let span = p0.as_ref().and_then(|p| p.all("text:span").into_iter().next().cloned());
    remove_children(c, true, |n| n.name == "text:p");
    for line in text.split('\n') {
        let mut p = Node::new("text:p", &[]);
        if let Some(p0) = &p0 {
            p.attrs = p0.attrs.clone();
        }
        if let Some(span) = &span {
            let mut sp = Node::new("text:span", &[]);
            sp.attrs = span.attrs.clone();
            set_node_text(&mut sp, line);
            p.add(sp);
        } else {
            set_node_text(&mut p, line);
        }
        c.add(p);
    }
}

pub(super) fn table_grid(t: &Node) -> Vec<Vec<Node>> {
    t.kids("table:table-row")
        .map(|r| r.children.iter().filter(|c| c.name == "table:table-cell" || c.name == "table:covered-table-cell").cloned().collect())
        .collect()
}

/// Merged cells, or row groups this editor does not rebuild: the table then keeps its size.
pub(super) fn merged_in(t: &Node) -> bool {
    !t.all("table:covered-table-cell").is_empty()
        || t.all("table:table-cell")
            .iter()
            .any(|c| c.attr("table:number-columns-spanned").is_some() || c.attr("table:number-rows-spanned").is_some())
        || t.children.iter().any(|c| c.name == "table:table-header-rows" || c.name == "table:table-rows")
}

pub(super) fn chart_table_xml(categories: &[String], series: &[(String, Vec<f64>)]) -> String {
    fn num(v: f64) -> String {
        if v.is_finite() { format!("{v}") } else { "0".into() }
    }
    let mut out = String::from("<table:table table:name=\"local-table\">");
    for _ in 0..series.len() + 1 {
        out.push_str("<table:table-column/>");
    }
    out.push_str("<table:table-row><table:table-cell/>");
    for (name, _) in series {
        out.push_str(&format!("<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>", esc(name)));
    }
    out.push_str("</table:table-row>");
    for (j, c) in categories.iter().enumerate() {
        out.push_str(&format!("<table:table-row><table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>", esc(c)));
        for (_, values) in series {
            let v = values.get(j).copied().unwrap_or(0.0);
            out.push_str(&format!(
                "<table:table-cell office:value-type=\"float\" office:value=\"{}\"><text:p>{}</text:p></table:table-cell>",
                num(v),
                num(v)
            ));
        }
        out.push_str("</table:table-row>");
    }
    out.push_str("</table:table>");
    out
}

pub(super) fn chart_series_xml(categories: &[String], series: &[(String, Vec<f64>)]) -> String {
    let last = categories.len() + 1;
    fn col(i: usize) -> String {
        let mut c = i;
        let mut sb = String::new();
        while c > 0 {
            sb.push((b'A' + ((c - 1) % 26) as u8) as char);
            c = (c - 1) / 26;
        }
        sb.chars().rev().collect()
    }
    series
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let c = col(i + 2);
            format!(
                "<chart:series chart:style-name=\"chSer{i}\" chart:values-cell-range-address=\"local-table.${c}$2:local-table.${c}${last}\" \
                 chart:label-cell-address=\"local-table.${c}$1\"><chart:data-point chart:repeated=\"{}\"/></chart:series>",
                categories.len()
            )
        })
        .collect()
}

pub(super) const CHART_PALETTE: [&str; 6] = ["4f7cac", "ed7d31", "a5a5a5", "ffc000", "5b9bd5", "70ad47"];

/// A whole embedded chart document (Object N/content.xml) over its own internal table.
pub(super) fn chart_content_xml(kind: i32, categories: &[String], series: &[(String, Vec<f64>)], title: &str) -> String {
    let cls = match kind {
        2 => "chart:line",
        3 => "chart:circle",
        _ => "chart:bar",
    };
    let ser_styles: String = (0..series.len())
        .map(|i| {
            format!(
                "<style:style style:name=\"chSer{i}\" style:family=\"chart\"><style:graphic-properties draw:fill=\"solid\" \
                 draw:fill-color=\"#{}\" draw:stroke=\"solid\" svg:stroke-color=\"#{}\"/></style:style>",
                CHART_PALETTE[i % CHART_PALETTE.len()],
                CHART_PALETTE[i % CHART_PALETTE.len()]
            )
        })
        .collect();
    let title_xml = if title.trim().is_empty() {
        String::new()
    } else {
        format!("<chart:title chart:style-name=\"chTitle\"><text:p>{}</text:p></chart:title>", esc(title))
    };
    let legend = if series.len() > 1 || kind == 3 { "<chart:legend chart:legend-position=\"bottom\"/>" } else { "" };
    let axes = if kind == 3 {
        // The parts of a pie go clockwise when this axis goes backward.
        "<chart:axis chart:dimension=\"y\" chart:name=\"primary-y\" chart:style-name=\"chTurn\"/>".to_string()
    } else {
        format!(
            "<chart:axis chart:dimension=\"x\" chart:name=\"primary-x\"><chart:categories chart:cell-range-address=\"local-table.$A$2:local-table.$A${}\"/></chart:axis>\
             <chart:axis chart:dimension=\"y\" chart:name=\"primary-y\"><chart:grid chart:style-name=\"chGrid\"/></chart:axis>",
            categories.len() + 1
        )
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
         xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
         xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
         xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" office:version=\"1.3\">\
         <office:automatic-styles>\
         <style:style style:name=\"chTitle\" style:family=\"chart\"><style:text-properties fo:font-size=\"18pt\" fo:font-weight=\"bold\"/></style:style>\
         <style:style style:name=\"chPlot\" style:family=\"chart\"><style:chart-properties chart:vertical=\"{}\" chart:data-source-has-labels=\"both\"/></style:style>\
         <style:style style:name=\"chGrid\" style:family=\"chart\"><style:graphic-properties draw:stroke=\"solid\" svg:stroke-color=\"#d9d9d9\"/></style:style>\
         <style:style style:name=\"chTurn\" style:family=\"chart\"><style:chart-properties chart:display-label=\"false\" chart:visible=\"false\" chart:reverse-direction=\"true\"/></style:style>\
         {ser_styles}</office:automatic-styles><office:body><office:chart>\
         <chart:chart chart:class=\"{cls}\" svg:width=\"16cm\" svg:height=\"9cm\">{title_xml}{legend}\
         <chart:plot-area chart:style-name=\"chPlot\" chart:data-source-has-labels=\"both\">{}{axes}</chart:plot-area>{}\
         </chart:chart></office:chart></office:body></office:document-content>",
        kind == 1,
        chart_series_xml(categories, series),
        chart_table_xml(categories, series)
    )
}

/// The text for a layout box from `texts` (the Kotlin `SlideLayouts.textFor`).
pub(super) fn layout_text(layout: i32, role: Role, texts: &[String]) -> String {
    let which = role as usize;
    if let Some(t) = texts.get(which) {
        return t.clone();
    }
    let body: Vec<&str> = texts.get(2).map(|t| t.lines().filter(|l| !l.trim().is_empty()).collect()).unwrap_or_default();
    match which {
        3 => body.iter().skip(body.len().div_ceil(2)).copied().collect::<Vec<_>>().join("\n"),
        2 => {
            if layout == layout::TWO_CONTENT as i32 || layout == layout::COMPARISON as i32 {
                body.iter().take(body.len().div_ceil(2)).copied().collect::<Vec<_>>().join("\n")
            } else {
                texts.get(2).cloned().unwrap_or_default()
            }
        }
        4 | 5 => texts.get(1).cloned().unwrap_or_default(),
        6 => "Picture".into(),
        _ => String::new(),
    }
}

impl OdpDoc {
    pub(super) fn replace_table(&mut self, slide: i32, frame_idx: usize, table: Node) {
        if let Some(page) = self.page_mut(slide) {
            if let Some(frame) = page.children.get_mut(frame_idx) {
                if let Some(slot) = frame.children.iter_mut().find(|c| c.name == "table:table") {
                    *slot = table;
                }
            }
        }
    }
}

pub(super) fn is_number_box(n: &Node) -> bool {
    n.name == "draw:frame" && n.attr("draw:name").map(|name| name.starts_with("Voffice slide number")).unwrap_or(false)
}

/// Rescales a node's children when the slide size changes (notes pages keep their size).
pub(super) fn rescale_children(parent: &mut Node, ow: f32, oh: f32, w_pt: f32, h_pt: f32, fit: Fit) {
    for n in &mut parent.children {
        if n.name == "presentation:notes" {
            continue;
        }
        let (x, y, w, h) = (pt(n.attr("svg:x")), pt(n.attr("svg:y")), pt(n.attr("svg:width")), pt(n.attr("svg:height")));
        if let (Some(x), Some(y), Some(w), Some(h)) = (x, y, w, h) {
            let r = size::rescale(Rect::new(x / ow, y / oh, w / ow, h / oh), (ow, oh), (w_pt, h_pt), fit);
            n.set_attr("svg:x", Some(&cm(r.x * w_pt)));
            n.set_attr("svg:y", Some(&cm(r.y * h_pt)));
            n.set_attr("svg:width", Some(&cm(r.w * w_pt)));
            n.set_attr("svg:height", Some(&cm(r.h * h_pt)));
        } else if n.name == "draw:g" {
            rescale_children(n, ow, oh, w_pt, h_pt, fit);
        } else if n.name == "draw:line" {
            for k in ["1", "2"] {
                let (Some(px), Some(py)) = (pt(n.attr(&format!("svg:x{k}"))), pt(n.attr(&format!("svg:y{k}")))) else { continue };
                let r = size::rescale(Rect::new(px / ow, py / oh, 0.0, 0.0), (ow, oh), (w_pt, h_pt), fit);
                n.set_attr(&format!("svg:x{k}"), Some(&cm(r.x * w_pt)));
                n.set_attr(&format!("svg:y{k}"), Some(&cm(r.y * h_pt)));
            }
        }
    }
}
