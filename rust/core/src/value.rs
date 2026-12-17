//! Public cell value type and number parsing shared by the engine.

/// An evaluated cell.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Number(f64),
    Text(String),
    Bool(bool),
    /// Error code such as "#DIV/0!", "#NAME?", "#VALUE!", "#REF!", "#NUM!", "#CIRC!", "#ERR!".
    Error(String),
}

impl Value {
    /// Text as shown in a grid cell with "General" format.
    pub fn display(&self) -> String {
        match self {
            Value::Number(n) => crate::numfmt::fmt(*n),
            Value::Text(t) => t.clone(),
            Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
            Value::Error(e) => e.clone(),
        }
    }
}

/// Parses a number like the Kotlin `toDoubleOrNull`, minus the quirks of Java's parser (hex floats and a trailing `f`/`d` suffix are not accepted).
pub fn parse_number(s: &str) -> Option<f64> {
    let t = s.trim();
    match t {
        "" => return None,
        "NaN" => return Some(f64::NAN),
        "Infinity" | "+Infinity" => return Some(f64::INFINITY),
        "-Infinity" => return Some(f64::NEG_INFINITY),
        _ => {}
    }
    if let Some(n) = simple_decimal(t) {
        return Some(n);
    }
    if !t.chars().all(|c| matches!(c, '0'..='9' | '+' | '-' | '.' | 'e' | 'E')) {
        return None;
    }
    t.parse::<f64>().ok()
}

/// Fast path of `parse_number` for the common case: an optional sign, at most 15 digits and at most one point ("-12.5", "300").
/// The digits fit exactly in an f64 and so does the power of ten, so one division gives the correctly rounded value, the same as
/// the full parser (Clinger's fast path). Formulas read the same cells many times, so this saves much of the evaluation time.
fn simple_decimal(t: &str) -> Option<f64> {
    let b = t.as_bytes();
    let (neg, digits) = match b.first()? {
        b'-' => (true, &b[1..]),
        b'+' => (false, &b[1..]),
        _ => (false, b),
    };
    let mut m: u64 = 0;
    let mut count = 0u32;
    let mut frac: Option<u32> = None;
    for &ch in digits {
        match ch {
            b'0'..=b'9' => {
                count += 1;
                if count > 15 {
                    return None;
                }
                m = m * 10 + (ch - b'0') as u64;
                if let Some(f) = frac.as_mut() {
                    *f += 1;
                }
            }
            b'.' if frac.is_none() => frac = Some(0),
            _ => return None,
        }
    }
    if count == 0 {
        return None;
    }
    const POW10: [f64; 16] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15];
    let v = m as f64 / POW10[frac.unwrap_or(0) as usize];
    Some(if neg { -v } else { v })
}

#[cfg(test)]
mod fast_number_tests {
    use super::parse_number;

    #[test]
    fn fast_path_matches_the_full_parser() {
        let mut cases: Vec<String> = ["0", "-0", "+7", "007", ".5", "5.", "-.25", "123456789012345", "1234567890123456", "0.1", "0.3",
            "-99.99", "3.14159265358979", "1.", ".", "-", "+", "", "1.2.3", "1e3", "12a"].iter().map(|s| s.to_string()).collect();
        let mut x: u64 = 0x9e3779b97f4a7c15;
        for _ in 0..20_000 {
            x ^= x << 13; x ^= x >> 7; x ^= x << 17;
            let digits = (x % 15 + 1) as usize;
            let mut s: String = (0..digits).map(|i| char::from(b'0' + ((x >> (i * 4)) % 10) as u8)).collect();
            let point = (x >> 60) as usize % (digits + 1);
            if x & 1 == 0 { s.insert(point, '.'); }
            if x & 2 == 0 { s.insert(0, '-'); }
            cases.push(s);
        }
        for c in &cases {
            let full = if c.trim().is_empty() { None } else { c.parse::<f64>().ok() };
            let got = parse_number(c);
            assert_eq!(got.map(f64::to_bits), full.map(f64::to_bits), "{c}");
        }
    }
}
