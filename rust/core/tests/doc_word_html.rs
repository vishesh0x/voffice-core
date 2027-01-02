//! Web pages and mails that Word and Outlook write: their styles, lists, tabs, notes, comments, changes and pages are in "mso" styles and
//! in comments with a condition, which no other program writes. The pages here are made by hand, in the form that Word gives them.

use documents_core::doc::{geo, Doc, PStyle, Para};
use documents_core::file::{open_bytes, Content};

fn open(name: &str, bytes: &[u8]) -> Doc {
    match open_bytes(name, bytes.to_vec(), None).unwrap().0 {
        Content::Word(d) => *d,
        _ => panic!("no text document"),
    }
}

/// A page as Word writes it, with `css` behind its usual styles.
fn page(css: &str, body: &str) -> String {
    format!(
        "<html xmlns:v=\"urn:schemas-microsoft-com:vml\"\nxmlns:o=\"urn:schemas-microsoft-com:office:office\"\nxmlns:w=\"urn:schemas-microsoft-com:office:word\"\nxmlns=\"http://www.w3.org/TR/REC-html40\">\n\n<head>\n\
         <meta http-equiv=Content-Type content=\"text/html; charset=windows-1252\">\n<meta name=ProgId content=Word.Document>\n<meta name=Generator content=\"Microsoft Word 15\">\n\
         <title>Plan of work</title>\n<!--[if gte mso 9]><xml>\n <o:DocumentProperties>\n  <o:Author>Anna Berg</o:Author>\n  <o:Pages>1</o:Pages>\n </o:DocumentProperties>\n</xml><![endif]-->\n\
         <style>\n<!--\n /* Font Definitions */\n @font-face\n\t{{font-family:\"Cambria Math\";\n\tpanose-1:2 4 5 3 5 4 6 3 2 4;}}\n /* Style Definitions */\n p.MsoNormal, li.MsoNormal, div.MsoNormal\n\t{{mso-style-unhide:no;\n\t\
         margin-top:0in;\n\tmargin-right:0in;\n\tmargin-bottom:8.0pt;\n\tmargin-left:0in;\n\tline-height:107%;\n\tfont-size:11.0pt;\n\tfont-family:\"Georgia\",serif;}}\n\
         h1\n\t{{mso-style-next:Normal;\n\tmargin-top:12.0pt;\n\tmargin-right:0in;\n\tmargin-bottom:0in;\n\tmargin-left:0in;\n\tfont-size:16.0pt;\n\tfont-family:\"Verdana\",sans-serif;\n\tcolor:#2F5496;\n\tfont-weight:normal;}}\n\
         p.MsoListParagraph, li.MsoListParagraph, div.MsoListParagraph\n\t{{margin-top:0in;\n\tmargin-right:0in;\n\tmargin-bottom:8.0pt;\n\tmargin-left:.5in;\n\tline-height:107%;\n\tfont-size:11.0pt;\n\tfont-family:\"Georgia\",serif;}}\n\
         @page WordSection1\n\t{{size:8.5in 11.0in;\n\tmargin:1.0in 1.5in .5in 1.25in;\n\tmso-header-margin:.5in;}}\ndiv.WordSection1\n\t{{page:WordSection1;}}\n{css}\n-->\n</style>\n</head>\n\n\
         <body lang=EN-US style='tab-interval:.5in'>\n\n<div class=WordSection1>\n\n{body}\n\n</div>\n\n</body>\n\n</html>\n"
    )
}

fn word(css: &str, body: &str) -> Doc {
    // The page says that its letters are Windows-1252.
    open("page.htm", &page(css, body).chars().map(|c| u8::try_from(c as u32).unwrap()).collect::<Vec<u8>>())
}

fn texts(d: &Doc) -> Vec<String> {
    d.paras.iter().map(Para::text).collect()
}

fn labels(d: &Doc) -> Vec<String> {
    geo::labels(&d.paras, &|_| "•".into())
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.1
}

const NORMAL: &str = "<p class=MsoNormal>";

#[test]
fn the_styles_of_the_page_are_the_styles_of_the_document() {
    let d = word("", &format!("<h1>Plan<o:p></o:p></h1>\n\n{NORMAL}The first\nline.<o:p></o:p></p>\n\n{NORMAL}<b><span style='font-size:14.0pt;\nline-height:107%'>Large</span></b></p>"));
    assert_eq!(texts(&d), ["Plan", "The first line.", "Large"]);
    let b = d.looks.body();
    assert_eq!((b.font.as_str(), b.size_pt), ("Georgia", 11.0));
    assert!(near(b.after, 8.0) && near(b.before, 0.0) && near(b.line, 1.07), "{b:?}");
    let h = d.looks.style(PStyle::H1).unwrap();
    assert_eq!((h.font.as_str(), h.size_pt, h.color as u32, h.bold), ("Verdana", 16.0, 0xFF2F_5496, false));
    assert!(near(h.before, 12.0) && near(h.after, 0.0));
    // The text has only what is different from its style.
    let r = &d.paras[1].runs[0];
    assert_eq!((r.font.clone(), r.size, r.color, d.paras[1].after), (None, 0.0, 0, None));
    assert_eq!((d.paras[2].runs[0].size, d.paras[2].runs[0].b), (14.0, true));
    assert!(!d.paras[0].runs[0].b);
}

#[test]
fn the_page_has_its_size_and_margins() {
    let d = word("", &format!("{NORMAL}a</p>"));
    let p = &d.looks.page;
    assert!(near(p.w, 612.0) && near(p.h, 792.0) && near(p.left, 90.0) && near(p.right, 108.0) && near(p.top, 72.0) && near(p.bottom, 36.0), "{p:?}");
}

#[test]
fn a_second_section_has_a_page_of_its_own() {
    let body = format!(
        "{NORMAL}wide</p>\n\n</div>\n\n<span style='font-size:11.0pt'><br clear=all\nstyle='page-break-before:always;mso-break-type:section-break'>\n</span>\n\n<div class=WordSection2>\n\n{NORMAL}high</p>"
    );
    let d = word("@page WordSection2\n\t{size:11.0in 8.5in;\n\tmso-page-orientation:landscape;\n\tmargin:.5in .5in .5in .5in;\n\tmso-columns:2 even .25in;}\ndiv.WordSection2\n\t{page:WordSection2;}", &body);
    assert_eq!(texts(&d), ["wide", "high"]);
    assert!(d.paras[0].section_break);
    let first = d.paras[0].section_page.as_ref().unwrap();
    assert!(near(first.w, 612.0) && near(first.left, 90.0));
    let last = &d.looks.page;
    assert!(near(last.w, 792.0) && near(last.h, 612.0) && last.cols == 2 && near(last.col_gap, 18.0), "{last:?}");
    assert!(!d.paras[1].page_break, "the section starts the page, once");
}

#[test]
fn page_breaks_and_empty_paragraphs() {
    let d = word("", &format!("{NORMAL}one</p>\n\n{NORMAL}<o:p>&nbsp;</o:p></p>\n\n<span style='font-size:11.0pt'><br clear=all style='mso-special-character:line-break;\npage-break-before:always'>\n</span>\n\n{NORMAL}<o:p>&nbsp;</o:p></p>\n\n{NORMAL}two</p>"));
    assert_eq!(texts(&d), ["one", "", "", "two"]);
    assert_eq!(d.paras.iter().map(|p| p.page_break).collect::<Vec<_>>(), [false, false, true, false]);
    let d = word("", &format!("{NORMAL}one<span style='mso-special-character:line-break'><br clear=all style='page-break-before:always'></span>two</p>"));
    assert_eq!(texts(&d), ["one", "two"]);
    assert!(d.paras[1].page_break);
}

const LISTS: &str = " /* List Definitions */\n @list l0\n\t{mso-list-id:123456;\n\tmso-list-type:hybrid;\n\tmso-list-template-ids:-1 67698703;}\n@list l0:level1\n\t{mso-level-tab-stop:none;\n\tmso-level-number-position:left;\n\ttext-indent:-.25in;}\n\
    @list l0:level2\n\t{mso-level-number-format:alpha-lower;\n\tmso-level-tab-stop:none;\n\tmso-level-number-position:left;\n\tmargin-left:1.0in;\n\ttext-indent:-.25in;}\n@list l0:level3\n\t{mso-level-number-format:roman-upper;\n\tmso-level-text:\"%1\\.%3\\)\";}\n\
    @list l1\n\t{mso-list-id:99;}\n@list l1:level1\n\t{mso-level-number-format:bullet;\n\tmso-level-text:\\F0B7;\n\tmso-level-tab-stop:none;\n\tmso-level-number-position:left;\n\ttext-indent:-.25in;\n\tfont-family:Symbol;}\n\
    @list l1:level2\n\t{mso-level-number-format:bullet;\n\tmso-level-text:o;\n\tfont-family:\"Courier New\";}\n@list l0:level1 lfo3\n\t{mso-level-start-at:7;}\nol\n\t{margin-bottom:0in;}\nul\n\t{margin-bottom:0in;}";

fn item(list: &str, mark: &str, text: &str) -> String {
    format!(
        "<p class=MsoListParagraphCxSpMiddle style='text-indent:-.25in;mso-list:{list}'><![if !supportLists]><span\nstyle='mso-fareast-font-family:Georgia;mso-bidi-font-family:Georgia'><span\nstyle='mso-list:Ignore'>{mark}<span style='font:7.0pt \"Times New Roman\"'>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;\n</span></span></span><![endif]>{text}<o:p></o:p></p>\n\n"
    )
}

#[test]
fn lists_with_their_definition() {
    let body = [
        item("l0 level1 lfo1", "1.", "first"),
        item("l0 level2 lfo1", "a.", "under it"),
        item("l0 level3 lfo1", "1.I)", "and under that"),
        item("l0 level1 lfo1", "2.", "second"),
        item("l1 level1 lfo2", "<span style='font-family:Symbol'>·</span>", "a point"),
        item("l1 level2 lfo2", "o", "a small one"),
        item("l0 level1 lfo3", "7.", "from seven"),
        item("l0 level1 lfo3", "8.", "eight"),
    ]
    .concat();
    let d = word(LISTS, &body);
    assert_eq!(texts(&d), ["first", "under it", "and under that", "second", "a point", "a small one", "from seven", "eight"]);
    assert_eq!(labels(&d), ["1.", "a.", "1.I)", "2.", "•", "o", "7.", "8."]);
    assert_eq!(d.paras.iter().map(|p| p.level).collect::<Vec<_>>(), [0, 1, 2, 0, 0, 1, 0, 0]);
    assert!(d.paras[0].style == PStyle::Number && d.paras[4].style == PStyle::Bullet);
}

#[test]
fn lists_of_a_mail_without_their_definition() {
    // The answer to a mail keeps the paragraphs, but often not the styles at its top.
    let body = [
        item("l0 level1 lfo1", "3)", "third"),
        item("l0 level1 lfo1", "4)", "fourth"),
        item("l0 level1 lfo2", "<span style='font-family:Wingdings'>§</span>", "square"),
        item("l0 level1 lfo3", "1)", "a new list"),
        item("l0 level2 lfo3", "(b)", "letters"),
    ]
    .concat();
    let d = open("mail.html", format!("<html><body><div>{body}</div></body></html>").as_bytes());
    assert_eq!(texts(&d), ["third", "fourth", "square", "a new list", "letters"]);
    assert_eq!(labels(&d), ["3)", "4)", "▪", "1)", "(b)"]);
}

#[test]
fn lists_of_a_filtered_page_are_only_text() {
    let li = |mark: &str, text: &str| format!("<p class=MsoListParagraph style='text-indent:-.25in'>{mark}<span\nstyle='font:7.0pt \"Times New Roman\"'>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp; </span>{text}</p>\n");
    let body = format!("{}{}{}{NORMAL}1. This is a sentence.</p>", li("<span style='font-family:Symbol'>·</span>", "point"), li("i.", "one"), li("ii.", "two"));
    let d = word("", &body);
    assert_eq!(texts(&d), ["point", "one", "two", "1. This is a sentence."]);
    assert_eq!(labels(&d), ["•", "i.", "ii.", ""]);
}

#[test]
fn lists_as_list_tags_count_once() {
    let d = word(LISTS, "<ol style='margin-top:0in' start=1 type=1>\n <li class=MsoNormal style='mso-list:l0 level1 lfo1'>one<o:p></o:p></li>\n <li class=MsoNormal style='mso-list:l0 level1 lfo1'>two<o:p></o:p></li>\n <ol style='margin-top:0in' start=1 type=a>\n  <li class=MsoNormal style='mso-list:l0 level2 lfo1'>deep</li>\n </ol>\n</ol>");
    assert_eq!(texts(&d), ["one", "two", "deep"]);
    assert_eq!(labels(&d), ["1.", "2.", "a."]);
}

#[test]
fn a_heading_with_a_number_stays_a_heading() {
    let d = word(LISTS, "<h1 style='margin-left:.25in;text-indent:-.25in;mso-list:l0 level1 lfo1'><![if !supportLists]><span><span style='mso-list:Ignore'>1.<span style='font:7.0pt \"Times New Roman\"'>&nbsp; </span></span></span><![endif]>Aim</h1>");
    assert_eq!((d.paras[0].style, d.paras[0].text()), (PStyle::H1, "Aim".into()));
    assert_eq!(labels(&d), ["1."]);
}

#[test]
fn tabs_spaces_and_signs() {
    let d = word("", &format!("<p class=MsoNormal style='tab-stops:right dotted 6.0in'>Part<span style='mso-tab-count:1 dotted'>.......... </span>5<span style='mso-tab-count:2'>      </span>x<span style='mso-spacerun:yes'>&nbsp;&nbsp; </span>y</p>{NORMAL}See <span style='font-family:Wingdings;mso-ascii-font-family:Georgia;mso-char-type:symbol'><span style='mso-char-type:symbol;mso-symbol-font-family:Wingdings'>à</span></span> and <span style='font-family:Wingdings'>J</span></p>"));
    assert_eq!(texts(&d), ["Part\t5\t\tx   y", "See → and ☺"]);
    let g = d.paras[0].geo.as_ref().unwrap();
    assert_eq!(g.stops, [geo::Stop { at: 432.0, kind: geo::StopKind::Right, lead: Some('.') }]);
}

#[test]
fn what_the_paragraph_says_of_its_place() {
    let d = word("", "<div style='mso-element:para-border-div;border:none;border-bottom:solid #4F81BD 1.0pt;\nmso-border-bottom-alt:solid #4F81BD .5pt;padding:0in 0in 4.0pt 0in'>\n<p class=MsoNormal style='margin-right:1.0in;line-height:20.0pt;mso-line-height-rule:exactly;border:none;background:#DDEEFF'>x</p>\n</div>");
    let g = d.paras[0].geo.as_ref().unwrap();
    assert!(near(g.right.unwrap(), 72.0));
    assert_eq!(g.line, Some(geo::LineRule::Exact(20.0)));
    assert_eq!(g.shade.map(|c| c as u32), Some(0xFFDD_EEFF));
    let r = g.rules[geo::BOTTOM].unwrap();
    assert!(near(r.width, 0.5) && near(r.space, 4.0) && r.color as u32 == 0xFF4F_81BD, "{r:?}");
    assert!(g.rules[geo::TOP].is_none_or(|r| r.width == 0.0));
}

fn notes(kind: &str, mark: &str, many: bool) -> String {
    let b = if kind == "ftn" { "foot" } else { "end" };
    let two = if many { format!("<p class=MsoFootnoteText>More of it.</p>") } else { String::new() };
    format!(
        "<div style='mso-element:{b}note-list'><![if !support{}notes]><br clear=all>\n\n<hr align=left size=1 width=\"33%\">\n\n<![endif]>\n\n<div style='mso-element:{b}note' id={kind}1>\n\n\
         <p class=MsoFootnoteText><a style='mso-{b}note-id:{kind}1' href=\"#_{kind}ref1\"\nname=\"_{kind}1\" title=\"\"><span class=MsoFootnoteReference><span style='mso-special-character:\n{b}note'><![if !support{}notes]>[{mark}]<![endif]></span></span></a> The {b} note.</p>{two}\n\n</div>\n\n</div>",
        if kind == "ftn" { "Foot" } else { "End" },
        if kind == "ftn" { "Foot" } else { "End" },
    )
}

#[test]
fn footnotes_and_endnotes() {
    let at = |kind: &str, mark: &str| format!("<a style='mso-footnote-id:{kind}1' href=\"#_{kind}1\" name=\"_{kind}ref1\" title=\"\"><span class=MsoFootnoteReference><![if !supportFootnotes]>[{mark}]<![endif]></span></a>");
    let d = word("", &format!("{NORMAL}A claim{} and another{}.</p>\n</div>{}{}<div>", at("ftn", "1"), at("edn", "i"), notes("ftn", "1", true), notes("edn", "i", false)));
    assert_eq!(d.footnotes, ["The foot note.\nMore of it."]);
    assert_eq!(d.endnotes, ["The end note."]);
    assert_eq!(d.paras.len(), 1, "{:?}", texts(&d));
    assert!(d.paras[0].text().starts_with("A claim¹ and another"), "{}", d.paras[0].text());
    assert!(!d.paras[0].text().contains('['));
}

#[test]
fn comments_stand_at_their_paragraph() {
    let body = format!(
        "{NORMAL}before</p>{NORMAL}<a style='mso-comment-reference:AB_1;mso-comment-date:20270102T1030'>The price</a><span class=MsoCommentReference><span style='font-size:8.0pt'><![if !supportAnnotations]><a class=msocomanchor id=\"_anchor_1\" onmouseover=\"msoCommentShow('_anchor_1','_com_1')\" href=\"#_msocom_1\" language=JavaScript name=\"_msoanchor_1\">[AB1]</a><![endif]><span style='mso-special-character:comment'>&nbsp;</span></span></span> is high.</p>\n</div>\
         <div style='mso-element:comment-list'><![if !supportAnnotations]>\n<hr class=msocomoff align=left size=1 width=\"33%\">\n<![endif]>\n<div style='mso-element:comment'><![if !supportAnnotations]>\n<div id=\"_com_1\" class=msocomtxt language=JavaScript><![endif]><span style='mso-comment-author:\"Anna Berg\"'><![if !supportAnnotations]><a name=\"_msocom_1\"></a><![endif]>\n\
         <p class=MsoCommentText><span class=MsoCommentReference><span style='font-size:8.0pt'><span style='mso-special-character:comment'>&nbsp;<![if !supportAnnotations]><a href=\"#_msoanchor_1\" class=msocomoff>[AB1]</a><![endif]></span></span></span>Ask them again.</p>\n</span><![if !supportAnnotations]></div>\n<![endif]></div>\n</div><div>"
    );
    let d = word("", &body);
    assert_eq!(texts(&d), ["before", "The price is high."]);
    assert_eq!(d.comments.len(), 1);
    let c = &d.comments[0];
    assert_eq!((c.author.as_str(), c.text.as_str(), c.para, c.quote.as_str()), ("Anna Berg", "Ask them again.", Some(1), "The price"));
    assert!(c.date.starts_with("2027-01-02T10:30"), "{}", c.date);
}

#[test]
fn recorded_changes_stay_changes() {
    let d = word("span.msoIns\n\t{mso-style-type:export-only;\n\ttext-decoration:underline;}\nspan.msoDel\n\t{text-decoration:line-through;\n\tcolor:red;}", &format!("{NORMAL}We <span class=msoDel><del cite=\"mailto:Anna%20Berg\" datetime=\"2027-01-02T10:30\">will</del></span><span class=msoIns><ins cite=\"mailto:Anna%20Berg\" datetime=\"2027-01-02T10:31\">may</ins></span> go.</p>"));
    let r: Vec<_> = d.paras[0].runs.iter().map(|r| (r.text.as_str(), r.rev, r.u, r.strike)).collect();
    assert_eq!(r, [("We ", 0, false, false), ("will", 2, false, false), ("may", 1, false, false), (" go.", 0, false, false)]);
    assert_eq!(d.paras[0].runs[1].by.as_ref().map(|b| (b.author.clone(), b.date.starts_with("2027-01-02T10:30"))), Some(("Anna Berg".into(), true)));
    assert_eq!(d.accepted().paras[0].text(), "We may go.");
}

#[test]
fn hidden_text_and_what_only_outlook_reads() {
    let d = word("", &format!("{NORMAL}a<span style='display:none;mso-hide:all'>secret</span>b</p><!--[if mso]><p>only Outlook</p><![endif]--><!--[if !mso]><!--><p class=MsoNormal>all others</p><!--<![endif]--><!--[if supportFields]><span style='mso-element:field-begin'></span> DATE <span style='mso-element:field-separator'></span><![endif]-->"));
    assert_eq!(d.paras[0].runs.iter().map(|r| (r.text.as_str(), r.hidden)).collect::<Vec<_>>(), [("a", false), ("secret", true), ("b", false)]);
    assert_eq!(texts(&d)[1..], ["all others"]);
}

#[test]
fn tables_have_widths_lines_and_no_row_for_old_browsers() {
    let td = |w: f32, more: &str, t: &str| format!("  <td width={} valign=top style='width:{w}pt;{more}padding:0in 5.4pt 0in 5.4pt'>\n  <p class=MsoNormal style='margin-bottom:0in;line-height:normal'>{t}<o:p></o:p></p>\n  </td>\n", (w / 0.75) as i32);
    let all = "border:solid windowtext 1.0pt;mso-border-alt:solid windowtext .5pt;";
    let next = "border:solid windowtext 1.0pt;border-left:none;mso-border-left-alt:solid windowtext .5pt;mso-border-alt:solid windowtext .5pt;";
    let body = format!(
        "<table class=MsoTableGrid border=1 cellspacing=0 cellpadding=0 style='border-collapse:collapse;border:none;mso-border-alt:solid windowtext .5pt;mso-yfti-tbllook:1184;mso-padding-alt:0in 5.4pt 0in 5.4pt'>\n\
         <thead>\n <tr style='mso-yfti-irow:0;mso-yfti-firstrow:yes'>\n{}{} </tr>\n</thead>\n <tr style='mso-yfti-irow:1;mso-yfti-lastrow:yes'>\n{}{} </tr>\n <![if !supportMisalignedColumns]>\n <tr height=0>\n  <td width=100 style='border:none'></td>\n  <td width=300 style='border:none'></td>\n </tr>\n <![endif]>\n</table>",
        td(75.0, all, "a"), td(225.0, next, "b"), td(75.0, all, "c"), td(225.0, next, "d")
    );
    let d = word("", &body);
    let t = d.paras[0].table.as_ref().unwrap();
    assert_eq!(t.rows, [["a", "b"], ["c", "d"]]);
    assert!(t.borders && t.repeat_header);
    assert!(near(t.widths[1] / t.widths[0], 3.0), "{:?}", t.widths);
    assert!(near(t.cell_pad, 5.4));
}

#[test]
fn names_of_styles_and_the_author() {
    let d = word("", "<p class=MsoTitle>T</p><p class=MsoSubtitle>S</p><p class=MsoQuote>Q</p><p class=MsoHeading7>h</p>");
    assert_eq!(d.paras.iter().map(|p| p.style).collect::<Vec<_>>()[..3], [PStyle::Title, PStyle::Subtitle, PStyle::Quote]);
}

#[test]
fn other_web_pages_read_as_before() {
    let d = open("p.html", b"<html><head><style>p{color:#FFFFFF;font-size:40pt}</style></head><body><p style='display:none'>gone</p><p>x</p></body></html>");
    assert_eq!(texts(&d), ["x"]);
    assert_eq!((d.paras[0].runs[0].size, d.paras[0].runs[0].color), (0.0, 0));
}

fn mht(main: &str, more: &str) -> Vec<u8> {
    format!(
        "MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=\"----=_NextPart_01D\"\r\n\r\nThis document is a Single File Web Page, also known as a Web Archive file.\r\n\r\n------=_NextPart_01D\r\nContent-Location: file:///C:/1/plan.htm\r\nContent-Transfer-Encoding: quoted-printable\r\nContent-Type: text/html; charset=\"windows-1252\"\r\n\r\n{}\r\n{more}------=_NextPart_01D--\r\n",
        main.replace('=', "=3D").replace('\n', "\r\n")
    )
    .into_bytes()
}

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

#[test]
fn a_page_in_one_file_has_its_pictures_and_headers() {
    let css = "@page WordSection1\n\t{mso-header:url(\"plan_files/header.htm\") h1;\n\tmso-footer:url(\"plan_files/header.htm\") f1;}";
    let html = page(css, &format!("{NORMAL}Caf=E9</p>{NORMAL}<!--[if gte vml 1]><v:shape id=\"p\"><v:imagedata src=\"plan_files/image001.png\"/></v:shape><![endif]--><![if !vml]><img width=40 height=20\nsrc=\"plan_files/image002.png\" v:shapes=\"p\"><![endif]></p>")).replace("Caf=E9", "Café");
    let field = |name: &str, shows: &str| format!("<!--[if supportFields]><span style='mso-element:field-begin'></span><span style='mso-spacerun:yes'> </span>{name}<span style='mso-spacerun:yes'>   </span>\\* MERGEFORMAT <span style='mso-element:field-separator'></span><![endif]-->{shows}<!--[if supportFields]><span style='mso-element:field-end'></span><![endif]-->");
    let head = format!("<html><body><div style='mso-element:header' id=h1><p class=MsoHeader>Plan<o:p></o:p></p></div><div style='mso-element:footer' id=f1><p class=MsoFooter>Page {} of {}</p></div></body></html>", field("PAGE", "1"), field("NUMPAGES", "3"));
    let more = format!("------=_NextPart_01D\r\nContent-Location: file:///C:/1/plan_files/image002.png\r\nContent-Transfer-Encoding: base64\r\nContent-Type: image/png\r\n\r\n{PNG}\r\n\r\n------=_NextPart_01D\r\nContent-Location: file:///C:/1/plan_files/header.htm\r\nContent-Transfer-Encoding: quoted-printable\r\nContent-Type: text/html; charset=\"us-ascii\"\r\n\r\n{}\r\n\r\n", head.replace('=', "=3D"));
    let bytes: Vec<u8> = String::from_utf8(mht(&html, &more)).unwrap().replace('é', "=E9").into_bytes();
    for name in ["plan.mht", "plan.mhtml", "plan.doc"] {
        let d = open(name, &bytes);
        assert_eq!(d.paras[0].text(), "Café");
        let im = d.paras[1].image.as_ref().expect("the picture of the file");
        assert_eq!((im.ext.as_str(), im.w, im.h), ("png", 40, 20));
        assert_eq!((d.header.as_str(), d.footer.as_str()), ("Plan\t", "Page {PAGE} of {PAGES}\t"), "both stand at the left");
    }
}

#[test]
fn a_picture_of_a_mail_has_the_name_of_its_part() {
    let more = format!("------=_NextPart_01D\r\nContent-ID: <image001.png@01DB.5A10>\r\nContent-Transfer-Encoding: base64\r\nContent-Type: image/png; name=\"image001.png\"\r\n\r\n{PNG}\r\n");
    let d = open("mail.mht", &mht(&page("", &format!("{NORMAL}x</p>{NORMAL}<img src=\"cid:image001.png@01DB.5A10\"></p>")), &more));
    assert!(d.paras[1].image.is_some());
}

#[test]
fn damaged_pages_do_no_harm() {
    let whole = page(LISTS, &format!("{}{}{}", item("l0 level1 lfo1", "1.", "a"), notes("ftn", "1", true), item("l9 level99 lfo1", "", "b")));
    for end in (0..whole.len()).step_by(37) {
        if whole.is_char_boundary(end) {
            open("x.html", format!("<html>{}", &whole[..end]).as_bytes());
        }
    }
    for bad in ["mso-list:l0 level0 lfo1", "mso-list:", "mso-list:l0 level4000000000 lfo1", "mso-tab-count:999999999", "tab-stops:right", "mso-columns:900 even x"] {
        let d = word(LISTS, &format!("<p class=MsoNormal style='{bad}'>t<span style='{bad}'> u</span></p>"));
        assert!(d.paras.iter().any(|p| p.text().starts_with('t')), "{bad}");
        assert!(texts(&d).concat().len() < 2000);
    }
}
