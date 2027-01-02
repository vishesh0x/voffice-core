//! Lines of text that the app writes on PDF pages: headers, watermarks, notes, stamps, form values, the box of a signature.
//!
//! Text that the standard fonts of each PDF program have (Western European) uses these. For all other text the device draws the
//! letters with its own fonts ([`Device`]), and the file gets their outlines: no font goes into the file, and each program shows the
//! same. Under the outlines lies the text itself, not drawn, so that it can be found, selected and copied.

use crate::pdf::{f2, literal, unseen_font, unseen_font_map};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, RwLock};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

/// The outline of a line of text, for letters that are 1 high: it starts at 0, and y goes down from the line that the letters stand on.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Outline {
    pub width: f32,
    /// 0: go to a point, 1: a line to a point, 2: a curve with one control point, 3: with two, 4: back to the start of this part.
    pub verbs: Vec<u8>,
    /// The points of the verbs, x and y of each.
    pub points: Vec<f32>,
}

/// What draws letters: the app, with the fonts of the device.
pub trait Device: Send + Sync {
    /// `text` has no line break. None: it cannot be drawn.
    fn outline(&self, text: &str, bold: bool) -> Option<Outline>;
}

static DEVICE: RwLock<Option<Arc<dyn Device>>> = RwLock::new(None);

/// Sets what draws the letters, for the whole program.
pub fn set_device(d: Option<Arc<dyn Device>>) {
    *DEVICE.write().unwrap_or_else(|e| e.into_inner()) = d;
}

const MOST_POINTS: usize = 2_000_000;
/// The outlines count in 1/1000 of the height of the letters.
const UNITS: f32 = 1000.0;

/// A checked outline as PDF operators, and its width. None: nothing to draw, or the device said something that makes no sense.
fn path(o: &Outline) -> Option<(String, f32)> {
    let sane = |v: &f32| v.is_finite() && v.abs() < 10_000.0;
    if !(sane(&o.width) && o.width > 0.0) || o.verbs.first() != Some(&0) || o.points.len() > MOST_POINTS || !o.points.iter().all(sane) {
        return None;
    }
    let (mut out, mut rest, mut at, mut first) = (String::new(), &o.points[..], (0.0, 0.0), (0.0, 0.0));
    for v in &o.verbs {
        let n = match v {
            0 | 1 => 2,
            2 => 4,
            3 => 6,
            4 => 0,
            _ => return None,
        };
        let p = rest.get(..n)?;
        rest = &rest[n..];
        let last = if n > 0 { (p[n - 2], p[n - 1]) } else { first };
        // PDF has only curves with two control points.
        let third = |a: f32, c: f32| a + (c - a) * 2.0 / 3.0;
        let (points, op) = match v {
            0 => (p.to_vec(), "m"),
            1 => (p.to_vec(), "l"),
            2 => (vec![third(at.0, p[0]), third(at.1, p[1]), third(last.0, p[0]), third(last.1, p[1]), last.0, last.1], "c"),
            3 => (p.to_vec(), "c"),
            _ => (Vec::new(), "h"),
        };
        for (i, v) in points.iter().enumerate() {
            out.push_str(&format!("{} ", (if i % 2 == 0 { *v } else { -*v } * UNITS).round() as i64));
        }
        out.push_str(op);
        out.push('\n');
        at = last;
        if *v == 0 {
            first = at;
        }
    }
    rest.is_empty().then_some((out, o.width))
}

/// The text in the codes of the standard fonts (WinAnsi), when they have all of it.
fn standard(s: &str) -> Option<String> {
    s.nfc()
        .map(|c| match c as u32 {
            32..=126 | 160..=255 => Some(c),
            _ => crate::pdf_forms::win_ansi(c).map(|b| b as char),
        })
        .collect()
}

/// The same for text that nothing can draw: `?` for each letter that the fonts do not have.
fn lossy(s: &str) -> String {
    s.nfc().map(|c| standard(c.encode_utf8(&mut [0; 4])).unwrap_or_else(|| "?".into())).collect()
}

/// A line to put on a page: PDF operators, and the object that they name when the letters are drawn. Else they use the font.
pub(crate) struct Ink {
    pub ops: String,
    pub object: Option<(String, ObjectId)>,
}

impl Ink {
    /// Puts the object, if there is one, into the resources of an appearance. What is left are its operators.
    pub fn into_resources(self, res: &mut Dictionary) -> String {
        if let Some((name, id)) = self.object {
            let mut all = match res.get(b"XObject") {
                Ok(Object::Dictionary(d)) => d.clone(),
                _ => Dictionary::new(),
            };
            all.set(name, Object::Reference(id));
            res.set("XObject", all);
        }
        self.ops
    }
}

/// The text as lines can have it: line breaks stay when `breaks` is set, and all other control characters are spaces.
pub(crate) fn clean(s: &str, breaks: bool) -> String {
    s.replace("\r\n", "\n").chars().map(|c| if c.is_control() && !(breaks && c == '\n') { ' ' } else { c }).collect()
}

/// Writes lines into one document. [`finish`](Self::finish) has to follow.
#[derive(Default)]
pub(crate) struct Letters {
    outlines: HashMap<(String, bool), Option<Arc<(String, f32)>>>,
    objects: HashMap<(String, bool), (String, ObjectId)>,
    /// What shows of a line that cannot show as it is.
    rest: HashMap<(String, bool), String>,
    font: Option<ObjectId>,
    codes: BTreeMap<u32, u32>,
}

impl Letters {
    fn outline(&mut self, s: &str, bold: bool) -> Option<Arc<(String, f32)>> {
        let key = (s.to_string(), bold);
        if let Some(o) = self.outlines.get(&key) {
            return o.clone();
        }
        let device = DEVICE.read().unwrap_or_else(|e| e.into_inner()).clone();
        let o = device.and_then(|d| d.outline(s, bold)).and_then(|o| path(&o)).map(Arc::new);
        if self.outlines.len() > 5000 {
            self.outlines.clear();
        }
        self.outlines.insert(key, o.clone());
        o
    }

    /// Whether all of a line can show.
    pub fn can(&mut self, s: &str, bold: bool) -> bool {
        standard(s).is_some() || self.outline(s, bold).is_some()
    }

    /// The line with `?` for each letter that cannot show, for a line that has such.
    fn rest(&mut self, s: &str, bold: bool) -> String {
        if let Some(t) = self.rest.get(&(s.to_string(), bold)) {
            return t.clone();
        }
        let parts: String = s.graphemes(true).map(|g| if self.can(g, bold) { g } else { "?" }).collect();
        let t = if self.can(&parts, bold) { parts } else { lossy(s) };
        self.rest.insert((s.to_string(), bold), t.clone());
        t
    }

    /// How wide a line is, for letters that are 1 high.
    pub fn width(&mut self, s: &str, bold: bool) -> f32 {
        if let Some(t) = standard(s) {
            return crate::pdf_annot::text_w(&t, bold);
        }
        if let Some(o) = self.outline(s, bold) {
            return o.1;
        }
        let t = self.rest(s, bold);
        self.width(&t, bold)
    }

    /// A line in letters `size` high. It starts at (`at.4`, `at.5`); the four numbers before are the direction of the text and of
    /// its height. `font`: the name of Helvetica, or of its bold letters, where the line goes.
    pub fn line(&mut self, doc: &mut Document, s: &str, bold: bool, font: &str, size: f32, at: [f32; 6]) -> Ink {
        let plain = |t: &str| {
            let mut ops = format!("BT /{font} {} Tf {} Tm (", f2(size), at.map(f2).join(" "));
            ops.push_str(&String::from_utf8_lossy(&literal(t)));
            ops.push_str(") Tj ET\n");
            Ink { ops, object: None }
        };
        if let Some(t) = standard(s) {
            return plain(&t);
        }
        let Some(o) = self.outline(s, bold) else {
            let t = self.rest(s, bold);
            return self.line(doc, &t, bold, font, size, at);
        };
        let object = match self.objects.get(&(s.to_string(), bold)) {
            Some(o) => o.clone(),
            None => {
                let made = self.object(doc, s, bold, &o);
                self.objects.insert((s.to_string(), bold), made.clone());
                made
            }
        };
        let [a, b, c, d, x, y] = at;
        let ops = format!("q {} {} {} {} {} {} cm /{} Do Q\n", num(a * size), num(b * size), num(c * size), num(d * size), f2(x), f2(y), object.0);
        Ink { ops, object: Some(object) }
    }

    fn object(&mut self, doc: &mut Document, s: &str, bold: bool, o: &(String, f32)) -> (String, ObjectId) {
        let font = *self.font.get_or_insert_with(|| unseen_font(doc));
        // The letters come in the order of the text, each in the place where the page shows it, with the same part of the width.
        let bidi = unicode_bidi::BidiInfo::new(s, None);
        let levels: Vec<_> = s.char_indices().map(|(i, _)| bidi.levels.get(i).copied().unwrap_or(unicode_bidi::Level::ltr())).collect();
        let mut places = vec![0usize; levels.len()];
        for (place, i) in unicode_bidi::BidiInfo::reorder_visual(&levels).into_iter().enumerate() {
            places[i] = place;
        }
        let (mut codes, mut pen) = (String::from("<"), 0);
        for (c, place) in s.chars().zip(&places) {
            let next = self.codes.len() as u32 + 1;
            let code = *self.codes.entry(c as u32).or_insert(next) & 0xFFFF;
            if *place != pen {
                codes.push_str(&format!(">{}<", (pen as i64 - *place as i64) * 1000));
            }
            codes.push_str(&format!("{code:04X}"));
            pen = place + 1;
        }
        let (path, width) = o;
        let ops = format!("{path}f\nBT 3 Tr /F0 {UNITS} Tf {} Tz [{codes}>] TJ ET\n", num(width / levels.len().max(1) as f32 * 100.0));
        // Letters can reach over the place that the text takes.
        let wide = [-1000, -1500, (width * UNITS) as i64 + 1000, 2000].map(Object::Integer);
        let mut form = Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form", "BBox" => wide.to_vec(),
                "Matrix" => vec![Object::Real(0.001), 0.into(), 0.into(), Object::Real(0.001), 0.into(), 0.into()],
                "Resources" => dictionary! { "Font" => dictionary! { "F0" => font } },
            },
            ops.into_bytes(),
        );
        let _ = form.compress();
        // The name says what it is: one that is on the page from an earlier time is the same line.
        let mut h = DefaultHasher::new();
        (s, bold, path).hash(&mut h);
        (format!("Vof{:016x}", h.finish()), doc.add_object(form))
    }

    /// Breaks a text into lines of at most `most` (for letters 1 high): at spaces, and inside a word that is too wide.
    pub fn wrap(&mut self, text: &str, bold: bool, most: f32) -> Vec<String> {
        const LINES: usize = 500;
        let mut out = Vec::new();
        for para in text.split('\n') {
            // The words of a line in other letters count one by one: each measure costs a call to the device.
            let whole = standard(para).is_some();
            let space = self.width(" ", bold);
            let (mut line, mut wide) = (String::new(), 0.0);
            for word in para.split(' ') {
                let w = self.width(word, bold);
                let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
                let cand_w = if whole { self.width(&cand, bold) } else if line.is_empty() { w } else { wide + space + w };
                if cand_w <= most {
                    (line, wide) = (cand, cand_w);
                    continue;
                }
                if !line.is_empty() {
                    out.push(std::mem::take(&mut line));
                }
                (line, wide) = (word.to_string(), w);
                while wide > most && out.len() < LINES {
                    let parts: Vec<&str> = line.graphemes(true).collect();
                    if parts.len() < 2 {
                        break;
                    }
                    // The most letters that fit: the width grows with their number.
                    let (mut lo, mut hi) = (1, parts.len());
                    while hi - lo > 1 {
                        let mid = (lo + hi) / 2;
                        if self.width(&parts[..mid].concat(), bold) <= most { lo = mid } else { hi = mid }
                    }
                    out.push(parts[..lo].concat());
                    line = parts[lo..].concat();
                    wide = self.width(&line, bold);
                }
            }
            out.push(line);
            if out.len() >= LINES {
                break;
            }
        }
        out
    }

    /// Writes what the codes of the text mean.
    pub fn finish(self, doc: &mut Document) {
        let Some(font) = self.font else { return };
        let mut map = Stream::new(Dictionary::new(), unseen_font_map(&self.codes).into_bytes());
        let _ = map.compress();
        let map = doc.add_object(map);
        if let Ok(Object::Dictionary(f)) = doc.get_object_mut(font) {
            f.set("ToUnicode", Object::Reference(map));
        }
    }
}

/// A number for a matrix or a stretch, with more digits than a place on the page needs.
fn num(v: f32) -> String {
    let s = format!("{v:.5}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
