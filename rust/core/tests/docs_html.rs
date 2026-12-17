//! HTML export and import of the plain document model: round trips, tag soup, escaping and robustness.

use documents_core::docs::html::{from_html, to_html};
use documents_core::docs::*;
use quick_xml::events::Event;

fn run(text: &str) -> Run {
    Run::new(text)
}

fn para(style: ParaStyle, runs: Vec<Run>) -> Block {
    Block::Para(Paragraph { style, runs, ..Default::default() })
}

fn p(text: &str) -> Block {
    Block::Para(Paragraph::new(ParaStyle::Body, text))
}

fn list(style: ParaStyle, level: u8, text: &str) -> Block {
    Block::Para(Paragraph { style, level, runs: vec![run(text)], ..Default::default() })
}

fn paras(doc: &Document) -> Vec<&Paragraph> {
    doc.blocks.iter().filter_map(|b| if let Block::Para(p) = b { Some(p) } else { None }).collect()
}

fn texts(doc: &Document) -> Vec<String> {
    paras(doc).iter().map(|p| p.text()).collect()
}

/// Fails unless `s` is well-formed XML with one root, known entity references and unique attributes.
fn check_xml(name: &str, s: &str) {
    let mut r = quick_xml::Reader::from_str(s);
    r.config_mut().check_end_names = true;
    let (mut depth, mut roots) = (0i32, 0);
    loop {
        let ev = r.read_event().unwrap_or_else(|e| panic!("{name}: {e} at byte {}", r.buffer_position()));
        let is_start = matches!(ev, Event::Start(_));
        match ev {
            Event::Start(e) | Event::Empty(e) => {
                if depth == 0 {
                    roots += 1;
                }
                for a in e.attributes().with_checks(true) {
                    let a = a.unwrap_or_else(|err| panic!("{name}: bad attribute: {err}"));
                    a.normalized_value(quick_xml::XmlVersion::Implicit1_0).unwrap_or_else(|err| panic!("{name}: bad attribute value: {err}"));
                }
                if is_start {
                    depth += 1;
                }
            }
            Event::End(_) => depth -= 1,
            Event::GeneralRef(g) => {
                let ok = g.is_char_ref() && g.resolve_char_ref().ok().flatten().is_some()
                    || quick_xml::escape::resolve_predefined_entity(&g).is_some();
                assert!(ok, "{name}: unknown entity &{};", &*g);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    assert_eq!(depth, 0, "{name}: unclosed elements");
    assert_eq!(roots, 1, "{name}: one root element");
}

/// A document using every feature the HTML round trip keeps.
fn rich_doc() -> Document {
    let fmt = |f: &dyn Fn(&mut Run), text: &str| {
        let mut r = run(text);
        f(&mut r);
        r
    };
    let blocks = vec![
        para(ParaStyle::Title, vec![run("The Book")]),
        para(ParaStyle::Subtitle, vec![run("A subtitle")]),
        Block::Para(Paragraph { style: ParaStyle::Heading(1), runs: vec![run("Chapter one")], bookmarks: vec!["intro".into()], ..Default::default() }),
        para(
            ParaStyle::Body,
            vec![
                run("Plain "),
                fmt(&|r| r.bold = true, "bold"),
                run(" "),
                fmt(&|r| r.italic = true, "italic"),
                run(" "),
                fmt(&|r| r.underline = Underline::Single, "under"),
                run(" "),
                fmt(&|r| r.underline = Underline::Double, "double"),
                run(" "),
                fmt(&|r| r.underline = Underline::Wavy, "wavy"),
                run(" "),
                fmt(&|r| r.strike = true, "struck"),
                run(" "),
                fmt(&|r| r.double_strike = true, "twice"),
                run(" x"),
                fmt(&|r| r.vert = 1, "2"),
                run(" H"),
                fmt(&|r| r.vert = 2, "2"),
                run("O "),
                fmt(&|r| { r.color = 0xFFFF0000; r.size = 14.0; r.font = Some("Noto Serif".into()) }, "red"),
                run(" "),
                fmt(&|r| r.highlight = 0xFFFFFF00, "marked"),
                run(" "),
                fmt(&|r| r.small_caps = true, "small caps"),
                run(" "),
                fmt(&|r| { r.all_caps = true; r.spacing = 2.0 }, "caps"),
                run(" "),
                fmt(&|r| { r.bold = true; r.italic = true; r.link = Some("https://example.com/?a=1&b=\"2\"".into()) }, "a link"),
                run(" and "),
                fmt(&|r| r.link = Some("#intro".into()), "back"),
                run("."),
            ],
        ),
        Block::Para(Paragraph { align: 1, runs: vec![run("Centred")], ..Default::default() }),
        Block::Para(Paragraph {
            align: 3,
            indent: 36.0,
            right_indent: 18.0,
            first_line: -18.0,
            before: Some(6.0),
            after: Some(12.0),
            line: Some(1.5),
            shading: 0xFFEEEEEE,
            borders: Borders { bottom: BorderLine { width: 1.0, color: 0xFF000000, style: 0 }, ..Default::default() },
            runs: vec![run("Indented and justified.")],
            ..Default::default()
        }),
        Block::Para(Paragraph::new(ParaStyle::Heading(2), "Lists")),
        list(ParaStyle::Bullet, 0, "one"),
        list(ParaStyle::Bullet, 1, "one.a"),
        list(ParaStyle::Bullet, 1, "one.b"),
        list(ParaStyle::Bullet, 0, "two"),
        list(ParaStyle::Number, 0, "first"),
        list(ParaStyle::Number, 2, "deep"),
        list(ParaStyle::Number, 0, "second"),
        p("After the list."),
        Block::Para(Paragraph::new(ParaStyle::Quote, "Quoted text.")),
        Block::Para(Paragraph::new(ParaStyle::Quote, "More quote.")),
        Block::Para(Paragraph::new(ParaStyle::Code, "fn main() {")),
        Block::Para(Paragraph::new(ParaStyle::Code, "    let a = 1 < 2 && 3 > 2;")),
        Block::Para(Paragraph::new(ParaStyle::Code, "")),
        Block::Para(Paragraph::new(ParaStyle::Code, "}")),
        Block::Para(Paragraph::new(ParaStyle::Custom("MyStyle".into()), "Custom styled")),
        p("Two  spaces and a\ttab"),
        Block::Para(Paragraph::new(ParaStyle::Body, "line one\nline two")),
        p(""),
        Block::Equation("x = (-b ± √(b^2 - 4ac)) / 2a".into()),
        p("Footnote here¹ and there²."),
    ];
    Document {
        blocks,
        title: "The Book".into(),
        author: "A. Writer".into(),
        language: "en-GB".into(),
        footnotes: vec!["First note.".into(), "Second note.".into()],
        endnotes: vec!["An endnote.".into()],
        ..Default::default()
    }
}

fn table_doc() -> Table {
    // 4 columns: a header row, a cell spanning two columns, a cell spanning two rows.
    let mut rows = vec![
        TableRow { header: true, cells: vec![Cell::with_text("H1"), Cell::with_text("H2"), Cell::with_text("H3"), Cell::with_text("H4")], height: 0.0 },
        TableRow { cells: vec![Cell::with_text("wide"), Cell::default(), Cell::with_text("tall"), Cell::with_text("c")], ..Default::default() },
        TableRow { cells: vec![Cell::with_text("x"), Cell::with_text("y"), Cell::default(), Cell::with_text("z")], ..Default::default() },
    ];
    rows[1].cells[0].col_span = 2;
    rows[1].cells[1].covered = true;
    rows[1].cells[2].row_span = 2;
    rows[1].cells[2].shading = 0xFF336699;
    rows[1].cells[2].v_align = 1;
    rows[2].cells[2].covered = true;
    rows[2].cells[3].v_align = 2;
    rows[2].cells[0].paras = vec![
        Paragraph { runs: vec![Run { bold: true, ..run("bold") }], ..Default::default() },
        Paragraph::new(ParaStyle::Bullet, "item"),
    ];
    Table { rows, ..Default::default() }
}

#[test]
fn round_trip_keeps_blocks() {
    let mut doc = rich_doc();
    doc.blocks.insert(20, Block::Table(table_doc()));
    for xhtml in [false, true] {
        let html = to_html(&doc, xhtml);
        if xhtml {
            check_xml("to_html(xhtml)", &html);
        }
        let back = from_html(&html);
        assert_eq!(back.title, "The Book");
        assert_eq!(back.author, "A. Writer");
        assert_eq!(back.language, "en-GB");
        assert_eq!(back.footnotes, doc.footnotes, "xhtml={xhtml}");
        assert_eq!(back.endnotes, doc.endnotes);
        assert_eq!(back.blocks.len(), doc.blocks.len(), "xhtml={xhtml}\n{:#?}", texts(&back));
        for (k, (a, b)) in doc.blocks.iter().zip(back.blocks.iter()).enumerate() {
            assert_eq!(a, b, "block {k} differs (xhtml={xhtml})\n{html}");
        }
    }
}

#[test]
fn html_structure() {
    let mut doc = rich_doc();
    doc.blocks.push(Block::Table(table_doc()));
    let html = to_html(&doc, false);
    assert!(html.starts_with("<!DOCTYPE html>"));
    assert!(html.contains("<h1 id=\"sec-0\" class=\"title\">The Book</h1>"));
    assert!(html.contains("<p class=\"subtitle\">A subtitle</p>"));
    assert!(html.contains("<h2 id=\"sec-6\">Lists</h2>"));
    assert!(html.contains("<a id=\"intro\"></a>"));
    assert!(html.contains("<a href=\"#intro\">back</a>"));
    assert!(html.contains("href=\"https://example.com/?a=1&amp;b=&quot;2&quot;\""));
    assert!(html.contains("<u style=\"text-decoration-style:double\">double</u>"));
    assert!(html.contains("<blockquote>"));
    assert!(html.contains("<pre>fn main() {\n    let a = 1 &lt; 2 &amp;&amp; 3 &gt; 2;\n\n}</pre>"));
    assert!(html.contains("<thead>"));
    assert!(html.contains("<th>H1</th>"));
    assert!(html.contains("colspan=\"2\""));
    assert!(html.contains("rowspan=\"2\""));
    assert!(html.contains("<span class=\"equation\">"));
    assert!(html.contains("<sup class=\"noteref\"><a id=\"fnref1\" href=\"#fn1\">1</a></sup>"));
    assert!(html.contains("<li id=\"fn2\">Second note."));
    assert!(html.contains("line one<br/>line two"));
    // Lists nest inside the open item.
    let ul = html.find("<li>one<ul>").or_else(|| html.find("<li>one\n<ul>"));
    assert!(ul.is_some(), "{html}");
    // XHTML mode has no <u>/<s> (not in XHTML 1.1) and declares the namespace.
    let x = to_html(&doc, true);
    assert!(x.contains("xmlns=\"http://www.w3.org/1999/xhtml\""));
    assert!(!x.contains("<u>") && !x.contains("<s>"));
    check_xml("xhtml", &x);
}

#[test]
fn tracked_changes_are_accepted() {
    let doc = Document {
        blocks: vec![para(
            ParaStyle::Body,
            vec![run("keep "), Run { rev: 2, ..run("gone ") }, Run { rev: 1, ..run("added") }],
        )],
        ..Default::default()
    };
    let html = to_html(&doc, false);
    assert!(!html.contains("gone"));
    assert_eq!(texts(&from_html(&html)), vec!["keep added"]);
}

#[test]
fn images_as_data_uris() {
    let png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, 1, 2, 3, 255];
    let doc = Document {
        blocks: vec![
            p("before"),
            Block::Image(Image { bytes: png.clone(), ext: "png".into(), alt: "A \"chart\" & <more>".into(), width_px: 40, height_px: 20, frac: 0.5, ..Default::default() }),
            p("after"),
        ],
        ..Default::default()
    };
    for xhtml in [false, true] {
        let html = to_html(&doc, xhtml);
        assert!(html.contains("src=\"data:image/png;base64,"));
        if xhtml {
            check_xml("image", &html);
        }
        let back = from_html(&html);
        assert_eq!(back.blocks.len(), 3);
        let Block::Image(im) = &back.blocks[1] else { panic!("image expected: {:?}", back.blocks[1]) };
        assert_eq!(im.bytes, png);
        assert_eq!(im.ext, "png");
        assert_eq!(im.alt, "A \"chart\" & <more>");
        assert_eq!((im.width_px, im.height_px), (40, 20));
        assert!((im.frac - 0.5).abs() < 1e-6);
    }
}

#[test]
fn escaping_and_bad_characters() {
    let doc = Document {
        title: "A <b>&\"title\"".into(),
        blocks: vec![
            p("<script>alert(1)</script> & ]]> \u{0}\u{1}\u{FFFF} ok"),
            Block::Para(Paragraph { bookmarks: vec!["9 bad id!".into(), "9 bad id!".into()], runs: vec![run("x")], ..Default::default() }),
            para(ParaStyle::Body, vec![Run { link: Some("javascript:alert(1)".into()), ..run("no script link") }]),
            para(ParaStyle::Body, vec![Run { font: Some("Evil'; color:red\"><b>".into()), ..run("font") }]),
            Block::Para(Paragraph::new(ParaStyle::Custom("we ird\"<id>".into()), "custom")),
        ],
        ..Default::default()
    };
    let html = to_html(&doc, true);
    check_xml("escaping", &html);
    assert!(!html.contains("<script>"));
    assert!(!html.contains("javascript:"));
    assert!(html.contains("<title>A &lt;b&gt;&amp;\"title\"</title>"));
    assert_eq!(html.matches("id=\"_9_bad_id_\"").count(), 1, "duplicate ids are dropped");
    let back = from_html(&html);
    assert_eq!(back.title, "A <b>&\"title\"");
    let t = texts(&back);
    assert_eq!(t[0], "<script>alert(1)</script> & ]]> ok");
    assert_eq!(t[2], "no script link");
    let ps = paras(&back);
    assert_eq!(ps[1].bookmarks, vec!["_9_bad_id_"]);
    assert_eq!(ps[2].runs[0].link, None);
}

#[test]
fn messy_html() {
    let src = r#"<!DOCTYPE html PUBLIC "-//W3C//DTD HTML 4.01//EN">
<HTML><HEAD><TITLE>  Messy
  page </TITLE>
<STYLE>p { color: red } </p></STYLE><script type="text/javascript">document.write("<p>no</p>");</script>
<meta name=Author content="Jo Doe">
</HEAD>
<BODY>
<!-- a comment <p>hidden</p> -->
<H1 ALIGN=center>Big   &amp;  bold</H1>
<P>First   paragraph
with a line   break<BR>here
<P>Second &copy 2024 &#8212; &#x41;&eacute;&nbsp;x &unknown; 3 < 4
<p>Some <B>bold <I>bold italic</B> italic?</I> plain</p>
<ul><li>apple<li>banana<ul><li>yellow</ul><li>cherry</ul>
<OL><LI>one<LI>two</OL>
<table border=1><tr><th>A<th>B<th>C
<tr><td colspan=2>wide<td rowspan=2>tall
<tr><td>x<td>y
</table>
<pre>
  keep   this
    indented</pre>
<p><![CDATA[raw <text> here]]></p>
<p>Image: <img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" alt="dot"> <img src="http://example.com/x.png" alt="remote"></p>
<div>div text<p>inner</p>tail</div>
<p><span style="color:#00f;font-weight:700;font-size:16px;font-family:'Open Sans', sans-serif;text-decoration:underline">styled</span>
<font color=red face="Arial" size=5>font tag</font> <a href="https://x.org/a?b=1&amp;c=2">link</a> <u>u</u> <s>s</s> <strike>k</strike> <del>d</del> H<sub>2</sub>O x<sup>2</sup>
<span style="background-color: rgb(255, 255, 0); font-style: italic">hl</span></p>
<blockquote>quoted<p>more</blockquote>
<h2>Sub</h2><h3>Sub sub<h4>four</h4>
<hr>
<p>end
"#;
    let doc = from_html(src);
    assert_eq!(doc.title, "Messy page");
    assert_eq!(doc.author, "Jo Doe");
    let t = texts(&doc);
    let ps = paras(&doc);
    let find = |s: &str| ps.iter().find(|p| p.text().contains(s)).unwrap_or_else(|| panic!("no paragraph with {s:?} in {t:#?}"));

    let h = find("Big");
    assert_eq!(h.style, ParaStyle::Heading(1));
    assert_eq!(h.align, 1);
    assert_eq!(h.text(), "Big & bold");
    assert_eq!(find("First").text(), "First paragraph with a line break\nhere");
    assert_eq!(find("Second").text(), "Second © 2024 — Aé\u{A0}x &unknown; 3 < 4");
    let mixed = find("Some");
    assert_eq!(mixed.text(), "Some bold bold italic italic? plain");
    assert!(mixed.runs.iter().any(|r| r.text == "bold italic" && r.bold && r.italic));
    assert!(mixed.runs.iter().any(|r| r.text.contains("bold") && r.bold && !r.italic));

    for (s, style, level) in [
        ("apple", ParaStyle::Bullet, 0),
        ("banana", ParaStyle::Bullet, 0),
        ("yellow", ParaStyle::Bullet, 1),
        ("cherry", ParaStyle::Bullet, 0),
        ("one", ParaStyle::Number, 0),
        ("two", ParaStyle::Number, 0),
    ] {
        let p = ps.iter().find(|p| p.text() == s).unwrap_or_else(|| panic!("{s} missing: {t:#?}"));
        assert_eq!((p.style.clone(), p.level), (style, level), "{s}");
    }

    let table = doc.blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).expect("table");
    assert_eq!(table.rows.len(), 3);
    assert_eq!(table.cols(), 3);
    assert!(table.rows[0].header);
    assert_eq!(table.rows[0].cells.iter().map(|c| c.text()).collect::<Vec<_>>(), vec!["A", "B", "C"]);
    let r1 = &table.rows[1].cells;
    assert_eq!((r1[0].text().as_str(), r1[0].col_span, r1[1].covered), ("wide", 2, true));
    assert_eq!((r1[2].text().as_str(), r1[2].row_span), ("tall", 2));
    let r2 = &table.rows[2].cells;
    assert_eq!((r2[0].text().as_str(), r2[1].text().as_str(), r2[2].covered), ("x", "y", true));
    assert_eq!(table.inner.width, 0.0);
    assert!(!table.borders.is_empty());

    let code: Vec<&Paragraph> = ps.iter().copied().filter(|p| p.style == ParaStyle::Code).collect();
    assert_eq!(code.iter().map(|p| p.text()).collect::<Vec<_>>(), vec!["  keep   this", "    indented"]);
    assert!(t.contains(&"raw <text> here".to_string()));
    assert!(!t.iter().any(|s| s.contains("no") && s.contains("document")));
    assert!(!t.iter().any(|s| s.contains("hidden")));

    let images: Vec<&Image> = doc.blocks.iter().filter_map(|b| if let Block::Image(i) = b { Some(i) } else { None }).collect();
    assert_eq!(images.len(), 1, "external images are skipped");
    assert_eq!(images[0].ext, "gif");
    assert_eq!(images[0].alt, "dot");
    assert!(images[0].bytes.starts_with(b"GIF89a"));

    assert!(t.contains(&"div text".to_string()) && t.contains(&"inner".to_string()) && t.contains(&"tail".to_string()));

    let styled = find("styled");
    let r = styled.runs.iter().find(|r| r.text == "styled").unwrap();
    assert_eq!(r.color, 0xFF0000FF);
    assert!(r.bold);
    assert_eq!(r.size, 12.0);
    assert_eq!(r.font.as_deref(), Some("Open Sans"));
    assert_eq!(r.underline, Underline::Single);
    let f = styled.runs.iter().find(|r| r.text == "font tag").unwrap();
    assert_eq!((f.color, f.font.as_deref(), f.size), (0xFFFF0000, Some("Arial"), 18.0));
    let l = styled.runs.iter().find(|r| r.text == "link").unwrap();
    assert_eq!(l.link.as_deref(), Some("https://x.org/a?b=1&c=2"));
    for s in ["s", "k", "d"] {
        assert!(styled.runs.iter().any(|r| r.text == s && r.strike), "{s}");
    }
    assert!(styled.runs.iter().any(|r| r.text == "u" && r.underline == Underline::Single));
    assert!(styled.runs.iter().any(|r| r.text == "2" && r.vert == 2));
    assert!(styled.runs.iter().any(|r| r.text == "2" && r.vert == 1));
    let hl = styled.runs.iter().find(|r| r.text == "hl").unwrap();
    assert_eq!(hl.highlight, 0xFFFFFF00);
    assert!(hl.italic);

    assert_eq!(find("quoted").style, ParaStyle::Quote);
    assert_eq!(find("more").style, ParaStyle::Quote);
    assert_eq!(find("Sub sub").style, ParaStyle::Heading(3));
    assert_eq!(find("four").style, ParaStyle::Heading(4));
    assert_eq!(t.last().map(String::as_str), Some("end"));
}

#[test]
fn whitespace_rules() {
    let doc = from_html("<p>  a  <b> b </b> c\n\n d  </p><p>\n</p><p>x<br><br>y</p><p style='white-space:pre-wrap'>  two  spaces </p>");
    let t = texts(&doc);
    assert_eq!(t, vec!["a b c d", "x\n\ny", "  two  spaces "]);
    let ps = paras(&doc);
    // The space before "b" was written in the plain run.
    assert_eq!(ps[0].runs[0].text, "a ");
    assert!(ps[0].runs[1].bold);
    // <p><br></p> is an empty line that stays.
    let doc = from_html("<p>one</p><p><br></p><p>two</p>");
    assert_eq!(texts(&doc), vec!["one", "", "two"]);
}

#[test]
fn table_spans_and_nesting() {
    // rowspan=0 runs to the end; a ragged row is padded; a nested table is flattened into its cell.
    let doc = from_html(
        "<table><tr><td rowspan=0>L<td>a<td>b<tr><td>c<tr><td>d<td>e<td>extra\
         <tr><td><table><tr><td>in1<td>in2</table></td></table>",
    );
    let Some(Block::Table(t)) = doc.blocks.first() else { panic!("{:?}", doc.blocks) };
    assert_eq!(t.rows.len(), 4);
    assert_eq!(t.cols(), 4);
    assert_eq!(t.rows[0].cells[0].row_span, 4);
    for r in 1..4 {
        assert!(t.rows[r].cells[0].covered, "row {r}");
    }
    assert_eq!(t.rows[1].cells[1].text(), "c");
    assert_eq!(t.rows[2].cells[3].text(), "extra");
    assert_eq!(t.rows[3].cells[1].text(), "in1\nin2");
    assert!(t.rows.iter().all(|r| r.cells.len() == 4));

    // Overlapping spans do not panic and keep the grid rectangular.
    let doc = from_html("<table><tr><td>a<td rowspan=3>b<tr><td colspan=5>c<td>d<tr><td colspan=999999 rowspan=999999>e</table>");
    let Some(Block::Table(t)) = doc.blocks.first() else { panic!() };
    let w = t.cols();
    assert!(t.rows.iter().all(|r| r.cells.len() == w));
}

#[test]
fn notes_and_marks_round_trip() {
    let doc = Document {
        blocks: vec![p("See¹ and also²³ but not ⁹⁹."), p("Again¹.")],
        footnotes: (1..=23).map(|n| format!("Note {n}")).collect(),
        ..Default::default()
    };
    let html = to_html(&doc, false);
    assert!(html.contains("href=\"#fn23\""));
    assert_eq!(html.matches("id=\"fnref1\"").count(), 1);
    let back = from_html(&html);
    assert_eq!(texts(&back), vec!["See¹ and also²³ but not ⁹⁹.", "Again¹."]);
    assert_eq!(back.footnotes, doc.footnotes);
}

#[test]
fn never_panics_on_garbage() {
    let fragments = [
        "<", ">", "</", "<p", "<td", "<table>", "</table>", "<tr>", "<li>", "<ul>", "</ul>", "<b>", "</i>", "<!--", "-->", "<![CDATA[",
        "]]>", "&", "&#", "&#x", "&#99999999999;", "&amp", "<a href='#fn3'>", "</a>", "<img src='data:image/png;base64,@@@'>",
        "<img src=\"data:,%zz%4\">", "<pre>", "\n", " ", "x", "é", "<td colspan=0 rowspan=-1>", "<br/>", "<script>", "</script",
        "<style", "<title>", "<p class='footnotes'>", "<div class=equation>", "\"", "'", "=", "<col span=99999>", "<?xml", "<!doctype",
        "<sup class=noteref>", "<span class=tab>", "<h7>", "<H1>", "</H1>", "<span style='font-size:9e99pt;color:rgb(1,2'>", "\u{0}",
    ];
    let mut seed = 0x1234_5678_9abc_def0u64;
    for _ in 0..300 {
        let mut s = String::new();
        for _ in 0..60 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            s.push_str(fragments[(seed % fragments.len() as u64) as usize]);
        }
        let doc = from_html(&s);
        // Whatever came in, the output writes and reads again.
        let again = to_html(&doc, true);
        check_xml("garbage round", &again);
        let _ = from_html(&again);
    }
    for s in ["<", "<a", "<a href=\"x", "<!--", "<![CDATA[x", "<p>&", "</", "<table><td rowspan=0>", "<pre>\n"] {
        let _ = from_html(s);
    }
}

#[test]
fn deep_and_large_input_is_fast() {
    let n = 50_000;
    let deep = format!("{}text{}", "<div><b>".repeat(n), "</b></div>".repeat(n));
    let start = std::time::Instant::now();
    let doc = from_html(&deep);
    assert_eq!(texts(&doc), vec!["text"]);
    let many = "<p>para <i>with</i> text &amp; more</p>\n".repeat(20_000);
    let doc = from_html(&many);
    assert_eq!(doc.blocks.len(), 20_000);
    let lists = "<ul><li>a<li>b".repeat(5_000);
    let _ = from_html(&lists);
    let cells = format!("<table>{}</table>", "<tr><td colspan=1000>x".repeat(2_000));
    let doc = from_html(&cells);
    assert!(matches!(doc.blocks.first(), Some(Block::Table(_))));
    let out = to_html(&doc, false);
    assert!(out.len() < 10_000_000);
    assert!(start.elapsed().as_secs() < 20, "took {:?}", start.elapsed());
}
