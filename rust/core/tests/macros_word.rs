//! Macros that work on a document, with the objects of Word.

use documents_core::doc::{Doc, Looks, PStyle, Para, Run};
use documents_core::edit::word::WordEdit;
use documents_core::macros::*;

struct Quiet;
impl Screen for Quiet {
    fn message(&mut self, _: &Message) -> Answer {
        Answer::Ok
    }
    fn ask(&mut self, _: &str, _: &str, now: &str) -> Option<String> {
        Some(now.into())
    }
}

fn project(text: &str) -> Project {
    let m = Module { name: "Module1".into(), library: String::new(), kind: ModuleKind::Code, text: text.into() };
    Project { language: Language::Vba, name: "Project".into(), modules: vec![m], ..Default::default() }
}

fn edit(paras: &[&str]) -> WordEdit {
    let ps = paras.iter().map(|t| Para::text_para(PStyle::Body, t)).collect();
    WordEdit::new(Doc::new(ps, Looks::default_looks()))
}

fn run(ed: &mut WordEdit, body: &str) -> String {
    let p = project(&format!("Sub Main()\n{body}\nEnd Sub"));
    let permit = policy::Policy::default().allow(&p, false);
    let o = run_on_text(&Start::new(&p, &permit, "", "main"), ed, "letter.docx", Box::new(Quiet));
    assert_eq!(o.failure, None, "{body}");
    o.printed.join("|")
}

fn fails(ed: &mut WordEdit, body: &str) -> i32 {
    let p = project(&format!("Sub Main()\n{body}\nEnd Sub"));
    let permit = policy::Policy::default().allow(&p, false);
    run_on_text(&Start::new(&p, &permit, "", "main"), ed, "letter.docx", Box::new(Quiet)).failure.map_or(0, |f| f.number)
}

fn texts(ed: &WordEdit) -> Vec<String> {
    ed.doc.paras.iter().map(|p| p.table.as_ref().map_or_else(|| p.text(), |t| format!("{:?}", t.rows))).collect()
}

#[test]
fn a_macro_updates_fields() {
    let f = |instr: &str, old: &str| Run { code: Some(std::sync::Arc::new(documents_core::doc::Code { instr: instr.into(), ..Default::default() })), ..Run::plain(old) };
    let mut e = edit(&["a", "b", "c"]);
    for (i, r) in [f("SEQ Figure", "7"), f("FILENAME", "a much longer old name.docx"), f("SEQ Figure \\* ROMAN", "7")].into_iter().enumerate() {
        e.doc.paras[i].runs.push(r);
        e.doc.paras[i].runs.push(Run::plain("!"));
    }
    let out = run(
        &mut e,
        r#"Dim last As Range
        Set last = ActiveDocument.Paragraphs(3).Range
        ActiveDocument.Fields(3).Update
        Debug.Print ActiveDocument.Fields(1).Result; ActiveDocument.Fields(3).Result
        ActiveDocument.Fields.Update
        Debug.Print last.Text; ActiveDocument.Fields.Count"#,
    );
    assert_eq!((out.as_str(), texts(&e)), ("7II|cII!\r 3", vec!["a1!".into(), "bletter.docx!".to_string(), "cII!".into()]));
}

#[test]
fn a_macro_writes_a_letter() {
    let mut e = edit(&[""]);
    let out = run(
        &mut e,
        r#"
        Selection.Style = ActiveDocument.Styles("Heading 1")
        Selection.TypeText Text:="Report"
        Selection.TypeParagraph
        Selection.Font.Bold = True
        Selection.TypeText "Total: "
        Selection.Font.Bold = False
        Selection.TypeText "12"
        Selection.TypeParagraph
        Selection.ParagraphFormat.Alignment = wdAlignParagraphCenter
        Selection.TypeText "the end"
        Selection.HomeKey Unit:=wdLine, Extend:=wdExtend
        Debug.Print Selection.Text; Selection.Start; Selection.End
        Selection.EndKey Unit:=wdStory
        Debug.Print ActiveDocument.Paragraphs.Count; ActiveDocument.Range.Text = "Report" & vbCr & "Total: 12" & vbCr & "the end" & vbCr
        Debug.Print ActiveDocument.Paragraphs(1).Style; ActiveDocument.Paragraphs(2).Range.Words(1).Bold; ActiveDocument.Paragraphs(2).Range.Font.Bold"#,
    );
    assert_eq!(out, "the end 17  24| 3 True|Heading 1-1  9999999");
    assert_eq!(texts(&e), ["Report", "Total: 12", "the end"]);
    assert_eq!((e.doc.paras[0].style, e.doc.paras[1].style, e.doc.paras[2].align), (PStyle::H1, PStyle::Body, 1));
    assert_eq!(e.doc.paras[1].runs.iter().map(|r| r.b).collect::<Vec<_>>(), [true, false]);
    // All of it is one step.
    assert!(e.undo());
    assert_eq!(texts(&e), [""]);
    assert!(!e.can_undo());
}

#[test]
fn ranges_move_with_the_text() {
    let mut e = edit(&["one two three", "four five", "six"]);
    let out = run(
        &mut e,
        r#"
        Dim r As Range, s As Range, p As Paragraph, n As Integer
        Set r = ActiveDocument.Paragraphs(2).Range
        Set s = ActiveDocument.Range(4, 7)
        Debug.Print s.Text; "/"; r.Start; r.End
        ActiveDocument.Range(0, 3).Text = "eleven"
        Debug.Print s.Text; "/"; r.Text = "four five" & vbCr; r.Start
        s.InsertBefore "<": s.InsertAfter ">"
        Debug.Print s.Text; ActiveDocument.Paragraphs(1).Range.Text = "eleven <two> three" & vbCr
        r.MoveEnd wdCharacter, -1
        r.Text = "FOUR"
        r.Collapse wdCollapseEnd
        r.InsertAfter "TEEN"
        Debug.Print r.Text; r.Paragraphs(1).Range.Text = "FOURTEEN" & vbCr
        For Each p In ActiveDocument.Paragraphs
            If Left(p.Range.Text, 3) = "six" Then p.Range.InsertParagraphBefore
        Next
        For Each p In ActiveDocument.Paragraphs
            If Len(p.Range.Text) = 1 Then p.Range.Delete: n = n + 1
        Next
        Debug.Print n; ActiveDocument.Paragraphs.Count; ActiveDocument.Words.Count; ActiveDocument.Paragraphs(1).Range.Words(3).Text; "/"
        Debug.Print ActiveDocument.Paragraphs(3).Previous.Range.Text = "FOURTEEN" & vbCr; ActiveDocument.Paragraphs(3).Next Is Nothing"#,
    );
    assert_eq!(out, "two/ 14  24|two/True 17|<two>True|TEENTrue| 1  3  10 two/|TrueTrue");
    assert_eq!(texts(&e), ["eleven <two> three", "FOURTEEN", "six"]);
}

#[test]
fn finds_and_replaces() {
    let mut e = edit(&["The Cat and the cat. CAT", "Date: 25/12/2026, call 030-1234", "catalog"]);
    let out = run(
        &mut e,
        r#"
        Dim r As Range, n As Integer
        Set r = ActiveDocument.Content
        With r.Find
            .Text = "cat"
            .MatchWholeWord = True
            Do While .Execute
                n = n + 1
                r.Font.Color = wdColorRed
            Loop
        End With
        Debug.Print n; ActiveDocument.Range(4, 7).Font.Color = wdColorRed; ActiveDocument.Paragraphs(3).Range.Font.Color = wdColorAutomatic
        With ActiveDocument.Content.Find
            .ClearFormatting
            .Replacement.ClearFormatting
            .Text = "([0-9]{2})/([0-9]{2})/([0-9]{4})"
            .Replacement.Text = "\3-\2-\1"
            .MatchWildcards = True
            .Execute Replace:=wdReplaceAll
        End With
        Debug.Print ActiveDocument.Content.Find.Execute(FindText:="cat", ReplaceWith:="dog", MatchWholeWord:=True, Replace:=wdReplaceAll)
        Selection.HomeKey wdStory
        With Selection.Find
            .Text = "call"
            .Replacement.Text = ""
            .Replacement.Font.Bold = True
            .Execute Replace:=wdReplaceOne
        End With
        Debug.Print Selection.Text; Selection.Font.Bold; Selection.Find.Found
        Debug.Print Selection.Find.Execute("nothing"); Selection.Text
        ActiveDocument.Content.Find.Execute "^p", , , , , , , , , "; ", wdReplaceAll"#,
    );
    assert_eq!(out, " 3 TrueTrue|True|call-1 True|Falsecall");
    assert_eq!(texts(&e), ["The Dog and the dog. DOG; Date: 2026-12-25, call 030-1234; catalog; "]);
}

#[test]
fn makes_and_reads_tables() {
    let mut e = edit(&["before", "after"]);
    let out = run(
        &mut e,
        r#"
        Dim t As Table, c As Cell, i As Integer, s As String, w As Row
        ActiveDocument.Paragraphs(1).Range.InsertParagraphAfter
        Set t = ActiveDocument.Tables.Add(ActiveDocument.Paragraphs(2).Range, 2, 3, wdWord9TableBehavior)
        For i = 1 To 3
            t.Cell(1, i).Range.Text = "H" & i
            t.Cell(2, i).Range.InsertAfter CStr(i * 10)
        Next
        t.Rows(1).Range.Font.Bold = True
        t.Rows(1).HeadingFormat = True
        t.Rows(1).Shading.BackgroundPatternColor = RGB(200, 220, 240)
        t.Rows.Add
        t.Cell(3, 1).Range.Text = "sum"
        t.Cell(3, 1).Merge t.Cell(3, 2)
        s = t.Cell(2, 2).Range.Text
        Debug.Print Left(s, Len(s) - 2); Len(s); t.Rows.Count; t.Columns.Count; t.Rows(3).Cells.Count
        For Each c In t.Range.Cells
            s = c.Range.Text
            Debug.Print c.RowIndex & "," & c.ColumnIndex & "=" & Left(s, Len(s) - 2);
        Next
        Debug.Print
        t.Rows.Add BeforeRow:=t.Rows(2)
        For Each w In t.Rows
            If Len(w.Cells(1).Range.Text) = 2 Then w.Delete
        Next
        Debug.Print t.Rows.Count; ActiveDocument.Tables.Count; t.Cell(1, 1).Range.Information(wdWithInTable); ActiveDocument.Paragraphs(1).Range.Information(wdWithInTable)
        t.Columns(3).Delete
        Debug.Print t.Range.Text = "H1" & vbCr & Chr(7) & "H2" & vbCr & Chr(7) & vbCr & Chr(7) & "10" & vbCr & Chr(7) & "20" & vbCr & Chr(7) & vbCr & Chr(7) & "sum" & vbCr & Chr(7) & vbCr & Chr(7)"#,
    );
    assert_eq!(out, "20 4  3  3  2|1,1=H11,2=H21,3=H32,1=102,2=202,3=303,1=sum3,2=| 3  1 TrueFalse|True");
    let k = e.doc.paras.iter().position(|p| p.table.is_some()).unwrap();
    let t = e.doc.paras[k].table.as_ref().unwrap();
    assert_eq!(t.rows, [["H1", "H2"], ["10", "20"], ["sum", ""]]);
    assert!(t.repeat_header && t.borders);
    assert_eq!(t.shading.len(), 2);
    assert!(t.rich_at(0, 0).unwrap()[0].runs[0].b);
    assert_eq!((texts(&e)[0].as_str(), texts(&e).last().unwrap().as_str()), ("before", "after"));
}

#[test]
fn bookmarks_links_notes_and_headers() {
    let mut e = edit(&["Dear [Name], see our site.", "Bye"]);
    e.doc.header = "Letter to [Name]".into();
    let out = run(
        &mut e,
        r#"
        Dim r As Range, s As Range
        Set r = ActiveDocument.Range(5, 11)
        ActiveDocument.Bookmarks.Add "who", r
        Debug.Print ActiveDocument.Bookmarks.Exists("WHO"); ActiveDocument.Bookmarks("who").Range.Text; ActiveDocument.Bookmarks.Count
        Set r = ActiveDocument.Bookmarks("who").Range
        r.Text = "Ada"
        ActiveDocument.Bookmarks.Add "who", r
        Debug.Print ActiveDocument.Bookmarks("who").Range.Text
        ActiveDocument.Hyperlinks.Add Anchor:=ActiveDocument.Range(18, 22), Address:="https://example.org/"
        Debug.Print ActiveDocument.Hyperlinks.Count; ActiveDocument.Hyperlinks(1).TextToDisplay; " "; ActiveDocument.Hyperlinks(1).Address
        ActiveDocument.Comments.Add ActiveDocument.Paragraphs(2).Range, "Too short"
        ActiveDocument.Footnotes.Add Range:=ActiveDocument.Range(8, 8), Text:="A person"
        Debug.Print ActiveDocument.Comments(1).Range.Text; ActiveDocument.Footnotes.Count; ActiveDocument.Footnotes(1).Range.Text
        For Each s In ActiveDocument.StoryRanges
            s.Find.Execute FindText:="[Name]", ReplaceWith:="Ada", Replace:=wdReplaceAll
        Next
        ActiveDocument.Sections(1).Footers(wdHeaderFooterPrimary).Range.Text = "Page "
        ActiveDocument.Sections(1).Footers(1).Range.Fields.Add ActiveDocument.Sections(1).Footers(1).Range, wdFieldPage
        ActiveDocument.PageSetup.Orientation = wdOrientLandscape
        Debug.Print ActiveDocument.PageSetup.PageWidth > ActiveDocument.PageSetup.PageHeight; Round(PointsToCentimeters(ActiveDocument.PageSetup.LeftMargin), 2)
        ActiveDocument.Variables("x").Value = 5
        Debug.Print ActiveDocument.Variables("X")"#,
    );
    assert_eq!(out, "True[Name] 1|Ada| 1 site https://example.org/|Too short 1 A person|True 2.54|5");
    assert_eq!(e.doc.header, "Letter to Ada");
    assert_eq!(e.doc.footer, "Page {PAGE}");
    assert_eq!(e.doc.footnotes, ["A person"]);
    assert_eq!(e.doc.comments[0].para, Some(1));
    assert!(texts(&e)[0].starts_with("Dear Ada"));
}

#[test]
fn formats_lists_and_undo() {
    let mut e = edit(&["a", "b", "c", "d"]);
    let out = run(
        &mut e,
        r#"
        Dim r As Range
        Set r = ActiveDocument.Range(ActiveDocument.Paragraphs(1).Range.Start, ActiveDocument.Paragraphs(3).Range.End)
        r.ListFormat.ApplyNumberDefault
        Debug.Print ActiveDocument.Paragraphs(2).Range.ListFormat.ListString; ActiveDocument.Paragraphs(4).Range.ListFormat.ListType
        ActiveDocument.Paragraphs(3).Range.ListFormat.RemoveNumbers
        With ActiveDocument.Paragraphs(4)
            .LeftIndent = CentimetersToPoints(1)
            .SpaceAfter = 12
            .LineSpacingRule = wdLineSpaceDouble
            .KeepWithNext = True
            .Borders(wdBorderBottom).LineStyle = wdLineStyleSingle
            .TabStops.Add Position:=100, Alignment:=wdAlignTabRight, Leader:=wdTabLeaderDots
            Debug.Print .LeftIndent; .SpaceAfter; .LineSpacing; .KeepWithNext; .Borders(wdBorderTop).LineStyle; .TabStops(1).Position
        End With
        ActiveDocument.Paragraphs(1).Format = ActiveDocument.Paragraphs(4).Format
        ActiveDocument.Styles("Normal").Font.Size = 14
        Debug.Print ActiveDocument.Paragraphs(1).SpaceAfter; ActiveDocument.Paragraphs(4).Range.Font.Size
        ActiveDocument.Range.Font.Name = "Arial"
        ActiveDocument.Paragraphs(4).Range.Case = wdUpperCase"#,
    );
    assert_eq!(out, "2. 0| 28.35  12  24 -1  0  100| 12  14");
    assert_eq!(e.doc.paras.iter().map(|p| p.style).collect::<Vec<_>>(), [PStyle::Number, PStyle::Number, PStyle::Body, PStyle::Body]);
    assert!(e.doc.paras.iter().all(|p| p.runs[0].font.as_deref() == Some("Arial")));
    assert_eq!(texts(&e)[3], "D");
    let after = e.doc.clone();
    assert!(e.undo() && e.doc.looks.body().size_pt == 11.0 && texts(&e) == ["a", "b", "c", "d"]);
    assert!(e.redo() && e.doc == after);
}

#[test]
fn copies_moves_and_refuses() {
    let mut e = edit(&["first", "second", "third"]);
    e.doc.paras[1].runs = vec![Run { text: "second".into(), i: true, ..Default::default() }];
    let out = run(
        &mut e,
        r#"
        ActiveDocument.Paragraphs(2).Range.Cut
        Selection.HomeKey wdStory
        Selection.Paste
        Selection.EndKey wdStory
        Selection.MoveLeft wdWord, 1, wdExtend
        Debug.Print Selection.Text
        Selection.MoveUp wdParagraph, 1
        Selection.MoveDown Unit:=wdLine, Count:=1
        Selection.TypeBackspace
        Selection.InsertBreak wdPageBreak
        Debug.Print ActiveDocument.ComputeStatistics(wdStatisticWords); ActiveDocument.Sentences.Count"#,
    );
    assert_eq!(out.split('|').next(), Some("third"));
    assert_eq!(e.doc.paras[0].text(), "second");
    assert!(e.doc.paras[0].runs[0].i);
    assert!(e.doc.paras.iter().any(|p| p.page_break));
    for (body, number) in [
        ("ActiveDocument.SaveAs \"x.docx\"", 70),
        ("Documents.Open \"x.docx\"", 70),
        ("ActiveDocument.PrintOut", 70),
        ("Selection.InsertFile \"/etc/passwd\"", 70),
        ("x = ActiveDocument.Bookmarks(\"no\").Range.Text", 5941),
        ("ActiveDocument.Tables(1).Delete", 5941),
        ("Selection.Style = \"No such style\"", 5834),
        ("x = ActiveDocument.Range(5, 2)", 4608),
        ("x = ActiveDocument.NoSuchThing", 438),
    ] {
        assert_eq!(fails(&mut e, body), number, "{body}");
    }
}

/// A Word file with this body.
fn file(body: &str) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let pr = "http://schemas.openxmlformats.org/package/2006/relationships";
    let w = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;
    for (n, t) in [
        ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_string()),
        ("_rels/.rels", format!(r#"<Relationships xmlns="{pr}"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/document.xml", format!("<w:document {w}><w:body>{body}</w:body></w:document>")),
    ] {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn fills_controls_and_form_fields() {
    use documents_core::doc::docx;
    let field = |name: &str, kind: &str, data: &str| format!(r#"<w:r><w:fldChar w:fldCharType="begin"><w:ffData><w:name w:val="{name}"/><w:enabled/>{data}</w:ffData></w:fldChar></w:r><w:r><w:instrText xml:space="preserve"> {kind} </w:instrText></w:r>"#);
    let end = r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
    let body = format!(
        "<w:p>{}{}{}{end}</w:p><w:p>{}{end}{}{end}</w:p>",
        r#"<w:r><w:t xml:space="preserve">Name: </w:t></w:r><w:sdt><w:sdtPr><w:alias w:val="Who"/><w:tag w:val="t"/><w:id w:val="-5"/><w:showingPlcHdr/><w:text/></w:sdtPr><w:sdtContent><w:r><w:t>Click here</w:t></w:r></w:sdtContent></w:sdt><w:sdt><w:sdtPr><w:tag w:val="t"/><w:id w:val="7"/><w14:checkbox><w14:checked w14:val="0"/></w14:checkbox></w:sdtPr><w:sdtContent><w:r><w:t>\u{2610}</w:t></w:r></w:sdtContent></w:sdt>"#.replace("\\u{2610}", "\u{2610}"),
        field("Text1", "FORMTEXT", "<w:textInput/>"),
        r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>old</w:t></w:r>"#,
        field("Box", "FORMCHECKBOX", r#"<w:checkBox><w:default w:val="0"/></w:checkBox>"#),
        field("List", "FORMDROPDOWN", r#"<w:ddList><w:listEntry w:val="one"/><w:listEntry w:val="two"/></w:ddList>"#),
    );
    let mut e = WordEdit::new(docx::read(&file(&body), false, true).unwrap());
    let out = run(
        &mut e,
        r#"
        Dim c As ContentControl, f As FormField
        Debug.Print ActiveDocument.ContentControls.Count; ActiveDocument.ContentControls(1).ID; ActiveDocument.ContentControls(1).Title; ActiveDocument.ContentControls(1).ShowingPlaceholderText
        ActiveDocument.SelectContentControlsByTitle("Who")(1).Range.Text = "Ada"
        For Each c In ActiveDocument.SelectContentControlsByTag("t")
            If c.Type = wdContentControlCheckBox Then c.Checked = True
        Next
        Debug.Print ActiveDocument.ContentControls(1).ShowingPlaceholderText; ActiveDocument.ContentControls(1).Range.Text
        For Each f In ActiveDocument.FormFields
            Debug.Print f.Name & "=" & f.Result & ";";
        Next
        Debug.Print
        ActiveDocument.FormFields("text1").Result = "new"
        ActiveDocument.FormFields("Box").CheckBox.Value = True
        ActiveDocument.FormFields("List").DropDown.Value = 2
        Debug.Print ActiveDocument.FormFields("List").Result; ActiveDocument.FormFields.Count; ActiveDocument.FormFields(1).Next.Name"#,
    );
    assert_eq!(out, " 2  4294967291 WhoTrue|FalseAda|Text1=old;Box=0;List=one;|two 3 Box");
    // The file has it all, and a program that opens it again sees the same.
    let back = docx::read(&docx::write(&e.doc), false, true).unwrap();
    let mut e = WordEdit::new(back);
    assert_eq!(texts(&e), ["Name: Ada\u{2611}new", "\u{2612}two"]);
    let out = run(&mut e, r#"Debug.Print ActiveDocument.ContentControls(2).Checked; ActiveDocument.FormFields("Box").Result; ActiveDocument.FormFields("List").DropDown.Value; ActiveDocument.FormFields("Text1").Result"#);
    assert_eq!(out, "True1 2 new");
}

#[test]
fn undo_after_very_many_replacements() {
    let mut e = edit(&["a b ".repeat(400).as_str(), "a"]);
    let old = texts(&e);
    assert_eq!(e.replace_all("a", "xy", true, true), 401);
    assert_eq!(e.replace_all("b", "", true, true), 400);
    assert!(e.undo() && e.undo());
    assert_eq!(texts(&e), old);
    let out = run(&mut e, r#"ActiveDocument.Content.Find.Execute "a", ReplaceWith:="q", Replace:=wdReplaceAll: Debug.Print ActiveDocument.Paragraphs.Count"#);
    assert_eq!(out, "2");
    assert!(e.undo() && !e.can_undo());
    assert_eq!(texts(&e), old);
}
