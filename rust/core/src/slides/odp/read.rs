//! Reading a slide: styles, placeholders and master pages, text, tables, charts, media and animations.

use super::super::model::STile;
use super::text::TextFrom;
use super::*;
use crate::odf_geom;

/// Reads .odp pages; style/master/gradient nodes are cloned out of styles.xml + content.xml so the reader
/// borrows only the package and the content tree. Editable paragraphs register their path in `refs`.
pub(super) struct Reader<'a> {
    pub(super) entries: &'a Entries,
    pub(super) by_name: HashMap<String, Node>,
    /// The styles of styles.xml. The automatic ones can have the names of others in content.xml, and a master page means these.
    of_masters: (HashMap<String, Node>, HashMap<String, Node>),
    /// A master page is read now.
    pub(super) in_master: std::cell::Cell<bool>,
    pub(super) page_layouts: HashMap<String, Node>,
    pub(super) masters: HashMap<String, Node>,
    pub(super) gradients: HashMap<String, Node>,
    pub(super) list_styles: HashMap<String, Node>,
    pub(super) fill_images: HashMap<String, Node>,
    /// The default style of each kind of object.
    pub(super) defaults: HashMap<String, Node>,
    /// The family of each font face.
    pub(super) faces: HashMap<String, String>,
    pub(super) dashes: HashMap<String, Node>,
    hatches: HashMap<String, Node>,
    /// Fills that become transparent in steps.
    pub(super) opacities: HashMap<String, Node>,
    pub(super) templates: HashMap<String, Node>,
    /// The size of the slide in points.
    pub(super) size: std::cell::Cell<(f32, f32)>,
    /// The colour behind the slide that is read now.
    pub(super) bg: std::cell::Cell<Option<i32>>,
    /// The borders of the page: top, right, bottom, left.
    pub(super) borders: std::cell::Cell<[f32; 4]>,
    /// LibreOffice or OpenOffice wrote the file.
    pub(super) libre: bool,
    /// The names of the slides, for links from slide to slide.
    names: Vec<Option<String>>,
    /// The words of headers, footers and dates, by kind and name.
    pub(super) decls: HashMap<String, String>,
    /// The format codes of the dates and times, by the name of their style.
    pub(super) dates: HashMap<String, String>,
    pub(super) page: RefCell<PageInfo>,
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
            of_masters: Default::default(),
            in_master: std::cell::Cell::new(false),
            page_layouts: HashMap::new(),
            masters: HashMap::new(),
            gradients: HashMap::new(),
            list_styles: HashMap::new(),
            fill_images: HashMap::new(),
            defaults: HashMap::new(),
            faces: HashMap::new(),
            dashes: HashMap::new(),
            hatches: HashMap::new(),
            opacities: HashMap::new(),
            templates: HashMap::new(),
            size: std::cell::Cell::new((960.0, 540.0)),
            bg: std::cell::Cell::new(None),
            borders: std::cell::Cell::new([0.0; 4]),
            libre: {
                let meta = entry(entries, "meta.xml").and_then(|b| parse_xml(b).ok());
                let names = |n: &Node| n.all("meta:generator").iter().any(|g| ["LibreOffice", "OpenOffice", "Collabora", "NeoOffice"].iter().any(|k| g.text.contains(k)));
                meta.as_ref().is_some_and(names) || names(content)
            },
            names: names_of(content),
            decls: HashMap::new(),
            dates: HashMap::new(),
            page: RefCell::new(PageInfo::default()),
            imgs: RefCell::new(HashMap::new()),
            refs: RefCell::new(Vec::new()),
        };
        // content.xml last: its automatic styles win on a name clash
        for (k, root) in styles.iter().chain([content]).enumerate() {
            if k > 0 {
                r.of_masters = (r.by_name.clone(), r.list_styles.clone());
            }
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
            for d in root.all("style:default-style") {
                if let Some(f) = d.attr("style:family") {
                    r.defaults.insert(f.to_string(), d.clone());
                }
            }
            for f in root.all("style:font-face") {
                if let (Some(name), Some(family)) = (f.attr("style:name"), f.attr("svg:font-family")) {
                    r.faces.insert(name.to_string(), family.split(',').next().unwrap_or("").trim().trim_matches(|c| c == '\'' || c == '"').to_string());
                }
            }
            for (tag, map) in [("draw:stroke-dash", &mut r.dashes), ("draw:opacity", &mut r.opacities), ("draw:hatch", &mut r.hatches)] {
                for d in root.all(tag) {
                    if let Some(name) = d.attr("draw:name") {
                        map.insert(name.to_string(), d.clone());
                    }
                }
            }
            for tag in ["number:date-style", "number:time-style"] {
                for d in root.all(tag) {
                    if let Some(name) = d.attr("style:name") {
                        r.dates.insert(name.to_string(), crate::odf_numfmt::code_of(d, &HashMap::new()));
                    }
                }
            }
            for (tag, kind) in [("presentation:header-decl", "header"), ("presentation:footer-decl", "footer"), ("presentation:date-time-decl", "date-time")] {
                for d in root.all(tag) {
                    let today = (d.attr("presentation:source") == Some("current-date")).then(|| r.now_as(d)).flatten();
                    r.decls.insert(format!("{kind}:{}", d.attr("presentation:name").unwrap_or("")), today.unwrap_or_else(|| plain(d)));
                }
            }
            for t in root.all("table:table-template") {
                if let Some(name) = t.attr("table:name").or_else(|| t.attr("text:style-name")) {
                    r.templates.insert(name.to_string(), t.clone());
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

    /// The time of the user in the form that the data style of `n` says.
    pub(super) fn now_as(&self, n: &Node) -> Option<String> {
        let code = self.dates.get(n.attr("style:data-style-name")?)?;
        Some(crate::numfmt::fmt_custom(crate::slides::date::now(), code)).filter(|t| !t.is_empty())
    }

    pub(super) fn style(&self, name: Option<&str>, family: Option<&str>) -> Option<&Node> {
        let name = name?;
        let map = if self.in_master.get() && !self.of_masters.0.is_empty() { &self.of_masters.0 } else { &self.by_name };
        map.get(&format!("{}:{name}", family.unwrap_or(""))).or_else(|| map.get(&format!(":{name}")))
    }

    pub(super) fn list_style(&self, name: &str) -> Option<&Node> {
        if self.in_master.get() && !self.of_masters.1.is_empty() { self.of_masters.1.get(name) } else { self.list_styles.get(name) }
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
        let side = |k: &str| pt(props.and_then(|p| p.attr(&format!("fo:margin-{k}")).or_else(|| p.attr("fo:margin")))).unwrap_or(0.0).clamp(0.0, 500.0);
        self.borders.set([side("top"), side("right"), side("bottom"), side("left")]);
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
        self.size.set((w, h));
        let slides = pages
            .iter()
            .enumerate()
            .map(|(no, (page_path, page))| {
                let said = |use_name: &str, decl: &str| {
                    let name = page.attr(use_name)?;
                    self.decls.get(&format!("{decl}:{name}")).cloned()
                };
                *self.page.borrow_mut() = PageInfo {
                    no: no + 1,
                    count: pages.len(),
                    name: page.attr("draw:name").map_or_else(|| format!("Slide {}", no + 1), str::to_string),
                    header: said("presentation:use-header-name", "header").unwrap_or_default(),
                    footer: said("presentation:use-footer-name", "footer").unwrap_or_default(),
                    date: said("presentation:use-date-time-name", "date-time").unwrap_or_default(),
                };
                let mut out: Vec<SShape> = Vec::new();
                let master = page.attr("draw:master-page-name").and_then(|n| self.masters.get(n));
                // The page's own background counts, else that of its master.
                let own = page.attr("draw:style-name").filter(|n| self.page_fill(Some(n), "draw:fill").is_some_and(|f| f != "none"));
                self.in_master.set(own.is_none());
                let back = own.or_else(|| master.and_then(|m| m.attr("draw:style-name"))).map(|n| self.background(n, own.is_some()));
                self.in_master.set(false);
                let (bg, bg_shape) = back.unwrap_or_default();
                if let Some(s) = bg_shape {
                    out.push(s);
                }
                // The master page's own artwork sits under every slide; its placeholders are templates, left out.
                // Master text is drawn but not editable (it lives in styles.xml).
                let shows = |a: &str| self.page_fill(page.attr("draw:style-name"), a).as_deref() == Some("true");
                self.bg.set(bg);
                if let Some(master) = master.filter(|_| self.page_fill(page.attr("draw:style-name"), "presentation:background-objects-visible").as_deref() != Some("false")) {
                    let mut art: Vec<SShape> = Vec::new();
                    for n in &master.children {
                        // Of the places for text only those at the edge of the slide show, when the slide wants them.
                        let shown = match n.attr("presentation:class") {
                            None => true,
                            Some("footer") => shows("presentation:display-footer"),
                            Some("header") => shows("presentation:display-header"),
                            Some("date-time") => shows("presentation:display-date-time"),
                            Some("page-number") => shows("presentation:display-page-number"),
                            _ => false,
                        };
                        if shown && n.name != "presentation:notes" {
                            self.in_master.set(true);
                            self.shape(n, &None, w, h, &mut art);
                            self.in_master.set(false);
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
                    if n.name != "draw:g" && n.name != "draw:a" && !is_drawn(&n.name) {
                        continue;
                    }
                    self.shape(n, &path, w, h, &mut out);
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

    /// The background that a page style gives: a colour over the whole page, or something that is drawn first.
    fn background(&self, style_name: &str, own: bool) -> (Option<i32>, Option<SShape>) {
        let mut props: Vec<(String, String)> = Vec::new();
        for (k, v) in self.chain(Some(style_name), "drawing-page").iter().filter_map(|s| s.child("style:drawing-page-properties")).flat_map(|g| &g.attrs) {
            if !props.iter().any(|(n, _)| n == k) {
                props.push((k.clone(), v.clone()));
            }
        }
        let has = |props: &[(String, String)], k: &str| props.iter().any(|(n, _)| n == k);
        if self.style(Some(style_name), Some("drawing-page")).is_none() {
            return (None, None);
        }
        // LibreOffice writes no fill for a master page that has the usual one, which is a colour.
        if !has(&props, "draw:fill") && self.libre {
            props.push(("draw:fill".into(), "solid".into()));
        }
        if !has(&props, "draw:fill-color") {
            let usual = self.defaults.get("graphic").and_then(|d| d.child("style:graphic-properties")?.attr("draw:fill-color")).unwrap_or("#729fcf");
            props.push(("draw:fill-color".into(), usual.to_string()));
        }
        let get = |k: &str| props.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        // A master can keep the borders of the page free.
        let (w, h) = self.size.get();
        let b = if own || get("draw:background-size").as_deref() != Some("border") { [0.0; 4] } else { self.borders.get() };
        let area = SShape { x: b[3] / w, y: b[0] / h, w: 1.0 - (b[1] + b[3]) / w, h: 1.0 - (b[0] + b[2]) / h, ..Default::default() };
        let whole = b == [0.0; 4];
        if let Some(pic) = self.hatched(&props, area.w * w, area.h * h) {
            return (None, Some(SShape { image: Some(pic), ..area }));
        }
        let Some(f) = self.style_of_odf(&props).fill else { return (None, None) };
        match f {
            Fill::None => (None, None),
            Fill::Solid(c) => {
                // The page is white under a colour that lets light through.
                let a = c >> 24;
                let c = 0xFF00_0000 | [16, 8, 0].iter().fold(0, |o, s| o << 8 | (((c >> s) & 255) * a + 255 * (255 - a)) / 255);
                if whole { (Some(c as i32), None) } else { (None, Some(SShape { fill: Some(c as i32), ..area })) }
            }
            Fill::Picture { rel_id, .. } => {
                let Some((pic, tile)) = self.pattern(&rel_id, &props, (area.w * w, area.h * h)) else {
                    // The picture is not there: the colour stands in for it.
                    return (get("draw:fill-color").as_deref().and_then(rgb), None);
                };
                let area = match tile.as_ref().filter(|_| get("style:repeat").as_deref() == Some("no-repeat")) {
                    // One copy at its place.
                    Some(t) => {
                        let (aw, ah) = (area.w * w, area.h * h);
                        let at = |k: u8, side: f32, own: f32| (side - own) * f32::from(k) / 2.0;
                        return (None, Some(SShape { x: area.x + (at(t.align.0, aw, t.w) + t.dx) / w, y: area.y + (at(t.align.1, ah, t.h) + t.dy) / h, w: t.w / w, h: t.h / h, image: Some(pic), ..Default::default() }));
                    }
                    None => area,
                };
                (None, Some(SShape { image: Some(pic), tile, ..area }))
            }
            f => (None, Some(SShape { fill: fill_color(&f), look: Some(ShapeStyle { fill: Some(f), ..Default::default() }), ..area })),
        }
    }

    /// The look that graphic properties say, with the gradients, dashes and steps of opacity that they name.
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
        let steps = get("draw:opacity-name").and_then(|n| self.opacities.get(n));
        if let Some(f) = s.fill.take() {
            s.fill = Some(style::with_opacity(f, steps, get("draw:opacity").and_then(style::odf_share)));
        }
        if let (Some(l), Some(d)) = (&mut s.line, get("draw:stroke-dash").and_then(|n| self.dashes.get(n))) {
            if l.dash != style::Dash::Solid {
                l.dash = style::dash_of_odf(d, l.width_pt).unwrap_or(l.dash);
            }
        }
        s
    }

    /// The look of shape `n` (for the editor).
    pub(super) fn look_of_node(&self, n: &Node) -> Option<ShapeStyle> {
        let (g_name, g_family) = graphic_style_of(n);
        let g = merged(&self.chain(g_name, g_family));
        if g.is_empty() {
            return None;
        }
        Some(self.style_of_odf(&g))
    }

    pub(super) fn children(&self, parent: &Node, path: &Option<Vec<usize>>, w: f32, h: f32, out: &mut Vec<SShape>) {
        for (i, n) in parent.children.iter().enumerate() {
            let p = path.as_ref().map(|p| {
                let mut p = p.clone();
                p.push(i);
                p
            });
            self.shape(n, &p, w, h, out);
        }
    }

    /// Any object of a page: a shape, a group, or a link around them.
    pub(super) fn shape(&self, n: &Node, path: &Option<Vec<usize>>, w: f32, h: f32, out: &mut Vec<SShape>) {
        // An object that shows neither on the screen nor on paper.
        if n.attr_local("display") == Some("none") {
            return;
        }
        let from = out.len();
        self.drawn(n, path, w, h, out);
        // A click on an object in a group goes where that object says, else where the group says.
        if let Some(link) = click_of(n, &self.names) {
            for s in &mut out[from..] {
                s.link.get_or_insert_with(|| link.clone());
            }
        }
    }

    /// Where the words in a text:a go.
    pub(super) fn words_link(&self, shells: &[Node]) -> Option<String> {
        inside(shells.iter().rev().find(|s| s.name == "text:a")?.attr("xlink:href")?, &self.names)
    }

    fn drawn(&self, n: &Node, path: &Option<Vec<usize>>, w: f32, h: f32, out: &mut Vec<SShape>) {
        match n.name.as_str() {
            // Groups deeper than MAX_GROUP_DEPTH are left out (each level is one more call on a small stack).
            "draw:g" | "draw:a" if self.group_depth.get() < MAX_GROUP_DEPTH => {
                self.group_depth.set(self.group_depth.get() + 1);
                self.children(n, path, w, h, out);
                self.group_depth.set(self.group_depth.get() - 1);
            }
            s if is_drawn(s) => self.element(n, path, w, h, out),
            _ => {}
        }
    }

    pub(super) fn element(&self, n: &Node, path: &Option<Vec<usize>>, w: f32, h: f32, out: &mut Vec<SShape>) {
        let mut p = odf_geom::place(n);
        let cls = n.attr("presentation:class");
        let (g_name, g_family) = graphic_style_of(n);
        let chain = self.shape_chain(g_name, g_family);
        let props = merged(&chain);
        let g = |k: &str| props.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let frame = n.name == "draw:frame";
        // A line or connector runs from (x1, y1) to (x2, y2): its box, mirrored when it runs left or up.
        let mut line_flip: Option<(bool, bool)> = None;
        let mut path_geom = None;
        match n.name.as_str() {
            "draw:line" | "draw:connector" | "draw:measure" => {
                let at = |a: &str| pt(n.attr(a)).unwrap_or(0.0);
                let (x1, y1, x2, y2) = (at("svg:x1"), at("svg:y1"), at("svg:x2"), at("svg:y2"));
                p = odf_geom::Place { x: x1.min(x2), y: y1.min(y2), w: (x2 - x1).abs(), h: (y2 - y1).abs(), ..Default::default() };
                line_flip = Some((x2 < x1, y2 < y1));
                // The way of a connector starts at its first end.
                if n.name == "draw:connector" && !matches!(n.attr("draw:type"), Some("line")) {
                    if let Some((spec, first, size)) = odf_geom::way(n) {
                        p = odf_geom::Place { x: x1 - first.0, y: y1 - first.1, w: size.0, h: size.1, ..Default::default() };
                        path_geom = Some(spec);
                    }
                }
            }
            "draw:circle" | "draw:ellipse" => {
                if let (Some(cx), Some(cy)) = (pt(n.attr("svg:cx")), pt(n.attr("svg:cy"))) {
                    let r = pt(n.attr("svg:r"));
                    let (rx, ry) = (r.or(pt(n.attr("svg:rx"))).unwrap_or(0.0), r.or(pt(n.attr("svg:ry"))).unwrap_or(0.0));
                    p = odf_geom::Place { x: cx - rx, y: cy - ry, w: 2.0 * rx, h: 2.0 * ry, ..p };
                }
                path_geom = odf_geom::pie(n, p.w, p.h);
            }
            "draw:path" | "draw:polygon" | "draw:polyline" => path_geom = odf_geom::drawn(n),
            "draw:regular-polygon" => path_geom = odf_geom::regular(n),
            "draw:caption" => path_geom = odf_geom::caption(n, p.w, p.h),
            _ => {}
        }
        let (x, y, fw, fh) = (p.x / w, p.y / h, p.w / w, p.h / h);
        let place = |sh: SShape| {
            let mut sh = SShape { x, y, w: fw, h: fh, rotation: p.turn, ..sh };
            sh.flip_v ^= p.flip;
            sh.alt_text = alt_of(n);
            sh
        };
        let turned = |sh: SShape| SShape { rotation: p.turn, alt_text: alt_of(n), ..sh };
        // The styles that a file has say what a shape without a word on it looks like.
        let usual = !frame && (self.libre || self.defaults.contains_key("graphic"));
        let mut look = self.style_of_odf(&props);
        if look.fill.is_none() && usual {
            look.fill = Some(Fill::Solid(color(g("draw:fill-color")).unwrap_or(0xFF72_9FCF_u32 as i32) as u32));
        } else if look.fill.is_none() && !frame {
            look.fill = color(g("draw:fill-color")).map(|c| Fill::Solid(c as u32));
        }
        let mut line_known = g("draw:stroke").is_some_and(|s| s != "none");
        if g("draw:stroke").is_none() && (usual || line_flip.is_some()) {
            line_known = true;
            let mut with = props.clone();
            with.push(("draw:stroke".into(), "solid".into()));
            look.line = self.style_of_odf(&with).line;
        }
        let empty_place = n.attr("presentation:placeholder") == Some("true");
        if !line_known || empty_place {
            look.line = None;
        }
        if g("loext:fill-use-slide-background") == Some("true") {
            look.fill = self.bg.get().map(|c| Fill::Solid(c as u32));
        }
        if line_flip.is_some() || empty_place || matches!(look.fill, Some(Fill::None)) || n.name == "draw:polyline" {
            look.fill = None;
        }
        let mut image = None;
        let mut tile = None;
        let mut opacity = 1.0;
        let share = || g("draw:opacity").and_then(style::odf_share).unwrap_or(1.0).clamp(0.0, 1.0);
        if let Some(pic) = look.fill.as_ref().and_then(|_| self.hatched(&props, p.w, p.h)) {
            (image, opacity) = (Some(pic), share());
            look.fill = None;
        }
        if let Some(Fill::Picture { rel_id, .. }) = &look.fill {
            if let Some((pic, t)) = self.pattern(rel_id, &props, (p.w, p.h)) {
                image = Some(pic);
                tile = t;
                opacity = share();
            }
            look.fill = None;
        }
        let stroke = look.line.as_ref().and_then(|l| l.color).map(|c| c as i32);

        if frame {
            if n.child("draw:plugin").is_some() {
                let poster = n.child("draw:image").and_then(|i| i.attr("xlink:href")).and_then(|href| self.picture(href));
                if let Some(media) = media_of(self.entries, n, poster.clone()) {
                    out.push(place(SShape { image: poster, media: Some(media), ..Default::default() }));
                    return;
                }
            }
            if let Some(href) = n.child("draw:object").and_then(|o| o.attr("xlink:href")) {
                if let Some(chart) = self.chart(href.strip_prefix("./").unwrap_or(href), (p.w, p.h)) {
                    let (chart, back) = chart;
                    out.push(place(SShape { chart: Some(chart), ..back }));
                    return;
                }
            }
            if let Some(t) = n.child("table:table") {
                if let Some(sh) = self.table(t, [x, y, fw, fh], &path.as_ref().and_then(|p| Some([&p[..], &[n.children.iter().position(|c| std::ptr::eq(c, t))?]].concat()))) {
                    out.push(turned(sh));
                }
                return;
            }
            if n.child("draw:image").is_some() && n.child("draw:text-box").is_none() {
                // The first picture that can be drawn; the others stand in for it.
                if let Some(pic) = n.kids("draw:image").filter_map(|i| i.attr("xlink:href")).find_map(|href| self.picture(href)) {
                    let mirror = g("style:mirror").unwrap_or("");
                    let mut sh = place(SShape {
                        image: Some(pic),
                        crop: self.crop_of(n),
                        flip_h: mirror.split_whitespace().any(|m| m.starts_with("horizontal")),
                        flip_v: mirror.contains("vertical"),
                        opacity: g("draw:image-opacity").and_then(style::odf_share).unwrap_or(1.0),
                        recolor: style::odf_recolor(&props),
                        line: stroke,
                        line_w: look.line.as_ref().map_or(0.0, |l| l.width_pt),
                        ..Default::default()
                    });
                    if look.fill.is_some() || look.shadow.is_some() || stroke.is_some() {
                        sh.fill = look.fill.as_ref().and_then(fill_color);
                        sh.look = Some(look);
                    }
                    out.push(sh);
                    return;
                }
                // A picture (or a chart's replacement picture) that cannot be drawn: a grey box at its place. One that is
                // not in the file gets a line only, so that it hides nothing.
                let here = n.kids("draw:image").filter_map(|i| i.attr("xlink:href")).any(|h| entry(self.entries, h.strip_prefix("./").unwrap_or(h)).is_some());
                out.push(place(SShape { fill: here.then_some(super::super::pptx::PICTURE_GAP_FILL), line: Some(super::super::pptx::PICTURE_GAP_LINE), ..Default::default() }));
                return;
            }
        }
        let eg = n.child("draw:enhanced-geometry");
        let mut adj = Vec::new();
        let mut text_box = None;
        let geom_name = match (path_geom, n.name.as_str()) {
            (Some(g), _) => {
                line_flip = line_flip.map(|_| (false, false));
                g
            }
            (_, "draw:ellipse" | "draw:circle") => "ellipse".to_string(),
            (_, "draw:line" | "draw:measure") => "line".to_string(),
            (_, "draw:connector") => match n.attr("draw:type") {
                Some("curve") => "curvedConnector3".to_string(),
                Some("line" | "lines") => "straightConnector1".to_string(),
                _ => "bentConnector3".to_string(),
            },
            (_, "draw:rect") => match pt(n.attr("draw:corner-radius")).filter(|r| *r > 0.0 && p.w.min(p.h) > 0.0) {
                Some(r) => {
                    adj = vec![(r / p.w.min(p.h) * 100_000.0).clamp(0.0, 50_000.0)];
                    "roundRect".to_string()
                }
                None => "rect".to_string(),
            },
            (_, "draw:custom-shape") => {
                let t = eg.and_then(|e| e.attr("draw:type")).unwrap_or("");
                let own = t.strip_prefix("ooxml-").filter(|t| geom::is_known(t));
                if let (Some(t), Some(e)) = (own, eg) {
                    adj = e.attr("draw:modifiers").map_or(Vec::new(), |m| m.split(|c: char| c == ',' || c.is_whitespace()).filter_map(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()).take(20).collect());
                    t.to_string()
                } else if let Some(c) = eg.filter(|_| !matches!(t, "rectangle" | "ellipse")).and_then(|e| odf_geom::enhanced(e, p.w, p.h)) {
                    text_box = c.text;
                    c.geom
                } else {
                    geom::from_odf(t)
                }
            }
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
        let usual_size = match cls {
            Some("title") => 44.0,
            Some("subtitle") => 32.0,
            Some("outline") => 28.0,
            _ => 18.0,
        };
        let from = TextFrom { base: chain.clone(), text_style: n.attr("draw:text-style-name"), class: cls, usual: usual_size };
        let mut lines = if empty_place && !self.exact { Vec::new() } else { self.text_lines(text_root, &text_path, &from) };
        // An empty place holds the words that a program shows there, or none.
        let mut prompt = None;
        if empty_place && self.exact {
            prompt = Some(lines.iter().map(|l| l.words()).collect::<Vec<_>>().join("\n").trim().to_string()).filter(|t| !t.is_empty());
            lines.truncate(1);
            for l in &mut lines {
                l.text.clear();
                l.prefix.clear();
                l.runs.clear();
                l.bullet = false;
            }
        }
        let waits = self.exact && path.is_some() && image.is_none() && lines.iter().all(|l| l.words().trim().is_empty());
        let empty = cls.filter(|_| waits).map(|c| match c {
            "title" => "title",
            "subtitle" => "subTitle",
            "graphic" => "pic",
            "table" => "tbl",
            "chart" => "chart",
            "object" => "obj",
            "date-time" => "dt",
            "footer" => "ftr",
            "page-number" => "sldNum",
            _ => "body",
        });
        // Text along a path is letters with the fill of the shape, as large as the shape.
        let art = eg.is_some_and(|e| e.attr("draw:text-path") == Some("true"));
        if art && !lines.is_empty() {
            let ink = look.fill.as_ref().and_then(fill_color);
            let high = p.h / lines.len() as f32 / 1.2;
            for l in &mut lines {
                let wide = l.words().chars().count().max(1) as f32 * 0.55;
                l.size_pt = high.min(p.w / wide).clamp(1.0, 4000.0);
                l.color = ink.or(l.color);
                l.align = 1;
                l.runs.clear();
            }
            look = ShapeStyle::default();
            image = None;
        }
        let fill = look.fill.as_ref().and_then(fill_color);
        let stroke = stroke.filter(|_| !art);
        if lines.is_empty() && fill.is_none() && stroke.is_none() && image.is_none() && !(self.exact && path.is_some()) {
            return;
        }
        let pad = |k: &str, usual: f32| pt(g(&format!("fo:padding-{k}")).or_else(|| g("fo:padding"))).unwrap_or(usual).clamp(0.0, 1000.0);
        let mode = g("style:writing-mode").or_else(|| text::first(&chain, "style:paragraph-properties", "style:writing-mode")).unwrap_or("");
        let turn = eg.and_then(|e| e.attr("draw:text-rotate-angle")).and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0);
        let columns = chain.iter().find_map(|s| s.child("style:graphic-properties")?.child("style:columns"));
        let mut sh = SShape {
            place: empty.map(str::to_string),
            prompt,
            lines,
            fill,
            image,
            tile,
            opacity,
            geom: geom_name,
            adj,
            text_box: text_box.filter(|_| !art),
            anchor: match g("draw:textarea-vertical-align") {
                Some("middle") => 1,
                Some("bottom") => 2,
                _ => i32::from(art),
            },
            insets: if art { vec![0.0; 4] } else { vec![pad("left", 7.09), pad("top", 3.54), pad("right", 7.09), pad("bottom", 3.54)] },
            text_fit: if g("draw:fit-to-size") == Some("shrink-to-fit") || g("style:shrink-to-fit") == Some("true") {
                1
            } else if g("draw:auto-grow-height") == Some("true") {
                2
            } else {
                0
            },
            wrap: if n.name == "draw:custom-shape" { g("fo:wrap-option") != Some("no-wrap") && !art } else { g("draw:auto-grow-width") != Some("true") },
            block_center: g("draw:textarea-horizontal-align") == Some("center"),
            text_turn: if mode.starts_with("tb") { 90.0 } else if mode == "bt-lr" { 270.0 } else { 0.0 } + (-turn).rem_euclid(360.0),
            columns: columns
                .and_then(|c| Some((c.attr("fo:column-count")?.parse::<i32>().ok()?.clamp(1, 16), pt(c.attr("fo:column-gap")).unwrap_or(0.0).clamp(0.0, 1000.0))))
                .filter(|c| c.0 > 1)
                .unwrap_or((0, 0.0)),
            line: stroke,
            line_w: look.line.as_ref().map_or(0.0, |l| l.width_pt),
            head: look.line.as_ref().map_or(0, |l| i32::from(l.head)),
            tail: look.line.as_ref().map_or(0, |l| i32::from(l.tail)),
            ..Default::default()
        };
        let mirrored = |a: &str| eg.and_then(|e| e.attr(a)) == Some("true");
        sh.flip_h = line_flip.map_or_else(|| mirrored("draw:mirror-horizontal"), |f| f.0);
        sh.flip_v = line_flip.map_or_else(|| mirrored("draw:mirror-vertical"), |f| f.1);
        sh.connector = connector_of(n);
        sh.look = (look != ShapeStyle::default()).then_some(look);
        out.push(place(sh));
    }

    /// The picture that fills a shape, and how it repeats.
    /// The lines that fill an area of `w` × `h` points, as a picture of it.
    fn hatched(&self, props: &[(String, String)], w: f32, h: f32) -> Option<Picture> {
        let g = |k: &str| props.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let hatch = self.hatches.get(g("draw:fill-hatch-name").filter(|_| g("draw:fill") == Some("hatch"))?)?;
        let under = g("draw:fill-color").filter(|_| g("draw:fill-hatch-solid") == Some("true"));
        Picture::of(hatch_picture(hatch, under, w, h)?.into_bytes()).filter(|p| p.width > 0)
    }

    fn pattern(&self, name: &str, props: &[(String, String)], area: (f32, f32)) -> Option<(Picture, Option<STile>)> {
        self.pattern_at(self.fill_images.get(name)?.attr("xlink:href")?, props, area)
    }

    fn pattern_at(&self, href: &str, props: &[(String, String)], area: (f32, f32)) -> Option<(Picture, Option<STile>)> {
        let g = |k: &str| props.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let pic = self.picture(href)?;
        if g("style:repeat") == Some("stretch") {
            return Some((pic, None));
        }
        let own = entry(self.entries, href.strip_prefix("./").unwrap_or(href)).and_then(crate::office_logic::picture_points).unwrap_or((pic.width as f32 * 0.75, pic.height as f32 * 0.75));
        // A share counts from the area that is filled.
        let size = |k: &str, own: f32, whole: f32| match g(k) {
            Some(v) if v.ends_with('%') => style::odf_share(v).filter(|v| *v > 0.0).map(|v| v * whole),
            v => pt(v).filter(|v| *v > 0.0),
        }
        .unwrap_or(own);
        let (w, h) = (size("draw:fill-image-width", own.0, area.0), size("draw:fill-image-height", own.1, area.1));
        let at = g("draw:fill-image-ref-point").unwrap_or("center");
        let align = (
            if at.contains("left") { 0 } else if at.contains("right") { 2 } else { 1 },
            if at.contains("top") { 0 } else if at.contains("bottom") { 2 } else { 1 },
        );
        let off = |k: &str, side: f32| g(k).and_then(style::odf_share).unwrap_or(0.0) * side;
        let tile = STile { w, h, dx: off("draw:fill-image-ref-point-x", w), dy: off("draw:fill-image-ref-point-y", h), align, flip: (false, false) };
        Some((pic, Some(tile)))
    }

    /// How a picture frame is cropped: fo:clip rect(top right bottom left) in its graphic style.
    pub(super) fn crop_of(&self, n: &Node) -> Option<SCrop> {
        let (g_name, g_family) = graphic_style_of(n);
        let clip = self.prop(g_name, Some(g_family), "style:graphic-properties", "fo:clip")?;
        crop_from_clip(&clip, own_size(self.entries, n))
    }

    /// An embedded chart object: its kind from chart:class, values from the chart's own data table.
    pub(super) fn chart(&self, dir: &str, size: (f32, f32)) -> Option<(SChart, SShape)> {
        let root = parse_xml(entry(self.entries, &format!("{dir}/content.xml"))?).ok()?;
        let styles = entry(self.entries, &format!("{dir}/styles.xml")).and_then(|b| parse_xml(b).ok());
        let part = |href: &str| format!("{dir}/{}", href.strip_prefix("./").unwrap_or(href));
        let means = crate::odf_plot::means_of(&styles.iter().collect::<Vec<_>>(), &|href| crate::picture_mean::of(entry(self.entries, &part(href))?));
        let mut look = crate::odf_plot::read(&root, &means);
        // The picture or the gradient behind the chart is one of the object's own.
        let back = || {
            let name = root.all("chart:chart").first()?.attr("chart:style-name")?.to_string();
            let style = root.all("style:style").into_iter().find(|s| s.attr("style:name") == Some(&name))?;
            let props = merged(&[style]);
            let get = |k: &str| props.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
            let named = |tag: &str, a: &str| styles.as_ref()?.all(tag).into_iter().find(|f| f.attr("draw:name") == get(a));
            match get("draw:fill")? {
                "bitmap" => {
                    let (image, tile) = self.pattern_at(&part(named("draw:fill-image", "draw:fill-image-name")?.attr("xlink:href")?), &props, size)?;
                    Some(SShape { image: Some(image), tile, ..Default::default() })
                }
                "gradient" => {
                    let f = style::gradient_from_odf(mixed_xml(named("draw:gradient", "draw:fill-gradient-name")?).as_bytes())?;
                    let f = style::with_opacity(f, named("draw:opacity", "draw:opacity-name"), get("draw:opacity").and_then(style::odf_share));
                    Some(SShape { fill: fill_color(&f), look: Some(ShapeStyle { fill: Some(f), ..Default::default() }), ..Default::default() })
                }
                _ => None,
            }
        };
        let back = back();
        if let (Some(l), true) = (&mut look, back.is_some()) {
            l.back = crate::plot::Ink::None;
        }
        let look = look.map(std::sync::Arc::new);
        let plain = chart_of_doc(&root, |name| self.style(name, Some("chart")).cloned());
        // A kind that only the look knows (a scatter chart, a radar) has no plain values.
        let mut chart = plain.or_else(|| look.as_ref().map(|_| SChart::default()))?;
        chart.look = look;
        Some((chart, back.unwrap_or_default()))
    }
}

/// What the fields of a page show.
#[derive(Default)]
pub(super) struct PageInfo {
    /// The number of the slide from 1; 0 when no slide is read.
    pub(super) no: usize,
    pub(super) count: usize,
    pub(super) name: String,
    pub(super) header: String,
    pub(super) footer: String,
    pub(super) date: String,
}

/// A `draw:hatch` over an area of `w` × `h` points as an SVG picture.
fn hatch_picture(hatch: &Node, under: Option<&str>, w: f32, h: f32) -> Option<String> {
    use std::fmt::Write;
    let color = hatch.attr("draw:color").filter(|c| rgb(c).is_some()).unwrap_or("#000000");
    if !(w > 0.5 && h > 0.5 && w * h < 4e7) {
        return None;
    }
    let far = pt(hatch.attr("draw:distance")).filter(|d| *d > 0.0).unwrap_or(3.0);
    let far = far.max((w + h) / 2000.0).max(0.75);
    let turn = hatch.attr("draw:rotation").and_then(|v| v.strip_suffix("deg").map_or_else(|| v.parse::<f32>().ok().map(|v| v / 10.0), |v| v.trim().parse().ok())).filter(|v| v.is_finite()).unwrap_or(0.0);
    let more: &[f32] = match hatch.attr("draw:style") {
        Some("double") => &[0.0, 90.0],
        Some("triple") => &[0.0, 45.0, 90.0],
        _ => &[0.0],
    };
    let mut d = String::new();
    let half = w.hypot(h) / 2.0;
    for t in more {
        let (s, c) = (-(turn + t)).to_radians().sin_cos();
        let n = (half / far) as i32;
        for k in -n..=n {
            let off = k as f32 * far;
            let (x, y) = (w / 2.0 - off * s, h / 2.0 + off * c);
            let _ = write!(d, "M{:.2} {:.2}L{:.2} {:.2}", x - half * c, y - half * s, x + half * c, y + half * s);
        }
    }
    let under = under.filter(|c| rgb(c).is_some()).map_or(String::new(), |c| format!("<rect width=\"{w}\" height=\"{h}\" fill=\"{c}\"/>"));
    Some(format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}pt\" height=\"{h}pt\" viewBox=\"0 0 {w} {h}\">{under}<path d=\"{d}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"0.5\"/></svg>"))
}

/// The elements that are drawn as one shape.
pub(super) fn is_drawn(name: &str) -> bool {
    matches!(
        name,
        "draw:frame" | "draw:custom-shape" | "draw:rect" | "draw:ellipse" | "draw:circle" | "draw:line" | "draw:connector" | "draw:measure" | "draw:path" | "draw:polygon" | "draw:polyline" | "draw:regular-polygon" | "draw:caption"
    )
}

/// Every graphic property of a chain of styles; the nearest wins.
pub(super) fn merged(chain: &[&Node]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for g in chain.iter().filter_map(|s| s.child("style:graphic-properties")) {
        for (k, v) in &g.attrs {
            if !out.iter().any(|(n, _)| n == k) {
                out.push((k.clone(), v.clone()));
            }
        }
    }
    out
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

pub(super) fn crop_from_clip(clip: &str, whole: (f32, f32)) -> Option<SCrop> {
    let [top, right, bottom, left] = odf_geom::clip_shares(clip, whole)?;
    let crop = SCrop { left, top, right, bottom };
    super::super::model::clean_crop((!crop.is_empty()).then_some(crop))
}

/// The own size of the first picture of a frame that the file holds, in points; else that of the frame.
pub(super) fn own_size(entries: &Entries, n: &Node) -> (f32, f32) {
    n.kids("draw:image")
        .filter_map(|i| i.attr("xlink:href"))
        .find_map(|h| crate::office_logic::picture_points(entry(entries, h.strip_prefix("./").unwrap_or(h))?))
        .unwrap_or_else(|| (pt(n.attr("svg:width")).unwrap_or(1.0), pt(n.attr("svg:height")).unwrap_or(1.0)))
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
    let ids = anim_ids(page);
    fx::timing_from_odf_text(xml.as_bytes(), |id| ids.get(id).copied())
}

/// The node of an object that its paragraphs stand in.
pub(super) fn text_node(n: &Node) -> &Node {
    n.child("draw:text-box").unwrap_or(n)
}

/// What an animation of the page can name: its objects, and the paragraphs of their text.
pub(super) fn anim_ids(page: &Node) -> HashMap<String, (u32, Option<u16>)> {
    let mut ids = HashMap::new();
    let id_of = |n: &Node| n.attr("xml:id").or_else(|| n.attr("draw:id")).or_else(|| n.attr("text:id")).map(str::to_string);
    for (k, n) in page.children.iter().enumerate().filter(|(_, n)| n.name.starts_with("draw:")) {
        ids.extend(id_of(n).map(|id| (id, (k as u32, None))));
        for (i, p) in paragraphs(text_node(n), &None).iter().enumerate().take(usize::from(u16::MAX)) {
            ids.extend(id_of(&p.node).map(|id| (id, (k as u32, Some(i as u16)))));
        }
    }
    ids
}

pub(super) struct Para {
    pub(super) node: Node,
    pub(super) path: Option<Vec<usize>>,
    pub(super) level: i32,
    pub(super) in_list: bool,
    pub(super) style: Option<String>,
    /// The number that the list item starts with.
    pub(super) start: Option<i32>,
}

/// Paragraphs in document order with their list nesting level and list style.
pub(super) fn paragraphs(root: &Node, path: &Option<Vec<usize>>) -> Vec<Para> {
    fn walk(n: &Node, path: &Option<Vec<usize>>, level: i32, in_list: bool, style: &Option<String>, mut start: Option<i32>, out: &mut Vec<Para>) {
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
                    start: start.take(),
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
                            "text:list-item" => walk(item, &ip, if in_list { level + 1 } else { 0 }, true, &st, item.attr("text:start-value").and_then(|v| v.parse().ok()), out),
                            // a list's unnumbered heading line
                            "text:list-header" => walk(item, &ip, if in_list { level + 1 } else { 0 }, false, &st, None, out),
                            _ => {}
                        }
                    }
                }
                "text:list-item" | "text:section" => walk(c, &p, level, in_list, style, None, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(root, path, 0, false, &None, None, &mut out);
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

/// The names of the slides of a document.
pub(super) fn names_of(root: &Node) -> Vec<Option<String>> {
    root.all("draw:page").iter().map(|p| p.attr("draw:name").filter(|n| !n.is_empty()).map(str::to_string)).collect()
}

/// An address of the file as a link (see [`crate::slides::click`]): "#Name" goes to the slide with that name.
fn inside(href: &str, names: &[Option<String>]) -> Option<String> {
    use crate::slides::click::Jump;
    let href = href.trim();
    let Some(name) = href.strip_prefix('#') else { return (!href.is_empty()).then(|| href.to_string()) };
    let at = names.iter().position(|n| n.as_deref() == Some(name)).or_else(|| {
        // A slide without a name has the one that LibreOffice gives: "page3", "Slide 3".
        let digits = name.len() - name.bytes().rev().take_while(u8::is_ascii_digit).count();
        let n: usize = name[digits..].parse().ok()?;
        let free = names.get(n.checked_sub(1)?)?.is_none();
        (free && matches!(name[..digits].trim(), "page" | "Page" | "Slide" | "slide")).then(|| n - 1)
    });
    at.map(|i| Jump::Slide(i).link())
}

/// The listeners of an object, in their holder or (in files of older versions of this program) without it.
fn listeners(n: &Node) -> impl Iterator<Item = &Node> {
    n.kids("office:event-listeners").flat_map(|l| l.kids("presentation:event-listener")).chain(n.kids("presentation:event-listener"))
}

/// Whether the listener is a click that goes somewhere.
pub(super) fn is_click(l: &Node) -> bool {
    matches!(l.attr("script:event-name"), None | Some("dom:click" | "on-click"))
        && match l.attr("presentation:action") {
            None | Some("show") => l.attr("xlink:href").is_some_and(|h| !h.trim().is_empty()),
            Some(a) => crate::slides::click::Jump::of_odp(a).is_some(),
        }
}

/// Where a click on the object goes.
pub(super) fn click_of(n: &Node, names: &[Option<String>]) -> Option<String> {
    if n.name == "draw:a" {
        return inside(n.attr("xlink:href")?, names);
    }
    let l = listeners(n).find(|l| is_click(l))?;
    match l.attr("presentation:action").and_then(crate::slides::click::Jump::of_odp) {
        Some(j) => Some(j.link()),
        None => inside(l.attr("xlink:href")?, names),
    }
}
