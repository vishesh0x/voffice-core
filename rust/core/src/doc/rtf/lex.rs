//! The pieces of an RTF file: braces, control words with their number, single signs, bytes and binary data.

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Tok<'a> {
    Open,
    Close,
    /// `\word`, with its number where it has one.
    Word(&'a str, Option<i32>),
    /// A backslash with one sign that is no letter, such as `\~` or `\*`. A line end after a backslash is `\n`.
    Sign(u8),
    /// `\'hh`.
    Hex(u8),
    /// Bytes as they stand in the file, without line ends.
    Text(&'a [u8]),
    /// The data of `\binN`.
    Bin(&'a [u8]),
}

pub(super) struct Lex<'a> {
    src: &'a [u8],
    at: usize,
}

impl<'a> Lex<'a> {
    pub(super) fn new(src: &'a [u8]) -> Lex<'a> {
        Lex { src, at: 0 }
    }

    /// The second byte of a two-byte character where it is one of the signs of the format. `ok` says whether the two make a
    /// character; `\'` after the first byte is the usual way to write the second one.
    pub(super) fn second_byte(&mut self, ok: impl Fn(u8) -> bool) -> Option<u8> {
        let b = self.peek(0);
        let take = matches!(b, b'{' | b'}' | b'\\') && self.peek(1) != b'\'' && ok(b);
        self.at += usize::from(take);
        take.then_some(b)
    }

    fn peek(&self, k: usize) -> u8 {
        self.src.get(self.at + k).copied().unwrap_or(0)
    }

    fn while_(&mut self, f: impl Fn(u8) -> bool) -> &'a [u8] {
        let rest = self.src.get(self.at..).unwrap_or(&[]);
        let n = rest.iter().position(|&b| !f(b)).unwrap_or(rest.len());
        self.at += n;
        rest.get(..n).unwrap_or(&[])
    }

    fn escaped(&mut self) -> Option<Tok<'a>> {
        let c = *self.src.get(self.at)?;
        if c == b'\'' {
            self.at += 1;
            let hex = |b: u8| (b as char).to_digit(16);
            let (a, b) = (hex(self.peek(0)), hex(self.peek(1)));
            return match (a, b) {
                (Some(a), Some(b)) => {
                    self.at += 2;
                    Some(Tok::Hex((a * 16 + b) as u8))
                }
                // Not a byte: its two characters are left out.
                _ => {
                    for _ in 0..2 {
                        if !matches!(self.peek(0), 0 | b'\\' | b'{' | b'}' | b'\r' | b'\n') {
                            self.at += 1;
                        }
                    }
                    Some(Tok::Sign(b'\''))
                }
            };
        }
        if !c.is_ascii_alphabetic() {
            self.at += 1;
            if c == b'\r' && self.peek(0) == b'\n' {
                self.at += 1;
            }
            return Some(Tok::Sign(if c == b'\r' { b'\n' } else { c }));
        }
        let word = std::str::from_utf8(self.while_(|b| b.is_ascii_alphabetic())).unwrap_or("");
        let minus = self.peek(0) == b'-' && self.peek(1).is_ascii_digit();
        if minus {
            self.at += 1;
        }
        // A number too large for 32 bits is held at the largest one: the file is still a document.
        let digits = self.while_(|b| b.is_ascii_digit());
        let num = (!digits.is_empty()).then(|| {
            let v = digits.iter().fold(0i64, |v, d| (v * 10 + i64::from(d - b'0')).min(i64::from(i32::MAX))) as i32;
            if minus { -v } else { v }
        });
        if self.peek(0) == b' ' {
            self.at += 1;
        }
        if word == "bin" {
            let from = self.at.min(self.src.len());
            let to = from.saturating_add(num.unwrap_or(0).max(0) as usize).min(self.src.len());
            self.at = to;
            return Some(Tok::Bin(&self.src[from..to]));
        }
        Some(Tok::Word(word, num))
    }
}

impl<'a> Iterator for Lex<'a> {
    type Item = Tok<'a>;

    fn next(&mut self) -> Option<Tok<'a>> {
        self.while_(|b| matches!(b, b'\r' | b'\n' | 0));
        let c = *self.src.get(self.at)?;
        match c {
            b'{' | b'}' => {
                self.at += 1;
                Some(if c == b'{' { Tok::Open } else { Tok::Close })
            }
            b'\\' => {
                self.at += 1;
                self.escaped()
            }
            _ => Some(Tok::Text(self.while_(|b| !matches!(b, b'{' | b'}' | b'\\' | b'\r' | b'\n' | 0)))),
        }
    }
}
