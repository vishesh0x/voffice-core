//! Copies between the app's editing model ([`crate::doc::Doc`], shared with the file readers and writers) and the word
//! processor model of this module ([`Document`]), so the Docs features (HTML, EPUB, comparison, statistics) work on what the
//! app has open.
//!
//! Each paragraph of a `Doc` becomes one block (a picture paragraph an image block, a table paragraph a table block), so a
//! block index is the paragraph index both ways. What `Doc` cannot hold (thick / words-only underlines, the lines of one cell and
//! the like) is mapped to the nearest thing it has.

use super::model::*;
use crate::doc as d;

const THIN: BorderLine = BorderLine { width: 0.5, color: 0xFF00_0000, style: 1 };
/// A comment that is not on a paragraph.
const NO_ANCHOR: u32 = u32::MAX;

fn style_in(s: d::PStyle) -> ParaStyle {
    match s {
        d::PStyle::Body => ParaStyle::Body,
        d::PStyle::Title => ParaStyle::Title,
        d::PStyle::Subtitle => ParaStyle::Subtitle,
        d::PStyle::H1 => ParaStyle::Heading(1),
        d::PStyle::H2 => ParaStyle::Heading(2),
        d::PStyle::H3 => ParaStyle::Heading(3),
        d::PStyle::H4 => ParaStyle::Heading(4),
        d::PStyle::Bullet => ParaStyle::Bullet,
        d::PStyle::Number => ParaStyle::Number,
        d::PStyle::Quote => ParaStyle::Quote,
        d::PStyle::Code => ParaStyle::Code,
        d::PStyle::H5 => ParaStyle::Heading(5),
        d::PStyle::H6 => ParaStyle::Heading(6),
    }
}

fn style_out(s: &ParaStyle) -> d::PStyle {
    match s {
        ParaStyle::Body | ParaStyle::Custom(_) => d::PStyle::Body,
        ParaStyle::Title => d::PStyle::Title,
        ParaStyle::Subtitle => d::PStyle::Subtitle,
        ParaStyle::Heading(1) => d::PStyle::H1,
        ParaStyle::Heading(2) => d::PStyle::H2,
        ParaStyle::Heading(3) => d::PStyle::H3,
        ParaStyle::Heading(4) => d::PStyle::H4,
        ParaStyle::Heading(5) => d::PStyle::H5,
        ParaStyle::Heading(0) => d::PStyle::H1,
        ParaStyle::Heading(_) => d::PStyle::H6,
        ParaStyle::Bullet => d::PStyle::Bullet,
        ParaStyle::Number => d::PStyle::Number,
        ParaStyle::Quote => d::PStyle::Quote,
        ParaStyle::Code => d::PStyle::Code,
    }
}

fn run_in(r: &d::Run) -> Run {
    Run {
        text: r.text.clone(),
        bold: r.b,
        italic: r.i,
        underline: if !r.u {
            Underline::None
        } else {
            match r.u_style {
                1 => Underline::Double,
                2 => Underline::Dotted,
                3 => Underline::Wavy,
                4 => Underline::Dashed,
                _ => Underline::Single,
            }
        },
        strike: r.strike,
        size: r.size,
        color: r.color as u32,
        font: r.font.clone(),
        highlight: r.hl as u32,
        vert: r.va.clamp(0, 2) as u8,
        spacing: r.spacing,
        small_caps: r.small_caps,
        double_strike: r.double_strike,
        all_caps: r.caps,
        hidden: r.hidden,
        link: r.link.clone(),
        rev: r.rev.clamp(0, 2) as u8,
        ..Default::default()
    }
}

fn run_out(r: &Run) -> d::Run {
    d::Run {
        object: None,
        text: r.text.clone(),
        b: r.bold,
        i: r.italic,
        u: r.underline != Underline::None,
        // Thick and words-only underlines have no `Doc` kind: they come back single.
        u_style: match r.underline {
            Underline::Double => 1,
            Underline::Dotted => 2,
            Underline::Wavy => 3,
            Underline::Dashed => 4,
            _ => 0,
        },
        size: r.size,
        color: r.color as i32,
        font: r.font.clone(),
        strike: r.strike && !r.double_strike,
        hl: r.highlight as i32,
        va: r.vert as i32,
        link: r.link.clone(),
        rev: r.rev as i32,
        by: r.by.clone().filter(|_| r.rev != 0),
        math: None,
        field: None,
        art: None,
        code: None,
        marks: None,
        off: 0,
        more: None,
        control: None,
        spacing: r.spacing,
        small_caps: r.small_caps,
        double_strike: r.double_strike,
        caps: r.all_caps,
        hidden: r.hidden,
    }
}

fn para_in(p: &d::Para) -> Paragraph {
    let style = match (&p.style, &p.style_id) {
        (d::PStyle::Body, Some(id)) if !id.is_empty() => ParaStyle::Custom(id.clone()),
        (s, _) => style_in(*s),
    };
    Paragraph {
        style,
        runs: p.runs.iter().filter(|r| !r.is_object()).map(run_in).collect(),
        align: p.align.clamp(0, 3) as u8,
        level: p.level.clamp(0, 8) as u8,
        before: p.before,
        after: p.after,
        line: p.line,
        indent: p.indent,
        first_line: p.first_line,
        page_break_before: p.page_break,
        style_id: p.style_id.clone(),
        ..Default::default()
    }
}

fn para_out(p: &Paragraph) -> d::Para {
    let mut q = d::Para::new(style_out(&p.style), p.runs.iter().map(run_out).collect());
    q.style_id = match &p.style {
        ParaStyle::Custom(id) => Some(id.clone()),
        _ => p.style_id.clone(),
    };
    q.align = p.align as i32;
    q.level = p.level as i32;
    q.before = p.before;
    q.after = p.after;
    q.line = p.line;
    q.indent = p.indent;
    q.first_line = p.first_line;
    q.page_break = p.page_break_before;
    q.geo = p.geo.clone();
    q.start = p.start;
    q
}

/// True when the cell is plain text (body paragraphs of unformatted runs), so the string grid holds all of it.
fn plain_cell(c: &Cell) -> bool {
    c.paras.iter().all(|p| {
        p.style == ParaStyle::Body
            && p.align == 0
            && p.runs.iter().all(|r| r.same_format(&Run::default()))
    })
}

fn table_in(t: &d::Table) -> Table {
    let cols = t.col_count();
    let rows = t
        .rows
        .iter()
        .enumerate()
        .map(|(ri, row)| TableRow {
            cells: (0..cols)
                .map(|ci| {
                    let mut c = match t.rich_at(ri, ci) {
                        Some(ps) => Cell { paras: ps.iter().map(para_in).collect(), ..Default::default() },
                        None => Cell::with_text(row.get(ci).map(String::as_str).unwrap_or("")),
                    };
                    let at = (ri as u32, ci as u32);
                    c.shading = t.shading.iter().find(|s| s.0 == at).map_or(0, |s| s.1 as u32);
                    c.v_align = t.v_align.iter().find(|s| s.0 == at).map_or(0, |s| s.1.clamp(0, 2) as u8);
                    for &((r, k), (rs, cs)) in &t.spans {
                        if (r, k) == at {
                            (c.row_span, c.col_span) = (rs.max(1), cs.max(1));
                        } else if (r..r.saturating_add(rs)).contains(&at.0) && (k..k.saturating_add(cs)).contains(&at.1) {
                            c.covered = true;
                        }
                    }
                    c
                })
                .collect(),
            ..Default::default()
        })
        .collect();
    let (borders, inner) = if t.borders { (Borders::all(THIN), THIN) } else { (Borders::default(), BorderLine::default()) };
    Table { rows, widths: t.widths.clone(), borders, inner, ..Default::default() }
}

fn table_out(t: &Table) -> d::Table {
    let rows: Vec<Vec<String>> = t.rows.iter().map(|r| r.cells.iter().map(Cell::text).collect()).collect();
    let borders = !t.borders.is_empty() || t.inner.width > 0.0;
    let widths = if t.widths.is_empty() { None } else { Some(t.widths.clone()) };
    let mut out = d::Table::new(rows, borders, widths);
    for (ri, r) in t.rows.iter().enumerate() {
        for (ci, c) in r.cells.iter().enumerate() {
            let at = (ri as u32, ci as u32);
            if c.shading != 0 {
                out.shading.push((at, c.shading as i32));
            }
            if c.v_align != 0 {
                out.v_align.push((at, i32::from(c.v_align)));
            }
            if !c.covered && (c.row_span > 1 || c.col_span > 1) {
                out.spans.push((at, (c.row_span.max(1), c.col_span.max(1))));
            }
            if !plain_cell(c) {
                out.rich.push(((ri as u32, ci as u32), c.paras.iter().map(para_out).collect()));
            }
        }
    }
    if t.padding > 0.0 {
        out.cell_pad = t.padding;
    }
    out.repeat_header = t.rows.len() > 1 && t.rows[0].header;
    out.fit_spans();
    out
}

fn image_in(i: &d::Image) -> Image {
    Image {
        bytes: i.bytes.clone(),
        ext: i.ext.clone(),
        width_px: i.w.max(0) as u32,
        height_px: i.h.max(0) as u32,
        frac: i.frac,
        ..Default::default()
    }
}

fn image_out(i: &Image) -> d::Image {
    d::Image { bytes: i.bytes.clone(), ext: i.ext.clone(), w: i.width_px as i32, h: i.height_px as i32, frac: i.frac, crop_l: 0.0, crop_t: 0.0, crop_r: 0.0, crop_b: 0.0, rotation: 0, wrap: 0 }
}

fn page_in(p: &d::PageSetup) -> PageSetup {
    PageSetup {
        width: p.w,
        height: p.h,
        left: p.left,
        right: p.right,
        top: p.top,
        bottom: p.bottom,
        columns: p.cols.clamp(1, 255) as u8,
        column_gap: p.col_gap,
        ..Default::default()
    }
}

fn page_out(p: &PageSetup) -> d::PageSetup {
    d::PageSetup {
        w: p.width,
        h: p.height,
        left: p.left,
        right: p.right,
        top: p.top,
        bottom: p.bottom,
        cols: p.columns.max(1) as i32,
        col_gap: p.column_gap,
        line_numbers: false,
        color: 0,
        ..Default::default()
    }
}

/// The app's document as a [`Document`].
pub fn from_doc(doc: &d::Doc) -> Document {
    let blocks = doc
        .paras
        .iter()
        .map(|p| {
            if let Some(t) = &p.table {
                let mut t = table_in(t);
                if let Some(first) = t.rows.first_mut() {
                    first.header = false;
                }
                Block::Table(t)
            } else if let Some(i) = &p.image {
                Block::Image(image_in(i))
            } else {
                Block::Para(para_in(p))
            }
        })
        .collect();
    let first = |s: &str| doc.first_page.then(|| s.to_string());
    Document {
        blocks,
        page: page_in(&doc.looks.page),
        header: HeaderFooter { default: doc.header.clone(), first: first(&doc.first_header), even: doc.even_odd.then(|| doc.even_header.clone()) },
        footer: HeaderFooter { default: doc.footer.clone(), first: first(&doc.first_footer), even: doc.even_odd.then(|| doc.even_footer.clone()) },
        footnotes: doc.footnotes.clone(),
        endnotes: doc.endnotes.clone(),
        comments: doc
            .comments
            .iter()
            .map(|c| Comment {
                author: c.author.clone(),
                date: c.date.clone(),
                text: c.text.clone(),
                anchor: c.para.map_or(NO_ANCHOR, |i| i as u32),
                quote: c.quote.clone(),
                parent: c.parent.map(|p| p as u32),
                resolved: c.done,
            })
            .collect(),
        watermark: doc.watermark.clone(),
        ..Default::default()
    }
}

/// A [`Document`] as the app's document. `base` gives what `Document` does not hold: the style looks, the tracked-change
/// setting and the author of changes (pass the document it came from, or `None` for the defaults).
pub fn to_doc(doc: &Document, base: Option<&d::Doc>) -> d::Doc {
    let mut looks = base.map(|b| b.looks.clone()).unwrap_or_else(d::Looks::default_looks);
    for s in &doc.looks {
        let at = style_out(&s.based_on);
        let mut l = looks.style(at).cloned().unwrap_or_default();
        if let Some(f) = s.font.as_ref().filter(|f| !f.is_empty()) {
            l.font = f.clone();
        }
        if s.size > 0.0 {
            l.size_pt = s.size;
        }
        (l.color, l.bold, l.italic) = (s.color as i32, s.bold, s.italic);
        if s.before >= 0.0 {
            l.before = s.before;
        }
        if s.after >= 0.0 {
            l.after = s.after;
        }
        if s.line > 0.0 {
            l.line = s.line;
        }
        looks.by_style.retain(|(k, _)| *k != at);
        looks.by_style.push((at, l));
    }
    let mut page = doc.page;
    let mut paras: Vec<d::Para> = Vec::with_capacity(doc.blocks.len());
    for b in &doc.blocks {
        match b {
            Block::Para(p) => paras.push(para_out(p)),
            Block::Table(t) => {
                let mut p = d::Para::default();
                p.table = Some(table_out(t));
                paras.push(p);
            }
            Block::Image(i) => {
                let mut p = d::Para::default();
                p.image = Some(image_out(i));
                paras.push(p);
            }
            // A text box keeps its text as paragraphs; an equation its source as code.
            Block::Shape(s) => paras.extend(s.paras.iter().map(para_out)),
            Block::Equation(src) => paras.push(d::Para::text_para(d::PStyle::Code, src)),
            // The paragraph that ends a section has the page of it; the last section has that of the document.
            Block::Section(next) => {
                if let Some(p) = paras.last_mut() {
                    p.section_break = true;
                    p.section_page = Some(std::sync::Arc::new(page_out(&page)));
                }
                page = *next;
            }
        }
    }
    looks.page = page_out(&page);
    if paras.iter().any(|p| p.start != 0) {
        d::lists::drop_needless_starts(&mut paras);
    }
    let mut out = d::Doc::new(paras, looks);
    out.header = doc.header.default.clone();
    out.footer = doc.footer.default.clone();
    out.first_page = doc.header.first.is_some() || doc.footer.first.is_some();
    out.first_header = doc.header.first.clone().unwrap_or_default();
    out.first_footer = doc.footer.first.clone().unwrap_or_default();
    out.even_odd = doc.header.even.is_some() || doc.footer.even.is_some();
    out.even_header = doc.header.even.clone().unwrap_or_default();
    out.even_footer = doc.footer.even.clone().unwrap_or_default();
    out.watermark = doc.watermark.clone();
    out.footnotes = doc.footnotes.clone();
    out.endnotes = doc.endnotes.clone();
    let n = out.paras.len();
    out.comments = doc
        .comments
        .iter()
        .map(|c| d::Comment {
            author: c.author.clone(),
            date: c.date.clone(),
            text: c.text.clone(),
            para: (c.anchor != NO_ANCHOR && (c.anchor as usize) < n).then_some(c.anchor as usize),
            quote: c.quote.clone(),
            parent: c.parent.map(|p| p as usize),
            done: c.resolved,
            ..Default::default()
        })
        .collect();
    d::threads::fit(&mut out.comments);
    if let Some(b) = base {
        d::comments::restore(&b.comments, &mut out.comments);
        out.tracked_changes = b.tracked_changes;
        out.rev_author = b.rev_author.clone();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_5_and_6_both_ways() {
        assert_eq!(style_in(d::PStyle::H5), ParaStyle::Heading(5));
        assert_eq!(style_in(d::PStyle::H6), ParaStyle::Heading(6));
        assert_eq!(style_out(&ParaStyle::Heading(5)), d::PStyle::H5);
        assert_eq!(style_out(&ParaStyle::Heading(6)), d::PStyle::H6);
        assert_eq!(style_out(&ParaStyle::Heading(9)), d::PStyle::H6, "past 6 clamps to H6, not H4");
        assert_eq!(style_out(&ParaStyle::Heading(0)), d::PStyle::H1);
    }

    #[test]
    fn run_underline_style_spacing_small_caps_both_ways() {
        for (u_style, kind) in [(0, Underline::Single), (1, Underline::Double), (2, Underline::Dotted), (3, Underline::Wavy), (4, Underline::Dashed)] {
            let r = d::Run { u: true, u_style, spacing: 1.25, small_caps: true, ..d::Run::plain("x") };
            let m = run_in(&r);
            assert_eq!(m.underline, kind);
            assert_eq!((m.spacing, m.small_caps), (1.25, true));
            assert_eq!(run_out(&m), r);
        }
        // No underline: the style alone does not turn one on.
        let r = d::Run { u_style: 3, ..d::Run::plain("x") };
        assert_eq!(run_in(&r).underline, Underline::None);
        assert_eq!(run_out(&run_in(&r)).u_style, 0);
    }
}
