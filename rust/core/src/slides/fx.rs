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
    // The sound of a transition (p:sndAc) stands beside its kind, or alone.
    let (kind, direction) = match node.children.iter().find(|c| !matches!(local(&c.name), "sndAc" | "extLst")) {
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
    /// The first and the last paragraph of the shape's text that the effect is for (0-based, as `SLine::at` counts them). None: the
    /// whole shape. [`NO_PART`] stands for a part of the shape that is not drawn on its own, such as one series of a chart.
    pub paras: Option<(u16, u16)>,
    /// PowerPoint's presetSubtype: the side that a shape comes from or goes to ([`side`]), or how a split opens. 0 = the effect's own.
    pub sub: u16,
    /// How much an emphasis effect does: the size at the end of Grow/Shrink (1.5 = half as big again), the turn of Spin in degrees,
    /// the opacity of Transparency. 0 = the effect's own.
    pub amount: f32,
    /// How often it plays, in thousandths (2000 = two times). 0 = once, [`FOREVER`] = until the slide goes.
    pub repeat: u32,
    /// Each time, it plays backwards too.
    pub reverse: bool,
    /// The text goes word by word or letter by letter: each piece plays the whole effect, [`Anim::gap_ms`] after the one before it.
    pub by: Option<By>,
    pub gap_ms: u32,
    /// The shape that starts it with a tap ("On click of"). None: it belongs to the main sequence. The effects of one shape are a
    /// sequence of their own, with one group of effects for each tap.
    pub on: Option<u32>,
}

/// The pieces that a text goes by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum By {
    Word,
    Letter,
}

/// One paragraph of a shape's text, for the effects that go by word or by letter.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub key: u32,
    /// `SLine::at`
    pub para: u16,
    pub text: String,
    /// The length in bytes of a list number at the start of `text`: it goes with the first piece.
    pub prefix: usize,
}

/// The text of the shapes of a slide.
pub fn texts_of(shapes: &[super::model::SShape]) -> Vec<Text> {
    let keyed = shapes.iter().filter_map(|s| s.key.and_then(|k| u32::try_from(k).ok()).map(|k| (k, s)));
    keyed.flat_map(|(key, s)| s.lines.iter().map(move |l| Text { key, para: l.at, text: l.text.clone(), prefix: l.prefix.len() })).collect()
}

/// Where the pieces of a text start, in bytes. A letter is what a reader sees as one, with its accents and vowel signs. Spaces are no
/// pieces: they go with the piece before them.
fn cuts(t: &Text, by: By) -> Vec<usize> {
    use unicode_segmentation::UnicodeSegmentation;
    let skip = if t.text.is_char_boundary(t.prefix) { t.prefix } else { 0 };
    let mut out = Vec::new();
    let mut gap = true;
    for (i, g) in t.text[skip..].grapheme_indices(true) {
        let space = g.chars().all(char::is_whitespace);
        if !space && (gap || by == By::Letter) {
            out.push(skip + i);
        }
        gap = space;
    }
    out
}

/// [`Anim::repeat`] of an effect that has no end.
pub const FOREVER: u32 = u32::MAX;
/// [`Anim::paras`] of a part of a shape that is no paragraph (a series of a chart).
pub const NO_PART: (u16, u16) = (u16::MAX, u16::MAX);
/// Most paragraphs that one effect can be for.
const MAX_PARAS: u16 = 1000;

/// The bits of [`Anim::sub`] for the side of an effect, as PowerPoint adds them (3 = the top right corner).
pub mod side {
    pub const TOP: u16 = 1;
    pub const RIGHT: u16 = 2;
    pub const BOTTOM: u16 = 4;
    pub const LEFT: u16 = 8;
}

impl Anim {
    /// An animation of a whole shape, that plays once, with the effect's own side, amount and path.
    pub fn new(key: u32, class: EffectClass, effect: u16, trigger: Trigger, delay_ms: u32, duration_ms: u32) -> Self {
        Anim { key, class, effect, trigger, delay_ms, duration_ms, path: None, paras: None, sub: 0, amount: 0.0, repeat: 0, reverse: false, by: None, gap_ms: 0, on: None }
    }

    /// The side or the way of the split, the effect's own when the file names none.
    pub fn sub_or_default(&self) -> u16 {
        if self.sub == 0 { def(self.class, self.effect).sub } else { self.sub }
    }

    /// How much an emphasis effect does (see [`Anim::amount`]).
    pub fn amount_or_default(&self) -> f32 {
        if self.amount != 0.0 { self.amount } else { default_amount(self.class, self.effect) }
    }

    /// The paragraphs that the effect is for; none when it is for the whole shape.
    fn each_para(&self) -> impl Iterator<Item = u16> {
        let (a, b) = self.paras.filter(|p| *p != NO_PART).map_or((1, 0), |(a, b)| (a, b.min(a.saturating_add(MAX_PARAS))));
        a..=b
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
    d(2, 4, "fly-out", "to-bottom", 500),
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

fn default_amount(class: EffectClass, effect: u16) -> f32 {
    match (class, effect) {
        (EffectClass::Emphasis, emphasis::GROW_SHRINK) => 1.5,
        (EffectClass::Emphasis, emphasis::SPIN) => 360.0,
        (EffectClass::Emphasis, emphasis::TRANSPARENCY) => 0.5,
        _ => 0.0,
    }
}

/// The sub-type names of LibreOffice and the numbers that PowerPoint has for them.
const SUBS: [(&str, u16); 22] = [
    ("from-top", 1), ("from-right", 2), ("from-bottom", 4), ("from-left", 8), ("from-top-right", 3), ("from-bottom-right", 6),
    ("from-top-left", 9), ("from-bottom-left", 12), ("vertical-in", 21), ("horizontal-in", 26), ("vertical-out", 37), ("horizontal-out", 42),
    ("in", 16), ("out", 32),
    // The side that a shape leaves by.
    ("to-top", 1), ("to-right", 2), ("to-bottom", 4), ("to-left", 8), ("to-top-right", 3), ("to-bottom-right", 6), ("to-top-left", 9),
    ("to-bottom-left", 12),
];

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
        2 | 7 | 37 => pick(entrance::FLY_IN, exit::FLY_OUT),
        22 | 3 | 12 | 14 | 18 => pick(entrance::WIPE, exit::WIPE),
        53 | 23 | 51 | 55 | 50 => pick(entrance::ZOOM, exit::ZOOM),
        42 | 47 | 30 => pick(entrance::FLOAT_IN, exit::FLOAT_OUT),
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
            "zoom" | "fade-in-and-zoom" | "magnify" | "expand" | "compress" => entrance::ZOOM,
            "wipe" | "venetian-blinds" | "random-bars" | "diagonal-squares" | "peek-in" => entrance::WIPE,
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
            "fly-out" | "crawl-out" | "sink-down" => exit::FLY_OUT,
            "zoom" | "fade-out-and-zoom" | "contract" | "magnify" | "collapse" => exit::ZOOM,
            "wipe" | "venetian-blinds" | "random-bars" | "diagonal-squares" | "peek-out" => exit::WIPE,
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

/// One time of the effect, with its way back.
fn once_ms(a: &Anim) -> u32 {
    eff_ms(a).saturating_mul(1 + u32::from(a.reverse))
}

/// All the times of the effect. One with no end counts as one time, so that what comes after it does not wait for ever.
fn all_ms(a: &Anim) -> u32 {
    match a.repeat {
        0 | FOREVER => once_ms(a),
        n => (u64::from(once_ms(a)) * u64::from(n) / 1000).min(u64::from(u32::MAX / 4)) as u32,
    }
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

/// The effects of the main sequence, and after them those of each shape that starts some with a tap, in the order of the list.
fn sequences(anims: &[Anim]) -> Vec<(Option<u32>, Vec<Anim>)> {
    let mut out = vec![(None, Vec::new())];
    for a in anims {
        let i = out.iter().position(|(on, _)| *on == a.on).unwrap_or_else(|| {
            out.push((a.on, Vec::new()));
            out.len() - 1
        });
        // Nothing plays by itself in a sequence that waits for a tap.
        let trigger = if a.on.is_some() && out[i].1.is_empty() { Trigger::OnClick } else { a.trigger };
        out[i].1.push(Anim { trigger, ..*a });
    }
    out
}

/// The paragraphs that an effect goes through by word or by letter.
fn spread<'a>(a: &'a Anim, texts: &'a [Text]) -> impl Iterator<Item = (By, &'a Text)> {
    let mine = move |t: &&Text| t.key == a.key && a.paras.is_none_or(|(st, end)| (st..=end).contains(&t.para));
    a.by.into_iter().flat_map(move |by| texts.iter().filter(mine).map(move |t| (by, t)))
}

/// How long the last piece of the text waits for its turn.
fn tail_ms(a: &Anim, texts: &[Text]) -> u32 {
    let n: usize = spread(a, texts).map(|(by, t)| cuts(t, by).len()).sum();
    a.gap_ms.saturating_mul(n.saturating_sub(1).min(u32::MAX as usize) as u32).min(MAX_MS)
}

/// Lays the animations of one sequence out in time, the way PowerPoint and LibreOffice group them: a click starts a group, with-previous
/// joins the current sub-group, after-previous starts a new sub-group when everything before it in the group has ended.
fn schedule(anims: &[Anim], texts: &[Text]) -> Vec<Slot> {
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
            let start = sub_start.saturating_add(a.delay_ms);
            let end = start.saturating_add(if instant(a) { 0 } else { all_ms(a) });
            group_end = group_end.max(end.saturating_add(tail_ms(a, texts)));
            Slot { click, sub, sub_start, start, end }
        })
        .collect()
}

/// Wraps the effects into click groups and sub-groups (shared by both writers): `click_open(opens_by_itself)`,
/// `sub_open(start_ms)`, `close` and `effect(anim)` give each format's own elements.
fn nest(
    anims: &[Anim],
    texts: &[Text],
    mut click_open: impl FnMut(bool) -> String,
    mut sub_open: impl FnMut(u32) -> String,
    close: &str,
    mut effect: impl FnMut(&Anim) -> String,
) -> String {
    let slots = schedule(anims, texts);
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

/// A number with at most three decimals and no zeros at its end.
fn short(v: f32) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Where a shape comes from or goes to: -1 left or top, 1 right or bottom, 0 neither.
#[derive(Clone, Copy)]
struct Side {
    x: i8,
    y: i8,
}

impl Side {
    fn of(a: &Anim) -> Side {
        let sub = if a.sub & 15 == 0 { def(a.class, a.effect).sub } else { a.sub };
        let on = |b: u16| i8::from(sub & b != 0);
        Side { x: on(side::RIGHT) - on(side::LEFT), y: on(side::BOTTOM) - on(side::TOP) }
    }

    fn off_x(self) -> &'static str {
        ["0-#ppt_w/2", "#ppt_x", "1+#ppt_w/2"][(self.x + 1) as usize]
    }

    fn off_y(self) -> &'static str {
        ["0-#ppt_h/2", "#ppt_y", "1+#ppt_h/2"][(self.y + 1) as usize]
    }

    fn name(self) -> &'static str {
        match (self.x, self.y) {
            (1, _) => "right",
            (0, -1) => "up",
            (0, 1) => "down",
            _ => "left",
        }
    }

    /// The part of the shape that is seen when a share `e` of it is uncovered from this side.
    fn part(self, e: f32) -> (f32, f32, f32, f32) {
        match (self.x, self.y) {
            (1, _) => (1.0 - e, 0.0, 1.0, 1.0),
            (0, -1) => (0.0, 0.0, 1.0, e),
            (0, 1) => (0.0, 1.0 - e, 1.0, 1.0),
            _ => (0.0, 0.0, e, 1.0),
        }
    }
}

/// How a split opens: upright halves (else one above the other), and from the middle out (else from the edges in).
fn split_of(a: &Anim) -> (bool, bool) {
    let sub = a.sub_or_default();
    (sub & 5 == 5, sub & 32 != 0)
}

fn split_name(a: &Anim) -> &'static str {
    match split_of(a) {
        (true, true) => "outVertical",
        (true, false) => "inVertical",
        (false, true) => "outHorizontal",
        (false, false) => "inHorizontal",
    }
}

/// Builds `.pptx` timing behaviours with unique cTn ids.
struct PptxW {
    id: u32,
    /// The p:tgtEl of the effect that is written now.
    target: String,
}

impl PptxW {
    fn next(&mut self) -> u32 {
        self.id += 1;
        self.id
    }

    /// Takes the shape, or the paragraphs of its text, as the target of the behaviours that follow.
    fn aim(&mut self, a: &Anim) {
        self.target = match a.paras.filter(|p| *p != NO_PART) {
            None => format!("<p:tgtEl><p:spTgt spid=\"{}\"/></p:tgtEl>", a.key),
            Some((st, end)) => format!("<p:tgtEl><p:spTgt spid=\"{}\"><p:txEl><p:pRg st=\"{st}\" end=\"{end}\"/></p:txEl></p:spTgt></p:tgtEl>", a.key),
        };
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

    fn set(&mut self, attr: &str, val: &str, delay: u32, dur: u32, hold: bool) -> String {
        let id = self.next();
        let fill = if hold { " fill=\"hold\"" } else { "" };
        format!(
            "<p:set><p:cBhvr><p:cTn id=\"{id}\" dur=\"{dur}\"{fill}><p:stCondLst><p:cond delay=\"{delay}\"/></p:stCondLst></p:cTn>{}{}</p:cBhvr>\
             <p:to><p:strVal val=\"{val}\"/></p:to></p:set>",
            self.target,
            Self::names(attr)
        )
    }

    fn anim(&mut self, attr: &str, from: &str, to: &str, dur: u32) -> String {
        let c = self.ctn(dur, 0, " fill=\"hold\"");
        format!(
            "<p:anim calcmode=\"lin\" valueType=\"num\"><p:cBhvr additive=\"base\">{c}{}{}</p:cBhvr><p:tavLst>\
             <p:tav tm=\"0\"><p:val><p:strVal val=\"{from}\"/></p:val></p:tav><p:tav tm=\"100000\"><p:val><p:strVal val=\"{to}\"/></p:val></p:tav></p:tavLst></p:anim>",
            self.target,
            Self::names(attr)
        )
    }

    fn filter(&mut self, dir: &str, filter: &str, dur: u32, extra: &str) -> String {
        let c = self.ctn(dur, 0, "");
        format!("<p:animEffect transition=\"{dir}\" filter=\"{filter}\"{extra}><p:cBhvr>{c}{}</p:cBhvr></p:animEffect>", self.target)
    }

    fn scale(&mut self, by: u32, dur: u32, auto_rev: bool) -> String {
        let c = self.ctn(dur, 0, if auto_rev { " autoRev=\"1\" fill=\"hold\"" } else { " fill=\"hold\"" });
        format!("<p:animScale><p:cBhvr>{c}{}</p:cBhvr><p:by x=\"{by}\" y=\"{by}\"/></p:animScale>", self.target)
    }

    fn rot(&mut self, by_deg: f32, dur: u32, delay: u32) -> String {
        let c = self.ctn(dur, delay, " fill=\"hold\"");
        format!("<p:animRot by=\"{}\"><p:cBhvr>{c}{}{}</p:cBhvr></p:animRot>", (by_deg * 60_000.0).round() as i64, self.target, Self::names("r"))
    }

    /// The behaviours of one effect, as PowerPoint writes its presets (simplified where PowerPoint uses formulas).
    fn behaviours(&mut self, a: &Anim) -> String {
        let ms = eff_ms(a);
        let from = Side::of(a);
        let amount = a.amount_or_default();
        match a.class {
            EffectClass::Entrance => {
                let show = self.set("style.visibility", "visible", 0, 1, true);
                show + &match a.effect {
                    entrance::APPEAR => String::new(),
                    entrance::FLY_IN => self.anim("ppt_x", from.off_x(), "#ppt_x", ms) + &self.anim("ppt_y", from.off_y(), "#ppt_y", ms),
                    entrance::ZOOM => {
                        self.anim("ppt_w", "0", "#ppt_w", ms) + &self.anim("ppt_h", "0", "#ppt_h", ms) + &self.filter("in", "fade", ms, "")
                    }
                    entrance::WIPE => self.filter("in", &format!("wipe({})", from.name()), ms, ""),
                    entrance::FLOAT_IN => {
                        self.filter("in", "fade", ms, "") + &self.anim("ppt_x", "#ppt_x", "#ppt_x", ms) + &self.anim("ppt_y", "#ppt_y+.1", "#ppt_y", ms)
                    }
                    entrance::SPLIT => self.filter("in", &format!("barn({})", split_name(a)), ms, ""),
                    entrance::WHEEL => self.filter("in", "wheel(1)", ms, ""),
                    entrance::GROW_AND_TURN => {
                        self.anim("ppt_w", "0", "#ppt_w", ms)
                            + &self.anim("ppt_h", "0", "#ppt_h", ms)
                            + &self.anim("style.rotation", "90", "0", ms)
                            + &self.filter("in", "fade", ms, "")
                    }
                    entrance::BOUNCE => self.anim("ppt_y", "#ppt_y-0.25", "#ppt_y", ms) + &self.filter("in", "fade", ms / 4, ""),
                    _ => self.filter("in", "fade", ms, ""),
                }
            }
            EffectClass::Emphasis => match a.effect {
                emphasis::GROW_SHRINK => self.scale((amount * 100_000.0).round() as u32, ms, false),
                emphasis::SPIN => self.rot(amount, ms, 0),
                emphasis::TRANSPARENCY => {
                    let o = short(amount);
                    self.set("style.opacity", &o, 0, ms, true) + &self.filter("in", "image", ms, &format!(" prLst=\"opacity: {o}\""))
                }
                emphasis::COLOR_PULSE => {
                    let c = self.ctn(ms / 2, 0, " autoRev=\"1\" fill=\"hold\"");
                    format!(
                        "<p:animClr clrSpc=\"hsl\" dir=\"cw\"><p:cBhvr override=\"childStyle\">{c}{}{}</p:cBhvr><p:to><a:srgbClr val=\"FFC000\"/></p:to></p:animClr>",
                        self.target,
                        Self::names("fillcolor")
                    )
                }
                emphasis::TEETER => {
                    let q = |i: u32| ms * i / 4;
                    let mut s = String::new();
                    for (i, deg) in [4.0, -8.0, 8.0, -4.0].into_iter().enumerate() {
                        let i = i as u32;
                        s += &self.rot(deg, q(i + 1) - q(i), q(i));
                    }
                    s
                }
                emphasis::BOLD_FLASH => self.set("style.fontWeight", "bold", 0, ms, false),
                _ => self.scale(105000, ms / 2, true),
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
                    self.target,
                    (ex * 100000.0).round() as i64,
                    (ey * 100000.0).round() as i64
                )
            }
            EffectClass::Exit => {
                let moves = match a.effect {
                    exit::DISAPPEAR => String::new(),
                    exit::FLY_OUT => self.anim("ppt_x", "#ppt_x", from.off_x(), ms) + &self.anim("ppt_y", "#ppt_y", from.off_y(), ms),
                    exit::ZOOM => {
                        self.anim("ppt_w", "#ppt_w", "0", ms) + &self.anim("ppt_h", "#ppt_h", "0", ms) + &self.filter("out", "fade", ms, "")
                    }
                    exit::WIPE => self.filter("out", &format!("wipe({})", from.name()), ms, ""),
                    exit::FLOAT_OUT => {
                        self.filter("out", "fade", ms, "") + &self.anim("ppt_x", "#ppt_x", "#ppt_x", ms) + &self.anim("ppt_y", "#ppt_y", "#ppt_y-.1", ms)
                    }
                    exit::SPLIT => self.filter("out", &format!("barn({})", split_name(a)), ms, ""),
                    exit::SHRINK_AND_TURN => {
                        self.anim("ppt_w", "#ppt_w", "0", ms)
                            + &self.anim("ppt_h", "#ppt_h", "0", ms)
                            + &self.anim("style.rotation", "0", "90", ms)
                            + &self.filter("out", "fade", ms, "")
                    }
                    _ => self.filter("out", "fade", ms, ""),
                };
                let at = if a.effect == exit::DISAPPEAR { 0 } else { ms.saturating_sub(1) };
                moves + &self.set("style.visibility", "hidden", at, 1, true)
            }
        }
    }
}

/// The slide's whole `<p:timing>`: the main sequence (tmRoot > mainSeq > click groups > sub-groups > effects) and a
/// `<p:bldLst>` with a `p:bldP` for every animated shape. "" for none.
pub fn timing_pptx_xml(anims: &[Anim]) -> String {
    timing_pptx_xml_for(anims, &[], |_| true)
}

/// Like [`timing_pptx_xml`], with a `p:bldP` only for shapes where `build(key)` is true (PowerPoint gives them to shapes
/// with a text body, not to pictures). `texts`: for the time that text by word or by letter takes.
pub fn timing_pptx_xml_for(anims: &[Anim], texts: &[Text], build: impl Fn(u32) -> bool) -> String {
    if anims.is_empty() {
        return String::new();
    }
    let w = std::cell::RefCell::new(PptxW { id: 2, target: String::new() });
    let close = "</p:childTnLst></p:cTn></p:par>";
    let groups = |anims: &[Anim]| nest(
        anims,
        texts,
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
            w.aim(a);
            let (class, preset, _) = pptx_preset(a.class, a.effect);
            let sub = a.sub_or_default();
            let mut more = match a.repeat {
                0 => String::new(),
                FOREVER => " repeatCount=\"indefinite\"".into(),
                n => format!(" repeatCount=\"{n}\""),
            };
            if a.reverse {
                more += " autoRev=\"1\"";
            }
            let node = match a.trigger {
                Trigger::OnClick => "clickEffect",
                Trigger::WithPrevious => "withEffect",
                Trigger::AfterPrevious => "afterEffect",
            };
            let each = match (a.by, a.gap_ms.checked_mul(100_000).and_then(|g| g.checked_div(once_ms(a)))) {
                (None, _) => String::new(),
                (Some(by), pct) => {
                    let gap = match pct.filter(|_| !instant(a)) {
                        Some(pct) => format!("<p:tmPct val=\"{pct}\"/>"),
                        None => format!("<p:tmAbs val=\"{}\"/>", a.gap_ms),
                    };
                    format!("<p:iterate type=\"{}\">{gap}</p:iterate>", if by == By::Word { "wd" } else { "lt" })
                }
            };
            format!(
                "<p:par><p:cTn id=\"{id}\" presetID=\"{preset}\" presetClass=\"{class}\" presetSubtype=\"{sub}\"{more} fill=\"hold\" grpId=\"0\" nodeType=\"{node}\">\
                 <p:stCondLst><p:cond delay=\"{}\"/></p:stCondLst>{each}<p:childTnLst>{}{close}",
                a.delay_ms,
                w.behaviours(a)
            )
        },
    );
    let all = sequences(anims);
    let mut main = groups(&all[0].1);
    if !main.is_empty() {
        main = format!(
            "<p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{main}</p:childTnLst></p:cTn>\
             <p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>\
             <p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq>"
        );
    }
    for (on, anims) in &all[1..] {
        let id = w.borrow_mut().next();
        let tap = format!("<p:cond evt=\"onClick\" delay=\"0\"><p:tgtEl><p:spTgt spid=\"{}\"/></p:tgtEl></p:cond>", on.unwrap_or(0));
        main += &format!(
            "<p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"{id}\" restart=\"whenNotActive\" fill=\"hold\" evtFilter=\"cancelBubble\" nodeType=\"interactiveSeq\">\
             <p:stCondLst>{tap}</p:stCondLst><p:endSync evt=\"end\" delay=\"0\"><p:rtn val=\"all\"/></p:endSync><p:childTnLst>{}</p:childTnLst></p:cTn>\
             <p:nextCondLst>{tap}</p:nextCondLst></p:seq>",
            groups(anims).replace("<p:cond delay=\"indefinite\"/>", "<p:cond delay=\"0\"/>")
        );
    }
    let mut keys: Vec<u32> = Vec::new();
    for a in anims {
        if !keys.contains(&a.key) && build(a.key) {
            keys.push(a.key);
        }
    }
    let by_para = |k: &u32| anims.iter().any(|a| a.key == *k && a.paras.is_some());
    let bld: String = keys.iter().map(|k| format!("<p:bldP spid=\"{k}\" grpId=\"0\"{} animBg=\"1\"/>", if by_para(k) { " build=\"p\"" } else { "" })).collect();
    let bld = if bld.is_empty() { bld } else { format!("<p:bldLst>{bld}</p:bldLst>") };
    format!(
        "<p:timing xmlns:p=\"{NS_P}\" xmlns:a=\"{NS_A}\"><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst>\
         {main}</p:childTnLst></p:cTn></p:par></p:tnLst>{bld}</p:timing>"
    )
}

/// Longest effect or delay that is read: one day.
const MAX_MS: u32 = 86_400_000;

/// The side or the way to open of an effect: 0 when it has none, when it is the effect's own, and when the number means something else
/// (blinds, which this app shows as a wipe, are horizontal or vertical).
fn read_sub(class: EffectClass, effect: u16, sub: u16) -> u16 {
    let known = match (class, effect) {
        (EffectClass::Entrance, entrance::FLY_IN) | (EffectClass::Exit, exit::FLY_OUT) => matches!(sub, 1 | 2 | 3 | 4 | 6 | 8 | 9 | 12),
        (EffectClass::Entrance, entrance::WIPE) | (EffectClass::Exit, exit::WIPE) => matches!(sub, 1 | 2 | 4 | 8),
        (EffectClass::Entrance, entrance::SPLIT) | (EffectClass::Exit, exit::SPLIT) => matches!(sub, 21 | 26 | 37 | 42),
        _ => false,
    };
    if known && sub != def(class, effect).sub { sub } else { 0 }
}

/// Keeps an amount only when it is not the effect's own.
fn read_amount(class: EffectClass, effect: u16, v: Option<f32>) -> f32 {
    v.filter(|v| v.is_finite() && *v != 0.0 && (*v - default_amount(class, effect)).abs() > 0.0005).unwrap_or(0.0)
}

/// How much an emphasis effect does: the size of p:animScale, the turn of p:animRot, or the opacity.
fn amount_from_pptx(eff: &Node, class: EffectClass, effect: u16) -> f32 {
    let num = |n: Option<&Node>, a: &str, unit: f32| n.and_then(|n| n.attr(a)).and_then(|v| v.parse::<f32>().ok()).map(|v| v / unit);
    let v = match (class, effect) {
        (EffectClass::Emphasis, emphasis::GROW_SHRINK) => eff.all("p:animScale").first().and_then(|s| num(s.child("p:by").or_else(|| s.child("p:to")), "x", 100_000.0)),
        (EffectClass::Emphasis, emphasis::SPIN) => num(eff.all("p:animRot").first().copied(), "by", 60_000.0),
        (EffectClass::Emphasis, emphasis::TRANSPARENCY) => {
            let set = eff.all("p:set").into_iter().find(|s| s.all("p:attrName").iter().any(|n| n.text.trim() == "style.opacity"));
            num(set.and_then(|s| s.all("p:strVal").first().copied()), "val", 1.0).filter(|v| (0.0..=1.0).contains(v))
        }
        _ => None,
    };
    read_amount(class, effect, v)
}

/// What part of its shape an effect is for: paragraphs, a part of a chart, or all of it (None).
fn paras_from_pptx(eff: &Node) -> Option<(u16, u16)> {
    let t = eff.all("p:spTgt").into_iter().next()?;
    if t.child("p:graphicEl").is_some() || t.child("p:oleChartEl").is_some() || t.child("p:subSp").is_some() {
        return Some(NO_PART);
    }
    let r = t.child("p:txEl")?.child("p:pRg")?;
    let n = |a: &str| r.attr(a).and_then(|v| v.parse::<u16>().ok()).map(|v| v.min(u16::MAX - 1));
    let st = n("st")?;
    Some((st, n("end").unwrap_or(st).max(st)))
}

/// First numeric `delay` of a cTn's start conditions.
fn ctn_delay(ctn: &Node) -> u32 {
    ctn.child("p:stCondLst").and_then(|l| l.kids("p:cond").find_map(|c| c.attr("delay").and_then(|d| d.parse::<u32>().ok()))).unwrap_or(0).min(MAX_MS)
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
    let of = |ty: &str| timing.all("p:cTn").into_iter().filter(|c| c.attr("nodeType") == Some(ty)).collect::<Vec<_>>();
    // An effect on a click on a certain shape stands in a sequence of its own, that names the shape.
    let tap = |c: &Node| {
        let on = c.child("p:stCondLst")?.kids("p:cond").find(|c| c.attr("evt") == Some("onClick"))?;
        on.all("p:spTgt").first()?.attr("spid")?.parse::<u32>().ok()
    };
    let main = of("mainSeq").into_iter().take(1).map(|c| (c, None));
    let taps = of("interactiveSeq").into_iter().filter_map(|c| tap(c).map(|on| (c, Some(on))));
    let mut out = Vec::new();
    for (eff, on) in main.chain(taps).flat_map(|(c, on)| c.all("p:cTn").into_iter().map(move |eff| (eff, on))) {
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
        let paras = paras_from_pptx(eff);
        // The parts of a chart come in one after another: the first one brings the chart, and the others are only clicks.
        let paras = if paras == Some(NO_PART) && !out.iter().any(|a: &Anim| a.key == key) { None } else { paras };
        let sub = eff.attr("presetSubtype").and_then(|v| v.parse::<u16>().ok()).unwrap_or(0);
        let sub = read_sub(class, effect, sub);
        let repeat = match eff.attr("repeatCount") {
            Some("indefinite") => FOREVER,
            v => v.and_then(|v| v.parse::<u32>().ok()).filter(|n| *n != 1000).unwrap_or(0),
        };
        let reverse = matches!(eff.attr("autoRev"), Some("1" | "true"));
        let amount = amount_from_pptx(eff, class, effect);
        let each = eff.child("p:iterate");
        let by = match each.and_then(|i| i.attr("type")) {
            Some("wd") => Some(By::Word),
            Some("lt") => Some(By::Letter),
            _ => None,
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
            end = end.max((u64::from(ctn_delay(c)) + u64::from(dur) * rev * u64::from(rep) / 1000).min(u64::from(MAX_MS)) as u32);
        }
        let path = if class == EffectClass::Motion {
            eff.all("p:animMotion").first().and_then(|m| m.attr("path")).and_then(MotionPath::from_path)
        } else {
            None
        };
        let effect = path.and_then(|p| p.preset_id()).unwrap_or(effect);
        let a = read_duration(Anim { key, class, effect, trigger, delay_ms: ctn_delay(eff), duration_ms: 0, path, paras, sub, amount, repeat, reverse, by, gap_ms: 0, on }, end);
        // The time between two pieces: a share of the effect's length, or a time of its own.
        let gap = |tag: &str| by.and(each).and_then(|i| i.child(tag)).and_then(|t| t.attr("val")).and_then(|v| v.trim_end_matches('%').parse::<f64>().ok());
        let gap_ms = gap("p:tmPct").map(|v| v / 100_000.0 * f64::from(once_ms(&a))).or_else(|| gap("p:tmAbs")).unwrap_or(0.0);
        out.push(Anim { gap_ms: gap_ms.round().clamp(0.0, f64::from(MAX_MS)) as u32, ..a });
    }
    in_order(out)
}

/// The first effect of a sequence that a tap starts is on click, whatever the file calls it.
fn in_order(anims: Vec<Anim>) -> Vec<Anim> {
    sequences(&anims).into_iter().flat_map(|(_, a)| a).collect()
}

/// The page's `<anim:par presentation:node-type="timing-root">` with its main sequence, as LibreOffice writes it.
/// `shape_id(key)` gives the `xml:id`/`draw:id` the behaviours target. "" for none.
pub fn timing_odf_xml(anims: &[Anim], shape_id: impl Fn(u32) -> String) -> String {
    let whole: Vec<Anim> = anims.iter().map(|a| Anim { paras: None, ..*a }).collect();
    timing_odf_xml_for(&whole, &[], |key, _| shape_id(key))
}

/// One effect for each paragraph, as LibreOffice has them: those of one effect start together.
pub fn one_by_one(anims: &[Anim]) -> Vec<Anim> {
    let mut out = Vec::new();
    for a in anims {
        let first = out.len();
        for p in a.each_para() {
            let trigger = if out.len() == first { a.trigger } else { Trigger::WithPrevious };
            out.push(Anim { paras: Some((p, p)), trigger, ..*a });
        }
        if out.len() == first {
            out.push(*a);
        }
    }
    out
}

/// Like [`timing_odf_xml`]; `id(key, paragraph)` names a shape or one paragraph of its text.
pub fn timing_odf_xml_for(anims: &[Anim], texts: &[Text], id: impl Fn(u32, Option<u16>) -> String) -> String {
    if anims.is_empty() {
        return String::new();
    }
    let anims = &one_by_one(anims);
    let groups = |on: Option<u32>, anims: &[Anim]| nest(
        anims,
        texts,
        |auto| match on {
            Some(on) => format!("<anim:par smil:begin=\"{}.click+0s\" smil:fill=\"hold\">", esc(&id(on, None))),
            None => format!("<anim:par smil:begin=\"{}\">", if auto { "0s" } else { "next" }),
        },
        |start| format!("<anim:par smil:begin=\"{}\">", secs(start)),
        "</anim:par>",
        |a| odf_effect(a, &esc(&id(a.key, a.each_para().next()))),
    );
    let body: String = sequences(anims)
        .iter()
        .filter(|(_, a)| !a.is_empty())
        .map(|(on, a)| {
            let ty = if on.is_some() { "interactive-sequence\" smil:fill=\"hold\" smil:restart=\"whenNotActive\" smil:endsync=\"all" } else { "main-sequence" };
            format!("<anim:seq presentation:node-type=\"{ty}\">{}</anim:seq>", groups(*on, a))
        })
        .collect();
    format!(
        "<anim:par xmlns:anim=\"{NS_ANIM}\" xmlns:smil=\"{NS_SMIL}\" xmlns:presentation=\"{NS_PRES}\" xmlns:svg=\"{NS_SVG}\" presentation:node-type=\"timing-root\">\
         {body}</anim:par>"
    )
}

/// One effect's `<anim:par>` with its behaviours targeting `id` (already escaped).
fn odf_effect(a: &Anim, id: &str) -> String {
    let ms = eff_ms(a);
    let (preset, own_sub) = odf_preset(a.class, a.effect);
    let leaves = a.class == EffectClass::Exit && a.effect == exit::FLY_OUT;
    let sub = SUBS.iter().find(|(name, n)| *n == read_sub(a.class, a.effect, a.sub) && name.starts_with("to-") == leaves).map(|(name, _)| *name).or(own_sub);
    let from = Side::of(a);
    let amount = short(a.amount_or_default());
    let part = if a.each_para().next().is_some() { " anim:sub-item=\"text\"" } else { "" };
    let node = match a.trigger {
        Trigger::OnClick => "on-click",
        Trigger::WithPrevious => "with-previous",
        Trigger::AfterPrevious => "after-previous",
    };
    let tg = format!("smil:targetElement=\"{id}\"{part}");
    let off_x = ["0-width/2", "x", "1+width/2"][(from.x + 1) as usize];
    let off_y = ["0-height/2", "y", "1+height/2"][(from.y + 1) as usize];
    let (bar, bar_back) = match from.name() {
        "right" => ("leftToRight", true),
        "up" => ("topToBottom", false),
        "down" => ("topToBottom", true),
        _ => ("leftToRight", false),
    };
    let (upright, outwards) = split_of(a);
    let door = if upright { "vertical" } else { "horizontal" };
    let back = |on: bool| if on { " smil:direction=\"reverse\"" } else { "" };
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
                    entrance::FLY_IN => animate("x", &format!("{off_x};x")) + &animate("y", &format!("{off_y};y")),
                    entrance::ZOOM => animate("width", "0;width") + &animate("height", "0;height"),
                    entrance::WIPE => filt("barWipe", bar, back(bar_back)),
                    entrance::FLOAT_IN => filt("fade", "crossfade", "") + &animate("y", "y+0.1;y"),
                    entrance::SPLIT => filt("barnDoorWipe", door, back(!outwards)),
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
            emphasis::GROW_SHRINK => transform("scale", ms, &format!(" smil:to=\"{amount},{amount}\"")),
            emphasis::SPIN => transform("rotate", ms, &format!(" smil:by=\"{amount}\"")),
            emphasis::TRANSPARENCY => format!("<anim:set smil:dur=\"{}\" smil:fill=\"hold\" {tg} smil:attributeName=\"opacity\" smil:to=\"{amount}\"/>", secs(ms)),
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
                exit::FLY_OUT => animate("x", &format!("x;{off_x}")) + &animate("y", &format!("y;{off_y}")),
                exit::ZOOM => animate("width", "width;0") + &animate("height", "height;0"),
                exit::WIPE => filt("barWipe", bar, &format!("{}{OUT}", back(bar_back))),
                exit::FLOAT_OUT => filt("fade", "crossfade", OUT) + &animate("y", "y;y-0.1"),
                exit::SPLIT => filt("barnDoorWipe", door, &format!("{}{OUT}", back(!outwards))),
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
    let mut more = match a.repeat {
        0 => String::new(),
        FOREVER => " smil:repeatCount=\"indefinite\"".into(),
        n => format!(" smil:repeatCount=\"{}\"", short(n as f32 / 1000.0)),
    };
    if a.reverse {
        more += " smil:autoReverse=\"true\"";
    }
    let tag = if a.by.is_some() { "iterate" } else { "par" };
    if let Some(by) = a.by {
        let ty = if by == By::Word { "by-word" } else { "by-letter" };
        more += &format!(" smil:targetElement=\"{id}\" anim:sub-item=\"text\" anim:iterate-type=\"{ty}\" anim:iterate-interval=\"{}\"", secs(a.gap_ms));
    }
    format!(
        "<anim:{tag} smil:begin=\"{}\" smil:fill=\"hold\" presentation:node-type=\"{node}\" presentation:preset-class=\"{}\" presentation:preset-id=\"{preset}\"{sub}{more}>{b}</anim:{tag}>",
        secs(a.delay_ms),
        class_odf(a.class)
    )
}

/// How much an emphasis effect does: the scale or the turn of its anim:animateTransform, or the opacity.
fn amount_from_odf(eff: &Node, class: EffectClass, effect: u16) -> f32 {
    let first = |v: &str| v.split([',', ' ']).next().and_then(|v| v.trim().parse::<f32>().ok());
    let transform = |ty: &str| eff.all("anim:animateTransform").into_iter().find(|t| t.attr("svg:type") == Some(ty));
    let v = match (class, effect) {
        (EffectClass::Emphasis, emphasis::GROW_SHRINK) => transform("scale").and_then(|t| {
            t.attr("smil:to").and_then(first).or_else(|| t.attr("smil:by").and_then(first).map(|by| 1.0 + by))
        }),
        (EffectClass::Emphasis, emphasis::SPIN) => transform("rotate").and_then(|t| t.attr("smil:by")).and_then(first),
        (EffectClass::Emphasis, emphasis::TRANSPARENCY) => {
            eff.all("anim:set").into_iter().find(|s| s.attr("smil:attributeName") == Some("opacity")).and_then(|s| s.attr("smil:to")).and_then(first)
        }
        _ => None,
    };
    read_amount(class, effect, v)
}

/// Reads the main sequence from a `draw:page` (or any fragment holding it). `key_of(id)` maps a `smil:targetElement`
/// to a shape key; effects whose target it does not know, and other classes (media), are skipped.
pub fn timing_from_odf(page_xml: &[u8], key_of: impl Fn(&str) -> Option<u32>) -> Vec<Anim> {
    timing_from_odf_text(page_xml, |id| key_of(id).map(|k| (k, None)))
}

/// Like [`timing_from_odf`]; `find(id)` gives the shape, and the paragraph when the id is that of a paragraph of its text.
pub fn timing_from_odf_text(page_xml: &[u8], find: impl Fn(&str) -> Option<(u32, Option<u16>)>) -> Vec<Anim> {
    let Ok(root) = xml::parse(page_xml) else { return Vec::new() };
    let of = |ty: &str| find_all(&root, "anim:seq").into_iter().filter(|s| s.attr("presentation:node-type") == Some(ty)).collect::<Vec<_>>();
    let mut out = Vec::new();
    fn effects<'a>(n: &'a Node, out: &mut Vec<&'a Node>) {
        for c in &n.children {
            // Text that comes in by word or by letter has an anim:iterate in place of the anim:par.
            if matches!(c.name.as_str(), "anim:par" | "anim:iterate") {
                out.push(c);
            }
            effects(c, out);
        }
    }
    let mut all = Vec::new();
    if let Some(main) = of("main-sequence").first() {
        effects(main, &mut all);
    }
    let mut all: Vec<(&Node, Option<u32>)> = all.into_iter().map(|e| (e, None)).collect();
    // An effect on a click on a certain shape begins with "the id of the shape.click+0s".
    for seq in of("interactive-sequence") {
        for c in &seq.children {
            let on = c.attr("smil:begin").and_then(|b| b.split_once(".click")).and_then(|(id, _)| find(id));
            if let Some((on, _)) = on {
                let mut some = Vec::new();
                effects(c, &mut some);
                all.extend(some.into_iter().map(|e| (e, Some(on))));
            }
        }
    }
    for (eff, on) in all {
        let class = match eff.attr("presentation:preset-class") {
            Some("entrance") => EffectClass::Entrance,
            Some("emphasis") => EffectClass::Emphasis,
            Some("exit") => EffectClass::Exit,
            Some("motion-path") | Some("motion") => EffectClass::Motion,
            _ => continue,
        };
        let id = eff.children.iter().find_map(|c| first_attr(c, "smil:targetElement")).or_else(|| eff.attr("smil:targetElement"));
        let Some((key, para)) = id.and_then(&find) else { continue };
        let paras = para.map(|p| (p, p));
        let effect = effect_from_odf(class, eff.attr("presentation:preset-id").unwrap_or(""));
        let sub = eff.attr("presentation:preset-sub-type").and_then(|s| SUBS.iter().find(|(name, _)| *name == s)).map_or(0, |x| x.1);
        let sub = read_sub(class, effect, sub);
        let repeat = match eff.attr("smil:repeatCount") {
            Some("indefinite") => FOREVER,
            v => v.and_then(|v| v.parse::<f32>().ok()).filter(|n| *n > 0.0 && *n != 1.0).map_or(0, |n| (n * 1000.0).round().min(1e9) as u32),
        };
        let reverse = eff.attr("smil:autoReverse") == Some("true");
        let amount = amount_from_odf(eff, class, effect);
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
            end = end.max((u64::from(begin) + u64::from(dur) * rev).min(u64::from(MAX_MS)) as u32);
        }
        let delay_ms = eff.attr("smil:begin").and_then(parse_clock_ms).unwrap_or(0).min(MAX_MS);
        let path = if class == EffectClass::Motion {
            eff.all("anim:animateMotion").first().and_then(|m| m.attr("svg:path")).and_then(MotionPath::from_path)
        } else {
            None
        };
        let by = match eff.attr("anim:iterate-type") {
            Some("by-word") => Some(By::Word),
            Some("by-letter") => Some(By::Letter),
            _ => None,
        };
        let gap_ms = by.and_then(|_| eff.attr("anim:iterate-interval")).and_then(parse_clock_ms).unwrap_or(0).min(MAX_MS);
        out.push(read_duration(Anim { key, class, effect, trigger, delay_ms, duration_ms: 0, path, paras, sub, amount, repeat, reverse, by, gap_ms, on }, end));
    }
    in_order(out)
}

/// The look of a shape, or of one paragraph of its text, at one moment of the slide show. Offsets are fractions of the slide; scale
/// and rotation are about the middle of the shape (of the paragraph).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeState {
    pub key: u32,
    /// The paragraph that this is the look of (`SLine::at`), with all that the shape does already in it. None: the shape and the
    /// paragraphs that have no effect of their own.
    pub para: Option<u16>,
    pub visible: bool,
    pub opacity: f32,
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub rotation_deg: f32,
    /// The part that is seen, as (left, top, right, bottom) fractions of the box (Wipe, Split).
    pub clip: (f32, f32, f32, f32),
    /// The share of a full turn that is seen, clockwise from the top (Wheel); 1 = all.
    pub wedge: f32,
}

impl ShapeState {
    /// In its place, as the slide has it.
    pub fn still(key: u32, para: Option<u16>) -> Self {
        ShapeState { key, para, visible: true, opacity: 1.0, dx: 0.0, dy: 0.0, scale: 1.0, rotation_deg: 0.0, clip: (0.0, 0.0, 1.0, 1.0), wedge: 1.0 }
    }

    /// This look with what `b` does on top of it.
    fn and(self, b: &ShapeState) -> ShapeState {
        ShapeState {
            visible: self.visible && b.visible,
            opacity: self.opacity * b.opacity,
            dx: self.dx + b.dx,
            dy: self.dy + b.dy,
            scale: self.scale * b.scale,
            rotation_deg: self.rotation_deg + b.rotation_deg,
            clip: (self.clip.0.max(b.clip.0), self.clip.1.max(b.clip.1), self.clip.2.min(b.clip.2), self.clip.3.min(b.clip.3)),
            wedge: self.wedge.min(b.wedge),
            ..self
        }
    }
}

/// A tap on a shape that starts effects ([`Anim::on`]), in the order of the show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tap {
    pub on: u32,
    /// Which group of the shape's effects it started, from 1.
    pub click: u32,
    /// The clicks of the main sequence before it.
    pub after: u32,
    /// The time since then (`u32::MAX` = its effects are over). The caller keeps the time.
    pub t_ms: u32,
    /// The name of the tap in its list, so that the caller finds its time again.
    pub id: u32,
}

/// A part of a paragraph that looks the same, from `from` to `to` in UTF-16 units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    pub from: u32,
    pub to: u32,
    /// What the word or the letter does on top of what its paragraph does ([`Timeline::look`]).
    pub state: ShapeState,
}

/// The look of a paragraph whose text goes by word or by letter: its runs are all of its text.
#[derive(Debug, Clone, PartialEq)]
pub struct TextState {
    pub key: u32,
    pub para: u16,
    pub runs: Vec<Run>,
}

/// A paragraph that goes in pieces.
#[derive(Debug, Clone)]
struct Pieces {
    key: u32,
    para: u16,
    /// Where the pieces start, in UTF-16 units, and the length of the text at the end.
    cuts: Vec<u32>,
    /// For each effect that goes by piece: its place in the list, and the turn of each piece.
    turns: Vec<(usize, Vec<u32>)>,
}

/// The effects that a look is made of.
#[derive(Clone, Copy, PartialEq)]
enum Level {
    /// Those of the shape. Effects by piece are in it as if they were for the whole: the box comes with the first piece.
    Shape,
    /// Those of the shape that its paragraphs take part in as a whole.
    Around,
    /// Those of a paragraph as a whole.
    Para(u16),
    /// Those that a piece of a paragraph takes in its turn: the paragraph in the list of pieces, and the piece.
    Piece(usize, usize),
}

/// The animations of one slide laid out in time, for playback.
#[derive(Debug, Clone)]
pub struct Timeline {
    /// The main sequence, and after it those that a tap starts.
    items: Vec<(Anim, Slot)>,
    /// The shapes, and after them the paragraphs that have an effect of their own.
    parts: Vec<(u32, Option<u16>)>,
    pieces: Vec<Pieces>,
    clicks: u32,
}

impl Timeline {
    /// Lays out `anims` (in sequence order). `all_keys` are every shape on the slide, in drawing order; animated shapes
    /// missing from it are added at the end. Text by word or by letter plays as a whole; see [`Timeline::with_text`].
    pub fn new(anims: &[Anim], all_keys: &[u32]) -> Self {
        Self::with_text(anims, all_keys, &[])
    }

    /// Like [`Timeline::new`], with the text of the shapes ([`texts_of`]), for the effects that go by word or by letter.
    pub fn with_text(anims: &[Anim], all_keys: &[u32], texts: &[Text]) -> Self {
        let mut items: Vec<(Anim, Slot)> = Vec::new();
        for (_, mut seq) in sequences(anims) {
            for a in &mut seq {
                if spread(a, texts).next().is_none() {
                    (a.by, a.gap_ms) = (None, 0);
                }
            }
            let slots = schedule(&seq, texts);
            items.extend(seq.into_iter().zip(slots));
        }
        let mut pieces: Vec<Pieces> = Vec::new();
        for t in texts {
            let mine: Vec<(usize, By)> = items.iter().enumerate().filter_map(|(i, (a, _))| spread(a, texts).find(|(_, x)| (x.key, x.para) == (t.key, t.para)).map(|(by, _)| (i, by))).collect();
            if mine.is_empty() || pieces.iter().any(|p| (p.key, p.para) == (t.key, t.para)) {
                continue;
            }
            let finest = if mine.iter().any(|(_, by)| *by == By::Letter) { By::Letter } else { By::Word };
            let mut starts = cuts(t, finest);
            let turns = mine
                .iter()
                .map(|&(i, by)| {
                    // The pieces of the paragraphs before this one have their turn first.
                    let before: usize = spread(&items[i].0, texts).take_while(|(_, x)| (x.key, x.para) != (t.key, t.para)).map(|(by, x)| cuts(x, by).len()).sum();
                    let own = cuts(t, by);
                    (i, starts.iter().map(|s| (before + own.partition_point(|c| c <= s).saturating_sub(1)) as u32).collect())
                })
                .collect();
            // What stands before the first piece goes with it.
            if let Some(first) = starts.first_mut() {
                *first = 0;
            }
            starts.push(t.text.len());
            let cuts = starts.iter().map(|&b| t.text[..b].encode_utf16().count() as u32).collect();
            pieces.push(Pieces { key: t.key, para: t.para, cuts, turns });
        }
        let mut parts: Vec<(u32, Option<u16>)> = all_keys.iter().map(|k| (*k, None)).collect();
        let mut seen: std::collections::HashSet<(u32, Option<u16>)> = parts.iter().copied().collect();
        parts.extend(anims.iter().map(|a| (a.key, None)).filter(|p| seen.insert(*p)).collect::<Vec<_>>());
        for (a, _) in &items {
            parts.extend(a.each_para().map(|p| (a.key, Some(p))).filter(|p| seen.insert(*p)));
        }
        parts.extend(pieces.iter().map(|p| (p.key, Some(p.para))).filter(|p| seen.insert(*p)));
        let clicks = items.iter().filter(|(a, _)| a.on.is_none()).map(|(_, s)| s.click).max().unwrap_or(0);
        Timeline { items, parts, pieces, clicks }
    }

    /// Clicks before the next slide (one per on-click animation).
    pub fn clicks(&self) -> u32 {
        self.clicks
    }

    /// The effects of one click of a sequence.
    fn group(&self, on: Option<u32>, click: u32) -> impl Iterator<Item = usize> + '_ {
        self.items.iter().enumerate().filter(move |(_, (a, s))| a.on == on && s.click == click).map(|(i, _)| i)
    }

    fn group_ms(&self, on: Option<u32>, click: u32) -> u32 {
        self.group(on, click).map(|i| self.items[i].1.end.saturating_add(self.last_turn(i).saturating_mul(self.items[i].0.gap_ms))).max().unwrap_or(0)
    }

    /// The turn of the last piece of an effect; 0 when it plays as a whole.
    fn last_turn(&self, item: usize) -> u32 {
        let turns = self.pieces.iter().flat_map(|p| &p.turns).filter(|(i, _)| *i == item);
        turns.filter_map(|(_, t)| t.last()).max().copied().unwrap_or(0)
    }

    fn endless(&self, on: Option<u32>, click: u32) -> bool {
        self.group(on, click).any(|i| self.items[i].0.repeat == FOREVER && once_ms(&self.items[i].0) > 0)
    }

    /// True when some animations play by themselves when the slide opens (click 0).
    pub fn plays_on_open(&self) -> bool {
        self.group(None, 0).next().is_some()
    }

    /// How long the animations of `click` (0 = those that play when the slide opens) run, in ms. One with no end counts as one time;
    /// see [`Timeline::runs_on`].
    pub fn click_duration_ms(&self, click: u32) -> u32 {
        self.group_ms(None, click)
    }

    /// True when an effect of `click` or of a click before it has no end: the slide has to be drawn for as long as it is shown.
    pub fn runs_on(&self, click: u32) -> bool {
        self.items.iter().any(|(a, s)| a.on.is_none() && s.click <= click && a.repeat == FOREVER && once_ms(a) > 0)
    }

    /// The list of taps with one more, on shape `on` after `click` clicks: it starts the next group of its effects, and after the last
    /// one the first again. None: a tap on this shape starts nothing. The time of the new tap is 0.
    pub fn tap(&self, taps: &[Tap], on: u32, click: u32) -> Option<Vec<Tap>> {
        let groups = self.items.iter().filter(|(a, _)| a.on == Some(on)).map(|(_, s)| s.click).max()?;
        let id = taps.iter().map(|t| t.id).max().map_or(0, |i| i.wrapping_add(1));
        // A step back has taken the taps after it away.
        let mut out: Vec<Tap> = taps.iter().copied().filter(|t| t.after <= click).collect();
        let next = out.iter().rev().find(|t| t.on == on).map_or(1, |t| t.click % groups + 1);
        if next == 1 {
            out.retain(|t| t.on != on);
        }
        out.push(Tap { on, click: next, after: click, t_ms: 0, id });
        Some(out)
    }

    /// How long the effects of a tap run ([`Tap::click`]); one with no end counts as one time.
    pub fn tap_ms(&self, on: u32, click: u32) -> u32 {
        self.group_ms(Some(on), click)
    }

    /// True when an effect of a tap has no end.
    pub fn tap_runs_on(&self, on: u32, click: u32) -> bool {
        self.endless(Some(on), click)
    }

    /// The shape at a point of the slide that starts effects with a tap: the topmost one that is there at that moment. `boxes` are the
    /// shapes in drawing order with their turn in degrees; points and boxes are fractions of the slide, `aspect` is its width / height.
    #[allow(clippy::too_many_arguments)]
    pub fn tapped(&self, x: f32, y: f32, aspect: f32, boxes: &[(u32, Rect, f32)], click: u32, t_ms: u32, taps: &[Tap]) -> Option<u32> {
        let looks = self.look(click, t_ms, taps);
        boxes.iter().rev().find_map(|&(key, (l, t, w, h), turn)| {
            self.items.iter().find(|(a, _)| a.on == Some(key))?;
            let s = looks.iter().find(|s| s.key == key && s.para.is_none()).copied().unwrap_or(ShapeState::still(key, None));
            // The point as the shape sees it: moved, turned and sized back about its middle.
            let (dx, dy) = ((x - s.dx - l - w / 2.0) * aspect, y - s.dy - t - h / 2.0);
            let (sin, cos) = (turn + s.rotation_deg).to_radians().sin_cos();
            let (px, py) = ((dx * cos + dy * sin) / aspect / s.scale, (dy * cos - dx * sin) / s.scale);
            (s.visible && s.opacity > 0.0 && px.abs() <= w / 2.0 && py.abs() <= h / 2.0).then_some(key)
        })
    }

    /// Every shape's look after `click` clicks, `t_ms` after the last one (`u32::MAX` = all of that click finished), and after them
    /// the look of each paragraph with an effect of its own. What starts with an entrance is hidden until it starts.
    pub fn state_at(&self, click: u32, t_ms: u32) -> Vec<ShapeState> {
        self.look(click, t_ms, &[])
    }

    /// Like [`Timeline::state_at`], with the taps on shapes so far.
    pub fn look(&self, click: u32, t_ms: u32, taps: &[Tap]) -> Vec<ShapeState> {
        self.states(&self.played(click, t_ms, taps))
    }

    /// The look before any effect has started: while the slide itself still comes in.
    pub fn state_before(&self) -> Vec<ShapeState> {
        self.states(&[])
    }

    /// The paragraphs whose text goes by word or by letter, in runs of the same look, at the moment of [`Timeline::look`].
    pub fn text_at(&self, click: u32, t_ms: u32, taps: &[Tap]) -> Vec<TextState> {
        self.texts(&self.played(click, t_ms, taps))
    }

    /// Like [`Timeline::text_at`], before any effect has started.
    pub fn text_before(&self) -> Vec<TextState> {
        self.texts(&[])
    }

    /// The effects that have their turn up to a moment, in the order of the show, with the time since their click.
    fn played(&self, click: u32, t_ms: u32, taps: &[Tap]) -> Vec<(usize, u32)> {
        let mut out = Vec::new();
        for c in 0..=click.min(self.clicks) {
            let now = match c < click {
                false => t_ms,
                // An effect with no end goes on after the next click.
                true if t_ms != u32::MAX && self.endless(None, c) => self.group_ms(None, c).saturating_add(t_ms),
                true => u32::MAX,
            };
            out.extend(self.group(None, c).map(|i| (i, now)));
            for t in taps.iter().filter(|t| t.after == c) {
                out.extend(self.group(Some(t.on), t.click).map(|i| (i, t.t_ms)));
            }
        }
        out
    }

    fn states(&self, played: &[(usize, u32)]) -> Vec<ShapeState> {
        self.parts
            .iter()
            .map(|&(key, para)| match para {
                None => self.part_at(key, Level::Shape, played),
                Some(p) => self.part_at(key, Level::Para(p), played).and(&self.part_at(key, Level::Around, played)),
            })
            .collect()
    }

    fn texts(&self, played: &[(usize, u32)]) -> Vec<TextState> {
        let still = |s: &ShapeState| *s == ShapeState::still(s.key, s.para) || !s.visible;
        self.pieces
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut runs: Vec<Run> = Vec::new();
                for (n, w) in p.cuts.windows(2).enumerate() {
                    let state = self.part_at(p.key, Level::Piece(i, n), played);
                    match runs.last_mut() {
                        // Pieces that do nothing, or are not there, are one run: only a piece on its way needs a box of its own.
                        Some(r) if still(&state) && still(&r.state) && r.state.visible == state.visible => r.to = w[1],
                        _ => runs.push(Run { from: w[0], to: w[1], state }),
                    }
                }
                TextState { key: p.key, para: p.para, runs }
            })
            .collect()
    }

    fn part_at(&self, key: u32, level: Level, played: &[(usize, u32)]) -> ShapeState {
        // The effects that this look shares its start with, and those of them that it shows.
        let own = |a: &Anim, para: u16| match a.paras {
            None => a.by.is_some(),
            Some(p) => p != NO_PART && (p.0..=p.1).contains(&para),
        };
        let mine = |a: &Anim| {
            a.key == key
                && match level {
                    Level::Shape | Level::Around => a.paras.is_none(),
                    Level::Para(p) => own(a, p),
                    Level::Piece(i, _) => own(a, self.pieces[i].para),
                }
        };
        let shows = |a: &Anim| match level {
            Level::Shape => true,
            Level::Around | Level::Para(_) => a.by.is_none(),
            Level::Piece(..) => a.by.is_some(),
        };
        let para = match level {
            Level::Shape | Level::Around => None,
            Level::Para(p) => Some(p),
            Level::Piece(i, _) => Some(self.pieces[i].para),
        };
        // How the shape comes and goes, and what emphasis and paths did to it. They are kept apart: a shape that has moved
        // along a path also leaves from there.
        let mut flow = ShapeState::still(key, para);
        let mut base = flow;
        flow.visible = !self.items.iter().find(|(a, _)| mine(a)).is_some_and(|(a, _)| a.class == EffectClass::Entrance && shows(a));
        for &(i, now) in played {
            let (a, s) = &self.items[i];
            if !mine(a) || !shows(a) {
                continue;
            }
            // A piece of a text starts in its turn.
            let turn = match level {
                Level::Piece(p, n) => self.pieces[p].turns.iter().find(|(item, _)| *item == i).and_then(|(_, t)| t.get(n)).copied().unwrap_or(0),
                _ => 0,
            };
            let late = turn.saturating_mul(a.gap_ms);
            let endless = a.repeat == FOREVER && now != u32::MAX;
            let now = if now == u32::MAX { now } else if let Some(now) = now.checked_sub(late) { now } else { continue };
            if now < s.start {
                continue;
            }
            apply(&mut flow, &mut base, a, progress(a, s, now, endless));
        }
        flow.and(&base)
    }
}

/// The same animations with fades in place of movement, for a person who has turned animations off on the device: what comes in or
/// goes out fades, and what moves, grows or turns is at its end at once. The clicks stay the same.
pub fn calm(anims: &[Anim]) -> Vec<Anim> {
    anims
        .iter()
        .map(|a| Anim { by: None, gap_ms: 0, ..*a })
        .map(|a| match a.class {
            EffectClass::Entrance if a.effect != entrance::APPEAR => Anim { effect: entrance::FADE, sub: 0, repeat: 0, reverse: false, duration_ms: eff_ms(&a).min(500), ..a },
            EffectClass::Exit if a.effect != exit::DISAPPEAR => Anim { effect: exit::FADE, sub: 0, repeat: 0, reverse: false, duration_ms: eff_ms(&a).min(500), ..a },
            EffectClass::Emphasis | EffectClass::Motion => Anim { duration_ms: 1, repeat: 0, ..a },
            _ => a,
        })
        .collect()
}

/// How far an effect is (0..1) at `now`, with its times and its way back.
fn progress(a: &Anim, s: &Slot, now: u32, endless: bool) -> f32 {
    let one = eff_ms(a);
    if instant(a) || one == 0 || (now >= s.end && !endless) {
        // An effect that plays backwards too ends where it started; what has come in or gone out stays so.
        let back = a.reverse && matches!(a.class, EffectClass::Emphasis | EffectClass::Motion);
        // A part of a time at the end (2.5 times) stops on the way.
        let rest = if a.repeat == FOREVER { 0 } else { a.repeat % 1000 };
        return match (back, rest) {
            (false, 0) => 1.0,
            (true, 0) => 0.0,
            (_, rest) if matches!(a.class, EffectClass::Emphasis | EffectClass::Motion) => there_and_back(a, rest as f32 / 1000.0 * once_ms(a) as f32 / one as f32),
            _ => 1.0,
        };
    }
    there_and_back(a, ((now - s.start) % once_ms(a)) as f32 / one as f32)
}

/// `x` counts the ways: 0..1 is the way there, and 1..2 the way back.
fn there_and_back(a: &Anim, x: f32) -> f32 {
    if a.reverse && x > 1.0 { (2.0 - x).clamp(0.0, 1.0) } else { x.clamp(0.0, 1.0) }
}

/// Applies one animation at progress `p` (0..1). Entrances and exits set `flow`, the look of a shape that comes or goes. Emphasis
/// effects and paths change `base`, which stays (grow/shrink, transparency and a turn hold their end).
fn apply(flow: &mut ShapeState, base: &mut ShapeState, a: &Anim, p: f32) {
    use std::f32::consts::PI;
    let e = ease(p);
    let bump = (PI * p).sin();
    let still = ShapeState::still(flow.key, flow.para);
    let from = Side::of(a);
    // The band of a split. A look has one rectangle, so an entrance from the edges in also shows as a band that grows.
    let band = |shown: f32| {
        let h = shown / 2.0;
        if split_of(a).0 { (0.5 - h, 0.0, 0.5 + h, 1.0) } else { (0.0, 0.5 - h, 1.0, 0.5 + h) }
    };
    match a.class {
        EffectClass::Entrance => {
            *flow = match a.effect {
                entrance::APPEAR => still,
                entrance::FLY_IN => ShapeState { dx: f32::from(from.x) * (1.0 - e), dy: f32::from(from.y) * (1.0 - e), ..still },
                entrance::ZOOM => ShapeState { opacity: e, scale: e, ..still },
                entrance::WIPE => ShapeState { clip: from.part(e), ..still },
                entrance::FLOAT_IN => ShapeState { opacity: e, dy: 0.1 * (1.0 - e), ..still },
                entrance::SPLIT => ShapeState { clip: band(e), ..still },
                entrance::WHEEL => ShapeState { wedge: e, ..still },
                entrance::GROW_AND_TURN => ShapeState { opacity: e, scale: e, rotation_deg: 90.0 * (1.0 - e), ..still },
                entrance::BOUNCE => {
                    let dy = if p >= 1.0 { 0.0 } else { -0.25 * (1.0 - p) * (p * 2.5 * PI).cos().abs() };
                    ShapeState { opacity: (p * 4.0).min(1.0), dy, ..still }
                }
                _ => ShapeState { opacity: e, ..still },
            }
        }
        EffectClass::Exit => {
            *flow = match a.effect {
                _ if p >= 1.0 => ShapeState { visible: false, ..still },
                exit::DISAPPEAR => ShapeState { visible: false, ..still },
                exit::FLY_OUT => ShapeState { dx: f32::from(from.x) * e, dy: f32::from(from.y) * e, ..still },
                exit::ZOOM => ShapeState { opacity: 1.0 - e, scale: 1.0 - e, ..still },
                exit::WIPE => ShapeState { clip: Side { x: -from.x, y: -from.y }.part(1.0 - e), ..still },
                exit::FLOAT_OUT => ShapeState { opacity: 1.0 - e, dy: -0.1 * e, ..still },
                exit::SPLIT => ShapeState { clip: band(1.0 - e), ..still },
                exit::SHRINK_AND_TURN => ShapeState { opacity: 1.0 - e, scale: 1.0 - e, rotation_deg: 90.0 * e, ..still },
                _ => ShapeState { opacity: 1.0 - e, ..still },
            }
        }
        EffectClass::Motion => (base.dx, base.dy) = a.motion_path().sample(e),
        EffectClass::Emphasis => {
            let amount = a.amount_or_default();
            match a.effect {
                emphasis::GROW_SHRINK => base.scale *= 1.0 + (amount - 1.0) * e,
                // A full turn ends where it started.
                emphasis::SPIN => base.rotation_deg += if p >= 1.0 { amount % 360.0 } else { amount * e },
                emphasis::TRANSPARENCY => base.opacity *= 1.0 + (amount - 1.0) * e,
                emphasis::COLOR_PULSE => base.opacity *= 1.0 - 0.4 * bump,
                emphasis::TEETER => base.rotation_deg += 4.0 * (4.0 * PI * p).sin() * (1.0 - p),
                emphasis::BOLD_FLASH => base.scale *= 1.0 + 0.03 * bump,
                _ => base.scale *= 1.0 + 0.05 * bump,
            }
        }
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
        Anim::new(key, class, effect, trigger, delay_ms, duration_ms)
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
        assert_eq!(odf_preset(EffectClass::Exit, exit::FLY_OUT), ("ooo-exit-fly-out".to_string(), Some("to-bottom")));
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
        let only = timing_pptx_xml_for(&mix(), &[], |k| k == 5);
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
