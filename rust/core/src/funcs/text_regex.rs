//! A small backtracking regular expression engine for REGEXTEST, REGEXEXTRACT and REGEXREPLACE (the crate keeps its
//! dependencies small, so there is no `regex` crate). It covers the common PCRE syntax that Excel accepts: literals and escapes,
//! `.`, classes `[a-z]` `[^...]` with `\d \w \s` and POSIX names, anchors `^ $ \A \z \Z \b \B`, groups `( )`, `(?: )`,
//! named groups `(?<name> )`, look-around `(?= ) (?! ) (?<= ) (?<! )`, back references `\1` `\k<name>`, alternation `|`,
//! quantifiers `* + ? {m} {m,} {m,n}` (greedy, lazy with `?`, possessive `+` is read as greedy) and the inline flags
//! `(?i) (?m) (?s) (?x)`. Positions are char indices into the subject.

/// Matching gives up (an error) after this many steps, so that a pattern with catastrophic backtracking cannot hang the sheet.
const MAX_STEPS: u64 = 5_000_000;
/// And when the backtrack stack (on the heap) holds more entries than this.
const MAX_BACKTRACK: usize = 4_000_000;
/// A pattern may not compile to more instructions than this ({m,n} copies its atom).
const MAX_PROGRAM: usize = 200_000;
/// A slot that holds no position.
const NONE: usize = usize::MAX;

#[derive(Debug, Clone)]
enum Item {
    Ch(char),
    Range(char, char),
    /// \d (false) or \D (true), and so on.
    Digit(bool),
    Word(bool),
    Space(bool),
    Posix(&'static str, bool),
}

#[derive(Debug, Clone)]
enum Node {
    Char(char, bool),
    /// `.`; true when it also matches a line break (the s flag).
    Any(bool),
    Class(Vec<Item>, bool, bool),
    /// ^ and $ (true: multi-line).
    Start(bool),
    End(bool),
    StrStart,
    StrEnd,
    /// \Z: the end or before a final line break.
    StrEndNl,
    WordB(bool),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Group(Box<Node>, Option<usize>),
    Repeat(Box<Node>, u32, u32, bool),
    BackRef(usize, bool),
    Look(Box<Node>, bool, bool),
}

/// A compiled pattern.
pub(crate) struct Regex {
    /// Program 0 is the pattern; the others are the bodies of look-arounds.
    progs: Vec<Vec<Inst>>,
    groups: usize,
    names: Vec<(String, usize)>,
    anchored: bool,
    /// Two slots per group (start, end), then one per loop for the empty-pass check.
    slots: usize,
}

#[derive(Clone, Copy)]
struct Flags {
    i: bool,
    m: bool,
    s: bool,
    x: bool,
}

struct Comp {
    p: Vec<char>,
    i: usize,
    groups: usize,
    names: Vec<(String, usize)>,
}

type CR<T> = Result<T, ()>;

impl Comp {
    fn peek(&self) -> Option<char> {
        self.p.get(self.i).copied()
    }
    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn alt(&mut self, f: &mut Flags) -> CR<Node> {
        let mut alts = vec![self.seq(f)?];
        while self.eat('|') {
            alts.push(self.seq(f)?);
        }
        Ok(if alts.len() == 1 { alts.remove(0) } else { Node::Alt(alts) })
    }

    fn seq(&mut self, f: &mut Flags) -> CR<Node> {
        let mut out = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            if f.x && c.is_whitespace() {
                self.i += 1;
                continue;
            }
            if f.x && c == '#' {
                while self.peek().is_some_and(|c| c != '\n') {
                    self.i += 1;
                }
                continue;
            }
            let Some(atom) = self.atom(f)? else { continue };
            let atom = self.quant(atom)?;
            out.push(atom);
        }
        Ok(if out.len() == 1 { out.remove(0) } else { Node::Seq(out) })
    }

    fn number(&mut self) -> Option<u32> {
        let st = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        if st == self.i {
            return None;
        }
        self.p[st..self.i].iter().collect::<String>().parse().ok()
    }

    fn quant(&mut self, atom: Node) -> CR<Node> {
        let (min, max) = match self.peek() {
            Some('*') => (0, u32::MAX),
            Some('+') => (1, u32::MAX),
            Some('?') => (0, 1),
            Some('{') => {
                let save = self.i;
                self.i += 1;
                let lo = self.number();
                let r = if self.eat('}') {
                    lo.map(|n| (n, n))
                } else if self.eat(',') {
                    let hi = self.number();
                    if self.eat('}') {
                        match (lo, hi) {
                            (Some(a), Some(b)) => Some((a, b)),
                            (Some(a), None) => Some((a, u32::MAX)),
                            (None, Some(b)) => Some((0, b)),
                            _ => None,
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                match r {
                    Some((a, b)) if a <= b => {
                        self.i -= 1; // back on '}' so the common step below eats it
                        (a, b)
                    }
                    Some(_) => return Err(()),
                    None => {
                        // Not a quantifier: a literal '{'.
                        self.i = save;
                        return Ok(atom);
                    }
                }
            }
            _ => return Ok(atom),
        };
        self.i += 1;
        if matches!(atom, Node::Start(_) | Node::End(_) | Node::StrStart | Node::StrEnd | Node::StrEndNl | Node::WordB(_)) {
            return Ok(atom);
        }
        if matches!(atom, Node::Repeat(..)) {
            return Err(()); // a** is an error in PCRE
        }
        let greedy = if self.eat('?') {
            false
        } else {
            self.eat('+');
            true
        };
        Ok(Node::Repeat(Box::new(atom), min, max, greedy))
    }

    fn hex(&mut self, n: usize) -> CR<char> {
        let st = self.i;
        let s: String = self.p.get(st..st + n).ok_or(())?.iter().collect();
        self.i += n;
        char::from_u32(u32::from_str_radix(&s, 16).map_err(|_| ())?).ok_or(())
    }

    /// An escape after '\'; Err for a broken one. Returns a node (outside classes).
    fn escape_char(&mut self) -> CR<char> {
        let c = self.peek().ok_or(())?;
        self.i += 1;
        Ok(match c {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'f' => '\u{c}',
            'v' => '\u{b}',
            'e' => '\u{1b}',
            'a' => '\u{7}',
            '0' => '\0',
            'x' => {
                if self.eat('{') {
                    let st = self.i;
                    while self.peek().is_some_and(|c| c != '}') {
                        self.i += 1;
                    }
                    let s: String = self.p[st..self.i].iter().collect();
                    self.eat('}');
                    char::from_u32(u32::from_str_radix(&s, 16).map_err(|_| ())?).ok_or(())?
                } else {
                    self.hex(2)?
                }
            }
            'u' => self.hex(4)?,
            c if c.is_ascii_alphanumeric() => return Err(()),
            c => c,
        })
    }

    fn class_escape(&mut self) -> Option<Item> {
        let c = self.peek()?;
        let it = match c {
            'd' => Item::Digit(false),
            'D' => Item::Digit(true),
            'w' => Item::Word(false),
            'W' => Item::Word(true),
            's' => Item::Space(false),
            'S' => Item::Space(true),
            _ => return None,
        };
        self.i += 1;
        Some(it)
    }

    fn atom(&mut self, f: &mut Flags) -> CR<Option<Node>> {
        let c = self.peek().ok_or(())?;
        self.i += 1;
        Ok(Some(match c {
            '.' => Node::Any(f.s),
            '^' => Node::Start(f.m),
            '$' => Node::End(f.m),
            '[' => self.class(f)?,
            '(' => return self.group(f),
            '*' | '+' | '?' => return Err(()),
            '\\' => {
                if let Some(it) = self.class_escape() {
                    return Ok(Some(Node::Class(vec![it], false, f.i)));
                }
                match self.peek().ok_or(())? {
                    'b' => {
                        self.i += 1;
                        Node::WordB(false)
                    }
                    'B' => {
                        self.i += 1;
                        Node::WordB(true)
                    }
                    'A' => {
                        self.i += 1;
                        Node::StrStart
                    }
                    'z' => {
                        self.i += 1;
                        Node::StrEnd
                    }
                    'Z' => {
                        self.i += 1;
                        Node::StrEndNl
                    }
                    'k' => {
                        self.i += 1;
                        let close = match self.peek() {
                            Some('<') => '>',
                            Some('{') => '}',
                            Some('\'') => '\'',
                            _ => return Err(()),
                        };
                        self.i += 1;
                        let st = self.i;
                        while self.peek().is_some_and(|c| c != close) {
                            self.i += 1;
                        }
                        let name: String = self.p[st..self.i].iter().collect();
                        if !self.eat(close) {
                            return Err(());
                        }
                        let k = self.names.iter().find(|(n, _)| *n == name).map(|(_, k)| *k).ok_or(())?;
                        Node::BackRef(k, f.i)
                    }
                    d @ '1'..='9' => {
                        self.i += 1;
                        let mut n = d as usize - '0' as usize;
                        if let Some(d2) = self.peek().filter(|c| c.is_ascii_digit()) {
                            let n2 = n * 10 + (d2 as usize - '0' as usize);
                            if n2 <= self.groups {
                                n = n2;
                                self.i += 1;
                            }
                        }
                        Node::BackRef(n, f.i)
                    }
                    _ => Node::Char(self.escape_char()?, f.i),
                }
            }
            c => Node::Char(c, f.i),
        }))
    }

    fn group(&mut self, f: &mut Flags) -> CR<Option<Node>> {
        let mut inner_flags = *f;
        let mut cap = None;
        let mut look: Option<(bool, bool)> = None;
        if self.eat('?') {
            match self.peek().ok_or(())? {
                ':' => self.i += 1,
                '=' => {
                    self.i += 1;
                    look = Some((true, false));
                }
                '!' => {
                    self.i += 1;
                    look = Some((true, true));
                }
                '<' if matches!(self.p.get(self.i + 1), Some('=') | Some('!')) => {
                    look = Some((false, self.p[self.i + 1] == '!'));
                    self.i += 2;
                }
                '<' | 'P' | '\'' => {
                    if self.peek() == Some('P') {
                        self.i += 1;
                    }
                    let close = if self.eat('\'') {
                        '\''
                    } else if self.eat('<') {
                        '>'
                    } else {
                        return Err(());
                    };
                    let st = self.i;
                    while self.peek().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        self.i += 1;
                    }
                    let name: String = self.p[st..self.i].iter().collect();
                    if name.is_empty() || !self.eat(close) {
                        return Err(());
                    }
                    self.groups += 1;
                    self.names.push((name, self.groups));
                    cap = Some(self.groups);
                }
                _ => {
                    // Inline flags: (?i) for the rest of the group, (?i:...) for the group, (?-i) to turn off.
                    let mut on = true;
                    let mut fl = *f;
                    loop {
                        match self.peek().ok_or(())? {
                            '-' => on = false,
                            'i' => fl.i = on,
                            'm' => fl.m = on,
                            's' => fl.s = on,
                            'x' => fl.x = on,
                            ')' => {
                                self.i += 1;
                                *f = fl;
                                return Ok(None);
                            }
                            ':' => {
                                self.i += 1;
                                inner_flags = fl;
                                break;
                            }
                            _ => return Err(()),
                        }
                        self.i += 1;
                    }
                }
            }
        } else {
            self.groups += 1;
            cap = Some(self.groups);
        }
        let inner = self.alt(&mut inner_flags)?;
        if !self.eat(')') {
            return Err(());
        }
        Ok(Some(match look {
            Some((ahead, neg)) => Node::Look(Box::new(inner), ahead, neg),
            None => Node::Group(Box::new(inner), cap),
        }))
    }

    fn class(&mut self, f: &Flags) -> CR<Node> {
        let neg = self.eat('^');
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let c = self.peek().ok_or(())?;
            if c == ']' && !first {
                self.i += 1;
                break;
            }
            first = false;
            self.i += 1;
            let lo = match c {
                '[' if self.peek() == Some(':') => {
                    let st = self.i + 1;
                    let mut j = st;
                    while j < self.p.len() && self.p[j] != ':' {
                        j += 1;
                    }
                    if self.p.get(j + 1) != Some(&']') {
                        return Err(());
                    }
                    let mut name: String = self.p[st..j].iter().collect();
                    let negp = name.starts_with('^');
                    if negp {
                        name.remove(0);
                    }
                    const NAMES: [&str; 12] =
                        ["alpha", "digit", "alnum", "upper", "lower", "space", "punct", "word", "xdigit", "blank", "cntrl", "print"];
                    let n = NAMES.iter().find(|x| **x == name).ok_or(())?;
                    items.push(Item::Posix(n, negp));
                    self.i = j + 2;
                    continue;
                }
                '\\' => {
                    if let Some(it) = self.class_escape() {
                        items.push(it);
                        continue;
                    }
                    if self.peek() == Some('b') {
                        self.i += 1;
                        '\u{8}'
                    } else {
                        self.escape_char()?
                    }
                }
                c => c,
            };
            if self.peek() == Some('-') && self.p.get(self.i + 1).is_some_and(|c| *c != ']') {
                self.i += 1;
                let hc = self.peek().ok_or(())?;
                self.i += 1;
                let hi = if hc == '\\' { self.escape_char()? } else { hc };
                if hi < lo {
                    return Err(());
                }
                items.push(Item::Range(lo, hi));
            } else {
                items.push(Item::Ch(lo));
            }
        }
        Ok(Node::Class(items, neg, f.i))
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn fold(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

fn item_has(it: &Item, c: char, icase: bool) -> bool {
    match it {
        Item::Ch(x) => *x == c || (icase && fold(*x) == fold(c)),
        Item::Range(a, b) => {
            (*a..=*b).contains(&c)
                || (icase && {
                    let l = fold(c);
                    let u = c.to_uppercase().next().unwrap_or(c);
                    (*a..=*b).contains(&l) || (*a..=*b).contains(&u)
                })
        }
        Item::Digit(n) => c.is_ascii_digit() != *n,
        Item::Word(n) => is_word(c) != *n,
        Item::Space(n) => c.is_whitespace() != *n,
        Item::Posix(name, n) => {
            let r = match *name {
                "alpha" => c.is_alphabetic(),
                "digit" => c.is_ascii_digit(),
                "alnum" => c.is_alphanumeric(),
                "upper" => c.is_uppercase() || (icase && c.is_lowercase()),
                "lower" => c.is_lowercase() || (icase && c.is_uppercase()),
                "space" => c.is_whitespace(),
                "punct" => c.is_ascii_punctuation(),
                "word" => is_word(c),
                "xdigit" => c.is_ascii_hexdigit(),
                "blank" => c == ' ' || c == '\t',
                "cntrl" => c.is_control(),
                _ => !c.is_control(),
            };
            r != *n
        }
    }
}

/// One instruction of the backtracking machine.
#[derive(Debug, Clone)]
enum Inst {
    /// A node that matches one char (Char, Any or Class).
    One(Node),
    /// A zero-width node (Start, End, StrStart, StrEnd, StrEndNl, WordB).
    Assert(Node),
    /// Try the first target, and on failure the second.
    Split(usize, usize),
    Jmp(usize),
    /// Keep the position in a slot (a group bound, or the start of a loop pass).
    Save(usize),
    /// Fail when a loop pass matched nothing (the slot holds where the pass started).
    NotEmpty(usize),
    BackRef(usize, bool),
    /// Look-around: program, ahead, negative.
    Look(usize, bool, bool),
    Match,
}

struct Build {
    progs: Vec<Vec<Inst>>,
    slots: usize,
    size: usize,
}

impl Build {
    fn emit(&mut self, prog: &mut Vec<Inst>, n: &Node) -> CR<()> {
        self.size += 1;
        if self.size > MAX_PROGRAM {
            return Err(());
        }
        match n {
            Node::Char(..) | Node::Any(_) | Node::Class(..) => prog.push(Inst::One(n.clone())),
            Node::Start(_) | Node::End(_) | Node::StrStart | Node::StrEnd | Node::StrEndNl | Node::WordB(_) => {
                prog.push(Inst::Assert(n.clone()))
            }
            Node::Seq(v) => {
                for x in v {
                    self.emit(prog, x)?;
                }
            }
            Node::Alt(v) => {
                let mut jumps = Vec::new();
                for (k, x) in v.iter().enumerate() {
                    if k + 1 < v.len() {
                        let split = prog.len();
                        prog.push(Inst::Split(split + 1, 0));
                        self.emit(prog, x)?;
                        jumps.push(prog.len());
                        prog.push(Inst::Jmp(0));
                        let next = prog.len();
                        prog[split] = Inst::Split(split + 1, next);
                    } else {
                        self.emit(prog, x)?;
                    }
                }
                let end = prog.len();
                for j in jumps {
                    prog[j] = Inst::Jmp(end);
                }
            }
            Node::Group(inner, cap) => match cap {
                Some(g) => {
                    prog.push(Inst::Save(2 * g));
                    self.emit(prog, inner)?;
                    prog.push(Inst::Save(2 * g + 1));
                }
                None => self.emit(prog, inner)?,
            },
            Node::Repeat(inner, min, max, greedy) => {
                let split = |a: usize, b: usize| if *greedy { Inst::Split(a, b) } else { Inst::Split(b, a) };
                for _ in 0..*min {
                    self.emit(prog, inner)?;
                }
                if *max == u32::MAX {
                    // L: split body, out; body: [save] inner [not-empty]; jmp L; out:
                    let one = matches!(**inner, Node::Char(..) | Node::Any(_) | Node::Class(..));
                    let top = prog.len();
                    prog.push(Inst::Jmp(0));
                    let slot = self.slots;
                    if !one {
                        self.slots += 1;
                        prog.push(Inst::Save(slot));
                    }
                    self.emit(prog, inner)?;
                    if !one {
                        prog.push(Inst::NotEmpty(slot));
                    }
                    prog.push(Inst::Jmp(top));
                    let out = prog.len();
                    prog[top] = split(top + 1, out);
                } else {
                    // Each optional pass: split pass, out.
                    let mut holes = Vec::new();
                    for _ in *min..*max {
                        holes.push(prog.len());
                        prog.push(Inst::Jmp(0));
                        self.emit(prog, inner)?;
                        if self.size > MAX_PROGRAM {
                            return Err(());
                        }
                    }
                    let out = prog.len();
                    for h in holes {
                        prog[h] = split(h + 1, out);
                    }
                }
            }
            Node::BackRef(g, ic) => prog.push(Inst::BackRef(*g, *ic)),
            Node::Look(inner, ahead, neg) => {
                let mut sub = Vec::new();
                self.emit(&mut sub, inner)?;
                sub.push(Inst::Match);
                self.progs.push(sub);
                prog.push(Inst::Look(self.progs.len() - 1, *ahead, *neg));
            }
        }
        self.size = self.size.max(prog.len());
        Ok(())
    }
}

impl Regex {
    /// Compiles `pattern`; None when it is not a valid pattern. `icase` makes the whole pattern case-insensitive.
    pub(crate) fn new(pattern: &str, icase: bool) -> Option<Regex> {
        let mut c = Comp { p: pattern.chars().collect(), i: 0, groups: 0, names: Vec::new() };
        let mut f = Flags { i: icase, m: false, s: false, x: false };
        let root = c.alt(&mut f).ok()?;
        if c.i != c.p.len() {
            return None; // an unmatched ')'
        }
        let anchored = match &root {
            Node::Start(false) | Node::StrStart => true,
            Node::Seq(v) => matches!(v.first(), Some(Node::Start(false)) | Some(Node::StrStart)),
            _ => false,
        };
        if Self::bad_refs(&root, c.groups) {
            return None;
        }
        let mut b = Build { progs: vec![Vec::new()], slots: 2 * (c.groups + 1), size: 0 };
        let mut main = Vec::new();
        b.emit(&mut main, &root).ok()?;
        main.push(Inst::Match);
        b.progs[0] = main;
        Some(Regex { progs: b.progs, groups: c.groups, names: c.names, anchored, slots: b.slots })
    }

    fn bad_refs(n: &Node, groups: usize) -> bool {
        match n {
            Node::BackRef(k, _) => *k > groups,
            Node::Seq(v) | Node::Alt(v) => v.iter().any(|x| Self::bad_refs(x, groups)),
            Node::Group(x, _) | Node::Repeat(x, ..) | Node::Look(x, ..) => Self::bad_refs(x, groups),
            _ => false,
        }
    }

    /// The number of capture groups.
    pub(crate) fn groups(&self) -> usize {
        self.groups
    }

    /// The number of the group called `name`.
    pub(crate) fn group_named(&self, name: &str) -> Option<usize> {
        self.names.iter().find(|(n, _)| n == name).map(|(_, k)| *k)
    }

    /// The first match at or after char `from`: the spans of group 0 (the whole match) and of each group. Err when matching
    /// gave up (too many steps).
    pub(crate) fn find_at(&self, text: &[char], from: usize) -> Result<Option<Vec<Option<(usize, usize)>>>, ()> {
        if self.anchored && from > 0 {
            return Ok(None);
        }
        let last = if self.anchored { 0 } else { text.len() };
        let mut vm = Vm { re: self, t: text, slots: vec![NONE; self.slots], steps: 0 };
        for st in from..=last {
            vm.slots.iter_mut().for_each(|x| *x = NONE);
            if let Some(end) = vm.run(0, st, None)? {
                let mut caps: Vec<Option<(usize, usize)>> = (0..=self.groups)
                    .map(|g| (vm.slots[2 * g] != NONE && vm.slots[2 * g + 1] != NONE).then(|| (vm.slots[2 * g], vm.slots[2 * g + 1])))
                    .collect();
                caps[0] = Some((st, end));
                return Ok(Some(caps));
            }
        }
        Ok(None)
    }

    /// Every match, left to right, not overlapping; after an empty match the search moves on one char.
    pub(crate) fn find_all(&self, text: &[char]) -> Result<Vec<Vec<Option<(usize, usize)>>>, ()> {
        let mut out = Vec::new();
        let mut from = 0;
        while from <= text.len() {
            let Some(c) = self.find_at(text, from)? else { break };
            let (s, e) = c[0].unwrap_or((from, from));
            out.push(c);
            from = if e > s { e } else { e + 1 };
        }
        Ok(out)
    }

    /// The text with every match replaced. "$1" in the new text is the first group.
    pub(crate) fn replaced(&self, text: &[char], with: &str) -> Result<String, ()> {
        let with: Vec<char> = with.chars().collect();
        let (mut out, mut last) = (String::new(), 0);
        for c in self.find_all(text)? {
            let (a, b) = c[0].unwrap_or((last, last));
            out.extend(&text[last..a]);
            expand(self, &with, text, &c, &mut out).ok_or(())?;
            last = b;
        }
        out.extend(&text[last..]);
        Ok(out)
    }
}

/// A backtrack point: go on at (pc, pos), or put a slot's old value back.
enum Bt {
    Alt(usize, usize),
    Restore(usize, usize),
}

struct Vm<'r, 't> {
    re: &'r Regex,
    t: &'t [char],
    slots: Vec<usize>,
    steps: u64,
}

impl Vm<'_, '_> {
    /// Whether the single-char node `n` matches the char at `i`.
    fn one(&self, n: &Node, i: usize) -> bool {
        let Some(&c) = self.t.get(i) else { return false };
        match n {
            Node::Char(x, ic) => *x == c || (*ic && fold(*x) == fold(c)),
            Node::Any(s) => *s || c != '\n',
            Node::Class(items, neg, ic) => items.iter().any(|it| item_has(it, c, *ic)) != *neg,
            _ => false,
        }
    }

    fn word_at(&self, i: usize) -> bool {
        self.t.get(i).is_some_and(|c| is_word(*c))
    }

    fn assert(&self, n: &Node, i: usize) -> bool {
        let len = self.t.len();
        match n {
            Node::Start(multi) => i == 0 || (*multi && self.t[i - 1] == '\n'),
            Node::End(multi) => i == len || (i + 1 == len && self.t[i] == '\n') || (*multi && self.t[i] == '\n'),
            Node::StrStart => i == 0,
            Node::StrEnd => i == len,
            Node::StrEndNl => i == len || (i + 1 == len && self.t[i] == '\n'),
            Node::WordB(neg) => ((i > 0 && self.word_at(i - 1)) != self.word_at(i)) != *neg,
            _ => false,
        }
    }

    /// Runs program `p` from `start`; the end of the first match (that ends at `must_end`, when given). Err when it gave up.
    fn run(&mut self, p: usize, start: usize, must_end: Option<usize>) -> Result<Option<usize>, ()> {
        let re = self.re;
        let prog = &re.progs[p];
        let mut stack: Vec<Bt> = Vec::new();
        let (mut pc, mut pos) = (0usize, start);
        loop {
            self.steps += 1;
            if self.steps > MAX_STEPS || stack.len() > MAX_BACKTRACK {
                return Err(());
            }
            let ok = match &prog[pc] {
                Inst::One(n) => {
                    let hit = self.one(n, pos);
                    if hit {
                        pos += 1;
                    }
                    hit
                }
                Inst::Assert(n) => self.assert(n, pos),
                Inst::Split(a, b) => {
                    stack.push(Bt::Alt(*b, pos));
                    pc = *a;
                    continue;
                }
                Inst::Jmp(a) => {
                    pc = *a;
                    continue;
                }
                Inst::Save(s) => {
                    stack.push(Bt::Restore(*s, self.slots[*s]));
                    self.slots[*s] = pos;
                    true
                }
                Inst::NotEmpty(s) => self.slots[*s] != pos,
                Inst::BackRef(g, ic) => {
                    let (a, b) = (self.slots[2 * g], self.slots[2 * g + 1]);
                    if a == NONE || b == NONE || b < a || pos + (b - a) > self.t.len() {
                        false
                    } else {
                        let n = b - a;
                        let same = (0..n).all(|x| {
                            let (p, q) = (self.t[a + x], self.t[pos + x]);
                            p == q || (*ic && fold(p) == fold(q))
                        });
                        if same {
                            pos += n;
                        }
                        same
                    }
                }
                Inst::Look(k, ahead, neg) => {
                    let before = self.slots.clone();
                    let found = if *ahead {
                        self.run(*k, pos, None)?.is_some()
                    } else {
                        let mut f = false;
                        for j in (0..=pos).rev() {
                            if self.run(*k, j, Some(pos))?.is_some() {
                                f = true;
                                break;
                            }
                        }
                        f
                    };
                    if found && !*neg {
                        // Keep the groups set inside, and undo them on backtracking.
                        for (s, old) in before.iter().enumerate() {
                            if self.slots[s] != *old {
                                stack.push(Bt::Restore(s, *old));
                            }
                        }
                    } else {
                        self.slots = before;
                    }
                    found != *neg
                }
                Inst::Match => {
                    if must_end.is_none_or(|e| e == pos) {
                        return Ok(Some(pos));
                    }
                    false
                }
            };
            if ok {
                pc += 1;
                continue;
            }
            // Backtrack.
            loop {
                match stack.pop() {
                    None => return Ok(None),
                    Some(Bt::Restore(s, v)) => self.slots[s] = v,
                    Some(Bt::Alt(a, p)) => {
                        pc = a;
                        pos = p;
                        break;
                    }
                }
            }
        }
    }
}

/// Expands a REGEXREPLACE replacement: $0..$99, ${n}, ${name} and $$. None for a group that does not exist.
pub(crate) fn expand(re: &Regex, rep: &[char], text: &[char], caps: &[Option<(usize, usize)>], out: &mut String) -> Option<()> {
    let group = |g: usize, out: &mut String| {
        if let Some(Some((a, b))) = caps.get(g) {
            out.extend(&text[*a..*b]);
        }
    };
    let mut i = 0;
    while i < rep.len() {
        let c = rep[i];
        if c != '$' || i + 1 >= rep.len() {
            out.push(c);
            i += 1;
            continue;
        }
        let d = rep[i + 1];
        if d == '$' {
            out.push('$');
            i += 2;
        } else if d.is_ascii_digit() {
            let mut g = d as usize - '0' as usize;
            i += 2;
            if let Some(d2) = rep.get(i).filter(|c| c.is_ascii_digit()) {
                let g2 = g * 10 + (*d2 as usize - '0' as usize);
                if g2 <= re.groups() {
                    g = g2;
                    i += 1;
                }
            }
            if g > re.groups() {
                return None;
            }
            group(g, out);
        } else if d == '{' {
            let st = i + 2;
            let mut j = st;
            while j < rep.len() && rep[j] != '}' {
                j += 1;
            }
            if j >= rep.len() {
                return None;
            }
            let name: String = rep[st..j].iter().collect();
            let g = match name.parse::<usize>() {
                Ok(n) if n <= re.groups() => n,
                Ok(_) => return None,
                Err(_) => re.group_named(&name)?,
            };
            group(g, out);
            i = j + 1;
        } else {
            out.push('$');
            i += 1;
        }
    }
    Some(())
}
