//! PDF/A identification, compliance reporting and best-effort conversion towards PDF/A-2b.
//!
//! Honesty note: this is not a full PDF/A converter. Real conversion also needs font embedding/subsetting
//! (a font program for every glyph used), colour conversion of device colour spaces to the output intent,
//! and fixing assorted content-stream rules (rendering intents, transfer functions, annotation flags, …).
//! None of that happens here. What [`convert_pdfa`] does is the document-level packaging: XMP metadata
//! (with the `pdfaid` identification only when nothing blocking remains), an sRGB output intent, removal
//! of JavaScript, and synchronised document-info entries. [`pdfa_report`] lists what still blocks a
//! compliance claim, so an unembedded font or an attachment is reported rather than papered over.

use crate::pdf::{deref, load, save, text_string};
use crate::pdf_edit::{pdf_date, pdf_text};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use std::collections::BTreeSet;

/// What a PDF/A check found. `compliant` means: the file carries a `pdfaid` identification *and* none of
/// the blocking checks in this module fail. It is not a veraPDF verdict — content-level rules we do not
/// inspect (device colour, glyph coverage, annotation appearance, …) can still fail elsewhere.
/// `issues` mixes blocking problems with notes (e.g. "not tagged", which only matters for the `a`
/// conformance level, or "JavaScript removed" after a conversion); `compliant` is decided by the
/// blocking subset only.
#[derive(Debug, Clone, Default)]
pub struct PdfAReport {
    pub compliant: bool,
    /// Claimed identification as e.g. `"2b"`, `"1b"`, `"3u"`; empty when the XMP carries no `pdfaid` claim.
    pub part: String,
    pub issues: Vec<String>,
    pub fonts_total: usize,
    pub fonts_embedded: usize,
    /// BaseFont names (subset prefix stripped) of fonts with no embedded font program.
    pub unembedded_fonts: Vec<String>,
    pub encrypted: bool,
    pub has_xmp: bool,
    pub has_output_intent: bool,
}

/// A report plus the subset of issues that block a compliance claim (kept apart so notes in `issues`
/// do not flip `compliant`).
struct Analysis {
    report: PdfAReport,
    blocking: Vec<String>,
}

fn dict_of<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    match deref(doc, o) {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

fn name_of<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
    match d.get(key).ok().map(|o| deref(doc, o)) {
        Some(Object::Name(n)) => Some(n),
        _ => None,
    }
}

fn catalog(doc: &Document) -> Option<Dictionary> {
    doc.catalog().ok().cloned()
}

/// (offset, "1.7") of the `%PDF-x.y` header in the first kilobyte, if any.
fn header_version(bytes: &[u8]) -> Option<(usize, String)> {
    let head = &bytes[..bytes.len().min(1024)];
    let at = head.windows(5).position(|w| w == b"%PDF-")?;
    let ver: String = head[at + 5..].iter().take_while(|c| c.is_ascii_digit() || **c == b'.').map(|&c| c as char).collect();
    if ver.is_empty() { None } else { Some((at, ver)) }
}

fn version_gt(a: &str, b: &str) -> bool {
    let parse = |s: &str| s.split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    parse(a) > parse(b)
}

/// Value of an XMP property written either as an attribute (`pdfaid:part="2"`) or an element
/// (`<pdfaid:part>2</pdfaid:part>`).
fn xmp_property(xmp: &str, prop: &str) -> Option<String> {
    let at = xmp.find(prop)? + prop.len();
    let rest = xmp[at..].trim_start();
    if let Some(r) = rest.strip_prefix('=') {
        let r = r.trim_start().strip_prefix('"').or_else(|| r.trim_start().strip_prefix('\''))?;
        let end = r.find(['"', '\''])?;
        return Some(r[..end].trim().to_string());
    }
    if let Some(r) = rest.strip_prefix('>') {
        let end = r.find('<')?;
        return Some(xml_unescape(r[..end].trim()));
    }
    None
}

/// First `rdf:li` text inside `<prop> … </prop>` (dc:title is an Alt, dc:creator a Seq).
fn xmp_list_first(xmp: &str, prop: &str) -> Option<String> {
    let start = xmp.find(&format!("<{prop}"))?;
    let seg = &xmp[start..];
    let li = seg.find("<rdf:li")?;
    let seg = &seg[li..];
    let gt = seg.find('>')? + 1;
    let end = seg[gt..].find("</rdf:li>")? + gt;
    Some(xml_unescape(seg[gt..end].trim()))
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

const FONT_SUBTYPES: [&[u8]; 7] = [b"Type1", b"MMType1", b"Type3", b"TrueType", b"Type0", b"CIDFontType0", b"CIDFontType2"];
const STANDARD_14: [&str; 14] = [
    "Courier", "Courier-Bold", "Courier-BoldOblique", "Courier-Oblique", "Helvetica", "Helvetica-Bold", "Helvetica-BoldOblique",
    "Helvetica-Oblique", "Symbol", "Times-Bold", "Times-BoldItalic", "Times-Italic", "Times-Roman", "ZapfDingbats",
];

/// (total, embedded, unembedded names, problems). Leaf fonts only: a Type0 composite is not counted
/// itself, its CIDFont descendant is (it is a separate object, so the object walk finds it).
fn check_fonts(doc: &Document) -> (usize, usize, Vec<String>, Vec<String>) {
    let (mut total, mut embedded, mut unembedded, mut problems) = (0, 0, Vec::new(), Vec::new());
    for obj in doc.objects.values() {
        let Some(d) = dict_of(doc, obj) else { continue };
        let subtype = name_of(doc, d, b"Subtype");
        let is_font = name_of(doc, d, b"Type") == Some(&b"Font"[..]) || subtype.is_some_and(|s| FONT_SUBTYPES.contains(&s));
        if !is_font {
            continue;
        }
        let base = name_of(doc, d, b"BaseFont").map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_else(|| "(unnamed)".into());
        // Strip a subset tag: six capitals and a '+'.
        let base = match base.split_once('+') {
            Some((tag, rest)) if tag.len() == 6 && tag.chars().all(|c| c.is_ascii_uppercase()) => rest.to_string(),
            _ => base,
        };
        if subtype == Some(&b"Type0"[..]) {
            let has_descendant = matches!(d.get(b"DescendantFonts").ok().map(|o| deref(doc, o)), Some(Object::Array(a)) if !a.is_empty());
            if !has_descendant {
                problems.push(format!("Type0 font {base} has no descendant CIDFont"));
            }
            continue;
        }
        total += 1;
        // Type3 glyphs are content streams in the file, so the font is inherently embedded.
        let has_program = subtype == Some(&b"Type3"[..])
            || d.get(b"FontDescriptor")
                .ok()
                .and_then(|o| dict_of(doc, o))
                .is_some_and(|fd| [b"FontFile".as_slice(), b"FontFile2".as_slice(), b"FontFile3".as_slice()].iter().any(|k| fd.has(k)));
        if has_program {
            embedded += 1;
        } else {
            if STANDARD_14.contains(&base.as_str()) {
                problems.push(format!("Standard-14 font {base} is not embedded (PDF/A requires embedding every font)"));
            } else {
                problems.push(format!("Font {base} is not embedded"));
            }
            if !unembedded.contains(&base) {
                unembedded.push(base);
            }
        }
    }
    (total, embedded, unembedded, problems)
}

/// Counts gathered by walking every dictionary once (inline dicts recursed, references visited once):
/// JavaScript actions (catalog/field/annotation `AA`, `A`, `OpenAction` all land here), transparency
/// groups, and file-specification dictionaries carrying an embedded file.
#[derive(Default)]
struct Walk {
    js_actions: usize,
    transparency_groups: usize,
    embedded_files: usize,
}

fn walk_dicts(doc: &Document) -> Walk {
    fn visit(doc: &Document, o: &Object, seen: &mut BTreeSet<ObjectId>, depth: usize, out: &mut Walk) {
        if depth > 40 {
            return;
        }
        match o {
            Object::Reference(id) => {
                if seen.insert(*id) {
                    if let Ok(target) = doc.get_object(*id) {
                        visit(doc, target, seen, depth + 1, out);
                    }
                }
            }
            Object::Array(a) => a.iter().for_each(|v| visit(doc, v, seen, depth + 1, out)),
            Object::Dictionary(d) => visit_dict(doc, d, seen, depth, out),
            Object::Stream(s) => visit_dict(doc, &s.dict, seen, depth, out),
            _ => {}
        }
    }
    fn visit_dict(doc: &Document, d: &Dictionary, seen: &mut BTreeSet<ObjectId>, depth: usize, out: &mut Walk) {
        if name_of(doc, d, b"S") == Some(&b"JavaScript"[..]) || d.has(b"JS") {
            out.js_actions += 1;
        }
        let group_is_transparency = d.get(b"Group").ok().and_then(|o| dict_of(doc, o)).is_some_and(|g| name_of(doc, g, b"S") == Some(&b"Transparency"[..]));
        if group_is_transparency || (name_of(doc, d, b"Type") == Some(&b"Group"[..]) && name_of(doc, d, b"S") == Some(&b"Transparency"[..])) {
            out.transparency_groups += 1;
        }
        if name_of(doc, d, b"Type") == Some(&b"Filespec"[..]) && d.has(b"EF") {
            out.embedded_files += 1;
        }
        for (_, v) in d.iter() {
            visit(doc, v, seen, depth + 1, out);
        }
    }
    let mut out = Walk::default();
    let mut seen = BTreeSet::new();
    for (id, obj) in &doc.objects {
        if seen.insert(*id) {
            visit(doc, obj, &mut seen, 0, &mut out);
        }
    }
    out
}

fn info_string(doc: &Document, key: &[u8]) -> Option<String> {
    let info = dict_of(doc, doc.trailer.get(b"Info").ok()?)?;
    match info.get(key).ok().map(|o| deref(doc, o)) {
        Some(Object::String(s, _)) => {
            let v = text_string(s);
            if v.trim().is_empty() { None } else { Some(v) }
        }
        _ => None,
    }
}

fn analyze(bytes: &[u8]) -> Result<Analysis, String> {
    // Encryption must be seen before load() decrypts an empty-password file into looking plain.
    let raw = Document::load_mem(bytes).map_err(|e| format!("Not a readable PDF: {e}"))?;
    let encrypted = raw.is_encrypted() || raw.trailer.has(b"Encrypt");
    // With an empty user password the decrypted copy gives readable strings/streams for the other
    // checks; with a real password fall back to the raw objects (names/numbers are not encrypted).
    let doc = if encrypted { load(bytes).unwrap_or(raw) } else { raw };

    let mut issues: Vec<String> = Vec::new();
    let mut blocking: Vec<String> = Vec::new();
    let block = |issues: &mut Vec<String>, blocking: &mut Vec<String>, msg: String| {
        blocking.push(msg.clone());
        issues.push(msg);
    };

    if encrypted {
        block(&mut issues, &mut blocking, "Document is encrypted (PDF/A forbids encryption)".into());
    }

    let cat = catalog(&doc).unwrap_or_default();

    // --- XMP metadata + pdfaid identification
    let (mut has_xmp, mut xmp_text) = (false, String::new());
    match cat.get(b"Metadata").ok().map(|o| deref(&doc, o)) {
        Some(Object::Stream(s)) => {
            if s.dict.has(b"Filter") {
                block(&mut issues, &mut blocking, "XMP metadata stream is compressed (PDF/A requires it unfiltered)".into());
            }
            let content = s.decompressed_content_with_limit(crate::pdf_text::MAX_CONTENT).unwrap_or_default();
            xmp_text = String::from_utf8_lossy(&content).into_owned();
            has_xmp = xmp_text.contains("xmpmeta") || xmp_text.contains("rdf:RDF");
            if !has_xmp {
                block(&mut issues, &mut blocking, "Catalog /Metadata stream is not XMP".into());
            }
        }
        _ => block(&mut issues, &mut blocking, "No XMP metadata stream (catalog /Metadata)".into()),
    }
    let (mut part, mut part_num, mut conformance) = (String::new(), 0u32, String::new());
    if has_xmp {
        match (xmp_property(&xmp_text, "pdfaid:part"), xmp_property(&xmp_text, "pdfaid:conformance")) {
            (Some(p), Some(c)) if !p.is_empty() && !c.is_empty() => {
                part_num = p.parse().unwrap_or(0);
                conformance = c.to_lowercase();
                part = format!("{p}{conformance}");
                let valid = matches!((part_num, conformance.as_str()), (1 | 2 | 3, "a" | "b" | "u") | (4, "e" | "f"));
                if !valid {
                    block(&mut issues, &mut blocking, format!("Unknown pdfaid identification part={p} conformance={c}"));
                }
            }
            _ => issues.push("XMP carries no pdfaid:part/pdfaid:conformance identification".into()),
        }
    }

    // --- Output intent
    let mut has_output_intent = false;
    match cat.get(b"OutputIntents").ok().map(|o| deref(&doc, o)) {
        Some(Object::Array(intents)) => {
            for intent in intents {
                let Some(d) = dict_of(&doc, intent) else { continue };
                let profile = d.get(b"DestOutputProfile").ok().map(|o| deref(&doc, o));
                if matches!(profile, Some(Object::Stream(_))) {
                    has_output_intent = true;
                    if name_of(&doc, d, b"S") != Some(&b"GTS_PDFA1"[..]) {
                        issues.push("Output intent subtype is not GTS_PDFA1".into());
                    }
                }
            }
            if !has_output_intent {
                block(&mut issues, &mut blocking, "OutputIntents present but none has a DestOutputProfile ICC stream".into());
            }
        }
        _ => block(&mut issues, &mut blocking, "No output intent (catalog /OutputIntents with DestOutputProfile)".into()),
    }

    // --- Fonts
    let (fonts_total, fonts_embedded, unembedded_fonts, font_problems) = check_fonts(&doc);
    for p in font_problems {
        block(&mut issues, &mut blocking, p);
    }

    // --- JavaScript, embedded files, transparency
    let walk = walk_dicts(&doc);
    let names = cat.get(b"Names").ok().and_then(|o| dict_of(&doc, o));
    let js_name_tree = names.is_some_and(|n| n.has(b"JavaScript"));
    if js_name_tree || walk.js_actions > 0 {
        let mut where_ = Vec::new();
        if js_name_tree {
            where_.push("JavaScript name tree".to_string());
        }
        if walk.js_actions > 0 {
            where_.push(format!("{} JavaScript action(s)", walk.js_actions));
        }
        block(&mut issues, &mut blocking, format!("JavaScript present: {} (PDF/A forbids JavaScript)", where_.join(", ")));
    }
    let embedded_name_tree = names.is_some_and(|n| n.has(b"EmbeddedFiles"));
    if embedded_name_tree || walk.embedded_files > 0 {
        let msg = "Embedded files present (forbidden in PDF/A-1/2; PDF/A-3 allows attachments with AFRelationship)".to_string();
        if part_num == 3 {
            issues.push(format!("Note: {msg}"));
        } else {
            block(&mut issues, &mut blocking, msg);
        }
    }
    if walk.transparency_groups > 0 {
        let msg = format!("{} transparency group(s) present", walk.transparency_groups);
        if part_num == 1 {
            block(&mut issues, &mut blocking, format!("{msg} (forbidden in PDF/A-1)"));
        } else {
            issues.push(format!("Note: {msg} (allowed in PDF/A-2 and later, forbidden in PDF/A-1)"));
        }
    }

    // --- Document info vs XMP, title presence
    let title = info_string(&doc, b"Title");
    if title.is_none() {
        issues.push("No document title (DocInfo /Title)".into());
    }
    if has_xmp {
        if let (Some(info_title), Some(xmp_title)) = (&title, xmp_list_first(&xmp_text, "dc:title")) {
            if info_title.trim() != xmp_title.trim() {
                block(&mut issues, &mut blocking, "DocInfo title and XMP dc:title differ (PDF/A requires them in sync)".into());
            }
        }
        if let (Some(info_author), Some(xmp_author)) = (info_string(&doc, b"Author"), xmp_list_first(&xmp_text, "dc:creator")) {
            if info_author.trim() != xmp_author.trim() {
                block(&mut issues, &mut blocking, "DocInfo author and XMP dc:creator differ (PDF/A requires them in sync)".into());
            }
        }
    }

    // --- Tagging: MarkInfo / StructTreeRoot. Required for 'a', not for 'b'/'u'.
    let marked = cat.get(b"MarkInfo").ok().and_then(|o| dict_of(&doc, o)).and_then(|m| m.get(b"Marked").ok()).is_some_and(|o| matches!(deref(&doc, o), Object::Boolean(true)));
    let has_struct = cat.has(b"StructTreeRoot");
    if marked && !has_struct {
        block(&mut issues, &mut blocking, "MarkInfo says Marked=true but there is no StructTreeRoot (fake tagging)".into());
    }
    if !has_struct {
        let msg = "Not tagged (no StructTreeRoot; required only for 'a' conformance)".to_string();
        if conformance == "a" {
            block(&mut issues, &mut blocking, msg);
        } else {
            issues.push(format!("Note: {msg}"));
        }
    } else if !marked {
        issues.push("StructTreeRoot present but MarkInfo /Marked is not true".into());
    }

    // --- Version header and file ID
    match header_version(bytes) {
        Some((offset, ver)) => {
            if offset > 0 {
                block(&mut issues, &mut blocking, format!("PDF header is at byte {offset}, not byte 0 (PDF/A requires it first)"));
            }
            let effective = name_of(&doc, &cat, b"Version").map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or(ver);
            let base = match part_num {
                1 => Some("1.4"),
                2 | 3 => Some("1.7"),
                4 => Some("2.0"),
                _ => None,
            };
            match base {
                Some(base) if version_gt(&effective, base) => {
                    block(&mut issues, &mut blocking, format!("PDF version {effective} exceeds the PDF/A-{part_num} base version {base}"));
                }
                None if version_gt(&effective, "1.7") => {
                    issues.push(format!("Note: PDF version {effective} exceeds the PDF/A-2 base version 1.7"));
                }
                _ => {}
            }
        }
        None => block(&mut issues, &mut blocking, "No %PDF-x.y header found".into()),
    }
    if !doc.trailer.has(b"ID") {
        block(&mut issues, &mut blocking, "No file identifier (trailer /ID)".into());
    }

    let compliant = !part.is_empty() && blocking.is_empty();
    Ok(Analysis {
        report: PdfAReport {
            compliant,
            part,
            issues,
            fonts_total,
            fonts_embedded,
            unembedded_fonts,
            encrypted,
            has_xmp,
            has_output_intent,
        },
        blocking,
    })
}

/// Checks a PDF against the document-level PDF/A rules this module knows about: encryption, XMP +
/// `pdfaid` identification, output intent, font embedding, JavaScript, embedded files, transparency
/// groups, title presence and DocInfo/XMP sync, tagging, version header and file ID.
pub fn pdfa_report(bytes: &[u8]) -> Result<PdfAReport, String> {
    Ok(analyze(bytes)?.report)
}

/// `D:20261217152152Z` / `D:20261217152152+05'30'` → `2026-12-17T15:21:52Z` / `…+05:30`; `None` if unparsable.
fn pdf_date_to_iso(d: &str) -> Option<String> {
    let d = d.strip_prefix("D:").unwrap_or(d);
    if d.len() < 14 || !d[..14].chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (date, time) = (&d[..8], &d[8..14]);
    let mut out = format!("{}-{}-{}T{}:{}:{}", &date[..4], &date[4..6], &date[6..8], &time[..2], &time[2..4], &time[4..6]);
    let tz = &d[14..];
    if tz.starts_with('Z') || tz.is_empty() {
        out.push('Z');
    } else if (tz.starts_with('+') || tz.starts_with('-')) && tz.len() >= 3 {
        let hh = &tz[1..3];
        let mm = tz[3..].trim_matches('\'');
        out.push_str(&format!("{}{hh}:{}", &tz[..1], if mm.is_empty() { "00" } else { mm }));
    } else {
        out.push('Z');
    }
    Some(out)
}

struct XmpFields {
    title: String,
    author: String,
    subject: String,
    keywords: String,
    creator_tool: String,
    create_date: String,
    modify_date: String,
}

fn build_xmp(f: &XmpFields, claim_pdfa2b: bool) -> String {
    let mut x = String::new();
    x.push_str("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
    x.push_str("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");
    x.push_str("<rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\">\n");
    if !f.title.is_empty() {
        x.push_str(&format!("<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:title>\n", xml_escape(&f.title)));
    }
    if !f.author.is_empty() {
        x.push_str(&format!("<dc:creator><rdf:Seq><rdf:li>{}</rdf:li></rdf:Seq></dc:creator>\n", xml_escape(&f.author)));
    }
    if !f.subject.is_empty() {
        x.push_str(&format!("<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:description>\n", xml_escape(&f.subject)));
    }
    if !f.keywords.is_empty() {
        x.push_str(&format!("<pdf:Keywords>{}</pdf:Keywords>\n", xml_escape(&f.keywords)));
    }
    x.push_str("<pdf:Producer>Voffice</pdf:Producer>\n");
    x.push_str(&format!("<xmp:CreatorTool>{}</xmp:CreatorTool>\n", xml_escape(&f.creator_tool)));
    x.push_str(&format!("<xmp:CreateDate>{}</xmp:CreateDate>\n", f.create_date));
    x.push_str(&format!("<xmp:ModifyDate>{}</xmp:ModifyDate>\n", f.modify_date));
    x.push_str(&format!("<xmp:MetadataDate>{}</xmp:MetadataDate>\n", f.modify_date));
    x.push_str("</rdf:Description>\n");
    if claim_pdfa2b {
        x.push_str("<rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\n");
        x.push_str("<pdfaid:part>2</pdfaid:part>\n<pdfaid:conformance>B</pdfaid:conformance>\n</rdf:Description>\n");
    }
    x.push_str("</rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>\n");
    x
}

/// s15Fixed16, the ICC fixed-point number type.
fn s15_fixed16(v: f64) -> [u8; 4] {
    ((v * 65536.0).round() as i32).to_be_bytes()
}

/// An ICC v2.1 display ('mntr') profile for sRGB (IEC 61966-2.1 primaries, gamma 2.2), built
/// programmatically: XYZ tags hold the primaries Bradford-adapted from D65 to the D50 profile
/// connection space, as in the reference sRGB profile. ~520 bytes, no third-party profile embedded.
pub(crate) fn srgb_icc_profile() -> Vec<u8> {
    fn xyz_tag(x: f64, y: f64, z: f64) -> Vec<u8> {
        let mut t = b"XYZ ".to_vec();
        t.extend([0; 4]);
        t.extend(s15_fixed16(x));
        t.extend(s15_fixed16(y));
        t.extend(s15_fixed16(z));
        t
    }
    // desc: textDescriptionType (ASCII + empty Unicode/ScriptCode parts).
    let desc_text = b"sRGB IEC61966-2.1\0";
    let mut desc = b"desc".to_vec();
    desc.extend([0; 4]);
    desc.extend((desc_text.len() as u32).to_be_bytes());
    desc.extend(desc_text);
    desc.extend([0; 4]); // Unicode language code
    desc.extend([0; 4]); // Unicode count
    desc.extend([0; 2]); // ScriptCode code
    desc.push(0); // ScriptCode count
    desc.extend([0; 67]); // ScriptCode description
    // cprt: textType.
    let mut cprt = b"text".to_vec();
    cprt.extend([0; 4]);
    cprt.extend(b"Voffice sRGB profile: IEC 61966-2.1 primaries, gamma 2.2, D50 PCS\0");
    // TRC: curv with a single gamma value (u8Fixed8 2.2 = 563/256).
    let mut trc = b"curv".to_vec();
    trc.extend([0; 4]);
    trc.extend(1u32.to_be_bytes());
    trc.extend(563u16.to_be_bytes());

    // (signature, data); the three TRC tags share one copy of the curve.
    let tags: [(&[u8; 4], Vec<u8>); 8] = [
        (b"desc", desc),
        (b"cprt", cprt),
        (b"rXYZ", xyz_tag(0.4360657, 0.2224885, 0.0139160)),
        (b"gXYZ", xyz_tag(0.3851471, 0.7168732, 0.0970764)),
        (b"bXYZ", xyz_tag(0.1430664, 0.0606079, 0.7140961)),
        (b"wtpt", xyz_tag(0.9642, 1.0000, 0.8249)),
        (b"lumi", xyz_tag(0.0, 80.0, 0.0)),
        (b"rTRC", trc),
    ];
    let tag_count = tags.len() + 2; // + gTRC, bTRC sharing rTRC's data
    let data_start = 128 + 4 + tag_count * 12;
    let mut offsets = Vec::new();
    let mut cursor = data_start;
    for (_, data) in &tags {
        offsets.push(cursor);
        cursor += (data.len() + 3) & !3;
    }
    let total = cursor;

    let mut p = vec![0u8; total];
    let mut put = |at: usize, bytes: &[u8]| p[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, &(total as u32).to_be_bytes());
    put(4, b"voff"); // preferred CMM
    put(8, &[0x02, 0x10, 0x00, 0x00]); // version 2.1
    put(12, b"mntr");
    put(16, b"RGB ");
    put(20, b"XYZ "); // profile connection space
    for (i, v) in [2024u16, 1, 1, 0, 0, 0].iter().enumerate() {
        put(24 + i * 2, &v.to_be_bytes());
    }
    put(36, b"acsp");
    put(48, b"voff"); // manufacturer
    // 64: rendering intent 0 (perceptual); 68: PCS illuminant, D50.
    put(68, &s15_fixed16(0.9642));
    put(72, &s15_fixed16(1.0));
    put(76, &s15_fixed16(0.8249));
    put(80, b"voff"); // creator
    put(128, &(tag_count as u32).to_be_bytes());
    let trc_offset = offsets.last().copied().unwrap_or(0);
    let trc_size = tags.last().map_or(0, |t| t.1.len());
    let entries: Vec<(&[u8; 4], usize, usize)> = tags
        .iter()
        .zip(&offsets)
        .map(|((sig, data), &off)| (*sig, off, data.len()))
        .chain([(b"gTRC", trc_offset, trc_size), (b"bTRC", trc_offset, trc_size)])
        .collect();
    for (i, (sig, off, size)) in entries.iter().enumerate() {
        let at = 132 + i * 12;
        put(at, *sig);
        put(at + 4, &(*off as u32).to_be_bytes());
        put(at + 8, &(*size as u32).to_be_bytes());
    }
    for ((_, data), &off) in tags.iter().zip(&offsets) {
        put(off, data);
    }
    p
}

/// Removes the JavaScript name tree and every entry whose value is a JavaScript action
/// (`/OpenAction`, `/A`, `/AA` triggers on the catalog, fields and annotations). Returns whether
/// anything was removed. Orphaned action objects are pruned by [`save`].
fn strip_javascript(doc: &mut Document) -> bool {
    let js_objects: BTreeSet<ObjectId> = doc
        .objects
        .iter()
        .filter(|(_, o)| dict_of(doc, o).is_some_and(|d| name_of(doc, d, b"S") == Some(&b"JavaScript"[..]) || d.has(b"JS")))
        .map(|(id, _)| *id)
        .collect();
    fn is_js(doc: &Document, o: &Object, js_objects: &BTreeSet<ObjectId>) -> bool {
        match o {
            Object::Reference(id) => js_objects.contains(id),
            Object::Dictionary(d) => name_of(doc, d, b"S") == Some(&b"JavaScript"[..]) || d.has(b"JS"),
            _ => false,
        }
    }
    fn strip_dict(doc: &Document, d: &mut Dictionary, js_objects: &BTreeSet<ObjectId>, depth: usize) -> bool {
        if depth > 20 {
            return false;
        }
        let mut removed = d.remove(b"JavaScript").is_some();
        let keys: Vec<Vec<u8>> = d.iter().map(|(k, _)| k.clone()).collect();
        for key in keys {
            let drop = d.get(&key).map(|v| is_js(doc, v, js_objects)).unwrap_or(false);
            if drop {
                d.remove(&key);
                removed = true;
                continue;
            }
            // Inline sub-dictionaries (e.g. an inline /AA or /Names) get the same treatment.
            if let Ok(Object::Dictionary(sub)) = d.get_mut(&key) {
                removed |= strip_dict(doc, sub, js_objects, depth + 1);
            }
        }
        removed
    }
    // Snapshot for lookups while mutating (action dicts are small; the whole doc is already in memory).
    let snapshot = doc.clone();
    let mut removed = false;
    for obj in doc.objects.values_mut() {
        match obj {
            Object::Dictionary(d) => removed |= strip_dict(&snapshot, d, &js_objects, 0),
            Object::Stream(s) => removed |= strip_dict(&snapshot, &mut s.dict, &js_objects, 0),
            _ => {}
        }
    }
    removed
}

/// Converts towards PDF/A-2b as far as document-level packaging goes (see the module note for what
/// this does *not* do — notably font embedding and colour conversion). The returned report describes
/// the output. The `pdfaid` identification is claimed only when the converted file passes every
/// blocking check in [`pdfa_report`]; otherwise the XMP is written without a claim and the report
/// lists the blockers (unembedded fonts, embedded files, …). JavaScript is removed, not kept.
/// Encrypted input is refused: remove the password first (e.g. via `pdf::unlock`).
pub fn convert_pdfa(bytes: &[u8], title: &str, author: &str) -> Result<(Vec<u8>, PdfAReport), String> {
    let raw = Document::load_mem(bytes).map_err(|e| format!("Not a readable PDF: {e}"))?;
    if raw.is_encrypted() || raw.trailer.has(b"Encrypt") {
        return Err("Encrypted PDF: remove password first, then convert to PDF/A".into());
    }
    let mut doc = load(bytes)?;

    let existing_xmp = catalog(&doc)
        .and_then(|cat| match cat.get(b"Metadata").ok().map(|o| deref(&doc, o).clone()) {
            Some(Object::Stream(s)) => Some(String::from_utf8_lossy(&s.decompressed_content_with_limit(crate::pdf_text::MAX_CONTENT).unwrap_or_default()).into_owned()),
            _ => None,
        })
        .unwrap_or_default();
    let pick = |given: &str, info_key: &[u8], xmp: Option<String>| -> String {
        let given = given.trim();
        if !given.is_empty() {
            given.to_string()
        } else {
            info_string(&doc, info_key).or(xmp).unwrap_or_default()
        }
    };
    let now_pdf = pdf_date();
    let now_iso = pdf_date_to_iso(&now_pdf).unwrap_or_default();
    let create_iso = info_string(&doc, b"CreationDate").and_then(|d| pdf_date_to_iso(&d)).unwrap_or_else(|| now_iso.clone());
    let fields = XmpFields {
        title: pick(title, b"Title", xmp_list_first(&existing_xmp, "dc:title")),
        author: pick(author, b"Author", xmp_list_first(&existing_xmp, "dc:creator")),
        subject: info_string(&doc, b"Subject").unwrap_or_default(),
        keywords: info_string(&doc, b"Keywords").unwrap_or_default(),
        creator_tool: info_string(&doc, b"Creator").unwrap_or_else(|| "Voffice".into()),
        create_date: create_iso,
        modify_date: now_iso,
    };

    let js_removed = strip_javascript(&mut doc);

    let root = doc.trailer.get(b"Root").and_then(|o| o.as_reference()).map_err(|_| "The file has no catalog".to_string())?;
    let has_struct = catalog(&doc).is_some_and(|c| c.has(b"StructTreeRoot"));
    let has_intent = catalog(&doc).is_some_and(|c| match c.get(b"OutputIntents").ok().map(|o| deref(&doc, o).clone()) {
        Some(Object::Array(a)) => a.iter().any(|i| dict_of(&doc, i).is_some_and(|d| matches!(d.get(b"DestOutputProfile").ok().map(|o| deref(&doc, o)), Some(Object::Stream(_))))),
        _ => false,
    });

    // Output intent: keep an existing profile-bearing intent (it may be a deliberate print intent);
    // otherwise add the sRGB one.
    if !has_intent {
        let icc = srgb_icc_profile();
        let mut profile_dict = Dictionary::new();
        profile_dict.set("N", Object::Integer(3));
        profile_dict.set("Alternate", Object::Name(b"DeviceRGB".to_vec()));
        let mut profile = Stream::new(profile_dict, icc);
        profile.allows_compression = false;
        let profile_id = doc.add_object(profile);
        let intent = dictionary! {
            "Type" => "OutputIntent",
            "S" => "GTS_PDFA1",
            "OutputConditionIdentifier" => Object::string_literal("sRGB IEC61966-2.1"),
            "Info" => Object::string_literal("sRGB IEC61966-2.1"),
            "RegistryName" => Object::string_literal("http://www.color.org"),
            "DestOutputProfile" => Object::Reference(profile_id),
        };
        if let Ok(Object::Dictionary(cat)) = doc.get_object_mut(root) {
            cat.set("OutputIntents", Object::Array(vec![Object::Dictionary(intent)]));
        }
    }

    // MarkInfo: claim tagging only when a structure tree actually exists; never fake it.
    let mark_info = dictionary! { "Marked" => Object::Boolean(has_struct) };
    if let Ok(Object::Dictionary(cat)) = doc.get_object_mut(root) {
        cat.set("MarkInfo", Object::Dictionary(mark_info));
        cat.remove(b"Version"); // the header governs; set below
        // /Lang is left as the document has it — inventing a language would be a false claim too.
    }
    doc.version = "1.7".into();

    // Document info, synchronised with the XMP written below.
    let mut info = match doc.trailer.get(b"Info").map(|o| deref(&doc, o).clone()) {
        Ok(Object::Dictionary(d)) => d,
        _ => Dictionary::new(),
    };
    for (key, value) in [("Title", &fields.title), ("Author", &fields.author)] {
        if value.is_empty() {
            info.remove(key.as_bytes());
        } else {
            info.set(key, pdf_text(value));
        }
    }
    info.set("Producer", pdf_text("Voffice"));
    if !info.has(b"Creator") {
        info.set("Creator", pdf_text(&fields.creator_tool));
    }
    if !info.has(b"CreationDate") {
        info.set("CreationDate", Object::string_literal(now_pdf.clone()));
    }
    info.set("ModDate", Object::string_literal(now_pdf));
    let info_id = doc.add_object(Object::Dictionary(info));
    doc.trailer.set("Info", Object::Reference(info_id));

    // File identifier, required by PDF/A.
    if !doc.trailer.has(b"ID") {
        let mut h: u64 = 0xcbf29ce484222325 ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
        let mut id = Vec::with_capacity(16);
        for &b in bytes.iter().step_by((bytes.len() / 4096).max(1)) {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        for round in 0..2u64 {
            h = (h ^ round ^ bytes.len() as u64).wrapping_mul(0x100000001b3);
            id.extend(h.to_le_bytes());
        }
        let entry = Object::String(id, lopdf::StringFormat::Hexadecimal);
        doc.trailer.set("ID", Object::Array(vec![entry.clone(), entry]));
    }

    // First pass without a pdfaid claim; only if the saved output passes every blocking check do we
    // rewrite the metadata stream claiming PDF/A-2b. That way the claim describes the actual bytes.
    let write_xmp = |doc: &mut Document, claim: bool| {
        let dict = dictionary! { "Type" => "Metadata", "Subtype" => "XML" };
        let mut stream = Stream::new(dict, build_xmp(&fields, claim).into_bytes());
        stream.allows_compression = false; // PDF/A: the metadata stream shall not be filtered
        let id = doc.add_object(stream);
        if let Ok(Object::Dictionary(cat)) = doc.get_object_mut(root) {
            cat.set("Metadata", Object::Reference(id));
        }
    };
    write_xmp(&mut doc, false);
    let mut out = save(doc)?;
    let first = analyze(&out)?;
    let mut report = first.report;
    if first.blocking.is_empty() {
        let mut doc = load(&out)?;
        let root = doc.trailer.get(b"Root").and_then(|o| o.as_reference()).map_err(|_| "The file has no catalog".to_string())?;
        let dict = dictionary! { "Type" => "Metadata", "Subtype" => "XML" };
        let mut stream = Stream::new(dict, build_xmp(&fields, true).into_bytes());
        stream.allows_compression = false;
        let id = doc.add_object(stream);
        if let Ok(Object::Dictionary(cat)) = doc.get_object_mut(root) {
            cat.set("Metadata", Object::Reference(id));
        }
        out = save(doc)?;
        report = analyze(&out)?.report;
    } else {
        report.issues.push("pdfaid identification not claimed: blocking issues remain (see above)".into());
    }
    if js_removed {
        report.issues.push("JavaScript removed during conversion".into());
    }
    Ok((out, report))
}
