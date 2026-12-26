//! Makes the steps of the procedures from the text of a module.

use super::lexer::{lex, Token};
use super::syntax::*;
use super::value::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// The most levels of brackets and blocks.
const DEEP: usize = 200;

type Res<T> = Result<T, String>;

pub(super) struct Options {
    pub vba: bool,
    pub class: bool,
}

/// Reads a module. `Err`: the line and what is wrong there.
pub(super) fn parse(name: &str, text: &str, o: &Options) -> Result<Unit, (u32, String)> {
    let l = lex(text)?;
    let (tokens, at) = conditions(l.tokens, l.at)?;
    let mut p = Parser {
        t: tokens,
        at,
        i: 0,
        unit: Unit { name: name.into(), vba: o.vba, class: o.class, ..Default::default() },
        steps: Vec::new(),
        lines: Vec::new(),
        number: 0,
        labels: HashMap::new(),
        jumps: Vec::new(),
        blocks: Vec::new(),
        withs: Vec::new(),
        places: 0,
        vars: Vec::new(),
        names: HashMap::new(),
        deep: 0,
        kinds: [const { Type::Variant }; 26],
        in_proc: None,
    };
    p.module().map_err(|m| (p.line(), m))?;
    Ok(p.unit)
}

/// Takes out the parts of the text that #If leaves out.
fn conditions(t: Vec<Token>, at: Vec<(u32, bool)>) -> Result<(Vec<Token>, Vec<(u32, bool)>), (u32, String)> {
    let hash = |i: usize| t.get(i) == Some(&Token::Sign("#")) && (i == 0 || t[i - 1] == Token::End);
    if !(0..t.len()).any(|i| hash(i) && matches!(t.get(i + 1), Some(Token::Word(..)))) {
        return Ok((t, at));
    }
    let (mut out, mut lines) = (Vec::new(), Vec::new());
    let mut consts: HashMap<Rc<str>, bool> = [("vba7", true), ("vba6", true), ("win64", true), ("win32", true), ("win16", false), ("mac", false)].into_iter().map(|(k, v)| (k.into(), v)).collect();
    // For each open #If: whether this part counts, whether one counted already, and whether the outer one counts.
    let mut open: Vec<(bool, bool, bool)> = Vec::new();
    let mut i = 0;
    while i < t.len() {
        let on = open.last().is_none_or(|o| o.0);
        if hash(i) {
            if let Some(Token::Word(w, _)) = t.get(i + 1) {
                let end = t[i..].iter().position(|t| *t == Token::End).map_or(t.len(), |n| i + n);
                let words = &t[i + 2..end];
                let truth = |c: &HashMap<Rc<str>, bool>| holds(words, c);
                match &*low(w) {
                    "if" => {
                        let v = on && truth(&consts);
                        open.push((v, v, on));
                    }
                    "elseif" => {
                        if let Some(o) = open.last_mut() {
                            o.0 = o.2 && !o.1 && truth(&consts);
                            o.1 |= o.0;
                        }
                    }
                    "else" => {
                        if let Some(o) = open.last_mut() {
                            o.0 = o.2 && !o.1;
                            o.1 = true;
                        }
                    }
                    "end" => {
                        open.pop();
                    }
                    "const" => {
                        if let (true, Some(Token::Word(n, _))) = (on, words.first()) {
                            let v = holds(words.get(2..).unwrap_or(&[]), &consts);
                            consts.insert(low(n), v);
                        }
                    }
                    _ => return Err((at[i].0, "\"#\" has no meaning here".into())),
                }
                i = end;
                continue;
            }
        }
        if on || t[i] == Token::End {
            out.push(t[i].clone());
            lines.push(at[i]);
        }
        i += 1;
    }
    Ok((out, lines))
}

/// A condition of #If: names and numbers with Not, And, Or and "=".
fn holds(t: &[Token], c: &HashMap<Rc<str>, bool>) -> bool {
    let word = |t: &Token, w: &str| matches!(t, Token::Word(x, _) if x.eq_ignore_ascii_case(w));
    if let Some(i) = t.iter().position(|t| word(t, "or")) {
        return holds(&t[..i], c) || holds(&t[i + 1..], c);
    }
    if let Some(i) = t.iter().position(|t| word(t, "and")) {
        return holds(&t[..i], c) && holds(&t[i + 1..], c);
    }
    let t: Vec<&Token> = t.iter().filter(|t| !matches!(t, Token::Sign("(" | ")")) && !word(t, "then")).collect();
    let one = |t: &Token| match t {
        Token::Word(w, _) => w.eq_ignore_ascii_case("true") || c.get(&low(w)).copied().unwrap_or(false),
        Token::Whole(n, _) => *n != 0,
        _ => false,
    };
    match t.as_slice() {
        [n, rest @ ..] if word(n, "not") => !rest.first().is_some_and(|t| one(t)),
        [a, Token::Sign("="), b] => one(a) == one(b),
        [a, Token::Sign("<>"), b] => one(a) != one(b),
        [a, ..] => one(a),
        _ => false,
    }
}

enum Block {
    /// The jump past the present branch, and the jumps to the end.
    If(Option<usize>, Vec<usize>),
    For { var: Expr, place: u32, start: usize, each: bool, exits: Vec<usize> },
    /// The step to go back to, the jump of a condition at the start, and the exits.
    Do(usize, Option<usize>, Vec<usize>),
    While(usize, usize, Vec<usize>),
    Select(u32, Option<usize>, Vec<usize>),
    With,
}

struct Parser {
    t: Vec<Token>,
    at: Vec<(u32, bool)>,
    i: usize,
    unit: Unit,
    steps: Vec<Step>,
    lines: Vec<(u32, u32)>,
    number: u32,
    labels: HashMap<Rc<str>, usize>,
    /// Steps that jump to a label which can come later: the step, which of its jumps, and the label.
    jumps: Vec<(usize, usize, Rc<str>, u32)>,
    blocks: Vec<Block>,
    withs: Vec<u32>,
    places: u32,
    vars: Vec<Var>,
    names: HashMap<Rc<str>, u32>,
    deep: usize,
    /// The types that DefInt and the like give to the first letters.
    kinds: [Type; 26],
    in_proc: Option<(ProcKind, Rc<str>)>,
}

impl Parser {
    fn line(&self) -> u32 {
        self.at.get(self.i).or(self.at.last()).map_or(0, |a| a.0)
    }

    fn peek(&self) -> &Token {
        self.t.get(self.i).unwrap_or(&Token::End)
    }

    fn ahead(&self, n: usize) -> &Token {
        self.t.get(self.i + n).unwrap_or(&Token::End)
    }

    fn next(&mut self) -> Token {
        let t = self.peek().clone();
        self.i += 1;
        t
    }

    fn is(&self, w: &str) -> bool {
        matches!(self.peek(), Token::Word(x, _) if x.eq_ignore_ascii_case(w))
    }

    fn is_at(&self, n: usize, w: &str) -> bool {
        matches!(self.ahead(n), Token::Word(x, _) if x.eq_ignore_ascii_case(w))
    }

    fn word(&mut self, w: &str) -> bool {
        let yes = self.is(w);
        self.i += usize::from(yes);
        yes
    }

    fn sign(&mut self, s: &str) -> bool {
        let yes = matches!(self.peek(), Token::Sign(x) if *x == s);
        self.i += usize::from(yes);
        yes
    }

    fn need(&mut self, s: &str) -> Res<()> {
        if self.sign(s) { Ok(()) } else { Err(format!("\"{s}\" is missing")) }
    }

    fn need_word(&mut self, s: &str) -> Res<()> {
        if self.word(s) { Ok(()) } else { Err(format!("\"{s}\" is missing")) }
    }

    fn at_end(&self) -> bool {
        matches!(self.peek(), Token::End | Token::Colon)
    }

    fn name(&mut self) -> Res<(Rc<str>, char)> {
        match self.next() {
            Token::Word(w, c) => Ok((w, c)),
            Token::Square(w) => Ok((w, ' ')),
            _ => {
                self.i -= 1;
                Err("A name is missing".into())
            }
        }
    }

    /// Goes to the end of the statement, without a look at what stands there.
    fn skip(&mut self) {
        while !self.at_end() {
            self.i += 1;
        }
    }

    // ------------------------------------------------------------ the module

    fn module(&mut self) -> Res<()> {
        while self.i < self.t.len() {
            if self.at_end() {
                self.i += 1;
                continue;
            }
            self.declaration()?;
            if !self.at_end() {
                return Err("The end of the line is not where it should be".into());
            }
        }
        Ok(())
    }

    fn declaration(&mut self) -> Res<()> {
        let mut public = !self.unit.vba || self.unit.class;
        let mut explicit = false;
        loop {
            if self.word("public") || self.word("global") {
                (public, explicit) = (true, true);
            } else if self.word("private") {
                (public, explicit) = (false, true);
            } else if self.word("friend") {
                public = true;
            } else if self.is("static") && ["sub", "function", "property"].iter().any(|w| self.is_at(1, w)) {
                self.i += 1;
            } else {
                break;
            }
        }
        // Without a word on it, a procedure is for all modules, and a variable for its own.
        if self.is("sub") || self.is("function") || self.is("property") && !self.is_at(1, "as") {
            return self.procedure(public || !explicit);
        }
        if self.word("option") {
            if self.word("explicit") {
                self.unit.explicit = true;
            } else if self.word("base") {
                self.unit.base = matches!(self.next(), Token::Whole(1, _)) as i32;
            } else if self.word("compare") {
                self.unit.text_compare = self.is("text");
            } else if self.word("vbasupport") {
                self.unit.vba = matches!(self.next(), Token::Whole(1, _));
            } else if self.word("compatible") {
                self.unit.compatible = true;
            } else if self.word("classmodule") {
                self.unit.class = true;
            }
            self.skip();
            return Ok(());
        }
        if self.is("attribute") {
            return self.attribute();
        }
        if self.word("const") {
            let vars = self.constants()?;
            self.unit.vars.extend(vars);
            return Ok(());
        }
        if self.word("type") {
            return self.record();
        }
        if self.word("enum") {
            return self.list_of_numbers();
        }
        if self.word("declare") {
            // Functions of the system. The name is known, so that a call can say why it does not work.
            let _ = self.word("ptrsafe");
            self.i += 1;
            let n = self.name()?.0;
            self.unit.declared.push(low(&n));
            self.skip();
            return Ok(());
        }
        if self.word("event") || self.word("implements") {
            self.skip();
            return Ok(());
        }
        if self.def_kind()? {
            return Ok(());
        }
        if self.word("dim") || self.word("withevents") || explicit {
            if self.t.get(self.i.wrapping_sub(1)).is_some_and(|t| matches!(t, Token::Word(w, _) if w.eq_ignore_ascii_case("withevents"))) {
                self.i -= 1;
            }
            let vars = self.variables(false)?;
            self.unit.vars.extend(vars);
            return Ok(());
        }
        // Lines for the editor in the text of forms and classes ("VERSION 1.0 CLASS", "BEGIN ... END").
        if ["version", "begin", "end", "multiuse"].iter().any(|w| self.is(w)) {
            self.skip();
            return Ok(());
        }
        Err("This statement must stand in a Sub or a Function".into())
    }

    fn attribute(&mut self) -> Res<()> {
        self.i += 1;
        let first = self.name()?.0;
        let mut what = None;
        while self.sign(".") {
            what = Some(self.name()?.0);
        }
        self.need("=")?;
        if let (Some("vb_invoke_func"), Token::Text(t)) = (what.as_deref().map(low).as_deref(), self.peek()) {
            // "u\n14": the macro starts with Ctrl+U.
            if let Some(k) = t.chars().next().filter(|k| k.is_alphabetic()) {
                self.unit.keys.push((low(&first), k));
            }
            self.skip();
            return Ok(());
        }
        let id = match (self.sign("-"), self.next()) {
            (minus, Token::Whole(n, _)) => Some(if minus { -n } else { n }),
            (_, Token::Word(w, _)) => Some(i64::from(w.eq_ignore_ascii_case("true"))),
            _ => None,
        };
        match (what.as_deref().map(low).as_deref(), id) {
            (Some("vb_usermemid"), Some(0)) => self.unit.default = Some(low(&first)),
            (None, Some(1)) if first.eq_ignore_ascii_case("vb_predeclaredid") => self.unit.predeclared = true,
            _ => {}
        }
        self.skip();
        Ok(())
    }

    fn def_kind(&mut self) -> Res<bool> {
        let Token::Word(w, _) = self.peek() else { return Ok(false) };
        let ty = match &*low(w) {
            "defbool" => Type::Bool,
            "defbyte" => Type::Byte,
            "defint" => Type::Int,
            "deflng" => Type::Long,
            "deflnglng" => Type::LongLong,
            "defcur" => Type::Currency,
            "defsng" => Type::Single,
            "defdbl" => Type::Double,
            "defdate" => Type::Date,
            "defstr" => Type::Text,
            "defobj" => Type::Object,
            "defvar" => Type::Variant,
            _ => return Ok(false),
        };
        self.i += 1;
        let letter = |s: &str| s.bytes().next().map(|b| usize::from(b.to_ascii_lowercase().wrapping_sub(b'a'))).filter(|n| *n < 26).unwrap_or(0);
        loop {
            let a = letter(&self.name()?.0);
            let b = if self.sign("-") { letter(&self.name()?.0) } else { a };
            (a..=b.max(a)).for_each(|k| self.kinds[k] = ty.clone());
            if !self.sign(",") {
                return Ok(true);
            }
        }
    }

    fn record(&mut self) -> Res<()> {
        let name = low(&self.name()?.0);
        let mut fields = Vec::new();
        loop {
            while self.at_end() {
                self.i += 1;
                if self.i >= self.t.len() {
                    return Err("\"End Type\" is missing".into());
                }
            }
            if self.word("end") {
                self.need_word("type")?;
                break;
            }
            fields.extend(self.variables(false)?);
        }
        self.unit.records.push(Rc::new(Record { name, fields }));
        Ok(())
    }

    fn list_of_numbers(&mut self) -> Res<()> {
        let name = low(&self.name()?.0);
        self.unit.enum_names.push(name);
        let mut value = 0;
        loop {
            while self.at_end() {
                self.i += 1;
                if self.i >= self.t.len() {
                    return Err("\"End Enum\" is missing".into());
                }
            }
            if self.word("end") {
                return self.need_word("enum");
            }
            let n = low(&self.name()?.0);
            if self.sign("=") {
                let e = self.expr()?;
                value = self.whole(&e).ok_or("An Enum needs a whole number")?;
            }
            self.unit.enums.push((n, value));
            value += 1;
        }
    }

    /// The number of an expression that is made of numbers and other members of an Enum.
    fn whole(&self, e: &Expr) -> Option<i64> {
        Some(match e {
            Expr::Const(v) => v.to_i64().ok()?,
            Expr::Name(n, _) => self.unit.enums.iter().rev().find(|x| x.0 == *n)?.1,
            Expr::Neg(a) => -self.whole(a)?,
            Expr::Not(a) => !self.whole(a)?,
            Expr::Group(a) => self.whole(a)?,
            Expr::Two(op, a, b) => {
                let (a, b) = (self.whole(a)?, self.whole(b)?);
                match op {
                    Op2::Add => a.checked_add(b)?,
                    Op2::Sub => a.checked_sub(b)?,
                    Op2::Mul => a.checked_mul(b)?,
                    Op2::Or => a | b,
                    Op2::And => a & b,
                    Op2::Pow => a.checked_pow(u32::try_from(b).ok()?)?,
                    _ => return None,
                }
            }
            _ => return None,
        })
    }

    fn kind_of_sign(&self, name: &str, c: char) -> Type {
        match c {
            '%' => Type::Int,
            '&' => Type::Long,
            '^' => Type::LongLong,
            '!' => Type::Single,
            '#' => Type::Double,
            '@' => Type::Currency,
            '$' => Type::Text,
            _ => name.bytes().next().map(|b| usize::from(b.to_ascii_lowercase().wrapping_sub(b'a'))).and_then(|k| self.kinds.get(k)).cloned().unwrap_or(Type::Variant),
        }
    }

    fn type_name(&mut self) -> Res<Type> {
        let mut n = self.name()?.0;
        let uno = n.eq_ignore_ascii_case("com");
        while self.sign(".") {
            let part = self.name()?.0;
            // The structures of LibreOffice keep their whole name.
            n = if uno { format!("{n}.{part}").into() } else { part };
        }
        Ok(match &*low(&n) {
            "variant" | "any" | "array" => Type::Variant,
            "boolean" => Type::Bool,
            "byte" => Type::Byte,
            "integer" => Type::Int,
            "long" => Type::Long,
            "longlong" | "longptr" => Type::LongLong,
            "single" => Type::Single,
            "double" | "decimal" => Type::Double,
            "currency" => Type::Currency,
            "date" => Type::Date,
            "string" => {
                if self.sign("*") {
                    let e = self.primary()?;
                    let k = self.whole(&e).or_else(|| match &e {
                        Expr::Name(n, _) => self.unit.vars.iter().chain(&self.vars).find(|v| v.name == *n)?.constant.as_ref().and_then(|c| self.whole(c)),
                        _ => None,
                    });
                    match k.and_then(|k| u32::try_from(k).ok()).unwrap_or(1).min(65_535) {
                        0 => Type::Text,
                        k => Type::Fixed(k),
                    }
                } else {
                    Type::Text
                }
            }
            "object" | "form" | "control" => Type::Object,
            _ => Type::Named(low(&n)),
        })
    }

    /// The list after Dim, Static, ReDim and in a Type.
    fn variables(&mut self, fixed: bool) -> Res<Vec<Var>> {
        let mut out = Vec::new();
        loop {
            let _ = self.word("shared");
            let events = self.word("withevents");
            let (name, c) = self.name()?;
            let dims = if self.sign("(") { Some(self.bounds()?) } else { None };
            let mut ty = self.kind_of_sign(&name, c);
            let mut new = false;
            if self.word("as") {
                new = self.word("new");
                ty = self.type_name()?;
            }
            // LibreOffice also takes "Dim a As Integer(5)".
            let dims = if dims.is_none() && self.sign("(") { Some(self.bounds()?) } else { dims };
            out.push(Var { name: low(&name), ty, dims, new, constant: None, fixed, events });
            if !self.sign(",") {
                return Ok(out);
            }
        }
    }

    fn bounds(&mut self) -> Res<Vec<(Option<Expr>, Expr)>> {
        let mut out = Vec::new();
        if self.sign(")") {
            return Ok(out);
        }
        loop {
            let a = self.expr()?;
            out.push(if self.word("to") { (Some(a), self.expr()?) } else { (None, a) });
            if self.sign(")") {
                return Ok(out);
            }
            self.need(",")?;
        }
    }

    fn constants(&mut self) -> Res<Vec<Var>> {
        let mut out = Vec::new();
        loop {
            let (name, c) = self.name()?;
            let mut ty = self.kind_of_sign(&name, c);
            if self.word("as") {
                ty = self.type_name()?;
            }
            self.need("=")?;
            let e = self.expr()?;
            out.push(Var { name: low(&name), ty, dims: None, new: false, constant: Some(e), fixed: false, events: false });
            if !self.sign(",") {
                return Ok(out);
            }
        }
    }

    // ------------------------------------------------------------ procedures

    fn procedure(&mut self, public: bool) -> Res<()> {
        let kind = if self.word("sub") {
            ProcKind::Sub
        } else if self.word("function") {
            ProcKind::Function
        } else {
            self.i += 1;
            match &*low(&self.name()?.0) {
                "get" => ProcKind::Get,
                "let" => ProcKind::Let,
                "set" => ProcKind::Set,
                _ => return Err("Property needs Get, Let or Set".into()),
            }
        };
        let (name, c) = self.name()?;
        let name = low(&name);
        let mut params = Vec::new();
        if self.word("lib") {
            self.skip();
            return Ok(());
        }
        if self.sign("(") && !self.sign(")") {
            loop {
                let mut p = Param { name: "".into(), ty: Type::Variant, by_ref: true, optional: false, default: None, array: false, rest: false };
                loop {
                    if self.word("optional") {
                        p.optional = true;
                    } else if self.word("byval") {
                        p.by_ref = false;
                    } else if self.word("byref") {
                        p.by_ref = true;
                    } else if self.word("paramarray") {
                        (p.rest, p.array) = (true, true);
                    } else {
                        break;
                    }
                }
                let (n, c) = self.name()?;
                (p.name, p.ty) = (low(&n), self.kind_of_sign(&n, c));
                if self.sign("(") {
                    self.need(")")?;
                    p.array = true;
                }
                if self.word("as") {
                    let _ = self.word("new");
                    p.ty = self.type_name()?;
                }
                if self.sign("=") {
                    p.default = Some(self.expr()?);
                    p.optional = true;
                }
                params.push(p);
                if self.sign(")") {
                    break;
                }
                self.need(",")?;
            }
        }
        let mut returns = self.kind_of_sign(&name, c);
        let mut returns_array = false;
        if self.word("as") {
            returns = self.type_name()?;
            if self.sign("(") {
                self.need(")")?;
                returns_array = true;
            }
        }
        (self.steps, self.lines, self.labels, self.jumps) = (Vec::new(), Vec::new(), HashMap::new(), Vec::new());
        (self.places, self.number) = (0, 0);
        self.vars = params.iter().map(|p| Var { name: p.name.clone(), ty: if p.array { Type::Variant } else { p.ty.clone() }, dims: None, new: false, constant: None, fixed: false, events: false }).collect();
        if matches!(kind, ProcKind::Function | ProcKind::Get) {
            self.vars.push(Var { name: name.clone(), ty: if returns_array { Type::Variant } else { returns.clone() }, dims: None, new: false, constant: None, fixed: false, events: false });
        }
        self.names = self.vars.iter().enumerate().map(|(i, v)| (v.name.clone(), i as u32)).collect();
        self.in_proc = Some((kind, name.clone()));
        loop {
            if self.i >= self.t.len() {
                return Err("The end of the procedure is missing".into());
            }
            if self.is("end") && ["sub", "function", "property"].iter().any(|w| self.is_at(1, w)) {
                self.i += 2;
                break;
            }
            self.statement()?;
        }
        self.in_proc = None;
        if !self.blocks.is_empty() {
            return Err("The end of a block is missing (If, For, Do, Select or With)".into());
        }
        let end = self.steps.len();
        for (step, k, label, line) in std::mem::take(&mut self.jumps) {
            let to = *self.labels.get(&label).ok_or_else(|| format!("The label \"{label}\" of line {line} is not there"))?;
            match &mut self.steps[step] {
                Step::Jump(p) | Step::OnError(p) | Step::GoSub(p) | Step::Resume(Some(p)) => *p = to,
                Step::OnValue(_, l, _) => l[k] = to,
                _ => {}
            }
        }
        self.push(Step::Exit);
        let _ = end;
        self.unit.procs.push(Rc::new(Proc {
            name,
            kind,
            public,
            params,
            steps: std::mem::take(&mut self.steps),
            lines: std::mem::take(&mut self.lines),
            names: RefCell::new(std::mem::take(&mut self.names)),
            vars: std::mem::take(&mut self.vars),
            places: self.places,
            statics: RefCell::default(),
        }));
        Ok(())
    }

    fn push(&mut self, s: Step) -> usize {
        self.steps.push(s);
        self.lines.push((self.line(), self.number));
        self.steps.len() - 1
    }

    fn place(&mut self) -> u32 {
        self.places += 1;
        self.places - 1
    }

    /// Sets where a jump goes.
    fn land(&mut self, step: usize, to: usize) {
        match &mut self.steps[step] {
            Step::Jump(p) | Step::Unless(_, p) | Step::Case(_, _, p) | Step::For { end: p, .. } | Step::Each { end: p, .. } => *p = to,
            _ => {}
        }
    }

    fn land_all(&mut self, l: Vec<usize>) {
        let to = self.steps.len();
        l.into_iter().for_each(|s| self.land(s, to));
    }

    fn jump_to(&mut self, s: Step, k: usize) -> Res<()> {
        let label = match self.next() {
            Token::Word(w, _) => low(&w),
            Token::Whole(n, _) => n.to_string().into(),
            _ => return Err("A label is missing".into()),
        };
        let line = self.line();
        let at = self.push(s);
        self.jumps.push((at, k, label, line));
        Ok(())
    }

    fn statement(&mut self) -> Res<()> {
        match self.peek() {
            Token::End | Token::Colon => {
                self.i += 1;
                return Ok(());
            }
            // The number of a line, which is a label too.
            Token::Whole(n, _) => {
                let n = *n;
                self.i += 1;
                self.number = n as u32;
                self.labels.insert(n.to_string().into(), self.steps.len());
                let _ = matches!(self.peek(), Token::Colon).then(|| self.i += 1);
                return Ok(());
            }
            Token::Word(w, ' ') if *self.ahead(1) == Token::Colon && (self.i == 0 || self.t[self.i - 1] == Token::End) && !matches!(&*low(w), "else" | "next" | "loop" | "wend" | "return" | "end" | "stop" | "beep" | "do" | "resume") => {
                // A call without values can also stand before a colon.
                let w = low(w);
                if !self.unit.procs.iter().any(|p| p.name == w) {
                    self.labels.insert(w, self.steps.len());
                    self.i += 2;
                    return Ok(());
                }
            }
            _ => {}
        }
        self.deep += 1;
        if self.deep > DEEP {
            return Err("The blocks are too deep".into());
        }
        self.one()?;
        self.deep -= 1;
        if self.at_end() || self.is("else") || self.is("elseif") {
            Ok(())
        } else {
            Err("The end of the line is not where it should be".into())
        }
    }

    /// One statement, without its end.
    fn one(&mut self) -> Res<()> {
        let Token::Word(w, _) = self.peek().clone() else { return self.other() };
        // A name with "=" after it is a variable, also when it is a word of the language.
        if matches!(self.ahead(1), Token::Sign("=")) && !["let", "set", "rem"].contains(&&*low(&w)) {
            return self.other();
        }
        match &*low(&w) {
            "if" => return self.if_(),
            "elseif" => {
                self.i += 1;
                let done = self.push(Step::Jump(0));
                let Some(Block::If(skip, exits)) = self.blocks.last_mut() else { return Err("\"ElseIf\" has no If".into()) };
                exits.push(done);
                let skip = skip.take();
                self.land_all(skip.into_iter().collect());
                let e = self.expr()?;
                let _ = self.word("then");
                let u = self.push(Step::Unless(e, 0));
                if let Some(Block::If(skip, _)) = self.blocks.last_mut() {
                    *skip = Some(u);
                }
                if !self.at_end() {
                    return self.one();
                }
            }
            "else" => {
                self.i += 1;
                let done = self.push(Step::Jump(0));
                let Some(Block::If(skip, exits)) = self.blocks.last_mut() else { return Err("\"Else\" has no If".into()) };
                exits.push(done);
                let skip = skip.take();
                self.land_all(skip.into_iter().collect());
                // Something can stand on the same line.
                if !self.at_end() {
                    return self.one();
                }
            }
            "endif" => {
                self.i += 1;
                return self.end_if();
            }
            "end" => {
                self.i += 1;
                if self.word("if") {
                    return self.end_if();
                } else if self.word("with") {
                    let Some(Block::With) = self.blocks.pop() else { return Err("\"End With\" has no With".into()) };
                    self.withs.pop();
                } else if self.word("select") {
                    let Some(Block::Select(_, skip, exits)) = self.blocks.pop() else { return Err("\"End Select\" has no Select".into()) };
                    self.land_all(skip.into_iter().chain(exits).collect());
                } else {
                    self.push(Step::End);
                }
            }
            "for" => return self.for_(),
            "next" => return self.next_(),
            "do" => {
                self.i += 1;
                let start = self.steps.len();
                let test = if self.is("while") || self.is("until") { Some(self.loop_test()?) } else { None };
                let u = test.map(|e| self.push(Step::Unless(e, 0)));
                self.blocks.push(Block::Do(start, u, Vec::new()));
            }
            "loop" => {
                self.i += 1;
                let test = if self.is("while") || self.is("until") { Some(self.loop_test()?) } else { None };
                let Some(Block::Do(start, first, mut exits)) = self.blocks.pop() else { return Err("\"Loop\" has no Do".into()) };
                if let Some(e) = test {
                    exits.push(self.push(Step::Unless(e, 0)));
                }
                self.push(Step::Jump(start));
                exits.extend(first);
                self.land_all(exits);
            }
            "while" => {
                self.i += 1;
                let start = self.steps.len();
                let e = self.expr()?;
                let u = self.push(Step::Unless(e, 0));
                self.blocks.push(Block::While(start, u, Vec::new()));
            }
            "wend" => {
                self.i += 1;
                let Some(Block::While(start, u, mut exits)) = self.blocks.pop() else { return Err("\"Wend\" has no While".into()) };
                self.push(Step::Jump(start));
                exits.push(u);
                self.land_all(exits);
            }
            "select" => {
                self.i += 1;
                let _ = self.word("case");
                let e = self.expr()?;
                let place = self.place();
                self.push(Step::Select(e, place));
                self.blocks.push(Block::Select(place, None, Vec::new()));
            }
            "case" => return self.case(),
            "with" => {
                self.i += 1;
                let e = self.expr()?;
                let place = self.place();
                self.push(Step::With(e, place));
                self.withs.push(place);
                self.blocks.push(Block::With);
            }
            "exit" => {
                self.i += 1;
                let what = low(&self.name()?.0);
                if matches!(&*what, "sub" | "function" | "property") {
                    self.push(Step::Exit);
                    return Ok(());
                }
                let j = self.push(Step::Jump(0));
                let exits = self.blocks.iter_mut().rev().find_map(|b| match b {
                    Block::For { exits, .. } if &*what == "for" => Some(exits),
                    Block::Do(_, _, exits) if &*what == "do" => Some(exits),
                    Block::While(_, _, exits) if &*what == "while" || &*what == "do" => Some(exits),
                    Block::Select(_, _, exits) if &*what == "select" => Some(exits),
                    _ => None,
                });
                exits.ok_or_else(|| format!("\"Exit {what}\" has no loop around it"))?.push(j);
            }
            "goto" => {
                self.i += 1;
                return self.jump_to(Step::Jump(0), 0);
            }
            "gosub" => {
                self.i += 1;
                return self.jump_to(Step::GoSub(0), 0);
            }
            "return" => {
                self.i += 1;
                self.push(Step::Return);
            }
            "on" => return self.on(),
            "resume" => {
                self.i += 1;
                if self.word("next") {
                    self.push(Step::ResumeNext);
                } else if self.at_end() || matches!(self.peek(), Token::Whole(0, _)) {
                    self.i += usize::from(!self.at_end());
                    self.push(Step::Resume(None));
                } else {
                    return self.jump_to(Step::Resume(Some(0)), 0);
                }
            }
            "dim" | "static" | "redim" => {
                self.i += 1;
                let keep = &*low(&w) == "redim" && self.word("preserve");
                if &*low(&w) == "redim" {
                    return self.redim(keep);
                }
                let vars = self.variables(&*low(&w) == "static")?;
                for v in &vars {
                    self.names.insert(v.name.clone(), self.vars.len() as u32);
                    self.vars.push(v.clone());
                }
                if vars.iter().any(|v| v.dims.is_some() || v.new) || !self.unit.vba {
                    self.push(Step::Dim(vars));
                }
            }
            "const" => {
                self.i += 1;
                for v in self.constants()? {
                    self.names.insert(v.name.clone(), self.vars.len() as u32);
                    let to = Expr::Name(v.name.clone(), Cell::new(Where::Unknown));
                    let value = v.constant.clone().unwrap_or(Expr::Const(Value::Empty));
                    self.vars.push(Var { constant: None, ..v });
                    self.push(Step::Let(to, value));
                }
            }
            "erase" => {
                self.i += 1;
                let mut l = vec![self.primary()?];
                while self.sign(",") {
                    l.push(self.primary()?);
                }
                self.push(Step::Erase(l));
            }
            "let" => {
                self.i += 1;
                return self.other();
            }
            "set" => {
                self.i += 1;
                let to = self.primary()?;
                self.need("=")?;
                let v = self.expr()?;
                self.push(Step::Set(to, v));
            }
            k @ ("lset" | "rset") => {
                let right = k == "rset";
                self.i += 1;
                let to = self.primary()?;
                self.need("=")?;
                let v = self.expr()?;
                self.push(Step::Align(right, to, v));
            }
            "call" => {
                self.i += 1;
                let e = self.primary()?;
                self.push(Step::Do(called(e)));
            }
            "mid" | "midb" if matches!(self.ahead(1), Token::Sign("(")) => {
                let from = self.i;
                self.i += 2;
                let to = self.expr()?;
                self.need(",")?;
                let start = self.expr()?;
                let len = if self.sign(",") { Some(self.expr()?) } else { None };
                // LibreOffice also takes the new text as the fourth value.
                if self.sign(",") {
                    let v = self.expr()?;
                    self.need(")")?;
                    self.push(Step::Mid(to, start, len, v));
                } else if self.sign(")") && self.sign("=") {
                    let v = self.expr()?;
                    self.push(Step::Mid(to, start, len, v));
                } else {
                    self.i = from;
                    return self.other();
                }
            }
            "error" if !matches!(self.ahead(1), Token::Sign("(")) => {
                self.i += 1;
                let e = self.expr()?;
                self.push(Step::Raise(e));
            }
            "raiseevent" => {
                self.i += 1;
                let n = low(&self.name()?.0);
                let args = if self.sign("(") { self.args(true)? } else { Vec::new() };
                self.push(Step::Event(n, args));
            }
            "stop" => {
                self.i += 1;
                self.push(Step::End);
            }
            "attribute" => {
                self.i += 1;
                return self.attribute_in();
            }
            "print" | "?" => {
                self.i += 1;
                if matches!(self.peek(), Token::Sign("#")) {
                    self.skip();
                    self.push(Step::Files("Print"));
                } else {
                    return self.print();
                }
            }
            "debug" if matches!(self.ahead(1), Token::Sign(".")) && self.is_at(2, "print") => {
                self.i += 3;
                return self.print();
            }
            "open" if !matches!(self.ahead(1), Token::Sign("(" | ".")) && self.t[self.i..].iter().take_while(|t| !matches!(t, Token::End | Token::Colon)).any(|t| matches!(t, Token::Word(w, _) if w.eq_ignore_ascii_case("for"))) => return self.files("Open"),
            "close" if !matches!(self.ahead(1), Token::Sign("(" | ".")) => return self.files("Close"),
            "line" if self.is_at(1, "input") => return self.files("Line Input"),
            "input" if matches!(self.ahead(1), Token::Sign("#")) => return self.files("Input"),
            "write" if matches!(self.ahead(1), Token::Sign("#")) => return self.files("Write"),
            k @ ("get" | "put" | "seek" | "lock" | "unlock") if matches!(self.ahead(1), Token::Sign("#") | Token::Whole(..)) => {
                let k = match k { "get" => "Get", "put" => "Put", "seek" => "Seek", "lock" => "Lock", _ => "Unlock" };
                return self.files(k);
            }
            "name" if self.t[self.i..].iter().take_while(|t| !matches!(t, Token::End | Token::Colon)).any(|t| matches!(t, Token::Word(w, _) if w.eq_ignore_ascii_case("as"))) => return self.files("Name"),
            _ => return self.other(),
        }
        Ok(())
    }

    fn files(&mut self, what: &'static str) -> Res<()> {
        self.skip();
        self.push(Step::Files(what));
        Ok(())
    }

    fn attribute_in(&mut self) -> Res<()> {
        self.i -= 1;
        self.attribute()
    }

    fn print(&mut self) -> Res<()> {
        let mut l = Vec::new();
        let mut goes_on = false;
        while !self.at_end() && !self.is("else") {
            if self.sign(",") {
                l.push(Expr::Const(Value::Text("\t".into())));
                goes_on = true;
            } else if self.sign(";") {
                goes_on = true;
            } else {
                l.push(self.expr()?);
                goes_on = false;
            }
        }
        self.push(Step::Print(l, goes_on));
        Ok(())
    }

    fn if_(&mut self) -> Res<()> {
        self.i += 1;
        let e = self.expr()?;
        let u = self.push(Step::Unless(e, 0));
        // "If a GoTo b" needs no Then.
        if !self.word("then") && !self.is("goto") && !self.at_end() {
            return Err("\"Then\" is missing".into());
        }
        if self.at_end() && *self.peek() == Token::End {
            self.blocks.push(Block::If(Some(u), Vec::new()));
            return Ok(());
        }
        // All on one line.
        let before = self.blocks.len();
        self.branch()?;
        if self.word("else") {
            let done = self.push(Step::Jump(0));
            self.land_all(vec![u]);
            self.branch()?;
            self.land_all(vec![done]);
        } else {
            self.land_all(vec![u]);
        }
        if self.blocks.len() != before {
            return Err("The end of a block is missing on this line".into());
        }
        Ok(())
    }

    /// The statements after Then or Else on one line.
    fn branch(&mut self) -> Res<()> {
        loop {
            match self.peek() {
                Token::End => return Ok(()),
                Token::Colon => self.i += 1,
                // Then 100: a jump.
                Token::Whole(..) => self.jump_to(Step::Jump(0), 0)?,
                _ if self.is("else") => return Ok(()),
                _ if self.is("end") && self.is_at(1, "if") => {
                    self.i += 2;
                    return Ok(());
                }
                _ => self.one()?,
            }
        }
    }

    fn end_if(&mut self) -> Res<()> {
        let Some(Block::If(skip, exits)) = self.blocks.pop() else { return Err("\"End If\" has no If".into()) };
        self.land_all(skip.into_iter().chain(exits).collect());
        Ok(())
    }

    /// The condition for one more round.
    fn loop_test(&mut self) -> Res<Expr> {
        let until = self.is("until");
        self.i += 1;
        let e = self.expr()?;
        // "Until" ends for all that is not zero.
        Ok(if until { Expr::Two(Op2::Eq, Box::new(Expr::Call(Box::new(Expr::Name("cbool".into(), Cell::new(Where::Unknown))), vec![Arg { name: None, value: Some(e) }])), Box::new(Expr::Const(Value::Bool(false)))) } else { e })
    }

    fn for_(&mut self) -> Res<()> {
        self.i += 1;
        let place = self.place();
        let each = self.word("each");
        let var = self.primary()?;
        if each {
            self.need_word("in")?;
            let list = self.expr()?;
            let start = self.push(Step::Each { var: var.clone(), list, place, end: 0 });
            self.blocks.push(Block::For { var, place, start, each, exits: Vec::new() });
            return Ok(());
        }
        self.need("=")?;
        let from = self.expr()?;
        self.need_word("to")?;
        let to = self.expr()?;
        let step = if self.word("step") { Some(self.expr()?) } else { None };
        let start = self.push(Step::For { var: var.clone(), from, to, step, place, end: 0 });
        self.blocks.push(Block::For { var, place, start, each, exits: Vec::new() });
        Ok(())
    }

    fn next_(&mut self) -> Res<()> {
        self.i += 1;
        loop {
            let named = if self.at_end() { None } else { Some(self.primary()?) };
            let Some(Block::For { var, place, start, each, exits }) = self.blocks.pop() else { return Err("\"Next\" has no For".into()) };
            if let (Some(Expr::Name(a, _)), Expr::Name(b, _)) = (&named, &var) {
                if a != b {
                    return Err(format!("\"Next {a}\" does not go with \"For {b}\""));
                }
            }
            self.push(if each { Step::EachNext { var, place, body: start + 1 } } else { Step::Next { var, place, body: start + 1 } });
            self.land_all(exits.into_iter().chain([start]).collect());
            if !self.sign(",") {
                return Ok(());
            }
        }
    }

    fn case(&mut self) -> Res<()> {
        self.i += 1;
        let done = match self.blocks.last() {
            Some(Block::Select(_, Some(_), _)) => Some(self.push(Step::Jump(0))),
            Some(Block::Select(..)) => None,
            _ => return Err("\"Case\" has no Select".into()),
        };
        let mut place = 0;
        let mut skip = None;
        if let Some(Block::Select(p, s, exits)) = self.blocks.last_mut() {
            place = *p;
            skip = s.take();
            exits.extend(done);
        }
        self.land_all(skip.into_iter().collect());
        let mut tests = Vec::new();
        if self.word("else") {
            // A case that always holds.
            let one = || Expr::Const(Value::Int(1));
            let _ = one;
        } else {
            loop {
                let op = |p: &mut Parser| -> Option<Op2> {
                    let o = match p.peek() {
                        Token::Sign("=") => Op2::Eq,
                        Token::Sign("<>") => Op2::Ne,
                        Token::Sign("<") => Op2::Lt,
                        Token::Sign(">") => Op2::Gt,
                        Token::Sign("<=") => Op2::Le,
                        Token::Sign(">=") => Op2::Ge,
                        _ => return None,
                    };
                    p.i += 1;
                    Some(o)
                };
                let is = self.is("is") && self.word("is");
                if let Some(o) = op(self) {
                    tests.push(Test::Is(o, self.expr()?));
                } else if is {
                    return Err("A comparison is missing after \"Is\"".into());
                } else {
                    let a = self.expr()?;
                    tests.push(if self.word("to") { Test::Range(a, self.expr()?) } else { Test::Is(Op2::Eq, a) });
                }
                if !self.sign(",") {
                    break;
                }
            }
        }
        let c = self.push(Step::Case(place, tests, 0));
        if let Some(Block::Select(_, s, _)) = self.blocks.last_mut() {
            *s = Some(c);
        }
        Ok(())
    }

    fn on(&mut self) -> Res<()> {
        self.i += 1;
        let _ = self.word("local");
        if self.word("error") {
            if self.word("resume") {
                self.need_word("next")?;
                self.push(Step::OnErrorNext);
                return Ok(());
            }
            self.need_word("goto")?;
            if self.sign("-") {
                self.i += 1;
                self.push(Step::OnErrorClear);
                return Ok(());
            }
            if matches!(self.peek(), Token::Whole(0, _)) {
                self.i += 1;
                self.push(Step::OnErrorOff);
                return Ok(());
            }
            return self.jump_to(Step::OnError(0), 0);
        }
        let e = self.expr()?;
        let sub = self.is("gosub");
        self.i += 1;
        let mut labels: Vec<Rc<str>> = Vec::new();
        loop {
            labels.push(match self.next() {
                Token::Word(w, _) => low(&w),
                Token::Whole(n, _) => n.to_string().into(),
                _ => return Err("A label is missing".into()),
            });
            if !self.sign(",") {
                break;
            }
        }
        let line = self.line();
        let at = self.push(Step::OnValue(e, vec![0; labels.len()], sub));
        self.jumps.extend(labels.into_iter().enumerate().map(|(k, l)| (at, k, l, line)));
        Ok(())
    }

    fn redim(&mut self, keep: bool) -> Res<()> {
        let mut out = Vec::new();
        loop {
            let mut target = match self.peek() {
                Token::Sign(".") => Expr::With(self.withs.last().copied().ok_or("A name is missing")?),
                _ => Expr::Name(low(&self.name()?.0), Cell::new(Where::Unknown)),
            };
            while self.sign(".") {
                target = Expr::Member(Box::new(target), low(&self.name()?.0));
            }
            self.need("(")?;
            let dims = Some(self.bounds()?);
            let ty = if self.word("as") { self.type_name()? } else { Type::Variant };
            let mut v = Var { name: "".into(), ty, dims, new: false, constant: None, fixed: false, events: false };
            // ReDim can also make a variable.
            if let Expr::Name(n, _) = &target {
                v.name = n.clone();
                if !self.names.contains_key(n) && !self.unit.vars.iter().any(|g| g.name == *n) {
                    self.names.insert(n.clone(), self.vars.len() as u32);
                    self.vars.push(Var { dims: Some(Vec::new()), ..v.clone() });
                }
            }
            out.push((target, v));
            if !self.sign(",") {
                self.push(Step::ReDim(keep, out));
                return Ok(());
            }
        }
    }

    /// A value for a variable, or a call.
    fn other(&mut self) -> Res<()> {
        let from = self.i;
        // "MsgBox .Name" in a With: the space says that the point begins a value.
        if let Some(k) = self.with_value(from) {
            let cut = std::mem::replace(&mut self.t[k], Token::End);
            let head = self.primary();
            self.t[k] = cut;
            self.i = k;
            let args = self.args(false)?;
            self.push(Step::Do(Expr::Call(Box::new(head?), args)));
            return Ok(());
        }
        let e = self.primary()?;
        if self.sign("=") {
            let v = self.expr()?;
            self.push(Step::Let(e, v));
            return Ok(());
        }
        if self.at_end() || self.is("else") {
            self.push(Step::Do(called(e)));
            return Ok(());
        }
        // The values stand without brackets. "f (a), b" and "f (a) & b" begin with a bracket that belongs to the first value.
        let (end, stop) = (self.i, self.i);
        let bracket = (from + 1..end).rev().find(|k| self.t[*k] == Token::Sign("(") && self.at[*k].1 && self.closes(*k) == Some(end - 1));
        let head = match bracket {
            Some(k) => {
                let cut = std::mem::replace(&mut self.t[k], Token::End);
                self.i = from;
                let head = self.primary();
                self.t[k] = cut;
                self.i = k;
                head?
            }
            None => {
                self.i = stop;
                e
            }
        };
        let args = self.args(false)?;
        self.push(Step::Do(Expr::Call(Box::new(head), args)));
        Ok(())
    }

    /// The point that begins the first value of a call without brackets.
    fn with_value(&self, from: usize) -> Option<usize> {
        let Some(Token::Word(first, _)) = self.t.get(from).filter(|_| !self.withs.is_empty()) else { return None };
        let first = low(first);
        if self.names.contains_key(&first) || self.unit.vars.iter().any(|v| v.name == first) {
            return None;
        }
        let k = (from + 1..self.t.len()).find(|k| !matches!(&self.t[*k], Token::Word(..)) && (!matches!(&self.t[*k], Token::Sign(".")) || self.at[*k].1))?;
        (self.t[k] == Token::Sign(".") && self.at[k].0 == self.at[k - 1].0).then_some(k)
    }

    /// The bracket that closes the one at `k`.
    fn closes(&self, k: usize) -> Option<usize> {
        let mut deep = 0;
        for (i, t) in self.t.iter().enumerate().skip(k) {
            match t {
                Token::Sign("(") => deep += 1,
                Token::Sign(")") => {
                    deep -= 1;
                    if deep == 0 {
                        return Some(i);
                    }
                }
                Token::End => return None,
                _ => {}
            }
        }
        None
    }

    /// Values with commas between them: up to the bracket, or up to the end of the statement.
    fn args(&mut self, bracket: bool) -> Res<Vec<Arg>> {
        let mut out = Vec::new();
        if bracket && self.sign(")") {
            return Ok(out);
        }
        loop {
            let done = |p: &Parser| if bracket { matches!(p.peek(), Token::Sign(")")) } else { p.at_end() || p.is("else") };
            if done(self) || matches!(self.peek(), Token::Sign(",")) {
                out.push(Arg { name: None, value: None });
            } else {
                let name = match (self.peek(), self.ahead(1)) {
                    (Token::Word(w, _), Token::Sign(":=")) => Some(low(w)),
                    _ => None,
                };
                self.i += if name.is_some() { 2 } else { 0 };
                let _ = self.is("byval") && self.word("byval");
                out.push(Arg { name, value: Some(self.expr()?) });
            }
            if self.sign(",") || self.sign(";") {
                continue;
            }
            if bracket {
                self.need(")")?;
            }
            return Ok(out);
        }
    }

    // ------------------------------------------------------------ expressions

    fn expr(&mut self) -> Res<Expr> {
        self.level(0)
    }

    fn level(&mut self, least: u8) -> Res<Expr> {
        self.deep += 1;
        if self.deep > DEEP {
            return Err("The brackets are too deep".into());
        }
        let mut a = if self.is("not") {
            self.i += 1;
            Expr::Not(Box::new(self.level(6)?))
        } else {
            self.unary()?
        };
        while let Some((op, power)) = self.operator().filter(|o| o.1 >= least) {
            self.i += 1;
            let b = if op == Op2::Pow { self.power()? } else { self.level(power + 1)? };
            a = Expr::Two(op, Box::new(a), Box::new(b));
        }
        self.deep -= 1;
        Ok(a)
    }

    fn power(&mut self) -> Res<Expr> {
        if self.sign("-") {
            return Ok(Expr::Neg(Box::new(self.power()?)));
        }
        let _ = self.sign("+");
        self.primary()
    }

    fn unary(&mut self) -> Res<Expr> {
        if self.sign("-") {
            // The power comes before the sign.
            let a = self.level(13)?;
            return Ok(match a {
                Expr::Const(Value::Int(n)) if n != i16::MIN => Expr::Const(Value::Int(-n)),
                Expr::Const(Value::Double(n)) => Expr::Const(Value::Double(-n)),
                a => Expr::Neg(Box::new(a)),
            });
        }
        if self.sign("+") {
            return self.level(13);
        }
        self.primary()
    }

    /// The operator that comes next and how strongly it binds.
    fn operator(&self) -> Option<(Op2, u8)> {
        Some(match self.peek() {
            Token::Sign(s) => match *s {
                "^" => (Op2::Pow, 13),
                "*" => (Op2::Mul, 11),
                "/" => (Op2::Div, 11),
                "\\" => (Op2::IntDiv, 10),
                "+" => (Op2::Add, 8),
                "-" => (Op2::Sub, 8),
                "&" => (Op2::Join, 7),
                "=" => (Op2::Eq, 6),
                "<>" => (Op2::Ne, 6),
                "<" => (Op2::Lt, 6),
                ">" => (Op2::Gt, 6),
                "<=" => (Op2::Le, 6),
                ">=" => (Op2::Ge, 6),
                _ => return None,
            },
            Token::Word(w, _) => match w.len() {
                2..=4 => match &*low(w) {
                    "mod" => (Op2::Mod, 9),
                    "like" => (Op2::Like, 6),
                    "is" => (Op2::Is, 6),
                    "and" => (Op2::And, 4),
                    "or" => (Op2::Or, 3),
                    "xor" => (Op2::Xor, 2),
                    "eqv" => (Op2::Eqv, 1),
                    "imp" => (Op2::Imp, 0),
                    _ => return None,
                },
                _ => return None,
            },
            _ => return None,
        })
    }

    fn primary(&mut self) -> Res<Expr> {
        let mut e = match self.next() {
            Token::Whole(n, c) => Expr::Const(match c {
                '^' => Value::LongLong(n),
                '&' => Value::Long(n as i32),
                _ => i16::try_from(n).map(Value::Int).unwrap_or_else(|_| i32::try_from(n).map(Value::Long).unwrap_or(Value::LongLong(n))),
            }),
            Token::Real(n, c) => Expr::Const(match c {
                '!' => Value::Single(n as f32),
                '@' => Value::Currency((n * 10_000.0).round() as i64),
                _ => Value::Double(n),
            }),
            Token::Text(t) => Expr::Const(Value::text(t)),
            Token::Date(t) => Expr::Const(Value::Date(super::value::date_of_literal(&t).ok_or_else(|| format!("#{t}# is no date"))?)),
            Token::Square(t) => {
                // A name with other signs in it; [A1] is a cell.
                let n = low(&t);
                if !self.unit.vba || self.names.contains_key(&n) || self.unit.vars.iter().any(|v| v.name == n) { Expr::Name(n, Cell::new(Where::Unknown)) } else { Expr::Square(t) }
            }
            Token::Sign("(") => {
                let e = self.expr()?;
                self.need(")")?;
                Expr::Group(Box::new(e))
            }
            Token::Sign(".") | Token::Sign("!") if !self.withs.is_empty() => {
                self.i -= 1;
                Expr::With(self.withs.last().copied().unwrap_or(0))
            }
            Token::Word(w, '$') if w.eq_ignore_ascii_case("date") || w.eq_ignore_ascii_case("time") => Expr::Name(format!("{}$", low(&w)).into(), Cell::new(Where::Unknown)),
            Token::Word(w, _) => match &*low(&w) {
                "true" => Expr::Const(Value::Bool(true)),
                "false" => Expr::Const(Value::Bool(false)),
                "nothing" => Expr::Const(Value::Nothing),
                "null" => Expr::Const(Value::Null),
                "empty" => Expr::Const(Value::Empty),
                "new" => {
                    let mut n = self.name()?.0;
                    while self.sign(".") {
                        n = self.name()?.0;
                    }
                    Expr::New(low(&n))
                }
                "typeof" => {
                    let e = self.primary()?;
                    self.need_word("is")?;
                    let mut n = self.name()?.0;
                    while self.sign(".") {
                        n = self.name()?.0;
                    }
                    Expr::TypeOf(Box::new(e), low(&n))
                }
                "addressof" => {
                    self.name()?;
                    Expr::Const(Value::Long(0))
                }
                "then" | "to" | "step" => {
                    self.i -= 1;
                    return Err("A value is missing".into());
                }
                n => Expr::Name(n.into(), Cell::new(Where::Unknown)),
            },
            _ => {
                self.i -= 1;
                return Err("A value is missing".into());
            }
        };
        loop {
            if self.sign("(") {
                let args = self.args(true)?;
                e = Expr::Call(Box::new(e), args);
            } else if matches!(self.peek(), Token::Sign(".")) && matches!(self.ahead(1), Token::Word(..) | Token::Square(_)) {
                self.i += 1;
                e = Expr::Member(Box::new(e), low(&self.name()?.0));
            } else if matches!(self.peek(), Token::Sign("!")) && matches!(self.ahead(1), Token::Word(..) | Token::Square(_)) {
                self.i += 1;
                e = Expr::Key(Box::new(e), self.name()?.0);
            } else {
                return Ok(e);
            }
        }
    }
}

/// A name that stands alone as a statement is a call.
fn called(e: Expr) -> Expr {
    match e {
        e @ Expr::Call(..) => e,
        e => Expr::Call(Box::new(e), Vec::new()),
    }
}
