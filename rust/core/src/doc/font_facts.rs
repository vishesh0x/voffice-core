//! How high the lines of the usual office fonts are, and how wide their letters. A device without such a font shows another one in
//! its place: with these numbers its lines and pages still end where they end with the font itself.

/// Lengths are parts of the font size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontFacts {
    /// From the line of the text up, and down with the space to the next line.
    pub ascent: f32,
    pub descent: f32,
    /// The mean width of the letters of [`SAMPLE`]: normal, bold, italic, both.
    pub widths: [f32; 4],
}

/// A text with about the letters of common English.
pub const SAMPLE: &str = "The quick brown fox jumps over the lazy dog and then sleeps in the warm afternoon sun near an old stone house, while seven children play with their red ball.";

const fn f(ascent: f32, descent: f32, widths: [f32; 4]) -> FontFacts {
    FontFacts { ascent, descent, widths }
}

const ARIAL: FontFacts = f(0.9053, 0.2446, [0.4443, 0.4793, 0.4443, 0.4793]);
const TIMES: FontFacts = f(0.8911, 0.2588, [0.4039, 0.4294, 0.4039, 0.4153]);
const COURIER: FontFacts = f(0.8325, 0.3003, [0.6, 0.6, 0.6, 0.6]);
const CALIBRI: FontFacts = f(0.9521, 0.2686, [0.4095, 0.4189, 0.4053, 0.4163]);
const CAMBRIA: FontFacts = f(0.95, 0.2222, [0.4111, 0.4524, 0.4024, 0.4446]);

/// The numbers of a font by its name in a file.
pub fn facts(name: &str) -> Option<FontFacts> {
    Some(match name.trim().to_lowercase().as_str() {
        "arial" | "helvetica" | "liberation sans" | "arimo" => ARIAL,
        "times new roman" | "times" | "liberation serif" | "tinos" => TIMES,
        "courier new" | "courier" | "liberation mono" | "cousine" => COURIER,
        "calibri" | "carlito" => CALIBRI,
        "cambria" | "caladea" => CAMBRIA,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_fonts_are_known_by_all_their_names() {
        assert_eq!(facts(" times New Roman"), Some(TIMES));
        assert_eq!(facts("Helvetica"), facts("Arial"));
        assert_eq!(facts("A font of my own"), None);
        // A line of Times New Roman of 12 points is 13.8 high, one of Calibri of 11 points 13.43.
        let high = |n: &str, size: f32| facts(n).map_or(0.0, |f| (f.ascent + f.descent) * size);
        assert!((high("Times New Roman", 12.0) - 13.8).abs() < 0.01 && (high("Calibri", 11.0) - 13.43).abs() < 0.01);
    }
}
