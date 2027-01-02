//! Rich Text files of many programs: each case is a short file as Word, LibreOffice or an older program writes it. What is read
//! must also be there after a save.
use documents_core::doc::geo::StopKind;
use documents_core::doc::{docx, notes, odt, rtf, Doc, PStyle, Para, Table};

fn read(s: &str) -> Doc {
    rtf::read(s.as_bytes()).unwrap()
}

/// Read, then saved and read again: both must pass the same test.
fn twice(s: &str, check: impl Fn(&Doc)) {
    let d = read(s);
    check(&d);
    let again = rtf::read(&rtf::write(&d)).unwrap();
    check(&again);
}

fn texts(d: &Doc) -> Vec<String> {
    d.paras.iter().map(Para::text).collect()
}

fn table(d: &Doc) -> &Table {
    d.paras.iter().find_map(|p| p.table.as_ref()).unwrap()
}

#[test]
fn every_form_of_a_line_end() {
    twice("{\\rtf1 one\\\r\ntwo\\\nthree{\\par}four\\'0dfive\\par}", |d| assert_eq!(texts(d), ["one", "two", "three", "four", "five"]));
    twice(r"{\rtf1 a\line b\par\pard c\page d\par}", |d| {
        assert_eq!(texts(d), ["a\nb", "c", "d"]);
        assert!(d.paras[2].page_break && !d.paras[1].page_break);
    });
}

#[test]
fn binary_data_and_the_second_version_of_a_text() {
    assert_eq!(texts(&rtf::read(b"{\\rtf1 a{\\*\\blob\\bin5 }{\\\\x}b\\par}").unwrap()), ["ab"]);
    assert_eq!(texts(&read(r"{\rtf1 {\upr{old}{\*\ud{\u26032?ew}}} text\par}")), ["新ew text"]);
    // `\*` counts only at the start of a group.
    assert_eq!(texts(&read(r"{\rtf1 x \*\cs12\cf2 y\par}")), ["x y"]);
    // What follows the end of the file is no text.
    assert_eq!(texts(&read(r"{\rtf1 all\par}\par rest")), ["all"]);
    // A stand-in ends where a word of the file begins that is no character.
    assert_eq!(texts(&read(r"{\rtf1 \u8364\par b\u8212\emdash c\par}")), ["€", "b—c"]);
}

#[test]
fn text_in_shapes_and_boxes() {
    twice(
        r"{\rtf1 body{\shp{\*\shpinst\shpleft0{\sp{\sn shapeType}{\sv 2}}{\sp{\sn fillColor}{\sv 255}}{\sp{\sn fFilled}{\sv 1}}{\shptxt \pard in {\b a}\par box\par}}{\shprslt{\*\do\dptxbx{\dptxbxtext old\par}}}}\par}",
        |d| {
            let b = d.paras.iter().find_map(|p| p.text_box.as_ref()).unwrap();
            assert_eq!((b.text.as_str(), b.shape, b.fill), ("in a\nbox", 1, 0xFFFF0000u32 as i32));
            assert_eq!(d.paras[0].text(), "body");
        },
    );
    let old = read(r"{\rtf1 {\*\do\dobxcolumn\dptxbx{\dptxbxtext\pard Fax\par}\dpx10}\par}");
    assert!(old.paras.iter().any(|p| p.text_box.as_ref().is_some_and(|b| b.text == "Fax")));
    // A table in a box goes on in the text.
    let t = read(r"{\rtf1 {\shp{\*\shpinst{\shptxt \trowd\cellx900\pard\intbl In\cell\row\pard\par}}}\par}");
    assert_eq!(table(&t).rows, [["In"]]);
    // What an embedded object shows.
    assert_eq!(texts(&read(r"{\rtf1 {\object\objemb{\*\objclass Excel}{\*\objdata 0105}{\result shown}}\par}")), ["shown"]);
}

#[test]
fn fonts_with_an_old_code_page() {
    let src = concat!(
        r"{\rtf1\ansi\ansicpg1252{\fonttbl{\f0 Arial;}{\f1 Arial CYR;}{\f2\fcharset161 Arial;}{\f3\fcharset2 Symbol;}{\f4\fcharset128 MS Mincho;}{\f5\cpg1255 David;}}",
        r"\f0 \'e9 \f1 \'ef\'f0 \f2 \'e1 \f3 \'b7 \loch\f0\hich\f0\dbch\f4 \'93\'fa\loch \'e9 \ltrch\plain\f5\'e0\plain\cchs204\'ef\par}"
    );
    let d = read(src);
    assert_eq!(texts(&d), ["é пр α \u{F0B7} 日é אп"]);
    assert!(d.paras[0].runs.iter().any(|r| r.font.as_deref() == Some("Arial") && r.text.contains("пр")), "the old name of the font goes");
    // The second byte of a character can look like a sign of the format.
    assert_eq!(texts(&rtf::read(b"{\\rtf1{\\fonttbl{\\f0\\fcharset128 M;}}\\f0 \x83{\x83}\\par}").unwrap()), ["ボマ"]);
}

#[test]
fn merged_cells_and_rows_with_other_edges() {
    let src = concat!(
        r"{\rtf1{\colortbl;\red255\green0\blue0;}\trowd\trhdr\trleft-100\trgaph100\clvmgf\clcbpat1\clvertalc\cellx2000\cellx4000\cellx6000\pard\intbl tall\cell b\cell c\cell\row",
        r"\trowd\trleft-100\trgaph100\clvmrg\cellx2000\clmgf\cellx4000\clmrg\cellx6000\pard\intbl\cell wide\cell\cell\row",
        r"\trowd\trleft-100\trgaph100\trrh-600\cellx3000\cellx6000\pard\intbl\qc left\cell{\b right}\par two\cell\row\pard after\par}"
    );
    twice(src, |d| {
        let t = table(d);
        assert_eq!(t.rows, [["tall", "b", "", "c"], ["", "wide", "", ""], ["left", "", "right\ntwo", ""]].map(|r| r.map(String::from).to_vec()));
        assert_eq!(t.spans, [((0, 0), (2, 1)), ((0, 1), (1, 2)), ((1, 1), (1, 3)), ((2, 0), (1, 2)), ((2, 2), (1, 2))]);
        assert!(t.repeat_header && t.widths.len() == 4);
        assert_eq!((t.shading.as_slice(), t.v_align.as_slice()), (&[((0, 0), 0xFFFF0000u32 as i32)][..], &[((0, 0), 1)][..]));
        assert_eq!(t.place.as_ref().unwrap().heights, [(2, 30.0, true)]);
        assert_eq!(t.rich_at(2, 0).unwrap()[0].align, 1);
        assert_eq!(texts(d).last().unwrap(), "after");
    });
}

#[test]
fn tables_in_cells_and_rows_that_are_told_late() {
    let nested = concat!(
        r"{\rtf1\trowd\cellx4000\cellx8000\pard\intbl\itap1 a\par\pard\intbl\itap2 x\nestcell{\nonesttables\par}y\nestcell{\nonesttables\par}",
        r"{\*\nesttableprops\trowd\cellx1000\cellx2000\nestrow}{\nonesttables\par}\pard\intbl\itap1\cell b\cell{\trowd\cellx4000\cellx8000\row}\pard\par}"
    );
    twice(nested, |d| {
        let t = table(d);
        assert_eq!(t.rows, [["a\n", "b"]]);
        let inner = t.rich_at(0, 0).unwrap().iter().find_map(|p| p.table.as_ref()).unwrap();
        assert_eq!(inner.rows, [["x", "y"]]);
    });
    // The row is told after its text, and nothing says that the text is in a table.
    twice(r"{\rtf1 top\par\trowd\pard one\par more\cell two\cell\cellx900\cellx1800\row\pard end\par}", |d| {
        assert_eq!(table(d).rows, [["one\nmore", "two"]]);
        assert_eq!((d.paras[0].text().as_str(), d.paras[2].text().as_str()), ("top", "end"));
    });
    // The start of a row that never comes is no table.
    assert_eq!(texts(&read(r"{\rtf1\trowd\cellx900\pard only text\par b\par}")), ["only text", "b"]);
}

#[test]
fn lists_keep_their_numbers() {
    let src = concat!(
        r"{\rtf1{\*\listtable{\list{\listlevel\levelnfc0\levelstartat3\levelfollow0{\leveltext\'05Art \'00;}{\levelnumbers\'05;}\fi-300\li700}",
        r"{\listlevel\levelnfc4{\leveltext\'03\'00.\'01;}{\levelnumbers\'01\'03;}\li900}\listid7}",
        r"{\list{\listlevel\levelnfc23{\leveltext\'01\u-3913 ?;}{\levelnumbers;}\f1}\listid8}}",
        r"{\*\listoverridetable{\listoverride\listid7\ls1}{\listoverride\listid7{\lfolevel\listoverridestartat\levelstartat9}\ls2}{\listoverride\listid8\ls3}}",
        r"\pard{\listtext Art 3\tab}\ls1 a\par\pard\ls1\ilvl1 b\par\pard\ls1 c\par\pard plain\par\pard\ls1 d\par\pard\ls2 e\par\pard\ls3 f\par}"
    );
    twice(src, |d| {
        let labels = documents_core::doc::geo::labels(&d.paras, &|_| "*".into());
        assert_eq!(labels, ["Art 3", "3.a", "Art 4", "", "Art 5", "Art 9", "•"]);
        assert!(d.paras[0].runs[0].text == "a", "the label is no text");
    });
    let old = r"{\rtf1\pard{\pntext a)\tab}{\*\pn\pnlvlbody\pnlcltr\pnstart2{\pntxta )}}one\par{\pntext b)\tab}two\par\pard{\*\pn\pnlvlblt{\pntxtb\'b7}}dot\par}";
    twice(old, |d| assert_eq!(documents_core::doc::geo::labels(&d.paras, &|_| "*".into()), ["b)", "c)", "·"]));
}

#[test]
fn styles_tabs_lines_and_colours_of_paragraphs() {
    let src = concat!(
        r"{\rtf1{\fonttbl{\f0 Arial;}{\f1 Georgia;}}{\colortbl;\red0\green0\blue255;}{\stylesheet{\fs20 Normal;}{\s4\outlinelevel1\f1\fs30\cf1 \'dcberschrift 2;}{\*\cs3\b Strong;}{\s9\i\fs18 Quote;}}",
        r"\pard\plain\s4\f1\fs30\cf1 Head\par\pard\plain\s9\i\fs18 said\par",
        r"\pard\plain\ri400\tqr\tldot\tx5000\tx6000\sl-300\slmult0\brdrb\brdrdb\brdrw20\brdrcf1\brsp40\cbpat1\fs20 x\tab 1\par\pard\sl360\slmult1 y\par}"
    );
    twice(src, |d| {
        assert_eq!(d.paras.iter().map(|p| p.style).collect::<Vec<_>>(), [PStyle::H2, PStyle::Quote, PStyle::Body, PStyle::Body]);
        let h = d.looks.style(PStyle::H2).unwrap();
        assert_eq!((h.font.as_str(), h.size_pt, h.bold), ("Georgia", 15.0, false));
        let g = d.paras[2].geo.as_ref().unwrap();
        assert_eq!((g.right, g.stops.len(), g.stops[0].kind, g.stops[0].lead), (Some(20.0), 2, StopKind::Right, Some('.')));
        assert_eq!(g.line, Some(documents_core::doc::geo::LineRule::Exact(15.0)));
        let r = g.rules[2].unwrap();
        // Two lines of one point with a point between them.
        assert_eq!((r.width, r.kind, r.space, r.color), (3.0, 1, 2.0, 0xFF0000FFu32 as i32));
        assert_eq!((g.shade, d.paras[3].line), (Some(0xFF0000FFu32 as i32), Some(1.5)));
    });
}

#[test]
fn notes_comments_marks_and_recorded_changes() {
    let src = concat!(
        r"{\rtf1{\*\revtbl{Unknown;}{Ana;}}\pard a{\super\chftn}{\footnote\pard\plain{\super\chftn} note\par} {\*\atrfstart 5}b c{\*\atrfend 5}",
        r"{\*\atnid TM}{\*\atnauthor Tom}\chatn{\*\annotation{\*\atnref 5}{\*\atndate 645721409}\pard why?\par} d\par",
        r"\pard{\*\bkmkstart here}{\*\bkmkend here}old{\deleted\revauthdel1\revdttmdel645721409 gone}{\revised\revauth1\revdttm645721409 new\par}\pard next\par}"
    );
    twice(src, |d| {
        assert_eq!(d.footnotes, ["note"]);
        assert_eq!(d.paras[0].text(), format!("a{} b c d", notes::sup(1)));
        let c = &d.comments[0];
        assert_eq!((c.author.as_str(), c.text.as_str(), c.quote.as_str(), c.para), ("Tom", "why?", "b c", Some(0)));
        assert_eq!((d.bookmarks[0].name.as_str(), d.bookmarks[0].para), ("here", Some(1)));
        let runs: Vec<(&str, i32)> = d.paras[1].runs.iter().map(|r| (r.text.as_str(), r.rev)).collect();
        assert_eq!((runs, d.paras[1].end_rev), (vec![("old", 0), ("gone", 2), ("new", 1)], 1));
        let by = d.paras[1].runs[1].by.as_ref().unwrap();
        assert_eq!((by.author.as_str(), by.date.as_str(), by.date == c.date), ("Ana", "2003-12-29T21:01:00Z", true));
        assert_eq!(texts(&d.accepted()), [format!("a{} b c d", notes::sup(1)), "oldnew".into(), "next".into()]);
    });
}

#[test]
fn headers_of_each_kind_of_page() {
    let src = concat!(
        r"{\rtf1\facingp\headery500{\headerr\pard Right {\field{\*\fldinst PAGE}{\fldrslt 7}}\par}{\headerl\pard Left\par}{\footerr\pard{\field{\*\fldinst{NUMPAGES}}}\par}",
        r"\titlepg{\headerf\pard\par} one\par\sect\sectd two\par}"
    );
    twice(src, |d| {
        assert_eq!((d.header.as_str(), d.even_header.as_str(), d.footer.as_str()), ("Right {PAGE}", "Left", "{PAGES}"));
        assert!(d.even_odd && d.first_page && d.first_header.is_empty());
        // The second section says nothing of a header, so it has that of the first.
        assert_eq!(d.sections[0].header, "Right {PAGE}");
        assert_eq!(d.section_pages()[0].head_at, 25.0);
    });
}

#[test]
fn fields_that_have_no_result() {
    let src = concat!(
        r"{\rtf1{\info{\title The title}{\author Me}}{\field{\*\fldinst TITLE}} {\field{\*\fldinst SYMBOL 65 \\f Arial}} {\field{\*\fldinst FORMCHECKBOX {\*\formfield{\fftype1\ffres1}}}{\fldrslt}} ",
        r"{\field{\*\fldinst{FORMDROPDOWN{\*\formfield{\fftype2\ffres1{\*\ffl red}{\*\ffl blue}}}}}{\fldrslt}} {\field{\*\fldinst EQ \\f(1,2)}{\fldrslt}} ",
        r"{\field{\*\fldinst EQ \\* jc2 \\* {\u34}Font:Mincho{\u34} \\o\\ad(\\s\\up 11(above),base)}{\fldrslt}}\par}"
    );
    assert_eq!(texts(&read(src)), ["The title A ☑ blue 1/2 base"]);
    twice(r#"{\rtf1 {\field{\*\fldinst HYPERLINK "http://a.b/" \\l "c"}{\fldrslt go}}\par}"#, |d| assert!(d.paras[0].runs[0].link.is_some()));
}

#[test]
fn the_page_colour_and_the_watermark() {
    let src = concat!(
        r"{\rtf1\viewbksp1{\*\background{\shp{\*\shpinst{\sp{\sn fillColor}{\sv 65535}}}}}",
        r"{\header{\shp{\*\shpinst{\sp{\sn shapeType}{\sv 136}}{\sp{\sn gtextUNICODE}{\sv DRAFT}}}}\pard\par}x\par}"
    );
    twice(src, |d| assert_eq!((d.looks.page.color, d.watermark.as_str()), (0xFFFFFF00u32 as i32, "DRAFT")));
}

#[test]
fn a_document_of_another_format_keeps_its_content_in_rtf() {
    let src = concat!(
        r"{\rtf1{\stylesheet{\s0 Normal;}{\s1\b\fs32 heading 1;}}\pard\s1\b\fs32 Head\par\trowd\trgaph100\cellx4000\cellx8000\pard\intbl\itap1 a\par\pard\intbl\itap2 deep\nestcell",
        r"{\*\nesttableprops\trowd\cellx1000\nestrow}\pard\intbl\itap1\cell b\cell\row\pard end\par}"
    );
    let d = read(src);
    let deep = |d: &Doc| table(d).rich_at(0, 0).is_some_and(|ps| ps.iter().any(|p| p.table.as_ref().is_some_and(|t| t.rows == [["deep"]])));
    assert!(deep(&d));
    assert!(deep(&odt::read(&odt::write(&d), false).unwrap()), "odt");
    let x = docx::read(&docx::write(&d), false, true).unwrap();
    assert_eq!(x.paras[0].style, PStyle::H1);
    assert!(deep(&x), "docx");
}

#[test]
fn a_save_keeps_the_properties_and_says_what_goes() {
    let src = br"{\rtf1\ansicpg1251{\info{\title \'cf\'f0 {\*\x a}}{\creatim\yr2020\mo2\dy3}}{\object{\*\objdata 01}{\result r}}\par}";
    let saved = rtf::keep_info(src, rtf::write(&rtf::read(src).unwrap()));
    let text = String::from_utf8(saved.clone()).unwrap();
    assert!(text.contains(r"{\info {\title \u1055?\u1088? {\*\x a}}{\creatim \yr2020 \mo2 \dy3 }}"), "{text}");
    assert_eq!(rtf::lost(src, &saved), [("embedded_objects", 1, 0)]);
    assert_eq!(rtf::keep_info(br"{\rtf1 x\par}", b"abc".to_vec()), b"abc");
}
