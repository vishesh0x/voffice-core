//! Small helpers that copy how Kotlin / Java print numbers and treat whitespace, so the ported codecs write the same bytes.

/// `Char.isWhitespace()` in Kotlin: Unicode white space plus the four ASCII separators U+001C..U+001F.
pub fn ws(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `String.trim()` in Kotlin.
pub fn trim(s: &str) -> &str {
    s.trim_matches(ws)
}

/// `String.isBlank()` in Kotlin.
pub fn blank(s: &str) -> bool {
    s.chars().all(ws)
}

/// `Math.round(float)`: half up, NaN gives 0, saturating.
pub fn round(v: f32) -> i32 {
    if v.is_nan() {
        return 0;
    }
    ((v as f64) + 0.5).floor() as i32
}

/// The shortest decimal digits of `v` and the power of ten of the first digit ("1.25" -> ("125", 0)).
fn shortest(v: f64) -> (Vec<u8>, i32) {
    let s = format!("{:e}", v.abs());
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let digits: Vec<u8> = mant.bytes().filter(|b| b.is_ascii_digit()).collect();
    (digits, exp.parse().unwrap_or(0))
}

/// `"%.Nf".format(Locale.ROOT, v)`: Java rounds the shortest decimal form of the value half up.
pub fn fixed(v: f64, prec: usize) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let (digits, exp) = shortest(v);
    // Digits before the point: exp + 1 (may be <= 0). Build a fixed digit string with `prec` decimals, rounding half up.
    let int_len = exp + 1;
    let keep = int_len + prec as i32; // number of digits to keep from the start of `digits`
    let mut out: Vec<u8> = Vec::new();
    let carry;
    if keep <= 0 {
        // Everything is below the last kept place; round on the first digit when it sits right after it.
        carry = keep == 0 && digits.first().map_or(false, |&d| d >= b'5');
    } else {
        for i in 0..keep as usize {
            out.push(*digits.get(i).unwrap_or(&b'0'));
        }
        carry = digits.get(keep as usize).map_or(false, |&d| d >= b'5');
    }
    // `out` holds `keep.max(0)` digits; place the point `prec` digits from the end.
    let mut num: Vec<u8> = if keep <= 0 { vec![b'0'; prec + 1] } else { out };
    if num.len() < prec + 1 {
        let mut pad = vec![b'0'; prec + 1 - num.len()];
        pad.extend_from_slice(&num);
        num = pad;
    }
    if carry {
        let mut i = num.len();
        loop {
            if i == 0 {
                num.insert(0, b'1');
                break;
            }
            i -= 1;
            if num[i] == b'9' {
                num[i] = b'0';
            } else {
                num[i] += 1;
                break;
            }
        }
    }
    let split = num.len() - prec;
    let mut s = String::new();
    if v.is_sign_negative() {
        s.push('-');
    }
    s.push_str(&String::from_utf8_lossy(&num[..split]));
    if prec > 0 {
        s.push('.');
        s.push_str(&String::from_utf8_lossy(&num[split..]));
    }
    s
}

/// `Float.toString()` (and Kotlin's string template of a Float).
pub fn float(v: f32) -> String {
    java_string(v as f64, format!("{:e}", v.abs()))
}

/// `Double.toString()`.
pub fn double(v: f64) -> String {
    java_string(v, format!("{:e}", v.abs()))
}

fn java_string(v: f64, sci: String) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let neg = v.is_sign_negative();
    if v == 0.0 {
        return if neg { "-0.0".into() } else { "0.0".into() };
    }
    let (mant, exp) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    let a = v.abs();
    if (1e-3..1e7).contains(&a) {
        if exp >= 0 {
            let int_len = (exp + 1) as usize;
            if digits.len() <= int_len {
                s.push_str(&digits);
                s.push_str(&"0".repeat(int_len - digits.len()));
                s.push_str(".0");
            } else {
                s.push_str(&digits[..int_len]);
                s.push('.');
                s.push_str(&digits[int_len..]);
            }
        } else {
            s.push_str("0.");
            s.push_str(&"0".repeat((-exp - 1) as usize));
            s.push_str(&digits);
        }
    } else {
        s.push_str(&digits[..1]);
        s.push('.');
        s.push_str(if digits.len() > 1 { &digits[1..] } else { "0" });
        s.push('E');
        s.push_str(&exp.to_string());
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_like_java() {
        assert_eq!(fixed(0.125, 2), "0.13");
        assert_eq!(fixed(11.0, 2), "11.00");
        assert_eq!(fixed(0.1f32 as f64, 2), "0.10");
        assert_eq!(fixed(99.995, 2), "100.00");
        assert_eq!(fixed(0.004, 2), "0.00");
        assert_eq!(fixed(0.005, 2), "0.01");
        assert_eq!(fixed(-1.5, 2), "-1.50");
        assert_eq!(fixed(595.3f32 as f64, 2), "595.30");
        assert_eq!(fixed(0.5, 0), "1");
        assert_eq!(float(11.0), "11.0");
        assert_eq!(float(1.08), "1.08");
        assert_eq!(float(0.0001), "1.0E-4");
        assert_eq!(float(12345678.0), "1.2345678E7");
        assert_eq!(float(-0.5), "-0.5");
        assert_eq!(double(100.0), "100.0");
        assert_eq!(round(2.5), 3);
        assert_eq!(round(-2.5), -2);
        assert_eq!(round(0.49999997), 0);
    }
}
