//! The writer. Every paragraph and every row says all that it needs, as Word does it: a program that does not know the styles or
//! the tables of the file still shows the same page.

use super::list_table::format_number;
use crate::doc::geo::{self, LineRule, ListLevel, ListShape, Rule, StopKind, PIC};
use crate::doc::{endnotes, kt, lists, notes, Comment, Doc, Edge, Image, Look, PStyle, PageSetup, Para, RevBy, Run, Table, TextBox};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

const HEX: &[u8; 16] = b"0123456789abcdef";

fn tw(v: f32) -> i32 {
    kt::round(v * 20.0)
}

fn esc(t: &str) -> String {
    let mut o = String::with_capacity(t.len());
    for ch in t.chars() {
        match ch {
            '\\' => o.push_str("\\\\"),
            '{' => o.push_str("\\{"),
            '}' => o.push_str("\\}"),
            '\t' => o.push_str("\\tab "),
            // A line break in a run: a raw line end is not text in RTF, so the words on each side would join.
            '\n' => o.push_str("\\line "),
            '\u{A0}' => o.push_str("\\~"),
            '\u{2011}' => o.push_str("\\_"),
            c if (c as u32) < 32 || c == '\u{7F}' => {}
            c if (c as u32) > 126 => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    let _ = write!(o, "\\u{}?", *u as i16);
                }
            }
            c => o.push(c),
        }
    }
    o
}

/// How a paragraph ends, and how deep in tables it stands.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Par,
    /// The last paragraph of a cell.
    Cell,
}

#[derive(Default)]
struct ListOut {
    shape: Arc<ListShape>,
    counts: [Option<i32>; 9],
    /// The number of the override that is on.
    now: usize,
}

/// Something in the text of a paragraph that is no text: a comment or a bookmark.
type Inserts = Vec<(usize, String)>;

struct Writer<'a> {
    m: &'a Doc,
    out: String,
    fonts: Vec<String>,
    colors: Vec<i32>,
    authors: Vec<String>,
    lists: Vec<ListOut>,
    /// The lists by the address of their definition; 0 and 1 are the bullets and the numbers of the app.
    by_shape: HashMap<usize, usize>,
    /// The overrides: the list, and the level with the number that it starts with.
    overs: Vec<(usize, Option<(usize, i32)>)>,
    foot: Vec<bool>,
    end: Vec<bool>,
    width: f32,
}

/// Writes an RTF file. It has only plain letters: every other character is written as its number.
pub fn write(m: &Doc) -> Vec<u8> {
    let whole = m.without_stand_ins();
    let m = &*whole;
    let body = m.looks.body();
    let mut w = Writer {
        m,
        out: String::new(),
        fonts: vec![if body.font.is_empty() { "Calibri".into() } else { body.font.clone() }],
        colors: vec![0],
        authors: vec!["Unknown".into()],
        lists: Vec::new(),
        by_shape: HashMap::new(),
        overs: Vec::new(),
        foot: vec![false; m.footnotes.len()],
        end: vec![false; m.endnotes.len()],
        width: 0.0,
    };
    w.body();
    let text = std::mem::take(&mut w.out);
    w.styles();
    let styles = std::mem::take(&mut w.out);
    w.list_tables();
    let tables = std::mem::take(&mut w.out);
    let mut head = String::from("{\\rtf1\\ansi\\ansicpg1252\\deff0{\\fonttbl");
    for (k, f) in w.fonts.iter().enumerate() {
        let clean: String = f.chars().filter(|c| !matches!(c, '{' | '}' | ';' | '\\')).collect();
        let symbol = matches!(f.as_str(), "Symbol" | "Wingdings" | "Wingdings 2" | "Wingdings 3" | "Webdings");
        let _ = write!(head, "{{\\f{k}\\fnil{} {};}}", if symbol { "\\fcharset2" } else { "" }, esc(&clean));
    }
    head.push_str("}{\\colortbl;");
    for &c in &w.colors[1..] {
        let _ = write!(head, "\\red{}\\green{}\\blue{};", (c >> 16) & 255, (c >> 8) & 255, c & 255);
    }
    head.push('}');
    head.push_str(&styles);
    head.push_str(&tables);
    if w.authors.len() > 1 {
        head.push_str("{\\*\\revtbl");
        for a in &w.authors {
            let _ = write!(head, "{{{};}}", esc(&a.replace(';', ",")));
        }
        head.push('}');
    }
    head.push_str("\\viewkind4\\uc1\n");
    head.push_str(&text);
    head.push('}');
    head.into_bytes()
}

impl Writer<'_> {
    fn put(&mut self, s: &str) {
        self.out.push_str(s);
    }

    fn font(&mut self, name: &str) -> usize {
        self.fonts.iter().position(|f| f == name).unwrap_or_else(|| {
            self.fonts.push(name.into());
            self.fonts.len() - 1
        })
    }

    fn color(&mut self, c: i32) -> usize {
        if c == 0 {
            return 0;
        }
        self.colors.iter().position(|x| *x == c).unwrap_or_else(|| {
            self.colors.push(c);
            self.colors.len() - 1
        })
    }

    // ------------------------------------------------------------------ the document

    fn body(&mut self) {
        let m = self.m;
        // Endnotes as Word writes them: at the end of the document, numbered i, ii, iii (\fet: 1 endnotes only, 2 both kinds).
        if !m.endnotes.is_empty() {
            let kinds = if m.footnotes.is_empty() { 1 } else { 2 };
            let _ = writeln!(self.out, "\\fet{kinds}\\aenddoc\\aftnnrlc");
        }
        let pages = m.section_pages();
        let pg = &pages[0];
        let _ = write!(self.out, "\\paperw{}\\paperh{}\\margl{}\\margr{}\\margt{}\\margb{}", tw(pg.w), tw(pg.h), tw(pg.left), tw(pg.right), tw(pg.top), tw(pg.bottom));
        if pg.w > pg.h {
            self.put("\\landscape");
        }
        if m.looks.tab > 0.0 {
            let _ = write!(self.out, "\\deftab{}", tw(m.looks.tab));
        }
        if m.even_odd {
            self.put("\\facingp");
        }
        if m.has_revisions() {
            self.put("\\revisions");
        }
        if m.looks.page.color != 0 {
            let _ = write!(self.out, "\\viewbksp1{{\\*\\background{{\\shp{{\\*\\shpinst{{\\sp{{\\sn shapeType}}{{\\sv 1}}}}{{\\sp{{\\sn fillColor}}{{\\sv {}}}}}{{\\sp{{\\sn fFilled}}{{\\sv 1}}}}}}}}}}", blue_first(m.looks.page.color));
        }
        self.section(pg);
        self.put("\n");
        let first = m.first_page || !m.first_header.is_empty() || !m.first_footer.is_empty();
        if first {
            self.put("\\titlepg");
        }
        self.width = pg.text_width();
        let odd = if m.even_odd { "r" } else { "" };
        for (footer, all, one, even) in [(false, &m.header, &m.first_header, &m.even_header), (true, &m.footer, &m.first_footer, &m.even_footer)] {
            let word = if footer { "footer" } else { "header" };
            self.head(&format!("{word}{odd}"), all, footer, 0, 0, false);
            if first {
                self.head(&format!("{word}f"), one, footer, 1, 0, false);
            }
            if m.even_odd {
                self.head(&format!("{word}l"), even, footer, 2, 0, false);
            }
        }
        let plan = self.plan(&m.paras);
        let mut inserts = self.inserts();
        let (mut sect, mut ended) = (0, false);
        let mut before = (m.header.as_str(), m.footer.as_str());
        for (i, p) in m.paras.iter().enumerate() {
            if std::mem::take(&mut ended) {
                // The paragraph before ends its section: \sect stands in place of its \par.
                if m.paras[i - 1].table.is_none() && self.out.ends_with("\\par\n") {
                    self.out.truncate(self.out.len() - 5);
                }
                sect += 1;
                let pg = pages.get(sect).unwrap_or(&m.looks.page);
                self.width = pg.text_width();
                self.put("\\sect\\sectd\\sbkpage");
                let _ = write!(self.out, "\\pgwsxn{}\\pghsxn{}\\marglsxn{}\\margrsxn{}\\margtsxn{}\\margbsxn{}", tw(pg.w), tw(pg.h), tw(pg.left), tw(pg.right), tw(pg.top), tw(pg.bottom));
                if pg.w > pg.h {
                    self.put("\\lndscpsxn");
                }
                self.section(pg);
                self.put("\n");
                if let Some(own) = m.sections.get(sect - 1) {
                    for (footer, text, old) in [(false, own.header.as_str(), before.0), (true, own.footer.as_str(), before.1)] {
                        // A section without a header of its own has that of the one before it, so none is said with an empty one.
                        self.head(&format!("{}{odd}", if footer { "footer" } else { "header" }), text, footer, 0, sect, !old.is_empty());
                    }
                    before = (&own.header, &own.footer);
                    if let Some(h) = &own.heads {
                        if h.first_page {
                            self.put("\\titlepg");
                        }
                        for (f, word) in ["header", "footer"].into_iter().enumerate() {
                            if h.first_page {
                                self.head(&format!("{word}f"), &h.first[f], f == 1, 1, sect, true);
                            }
                            if m.even_odd {
                                self.head(&format!("{word}l"), &h.even[f], f == 1, 2, sect, true);
                            }
                        }
                    }
                }
            }
            ended = p.section_break;
            let ins = inserts.remove(&i).unwrap_or_default();
            self.block(p, plan[i].as_ref(), ins, 0, End::Par);
        }
        // Notes whose mark is not in the text: their marks go in a paragraph at the end, so their text is kept.
        if self.foot.iter().chain(&self.end).any(|u| !u) {
            self.put("\\pard\\plain\\ql\\sa120\\fs22 ");
            for k in 0..m.footnotes.len() {
                if !self.foot[k] {
                    self.put(&note_group(&m.footnotes[k], false));
                }
            }
            for k in 0..m.endnotes.len() {
                if !self.end[k] {
                    self.put(&note_group(&m.endnotes[k], true));
                }
            }
            self.put("\\par\n");
        }
    }

    /// The settings that a section has beside its paper.
    fn section(&mut self, pg: &PageSetup) {
        let d = PageSetup::default();
        let all = pg.columns();
        if all.len() > 1 {
            let _ = write!(self.out, "\\cols{}\\colsx{}", all.len(), tw(pg.col_gap));
            if pg.column_line() {
                self.put("\\linebetcol");
            }
            if pg.own_columns().is_some_and(|c| !c.each.is_empty()) {
                for (k, [w, gap]) in all.iter().enumerate() {
                    let _ = write!(self.out, "\\colno{}\\colw{}", k + 1, tw(*w));
                    if k + 1 < all.len() {
                        let _ = write!(self.out, "\\colsr{}", tw(*gap));
                    }
                }
            }
        }
        if let Some(b) = pg.borders.as_deref() {
            let opt = b.pages.min(2) + if b.behind { 8 } else { 0 } + if b.of_sheet { 32 } else { 0 };
            let _ = write!(self.out, "\\pgbrdropt{opt}");
            for (r, side) in b.sides.iter().zip(["t", "l", "b", "r"]).filter(|(r, _)| r.width > 0.0) {
                let _ = write!(self.out, "\\pgbrdr{side}");
                self.line(r);
            }
        }
        if (pg.head_at, pg.foot_at) != (d.head_at, d.foot_at) {
            let _ = write!(self.out, "\\headery{}\\footery{}", tw(pg.head_at), tw(pg.foot_at));
        }
        if pg.line_numbers {
            let _ = write!(self.out, "\\linemod{}{}", pg.line_step.max(1), if pg.line_restart { "\\lineppage" } else { "\\linecont" });
        }
    }

    /// A header or a footer: as the file had it while its text is the same, else its lines.
    fn head(&mut self, word: &str, text: &str, footer: bool, kind: u8, section: usize, say_none: bool) {
        let mark = if footer || kind != 0 || section > 0 { "" } else { self.m.watermark.trim() };
        if text.is_empty() && mark.is_empty() && !say_none {
            // A header with only a picture has no text.
            if geo::hf_body(&self.m.hf_bodies, footer, kind, section, text).filter(|b| b.kind == kind && b.section == section).is_none() {
                return;
            }
        }
        let _ = write!(self.out, "{{\\{word}");
        if !mark.is_empty() {
            let _ = write!(
                self.out,
                "{{\\shp{{\\*\\shpinst\\shpleft0\\shptop0\\shpright8000\\shpbottom3200\\shpbxmargin\\shpbymargin\\shpwr3\\shpfblwtxt1{{\\sp{{\\sn shapeType}}{{\\sv 136}}}}{{\\sp{{\\sn gtextUNICODE}}{{\\sv {}}}}}{{\\sp{{\\sn rotation}}{{\\sv 20643840}}}}{{\\sp{{\\sn fillColor}}{{\\sv 12632256}}}}{{\\sp{{\\sn fLine}}{{\\sv 0}}}}{{\\sp{{\\sn posh}}{{\\sv 2}}}}{{\\sp{{\\sn posv}}{{\\sv 2}}}}{{\\sp{{\\sn wzName}}{{\\sv PowerPlusWaterMarkObject1}}}}}}}}",
                esc(mark)
            );
        }
        match geo::hf_body(&self.m.hf_bodies, footer, kind, section, text).cloned() {
            Some(b) => self.flow(&b.paras),
            None => {
                for line in text.split('\n') {
                    let _ = write!(self.out, "\\pard\\plain\\fs22 {}\\par ", tokens(line));
                }
            }
        }
        self.put("}");
    }

    /// Paragraphs that are not those of the body.
    fn flow(&mut self, ps: &[Para]) {
        let plan = self.plan(ps);
        for (p, l) in ps.iter().zip(&plan) {
            self.block(p, l.as_ref(), Vec::new(), 0, End::Par);
        }
    }

    fn block(&mut self, p: &Para, list: Option<&(usize, usize, String)>, ins: Inserts, depth: usize, end: End) {
        let in_table = if depth > 0 { format!("\\intbl{}", if depth > 1 { format!("\\itap{depth}") } else { String::new() }) } else { String::new() };
        let align = ["\\ql", "\\qc", "\\qr", "\\qj"][p.align.clamp(0, 3) as usize];
        let breaks = p.page_break && depth == 0;
        let page = if breaks && !p.col_break { "\\pagebb" } else { "" };
        let column = if breaks && p.col_break { "\\column " } else { "" };
        let extra: String = ins.iter().map(|i| i.1.as_str()).collect();
        let close = if end == End::Cell { if depth > 1 { "\\nestcell{\\nonesttables\\par}\n" } else { "\\cell\n" } } else { "\\par\n" };
        if let Some(im) = &p.image {
            let _ = write!(self.out, "\\pard{in_table}{align}{page}\\sa120 {column}{extra}");
            self.picture(im);
            self.put(close);
        } else if let Some(t) = &p.table {
            if t.col_count() > 0 {
                if breaks {
                    // A table has no break of its own.
                    self.put(if p.col_break { "\\pard\\plain\\fs2\\column " } else { "\\pard\\plain\\fs2\\page " });
                }
                self.put(&extra);
                self.table(t, depth + 1);
                self.put(if depth == 0 { "\\pard\n" } else { "" });
            }
        } else if let Some(b) = &p.text_box {
            let _ = write!(self.out, "\\pard\\plain{in_table}{page} {column}{extra}");
            self.text_box(b);
            self.put(close);
        } else {
            self.para(p, list, ins, &in_table, page, if depth > 1 { 2 } else { end as u8 }, end);
        }
    }

    // ------------------------------------------------------------------ paragraphs

    #[allow(clippy::too_many_arguments)]
    fn para(&mut self, p: &Para, list: Option<&(usize, usize, String)>, ins: Inserts, in_table: &str, page: &str, deep: u8, end: End) {
        let look = self.m.looks.of(p);
        let _ = write!(self.out, "\\pard\\plain{in_table}{}", style_word(p.style));
        self.para_look(p, &look, page);
        if let Some((ls, level, _)) = list {
            let _ = write!(self.out, "\\ls{ls}\\ilvl{level}");
        }
        self.letters(&look);
        if let Some((_, _, label)) = list {
            // For a program that does not know lists.
            let _ = write!(self.out, "{{\\listtext {}\\tab}}", esc(label));
        }
        if p.page_break && p.col_break && in_table.is_empty() {
            self.put("\\column ");
        }
        if let Some(im) = &p.mark {
            self.picture(im);
        }
        for f in p.geo.iter().flat_map(|g| &g.floats) {
            self.object(&f.art, f.w);
        }
        let mut ins = ins.into_iter().peekable();
        let mut at = 0;
        for r in p.runs.iter().filter(|r| r.object.is_none() || r.art.is_some()) {
            let mut rest = r.text.as_str();
            while let Some((k, _)) = ins.peek().filter(|(k, _)| *k < at + rest.len() || (*k == at && rest.is_empty())) {
                let cut = k.saturating_sub(at);
                let (a, b) = rest.split_at_checked(cut).unwrap_or((rest, ""));
                if !a.is_empty() {
                    self.run(r, a);
                }
                at += a.len();
                rest = b;
                if let Some((_, x)) = ins.next() {
                    self.put(&x);
                }
            }
            self.run(r, rest);
            at += rest.len();
        }
        ins.for_each(|(_, x)| self.put(&x));
        let mut mark = String::new();
        if p.hidden && !p.section_break {
            mark.push_str("\\v");
        }
        mark.push_str(&self.change(p.end_rev, p.end_by.as_deref()));
        let word = match (end, deep) { (End::Par, _) => "\\par", (End::Cell, 2) => "\\nestcell", _ => "\\cell" };
        let after = if word == "\\nestcell" { "{\\nonesttables\\par}" } else { "" };
        let _ = if mark.is_empty() { writeln!(self.out, "{word}{after}") } else { writeln!(self.out, "{{{mark}{word}}}{after}") };
    }

    /// The place of a paragraph and the lines around it, together with what its style says.
    fn para_look(&mut self, p: &Para, look: &Look, page: &str) {
        self.put(["\\ql", "\\qc", "\\qr", "\\qj"][p.align.clamp(0, 3) as usize]);
        if p.keep_next.unwrap_or(look.keep_next) {
            self.put("\\keepn");
        }
        if p.keep_lines.unwrap_or(look.keep_lines) {
            self.put("\\keep");
        }
        match p.widow {
            Some(true) => self.put("\\widctlpar"),
            Some(false) => self.put("\\nowidctlpar"),
            None => {}
        }
        self.put(page);
        if p.no_line_numbers {
            self.put("\\noline");
        }
        let place = geo::place(p, look);
        let before = p.before.unwrap_or(look.before);
        if before != 0.0 || p.before.is_some() {
            let _ = write!(self.out, "\\sb{}", tw(before));
        }
        match place.line {
            Some(LineRule::Exact(v)) => _ = write!(self.out, "\\sl-{}\\slmult0", tw(v)),
            Some(LineRule::AtLeast(v)) => _ = write!(self.out, "\\sl{}\\slmult0", tw(v)),
            None if place.spacing != 1.0 || p.line.is_some() => _ = write!(self.out, "\\sl{}\\slmult1", kt::round(place.spacing * 240.0)),
            None => {}
        }
        let (mut left, mut first) = (place.left, place.first);
        if lists::is_list(p) && place.level.is_none() {
            (left, first) = (if left != 0.0 { left } else { 36.0 + 18.0 * p.level.clamp(0, lists::MAX) as f32 }, if first != 0.0 { first } else { -18.0 });
        }
        for (word, v) in [("fi", first), ("li", left), ("ri", place.right)] {
            if v != 0.0 {
                let _ = write!(self.out, "\\{word}{}", tw(v));
            }
        }
        let _ = write!(self.out, "\\sa{}", tw(p.after.unwrap_or(look.after)));
        for s in &place.stops {
            let kind = match s.kind { StopKind::Centre => "\\tqc", StopKind::Right => "\\tqr", StopKind::Decimal => "\\tqdec", _ => "" };
            let lead = match s.lead { Some('.') => "\\tldot", Some('-') => "\\tlhyph", Some('_') => "\\tlul", Some('·') => "\\tlmdot", _ => "" };
            let _ = write!(self.out, "{kind}{lead}\\tx{}", tw(s.at));
        }
        for (r, side) in place.rules.iter().zip(["t", "l", "b", "r"]) {
            if r.width > 0.0 {
                let _ = write!(self.out, "\\brdr{side}");
                self.line(r);
            }
        }
        if place.shade != 0 {
            let c = self.color(place.shade);
            let _ = write!(self.out, "\\cbpat{c}");
        }
        if p.style.is_heading() {
            let _ = write!(self.out, "\\outlinelevel{}", p.style.outline() - 1);
        }
    }

    fn line(&mut self, r: &Rule) {
        let c = self.color(r.color);
        let kind = ["s", "db", "dash", "dot"][usize::from(r.kind.min(3))];
        let _ = write!(self.out, "\\brdr{kind}\\brdrw{}", tw(r.each()).max(1));
        if r.space > 0.0 {
            let _ = write!(self.out, "\\brsp{}", tw(r.space));
        }
        if c > 0 {
            let _ = write!(self.out, "\\brdrcf{c}");
        }
    }

    /// The letters of a style, for the runs that say nothing else.
    fn letters(&mut self, look: &Look) {
        if !look.font.is_empty() && look.font != self.fonts[0] {
            let f = self.font(&look.font);
            let _ = write!(self.out, "\\f{f}");
        }
        let c = self.color(look.color);
        if c > 0 {
            let _ = write!(self.out, "\\cf{c}");
        }
        let _ = write!(self.out, "\\fs{} ", kt::round(look.size_pt * 2.0));
        if look.bold {
            self.put("\\b ");
        }
        if look.italic {
            self.put("\\i ");
        }
    }

    fn change(&mut self, rev: i32, by: Option<&RevBy>) -> String {
        if rev == 0 {
            return String::new();
        }
        let author = by.map_or("", |b| b.author.as_str());
        let a = if author.is_empty() {
            0
        } else {
            self.authors.iter().position(|x| x == author).unwrap_or_else(|| {
                self.authors.push(author.into());
                self.authors.len() - 1
            })
        };
        let at = by.map_or(0, |b| super::date_number(&b.date));
        if rev == 2 { format!("\\deleted\\revauthdel{a}\\revdttmdel{at}") } else { format!("\\revised\\revauth{a}\\revdttm{at}") }
    }

    fn run(&mut self, r: &Run, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut g = String::from("{");
        if r.b {
            g.push_str("\\b");
        } else if r.off & Run::NOT_BOLD != 0 {
            g.push_str("\\b0");
        }
        if r.i {
            g.push_str("\\i");
        } else if r.off & Run::NOT_ITALIC != 0 {
            g.push_str("\\i0");
        }
        if r.u {
            g.push_str(match r.u_style { 1 => "\\uldb", 2 => "\\uld", 3 => "\\ulwave", 4 => "\\uldash", _ => "\\ul" });
        }
        if r.spacing != 0.0 {
            let _ = write!(g, "\\expndtw{}", tw(r.spacing));
        }
        for (on, word) in [(r.small_caps, "\\scaps"), (r.strike && !r.double_strike, "\\strike"), (r.double_strike, "\\striked1"), (r.caps, "\\caps"), (r.hidden, "\\v")] {
            if on {
                g.push_str(word);
            }
        }
        if let Some(f) = &r.font {
            let _ = write!(g, "\\f{}", self.font(f));
        }
        if r.size > 0.0 {
            let _ = write!(g, "\\fs{}", kt::round(r.size * 2.0));
        }
        if r.color != 0 {
            let _ = write!(g, "\\cf{}", self.color(r.color));
        } else if r.off & Run::NOT_COLOR != 0 {
            g.push_str("\\cf0");
        }
        if r.hl != 0 {
            let _ = write!(g, "\\highlight{}", self.color(r.hl));
        }
        g.push_str(["", "\\super", "\\sub"][r.va.clamp(0, 2) as usize]);
        g.push_str(&self.change(r.rev, r.by.as_deref()));
        if g.len() > 1 {
            g.push(' ');
        }
        if let Some(link) = &r.link {
            let (local, to) = match link.strip_prefix('#') { Some(l) => ("\\\\l ", l), None => ("", link.as_str()) };
            let _ = write!(self.out, "{{\\field{{\\*\\fldinst HYPERLINK {local}\"{}\"}}{{\\fldrslt ", esc(to));
        }
        self.put(&g);
        for (k, part) in text.split(PIC).enumerate() {
            if k > 0 {
                match &r.art {
                    Some(i) => self.object(&i.art, i.w),
                    None => self.put("\\u-4?"),
                }
            }
            let t = self.marked(part);
            self.put(&t);
        }
        self.put(if r.link.is_some() { "}}}" } else { "}" });
    }

    /// The text with each note where its mark is: the mark (`\chftn`) and the text of the note.
    fn marked(&mut self, t: &str) -> String {
        let mut o = String::new();
        for (piece, n) in endnotes::split(t, self.m.endnotes.len()) {
            if n > 0 {
                o.push_str(&if std::mem::replace(&mut self.end[n - 1], true) { esc(&piece) } else { note_group(&self.m.endnotes[n - 1], true) });
                continue;
            }
            for (piece, n) in notes::split(&piece, self.m.footnotes.len()) {
                if n > 0 && !self.foot[n - 1] {
                    self.foot[n - 1] = true;
                    o.push_str(&note_group(&self.m.footnotes[n - 1], false));
                } else {
                    o.push_str(&tokens(&piece));
                }
            }
        }
        o
    }

    /// The comments and the bookmarks of each paragraph.
    fn inserts(&mut self) -> HashMap<usize, Inserts> {
        let mut out: HashMap<usize, Inserts> = HashMap::new();
        let last = self.m.paras.len().saturating_sub(1);
        for b in &self.m.bookmarks {
            let name = esc(&b.name);
            out.entry(b.para.unwrap_or(0).min(last)).or_default().push((0, format!("{{\\*\\bkmkstart {name}}}{{\\*\\bkmkend {name}}}")));
        }
        for (k, c) in self.m.comments.iter().enumerate() {
            let at = c.para.unwrap_or(last).min(last);
            let text = self.m.paras.get(at).map(Para::text).unwrap_or_default();
            let ins = out.entry(at).or_default();
            let from = if c.quote.is_empty() { None } else { text.find(&c.quote) };
            if let Some(from) = from {
                ins.push((from, format!("{{\\*\\atrfstart {k}}}")));
                ins.push((from + c.quote.len(), format!("{{\\*\\atrfend {k}}}{}", comment(c, Some(k)))));
            } else {
                ins.push((text.len(), comment(c, None)));
            }
        }
        out.values_mut().for_each(|v| v.sort_by_key(|i| i.0));
        out
    }

    // ------------------------------------------------------------------ pictures and boxes

    /// A picture of this width in points; of shapes the words.
    fn object(&mut self, a: &geo::Art, w: f32) {
        match a {
            geo::Art::Picture(im) => self.picture(&Image { frac: (w / self.width.max(1.0)).clamp(0.01, 1.0), ..im.clone() }),
            geo::Art::Shapes(_) => self.put(&esc(&a.text())),
        }
    }

    fn picture(&mut self, im: &Image) {
        let w = kt::round(self.width * im.frac * 20.0).max(1);
        let (cw, ch) = ((1.0 - im.crop_l - im.crop_r).max(0.05), (1.0 - im.crop_t - im.crop_b).max(0.05));
        let h = if im.w > 0 { kt::round(w as f32 * (im.h as f32 * ch) / (im.w as f32 * cw)) } else { w };
        // The size of the whole picture, before its edges are cut.
        let (full_w, full_h) = (kt::round(w as f32 / cw), kt::round(h as f32 / ch));
        let b = im.bytes.as_slice();
        let (kind, data) = if b.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) {
            ("\\wmetafile8", b.get(22..).unwrap_or(b))
        } else if b.starts_with(&[1, 0, 9, 0]) {
            ("\\wmetafile8", b)
        } else if b.get(40..44) == Some(b" EMF") {
            ("\\emfblip", b)
        } else if im.ext == "jpeg" {
            ("\\jpegblip", b)
        } else {
            ("\\pngblip", b)
        };
        // A drawing has its size in hundredths of a millimetre.
        let (px_w, px_h) = if im.w > 0 { (im.w, im.h) } else { (kt::round(full_w as f32 * 127.0 / 72.0), kt::round(full_h as f32 * 127.0 / 72.0)) };
        let _ = write!(self.out, "{{\\pict{kind}\\picw{px_w}\\pich{px_h}\\picwgoal{full_w}\\pichgoal{full_h}");
        for (word, v, of) in [("l", im.crop_l, full_w), ("r", im.crop_r, full_w), ("t", im.crop_t, full_h), ("b", im.crop_b, full_h)] {
            if v != 0.0 {
                let _ = write!(self.out, "\\piccrop{word}{}", kt::round(v * of as f32));
            }
        }
        self.put("\n");
        self.out.reserve(data.len() * 2 + data.len() / 64);
        for (k, b) in data.iter().enumerate() {
            self.out.push(HEX[usize::from(b >> 4)] as char);
            self.out.push(HEX[usize::from(b & 15)] as char);
            if k % 64 == 63 {
                self.out.push('\n');
            }
        }
        self.put("}");
    }

    fn text_box(&mut self, b: &TextBox) {
        let kind = match b.shape { 1 => 2, 2 => 3, 3 => 20, _ => 202 };
        let lines = b.text.split('\n').count() as i32;
        let _ = write!(
            self.out,
            "{{\\shp{{\\*\\shpinst\\shpleft0\\shptop0\\shpright{}\\shpbottom{}\\shpbxcolumn\\shpbypara\\shpwr1{{\\sp{{\\sn shapeType}}{{\\sv {kind}}}}}",
            tw(self.width * 0.6),
            200 + lines * 300
        );
        if b.fill != 0 {
            let _ = write!(self.out, "{{\\sp{{\\sn fillColor}}{{\\sv {}}}}}{{\\sp{{\\sn fFilled}}{{\\sv 1}}}}", blue_first(b.fill));
        }
        if !b.text.is_empty() {
            let _ = write!(self.out, "{{\\shptxt \\pard\\plain\\fs22 {}\\par}}", esc(&b.text).replace("\\line ", "\\par "));
        }
        self.put("}}");
    }

    // ------------------------------------------------------------------ tables

    fn table(&mut self, t: &Table, depth: usize) {
        let (rows, cols) = (t.rows.len(), t.col_count());
        let place = t.place.as_deref();
        let width = place.map(|p| p.width).filter(|w| *w > 0.0).unwrap_or(self.width);
        let left = place.map_or(0.0, |p| p.x);
        let mut acc = 0.0;
        let ends: Vec<i32> = t.fractions().iter().map(|f| { acc += f; tw(left + width * acc) }).collect();
        // The cell that covers each cell of a merge.
        let mut covered: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
        for ((r, c), (rs, cs)) in &t.spans {
            let (r, c) = (*r as usize, *c as usize);
            for y in r..(r + *rs as usize).min(rows) {
                for x in c..(c + *cs as usize).min(cols) {
                    if (y, x) != (r, c) {
                        covered.insert((y, x), (r, c));
                    }
                }
            }
        }
        let span = |r: usize, c: usize| t.spans.iter().find(|s| s.0 == (r as u32, c as u32)).map_or((1, 1), |s| (s.1 .0 as usize, s.1 .1 as usize));
        let find = |v: &[((u32, u32), i32)], r: usize, c: usize| v.iter().find(|e| e.0 == (r as u32, c as u32)).map_or(0, |e| e.1);
        let base = place.map_or([0.0, t.cell_pad, 0.0, t.cell_pad], |p| p.pads);
        for r in 0..rows {
            // The properties of the row, then its cells.
            let outer = std::mem::take(&mut self.out);
            let _ = write!(self.out, "\\trowd\\trgaph{}\\trleft{}", tw(base[1].min(base[3])), tw(left));
            if r == 0 && t.repeat_header {
                self.put("\\trhdr");
            }
            if let Some(p) = place {
                self.put(["", "\\trqc", "\\trqr"][p.align.clamp(0, 2) as usize]);
                if p.whole.contains(&(r as u32)) {
                    self.put("\\trkeep");
                }
                if let Some((_, h, exact)) = p.heights.iter().find(|h| h.0 == r as u32) {
                    let _ = write!(self.out, "\\trrh{}{}", if *exact { "-" } else { "" }, tw(*h));
                }
            }
            for (v, side) in base.iter().zip(["t", "l", "b", "r"]) {
                if *v != 0.0 {
                    let _ = write!(self.out, "\\trpadd{side}{}\\trpaddf{side}3", tw(*v));
                }
            }
            let mut cells: Vec<(usize, bool)> = Vec::new();
            let mut c = 0;
            while c < cols {
                let over = covered.get(&(r, c)).copied();
                let top = over.unwrap_or((r, c));
                if top.0 == r && top.1 != c {
                    c += 1;
                    continue;
                }
                let (rs, cs) = span(top.0, top.1);
                if rs > 1 {
                    self.put(if over.is_some() { "\\clvmrg" } else { "\\clvmgf" });
                }
                self.put(["", "\\clvertalc", "\\clvertalb"][find(&t.v_align, r, c).clamp(0, 2) as usize]);
                self.put(["", "\\cltxbtlr", "\\cltxtbrl"][find(&t.text_dir, r, c).clamp(0, 2) as usize]);
                let last = (c + cs).min(cols);
                for (k, side) in ["t", "l", "b", "r"].iter().enumerate() {
                    let e = edge(t, (r, c), k, (r + 1 == rows, last == cols));
                    if e.width > 0.0 {
                        let _ = write!(self.out, "\\clbrdr{side}");
                        self.line(&Rule { width: e.width, color: e.color, space: 0.0, kind: t.border_style.clamp(0, 3) as u8 });
                    }
                }
                let shade = find(&t.shading, r, c);
                if shade != 0 {
                    let s = self.color(shade);
                    let _ = write!(self.out, "\\clcbpat{s}");
                }
                if let Some((_, p)) = place.and_then(|p| p.cell_pads.iter().find(|e| e.0 == (r as u32, c as u32))) {
                    // Word writes the space over and at the left of a cell under each other's names.
                    let _ = write!(self.out, "\\clpadl{}\\clpadfl3\\clpadt{}\\clpadft3\\clpadb{}\\clpadfb3\\clpadr{}\\clpadfr3", tw(p[0]), tw(p[1]), tw(p[2]), tw(p[3]));
                }
                let _ = write!(self.out, "\\cellx{}", ends[last - 1]);
                cells.push((c, over.is_some()));
                c = last;
            }
            let def = std::mem::replace(&mut self.out, outer);
            if depth == 1 {
                self.put(&def);
                self.put("\n");
            }
            let mut inner = false;
            for (c, over) in cells {
                inner |= self.cell(t, r, c, over, depth);
            }
            match depth {
                1 if inner => _ = writeln!(self.out, "{{{def}\\row}}"),
                1 => self.put("\\row\n"),
                _ => _ = writeln!(self.out, "{{\\*\\nesttableprops{def}\\nestrow}}{{\\nonesttables\\par}}"),
            }
        }
    }

    /// The paragraphs of a cell. True when it has a table in it.
    fn cell(&mut self, t: &Table, r: usize, c: usize, over: bool, depth: usize) -> bool {
        let start = format!("\\pard\\plain\\intbl{}", if depth > 1 { format!("\\itap{depth}") } else { String::new() });
        let end = if depth > 1 { "\\nestcell{\\nonesttables\\par}\n" } else { "\\cell\n" };
        if over {
            self.put(&start);
            self.put(end);
            return false;
        }
        let Some(ps) = t.rich_at(r, c).filter(|ps| !ps.is_empty()) else {
            let text = t.rows.get(r).and_then(|row| row.get(c)).cloned().unwrap_or_default();
            let size = kt::round(self.m.looks.body().size_pt * 2.0);
            let _ = write!(self.out, "{start}\\fs{size} ");
            let lines: Vec<String> = text.split('\n').map(|l| self.marked(l)).collect();
            self.put(&lines.join("\\par "));
            self.put(end);
            return false;
        };
        let plan = self.plan(ps);
        for (k, p) in ps.iter().enumerate() {
            // A table does not end a cell: an empty paragraph after it does.
            let last = k + 1 == ps.len() && p.table.is_none();
            self.block(p, plan[k].as_ref(), Vec::new(), depth, if last { End::Cell } else { End::Par });
        }
        if ps.last().is_some_and(|p| p.table.is_some()) {
            self.put(&start);
            self.put(end);
        }
        ps.iter().any(|p| p.table.is_some())
    }

    // ------------------------------------------------------------------ lists and styles

    /// The override, the level and the label of each list item. A list that starts again, or with another number, gets an
    /// override of its own.
    fn plan(&mut self, ps: &[Para]) -> Vec<Option<(usize, usize, String)>> {
        let counts = geo::counts(ps);
        let bullet = |l: i32| self.m.looks.bullet(l);
        let labels = geo::labels(ps, &bullet);
        let mut out = Vec::with_capacity(ps.len());
        for ((p, count), label) in ps.iter().zip(counts).zip(labels) {
            let Some(count) = count else {
                out.push(None);
                continue;
            };
            let (key, level, shape) = match geo::shape_of(p) {
                Some((s, l)) => (Arc::as_ptr(s) as usize, l, Some(s.clone())),
                None => (usize::from(p.style == PStyle::Number), p.level.clamp(0, lists::MAX) as usize, None),
            };
            let k = match self.by_shape.get(&key) {
                Some(k) => *k,
                None => {
                    let shape = shape.unwrap_or_else(|| Arc::new(self.app_list(key == 1)));
                    self.lists.push(ListOut { shape, ..Default::default() });
                    self.by_shape.insert(key, self.lists.len() - 1);
                    self.overs.push((self.lists.len() - 1, None));
                    self.lists.last_mut().into_iter().for_each(|l| l.now = self.overs.len());
                    self.lists.len() - 1
                }
            };
            let l = &mut self.lists[k];
            let level = level.min(l.shape.levels.len().max(1) - 1);
            for (j, up) in l.counts.iter_mut().enumerate().take(level) {
                up.get_or_insert(l.shape.levels[j].start);
            }
            let next = l.counts[level].map_or(l.shape.levels.get(level).map_or(1, |v| v.start), |n| n + 1);
            let want = count[level];
            if want > 0 && want != next {
                self.overs.push((k, Some((level, want))));
                l.now = self.overs.len();
            }
            l.counts[level] = Some(if want > 0 { want } else { next });
            l.counts.iter_mut().skip(level + 1).for_each(|c| *c = None);
            out.push(Some((l.now, level, label)));
        }
        out
    }

    /// The list that an item of the app has: 1. a. i. or the bullets.
    fn app_list(&self, numbers: bool) -> ListShape {
        let level = |l: i32| ListLevel {
            left: 36.0 + 18.0 * l as f32,
            first: -18.0,
            format: if numbers { ["decimal", "lowerLetter", "lowerRoman"][l as usize % 3] } else { "bullet" }.into(),
            text: if numbers { format!("%{}.", l + 1) } else { self.m.looks.bullet(l) },
            start: 1,
            ..Default::default()
        };
        ListShape { levels: (0..=lists::MAX).map(level).collect() }
    }

    fn list_tables(&mut self) {
        if self.lists.is_empty() {
            return;
        }
        self.put("{\\*\\listtable");
        let shapes: Vec<Arc<ListShape>> = self.lists.iter().map(|l| l.shape.clone()).collect();
        for (k, s) in shapes.iter().enumerate() {
            let _ = write!(self.out, "{{\\list\\listtemplateid{}{}", k + 1, if s.levels.len() == 1 { "\\listsimple1" } else { "" });
            for l in &s.levels {
                let n = format_number(&l.format);
                let _ = write!(self.out, "{{\\listlevel\\levelnfc{n}\\levelnfcn{n}\\leveljc{0}\\leveljcn{0}\\levelfollow{1}\\levelstartat{2}", l.align.clamp(0, 2), l.after, l.start.max(0));
                if l.legal {
                    self.put("\\levellegal1");
                }
                // The text with its length, and the places of the numbers in it.
                let (mut text, mut places, mut len) = (String::new(), String::new(), 0);
                let mut rest = l.text.as_str();
                while let Some(c) = rest.chars().next() {
                    len += 1;
                    let digit = rest.strip_prefix('%').and_then(|r| r.chars().next()).and_then(|d| d.to_digit(10)).filter(|d| (1..=9).contains(d) && n != 23);
                    if let Some(d) = digit {
                        let _ = write!(text, "\\'{:02x}", d - 1);
                        let _ = write!(places, "\\'{len:02x}");
                        rest = &rest[2..];
                    } else {
                        text.push_str(&esc(&c.to_string()));
                        rest = &rest[c.len_utf8()..];
                    }
                }
                let _ = write!(self.out, "{{\\leveltext\\'{:02x}{text};}}{{\\levelnumbers{places};}}", len.min(255));
                if !l.font.is_empty() {
                    let f = self.font(&l.font);
                    let _ = write!(self.out, "\\f{f}");
                }
                for (on, word) in [(l.bold == Some(true), "\\b"), (l.italic == Some(true), "\\i")] {
                    if on {
                        self.put(word);
                    }
                }
                if l.size > 0.0 {
                    let _ = write!(self.out, "\\fs{}", kt::round(l.size * 2.0));
                }
                let c = self.color(l.color);
                if c > 0 {
                    let _ = write!(self.out, "\\cf{c}");
                }
                let _ = write!(self.out, "\\fi{}\\li{}", tw(l.first), tw(l.left));
                if let Some(s) = l.stop {
                    let _ = write!(self.out, "\\tx{}", tw(s));
                }
                self.put("}");
            }
            let _ = write!(self.out, "{{\\listname ;}}\\listid{}}}", k + 1);
        }
        self.put("}{\\*\\listoverridetable");
        for (k, (list, start)) in self.overs.iter().enumerate() {
            let n = start.map_or(0, |s| s.0 + 1);
            let _ = write!(self.out, "{{\\listoverride\\listid{}\\listoverridecount{n}", list + 1);
            for l in 0..n {
                match start {
                    Some((level, at)) if *level == l => _ = write!(self.out, "{{\\lfolevel\\listoverridestartat\\levelstartat{at}}}"),
                    _ => self.out.push_str("{\\lfolevel}"),
                }
            }
            let _ = write!(self.out, "\\ls{}}}", k + 1);
        }
        self.put("}");
    }

    /// The styles that the document uses.
    fn styles(&mut self) {
        let mut used: Vec<PStyle> = vec![PStyle::Body];
        for p in &self.m.paras {
            if !p.is_block() && !matches!(p.style, PStyle::Bullet | PStyle::Number) && !used.contains(&p.style) {
                used.push(p.style);
            }
        }
        self.put("{\\stylesheet");
        for s in used {
            let look = self.m.looks.style(s).cloned().unwrap_or_default();
            let _ = write!(self.out, "{{{}", if s == PStyle::Body { "\\s0" } else { style_word(s) });
            self.para_look(&Para::new(s, Vec::new()), &look, "");
            self.letters(&look);
            let _ = write!(self.out, "{}{};}}", if s == PStyle::Body { "" } else { "\\sbasedon0\\snext0 " }, style_name(s));
        }
        self.put("}\n");
    }
}

fn style_name(s: PStyle) -> &'static str {
    match s {
        PStyle::Title => "Title",
        PStyle::Subtitle => "Subtitle",
        PStyle::H1 => "heading 1",
        PStyle::H2 => "heading 2",
        PStyle::H3 => "heading 3",
        PStyle::H4 => "heading 4",
        PStyle::H5 => "heading 5",
        PStyle::H6 => "heading 6",
        PStyle::Quote => "Quote",
        PStyle::Code => "HTML Preformatted",
        _ => "Normal",
    }
}

fn style_word(s: PStyle) -> &'static str {
    match s {
        PStyle::H1 => "\\s1",
        PStyle::H2 => "\\s2",
        PStyle::H3 => "\\s3",
        PStyle::H4 => "\\s4",
        PStyle::H5 => "\\s5",
        PStyle::H6 => "\\s6",
        PStyle::Title => "\\s15",
        PStyle::Subtitle => "\\s16",
        PStyle::Quote => "\\s17",
        PStyle::Code => "\\s18",
        _ => "",
    }
}

/// A colour with blue in front, as shapes have it.
fn blue_first(c: i32) -> i32 {
    (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16) & 0xFF
}

/// The text of a header with its page numbers as fields.
fn tokens(t: &str) -> String {
    let mut o = String::new();
    let mut rest = t;
    while let Some(at) = rest.find("{PAGE") {
        let (a, b) = rest.split_at(at);
        o.push_str(&esc(a));
        let (token, field) = if b.starts_with(notes::PAGES) { (notes::PAGES, "NUMPAGES") } else if b.starts_with(notes::PAGE) { (notes::PAGE, "PAGE") } else { ("{", "") };
        if field.is_empty() {
            o.push_str("\\{");
        } else {
            let _ = write!(o, "{{\\field{{\\*\\fldinst {field}}}{{\\fldrslt 1}}}}");
        }
        rest = &b[token.len()..];
    }
    o.push_str(&esc(rest));
    o
}

fn note_group(note: &str, end: bool) -> String {
    let kind = if end { "\\ftnalt" } else { "" };
    format!("{{\\super\\chftn}}{{\\footnote{kind}\\pard\\plain\\fs20 {{\\super\\chftn}} {}\\par}}", esc(note).replace("\\line ", "\\par "))
}

fn comment(c: &Comment, range: Option<usize>) -> String {
    let short: String = c.author.split_whitespace().filter_map(|w| w.chars().next()).take(3).collect();
    let id = range.map_or(String::new(), |k| format!("{{\\*\\atnref {k}}}"));
    let at = super::date_number(&c.date);
    let date = if at != 0 { format!("{{\\*\\atndate {at}}}") } else { String::new() };
    format!("{{\\*\\atnid {}}}{{\\*\\atnauthor {}}}\\chatn{{\\*\\annotation{id}{date}\\pard\\plain\\fs20 {}\\par}}", esc(&short), esc(&c.author), esc(&c.text).replace("\\line ", "\\par "))
}

/// The line at one side of a cell: its own, else that of the table. `last`: the cell is in the last row, in the last column.
fn edge(t: &Table, (r, c): (usize, usize), side: usize, last: (bool, bool)) -> Edge {
    if let Some(e) = t.place.as_ref().and_then(|p| p.edges.iter().find(|e| e.0 == (r as u32, c as u32))).and_then(|e| e.1[side]) {
        return e;
    }
    let inside = match side { geo::TOP => r > 0, geo::LEFT => c > 0, geo::BOTTOM => !last.0, _ => !last.1 };
    let k = if !inside { side } else if side == geo::TOP || side == geo::BOTTOM { 4 } else { 5 };
    match t.lines.get(k) {
        Some(e) => *e,
        None if t.borders => Edge { width: if t.border_style == 4 { 1.5 } else { 0.5 }, color: 0 },
        None => Edge::default(),
    }
}
