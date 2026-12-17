//! Slide transitions and shape animations: the ids the apps store, their `.pptx` and `.odp` XML, and the playback maths.
//!
//! Ids are stable: transition ids 0..5 and entrance ids 0..4 are the ones the Kotlin `Transitions` and `Effects` objects use.
//! The XML writers return fragments with their own namespace declarations, so each fragment also parses on its own.

use crate::xml::{self, esc, Node};

use super::motion::{preset as motion_preset, MotionPath};

const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const NS_P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";
const NS_P159: &str = "http://schemas.microsoft.com/office/powerpoint/2015/09/main";
const NS_ANIM: &str = "urn:oasis:names:tc:opendocument:xmlns:animation:1.0";
const NS_SMIL: &str = "urn:oasis:names:tc:opendocument:xmlns:smil-compatible:1.0";
const NS_PRES: &str = "urn:oasis:names:tc:opendocument:xmlns:presentation:1.0";
const NS_SVG: &str = "urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0";

// ---------------------------------------------------------------------------------------------------------------------
// Transitions
// ---------------------------------------------------------------------------------------------------------------------

/// Kind of slide transition. The discriminant is the stable id (0..5 match the Kotlin `Transitions` object).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TransitionKind {
    #[default]
    None = 0,
    Fade = 1,
    Push = 2,
    Wipe = 3,
    Cover = 4,
    Zoom = 5,
    Morph = 6,
    Split = 7,
    Reveal = 8,
    Cut = 9,
    Dissolve = 10,
    Random = 11,
}

impl TransitionKind {
    /// Every kind, in id order.
    pub const ALL: [TransitionKind; 12] = [
        Self::None, Self::Fade, Self::Push, Self::Wipe, Self::Cover, Self::Zoom,
        Self::Morph, Self::Split, Self::Reveal, Self::Cut, Self::Dissolve, Self::Random,
    ];

    /// The stable id.
    pub fn id(self) -> u32 {
        self as u32
    }

    /// The kind with this id, if any.
    pub fn from_id(id: u32) -> Option<Self> {
        Self::ALL.get(id as usize).copied()
    }

    /// Duration in ms used when a transition's `duration_ms` is 0.
    pub fn default_ms(self) -> u32 {
        match self {
            Self::None | Self::Cut => 0,
            Self::Fade => 700,
            Self::Push | Self::Wipe | Self::Cover | Self::Zoom => 1000,
            Self::Dissolve => 1200,
            Self::Split => 1500,
            Self::Morph | Self::Reveal | Self::Random => 2000,
        }
    }

    /// True when the kind uses [`Transition::direction`].
    pub fn has_direction(self) -> bool {
        matches!(self, Self::Push | Self::Wipe | Self::Cover | Self::Split | Self::Reveal)
    }
}

/// Direction of a transition: the way the moving slide (or the wipe edge) travels. `Left` means it comes in from the right.
/// For Split: Left = vertical in, Right = vertical out, Up = horizontal in, Down = horizontal out.
/// Reveal only knows Left and Right in `.pptx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Dir {
    #[default]
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    /// Unit motion vector in slide fractions (y down).
    fn vec(self) -> (f32, f32) {
        match self {
            Dir::Left => (-1.0, 0.0),
            Dir::Right => (1.0, 0.0),
            Dir::Up => (0.0, -1.0),
            Dir::Down => (0.0, 1.0),
        }
    }

    fn ooxml(self) -> &'static str {
        match self {
            Dir::Left => "l",
            Dir::Right => "r",
            Dir::Up => "u",
            Dir::Down => "d",
        }
    }

    /// Reads "l", "r", "u", "d" and the corner forms ("lu", "rd": the first letter wins).
    fn from_ooxml(s: Option<&str>) -> Dir {
        match s.and_then(|s| s.chars().next()) {
            Some('r') => Dir::Right,
            Some('u') => Dir::Up,
            Some('d') => Dir::Down,
            _ => Dir::Left,
        }
    }

    /// The ODF "from…" side for a motion in this direction (moving left comes from the right).
    fn odf_from(self) -> &'static str {
        match self {
            Dir::Left => "fromRight",
            Dir::Right => "fromLeft",
            Dir::Up => "fromBottom",
            Dir::Down => "fromTop",
        }
    }

    fn from_odf_from(s: &str) -> Dir {
        match s {
            "fromLeft" => Dir::Right,
            "fromBottom" => Dir::Up,
            "fromTop" => Dir::Down,
            _ => Dir::Left,
        }
    }
}

/// The transition into a slide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Transition {
    pub kind: TransitionKind,
    /// Length in ms; 0 = the kind's default ([`TransitionKind::default_ms`]).
    pub duration_ms: u32,
    pub direction: Dir,
    /// Go to the next slide by itself after this many ms (a click still advances too).
    pub advance_after_ms: Option<u32>,
}

impl Transition {
    /// A transition of this kind with default duration and direction.
    pub fn new(kind: TransitionKind) -> Self {
        Transition { kind, ..Default::default() }
    }

    /// The length to play, in ms.
    pub fn duration_or_default(&self) -> u32 {
        if self.duration_ms == 0 { self.kind.default_ms() } else { self.duration_ms }
    }
}

/// PowerPoint's coarse speed for a length in ms.
fn pptx_speed(ms: u32) -> &'static str {
    if ms <= 600 { "fast" } else if ms <= 900 { "med" } else { "slow" }
}

/// The plain (ECMA-376) child element for a kind; Reveal and Morph have none and fall back to fade.
fn pptx_child(kind: TransitionKind, dir: Dir) -> String {
    match kind {
        TransitionKind::Push => format!("<p:push dir=\"{}\"/>", dir.ooxml()),
        TransitionKind::Wipe => format!("<p:wipe dir=\"{}\"/>", dir.ooxml()),
        TransitionKind::Cover => format!("<p:cover dir=\"{}\"/>", dir.ooxml()),
        TransitionKind::Zoom => "<p:zoom/>".into(),
        TransitionKind::Split => {
            let orient = if matches!(dir, Dir::Left | Dir::Right) { "vert" } else { "horz" };
            let io = if matches!(dir, Dir::Left | Dir::Up) { "in" } else { "out" };
            format!("<p:split orient=\"{orient}\" dir=\"{io}\"/>")
        }
        TransitionKind::Cut => "<p:cut/>".into(),
        TransitionKind::Dissolve => "<p:dissolve/>".into(),
        TransitionKind::Random => "<p:random/>".into(),
        _ => "<p:fade/>".into(),
    }
}

/// The slide's `<p:transition>`, inside `mc:AlternateContent` (Choice with `p14:dur`, Fallback with `spd`) when it needs
/// PowerPoint 2010+ parts: a set duration, Reveal (`p14:reveal`) or Morph (`p159:morph`). "" for no transition and no
/// auto-advance. The fragment declares the namespaces it uses.
pub fn transition_pptx_xml(t: &Transition) -> String {
    let adv = t.advance_after_ms.map(|ms| format!(" advTm=\"{ms}\"")).unwrap_or_default();
    if t.kind == TransitionKind::None {
        return if adv.is_empty() { String::new() } else { format!("<p:transition xmlns:p=\"{NS_P}\"{adv}/>") };
    }
    let ms = t.duration_or_default();
    let (choice, extra_ns, requires) = match t.kind {
        TransitionKind::Morph => ("<p159:morph option=\"byObject\"/>".to_string(), format!(" xmlns:p159=\"{NS_P159}\""), "p159"),
        TransitionKind::Reveal => {
            let d = if t.direction == Dir::Right { "r" } else { "l" };
            (format!("<p14:reveal dir=\"{d}\"/>"), String::new(), "p14")
        }
        _ if t.duration_ms > 0 => (pptx_child(t.kind, t.direction), String::new(), "p14"),
        _ => {
            return format!("<p:transition xmlns:p=\"{NS_P}\" spd=\"med\"{adv}>{}</p:transition>", pptx_child(t.kind, t.direction));
        }
    };
    let spd = pptx_speed(ms);
    format!(
        "<mc:AlternateContent xmlns:mc=\"{NS_MC}\" xmlns:p=\"{NS_P}\"><mc:Choice{extra_ns} xmlns:p14=\"{NS_P14}\" Requires=\"{requires}\">\
         <p:transition spd=\"{spd}\" p14:dur=\"{ms}\"{adv}>{choice}</p:transition></mc:Choice>\
         <mc:Fallback><p:transition spd=\"{spd}\"{adv}>{}</p:transition></mc:Fallback></mc:AlternateContent>",
        pptx_child(t.kind, t.direction)
    )
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// This node and every descendant with this name, in document order.
fn find_all<'a>(n: &'a Node, name: &str) -> Vec<&'a Node> {
    let mut v = if n.name == name { vec![n] } else { Vec::new() };
    v.extend(n.all(name));
    v
}

/// First value of attribute `k` on this node or any descendant, in document order.
fn first_attr<'a>(n: &'a Node, k: &str) -> Option<&'a str> {
    n.attr(k).or_else(|| n.children.iter().find_map(|c| first_attr(c, k)))
}

/// Reads the slide's transition: a `p:transition` on its own or inside `mc:AlternateContent` (the Choice is preferred).
/// Takes a whole slide or just the fragment. None when there is no transition element.
pub fn transition_from_pptx(slide_xml: &[u8]) -> Option<Transition> {
    let root = xml::parse(slide_xml).ok()?;
    let node = find_all(&root, "mc:AlternateContent")
        .into_iter()
        .find_map(|ac| {
            ac.child("mc:Choice").and_then(|c| c.child("p:transition")).or_else(|| ac.child("mc:Fallback").and_then(|c| c.child("p:transition")))
        })
        .or_else(|| find_all(&root, "p:transition").into_iter().next())?;
    let (kind, direction) = match node.children.first() {
        None => (TransitionKind::None, Dir::Left),
        Some(c) => {
            let dir = Dir::from_ooxml(c.attr("dir"));
            match local(&c.name) {
                "fade" | "flash" | "prstTrans" => (TransitionKind::Fade, dir),
                "push" | "pan" | "conveyor" | "gallery" | "ferris" => (TransitionKind::Push, dir),
                "wipe" | "strips" | "blinds" | "checker" | "randomBar" | "comb" | "wedge" | "wheel" | "wheelReverse" | "diamond" | "plus" => {
                    (TransitionKind::Wipe, dir)
                }
                "cover" => (TransitionKind::Cover, dir),
                "zoom" | "circle" | "newsflash" | "flythrough" | "vortex" => (TransitionKind::Zoom, dir),
                "morph" => (TransitionKind::Morph, dir),
                "split" | "doors" | "window" => {
                    let vert = c.attr("orient") != Some("horz");
                    let inward = c.attr("dir") == Some("in");
                    (TransitionKind::Split, match (vert, inward) {
                        (true, true) => Dir::Left,
                        (true, false) => Dir::Right,
                        (false, true) => Dir::Up,
                        (false, false) => Dir::Down,
                    })
                }
                "reveal" | "pull" => (TransitionKind::Reveal, dir),
                "cut" => (TransitionKind::Cut, dir),
                "dissolve" => (TransitionKind::Dissolve, dir),
                "random" => (TransitionKind::Random, dir),
                _ => (TransitionKind::Fade, dir),
            }
        }
    };
    let ms = node.attr_local("dur").and_then(|v| v.parse::<u32>().ok()).unwrap_or(match node.attr("spd") {
        Some("fast") => 500,
        Some("slow") => 1000,
        _ => 0,
    });
    let advance_after_ms = node.attr("advTm").and_then(|v| v.parse().ok());
    if kind == TransitionKind::None && advance_after_ms.is_none() {
        return None;
    }
    let duration_ms = if ms == kind.default_ms() || kind == TransitionKind::None { 0 } else { ms };
    let direction = if kind.has_direction() { direction } else { Dir::Left };
    Some(Transition { kind, duration_ms, direction, advance_after_ms })
}

/// Names of every drawing-page property [`transition_odf_attrs`] may write: remove these before writing new ones.
pub const ODF_TRANSITION_ATTRS: &[&str] = &[
    "smil:type", "smil:subtype", "smil:direction", "smil:fadeColor", "smil:dur",
    "presentation:transition-speed", "presentation:transition-type", "presentation:duration",
];

/// Formats ms as an ODF clock value in seconds ("0.5s", "2s").
fn secs(ms: u32) -> String {
    if ms.is_multiple_of(1000) {
        format!("{}s", ms / 1000)
    } else {
        let s = format!("{:.3}", ms as f64 / 1000.0);
        format!("{}s", s.trim_end_matches('0'))
    }
}

/// Formats ms as an ISO 8601 duration, as LibreOffice writes `presentation:duration` ("PT00H00M05S").
fn iso_duration(ms: u32) -> String {
    let (h, m, s, f) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000);
    if f == 0 { format!("PT{h:02}H{m:02}M{s:02}S") } else { format!("PT{h:02}H{m:02}M{s:02}.{f:03}S") }
}

/// Parses an ODF/SMIL time: "2s", "0.5s", "500ms", "PT2S", "PT00H00M02.500S", or a bare number of seconds.
pub fn parse_clock_ms(v: &str) -> Option<u32> {
    let v = v.trim();
    let num = |s: &str| s.trim().parse::<f64>().ok();
    let ms = if let Some(iso) = v.strip_prefix("PT").or_else(|| v.strip_prefix("pt")) {
        let mut total = 0.0;
        let mut n = String::new();
        for c in iso.chars() {
            match c.to_ascii_uppercase() {
                'H' => total += num(&std::mem::take(&mut n))? * 3600.0,
                'M' => total += num(&std::mem::take(&mut n))? * 60.0,
                'S' => total += num(&std::mem::take(&mut n))?,
                _ => n.push(c),
            }
        }
        total * 1000.0
    } else if let Some(x) = v.strip_suffix("ms") {
        num(x)?
    } else if let Some(x) = v.strip_suffix("min") {
        num(x)? * 60_000.0
    } else if let Some(x) = v.strip_suffix('h') {
        num(x)? * 3_600_000.0
    } else if let Some(x) = v.strip_suffix('s') {
        num(x)? * 1000.0
    } else {
        num(v)? * 1000.0
    };
    (ms.is_finite() && ms >= 0.0).then(|| ms.round() as u32)
}

/// The drawing-page style properties for a transition, as LibreOffice writes them (smil:type/subtype/direction,
/// presentation:transition-speed, smil:dur, and transition-type/duration for auto-advance). Empty for no transition
/// and no auto-advance. Morph has no ODF form and is written as a fade.
pub fn transition_odf_attrs(t: &Transition) -> Vec<(String, String)> {
    let mut v: Vec<(&str, String)> = Vec::new();
    let ts = |v: &mut Vec<(&str, String)>, ty: &str, sub: &str, reverse: bool| {
        v.push(("smil:type", ty.into()));
        v.push(("smil:subtype", sub.into()));
        if reverse {
            v.push(("smil:direction", "reverse".into()));
        }
    };
    let d = t.direction;
    let across = matches!(d, Dir::Left | Dir::Right);
    let back = matches!(d, Dir::Left | Dir::Up);
    match t.kind {
        TransitionKind::None => {}
        TransitionKind::Fade | TransitionKind::Morph => ts(&mut v, "fade", "crossfade", false),
        TransitionKind::Push => ts(&mut v, "pushWipe", d.odf_from(), false),
        TransitionKind::Cover => ts(&mut v, "slideWipe", d.odf_from(), false),
        TransitionKind::Wipe => ts(&mut v, "barWipe", if across { "leftToRight" } else { "topToBottom" }, back),
        TransitionKind::Zoom => ts(&mut v, "ellipseWipe", "circle", false),
        TransitionKind::Split => ts(&mut v, "barnDoorWipe", if across { "vertical" } else { "horizontal" }, back),
        // LibreOffice's "Uncover": the old slide slides away towards `d`.
        TransitionKind::Reveal => {
            let from = match d {
                Dir::Left => "fromLeft",
                Dir::Right => "fromRight",
                Dir::Up => "fromTop",
                Dir::Down => "fromBottom",
            };
            ts(&mut v, "slideWipe", from, true)
        }
        // LibreOffice imports PowerPoint's cut as this pair.
        TransitionKind::Cut => ts(&mut v, "barWipe", "fadeOverColor", false),
        TransitionKind::Dissolve => ts(&mut v, "dissolve", "default", false),
        TransitionKind::Random => ts(&mut v, "random", "random", false),
    }
    if t.kind != TransitionKind::None {
        let ms = t.duration_or_default();
        let speed = if t.duration_ms == 0 { "medium" } else if ms < 1000 { "fast" } else if ms < 2000 { "medium" } else { "slow" };
        v.push(("presentation:transition-speed", speed.into()));
        if t.duration_ms > 0 {
            v.push(("smil:dur", secs(t.duration_ms)));
        }
    }
    if let Some(a) = t.advance_after_ms {
        v.push(("presentation:transition-type", "automatic".into()));
        v.push(("presentation:duration", iso_duration(a)));
    }
    v.into_iter().map(|(k, val)| (k.to_string(), val)).collect()
}

/// Reads a transition from a drawing-page style's properties. None when there is neither a transition nor auto-advance.
pub fn transition_from_odf(attrs: &[(String, String)]) -> Option<Transition> {
    let get = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let reverse = get("smil:direction") == Some("reverse");
    let sub = get("smil:subtype").unwrap_or("");
    let across = sub != "topToBottom" && sub != "horizontal";
    let lined = match (across, reverse) {
        (true, true) => Dir::Left,
        (true, false) => Dir::Right,
        (false, true) => Dir::Up,
        (false, false) => Dir::Down,
    };
    let (kind, direction) = match get("smil:type") {
        None => (TransitionKind::None, Dir::Left),
        Some("fade") => (TransitionKind::Fade, Dir::Left),
        Some("pushWipe") => (TransitionKind::Push, Dir::from_odf_from(sub)),
        Some("slideWipe") if reverse => (TransitionKind::Reveal, match sub {
            "fromRight" => Dir::Right,
            "fromTop" => Dir::Up,
            "fromBottom" => Dir::Down,
            _ => Dir::Left,
        }),
        Some("slideWipe") => (TransitionKind::Cover, Dir::from_odf_from(sub)),
        Some("barWipe") if sub == "fadeOverColor" => (TransitionKind::Cut, Dir::Left),
        Some("barnDoorWipe") => (TransitionKind::Split, lined),
        Some("ellipseWipe" | "irisWipe" | "zoom") => (TransitionKind::Zoom, Dir::Left),
        Some("dissolve") => (TransitionKind::Dissolve, Dir::Left),
        Some("random") => (TransitionKind::Random, Dir::Left),
        Some(_) => (TransitionKind::Wipe, lined),
    };
    let advance_after_ms =
        if get("presentation:transition-type") == Some("automatic") { get("presentation:duration").and_then(parse_clock_ms) } else { None };
    if kind == TransitionKind::None && advance_after_ms.is_none() {
        return None;
    }
    let ms = get("smil:dur").and_then(parse_clock_ms).unwrap_or(match get("presentation:transition-speed") {
        Some("fast") => 500,
        Some("slow") => 2000,
        _ => 0,
    });
    let duration_ms = if ms == kind.default_ms() || kind == TransitionKind::None { 0 } else { ms };
    let direction = if kind.has_direction() { direction } else { Dir::Left };
    Some(Transition { kind, duration_ms, direction, advance_after_ms })
}

/// How one slide is drawn during a transition. Offsets are fractions of the slide; `clip` is the visible part as
/// (left, top, right, bottom) fractions of the slide, before the offset is applied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layer {
    pub opacity: f32,
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub clip: (f32, f32, f32, f32),
}

impl Layer {
    /// Fully shown, in place.
    pub const SHOWN: Layer = Layer { opacity: 1.0, dx: 0.0, dy: 0.0, scale: 1.0, clip: (0.0, 0.0, 1.0, 1.0) };
    /// Not drawn.
    pub const HIDDEN: Layer = Layer { opacity: 0.0, ..Layer::SHOWN };
}

/// Ease-in-out (cubic) of `t` in 0..1; values outside are clamped.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// True when the incoming slide is drawn over the outgoing one (all kinds but Split "in", whose closing bars are the old slide).
pub fn incoming_on_top(kind: TransitionKind, dir: Dir) -> bool {
    !(kind == TransitionKind::Split && matches!(dir, Dir::Left | Dir::Up))
}

/// The (outgoing, incoming) slide at `progress` (0..1) of a transition. Draw the outgoing layer first unless
/// [`incoming_on_top`] says otherwise. Morph without matched shapes, Dissolve and Random play as a fade.
pub fn transition_frame(kind: TransitionKind, dir: Dir, progress: f32) -> (Layer, Layer) {
    let p = progress.clamp(0.0, 1.0);
    if p >= 1.0 {
        return (Layer::HIDDEN, Layer::SHOWN);
    }
    let e = ease(p);
    let (vx, vy) = dir.vec();
    let s = Layer::SHOWN;
    match kind {
        TransitionKind::None | TransitionKind::Cut => {
            if p > 0.0 { (Layer::HIDDEN, s) } else { (s, Layer::HIDDEN) }
        }
        TransitionKind::Fade | TransitionKind::Morph | TransitionKind::Dissolve | TransitionKind::Random => (s, Layer { opacity: e, ..s }),
        TransitionKind::Push => (Layer { dx: vx * e, dy: vy * e, ..s }, Layer { dx: -vx * (1.0 - e), dy: -vy * (1.0 - e), ..s }),
        TransitionKind::Cover => (s, Layer { dx: -vx * (1.0 - e), dy: -vy * (1.0 - e), ..s }),
        TransitionKind::Reveal => {
            // The old slide moves away towards `dir`; the new one shows only where it has been uncovered.
            let clip = match dir {
                Dir::Left => (1.0 - e, 0.0, 1.0, 1.0),
                Dir::Right => (0.0, 0.0, e, 1.0),
                Dir::Up => (0.0, 1.0 - e, 1.0, 1.0),
                Dir::Down => (0.0, 0.0, 1.0, e),
            };
            (Layer { dx: vx * e, dy: vy * e, ..s }, Layer { clip, ..s })
        }
        TransitionKind::Wipe => {
            let clip = match dir {
                Dir::Right => (0.0, 0.0, e, 1.0),
                Dir::Left => (1.0 - e, 0.0, 1.0, 1.0),
                Dir::Down => (0.0, 0.0, 1.0, e),
                Dir::Up => (0.0, 1.0 - e, 1.0, 1.0),
            };
            (s, Layer { clip, ..s })
        }
        TransitionKind::Split => {
            let h = e / 2.0;
            match dir {
                Dir::Right => (s, Layer { clip: (0.5 - h, 0.0, 0.5 + h, 1.0), ..s }),
                Dir::Down => (s, Layer { clip: (0.0, 0.5 - h, 1.0, 0.5 + h), ..s }),
                Dir::Left => (Layer { clip: (h, 0.0, 1.0 - h, 1.0), ..s }, s),
                Dir::Up => (Layer { clip: (0.0, h, 1.0, 1.0 - h), ..s }, s),
            }
        }
        TransitionKind::Zoom => (Layer { opacity: 1.0 - e, scale: 1.0 + 0.25 * e, ..s }, Layer { opacity: e, scale: 0.25 + 0.75 * e, ..s }),
    }
}

/// A rectangle as (x, y, w, h) fractions of the slide.
pub type Rect = (f32, f32, f32, f32);

/// Shapes Morph moves from one slide to the next, as (index in `from`, index in `to`), sorted by `from`. Each entry is
/// (shape name, (x, y, w, h)). Names starting with "!!" are matched first, then other equal non-empty names; each shape
/// is used once. Unmatched shapes fade out or in.
pub fn morph_pairs(from: &[(String, Rect)], to: &[(String, Rect)]) -> Vec<(usize, usize)> {
    let mut used_from = vec![false; from.len()];
    let mut used_to = vec![false; to.len()];
    let mut out = Vec::new();
    for forced in [true, false] {
        for (i, (a, _)) in from.iter().enumerate() {
            if used_from[i] || a.is_empty() || a.starts_with("!!") != forced {
                continue;
            }
            if let Some(j) = (0..to.len()).find(|&j| !used_to[j] && to[j].0 == *a) {
                used_from[i] = true;
                used_to[j] = true;
                out.push((i, j));
            }
        }
    }
    out.sort();
    out
}

/// Linear blend of two rectangles (x, y, w, h) at `t` (0 = a, 1 = b).
pub fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    let l = |x: f32, y: f32| x + (y - x) * t;
    (l(a.0, b.0), l(a.1, b.1), l(a.2, b.2), l(a.3, b.3))
}

// ---------------------------------------------------------------------------------------------------------------------
// Animations
// ---------------------------------------------------------------------------------------------------------------------

/// Kind of shape animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EffectClass {
    Entrance,
    Emphasis,
    Exit,
    /// The shape travels along a motion path ([`Anim::path`], or the preset's path when none is given).
    Motion,
}

/// When an animation starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Trigger {
    OnClick,
    /// With the animation before it.
    WithPrevious,
    /// When the animations before it in the same click have ended.
    AfterPrevious,
}

/// Entrance effect ids (0..4 match the Kotlin `Effects` object).
pub mod entrance {
    pub const FADE: u16 = 0;
    pub const APPEAR: u16 = 1;
    pub const FLY_IN: u16 = 2;
    pub const ZOOM: u16 = 3;
    pub const WIPE: u16 = 4;
    pub const FLOAT_IN: u16 = 5;
    pub const SPLIT: u16 = 6;
    pub const WHEEL: u16 = 7;
    pub const GROW_AND_TURN: u16 = 8;
    pub const BOUNCE: u16 = 9;
}

/// Emphasis effect ids.
pub mod emphasis {
    pub const PULSE: u16 = 0;
    pub const GROW_SHRINK: u16 = 1;
    pub const SPIN: u16 = 2;
    pub const TRANSPARENCY: u16 = 3;
    pub const COLOR_PULSE: u16 = 4;
    pub const TEETER: u16 = 5;
    pub const BOLD_FLASH: u16 = 6;
}

/// Exit effect ids.
pub mod exit {
    pub const FADE: u16 = 0;
    pub const DISAPPEAR: u16 = 1;
    pub const FLY_OUT: u16 = 2;
    pub const ZOOM: u16 = 3;
    pub const WIPE: u16 = 4;
    pub const FLOAT_OUT: u16 = 5;
    pub const SPLIT: u16 = 6;
    pub const SHRINK_AND_TURN: u16 = 7;
}

/// One shape animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anim {
    /// Shape id: `p:cNvPr` id in `.pptx`, the number the caller gives a `draw:id` in `.odp`.
    pub key: u32,
    pub class: EffectClass,
    /// Effect id within the class ([`entrance`], [`emphasis`], [`exit`]).
    pub effect: u16,
    pub trigger: Trigger,
    pub delay_ms: u32,
    /// Length in ms; 0 = the effect's default ([`default_duration_ms`]).
    pub duration_ms: u32,
    /// The route of a motion-path animation ([`EffectClass::Motion`]); None uses the preset's own path
    /// ([`MotionPath::preset`]). Ignored by the other classes.
    pub path: Option<MotionPath>,
}

impl Anim {
    /// An animation with no motion path of its own.
    pub fn new(key: u32, class: EffectClass, effect: u16, trigger: Trigger, delay_ms: u32, duration_ms: u32) -> Self {
        Anim { key, class, effect, trigger, delay_ms, duration_ms, path: None }
    }

    /// The path this animation travels (its own, or its preset's), for motion animations.
    pub fn motion_path(&self) -> MotionPath {
        self.path.unwrap_or_else(|| MotionPath::preset(self.effect))
    }
}

/// One effect's presets: PowerPoint presetID/presetSubtype, LibreOffice preset name (without "ooo-<class>-") and sub-type, default ms.
struct Def {
    ppt: u16,
    sub: u16,
    odf: &'static str,
    odf_sub: &'static str,
    ms: u32,
}

const fn d(ppt: u16, sub: u16, odf: &'static str, odf_sub: &'static str, ms: u32) -> Def {
    Def { ppt, sub, odf, odf_sub, ms }
}

// PowerPoint ids from the 2007+ preset list (presetSubtype flags: 1 top, 2 right, 4 bottom, 8 left, 16 in, 32 out).
// LibreOffice names from its import table of PowerPoint presets.
const ENTR: [Def; 10] = [
    d(10, 0, "fade-in", "", 500),
    d(1, 0, "appear", "", 0),
    d(2, 4, "fly-in", "from-bottom", 500),
    d(53, 16, "zoom", "in", 500), // 53 "Fade Zoom", shown as "Zoom" since 2010; LibreOffice's own zoom, as the Kotlin writer does.
    d(22, 8, "wipe", "from-left", 500),
    d(42, 0, "ascend", "", 1000), // "Float In" in the 2010+ gallery is preset 42 (Ascend).
    d(16, 37, "split", "vertical-out", 500), // Subtype 37 = vertical out (32 out + 5 vertical): unsure of PowerPoint's default.
    d(21, 1, "wheel", "1", 2000),
    d(31, 0, "turn-and-grow", "", 500),
    d(26, 0, "bounce", "", 2000),
];
const EMPH: [Def; 7] = [
    d(26, 0, "flash-bulb", "", 500), // "Pulse" since 2010 (was Flash Bulb).
    d(6, 0, "grow-and-shrink", "", 2000),
    d(8, 0, "spin", "", 2000),
    d(9, 0, "transparency", "", 2000),
    d(27, 0, "flicker", "", 500), // "Color Pulse" since 2010 (was Flicker): unsure.
    d(32, 0, "teeter", "", 1000),
    d(10, 0, "bold-flash", "", 1000),
];
const EXIT: [Def; 8] = [
    d(10, 0, "fade-out", "", 500),
    d(1, 0, "disappear", "", 0),
    d(2, 4, "fly-out", "from-bottom", 500),
    d(53, 32, "zoom", "out", 500),
    d(22, 8, "wipe", "from-left", 500),
    d(42, 0, "ascend", "", 1000), // "Float Out": unsure whether PowerPoint uses 42 or 47 here.
    d(16, 21, "split", "vertical-in", 500),
    d(31, 0, "turn-and-grow", "", 500),
];

// Motion paths: the preset id is only the gallery identity (PowerPoint plays the animMotion path itself), so every
// preset writes id 1; the ODF names are LibreOffice's (ooo-motionpath-*).
const MOTION: [Def; 5] = [
    d(1, 0, "right", "", 2000),
    d(1, 0, "down", "", 2000),
    d(1, 0, "curve-right", "", 2000),
    d(1, 0, "circle", "", 2000),
    d(1, 0, "diagonal-1", "", 2000),
];

fn defs(class: EffectClass) -> &'static [Def] {
    match class {
        EffectClass::Entrance => &ENTR,
        EffectClass::Emphasis => &EMPH,
        EffectClass::Exit => &EXIT,
        EffectClass::Motion => &MOTION,
    }
}

fn def(class: EffectClass, effect: u16) -> &'static Def {
    let t = defs(class);
    t.get(effect as usize).unwrap_or(&t[0])
}

/// Number of effects in a class (ids are 0..count).
pub fn effect_count(class: EffectClass) -> u16 {
    defs(class).len() as u16
}

/// Default length of an effect in ms (0 for Appear and Disappear).
pub fn default_duration_ms(class: EffectClass, effect: u16) -> u32 {
    def(class, effect).ms
}

fn class_pptx(c: EffectClass) -> &'static str {
    match c {
        EffectClass::Entrance => "entr",
        EffectClass::Emphasis => "emph",
        EffectClass::Exit => "exit",
        EffectClass::Motion => "path",
    }
}

fn class_odf(c: EffectClass) -> &'static str {
    match c {
        EffectClass::Entrance => "entrance",
        EffectClass::Emphasis => "emphasis",
        EffectClass::Exit => "exit",
        EffectClass::Motion => "motion-path",
    }
}

/// PowerPoint's (presetClass, presetID, presetSubtype) for an effect.
pub fn pptx_preset(class: EffectClass, effect: u16) -> (&'static str, u16, u16) {
    let x = def(class, effect);
    (class_pptx(class), x.ppt, x.sub)
}

/// LibreOffice's (preset-id, preset-sub-type) for an effect, e.g. ("ooo-entrance-fly-in", Some("from-bottom")).
pub fn odf_preset(class: EffectClass, effect: u16) -> (String, Option<&'static str>) {
    let x = def(class, effect);
    if class == EffectClass::Motion {
        return (format!("ooo-motionpath-{}", x.odf), None);
    }
    (format!("ooo-{}-{}", class_odf(class), x.odf), (!x.odf_sub.is_empty()).then_some(x.odf_sub))
}

/// The effect for a PowerPoint presetID (the closest one this app plays; unknown ids give the class's first effect).
pub fn effect_from_pptx(class: EffectClass, preset_id: u16) -> u16 {
    if class == EffectClass::Motion {
        // The path itself is read from the animMotion element; the preset id only names the gallery entry.
        return motion_preset::LINE_RIGHT;
    }
    if class == EffectClass::Emphasis {
        return match preset_id {
            6 | 28 => emphasis::GROW_SHRINK,
            8 => emphasis::SPIN,
            9 | 24 | 25 | 30 => emphasis::TRANSPARENCY,
            27 | 35 | 36 | 1 | 19 => emphasis::COLOR_PULSE,
            32 | 34 => emphasis::TEETER,
            10 | 15 | 5 => emphasis::BOLD_FLASH,
            _ => emphasis::PULSE,
        };
    }
    let out = class == EffectClass::Exit;
    let pick = |entr: u16, ex: u16| if out { ex } else { entr };
    match preset_id {
        1 => pick(entrance::APPEAR, exit::DISAPPEAR),
        2 | 7 => pick(entrance::FLY_IN, exit::FLY_OUT),
        22 | 3 | 14 | 18 => pick(entrance::WIPE, exit::WIPE),
        53 | 23 | 51 | 55 | 50 => pick(entrance::ZOOM, exit::ZOOM),
        42 | 47 | 37 | 30 => pick(entrance::FLOAT_IN, exit::FLOAT_OUT),
        16 => pick(entrance::SPLIT, exit::SPLIT),
        31 | 49 => pick(entrance::GROW_AND_TURN, exit::SHRINK_AND_TURN),
        21 if !out => entrance::WHEEL,
        26 if !out => entrance::BOUNCE,
        _ => 0, // fade
    }
}

/// The effect for a LibreOffice preset-id ("ooo-entrance-fly-in"; the "ooo-<class>-" prefix is optional).
pub fn effect_from_odf(class: EffectClass, preset_id: &str) -> u16 {
    let name = preset_id
        .strip_prefix("ooo-motionpath-")
        .or_else(|| preset_id.strip_prefix(&format!("ooo-{}-", class_odf(class))))
        .unwrap_or(preset_id);
    match class {
        EffectClass::Emphasis => match name {
            "grow-and-shrink" | "grow-with-color" => emphasis::GROW_SHRINK,
            "spin" => emphasis::SPIN,
            "transparency" | "darken" | "desaturate" | "lighten" => emphasis::TRANSPARENCY,
            "flicker" | "blink" | "shimmer" | "fill-color" | "color-blend" => emphasis::COLOR_PULSE,
            "teeter" | "wave" => emphasis::TEETER,
            "bold-flash" | "bold-reveal" | "font-style" => emphasis::BOLD_FLASH,
            _ => emphasis::PULSE,
        },
        EffectClass::Entrance => match name {
            "appear" => entrance::APPEAR,
            "fly-in" | "fly-in-slow" | "rise-up" => entrance::FLY_IN,
            "zoom" | "fade-in-and-zoom" | "magnify" | "expand" => entrance::ZOOM,
            "wipe" | "venetian-blinds" => entrance::WIPE,
            "ascend" | "descend" | "float" | "float-in" => entrance::FLOAT_IN,
            "split" => entrance::SPLIT,
            "wheel" => entrance::WHEEL,
            "turn-and-grow" | "grow-and-turn" | "spin-in" => entrance::GROW_AND_TURN,
            "bounce" => entrance::BOUNCE,
            _ => entrance::FADE,
        },
        EffectClass::Motion => match name {
            "down" => motion_preset::LINE_DOWN,
            "curve-right" | "arc" => motion_preset::ARC,
            "circle" | "loop" => motion_preset::LOOP,
            "diagonal-1" | "diagonal" => motion_preset::DIAGONAL,
            _ => motion_preset::LINE_RIGHT,
        },
        EffectClass::Exit => match name {
            "disappear" => exit::DISAPPEAR,
            "fly-out" | "fly-out-slow" | "sink-down" => exit::FLY_OUT,
            "zoom" | "fade-out-and-zoom" | "contract" => exit::ZOOM,
            "wipe" | "venetian-blinds" => exit::WIPE,
            "ascend" | "descend" | "float" | "float-out" => exit::FLOAT_OUT,
            "split" => exit::SPLIT,
            "turn-and-grow" | "shrink-and-turn" | "spin-out" => exit::SHRINK_AND_TURN,
            _ => exit::FADE,
        },
    }
}

fn eff_ms(a: &Anim) -> u32 {
    if a.duration_ms == 0 { default_duration_ms(a.class, a.effect) } else { a.duration_ms }
}

fn instant(a: &Anim) -> bool {
    (a.class == EffectClass::Entrance && a.effect == entrance::APPEAR) || (a.class == EffectClass::Exit && a.effect == exit::DISAPPEAR)
}

/// Where an animation sits: its click (0 = plays when the slide opens), its sub-group in that click and when that
/// sub-group starts, and its own start and end, in ms after the click.
#[derive(Debug, Clone, Copy)]
struct Slot {
    click: u32,
    sub: u32,
    sub_start: u32,
    start: u32,
    end: u32,
}

/// Lays the animations out in time, the way PowerPoint and LibreOffice group them: a click starts a group, with-previous
/// joins the current sub-group, after-previous starts a new sub-group when everything before it in the group has ended.
fn schedule(anims: &[Anim]) -> Vec<Slot> {
    let (mut click, mut sub, mut sub_start, mut group_end) = (0u32, 0u32, 0u32, 0u32);
    anims
        .iter()
        .enumerate()
        .map(|(i, a)| {
            match a.trigger {
                Trigger::OnClick => {
                    click += 1;
                    (sub, sub_start, group_end) = (0, 0, 0);
                }
                Trigger::AfterPrevious if i > 0 => {
                    sub += 1;
                    sub_start = group_end;
                }
                _ => {}
            }
            let start = sub_start + a.delay_ms;
            let end = start + if instant(a) { 0 } else { eff_ms(a) };
            group_end = group_end.max(end);
            Slot { click, sub, sub_start, start, end }
        })
        .collect()
}

/// Wraps the effects into click groups and sub-groups (shared by both writers): `click_open(opens_by_itself)`,
/// `sub_open(start_ms)`, `close` and `effect(anim)` give each format's own elements.
fn nest(
    anims: &[Anim],
    mut click_open: impl FnMut(bool) -> String,
    mut sub_open: impl FnMut(u32) -> String,
    close: &str,
    mut effect: impl FnMut(&Anim) -> String,
) -> String {
    let slots = schedule(anims);
    let mut out = String::new();
    for (i, (a, s)) in anims.iter().zip(&slots).enumerate() {
        let prev = i.checked_sub(1).map(|j| slots[j]);
        let new_click = prev.is_none_or(|p| p.click != s.click);
        let new_sub = new_click || prev.is_some_and(|p| p.sub != s.sub);
        if new_sub && i > 0 {
            out += close;
        }
        if new_click {
            if i > 0 {
                out += close;
            }
            out += &click_open(s.click == 0);
        }
        if new_sub {
            out += &sub_open(s.sub_start);
        }
        out += &effect(a);
    }
    if !anims.is_empty() {
        out += close;
        out += close;
    }
    out
}

/// Builds `.pptx` timing behaviours with unique cTn ids.
struct PptxW {
    id: u32,
}

impl PptxW {
    fn next(&mut self) -> u32 {
        self.id += 1;
        self.id
    }

    fn tgt(key: u32) -> String {
        format!("<p:tgtEl><p:spTgt spid=\"{key}\"/></p:tgtEl>")
    }

    fn names(attr: &str) -> String {
        format!("<p:attrNameLst><p:attrName>{attr}</p:attrName></p:attrNameLst>")
    }

    fn ctn(&mut self, dur: u32, delay: u32, extra: &str) -> String {
        let id = self.next();
        if delay == 0 {
            format!("<p:cTn id=\"{id}\" dur=\"{dur}\"{extra}/>")
        } else {
            format!("<p:cTn id=\"{id}\" dur=\"{dur}\"{extra}><p:stCondLst><p:cond delay=\"{delay}\"/></p:stCondLst></p:cTn>")
        }
    }

    fn set(&mut self, key: u32, attr: &str, val: &str, delay: u32, dur: u32, hold: bool) -> String {
        let id = self.next();
        let fill = if hold { " fill=\"hold\"" } else { "" };
        format!(
            "<p:set><p:cBhvr><p:cTn id=\"{id}\" dur=\"{dur}\"{fill}><p:stCondLst><p:cond delay=\"{delay}\"/></p:stCondLst></p:cTn>{}{}</p:cBhvr>\
             <p:to><p:strVal val=\"{val}\"/></p:to></p:set>",
            Self::tgt(key),
            Self::names(attr)
        )
    }

    fn anim(&mut self, key: u32, attr: &str, from: &str, to: &str, dur: u32) -> String {
        let c = self.ctn(dur, 0, " fill=\"hold\"");
        format!(
            "<p:anim calcmode=\"lin\" valueType=\"num\"><p:cBhvr additive=\"base\">{c}{}{}</p:cBhvr><p:tavLst>\
             <p:tav tm=\"0\"><p:val><p:strVal val=\"{from}\"/></p:val></p:tav><p:tav tm=\"100000\"><p:val><p:strVal val=\"{to}\"/></p:val></p:tav></p:tavLst></p:anim>",
            Self::tgt(key),
            Self::names(attr)
        )
    }

    fn filter(&mut self, key: u32, dir: &str, filter: &str, dur: u32, extra: &str) -> String {
        let c = self.ctn(dur, 0, "");
        format!("<p:animEffect transition=\"{dir}\" filter=\"{filter}\"{extra}><p:cBhvr>{c}{}</p:cBhvr></p:animEffect>", Self::tgt(key))
    }

    fn scale(&mut self, key: u32, by: u32, dur: u32, auto_rev: bool) -> String {
        let c = self.ctn(dur, 0, if auto_rev { " autoRev=\"1\" fill=\"hold\"" } else { " fill=\"hold\"" });
        format!("<p:animScale><p:cBhvr>{c}{}</p:cBhvr><p:by x=\"{by}\" y=\"{by}\"/></p:animScale>", Self::tgt(key))
    }

    fn rot(&mut self, key: u32, by_deg: i32, dur: u32, delay: u32) -> String {
        let c = self.ctn(dur, delay, " fill=\"hold\"");
        format!("<p:animRot by=\"{}\"><p:cBhvr>{c}{}{}</p:cBhvr></p:animRot>", by_deg * 60000, Self::tgt(key), Self::names("r"))
    }

    /// The behaviours of one effect, as PowerPoint writes its presets (simplified where PowerPoint uses formulas).
    fn behaviours(&mut self, a: &Anim) -> String {
        let (k, ms) = (a.key, eff_ms(a));
        match a.class {
            EffectClass::Entrance => {
                let show = self.set(k, "style.visibility", "visible", 0, 1, true);
                show + &match a.effect {
                    entrance::APPEAR => String::new(),
                    entrance::FLY_IN => self.anim(k, "ppt_x", "#ppt_x", "#ppt_x", ms) + &self.anim(k, "ppt_y", "1+#ppt_h/2", "#ppt_y", ms),
                    entrance::ZOOM => {
                        self.anim(k, "ppt_w", "0", "#ppt_w", ms) + &self.anim(k, "ppt_h", "0", "#ppt_h", ms) + &self.filter(k, "in", "fade", ms, "")
                    }
                    entrance::WIPE => self.filter(k, "in", "wipe(left)", ms, ""),
                    entrance::FLOAT_IN => {
                        self.filter(k, "in", "fade", ms, "") + &self.anim(k, "ppt_x", "#ppt_x", "#ppt_x", ms) + &self.anim(k, "ppt_y", "#ppt_y+.1", "#ppt_y", ms)
                    }
                    entrance::SPLIT => self.filter(k, "in", "barn(outVertical)", ms, ""),
                    entrance::WHEEL => self.filter(k, "in", "wheel(1)", ms, ""),
                    entrance::GROW_AND_TURN => {
                        self.anim(k, "ppt_w", "0", "#ppt_w", ms)
                            + &self.anim(k, "ppt_h", "0", "#ppt_h", ms)
                            + &self.anim(k, "style.rotation", "90", "0", ms)
                            + &self.filter(k, "in", "fade", ms, "")
                    }
                    entrance::BOUNCE => self.anim(k, "ppt_y", "#ppt_y-0.25", "#ppt_y", ms) + &self.filter(k, "in", "fade", ms / 4, ""),
                    _ => self.filter(k, "in", "fade", ms, ""),
                }
            }
            EffectClass::Emphasis => match a.effect {
                emphasis::GROW_SHRINK => self.scale(k, 150000, ms, false),
                emphasis::SPIN => self.rot(k, 360, ms, 0),
                emphasis::TRANSPARENCY => self.set(k, "style.opacity", "0.5", 0, ms, true) + &self.filter(k, "in", "image", ms, " prLst=\"opacity: 0.5\""),
                emphasis::COLOR_PULSE => {
                    let c = self.ctn(ms / 2, 0, " autoRev=\"1\" fill=\"hold\"");
                    format!(
                        "<p:animClr clrSpc=\"hsl\" dir=\"cw\"><p:cBhvr override=\"childStyle\">{c}{}{}</p:cBhvr><p:to><a:srgbClr val=\"FFC000\"/></p:to></p:animClr>",
                        Self::tgt(k),
                        Self::names("fillcolor")
                    )
                }
                emphasis::TEETER => {
                    let q = |i: u32| ms * i / 4;
                    let mut s = String::new();
                    for (i, deg) in [4, -8, 8, -4].into_iter().enumerate() {
                        let i = i as u32;
                        s += &self.rot(k, deg, q(i + 1) - q(i), q(i));
                    }
                    s
                }
                emphasis::BOLD_FLASH => self.set(k, "style.fontWeight", "bold", 0, ms, false),
                _ => self.scale(k, 105000, ms / 2, true),
            },
            EffectClass::Motion => {
                let path = a.motion_path();
                let (ex, ey) = path.end();
                let c = self.ctn(ms, 0, " fill=\"hold\"");
                format!(
                    "<p:animMotion origin=\"layout\" ptsTypes=\"\" rAng=\"0\" path=\"{}\"><p:cBhvr>{c}{}<p:attrNameLst>\
                     <p:attrName>ppt_x</p:attrName><p:attrName>ppt_y</p:attrName></p:attrNameLst></p:cBhvr>\
                     <p:by x=\"{}\" y=\"{}\"/></p:animMotion>",
                    path.to_pptx_path(),
                    Self::tgt(k),
                    (ex * 100000.0).round() as i64,
                    (ey * 100000.0).round() as i64
                )
            }
            EffectClass::Exit => {
                let moves = match a.effect {
                    exit::DISAPPEAR => String::new(),
                    exit::FLY_OUT => self.anim(k, "ppt_x", "#ppt_x", "#ppt_x", ms) + &self.anim(k, "ppt_y", "#ppt_y", "1+#ppt_h/2", ms),
                    exit::ZOOM => {
                        self.anim(k, "ppt_w", "#ppt_w", "0", ms) + &self.anim(k, "ppt_h", "#ppt_h", "0", ms) + &self.filter(k, "out", "fade", ms, "")
                    }
                    exit::WIPE => self.filter(k, "out", "wipe(left)", ms, ""),
                    exit::FLOAT_OUT => {
                        self.filter(k, "out", "fade", ms, "") + &self.anim(k, "ppt_x", "#ppt_x", "#ppt_x", ms) + &self.anim(k, "ppt_y", "#ppt_y", "#ppt_y-.1", ms)
                    }
                    exit::SPLIT => self.filter(k, "out", "barn(inVertical)", ms, ""),
                    exit::SHRINK_AND_TURN => {
                        self.anim(k, "ppt_w", "#ppt_w", "0", ms)
                            + &self.anim(k, "ppt_h", "#ppt_h", "0", ms)
                            + &self.anim(k, "style.rotation", "0", "90", ms)
                            + &self.filter(k, "out", "fade", ms, "")
                    }
                    _ => self.filter(k, "out", "fade", ms, ""),
                };
                let at = if a.effect == exit::DISAPPEAR { 0 } else { ms.saturating_sub(1) };
                moves + &self.set(k, "style.visibility", "hidden", at, 1, true)
            }
        }
    }
}

/// The slide's whole `<p:timing>`: the main sequence (tmRoot > mainSeq > click groups > sub-groups > effects) and a
/// `<p:bldLst>` with a `p:bldP` for every animated shape. "" for none.
pub fn timing_pptx_xml(anims: &[Anim]) -> String {
    timing_pptx_xml_for(anims, |_| true)
}

/// Like [`timing_pptx_xml`], with a `p:bldP` only for shapes where `build(key)` is true (PowerPoint gives them to shapes
/// with a text body, not to pictures).
pub fn timing_pptx_xml_for(anims: &[Anim], build: impl Fn(u32) -> bool) -> String {
    if anims.is_empty() {
        return String::new();
    }
    let w = std::cell::RefCell::new(PptxW { id: 2 });
    let close = "</p:childTnLst></p:cTn></p:par>";
    let clicks = nest(
        anims,
        |auto| {
            let id = w.borrow_mut().next();
            let begin = if auto { "<p:cond evt=\"onBegin\" delay=\"0\"><p:tn val=\"2\"/></p:cond>" } else { "" };
            format!("<p:par><p:cTn id=\"{id}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/>{begin}</p:stCondLst><p:childTnLst>")
        },
        |start| {
            let id = w.borrow_mut().next();
            format!("<p:par><p:cTn id=\"{id}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"{start}\"/></p:stCondLst><p:childTnLst>")
        },
        close,
        |a| {
            let mut w = w.borrow_mut();
            let id = w.next();
            let (class, preset, sub) = pptx_preset(a.class, a.effect);
            let node = match a.trigger {
                Trigger::OnClick => "clickEffect",
                Trigger::WithPrevious => "withEffect",
                Trigger::AfterPrevious => "afterEffect",
            };
            format!(
                "<p:par><p:cTn id=\"{id}\" presetID=\"{preset}\" presetClass=\"{class}\" presetSubtype=\"{sub}\" fill=\"hold\" grpId=\"0\" nodeType=\"{node}\">\
                 <p:stCondLst><p:cond delay=\"{}\"/></p:stCondLst><p:childTnLst>{}{close}",
                a.delay_ms,
                w.behaviours(a)
            )
        },
    );
    let mut keys: Vec<u32> = Vec::new();
    for a in anims {
        if !keys.contains(&a.key) && build(a.key) {
            keys.push(a.key);
        }
    }
    let bld: String = keys.iter().map(|k| format!("<p:bldP spid=\"{k}\" grpId=\"0\" animBg=\"1\"/>")).collect();
    let bld = if bld.is_empty() { bld } else { format!("<p:bldLst>{bld}</p:bldLst>") };
    format!(
        "<p:timing xmlns:p=\"{NS_P}\" xmlns:a=\"{NS_A}\"><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst>\
         <p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{clicks}</p:childTnLst></p:cTn>\
         <p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>\
         <p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>\
         </p:childTnLst></p:cTn></p:par></p:tnLst>{bld}</p:timing>"
    )
}

/// First numeric `delay` of a cTn's start conditions.
fn ctn_delay(ctn: &Node) -> u32 {
    ctn.child("p:stCondLst").and_then(|l| l.kids("p:cond").find_map(|c| c.attr("delay").and_then(|d| d.parse().ok()))).unwrap_or(0)
}

/// Keeps a read duration only when it differs from the effect's default (0 stands for the default).
fn read_duration(a: Anim, end: u32) -> Anim {
    let duration_ms = if instant(&a) || end == default_duration_ms(a.class, a.effect) { 0 } else { end };
    Anim { duration_ms, ..a }
}

/// Reads the slide's main animation sequence (from a whole slide or a `p:timing` fragment; an mc:Choice copy comes
/// first). Effects of other classes (media) are skipped.
pub fn timing_from_pptx(slide_xml: &[u8]) -> Vec<Anim> {
    let Ok(root) = xml::parse(slide_xml) else { return Vec::new() };
    let Some(timing) = find_all(&root, "p:timing").into_iter().next() else { return Vec::new() };
    let Some(main) = timing.all("p:cTn").into_iter().find(|c| c.attr("nodeType") == Some("mainSeq")) else { return Vec::new() };
    let mut out = Vec::new();
    for eff in main.all("p:cTn") {
        let class = match eff.attr("presetClass") {
            Some("entr") => EffectClass::Entrance,
            Some("emph") => EffectClass::Emphasis,
            Some("exit") => EffectClass::Exit,
            Some("path") => EffectClass::Motion,
            _ => continue,
        };
        let Some(key) = eff.all("p:spTgt").first().and_then(|t| t.attr("spid")).and_then(|v| v.parse().ok()) else { continue };
        let effect = effect_from_pptx(class, eff.attr("presetID").and_then(|v| v.parse().ok()).unwrap_or(0));
        let trigger = match eff.attr("nodeType") {
            Some("withEffect") => Trigger::WithPrevious,
            Some("afterEffect") => Trigger::AfterPrevious,
            _ => Trigger::OnClick,
        };
        let mut end = 0u32;
        for b in eff.child("p:childTnLst").map(|l| l.children.as_slice()).unwrap_or_default() {
            let Some(bh) = b.child("p:cBhvr") else { continue };
            if bh.all("p:attrName").iter().any(|n| n.text.trim() == "style.visibility") {
                continue;
            }
            let Some(c) = bh.child("p:cTn") else { continue };
            let Some(dur) = c.attr("dur").and_then(|v| v.parse::<u32>().ok()) else { continue };
            let rev = if matches!(c.attr("autoRev"), Some("1" | "true")) { 2 } else { 1 };
            let rep = c.attr("repeatCount").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1000).max(1);
            end = end.max(ctn_delay(c) + dur * rev * rep / 1000);
        }
        let path = if class == EffectClass::Motion {
            eff.all("p:animMotion").first().and_then(|m| m.attr("path")).and_then(MotionPath::from_path)
        } else {
            None
        };
        let effect = path.and_then(|p| p.preset_id()).unwrap_or(effect);
        out.push(read_duration(Anim { key, class, effect, trigger, delay_ms: ctn_delay(eff), duration_ms: 0, path }, end));
    }
    out
}

/// The page's `<anim:par presentation:node-type="timing-root">` with its main sequence, as LibreOffice writes it.
/// `shape_id(key)` gives the `xml:id`/`draw:id` the behaviours target. "" for none.
pub fn timing_odf_xml(anims: &[Anim], shape_id: impl Fn(u32) -> String) -> String {
    if anims.is_empty() {
        return String::new();
    }
    let body = nest(
        anims,
        |auto| format!("<anim:par smil:begin=\"{}\">", if auto { "0s" } else { "next" }),
        |start| format!("<anim:par smil:begin=\"{}\">", secs(start)),
        "</anim:par>",
        |a| odf_effect(a, &esc(&shape_id(a.key))),
    );
    format!(
        "<anim:par xmlns:anim=\"{NS_ANIM}\" xmlns:smil=\"{NS_SMIL}\" xmlns:presentation=\"{NS_PRES}\" xmlns:svg=\"{NS_SVG}\" presentation:node-type=\"timing-root\">\
         <anim:seq presentation:node-type=\"main-sequence\">{body}</anim:seq></anim:par>"
    )
}

/// One effect's `<anim:par>` with its behaviours targeting `id` (already escaped).
fn odf_effect(a: &Anim, id: &str) -> String {
    let ms = eff_ms(a);
    let (preset, sub) = odf_preset(a.class, a.effect);
    let node = match a.trigger {
        Trigger::OnClick => "on-click",
        Trigger::WithPrevious => "with-previous",
        Trigger::AfterPrevious => "after-previous",
    };
    let tg = format!("smil:targetElement=\"{id}\"");
    let set = |at: u32, attr: &str, to: &str| {
        format!("<anim:set smil:begin=\"{}\" smil:dur=\"0.001s\" smil:fill=\"hold\" {tg} smil:attributeName=\"{attr}\" smil:to=\"{to}\"/>", secs(at))
    };
    let animate = |attr: &str, values: &str| {
        format!(
            "<anim:animate smil:dur=\"{}\" smil:fill=\"hold\" {tg} smil:attributeName=\"{attr}\" smil:values=\"{values}\" smil:keyTimes=\"0;1\" presentation:additive=\"base\"/>",
            secs(ms)
        )
    };
    let filt = |ty: &str, st: &str, extra: &str| format!("<anim:transitionFilter smil:dur=\"{}\" {tg} smil:type=\"{ty}\" smil:subtype=\"{st}\"{extra}/>", secs(ms));
    let transform = |ty: &str, dur: u32, extra: &str| format!("<anim:animateTransform smil:dur=\"{}\" smil:fill=\"hold\" {tg}{extra} svg:type=\"{ty}\"/>", secs(dur));
    const OUT: &str = " smil:mode=\"out\"";
    let b = match a.class {
        EffectClass::Entrance => {
            set(0, "visibility", "visible")
                + &match a.effect {
                    entrance::APPEAR => String::new(),
                    entrance::FLY_IN => animate("x", "x;x") + &animate("y", "1+height/2;y"),
                    entrance::ZOOM => animate("width", "0;width") + &animate("height", "0;height"),
                    entrance::WIPE => filt("barWipe", "leftToRight", ""),
                    entrance::FLOAT_IN => filt("fade", "crossfade", "") + &animate("y", "y+0.1;y"),
                    entrance::SPLIT => filt("barnDoorWipe", "vertical", ""),
                    entrance::WHEEL => filt("clockWipe", "clockwiseTwelve", ""),
                    entrance::GROW_AND_TURN => {
                        animate("width", "0;width")
                            + &animate("height", "0;height")
                            + &transform("rotate", ms, " smil:from=\"90\" smil:to=\"0\"")
                            + &filt("fade", "crossfade", "")
                    }
                    entrance::BOUNCE => animate("y", "y-0.25;y") + &filt("fade", "crossfade", ""),
                    _ => filt("fade", "crossfade", ""),
                }
        }
        EffectClass::Emphasis => match a.effect {
            emphasis::GROW_SHRINK => transform("scale", ms, " smil:to=\"1.5,1.5\""),
            emphasis::SPIN => transform("rotate", ms, " smil:by=\"360\""),
            emphasis::TRANSPARENCY => format!("<anim:set smil:dur=\"{}\" smil:fill=\"hold\" {tg} smil:attributeName=\"opacity\" smil:to=\"0.5\"/>", secs(ms)),
            emphasis::COLOR_PULSE => format!(
                "<anim:animateColor smil:dur=\"{}\" smil:autoReverse=\"true\" smil:fill=\"hold\" {tg} smil:attributeName=\"fill-color\" smil:to=\"#ffc000\" \
                 anim:color-interpolation=\"rgb\" anim:color-interpolation-direction=\"clockwise\"/>",
                secs(ms / 2)
            ),
            emphasis::TEETER => transform("rotate", ms, " smil:values=\"0;4;-4;4;-4;0\" smil:keyTimes=\"0;0.2;0.4;0.6;0.8;1\""),
            emphasis::BOLD_FLASH => format!("<anim:set smil:dur=\"{}\" {tg} smil:attributeName=\"font-weight\" smil:to=\"bold\"/>", secs(ms)),
            _ => transform("scale", ms / 2, " smil:autoReverse=\"true\" smil:to=\"1.05,1.05\""),
        },
        EffectClass::Motion => format!(
            "<anim:animateMotion smil:dur=\"{}\" smil:fill=\"hold\" {tg} svg:path=\"{}\"/>",
            secs(ms),
            a.motion_path().to_odf_path()
        ),
        EffectClass::Exit => {
            let moves = match a.effect {
                exit::DISAPPEAR => String::new(),
                exit::FLY_OUT => animate("x", "x;x") + &animate("y", "y;1+height/2"),
                exit::ZOOM => animate("width", "width;0") + &animate("height", "height;0"),
                exit::WIPE => filt("barWipe", "leftToRight", OUT),
                exit::FLOAT_OUT => filt("fade", "crossfade", OUT) + &animate("y", "y;y-0.1"),
                exit::SPLIT => filt("barnDoorWipe", "vertical", " smil:direction=\"reverse\" smil:mode=\"out\""),
                exit::SHRINK_AND_TURN => {
                    animate("width", "width;0")
                        + &animate("height", "height;0")
                        + &transform("rotate", ms, " smil:from=\"0\" smil:to=\"90\"")
                        + &filt("fade", "crossfade", OUT)
                }
                _ => filt("fade", "crossfade", OUT),
            };
            moves + &set(if a.effect == exit::DISAPPEAR { 0 } else { ms }, "visibility", "hidden")
        }
    };
    let sub = sub.map(|s| format!(" presentation:preset-sub-type=\"{s}\"")).unwrap_or_default();
    format!(
        "<anim:par smil:begin=\"{}\" smil:fill=\"hold\" presentation:node-type=\"{node}\" presentation:preset-class=\"{}\" presentation:preset-id=\"{preset}\"{sub}>{b}</anim:par>",
        secs(a.delay_ms),
        class_odf(a.class)
    )
}

/// Reads the main sequence from a `draw:page` (or any fragment holding it). `key_of(id)` maps a `smil:targetElement`
/// to a shape key; effects whose target it does not know, and other classes (media), are skipped.
pub fn timing_from_odf(page_xml: &[u8], key_of: impl Fn(&str) -> Option<u32>) -> Vec<Anim> {
    let Ok(root) = xml::parse(page_xml) else { return Vec::new() };
    let Some(main) = find_all(&root, "anim:seq").into_iter().find(|s| s.attr("presentation:node-type") == Some("main-sequence")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for eff in main.all("anim:par") {
        let class = match eff.attr("presentation:preset-class") {
            Some("entrance") => EffectClass::Entrance,
            Some("emphasis") => EffectClass::Emphasis,
            Some("exit") => EffectClass::Exit,
            Some("motion-path") | Some("motion") => EffectClass::Motion,
            _ => continue,
        };
        let Some(key) = eff.children.iter().find_map(|c| first_attr(c, "smil:targetElement")).and_then(&key_of) else { continue };
        let effect = effect_from_odf(class, eff.attr("presentation:preset-id").unwrap_or(""));
        let trigger = match eff.attr("presentation:node-type") {
            Some("with-previous") => Trigger::WithPrevious,
            Some("after-previous") => Trigger::AfterPrevious,
            _ => Trigger::OnClick,
        };
        let mut end = 0u32;
        for b in &eff.children {
            if b.attr("smil:attributeName") == Some("visibility") {
                continue;
            }
            let Some(dur) = b.attr("smil:dur").and_then(parse_clock_ms) else { continue };
            let begin = b.attr("smil:begin").and_then(parse_clock_ms).unwrap_or(0);
            let rev = if b.attr("smil:autoReverse") == Some("true") { 2 } else { 1 };
            end = end.max(begin + dur * rev);
        }
        let delay_ms = eff.attr("smil:begin").and_then(parse_clock_ms).unwrap_or(0);
        let path = if class == EffectClass::Motion {
            eff.all("anim:animateMotion").first().and_then(|m| m.attr("svg:path")).and_then(MotionPath::from_path)
        } else {
            None
        };
        out.push(read_duration(Anim { key, class, effect, trigger, delay_ms, duration_ms: 0, path }, end));
    }
    out
}

/// A shape's look at one moment of the slide show. Offsets are fractions of the slide; scale is about the shape's centre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeState {
    pub key: u32,
    pub visible: bool,
    pub opacity: f32,
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub rotation_deg: f32,
}

/// The animations of one slide laid out in time, for playback.
#[derive(Debug, Clone)]
pub struct Timeline {
    items: Vec<(Anim, Slot)>,
    keys: Vec<u32>,
    clicks: u32,
}

impl Timeline {
    /// Lays out `anims` (in sequence order). `all_keys` are every shape on the slide, in drawing order; animated shapes
    /// missing from it are added at the end.
    pub fn new(anims: &[Anim], all_keys: &[u32]) -> Self {
        let slots = schedule(anims);
        let mut keys = all_keys.to_vec();
        for a in anims {
            if !keys.contains(&a.key) {
                keys.push(a.key);
            }
        }
        let clicks = slots.last().map_or(0, |s| s.click);
        Timeline { items: anims.iter().copied().zip(slots).collect(), keys, clicks }
    }

    /// Clicks before the next slide (one per on-click animation).
    pub fn clicks(&self) -> u32 {
        self.clicks
    }

    /// True when some animations play by themselves when the slide opens (click 0).
    pub fn plays_on_open(&self) -> bool {
        self.items.first().is_some_and(|(_, s)| s.click == 0)
    }

    /// How long the animations of `click` (0 = those that play when the slide opens) run, in ms.
    pub fn click_duration_ms(&self, click: u32) -> u32 {
        self.items.iter().filter(|(_, s)| s.click == click).map(|(_, s)| s.end).max().unwrap_or(0)
    }

    /// Every shape's state after `click` clicks, `t_ms` after the last one (`u32::MAX` = all of that click finished).
    /// Shapes whose first animation is an entrance are hidden until it starts.
    pub fn state_at(&self, click: u32, t_ms: u32) -> Vec<ShapeState> {
        let mut st: Vec<ShapeState> = self
            .keys
            .iter()
            .map(|&key| {
                let hidden = self.items.iter().find(|(a, _)| a.key == key).is_some_and(|(a, _)| a.class == EffectClass::Entrance);
                ShapeState { key, visible: !hidden, opacity: 1.0, dx: 0.0, dy: 0.0, scale: 1.0, rotation_deg: 0.0 }
            })
            .collect();
        for (a, s) in &self.items {
            let now = match s.click.cmp(&click) {
                std::cmp::Ordering::Less => u32::MAX,
                std::cmp::Ordering::Equal => t_ms,
                std::cmp::Ordering::Greater => continue,
            };
            if now < s.start {
                continue;
            }
            let len = s.end - s.start;
            let p = if len == 0 || now >= s.end { 1.0 } else { (now - s.start) as f32 / len as f32 };
            if let Some(x) = st.iter_mut().find(|x| x.key == a.key) {
                apply(x, a, p);
            }
        }
        st
    }
}

/// Sets every look field of a shape state.
fn put(x: &mut ShapeState, visible: bool, opacity: f32, dx: f32, dy: f32, scale: f32, rotation_deg: f32) {
    *x = ShapeState { key: x.key, visible, opacity, dx, dy, scale, rotation_deg };
}

/// Applies one animation at progress `p` (0..1) to a shape's state. Entrances and exits set the look; emphasis
/// effects change it (grow/shrink and transparency hold their end state, spin ends where it started).
fn apply(x: &mut ShapeState, a: &Anim, p: f32) {
    use std::f32::consts::PI;
    let e = ease(p);
    let bump = (PI * p).sin();
    match a.class {
        EffectClass::Entrance => match a.effect {
            entrance::APPEAR => put(x, true, 1.0, 0.0, 0.0, 1.0, 0.0),
            entrance::FLY_IN => put(x, true, 1.0, 0.0, 1.0 - e, 1.0, 0.0),
            entrance::ZOOM => put(x, true, e, 0.0, 0.0, e, 0.0),
            entrance::FLOAT_IN => put(x, true, e, 0.0, 0.1 * (1.0 - e), 1.0, 0.0),
            entrance::GROW_AND_TURN => put(x, true, e, 0.0, 0.0, e, 90.0 * (1.0 - e)),
            entrance::BOUNCE => {
                let dy = if p >= 1.0 { 0.0 } else { -0.25 * (1.0 - p) * (p * 2.5 * PI).cos().abs() };
                put(x, true, (p * 4.0).min(1.0), 0.0, dy, 1.0, 0.0)
            }
            // Fade, and the wipes (a shape state has no clip): fade in.
            _ => put(x, true, e, 0.0, 0.0, 1.0, 0.0),
        },
        EffectClass::Exit => match a.effect {
            _ if p >= 1.0 => put(x, false, 1.0, 0.0, 0.0, 1.0, 0.0),
            exit::DISAPPEAR => put(x, false, 1.0, 0.0, 0.0, 1.0, 0.0),
            exit::FLY_OUT => put(x, true, 1.0, 0.0, e, 1.0, 0.0),
            exit::ZOOM => put(x, true, 1.0 - e, 0.0, 0.0, 1.0 - e, 0.0),
            exit::FLOAT_OUT => put(x, true, 1.0 - e, 0.0, -0.1 * e, 1.0, 0.0),
            exit::SHRINK_AND_TURN => put(x, true, 1.0 - e, 0.0, 0.0, 1.0 - e, 90.0 * e),
            _ => put(x, true, 1.0 - e, 0.0, 0.0, 1.0, 0.0),
        },
        EffectClass::Motion => {
            let (dx, dy) = a.motion_path().sample(e);
            x.visible = true;
            x.dx = dx;
            x.dy = dy;
        }
        EffectClass::Emphasis => match a.effect {
            emphasis::GROW_SHRINK => x.scale *= 1.0 + 0.5 * e,
            emphasis::SPIN => x.rotation_deg += if p >= 1.0 { 0.0 } else { 360.0 * e },
            emphasis::TRANSPARENCY => x.opacity *= 1.0 - 0.5 * e,
            emphasis::COLOR_PULSE => x.opacity *= 1.0 - 0.4 * bump,
            emphasis::TEETER => x.rotation_deg += 4.0 * (4.0 * PI * p).sin() * (1.0 - p),
            emphasis::BOLD_FLASH => x.scale *= 1.0 + 0.03 * bump,
            _ => x.scale *= 1.0 + 0.05 * bump,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(kind: TransitionKind, duration_ms: u32, direction: Dir, adv: Option<u32>) -> Transition {
        Transition { kind, duration_ms, direction, advance_after_ms: adv }
    }

    fn wrap(fragment: &str) -> Vec<u8> {
        format!("<p:sld xmlns:p=\"{NS_P}\"><p:cSld/>{fragment}</p:sld>").into_bytes()
    }

    fn dirs(kind: TransitionKind) -> Vec<Dir> {
        match kind {
            TransitionKind::Reveal => vec![Dir::Left, Dir::Right],
            k if k.has_direction() => vec![Dir::Left, Dir::Right, Dir::Up, Dir::Down],
            _ => vec![Dir::Left],
        }
    }

    fn attrs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn transition_ids_are_stable() {
        let ids: Vec<u32> = TransitionKind::ALL.iter().map(|k| k.id()).collect();
        assert_eq!(ids, (0..12).collect::<Vec<_>>());
        assert_eq!(TransitionKind::from_id(5), Some(TransitionKind::Zoom));
        assert_eq!(TransitionKind::from_id(6), Some(TransitionKind::Morph));
        assert_eq!(TransitionKind::from_id(10), Some(TransitionKind::Dissolve));
        assert_eq!(TransitionKind::from_id(99), None);
    }

    #[test]
    fn pptx_round_trips_every_kind_and_direction() {
        for kind in TransitionKind::ALL.into_iter().skip(1) {
            for dir in dirs(kind) {
                for (dur, adv) in [(0, None), (1700, Some(3000)), (400, None)] {
                    let t = tr(kind, dur, dir, adv);
                    let x = transition_pptx_xml(&t);
                    assert!(xml::parse(x.as_bytes()).is_ok(), "{x}");
                    assert_eq!(transition_from_pptx(&wrap(&x)), Some(t), "{x}");
                    assert_eq!(transition_from_pptx(x.as_bytes()), Some(t), "fragment {x}");
                }
            }
        }
    }

    #[test]
    fn none_writes_nothing_unless_it_advances() {
        assert_eq!(transition_pptx_xml(&Transition::default()), "");
        let t = tr(TransitionKind::None, 0, Dir::Left, Some(5000));
        let x = transition_pptx_xml(&t);
        assert!(x.contains("advTm=\"5000\""));
        assert_eq!(transition_from_pptx(&wrap(&x)), Some(t));
        assert_eq!(transition_from_pptx(&wrap("")), None);
        assert!(transition_odf_attrs(&Transition::default()).is_empty());
        let a = transition_odf_attrs(&t);
        assert_eq!(transition_from_odf(&a), Some(t));
    }

    #[test]
    fn morph_is_written_like_powerpoint() {
        let x = transition_pptx_xml(&Transition::new(TransitionKind::Morph));
        assert!(x.starts_with("<mc:AlternateContent xmlns:mc="));
        assert!(x.contains(&format!("<mc:Choice xmlns:p159=\"{NS_P159}\" xmlns:p14=\"{NS_P14}\" Requires=\"p159\">")));
        assert!(x.contains("<p:transition spd=\"slow\" p14:dur=\"2000\"><p159:morph option=\"byObject\"/></p:transition>"));
        assert!(x.contains("<mc:Fallback><p:transition spd=\"slow\"><p:fade/></p:transition></mc:Fallback>"));
        let n = xml::parse(x.as_bytes()).unwrap();
        assert_eq!(n.all("p:transition").len(), 2);
        // A set duration on an older kind also goes through p14:dur.
        let x = transition_pptx_xml(&tr(TransitionKind::Push, 400, Dir::Up, None));
        assert!(x.contains("Requires=\"p14\"") && x.contains("p14:dur=\"400\"") && x.contains("<p:push dir=\"u\"/>") && x.contains("spd=\"fast\""));
    }

    #[test]
    fn reads_choice_before_fallback() {
        let slide = format!(
            "<p:sld xmlns:p=\"{NS_P}\" xmlns:mc=\"{NS_MC}\"><p:cSld/><mc:AlternateContent><mc:Choice xmlns:p159=\"{NS_P159}\" Requires=\"p159\">\
             <p:transition spd=\"slow\" p14:dur=\"2500\" xmlns:p14=\"{NS_P14}\" advTm=\"4000\"><p159:morph option=\"byWord\"/></p:transition></mc:Choice>\
             <mc:Fallback><p:transition spd=\"slow\" advTm=\"4000\"><p:fade/></p:transition></mc:Fallback></mc:AlternateContent></p:sld>"
        );
        assert_eq!(transition_from_pptx(slide.as_bytes()), Some(tr(TransitionKind::Morph, 2500, Dir::Left, Some(4000))));
        // Shapes inside other AlternateContent blocks do not get in the way.
        let slide = format!(
            "<p:sld xmlns:p=\"{NS_P}\"><p:cSld><p:spTree><mc:AlternateContent><mc:Choice Requires=\"x\"><p:sp/></mc:Choice></mc:AlternateContent></p:spTree></p:cSld>\
             <p:transition spd=\"fast\"><p:cover dir=\"rd\"/></p:transition></p:sld>"
        );
        assert_eq!(transition_from_pptx(slide.as_bytes()), Some(tr(TransitionKind::Cover, 500, Dir::Right, None)));
    }

    #[test]
    fn reads_what_the_kotlin_writers_write() {
        let k = |inner: &str| wrap(&format!("<p:transition spd=\"med\">{inner}</p:transition>"));
        assert_eq!(transition_from_pptx(&k("<p:push dir=\"l\"/>")), Some(tr(TransitionKind::Push, 0, Dir::Left, None)));
        assert_eq!(transition_from_pptx(&k("<p:wipe dir=\"r\"/>")), Some(tr(TransitionKind::Wipe, 0, Dir::Right, None)));
        assert_eq!(transition_from_pptx(&k("<p:cover dir=\"l\"/>")).unwrap().kind, TransitionKind::Cover);
        assert_eq!(transition_from_pptx(&k("<p:zoom/>")).unwrap().kind, TransitionKind::Zoom);
        assert_eq!(transition_from_pptx(&k("<p:fade/>")).unwrap().kind, TransitionKind::Fade);
        let odf = |ty: &str, sub: &str| transition_from_odf(&attrs(&[("smil:type", ty), ("smil:subtype", sub), ("presentation:transition-speed", "medium")]));
        assert_eq!(odf("pushWipe", "fromRight"), Some(tr(TransitionKind::Push, 0, Dir::Left, None)));
        assert_eq!(odf("barWipe", "leftToRight"), Some(tr(TransitionKind::Wipe, 0, Dir::Right, None)));
        assert_eq!(odf("slideWipe", "fromRight"), Some(tr(TransitionKind::Cover, 0, Dir::Left, None)));
        assert_eq!(odf("ellipseWipe", "circle").unwrap().kind, TransitionKind::Zoom);
        assert_eq!(odf("fade", "crossfade").unwrap().kind, TransitionKind::Fade);
    }

    #[test]
    fn odf_round_trips_every_kind_but_morph() {
        for kind in TransitionKind::ALL.into_iter().skip(1).filter(|k| *k != TransitionKind::Morph) {
            for dir in [Dir::Left, Dir::Right, Dir::Up, Dir::Down].into_iter().filter(|d| kind.has_direction() || *d == Dir::Left) {
                for (dur, adv) in [(0, None), (1700, Some(3000)), (2500, Some(1250))] {
                    let t = tr(kind, dur, dir, adv);
                    let a = transition_odf_attrs(&t);
                    assert!(a.iter().all(|(k, _)| ODF_TRANSITION_ATTRS.contains(&k.as_str())));
                    assert_eq!(transition_from_odf(&a), Some(t), "{a:?}");
                }
            }
        }
    }

    #[test]
    fn odf_morph_is_a_fade_and_attrs_make_xml() {
        let a = transition_odf_attrs(&tr(TransitionKind::Morph, 0, Dir::Left, None));
        assert_eq!(transition_from_odf(&a).unwrap().kind, TransitionKind::Fade);
        let a = transition_odf_attrs(&tr(TransitionKind::Wipe, 1500, Dir::Up, Some(5000)));
        let props: String = a.iter().map(|(k, v)| format!(" {k}=\"{}\"", esc(v))).collect();
        let n = xml::parse(format!("<style:drawing-page-properties{props}/>").as_bytes()).unwrap();
        assert_eq!(n.attr("smil:dur"), Some("1.5s"));
        assert_eq!(n.attr("presentation:duration"), Some("PT00H00M05S"));
        assert_eq!(n.attr("smil:direction"), Some("reverse"));
        assert_eq!(n.attr("presentation:transition-type"), Some("automatic"));
    }

    #[test]
    fn parses_clock_values() {
        assert_eq!(parse_clock_ms("2s"), Some(2000));
        assert_eq!(parse_clock_ms("0.5s"), Some(500));
        assert_eq!(parse_clock_ms("750ms"), Some(750));
        assert_eq!(parse_clock_ms("PT2S"), Some(2000));
        assert_eq!(parse_clock_ms("PT00H01M02.500S"), Some(62500));
        assert_eq!(parse_clock_ms("1.25"), Some(1250));
        assert_eq!(parse_clock_ms("next"), None);
        assert_eq!(secs(500), "0.5s");
        assert_eq!(secs(2000), "2s");
        assert_eq!(secs(1250), "1.25s");
        assert_eq!(iso_duration(1250), "PT00H00M01.250S");
    }

    #[test]
    fn frames_start_and_end_in_place() {
        for kind in TransitionKind::ALL {
            for dir in [Dir::Left, Dir::Right, Dir::Up, Dir::Down] {
                let (o, i) = transition_frame(kind, dir, 1.0);
                assert_eq!(i, Layer::SHOWN, "{kind:?} {dir:?}");
                assert_eq!(o.opacity, 0.0);
                let (o, i) = transition_frame(kind, dir, 0.0);
                assert_eq!((o.opacity, o.dx, o.dy, o.scale), (1.0, 0.0, 0.0, 1.0), "{kind:?} {dir:?}");
                // Nothing of the new slide shows yet: transparent, off the slide, clipped to nothing, or under the old one.
                let (l, t, r, b) = i.clip;
                let unseen = i.opacity == 0.0 || i.dx.abs() == 1.0 || i.dy.abs() == 1.0 || r <= l || b <= t || !incoming_on_top(kind, dir);
                assert!(unseen, "{kind:?} {dir:?} {i:?}");
            }
        }
    }

    #[test]
    fn mid_frames_move_and_clip() {
        let (o, i) = transition_frame(TransitionKind::Push, Dir::Left, 0.5);
        assert!((o.dx + 0.5).abs() < 1e-6 && (i.dx - 0.5).abs() < 1e-6);
        let (_, i) = transition_frame(TransitionKind::Wipe, Dir::Right, 0.5);
        assert!((i.clip.2 - 0.5).abs() < 1e-6);
        let (o, _) = transition_frame(TransitionKind::Split, Dir::Left, 0.5);
        assert!((o.clip.0 - 0.25).abs() < 1e-6 && !incoming_on_top(TransitionKind::Split, Dir::Left));
        let (_, i) = transition_frame(TransitionKind::Morph, Dir::Left, 0.5);
        assert!((i.opacity - 0.5).abs() < 1e-6);
    }

    #[test]
    fn ease_is_monotonic_and_symmetric() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert!((ease(0.5) - 0.5).abs() < 1e-6);
        assert!((ease(0.25) + ease(0.75) - 1.0).abs() < 1e-6);
        let v: Vec<f32> = (0..=20).map(|i| ease(i as f32 / 20.0)).collect();
        assert!(v.windows(2).all(|w| w[1] >= w[0]));
        assert_eq!(ease(-1.0), 0.0);
    }

    #[test]
    fn morph_matches_forced_names_first() {
        let r = (0.0, 0.0, 0.1, 0.1);
        let n = |s: &str| (s.to_string(), r);
        let from = vec![n("Title"), n("!!logo"), n(""), n("Box"), n("Box")];
        let to = vec![n("Box"), n("!!logo"), n("Title"), n(""), n("Other")];
        assert_eq!(morph_pairs(&from, &to), vec![(0, 2), (1, 1), (3, 0)]);
        assert_eq!(lerp_rect((0.0, 0.0, 1.0, 1.0), (1.0, 2.0, 3.0, 5.0), 0.5), (0.5, 1.0, 2.0, 3.0));
        assert_eq!(lerp_rect((0.1, 0.2, 0.3, 0.4), (1.0, 2.0, 3.0, 5.0), 0.0), (0.1, 0.2, 0.3, 0.4));
    }

    fn a(key: u32, class: EffectClass, effect: u16, trigger: Trigger, delay_ms: u32, duration_ms: u32) -> Anim {
        Anim { key, class, effect, trigger, delay_ms, duration_ms, path: None }
    }

    fn mix() -> Vec<Anim> {
        use EffectClass::*;
        use Trigger::*;
        vec![
            a(4, Entrance, entrance::FLY_IN, WithPrevious, 0, 0),
            a(5, Entrance, entrance::FADE, OnClick, 0, 0),
            a(6, Entrance, entrance::BOUNCE, WithPrevious, 250, 1200),
            a(5, Emphasis, emphasis::SPIN, AfterPrevious, 0, 0),
            a(5, Emphasis, emphasis::TEETER, OnClick, 0, 800),
            a(6, Emphasis, emphasis::PULSE, WithPrevious, 100, 600),
            a(7, Emphasis, emphasis::TRANSPARENCY, WithPrevious, 0, 0),
            a(7, Emphasis, emphasis::COLOR_PULSE, AfterPrevious, 0, 0),
            a(4, Exit, exit::FLY_OUT, AfterPrevious, 300, 700),
            a(5, Exit, exit::DISAPPEAR, OnClick, 0, 0),
            a(6, Exit, exit::SHRINK_AND_TURN, WithPrevious, 0, 900),
        ]
    }

    /// Every effect of every class, one per click.
    fn every_effect() -> Vec<Anim> {
        let mut v = Vec::new();
        for class in [EffectClass::Entrance, EffectClass::Emphasis, EffectClass::Exit, EffectClass::Motion] {
            for e in 0..effect_count(class) {
                v.push(a(10 + v.len() as u32, class, e, Trigger::OnClick, 0, 0));
            }
        }
        v
    }

    #[test]
    fn effect_tables_are_consistent() {
        for class in [EffectClass::Entrance, EffectClass::Emphasis, EffectClass::Exit] {
            for e in 0..effect_count(class) {
                let (_, id, _) = pptx_preset(class, e);
                assert_eq!(effect_from_pptx(class, id), e, "{class:?} {e}");
                let (odf, _) = odf_preset(class, e);
                assert_eq!(effect_from_odf(class, &odf), e, "{class:?} {odf}");
            }
        }
        assert_eq!(pptx_preset(EffectClass::Entrance, entrance::APPEAR), ("entr", 1, 0));
        assert_eq!(pptx_preset(EffectClass::Entrance, entrance::WIPE), ("entr", 22, 8));
        assert_eq!(pptx_preset(EffectClass::Emphasis, emphasis::SPIN), ("emph", 8, 0));
        assert_eq!(odf_preset(EffectClass::Exit, exit::FLY_OUT), ("ooo-exit-fly-out".to_string(), Some("from-bottom")));
        // The ids the Kotlin reader knew still read the same.
        assert_eq!(effect_from_pptx(EffectClass::Entrance, 23), entrance::ZOOM);
        assert_eq!(effect_from_odf(EffectClass::Entrance, "ooo-entrance-venetian-blinds"), entrance::WIPE);
    }

    /// What reading `anims` back gives: a motion animation returns with the path geometry the file carried (its
    /// preset's, spelled out), where the one written may have left it to the preset.
    fn read_back(anims: &[Anim]) -> Vec<Anim> {
        anims
            .iter()
            .map(|a| {
                if a.class == EffectClass::Motion {
                    let path = MotionPath::from_path(&a.motion_path().to_pptx_path());
                    Anim { path, ..*a }
                } else {
                    *a
                }
            })
            .collect()
    }

    #[test]
    fn pptx_timing_round_trips() {
        for anims in [mix(), every_effect()] {
            let x = timing_pptx_xml(&anims);
            assert!(xml::parse(x.as_bytes()).is_ok());
            assert_eq!(timing_from_pptx(&wrap(&x)), read_back(&anims), "{x}");
            assert_eq!(timing_from_pptx(x.as_bytes()), read_back(&anims));
        }
        assert_eq!(timing_pptx_xml(&[]), "");
        let only = timing_pptx_xml_for(&mix(), |k| k == 5);
        assert!(only.contains("<p:bldP spid=\"5\"") && !only.contains("<p:bldP spid=\"4\""));
    }

    #[test]
    fn pptx_timing_has_unique_ids_and_groups() {
        let x = timing_pptx_xml(&mix());
        let n = xml::parse(x.as_bytes()).unwrap();
        let ids: Vec<&str> = n.all("p:cTn").iter().filter_map(|c| c.attr("id")).collect();
        let mut sorted = ids.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len());
        let main = n.all("p:cTn").into_iter().find(|c| c.attr("nodeType") == Some("mainSeq")).unwrap();
        let groups: Vec<&Node> = main.child("p:childTnLst").unwrap().kids("p:par").collect();
        // An opening group (with-previous first), then three clicks.
        assert_eq!(groups.len(), 4);
        assert!(groups[0].all("p:cond").iter().any(|c| c.attr("evt") == Some("onBegin")));
        assert!(!groups[1].all("p:cond").iter().any(|c| c.attr("evt") == Some("onBegin")));
        // Click 1: fade + bounce together, then the spin after them.
        let subs: Vec<&Node> = groups[1].child("p:cTn").unwrap().child("p:childTnLst").unwrap().kids("p:par").collect();
        assert_eq!(subs.len(), 2);
        assert_eq!(ctn_delay(subs[1].child("p:cTn").unwrap()), 1450);
        assert_eq!(n.all("p:bldP").len(), 4);
    }

    #[test]
    fn reads_kotlin_pptx_builds() {
        // What PptxDoc.setBuilds writes for a fly-in (shape 4), an appear (shape 7) and a fade (shape 9).
        let tgt = |k: u32| format!("<p:tgtEl><p:spTgt spid=\"{k}\"/></p:tgtEl>");
        let anim = |k: u32, id: u32, attr: &str, from: &str, to: &str| {
            format!(
                "<p:anim calcmode=\"lin\" valueType=\"num\"><p:cBhvr additive=\"base\"><p:cTn id=\"{id}\" dur=\"500\" fill=\"hold\"/>{}\
                 <p:attrNameLst><p:attrName>{attr}</p:attrName></p:attrNameLst></p:cBhvr><p:tavLst><p:tav tm=\"0\"><p:val><p:strVal val=\"{from}\"/></p:val></p:tav>\
                 <p:tav tm=\"100000\"><p:val><p:strVal val=\"{to}\"/></p:val></p:tav></p:tavLst></p:anim>",
                tgt(k)
            )
        };
        let click = |k: u32, base: u32, preset: u32, sub: u32, moves: String| {
            format!(
                "<p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst>\
                 <p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
                 <p:par><p:cTn id=\"{}\" presetID=\"{preset}\" presetClass=\"entr\" presetSubtype=\"{sub}\" fill=\"hold\" grpId=\"0\" nodeType=\"clickEffect\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
                 <p:set><p:cBhvr><p:cTn id=\"{}\" dur=\"1\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst></p:cTn>{}\
                 <p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val=\"visible\"/></p:to></p:set>\
                 {moves}</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>",
                base,
                base + 1,
                base + 2,
                base + 3,
                tgt(k)
            )
        };
        let fade = format!("<p:animEffect transition=\"in\" filter=\"fade\"><p:cBhvr><p:cTn id=\"17\" dur=\"500\"/>{}</p:cBhvr></p:animEffect>", tgt(9));
        let clicks = click(4, 3, 2, 4, anim(4, 7, "ppt_x", "#ppt_x", "#ppt_x") + &anim(4, 8, "ppt_y", "1+#ppt_h/2", "#ppt_y"))
            + &click(7, 9, 1, 0, String::new())
            + &click(9, 13, 10, 0, fade);
        let x = format!(
            "<p:timing xmlns:p=\"{NS_P}\"><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst>\
             <p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{clicks}</p:childTnLst></p:cTn>\
             <p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>\
             <p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst>\
             <p:bldLst><p:bldP spid=\"4\" grpId=\"0\"/></p:bldLst></p:timing>"
        );
        use EffectClass::Entrance;
        use Trigger::OnClick;
        let want = vec![a(4, Entrance, entrance::FLY_IN, OnClick, 0, 0), a(7, Entrance, entrance::APPEAR, OnClick, 0, 0), a(9, Entrance, entrance::FADE, OnClick, 0, 0)];
        assert_eq!(timing_from_pptx(&wrap(&x)), want);
        // The Rust writer gives the same reading for the same builds.
        assert_eq!(timing_from_pptx(timing_pptx_xml(&want).as_bytes()), want);
    }

    #[test]
    fn odf_timing_round_trips() {
        for anims in [mix(), every_effect()] {
            let x = timing_odf_xml(&anims, |k| format!("id{k}"));
            assert!(xml::parse(x.as_bytes()).is_ok(), "{x}");
            let page = format!("<draw:page xmlns:draw=\"d\"><draw:frame xml:id=\"id4\"/>{x}</draw:page>");
            let back = timing_from_odf(page.as_bytes(), |s| s.strip_prefix("id").and_then(|n| n.parse().ok()));
            assert_eq!(back, read_back(&anims), "{x}");
            // Unknown targets are skipped.
            assert!(timing_from_odf(page.as_bytes(), |_| None).is_empty());
        }
        assert_eq!(timing_odf_xml(&[], |k| k.to_string()), "");
    }

    #[test]
    fn reads_kotlin_odp_builds() {
        // What OdpDoc.setBuilds writes for a wipe on "vo-anim1" then a fade on "s2".
        let x = "<draw:page><anim:par presentation:node-type=\"timing-root\"><anim:seq presentation:node-type=\"main-sequence\">\
            <anim:par smil:begin=\"next\"><anim:par smil:begin=\"0s\"><anim:par smil:begin=\"0s\" smil:fill=\"hold\" presentation:node-type=\"on-click\" presentation:preset-class=\"entrance\" presentation:preset-id=\"ooo-entrance-wipe\" presentation:preset-sub-type=\"from-left\">\
            <anim:set smil:begin=\"0s\" smil:dur=\"0.001s\" smil:fill=\"hold\" smil:targetElement=\"vo-anim1\" smil:attributeName=\"visibility\" smil:to=\"visible\"/>\
            <anim:transitionFilter smil:dur=\"0.5s\" smil:targetElement=\"vo-anim1\" smil:type=\"barWipe\" smil:subtype=\"leftToRight\"/></anim:par></anim:par></anim:par>\
            <anim:par smil:begin=\"next\"><anim:par smil:begin=\"0s\"><anim:par smil:begin=\"0s\" smil:fill=\"hold\" presentation:node-type=\"on-click\" presentation:preset-class=\"entrance\" presentation:preset-id=\"ooo-entrance-fade-in\">\
            <anim:set smil:begin=\"0s\" smil:dur=\"0.001s\" smil:fill=\"hold\" smil:targetElement=\"s2\" smil:attributeName=\"visibility\" smil:to=\"visible\"/>\
            <anim:transitionFilter smil:dur=\"0.5s\" smil:targetElement=\"s2\" smil:type=\"fade\" smil:subtype=\"crossfade\"/></anim:par></anim:par></anim:par>\
            </anim:seq></anim:par></draw:page>";
        let key_of = |s: &str| match s {
            "vo-anim1" => Some(1),
            "s2" => Some(2),
            _ => None,
        };
        use EffectClass::Entrance;
        use Trigger::OnClick;
        assert_eq!(timing_from_odf(x.as_bytes(), key_of), vec![a(1, Entrance, entrance::WIPE, OnClick, 0, 0), a(2, Entrance, entrance::FADE, OnClick, 0, 0)]);
    }

    fn vis(st: &[ShapeState], key: u32) -> bool {
        st.iter().find(|s| s.key == key).unwrap().visible
    }

    #[test]
    fn timeline_shows_entrances_on_their_click() {
        use EffectClass::*;
        use Trigger::*;
        let anims = vec![a(2, Entrance, entrance::FADE, OnClick, 0, 0), a(3, Entrance, entrance::APPEAR, OnClick, 0, 0), a(3, Exit, exit::FADE, OnClick, 0, 0)];
        let tl = Timeline::new(&anims, &[1, 2, 3]);
        assert_eq!(tl.clicks(), 3);
        assert!(!tl.plays_on_open());
        let s0 = tl.state_at(0, u32::MAX);
        assert!(vis(&s0, 1) && !vis(&s0, 2) && !vis(&s0, 3));
        let two = tl.state_at(1, 250)[1];
        assert!(two.visible && two.opacity > 0.0 && two.opacity < 1.0);
        let s1 = tl.state_at(1, u32::MAX);
        assert!(vis(&s1, 2) && !vis(&s1, 3) && s1[1].opacity == 1.0);
        assert!(vis(&tl.state_at(2, 0), 3));
        assert!(vis(&tl.state_at(3, 100), 3));
        assert!(!vis(&tl.state_at(3, u32::MAX), 3));
        assert_eq!(tl.click_duration_ms(1), 500);
        assert_eq!(tl.click_duration_ms(2), 0);
    }

    #[test]
    fn after_previous_waits_for_the_group() {
        use EffectClass::*;
        use Trigger::*;
        let anims = vec![
            a(1, Entrance, entrance::FADE, OnClick, 0, 400),
            a(2, Entrance, entrance::FADE, WithPrevious, 0, 1000),
            a(3, Entrance, entrance::APPEAR, AfterPrevious, 200, 0),
        ];
        let tl = Timeline::new(&anims, &[]);
        assert_eq!(tl.clicks(), 1);
        assert!(!vis(&tl.state_at(1, 1100), 3));
        assert!(vis(&tl.state_at(1, 1200), 3));
        assert_eq!(tl.click_duration_ms(1), 1200);
        // An opening group plays without a click.
        let tl = Timeline::new(&[a(9, Entrance, entrance::FADE, AfterPrevious, 0, 0)], &[9]);
        assert_eq!(tl.clicks(), 0);
        assert!(tl.plays_on_open());
        assert_eq!(tl.state_at(0, 0)[0].opacity, 0.0);
        assert!(vis(&tl.state_at(0, u32::MAX), 9));
    }

    #[test]
    fn emphasis_plays_and_holds() {
        use EffectClass::*;
        use Trigger::*;
        let anims = vec![a(1, Emphasis, emphasis::SPIN, OnClick, 0, 1000), a(1, Emphasis, emphasis::TRANSPARENCY, OnClick, 0, 1000)];
        let tl = Timeline::new(&anims, &[1]);
        assert!(vis(&tl.state_at(0, 0), 1));
        assert!((tl.state_at(1, 500)[0].rotation_deg - 180.0).abs() < 1e-3);
        assert_eq!(tl.state_at(1, u32::MAX)[0].rotation_deg, 0.0);
        let mid = tl.state_at(2, 500)[0];
        assert!(mid.opacity < 1.0 && mid.opacity > 0.5);
        assert!((tl.state_at(2, u32::MAX)[0].opacity - 0.5).abs() < 1e-6);
        let pulse = Timeline::new(&[a(1, Emphasis, emphasis::PULSE, OnClick, 0, 0)], &[1]);
        assert!(pulse.state_at(1, 250)[0].scale > 1.0);
        assert!((pulse.state_at(1, u32::MAX)[0].scale - 1.0).abs() < 1e-6);
    }

    #[test]
    fn every_effect_ends_cleanly() {
        let anims = every_effect();
        let tl = Timeline::new(&anims, &[]);
        let end = tl.state_at(tl.clicks(), u32::MAX);
        for (s, an) in end.iter().zip(&anims) {
            // Each shape's last effect here is its only one.
            match an.class {
                EffectClass::Entrance => assert!(s.visible && s.opacity == 1.0 && s.dx == 0.0 && s.dy == 0.0 && s.scale == 1.0, "{an:?} {s:?}"),
                EffectClass::Exit => assert!(!s.visible, "{an:?}"),
                EffectClass::Emphasis => assert!(s.visible && s.rotation_deg.abs() < 1e-3, "{an:?} {s:?}"),
                EffectClass::Motion => {
                    let (ex, ey) = an.motion_path().end();
                    assert!(s.visible && (s.dx - ex).abs() < 1e-6 && (s.dy - ey).abs() < 1e-6, "{an:?} {s:?}");
                }
            }
        }
    }

    #[test]
    fn motion_paths_round_trip_pptx_and_odf() {
        use EffectClass::*;
        use Trigger::*;
        for e in 0..effect_count(Motion) {
            let anims = vec![a(7, Motion, e, OnClick, 0, 0)];
            let xml = timing_pptx_xml(&anims);
            assert!(xml.contains("presetClass=\"path\""), "{xml}");
            assert!(xml.contains("<p:animMotion"), "{xml}");
            let back = timing_from_pptx(xml.as_bytes());
            assert_eq!(back.len(), 1, "{xml}");
            assert_eq!(back[0].class, Motion);
            let want = MotionPath::preset(e);
            let got = back[0].path.expect("path geometry survives");
            assert!((got.end().0 - want.end().0).abs() < 0.002 && (got.end().1 - want.end().1).abs() < 0.002, "preset {e}");
            assert_eq!(back[0].duration_ms, 0, "default length stays default");

            let odf = timing_odf_xml(&anims, |k| format!("id{k}"));
            assert!(odf.contains("presentation:preset-class=\"motion-path\""), "{odf}");
            assert!(odf.contains("<anim:animateMotion"), "{odf}");
            let back = timing_from_odf(odf.as_bytes(), |id| id.strip_prefix("id").and_then(|n| n.parse().ok()));
            assert_eq!(back.len(), 1, "{odf}");
            assert_eq!(back[0].class, Motion);
            assert_eq!(back[0].effect, e, "odf preset {e}");
            assert!(back[0].path.is_some());
        }
        // A path of its own (freeform) keeps its geometry, not the preset's.
        let mut custom = a(7, Motion, motion_preset::LINE_RIGHT, OnClick, 250, 3000);
        custom.path = Some(MotionPath::freeform(&[(0.0, 0.0), (0.1, -0.05), (0.2, 0.1)]));
        let back = timing_from_pptx(timing_pptx_xml(&[custom]).as_bytes());
        assert_eq!(back[0].delay_ms, 250);
        assert_eq!(back[0].duration_ms, 3000);
        let got = back[0].path.unwrap();
        assert!((got.end().0 - 0.2).abs() < 0.002 && (got.end().1 - 0.1).abs() < 0.002);
        assert!(got.sample(0.3).1 < 0.0, "the dip survives: {:?}", got.sample(0.3));
    }

    #[test]
    fn motion_plays_along_its_path() {
        use EffectClass::*;
        use Trigger::*;
        let anims = vec![a(1, Motion, motion_preset::LINE_RIGHT, OnClick, 0, 1000)];
        let tl = Timeline::new(&anims, &[1]);
        assert!(vis(&tl.state_at(0, 0), 1), "shown before it moves");
        let mid = tl.state_at(1, 500)[0];
        assert!(mid.visible && (mid.dx - 0.125).abs() < 0.01 && mid.dy.abs() < 1e-6, "{mid:?}");
        let end = tl.state_at(1, u32::MAX)[0];
        assert!((end.dx - 0.25).abs() < 1e-6, "holds at the path's end: {end:?}");
        assert_eq!(tl.click_duration_ms(1), 1000);
        assert_eq!(default_duration_ms(Motion, motion_preset::ARC), 2000);
        assert_eq!(effect_count(Motion), motion_preset::COUNT);
    }
}
