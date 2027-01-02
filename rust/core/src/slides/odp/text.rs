//! The text of a shape or a table cell as its styles say it: letters, lists, measures and tab stops.

use super::super::model::SPara;
use super::*;

/// The styles that a text looks at, the nearest first.
pub(super) type Chain<'s> = Vec<&'s Node>;

/// Where a text stands.
pub(super) struct TextFrom<'s> {
    /// The styles of the shape or cell and what they come from, the default style at the end.
    pub base: Chain<'s>,
    /// The paragraph style that the shape names for its text.
    pub text_style: Option<&'s str>,
    /// title, subtitle, outline...
    pub class: Option<&'s str>,
    /// The letters when no style says a size.
    pub usual: f32,
}

/// Which of the three fonts of a style a text uses.
#[derive(Clone, Copy, PartialEq)]
enum Script {
    Western,
    Asian,
    Complex,
}

fn script_of(t: &str) -> Script {
    let (mut all, mut asian, mut complex) = (0usize, 0usize, 0usize);
    for c in t.chars().filter(|c| c.is_alphanumeric()).take(400) {
        all += 1;
        match c as u32 {
            0x0590..=0x08FF | 0x0900..=0x109F | 0x1780..=0x17FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF => complex += 1,
            0x1100..=0x11FF | 0x2E80..=0xD7FF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF => asian += 1,
            _ => {}
        }
    }
    if complex * 2 > all {
        Script::Complex
    } else if asian * 2 > all {
        Script::Asian
    } else {
        Script::Western
    }
}

/// The first value of `attr` in the `el` properties of a chain.
pub(super) fn first<'s>(chain: &[&'s Node], el: &str, attr: &str) -> Option<&'s str> {
    chain.iter().find_map(|s| s.child(el)?.attr(attr))
}

fn family(v: &str) -> String {
    v.split(',').next().unwrap_or("").trim().trim_matches(|c| c == '\'' || c == '"').to_string()
}

fn percent(v: &str) -> Option<f32> {
    v.trim().strip_suffix('%')?.trim().parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| v / 100.0)
}

impl Reader<'_> {
    /// A style and all that it comes from.
    pub(super) fn chain(&self, name: Option<&str>, fam: &str) -> Chain<'_> {
        let mut out: Chain = Vec::new();
        let mut s = self.style(name, Some(fam));
        while let Some(st) = s {
            if out.len() >= 20 {
                break;
            }
            out.push(st);
            s = self.style(st.attr("style:parent-style-name"), st.attr("style:family"));
        }
        out
    }

    /// The chain of a shape with the default style of its kind.
    pub(super) fn shape_chain(&self, name: Option<&str>, fam: &str) -> Chain<'_> {
        let mut out = self.chain(name, fam);
        out.extend(self.defaults.get("graphic"));
        out
    }

    fn font_of(&self, chain: &[&Node], script: Script) -> Option<String> {
        let (name, fam) = match script {
            Script::Western => ("style:font-name", "fo:font-family"),
            Script::Asian => ("style:font-name-asian", "style:font-family-asian"),
            Script::Complex => ("style:font-name-complex", "style:font-family-complex"),
        };
        chain
            .iter()
            .find_map(|s| {
                let p = s.child("style:text-properties")?;
                p.attr(name).map(|n| self.faces.get(n).cloned().unwrap_or_else(|| family(n))).or_else(|| p.attr(fam).map(family))
            })
            .filter(|f| !f.is_empty())
    }

    /// The size of the letters: the nearest size in points, with the percentages on the way to it.
    fn size_of(chain: &[&Node], script: Script, usual: f32) -> f32 {
        let attr = match script {
            Script::Western => "fo:font-size",
            Script::Asian => "style:font-size-asian",
            Script::Complex => "style:font-size-complex",
        };
        let mut k = 1.0;
        for v in chain.iter().filter_map(|s| s.child("style:text-properties")?.attr(attr)) {
            match percent(v) {
                Some(p) => k *= p,
                None => {
                    if let Some(v) = pt(Some(v)).filter(|v| *v > 0.0) {
                        return v * k;
                    }
                }
            }
        }
        if script != Script::Western && chain.iter().any(|s| s.child("style:text-properties").is_some_and(|p| p.attr("fo:font-size").is_some())) {
            return Self::size_of(chain, Script::Western, usual);
        }
        usual * k
    }

    fn run_of(&self, chain: &[&Node], words: &str, usual: f32, end: usize) -> SRun {
        let t = |a: &str| first(chain, "style:text-properties", a);
        let script = script_of(words);
        let own = |w: &str, a: &str, c: &str| match script {
            Script::Western => t(w).map(str::to_string),
            Script::Asian => t(a).or_else(|| t(w)).map(str::to_string),
            Script::Complex => t(c).or_else(|| t(w)).map(str::to_string),
        };
        let weight = own("fo:font-weight", "style:font-weight-asian", "style:font-weight-complex");
        let heavy = weight.as_deref().is_some_and(|w| w == "bold" || w.parse::<i32>().is_ok_and(|v| v >= 600));
        // The nearest style says whether the letters have a colour or the one of the page.
        let ink = chain.iter().filter_map(|s| s.child("style:text-properties")).find(|p| p.attr("fo:color").is_some() || p.attr("style:use-window-font-color") == Some("true"));
        let ink = ink.filter(|p| p.attr("style:use-window-font-color") != Some("true")).and_then(|p| {
            let c = color(p.attr("fo:color"))?;
            let a = p.attr("loext:opacity").and_then(percent).map_or(255, |a| (a.clamp(0.0, 1.0) * 255.0).round() as u32);
            Some(((c as u32 & 0xFF_FFFF) | a << 24) as i32)
        });
        SRun {
            end,
            size_pt: Self::size_of(chain, script, usual).clamp(1.0, 4000.0),
            bold: heavy,
            italic: own("fo:font-style", "style:font-style-asian", "style:font-style-complex").is_some_and(|v| v == "italic" || v == "oblique"),
            underline: t("style:text-underline-style").is_some_and(|v| v != "none"),
            color: ink,
            font: self.font_of(chain, script).or_else(|| self.font_of(chain, Script::Western)),
            caps: if t("fo:text-transform") == Some("uppercase") {
                2
            } else {
                u8::from(t("fo:font-variant") == Some("small-caps"))
            },
            rise: match t("style:text-position").and_then(|v| v.split_whitespace().next()) {
                Some("super") => 33,
                Some("sub") => -33,
                Some(v) => percent(v).map_or(0, |v| (v * 100.0).round().clamp(-100.0, 100.0) as i8),
                None => 0,
            },
            strike: t("style:text-line-through-style").is_some_and(|v| v != "none"),
            letter_pt: pt(t("fo:letter-spacing")).map_or(0.0, |v| v.clamp(-100.0, 400.0)),
            back: color(t("fo:background-color")),
            link: None,
        }
    }

    /// The level of a list style, with its own marks and measures.
    fn level_of(&self, name: Option<&str>, level: i32, base: &[&Node]) -> Option<&Node> {
        let want = format!("{}", level + 1);
        let of = |ls: &'_ Node| -> Option<usize> { ls.children.iter().position(|c| c.name.starts_with("text:list-level-style") && c.attr("text:level") == Some(&want)) };
        if let Some(ls) = name.and_then(|n| self.list_style(n)) {
            if let Some(i) = of(ls) {
                return Some(&ls.children[i]);
            }
        }
        // The list style that a presentation style holds.
        for s in base {
            let Some(ls) = s.child("style:graphic-properties").and_then(|g| g.child("text:list-style")) else { continue };
            // The nodes of `base` live as long as the reader does; the same one is found again by its name.
            let own = ls.attr("style:name").and_then(|n| self.list_style(n));
            if let Some((ls, i)) = own.and_then(|l| Some((l, of(l)?))) {
                return Some(&ls.children[i]);
            }
        }
        None
    }

    /// The styles of a shape for a paragraph at `level`. The text of an outline has a style for each level.
    fn at_level<'s>(&'s self, from: &TextFrom<'s>, level: i32) -> Chain<'s> {
        if from.class != Some("outline") || level <= 0 {
            return from.base.clone();
        }
        let named = |s: &Node| s.attr("style:name").and_then(|n| n.strip_suffix("-outline1")).map(str::to_string);
        let Some(i) = from.base.iter().position(|s| named(s).is_some()) else { return from.base.clone() };
        let mut out: Chain = from.base[..i].to_vec();
        let mut deeper = self.chain(Some(&format!("{}-outline{}", named(from.base[i]).unwrap_or_default(), level.min(8) + 1)), "presentation");
        if deeper.is_empty() {
            deeper = from.base[i..].to_vec();
        }
        out.extend(deeper);
        out.extend(self.defaults.get("graphic"));
        out
    }

    /// The lines of a text: one for each paragraph, and without `exact` one for each part between line breaks.
    pub(super) fn text_lines(&self, root: &Node, path: &Option<Vec<usize>>, from: &TextFrom) -> Vec<SLine> {
        let mut lines: Vec<SLine> = Vec::new();
        let mut counters = [0i32; 10];
        for (at, para) in paragraphs(root, path).into_iter().enumerate() {
            let p_style = para.node.attr("text:style-name");
            let mut chain = self.chain(p_style, "paragraph");
            chain.extend(self.chain(from.text_style, "paragraph"));
            let base = self.at_level(from, para.level);
            chain.extend(&base);
            let p_attr = |a: &str| first(&chain, "style:paragraph-properties", a);
            let list_name = para.style.as_deref().or_else(|| chain.iter().find_map(|s| s.attr("style:list-style-name")));
            // The title of a slide is no list, whatever its paragraphs stand in.
            let in_list = para.in_list && from.class != Some("title");
            let level = if in_list { self.level_of(list_name, para.level, &base) } else { None };
            let num = level.filter(|l| l.name == "text:list-level-style-number");
            // a numbered level counts its paragraphs; deeper levels start again
            let lv = para.level.clamp(0, 9) as usize;
            let prefix = if let Some(num) = num {
                let start = num.attr("text:start-value").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1);
                counters[lv] = match para.start {
                    Some(s) => s,
                    None if counters[lv] == 0 => start,
                    None => counters[lv].saturating_add(1),
                };
                for c in &mut counters[lv + 1..] {
                    *c = 0;
                }
                format!("{} ", list_number(num, counters[lv]))
            } else {
                for c in &mut counters[lv..] {
                    *c = 0;
                }
                String::new()
            };
            // The number of the slide is its own on each slide, so it is drawn and not typed over.
            let mut node = para.node;
            let mut ref_path = para.path;
            if fields(&mut node, &self.page.borrow(), &|n| self.now_as(n)) {
                ref_path = None;
            }
            let whole = ref_path.is_none() || self.exact;
            let pieces = edit_text::pieces_of(&node);
            let list = if whole || node.all("text:line-break").is_empty() {
                let style = pieces.iter().find(|q| !q.atom).and_then(|q| q.span_style());
                vec![(Seg { text: pieces.iter().map(|q| q.text.as_str()).collect(), span_style: style, ref_path: ref_path.clone() }, true)]
            } else {
                segments(&node, &ref_path).into_iter().map(|s| (s, false)).collect()
            };
            for (seg, one) in list {
                let text = if whole { seg.text.clone() } else { seg.text.trim_end().to_string() };
                let blank = text.trim().is_empty();
                if blank && ref_path.is_some() && !self.exact {
                    continue;
                }
                // An empty paragraph shows no bullet or number.
                let prefix = if blank { String::new() } else { prefix.clone() };
                let mut parts: Vec<SRun> = Vec::new();
                let with = |spans: &[&str]| {
                    let mut c: Chain = spans.iter().rev().flat_map(|s| self.chain(Some(s), "text")).collect();
                    c.extend(&chain);
                    c
                };
                let look = if one {
                    let mut end = 0;
                    for q in &pieces {
                        end += q.text.len();
                        let spans = q.span_styles();
                        let mut l = self.run_of(&with(&spans), &q.text, from.usual, end.min(text.len()));
                        l.link = self.words_link(&q.data.shells);
                        match parts.last_mut() {
                            Some(last) if (q.atom && q.text == "\n") || (SRun { end: l.end, ..last.clone() }) == l => last.end = l.end,
                            _ if !q.text.is_empty() => parts.push(l),
                            _ => {}
                        }
                    }
                    let first = parts.first().cloned().unwrap_or_else(|| {
                        let spans = pieces.first().map(|q| q.span_styles()).unwrap_or_default();
                        self.run_of(&with(&spans), "", from.usual, 0)
                    });
                    if parts.len() < 2 && !parts.first().is_some_and(SRun::special) {
                        parts.clear();
                    }
                    first
                } else {
                    let spans: Vec<&str> = seg.span_style.as_deref().into_iter().collect();
                    let l = self.run_of(&with(&spans), &text, from.usual, text.len());
                    if l.special() {
                        parts.push(l.clone());
                    }
                    l
                };
                let bullet = level.is_some() && num.is_none() && !blank;
                let bullet = bullet && level.is_some_and(|l| l.name == "text:list-level-style-image" || l.attr("text:bullet-char").is_some_and(|c| !c.is_empty()));
                // A list without a style that can be read has the marks of the app.
                let bullet = bullet || (in_list && level.is_none() && !blank);
                let rtl = p_attr("style:writing-mode").is_some_and(|w| w.starts_with("rl"));
                let align = p_attr("fo:text-align");
                let mut p = self.measures(&chain, level, rtl);
                p.justify = align == Some("justify");
                if let Some(l) = level.filter(|_| bullet) {
                    self.mark(l, &mut p);
                }
                let sign = level.and_then(|l| l.attr("text:bullet-char"));
                let sign_font = level.and_then(|l| l.child("style:text-properties")).and_then(|t| t.attr("style:font-name").and_then(|n| self.faces.get(n).cloned()).or_else(|| t.attr("fo:font-family").map(family)));
                let line_height = p_attr("fo:line-height");
                lines.push(SLine {
                    runs: parts,
                    list: if !in_list || (level.is_some() && num.is_none() && !bullet && !blank) { 0 } else { 1 + i32::from(num.is_some()) },
                    text: format!("{prefix}{text}"),
                    size_pt: look.size_pt,
                    bold: look.bold,
                    bullet,
                    color: look.color,
                    ref_id: self.register(&seg.ref_path),
                    italic: look.italic,
                    align: match align {
                        Some("center") => 1,
                        Some("end" | "right") => 2,
                        Some("start" | "left" | "justify") => 0,
                        _ if rtl => 2,
                        _ => -1,
                    },
                    level: para.level,
                    bullet_char: match sign {
                        Some(s) => match sign_font {
                            Some(f) if crate::symbols::is_symbol_font(&f) => crate::symbols::text(&f, s),
                            _ => s.to_string(),
                        },
                        None if para.level == 0 => "•".into(),
                        None => "–".into(),
                    },
                    underline: look.underline,
                    prefix,
                    font: look.font,
                    spacing: line_height.and_then(percent).filter(|v| *v > 0.0).unwrap_or(1.0).clamp(0.3, 10.0),
                    space_before: pt(p_attr("fo:margin-top")).map_or(0.0, |v| v.clamp(0.0, 1000.0)),
                    space_after: pt(p_attr("fo:margin-bottom")).map_or(0.0, |v| v.clamp(0.0, 1000.0)),
                    para: Some(Box::new(p)),
                    at: at.min(usize::from(u16::MAX)) as u16,
                });
            }
        }
        lines
    }

    /// The measures of a paragraph with those of its list level.
    fn measures(&self, chain: &[&Node], level: Option<&Node>, rtl: bool) -> SPara {
        let len = |a: &str| pt(first(chain, "style:paragraph-properties", a)).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-4000.0, 4000.0);
        // The left side is the start of a paragraph, also when it runs to the left.
        let (mut margin, mut indent, end_margin) = (len("fo:margin-left"), len("fo:text-indent"), len("fo:margin-right").max(0.0));
        let mut base = margin;
        if let Some(l) = level.and_then(|l| l.child("style:list-level-properties")) {
            let m = |n: &Node, a: &str| pt(n.attr(a)).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-4000.0, 4000.0);
            let at = l.child("style:list-level-label-alignment").filter(|_| l.attr("text:list-level-position-and-space-mode") == Some("label-alignment"));
            let (left, first) = match at {
                Some(a) => (m(a, "fo:margin-left"), m(a, "fo:text-indent")),
                None => {
                    let (before, wide) = (m(l, "text:space-before"), m(l, "text:min-label-width"));
                    (before + wide, -wide)
                }
            };
            margin += left;
            indent += first;
            base = margin;
        }
        let stops = chain.iter().find_map(|s| s.child("style:paragraph-properties")?.child("style:tab-stops"));
        let tabs = stops.map_or(Vec::new(), |t| {
            t.kids("style:tab-stop")
                .filter_map(|s| {
                    let kind = match s.attr("style:type") {
                        Some("center") => 1,
                        Some("right") => 2,
                        Some("char") => 3,
                        _ => 0,
                    };
                    Some(((pt(s.attr("style:position"))? + base).clamp(0.0, 4000.0), kind))
                })
                .take(100)
                .collect()
        });
        let step = pt(first(chain, "style:paragraph-properties", "loext:tab-stop-distance").or_else(|| first(chain, "style:paragraph-properties", "style:tab-stop-distance")));
        let line = first(chain, "style:paragraph-properties", "fo:line-height").filter(|v| percent(v).is_none());
        SPara {
            margin: margin.max(0.0),
            indent,
            end_margin,
            rtl,
            line_pt: pt(line).filter(|v| *v > 0.0).map_or(0.0, |v| v.clamp(1.0, 4000.0)),
            even: line.is_none_or(|l| l == "normal") && first(chain, "style:paragraph-properties", "style:font-independent-line-spacing") == Some("true"),
            tabs,
            tab_step: step.filter(|v| *v > 1.0).unwrap_or(2.0 * 72.0 / 2.54),
            ..Default::default()
        }
    }

    /// The look of the mark of a list level.
    fn mark(&self, l: &Node, p: &mut SPara) {
        if let Some(t) = l.child("style:text-properties") {
            // The signs of a symbol font are in the usual ones.
            p.mark_font = t.attr("style:font-name").and_then(|n| self.faces.get(n).cloned()).or_else(|| t.attr("fo:font-family").map(family)).filter(|f| !crate::symbols::is_symbol_font(f));
            p.mark_color = color(t.attr("fo:color")).filter(|_| t.attr("style:use-window-font-color") != Some("true"));
            p.mark_size = match t.attr("fo:font-size") {
                Some(v) => percent(v).map(|v| v.clamp(0.1, 4.0)).or_else(|| pt(Some(v)).map(|v| -v.clamp(1.0, 400.0))).unwrap_or(0.0),
                None => 0.0,
            };
        }
        if let Some(v) = l.attr("text:bullet-relative-size").and_then(percent) {
            p.mark_size = v.clamp(0.1, 4.0);
        }
        if l.name == "text:list-level-style-image" {
            p.mark_pic = l.attr("xlink:href").and_then(|h| self.picture(h)).map(std::sync::Arc::new);
        }
    }
}

/// Puts the number of the slide, the count of the slides, the words of the edges and the date of today in their fields. Tells whether there is
/// such a field.
fn fields(n: &mut Node, page: &PageInfo, now: &dyn Fn(&Node) -> Option<String>) -> bool {
    let mut found = false;
    for c in &mut n.children {
        let v = match c.name.as_str() {
            "text:page-number" if page.no > 0 => page.no.to_string(),
            "text:page-count" if page.no > 0 => page.count.to_string(),
            "text:page-name" | "loext:page-name" if page.no > 0 => page.name.clone(),
            "presentation:footer" => page.footer.clone(),
            "presentation:header" => page.header.clone(),
            "presentation:date-time" => page.date.clone(),
            "text:date" | "text:time" if c.attr("text:fixed") != Some("true") => match now(c) {
                Some(t) => t,
                None => continue,
            },
            _ => {
                found |= fields(c, page, now);
                continue;
            }
        };
        *c = text_el(&c.name.clone(), &[], &v);
        found = true;
    }
    found
}
