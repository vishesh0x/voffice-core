//! Turns the OCR result of scanned pages into plain text, a Word file (.docx) and Excel files (.xlsx): a table, or the
//! items and totals of a receipt.
//!
//! The input is what ML Kit gives for each page: lines of text with a box in page pixels. A "line" can hold several table
//! cells when they are close together, and the lines do not always come in reading order, so everything here first puts
//! the lines in rows ([`reading_order`]). No regex crate: the small parsers for amounts and dates are written by hand.

use crate::imaging::TableGrid;
use crate::pdf::OcrLine;
use crate::sheet::{CellFmt, Sheet};
use crate::xlsx::{self, Workbook};
use std::io::{Cursor, Write};

// ------------------------------------------------------------------ rows

/// A row of lines that sit side by side, left to right.
struct Row {
    items: Vec<OcrLine>,
    /// Mean top and bottom of the items.
    t: f64,
    b: f64,
    l: i32,
    r: i32,
    /// Median height of the items.
    h: f64,
}

/// The line with its box corners in order and its text on one line.
fn normalised(l: &OcrLine) -> OcrLine {
    OcrLine { text: words(&l.text), l: l.l.min(l.r), r: l.l.max(l.r), t: l.t.min(l.b), b: l.t.max(l.b) }
}

/// Text with runs of white space (and control characters) made one space.
fn words(s: &str) -> String {
    s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

fn rows_of(lines: &[OcrLine]) -> Vec<Row> {
    let mut ls: Vec<OcrLine> = lines.iter().filter(|l| !l.text.trim().is_empty()).map(normalised).collect();
    ls.sort_by_key(|l| (l.t as i64 + l.b as i64, l.l));
    // Each group keeps the sums of its tops and bottoms, so its box is the mean box of its items.
    let mut groups: Vec<(Vec<OcrLine>, f64, f64)> = Vec::new();
    for l in ls {
        let (lt, lb) = (l.t as f64, l.b as f64);
        let lh = (lb - lt).max(1.0);
        let mut best: Option<(usize, f64)> = None;
        for (i, (items, st, sb)) in groups.iter().enumerate() {
            let n = items.len() as f64;
            let (gt, gb) = (st / n, sb / n);
            let gh = (gb - gt).max(1.0);
            let share = (gb.min(lb) - gt.max(lt)) / gh.min(lh);
            if share > 0.5 && best.is_none_or(|(_, s)| share > s) {
                best = Some((i, share));
            }
        }
        match best {
            Some((i, _)) => {
                let g = &mut groups[i];
                g.1 += lt;
                g.2 += lb;
                g.0.push(l);
            }
            None => groups.push((vec![l], lt, lb)),
        }
    }
    let mut rows: Vec<Row> = groups
        .into_iter()
        .map(|(mut items, st, sb)| {
            items.sort_by_key(|i| (i.l, i.t));
            let n = items.len() as f64;
            Row {
                t: st / n,
                b: sb / n,
                l: items.iter().map(|i| i.l).min().unwrap_or(0),
                r: items.iter().map(|i| i.r).max().unwrap_or(0),
                h: median(items.iter().map(|i| (i.b - i.t).max(1) as f64).collect()),
                items,
            }
        })
        .collect();
    rows.sort_by(|a, b| (a.t + a.b).total_cmp(&(b.t + b.b)).then(a.l.cmp(&b.l)));
    rows
}

/// The lines of text in the table that Tesseract writes (`tesseract picture stdout tsv`).
pub fn tesseract_lines(tsv: &str) -> Vec<OcrLine> {
    let mut out: Vec<OcrLine> = Vec::new();
    let mut now = None;
    for l in tsv.lines().skip(1) {
        // level, page, block, paragraph, line, word, left, top, width, height, confidence, text
        let f: Vec<&str> = l.splitn(12, '\t').collect();
        let n = |i: usize| f.get(i).and_then(|v| v.parse::<i32>().ok());
        let (Some(5), Some(left), Some(top), Some(w), Some(h), Some(text)) = (n(0), n(6), n(7), n(8), n(9), f.get(11)) else { continue };
        let sure = f[10].parse::<f32>().unwrap_or(0.0);
        // Below this, dirt and lines on the paper become letters.
        if text.trim().is_empty() || sure < 20.0 {
            continue;
        }
        let line = (n(1), n(2), n(3), n(4));
        let (right, low) = (left.saturating_add(w), top.saturating_add(h));
        match out.last_mut().filter(|_| now == Some(line)) {
            Some(o) => {
                o.text.push(' ');
                o.text += text.trim();
                (o.l, o.t, o.r, o.b) = (o.l.min(left), o.t.min(top), o.r.max(right), o.b.max(low));
            }
            None => out.push(OcrLine { text: text.trim().to_string(), l: left, t: top, r: right, b: low }),
        }
        now = Some(line);
    }
    out
}

/// The first settings for a photo of paper: its edges, and the filter that suits it. A photo of something else stays as it is.
pub fn first_edit(rgba: &[u8], w: usize, h: usize) -> crate::imaging::EditParams {
    use crate::imaging::{detect_quad, scan_kind, EditParams, ScanFilter, ScanKind};
    let corners = detect_quad(rgba, w, h);
    let filter = match scan_kind(rgba, w, h) {
        ScanKind::Text => ScanFilter::CleanPaper,
        ScanKind::Colour => ScanFilter::MagicColor,
        ScanKind::Photo => ScanFilter::Original,
    };
    let base = EditParams { filter, max_side: 3508, ..Default::default() };
    match corners {
        Some(corners) => EditParams { corners, deskew: true, ..base },
        None => base,
    }
}

/// Puts the lines in rows: lines whose boxes overlap vertically by more than half the smaller height form one row. Rows run
/// top to bottom, the lines of a row left to right. Lines with no text are left out.
pub fn reading_order(lines: &[OcrLine]) -> Vec<Vec<OcrLine>> {
    rows_of(lines).into_iter().map(|r| r.items).collect()
}

/// The text of a row: items joined with a space, or with two spaces where the gap is wide (more than twice the line height).
fn row_text(row: &Row) -> String {
    let mut s = String::new();
    let mut prev_r = None;
    for it in &row.items {
        if let Some(pr) = prev_r {
            s += if (it.l - pr) as f64 > 2.0 * row.h { "  " } else { " " };
        }
        s += &it.text;
        prev_r = Some(it.r);
    }
    s
}

// ------------------------------------------------------------------ paragraphs

struct Para {
    text: String,
    /// Mean row height.
    h: f64,
}

/// The paragraphs of a page and the median row height of the page.
fn page_paras(lines: &[OcrLine]) -> (Vec<Para>, f64) {
    let rows = rows_of(lines);
    if rows.is_empty() {
        return (Vec::new(), 0.0);
    }
    let med = median(rows.iter().map(|r| r.h).collect()).max(1.0);
    let page_l = rows.iter().map(|r| r.l).min().unwrap_or(0);
    let page_r = rows.iter().map(|r| r.r).max().unwrap_or(0);
    let width = (page_r - page_l).max(1) as f64;
    let mut paras: Vec<Para> = Vec::new();
    let mut n_rows = 0usize; // rows in the last paragraph
    let mut h_sum = 0.0;
    let mut prev: Option<(&Row, bool)> = None; // the row and whether it has a wide gap (table-like)
    for row in &rows {
        let text = row_text(row);
        let columns = text.contains("  ");
        let new = match prev {
            None => true,
            Some((p, p_columns)) => {
                let gap = row.t - p.b;
                let ratio = row.h.max(p.h) / row.h.min(p.h).max(1.0);
                let dl = (row.l - p.l) as f64;
                let jump = 1.5 * med;
                let last = paras.last().map(|q| q.text.as_str()).unwrap_or("");
                let ends_sentence = last.trim_end().ends_with(['.', '!', '?', ':', '。']);
                gap > med
                    || ratio > 1.4
                    || dl > jump
                    || (dl < -jump && n_rows > 1) // a first line indented more than the rest is fine
                    || (ends_sentence && (page_r - p.r) as f64 > 0.25 * width)
                    || (page_r - p.r) as f64 > 0.35 * width // a short line ends a paragraph (or an address line, a list item)
                    || columns
                    || p_columns // table-like rows stay one per line
            }
        };
        if new {
            if let Some(q) = paras.last_mut() {
                q.h = h_sum / n_rows as f64;
            }
            paras.push(Para { text, h: 0.0 });
            n_rows = 0;
            h_sum = 0.0;
        } else if let Some(q) = paras.last_mut() {
            let mut cs = q.text.chars().rev();
            let hyphen = cs.next() == Some('-') && cs.next().is_some_and(char::is_alphabetic);
            if hyphen && text.chars().next().is_some_and(char::is_lowercase) {
                q.text.pop();
            } else {
                q.text.push(' ');
            }
            q.text += &text;
        }
        n_rows += 1;
        h_sum += row.h;
        prev = Some((row, columns));
    }
    if let Some(q) = paras.last_mut() {
        q.h = h_sum / n_rows as f64;
    }
    (paras, med)
}

/// Joins the rows of a page into paragraphs. A paragraph ends where the gap to the next row is more than the median row
/// height, where the row height changes a lot (a heading), where the left edge jumps (an indent), after a short line (one
/// that stops more than a third of the text width before the right edge, or a quarter when it ends a sentence), and around
/// rows with a wide gap (table-like rows, such as receipt lines, stay one per paragraph). A line ending in '-' followed by a lower-case letter is joined without the hyphen; other lines
/// are joined with a space. Items of one row are joined with a space, or two spaces across a wide gap.
pub fn paragraphs(lines: &[OcrLine]) -> Vec<String> {
    page_paras(lines).0.into_iter().map(|p| p.text).collect()
}

/// All paragraphs of all pages, separated by a blank line (also between pages), with a newline at the end. Empty for no text.
pub fn plain_text(pages: &[Vec<OcrLine>]) -> String {
    let all: Vec<String> = pages.iter().flat_map(|p| paragraphs(p)).collect();
    if all.is_empty() {
        String::new()
    } else {
        all.join("\n\n") + "\n"
    }
}

// ------------------------------------------------------------------ Word

const XML_HDR: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// XML-escaped text without the characters XML 1.0 does not allow.
fn xml_text(s: &str) -> String {
    let clean: String = s
        .chars()
        .filter(|&c| matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}'))
        .collect();
    crate::xml::esc(&clean)
}

/// A w:p; two spaces in the text (a wide gap in the row) become a tab.
fn docx_para(text: &str, heading: bool) -> String {
    let mut s = String::from("<w:p>");
    if heading {
        s += "<w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr>";
    }
    s += "<w:r>";
    for (i, part) in text.split("  ").enumerate() {
        if i > 0 {
            s += "<w:tab/>";
        }
        let part = part.trim();
        if !part.is_empty() {
            s += &format!("<w:t xml:space=\"preserve\">{}</w:t>", xml_text(part));
        }
    }
    s + "</w:r></w:p>"
}

fn document_xml(pages: &[Vec<OcrLine>]) -> String {
    let mut body = String::new();
    for (i, page) in pages.iter().enumerate() {
        if i > 0 {
            body += "<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>";
        }
        let (paras, med) = page_paras(page);
        for p in &paras {
            body += &docx_para(&p.text, p.h > 1.6 * med);
        }
    }
    if body.is_empty() {
        body += "<w:p/>";
    }
    // A4: 11906 x 16838 twips, 1 inch margins.
    format!(
        "{XML_HDR}<w:document xmlns:w=\"{W_NS}\" xmlns:r=\"{REL_NS}\"><w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    )
}

fn styles_xml() -> String {
    format!(
        "{XML_HDR}<w:styles xmlns:w=\"{W_NS}\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" w:eastAsia=\"Calibri\" w:cs=\"Calibri\"/><w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/><w:lang w:val=\"en-US\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"160\" w:line=\"259\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>\
<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:uiPriority w:val=\"9\"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"240\" w:after=\"120\"/><w:outlineLvl w:val=\"0\"/></w:pPr><w:rPr><w:b/><w:bCs/><w:sz w:val=\"32\"/><w:szCs w:val=\"32\"/></w:rPr></w:style></w:styles>"
    )
}

/// A minimal Word file: one paragraph per paragraph found ([`paragraphs`]), Heading 1 for paragraphs whose rows are much
/// taller (1.6×) than the median row of the page, a page break between pages, A4 pages.
pub fn docx(pages: &[Vec<OcrLine>]) -> Result<Vec<u8>, String> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let parts = [
        (
            "[Content_Types].xml",
            format!("{XML_HDR}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/></Types>"),
        ),
        ("_rels/.rels", format!("{XML_HDR}<Relationships xmlns=\"{PKG_REL_NS}\"><Relationship Id=\"rId1\" Type=\"{REL_NS}/officeDocument\" Target=\"word/document.xml\"/></Relationships>")),
        ("word/_rels/document.xml.rels", format!("{XML_HDR}<Relationships xmlns=\"{PKG_REL_NS}\"><Relationship Id=\"rId1\" Type=\"{REL_NS}/styles\" Target=\"styles.xml\"/></Relationships>")),
        ("word/document.xml", document_xml(pages)),
        ("word/styles.xml", styles_xml()),
    ];
    for (name, body) in parts {
        z.start_file(name, opts).map_err(|e| e.to_string())?;
        z.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

// ------------------------------------------------------------------ tables

/// Column boundaries (x in pixels, sorted): the middle of vertical bands that are empty in most rows.
fn column_bounds(rows: &[Row]) -> Vec<i32> {
    let items = || rows.iter().flat_map(|r| r.items.iter());
    let (Some(xmin), Some(xmax)) = (items().map(|i| i.l).min(), items().map(|i| i.r).max()) else {
        return Vec::new();
    };
    let span = (xmax - xmin).max(1) as usize;
    let step = span.div_ceil(4000).max(1);
    let n = span / step + 1;
    let pos = |x: i32| ((x - xmin) as usize / step).min(n - 1);
    let range = |it: &OcrLine| {
        let a = pos(it.l);
        a..pos(it.r).max(a + 1).min(n)
    };
    // How many rows cover each x.
    let mut cov = vec![0usize; n];
    for row in rows {
        let mut mark = vec![false; n];
        for it in &row.items {
            mark[range(it)].fill(true);
        }
        cov.iter_mut().zip(&mark).filter(|(_, &m)| m).for_each(|(c, _)| *c += 1);
    }
    let mut low: Vec<bool> = cov.iter().map(|&c| c * 2 < rows.len()).collect();
    // An item that lies wholly in a low band is a column used by few rows, not a gap.
    for it in items() {
        let r = range(it);
        if low[r.clone()].iter().all(|&b| b) {
            low[r].fill(false);
        }
    }
    let min_gap = (0.5 * median(items().map(|i| (i.b - i.t).max(1) as f64).collect())).max(1.0);
    let mut bounds = Vec::new();
    let mut i = 0;
    while i < n {
        if !low[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && low[i] {
            i += 1;
        }
        if start == 0 || i == n || (((i - start) * step) as f64) < min_gap {
            continue;
        }
        // Boundary in the middle of the longest stretch with the fewest rows covering it.
        let m = cov[start..i].iter().copied().min().unwrap_or(0);
        let (mut best, mut best_len, mut j) = (start, 0, start);
        while j < i {
            if cov[j] != m {
                j += 1;
                continue;
            }
            let s = j;
            while j < i && cov[j] == m {
                j += 1;
            }
            if j - s > best_len {
                (best, best_len) = (s, j - s);
            }
        }
        bounds.push(xmin + ((best * step) as f64 + (best_len * step) as f64 / 2.0) as i32);
    }
    bounds
}

/// The band of a span `lo..hi` among `bounds`: the one its centre falls in, but a span that runs over a boundary with a fair
/// part (a fifth or more) before it stays in the band it starts in (ML Kit reads close cells as one line).
fn band_of(lo: i32, hi: i32, bounds: &[i32]) -> usize {
    let band = |x: i32| bounds.iter().filter(|&&b| b < x).count();
    let (bl, br) = (band(lo), band(hi));
    if bl != br {
        let before = (bounds[bl] - lo) as f64 / (hi - lo).max(1) as f64;
        if before >= 0.2 {
            return bl;
        }
    }
    band((lo + hi) / 2)
}

fn column_of(it: &OcrLine, bounds: &[i32]) -> usize {
    band_of(it.l, it.r, bounds)
}

/// The lines as a grid of cells. Rows come from [`reading_order`]; columns are split where a vertical band is empty in most
/// rows. Items in the same cell are joined with a space. Every row has the same number of cells; columns that end up
/// empty are dropped.
pub fn table(lines: &[OcrLine]) -> Vec<Vec<String>> {
    let rows = rows_of(lines);
    let bounds = column_bounds(&rows);
    let mut grid: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            let mut cells = vec![String::new(); bounds.len() + 1];
            for it in &row.items {
                let c = &mut cells[column_of(it, &bounds)];
                if !c.is_empty() {
                    c.push(' ');
                }
                c.push_str(&it.text);
            }
            cells
        })
        .collect();
    let used: Vec<bool> = (0..=bounds.len()).map(|c| grid.iter().any(|r| !r[c].is_empty())).collect();
    for r in &mut grid {
        let mut k = 0;
        r.retain(|_| {
            k += 1;
            used[k - 1]
        });
    }
    grid
}

// ------------------------------------------------------------------ tables from ruling lines

/// The text of one cell: lines top to bottom, joined with a space when they sit side by side (their boxes overlap
/// vertically) and with a newline when one is below the other, so a wrapped cell keeps its line break.
fn cell_text(items: &mut Vec<OcrLine>) -> String {
    items.sort_by_key(|i| (i.t, i.l));
    let mut s = String::new();
    let mut prev: Option<&OcrLine> = None;
    for it in items.iter() {
        if let Some(p) = prev {
            let overlap = (p.b.min(it.b) - p.t.max(it.t)) as f64;
            let smaller = ((p.b - p.t).min(it.b - it.t)).max(1) as f64;
            s.push(if overlap > 0.5 * smaller { ' ' } else { '\n' });
        }
        s += &it.text;
        prev = Some(it);
    }
    s
}

/// Lines outside the grid (a title above it, a note below) as extra rows of `cols` cells, text in the first cell,
/// one row per reading row. They are kept rather than merged into the nearest cell or dropped.
fn outside_rows(lines: &[OcrLine], cols: usize) -> Vec<Vec<String>> {
    rows_of(lines)
        .iter()
        .map(|row| {
            let mut cells = vec![String::new(); cols];
            if cols > 0 {
                cells[0] = row.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join(" ");
            }
            cells
        })
        .collect()
}

/// The lines as a grid of cells using the ruling lines detected on the page image
/// ([`crate::imaging::detect_table_grid`]), falling back to the geometry-only [`table`] when the grid is weak
/// or absent, so a borderless page (a receipt) behaves exactly as before.
///
/// A full grid (at least two cell rows and columns, confidence at least 0.55, most lines inside it) assigns each
/// line to the cell its centre falls in; empty cells and empty rows are kept, several lines in one cell are
/// joined by [`cell_text`], and lines above or below the grid become extra rows. Partial ruling is used for the
/// direction it defines and geometry for the other: horizontal rules alone (the booktabs style, or a box with
/// row rules but no column rules) give the row bands and [`table`]'s empty-band columns, provided each band
/// holds about one reading row (a receipt's separator lines fail this and fall back); vertical rules alone give
/// the columns and reading-order rows. A single rule, an outer box alone, or a grid most of the text sits
/// outside of is not trusted and falls back.
pub fn table_with_grid(lines: &[OcrLine], grid: &TableGrid) -> Vec<Vec<String>> {
    let clean: Vec<OcrLine> = lines.iter().filter(|l| !l.text.trim().is_empty()).map(normalised).collect();
    if clean.is_empty() {
        return table(lines);
    }
    let (xs, ys) = (&grid.xs, &grid.ys);
    let margin = 0.75 * median(clean.iter().map(|l| (l.b - l.t).max(1) as f64).collect());
    let centre = |l: &OcrLine| ((l.l + l.r) as f64 / 2.0, (l.t + l.b) as f64 / 2.0);
    let inside = |l: &OcrLine, x_range: Option<(&i32, &i32)>, y_range: Option<(&i32, &i32)>| {
        let (cx, cy) = centre(l);
        x_range.is_none_or(|(a, b)| cx >= *a as f64 - margin && cx <= *b as f64 + margin)
            && y_range.is_none_or(|(a, b)| cy >= *a as f64 - margin && cy <= *b as f64 + margin)
    };
    let coverage = |x_range: Option<(&i32, &i32)>, y_range: Option<(&i32, &i32)>| {
        clean.iter().filter(|l| inside(l, x_range, y_range)).count() as f64 / clean.len() as f64
    };
    let (cols, rows) = (grid.cols(), grid.rows());

    // Full grid: both directions ruled.
    if cols >= 2 && rows >= 2 && grid.confidence >= 0.55 {
        let (xr, yr) = ((&xs[0], &xs[xs.len() - 1]), (&ys[0], &ys[ys.len() - 1]));
        if coverage(Some(xr), Some(yr)) >= 0.6 {
            let mut cells: Vec<Vec<Vec<OcrLine>>> = vec![vec![Vec::new(); cols]; rows];
            let (mut above, mut below) = (Vec::new(), Vec::new());
            for l in &clean {
                let (_, cy) = centre(l);
                if cy < ys[0] as f64 - margin {
                    above.push(l.clone());
                } else if cy > ys[ys.len() - 1] as f64 + margin {
                    below.push(l.clone());
                } else {
                    let r = band_of(l.t, l.b, &ys[1..ys.len() - 1]);
                    let c = band_of(l.l, l.r, &xs[1..xs.len() - 1]);
                    cells[r][c].push(l.clone());
                }
            }
            let mut out = outside_rows(&above, cols);
            out.extend(cells.iter_mut().map(|row| row.iter_mut().map(cell_text).collect::<Vec<_>>()));
            out.extend(outside_rows(&below, cols));
            return out;
        }
    }

    // Horizontal rules only (or a box with row rules): bands from the rules, columns from empty bands.
    if rows >= 2 && cols <= 1 && ys.len() >= 3 {
        let yr = (&ys[0], &ys[ys.len() - 1]);
        if coverage(None, Some(yr)) >= 0.7 {
            let inside_lines: Vec<OcrLine> = clean.iter().filter(|l| inside(l, None, Some(yr))).cloned().collect();
            // Reading rows per band: a table band holds about one; a receipt section between separators holds many.
            let mut per_band = vec![0usize; rows];
            for row in rows_of(&inside_lines) {
                let cy = (row.t + row.b) / 2.0;
                if let Some(b) = (0..rows).find(|&b| cy >= ys[b] as f64 - margin && cy <= ys[b + 1] as f64 + margin) {
                    per_band[b] += 1;
                }
            }
            let nonempty: Vec<f64> = per_band.iter().filter(|&&n| n > 0).map(|&n| n as f64).collect();
            if nonempty.len() >= 2 && nonempty.len() as f64 >= 0.6 * rows as f64 && median(nonempty) <= 2.0 {
                let bounds = column_bounds(&rows_of(&inside_lines));
                let ncols = bounds.len() + 1;
                let mut cells: Vec<Vec<Vec<OcrLine>>> = vec![vec![Vec::new(); ncols]; rows];
                let (mut above, mut below) = (Vec::new(), Vec::new());
                for l in &clean {
                    let (_, cy) = centre(l);
                    if cy < ys[0] as f64 - margin {
                        above.push(l.clone());
                    } else if cy > ys[ys.len() - 1] as f64 + margin {
                        below.push(l.clone());
                    } else {
                        let r = band_of(l.t, l.b, &ys[1..ys.len() - 1]);
                        cells[r][column_of(l, &bounds)].push(l.clone());
                    }
                }
                let mut out = outside_rows(&above, ncols);
                out.extend(cells.iter_mut().map(|row| row.iter_mut().map(cell_text).collect::<Vec<_>>()));
                out.extend(outside_rows(&below, ncols));
                return out;
            }
        }
    }

    // Vertical rules only (or a box with column rules): columns from the rules, rows from reading order.
    if cols >= 2 && rows <= 1 && xs.len() >= 3 {
        let xr = (&xs[0], &xs[xs.len() - 1]);
        if coverage(Some(xr), None) >= 0.7 {
            let reading = reading_order(&clean);
            if reading.len() >= 2 {
                let mut used = vec![false; cols];
                let out: Vec<Vec<String>> = reading
                    .iter()
                    .map(|row| {
                        let mut cells: Vec<Vec<OcrLine>> = vec![Vec::new(); cols];
                        for it in row {
                            let c = band_of(it.l, it.r, &xs[1..xs.len() - 1]);
                            used[c] = true;
                            cells[c].push(it.clone());
                        }
                        cells.iter_mut().map(cell_text).collect()
                    })
                    .collect();
                if used.iter().filter(|&&u| u).count() >= 2 {
                    return out;
                }
            }
        }
    }

    table(lines)
}

/// [`table_with_grid`] with the grid detected from the page picture itself (RGBA, `w * h * 4` bytes, the same
/// pixels the OCR lines' coordinates refer to). Falls back to [`table`] when no ruling is found.
pub fn table_with_image(lines: &[OcrLine], rgba: &[u8], w: usize, h: usize) -> Vec<Vec<String>> {
    table_with_grid(lines, &crate::imaging::detect_table_grid_rgba(rgba, w, h))
}

// ------------------------------------------------------------------ amounts

/// A parsed amount: its value, the number of decimals written and whether thousands were grouped.
#[derive(Clone, Copy, Debug)]
struct Amount {
    value: f64,
    decimals: usize,
    grouped: bool,
}

const SYMBOLS: [(char, &str); 5] = [('₹', "INR"), ('$', "USD"), ('€', "EUR"), ('£', "GBP"), ('¥', "JPY")];
const CODES: [&str; 6] = ["INR", "USD", "EUR", "GBP", "JPY", "RS"];

/// Strips one currency sign or code from the start of `t`.
fn strip_currency_prefix(t: &str) -> Option<&str> {
    if let Some(c) = t.chars().next() {
        if SYMBOLS.iter().any(|s| s.0 == c) {
            return Some(&t[c.len_utf8()..]);
        }
    }
    for p in ["RS.", "US$", "INR", "USD", "EUR", "GBP", "JPY", "RS"] {
        if t.len() >= p.len() && t.is_char_boundary(p.len()) && t[..p.len()].eq_ignore_ascii_case(p) {
            let rest = &t[p.len()..];
            if rest.trim_start().starts_with(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '(' | '−')) {
                return Some(rest);
            }
        }
    }
    None
}

fn strip_currency_suffix(t: &str) -> Option<&str> {
    if let Some(c) = t.chars().last() {
        if SYMBOLS.iter().any(|s| s.0 == c) {
            return Some(&t[..t.len() - c.len_utf8()]);
        }
    }
    for p in ["INR", "USD", "EUR", "GBP", "JPY"] {
        if t.len() > p.len() && t.is_char_boundary(t.len() - p.len()) && t[t.len() - p.len()..].eq_ignore_ascii_case(p) {
            return Some(&t[..t.len() - p.len()]);
        }
    }
    None
}

/// Digits grouped by `sep`: 1 to 3 digits first, then groups of 2 or 3 (Indian grouping) and a last group of 3.
fn grouped_digits(s: &str, sep: char) -> Option<String> {
    let groups: Vec<&str> = s.split(sep).collect();
    let n = groups.len();
    for (i, g) in groups.iter().enumerate() {
        let ok = !g.is_empty()
            && g.bytes().all(|b| b.is_ascii_digit())
            && match i {
                0 => g.len() <= 3,
                _ if i == n - 1 => g.len() == 3,
                _ => g.len() == 2 || g.len() == 3,
            };
        if !ok {
            return None;
        }
    }
    Some(groups.concat())
}

fn amount_info(s: &str) -> Option<Amount> {
    let mut t = s.trim();
    if t.is_empty() || t.contains(['%', ':']) {
        return None;
    }
    let mut neg = false;
    if let Some(inner) = t.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
        neg = true;
        t = inner.trim();
    }
    t = t.strip_suffix("/-").unwrap_or(t).trim_end();
    if t.contains('/') {
        return None;
    }
    let mut currency = false;
    loop {
        if let Some(r) = t.strip_prefix(['-', '−']) {
            if neg {
                return None;
            }
            neg = true;
            t = r.trim_start();
        } else if let Some(r) = t.strip_prefix('+') {
            t = r.trim_start();
        } else if let Some(r) = strip_currency_prefix(t).filter(|_| !currency) {
            currency = true;
            t = r.trim_start();
        } else {
            break;
        }
    }
    loop {
        if let Some(r) = t.strip_suffix(['-', '−']) {
            if neg {
                return None;
            }
            neg = true;
            t = r.trim_end();
        } else if let Some(r) = strip_currency_suffix(t).filter(|_| !currency) {
            currency = true;
            t = r.trim_end();
        } else {
            break;
        }
    }
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') || !t.ends_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let (dots, commas) = (t.matches('.').count(), t.matches(',').count());
    // Split into the integer part (with its thousands separator) and the fraction.
    let (int, frac, sep): (&str, Option<&str>, Option<char>) = if dots > 0 && commas > 0 {
        let dec = if t.rfind('.') > t.rfind(',') { '.' } else { ',' };
        let th = if dec == '.' { ',' } else { '.' };
        if t.matches(dec).count() > 1 {
            return None;
        }
        let (a, b) = t.rsplit_once(dec)?;
        (a, Some(b), Some(th))
    } else if dots + commas == 0 {
        (t, None, None)
    } else {
        let c = if dots > 0 { '.' } else { ',' };
        if dots + commas > 1 {
            (t, None, Some(c))
        } else {
            let (a, b) = t.split_once(c)?;
            if c == ',' && b.len() == 3 {
                (t, None, Some(','))
            } else {
                (a, Some(b), None)
            }
        }
    };
    let digits = match sep {
        Some(c) => grouped_digits(int, c)?,
        None => int.to_string(),
    };
    let digits = if digits.is_empty() && frac.is_some() { "0".to_string() } else { digits };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || digits.len() > 13 {
        return None;
    }
    if digits.len() > 1 && digits.starts_with('0') {
        return None; // a code or a phone number, not an amount
    }
    if sep.is_none() && frac.is_none() && digits.len() > 7 {
        return None;
    }
    let decimals = match frac {
        Some(f) if (1..=3).contains(&f.len()) && f.bytes().all(|b| b.is_ascii_digit()) => f.len(),
        Some(_) => return None,
        None => 0,
    };
    let v: f64 = format!("{digits}.{}", frac.unwrap_or("0")).parse().ok()?;
    Some(Amount { value: if neg { -v } else { v }, decimals, grouped: sep.is_some() })
}

/// Reads an amount: "1,234.56", "1.234,56", "1,23,456.00", "₹ 99", "Rs.500/-", "$12.00", "12.5", "-3.00", "(3.00)", "3.00-".
/// None for dates, times, phone numbers, percentages, codes with a leading zero and plain integers of more than 7 digits.
pub fn parse_amount(s: &str) -> Option<f64> {
    amount_info(s).map(|a| a.value)
}

// ------------------------------------------------------------------ dates

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

fn month_of(w: &str) -> Option<u32> {
    let w = w.trim_end_matches(['.', ',']).to_lowercase();
    if w.len() < 3 || !w.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    const FULL: [&str; 12] =
        ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    MONTHS.iter().zip(FULL).position(|(m, f)| f.starts_with(&w) && w.starts_with(m)).map(|i| i as u32 + 1)
}

fn num_in(s: &str, max_len: usize, lo: u32, hi: u32) -> bool {
    !s.is_empty() && s.len() <= max_len && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u32>().is_ok_and(|v| (lo..=hi).contains(&v))
}

fn is_year(s: &str) -> bool {
    (s.len() == 2 || s.len() == 4) && s.bytes().all(|b| b.is_ascii_digit())
}

/// One token as a date: dd/mm/yyyy, mm/dd/yy, dd-mm-yy, dd.mm.yyyy, yyyy-mm-dd, dd-Mon-yyyy.
fn token_date(t: &str) -> bool {
    for sep in ['/', '-', '.'] {
        let p: Vec<&str> = t.split(sep).collect();
        if p.len() != 3 {
            continue;
        }
        if p[0].len() == 4 && is_year(p[0]) && num_in(p[1], 2, 1, 12) && num_in(p[2], 2, 1, 31) {
            return true;
        }
        if is_year(p[2]) {
            if num_in(p[0], 2, 1, 31) && num_in(p[1], 2, 1, 31) && (num_in(p[0], 2, 1, 12) || num_in(p[1], 2, 1, 12)) {
                return true;
            }
            if num_in(p[0], 2, 1, 31) && month_of(p[1]).is_some() {
                return true;
            }
        }
    }
    false
}

/// The first date in the tokens, as written ("12/12/2026", "12 Dec 2026", "Dec 12, 2026").
fn find_date(tokens: &[&str]) -> Option<String> {
    let clean = |t: &str| -> String {
        let t = t.trim_matches(|c: char| matches!(c, ',' | ';' | '(' | ')' | '[' | ']'));
        // "Date:12/12/2026" → "12/12/2026"
        match t.rsplit_once(':') {
            Some((_, r)) if !r.is_empty() => r.to_string(),
            _ => t.to_string(),
        }
    };
    for i in 0..tokens.len() {
        let a = clean(tokens[i]);
        let a = a.trim_end_matches('.');
        if token_date(a) {
            return Some(a.to_string());
        }
        if i + 2 < tokens.len() {
            let (b, c) = (tokens[i + 1], tokens[i + 2]);
            let c = c.trim_end_matches([',', '.']);
            // 12 Dec 2026
            if num_in(a.trim_end_matches(['.', ',']), 2, 1, 31) && month_of(b).is_some() && is_year(c) {
                return Some(format!("{a} {b} {c}"));
            }
            // Dec 12, 2026
            if month_of(a).is_some() && num_in(b.trim_end_matches([',', '.']), 2, 1, 31) && c.len() == 4 && is_year(c) {
                return Some(format!("{a} {b} {c}"));
            }
        }
    }
    None
}

// ------------------------------------------------------------------ receipts

/// A line of a receipt. Discounts are items with a negative amount.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ReceiptItem {
    pub name: String,
    pub qty: Option<f64>,
    pub amount: f64,
}

/// What was read from a receipt. `currency` is an ISO code (a "$" reads as USD). Subtotal, tax and total are as printed;
/// tax is the sum of the tax rows (CGST + SGST…) unless a "total tax" row gives it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Receipt {
    pub merchant: Option<String>,
    pub date: Option<String>,
    pub items: Vec<ReceiptItem>,
    pub subtotal: Option<f64>,
    pub tax: Option<f64>,
    pub total: Option<f64>,
    pub currency: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Total {
        grand: bool,
    },
    Subtotal {
        explicit: bool,
    },
    Tax {
        total: bool,
    },
    Payment,
    Discount,
    /// Bill numbers, phone numbers, column headers, round-off and the like: never an item.
    Info,
    Plain,
}

const TAX_WORDS: [&str; 10] = ["tax", "vat", "gst", "cgst", "sgst", "igst", "utgst", "cess", "hst", "pst"];

fn classify(w: &[String]) -> Kind {
    let has = |x: &str| w.iter().any(|y| y == x);
    let pos = |x: &str| w.iter().position(|y| y == x);
    let seq = |a: &str, b: &str| w.windows(2).any(|p| p[0] == a && p[1] == b);
    if has("subtotal") || seq("sub", "total") {
        return Kind::Subtotal { explicit: true };
    }
    if seq("grand", "total") {
        return Kind::Total { grand: true };
    }
    let id_words = ["no", "num", "number", "reg", "registration", "id", "gstin", "in"];
    if let Some(t) = w.iter().position(|y| TAX_WORDS.contains(&y.as_str())) {
        if id_words.iter().any(|x| has(x)) {
            return Kind::Info;
        }
        return match pos("total") {
            Some(p) if p + 1 == t => Kind::Tax { total: true },
            Some(_) => Kind::Total { grand: false },
            None => Kind::Tax { total: false },
        };
    }
    if has("taxable") {
        return Kind::Subtotal { explicit: false };
    }
    if seq("balance", "due") || seq("amount", "due") || seq("net", "amount") || seq("net", "payable") || has("payable") {
        return Kind::Total { grand: false };
    }
    if has("total") {
        if ["qty", "quantity", "items", "item", "savings", "saved", "pieces", "pcs"].iter().any(|x| has(x)) {
            return Kind::Info;
        }
        if has("discount") {
            return Kind::Info;
        }
        return Kind::Total { grand: false };
    }
    let payment = [
        "change",
        "cash",
        "card",
        "tendered",
        "tender",
        "paid",
        "visa",
        "mastercard",
        "amex",
        "upi",
        "payment",
        "gpay",
        "paytm",
        "phonepe",
    ];
    if payment.iter().any(|x| has(x)) {
        return Kind::Payment;
    }
    if ["discount", "disc", "coupon", "promo", "savings"].iter().any(|x| has(x)) {
        return Kind::Discount;
    }
    let info = [
        "round",
        "rounding",
        "roundoff",
        "bill",
        "invoice",
        "inv",
        "receipt",
        "order",
        "table",
        "tbl",
        "token",
        "kot",
        "phone",
        "tel",
        "ph",
        "mob",
        "mobile",
        "gstin",
        "fssai",
        "cin",
        "pan",
        "tin",
        "date",
        "time",
        "cashier",
        "server",
        "terminal",
        "txn",
        "transaction",
        "ref",
        "qty",
        "rate",
        "price",
        "hsn",
        "pin",
        "store",
        "auth",
        "approval",
    ];
    if info.iter().any(|x| has(x)) {
        return Kind::Info;
    }
    Kind::Plain
}

/// Lower-case words of letters.
fn letter_words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

fn is_currency_token(t: &str) -> bool {
    let u = t.trim_end_matches('.').to_uppercase();
    (t.chars().count() == 1 && SYMBOLS.iter().any(|s| t.starts_with(s.0))) || CODES.contains(&u.as_str()) || u == "US$"
}

/// The amount of a row: the rightmost token that is an amount, with only short codes ("A", "T", "*") or a currency after it.
fn row_amount(tokens: &[&str]) -> Option<(usize, Amount)> {
    for i in (0..tokens.len()).rev() {
        let t = tokens[i];
        if let Some(a) = amount_info(t) {
            return Some((i, a));
        }
        let short_code = t.chars().count() <= 2 && !t.chars().any(|c| c.is_ascii_digit());
        if !(short_code || is_currency_token(t)) {
            return None;
        }
    }
    None
}

fn small_int(t: &str, max: u32) -> Option<f64> {
    if num_in(t, 3, 1, max) && !t.starts_with('0') {
        t.parse().ok()
    } else {
        None
    }
}

/// Name and quantity from the tokens before the amount: "2 x Coffee", "2x Coffee", "x2 Coffee", "Coffee 2 @ 3.50",
/// "Masala Dosa 2" (a small integer column), "1 Masala Dosa". Unit prices are dropped.
fn name_and_qty(tokens: &[&str]) -> (String, Option<f64>) {
    let mut toks: Vec<&str> = tokens.iter().copied().filter(|t| !is_currency_token(t)).collect();
    let mut qty = None;
    let is_times = |t: &str| matches!(t, "x" | "X" | "×" | "*" | "@");
    let mut i = 0;
    while i < toks.len() && qty.is_none() {
        let t = toks[i];
        let lower = t.to_lowercase();
        if let Some(q) = lower.strip_suffix(['x', '×', '@']).and_then(|n| small_int(n, 999)) {
            qty = Some(q);
            toks.remove(i);
        } else if let Some(q) = lower.strip_prefix(['x', '×']).and_then(|n| small_int(n, 999)) {
            qty = Some(q);
            toks.remove(i);
        } else if let (Some(q), Some(next)) = (small_int(t, 999), toks.get(i + 1)) {
            if is_times(next) {
                qty = Some(q);
                let at = *next == "@";
                toks.drain(i..i + 2);
                // "2 @ 3.50": the unit price goes too.
                if at && toks.get(i).is_some_and(|p| amount_info(p).is_some()) {
                    toks.remove(i);
                }
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    // A lone "@ 3.50" (unit price after a quantity column).
    if let Some(p) = toks.iter().position(|t| *t == "@") {
        let end = if toks.get(p + 1).is_some_and(|t| amount_info(t).is_some()) { p + 2 } else { p + 1 };
        toks.drain(p..end);
    }
    // Numbers at the end of the name: a small integer is the quantity, others are unit prices.
    let has_letters = |t: &str| t.chars().any(char::is_alphabetic);
    while toks.len() > 1 && toks.iter().take(toks.len() - 1).any(|t| has_letters(t)) {
        let last = toks[toks.len() - 1];
        if has_letters(last) {
            break;
        }
        match amount_info(last) {
            Some(a) if a.decimals == 0 && !a.grouped && qty.is_none() && small_int(last, 999).is_some() => qty = Some(a.value),
            Some(_) => {}
            None => break,
        }
        toks.pop();
    }
    if qty.is_none() && toks.len() > 1 && has_letters(toks[1]) {
        if let Some(q) = small_int(toks[0], 99) {
            qty = Some(q);
            toks.remove(0);
        }
    }
    let name = toks.join(" ");
    let name = name.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | ':' | '.' | ',' | '*' | '#'));
    (name.to_string(), qty)
}

/// Words that make a row a title rather than the merchant's name.
fn is_generic_title(w: &[String]) -> bool {
    const G: [&str; 17] = [
        "tax",
        "invoice",
        "receipt",
        "bill",
        "cash",
        "memo",
        "retail",
        "estimate",
        "welcome",
        "to",
        "original",
        "duplicate",
        "copy",
        "customer",
        "sales",
        "the",
        "of",
    ];
    w.iter().all(|x| G.contains(&x.as_str()))
}

fn currency_of(text: &str) -> Option<String> {
    for w in text.split(|c: char| !c.is_alphanumeric()) {
        let u = w.to_uppercase();
        if ["INR", "USD", "EUR", "GBP", "JPY"].contains(&u.as_str()) {
            return Some(u);
        }
    }
    for c in text.chars() {
        if let Some(s) = SYMBOLS.iter().find(|s| s.0 == c) {
            return Some(s.1.to_string());
        }
    }
    if text.split(|c: char| !c.is_alphanumeric()).any(|w| w.eq_ignore_ascii_case("rs")) {
        return Some("INR".into());
    }
    None
}

/// Reads a receipt from the lines of one page: merchant, date, currency, items (rows with an amount above the first
/// total or subtotal), subtotal, tax and total.
pub fn receipt(lines: &[OcrLine]) -> Receipt {
    let rows = rows_of(lines);
    struct R {
        text: String,
        kind: Kind,
        amount: Option<(usize, Amount)>,
    }
    let rs: Vec<R> = rows
        .iter()
        .map(|row| {
            let text = row.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join(" ");
            let tokens: Vec<&str> = text.split_whitespace().collect();
            let amount = row_amount(&tokens);
            // A row with a date is never an item or a total.
            let kind = if find_date(&tokens).is_some() { Kind::Info } else { classify(&letter_words(&text)) };
            R { text, kind, amount }
        })
        .collect();
    let mut out = Receipt::default();
    let all_text = rs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>().join("\n");
    out.currency = currency_of(&all_text);
    out.date = rs.iter().find_map(|r| find_date(&r.text.split_whitespace().collect::<Vec<_>>()));

    let value = |r: &R| r.amount.map(|a| a.1.value);
    let stop = rs.iter().position(|r| matches!(r.kind, Kind::Total { .. } | Kind::Subtotal { .. })).unwrap_or(rs.len());
    // Whether amounts are written with decimals: the total decides, else most amounts.
    let total_row = rs.iter().find(|r| matches!(r.kind, Kind::Total { .. }) && r.amount.is_some());
    let decimal_style = match total_row {
        Some(r) => r.amount.is_some_and(|a| a.1.decimals > 0),
        None => {
            let (d, n) = rs.iter().filter_map(|r| r.amount).fold((0, 0), |(d, n), a| (d + usize::from(a.1.decimals > 0), n + 1));
            n > 0 && d * 2 >= n
        }
    };
    let item_amount = |a: &Amount| if decimal_style { a.decimals > 0 } else { a.decimals > 0 || a.grouped || a.value.abs() < 100_000.0 };

    let mut first_item = None;
    let mut pending: Option<String> = None;
    for (i, r) in rs.iter().enumerate().take(stop) {
        let tokens: Vec<&str> = r.text.split_whitespace().collect();
        match (r.kind, r.amount) {
            (Kind::Plain, Some((k, a))) if item_amount(&a) => {
                let (mut name, qty) = name_and_qty(&tokens[..k]);
                if !name.chars().any(char::is_alphabetic) {
                    match pending.take() {
                        Some(p) => name = p,
                        None => continue,
                    }
                }
                pending = None;
                first_item.get_or_insert(i);
                out.items.push(ReceiptItem { name, qty, amount: a.value });
            }
            (Kind::Discount, Some((k, a))) => {
                let (name, _) = name_and_qty(&tokens[..k]);
                pending = None;
                first_item.get_or_insert(i);
                out.items.push(ReceiptItem {
                    name: if name.is_empty() { "Discount".into() } else { name },
                    qty: None,
                    amount: -a.value.abs(),
                });
            }
            (Kind::Plain, None) if r.text.chars().filter(|c| c.is_alphabetic()).count() >= 2 => pending = Some(r.text.clone()),
            _ => pending = None,
        }
    }

    let head = first_item.unwrap_or(stop).min(6);
    out.merchant = rs.iter().take(head).find_map(|r| {
        let w = letter_words(&r.text);
        let letters = r.text.chars().filter(|c| c.is_alphabetic()).count();
        let date_row = find_date(&r.text.split_whitespace().collect::<Vec<_>>()).is_some();
        (letters >= 2 && r.kind != Kind::Info && !date_row && !is_generic_title(&w)).then(|| r.text.clone())
    });

    let totals: Vec<(bool, f64)> =
        rs.iter().filter_map(|r| if let Kind::Total { grand } = r.kind { value(r).map(|v| (grand, v)) } else { None }).collect();
    let grand: Vec<f64> = totals.iter().filter(|t| t.0).map(|t| t.1).collect();
    let pick = if grand.is_empty() { totals.iter().map(|t| t.1).collect() } else { grand };
    out.total = pick.into_iter().reduce(f64::max);

    out.subtotal = rs
        .iter()
        .find(|r| r.kind == Kind::Subtotal { explicit: true } && r.amount.is_some())
        .or_else(|| rs.iter().find(|r| r.kind == Kind::Subtotal { explicit: false } && r.amount.is_some()))
        .and_then(value);

    // Tax rows up to the last total (a GST breakup printed below the total would count twice), all of them if none is above.
    let last_total = rs.iter().rposition(|r| matches!(r.kind, Kind::Total { .. }));
    let tax_rows =
        |upto: usize| rs.iter().take(upto).filter(|r| matches!(r.kind, Kind::Tax { .. }) && r.amount.is_some()).collect::<Vec<_>>();
    let mut taxes = tax_rows(last_total.unwrap_or(rs.len()));
    if taxes.is_empty() {
        taxes = tax_rows(rs.len());
    }
    out.tax = match taxes.iter().rev().find(|r| r.kind == Kind::Tax { total: true }) {
        Some(r) => value(r),
        None if taxes.is_empty() => None,
        None => Some(round(taxes.iter().filter_map(|r| value(r)).sum())),
    };
    out
}

fn round(v: f64) -> f64 {
    let r = (v * 1e6).round() / 1e6;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

/// A number as a cell string.
fn num_cell(v: f64) -> String {
    format!("{}", round(v))
}

// ------------------------------------------------------------------ Excel

fn fit_widths(sheet: &mut Sheet, widths: &[usize]) {
    for (c, &w) in widths.iter().enumerate() {
        sheet.set_col_width(c as u32, Some((w as f32 * 1.15 + 2.0).clamp(6.0, 60.0)));
    }
}

/// One sheet per page ("Page 1", …) with the cells of [`table`]. Cells that read as amounts are stored as numbers (with a
/// "#,##0.00" or "#,##0" format when written that way); the rest as text.
pub fn table_xlsx(pages: &[Vec<OcrLine>]) -> Result<Vec<u8>, String> {
    table_xlsx_rows(&pages.iter().map(|lines| table(lines)).collect::<Vec<_>>())
}

/// Like [`table_xlsx`], from rows of cell text already made (e.g. by [`table_with_image`]).
pub fn table_xlsx_rows(pages: &[Vec<Vec<String>>]) -> Result<Vec<u8>, String> {
    let mut sheets = Vec::new();
    for (p, grid) in pages.iter().enumerate() {
        let mut sh = Sheet::named(&format!("Page {}", p + 1));
        let mut widths = Vec::new();
        for (r, row) in grid.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if widths.len() <= c {
                    widths.push(0);
                }
                widths[c] = widths[c].max(cell.chars().count());
                if cell.is_empty() {
                    continue;
                }
                let (r, c) = (r as u32, c as u32);
                match amount_info(cell) {
                    Some(a) => {
                        sh.set(r, c, &num_cell(a.value));
                        let num = match (a.decimals, a.grouped) {
                            (2, _) => 4,
                            (0, true) => 3,
                            _ => 0,
                        };
                        if num != 0 {
                            sh.set_fmt(r, c, CellFmt { num, ..Default::default() });
                        }
                    }
                    None => sh.set(r, c, &text_cell(cell)),
                }
            }
        }
        fit_widths(&mut sh, &widths);
        sheets.push(sh);
    }
    if sheets.is_empty() {
        sheets.push(Sheet::named("Page 1"));
    }
    xlsx::write(&Workbook { sheets })
}

/// Cell text that is never read as a formula (a leading space before '=').
fn text_cell(s: &str) -> String {
    if s.starts_with('=') {
        format!(" {s}")
    } else {
        s.to_string()
    }
}

fn receipt_sheet(name: &str, rc: &Receipt) -> Sheet {
    let mut sh = Sheet::named(name);
    let bold = CellFmt { bold: true, ..Default::default() };
    let money = CellFmt { num: 4, ..Default::default() };
    let money_bold = CellFmt { num: 4, bold: true, ..Default::default() };
    let mut name_w = 12;
    for (r, (label, v)) in [("Merchant", &rc.merchant), ("Date", &rc.date), ("Currency", &rc.currency)].into_iter().enumerate() {
        sh.set(r as u32, 0, label);
        sh.set_fmt(r as u32, 0, bold);
        if let Some(v) = v {
            sh.set(r as u32, 1, &text_cell(v));
        }
    }
    let head = 4u32;
    for (c, h) in ["Item", "Qty", "Amount"].into_iter().enumerate() {
        sh.set(head, c as u32, h);
        sh.set_fmt(head, c as u32, bold);
    }
    let first = head + 1;
    let mut r = first;
    for it in &rc.items {
        sh.set(r, 0, &text_cell(&it.name));
        name_w = name_w.max(it.name.chars().count());
        if let Some(q) = it.qty {
            sh.set(r, 1, &num_cell(q));
        }
        sh.set(r, 2, &num_cell(it.amount));
        sh.set_fmt(r, 2, money);
        r += 1;
    }
    let last = r.max(first + 1) - 1;
    r += 1;
    for (label, v) in [("Subtotal", rc.subtotal), ("Tax", rc.tax), ("Total", rc.total)] {
        sh.set(r, 0, label);
        sh.set_fmt(r, 0, bold);
        if let Some(v) = v {
            sh.set(r, 2, &num_cell(v));
        }
        sh.set_fmt(r, 2, if label == "Total" { money_bold } else { money });
        r += 1;
    }
    sh.set(r, 0, "Sum of items");
    sh.set_fmt(r, 0, bold);
    sh.set(r, 2, &format!("=SUM(C{}:C{})", first + 1, last + 1));
    sh.set_fmt(r, 2, money);
    fit_widths(&mut sh, &[name_w.max(rc.merchant.as_ref().map_or(0, |m| m.chars().count()) / 2), 8, 12]);
    sh
}

/// A workbook with the receipt of each page: one sheet "Receipt" (or "Receipt 1", "Receipt 2"… for several pages) with the
/// merchant, date and currency at the top, an Item | Qty | Amount table, the subtotal, tax and total as printed, and a
/// "Sum of items" row with a =SUM() formula over the item amounts to compare with them.
pub fn receipt_xlsx(pages: &[Vec<OcrLine>]) -> Result<Vec<u8>, String> {
    let sheets: Vec<Sheet> = if pages.len() <= 1 {
        vec![receipt_sheet("Receipt", &receipt(pages.first().map_or(&[][..], |p| p.as_slice())))]
    } else {
        pages.iter().enumerate().map(|(i, p)| receipt_sheet(&format!("Receipt {}", i + 1), &receipt(p))).collect()
    };
    xlsx::write(&Workbook { sheets })
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn ln(text: &str, l: i32, t: i32, r: i32, b: i32) -> OcrLine {
        OcrLine { text: text.into(), l, t, r, b }
    }

    /// A fixed shuffle (no rand crate).
    fn shuffled(mut v: Vec<OcrLine>) -> Vec<OcrLine> {
        let n = v.len();
        for i in 0..n {
            v.swap(i, (i * 7 + 3) % n);
        }
        v.reverse();
        v
    }

    fn texts(rows: &[Vec<OcrLine>]) -> Vec<Vec<&str>> {
        rows.iter().map(|r| r.iter().map(|l| l.text.as_str()).collect()).collect()
    }

    #[test]
    fn reading_order_sorts_shuffled_lines_into_rows() {
        let lines = vec![
            ln("Title", 100, 10, 400, 50),
            ln("left", 100, 100, 200, 120),
            ln("middle", 300, 103, 400, 122), // a bit lower: still the same row
            ln("right", 500, 98, 600, 118),
            ln("next", 100, 130, 200, 150),
            ln("   ", 0, 0, 10, 10), // no text: left out
            ln("last", 300, 200, 400, 220),
            ln("inverted box", 600, 220, 500, 200), // corners swapped
        ];
        let rows = reading_order(&shuffled(lines));
        assert_eq!(texts(&rows), vec![vec!["Title"], vec!["left", "middle", "right"], vec!["next"], vec!["last", "inverted box"]]);
        assert!(reading_order(&[]).is_empty());
    }

    fn body_page() -> Vec<OcrLine> {
        vec![
            ln("Annual Report", 100, 20, 600, 60), // a heading: twice as tall
            ln("This is the first para-", 100, 80, 900, 100),
            ln("graph of the text, and it", 100, 105, 900, 125),
            ln("ends here.", 100, 130, 400, 150), // short line that ends a sentence
            ln("Second paragraph starts on a long well-", 100, 155, 900, 175),
            ln("Known line goes on to the end of the line", 100, 180, 900, 200), // capital: the hyphen stays
            ln("and stops.", 100, 205, 900, 225),
            ln("Name", 100, 230, 200, 250),
            ln("Value", 500, 230, 600, 250), // wide gap in the row
            ln("Third one after a gap.", 100, 290, 900, 310),
            ln("Indented quote", 300, 315, 900, 335),
        ]
    }

    #[test]
    fn paragraphs_join_lines_hyphens_and_split_headings() {
        let p = paragraphs(&shuffled(body_page()));
        assert_eq!(
            p,
            vec![
                "Annual Report",
                "This is the first paragraph of the text, and it ends here.",
                "Second paragraph starts on a long well- Known line goes on to the end of the line and stops.",
                "Name  Value",
                "Third one after a gap.",
                "Indented quote",
            ]
        );
    }

    #[test]
    fn plain_text_has_blank_lines_between_paragraphs_and_pages() {
        let pages = vec![
            vec![ln("One line.", 10, 10, 200, 30)],
            vec![],
            vec![ln("Page three", 10, 10, 200, 30), ln("Next part", 10, 100, 200, 120)],
        ];
        assert_eq!(plain_text(&pages), "One line.\n\nPage three\n\nNext part\n");
        assert_eq!(plain_text(&[]), "");
    }

    fn unzip(bytes: &[u8], name: &str) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    }

    #[test]
    fn docx_has_paragraphs_a_heading_and_a_page_break() {
        let mut page2 = vec![ln("Fish & <chips> \u{1} \"quoted\"", 10, 10, 300, 30)];
        page2.push(ln("Total", 10, 35, 60, 55));
        page2.push(ln("12.00", 400, 35, 460, 55));
        let bytes = docx(&[body_page(), page2]).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(&bytes[..])).unwrap();
        for part in ["[Content_Types].xml", "_rels/.rels", "word/document.xml", "word/styles.xml", "word/_rels/document.xml.rels"] {
            assert!(z.by_name(part).is_ok(), "{part}");
        }
        let doc = unzip(&bytes, "word/document.xml");
        assert!(crate::xml::parse(doc.as_bytes()).is_ok(), "well-formed");
        assert!(doc.contains("<w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Annual Report</w:t>"), "{doc}");
        assert!(doc.contains(">This is the first paragraph of the text, and it ends here.</w:t>"));
        assert_eq!(doc.matches("Heading1").count(), 1, "only the tall row is a heading");
        assert_eq!(doc.matches("<w:br w:type=\"page\"/>").count(), 1);
        assert!(doc.find("Indented quote").unwrap() < doc.find("w:type=\"page\"").unwrap());
        assert!(doc.contains("Fish &amp; &lt;chips&gt; &quot;quoted&quot;"), "escaped, control character dropped: {doc}");
        assert!(doc.contains(">Name</w:t><w:tab/><w:t xml:space=\"preserve\">Value<"), "a wide gap is a tab");
        assert!(doc.contains("<w:pgSz w:w=\"11906\" w:h=\"16838\"/>"));
        assert!(unzip(&bytes, "word/styles.xml").contains("w:styleId=\"Heading1\""));
        assert!(crate::xml::parse(docx(&[]).map(|b| unzip(&b, "word/document.xml")).unwrap().as_bytes()).is_ok());
    }

    fn grid_lines() -> Vec<OcrLine> {
        vec![
            ln("Name", 100, 100, 180, 130),
            ln("Qty", 400, 100, 450, 130),
            ln("Price", 600, 100, 680, 130),
            ln("Apple", 100, 150, 190, 180),
            ln("3", 400, 150, 420, 180),
            ln("1.20", 600, 150, 660, 180),
            ln("Banana split", 100, 200, 290, 230), // qty missing
            ln("2.50", 600, 200, 660, 230),
            ln("Cherry 12", 100, 250, 450, 280), // two cells read as one line
            ln("0.80", 600, 250, 660, 280),
        ]
    }

    #[test]
    fn table_finds_columns_with_missing_and_merged_cells() {
        let g = table(&shuffled(grid_lines()));
        let want: Vec<Vec<&str>> =
            vec![vec!["Name", "Qty", "Price"], vec!["Apple", "3", "1.20"], vec!["Banana split", "", "2.50"], vec!["Cherry 12", "", "0.80"]];
        assert_eq!(g, want);
        // A column used by one row only is still a column; a lone row is one row of cells.
        let mut lines = grid_lines();
        lines.push(ln("note", 520, 150, 560, 180));
        let g = table(&lines);
        assert_eq!(g[1], vec!["Apple", "3", "note", "1.20"]);
        assert_eq!(g[0], vec!["Name", "Qty", "", "Price"]);
        assert_eq!(table(&[ln("a", 0, 0, 10, 10), ln("b", 100, 0, 110, 10)]), vec![vec!["a", "b"]]);
        assert!(table(&[]).is_empty());
    }

    fn fake_grid(xs: &[i32], ys: &[i32], confidence: f32) -> TableGrid {
        use crate::imaging::{RuleLine, TableCell};
        let rule = |pos: i32, start: i32, end: i32| RuleLine { pos, start, end, thickness: 2, density: 1.0 };
        let mut cells = Vec::new();
        if xs.len() >= 2 && ys.len() >= 2 {
            for r in 0..ys.len() - 1 {
                for c in 0..xs.len() - 1 {
                    cells.push(TableCell { l: xs[c], t: ys[r], r: xs[c + 1], b: ys[r + 1] });
                }
            }
        }
        TableGrid {
            xs: xs.to_vec(),
            ys: ys.to_vec(),
            horizontal: ys.iter().map(|&y| rule(y, xs.first().copied().unwrap_or(0), xs.last().copied().unwrap_or(0))).collect(),
            vertical: xs.iter().map(|&x| rule(x, ys.first().copied().unwrap_or(0), ys.last().copied().unwrap_or(0))).collect(),
            cells,
            confidence,
            angle_deg: 0.0,
        }
    }

    #[test]
    fn grid_assigns_cells_keeps_empty_and_joins_multi_line() {
        // 3 columns x 3 rows of rules; the middle row is empty, one cell wraps over two lines, and there is a
        // title above and a note below the grid.
        let grid = fake_grid(&[100, 300, 500, 700], &[100, 200, 300, 400], 0.9);
        let lines = vec![
            ln("Quarterly report", 100, 30, 400, 60),
            ln("Name", 120, 130, 200, 155),
            ln("Qty", 320, 130, 370, 155),
            ln("Price", 520, 130, 590, 155),
            ln("A very long", 120, 310, 260, 335),
            ln("item name", 120, 340, 240, 365),
            ln("1.20", 520, 325, 580, 350),
            ln("Prices include tax", 100, 450, 400, 475),
        ];
        let g = table_with_grid(&shuffled(lines), &grid);
        let want: Vec<Vec<&str>> = vec![
            vec!["Quarterly report", "", ""],
            vec!["Name", "Qty", "Price"],
            vec!["", "", ""], // the empty ruled row is kept
            vec!["A very long\nitem name", "", "1.20"],
            vec!["Prices include tax", "", ""],
        ];
        assert_eq!(g, want);
    }

    #[test]
    fn weak_or_absent_grid_falls_back_to_geometry() {
        let lines = grid_lines();
        let want = table(&lines);
        // No grid at all (borderless receipt), a lone header rule, an outer box, and a low-confidence grid.
        assert_eq!(table_with_grid(&lines, &TableGrid::default()), want);
        assert_eq!(table_with_grid(&lines, &fake_grid(&[], &[140], 0.2)), want);
        assert_eq!(table_with_grid(&lines, &fake_grid(&[80, 720], &[80, 320], 0.9)), want);
        assert_eq!(table_with_grid(&lines, &fake_grid(&[80, 380, 720], &[80, 140, 320], 0.3)), want);
        // A confident grid the text mostly sits outside of is not trusted either.
        assert_eq!(table_with_grid(&lines, &fake_grid(&[0, 60, 120], &[0, 60, 120], 0.9)), want);
        assert!(table_with_grid(&[], &fake_grid(&[0, 100, 200], &[0, 100, 200], 0.9)).is_empty());
    }

    #[test]
    fn horizontal_rules_alone_give_row_bands() {
        // Booktabs: rules above, below the header and below the table; columns come from empty bands.
        let grid = fake_grid(&[], &[100, 170, 240, 310], 0.45);
        let lines = vec![
            ln("Name", 100, 120, 180, 145),
            ln("Qty", 400, 120, 450, 145),
            ln("Apple", 100, 190, 190, 215),
            ln("3", 400, 190, 420, 215),
            ln("Pear", 100, 260, 170, 285),
            // qty missing in the last row: the empty cell is kept
        ];
        assert_eq!(table_with_grid(&lines, &grid), vec![vec!["Name", "Qty"], vec!["Apple", "3"], vec!["Pear", ""]]);

        // A receipt's separator lines make bands full of reading rows: not a table, fall back.
        let mut receipt = Vec::new();
        for r in 0..8 {
            receipt.push(ln("Item", 60, 120 + r * 40, 200, 145 + r * 40));
            receipt.push(ln("1.00", 400, 120 + r * 40, 460, 145 + r * 40));
        }
        let separators = fake_grid(&[], &[100, 280, 460], 0.45);
        assert_eq!(table_with_grid(&receipt, &separators), table(&receipt));
    }

    #[test]
    fn vertical_rules_alone_give_columns() {
        // Column rules with only the outer horizontal box: rows come from reading order, not one tall band.
        let grid = fake_grid(&[100, 300, 500, 700], &[80, 320], 0.9);
        let lines = vec![
            ln("Name", 120, 100, 200, 125),
            ln("Qty", 320, 100, 370, 125),
            ln("Price", 520, 100, 590, 125),
            ln("Apple", 120, 160, 200, 185),
            ln("1.20", 520, 160, 580, 185),
        ];
        assert_eq!(table_with_grid(&lines, &grid), vec![vec!["Name", "Qty", "Price"], vec!["Apple", "", "1.20"]]);
    }

    #[test]
    fn table_with_image_detects_the_grid_from_pixels() {
        // A ruled 2x2 table drawn into an RGBA page, OCR lines inside its cells.
        let (w, h) = (800usize, 500usize);
        let mut rgba = vec![255u8; w * h * 4];
        let mut px = |x: usize, y: usize| {
            let i = (y * w + x) * 4;
            rgba[i..i + 3].fill(20);
        };
        for &y in &[100usize, 220, 340] {
            for x in 100..=700 {
                px(x, y);
                px(x, y + 1);
            }
        }
        for &x in &[100usize, 400, 700] {
            for y in 100..=340 {
                px(x, y);
                px(x + 1, y);
            }
        }
        let lines = vec![
            ln("Name", 130, 140, 220, 165),
            ln("Price", 430, 140, 510, 165),
            ln("Apple", 130, 260, 220, 285),
            ln("1.20", 430, 260, 490, 285),
        ];
        assert_eq!(table_with_image(&lines, &rgba, w, h), vec![vec!["Name", "Price"], vec!["Apple", "1.20"]]);
        // The same lines on a blank page fall back to geometry (same answer here, by the empty bands).
        let blank = vec![255u8; w * h * 4];
        assert_eq!(table_with_image(&lines, &blank, w, h), table(&lines));
    }

    #[test]
    fn parse_amount_reads_amounts_and_rejects_other_numbers() {
        let ok = [
            ("1,234.56", 1234.56),
            ("1.234,56", 1234.56),
            ("1,23,456.00", 123456.0),
            ("₹ 99", 99.0),
            ("₹99.50", 99.5),
            ("Rs.500/-", 500.0),
            ("500/-", 500.0),
            ("$12.00", 12.0),
            ("-$3.00", -3.0),
            ("12.5", 12.5),
            ("-3.00", -3.0),
            ("(3.00)", -3.0),
            ("3.00-", -3.0),
            ("12,50", 12.5),
            ("1,234", 1234.0),
            ("1.234.567", 1234567.0),
            ("0.99", 0.99),
            (".75", 0.75),
            ("€ 4,20", 4.2),
            ("12.00 USD", 12.0),
            ("1234567", 1234567.0),
            ("7", 7.0),
        ];
        for (s, v) in ok {
            assert_eq!(parse_amount(s), Some(v), "{s}");
        }
        let bad = [
            "",
            "abc",
            "12/12/2026",
            "2026-12-12",
            "12.12.2026",
            "12:30",
            "9876543210",
            "12345678",
            "+91 98765 43210",
            "98765-43210",
            "18%",
            "2.5%",
            "0731",
            "1,2345",
            "1.2.3",
            "12.",
            "₹",
            "--3",
            "1.23456",
            "12a",
            "1,234,56.00",
        ];
        for s in bad {
            assert_eq!(parse_amount(s), None, "{s}");
        }
    }

    fn indian_receipt() -> Vec<OcrLine> {
        let mut v = Vec::new();
        let mut y = 20;
        let mut row = |cells: &[(&str, i32, i32)]| {
            for &(t, l, r) in cells {
                v.push(ln(t, l, y, r, y + 24));
            }
            y += 34;
        };
        row(&[("TAX INVOICE", 250, 450)]);
        row(&[("Sharma Sweets & Restaurant", 150, 550)]);
        row(&[("MG Road, Indore 452001", 180, 520)]);
        row(&[("GSTIN: 23ABCDE1234F1Z5", 180, 520)]);
        row(&[("Bill No: 1042", 20, 200), ("Date: 12/12/2026", 400, 680)]);
        row(&[("Item", 20, 80), ("Qty", 400, 450), ("Amount", 560, 680)]);
        row(&[("Masala Dosa", 20, 200), ("2", 420, 435), ("₹ 240.00", 560, 680)]);
        row(&[("Paneer Tikka", 20, 210), ("1", 420, 435), ("₹ 320.00", 560, 680)]);
        row(&[("Sweet Lassi", 20, 190), ("2", 420, 435), ("₹ 120.00", 560, 680)]);
        row(&[("Sub Total", 20, 160), ("₹ 680.00", 560, 680)]);
        row(&[("CGST @2.5%", 20, 200), ("₹ 17.00", 560, 680)]);
        row(&[("SGST @2.5%", 20, 200), ("₹ 17.00", 560, 680)]);
        row(&[("Round Off", 20, 160), ("0.00", 560, 680)]);
        row(&[("Grand Total", 20, 200), ("₹ 714.00", 560, 680)]);
        row(&[("Paid by UPI", 20, 200), ("₹ 714.00", 560, 680)]);
        row(&[("Thank you! Visit again", 150, 550)]);
        v
    }

    fn us_receipt() -> Vec<OcrLine> {
        let mut v = Vec::new();
        let mut y = 10;
        let mut row = |cells: &[(&str, i32, i32)]| {
            for &(t, l, r) in cells {
                v.push(ln(t, l, y, r, y + 20));
            }
            y += 28;
        };
        row(&[("Blue Bottle Coffee", 100, 400)]);
        row(&[("123 Main St", 120, 380)]);
        row(&[("Springfield, IL 62704", 100, 400)]);
        row(&[("Dec 12, 2026 10:42 AM", 100, 400)]);
        row(&[("2 x Coffee", 10, 200), ("7.00", 420, 480)]);
        row(&[("Bagel", 10, 120), ("3.50 T", 420, 495)]);
        row(&[("Coupon", 10, 140), ("-1.00", 420, 480)]);
        row(&[("Subtotal", 10, 150), ("9.50", 420, 480)]);
        row(&[("Tax 8%", 10, 120), ("0.76", 420, 480)]);
        row(&[("Total", 10, 100), ("$10.26", 410, 480)]);
        row(&[("Cash", 10, 100), ("$20.00", 410, 480)]);
        row(&[("Change", 10, 120), ("$9.74", 410, 480)]);
        v
    }

    #[test]
    fn receipt_reads_an_indian_bill() {
        let r = receipt(&shuffled(indian_receipt()));
        assert_eq!(r.merchant.as_deref(), Some("Sharma Sweets & Restaurant"));
        assert_eq!(r.date.as_deref(), Some("12/12/2026"));
        assert_eq!(r.currency.as_deref(), Some("INR"));
        let items: Vec<(&str, Option<f64>, f64)> = r.items.iter().map(|i| (i.name.as_str(), i.qty, i.amount)).collect();
        assert_eq!(items, vec![("Masala Dosa", Some(2.0), 240.0), ("Paneer Tikka", Some(1.0), 320.0), ("Sweet Lassi", Some(2.0), 120.0)]);
        assert_eq!((r.subtotal, r.tax, r.total), (Some(680.0), Some(34.0), Some(714.0)));
    }

    #[test]
    fn receipt_reads_a_us_receipt() {
        let r = receipt(&us_receipt());
        assert_eq!(r.merchant.as_deref(), Some("Blue Bottle Coffee"));
        assert_eq!(r.date.as_deref(), Some("Dec 12, 2026"));
        assert_eq!(r.currency.as_deref(), Some("USD"));
        let items: Vec<(&str, Option<f64>, f64)> = r.items.iter().map(|i| (i.name.as_str(), i.qty, i.amount)).collect();
        assert_eq!(items, vec![("Coffee", Some(2.0), 7.0), ("Bagel", None, 3.5), ("Coupon", None, -1.0)]);
        assert_eq!((r.subtotal, r.tax, r.total), (Some(9.5), Some(0.76), Some(10.26)));
        assert_eq!(receipt(&[]), Receipt::default());
    }

    #[test]
    fn receipt_details() {
        let row = |t: &str, y: i32| ln(t, 10, y, 400, y + 20);
        let r = receipt(&[
            row("Corner Shop", 0),
            row("12 Dec 2026", 30),
            row("Tea x2 40", 60),
            row("Biscuits 3 @ 10 30", 90),
            row("Total 70", 120),
            row("Total 75", 150),
        ]);
        assert_eq!(r.date.as_deref(), Some("12 Dec 2026"));
        assert_eq!(r.currency, None);
        assert_eq!(
            r.items,
            vec![
                ReceiptItem { name: "Tea".into(), qty: Some(2.0), amount: 40.0 },
                ReceiptItem { name: "Biscuits".into(), qty: Some(3.0), amount: 30.0 }
            ]
        );
        assert_eq!(r.total, Some(75.0), "the largest total");
        // A name and its price on two rows; "Total GST" wins over the parts; "Total" with a grand total present.
        let r = receipt(&[
            row("Cafe", 0),
            row("Filter Coffee", 30),
            row("45.00", 60),
            row("Total 105.00", 90),
            row("CGST 2.50", 120),
            row("SGST 2.50", 150),
            row("Total GST 5.00", 180),
            row("Grand Total 100.00", 210),
            row("2026-12-12", 240),
        ]);
        assert_eq!(r.items, vec![ReceiptItem { name: "Filter Coffee".into(), qty: None, amount: 45.0 }]);
        assert_eq!((r.tax, r.total), (Some(5.0), Some(100.0)));
        assert_eq!(r.date.as_deref(), Some("2026-12-12"));
    }

    #[test]
    fn table_xlsx_writes_a_sheet_per_page_with_numbers() {
        let pages = vec![grid_lines(), vec![ln("Total", 10, 10, 100, 30), ln("1,234.50", 300, 10, 400, 30), ln("=1+1", 500, 10, 560, 30)]];
        let bytes = table_xlsx(&pages).unwrap();
        let wb = xlsx::read(&bytes).unwrap();
        assert_eq!(wb.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["Page 1", "Page 2"]);
        let s = &wb.sheets[0];
        assert_eq!(s.raw(0, 0), "Name");
        assert_eq!(s.raw(2, 0), "Banana split");
        assert_eq!(s.value(1, 1), crate::Value::Number(3.0));
        assert_eq!(s.value(1, 2), crate::Value::Number(1.2));
        assert_eq!(s.shown(1, 2), "1.20");
        assert!(s.col_width(0).unwrap() > s.col_width(1).unwrap());
        let p2 = &wb.sheets[1];
        assert_eq!(p2.value(0, 1), crate::Value::Number(1234.5));
        assert_eq!(p2.shown(0, 1), "1,234.50");
        assert!(!p2.raw(0, 2).starts_with('='), "text is never a formula");
        assert_eq!(xlsx::read(&table_xlsx(&[]).unwrap()).unwrap().sheets.len(), 1);
    }

    #[test]
    fn receipt_xlsx_has_items_totals_and_a_sum_formula() {
        let bytes = receipt_xlsx(&[indian_receipt()]).unwrap();
        let wb = xlsx::read(&bytes).unwrap();
        assert_eq!(wb.sheets.len(), 1);
        let s = &wb.sheets[0];
        assert_eq!(s.name, "Receipt");
        assert_eq!((s.raw(0, 0), s.raw(0, 1)), ("Merchant".to_string(), "Sharma Sweets & Restaurant".to_string()));
        assert_eq!(s.raw(1, 1), "12/12/2026");
        assert_eq!(s.raw(2, 1), "INR");
        assert_eq!((s.raw(4, 0), s.raw(4, 1), s.raw(4, 2)), ("Item".into(), "Qty".into(), "Amount".into()));
        assert_eq!(s.raw(5, 0), "Masala Dosa");
        assert_eq!(s.value(5, 1), crate::Value::Number(2.0));
        assert_eq!(s.value(7, 2), crate::Value::Number(120.0));
        assert_eq!(s.raw(9, 0), "Subtotal");
        assert_eq!(s.value(9, 2), crate::Value::Number(680.0));
        assert_eq!(s.value(10, 2), crate::Value::Number(34.0));
        assert_eq!(s.value(11, 2), crate::Value::Number(714.0));
        assert_eq!(s.raw(12, 0), "Sum of items");
        assert_eq!(s.raw(12, 2), "=SUM(C6:C8)");
        assert_eq!(s.value(12, 2), crate::Value::Number(680.0));
        assert_eq!(s.shown(5, 2), "240.00");
        // Several pages: a sheet each.
        let wb = xlsx::read(&receipt_xlsx(&[indian_receipt(), us_receipt()]).unwrap()).unwrap();
        assert_eq!(wb.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["Receipt 1", "Receipt 2"]);
        assert_eq!(wb.sheets[1].raw(12, 0), "Sum of items");
        assert_eq!(wb.sheets[1].value(12, 2), crate::Value::Number(9.5));
        // No receipt read: the layout is still there and the sum is 0.
        let wb = xlsx::read(&receipt_xlsx(&[]).unwrap()).unwrap();
        assert_eq!(wb.sheets[0].raw(9, 0), "Sum of items");
        assert_eq!(wb.sheets[0].value(9, 2), crate::Value::Number(0.0));
    }

    #[test]
    fn the_table_of_tesseract_gives_lines() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
            1\t1\t0\t0\t0\t0\t0\t0\t900\t900\t-1\t\n5\t1\t1\t1\t1\t1\t10\t20\t50\t12\t96.1\tDear\n5\t1\t1\t1\t1\t2\t70\t18\t40\t14\t95\tAda,\n\
            5\t1\t1\t1\t2\t1\t10\t60\t30\t12\t4\t~|\n5\t1\t1\t1\t2\t2\t50\t60\t30\t12\t90\tyes\nbroken";
        let l = tesseract_lines(tsv);
        assert_eq!(l.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Dear Ada,", "yes"]);
        assert_eq!((l[0].l, l[0].t, l[0].r, l[0].b), (10, 18, 110, 32));
    }

    /// Writes sample files for a manual check with LibreOffice: `SCAN_EXPORT_SAMPLES=/tmp/dir cargo test ... samples`.
    #[test]
    fn samples() {
        let Ok(dir) = std::env::var("SCAN_EXPORT_SAMPLES") else { return };
        std::fs::write(format!("{dir}/scan.docx"), docx(&[body_page(), indian_receipt()]).unwrap()).unwrap();
        std::fs::write(format!("{dir}/table.xlsx"), table_xlsx(&[grid_lines()]).unwrap()).unwrap();
        std::fs::write(format!("{dir}/receipt.xlsx"), receipt_xlsx(&[indian_receipt(), us_receipt()]).unwrap()).unwrap();
        std::fs::write(format!("{dir}/scan.txt"), plain_text(&[body_page(), us_receipt()])).unwrap();
    }
}
