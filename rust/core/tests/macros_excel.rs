//! Macros that work on the cells and sheets of a workbook.

use documents_core::edit::sheet::SheetEdit;
use documents_core::file::workbook::Workbook;
use documents_core::macros::cells::Functions;
use documents_core::macros::policy::Policy;
use documents_core::macros::{run_on_sheet, Start, Answer, Language, Limits, Message, Module, ModuleKind, Outcome, Project, Screen};
use documents_core::Sheet;
use std::sync::{Arc, Mutex};

struct Person(Arc<Mutex<Vec<String>>>);

impl Screen for Person {
    fn message(&mut self, m: &Message) -> Answer {
        self.0.lock().unwrap().push(m.text.clone());
        Answer::Ok
    }
    fn ask(&mut self, text: &str, _: &str, now: &str) -> Option<String> {
        self.0.lock().unwrap().push(text.into());
        Some(if now.is_empty() { "42".into() } else { now.into() })
    }
    fn status(&mut self, text: &str) {
        self.0.lock().unwrap().push(format!("status {text}"));
    }
}

fn book(rows: &[&[&str]]) -> SheetEdit {
    let mut s = Sheet::named("Sheet1");
    s.code_name = "Sheet1".into();
    for (r, row) in rows.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            s.set(r as u32, c as u32, v);
        }
    }
    let mut t = Sheet::named("My data");
    t.code_name = "Sheet2".into();
    SheetEdit::new(Workbook::from_sheets(vec![s, t]))
}

fn go(e: &mut SheetEdit, text: &str) -> (Outcome, Vec<String>) {
    let p = Project { language: Language::Vba, name: "VBAProject".into(), modules: vec![Module { name: "Module1".into(), kind: ModuleKind::Code, text: text.into(), ..Default::default() }], ..Default::default() };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let out = run_on_sheet(&Start { limits: Limits { seconds: 20, ..Default::default() }, ..Start::new(&p, &Policy::default().allow(&p, false), "", "T") }, e, "Test.xlsm", Box::new(Person(seen.clone())));
    let l = seen.lock().unwrap().clone();
    (out, l)
}

/// Runs the body of a Sub T and gives what Debug.Print wrote.
#[track_caller]
fn sub(e: &mut SheetEdit, body: &str) -> String {
    let (o, _) = go(e, &format!("Sub T()\n{body}\nEnd Sub\n"));
    if let Some(f) = o.failure {
        panic!("{f:?}\n{:?}", o.printed);
    }
    o.printed.join("\n")
}

fn raw(e: &SheetEdit, a: &str) -> String {
    let (r, c) = documents_core::parse_ref(a).unwrap();
    e.sheet().raw(r, c)
}

fn raws(e: &SheetEdit, l: &[&str]) -> Vec<String> {
    l.iter().map(|a| raw(e, a)).collect()
}

#[test]
fn values_and_formulas() {
    let e = &mut book(&[&["1", "=A1*2", "text"], &["2.5", "TRUE", "=1/0"]]);
    let p = sub(
        e,
        r#"
        Debug.Print Range("A1").Value + 1, Range("B1"), [C1], Cells(2, 1), Cells(2, "B"), IsError(Range("C2").Value), IsEmpty(Range("Z9"))
        Debug.Print TypeName(Range("A1").Value); " "; TypeName(Range("A1:B2").Value); " "; TypeName(Range("A1")); " "; TypeName(ActiveSheet)
        Debug.Print Range("B1").Formula; " "; Range("B1").FormulaR1C1; " "; Range("A1").HasFormula; " "; Range("C2").Text
        Range("E1").Value = 5: Range("E2") = "=E1+1": Cells(3, 5).Formula = "=SUM(E1:E2)"
        Range("F1:F3").Formula = "=E1*$E$1"
        Range("G1:G3").FormulaR1C1 = "=RC[-1]+R1C5"
        Debug.Print Range("E3").Value; Range("F3").Value; Range("G2").Value; Range("F3").Formula; " "; Range("G3").Formula
        Range("H1").Value = #1/31/2024#
        Range("H2").Value = "15%"
        Range("H3").Value = "'007"
        Debug.Print TypeName(Range("H1").Value), Range("H1").Value2, Range("H2").Value, Range("H3").Value, Format(Range("H1").Value, "yyyy-mm-dd")
        Dim v: v = Range("A1:C2").Value
        Debug.Print LBound(v, 1); UBound(v, 1); UBound(v, 2); v(2, 1); v(1, 3)
        v(1, 1) = "new": Range("J1:L3").Value = v
        Range("J5:L5").Value = Array(1, 2)
        Range("J6:J7").Value = Application.Transpose(Array("x", "y"))
        Debug.Print Range("J1"); Range("L1"); IsError(Range("J3").Value); IsError(Range("L5").Value); Range("J7")
        "#,
    );
    assert_eq!(
        p,
        " 2 \t 2 \ttext\t 2.5 \tTrue\tTrue\tTrue\nDouble Variant() Range Worksheet\n=A1*2 =RC[-1]*2 False #DIV/0!\n 11  55  35 =E3*$E$1 =F3+$E$1\nDate\t 45322 \t 0.15 \t007\t2024-01-31\n 1  2  3  2.5 text\nnewtextTrueTruey"
    );
    assert_eq!(raws(e, &["E2", "F2", "G1", "H3"]), ["=E1+1", "=E2*$E$1", "=F1+$E$1", "'007"]);
    // The whole macro is one step.
    assert!(e.undo());
    assert_eq!(raws(e, &["E2", "J1", "A1"]), ["", "", "1"]);
    assert!(!e.undo());
    assert!(e.redo());
    assert_eq!(raw(e, "E2"), "=E1+1");
}

#[test]
fn ranges_find_their_cells() {
    let e = &mut book(&[&["a", "b", "c"], &["1", "2", "3"], &["4", "5", "6"], &[], &["x"]]);
    let p = sub(
        e,
        r#"
        Dim r As Range
        Set r = Range("A1").CurrentRegion
        Debug.Print r.Address, r.Rows.Count, r.Columns.Count, r.Count, r.Cells(2, 2).Address(False, False), r(4).Address
        Debug.Print Range("A1").End(xlDown).Address, Range("A1").End(xlToRight).Address, Cells(Rows.Count, 1).End(xlUp).Row, Cells(1, Columns.Count).End(xlToLeft).Column, Range("A3").End(xlDown).Row
        Debug.Print r.Offset(1).Resize(2, 1).Address, r.Offset(1, 2).Address(0, 0), Range("B2").Range("B2").Address, Range("B2:C3").Rows(2).Address, Columns("B:C").Address, Rows(3).Address
        Debug.Print ActiveSheet.UsedRange.Address, Range("B2").EntireRow.Address, Range("B2,D4:E5").Areas.Count, Range("B2,D4:E5").Areas(2).Address, Range("B2,D4:E5").Count
        Debug.Print Union(Range("A1"), Range("A2"), Range("C3")).Address, Intersect(Range("A1:B5"), Range("B3:D9")).Address, Intersect(Range("A1"), Range("B1")) Is Nothing
        Debug.Print Range("C3").Address(ReferenceStyle:=xlR1C1), Range("C3").Address(External:=True)
        Dim c As Range, t As String, n As Long
        For Each c In r: t = t & c.Value: Next
        For Each c In r.Rows: n = n * 10 + c.Cells(1, 1).Row: Next
        Debug.Print t, n
        Range("B2").Select: ActiveCell.Offset(1, 0).Value = "here": Debug.Print Selection.Address, ActiveCell.Address
        With Worksheets("My data"): .Range("A1").Value = 7: .Cells(2, 1).Value = .Range("A1").Value * 2: End With
        Debug.Print Sheets(2).Name, Sheet2.Range("A2").Value, Worksheets.Count, ActiveSheet.Name, Sheets("My data").Index
        "#,
    );
    let l: Vec<Vec<&str>> = p.lines().map(|l| l.split_whitespace().collect()).collect();
    assert_eq!(l[0], ["$A$1:$C$3", "3", "3", "9", "B2", "$A$2"]);
    assert_eq!(l[1], ["$A$3", "$C$1", "5", "3", "5"]);
    assert_eq!(l[2], ["$A$2:$A$3", "C2:E4", "$C$3", "$B$3:$C$3", "$B:$C", "$3:$3"]);
    assert_eq!(l[3], ["$A$1:$C$5", "$2:$2", "2", "$D$4:$E$5", "5"]);
    assert_eq!(l[4], ["$A$1:$A$2,$C$3", "$B$3:$B$5", "True"]);
    assert_eq!(l[5], ["R3C3", "[Test.xlsm]Sheet1!$C$3"]);
    assert_eq!(l[6], ["abc123456", "123"]);
    assert_eq!(l[7], ["$B$2", "$B$2"]);
    assert_eq!(l[8], ["My", "data", "14", "2", "Sheet1", "2"]);
    assert_eq!(raw(e, "B3"), "here");
}

#[test]
fn looks_change() {
    let e = &mut book(&[&["1", "2"], &["3", "4"]]);
    let p = sub(
        e,
        r#"
        With Range("A1:B1")
            .Font.Bold = True: .Font.Color = RGB(255, 0, 0): .Font.Size = 14: .Font.Name = "Georgia"
            .Interior.Color = vbYellow: .HorizontalAlignment = xlCenter: .NumberFormat = "0.00": .WrapText = True
            .Borders(xlEdgeBottom).LineStyle = xlContinuous: .Borders(xlEdgeBottom).Weight = xlMedium
        End With
        Range("A2").Interior.ColorIndex = 6: Range("B2").Font.Strikethrough = True: Range("B2").Borders.LineStyle = xlDouble
        Debug.Print Range("A1").Font.Bold; Range("A1").Font.Color; Range("A1").Font.Size; Range("A1").Font.Name; Range("A1:A2").Font.Bold; Range("A1").Text
        Debug.Print Range("A2").Interior.Color = vbYellow; Range("B2").Font.Strikethrough; Range("A1").HorizontalAlignment = xlCenter; Range("A2").Interior.ColorIndex; Range("B2").Borders(xlEdgeTop).LineStyle = xlDouble
        Range("B2").Font.Strikethrough = False: Debug.Print Range("B2").Font.Strikethrough
        Range("A1").NumberFormat = "dd mmm yyyy": Debug.Print TypeName(Range("A1").Value)
        Range("A2").NumberFormat = "@": Range("A2").Value = "0012": Debug.Print Range("A2").Value; Len(Range("A2").Value)
        Columns("A").ColumnWidth = 20: Rows(2).RowHeight = 30: Columns(3).Hidden = True
        Debug.Print Columns("A").ColumnWidth; Rows(2).RowHeight; Columns(3).Hidden; Range("B1").ColumnWidth
        "#,
    );
    assert_eq!(p, "True 255  14 GeorgiaNull1.00\nTrueTrueTrue 6 True\nFalse\nDate\n0012 4\n 20  30 True 8.43");
    let f = e.sheet().fmt_of(0, 1);
    assert_eq!((f.bold, f.color, f.fill, f.align, f.size, f.border[3].style, f.border[0].style), (true, 0xFFFF_0000, 0xFFFF_FF00, 2, 28, 2, 0));
    assert_eq!(e.sheet().fmt_of(1, 1).border.map(|b| b.style), [4; 4]);
}

#[test]
fn rows_move_and_copies_keep_their_formulas() {
    let e = &mut book(&[&["1", "=A1*2"], &["2", "=A2*2"], &["3", "=A3*2"], &["", "=SUM(B1:B3)"]]);
    sub(
        e,
        r#"
        Rows(2).Insert: Range("A2").Value = 9
        Range("B1").Copy Range("B2")
        Range("B1:B2").Copy: Range("D1").PasteSpecial Paste:=xlPasteValues: Application.CutCopyMode = False
        Range("A1:A2").Copy: Range("F1").PasteSpecial Transpose:=True
        Range("H1").Value = 10: Range("H1").Copy: Range("A1:A2").PasteSpecial xlPasteValues, xlMultiply
        "#,
    );
    assert_eq!(raws(e, &["A1", "A2", "A3", "B2", "B5", "D1", "D2", "F1", "G1"]), ["10", "90", "2", "=A2*2", "=SUM(B1:B4)", "2", "18", "1", "9"]);
    sub(e, "Rows(\"3:4\").Delete\nColumns(4).Delete\nRange(\"A1\").Insert xlShiftDown\nRange(\"B1\").Delete xlShiftUp");
    assert_eq!(raws(e, &["A1", "A2", "A3", "B1", "D1"]), ["", "10", "90", "=A3*2", ""]);
    let e = &mut book(&[&["1", "x"], &["2", "y"]]);
    sub(e, "Range(\"A1:A2\").AutoFill Range(\"A1:A5\")\nRange(\"B1:B4\").FillDown\nRange(\"D1\") = 5: Range(\"D1\").AutoFill Range(\"D1:D3\"), xlFillSeries\nRange(\"B1\").Cut Range(\"C1\")\nRange(\"A1:B1\").Merge: Debug.Assert Range(\"A1\").MergeCells");
    assert_eq!(raws(e, &["A5", "B4", "D3", "B1", "C1"]), ["5", "x", "7", "", "x"]);
    assert_eq!(e.sheet().merges, [[0, 0, 0, 1]]);
}

#[test]
fn sort_filter_and_find() {
    let data: &[&[&str]] = &[&["Name", "City", "Pay"], &["Bo", "Rome", "30"], &["Al", "Oslo", "10"], &["Cy", "Rome", "20"], &["Al", "Rome", "10"]];
    let e = &mut book(data);
    let p = sub(
        e,
        r#"
        Range("A1:C5").Sort Key1:=Range("A1"), Order1:=xlAscending, Key2:=Range("C1"), Order2:=xlDescending, Header:=xlYes
        Debug.Print Range("A2"); Range("B2"); Range("A4"); Range("A5")
        With ActiveSheet.Sort
            .SortFields.Clear: .SortFields.Add Key:=Range("C2:C5"), SortOn:=xlSortOnValues, Order:=xlDescending
            .SetRange Range("A1:C5"): .Header = xlYes: .Apply
        End With
        Debug.Print Range("C2"); Range("C5")
        Range("A1").AutoFilter Field:=2, Criteria1:="Rome"
        Debug.Print Range("A2:A5").SpecialCells(xlCellTypeVisible).Count; ActiveSheet.FilterMode; ActiveSheet.AutoFilterMode
        Range("A1").AutoFilter Field:=3, Criteria1:=">15", Operator:=xlAnd, Criteria2:="<=30"
        Debug.Print Range("A2:A5").SpecialCells(xlCellTypeVisible).Count
        ActiveSheet.AutoFilterMode = False
        Dim c As Range, first As String, n As Long
        Set c = Range("A1:C5").Find("rome", LookIn:=xlValues, LookAt:=xlWhole)
        If Not c Is Nothing Then
            first = c.Address
            Do
                n = n + 1
                Set c = Range("A1:C5").FindNext(c)
            Loop While Not c Is Nothing And c.Address <> first
        End If
        Debug.Print first; n; Range("A1:C5").Find("zzz") Is Nothing; Cells.Find("*", SearchOrder:=xlByRows, SearchDirection:=xlPrevious).Row
        Range("B2:B5").Replace "Ro", "Ho", xlPart
        Debug.Print Range("B2").Value
        Range("A1:C5").RemoveDuplicates Columns:=Array(1), Header:=xlYes
        Debug.Print Cells(Rows.Count, 1).End(xlUp).Row
        Range("E1").Value = "a;b;12": Range("E1").TextToColumns Destination:=Range("E1"), DataType:=xlDelimited, Semicolon:=True
        Debug.Print Range("F1"); Range("G1").Value + 1
        Debug.Print Range("A1:G9").SpecialCells(xlCellTypeConstants, xlNumbers).Address
        "#,
    );
    assert_eq!(p, "AlOsloBoCy\n 30  10\n 3 TrueTrue\n2\n$B$2 3 True 5\nHome\n4\nb 13\n$G$1,$C$2:$C$4");
}

#[test]
fn functions_sheets_names_and_rules() {
    let e = &mut book(&[&["1", "a"], &["2", "b"], &["3", "c"]]);
    let (o, seen) = go(
        e,
        r#"
        Sub T()
            Debug.Print WorksheetFunction.Sum(Range("A1:A3"), 4); Application.WorksheetFunction.VLookup(2, Range("A1:B3"), 2, False); WorksheetFunction.Max(Array(3, 9, 2)); WorksheetFunction.CountIf(Range("A:A"), ">1")
            Debug.Print IsError(Application.Match("q", Range("B1:B3"), 0)); Application.Match("c", Range("B1:B3"), 0); Evaluate("SUM(A1:A3)*2"); [A1+A2]
            On Error Resume Next
            Dim x: x = WorksheetFunction.Match("q", Range("B1:B3"), 0): Debug.Print Err.Number: Err.Clear
            x = Worksheets("none").Name: Debug.Print Err.Number: Err.Clear
            Workbooks.Open "C:\x.xls": Debug.Print Err.Number: Err.Clear
            On Error GoTo 0
            Dim w As Worksheet
            Set w = Worksheets.Add(After:=Worksheets(Worksheets.Count))
            w.Name = "Report": w.Range("A1").Formula = "=SUM(Sheet1!A1:A3)"
            Debug.Print w.Index; w.Range("A1").Value; ActiveSheet.Name
            Sheets("Sheet1").Copy Before:=Sheets(1): Debug.Print Sheets(1).Name; Sheets(1).Range("A3").Value
            Application.DisplayAlerts = False: Sheets("Sheet1 (2)").Delete: Application.DisplayAlerts = True
            Range("Sheet1!A1:A3").Name = "Items": ThisWorkbook.Names.Add Name:="Rate", RefersTo:="=0.5"
            Debug.Print Range("Items").Address; Names("Rate").RefersTo; [Rate] * 4; Names.Count
            w.Range("B1").Validation.Add Type:=xlValidateList, Formula1:="yes,no"
            Debug.Print w.Range("B1").Validation.Type; w.Range("B1").Validation.Formula1
            Sheet1.Range("A1").AddComment "Look": Debug.Print Sheet1.Range("A1").Comment.Text; Sheet1.Range("A2").Comment Is Nothing
            Application.StatusBar = "Busy": Application.StatusBar = False
            Application.ScreenUpdating = False: Application.Calculation = xlCalculationManual
            Debug.Print Application.InputBox("How many", Type:=1) + 1
            ThisWorkbook.Save
            w.Visible = xlSheetHidden: Debug.Print ActiveSheet.Name; w.Visible = xlSheetVisible
            Call Module1.Other: Application.Run "Other"
        End Sub
        Sub Other(): Debug.Print "other": End Sub
        "#,
    );
    assert_eq!(o.failure, None);
    assert_eq!(
        o.printed,
        [" 10 b 9  2", "True 3  12  3", "1004", "9", "70", " 3  6 Report", "Sheet1 (2) 3", "$A$1:$A$3=0.5 2  2", " 3 yes,no", "LookTrue", "43", "Sheet1False", "other", "other"]
    );
    assert_eq!((o.save, seen), (true, vec!["status Busy".to_string(), "status ".into(), "How many".into()]));
    let names: Vec<&str> = e.wb.book.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Sheet1", "My data", "Report"]);
}

#[test]
fn a_protected_sheet_and_a_failure() {
    let e = &mut book(&[&["1"]]);
    let (o, _) = go(e, "Sub T()\nRange(\"A2\") = 5\nActiveSheet.Protect\nRange(\"A3\") = 6\nEnd Sub");
    let f = o.failure.unwrap();
    assert_eq!((f.number, f.line, raw(e, "A2").as_str(), raw(e, "A3").as_str()), (1004, 4, "5", ""));
    // What a stopped macro did can be undone.
    assert!(e.undo());
    assert_eq!((raw(e, "A2").as_str(), e.sheet().protected), ("", false));
    // A fault in the text changes nothing.
    let (o, _) = go(e, "Sub T()\nRange(\"A2\") = \nEnd Sub");
    assert_eq!((o.failure.map(|f| f.line), e.can_undo()), (Some(2), false));
}

#[test]
fn pages_groups_and_hints() {
    let mut e = book(&[&["1", "2", "=SUM(A1:B1)"], &["3", "4", "=SUM(A2:B2)"], &["=SUM(A1:A2)", "=SUM(B1:B2)", ""], &["5", "6"], &["7", "8"], &["=SUM(A4:A5)", "=SUM(B4:B5)"], &["=A3+A6", "=B3+B6"]]);
    let said = sub(
        &mut e,
        r#"
Cells(9, "A").Value = 5: Cells(9, 2) = 6: Range("A9:B9").Cells(1, 3) = 7
Debug.Print Range("A9") & Range("B9") & Range("C9")
Range("A1:C7").AutoOutline
Debug.Print Rows(1).OutlineLevel & Rows(3).OutlineLevel & Rows(7).OutlineLevel & Rows(5).OutlineLevel & "/" & Columns(1).OutlineLevel & Columns(3).OutlineLevel
Debug.Print ActiveSheet.HPageBreaks.Count & " " & ActiveSheet.EnableCalculation
Range("A400") = "x"
ActiveSheet.HPageBreaks.Add Range("A3")
Debug.Print (ActiveSheet.HPageBreaks.Count >= 2) & ActiveSheet.HPageBreaks(1).Type & ActiveSheet.HPageBreaks(2).Type
With Range("E1:E2").Validation
.Add xlValidateWholeNumber, xlValidAlertWarning, xlBetween, "5", "10"
.InputTitle = "Look": .InputMessage = "5 to 10": .ErrorMessage = "No": .IgnoreBlank = False
MsgBox .InputTitle & "!": Debug.Print .InputTitle & "," & .InputMessage & "," & .ErrorMessage & "," & .IgnoreBlank & "," & .AlertStyle & "," & .Formula2 & "," & .InCellDropdown
End With
"#,
    );
    assert_eq!(said.replace('\n', "|"), "567|3213/21|0 True|True-4135-4105|Look,5 to 10,No,False,2,10,True");
    let v = &e.wb.book.sheets[0].validations;
    assert!(v.len() == 1 && v[0].only_warns() && v[0].hint() == Some(("Look", "5 to 10")), "{v:?}");
    // The texts are in the file too.
    let bytes = e.wb.write("a.xlsx").unwrap();
    let again = Workbook::read(&bytes, "xlsx").unwrap().book.sheets;
    assert_eq!(again[0].validations[0].hint(), Some(("Look", "5 to 10")));
    assert_eq!(again[0].validations[0].error, "No");
}

#[test]
fn a_filter_and_ranges_that_move() {
    let mut e = book(&[&["H", "1"], &["a", "2"], &["x", "3"], &["", "4"], &["x", "5"], &["c", "6"], &["", "7"], &["below", "8"]]);
    let said = sub(
        &mut e,
        r#"
Range("A1:A6").AutoFilter field:=1, Criteria1:="x"
Debug.Print Rows(1).Hidden & Rows(2).Hidden & Rows(3).Hidden & Rows(4).Hidden & Rows(6).Hidden & Rows(7).Hidden
Range("A1:A6").AutoFilter field:=1, Criteria1:="<>"
Debug.Print Rows(2).Hidden & Rows(4).Hidden
Range("A1:A6").AutoFilter field:=1, Criteria1:="="
Debug.Print Rows(2).Hidden & Rows(4).Hidden
ActiveSheet.AutoFilterMode = False
Dim r As Range, s As Range, c As Range, n As Integer
Set r = Range("B6"): Set s = Range("A2:B8")
Rows(3).Insert
Debug.Print r.Address(0, 0) & " " & s.Address(0, 0) & " " & r.Value
Rows(3).Delete: Rows("4:5").Delete
Debug.Print r.Address(0, 0) & " " & s.Address(0, 0) & " " & r.Value
Set s = Range("A1:A6"): Set r = Range("A3")
For Each c In s
n = n + 1
If c.Value = "" Or c.Value = "a" Then c.EntireRow.Delete
Next
Debug.Print n & " " & s.Address(0, 0) & " " & Range("A3").Value
r.EntireRow.Delete
On Error Resume Next
Debug.Print r.Address
Debug.Print Err.Number
"#,
    );
    assert_eq!(said.replace('\n', "|"), "FalseTrueFalseTrueTrueFalse|FalseTrue|TrueFalse|B7 A2:B9 6|B4 A2:B6 6|4 A1:A4 c|424");
}

/// The values of cells, as they show.
fn shown(e: &SheetEdit, l: &[&str]) -> String {
    l.iter().map(|a| documents_core::parse_ref(a).map(|(r, c)| e.wb.shown(0, r, c)).unwrap()).collect::<Vec<_>>().join("|")
}

#[test]
fn formulas_use_functions_of_the_macros() {
    let text = r#"
Public calls As Long
Function Tax(amount As Double, Optional rate As Double = 0.2) As Double
    Tax = amount * rate
End Function
Function Joined(cells As Range, Optional sep = "-")
    Dim c As Range
    For Each c In cells
        If Not IsEmpty(c) Then Joined = Joined & IIf(Joined = "", "", sep) & c.Value
    Next
End Function
Function Where()
    Where = Application.Caller.Address(0, 0) & Application.Caller.Offset(0, -1).Value
End Function
Function Twice(v)
    Dim a, i, j
    a = v.Value
    For i = 1 To UBound(a, 1): For j = 1 To UBound(a, 2): a(i, j) = a(i, j) * 2: Next: Next
    Twice = a
End Function
Function Bad(): Range("A1").Value = 99: Bad = 1: End Function
Function Missing(): Missing = CVErr(xlErrNA): End Function
Function Count2(): Application.Volatile: calls = calls + 1: Count2 = calls: End Function
Function Turns(): Do: Loop: End Function
Sub T(): End Sub
"#;
    let p = Project { language: Language::Vba, modules: vec![Module { name: "Module1".into(), kind: ModuleKind::Code, text: text.into(), ..Default::default() }], ..Default::default() };
    let mut e = book(&[
        &["100", "=Tax(A1)", "=TAX(A1;0.5)+1", "=tax(A1+A2)"],
        &["50", "=Joined(A1:A4)", "=Joined(A1:A4,\"/\")", "=SUM(Twice(A1:A2))"],
        &["", "=IFERROR(Missing(),\"none\")", "=Where()", "=Bad()"],
        &["x", "=Tax(\"a\")", "=Unknown(1)", "=Tax(Tax(A1))"],
    ]);
    // Off: the formulas do not know the names.
    assert_eq!(shown(&e, &["B1", "B2"]), "#NAME?|#NAME?");
    let permit = Policy::default().allow(&p, false);
    assert!(Functions::new(&Project::default(), &permit, "a").is_none());
    e.wb.use_functions(Functions::new(&p, &permit, "a.xlsm"));
    assert_eq!(shown(&e, &["B1", "C1", "D1", "B2", "C2", "D2"]), "20|51|30|100-50-x|100/50/x|300");
    assert_eq!(shown(&e, &["B3", "C3", "D3", "B4", "C4", "D4"]), "none|C3none|#VALUE!|#VALUE!|#NAME?|4");
    assert_eq!(raw(&e, "A1"), "100");
    // They follow a change.
    e.select((0, 0), (0, 0));
    e.enter("200", documents_core::edit::sheet::Range::cell(0, 0));
    assert_eq!(shown(&e, &["B1", "B2", "D2", "D4"]), "40|200-50-x|500|8");
    e.wb.use_functions(None);
    assert_eq!(shown(&e, &["B1"]), "#NAME?");

    // One function that does not end stops, and the others go on.
    let mut e = book(&[&["=Turns()", "=Tax(5)", "=Count2()"]]);
    e.wb.use_functions(Functions::new(&p, &permit, "a.xlsm"));
    assert_eq!(shown(&e, &["A1", "B1", "C1"]), "#VALUE!|1|1");
}

#[test]
fn a_macro_that_changes_nothing_leaves_nothing_to_undo() {
    let e = &mut book(&[&["1", "=A1*2"]]);
    sub(e, "Dim x: x = Range(\"B1\").Value + ActiveSheet.UsedRange.Count: ActiveSheet.Calculate: Range(\"B1\").Select");
    assert!(!e.can_undo());
    assert_eq!(e.active, (0, 1));
    sub(e, "Range(\"A1\") = 2");
    assert!(e.undo());
    assert!(!e.can_undo());
}
