//! Writing the document model as a .docx package.
use super::*;
use crate::doc::hf;
use crate::doc::geo::{Art, Float};

// ------------------------------------------------------------------ writing

pub(super) fn std_id(s: PStyle) -> &'static str {
    match s {
        PStyle::Body => "Normal",
        PStyle::Title => "Title",
        PStyle::H1 => "Heading1",
        PStyle::H2 => "Heading2",
        PStyle::H3 => "Heading3",
        PStyle::Subtitle => "Subtitle",
        PStyle::H4 => "Heading4",
        PStyle::H5 => "Heading5",
        PStyle::H6 => "Heading6",
        PStyle::Code => "HTMLPreformatted",
        PStyle::Quote => "Quote",
        PStyle::Bullet | PStyle::Number => "ListParagraph",
    }
}

pub(super) fn std_name(id: &str) -> &'static str {
    match id {
        "Title" => "Title",
        "Heading1" => "heading 1",
        "Heading2" => "heading 2",
        "Heading3" => "heading 3",
        "Subtitle" => "Subtitle",
        "Heading4" => "heading 4",
        "Heading5" => "heading 5",
        "Heading6" => "heading 6",
        "HTMLPreformatted" => "HTML Preformatted",
        "Quote" => "Quote",
        "ListParagraph" => "List Paragraph",
        "Caption" => "Caption",
        _ => "Normal",
    }
}

/// A custom style's id in the file (the model keeps it under `VofficeCustom:`).
pub(super) fn custom_id(id: &str) -> String {
    let rest = id.strip_prefix(CUSTOM_PREFIX).unwrap_or(id);
    format!("VofficeCustom_{}", rest.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect::<String>())
}

/// The id of the style for a kind of text: that of the file, where its style of this name has another id.
fn file_id(l: &Looks, s: PStyle) -> &str {
    let id = std_id(s);
    if s == PStyle::Body || l.name(id).is_some_and(|n| n.eq_ignore_ascii_case(std_name(id))) {
        return id;
    }
    l.names.iter().find(|(k, n)| n.eq_ignore_ascii_case(std_name(id)) && l.id(k).is_some()).map_or(id, |(k, _)| k)
}

/// The style a paragraph is saved with: the file's own style while it still has that look, else the
/// standard one for its app style.
pub(super) fn style_id_for(m: &Doc, p: &Para) -> String {
    if let Some(own) = &p.style_id {
        if own.starts_with(CUSTOM_PREFIX) {
            return custom_id(own);
        }
        if own == CAPTION_ID {
            return "Caption".to_string();
        }
    }
    let std = std_id(p.style);
    let Some(own) = p.style_id.as_ref().filter(|s| m.looks.id(s).is_some()) else {
        return file_id(&m.looks, p.style).to_string();
    };
    if PStyle::ALL.iter().any(|&s| std_id(s) == own) {
        return if own == std { std } else { file_id(&m.looks, p.style) }.to_string();
    }
    // The name of a style of the file says the kind, whatever its id is.
    if m.looks.name(own).and_then(|n| kind_of(own, n)) == Some(p.style) {
        return own.clone();
    }
    // Body text keeps the file's own style; headings, titles, quotes and lists get the standard id as a
    // prefix ("Heading1_P2"), so the exact look is kept and Word / this app still read the kind.
    if p.style == PStyle::Body {
        own.clone()
    } else {
        format!("{std}_{own}")
    }
}

/// One paragraph style with every property of its look written out.
pub(super) fn style_xml(id: &str, name: &str, l: &Look, default: bool) -> String {
    let mut sb = format!(
        "<w:style w:type=\"paragraph\"{} w:styleId=\"{}\"><w:name w:val=\"{}\"/>",
        if default { " w:default=\"1\"" } else { "" },
        esc(id),
        esc(name)
    );
    if !default {
        sb.push_str("<w:basedOn w:val=\"Normal\"/>");
    }
    sb.push_str("<w:qFormat/><w:pPr>");
    // Pagination first, in the order of the schema; widow control off is left out, as before (Word then uses its default).
    if l.keep_next {
        sb.push_str("<w:keepNext/>");
    }
    if l.keep_lines {
        sb.push_str("<w:keepLines/>");
    }
    sb.push_str(&text_frame_xml(l.geo.as_deref().unwrap_or(&Default::default())));
    if l.widow {
        sb.push_str("<w:widowControl/>");
    } else if default {
        // Word has it on where a file says nothing.
        sb.push_str("<w:widowControl w:val=\"0\"/>");
    }
    if l.no_line_numbers {
        sb.push_str("<w:suppressLineNumbers/>");
    }
    let none = crate::doc::geo::Geo::default();
    let g = l.geo.as_deref().unwrap_or(&none);
    let c = l.complex();
    if l.rule_below != 0 && g.rules.iter().all(Option::is_none) {
        sb.push_str(&format!("<w:pBdr><w:bottom w:val=\"single\" w:sz=\"8\" w:space=\"4\" w:color=\"{}\"/></w:pBdr>", hex(l.rule_below)));
    }
    sb.push_str(&frame_xml(g));
    if let Some(v) = g.rtl {
        sb.push_str(if v { "<w:bidi/>" } else { "<w:bidi w:val=\"0\"/>" });
    }
    sb.push_str(&format!("<w:spacing w:before=\"{}\" w:after=\"{}\"{}/>", round(l.before * 20.0), round(l.after * 20.0), line_attrs(g.line, Some(l.line))));
    sb.push_str(&ind_xml(g.left, g.right, g.first));
    if l.contextual {
        sb.push_str("<w:contextualSpacing/>");
    }
    match l.align {
        1 => sb.push_str("<w:jc w:val=\"center\"/>"),
        2 => sb.push_str("<w:jc w:val=\"right\"/>"),
        3 => sb.push_str("<w:jc w:val=\"both\"/>"),
        _ => {}
    }
    sb.push_str(&format!(
        "</w:pPr><w:rPr><w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\" w:cs=\"{1}\"/>",
        esc(&l.font),
        esc(&c.font)
    ));
    sb.push_str(if l.bold { "<w:b/>" } else { "<w:b w:val=\"0\"/>" });
    if c.bold || g.complex.is_some() && l.bold {
        sb.push_str(if c.bold { "<w:bCs/>" } else { "<w:bCs w:val=\"0\"/>" });
    }
    sb.push_str(if l.italic { "<w:i/>" } else { "<w:i w:val=\"0\"/>" });
    if c.italic || g.complex.is_some() && l.italic {
        sb.push_str(if c.italic { "<w:iCs/>" } else { "<w:iCs w:val=\"0\"/>" });
    }
    sb.push_str(&format!(
        "<w:color w:val=\"{}\"/><w:kern w:val=\"{}\"/><w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/></w:rPr></w:style>",
        if l.color != 0 { hex(l.color) } else { "auto".to_string() },
        // Letter pairs move closer in every document of the app, and in a Word file only where it says so.
        if g.kern == Some(false) { 0 } else { 2 },
        round(l.size_pt * 2.0),
        round(c.size_pt * 2.0)
    ));
    sb
}

/// A style based on Normal (`base`), with the pagination that Normal turns on and this style turns off written as off.
pub(super) fn style_xml_over(base: &Look, id: &str, name: &str, l: &Look) -> String {
    let sb = style_xml(id, name, l, false);
    let tags = [("keepNext", l.keep_next, base.keep_next), ("keepLines", l.keep_lines, base.keep_lines), ("widowControl", l.widow, base.widow)];
    if !tags.iter().any(|(_, on, base_on)| *base_on && !*on) {
        return sb;
    }
    let mut on = String::new();
    let mut all = String::new();
    for (tag, own, base_on) in tags {
        if own {
            on.push_str(&format!("<w:{tag}/>"));
            all.push_str(&format!("<w:{tag}/>"));
        } else if base_on {
            all.push_str(&format!("<w:{tag} w:val=\"0\"/>"));
        }
    }
    sb.replacen(&format!("<w:qFormat/><w:pPr>{on}"), &format!("<w:qFormat/><w:pPr>{all}"), 1)
}

pub(super) fn styles_xml(m: &Doc) -> String {
    let lk = &m.looks;
    let body = lk.body();
    let mut sb = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    );
    sb.push_str(&format!(
        "<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\" w:cs=\"{0}\"/><w:sz w:val=\"{1}\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr/></w:pPrDefault></w:docDefaults>",
        esc(&body.font),
        round(body.size_pt * 2.0)
    ));
    let mut written: HashSet<String> = HashSet::new();
    // The standard styles, in the Kotlin writer's order (ListParagraph once, with the bullet look).
    for s in [
        PStyle::Body,
        PStyle::Title,
        PStyle::H1,
        PStyle::H2,
        PStyle::H3,
        PStyle::Subtitle,
        PStyle::H4,
        PStyle::H5,
        PStyle::H6,
        PStyle::Code,
        PStyle::Quote,
        PStyle::Bullet,
        PStyle::Number,
    ] {
        let id = file_id(lk, s);
        if written.insert(id.to_string()) {
            let look = Some(id).filter(|i| *i != std_id(s)).and_then(|i| lk.id(i)).or_else(|| lk.style(s)).cloned().unwrap_or_else(|| body.clone());
            sb.push_str(&if id == "Normal" { style_xml(id, std_name(id), &look, true) } else { style_xml_over(&body, id, std_name(std_id(s)), &look) });
        }
    }
    // Custom styles and the caption style, with their looks.
    for (id, l) in &lk.by_id {
        if id.starts_with(CUSTOM_PREFIX) && written.insert(custom_id(id)) {
            sb.push_str(&style_xml_over(&body, &custom_id(id), id.strip_prefix(CUSTOM_PREFIX).unwrap_or(id), l));
        }
    }
    let stories = || m.paras.iter().chain(m.hf_bodies.iter().flat_map(|b| &b.paras));
    let all_paras: Vec<&Para> = stories()
        .chain(stories().flat_map(cell_stories))
        .collect();
    if all_paras.iter().any(|p| p.style_id.as_deref() == Some(CAPTION_ID)) && written.insert("Caption".to_string()) {
        let look = lk.id(CAPTION_ID).cloned().unwrap_or(Look { size_pt: 10.0, italic: true, align: 1, ..body.clone() });
        sb.push_str(&style_xml_over(&body, "Caption", "Caption", &look));
    }
    // The file's own styles that paragraphs still use (Subtitle, Intense Quote...), with their looks.
    for p in &all_paras {
        let Some(own) = &p.style_id else { continue };
        let Some(l) = lk.id(own) else { continue };
        let id = style_id_for(m, p);
        if written.insert(id.clone()) {
            let name = if id == *own {
                lk.name(own).unwrap_or(own).to_string()
            } else {
                format!("{} ({})", std_name(std_id(p.style)), own)
            };
            sb.push_str(&style_xml_over(&body, &id, &name, l));
        }
    }
    // The character styles that text uses.
    for st in all_paras.iter().flat_map(|p| &p.runs).filter_map(|r| r.more.as_ref()?.style.as_ref()) {
        if !written.contains(&st.id) {
            for (id, xml) in &st.xml {
                if written.insert(id.clone()) {
                    sb.push_str(xml);
                }
            }
        }
    }
    sb.push_str("</w:styles>");
    sb
}

/// The kinds of `Run::u_style` in Word's names.
pub(super) fn run_xml(r: &Run) -> String {
    if let Some(m) = r.math.as_ref().filter(|m| m.text == r.text) {
        return m.xml.clone();
    }
    // The field of an OpenDocument file has other XML.
    if let Some(f) = r.field.as_ref().filter(|f| f.text == r.text && f.xml.starts_with("<w:")) {
        return f.xml.clone();
    }
    let mut pr = String::new();
    // A character style gives its format, so the text says only where it differs.
    let more = r.more.as_deref();
    let style = more.and_then(|m| m.style.as_deref());
    let plain = Run::default();
    let s = style.map_or(&plain, |s| &s.fmt);
    if let Some(s) = style {
        pr.push_str(&format!("<w:rStyle w:val=\"{}\"/>", esc(&s.id)));
    }
    if let Some(f) = r.font.as_ref().filter(|_| r.font != s.font) {
        let asian = if crate::doc::geo::has_asian(&r.text) { format!(" w:eastAsia=\"{}\"", esc(f)) } else { String::new() };
        pr.push_str(&format!("<w:rFonts w:ascii=\"{0}\" w:hAnsi=\"{0}\" w:cs=\"{0}\"{asian}/>", esc(f)));
    }
    // Letters of complex scripts take the settings of their own.
    let complex = crate::doc::geo::scripts(&r.text).iter().any(|p| p.1);
    let mut flag = |tag: &str, on: bool, given: bool, off: bool| {
        if on != given || off {
            pr.push_str(&format!("<w:{tag}{}/>", if on { "" } else { " w:val=\"0\"" }));
        }
        if complex && matches!(tag, "b" | "i") && (on || given || off) {
            pr.push_str(&format!("<w:{tag}Cs{}/>", if on { "" } else { " w:val=\"0\"" }));
        }
    };
    flag("b", r.b, s.b, !r.b && r.off & Run::NOT_BOLD != 0);
    flag("i", r.i, s.i, !r.i && r.off & Run::NOT_ITALIC != 0);
    flag("caps", r.caps, s.caps, false);
    flag("smallCaps", r.small_caps, s.small_caps, false);
    flag("strike", r.strike && !r.double_strike, s.strike, false);
    flag("dstrike", r.double_strike, s.double_strike, false);
    flag("vanish", r.hidden, s.hidden, false);
    if r.color != s.color || r.color == 0 && r.off & Run::NOT_COLOR != 0 {
        pr.push_str(&format!("<w:color w:val=\"{}\"/>", if r.color == 0 { "auto".into() } else { hex(r.color) }));
    }
    if r.spacing != s.spacing {
        pr.push_str(&format!("<w:spacing w:val=\"{}\"/>", round(r.spacing * 20.0)));
    }
    if r.size > 0.0 && r.size != s.size {
        pr.push_str(&format!("<w:sz w:val=\"{0}\"/><w:szCs w:val=\"{0}\"/>", (r.size * 2.0) as i32));
    }
    if (r.u, r.u_style) != (s.u, s.u_style) {
        pr.push_str(&format!("<w:u w:val=\"{}\"/>", if r.u { ["single", "double", "dotted", "wave", "dash"][r.u_style.clamp(0, 4) as usize] } else { "none" }));
    }
    if r.hl != s.hl {
        pr.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", if r.hl == 0 { "auto".into() } else { hex(r.hl) }));
    }
    if r.va != s.va {
        pr.push_str(&format!("<w:vertAlign w:val=\"{}\"/>", ["baseline", "superscript", "subscript"][r.va.clamp(0, 2) as usize]));
    }
    if let Some(m) = more {
        pr.push_str(&m.xml);
    }
    let mut body = String::new();
    let parts: Vec<&str> = r.text.split('\n').collect();
    for (k, line) in parts.iter().enumerate() {
        for (t, seg) in line.split('\t').enumerate() {
            if t > 0 {
                body.push_str("<w:tab/>");
            }
            if !seg.is_empty() {
                body.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", esc(seg)));
            }
        }
        if k + 1 < parts.len() {
            body.push_str("<w:br/>");
        }
    }
    format!("<w:r><w:rPr>{pr}</w:rPr>{body}</w:r>")
}

/// A run whose footnote marks (¹, ²...) of notes 1..`notes` become footnote references, and its endnote marks (ⁱ, ⁱⁱ...) of
/// endnotes 1..`end_count` endnote references.
pub(super) fn marked_runs_xml(r: &Run, notes_count: usize, end_count: usize) -> String {
    endnotes::split_for_file(&r.text, notes_count, end_count)
        .iter()
        .map(|(t, n)| match n {
            NoteRef::Foot(n) => format!("<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteReference w:id=\"{n}\"/></w:r>"),
            NoteRef::End(n) => end_ref_xml(*n),
            NoteRef::Text if t.is_empty() => String::new(),
            NoteRef::Text => run_xml(&Run { text: t.clone(), ..r.clone() }),
        })
        .collect()
}

/// The reference to endnote `n` in the text.
fn end_ref_xml(n: usize) -> String {
    format!("<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:endnoteReference w:id=\"{n}\"/></w:r>")
}

/// The reference to note `n` (from 1) with the mark that a person gave it.
fn own_mark(xml: String, kept: &[Option<std::sync::Arc<crate::doc::notes_kept::NoteBody>>], n: usize) -> String {
    match kept.get(n.wrapping_sub(1)).and_then(|b| b.as_deref()).filter(|b| !b.mark.is_empty()) {
        Some(b) => xml.replace("Reference w:id", "Reference w:customMarkFollows=\"1\" w:id").replace("</w:r>", &format!("<w:t>{}</w:t></w:r>", esc(&b.mark))),
        None => xml,
    }
}

/// The notes of one kind (`footnote` or `endnote`): each as the file had it while its text is the same, and the links that they use.
fn notes_xml(kind: &str, texts: &[String], kept: &[Option<std::sync::Arc<crate::doc::notes_kept::NoteBody>>]) -> (String, Vec<(String, String)>) {
    let mut links: Vec<(String, String)> = Vec::new();
    let mut f = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:{kind}s xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"{}>\
         <w:{kind} w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:{kind}>\
         <w:{kind} w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{kind}>",
        if kept.iter().flatten().all(|b| b.xml.is_empty()) {
            ""
        } else {
            " xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" \
             xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" mc:Ignorable=\"w14\""
        }
    );
    for (k, t) in texts.iter().enumerate() {
        f.push_str(&format!("<w:{kind} w:id=\"{}\">", k + 1));
        if let Some(b) = kept.get(k).and_then(|b| b.as_deref()).filter(|b| !b.xml.is_empty()) {
            let mut x = b.xml.clone();
            for (i, (id, to)) in b.links.iter().enumerate() {
                let new = format!("rIdN{}_{i}", k + 1);
                x = x.replace(&format!("r:id=\"{}\"", esc(id)), &format!("r:id=\"{new}\""));
                links.push((new, to.clone()));
            }
            f.push_str(&x);
        } else {
            f.push_str(&format!(
                "<w:p><w:pPr><w:spacing w:after=\"0\"/></w:pPr><w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:{kind}Ref/></w:r><w:r><w:t xml:space=\"preserve\"> {}</w:t></w:r></w:p>",
                esc(t)
            ));
        }
        f.push_str(&format!("</w:{kind}>"));
    }
    f.push_str(&format!("</w:{kind}s>"));
    (f, links)
}

/// A run whose «Field» placeholders are written as MERGEFIELD fields (showing «Field», as Word does).
pub(super) fn field_runs_xml(r: &Run) -> String {
    if !r.text.contains('«') || r.math.as_ref().is_some_and(|m| m.text == r.text) {
        return run_xml(r);
    }
    // MailMerge.FIELD = «([^«»\n]{1,64})»
    let mut matches: Vec<(usize, usize, String)> = Vec::new();
    let bytes = r.text.as_bytes();
    let mut i = 0;
    while i < r.text.len() {
        if r.text[i..].starts_with('«') {
            let start = i;
            let inner_start = i + '«'.len_utf8();
            let mut j = inner_start;
            let mut count = 0usize;
            let mut ok = false;
            while let Some(ch) = r.text.get(j..).and_then(|t| t.chars().next()) {
                if ch == '»' {
                    ok = (1..=64).contains(&count);
                    break;
                }
                if ch == '«' || ch == '\n' || count >= 64 {
                    break;
                }
                count += 1;
                j += ch.len_utf8();
            }
            if ok {
                matches.push((start, j + '»'.len_utf8(), r.text[inner_start..j].to_string()));
                i = j + '»'.len_utf8();
                continue;
            }
        }
        i += r.text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        let _ = bytes;
    }
    if matches.is_empty() {
        return run_xml(r);
    }
    let mut sb = String::new();
    let mut at = 0;
    for (start, end, name) in matches {
        if start > at {
            sb.push_str(&run_xml(&Run { text: r.text[at..start].to_string(), ..r.clone() }));
        }
        let name = trim(&name);
        let q = if name.contains(' ') {
            format!("&quot;{}&quot;", esc(name).replace('"', "&quot;"))
        } else {
            esc(name).replace('"', "&quot;")
        };
        sb.push_str(&format!(
            "<w:fldSimple w:instr=\" MERGEFIELD {q} \\* MERGEFORMAT \">{}</w:fldSimple>",
            run_xml(&Run { text: r.text[start..end].to_string(), ..r.clone() })
        ));
        at = end;
    }
    if at < r.text.len() {
        sb.push_str(&run_xml(&Run { text: r.text[at..].to_string(), ..r.clone() }));
    }
    sb
}

/// The paragraph's own pagination: keep with next and keep lines together (they come before w:pageBreakBefore), and widow
/// control (after it). A setting that turns off what the style turns on is written as w:val="0".
pub(super) fn keeps_xml(p: &Para) -> (String, String) {
    let tag = |name: &str, v: Option<bool>| match v {
        Some(true) => format!("<w:{name}/>"),
        Some(false) => format!("<w:{name} w:val=\"0\"/>"),
        None => String::new(),
    };
    (format!("{}{}", tag("keepNext", p.keep_next), tag("keepLines", p.keep_lines)), tag("widowControl", p.widow))
}

/// The number, the author and the date of a recorded change.
fn change_attrs(m: &Doc, by: Option<&RevBy>, now: &controls::Now) -> String {
    let (who, when) = by.map_or((&m.rev_author, &now.date), |b| (&b.author, &b.date));
    let when = if when.is_empty() { String::new() } else { format!(" w:date=\"{}\"", esc(when)) };
    now.changes.set(now.changes.get() + 1);
    format!("w:id=\"{}\" w:author=\"{}\"{when}", 1000 + now.changes.get(), esc(who))
}

/// A run in Word's w:ins or w:del, when it is a recorded change (deleted text is in w:delText).
fn change_xml(m: &Doc, rev: i32, by: Option<&RevBy>, run: String, now: &controls::Now) -> String {
    match rev {
        1 => format!("<w:ins {}>{run}</w:ins>", change_attrs(m, by, now)),
        2 => format!("<w:del {}>{}</w:del>", change_attrs(m, by, now), run.replace("<w:t ", "<w:delText ").replace("</w:t>", "</w:delText>")),
        _ => run,
    }
}

/// The end of a paragraph as a recorded change, for its run properties.
pub(super) fn end_xml(m: &Doc, p: &Para, now: &controls::Now) -> String {
    match p.end_rev {
        1 => format!("<w:ins {}/>", change_attrs(m, p.end_by.as_deref(), now)),
        2 => format!("<w:del {}/>", change_attrs(m, p.end_by.as_deref(), now)),
        _ => String::new(),
    }
}

/// The runs of a paragraph, with its links, content controls, notes and recorded changes.
fn runs_into(m: &Doc, runs: &[Run], now: &controls::Now, pics: &Pics, sb: &mut String) {
    let mut open_link: Option<String> = None;
    let mut inline = controls::Open::default();
    // A header has no relationships for links, so its links are plain text.
    let link_of = |r: &Run| r.link.clone().filter(|l| l.starts_with('#') || now.links.contains(l));
    for (k, r) in runs.iter().enumerate() {
        if r.text.is_empty() {
            continue;
        }
        // What goes before a run stands outside of its link when the link begins here too.
        let around = now.at(r);
        if let Some(a) = around.filter(|a| !a.before.is_empty()) {
            if open_link.is_some() && link_of(r) != open_link {
                sb.push_str("</w:hyperlink>");
                open_link = None;
            }
            if inline.changes(&r.control) {
                if open_link.take().is_some() {
                    sb.push_str("</w:hyperlink>");
                }
                inline.go(&r.control, now, sb);
            }
            sb.push_str(&a.before);
        }
        run_into(m, r, now, pics, around.and_then(|a| a.instead.as_deref()), &link_of, &mut open_link, &mut inline, sb);
        if let Some(a) = around.filter(|a| !a.after.is_empty()) {
            let next = runs[k + 1..].iter().find(|r| !r.text.is_empty());
            if open_link.is_some() && next.and_then(link_of) != open_link {
                sb.push_str("</w:hyperlink>");
                open_link = None;
            }
            sb.push_str(&a.after);
        }
    }
    if open_link.is_some() {
        sb.push_str("</w:hyperlink>");
    }
    inline.go(&None, now, sb);
}

/// One run, with the start and the end of the link and the content controls where they change.
#[allow(clippy::too_many_arguments)]
fn run_into(m: &Doc, r: &Run, now: &controls::Now, pics: &Pics, instead: Option<&str>, link_of: &dyn Fn(&Run) -> Option<String>, link: &mut Option<String>, inline: &mut controls::Open, sb: &mut String) {
    let mut open_link = link.take();
    {
        if r.is_object() && r.text.contains(object::MARK) {
            if open_link.take().is_some() {
                sb.push_str("</w:hyperlink>");
            }
            if inline.changes(&r.control) {
                inline.go(&r.control, now, sb);
            }
            let xml = format!("<w:r>{}</w:r>", pics.object(m, r, now));
            let attrs = |by| change_attrs(m, by, now);
            sb.push_str(&match r.rev {
                1 => format!("<w:ins {}>{xml}</w:ins>", attrs(r.by.as_deref())),
                2 => format!("<w:del {}>{xml}</w:del>", attrs(r.by.as_deref())),
                _ => xml,
            });
            return;
        }
        if inline.changes(&r.control) {
            if open_link.take().is_some() {
                sb.push_str("</w:hyperlink>");
            }
            inline.go(&r.control, now, sb);
        }
        if let Some(xml) = instead {
            sb.push_str(xml);
            *link = open_link;
            return;
        }
        for (t, note) in endnotes::split_for_file(&r.text, m.footnotes.len(), m.endnotes.len()) {
            if let NoteRef::End(e) = note {
                if open_link.is_some() {
                    sb.push_str("</w:hyperlink>");
                    open_link = None;
                }
                sb.push_str(&change_xml(m, r.rev, r.by.as_deref(), own_mark(end_ref_xml(e), &now.notes.1, e), now));
                continue;
            }
            let n = if let NoteRef::Foot(f) = note { f } else { 0 };
            let want_link = if n == 0 { link_of(r) } else { None };
            if want_link != open_link {
                if open_link.is_some() {
                    sb.push_str("</w:hyperlink>");
                }
                if let Some(l) = &want_link {
                    if let Some(anchor) = l.strip_prefix('#') {
                        sb.push_str(&format!("<w:hyperlink w:anchor=\"{}\">", esc(anchor)));
                    } else {
                        let k = now.links.iter().position(|x| x == l).map(|k| k + 1).unwrap_or(1);
                        sb.push_str(&format!("<w:hyperlink r:id=\"rIdLink{k}\" w:history=\"1\">"));
                    }
                }
                open_link = want_link;
            }
            if n == 0 && r.rev != 0 && !t.is_empty() {
                // A tracked change: Word's w:ins / w:del around the run, deleted text as w:delText.
                let run = run_xml(&Run { text: t.clone(), ..r.clone() });
                sb.push_str(&change_xml(m, r.rev, r.by.as_deref(), run, now));
            } else if n == 0 {
                if !t.is_empty() {
                    sb.push_str(&field_runs_xml(&Run { text: t, ..r.clone() }));
                }
            } else {
                let mark = format!("<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteReference w:id=\"{n}\"/></w:r>");
                sb.push_str(&change_xml(m, r.rev, r.by.as_deref(), own_mark(mark, &now.notes.0, n), now));
            }
        }
    }
    *link = open_link;
}

/// A formatted paragraph inside a table cell: its style, place and runs, or its picture.
/// For Word the large first letters are a paragraph in a frame of its own: that one, and the rest of the paragraph (None: there is none).
/// None: the paragraph has no such letters, or they are apart already.
fn letters_apart(m: &Doc, p: &Para) -> Option<(Para, Option<Para>)> {
    use crate::doc::geo::LineRule;
    let d = p.drop().filter(|_| !p.is_block())?;
    let mut left = p.drop_len();
    if left == 0 || d.size < 0.0 {
        return None;
    }
    let (mut a, mut b): (Vec<Run>, Vec<Run>) = (Vec::new(), Vec::new());
    for r in &p.runs {
        if left == 0 || r.is_object() {
            b.push(r.clone());
            continue;
        }
        let at = r.text.char_indices().nth(left).map_or(r.text.len(), |c| c.0);
        left -= r.text[..at].chars().count();
        a.push(Run { text: r.text[..at].into(), ..r.clone() });
        if at < r.text.len() {
            b.push(Run { text: r.text[at..].into(), ..r.clone() });
        }
    }
    // The letters are as high as from the top of the first line to the foot of the last one; their line is as high as all lines.
    let look = m.looks.of(p);
    let size = a.iter().map(|r| r.size).fold(0.0, f32::max);
    let size = if size > 0.0 { size } else { look.size_pt };
    let pitch = match p.geo.as_ref().and_then(|g| g.line) {
        Some(LineRule::Exact(v)) => v,
        Some(LineRule::AtLeast(v)) => v.max(size * 1.22),
        None => size * 1.22 * p.line.unwrap_or(look.line).max(0.5),
    };
    let n = f32::from(d.lines.max(1));
    let high = (n - 1.0) * pitch + 0.68 * size;
    let large = if d.size > 0.0 { d.size } else { (high / 0.68 * 2.0).round() / 2.0 };
    let lower = -(((n - 1.0 + 0.77 - 0.8 * n) * pitch * 2.0).round() as i32);
    for r in &mut a {
        let mut more = r.more.as_deref().cloned().unwrap_or_default();
        if lower != 0 && !more.xml.contains("<w:position") {
            more.xml.push_str(&format!("<w:position w:val=\"{lower}\"/>"));
        }
        (r.size, r.more) = (large, Some(std::sync::Arc::new(more)));
    }
    let mut g = p.geo.as_deref().cloned().unwrap_or_default();
    // A size below 0 says that these are the letters alone.
    g.drop = Some(crate::doc::geo::DropCap { size: -1.0, ..d });
    (g.line, g.floats, g.rules, g.numbered) = (Some(LineRule::Exact(n * pitch)), Vec::new(), Default::default(), 0);
    let letters = Para { runs: a, geo: g.packed(), before: None, after: Some(0.0), line: None, align: 0, first_line: 0.0, keep_next: Some(true), section_break: false, section_page: None, end_rev: 0, end_by: None, mark: None, objects: Vec::new(), more: None, ..p.clone() };
    let mut g = p.geo.as_deref().cloned().unwrap_or_default();
    g.drop = None;
    let rest = Para { runs: b, geo: g.packed(), drop_cap: false, page_break: false, col_break: false, joined: false, ..p.clone() };
    let empty = rest.runs.is_empty() && !rest.section_break && rest.floats().is_empty() && rest.objects.is_empty();
    Some((letters, (!empty).then_some(rest)))
}

pub(super) fn cell_para_xml(m: &Doc, nums: &Numbering, p: &Para, plain: Plain, page: &PageSetup, pics: &Pics, now: &controls::Now) -> String {
    if let Some((letters, rest)) = letters_apart(m, p) {
        let first = cell_para_xml(m, nums, &letters, plain, page, pics, now);
        return first + &rest.map(|r| cell_para_xml(m, nums, &r, plain, page, pics, now)).unwrap_or_default();
    }
    let ppr = ppr_xml(m, p, nums.get(p), plain, "", now);
    let hidden = now.keeper.hidden(p);
    match now.keeper.next(p) {
        Whole::Own => {}
        Whole::Object(o) => {
            let picture = p.image.as_ref().filter(|_| o.links.iter().any(|l| l.to == object::Target::Picture)).map(|im| pics.add(im).0).unwrap_or_default();
            return format!("<w:p><w:pPr>{ppr}</w:pPr>{hidden}<w:r>{}</w:r></w:p>", now.keeper.xml(o, &picture));
        }
        Whole::Written => return String::new(),
    }
    if let Some(im) = &p.image {
        let (id, n) = pics.add(im);
        let ppr = if ppr.is_empty() { ppr } else { format!("<w:pPr>{ppr}</w:pPr>") };
        return image_xml(im, page.text_width() * EMU_PER_PT, 5000 + n, &ppr, (&hidden, "")).replace(&format!("rIdImg{}\"", 5000 + n), &format!("{id}\""));
    }
    if let Some(tb) = &p.text_box {
        let n = now.keeper.number();
        return text_box_xml(tb, n, &format!("<w:pPr>{ppr}</w:pPr>"), (&hidden, ""));
    }
    let mut sb = format!("<w:p><w:pPr>{ppr}</w:pPr>{hidden}");
    if let Some(im) = &p.mark {
        let (id, n) = pics.add(im);
        sb.push_str(&mark_run(im, page.text_width() * EMU_PER_PT, 5000 + n).replace(&format!("rIdImg{}\"", 5000 + n), &format!("{id}\"")));
    }
    sb.extend(floats_of(p).map(|f| format!("<w:r>{}</w:r>", pics.float(m, f, now))));
    runs_into(m, &p.runs, now, pics, &mut sb);
    sb.push_str("</w:p>");
    sb
}

pub(super) fn image_ext(im: &Image) -> String {
    let ext: String = im.ext.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
    if !ext.is_empty() {
        ext
    } else {
        crate::doc::picture::type_of(&im.bytes).unwrap_or("bin").to_string()
    }
}

pub(crate) fn image_aspect(im: &Image) -> f32 {
    if im.w <= 0 || im.h <= 0 {
        return 1.0;
    }
    let cl = im.crop_l.clamp(0.0, 0.9);
    let cr = im.crop_r.clamp(0.0, 0.9);
    let ct = im.crop_t.clamp(0.0, 0.9);
    let cb = im.crop_b.clamp(0.0, 0.9);
    let a = (im.w as f32 * (1.0 - cl - cr)) / (im.h as f32 * (1.0 - ct - cb)).max(1.0);
    let rot = ((im.rotation % 360) + 360) % 360;
    if rot % 180 == 90 {
        1.0 / a
    } else {
        a
    }
}

pub(super) fn image_xml(im: &Image, text_emu: f32, n: usize, ppr: &str, markers: (&str, &str)) -> String {
    let cx = (im.frac * text_emu) as i64;
    let cy = (cx as f32 / image_aspect(im).max(0.05)) as i64;
    let cropped = im.crop_l > 0.0 || im.crop_t > 0.0 || im.crop_r > 0.0 || im.crop_b > 0.0;
    let crop = if cropped {
        format!(
            "<a:srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>",
            round(im.crop_l.clamp(0.0, 0.9) * 100_000.0),
            round(im.crop_t.clamp(0.0, 0.9) * 100_000.0),
            round(im.crop_r.clamp(0.0, 0.9) * 100_000.0),
            round(im.crop_b.clamp(0.0, 0.9) * 100_000.0)
        )
    } else {
        String::new()
    };
    let rot_norm = ((im.rotation % 360) + 360) % 360;
    let rot = if rot_norm != 0 { format!(" rot=\"{}\"", rot_norm as i64 * 60_000) } else { String::new() };
    let pic = format!(
        "<a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
         <pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"image{n}.{ext}\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"rIdImg{n}\"/>{crop}<a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr><a:xfrm{rot}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
         </a:graphicData></a:graphic>",
        ext = image_ext(im)
    );
    if im.wrap == 0 {
        return format!(
            "<w:p>{ppr}{pre}<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"Picture {n}\"/>{pic}</wp:inline></w:drawing></w:r>{post}</w:p>", pre = markers.0, post = markers.1
        );
    }
    let wrap = match im.wrap {
        3 | 4 => "<wp:wrapNone/>",
        2 => "<wp:wrapSquare wrapText=\"left\"/>",
        _ => "<wp:wrapSquare wrapText=\"right\"/>",
    };
    let align = if im.wrap == 2 { "right" } else { "left" };
    format!(
        "<w:p>{ppr}{pre}<w:r><w:drawing><wp:anchor simplePos=\"0\" relativeHeight=\"251659264\" behindDoc=\"{}\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\">\
         <wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"margin\"><wp:align>{align}</wp:align></wp:positionH>\
         <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx=\"{cx}\" cy=\"{cy}\"/>\
         <wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>{wrap}<wp:docPr id=\"{n}\" name=\"Picture {n}\"/><wp:cNvGraphicFramePr/>{pic}</wp:anchor></w:drawing></w:r>{post}</w:p>",
        if im.wrap == 3 { 1 } else { 0 },
        post = markers.1,
        pre = markers.0
    )
}

/// A paragraph's mark: an inline picture run at the start of its text.
pub(super) fn mark_run(im: &Image, text_emu: f32, n: usize) -> String {
    let cx = (im.frac * text_emu).round() as i64;
    let cy = (cx as f32 / image_aspect(im).max(0.05)).round() as i64;
    format!(
        "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"Mark {n}\"/>\
         <a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
         <pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"image{n}.{ext}\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"rIdImg{n}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
         </a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
        ext = image_ext(im)
    )
}

/// A text box / shape block as a DrawingML shape with a text body.
pub(super) fn text_box_xml(tb: &TextBox, n: usize, ppr: &str, markers: (&str, &str)) -> String {
    let geom = ["rect", "roundRect", "ellipse", "line"][tb.shape.clamp(0, 3) as usize];
    let cx = (0.7 * TEXT_WIDTH_EMU) as i64;
    let cy = cx / 3;
    let fill = if tb.fill != 0 {
        format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(tb.fill))
    } else {
        "<a:noFill/>".to_string()
    };
    let paras: String = tb
        .text
        .split('\n')
        .map(|line| format!("<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", esc(line)))
        .collect();
    format!(
        "<w:p>{ppr}{pre}<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"TextBox {n}\"/>\
         <a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\">\
         <wps:wsp xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\"><wps:cNvSpPr><a:spLocks noChangeAspect=\"1\"/></wps:cNvSpPr>\
         <wps:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"{geom}\"><a:avLst/></a:prstGeom>{fill}\
         <a:ln><a:solidFill><a:srgbClr val=\"808080\"/></a:solidFill></a:ln></wps:spPr>\
         <wps:txbx><w:txbxContent>{paras}</w:txbxContent></wps:txbx>\
         <wps:bodyPr rot=\"0\" vert=\"horz\"><a:noAutofit/></wps:bodyPr></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>{post}</w:p>",
        pre = markers.0,
        post = markers.1
    )
}

pub(super) fn span_at(t: &Table, r: usize, c: usize) -> (u32, u32) {
    t.spans.iter().find(|(k, _)| *k == (r as u32, c as u32)).map(|(_, s)| *s).unwrap_or((1, 1))
}

/// The top-left cell covering (r, c), or None when (r, c) is not covered by a merge.
pub(super) fn covered_by(t: &Table, r: usize, c: usize) -> Option<(usize, usize)> {
    for ((sr, sc), s) in &t.spans {
        let (sr, sc) = (*sr as usize, *sc as usize);
        if (sr != r || sc != c) && r >= sr && r < sr + s.0 as usize && c >= sc && c < sc + s.1 as usize {
            return Some((sr, sc));
        }
    }
    None
}

/// The page of a section, in the order that the schema gives: size, margins, line numbers, columns.
/// The settings of a section, after those of its headers and footers. `first`: its first page has headers of its own.
fn page_xml(pg: &PageSetup, first: bool) -> String {
    let tw = |v: f32| round(v * 20.0);
    let mut out = format!(
        "<w:pgSz w:w=\"{}\" w:h=\"{}\"{} /><w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"0\"/>{}{}",
        tw(pg.w),
        tw(pg.h),
        if pg.w > pg.h { " w:orient=\"landscape\"" } else { "" },
        tw(pg.top),
        tw(pg.right),
        tw(pg.bottom),
        tw(pg.left),
        tw(pg.head_at),
        tw(pg.foot_at),
        if pg.line_numbers {
            format!("<w:lnNumType w:countBy=\"{}\" w:restart=\"{}\"/>", pg.line_step.max(1), if pg.line_restart { "newPage" } else { "continuous" })
        } else {
            String::new()
        },
        cols_xml(pg),
    );
    if first {
        out.push_str("<w:titlePg/>");
    }
    if !pg.more.as_deref().is_some_and(|m| m.contains("<w:pgBorders")) {
        out.push_str(&page_borders_xml(pg));
    }
    if let Some(more) = &pg.more {
        out.push_str(more);
    }
    in_order(out, &SECT)
}

/// The columns of a section. One column over the whole text needs no word.
fn cols_xml(pg: &PageSetup) -> String {
    let (own, tw) = (pg.own_columns(), |v: f32| round(v * 20.0));
    let n = own.map_or(pg.cols, |c| i32::from(c.count));
    if n < 2 && own.is_none() {
        return String::new();
    }
    let mut sb = format!("<w:cols w:num=\"{n}\" w:space=\"{}\"", tw(pg.col_gap));
    if own.is_some_and(|c| c.line) {
        sb.push_str(" w:sep=\"1\"");
    }
    let Some(c) = own.filter(|c| !c.each.is_empty()) else { return sb + "/>" };
    sb.push_str(" w:equalWidth=\"0\">");
    for (k, [w, gap]) in c.each.iter().enumerate() {
        sb.push_str(&format!("<w:col w:w=\"{}\"", tw(*w)));
        if k + 1 < c.each.len() {
            sb.push_str(&format!(" w:space=\"{}\"", tw(*gap)));
        }
        sb.push_str("/>");
    }
    sb + "</w:cols>"
}

pub(super) fn table_xml(m: &Doc, nums: &Numbering, t: &Table, page: &PageSetup, pics: &Pics, now: &controls::Now) -> String {
    let place = t.place.as_deref();
    let total = round(place.map(|p| p.width).filter(|w| *w > 0.0).unwrap_or(page.text_width()) * 20.0);
    let cols = t.col_count().max(1);
    let ws: Vec<i32> = t.fractions().iter().map(|f| round(f * total as f32)).collect();
    let style_val = ["single", "double", "dashed", "dotted", "single"][t.border_style.clamp(0, 4) as usize];
    let sz = if t.border_style == 4 { 18 } else { 4 };
    let line = if t.borders {
        format!("w:val=\"{style_val}\" w:sz=\"{sz}\" w:space=\"0\" w:color=\"000000\"")
    } else {
        "w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"".to_string()
    };
    let pad = round(t.cell_pad * 20.0);
    let pad_v = round(t.cell_pad * 10.0);
    let float = place.filter(|p| !p.more.contains("<w:tblpPr")).and_then(|p| p.float).map_or(String::new(), |f| {
        let tw = |v: f32| round(v * 20.0);
        let anchor = |s: u8| ["page", "margin", "text"][usize::from(s.min(2))];
        format!(
            "<w:tblpPr w:leftFromText=\"{}\" w:rightFromText=\"{}\" w:topFromText=\"{}\" w:bottomFromText=\"{}\" w:vertAnchor=\"{}\" w:horzAnchor=\"{}\"{}{}/>",
            tw(f.room[0]),
            tw(f.room[2]),
            tw(f.room[1]),
            tw(f.room[3]),
            anchor(f.y.from),
            anchor(f.x.from),
            spot_xml(&f.x, "tblpX", "tblpXSpec", ["left", "center", "right"]),
            spot_xml(&f.y, "tblpY", "tblpYSpec", ["top", "center", "bottom"])
        )
    });
    let rtl = place.is_some_and(|p| p.rtl && !p.more.contains("<w:bidiVisual"));
    let mut sb = format!("{float}{}<w:tblW w:w=\"{total}\" w:type=\"dxa\"/>", if rtl { "<w:bidiVisual/>" } else { "" });
    if let Some(p) = place {
        match p.align {
            1 => sb.push_str("<w:jc w:val=\"center\"/>"),
            2 => sb.push_str("<w:jc w:val=\"right\"/>"),
            _ => sb.push_str(&format!("<w:tblInd w:w=\"{}\" w:type=\"dxa\"/>", round(p.x * 20.0))),
        }
    }
    sb.push_str("<w:tblBorders>");
    for (k, side) in ["top", "left", "bottom", "right", "insideH", "insideV"].iter().enumerate() {
        match t.lines.get(k).filter(|_| t.borders && t.lines.len() == 6) {
            // The table's own line for this side.
            Some(e) if e.width > 0.0 => {
                let color = if e.color == 0 { "auto".to_string() } else { hex(e.color) };
                sb.push_str(&format!("<w:{side} w:val=\"{style_val}\" w:sz=\"{}\" w:space=\"0\" w:color=\"{color}\"/>", round(e.width * 8.0).max(2)));
            }
            Some(_) => sb.push_str(&format!("<w:{side} w:val=\"none\" w:sz=\"0\" w:space=\"0\" w:color=\"auto\"/>")),
            None => sb.push_str(&format!("<w:{side} {line}/>")),
        }
    }
    sb.push_str("</w:tblBorders>");
    if place.is_some() {
        // The widths are those of the file: Word must not fit them to the text again.
        sb.push_str("<w:tblLayout w:type=\"fixed\"/>");
    }
    let margin = |tag: &str, p: [i32; 4]| {
        format!(
            "<w:{tag}><w:top w:w=\"{}\" w:type=\"dxa\"/><w:left w:w=\"{}\" w:type=\"dxa\"/><w:bottom w:w=\"{}\" w:type=\"dxa\"/><w:right w:w=\"{}\" w:type=\"dxa\"/></w:{tag}>",
            p[0], p[1], p[2], p[3]
        )
    };
    sb.push_str(&margin("tblCellMar", place.map_or([pad_v, pad, pad_v, pad], |p| p.pads.map(|v| round(v * 20.0)))));
    if let Some(p) = place.filter(|p| !p.more.is_empty()) {
        sb.push_str(&p.more);
        sb = in_order(sb, &TBLPR);
    }
    sb = format!("<w:tbl><w:tblPr>{sb}</w:tblPr><w:tblGrid>");
    for c in 0..cols {
        sb.push_str(&format!("<w:gridCol w:w=\"{}\"/>", ws.get(c).copied().unwrap_or(total / cols as i32)));
    }
    sb.push_str("</w:tblGrid>");
    for (r, row) in t.rows.iter().enumerate() {
        sb.push_str("<w:tr>");
        let mut tr = String::new();
        // The columns that the row leaves out at its ends, while they are still empty.
        let blank = |from: usize, to: usize| from < to && row.get(from).is_none_or(|t| t.is_empty()) && t.rich_at(r, from).is_none() && span_at(t, r, from).1 as usize == to - from && covered_by(t, r, from).is_none();
        let gap = place.and_then(|p| p.gaps.iter().find(|g| g.0 as usize == r)).map_or((0, cols), |g| (g.1 as usize, g.2 as usize));
        let first_col = if blank(0, gap.0) { gap.0 } else { 0 };
        let end_col = if blank(gap.1, cols) { gap.1 } else { cols };
        for (tag, n) in [("gridBefore", first_col), ("gridAfter", cols - end_col)] {
            if n > 0 {
                tr.push_str(&format!("<w:{tag} w:val=\"{n}\"/>"));
            }
        }
        if let Some(p) = place {
            if let Some((_, x)) = p.row_more.iter().find(|x| x.0 as usize == r) {
                tr.push_str(x);
            }
            if p.whole.contains(&(r as u32)) {
                tr.push_str("<w:cantSplit/>");
            }
            if let Some((_, h, exact)) = p.heights.iter().find(|h| h.0 as usize == r) {
                tr.push_str(&format!("<w:trHeight w:val=\"{}\" w:hRule=\"{}\"/>", round(h * 20.0), if *exact { "exact" } else { "atLeast" }));
            }
        }
        if r == 0 && t.repeat_header {
            tr.push_str("<w:tblHeader/>");
        }
        if !tr.is_empty() {
            sb.push_str(&format!("<w:trPr>{tr}</w:trPr>"));
        }
        let mut c = first_col;
        while c < end_col {
            let covered = covered_by(t, r, c);
            // Horizontally covered cells have no w:tc of their own in the file.
            if let Some((sr, _)) = covered {
                if sr == r {
                    c += 1;
                    continue;
                }
            }
            let span = if let Some((sr, sc)) = covered { span_at(t, sr, sc) } else { span_at(t, r, c) };
            let wsum: i32 = (c..(c + span.1 as usize).min(cols)).map(|k| ws.get(k).copied().unwrap_or(total / cols as i32)).sum();
            sb.push_str("<w:tc><w:tcPr>");
            let from = sb.len();
            sb.push_str(&format!("<w:tcW w:w=\"{wsum}\" w:type=\"dxa\"/>"));
            if span.1 > 1 {
                sb.push_str(&format!("<w:gridSpan w:val=\"{}\"/>", span.1));
            }
            if covered.is_some() {
                sb.push_str("<w:vMerge/>");
            } else if span.0 > 1 {
                sb.push_str("<w:vMerge w:val=\"restart\"/>");
            }
            let key = (r as u32, c as u32);
            if let Some((_, e)) = place.and_then(|p| p.edges.iter().find(|e| e.0 == key)) {
                sb.push_str("<w:tcBorders>");
                for (e, side) in e.iter().zip(["top", "left", "bottom", "right"]) {
                    match e {
                        Some(e) if e.width > 0.0 => sb.push_str(&format!(
                            "<w:{side} w:val=\"{style_val}\" w:sz=\"{}\" w:space=\"0\" w:color=\"{}\"/>",
                            round(e.width * 8.0).max(2),
                            if e.color == 0 { "auto".to_string() } else { hex(e.color) }
                        )),
                        Some(_) => sb.push_str(&format!("<w:{side} w:val=\"nil\"/>")),
                        None => {}
                    }
                }
                sb.push_str("</w:tcBorders>");
            }
            if let Some((_, color)) = t.shading.iter().find(|(k, _)| *k == (r as u32, c as u32)) {
                sb.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(*color)));
            }
            if let Some((_, p)) = place.and_then(|p| p.cell_pads.iter().find(|e| e.0 == key)) {
                sb.push_str(&margin("tcMar", p.map(|v| round(v * 20.0))));
            }
            match t.text_dir.iter().find(|(k, _)| *k == (r as u32, c as u32)).map(|(_, v)| *v) {
                Some(1) => sb.push_str("<w:textDirection w:val=\"btLr\"/>"),
                Some(2) => sb.push_str("<w:textDirection w:val=\"tbRl\"/>"),
                _ => {}
            }
            match t.v_align.iter().find(|(k, _)| *k == (r as u32, c as u32)).map(|(_, v)| *v) {
                Some(1) => sb.push_str("<w:vAlign w:val=\"center\"/>"),
                Some(2) => sb.push_str("<w:vAlign w:val=\"bottom\"/>"),
                _ => {}
            }
            if let Some((_, x)) = place.and_then(|p| p.cell_more.iter().find(|e| e.0 == key)) {
                let own = sb.split_off(from);
                sb.push_str(&in_order(own + x, &TCPR));
            }
            sb.push_str("</w:tcPr>");
            if covered.is_none() {
                match t.rich_at(r, c) {
                    Some(ps) => {
                        let header = pics.in_header();
                        let mut open = controls::Open::default();
                        for p in ps {
                            if let Some(inner) = &p.table {
                                open.go(&None, now, &mut sb);
                                sb.push_str(&table_xml(m, nums, inner, page, pics, now));
                                continue;
                            }
                            if header && p.image.is_none() {
                                sb.push_str(&hf_para_xml(m, nums, p, place.is_none(), pics, now));
                                continue;
                            }
                            if !header {
                                open.go(&p.control, now, &mut sb);
                            }
                            sb.push_str(&cell_para_xml(m, nums, p, place.is_none(), page, pics, now));
                        }
                        open.go(&None, now, &mut sb);
                        // A cell must end with a paragraph.
                        if ps.last().is_none_or(|p| p.table.is_some()) {
                            sb.push_str("<w:p/>");
                        }
                    }
                    None => {
                        let text = row.get(c).map(|s| s.as_str()).unwrap_or("");
                        // A cell of the app has no space between its paragraphs; one of a file follows its styles.
                        let ppr = if place.is_some() { "" } else { "<w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr>" };
                        for ln in text.split('\n') {
                            sb.push_str(&format!(
                                "<w:p>{ppr}{}</w:p>",
                                marked_runs_xml(&Run::plain(ln), m.footnotes.len(), m.endnotes.len())
                            ));
                        }
                    }
                }
            } else {
                sb.push_str("<w:p/>");
            }
            sb.push_str("</w:tc>");
            c += span.1.max(1) as usize;
        }
        sb.push_str("</w:tr>");
    }
    sb.push_str("</w:tbl>");
    sb
}

/// A header / footer as WordprocessingML paragraphs: centred lines, {PAGE} / {PAGES} as fields.
pub(super) fn hf_xml(tag: &str, text: &str, watermark: &str, width_tw: i32) -> String {
    hf_xml_art(tag, text, watermark, width_tw, &HfArt::default())
}

/// The place of a header or footer picture in the text: a character the runs turn into the picture.
pub(super) const HF_PIC: char = '\u{E000}';

/// A header or footer part with its picture (relationship "rIdHfPic") and its line.
pub(super) fn hf_xml_art(tag: &str, text: &str, watermark: &str, width_tw: i32, art: &HfArt) -> String {
    let mut ps = String::new();
    let mut lines: Vec<String> = text.split('\n').map(|l| l.to_string()).collect();
    if art.pic.is_some() {
        // The picture goes at the start of the text of its tab place on the first line.
        let line = &lines[0];
        let tabs = line.matches('\t').count();
        let seg = match tabs { 0 => 0, 1 => if art.slot <= 0 { 0 } else { 1 }, n => (art.slot.max(0) as usize).min(n).min(2) };
        let mut parts: Vec<String> = line.split('\t').map(|p| p.to_string()).collect();
        parts[seg].insert(0, HF_PIC);
        lines[0] = parts.join("\t");
    }
    let rule = |top: bool| -> String {
        if art.rule.is_empty() { return String::new(); }
        let side = if top { "top" } else { "bottom" };
        format!("<w:pBdr><w:{side} w:val=\"single\" w:color=\"{}\" w:sz=\"4\" w:space=\"6\"/></w:pBdr>", esc(&art.rule))
    };
    let n_lines = lines.len();
    for (k, line) in lines.iter().enumerate() {
        let line = line.as_str();
        // The line goes under the header's last paragraph and over the footer's first.
        let bdr = if tag == "hdr" && k + 1 == n_lines { rule(false) } else if tag == "ftr" && k == 0 { rule(true) } else { String::new() };
        // Text at tab stops: left, then centre and right stops, as notes::tab_parts reads it back.
        match line.matches('\t').count() {
            0 => ps.push_str(&format!("<w:p><w:pPr>{bdr}<w:jc w:val=\"center\"/></w:pPr>")),
            1 => ps.push_str(&format!("<w:p><w:pPr>{bdr}<w:tabs><w:tab w:val=\"right\" w:pos=\"{width_tw}\"/></w:tabs></w:pPr>")),
            _ => ps.push_str(&format!(
                "<w:p><w:pPr>{bdr}<w:tabs><w:tab w:val=\"center\" w:pos=\"{}\"/><w:tab w:val=\"right\" w:pos=\"{width_tw}\"/></w:tabs></w:pPr>",
                width_tw / 2
            )),
        }
        let mut rest = line;
        loop {
            let page_at = rest.find(notes::PAGE);
            let pages_at = rest.find(notes::PAGES);
            let (at, tok, instr) = match (page_at, pages_at) {
                (Some(a), Some(b)) if b < a => (b, notes::PAGES, "NUMPAGES"),
                (Some(a), _) => (a, notes::PAGE, "PAGE"),
                (None, Some(b)) => (b, notes::PAGES, "NUMPAGES"),
                (None, None) => break,
            };
            if at > 0 {
                ps.push_str(&hf_run_art(&rest[..at], art, width_tw));
            }
            ps.push_str(&format!("<w:fldSimple w:instr=\" {instr} \"><w:r><w:t>1</w:t></w:r></w:fldSimple>"));
            rest = &rest[at + tok.len()..];
        }
        if !rest.is_empty() {
            ps.push_str(&hf_run_art(rest, art, width_tw));
        }
        ps.push_str("</w:p>");
    }
    let mark = if trim(watermark).is_empty() { String::new() } else { watermark_xml(watermark) };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:{tag} xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">{mark}{ps}</w:{tag}>"
    )
}

/// Word's text watermark: a WordArt shape behind the text, silver and half transparent, at 315°.
/// A header or footer run, with its tabs as Word tabs.
/// A header or footer run in which HF_PIC becomes the picture of `art`.
pub(super) fn hf_run_art(t: &str, art: &HfArt, width_tw: i32) -> String {
    let Some(im) = art.pic.as_ref().filter(|_| t.contains(HF_PIC)) else { return hf_run_look(t, art) };
    let cx = ((width_tw as f32 * 635.0) * im.frac.clamp(0.01, 1.0)).round() as i64;
    let cy = (cx as f32 / image_aspect(im).max(0.01)).round() as i64;
    let draw = format!(
        "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"9001\" name=\"Logo\"/>\
         <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"0\" name=\"Logo\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill><a:blip r:embed=\"rIdHfPic\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
         <pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
    );
    t.split(HF_PIC).map(|p| if p.is_empty() { String::new() } else { hf_run_look(p, art) }).collect::<Vec<_>>().join(&draw)
}

/// A header or footer run, with the font, colour and size of the header's text where the file gave them.
pub(super) fn hf_run_look(t: &str, art: &HfArt) -> String {
    let inner = t.split('\t').map(|p| if p.is_empty() { String::new() } else { format!("<w:t xml:space=\"preserve\">{}</w:t>", esc(p)) }).collect::<Vec<_>>().join("<w:tab/>");
    let mut rpr = String::new();
    if !art.font.is_empty() {
        let f = esc(&art.font);
        rpr.push_str(&format!("<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\" w:eastAsia=\"{f}\"/>"));
    }
    if !art.color.is_empty() {
        rpr.push_str(&format!("<w:color w:val=\"{}\"/>", esc(&art.color)));
    }
    if art.size > 0.0 {
        let hp = (art.size * 2.0).round() as i32;
        rpr.push_str(&format!("<w:sz w:val=\"{hp}\"/><w:szCs w:val=\"{hp}\"/>"));
    }
    if rpr.is_empty() { format!("<w:r>{inner}</w:r>") } else { format!("<w:r><w:rPr>{rpr}</w:rPr>{inner}</w:r>") }
}

pub(super) fn watermark_xml(text: &str) -> String {
    let formulas: String = [
        "sum #0 0 10800",
        "prod #0 2 1",
        "sum 21600 0 @1",
        "sum 0 0 @2",
        "sum 21600 0 @3",
        "if @0 @3 0",
        "if @0 21600 @1",
        "if @0 0 @2",
        "if @0 @4 21600",
        "mid @5 @6",
        "mid @8 @5",
        "mid @7 @8",
        "mid @6 @7",
        "sum @6 0 @5",
    ]
    .iter()
    .map(|f| format!("<v:f eqn=\"{f}\"/>"))
    .collect();
    let w = (text.chars().count() as i64 * 52).clamp(150, 468);
    format!(
        "<w:p><w:pPr><w:pStyle w:val=\"Header\"/></w:pPr><w:r><w:pict>\
         <v:shapetype id=\"_x0000_t136\" coordsize=\"21600,21600\" o:spt=\"136\" adj=\"10800\" path=\"m@7,l@8,m@5,21600l@6,21600e\"><v:formulas>{formulas}</v:formulas>\
         <v:path textpathok=\"t\" o:connecttype=\"custom\" o:connectlocs=\"@9,0;@10,10800;@11,21600;@12,10800\" o:connectangles=\"270,180,90,0\"/><v:textpath on=\"t\" fitshape=\"t\"/>\
         <o:lock v:ext=\"edit\" text=\"t\" shapetype=\"t\"/></v:shapetype>\
         <v:shape id=\"PowerPlusWaterMarkObject\" o:spid=\"_x0000_s2049\" type=\"#_x0000_t136\" style=\"position:absolute;margin-left:0;margin-top:0;width:{w}pt;height:{}pt;rotation:315;z-index:-251657216;\
         mso-position-horizontal:center;mso-position-horizontal-relative:margin;mso-position-vertical:center;mso-position-vertical-relative:margin\" o:allowincell=\"f\" fillcolor=\"silver\" stroked=\"f\">\
         <v:fill opacity=\".5\"/><v:textpath style=\"font-family:&quot;Calibri&quot;;font-size:1pt\" string=\"{}\"/></v:shape></w:pict></w:r></w:p>",
        w / 4,
        esc(text)
    )
}

/// The bullet marks of the list that most bullet paragraphs use, one for each level ("" where the
/// file gives no mark). Symbol-font marks become the Unicode mark that looks the same. Empty when no
/// paragraph is a bullet.
pub(super) fn file_bullets(
    uses: &HashMap<String, usize>,
    fmt: &HashMap<String, HashMap<String, String>>,
    text: &HashMap<String, HashMap<String, String>>,
) -> Vec<String> {
    let Some((main, _)) = uses.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))) else {
        return Vec::new();
    };
    (0..=lists::MAX)
        .map(|l| {
            let k = l.to_string();
            let is_bullet = fmt.get(main).and_then(|m| m.get(&k)).map_or(false, |f| f == "bullet");
            let t = text.get(main).and_then(|m| m.get(&k)).map(|t| t.as_str()).unwrap_or("");
            if is_bullet { bullet_mark(t) } else { String::new() }
        })
        .collect()
}

/// A list mark as Unicode: Word's Symbol and Wingdings marks are private-use characters or plain
/// letters that only look like bullets in those fonts.
pub(crate) fn bullet_mark(t: &str) -> String {
    let t = t.trim();
    let mut cs = t.chars();
    let (Some(c), None) = (cs.next(), cs.next()) else {
        return t.chars().take(4).collect();
    };
    match c as u32 {
        0xF0B7 | 0xF06C | 0xF09F | 0xF0A1 => "•".into(),
        0xF0A7 | 0xF06E | 0xF0A2 => "▪".into(),
        0xF0D8 => "➢".into(),
        0xF0FC => "✓".into(),
        0xF076 => "❖".into(),
        0xF0A8 | 0xF071 => "□".into(),
        0xF0E0 => "➔".into(),
        0xF02D => "–".into(),
        0xF000..=0xF0FF => "•".into(),
        _ if c == 'o' => "◦".into(),
        _ if c == '§' => "▪".into(),
        _ => c.to_string(),
    }
}

/// The paragraphs in the cells of a table, also those of the tables in it and of the shapes in the text.
fn cell_stories(p: &Para) -> Vec<&Para> {
    fn go<'a>(p: &'a Para, out: &mut Vec<&'a Para>, depth: usize) {
        if depth > 12 {
            return;
        }
        let cells = p.table.iter().flat_map(|t| &t.rich).flat_map(|(_, ps)| ps);
        let arts = p.runs.iter().filter_map(|r| r.art.as_ref()).map(|o| &o.art).chain(floats_of(p).map(|f| &f.art));
        let shapes = arts.filter_map(|a| if let Art::Shapes(d) = a { Some(d) } else { None }).flat_map(|d| &d.parts).flat_map(|p| &p.text);
        for q in cells.chain(shapes) {
            out.push(q);
            go(q, out, depth + 1);
        }
    }
    let mut out = Vec::new();
    go(p, &mut out, 0);
    out
}

/// The objects of a paragraph that stand on the page.
/// The break at the start of a paragraph or of a part of one, as a run.
fn break_run(p: &Para) -> &'static str {
    if p.col_break {
        "<w:r><w:br w:type=\"column\"/></w:r>"
    } else {
        "<w:r><w:br w:type=\"page\"/></w:r>"
    }
}

/// Whether `p` is the text after a page or column break in the paragraph of `before`, with the same look as there.
fn goes_on(before: &Para, p: &Para) -> bool {
    let plain = |q: &Para| !q.is_block() && !q.section_break && q.end_rev == 0;
    let look = |q: &Para| {
        let geo = q.geo.as_deref().map(|g| crate::doc::geo::Geo { floats: Vec::new(), first: None, ..g.clone() }).unwrap_or_default();
        let bare = Para { runs: Vec::new(), objects: Vec::new(), geo: None, before: None, first_line: 0.0, page_break: false, col_break: false, joined: false, drop_cap: false, mark: None, start: 0, ..q.clone() };
        (bare, geo)
    };
    p.joined && p.page_break && plain(before) && plain(p) && p.mark.is_none() && look(before) == look(p)
}

fn floats_of(p: &Para) -> impl Iterator<Item = &Float> {
    p.geo.iter().flat_map(|g| &g.floats)
}

/// The pictures inside a paragraph that are no picture paragraph of the body: in cells and in the text of headers.
fn inner_images<'a>(p: &'a Para, all: bool, out: &mut Vec<&'a Image>) {
    if all {
        out.extend(p.image.iter().chain(&p.mark));
    }
    out.extend(p.runs.iter().filter_map(|r| r.art.as_ref()?.art.picture()).chain(floats_of(p).filter_map(|f| f.art.picture())));
    if let Some(t) = &p.table {
        t.rich.iter().flat_map(|(_, ps)| ps).for_each(|p| inner_images(p, true, out));
    }
}

/// The current UTC time as ISO 8601 seconds, for tracked-change dates.
pub(crate) fn now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// Writes a .docx file, with the same parts and structure as the Kotlin writer.
pub fn write(m: &Doc) -> Vec<u8> {
    let whole = m.without_stand_ins();
    let whole = crate::doc::comments::placed(&whole);
    let m = &*whole;
    let nums = Numbering::new(m);
    let mut now = controls::Now::of(m);
    now.keeper = Keeper::of(KEPT, &m.paras, nums.of_boxes());
    let now = now;
    // Marks and block pictures share one numbering, in the order the paragraphs write them.
    // An object of the file that has its picture itself needs none here.
    let own_picture = |p: &Para| now.keeper.whole(p).is_none_or(|o| o.links.iter().any(|l| l.to == object::Target::Picture));
    let images: Vec<&Image> = m.paras.iter().flat_map(|p| p.mark.iter().chain(p.image.iter().filter(|_| own_picture(p)))).collect();
    let mut sec_heads: Vec<(&str, &str)> = vec![(m.header.as_str(), m.footer.as_str())];
    sec_heads.extend(m.sections.iter().map(|s| (s.header.as_str(), s.footer.as_str())));
    let breaks = m.paras.iter().filter(|p| p.section_break).count();
    let n_sec = sec_heads.len().max(breaks + 1);
    let multi_sec = n_sec > 1;
    let art_used = |a: &HfArt| !multi_sec && (a.pic.is_some() || !a.rule.is_empty());
    // The complete header or footer of a section, where its text is still that of the file.
    let body = |footer: bool, kind: u8, section: usize, text: &str| match hf::body_of(m, footer, i32::from(kind), section) {
        Some(b) if b.text == text => Some(b),
        _ if section > 0 && m.sections.get(section - 1).is_some_and(|s| s.heads.is_some()) => None,
        _ => crate::doc::geo::hf_body(&m.hf_bodies, footer, kind, section, text),
    };
    let own_heads = |i: usize| i.checked_sub(1).and_then(|k| m.sections.get(k)).and_then(|s| s.heads.as_deref());
    let filled = |footer: bool, i: usize| {
        let (h, f) = sec_heads.get(i).copied().unwrap_or(("", ""));
        let t = if footer { f } else { h };
        !trim(t).is_empty() || (!footer && !trim(&m.watermark).is_empty()) || body(footer, 0, i, t).is_some()
    };
    // A section without a header says so when one before it has one, because it would go on with that.
    let shows = |footer: bool, i: usize| filled(footer, i) || own_heads(i).is_some() && (0..i).any(|k| filled(footer, k));
    let has_header = (0..n_sec).any(|i| shows(false, i)) || !trim(&m.watermark).is_empty() || art_used(&m.header_art);
    let has_footer = (0..n_sec).any(|i| shows(true, i)) || art_used(&m.footer_art);
    let first = m.first_page;
    let numbers = crate::doc::comments::numbers(m);
    let comments: Vec<(&Comment, u32)> = numbers.iter().map(|(i, n)| (&m.comments[*i], *n)).collect();
    // Threads (replies, resolved comments) go in commentsExtended.xml, as Word 2013 and later write them; each comment is named
    // there by the w14:paraId of its last paragraph. Without threads the comments are written as before.
    let threaded = !comments.is_empty() && threads::any(&m.comments);
    let comment_at: Vec<usize> = (0..m.comments.len()).filter(|&i| m.comments[i].para.is_some_and(|p| p < m.paras.len())).collect();
    let para_id = |k: usize| format!("{:08X}", 0x1000_0000 + k + 1);
    let pages = m.section_pages();
    let page_at = |i: usize| pages.get(i).unwrap_or(&m.looks.page);
    let sec_refs = |i: usize| -> String {
        if !multi_sec {
            return format!(
                "{}{}",
                if has_header { "<w:headerReference w:type=\"default\" r:id=\"rIdHdr\"/>" } else { "" },
                if has_footer { "<w:footerReference w:type=\"default\" r:id=\"rIdFtr\"/>" } else { "" }
            );
        }
        format!(
            "{}{}",
            if shows(false, i) {
                format!("<w:headerReference w:type=\"default\" r:id=\"rIdHdrS{i}\"/>")
            } else {
                String::new()
            },
            if shows(true, i) {
                format!("<w:footerReference w:type=\"default\" r:id=\"rIdFtrS{i}\"/>")
            } else {
                String::new()
            }
        )
    };
    let titled = |i: usize| if i == 0 { first } else { own_heads(i).is_some_and(|h| h.first_page) };
    let first_refs = "<w:headerReference w:type=\"first\" r:id=\"rIdHdr1\"/><w:footerReference w:type=\"first\" r:id=\"rIdFtr1\"/>";
    // Different odd and even pages: header3 / footer3 are the even pages' (in every section), and settings.xml turns them on.
    let even = m.even_odd;
    let even_refs = if even { "<w:headerReference w:type=\"even\" r:id=\"rIdHdrE\"/><w:footerReference w:type=\"even\" r:id=\"rIdFtrE\"/>" } else { "" };
    // The first and the even pages of a later section can have headers of their own: (section, footer, kind, name of the part).
    let mut own_parts: Vec<(usize, bool, u8, String)> = Vec::new();
    for i in 1..n_sec {
        let Some(h) = own_heads(i) else { continue };
        for (kind, letter, is) in [(1u8, 'F', h.first_page), (2, 'E', even)] {
            for footer in [false, true].into_iter().filter(|_| is) {
                own_parts.push((i, footer, kind, format!("{}S{i}{letter}", if footer { "footer" } else { "header" })));
            }
        }
    }
    let sec_refs = |i: usize| -> String {
        let mut out = sec_refs(i);
        if own_heads(i).is_none() {
            out.push_str(even_refs);
        }
        for (_, footer, kind, name) in own_parts.iter().filter(|p| p.0 == i) {
            out.push_str(&format!("<w:{}Reference w:type=\"{}\" r:id=\"rId_{name}\"/>", if *footer { "footer" } else { "header" }, if *kind == 1 { "first" } else { "even" }));
        }
        out
    };

    // [Content_Types].xml
    let mut content_types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>",
    );
    let mut exts: Vec<String> = Vec::new();
    for im in &images {
        let e = image_ext(im);
        if e != "png" && e != "jpeg" && !exts.contains(&e) {
            exts.push(e);
        }
    }
    for a in [&m.header_art, &m.footer_art] {
        if let Some(im) = a.pic.as_ref().filter(|_| !multi_sec) {
            let e = image_ext(im);
            if e != "png" && e != "jpeg" && !exts.contains(&e) {
                exts.push(e);
            }
        }
    }
    let mut more: Vec<&Image> = Vec::new();
    m.paras.iter().for_each(|p| inner_images(p, false, &mut more));
    m.hf_bodies.iter().flat_map(|b| &b.paras).for_each(|p| inner_images(p, true, &mut more));
    for e in more.iter().map(|im| image_ext(im)) {
        if e != "png" && e != "jpeg" && !exts.contains(&e) {
            exts.push(e);
        }
    }
    for e in &exts {
        let mime = match e.as_str() {
            "jpg" => "image/jpeg",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "webp" => "image/webp",
            "tif" | "tiff" => "image/tiff",
            "emf" => "image/x-emf",
            "wmf" => "image/x-wmf",
            "svg" => "image/svg+xml",
            _ => "application/octet-stream",
        };
        content_types.push_str(&format!("<Default Extension=\"{e}\" ContentType=\"{mime}\"/>"));
    }
    content_types.push_str(
        "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
         <Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
         <Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>",
    );
    if !m.fonts.is_empty() {
        content_types.push_str(
            "<Default Extension=\"odttf\" ContentType=\"application/vnd.openxmlformats-officedocument.obfuscatedFont\"/>\
             <Override PartName=\"/word/fontTable.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml\"/>",
        );
    }
    if has_header {
        content_types.push_str("<Override PartName=\"/word/header1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>");
    }
    if has_footer {
        content_types.push_str("<Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>");
    }
    if first {
        content_types.push_str(
            "<Override PartName=\"/word/header2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>\
             <Override PartName=\"/word/footer2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>",
        );
    }
    if !m.footnotes.is_empty() {
        content_types.push_str("<Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/>");
    }
    if even {
        content_types.push_str(
            "<Override PartName=\"/word/header3.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>\
             <Override PartName=\"/word/footer3.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>",
        );
    }
    if threaded {
        content_types.push_str("<Override PartName=\"/word/commentsExtended.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml\"/>");
    }
    if !m.endnotes.is_empty() {
        content_types.push_str("<Override PartName=\"/word/endnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml\"/>");
    }
    if !comments.is_empty() {
        content_types.push_str("<Override PartName=\"/word/comments.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml\"/>");
    }
    for (_, footer, _, name) in &own_parts {
        let kind = if *footer { "footer" } else { "header" };
        content_types.push_str(&format!("<Override PartName=\"/word/{name}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml\"/>"));
    }
    if multi_sec {
        for i in 0..n_sec {
            if shows(false, i) {
                content_types.push_str(&format!(
                    "<Override PartName=\"/word/headerS{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml\"/>"
                ));
            }
            if shows(true, i) {
                content_types.push_str(&format!(
                    "<Override PartName=\"/word/footerS{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>"
                ));
            }
        }
    }
    let page_color = m.looks.page.color;
    // One settings part for the page colour and for odd and even headers.
    {
        content_types.push_str("<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>");
    }

    // word/_rels/document.xml.rels
    let mut rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
         <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>",
    );
    for (k, im) in images.iter().enumerate() {
        rels.push_str(&format!(
            "<Relationship Id=\"rIdImg{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/image{}.{}\"/>",
            k + 1,
            k + 1,
            image_ext(im)
        ));
    }
    if has_header {
        rels.push_str("<Relationship Id=\"rIdHdr\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header1.xml\"/>");
    }
    if has_footer {
        rels.push_str("<Relationship Id=\"rIdFtr\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer1.xml\"/>");
    }
    if first {
        rels.push_str(
            "<Relationship Id=\"rIdHdr1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header2.xml\"/>\
             <Relationship Id=\"rIdFtr1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer2.xml\"/>",
        );
    }
    if !m.fonts.is_empty() {
        rels.push_str("<Relationship Id=\"rIdFontTable\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/fontTable\" Target=\"fontTable.xml\"/>");
    }
    if !m.footnotes.is_empty() {
        rels.push_str("<Relationship Id=\"rIdNotes\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes\" Target=\"footnotes.xml\"/>");
    }
    if even {
        rels.push_str(
            "<Relationship Id=\"rIdHdrE\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"header3.xml\"/>\
             <Relationship Id=\"rIdFtrE\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer3.xml\"/>",
        );
    }
    if threaded {
        rels.push_str("<Relationship Id=\"rIdCommentsEx\" Type=\"http://schemas.microsoft.com/office/2011/relationships/commentsExtended\" Target=\"commentsExtended.xml\"/>");
    }
    if !m.endnotes.is_empty() {
        rels.push_str("<Relationship Id=\"rIdEndnotes\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes\" Target=\"endnotes.xml\"/>");
    }
    if !comments.is_empty() {
        rels.push_str("<Relationship Id=\"rIdComments\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"comments.xml\"/>");
    }
    for (k, l) in now.links.iter().enumerate() {
        rels.push_str(&format!(
            "<Relationship Id=\"rIdLink{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
            k + 1,
            esc(l)
        ));
    }
    for (_, footer, _, name) in &own_parts {
        let kind = if *footer { "footer" } else { "header" };
        rels.push_str(&format!("<Relationship Id=\"rId_{name}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{name}.xml\"/>"));
    }
    if multi_sec {
        for i in 0..n_sec {
            if shows(false, i) {
                rels.push_str(&format!(
                    "<Relationship Id=\"rIdHdrS{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/header\" Target=\"headerS{i}.xml\"/>"
                ));
            }
            if shows(true, i) {
                rels.push_str(&format!(
                    "<Relationship Id=\"rIdFtrS{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footerS{i}.xml\"/>"
                ));
            }
        }
    }
    {
        rels.push_str("<Relationship Id=\"rIdSettings\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings\" Target=\"settings.xml\"/>");
    }
    // word/document.xml
    let mut sb = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"",
    );
    if now.newer(m) {
        sb.push_str(
            " xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\" \
             xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" mc:Ignorable=\"w14 w15\"",
        );
    }
    sb.push('>');
    // The page colour comes before the body; Word shows it with displayBackgroundShape in the settings.
    if page_color != 0 {
        sb.push_str(&format!("<w:background w:color=\"{}\"/>", hex(page_color)));
    }
    sb.push_str("<w:body>");
    let mut image_no = 0usize;
    let mut sec_idx = 0usize;
    let mut blocks = controls::Open::default();
    let cell_pics = Pics::new("rIdCell");
    for (pi, p) in m.paras.iter().enumerate() {
        blocks.go(&p.control, &now, &mut sb);
        // A section break on a block paragraph rides in its w:pPr (a table gets a following empty
        // paragraph with the sectPr, the only place Word allows it after a table).
        let block_ppr = |sec_idx: usize| -> String {
            let sect = if p.section_break && multi_sec { format!("<w:sectPr>{}{}</w:sectPr>", sec_refs(sec_idx), page_xml(page_at(sec_idx), titled(sec_idx))) } else { String::new() };
            let inner = ppr_xml(m, p, None, false, &sect, &now);
            if inner.is_empty() {
                String::new()
            } else {
                format!("<w:pPr>{inner}</w:pPr>")
            }
        };
        // Bookmark and comment markers of this paragraph (a comment covers its whole paragraph).
        let my_bookmarks: Vec<(usize, &Bookmark)> = m.bookmarks.iter().enumerate().filter(|(_, b)| b.para == Some(pi) && !now.around.1.contains(&b.name)).collect();
        let here = |c: &Comment| c.para == Some(pi) && !now.around.1.contains(&crate::doc::comments::mark_of(&c.key));
        let mine: Vec<u32> = comments.iter().filter(|(c, _)| here(c) && c.key.is_empty()).map(|c| c.1).collect();
        // One of a file without words of its own, or whose words are gone, stays at a point.
        let points: Vec<u32> = comments.iter().filter(|(c, _)| here(c) && !c.key.is_empty()).map(|c| c.1).collect();
        let part = pi > 0 && goes_on(&m.paras[pi - 1], p);
        // A paragraph has no mark for a column break before it: the break is its first run.
        let mut marker_pre = if p.page_break && p.col_break && !part { break_run(p).to_string() } else { String::new() };
        for (bi, b) in &my_bookmarks {
            marker_pre.push_str(&format!("<w:bookmarkStart w:id=\"{}\" w:name=\"{}\"/>", 700 + bi, esc(&b.name)));
        }
        for k in &mine {
            marker_pre.push_str(&format!("<w:commentRangeStart w:id=\"{k}\"/>"));
        }
        let mut marker_post = String::new();
        for k in &mine {
            marker_post.push_str(&format!("<w:commentRangeEnd w:id=\"{k}\"/><w:r><w:commentReference w:id=\"{k}\"/></w:r>"));
        }
        for k in &points {
            marker_post.push_str(&format!("<w:r><w:commentReference w:id=\"{k}\"/></w:r>"));
        }
        for (bi, _) in &my_bookmarks {
            marker_post.push_str(&format!("<w:bookmarkEnd w:id=\"{}\"/>", 700 + bi));
        }
        marker_pre.push_str(&now.keeper.hidden(p));
        let whole = now.keeper.next(p);
        if !matches!(whole, Whole::Own) {
            if let Whole::Object(o) = whole {
                if p.image.is_some() && own_picture(p) {
                    image_no += 1;
                }
                let run = now.keeper.xml(o, &format!("rIdImg{image_no}"));
                sb.push_str(&format!("<w:p>{}{marker_pre}<w:r>{run}</w:r>{marker_post}</w:p>", block_ppr(sec_idx)));
            } else if p.section_break && multi_sec || !(marker_pre.is_empty() && marker_post.is_empty()) {
                sb.push_str(&format!("<w:p>{}{marker_pre}{marker_post}</w:p>", block_ppr(sec_idx)));
            }
            if p.section_break {
                sec_idx += 1;
            }
            continue;
        }
        if let Some(im) = &p.image {
            image_no += 1;
            sb.push_str(&image_xml(im, page_at(sec_idx).text_width() * EMU_PER_PT, image_no, &block_ppr(sec_idx), (&marker_pre, &marker_post)));
            if p.section_break {
                sec_idx += 1;
            }
            continue;
        }
        if let Some(tb) = &p.text_box {
            sb.push_str(&text_box_xml(tb, 500 + pi, &block_ppr(sec_idx), (&marker_pre, &marker_post)));
            if p.section_break {
                sec_idx += 1;
            }
            continue;
        }
        if let Some(t) = &p.table {
            if p.page_break {
                sb.push_str(&format!("<w:p>{}</w:p>", break_run(p)));
            }
            // A bookmark in the table that has no text there stands before the table.
            for (bi, b) in &my_bookmarks {
                sb.push_str(&format!("<w:bookmarkStart w:id=\"{0}\" w:name=\"{1}\"/><w:bookmarkEnd w:id=\"{0}\"/>", 700 + bi, esc(&b.name)));
            }
            sb.push_str(&table_xml(m, &nums, t, page_at(sec_idx), &cell_pics, &now));
            if p.section_break && multi_sec {
                sb.push_str(&format!("<w:p><w:pPr><w:sectPr>{}{}</w:sectPr></w:pPr></w:p>", sec_refs(sec_idx), page_xml(page_at(sec_idx), titled(sec_idx))));
            }
            if p.section_break {
                sec_idx += 1;
            }
            continue;
        }
        let sect = if p.section_break && multi_sec {
            let first_here = if first && sec_idx == 0 { first_refs } else { "" };
            format!("<w:sectPr>{}{first_here}{}</w:sectPr>", sec_refs(sec_idx), page_xml(page_at(sec_idx), titled(sec_idx)))
        } else {
            String::new()
        };
        let mut whole = None;
        if let Some((letters, rest)) = letters_apart(m, p) {
            sb.push_str(&format!("<w:p><w:pPr>{}</w:pPr>", ppr_xml(m, &letters, None, false, "", &now)));
            runs_into(m, &letters.runs, &now, &cell_pics, &mut sb);
            sb.push_str("</w:p>");
            match rest {
                Some(r) => whole = Some(r),
                None => continue,
            }
        }
        let (p, part) = whole.as_ref().map_or((p, part), |r| (r, false));
        if part && sb.ends_with("</w:p>") {
            sb.truncate(sb.len() - "</w:p>".len());
            sb.push_str(break_run(p));
        } else {
            sb.push_str(&format!("<w:p><w:pPr>{}</w:pPr>", ppr_xml(m, p, nums.get(p), false, &sect, &now)));
        }
        sb.push_str(&marker_pre);
        if let Some(im) = &p.mark {
            image_no += 1;
            sb.push_str(&mark_run(im, page_at(sec_idx).text_width() * EMU_PER_PT, image_no));
        }
        sb.extend(floats_of(p).map(|f| format!("<w:r>{}</w:r>", cell_pics.float(m, f, &now))));
        runs_into(m, &p.runs, &now, &cell_pics, &mut sb);
        sb.push_str(&marker_post);
        sb.push_str("</w:p>");
        if p.section_break {
            sec_idx += 1;
        }
    }
    blocks.go(&None, &now, &mut sb);
    if m.paras.is_empty() || m.paras.last().is_some_and(|p| p.table.is_some()) {
        sb.push_str("<w:p/>");
    }
    let first_final = first && (!multi_sec || breaks == 0);
    let titled_final = first_final || titled(sec_idx);
    sb.push_str(&format!(
        "<w:sectPr>{}{}{}{}</w:sectPr></w:body></w:document>",
        sec_refs(n_sec - 1),
        if first_final { first_refs } else { "" },
        page_xml(&m.looks.page, titled_final),
        ""
    ));

    // Assemble the package in the Kotlin writer's entry order.
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    macro_rules! put {
        ($name:expr, $body:expr) => {
            entries.push(($name.to_string(), $body.into_bytes()))
        };
    }
    // The types of the parts of objects are known only when they are written, so this part gets its end at the end.
    put!("[Content_Types].xml", content_types);
    put!(
        "_rels/.rels",
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
            .to_string()
    );
    rels.push_str(&cell_pics.rels());
    m.theme.iter().for_each(|t| now.keeper.theme(t));
    rels.push_str(&now.keeper.rels());
    rels.push_str("</Relationships>");
    put!("word/_rels/document.xml.rels", rels);
    for (id, im) in cell_pics.list.borrow().iter() {
        entries.push((format!("word/media/{}", Pics::name(id, im)), im.bytes.clone()));
    }
    if !m.fonts.is_empty() {
        let (table, font_rels, parts) = fonts_parts(&m.fonts);
        put!("word/fontTable.xml", table);
        put!("word/_rels/fontTable.xml.rels", font_rels);
        entries.extend(parts);
    }
    if !comments.is_empty() {
        let mut c = String::from(if threaded || comments.iter().any(|(c, _)| c.body.is_some()) {
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:comments xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
             xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" mc:Ignorable=\"w14\">"
        } else {
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:comments xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">"
        });
        for (k, (comment, number)) in comments.iter().enumerate() {
            let kept = comment.body.as_deref().filter(|b| b.text == comment.text);
            let initials: String = comment.author.split(' ').filter(|s| !s.is_empty()).filter_map(|s| s.chars().next()).take(3).collect();
            c.push_str(&format!(
                "<w:comment w:id=\"{number}\" w:author=\"{}\"{} w:initials=\"{}\">",
                esc(&comment.author),
                if trim(&comment.date).is_empty() { String::new() } else { format!(" w:date=\"{}\"", esc(&comment.date)) },
                esc(comment.body.as_deref().map(|b| &b.initials).filter(|i| !i.is_empty()).unwrap_or(&initials))
            ));
            if let Some(b) = kept.filter(|b| !b.xml.is_empty()) {
                // The last paragraph has the name of the comment.
                match b.xml.rfind("<w:p>").map(|a| (a, 4)).max(b.xml.rfind("<w:p ").map(|a| (a, 4))).filter(|_| threaded) {
                    Some((a, n)) => c.push_str(&format!("{} w14:paraId=\"{}\"{}", &b.xml[..a + n], para_id(k), &b.xml[a + n..])),
                    None => c.push_str(&b.xml),
                }
                c.push_str("</w:comment>");
                continue;
            }
            let lines: Vec<&str> = comment.text.split('\n').collect();
            for (li, line) in lines.iter().enumerate() {
                let id = if threaded && li + 1 == lines.len() { format!(" w14:paraId=\"{}\"", para_id(k)) } else { String::new() };
                c.push_str(&format!("<w:p{id}><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", esc(line)));
            }
            c.push_str("</w:comment>");
        }
        c.push_str("</w:comments>");
        put!("word/comments.xml", c);
        if threaded {
            let mut x = String::from(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w15:commentsEx xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
                 xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\" mc:Ignorable=\"w15\">",
            );
            for (k, (comment, _)) in comments.iter().enumerate() {
                let parent = comment.parent.and_then(|p| comment_at.iter().position(|&i| i == p)).filter(|&pk| pk != k);
                x.push_str(&format!(
                    "<w15:commentEx w15:paraId=\"{}\"{} w15:done=\"{}\"/>",
                    para_id(k),
                    parent.map(|pk| format!(" w15:paraIdParent=\"{}\"", para_id(pk))).unwrap_or_default(),
                    if comment.done { 1 } else { 0 }
                ));
            }
            x.push_str("</w15:commentsEx>");
            put!("word/commentsExtended.xml", x);
        }
    }
    let tw = (m.looks.page.text_width() * 20.0).round() as i32;
    // Each header and footer part: as the file had it, or its text with the picture and the line of the first model.
    let mut parts: Vec<(String, bool, u8, usize, &str, &str)> = Vec::new();
    if multi_sec {
        for i in 0..n_sec {
            let (h, f) = sec_heads.get(i).copied().unwrap_or(("", ""));
            if shows(false, i) {
                parts.push((format!("headerS{i}"), false, 0, i, h, &m.watermark));
            }
            if shows(true, i) {
                parts.push((format!("footerS{i}"), true, 0, i, f, ""));
            }
        }
    } else {
        if has_header {
            parts.push(("header1".into(), false, 0, 0, &m.header, &m.watermark));
        }
        if has_footer {
            parts.push(("footer1".into(), true, 0, 0, &m.footer, ""));
        }
    }
    if first {
        parts.push(("header2".into(), false, 1, 0, &m.first_header, &m.watermark));
        parts.push(("footer2".into(), true, 1, 0, &m.first_footer, ""));
    }
    if even {
        parts.push(("header3".into(), false, 2, 0, &m.even_header, &m.watermark));
        parts.push(("footer3".into(), true, 2, 0, &m.even_footer, ""));
    }
    for (i, footer, kind, name) in &own_parts {
        parts.push((name.clone(), *footer, *kind, *i, hf::text_of(m, *footer, i32::from(*kind), *i), if *footer { "" } else { &m.watermark }));
    }
    let mut object_types = now.keeper.types();
    entries.extend(now.keeper.take_parts());
    for (name, footer, kind, section, text, mark) in parts {
        const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">";
        if let Some(b) = body(footer, kind, section, text) {
            let pics = Pics::new("rIdHfPic");
            let own = controls::Now::with(Keeper::of("rIdHfKept", &b.paras, nums.of_boxes()).in_part(&name), &b.paras);
            put!(&format!("word/{name}.xml"), hf_body_xml(m, &nums, b, mark, page_at(section), &pics, &own));
            let kept = own.keeper.rels();
            object_types.push_str(&own.keeper.types());
            entries.extend(own.keeper.take_parts());
            if !pics.list.borrow().is_empty() || !kept.is_empty() {
                put!(&format!("word/_rels/{name}.xml.rels"), format!("{HEAD}{}{kept}</Relationships>", pics.rels().replace("Target=\"media/", &format!("Target=\"media/{name}_"))));
                for (id, im) in pics.list.borrow().iter() {
                    entries.push((format!("word/media/{name}_{}", Pics::name(id, im)), im.bytes.clone()));
                }
            }
            continue;
        }
        let tag = if footer { "ftr" } else { "hdr" };
        let art = if footer { &m.footer_art } else { &m.header_art };
        if multi_sec || kind != 0 {
            put!(&format!("word/{name}.xml"), hf_xml(tag, text, mark, tw));
            continue;
        }
        put!(&format!("word/{name}.xml"), hf_xml_art(tag, text, mark, tw, art));
        // Its picture is a part of its own, named in the header's or footer's relationships.
        if let Some(im) = art.pic.as_ref() {
            let file = format!("media/{tag}pic.{}", image_ext(im));
            put!(&format!("word/_rels/{name}.xml.rels"), format!("{HEAD}<Relationship Id=\"rIdHfPic\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{file}\"/></Relationships>"));
            entries.push((format!("word/{file}"), im.bytes.clone()));
        }
    }
    for (kind, texts, kept) in [("footnote", &m.footnotes, &now.notes.0), ("endnote", &m.endnotes, &now.notes.1)] {
        if texts.is_empty() {
            continue;
        }
        let (xml, links) = notes_xml(kind, texts, kept);
        put!(format!("word/{kind}s.xml"), xml);
        if !links.is_empty() {
            let of = |(id, to): &(String, String)| format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>", esc(to));
            put!(
                format!("word/_rels/{kind}s.xml.rels"),
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>", links.iter().map(of).collect::<String>())
            );
        }
    }
    // CT_Settings order: displayBackgroundShape, embedTrueTypeFonts, defaultTabStop, evenAndOddHeaders, compat.
    put!(
        "word/settings.xml",
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">{}{}{}{}<w:compat>{}{}\
             <w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat></w:settings>",
            if page_color != 0 { "<w:displayBackgroundShape/>" } else { "" },
            if m.fonts.is_empty() { "" } else { "<w:embedTrueTypeFonts/>" },
            if m.looks.tab > 0.0 { format!("<w:defaultTabStop w:val=\"{}\"/>", round(m.looks.tab * 20.0)) } else { String::new() },
            if even { "<w:evenAndOddHeaders/>" } else { "" },
            if m.looks.grid_cells { "<w:adjustLineHeightInTable/>" } else { "" },
            if m.looks.add_space { "<w:doNotUseHTMLParagraphAutoSpacing/>" } else { "" }
        )
    );
    put!("word/styles.xml", styles_xml(m));
    put!("word/numbering.xml", nums.xml(&m.looks));
    for (k, im) in images.iter().enumerate() {
        entries.push((format!("word/media/image{}.{}", k + 1, image_ext(im)), im.bytes.clone()));
    }
    put!("word/document.xml", sb);
    entries[0].1.extend_from_slice(format!("{object_types}</Types>").as_bytes());

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, body) in &entries {
        if zip.start_file(name, opts).is_err() || zip.write_all(body).is_err() {
            return Vec::new();
        }
    }
    zip.finish().map(|c| c.into_inner()).unwrap_or_default()
}
