//! Binary Excel files (.xlsb) open with their values, formulas, looks and rules. The files here are made record by record.
use documents_core::file::{Content, open_bytes, prepare};
use documents_core::{parse_ref, xlsx};
use std::io::{Read, Write};

/// The bytes of one record or of a part of it.
#[derive(Default, Clone)]
struct B(Vec<u8>);

impl B {
    fn u8(mut self, v: u8) -> B {
        self.0.push(v);
        self
    }
    fn u16(mut self, v: u16) -> B {
        self.0.extend(v.to_le_bytes());
        self
    }
    fn n(mut self, v: &[u32]) -> B {
        v.iter().for_each(|v| self.0.extend(v.to_le_bytes()));
        self
    }
    fn f(mut self, v: &[f64]) -> B {
        v.iter().for_each(|v| self.0.extend(v.to_le_bytes()));
        self
    }
    fn letters(mut self, t: &str) -> B {
        t.encode_utf16().for_each(|c| self.0.extend(c.to_le_bytes()));
        self
    }
    fn s(self, t: &str) -> B {
        self.n(&[t.encode_utf16().count() as u32]).letters(t)
    }
    fn none(self) -> B {
        self.n(&[u32::MAX])
    }
    fn b(mut self, v: &[u8]) -> B {
        self.0.extend(v);
        self
    }
    /// A formula of these tokens, and its lists.
    fn formula(self, tokens: B, more: B) -> B {
        self.n(&[tokens.0.len() as u32]).b(&tokens.0).n(&[more.0.len() as u32]).b(&more.0)
    }
    fn rec(mut self, op: u16, r: B) -> B {
        if op < 128 {
            self.0.push(op as u8);
        } else {
            self.0.extend([(op & 0x7F) as u8 | 0x80, (op >> 7) as u8]);
        }
        let mut n = r.0.len();
        while n >= 128 {
            self.0.push((n & 0x7F) as u8 | 0x80);
            n >>= 7;
        }
        self.0.push(n as u8);
        self.0.extend(r.0);
        self
    }
    fn mark(self, op: u16) -> B {
        self.rec(op, B::default())
    }
}

fn b() -> B {
    B::default()
}

/// A cell of the row that is open; the column, then its value.
fn at(col: u32, look: u32) -> B {
    b().n(&[col, look])
}

fn row(n: u32) -> B {
    b().n(&[n, 0]).u16(300).b(&[0, 0, 0]).n(&[0])
}

/// A cell with a formula that gave a number.
fn sum(col: u32, v: f64, tokens: B) -> B {
    at(col, 0).f(&[v]).u16(0).formula(tokens, b())
}

/// A reference to one cell with no "$": 0x44, row, column.
fn cell(r: u32, c: u16) -> B {
    b().u8(0x44).n(&[r]).u16(c | 0xC000)
}

fn color(rgb: [u8; 3]) -> B {
    b().b(&[5, 0, 0, 0, rgb[0], rgb[1], rgb[2], 255])
}

fn font(weight: u16, name: &str) -> B {
    b().u16(240).u16(2).u16(weight).u16(0).b(&[1, 0, 0, 0]).b(&color([255, 0, 0]).0).u8(0).s(name)
}

fn styles() -> B {
    let plain_font = b().u16(220).u16(0).u16(400).u16(0).b(&[0; 4]).b(&[0; 8]).u8(0).s("Calibri");
    let fill = |kind: u32, c: B| b().n(&[kind]).b(&c.0).b(&[0; 8]).n(&[0]).f(&[0.0; 5]).n(&[0]);
    let line = |k: u8| b().u8(k).u8(0).b(&color([0, 0, 255]).0);
    let border = |k: [u8; 5]| k.iter().fold(b().u8(0), |out, k| out.b(&line(*k).0));
    let xf = |parent: u16, num: u16, font: u16, fill: u16, border: u16, how: u16, own: u16| b().u16(parent).u16(num).u16(font).u16(fill).u16(border).b(&[0, 0]).u16(how).u16(own);
    let over = b().u16(0).u16(0).u16(2).u16(2).u16(12).b(&color([255, 255, 0]).0).u16(25).u16(6).u16(700);
    b().mark(278)
        .rec(615, b().n(&[1])).rec(44, b().u16(170).s("0.0\" kg\"")).mark(616)
        .rec(611, b().n(&[2])).rec(43, plain_font).rec(43, font(700, "Arial")).mark(612)
        .rec(603, b().n(&[3])).rec(45, fill(0, b().b(&[0; 8]))).rec(45, fill(17, b().b(&[0; 8]))).rec(45, fill(1, color([0, 255, 0]))).mark(604)
        .rec(613, b().n(&[2])).rec(46, border([0; 5])).rec(46, border([1, 2, 0, 6, 0])).mark(614)
        .rec(626, b().n(&[1])).rec(47, xf(0xFFFF, 0, 0, 0, 0, 0x1010, 0)).mark(627)
        .rec(617, b().n(&[2])).rec(47, xf(0, 0, 0, 0, 0, 0x1010, 0)).rec(47, xf(0, 170, 1, 2, 1, 0x1010 & !0x38 | 0x42, 0x1F)).mark(618)
        .rec(505, b().n(&[1])).rec(507, over).mark(506)
        .mark(279)
}

fn book() -> B {
    let sheet = |id: u32, state: u32, name: &str| b().n(&[state, id]).s(&format!("rId{id}")).s(name);
    // The name Rate: Second!$B$1, and Total: the function name of a newer function.
    let name = |flags: u32, name: &str, f: B| b().n(&[flags]).u8(0).n(&[u32::MAX]).s(name).formula(f, b()).none();
    b().mark(131)
        .rec(153, b().n(&[0, 0]).s(""))
        .mark(135).rec(158, b().n(&[0, 0, 100, 100, 600, 0, 1]).u8(0x78)).mark(136)
        .mark(143).rec(156, sheet(1, 0, "First")).rec(156, sheet(2, 0, "Second one")).rec(156, sheet(3, 1, "Hidden")).mark(144)
        .mark(353).mark(357).rec(355, b().s("rId9")).rec(362, b().n(&[3, 0, 1, 1, 1, 0, 0, 0, 0, 2])).mark(354)
        .rec(39, name(0, "Rate", b().u8(0x3A).u16(0).n(&[0]).u16(1)))
        .rec(39, name(1, "_xlfn.CONCAT", b().u8(0x1C).u8(0x1D)))
        .rec(157, b().n(&[1, 1, 50]).f(&[0.01]).n(&[1]).u16(2 | 4 | 8))
        .mark(132)
}

fn first() -> B {
    let long = "a".repeat(200);
    let rule = |kind: u32, sub: u32, look: u32, order: u32, n: u32, how: u16, text: Option<&str>, f: Option<B>| {
        let r = b().n(&[kind, sub, look, order, n, 0, 0]).u16(how).n(&[f.as_ref().map_or(0, |f| f.0.len() as u32), 0, 0]);
        let r = match text {
            Some(t) => r.s(t),
            None => r.none(),
        };
        match f {
            Some(f) => r.formula(f, b()),
            None => r,
        }
    };
    let area = |a: [u32; 4]| b().n(&[1]).n(&a);
    let limit = |kind: u32, n: f64| b().n(&[kind]).f(&[n]).n(&[1, 1, 0]);
    let check = |flags: u32, a: [u32; 4], one: B, two: B| b().n(&[flags]).b(&area(a).0).s("Stop").s("Not good").none().none().formula(one, b()).formula(two, b());
    let list = b().n(&[2, 2]).u8(0).f(&[1.0]).u8(1).u16(1).letters("x").b(&[2, 1]).b(&[4, 0x2A, 0, 0, 0]);
    b().mark(129)
        .rec(147, b().b(&[0xC9, 0x04, 0x02]).b(&color([1, 2, 3]).0).b(&[255; 8]).s("Code"))
        .rec(148, b().n(&[0, 11, 0, 6]))
        .mark(133)
        .rec(137, b().u16(0x03D8 | 0x20).n(&[0, 0, 0, 64]).u16(90).u16(0).u16(0).u16(0).n(&[0]))
        .rec(151, b().f(&[1.0, 2.0]).n(&[2, 1, 0]).u8(1))
        .mark(138).mark(134)
        .rec(485, b().n(&[u32::MAX]).u16(8).u16(300).u16(0).b(&[0, 0]))
        .mark(390).rec(60, b().n(&[1, 2, 5120, 0]).u16(2)).rec(60, b().n(&[6, 6, 2304, 0]).u16(3)).mark(391)
        .mark(145)
        .rec(0, row(0))
        .rec(2, at(0, 1).n(&[(7 << 2) | 2]))
        .rec(13, b().n(&[0]).n(&[(1250 << 2) | 3]))
        .rec(17, b().n(&[0]).s("text"))
        .rec(18, b().n(&[0]).n(&[0]))
        .rec(4, at(5, 0).u8(1))
        .rec(3, at(6, 0).u8(7))
        .rec(0, row(1))
        // (A1+B1)*2, then 1-(2-3), a name, another sheet, a new function, a list, another workbook, a part of a table.
        .rec(9, sum(0, 39.0, cell(0, 0).b(&cell(0, 1).0).u8(3).b(&[0x15, 0x1E, 2, 0, 5])))
        .rec(9, sum(1, 2.0, b().b(&[0x1E, 1, 0, 0x1E, 2, 0, 0x1E, 3, 0, 4, 0x15, 4])))
        .rec(9, sum(2, 5.0, b().u8(0x43).n(&[1])))
        .rec(9, sum(3, 15.0, b().u8(0x3B).u16(0).n(&[0, 1]).u16(1).u16(1).b(&[0x22, 1, 4, 0])))
        .rec(8, at(4, 0).s("text1").u16(0).formula(b().u8(0x23).n(&[2]).b(&cell(0, 2).0).b(&[0x1E, 1, 0]).b(&[0x42, 3, 255, 0]), b()))
        .rec(9, at(5, 0).f(&[1.0]).u16(0).formula(b().u8(0x60).b(&[0; 14]).b(&[0x22, 1, 0, 0]), list))
        .rec(9, sum(6, 4.0, b().u8(0x3A).u16(1).n(&[1]).u16(0)))
        .rec(0, row(2))
        .rec(9, sum(0, 30.0, b().u8(0x18).u8(0x19).u16(0).u16(1).n(&[7]).u16(1).u16(1).b(&[0x22, 1, 4, 0])))
        // A shared formula: the cell before it plus one.
        .rec(9, at(1, 0).f(&[31.0]).u16(0).formula(b().u8(1).n(&[2]), b().n(&[1])))
        .rec(427, b().n(&[2, 2, 1, 2]).formula(b().u8(0x4C).n(&[0]).u16(0x3FFF | 0xC000).b(&[0x1E, 1, 0, 3]), b()))
        .rec(9, at(2, 0).f(&[32.0]).u16(0).formula(b().u8(1).n(&[2]), b().n(&[1])))
        .rec(9, at(3, 0).f(&[0.0]).u16(0).formula(b().u8(1).n(&[2]), b().n(&[3])))
        .rec(426, b().n(&[2, 3, 3, 3]).u8(0).formula(b().u8(0x25).n(&[0, 1]).u16(0xC000).u16(0xC000).b(&[0x1E, 2, 0, 5]), b()))
        .rec(0, row(3))
        .rec(5, at(3, 0).f(&[78.0]))
        .rec(62, at(4, 0).u8(1).s("bold and not").n(&[2]).u16(0).u16(1).u16(4).u16(0))
        .rec(6, at(5, 0).s(&long))
        .mark(146)
        .rec(535, b().u16(0xCBEB).n(&[1, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1]))
        .rec(161, b().n(&[0, 5, 0, 2])).rec(163, b().n(&[1]).u16(0)).rec(172, b().n(&[1])).rec(174, b().b(&[4, 4]).f(&[2.0])).rec(174, b().b(&[6, 5]).b(&[0; 8]).s("a*")).mark(173).mark(164).mark(162)
        .rec(177, b().n(&[1])).rec(176, b().n(&[8, 9, 0, 1])).mark(178)
        .rec(461, b().n(&[2, 0]).b(&area([0, 3, 0, 0]).0))
        .rec(463, rule(1, 0, 0, 1, 5, 2, None, Some(b().b(&[0x1E, 5, 0])))).mark(464)
        .rec(463, rule(2, 8, 0, 2, 2, 0, Some("te"), Some(cell(0, 0).b(&[0x1E, 1, 0, 0x0B])))).mark(464)
        .mark(462)
        .rec(461, b().n(&[2, 0]).b(&area([0, 3, 1, 1]).0))
        .rec(463, rule(3, 2, u32::MAX, 3, 0, 0, None, None)).mark(469).rec(471, limit(2, 0.0)).rec(471, limit(4, 40.0)).rec(564, color([255, 0, 0])).rec(564, color([0, 0, 255])).mark(470).mark(464)
        .rec(463, rule(6, 4, u32::MAX, 4, 0, 0, None, None)).rec(465, b().n(&[13]).u16(4)).rec(471, limit(4, 0.0)).rec(471, limit(4, 33.0)).rec(471, limit(1, 5.0)).mark(466).mark(464)
        .mark(462)
        .rec(573, b().u16(0).n(&[0, 0, 0, 3]))
        .rec(64, check(3 | 0x180 | 1 << 19 | 1 << 24, [5, 5, 0, 0], b().u8(0x17).u16(6).letters("no,yes"), b()))
        .rec(64, check(1 | 1 << 4 | 1 << 19 | 3 << 24, [6, 6, 0, 0], b().b(&[0x1E, 1, 0]), cell(0, 0)))
        .mark(574)
        .rec(494, b().n(&[0, 0, 2, 2]).s("rId5").s("").s("Tip").s(""))
        .rec(494, b().n(&[1, 1, 2, 2]).s("").s("'Second one'!A1").s("").s(""))
        .rec(477, b().u16(1 | 8)).rec(476, b().f(&[0.5, 0.6, 0.7, 0.8, 0.3, 0.3]))
        .rec(478, b().n(&[9, 85, 600, 600, 1, 3, 1, 0]).u16(2 | 0x80).s(""))
        .rec(479, b().u16(2 | 12).s("&CTop").none().none().none().s("&LOne").none()).mark(480)
        .rec(392, b().n(&[1, 1])).rec(396, b().n(&[4, 0, 16383, 1, 0])).mark(393)
        .rec(660, b().n(&[1])).rec(661, b().s("rId4")).mark(662)
        .mark(130)
}

fn second() -> B {
    let mut s = b().mark(129).mark(145);
    for (r, name, n) in [(0, "Item", 5), (1, "x", 10), (2, "y", 20)] {
        s = s.rec(0, row(r)).rec(6, at(0, 0).s(name));
        s = if r == 0 { s.rec(6, at(1, 0).s("It's #1")) } else { s.rec(2, at(1, 0).n(&[(n << 2) | 2])) };
    }
    s.mark(146).mark(130)
}

fn table() -> B {
    let col = |id: u32, name: &str| b().n(&[id, 0, u32::MAX, u32::MAX, u32::MAX, 0]).none().s(name).none().none().none().none();
    b().rec(343, b().n(&[0, 2, 0, 1, 0, 7, 1, 0, 0]).b(&[255; 24]).n(&[0]).s("Sales").s("Sales").none().none().none().none())
        .rec(161, b().n(&[0, 2, 0, 1])).mark(162)
        .rec(345, b().n(&[2])).rec(347, col(1, "Item")).mark(348).rec(347, col(2, "It's #1")).mark(348).mark(346)
        .rec(513, b().u16(4).s("TableStyleMedium2"))
        .mark(344)
}

fn other() -> B {
    b().rec(360, b().u16(0).s("rId1").none()).rec(359, b().n(&[1]).s("Prices"))
        .rec(363, b().n(&[0]).u8(0)).rec(366, b().n(&[1])).rec(368, b().n(&[0]).f(&[4.0])).mark(364)
        .mark(588)
}

fn file() -> Vec<u8> {
    let ms = "application/vnd.ms-excel";
    let types = [("xl/workbook", "sheet.binary.macroEnabled.main"), ("xl/worksheets/sheet1", "worksheet"), ("xl/worksheets/sheet2", "worksheet"), ("xl/worksheets/sheet3", "worksheet"), ("xl/styles", "styles"), ("xl/sharedStrings", "sharedStrings"), ("xl/tables/table1", "table"), ("xl/externalLinks/externalLink1", "externalLink"), ("xl/comments1", "comments"), ("xl/calcChain", "calcChain")];
    let types: String = types.iter().map(|(p, k)| format!("<Override PartName=\"/{p}.bin\" ContentType=\"{ms}.{k}\"/>")).collect();
    let types = format!("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"bin\" ContentType=\"{ms}.sheet.binary.macroEnabled.main\"/><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>{types}</Types>");
    let rels = |list: &[(&str, &str, &str)]| {
        let one = |(id, kind, to): &(&str, &str, &str)| format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{to}\"{}/>", if to.contains(':') { " TargetMode=\"External\"" } else { "" });
        format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>", list.iter().map(one).collect::<String>()).into_bytes()
    };
    let strings = b().rec(159, b().n(&[1, 1])).rec(19, b().u8(0).s("Shared & more")).mark(160);
    let notes = b().mark(628).mark(630).rec(632, b().s("Ann")).mark(631).mark(633).rec(635, b().n(&[0, 0, 0, 1, 1]).b(&[0; 16])).rec(637, b().u8(0).s("A note")).mark(636).mark(634).mark(629);
    let parts: Vec<(&str, Vec<u8>)> = vec![
        ("[Content_Types].xml", types.into_bytes()),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "xl/workbook.bin")])),
        ("xl/workbook.bin", book().0),
        ("xl/_rels/workbook.bin.rels", rels(&[("rId1", "worksheet", "worksheets/sheet1.bin"), ("rId2", "worksheet", "worksheets/sheet2.bin"), ("rId3", "worksheet", "worksheets/sheet3.bin"), ("rId4", "styles", "styles.bin"), ("rId5", "sharedStrings", "sharedStrings.bin"), ("rId9", "externalLink", "externalLinks/externalLink1.bin"), ("rId10", "calcChain", "calcChain.bin")])),
        ("xl/worksheets/sheet1.bin", first().0),
        ("xl/worksheets/_rels/sheet1.bin.rels", rels(&[("rId5", "hyperlink", "https://example.com/"), ("rId6", "comments", "../comments1.bin")])),
        ("xl/worksheets/sheet2.bin", second().rec_table().0),
        ("xl/worksheets/_rels/sheet2.bin.rels", rels(&[("rId1", "table", "../tables/table1.bin")])),
        ("xl/worksheets/sheet3.bin", b().mark(129).mark(145).mark(146).mark(130).0),
        ("xl/tables/table1.bin", table().0),
        ("xl/externalLinks/externalLink1.bin", other().0),
        ("xl/externalLinks/_rels/externalLink1.bin.rels", rels(&[("rId1", "externalLinkPath", "file:///C:/list.xlsx")])),
        ("xl/styles.bin", styles().0),
        ("xl/sharedStrings.bin", strings.0),
        ("xl/comments1.bin", notes.0),
        ("xl/calcChain.bin", vec![1, 2, 3]),
    ];
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, t) in parts {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(&t).unwrap();
    }
    z.finish().unwrap().into_inner()
}

impl B {
    fn rec_table(mut self) -> B {
        self.0.truncate(self.0.len() - 3);
        self.rec(660, b().n(&[1])).rec(661, b().s("rId1")).mark(662).mark(130)
    }
}

fn part(file: &[u8], name: &str) -> String {
    let mut s = String::new();
    zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap().by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

fn see(wb: &xlsx::Workbook, cells: &str) -> Vec<String> {
    let s = &wb.sheets[0];
    cells.split(' ').map(|a| { let (r, c) = parse_ref(a).unwrap(); s.shown_in(r, c, &wb.sheets) }).collect()
}

fn raw(wb: &xlsx::Workbook, cells: &str) -> Vec<String> {
    cells.split(' ').map(|a| { let (r, c) = parse_ref(a).unwrap(); wb.sheets[0].raw(r, c).to_string() }).collect()
}

#[test]
fn values_and_formulas() {
    let f = file();
    let wb = xlsx::read(&f).unwrap();
    assert_eq!(wb.sheets.iter().map(|s| (s.name.as_str(), s.hidden)).collect::<Vec<_>>(), [("First", false), ("Second one", false), ("Hidden", true)]);
    assert_eq!(see(&wb, "A1 B1 C1 D1 F1 G1"), ["7.0 kg", "12.5", "text", "Shared & more", "TRUE", "#DIV/0!"]);
    assert_eq!(raw(&wb, "A2 B2 C2 D2 E2 F2 G2"), ["=(A1+B1)*2", "=1-(2-3)", "=Rate", "=SUM('Second one'!$B$1:$B$2)", "=CONCAT(C1,1)", "=COUNT({1,\"x\";TRUE,#N/A})", "=[1]Prices!$A$2"]);
    assert_eq!(see(&wb, "A2 B2 C2 D2 E2 F2 G2"), ["39", "2", "It's #1", "10", "text1", "1", "4"]);
    assert_eq!(raw(&wb, "A3 B3 C3"), ["=SUM(Sales[It''s '#1])", "=A3+1", "=B3+1"]);
    assert_eq!(see(&wb, "A3 B3 C3 D3 D4 E4"), ["30", "31", "32", "14", "78", "bold and not"]);
    assert_eq!(see(&wb, "F4")[0].len(), 200);
}

#[test]
fn looks_rules_and_page() {
    let (mut content, origin) = open_bytes("book.xlsb", file(), None).unwrap();
    assert!(origin.as_copy, "a save makes an .xlsx file");
    // The package that the reader got: all of the file is in it.
    let sheet = part(&origin.original, "xl/worksheets/sheet1.xml");
    for t in [
        "<pane xSplit=\"1\" ySplit=\"2\" topLeftCell=\"B3\" activePane=\"bottomRight\" state=\"frozen\"/>",
        "<col min=\"7\" max=\"7\" width=\"9\" hidden=\"1\" customWidth=\"1\"/>",
        "password=\"CBEB\" sheet=\"1\" objects=\"0\" scenarios=\"1\" formatCells=\"0\"",
        "<customFilter operator=\"greaterThan\" val=\"2\"/><customFilter operator=\"notEqual\" val=\"a*\"/>",
        "<cfRule type=\"cellIs\" dxfId=\"0\" priority=\"1\" stopIfTrue=\"1\" operator=\"greaterThan\"><formula>5</formula></cfRule>",
        "<cfRule type=\"beginsWith\" dxfId=\"0\" priority=\"2\" operator=\"beginsWith\" text=\"te\"><formula>A1=1</formula></cfRule>",
        "<colorScale><cfvo type=\"min\"/><cfvo type=\"percent\" val=\"40\"/><color rgb=\"FFFF0000\"/><color rgb=\"FF0000FF\"/></colorScale>",
        "<iconSet iconSet=\"5Arrows\" showValue=\"1\" reverse=\"1\">",
        "<dataValidation type=\"list\" errorStyle=\"stop\" allowBlank=\"1\" showErrorMessage=\"1\" errorTitle=\"Stop\" error=\"Not good\" sqref=\"A6\"><formula1>&quot;no,yes&quot;</formula1>",
        "<dataValidation type=\"whole\" errorStyle=\"warning\" operator=\"between\"",
        "<hyperlink ref=\"C2\" location=\"'Second one'!A1\"/></hyperlinks>",
        "orientation=\"landscape\" firstPageNumber=\"3\"",
        "<headerFooter differentFirst=\"1\"><oddHeader>&amp;CTop</oddHeader><firstHeader>&amp;LOne</firstHeader>",
        "<brk id=\"4\" min=\"0\" max=\"16383\" man=\"1\"/>",
    ] {
        assert!(sheet.contains(t), "{t}\n{sheet}");
    }
    let Content::Sheet(w) = &content else { panic!() };
    let s = &w.book.sheets[0];
    let f = s.fmt_of(0, 0);
    assert!(f.bold && f.italic && f.underline && f.wrap);
    assert_eq!((f.align, f.fill, f.color, f.size), (2, 0xFF00_FF00, 0xFFFF_0000, 24));
    assert_eq!(f.border.map(|b| b.style), [0, 4, 1, 2]);
    assert_eq!((s.freeze_rows, s.freeze_cols, s.protected, s.right_to_left, s.tab_color), (2, 1, true, true, 0xFF01_0203));
    assert_eq!((s.merges.as_slice(), s.cond.len(), s.validations.len()), ([[8, 0, 9, 1]].as_slice(), 4, 2));
    assert_eq!(s.comments.get(&(0, 1)).map(String::as_str), Some("A note"));
    let saved = prepare(&mut content, &origin, "book.xlsx").unwrap();
    assert_eq!(saved.losses, []);
    let back = xlsx::read(&saved.bytes).unwrap();
    assert_eq!(see(&back, "A1 A2 A3 G2 E4"), ["7.0 kg", "39", "30", "4", "bold and not"]);
    assert!(part(&saved.bytes, "xl/tables/table1.xml").contains("name=\"It's #1\""));
}

#[test]
fn a_damaged_file_does_no_harm() {
    let sheet = first().0;
    for n in (0..sheet.len()).step_by(7) {
        let mut bad = sheet.clone();
        bad[n] ^= 0x5A;
        bad.truncate(sheet.len() - n / 2);
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let types = "<Types><Override PartName=\"/xl/workbook.bin\" ContentType=\"application/vnd.ms-excel.sheet.binary.macroEnabled.main\"/><Override PartName=\"/xl/worksheets/sheet1.bin\" ContentType=\"application/vnd.ms-excel.worksheet\"/></Types>";
        let rels = "<Relationships><Relationship Id=\"rId1\" Type=\"a/worksheet\" Target=\"worksheets/sheet1.bin\"/></Relationships>";
        for (name, b) in [("[Content_Types].xml", types.as_bytes()), ("xl/_rels/workbook.bin.rels", rels.as_bytes()), ("xl/workbook.bin", &book().0), ("xl/worksheets/sheet1.bin", &bad)] {
            z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b).unwrap();
        }
        assert_eq!(xlsx::read(&z.finish().unwrap().into_inner()).unwrap().sheets.len(), 1);
    }
}
