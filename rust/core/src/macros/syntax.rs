//! What the parser makes of a Basic text. A procedure is a list of steps; loops and conditions are jumps in it, so that GoTo,
//! GoSub and Resume need nothing more.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Type {
    Variant,
    Bool,
    Byte,
    Int,
    Long,
    LongLong,
    Single,
    Double,
    Currency,
    Date,
    Text,
    /// Text of one length.
    Fixed(u32),
    Object,
    Named(Rc<str>),
}

/// Where a name was found. It stays with the name, because a name in a text always means the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Where {
    Unknown,
    Local(u32),
    /// A variable of a module.
    Global(u32, u32),
    /// A procedure of a module.
    Proc(u32, u32),
    /// A member of an Enum.
    Number(i64),
    /// A module.
    Unit(u32),
    Builtin,
    /// The document gives it.
    Host,
    /// A member of the sheet or the document that the module belongs to.
    Own,
    Me,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Op2 {
    Pow,
    Mul,
    Div,
    IntDiv,
    Mod,
    Add,
    Sub,
    Join,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    Like,
    Is,
    And,
    Or,
    Xor,
    Eqv,
    Imp,
}

#[derive(Clone, Debug)]
pub(super) enum Expr {
    Const(super::value::Value),
    Name(Rc<str>, Cell<Where>),
    /// None: a member of the object of With, which the numbered place holds.
    Member(Box<Expr>, Rc<str>),
    With(u32),
    Call(Box<Expr>, Vec<Arg>),
    /// a!b
    Key(Box<Expr>, Rc<str>),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Two(Op2, Box<Expr>, Box<Expr>),
    New(Rc<str>),
    TypeOf(Box<Expr>, Rc<str>),
    /// [A1:B2]
    Square(Rc<str>),
    /// An expression in brackets: it is given by value.
    Group(Box<Expr>),
}

#[derive(Clone, Debug)]
pub(super) struct Arg {
    pub name: Option<Rc<str>>,
    pub value: Option<Expr>,
}

#[derive(Clone, Debug)]
pub(super) struct Var {
    pub name: Rc<str>,
    pub ty: Type,
    /// The bounds of an array; an empty list: they come later.
    pub dims: Option<Vec<(Option<Expr>, Expr)>>,
    pub new: bool,
    pub constant: Option<Expr>,
    /// It keeps its value from call to call.
    pub fixed: bool,
    pub events: bool,
}

#[derive(Clone, Debug)]
pub(super) enum Test {
    Is(Op2, Expr),
    Range(Expr, Expr),
}

#[derive(Clone, Debug)]
pub(super) enum Step {
    Let(Expr, Expr),
    Set(Expr, Expr),
    /// LSet (false) and RSet (true).
    Align(bool, Expr, Expr),
    /// Mid(a, start, length) = b
    Mid(Expr, Expr, Option<Expr>, Expr),
    Do(Expr),
    Dim(Vec<Var>),
    ReDim(bool, Vec<(Expr, Var)>),
    Erase(Vec<Expr>),
    Jump(usize),
    Unless(Expr, usize),
    For { var: Expr, from: Expr, to: Expr, step: Option<Expr>, place: u32, end: usize },
    Next { var: Expr, place: u32, body: usize },
    Each { var: Expr, list: Expr, place: u32, end: usize },
    EachNext { var: Expr, place: u32, body: usize },
    Select(Expr, u32),
    Case(u32, Vec<Test>, usize),
    With(Expr, u32),
    /// On Error GoTo a step.
    OnError(usize),
    OnErrorNext,
    OnErrorOff,
    OnErrorClear,
    Resume(Option<usize>),
    ResumeNext,
    GoSub(usize),
    Return,
    /// On x GoTo or GoSub.
    OnValue(Expr, Vec<usize>, bool),
    Exit,
    End,
    Raise(Expr),
    Event(Rc<str>, Vec<Arg>),
    /// The values, and whether the next Print goes on in the same line.
    Print(Vec<Expr>, bool),
    /// A statement for files, by its name.
    Files(&'static str),
}

#[derive(Clone, Debug)]
pub(super) struct Param {
    pub name: Rc<str>,
    pub ty: Type,
    pub by_ref: bool,
    pub optional: bool,
    pub default: Option<Expr>,
    pub array: bool,
    /// It takes all values that are left.
    pub rest: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ProcKind {
    Sub,
    Function,
    Get,
    Let,
    Set,
}

#[derive(Debug)]
pub(super) struct Proc {
    pub name: Rc<str>,
    pub kind: ProcKind,
    pub public: bool,
    pub params: Vec<Param>,
    pub steps: Vec<Step>,
    /// The line of each step in its module, and the last line number that the text gives before it.
    pub lines: Vec<(u32, u32)>,
    /// The names of the variables; a name without a Dim joins when it is met.
    pub names: RefCell<HashMap<Rc<str>, u32>>,
    pub vars: Vec<Var>,
    /// Places for loops, Select and With.
    pub places: u32,
    pub statics: RefCell<HashMap<u32, super::value::Slot>>,
}

#[derive(Debug, Default)]
pub(super) struct Record {
    pub name: Rc<str>,
    pub fields: Vec<Var>,
}

/// One module.
#[derive(Debug, Default)]
pub(super) struct Unit {
    pub name: Rc<str>,
    pub class: bool,
    pub explicit: bool,
    pub text_compare: bool,
    /// "Option Compatible" of LibreOffice.
    pub compatible: bool,
    pub base: i32,
    /// The rules of Visual Basic, not those of LibreOffice.
    pub vba: bool,
    pub vars: Vec<Var>,
    pub procs: Vec<Rc<Proc>>,
    pub records: Vec<Rc<Record>>,
    pub enums: Vec<(Rc<str>, i64)>,
    pub enum_names: Vec<Rc<str>>,
    pub declared: Vec<Rc<str>>,
    /// The member that counts when only the object is named, and the one that For Each uses.
    pub default: Option<Rc<str>>,
    pub predeclared: bool,
    /// Procedures that a key starts with Ctrl (a capital letter: with Shift too).
    pub keys: Vec<(Rc<str>, char)>,
}

/// Names count without their letter case.
pub(super) fn low(s: &str) -> Rc<str> {
    if s.chars().any(char::is_uppercase) { s.to_lowercase().into() } else { s.into() }
}
