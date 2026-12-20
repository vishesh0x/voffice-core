//! PowerPoint package variants (.pptx, .pptm, .potx, .potm, .ppsx, .ppsm): the main part's content type,
//! retargeting `[Content_Types].xml` and dropping the VBA project when saving without macros.

use crate::xml::{esc, parse};

/// A PowerPoint package kind, by file extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    /// Presentation.
    Pptx,
    /// Macro-enabled presentation.
    Pptm,
    /// Template.
    Potx,
    /// Macro-enabled template.
    Potm,
    /// Slide show (opens in presenting mode).
    Ppsx,
    /// Macro-enabled slide show.
    Ppsm,
}

/// Every variant.
pub const VARIANTS: [Variant; 6] = [Variant::Pptx, Variant::Pptm, Variant::Potx, Variant::Potm, Variant::Ppsx, Variant::Ppsm];

/// Content type of the VBA project part.
pub const VBA_CONTENT_TYPE: &str = "application/vnd.ms-office.vbaProject";

const PRESENTATION_PART: &str = "/ppt/presentation.xml";

impl Variant {
    /// The variant for a file extension ("pptm", ".PPTM"); `None` for other extensions.
    pub fn from_ext(ext: &str) -> Option<Variant> {
        let e = ext.trim_start_matches('.').to_ascii_lowercase();
        VARIANTS.into_iter().find(|v| v.ext() == e)
    }

    /// The file extension, without the dot.
    pub fn ext(self) -> &'static str {
        match self {
            Variant::Pptx => "pptx",
            Variant::Pptm => "pptm",
            Variant::Potx => "potx",
            Variant::Potm => "potm",
            Variant::Ppsx => "ppsx",
            Variant::Ppsm => "ppsm",
        }
    }

    /// Content type of /ppt/presentation.xml for this variant.
    pub fn main_content_type(self) -> &'static str {
        match self {
            Variant::Pptx => "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml",
            Variant::Ppsx => "application/vnd.openxmlformats-officedocument.presentationml.slideshow.main+xml",
            Variant::Potx => "application/vnd.openxmlformats-officedocument.presentationml.template.main+xml",
            Variant::Pptm => "application/vnd.ms-powerpoint.presentation.macroEnabled.main+xml",
            Variant::Ppsm => "application/vnd.ms-powerpoint.slideshow.macroEnabled.main+xml",
            Variant::Potm => "application/vnd.ms-powerpoint.template.macroEnabled.main+xml",
        }
    }

    /// Whether the variant may carry a VBA project.
    pub fn has_macros(self) -> bool {
        matches!(self, Variant::Pptm | Variant::Potm | Variant::Ppsm)
    }
}

/// Byte ranges of every `<{name} .../>` (or `<{name} ...>...</{name}>`) element in `s`.
fn elements(s: &str, name: &str) -> Vec<(usize, usize)> {
    let open = format!("<{name}");
    let close = format!("</{name}>");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = s[from..].find(&open).map(|i| i + from) {
        from = i + open.len();
        if !matches!(s.as_bytes().get(from), Some(b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>')) {
            continue;
        }
        let Some(gt) = s[i..].find('>').map(|g| g + i + 1) else { break };
        let end = if s.as_bytes()[gt - 2] == b'/' { gt } else { s[gt..].find(&close).map_or(gt, |c| gt + c + close.len()) };
        out.push((i, end));
        from = end;
    }
    out
}

/// The attributes of the element in `s[range]`.
fn attrs(s: &str, (a, b): (usize, usize)) -> Vec<(String, String)> {
    parse(&s.as_bytes()[a..b]).map(|n| n.attrs).unwrap_or_default()
}

fn get<'a>(attrs: &'a [(String, String)], k: &str) -> Option<&'a str> {
    attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

fn is_vba(ct: Option<&str>) -> bool {
    ct.is_some_and(|c| c.starts_with(VBA_CONTENT_TYPE))
}

fn is_main(attrs: &[(String, String)]) -> bool {
    get(attrs, "PartName").is_some_and(|p| p.eq_ignore_ascii_case(PRESENTATION_PART))
}

/// Part names of the VBA project and its signatures in `[Content_Types].xml` (types starting with
/// `application/vnd.ms-office.vbaProject`). A `Default` entry for that type stands for the conventional
/// `/ppt/vbaProject.bin`. The caller drops these parts and their relationships when saving without macros.
pub fn macro_parts(ct_xml: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in elements(ct_xml, "Override") {
        let a = attrs(ct_xml, r);
        if is_vba(get(&a, "ContentType")) {
            out.extend(get(&a, "PartName").map(str::to_string));
        }
    }
    let has_default = elements(ct_xml, "Default").into_iter().any(|r| is_vba(get(&attrs(ct_xml, r), "ContentType")));
    if has_default && !out.iter().any(|p| p.eq_ignore_ascii_case("/ppt/vbaProject.bin")) {
        out.push("/ppt/vbaProject.bin".into());
    }
    out
}

/// Rewrites `[Content_Types].xml` for `v`: the Override of /ppt/presentation.xml gets the variant's content type
/// (added when missing) and, for a variant without macros, the VBA Override and Default entries are dropped.
pub fn retarget_content_types(ct_xml: &str, v: Variant) -> String {
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut found = false;
    for r in elements(ct_xml, "Override") {
        let a = attrs(ct_xml, r);
        if is_main(&a) {
            found = true;
            let part = get(&a, "PartName").unwrap_or(PRESENTATION_PART);
            edits.push((r.0, r.1, format!(r#"<Override PartName="{}" ContentType="{}"/>"#, esc(part), v.main_content_type())));
        } else if !v.has_macros() && is_vba(get(&a, "ContentType")) {
            edits.push((r.0, r.1, String::new()));
        }
    }
    if !v.has_macros() {
        for r in elements(ct_xml, "Default") {
            if is_vba(get(&attrs(ct_xml, r), "ContentType")) {
                edits.push((r.0, r.1, String::new()));
            }
        }
    }
    if !found {
        if let Some(at) = ct_xml.rfind("</Types>") {
            edits.push((at, at, format!(r#"<Override PartName="{PRESENTATION_PART}" ContentType="{}"/>"#, v.main_content_type())));
        }
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = ct_xml.to_string();
    for (a, b, t) in edits {
        out.replace_range(a..b, &t);
    }
    out
}

/// The variant a `[Content_Types].xml` describes, from the content type of /ppt/presentation.xml
/// (`Pptx` when it is missing or unknown).
pub fn variant_of(ct_xml: &[u8]) -> Variant {
    let ct = parse(ct_xml)
        .ok()
        .and_then(|n| n.children.into_iter().find(|c| c.name == "Override" && is_main(&c.attrs)))
        .and_then(|c| c.attr("ContentType").map(str::to_string))
        .unwrap_or_default();
    VARIANTS.into_iter().find(|v| v.main_content_type() == ct).unwrap_or(Variant::Pptx)
}

/// Removes the Relationship whose Type ends in `/vbaProject` from presentation.xml.rels.
pub fn drop_vba_rel(pres_rels_xml: &str) -> String {
    let mut out = pres_rels_xml.to_string();
    for r in elements(pres_rels_xml, "Relationship").into_iter().rev() {
        if get(&attrs(pres_rels_xml, r), "Type").is_some_and(|t| t.ends_with("/vbaProject")) {
            out.replace_range(r.0..r.1, "");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PPTM_CT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.ms-powerpoint.presentation.macroEnabled.main+xml"/><Override PartName="/ppt/vbaProjectSignature.bin" ContentType="application/vnd.ms-office.vbaProjectSignature"/><Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/></Types>"#;

    #[test]
    fn extensions_and_flags() {
        for v in VARIANTS {
            assert_eq!(Variant::from_ext(v.ext()), Some(v));
            assert_eq!(v.has_macros(), v.ext().ends_with('m'));
            assert_eq!(v.has_macros(), v.main_content_type().contains("macroEnabled"));
        }
        assert_eq!(Variant::from_ext(".PPSM"), Some(Variant::Ppsm));
        assert_eq!(Variant::from_ext("ppt"), None);
        assert_eq!(Variant::from_ext("docx"), None);
    }

    #[test]
    fn retargets_all_six_variants() {
        for v in VARIANTS {
            let out = retarget_content_types(PPTM_CT, v);
            assert!(parse(out.as_bytes()).is_ok());
            assert_eq!(variant_of(out.as_bytes()), v);
            assert!(out.contains("/ppt/slides/slide1.xml") && out.contains(r#"Extension="xml""#));
            assert_eq!(out.contains("vbaProject"), v.has_macros(), "{v:?}");
            assert_eq!(macro_parts(&out).is_empty(), !v.has_macros());
            // Retargeting is idempotent.
            assert_eq!(retarget_content_types(&out, v), out);
        }
    }

    #[test]
    fn adds_missing_main_override() {
        let ct = r#"<Types xmlns="x"><Default Extension="xml" ContentType="application/xml"/></Types>"#;
        let out = retarget_content_types(ct, Variant::Potx);
        assert_eq!(variant_of(out.as_bytes()), Variant::Potx);
        assert_eq!(variant_of(ct.as_bytes()), Variant::Pptx);
        assert_eq!(variant_of(b"garbage"), Variant::Pptx);
    }

    #[test]
    fn detects_macro_parts() {
        assert_eq!(macro_parts(PPTM_CT), vec!["/ppt/vbaProjectSignature.bin".to_string(), "/ppt/vbaProject.bin".to_string()]);
        let explicit = r#"<Types><Override PartName="/ppt/vbaProject.bin" ContentType="application/vnd.ms-office.vbaProject"/></Types>"#;
        assert_eq!(macro_parts(explicit), vec!["/ppt/vbaProject.bin".to_string()]);
        assert!(macro_parts(&retarget_content_types(PPTM_CT, Variant::Pptx)).is_empty());
        assert_eq!(variant_of(PPTM_CT.as_bytes()), Variant::Pptm);
    }

    #[test]
    fn drops_vba_relationship() {
        let rels = r#"<Relationships xmlns="r"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/><Relationship Id="rId9" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>"#;
        let out = drop_vba_rel(rels);
        assert!(!out.contains("vbaProject") && out.contains(r#"Id="rId1""#));
        assert!(parse(out.as_bytes()).is_ok());
        assert_eq!(drop_vba_rel(&out), out);
    }
}
