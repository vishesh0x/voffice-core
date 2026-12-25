//! Formula text between the forms that files use and the one that the model keeps. The model has formulas as a person types
//! them in Excel: =SUM(A1:B2,Sales!C3). OpenDocument files write of:=SUM([.A1:.B2];[$Sales.C3]) and have other names for
//! many functions; .xlsx files mark each function that is newer than Excel 2007 with "_xlfn.".

/// A piece of a formula.
#[derive(Debug, Clone, Copy, PartialEq)]
enum T<'a> {
    /// "text", with its quotes.
    Text(&'a str),
    /// 'sheet name', with its quotes.
    Quote(&'a str),
    /// [...], with everything between the brackets.
    Bracket(&'a str),
    /// A function, a name, a cell or a number.
    Word(&'a str),
    /// #N/A and the other errors.
    Error(&'a str),
    Space(&'a str),
    Sign(char),
}

const ERRORS: [&str; 10] = ["#REF!", "#DIV/0!", "#VALUE!", "#NAME?", "#N/A", "#NUM!", "#NULL!", "#SPILL!", "#CALC!", "#GETTING_DATA"];

/// The length of a quoted run at the start of `s` (its first character is the quote; two quotes are one inside).
fn quoted_len(s: &str) -> usize {
    let b = s.as_bytes();
    let q = b[0];
    let mut i = 1;
    while i < b.len() {
        if b[i] == q {
            if b.get(i + 1) != Some(&q) {
                return i + 1;
            }
            i += 1;
        }
        i += 1;
    }
    s.len()
}

/// The text between the quotes of a quoted run.
fn unquote(s: &str) -> String {
    let s = s.strip_prefix('\'').unwrap_or(s);
    s.strip_suffix('\'').unwrap_or(s).replace("''", "'")
}

/// The length of a bracket at the start of `s`, with the brackets and the quoted sheet names inside it.
fn bracket_len(s: &str) -> usize {
    let b = s.as_bytes();
    let (mut depth, mut i) = (0usize, 0);
    while i < b.len() {
        match b[i] {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            // A quote opens a sheet name after "[", "$", "." and ":"; in the column of a table it only protects one sign.
            b'\'' if i > 0 && matches!(b[i - 1], b'[' | b'$' | b':' | b'#') => i += quoted_len(&s[i..]) - 1,
            b'\'' => i += 1,
            _ => {}
        }
        i += 1;
    }
    s.len()
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '$' | '\\' | '?')
}

fn pieces(f: &str) -> Vec<T<'_>> {
    let mut out = Vec::new();
    let mut rest = f;
    while let Some(c) = rest.chars().next() {
        let (n, t): (usize, fn(&str) -> T<'_>) = match c {
            '"' => (quoted_len(rest), |s| T::Text(s)),
            '\'' => (quoted_len(rest), |s| T::Quote(s)),
            '[' => (bracket_len(rest), |s| T::Bracket(s)),
            '#' if ERRORS.iter().any(|e| rest.get(..e.len()).is_some_and(|r| r.eq_ignore_ascii_case(e))) => {
                (ERRORS.iter().find(|e| rest.get(..e.len()).is_some_and(|r| r.eq_ignore_ascii_case(e))).map_or(1, |e| e.len()), |s| T::Error(s))
            }
            c if word_char(c) => (rest.find(|c| !word_char(c)).unwrap_or(rest.len()), |s| T::Word(s)),
            c if c.is_whitespace() => (rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len()), |s| T::Space(s)),
            c => (c.len_utf8(), |s| T::Sign(s.chars().next().unwrap_or(' '))),
        };
        // A cut at a place that is no character border cannot happen: every end above is one of an ASCII sign or a found one.
        let (a, b) = rest.split_at(n);
        out.push(t(a));
        rest = b;
    }
    out
}

impl T<'_> {
    fn put(&self, out: &mut String) {
        match self {
            T::Text(s) | T::Quote(s) | T::Bracket(s) | T::Word(s) | T::Error(s) | T::Space(s) => out.push_str(s),
            T::Sign(c) => out.push(*c),
        }
    }
}

// ------------------------------------------------------------------ function names

/// OpenDocument names (ODF 1.2, part 2, and LibreOffice's) that Excel has under another name.
const OTHER_NAMES: &[(&str, &str)] = &[
    ("LEGACY.NORMSDIST", "NORMSDIST"),
    ("LEGACY.NORMSINV", "NORMSINV"),
    ("LEGACY.TDIST", "TDIST"),
    ("LEGACY.FDIST", "FDIST"),
    ("LEGACY.FINV", "FINV"),
    ("LEGACY.CHIDIST", "CHIDIST"),
    ("LEGACY.CHIINV", "CHIINV"),
    ("LEGACY.CHITEST", "CHITEST"),
    ("FDIST", "F.DIST"),
    ("FINV", "F.INV"),
    ("CHISQDIST", "CHISQ.DIST"),
    ("CHISQINV", "CHISQ.INV"),
    ("FORMULA", "FORMULATEXT"),
    ("SKEWP", "SKEW.P"),
    ("CEILING", "CEILING.MATH"),
    ("FLOOR", "FLOOR.MATH"),
    ("BINOM.DIST.RANGE", "BINOM.DIST.RANGE"),
    ("B", "BINOM.DIST.RANGE"),
    ("MULTIPLE.OPERATIONS", "TABLE"),
];

/// Names that OpenDocument has only with "COM.MICROSOFT." before them. CEILING and FLOOR are here because the ones without
/// the prefix round negative numbers in another way.
const MICROSOFT: &str = " AGGREGATE ANCHORARRAY ARRAYTOTEXT BAHTTEXT BETA.DIST BETA.INV BINOM.DIST BINOM.INV BYCOL BYROW CEILING CEILING.MATH CEILING.PRECISE \
CHISQ.DIST CHISQ.DIST.RT CHISQ.INV CHISQ.INV.RT CHISQ.TEST CHOOSECOLS CHOOSEROWS CONCAT CONFIDENCE.NORM CONFIDENCE.T COVARIANCE.P COVARIANCE.S DROP \
ENCODEURL ERF.PRECISE ERFC.PRECISE EXPAND EXPON.DIST F.DIST.RT F.INV.RT F.TEST FILTER FILTERXML FLOOR FLOOR.MATH FLOOR.PRECISE FORECAST.ETS \
FORECAST.ETS.CONFINT FORECAST.ETS.SEASONALITY FORECAST.ETS.STAT FORECAST.LINEAR GAMMA.DIST GAMMA.INV GAMMALN.PRECISE GROUPBY HSTACK HYPGEOM.DIST IFS \
ISO.CEILING ISOMITTED LAMBDA LET LOGNORM.DIST LOGNORM.INV MAKEARRAY MAP MAXIFS MINIFS MODE.MULT MODE.SNGL NEGBINOM.DIST NETWORKDAYS.INTL NORM.DIST \
NORM.INV NORM.S.DIST NORM.S.INV PERCENTILE.EXC PERCENTILE.INC PERCENTOF PERCENTRANK.EXC PERCENTRANK.INC PIVOTBY POISSON.DIST QUARTILE.EXC QUARTILE.INC \
RANDARRAY RANK.AVG RANK.EQ REDUCE REGEXEXTRACT REGEXREPLACE REGEXTEST SCAN SEQUENCE SINGLE SORT SORTBY STDEV.P STDEV.S SWITCH T.DIST T.DIST.2T T.DIST.RT T.INV \
T.INV.2T T.TEST TAKE TEXTAFTER TEXTBEFORE TEXTJOIN TEXTSPLIT TOCOL TOROW TRIMRANGE UNIQUE VALUETOTEXT VAR.P VAR.S VSTACK WEBSERVICE WEIBULL.DIST \
WORKDAY.INTL WRAPCOLS WRAPROWS XLOOKUP XMATCH Z.TEST ";

/// The functions of OpenOffice and LibreOffice that no standard has.
const OPENOFFICE: &str = " CURRENT DAYSINMONTH DAYSINYEAR EASTERSUNDAY ERRORTYPE GOALSEEK ISLEAPYEAR MONTHS MULTIRANGE ROT13 STYLE WEEKS WEEKSINYEAR YEARS ";
const LIBREOFFICE: &str = " COLOR FORECAST.ETS.MULT FORECAST.ETS.PI.MULT FORECAST.ETS.STAT.MULT FOURIER RAND.NV RANDBETWEEN.NV RAWSUBTRACT REGEX ROUNDSIG WEEKNUM_OOO ";

/// Functions newer than Excel 2007: an .xlsx file has "_xlfn." before their names, or Excel shows #NAME?.
const NEW_IN_EXCEL: &str = " ACOT ACOTH AGGREGATE ANCHORARRAY ARABIC ARRAYTOTEXT BASE BETA.DIST BETA.INV BINOM.DIST BINOM.DIST.RANGE BINOM.INV BITAND BITLSHIFT \
BITOR BITRSHIFT BITXOR BYCOL BYROW CEILING.MATH CEILING.PRECISE CHISQ.DIST CHISQ.DIST.RT CHISQ.INV CHISQ.INV.RT CHISQ.TEST CHOOSECOLS CHOOSEROWS COMBINA \
CONCAT CONFIDENCE.NORM CONFIDENCE.T COT COTH COVARIANCE.P COVARIANCE.S CSC CSCH DAYS DECIMAL DETECTLANGUAGE DROP ENCODEURL ERF.PRECISE ERFC.PRECISE EXPAND \
EXPON.DIST F.DIST F.DIST.RT F.INV F.INV.RT F.TEST FILTER FILTERXML FLOOR.MATH FLOOR.PRECISE FORECAST.ETS FORECAST.ETS.CONFINT FORECAST.ETS.SEASONALITY \
FORECAST.ETS.STAT FORECAST.LINEAR FORMULATEXT GAMMA GAMMA.DIST GAMMA.INV GAMMALN.PRECISE GAUSS GROUPBY HSTACK HYPGEOM.DIST IFNA IFS IMCOSH IMCOT IMCSC IMCSCH \
IMSEC IMSECH IMSINH IMTAN ISFORMULA ISOMITTED ISOWEEKNUM LAMBDA LET LOGNORM.DIST LOGNORM.INV MAKEARRAY MAP MAXIFS MINIFS MODE.MULT MODE.SNGL MUNIT \
NEGBINOM.DIST NORM.DIST NORM.INV NORM.S.DIST NORM.S.INV NUMBERVALUE PDURATION PERCENTILE.EXC PERCENTILE.INC PERCENTOF PERCENTRANK.EXC PERCENTRANK.INC \
PERMUTATIONA PHI PIVOTBY POISSON.DIST QUARTILE.EXC QUARTILE.INC RANDARRAY RANK.AVG RANK.EQ REDUCE REGEXEXTRACT REGEXREPLACE REGEXTEST RRI SCAN SEC SECH \
SEQUENCE SHEET SHEETS SINGLE SKEW.P SORT SORTBY STDEV.P STDEV.S SWITCH T.DIST T.DIST.2T T.DIST.RT T.INV T.INV.2T T.TEST TAKE TEXTAFTER TEXTBEFORE TEXTJOIN \
TEXTSPLIT TOCOL TOROW TRANSLATE TRIMRANGE UNICHAR UNICODE UNIQUE VALUETOTEXT VAR.P VAR.S VSTACK WEBSERVICE WEIBULL.DIST WRAPCOLS WRAPROWS XLOOKUP XMATCH XOR \
Z.TEST ";

fn in_list(list: &str, name: &str) -> bool {
    !name.is_empty() && list.match_indices(name).any(|(i, _)| list.as_bytes()[i - 1] == b' ' && list.as_bytes()[i + name.len()] == b' ')
}

/// The name in Excel of a function from an OpenDocument formula. `old`: from an OpenOffice 1 to 2 file ("oooc:"), which
/// has Excel's own meaning for most names.
fn excel_name(name: &str, old: bool) -> String {
    let up = name.to_uppercase();
    if let Some(n) = up.strip_prefix("COM.MICROSOFT.") {
        return n.to_string();
    }
    if let Some(n) = up.strip_prefix("ORG.OPENOFFICE.").filter(|n| in_list(OPENOFFICE, n)) {
        return n.to_string();
    }
    if let Some(n) = up.strip_prefix("ORG.LIBREOFFICE.").filter(|n| in_list(LIBREOFFICE, n)) {
        return n.to_string();
    }
    // The functions of the two add-ins that OpenOffice came with, by their names inside the program.
    if let Some(n) = up.strip_prefix("COM.SUN.STAR.SHEET.ADDIN.").and_then(|n| n.split_once(".GET")).map(|n| n.1) {
        return match n {
            "DIFFWEEKS" => "WEEKS".into(),
            "DIFFMONTHS" => "MONTHS".into(),
            "DIFFYEARS" => "YEARS".into(),
            n => n.to_string(),
        };
    }
    if old {
        return match up.as_str() {
            "CEILING" | "FLOOR" | "FORMULA" | "SKEWP" | "B" | "MULTIPLE.OPERATIONS" | "CHISQDIST" | "CHISQINV" => {
                OTHER_NAMES.iter().find(|n| n.0 == up).map_or(up.clone(), |n| n.1.to_string())
            }
            "ZGZ" => "RRI".into(),
            "EFFECTIVE" => "EFFECT".into(),
            "DURATION" => "PDURATION".into(),
            "TTT" => "TTEST".into(),
            _ => match up.strip_suffix("_ADD") {
                Some("DURATION") => "DURATION".into(),
                Some(n) => n.to_string(),
                None => up,
            },
        };
    }
    OTHER_NAMES.iter().find(|n| n.0 == up).map_or(up, |n| n.1.to_string())
}

/// The name in OpenDocument of one of our functions.
fn odf_name(name: &str) -> String {
    let up = name.to_uppercase();
    let up = up.strip_prefix("_XLFN.").unwrap_or(&up);
    let up = up.strip_prefix("_XLWS.").unwrap_or(up);
    if in_list(MICROSOFT, up) {
        return format!("COM.MICROSOFT.{up}");
    }
    if in_list(OPENOFFICE, up) {
        return format!("ORG.OPENOFFICE.{up}");
    }
    if in_list(LIBREOFFICE, up) {
        return format!("ORG.LIBREOFFICE.{up}");
    }
    OTHER_NAMES.iter().find(|n| n.1 == up).map_or(up.to_string(), |n| n.0.to_string())
}

// ------------------------------------------------------------------ OpenDocument to Excel

/// A sheet name as a formula has it before "!": quoted when it is not a plain word. `last` is the other end of a run of sheets.
fn sheet_prefix(name: &str, last: Option<&str>) -> String {
    let plain = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '_') && !n.starts_with(|c: char| c.is_ascii_digit()) && crate::refs::parse_ref(n).is_none();
    let both = match last {
        Some(l) => format!("{name}:{l}"),
        None => name.to_string(),
    };
    if plain(name) && last.is_none_or(plain) {
        format!("{both}!")
    } else {
        format!("'{}'!", both.replace('\'', "''"))
    }
}

/// One end of a reference in brackets: the file, the sheet and the cell.
fn odf_end(s: &str) -> Option<(Option<String>, Option<String>, &str)> {
    let mut rest = s;
    let mut file = None;
    if rest.starts_with('\'') {
        let n = quoted_len(rest);
        if rest[n..].starts_with('#') {
            file = Some(unquote(&rest[..n]));
            rest = &rest[n + 1..];
        }
    }
    let body = rest.strip_prefix('$').unwrap_or(rest);
    if body.starts_with('\'') {
        let n = quoted_len(body);
        let cell = body[n..].strip_prefix('.')?;
        return Some((file, Some(unquote(&body[..n])), cell));
    }
    let (sheet, cell) = body.split_once('.')?;
    Some((file, (!sheet.is_empty()).then(|| sheet.to_string()), cell))
}

/// A cell, a column or a row: "$A$1", "A", "$7".
fn is_cell(s: &str) -> bool {
    let rest = s.strip_prefix('$').unwrap_or(s);
    let letters = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
    let rest = rest[letters..].strip_prefix('$').unwrap_or(&rest[letters..]);
    letters <= 3 && rest.bytes().all(|b| b.is_ascii_digit()) && rest.len() <= 7 && letters + rest.len() > 0
}

/// "[$Sales.A1:.B2]" without the brackets as Excel writes it; None when it is no reference.
fn odf_reference(inner: &str) -> Option<String> {
    // The ":" between the two ends stands outside quotes.
    let mut cut = None;
    let mut i = 0;
    while i < inner.len() {
        match inner.as_bytes()[i] {
            b'\'' => i += quoted_len(&inner[i..]) - 1,
            b':' => {
                cut = Some(i);
                break;
            }
            _ => {}
        }
        i += 1;
    }
    let (a, b) = match cut {
        Some(k) => (&inner[..k], Some(&inner[k + 1..])),
        None => (inner, None),
    };
    let first = odf_end(a)?;
    let last = match b {
        Some(b) => Some(odf_end(b).or_else(|| is_cell(b).then_some((None, None, b)))?),
        None => None,
    };
    if inner.contains("#REF!") {
        return Some("#REF!".into());
    }
    if !is_cell(first.2) || last.as_ref().is_some_and(|l| !is_cell(l.2)) {
        return None;
    }
    let mut out = String::new();
    let sheet = first.1.as_deref();
    if let Some(file) = &first.0 {
        // 'file:///C:/dir/book.ods'#$Sheet1.A1 is 'C:/dir/[book.ods]Sheet1'!A1.
        let (dir, name) = file.rfind(['/', '\\']).map_or(("", file.as_str()), |k| file.split_at(k + 1));
        out += &format!("'{}[{}]{}'!", dir.replace('\'', "''"), name.replace('\'', "''"), sheet.unwrap_or("").replace('\'', "''"));
    } else if let Some(s) = sheet {
        let other = last.as_ref().and_then(|l| l.1.as_deref()).filter(|l| *l != s);
        out += &sheet_prefix(s, other);
    }
    out += first.2;
    if let Some(l) = last {
        out.push(':');
        out += l.2;
    }
    Some(out)
}

/// "of:=SUM([.A1:.B2];[$Sales.B2])" -> "=SUM(A1:B2,Sales!B2)".
pub(crate) fn from_odf(f: &str) -> String {
    if let Some(f) = f.strip_prefix("msoxl:") {
        return from_xlsx(f);
    }
    let old = f.starts_with("oooc:");
    let f = f.strip_prefix("of:").or_else(|| f.strip_prefix("oooc:")).unwrap_or(f);
    let p = pieces(f);
    let mut out = String::with_capacity(f.len());
    // For each open "(": is it of a function, where in `out` its argument starts, and does that argument join references.
    let mut open: Vec<(bool, usize, bool)> = vec![(false, usize::from(f.starts_with('=')), false)];
    let mut braces = 0usize;
    let close = |out: &mut String, level: &(bool, usize, bool)| {
        // Excel writes joined references in their own brackets: SUM((A1,B2)).
        if level.0 && level.2 {
            out.insert(level.1, '(');
            out.push(')');
        }
    };
    for (i, t) in p.iter().enumerate() {
        match *t {
            T::Bracket(b) if !matches!(i.checked_sub(1).map(|k| p[k]), Some(T::Word(_) | T::Bracket(_))) => {
                match odf_reference(b.strip_prefix('[').and_then(|b| b.strip_suffix(']')).unwrap_or(b)) {
                    Some(r) => out += &r,
                    None => out += b,
                }
            }
            T::Bracket(b) => out += &b.replace(';', ","),
            T::Word(w) => {
                let next = p[i + 1..].iter().find(|t| !matches!(t, T::Space(_)));
                if next == Some(&T::Sign('(')) && !w.starts_with(|c: char| c.is_ascii_digit()) {
                    out += &excel_name(w, old);
                } else {
                    out += w;
                }
            }
            T::Sign('{') => {
                braces += 1;
                out.push('{');
            }
            T::Sign('}') => {
                braces = braces.saturating_sub(1);
                out.push('}');
            }
            T::Sign('|') if braces > 0 => out.push(';'),
            T::Sign(';') if braces > 0 => out.push(','),
            T::Sign(';') => {
                if let Some(level) = open.last_mut() {
                    close(&mut out, level);
                    out.push(',');
                    (level.1, level.2) = (out.len(), false);
                }
            }
            T::Sign('~') => {
                if let Some(level) = open.last_mut() {
                    level.2 = true;
                }
                out.push(',');
            }
            T::Sign('!') => out.push(' '),
            T::Sign('(') => {
                let function = matches!(p[..i].iter().rev().find(|t| !matches!(t, T::Space(_))), Some(T::Word(_)));
                out.push('(');
                open.push((function, out.len(), false));
            }
            T::Sign(')') => {
                if open.len() > 1 {
                    if let Some(level) = open.pop() {
                        close(&mut out, &level);
                    }
                }
                out.push(')');
            }
            t => t.put(&mut out),
        }
    }
    out
}

// ------------------------------------------------------------------ Excel to OpenDocument

/// A sheet name as OpenDocument has it in a reference: $Name, or $'My data' when it is not a plain word.
fn odf_sheet(name: &str) -> String {
    if name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        format!("${name}")
    } else {
        format!("$'{}'", name.replace('\'', "''"))
    }
}

/// A reference that starts at piece `i` (after its sheet): "A1", "A1:B2", "A:C", "2:5"; the text of its two ends and the pieces used.
fn cell_range<'a>(p: &[T<'a>], i: usize) -> Option<(&'a str, Option<&'a str>, usize)> {
    let word = |k: usize| match p.get(k) {
        Some(T::Word(w)) if is_cell(w) => Some(*w),
        _ => None,
    };
    let kind = |w: &str| (w.bytes().any(|b| b.is_ascii_alphabetic()), w.bytes().any(|b| b.is_ascii_digit()));
    let a = word(i)?;
    if p.get(i + 1) == Some(&T::Sign(':')) {
        if let Some(b) = word(i + 2).filter(|b| kind(b) == kind(a) && p.get(i + 3) != Some(&T::Sign('('))) {
            return Some((a, Some(b), 3));
        }
    }
    // A single column or row is no reference, and "LOG10(" is a function.
    (kind(a) == (true, true) && crate::refs::parse_ref(a).is_some() && p.get(i + 1) != Some(&T::Sign('('))).then_some((a, None, 1))
}

/// "=SUM(A1:B2,1)+Sales!B2" -> "of:=SUM([.A1:.B2];1)+[$Sales.B2]".
pub(crate) fn to_odf(f: &str) -> String {
    let p = pieces(f.strip_prefix('=').unwrap_or(f));
    let mut out = String::from("of:=");
    // For each open "(": is it of a function.
    let mut open: Vec<bool> = Vec::new();
    let mut braces = 0usize;
    let mut i = 0;
    while i < p.len() {
        // A sheet, or a run of sheets, before "!".
        let sheet = match (p[i], p.get(i + 1), p.get(i + 2), p.get(i + 3)) {
            (T::Quote(q), Some(T::Sign('!')), ..) => Some((unquote(q), 2)),
            (T::Word(w), Some(T::Sign('!')), ..) => Some((w.to_string(), 2)),
            (T::Word(w), Some(T::Sign(':')), Some(T::Word(l)), Some(T::Sign('!'))) => Some((format!("{w}:{l}"), 4)),
            _ => None,
        };
        if let Some((name, used)) = sheet {
            if let Some((a, b, n)) = cell_range(&p, i + used) {
                // 'dir/[book.xlsx]Sheet'!A1 is a cell of another file.
                let (file, name) = match name.split_once('[').and_then(|(d, r)| r.split_once(']').map(|(b, s)| (format!("{d}{b}"), s.to_string()))) {
                    Some((file, name)) => (format!("'{}'#", file.replace('\'', "''")), name),
                    None => (String::new(), name),
                };
                let (first, last) = name.split_once(':').map_or((name.as_str(), None), |(a, b)| (a, Some(b)));
                out += &format!("[{file}{}.{a}", odf_sheet(first));
                match (last, b) {
                    (Some(l), b) => out += &format!(":{}.{}", odf_sheet(l), b.unwrap_or(a)),
                    (None, Some(b)) => out += &format!(":.{b}"),
                    _ => {}
                }
                out.push(']');
                i += used + n;
                continue;
            }
            if let (Some(T::Word(w)), T::Word(_) | T::Quote(_)) = (p.get(i + used), p[i]) {
                // A name that belongs to one sheet.
                out += &format!("{}.{w}", odf_sheet(&name));
                i += used + 1;
                continue;
            }
        } else if let Some((a, b, n)) = cell_range(&p, i) {
            let spill = p.get(i + n) == Some(&T::Sign('#'));
            let r = b.map_or_else(|| format!("[.{a}]"), |b| format!("[.{a}:.{b}]"));
            out += &if spill { format!("COM.MICROSOFT.ANCHORARRAY({r})") } else { r };
            i += n + usize::from(spill);
            continue;
        }
        match p[i] {
            T::Word(w) => {
                let next = p[i + 1..].iter().find(|t| !matches!(t, T::Space(_)));
                if next == Some(&T::Sign('(')) {
                    out += &odf_name(w);
                } else if braces == 0 && (w.eq_ignore_ascii_case("TRUE") || w.eq_ignore_ascii_case("FALSE")) {
                    // LibreOffice takes a bare TRUE for a name that does not exist.
                    out += &format!("{}()", w.to_uppercase());
                } else {
                    out += w;
                }
            }
            T::Bracket(b) => out += &b.replace(',', ";"),
            T::Sign('{') => {
                braces += 1;
                out.push('{');
            }
            T::Sign('}') => {
                braces = braces.saturating_sub(1);
                out.push('}');
            }
            T::Sign(';') if braces > 0 => out.push('|'),
            // In brackets that are not a function's, a comma joins references.
            T::Sign(',') if braces == 0 && open.last() == Some(&false) => out.push('~'),
            T::Sign(',') => out.push(';'),
            T::Sign('(') => {
                open.push(matches!(p[..i].iter().rev().find(|t| !matches!(t, T::Space(_))), Some(T::Word(_))));
                out.push('(');
            }
            T::Sign(')') => {
                open.pop();
                out.push(')');
            }
            // A space between two references is the cells that both have.
            T::Space(_) if out.ends_with(']') && cell_range(&p, i + 1).is_some() => out.push('!'),
            t => t.put(&mut out),
        }
        i += 1;
    }
    out
}

// ------------------------------------------------------------------ .xlsx

/// A formula of an .xlsx file as a person types it: without the marks before new functions and before the names of LET and LAMBDA.
pub(crate) fn from_xlsx(f: &str) -> String {
    if !f.contains("_xl") {
        return f.to_string();
    }
    let p = pieces(f);
    let mut out = String::with_capacity(f.len());
    let mut i = 0;
    while i < p.len() {
        let T::Word(w) = p[i] else {
            p[i].put(&mut out);
            i += 1;
            continue;
        };
        let mut name = w;
        for mark in ["_xlfn.", "_xlws.", "_xlpm.", "_xludf."] {
            name = name.strip_prefix(mark).unwrap_or(name);
        }
        // _xlfn.ANCHORARRAY(A1) is A1#, and _xlfn.SINGLE(A1) is @A1.
        if name != w && matches!(name, "ANCHORARRAY" | "SINGLE") && p.get(i + 1) == Some(&T::Sign('(')) {
            let mut end = i + 2;
            while p.get(end).is_some_and(|t| !matches!(t, T::Sign('(' | ')' | ','))) {
                end += 1;
            }
            if p.get(end) == Some(&T::Sign(')')) {
                if name == "SINGLE" {
                    out.push('@');
                }
                p[i + 2..end].iter().for_each(|t| t.put(&mut out));
                if name != "SINGLE" {
                    out.push('#');
                }
                i = end + 1;
                continue;
            }
        }
        out += &if name != w && name.starts_with("ORG.") { excel_name(name, false) } else { name.to_string() };
        i += 1;
    }
    out
}

/// One of our formulas (with or without "=") as an .xlsx file has it, without "=": new functions get "_xlfn.", the names of
/// LET and LAMBDA get "_xlpm.", and arguments have commas between them.
pub(crate) fn to_xlsx(f: &str) -> String {
    let f = f.strip_prefix('=').unwrap_or(f);
    let p = pieces(f);
    let next = |i: usize| p[i + 1..].iter().find(|t| !matches!(t, T::Space(_)));
    // The names that a LET or LAMBDA makes, each with the pieces from its call to the ")" of the call.
    let mut own: Vec<(&str, usize, usize)> = Vec::new();
    for (i, t) in p.iter().enumerate() {
        let T::Word(w) = t else { continue };
        let up = w.to_uppercase();
        let bare = up.strip_prefix("_XLFN.").unwrap_or(&up);
        if !matches!(bare, "LET" | "LAMBDA") || next(i) != Some(&T::Sign('(')) {
            continue;
        }
        let (mut depth, mut arg, mut names, mut end) = (0, 0usize, Vec::new(), p.len());
        for k in i + 1..p.len() {
            match p[k] {
                T::Sign('(' | '{') => depth += 1,
                T::Sign(')' | '}') => {
                    depth -= 1;
                    if depth == 0 {
                        end = k;
                        break;
                    }
                }
                T::Sign(',' | ';') if depth == 1 => arg += 1,
                // A name is a whole argument that others follow; in LET only each second one.
                T::Word(n) if depth == 1 && matches!(next(k), Some(T::Sign(',' | ';'))) && (bare == "LAMBDA" || arg % 2 == 0) => {
                    if matches!(p[..k].iter().rev().find(|t| !matches!(t, T::Space(_))), Some(T::Sign('(' | ',' | ';'))) {
                        names.push(n);
                    }
                }
                _ => {}
            }
        }
        own.extend(names.into_iter().map(|n| (n, i, end)));
    }
    let mut out = String::with_capacity(f.len());
    let mut braces = 0usize;
    let mut i = 0;
    while i < p.len() {
        match p[i] {
            T::Word(w) => {
                let up = w.to_uppercase();
                let called = next(i) == Some(&T::Sign('('));
                if own.iter().any(|o| o.0.eq_ignore_ascii_case(w) && (o.1..=o.2).contains(&i)) {
                    out += &format!("_xlpm.{w}");
                } else if called && matches!(up.as_str(), "FILTER" | "SORT") {
                    out += &format!("_xlfn._xlws.{up}");
                } else if called && in_list(NEW_IN_EXCEL, &up) {
                    out += &format!("_xlfn.{up}");
                } else if p.get(i + 1) == Some(&T::Sign('#')) && crate::refs::parse_ref(w).is_some() {
                    out += &format!("_xlfn.ANCHORARRAY({w})");
                    i += 1;
                } else {
                    out += w;
                }
            }
            // @A1: one cell of a range.
            T::Sign('@') => {
                let mut end = i + 1;
                while p.get(end).is_some_and(|t| matches!(t, T::Word(_) | T::Quote(_) | T::Sign('!' | ':') | T::Bracket(_))) {
                    end += 1;
                }
                if end > i + 1 && p.get(end) != Some(&T::Sign('(')) {
                    out += "_xlfn.SINGLE(";
                    p[i + 1..end].iter().for_each(|t| t.put(&mut out));
                    out.push(')');
                    i = end;
                    continue;
                }
                out.push('@');
            }
            T::Sign('{') => {
                braces += 1;
                out.push('{');
            }
            T::Sign('}') => {
                braces = braces.saturating_sub(1);
                out.push('}');
            }
            T::Sign(';') if braces == 0 => out.push(','),
            t => t.put(&mut out),
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opendocument_formulas_both_ways() {
        for (odf, ours) in [
            ("of:=SUM([.A1:.B2];[$Sales.B2])", "=SUM(A1:B2,Sales!B2)"),
            ("of:=[$'My ''own'' data'.$A$1]&\"a;b[.C1]\"", "='My ''own'' data'!$A$1&\"a;b[.C1]\""),
            ("of:=SUM({1;2|3;4})", "=SUM({1,2;3,4})"),
            ("of:=SUM(([.A1]~[.B2]);3)", "=SUM((A1,B2),3)"),
            ("of:=SUM([.A1:.C3]![.B2:.D4])", "=SUM(A1:C3 B2:D4)"),
            ("of:=IF(TRUE();FALSE();NA())", "=IF(TRUE(),FALSE(),NA())"),
            ("of:=SUM([$Jan.A1:$Mar.B2])", "=SUM(Jan:Mar!A1:B2)"),
            ("of:=SUM([.A:.A];[.2:.5])", "=SUM(A:A,2:5)"),
            ("of:=['file:///home/a/b.ods'#$Sheet1.A1]", "='file:///home/a/[b.ods]Sheet1'!A1"),
            ("of:=COM.MICROSOFT.CONCAT([.A1];LEGACY.NORMSDIST(1);FDIST(1;2;3;0))", "=CONCAT(A1,NORMSDIST(1),F.DIST(1,2,3,0))"),
            ("of:=COM.MICROSOFT.CEILING([.A1];2)+COM.MICROSOFT.CEILING.MATH([.A1];2)", "=CEILING(A1,2)+CEILING.MATH(A1,2)"),
            ("of:=ORG.LIBREOFFICE.REGEX([.A1];\"x\")+ORG.OPENOFFICE.WEEKS(1;2;0)", "=REGEX(A1,\"x\")+WEEKS(1,2,0)"),
            ("of:=LOG10(5)+1.5E+3+#N/A", "=LOG10(5)+1.5E+3+#N/A"),
        ] {
            assert_eq!(from_odf(odf), ours);
            assert_eq!(to_odf(ours), odf);
        }
        // Forms that come back in another way.
        assert_eq!(from_odf("of:=SUM([.A1]~[.B2];1)"), "=SUM((A1,B2),1)");
        assert_eq!(from_odf("of:=CEILING([.A1];2;1)"), "=CEILING.MATH(A1,2,1)");
        assert_eq!(from_odf("of:=[.#REF!1]+[$Sheet1.A1:.#REF!2]"), "=#REF!+#REF!");
        assert_eq!(from_odf("oooc:=CHIDIST([.A1];2)+EDATE([.A2];1)"), "=CHIDIST(A1,2)+EDATE(A2,1)");
        assert_eq!(from_odf("oooc:=com.sun.star.sheet.addin.Analysis.getEdate([.A2];1)"), "=EDATE(A2,1)");
        assert_eq!(from_odf("msoxl:=_xlfn.CONCAT(A1,B1)"), "=CONCAT(A1,B1)");
        assert_eq!(from_odf("=SUM([.A1:.B2])"), "=SUM(A1:B2)");
        assert_eq!(to_odf("=IF(TRUE,a1,XLOOKUP(1;B1;C1#))"), "of:=IF(TRUE();[.a1];COM.MICROSOFT.XLOOKUP(1;[.B1];COM.MICROSOFT.ANCHORARRAY([.C1])))");
        assert_eq!(from_odf("of:=SUM(Table1[[#All];[Net]])"), "=SUM(Table1[[#All],[Net]])");
    }

    #[test]
    fn xlsx_marks_of_new_functions() {
        for (file, ours) in [
            ("_xlfn.TEXTJOIN(\",\",TRUE,A1:A3)", "TEXTJOIN(\",\",TRUE,A1:A3)"),
            ("_xlfn.LET(_xlpm.x,A1,_xlpm.y,2,_xlpm.x*_xlpm.y)+x", "LET(x,A1,y,2,x*y)+x"),
            ("_xlfn.LAMBDA(_xlpm.a,_xlpm.a+1)(5)", "LAMBDA(a,a+1)(5)"),
            ("SUM(_xlfn.ANCHORARRAY(C1))", "SUM(C1#)"),
            ("_xlfn._xlws.SORT(_xlfn._xlws.FILTER(A1:A9,B1:B9>0))", "SORT(FILTER(A1:A9,B1:B9>0))"),
            ("_xlfn.SINGLE(A1:A5)+1", "@A1:A5+1"),
            ("SUM(A1,{1,2;3,4})", "SUM(A1,{1,2;3,4})"),
        ] {
            assert_eq!(from_xlsx(file), ours);
            assert_eq!(to_xlsx(ours), file);
        }
        assert_eq!(to_xlsx("=if(a1>1;\"x;y\";{1;2})"), "if(a1>1,\"x;y\",{1;2})");
        assert_eq!(to_xlsx("=IFS"), "IFS");
    }

    #[test]
    fn damaged_formulas_do_not_panic() {
        for f in ["", "=", "of:=", "[", "[.", "]", "'", "\"", "of:=[$'", "of:=['x'#", "of:=SUM(", "of:=)~;", "{|}", "é[.A1é]", "of:='é'!", "=LET(", "=@", "=#", "='é", "a!", "'a'!b"] {
            let _ = (from_odf(f), to_odf(f), from_xlsx(f), to_xlsx(f), to_odf(&from_odf(f)));
        }
    }
}
