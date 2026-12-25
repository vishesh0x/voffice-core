//! Where the file puts text: indents, tab stops, lines, list levels, table styles and cell space ([`crate::doc::geo`]).
use super::*;
use crate::doc::numerals;
use crate::doc::geo::{Float, Geo, Inline, LineRule, ListLevel, ListShape, Rule, Spot, Stop, StopKind};
use std::sync::Arc;

fn twips(n: Option<&Node>, names: &[&str]) -> Option<f32> {
    let n = n?;
    names.iter().find_map(|a| f32_of(n.attr(a))).map(|v| v / 20.0)
}

/// One border element as a line. "nil" and "none" are a line of no width: they take away the line of the style.
pub(super) fn rule_of(n: Option<&Node>) -> Option<Rule> {
    let n = n?;
    let v = n.attr("w:val")?;
    if matches!(v, "nil" | "none") {
        return Some(Rule::default());
    }
    let sz = f32_of(n.attr("w:sz")).unwrap_or(4.0);
    Some(Rule {
        width: if sz <= 0.0 { 0.0 } else { (sz / 8.0).clamp(0.25, 12.0) },
        color: n.attr("w:color").map(hex_color).unwrap_or(0),
        space: f32_of(n.attr("w:space")).unwrap_or(0.0).clamp(0.0, 31.0),
        kind: match v {
            "double" | "triple" | "thinThickSmallGap" | "thickThinSmallGap" => 1,
            "dashed" | "dashSmallGap" | "dotDash" | "dotDotDash" => 2,
            "dotted" => 3,
            _ => 0,
        },
    })
}

pub(super) fn edge_of(n: Option<&Node>) -> Option<Edge> {
    rule_of(n).map(|r| Edge { width: r.width.min(6.0), color: r.color })
}

/// The colour of a w:shd element: its fill, or the mix that its pattern makes. Some(0): no colour.
pub(super) fn shade_of(n: Option<&Node>) -> Option<i32> {
    let n = n?;
    let fill = n.attr("w:fill").map(hex_color).unwrap_or(0);
    let pct = match n.attr("w:val") {
        Some("solid") => 1.0,
        Some(v) => v.strip_prefix("pct").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / 100.0,
        None => 0.0,
    };
    if pct <= 0.0 {
        return Some(fill);
    }
    let front = match n.attr("w:color").map(hex_color).unwrap_or(0) { 0 => 0xFF00_0000u32 as i32, c => c };
    let back = if fill == 0 { -1 } else { fill };
    let mix = |s: i32| ((((front >> s) & 255) as f32 * pct + ((back >> s) & 255) as f32 * (1.0 - pct)).round() as i32) << s;
    Some(0xFF00_0000u32 as i32 | mix(16) | mix(8) | mix(0))
}

/// Adds what a w:pPr says to `g`. The values of the indents are kept too: a style has no other place for them.
pub(super) fn add_geo(g: &mut Geo, p: &Node) {
    let ind = p.child("w:ind");
    if let Some(v) = twips(ind, &["w:left", "w:start"]) {
        g.left = Some(v);
    }
    if let Some(v) = twips(ind, &["w:right", "w:end"]) {
        g.right = Some(v);
    }
    if let Some(v) = twips(ind, &["w:firstLine"]) {
        g.first = Some(v);
    }
    if let Some(v) = twips(ind, &["w:hanging"]) {
        g.first = Some(-v);
    }
    if let Some(t) = p.child("w:tabs") {
        let stops: Vec<Stop> = t
            .kids("w:tab")
            .filter_map(|n| {
                let at = f32_of(n.attr("w:pos"))? / 20.0;
                Some(Stop {
                    at,
                    kind: match n.attr("w:val")? {
                        "center" => StopKind::Centre,
                        "right" | "end" => StopKind::Right,
                        "decimal" => StopKind::Decimal,
                        "clear" => StopKind::Clear,
                        "bar" => return None,
                        _ => StopKind::Left,
                    },
                    lead: match n.attr("w:leader") {
                        Some("dot") => Some('.'),
                        Some("hyphen") => Some('-'),
                        Some("underscore") | Some("heavy") => Some('_'),
                        Some("middleDot") => Some('·'),
                        _ => None,
                    },
                })
            })
            .collect();
        g.add_stops(&stops);
    }
    if let Some(sp) = p.child("w:spacing") {
        if let Some(v) = f32_of(sp.attr("w:line")).filter(|v| *v > 0.0) {
            g.line = match sp.attr("w:lineRule") {
                Some("exact") => Some(LineRule::Exact((v / 20.0).min(1584.0))),
                Some("atLeast") => Some(LineRule::AtLeast((v / 20.0).min(1584.0))),
                _ => None,
            };
        }
    }
    if let Some(b) = p.child("w:pBdr") {
        for (k, names) in [["w:top", "w:top"], ["w:left", "w:start"], ["w:bottom", "w:bottom"], ["w:right", "w:end"]].iter().enumerate() {
            if let Some(r) = rule_of(b.child(names[0]).or_else(|| b.child(names[1]))) {
                g.rules[k] = Some(r);
            }
        }
    }
    if let Some(c) = shade_of(p.child("w:shd")) {
        g.shade = Some(c);
    }
}

/// The definitions of the lists of numbering.xml, by numId.
#[derive(Default)]
pub(super) struct Lists {
    pub(super) shapes: HashMap<String, Arc<ListShape>>,
    /// The level that belongs to a paragraph style (w:lvl/w:pStyle), by numId and style id.
    pub(super) styled: HashMap<(String, String), i32>,
}

impl Lists {
    pub(super) fn new(root: Option<&Node>, looks: &DocxLooks) -> Lists {
        let mut out = Lists { shapes: HashMap::new(), styled: HashMap::new() };
        let Some(root) = root else { return out };
        // Lists of one definition count together, so they share their levels, unless one has levels of its own.
        let mut shared: HashMap<String, Arc<ListShape>> = HashMap::new();
        for n in root.kids("w:num") {
            let (Some(id), Some(abs)) = (n.attr("w:numId"), n.child("w:abstractNumId").and_then(|x| x.attr("w:val"))) else { continue };
            let Some(a) = root.kids("w:abstractNum").find(|a| a.attr("w:abstractNumId") == Some(abs)) else { continue };
            // A list that only names a list style has its levels at the list that defines the style.
            let a = a
                .child("w:numStyleLink")
                .and_then(|l| l.attr("w:val"))
                .and_then(|s| root.kids("w:abstractNum").find(|o| o.child("w:styleLink").and_then(|l| l.attr("w:val")) == Some(s)))
                .unwrap_or(a);
            // Word numbers a level that the definition does not have with 1, 2, 3.
            let mut levels: Vec<ListLevel> =
                (1..=lists::MAX + 1).map(|k| ListLevel { format: "decimal".into(), text: format!("%{k}."), start: 1, ..Default::default() }).collect();
            for l in a.kids("w:lvl").chain(n.kids("w:lvlOverride").filter_map(|o| o.child("w:lvl"))) {
                let Some(k) = i32_of(l.attr("w:ilvl")).filter(|k| (0..=lists::MAX).contains(k)) else { continue };
                levels[k as usize] = level(l, looks);
                if let Some(s) = l.child("w:pStyle").and_then(|s| s.attr("w:val")) {
                    out.styled.insert((id.to_string(), s.to_lowercase()), k);
                }
            }
            // The styles List Bullet 2 to 5 have lists with one level each, and the model gives them the level of their name.
            if a.kids("w:lvl").count() == 1 && a.kids("w:lvl").all(|l| l.attr("w:ilvl") == Some("0")) {
                let one = levels[0].clone();
                for (k, l) in (1..).zip(&mut levels).skip(1) {
                    *l = ListLevel { text: if one.format == "bullet" { one.text.clone() } else { one.text.replace("%1", &format!("%{k}")) }, ..one.clone() };
                }
            }
            let shape = Arc::new(ListShape { levels });
            let own = n.kids("w:lvlOverride").any(|o| o.child("w:lvl").is_some());
            out.shapes.insert(id.to_string(), if own { shape } else { shared.entry(abs.to_string()).or_insert(shape).clone() });
        }
        out
    }
}

/// The number format of a level, also one that Word names by an example and wraps for older programs.
pub(super) fn format_of(l: &Node) -> Option<&str> {
    if let Some(f) = l.child("w:numFmt") {
        return f.attr("w:val").filter(|v| *v != "custom").or_else(|| f.attr("w:format").and_then(numerals::from_word_example)).or(Some("decimal"));
    }
    let a = l.child("mc:AlternateContent")?;
    let own = a.child("mc:Choice").and_then(|c| c.child("w:numFmt")).and_then(|f| f.attr("w:format")).and_then(numerals::from_word_example);
    own.or_else(|| a.child("mc:Fallback").and_then(|c| c.child("w:numFmt")).and_then(|f| f.attr("w:val")))
}

fn level(l: &Node, looks: &DocxLooks) -> ListLevel {
    let val = |tag: &str| l.child(tag).and_then(|n| n.attr("w:val"));
    let mut g = Geo::default();
    if let Some(p) = l.child("w:pPr") {
        add_geo(&mut g, p);
    }
    let format = format_of(l).unwrap_or("decimal").to_string();
    let raw = val("w:lvlText").unwrap_or("");
    let bullet = format == "bullet";
    let text = if bullet { bullet_mark(raw) } else { raw.to_string() };
    let r = l.child("w:rPr");
    let fmt = looks.char_look(None, r);
    ListLevel {
        left: g.left.unwrap_or(0.0),
        first: g.first.unwrap_or(0.0),
        stop: g.stops.first().map(|s| s.at),
        text,
        start: val("w:start").and_then(|v| v.trim().parse().ok()).unwrap_or(0),
        after: match val("w:suff") { Some("space") => 1, Some("nothing") => 2, _ => 0 },
        align: match val("w:lvlJc") { Some("center") => 1, Some("right") | Some("end") => 2, _ => 0 },
        // The marks of symbol fonts are read as common characters, which the font of the text has.
        font: if bullet { String::new() } else { fmt.font.unwrap_or_default() },
        size: fmt.size.unwrap_or(0.0),
        color: fmt.color.unwrap_or(0),
        bold: fmt.bold,
        italic: fmt.italic,
        legal: on(l.child("w:isLgl")),
        format,
    }
}

/// The tree of a header or footer with its page fields written as text: {PAGE} and {PAGES} in a run of their own.
pub(super) fn with_page_tokens(n: &Node) -> Node {
    fn token(instr: &str) -> Option<&'static str> {
        match trim(instr).split([' ', '\t']).next().unwrap_or("").to_uppercase().as_str() {
            "PAGE" => Some(notes::PAGE),
            "NUMPAGES" | "SECTIONPAGES" => Some(notes::PAGES),
            _ => None,
        }
    }
    fn text(t: &str) -> Node {
        Node { name: "w:t".into(), text: t.into(), ..Default::default() }
    }
    /// `field`: the instruction so far, and whether the part with the result has started.
    fn walk(n: &Node, field: &mut Vec<(String, bool, bool)>, depth: usize) -> Node {
        let mut out = Node { children: Vec::new(), order: Vec::new(), ..n.clone() };
        if depth > 300 {
            return out;
        }
        for c in &n.children {
            match c.name.as_str() {
                "w:fldChar" => match c.attr("w:fldCharType") {
                    Some("begin") => field.push((String::new(), false, false)),
                    Some("separate") => {
                        if let Some(f) = field.last_mut() {
                            f.1 = true;
                            if let Some(t) = token(&f.0) {
                                f.2 = true;
                                out.children.push(text(t));
                            }
                        }
                    }
                    Some("end") => {
                        // A field without a result part still shows its number.
                        if let Some((i, false, _)) = field.pop() {
                            out.children.extend(token(&i).map(text));
                        }
                    }
                    _ => {}
                },
                "w:instrText" => {
                    if let Some(f) = field.last_mut() {
                        f.0.push_str(&c.text);
                    }
                }
                "w:fldSimple" => match token(c.attr("w:instr").unwrap_or("")) {
                    Some(t) => {
                        let mut r = Node { name: "w:r".into(), ..Default::default() };
                        r.children.extend(c.child("w:r").and_then(|r| r.child("w:rPr")).cloned());
                        r.children.push(text(t));
                        out.children.push(r);
                    }
                    None => out.children.push(walk(c, field, depth + 1)),
                },
                // The number that was there when the file was saved.
                "w:t" | "w:tab" if field.last().is_some_and(|f| f.2) => {}
                // A drawing goes back into the file as it is.
                "w:drawing" | "w:pict" | "w:object" => out.children.push(c.clone()),
                _ => out.children.push(walk(c, field, depth + 1)),
            }
        }
        out
    }
    walk(n, &mut Vec::new(), 0)
}

/// The picture of a w:drawing or w:pict in a header: in the line of text, or on the page.
pub(super) enum Shown {
    Line(Inline),
    Page(Float),
}

pub(super) fn shown_picture(n: &Node, picture: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Shown> {
    const EMU: f32 = 12_700.0;
    if let Some(d) = n.all("wp:inline").into_iter().chain(n.all("wp:anchor")).next() {
        let blip = d.all("a:blip").into_iter().next()?;
        let mut pic = Image::from_raw(picture(blip.attr("r:embed")?)?, 1.0)?;
        if let Some(sr) = d.all("a:srcRect").into_iter().next() {
            let f = |a: &str| (f32_of(sr.attr(a)).unwrap_or(0.0) / 100_000.0).clamp(0.0, 0.9);
            (pic.crop_l, pic.crop_t, pic.crop_r, pic.crop_b) = (f("l"), f("t"), f("r"), f("b"));
        }
        let size = |a: &str| d.child("wp:extent").and_then(|e| f32_of(e.attr(a))).map(|v| (v / EMU).clamp(0.5, 4000.0));
        let (w, h) = (size("cx")?, size("cy")?);
        if d.name == "wp:inline" {
            return Some(Shown::Line(Inline { pic, w, h }));
        }
        let spot = |tag: &str| -> Spot {
            let Some(p) = d.child(tag) else { return Spot::default() };
            Spot {
                from: match p.attr("relativeFrom") {
                    Some("page") => 0,
                    Some("margin" | "leftMargin" | "topMargin") => 1,
                    _ => 2,
                },
                by: p.child("wp:posOffset").and_then(|v| v.text.trim().parse::<f32>().ok()).unwrap_or(0.0) / EMU,
                align: match p.child("wp:align").map(|a| a.text.trim()) {
                    Some("left" | "top" | "inside") => 1,
                    Some("center") => 2,
                    Some("right" | "bottom" | "outside") => 3,
                    _ => 0,
                },
            }
        };
        return Some(Shown::Page(Float { pic, w, h, x: spot("wp:positionH"), y: spot("wp:positionV"), behind: d.attr("behindDoc") == Some("1") }));
    }
    // The older form: a shape with its size as a style.
    let im = n.all("v:imagedata").into_iter().next()?;
    let style = n.all("v:shape").into_iter().next()?.attr("style")?.to_string();
    let pic = Image::from_raw(picture(im.attr("r:id")?)?, 1.0)?;
    let (w, h) = (style_len(&style, "width")?.clamp(0.5, 4000.0), style_len(&style, "height")?.clamp(0.5, 4000.0));
    let value = |k: &str| style.split(';').filter_map(|p| p.split_once(':')).find(|(n, _)| n.trim() == k).map(|p| p.1.trim());
    if value("position") != Some("absolute") {
        return Some(Shown::Line(Inline { pic, w, h }));
    }
    let wrap = n.all_local("wrap");
    let spot = |k: &str, side: &str, anchor: &str| Spot {
        from: match value(&format!("mso-position-{k}-relative")).or_else(|| wrap.first().and_then(|w| w.attr(anchor))) {
            Some("page") => 0,
            Some("margin" | "left-margin-area" | "top-margin-area") => 1,
            _ => 2,
        },
        by: style_len(&style, side).unwrap_or(0.0),
        align: match value(&format!("mso-position-{k}")) { Some("left" | "top" | "inside") => 1, Some("center") => 2, Some("right" | "bottom" | "outside") => 3, _ => 0 },
    };
    let behind = value("z-index").is_some_and(|z| z.starts_with('-'));
    Some(Shown::Page(Float { pic, w, h, x: spot("horizontal", "margin-left", "anchorx"), y: spot("vertical", "margin-top", "anchory"), behind }))
}

/// What the style of a table gives to one cell.
#[derive(Default)]
pub(super) struct CellStyle {
    pub(super) edges: [Option<Edge>; 4],
    pub(super) shade: Option<i32>,
    pub(super) run: RunFmt,
}

/// A table style with the styles it is based on, the oldest first.
pub(super) struct TableStyle<'a> {
    chain: Vec<&'a Node>,
    /// The parts of the style that the table uses: first row, last row, first column, last column, no row bands, no column bands.
    look: [bool; 6],
}

impl<'a> TableStyle<'a> {
    pub(super) fn of(looks: &'a DocxLooks, tbl_pr: Option<&Node>) -> TableStyle<'a> {
        let mut chain = Vec::new();
        let mut cur = tbl_pr.and_then(|p| p.child("w:tblStyle")).and_then(|n| n.attr("w:val")).and_then(|id| looks.table_style(id)).or_else(|| looks.default_table());
        while let (Some(s), true) = (cur, chain.len() < 12) {
            chain.insert(0, s);
            cur = s.child("w:basedOn").and_then(|n| n.attr("w:val")).and_then(|id| looks.table_style(id));
        }
        let l = tbl_pr.and_then(|p| p.child("w:tblLook"));
        let bits = l.and_then(|l| l.attr("w:val")).and_then(|v| i32::from_str_radix(v, 16).ok()).unwrap_or(0x04A0);
        let flag = |name: &str, bit: i32| match l.and_then(|l| l.attr(name)) { Some(v) => matches!(v, "1" | "true" | "on"), None => bits & bit != 0 };
        TableStyle { chain, look: [flag("w:firstRow", 0x20), flag("w:lastRow", 0x40), flag("w:firstColumn", 0x80), flag("w:lastColumn", 0x100), flag("w:noHBand", 0x200), flag("w:noVBand", 0x400)] }
    }

    /// An element of the style's own w:tblPr, the newest style first.
    pub(super) fn table_prop(&self, tag: &str) -> Option<&'a Node> {
        self.chain.iter().rev().find_map(|s| s.child("w:tblPr")?.child(tag))
    }

    /// The paragraph settings of the style.
    pub(super) fn paras(&self) -> impl Iterator<Item = &'a Node> + '_ {
        self.chain.iter().filter_map(|s| s.child("w:pPr"))
    }

    pub(super) fn cell(&self, looks: &DocxLooks, r: usize, c: usize, span: (usize, usize), size: (usize, usize)) -> CellStyle {
        let [first_row, last_row, first_col, last_col, no_h, no_v] = self.look;
        let (last_r, last_c) = (r + span.0 >= size.0, c + span.1 >= size.1);
        let mut parts: Vec<&str> = vec!["wholeTable"];
        let (br, bc) = (r.checked_sub(usize::from(first_row)), c.checked_sub(usize::from(first_col)));
        if let (Some(k), false) = (bc, no_v) {
            parts.push(if k % 2 == 0 { "band1Vert" } else { "band2Vert" });
        }
        if let (Some(k), false) = (br, no_h) {
            parts.push(if k % 2 == 0 { "band1Horz" } else { "band2Horz" });
        }
        if last_col && last_c { parts.push("lastCol"); }
        if first_col && c == 0 { parts.push("firstCol"); }
        if last_row && last_r && size.0 > 1 { parts.push("lastRow"); }
        if first_row && r == 0 { parts.push("firstRow"); }
        let mut out = CellStyle::default();
        for part in parts {
            for s in &self.chain {
                let boxes: Vec<&Node> = if part == "wholeTable" { vec![s] } else { s.kids("w:tblStylePr").filter(|p| p.attr("w:type") == Some(part)).collect() };
                for b in boxes {
                    let tc = b.child("w:tcPr");
                    if let Some(v) = shade_of(tc.and_then(|t| t.child("w:shd"))) {
                        out.shade = Some(v);
                    }
                    if part != "wholeTable" {
                        // The lines of a part go around the part; its inside lines go between its own cells.
                        let whole_row = matches!(part, "firstRow" | "lastRow" | "band1Horz" | "band2Horz");
                        let sides = |k: usize| -> &[&str] {
                            match (k, whole_row) {
                                (0, _) => &["w:top"],
                                (2, _) => &["w:bottom"],
                                (1, true) if c > 0 => &["w:insideV"],
                                (3, true) if !last_c => &["w:insideV"],
                                (1, _) => &["w:left", "w:start"],
                                _ => &["w:right", "w:end"],
                            }
                        };
                        for borders in [b.child("w:tblPr").and_then(|t| t.child("w:tblBorders")), tc.and_then(|t| t.child("w:tcBorders"))].into_iter().flatten() {
                            for (k, e) in out.edges.iter_mut().enumerate() {
                                if let Some(v) = sides(k).iter().find_map(|t| edge_of(borders.child(t))) {
                                    *e = Some(v);
                                }
                            }
                        }
                    }
                    let f = looks.char_look(None, b.child("w:rPr"));
                    let o = &mut out.run;
                    o.bold = f.bold.or(o.bold);
                    o.italic = f.italic.or(o.italic);
                    o.color = f.color.or(o.color);
                    o.size = f.size.or(o.size);
                }
            }
        }
        out
    }
}

/// Cell margins of a w:tblCellMar or w:tcMar element over `from`: top, left, bottom, right in points.
pub(super) fn margins(n: Option<&Node>, from: [f32; 4]) -> [f32; 4] {
    let mut out = from;
    let Some(n) = n else { return out };
    for (k, names) in [["w:top", "w:top"], ["w:left", "w:start"], ["w:bottom", "w:bottom"], ["w:right", "w:end"]].iter().enumerate() {
        if let Some(v) = n.child(names[0]).or_else(|| n.child(names[1])).filter(|m| !matches!(m.attr("w:type"), Some("nil"))).and_then(|m| f32_of(m.attr("w:w"))) {
            out[k] = (v / 20.0).clamp(0.0, 200.0);
        }
    }
    out
}
