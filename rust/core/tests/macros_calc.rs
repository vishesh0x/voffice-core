//! Macros in LibreOffice Basic that work on the cells and sheets of a spreadsheet.

use documents_core::edit::sheet::SheetEdit;
use documents_core::file::workbook::Workbook;
use documents_core::macros::policy::Policy;
use documents_core::macros::{run_on_sheet, Answer, Language, Message, Module, Outcome, Project, Screen, Start};
use documents_core::Sheet;

struct Person;

impl Screen for Person {
    fn message(&mut self, _: &Message) -> Answer {
        Answer::Yes
    }
    fn ask(&mut self, _: &str, _: &str, _: &str) -> Option<String> {
        None
    }
}

fn book(rows: &[&[&str]]) -> SheetEdit {
    let mut s = Sheet::named("Sheet1");
    for (r, row) in rows.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            s.set(r as u32, c as u32, v);
        }
    }
    SheetEdit::new(Workbook::from_sheets(vec![s, Sheet::named("My data")]))
}

fn go(e: &mut SheetEdit, text: &str) -> Outcome {
    let p = Project { language: Language::Basic, name: "Standard".into(), modules: vec![Module { name: "Module1".into(), text: text.into(), ..Default::default() }], ..Default::default() };
    run_on_sheet(&Start::new(&p, &Policy::default().allow(&p, false), "", "Main"), e, "Test.ods", Box::new(Person))
}

/// Runs the body of a Sub and gives what Print wrote.
#[track_caller]
fn sub(e: &mut SheetEdit, body: &str) -> String {
    let o = go(e, &format!("Sub Main\noDoc = ThisComponent\noSheet = oDoc.Sheets(0)\n{body}\nEnd Sub\n"));
    if let Some(f) = o.failure {
        panic!("{f:?}\n{:?}", o.printed);
    }
    o.printed.join("|")
}

fn raws(e: &SheetEdit, l: &[&str]) -> String {
    l.iter().map(|a| documents_core::parse_ref(a).map(|(r, c)| e.sheet().raw(r, c)).unwrap()).collect::<Vec<_>>().join("|")
}

#[test]
fn cells_have_texts_numbers_and_formulas() {
    let mut e = book(&[&["1", "2"], &["x", "'5"], &["=A1/0", "=A1+B1"]]);
    let said = sub(
        &mut e,
        r#"
oCell = oSheet.getCellByPosition(1, 0)
Print oCell.Value; oCell.getString(); oCell.Type; oCell.CellAddress.Column; oCell.AbsoluteName
Print oSheet.getCellRangeByName("A2").String; oSheet.getCellRangeByName("B2").Formula; oSheet.getCellRangeByName("B2").Value
Print oSheet.getCellRangeByName("A3").getError(); oSheet.getCellRangeByName("B3").Formula; oSheet.getCellRangeByName("B3").Type
oCell.setValue(7.5)
oSheet.getCellByPosition(2, 0).String = "12"
oSheet.getCellByPosition(2, 1).Formula = "=SUM(A1:B1;1)"
oSheet.getCellByPosition(2, 2).setFormula("12")
oSheet.getCellByPosition(2, 3).Value = DateSerial(2024, 2, 29)
Print oSheet.getCellByPosition(2, 1).Value
If oSheet.getCellByPosition(4, 4).Type = com.sun.star.table.CellContentType.EMPTY Then Print "empty"
"#,
    );
    assert_eq!(said, " 2 2 1  1 $Sheet1.$B$1|x'5 0| 532 =A1+B1 3|9.5|empty");
    assert_eq!(raws(&e, &["B1", "C1", "C2", "C3", "C4"]), "7.5|'12|=SUM(A1:B1;1)|12|45351");
}

#[test]
fn ranges_take_and_give_arrays() {
    let mut e = book(&[&["1", "a"], &["2", "b"], &["3", "c"]]);
    let said = sub(
        &mut e,
        r#"
oRange = oSheet.getCellRangeByPosition(0, 0, 1, 2)
aData = oRange.getDataArray()
Print UBound(aData); UBound(aData(0)); aData(2)(1); aData(1)(0)
aData(0)(0) = 10 : aData(0)(1) = "5"
oSheet.getCellRangeByName("D1:E3").setDataArray(aData)
Dim aRow(1), aAll(0)
aRow(0) = "=A1*2" : aRow(1) = "3"
aAll(0) = aRow
oSheet.getCellRangeByName("D5:E5").setFormulaArray(aAll)
Print oRange.computeFunction(com.sun.star.sheet.GeneralFunction.SUM); oRange.RangeAddress.EndRow; oRange.Columns.Count; oRange.Rows.getCount()
oCursor = oSheet.createCursor()
oCursor.gotoEndOfUsedArea(False)
Print oCursor.RangeAddress.EndRow; oCursor.RangeAddress.EndColumn
oCursor.gotoStartOfUsedArea(True)
Print oCursor.AbsoluteName
oCells = oSheet.getCellRangeByName("A1:B4").queryEmptyCells()
Print oCells.RangeAddressesAsString; oSheet.queryContentCells(com.sun.star.sheet.CellFlags.STRING).Count
oDesc = oSheet.createSearchDescriptor() : oDesc.SearchString = "c"
oFound = oSheet.findFirst(oDesc)
Print oFound.AbsoluteName
x = oSheet.findNext(oFound, oDesc)
Print IsNull(x)
n = 0
For Each oCell In oRange : n = n + 1 : Next
Print n
"#,
    );
    assert_eq!(said, " 2  1 c 2| 6  2  2  3| 4  4|$Sheet1.$A$1:$E$5|Sheet1.A4:B4 2|$Sheet1.$B$3|False|6");
    assert_eq!(raws(&e, &["D1", "E1", "E3", "D5", "E5"]), "10|'5|c|=A1*2|3");
}

#[test]
fn looks_rows_sheets_and_names() {
    let mut e = book(&[&["3", "c", "10"], &["1", "a", "20"], &["2", "b", "30"]]);
    let said = sub(
        &mut e,
        r##"
oRange = oSheet.getCellRangeByName("A1:C1")
oRange.CellBackColor = RGB(255, 200, 0)
oRange.CharWeight = com.sun.star.awt.FontWeight.BOLD
oRange.CharHeight = 14 : oRange.HoriJustify = com.sun.star.table.CellHoriJustify.CENTER
Print Hex(oRange.CellBackColor); oRange.CharWeight; oRange.HoriJustify; oSheet.getCellRangeByName("A2").CellBackColor
Dim oLine As New com.sun.star.table.BorderLine
oLine.Color = RGB(255, 0, 0) : oLine.OuterLineWidth = 35
oRange.BottomBorder = oLine
Print oRange.BottomBorder.Color; oRange.BottomBorder.OuterLineWidth
oFormats = oDoc.NumberFormats
Dim aLocale As New com.sun.star.lang.Locale
nKey = oFormats.queryKey("#,##0.000", aLocale, True)
If nKey = -1 Then nKey = oFormats.addNew("#,##0.000", aLocale)
oSheet.getCellRangeByName("C1").NumberFormat = nKey
Print oSheet.getCellRangeByName("C1").String; oFormats.getByKey(nKey).FormatString
oSheet.Rows.insertByIndex(1, 2)
Print oSheet.getCellByPosition(1, 3).String
oSheet.Rows.removeByIndex(1, 2)
oSheet.Columns(1).IsVisible = False
Print oSheet.Columns.getByName("B").IsVisible; oSheet.Columns.getByIndex(0).IsVisible
Dim aFields(0) As New com.sun.star.table.TableSortField
aFields(0).Field = 0 : aFields(0).IsAscending = True
Dim aDesc(1) As New com.sun.star.beans.PropertyValue
aDesc(0).Name = "SortFields" : aDesc(0).Value = aFields()
aDesc(1).Name = "ContainsHeader" : aDesc(1).Value = False
oSheet.getCellRangeByName("A1:C3").sort(aDesc())
Print oSheet.getCellByPosition(1, 0).String; oSheet.getCellByPosition(1, 2).String
oDoc.Sheets.insertNewByName("New", 1)
oDoc.Sheets.copyByName("Sheet1", "Copy", 3)
Print Join(oDoc.Sheets.getElementNames(), ","); oDoc.Sheets.hasByName("New"); oDoc.CurrentController.ActiveSheet.Name
oDoc.Sheets.removeByName("New")
oDoc.Sheets.getByName("My data").Name = "Other"
oDoc.CurrentController.setActiveSheet(oDoc.Sheets.getByIndex(1))
Print oDoc.CurrentController.getActiveSheet().getName(); oDoc.Sheets.Count
Dim aPos As New com.sun.star.table.CellAddress
oDoc.NamedRanges.addNewByName("Costs", "$Sheet1.$C$1:$C$3", aPos, 0)
Print oDoc.NamedRanges.getByName("Costs").Content; oDoc.NamedRanges.getByName("Costs").ReferredCells.computeFunction(2)
oSheet.getCellRangeByName("A1:B1").merge(True)
Print oSheet.getCellRangeByName("A1:B1").IsMerged
aNote = oSheet.getCellRangeByName("C2").CellAddress
oSheet.Annotations.insertNew(aNote, "Hello")
Print oSheet.Annotations.Count; oSheet.getCellRangeByName("C2").Annotation.String
"##,
    );
    assert_eq!(
        said,
        "FFC800 150  2 -1| 16711680  26|10.000#,##0.000|a|FalseTrue|ac|Sheet1,New,My data,CopyTrueSheet1|Other 3|$Sheet1.$C$1:$C$3 60|True| 1 Hello"
    );
}

#[test]
fn recorded_commands_and_services_work() {
    let mut e = book(&[&["1", "2"], &["3", "4"]]);
    let said = sub(
        &mut e,
        r#"
document = ThisComponent.CurrentController.Frame
dispatcher = createUnoService("com.sun.star.frame.DispatchHelper")
dim args1(0) as new com.sun.star.beans.PropertyValue
args1(0).Name = "ToPoint"
args1(0).Value = "$A$1:$B$1"
dispatcher.executeDispatch(document, ".uno:GoToCell", "", 0, args1())
dim args2(0) as new com.sun.star.beans.PropertyValue
args2(0).Name = "Bold"
args2(0).Value = true
dispatcher.executeDispatch(document, ".uno:Bold", "", 0, args2())
dispatcher.executeDispatch(document, ".uno:Copy", "", 0, Array())
args1(0).Value = "$D$5"
dispatcher.executeDispatch(document, ".uno:GoToCell", "", 0, args1())
dispatcher.executeDispatch(document, ".uno:Paste", "", 0, Array())
args1(0).Value = "$D$7"
dispatcher.executeDispatch(document, ".uno:GoToCell", "", 0, args1())
dim args3(0) as new com.sun.star.beans.PropertyValue
args3(0).Name = "StringName"
args3(0).Value = "=SUM(A1:B2)"
dispatcher.executeDispatch(document, ".uno:EnterString", "", 0, args3())
Print ThisComponent.CurrentSelection.String; oSheet.getCellRangeByName("E5").CharWeight
oFunc = createUnoService("com.sun.star.sheet.FunctionAccess")
Print oFunc.callFunction("SUM", Array(1, 2, oSheet.getCellRangeByName("A1:B2"))); oFunc.callFunction("ROUND", Array(2.345, 1))
oBox = createUnoService("com.sun.star.awt.Toolkit").createMessageBox(Nothing, com.sun.star.awt.MessageBoxType.QUERYBOX, com.sun.star.awt.MessageBoxButtons.BUTTONS_YES_NO, "T", "Go on?")
If oBox.execute() = com.sun.star.awt.MessageBoxResults.YES Then Print "yes"
oStruct = createUnoStruct("com.sun.star.awt.Point") : oStruct.X = 5
Print oStruct.X; oStruct.Y
"#,
    );
    assert_eq!(said, "10 150| 13  2.3|yes| 5  0");
    assert_eq!(raws(&e, &["D5", "E5", "D7"]), "1|2|=SUM(A1:B2)");
    // All of it is one step.
    assert!(e.undo());
    assert_eq!(raws(&e, &["D5", "E5", "D7"]), "||");

    for t in [
        "x = createUnoService(\"com.sun.star.ucb.SimpleFileAccess\")",
        "x = createUnoService(\"com.sun.star.system.SystemShellExecute\")",
        "x = StarDesktop.loadComponentFromURL(\"file:///etc/passwd\", \"_blank\", 0, Array())",
        "ThisComponent.storeToURL(\"file:///tmp/a.ods\", Array())",
        "x = ThisComponent.getScriptProvider().getScript(\"vnd.sun.star.script:a.py$x?language=Python&location=user\")",
        "x = BasicLibraries.getByName(\"Standard\")",
    ] {
        let o = go(&mut e, &format!("Sub Main\n{t}\nEnd Sub"));
        assert_eq!(o.failure.map(|f| f.number), Some(70), "{t}");
    }
}

#[test]
fn searches_scripts_and_libraries_work() {
    let mut e = book(&[&["aa  bb  cc", "x1"], &["none", "x22"], &["", "y3"]]);
    let said = sub(
        &mut e,
        r#"
Print "Test" + 6 + 1; oDoc.Sheets.ElementNames(1)
oDesc = oSheet.createReplaceDescriptor()
oDesc.SearchRegularExpression = True
oDesc.SearchString = "x([0-9]+)" : oDesc.ReplaceString = "$1-"
Print oSheet.replaceAll(oDesc); oSheet.getCellRangeByName("B2").String
dispatcher = createUnoService("com.sun.star.frame.DispatchHelper")
Dim a(3) As New com.sun.star.beans.PropertyValue
a(0).Name = "SearchItem.SearchString" : a(0).Value = " {2,}"
a(1).Name = "SearchItem.ReplaceString" : a(1).Value = Chr(10)
a(2).Name = "SearchItem.Command" : a(2).Value = 3
a(3).Name = "SearchItem.AlgorithmType2" : a(3).Value = 2
dispatcher.executeDispatch(oDoc.CurrentController.Frame, ".uno:ExecuteSearch", "", 0, a())
Print Join(Split(oSheet.getCellRangeByName("A1").String, Chr(10)), "/")
oScript = ThisComponent.scriptProvider.getScript("vnd.sun.star.script:Standard.Module1.Twice?language=Basic&location=document")
Print oScript.invoke(Array(4), Array(), Array())
BasicLibraries.loadLibrary("Standard")
Print Standard.Module1.Twice(5); Module1.Twice(6)
oDoc.Sheets.getCellByPosition(4, 4, 1).Value = 3
Print oDoc.Sheets(1).getCellByPosition(4, 4).Value
oRanges = oDoc.createInstance("com.sun.star.sheet.SheetCellRanges")
oRanges.addRangeAddress(oSheet.getCellRangeByName("A1:A2").RangeAddress, False)
oRanges.addRangeAddress(oSheet.getCellRangeByName("C1").RangeAddress, False)
oRanges.CharWeight = 150
Print oRanges.Count; oSheet.getCellRangeByName("C1").CharWeight; oSheet.getCellRangeByName("B1").CharWeight
End Sub
Function Twice(n)
Twice = n * 2
End Function
Sub Last
"#,
    );
    assert_eq!(said, "Test61My data| 2 22-|aa/bb/cc|8| 10  12|3| 2  150  100");
}

#[test]
fn formulas_use_functions_of_libreoffice_basic() {
    let text = r#"
Function All(a, Optional b, Optional c) As String
    All = CStr(a)
    If Not IsMissing(b) Then All = All & CStr(b)
    If Not IsMissing(c) Then All = All & CStr(c)
End Function
Function Rows2(i as Integer) as Array
    Dim r(1 to 2) as Integer
    r = Array(i + 1, i + 2)
    Rows2 = r
End Function
Function Total(a)
    For i = LBound(a, 1) To UBound(a, 1) : For j = LBound(a, 2) To UBound(a, 2)
        Total = Total + a(i, j)
    Next j : Next i
End Function
"#;
    let p = Project { language: Language::Basic, modules: vec![Module { name: "Module1".into(), library: "Standard".into(), text: text.into(), ..Default::default() }], ..Default::default() };
    let mut e = book(&[&["=ALL(1;2;3)", "=ALL(1;;3)", "=ALL(1;2)", "=ALL(1)"], &["1", "2", "=TOTAL(A2:B3)"], &["3", "4", "=SUM(ROWS2(5))"]]);
    e.wb.use_functions(documents_core::macros::cells::Functions::new(&p, &Policy::default().allow(&p, false), "a.ods"));
    let shown: Vec<String> = ["A1", "B1", "C1", "D1", "C2", "C3"].iter().map(|a| documents_core::parse_ref(a).map(|(r, c)| e.wb.shown(0, r, c)).unwrap()).collect();
    assert_eq!(shown.join("|"), "123|13|12|1|10|13");
}
