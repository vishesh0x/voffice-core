//! Where an OpenDocument text puts its text: indents, tab stops, line heights, lines and colours around paragraphs, list levels,
//! cells and headers ([`crate::doc::geo`]).
use super::*;
use crate::doc::geo::{self, Geo, LineRule, ListLevel, ListShape, Rule, Spot, Stop, StopKind, TablePlace};
use crate::doc::{numerals, Edge};
use std::sync::Arc;

pub(super) const LEVELS: usize = lists::MAX as usize + 1;

pub(super) fn clean(v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { 0.0 }
}

/// A border attribute ("0.5pt solid #d9d5cb") as a line. "none" is a line of no width.
pub(super) fn rule_of(v: &str, space: f32) -> Rule {
    let (mut width, mut color, mut kind) = (None, 0, None);
    for t in v.split_whitespace() {
        match t {
            "none" | "hidden" => return Rule::default(),
            "solid" | "groove" | "ridge" | "inset" | "outset" | "fine-dashed" => kind = Some(if t == "fine-dashed" { 2 } else { 0 }),
            "double" | "double-thin" => kind = Some(1),
            "dashed" | "dash-dot" | "dash-dot-dot" => kind = Some(2),
            "dotted" => kind = Some(3),
            "thin" => width = Some(0.75),
            "medium" => width = Some(1.5),
            "thick" => width = Some(3.0),
            _ if t.starts_with('#') => color = hex_color(Some(t)),
            _ => width = pt(Some(t)).or(width),
        }
    }
    match (width.unwrap_or(0.75), kind) {
        (w, Some(kind)) if w > 0.0 => Rule { width: clean(w, 0.25, 12.0), color, space: clean(space, 0.0, 144.0), kind },
        _ => Rule::default(),
    }
}

const SIDES: [&str; 4] = ["top", "left", "bottom", "right"];

/// An attribute for one side: "fo:padding-left", else "fo:padding" for all sides.
fn side<'a>(n: &'a Node, what: &str, k: usize) -> Option<&'a str> {
    n.attr(&format!("{what}-{}", SIDES[k])).or_else(|| n.attr(what))
}

/// Adds what a style:paragraph-properties says to `g`.
pub(super) fn add_geo(g: &mut Geo, p: &Node) {
    let len = |a: &str| pt(p.attr(a).or_else(|| p.attr("fo:margin").filter(|_| a.starts_with("fo:margin-"))));
    if let Some(v) = len("fo:margin-left") {
        g.left = Some(clean(v, -500.0, 2000.0));
    }
    if let Some(v) = len("fo:margin-right") {
        g.right = Some(clean(v, -500.0, 2000.0));
    }
    if let Some(v) = pt(p.attr("fo:text-indent")) {
        g.first = Some(clean(v, -1000.0, 1000.0));
    }
    if let Some(t) = p.child("style:tab-stops") {
        // The stops of a style take the place of all stops of its parent.
        g.stops = t
            .kids("style:tab-stop")
            .filter_map(|n| {
                let lead = n.attr("style:leader-text").and_then(|t| t.chars().next());
                Some(Stop {
                    at: clean(pt(n.attr("style:position"))?, -2000.0, 4000.0),
                    kind: match n.attr("style:type") {
                        Some("center") => StopKind::Centre,
                        Some("right") => StopKind::Right,
                        Some("char") => StopKind::Decimal,
                        _ => StopKind::Left,
                    },
                    lead: match (n.attr("style:leader-style"), lead) {
                        (None | Some("none"), None | Some(' ')) => None,
                        (_, Some('-')) => Some('-'),
                        (_, Some('·')) => Some('·'),
                        (_, Some('_')) | (Some("solid"), _) => Some('_'),
                        _ => Some('.'),
                    },
                })
            })
            .collect();
        g.stops.sort_by(|a, b| a.at.total_cmp(&b.at));
    }
    if let Some(v) = p.attr("fo:line-height") {
        g.line = pt(Some(v)).filter(|v| *v > 0.0).map(|v| LineRule::Exact(clean(v, 1.0, 1584.0)));
    } else if let Some(v) = pt(p.attr("style:line-height-at-least")).filter(|v| *v > 0.0) {
        g.line = Some(LineRule::AtLeast(clean(v, 1.0, 1584.0)));
    }
    for k in 0..4 {
        let pad = pt(side(p, "fo:padding", k));
        if let Some(b) = side(p, "fo:border", k) {
            g.rules[k] = Some(rule_of(b, pad.unwrap_or(0.0)));
        } else if let (Some(pad), Some(r)) = (pad, g.rules[k].as_mut()) {
            r.space = clean(pad, 0.0, 144.0);
        }
    }
    if let Some(c) = p.attr("fo:background-color") {
        g.shade = Some(hex_color(Some(c)));
    }
    match p.attr("style:writing-mode") {
        Some("rl-tb" | "rl") => g.rtl = Some(true),
        Some("lr-tb" | "lr" | "page") => g.rtl = Some(false),
        _ => {}
    }
}

/// Offices of this family write the left side as "start" also where lines start at the right. In the model `align` 0 is the
/// side where they start.
pub(super) fn logical(align: i32, rtl: bool) -> i32 {
    match align {
        0 if rtl => 2,
        2 if rtl => 0,
        a => a,
    }
}

/// The same with the text at its real place: a line at the side of a paragraph stands inside its margin and moves the text, and
/// tab stops can count from the margin (`relative`).
pub(super) fn settle(g: &mut Geo, relative: bool) {
    if relative && !g.stops.is_empty() {
        let left = g.left.unwrap_or(0.0);
        g.stops.iter_mut().for_each(|s| s.at += left);
    }
    let room = |r: &Option<Rule>| r.filter(|r| r.width > 0.0).map(|r| r.width + r.space);
    if let Some(v) = room(&g.rules[geo::LEFT]) {
        g.left = Some(g.left.unwrap_or(0.0) + v);
    }
    if let Some(v) = room(&g.rules[geo::RIGHT]) {
        g.right = Some(g.right.unwrap_or(0.0) + v);
    }
}

/// A list style: its levels, and which of them add their place to the margin of the paragraph (the form before ODF 1.2).
#[derive(Clone, Debug)]
pub(super) struct List {
    pub(super) shape: Arc<ListShape>,
    pub(super) old: [bool; LEVELS],
}

/// Reads a text:list-style or text:outline-style. `chars` gives the look of a text style.
pub(super) fn list_of(n: &Node, chars: &dyn Fn(&str) -> Option<F>, faces: &HashMap<String, String>) -> List {
    // Writer numbers a level that the list does not define with 1, 2, 3. The outline has no numbers of its own.
    let plain = |k: usize| ListLevel { left: 36.0 + 18.0 * k as f32, first: -18.0, format: "decimal".into(), text: format!("%{}.", k + 1), start: 1, ..Default::default() };
    let none = ListLevel { format: "none".into(), start: 1, ..Default::default() };
    let mut levels: Vec<ListLevel> = (0..LEVELS).map(|k| if n.name == "text:outline-style" { none.clone() } else { plain(k) }).collect();
    let mut old = [false; LEVELS];
    for l in &n.children {
        let Some(k) = l.attr("text:level").and_then(|v| v.trim().parse::<usize>().ok()).filter(|k| (1..=LEVELS).contains(k)) else { continue };
        let bullet = l.name == "text:list-level-style-bullet";
        if !bullet && !matches!(l.name.as_str(), "text:list-level-style-number" | "text:outline-level-style" | "text:list-level-style-image") {
            continue;
        }
        let f = l.attr("text:style-name").and_then(chars).unwrap_or_default();
        let own = l.child("style:text-properties");
        let num = l.attr("style:num-format").unwrap_or("");
        let format = if bullet || l.name.ends_with("image") { "bullet" } else { numerals::from_odf(num, l.attr("style:num-letter-sync") == Some("true")) };
        let text = if format == "bullet" {
            // Marks of symbol fonts have no letter in the font of the text.
            match l.attr("text:bullet-char").unwrap_or("\u{2022}") {
                c if c.chars().any(|c| ('\u{E000}'..='\u{F8FF}').contains(&c)) => "\u{2022}".to_string(),
                c => c.to_string(),
            }
        } else {
            number_mark(l, k, format)
        };
        let props = l.child("style:list-level-properties");
        let at = props.and_then(|p| p.child("style:list-level-label-alignment")).filter(|_| props.and_then(|p| p.attr("text:list-level-position-and-space-mode")) == Some("label-alignment"));
        let plen = |a: &str| pt(props.and_then(|p| p.attr(a))).unwrap_or(0.0);
        let mut gap = 0.0;
        let (left, first, after, stop) = match at {
            Some(a) => (
                pt(a.attr("fo:margin-left")).unwrap_or(0.0),
                pt(a.attr("fo:text-indent")).unwrap_or(0.0),
                match a.attr("text:label-followed-by") { Some("space") => 1, Some("nothing") => 2, _ => 0 },
                pt(a.attr("text:list-tab-stop-position")),
            ),
            None => {
                old[k - 1] = true;
                let width = plen("text:min-label-width");
                gap = clean(plen("text:min-label-distance"), 0.0, 1000.0);
                (plen("text:space-before") + width, 0.0 - width, if width > 0.0 { 0 } else { 2 }, None)
            }
        };
        levels[k - 1] = ListLevel {
            left: clean(left, -500.0, 2000.0),
            first: clean(first, -1000.0, 1000.0),
            stop,
            format: format.into(),
            gap,
            text,
            start: l.attr("text:start-value").and_then(|v| v.trim().parse().ok()).unwrap_or(1),
            after,
            align: match props.and_then(|p| p.attr("fo:text-align")) { Some("center") => 1, Some("end" | "right") => 2, _ => 0 },
            font: if format == "bullet" { String::new() } else { f.font.as_ref().map(|n| faces.get(n).unwrap_or(n).clone()).unwrap_or_default() },
            size: f.size,
            color: match own.map(|t| hex_color(t.attr("fo:color"))) { Some(c) if c != 0 => c, _ => f.color },
            bold: f.b.then_some(true),
            italic: f.i.then_some(true),
            legal: false,
        };
    }
    // A level without a number leaves out its point too: 1.1 and not 1..1 for the third of three levels.
    let empty: Vec<bool> = levels.iter().map(|l| l.format == "none").collect();
    for (k, l) in levels.iter_mut().enumerate().filter(|(_, l)| !matches!(l.format.as_str(), "none" | "bullet")) {
        for j in (0..k).filter(|j| empty[*j]) {
            let name = format!("%{}", j + 1);
            if let Some(at) = l.text.find(&name) {
                let end = l.text[at + name.len()..].find('%').map_or(at + name.len(), |i| at + name.len() + i);
                l.text.replace_range(at..end, "");
            }
        }
    }
    List { shape: Arc::new(ListShape { levels }), old }
}

/// The mark of a number as Word writes it: "%1.%2." for the numbers of the first two levels with points.
fn number_mark(l: &Node, k: usize, format: &str) -> String {
    // Only the text before and after the numbers shows where the level has none.
    if let Some(f) = l.attr("loext:num-list-format").filter(|_| format != "none") {
        // "%1%.%2%." names the levels between two percent signs.
        let mut out = String::new();
        let mut rest = f;
        while let Some(i) = rest.find('%') {
            out.push_str(&rest[..i]);
            let t = &rest[i + 1..];
            match t.split_once('%').and_then(|(n, after)| Some((n.parse::<usize>().ok().filter(|n| (1..=LEVELS).contains(n))?, after))) {
                Some((n, after)) => {
                    out.push_str(&format!("%{n}"));
                    rest = after;
                }
                None => {
                    out.push('%');
                    rest = t;
                }
            }
        }
        out.push_str(rest);
        return out;
    }
    let mut out = l.attr("style:num-prefix").unwrap_or("").to_string();
    if format != "none" {
        let show = l.attr("text:display-levels").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, k);
        let of: Vec<String> = (k + 1 - show..=k).map(|n| format!("%{n}")).collect();
        out.push_str(&of.join("."));
    }
    out.push_str(l.attr("style:num-suffix").unwrap_or(""));
    out
}

/// The place in one direction of a frame that is not in the text.
pub(super) fn spot(pos: Option<&str>, rel: Option<&str>, by: Option<f32>) -> Spot {
    Spot {
        from: match rel {
            Some("page") => 0,
            Some("page-content" | "page-start-margin" | "page-end-margin") => 1,
            _ => 2,
        },
        by: by.unwrap_or(0.0),
        align: match pos {
            Some("left" | "top" | "inside") => 1,
            Some("center" | "middle") => 2,
            Some("right" | "bottom" | "outside" | "below") => 3,
            _ => 0,
        },
    }
}

/// What the cells of a table say, before it is put together.
#[derive(Default)]
pub(super) struct Cells {
    at: Vec<Cell>,
}

struct Cell {
    row: usize,
    col: usize,
    rows: usize,
    cols: usize,
    edges: [Edge; 4],
    pads: [f32; 4],
}

impl Cells {
    /// `prop` gives an attribute of the cell's style.
    pub(super) fn add(&mut self, (row, col): (usize, usize), (rows, cols): (u32, u32), prop: &dyn Fn(&str) -> Option<String>) {
        let side = |what: &str, k: usize| prop(&format!("{what}-{}", SIDES[k])).or_else(|| prop(what));
        let mut cell = Cell { row, col, rows: rows as usize, cols: cols as usize, edges: Default::default(), pads: [0.0; 4] };
        for k in 0..4 {
            if let Some(b) = side("fo:border", k) {
                let r = rule_of(&b, 0.0);
                cell.edges[k] = Edge { width: r.width.min(6.0), color: r.color };
            }
            cell.pads[k] = clean(pt(side("fo:padding", k).as_deref()).unwrap_or(0.0), 0.0, 144.0);
        }
        self.at.push(cell);
    }

    /// Puts the lines and the space of the cells into `t` and `place`. Two cells share the line between them: the wider one of
    /// what both say. Lines that follow one rule for the whole table are kept as such.
    pub(super) fn finish(mut self, t: &mut Table, place: &mut TablePlace) {
        let (rows, cols) = (t.rows.len(), t.col_count());
        if rows == 0 || cols == 0 || self.at.is_empty() {
            return;
        }
        let mut owner = vec![usize::MAX; rows * cols];
        for (i, c) in self.at.iter().enumerate() {
            for r in c.row..(c.row + c.rows).min(rows) {
                for k in c.col..(c.col + c.cols).min(cols) {
                    if owner[r * cols + k] == usize::MAX {
                        owner[r * cols + k] = i;
                    }
                }
            }
        }
        let wider = |a: Edge, b: Edge| if b.width > a.width { b } else { a };
        // (cell before, cell after, side of the first, side of the second)
        let mut share = |a: usize, b: usize, ka: usize, kb: usize| {
            if a != b && a != usize::MAX && b != usize::MAX {
                let e = wider(self.at[a].edges[ka], self.at[b].edges[kb]);
                self.at[a].edges[ka] = e;
                self.at[b].edges[kb] = e;
            }
        };
        for r in 0..rows {
            for c in 0..cols {
                let i = owner[r * cols + c];
                if c + 1 < cols {
                    share(i, owner[r * cols + c + 1], geo::RIGHT, geo::LEFT);
                }
                if r + 1 < rows {
                    share(i, owner[(r + 1) * cols + c], geo::BOTTOM, geo::TOP);
                }
            }
        }
        // Which line of the table each side of a cell is: top, left, bottom, right, inside horizontal, inside vertical.
        let line_of = |c: &Cell, k: usize| match k {
            geo::TOP if c.row > 0 => 4,
            geo::BOTTOM if c.row + c.rows < rows => 4,
            geo::LEFT if c.col > 0 => 5,
            geo::RIGHT if c.col + c.cols < cols => 5,
            _ => k,
        };
        let mut lines: [Option<Edge>; 6] = [None; 6];
        for c in &self.at {
            for k in 0..4 {
                lines[line_of(c, k)].get_or_insert(c.edges[k]);
            }
        }
        let lines = lines.map(Option::unwrap_or_default);
        let shows = |e: &Edge| e.width > 0.0;
        t.borders = self.at.iter().any(|c| c.edges.iter().any(shows));
        if t.borders && lines.iter().any(shows) {
            t.lines = lines.to_vec();
        }
        let table_line = |k: usize| if t.lines.is_empty() { Edge::default() } else { lines[k] };
        place.pads = self.at[0].pads;
        for c in &self.at {
            let key = (c.row as u32, c.col as u32);
            if (0..4).any(|k| c.edges[k] != table_line(line_of(c, k))) {
                place.edges.push((key, c.edges.map(Some)));
            }
            if c.pads != place.pads {
                place.cell_pads.push((key, c.pads));
            }
        }
    }
}

/// The numbers of lists while a text is read. A new list starts again at its first number unless it says which list it goes on.
#[derive(Default)]
pub(super) struct Counting {
    lists: Vec<[i32; LEVELS]>,
    by_id: HashMap<String, usize>,
    of_style: HashMap<String, usize>,
    /// The list that is being read.
    now: usize,
    /// What the model counts by itself for the headings of each list.
    seen: geo::States,
}

/// The list item that is being read.
#[derive(Clone, Copy, Default)]
pub(super) struct ListItem {
    pub(super) start: Option<i32>,
    /// A header, or an item whose number has been shown.
    pub(super) shown: bool,
}

impl Counting {
    pub(super) fn open(&mut self, n: &Node, style: &str) {
        let before = match n.attr("text:continue-list") {
            Some(id) => self.by_id.get(id),
            None if n.attr("text:continue-numbering") == Some("true") => self.of_style.get(style),
            None => None,
        };
        self.now = before.copied().unwrap_or_else(|| {
            self.lists.push([0; LEVELS]);
            self.lists.len() - 1
        });
        if let Some(id) = n.attr("xml:id") {
            self.by_id.insert(id.to_string(), self.now);
        }
        self.of_style.insert(style.to_string(), self.now);
    }

    /// The number of the next item at a level.
    pub(super) fn next(&mut self, level: usize, start: i32, own: Option<i32>) -> i32 {
        if self.lists.is_empty() {
            self.lists.push([0; LEVELS]);
        }
        let c = &mut self.lists[self.now];
        c[level] = own.unwrap_or(if c[level] == 0 { start } else { c[level] + 1 });
        c.iter_mut().skip(level + 1).for_each(|v| *v = 0);
        c[level]
    }
}

/// Whether the first thing in a paragraph that shows is a picture.
pub(super) fn picture_first(n: &Node) -> Option<bool> {
    for item in &n.order {
        match item {
            Item::Text(t) if kt::blank(t) => {}
            Item::Text(_) => return Some(false),
            Item::Child(i) => {
                let c = &n.children[*i];
                match c.name.as_str() {
                    "draw:frame" => return Some(true),
                    "text:span" | "text:a" => {
                        if let Some(v) = picture_first(c) {
                            return Some(v);
                        }
                    }
                    "text:s" | "text:tab" | "text:line-break" => return Some(false),
                    _ => {}
                }
            }
        }
    }
    None
}

/// The header or footer area of a page layout: its least height with the space to the text, and that space where it is always kept.
pub(super) fn hf_room(layout: Option<&Node>, tag: &str, gap: &str) -> (f32, f32) {
    let Some(p) = layout.and_then(|l| l.child(tag)).and_then(|h| h.child("style:header-footer-properties")) else { return (0.0, 0.0) };
    let h = pt(p.attr("svg:height")).or_else(|| pt(p.attr("fo:min-height"))).unwrap_or(0.0).max(0.0);
    let gap = pt(p.attr(gap)).or_else(|| pt(p.attr("fo:margin"))).unwrap_or(0.0).max(0.0);
    (h, if p.attr("style:dynamic-spacing") == Some("true") { 0.0 } else { gap })
}

impl Reader<'_> {
    /// Which of the left indent and the first line a paragraph takes from its style and not from the level of its list: what its
    /// automatic style says, and what the named styles say up to the one that names the list. `list` None: all of its styles count.
    pub(super) fn own_indents(&self, sn: &str, list: Option<&str>) -> (bool, bool) {
        let line = self.lineage(sn);
        let names = |n: &String| list.is_some_and(|l| self.style_list.get(n).is_some_and(|s| s == l));
        let from_style = list.is_none() || line.iter().any(names);
        let mut out = (false, false);
        for n in &line {
            if !from_style && !self.automatic.contains(n) {
                break;
            }
            if let Some(p) = self.para_props.get(n) {
                out.0 |= p.attr("fo:margin-left").or_else(|| p.attr("fo:margin")).is_some();
                out.1 |= p.attr("fo:text-indent").is_some();
            }
            if names(n) {
                break;
            }
        }
        out
    }

    /// Puts a paragraph into the list that is open: its number, its level and its place.
    pub(super) fn into_list(&mut self, p: &mut Para, sn: &str, name: &str) {
        let level = self.list_depth.clamp(0, lists::MAX) as usize;
        let Some(list) = self.list_styles.get(name).cloned() else { return };
        let l = &list.shape.levels[level];
        let first_here = !std::mem::replace(&mut self.item.shown, true);
        let number = l.format != "bullet";
        let labelled = first_here && !(number && l.text.is_empty());
        let heading = p.style.outline() > 0;
        let mut g = p.geo.as_deref().cloned().unwrap_or_default();
        if first_here && number {
            let n = self.counting.next(level, l.start, self.item.start.take());
            if labelled {
                p.start = if p.style == PStyle::Number { lists::stated(n) } else { self.counting.seen.state(&list.shape, level, n) };
            }
        }
        if labelled {
            p.level = level as i32;
            g.list = Some(list.shape.clone());
            if !lists::is_list(p) {
                p.level = 0;
                g.numbered = level as u8 + 1;
            }
        } else if !heading && lists::is_list(p) {
            p.style = PStyle::Body;
        }
        // The place: that of the level, unless the style of the paragraph has its own.
        let look = self.looks.look(Some(sn).filter(|s| !s.is_empty()));
        let style = look.geo.as_deref().cloned().unwrap_or_default();
        let (left, first) = self.own_indents(sn, Some(name));
        let (sl, sf) = (style.left.unwrap_or(0.0), style.first.unwrap_or(0.0));
        let place = if list.old[level] {
            // The older form counts from the margin of the paragraph.
            Some((sl + l.left, if labelled { l.first } else { sf }))
        } else if left || first || !labelled {
            Some((if left { sl } else { l.left }, if !labelled { 0.0 } else if first { sf } else { l.first }))
        } else {
            None
        };
        (p.indent, p.first_line) = place.unwrap_or_default();
        (g.left, g.first) = (place.map(|p| p.0), place.map(|p| p.1));
        p.geo = g.packed();
    }

    /// The number of a heading from the outline of the document.
    pub(super) fn number_heading(&mut self, p: &mut Para, c: &Node, sn: &str) {
        let Some(list) = self.outline.clone() else { return };
        let level = c.attr("text:outline-level").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, LEVELS) - 1;
        let l = &list.shape.levels[level];
        if l.format == "none" || l.text.is_empty() || c.attr("text:is-list-header") == Some("true") {
            return;
        }
        // A style can turn the numbers off: style:list-style-name="".
        if self.lineage(sn).iter().find_map(|n| self.style_list.get(n)).is_some_and(|l| l.is_empty()) {
            return;
        }
        let own = c.attr("text:start-value").and_then(|v| v.trim().parse().ok()).filter(|_| c.attr("text:restart-numbering") == Some("true"));
        let counts = &mut self.outline_counts;
        counts[level] = own.unwrap_or(if counts[level] == 0 { l.start } else { counts[level] + 1 });
        counts.iter_mut().skip(level + 1).for_each(|v| *v = 0);
        let n = counts[level];
        let mut g = p.geo.as_deref().cloned().unwrap_or_default();
        p.start = self.counting.seen.state(&list.shape, level, n);
        g.list = Some(list.shape.clone());
        g.numbered = level as u8 + 1;
        let (left, first) = self.own_indents(sn, None);
        if left {
            g.left = Some(p.indent);
        }
        if first {
            g.first = Some(p.first_line);
        }
        p.geo = g.packed();
    }

    /// A picture in the text of a header: in the line, or on the page.
    #[inline(never)]
    pub(super) fn header_frame(&mut self, fr: &Node, f: &F, out: &mut Vec<Run>) {
        if fr.child("draw:text-box").is_some_and(|t| !kt::blank(&ptext(t))) {
            self.boxed = true;
        }
        let Img::Some(mut pic) = self.image_from(fr) else { return };
        pic.wrap = 0;
        let gs = fr.attr("draw:style-name");
        let (Some(w), Some(h)) = (pt(fr.attr("svg:width")), pt(fr.attr("svg:height"))) else { return };
        let (w, h) = (clean(w, 0.5, 4000.0), clean(h, 0.5, 4000.0));
        if matches!(fr.attr("text:anchor-type"), Some("as-char")) {
            out.push(Run { art: Some(Arc::new(geo::Inline { art: geo::Art::Picture(pic), w, h })), ..f.run(geo::PIC.to_string()) });
            return;
        }
        let attr = |a: &str| self.graphic_attr(gs, a);
        let float = geo::Float {
            kept: None,
            art: geo::Art::Picture(pic),
            w,
            h,
            x: spot(attr("style:horizontal-pos").as_deref(), attr("style:horizontal-rel").as_deref(), pt(fr.attr("svg:x"))),
            y: spot(attr("style:vertical-pos").as_deref(), attr("style:vertical-rel").as_deref(), pt(fr.attr("svg:y"))),
            behind: attr("style:run-through").as_deref() == Some("background"),
            wrap: geo::Wrap::None,
            side: Default::default(),
            room: [0.0; 4],
        };
        self.floats.push(float);
    }

    /// Everything in a style:header or style:footer element. None: nothing that the plain text does not show as well.
    pub(super) fn header_paras(&mut self, h: &Node) -> Option<Vec<Para>> {
        (self.paras, self.boxed) = (Vec::new(), false);
        self.block(h, None, false);
        let paras = std::mem::take(&mut self.paras);
        let shows = |p: &Para| p.is_block() || !kt::blank(&p.text()) || p.geo.as_ref().is_some_and(|g| !g.floats.is_empty());
        (!self.boxed && paras.iter().any(shows)).then_some(paras)
    }

    /// The place of a table from its style and those of its rows.
    pub(super) fn table_place(&self, c: &Node, rows: &[&Node], widths: f32) -> TablePlace {
        let text = self.page_now.as_ref().unwrap_or(&self.looks.page).text_width();
        let style = c.attr("table:style-name").and_then(|n| self.table_props.get(n));
        let len = |a: &str| pt(style.and_then(|p| p.attr(a).or_else(|| p.attr("fo:margin").filter(|_| a.starts_with("fo:margin-")))));
        let (left, right) = (len("fo:margin-left").unwrap_or(0.0), len("fo:margin-right").unwrap_or(0.0));
        let share = style.and_then(|p| p.attr("style:rel-width")).and_then(|v| v.strip_suffix('%')).and_then(|v| v.parse::<f32>().ok());
        let align = style.and_then(|p| p.attr("table:align")).unwrap_or("margins");
        let own = share.map(|v| v / 100.0 * text).or(len("style:width")).or((widths > 0.0).then_some(widths));
        let mut place = TablePlace {
            x: if align == "right" || align == "center" { 0.0 } else { clean(left, -500.0, 2000.0) },
            align: match align { "center" => 1, "right" => 2, _ => 0 },
            width: clean(if align == "margins" { text - left - right } else { own.unwrap_or(text) }, 0.0, 4000.0),
            over: clean(len("fo:margin-top").unwrap_or(0.0), 0.0, 1600.0),
            under: clean(len("fo:margin-bottom").unwrap_or(0.0), 0.0, 1600.0),
            ..Default::default()
        };
        place.rtl = match style.and_then(|p| p.attr("style:writing-mode")) {
            Some("rl-tb" | "rl") => true,
            None | Some("page") => self.looks.page_rtl,
            _ => false,
        };
        if place.rtl && place.align == 0 {
            // The place counts from the right then.
            place.x = clean(if align == "left" { text - left - place.width } else { right }, -500.0, 2000.0);
        }
        for (r, n) in rows.iter().enumerate() {
            let Some(p) = n.attr("table:style-name").and_then(|n| self.row_props.get(n)) else { continue };
            let exact = pt(p.attr("style:row-height")).filter(|_| p.attr("style:use-optimal-row-height") != Some("true"));
            if let Some(h) = exact.or_else(|| pt(p.attr("style:min-row-height"))).filter(|h| *h > 0.0) {
                place.heights.push((r as u32, clean(h, 0.0, 1500.0), exact.is_some()));
            }
            if p.attr("fo:keep-together") == Some("always") {
                place.whole.push(r as u32);
            }
        }
        place
    }
}

/// The columns of a page of `text` points: their widths are shares of it, with room at the sides of each.
pub(super) fn columns_of(c: &Node, text: f32) -> Option<Arc<crate::doc::Columns>> {
    let count = c.attr("fo:column-count").and_then(|v| v.trim().parse::<i32>().ok()).unwrap_or(1);
    let line = c.child("style:column-sep").is_some_and(|s| s.attr("style:style") != Some("none"));
    let all: Vec<[f32; 3]> = c
        .kids("style:column")
        .take(crate::doc::Columns::MOST as usize)
        .map(|k| {
            let share = k.attr("style:rel-width").and_then(|v| v.trim_end_matches('*').parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0).max(0.0);
            [share, pt(k.attr("fo:start-indent")).unwrap_or(0.0), pt(k.attr("fo:end-indent")).unwrap_or(0.0)]
        })
        .collect();
    let sum: f32 = all.iter().map(|k| k[0]).sum();
    let mut each: Vec<[f32; 2]> = Vec::new();
    if sum > 0.0 {
        each = all.iter().enumerate().map(|(k, [share, a, b])| [share / sum * text - a - b, b + all.get(k + 1).map_or(0.0, |n| n[1])]).collect();
    }
    // Columns of one width, as most files have them, are known by their number and gap.
    let same = each.windows(2).all(|w| (w[0][0] - w[1][0]).abs() < 0.5);
    if same && c.attr("fo:column-gap").is_some() {
        each.clear();
    }
    crate::doc::Columns::of(count, each, line)
}

/// The lines around a page: top, left, bottom, right. Padding with no line has a space and no width.
pub(super) fn page_rules(p: &Node) -> [Rule; 4] {
    [0, 1, 2, 3].map(|k| {
        let space = pt(side(p, "fo:padding", k)).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(0.0, 1000.0);
        let r = side(p, "fo:border", k).map(|v| rule_of(v, 0.0)).unwrap_or_default();
        Rule { space, ..r }
    })
}
