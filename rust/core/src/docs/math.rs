//! Equations for the word processor (Word's Insert > Equation): a parser for a practical LaTeX subset, a box layout
//! that the UI only has to draw, and the exports (presentation MathML, Office Math for .docx, plain Unicode text).
//!
//! * [`parse`] never fails. An unknown command becomes [`MathNode::Error`] (drawn in red and listed in
//!   [`MathLayout::warnings`]), unbalanced braces and delimiters are closed at the end, and nesting deeper than
//!   [`MAX_DEPTH`] is flattened, so every input finishes fast and without deep recursion.
//! * [`layout`] places glyphs, rules and stroked paths relative to the baseline (y grows downwards, baseline = 0) with
//!   built-in approximate font metrics; [`layout_with`] measures text with the caller's function instead.
//! * [`to_mathml`], [`to_omml`] / [`from_omml`] (Office Math, the `m:` elements inside `w:p`) and [`to_linear_text`].
//!
//! The tree is canonical: a [`MathNode::Row`] never holds exactly one item or a nested plain row, a braced group that
//! carries no scripts is spliced into its row, and a matrix inside matching parentheses becomes `pmatrix` and the like.
//! That is what makes `parse -> to_omml -> from_omml -> parse` give the same tree.

use crate::xml;

/// Deepest nesting the parser builds; anything deeper is read flat.
pub const MAX_DEPTH: usize = 100;

const OMML_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

/// One node of an equation.
#[derive(Debug, Clone, PartialEq)]
pub enum MathNode {
    /// A sequence of atoms (never exactly one item, never a nested plain row).
    Row(Vec<MathNode>),
    /// Digits with an optional decimal part ("12.5").
    Number(String),
    /// One letter (Latin, Greek or another alphabet), italic by default for Latin and lowercase Greek.
    Ident(String),
    /// An operator or symbol ("+", "−", "≤", "∞", "(" ...), spaced by its TeX class.
    Op(String),
    /// A large operator (∑ ∏ ∫ ∮ ⋃ ...); limits are the scripts of a [`MathNode::Scripts`] around it.
    LargeOp(String),
    /// An upright function name ("sin", "lim", "limsup").
    Function(String),
    /// Upright text from `\text{...}`.
    Text(String),
    /// Horizontal space in mu (1/18 em): `\,` 3, `\:` 4, `\;` 5, `~` 6, `\quad` 18, `\!` −3.
    Space(i32),
    /// An unknown command, kept by name (without the backslash) and drawn in red.
    Error(String),
    Frac { num: Box<MathNode>, den: Box<MathNode> },
    Binom { top: Box<MathNode>, bottom: Box<MathNode> },
    Sqrt { index: Option<Box<MathNode>>, body: Box<MathNode> },
    Scripts { base: Box<MathNode>, sub: Option<Box<MathNode>>, sup: Option<Box<MathNode>> },
    /// Auto-sized delimiters; an empty string is an invisible side (`\left.`).
    Fenced { open: String, close: String, body: Box<MathNode> },
    /// An accent, as its Unicode combining character (U+0302 hat, U+0305 bar, U+20D7 vector, U+0307 dot ...).
    Accent { accent: char, body: Box<MathNode> },
    /// `\overline` (`over`) or `\underline`.
    Bar { over: bool, body: Box<MathNode> },
    /// `\mathbf` (bold), `\mathrm` (neither), `\mathit` (italic), `\boldsymbol` (both).
    Style { bold: bool, italic: bool, body: Box<MathNode> },
    /// Rows of cells; every row has the same number of cells.
    Matrix { kind: MatrixKind, rows: Vec<Vec<MathNode>> },
}

/// The delimiters around a matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatrixKind {
    Plain,
    Paren,
    Bracket,
    Brace,
    VBar,
    DoubleBar,
}

impl MatrixKind {
    pub fn delims(self) -> (&'static str, &'static str) {
        match self {
            MatrixKind::Plain => ("", ""),
            MatrixKind::Paren => ("(", ")"),
            MatrixKind::Bracket => ("[", "]"),
            MatrixKind::Brace => ("{", "}"),
            MatrixKind::VBar => ("|", "|"),
            MatrixKind::DoubleBar => ("‖", "‖"),
        }
    }

    fn env(self) -> &'static str {
        match self {
            MatrixKind::Plain => "matrix",
            MatrixKind::Paren => "pmatrix",
            MatrixKind::Bracket => "bmatrix",
            MatrixKind::Brace => "Bmatrix",
            MatrixKind::VBar => "vmatrix",
            MatrixKind::DoubleBar => "Vmatrix",
        }
    }

    fn from_delims(open: &str, close: &str) -> Option<MatrixKind> {
        Some(match (open, close) {
            ("(", ")") => MatrixKind::Paren,
            ("[", "]") => MatrixKind::Bracket,
            ("{", "}") => MatrixKind::Brace,
            ("|", "|") => MatrixKind::VBar,
            ("‖", "‖") => MatrixKind::DoubleBar,
            _ => return None,
        })
    }
}

/// A point of a stroked path, in the same coordinates as the glyphs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MathPoint {
    pub x: f32,
    pub y: f32,
}

/// One thing to draw. `y` is relative to the equation's baseline and grows downwards.
#[derive(Debug, Clone, PartialEq)]
pub enum MathItem {
    /// Text drawn with its baseline at `y` and its left edge at `x`. `error` marks an unknown command (draw it red).
    Glyph { x: f32, y: f32, text: String, size: f32, italic: bool, bold: bool, error: bool },
    /// A straight rule (fraction bar, overline, vector arrow shaft, square bracket side).
    Line { x1: f32, y1: f32, x2: f32, y2: f32, width: f32 },
    /// The root sign, as an open polyline (tick, down stroke, up stroke, then the bar over the radicand).
    Radical { points: Vec<MathPoint>, width: f32 },
    /// Any other stroked open path: stretched delimiters and wide accents.
    Polyline { points: Vec<MathPoint>, width: f32 },
}

/// A laid-out equation: its box and what to draw in it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MathLayout {
    pub width: f32,
    /// Height above the baseline.
    pub ascent: f32,
    /// Depth below the baseline.
    pub descent: f32,
    pub items: Vec<MathItem>,
    /// One line per unknown command ("unknown command \foo").
    pub warnings: Vec<String>,
}

// ---------------------------------------------------------------------------------------------------------------
// Character tables
// ---------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cls {
    Ord = 0,
    Op = 1,
    Bin = 2,
    Rel = 3,
    Open = 4,
    Close = 5,
    Punct = 6,
    Inner = 7,
}

const BIN_CHARS: &str = "+−±∓×÷⋅·∗∘•∩∪⊕⊗⊖⊙∧∨∖⋆†‡⊓⊔⊎≀⊘";
const REL_CHARS: &str = "=<>≤≥≠≈≡∼≃≅∝∈∉∋∌⊂⊃⊆⊇⊄⊅⊈⊉⊊⊋→←↔⇒⇐⇔⟹⟸⟺↦⟶⟵↑↓↕⇑⇓≪≫≺≻⪯⪰⊥∥∦∣∤:≔⊢⊨≐≜≮≯≰≱≁≉≢⊏⊐⊑⊒⋈≍⩽⩾";
const LARGE_OPS: &str = "∑∏∐∫∬∭∮∯∰⋃⋂⨁⨂⨀⋀⋁⨄";
const INTEGRALS: &str = "∫∬∭∮∯∰";

fn op_class(s: &str) -> Cls {
    let Some(c) = s.chars().next() else { return Cls::Ord };
    if BIN_CHARS.contains(c) {
        Cls::Bin
    } else if REL_CHARS.contains(c) {
        Cls::Rel
    } else if matches!(c, ',' | ';') {
        Cls::Punct
    } else if matches!(c, '(' | '[' | '{' | '⟨' | '⌊' | '⌈') {
        Cls::Open
    } else if matches!(c, ')' | ']' | '}' | '⟩' | '⌋' | '⌉' | '!') {
        Cls::Close
    } else {
        Cls::Ord
    }
}

fn is_large_op(c: char) -> bool {
    LARGE_OPS.contains(c)
}

fn is_integral(s: &str) -> bool {
    s.chars().next().is_some_and(|c| INTEGRALS.contains(c))
}

fn is_combining(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{20D0}'..='\u{20FF}')
}

/// The special space characters and their width in mu; they stand for the spacing commands in Office Math runs.
fn space_mu(c: char) -> Option<i32> {
    Some(match c {
        '\u{200B}' => -3,
        '\u{2009}' => 3,
        '\u{205F}' => 4,
        '\u{2004}' => 5,
        '\u{00A0}' => 6,
        '\u{2002}' => 9,
        '\u{2003}' => 18,
        _ => return None,
    })
}

fn space_text(mu: i32) -> String {
    match mu {
        -3 => "\u{200B}".into(),
        3 => "\u{2009}".into(),
        4 => "\u{205F}".into(),
        5 => "\u{2004}".into(),
        6 => "\u{00A0}".into(),
        9 => "\u{2002}".into(),
        18 => "\u{2003}".into(),
        36 => "\u{2003}\u{2003}".into(),
        n if n <= 0 => "\u{200B}".into(),
        n => "\u{2009}".repeat(((n + 1) / 3).max(1) as usize),
    }
}

fn space_linear(mu: i32) -> &'static str {
    match mu {
        -3 => "\\!",
        3 => "\\,",
        4 => "\\:",
        5 => "\\;",
        6 => "~",
        9 => "\\enspace",
        36 => "\\qquad",
        _ => "\\quad",
    }
}

fn space_cmd(name: &str) -> Option<i32> {
    Some(match name {
        "," | "thinspace" => 3,
        ":" | ">" | "medspace" => 4,
        ";" | "thickspace" => 5,
        "!" | "negthinspace" => -3,
        " " => 6,
        "enspace" => 9,
        "quad" => 18,
        "qquad" => 36,
        _ => return None,
    })
}

/// Commands that stand for one character (letters, symbols, large operators).
fn symbol_char(name: &str) -> Option<char> {
    Some(match name {
        "alpha" => 'α', "beta" => 'β', "gamma" => 'γ', "delta" => 'δ', "epsilon" => 'ϵ', "varepsilon" => 'ε',
        "zeta" => 'ζ', "eta" => 'η', "theta" => 'θ', "vartheta" => 'ϑ', "iota" => 'ι', "kappa" => 'κ',
        "varkappa" => 'ϰ', "lambda" => 'λ', "mu" => 'μ', "nu" => 'ν', "xi" => 'ξ', "omicron" => 'ο', "pi" => 'π',
        "varpi" => 'ϖ', "rho" => 'ρ', "varrho" => 'ϱ', "sigma" => 'σ', "varsigma" => 'ς', "tau" => 'τ',
        "upsilon" => 'υ', "phi" => 'ϕ', "varphi" => 'φ', "chi" => 'χ', "psi" => 'ψ', "omega" => 'ω',
        "Gamma" => 'Γ', "Delta" => 'Δ', "Theta" => 'Θ', "Lambda" => 'Λ', "Xi" => 'Ξ', "Pi" => 'Π',
        "Sigma" => 'Σ', "Upsilon" => 'Υ', "Phi" => 'Φ', "Psi" => 'Ψ', "Omega" => 'Ω',
        "imath" => 'ı', "jmath" => 'ȷ', "ell" => 'ℓ', "hbar" => 'ℏ', "hslash" => 'ℏ', "Re" => 'ℜ', "Im" => 'ℑ',
        "aleph" => 'ℵ', "beth" => 'ℶ', "wp" => '℘',
        "sum" => '∑', "prod" => '∏', "coprod" => '∐', "int" => '∫', "iint" => '∬', "iiint" => '∭', "oint" => '∮',
        "oiint" => '∯', "bigcup" => '⋃', "bigcap" => '⋂', "bigoplus" => '⨁', "bigotimes" => '⨂', "bigodot" => '⨀',
        "bigvee" => '⋁', "bigwedge" => '⋀', "biguplus" => '⨄',
        "infty" => '∞', "partial" => '∂', "nabla" => '∇', "pm" => '±', "mp" => '∓', "times" => '×', "div" => '÷',
        "cdot" => '⋅', "cdotp" => '·', "ast" => '∗', "star" => '⋆', "circ" => '∘', "bullet" => '•',
        "leq" | "le" => '≤', "geq" | "ge" => '≥', "leqslant" => '⩽', "geqslant" => '⩾', "neq" | "ne" => '≠',
        "approx" => '≈', "equiv" => '≡', "sim" => '∼', "simeq" => '≃', "cong" => '≅', "propto" => '∝',
        "doteq" => '≐', "coloneqq" => '≔', "triangleq" => '≜', "nleq" => '≰', "ngeq" => '≱',
        "in" => '∈', "notin" => '∉', "ni" | "owns" => '∋', "subset" => '⊂', "supset" => '⊃', "subseteq" => '⊆',
        "supseteq" => '⊇', "subsetneq" => '⊊', "supsetneq" => '⊋', "cup" => '∪', "cap" => '∩',
        "setminus" => '∖', "emptyset" | "varnothing" => '∅', "sqcup" => '⊔', "sqcap" => '⊓', "uplus" => '⊎',
        "rightarrow" | "to" => '→', "leftarrow" | "gets" => '←', "leftrightarrow" => '↔', "Rightarrow" => '⇒',
        "Leftarrow" => '⇐', "Leftrightarrow" => '⇔', "implies" | "Longrightarrow" => '⟹',
        "impliedby" | "Longleftarrow" => '⟸', "iff" | "Longleftrightarrow" => '⟺', "mapsto" => '↦',
        "longrightarrow" => '⟶', "longleftarrow" => '⟵', "uparrow" => '↑', "downarrow" => '↓',
        "updownarrow" => '↕', "Uparrow" => '⇑', "Downarrow" => '⇓',
        "forall" => '∀', "exists" => '∃', "nexists" => '∄', "neg" | "lnot" => '¬', "land" | "wedge" => '∧',
        "lor" | "vee" => '∨', "oplus" => '⊕', "otimes" => '⊗', "ominus" => '⊖', "odot" => '⊙', "oslash" => '⊘',
        "ldots" | "dots" | "dotsc" | "mathellipsis" => '…', "cdots" | "dotsb" => '⋯', "vdots" => '⋮',
        "ddots" => '⋱', "angle" => '∠', "triangle" => '△', "perp" => '⊥', "parallel" => '∥', "mid" => '∣',
        "nmid" => '∤', "ll" => '≪', "gg" => '≫', "prec" => '≺', "succ" => '≻', "preceq" => '⪯', "succeq" => '⪰',
        "prime" => '′', "degree" => '°', "langle" => '⟨', "rangle" => '⟩', "lfloor" => '⌊', "rfloor" => '⌋',
        "lceil" => '⌈', "rceil" => '⌉', "vert" | "lvert" | "rvert" => '|', "Vert" | "lVert" | "rVert" => '‖',
        "lbrace" => '{', "rbrace" => '}', "lbrack" => '[', "rbrack" => ']', "lparen" => '(', "rparen" => ')', "backslash" => '\\', "colon" => ':',
        "top" => '⊤', "bot" => '⊥', "vdash" => '⊢', "models" => '⊨', "dagger" | "dag" => '†',
        "ddagger" | "ddag" => '‡', "therefore" => '∴', "because" => '∵', "square" | "Box" => '□',
        "diamond" => '⋄', "checkmark" => '✓', "S" => '§', "P" => '¶', "copyright" => '©', "pounds" => '£',
        "sharp" => '♯', "flat" => '♭', "natural" => '♮', "clubsuit" => '♣', "heartsuit" => '♡',
        "spadesuit" => '♠', "diamondsuit" => '♢', "bowtie" => '⋈', "asymp" => '≍', "sqsubset" => '⊏',
        "sqsupset" => '⊐', "sqsubseteq" => '⊑', "sqsupseteq" => '⊒', "wr" => '≀',
        _ => return None,
    })
}

fn large_op_name(c: &str) -> Option<&'static str> {
    Some(match c {
        "∑" => "sum", "∏" => "prod", "∐" => "coprod", "∫" => "int", "∬" => "iint", "∭" => "iiint", "∮" => "oint",
        "∯" => "oiint", "⋃" => "bigcup", "⋂" => "bigcap", "⨁" => "bigoplus", "⨂" => "bigotimes",
        "⨀" => "bigodot", "⋁" => "bigvee", "⋀" => "bigwedge", "⨄" => "biguplus",
        _ => return None,
    })
}

const FUNCS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "coth", "log", "ln",
    "lg", "exp", "lim", "limsup", "liminf", "max", "min", "sup", "inf", "det", "dim", "ker", "deg", "gcd", "lcm", "arg",
    "hom", "Pr", "mod", "sgn", "tr", "rank",
];

fn func_display(name: &str) -> &str {
    match name {
        "limsup" => "lim sup",
        "liminf" => "lim inf",
        n => n,
    }
}

fn func_from_display(t: &str) -> Option<&'static str> {
    match t {
        "lim sup" => Some("limsup"),
        "lim inf" => Some("liminf"),
        t => FUNCS.iter().copied().find(|f| *f == t),
    }
}

/// Functions whose scripts go under and over them in display style.
fn limit_style(name: &str) -> bool {
    matches!(name, "lim" | "limsup" | "liminf" | "max" | "min" | "sup" | "inf" | "det" | "gcd" | "lcm" | "Pr")
}

fn accent_cmd(name: &str) -> Option<char> {
    Some(match name {
        "hat" | "widehat" => '\u{302}',
        "check" | "widecheck" => '\u{30C}',
        "tilde" | "widetilde" => '\u{303}',
        "acute" => '\u{301}',
        "grave" => '\u{300}',
        "dot" => '\u{307}',
        "ddot" => '\u{308}',
        "dddot" => '\u{20DB}',
        "breve" => '\u{306}',
        "bar" => '\u{305}',
        "vec" | "overrightarrow" => '\u{20D7}',
        "mathring" => '\u{30A}',
        _ => return None,
    })
}

fn accent_name(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{302}' | '^' | 'ˆ' => "hat",
        '\u{30C}' | 'ˇ' => "check",
        '\u{303}' | '~' | '˜' => "tilde",
        '\u{301}' | '´' => "acute",
        '\u{300}' | '`' => "grave",
        '\u{307}' | '˙' => "dot",
        '\u{308}' | '¨' => "ddot",
        '\u{20DB}' => "dddot",
        '\u{306}' | '˘' => "breve",
        '\u{305}' | '\u{304}' | '¯' | '‾' => "bar",
        '\u{20D7}' | '→' => "vec",
        '\u{30A}' | '˚' => "mathring",
        _ => return None,
    })
}

/// The spacing (non-combining) form of an accent, for MathML and drawing.
fn accent_spacing(c: char) -> String {
    match c {
        '\u{302}' => "^".into(),
        '\u{30C}' => "ˇ".into(),
        '\u{303}' => "˜".into(),
        '\u{301}' => "´".into(),
        '\u{300}' => "`".into(),
        '\u{307}' => "˙".into(),
        '\u{308}' => "¨".into(),
        '\u{20DB}' => "⋯".into(),
        '\u{306}' => "˘".into(),
        '\u{305}' | '\u{304}' => "¯".into(),
        '\u{20D7}' => "→".into(),
        '\u{30A}' => "˚".into(),
        c => format!("\u{25CC}{c}"),
    }
}

fn negate(s: &str) -> String {
    let m = match s {
        "=" => "≠", "<" => "≮", ">" => "≯", "≤" => "≰", "≥" => "≱", "∈" => "∉", "∋" => "∌", "⊂" => "⊄",
        "⊃" => "⊅", "⊆" => "⊈", "⊇" => "⊉", "∼" => "≁", "≈" => "≉", "≡" => "≢", "∣" => "∤", "∥" => "∦", "∃" => "∄",
        _ => return format!("{s}\u{338}"),
    };
    m.to_string()
}

fn map_alphabet(c: char, font: &str) -> Option<char> {
    let off = |base: u32, c: char, first: char| char::from_u32(base + (c as u32 - first as u32));
    match font {
        "bb" => match c {
            'C' => Some('ℂ'), 'H' => Some('ℍ'), 'N' => Some('ℕ'), 'P' => Some('ℙ'), 'Q' => Some('ℚ'), 'R' => Some('ℝ'),
            'Z' => Some('ℤ'),
            'A'..='Z' => off(0x1D538, c, 'A'),
            'a'..='z' => off(0x1D552, c, 'a'),
            _ => None,
        },
        "cal" => match c {
            'B' => Some('ℬ'), 'E' => Some('ℰ'), 'F' => Some('ℱ'), 'H' => Some('ℋ'), 'I' => Some('ℐ'), 'L' => Some('ℒ'),
            'M' => Some('ℳ'), 'R' => Some('ℛ'), 'e' => Some('ℯ'), 'g' => Some('ℊ'), 'o' => Some('ℴ'),
            'A'..='Z' => off(0x1D49C, c, 'A'),
            'a'..='z' => off(0x1D4B6, c, 'a'),
            _ => None,
        },
        "frak" => match c {
            'C' => Some('ℭ'), 'H' => Some('ℌ'), 'I' => Some('ℑ'), 'R' => Some('ℜ'), 'Z' => Some('ℨ'),
            'A'..='Z' => off(0x1D504, c, 'A'),
            'a'..='z' => off(0x1D51E, c, 'a'),
            _ => None,
        },
        _ => None,
    }
}

/// Characters XML 1.0 can carry (everything else is dropped on input).
fn xml_char_ok(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || (!c.is_control() && c != '\u{FFFE}' && c != '\u{FFFF}')
}

/// Whitespace the parser skips (the special space characters are tokens, not whitespace).
fn is_skippable(c: char) -> bool {
    c.is_whitespace() && space_mu(c).is_none()
}

/// The node a single typed character becomes (the commands for characters go through here too).
fn char_node(c: char) -> MathNode {
    if let Some(mu) = space_mu(c) {
        MathNode::Space(mu)
    } else if is_large_op(c) {
        MathNode::LargeOp(c.to_string())
    } else if c.is_alphabetic() {
        MathNode::Ident(c.to_string())
    } else {
        MathNode::Op(c.to_string())
    }
}

/// Normalizes a row: one item stands alone.
/// True when `n` holds a text run (a letter, number, symbol or text) that a style can apply to.
fn has_text(n: &MathNode, depth: usize) -> bool {
    use MathNode::*;
    if depth > MAX_DEPTH * 4 {
        return false;
    }
    let d = depth + 1;
    match n {
        Number(_) | Ident(_) | Op(_) | Function(_) | Text(_) | Error(_) => true,
        // A large operator is the character of an n-ary element, not a run, so it takes no style.
        LargeOp(_) | Space(_) => false,
        Row(v) => v.iter().any(|x| has_text(x, d)),
        Frac { num, den } => has_text(num, d) || has_text(den, d),
        Binom { top, bottom } => has_text(top, d) || has_text(bottom, d),
        Sqrt { index, body } => index.as_deref().is_some_and(|i| has_text(i, d)) || has_text(body, d),
        Scripts { base, sub, sup } => {
            has_text(base, d) || sub.as_deref().is_some_and(|x| has_text(x, d)) || sup.as_deref().is_some_and(|x| has_text(x, d))
        }
        Fenced { body, .. } | Accent { body, .. } | Bar { body, .. } | Style { body, .. } => has_text(body, d),
        Matrix { rows, .. } => rows.iter().flatten().any(|x| has_text(x, d)),
    }
}

fn row(mut v: Vec<MathNode>) -> MathNode {
    if v.len() == 1 {
        v.remove(0)
    } else {
        MathNode::Row(v)
    }
}

fn concat(a: MathNode, b: MathNode) -> MathNode {
    let mut v = match a {
        MathNode::Row(v) => v,
        n => vec![n],
    };
    match b {
        MathNode::Row(w) => v.extend(w),
        n => v.push(n),
    }
    row(v)
}

fn items_of(n: &MathNode) -> &[MathNode] {
    match n {
        MathNode::Row(v) => v,
        n => std::slice::from_ref(n),
    }
}

fn make_fenced(open: String, close: String, body: MathNode) -> MathNode {
    match body {
        MathNode::Matrix { kind: MatrixKind::Plain, rows } if MatrixKind::from_delims(&open, &close).is_some() => {
            MathNode::Matrix { kind: MatrixKind::from_delims(&open, &close).unwrap_or(MatrixKind::Plain), rows }
        }
        body => MathNode::Fenced { open, close, body: Box::new(body) },
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Char(char),
    Cmd(String),
    End,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ctx {
    Top,
    Group,
    Bracket,
    Fence,
    Left,
    Cell,
}

struct Parser {
    s: Vec<char>,
    pos: usize,
    depth: usize,
    ctx: Vec<Ctx>,
}

/// Parses the linear (LaTeX subset) syntax. Never fails; see the module notes.
pub fn parse(src: &str) -> MathNode {
    let mut p = Parser { s: src.chars().filter(|&c| xml_char_ok(c)).collect(), pos: 0, depth: 0, ctx: Vec::new() };
    let v = p.parse_row(Ctx::Top);
    row(v)
}

impl Parser {
    fn peek(&self) -> (Tok, usize) {
        let mut p = self.pos;
        while p < self.s.len() && is_skippable(self.s[p]) {
            p += 1;
        }
        if p >= self.s.len() {
            return (Tok::End, p);
        }
        let c = self.s[p];
        if c != '\\' {
            return (Tok::Char(c), p + 1);
        }
        p += 1;
        if p >= self.s.len() {
            return (Tok::Cmd(String::new()), p);
        }
        if self.s[p].is_ascii_alphabetic() {
            let start = p;
            while p < self.s.len() && self.s[p].is_ascii_alphabetic() {
                p += 1;
            }
            (Tok::Cmd(self.s[start..p].iter().collect()), p)
        } else {
            (Tok::Cmd(self.s[p].to_string()), p + 1)
        }
    }

    fn has(&self, c: Ctx) -> bool {
        self.ctx.contains(&c)
    }

    fn inner(&self) -> Ctx {
        *self.ctx.last().unwrap_or(&Ctx::Top)
    }

    fn is_stop(&self, t: &Tok) -> bool {
        match t {
            Tok::End => true,
            Tok::Char('}') => self.has(Ctx::Group),
            Tok::Char(')') => self.inner() == Ctx::Fence,
            Tok::Char(']') => matches!(self.inner(), Ctx::Fence | Ctx::Bracket),
            Tok::Char('&') => self.has(Ctx::Cell),
            Tok::Cmd(c) => match c.as_str() {
                "}" => self.inner() == Ctx::Fence,
                "right" => self.has(Ctx::Left),
                "\\" | "end" => self.has(Ctx::Cell),
                _ => false,
            },
            _ => false,
        }
    }

    fn parse_row(&mut self, ctx: Ctx) -> Vec<MathNode> {
        self.ctx.push(ctx);
        self.depth += 1;
        let mut out = Vec::new();
        loop {
            let (t, np) = self.peek();
            if self.is_stop(&t) {
                break;
            }
            match &t {
                // Stray closers and line breaks outside a matrix are dropped.
                Tok::Char('}') => {
                    self.pos = np;
                    continue;
                }
                Tok::Cmd(c) if c == "\\" => {
                    self.pos = np;
                    continue;
                }
                Tok::Cmd(c) if c == "end" => {
                    self.pos = np;
                    self.raw_arg();
                    continue;
                }
                _ => {}
            }
            match self.parse_atom() {
                MathNode::Row(v) => out.extend(v),
                n => out.push(n),
            }
        }
        self.depth -= 1;
        self.ctx.pop();
        out
    }

    /// A primary with its scripts and primes.
    fn parse_atom(&mut self) -> MathNode {
        let (t, _) = self.peek();
        let mut base = match t {
            Tok::Char('^' | '_' | '\'') => MathNode::Row(Vec::new()),
            _ => self.parse_primary(),
        };
        let mut sc = ScriptState::default();
        loop {
            let (t, np) = self.peek();
            match t {
                Tok::Char(c @ ('^' | '_')) => {
                    self.pos = np;
                    let arg = self.parse_arg();
                    base = sc.attach(base, c == '^', arg, false);
                }
                Tok::Char('\'') => {
                    self.pos = np;
                    let mut n = 1;
                    while let (Tok::Char('\''), np2) = self.peek() {
                        self.pos = np2;
                        n += 1;
                    }
                    let prime = match n {
                        1 => MathNode::Op("′".into()),
                        2 => MathNode::Op("″".into()),
                        3 => MathNode::Op("‴".into()),
                        4 => MathNode::Op("⁗".into()),
                        n => MathNode::Row(vec![MathNode::Op("′".into()); n]),
                    };
                    base = sc.attach(base, true, prime, true);
                }
                Tok::Cmd(c) if c == "limits" || c == "nolimits" => self.pos = np,
                _ => break,
            }
        }
        base
    }

    /// One item without scripts. Consumes at least one token unless at the end.
    fn parse_primary(&mut self) -> MathNode {
        let (t, np) = self.peek();
        let node = match t {
            Tok::End => return MathNode::Row(Vec::new()),
            Tok::Char(c) => {
                self.pos = np;
                self.char_atom(c)
            }
            Tok::Cmd(name) => {
                self.pos = np;
                self.command(&name)
            }
        };
        self.combining(node)
    }

    fn combining(&mut self, mut n: MathNode) -> MathNode {
        let mut k = 0;
        while self.pos < self.s.len() && is_combining(self.s[self.pos]) {
            let c = self.s[self.pos];
            self.pos += 1;
            if c == '\u{338}' {
                if let MathNode::Op(s) = &n {
                    n = MathNode::Op(negate(s));
                    continue;
                }
            }
            if k < 3 {
                n = MathNode::Accent { accent: c, body: Box::new(n) };
                k += 1;
            }
        }
        n
    }

    fn char_atom(&mut self, c: char) -> MathNode {
        match c {
            '0'..='9' => {
                let start = self.pos - 1;
                let mut p = self.pos;
                while p < self.s.len() && self.s[p].is_ascii_digit() {
                    p += 1;
                }
                if p + 1 < self.s.len() && self.s[p] == '.' && self.s[p + 1].is_ascii_digit() {
                    p += 1;
                    while p < self.s.len() && self.s[p].is_ascii_digit() {
                        p += 1;
                    }
                }
                self.pos = p;
                MathNode::Number(self.s[start..p].iter().collect())
            }
            '{' => self.group(),
            '(' | '[' => self.fence(c.to_string()),
            '~' => MathNode::Space(6),
            '\'' => MathNode::Op("′".into()),
            '-' => MathNode::Op("−".into()),
            '*' => MathNode::Op("∗".into()),
            '√' => self.sqrt_body(None),
            '∛' => self.sqrt_body(Some(MathNode::Number("3".into()))),
            '∜' => self.sqrt_body(Some(MathNode::Number("4".into()))),
            c if is_combining(c) => MathNode::Accent { accent: c, body: Box::new(MathNode::Row(Vec::new())) },
            c => char_node(c),
        }
    }

    fn sqrt_body(&mut self, index: Option<MathNode>) -> MathNode {
        let body = self.parse_arg();
        MathNode::Sqrt { index: index.map(Box::new), body: Box::new(body) }
    }

    /// After `{`.
    fn group(&mut self) -> MathNode {
        if self.depth >= MAX_DEPTH {
            return MathNode::Row(Vec::new());
        }
        let v = self.parse_row(Ctx::Group);
        if let (Tok::Char('}'), np) = self.peek() {
            self.pos = np;
        }
        row(v)
    }

    /// After a plain opening delimiter.
    fn fence(&mut self, open: String) -> MathNode {
        if self.depth >= MAX_DEPTH {
            return MathNode::Op(open);
        }
        let v = self.parse_row(Ctx::Fence);
        let (t, np) = self.peek();
        let close = match &t {
            Tok::Char(')') => ")",
            Tok::Char(']') => "]",
            Tok::Cmd(c) if c == "}" => "}",
            _ => "",
        };
        if !close.is_empty() {
            self.pos = np;
        }
        make_fenced(open, close.to_string(), row(v))
    }

    /// A command or script argument: a braced group or a single token.
    fn parse_arg(&mut self) -> MathNode {
        if self.depth >= MAX_DEPTH {
            return MathNode::Row(Vec::new());
        }
        let (t, np) = self.peek();
        match &t {
            Tok::End => MathNode::Row(Vec::new()),
            Tok::Char('}' | ')' | ']' | '&' | '^' | '_') => MathNode::Row(Vec::new()),
            Tok::Cmd(c) if matches!(c.as_str(), "}" | "\\" | "end" | "right") => MathNode::Row(Vec::new()),
            Tok::Char('{') => {
                self.pos = np;
                self.depth += 1;
                let n = self.group();
                self.depth -= 1;
                n
            }
            Tok::Char(c) if c.is_ascii_digit() => {
                self.pos = np;
                let n = MathNode::Number(c.to_string());
                self.combining(n)
            }
            _ => {
                self.depth += 1;
                let n = self.parse_primary();
                self.depth -= 1;
                n
            }
        }
    }

    /// The text of a braced argument read verbatim (`\text`, environment names); `\x` stands for `x`.
    fn raw_arg(&mut self) -> String {
        let mut p = self.pos;
        while p < self.s.len() && is_skippable(self.s[p]) {
            p += 1;
        }
        if p >= self.s.len() {
            self.pos = p;
            return String::new();
        }
        if self.s[p] != '{' {
            if self.s[p] == '\\' && p + 1 < self.s.len() {
                self.pos = p + 2;
                return self.s[p + 1].to_string();
            }
            self.pos = p + 1;
            return self.s[p].to_string();
        }
        p += 1;
        let mut nest = 0usize;
        let mut out = String::new();
        while p < self.s.len() {
            let c = self.s[p];
            match c {
                '\\' => {
                    if p + 1 < self.s.len() {
                        out.push(self.s[p + 1]);
                    }
                    p += 2;
                }
                '{' => {
                    nest += 1;
                    p += 1;
                }
                '}' => {
                    p += 1;
                    if nest == 0 {
                        break;
                    }
                    nest -= 1;
                }
                c => {
                    out.push(c);
                    p += 1;
                }
            }
        }
        self.pos = p.min(self.s.len());
        out
    }

    /// The delimiter after `\left`, `\right` or `\big`; "" for `.` or nothing usable.
    fn read_delim(&mut self) -> String {
        let (t, np) = self.peek();
        match t {
            Tok::End | Tok::Char('}') => String::new(),
            // Only a delimiter is read; any other character stays for the row (`\big-` is a plain minus).
            Tok::Char(c) if !"().[]|/\\<>⟨⟩⌊⌋⌈⌉‖↑↓↕".contains(c) => String::new(),
            Tok::Char(c) => {
                self.pos = np;
                match c {
                    '.' => String::new(),
                    '<' => "⟨".into(),
                    '>' => "⟩".into(),
                    c => c.to_string(),
                }
            }
            Tok::Cmd(c) => {
                let d = match c.as_str() {
                    "{" | "lbrace" => "{",
                    "}" | "rbrace" => "}",
                    "|" | "Vert" | "lVert" | "rVert" => "‖",
                    "vert" | "lvert" | "rvert" | "mid" => "|",
                    "langle" => "⟨",
                    "rangle" => "⟩",
                    "lfloor" => "⌊",
                    "rfloor" => "⌋",
                    "lceil" => "⌈",
                    "rceil" => "⌉",
                    "lbrack" => "[",
                    "rbrack" => "]",
                    "backslash" => "\\",
                    "uparrow" => "↑",
                    "downarrow" => "↓",
                    "updownarrow" => "↕",
                    _ => return String::new(),
                };
                self.pos = np;
                d.into()
            }
        }
    }

    fn command(&mut self, name: &str) -> MathNode {
        use MathNode::*;
        match name {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let num = self.parse_arg();
                let den = self.parse_arg();
                Frac { num: Box::new(num), den: Box::new(den) }
            }
            "binom" | "dbinom" | "tbinom" => {
                let top = self.parse_arg();
                let bottom = self.parse_arg();
                Binom { top: Box::new(top), bottom: Box::new(bottom) }
            }
            "sqrt" => {
                let (t, np) = self.peek();
                let mut index = None;
                if t == Tok::Char('[') && self.depth < MAX_DEPTH {
                    self.pos = np;
                    let v = self.parse_row(Ctx::Bracket);
                    if let (Tok::Char(']'), np2) = self.peek() {
                        self.pos = np2;
                    }
                    if !v.is_empty() {
                        index = Some(row(v));
                    }
                }
                self.sqrt_body(index)
            }
            "left" => {
                let open = self.read_delim();
                if self.depth >= MAX_DEPTH {
                    return if open.is_empty() { Row(Vec::new()) } else { Op(open) };
                }
                let v = self.parse_row(Ctx::Left);
                let mut close = String::new();
                if let (Tok::Cmd(c), np) = self.peek() {
                    if c == "right" {
                        self.pos = np;
                        close = self.read_delim();
                    }
                }
                make_fenced(open, close, row(v))
            }
            "right" | "middle" | "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl"
            | "biggr" | "Biggl" | "Biggr" | "bigm" | "Bigm" => {
                let d = self.read_delim();
                if d.is_empty() {
                    Row(Vec::new())
                } else {
                    Op(d)
                }
            }
            "text" | "textrm" | "textup" | "textnormal" | "mbox" | "hbox" | "textit" | "textbf" | "textsf"
            | "texttt" => Text(self.raw_arg()),
            "operatorname" => {
                let p = self.pos;
                if let (Tok::Char('*'), np) = self.peek() {
                    self.pos = np;
                } else {
                    self.pos = p;
                }
                let t = self.raw_arg();
                let t = t.trim();
                if t.is_empty() {
                    Row(Vec::new())
                } else if t.chars().all(|c| c.is_alphabetic() || c == ' ') {
                    Function(t.to_string())
                } else {
                    // Office Math names a function with letters only, so other text stays upright text.
                    Text(t.to_string())
                }
            }
            "mathbf" => self.style(true, false),
            "mathrm" | "mathup" | "mathsf" | "mathtt" => self.style(false, false),
            "mathit" => self.style(false, true),
            "boldsymbol" | "bm" | "mathbfit" => self.style(true, true),
            "mathbb" | "Bbb" | "mathds" => self.alphabet("bb"),
            "mathcal" | "mathscr" => self.alphabet("cal"),
            "mathfrak" => self.alphabet("frak"),
            "overline" => {
                let b = self.parse_arg();
                Bar { over: true, body: Box::new(b) }
            }
            "underline" => {
                let b = self.parse_arg();
                Bar { over: false, body: Box::new(b) }
            }
            "begin" => {
                let env = self.raw_arg();
                // `\begin` with no name is dropped; the text after it reads as usual.
                if env.trim().is_empty() {
                    return Row(Vec::new());
                }
                self.env(env.trim())
            }
            "end" => {
                self.raw_arg();
                Row(Vec::new())
            }
            "not" => match self.parse_arg() {
                Op(s) => Op(negate(&s)),
                n => n,
            },
            "{" => self.fence("{".into()),
            "}" => Op("}".into()),
            "|" => Op("‖".into()),
            "&" | "%" | "#" | "$" | "_" | "^" | "~" => Op(name.into()),
            "\\" | "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" | "limits" | "nolimits"
            | "nonumber" | "notag" => Row(Vec::new()),
            "" => Op("\\".into()),
            _ => {
                if let Some(c) = symbol_char(name) {
                    char_node(c)
                } else if FUNCS.contains(&name) {
                    Function(name.into())
                } else if name == "bmod" {
                    Function("mod".into())
                } else if let Some(mu) = space_cmd(name) {
                    Space(mu)
                } else if let Some(a) = accent_cmd(name) {
                    let b = self.parse_arg();
                    Accent { accent: a, body: Box::new(b) }
                } else if name.chars().count() == 1 && name.chars().all(is_combining) {
                    // `\` before a combining mark is a backslash with that mark (as `\̸` reads back from a run).
                    self.pos -= 1;
                    Op("\\".into())
                } else {
                    Error(name.into())
                }
            }
        }
    }

    fn style(&mut self, bold: bool, italic: bool) -> MathNode {
        let b = self.parse_arg();
        // Office Math keeps a style on its text runs only, so a style over no text is dropped here too.
        if !has_text(&b, 0) {
            return b;
        }
        MathNode::Style { bold, italic, body: Box::new(b) }
    }

    fn alphabet(&mut self, font: &str) -> MathNode {
        fn map(n: MathNode, font: &str) -> MathNode {
            match n {
                MathNode::Ident(s) => {
                    let mut cs = s.chars();
                    if let (Some(c), None) = (cs.next(), cs.next()) {
                        if let Some(m) = map_alphabet(c, font) {
                            return MathNode::Ident(m.to_string());
                        }
                    }
                    MathNode::Ident(s)
                }
                MathNode::Row(v) => MathNode::Row(v.into_iter().map(|n| map(n, font)).collect()),
                n => n,
            }
        }
        let b = self.parse_arg();
        map(b, font)
    }

    fn env(&mut self, name: &str) -> MathNode {
        let (kind, cases, known) = match name {
            "matrix" | "smallmatrix" | "array" | "aligned" | "align" | "align*" | "gathered" | "gather"
            | "gather*" | "split" | "eqnarray" | "eqnarray*" | "alignedat" => (MatrixKind::Plain, false, true),
            "pmatrix" => (MatrixKind::Paren, false, true),
            "bmatrix" => (MatrixKind::Bracket, false, true),
            "Bmatrix" => (MatrixKind::Brace, false, true),
            "vmatrix" => (MatrixKind::VBar, false, true),
            "Vmatrix" => (MatrixKind::DoubleBar, false, true),
            "cases" => (MatrixKind::Plain, true, true),
            _ => (MatrixKind::Plain, false, false),
        };
        if name == "array" || name == "alignedat" {
            if let (Tok::Char('{'), _) = self.peek() {
                self.raw_arg();
            }
        }
        if self.depth >= MAX_DEPTH {
            return MathNode::Row(Vec::new());
        }
        let mut rows: Vec<Vec<MathNode>> = Vec::new();
        let mut cur: Vec<MathNode> = Vec::new();
        loop {
            let v = self.parse_row(Ctx::Cell);
            cur.push(row(v));
            let (t, np) = self.peek();
            match &t {
                Tok::Char('&') => self.pos = np,
                Tok::Cmd(c) if c == "\\" => {
                    self.pos = np;
                    rows.push(std::mem::take(&mut cur));
                }
                Tok::Cmd(c) if c == "end" => {
                    self.pos = np;
                    self.raw_arg();
                    break;
                }
                _ => break,
            }
        }
        rows.push(cur);
        if rows.len() > 1 && rows.last().is_some_and(|r| r.len() == 1 && r[0] == MathNode::Row(Vec::new())) {
            rows.pop();
        }
        let cols = rows.iter().map(Vec::len).max().unwrap_or(1);
        for r in &mut rows {
            r.resize(cols, MathNode::Row(Vec::new()));
        }
        let m = MathNode::Matrix { kind, rows };
        if cases {
            MathNode::Fenced { open: "{".into(), close: String::new(), body: Box::new(m) }
        } else if !known {
            MathNode::Row(vec![MathNode::Error(format!("begin{{{name}}}")), m])
        } else {
            m
        }
    }
}

/// Tracks the scripts of one atom: `x_1^2` fills one node, a second `^` nests, primes merge with a following `^`.
#[derive(Default)]
struct ScriptState {
    own: bool,
    prime: bool,
    chain: usize,
}

impl ScriptState {
    fn attach(&mut self, base: MathNode, is_sup: bool, arg: MathNode, is_prime: bool) -> MathNode {
        if self.own {
            if let MathNode::Scripts { base: b, mut sub, mut sup } = base {
                let full = if is_sup { sup.is_some() } else { sub.is_some() };
                if !full {
                    if is_sup {
                        sup = Some(Box::new(arg));
                        self.prime = is_prime;
                    } else {
                        sub = Some(Box::new(arg));
                    }
                    return MathNode::Scripts { base: b, sub, sup };
                }
                if (is_sup && self.prime) || self.chain >= 3 {
                    if is_sup {
                        sup = Some(Box::new(match sup {
                            Some(s) => concat(*s, arg),
                            None => arg,
                        }));
                        self.prime = self.prime && is_prime;
                    } else {
                        sub = Some(Box::new(match sub {
                            Some(s) => concat(*s, arg),
                            None => arg,
                        }));
                    }
                    return MathNode::Scripts { base: b, sub, sup };
                }
                self.chain += 1;
                self.prime = is_sup && is_prime;
                let inner = MathNode::Scripts { base: b, sub, sup };
                return wrap_script(inner, is_sup, arg);
            }
            unreachable_base(base, is_sup, arg)
        } else {
            self.own = true;
            self.prime = is_sup && is_prime;
            wrap_script(base, is_sup, arg)
        }
    }
}

fn wrap_script(base: MathNode, is_sup: bool, arg: MathNode) -> MathNode {
    let arg = Some(Box::new(arg));
    if is_sup {
        MathNode::Scripts { base: Box::new(base), sub: None, sup: arg }
    } else {
        MathNode::Scripts { base: Box::new(base), sub: arg, sup: None }
    }
}

// `own` is only set after building a Scripts node, so this is never reached; it keeps the function total.
fn unreachable_base(base: MathNode, is_sup: bool, arg: MathNode) -> MathNode {
    wrap_script(base, is_sup, arg)
}

// ---------------------------------------------------------------------------------------------------------------
// Atom classes and spacing (TeX rules)
// ---------------------------------------------------------------------------------------------------------------

fn atom_class(n: &MathNode) -> Option<Cls> {
    use MathNode::*;
    match n {
        Row(v) => (!v.is_empty()).then_some(Cls::Ord),
        Space(_) => None,
        Op(s) => Some(op_class(s)),
        LargeOp(_) | Function(_) => Some(Cls::Op),
        Scripts { base, .. } => Some(atom_class(base).unwrap_or(Cls::Ord)),
        Frac { .. } | Binom { .. } | Fenced { .. } => Some(Cls::Inner),
        Matrix { kind, .. } => Some(if *kind == MatrixKind::Plain { Cls::Ord } else { Cls::Inner }),
        Style { body, .. } => match &**body {
            Row(_) => Some(Cls::Ord),
            b => atom_class(b),
        },
        _ => Some(Cls::Ord),
    }
}

/// Classes of a row's items after TeX's binary-to-ordinary rules (`-x`, `a = -b`).
fn classes(items: &[MathNode]) -> Vec<Option<Cls>> {
    let mut out: Vec<Option<Cls>> = items.iter().map(atom_class).collect();
    let mut prev: Option<usize> = None;
    for i in 0..out.len() {
        let Some(c) = out[i] else { continue };
        if c == Cls::Bin {
            let pc = prev.and_then(|p| out[p]);
            if matches!(pc, None | Some(Cls::Bin | Cls::Op | Cls::Rel | Cls::Open | Cls::Punct)) {
                out[i] = Some(Cls::Ord);
            }
        } else if matches!(c, Cls::Rel | Cls::Close | Cls::Punct) {
            if let Some(p) = prev {
                if out[p] == Some(Cls::Bin) {
                    out[p] = Some(Cls::Ord);
                }
            }
        }
        prev = Some(i);
    }
    if let Some(p) = prev {
        if out[p] == Some(Cls::Bin) {
            out[p] = Some(Cls::Ord);
        }
    }
    out
}

/// TeX's inter-atom spacing: 1 thin, 2 medium, 3 thick; +10 means "not in script styles".
const SPACING: [[u8; 8]; 8] = [
    [0, 1, 12, 13, 0, 0, 0, 11],
    [1, 1, 0, 13, 0, 0, 0, 11],
    [12, 12, 0, 0, 12, 0, 0, 12],
    [13, 13, 0, 0, 13, 0, 0, 13],
    [0, 0, 0, 0, 0, 0, 0, 0],
    [0, 1, 12, 13, 0, 0, 0, 11],
    [11, 11, 0, 11, 11, 11, 11, 11],
    [11, 1, 12, 13, 11, 0, 11, 11],
];

fn gap_mu(p: Cls, c: Cls, script: bool) -> f32 {
    let v = SPACING[p as usize][c as usize];
    if v >= 10 && script {
        return 0.0;
    }
    match v % 10 {
        1 => 3.0,
        2 => 4.0,
        3 => 5.0,
        _ => 0.0,
    }
}

fn is_nary(n: &MathNode) -> bool {
    match n {
        MathNode::LargeOp(_) => true,
        MathNode::Scripts { base, .. } => matches!(**base, MathNode::LargeOp(_)),
        _ => false,
    }
}

fn is_func(n: &MathNode) -> bool {
    match n {
        MathNode::Function(_) => true,
        MathNode::Scripts { base, .. } => matches!(**base, MathNode::Function(_)),
        _ => false,
    }
}

/// Can this node be the argument of a function ("sin x", "sin(x)")?
fn is_arg(n: &MathNode) -> bool {
    match n {
        MathNode::Op(s) => !matches!(op_class(s), Cls::Bin | Cls::Rel | Cls::Punct | Cls::Close),
        MathNode::Space(_) => false,
        MathNode::Row(v) => !v.is_empty(),
        n => !is_nary(n) && !is_func(n),
    }
}

fn is_rel(n: &MathNode) -> bool {
    matches!(n, MathNode::Op(s) if op_class(s) == Cls::Rel)
}

/// Items after a function name that form its argument: further function names (up to a few) and one argument.
fn unit_len(items: &[MathNode], k: usize) -> usize {
    let mut j = k;
    let mut funcs = 0;
    while j < items.len() && is_func(&items[j]) && funcs < 8 {
        j += 1;
        funcs += 1;
    }
    if j < items.len() && is_arg(&items[j]) {
        j += 1;
    }
    j - k
}

fn default_italic(s: &str) -> bool {
    let mut cs = s.chars();
    match (cs.next(), cs.next()) {
        (Some(c), None) => {
            c.is_ascii_alphabetic() || matches!(c, 'α'..='ω' | 'ϑ' | 'ϕ' | 'ϖ' | 'ϵ' | 'ϱ' | 'ϰ' | 'ı' | 'ȷ')
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------------------------------------------

fn char_em(c: char) -> f32 {
    match c {
        '0'..='9' => 0.5,
        'i' | 'j' | 'l' => 0.28,
        'f' | 't' | 'r' => 0.36,
        'm' => 0.83,
        'w' => 0.72,
        'a'..='z' => 0.5,
        'I' => 0.36,
        'J' => 0.5,
        'M' => 0.9,
        'W' => 0.98,
        'A'..='Z' => 0.68,
        'α'..='ω' | 'ϑ' | 'ϕ' | 'ϖ' | 'ϵ' | 'ϱ' => 0.56,
        'Α'..='Ω' => 0.68,
        '→' | '←' | '↔' | '⇒' | '⇐' | '⇔' | '↦' => 1.0,
        '⟶' | '⟹' | '⟺' | '⟵' | '⟸' => 1.6,
        '⋅' | '·' | ',' | '.' | ';' | ':' | '!' | '\'' | '′' | '|' => 0.28,
        '∗' => 0.5,
        '(' | ')' | '[' | ']' | '⟨' | '⟩' | '⌊' | '⌋' | '⌈' | '⌉' => 0.39,
        '{' | '}' | '/' | '\\' | '‖' => 0.5,
        '∞' => 1.0,
        '…' | '⋯' => 1.17,
        '∂' | '∀' | '∃' => 0.56,
        '∇' => 0.83,
        '∑' | '∏' | '∐' | '⋃' | '⋂' | '⨁' | '⨂' | '⨀' | '⋀' | '⋁' | '⨄' => 0.95,
        '∫' | '∮' => 0.55,
        '∬' | '∯' => 0.9,
        '∭' | '∰' => 1.2,
        ' ' => 0.25,
        c if is_combining(c) => 0.0,
        c if BIN_CHARS.contains(c) || REL_CHARS.contains(c) => 0.78,
        c if (c as u32) >= 0x2E80 => 1.0,
        _ => 0.6,
    }
}

fn char_vm(c: char) -> (f32, f32) {
    match c {
        '0'..='9' | 'A'..='Z' => (0.68, 0.0),
        'f' => (0.7, 0.2),
        'b' | 'd' | 'h' | 'k' | 'l' | 't' => (0.7, 0.0),
        'i' => (0.66, 0.0),
        'j' => (0.66, 0.2),
        'g' | 'p' | 'q' | 'y' => (0.45, 0.2),
        'a'..='z' => (0.45, 0.0),
        '(' | ')' | '[' | ']' | '{' | '}' | '|' | '‖' | '⟨' | '⟩' | '⌊' | '⌋' | '⌈' | '⌉' => (0.75, 0.25),
        ',' | ';' => (0.12, 0.2),
        '.' | '…' => (0.12, 0.0),
        '⋯' | '·' | '⋅' => (0.3, 0.0),
        'β' | 'ζ' | 'ξ' => (0.7, 0.2),
        'δ' | 'θ' | 'λ' | 'ϑ' => (0.7, 0.0),
        'γ' | 'η' | 'μ' | 'ρ' | 'φ' | 'χ' | 'ψ' | 'ϕ' | 'ς' | 'ϱ' => (0.45, 0.2),
        'α'..='ω' => (0.45, 0.0),
        'Α'..='Ω' => (0.68, 0.0),
        ' ' => (0.0, 0.0),
        c if is_combining(c) => (0.0, 0.0),
        c if BIN_CHARS.contains(c) || REL_CHARS.contains(c) => (0.6, 0.1),
        _ => (0.7, 0.2),
    }
}

/// The built-in measurement: advance widths per character class as a fraction of the size.
pub fn builtin_measure(text: &str, size: f32, _italic: bool, bold: bool) -> f32 {
    let em: f32 = text.chars().map(char_em).sum();
    em * size * if bold { 1.05 } else { 1.0 }
}

/// Lays out with the built-in metrics. `size` is the font size of the equation's main text.
pub fn layout(node: &MathNode, size: f32) -> MathLayout {
    layout_with(node, size, &builtin_measure)
}

/// Lays out with the caller's text measurement: `measure(text, size, italic, bold)` returns the advance width.
pub fn layout_with(node: &MathNode, size: f32, measure: &dyn Fn(&str, f32, bool, bool) -> f32) -> MathLayout {
    let base = if size.is_finite() && size > 0.0 { size.clamp(0.01, 1.0e5) } else { 12.0 };
    let mut l = Lay { base, measure, warnings: Vec::new() };
    let b = l.lay(node, St { lvl: 0, bold: None, italic: None });
    MathLayout { width: b.w.max(0.0), ascent: b.a.max(0.0), descent: b.d.max(0.0), items: b.items, warnings: l.warnings }
}

#[derive(Default)]
struct Bx {
    w: f32,
    a: f32,
    d: f32,
    items: Vec<MathItem>,
}

fn shift(it: &mut MathItem, dx: f32, dy: f32) {
    match it {
        MathItem::Glyph { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
        MathItem::Line { x1, y1, x2, y2, .. } => {
            *x1 += dx;
            *x2 += dx;
            *y1 += dy;
            *y2 += dy;
        }
        MathItem::Radical { points, .. } | MathItem::Polyline { points, .. } => {
            for p in points {
                p.x += dx;
                p.y += dy;
            }
        }
    }
}

impl Bx {
    /// Places `b` with its origin at (dx, dy); grows ascent and descent (width is set by the caller).
    fn put(&mut self, mut b: Bx, dx: f32, dy: f32) {
        if b.items.is_empty() && b.a == 0.0 && b.d == 0.0 {
            return;
        }
        for it in &mut b.items {
            shift(it, dx, dy);
        }
        self.items.append(&mut b.items);
        self.a = self.a.max(b.a - dy);
        self.d = self.d.max(b.d + dy);
    }
}

fn pt(x: f32, y: f32) -> MathPoint {
    MathPoint { x, y }
}

#[derive(Clone, Copy)]
struct St {
    /// 0 display, 1 text, 2 script, 3 script-script.
    lvl: u8,
    bold: Option<bool>,
    italic: Option<bool>,
}

impl St {
    fn script(self) -> St {
        St { lvl: if self.lvl < 2 { 2 } else { 3 }, ..self }
    }
    fn frac_part(self) -> St {
        St { lvl: match self.lvl { 0 => 1, 1 => 2, _ => 3 }, ..self }
    }
    fn is_script(self) -> bool {
        self.lvl >= 2
    }
}

struct Lay<'a> {
    base: f32,
    measure: &'a dyn Fn(&str, f32, bool, bool) -> f32,
    warnings: Vec<String>,
}

impl Lay<'_> {
    fn size(&self, st: St) -> f32 {
        self.base * [1.0, 1.0, 0.7, 0.5][st.lvl as usize]
    }

    fn width(&self, text: &str, size: f32, italic: bool, bold: bool) -> f32 {
        let w = (self.measure)(text, size, italic, bold);
        if w.is_finite() && w >= 0.0 {
            w
        } else {
            builtin_measure(text, size, italic, bold)
        }
    }

    fn glyph(&self, text: &str, size: f32, italic: bool, bold: bool, error: bool) -> Bx {
        if text.is_empty() {
            return Bx::default();
        }
        let (mut a, mut d) = (0.0f32, 0.0f32);
        for c in text.chars() {
            let (ca, cd) = char_vm(c);
            a = a.max(ca);
            d = d.max(cd);
        }
        Bx {
            w: self.width(text, size, italic, bold),
            a: a * size,
            d: d * size,
            items: vec![MathItem::Glyph { x: 0.0, y: 0.0, text: text.into(), size, italic, bold, error }],
        }
    }

    fn lay(&mut self, n: &MathNode, st: St) -> Bx {
        use MathNode::*;
        let s = self.size(st);
        let bold = st.bold.unwrap_or(false);
        match n {
            Row(v) => self.row(v, st),
            Number(t) => self.glyph(t, s, st.italic == Some(true), bold, false),
            Ident(t) => self.glyph(t, s, st.italic.unwrap_or_else(|| default_italic(t)), bold, false),
            Op(t) => self.glyph(t, s, false, bold, false),
            LargeOp(t) => self.big_op(t, st),
            Function(f) => self.glyph(func_display(f), s, false, bold, false),
            Text(t) => self.glyph(t, s, false, bold, false),
            Space(mu) => Bx { w: *mu as f32 * s / 18.0, ..Bx::default() },
            Error(name) => {
                let w = format!("unknown command \\{name}");
                if !self.warnings.contains(&w) {
                    self.warnings.push(w);
                }
                self.glyph(&format!("\\{name}"), s, false, false, true)
            }
            Frac { num, den } => self.frac(num, den, st, true),
            Binom { top, bottom } => {
                let inner = self.frac(top, bottom, st, false);
                self.fence_box("(", ")", inner, st)
            }
            Sqrt { index, body } => self.sqrt(index.as_deref(), body, st),
            Scripts { base, sub, sup } => self.scripts(base, sub.as_deref(), sup.as_deref(), st),
            Fenced { open, close, body } => {
                let b = self.lay(body, st);
                self.fence_box(open, close, b, st)
            }
            Accent { accent, body } => self.accent(*accent, body, st),
            Bar { over, body } => {
                let mut b = self.lay(body, st);
                let th = 0.05 * s;
                if *over {
                    let y = -(b.a.max(0.45 * s) + 0.15 * s);
                    b.items.push(MathItem::Line { x1: 0.0, y1: y, x2: b.w, y2: y, width: th });
                    b.a = -y + th;
                } else {
                    let y = b.d.max(0.0) + 0.12 * s;
                    b.items.push(MathItem::Line { x1: 0.0, y1: y, x2: b.w, y2: y, width: th });
                    b.d = y + th;
                }
                b
            }
            Style { bold, italic, body } => {
                self.lay(body, St { bold: Some(*bold), italic: Some(*italic), ..st })
            }
            Matrix { kind, rows } => self.matrix(*kind, rows, st),
        }
    }

    fn row(&mut self, items: &[MathNode], st: St) -> Bx {
        let cls = classes(items);
        let mu = self.size(st) / 18.0;
        let mut out = Bx::default();
        let mut x = 0.0f32;
        let mut prev: Option<Cls> = None;
        for (i, it) in items.iter().enumerate() {
            if let Some(c) = cls[i] {
                if let Some(p) = prev {
                    x += gap_mu(p, c, st.is_script()) * mu;
                }
                prev = Some(c);
            }
            let b = self.lay(it, st);
            let w = b.w;
            out.put(b, x, 0.0);
            x += w;
        }
        out.w = x.max(0.0);
        out
    }

    fn big_op(&mut self, op: &str, st: St) -> Bx {
        let s = self.size(st);
        let f = s * if st.lvl == 0 { 1.4 } else { 1.1 };
        let (ga, gd) = if is_integral(op) { (0.85, 0.35) } else { (0.75, 0.25) };
        let y = 0.25 * (f - s) + (ga - gd - 0.5) * 0.0;
        let bold = st.bold.unwrap_or(false);
        Bx {
            w: self.width(op, f, false, bold),
            a: ga * f - y,
            d: gd * f + y,
            items: vec![MathItem::Glyph { x: 0.0, y, text: op.into(), size: f, italic: false, bold, error: false }],
        }
    }

    fn frac(&mut self, num: &MathNode, den: &MathNode, st: St, bar: bool) -> Bx {
        let s = self.size(st);
        let axis = 0.25 * s;
        let th = 0.05 * s;
        let ps = st.frac_part();
        let n = self.lay(num, ps);
        let d = self.lay(den, ps);
        let disp = st.lvl == 0;
        let (mut u, mut v) = if disp { (0.68 * s, 0.69 * s) } else { (0.40 * s, 0.35 * s) };
        let phi = if bar { if disp { 3.0 * th } else { th } } else if disp { 7.0 * th } else { 3.0 * th };
        let gap_num = (u - n.d) - (axis + th / 2.0);
        if gap_num < phi {
            u += phi - gap_num;
        }
        let gap_den = (v - d.a) - (th / 2.0 - axis);
        if gap_den < phi {
            v += phi - gap_den;
        }
        let pad = 0.12 * s;
        let w = n.w.max(d.w) + 2.0 * pad;
        let mut out = Bx { w, a: axis + th, d: 0.0, items: Vec::new() };
        let (nw, dw) = (n.w, d.w);
        let (na, dd) = (n.a, d.d);
        out.put(n, (w - nw) / 2.0, -u);
        out.put(d, (w - dw) / 2.0, v);
        if bar {
            out.items.push(MathItem::Line { x1: 0.5 * pad, y1: -axis, x2: w - 0.5 * pad, y2: -axis, width: th });
        }
        out.a = out.a.max(u + na);
        out.d = out.d.max(v + dd);
        out
    }

    fn sqrt(&mut self, index: Option<&MathNode>, body: &MathNode, st: St) -> Bx {
        let s = self.size(st);
        let th = 0.05 * s;
        let b = self.lay(body, st);
        let gap = if st.lvl == 0 { 0.16 * s } else { 0.1 * s };
        let top = -(b.a.max(0.5 * s) + gap + th / 2.0);
        let bottom = b.d.max(0.0) + 0.08 * s;
        let h = bottom - top;
        let sw = (0.5 * s + 0.08 * h).min(1.2 * s);
        let y_t = top + 0.6 * h;
        let mut shift_x = 0.0f32;
        let mut ib = None;
        if let Some(i) = index {
            let ist = St { lvl: 3, ..st };
            let ix = self.lay(i, ist);
            let room = 0.55 * sw;
            if ix.w > room {
                shift_x = ix.w - room;
            }
            ib = Some(ix);
        }
        let mut out = Bx::default();
        let x0 = shift_x;
        let bw = b.w;
        out.put(b, x0 + sw + 0.05 * s, 0.0);
        let points = vec![
            pt(x0, y_t + 0.06 * s),
            pt(x0 + 0.18 * sw, y_t),
            pt(x0 + 0.45 * sw, bottom),
            pt(x0 + sw, top),
            pt(x0 + sw + bw + 0.1 * s, top),
        ];
        out.items.push(MathItem::Radical { points, width: th });
        out.a = out.a.max(-top + th);
        out.d = out.d.max(bottom + th / 2.0);
        if let Some(ix) = ib {
            let iw = ix.w;
            let id = ix.d;
            let x = (x0 + 0.55 * sw - iw).max(0.0);
            out.put(ix, x, y_t - 0.08 * s - id);
        }
        out.w = x0 + sw + bw + 0.15 * s;
        out
    }

    fn scripts(&mut self, base: &MathNode, sub: Option<&MathNode>, sup: Option<&MathNode>, st: St) -> Bx {
        let s = self.size(st);
        let ss = st.script();
        let ssz = self.size(ss);
        let limits = st.lvl == 0
            && match base {
                MathNode::LargeOp(o) => !is_integral(o),
                MathNode::Function(f) => limit_style(f),
                _ => false,
            };
        let b = self.lay(base, st);
        let sb = sub.map(|n| self.lay(n, ss));
        let sp = sup.map(|n| self.lay(n, ss));
        let mut out = Bx::default();
        if limits {
            let gap = 0.12 * s;
            let w = b.w.max(sb.as_ref().map_or(0.0, |x| x.w)).max(sp.as_ref().map_or(0.0, |x| x.w));
            let (ba, bd, bw) = (b.a, b.d, b.w);
            out.put(b, (w - bw) / 2.0, 0.0);
            out.a = out.a.max(ba);
            out.d = out.d.max(bd);
            if let Some(p) = sp {
                let y = -(ba + gap + p.d);
                let pw = p.w;
                out.put(p, (w - pw) / 2.0, y);
            }
            if let Some(q) = sb {
                let y = bd + gap + q.a;
                let qw = q.w;
                out.put(q, (w - qw) / 2.0, y);
            }
            out.w = w;
            return out;
        }
        let th = 0.05 * s;
        let mut u = match st.lvl {
            0 => 0.41 * s,
            1 => 0.36 * s,
            _ => 0.29 * s,
        };
        u = u.max(b.a - 0.39 * ssz);
        if let Some(p) = &sp {
            u = u.max(p.d + 0.11 * s);
        }
        let mut v = if sp.is_some() { 0.25 * s } else { 0.15 * s };
        v = v.max(b.d + 0.05 * ssz);
        if let Some(q) = &sb {
            v = v.max(q.a - 0.36 * s);
        }
        if let (Some(p), Some(q)) = (&sp, &sb) {
            let gap = (v - q.a) - (p.d - u);
            if gap < 4.0 * th {
                v += 4.0 * th - gap;
            }
        }
        let integral = matches!(base, MathNode::LargeOp(o) if is_integral(o));
        let italic_base = matches!(base, MathNode::Ident(t) if default_italic(t));
        let kern = if integral { 0.12 * s } else if italic_base { 0.04 * s } else { 0.0 };
        let sub_kern = if integral { -0.08 * s } else { 0.0 };
        let (ba, bd, bw) = (b.a, b.d, b.w);
        out.put(b, 0.0, 0.0);
        out.a = out.a.max(ba);
        out.d = out.d.max(bd);
        let mut extra = 0.0f32;
        if let Some(p) = sp {
            extra = extra.max(p.w + kern);
            out.put(p, bw + kern, -u);
        }
        if let Some(q) = sb {
            extra = extra.max(q.w + sub_kern);
            out.put(q, bw + sub_kern, v);
        }
        out.w = bw + extra.max(0.0) + 0.05 * s;
        out
    }

    fn fence_box(&mut self, open: &str, close: &str, body: Bx, st: St) -> Bx {
        let s = self.size(st);
        let axis = 0.25 * s;
        let half = (body.a - axis).max(body.d + axis);
        let target = (2.0 * half * 0.9).max(2.0 * half - 0.5 * s);
        let l = self.delim(open, target, st, true);
        let r = self.delim(close, target, st, false);
        let mut out = Bx::default();
        let (lw, bw, rw) = (l.w, body.w, r.w);
        out.put(l, 0.0, 0.0);
        out.put(body, lw, 0.0);
        out.put(r, lw + bw, 0.0);
        out.w = lw + bw + rw;
        out
    }

    fn delim(&mut self, d: &str, target: f32, st: St, left: bool) -> Bx {
        let s = self.size(st);
        if d.is_empty() {
            return Bx { w: 0.12 * s, ..Bx::default() };
        }
        let bold = st.bold.unwrap_or(false);
        if target <= 1.2 * s {
            return self.glyph(d, s, false, bold, false);
        }
        let axis = 0.25 * s;
        let h = target;
        let top = -axis - h / 2.0;
        let bot = -axis + h / 2.0;
        let mid = -axis;
        let lw = (0.05 * s + 0.01 * h).min(0.1 * s);
        let pad = 0.1 * s;
        let mut items = Vec::new();
        let w;
        let mirror = |pts: Vec<MathPoint>, w: f32| -> Vec<MathPoint> { pts.into_iter().map(|p| pt(w - p.x, p.y)).collect() };
        let _ = left;
        match d {
            "(" | ")" => {
                w = (0.35 * s + 0.05 * h).min(0.8 * s);
                let n = 16;
                let mut pts = Vec::with_capacity(n + 1);
                for i in 0..=n {
                    let t = i as f32 / n as f32;
                    let x = pad + (w - 2.0 * pad) * (1.0 - (std::f32::consts::PI * t).sin());
                    pts.push(pt(x, top + t * h));
                }
                let pts = if d == ")" { mirror(pts, w) } else { pts };
                items.push(MathItem::Polyline { points: pts, width: lw });
            }
            "[" | "]" | "⌊" | "⌋" | "⌈" | "⌉" => {
                w = 0.42 * s;
                let (x0, x1) = (pad + lw / 2.0, w - pad);
                let pts = match d {
                    "[" | "]" => vec![pt(x1, top), pt(x0, top), pt(x0, bot), pt(x1, bot)],
                    "⌊" | "⌋" => vec![pt(x0, top), pt(x0, bot), pt(x1, bot)],
                    _ => vec![pt(x0, bot), pt(x0, top), pt(x1, top)],
                };
                let pts = if matches!(d, "]" | "⌋" | "⌉") { mirror(pts, w) } else { pts };
                items.push(MathItem::Polyline { points: pts, width: lw });
            }
            "{" | "}" => {
                w = (0.45 * s + 0.03 * h).min(0.8 * s);
                let xm = w / 2.0;
                let c = (0.12 * h).min(0.4 * s);
                let pts = vec![
                    pt(w - pad, top),
                    pt(xm + 0.05 * w, top + 0.3 * c),
                    pt(xm, top + c),
                    pt(xm, mid - c),
                    pt(xm - 0.05 * w, mid - 0.3 * c),
                    pt(pad, mid),
                    pt(xm - 0.05 * w, mid + 0.3 * c),
                    pt(xm, mid + c),
                    pt(xm, bot - c),
                    pt(xm + 0.05 * w, bot - 0.3 * c),
                    pt(w - pad, bot),
                ];
                let pts = if d == "}" { mirror(pts, w) } else { pts };
                items.push(MathItem::Polyline { points: pts, width: lw });
            }
            "|" => {
                w = 0.3 * s;
                items.push(MathItem::Line { x1: w / 2.0, y1: top, x2: w / 2.0, y2: bot, width: lw });
            }
            "‖" => {
                w = 0.5 * s;
                for x in [w / 2.0 - 0.08 * s, w / 2.0 + 0.08 * s] {
                    items.push(MathItem::Line { x1: x, y1: top, x2: x, y2: bot, width: lw });
                }
            }
            "⟨" | "⟩" => {
                w = (0.35 * s + 0.05 * h).min(0.7 * s);
                let pts = vec![pt(w - pad, top), pt(pad, mid), pt(w - pad, bot)];
                let pts = if d == "⟩" { mirror(pts, w) } else { pts };
                items.push(MathItem::Polyline { points: pts, width: lw });
            }
            _ => {
                // Unknown delimiter: the glyph scaled to the height, centred on the axis.
                w = self.width(d, h, false, bold);
                items.push(MathItem::Glyph {
                    x: 0.0,
                    y: -axis + 0.25 * h,
                    text: d.into(),
                    size: h,
                    italic: false,
                    bold,
                    error: false,
                });
            }
        }
        Bx { w, a: axis + h / 2.0, d: (h / 2.0 - axis).max(0.0), items }
    }

    fn accent(&mut self, accent: char, body: &MathNode, st: St) -> Bx {
        let s = self.size(st);
        let mut b = self.lay(body, st);
        let single = matches!(body, MathNode::Ident(t) if default_italic(t) && st.italic != Some(false));
        let skew = if single { 0.08 * s } else { 0.0 };
        let top = -(b.a.max(0.45 * s));
        let cx = b.w / 2.0 + skew;
        let th = 0.05 * s;
        let hw = (b.w / 2.0 * 0.9).max(0.2 * s);
        match accent {
            '\u{305}' | '\u{304}' => {
                let y = top - 0.12 * s;
                b.items.push(MathItem::Line { x1: cx - hw, y1: y, x2: cx + hw, y2: y, width: th });
            }
            '\u{20D7}' => {
                let y = top - 0.18 * s;
                let hw = (b.w / 2.0 - 0.02 * s).max(0.22 * s);
                b.items.push(MathItem::Line { x1: cx - hw, y1: y, x2: cx + hw, y2: y, width: th });
                b.items.push(MathItem::Polyline {
                    points: vec![pt(cx + hw - 0.12 * s, y - 0.08 * s), pt(cx + hw, y), pt(cx + hw - 0.12 * s, y + 0.08 * s)],
                    width: th,
                });
            }
            '\u{302}' | '\u{30C}' => {
                let (yb, yt) = (top - 0.08 * s, top - 0.28 * s);
                let pts = if accent == '\u{302}' {
                    vec![pt(cx - hw, yb), pt(cx, yt), pt(cx + hw, yb)]
                } else {
                    vec![pt(cx - hw, yt), pt(cx, yb), pt(cx + hw, yt)]
                };
                b.items.push(MathItem::Polyline { points: pts, width: th });
            }
            c => {
                let t = accent_spacing(c);
                let g = self.glyph(&t, s, false, false, false);
                let gw = g.w;
                let mut items = g.items;
                for it in &mut items {
                    shift(it, cx - gw / 2.0, top + 0.5 * s);
                }
                b.items.extend(items);
            }
        }
        b.a = b.a.max(-top + 0.32 * s);
        b
    }

    fn matrix(&mut self, kind: MatrixKind, rows: &[Vec<MathNode>], st: St) -> Bx {
        let s = self.size(st);
        let axis = 0.25 * s;
        let cst = if st.lvl == 0 { St { lvl: 1, ..st } } else { st };
        let cs = self.size(cst);
        let ncol = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut cells: Vec<Vec<Bx>> = Vec::with_capacity(rows.len());
        for r in rows {
            cells.push(r.iter().map(|c| self.lay(c, cst)).collect());
        }
        let mut colw = vec![0.0f32; ncol];
        let mut ra = Vec::with_capacity(rows.len());
        let mut rd = Vec::with_capacity(rows.len());
        for r in &cells {
            let mut a = 0.7 * cs;
            let mut d = 0.3 * cs;
            for (j, c) in r.iter().enumerate() {
                colw[j] = colw[j].max(c.w);
                a = a.max(c.a);
                d = d.max(c.d);
            }
            ra.push(a);
            rd.push(d);
        }
        let rowgap = 0.25 * s;
        let colgap = 0.8 * s;
        let n = cells.len();
        let hsum: f32 = ra.iter().zip(&rd).map(|(a, d)| a + d).sum::<f32>() + rowgap * n.saturating_sub(1) as f32;
        let wsum: f32 = colw.iter().sum::<f32>() + colgap * ncol.saturating_sub(1) as f32;
        let mut inner = Bx { w: wsum, a: 0.0, d: 0.0, items: Vec::new() };
        if n > 0 {
            inner.a = axis + hsum / 2.0;
            inner.d = (hsum / 2.0 - axis).max(0.0);
        }
        let mut y = -axis - hsum / 2.0;
        for (i, r) in cells.into_iter().enumerate() {
            let base = y + ra[i];
            let mut x = 0.0;
            for (j, c) in r.into_iter().enumerate() {
                let cw = c.w;
                inner.put(c, x + (colw[j] - cw) / 2.0, base);
                x += colw[j] + colgap;
            }
            y += ra[i] + rd[i] + rowgap;
        }
        if kind == MatrixKind::Plain {
            return inner;
        }
        let (o, c) = kind.delims();
        let pad = 0.1 * s;
        let mut padded = Bx { w: inner.w + 2.0 * pad, a: inner.a, d: inner.d, items: Vec::new() };
        padded.put(inner, pad, 0.0);
        self.fence_box(o, c, padded, st)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// MathML
// ---------------------------------------------------------------------------------------------------------------

/// Presentation MathML: `<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">…</math>`.
pub fn to_mathml(node: &MathNode) -> String {
    let mut s = format!("<math xmlns=\"{MATHML_NS}\" display=\"block\">");
    ml_items(items_of(node), &mut s);
    s.push_str("</math>");
    s
}

fn ml_items(items: &[MathNode], s: &mut String) {
    for (i, it) in items.iter().enumerate() {
        ml(it, s);
        if is_func(it) && items.get(i + 1).is_some_and(is_arg) {
            s.push_str("<mo>&#x2061;</mo>");
        }
    }
}

fn ml_mrow(n: &MathNode, s: &mut String) {
    s.push_str("<mrow>");
    ml_items(items_of(n), s);
    s.push_str("</mrow>");
}

fn ml_tag(s: &mut String, tag: &str, attrs: &str, text: &str) {
    s.push('<');
    s.push_str(tag);
    s.push_str(attrs);
    s.push('>');
    s.push_str(&xml::esc(text));
    s.push_str("</");
    s.push_str(tag);
    s.push('>');
}

const ML_IDENT_SYMBOLS: &str = "∞∂∇∅ℏℓℵ℘ℜℑ⊤△∠□";

fn ml(n: &MathNode, s: &mut String) {
    use MathNode::*;
    match n {
        Row(v) => {
            s.push_str("<mrow>");
            ml_items(v, s);
            s.push_str("</mrow>");
        }
        Number(t) => ml_tag(s, "mn", "", t),
        Ident(t) => {
            let attrs = if default_italic(t) || t.chars().count() > 1 { "" } else { " mathvariant=\"normal\"" };
            ml_tag(s, "mi", attrs, t)
        }
        Op(t) => {
            if t.chars().next().is_some_and(|c| ML_IDENT_SYMBOLS.contains(c)) {
                ml_tag(s, "mi", "", t)
            } else if matches!(op_class(t), Cls::Open | Cls::Close) {
                ml_tag(s, "mo", " stretchy=\"false\"", t)
            } else {
                ml_tag(s, "mo", "", t)
            }
        }
        LargeOp(t) => {
            let attrs = if is_integral(t) { " largeop=\"true\"" } else { " largeop=\"true\" movablelimits=\"true\"" };
            ml_tag(s, "mo", attrs, t)
        }
        Function(f) => ml_tag(s, "mi", "", func_display(f)),
        Text(t) => ml_tag(s, "mtext", "", t),
        Space(mu) => s.push_str(&format!("<mspace width=\"{:.3}em\"/>", *mu as f32 / 18.0)),
        Error(name) => {
            s.push_str("<merror>");
            ml_tag(s, "mtext", "", &format!("\\{name}"));
            s.push_str("</merror>");
        }
        Frac { num, den } => {
            s.push_str("<mfrac>");
            ml_mrow(num, s);
            ml_mrow(den, s);
            s.push_str("</mfrac>");
        }
        Binom { top, bottom } => {
            s.push_str("<mrow><mo>(</mo><mfrac linethickness=\"0\">");
            ml_mrow(top, s);
            ml_mrow(bottom, s);
            s.push_str("</mfrac><mo>)</mo></mrow>");
        }
        Sqrt { index: None, body } => {
            s.push_str("<msqrt>");
            ml_items(items_of(body), s);
            s.push_str("</msqrt>");
        }
        Sqrt { index: Some(i), body } => {
            s.push_str("<mroot>");
            ml_mrow(body, s);
            ml_mrow(i, s);
            s.push_str("</mroot>");
        }
        Scripts { base, sub, sup } => {
            let under = match &**base {
                LargeOp(o) => !is_integral(o),
                Function(f) => limit_style(f),
                _ => false,
            };
            let tag = match (sub.is_some(), sup.is_some(), under) {
                (true, true, true) => "munderover",
                (true, false, true) => "munder",
                (false, true, true) => "mover",
                (true, true, false) => "msubsup",
                (true, false, false) => "msub",
                (false, true, false) => "msup",
                (false, false, _) => "mrow",
            };
            s.push('<');
            s.push_str(tag);
            s.push('>');
            ml_mrow(base, s);
            if let Some(b) = sub {
                ml_mrow(b, s);
            }
            if let Some(p) = sup {
                ml_mrow(p, s);
            }
            s.push_str("</");
            s.push_str(tag);
            s.push('>');
        }
        Fenced { open, close, body } => {
            s.push_str("<mrow>");
            if !open.is_empty() {
                ml_tag(s, "mo", " fence=\"true\" stretchy=\"true\" form=\"prefix\"", open);
            }
            ml_mrow(body, s);
            if !close.is_empty() {
                ml_tag(s, "mo", " fence=\"true\" stretchy=\"true\" form=\"postfix\"", close);
            }
            s.push_str("</mrow>");
        }
        Accent { accent, body } => {
            s.push_str("<mover accent=\"true\">");
            ml_mrow(body, s);
            ml_tag(s, "mo", "", &accent_spacing(*accent));
            s.push_str("</mover>");
        }
        Bar { over, body } => {
            if *over {
                s.push_str("<mover accent=\"true\">");
                ml_mrow(body, s);
                s.push_str("<mo stretchy=\"true\">‾</mo></mover>");
            } else {
                s.push_str("<munder accentunder=\"true\">");
                ml_mrow(body, s);
                s.push_str("<mo stretchy=\"true\">_</mo></munder>");
            }
        }
        Style { bold, italic, body } => {
            let v = match (bold, italic) {
                (true, false) => "bold",
                (false, false) => "normal",
                (false, true) => "italic",
                (true, true) => "bold-italic",
            };
            s.push_str(&format!("<mstyle mathvariant=\"{v}\">"));
            ml_items(items_of(body), s);
            s.push_str("</mstyle>");
        }
        Matrix { kind, rows } => {
            let (o, c) = kind.delims();
            s.push_str("<mrow>");
            if !o.is_empty() {
                ml_tag(s, "mo", " fence=\"true\"", o);
            }
            s.push_str("<mtable>");
            for r in rows {
                s.push_str("<mtr>");
                for cell in r {
                    s.push_str("<mtd>");
                    ml_items(items_of(cell), s);
                    s.push_str("</mtd>");
                }
                s.push_str("</mtr>");
            }
            s.push_str("</mtable>");
            if !c.is_empty() {
                ml_tag(s, "mo", " fence=\"true\"", c);
            }
            s.push_str("</mrow>");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Office Math (OMML) writer
// ---------------------------------------------------------------------------------------------------------------

/// Office Math: `<m:oMath xmlns:m="…">…</m:oMath>`, for an inline equation in a `w:p`.
pub fn to_omml(node: &MathNode) -> String {
    let mut w = Omml { s: String::new(), nest: 0 };
    w.s.push_str(&format!("<m:oMath xmlns:m=\"{OMML_NS}\">"));
    w.items(items_of(node), None);
    w.s.push_str("</m:oMath>");
    w.s
}

/// A display equation as Word writes it in its own paragraph: `<m:oMathPara><m:oMath>…</m:oMath></m:oMathPara>`.
pub fn to_omml_para(node: &MathNode) -> String {
    let mut w = Omml { s: String::new(), nest: 0 };
    w.s.push_str(&format!("<m:oMathPara xmlns:m=\"{OMML_NS}\"><m:oMath>"));
    w.items(items_of(node), None);
    w.s.push_str("</m:oMath></m:oMathPara>");
    w.s
}

struct Omml {
    s: String,
    nest: usize,
}

fn leaf_text(n: &MathNode) -> Option<&str> {
    match n {
        MathNode::Number(s) | MathNode::Ident(s) | MathNode::Op(s) => Some(s),
        _ => None,
    }
}

fn leaf_concat(n: &MathNode) -> Option<String> {
    items_of(n).iter().map(leaf_text).collect::<Option<Vec<_>>>().map(|v| v.concat())
}

impl Omml {
    fn run(&mut self, text: &str, sty: Option<&str>, nor: bool) {
        if text.is_empty() && !nor {
            return;
        }
        self.s.push_str("<m:r>");
        if nor || sty.is_some() {
            self.s.push_str("<m:rPr>");
            if nor {
                self.s.push_str("<m:nor/>");
            }
            if let Some(st) = sty {
                self.s.push_str(&format!("<m:sty m:val=\"{st}\"/>"));
            }
            self.s.push_str("</m:rPr>");
        }
        if text.chars().any(char::is_whitespace) {
            self.s.push_str("<m:t xml:space=\"preserve\">");
        } else {
            self.s.push_str("<m:t>");
        }
        self.s.push_str(&xml::esc(text));
        self.s.push_str("</m:t></m:r>");
    }

    fn wrap(&mut self, tag: &str, items: &[MathNode], sty: Option<&'static str>) {
        self.s.push_str("<m:");
        self.s.push_str(tag);
        self.s.push('>');
        self.items(items, sty);
        self.s.push_str("</m:");
        self.s.push_str(tag);
        self.s.push('>');
    }

    fn wrap_opt(&mut self, tag: &str, n: Option<&MathNode>, sty: Option<&'static str>) {
        match n {
            Some(n) => self.wrap(tag, items_of(n), sty),
            None => self.s.push_str(&format!("<m:{tag}/>")),
        }
    }

    fn val(&mut self, tag: &str, v: &str) {
        self.s.push_str(&format!("<m:{tag} m:val=\"{}\"/>", xml::esc(v)));
    }

    fn items(&mut self, items: &[MathNode], sty: Option<&'static str>) {
        let mut run = String::new();
        let mut last_num = false;
        let mut i = 0;
        while i < items.len() {
            let it = &items[i];
            if let Some(t) = leaf_text(it) {
                if last_num && t.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
                    self.run(&run, sty, false);
                    run.clear();
                }
                run.push_str(t);
                last_num = matches!(it, MathNode::Number(_));
                i += 1;
                continue;
            }
            self.run(&run, sty, false);
            run.clear();
            last_num = false;
            if is_nary(it) && self.nest < 16 {
                let mut j = i + 1;
                while j < items.len() && !is_rel(&items[j]) {
                    j += 1;
                }
                self.nest += 1;
                self.nary(it, &items[i + 1..j], sty);
                self.nest -= 1;
                i = j;
            } else if is_func(it) && self.nest < 16 {
                let k = unit_len(items, i + 1);
                self.nest += 1;
                self.func(it, &items[i + 1..i + 1 + k], sty);
                self.nest -= 1;
                i += 1 + k;
            } else {
                self.node(it, sty);
                i += 1;
            }
        }
        self.run(&run, sty, false);
    }

    fn nary(&mut self, it: &MathNode, body: &[MathNode], sty: Option<&'static str>) {
        let (op, sub, sup) = match it {
            MathNode::Scripts { base, sub, sup } => match &**base {
                MathNode::LargeOp(o) => (o.as_str(), sub.as_deref(), sup.as_deref()),
                _ => ("∫", None, None),
            },
            MathNode::LargeOp(o) => (o.as_str(), None, None),
            _ => ("∫", None, None),
        };
        self.s.push_str("<m:nary><m:naryPr>");
        self.val("chr", op);
        self.val("limLoc", if is_integral(op) { "subSup" } else { "undOvr" });
        if sub.is_none() {
            self.val("subHide", "1");
        }
        if sup.is_none() {
            self.val("supHide", "1");
        }
        self.s.push_str("</m:naryPr>");
        self.wrap_opt("sub", sub, sty);
        self.wrap_opt("sup", sup, sty);
        self.wrap("e", body, sty);
        self.s.push_str("</m:nary>");
    }

    fn func(&mut self, it: &MathNode, arg: &[MathNode], sty: Option<&'static str>) {
        self.s.push_str("<m:func><m:fName>");
        match it {
            MathNode::Function(f) => self.run(func_display(f), Some("p"), false),
            MathNode::Scripts { base, sub, sup } => {
                let name = match &**base {
                    MathNode::Function(f) => f.as_str(),
                    _ => "",
                };
                let (sub, sup) = (sub.as_deref(), sup.as_deref());
                if limit_style(name) {
                    match (sub, sup) {
                        (Some(a), None) => self.lim_low(name, a, sty),
                        (None, Some(b)) => {
                            self.s.push_str("<m:limUpp><m:e>");
                            self.run(func_display(name), Some("p"), false);
                            self.s.push_str("</m:e>");
                            self.wrap("lim", items_of(b), sty);
                            self.s.push_str("</m:limUpp>");
                        }
                        (Some(a), Some(b)) => {
                            self.s.push_str("<m:limUpp><m:e>");
                            self.lim_low(name, a, sty);
                            self.s.push_str("</m:e>");
                            self.wrap("lim", items_of(b), sty);
                            self.s.push_str("</m:limUpp>");
                        }
                        (None, None) => self.run(func_display(name), Some("p"), false),
                    }
                } else {
                    let tag = match (sub.is_some(), sup.is_some()) {
                        (true, true) => "sSubSup",
                        (true, false) => "sSub",
                        _ => "sSup",
                    };
                    self.s.push_str(&format!("<m:{tag}><m:e>"));
                    self.run(func_display(name), Some("p"), false);
                    self.s.push_str("</m:e>");
                    if let Some(a) = sub {
                        self.wrap("sub", items_of(a), sty);
                    }
                    if let Some(b) = sup {
                        self.wrap("sup", items_of(b), sty);
                    }
                    self.s.push_str(&format!("</m:{tag}>"));
                }
            }
            _ => {}
        }
        self.s.push_str("</m:fName>");
        self.wrap("e", arg, sty);
        self.s.push_str("</m:func>");
    }

    fn lim_low(&mut self, name: &str, lim: &MathNode, sty: Option<&'static str>) {
        self.s.push_str("<m:limLow><m:e>");
        self.run(func_display(name), Some("p"), false);
        self.s.push_str("</m:e>");
        self.wrap("lim", items_of(lim), sty);
        self.s.push_str("</m:limLow>");
    }

    fn d_open(&mut self, open: &str, close: &str) {
        self.s.push_str("<m:d><m:dPr>");
        self.val("begChr", open);
        self.val("endChr", close);
        self.s.push_str("</m:dPr>");
    }

    fn matrix(&mut self, rows: &[Vec<MathNode>], sty: Option<&'static str>) {
        let ncol = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
        self.s.push_str(&format!(
            "<m:m><m:mPr><m:mcs><m:mc><m:mcPr><m:count m:val=\"{ncol}\"/><m:mcJc m:val=\"center\"/></m:mcPr></m:mc></m:mcs></m:mPr>"
        ));
        if rows.is_empty() {
            self.s.push_str("<m:mr><m:e/></m:mr>");
        }
        for r in rows {
            self.s.push_str("<m:mr>");
            for j in 0..ncol {
                match r.get(j) {
                    Some(c) => self.wrap("e", items_of(c), sty),
                    None => self.s.push_str("<m:e/>"),
                }
            }
            self.s.push_str("</m:mr>");
        }
        self.s.push_str("</m:m>");
    }

    fn node(&mut self, n: &MathNode, sty: Option<&'static str>) {
        use MathNode::*;
        match n {
            Row(v) => self.items(v, sty),
            Number(t) | Ident(t) | Op(t) => self.run(t, sty, false),
            LargeOp(_) => self.nary(n, &[], sty),
            Function(_) => self.func(n, &[], sty),
            Text(t) => self.run(t, None, true),
            Space(mu) => self.run(&space_text(*mu), None, false),
            Error(name) => self.run(&format!("\\{name}"), None, false),
            Frac { num, den } => {
                self.s.push_str("<m:f>");
                self.wrap("num", items_of(num), sty);
                self.wrap("den", items_of(den), sty);
                self.s.push_str("</m:f>");
            }
            Binom { top, bottom } => {
                self.d_open("(", ")");
                self.s.push_str("<m:e><m:f><m:fPr><m:type m:val=\"noBar\"/></m:fPr>");
                self.wrap("num", items_of(top), sty);
                self.wrap("den", items_of(bottom), sty);
                self.s.push_str("</m:f></m:e></m:d>");
            }
            Sqrt { index, body } => {
                self.s.push_str("<m:rad><m:radPr>");
                if index.is_none() {
                    self.val("degHide", "1");
                }
                self.s.push_str("</m:radPr>");
                self.wrap_opt("deg", index.as_deref(), sty);
                self.wrap("e", items_of(body), sty);
                self.s.push_str("</m:rad>");
            }
            Scripts { base, sub, sup } => {
                if is_nary(n) {
                    self.nary(n, &[], sty);
                } else if is_func(n) {
                    self.func(n, &[], sty);
                } else {
                    let tag = match (sub.is_some(), sup.is_some()) {
                        (true, true) => "sSubSup",
                        (true, false) => "sSub",
                        (false, true) => "sSup",
                        (false, false) => {
                            self.node(base, sty);
                            return;
                        }
                    };
                    self.s.push_str(&format!("<m:{tag}>"));
                    self.wrap("e", items_of(base), sty);
                    if let Some(a) = sub {
                        self.wrap("sub", items_of(a), sty);
                    }
                    if let Some(b) = sup {
                        self.wrap("sup", items_of(b), sty);
                    }
                    self.s.push_str(&format!("</m:{tag}>"));
                }
            }
            Fenced { open, close, body } => {
                self.d_open(open, close);
                self.wrap("e", items_of(body), sty);
                self.s.push_str("</m:d>");
            }
            Accent { accent, body } => {
                self.s.push_str("<m:acc><m:accPr>");
                self.val("chr", &accent.to_string());
                self.s.push_str("</m:accPr>");
                self.wrap("e", items_of(body), sty);
                self.s.push_str("</m:acc>");
            }
            Bar { over, body } => {
                self.s.push_str("<m:bar><m:barPr>");
                self.val("pos", if *over { "top" } else { "bot" });
                self.s.push_str("</m:barPr>");
                self.wrap("e", items_of(body), sty);
                self.s.push_str("</m:bar>");
            }
            Style { bold, italic, body } => {
                let code = match (bold, italic) {
                    (true, false) => "b",
                    (false, false) => "p",
                    (false, true) => "i",
                    (true, true) => "bi",
                };
                match leaf_concat(body) {
                    Some(t) if !t.is_empty() => self.run(&t, Some(code), false),
                    _ => self.node(body, Some(code)),
                }
            }
            Matrix { kind, rows } => {
                let (o, c) = kind.delims();
                if *kind == MatrixKind::Plain {
                    self.matrix(rows, sty);
                } else {
                    self.d_open(o, c);
                    self.s.push_str("<m:e>");
                    self.matrix(rows, sty);
                    self.s.push_str("</m:e></m:d>");
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Office Math (OMML) reader
// ---------------------------------------------------------------------------------------------------------------

/// Turns Word's Office Math (`m:oMathPara`, `m:oMath` or any fragment holding them) back into the linear syntax.
/// Unknown elements contribute their text; input that is not XML gives its text without the tags.
pub fn from_omml(xml_src: &str) -> String {
    let mut src = xml_src.trim_start_matches('\u{feff}').trim();
    while src.starts_with("<?") {
        match src.find("?>") {
            Some(i) => src = src[i + 2..].trim_start(),
            None => break,
        }
    }
    if nesting_depth(src) > 400 {
        return text_fallback(src);
    }
    let wrapped = format!("<voffice-root>{src}</voffice-root>");
    let Ok(root) = xml::parse(wrapped.as_bytes()) else { return text_fallback(src) };
    let maths = root.all_local("oMath");
    let mut out = Out::default();
    if maths.is_empty() {
        conv_children(&root, Cx::default(), 0, &mut out);
    } else {
        for (k, m) in maths.iter().enumerate() {
            if k > 0 {
                out.push(" \\\\ ");
            }
            conv_children(m, Cx::default(), 0, &mut out);
        }
    }
    out.s.trim().to_string()
}

fn nesting_depth(src: &str) -> usize {
    let b = src.as_bytes();
    let (mut depth, mut max) = (0usize, 0usize);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            let close = b.get(i + 1) == Some(&b'/');
            let special = matches!(b.get(i + 1), Some(b'?' | b'!'));
            let end = b[i..].iter().position(|&c| c == b'>').map_or(b.len(), |p| i + p);
            let selfclose = end > 0 && end < b.len() && b[end - 1] == b'/';
            if close {
                depth = depth.saturating_sub(1);
            } else if !special && !selfclose {
                depth += 1;
                max = max.max(depth);
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    max
}

fn text_fallback(src: &str) -> String {
    let mut text = String::new();
    let mut in_tag = false;
    for c in src.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => text.push(c),
            _ => {}
        }
    }
    let text = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    escape_run(&text, false).trim().to_string()
}

/// Linear output with the two joins that matter: a space after a control word before a letter (`\sin x`), and an
/// empty group between digits of separate atoms (`1{}2`).
#[derive(Default)]
struct Out {
    s: String,
}

fn ends_with_control_word(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = b.len();
    while i > 0 && b[i - 1].is_ascii_alphabetic() {
        i -= 1;
    }
    if i == b.len() || i == 0 || b[i - 1] != b'\\' {
        return false;
    }
    let mut k = 0;
    let mut j = i;
    while j > 0 && b[j - 1] == b'\\' {
        k += 1;
        j -= 1;
    }
    k % 2 == 1
}

impl Out {
    fn push(&mut self, piece: &str) {
        self.push_with(piece, true);
    }

    fn push_with(&mut self, piece: &str, split_digits: bool) {
        let Some(first) = piece.chars().next() else { return };
        if first.is_ascii_alphabetic() && ends_with_control_word(&self.s) {
            self.s.push(' ');
        }
        if split_digits {
            if let Some(last) = self.s.chars().last() {
                let numish = |c: char| c.is_ascii_digit() || c == '.';
                if numish(last) && numish(first) && !(last == '.' && first == '.') {
                    self.s.push_str("{}");
                }
            }
        }
        self.s.push_str(piece);
    }
}

/// Escapes text of an Office Math run for the linear syntax.
fn escape_run(t: &str, amp_raw: bool) -> String {
    let cs: Vec<char> = t.chars().collect();
    let mut o = Out::default();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        i += 1;
        let tok: String = if c == '\u{2003}' && cs.get(i) == Some(&'\u{2003}') {
            i += 1;
            "\\qquad".into()
        } else if let Some(mu) = space_mu(c) {
            space_linear(mu).into()
        } else if c.is_whitespace() || c.is_control() {
            continue;
        } else {
            match c {
                '\\' => "\\backslash".into(),
                // A bracket in a run is a plain symbol; read bare, `(` and `[` would open a group.
                '(' => "\\lparen".into(),
                '[' => "\\lbrack".into(),
                '{' => "\\lbrace".into(),
                '}' => "\\rbrace".into(),
                '^' => "\\^".into(),
                '_' => "\\_".into(),
                '~' => "\\~".into(),
                '&' if !amp_raw => "\\&".into(),
                c => c.to_string(),
            }
        };
        o.push_with(&tok, false);
    }
    o.s
}

fn text_escape(t: &str) -> String {
    let mut o = String::new();
    for c in t.chars() {
        match c {
            '\\' | '{' | '}' => {
                o.push('\\');
                o.push(c);
            }
            c if c.is_control() && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}

fn is_raw_cmd(t: &str) -> bool {
    let mut cs = t.chars();
    if cs.next() != Some('\\') || t.len() < 2 {
        return false;
    }
    let rest: Vec<char> = cs.collect();
    // `\foo`, or an unknown one-symbol command such as `\√` (written back from an error node).
    rest.iter().all(|c| c.is_ascii_alphabetic())
        || (rest.len() == 1
            && !rest[0].is_ascii_alphabetic()
            && !rest[0].is_whitespace()
            && !is_combining(rest[0])
            && !"{}\\".contains(rest[0]))
}

#[derive(Clone, Copy, Default)]
struct Cx {
    fname: bool,
    amp: bool,
}

fn local(n: &xml::Node) -> &str {
    n.name.rsplit(':').next().unwrap_or("")
}

fn kid<'a>(n: &'a xml::Node, name: &str) -> Option<&'a xml::Node> {
    n.children.iter().find(|c| local(c) == name)
}

fn kids<'a>(n: &'a xml::Node, name: &str) -> Vec<&'a xml::Node> {
    n.children.iter().filter(|c| local(c) == name).collect()
}

/// The value of a property (`<m:chr m:val="∑"/>` in the element's `…Pr`); Some("") when present without a value.
fn prop<'a>(n: &'a xml::Node, name: &str) -> Option<&'a str> {
    let pr = n.children.iter().find(|c| local(c).ends_with("Pr"))?;
    kid(pr, name).map(|e| e.attr_local("val").unwrap_or(""))
}

fn on(v: Option<&str>) -> bool {
    matches!(v, Some(v) if !matches!(v, "0" | "off" | "false"))
}

fn all_text(n: &xml::Node) -> String {
    let mut out = String::new();
    let mut stack = vec![n];
    // Depth-first in document order: push children reversed.
    while let Some(e) = stack.pop() {
        if local(e).ends_with("Pr") {
            continue;
        }
        let mut pending: Vec<&xml::Node> = Vec::new();
        for it in &e.order {
            match it {
                xml::Item::Text(t) => {
                    if pending.is_empty() {
                        out.push_str(t);
                    }
                }
                xml::Item::Child(i) => pending.push(&e.children[*i]),
            }
        }
        for c in pending.into_iter().rev() {
            stack.push(c);
        }
    }
    out
}

fn lin(n: Option<&xml::Node>, cx: Cx, depth: usize) -> String {
    let mut o = Out::default();
    if let Some(n) = n {
        conv_children(n, cx, depth, &mut o);
    }
    o.s
}

/// Braces a script base when it would not parse back as one atom.
fn wrap_base(s: String) -> String {
    match parse(&s) {
        MathNode::Row(_) | MathNode::Scripts { .. } => format!("{{{s}}}"),
        _ => s,
    }
}

fn conv_children(n: &xml::Node, cx: Cx, depth: usize, out: &mut Out) {
    for it in &n.order {
        match it {
            xml::Item::Text(t) => {
                if !t.trim().is_empty() {
                    out.push(&escape_run(t, cx.amp));
                }
            }
            xml::Item::Child(i) => conv(&n.children[*i], cx, depth, out),
        }
    }
}

fn conv(n: &xml::Node, cx: Cx, depth: usize, out: &mut Out) {
    if depth > 300 {
        out.push(&escape_run(&all_text(n), cx.amp));
        return;
    }
    let d = depth + 1;
    let plain = Cx::default();
    let base_cx = Cx { fname: cx.fname, amp: false };
    let name = local(n);
    match name {
        "r" => conv_run(n, cx, out),
        "t" => out.push(&escape_run(&n.text, cx.amp)),
        "f" => {
            let num = lin(kid(n, "num"), plain, d);
            let den = lin(kid(n, "den"), plain, d);
            match prop(n, "type").unwrap_or("bar") {
                "noBar" => out.push(&format!("\\binom{{{num}}}{{{den}}}")),
                "lin" => out.push(&format!("{{{num}}}/{{{den}}}")),
                _ => out.push(&format!("\\frac{{{num}}}{{{den}}}")),
            }
        }
        "sSup" | "sSub" | "sSubSup" => {
            let mut s = wrap_base(lin(kid(n, "e"), base_cx, d));
            if name != "sSup" {
                s.push_str(&format!("_{{{}}}", lin(kid(n, "sub"), plain, d)));
            }
            if name != "sSub" {
                s.push_str(&format!("^{{{}}}", lin(kid(n, "sup"), plain, d)));
            }
            out.push(&s);
        }
        "sPre" => {
            out.push(&format!("{{}}_{{{}}}^{{{}}}", lin(kid(n, "sub"), plain, d), lin(kid(n, "sup"), plain, d)));
            if let Some(e) = kid(n, "e") {
                conv_children(e, Cx { amp: false, ..cx }, d, out);
            }
        }
        "rad" => {
            let deg = lin(kid(n, "deg"), plain, d);
            let e = lin(kid(n, "e"), plain, d);
            if on(prop(n, "degHide")) || deg.trim().is_empty() {
                out.push(&format!("\\sqrt{{{e}}}"));
            } else {
                out.push(&format!("\\sqrt[{deg}]{{{e}}}"));
            }
        }
        "nary" => {
            let chr = prop(n, "chr").filter(|c| !c.is_empty()).unwrap_or("∫");
            let mut s = match large_op_name(chr) {
                Some(c) => format!("\\{c}"),
                None => escape_run(chr, false),
            };
            if !on(prop(n, "subHide")) {
                s.push_str(&format!("_{{{}}}", lin(kid(n, "sub"), plain, d)));
            }
            if !on(prop(n, "supHide")) {
                s.push_str(&format!("^{{{}}}", lin(kid(n, "sup"), plain, d)));
            }
            out.push(&s);
            if let Some(e) = kid(n, "e") {
                conv_children(e, Cx { fname: false, amp: cx.amp }, d, out);
            }
        }
        "d" => conv_d(n, d, out),
        "m" => out.push(&matrix_text(n, "matrix", d)),
        "eqArr" => {
            let rows: Vec<String> = kids(n, "e").iter().map(|e| lin(Some(e), Cx { fname: false, amp: true }, d)).collect();
            out.push(&format!("\\begin{{matrix}}{}\\end{{matrix}}", rows.join(" \\\\ ")));
        }
        "func" => {
            out.push(&lin(kid(n, "fName"), Cx { fname: true, amp: false }, d));
            if let Some(e) = kid(n, "e") {
                conv_children(e, Cx { fname: false, amp: cx.amp }, d, out);
            }
        }
        "acc" => {
            let chr = prop(n, "chr").unwrap_or("\u{302}");
            let e = lin(kid(n, "e"), plain, d);
            let mut cs = chr.chars();
            match (cs.next(), cs.next()) {
                (None, _) => out.push(&format!("{{{e}}}")),
                (Some(c), None) => match accent_name(c) {
                    Some(a) => out.push(&format!("\\{a}{{{e}}}")),
                    None if is_combining(c) => out.push(&format!("{{{e}}}{c}")),
                    None => out.push(&format!("{{{e}}}")),
                },
                _ => out.push(&format!("{{{e}}}")),
            }
        }
        "bar" => {
            let e = lin(kid(n, "e"), plain, d);
            if prop(n, "pos") == Some("top") {
                out.push(&format!("\\overline{{{e}}}"));
            } else {
                out.push(&format!("\\underline{{{e}}}"));
            }
        }
        "limLow" => {
            let base = wrap_base(lin(kid(n, "e"), base_cx, d));
            out.push(&format!("{base}_{{{}}}", lin(kid(n, "lim"), plain, d)));
        }
        "limUpp" => {
            let e = kid(n, "e");
            let inner: Vec<&xml::Node> =
                e.map(|e| e.children.iter().filter(|c| !local(c).ends_with("Pr")).collect()).unwrap_or_default();
            let lim = lin(kid(n, "lim"), plain, d);
            if inner.len() == 1 && local(inner[0]) == "limLow" {
                let low = inner[0];
                let base = wrap_base(lin(kid(low, "e"), base_cx, d + 1));
                out.push(&format!("{base}_{{{}}}^{{{lim}}}", lin(kid(low, "lim"), plain, d + 1)));
            } else {
                let base = wrap_base(lin(e, base_cx, d));
                out.push(&format!("{base}^{{{lim}}}"));
            }
        }
        "groupChr" | "box" | "borderBox" | "phant" => {
            if let Some(e) = kid(n, "e") {
                conv_children(e, Cx { amp: false, ..cx }, d, out);
            }
        }
        n2 if n2.ends_with("Pr") => {}
        _ => conv_children(n, cx, d, out),
    }
}

fn conv_run(n: &xml::Node, cx: Cx, out: &mut Out) {
    let ts = kids(n, "t");
    let text: String = if ts.is_empty() { all_text(n) } else { ts.iter().map(|t| t.text.as_str()).collect() };
    let rpr = kid(n, "rPr");
    let nor = rpr.is_some_and(|p| kid(p, "nor").is_some_and(|e| on(Some(e.attr_local("val").unwrap_or("1")))));
    let sty = rpr.and_then(|p| kid(p, "sty")).and_then(|e| e.attr_local("val"));
    let scr = rpr.and_then(|p| kid(p, "scr")).and_then(|e| e.attr_local("val"));
    if nor {
        out.push(&format!("\\text{{{}}}", text_escape(&text)));
        return;
    }
    let text = match scr {
        Some(f @ ("double-struck" | "script" | "fraktur")) => {
            let font = match f {
                "double-struck" => "bb",
                "script" => "cal",
                _ => "frak",
            };
            text.chars().map(|c| map_alphabet(c, font).unwrap_or(c)).collect()
        }
        _ => text,
    };
    let trimmed = text.trim();
    if is_raw_cmd(trimmed) {
        out.push(trimmed);
        return;
    }
    let letters = !trimmed.is_empty() && trimmed.chars().all(|c| c.is_alphabetic() || c == ' ');
    // Only a function name becomes `\sin`: an upright run elsewhere is `\mathrm{sin}`, so it reads back as written.
    if letters && cx.fname {
        if let Some(f) = func_from_display(trimmed) {
            out.push(&format!("\\{f}"));
            return;
        }
        if cx.fname {
            out.push(&format!("\\operatorname{{{}}}", text_escape(trimmed)));
            return;
        }
    }
    let wrap = match sty {
        Some("p") => Some("mathrm"),
        Some("b") => Some("mathbf"),
        Some("i") => Some("mathit"),
        Some("bi") => Some("boldsymbol"),
        _ => None,
    };
    match wrap {
        Some(w) => out.push(&format!("\\{w}{{{}}}", escape_run(&text, false))),
        None => out.push(&escape_run(&text, cx.amp)),
    }
}

fn delim_linear(d: &str) -> String {
    match d {
        "" => ".".into(),
        "{" => "\\{".into(),
        "}" => "\\}".into(),
        "‖" => "\\|".into(),
        "⟨" => "\\langle".into(),
        "⟩" => "\\rangle".into(),
        "\\" => "\\backslash".into(),
        d => d.into(),
    }
}

fn conv_d(n: &xml::Node, d: usize, out: &mut Out) {
    let beg = prop(n, "begChr").unwrap_or("(");
    let end = prop(n, "endChr").unwrap_or(")");
    let sep = prop(n, "sepChr").unwrap_or("|");
    let es = kids(n, "e");
    if es.len() == 1 {
        let inner: Vec<&xml::Node> = es[0].children.iter().filter(|c| !local(c).ends_with("Pr")).collect();
        if inner.len() == 1 {
            if local(inner[0]) == "m" {
                if let Some(k) = MatrixKind::from_delims(beg, end) {
                    out.push(&matrix_text(inner[0], k.env(), d));
                    return;
                }
            }
            if local(inner[0]) == "f" && beg == "(" && end == ")" && prop(inner[0], "type") == Some("noBar") {
                let num = lin(kid(inner[0], "num"), Cx::default(), d + 1);
                let den = lin(kid(inner[0], "den"), Cx::default(), d + 1);
                out.push(&format!("\\binom{{{num}}}{{{den}}}"));
                return;
            }
        }
    }
    let mut body = Out::default();
    for (k, e) in es.iter().enumerate() {
        if k > 0 {
            body.push(&escape_run(sep, false));
        }
        conv_children(e, Cx::default(), d, &mut body);
    }
    let b = body.s;
    let plain = matches!(beg, "(" | "[" | "{")
        && matches!(end, ")" | "]" | "}")
        && !b.contains(')')
        && !b.contains(']')
        && !b.contains("\\}")
        && !b.contains("\\right");
    let mut o = Out::default();
    if plain {
        o.push(if beg == "{" { "\\{" } else { beg });
        o.push(&b);
        o.push(if end == "}" { "\\}" } else { end });
    } else {
        o.push("\\left");
        o.push(&delim_linear(beg));
        o.push(&b);
        o.push("\\right");
        o.push(&delim_linear(end));
    }
    out.push(&o.s);
}

fn matrix_text(m: &xml::Node, env: &str, depth: usize) -> String {
    let cells: Vec<Vec<String>> = kids(m, "mr")
        .iter()
        .map(|r| kids(r, "e").iter().map(|e| lin(Some(e), Cx::default(), depth)).collect())
        .collect();
    let rows: Vec<String> = cells.iter().map(|r| r.join(" & ")).collect();
    // The parser drops one empty row at the end (from a closing `\\`), so an empty last row gets its own `\\`.
    let tail = if cells.len() > 1 && cells.last().is_some_and(|r| r.iter().all(|c| c.trim().is_empty())) {
        " \\\\"
    } else {
        ""
    };
    format!("\\begin{{{env}}}{}{tail}\\end{{{env}}}", rows.join(" \\\\ "))
}

// ---------------------------------------------------------------------------------------------------------------
// Plain Unicode text
// ---------------------------------------------------------------------------------------------------------------

/// A plain Unicode rendering for TXT export and screen readers: "x² + y² = r²", "(a+b)/c", "√x".
pub fn to_linear_text(node: &MathNode) -> String {
    let s = lt(node, true);
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        out.push(c);
    }
    out.trim_end().to_string()
}

fn sup_char(c: char) -> Option<char> {
    Some(match c {
        '0' => '⁰', '1' => '¹', '2' => '²', '3' => '³', '4' => '⁴', '5' => '⁵', '6' => '⁶', '7' => '⁷', '8' => '⁸',
        '9' => '⁹', '+' => '⁺', '−' | '-' => '⁻', '=' => '⁼', '(' => '⁽', ')' => '⁾', 'n' => 'ⁿ', 'i' => 'ⁱ',
        'a' => 'ᵃ', 'b' => 'ᵇ', 'c' => 'ᶜ', 'd' => 'ᵈ', 'e' => 'ᵉ', 'f' => 'ᶠ', 'g' => 'ᵍ', 'h' => 'ʰ', 'j' => 'ʲ',
        'k' => 'ᵏ', 'l' => 'ˡ', 'm' => 'ᵐ', 'o' => 'ᵒ', 'p' => 'ᵖ', 'r' => 'ʳ', 's' => 'ˢ', 't' => 'ᵗ', 'u' => 'ᵘ',
        'v' => 'ᵛ', 'w' => 'ʷ', 'x' => 'ˣ', 'y' => 'ʸ', 'z' => 'ᶻ',
        _ => return None,
    })
}

fn sub_char(c: char) -> Option<char> {
    Some(match c {
        '0' => '₀', '1' => '₁', '2' => '₂', '3' => '₃', '4' => '₄', '5' => '₅', '6' => '₆', '7' => '₇', '8' => '₈',
        '9' => '₉', '+' => '₊', '−' | '-' => '₋', '=' => '₌', '(' => '₍', ')' => '₎', 'a' => 'ₐ', 'e' => 'ₑ',
        'h' => 'ₕ', 'i' => 'ᵢ', 'j' => 'ⱼ', 'k' => 'ₖ', 'l' => 'ₗ', 'm' => 'ₘ', 'n' => 'ₙ', 'o' => 'ₒ', 'p' => 'ₚ',
        'r' => 'ᵣ', 's' => 'ₛ', 't' => 'ₜ', 'u' => 'ᵤ', 'v' => 'ᵥ', 'x' => 'ₓ',
        _ => return None,
    })
}

fn script_text(n: &MathNode, sup: bool) -> String {
    script_from(&lt(n, false), sup)
}

/// The script form of text already made by [`lt`], so a caller that needs both does not build it twice.
fn script_from(t: &str, sup: bool) -> String {
    let t = t.trim();
    if sup && !t.is_empty() && t.chars().all(|c| matches!(c, '′' | '″' | '‴' | '⁗')) {
        return t.to_string();
    }
    let compact: String = t.chars().filter(|c| *c != ' ').collect();
    let map = if sup { sup_char } else { sub_char };
    // Small script letters run together and read badly ("xᵢⱼ"), so only one letter, or digits and signs, map.
    let simple = compact.chars().count() == 1 || compact.chars().all(|c| !c.is_alphabetic());
    if !compact.is_empty() && simple {
        if let Some(m) = compact.chars().map(map).collect::<Option<String>>() {
            return m;
        }
    }
    let mark = if sup { '^' } else { '_' };
    if compact.chars().count() == 1 {
        format!("{mark}{compact}")
    } else {
        format!("{mark}({t})")
    }
}

fn needs_parens(n: &MathNode) -> bool {
    matches!(n, MathNode::Row(v) if v.len() > 1) || matches!(n, MathNode::Frac { .. } | MathNode::Binom { .. })
}

fn paren(n: &MathNode) -> String {
    if needs_parens(n) {
        format!("({})", lt(n, true).trim())
    } else {
        lt(n, false)
    }
}

fn lt_row(items: &[MathNode], spaced: bool) -> String {
    let cls = classes(items);
    let mut out = String::new();
    for (i, it) in items.iter().enumerate() {
        let t = lt(it, spaced);
        if i > 0 && is_func(&items[i - 1]) && t.starts_with(|c: char| c.is_alphanumeric()) {
            out.push(' ');
        }
        match cls[i] {
            Some(Cls::Bin | Cls::Rel) if spaced => {
                out.push(' ');
                out.push_str(&t);
                out.push(' ');
            }
            Some(Cls::Punct) if spaced => {
                out.push_str(&t);
                out.push(' ');
            }
            _ if spaced && is_nary(it) => {
                out.push_str(&t);
                out.push(' ');
            }
            _ => out.push_str(&t),
        }
    }
    out
}

fn lt(n: &MathNode, spaced: bool) -> String {
    use MathNode::*;
    match n {
        Row(v) => lt_row(v, spaced),
        Number(t) | Ident(t) | Op(t) | LargeOp(t) => t.clone(),
        Function(f) => func_display(f).to_string(),
        Text(t) => t.clone(),
        Space(mu) => if *mu > 0 { " ".into() } else { String::new() },
        Error(name) => format!("\\{name}"),
        Frac { num, den } => format!("{}/{}", paren(num), paren(den)),
        Binom { top, bottom } => format!("C({}, {})", lt(top, false).trim(), lt(bottom, false).trim()),
        Sqrt { index, body } => {
            let b = paren(body);
            match index.as_deref() {
                None => format!("√{b}"),
                Some(Number(k)) if k == "3" => format!("∛{b}"),
                Some(Number(k)) if k == "4" => format!("∜{b}"),
                Some(i) => {
                    let raw = lt(i, false);
                    let it = script_from(&raw, true);
                    if it.starts_with('^') {
                        format!("({})√{b}", raw.trim())
                    } else {
                        format!("{it}√{b}")
                    }
                }
            }
        }
        Scripts { base, sub, sup } => {
            let mut s = paren(base);
            if let Some(b) = sub {
                s.push_str(&script_text(b, false));
            }
            if let Some(p) = sup {
                s.push_str(&script_text(p, true));
            }
            s
        }
        Fenced { open, close, body } => format!("{open}{}{close}", lt(body, spaced).trim()),
        Accent { accent, body } => format!("{}{accent}", paren(body)),
        Bar { over, body } => {
            let mark = if *over { '\u{305}' } else { '\u{332}' };
            lt(body, false).chars().flat_map(|c| [c, mark]).filter(|c| *c != ' ' || true).collect()
        }
        Style { body, .. } => lt(body, spaced),
        Matrix { kind, rows } => {
            let (o, c) = match kind.delims() {
                ("", "") => ("[", "]"),
                d => d,
            };
            let rs: Vec<String> = rows
                .iter()
                .map(|r| r.iter().map(|c| lt(c, false).trim().to_string()).collect::<Vec<_>>().join(", "))
                .collect();
            format!("{o}{}{c}", rs.join("; "))
        }
    }
}
