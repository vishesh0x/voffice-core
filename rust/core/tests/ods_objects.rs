//! What lies over the cells of an .ods sheet stays at a save.

use documents_core::plot::{Ink, Kind};
use documents_core::{ods, xlsx, SheetPic};
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:form=\"urn:oasis:names:tc:opendocument:xmlns:form:1.0\" xmlns:chart=\"urn:oasis:names:tc:opendocument:xmlns:chart:1.0\"";

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0, 2, 0, 0, 0, 2, 8, 2, 0, 0, 0];

fn book() -> Vec<u8> {
    book_with("<chart:chart chart:class=\"chart:bar\" chart:style-name=\"own-look\"><chart:plot-area><chart:series chart:values-cell-range-address=\"Data.A1:Data.A1\"/></chart:plot-area></chart:chart>")
}

fn book_with(chart: &str) -> Vec<u8> {
    let content = format!("<office:document-content {NS}><office:automatic-styles>\
<style:style style:name=\"gr1\" style:family=\"graphic\"><style:graphic-properties draw:fill=\"gradient\" draw:fill-gradient-name=\"Sun\"/></style:style>\
<style:style style:name=\"unused\" style:family=\"graphic\"/></office:automatic-styles><office:body><office:spreadsheet>\
<table:table table:name=\"Data\"><office:forms><form:form form:name=\"F\"><form:button form:id=\"c1\" form:label=\"Go\"/></form:form></office:forms>\
<table:shapes><draw:control draw:control=\"c1\" svg:x=\"6cm\" svg:y=\"1cm\" svg:width=\"3cm\" svg:height=\"1cm\"/></table:shapes>\
<table:table-row><table:table-cell office:value-type=\"float\" office:value=\"1\"><text:p>1</text:p></table:table-cell></table:table-row>\
<table:table-row><table:table-cell/><table:table-cell><draw:frame draw:name=\"Logo\" svg:x=\"0.2cm\" svg:y=\"0.1cm\" svg:width=\"2cm\" svg:height=\"2cm\"><draw:image xlink:href=\"Pictures/logo.png\"/></draw:frame>\
<draw:rect draw:style-name=\"gr1\" svg:x=\"5cm\" svg:y=\"0.5cm\" svg:width=\"2cm\" svg:height=\"1cm\"><text:p>Box</text:p></draw:rect></table:table-cell></table:table-row>\
<table:table-row><table:table-cell><draw:frame svg:x=\"1cm\" svg:y=\"1cm\" svg:width=\"8cm\" svg:height=\"5cm\"><draw:object xlink:href=\"./Object 1\"/></draw:frame></table:table-cell></table:table-row>\
</table:table></office:spreadsheet></office:body></office:document-content>");
    let styles = format!("<office:document-styles {NS}><office:styles><draw:gradient draw:name=\"Sun\" draw:style=\"radial\" draw:start-color=\"#ff0000\" draw:end-color=\"#ffff00\"/></office:styles></office:document-styles>");
    let chart = format!("<office:document-content {NS}><office:automatic-styles><style:style style:name=\"s1\" style:family=\"chart\"><style:graphic-properties svg:stroke-color=\"#ff0000\" svg:stroke-width=\"2pt\"/></style:style></office:automatic-styles><office:body><office:chart>{chart}</office:chart></office:body></office:document-content>");
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for (n, b) in [("mimetype", b"application/vnd.oasis.opendocument.spreadsheet".as_slice()), ("content.xml", content.as_bytes()), ("styles.xml", styles.as_bytes()), ("Object 1/content.xml", chart.as_bytes()), ("Object 1/Pictures/a.png", PNG), ("Pictures/logo.png", PNG)] {
        z.start_file(n, o).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn part(b: &[u8], name: &str) -> String {
    let mut s = Vec::new();
    zip::ZipArchive::new(Cursor::new(b)).unwrap().by_name(name).unwrap().read_to_end(&mut s).unwrap();
    String::from_utf8_lossy(&s).into_owned()
}

#[test]
fn objects_stay_as_they_were() {
    let wb = ods::read(&book()).unwrap();
    let s = &wb.sheets[0];
    assert_eq!((s.pictures.len(), s.charts.len(), s.objects.len()), (1, 1, 2));
    assert_eq!((s.pictures[0].row, s.pictures[0].col, s.pictures[0].cx), (1, 1, 720_000));
    assert!(s.objects.iter().any(|o| o.shapes.iter().any(|s| s.lines.iter().any(|l| l.text == "Box"))));
    let out = ods::write(&wb).unwrap();
    let c = part(&out, "content.xml");
    for want in ["form:label=\"Go\"", "draw:control=\"c1\"", "draw:name=\"Logo\" svg:x=\"0.2cm\"", "draw:style-name=\"gr1\"", "style:name=\"gr1\"", "Pictures/k1.png", "./Object k1"] {
        assert!(c.contains(want), "{want}");
    }
    assert!(!c.contains("unused"));
    assert!(part(&out, "styles.xml").contains("draw:name=\"Sun\""));
    assert!(part(&out, "Object k1/content.xml").contains("own-look"));
    let m = part(&out, "META-INF/manifest.xml");
    assert!(m.contains("Pictures/k1.png") && m.contains("Object k1/Pictures/a.png"));
    let again = ods::read(&out).unwrap();
    assert_eq!((again.sheets[0].pictures.len(), again.sheets[0].charts.len(), again.sheets[0].objects.len()), (1, 1, 2));
}

#[test]
fn objects_go_with_the_rows() {
    let mut wb = ods::read(&book()).unwrap();
    let (row, x) = (wb.sheets[0].pictures[0].row, wb.sheets[0].pictures[0].dx);
    (0..3).for_each(|_| wb.sheets[0].insert_row(0));
    wb.sheets[0].pictures[0].cx = 1_440_000;
    let again = ods::read(&ods::write(&wb).unwrap()).unwrap();
    let p = &again.sheets[0].pictures[0];
    assert_eq!((p.row, p.col, p.cx, p.dx), (row + 3, 1, 1_440_000, x));
}

#[test]
fn a_new_picture_and_a_changed_chart_are_written() {
    let mut wb = ods::read(&book()).unwrap();
    wb.sheets[0].pictures.push(SheetPic { row: 4, col: 2, dx: 0, dy: 0, cx: 914_400, cy: 457_200, data: PNG.to_vec(), ext: "png".into(), file: None });
    wb.sheets[0].charts[0].kind = 1;
    let out = ods::write(&wb).unwrap();
    assert!(part(&out, "Object 1/content.xml").contains("chart:line"));
    let again = ods::read(&out).unwrap();
    let p = &again.sheets[0].pictures[1];
    assert_eq!((p.row, p.col, p.cx, p.cy), (4, 2, 914_400, 457_200));
    assert_eq!(again.sheets[0].charts[0].kind, 1);
}

#[test]
fn charts_of_all_kinds_show_the_cells_and_stay() {
    // Its cells are on this sheet, but its kind has no ChartSpec.
    let chart = "<chart:chart svg:width=\"8cm\" svg:height=\"5cm\" chart:class=\"chart:scatter\"><chart:plot-area><chart:axis chart:dimension=\"x\" chart:name=\"primary-x\"/><chart:axis chart:dimension=\"y\" chart:name=\"primary-y\"/><chart:series chart:style-name=\"s1\" chart:values-cell-range-address=\"Data.A1:Data.A1\"><chart:domain table:cell-range-address=\"Data.A1:Data.A1\"/></chart:series></chart:plot-area></chart:chart>";
    let mut wb = ods::read(&book_with(chart)).unwrap();
    let check = |wb: &xlsx::Workbook, row: u32| {
        let s = &wb.sheets[0];
        assert_eq!((s.charts.len(), s.kept_charts.len()), (0, 1));
        assert_eq!(s.kept_charts[0].place.row, row);
        let p = s.kept_charts[0].plot(&wb.sheets, 0).unwrap();
        let x = &p.groups[0].series[0];
        assert_eq!((p.groups[0].kind, x.vals.numbers(), x.xs.numbers()), (Kind::Scatter, vec![1.0], vec![1.0]));
        assert!(matches!(&x.line, Ink::Own(l) if l.color == 0xFFFF_0000 && l.width == 2.0));
    };
    let row = wb.sheets[0].kept_charts[0].place.row;
    check(&wb, row);
    let same = ods::write(&wb).unwrap();
    assert!(part(&same, "Object k1/content.xml").contains("svg:width=\"8cm\""));
    check(&ods::read(&same).unwrap(), row);
    check(&xlsx::read(&xlsx::write(&wb).unwrap()).unwrap(), row);
    // The cells move: the document of the file is out of date.
    wb.sheets[0].insert_row(0);
    let moved = ods::write(&wb).unwrap();
    assert!(part(&moved, "Object 1/content.xml").contains("Data.A2"));
    check(&ods::read(&moved).unwrap(), row + 1);
}
