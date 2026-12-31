//! Words, numbers and signs of a Basic text.

use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Token {
    /// A name or a word of the language, as it is written, and the sign for its type.
    Word(Rc<str>, char),
    /// A whole number and the sign for its type.
    Whole(i64, char),
    Real(f64, char),
    Text(Rc<str>),
    /// The text between # and #.
    Date(Rc<str>),
    /// The text between [ and ].
    Square(Rc<str>),
    Sign(&'static str),
    /// The end of a statement: a new line, or a colon.
    End,
    Colon,
}

pub(super) struct Lexed {
    pub tokens: Vec<Token>,
    /// The line of each token (the first line is 1), and whether a space stands before it.
    pub at: Vec<(u32, bool)>,
}

const SIGNS: [&str; 24] = ["<>", "><", "<=", "=<", ">=", "=>", ":=", "=", "<", ">", "+", "-", "*", "/", "\\", "^", "&", "(", ")", ",", ".", ";", "!", "#"];

/// Cuts a text into tokens. `Err`: the line, and what is wrong.
pub(super) fn lex(text: &str) -> Result<Lexed, (u32, String)> {
    let c: Vec<char> = text.chars().collect();
    let mut out = Lexed { tokens: Vec::with_capacity(c.len() / 4), at: Vec::new() };
    let (mut i, mut line, mut space) = (0, 1u32, true);
    let word = |c: char| c.is_alphanumeric() || c == '_';
    // Whether a token could end an expression: a dot after it is a member, not a number.
    while i < c.len() {
        let ch = c[i];
        let put = |out: &mut Lexed, t: Token, space: &mut bool| {
            out.tokens.push(t);
            out.at.push((line, std::mem::take(space)));
        };
        match ch {
            '\n' | '\u{2028}' => {
                put(&mut out, Token::End, &mut space);
                (i, line, space) = (i + 1, line + 1, true);
            }
            '\r' | ' ' | '\t' | '\u{a0}' | '\u{feff}' | '\0' | '\u{3000}' => (i, space) = (i + 1, true),
            // A line that goes on.
            '_' if (space || i > 0 && !word(c[i - 1])) && c[i + 1..].iter().find(|c| !matches!(c, ' ' | '\t' | '\r')).is_none_or(|c| *c == '\n') => {
                i += 1 + c[i + 1..].iter().position(|c| *c == '\n').map_or(c.len() - i - 1, |n| n + 1);
                line += 1;
            }
            '\'' => i = rest_of_line(&c, i, &mut line),
            '"' | '\u{201c}' | '\u{201d}' => {
                let quote = |c: char| matches!(c, '"' | '\u{201c}' | '\u{201d}') && (ch != '"' || c == '"');
                let mut s = String::new();
                i += 1;
                loop {
                    match c.get(i) {
                        Some(q) if quote(*q) && c.get(i + 1).is_some_and(|n| quote(*n)) => {
                            s.push('"');
                            i += 2;
                        }
                        Some(q) if quote(*q) => {
                            i += 1;
                            break;
                        }
                        None | Some('\n') => break,
                        Some(o) => {
                            s.push(*o);
                            i += 1;
                        }
                    }
                }
                put(&mut out, Token::Text(s.trim_end_matches('\r').into()), &mut space);
            }
            '[' => {
                let end = c[i..].iter().position(|c| matches!(c, ']' | '\n')).map(|n| i + n).filter(|n| c[*n] == ']').ok_or((line, "\"]\" is missing".to_string()))?;
                put(&mut out, Token::Square(c[i + 1..end].iter().collect::<String>().into()), &mut space);
                i = end + 1;
            }
            ':' if c.get(i + 1) != Some(&'=') => {
                put(&mut out, Token::Colon, &mut space);
                (i, space) = (i + 1, true);
            }
            '&' if matches!(c.get(i + 1), Some('H' | 'h' | 'O' | 'o')) && c.get(i + 2).is_some_and(|d| d.is_ascii_hexdigit()) => {
                let hex = matches!(c[i + 1], 'H' | 'h');
                let end = i + 2 + c[i + 2..].iter().take_while(|d| if hex { d.is_ascii_hexdigit() } else { ('0'..='7').contains(*d) }).count();
                let digits: String = c[i + 2..end].iter().collect();
                let v = i64::from_str_radix(&digits, if hex { 16 } else { 8 }).or_else(|_| u64::from_str_radix(&digits, if hex { 16 } else { 8 }).map(|v| v as i64)).map_err(|_| (line, "This number is too large".to_string()))?;
                i = end;
                let sign = match c.get(i) {
                    Some(s @ ('&' | '%' | '^')) => {
                        i += 1;
                        *s
                    }
                    _ => ' ',
                };
                // Numbers of 16 and of 32 bits have a sign: &HFFFF is -1, &HFFFF& is 65535.
                let v = if sign != '&' && sign != '^' && v <= 0xFFFF { i64::from(v as u16 as i16) } else if sign != '^' && v <= 0xFFFF_FFFF { i64::from(v as u32 as i32) } else { v };
                put(&mut out, Token::Whole(v, sign), &mut space);
            }
            _ if ch.is_ascii_digit() || ch == '.' && c.get(i + 1).is_some_and(char::is_ascii_digit) && (space || !after_value(out.tokens.last())) => {
                let start = i;
                while c.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
                let mut real = false;
                if c.get(i) == Some(&'.') && !(c.get(i + 1).is_some_and(|n| word(*n) && !n.is_ascii_digit() && !matches!(n, 'e' | 'E' | 'd' | 'D'))) {
                    real = true;
                    i += 1;
                    while c.get(i).is_some_and(char::is_ascii_digit) {
                        i += 1;
                    }
                }
                let mut t: String = c[start..i].iter().collect();
                if matches!(c.get(i), Some('e' | 'E' | 'd' | 'D')) {
                    let sign = usize::from(matches!(c.get(i + 1), Some('+' | '-')));
                    if c.get(i + 1 + sign).is_some_and(char::is_ascii_digit) {
                        let end = i + 1 + sign + c[i + 1 + sign..].iter().take_while(|d| d.is_ascii_digit()).count();
                        t.push('e');
                        t.extend(&c[i + 1..end]);
                        (i, real) = (end, true);
                    }
                }
                let sign = match c.get(i) {
                    Some(s @ ('%' | '!' | '#' | '@')) => *s,
                    // "2^31" is a power, not a number of the kind LongLong.
                    Some('^') if !c[i + 1..].iter().find(|c| **c != ' ').is_some_and(|n| word(*n) || matches!(n, '(' | '-' | '+' | '.' | '&')) => '^',
                    Some('&') if !c.get(i + 1).is_some_and(|n| word(*n) || *n == '"') => '&',
                    _ => ' ',
                };
                i += usize::from(sign != ' ');
                let whole = t.parse::<i64>().ok().filter(|v| !real && !matches!(sign, '!' | '#' | '@') && (sign == '^' || *v <= i64::from(i32::MAX)));
                match whole {
                    Some(v) => put(&mut out, Token::Whole(v, sign), &mut space),
                    None => put(&mut out, Token::Real(t.parse().unwrap_or(0.0), sign), &mut space),
                }
            }
            '#' if date_end(&c, i).is_some() && (space || !after_value(out.tokens.last())) => {
                let end = date_end(&c, i).unwrap_or(i);
                put(&mut out, Token::Date(c[i + 1..end].iter().collect::<String>().into()), &mut space);
                i = end + 1;
            }
            _ if ch.is_alphabetic() || ch == '_' => {
                let start = i;
                while c.get(i).is_some_and(|c| word(*c)) {
                    i += 1;
                }
                let w: String = c[start..i].iter().collect();
                let first = matches!(out.tokens.last(), None | Some(Token::End | Token::Colon)) || matches!(out.tokens.last(), Some(Token::Word(w, _)) if w.eq_ignore_ascii_case("then") || w.eq_ignore_ascii_case("else"));
                // LibreOffice also takes a comment after a statement on the same line.
                let after = space && matches!(c.get(i), None | Some(' ' | '\t' | '\r' | '\n')) && !matches!(c[i..].iter().find(|c| **c != ' '), Some('=' | ','));
                if w.eq_ignore_ascii_case("rem") && (first || after) {
                    i = rest_of_line(&c, i, &mut line);
                    continue;
                }
                let next = c.get(i + 1).copied().unwrap_or('\n');
                let sign = match c.get(i) {
                    Some(s @ ('%' | '$')) => *s,
                    Some(s @ ('@' | '#' | '^')) if !word(next) && next != '"' => *s,
                    Some('!') if !word(next) && next != '[' => '!',
                    Some('&') => {
                        // "a & b" joins; "a& = 5" names the type.
                        let after = c[i + 1..].iter().position(|c| *c != ' ').map_or(&[][..], |n| &c[i + 1 + n..]);
                        let joins = after.first().is_some_and(|n| word(*n) || matches!(n, '"' | '(' | '.' | '&' | '-' | '[' | '_' | '#')) && !["as ", "to ", "then", "and ", "or ", "mod ", "step", "xor ", "is "].iter().any(|k| starts(after, k));
                        if joins { ' ' } else { '&' }
                    }
                    _ => ' ',
                };
                i += usize::from(sign != ' ');
                put(&mut out, Token::Word(w.into(), sign), &mut space);
            }
            _ => {
                let sign = SIGNS.iter().find(|s| starts(&c[i..], s)).ok_or_else(|| (line, format!("\"{ch}\" has no meaning here")))?;
                i += sign.len();
                put(&mut out, Token::Sign(match *sign { "><" => "<>", "=<" => "<=", "=>" => ">=", s => s }), &mut space);
            }
        }
    }
    out.tokens.push(Token::End);
    out.at.push((line, true));
    Ok(out)
}

fn starts(c: &[char], w: &str) -> bool {
    let mut c = c.iter();
    w.chars().all(|w| c.next().is_some_and(|c| c.eq_ignore_ascii_case(&w)))
}

fn after_value(t: Option<&Token>) -> bool {
    matches!(t, Some(Token::Sign(")") | Token::Word(..) | Token::Square(_) | Token::Text(_)))
}

/// The end of a date between two signs on one line. The first one must not be the number of a file ("Print #1").
fn date_end(c: &[char], i: usize) -> Option<usize> {
    let n = c[i + 1..].iter().take(40).position(|c| *c == '#')?;
    let t: String = c[i + 1..i + 1 + n].iter().collect();
    (n > 2 && !t.contains(['\n', '"', ',', '(']) && t.contains(['/', '-', ':', ' '])).then_some(i + 1 + n)
}

/// The end of a comment, which can go on in the next line.
fn rest_of_line(c: &[char], mut i: usize, line: &mut u32) -> usize {
    while i < c.len() && c[i] != '\n' {
        let goes_on = c[i] == '_' && matches!(c[i - 1], ' ' | '\t') && c[i + 1..].iter().find(|c| !matches!(c, '\r' | ' ')) == Some(&'\n');
        i += 1;
        if goes_on {
            while c[i] != '\n' {
                i += 1;
            }
            i += 1;
            *line += 1;
        }
    }
    i
}
