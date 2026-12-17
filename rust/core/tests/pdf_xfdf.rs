use documents_core::pdf_annot::*;
use documents_core::pdf_edit::{add_note, add_text_markup, markup_boxes};
use lopdf::{dictionary, Dictionary, Document, Object, Stream};

/// `pages` pages of 600 x 800; `rotated`: crop box [50 60 550 760] and /Rotate 90 (shown 700 x 500).
fn page_pdf(pages: usize, rotated: bool) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
    let mut kids = Vec::new();
    for _ in 0..pages {
        let c = doc.add_object(Stream::new(Dictionary::new(), b"BT /F1 14 Tf 100 600 Td (Hello annotations) Tj ET".to_vec()));
        let mut page = dictionary! { "Type" => "Page", "Parent" => pages_id, "Contents" => c, "MediaBox" => vec![0.into(), 0.into(), 600.into(), 800.into()], "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } } };
        if rotated {
            page.set("CropBox", vec![50.into(), 60.into(), 550.into(), 760.into()]);
            page.set("Rotate", 90);
        }
        kids.push(Object::Reference(doc.add_object(page)));
    }
    doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => pages as i64 }));
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", cat);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn close(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32), tol: f32) -> bool {
    (a.0 - b.0).abs() < tol && (a.1 - b.1).abs() < tol && (a.2 - b.2).abs() < tol && (a.3 - b.3).abs() < tol
}

fn sample() -> Vec<u8> {
    let base = page_pdf(2, false);
    let items = vec![
        NewAnnot { kind: AnnotKind::Ink, points: vec![0.1, 0.1, 0.2, 0.15, 0.3, 0.12, 0.1, 0.3, 0.25, 0.32], stroke_lens: vec![3, 2], width: 2.0, rgb: 0x1050E0, text: "pen note".into(), ..Default::default() },
        NewAnnot { kind: AnnotKind::Line, points: vec![0.1, 0.5, 0.4, 0.6], width: 2.0, rgb: 0xE02020, arrow_end: true, ..Default::default() },
        NewAnnot { kind: AnnotKind::Square, rect: (0.5, 0.3, 0.7, 0.45), width: 2.0, rgb: 0x008000, fill: Some(0xC0FFC0), opacity: 0.8, text: "box".into(), ..Default::default() },
        NewAnnot { kind: AnnotKind::Circle, rect: (0.75, 0.3, 0.95, 0.45), width: 3.0, rgb: 0x800080, ..Default::default() },
        NewAnnot { kind: AnnotKind::FreeText, rect: (0.1, 0.7, 0.45, 0.85), width: 1.0, rgb: 0x202020, fill: Some(0xFFFFE0), text: "Typewriter text".into(), font_size: 14.0, align: 1, ..Default::default() },
        NewAnnot { kind: AnnotKind::Callout, rect: (0.55, 0.7, 0.85, 0.8), points: vec![0.95, 0.95], rgb: 0x0000C0, text: "Look here".into(), font_size: 12.0, ..Default::default() },
        NewAnnot { kind: AnnotKind::Stamp, rect: (0.55, 0.5, 0.85, 0.62), rgb: 0xC00000, label: "NotApproved".into(), ..Default::default() },
    ];
    let out = add_annots(&base, 0, &items, "Asha").unwrap();
    let out = add_text_markup(&out, 0, "Highlight", &[(0.1, 0.1, 0.4, 0.13)], [1.0, 0.85, 0.2], "marked", "Ravi").unwrap();
    let out = add_text_markup(&out, 1, "StrikeOut", &[(0.2, 0.2, 0.5, 0.24)], [0.9, 0.1, 0.1], "", "Ravi").unwrap();
    add_note(&out, 1, 0.3, 0.3, "sticky", "Meera").unwrap()
}

#[test]
fn export_then_import_round_trips() {
    let doc = sample();
    let before = list_annots(&doc).unwrap();
    let xfdf = export_xfdf(&doc).unwrap();
    for needle in [
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
        "<xfdf xmlns=\"http://ns.adobe.com/xfdf/\"",
        "<ink page=\"0\"",
        "<inklist><gesture>",
        "<line page=\"0\"",
        "tail=\"OpenArrow\"",
        "<square page=\"0\"",
        "color=\"#008000\"",
        "interior-color=\"#C0FFC0\"",
        "opacity=\"0.8\"",
        "<circle page=\"0\"",
        "<freetext page=\"0\"",
        "text-align=\"center\"",
        "<defaultappearance>",
        "intent=\"FreeTextCallout\"",
        "callout=\"",
        "<stamp page=\"0\"",
        "icon=\"NotApproved\"",
        "<highlight page=\"0\"",
        "quads=\"",
        "<strikeout page=\"1\"",
        "<text page=\"1\"",
        "icon=\"Comment\"",
        "title=\"Asha\"",
        "title=\"Meera\"",
        "<contents>pen note</contents>",
        "<contents>marked</contents>",
        "<contents>sticky</contents>",
        "flags=\"print\"",
        "name=\"voffice-",
    ] {
        assert!(xfdf.contains(needle), "missing {needle} in:\n{xfdf}");
    }
    let (back, n) = import_xfdf_counted(&page_pdf(2, false), &xfdf).unwrap();
    assert_eq!(n, before.len());
    let after = list_annots(&back).unwrap();
    assert_eq!(after.len(), before.len());
    for (a, b) in before.iter().zip(&after) {
        assert_eq!((a.page, &a.kind, &a.contents, &a.author, a.rgb, &a.label), (b.page, &b.kind, &b.contents, &b.author, b.rgb, &b.label), "{a:?} vs {b:?}");
        assert!(close(a.rect, b.rect, 0.02), "{} rect {:?} vs {:?}", a.kind, a.rect, b.rect);
        assert!((a.opacity - b.opacity).abs() < 0.01);
    }
    // Highlight geometry survives as markup boxes; callout leader survives in the display list.
    assert_eq!(markup_boxes(&back).unwrap().iter().map(|m| m.kind.as_str()).collect::<Vec<_>>(), ["Highlight", "StrikeOut"]);
    let d = page_display(&back, 0).unwrap();
    let callout = d.iter().find(|i| i.kind == "callout").unwrap();
    assert!((callout.points[0] - 0.95).abs() < 0.01 && (callout.points[1] - 0.95).abs() < 0.01, "{callout:?}");
    let ink = d.iter().find(|i| i.kind == "ink").unwrap();
    assert_eq!(ink.stroke_lens, vec![3, 2]);
    // Re-exporting the import is stable in kinds.
    let again = export_xfdf(&back).unwrap();
    assert_eq!(again.matches("<contents>").count(), xfdf.matches("<contents>").count());
}

#[test]
fn round_trips_on_rotated_cropped_page() {
    let base = page_pdf(1, true);
    let items = vec![
        NewAnnot { kind: AnnotKind::Square, rect: (0.2, 0.2, 0.5, 0.4), width: 2.0, rgb: 0x008000, ..Default::default() },
        NewAnnot { kind: AnnotKind::Ink, points: vec![0.1, 0.8, 0.3, 0.7, 0.5, 0.85], width: 2.0, rgb: 0x1050E0, ..Default::default() },
        NewAnnot { kind: AnnotKind::FreeText, rect: (0.6, 0.1, 0.9, 0.3), rgb: 0x202020, text: "rotated".into(), ..Default::default() },
    ];
    let doc = add_annots(&base, 0, &items, "Asha").unwrap();
    let before = list_annots(&doc).unwrap();
    let back = import_xfdf(&base, &export_xfdf(&doc).unwrap()).unwrap();
    let after = list_annots(&back).unwrap();
    assert_eq!(after.len(), before.len());
    for (a, b) in before.iter().zip(&after) {
        assert_eq!(a.kind, b.kind);
        assert!(close(a.rect, b.rect, 0.01), "{} {:?} vs {:?}", a.kind, a.rect, b.rect);
    }
}

#[test]
fn imports_acrobat_style_xfdf() {
    // Page is 600x800, so rect 60,640,240,720 is displayed (0.1, 0.1, 0.4, 0.2).
    let xfdf = r##"<?xml version="1.0" encoding="UTF-8"?>
<xfdf xmlns="http://ns.adobe.com/xfdf/" xml:space="preserve">
<annots>
<highlight color="#FFD933" opacity="1" flags="print" name="hl-1" page="0" rect="60,640,240,720" title="Acrobat User" subject="Highlight" date="D:20260101090000Z" creationdate="D:20260101090000Z" quads="60,720,240,720,60,640,240,640"><contents>important bit</contents></highlight>
<text color="#FFD133" flags="print,nozoom,norotate" name="note-1" page="0" rect="300,400,320,420" title="Acrobat User" icon="Comment" state="None"><contents>check this</contents></text>
<ink color="#0000FF" width="3" flags="print" name="ink-1" page="0" rect="60,80,180,160" title="Acrobat User"><inklist><gesture>60,160;120,120;180,80</gesture><gesture>60,80;180,80</gesture></inklist></ink>
<square color="#FF0000" interior-color="#FFFF00" width="2" opacity="0.5" name="sq-1" page="0" rect="300,560,420,640" title="Acrobat User"><contents>boxed</contents></square>
<freetext color="#008000" width="1" name="ft-1" page="0" rect="60,80,240,160" title="Acrobat User" text-align="right"><contents>typed</contents><defaultappearance>/Helv 18 Tf 0 0.5 0 rg</defaultappearance></freetext>
<polygon color="#800080" interior-color="#E0C0FF" width="2" name="pg-1" page="0" rect="60,400,300,560" title="Acrobat User"><contents>tri</contents><vertices>60,560;300,560;180,400</vertices></polygon>
<polyline color="#404040" width="1" name="pl-1" page="0" rect="60,240,300,320" head="None" tail="OpenArrow"><vertices>60,240;180,320;300,240</vertices></polyline>
<underline color="#00AA00" name="ul-1" page="0" rect="60,720,240,740" quads="60,740,240,740,60,720,240,720"/>
<squiggly color="#AA0000" name="sg-1" page="0" rect="60,760,240,780" quads="60,780,240,780,60,760,240,760"/>
<caret color="#000000" name="ct-1" page="0" rect="100,100,110,120"><contents>insert</contents></caret>
<stamp color="#C00000" name="st-1" page="0" rect="360,80,540,140" icon="Approved"><contents>Approved</contents></stamp>
</annots>
</xfdf>"##;
    let (out, n) = import_xfdf_counted(&page_pdf(1, false), xfdf).unwrap();
    assert_eq!(n, 11);
    let l = list_annots(&out).unwrap();
    let kinds: Vec<&str> = l.iter().map(|a| a.kind.as_str()).collect();
    assert_eq!(kinds, ["Highlight", "Text", "Ink", "Square", "FreeText", "Polygon", "PolyLine", "Underline", "Squiggly", "Caret", "Stamp"]);
    assert_eq!((l[0].contents.as_str(), l[0].author.as_str(), l[0].rgb, l[0].id.as_str()), ("important bit", "Acrobat User", 0xFFD933, "hl-1"));
    assert!(close(l[0].rect, (0.1, 0.1, 0.4, 0.2), 0.01), "{:?}", l[0].rect);
    assert_eq!(l[1].contents, "check this");
    assert_eq!(l[2].rgb, 0x0000FF);
    assert!(close(l[3].rect, (0.5, 0.2, 0.7, 0.3), 0.01) && (l[3].opacity - 0.5).abs() < 0.01);
    assert_eq!((l[4].contents.as_str(), l[4].rgb), ("typed", 0x008000));
    assert_eq!(l[10].label, "Approved");
    let d = page_display(&out, 0).unwrap();
    let ink = d.iter().find(|i| i.kind == "ink").unwrap();
    assert_eq!(ink.stroke_lens, vec![3, 2]);
    assert!(d.iter().any(|i| i.kind == "polygon" && i.fill == 0xE0C0FF));
    assert!(d.iter().any(|i| i.kind == "line" && i.arrow_end));
    let ft = d.iter().find(|i| i.kind == "text").unwrap();
    assert!((ft.font_size - 18.0 / 600.0).abs() < 0.001, "{ft:?}");
    assert_eq!(markup_boxes(&out).unwrap().len(), 3);
    // And it all exports again.
    let back = export_xfdf(&out).unwrap();
    for needle in ["<polygon", "<polyline", "<caret", "<squiggly", "<underline", "name=\"hl-1\""] {
        assert!(back.contains(needle), "missing {needle} in:\n{back}");
    }
}

#[test]
fn entities_cdata_and_namespaces() {
    let xfdf = r#"<x:xfdf xmlns:x="http://ns.adobe.com/xfdf/"><x:annots>
<x:square page='0' rect='60,640,240,720' color='#FF0000' name='a&quot;b' title='Tom &amp; Jerry'><x:contents>5 &lt; 6 &amp; 7 &gt; 2 &#8212; ok &#x2713;</x:contents></x:square>
<x:text page="0" rect="60,80,80,100" icon="Comment"><x:contents><![CDATA[raw <not-a-tag> & stuff]]></x:contents><x:contents-richtext><body><p>rich</p></body></x:contents-richtext></x:text>
</x:annots></x:xfdf>"#;
    let out = import_xfdf(&page_pdf(1, false), xfdf).unwrap();
    let l = list_annots(&out).unwrap();
    assert_eq!(l.len(), 2);
    assert_eq!(l[0].contents, "5 < 6 & 7 > 2 — ok ✓");
    assert_eq!(l[0].author, "Tom & Jerry");
    assert_eq!(l[0].id, "a\"b");
    assert_eq!(l[1].contents, "raw <not-a-tag> & stuff");
    let exported = export_xfdf(&out).unwrap();
    assert!(exported.contains("5 &lt; 6 &amp; 7 &gt; 2"), "{exported}");
    assert!(exported.contains("title=\"Tom &amp; Jerry\""), "{exported}");
    assert!(exported.contains("name=\"a&quot;b\""), "{exported}");
    let back = import_xfdf(&page_pdf(1, false), &exported).unwrap();
    let l2 = list_annots(&back).unwrap();
    assert_eq!(l2[0].contents, l[0].contents);
    assert_eq!(l2[0].id, "a\"b");
}

#[test]
fn malformed_and_out_of_range() {
    let base = page_pdf(1, false);
    assert!(import_xfdf(&base, "not xml at all").is_err());
    assert!(import_xfdf(&base, "<xfdf><annots><ink page=\"0\">").is_err());
    assert!(import_xfdf(&base, "<xfdf xmlns=\"http://ns.adobe.com/xfdf/\"></xfdf>").is_err(), "no annots element");
    assert!(import_xfdf(&base, "").is_err());
    assert!(export_xfdf(b"not a pdf").is_err());
    // Empty annots is fine; out-of-range pages and unknown elements are skipped, not errors.
    let (same, n) = import_xfdf_counted(&base, "<xfdf><annots/></xfdf>").unwrap();
    assert_eq!(n, 0);
    assert!(list_annots(&same).unwrap().is_empty());
    let xfdf = r##"<xfdf><annots>
<square page="9" rect="0,0,100,100" color="#FF0000"/>
<square rect="0,0,100,100" color="#FF0000"/>
<sound page="0" rect="0,0,20,20"/>
<square page="0" rect="60,640,240,720" color="#00FF00"><contents>kept</contents></square>
<ink page="0" rect="0,0,10,10"><inklist/></ink>
</annots></xfdf>"##;
    let (out, n) = import_xfdf_counted(&base, xfdf).unwrap();
    assert_eq!(n, 1);
    let l = list_annots(&out).unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].contents, "kept");
}

#[test]
fn same_name_replaces_existing() {
    let base = page_pdf(1, false);
    let v1 = r##"<xfdf><annots><square page="0" rect="60,640,240,720" color="#FF0000" name="dup-1" title="A"><contents>first</contents></square></annots></xfdf>"##;
    let v2 = r##"<xfdf><annots><square page="0" rect="120,640,300,720" color="#0000FF" name="dup-1" title="B"><contents>second</contents></square></annots></xfdf>"##;
    let out = import_xfdf(&base, v1).unwrap();
    let out = import_xfdf(&out, v1).unwrap();
    assert_eq!(list_annots(&out).unwrap().len(), 1, "re-importing the same file does not duplicate");
    let out = import_xfdf(&out, v2).unwrap();
    let l = list_annots(&out).unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!((l[0].contents.as_str(), l[0].author.as_str(), l[0].rgb), ("second", "B", 0x0000FF));
    assert!(close(l[0].rect, (0.2, 0.1, 0.5, 0.2), 0.01), "{:?}", l[0].rect);
    // Duplicates inside one file: the later one wins. Unnamed annots always add.
    let both = r##"<xfdf><annots>
<square page="0" rect="60,640,240,720" name="dup-1"><contents>old</contents></square>
<square page="0" rect="60,640,240,720" name="dup-1"><contents>new</contents></square>
<circle page="0" rect="60,80,240,160"/>
<circle page="0" rect="60,80,240,160"/>
</annots></xfdf>"##;
    let (out, n) = import_xfdf_counted(&out, both).unwrap();
    assert_eq!(n, 3);
    let l = list_annots(&out).unwrap();
    assert_eq!(l.len(), 3);
    assert_eq!(l.iter().filter(|a| a.id == "dup-1").count(), 1);
    assert!(l.iter().any(|a| a.contents == "new"));
}
