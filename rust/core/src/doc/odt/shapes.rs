//! Shapes and charts of a document as elements of a text file. The writer of presentations makes the shapes; their text is
//! that of the document.
use super::*;
use crate::doc::around::Side;
use crate::doc::art::{Drawing, Float};
use crate::doc::geo::Wrap;
use crate::slides::model::{Deck, SLine, SlideM};

/// The mark that stands for the text of a shape until it is written.
const TEXT_MARK: char = '\u{E0FE}';

/// The value of style:wrap for an object with text beside it.
pub(super) fn beside(s: Side) -> &'static str {
    match s {
        Side::Left => "left",
        Side::Right => "right",
        Side::Larger => "biggest",
        _ => "parallel",
    }
}

/// Where a drawing stands is a matter of its outermost element and of the style of that.
fn place_of(at: Option<&Float>) -> String {
    match at {
        None => " style:vertical-pos=\"top\" style:vertical-rel=\"baseline\"".to_string(),
        Some(f) => {
            let wrap = match f.wrap {
                Wrap::None => "run-through",
                Wrap::Square => beside(f.side),
                Wrap::TopBottom => "none",
            };
            format!(
                " style:wrap=\"{wrap}\" style:run-through=\"{}\" fo:margin-left=\"{}\" fo:margin-top=\"{}\" fo:margin-right=\"{}\" fo:margin-bottom=\"{}\"{}{}",
                if f.behind { "background" } else { "foreground" },
                n_pt(f.room[0]),
                n_pt(f.room[1]),
                n_pt(f.room[2]),
                n_pt(f.room[3]),
                place_xml::spot_xml(&f.x, ["from-left", "left", "center", "right"], "horizontal"),
                place_xml::spot_xml(&f.y, ["from-top", "top", "middle", "bottom"], "vertical")
            )
        }
    }
}

/// The forms with the controls that stand in the text.
pub(super) fn forms_xml<'a>(all: impl Iterator<Item = &'a (String, String)>) -> String {
    let mut list: Vec<(&str, String)> = Vec::new();
    for (form, control) in all {
        match list.iter_mut().find(|f| f.0 == form) {
            Some(f) => f.1.push_str(control),
            None => list.push((form, control.clone())),
        }
    }
    if list.is_empty() {
        return String::new();
    }
    let mut out = String::from("<office:forms form:automatic-focus=\"false\" form:apply-design-mode=\"false\">");
    for (form, controls) in list {
        // The start is a whole element: the controls go before its end.
        match (form.strip_suffix("</form:form>"), form.strip_suffix("/>")) {
            (Some(f), _) => out += &format!("{f}{controls}</form:form>"),
            (_, Some(f)) => out += &format!("{f}>{controls}</form:form>"),
            _ => out += &format!("<form:form form:name=\"Form\">{controls}</form:form>"),
        }
    }
    out + "</office:forms>"
}

impl Writer {
    /// Where a control of a form stands. The control itself goes in the forms.
    fn control_xml(&mut self, c: &crate::doc::art::FormControl, w: f32, h: f32, at: Option<&Float>, place: &str) -> String {
        let id = format!("{}control{}", self.prefix, self.forms.len() + 1);
        let end = c.xml.find([' ', '>', '/']).unwrap_or(0);
        self.forms.push((c.form.clone(), format!("{} form:id=\"{id}\" xml:id=\"{id}\"{}", &c.xml[..end], &c.xml[end..])));
        let style = self.g_name(format!("<style:graphic-properties{place}/>"));
        let (anchor, spot) = match at {
            Some(f) => ("paragraph", format!(" svg:x=\"{}\" svg:y=\"{}\"", n_pt(f.x.by), n_pt(f.y.by))),
            None => ("as-char", String::new()),
        };
        format!("<draw:control text:anchor-type=\"{anchor}\" draw:style-name=\"{style}\" svg:width=\"{}\" svg:height=\"{}\"{spot} draw:control=\"{id}\"/>", n_pt(w), n_pt(h))
    }
    /// A drawing in a line of text, or on the page with `at`.
    pub(super) fn shapes_xml(&mut self, m: &Doc, d: &Drawing, w: f32, h: f32, at: Option<&Float>) -> String {
        let place = place_of(at);
        if let Some(c) = &d.control {
            return self.control_xml(c, w, h, at, &place);
        }
        // A deck has a smallest size; the shapes keep theirs.
        let (dw, dh) = (w.max(72.0), h.max(72.0));
        let (dx, dy) = at.map_or((0.0, 0.0), |f| (f.x.by, f.y.by));
        let mut slide = SlideM::default();
        for (k, part) in d.parts.iter().enumerate() {
            let mut s = part.shape.clone();
            (s.x, s.y, s.w, s.h) = ((s.x * w + dx) / dw, (s.y * h + dy) / dh, s.w * w / dw, s.h * h / dh);
            s.anchor = part.anchor;
            s.insets = part.insets.to_vec();
            s.text_fit = if part.grow { 2 } else { 0 };
            s.lines = if part.text.is_empty() { Vec::new() } else { vec![SLine::new(format!("{TEXT_MARK}{k}{TEXT_MARK}"), 10.0)] };
            slide.shapes.push(s);
        }
        let count = slide.shapes.len();
        let deck = Deck { slides: vec![slide], w_pt: dw, h_pt: dh };
        let Ok(files) = crate::slides::odp::entries_of(&crate::slides::odp::write_deck(&deck)) else { return String::new() };
        self.drawings += 1;
        let own = format!("{}Vd{}s", self.prefix, self.drawings);
        let Some(xml) = files.iter().find(|f| f.0 == "content.xml").map(|f| String::from_utf8_lossy(&f.1).into_owned()) else { return String::new() };
        let between = |a: &str, b: &str| -> String {
            let Some(from) = xml.find(a).map(|i| i + a.len()) else { return String::new() };
            xml[from..].find(b).map_or(String::new(), |e| xml[from..from + e].to_string())
        };
        let mine = |t: String| {
            t.replace("VofW", &own)
                .replace("Pictures/", &format!("Pictures/{own}"))
                .replace("\"./Object ", &format!("\"./{own}Object "))
                .replace(" draw:layer=\"layout\"", "")
                .replace("\"shape", &format!("\"{own}h"))
        };
        let mut styles = mine(between("<office:automatic-styles>", "</office:automatic-styles>"));
        let page = between("<draw:page ", "</draw:page>");
        let mut body = mine(page.split_once('>').map_or(String::new(), |x| x.1.to_string()));
        for (path, data) in &files {
            if path.starts_with("Pictures/") || path.starts_with("Object ") {
                self.pictures.push((path.replacen("Pictures/", &format!("Pictures/{own}"), 1).replacen("Object ", &format!("{own}Object "), 1), data.clone()));
            }
        }
        // The text of each shape in the place of its mark.
        for (k, part) in d.parts.iter().enumerate() {
            let mark = format!("{TEXT_MARK}{k}{TEXT_MARK}");
            let Some(i) = body.find(&mark) else { continue };
            let (Some(from), Some(to)) = (body[..i].rfind("<text:p"), body[i..].find("</text:p>").map(|e| i + e + "</text:p>".len())) else { continue };
            let outer = std::mem::take(&mut self.body);
            self.story(m, &part.text, false);
            let text = std::mem::replace(&mut self.body, outer);
            body.replace_range(from..to, &text);
        }
        let anchor = if at.is_some() { "paragraph" } else { "as-char" };
        let one = count == 1 && styles.matches("<style:graphic-properties").count() == 1;
        let name = if one { String::new() } else { format!(" draw:style-name=\"{}\"", self.g_name(format!("<style:graphic-properties{place}/>"))) };
        if one {
            styles = styles.replacen("<style:graphic-properties", &format!("<style:graphic-properties{place}"), 1);
        }
        self.drawn_styles.push_str(&styles);
        if count == 1 {
            // "<draw:frame ..." gets its anchor.
            let end = body.find(' ').unwrap_or(0);
            body.insert_str(end, &format!(" text:anchor-type=\"{anchor}\"{name}"));
            return body;
        }
        format!("<draw:g text:anchor-type=\"{anchor}\"{name}>{body}</draw:g>")
    }
}
