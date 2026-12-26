//! Sheets that are text: HTML tables and web archives with an Excel name, SYLK and DIF.
use documents_core::Sheet;
use documents_core::file::{Content, open_bytes};

fn open(name: &str, text: &str) -> Vec<Sheet> {
    let (c, o) = open_bytes(name, text.as_bytes().to_vec(), None).unwrap();
    assert_eq!((o.format.as_str(), o.as_copy), ("xls", true), "{name}");
    let Content::Sheet(w) = c else { panic!("{name} is no sheet") };
    w.book.sheets.clone()
}

fn rows(s: &Sheet) -> Vec<Vec<String>> {
    (0..s.rows()).map(|r| (0..s.cols()).map(|c| s.shown(r, c)).collect()).collect()
}

const PAGE: &str = r##"<html xmlns:x="urn:schemas-microsoft-com:office:excel"><head><meta charset="utf-8"><style><!-- /* a { b } */
td{mso-number-format:General;} .code{mso-number-format:"\@";} .sum{mso-number-format:"\#\,\#\#0\.00";font-weight:700;background:#FFFF00}
--></style></head><body><table><tr><td><h3>Report</h3>
<table border=1><caption>Sales</caption><tr><th colspan=2 bgcolor="#C0C0C0">Head &amp; more</th><th>C</th></tr>
<tr><td class=code>00123</td><td align=right>1,234.50</td><td class=sum x:num="7.256">7.26</td></tr>
<tr><td rowspan=2>Tall</td><td>12/31/2024</td><td x:num x:fmla="=C4*2">14.51</td></tr>
<tr><td>50%</td><td>line<br>two <a href="https://example.com/">more</a></td></tr>
<tr><td><b>all</b></td><td><b>some</b> text</td><td><table><tr><td>in</td><td>side</td></tr></table></td></tr>
<tr><td>=1+1</td><td data-sheets-value="{&quot;1&quot;:4,&quot;4&quot;:1}">WAHR</td><td sdval="5" sdnum="1033;0;0.0">5.0</td></tr></table>
</td></tr></table></body></html>"##;

#[test]
fn a_table_of_a_web_site() {
    for name in ["report.xls", "report.xlsx"] {
        let s = &open(name, PAGE)[0];
        let want = [["Report", "", ""], ["Sales", "", ""], ["Head & more", "", "C"], ["00123", "1,234.50", "7.26"], ["Tall", "12/31/2024", "14.512"], ["", "50%", "line\ntwo more"], ["all", "some text", "in side"], ["=1+1", "TRUE", "5.0"]];
        assert_eq!(rows(s), want, "{name}");
        assert_eq!([s.raw(3, 1), s.raw(3, 2), s.raw(4, 1), s.raw(4, 2), s.raw(5, 1), s.raw(7, 0)], ["1234.5", "7.256", "45657", "=C4*2", "0.5", "'=1+1"]);
        assert_eq!(s.merges, [[2, 0, 2, 1], [4, 0, 5, 0]]);
        let f = s.fmt_of(2, 0);
        assert_eq!((f.bold, f.align, f.fill, f.border[0].style), (true, 2, 0xFFC0_C0C0, 1));
        assert_eq!((s.fmt_of(3, 1).align, s.fmt_of(3, 2).bold, s.fmt_of(3, 2).fill), (3, true, 0xFFFF_FF00));
        assert_eq!((s.fmt_of(6, 0).bold, s.fmt_of(6, 1).bold), (true, false));
        assert_eq!(s.extras.get(&(5, 2)).and_then(|e| e.link.as_ref()).map(|l| l.address.as_str()), Some("https://example.com/"));
    }
    // A page with no table, and a page with another name, stay documents.
    assert_eq!(open_bytes("a.xls", b"<html><body>Hello</body></html>".to_vec(), None).unwrap().1.format, "html");
    assert_eq!(open_bytes("a.html", PAGE.as_bytes().to_vec(), None).unwrap().1.format, "html");
}

#[test]
fn a_web_archive_of_excel_has_all_its_sheets() {
    let head = "MIME-Version: 1.0\r\nX-Document-Type: Workbook\r\nContent-Type: multipart/related;\r\n\tboundary=\"--=_Next\"\r\n\r\nThis is a web archive.\r\n";
    let part = |place: &str, how: &str, body: &str| format!("\r\n----=_Next\r\nContent-Location: file:///C:/x/{place}\r\nContent-Transfer-Encoding: {how}\r\nContent-Type: text/html; charset=\"us-ascii\"\r\n\r\n{body}\r\n");
    let sheet = |name: &str, file: &str| format!("<x:ExcelWorksheet><x:Name>{name}</x:Name><x:WorksheetSource HRef=3D\"book_files/{file}\"/></x:ExcelWorksheet>");
    let main = format!("<html><head><!--[if gte mso 9]><xml><x:ExcelWorkbook><x:ExcelWorksheets>{}{}</x:ExcelWorksheets></x:ExcelWorkbook></xml><![endif]--></head><frameset></frameset></html>", sheet("One &amp; two", "sheet001.htm"), sheet("Last", "sheet002.htm"));
    let text = [head.to_string(), part("book.htm", "quoted-printable", &main), part("book_files/sheet001.htm", "quoted-printable", "<html><table><tr><td>A=\r\nlpha=3D</td><td x:num>5</td></tr></table></html>"), part("book_files/sheet002.htm", "base64", "PHRhYmxlPjx0cj48dGQ+\r\nWjwvdGQ+PC90cj48L3RhYmxlPg=="), "\r\n----=_Next--\r\n".into()].concat();
    let all = open("book.xls", &text);
    assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["One & two", "Last"]);
    assert_eq!((rows(&all[0]), rows(&all[1])), (vec![vec!["Alpha=".to_string(), "5".into()]], vec![vec!["Z".to_string()]]));
}

#[test]
fn sylk() {
    let t = "ID;PWXL;N;E\nP;PGeneral\nP;P0.00\nP;Pm/d/yy\nP;FArial;M200\nP;FArial;M200;SB\nF;P0;DG0G8;M300\nF;W1 2 20\nB;Y4;X3\nC;Y1;X1;K\"One;;two; three\"\nC;X2;K12.5\nF;P1;SM1T;Y1;X2\nC;Y2;X2;K25;ER[-1]C*2\nC;Y3;K50;S;R2;C2\nC;X3;K\"Caf\u{1b}NBe\u{1b} :x\"\nC;X1;KTRUE\nC;Y4;X1;K#N/A\nF;P2;FG0R;X2\nC;K45657\nE\n";
    for (name, text) in [("a.slk", t.to_string()), ("a.xls", t.to_string()), ("mac.slk", t.replace('\n', "\r"))] {
        let s = &open(name, &text)[0];
        assert_eq!(rows(s), [["One;two; three", "12.50", ""], ["", "25", ""], ["TRUE", "50", "Café\nx"], ["#N/A", "12/31/24", ""]], "{name}");
        assert_eq!((s.raw(1, 1), s.raw(2, 1)), ("=B1*2".into(), "=B2*2".into()));
        let f = s.fmt_of(0, 1);
        assert!(f.bold && f.border[2].style == 1 && f.border[3].style == 0);
        assert_eq!((s.col_width(0), s.col_width(1), s.col_width(2)), (Some(20.0), Some(20.0), None));
    }
}

#[test]
fn dif() {
    let t = "TABLE\n0,1\n\"EXCEL\"\nVECTORS\n0,2\n\"\"\nTUPLES\n0,2\n\"\"\nDATA\n0,0\n\"\"\n-1,0\nBOT\n1,0\n\"Say \"\"hi\"\"\"\n0,12.5\nV\n0,1\nTRUE\n-1,0\nBOT\n1,0\n\"007\"\n0,0\nNA\n0,45657\nV\n-1,0\nEOD\n";
    for (name, text) in [("a.dif", t.to_string()), ("a.dif", t.replace('\n', "\r\n"))] {
        assert_eq!(rows(&open(name, &text)[0]), [["Say \"hi\"", "12.5", "TRUE"], ["007", "#N/A", "45657"]]);
    }
}
