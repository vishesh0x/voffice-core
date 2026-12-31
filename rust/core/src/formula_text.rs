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

pub(crate) const ERRORS: [&str; 10] = ["#REF!", "#DIV/0!", "#VALUE!", "#NAME?", "#N/A", "#NUM!", "#NULL!", "#SPILL!", "#CALC!", "#GETTING_DATA"];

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
const OPENOFFICE: &str = " CONVERT_OOO CURRENT DAYSINMONTH DAYSINYEAR EASTERSUNDAY ERRORTYPE GOALSEEK ISLEAPYEAR MONTHS MULTIRANGE ROT13 STYLE WEEKS WEEKSINYEAR YEARS ";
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
    if let Some(own) = name.strip_prefix("_xlpm.").or_else(|| name.strip_prefix("_xlop.")) {
        // A LAMBDA under a name of LET.
        return own.to_string();
    }
    let up = name.to_uppercase();
    if let Some(n) = up.strip_prefix("COM.MICROSOFT.") {
        return n.to_string();
    }
    if up == "ORG.OPENOFFICE.CONVERT" {
        // CONVERT is another function.
        return "CONVERT_OOO".into();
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
            "CEILING" | "FLOOR" | "FORMULA" | "SKEWP" | "B" | "CHISQDIST" | "CHISQINV" => {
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
    if up == "CONVERT_OOO" {
        return "ORG.OPENOFFICE.CONVERT".into();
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
pub(crate) fn odf_reference(inner: &str) -> Option<String> {
    if inner == "#REF!" {
        return Some(inner.into());
    }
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
    } else if let Some(s) = sheet.filter(|s| !s.is_empty()) {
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
    // LibreOffice also takes "==A1".
    let f = if f.starts_with("==") { &f[1..] } else { f };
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
                    out += w.strip_prefix("_xlpm.").or_else(|| w.strip_prefix("_xlop.")).unwrap_or(w);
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
    if f.contains("COM.MICROSOFT.") { with_signs(out) } else { out }
}

/// The text with ANCHORARRAY and then SINGLE of a reference as "#" and "@": SINGLE(ANCHORARRAY(A1)) is @A1#.
fn with_signs(f: String) -> String {
    ["ANCHORARRAY", "SINGLE"].iter().fold(f, |f, name| {
        if !f.contains(name) {
            return f;
        }
        let p = pieces(&f);
        let mut out = String::with_capacity(f.len());
        let mut i = 0;
        while i < p.len() {
            let short = if p[i] == T::Word(name) { short_sign(&p, i, name) } else { None };
            if let Some((t, used)) = short {
                out += &t;
                i += used;
            } else {
                p[i].put(&mut out);
                i += 1;
            }
        }
        out
    })
}

// ------------------------------------------------------------------ Excel to OpenDocument

/// The end of what an "@" at piece `i` stands for: the pieces behind it that are its argument when it is written as a function.
fn at_operand(p: &[T], i: usize) -> usize {
    let mut k = i + 1;
    while matches!(p.get(k), Some(T::Space(_) | T::Sign('+' | '-' | '@'))) {
        k += 1;
    }
    while matches!(p.get(k), Some(T::Word(_) | T::Quote(_) | T::Bracket(_) | T::Sign('!' | ':'))) {
        k += 1;
    }
    if matches!(p.get(k), Some(T::Sign('(' | '{'))) {
        let mut depth = 0;
        while let Some(t) = p.get(k) {
            match t {
                T::Sign('(' | '{') => depth += 1,
                T::Sign(')' | '}') => depth -= 1,
                _ => {}
            }
            k += 1;
            if depth == 0 {
                break;
            }
        }
    }
    k + usize::from(p.get(k) == Some(&T::Sign('#')))
}

/// SINGLE(A1:A9) as "@A1:A9" and ANCHORARRAY(A1) as "A1#", when `p[i]` is that name before a "(" and one reference is in the brackets:
/// the text and the pieces used.
fn short_sign(p: &[T], i: usize, name: &str) -> Option<(String, usize)> {
    if p.get(i + 1) != Some(&T::Sign('(')) {
        return None;
    }
    let len = p[i + 2..].iter().position(|t| !matches!(t, T::Word(_) | T::Quote(_) | T::Bracket(_) | T::Sign('!' | ':' | '#')))?;
    let inner = &p[i + 2..i + 2 + len];
    if len == 0 || p[i + 2 + len] != T::Sign(')') {
        return None;
    }
    let mut out = String::new();
    match name {
        "SINGLE" => out.push('@'),
        "ANCHORARRAY" if !inner.contains(&T::Sign('#')) && !inner.contains(&T::Sign(':')) => {}
        _ => return None,
    }
    inner.iter().for_each(|t| t.put(&mut out));
    if name != "SINGLE" {
        out.push('#');
    }
    Some((out, len + 3))
}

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
    let own = own_names(&p);
    let mut out = String::from("of:=");
    // For each open "(": is it of a function.
    let mut open: Vec<bool> = Vec::new();
    let mut braces = 0usize;
    // Where the bracket of each "@" that became a function closes.
    let mut closed: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < p.len() {
        while closed.last().is_some_and(|end| *end <= i) {
            closed.pop();
            out.push(')');
        }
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
                if is_own(&own, w, i) {
                    out += &format!("_xlpm.{w}");
                } else if next == Some(&T::Sign('(')) {
                    out += &odf_name(w);
                } else if braces == 0 && (w.eq_ignore_ascii_case("TRUE") || w.eq_ignore_ascii_case("FALSE")) {
                    // LibreOffice takes a bare TRUE for a name that does not exist.
                    out += &format!("{}()", w.to_uppercase());
                } else {
                    out += w;
                }
            }
            T::Bracket(b) => out += &b.replace(',', ";"),
            T::Sign('@') => {
                out += "COM.MICROSOFT.SINGLE(";
                closed.push(at_operand(&p, i));
            }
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
    closed.iter().for_each(|_| out.push(')'));
    out
}

// ------------------------------------------------------------------ .xlsx

/// A formula of an .xlsx file as a person types it: without the marks before new functions and before the names of LET and LAMBDA.
pub(crate) fn from_xlsx(f: &str) -> String {
    if !f.contains("_xl") && !f.contains("com.sun.star.") {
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
        out += &if name != w && name.starts_with("ORG.") || name.starts_with("com.sun.star.") { excel_name(name, false) } else { name.to_string() };
        i += 1;
    }
    // _xlfn.ANCHORARRAY(A1) is A1#, and _xlfn.SINGLE(A1:A9) is @A1:A9.
    with_signs(out)
}

/// The names that a LET or LAMBDA makes, each with the pieces from its call to the ")" of the call.
fn own_names<'a>(p: &[T<'a>]) -> Vec<(&'a str, usize, usize)> {
    let next = |i: usize| p[i + 1..].iter().find(|t| !matches!(t, T::Space(_)));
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
    own
}
fn is_own(own: &[(&str, usize, usize)], w: &str, i: usize) -> bool {
    own.iter().any(|o| o.0.eq_ignore_ascii_case(w) && (o.1..=o.2).contains(&i))
}

/// One of our formulas (with or without "=") as an .xlsx file has it, without "=": new functions get "_xlfn.", the names of
/// LET and LAMBDA get "_xlpm.", and arguments have commas between them.
pub(crate) fn to_xlsx(f: &str) -> String {
    let f = f.strip_prefix('=').unwrap_or(f);
    let p = pieces(f);
    let next = |i: usize| p[i + 1..].iter().find(|t| !matches!(t, T::Space(_)));
    let own = own_names(&p);
    let mut out = String::with_capacity(f.len());
    let mut braces = 0usize;
    // Where the bracket of each "@" that became a function closes.
    let mut closed: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < p.len() {
        while closed.last().is_some_and(|end| *end <= i) {
            closed.pop();
            out.push(')');
        }
        match p[i] {
            T::Word(w) => {
                let up = w.to_uppercase();
                let called = next(i) == Some(&T::Sign('('));
                if is_own(&own, w, i) {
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
            // @A1:A9: one cell of a range.
            T::Sign('@') => {
                out += "_xlfn.SINGLE(";
                closed.push(at_operand(&p, i));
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
    closed.iter().for_each(|_| out.push(')'));
    out
}

// ------------------------------------------------------------------ one value or an array

/// What the arguments of a function are, for the functions that do not take only single values (`funcs::elementwise`) or only
/// ranges: V one value, R a range or a value, A an array (an expression in it calculates with whole ranges). The part in
/// brackets repeats.
const ARGUMENTS: &[(&str, &str)] = &[
    ("VLOOKUP HLOOKUP", "VRVV"),
    ("XLOOKUP XMATCH", "VAAVVV"),
    ("LOOKUP FORECAST FORECAST.LINEAR", "VAA"),
    ("MATCH RANK RANK.EQ RANK.AVG", "VRV"),
    ("INDEX", "AVVV"),
    ("SINGLE", "A"),
    ("OFFSET", "RVVVV"),
    ("INDIRECT ADDRESS", "VVVVV"),
    ("CHOOSE NPV SUBTOTAL CELL", "V(R)"),
    ("COUNTIF SUMIF AVERAGEIF LARGE SMALL PERCENTILE PERCENTILE.INC PERCENTILE.EXC QUARTILE QUARTILE.INC QUARTILE.EXC PERCENTRANK PERCENTRANK.INC PERCENTRANK.EXC TRIMMEAN IRR DSUM DCOUNT DCOUNTA DGET DMAX DMIN DAVERAGE DPRODUCT DSTDEV DSTDEVP DVAR DVARP", "RVR"),
    ("MIRR", "RVV"),
    ("COUNTIFS", "(RV)"),
    ("SUMIFS AVERAGEIFS MAXIFS MINIFS", "R(RV)"),
    ("AGGREGATE", "VVRV"),
    ("TEXTJOIN", "VV(R)"),
    ("NETWORKDAYS WORKDAY", "VVR"),
    ("NETWORKDAYS.INTL WORKDAY.INTL", "VVVR"),
    ("SUMPRODUCT MMULT MINVERSE MDETERM TRANSPOSE FREQUENCY CORREL COVAR COVARIANCE.P COVARIANCE.S PEARSON RSQ SLOPE INTERCEPT STEYX SUMX2MY2 SUMX2PY2 SUMXMY2 FTEST F.TEST CHITEST CHISQ.TEST MODE MODE.SNGL MODE.MULT", "(A)"),
    ("LINEST LOGEST TTEST T.TEST PROB", "AAVV"),
    ("TREND GROWTH", "AAAV"),
    ("ZTEST Z.TEST", "AVV"),
    ("SERIESSUM", "VVVA"),
];

/// Functions that can give more than one value from arguments that Excel 2007 takes.
const MANY_VALUES: &str = " INDEX OFFSET INDIRECT CHOOSE TRANSPOSE MMULT MINVERSE FREQUENCY LINEST LOGEST TREND GROWTH ROW COLUMN MUNIT MODE.MULT ";

/// Functions that always give an array: Excel stores such a formula as one that spills.
const ALWAYS_SPILL: &str = " ANCHORARRAY BYCOL BYROW CHOOSECOLS CHOOSEROWS DROP EXPAND FILTER GROUPBY HSTACK MAKEARRAY MAP PIVOTBY RANDARRAY SCAN SEQUENCE SORT SORTBY TAKE \
TEXTSPLIT TOCOL TOROW TRIMRANGE UNIQUE VSTACK WRAPCOLS WRAPROWS ";

/// The kind (V, R or A) of argument `arg` of a function.
fn argument(name: &str, arg: usize) -> u8 {
    let up = name.to_uppercase();
    if let Some((_, kinds)) = ARGUMENTS.iter().find(|a| a.0.split(' ').any(|n| n == up)) {
        let (fixed, repeat) = kinds.split_once('(').unwrap_or((kinds, ")"));
        let repeat = repeat.trim_end_matches(')').as_bytes();
        return match fixed.as_bytes().get(arg) {
            Some(k) => *k,
            None if repeat.is_empty() => b'R',
            None => repeat[(arg - fixed.len()) % repeat.len()],
        };
    }
    if crate::funcs::elementwise(&up) { b'V' } else { b'R' }
}

/// A reference that starts at piece `i`: the pieces it takes, and whether it is more than one cell. None for other things.
fn reference(p: &[T], i: usize, range_name: &dyn Fn(&str) -> bool) -> Option<(usize, bool)> {
    let after = |n: usize, many: bool| if p.get(i + n) == Some(&T::Sign('#')) { (n + 1, true) } else { (n, many) };
    let many = |a: &str, b: Option<&str>| b.is_some_and(|b| a.replace('$', "") != b.replace('$', "") || !a.bytes().any(|c| c.is_ascii_digit()));
    match (p[i], p.get(i + 1)) {
        (T::Quote(_) | T::Word(_), Some(T::Sign('!'))) => {
            let (a, b, n) = cell_range(p, i + 2)?;
            Some(after(2 + n, many(a, b)))
        }
        // The same cells of several sheets are not a range that one cell can be taken from.
        (T::Word(_), Some(T::Sign(':'))) if matches!((p.get(i + 2), p.get(i + 3)), (Some(T::Word(_)), Some(T::Sign('!')))) => {
            cell_range(p, i + 4).map(|(_, _, n)| (4 + n, false))
        }
        // [1]Sales!B:B is in another workbook.
        (T::Bracket(b), Some(T::Word(_))) if p.get(i + 2) == Some(&T::Sign('!')) && b[1..].starts_with(|c: char| c.is_ascii_digit()) => {
            let (a, b, n) = cell_range(p, i + 3)?;
            Some((3 + n, many(a, b)))
        }
        (T::Word(_), Some(T::Bracket(b))) => Some((2, !b.contains('@') && !b.contains("#This Row"))),
        (T::Word(w), next) => match cell_range(p, i) {
            Some((a, b, n)) => Some(after(n, many(a, b))),
            None => (next != Some(&T::Sign('(')) && range_name(w)).then_some((1, true)),
        },
        _ => None,
    }
}

/// A formula from a file that is not marked as an array formula, as Excel shows it: "@" stands before each range where the
/// program that made the file took only the cell in the row or column of the formula (=A1:A9*2 is =@A1:A9*2). Also tells
/// whether the formula has something else that could give more than one value; the file means only the first one.
/// `odf`: an OpenDocument file. There IF and IFERROR in SUMPRODUCT and the like calculate with whole ranges too; in Excel they do not.
pub(crate) fn plain(f: &str, range_name: &dyn Fn(&str) -> bool, odf: bool) -> (String, bool) {
    let p = pieces(f);
    let own = own_names(&p);
    let is_op = |t: Option<&T>| matches!(t, Some(T::Sign('+' | '-' | '*' | '/' | '^' | '&' | '=' | '<' | '>' | '%')));
    let mut out = String::with_capacity(f.len() + 4);
    let mut several = false;
    // Open brackets: the function before it, the argument that is read, the piece of the "(", and whether it calculates with arrays.
    struct Open<'a> {
        function: Option<&'a str>,
        arg: usize,
        at: usize,
        array: bool,
    }
    let mut open: Vec<Open> = Vec::new();
    let single = |f: Option<&str>| !odf && f.is_some_and(|w| ["IF", "IFERROR"].iter().any(|n| w.eq_ignore_ascii_case(n)));
    let before = |k: usize| (0..k).rev().find(|k| !matches!(p[*k], T::Space(_)));
    let behind = |k: usize| (k..p.len()).find(|k| !matches!(p[*k], T::Space(_)));
    let mut i = 0;
    while i < p.len() {
        // A name of LET or LAMBDA is no name of the workbook.
        let mine = matches!(p[i], T::Word(w) if is_own(&own, w, i));
        if let Some((n, many)) = if mine { None } else { reference(&p, i, range_name) } {
            let mut mark = false;
            if many && p.get(i + n) != Some(&T::Sign(':')) {
                let (mut lo, mut hi, mut level) = (i, i + n, open.len());
                mark = loop {
                    let array = level > 0 && open[level - 1].array;
                    let (l, h) = (before(lo), behind(hi));
                    let (left, right) = (l.map(|k| &p[k]), h.map(|k| &p[k]));
                    if left == Some(&T::Sign('@')) || left == Some(&T::Sign(':')) {
                        break false;
                    }
                    // The "=" at the start of the formula is no operator.
                    if (is_op(left) && l != Some(0)) || is_op(right) {
                        break !array;
                    }
                    if level == 0 {
                        // The whole formula, unless a space or comma joins it with another reference.
                        break left.is_none_or(|_| l == Some(0)) && right.is_none();
                    }
                    let o = &open[level - 1];
                    match o.function {
                        Some(name) => break !array && matches!(left, Some(T::Sign('(' | ',' | ';'))) && matches!(right, Some(T::Sign(')' | ',' | ';')) | None) && argument(name, o.arg) == b'V',
                        None if left == Some(&T::Sign('(')) && right == Some(&T::Sign(')')) => {
                            (lo, hi, level) = (o.at, h.unwrap_or(hi) + 1, level - 1);
                        }
                        None => break false,
                    }
                };
            }
            if mark {
                out.push('@');
            }
            p[i..i + n].iter().for_each(|t| t.put(&mut out));
            i += n;
            continue;
        }
        match p[i] {
            T::Sign('(') => {
                let function = match before(i).map(|k| p[k]) {
                    Some(T::Word(w)) => Some(w),
                    _ => None,
                };
                several |= function.is_some_and(|w| {
                    let up = w.to_uppercase();
                    // A function of the macros can give a list too.
                    in_list(MANY_VALUES, &up) || in_list(ALWAYS_SPILL, &up) || up != "SINGLE" && !crate::funcs::known(&up)
                });
                let array = !single(function)
                    && (open.last().is_some_and(|o| o.array || o.function.is_some_and(|w| argument(w, o.arg) == b'A'))
                        || function.is_some_and(|w| argument(w, 0) == b'A'));
                open.push(Open { function, arg: 0, at: i, array });
            }
            T::Sign(')') => {
                open.pop();
            }
            T::Sign(',' | ';') => {
                let outer = open.len().checked_sub(2).and_then(|k| open.get(k)).is_some_and(|o| o.array);
                if let Some(o) = open.last_mut() {
                    o.arg += 1;
                    o.array = !single(o.function) && outer || o.function.is_some_and(|w| argument(w, o.arg) == b'A');
                }
            }
            T::Sign('{') => {
                several = true;
                // The signs in an array constant are not arguments.
                while i < p.len() && p[i] != T::Sign('}') {
                    p[i].put(&mut out);
                    i += 1;
                }
                continue;
            }
            _ => {}
        }
        p[i].put(&mut out);
        i += 1;
    }
    (out, several)
}

/// How a file has to store one of our formulas that has no fixed size.
pub(crate) enum Store {
    /// A plain formula with this text: Excel and LibreOffice then take one cell of a range where one value is needed.
    Plain(String),
    /// A formula that calculates with arrays.
    Array,
}

/// The way to store a formula (with "=") that does not spill now.
pub(crate) fn store(f: &str, range_name: &dyn Fn(&str) -> bool, odf: bool) -> Store {
    if !f.contains([':', '@', '[', '#', '(']) && !pieces(f).iter().any(|t| matches!(t, T::Word(w) if range_name(w))) {
        return Store::Plain(f.to_string());
    }
    let p = pieces(f);
    if p.iter().any(|t| matches!(t, T::Word(w) if in_list(ALWAYS_SPILL, &w.to_uppercase()))) {
        return Store::Array;
    }
    let mut bare = String::with_capacity(f.len());
    p.iter().filter(|t| **t != T::Sign('@')).for_each(|t| t.put(&mut bare));
    if plain(&bare, range_name, odf).0 == f { Store::Plain(bare) } else { Store::Array }
}

/// `Sales.Rate` and `$'Q 1'.Rate` of OpenDocument, a name of one sheet, as `Sales!Rate`. `sheet`: the way to write the sheet when
/// it has such a name.
pub(crate) fn names_of_sheets(f: &str, sheet: &dyn Fn(&str, &str) -> Option<String>) -> String {
    let p = pieces(f);
    let mut out = String::with_capacity(f.len());
    let mut i = 0;
    while i < p.len() {
        let call = |k: usize| p.get(k) == Some(&T::Sign('('));
        let (found, n) = match (p[i], p.get(i + 1), p.get(i + 2)) {
            (T::Word("$"), Some(T::Quote(q)), Some(T::Word(w))) if !call(i + 3) => (w.strip_prefix('.').and_then(|w| Some((sheet(&unquote(q), w)?, w))), 3),
            (T::Quote(q), Some(T::Word(w)), _) if !call(i + 2) => (w.strip_prefix('.').and_then(|w| Some((sheet(&unquote(q), w)?, w))), 2),
            (T::Word(w), ..) if !call(i + 1) => {
                let t = w.trim_start_matches('$');
                (t.match_indices('.').find_map(|(k, _)| Some((sheet(&t[..k], &t[k + 1..])?, &t[k + 1..]))), 1)
            }
            _ => (None, 1),
        };
        match found {
            Some((s, name)) => {
                out += &format!("{s}!{name}");
                i += n;
            }
            None => {
                p[i].put(&mut out);
                i += 1;
            }
        }
    }
    out
}

/// True when the text of a workbook name is a range of more than one cell ("Sales!$A$1:$A$9").
pub(crate) fn is_range(text: &str) -> bool {
    let p = pieces(text.trim().strip_prefix('=').unwrap_or(text.trim()));
    !p.is_empty() && reference(&p, 0, &|_| false).is_some_and(|(n, many)| many && n == p.len())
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
        // "@" and "#" are functions in the files; what is no plain reference stays a function here too.
        for (ours, xlsx, odf) in [
            ("=@A1:A9*2", "_xlfn.SINGLE(A1:A9)*2", "of:=COM.MICROSOFT.SINGLE([.A1:.A9])*2"),
            ("=@F1#+1", "_xlfn.SINGLE(_xlfn.ANCHORARRAY(F1))+1", "of:=COM.MICROSOFT.SINGLE(COM.MICROSOFT.ANCHORARRAY([.F1]))+1"),
            ("=SINGLE(G4:G6*1)", "_xlfn.SINGLE(G4:G6*1)", "of:=COM.MICROSOFT.SINGLE([.G4:.G6]*1)"),
            ("=SUM(A1:A2,@Rate)", "SUM(A1:A2,_xlfn.SINGLE(Rate))", "of:=SUM([.A1:.A2];COM.MICROSOFT.SINGLE(Rate))"),
        ] {
            assert_eq!(to_xlsx(ours), xlsx);
            assert_eq!(to_odf(ours), odf);
            assert_eq!(from_odf(odf), ours);
            assert_eq!(from_xlsx(xlsx), ours[1..]);
        }
        assert_eq!(to_xlsx("=@-A1:A9&@INDEX(A1:B9,0,1)&\"x\""), "_xlfn.SINGLE(-A1:A9)&_xlfn.SINGLE(INDEX(A1:B9,0,1))&\"x\"");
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
        // Another program wrote the name that LibreOffice has inside for this function.
        assert_eq!(from_xlsx("com.sun.star.sheet.addin.Analysis.getEomonth(C5,1)"), "EOMONTH(C5,1)");
        assert_eq!(to_xlsx("=if(a1>1;\"x;y\";{1;2})"), "if(a1>1,\"x;y\",{1;2})");
        assert_eq!(to_xlsx("=IFS"), "IFS");
    }

    #[test]
    fn plain_formulas_take_one_cell_of_a_range() {
        let name = |n: &str| n.eq_ignore_ascii_case("Rates");
        for (file, shown) in [
            ("=SUM(A1:A9)", "=SUM(A1:A9)"),
            ("=A1:A9*2", "=@A1:A9*2"),
            ("=A:A", "=@A:A"),
            ("=(A1:A9)", "=(@A1:A9)"),
            ("=SUM(A1:A9*2)", "=SUM(@A1:A9*2)"),
            ("=SUM((A1:A9)*2,B1:B2)", "=SUM((@A1:A9)*2,B1:B2)"),
            ("=SUMPRODUCT(A1:A9*2,LEN(B1:B9))", "=SUMPRODUCT(A1:A9*2,LEN(B1:B9))"),
            ("=VLOOKUP(A:A,Data!$B:$C,2,FALSE)", "=VLOOKUP(@A:A,Data!$B:$C,2,FALSE)"),
            ("=COUNTIFS(A:A,B1:B9,C:C,\">1\")", "=COUNTIFS(A:A,@B1:B9,C:C,\">1\")"),
            ("=LOOKUP(2,1/(A1:A9=\"x\"),B1:B9)", "=LOOKUP(2,1/(A1:A9=\"x\"),B1:B9)"),
            ("=IF('My data'!A1:A9>1,Rates,1)", "=IF(@'My data'!A1:A9>1,@Rates,1)"),
            ("=INDEX(A1:C9,MATCH(1,B1:B9,0),2)", "=INDEX(A1:C9,MATCH(1,B1:B9,0),2)"),
            ("=SUM((A1:A3,C1:C3))", "=SUM((A1:A3,C1:C3))"),
            ("=SUM(A1:C3 B2:D4)", "=SUM(A1:C3 B2:D4)"),
            ("=Jan:Mar!A1+1", "=Jan:Mar!A1+1"),
            ("=LEN(A1:A1)", "=LEN(A1:A1)"),
        ] {
            assert_eq!(plain(file, &name, false).0, shown);
            assert!(matches!(store(shown, &name, false), Store::Plain(p) if p == file), "{shown}");
        }
        // In Excel IF takes one cell, also inside a function that calculates with arrays; in OpenDocument it does not.
        let f = "=SUMPRODUCT(IF(A1:A9>1,LEN(B1:B9),0),C1:C9*2)";
        assert_eq!(plain(f, &name, false).0, "=SUMPRODUCT(IF(@A1:A9>1,LEN(@B1:B9),0),C1:C9*2)");
        assert_eq!(plain(f, &name, true).0, f);
        assert!(plain("=INDEX(A1:A9,0)", &name, false).1 && !plain("=SUM(A1:A9)", &name, false).1);
        // Typed in Voffice, these calculate with whole ranges.
        for f in ["=SUM(A1:A9*2)", "=A1:A9", "=SEQUENCE(1)", "=@SUM(A1:A9*2)"] {
            assert!(matches!(store(f, &name, false), Store::Array), "{f}");
        }
        assert!(is_range("Sales!$A$1:$A$9") && is_range("=A:A") && !is_range("Sales!$A$1") && !is_range("SUM(A1:A9)"));
    }

    #[test]
    fn damaged_formulas_do_not_panic() {
        for f in ["", "=", "of:=", "[", "[.", "]", "'", "\"", "of:=[$'", "of:=['x'#", "of:=SUM(", "of:=)~;", "{|}", "é[.A1é]", "of:='é'!", "=LET(", "=@", "=#", "='é", "a!", "'a'!b"] {
            let _ = (from_odf(f), to_odf(f), from_xlsx(f), to_xlsx(f), to_odf(&from_odf(f)), plain(f, &|_| true, false), store(f, &|_| true, true), is_range(f));
        }
    }
}
