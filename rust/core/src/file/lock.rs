//! The files that other programs put beside an open file, to say that they have it open.

/// A program that leaves such a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    LibreOffice,
    MicrosoftOffice,
}

/// The names to look for beside a file, the best one first.
pub fn names(file: &str) -> Vec<(String, Program)> {
    let mut out = vec![(format!(".~lock.{file}#"), Program::LibreOffice), (format!("~${file}"), Program::MicrosoftOffice)];
    // Word writes its two signs over the first letters of a longer name: over two of them from 8 letters on, over one at 7.
    let stem = file.rsplit_once('.').map_or(file, |s| s.0).chars().count();
    let over = match stem { 0..=6 => 0, 7 => 1, _ => 2 };
    if over > 0 {
        out.push((format!("~${}", file.chars().skip(over).collect::<String>()), Program::MicrosoftOffice));
    }
    out
}

/// Who has the file open, for a message: "LibreOffice (vishesh on desk)".
pub fn owner(program: Program, bytes: &[u8]) -> String {
    let (name, who) = match program {
        Program::LibreOffice => ("LibreOffice", libreoffice_user(&String::from_utf8_lossy(bytes))),
        Program::MicrosoftOffice => ("Microsoft Office", office_user(bytes)),
    };
    who.map_or_else(|| name.to_string(), |w| format!("{name} ({w})"))
}

/// `Name,user,host,day time,profile;` with `\\,` for a comma in a name. Older files have only `user,host,...`.
fn libreoffice_user(text: &str) -> Option<String> {
    let mut parts = vec![String::new()];
    let mut chars = text.trim().trim_end_matches(';').chars();
    while let Some(c) = chars.next() {
        match (c, parts.last_mut()) {
            (',', _) => parts.push(String::new()),
            ('\\', Some(p)) => p.extend(chars.next()),
            (c, Some(p)) => p.push(c),
            _ => {}
        }
    }
    let part = |i: usize| parts.get(i).map(|p| p.trim()).filter(|p| !p.is_empty());
    // The day is the fourth part in a new file and the third in an old one.
    let new = part(3).is_some_and(|d| d.contains(':') && d.starts_with(|c: char| c.is_ascii_digit()));
    let (user, host) = if new { (part(0).or(part(1)), part(2)) } else { (part(0), part(1)) };
    let user = user?;
    Some(host.filter(|h| *h != user).map_or_else(|| user.to_string(), |h| format!("{user} on {h}")))
}

/// The length of the name in one byte, and the name. A name with other letters than a to z is in the code page of that computer,
/// which nobody knows here, so it is left out.
fn office_user(b: &[u8]) -> Option<String> {
    let n = usize::from(*b.first()?);
    let name = b.get(1..1 + n).filter(|b| b.is_ascii()).map(|b| String::from_utf8_lossy(b).trim().to_string())?;
    (!name.is_empty() && !name.chars().any(char::is_control)).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libreoffice_says_who() {
        let who = |t: &str| owner(Program::LibreOffice, t.as_bytes());
        assert_eq!(who("Asha Rao,asha,desk,25.12.2026 07:00,file:///home/asha/.config;"), "LibreOffice (Asha Rao on desk)");
        assert_eq!(who(",asha,desk,25.12.2026 07:00,file:///x;"), "LibreOffice (asha on desk)");
        assert_eq!(who("Rao\\, Asha,asha,desk,25.12.2026 07:00,x;"), "LibreOffice (Rao, Asha on desk)");
        assert_eq!(who("asha,desk,25.12.2026 07:00,x;"), "LibreOffice (asha on desk)");
        assert_eq!(who(""), "LibreOffice");
    }

    #[test]
    fn office_says_who_and_shortens_the_name() {
        assert_eq!(names("Report 2026.docx").last().map(|n| n.0.as_str()), Some("~$port 2026.docx"));
        assert_eq!(names("a.docx").len(), 2);
        let mut b = vec![4];
        b.extend(b"Asha");
        b.resize(162, 0x20);
        assert_eq!(owner(Program::MicrosoftOffice, &b), "Microsoft Office (Asha)");
        assert_eq!(owner(Program::MicrosoftOffice, &[]), "Microsoft Office");
        assert_eq!(owner(Program::MicrosoftOffice, &[200, 1, 2]), "Microsoft Office");
    }
}
