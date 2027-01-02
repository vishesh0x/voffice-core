//! Where the file puts text: indents, tab stops, lines, list levels, table styles and cell space ([`crate::doc::geo`]).
use super::*;
use super::read::{gap, spans_of};
use crate::doc::numerals;
use crate::doc::geo::{Geo, LineRule, ListLevel, ListShape, Rule, Spot, Stop, StopKind, TextFrame};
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
    let kind = match v {
        "double" | "triple" | "thinThickSmallGap" | "thickThinSmallGap" => 1,
        "dashed" | "dashSmallGap" | "dotDash" | "dotDotDash" => 2,
        "dotted" => 3,
        _ => 0,
    };
    // The size is that of one of the two lines, which have a gap of that size between them. A thin line beside a thick one has less.
    let one = (sz / 8.0).clamp(0.25, 12.0);
    Some(Rule {
        width: if sz <= 0.0 { 0.0 } else if kind != 1 { one } else if v == "double" || v == "triple" { one * 3.0 } else { one + 1.5 },
        color: n.attr("w:color").map(hex_color).unwrap_or(0),
        space: f32_of(n.attr("w:space")).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(0.0, 31.0),
        kind,
    })
}

/// The lines around the page, from a w:pgBorders.
pub(super) fn page_borders(n: &Node) -> Option<std::sync::Arc<crate::doc::PageBorders>> {
    let side = |t: &str, other: &str| rule_of(n.child(t).or_else(|| n.child(other))).unwrap_or_default();
    crate::doc::PageBorders::of(
        [side("w:top", ""), side("w:left", "w:start"), side("w:bottom", ""), side("w:right", "w:end")],
        n.attr("w:offsetFrom") == Some("page"),
        match n.attr("w:display") { Some("firstPage") => 1, Some("notFirstPage") => 2, _ => 0 },
        n.attr("w:zOrder") == Some("back"),
    )
}

pub(super) fn edge_of(n: Option<&Node>) -> Option<Edge> {
    rule_of(n).map(|r| Edge { width: r.each().min(6.0), color: r.color })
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

/// A w:pPr with the indents in points where it has them only in letters, and the spaces where it has them only in lines: a letter is
/// as wide as the size of the text, and a line is 12 points.
pub(super) fn measured(p: &Node, size: f32) -> std::borrow::Cow<'_, Node> {
    const ALL: [(&str, [&str; 2], &str); 6] = [
        ("w:ind", ["w:left", "w:start"], "w:leftChars"),
        ("w:ind", ["w:right", "w:end"], "w:rightChars"),
        ("w:ind", ["w:firstLine", "w:hanging"], "w:firstLineChars"),
        ("w:ind", ["w:hanging", "w:firstLine"], "w:hangingChars"),
        ("w:spacing", ["w:before", "w:before"], "w:beforeLines"),
        ("w:spacing", ["w:after", "w:after"], "w:afterLines"),
    ];
    let mut out = std::borrow::Cow::Borrowed(p);
    for (tag, names, count) in ALL {
        let Some(k) = p.children.iter().position(|c| c.name == tag) else { continue };
        let n = &p.children[k];
        let value = f32_of(n.attr(count)).or_else(|| f32_of(n.attr(&count.replace("left", "start").replace("right", "end")))).filter(|v| *v != 0.0);
        if let (Some(v), None, None) = (value, n.attr(names[0]), n.attr(names[1])) {
            let unit = if tag == "w:ind" { size * 20.0 } else { 240.0 };
            let v = (v / 100.0 * unit).round().clamp(-30_000.0, 30_000.0).to_string();
            out.to_mut().children[k].set_attr(names[0], Some(&v));
        }
    }
    out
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
    if let Some(v) = on_opt(p.child("w:contextualSpacing")) {
        g.tight = Some(v);
    }
    if let Some(v) = on_opt(p.child("w:snapToGrid")) {
        g.on_grid = Some(v);
    }
    if let Some(sp) = p.child("w:spacing") {
        for (k, name) in ["w:beforeAutospacing", "w:afterAutospacing"].into_iter().enumerate() {
            g.auto[k] = sp.attr(name).map(|v| !matches!(v, "0" | "false" | "off")).or(g.auto[k]);
        }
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
    if let Some(v) = on_opt(p.child("w:bidi")) {
        g.rtl = Some(v);
    }
    if let Some(f) = p.child("w:framePr") {
        g.frame = frame_over(g.frame, f);
    }
}

/// A frame with what an element says on top of that of the style.
pub(super) fn frame_over(base: Option<TextFrame>, f: &Node) -> Option<TextFrame> {
    if matches!(f.attr("w:dropCap"), Some("drop" | "margin")) {
        return base;
    }
    // Word leaves out the column and the margin.
    let b = base.unwrap_or(TextFrame { x: Spot { from: 2, ..Spot::default() }, y: Spot { from: 1, ..Spot::default() }, ..TextFrame::default() });
    let tw = |a: &str| f32_of(f.attr(a)).map(|v| v.clamp(-40_000.0, 40_000.0) / 20.0);
    let spot = |old: Spot, names: [&str; 3]| {
        let s = spot_of(f, names, old.from);
        if f.attr(names[1]).is_some() || f.attr(names[2]).is_some() { s } else { Spot { from: s.from, ..old } }
    };
    Some(TextFrame {
        w: tw("w:w").unwrap_or(b.w).max(0.0),
        h: tw("w:h").unwrap_or(b.h).max(0.0),
        exact: f.attr("w:hRule").map_or(b.exact, |r| r == "exact"),
        x: spot(b.x, ["w:hAnchor", "w:x", "w:xAlign"]),
        y: spot(b.y, ["w:vAnchor", "w:y", "w:yAlign"]),
        gap: (tw("w:hSpace").unwrap_or(b.gap.0).max(0.0), tw("w:vSpace").unwrap_or(b.gap.1).max(0.0)),
        alone: f.attr("w:wrap").map_or(b.alone, |w| matches!(w, "notBeside" | "none")),
    })
}

/// A place that three attributes give: from what, how far, and the side.
pub(super) fn spot_of(n: &Node, [from, by, side]: [&str; 3], usual: u8) -> Spot {
    Spot {
        from: match n.attr(from) {
            Some("page") => 0,
            Some("margin") => 1,
            Some("text") => 2,
            _ => usual,
        },
        by: f32_of(n.attr(by)).unwrap_or(0.0).clamp(-40_000.0, 40_000.0) / 20.0,
        align: match n.attr(side) {
            Some("left" | "top" | "inside") => 1,
            Some("center") => 2,
            Some("right" | "bottom" | "outside") => 3,
            _ => 0,
        },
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
    // The round letter of Courier is a mark of its own.
    let letter = raw == "o" && l.child("w:rPr").and_then(|r| r.child("w:rFonts")).and_then(|f| f.attr("w:ascii")).is_some_and(|f| f.starts_with("Courier"));
    let text = if bullet && letter { "o".into() } else if bullet { bullet_mark(raw) } else { raw.to_string() };
    let r = l.child("w:rPr");
    let fmt = looks.char_look(None, r);
    ListLevel {
        gap: 0.0,
        left: g.left.unwrap_or(0.0),
        first: g.first.unwrap_or(0.0),
        stop: g.stops.first().map(|s| s.at),
        text,
        start: val("w:start").and_then(|v| v.trim().parse().ok()).unwrap_or(0),
        after: match val("w:suff") { Some("space") => 1, Some("nothing") => 2, _ => 0 },
        align: match val("w:lvlJc") { Some("center") => 1, Some("right") | Some("end") => 2, _ => 0 },
        // The marks of symbol fonts are read as common characters, which the font of the text has.
        font: if bullet && !letter { String::new() } else { fmt.font.unwrap_or_default() },
        size: fmt.size.unwrap_or(0.0),
        color: fmt.color.unwrap_or(0),
        bold: fmt.bold,
        italic: fmt.italic,
        legal: on(l.child("w:isLgl")),
        format,
    }
}

/// The tree of a header or footer with its simple page fields written as text: {PAGE} and {PAGES} in a run of their own.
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
    fn walk(n: &Node, depth: usize) -> Node {
        let mut out = Node { children: Vec::new(), order: Vec::new(), ..n.clone() };
        if depth > 300 {
            return out;
        }
        for c in &n.children {
            match c.name.as_str() {
                "w:fldSimple" => match token(c.attr("w:instr").unwrap_or("")) {
                    Some(t) => {
                        let mut r = Node { name: "w:r".into(), ..Default::default() };
                        r.children.extend(c.child("w:r").and_then(|r| r.child("w:rPr")).cloned());
                        r.children.push(text(t));
                        out.children.push(r);
                    }
                    None => out.children.push(walk(c, depth + 1)),
                },
                // A drawing goes back into the file as it is.
                "w:drawing" | "w:pict" | "w:object" => {
                    let mut c = c.clone();
                    looks_in(&mut c, 0);
                    out.children.push(c);
                }
                _ => out.children.push(walk(c, depth + 1)),
            }
        }
        give_looks(&mut out.children);
        out
    }
    fn looks_in(n: &mut Node, depth: usize) {
        if depth < 300 {
            give_looks(&mut n.children);
            n.children.iter_mut().for_each(|c| looks_in(c, depth + 1));
        }
    }
    /// A number of a page is written where the field ends its instruction. It looks as the number that the file has saved there,
    /// or as the instruction when there is none.
    fn give_looks(runs: &mut [Node]) {
        fn mark<'a>(n: &'a Node, kind: &str) -> Option<&'a Node> {
            n.children.iter().find(|c| c.name == "w:fldChar" && c.attr("w:fldCharType") == Some(kind))
        }
        let mut i = 0;
        while i < runs.len() {
            if mark(&runs[i], "begin").is_none() || mark(&runs[i], "end").is_some() {
                i += 1;
                continue;
            }
            // A field with a field in it is not one of these.
            let Some(end) = (i + 1..runs.len()).find(|&k| mark(&runs[k], "end").is_some() || mark(&runs[k], "begin").is_some()).filter(|&k| mark(&runs[k], "begin").is_none()) else {
                i += 1;
                continue;
            };
            let codes = (i..end).filter(|&k| runs[k].child("w:instrText").is_some());
            let instr: String = codes.clone().filter_map(|k| runs[k].child("w:instrText")).map(|n| n.text.as_str()).collect();
            if token(&instr).is_some() {
                let shown = (i..end).find(|&k| mark(&runs[k], "separate").is_some());
                let of = shown.and_then(|s| (s..end).find(|&k| runs[k].child("w:t").is_some())).or(codes.clone().next());
                let look = of.and_then(|k| runs[k].child("w:rPr")).cloned();
                let to = &mut runs[shown.unwrap_or(end)];
                to.children.retain(|c| c.name != "w:rPr");
                to.children.splice(0..0, look);
            }
            i = end;
        }
    }
    walk(n, 0)
}

/// What the style of a table gives to one cell.
#[derive(Default)]
pub(super) struct CellStyle<'a> {
    pub(super) edges: [Option<Edge>; 4],
    pub(super) shade: Option<i32>,
    pub(super) run: RunFmt,
    /// The paragraph settings, the strongest last.
    pub(super) paras: Vec<&'a Node>,
    /// The boxes with cell margins, the strongest last.
    pub(super) pads: Vec<&'a Node>,
    pub(super) v_align: i32,
    pub(super) align: Option<i32>,
}

/// A table style with the styles it is based on, the oldest first.
pub(super) struct TableStyle<'a> {
    chain: Vec<&'a Node>,
    /// The parts of the style that the table uses: first row, last row, first column, last column, no row bands, no column bands.
    look: [bool; 6],
    /// How many rows and columns a band has.
    bands: [usize; 2],
    /// The size of the table, and how many of its first rows are header rows.
    size: (usize, usize),
    heads: usize,
    /// The cells of one kind get the same from the style.
    seen: HashMap<(u16, u32), Arc<CellStyle<'a>>>,
}

/// Where a cell is in a part of a table: at its top, left, bottom and right side.
type Sides = [bool; 4];

/// The value of a w:vAlign element: 0 at the top, 1 in the middle, 2 at the bottom.
pub(super) fn v_align_of(tc: Option<&Node>) -> Option<i32> {
    Some(match tc?.child("w:vAlign")?.attr("w:val")? {
        "center" => 1,
        "bottom" => 2,
        _ => 0,
    })
}

impl<'a> TableStyle<'a> {
    pub(super) fn of(looks: &'a DocxLooks, tbl_pr: Option<&Node>, trs: &[&Node]) -> TableStyle<'a> {
        let mut chain = Vec::new();
        let mut cur = tbl_pr.and_then(|p| p.child("w:tblStyle")).and_then(|n| n.attr("w:val")).and_then(|id| looks.table_style(id)).or_else(|| looks.default_table());
        while let (Some(s), true) = (cur, chain.len() < 12) {
            chain.insert(0, s);
            cur = s.child("w:basedOn").and_then(|n| n.attr("w:val")).and_then(|id| looks.table_style(id));
        }
        let l = tbl_pr.and_then(|p| p.child("w:tblLook"));
        let bits = l.and_then(|l| l.attr("w:val")).and_then(|v| i32::from_str_radix(v, 16).ok()).unwrap_or(0x04A0);
        let flag = |name: &str, bit: i32| match l.and_then(|l| l.attr(name)) { Some(v) => matches!(v, "1" | "true" | "on"), None => bits & bit != 0 };
        let look = [flag("w:firstRow", 0x20), flag("w:lastRow", 0x40), flag("w:firstColumn", 0x80), flag("w:lastColumn", 0x100), flag("w:noHBand", 0x200), flag("w:noVBand", 0x400)];
        let cols = trs.iter().map(|tr| gap(tr, "w:gridBefore") + spans_of(tr).iter().map(|(_, n)| n).sum::<usize>() + gap(tr, "w:gridAfter")).max().unwrap_or(0);
        // Every row that repeats on each page is a header row for the style too.
        let heads = trs.iter().take_while(|tr| on(tr.child("w:trPr").and_then(|x| x.child("w:tblHeader")))).count();
        let heads = if look[0] { heads.max(1) } else { 0 };
        let mut out = TableStyle { chain, look, bands: [1; 2], size: (trs.len(), cols), heads, seen: HashMap::new() };
        for (k, tag) in ["w:tblStyleRowBandSize", "w:tblStyleColBandSize"].iter().enumerate() {
            let n = tbl_pr.and_then(|p| p.child(tag)).or_else(|| out.table_prop(tag)).and_then(|n| n.attr("w:val")).and_then(|v| v.parse().ok());
            out.bands[k] = n.unwrap_or(1).clamp(1, 10_000);
        }
        out
    }

    /// An element of the style's own w:tblPr, the newest style first.
    pub(super) fn table_prop(&self, tag: &str) -> Option<&'a Node> {
        self.chain.iter().rev().find_map(|s| s.child("w:tblPr")?.child(tag))
    }

    /// The parts of the style that a cell belongs to, the strongest last, and its place in each.
    fn parts(&self, r: usize, c: usize, wide: usize) -> Vec<(&'static str, Sides)> {
        let [_, last_row, first_col, last_col, no_h, no_v] = self.look;
        let end = |at: usize, size: usize| at + 1 >= size;
        let (top, bottom, left, right) = (r == 0, end(r, self.size.0), c == 0, end(c + wide - 1, self.size.1));
        let mut parts = vec![("wholeTable", [top, left, bottom, right])];
        let foot = last_row && bottom && self.size.0 > 1 && r >= self.heads;
        // The bands start after the header rows and the first column. The last row and column cut them off.
        let (rows, cols) = (self.size.0 - usize::from(last_row && self.size.0 > 1).min(self.size.0), self.size.1.saturating_sub(usize::from(last_col)));
        if let (Some(k), false) = (c.checked_sub(usize::from(first_col)), no_v) {
            let n = self.bands[1];
            let sides = [r == self.heads, k % n == 0, end(r, rows), (k + wide) % n == 0 || end(c + wide - 1, cols)];
            parts.push((if k / n % 2 == 0 { "band1Vert" } else { "band2Vert" }, sides));
        }
        if let (Some(k), false) = (r.checked_sub(self.heads), no_h) {
            let n = self.bands[0];
            let sides = [k % n == 0, left, (k + 1) % n == 0 || end(r, rows), right];
            parts.push((if k / n % 2 == 0 { "band1Horz" } else { "band2Horz" }, sides));
        }
        let (at_first, at_last) = (first_col && left, last_col && right);
        if at_last { parts.push(("lastCol", [top, true, bottom, true])); }
        if at_first { parts.push(("firstCol", [top, true, bottom, true])); }
        if foot { parts.push(("lastRow", [true, left, true, right])); }
        if r < self.heads { parts.push(("firstRow", [top, left, r + 1 == self.heads, right])); }
        for (is, name) in [(r < self.heads && at_last, "neCell"), (r < self.heads && at_first, "nwCell"), (foot && at_last, "seCell"), (foot && at_first, "swCell")] {
            if is { parts.push((name, [true; 4])); }
        }
        parts
    }

    /// What the cell at a row and a column gets, which goes over `wide` columns.
    pub(super) fn cell(&mut self, looks: &DocxLooks, r: usize, c: usize, wide: usize) -> Arc<CellStyle<'a>> {
        const NAMES: [&str; 13] = ["wholeTable", "band1Vert", "band2Vert", "band1Horz", "band2Horz", "lastCol", "firstCol", "lastRow", "firstRow", "neCell", "nwCell", "seCell", "swCell"];
        let parts = self.parts(r, c, wide.max(1));
        let kind = parts.iter().fold(0u16, |k, (n, _)| k | 1 << NAMES.iter().position(|x| x == n).unwrap_or(15));
        let sides = parts.iter().fold(0u32, |k, (_, s)| s.iter().fold(k, |k, e| k << 1 | u32::from(*e)));
        let key = (kind, sides);
        if let Some(v) = self.seen.get(&key) {
            return v.clone();
        }
        let out = Arc::new(self.make(looks, &parts));
        self.seen.insert(key, out.clone());
        out
    }

    fn make(&self, looks: &DocxLooks, parts: &[(&'static str, Sides)]) -> CellStyle<'a> {
        let mut out = CellStyle::default();
        for (part, at) in parts {
            for s in &self.chain {
                // The style itself holds for all cells. The lines and margins of its own table are read with the table.
                let whole = (*part == "wholeTable").then_some(*s);
                for b in whole.into_iter().chain(s.kids("w:tblStylePr").filter(|p| p.attr("w:type") == Some(part))) {
                    let tc = b.child("w:tcPr");
                    if let Some(v) = shade_of(tc.and_then(|t| t.child("w:shd"))) {
                        out.shade = Some(v);
                    }
                    if let Some(v) = v_align_of(tc) {
                        out.v_align = v;
                    }
                    let table = b.child("w:tblPr").filter(|_| b.name == "w:tblStylePr");
                    // The lines of a part go around the part; its inside lines go between its own cells.
                    for borders in [table.and_then(|t| t.child("w:tblBorders")), tc.and_then(|t| t.child("w:tcBorders"))].into_iter().flatten() {
                        for (k, e) in out.edges.iter_mut().enumerate() {
                            let outer: [&[&str]; 4] = [&["w:top"], &["w:left", "w:start"], &["w:bottom"], &["w:right", "w:end"]];
                            let names = if at[k] { outer[k] } else if k % 2 == 0 { &["w:insideH"] } else { &["w:insideV"] };
                            if let Some(v) = names.iter().find_map(|t| edge_of(borders.child(t))) {
                                *e = Some(v);
                            }
                        }
                    }
                    out.pads.extend([table.and_then(|t| t.child("w:tblCellMar")), tc.and_then(|t| t.child("w:tcMar"))].into_iter().flatten());
                    if let Some(p) = b.child("w:pPr") {
                        out.align = p.child("w:jc").and_then(|n| n.attr("w:val")).map(jc).or(out.align);
                        out.paras.push(p);
                    }
                    if let Some(f) = b.child("w:rPr") {
                        looks.add_fmt(&mut out.run, f);
                    }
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
