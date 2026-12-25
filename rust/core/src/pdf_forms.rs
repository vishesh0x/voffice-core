//! AcroForm fields: reading, filling (with drawn appearances) and flattening.

use crate::pdf::{PageView, deref, f2, literal, load, overlay_doc, save, text_string, Overlay};
use crate::pdf_text::{CP1252_HIGH, HELVETICA};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream, StringFormat};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Check,
    Radio,
    Choice,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormField {
    /// Fully qualified name (parent names joined by dots).
    pub name: String,
    pub kind: FieldKind,
    /// Text, "true"/"false" for check boxes, the selected export value for radio buttons and choices.
    pub value: String,
    /// Export values of radio buttons and list/combo entries.
    pub options: Vec<String>,
    pub multiline: bool,
    pub read_only: bool,
    /// Zero-based page of the first widget, -1 when unknown.
    pub page: i32,
    /// Size of the first widget in points (0 when unknown): what a picture of the value should be drawn for.
    pub width: f32,
    pub height: f32,
    /// Acrobat date/time format (e.g. "dd/mm/yyyy") from the field's AFDate/AFTime format action; empty = not a date field.
    pub date_format: String,
    /// The field's name for people (/TU, the tooltip), such as "Your first name"; empty when the file has none.
    /// The full name is often a code like "topmostSubform[0].Page1[0].f1_01[0]".
    pub alt_name: String,
}

/// A picture of a field's value (straight RGBA), used as its appearance when the text cannot be drawn with the standard font
/// (Hindi, Arabic, CJK...). The value itself is still stored as text.
#[derive(Debug, Clone)]
pub struct FieldPicture {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Properties a field inherits from its ancestors.
#[derive(Default, Clone)]
struct Inherited {
    ft: Option<Vec<u8>>,
    ff: i64,
    v: Option<Object>,
    da: Option<Vec<u8>>,
    q: i64,
    opt: Option<Object>,
    /// JavaScript of the field's additional actions (/AA), where Acrobat puts its date format.
    js: Vec<String>,
}

/// The JavaScript strings of an /AA dictionary's actions.
fn aa_js(doc: &Document, d: &Dictionary) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(Object::Dictionary(aa)) = d.get(b"AA").map(|o| deref(doc, o)) {
        for (_, action) in aa.iter() {
            if let Object::Dictionary(a) = deref(doc, action) {
                if let Some(s) = string_of(doc, a, b"JS") {
                    out.push(s);
                }
            }
        }
    }
    out
}

/// The format in `AFDate_FormatEx("dd/mm/yyyy")` / `AFTime_KeystrokeEx(...)` and friends, if the script has one.
/// Acrobat writes the same format in the /F (format) and /K (keystroke) actions; either will do.
fn date_format_in(js: &[String]) -> String {
    for s in js {
        for f in ["AFDate_FormatEx", "AFDate_KeystrokeEx", "AFTime_FormatEx", "AFTime_KeystrokeEx"] {
            if let Some(at) = s.find(f) {
                let rest = &s[at + f.len()..];
                if let Some(open) = rest.find(['"', '\'']) {
                    let quote = rest.as_bytes()[open] as char;
                    let mut fmt = String::new();
                    let mut chars = rest[open + 1..].chars();
                    while let Some(c) = chars.next() {
                        if c == '\\' {
                            if let Some(n) = chars.next() { fmt.push(n); }
                        } else if c == quote {
                            break;
                        } else {
                            fmt.push(c);
                        }
                    }
                    if !fmt.trim().is_empty() {
                        return fmt;
                    }
                }
            }
        }
    }
    String::new()
}

struct Node {
    id: ObjectId,
    name: String,
    inh: Inherited,
    widgets: Vec<ObjectId>,
}

fn string_of(doc: &Document, d: &Dictionary, key: &[u8]) -> Option<String> {
    match d.get(key).ok().map(|o| deref(doc, o)) {
        Some(Object::String(s, _)) => Some(text_string(s)),
        _ => None,
    }
}

fn collect(doc: &Document, id: ObjectId, parent: &str, inh: &Inherited, out: &mut Vec<Node>, seen: &mut BTreeSet<ObjectId>, depth: usize) {
    if depth > 24 || !seen.insert(id) {
        return;
    }
    let Ok(d) = doc.get_dictionary(id) else { return };
    let mut inh = inh.clone();
    if let Some(Object::Name(n)) = d.get(b"FT").ok().map(|o| deref(doc, o)) {
        inh.ft = Some(n.clone());
    }
    if let Some(v) = d.get(b"Ff").ok().map(|o| deref(doc, o)).and_then(crate::pdf::as_i64) {
        inh.ff = v;
    }
    if let Ok(v) = d.get(b"V") {
        inh.v = Some(deref(doc, v).clone());
    }
    if let Some(Object::String(s, _)) = d.get(b"DA").ok().map(|o| deref(doc, o)) {
        inh.da = Some(s.clone());
    }
    if let Some(q) = d.get(b"Q").ok().map(|o| deref(doc, o)).and_then(crate::pdf::as_i64) {
        inh.q = q;
    }
    if let Ok(o) = d.get(b"Opt") {
        inh.opt = Some(deref(doc, o).clone());
    }
    inh.js.extend(aa_js(doc, d));
    let name = match string_of(doc, d, b"T") {
        Some(t) if parent.is_empty() => t,
        Some(t) => format!("{parent}.{t}"),
        None => parent.to_string(),
    };
    let kids: Vec<ObjectId> = match d.get(b"Kids").map(|o| deref(doc, o)) {
        Ok(Object::Array(a)) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
        _ => Vec::new(),
    };
    let is_field = |k: &ObjectId| doc.get_dictionary(*k).map(|kd| kd.has(b"T")).unwrap_or(false);
    let (field_kids, widget_kids): (Vec<ObjectId>, Vec<ObjectId>) = kids.iter().partition(|k| is_field(k));
    for k in &field_kids {
        collect(doc, *k, &name, &inh, out, seen, depth + 1);
    }
    if kids.is_empty() || !widget_kids.is_empty() {
        out.push(Node { id, name, inh, widgets: if kids.is_empty() { vec![id] } else { widget_kids } });
    }
}

fn acroform(doc: &Document) -> Option<Dictionary> {
    let root = doc.trailer.get(b"Root").ok()?.as_reference().ok()?;
    match doc.get_dictionary(root).ok()?.get(b"AcroForm").map(|o| deref(doc, o)) {
        Ok(Object::Dictionary(d)) => Some(d.clone()),
        _ => None,
    }
}

/// The message for a form made only with XFA (Adobe LiveCycle), which has no normal fields to fill.
pub const XFA_ONLY: &str = "This form is an XFA form, which Voffice cannot fill. Open it in the program it was made for";

/// True when the form has an XFA part (Adobe LiveCycle forms). With no normal fields, Voffice cannot fill it.
pub fn has_xfa(bytes: &[u8]) -> Result<bool, String> {
    Ok(acroform(&load(bytes)?).is_some_and(|af| af.has(b"XFA")))
}

fn drop_xfa(doc: &mut Document) {
    let Some(root) = doc.trailer.get(b"Root").ok().and_then(|r| r.as_reference().ok()) else { return };
    let af_ref = doc.get_dictionary(root).ok().and_then(|c| c.get(b"AcroForm").ok()).and_then(|o| o.as_reference().ok());
    let target = match af_ref {
        Some(id) => doc.get_object_mut(id).ok().and_then(|o| o.as_dict_mut().ok()),
        None => doc.get_object_mut(root).ok().and_then(|o| o.as_dict_mut().ok()).and_then(|c| c.get_mut(b"AcroForm").ok()).and_then(|o| o.as_dict_mut().ok()),
    };
    if let Some(af) = target {
        af.remove(b"XFA");
    }
    if let Ok(Object::Dictionary(cat)) = doc.get_object_mut(root) {
        cat.remove(b"NeedsRendering");
    }
}

fn nodes(doc: &Document) -> Vec<Node> {
    let Some(af) = acroform(doc) else { return Vec::new() };
    let mut inh = Inherited::default();
    if let Some(Object::String(s, _)) = af.get(b"DA").ok().map(|o| deref(doc, o)) {
        inh.da = Some(s.clone());
    }
    let fields: Vec<ObjectId> = match af.get(b"Fields").map(|o| deref(doc, o)) {
        Ok(Object::Array(a)) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
        _ => Vec::new(),
    };
    let (mut out, mut seen) = (Vec::new(), BTreeSet::new());
    for f in fields {
        collect(doc, f, "", &inh, &mut out, &mut seen, 0);
    }
    out
}

fn kind_of(n: &Node) -> Option<FieldKind> {
    match n.inh.ft.as_deref()? {
        b"Tx" => Some(FieldKind::Text),
        b"Ch" => Some(FieldKind::Choice),
        b"Btn" if n.inh.ff & (1 << 16) != 0 => None, // push button
        b"Btn" if n.inh.ff & (1 << 15) != 0 => Some(FieldKind::Radio),
        b"Btn" => Some(FieldKind::Check),
        _ => None, // signatures and anything unknown
    }
}

/// Names of the appearance states of a widget other than "Off".
fn on_states(doc: &Document, widget: ObjectId) -> Vec<String> {
    let Ok(w) = doc.get_dictionary(widget) else { return Vec::new() };
    let ap = match w.get(b"AP").map(|o| deref(doc, o)) {
        Ok(Object::Dictionary(d)) => d,
        _ => return Vec::new(),
    };
    match ap.get(b"N").map(|o| deref(doc, o)) {
        Ok(Object::Dictionary(states)) => states.iter().map(|(k, _)| String::from_utf8_lossy(k).to_string()).filter(|k| k != "Off").collect(),
        _ => Vec::new(),
    }
}

fn options_of(doc: &Document, opt: &Option<Object>) -> Vec<String> {
    let Some(Object::Array(a)) = opt else { return Vec::new() };
    a.iter()
        .filter_map(|o| match deref(doc, o) {
            Object::String(s, _) => Some(text_string(s)),
            Object::Array(pair) => match pair.first().map(|e| deref(doc, e)) {
                Some(Object::String(s, _)) => Some(text_string(s)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn widget_pages(doc: &Document) -> BTreeMap<ObjectId, usize> {
    let mut map = BTreeMap::new();
    for (i, pid) in doc.get_pages().values().enumerate() {
        if let Ok(page) = doc.get_dictionary(*pid) {
            if let Ok(Object::Array(a)) = page.get(b"Annots").map(|o| deref(doc, o)) {
                for o in a {
                    if let Ok(id) = o.as_reference() {
                        map.entry(id).or_insert(i);
                    }
                }
            }
        }
    }
    map
}

/// A box of a form field on a page. A field with radio buttons has one for each button.
#[derive(Debug, Clone, PartialEq)]
pub struct Widget {
    /// The name of its field, as in [`FormField::name`].
    pub field: String,
    pub page: usize,
    /// On the page as shown: left, top, right, bottom (0..1, origin top left).
    pub rect: (f32, f32, f32, f32),
    /// The value that a check box or a radio button gives when it is on.
    pub on: String,
}

/// Where the fields are on the pages, in the order of the fields.
pub fn widgets(bytes: &[u8]) -> Result<Vec<Widget>, String> {
    let doc = load(bytes)?;
    let pages = widget_pages(&doc);
    let views: Vec<PageView> = doc.get_pages().values().map(|id| crate::pdf::flat_page(&doc, *id).map(|p| PageView::of(&doc, &p)).unwrap_or(PageView { x0: 0.0, y0: 0.0, w: 595.0, h: 842.0, rot: 0 })).collect();
    let mut out = Vec::new();
    for n in nodes(&doc).iter().filter(|n| kind_of(n).is_some() && !n.name.is_empty()) {
        for w in &n.widgets {
            let (Some(page), Ok(d)) = (pages.get(w).copied(), doc.get_dictionary(*w)) else { continue };
            let (Some(r), Some(view)) = (rect_of(&doc, d), views.get(page)) else { continue };
            let (a, b) = (view.shown(r.0, r.1), view.shown(r.2, r.3));
            let on = on_states(&doc, *w).into_iter().next().unwrap_or_default();
            out.push(Widget { field: n.name.clone(), page, rect: (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)), on });
        }
    }
    Ok(out)
}

/// The fillable fields of a document (text, check boxes, radio buttons, choices).
pub fn read_fields(bytes: &[u8]) -> Result<Vec<FormField>, String> {
    let doc = load(bytes)?;
    let pages = widget_pages(&doc);
    let mut out = Vec::new();
    for n in nodes(&doc) {
        let Some(kind) = kind_of(&n) else { continue };
        if n.name.is_empty() {
            continue;
        }
        let page = n.widgets.first().and_then(|w| pages.get(w)).map(|&p| p as i32).unwrap_or(-1);
        let widget_dict = doc.get_dictionary(n.widgets.first().copied().unwrap_or(n.id)).ok();
        let (value, options) = match kind {
            FieldKind::Text => (
                match &n.inh.v {
                    Some(Object::String(s, _)) => text_string(s),
                    _ => String::new(),
                },
                Vec::new(),
            ),
            FieldKind::Check => {
                let on = match &n.inh.v {
                    Some(Object::Name(v)) => v.as_slice() != b"Off",
                    _ => widget_dict
                        .and_then(|w| w.get(b"AS").ok())
                        .map(|o| matches!(deref(&doc, o), Object::Name(a) if a.as_slice() != b"Off"))
                        .unwrap_or(false),
                };
                (on.to_string(), Vec::new())
            }
            FieldKind::Radio => {
                let mut opts: Vec<String> = Vec::new();
                for w in &n.widgets {
                    for s in on_states(&doc, *w) {
                        if !opts.contains(&s) {
                            opts.push(s);
                        }
                    }
                }
                let v = match &n.inh.v {
                    Some(Object::Name(v)) if v.as_slice() != b"Off" => String::from_utf8_lossy(v).to_string(),
                    _ => String::new(),
                };
                (v, opts)
            }
            FieldKind::Choice => {
                let v = match &n.inh.v {
                    Some(Object::String(s, _)) => text_string(s),
                    Some(Object::Array(a)) => a.first().and_then(|o| if let Object::String(s, _) = deref(&doc, o) { Some(text_string(s)) } else { None }).unwrap_or_default(),
                    _ => String::new(),
                };
                (v, options_of(&doc, &n.inh.opt))
            }
        };
        let (width, height) = widget_dict.and_then(|w| rect_of(&doc, w)).map(|(x0, y0, x1, y1)| ((x1 - x0).abs(), (y1 - y0).abs())).unwrap_or((0.0, 0.0));
        // The date format may sit on the field or on its widget.
        let mut js = n.inh.js.clone();
        if let Some(w) = widget_dict {
            js.extend(aa_js(&doc, w));
        }
        let date_format = if kind == FieldKind::Text { date_format_in(&js) } else { String::new() };
        let alt_name = [Some(n.id), n.widgets.first().copied()]
            .into_iter()
            .flatten()
            .filter_map(|id| doc.get_dictionary(id).ok())
            .find_map(|d| match d.get(b"TU").map(|o| deref(&doc, o)) {
                Ok(Object::String(s, _)) => Some(text_string(s).trim().to_string()).filter(|t| !t.is_empty()),
                _ => None,
            })
            .unwrap_or_default();
        out.push(FormField { name: n.name.clone(), kind, value, options, multiline: n.inh.ff & (1 << 12) != 0 && kind == FieldKind::Text, read_only: n.inh.ff & 1 != 0, page, width, height, date_format, alt_name });
    }
    Ok(out)
}

// ------------------------------------------------------------------ filling

pub struct FillResult {
    pub bytes: Vec<u8>,
    /// Fields that could not take the value (or whose appearance could not be drawn).
    pub skipped: Vec<String>,
}

/// WinAnsi byte for a character Helvetica can draw.
fn win_ansi(c: char) -> Option<u8> {
    let u = c as u32;
    match u {
        32..=126 | 160..=255 => Some(u as u8),
        _ => CP1252_HIGH.iter().position(|&h| h == c).map(|i| 0x80 + i as u8),
    }
}

fn helv_width(b: u8) -> f32 {
    if (32..=126).contains(&b) { HELVETICA[(b - 32) as usize] as f32 } else { 556.0 }
}

fn text_width(s: &[u8], size: f32) -> f32 {
    s.iter().map(|&b| helv_width(b)).sum::<f32>() * size / 1000.0
}

fn encode_text(s: &str) -> Object {
    if s.chars().all(|c| matches!(c as u32, 32..=126 | 160..=255)) {
        Object::String(s.chars().map(|c| c as u32 as u8).collect(), StringFormat::Literal)
    } else {
        let mut b = vec![0xFE, 0xFF];
        for u in s.encode_utf16() {
            b.extend(u.to_be_bytes());
        }
        Object::String(b, StringFormat::Literal)
    }
}

fn rect_of(doc: &Document, w: &Dictionary) -> Option<(f32, f32, f32, f32)> {
    let Ok(Object::Array(a)) = w.get(b"Rect").map(|o| deref(doc, o)) else { return None };
    let v: Vec<f32> = a.iter().filter_map(|o| crate::pdf::number(deref(doc, o))).collect();
    (v.len() == 4).then(|| (v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])))
}

fn color_ops(doc: &Document, arr: &Object, stroke: bool) -> Option<String> {
    let Object::Array(a) = deref(doc, arr) else { return None };
    let v: Vec<f32> = a.iter().filter_map(|o| crate::pdf::number(deref(doc, o))).collect();
    let op = match (v.len(), stroke) {
        (1, false) => "g",
        (1, true) => "G",
        (3, false) => "rg",
        (3, true) => "RG",
        (4, false) => "k",
        (4, true) => "K",
        _ => return None,
    };
    Some(format!("{} {op}", v.iter().map(|x| format!("{x:.3}")).collect::<Vec<_>>().join(" ")))
}

/// Draws the text of a field into a new appearance stream; None when a character cannot be shown with Helvetica.
fn text_appearance(doc: &mut Document, widget: ObjectId, text: &str, multiline: bool, da: &Option<Vec<u8>>, q: i64, font: ObjectId) -> Option<ObjectId> {
    let encoded: Vec<u8> = text.chars().filter(|c| *c != '\r').map(|c| if c == '\n' { Some(b'\n') } else { win_ansi(c) }).collect::<Option<Vec<u8>>>()?;
    let w = doc.get_dictionary(widget).ok()?.clone();
    let (x0, y0, x1, y1) = rect_of(doc, &w)?;
    let (bw, bh) = (x1 - x0, y1 - y0);
    if bw <= 0.0 || bh <= 0.0 {
        return None;
    }
    let da = String::from_utf8_lossy(da.as_deref().unwrap_or(b"/Helv 0 Tf 0 g")).to_string();
    let toks: Vec<&str> = da.split_whitespace().collect();
    let mut size = toks.iter().position(|t| *t == "Tf").and_then(|i| i.checked_sub(1)).and_then(|i| toks[i].parse::<f32>().ok()).unwrap_or(0.0);
    let color = ["g", "rg", "k"]
        .iter()
        .find_map(|op| toks.iter().position(|t| t == op).map(|i| (i, *op)))
        .map(|(i, op)| {
            let n = match op {
                "g" => 1,
                "rg" => 3,
                _ => 4,
            };
            format!("{} {op}", toks[i.saturating_sub(n)..i].join(" "))
        })
        .unwrap_or_else(|| "0 g".into());
    let mk = match w.get(b"MK").map(|o| deref(doc, o)) {
        Ok(Object::Dictionary(d)) => Some(d.clone()),
        _ => None,
    };
    let border = w
        .get(b"BS")
        .ok()
        .and_then(|o| match deref(doc, o) {
            Object::Dictionary(d) => d.get(b"W").ok().and_then(|o| crate::pdf::number(deref(doc, o))),
            _ => None,
        })
        .unwrap_or(1.0);
    let pad = border.max(0.0) + 2.0;
    if size <= 0.0 {
        size = if multiline { 12.0 } else { ((bh - 2.0 * pad) * 0.85).clamp(4.0, 12.0) };
    }
    let mut c: Vec<u8> = Vec::new();
    if let Some(mk) = &mk {
        if let Some(bg) = mk.get(b"BG").ok().and_then(|o| color_ops(doc, o, false)) {
            c.extend(format!("q {bg} 0 0 {} {} re f Q\n", f2(bw), f2(bh)).bytes());
        }
        if let (Some(bc), true) = (mk.get(b"BC").ok().and_then(|o| color_ops(doc, o, true)), border > 0.0) {
            c.extend(format!("q {bc} {} w {} {} {} {} re S Q\n", f2(border), f2(border / 2.0), f2(border / 2.0), f2(bw - border), f2(bh - border)).bytes());
        }
    }
    // Lines: explicit breaks, and for multi-line fields word wrapping to the field width.
    let avail = bw - 2.0 * pad;
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for raw in encoded.split(|&b| b == b'\n') {
        if !multiline || text_width(raw, size) <= avail {
            lines.push(raw.to_vec());
            continue;
        }
        let mut cur: Vec<u8> = Vec::new();
        for word in raw.split(|&b| b == b' ') {
            let mut trial = cur.clone();
            if !trial.is_empty() {
                trial.push(b' ');
            }
            trial.extend(word);
            if text_width(&trial, size) > avail && !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
                cur = word.to_vec();
            } else {
                cur = trial;
            }
        }
        lines.push(cur);
    }
    if !multiline {
        lines.truncate(1);
    }
    c.extend(format!("/Tx BMC q 1 1 {} {} re W n BT {color} /Helv {} Tf\n", f2(bw - 2.0), f2(bh - 2.0), f2(size)).bytes());
    let lead = size * 1.15;
    let first_y = if multiline { bh - pad - size * 0.9 } else { (bh - size) / 2.0 + size * 0.22 };
    let mut prev = (0.0f32, 0.0f32);
    for (i, line) in lines.iter().enumerate() {
        let tw = text_width(line, size);
        let x = match q {
            1 => (bw - tw) / 2.0,
            2 => bw - pad - tw,
            _ => pad,
        };
        let y = first_y - lead * i as f32;
        c.extend(format!("{} {} Td (", f2(x - prev.0), f2(y - prev.1)).bytes());
        // `literal` takes Latin-1 text; WinAnsi bytes above 127 are written as octal escapes.
        c.extend(literal(&line.iter().map(|&b| b as char).collect::<String>()));
        c.extend(b") Tj\n");
        prev = (x, y);
    }
    c.extend(b"ET Q EMC\n");
    let stream = Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), Object::from(bw), Object::from(bh)],
            "Resources" => dictionary! { "Font" => dictionary! { "Helv" => font } },
        },
        c,
    );
    Some(doc.add_object(stream))
}

/// An appearance that draws [pic] over the whole widget.
fn picture_appearance(doc: &mut Document, widget: ObjectId, pic: &FieldPicture) -> Option<ObjectId> {
    let w = doc.get_dictionary(widget).ok()?.clone();
    let (x0, y0, x1, y1) = rect_of(doc, &w)?;
    let (bw, bh) = (x1 - x0, y1 - y0);
    if bw <= 0.0 || bh <= 0.0 {
        return None;
    }
    let img = crate::pdf::rgba_xobject(doc, &pic.rgba, pic.width, pic.height).ok()?;
    let c = format!("/Tx BMC q {} 0 0 {} 0 0 cm /Im0 Do Q EMC\n", f2(bw), f2(bh)).into_bytes();
    let stream = Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), Object::from(bw), Object::from(bh)],
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => img } },
        },
        c,
    );
    Some(doc.add_object(stream))
}

fn set_appearance(doc: &mut Document, widget: ObjectId, ap: ObjectId) {
    if let Ok(Object::Dictionary(w)) = doc.get_object_mut(widget) {
        w.set("AP", Object::Dictionary(dictionary! { "N" => ap }));
    }
}

fn field_dict_mut(doc: &mut Document, id: ObjectId) -> Option<&mut Dictionary> {
    match doc.get_object_mut(id) {
        Ok(Object::Dictionary(d)) => Some(d),
        _ => None,
    }
}

/// Sets field values and draws their appearances. With `flatten` (and nothing skipped) the form is burned into the pages.
pub fn fill(bytes: &[u8], values: &BTreeMap<String, String>, flatten: bool) -> Result<FillResult, String> {
    fill_with(bytes, values, flatten, &BTreeMap::new())
}

/// Like [fill]; a text or choice value the standard font cannot draw takes its picture from [pictures] (by field name) instead of
/// being skipped.
pub fn fill_with(bytes: &[u8], values: &BTreeMap<String, String>, flatten: bool, pictures: &BTreeMap<String, FieldPicture>) -> Result<FillResult, String> {
    let mut doc = load(bytes)?;
    let Some(af) = acroform(&doc) else { return Err("This PDF has no form fields.".into()) };
    if af.has(b"XFA") {
        if nodes(&doc).is_empty() {
            return Err(XFA_ONLY.into());
        }
        // A form with both XFA and normal fields: readers that know XFA (Adobe's) show the XFA data and would not show
        // the new values. Drop the XFA part, so every reader shows the normal fields (what pdf.js and PDFBox do too).
        drop_xfa(&mut doc);
    }
    let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let mut skipped: Vec<String> = Vec::new();
    for n in nodes(&doc) {
        let Some(v) = values.get(&n.name) else { continue };
        let Some(kind) = kind_of(&n) else { continue };
        let ok = match kind {
            FieldKind::Text => {
                let multiline = n.inh.ff & (1 << 12) != 0;
                if let Some(d) = field_dict_mut(&mut doc, n.id) {
                    d.set("V", encode_text(v));
                }
                let mut all = true;
                for w in &n.widgets {
                    let ap = text_appearance(&mut doc, *w, v, multiline, &n.inh.da, n.inh.q, font).or_else(|| pictures.get(&n.name).and_then(|p| picture_appearance(&mut doc, *w, p)));
                    match ap {
                        Some(ap) => set_appearance(&mut doc, *w, ap),
                        None => all = false,
                    }
                }
                all
            }
            FieldKind::Choice => {
                let opts = options_of(&doc, &n.inh.opt);
                if !v.is_empty() && !opts.contains(v) {
                    false
                } else {
                    if let Some(d) = field_dict_mut(&mut doc, n.id) {
                        d.set("V", encode_text(v));
                        d.remove(b"I");
                    }
                    let mut all = true;
                    for w in &n.widgets {
                        let ap = text_appearance(&mut doc, *w, v, false, &n.inh.da, n.inh.q, font).or_else(|| pictures.get(&n.name).and_then(|p| picture_appearance(&mut doc, *w, p)));
                        match ap {
                            Some(ap) => set_appearance(&mut doc, *w, ap),
                            None => all = false,
                        }
                    }
                    all
                }
            }
            FieldKind::Check => {
                let on = v == "true";
                let name = n.widgets.iter().flat_map(|w| on_states(&doc, *w)).next().unwrap_or_else(|| "Yes".into());
                let state = if on { name } else { "Off".into() };
                if let Some(d) = field_dict_mut(&mut doc, n.id) {
                    d.set("V", Object::Name(state.clone().into_bytes()));
                }
                for w in &n.widgets {
                    if let Some(d) = field_dict_mut(&mut doc, *w) {
                        d.set("AS", Object::Name(state.clone().into_bytes()));
                    }
                }
                true
            }
            FieldKind::Radio => {
                let wanted: Vec<(ObjectId, bool)> = n.widgets.iter().map(|w| (*w, on_states(&doc, *w).iter().any(|s| s == v))).collect();
                if !wanted.iter().any(|w| w.1) {
                    false
                } else {
                    if let Some(d) = field_dict_mut(&mut doc, n.id) {
                        d.set("V", Object::Name(v.clone().into_bytes()));
                    }
                    for (w, on) in wanted {
                        if let Some(d) = field_dict_mut(&mut doc, w) {
                            d.set("AS", Object::Name(if on { v.clone() } else { "Off".into() }.into_bytes()));
                        }
                    }
                    true
                }
            }
        };
        if !ok {
            skipped.push(n.name.clone());
        }
    }
    // Make the Helvetica resource known to the form, and let viewers redraw what we could not.
    let root = doc.trailer.get(b"Root").map_err(|e| e.to_string())?.as_reference().map_err(|e| e.to_string())?;
    let af_ref = doc.get_dictionary(root).ok().and_then(|c| c.get(b"AcroForm").ok().cloned());
    let af_id = match af_ref {
        Some(Object::Reference(id)) => Some(id),
        _ => None,
    };
    let need = !skipped.is_empty();
    let patch = |d: &mut Dictionary| {
        d.set("NeedAppearances", Object::Boolean(need));
        let mut dr = match d.get(b"DR") {
            Ok(Object::Dictionary(x)) => x.clone(),
            _ => Dictionary::new(),
        };
        let mut fonts = match dr.get(b"Font") {
            Ok(Object::Dictionary(x)) => x.clone(),
            _ => Dictionary::new(),
        };
        if !fonts.has(b"Helv") {
            fonts.set("Helv", Object::Reference(font));
        }
        dr.set("Font", Object::Dictionary(fonts));
        d.set("DR", Object::Dictionary(dr));
    };
    match af_id {
        Some(id) => {
            if let Some(d) = field_dict_mut(&mut doc, id) {
                patch(d);
            }
        }
        None => {
            if let Some(Object::Dictionary(cat)) = doc.objects.get_mut(&root) {
                if let Ok(Object::Dictionary(d)) = cat.get_mut(b"AcroForm") {
                    patch(d);
                }
            }
        }
    }
    if flatten && skipped.is_empty() {
        flatten_form(&mut doc)?;
    }
    Ok(FillResult { bytes: save(doc)?, skipped })
}

/// Appearance stream (normal state) of a widget.
fn normal_appearance(doc: &Document, w: &Dictionary) -> Option<ObjectId> {
    let ap = match w.get(b"AP").map(|o| deref(doc, o)) {
        Ok(Object::Dictionary(ap)) => ap.get(b"N").ok().cloned()?,
        _ => return None,
    };
    let state = w.get(b"AS").ok().and_then(|o| if let Object::Name(n) = deref(doc, o) { Some(n.clone()) } else { None });
    let pick = |states: &Dictionary| state.as_ref().and_then(|s| states.get(s).ok()).and_then(|o| o.as_reference().ok());
    match ap {
        Object::Reference(id) => match doc.get_object(id) {
            Ok(Object::Stream(_)) => Some(id),
            Ok(Object::Dictionary(states)) => pick(states),
            _ => None,
        },
        Object::Dictionary(states) => pick(&states),
        _ => None,
    }
}

/// Burns the whole form into the pages for a redaction, and removes every object of it: a field of one page holds the fields of all
/// the others through its parent. A value that no appearance shows yet is drawn first.
pub(crate) fn burn_in(doc: &mut Document) -> Result<(), String> {
    if acroform(doc).is_none() {
        return Ok(());
    }
    let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    for n in nodes(doc) {
        let (Some(FieldKind::Text | FieldKind::Choice), Some(Object::String(v, _))) = (kind_of(&n), &n.inh.v) else { continue };
        let (v, multiline) = (text_string(v), n.inh.ff & (1 << 12) != 0);
        for w in n.widgets.iter().filter(|_| !v.is_empty()) {
            if doc.get_dictionary(*w).is_ok_and(|d| normal_appearance(doc, d).is_none()) {
                if let Some(ap) = text_appearance(doc, *w, &v, multiline, &n.inh.da, n.inh.q, font) {
                    set_appearance(doc, *w, ap);
                }
            }
        }
    }
    let mut todo: Vec<ObjectId> = match acroform(doc).as_ref().and_then(|a| a.get(b"Fields").ok()).map(|o| deref(doc, o)) {
        Some(Object::Array(a)) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
        _ => Vec::new(),
    };
    flatten_form(doc)?;
    while let Some(id) = todo.pop() {
        if let Some(Object::Dictionary(d)) = doc.objects.remove(&id) {
            if let Ok(Object::Array(a)) = d.get(b"Kids").map(|o| deref(doc, o)) {
                todo.extend(a.iter().filter_map(|o| o.as_reference().ok()));
            }
        }
    }
    Ok(())
}

/// Burns every widget's normal appearance into its page and removes the widgets and the form.
fn flatten_form(doc: &mut Document) -> Result<(), String> {
    let widgets: BTreeSet<ObjectId> = nodes(doc).iter().flat_map(|n| n.widgets.clone()).collect();
    struct Draw {
        matrix: [f32; 6],
        ap: ObjectId,
    }
    let page_ids: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    let mut by_page: BTreeMap<usize, Vec<Draw>> = BTreeMap::new();
    for (index, pid) in page_ids.iter().enumerate() {
        let annots: Vec<ObjectId> = match doc.get_dictionary(*pid).ok().and_then(|p| p.get(b"Annots").ok()).map(|o| deref(doc, o)) {
            Some(Object::Array(a)) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
            _ => Vec::new(),
        };
        for a in annots.iter().filter(|a| widgets.contains(a)) {
            let Ok(w) = doc.get_dictionary(*a) else { continue };
            let flags = w.get(b"F").ok().map(|o| deref(doc, o)).and_then(crate::pdf::as_i64).unwrap_or(0);
            if flags & (2 | 32) != 0 {
                continue; // hidden or not viewable
            }
            let Some((rx0, ry0, rx1, ry1)) = rect_of(doc, w) else { continue };
            let Some(ap_id) = normal_appearance(doc, w) else { continue };
            let Ok(Object::Stream(ap)) = doc.get_object(ap_id) else { continue };
            let nums = |key: &[u8]| -> Vec<f32> {
                match ap.dict.get(key).map(|o| deref(doc, o)) {
                    Ok(Object::Array(b)) => b.iter().filter_map(|o| crate::pdf::number(deref(doc, o))).collect(),
                    _ => Vec::new(),
                }
            };
            let bbox = nums(b"BBox");
            let m = Some(nums(b"Matrix")).filter(|m| m.len() == 6).unwrap_or_else(|| vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            if bbox.len() != 4 {
                continue;
            }
            // Bounds of the box after the form matrix, then the scale and shift that fit it onto the widget rectangle.
            let corners = [(bbox[0], bbox[1]), (bbox[2], bbox[1]), (bbox[0], bbox[3]), (bbox[2], bbox[3])].map(|(x, y)| (x * m[0] + y * m[2] + m[4], x * m[1] + y * m[3] + m[5]));
            let (tx0, tx1) = (corners.iter().map(|c| c.0).fold(f32::MAX, f32::min), corners.iter().map(|c| c.0).fold(f32::MIN, f32::max));
            let (ty0, ty1) = (corners.iter().map(|c| c.1).fold(f32::MAX, f32::min), corners.iter().map(|c| c.1).fold(f32::MIN, f32::max));
            if tx1 - tx0 <= 0.0 || ty1 - ty0 <= 0.0 {
                continue;
            }
            let (sx, sy) = ((rx1 - rx0) / (tx1 - tx0), (ry1 - ry0) / (ty1 - ty0));
            by_page.entry(index).or_default().push(Draw { matrix: [sx, 0.0, 0.0, sy, rx0 - tx0 * sx, ry0 - ty0 * sy], ap: ap_id });
        }
    }
    overlay_doc(doc, None, |_, _, i, _| {
        let list = by_page.get(&i)?;
        let mut ov = Overlay::default();
        for (k, d) in list.iter().enumerate() {
            let name = format!("DocFlat{k}");
            let m = d.matrix.map(f2);
            ov.content.extend(format!("q {} {} {} {} {} {} cm /{name} Do Q\n", m[0], m[1], m[2], m[3], m[4], m[5]).bytes());
            ov.xobjects.push((name, d.ap));
        }
        Some(ov)
    })?;
    // Remove the widgets from the pages and the form from the catalog.
    for pid in &page_ids {
        let keep: Option<Vec<Object>> = match doc.get_dictionary(*pid).ok().and_then(|p| p.get(b"Annots").ok()).map(|o| deref(doc, o)) {
            Some(Object::Array(a)) => Some(a.iter().filter(|o| o.as_reference().map(|r| !widgets.contains(&r)).unwrap_or(true)).cloned().collect()),
            _ => None,
        };
        if let (Some(keep), Some(d)) = (keep, field_dict_mut(doc, *pid)) {
            if keep.is_empty() {
                d.remove(b"Annots");
            } else {
                d.set("Annots", Object::Array(keep));
            }
        }
    }
    let root = doc.trailer.get(b"Root").map_err(|e| e.to_string())?.as_reference().map_err(|e| e.to_string())?;
    if let Some(cat) = field_dict_mut(doc, root) {
        cat.remove(b"AcroForm");
    }
    Ok(())
}
