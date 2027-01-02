//! Writes what [`crate::doc::geo`] holds as OpenDocument: margins, tab stops, lines, list styles, cells and complete headers.
use super::shapes::beside;
use super::*;
use crate::doc::geo::{self, DropCap, HfBody, Inline, LineRule, ListLevel, ListShape, Place, Spot, StopKind};
use crate::doc::{numerals, Edge};
use std::sync::Arc;

const SIDES: [&str; 4] = ["top", "left", "bottom", "right"];
const KINDS: [&str; 4] = ["solid", "double", "dashed", "dotted"];

fn line_xml(width: f32, kind: u8, color: i32) -> String {
    format!("{} {} {}", n_pt(width), KINDS[usize::from(kind.min(3))], c_hex(color))
}

/// Which settings some style of the document has: a style that has none of them then says so, because it would take them from its
/// parent.
#[derive(Default, Clone, Copy)]
pub(super) struct Used {
    margins: bool,
    stops: bool,
    rules: bool,
    shade: bool,
}

impl Used {
    pub(super) fn of(looks: &Looks) -> Used {
        let mut u = Used::default();
        for g in looks.by_style.iter().map(|(_, l)| l).chain(looks.by_id.iter().map(|(_, l)| l)).filter_map(|l| l.geo.as_ref()) {
            u.margins |= [g.left, g.right, g.first].iter().flatten().any(|v| *v != 0.0);
            u.stops |= !g.stops.is_empty();
            u.rules |= g.rules.iter().flatten().any(|r| r.width > 0.0);
            u.shade |= g.shade.is_some_and(|c| c != 0);
        }
        u
    }
}

/// How the margins of a paragraph are written.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Margins {
    Own,
    /// The level of the list gives them.
    OfList,
}

/// style:paragraph-properties with everything about the place of a paragraph.
/// The lines around a page as attributes of its layout, and the margins that are left. `text`: from the edges of the paper to the text or
/// the header (top, left, bottom, right).
pub(super) fn page_rules_xml(pg: &crate::doc::PageSetup, text: [f32; 4]) -> (String, [f32; 4]) {
    let (mut sb, mut margins) = (String::new(), text);
    let Some(b) = pg.borders.as_deref() else { return (sb, margins) };
    let edges = [pg.top, pg.left, pg.bottom, pg.right];
    for (k, name) in SIDES.iter().enumerate() {
        let s = b.sides[k];
        if s.width <= 0.0 {
            continue;
        }
        let margin = (if b.of_sheet { s.space } else { edges[k] - s.space - s.width }).clamp(0.0, (text[k] - s.width).max(0.0));
        margins[k] = margin;
        sb.push_str(&format!(" fo:border-{name}=\"{}\" fo:padding-{name}=\"{}\"", line_xml(s.width, s.kind, s.color), n_pt((text[k] - margin - s.width).max(0.0))));
    }
    (sb, margins)
}

/// The columns of a page.
pub(super) fn columns_xml(pg: &crate::doc::PageSetup) -> String {
    let all = pg.columns();
    if all.len() < 2 {
        return String::new();
    }
    let line = if pg.column_line() { "<style:column-sep style:width=\"0.5pt\" style:color=\"#000000\" style:height=\"100%\" style:style=\"solid\" style:vertical-align=\"top\"/>" } else { "" };
    if pg.own_columns().is_none_or(|c| c.each.is_empty()) {
        let head = format!("<style:columns fo:column-count=\"{}\" fo:column-gap=\"{}\"", all.len(), n_pt(all[0][1]));
        return if line.is_empty() { head + "/>" } else { format!("{head}>{line}</style:columns>") };
    }
    let mut sb = format!("<style:columns fo:column-count=\"{}\">{line}", all.len());
    for (k, [w, gap]) in all.iter().enumerate() {
        let (before, after) = (if k > 0 { all[k - 1][1] / 2.0 } else { 0.0 }, gap / 2.0);
        sb.push_str(&format!("<style:column style:rel-width=\"{}*\" fo:start-indent=\"{}\" fo:end-indent=\"{}\"/>", kt::round((w + before + after) * 20.0), n_pt(before), n_pt(after)));
    }
    sb + "</style:columns>"
}

/// The break before a paragraph or a table.
pub(super) fn break_xml(p: &Para) -> &'static str {
    match (p.page_break, p.col_break) {
        (true, true) => " fo:break-before=\"column\"",
        (true, false) => " fo:break-before=\"page\"",
        _ => "",
    }
}

pub(super) fn para_props(l: &Look, at: &Place, align: i32, (before, after): (f32, f32), margins: Margins, used: Used, before_it: &str, drop: Option<DropCap>) -> String {
    let mut sb = format!("<style:paragraph-properties fo:margin-top=\"{}\" fo:margin-bottom=\"{}\"", n_pt(before), n_pt(after));
    match at.line {
        Some(LineRule::Exact(v)) => sb.push_str(&format!(" fo:line-height=\"{}\"", n_pt(v))),
        Some(LineRule::AtLeast(v)) => sb.push_str(&format!(" style:line-height-at-least=\"{}\"", n_pt(v))),
        None => sb.push_str(&format!(" fo:line-height=\"{}%\"", kt::round(at.spacing * 100.0))),
    }
    sb.push_str(&format!(" fo:text-align=\"{}\" style:contextual-spacing=\"{}\"", ["start", "center", "end", "justify"][super::place::logical(align.clamp(0, 3), at.rtl == Some(true)) as usize], l.contextual));
    if let Some(v) = at.rtl {
        sb.push_str(if v { " style:writing-mode=\"rl-tb\"" } else { " style:writing-mode=\"lr-tb\"" });
    }
    let lined = at.rules.iter().any(|r| r.width > 0.0);
    let room = |k: usize| if at.rules[k].width > 0.0 { at.rules[k].width + at.rules[k].space } else { 0.0 };
    if margins == Margins::Own {
        // The lines at the sides stand inside the margins.
        for (name, v) in [("fo:margin-left", at.left - room(geo::LEFT)), ("fo:margin-right", at.right - room(geo::RIGHT)), ("fo:text-indent", at.first)] {
            if v != 0.0 || used.margins || lined {
                sb.push_str(&format!(" {name}=\"{}\"", n_pt(v)));
            }
        }
    }
    if lined || used.rules {
        for (r, side) in at.rules.iter().zip(SIDES) {
            if r.width > 0.0 {
                sb.push_str(&format!(" fo:border-{side}=\"{}\" fo:padding-{side}=\"{}\"", line_xml(r.width, r.kind, r.color), n_pt(r.space)));
            } else {
                sb.push_str(&format!(" fo:border-{side}=\"none\" fo:padding-{side}=\"0pt\""));
            }
        }
    } else if l.rule_below != 0 {
        sb.push_str(&format!(" fo:border-bottom=\"0.75pt solid {}\" fo:padding-bottom=\"4pt\"", c_hex(l.rule_below)));
    }
    if at.shade != 0 {
        sb.push_str(&format!(" fo:background-color=\"{}\"", c_hex(at.shade)));
    } else if used.shade {
        sb.push_str(" fo:background-color=\"transparent\"");
    }
    sb.push_str(before_it);
    let mut inner = String::new();
    if !at.stops.is_empty() {
        inner.push_str("<style:tab-stops>");
        for s in &at.stops {
            let kind = match s.kind { StopKind::Centre => " style:type=\"center\"", StopKind::Right => " style:type=\"right\"", StopKind::Decimal => " style:type=\"char\" style:char=\".\"", _ => "" };
            let lead = match s.lead {
                Some(c) => format!(" style:leader-style=\"{}\" style:leader-text=\"{c}\"", match c { '-' => "dash", '_' => "solid", _ => "dotted" }),
                None => String::new(),
            };
            inner.push_str(&format!("<style:tab-stop style:position=\"{}\"{kind}{lead}/>", n_pt(s.at)));
        }
        inner.push_str("</style:tab-stops>");
    } else if used.stops {
        inner.push_str("<style:tab-stops/>");
    }
    if let Some(d) = drop {
        let gap = if d.gap > 0.0 { n_pt(d.gap) } else { "0.08in".into() };
        let length = if d.letters == 0 { "word".into() } else { d.letters.to_string() };
        inner.push_str(&format!("<style:drop-cap style:length=\"{length}\" style:lines=\"{}\" style:distance=\"{gap}\"/>", d.lines));
    }
    if inner.is_empty() {
        sb.push_str("/>");
    } else {
        sb.push_str(&format!(">{inner}</style:paragraph-properties>"));
    }
    sb
}

/// Text properties with the setting for pairs of letters.
pub(super) fn with_kern(props: String, l: &Look) -> String {
    match (l.geo.as_ref().and_then(|g| g.kern), props.strip_prefix("<style:text-properties")) {
        (Some(k), Some(rest)) => format!("<style:text-properties style:letter-kerning=\"{k}\"{rest}"),
        _ => props,
    }
}

fn level_xml(k: usize, l: &ListLevel, chars: Option<&str>) -> String {
    let follow = ["listtab", "space", "nothing"][usize::from(l.after.min(2))];
    let stop = l.stop.map_or(String::new(), |v| format!(" text:list-tab-stop-position=\"{}\"", n_pt(v)));
    let align = ["", " fo:text-align=\"center\"", " fo:text-align=\"end\""][l.align.clamp(0, 2) as usize];
    let old = format!(
        "<style:list-level-properties text:space-before=\"{}\" text:min-label-width=\"{}\" text:min-label-distance=\"{}\"{align}/>",
        n_pt(l.left + l.first),
        n_pt(-l.first),
        n_pt(l.gap)
    );
    let props = if l.gap > 0.0 && l.first <= 0.0 { old } else { format!(
        "<style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"{align}><style:list-level-label-alignment text:label-followed-by=\"{follow}\"{stop} fo:text-indent=\"{}\" fo:margin-left=\"{}\"/></style:list-level-properties>",
        n_pt(l.first),
        n_pt(l.left)
    ) };
    let style = chars.map_or(String::new(), |c| format!(" text:style-name=\"{c}\""));
    if l.format == "bullet" {
        let mark = if l.text.is_empty() { "\u{2022}" } else { &l.text };
        return format!("<text:list-level-style-bullet text:level=\"{}\"{style} text:bullet-char=\"{}\">{props}</text:list-level-style-bullet>", k + 1, esc(mark));
    }
    let (num, sync) = numerals::to_odf(&l.format);
    let sync = if sync { " style:num-letter-sync=\"true\"" } else { "" };
    // "%1.%2)" has a front, the levels that show and an end; the whole mark goes into LibreOffice's own attribute too.
    let first = l.text.find('%');
    let last = l.text.rfind('%').map(|i| i + 2);
    let (prefix, suffix) = match (first, last) {
        (Some(a), Some(b)) => (&l.text[..a], l.text.get(b..).unwrap_or("")),
        _ => (l.text.as_str(), ""),
    };
    let shown = l.text.matches('%').count().clamp(1, k + 1);
    // A mark that is more than numbers with points between them goes into LibreOffice's own attribute too.
    let plain: Vec<String> = (k + 2 - shown..=k + 1).map(|n| format!("%{n}")).collect();
    let whole = if l.text.contains('%') && l.text != format!("{prefix}{}{suffix}", plain.join(".")) {
        let mut whole = String::new();
        let mut it = l.text.chars().peekable();
        while let Some(c) = it.next() {
            whole.push(c);
            if c == '%' {
                if let Some(d) = it.next_if(char::is_ascii_digit) {
                    whole.push(d);
                    whole.push('%');
                }
            }
        }
        format!(" xmlns:loext=\"{LOEXT}\" loext:num-list-format=\"{}\"", esc(&whole))
    } else {
        String::new()
    };
    let show = if shown > 1 { format!(" text:display-levels=\"{shown}\"") } else { String::new() };
    let start = if l.start != 1 { format!(" text:start-value=\"{}\"", l.start.max(0)) } else { String::new() };
    format!(
        "<text:list-level-style-number text:level=\"{}\"{style}{whole} style:num-prefix=\"{}\" style:num-suffix=\"{}\" style:num-format=\"{num}\"{sync}{show}{start}>{props}</text:list-level-style-number>",
        k + 1,
        esc(prefix),
        esc(suffix)
    )
}

/// The space of a cell and its lines, as attributes.
pub(super) fn cell_props(t: &Table, at: (usize, usize), span: (u32, u32)) -> String {
    let pads = t.place.as_ref().map_or([t.cell_pad / 2.0, t.cell_pad, t.cell_pad / 2.0, t.cell_pad], |p| p.pads_at(at.0, at.1));
    let mut sb = format!(
        " fo:padding-left=\"{}\" fo:padding-right=\"{}\" fo:padding-top=\"{}\" fo:padding-bottom=\"{}\"",
        n_pt(pads[geo::LEFT]),
        n_pt(pads[geo::RIGHT]),
        n_pt(pads[geo::TOP]),
        n_pt(pads[geo::BOTTOM])
    );
    let own = t.place.as_ref().and_then(|p| p.edges.iter().find(|e| e.0 == (at.0 as u32, at.1 as u32))).map(|e| e.1);
    let kind = match t.border_style { 1 => 1, 2 => 2, 3 => 3, _ => 0 };
    if t.lines.is_empty() && own.is_none() {
        let line = if !t.borders {
            "none"
        } else {
            ["0.5pt solid #000000", "1pt double #000000", "0.5pt dashed #000000", "0.5pt dotted #000000", "2pt solid #000000"][t.border_style.clamp(0, 4) as usize]
        };
        sb.push_str(&format!(" fo:border=\"{line}\""));
        return sb;
    }
    let (rows, cols) = (t.rows.len(), t.col_count());
    let of_table = |k: usize| -> Edge {
        let inside = match k {
            geo::TOP => at.0 > 0,
            geo::BOTTOM => at.0 + (span.0 as usize) < rows,
            geo::LEFT => at.1 > 0,
            _ => at.1 + (span.1 as usize) < cols,
        };
        let i = if !inside { k } else if k == geo::TOP || k == geo::BOTTOM { 4 } else { 5 };
        match t.lines.get(i) {
            Some(e) => *e,
            None if t.borders => Edge { width: 0.5, color: 0 },
            None => Edge::default(),
        }
    };
    for (k, side) in SIDES.iter().enumerate() {
        let e = own.and_then(|o| o[k]).unwrap_or_else(|| of_table(k));
        if e.width > 0.0 {
            sb.push_str(&format!(" fo:border-{side}=\"{}\"", line_xml(e.width, kind, e.color)));
        } else {
            sb.push_str(&format!(" fo:border-{side}=\"none\""));
        }
    }
    sb
}

impl Writer {
    /// The name of the list style of a shape.
    fn list_name(&mut self, s: &Arc<ListShape>) -> usize {
        self.shapes.iter().position(|o| Arc::ptr_eq(o, s) || o == s).unwrap_or_else(|| {
            self.shapes.push(s.clone());
            self.shapes.len() - 1
        })
    }

    /// Opens the list and the item that a paragraph is in, and closes others. `counts`: the numbers of the levels at it.
    pub(super) fn list_to(&mut self, p: &Para, counts: Option<&[i32; LEVELS]>) {
        let shape = geo::shape_of(p).map(|(s, l)| (s.clone(), l));
        if shape.is_none() && !lists::is_list(p) {
            self.close_list();
            return;
        }
        // 0 and 1 are the bullets and the numbers of the app.
        let key = match &shape {
            Some((s, _)) => self.list_name(s) + 2,
            None => usize::from(p.style == PStyle::Number),
        };
        if self.open != Some(key) {
            self.close_list();
            let name = match key { 0 => "LB".to_string(), 1 => "LN".to_string(), k => format!("{}L{}", self.prefix, k - 1) };
            let mut attrs = String::new();
            if key > 1 {
                // The list goes on where it was before the text between.
                let id = format!("{}list{}", self.prefix, self.list_ids);
                self.list_ids += 1;
                let now = self.numbers.entry(key).or_insert_with(|| (id.clone(), [0; LEVELS]));
                attrs = format!(" xml:id=\"{id}\"");
                if now.0 != id {
                    attrs.push_str(&format!(" text:continue-list=\"{}\"", now.0));
                    now.0 = id;
                }
            }
            self.body.push_str(&format!("<text:list{attrs} text:style-name=\"{name}\">"));
            self.open = Some(key);
            self.depth = 0;
            self.item_open[0] = false;
        }
        let l = shape.as_ref().map_or(p.level.clamp(0, lists::MAX), |s| s.1 as i32);
        if self.depth > l {
            self.close_to(l);
        }
        while self.depth < l {
            if !self.item_open[self.depth as usize] {
                self.body.push_str("<text:list-item>");
                self.item_open[self.depth as usize] = true;
            }
            self.body.push_str("<text:list>");
            self.depth += 1;
            self.item_open[self.depth as usize] = false;
        }
        if self.item_open[self.depth as usize] {
            self.body.push_str("</text:list-item>");
        }
        let mut start = if p.style == PStyle::Number && p.start > 0 { p.start } else { 0 };
        if let (Some((s, l)), Some(c)) = (&shape, counts) {
            if s.levels[*l].format != "bullet" {
                if let Some((_, now)) = self.numbers.get_mut(&key) {
                    let next = if now[*l] == 0 { s.levels[*l].start } else { now[*l] + 1 };
                    start = if next == c[*l] { 0 } else { c[*l] };
                    now[*l] = c[*l];
                    now.iter_mut().skip(l + 1).for_each(|v| *v = 0);
                }
            }
        }
        self.body.push_str(&if start > 0 { format!("<text:list-item text:start-value=\"{start}\">") } else { "<text:list-item>".to_string() });
        self.item_open[self.depth as usize] = true;
    }

    /// The list styles of the shapes, with a text style for each mark that has a look of its own.
    pub(super) fn list_styles(&mut self) -> String {
        let mut sb = String::new();
        for (i, s) in self.shapes.clone().iter().enumerate() {
            sb.push_str(&format!("<text:list-style style:name=\"{}L{}\">", self.prefix, i + 1));
            for (k, l) in s.levels.iter().enumerate() {
                let look = Run { b: l.bold == Some(true), i: l.italic == Some(true), size: l.size, color: l.color, font: Some(l.font.clone()).filter(|f| !f.is_empty()), ..Default::default() };
                let chars = self.t_name(&look);
                sb.push_str(&level_xml(k, l, chars.as_deref()));
            }
            sb.push_str("</text:list-style>");
        }
        sb
    }

    pub(super) fn row_name(&mut self, t: &Table, r: usize) -> Option<String> {
        let p = t.place.as_ref()?;
        let mut sb = String::new();
        if let Some((_, h, exact)) = p.heights.iter().find(|h| h.0 as usize == r) {
            sb.push_str(&format!(" style:{}=\"{}\"", if *exact { "row-height" } else { "min-row-height" }, n_pt(*h)));
        }
        if p.whole.contains(&(r as u32)) {
            sb.push_str(" fo:keep-together=\"always\"");
        }
        (!sb.is_empty()).then(|| {
            let key = format!("<style:table-row-properties{sb}/>");
            let prefix = format!("{}R", self.prefix);
            intern(&mut self.r_styles, &mut self.r_index, key, &prefix)
        })
    }

    /// A picture in a line of text.
    pub(super) fn inline_xml(&mut self, m: &Doc, i: &Inline) -> String {
        let im = match &i.art {
            geo::Art::Picture(im) => im,
            geo::Art::Shapes(d) => return self.shapes_xml(m, d, i.w, i.h, None),
        };
        let path = self.picture(im);
        let gs = match clip_of(im) {
            Some(c) => format!(" draw:style-name=\"{}\"", self.g_name(format!("<style:graphic-properties{c} style:vertical-pos=\"top\" style:vertical-rel=\"baseline\"/>"))),
            None => String::new(),
        };
        format!(
            "<draw:frame draw:name=\"{}Picture {}\"{gs} text:anchor-type=\"as-char\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>",
            self.prefix,
            self.pictures.len(),
            n_pt(i.w),
            n_pt(i.h)
        )
    }

    /// A picture that stands on the page.
    fn float_xml(&mut self, m: &Doc, f: &geo::Float) -> String {
        let im = match &f.art {
            geo::Art::Picture(im) => im,
            geo::Art::Shapes(d) => return self.shapes_xml(m, d, f.w, f.h, Some(f)),
        };
        let path = self.picture(im);
        let gs = self.g_name(format!(
            "<style:graphic-properties{} style:wrap=\"{}\" style:run-through=\"{}\" fo:margin-left=\"{}\" fo:margin-top=\"{}\" fo:margin-right=\"{}\" fo:margin-bottom=\"{}\"{}{}/>",
            clip_of(im).unwrap_or_default(),
            match f.wrap {
                geo::Wrap::None => "run-through",
                geo::Wrap::Square => beside(f.side),
                geo::Wrap::TopBottom => "none",
            },
            if f.behind { "background" } else { "foreground" },
            n_pt(f.room[0]),
            n_pt(f.room[1]),
            n_pt(f.room[2]),
            n_pt(f.room[3]),
            spot_xml(&f.x, ["from-left", "left", "center", "right"], "horizontal"),
            spot_xml(&f.y, ["from-top", "top", "middle", "bottom"], "vertical")
        ));
        format!(
            "<draw:frame draw:name=\"{}Picture {}\" draw:style-name=\"{gs}\" text:anchor-type=\"paragraph\" svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"><draw:image xlink:href=\"{path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame>",
            self.prefix,
            self.pictures.len(),
            n_pt(f.x.by),
            n_pt(f.y.by),
            n_pt(f.w),
            n_pt(f.h)
        )
    }

    pub(super) fn picture(&mut self, im: &Image) -> String {
        let path = format!("Pictures/{}image{}.{}", self.prefix, self.pictures.len() + 1, im.ext);
        self.pictures.push((path.clone(), im.bytes.clone()));
        path
    }

    /// The objects of a paragraph that stand on the page, before its text.
    pub(super) fn with_floats(&mut self, m: &Doc, p: &Para, xml: String) -> String {
        let Some(g) = p.geo.clone().filter(|g| !g.floats.is_empty()) else { return xml };
        g.floats.iter().map(|f| self.float_xml(m, f)).collect::<String>() + &xml
    }

    /// A header or footer element with everything that the file had in it.
    pub(super) fn hf_body_xml(&mut self, m: &Doc, b: &HfBody, tag: &str) -> String {
        self.body.clear();
        self.story(m, &b.paras, false);
        format!("<style:{tag}>{}</style:{tag}>", std::mem::take(&mut self.body))
    }

    /// Paragraphs, pictures and tables that are no part of the body: a header or a cell. `plain`: the cell of a table of the app,
    /// which has no space between its paragraphs.
    pub(super) fn story(&mut self, m: &Doc, ps: &[Para], plain: bool) {
        let outer = (self.open.take(), std::mem::replace(&mut self.depth, -1), std::mem::take(&mut self.item_open), std::mem::replace(&mut self.plain, plain));
        let counts = geo::counts(ps);
        let mut next = 0;
        for i in 0..ps.len() {
            if i < next {
                continue;
            }
            let (end, p) = joined(ps, i);
            let p = &p;
            next = end + 1;
            if let Some(t) = &p.table {
                self.close_list();
                write_table(self, m, None, t);
            } else if let Some(im) = &p.image {
                self.close_list();
                write_image(self, m, None, p, im);
            } else if p.text_box.is_none() {
                self.list_to(p, counts[i].as_ref());
                let level = p.style.outline();
                let (tag, outline) = if level > 0 { ("text:h", format!(" text:outline-level=\"{level}\"")) } else { ("text:p", String::new()) };
                let name = self.p_name(m, p, None);
                let mark = self.mark_xml(m, p);
                let group: Vec<&Para> = ps[i..=end].iter().collect();
                let runs = self.changed_xml(m, &group, ps.get(end + 1).is_none_or(|q| q.is_block()));
                let runs = self.with_floats(m, p, runs);
                self.body.push_str(&format!("<{tag} text:style-name=\"{name}\"{outline}>{mark}{runs}</{tag}>"));
            }
        }
        self.close_list();
        (self.open, self.depth, self.item_open, self.plain) = outer;
    }

    /// The small picture before the text of a paragraph.
    pub(super) fn mark_xml(&mut self, m: &Doc, p: &Para) -> String {
        let Some(im) = &p.mark else { return String::new() };
        let w = self.page.text_width() * im.frac;
        let h = w * im.h.max(1) as f32 / im.w.max(1) as f32;
        self.inline_xml(m, &Inline { art: geo::Art::Picture(im.clone()), w, h })
    }
}

/// The fo:clip attribute of a cropped picture.
pub(super) fn clip_of(im: &Image) -> Option<String> {
    // LibreOffice reads lengths only, and they count in the own size of the picture.
    (im.crop_l > 0.0 || im.crop_t > 0.0 || im.crop_r > 0.0 || im.crop_b > 0.0).then(|| {
        let whole = crate::office_logic::picture_points(&im.bytes).unwrap_or((im.w.max(1) as f32 * 0.75, im.h.max(1) as f32 * 0.75));
        format!(" fo:clip=\"{}\"", crate::odf_geom::clip_rect([im.crop_t, im.crop_r, im.crop_b, im.crop_l], whole))
    })
}

/// The settings that LibreOffice needs to place the text as this app does.
pub(super) fn settings_xml(looks: &Looks) -> String {
    let items: String = [
        ("AddParaTableSpacing", looks.add_space),
        ("AddParaTableSpacingAtStart", !looks.bare_top),
        ("TabOverSpacing", looks.skip_top),
        ("TabsRelativeToIndent", false),
        ("AddParaSpacingToTableCells", !looks.tight_cells),
        // A picture in a line counts with the height of its font.
        ("IgnoreTabsAndBlanksForLineCalculation", true),
        ("AddParaLineSpacingToTableCells", true),
        ("AddExternalLeading", true),
        ("UseFormerLineSpacing", false),
        ("PropLineSpacingShrinksFirstLine", true),
    ]
    .iter()
    .map(|(n, v)| format!("<config:config-item config:name=\"{n}\" config:type=\"boolean\">{v}</config:config-item>"))
    .collect();
    // Without this, LibreOffice places letters for the printer that is set up, and lines end elsewhere.
    let free = "<config:config-item config:name=\"PrinterIndependentLayout\" config:type=\"string\">high-resolution</config:config-item>";
    format!(
        "{HDR}<office:document-settings xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:config=\"urn:oasis:names:tc:opendocument:xmlns:config:1.0\" xmlns:ooo=\"http://openoffice.org/2004/office\" office:version=\"1.2\">\
         <office:settings><config:config-item-set config:name=\"ooo:configuration-settings\">{items}{free}</config:config-item-set></office:settings></office:document-settings>"
    )
}

/// The place of an object in one direction, as attributes of its style.
pub(super) fn spot_xml(s: &Spot, names: [&str; 4], axis: &str) -> String {
    let rel = match s.from { 0 => "page", 1 => "page-content", 3 => if axis == "horizontal" { "page-end-margin" } else { "page-content-bottom" }, _ => "paragraph" };
    format!(" style:{axis}-pos=\"{}\" style:{axis}-rel=\"{rel}\"", names[usize::from(s.align.min(3))])
}
