//! The equation engine (Word's Insert > Equation): parsing of every construct, round trips through Office Math,
//! well-formed MathML and OMML, Word-style OMML element names, layout sanity, plain-text output and robustness.

use documents_core::docs::math::*;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::time::{Duration, Instant};

use MathNode::*;

// ---------------------------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------------------------

fn id(s: &str) -> MathNode {
    Ident(s.into())
}
fn num(s: &str) -> MathNode {
    Number(s.into())
}
fn op(s: &str) -> MathNode {
    Op(s.into())
}
fn b(n: MathNode) -> Box<MathNode> {
    Box::new(n)
}
fn sup(base: MathNode, s: MathNode) -> MathNode {
    Scripts { base: b(base), sub: None, sup: Some(b(s)) }
}
fn sub(base: MathNode, s: MathNode) -> MathNode {
    Scripts { base: b(base), sub: Some(b(s)), sup: None }
}
fn subsup(base: MathNode, lo: MathNode, hi: MathNode) -> MathNode {
    Scripts { base: b(base), sub: Some(b(lo)), sup: Some(b(hi)) }
}
fn frac(n: MathNode, d: MathNode) -> MathNode {
    Frac { num: b(n), den: b(d) }
}
fn row(v: Vec<MathNode>) -> MathNode {
    Row(v)
}

/// Reads every event until Eof; panics on an XML error. Also checks that start and end tags balance.
fn assert_well_formed(xml: &str) {
    let mut r = Reader::from_str(xml);
    r.config_mut().check_end_names = true;
    let mut depth = 0i64;
    let mut roots = 0;
    loop {
        match r.read_event() {
            Ok(Event::Eof) => break,
            Ok(Event::Start(_)) => {
                if depth == 0 {
                    roots += 1;
                }
                depth += 1;
            }
            Ok(Event::End(_)) => {
                depth -= 1;
                assert!(depth >= 0, "unbalanced end tag in {xml}");
            }
            Ok(Event::Empty(_)) => {
                if depth == 0 {
                    roots += 1;
                }
            }
            Ok(Event::Text(t)) => {
                if depth == 0 {
                    let text: &str = &t;
                    assert!(text.chars().all(|c| c.is_ascii_whitespace()), "text outside the root in {xml}");
                }
            }
            Ok(_) => {}
            Err(e) => panic!("XML error {e} at {} in {xml}", r.buffer_position()),
        }
    }
    assert_eq!(depth, 0, "unclosed elements in {xml}");
    assert_eq!(roots, 1, "expected exactly one root element in {xml}");
}

fn layout_ok(l: &MathLayout) {
    assert!(l.width.is_finite() && l.ascent.is_finite() && l.descent.is_finite());
    assert!(l.width >= 0.0 && l.ascent >= 0.0 && l.descent >= 0.0);
    for it in &l.items {
        let nums: Vec<f32> = match it {
            MathItem::Glyph { x, y, size, .. } => vec![*x, *y, *size],
            MathItem::Line { x1, y1, x2, y2, width } => vec![*x1, *y1, *x2, *y2, *width],
            MathItem::Radical { points, width } | MathItem::Polyline { points, width } => {
                let mut v: Vec<f32> = points.iter().flat_map(|p| [p.x, p.y]).collect();
                v.push(*width);
                v
            }
        };
        assert!(nums.iter().all(|v| v.is_finite()), "non-finite item {it:?}");
    }
}

fn height(l: &MathLayout) -> f32 {
    l.ascent + l.descent
}

/// The glyph with this text (first match): (x, y, size).
fn glyph(l: &MathLayout, text: &str) -> (f32, f32, f32) {
    for it in &l.items {
        if let MathItem::Glyph { x, y, text: t, size, .. } = it {
            if t == text {
                return (*x, *y, *size);
            }
        }
    }
    panic!("no glyph {text:?} in {:?}", l.items);
}

/// `n` with every style removed and rows flattened again, to compare structure only.
fn unstyled(n: &MathNode) -> MathNode {
    use MathNode::*;
    let b = |x: &MathNode| Box::new(unstyled(x));
    match n {
        Style { body, .. } => unstyled(body),
        Row(v) => {
            let mut out = Vec::new();
            for x in v {
                match unstyled(x) {
                    Row(inner) => out.extend(inner),
                    y => out.push(y),
                }
            }
            if out.len() == 1 { out.pop().unwrap() } else { Row(out) }
        }
        Frac { num, den } => Frac { num: b(num), den: b(den) },
        Binom { top, bottom } => Binom { top: b(top), bottom: b(bottom) },
        Sqrt { index, body } => Sqrt { index: index.as_deref().map(b), body: b(body) },
        Scripts { base, sub, sup } => Scripts { base: b(base), sub: sub.as_deref().map(b), sup: sup.as_deref().map(b) },
        Fenced { open, close, body } => Fenced { open: open.clone(), close: close.clone(), body: b(body) },
        Accent { accent, body } => Accent { accent: *accent, body: b(body) },
        Bar { over, body } => Bar { over: *over, body: b(body) },
        Matrix { kind, rows } => Matrix { kind: *kind, rows: rows.iter().map(|r| r.iter().map(unstyled).collect()).collect() },
        x => x.clone(),
    }
}

/// Deterministic xorshift generator (no dev-dependency needed).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Runs `f` on a thread with a deliberately small stack, so a recursion that is not capped fails the test.
fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(4 << 20).spawn(f).unwrap().join().unwrap();
}

// ---------------------------------------------------------------------------------------------------------------
// Corpus
// ---------------------------------------------------------------------------------------------------------------

const CORPUS: &[&str] = &[
    // 0 quadratic formula
    r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}",
    // Euler identity
    r"e^{i\pi} + 1 = 0",
    // matrices of each kind
    r"\begin{matrix} a & b \\ c & d \end{matrix}",
    r"\begin{pmatrix} 1 & 0 \\ 0 & 1 \end{pmatrix}",
    r"\begin{bmatrix} 1 & 2 & 3 \\ 4 & 5 & 6 \end{bmatrix}",
    r"\begin{Bmatrix} x \\ y \end{Bmatrix}",
    r"\det \begin{vmatrix} a & b \\ c & d \end{vmatrix} = ad - bc",
    r"\begin{Vmatrix} u & v \end{Vmatrix}",
    r"A = \left( \begin{matrix} 1 & 2 \\ 3 & 4 \end{matrix} \right)",
    // integrals with limits
    r"\int_0^1 x^2 \, dx = \frac{1}{3}",
    r"\int_{-\infty}^{\infty} e^{-x^2} dx = \sqrt{\pi}",
    r"\oint_C \vec{F} \cdot d\vec{r} = 0",
    r"\iint_D f \, dA",
    r"\Gamma(z) = \int_0^\infty t^{z-1} e^{-t} dt",
    // sums and products
    r"\sum_{n=1}^{\infty} \frac{1}{n^2} = \frac{\pi^2}{6}",
    r"\prod_{k=1}^{n} k = n!",
    r"\cos x = \sum_{n=0}^{\infty} \frac{(-1)^n x^{2n}}{(2n)!}",
    r"\sum_i a_i",
    // limits
    r"\lim_{x \to 0} \frac{\sin x}{x} = 1",
    r"f'(x) = \lim_{h \to 0} \frac{f(x+h) - f(x)}{h}",
    r"\max_{i} a_i",
    // binomial
    r"\binom{n}{k} = \frac{n!}{k!(n-k)!}",
    // nested fractions
    r"\frac{1}{1 + \frac{1}{1 + \frac{1}{x}}}",
    r"\frac{\frac{a}{b}}{\frac{c}{d}}",
    // roots with index
    r"\sqrt[3]{x + 1}",
    r"\sqrt[n]{a^n} = a",
    r"\sqrt{\sqrt{x}}",
    // accents
    r"\hat{x} + \bar{y} + \vec{v} + \dot{z}",
    r"\tilde{a} \ddot{b} \check{c}",
    r"\overline{AB} \underline{x}",
    // \text
    r"\text{area} = \pi r^2",
    r"\text{if } x > 0",
    // \left \right
    r"\left( \frac{a}{b} \right)^2",
    r"\left[ x \right]",
    r"\left\{ x \right\}",
    r"\left| x \right|",
    r"\left\langle u, v \right\rangle",
    r"\left. \frac{df}{dx} \right|_{x=0}",
    // Greek
    r"\alpha + \beta = \gamma",
    r"\nabla \cdot \vec{E} = \frac{\rho}{\varepsilon_0}",
    r"\forall \epsilon > 0 \exists \delta > 0",
    r"\Omega \Delta \Phi \Psi",
    // Unicode input
    "α² + β² = γ²",
    "x ≤ y ≠ z → ∞",
    "∑_{k=1}^n k = n(n+1)/2",
    "√{x} + ∛{y}",
    // functions and scripts
    r"\sin^2 \theta + \cos^2 \theta = 1",
    r"\log_2 8 = 3",
    r"x_1^2 + x_2^2",
    r"a_{ij} = a_{ji}",
    r"\operatorname{erf} x",
    // styles and alphabets
    r"\mathbf{v} = \mathrm{d}\mathbf{r}",
    r"\mathit{x} + \boldsymbol{\alpha}",
    r"\{ x \in \mathbb{R} : x > 0 \}",
    // physics and misc
    r"E = mc^2",
    r"\frac{\partial^2 u}{\partial t^2} = c^2 \nabla^2 u",
    r"f(x) = \begin{cases} 1 & x > 0 \\ 0 & x \le 0 \end{cases}",
    r"1 + 2 = 3.14159",
    r"x \to \infty",
    r"a \, b \; c \quad d \qquad e",
    r"\neg (p \land q) \iff \neg p \lor \neg q",
    r"A \cup B \cap C \subseteq D",
];

// ---------------------------------------------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn parses_atoms() {
    assert_eq!(parse("x"), id("x"));
    assert_eq!(parse("12.5"), num("12.5"));
    assert_eq!(parse("x+1"), row(vec![id("x"), op("+"), num("1")]));
    assert_eq!(parse("a-b"), row(vec![id("a"), op("−"), id("b")]));
    assert_eq!(parse(""), row(vec![]));
    assert_eq!(parse("   "), row(vec![]));
    // Two numbers split by a space stay two numbers.
    assert_eq!(parse("1 2"), row(vec![num("1"), num("2")]));
}

#[test]
fn parses_fractions_and_binomials() {
    assert_eq!(parse(r"\frac{a}{b}"), frac(id("a"), id("b")));
    assert_eq!(parse(r"\frac12"), frac(num("1"), num("2")));
    assert_eq!(parse(r"\dfrac{1}{x}"), frac(num("1"), id("x")));
    assert_eq!(parse(r"\binom{n}{k}"), Binom { top: b(id("n")), bottom: b(id("k")) });
    assert_eq!(parse(r"\frac{a+b}{c}"), frac(row(vec![id("a"), op("+"), id("b")]), id("c")));
    // Missing arguments are empty rows, not failures.
    assert_eq!(parse(r"\frac"), frac(row(vec![]), row(vec![])));
}

#[test]
fn parses_scripts() {
    assert_eq!(parse("x^2"), sup(id("x"), num("2")));
    assert_eq!(parse("x_i"), sub(id("x"), id("i")));
    assert_eq!(parse("x_i^2"), subsup(id("x"), id("i"), num("2")));
    assert_eq!(parse("x^2_i"), subsup(id("x"), id("i"), num("2")));
    assert_eq!(parse("x^{10}"), sup(id("x"), num("10")));
    // A single-token argument takes one digit only, as in TeX.
    assert_eq!(parse("x^10"), row(vec![sup(id("x"), num("1")), num("0")]));
    assert_eq!(parse("e^{i\\pi}"), sup(id("e"), row(vec![id("i"), id("π")])));
    // Primes become a superscript and merge with a following ^.
    assert_eq!(parse("f'"), sup(id("f"), op("′")));
    assert_eq!(parse("f''"), sup(id("f"), op("″")));
    assert_eq!(parse("f'^2"), sup(id("f"), row(vec![op("′"), num("2")])));
    // A double superscript nests instead of failing.
    assert!(matches!(parse("x^2^3"), Scripts { .. }));
    // A script with no base.
    assert_eq!(parse("^2"), sup(row(vec![]), num("2")));
}

#[test]
fn parses_roots() {
    assert_eq!(parse(r"\sqrt{x}"), Sqrt { index: None, body: b(id("x")) });
    assert_eq!(parse(r"\sqrt x"), Sqrt { index: None, body: b(id("x")) });
    assert_eq!(parse(r"\sqrt[3]{x}"), Sqrt { index: Some(b(num("3"))), body: b(id("x")) });
    assert_eq!(parse(r"\sqrt[n]{a}"), Sqrt { index: Some(b(id("n"))), body: b(id("a")) });
    assert_eq!(parse("√x"), Sqrt { index: None, body: b(id("x")) });
    assert_eq!(parse("∛x"), Sqrt { index: Some(b(num("3"))), body: b(id("x")) });
    // An empty index is no index.
    assert_eq!(parse(r"\sqrt[]{x}"), Sqrt { index: None, body: b(id("x")) });
}

#[test]
fn parses_large_operators() {
    for (src, c) in [(r"\sum", "∑"), (r"\prod", "∏"), (r"\int", "∫"), (r"\oint", "∮"), (r"\iint", "∬"), ("∑", "∑")] {
        assert_eq!(parse(src), LargeOp(c.into()), "{src}");
    }
    assert_eq!(
        parse(r"\sum_{i=1}^{n} i"),
        row(vec![subsup(LargeOp("∑".into()), row(vec![id("i"), op("="), num("1")]), id("n")), id("i")])
    );
    assert_eq!(parse(r"\int_0^1"), subsup(LargeOp("∫".into()), num("0"), num("1")));
    assert_eq!(parse(r"\int\limits_0^1"), subsup(LargeOp("∫".into()), num("0"), num("1")));
}

#[test]
fn parses_functions_and_limits() {
    assert_eq!(parse(r"\sin x"), row(vec![Function("sin".into()), id("x")]));
    assert_eq!(parse(r"\lim_{x\to 0} f"), row(vec![sub(Function("lim".into()), row(vec![id("x"), op("→"), num("0")])), id("f")]));
    assert_eq!(parse(r"\sin^2 x"), row(vec![sup(Function("sin".into()), num("2")), id("x")]));
    assert_eq!(parse(r"\operatorname{erf} x"), row(vec![Function("erf".into()), id("x")]));
    assert_eq!(parse(r"\bmod"), Function("mod".into()));
    for f in ["cos", "tan", "log", "ln", "exp", "max", "min", "det", "limsup", "liminf", "arctan", "sinh"] {
        assert_eq!(parse(&format!("\\{f}")), Function(f.into()), "{f}");
    }
}

#[test]
fn parses_fences() {
    assert_eq!(
        parse(r"\left( x \right)"),
        Fenced { open: "(".into(), close: ")".into(), body: b(id("x")) }
    );
    assert_eq!(parse(r"\left. x \right|"), Fenced { open: "".into(), close: "|".into(), body: b(id("x")) });
    assert_eq!(parse(r"\left\{ x \right."), Fenced { open: "{".into(), close: "".into(), body: b(id("x")) });
    assert_eq!(parse(r"\left\langle x \right\rangle"), Fenced { open: "⟨".into(), close: "⟩".into(), body: b(id("x")) });
    assert_eq!(parse(r"\left\lfloor x \right\rfloor"), Fenced { open: "⌊".into(), close: "⌋".into(), body: b(id("x")) });
    // Plain brackets also group.
    assert_eq!(parse("(a+b)"), Fenced { open: "(".into(), close: ")".into(), body: b(row(vec![id("a"), op("+"), id("b")])) });
    assert_eq!(parse(r"\{ x \}"), Fenced { open: "{".into(), close: "}".into(), body: b(id("x")) });
    // Unbalanced: closed at the end, never a failure.
    assert_eq!(parse(r"\left( x"), Fenced { open: "(".into(), close: "".into(), body: b(id("x")) });
    assert_eq!(parse("(x"), Fenced { open: "(".into(), close: "".into(), body: b(id("x")) });
    assert_eq!(parse("x)"), row(vec![id("x"), op(")")]));
    // \big delimiters are plain operators.
    assert_eq!(parse(r"\big( x \big)"), row(vec![op("("), id("x"), op(")")]));
}

#[test]
fn parses_greek_symbols_and_unicode() {
    assert_eq!(parse(r"\alpha"), id("α"));
    assert_eq!(parse(r"\Omega"), id("Ω"));
    assert_eq!(parse(r"\varepsilon"), id("ε"));
    assert_eq!(parse("α"), id("α"));
    assert_eq!(parse(r"\leq"), op("≤"));
    assert_eq!(parse(r"\infty"), op("∞"));
    assert_eq!(parse(r"\to"), op("→"));
    assert_eq!(parse(r"\pm"), op("±"));
    assert_eq!(parse(r"\cdot"), op("⋅"));
    assert_eq!(parse("≤"), op("≤"));
    assert_eq!(parse(r"\not="), op("≠"));
    assert_eq!(parse(r"\not\in"), op("∉"));
    assert_eq!(parse("x²"), row(vec![id("x"), op("²")]));
    // A typed combining accent attaches to the letter before it.
    assert_eq!(parse("x\u{302}"), Accent { accent: '\u{302}', body: b(id("x")) });
}

#[test]
fn parses_text_styles_and_alphabets() {
    assert_eq!(parse(r"\text{if } x"), row(vec![Text("if ".into()), id("x")]));
    assert_eq!(parse(r"\text{a{b}c}"), Text("abc".into()));
    assert_eq!(parse(r"\text{50\%}"), Text("50%".into()));
    assert_eq!(parse(r"\mathbf{v}"), Style { bold: true, italic: false, body: b(id("v")) });
    assert_eq!(parse(r"\mathrm{d}"), Style { bold: false, italic: false, body: b(id("d")) });
    assert_eq!(parse(r"\mathit{x}"), Style { bold: false, italic: true, body: b(id("x")) });
    assert_eq!(parse(r"\boldsymbol{\alpha}"), Style { bold: true, italic: true, body: b(id("α")) });
    assert_eq!(parse(r"\mathbb{R}"), id("ℝ"));
    assert_eq!(parse(r"\mathbb{A}"), id("𝔸"));
    assert_eq!(parse(r"\mathcal{L}"), id("ℒ"));
    assert_eq!(parse(r"\mathfrak{g}"), id("𝔤"));
}

#[test]
fn parses_accents_and_bars() {
    for (cmd, c) in [("hat", '\u{302}'), ("bar", '\u{305}'), ("vec", '\u{20D7}'), ("dot", '\u{307}'), ("ddot", '\u{308}'), ("tilde", '\u{303}')] {
        assert_eq!(parse(&format!("\\{cmd}{{x}}")), Accent { accent: c, body: b(id("x")) }, "{cmd}");
    }
    assert_eq!(parse(r"\overline{AB}"), Bar { over: true, body: b(row(vec![id("A"), id("B")])) });
    assert_eq!(parse(r"\underline{x}"), Bar { over: false, body: b(id("x")) });
}

#[test]
fn parses_matrices() {
    let two = vec![vec![id("a"), id("b")], vec![id("c"), id("d")]];
    for (env, kind) in [
        ("matrix", MatrixKind::Plain),
        ("pmatrix", MatrixKind::Paren),
        ("bmatrix", MatrixKind::Bracket),
        ("Bmatrix", MatrixKind::Brace),
        ("vmatrix", MatrixKind::VBar),
        ("Vmatrix", MatrixKind::DoubleBar),
    ] {
        let src = format!("\\begin{{{env}}} a & b \\\\ c & d \\end{{{env}}}");
        assert_eq!(parse(&src), Matrix { kind, rows: two.clone() }, "{env}");
    }
    // A trailing \\ adds no empty row; ragged rows are padded.
    assert_eq!(
        parse(r"\begin{matrix} a & b \\ c \\ \end{matrix}"),
        Matrix { kind: MatrixKind::Plain, rows: vec![vec![id("a"), id("b")], vec![id("c"), row(vec![])]] }
    );
    // A plain matrix inside matching \left( \right) is a pmatrix (the canonical form).
    assert_eq!(
        parse(r"\left( \begin{matrix} 1 \end{matrix} \right)"),
        Matrix { kind: MatrixKind::Paren, rows: vec![vec![num("1")]] }
    );
    // cases: a matrix with a brace on the left only.
    assert_eq!(
        parse(r"\begin{cases} 1 & x \\ 0 & y \end{cases}"),
        Fenced {
            open: "{".into(),
            close: "".into(),
            body: b(Matrix { kind: MatrixKind::Plain, rows: vec![vec![num("1"), id("x")], vec![num("0"), id("y")]] })
        }
    );
    // A matrix with no \end is closed at the end of the input.
    assert_eq!(
        parse(r"\begin{pmatrix} 1 & 2"),
        Matrix { kind: MatrixKind::Paren, rows: vec![vec![num("1"), num("2")]] }
    );
}

#[test]
fn parses_spaces() {
    assert_eq!(parse(r"a\,b"), row(vec![id("a"), Space(3), id("b")]));
    assert_eq!(parse(r"a\quad b"), row(vec![id("a"), Space(18), id("b")]));
    assert_eq!(parse(r"a\qquad b"), row(vec![id("a"), Space(36), id("b")]));
    assert_eq!(parse(r"a\!b"), row(vec![id("a"), Space(-3), id("b")]));
    assert_eq!(parse("a~b"), row(vec![id("a"), Space(6), id("b")]));
    assert_eq!(parse(r"a\;b\:c"), row(vec![id("a"), Space(5), id("b"), Space(4), id("c")]));
}

#[test]
fn unknown_commands_are_warnings() {
    let n = parse(r"\foo{x} + 1");
    assert_eq!(n, row(vec![Error("foo".into()), id("x"), op("+"), num("1")]));
    let l = layout(&n, 12.0);
    assert_eq!(l.warnings, vec!["unknown command \\foo".to_string()]);
    let errs = l.items.iter().filter(|i| matches!(i, MathItem::Glyph { error: true, .. })).count();
    assert_eq!(errs, 1);
    // An unknown environment is flagged too, but its cells are kept.
    let n = parse(r"\begin{weird} a & b \end{weird}");
    assert!(matches!(&n, Row(v) if v[0] == Error("begin{weird}".into())));
    // Known input has no warnings.
    assert!(layout(&parse(CORPUS[0]), 12.0).warnings.is_empty());
    assert!(to_mathml(&parse(r"\foo")).contains("<merror>"));
}

#[test]
fn escapes_parse_as_symbols() {
    assert_eq!(parse(r"\%"), op("%"));
    assert_eq!(parse(r"\&"), op("&"));
    assert_eq!(parse(r"\_"), op("_"));
    assert_eq!(parse(r"\backslash"), op("\\"));
    assert_eq!(parse(r"\lbrace x \rbrace"), row(vec![op("{"), id("x"), op("}")]));
    assert_eq!(parse("\\"), op("\\"));
}

#[test]
fn corpus_parses_cleanly() {
    assert!(CORPUS.len() >= 40);
    for src in CORPUS {
        let n = parse(src);
        let l = layout(&n, 12.0);
        assert!(l.warnings.is_empty(), "{src}: {:?}", l.warnings);
        assert!(!matches!(n, Row(ref v) if v.is_empty()), "{src}");
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Round trips
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn omml_round_trip_gives_equal_tree() {
    for src in CORPUS {
        let a = parse(src);
        let omml = to_omml(&a);
        let lin = from_omml(&omml);
        let back = parse(&lin);
        assert_eq!(back, a, "\nsource: {src}\nomml:   {omml}\nlinear: {lin}");
        // The display form reads back the same.
        assert_eq!(parse(&from_omml(&to_omml_para(&a))), a, "{src} (oMathPara)");
        // And a second trip is stable.
        assert_eq!(from_omml(&to_omml(&back)), lin, "{src} (second trip)");
    }
}

#[test]
fn omml_round_trip_of_edge_cases() {
    for src in [
        r"\foo + x",
        r"\text{a {b} \\ c}",
        r"\text{x^2_y}",
        r"\&\%\_\{\}",
        "12 34",
        "1.5.2",
        r"x^{}",
        r"{}_a^b X",
        r"\sqrt[]{x}",
        r"\frac{}{}",
        r"\left( \right)",
        r"\left. \right.",
        r"(a]",
        r"\begin{matrix}\end{matrix}",
        r"\begin{pmatrix} 1 & 2 \\ 3 \end{pmatrix}",
        r"\sin \cos x",
        r"\lim_{n} \sup_{k} a",
        r"\limsup_{n\to\infty} a_n",
        r"\sum \sum_{j} x",
        r"\int",
        r"a \lt b",
        r"\mathbf{x + y}",
        r"\mathrm{sin}",
        r"x'' + x' = 0",
        r"\hat{\hat{x}}",
        r"\vec{AB}",
        "ℝ ⊂ ℂ",
        "x\u{302}",
        r"\not\equiv",
        r"\binom{n}{k}^2",
        r"\{ a \} \}",
        r"a \\ b",
        r"\backslash",
    ] {
        let a = parse(src);
        let lin = from_omml(&to_omml(&a));
        assert_eq!(parse(&lin), a, "\nsource: {src}\nlinear: {lin}");
    }
}

// ---------------------------------------------------------------------------------------------------------------
// XML output
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn mathml_and_omml_are_well_formed() {
    let extra = [r#"\text{<a & b> "q"}"#, "a < b > c & d", r"\foo", r"\left< x \right>", "\u{1}\u{FFFF}x"];
    for src in CORPUS.iter().copied().chain(extra) {
        let n = parse(src);
        let ml = to_mathml(&n);
        assert!(ml.starts_with("<math xmlns=\"http://www.w3.org/1998/Math/MathML\""), "{ml}");
        assert_well_formed(&ml);
        let om = to_omml(&n);
        assert!(om.starts_with("<m:oMath xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\""));
        assert_well_formed(&om);
        let para = to_omml_para(&n);
        assert!(para.starts_with("<m:oMathPara"));
        assert_well_formed(&para);
    }
}

#[test]
fn mathml_uses_the_expected_elements() {
    let ml = to_mathml(&parse(CORPUS[0]));
    for tag in ["<mi>x</mi>", "<mo>=</mo>", "<mfrac>", "<msqrt>", "<msup>", "<mn>2</mn>", "<mo>±</mo>"] {
        assert!(ml.contains(tag), "{tag} in {ml}");
    }
    let ml = to_mathml(&parse(r"\sum_{i=1}^n i + \int_0^1 f"));
    assert!(ml.contains("<munderover>") && ml.contains("<msubsup>"), "{ml}");
    let ml = to_mathml(&parse(r"\begin{pmatrix} 1 \end{pmatrix}"));
    assert!(ml.contains("<mtable><mtr><mtd><mn>1</mn></mtd></mtr></mtable>"), "{ml}");
    let ml = to_mathml(&parse(r"\sqrt[3]{x}"));
    assert!(ml.contains("<mroot><mrow><mi>x</mi></mrow><mrow><mn>3</mn></mrow></mroot>"), "{ml}");
    let ml = to_mathml(&parse(r"\sin x"));
    assert!(ml.contains("<mi>sin</mi><mo>&#x2061;</mo><mi>x</mi>"), "{ml}");
    let ml = to_mathml(&parse(r"\text{a<b}"));
    assert!(ml.contains("<mtext>a&lt;b</mtext>"), "{ml}");
}

#[test]
fn omml_matches_word_element_names() {
    let om = to_omml(&parse(r"\frac{a}{b}"));
    assert!(om.contains("<m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><m:t>b</m:t></m:r></m:den></m:f>"), "{om}");

    let om = to_omml(&parse("x^2"));
    assert!(om.contains("<m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup>"), "{om}");

    let om = to_omml(&parse("x_i"));
    assert!(om.contains("<m:sSub><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sub><m:r><m:t>i</m:t></m:r></m:sub></m:sSub>"), "{om}");

    let om = to_omml(&parse("x_i^2"));
    assert!(om.contains("<m:sSubSup><m:e>") && om.contains("</m:sub><m:sup>"), "{om}");

    let om = to_omml(&parse(r"\sqrt[3]{x}"));
    assert!(om.contains("<m:rad><m:radPr></m:radPr><m:deg><m:r><m:t>3</m:t></m:r></m:deg><m:e><m:r><m:t>x</m:t></m:r></m:e></m:rad>"), "{om}");
    let om = to_omml(&parse(r"\sqrt{x}"));
    assert!(om.contains("<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/><m:e>"), "{om}");

    let om = to_omml(&parse(r"\sum_{i=1}^{n} i"));
    assert!(om.contains("<m:nary><m:naryPr><m:chr m:val=\"∑\"/><m:limLoc m:val=\"undOvr\"/></m:naryPr>"), "{om}");
    assert!(om.contains("<m:sub><m:r><m:t>i=1</m:t></m:r></m:sub><m:sup><m:r><m:t>n</m:t></m:r></m:sup><m:e><m:r><m:t>i</m:t></m:r></m:e></m:nary>"), "{om}");
    let om = to_omml(&parse(r"\int_0^1 f"));
    assert!(om.contains("<m:chr m:val=\"∫\"/><m:limLoc m:val=\"subSup\"/>"), "{om}");
    let om = to_omml(&parse(r"\sum x"));
    assert!(om.contains("<m:subHide m:val=\"1\"/><m:supHide m:val=\"1\"/>"), "{om}");

    let om = to_omml(&parse(r"\left[ x \right]"));
    assert!(om.contains("<m:d><m:dPr><m:begChr m:val=\"[\"/><m:endChr m:val=\"]\"/></m:dPr><m:e><m:r><m:t>x</m:t></m:r></m:e></m:d>"), "{om}");

    let om = to_omml(&parse(r"\begin{bmatrix} 1 & 2 \\ 3 & 4 \end{bmatrix}"));
    assert!(om.contains("<m:d><m:dPr><m:begChr m:val=\"[\"/><m:endChr m:val=\"]\"/></m:dPr><m:e><m:m>"), "{om}");
    assert!(om.contains("<m:mcs><m:mc><m:mcPr><m:count m:val=\"2\"/>"), "{om}");
    assert!(om.contains("<m:mr><m:e><m:r><m:t>1</m:t></m:r></m:e><m:e><m:r><m:t>2</m:t></m:r></m:e></m:mr>"), "{om}");
    assert_eq!(om.matches("<m:mr>").count(), 2);

    let om = to_omml(&parse(r"\sin x"));
    assert!(om.contains("<m:func><m:fName><m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><m:t>sin</m:t></m:r></m:fName><m:e><m:r><m:t>x</m:t></m:r></m:e></m:func>"), "{om}");
    let om = to_omml(&parse(r"\lim_{x\to 0} f"));
    assert!(om.contains("<m:func><m:fName><m:limLow><m:e>") && om.contains("<m:lim><m:r><m:t>x→0</m:t></m:r></m:lim></m:limLow></m:fName>"), "{om}");

    let om = to_omml(&parse(r"\hat{x}"));
    assert!(om.contains("<m:acc><m:accPr><m:chr m:val=\"\u{302}\"/></m:accPr><m:e><m:r><m:t>x</m:t></m:r></m:e></m:acc>"), "{om}");
    let om = to_omml(&parse(r"\vec{v}"));
    assert!(om.contains("<m:chr m:val=\"\u{20D7}\"/>"), "{om}");

    let om = to_omml(&parse(r"\binom{n}{k}"));
    assert!(om.contains("<m:d><m:dPr><m:begChr m:val=\"(\"/><m:endChr m:val=\")\"/></m:dPr><m:e><m:f><m:fPr><m:type m:val=\"noBar\"/></m:fPr>"), "{om}");

    let om = to_omml(&parse(r"\text{if } x"));
    assert!(om.contains("<m:r><m:rPr><m:nor/></m:rPr><m:t xml:space=\"preserve\">if </m:t></m:r>"), "{om}");
    let om = to_omml(&parse(r"\mathbf{v}"));
    assert!(om.contains("<m:r><m:rPr><m:sty m:val=\"b\"/></m:rPr><m:t>v</m:t></m:r>"), "{om}");
    let om = to_omml(&parse(r"\overline{x}"));
    assert!(om.contains("<m:bar><m:barPr><m:pos m:val=\"top\"/></m:barPr><m:e>"), "{om}");

    let para = to_omml_para(&parse("x"));
    assert!(para.starts_with("<m:oMathPara xmlns:m=") && para.contains("<m:oMath><m:r><m:t>x</m:t></m:r></m:oMath></m:oMathPara>"), "{para}");
}

// ---------------------------------------------------------------------------------------------------------------
// Reading Word's OMML
// ---------------------------------------------------------------------------------------------------------------

/// The quadratic formula the way Word 365 saves it (run properties, control properties, w: namespace).
const WORD_QUADRATIC: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<m:oMathPara xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <m:oMath>
    <m:r><w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/></w:rPr><m:t>x</m:t></m:r>
    <m:r><w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/></w:rPr><m:t>=</m:t></m:r>
    <m:f>
      <m:fPr><m:ctrlPr><w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/><w:i/></w:rPr></m:ctrlPr></m:fPr>
      <m:num>
        <m:r><w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/></w:rPr><m:t>-b±</m:t></m:r>
        <m:rad>
          <m:radPr><m:degHide m:val="1"/><m:ctrlPr><w:rPr><w:i/></w:rPr></m:ctrlPr></m:radPr>
          <m:deg/>
          <m:e>
            <m:sSup>
              <m:sSupPr><m:ctrlPr><w:rPr><w:i/></w:rPr></m:ctrlPr></m:sSupPr>
              <m:e><m:r><m:t>b</m:t></m:r></m:e>
              <m:sup><m:r><m:t>2</m:t></m:r></m:sup>
            </m:sSup>
            <m:r><m:t>-4ac</m:t></m:r>
          </m:e>
        </m:rad>
      </m:num>
      <m:den><m:r><m:t>2a</m:t></m:r></m:den>
    </m:f>
  </m:oMath>
</m:oMathPara>"#;

#[test]
fn reads_word_style_omml() {
    let lin = from_omml(WORD_QUADRATIC);
    assert_eq!(parse(&lin), parse(CORPUS[0]), "{lin}");

    // A sum, a function with a limit, a delimiter with defaults, a matrix, an accent and plain text.
    let word = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
      <m:nary><m:naryPr><m:chr m:val="∑"/><m:limLoc m:val="undOvr"/><m:ctrlPr/></m:naryPr>
        <m:sub><m:r><m:t>k=1</m:t></m:r></m:sub><m:sup><m:r><m:t>n</m:t></m:r></m:sup>
        <m:e><m:r><m:t>k</m:t></m:r></m:e></m:nary>
      <m:r><m:t>+</m:t></m:r>
      <m:func><m:funcPr><m:ctrlPr/></m:funcPr>
        <m:fName><m:limLow><m:limLowPr><m:ctrlPr/></m:limLowPr>
          <m:e><m:r><m:rPr><m:sty m:val="p"/></m:rPr><m:t>lim</m:t></m:r></m:e>
          <m:lim><m:r><m:t>x→0</m:t></m:r></m:lim></m:limLow></m:fName>
        <m:e><m:r><m:t>f</m:t></m:r></m:e></m:func>
      <m:d><m:dPr><m:ctrlPr/></m:dPr><m:e><m:r><m:t>a</m:t></m:r></m:e></m:d>
      <m:d><m:dPr><m:begChr m:val="["/><m:endChr m:val="]"/><m:ctrlPr/></m:dPr>
        <m:e><m:m><m:mPr><m:mcs><m:mc><m:mcPr><m:count m:val="2"/><m:mcJc m:val="center"/></m:mcPr></m:mc></m:mcs><m:ctrlPr/></m:mPr>
          <m:mr><m:e><m:r><m:t>1</m:t></m:r></m:e><m:e><m:r><m:t>2</m:t></m:r></m:e></m:mr>
          <m:mr><m:e><m:r><m:t>3</m:t></m:r></m:e><m:e><m:r><m:t>4</m:t></m:r></m:e></m:mr></m:m></m:e></m:d>
      <m:acc><m:accPr><m:chr m:val="̇"/><m:ctrlPr/></m:accPr><m:e><m:r><m:t>y</m:t></m:r></m:e></m:acc>
      <m:r><m:rPr><m:nor/></m:rPr><m:t xml:space="preserve"> for all </m:t></m:r>
      <m:nary><m:naryPr><m:subHide m:val="1"/><m:supHide m:val="1"/></m:naryPr><m:sub/><m:sup/><m:e><m:r><m:t>g</m:t></m:r></m:e></m:nary>
    </m:oMath>"#;
    let lin = from_omml(word);
    let expected = parse(
        r"\sum_{k=1}^{n} k + \lim_{x \to 0} f (a) \begin{bmatrix} 1 & 2 \\ 3 & 4 \end{bmatrix} \dot{y} \text{ for all } \int g",
    );
    assert_eq!(parse(&lin), expected, "{lin}");

    // A fragment without oMath, a bare run, plain text and junk all give something sensible.
    assert_eq!(from_omml("<m:r><m:t>x+1</m:t></m:r>"), "x+1");
    assert_eq!(from_omml("x + 1"), "x+1");
    assert_eq!(from_omml("<m:r><m:t>a</m:t>"), "a");
    assert_eq!(from_omml(""), "");
    // Two equations in one paragraph become two rows.
    let two = r#"<m:oMathPara xmlns:m="x"><m:oMath><m:r><m:t>a</m:t></m:r></m:oMath><m:oMath><m:r><m:t>b</m:t></m:r></m:oMath></m:oMathPara>"#;
    assert_eq!(from_omml(two), r"a \\ b");
}

#[test]
fn reads_word_omml_variants() {
    // Bars, an n-th root, a pre-script, a box and a linear fraction.
    let cases = [
        (r#"<m:bar><m:barPr><m:pos m:val="top"/></m:barPr><m:e><m:r><m:t>z</m:t></m:r></m:e></m:bar>"#, r"\overline{z}"),
        (r#"<m:bar><m:e><m:r><m:t>z</m:t></m:r></m:e></m:bar>"#, r"\underline{z}"),
        (r#"<m:rad><m:deg><m:r><m:t>3</m:t></m:r></m:deg><m:e><m:r><m:t>8</m:t></m:r></m:e></m:rad>"#, r"\sqrt[3]{8}"),
        (r#"<m:f><m:fPr><m:type m:val="lin"/></m:fPr><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><m:t>b</m:t></m:r></m:den></m:f>"#, "a/b"),
        (r#"<m:box><m:e><m:r><m:t>q</m:t></m:r></m:e></m:box>"#, "q"),
        (r#"<m:sSub><m:e><m:r><m:t>a</m:t></m:r></m:e><m:sub><m:r><m:t>ij</m:t></m:r></m:sub></m:sSub>"#, "a_{ij}"),
        (r#"<m:r><m:rPr><m:scr m:val="double-struck"/></m:rPr><m:t>R</m:t></m:r>"#, "ℝ"),
        (r#"<m:d><m:dPr><m:begChr m:val="|"/><m:endChr m:val="|"/></m:dPr><m:e><m:r><m:t>x</m:t></m:r></m:e></m:d>"#, r"\left| x \right|"),
        (r#"<m:d><m:dPr><m:begChr m:val=""/><m:endChr m:val="|"/></m:dPr><m:e><m:r><m:t>x</m:t></m:r></m:e></m:d>"#, r"\left. x \right|"),
    ];
    for (xml, expected) in cases {
        let lin = from_omml(xml);
        assert_eq!(parse(&lin), parse(expected), "{xml} -> {lin}");
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn layout_is_sane_for_the_corpus() {
    for src in CORPUS {
        let l = layout(&parse(src), 12.0);
        layout_ok(&l);
        assert!(l.width > 0.0, "{src}");
        assert!(height(&l) > 0.0, "{src}");
        assert!(!l.items.is_empty(), "{src}");
    }
    let empty = layout(&parse(""), 12.0);
    layout_ok(&empty);
    assert!(empty.items.is_empty());
}

#[test]
fn fraction_is_taller_than_its_parts() {
    let a = layout(&parse("a"), 12.0);
    let f = layout(&parse(r"\frac{a}{b}"), 12.0);
    assert!(height(&f) > 2.0 * height(&a), "{} vs {}", height(&f), height(&a));
    assert!(f.ascent > a.ascent && f.descent > a.descent);
    // Numerator above the baseline, denominator below.
    let (_, ya, _) = glyph(&f, "a");
    let (_, yb, _) = glyph(&f, "b");
    assert!(ya < 0.0 && yb > 0.0, "{ya} {yb}");
    // There is a bar.
    assert!(f.items.iter().any(|i| matches!(i, MathItem::Line { .. })));
    // A nested fraction is taller still, and its inner parts are smaller.
    let nf = layout(&parse(r"\frac{\frac{a}{b}}{c}"), 12.0);
    assert!(height(&nf) > height(&f));
    assert!(glyph(&nf, "a").2 < glyph(&nf, "c").2 || glyph(&nf, "a").2 <= 12.0);
}

#[test]
fn scripts_are_raised_and_lowered() {
    let l = layout(&parse("x^2"), 12.0);
    let (xx, xy, xs) = glyph(&l, "x");
    let (sx, sy, ss) = glyph(&l, "2");
    assert_eq!(xy, 0.0);
    assert!(sy < 0.0, "superscript raised: {sy}");
    assert!(sx > xx && ss < xs, "after and smaller");

    let l = layout(&parse("x_2"), 12.0);
    let (_, sy, ss) = glyph(&l, "2");
    assert!(sy > 0.0 && ss < 12.0, "subscript lowered: {sy}");

    let l = layout(&parse("x_i^2"), 12.0);
    assert!(glyph(&l, "2").1 < 0.0 && glyph(&l, "i").1 > 0.0);
    assert!(glyph(&l, "2").1 < glyph(&l, "i").1);
}

#[test]
fn sum_with_limits_is_taller_than_without() {
    let plain = layout(&parse(r"\sum x"), 12.0);
    let lim = layout(&parse(r"\sum_{i=1}^{n} x"), 12.0);
    assert!(height(&lim) > height(&plain), "{} vs {}", height(&lim), height(&plain));
    // The limits sit under and over the operator, not beside it.
    let (ox, oy, _) = glyph(&lim, "∑");
    let (nx, ny, _) = glyph(&lim, "n");
    assert!(ny < oy && (nx - ox).abs() < 12.0);
    // Integrals keep their limits at the side.
    let int = layout(&parse(r"\int_0^1 x"), 12.0);
    let (ix, _, _) = glyph(&int, "∫");
    assert!(glyph(&int, "1").0 > ix);
}

#[test]
fn roots_fences_matrices_and_accents_lay_out() {
    let r = layout(&parse(r"\sqrt{x}"), 12.0);
    assert!(r.items.iter().any(|i| matches!(i, MathItem::Radical { .. })));
    assert!(r.width > layout(&parse("x"), 12.0).width);
    let ri = layout(&parse(r"\sqrt[3]{x}"), 12.0);
    assert!(glyph(&ri, "3").2 < 12.0);

    let small = layout(&parse(r"\left( x \right)"), 12.0);
    let tall = layout(&parse(r"\left( \frac{\frac{a}{b}}{\frac{c}{d}} \right)"), 12.0);
    assert!(height(&tall) > height(&small));
    assert!(tall.items.iter().any(|i| matches!(i, MathItem::Polyline { .. })), "stretched parentheses");

    let m = layout(&parse(r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}"), 12.0);
    let one = glyph(&m, "1");
    let four = glyph(&m, "4");
    assert!(four.0 > one.0 && four.1 > one.1, "4 is right of and below 1");

    let a = layout(&parse(r"\hat{x}"), 12.0);
    assert!(a.ascent > layout(&parse("x"), 12.0).ascent);
}

#[test]
fn layout_scales_and_survives_odd_input() {
    let n = parse(CORPUS[0]);
    let a = layout(&n, 12.0);
    let b2 = layout(&n, 24.0);
    assert!((b2.width / a.width - 2.0).abs() < 0.01);
    for size in [0.0, -5.0, f32::NAN, f32::INFINITY, 1e30] {
        layout_ok(&layout(&n, size));
    }
    // A caller's measure that returns nonsense falls back to the built-in widths.
    let bad = |_: &str, _: f32, _: bool, _: bool| f32::NAN;
    let l = layout_with(&n, 12.0, &bad);
    layout_ok(&l);
    assert!(l.width > 0.0);
    let wide = |t: &str, s: f32, _: bool, _: bool| t.chars().count() as f32 * s;
    assert!(layout_with(&n, 12.0, &wide).width > a.width);
    assert!(builtin_measure("x", 10.0, true, false) > 0.0);
}

// ---------------------------------------------------------------------------------------------------------------
// Plain text
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn linear_text_examples() {
    let t = |s: &str| to_linear_text(&parse(s));
    assert_eq!(t("x^2+y^2"), "x² + y²");
    assert_eq!(t("x^2+y^2=r^2"), "x² + y² = r²");
    assert_eq!(t(r"\frac{a}{b}"), "a/b");
    assert_eq!(t(r"\frac{a+b}{c}"), "(a + b)/c");
    assert_eq!(t(r"\frac{1}{1+x}"), "1/(1 + x)");
    assert_eq!(t(r"\sqrt{x}"), "√x");
    assert_eq!(t(r"\sqrt{x+1}"), "√(x + 1)");
    assert_eq!(t(r"\sqrt[3]{x}"), "∛x");
    assert_eq!(t("x_1"), "x₁");
    assert_eq!(t("x_{ij}"), "x_(ij)");
    assert_eq!(t(r"e^{i\pi}"), "e^(iπ)");
    assert_eq!(t(r"\sin x"), "sin x");
    assert_eq!(t(r"\alpha \leq \beta"), "α ≤ β");
    assert_eq!(t(r"\binom{n}{k}"), "C(n, k)");
    assert_eq!(t(r"\begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}"), "(1, 2; 3, 4)");
    assert_eq!(t(r"\text{area} = \pi r^2"), "area = πr²");
    assert_eq!(t(r"\left( x \right)"), "(x)");
    assert_eq!(t(r"\sum_{i=1}^{n} i"), "∑_(i=1)ⁿ i");
    assert_eq!(t("f'(x)"), "f′(x)");
    assert_eq!(t(r"\hat{x}"), "x\u{302}");
    for src in CORPUS {
        let s = to_linear_text(&parse(src));
        assert!(!s.is_empty() && !s.starts_with(' ') && !s.ends_with(' ') && !s.contains("  "), "{src}: {s:?}");
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Robustness
// ---------------------------------------------------------------------------------------------------------------

const ALPHABET: &[&str] = &[
    "\\", "{", "}", "^", "_", "&", "a", "x", "1", "2", " ", "(", ")", "[", "]", "'", ".", "|", "<", "+", "-", "=",
    "\\frac", "\\sqrt", "\\sum", "\\int", "\\left", "\\right", "\\begin{matrix}", "\\end{matrix}", "\\begin{pmatrix}",
    "\\end{pmatrix}", "\\\\", "\\text{", "\\mathbf", "\\hat", "\\vec", "\\lim", "\\sin", "\\alpha", "\\binom", "\\{",
    "\\}", "\\,", "\\quad", "\\foo", "\\not", "\\operatorname", "\\mathbb", "\\begin{cases}", "\\end", "\\begin",
    "\\limits", "\\big", "√", "∑", "²", "α", "\u{302}", "\u{338}", "&amp;", "<m:r>", "\u{0}", "\\left.", "\\right.",
];

#[test]
fn fuzz_never_panics_and_round_trips() {
    on_small_stack(|| {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let start = Instant::now();
        let mut mismatches = Vec::new();
        for i in 0..10_000 {
            let len = rng.below(24);
            let src: String = (0..len).map(|_| ALPHABET[rng.below(ALPHABET.len())]).collect();
            let n = parse(&src);
            layout_ok(&layout(&n, 12.0));
            let _ = to_linear_text(&n);
            let ml = to_mathml(&n);
            let om = to_omml(&n);
            // Well-formedness of every 10th output keeps the test quick.
            if i % 10 == 0 {
                assert_well_formed(&ml);
                assert_well_formed(&om);
            }
            let back = parse(&from_omml(&om));
            // Random input may change shape on the first save (a style moves onto the runs it covers), but it must
            // keep the same structure, and a second save must change nothing. Word has no unknown environments, so
            // `\begin{foo}` is not expected to survive.
            let same = back == n || (unstyled(&back) == unstyled(&n) && parse(&from_omml(&to_omml(&back))) == back);
            if !same && !format!("{n:?}").contains("Error(\"begin{") && mismatches.len() < 5 {
                mismatches.push(src.clone());
            }
            // Reading arbitrary text as OMML never panics.
            let _ = from_omml(&src);
        }
        assert!(start.elapsed() < Duration::from_secs(60), "fuzzing took {:?}", start.elapsed());
        assert!(mismatches.is_empty(), "round trip differs for {mismatches:?}");
    });
}

#[test]
fn deep_nesting_is_capped() {
    on_small_stack(|| {
        let cases = [
            "{".repeat(10_000),
            "\\frac{".repeat(5_000),
            "\\frac".repeat(5_000),
            "\\sqrt".repeat(5_000),
            "\\sqrt[".repeat(5_000),
            "(".repeat(10_000),
            "\\left(".repeat(5_000),
            "x^".repeat(5_000),
            "x^{".repeat(5_000),
            "_{".repeat(5_000),
            "\\hat{".repeat(5_000),
            "\\mathbf{".repeat(5_000),
            "\\begin{matrix}".repeat(3_000),
            "\\not".repeat(5_000),
            "\\text{".repeat(5_000),
            "x'".repeat(5_000),
            format!("{}x{}", "{".repeat(10_000), "}".repeat(10_000)),
            "x\u{302}".repeat(2_000) + &"\u{302}".repeat(5_000),
        ];
        for src in &cases {
            let start = Instant::now();
            eprintln!("CASE {}", &src.chars().take(12).collect::<String>());
            let n = parse(src);
            let l = layout(&n, 12.0);
            layout_ok(&l);
            let _ = to_linear_text(&n);
            assert_well_formed(&to_mathml(&n));
            let om = to_omml(&n);
            assert_well_formed(&om);
            let lin = from_omml(&om);
            let _ = parse(&lin);
            assert!(start.elapsed() < Duration::from_secs(20), "{}… took {:?}", &src[..20.min(src.len())], start.elapsed());
        }
        // Deep OMML is read without overflowing either.
        eprintln!("CASE omml");
        let deep = format!(
            "<m:oMath>{}<m:r><m:t>x</m:t></m:r>{}</m:oMath>",
            "<m:f><m:num>".repeat(5_000),
            "</m:num></m:f>".repeat(5_000)
        );
        let lin = from_omml(&deep);
        assert!(lin.contains('x'));
        let _ = parse(&lin);
        let deep_d = format!("{}x{}", "<m:d><m:e>".repeat(2_000), "</m:e></m:d>".repeat(2_000));
        let _ = parse(&from_omml(&deep_d));
    });
}

#[test]
fn long_flat_input_is_fast() {
    let src = r"x^2 + \frac{a}{b} - \sqrt{y} \cdot ".repeat(2_000);
    let start = Instant::now();
    let n = parse(&src);
    let _ = layout(&n, 12.0);
    let om = to_omml(&n);
    let back = parse(&from_omml(&om));
    assert_eq!(back, n);
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
}

