//! The paragraphs of a shape or a table cell, with the look that they take from the layout, the master and the theme.

use super::super::model::SPara;
use super::*;

/// What a text takes its look from.
pub(super) struct TextFrom<'a> {
    pub(super) th: &'a ThemeInfo,
    /// The text bodies, the shape's own first, then the ones of the layout and the master.
    pub(super) bodies: Vec<&'a Node>,
    /// The parts that the bodies are in, for the pictures that they name.
    pub(super) parts: &'a [String],
    /// The list styles after the ones of the bodies: the master's text style, then the default one of the file.
    pub(super) styles: Vec<&'a Node>,
    pub(super) is_title: bool,
    pub(super) is_ph: bool,
    pub(super) artwork: bool,
    /// Colour and font of the shape style or the table style.
    pub(super) color: Option<i32>,
    pub(super) font: Option<String>,
    pub(super) bold: Option<bool>,
    pub(super) italic: Option<bool>,
    /// The size of all letters and how much each line loses of its height, from the fit of the file.
    pub(super) scale: f32,
    pub(super) less: f32,
}

/// The font that a name of a file means: "+mj-lt" is the heading font of the theme, "+mn-lt" the one of its text.
pub(super) fn theme_font(name: &str, th: &ThemeInfo) -> Option<String> {
    match name.strip_prefix('+') {
        Some(n) if n.starts_with("mj") => th.fonts[0].clone(),
        Some(_) => th.fonts[1].clone(),
        None => Some(name.to_string()).filter(|n| !n.trim().is_empty()),
    }
}

fn percent(n: &Node, a: &str) -> Option<f32> {
    attr_f(n, a).map(|v| v / 100_000.0)
}

pub(super) fn on(v: Option<&str>) -> Option<bool> {
    v.map(|v| matches!(v, "1" | "true"))
}

impl Reader<'_> {
    /// What a field shows now. None: the text that the file has for it.
    fn field(&self, f: &Node) -> Option<String> {
        match f.attr("type")? {
            "slidenum" => (self.number > 0).then(|| self.number.to_string()),
            "slidecount" => (self.count > 0).then(|| self.count.to_string()),
            kind => crate::slides::date::field(kind, f.child("a:rPr").and_then(|r| r.attr("lang")).unwrap_or(""), crate::slides::date::now()),
        }
    }

    /// The paragraphs of the first body of `c`. `at` is the shape whose text it is, for the references of an editor.
    pub(super) fn paras(&mut self, c: &TextFrom, at: Option<&Node>) -> Vec<SLine> {
        let mut lines: Vec<SLine> = Vec::new();
        let mut counters = [0i32; 10];
        let paras: Vec<&Node> = c.bodies.first().map_or(Vec::new(), |b| b.kids("a:p").collect());
        for (para_idx, p) in paras.iter().enumerate() {
            let runs: Vec<&Node> = p.children.iter().filter(|r| r.name == "a:r" || r.name == "a:fld").collect();
            let mut text = String::new();
            let mut math = false;
            let mut pieces: Vec<(usize, Option<&Node>)> = Vec::new();
            for r in &p.children {
                match r.name.as_str() {
                    "a:r" => text.push_str(r.child("a:t").map_or("", |t| t.text.as_str())),
                    "a:fld" => match self.field(r) {
                        Some(t) => text.push_str(&t),
                        None => text.push_str(r.child("a:t").map_or("", |t| t.text.as_str())),
                    },
                    "a:br" => text.push('\n'),
                    "a14:m" | "mc:AlternateContent" => {
                        // An equation shows as plain text.
                        let t = crate::doc::math_text(r);
                        math |= !t.is_empty();
                        text.push_str(&t);
                    }
                    _ => continue,
                }
                pieces.push((text.len(), if r.name == "a:br" { None } else { Some(r) }));
            }
            let p_pr = p.child("a:pPr");
            let lvl = p_pr.and_then(|n| attr_i(n, "lvl")).unwrap_or(0).clamp(0, 8);
            let blank = text.trim().is_empty();
            if blank && (!self.exact || c.artwork) {
                continue;
            }
            let lp = format!("a:lvl{}pPr", lvl + 1);
            // The paragraph's own settings, each body's list style for this level, the text styles, and last the settings
            // that a list style has for all levels.
            let mut p_chain: Vec<&Node> = Vec::new();
            p_chain.extend(p_pr);
            p_chain.extend(c.bodies.iter().filter_map(|b| b.child("a:lstStyle")?.child(&lp)));
            let shape_chain_len = p_chain.len();
            p_chain.extend(c.styles.iter().filter_map(|t| t.child(&lp)));
            p_chain.extend(c.styles.iter().filter_map(|t| t.child("a:defPPr")));
            let mut r_pr = runs.first().and_then(|r| r.child("a:rPr"));
            if text.is_empty() {
                // PowerPoint leaves out empty runs, so the end of the paragraph says how an empty one looks.
                r_pr = p.child("a:endParaRPr").or(r_pr);
            }
            let defs: Vec<&Node> = p_chain.iter().filter_map(|n| n.child("a:defRPr")).collect();
            let shape_defs: Vec<&Node> = p_chain[..shape_chain_len].iter().filter_map(|n| n.child("a:defRPr")).collect();
            let attr_of = |r_pr: Option<&Node>, a: &str| -> Option<String> {
                r_pr.and_then(|r| r.attr(a)).or_else(|| defs.iter().find_map(|d| d.attr(a))).map(Into::into)
            };
            let flag_of = |r_pr: Option<&Node>, a: &str, style: Option<bool>| -> bool {
                on(r_pr.and_then(|r| r.attr(a)))
                    .or_else(|| on(shape_defs.iter().find_map(|d| d.attr(a))))
                    .or(style)
                    .or_else(|| on(defs.iter().find_map(|d| d.attr(a))))
                    .unwrap_or(false)
            };
            let size_of = |r_pr: Option<&Node>| {
                attr_of(r_pr, "sz").and_then(|v| v.parse::<f32>().ok()).map_or(if c.is_title { 44.0 } else { 18.0 }, |v| v / 100.0) * c.scale
            };
            let size = size_of(r_pr);
            // Precedence: the run, the shape's own list styles, the shape style's font colour, then the text styles.
            let color_of = |r_pr: Option<&Node>| {
                r_pr.and_then(|r| fill_color_of(Some(r), c.th))
                    .or_else(|| shape_defs.iter().find_map(|d| fill_color_of(Some(d), c.th)))
                    .or(c.color)
                    .or_else(|| defs.iter().find_map(|d| fill_color_of(Some(d), c.th)))
                    .or_else(|| c.is_ph.then(|| c.th.scheme.get(c.th.map.get("tx1").map_or("dk1", |s| s.as_str())).copied()).flatten())
            };
            let attr = |a: &str| p_chain.iter().find_map(|n| n.attr(a));
            let measure = |a: &str| p_chain.iter().find_map(|n| attr_f(n, a)).map(|v| (v / EMU).clamp(-4000.0, 4000.0));
            // Bullets: the nearest level that says anything decides (buNone switches them off).
            let mark_pic = p_chain.iter().position(|n| ["a:buNone", "a:buChar", "a:buAutoNum", "a:buBlip"].iter().any(|t| n.child(t).is_some())).and_then(|i| {
                let rid = p_chain[i].child("a:buBlip")?.child("a:blip")?.attr("r:embed")?.to_string();
                // The paragraph itself and the first body are in the part of the shape, a text style is in the master.
                let body = c.bodies.iter().position(|b| b.child("a:lstStyle").and_then(|l| l.child(&lp)).is_some_and(|n| std::ptr::eq(n, p_chain[i])));
                let part = if p_pr.is_some_and(|n| std::ptr::eq(n, p_chain[i])) { c.parts.first() } else { body.map_or(c.parts.last(), |k| c.parts.get(k)) };
                self.picture(part?, Some(&rid)).map(std::sync::Arc::new)
            });
            let bu = p_chain.iter().find(|n| ["a:buNone", "a:buChar", "a:buAutoNum", "a:buBlip"].iter().any(|t| n.child(t).is_some()));
            let list = bu.map_or(0, |b| if b.child("a:buChar").is_some() || b.child("a:buBlip").is_some() { 1 } else if b.child("a:buAutoNum").is_some() { 2 } else { 0 });
            // An empty paragraph shows none, and the numbers go on after it.
            let bu = bu.filter(|_| !blank);
            let mut bullet = false;
            let mut ch = "•".to_string();
            let mut prefix = String::new();
            let mark_font = p_chain
                .iter()
                .find(|n| n.child("a:buFont").is_some() || n.child("a:buFontTx").is_some())
                .and_then(|n| n.child("a:buFont")?.attr("typeface"))
                .and_then(|n| theme_font(n, c.th));
            if let Some(bu_char) = bu.and_then(|b| b.child("a:buChar")) {
                bullet = true;
                ch = bu_char.attr("char").map_or("•".into(), |t| bullet_sign(t, mark_font.as_deref()));
            } else if bu.is_some_and(|b| b.child("a:buBlip").is_some()) {
                bullet = true;
            } else if let Some(auto) = bu.and_then(|b| b.child("a:buAutoNum")) {
                let n = &mut counters[lvl as usize];
                *n = if *n == 0 { attr_i(auto, "startAt").unwrap_or(1).clamp(1, 32_767) } else { *n + 1 };
                prefix = format!("{} ", auto_num(auto.attr("type").unwrap_or("arabicPeriod"), *n));
                counters[lvl as usize + 1..].fill(0);
            }
            if !blank && bu.is_none_or(|b| b.child("a:buAutoNum").is_none()) {
                counters[lvl as usize..].fill(0);
            }
            let font_of = |r_pr: Option<&Node>| {
                r_pr.and_then(|r| r.child("a:latin"))
                    .and_then(|l| l.attr("typeface"))
                    .or_else(|| shape_defs.iter().find_map(|d| d.child("a:latin")?.attr("typeface")))
                    .and_then(|t| theme_font(t, c.th))
                    .or_else(|| c.font.clone())
                    .or_else(|| defs.iter().find_map(|d| d.child("a:latin")?.attr("typeface")).and_then(|t| theme_font(t, c.th)))
                    .or_else(|| c.th.fonts[1].clone())
            };
            // Space before / after: points (spcPts, 1/100 pt) or a share of the font size (spcPct); -1 when no level says.
            let para_space = |name: &str| -> f32 {
                p_chain
                    .iter()
                    .find_map(|n| n.child(name))
                    .and_then(|sp| match sp.child("a:spcPts").and_then(|v| attr_f(v, "val")) {
                        Some(v) => Some(v / 100.0),
                        None => sp.child("a:spcPct").and_then(|v| percent(v, "val")).map(|v| v * size),
                    })
                    .filter(|v| v.is_finite())
                    .map_or(-1.0, |v| v.clamp(0.0, 1000.0))
            };
            let line_space = p_chain.iter().find_map(|n| n.child("a:lnSpc"));
            let spacing = line_space.and_then(|l| l.child("a:spcPct")).and_then(|s| percent(s, "val")).unwrap_or(1.0) - c.less;
            let line_pt = line_space.and_then(|l| l.child("a:spcPts")).and_then(|s| attr_f(s, "val")).map_or(0.0, |v| (v / 100.0).clamp(0.0, 4000.0));
            // A field (slide number, date) or an equation is kept, not typed over; artwork lines are not editable.
            let ref_id = if c.artwork || math || p.child("a:fld").is_some() {
                None
            } else if let (Some(sp), Some(refs)) = (at, self.refs.as_deref_mut()) {
                let (shape_id, occ) = self.ptr_map.get(&(sp as *const Node as usize)).copied().unwrap_or((None, 0));
                Some(refs.assign(RefLoc { slide_key: self.cur_slide.clone(), shape_id, occ, cell: self.cell, para: para_idx }))
            } else {
                None
            };
            let look = |r_pr: Option<&Node>, end: usize| {
                let link = r_pr.and_then(|r| r.child("a:hlinkClick")).is_some_and(|h| h.attr("r:id").is_some_and(|i| !i.is_empty()) && h.all_local("hlinkClr").iter().all(|n| n.attr("val") != Some("tx")));
                SRun {
                    end,
                    size_pt: size_of(r_pr),
                    bold: flag_of(r_pr, "b", c.bold),
                    italic: flag_of(r_pr, "i", c.italic),
                    underline: link || attr_of(r_pr, "u").is_some_and(|u| u != "none"),
                    color: if link { c.th.scheme.get("hlink").copied() } else { None }.or_else(|| color_of(r_pr)),
                    font: font_of(r_pr),
                    caps: match attr_of(r_pr, "cap").as_deref() {
                        Some("small") => 1,
                        Some("all") => 2,
                        _ => 0,
                    },
                    rise: attr_of(r_pr, "baseline").and_then(|v| ooxml_num(&v)).map_or(0, |v| (v / 1000.0).round().clamp(-100.0, 100.0) as i8),
                    strike: attr_of(r_pr, "strike").is_some_and(|u| u != "noStrike"),
                    letter_pt: attr_of(r_pr, "spc").and_then(|v| ooxml_num(&v)).map_or(0.0, |v| (v / 100.0).clamp(-100.0, 400.0)),
                    back: r_pr.and_then(|r| r.child("a:highlight")).and_then(|h| h.children.first()).and_then(|e| color_el(e, c.th, None)),
                    link: None,
                }
            };
            let first = look(r_pr, 0);
            let mut parts: Vec<SRun> = Vec::new();
            let mut from = 0;
            for (end, r) in pieces {
                match r {
                    Some(r) => {
                        let mut l = look(r.child("a:rPr").or(if r.name.starts_with("a:") { None } else { r_pr }), end);
                        l.link = c.parts.first().and_then(|p| self.click(p, r.child("a:rPr").and_then(|r| r.child("a:hlinkClick"))));
                        match parts.last_mut() {
                            Some(last) if (SRun { end, ..last.clone() }) == l => last.end = end,
                            _ if end > from => parts.push(l),
                            _ => {}
                        }
                    }
                    // A line break takes the look of the part before it.
                    None => {
                        if let Some(l) = parts.last_mut() {
                            l.end = end;
                        }
                    }
                }
                from = end;
            }
            if parts.len() < 2 && !parts.first().is_some_and(SRun::special) {
                parts.clear();
            }
            let tab_kind = |t: &Node| match t.attr("algn") {
                Some("ctr") => 1,
                Some("r") => 2,
                Some("dec") => 3,
                _ => 0,
            };
            let mark = p_chain.iter().find(|n| ["a:buSzTx", "a:buSzPct", "a:buSzPts"].iter().any(|t| n.child(t).is_some()));
            let para = SPara {
                margin: measure("marL").unwrap_or(0.0).max(0.0),
                indent: measure("indent").unwrap_or(0.0),
                end_margin: measure("marR").unwrap_or(0.0).max(0.0),
                rtl: on(attr("rtl")).unwrap_or(false),
                line_pt,
                even: line_pt == 0.0,
                mark_font: if bullet && mark_font.as_deref().is_some_and(crate::symbols::is_symbol_font) { None } else { mark_font },
                mark_color: p_chain
                    .iter()
                    .find(|n| n.child("a:buClr").is_some() || n.child("a:buClrTx").is_some())
                    .and_then(|n| n.child("a:buClr")?.children.first())
                    .and_then(|e| color_el(e, c.th, None)),
                mark_pic: mark_pic.filter(|_| !blank),
                justify: matches!(attr("algn"), Some("just" | "dist" | "justLow" | "thaiDist")),
                mark_size: mark.map_or(0.0, |n| {
                    let val = |t: &str| n.child(t).and_then(|v| attr_f(v, "val"));
                    val("a:buSzPct").map(|v| (v / 100_000.0).clamp(0.25, 4.0)).or_else(|| val("a:buSzPts").map(|v| -(v / 100.0).clamp(1.0, 400.0) * c.scale)).unwrap_or(0.0)
                }),
                tabs: p_chain
                    .iter()
                    .find_map(|n| n.child("a:tabLst"))
                    .map_or(Vec::new(), |l| l.kids("a:tab").filter_map(|t| Some(((attr_f(t, "pos")? / EMU).clamp(0.0, 4000.0), tab_kind(t)))).take(100).collect()),
                tab_step: measure("defTabSz").unwrap_or(72.0).max(1.0),
            };
            lines.push(SLine {
                runs: parts,
                list,
                text: format!("{prefix}{text}"),
                size_pt: size,
                bold: first.bold,
                bullet,
                color: first.color,
                ref_id,
                italic: first.italic,
                align: match attr("algn") {
                    Some("ctr") => 1,
                    Some("r") => 2,
                    Some("l" | "just" | "dist" | "justLow" | "thaiDist") => 0,
                    _ => -1,
                },
                level: lvl,
                bullet_char: ch,
                underline: first.underline,
                prefix,
                font: first.font,
                spacing: spacing.clamp(0.3, 10.0),
                space_before: para_space("a:spcBef"),
                space_after: para_space("a:spcAft"),
                para: Some(Box::new(para)),
                at: para_idx.min(usize::from(u16::MAX)) as u16,
            });
        }
        lines
    }

    /// The settings of the text box of `bodies` that say how the text sits in it.
    pub(super) fn body_of(sh: &mut SShape, bodies: &[&Node]) {
        let prs: Vec<&Node> = bodies.iter().filter_map(|b| b.child("a:bodyPr")).collect();
        let attr = |k: &str| prs.iter().find_map(|p| p.attr(k));
        let measure = |k: &str, or: f32| prs.iter().find_map(|p| attr_f(p, k)).unwrap_or(or) / EMU;
        sh.text_fit = prs
            .iter()
            .find_map(|p| [("a:normAutofit", 1), ("a:spAutoFit", 2), ("a:noAutofit", 0)].iter().find(|(t, _)| p.child(t).is_some()).map(|x| x.1))
            .unwrap_or(0);
        sh.insets = vec![measure("lIns", 91440.0), measure("tIns", 45720.0), measure("rIns", 91440.0), measure("bIns", 45720.0)];
        sh.wrap = attr("wrap") != Some("none");
        sh.block_center = on(attr("anchorCtr")).unwrap_or(false);
        let turn = prs.iter().find_map(|p| attr_f(p, "rot")).unwrap_or(0.0) / 60_000.0;
        sh.text_turn = vertical(attr("vert")) + if turn.is_finite() { turn } else { 0.0 };
        let n = prs.iter().find_map(|p| attr_i(p, "numCol")).unwrap_or(1).clamp(1, 16);
        sh.columns = if n > 1 { (n, measure("spcCol", 0.0).clamp(0.0, 1000.0)) } else { (0, 0.0) };
    }

    /// How much smaller the file makes the letters, and how much each line loses of its height.
    pub(super) fn fit_of(bodies: &[&Node]) -> (f32, f32) {
        let fit = bodies.iter().filter_map(|b| b.child("a:bodyPr")).find(|p| p.children.iter().any(|c| c.name.ends_with("Autofit") || c.name.ends_with("AutoFit"))).and_then(|p| p.child("a:normAutofit"));
        // PowerPoint shrinks text to 1 to 100 %. A scale of 0, a negative one or one that is not a number is a damaged file:
        // the text keeps its own size (before: size 0, then the 18 pt fallback for every line).
        let scale = fit.and_then(|n| percent(n, "fontScale")).filter(|f| f.is_finite() && *f > 0.0).map_or(1.0, |f| f.clamp(0.01, 1.0));
        let less = fit.and_then(|n| percent(n, "lnSpcReduction")).filter(|f| f.is_finite()).map_or(0.0, |f| f.clamp(0.0, 0.8));
        (scale, less)
    }
}

/// The turn of a text whose letters run down or up.
pub(super) fn vertical(v: Option<&str>) -> f32 {
    match v {
        Some("vert" | "eaVert" | "mongolianVert") => 90.0,
        Some("vert270") => 270.0,
        _ => 0.0,
    }
}

/// The sign of a bullet as Unicode.
fn bullet_sign(t: &str, font: Option<&str>) -> String {
    match font {
        Some(f) if crate::symbols::is_symbol_font(f) => crate::symbols::text(f, t),
        // A private-use letter shows something only in a symbol font.
        _ if t.chars().any(|c| matches!(c as u32, 0xF000..=0xF0FF)) => crate::symbols::text("Wingdings", t),
        Some(_) if !t.is_empty() => t.to_string(),
        _ => map_bullet(t),
    }
}
