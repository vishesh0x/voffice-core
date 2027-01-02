//! A web page with its pictures and other parts in one file (MHTML, "Single File Web Page"), written as a mail.

/// A web page that Word, Excel or a browser writes with all its parts into one file.
pub(crate) fn is_mail(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_lowercase();
    let first = head.trim_start().lines().next().unwrap_or_default();
    // Browsers write lines of a mail first: From, Subject, Date.
    let named = first.split_once(':').is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-'));
    named && head.contains("mime-version:") && head.contains("multipart/related") && head.contains("boundary")
}

pub(crate) struct Part {
    pub place: String,
    /// The name that "cid:" in an address points to.
    pub id: String,
    pub kind: String,
    pub data: Vec<u8>,
}

/// The name of a file without its folders, in small letters.
pub(crate) fn last(p: &str) -> String {
    p.replace('\\', "/").rsplit('/').next().unwrap_or_default().to_lowercase()
}

/// The value of a head line, with the lines that go on after it.
fn head_value(head: &str, name: &str) -> Option<String> {
    let mut lines = head.lines();
    while let Some(l) = lines.next() {
        if l.len() > name.len() && l.is_char_boundary(name.len()) && l[..name.len()].eq_ignore_ascii_case(name) && l.as_bytes()[name.len()] == b':' {
            let mut v = l[name.len() + 1..].trim().to_string();
            for more in lines.take_while(|l| l.starts_with([' ', '\t'])) {
                v.push(' ');
                v += more.trim();
            }
            return Some(v);
        }
    }
    None
}

fn quoted_printable(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'=' {
            let rest = &b[i + 1..];
            if rest.starts_with(b"\r\n") {
                i += 3;
                continue;
            }
            if rest.starts_with(b"\n") {
                i += 2;
                continue;
            }
            if let Some(v) = rest.get(..2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// The parts of a file that is written as a mail.
pub(crate) fn mail_parts(bytes: &[u8]) -> Option<Vec<Part>> {
    if !is_mail(bytes) {
        return None;
    }
    let find = |from: usize, what: &[u8]| bytes.get(from..)?.windows(what.len().max(1)).position(|w| w == what).map(|p| p + from);
    let head_end = |from: usize| match (find(from, b"\r\n\r\n"), find(from, b"\n\n")) {
        (Some(a), Some(b)) if b < a => Some((b, b + 2)),
        (Some(a), _) => Some((a, a + 4)),
        (None, b) => b.map(|b| (b, b + 2)),
    };
    let (end, _) = head_end(0)?;
    let head = String::from_utf8_lossy(&bytes[..end]);
    let kind = head_value(&head, "Content-Type")?;
    let at = kind.to_lowercase().find("boundary=")? + 9;
    let mark = kind.get(at..)?.trim();
    let mark = match mark.strip_prefix('"') {
        Some(m) => m.split('"').next()?,
        None => mark.split([';', ' ']).next()?,
    };
    let mark = format!("--{mark}");
    let mut parts = Vec::new();
    let mut pos = find(end, mark.as_bytes())?;
    while parts.len() < 5000 {
        let start = pos + mark.len();
        if bytes.get(start..start + 2) == Some(b"--") {
            break;
        }
        let next = find(start, mark.as_bytes()).unwrap_or(bytes.len());
        if let Some((h, data)) = head_end(start).filter(|h| h.1 <= next) {
            let head = String::from_utf8_lossy(&bytes[start..h]);
            let raw = &bytes[data..next];
            let how = head_value(&head, "Content-Transfer-Encoding").unwrap_or_default().to_lowercase();
            let data = match how.as_str() {
                "quoted-printable" => quoted_printable(raw),
                "base64" => crate::docs::html::base64_decode(&String::from_utf8_lossy(raw).split_whitespace().collect::<String>()).unwrap_or_default(),
                _ => raw.to_vec(),
            };
            parts.push(Part { place: head_value(&head, "Content-Location").unwrap_or_default(), id: head_value(&head, "Content-ID").unwrap_or_default().trim_matches(['<', '>']).to_string(), kind: head_value(&head, "Content-Type").unwrap_or_default().to_lowercase(), data });
        }
        if next >= bytes.len() {
            break;
        }
        pos = next;
    }
    Some(parts)
}
