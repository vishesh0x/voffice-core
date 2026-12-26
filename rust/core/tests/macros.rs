//! The macro engine: the language, its functions, its errors and its limits.

use documents_core::macros::policy::*;
use documents_core::macros::{self, *};
use std::sync::{Arc, Mutex};

/// Answers each message with "Yes" and each question with "42", and keeps what was asked.
#[derive(Clone, Default)]
struct Seen(Arc<Mutex<Vec<String>>>, bool);

impl Screen for Seen {
    fn message(&mut self, m: &Message) -> Answer {
        self.0.lock().unwrap().push(format!("{}|{}|{:?}|{:?}|{}", m.text, m.title, m.buttons, m.sign, m.first));
        Answer::Yes
    }
    fn ask(&mut self, text: &str, title: &str, now: &str) -> Option<String> {
        self.0.lock().unwrap().push(format!("{text}|{title}|{now}"));
        Some("42".into())
    }
    fn go_on(&mut self) -> bool {
        !self.1
    }
}

fn module(name: &str, kind: ModuleKind, text: &str) -> Module {
    Module { name: name.into(), kind, text: text.into(), ..Default::default() }
}

fn project(language: Language, modules: Vec<Module>) -> Project {
    Project { language, name: "Test".into(), modules, ..Default::default() }
}

fn run_all(p: &Project, limits: Limits) -> Outcome {
    macros::run(&Start { limits, ..Start::new(p, &yes(p), "", "Main") }, Box::new(Seen::default()))
}

/// The lines that a procedure "Main" prints.
fn vba(text: &str) -> Vec<String> {
    let o = run_all(&project(Language::Vba, vec![module("Module1", ModuleKind::Code, text)]), Limits::default());
    assert_eq!(o.failure, None, "{:?}", o.printed);
    o.printed
}

/// Each line is an expression and what Debug.Print shows for it.
fn shows(list: &[(&str, &str)]) {
    let body: String = list.iter().map(|(e, _)| format!("Debug.Print {e}\n")).collect();
    let got = vba(&format!("Sub Main()\n{body}End Sub\n"));
    for ((e, want), got) in list.iter().zip(&got) {
        assert_eq!(got, want, "{e}");
    }
    assert_eq!(got.len(), list.len());
}

#[test]
fn numbers_work_as_in_visual_basic() {
    shows(&[
        ("7 \\ 2", "3"),
        ("-7 \\ 2", "-3"),
        ("-7 Mod 3", "-1"),
        ("2 ^ 3 ^ 2", "64"),
        ("-2 ^ 2", "-4"),
        ("2 ^ -1", "0.5"),
        ("10 / 4", "2.5"),
        ("1 / 3", "0.333333333333333"),
        ("1 / 30", "3.33333333333333E-02"),
        ("1E15", "1E+15"),
        ("100000000000000#", "100000000000000"),
        ("CInt(2.5)", "2"),
        ("CInt(3.5)", "4"),
        ("CLng(-2.5)", "-2"),
        ("5.5 \\ 2", "3"),
        ("Round(2.675, 2)", "2.68"),
        ("Round(0.5)", "0"),
        ("Int(-2.5)", "-3"),
        ("Fix(-2.5)", "-2"),
        ("True + 1", "0"),
        ("\"3\" + 4", "7"),
        ("\"3\" + \"4\"", "34"),
        ("\"3\" & 4", "34"),
        ("&HFF", "255"),
        ("&HFFFF", "-1"),
        ("&HFFFF&", "65535"),
        ("&O17", "15"),
        ("Hex(255) & Hex(-1)", "FFFFFF"),
        ("Oct(8)", "10"),
        ("Not 5", "-6"),
        ("5 And 3", "1"),
        ("5 Or 3", "7"),
        ("5 Xor 3", "6"),
        ("True And 5 > 3", "True"),
        ("Not True", "False"),
        ("3 < 5 = True", "True"),
        ("TypeName(1 + 1)", "Integer"),
        ("TypeName(1 + 1&)", "Long"),
        ("TypeName(1 / 1)", "Double"),
        ("TypeName(1@ * 2)", "Currency"),
        ("CCur(1) / 3", "0.333333333333333"),
        ("CCur(1.23456)", "1.2346"),
        ("Val(\"12abc\")", "12"),
        ("Val(\" 1 2.5e1x\")", "125"),
        ("Val(\"&H1F\")", "31"),
        ("Sgn(-3) & Abs(-3)", "-13"),
        ("Sqr(16)", "4"),
        ("RGB(255, 128, 0)", "33023"),
        ("Null & \"a\"", "a"),
        ("IsNull(Null + 1)", "True"),
        ("CDbl(\"1,234.5\")", "1234.5"),
    ]);
}

#[test]
fn texts_work_as_in_visual_basic() {
    shows(&[
        ("Left(\"hello\", 2) & Right(\"hello\", 2) & Mid(\"hello\", 3, 1)", "helol"),
        ("InStr(\"hello\", \"l\")", "3"),
        ("InStr(4, \"hello\", \"l\")", "4"),
        ("InStr(1, \"HELLO\", \"l\", vbTextCompare)", "3"),
        ("InStrRev(\"hello\", \"l\")", "4"),
        ("InStrRev(\"hello\", \"l\", 3)", "3"),
        ("Replace(\"aXbXc\", \"X\", \"-\", 1, 1)", "a-bXc"),
        ("UCase(\"ab\") & LCase(\"CD\")", "ABcd"),
        ("\"[\" & Trim(\"  a  \") & \"]\"", "[a]"),
        ("Str(5) & Str(-5) & Str(0.5)", " 5-5 .5"),
        ("String(3, \"ab\") & Space(1) & \"|\"", "aaa |"),
        ("StrReverse(\"abc\")", "cba"),
        ("Asc(\"A\") & Chr(66)", "65B"),
        ("Join(Split(\"a,b,c\", \",\"), \"+\")", "a+b+c"),
        ("UBound(Split(\"\", \",\"))", "-1"),
        ("UBound(Split(\"a,b,c\", \",\", 2))", "1"),
        ("Join(Filter(Array(\"ab\", \"cd\", \"ae\"), \"a\"), \"/\")", "ab/ae"),
        ("StrComp(\"a\", \"B\", vbTextCompare)", "-1"),
        ("StrConv(\"the new world\", vbProperCase)", "The New World"),
        ("\"a\" Like \"[a-c]\"", "True"),
        ("\"aM5b\" Like \"a[L-P]#[!c-e]\"", "True"),
        ("\"BAT123khg\" Like \"B?T*\"", "True"),
        ("\"a*b\" Like \"a[*]b\"", "True"),
        ("\"abc\" < \"abd\"", "True"),
        ("\"a\" = \"A\"", "False"),
        ("Len(\"h\u{e9}llo\")", "5"),
        ("Format(1234.5, \"#,##0.00\")", "1,234.50"),
        ("Format(0.256, \"0.0%\")", "25.6%"),
        ("Format(5, \"000\")", "005"),
        ("Format(\"abc\", \">\")", "ABC"),
        ("Format(\"12\", \"@@@@\")", "  12"),
        ("Format(1234.5, \"Standard\") & Format(0, \"Yes/No\")", "1,234.50No"),
        ("FormatNumber(-1234.567, 1)", "-1,234.6"),
    ]);
}

#[test]
fn dates_work_as_in_visual_basic() {
    shows(&[
        ("#12/26/2026#", "26/12/2026"),
        ("DateSerial(2026, 2, 30)", "02/03/2026"),
        ("DateSerial(2026, 14, 1)", "01/02/2027"),
        ("DateAdd(\"m\", 1, #1/31/2026#)", "28/02/2026"),
        ("DateAdd(\"h\", 25, #1/31/2026#)", "01/02/2026 01:00:00"),
        ("DateDiff(\"d\", #1/1/2026#, #12/31/2026#)", "364"),
        ("DateDiff(\"m\", #1/31/2026#, #2/1/2026#)", "1"),
        ("DateDiff(\"ww\", #12/26/2026#, #12/27/2026#)", "1"),
        ("DatePart(\"ww\", #1/4/2026#)", "2"),
        ("DatePart(\"ww\", #1/1/2027#, vbMonday, vbFirstFourDays)", "53"),
        ("Weekday(#12/26/2026#)", "7"),
        ("Weekday(#12/26/2026#, vbMonday)", "6"),
        ("WeekdayName(1) & MonthName(12, True)", "SundayDec"),
        ("Format(#12/26/2026 14:05:09#, \"yyyy-mm-dd hh:nn:ss\")", "2026-12-26 14:05:09"),
        ("Format(#12/26/2026#, \"dddd, d mmmm yyyy\")", "Saturday, 26 December 2026"),
        ("Format(#2:05:00 PM#, \"h:mm AM/PM\")", "2:05 PM"),
        ("CDate(\"26/12/2026\") - CDate(\"25/12/2026\")", "1"),
        ("CDate(\"12/26/2026\")", "26/12/2026"),
        ("CDbl(#12/30/1899 6:00:00 AM#)", "0.25"),
        ("TypeName(#1/1/2026# + 1)", "Date"),
        ("IsDate(\"31/02/2026\") & IsDate(\"26 Dec 2026\")", "FalseTrue"),
        ("TimeSerial(1, 90, 0)", "02:30:00"),
        ("Year(#12/26/2026#) & Hour(#1:30 PM#)", "202613"),
    ]);
}

#[test]
fn loops_and_conditions_work() {
    let got = vba(
        "Option Explicit
Sub Main()
    Dim i As Integer, s As String, x
    For i = 1 To 10 Step 3: s = s & i & \",\": Next i
    Debug.Print s; i
    For i = 3 To 1 Step -1
        If i = 2 Then Exit For
    Next
    Debug.Print i
    Do While i < 5
        i = i + 1
        If i = 4 Then Exit Do
    Loop
    Debug.Print i
    Do: i = i - 1: Loop Until i = 0
    Debug.Print i
    While i < 3: i = i + 1: Wend
    Select Case i
        Case 1, 2: s = \"low\"
        Case 3 To 5, Is > 100: s = \"mid\"
        Case Else: s = \"else\"
    End Select
    Debug.Print s
    If i = 1 Then
        s = \"1\"
    ElseIf i = 3 Then
        s = \"3\"
    Else
        s = \"x\"
    End If
    Debug.Print s
    If i > 5 Then Debug.Print \"no\" Else Debug.Print \"yes\": Debug.Print \"also\"
    For Each x In Array(1, \"b\", 3.5)
        s = s & x
    Next x
    Debug.Print s
    GoSub part
    Debug.Print s
    On 2 GoTo one, two
one: Debug.Print \"one\"
two: Debug.Print \"two\"
    Exit Sub
part:
    s = \"sub\"
    Return
End Sub",
    );
    assert_eq!(got, ["1,4,7,10, 13", "2", "4", "0", "mid", "3", "yes", "also", "31b3.5", "sub", "two"]);
}

#[test]
fn procedures_take_values_by_reference_and_by_value() {
    let got = vba(
        "Type Point
    X As Long
    Name As String * 3
    Tags(2) As String
End Type
Enum Color
    Red = 5
    Green
    Blue = Red * 2
End Enum
Const Big = 10, Name1 = \"n\" & Big
Dim count As Long
Sub Add(ByRef a, ByVal b As Long, Optional c As Long = 5, Optional d)
    a = a + b + c
    b = 0
    If IsMissing(d) Then count = count + 1
End Sub
Function Fact(n As Long) As Double
    If n <= 1 Then Fact = 1 Else Fact = n * Fact(n - 1)
End Function
Function Sum(ParamArray v()) As Double
    Dim x
    For Each x In v: Sum = Sum + x: Next
End Function
Function Twice(ByVal s As String) As String()
    Dim r(1) As String
    r(0) = s: r(1) = s & s
    Twice = r
End Function
Sub Bump(ByRef n As Long)
    n = n + 1
End Sub
Static Function Calls()
    Static n As Long
    n = n + 1
    Calls = n
End Function
Sub Main()
    Dim p As Point, q As Point, a(1 To 3) As Long, k, b
    k = 1
    Add k, 2
    Add k, c:=1, b:=1
    Call Add(k, 1, d:=3)
    Add (k), 100
    Debug.Print k; count
    Debug.Print Fact(10)
    Debug.Print Sum(1, 2, 3.5)
    p.X = 3: p.Name = \"abcdef\": p.Tags(1) = \"t\"
    q = p
    q.X = 4: q.Tags(1) = \"u\"
    Debug.Print p.X & p.Name & p.Tags(1) & q.X & q.Tags(1)
    a(2) = 7
    Bump a(2)
    Bump p.X
    Debug.Print a(2) & p.X
    b = a
    b(2) = 0
    Debug.Print a(2) & LBound(b) & UBound(b)
    Debug.Print Twice(\"z\")(1)
    Calls: Calls
    Debug.Print Calls()
    Debug.Print Color.Green & Blue & Name1
    ReDim c(1 To 2, 0 To 1) As Integer
    c(2, 1) = 9
    ReDim Preserve c(1 To 2, 0 To 3)
    Debug.Print c(2, 1) & UBound(c, 2)
    With p
        .X = .X * 2
        Debug.Print .X
    End With
End Sub",
    );
    assert_eq!(got, [" 16  3", "3628800", "6.5", "3abct4u", "84", "813", "zz", "3", "610n10", "93", "8"]);
}

#[test]
fn errors_go_to_their_handlers() {
    let got = vba(
        "Sub Fails()
    Dim a(2)
    a(5) = 1
End Sub
Function Deep(n)
    On Error GoTo bad
    Fails
    Deep = \"no\"
    Exit Function
bad:
    Deep = Err.Number & \": \" & Err.Description
End Function
Sub Main()
    Dim x, n As Integer
    On Error Resume Next
    x = 1 / 0
    Debug.Print Err.Number, Err.Description
    Err.Clear
    n = 40000
    Debug.Print Err.Number
    x = CLng(\"abc\")
    Debug.Print Err.Number
    On Error GoTo 0
    Debug.Print Err.Number
    Debug.Print Deep(1)
    On Error GoTo again
10  x = 0
20  Debug.Print 5 / x
    Debug.Print \"end\"
    On Error GoTo other
    Err.Raise vbObjectError + 5, \"me\", \"my words\"
    Exit Sub
again:
    Debug.Print \"line\" & Erl
    x = 1
    Resume
other:
    Debug.Print Err.Description & Err.Source
    Resume Next
End Sub",
    );
    assert_eq!(got, [" 11 \tDivision by zero", "6", "13", "0", "9: Subscript out of range", "line20", "5", "end", "my wordsme"]);
    let o = run_all(&project(Language::Vba, vec![module("M", ModuleKind::Code, "Sub Main()\n  Inner\nEnd Sub\nSub Inner()\n  Dim c As Collection\n  c.Add 1\nEnd Sub")]), Limits::default());
    let f = o.failure.unwrap();
    assert_eq!((f.number, f.procedure.as_str(), f.line, f.module.as_str()), (91, "inner", 6, "M"));
}

#[test]
fn classes_and_collections_work() {
    let p = project(
        Language::Vba,
        vec![
            module(
                "Animal",
                ModuleKind::Class,
                "Private mName As String
Public Legs As Integer
Public Event Spoke(ByVal what As String)
Private Sub Class_Initialize()
    Legs = 4
End Sub
Private Sub Class_Terminate()
    Debug.Print \"end \" & mName
End Sub
Public Property Get Name() As String
Attribute Name.VB_UserMemId = 0
    Name = mName
End Property
Public Property Let Name(ByVal v As String)
    mName = UCase(v)
End Property
Public Function Speak(Optional n As Integer = 1) As String
    Speak = mName & \" \" & String(n, \"!\")
    RaiseEvent Spoke(Speak)
End Function",
            ),
            module(
                "Watcher",
                ModuleKind::Class,
                "Private WithEvents a As Animal
Public Sub Watch(x As Animal)
    Set a = x
End Sub
Private Sub a_Spoke(ByVal what As String)
    Debug.Print \"heard \" & what
End Sub",
            ),
            module(
                "Module1",
                ModuleKind::Code,
                "Sub Main()
    Dim a As New Animal, b As Animal, w As New Watcher, c As New Collection, d As Object, k
    a.Name = \"cat\"
    w.Watch a
    Debug.Print a.Speak(2) & a.Legs
    Set b = a
    Debug.Print b Is a, TypeName(b), b
    Set b = Nothing
    Debug.Print b Is Nothing
    c.Add 1, \"one\": c.Add \"two\": c.Add a, Before:=1
    Debug.Print c.Count & c(1).Name & c(\"ONE\") & c.Item(3)
    c.Remove 1
    For Each k In c: Debug.Print k: Next
    Set d = CreateObject(\"Scripting.Dictionary\")
    d(\"x\") = 1: d(\"y\") = 2: d(\"x\") = d(\"x\") + 5
    d.Add 5, \"five\"
    If d.Exists(\"y\") And Not d.Exists(\"Y\") Then Debug.Print d.Count & d(\"x\") & d(5)
    d.Remove \"x\"
    Debug.Print Join(d.Keys, \",\") & d.Items()(1)
    Set w = Nothing
    Set b = New Animal
    b.Name = \"dog\"
    Set b = Nothing
    Debug.Print \"last\"
End Sub",
            ),
        ],
    );
    let o = run_all(&p, Limits::default());
    assert_eq!(o.failure, None, "{:?}", o.printed);
    assert_eq!(o.printed, ["heard CAT !!", "CAT !!4", "True\tAnimal\tCAT", "True", "3CAT1two", "1", "two", "36five", "y,5five", "end DOG", "last"]);
}

#[test]
fn a_macro_has_limits_and_no_way_out() {
    let one = |t: &str| project(Language::Vba, vec![module("M", ModuleKind::Code, &format!("Sub Main()\n{t}\nEnd Sub"))]);
    let small = Limits { seconds: 1, memory: 4_000_000 };
    let stop = |t: &str, l: Limits| run_all(&one(t), l).failure.unwrap();
    // On Error cannot catch a limit.
    assert_eq!(stop("On Error Resume Next\nDo: Loop", small).text, "The macro took too long");
    assert_eq!(stop("On Error Resume Next\nDim s: s = \"abcdefgh\"\nDo: s = s & s: Loop", small).text, "The macro needs too much memory");
    let seen = Seen(Default::default(), true);
    assert_eq!({ let p = one("Do: Loop"); macros::run(&Start::new(&p, &yes(&p), "M", "Main"), Box::new(seen)) }.failure.unwrap().text, "The macro was stopped");
    let deep = project(Language::Vba, vec![module("M", ModuleKind::Code, "Sub Main()\nMain\nEnd Sub")]);
    assert_eq!(run_all(&deep, Limits::default()).failure.unwrap().number, 28);
    for t in ["Open \"/etc/passwd\" For Input As #1", "Shell \"ls\"", "Kill \"a\"", "x = Dir(\"*\")", "x = Environ(\"HOME\")", "FileCopy \"a\", \"b\"", "MkDir \"a\"", "x = FileLen(\"a\")"] {
        assert_eq!(stop(t, small).number, 70, "{t}");
    }
    assert_eq!(stop("Set x = CreateObject(\"WScript.Shell\")", small).number, 429);
    assert_eq!(stop("Set x = CreateObject(\"Scripting.FileSystemObject\")", small).number, 429);
    let f = run_all(&project(Language::Vba, vec![module("M", ModuleKind::Code, "Declare PtrSafe Function Beeps Lib \"kernel32\" (ByVal a As Long) As Long\nSub Main()\nBeeps 1\nEnd Sub")]), small).failure.unwrap();
    assert_eq!(f.number, 453);
}

#[test]
fn messages_go_to_the_app() {
    let seen = Seen::default();
    let p = project(Language::Vba, vec![module("M", ModuleKind::Code, "Function Main()\nIf MsgBox(\"Go on?\", vbYesNo + vbQuestion + vbDefaultButton2, \"T\") = vbYes Then Main = InputBox(\"How many\", , 7) + 1\nEnd Function")]);
    let o = macros::run(&Start::new(&p, &yes(&p), "", "main"), Box::new(seen.clone()));
    assert_eq!(o.result.as_deref(), Some("43"));
    assert_eq!(*seen.0.lock().unwrap(), ["Go on?|T|YesNo|Question|1", "How many||7"]);
}

#[test]
fn the_basic_of_libreoffice_has_its_own_rules() {
    let p = project(
        Language::Basic,
        vec![module(
            "Module1",
            ModuleKind::Code,
            "REM a macro
Option Explicit
Sub Main
    Dim a(2) As Integer, b, i%
    a(1) = 5
    b = a
    b(1) = 6 ' the same array
    Print a(1)
    For i = LBound(a) To UBound(a) : b(i) = i : Next i
    Print Join(Array(\"x\", 1 / 30), \";\")
    Print RGB(1, 2, 3)
End Sub",
        )],
    );
    let o = run_all(&p, Limits::default());
    assert_eq!(o.failure, None);
    assert_eq!(o.printed, ["6", "x;0.0333333333333333", "66051"]);
}

#[test]
fn faults_in_the_text_name_their_line() {
    let bad = |t: &str| {
        let f = macros::check(&project(Language::Vba, vec![module("M", ModuleKind::Code, t)])).unwrap();
        (f.line, f.text)
    };
    assert_eq!(bad("Sub A()\n  If x Then\nEnd Sub").1, "The end of a block is missing (If, For, Do, Select or With)");
    assert_eq!(bad("Sub A()\n  x = (1 + 2\nEnd Sub"), (2, "\")\" is missing".into()));
    assert_eq!(bad("Sub A()\n  GoTo there\nEnd Sub").1, "The label \"there\" of line 2 is not there");
    let l = macros::list(&project(Language::Vba, vec![module("M", ModuleKind::Code, "Sub DoIt()\nAttribute DoIt.VB_ProcData.VB_Invoke_Func = \"K\\n14\"\nEnd Sub\nPrivate Sub No()\nEnd Sub\nSub Takes(a)\nEnd Sub\nFunction F()\nEnd Function")]));
    assert_eq!(l, [Macro { library: String::new(), module: "M".into(), name: "DoIt".into(), key: Some('K') }]);
}

/// The person says yes for the macros.
fn yes(p: &Project) -> Permit {
    Policy::default().allow(p, false)
}

#[test]
fn macros_are_off_until_the_person_says_yes() {
    let one = |t: &str| project(Language::Vba, vec![module("M", ModuleKind::Code, &format!("Function Main()\n{t}\nEnd Function"))]);
    let p = one("Main = 5");
    let mut all = Policy::default();
    assert_eq!((all.answered(&p), all.permit(&p)), (Answered::Off, None));
    assert_eq!(all.answered(&Project::default()), Answered::Nothing);
    let permit = all.allow(&p, false);
    assert_eq!((all.answered(&p), all.permit(&p).as_ref(), all.to_text().as_str()), (Answered::Allowed, Some(&permit), ""));
    all.closed(&p);
    assert_eq!(all.answered(&p), Answered::Off);

    // For always: the next start of the app knows it, and a change of one letter asks again.
    all.allow(&p, true);
    all.closed(&p);
    let mut next = Policy::from_text(&format!("nothing\n{}\n", all.to_text()));
    assert_eq!((next.kept(), next.answered(&p)), (1, Answered::Allowed));
    let other = one("Main = 6");
    assert_eq!(next.answered(&other), Answered::Off);
    // A yes for one file is no yes for another one.
    let o = macros::run(&Start::new(&other, &permit, "", "Main"), Box::new(Seen::default()));
    assert_eq!((o.failure.map(|f| f.number), o.result), (Some(70), None));
    next.forget(&p);
    assert_eq!((next.answered(&p), next.kept()), (Answered::Off, 0));
}

#[test]
fn the_question_says_what_macros_want() {
    let of = |t: &str| wants(&Project { modules: vec![Module { name: "M".into(), text: t.into(), ..Default::default() }], ..Default::default() });
    assert_eq!(of("Sub Total()\nMsgBox \"Open the shell and kill it\"\nRange(\"A1\").Value = 1\nEnd Sub"), []);
    assert_eq!(of("Sub Auto_Open()\nShell \"notepad\"\nEnd Sub"), [Want::Start, Want::Programs]);
    assert_eq!(of("Sub A()\nOpen \"x\" For Input As #1\nSet h = CreateObject(\"MSXML2.XMLHTTP\")\nEnd Sub"), [Want::Files, Want::Programs, Want::Network]);
    assert_eq!(of("Private Declare Function F Lib \"kernel32\" () As Long\nSub A()\nx = Environ(\"USERNAME\")\nEnd Sub"), [Want::System, Want::Settings]);
    assert_eq!(of(&format!("Sub A()\nx = {}\"\"\nEnd Sub", "Chr(65) & ".repeat(60))), [Want::Hidden]);
}
