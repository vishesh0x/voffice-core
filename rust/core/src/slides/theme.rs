//! Themes and colour schemes: the built-in themes, DrawingML `a:clrScheme` / `a:fontScheme` read and write,
//! scheme colour names, DrawingML colour transforms (lumMod, lumOff, tint, shade, alpha), the colour picker
//! swatches and the LibreOffice `loext:theme` element.

use crate::xml::{esc, parse, Node};

/// The 12 colours of a theme. Colours are ARGB.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorScheme {
    /// Scheme name (written as the `name` of `a:clrScheme`).
    pub name: String,
    /// Dark 1, usually the text colour.
    pub dk1: u32,
    /// Light 1, usually the background colour.
    pub lt1: u32,
    /// Dark 2.
    pub dk2: u32,
    /// Light 2.
    pub lt2: u32,
    /// Accent 1 to accent 6.
    pub accent: [u32; 6],
    /// Hyperlink colour.
    pub hlink: u32,
    /// Followed hyperlink colour.
    pub fol_hlink: u32,
}

/// DrawingML element names of the 12 scheme slots, in schema order.
pub const SLOT_NAMES: [&str; 12] =
    ["dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"];

/// ODF (`loext:color`) names of the 12 scheme slots, in the same order as [`SLOT_NAMES`].
pub const ODF_SLOT_NAMES: [&str; 12] = [
    "dark1", "light1", "dark2", "light2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hyperlink",
    "followed-hyperlink",
];

impl ColorScheme {
    /// The 12 colours in [`SLOT_NAMES`] order.
    pub fn slots(&self) -> [u32; 12] {
        let a = self.accent;
        [self.dk1, self.lt1, self.dk2, self.lt2, a[0], a[1], a[2], a[3], a[4], a[5], self.hlink, self.fol_hlink]
    }

    /// Builds a scheme from 12 colours in [`SLOT_NAMES`] order.
    pub fn from_slots(name: &str, c: [u32; 12]) -> ColorScheme {
        ColorScheme {
            name: name.to_string(),
            dk1: c[0],
            lt1: c[1],
            dk2: c[2],
            lt2: c[3],
            accent: [c[4], c[5], c[6], c[7], c[8], c[9]],
            hlink: c[10],
            fol_hlink: c[11],
        }
    }
}

/// A theme: colour scheme plus heading (major) and body (minor) fonts.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// Stable id of the theme ("Office", "Paper", ...).
    pub name: String,
    /// The colour scheme.
    pub colors: ColorScheme,
    /// Heading font.
    pub major_font: String,
    /// Body font.
    pub minor_font: String,
}

fn theme(name: &str, major: &str, minor: &str, rgb: [u32; 12]) -> Theme {
    Theme {
        name: name.to_string(),
        colors: ColorScheme::from_slots(name, rgb.map(|c| 0xFF00_0000 | c)),
        major_font: major.to_string(),
        minor_font: minor.to_string(),
    }
}

/// The built-in themes. Names are stable ids; fonts are ones Android, macOS and LibreOffice have or map well.
/// Colours are in [`SLOT_NAMES`] order: dk1, lt1, dk2, lt2, accent1..6, hlink, folHlink.
pub fn builtin() -> Vec<Theme> {
    vec![
        theme("Office", "Calibri Light", "Calibri", [
            0x000000, 0xFFFFFF, 0x44546A, 0xE7E6E6, 0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000, 0x5B9BD5, 0x70AD47, 0x0563C1, 0x954F72,
        ]),
        theme("Paper", "Georgia", "Arial", [
            0x1A1917, 0xF7F5F0, 0x3B3833, 0xEAE5DA, 0xC4421A, 0x2F5D7C, 0x7A8B3A, 0xD9A13B, 0x6B4E71, 0x8C8A84, 0xC4421A, 0x6B4E71,
        ]),
        theme("Midnight", "Verdana", "Verdana", [
            0x0B1020, 0xF5F7FF, 0x1C2541, 0xD9E1F2, 0x5B8DEF, 0x9D6BF2, 0x3FC1C9, 0xF2B84B, 0xEF6F6C, 0x7BD389, 0x7FA7FF, 0xB79CF7,
        ]),
        theme("Mint", "Arial", "Arial", [
            0x17302A, 0xFFFFFF, 0x2D5249, 0xE6F4EF, 0x2BAE8E, 0x1F7A8C, 0x8BC34A, 0xF4A259, 0x5C6BC0, 0xE76F51, 0x1F7A8C, 0x5C6BC0,
        ]),
        theme("Slate", "Cambria", "Calibri", [
            0x1E2328, 0xFFFFFF, 0x3C4650, 0xE4E8EC, 0x5A7184, 0x2F6690, 0x9CAFB7, 0xD1913C, 0x7D5BA6, 0x4E937A, 0x2F6690, 0x7D5BA6,
        ]),
        theme("Sunset", "Georgia", "Verdana", [
            0x2B1B17, 0xFFFBF5, 0x5C2E2E, 0xFCE8D5, 0xF26B38, 0xF2A541, 0xE84A5F, 0x9B5DE5, 0x2A9D8F, 0xC06C84, 0xE84A5F, 0x9B5DE5,
        ]),
        theme("Ocean", "Verdana", "Arial", [
            0x0A2540, 0xFFFFFF, 0x14456B, 0xDCEEF8, 0x0077B6, 0x00B4D8, 0x48CAE4, 0x023E8A, 0xF4A261, 0x2A9D8F, 0x0077B6, 0x023E8A,
        ]),
        theme("Forest", "Georgia", "Georgia", [
            0x1B2A1F, 0xFAFAF5, 0x2F4A36, 0xE3EBDD, 0x2E7D32, 0x7CB342, 0xA1887F, 0xF9A825, 0x5D4037, 0x00897B, 0x2E7D32, 0x5D4037,
        ]),
        theme("Mono", "Courier New", "Courier New", [
            0x000000, 0xFFFFFF, 0x333333, 0xEEEEEE, 0x262626, 0x595959, 0x7F7F7F, 0xA6A6A6, 0xC9C9C9, 0xD0021B, 0x262626, 0x7F7F7F,
        ]),
        theme("Highlighter", "Arial", "Verdana", [
            0x111111, 0xFFFFFF, 0x2B2B2B, 0xFFF9DB, 0xFFE14D, 0xFF6FB5, 0x5CE1E6, 0x7BE495, 0xFF9F43, 0xA78BFA, 0x1D4ED8, 0x7C3AED,
        ]),
    ]
}

/// "RRGGBB" for an ARGB colour (alpha dropped).
pub fn hex6(c: u32) -> String {
    format!("{:06X}", c & 0xFF_FFFF)
}

/// Parses "RRGGBB" or "#RRGGBB" into an opaque ARGB colour.
pub fn parse_hex(s: &str) -> Option<u32> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    u32::from_str_radix(s, 16).ok().map(|v| 0xFF00_0000 | v)
}

/// The `a:clrScheme` element of a scheme.
pub fn clr_scheme_xml(s: &ColorScheme) -> String {
    let mut o = format!(r#"<a:clrScheme name="{}">"#, esc(&s.name));
    for (n, c) in SLOT_NAMES.iter().zip(s.slots()) {
        o.push_str(&format!(r#"<a:{n}><a:srgbClr val="{}"/></a:{n}>"#, hex6(c)));
    }
    o.push_str("</a:clrScheme>");
    o
}

/// The `a:fontScheme` element of a theme (major and minor Latin fonts, empty East Asian and complex script fonts).
pub fn font_scheme_xml(t: &Theme) -> String {
    let font = |tag: &str, f: &str| {
        format!(r#"<a:{tag}><a:latin typeface="{}"/><a:ea typeface=""/><a:cs typeface=""/></a:{tag}>"#, esc(f))
    };
    format!(
        r#"<a:fontScheme name="{}">{}{}</a:fontScheme>"#,
        esc(&t.name),
        font("majorFont", &t.major_font),
        font("minorFont", &t.minor_font)
    )
}

/// Byte range of the first `<a:{name} ...>...</a:{name}>` (or self-closing) element in `s`.
fn element_range(s: &str, name: &str) -> Option<(usize, usize)> {
    let open = format!("<a:{name}");
    let mut from = 0;
    while let Some(i) = s[from..].find(&open).map(|i| i + from) {
        let after = s.as_bytes().get(i + open.len()).copied();
        if matches!(after, Some(b' ' | b'>' | b'/' | b'\t' | b'\n' | b'\r')) {
            let gt = s[i..].find('>')? + i;
            if s.as_bytes()[gt - 1] == b'/' {
                return Some((i, gt + 1));
            }
            let close = format!("</a:{name}>");
            let end = s[gt..].find(&close)? + gt + close.len();
            return Some((i, end));
        }
        from = i + open.len();
    }
    None
}

/// Replaces the `a:clrScheme` and `a:fontScheme` of an existing theme part (theme1.xml) and keeps everything else.
/// Missing elements are inserted at the start of `a:themeElements`.
pub fn apply_to_theme_xml(theme_xml: &str, t: &Theme) -> String {
    let mut s = theme_xml.to_string();
    let clr = clr_scheme_xml(&t.colors);
    let clr_end = match element_range(&s, "clrScheme") {
        Some((a, b)) => {
            s.replace_range(a..b, &clr);
            a + clr.len()
        }
        None => match s.find("<a:themeElements").and_then(|i| s[i..].find('>').map(|g| i + g + 1)) {
            Some(at) => {
                s.insert_str(at, &clr);
                at + clr.len()
            }
            None => return s,
        },
    };
    let font = font_scheme_xml(t);
    match element_range(&s, "fontScheme") {
        Some((a, b)) => s.replace_range(a..b, &font),
        None => s.insert_str(clr_end, &font),
    }
    s
}

fn local(n: &Node) -> &str {
    n.name.rsplit(':').next().unwrap_or("")
}

fn kid<'a>(n: &'a Node, name: &str) -> Option<&'a Node> {
    n.children.iter().find(|c| local(c) == name)
}

/// The base colour of a slot element of `a:clrScheme` (srgbClr, or sysClr with lastClr).
fn slot_color(n: &Node) -> Option<u32> {
    let c = n.children.iter().find(|c| local(c).ends_with("Clr"))?;
    match local(c) {
        "srgbClr" => parse_hex(c.attr("val")?),
        "sysClr" => c.attr("lastClr").and_then(parse_hex).or(match c.attr("val") {
            Some("window") => Some(0xFFFF_FFFF),
            _ => Some(0xFF00_0000),
        }),
        _ => None,
    }
}

/// Reads the colour scheme and fonts of a theme part (theme1.xml, or any XML holding an `a:clrScheme`).
/// The theme name is the font scheme's name, else the theme's, else the colour scheme's.
pub fn scheme_from_theme_xml(xml: &[u8]) -> Option<Theme> {
    let root = parse(xml).ok()?;
    let cs = if local(&root) == "clrScheme" { &root } else { *root.all_local("clrScheme").first()? };
    let mut c = [0u32; 12];
    for (i, n) in SLOT_NAMES.iter().enumerate() {
        c[i] = slot_color(kid(cs, n)?)?;
    }
    let fs = root.all_local("fontScheme").into_iter().next();
    let face = |which: &str| {
        fs.and_then(|f| kid(f, which)).and_then(|m| kid(m, "latin")).and_then(|l| l.attr("typeface")).unwrap_or("").to_string()
    };
    let cs_name = cs.attr("name").unwrap_or("").to_string();
    let name = fs
        .and_then(|f| f.attr("name"))
        .or(if local(&root) == "theme" { root.attr("name") } else { None })
        .map(str::to_string)
        .unwrap_or_else(|| cs_name.clone());
    Some(Theme { name, colors: ColorScheme::from_slots(&cs_name, c), major_font: face("majorFont"), minor_font: face("minorFont") })
}

/// Looks up a scheme colour name (`a:schemeClr val`): dk1, lt1, dk2, lt2, tx1 (= dk1), bg1 (= lt1), tx2, bg2,
/// accent1..6, hlink, folHlink. `phClr` and unknown names give `None`.
pub fn resolve(scheme: &ColorScheme, name: &str) -> Option<u32> {
    Some(match name {
        "dk1" | "tx1" => scheme.dk1,
        "lt1" | "bg1" => scheme.lt1,
        "dk2" | "tx2" => scheme.dk2,
        "lt2" | "bg2" => scheme.lt2,
        "hlink" => scheme.hlink,
        "folHlink" => scheme.fol_hlink,
        _ => {
            let i: usize = name.strip_prefix("accent")?.parse().ok()?;
            *scheme.accent.get(i.checked_sub(1)?)?
        }
    })
}

/// ARGB to (h 0..360, s 0..1, l 0..1).
pub fn to_hsl(c: u32) -> (f64, f64, f64) {
    let [r, g, b] = [(c >> 16) & 255, (c >> 8) & 255, c & 255].map(|v| v as f64 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

/// (h, s, l) to an ARGB colour with the given alpha byte.
pub fn from_hsl(h: f64, s: f64, l: f64, alpha: u32) -> u32 {
    let l = l.clamp(0.0, 1.0);
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let ch = |t: f64| {
        let t = t.rem_euclid(1.0);
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v * 255.0).round().clamp(0.0, 255.0) as u32
    };
    let h = h / 360.0;
    (alpha << 24) | (ch(h + 1.0 / 3.0) << 16) | (ch(h) << 8) | ch(h - 1.0 / 3.0)
}

fn to_linear(v: u32) -> f64 {
    let v = v as f64 / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(v: f64) -> u32 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round().clamp(0.0, 255.0) as u32
}

fn map_linear(c: u32, f: impl Fn(f64) -> f64) -> u32 {
    let ch = |shift: u32| from_linear(f(to_linear((c >> shift) & 255))) << shift;
    (c & 0xFF00_0000) | ch(16) | ch(8) | ch(0)
}

/// Applies DrawingML colour transforms; every value is in 1000ths of a percent (100000 = 100%).
/// Order: lumMod and lumOff (in HSL), then tint (towards white) and shade (towards black) in linear RGB, then alpha
/// (replaces the alpha byte). Call once per transform to follow a different document order.
pub fn adjust(color: u32, lum_mod: Option<i32>, lum_off: Option<i32>, tint: Option<i32>, shade: Option<i32>, alpha: Option<i32>) -> u32 {
    let mut c = color;
    if lum_mod.is_some() || lum_off.is_some() {
        let (h, s, l) = to_hsl(c);
        let l = l * lum_mod.unwrap_or(100_000) as f64 / 100_000.0 + lum_off.unwrap_or(0) as f64 / 100_000.0;
        c = from_hsl(h, s, l, c >> 24);
    }
    if let Some(t) = tint {
        let t = (t as f64 / 100_000.0).clamp(0.0, 1.0);
        c = map_linear(c, |v| 1.0 - (1.0 - v) * t);
    }
    if let Some(sh) = shade {
        let sh = (sh as f64 / 100_000.0).clamp(0.0, 1.0);
        c = map_linear(c, |v| v * sh);
    }
    if let Some(a) = alpha {
        let a = ((a as f64 / 100_000.0).clamp(0.0, 1.0) * 255.0).round() as u32;
        c = (c & 0xFF_FFFF) | (a << 24);
    }
    c
}

/// The colour names of CSS and of DrawingML (`a:prstClr`), sorted by name.
const NAMES: [(&str, u32); 140] = [
    ("aliceblue", 0xF0F8FF), ("antiquewhite", 0xFAEBD7), ("aqua", 0x00FFFF), ("aquamarine", 0x7FFFD4),
    ("azure", 0xF0FFFF), ("beige", 0xF5F5DC), ("bisque", 0xFFE4C4), ("black", 0x000000), ("blanchedalmond", 0xFFEBCD),
    ("blue", 0x0000FF), ("blueviolet", 0x8A2BE2), ("brown", 0xA52A2A), ("burlywood", 0xDEB887),
    ("cadetblue", 0x5F9EA0), ("chartreuse", 0x7FFF00), ("chocolate", 0xD2691E), ("coral", 0xFF7F50),
    ("cornflowerblue", 0x6495ED), ("cornsilk", 0xFFF8DC), ("crimson", 0xDC143C), ("cyan", 0x00FFFF),
    ("darkblue", 0x00008B), ("darkcyan", 0x008B8B), ("darkgoldenrod", 0xB8860B), ("darkgray", 0xA9A9A9),
    ("darkgreen", 0x006400), ("darkkhaki", 0xBDB76B), ("darkmagenta", 0x8B008B), ("darkolivegreen", 0x556B2F),
    ("darkorange", 0xFF8C00), ("darkorchid", 0x9932CC), ("darkred", 0x8B0000), ("darksalmon", 0xE9967A),
    ("darkseagreen", 0x8FBC8F), ("darkslateblue", 0x483D8B), ("darkslategray", 0x2F4F4F), ("darkturquoise", 0x00CED1),
    ("darkviolet", 0x9400D3), ("deeppink", 0xFF1493), ("deepskyblue", 0x00BFFF), ("dimgray", 0x696969),
    ("dodgerblue", 0x1E90FF), ("firebrick", 0xB22222), ("floralwhite", 0xFFFAF0), ("forestgreen", 0x228B22),
    ("fuchsia", 0xFF00FF), ("gainsboro", 0xDCDCDC), ("ghostwhite", 0xF8F8FF), ("gold", 0xFFD700),
    ("goldenrod", 0xDAA520), ("gray", 0x808080), ("green", 0x008000), ("greenyellow", 0xADFF2F),
    ("honeydew", 0xF0FFF0), ("hotpink", 0xFF69B4), ("indianred", 0xCD5C5C), ("indigo", 0x4B0082), ("ivory", 0xFFFFF0),
    ("khaki", 0xF0E68C), ("lavender", 0xE6E6FA), ("lavenderblush", 0xFFF0F5), ("lawngreen", 0x7CFC00),
    ("lemonchiffon", 0xFFFACD), ("lightblue", 0xADD8E6), ("lightcoral", 0xF08080), ("lightcyan", 0xE0FFFF),
    ("lightgoldenrodyellow", 0xFAFAD2), ("lightgray", 0xD3D3D3), ("lightgreen", 0x90EE90), ("lightpink", 0xFFB6C1),
    ("lightsalmon", 0xFFA07A), ("lightseagreen", 0x20B2AA), ("lightskyblue", 0x87CEFA), ("lightslategray", 0x778899),
    ("lightsteelblue", 0xB0C4DE), ("lightyellow", 0xFFFFE0), ("lime", 0x00FF00), ("limegreen", 0x32CD32),
    ("linen", 0xFAF0E6), ("magenta", 0xFF00FF), ("maroon", 0x800000), ("mediumaquamarine", 0x66CDAA),
    ("mediumblue", 0x0000CD), ("mediumorchid", 0xBA55D3), ("mediumpurple", 0x9370DB), ("mediumseagreen", 0x3CB371),
    ("mediumslateblue", 0x7B68EE), ("mediumspringgreen", 0x00FA9A), ("mediumturquoise", 0x48D1CC),
    ("mediumvioletred", 0xC71585), ("midnightblue", 0x191970), ("mintcream", 0xF5FFFA), ("mistyrose", 0xFFE4E1),
    ("moccasin", 0xFFE4B5), ("navajowhite", 0xFFDEAD), ("navy", 0x000080), ("oldlace", 0xFDF5E6), ("olive", 0x808000),
    ("olivedrab", 0x6B8E23), ("orange", 0xFFA500), ("orangered", 0xFF4500), ("orchid", 0xDA70D6),
    ("palegoldenrod", 0xEEE8AA), ("palegreen", 0x98FB98), ("paleturquoise", 0xAFEEEE), ("palevioletred", 0xDB7093),
    ("papayawhip", 0xFFEFD5), ("peachpuff", 0xFFDAB9), ("peru", 0xCD853F), ("pink", 0xFFC0CB), ("plum", 0xDDA0DD),
    ("powderblue", 0xB0E0E6), ("purple", 0x800080), ("red", 0xFF0000), ("rosybrown", 0xBC8F8F),
    ("royalblue", 0x4169E1), ("saddlebrown", 0x8B4513), ("salmon", 0xFA8072), ("sandybrown", 0xF4A460),
    ("seagreen", 0x2E8B57), ("seashell", 0xFFF5EE), ("sienna", 0xA0522D), ("silver", 0xC0C0C0), ("skyblue", 0x87CEEB),
    ("slateblue", 0x6A5ACD), ("slategray", 0x708090), ("snow", 0xFFFAFA), ("springgreen", 0x00FF7F),
    ("steelblue", 0x4682B4), ("tan", 0xD2B48C), ("teal", 0x008080), ("thistle", 0xD8BFD8), ("tomato", 0xFF6347),
    ("turquoise", 0x40E0D0), ("violet", 0xEE82EE), ("wheat", 0xF5DEB3), ("white", 0xFFFFFF), ("whitesmoke", 0xF5F5F5),
    ("yellow", 0xFFFF00), ("yellowgreen", 0x9ACD32),
];

/// A colour by its name: a CSS name, also with the short forms of DrawingML (dkBlue, ltGreen, medOrchid) and "grey".
pub fn named(name: &str) -> Option<u32> {
    let n = name.trim().to_ascii_lowercase().replace("grey", "gray");
    let find = |n: &str| NAMES.binary_search_by(|e| e.0.cmp(n)).ok().map(|i| 0xFF00_0000 | NAMES[i].1);
    find(&n).or_else(|| [("dk", "dark"), ("lt", "light"), ("med", "medium")].iter().find_map(|(s, l)| find(&format!("{l}{}", n.strip_prefix(s)?))))
}

/// One colour change of DrawingML by its name ("lumMod", "hueOff", "inv" ...) with its value in 1000ths of a percent, or
/// 60000ths of a degree for a hue. Another name changes nothing.
pub fn change(c: u32, name: &str, val: Option<i32>) -> u32 {
    let v = val.unwrap_or(0);
    let f = f64::from(v) / 100_000.0;
    let hsl = |go: &dyn Fn(f64, f64, f64) -> (f64, f64, f64)| {
        let (h, s, l) = to_hsl(c);
        let (h, s, l) = go(h, s, l);
        from_hsl(h.rem_euclid(360.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0), c >> 24)
    };
    let part = |shift: u32, go: &dyn Fn(f64) -> f64| (c & !(0xFF << shift)) | from_linear(go(to_linear((c >> shift) & 255))) << shift;
    match name {
        "lumMod" => adjust(c, Some(v), None, None, None, None),
        "lumOff" => adjust(c, None, Some(v), None, None, None),
        "lum" => hsl(&|h, s, _| (h, s, f)),
        "satMod" => hsl(&|h, s, l| (h, s * f, l)),
        "satOff" => hsl(&|h, s, l| (h, s + f, l)),
        "sat" => hsl(&|h, _, l| (h, f, l)),
        "hueMod" => hsl(&|h, s, l| (h * f, s, l)),
        "hueOff" => hsl(&|h, s, l| (h + f64::from(v) / 60_000.0, s, l)),
        "hue" => hsl(&|_, s, l| (f64::from(v) / 60_000.0, s, l)),
        "comp" => hsl(&|h, s, l| (h + 180.0, s, l)),
        "inv" => map_linear(c, |v| 1.0 - v),
        "gray" | "grayscl" => {
            let g = from_linear(0.2126 * to_linear((c >> 16) & 255) + 0.7152 * to_linear((c >> 8) & 255) + 0.0722 * to_linear(c & 255));
            (c & 0xFF00_0000) | g << 16 | g << 8 | g
        }
        "red" => part(16, &|_| f),
        "redMod" => part(16, &|v| v * f),
        "redOff" => part(16, &|v| v + f),
        "green" => part(8, &|_| f),
        "greenMod" => part(8, &|v| v * f),
        "greenOff" => part(8, &|v| v + f),
        "blue" => part(0, &|_| f),
        "blueMod" => part(0, &|v| v * f),
        "blueOff" => part(0, &|v| v + f),
        "tint" => adjust(c, None, None, Some(v), None, None),
        "shade" => adjust(c, None, None, None, Some(v), None),
        "alpha" => adjust(c, None, None, None, None, Some(v)),
        "alphaMod" => adjust(c, None, None, None, None, Some((f64::from(c >> 24) / 255.0 * f64::from(v)) as i32)),
        "alphaOff" => adjust(c, None, None, None, None, Some((f64::from(c >> 24) / 255.0 * 100_000.0) as i32 + v)),
        _ => c,
    }
}

/// White when a text is easier to read in white than in black on this colour.
pub fn white_on(color: u32) -> bool {
    let ch = |sh: u32| to_linear((color >> sh) & 255);
    // At 0.3 the contrast with white is 3 to 1, the least for large text.
    0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0) < 0.3
}

/// The colour picker grid: 6 rows of 10, row by row. Columns are lt1, dk1, lt2, dk2, accent1..6; row 0 is the
/// theme colour, rows 1-3 lighter and rows 4-5 darker variants like PowerPoint's picker (80/60/40% lighter,
/// 25/50% darker; black, white, very dark and very light colours get the other percentages PowerPoint uses).
pub fn swatches(s: &ColorScheme) -> Vec<u32> {
    let a = s.accent;
    let base = [s.lt1, s.dk1, s.lt2, s.dk2, a[0], a[1], a[2], a[3], a[4], a[5]];
    // (lumMod, lumOff) per row 1..5, chosen by lightness.
    let rows = |c: u32| -> [(i32, i32); 5] {
        let l = to_hsl(c).2;
        let lighter = |p: i32| (100_000 - p, p);
        let darker = |p: i32| (100_000 - p, 0);
        if l <= 0.0001 {
            [lighter(50_000), lighter(35_000), lighter(25_000), lighter(15_000), lighter(5_000)]
        } else if l >= 0.9999 {
            [darker(5_000), darker(15_000), darker(25_000), darker(35_000), darker(50_000)]
        } else if l < 0.2 {
            [lighter(90_000), lighter(75_000), lighter(50_000), lighter(25_000), lighter(10_000)]
        } else if l > 0.8 {
            [darker(10_000), darker(25_000), darker(50_000), darker(75_000), darker(90_000)]
        } else {
            [lighter(80_000), lighter(60_000), lighter(40_000), darker(25_000), darker(50_000)]
        }
    };
    let mut out = base.to_vec();
    for r in 0..5 {
        for c in base {
            let (m, o) = rows(c)[r];
            out.push(adjust(c, Some(m), if o == 0 { None } else { Some(o) }, None, None, None));
        }
    }
    out
}

/// The LibreOffice 7.6+ `loext:theme` element with its `loext:theme-colors`.
pub fn odf_theme_xml(t: &Theme) -> String {
    let mut o = format!(
        r#"<loext:theme loext:name="{}"><loext:theme-colors loext:name="{}">"#,
        esc(&t.name),
        esc(&t.colors.name)
    );
    for (n, c) in ODF_SLOT_NAMES.iter().zip(t.colors.slots()) {
        o.push_str(&format!(r##"<loext:color loext:name="{n}" loext:color="#{}"/>"##, hex6(c).to_lowercase()));
    }
    o.push_str("</loext:theme-colors></loext:theme>");
    o
}

/// Reads the first `loext:theme` in an ODF part. ODF themes carry no font scheme, so the fonts are empty.
pub fn theme_from_odf_xml(xml: &[u8]) -> Option<Theme> {
    let root = parse(xml).ok()?;
    let th = if local(&root) == "theme" { &root } else { *root.all_local("theme").first()? };
    let tc = th.children.iter().find(|c| local(c) == "theme-colors")?;
    let mut c = [None; 12];
    for e in tc.children.iter().filter(|c| local(c) == "color") {
        if let Some(i) = ODF_SLOT_NAMES.iter().position(|n| Some(*n) == e.attr_local("name")) {
            c[i] = e.attr_local("color").and_then(parse_hex);
        }
    }
    let mut cols = [0u32; 12];
    for i in 0..12 {
        cols[i] = c[i]?;
    }
    Some(Theme {
        name: th.attr_local("name").unwrap_or("").to_string(),
        colors: ColorScheme::from_slots(tc.attr_local("name").unwrap_or(""), cols),
        major_font: String::new(),
        minor_font: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: u32, b: u32, tol: i32) -> bool {
        (0..4).all(|i| (((a >> (i * 8)) & 255) as i32 - ((b >> (i * 8)) & 255) as i32).abs() <= tol)
    }

    #[test]
    fn builtin_themes_have_distinct_colours_and_unique_names() {
        let all = builtin();
        assert!(all.len() >= 10);
        let mut names: Vec<_> = all.iter().map(|t| t.name.clone()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all.len());
        for t in &all {
            assert!(!t.major_font.is_empty() && !t.minor_font.is_empty());
            let s = t.colors.slots();
            // The 10 picker colours (hyperlinks may repeat an accent) must differ clearly.
            let pick = &s[..10];
            for i in 0..10 {
                assert_eq!(pick[i] >> 24, 0xFF);
                for j in i + 1..10 {
                    let d: i32 = (0..3).map(|k| (((pick[i] >> (k * 8)) & 255) as i32 - ((pick[j] >> (k * 8)) & 255) as i32).abs()).sum();
                    assert!(d > 24, "{}: slots {i} and {j} too close", t.name);
                }
            }
            assert!(to_hsl(t.colors.dk1).2 < to_hsl(t.colors.lt1).2, "{}", t.name);
        }
        let paper = all.iter().find(|t| t.name == "Paper").unwrap();
        assert_eq!((paper.colors.lt1, paper.colors.dk1, paper.colors.accent[0]), (0xFFF7F5F0, 0xFF1A1917, 0xFFC4421A));
    }

    #[test]
    fn every_builtin_round_trips_through_theme_xml() {
        for t in builtin() {
            let xml = format!(
                r#"<a:theme xmlns:a="x" name="T"><a:themeElements>{}{}<a:fmtScheme name="f"/></a:themeElements></a:theme>"#,
                clr_scheme_xml(&t.colors),
                font_scheme_xml(&t)
            );
            assert_eq!(scheme_from_theme_xml(xml.as_bytes()).unwrap(), t);
        }
    }

    #[test]
    fn apply_to_theme_xml_replaces_schemes_and_keeps_the_rest() {
        let src = r#"<?xml version="1.0"?><a:theme xmlns:a="x" name="Office Theme"><a:themeElements><a:clrScheme name="Old"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1></a:clrScheme><a:fontScheme name="Old"><a:majorFont/></a:fontScheme><a:fmtScheme name="Keep"><x/></a:fmtScheme></a:themeElements><a:objectDefaults/></a:theme>"#;
        let mint = builtin().into_iter().find(|t| t.name == "Mint").unwrap();
        let out = apply_to_theme_xml(src, &mint);
        assert!(out.contains(r#"<a:fmtScheme name="Keep"><x/></a:fmtScheme></a:themeElements><a:objectDefaults/>"#));
        assert!(out.starts_with(r#"<?xml version="1.0"?><a:theme xmlns:a="x" name="Office Theme">"#));
        assert!(!out.contains("Old"));
        assert_eq!(scheme_from_theme_xml(out.as_bytes()).unwrap(), mint);
        // Missing schemes are inserted.
        let bare = r#"<a:theme xmlns:a="x"><a:themeElements><a:fmtScheme name="f"/></a:themeElements></a:theme>"#;
        let out = apply_to_theme_xml(bare, &mint);
        assert!(out.find("<a:clrScheme").unwrap() < out.find("<a:fontScheme").unwrap());
        assert!(out.find("<a:fontScheme").unwrap() < out.find("<a:fmtScheme").unwrap());
        assert_eq!(scheme_from_theme_xml(out.as_bytes()).unwrap(), mint);
    }

    #[test]
    fn reads_sys_colours() {
        let mut xml = String::from(r#"<a:clrScheme xmlns:a="x" name="S"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window"/></a:lt1>"#);
        for n in &SLOT_NAMES[2..] {
            xml.push_str(&format!(r#"<a:{n}><a:srgbClr val="123456"/></a:{n}>"#));
        }
        xml.push_str("</a:clrScheme>");
        let t = scheme_from_theme_xml(xml.as_bytes()).unwrap();
        assert_eq!((t.colors.dk1, t.colors.lt1, t.colors.hlink), (0xFF000000, 0xFFFFFFFF, 0xFF123456));
    }

    #[test]
    fn resolve_aliases() {
        let s = &builtin()[0].colors;
        assert_eq!(resolve(s, "tx1"), Some(s.dk1));
        assert_eq!(resolve(s, "bg1"), Some(s.lt1));
        assert_eq!(resolve(s, "tx2"), Some(s.dk2));
        assert_eq!(resolve(s, "bg2"), Some(s.lt2));
        assert_eq!(resolve(s, "accent1"), Some(0xFF4472C4));
        assert_eq!(resolve(s, "accent6"), Some(0xFF70AD47));
        assert_eq!(resolve(s, "folHlink"), Some(0xFF954F72));
        assert_eq!(resolve(s, "phClr"), None);
        assert_eq!(resolve(s, "accent0"), None);
        assert_eq!(resolve(s, "accent7"), None);
    }

    #[test]
    fn adjust_matches_powerpoint() {
        let a1 = 0xFF4472C4;
        assert!(close(adjust(a1, Some(20_000), Some(80_000), None, None, None), 0xFFDAE3F3, 3));
        let dark = adjust(a1, Some(75_000), None, None, None, None);
        assert!(close(dark, 0xFF2F5597, 3), "{dark:08X}");
        assert!(to_hsl(dark).2 < to_hsl(a1).2);
        assert_eq!(adjust(a1, None, None, None, None, Some(50_000)) >> 24, 128);
        assert_eq!(adjust(0xFF000000, None, None, Some(0), None, None), 0xFFFFFFFF);
        assert_eq!(adjust(0xFFFFFFFF, None, None, None, Some(0), None), 0xFF000000);
        let t = adjust(a1, None, None, Some(50_000), None, None);
        assert!(to_hsl(t).2 > to_hsl(a1).2);
        assert_eq!(adjust(a1, None, None, None, None, None), a1);
    }

    #[test]
    fn text_on_a_colour_can_be_read() {
        for (c, white) in [(0xFF4472C4, true), (0xFFC4421A, true), (0xFF000000, true), (0xFFFFFFFF, false), (0xFFFFC000, false), (0xFFD9EAD3, false)] {
            assert_eq!(white_on(c), white, "{c:08X}");
        }
    }

    #[test]
    fn hsl_round_trips() {
        for c in [0xFF4472C4u32, 0xFFC4421A, 0xFF000000, 0xFFFFFFFF, 0xFF7F7F7F, 0x80123456] {
            let (h, s, l) = to_hsl(c);
            assert_eq!(from_hsl(h, s, l, c >> 24), c);
        }
    }

    #[test]
    fn swatches_grid() {
        let s = &builtin()[0].colors;
        let w = swatches(s);
        assert_eq!(w.len(), 60);
        assert_eq!(&w[..2], &[s.lt1, s.dk1]);
        assert!(close(w[10 + 4], 0xFFDAE3F3, 3)); // accent1, 80% lighter
        assert!(close(w[40 + 4], 0xFF2F5597, 3)); // accent1, 25% darker
        assert!(close(w[10], 0xFFF2F2F2, 2)); // white, 5% darker
        assert!(close(w[11], 0xFF7F7F7F, 2)); // black, 50% lighter
        assert!(w.iter().all(|c| c >> 24 == 0xFF));
    }

    #[test]
    fn odf_theme_round_trips() {
        for t in builtin() {
            let xml = format!(r#"<office:styles xmlns:loext="l">{}</office:styles>"#, odf_theme_xml(&t));
            assert!(xml.contains(r##"loext:name="followed-hyperlink" loext:color="#"##));
            let back = theme_from_odf_xml(xml.as_bytes()).unwrap();
            assert_eq!(back.colors, t.colors);
            assert_eq!(back.name, t.name);
        }
    }
}
