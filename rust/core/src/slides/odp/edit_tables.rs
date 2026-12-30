//! In-place edits of tables, charts and media.

use super::*;


impl OdpDoc {
    pub(super) fn add_table_impl(&mut self, slide: i32, rows: i32, cols: i32) -> Option<i32> {
        self.page(slide)?;
        let r = rows.clamp(1, 30);
        let c = cols.clamp(1, 12);
        let id = self.next_id();
        let w = self.page_w * 0.8;
        let rh = (self.page_h * 0.08).max(28.8);
        let co = self.fresh_style("VofCo");
        self.add_style(&format!(
            "<style:style style:name=\"{co}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{}\" style:use-optimal-column-width=\"false\"/></style:style>",
            cm(w / c as f32)
        ));
        let ro = self.fresh_style("VofRo");
        self.add_style(&format!(
            "<style:style style:name=\"{ro}\" style:family=\"table-row\"><style:table-row-properties style:row-height=\"{}\" style:use-optimal-row-height=\"false\"/></style:style>",
            cm(rh)
        ));
        let head = self.cell_style("4f7cac");
        let odd = self.cell_style("e3eaf3");
        let even = self.cell_style("f2f5f9");
        let t_head = self.fresh_style("VofTc");
        self.add_style(&format!(
            "<style:style style:name=\"{t_head}\" style:family=\"text\"><style:text-properties fo:color=\"#ffffff\" fo:font-weight=\"bold\" fo:font-size=\"16pt\"/></style:style>"
        ));
        let t_body = self.fresh_style("VofTc");
        self.add_style(&format!(
            "<style:style style:name=\"{t_body}\" style:family=\"text\"><style:text-properties fo:color=\"#1f1f1f\" fo:font-size=\"16pt\"/></style:style>"
        ));
        let body: String = (0..r)
            .map(|ri| {
                format!(
                    "<table:table-row table:style-name=\"{ro}\" table:default-cell-style-name=\"{}\">{}</table:table-row>",
                    if ri == 0 { &head } else if ri % 2 == 1 { &odd } else { &even },
                    (0..c)
                        .map(|_| format!(
                            "<table:table-cell><text:p><text:span text:style-name=\"{}\"></text:span></text:p></table:table-cell>",
                            if ri == 0 { &t_head } else { &t_body }
                        ))
                        .collect::<String>()
                )
            })
            .collect();
        let xml = format!(
            "<draw:frame draw:name=\"Voffice table {id}\" draw:layer=\"layout\" svg:width=\"{}\" svg:height=\"{}\" svg:x=\"{}\" svg:y=\"{}\">\
             <table:table>{}{body}</table:table></draw:frame>",
            cm(w),
            cm(rh * r as f32),
            cm((self.page_w - w) / 2.0),
            cm(self.page_h * 0.28),
            (0..c).map(|_| format!("<table:table-column table:style-name=\"{co}\"/>")).collect::<String>()
        );
        if self.add_to_page(slide, &xml) { Some(id) } else { None }
    }

    pub(super) fn table_cells_impl(&mut self, slide: i32, id: i32) -> Option<Vec<Vec<String>>> {
        let (_, t) = self.table_of(slide, id)?;
        Some(
            table_grid(&t)
                .iter()
                .map(|row| row.iter().map(|c| if c.name == "table:covered-table-cell" { String::new() } else { cell_text(c) }).collect())
                .collect(),
        )
    }

    pub(super) fn set_table_impl(&mut self, slide: i32, id: i32, cells: &[Vec<String>]) -> bool {
        let Some((frame_idx, t)) = self.table_of(slide, id) else { return false };
        if cells.is_empty() || cells.iter().all(|r| r.is_empty()) {
            return false;
        }
        let rows: Vec<Node> = t.kids("table:table-row").cloned().collect();
        if rows.is_empty() {
            return false;
        }
        let Some(frame) = self.page(slide).and_then(|p| p.children.get(frame_idx)).cloned() else { return false };
        let mut table = t;
        if !merged_in(&table) {
            let r = cells.len();
            let c = cells.iter().map(|row| row.len()).max().unwrap_or(1).max(1);
            let cols: Vec<Node> = table
                .kids("table:table-column")
                .flat_map(|col| {
                    let n = col.attr("table:number-columns-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 64);
                    (0..n)
                        .map(|_| {
                            let mut col = col.clone();
                            col.set_attr("table:number-columns-repeated", None);
                            col
                        })
                        .collect::<Vec<_>>()
                })
                .collect();
            if cols.len() != c || table.kids("table:table-column").count() != c {
                let fw = pt(frame.attr("svg:width")).unwrap_or(self.page_w * 0.8);
                let co = self.fresh_style("VofCo");
                self.add_style(&format!(
                    "<style:style style:name=\"{co}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{}\" style:use-optimal-column-width=\"false\"/></style:style>",
                    cm(fw / c as f32)
                ));
                let base = cols.last().cloned().unwrap_or_else(|| Node::new("table:table-column", &[]));
                let at = table.children.iter().position(|n| n.name == "table:table-column").unwrap_or(0);
                remove_children(&mut table, false, |n| n.name == "table:table-column");
                let new_cols: Vec<Node> = (0..c)
                    .map(|_| {
                        let mut col = base.clone();
                        col.set_attr("table:style-name", Some(&co));
                        col
                    })
                    .collect();
                insert_children(&mut table, at, new_cols);
            }
            let new_rows: Vec<Node> = (0..r)
                .map(|ri| {
                    // `rows` is not empty: set_table returned above when it was.
                    let src = &rows[ri.min(rows.len() - 1)];
                    let tcs: Vec<Node> = src.kids("table:table-cell").cloned().collect();
                    let mut out = Node::new(&src.name, &[]);
                    out.attrs = src.attrs.clone();
                    for ci in 0..c {
                        let cell = match tcs.get(ci) {
                            Some(cell) => cell.clone(),
                            None => {
                                let mut cell = tcs.last().cloned().unwrap_or_else(|| Node::new("table:table-cell", &[]));
                                cell.set_attr("table:number-columns-repeated", None);
                                cell
                            }
                        };
                        out.add(cell);
                    }
                    out
                })
                .collect();
            let at = table.children.iter().position(|n| n.name == "table:table-row").unwrap_or(table.children.len());
            remove_children(&mut table, false, |n| n.name == "table:table-row");
            // the frame's height follows the rows, where their heights are known
            let hs: Vec<Option<f32>> = new_rows
                .iter()
                .map(|rw| {
                    rw.attr("table:style-name")
                        .and_then(|name| self.style_node(Some(name)))
                        .and_then(|st| st.child("style:table-row-properties"))
                        .and_then(|p| pt(p.attr("style:row-height")))
                })
                .collect();
            insert_children(&mut table, at, new_rows);
            if let Some(total) = hs.iter().copied().sum::<Option<f32>>() {
                if let Some(page) = self.page_mut(slide) {
                    page.children[frame_idx].set_attr("svg:height", Some(&cm(total)));
                }
            }
        }
        // write the cell texts into the (possibly rebuilt) grid
        let grid_rows: Vec<usize> = table.children.iter().enumerate().filter(|(_, n)| n.name == "table:table-row").map(|(i, _)| i).collect();
        for (ri, &row_idx) in grid_rows.iter().enumerate() {
            let cell_idx: Vec<usize> = table.children[row_idx]
                .children
                .iter()
                .enumerate()
                .filter(|(_, n)| n.name == "table:table-cell" || n.name == "table:covered-table-cell")
                .map(|(i, _)| i)
                .collect();
            for (ci, &idx) in cell_idx.iter().enumerate() {
                let cell = &mut table.children[row_idx].children[idx];
                if cell.name != "table:covered-table-cell" {
                    let text = cells.get(ri).and_then(|row| row.get(ci)).cloned().unwrap_or_default();
                    set_cell_text(cell, &text);
                }
            }
        }
        if let Some(page) = self.page_mut(slide) {
            if let Some(frame) = page.children.get_mut(frame_idx) {
                if let Some(slot) = frame.children.iter_mut().find(|c| c.name == "table:table") {
                    *slot = table;
                }
            }
        }
        self.bump();
        true
    }

    pub(super) fn table_has_merged_cells_impl(&mut self, slide: i32, id: i32) -> bool {
        self.table_of(slide, id).map(|(_, t)| merged_in(&t)).unwrap_or(false)
    }

    pub(super) fn add_chart_impl(&mut self, slide: i32, kind: i32, categories: &[String], series: &[(String, Vec<f64>)], title: &str) -> Option<i32> {
        self.page(slide)?;
        let cats: Vec<String> = categories.iter().map(|c| c.trim().to_string()).take(200).collect();
        let sers: Vec<(String, Vec<f64>)> = series
            .iter()
            .take(20)
            .map(|(name, values)| {
                let name = name.trim();
                (if name.is_empty() { "Series".to_string() } else { name.to_string() }, values.clone())
            })
            .collect();
        if cats.is_empty() || sers.is_empty() || sers.iter().all(|(_, v)| v.is_empty()) {
            return None;
        }
        let k = kind.clamp(0, 3);
        let obj = self
            .entries
            .iter()
            .filter_map(|(name, _)| {
                let rest = name.strip_prefix("Object ")?.strip_suffix("/content.xml")?;
                rest.parse::<i32>().ok()
            })
            .max()
            .unwrap_or(0)
            + 1;
        let dir = format!("Object {obj}");
        set_entry(&mut self.entries, &format!("{dir}/content.xml"), chart_content_xml(k, &cats, &sers, title.trim()).into_bytes());
        set_entry(
            &mut self.entries,
            &format!("{dir}/styles.xml"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-styles xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" office:version=\"1.3\"><office:styles/></office:document-styles>"
                .as_bytes()
                .to_vec(),
        );
        set_entry(
            &mut self.entries,
            &format!("{dir}/meta.xml"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-meta xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" office:version=\"1.3\"><office:meta/></office:document-meta>"
                .as_bytes()
                .to_vec(),
        );
        self.add_manifest(&format!("{dir}/"), "application/vnd.oasis.opendocument.chart");
        self.add_manifest(&format!("{dir}/content.xml"), "text/xml");
        self.add_manifest(&format!("{dir}/styles.xml"), "text/xml");
        self.add_manifest(&format!("{dir}/meta.xml"), "text/xml");
        let id = self.next_id();
        let (w, h) = (self.page_w * 0.8, self.page_h * 0.62);
        let mut frame = Node::new(
            "draw:frame",
            &[
                ("draw:name", &format!("Voffice chart {id}")),
                ("draw:layer", "layout"),
                ("svg:width", &cm(w)),
                ("svg:height", &cm(h)),
                ("svg:x", &cm((self.page_w - w) / 2.0)),
                ("svg:y", &cm(self.page_h * 0.22)),
            ],
        );
        frame.add(Node::new(
            "draw:object",
            &[("xlink:href", &format!("./{dir}")), ("xlink:type", "simple"), ("xlink:show", "embed"), ("xlink:actuate", "onLoad")],
        ));
        if let Some(page) = self.page_mut(slide) {
            page.add(frame);
        }
        self.bump();
        Some(id)
    }

    pub(super) fn add_media_impl(&mut self, slide: i32, bytes: &[u8], mime: &str, kind: i32, poster: Option<&ImageInput>, name: &str) -> Option<i32> {
        self.page(slide)?;
        if bytes.is_empty() {
            return None;
        }
        let k = kind.clamp(0, 1);
        let mime = mime.trim();
        let mime = if mime.is_empty() { if k == media::AUDIO { "audio/mpeg" } else { "video/mp4" } } else { mime };
        let ext = media::ext_of(mime, name);
        let id = self.next_id();
        let n = self
            .entries
            .iter()
            .filter_map(|(name, _)| {
                let rest = name.strip_prefix("Media/media")?;
                let (num, _) = rest.split_once('.')?;
                num.parse::<i32>().ok()
            })
            .max()
            .unwrap_or(0)
            + 1;
        let path = format!("Media/media{n}.{ext}");
        set_entry(&mut self.entries, &path, bytes.to_vec());
        self.add_manifest(&path, mime);
        let placeholder = ImageInput { bytes: media::placeholder_poster(), ext: "png".into(), w_px: 1, h_px: 1 };
        let poster_img = poster.unwrap_or(&placeholder);
        let poster_path = format!("Pictures/voffice-poster{id}.{}", poster_img.ext);
        set_entry(&mut self.entries, &poster_path, poster_img.bytes.clone());
        self.add_manifest(&poster_path, if poster_img.ext == "png" { "image/png" } else { "image/jpeg" });
        let aspect = match poster {
            Some(p) if p.h_px > 0 => p.w_px as f32 / p.h_px as f32,
            _ if k == media::VIDEO => 16.0 / 9.0,
            _ => 1.0,
        };
        let mut w = self.page_w * if k == media::VIDEO { 0.5 } else { 0.14 };
        let mut h = w / aspect;
        if h > self.page_h * 0.62 {
            h = self.page_h * 0.62;
            w = h * aspect;
        }
        let label = if k == media::AUDIO { "audio" } else { "video" };
        let mut frame = Node::new(
            "draw:frame",
            &[
                ("draw:name", &format!("Voffice {label} {id}")),
                ("draw:layer", "layout"),
                ("svg:width", &cm(w)),
                ("svg:height", &cm(h)),
                ("svg:x", &cm((self.page_w - w) / 2.0)),
                ("svg:y", &cm((self.page_h - h) / 2.0)),
            ],
        );
        frame.add(Node::new(
            "draw:plugin",
            &[
                ("xlink:href", &path),
                ("xlink:type", "simple"),
                ("xlink:show", "embed"),
                ("xlink:actuate", "onLoad"),
                ("draw:mime-type", mime),
            ],
        ));
        frame.add(Node::new(
            "draw:image",
            &[("xlink:href", &poster_path), ("xlink:type", "simple"), ("xlink:show", "embed"), ("xlink:actuate", "onLoad")],
        ));
        if !name.trim().is_empty() {
            frame.add(text_el("svg:desc", &[], name));
        }
        if let Some(page) = self.page_mut(slide) {
            page.add(frame);
        }
        self.bump();
        Some(id)
    }

    pub(super) fn media_of_impl(&mut self, slide: i32, id: i32) -> Option<SMedia> {
        let (_, n) = self.node_at_id(slide, id)?;
        let n = n.clone();
        self.media_of_node(&n)
    }

    pub(super) fn chart_of_impl(&mut self, slide: i32, id: i32) -> Option<SChart> {
        let (_, n) = self.node_at_id(slide, id)?;
        let dir = self.chart_dir_of(n)?;
        Reader::new(&self.entries, &self.root).chart(&dir, (1.0, 1.0)).map(|c| c.0)
    }

    pub(super) fn update_chart_impl(&mut self, slide: i32, id: i32, categories: &[String], series: &[(String, Vec<f64>)], title: &str) -> bool {
        let Some((_, n)) = self.node_at_id(slide, id) else { return false };
        let Some(dir) = self.chart_dir_of(n) else { return false };
        let cats: Vec<String> = categories.iter().map(|c| c.trim().to_string()).take(200).collect();
        let sers: Vec<(String, Vec<f64>)> = series
            .iter()
            .take(20)
            .map(|(name, values)| {
                let name = name.trim();
                (if name.is_empty() { "Series".to_string() } else { name.to_string() }, values.clone())
            })
            .collect();
        if cats.is_empty() || sers.is_empty() || sers.iter().all(|(_, v)| v.is_empty()) {
            return false;
        }
        let Some(bytes) = entry(&self.entries, &format!("{dir}/content.xml")).map(|b| b.to_vec()) else { return false };
        let Ok(mut doc) = parse_xml(&bytes) else { return false };
        let Some(chart_path) = find_path(&doc, "chart:chart") else { return false };
        let kind = self.chart_of(slide, id).map(|c| c.kind).unwrap_or(0);
        let _ = kind;
        // The internal table is replaced whole; the chart's own styles and axes stay.
        if let Some(chart) = node_at_mut(&mut doc, &chart_path) {
            let new_table = parse_fragment(&chart_table_xml(&cats, &sers));
            match chart.children.iter().position(|c| c.name == "table:table") {
                Some(at) => chart.children[at] = new_table,
                None => chart.add(new_table),
            }
            if let Some(plot) = chart.child_mut("chart:plot-area") {
                let fresh: Vec<Node> = parse_fragment(&format!("<chart:plot-area>{}</chart:plot-area>", chart_series_xml(&cats, &sers)))
                    .kids("chart:series")
                    .cloned()
                    .collect();
                let at = plot.children.iter().position(|c| c.name == "chart:series").unwrap_or(0);
                remove_children(plot, false, |c| c.name == "chart:series");
                insert_children(plot, at, fresh);
                for c in plot.all("chart:categories") {
                    let _ = c;
                }
                fn fix_cats(n: &mut Node, range: &str) {
                    if n.name == "chart:categories" {
                        n.set_attr("chart:cell-range-address", Some(range));
                    }
                    for c in &mut n.children {
                        fix_cats(c, range);
                    }
                }
                fix_cats(plot, &format!("local-table.$A$2:local-table.$A${}", cats.len() + 1));
            }
            remove_children(chart, false, |c| c.name == "chart:title");
            let t = title.trim();
            if !t.is_empty() {
                chart.insert(0, parse_fragment(&format!("<chart:title><text:p>{}</text:p></chart:title>", esc(t))));
            }
        }
        if let Some(styles_path) = find_path(&doc, "office:automatic-styles") {
            if let Some(styles) = node_at_mut(&mut doc, &styles_path) {
                for i in 0..sers.len() {
                    if !styles.children.iter().any(|c| c.attr("style:name") == Some(&format!("chSer{i}"))) {
                        styles.add(parse_fragment(&format!(
                            "<style:style style:name=\"chSer{i}\" style:family=\"chart\"><style:graphic-properties draw:fill=\"solid\" \
                             draw:fill-color=\"#{}\" draw:stroke=\"solid\" svg:stroke-color=\"#{}\"/></style:style>",
                            CHART_PALETTE[i % CHART_PALETTE.len()],
                            CHART_PALETTE[i % CHART_PALETTE.len()]
                        )));
                    }
                }
            }
        }
        let xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}", mixed_xml(&doc));
        set_entry(&mut self.entries, &format!("{dir}/content.xml"), xml.into_bytes());
        self.bump();
        true
    }

    pub(super) fn merge_table_cells_impl(&mut self, slide: i32, id: i32, r1: i32, c1: i32, r2: i32, c2: i32) -> bool {
        let Some((frame_idx, t)) = self.table_of(slide, id) else { return false };
        if t.children.iter().any(|c| c.name == "table:table-header-rows" || c.name == "table:table-rows") {
            return false;
        }
        let grid = table_grid(&t);
        let (ra, rb) = (r1.min(r2), r1.max(r2));
        let (ca, cb) = (c1.min(c2), c1.max(c2));
        if ra < 0 || ca < 0 || rb as usize >= grid.len() || (ra == rb && ca == cb) || grid.iter().any(|row| cb as usize >= row.len()) {
            return false;
        }
        for r in ra..=rb {
            for c in ca..=cb {
                let cell = &grid[r as usize][c as usize];
                if cell.name == "table:covered-table-cell" {
                    return false;
                }
                let spanned = cell.attr("table:number-columns-spanned").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1) > 1
                    || cell.attr("table:number-rows-spanned").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1) > 1;
                if spanned && !(r == ra && c == ca) {
                    return false;
                }
            }
        }
        let mut table = t;
        let row_idx: Vec<usize> = table.children.iter().enumerate().filter(|(_, n)| n.name == "table:table-row").map(|(i, _)| i).collect();
        let cell_pos = |table: &Node, r: i32, c: i32| -> Option<usize> {
            table.children[row_idx[r as usize]]
                .children
                .iter()
                .enumerate()
                .filter(|(_, n)| n.name == "table:table-cell" || n.name == "table:covered-table-cell")
                .map(|(i, _)| i)
                .nth(c as usize)
        };
        let mut extra: Vec<String> = Vec::new();
        for r in ra..=rb {
            for c in ca..=cb {
                if r == ra && c == ca {
                    continue;
                }
                let Some(at) = cell_pos(&table, r, c) else { continue };
                let cell = &mut table.children[row_idx[r as usize]].children[at];
                let text = cell_text(cell);
                if !text.trim().is_empty() {
                    extra.push(text);
                }
                set_cell_text(cell, "");
                cell.name = "table:covered-table-cell".into();
            }
        }
        if let Some(at) = cell_pos(&table, ra, ca) {
            let anchor = &mut table.children[row_idx[ra as usize]].children[at];
            anchor.set_attr(
                "table:number-columns-spanned",
                if cb > ca { Some((cb - ca + 1).to_string()) } else { None }.as_deref(),
            );
            anchor.set_attr(
                "table:number-rows-spanned",
                if rb > ra { Some((rb - ra + 1).to_string()) } else { None }.as_deref(),
            );
            if !extra.is_empty() {
                let mut parts = vec![cell_text(anchor)];
                parts.extend(extra);
                let joined = parts.iter().filter(|p| !p.trim().is_empty()).cloned().collect::<Vec<_>>().join("\n");
                set_cell_text(anchor, &joined);
            }
        }
        self.replace_table(slide, frame_idx, table);
        self.bump();
        true
    }

    pub(super) fn split_table_cell_impl(&mut self, slide: i32, id: i32, row: i32, col: i32) -> bool {
        let Some((frame_idx, t)) = self.table_of(slide, id) else { return false };
        let grid = table_grid(&t);
        for r in 0..grid.len() {
            for c in 0..grid[r].len() {
                let cell = &grid[r][c];
                let gs = cell.attr("table:number-columns-spanned").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1);
                let rs = cell.attr("table:number-rows-spanned").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1);
                if (gs > 1 || rs > 1) && row >= r as i32 && row < r as i32 + rs && col >= c as i32 && col < c as i32 + gs {
                    let mut table = t.clone();
                    let row_idx: Vec<usize> =
                        table.children.iter().enumerate().filter(|(_, n)| n.name == "table:table-row").map(|(i, _)| i).collect();
                    let cell_pos = |table: &Node, rr: usize, cc: usize| -> Option<usize> {
                        table.children[row_idx[rr]]
                            .children
                            .iter()
                            .enumerate()
                            .filter(|(_, n)| n.name == "table:table-cell" || n.name == "table:covered-table-cell")
                            .map(|(i, _)| i)
                            .nth(cc)
                    };
                    if let Some(at) = cell_pos(&table, r, c) {
                        let cell = &mut table.children[row_idx[r]].children[at];
                        cell.set_attr("table:number-columns-spanned", None);
                        cell.set_attr("table:number-rows-spanned", None);
                    }
                    for rr in r..(r + rs as usize).min(grid.len()) {
                        for cc in c..(c + gs as usize).min(grid[rr].len()) {
                            if grid[rr][cc].name == "table:covered-table-cell" {
                                if let Some(at) = cell_pos(&table, rr, cc) {
                                    table.children[row_idx[rr]].children[at].name = "table:table-cell".into();
                                }
                            }
                        }
                    }
                    self.replace_table(slide, frame_idx, table);
                    self.bump();
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn table_style_of_impl(&mut self, slide: i32, id: i32) -> Option<String> {
        let (_, t) = self.table_of(slide, id)?;
        let name = t.attr("table:style-name")?.to_string();
        let bare = name.strip_prefix("VofTableStyle-").unwrap_or(&name);
        if ["blue", "orange", "green", "grey", "none"].contains(&bare) {
            Some(bare.to_string())
        } else {
            Some(name)
        }
    }

    pub(super) fn set_table_style_impl(&mut self, slide: i32, id: i32, style_name: &str) -> bool {
        let Some((frame_idx, t)) = self.table_of(slide, id) else { return false };
        let colors: [&str; 3] = match style_name.to_lowercase().as_str() {
            "blue" => ["4f7cac", "e3eaf3", "f2f5f9"],
            "orange" => ["ed7d31", "fbe5d6", "fdf2e9"],
            "green" => ["70ad47", "e2efda", "f2f7ed"],
            "grey" => ["595959", "d9d9d9", "f2f2f2"],
            "none" => ["ffffff", "ffffff", "ffffff"],
            _ => return false,
        };
        let head = self.cell_style(colors[0]);
        let band1 = self.cell_style(colors[1]);
        let band2 = self.cell_style(colors[2]);
        let mut table = t;
        let row_idx: Vec<usize> = table.children.iter().enumerate().filter(|(_, n)| n.name == "table:table-row").map(|(i, _)| i).collect();
        for (r, &ri) in row_idx.iter().enumerate() {
            let st = if r == 0 { &head } else if r % 2 == 1 { &band1 } else { &band2 };
            let row = &mut table.children[ri];
            row.set_attr("table:default-cell-style-name", Some(st));
            for cell in row.children.iter_mut().filter(|c| c.name == "table:table-cell" || c.name == "table:covered-table-cell") {
                cell.set_attr("table:style-name", Some(st));
            }
        }
        if style_name == "none" {
            table.set_attr("table:style-name", None);
        } else {
            let marker = format!("VofTableStyle-{}", style_name.to_lowercase());
            let present = self
                .styles_path()
                .and_then(|p| node_at(&self.root, &p))
                .map(|s| s.children.iter().any(|c| c.attr("style:name") == Some(marker.as_str())))
                .unwrap_or(false);
            if !present {
                self.add_style(&format!("<style:style style:name=\"{marker}\" style:family=\"table\"/>"));
            }
            table.set_attr("table:style-name", Some(&marker));
        }
        self.replace_table(slide, frame_idx, table);
        self.bump();
        true
    }
}
