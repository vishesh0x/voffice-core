//! In-place edits of tables, charts and media.

use super::*;


impl PptxDoc {
    pub(super) fn add_table_impl(&mut self, slide: i32, rows: i32, cols: i32) -> Option<i32> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        let r = rows.clamp(1, 30);
        let c = cols.clamp(1, 12);
        let id = self.next_id(slide);
        let cx = (self.w_e * 0.8) as i64;
        let rh = ((self.h_e * 0.08) as i64).max(370840);
        let cw = cx / c as i64;
        let head = "4F7CAC";
        let ln = |tag: &str| format!("<a:{tag} w=\"12700\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:{tag}>");
        let cell = |row: i32| {
            format!(
                "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"en-US\" sz=\"1600\"{}>{}</a:endParaRPr></a:p></a:txBody>\
                 <a:tcPr>{}{}{}{}<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:tcPr></a:tc>",
                if row == 0 { " b=\"1\"" } else { "" },
                if row == 0 {
                    "<a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill>"
                } else {
                    "<a:solidFill><a:srgbClr val=\"1F1F1F\"/></a:solidFill>"
                },
                ln("lnL"),
                ln("lnR"),
                ln("lnT"),
                ln("lnB"),
                if row == 0 { head } else if row % 2 == 1 { "E3EAF3" } else { "F2F5F9" }
            )
        };
        let xml_text = format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Voffice table {id}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>\
             <p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{cx}\" cy=\"{}\"/></p:xfrm>\
             <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"1\" bandRow=\"1\"/><a:tblGrid>{}</a:tblGrid>{}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
            ((self.w_e - cx as f32) / 2.0) as i64,
            (self.h_e * 0.28) as i64,
            rh * r as i64,
            (0..c).map(|_| format!("<a:gridCol w=\"{cw}\"/>")).collect::<String>(),
            (0..r)
                .map(|row| format!("<a:tr h=\"{rh}\">{}</a:tr>", (0..c).map(|_| cell(row)).collect::<String>()))
                .collect::<String>()
        );
        if self.add_xml(slide, &xml_text) {
            Some(id)
        } else {
            None
        }
    }

    pub(super) fn table_cells_impl(&mut self, slide: i32, id: i32) -> Option<Vec<Vec<String>>> {
        let slide = slide as usize;
        let t = self.tbl_of(slide, id)?;
        Some(
            t.kids("a:tr")
                .map(|tr| {
                    tr.kids("a:tc")
                        .map(|tc| {
                            tc.child("a:txBody").map_or(String::new(), |body| {
                                body.kids("a:p")
                                    .map(|p| p.all("a:t").iter().map(|t| t.text.as_str()).collect::<String>())
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            })
                        })
                        .collect()
                })
                .collect(),
        )
    }

    /// See `DeckEditor::open_cell`.
    pub(super) fn open_cell_impl(&mut self, slide: usize, id: i32, row: usize, col: usize) -> bool {
        let Some(tc) = self.node_of_mut(slide, id).filter(|n| n.name == "p:graphicFrame").and_then(|n| first_all_mut(n, "a:tbl")).and_then(|t| cell_mut(t, row, col)) else { return false };
        if ["hMerge", "vMerge"].iter().any(|a| matches!(tc.attr(a), Some("1" | "true"))) {
            return false;
        }
        if tc.child("a:txBody").is_some_and(|b| b.child("a:p").is_some()) {
            return true;
        }
        match tc.child_mut("a:txBody") {
            Some(b) => b.add(parse_frag("<a:p/>")),
            None => tc.insert(0, parse_frag("<a:txBody><a:bodyPr/><a:lstStyle/><a:p/></a:txBody>")),
        }
        self.touch(Some(slide));
        true
    }

    /// See `DeckEditor::fit_rows`.
    pub(super) fn fit_rows_impl(&mut self, slide: usize, id: i32, heights: &[f32]) -> bool {
        let Some(n) = self.node_of_mut(slide, id).filter(|n| n.name == "p:graphicFrame") else { return false };
        let Some(t) = first_all_mut(n, "a:tbl") else { return false };
        let (mut more, mut sum) = (false, 0.0);
        for (i, tr) in t.children.iter_mut().filter(|c| c.name == "a:tr").enumerate() {
            let mut h = attr_f(tr, "h").unwrap_or(0.0);
            if let Some(new) = heights.get(i).map(|v| v * EMU).filter(|v| v.is_finite() && *v > h + 1000.0) {
                h = new.min(10_000.0 * EMU);
                tr.set_attr("h", Some(&(h as i64).to_string()));
                more = true;
            }
            sum += h;
        }
        if more {
            if let Some(ext) = n.child_mut("p:xfrm").and_then(|x| x.child_mut("a:ext")) {
                ext.set_attr("cy", Some(&(sum as i64).to_string()));
            }
            self.touch(Some(slide));
        }
        more
    }

    pub(super) fn set_table_impl(&mut self, slide: i32, id: i32, cells: &[Vec<String>]) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() || cells.is_empty() || cells.iter().all(|r| r.is_empty()) {
            return false;
        }
        let Some(t) = self.tbl_of(slide, id).cloned() else { return false };
        let rows: Vec<Node> = t.kids("a:tr").cloned().collect();
        if rows.is_empty() {
            return false;
        }
        let merged = merged_in(&t);
        let r = if merged { rows.len() } else { cells.len() };
        let c = if merged {
            rows.iter().map(|row| row.kids("a:tc").count()).max().unwrap_or(0)
        } else {
            cells.iter().map(|row| row.len()).max().unwrap_or(0).max(1)
        };
        if t.child("a:tblGrid").is_none() {
            return false;
        }
        let mut new_tbl = t.clone();
        if !merged {
            // columns: drop the extra, copy the last; the table keeps its width
            let Some(grid) = new_tbl.child_mut("a:tblGrid") else { return false };
            let cols: Vec<Node> = grid.kids("a:gridCol").cloned().collect();
            let total: i64 = cols.iter().filter_map(|col| col.attr("w").and_then(|v| v.parse::<i64>().ok())).sum();
            let total = if total > 0 { total } else { (self.w_e * 0.8) as i64 };
            if cols.len() != c {
                grid.retain_children(|ch| ch.name != "a:gridCol");
                for i in 0..c {
                    let mut col = cols.get(i).or_else(|| cols.last()).cloned().unwrap_or_else(|| Node::new("a:gridCol", &[]));
                    col.set_attr("w", Some(&(total / c as i64).to_string()));
                    grid.add(col);
                }
            }
            let keep: Vec<Node> = new_tbl.children.iter().filter(|ch| ch.name != "a:tr").cloned().collect();
            let mut new_rows: Vec<Node> = Vec::new();
            for ri in 0..r {
                // A table with no rows has nothing to copy a new row from.
                let Some(src) = rows.get(ri).or(rows.last()).cloned() else { return false };
                let tcs: Vec<Node> = src.kids("a:tc").cloned().collect();
                let mut out = src.clone();
                out.children.clear();
                out.order.clear();
                for ch in src.children.iter().filter(|ch| ch.name != "a:tc") {
                    out.add(ch.clone());
                }
                for ci in 0..c {
                    out.add(tcs.get(ci).or_else(|| tcs.last()).cloned().unwrap_or_else(|| Node::new("a:tc", &[])));
                }
                new_rows.push(out);
            }
            new_tbl.children.clear();
            new_tbl.order.clear();
            for ch in keep {
                new_tbl.add(ch);
            }
            let frame_h: i64 = new_rows.iter().filter_map(|row| row.attr("h").and_then(|v| v.parse::<i64>().ok())).sum();
            for row in new_rows {
                new_tbl.add(row);
            }
            // the frame's height follows the rows
            if frame_h > 0 {
                if let Some(n) = self.node_of_mut(slide, id) {
                    if let Some(ext) = n.child_mut("p:xfrm").and_then(|x| x.child_mut("a:ext")) {
                        ext.set_attr("cy", Some(&frame_h.to_string()));
                    }
                }
            }
        }
        for (ri, tr) in new_tbl.children.iter_mut().filter(|ch| ch.name == "a:tr").enumerate() {
            for (ci, tc) in tr.children.iter_mut().filter(|ch| ch.name == "a:tc").enumerate() {
                let text = cells.get(ri).and_then(|row| row.get(ci)).map_or("", |s| s.as_str());
                set_cell_text(tc, text);
            }
        }
        // Put the rebuilt table back into the frame.
        let Some(n) = self.node_of_mut(slide, id) else { return false };
        fn replace_tbl(n: &mut Node, new_tbl: &Node) -> bool {
            for c in &mut n.children {
                if c.name == "a:tbl" {
                    *c = new_tbl.clone();
                    return true;
                }
                if replace_tbl(c, new_tbl) {
                    return true;
                }
            }
            false
        }
        if !replace_tbl(n, &new_tbl) {
            return false;
        }
        self.touch(Some(slide));
        true
    }

    pub(super) fn table_has_merged_cells_impl(&mut self, slide: i32, id: i32) -> bool {
        let slide = slide as usize;
        self.tbl_of(slide, id).is_some_and(merged_in)
    }

    pub(super) fn add_chart_impl(
        &mut self,
        slide: i32,
        kind: i32,
        categories: &[String],
        series: &[(String, Vec<f64>)],
        title: &str,
    ) -> Option<i32> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        let cats: Vec<String> = categories.iter().map(|c| c.trim().to_string()).take(200).collect();
        let sers: Vec<(String, Vec<f64>)> = series
            .iter()
            .take(20)
            .map(|(name, values)| {
                let name = name.trim();
                (if name.is_empty() { "Series".to_string() } else { name.to_string() }, values.clone())
            })
            .collect();
        if cats.is_empty() || sers.is_empty() || sers.iter().all(|s| s.1.is_empty()) {
            return None;
        }
        let k = kind.clamp(0, 3);
        // The embedded workbook behind "Edit Data" (Sheet1, as the c:f references name it).
        let book = embedded_workbook(&cats, &sers);
        let n = max_numbered(&self.entries, "ppt/charts/chart", ".xml") + 1;
        let part = format!("ppt/charts/chart{n}.xml");
        set_entry(&mut self.entries, &part, chart_xml(k, &cats, &sers, title.trim(), book.is_some()).into_bytes());
        ct_add(&mut self.entries, &part, "application/vnd.openxmlformats-officedocument.drawingml.chart+xml");
        if let Some(book) = book {
            let e = max_numbered(&self.entries, "ppt/embeddings/Microsoft_Excel_Sheet", ".xlsx") + 1;
            set_entry(&mut self.entries, &format!("ppt/embeddings/Microsoft_Excel_Sheet{e}.xlsx"), book);
            ct_add_default(&mut self.entries, "xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
            let rels = format!(
                "<Relationships xmlns=\"{REL_NS}\"><Relationship Id=\"rId1\" Type=\"{REL_TYPE}/package\" Target=\"../embeddings/Microsoft_Excel_Sheet{e}.xlsx\"/></Relationships>"
            );
            set_entry(&mut self.entries, &format!("ppt/charts/_rels/chart{n}.xml.rels"), head(&parse_frag(&rels)).into_bytes());
        }
        let rid = self.add_slide_rel(slide, "chart", &format!("../charts/chart{n}.xml"), &format!("rIdVofChart{n}"), false);
        let id = self.next_id(slide);
        let cx = (self.w_e * 0.8) as i64;
        let cy = (self.h_e * 0.62) as i64;
        let xml_text = format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"Voffice chart {id}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>\
             <p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></p:xfrm>\
             <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"{rid}\"/></a:graphicData></a:graphic></p:graphicFrame>",
            ((self.w_e - cx as f32) / 2.0) as i64,
            (self.h_e * 0.22) as i64
        );
        if self.add_xml(slide, &xml_text) {
            Some(id)
        } else {
            None
        }
    }

    pub(super) fn add_media_impl(
        &mut self,
        slide: i32,
        bytes: &[u8],
        mime: &str,
        kind: i32,
        poster: Option<&ImageInput>,
        name: &str,
    ) -> Option<i32> {
        let slide = slide as usize;
        let s_key = self.slides.get(slide)?.key.clone();
        if bytes.is_empty() {
            return None;
        }
        let k = kind.clamp(0, 1);
        let ty = if mime.trim().is_empty() {
            if k == media::AUDIO { "audio/mpeg" } else { "video/mp4" }.to_string()
        } else {
            mime.trim().to_string()
        };
        let ext = media::ext_of(&ty, name);
        let n = max_media_number(&self.entries) + 1;
        let part = format!("ppt/media/media{n}.{ext}");
        set_entry(&mut self.entries, &part, bytes.to_vec());
        ct_add_default(&mut self.entries, &ext, &ty);
        let poster_img = poster.cloned().unwrap_or(ImageInput { bytes: media::placeholder_poster(), ext: "png".into(), w_px: 1, h_px: 1 });
        let poster_rid = self.add_image_rel(slide, &poster_img, "rIdVofPoster");
        let file_rid = self.add_slide_rel(
            slide,
            if k == media::AUDIO { "audio" } else { "video" },
            &format!("../media/media{n}.{ext}"),
            &format!("rIdVofMedia{n}"),
            false,
        );
        // PowerPoint also names the part through a p14:media extension with a Microsoft media relationship.
        let rel_key = rel_key_of(&s_key);
        let mut rels = entry(&self.entries, &rel_key)
            .and_then(|b| xml::parse(b).ok())
            .unwrap_or_else(|| Node::new("Relationships", &[("xmlns", REL_NS)]));
        let mut media_rid = format!("rIdVofMediaExt{n}");
        let mut kk = 1;
        while rels.children.iter().any(|c| c.attr("Id") == Some(media_rid.as_str())) {
            media_rid = format!("rIdVofMediaExt{n}_{kk}");
            kk += 1;
        }
        rels.add(Node::new(
            "Relationship",
            &[
                ("Id", &media_rid),
                ("Type", "http://schemas.microsoft.com/office/2007/relationships/media"),
                ("Target", &format!("../media/media{n}.{ext}")),
            ],
        ));
        set_entry(&mut self.entries, &rel_key, head(&rels).into_bytes());
        self.rels_dirty = true;
        {
            let root = &mut self.slides[slide].root;
            if root.attr("xmlns:p14").is_none() {
                root.set_attr("xmlns:p14", Some("http://schemas.microsoft.com/office/powerpoint/2010/main"));
                root.set_attr("xmlns:mc", Some("http://schemas.openxmlformats.org/markup-compatibility/2006"));
                root.set_attr("mc:Ignorable", Some("p14"));
            }
        }
        let id = self.next_id(slide);
        let aspect = if let Some(p) = poster.filter(|p| p.h_px > 0) {
            p.w_px as f32 / p.h_px as f32
        } else if k == media::VIDEO {
            16.0 / 9.0
        } else {
            1.0
        };
        let mut cx = self.w_e * if k == media::VIDEO { 0.5 } else { 0.14 };
        let mut cy = cx / aspect;
        if cy > self.h_e * 0.62 {
            cy = self.h_e * 0.62;
            cx = cy * aspect;
        }
        let file_tag = if k == media::AUDIO { "a:audioFile" } else { "a:videoFile" };
        let label = if k == media::AUDIO { "audio" } else { "video" };
        let xml_text = format!(
            "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Voffice {label} {id}\"{}/>\
             <p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr>\
             <p:nvPr><{file_tag} r:link=\"{file_rid}\"/><p:extLst><p:ext uri=\"{{DAA4B4D4-6D71-4841-9C94-3DE7FCFB9230}}\">\
             <p14:media xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\" r:embed=\"{media_rid}\"/></p:ext></p:extLst></p:nvPr></p:nvPicPr>\
             <p:blipFill><a:blip r:embed=\"{poster_rid}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
             <p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
            if name.trim().is_empty() { String::new() } else { format!(" descr=\"{}\"", esc(name)) },
            xfrm_xml(((self.w_e - cx) / 2.0) as i64, ((self.h_e - cy) / 2.0) as i64, cx as i64, cy as i64)
        );
        if !self.add_xml(slide, &xml_text) {
            return None;
        }
        self.add_media_timing(slide, id, k);
        self.touch(Some(slide));
        Some(id)
    }

    pub(super) fn media_of_impl(&mut self, slide: i32, id: i32) -> Option<SMedia> {
        let slide = slide as usize;
        let s = self.slides.get(slide)?;
        let n = self.node_of(slide, id)?.clone();
        let poster = poster_of(&self.entries, &s.key, &n);
        media_of_entries(&self.entries, &s.key, &n, poster)
    }

    pub(super) fn chart_of_impl(&mut self, slide: i32, id: i32) -> Option<SChart> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        let n = self.node_of(slide, id)?.clone();
        let part = self.chart_part_of(slide, &n)?;
        chart_of_node(&xml::parse(entry(&self.entries, &part)?).ok()?)
    }

    pub(super) fn update_chart_impl(
        &mut self,
        slide: i32,
        id: i32,
        categories: &[String],
        series: &[(String, Vec<f64>)],
        title: &str,
    ) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let Some(n) = self.node_of(slide, id).cloned() else { return false };
        let Some(part) = self.chart_part_of(slide, &n) else { return false };
        let Some(mut root) = entry(&self.entries, &part).and_then(|b| xml::parse(b).ok()) else { return false };
        let cats: Vec<String> = categories.iter().map(|c| c.trim().to_string()).take(200).collect();
        let sers: Vec<(String, Vec<f64>)> = series
            .iter()
            .take(20)
            .map(|(name, values)| {
                let name = name.trim();
                (if name.is_empty() { "Series".to_string() } else { name.to_string() }, values.clone())
            })
            .collect();
        if cats.is_empty() || sers.is_empty() || sers.iter().all(|s| s.1.is_empty()) {
            return false;
        }
        let chart_types = [
            "c:barChart", "c:bar3DChart", "c:lineChart", "c:line3DChart", "c:areaChart", "c:pieChart",
            "c:pie3DChart", "c:doughnutChart", "c:scatterChart", "c:radarChart",
        ];
        let Some(chart_el) = root.child_mut("c:chart") else { return false };
        let Some(plot) = chart_el.child_mut("c:plotArea") else { return false };
        if !plot.children.iter().any(|c| chart_types.contains(&c.name.as_str())) {
            return false;
        }
        let last = cats.len() + 1;
        // Existing series in order, as (host index, series index) into the plot's children.
        let mut existing: Vec<(usize, usize)> = Vec::new();
        for (hi, host) in plot.children.iter().enumerate() {
            if chart_types.contains(&host.name.as_str()) {
                for (si, ser) in host.children.iter().enumerate() {
                    if ser.name == "c:ser" {
                        existing.push((hi, si));
                    }
                }
            }
        }
        let template = existing.first().map(|(hi, si)| plot.children[*hi].children[*si].clone());
        for (i, (name, values)) in sers.iter().enumerate() {
            let (hi, si) = match existing.get(i) {
                Some(&(hi, si)) => (hi, si),
                None => {
                    let extra = template
                        .clone()
                        .unwrap_or_else(|| parse_frag(&format!("<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/></c:ser>")));
                    let Some(host_idx) = plot.children.iter().position(|c| chart_types.contains(&c.name.as_str())) else { return false };
                    let host = &mut plot.children[host_idx];
                    let at = host
                        .children
                        .iter()
                        .position(|c| ["c:dLbls", "c:gapWidth", "c:overlap", "c:axId", "c:extLst"].contains(&c.name.as_str()))
                        .unwrap_or(host.children.len());
                    host.insert(at, extra);
                    (host_idx, at)
                }
            };
            let ser = &mut plot.children[hi].children[si];
            set_ser(ser, i, name, values, &cats, last);
        }
        // Drop series beyond the new count (from the back so indices stay valid).
        for (hi, si) in existing.iter().skip(sers.len()).rev() {
            plot.children[*hi].children.remove(*si);
        }
        // Title: set, make or remove, with autoTitleDeleted saying which.
        let t = title.trim().to_string();
        let Some(chart_el) = root.child_mut("c:chart") else { return false };
        chart_el.retain_children(|c| c.name != "c:title");
        if !t.is_empty() {
            chart_el.insert(
                0,
                parse_frag(&format!(
                    "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1800\" b=\"1\"/></a:pPr>\
                     <a:r><a:rPr lang=\"en-US\" sz=\"1800\" b=\"1\"/><a:t>{}</a:t></a:r><a:endParaRPr lang=\"en-US\"/></a:p></c:rich></c:tx>\
                     <c:overlay val=\"0\"/></c:title>",
                    esc(&t)
                )),
            );
        }
        if let Some(auto) = chart_el.child_mut("c:autoTitleDeleted") {
            auto.attrs = vec![("val".into(), if t.is_empty() { "1".into() } else { "0".into() })];
        } else {
            chart_el.insert(
                if t.is_empty() { 0 } else { 1 },
                Node::new("c:autoTitleDeleted", &[("val", if t.is_empty() { "1" } else { "0" })]),
            );
        }
        // The embedded workbook is rewritten with the same table (or added when the chart had none).
        if let Some(book) = embedded_workbook(&cats, &sers) {
            let chart_rel_key = rel_key_of(&part);
            let mut chart_rels = entry(&self.entries, &chart_rel_key)
                .and_then(|b| xml::parse(b).ok())
                .unwrap_or_else(|| Node::new("Relationships", &[("xmlns", REL_NS)]));
            let old_target = root
                .child("c:externalData")
                .and_then(|e| e.attr("r:id"))
                .and_then(|rid| chart_rels.kids("Relationship").find(|r| r.attr("Id") == Some(rid)))
                .and_then(|r| r.attr("Target"))
                .map(|t| t.to_string());
            if let Some(old_target) = old_target {
                set_entry(&mut self.entries, &resolve(&part, &old_target), book);
            } else {
                let e = max_numbered(&self.entries, "ppt/embeddings/Microsoft_Excel_Sheet", ".xlsx") + 1;
                set_entry(&mut self.entries, &format!("ppt/embeddings/Microsoft_Excel_Sheet{e}.xlsx"), book);
                ct_add_default(&mut self.entries, "xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
                let mut rid = "rId1".to_string();
                let mut kk = 1;
                while chart_rels.children.iter().any(|c| c.attr("Id") == Some(rid.as_str())) {
                    rid = format!("rId{kk}");
                    kk += 1;
                }
                chart_rels.add(Node::new(
                    "Relationship",
                    &[
                        ("Id", &rid),
                        ("Type", &format!("{REL_TYPE}/package")),
                        ("Target", &format!("../embeddings/Microsoft_Excel_Sheet{e}.xlsx")),
                    ],
                ));
                set_entry(&mut self.entries, &chart_rel_key, head(&chart_rels).into_bytes());
                if let Some(ext) = root.child_mut("c:externalData") {
                    ext.set_attr("r:id", Some(&rid));
                } else {
                    let mut node = Node::new("c:externalData", &[("r:id", &rid)]);
                    node.add(Node::new("c:autoUpdate", &[("val", "0")]));
                    let at = root
                        .children
                        .iter()
                        .position(|c| ["c:printSettings", "c:userShapes", "c:extLst"].contains(&c.name.as_str()))
                        .unwrap_or(root.children.len());
                    root.insert(at, node);
                }
            }
        }
        set_entry(&mut self.entries, &part, head(&root).into_bytes());
        self.rels_dirty = true;
        self.touch(Some(slide));
        true
    }

    pub(super) fn merge_table_cells_impl(&mut self, slide: i32, id: i32, r1: i32, c1: i32, r2: i32, c2: i32) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let Some(t) = self.tbl_of(slide, id).cloned() else { return false };
        let rows: Vec<Node> = t.kids("a:tr").cloned().collect();
        let (ra, rb, ca, cb) = (r1.min(r2), r1.max(r2), c1.min(c2), c1.max(c2));
        if ra < 0 || ca < 0 || rb as usize >= rows.len() || (ra == rb && ca == cb) {
            return false;
        }
        let grid: Vec<Vec<Node>> = rows.iter().map(|tr| tr.kids("a:tc").cloned().collect()).collect();
        if grid.iter().any(|row| cb as usize >= row.len()) {
            return false;
        }
        for r in ra..=rb {
            for c in ca..=cb {
                let tc = &grid[r as usize][c as usize];
                if tc.attr("hMerge").is_some() || tc.attr("vMerge").is_some() {
                    return false;
                }
                let (gs, rs) = cell_span(tc);
                if (gs > 1 || rs > 1) && !(r == ra && c == ca) {
                    return false;
                }
            }
        }
        let mut new_tbl = t.clone();
        let mut extra: Vec<String> = Vec::new();
        for r in ra..=rb {
            for c in ca..=cb {
                if r == ra && c == ca {
                    continue;
                }
                let tc = &grid[r as usize][c as usize];
                if let Some(text) = tc.child("a:txBody").map(|body| {
                    body.kids("a:p")
                        .map(|p| p.all("a:t").iter().map(|t| t.text.as_str()).collect::<String>())
                        .collect::<Vec<_>>()
                        .join("\n")
                }) {
                    if !text.trim().is_empty() {
                        extra.push(text);
                    }
                }
                if let Some(cell) = tbl_cell_mut(&mut new_tbl, r as usize, c as usize) {
                    set_cell_text(cell, "");
                    if c > ca {
                        cell.set_attr("hMerge", Some("1"));
                    }
                    if r > ra {
                        cell.set_attr("vMerge", Some("1"));
                    }
                }
            }
        }
        if let Some(anchor) = tbl_cell_mut(&mut new_tbl, ra as usize, ca as usize) {
            anchor.set_attr("hMerge", None);
            anchor.set_attr("vMerge", None);
            if cb > ca {
                anchor.set_attr("gridSpan", Some(&(cb - ca + 1).to_string()));
            }
            if rb > ra {
                anchor.set_attr("rowSpan", Some(&(rb - ra + 1).to_string()));
            }
        }
        if !extra.is_empty() {
            let own = grid[ra as usize][ca as usize]
                .child("a:txBody")
                .map_or(String::new(), |body| {
                    body.kids("a:p")
                        .map(|p| p.all("a:t").iter().map(|t| t.text.as_str()).collect::<String>())
                        .collect::<Vec<_>>()
                        .join("\n")
                });
            let text = std::iter::once(own).chain(extra).filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join("\n");
            if let Some(anchor) = tbl_cell_mut(&mut new_tbl, ra as usize, ca as usize) {
                set_cell_text(anchor, &text);
            }
        }
        if !self.replace_tbl(slide, id, &new_tbl) {
            return false;
        }
        self.touch(Some(slide));
        true
    }

    pub(super) fn split_table_cell_impl(&mut self, slide: i32, id: i32, row: i32, col: i32) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let Some(t) = self.tbl_of(slide, id).cloned() else { return false };
        let grid: Vec<Vec<Node>> = t.kids("a:tr").map(|tr| tr.kids("a:tc").cloned().collect()).collect();
        for r in 0..grid.len() {
            for c in 0..grid[r].len() {
                let (gs, rs) = cell_span(&grid[r][c]);
                if (gs > 1 || rs > 1) && row >= r as i32 && row < r as i32 + rs && col >= c as i32 && col < c as i32 + gs {
                    let mut new_tbl = t.clone();
                    if let Some(cell) = tbl_cell_mut(&mut new_tbl, r, c) {
                        cell.set_attr("gridSpan", None);
                        cell.set_attr("rowSpan", None);
                    }
                    for rr in r..(r + rs as usize).min(grid.len()) {
                        for cc in c..(c + gs as usize).min(grid[rr].len()) {
                            if let Some(cell) = tbl_cell_mut(&mut new_tbl, rr, cc) {
                                cell.set_attr("hMerge", None);
                                cell.set_attr("vMerge", None);
                            }
                        }
                    }
                    if !self.replace_tbl(slide, id, &new_tbl) {
                        return false;
                    }
                    self.touch(Some(slide));
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn table_style_of_impl(&mut self, slide: i32, id: i32) -> Option<String> {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return None;
        }
        let t = self.tbl_of(slide, id)?;
        let guid = t.child("a:tblPr")?.child("a:tableStyleId").map(|n| n.text.trim().to_string()).filter(|s| !s.is_empty())?;
        Some(
            TABLE_STYLES
                .iter()
                .find(|(_, def)| def[0].eq_ignore_ascii_case(&guid))
                .map_or(guid, |(name, _)| name.to_string()),
        )
    }

    pub(super) fn set_table_style_impl(&mut self, slide: i32, id: i32, style: &str) -> bool {
        let slide = slide as usize;
        if self.slides.get(slide).is_none() {
            return false;
        }
        let Some(t) = self.tbl_of(slide, id).cloned() else { return false };
        let def = TABLE_STYLES.iter().find(|(name, _)| *name == style.to_lowercase()).map(|(_, d)| *d);
        if def.is_none() && style != "none" && !style.starts_with('{') {
            return false;
        }
        let mut new_tbl = t.clone();
        {
            let pr = new_tbl.child_or_insert(0, "a:tblPr");
            pr.retain_children(|c| c.name != "a:tableStyleId");
            if style == "none" {
                pr.set_attr("firstRow", None);
                pr.set_attr("bandRow", None);
            } else {
                pr.set_attr("firstRow", Some("1"));
                pr.set_attr("bandRow", Some("1"));
                let mut id_node = Node::new("a:tableStyleId", &[]);
                set_node_text(&mut id_node, def.map_or(style, |d| d[0]));
                pr.add(id_node);
            }
        }
        // The style's fills replace any the cells carry themselves.
        walk_mut(&mut new_tbl, &mut |x| {
            if x.name == "a:tcPr" {
                x.retain_children(|c| !FILLS.contains(&c.name.as_str()));
            }
        });
        if !self.replace_tbl(slide, id, &new_tbl) {
            return false;
        }
        if let Some([guid, head_c, band1, band2]) = def {
            let part = |tag: &str, fill: &str, bold: bool| {
                format!(
                    "<a:{tag}><a:tcStyle><a:tcBdr>{}</a:tcBdr><a:fill><a:solidFill><a:srgbClr val=\"{fill}\"/></a:solidFill></a:fill></a:tcStyle>{}</a:{tag}>",
                    ["top", "left", "bottom", "right", "insideH", "insideV"]
                        .iter()
                        .map(|e| format!("<a:{e}><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill></a:ln></a:{e}>"))
                        .collect::<String>(),
                    if bold {
                        "<a:tcTxStyle><a:fontRef idx=\"minor\"><a:schemeClr val=\"lt1\"/></a:fontRef></a:tcTxStyle>"
                    } else {
                        ""
                    }
                )
            };
            let style_xml = format!(
                "<a:tblStyle styleId=\"{guid}\" styleName=\"Voffice {}\">{}{}{}{}</a:tblStyle>",
                style.to_lowercase(),
                part("wholeTbl", band2, false),
                part("band1H", band1, false),
                part("band2H", band2, false),
                part("firstRow", head_c, true)
            );
            let part_name = "ppt/tableStyles.xml";
            let mut lst = entry(&self.entries, part_name)
                .and_then(|b| xml::parse(b).ok())
                .unwrap_or_else(|| {
                    Node::new(
                        "a:tblStyleLst",
                        &[("xmlns:a", "http://schemas.openxmlformats.org/drawingml/2006/main"), ("def", guid)],
                    )
                });
            lst.retain_children(|c| !(c.name == "a:tblStyle" && c.attr("styleId").is_some_and(|s| s.eq_ignore_ascii_case(guid))));
            lst.add(parse_frag(&style_xml));
            set_entry(&mut self.entries, part_name, head(&lst).into_bytes());
            ct_add(&mut self.entries, part_name, "application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml");
            if !self.pres_rels.kids("Relationship").any(|r| r.attr("Type").is_some_and(|t| t.ends_with("/tableStyles"))) {
                let mut rid = "rIdVofTableStyles".to_string();
                let mut kk = 1;
                while self.pres_rels.children.iter().any(|c| c.attr("Id") == Some(rid.as_str())) {
                    rid = format!("rIdVofTableStyles{kk}");
                    kk += 1;
                }
                self.pres_rels.add(Node::new(
                    "Relationship",
                    &[("Id", &rid), ("Type", &format!("{REL_TYPE}/tableStyles")), ("Target", "tableStyles.xml")],
                ));
                self.rels_dirty = true;
            }
        }
        self.touch(Some(slide));
        true
    }
}
