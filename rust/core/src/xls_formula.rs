//! The formulas of Excel 97 to 2003 files and of binary Excel files (.xlsb): their tokens as the text that a person types.

use crate::escher::{i32_at, u16_at};
use crate::refs::{col_name, sheet_ref_name};

/// The functions by their number: a name, and how many arguments a call without a count has (9: calls always have a count).
const FUNCTIONS: &[(u16, &str, u8)] = &[
    (0, "COUNT", 9), (1, "IF", 9), (2, "ISNA", 1), (3, "ISERROR", 1), (4, "SUM", 9), (5, "AVERAGE", 9), (6, "MIN", 9), (7, "MAX", 9), (8, "ROW", 9), (9, "COLUMN", 9), (10, "NA", 0),
    (11, "NPV", 9), (12, "STDEV", 9), (13, "DOLLAR", 9), (14, "FIXED", 9), (15, "SIN", 1), (16, "COS", 1), (17, "TAN", 1), (18, "ATAN", 1), (19, "PI", 0), (20, "SQRT", 1), (21, "EXP", 1),
    (22, "LN", 1), (23, "LOG10", 1), (24, "ABS", 1), (25, "INT", 1), (26, "SIGN", 1), (27, "ROUND", 2), (28, "LOOKUP", 9), (29, "INDEX", 9), (30, "REPT", 2), (31, "MID", 3), (32, "LEN", 1),
    (33, "VALUE", 1), (34, "TRUE", 0), (35, "FALSE", 0), (36, "AND", 9), (37, "OR", 9), (38, "NOT", 1), (39, "MOD", 2), (40, "DCOUNT", 3), (41, "DSUM", 3), (42, "DAVERAGE", 3), (43, "DMIN", 3),
    (44, "DMAX", 3), (45, "DSTDEV", 3), (46, "VAR", 9), (47, "DVAR", 3), (48, "TEXT", 2), (49, "LINEST", 9), (50, "TREND", 9), (51, "LOGEST", 9), (52, "GROWTH", 9), (56, "PV", 9), (57, "FV", 9),
    (58, "NPER", 9), (59, "PMT", 9), (60, "RATE", 9), (61, "MIRR", 3), (62, "IRR", 9), (63, "RAND", 0), (64, "MATCH", 9), (65, "DATE", 3), (66, "TIME", 3), (67, "DAY", 1), (68, "MONTH", 1),
    (69, "YEAR", 1), (70, "WEEKDAY", 9), (71, "HOUR", 1), (72, "MINUTE", 1), (73, "SECOND", 1), (74, "NOW", 0), (75, "AREAS", 1), (76, "ROWS", 1), (77, "COLUMNS", 1), (78, "OFFSET", 9),
    (82, "SEARCH", 9), (83, "TRANSPOSE", 1), (86, "TYPE", 1), (97, "ATAN2", 2), (98, "ASIN", 1), (99, "ACOS", 1), (100, "CHOOSE", 9), (101, "HLOOKUP", 9), (102, "VLOOKUP", 9), (105, "ISREF", 1),
    (109, "LOG", 9), (111, "CHAR", 1), (112, "LOWER", 1), (113, "UPPER", 1), (114, "PROPER", 1), (115, "LEFT", 9), (116, "RIGHT", 9), (117, "EXACT", 2), (118, "TRIM", 1), (119, "REPLACE", 4),
    (120, "SUBSTITUTE", 9), (121, "CODE", 1), (124, "FIND", 9), (125, "CELL", 9), (126, "ISERR", 1), (127, "ISTEXT", 1), (128, "ISNUMBER", 1), (129, "ISBLANK", 1), (130, "T", 1), (131, "N", 1),
    (140, "DATEVALUE", 1), (141, "TIMEVALUE", 1), (142, "SLN", 3), (143, "SYD", 4), (144, "DDB", 9), (148, "INDIRECT", 9), (162, "CLEAN", 1), (163, "MDETERM", 1), (164, "MINVERSE", 1), (165, "MMULT", 2),
    (167, "IPMT", 9), (168, "PPMT", 9), (169, "COUNTA", 9), (183, "PRODUCT", 9), (184, "FACT", 1), (189, "DPRODUCT", 3), (190, "ISNONTEXT", 1), (193, "STDEVP", 9), (194, "VARP", 9), (195, "DSTDEVP", 3),
    (196, "DVARP", 3), (197, "TRUNC", 9), (198, "ISLOGICAL", 1), (199, "DCOUNTA", 3), (204, "USDOLLAR", 9), (205, "FINDB", 9), (206, "SEARCHB", 9), (207, "REPLACEB", 4), (208, "LEFTB", 9), (209, "RIGHTB", 9),
    (210, "MIDB", 3), (211, "LENB", 1), (212, "ROUNDUP", 2), (213, "ROUNDDOWN", 2), (214, "ASC", 1), (215, "DBCS", 1), (216, "RANK", 9), (219, "ADDRESS", 9), (220, "DAYS360", 9), (221, "TODAY", 0),
    (222, "VDB", 9), (227, "MEDIAN", 9), (228, "SUMPRODUCT", 9), (229, "SINH", 1), (230, "COSH", 1), (231, "TANH", 1), (232, "ASINH", 1), (233, "ACOSH", 1), (234, "ATANH", 1), (235, "DGET", 3),
    (244, "INFO", 1), (247, "DB", 9), (252, "FREQUENCY", 2), (261, "ERROR.TYPE", 1), (269, "AVEDEV", 9), (270, "BETADIST", 9), (271, "GAMMALN", 1), (272, "BETAINV", 9), (273, "BINOMDIST", 4),
    (274, "CHIDIST", 2), (275, "CHIINV", 2), (276, "COMBIN", 2), (277, "CONFIDENCE", 3), (278, "CRITBINOM", 3), (279, "EVEN", 1), (280, "EXPONDIST", 3), (281, "FDIST", 3), (282, "FINV", 3),
    (283, "FISHER", 1), (284, "FISHERINV", 1), (285, "FLOOR", 2), (286, "GAMMADIST", 4), (287, "GAMMAINV", 3), (288, "CEILING", 2), (289, "HYPGEOMDIST", 4), (290, "LOGNORMDIST", 3), (291, "LOGINV", 3),
    (292, "NEGBINOMDIST", 3), (293, "NORMDIST", 4), (294, "NORMSDIST", 1), (295, "NORMINV", 3), (296, "NORMSINV", 1), (297, "STANDARDIZE", 3), (298, "ODD", 1), (299, "PERMUT", 2), (300, "POISSON", 3),
    (301, "TDIST", 3), (302, "WEIBULL", 4), (303, "SUMXMY2", 2), (304, "SUMX2MY2", 2), (305, "SUMX2PY2", 2), (306, "CHITEST", 2), (307, "CORREL", 2), (308, "COVAR", 2), (309, "FORECAST", 3),
    (310, "FTEST", 2), (311, "INTERCEPT", 2), (312, "PEARSON", 2), (313, "RSQ", 2), (314, "STEYX", 2), (315, "SLOPE", 2), (316, "TTEST", 4), (317, "PROB", 9), (318, "DEVSQ", 9), (319, "GEOMEAN", 9),
    (320, "HARMEAN", 9), (321, "SUMSQ", 9), (322, "KURT", 9), (323, "SKEW", 9), (324, "ZTEST", 9), (325, "LARGE", 2), (326, "SMALL", 2), (327, "QUARTILE", 2), (328, "PERCENTILE", 2),
    (329, "PERCENTRANK", 9), (330, "MODE", 9), (331, "TRIMMEAN", 2), (332, "TINV", 2), (336, "CONCATENATE", 9), (337, "POWER", 2), (342, "RADIANS", 1), (343, "DEGREES", 1), (344, "SUBTOTAL", 9),
    (345, "SUMIF", 9), (346, "COUNTIF", 2), (347, "COUNTBLANK", 1), (350, "ISPMT", 4), (351, "DATEDIF", 3), (352, "DATESTRING", 1), (353, "NUMBERSTRING", 2), (354, "ROMAN", 9), (358, "GETPIVOTDATA", 9),
    (359, "HYPERLINK", 9), (360, "PHONETIC", 1), (361, "AVERAGEA", 9), (362, "MAXA", 9), (363, "MINA", 9), (364, "STDEVPA", 9), (365, "VARPA", 9), (366, "STDEVA", 9), (367, "VARA", 9), (368, "BAHTTEXT", 1),
    (380, "CUBEVALUE", 9), (381, "CUBEMEMBER", 9), (382, "CUBEMEMBERPROPERTY", 3), (383, "CUBERANKEDMEMBER", 9), (384, "HEX2BIN", 9), (385, "HEX2DEC", 1), (386, "HEX2OCT", 9),
    (387, "DEC2BIN", 9), (388, "DEC2HEX", 9), (389, "DEC2OCT", 9), (390, "OCT2BIN", 9), (391, "OCT2HEX", 9), (392, "OCT2DEC", 1), (393, "BIN2DEC", 1), (394, "BIN2OCT", 9), (395, "BIN2HEX", 9),
    (396, "IMSUB", 2), (397, "IMDIV", 2), (398, "IMPOWER", 2), (399, "IMABS", 1), (400, "IMSQRT", 1), (401, "IMLN", 1), (402, "IMLOG2", 1), (403, "IMLOG10", 1), (404, "IMSIN", 1),
    (405, "IMCOS", 1), (406, "IMEXP", 1), (407, "IMARGUMENT", 1), (408, "IMCONJUGATE", 1), (409, "IMAGINARY", 1), (410, "IMREAL", 1), (411, "COMPLEX", 9), (412, "IMSUM", 9),
    (413, "IMPRODUCT", 9), (414, "SERIESSUM", 4), (415, "FACTDOUBLE", 1), (416, "SQRTPI", 1), (417, "QUOTIENT", 2), (418, "DELTA", 9), (419, "GESTEP", 9), (420, "ISEVEN", 1), (421, "ISODD", 1),
    (422, "MROUND", 2), (423, "ERF", 9), (424, "ERFC", 1), (425, "BESSELJ", 2), (426, "BESSELK", 2), (427, "BESSELY", 2), (428, "BESSELI", 2), (429, "XIRR", 9), (430, "XNPV", 3),
    (431, "PRICEMAT", 9), (432, "YIELDMAT", 9), (433, "INTRATE", 9), (434, "RECEIVED", 9), (435, "DISC", 9), (436, "PRICEDISC", 9), (437, "YIELDDISC", 9), (438, "TBILLEQ", 3),
    (439, "TBILLPRICE", 3), (440, "TBILLYIELD", 3), (441, "PRICE", 9), (442, "YIELD", 9), (443, "DOLLARDE", 2), (444, "DOLLARFR", 2), (445, "NOMINAL", 2), (446, "EFFECT", 2),
    (447, "CUMPRINC", 6), (448, "CUMIPMT", 6), (449, "EDATE", 2), (450, "EOMONTH", 2), (451, "YEARFRAC", 9), (452, "COUPDAYBS", 9), (453, "COUPDAYS", 9), (454, "COUPDAYSNC", 9),
    (455, "COUPNCD", 9), (456, "COUPNUM", 9), (457, "COUPPCD", 9), (458, "DURATION", 9), (459, "MDURATION", 9), (460, "ODDLPRICE", 9), (461, "ODDLYIELD", 9), (462, "ODDFPRICE", 9),
    (463, "ODDFYIELD", 9), (464, "RANDBETWEEN", 2), (465, "WEEKNUM", 9), (466, "AMORDEGRC", 9), (467, "AMORLINC", 9), (468, "CONVERT", 3), (469, "ACCRINT", 9), (470, "ACCRINTM", 9),
    (471, "WORKDAY", 9), (472, "NETWORKDAYS", 9), (473, "GCD", 9), (474, "MULTINOMIAL", 9), (475, "LCM", 9), (476, "FVSCHEDULE", 2), (477, "CUBEKPIMEMBER", 9), (478, "CUBESET", 9),
    (479, "CUBESETCOUNT", 1), (480, "IFERROR", 2), (481, "COUNTIFS", 9), (482, "SUMIFS", 9), (483, "AVERAGEIF", 9), (484, "AVERAGEIFS", 9),
];

fn function(id: u16) -> Option<(&'static str, u8)> {
    FUNCTIONS.binary_search_by_key(&id, |f| f.0).ok().map(|k| (FUNCTIONS[k].1, FUNCTIONS[k].2))
}

/// Another workbook, this one, or the functions of an add-in.
#[derive(Default)]
struct Supply {
    own: bool,
    add_in: bool,
    /// Names of functions and other names.
    names: Vec<String>,
    /// Another workbook of a .xlsb file: its number and its sheets.
    book: Option<(usize, Vec<String>)>,
}

/// A name of the workbook as the file has it.
struct Name {
    text: String,
    /// The sheet that it is for, from 1; 0: the whole workbook.
    sheet: usize,
    built_in: bool,
    /// It belongs to a macro.
    code: bool,
    formula: Vec<u8>,
    len: usize,
}

/// What the formulas of a workbook can name: sheets, names and add-in functions.
#[derive(Default)]
pub(crate) struct Links {
    supplies: Vec<Supply>,
    /// Workbook, first sheet, last sheet.
    sheets: Vec<(usize, u16, u16)>,
    /// The form of .xlsb files: long rows, columns and numbers.
    wide: bool,
    /// The tables of a .xlsb file: number, name, names of the columns.
    tables: Vec<(u32, String, Vec<String>)>,
    names: Vec<Name>,
    /// The names of the sheets in the order of the file.
    pub tabs: Vec<String>,
}

/// A text of `n` letters with the byte before it that says how wide they are.
pub(crate) fn text(b: &[u8], at: usize, n: usize) -> Option<(String, usize)> {
    let wide = b.get(at)? & 1 != 0;
    let end = at + 1 + if wide { n * 2 } else { n };
    let raw = b.get(at + 1..end)?;
    let t = if wide { String::from_utf16_lossy(&raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()) } else { raw.iter().map(|c| char::from(*c)).collect() };
    Some((t, end))
}

impl Links {
    /// The links of a .xlsb file: its sheets, its tables, and later `add_*`.
    pub fn wide(tabs: Vec<String>, tables: Vec<(u32, String, Vec<String>)>) -> Links {
        Links { wide: true, tabs, tables, ..Links::default() }
    }

    /// This workbook, another one (its number, sheets and names) or something else.
    pub fn add_supply(&mut self, own: bool, add_in: bool, book: Option<(usize, Vec<String>)>, names: Vec<String>) {
        self.supplies.push(Supply { own, add_in, names, book });
    }

    pub fn add_sheets(&mut self, supply: usize, first: u16, last: u16) {
        self.sheets.push((supply, first, last));
    }

    /// The name of a formula can stand in it; the numbers of the names count from the first one.
    pub fn add_name(&mut self, text: String, built_in: bool) {
        self.names.push(Name { text, sheet: 0, built_in, code: false, formula: Vec::new(), len: 0 });
    }

    /// A reference to a part of a table: Sales[Amount], Sales[[#Totals],[Amount]], Sales[@Amount].
    fn table(&self, how: u16, id: u32, first: u16, last: u16) -> Option<String> {
        let (_, name, cols) = self.tables.iter().find(|t| t.0 == id)?;
        let col = |i: u16| {
            let mut t = String::new();
            for c in cols.get(usize::from(i))?.chars() {
                if matches!(c, '[' | ']' | '#' | '\'') {
                    t.push('\'');
                }
                t.push(c);
            }
            Some(t)
        };
        let part = match how & 3 {
            1 => format!("[{}]", col(first)?),
            2 => format!("[{}]:[{}]", col(first)?, col(last)?),
            _ => String::new(),
        };
        let rows: &[&str] = match how >> 2 & 0x1F {
            1 => &["[#All]"],
            2 => &["[#Headers]"],
            6 => &["[#Headers]", "[#Data]"],
            8 => &["[#Totals]"],
            12 => &["[#Data]", "[#Totals]"],
            16 => &["[#This Row]"],
            _ => &[],
        };
        Some(match (rows.len(), how & 3) {
            (0, 0) => format!("{name}[]"),
            (0, 1) => format!("{name}{part}"),
            (1, 0) => format!("{name}{}", rows[0]),
            (0, _) => format!("{name}[{part}]"),
            (_, 0) => format!("{name}[{}]", rows.join(",")),
            _ => format!("{name}[{},{part}]", rows.join(",")),
        })
    }

    /// Takes a record of the part of the whole workbook.
    pub fn record(&mut self, op: i32, b: &[u8]) {
        match op {
            0x1AE => self.supplies.push(Supply { own: b.len() == 4 && b[2..] == [1, 4], add_in: b.len() == 4 && b[2..] == [1, 0x3A], ..Supply::default() }),
            0x23 => {
                let Some(s) = self.supplies.last_mut() else { return };
                let n = usize::from(b.get(6).copied().unwrap_or(0));
                s.names.push(text(b, 7, n).map(|t| t.0).unwrap_or_default());
            }
            0x17 => {
                let n = usize::from(u16_at(b, 0).unwrap_or(0));
                self.sheets.extend((0..n).map_while(|k| Some((usize::from(u16_at(b, 2 + k * 6)?), u16_at(b, 4 + k * 6)?, u16_at(b, 6 + k * 6)?))));
            }
            0x18 => {
                let read = || {
                    let flags = u16_at(b, 0)?;
                    let (t, end) = text(b, 14, usize::from(*b.get(3)?))?;
                    Some(Name { text: t, sheet: usize::from(u16_at(b, 8)?), built_in: flags & 0x20 != 0, code: flags & 0x0E != 0, formula: b.get(end..)?.to_vec(), len: usize::from(u16_at(b, 4)?) })
                };
                // A name that cannot be read keeps its number.
                self.names.push(read().unwrap_or(Name { text: String::new(), sheet: 0, built_in: true, code: true, formula: Vec::new(), len: 0 }));
            }
            _ => {}
        }
    }

    /// The names of the workbook, and those of single sheets with their number from 0.
    pub fn names(&self) -> (Vec<(String, String)>, Vec<(usize, String, String)>) {
        let (mut all, mut own) = (Vec::new(), Vec::new());
        for n in self.names.iter().filter(|n| !n.built_in && !n.code && !n.text.is_empty() && !n.text.starts_with("_xl")) {
            let Some(f) = self.formula(&n.formula, n.len, (0, 0)) else { continue };
            match n.sheet {
                0 if !all.iter().any(|(t, _): &(String, String)| t.eq_ignore_ascii_case(&n.text)) => all.push((n.text.clone(), f)),
                0 => {}
                s => own.push((s - 1, n.text.clone(), f)),
            }
        }
        (all, own)
    }

    /// The cells that the filter of a sheet (by BOUNDSHEET, from 0) covers: rows, then columns.
    pub fn filter_area(&self, sheet: usize) -> Option<[u32; 4]> {
        let n = self.names.iter().find(|n| n.built_in && n.sheet == sheet + 1 && n.text == "\u{d}")?;
        if n.formula.first()? & 0x1F | 0x20 != 0x3B {
            return None;
        }
        let v = |k: usize| u16_at(&n.formula, k).map(u32::from);
        Some([v(3)?, v(5)?, v(7)? & 0xFF, v(9)? & 0xFF]).filter(|a| a[0] <= a[1] && a[2] <= a[3])
    }

    /// The sheet part of a reference: "Sheet2!", "'My sheet'!" or "Jan:Dec!". None: another workbook.
    fn tab(&self, link: usize) -> Option<String> {
        let (supply, a, b) = *self.sheets.get(link)?;
        let from = self.supplies.get(supply)?;
        if let Some((n, tabs)) = &from.book {
            let a = tabs.get(usize::from(a))?;
            let t = format!("[{n}]{a}");
            return Some(if sheet_ref_name(a).starts_with('\'') { format!("'{}'!", t.replace('\'', "''")) } else { t + "!" });
        }
        if !from.own {
            return None;
        }
        let name = |i: u16| self.tabs.get(usize::from(i));
        let (Some(a), Some(b)) = (name(a), name(b)) else { return Some("#REF!".into()) };
        if a == b {
            return Some(format!("{}!", sheet_ref_name(a)));
        }
        let both = format!("{a}:{b}");
        Some(if sheet_ref_name(a).starts_with('\'') || sheet_ref_name(b).starts_with('\'') { format!("'{}'!", both.replace('\'', "''")) } else { format!("{both}!") })
    }

    /// The text of a formula of `len` bytes; its lists of values come after these. `at`: the cell that it is in, for the places
    /// that are counted from there. None: something in it cannot be said here, such as a cell of another workbook.
    pub fn formula(&self, b: &[u8], len: usize, at: (u32, u32)) -> Option<String> {
        let all = b.get(..len)?;
        // In .xlsb the size of the lists stands before them.
        let mut rest = if self.wide { len + 4 } else { len };
        let wide = self.wide;
        // Each part with how strong its operator holds it together.
        let mut st: Vec<(String, u8)> = Vec::new();
        let mut p = 0;
        while p < all.len() {
            let t = all[p];
            p += 1;
            let v = |o: usize| u16_at(all, p + o);
            let long = |o: usize| i32_at(all, p + o).map(|n| n as u32);
            let kind = if t >= 0x40 { t & 0x1F | 0x20 } else { t };
            match kind {
                0x03..=0x11 => {
                    const OPS: [(&str, u8); 15] = [("+", 4), ("-", 4), ("*", 5), ("/", 5), ("^", 6), ("&", 3), ("<", 2), ("<=", 2), ("=", 2), (">=", 2), (">", 2), ("<>", 2), (" ", 9), (",", 8), (":", 10)];
                    let (op, strong) = OPS[usize::from(kind - 3)];
                    let (r, l) = (st.pop()?, st.pop()?);
                    let left = if l.1 < strong { format!("({})", l.0) } else { l.0 };
                    let right = if r.1 <= strong && strong < 8 { format!("({})", r.0) } else { r.0 };
                    st.push((format!("{left}{op}{right}"), if strong >= 8 { 8 } else { strong }));
                }
                0x12 | 0x13 => {
                    let e = st.pop()?;
                    let inner = if e.1 < 7 { format!("({})", e.0) } else { e.0 };
                    st.push((format!("{}{inner}", if kind == 0x12 { '+' } else { '-' }), 7));
                }
                0x14 => {
                    let e = st.pop()?;
                    st.push((if e.1 < 8 { format!("({})%", e.0) } else { format!("{}%", e.0) }, 9));
                }
                0x15 => {
                    let e = st.pop()?;
                    st.push((format!("({})", e.0), 11));
                }
                0x16 => st.push((String::new(), 11)),
                0x17 => {
                    let (s, end) = if wide { long_text(all, p)? } else { text(all, p + 1, usize::from(*all.get(p)?))? };
                    st.push((format!("\"{}\"", s.replace('"', "\"\"")), 11));
                    p = end;
                }
                0x18 if wide && all.get(p) == Some(&0x19) => {
                    let (how, id) = (v(3)?, long(5)?);
                    st.push((self.table(how, id & 0xFFFF, v(9)?, v(11)?)?, 11));
                    p += 13;
                }
                0x19 => {
                    let how = *all.get(p)?;
                    if how & 0x10 != 0 {
                        let e = st.pop()?;
                        st.push((format!("SUM({})", e.0), 11));
                    }
                    // CHOOSE has a list of jumps.
                    p += 3 + if how & 0x04 != 0 { (usize::from(v(1)?) + 1) * 2 } else { 0 };
                }
                0x1C => {
                    st.push((crate::legacy::xls_error(i32::from(*all.get(p)?))?.to_string(), 11));
                    p += 1;
                }
                0x1D => {
                    st.push((if *all.get(p)? != 0 { "TRUE" } else { "FALSE" }.to_string(), 11));
                    p += 1;
                }
                0x1E => {
                    st.push((v(0)?.to_string(), 11));
                    p += 2;
                }
                0x1F => {
                    st.push((number(all, p)?, 11));
                    p += 8;
                }
                0x20 => {
                    let (s, end) = list(b, rest, wide)?;
                    st.push((s, 11));
                    rest = end;
                    p += if wide { 14 } else { 7 };
                }
                0x21 | 0x22 => {
                    let (id, n) = if kind == 0x21 {
                        let id = v(0)?;
                        p += 2;
                        (id, usize::from(function(id).filter(|f| f.1 != 9)?.1))
                    } else {
                        let n = usize::from(*all.get(p)? & 0x7F);
                        let id = v(1)? & 0x7FFF;
                        p += 3;
                        (id, n)
                    };
                    let from = st.len().checked_sub(n)?;
                    let mut args = st.split_off(from).into_iter().map(|a| if a.1 == 8 && a.0.contains(',') { format!("({})", a.0) } else { a.0 });
                    // Number 255 has the name of its function as the first argument.
                    let name = if id == 255 { args.next()? } else { function(id)?.0.to_string() };
                    st.push((format!("{name}({})", args.collect::<Vec<_>>().join(",")), 11));
                }
                0x23 => {
                    let k = if wide { long(0)? as usize } else { usize::from(v(0)?) };
                    let n = self.names.get(k.checked_sub(1)?)?;
                    if n.built_in || n.text.is_empty() {
                        return None;
                    }
                    st.push((n.text.trim_start_matches("_xlfn.").to_string(), 11));
                    p += 4;
                }
                0x24 | 0x2C => {
                    let (row, col) = if wide { (long(0)?, v(4)?) } else { (v(0)?.into(), v(2)?) };
                    st.push((cell(row, col, kind == 0x2C, at, wide), 11));
                    p += if wide { 6 } else { 4 };
                }
                0x25 | 0x2D => {
                    let (rows, cols) = if wide { ([long(0)?, long(4)?], [v(8)?, v(10)?]) } else { ([v(0)?.into(), v(2)?.into()], [v(4)?, v(6)?]) };
                    st.push((area(rows, cols, kind == 0x2D, at, wide), 11));
                    p += if wide { 12 } else { 8 };
                }
                // Marks around parts that stand in the formula too.
                0x26..=0x28 => {
                    if kind == 0x26 {
                        // The areas of it come after the tokens.
                        rest += if wide { 4 + (i32_at(b, rest)?.max(0) as usize).checked_mul(16)? } else { 2 + usize::from(u16_at(b, rest)?) * 8 };
                    }
                    p += 6;
                }
                0x29 | 0x2E | 0x2F => p += 2,
                0x2A | 0x2B => {
                    st.push(("#REF!".into(), 11));
                    p += match (kind, wide) {
                        (0x2A, false) => 4,
                        (0x2A, true) => 6,
                        (_, false) => 8,
                        _ => 12,
                    };
                }
                0x39 => {
                    let (supply, ..) = *self.sheets.get(usize::from(v(0)?))?;
                    let k = if wide { long(2)? as usize } else { usize::from(v(2)?) }.checked_sub(1)?;
                    let s = self.supplies.get(supply)?;
                    if let Some((n, _)) = &s.book {
                        st.push((format!("[{n}]!{}", s.names.get(k)?), 11));
                        p += 6;
                        continue;
                    }
                    let name = if s.own { self.names.get(k).filter(|n| !n.built_in).map(|n| n.text.as_str()) } else { s.names.get(k).map(String::as_str).filter(|_| s.add_in) };
                    st.push((name?.trim_start_matches("_xlfn.").to_string(), 11));
                    p += 6;
                }
                0x3A => {
                    st.push((on(self.tab(usize::from(v(0)?))?, if wide { cell(long(2)?, v(6)?, false, at, true) } else { cell(v(2)?.into(), v(4)?, false, at, false) }), 11));
                    p += if wide { 8 } else { 6 };
                }
                0x3B => {
                    let (rows, cols) = if wide { ([long(2)?, long(6)?], [v(10)?, v(12)?]) } else { ([v(2)?.into(), v(4)?.into()], [v(6)?, v(8)?]) };
                    st.push((on(self.tab(usize::from(v(0)?))?, area(rows, cols, false, at, wide)), 11));
                    p += if wide { 14 } else { 10 };
                }
                0x3C | 0x3D => {
                    st.push((on(self.tab(usize::from(v(0)?))?, "#REF!".into()), 11));
                    p += match (kind, wide) {
                        (0x3C, false) => 6,
                        (0x3C, true) => 8,
                        (_, false) => 10,
                        _ => 14,
                    };
                }
                _ => return None,
            }
        }
        let e = st.pop()?;
        (st.is_empty() && p == all.len()).then_some(e.0)
    }
}

/// The text of a .xlsb formula: the number of letters, then the letters.
fn long_text(b: &[u8], at: usize) -> Option<(String, usize)> {
    let end = at + 2 + usize::from(u16_at(b, at)?) * 2;
    Some((String::from_utf16_lossy(&b.get(at + 2..end)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()), end))
}

/// A place on a sheet; #REF! when the sheet or the place is gone.
fn on(tab: String, place: String) -> String {
    if tab == "#REF!" || place == "#REF!" { "#REF!".into() } else { tab + &place }
}

fn number(b: &[u8], at: usize) -> Option<String> {
    let v = f64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?);
    v.is_finite().then(|| crate::numfmt::fmt_full(v))
}

/// A list of values, {1,2;3,4}, that comes after the tokens.
fn list(b: &[u8], mut p: usize, wide: bool) -> Option<(String, usize)> {
    let (cols, rows) = if wide {
        let n = |at: usize| usize::try_from(i32_at(b, at)?).ok();
        (n(p + 4)?, n(p)?)
    } else {
        (usize::from(*b.get(p)?) + 1, usize::from(u16_at(b, p + 1)?) + 1)
    };
    p += if wide { 8 } else { 3 };
    if cols.checked_mul(rows)? > 200_000 {
        return None;
    }
    let mut s = String::from("{");
    for r in 0..rows {
        if r > 0 {
            s.push(';');
        }
        for c in 0..cols {
            if c > 0 {
                s.push(',');
            }
            // The number of each kind and the space of its value.
            let (kind, size) = match (*b.get(p)?, wide) {
                (0, true) => (1, 8),
                (1, true) => (2, 0),
                (2, true) => (4, 1),
                (4, true) => (16, 4),
                (_, true) => return None,
                (k, false) => (k, 8),
            };
            p += 1;
            match kind {
                1 => s += &number(b, p)?,
                2 => {
                    let (t, end) = if wide { long_text(b, p)? } else { text(b, p + 2, usize::from(u16_at(b, p)?))? };
                    s += &format!("\"{}\"", t.replace('"', "\"\""));
                    p = end;
                    continue;
                }
                4 => s += if *b.get(p)? != 0 { "TRUE" } else { "FALSE" },
                16 => s += crate::legacy::xls_error(i32::from(*b.get(p)?))?,
                _ => s += "\"\"",
            }
            p += size;
        }
    }
    b.get(..p)?;
    Some((s + "}", p))
}

/// Row and column of a reference. In a shared formula the ones without "$" are counted from the cell.
fn place(row: u32, col: u16, shared: bool, at: (u32, u32), wide: bool) -> (u32, bool, u32, bool) {
    let (free_row, free_col) = (col & 0x8000 != 0, col & 0x4000 != 0);
    let (rows, cols) = if wide { (0xF_FFFF, 0x3FFF) } else { (0xFFFF, 0xFF) };
    let (mut r, mut c) = (row & rows, u32::from(col) & cols);
    if shared && free_row {
        r = (r + at.0) & rows;
    }
    if shared && free_col {
        c = (c + at.1) & cols;
    }
    (r, free_row, c, free_col)
}

fn dollar(free: bool) -> &'static str {
    if free { "" } else { "$" }
}

fn cell(row: u32, col: u16, shared: bool, at: (u32, u32), wide: bool) -> String {
    let (r, fr, c, fc) = place(row, col, shared, at, wide);
    format!("{}{}{}{}", dollar(fc), col_name(c), dollar(fr), r + 1)
}

/// First and last row, first and last column.
fn area(rows: [u32; 2], cols: [u16; 2], shared: bool, at: (u32, u32), wide: bool) -> String {
    let (last_row, last_col) = if wide { (0xF_FFFF, 0x3FFF) } else { (0xFFFF, 0xFF) };
    let (a, b) = (place(rows[0], cols[0], shared, at, wide), place(rows[1], cols[1], shared, at, wide));
    // A shared formula can name a row before its cell as the last one, and that reads as the last row only by mistake.
    if (a.0, b.0) == (0, last_row) {
        return format!("{}{}:{}{}", dollar(a.3), col_name(a.2), dollar(b.3), col_name(b.2));
    }
    if (a.2, b.2) == (0, last_col) {
        return format!("{}{}:{}{}", dollar(a.1), a.0 + 1, dollar(b.1), b.0 + 1);
    }
    format!("{}:{}", cell(rows[0], cols[0], shared, at, wide), cell(rows[1], cols[1], shared, at, wide))
}
