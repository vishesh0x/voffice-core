//! Text of OpenDocument files that stands in fields, indexes, shapes and ruby, and what a save keeps of it.

use documents_core::doc::{odt, Doc, Para};

const OPEN: &str = r#"<?xml version="1.0"?><office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:ooow="http://openoffice.org/2004/writer" office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text>"#;

fn open(body: &str) -> Doc {
    odt::read(format!("{OPEN}{body}</office:text></office:body></office:document>").as_bytes(), false).unwrap()
}

fn texts(d: &Doc) -> Vec<String> {
    d.paras.iter().map(|p| p.text_box.as_ref().map_or_else(|| p.text(), |b| format!("[{}]", b.text))).collect()
}

fn content(d: &Doc) -> String {
    let z = documents_core::platform_logic::zip_read(&odt::write(d)).unwrap();
    String::from_utf8(z.into_iter().find(|(n, _)| n == "content.xml").unwrap().1).unwrap()
}

#[test]
fn fields_show_their_value_and_stay_fields() {
    let d = open(
        r#"<text:sequence-decls><text:sequence-decl text:display-outline-level="0" text:name="Table"/></text:sequence-decls>
<text:p>Table <text:sequence text:ref-name="refTable0" text:name="Table" text:formula="ooow:Table+1" style:num-format="1">1</text:sequence>: Sales on <text:date text:date-value="2024-03-15" style:data-style-name="N37">03/15/24</text:date></text:p>
<text:p><text:initial-creator>Ann Lee</text:initial-creator>, <text:reference-ref text:ref-name="gone" text:reference-format="text">see above</text:reference-ref>, <text:conditional-text text:condition="ooow:1" text:string-value-if-true="yes">yes</text:conditional-text></text:p>
<text:p>a<text:hidden-text text:condition="ooow:1" text:string-value="secret" text:is-hidden="true"/>b<text:hidden-text text:condition="ooow:0" text:string-value="seen" text:is-hidden="false"/></text:p>
<text:p><text:drop-down text:name="d"><text:label text:value="One"/><text:label text:value="Two" text:current-selected="true"/></text:drop-down></text:p>"#,
    );
    assert_eq!(texts(&d), ["Table 1: Sales on 03/15/24", "Ann Lee, see above, yes", "abseen", "Two"]);
    let x = content(&d);
    assert!(x.contains(r#"<text:sequence-decl text:display-outline-level="0" text:name="Table"/></text:sequence-decls><text:p"#), "{x}");
    assert!(x.contains(r#"<text:sequence text:ref-name="refTable0" text:name="Table" text:formula="ooow:Table+1">1</text:sequence>"#), "{x}");
    assert!(x.contains(r#"<text:date text:date-value="2024-03-15">03/15/24</text:date>"#) && x.contains("<text:initial-creator>Ann Lee<") && !x.contains("reference-ref"), "{x}");
    assert_eq!(texts(&odt::read(&odt::write(&d), false).unwrap()), texts(&d));
    // A value that the user changed is plain text.
    let mut d = d;
    let r = d.paras[0].runs.iter_mut().find(|r| r.text == "1").unwrap();
    r.text = "7".into();
    assert!(content(&d).contains("Table 7: Sales"));
}

#[test]
fn indexes_with_titles_ruby_and_shapes_are_read() {
    let d = open(
        r#"<text:table-of-content text:name="t"><text:table-of-content-source/><text:index-body><text:index-title text:name="h"><text:p>Contents</text:p></text:index-title><text:p><text:a xlink:href="http://e.org">Scope<text:tab/>1</text:a></text:p></text:index-body></text:table-of-content>
<text:illustration-index><text:index-body><text:p>Figure 1<text:tab/>2</text:p></text:index-body></text:illustration-index>
<text:bibliography><text:index-body><text:p>[Lee] Book</text:p></text:index-body></text:bibliography>
<text:numbered-paragraph><text:p>Numbered</text:p></text:numbered-paragraph>
<text:p>x<text:ruby><text:ruby-base>base</text:ruby-base><text:ruby-text>small</text:ruby-text></text:ruby>y <text:meta>meta</text:meta><text:toc-mark text:string-value="q"/></text:p>
<draw:g><draw:circle><text:p>round</text:p></draw:circle><draw:polygon><text:p>poly</text:p></draw:polygon></draw:g>"#,
    );
    assert_eq!(texts(&d), ["Contents", "Scope\t1", "Figure 1\t2", "[Lee] Book", "Numbered", "xbasey meta", "[round]", "[poly]"]);
    assert!(d.paras.iter().all(|p: &Para| p.table.is_none()));
}

#[test]
fn boxes_and_tables_inside_a_cell_keep_their_text() {
    let cell = |x: &str| format!("<table:table-cell>{x}</table:table-cell>");
    let inner = format!("<table:table><table:table-row>{}{}</table:table-row></table:table>", cell("<text:p>in 1</text:p>"), cell("<text:p>in 2</text:p>"));
    let d = open(&format!(
        "<table:table><table:table-row>{}{}</table:table-row></table:table>",
        cell(&format!("<text:p>before</text:p>{inner}<text:p>after</text:p>")),
        cell("<text:p><draw:frame><draw:text-box><text:p>box</text:p></draw:text-box></draw:frame></text:p>")
    ));
    let again = odt::read(&odt::write(&d), false).unwrap();
    for d in [d, again] {
        let t = d.paras[0].table.as_ref().unwrap();
        assert_eq!(t.rows, [["before\nafter", "box"]]);
        // A table in the cell stays a table.
        let nested = t.rich_at(0, 0).unwrap()[1].table.as_ref().unwrap();
        assert_eq!(nested.rows, [["in 1", "in 2"]]);
    }
}
