//! Writing from scratch (Odp.write): a deck built in the app as a new .odp ([write_deck]).

use super::*;

pub(super) const ODP_NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
    xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
    xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
    xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
    xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:presentation=\"urn:oasis:names:tc:opendocument:xmlns:presentation:1.0\" \
    xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\" office:version=\"1.3\"";

pub(super) fn picture_type(bytes: &[u8]) -> &'static str {
    if bytes.len() > 3 && bytes[0] == 0x89 && bytes[1] == b'P' {
        "png"
    } else if bytes.len() > 2 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        "jpeg"
    } else if bytes.len() > 3 && bytes[0] == b'G' && bytes[1] == b'I' {
        "gif"
    } else if bytes.len() > 2 && &bytes[..2] == b"BM" {
        "bmp"
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        crate::metafile::type_of(bytes).unwrap_or("png")
    }
}

/// Writes a deck as a new .odp package from scratch: text boxes and shapes with their fills and outlines,
/// pictures, tables, charts, embedded media, connectors, speaker notes, slide backgrounds and hidden slides.
/// The package is a plain OpenDocument presentation Impress opens, and [`OdpDoc`] reopens it for editing.
pub fn write_deck(deck: &Deck) -> Vec<u8> {
    let w_pt = deck.w_pt.max(72.0);
    let h_pt = deck.h_pt.max(72.0);
    let mut files: Entries = Vec::new();
    let mut manifest: Vec<(String, String)> = vec![("/".into(), "application/vnd.oasis.opendocument.presentation".into())];
    let mut styles: Vec<String> = Vec::new();
    let mut style_cache: HashMap<String, String> = HashMap::new();
    let mut style_seq = 0usize;
    macro_rules! style {
        ($key:expr, $xml:expr) => {{
            let key: String = $key;
            if let Some(name) = style_cache.get(&key) {
                name.clone()
            } else {
                style_seq += 1;
                let name = format!("VofW{style_seq}");
                styles.push(($xml)(&name));
                style_cache.insert(key, name.clone());
                name
            }
        }};
    }
    let mut pic_seq = 0usize;
    let mut media_seq = 0usize;
    let mut chart_seq = 0usize;
    let mut pages = String::new();
    for (si, slide) in deck.slides.iter().enumerate() {
        let page_style = style!(format!("page|{:?}|{}", slide.bg, slide.hidden), |name: &str| format!(
            "<style:style style:name=\"{name}\" style:family=\"drawing-page\"><style:drawing-page-properties {}{}/></style:style>",
            slide
                .bg
                .map(|bg| format!("draw:fill=\"solid\" draw:fill-color=\"{}\" presentation:background-visible=\"true\" draw:background-size=\"full\" ", hex(bg)))
                .unwrap_or_default(),
            if slide.hidden { "presentation:visibility=\"hidden\" " } else { "" }
        ));
        pages.push_str(&format!("<draw:page draw:name=\"page{}\" draw:style-name=\"{page_style}\" draw:master-page-name=\"Default\">", si + 1));
        let key_to_index: HashMap<i32, usize> = slide.shapes.iter().enumerate().filter_map(|(i, sh)| sh.key.map(|k| (k, i))).collect();
        for (i, sh) in slide.shapes.iter().enumerate() {
            let (x, y, w, h) = (cm(sh.x * w_pt), cm(sh.y * h_pt), cm(sh.w * w_pt), cm(sh.h * h_pt));
            let id_attrs = format!("xml:id=\"shape{}\" draw:id=\"shape{}\" draw:name=\"Shape {}\" draw:layer=\"layout\"", i + 1, i + 1, i + 1);
            let box_ = format!("svg:width=\"{w}\" svg:height=\"{h}\" svg:x=\"{x}\" svg:y=\"{y}\"");
            let alt = sh
                .alt_text
                .as_deref()
                .filter(|t| !t.trim().is_empty())
                .map(|t| format!("<svg:desc>{}</svg:desc>", esc(t)))
                .unwrap_or_default();
            // style helpers, as closures over the caches
            macro_rules! text_style {
                ($l:expr) => {{
                    let l = $l;
                    style!(
                        format!("t|{}|{}|{}|{:?}|{:?}|{}", l.size_pt, l.bold, l.italic, l.color, l.font, l.underline),
                        |name: &str| format!(
                            "<style:style style:name=\"{name}\" style:family=\"text\"><style:text-properties fo:font-size=\"{}pt\"{}{}{}{}{}/></style:style>",
                            l.size_pt,
                            if l.bold { " fo:font-weight=\"bold\"" } else { "" },
                            if l.italic { " fo:font-style=\"italic\"" } else { "" },
                            l.color.map(|c| format!(" fo:color=\"{}\"", hex(c))).unwrap_or_default(),
                            l.font.as_ref().map(|f| format!(" fo:font-family=\"{}\"", esc(f))).unwrap_or_default(),
                            if l.underline { " style:text-underline-style=\"solid\"" } else { "" }
                        )
                    )
                }};
            }
            macro_rules! graphic_style {
                () => {{
                    let crop = sh.crop.filter(|c| !c.is_empty());
                    let clip = crop
                        .map(|c| {
                            let (fw, fh) = (sh.w * w_pt, sh.h * h_pt);
                            let ow = fw / (1.0 - c.left - c.right).max(0.05);
                            let oh = fh / (1.0 - c.top - c.bottom).max(0.05);
                            format!(" fo:clip=\"rect({} {} {} {})\"", cm(c.top * oh), cm(c.right * ow), cm(c.bottom * oh), cm(c.left * ow))
                        })
                        .unwrap_or_default();
                    // The room around the text, and what the box does with text that does not fit.
                    let mut room = match sh.insets.as_slice() {
                        [l, t, r, b] => format!(" fo:padding-left=\"{}\" fo:padding-top=\"{}\" fo:padding-right=\"{}\" fo:padding-bottom=\"{}\"", cm(*l), cm(*t), cm(*r), cm(*b)),
                        _ => String::new(),
                    };
                    room += match sh.text_fit {
                        1 => " draw:fit-to-size=\"shrink-to-fit\"",
                        2 => " draw:auto-grow-height=\"true\"",
                        0 => " draw:auto-grow-height=\"false\"",
                        _ => "",
                    };
                    let clip = format!("{room}{clip}");
                    style!(format!("g|{:?}|{:?}|{}|{}|{clip}", sh.fill, sh.line, sh.line_w, sh.anchor), |name: &str| format!(
                        "<style:style style:name=\"{name}\" style:family=\"graphic\"><style:graphic-properties {}{}draw:textarea-vertical-align=\"{}\"{clip}/></style:style>",
                        sh.fill.map(|f| format!("draw:fill=\"solid\" draw:fill-color=\"{}\" ", hex(f))).unwrap_or_else(|| "draw:fill=\"none\" ".into()),
                        sh.line
                            .map(|l| format!(
                                "draw:stroke=\"solid\" svg:stroke-color=\"{}\" svg:stroke-width=\"{}\" ",
                                hex(l),
                                cm(if sh.line_w > 0.0 { sh.line_w } else { 1.0 })
                            ))
                            .unwrap_or_else(|| "draw:stroke=\"none\" ".into()),
                        match sh.anchor { 1 => "middle", 2 => "bottom", _ => "top" }
                    ))
                }};
            }
            macro_rules! paras {
                () => {{
                    let empty = vec![SLine::new("", 18.0)];
                    let lines = if sh.lines.is_empty() { &empty } else { &sh.lines };
                    lines
                        .iter()
                        .map(|l| {
                            let align = if l.align >= 0 { l.align } else if sh.center { 1 } else { 0 };
                            let ps = style!(format!("p|{align}"), |name: &str| format!(
                                "<style:style style:name=\"{name}\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"{}\"/></style:style>",
                                match align { 1 => "center", 2 => "end", _ => "start" }
                            ));
                            let mut words = String::new();
                            let mut after_space = true;
                            for (t, r) in l.parts() {
                                let ts = text_style!(&r);
                                words.push_str(&if t == "\n" { "<text:line-break/>".into() } else { format!("<text:span text:style-name=\"{ts}\">{}</text:span>", odf_text(&t, &mut after_space)) });
                            }
                            if words.is_empty() {
                                words = format!("<text:span text:style-name=\"{}\"/>", text_style!(l));
                            }
                            let p = format!("<text:p text:style-name=\"{ps}\">{words}</text:p>");
                            if !l.bullet && !l.numbered() {
                                return p;
                            }
                            let kind = if l.numbered() { 2 } else { 1 };
                            let list = own_list_name(kind);
                            if !style_cache.contains_key(list) {
                                styles.push(own_list_xml(kind));
                                style_cache.insert(list.into(), list.into());
                            }
                            let deep = l.level.clamp(0, 8) as usize + 1;
                            format!(
                                "<text:list text:style-name=\"{list}\"><text:list-item>{}{p}{}</text:list-item></text:list>",
                                "<text:list><text:list-item>".repeat(deep - 1),
                                "</text:list-item></text:list>".repeat(deep - 1)
                            )
                        })
                        .collect::<String>()
                }};
            }
            macro_rules! picture_file {
                ($pic:expr) => {{
                    let pic = $pic;
                    let ext = match picture_type(&pic.bytes) {
                        "jpeg" => "jpg",
                        "gif" => "gif",
                        "bmp" => "bmp",
                        "webp" => "webp",
                        "emf" => "emf",
                        "wmf" => "wmf",
                        _ => "png",
                    };
                    pic_seq += 1;
                    let path = format!("Pictures/voffice{pic_seq}.{ext}");
                    set_entry(&mut files, &path, pic.bytes.clone());
                    manifest.push((path.clone(), format!("image/{}", match ext { "jpg" => "jpeg", "emf" => "x-emf", "wmf" => "x-wmf", e => e })));
                    path
                }};
            }
            if let Some(media) = &sh.media {
                let ext = media::ext_of(&media.mime, &media.name);
                media_seq += 1;
                let path = format!("Media/media{media_seq}.{ext}");
                set_entry(&mut files, &path, media.bytes.clone());
                manifest.push((path.clone(), media.mime.clone()));
                pages.push_str(&format!(
                    "<draw:frame {id_attrs} {box_}><draw:plugin xlink:href=\"{path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"{}\"/>",
                    esc(&media.mime)
                ));
                if let Some(poster) = media.poster.as_ref().or(sh.image.as_ref()) {
                    let poster_path = picture_file!(poster);
                    pages.push_str(&format!(
                        "<draw:image xlink:href=\"{poster_path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>"
                    ));
                }
                pages.push_str(&alt);
                pages.push_str("</draw:frame>");
            } else if let Some(chart) = &sh.chart {
                chart_seq += 1;
                let dir = format!("Object {chart_seq}");
                let content = chart_content_xml(chart.kind, &chart.categories, &chart.series, &chart.title);
                set_entry(&mut files, &format!("{dir}/content.xml"), content.into_bytes());
                set_entry(
                    &mut files,
                    &format!("{dir}/styles.xml"),
                    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-styles {ODP_NS}><office:styles/></office:document-styles>").into_bytes(),
                );
                set_entry(
                    &mut files,
                    &format!("{dir}/meta.xml"),
                    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-meta {ODP_NS}><office:meta/></office:document-meta>").into_bytes(),
                );
                manifest.push((format!("{dir}/"), "application/vnd.oasis.opendocument.chart".into()));
                manifest.push((format!("{dir}/content.xml"), "text/xml".into()));
                manifest.push((format!("{dir}/styles.xml"), "text/xml".into()));
                manifest.push((format!("{dir}/meta.xml"), "text/xml".into()));
                pages.push_str(&format!(
                    "<draw:frame {id_attrs} {box_}><draw:object xlink:href=\"./{dir}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>"
                ));
                pages.push_str(&alt);
                pages.push_str("</draw:frame>");
            } else if let Some(rows) = &sh.table {
                let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
                let col_style = style!(format!("col|{}|{cols}", sh.w), |name: &str| format!(
                    "<style:style style:name=\"{name}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{}\" style:use-optimal-column-width=\"false\"/></style:style>",
                    cm(sh.w * w_pt / cols.max(1) as f32)
                ));
                let row_style = style!(format!("row|{}|{}", sh.h, rows.len()), |name: &str| format!(
                    "<style:style style:name=\"{name}\" style:family=\"table-row\"><style:table-row-properties style:row-height=\"{}\" style:use-optimal-row-height=\"false\"/></style:style>",
                    cm(sh.h * h_pt / rows.len().max(1) as f32)
                ));
                pages.push_str(&format!("<draw:frame {id_attrs} {box_}><table:table>"));
                for _ in 0..cols {
                    pages.push_str(&format!("<table:table-column table:style-name=\"{col_style}\"/>"));
                }
                for (r, row) in rows.iter().enumerate() {
                    pages.push_str(&format!("<table:table-row table:style-name=\"{row_style}\">"));
                    for (c, text) in row.iter().enumerate() {
                        let fill = sh
                            .table_fill
                            .as_ref()
                            .and_then(|f| f.get(r))
                            .and_then(|row| row.get(c).copied().flatten())
                            .unwrap_or(if r == 0 {
                                0xFF4F_7CAC_u32 as i32
                            } else if r % 2 == 1 {
                                0xFFE3_EAF3_u32 as i32
                            } else {
                                0xFFF2_F5F9_u32 as i32
                            });
                        let cell_style = style!(format!("cell|{fill}"), |name: &str| format!(
                            "<style:style style:name=\"{name}\" style:family=\"table-cell\"><style:graphic-properties draw:fill=\"solid\" draw:fill-color=\"{}\" draw:textarea-vertical-align=\"middle\" fo:padding-left=\"0.254cm\" fo:padding-right=\"0.254cm\"/><style:paragraph-properties fo:border=\"0.48pt solid #ffffff\"/></style:style>",
                            hex(fill)
                        ));
                        let line = SLine {
                            text: text.clone(),
                            size_pt: 16.0,
                            bold: r == 0,
                            color: Some(if r == 0 && sh.table_fill.is_none() { -1 } else { 0xFF1F_1F1F_u32 as i32 }),
                            ..Default::default()
                        };
                        let ts = text_style!(&line);
                        pages.push_str(&format!("<table:table-cell table:style-name=\"{cell_style}\">"));
                        for part in text.split('\n') {
                            pages.push_str(&format!("<text:p><text:span text:style-name=\"{ts}\">{}</text:span></text:p>", odf_line(part)));
                        }
                        pages.push_str("</table:table-cell>");
                    }
                    pages.push_str("</table:table-row>");
                }
                pages.push_str("</table:table>");
                pages.push_str(&alt);
                pages.push_str("</draw:frame>");
            } else if sh.connector.is_some() || sh.geom == "line" || sh.geom == "lineInv" || sh.geom.contains("Connector") {
                let conn = sh.connector;
                let anchor_of = |id: Option<i32>, side: i32| -> Option<(f32, f32)> {
                    let idx = key_to_index.get(&id?)?;
                    let t = &slide.shapes[*idx];
                    Some(connectors::anchor([t.x, t.y, t.w, t.h], side))
                };
                let a = anchor_of(conn.and_then(|c| c.start_id), conn.map(|c| c.start_side).unwrap_or(1)).unwrap_or((sh.x, sh.y + sh.h / 2.0));
                let b = anchor_of(conn.and_then(|c| c.end_id), conn.map(|c| c.end_side).unwrap_or(3)).unwrap_or((sh.x + sh.w, sh.y + sh.h / 2.0));
                let start_ref = conn
                    .and_then(|c| c.start_id)
                    .and_then(|id| key_to_index.get(&id))
                    .map(|idx| format!(" draw:start-shape=\"shape{}\" draw:start-glue-point=\"{}\"", idx + 1, connectors::site_of(conn.map_or(1, |c| c.start_side))))
                    .unwrap_or_default();
                let end_ref = conn
                    .and_then(|c| c.end_id)
                    .and_then(|id| key_to_index.get(&id))
                    .map(|idx| format!(" draw:end-shape=\"shape{}\" draw:end-glue-point=\"{}\"", idx + 1, connectors::site_of(conn.map_or(3, |c| c.end_side))))
                    .unwrap_or_default();
                let tag = if conn.is_some() { "draw:connector" } else { "draw:line" };
                let ty = if conn.is_some() {
                    format!(" draw:type=\"{}\"", if sh.geom.starts_with("straight") { "line" } else { "standard" })
                } else {
                    String::new()
                };
                let gs = graphic_style!();
                pages.push_str(&format!(
                    "<{tag} {id_attrs} draw:style-name=\"{gs}\"{ty}{start_ref}{end_ref} svg:x1=\"{}\" svg:y1=\"{}\" svg:x2=\"{}\" svg:y2=\"{}\">",
                    cm(a.0 * w_pt),
                    cm(a.1 * h_pt),
                    cm(b.0 * w_pt),
                    cm(b.1 * h_pt)
                ));
                pages.push_str(&alt);
                pages.push_str(&format!("</{tag}>"));
            } else if let Some(image) = &sh.image {
                let gs = graphic_style!();
                let path = picture_file!(image);
                pages.push_str(&format!(
                    "<draw:frame {id_attrs} draw:style-name=\"{gs}\" {box_}><draw:image xlink:href=\"{path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>"
                ));
                pages.push_str(&alt);
                pages.push_str("</draw:frame>");
            } else if sh.geom == "rect" && sh.fill.is_none() && sh.line.is_none() && !sh.lines.is_empty() {
                let gs = graphic_style!();
                let body = paras!();
                pages.push_str(&format!("<draw:frame {id_attrs} draw:style-name=\"{gs}\" {box_}><draw:text-box>{body}</draw:text-box>"));
                pages.push_str(&alt);
                pages.push_str("</draw:frame>");
            } else {
                let gs = graphic_style!();
                let body = paras!();
                pages.push_str(&format!("<draw:custom-shape {id_attrs} draw:style-name=\"{gs}\" {box_}>{body}"));
                pages.push_str(&format!(
                    "<draw:enhanced-geometry svg:viewBox=\"0 0 21600 21600\" draw:type=\"{}\"{}{}/>",
                    geom::odf_type(&sh.geom),
                    if sh.flip_h { " draw:mirror-horizontal=\"true\"" } else { "" },
                    if sh.flip_v { " draw:mirror-vertical=\"true\"" } else { "" }
                ));
                pages.push_str(&alt);
                pages.push_str("</draw:custom-shape>");
            }
        }
        if !slide.notes.trim().is_empty() {
            pages.push_str(
                "<presentation:notes><draw:frame presentation:class=\"notes\" svg:width=\"16.8cm\" svg:height=\"13.4cm\" svg:x=\"2.1cm\" svg:y=\"14.1cm\"><draw:text-box>",
            );
            for line in slide.notes.lines() {
                pages.push_str(&format!("<text:p>{}</text:p>", odf_line(line)));
            }
            pages.push_str("</draw:text-box></draw:frame></presentation:notes>");
        }
        pages.push_str("</draw:page>");
    }
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-content {ODP_NS}><office:automatic-styles>{}</office:automatic-styles>\
         <office:body><office:presentation>{pages}</office:presentation></office:body></office:document-content>",
        styles.concat()
    );
    let styles_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-styles {ODP_NS}>\
         <office:automatic-styles><style:page-layout style:name=\"PM1\"><style:page-layout-properties \
         fo:page-width=\"{}\" fo:page-height=\"{}\" style:print-orientation=\"landscape\" \
         fo:margin-top=\"0cm\" fo:margin-bottom=\"0cm\" fo:margin-left=\"0cm\" fo:margin-right=\"0cm\"/></style:page-layout></office:automatic-styles>\
         <office:styles/><office:master-styles><style:master-page style:name=\"Default\" style:page-layout-name=\"PM1\"/></office:master-styles>\
         </office:document-styles>",
        cm(w_pt),
        cm(h_pt)
    );
    set_entry(&mut files, "content.xml", content.into_bytes());
    set_entry(&mut files, "styles.xml", styles_xml.into_bytes());
    set_entry(
        &mut files,
        "meta.xml",
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-meta {ODP_NS}><office:meta/></office:document-meta>").into_bytes(),
    );
    manifest.push(("content.xml".into(), "text/xml".into()));
    manifest.push(("styles.xml".into(), "text/xml".into()));
    manifest.push(("meta.xml".into(), "text/xml".into()));
    let manifest_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">{}</manifest:manifest>",
        manifest
            .iter()
            .map(|(path, mime)| format!("<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\"/>", esc(path), esc(mime)))
            .collect::<String>()
    );
    set_entry(&mut files, "META-INF/manifest.xml", manifest_xml.into_bytes());
    let mut all: Entries = vec![("mimetype".into(), "application/vnd.oasis.opendocument.presentation".as_bytes().to_vec())];
    all.extend(files);
    write_entries(&all, true)
}
