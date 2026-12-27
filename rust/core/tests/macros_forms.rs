//! Dialogs of Visual Basic: a macro shows a form, the person works in it, and the procedures of its controls run.

use documents_core::macros::dialog::{Act, Change, Control, Dialog, Event, Given, Kind};
use documents_core::macros::policy::Policy;
use documents_core::macros::{run, Answer, Buttons, Language, Limits, Message, Module, ModuleKind, Outcome, Project, Screen, Start};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// Does a list of things in the dialogs, and writes down what it sees.
struct Person(VecDeque<(&'static str, Do)>, Vec<(u32, Dialog)>, Arc<Mutex<Vec<String>>>);

#[derive(Clone)]
enum Do {
    Click,
    Type(&'static str),
    On(bool),
    Pick(usize),
    Up,
    Leave,
    Close,
}

impl Screen for Person {
    fn message(&mut self, m: &Message) -> Answer {
        self.2.lock().unwrap().push(format!("says {}", m.text));
        if m.buttons == Buttons::Ok { Answer::Ok } else { Answer::No }
    }
    fn ask(&mut self, _: &str, _: &str, _: &str) -> Option<String> {
        None
    }
    fn dialog_open(&mut self, id: u32, d: &Dialog) -> bool {
        self.2.lock().unwrap().push(format!("opens {}", d.title));
        self.1.push((id, d.clone()));
        true
    }
    fn dialog_change(&mut self, id: u32, c: &Change) {
        let d = &mut self.1.iter_mut().find(|d| d.0 == id).unwrap().1;
        let mut l = self.2.lock().unwrap();
        if d.title != c.dialog.title {
            l.push(format!("title {}", c.dialog.title));
        }
        for (i, x) in &c.controls {
            l.push(format!("{} is \"{}\" \"{}\" {:?}{}", x.name, x.text, x.value, x.on, if x.enabled { "" } else { " off" }));
            if *i == d.controls.len() {
                d.controls.push(x.clone());
            }
            d.controls[*i] = x.clone();
        }
        if let Some(f) = c.focus {
            l.push(format!("keys to {}", d.controls[f].name));
        }
    }
    fn dialog_close(&mut self, id: u32) {
        self.1.retain(|d| d.0 != id);
        self.2.lock().unwrap().push("closes".into());
    }
    fn dialog_event(&mut self, wait: bool) -> Option<Event> {
        if !wait {
            return None;
        }
        let (name, act) = self.0.pop_front()?;
        let (id, d) = self.1.last()?;
        let id = *id;
        let c = d.find(name);
        Some(match act {
            Do::Click => Event::new(id, c, Act::Click),
            Do::Up => Event::new(id, c, Act::Up),
            Do::Leave => Event::new(id, c, Act::Leave),
            Do::Close => Event::new(id, None, Act::Close),
            Do::Type(t) => {
                let e = Event::text(id, c?, &d.controls[c?].value, t);
                self.1.last_mut()?.1.controls[c?].value = t.into();
                e
            }
            Do::On(b) => Event::change(id, c?, Given::On(Some(b))),
            Do::Pick(i) => Event::change(id, c?, Given::Picked(vec![i])),
        })
    }
}

fn form() -> Dialog {
    let of = |n: &str, k: Kind| Control { text: n.into(), ..Control::new(n, k) };
    Dialog {
        name: "UserForm1".into(),
        title: "Order".into(),
        w: 8000,
        h: 6000,
        controls: vec![
            Control { text: String::new(), ..of("Amount", Kind::Text) },
            of("Express", Kind::Check),
            of("Small", Kind::Radio),
            of("Large", Kind::Radio),
            Control { text: String::new(), ..of("Things", Kind::List) },
            Control { max: 3, ..of("Count", Kind::Spin) },
            of("Total", Kind::Label),
            of("Ok", Kind::Button),
        ],
        ..Default::default()
    }
}

#[track_caller]
fn go(module: &str, code: &str, class: &str, l: Vec<(&'static str, Do)>) -> (Outcome, Vec<String>) {
    let of = |name: &str, kind, text: &str| Module { name: name.into(), kind, text: text.into(), ..Default::default() };
    let p = Project {
        language: Language::Vba,
        name: "VBAProject".into(),
        modules: vec![of("Module1", ModuleKind::Code, module), of("UserForm1", ModuleKind::Form, code), of("Class1", ModuleKind::Class, class)],
        dialogs: vec![form()],
        ..Default::default()
    };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let permit = Policy::default().allow(&p, false);
    let s = Start { limits: Limits { seconds: 20, ..Default::default() }, ..Start::new(&p, &permit, "", "Main") };
    let out = run(&s, Box::new(Person(l.into(), Vec::new(), seen.clone())));
    let l = seen.lock().unwrap().clone();
    (out, l)
}

#[test]
fn a_form_works_until_the_macro_hides_it() {
    let code = r#"
Private many As Integer
Private Sub UserForm_Initialize()
    Me.Caption = "Order 7"
    Things.AddItem "Tea": Things.AddItem "Rice"
    Things.List(1, 1) = "50"
    Large.Value = True
End Sub
Private Sub Amount_Change()
    many = many + 1
    Total.Caption = "Total " & Val(Amount.Text) * 2
End Sub
Private Sub Amount_KeyPress(ByVal KeyAscii As MSForms.ReturnInteger)
    If KeyAscii < 48 Or KeyAscii > 57 Then KeyAscii = 0
End Sub
Private Sub Amount_Exit(ByVal Cancel As MSForms.ReturnBoolean)
    If Amount.Value = "" Then Cancel = True
End Sub
Private Sub Express_Click()
    Ok.Enabled = Express
End Sub
Private Sub Things_Click()
    Debug.Print Things.ListIndex; Things.Value; Things.List(Things.ListIndex, 1); Things.Column(1); Things.ListCount
End Sub
Private Sub Count_SpinUp()
    Debug.Print "up"; Count.Value
End Sub
Private Sub Ok_Click()
    Debug.Print many
    Me.Hide
End Sub
"#;
    let main = r#"
Sub Main()
    UserForm1.Show
    Debug.Print UserForm1.Amount.Text, UserForm1.Small, UserForm1.Controls("Large").Value, TypeName(UserForm1.Total), UserForm1.Controls.Count
    Dim c
    For Each c In UserForm1.Controls
        If TypeOf c Is MSForms.CheckBox Then Debug.Print c.Name
    Next
    Unload UserForm1
    Debug.Print "[" & UserForm1.Amount.Text & "]"
End Sub
"#;
    let l = vec![
        ("Amount", Do::Leave),
        ("Amount", Do::Type("1")),
        ("Amount", Do::Type("1x")),
        ("Amount", Do::Type("12")),
        ("Amount", Do::Leave),
        ("Small", Do::On(true)),
        ("Express", Do::On(true)),
        ("Express", Do::On(false)),
        ("Things", Do::Pick(1)),
        ("Count", Do::Up),
        ("Ok", Do::Click),
        ("Express", Do::On(true)),
        ("Ok", Do::Click),
    ];
    let (o, seen) = go(main, code, "", l);
    assert_eq!(o.failure, None, "{seen:#?}");
    assert_eq!(o.printed, [" 1 Rice5050 2", "up 1", "2", "12\tTrue\tFalse\tLabel\t 8", "Express", "[]"]);
    assert_eq!(
        seen,
        [
            "opens Order 7",
            "keys to Amount",
            "Total is \"Total 2\" \"\" Some(false)",
            "Amount is \"\" \"1\" Some(false)",
            "Total is \"Total 24\" \"\" Some(false)",
            "Ok is \"Ok\" \"\" Some(false) off",
            "Count is \"Count\" \"\" Some(false)",
            "Ok is \"Ok\" \"\" Some(false)",
            "closes"
        ]
    );
}

#[test]
fn a_form_can_refuse_to_close_and_opens_another() {
    let code = r#"
Private Sub UserForm_QueryClose(Cancel As Integer, CloseMode As Integer)
    Debug.Print "close"; CloseMode
    If CloseMode = 0 And Not Express.Value Then Cancel = True: MsgBox "Not yet"
End Sub
Private Sub UserForm_Terminate()
    Debug.Print "end"
End Sub
Private Sub UserForm_Activate()
    Debug.Print "shows"
End Sub
"#;
    let (o, seen) = go("Sub Main()\nDim f As New UserForm1\nf.Express = False\nf.Show\nDebug.Print \"after\"\nEnd Sub", code, "", vec![("", Do::Close), ("Express", Do::On(true)), ("", Do::Close)]);
    assert_eq!(o.failure, None);
    assert_eq!(o.printed, ["shows", "close 0", "close 0", "end", "after"]);
    assert_eq!(seen, ["opens Order", "says Not yet", "closes"]);
    // The person stops the macro while the dialog waits.
    let (o, _) = go("Sub Main()\nUserForm1.Show\nEnd Sub", "", "", vec![]);
    assert!(o.failure.unwrap().number < 0);
}

#[test]
fn a_class_hears_the_controls_that_a_macro_adds() {
    let code = r#"
Private keep As New Collection
Private Sub UserForm_Initialize()
    Dim i, b, c
    For i = 1 To 2
        Set b = Me.Controls.Add("Forms.CommandButton.1", "New" & i)
        b.Caption = "Button " & i: b.Left = 72: b.Top = 20 * i
        Set c = New Class1
        Set c.Button = b
        keep.Add c
    Next
End Sub
"#;
    let class = "Public WithEvents Button As MSForms.CommandButton\nPrivate Sub Button_Click()\nDebug.Print Button.Name; Button.Left; TypeName(Button.Parent)\nUserForm1.Caption = Button.Caption\nIf Button.Name = \"New2\" Then Unload UserForm1\nEnd Sub";
    let (o, seen) = go("Sub Main()\nUserForm1.Show\nEnd Sub", code, class, vec![("New1", Do::Click), ("New2", Do::Click)]);
    assert_eq!(o.failure, None);
    assert_eq!(o.printed, ["New1 72 UserForm1", "New2 72 UserForm1"]);
    assert_eq!(seen, ["opens Order", "title Button 1", "closes"]);
}

#[test]
fn a_form_without_a_wait_shows_the_progress() {
    let main = "Sub Main()\nUserForm1.Show vbModeless\nDim i\nFor i = 1 To 2\nUserForm1.Total.Caption = i\nUserForm1.Repaint\nNext\nDebug.Print UserForm1.Visible\nUnload UserForm1\nEnd Sub";
    let (o, seen) = go(main, "", "", vec![]);
    assert_eq!(o.failure, None);
    assert_eq!(o.printed, ["True"]);
    assert_eq!(seen, ["opens Order", "Total is \"1\" \"\" Some(false)", "Total is \"2\" \"\" Some(false)", "closes"]);
}

const DIALOG: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<dlg:window xmlns:dlg="http://openoffice.org/2000/dialog" xmlns:script="http://openoffice.org/2000/script" dlg:id="Ask" dlg:left="10" dlg:top="10" dlg:width="200" dlg:height="100" dlg:page="1" dlg:title="Your data">
 <dlg:styles><dlg:style dlg:style-id="0" dlg:text-color="0xff0000" dlg:font-weight="150" dlg:font-height="12"/></dlg:styles>
 <dlg:bulletinboard>
  <dlg:text dlg:style-id="0" dlg:id="Hint" dlg:tab-index="0" dlg:left="4" dlg:top="4" dlg:width="100" dlg:height="10" dlg:value="Name"/>
  <dlg:textfield dlg:id="Name" dlg:tab-index="1" dlg:left="4" dlg:top="16" dlg:width="100" dlg:height="12" dlg:value="Asha">
   <script:event script:event-name="on-textchange" script:macro-name="vnd.sun.star.script:Standard.Module1.NameChanged?language=Basic&amp;location=document" script:language="Script"/>
  </dlg:textfield>
  <dlg:checkbox dlg:id="Post" dlg:tab-index="2" dlg:left="4" dlg:top="30" dlg:width="100" dlg:height="12" dlg:value="By post" dlg:checked="true"/>
  <dlg:titledbox dlg:id="Box" dlg:tab-index="3" dlg:left="110" dlg:top="4" dlg:width="80" dlg:height="50"><dlg:title dlg:value="Size"/>
   <dlg:radio dlg:id="S" dlg:tab-index="4" dlg:left="4" dlg:top="10" dlg:width="50" dlg:height="10" dlg:value="Small" dlg:checked="true"/>
   <dlg:radio dlg:id="L" dlg:tab-index="5" dlg:left="4" dlg:top="22" dlg:width="50" dlg:height="10" dlg:value="Large"/>
  </dlg:titledbox>
  <dlg:menulist dlg:id="Town" dlg:tab-index="6" dlg:left="4" dlg:top="44" dlg:width="100" dlg:height="12" dlg:spin="true">
   <dlg:menupopup><dlg:menuitem dlg:value="Indore" dlg:selected="true"/><dlg:menuitem dlg:value="Pune"/></dlg:menupopup>
  </dlg:menulist>
  <dlg:button dlg:id="Go" dlg:tab-index="7" dlg:left="4" dlg:top="80" dlg:width="40" dlg:height="14" dlg:value="Go"/>
  <dlg:button dlg:id="Cancel" dlg:tab-index="8" dlg:left="50" dlg:top="80" dlg:width="40" dlg:height="14" dlg:button-type="cancel"/>
  <dlg:text dlg:id="Later" dlg:tab-index="9" dlg:left="4" dlg:top="60" dlg:width="40" dlg:height="14" dlg:page="2" dlg:value="Page 2"/>
 </dlg:bulletinboard>
</dlg:window>"##;

/// A .odt file with one module and a dialog.
fn odt(code: &str) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let esc = code.replace('&', "&amp;").replace('<', "&lt;");
    let l = [
        ("mimetype", "application/vnd.oasis.opendocument.text".to_string()),
        ("Basic/Standard/Module1.xml", format!("<script:module xmlns:script=\"http://openoffice.org/2000/script\" script:name=\"Module1\" script:language=\"StarBasic\">{esc}</script:module>")),
        ("Dialogs/Standard/Ask.xml", DIALOG.to_string()),
    ];
    for (n, t) in l {
        z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(t.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[track_caller]
fn uno(code: &str, l: Vec<(&'static str, Do)>) -> (Vec<String>, Vec<String>) {
    let p = documents_core::macros::read(&odt(code)).unwrap();
    let permit = Policy::default().allow(&p, false);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut e = documents_core::edit::word::WordEdit::new(documents_core::doc::Doc::new(vec![Default::default()], Default::default()));
    let s = Start { limits: Limits { seconds: 20, ..Default::default() }, ..Start::new(&p, &permit, "", "Main") };
    let out = documents_core::macros::run_on_text(&s, &mut e, "a.odt", Box::new(Person(l.into(), Vec::new(), seen.clone())));
    assert_eq!(out.failure, None, "{:?}", out.printed);
    let mut l = seen.lock().unwrap().clone();
    (l.drain(..).filter(|x| x.starts_with("says ")).map(|x| x[5..].to_string()).collect(), l)
}

#[test]
fn a_dialog_of_libreoffice_gives_its_answer() {
    let code = r#"
Dim oDlg As Object
Sub Main
  DialogLibraries.LoadLibrary("Standard")
  oDlg = CreateUnoDialog(DialogLibraries.Standard.Ask)
  oDlg.Title = "For " & oDlg.getControl("Name").Text
  oDlg.Model.Town.StringItemList = Array("Indore", "Pune", "Delhi")
  oDlg.getControl("Town").selectItemPos(2, True)
  oDlg.getControl("Go").addActionListener(CreateUnoListener("go_", "com.sun.star.awt.XActionListener"))
  Dim n
  n = oDlg.execute()
  MsgBox n & " " & oDlg.getControl("Name").getText() & " " & oDlg.Model.getByName("L").State & oDlg.Model.S.State & " " & oDlg.getControl("Town").SelectedItem & " " & oDlg.getControl("Post").State
  MsgBox oDlg.Model.Hint.TextColor & " " & oDlg.Model.Hint.Width & " " & oDlg.Model.Hint.FontWeight & " " & oDlg.Model.Step & " " & oDlg.Model.hasByName("None") & " " & IsNull(oDlg.getControl("None"))
  oDlg.dispose()
End Sub
Sub NameChanged(oEvent)
  oDlg.Model.Hint.Label = "Name: " & Len(oEvent.Source.Text)
End Sub
Sub go_actionPerformed(oEvent)
  MsgBox oEvent.Source.Model.Name & " " & oEvent.ActionCommand
  oEvent.Source.Context.endDialog(7)
End Sub
Sub go_disposing(oEvent)
End Sub
"#;
    let (says, _) = uno(code, vec![("Name", Do::Type("Ravi K")), ("L", Do::On(true)), ("Post", Do::On(false)), ("Go", Do::Click)]);
    assert_eq!(says, ["Go Go", "7 Ravi K 10 Delhi 0", "16711680 100 150 1 False True"]);
    // Its own Cancel button, and the button of the window.
    for act in [("Cancel", Do::Click), ("", Do::Close)] {
        assert_eq!(uno("Sub Main\nMsgBox CreateUnoDialog(DialogLibraries.getByName(\"Standard\").getByName(\"Ask\")).execute()\nEnd Sub", vec![act]).0, ["0"]);
    }
}

#[test]
fn a_macro_makes_a_dialog_from_nothing() {
    let code = r#"
Sub Main
  Dim oModel, oButton, oDlg
  oModel = CreateUnoService("com.sun.star.awt.UnoControlDialogModel")
  oModel.setPropertyValue("Title", "Made")
  oModel.Width = 100 : oModel.Height = 50
  oButton = oModel.createInstance("com.sun.star.awt.UnoControlButtonModel")
  oButton.Label = "Yes" : oButton.PositionX = 10 : oButton.Width = 30 : oButton.Height = 14
  oButton.PushButtonType = com.sun.star.awt.PushButtonType.OK
  oModel.insertByName("Yes", oButton)
  oDlg = CreateUnoService("com.sun.star.awt.UnoControlDialog")
  oDlg.setModel(oModel)
  oDlg.createPeer(CreateUnoService("com.sun.star.awt.Toolkit"), Null)
  MsgBox oDlg.execute() & " " & oButton.Name & " " & oButton.Width & " " & Join(oModel.ElementNames, ",")
End Sub
"#;
    let (says, _) = uno(code, vec![("Yes", Do::Click)]);
    assert_eq!(says, ["1 Yes 30 Yes"]);
}
