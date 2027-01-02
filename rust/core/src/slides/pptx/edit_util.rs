//! Small helpers of the in-place editor: links, notes, media, transitions, rectangles, table cells and chart parts.

use super::*;

/// The hyperlink of a shape: a:hlinkClick inside its p:cNvPr, resolved through the slide's relationships.
/// A click that jumps to another slide is a link like "#3" (see [`crate::slides::click`]). `key`: the part of the slide, `order`: those
/// of all slides.
pub(super) fn link_of_node(rels: &HashMap<String, (String, Option<String>)>, n: &Node, key: &str, order: &[String]) -> Option<String> {
    let h = first_all(n, "p:cNvPr")?.child("a:hlinkClick")?;
    let rid = h.attr("r:id").unwrap_or("");
    if let Some(l) = click_of(h, || {
        let to = resolve(key, &rels.get(rid)?.0);
        order.iter().position(|k| *k == to)
    }) {
        return l;
    }
    let (target, ty) = rels.get(rid)?;
    if !target.trim().is_empty() && (ty.is_none() || ty.as_deref().is_some_and(|t| t.ends_with("/hyperlink"))) {
        Some(target.clone())
    } else {
        None
    }
}

/// What the action of an a:hlinkClick says: a jump, or a click that goes nowhere here (a program, a macro, a sound). None: it has no
/// action, and its address counts. `slide`: the slide that it names, counted from 0.
pub(super) fn click_of(h: &Node, slide: impl FnOnce() -> Option<usize>) -> Option<Option<String>> {
    use crate::slides::click::Jump;
    let action = h.attr("action").unwrap_or("").trim();
    let Some(a) = action.strip_prefix("ppaction://") else { return None };
    let (name, rest) = a.split_once('?').unwrap_or((a, ""));
    match name {
        "hlinkshowjump" => Some(rest.split('&').find_map(|p| p.strip_prefix("jump=")).and_then(Jump::of_pptx).map(Jump::link)),
        "hlinksldjump" => Some(slide().map(|i| Jump::Slide(i).link())),
        "hlinkfile" | "hlinkpres" => None,
        _ => Some(None),
    }
}

pub(super) fn notes_of_entries(entries: &Entries, key: &str) -> String {
    let Some(rel) = entry(entries, &rel_key_of(key)).and_then(|b| xml::parse(b).ok()) else {
        return String::new();
    };
    let Some(target) = rel
        .kids("Relationship")
        .find(|r| r.attr("Type").is_some_and(|t| t.ends_with("/notesSlide")))
        .and_then(|r| r.attr("Target"))
    else {
        return String::new();
    };
    let path = resolve(key, target);
    let Some(root) = entry(entries, &path).and_then(|b| xml::parse(b).ok()) else {
        return String::new();
    };
    let Some(body) = root.all("p:sp").into_iter().find(|sp| sp.all("p:ph").iter().any(|ph| ph.attr("type") == Some("body"))) else {
        return String::new();
    };
    body.all("a:p")
        .iter()
        .map(|p| p.all("a:t").iter().map(|t| t.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

pub(super) fn poster_of(entries: &Entries, slide_key: &str, n: &Node) -> Option<Picture> {
    let rid = first_all(n, "a:blip")?.attr("r:embed")?;
    let rels = entry(entries, &rel_key_of(slide_key)).and_then(|b| xml::parse(b).ok())?;
    let target = rels.kids("Relationship").find(|r| r.attr("Id") == Some(rid))?.attr("Target")?;
    entry(entries, &resolve(slide_key, target)).and_then(|b| Picture::of(b.to_vec()))
}

/// [`Reader::media_of`] against raw entries (external relationships excluded, as in the reader).
pub(super) fn media_of_entries(entries: &Entries, part: &str, n: &Node, poster: Option<Picture>) -> Option<SMedia> {
    let nv_pr = first_all(n, "p:nvPr")?;
    let mut kind: Option<i32> = None;
    let mut rid: Option<String> = None;
    if let Some(v) = nv_pr.child("a:videoFile") {
        kind = Some(media::VIDEO);
        rid = v.attr("r:link").map(|s| s.to_string());
    }
    if let Some(v) = nv_pr.child("a:audioFile") {
        kind = Some(media::AUDIO);
        rid = v.attr("r:link").map(|s| s.to_string());
    }
    if rid.is_none() {
        let ext = nv_pr.all("p:ext").into_iter().find(|e| e.children.iter().any(|c| c.name.ends_with(":media")));
        rid = ext
            .and_then(|e| e.children.iter().find(|c| c.name.ends_with(":media")))
            .and_then(|m| m.attr("r:embed"))
            .map(|s| s.to_string());
    }
    let rid = rid?;
    let rels = entry(entries, &rel_key_of(part)).and_then(|b| xml::parse(b).ok())?;
    let rel = rels
        .kids("Relationship")
        .find(|r| r.attr("Id") == Some(rid.as_str()) && r.attr("TargetMode") != Some("External"))?;
    let target = resolve(part, rel.attr("Target")?);
    let bytes = entry(entries, &target)?.to_vec();
    let ext = after_last(&target, '.').to_string();
    let k = kind.unwrap_or_else(|| {
        if rel.attr("Type").is_some_and(|t| t.contains("audio")) {
            media::AUDIO
        } else {
            media::kind_of("", &ext)
        }
    });
    Some(SMedia { kind: k, mime: media::mime_of(&ext, k), bytes, poster, name: after_last(&target, '/').to_string() })
}

/// The slide's transition, from its p:transition (alone or in mc:AlternateContent); null when it has none.
pub(super) fn pptx_transition(sld: &Node) -> Option<Transition> {
    let parts: Vec<&Node> = sld.children.iter().filter(|n| is_transition(n)).collect();
    if parts.is_empty() {
        return None;
    }
    let xml_text = format!("<p:sld>{}</p:sld>", parts.iter().map(|p| node_xml(p)).collect::<String>());
    fx::transition_from_pptx(xml_text.as_bytes())
}
pub(super) fn is_transition(n: &Node) -> bool {
    n.name == "p:transition" || (n.name == "mc:AlternateContent" && !n.all("p:transition").is_empty())
}
pub(super) fn is_timing(n: &Node) -> bool {
    n.name == "p:timing" || (n.name == "mc:AlternateContent" && !n.all("p:timing").is_empty())
}
/// The slide's animations, in sequence order.
pub(super) fn pptx_anims(sld: &Node) -> Vec<Anim> {
    let parts: Vec<&Node> = sld.children.iter().filter(|n| is_timing(n)).collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let xml_text = format!("<p:sld>{}</p:sld>", parts.iter().map(|p| node_xml(p)).collect::<String>());
    fx::timing_from_pptx(xml_text.as_bytes())
}

// ------------------------------------------------------------------ editor internals

pub(super) fn first_all_mut<'a>(n: &'a mut Node, name: &str) -> Option<&'a mut Node> {
    for c in &mut n.children {
        if c.name == name {
            return Some(c);
        }
        if let Some(found) = first_all_mut(c, name) {
            return Some(found);
        }
    }
    None
}
pub(super) fn xfrm_of_mut(n: &mut Node) -> Option<&mut Node> {
    if n.name == "p:graphicFrame" {
        n.child_mut("p:xfrm")
    } else if n.name == "p:grpSp" {
        n.child_mut("p:grpSpPr").and_then(|p| p.child_mut("a:xfrm"))
    } else {
        n.child_mut("p:spPr").and_then(|p| p.child_mut("a:xfrm"))
    }
}
/// A shape's frame in EMU (null: it has none of its own).
pub(super) fn rect_of(n: &Node) -> Option<ARect> {
    let xf = xfrm_of(n)?;
    let off = xf.child("a:off")?;
    let ext = xf.child("a:ext")?;
    Some(ARect::new(
        attr_f(off, "x").unwrap_or(0.0),
        attr_f(off, "y").unwrap_or(0.0),
        attr_f(ext, "cx").unwrap_or(0.0),
        attr_f(ext, "cy").unwrap_or(0.0),
    ))
}
pub(super) fn set_rect(xf: &mut Node, r: ARect) {
    let l = |v: f32| (v as i64).to_string();
    if let Some(off) = xf.child_mut("a:off") {
        off.set_attr("x", Some(&l(r.x)));
        off.set_attr("y", Some(&l(r.y)));
    }
    if let Some(ext) = xf.child_mut("a:ext") {
        ext.set_attr("cx", Some(&l(r.w.max(0.0))));
        ext.set_attr("cy", Some(&l(r.h.max(0.0))));
    }
}
pub(super) fn is_number_box(n: &Node) -> bool {
    n.name == "p:sp"
        && first_all(n, "p:cNvPr").and_then(|p| p.attr("name")).is_some_and(|name| name.starts_with("Voffice slide number"))
}
pub(super) fn merged_in(t: &Node) -> bool {
    t.all("a:tc").iter().any(|tc| ["gridSpan", "rowSpan", "hMerge", "vMerge"].iter().any(|a| tc.attr(a).is_some()))
}
pub(super) fn cell_span(tc: &Node) -> (i32, i32) {
    (attr_i(tc, "gridSpan").unwrap_or(1), attr_i(tc, "rowSpan").unwrap_or(1))
}
pub(super) fn tbl_cell_mut(t: &mut Node, r: usize, c: usize) -> Option<&mut Node> {
    t.children
        .iter_mut()
        .filter(|ch| ch.name == "a:tr")
        .nth(r)?
        .children
        .iter_mut()
        .filter(|ch| ch.name == "a:tc")
        .nth(c)
}
/// Writes `text` into a cell, one paragraph per line, keeping the first paragraph's and run's formatting.
pub(super) fn set_cell_text(tc: &mut Node, text: &str) {
    if tc.child("a:txBody").is_none() {
        let mut body = Node::new("a:txBody", &[]);
        body.add(Node::new("a:bodyPr", &[]));
        body.add(Node::new("a:lstStyle", &[]));
        tc.insert(0, body);
    }
    let Some(body) = tc.child_mut("a:txBody") else { return };
    let p0 = body.child("a:p").cloned();
    let p_pr = p0.as_ref().and_then(|p| p.child("a:pPr")).cloned();
    let r_pr = p0
        .as_ref()
        .and_then(|p| first_all(p, "a:rPr").cloned())
        .or_else(|| {
            p0.as_ref().and_then(|p| p.child("a:endParaRPr")).map(|e| {
                let mut r = Node::new("a:rPr", &[]);
                r.attrs = e.attrs.clone();
                for c in &e.children {
                    r.add(c.clone());
                }
                r
            })
        });
    let end = p0.as_ref().and_then(|p| p.child("a:endParaRPr")).cloned();
    body.retain_children(|c| c.name != "a:p");
    for line in text.split('\n') {
        let mut p = Node::new("a:p", &[]);
        if let Some(p_pr) = &p_pr {
            p.add(p_pr.clone());
        }
        if !line.is_empty() {
            let mut r = Node::new("a:r", &[]);
            if let Some(r_pr) = &r_pr {
                r.add(r_pr.clone());
            }
            let mut t = Node::new("a:t", &[]);
            set_node_text(&mut t, line);
            r.add(t);
            p.add(r);
        }
        let end_node = end.clone().or_else(|| {
            r_pr.as_ref().map(|r| {
                let mut e = Node::new("a:endParaRPr", &[]);
                e.attrs = r.attrs.clone();
                for c in &r.children {
                    e.add(c.clone());
                }
                e
            })
        });
        if let Some(e) = end_node {
            p.add(e);
        }
        body.add(p);
    }
}
/// Replaces a shape's fill, in schema order (after the geometry, before the outline).
pub(super) fn set_fill_node(n: &mut Node, color: Option<i32>) {
    if n.name != "p:sp" {
        return;
    }
    if n.child("p:spPr").is_none() {
        let at = n.children.iter().position(|c| c.name.starts_with("p:nv")).map_or(0, |i| i + 1);
        n.insert(at, Node::new("p:spPr", &[]));
    }
    let Some(sp_pr) = n.child_mut("p:spPr") else { return };
    sp_pr.retain_children(|c| !FILLS.contains(&c.name.as_str()));
    let at = sp_pr
        .children
        .iter()
        .rposition(|c| c.name == "a:xfrm" || c.name == "a:prstGeom" || c.name == "a:custGeom")
        .map_or(0, |i| i + 1);
    let fill = match color {
        None => Node::new("a:noFill", &[]),
        Some(c) => {
            let mut f = Node::new("a:solidFill", &[]);
            f.add(Node::new("a:srgbClr", &[("val", &hex(c))]));
            f
        }
    };
    sp_pr.insert(at, fill);
}
pub(super) fn uuid_upper() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut x = t ^ (n.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let (a, b) = (next(), next());
    format!(
        "{:08X}-{:04X}-4{:03X}-{:04X}-{:012X}",
        a as u32,
        (a >> 32) as u16,
        (a >> 48) as u16 & 0x0FFF,
        0x8000 | ((b as u16) & 0x3FFF),
        b >> 16
    )
}

/// The text for a layout box from `texts` (the Kotlin `SlideLayouts.textFor`): callers that only have
/// title/subtitle/body still fill the new layouts sensibly.
pub(super) fn text_for(layout_id: i32, bx: &LayoutBox, texts: &[String]) -> String {
    let which = bx.role as usize;
    if let Some(t) = texts.get(which) {
        return t.clone();
    }
    let body: Vec<&str> = texts.get(2).map_or(Vec::new(), |t| t.lines().filter(|l| !l.trim().is_empty()).collect());
    match which {
        3 => body.iter().skip((body.len() + 1) / 2).copied().collect::<Vec<_>>().join("\n"),
        2 => {
            if layout_id == layout::TWO_CONTENT as i32 || layout_id == layout::COMPARISON as i32 {
                body.iter().take((body.len() + 1) / 2).copied().collect::<Vec<_>>().join("\n")
            } else {
                texts.get(2).cloned().unwrap_or_default()
            }
        }
        4 | 5 => texts.get(1).cloned().unwrap_or_default(),
        6 => "Picture".into(),
        _ => String::new(),
    }
}

/// Our table styles: name to (style id, header, band 1, band 2) colours; the definition is written into
/// the package.
pub(super) const TABLE_STYLES: [(&str, [&str; 4]); 4] = [
    ("blue", ["{A7C4E2F0-1B3D-4E5A-9C6F-2D8B0A41F001}", "4F7CAC", "E3EAF3", "F2F5F9"]),
    ("orange", ["{A7C4E2F0-1B3D-4E5A-9C6F-2D8B0A41F002}", "ED7D31", "FBE5D6", "FDF2E9"]),
    ("green", ["{A7C4E2F0-1B3D-4E5A-9C6F-2D8B0A41F003}", "70AD47", "E2EFDA", "F2F7ED"]),
    ("grey", ["{A7C4E2F0-1B3D-4E5A-9C6F-2D8B0A41F004}", "595959", "D9D9D9", "F2F2F2"]),
];

pub(super) fn str_cache(values: &[String]) -> String {
    format!(
        "<c:strCache><c:ptCount val=\"{}\"/>{}</c:strCache>",
        values.len(),
        values.iter().enumerate().map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(v))).collect::<String>()
    )
}

/// A chart part (ppt/charts/chartN.xml) with the data cached in it (c:strCache / c:numCache), so
/// PowerPoint, LibreOffice and this reader draw it as inserted. When `embedded` the part also points at
/// an embedded workbook holding the same table, which is what "Edit Data" opens.
pub(super) fn chart_xml(kind: i32, categories: &[String], series: &[(String, Vec<f64>)], title: &str, embedded: bool) -> String {
    let palette = ["4F7CAC", "ED7D31", "A5A5A5", "FFC000", "5B9BD5", "70AD47"];
    let fill = |i: usize| {
        format!(
            "<c:spPr><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:ln><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:ln></c:spPr>",
            palette[i % palette.len()],
            palette[i % palette.len()]
        )
    };
    let last = categories.len() + 1;
    let ser = |i: usize, name: &str, values: &[f64]| -> String {
        let col = col_name(i as i32 + 2);
        let vals: Vec<f64> = (0..categories.len()).map(|j| values.get(j).copied().unwrap_or(0.0)).collect();
        let mut sb = format!("<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>");
        sb.push_str(&format!("<c:tx><c:strRef><c:f>Sheet1!${col}$1</c:f>{}</c:strRef></c:tx>", str_cache(&[name.to_string()])));
        match kind {
            2 => {
                sb.push_str(&format!(
                    "<c:spPr><a:ln w=\"28575\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:ln></c:spPr>",
                    palette[i % palette.len()]
                ));
                sb.push_str(&format!(
                    "<c:marker><c:symbol val=\"circle\"/><c:size val=\"7\"/><c:spPr><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:ln><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:ln></c:spPr></c:marker>",
                    palette[i % palette.len()],
                    palette[i % palette.len()]
                ));
            }
            3 => {
                sb.push_str(&fill(i));
                for j in 0..categories.len() {
                    sb.push_str(&format!("<c:dPt><c:idx val=\"{j}\"/><c:invertIfNegative val=\"0\"/>{}</c:dPt>", fill(j)));
                }
                sb.push_str("<c:dLbls><c:showLegendKey val=\"0\"/><c:showVal val=\"0\"/><c:showCatName val=\"0\"/><c:showSerName val=\"0\"/><c:showPercent val=\"1\"/><c:showBubbleSize val=\"0\"/><c:showLeaderLines val=\"1\"/></c:dLbls>");
            }
            _ => sb.push_str(&fill(i)),
        }
        sb.push_str(&format!("<c:cat><c:strRef><c:f>Sheet1!$A$2:$A${last}</c:f>{}</c:strRef></c:cat>", str_cache(categories)));
        sb.push_str(&format!(
            "<c:val><c:numRef><c:f>Sheet1!${col}$2:${col}${last}</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"{}\"/>",
            vals.len()
        ));
        for (j, v) in vals.iter().enumerate() {
            sb.push_str(&format!("<c:pt idx=\"{j}\"><c:v>{}</c:v></c:pt>", num(*v)));
        }
        sb.push_str("</c:numCache></c:numRef></c:val>");
        if kind == 2 {
            sb.push_str("<c:smooth val=\"0\"/>");
        }
        sb.push_str("</c:ser>");
        sb
    };
    let sers: String = series.iter().enumerate().map(|(i, (name, values))| ser(i, name, values)).collect();
    let (cat_ax, val_ax) = (111111111, 222222222);
    let plot = match kind {
        1 => format!("<c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>{sers}<c:gapWidth val=\"150\"/><c:overlap val=\"-27\"/><c:axId val=\"{cat_ax}\"/><c:axId val=\"{val_ax}\"/></c:barChart>"),
        2 => format!("<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{sers}<c:marker val=\"1\"/><c:smooth val=\"0\"/><c:axId val=\"{cat_ax}\"/><c:axId val=\"{val_ax}\"/></c:lineChart>"),
        3 => format!("<c:pieChart><c:varyColors val=\"1\"/>{sers}<c:firstSliceAng val=\"0\"/></c:pieChart>"),
        _ => format!("<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>{sers}<c:gapWidth val=\"150\"/><c:overlap val=\"-27\"/><c:axId val=\"{cat_ax}\"/><c:axId val=\"{val_ax}\"/></c:barChart>"),
    };
    let axes = if kind == 3 {
        String::new()
    } else {
        format!(
            "<c:catAx><c:axId val=\"{cat_ax}\"/><c:scaling><c:orientation val=\"{}\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{}\"/><c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"{val_ax}\"/><c:crosses val=\"autoZero\"/><c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/></c:catAx>\
             <c:valAx><c:axId val=\"{val_ax}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{}\"/><c:majorGridlines/><c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"{cat_ax}\"/><c:crosses val=\"autoZero\"/><c:crossBetween val=\"between\"/></c:valAx>",
            if kind == 1 { "maxMin" } else { "minMax" },
            if kind == 1 { "l" } else { "b" },
            if kind == 1 { "b" } else { "l" }
        )
    };
    let title_xml = if title.trim().is_empty() {
        String::new()
    } else {
        format!(
            "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1800\" b=\"1\"/></a:pPr>\
             <a:r><a:rPr lang=\"en-US\" sz=\"1800\" b=\"1\"/><a:t>{}</a:t></a:r><a:endParaRPr lang=\"en-US\"/></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title>",
            esc(title)
        )
    };
    let legend = if series.len() > 1 || kind == 3 {
        "<c:legend><c:legendPos val=\"b\"/><c:layout/><c:overlay val=\"0\"/></c:legend>"
    } else {
        ""
    };
    format!(
        "{HDR}\n<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
         <c:date1904 val=\"0\"/><c:style val=\"2\"/><c:chart>{title_xml}<c:autoTitleDeleted val=\"{}\"/>\
         <c:plotArea><c:layout/>{plot}{axes}</c:plotArea>{legend}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart>\
         <c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1200\"/></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr>{}</c:chartSpace>",
        if title.trim().is_empty() { 1 } else { 0 },
        if embedded { "<c:externalData r:id=\"rId1\"><c:autoUpdate val=\"0\"/></c:externalData>" } else { "" }
    )
}

/// Rewrites one chart series' name, categories and values in place (keeping its look).
pub(super) fn set_ser(ser: &mut Node, i: usize, name: &str, values: &[f64], cats: &[String], last: usize) {
    let col = col_name(i as i32 + 2);
    if let Some(idx) = ser.child_mut("c:idx") {
        idx.attrs = vec![("val".into(), i.to_string())];
    }
    if let Some(order) = ser.child_mut("c:order") {
        order.attrs = vec![("val".into(), i.to_string())];
    }
    let tx = parse_frag(&format!("<c:tx><c:strRef><c:f>Sheet1!${col}$1</c:f>{}</c:strRef></c:tx>", str_cache(&[name.to_string()])));
    let cat = parse_frag(&format!("<c:cat><c:strRef><c:f>Sheet1!$A$2:$A${last}</c:f>{}</c:strRef></c:cat>", str_cache(cats)));
    let vals: Vec<f64> = (0..cats.len()).map(|j| values.get(j).copied().unwrap_or(0.0)).collect();
    let val_node = parse_frag(&format!(
        "<c:val><c:numRef><c:f>Sheet1!${col}$2:${col}${last}</c:f><c:numCache><c:formatCode>General</c:formatCode>\
         <c:ptCount val=\"{}\"/>{}</c:numCache></c:numRef></c:val>",
        vals.len(),
        vals.iter().enumerate().map(|(j, v)| format!("<c:pt idx=\"{j}\"><c:v>{}</c:v></c:pt>", num(*v))).collect::<String>()
    ));
    fn put(ser: &mut Node, tag: &str, node: Node, before: &[&str]) {
        if let Some(slot) = ser.children.iter_mut().find(|c| c.name == tag) {
            *slot = node;
        } else {
            let at = ser.children.iter().position(|c| before.contains(&c.name.as_str())).unwrap_or(ser.children.len());
            ser.insert(at, node);
        }
    }
    put(ser, "c:tx", tx, &["c:spPr", "c:marker", "c:dPt", "c:dLbls", "c:cat", "c:val", "c:smooth", "c:extLst"]);
    put(ser, "c:cat", cat, &["c:val", "c:smooth", "c:extLst"]);
    put(ser, "c:val", val_node, &["c:smooth", "c:extLst"]);
}

/// The embedded workbook behind a chart's "Edit Data" (Sheet1: categories in column A, one series per
/// column), written by the Rust xlsx writer as the Kotlin `RustCore.writeXlsx` did.
pub(super) fn embedded_workbook(categories: &[String], series: &[(String, Vec<f64>)]) -> Option<Vec<u8>> {
    let mut sheet = crate::sheet::Sheet::named("Sheet1");
    let cell = |sheet: &mut crate::sheet::Sheet, r: u32, c: u32, v: &str| {
        if let Some(rest) = v.strip_prefix('=') {
            sheet.set(r, c, &format!("'={rest}"));
        } else {
            sheet.set(r, c, v);
        }
    };
    for (i, (name, values)) in series.iter().enumerate() {
        cell(&mut sheet, 0, i as u32 + 1, name);
        for j in 0..categories.len() {
            cell(&mut sheet, j as u32 + 1, i as u32 + 1, &num(values.get(j).copied().unwrap_or(0.0)));
        }
    }
    for (j, c) in categories.iter().enumerate() {
        cell(&mut sheet, j as u32 + 1, 0, c);
    }
    crate::xlsx::write(&crate::xlsx::Workbook { sheets: vec![sheet] })
        .ok()
        .filter(|b| b.len() > 4 && b[0] == b'P' && b[1] == b'K')
}

/// Rescales the top-level shapes of a slide/layout/master part for a new slide size.
#[allow(clippy::too_many_arguments)]
pub(super) fn rescale_root(
    root: &mut Node,
    w_e: f32,
    h_e: f32,
    nw: f32,
    nh: f32,
    ow: f32,
    oh: f32,
    w_pt: f32,
    h_pt: f32,
    fit: Fit,
    font: f32,
) {
    if let Some(tree) = first_all_mut(root, "p:spTree") {
        for n in &mut tree.children {
            let Some(xf) = xfrm_of_mut(n) else { continue };
            let (Some(off), Some(ext)) = (xf.child("a:off").cloned(), xf.child("a:ext").cloned()) else { continue };
            let v = |e: &Node, a: &str| attr_f(e, a).unwrap_or(0.0);
            let r = size::rescale(
                ARect::new(v(&off, "x") / w_e, v(&off, "y") / h_e, v(&ext, "cx") / w_e, v(&ext, "cy") / h_e),
                (ow, oh),
                (w_pt, h_pt),
                fit,
            );
            if let Some(off) = xf.child_mut("a:off") {
                off.set_attr("x", Some(&((r.x * nw) as i64).to_string()));
                off.set_attr("y", Some(&((r.y * nh) as i64).to_string()));
            }
            if let Some(ext) = xf.child_mut("a:ext") {
                ext.set_attr("cx", Some(&((r.w * nw) as i64).to_string()));
                ext.set_attr("cy", Some(&((r.h * nh) as i64).to_string()));
            }
        }
    }
    if (font - 1.0).abs() > 0.01 {
        walk_mut(root, &mut |n| {
            if ["a:rPr", "a:defRPr", "a:endParaRPr"].contains(&n.name.as_str()) {
                if let Some(sz) = attr_f(n, "sz") {
                    n.set_attr("sz", Some(&(((sz * font) as i32).clamp(100, 400000)).to_string()));
                }
            }
        });
    }
}
