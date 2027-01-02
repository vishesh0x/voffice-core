//! Formatting of paragraphs and runs as a .docx file holds it (`DocxLooks`): styles, run properties, page setup.
use super::*;
use crate::doc::{CharStyle, Columns};
use std::sync::Arc;

// ------------------------------------------------------------------ looks (DocxLooks)

pub(super) struct DocxLooks {
    pub(super) major: String,
    pub(super) minor: String,
    /// The fonts of the theme for Chinese, Japanese and Korean letters: of headings and of text.
    asian: [Option<String>; 2],
    pub(super) para_styles: Vec<(String, Node)>,
    pub(super) char_styles: Vec<(String, Node)>,
    table_styles: Vec<(String, Node)>,
    pub(super) lists: Lists,
    pub(super) default_id: Option<String>,
    pub(super) base: Look,
    pub(super) page: PageSetup,
    /// The space that Word gives a paragraph itself, in points.
    pub(super) auto_space: f32,
    /// What the document says for all text.
    all_text: RunFmt,
    kept: std::cell::RefCell<HashMap<String, Option<Arc<CharStyle>>>>,
}

impl DocxLooks {
    pub(super) fn new(z: &HashMap<String, Vec<u8>>, document: &Node) -> DocxLooks {
        let styles = z.get("word/styles.xml").and_then(|b| parse_part(b).ok());
        let theme = z.get("word/theme/theme1.xml").and_then(|b| parse_part(b).ok());
        let theme_font = |tag: &str, dflt: &str| -> String {
            theme
                .as_ref()
                .and_then(|t| t.all(tag).into_iter().next())
                .and_then(|n| n.child("a:latin"))
                .and_then(|n| n.attr("typeface"))
                .filter(|s| !trim(s).is_empty())
                .unwrap_or(dflt)
                .to_string()
        };
        let major = theme_font("a:majorFont", "Calibri Light");
        let minor = theme_font("a:minorFont", "Calibri");
        // The fonts for Chinese, Japanese and Korean letters: one font, or the one for the language of the document.
        let lang = z.get("word/settings.xml").and_then(|b| parse_part(b).ok()).and_then(|s| s.child("w:themeFontLang").and_then(|l| l.attr("w:eastAsia")).map(str::to_lowercase)).unwrap_or_default();
        let script = match lang.split('-').next() {
            Some("ja") => "Jpan",
            Some("ko") => "Hang",
            Some("zh") if ["tw", "hk", "mo", "hant"].iter().any(|c| lang.contains(c)) => "Hant",
            Some("zh") => "Hans",
            _ => "",
        };
        let asian = ["a:majorFont", "a:minorFont"].map(|tag| {
            let n = theme.as_ref().and_then(|t| t.all(tag).into_iter().next());
            let own = n.and_then(|n| n.child("a:ea")).and_then(|e| e.attr("typeface")).filter(|f| !trim(f).is_empty());
            own.or_else(|| n.and_then(|n| n.kids("a:font").find(|f| f.attr("script") == Some(script))).and_then(|f| f.attr("typeface"))).map(str::to_string)
        });
        let mut para_styles: Vec<(String, Node)> = Vec::new();
        let mut char_styles: Vec<(String, Node)> = Vec::new();
        let mut table_styles: Vec<(String, Node)> = Vec::new();
        if let Some(s) = &styles {
            for st in s.kids("w:style") {
                let id = st.attr("w:styleId").unwrap_or("").to_string();
                let list = match st.attr("w:type") {
                    Some("paragraph") => &mut para_styles,
                    Some("character") => &mut char_styles,
                    Some("table") => &mut table_styles,
                    _ => continue,
                };
                if let Some(e) = list.iter_mut().find(|(k, _)| *k == id) {
                    e.1 = st.clone();
                } else {
                    list.push((id, st.clone()));
                }
            }
        }
        let default_id = para_styles
            .iter()
            .find(|(_, n)| matches!(n.attr("w:default"), Some("1") | Some("true")))
            .map(|(id, _)| id.clone())
            .or_else(|| para_styles.iter().find(|(id, _)| id == "Normal").map(|(id, _)| id.clone()));
        // That of web pages, which older files do not want.
        let old = z.get("word/settings.xml").and_then(|b| parse_part(b).ok()).is_some_and(|s| on(s.child("w:compat").and_then(|c| c.child("w:doNotUseHTMLParagraphAutoSpacing"))));
        let auto_space = if old { 5.0 } else { 14.0 };
        let mut looks = DocxLooks { major, minor, asian, para_styles, char_styles, table_styles, lists: Lists::default(), default_id, base: Look::default(), page: PageSetup::default(), auto_space, all_text: RunFmt::default(), kept: Default::default() };
        let numbering = z.get("word/numbering.xml").and_then(|b| parse_part(b).ok());
        looks.lists = Lists::new(numbering.as_ref(), &looks);
        // Document defaults over Word's built-in defaults (10 pt minor font, no spacing).
        let mut base = Look { font: looks.minor.clone(), size_pt: 10.0, after: 0.0, line: 1.0, widow: true, geo: crate::doc::geo::Geo { kern: Some(false), complex: Some(crate::doc::geo::Complex { size: 10.0, ..Default::default() }), ..Default::default() }.packed(), ..Look::default() };
        if let Some(d) = styles.as_ref().and_then(|s| s.child("w:docDefaults")) {
            let all = d.child("w:rPrDefault").and_then(|n| n.child("w:rPr"));
            base = looks.apply_run(base, all);
            if let Some(r) = all {
                let mut fmt = RunFmt::default();
                looks.add_fmt(&mut fmt, r);
                looks.all_text = fmt;
            }
            base = looks.apply_para(base, d.child("w:pPrDefault").and_then(|n| n.child("w:pPr")));
        }
        looks.base = base;
        looks.page = page_of(document);
        looks
    }

    pub(super) fn para_style(&self, id: &str) -> Option<&Node> {
        self.para_styles.iter().find(|(k, _)| k == id).map(|(_, n)| n)
    }

    pub(super) fn table_style(&self, id: &str) -> Option<&Node> {
        self.table_styles.iter().find(|(k, _)| k == id).map(|(_, n)| n)
    }

    /// The style of a table that names none.
    pub(super) fn default_table(&self) -> Option<&Node> {
        self.table_styles.iter().find(|(_, n)| matches!(n.attr("w:default"), Some("1") | Some("true"))).map(|(_, n)| n)
    }

    /// A paragraph style and the styles it is based on, itself first.
    pub(super) fn style_chain(&self, id: &str) -> Vec<&Node> {
        let mut out: Vec<&Node> = Vec::new();
        let mut cur = self.para_style(id);
        while let (Some(s), true) = (cur, out.len() < 20) {
            out.push(s);
            cur = s.child("w:basedOn").and_then(|n| n.attr("w:val")).and_then(|b| self.para_style(b));
        }
        out
    }

    /// The list (numId) and level that a paragraph style puts its paragraphs in.
    pub(super) fn style_number(&self, id: &str) -> Option<(String, i32)> {
        // A style can say only the level, in the list of the style that it is based on.
        let mut level = None;
        let chain = self.style_chain(id);
        for (k, s) in chain.iter().enumerate() {
            let Some(np) = s.child("w:pPr").and_then(|p| p.child("w:numPr")) else { continue };
            level = level.or_else(|| np.child("w:ilvl").and_then(|n| i32_of(n.attr("w:val"))));
            let Some(num) = np.child("w:numId").and_then(|n| n.attr("w:val")) else { continue };
            let of = |s: &&Node| self.lists.styled.get(&(num.to_string(), s.attr("w:styleId").unwrap_or("").to_lowercase())).copied();
            return Some((num.to_string(), level.or_else(|| chain[..=k].iter().find_map(of)).unwrap_or(0)));
        }
        None
    }

    pub(super) fn font(&self, r_fonts: Option<&Node>) -> Option<String> {
        let r = r_fonts?;
        if let Some(v) = r.attr("w:ascii") {
            return Some(v.to_string());
        }
        if let Some(v) = r.attr("w:hAnsi") {
            return Some(v.to_string());
        }
        let t = r.attr("w:asciiTheme").or_else(|| r.attr("w:hAnsiTheme"))?;
        Some(if t.starts_with("major") { self.major.clone() } else { self.minor.clone() })
    }

    /// The font for complex scripts. A font of the theme is mostly empty there: then the font of the other letters counts.
    fn complex_font(&self, r_fonts: Option<&Node>) -> Option<String> {
        let r = r_fonts?;
        r.attr("w:cs").map(str::to_string).filter(|f| !f.is_empty() && r.attr("w:cstheme").is_none())
    }

    /// The font for Chinese, Japanese and Korean letters. Some(""): that of the other letters.
    fn asian_font(&self, r_fonts: Option<&Node>) -> Option<String> {
        let r = r_fonts?;
        match r.attr("w:eastAsiaTheme") {
            Some(t) => Some(self.asian[usize::from(!t.starts_with("major"))].clone().unwrap_or_default()),
            None => r.attr("w:eastAsia").map(str::to_string),
        }
    }

    /// 0: the automatic colour.
    pub(super) fn color(&self, n: Option<&Node>) -> Option<i32> {
        let v = n?.attr("w:val")?;
        if v == "auto" {
            Some(0)
        } else if v.len() == 6 {
            i64::from_str_radix(v, 16).ok().map(|x| (0xFF00_0000i64 | x) as i32)
        } else {
            None
        }
    }

    pub(super) fn apply_run(&self, mut l: Look, r: Option<&Node>) -> Look {
        let Some(r) = r else { return l };
        if let Some(f) = self.font(r.child("w:rFonts")) {
            l.font = f;
        }
        if let Some(v) = f32_of(r.child("w:sz").and_then(|n| n.attr("w:val"))) {
            l.size_pt = v / 2.0;
        }
        if let Some(c) = r.child("w:color") {
            l.color = self.color(Some(c)).unwrap_or(0);
        }
        if let Some(b) = on_opt(r.child("w:b")) {
            l.bold = b;
        }
        if let Some(i) = on_opt(r.child("w:i")) {
            l.italic = i;
        }
        let (font, size) = (self.complex_font(r.child("w:rFonts")), f32_of(r.child("w:szCs").and_then(|n| n.attr("w:val"))));
        let (bold, italic) = (on_opt(r.child("w:bCs")), on_opt(r.child("w:iCs")));
        if font.is_some() || size.is_some() || bold.is_some() || italic.is_some() {
            let mut geo = l.geo.as_deref().cloned().unwrap_or_default();
            let c = geo.complex.get_or_insert_with(|| crate::doc::geo::Complex { size: 10.0, ..Default::default() });
            c.font = font.unwrap_or(std::mem::take(&mut c.font));
            c.size = size.map_or(c.size, |v| (v / 2.0).clamp(0.5, 1638.0));
            c.bold = bold.unwrap_or(c.bold);
            c.italic = italic.unwrap_or(c.italic);
            l.geo = geo.packed();
        }
        if let Some(k) = f32_of(r.child("w:kern").and_then(|n| n.attr("w:val"))) {
            let mut geo = l.geo.as_deref().cloned().unwrap_or_default();
            geo.kern = Some(k > 0.0 && l.size_pt * 2.0 >= k);
            l.geo = geo.packed();
        }
        l
    }

    pub(super) fn apply_para(&self, mut l: Look, p: Option<&Node>) -> Look {
        let Some(p) = p else { return l };
        let p = &*measured(p, l.size_pt);
        // The space of a style below that Word finds itself hides the one that the file names.
        if let Some(g) = l.geo.as_ref().filter(|g| g.auto.contains(&Some(true))) {
            if g.auto[0] == Some(true) {
                l.before = g.plain[0];
            }
            if g.auto[1] == Some(true) {
                l.after = g.plain[1];
            }
        }
        if let Some(sp) = p.child("w:spacing") {
            if let Some(v) = f32_of(sp.attr("w:before")) {
                l.before = v / 20.0;
            }
            if let Some(v) = f32_of(sp.attr("w:after")) {
                l.after = v / 20.0;
            }
            if let Some(line) = f32_of(sp.attr("w:line")) {
                l.line = match sp.attr("w:lineRule") {
                    Some("exact") | Some("atLeast") => ((line / 20.0) / (l.size_pt * 1.17)).clamp(0.8, 3.0),
                    _ => (line / 240.0).clamp(0.8, 3.0),
                };
            }
        }
        let mut geo = l.geo.as_deref().cloned().unwrap_or_default();
        add_geo(&mut geo, p);
        // A style says that in `contextual`.
        geo.tight = None;
        for (k, v) in [&mut l.before, &mut l.after].into_iter().enumerate() {
            geo.plain[k] = if geo.auto[k] == Some(true) { std::mem::replace(v, self.auto_space) } else { 0.0 };
        }
        l.geo = geo.packed();
        if let Some(v) = p.child("w:jc").and_then(|n| n.attr("w:val")) {
            l.align = jc(v);
        }
        if let Some(b) = p.child("w:pBdr").and_then(|n| n.child("w:bottom")) {
            if !matches!(b.attr("w:val"), Some("nil") | Some("none")) {
                l.rule_below = b.attr("w:color").filter(|c| c.len() == 6).map(hex_color).filter(|&c| c != 0).unwrap_or(0xFF00_0000u32 as i32);
            }
        }
        if p.child("w:contextualSpacing").is_some() {
            l.contextual = on_opt(p.child("w:contextualSpacing")) == Some(true);
        }
        if let Some(v) = on_opt(p.child("w:keepNext")) {
            l.keep_next = v;
        }
        if let Some(v) = on_opt(p.child("w:keepLines")) {
            l.keep_lines = v;
        }
        if let Some(v) = on_opt(p.child("w:widowControl")) {
            l.widow = v;
        }
        if let Some(v) = on_opt(p.child("w:suppressLineNumbers")) {
            l.no_line_numbers = v;
        }
        l
    }

    /// The look of a paragraph style, following basedOn to the root.
    pub(super) fn look(&self, id: Option<&str>) -> Look {
        let key = match id.or(self.default_id.as_deref()) {
            Some(k) => k.to_string(),
            None => return self.base.clone(),
        };
        let mut chain: Vec<&Node> = Vec::new();
        let mut cur = self.para_style(&key);
        let mut guard = 0;
        while let Some(st) = cur {
            if guard >= 20 {
                break;
            }
            guard += 1;
            chain.insert(0, st);
            cur = st.child("w:basedOn").and_then(|n| n.attr("w:val")).and_then(|b| self.para_style(b));
        }
        if chain.is_empty() && Some(key.as_str()) != self.default_id.as_deref() {
            return self.look(self.default_id.as_deref());
        }
        let mut l = self.base.clone();
        for st in chain {
            // Run properties first: an exact line height is turned into a multiple of the style's own font size.
            l = self.apply_run(l, st.child("w:rPr"));
            l = self.apply_para(l, st.child("w:pPr"));
        }
        if let Some(shape) = self.style_number(&key).and_then(|(n, _)| self.lists.shapes.get(&n)) {
            let mut geo = l.geo.as_deref().cloned().unwrap_or_default();
            geo.list = Some(shape.clone());
            l.geo = geo.packed();
        }
        l
    }

    /// A character style and the styles it is based on, itself last.
    fn char_chain(&self, id: Option<&str>) -> Vec<(&str, &Node)> {
        let mut chain: Vec<(&str, &Node)> = Vec::new();
        let mut cur = id;
        while let (Some(id), true) = (cur, chain.len() < 10) {
            let Some((id, st)) = self.char_styles.iter().find(|(k, _)| k == id) else { break };
            chain.insert(0, (id, st));
            cur = st.child("w:basedOn").and_then(|n| n.attr("w:val"));
        }
        chain
    }

    /// The format of text from a character style chain and direct w:rPr.
    pub(super) fn char_look(&self, style_id: Option<&str>, direct: Option<&Node>) -> RunFmt {
        let mut fmt = RunFmt::default();
        for r in self.char_chain(style_id).iter().map(|(_, st)| st.child("w:rPr")).chain(std::iter::once(direct)).flatten() {
            self.add_fmt(&mut fmt, r);
        }
        fmt
    }

    pub(super) fn add_fmt(&self, fmt: &mut RunFmt, r: &Node) {
        fn set<T>(to: &mut Option<T>, v: Option<T>) {
            if v.is_some() {
                *to = v;
            }
        }
        let val = |tag: &str| r.child(tag).and_then(|n| n.attr("w:val"));
        set(&mut fmt.bold, on_opt(r.child("w:b")));
        set(&mut fmt.italic, on_opt(r.child("w:i")));
        set(&mut fmt.size, f32_of(val("w:sz")).map(|v| v / 2.0));
        set(&mut fmt.color, self.color(r.child("w:color")));
        set(&mut fmt.complex.0, on_opt(r.child("w:bCs")));
        set(&mut fmt.complex.1, on_opt(r.child("w:iCs")));
        set(&mut fmt.complex.2, f32_of(val("w:szCs")).map(|v| (v / 2.0).clamp(0.5, 1638.0)));
        set(&mut fmt.complex.3, self.complex_font(r.child("w:rFonts")));
        set(&mut fmt.asian, self.asian_font(r.child("w:rFonts")));
        set(&mut fmt.is_complex, on_opt(r.child("w:cs")).or(on_opt(r.child("w:rtl"))));
        set(&mut fmt.font, self.font(r.child("w:rFonts")));
        // Word hides text with w:vanish. (w:webHidden hides it on web pages only.)
        set(&mut fmt.hidden, on_opt(r.child("w:vanish")).or_else(|| on_opt(r.child("w:specVanish"))));
        set(&mut fmt.strike, on_opt(r.child("w:strike")));
        set(&mut fmt.dstrike, on_opt(r.child("w:dstrike")));
        set(&mut fmt.caps, on_opt(r.child("w:caps")));
        set(&mut fmt.small_caps, on_opt(r.child("w:smallCaps")));
        set(&mut fmt.spacing, f32_of(val("w:spacing")).map(|v| v / 20.0));
        if let Some(u) = r.child("w:u").filter(|u| u.attr("w:val").is_some()) {
            let kind = match u.attr("w:val") {
                Some("double") => 1,
                Some("dotted" | "dottedHeavy") => 2,
                Some("wave" | "wavyHeavy" | "wavyDouble") => 3,
                Some("dash" | "dashedHeavy" | "dashLong") => 4,
                _ => 0,
            };
            fmt.under = Some(if on(Some(u)) { Some(kind) } else { None });
        }
        set(&mut fmt.va, val("w:vertAlign").map(|v| match v { "superscript" => 1, "subscript" => 2, _ => 0 }));
        if r.child("w:highlight").is_some() || r.child("w:shd").is_some() {
            fmt.hl = Some(highlight_of(Some(r)));
        }
    }

    /// The format of a paragraph style that its text takes and the look of the paragraph does not hold: capitals, lines, hidden
    /// text. The first value: what the document says for all text.
    pub(super) fn para_fmt(&self, id: Option<&str>) -> (RunFmt, RunFmt) {
        let mut fmt = RunFmt::default();
        let chain = id.or(self.default_id.as_deref()).map(|id| self.style_chain(id)).unwrap_or_default();
        for r in chain.iter().rev().filter_map(|st| st.child("w:rPr")) {
            self.add_fmt(&mut fmt, r);
        }
        (self.all_text.clone(), fmt)
    }

    /// The character style with what a save needs of it.
    pub(super) fn kept_style(&self, id: Option<&str>) -> Option<Arc<CharStyle>> {
        let id = id?;
        if let Some(s) = self.kept.borrow().get(id) {
            return s.clone();
        }
        let chain = self.char_chain(Some(id));
        let made = chain.last().map(|(id, _)| {
            let xml = chain
                .iter()
                .map(|(id, st)| {
                    let mut n = (*st).clone();
                    // Its paragraph style can have another name in the new file.
                    n.children.retain(|c| c.name.starts_with("w:") && c.name != "w:link" && c.name != "w:rsid");
                    if let Some(p) = n.children.iter_mut().find(|c| c.name == "w:rPr") {
                        p.children.retain(|c| c.name.starts_with("w:"));
                    }
                    let mut xml = String::new();
                    n.to_xml(&mut xml);
                    (id.to_string(), xml)
                })
                .collect();
            Arc::new(CharStyle { id: id.to_string(), xml, fmt: self.char_look(Some(id), None).run(&RunFmt::default(), &RunFmt::default(), &self.base, None) })
        });
        self.kept.borrow_mut().insert(id.to_string(), made.clone());
        made
    }

    /// The file's style id for an app style, by the conventional ids and names Word and LibreOffice use.
    pub(super) fn id_for(&self, s: PStyle) -> Option<String> {
        let find = |names: &[&str]| -> Option<String> {
            self.para_styles
                .iter()
                .find(|(id, n)| {
                    let name = n.child("w:name").and_then(|x| x.attr("w:val")).unwrap_or("");
                    names.iter().any(|w| w.eq_ignore_ascii_case(id) || w.eq_ignore_ascii_case(name))
                })
                .map(|(id, _)| id.clone())
        };
        match s {
            PStyle::Body => self.default_id.clone(),
            PStyle::Title => find(&["Title"]),
            PStyle::H1 => find(&["Heading1", "heading 1"]),
            PStyle::H2 => find(&["Heading2", "heading 2"]),
            PStyle::H3 => find(&["Heading3", "heading 3"]),
            PStyle::Quote => find(&["Quote"]),
            PStyle::Subtitle => find(&["Subtitle"]),
            PStyle::H4 => find(&["Heading4", "heading 4"]),
            PStyle::H5 => find(&["Heading5", "heading 5"]),
            PStyle::H6 => find(&["Heading6", "heading 6"]),
            PStyle::Code => find(&["HTMLPreformatted", "HTML Preformatted", "SourceCode", "Source Code", "Code"]),
            PStyle::Bullet => find(&["ListBullet", "List Bullet", "ListParagraph", "List Paragraph"]),
            PStyle::Number => find(&["ListNumber", "List Number", "ListParagraph", "List Paragraph"]),
        }
    }

    /// A file style id as the model keeps it: custom styles under `VofficeCustom:<name>`, and an own style
    /// the writer prefixed with its standard id (`Heading1_P2`) back to the own id (`P2`).
    pub(super) fn remap_id(&self, id: &str) -> String {
        if let Some(rest) = id.strip_prefix("VofficeCustom_") {
            let name = self
                .para_style(id)
                .and_then(|n| n.child("w:name"))
                .and_then(|n| n.attr("w:val"))
                .filter(|s| !trim(s).is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| rest.replace('_', " "));
            return format!("{CUSTOM_PREFIX}{name}");
        }
        for std in ["Heading1", "Heading2", "Heading3", "Heading4", "Heading5", "Heading6", "Title", "Subtitle", "Quote", "HTMLPreformatted", "ListParagraph"] {
            if let Some(rest) = id.strip_prefix(std).and_then(|r| r.strip_prefix('_')) {
                if !rest.is_empty() {
                    return rest.to_string();
                }
            }
        }
        id.to_string()
    }

    /// The name of a paragraph style ("" without one).
    fn name_of(&self, id: &str) -> &str {
        self.para_style(id).and_then(|n| n.child("w:name")).and_then(|n| n.attr("w:val")).unwrap_or("").trim()
    }

    /// The kind that a paragraph has from its style: by the id, or by the name where the id is of another language.
    pub(super) fn kind(&self, id: &str) -> Option<PStyle> {
        kind_of(id, self.name_of(id))
    }

    pub(super) fn looks(&self) -> Looks {
        let defaults = Looks::default_looks();
        let mut by_id: Vec<(String, Look)> = Vec::new();
        let mut names: Vec<(String, String)> = Vec::new();
        for (id, _) in &self.para_styles {
            let key = self.remap_id(id);
            if !by_id.iter().any(|(k, _)| *k == key) {
                // The writer makes the usual style of the text itself, and the names of the styles with a prefix.
                let name = self.name_of(id);
                if key == *id && !name.is_empty() && name != id && !name.eq_ignore_ascii_case("Normal") {
                    names.push((key.clone(), name.to_string()));
                }
                by_id.push((key, self.look(Some(id))));
            }
        }
        let by_style = PStyle::ALL
            .iter()
            .map(|&s| {
                let look = match self.id_for(s) {
                    Some(id) if self.para_style(&id).is_some() => self.look(Some(&id)),
                    _ => {
                        if s == PStyle::Body {
                            self.look(None)
                        } else {
                            defaults.style(s).cloned().unwrap_or_default()
                        }
                    }
                };
                (s, look)
            })
            .collect();
        Looks { by_style, by_id, names, page: self.page.clone(), told_sides: true, ..Default::default() }
    }
}

/// The kind of text that a paragraph style of Word stands for. The names of Word's own styles are English in a file of each
/// language, and the ids are not.
pub(super) fn kind_of(id: &str, name: &str) -> Option<PStyle> {
    let id = id.to_lowercase();
    let of = |n: &str| match n {
        "1" => PStyle::H1,
        "2" => PStyle::H2,
        "3" => PStyle::H3,
        "4" => PStyle::H4,
        "5" => PStyle::H5,
        _ => PStyle::H6,
    };
    if id == "title" || id.starts_with("title_") {
        Some(PStyle::Title)
    } else if id == "subtitle" || id.starts_with("subtitle_") {
        Some(PStyle::Subtitle)
    } else if let Some(n) = id.strip_prefix("heading").or_else(|| id.strip_prefix('h').filter(|n| matches!(*n, "1" | "2" | "3" | "4" | "5" | "6"))) {
        Some(of(n.get(..1).unwrap_or("")))
    } else if id.starts_with("htmlpreformatted") || id == "code" || id.starts_with("sourcecode") {
        Some(PStyle::Code)
    } else if id.contains("quote") {
        Some(PStyle::Quote)
    } else {
        match name.to_lowercase().as_str() {
            "title" => Some(PStyle::Title),
            "subtitle" => Some(PStyle::Subtitle),
            "quote" | "intense quote" => Some(PStyle::Quote),
            "html preformatted" => Some(PStyle::Code),
            n => n.strip_prefix("heading ").filter(|k| matches!(*k, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")).map(of),
        }
    }
}

#[derive(Default, Clone)]
pub(super) struct RunFmt {
    pub(super) bold: Option<bool>,
    pub(super) italic: Option<bool>,
    pub(super) size: Option<f32>,
    pub(super) color: Option<i32>,
    pub(super) font: Option<String>,
    pub(super) hidden: Option<bool>,
    pub(super) strike: Option<bool>,
    pub(super) dstrike: Option<bool>,
    pub(super) caps: Option<bool>,
    pub(super) small_caps: Option<bool>,
    pub(super) spacing: Option<f32>,
    /// The kind of the line under the text; Some(None) takes the line of a style away.
    pub(super) under: Option<Option<i32>>,
    pub(super) va: Option<i32>,
    pub(super) hl: Option<i32>,
    /// The same for complex scripts: bold, italic, size and font.
    pub(super) complex: (Option<bool>, Option<bool>, Option<f32>, Option<String>),
    /// The font of Chinese, Japanese and Korean letters. Some(""): that of the other letters.
    pub(super) asian: Option<String>,
    /// All of the text counts as one of a complex script, or none of it.
    pub(super) is_complex: Option<bool>,
}

impl RunFmt {
    /// This format, and `under` where it says nothing.
    pub(super) fn over(&self, under: &RunFmt) -> RunFmt {
        let (a, b) = (self.clone(), under.clone());
        RunFmt {
            bold: a.bold.or(b.bold),
            italic: a.italic.or(b.italic),
            size: a.size.or(b.size),
            color: a.color.or(b.color),
            font: a.font.or(b.font),
            hidden: a.hidden.or(b.hidden),
            strike: a.strike.or(b.strike),
            dstrike: a.dstrike.or(b.dstrike),
            caps: a.caps.or(b.caps),
            small_caps: a.small_caps.or(b.small_caps),
            spacing: a.spacing.or(b.spacing),
            under: a.under.or(b.under),
            va: a.va.or(b.va),
            hl: a.hl.or(b.hl),
            complex: (a.complex.0.or(b.complex.0), a.complex.1.or(b.complex.1), a.complex.2.or(b.complex.2), a.complex.3.or(b.complex.3)),
            asian: a.asian.or(b.asian),
            is_complex: a.is_complex.or(b.is_complex),
        }
    }

    /// The format for letters of complex scripts.
    pub(super) fn for_complex(&self) -> RunFmt {
        let c = self.complex.clone();
        RunFmt { bold: c.0, italic: c.1, size: c.2, font: c.3, ..self.clone() }
    }

    /// The run with this format, of a character style and the text itself. `all` and `para`: what the document and the style of
    /// the paragraph say; `look`: the look of the paragraph, which the app adds by itself.
    /// `cell`: what the style of the table says, which is weaker than the style of the paragraph.
    pub(super) fn run(&self, all: &RunFmt, para: &RunFmt, look: &Look, cell: Option<&RunFmt>) -> Run {
        fn from<T: Clone>(own: &Option<T>, para: &Option<T>, cell: Option<&Option<T>>) -> Option<T> {
            own.clone().or_else(|| cell.filter(|_| para.is_none()).cloned().flatten())
        }
        let is = |f: fn(&RunFmt) -> Option<bool>| f(self).or(f(para)).or(f(all)).unwrap_or(false);
        let under = self.under.or(para.under).or(all.under).flatten();
        let dstrike = is(|f| f.dstrike);
        Run {
            b: from(&self.bold, &para.bold, cell.map(|c| &c.bold)) == Some(true),
            i: from(&self.italic, &para.italic, cell.map(|c| &c.italic)) == Some(true),
            off: if self.bold == Some(false) && look.bold { Run::NOT_BOLD } else { 0 } | if self.italic == Some(false) && look.italic { Run::NOT_ITALIC } else { 0 } | if self.color == Some(0) && look.color != 0 { Run::NOT_COLOR } else { 0 },
            u: under.is_some(),
            u_style: under.unwrap_or(0),
            size: from(&self.size, &para.size, cell.map(|c| &c.size)).unwrap_or(0.0),
            color: from(&self.color, &para.color, cell.map(|c| &c.color)).unwrap_or(0),
            font: from(&self.font, &para.font, cell.map(|c| &c.font)),
            // Word draws one of the two: double strikethrough wins when a file sets both.
            strike: is(|f| f.strike) && !dstrike,
            double_strike: dstrike,
            hl: self.hl.or(para.hl).or(all.hl).unwrap_or(0),
            va: self.va.or(para.va).or(all.va).unwrap_or(0),
            spacing: self.spacing.or(para.spacing).or(all.spacing).unwrap_or(0.0),
            small_caps: is(|f| f.small_caps),
            caps: is(|f| f.caps),
            hidden: is(|f| f.hidden),
            ..Default::default()
        }
    }
}

/// Whether a picture (`w:drawing` / `w:pict`) comes before the first text of paragraph `p`.
/// The largest picture (width and height, EMU) that stays on its text line as a mark: a quarter inch.
pub(super) const MARK_MAX_EMU: f32 = 228_600.0;

pub(super) fn picture_first(p: &Node) -> bool {
    fn walk(n: &Node, depth: usize) -> Option<bool> {
        if depth > 500 {
            return None;
        }
        for c in &n.children {
            match c.name.as_str() {
                "w:pPr" | "mc:Fallback" => {}
                "w:drawing" | "w:pict" => return Some(true),
                "w:t" if !c.text.is_empty() => return Some(false),
                _ => {
                    if let Some(v) = walk(c, depth + 1) {
                        return Some(v);
                    }
                }
            }
        }
        None
    }
    walk(p, 0).unwrap_or(false)
}

pub(super) fn jc(v: &str) -> i32 {
    match v {
        "center" => 1,
        "right" | "end" => 2,
        "both" | "distribute" => 3,
        _ => 0,
    }
}

/// The page from the last section properties, made sane for a renderer (`PageSetup.sane` in Kotlin).
pub(super) fn page_of(document: &Node) -> PageSetup {
    page_of_section(document.all("w:sectPr").into_iter().last())
}

pub(super) fn page_of_section(sect: Option<&Node>) -> PageSetup {
    let tw = |n: Option<&Node>, a: &str| n.and_then(|n| f32_of(n.attr(a))).map(|v| v / 20.0);
    let sz = sect.and_then(|s| s.child("w:pgSz"));
    let mar = sect.and_then(|s| s.child("w:pgMar"));
    let cols = sect.and_then(|s| s.child("w:cols"));
    // Without a w:countBy the element sets only the place of the numbers, and Word shows none.
    let lines = sect.and_then(|s| s.child("w:lnNumType"));
    let step = lines.and_then(|l| i32_of(l.attr("w:countBy"))).unwrap_or(0).clamp(0, 100);
    let d = PageSetup::default();
    sane_page(PageSetup {
        w: tw(sz, "w:w").unwrap_or(d.w),
        h: tw(sz, "w:h").unwrap_or(d.h),
        left: tw(mar, "w:left").unwrap_or(d.left),
        right: tw(mar, "w:right").unwrap_or(d.right),
        top: tw(mar, "w:top").unwrap_or(d.top),
        bottom: tw(mar, "w:bottom").unwrap_or(d.bottom),
        cols: cols.and_then(|c| i32_of(c.attr("w:num"))).map(|n| n.clamp(1, 4)).unwrap_or(1),
        col_gap: tw(cols, "w:space").unwrap_or(d.col_gap),
        line_numbers: step > 0,
        line_step: step.max(1),
        line_restart: !matches!(lines.and_then(|l| l.attr("w:restart")), Some("continuous") | Some("newSection")),
        color: 0,
        head_at: tw(mar, "w:header").unwrap_or(d.head_at),
        foot_at: tw(mar, "w:footer").unwrap_or(d.foot_at),
        more: rest(sect, &["headerReference", "footerReference", "pgSz", "pgMar", "lnNumType", "cols", "titlePg", "printerSettings", "sectPrChange"]),
        borders: sect.and_then(|s| s.child("w:pgBorders")).and_then(places::page_borders),
        columns: cols.and_then(|c| {
            let yes = |a: &str| !matches!(c.attr(a), None | Some("0" | "false" | "off"));
            let each = if yes("w:equalWidth") { Vec::new() } else { c.kids("w:col").map(|k| [tw(Some(k), "w:w").unwrap_or(0.0), tw(Some(k), "w:space").unwrap_or(0.0)]).collect() };
            Columns::of(i32_of(c.attr("w:num")).unwrap_or(1), each, yes("w:sep"))
        }),
        ..d
    })
}

pub(super) fn sane_page(p: PageSetup) -> PageSetup {
    fn ok(v: f32, d: f32, lo: f32, hi: f32) -> f32 {
        if v.is_nan() || v.is_infinite() {
            d
        } else {
            v.clamp(lo, hi)
        }
    }
    let w = ok(p.w, 595.3, 72.0, 4320.0);
    let h = ok(p.h, 841.9, 72.0, 4320.0);
    let (mut l, mut r) = (ok(p.left, 72.0, 0.0, w), ok(p.right, 72.0, 0.0, w));
    if w - l - r < 72.0 {
        let k = ((w - 72.0) / (l + r).max(1.0)).clamp(0.0, 1.0);
        l *= k;
        r *= k;
    }
    let (mut t, mut b) = (ok(p.top, 72.0, 0.0, h), ok(p.bottom, 72.0, 0.0, h));
    if h - t - b < 72.0 {
        let k = ((h - 72.0) / (t + b).max(1.0)).clamp(0.0, 1.0);
        t *= k;
        b *= k;
    }
    let cols = p.cols.clamp(1, 4);
    let gap = ok(p.col_gap, 36.0, 0.0, PageSetup::widest_gap(w - l - r, cols));
    PageSetup { w, h, left: l, right: r, top: t, bottom: b, cols, col_gap: gap, line_numbers: p.line_numbers, line_step: p.line_step, line_restart: p.line_restart, color: p.color, head_at: ok(p.head_at, 36.0, 0.0, h), foot_at: ok(p.foot_at, 36.0, 0.0, h), head_gap: 0.0, foot_gap: 0.0, more: p.more, columns: p.columns, borders: p.borders }
}
