//! Reading a slide: styles, placeholders and master pages, text, tables, charts, media and animations.

use super::*;

/// Reads .odp pages; style/master/gradient nodes are cloned out of styles.xml + content.xml so the reader
/// borrows only the package and the content tree. Editable paragraphs register their path in `refs`.
pub(super) struct Reader<'a> {
    pub(super) entries: &'a Entries,
    pub(super) by_name: HashMap<String, Node>,
    pub(super) page_layouts: HashMap<String, Node>,
    pub(super) masters: HashMap<String, Node>,
    pub(super) gradients: HashMap<String, Node>,
    pub(super) list_styles: HashMap<String, Node>,
    pub(super) fill_images: HashMap<String, Node>,
    pub(super) imgs: RefCell<HashMap<String, Option<Picture>>>,
    pub(super) refs: RefCell<Vec<Vec<usize>>>,
    /// Groups inside groups being read now (see MAX_GROUP_DEPTH).
    pub(super) group_depth: std::cell::Cell<usize>,
    /// A paragraph is one line, also an empty one (see `DeckEditor::set_exact`).
    pub(super) exact: bool,
}

impl<'a> Reader<'a> {
    pub(super) fn new(entries: &'a Entries, content: &Node) -> Reader<'a> {
        let styles = entry(entries, "styles.xml").and_then(|b| parse_xml(b).ok());
        let mut r = Reader {
            group_depth: std::cell::Cell::new(0),
            exact: false,
            entries,
            by_name: HashMap::new(),
            page_layouts: HashMap::new(),
            masters: HashMap::new(),
            gradients: HashMap::new(),
            list_styles: HashMap::new(),
            fill_images: HashMap::new(),
            imgs: RefCell::new(HashMap::new()),
            refs: RefCell::new(Vec::new()),
        };
        // content.xml last: its automatic styles win on a name clash
        for root in styles.iter().chain([content]) {
            for s in root.all("style:style") {
                if let Some(name) = s.attr("style:name") {
                    r.by_name.insert(format!("{}:{name}", s.attr("style:family").unwrap_or("")), s.clone());
                    r.by_name.insert(format!(":{name}"), s.clone());
                }
            }
            for l in root.all("style:page-layout") {
                if let Some(name) = l.attr("style:name") {
                    r.page_layouts.insert(name.to_string(), l.clone());
                }
            }
            for m in root.all("style:master-page") {
                if let Some(name) = m.attr("style:name") {
                    r.masters.insert(name.to_string(), m.clone());
                }
            }
            for g in root.all("draw:gradient") {
                if let Some(name) = g.attr("draw:name") {
                    r.gradients.insert(name.to_string(), g.clone());
                }
            }
            for l in root.all("text:list-style") {
                if let Some(name) = l.attr("style:name") {
                    r.list_styles.insert(name.to_string(), l.clone());
                }
            }
            for f in root.all("draw:fill-image") {
                if let Some(name) = f.attr("draw:name") {
                    r.fill_images.insert(name.to_string(), f.clone());
                }
            }
        }
        r
    }

    pub(super) fn style(&self, name: Option<&str>, family: Option<&str>) -> Option<&Node> {
        let name = name?;
        self.by_name.get(&format!("{}:{name}", family.unwrap_or(""))).or_else(|| self.by_name.get(&format!(":{name}")))
    }

    /// A property of `props_el` (e.g. style:text-properties) on the style `name` or its parents.
    pub(super) fn prop(&self, name: Option<&str>, family: Option<&str>, props_el: &str, attr: &str) -> Option<String> {
        let mut s = self.style(name, family);
        let mut guard = 0;
        while let Some(st) = s {
            if guard >= 20 {
                break;
            }
            guard += 1;
            if let Some(v) = st.child(props_el).and_then(|p| p.attr(attr)) {
                return Some(v.to_string());
            }
            s = self.style(st.attr("style:parent-style-name"), st.attr("style:family"));
        }
        None
    }

    pub(super) fn page_size(&self, pages: &[&Node]) -> (f32, f32) {
        let master = pages
            .iter()
            .find_map(|p| p.attr("draw:master-page-name").and_then(|n| self.masters.get(n)))
            .or_else(|| self.masters.values().next());
        let props = master
            .and_then(|m| m.attr("style:page-layout-name"))
            .and_then(|n| self.page_layouts.get(n))
            .and_then(|l| l.child("style:page-layout-properties"))
            .or_else(|| {
                self.page_layouts
                    .values()
                    .find(|l| {
                        l.child("style:page-layout-properties").and_then(|p| p.attr("style:print-orientation")) == Some("landscape")
                    })
                    .and_then(|l| l.child("style:page-layout-properties"))
            });
        page_dims(pt(props.and_then(|p| p.attr("fo:page-width"))), pt(props.and_then(|p| p.attr("fo:page-height"))))
    }

    pub(super) fn picture(&self, href: &str) -> Option<Picture> {
        let key = href.strip_prefix("./").unwrap_or(href).to_string();
        if let Some(p) = self.imgs.borrow().get(&key) {
            return p.clone();
        }
        let pic = entry(self.entries, &key).and_then(|b| Picture::of(b.to_vec()));
        self.imgs.borrow_mut().insert(key, pic.clone());
        pic
    }

    pub(super) fn register(&self, path: &Option<Vec<usize>>) -> Option<i64> {
        let path = path.as_ref()?;
        let mut refs = self.refs.borrow_mut();
        refs.push(path.clone());
        Some(refs.len() as i64)
    }

    pub(super) fn deck(&self, pages: &[(Option<Vec<usize>>, &Node)]) -> Deck {
        let page_nodes: Vec<&Node> = pages.iter().map(|(_, p)| *p).collect();
        let (w, h) = self.page_size(&page_nodes);
        let slides = pages
            .iter()
            .map(|(page_path, page)| {
                let mut out: Vec<SShape> = Vec::new();
                let fill = |style_name: Option<&str>| {
                    color(
                        self.prop(style_name, Some("drawing-page"), "style:drawing-page-properties", "draw:fill-color")
                            .as_deref()
                            .filter(|_| {
                                self.prop(style_name, Some("drawing-page"), "style:drawing-page-properties", "draw:fill").as_deref()
                                    == Some("solid")
                            }),
                    )
                };
                let master = page.attr("draw:master-page-name").and_then(|n| self.masters.get(n));
                let bg = fill(page.attr("draw:style-name")).or_else(|| fill(master.and_then(|m| m.attr("draw:style-name"))));
                // A gradient or picture background is drawn as a shape over the whole page (the page's own, else the master's).
                let bg_shape = self.bg_shape(page.attr("draw:style-name")).or_else(|| {
                    master
                        .and_then(|m| m.attr("draw:style-name"))
                        .filter(|_| self.page_fill(page.attr("draw:style-name"), "draw:fill").is_none())
                        .and_then(|n| self.bg_shape(Some(n)))
                });
                if let Some(s) = bg_shape {
                    out.push(s);
                }
                // The master page's own artwork sits under every slide; its placeholders are templates, left out.
                // Master text is drawn but not editable (it lives in styles.xml).
                if let Some(master) = master {
                    let mut art: Vec<SShape> = Vec::new();
                    for n in &master.children {
                        if n.attr("presentation:class").is_some() {
                            continue;
                        }
                        match n.name.as_str() {
                            "draw:frame" | "draw:custom-shape" | "draw:rect" | "draw:ellipse" | "draw:line" | "draw:connector" => {
                                self.element(n, &None, w, h, 0.0, 0.0, &mut art)
                            }
                            "draw:g" => self.children(n, &None, w, h, 0.0, 0.0, &mut art),
                            _ => {}
                        }
                    }
                    for mut sh in art {
                        for l in &mut sh.lines {
                            l.ref_id = None;
                        }
                        out.push(sh);
                    }
                }
                // The slide's own shapes: each keeps its place on the page (for set_builds) and its click.
                let builds = click_builds(page);
                for (k, n) in page.children.iter().enumerate() {
                    let from = out.len();
                    let path = page_path.as_ref().map(|p| {
                        let mut p = p.clone();
                        p.push(k);
                        p
                    });
                    match n.name.as_str() {
                        "draw:frame" | "draw:custom-shape" | "draw:rect" | "draw:ellipse" | "draw:line" | "draw:connector" => {
                            self.element(n, &path, w, h, 0.0, 0.0, &mut out)
                        }
                        "draw:g" => self.children(n, &path, w, h, 0.0, 0.0, &mut out),
                        _ => continue,
                    }
                    let b = n.attr("xml:id").or_else(|| n.attr("draw:id")).and_then(|id| builds.get(id));
                    for sh in &mut out[from..] {
                        sh.key = Some(k as i32);
                        sh.build = b.map(|x| x.0).unwrap_or(0);
                        sh.effect = b.map(|x| x.1).unwrap_or(effects::FADE);
                        sh.name = n.attr("draw:name").map(|s| s.to_string());
                    }
                }
                // Speaker notes: the text frames of presentation:notes.
                let notes = page
                    .child("presentation:notes")
                    .map(|notes| {
                        notes
                            .all("draw:frame")
                            .into_iter()
                            .filter(|f| {
                                matches!(f.attr("presentation:class"), None | Some("notes")) && f.child("draw:image").is_none()
                            })
                            .flat_map(|f| f.all("text:p"))
                            .map(plain)
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let t_type = self
                    .prop(page.attr("draw:style-name"), Some("drawing-page"), "style:drawing-page-properties", "smil:type")
                    .or_else(|| page.all("anim:transitionFilter").first().and_then(|t| t.attr("smil:type")).map(|s| s.to_string()));
                let transition = match t_type.as_deref() {
                    None => 0,
                    Some("fade") => 1,
                    Some("pushWipe") => 2,
                    Some("slideWipe") => 4,
                    Some("ellipseWipe" | "irisWipe" | "zoom") => 5,
                    Some(
                        "barWipe" | "fourBoxWipe" | "clockWipe" | "waterfallWipe" | "snakeWipe" | "spiralWipe" | "barnDoorWipe"
                        | "blindsWipe" | "checkerBoardWipe" | "randomBarWipe",
                    ) => 3,
                    Some(_) => 1,
                };
                let attrs: Vec<(String, String)> = fx::ODF_TRANSITION_ATTRS
                    .iter()
                    .filter_map(|k| {
                        self.prop(page.attr("draw:style-name"), Some("drawing-page"), "style:drawing-page-properties", k)
                            .map(|v| (k.to_string(), v))
                    })
                    .collect();
                let trans_fx = fx::transition_from_odf(&attrs);
                let hidden = self
                    .prop(page.attr("draw:style-name"), Some("drawing-page"), "style:drawing-page-properties", "presentation:visibility")
                    .as_deref()
                    == Some("hidden");
                SlideM {
                    shapes: out,
                    bg,
                    notes,
                    transition: trans_fx.map(|t| t.kind.id() as i32).unwrap_or(transition),
                    hidden,
                    fx: trans_fx,
                    anims: odf_anims(page),
                }
            })
            .collect::<Vec<_>>();
        Deck { slides: if slides.is_empty() { vec![SlideM::default()] } else { slides }, w_pt: w, h_pt: h }
    }

    pub(super) fn page_fill(&self, style_name: Option<&str>, attr: &str) -> Option<String> {
        self.prop(style_name, Some("drawing-page"), "style:drawing-page-properties", attr)
    }

    pub(super) fn bg_shape(&self, style_name: Option<&str>) -> Option<SShape> {
        match self.page_fill(style_name, "draw:fill").as_deref() {
            Some("gradient") => {
                let g = self.gradients.get(self.page_fill(style_name, "draw:fill-gradient-name")?.as_str())?;
                let f = style::gradient_from_odf(mixed_xml(g).as_bytes())?;
                Some(SShape {
                    x: 0.0,
                    y: 0.0,
                    w: 1.0,
                    h: 1.0,
                    fill: fill_color(&f),
                    look: Some(ShapeStyle { fill: Some(f), ..Default::default() }),
                    ..Default::default()
                })
            }
            Some("bitmap") => {
                let href = self.fill_images.get(self.page_fill(style_name, "draw:fill-image-name")?.as_str())?.attr("xlink:href")?;
                let pic = self.picture(href)?;
                Some(SShape { x: 0.0, y: 0.0, w: 1.0, h: 1.0, image: Some(pic), ..Default::default() })
            }
            _ => None,
        }
    }

    /// Every graphic property of style `name` and its parents (the nearest wins).
    pub(super) fn graphic_chain(&self, name: Option<&str>, family: Option<&str>) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut s = self.style(name, family);
        let mut guard = 0;
        while let Some(st) = s {
            if guard >= 20 {
                break;
            }
            guard += 1;
            if let Some(g) = st.child("style:graphic-properties") {
                for (k, v) in &g.attrs {
                    if !out.iter().any(|(n, _)| n == k) {
                        out.push((k.clone(), v.clone()));
                    }
                }
            }
            s = self.style(st.attr("style:parent-style-name"), st.attr("style:family"));
        }
        out
    }

    pub(super) fn style_of_odf(&self, props: &[(String, String)]) -> ShapeStyle {
        let mut s = style::style_from_odf(props);
        let get = |k: &str| props.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        if get("draw:fill") == Some("gradient") {
            if let Some(g) = get("draw:fill-gradient-name").and_then(|n| self.gradients.get(n)) {
                if let Some(f) = style::gradient_from_odf(mixed_xml(g).as_bytes()) {
                    s.fill = Some(f);
                }
            }
        }
        s
    }

    /// The full look of a shape when its styles give more than plain colours.
    pub(super) fn look_of(&self, name: Option<&str>, family: Option<&str>, fill: Option<i32>, stroke: Option<i32>) -> Option<ShapeStyle> {
        let g = self.graphic_chain(name, family);
        let get = |k: &str| g.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        const LOOK_KEYS: [&str; 6] = ["draw:opacity", "svg:stroke-width", "draw:stroke-dash", "draw:marker-start", "draw:marker-end", "svg:stroke-opacity"];
        if get("draw:fill") != Some("gradient") && get("draw:shadow") != Some("visible") && !g.iter().any(|(k, _)| LOOK_KEYS.contains(&k.as_str())) {
            return None;
        }
        let mut s = self.style_of_odf(&g);
        if fill.is_none() {
            s.fill = None;
        }
        if stroke.is_none() {
            s.line = None;
        }
        Some(s)
    }

    /// The look of shape `n` (for the editor).
    pub(super) fn look_of_node(&self, n: &Node) -> Option<ShapeStyle> {
        let (g_name, g_family) = graphic_style_of(n);
        let g = self.graphic_chain(g_name, Some(g_family));
        if g.is_empty() {
            return None;
        }
        Some(self.style_of_odf(&g))
    }

    pub(super) fn children(&self, parent: &Node, path: &Option<Vec<usize>>, w: f32, h: f32, dx: f32, dy: f32, out: &mut Vec<SShape>) {
        for (i, n) in parent.children.iter().enumerate() {
            let p = path.as_ref().map(|p| {
                let mut p = p.clone();
                p.push(i);
                p
            });
            match n.name.as_str() {
                "draw:frame" | "draw:custom-shape" | "draw:rect" | "draw:ellipse" | "draw:line" | "draw:connector" => {
                    self.element(n, &p, w, h, dx, dy, out)
                }
                // Groups deeper than MAX_GROUP_DEPTH are left out (each level is one more call on a small stack).
                "draw:g" if self.group_depth.get() < MAX_GROUP_DEPTH => {
                    self.group_depth.set(self.group_depth.get() + 1);
                    self.children(n, &p, w, h, dx, dy, out);
                    self.group_depth.set(self.group_depth.get() - 1);
                }
                _ => {}
            }
        }
    }

    pub(super) fn element(&self, n: &Node, path: &Option<Vec<usize>>, w: f32, h: f32, dx: f32, dy: f32, out: &mut Vec<SShape>) {
        let mut x = (pt(n.attr("svg:x")).unwrap_or(0.0) + dx) / w;
        let mut y = (pt(n.attr("svg:y")).unwrap_or(0.0) + dy) / h;
        let mut fw = pt(n.attr("svg:width")).unwrap_or(0.0) / w;
        let mut fh = pt(n.attr("svg:height")).unwrap_or(0.0) / h;
        let cls = n.attr("presentation:class");
        let (g_name, g_family) = graphic_style_of(n);
        let g = |attr: &str| self.prop(g_name, Some(g_family), "style:graphic-properties", attr);
        // A line or connector runs from (x1, y1) to (x2, y2): its box, mirrored when it runs left or up.
        let mut line_flip: Option<(bool, bool)> = None;
        if n.name == "draw:line" || n.name == "draw:connector" {
            let x1 = pt(n.attr("svg:x1")).unwrap_or(0.0);
            let y1 = pt(n.attr("svg:y1")).unwrap_or(0.0);
            let x2 = pt(n.attr("svg:x2")).unwrap_or(0.0);
            let y2 = pt(n.attr("svg:y2")).unwrap_or(0.0);
            x = (x1.min(x2) + dx) / w;
            y = (y1.min(y2) + dy) / h;
            fw = (x2 - x1).abs() / w;
            fh = (y2 - y1).abs() / h;
            line_flip = Some((x2 < x1, y2 < y1));
        }
        let fill = match g("draw:fill").as_deref() {
            Some("solid") => color(g("draw:fill-color").as_deref()),
            Some("gradient") => g("draw:fill-gradient-name")
                .and_then(|name| self.gradients.get(&name))
                .and_then(|gr| color(gr.attr("draw:start-color")))
                .or_else(|| color(g("draw:fill-color").as_deref())),
            None => {
                if n.name != "draw:frame" {
                    color(g("draw:fill-color").as_deref())
                } else {
                    None
                }
            }
            _ => None,
        };
        let stroke = if g("draw:stroke").is_some() && g("draw:stroke").as_deref() != Some("none") {
            color(g("svg:stroke-color").as_deref())
        } else if line_flip.is_some() && g("draw:stroke").is_none() {
            color(g("svg:stroke-color").as_deref()).or(Some(0xFF00_0000_u32 as i32))
        } else {
            None
        };
        let anchor = match g("draw:textarea-vertical-align").as_deref() {
            Some("middle") => 1,
            Some("bottom") => 2,
            _ => 0,
        };

        if n.name == "draw:frame" {
            if n.child("draw:plugin").is_some() {
                let poster = n.child("draw:image").and_then(|i| i.attr("xlink:href")).and_then(|href| self.picture(href));
                if let Some(media) = media_of(self.entries, n, poster.clone()) {
                    let mut sh = SShape { x, y, w: fw, h: fh, image: poster, ..Default::default() };
                    sh.media = Some(media);
                    sh.alt_text = alt_of(n);
                    out.push(sh);
                    return;
                }
            }
            if let Some(href) = n.child("draw:object").and_then(|o| o.attr("xlink:href")) {
                if let Some(chart) = self.chart(href.strip_prefix("./").unwrap_or(href)) {
                    let mut sh = SShape { x, y, w: fw, h: fh, chart: Some(chart), ..Default::default() };
                    sh.alt_text = alt_of(n);
                    out.push(sh);
                    return;
                }
            }
            if let Some(t) = n.child("table:table") {
                let trs: Vec<&Node> = t.all("table:table-row");
                fn cells_of<'x>(r: &'x Node) -> Vec<&'x Node> {
                    r.children.iter().filter(|c| c.name == "table:table-cell" || c.name == "table:covered-table-cell").collect()
                }
                let rows: Vec<Vec<String>> = trs
                    .iter()
                    .map(|r| {
                        cells_of(r)
                            .iter()
                            .map(|c| {
                                if c.name == "table:covered-table-cell" {
                                    String::new()
                                } else {
                                    c.all("text:p").iter().map(|p| plain(p)).collect::<Vec<_>>().join("\n")
                                }
                            })
                            .collect()
                    })
                    .collect();
                // a cell's fill: its own style, else the row's default cell style
                let cell_fill = |st: Option<&str>| -> Option<i32> {
                    let f = self
                        .prop(st, Some("table-cell"), "loext:graphic-properties", "draw:fill")
                        .or_else(|| self.prop(st, Some("table-cell"), "style:graphic-properties", "draw:fill"));
                    if f.as_deref() != Some("solid") {
                        return None;
                    }
                    color(
                        self.prop(st, Some("table-cell"), "loext:graphic-properties", "draw:fill-color")
                            .or_else(|| self.prop(st, Some("table-cell"), "style:graphic-properties", "draw:fill-color"))
                            .as_deref(),
                    )
                };
                let fills: Vec<Vec<Option<i32>>> = trs
                    .iter()
                    .map(|r| cells_of(r).iter().map(|c| cell_fill(c.attr("table:style-name").or_else(|| r.attr("table:default-cell-style-name")))).collect())
                    .collect();
                let edge = trs
                    .first()
                    .and_then(|r| {
                        r.kids("table:table-cell").next().and_then(|c| c.attr("table:style-name")).or_else(|| r.attr("table:default-cell-style-name"))
                    })
                    .and_then(|st| self.prop(Some(st), Some("table-cell"), "style:paragraph-properties", "fo:border"))
                    .and_then(|b| b.rsplit(' ').next().and_then(|c| color(Some(c))));
                if !rows.is_empty() {
                    let mut sh = SShape {
                        x,
                        y,
                        w: fw,
                        h: fh,
                        table: Some(rows),
                        line: edge.or(Some(0xFF33_3333_u32 as i32)),
                        table_fill: if fills.iter().any(|r| r.iter().any(|c| c.is_some())) { Some(fills) } else { None },
                        ..Default::default()
                    };
                    sh.alt_text = alt_of(n);
                    out.push(sh);
                }
                return;
            }
            if let Some(href) = n.child("draw:image").and_then(|i| i.attr("xlink:href")) {
                if let Some(pic) = self.picture(href) {
                    let mut sh = SShape { x, y, w: fw, h: fh, image: Some(pic), ..Default::default() };
                    sh.alt_text = alt_of(n);
                    sh.crop = self.crop_of(n, fw * w, fh * h);
                    out.push(sh);
                    return;
                }
                // A picture (or a chart's replacement picture) that cannot be drawn: a grey box at its place.
                if n.child("draw:text-box").is_none() {
                    let mut sh = SShape { x, y, w: fw, h: fh, ..Default::default() };
                    sh.fill = Some(super::super::pptx::PICTURE_GAP_FILL);
                    sh.line = Some(super::super::pptx::PICTURE_GAP_LINE);
                    sh.alt_text = alt_of(n);
                    out.push(sh);
                    return;
                }
            }
        }
        let geom_name = match n.name.as_str() {
            "draw:ellipse" => "ellipse".to_string(),
            "draw:line" => "line".to_string(),
            "draw:connector" => match n.attr("draw:type") {
                Some("curve") => "curvedConnector3".to_string(),
                Some("line" | "lines") => "straightConnector1".to_string(),
                _ => "bentConnector3".to_string(),
            },
            "draw:custom-shape" => geom::from_odf(n.child("draw:enhanced-geometry").and_then(|e| e.attr("draw:type")).unwrap_or("")),
            _ => "rect".to_string(),
        };
        let (text_root, text_path) = match n.child("draw:text-box") {
            Some(tb) => {
                let i = n.children.iter().position(|c| std::ptr::eq(c, tb)).unwrap_or(0);
                (tb, path.as_ref().map(|p| {
                    let mut p = p.clone();
                    p.push(i);
                    p
                }))
            }
            None => (n, path.clone()),
        };
        let mut lines: Vec<SLine> = Vec::new();
        let mut counters = [0i32; 10];
        for para in paragraphs(text_root, &text_path) {
            // a numbered level counts its paragraphs; deeper levels start again
            let num = if para.in_list {
                para.style
                    .as_deref()
                    .and_then(|s| self.list_styles.get(s))
                    .and_then(|ls| ls.kids("text:list-level-style-number").find(|l| l.attr("text:level") == Some(&format!("{}", para.level + 1))))
            } else {
                None
            };
            let prefix = if let Some(num) = num {
                let lv = para.level.clamp(0, 9) as usize;
                counters[lv] += 1;
                for c in &mut counters[lv + 1..] {
                    *c = 0;
                }
                format!("{} ", list_number(num, counters[lv]))
            } else {
                let lv = para.level.clamp(0, 10) as usize;
                for c in &mut counters[lv..] {
                    *c = 0;
                }
                String::new()
            };
            // The master's artwork has no path: it is drawn and not edited.
            let exact = self.exact && para.path.is_some();
            let words = if exact { edit_text::pieces_of(&para.node) } else { Vec::new() };
            let list = if exact {
                let style = words.iter().find(|q| !q.atom).and_then(|q| q.span_style());
                vec![Seg { text: words.iter().map(|q| q.text.as_str()).collect(), span_style: style, ref_path: para.path.clone() }]
            } else {
                segments(&para.node, &para.path)
            };
            for seg in list {
                let text = if exact { seg.text.clone() } else { seg.text.trim_end().to_string() };
                let blank = text.trim().is_empty();
                if blank && !exact {
                    continue;
                }
                // An empty paragraph shows no bullet or number.
                let prefix = if blank { String::new() } else { prefix.clone() };
                let span = seg.span_style.as_deref();
                let p_style = para.node.attr("text:style-name");
                let t_of = |span: Option<&str>, attr: &str| {
                    self.prop(span, Some("text"), "style:text-properties", attr)
                        .or_else(|| self.prop(p_style, Some("paragraph"), "style:text-properties", attr))
                        .or_else(|| self.prop(n.attr("draw:text-style-name"), Some("paragraph"), "style:text-properties", attr))
                        .or_else(|| self.prop(g_name, Some(g_family), "style:text-properties", attr))
                };
                let usual = match cls {
                    Some("title") => 44.0,
                    Some("subtitle") => 32.0,
                    Some("outline") => 28.0,
                    _ => 18.0,
                };
                let look = |span: Option<&str>, end: usize| {
                    let t = |attr: &str| t_of(span, attr);
                    let weight = t("fo:font-weight");
                    SRun {
                        end,
                        size_pt: pt(t("fo:font-size").as_deref()).unwrap_or(usual),
                        bold: weight.as_deref() == Some("bold") || weight.as_deref().and_then(|v| v.parse::<i32>().ok()).unwrap_or(0) >= 600,
                        italic: t("fo:font-style").as_deref() == Some("italic"),
                        underline: t("style:text-underline-style").map(|v| v != "none").unwrap_or(false),
                        color: color(t("fo:color").as_deref()),
                        font: t("fo:font-family").or_else(|| t("style:font-name")).map(|f| f.trim_matches(|c| c == '\'' || c == '"').to_string()),
                        ..Default::default()
                    }
                };
                let first = look(span, 0);
                let mut parts: Vec<SRun> = Vec::new();
                let mut end = 0;
                for q in &words {
                    end += q.text.len();
                    let l = look(q.span_style().as_deref(), end);
                    match parts.last_mut() {
                        Some(last) if q.atom || (SRun { end, ..last.clone() }) == l => last.end = end,
                        _ if !q.text.is_empty() => parts.push(l),
                        _ => {}
                    }
                }
                if parts.len() < 2 {
                    parts.clear();
                }
                let align = self
                    .prop(p_style, Some("paragraph"), "style:paragraph-properties", "fo:text-align")
                    .or_else(|| self.prop(g_name, Some(g_family), "style:paragraph-properties", "fo:text-align"));
                let lh = self
                    .prop(p_style, Some("paragraph"), "style:paragraph-properties", "fo:line-height")
                    .or_else(|| self.prop(g_name, Some(g_family), "style:paragraph-properties", "fo:line-height"))
                    .filter(|v| v.ends_with('%'))
                    .and_then(|v| v.trim_end_matches('%').parse::<f32>().ok())
                    .map(|v| v / 100.0)
                    .unwrap_or(1.0);
                lines.push(SLine {
                    para: None,
                    runs: parts,
                    list: if !para.in_list || cls == Some("title") { 0 } else if num.is_some() { 2 } else { 1 },
                    text: format!("{prefix}{text}"),
                    size_pt: first.size_pt,
                    bold: first.bold,
                    bullet: para.in_list && cls != Some("title") && prefix.is_empty() && !blank,
                    color: first.color,
                    ref_id: self.register(&seg.ref_path),
                    italic: first.italic,
                    align: match align.as_deref() {
                        Some("center") => 1,
                        Some("end" | "right") => 2,
                        Some("start" | "left" | "justify") => 0,
                        _ => -1,
                    },
                    level: para.level,
                    bullet_char: if para.level == 0 { "•".into() } else { "–".into() },
                    underline: first.underline,
                    prefix: prefix.clone(),
                    font: first.font.clone(),
                    spacing: lh.clamp(0.5, 3.0),
                    space_before: -1.0,
                    space_after: -1.0,
                });
            }
        }
        if lines.is_empty() && fill.is_none() && stroke.is_none() && !(self.exact && path.is_some()) {
            return;
        }
        let open = line_flip.is_some();
        let mut sh = SShape {
            x,
            y,
            w: fw,
            h: fh,
            lines,
            fill: if open { None } else { fill },
            geom: geom_name,
            anchor,
            line: stroke,
            look: self.look_of(g_name, Some(g_family), if open { None } else { fill }, stroke),
            ..Default::default()
        };
        let eg = n.child("draw:enhanced-geometry");
        sh.flip_h = line_flip.map(|f| f.0).unwrap_or_else(|| eg.and_then(|e| e.attr("draw:mirror-horizontal")) == Some("true"));
        sh.flip_v = line_flip.map(|f| f.1).unwrap_or_else(|| eg.and_then(|e| e.attr("draw:mirror-vertical")) == Some("true"));
        sh.line_w = pt(g("svg:stroke-width").as_deref()).unwrap_or(0.0);
        sh.alt_text = alt_of(n);
        sh.connector = connector_of(n);
        let ends: Vec<(String, String)> = ["draw:marker-start", "draw:marker-end"]
            .iter()
            .filter_map(|k| g(k).map(|v| (k.to_string(), v)))
            .collect();
        if !ends.is_empty() {
            let mut props = vec![("draw:stroke".to_string(), "solid".to_string())];
            props.extend(ends);
            if let Some(line) = style::style_from_odf(&props).line {
                sh.head = line.head as i32;
                sh.tail = line.tail as i32;
            }
        }
        out.push(sh);
    }

    /// How a picture frame is cropped: fo:clip rect(top right bottom left) in its graphic style.
    pub(super) fn crop_of(&self, n: &Node, frame_w: f32, frame_h: f32) -> Option<SCrop> {
        let (g_name, g_family) = graphic_style_of(n);
        let clip = self.prop(g_name, Some(g_family), "style:graphic-properties", "fo:clip")?;
        crop_from_clip(&clip, frame_w, frame_h)
    }

    /// An embedded chart object: its kind from chart:class, values from the chart's own data table.
    pub(super) fn chart(&self, dir: &str) -> Option<SChart> {
        let root = parse_xml(entry(self.entries, &format!("{dir}/content.xml"))?).ok()?;
        chart_of_doc(&root, |name| self.style(name, Some("chart")).cloned())
    }
}

/// The style that carries a shape's graphic properties: a placeholder's presentation style, else its graphic style.
pub(super) fn graphic_style_of(n: &Node) -> (Option<&str>, &'static str) {
    match n.attr("presentation:style-name") {
        Some(s) => (Some(s), "presentation"),
        None => (n.attr("draw:style-name"), "graphic"),
    }
}

/// Alternative text of a shape: its svg:desc (Impress's alt text), else its svg:title.
pub(super) fn alt_of(n: &Node) -> Option<String> {
    let t = plain(n.child("svg:desc").or_else(|| n.child("svg:title"))?);
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

pub(super) fn crop_from_clip(clip: &str, frame_w: f32, frame_h: f32) -> Option<SCrop> {
    let inner = clip.strip_prefix("rect(").unwrap_or(clip).strip_suffix(')').unwrap_or(clip);
    let parts: Vec<&str> = inner.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).collect();
    if parts.len() != 4 {
        return None;
    }
    let frac = |v: &str, frame: f32, other: &str| -> f32 {
        if let Some(p) = v.strip_suffix('%') {
            return p.parse::<f32>().unwrap_or(0.0) / 100.0;
        }
        let len = pt(Some(v)).unwrap_or(0.0);
        let other_len = if other.ends_with('%') { 0.0 } else { pt(Some(other)).unwrap_or(0.0) };
        let whole = frame + len + other_len;
        if whole > 0.0 { len / whole } else { 0.0 }
    };
    let crop = SCrop {
        left: frac(parts[3], frame_w, parts[1]),
        top: frac(parts[0], frame_h, parts[2]),
        right: frac(parts[1], frame_w, parts[3]),
        bottom: frac(parts[2], frame_h, parts[0]),
    };
    (!crop.is_empty()).then_some(crop)
}

/// Embedded audio/video of a frame: its draw:plugin, with the frame's draw:image as the poster.
pub(super) fn media_of(entries: &Entries, n: &Node, poster: Option<Picture>) -> Option<SMedia> {
    let plugin = n.child("draw:plugin")?;
    let href = plugin.attr("xlink:href")?.strip_prefix("./").unwrap_or(plugin.attr("xlink:href")?);
    let bytes = entry(entries, href)?.to_vec();
    let ext = href.rsplit('.').next().unwrap_or("");
    let mime = plugin
        .attr("draw:mime-type")
        .filter(|m| !m.trim().is_empty())
        .map(|m| m.to_string())
        .unwrap_or_else(|| media::mime_of(ext, media::VIDEO));
    Some(SMedia {
        kind: media::kind_of(&mime, ext),
        mime,
        bytes,
        poster,
        name: href.rsplit('/').next().unwrap_or(href).to_string(),
    })
}

/// What a connector is attached to; the shape ids are resolved by the editor, which knows the page's objects.
pub(super) fn connector_of(n: &Node) -> Option<SConnector> {
    if n.name != "draw:connector" {
        return None;
    }
    let side = |key: &str, fallback: i32| {
        n.attr(key).and_then(|v| v.parse::<i32>().ok()).map(connectors::side_of).unwrap_or(fallback)
    };
    Some(SConnector { start_id: None, start_side: side("draw:start-glue-point", 1), end_id: None, end_side: side("draw:end-glue-point", 3) })
}

/// The page's animations, in sequence order (from its main sequence); keys are places on the page.
pub(super) fn odf_anims(page: &Node) -> Vec<Anim> {
    let parts: Vec<&Node> = page.children.iter().filter(|c| c.name == "anim:par" || c.name == "anim:seq").collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let xml = format!("<draw:page>{}</draw:page>", parts.iter().map(|p| mixed_xml(p)).collect::<String>());
    let ids: HashMap<String, u32> = page
        .children
        .iter()
        .enumerate()
        .filter_map(|(k, n)| n.attr("xml:id").or_else(|| n.attr("draw:id")).map(|id| (id.to_string(), k as u32)))
        .collect();
    fx::timing_from_odf(xml.as_bytes(), |id| ids.get(id).copied())
}

pub(super) struct Para {
    pub(super) node: Node,
    pub(super) path: Option<Vec<usize>>,
    pub(super) level: i32,
    pub(super) in_list: bool,
    pub(super) style: Option<String>,
}

/// Paragraphs in document order with their list nesting level and list style.
pub(super) fn paragraphs(root: &Node, path: &Option<Vec<usize>>) -> Vec<Para> {
    fn walk(n: &Node, path: &Option<Vec<usize>>, level: i32, in_list: bool, style: &Option<String>, out: &mut Vec<Para>) {
        for (i, c) in n.children.iter().enumerate() {
            let p = path.as_ref().map(|p| {
                let mut p = p.clone();
                p.push(i);
                p
            });
            match c.name.as_str() {
                "text:p" | "text:h" => out.push(Para {
                    node: c.clone(),
                    path: p,
                    level: if in_list { level } else { 0 },
                    in_list,
                    style: style.clone(),
                }),
                "text:list" => {
                    let st = c.attr("text:style-name").map(|s| s.to_string()).or_else(|| style.clone());
                    for (j, item) in c.children.iter().enumerate() {
                        let ip = p.as_ref().map(|p| {
                            let mut p = p.clone();
                            p.push(j);
                            p
                        });
                        match item.name.as_str() {
                            "text:list-item" => walk(item, &ip, if in_list { level + 1 } else { 0 }, true, &st, out),
                            // a list's unnumbered heading line
                            "text:list-header" => walk(item, &ip, if in_list { level + 1 } else { 0 }, false, &st, out),
                            _ => {}
                        }
                    }
                }
                "text:list-item" | "text:section" => walk(c, &p, level, in_list, style, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(root, path, 0, false, &None, &mut out);
    out
}

pub(super) struct Seg {
    pub(super) text: String,
    pub(super) span_style: Option<String>,
    pub(super) ref_path: Option<Vec<usize>>,
}

/// A paragraph as lines. Without a line break it is one line; a text:line-break starts a new line with its own
/// span style, editable when it is exactly one span.
pub(super) fn segments(p: &Node, path: &Option<Vec<usize>>) -> Vec<Seg> {
    if p.all("text:line-break").is_empty() {
        return vec![Seg {
            text: plain(p),
            span_style: p.all("text:span").first().and_then(|s| s.attr("text:style-name")).map(|s| s.to_string()),
            ref_path: path.clone(),
        }];
    }
    // (text, span index) pieces per line; spans: (path, style, has break/page-number/date inside)
    let mut spans: Vec<(Option<Vec<usize>>, Option<String>, bool)> = Vec::new();
    let mut groups: Vec<Vec<(String, Option<usize>)>> = vec![Vec::new()];
    fn walk(
        n: &Node,
        path: &Option<Vec<usize>>,
        span: Option<usize>,
        spans: &mut Vec<(Option<Vec<usize>>, Option<String>, bool)>,
        groups: &mut Vec<Vec<(String, Option<usize>)>>,
    ) {
        for item in &n.order {
            match item {
                Item::Text(t) => {
                    if let Some(g) = groups.last_mut() {
                        g.push((t.clone(), span));
                    }
                }
                Item::Child(i) => {
                    let Some(c) = n.children.get(*i) else { continue };
                    let cp = path.as_ref().map(|p| {
                        let mut p = p.clone();
                        p.push(*i);
                        p
                    });
                    match c.name.as_str() {
                        "text:line-break" => groups.push(Vec::new()),
                        "text:span" => {
                            let bad = !c.all("text:line-break").is_empty()
                                || !c.all("text:page-number").is_empty()
                                || !c.all("text:date").is_empty();
                            spans.push((cp.clone(), c.attr("text:style-name").map(|s| s.to_string()), bad));
                            let idx = spans.len() - 1;
                            walk(c, &cp, Some(idx), spans, groups);
                        }
                        "text:s" | "text:tab" => {
                            let mut holder = Node::new("text:p", &[]);
                            holder.children.push(c.clone());
                            rebuild_order(&mut holder);
                            if let Some(g) = groups.last_mut() {
                                g.push((plain(&holder), span));
                            }
                        }
                        "text:note" | "office:annotation" => {}
                        _ => walk(c, &cp, span, spans, groups),
                    }
                }
            }
        }
        if n.order.is_empty() && !n.text.is_empty() {
            if let Some(g) = groups.last_mut() {
                        g.push((n.text.clone(), span));
                    }
        }
    }
    walk(p, path, None, &mut spans, &mut groups);
    groups
        .iter()
        .map(|g| {
            let mut distinct: Vec<Option<usize>> = Vec::new();
            for (_, s) in g {
                if !distinct.contains(s) {
                    distinct.push(*s);
                }
            }
            let only = if distinct.len() == 1 { distinct[0] } else { None };
            // editable only when this line is the whole of one span (no break inside it)
            let ref_path = only.and_then(|idx| {
                let (sp, _, bad) = &spans[idx];
                if *bad || groups.iter().filter(|gg| gg.iter().any(|(_, s)| *s == Some(idx))).count() != 1 {
                    None
                } else {
                    sp.clone()
                }
            });
            Seg {
                text: g.iter().map(|(t, _)| t.as_str()).collect(),
                span_style: g
                    .iter()
                    .find(|(t, _)| !t.trim().is_empty())
                    .and_then(|(_, s)| *s)
                    .and_then(|idx| spans[idx].1.clone()),
                ref_path,
            }
        })
        .collect()
}

/// A chart document's data: kind from chart:class, values from its internal table (first row = series names).
pub(super) fn chart_of_doc(root: &Node, outer_style: impl Fn(Option<&str>) -> Option<Node>) -> Option<SChart> {
    let c = root.all("chart:chart").into_iter().next()?;
    let chart_style = |name: Option<&str>| -> Option<Node> {
        name.and_then(|n| root.all("style:style").into_iter().find(|s| s.attr("style:name") == Some(n)).cloned())
            .or_else(|| outer_style(name))
    };
    let kind = match c.attr("chart:class") {
        Some("chart:line" | "chart:area") => 2,
        Some("chart:circle" | "chart:ring") => 3,
        _ => {
            let vertical = root
                .all("chart:plot-area")
                .into_iter()
                .next()
                .and_then(|pa| chart_style(pa.attr("chart:style-name")))
                .and_then(|st| st.child("style:chart-properties").and_then(|p| p.attr("chart:vertical")).map(|v| v.to_string()));
            if vertical.as_deref() == Some("true") { 1 } else { 0 }
        }
    };
    let rows: Vec<Vec<(String, Option<String>)>> = root
        .all("table:table-row")
        .iter()
        .map(|r| {
            r.kids("table:table-cell")
                .map(|cell| (cell.all("text:p").iter().map(|p| plain(p)).collect::<String>(), cell.attr("office:value").map(|v| v.to_string())))
                .collect()
        })
        .collect();
    if rows.len() < 2 {
        return None;
    }
    let names: Vec<String> = rows[0].iter().skip(1).map(|c| c.0.clone()).collect();
    let cats: Vec<String> = rows.iter().skip(1).map(|r| r.first().map(|c| c.0.clone()).unwrap_or_default()).collect();
    let series = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            (
                name.clone(),
                rows.iter()
                    .skip(1)
                    .map(|r| {
                        r.get(i + 1)
                            .and_then(|v| v.1.as_deref().and_then(|x| x.parse::<f64>().ok()).or_else(|| v.0.parse::<f64>().ok()))
                            .unwrap_or(0.0)
                    })
                    .collect(),
            )
        })
        .collect();
    let title = root
        .all("chart:title")
        .first()
        .map(|t| t.all("text:p").iter().map(|p| plain(p)).collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    Some(SChart { kind, categories: cats, series, title, look: None })
}
