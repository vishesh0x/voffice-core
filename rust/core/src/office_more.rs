//! The remaining office logic that used to live in the shared Kotlin layer (`Templates.kt`, `Html.kt`,
//! `DocLook.kt`, `PdfConvert.kt`, `SheetCalc.kt`'s value decoder, `Xml.kt`'s flat-ODF conversion,
//! `MailMerge.kt`, `PlainText.kt`, `Formats.kt`'s dispatch decisions), ported function for function.
//! The Kotlin classes keep their exact API and delegate here through `rust/ffi/src/office_more.rs`;
//! what stays in Kotlin is the observable model, stream/zip-container IO and the FFI seam itself.
//!
//! Parity notes: Kotlin/Java semantics are reproduced where the old code relied on them — `String.lines()`
//! (also splits on a lone `\r`), Java whitespace for `trim`/`isBlank`, UTF-16 lengths where Kotlin counted
//! characters, `Float.toString` in generated CSS, and the exact error strings of the flat-ODF reader.

use crate::doc::{lists, notes, runs, Doc, Look, Looks, PStyle, PageSetup, Para, Run, Table};
use crate::office_logic::{flat_odf_kind, format_ext, merge_field_names, merge_fill, xml_escape};

// ------------------------------------------------------------------ Kotlin/Java semantics helpers

/// `java.lang.Character.isWhitespace` (what Kotlin's `trim`/`isBlank` use; NBSP and friends are not whitespace).
pub(crate) fn java_whitespace(c: char) -> bool {
    matches!(c, '\u{9}'..='\u{d}' | '\u{1c}'..='\u{1f}' | ' ' | '\u{1680}' | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200a}' | '\u{205f}' | '\u{3000}' | '\u{2028}' | '\u{2029}')
}

fn kt_trim(s: &str) -> &str {
    s.trim_matches(java_whitespace)
}

fn kt_trim_end(s: &str) -> &str {
    s.trim_end_matches(java_whitespace)
}

fn kt_trim_start(s: &str) -> &str {
    s.trim_start_matches(java_whitespace)
}

fn kt_is_blank(s: &str) -> bool {
    s.chars().all(java_whitespace)
}

/// Kotlin `String.lines()`: splits on `\n`, `\r\n` or a lone `\r`; a trailing terminator makes no extra line.
fn kt_lines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\n' || b[i] == b'\r' {
            out.push(&s[start..i]);
            if b[i] == b'\r' && i + 1 < b.len() && b[i + 1] == b'\n' {
                i += 1;
            }
            i += 1;
            start = i;
        } else {
            i += 1;
        }
    }
    if start < b.len() || out.is_empty() {
        out.push(&s[start..]);
    }
    out
}

/// Length in UTF-16 code units, as Kotlin's `String.length` counts.
fn utf16_len(s: &str) -> usize {
    s.chars().map(|c| c.len_utf16()).sum()
}

/// Kotlin `String.take(n)` (by UTF-16 units; a surrogate pair straddling the cut is dropped whole).
fn kt_take(s: &str, n: usize) -> &str {
    let mut used = 0;
    for (i, c) in s.char_indices() {
        if used + c.len_utf16() > n {
            return &s[..i];
        }
        used += c.len_utf16();
    }
    s
}

/// Java `Float.toString`: shortest round-trip decimal, always with a point, `E` notation outside [1e-3, 1e7).
fn kt_float(v: f32) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let a = v.abs();
    if a != 0.0 && !(1e-3..1e7).contains(&a) {
        // Rust {:e} gives e.g. "1.5e7" / "1e-4"; Java wants "1.5E7" / "1.0E-4".
        let s = format!("{v:e}");
        let (m, e) = s.split_once('e').unwrap_or((s.as_str(), "0"));
        let m = if m.contains('.') { m.to_string() } else { format!("{m}.0") };
        return format!("{m}E{e}");
    }
    format!("{v:?}")
}

/// Kotlin `Math.round(Float)`.
fn kt_round(v: f32) -> i32 {
    if v.is_nan() {
        0
    } else {
        (v + 0.5).floor() as i32
    }
}

// ------------------------------------------------------------------ Templates (Templates.kt)

pub fn template_doc_ids() -> Vec<String> {
    ["blank", "letter", "resume", "meeting", "report", "proposal"].iter().map(|s| s.to_string()).collect()
}

pub fn template_sheet_ids() -> Vec<String> {
    ["blank", "budget", "invoice", "tasks", "grades", "expenses"].iter().map(|s| s.to_string()).collect()
}

pub fn template_deck_ids() -> Vec<String> {
    ["blank", "pitch", "update", "lesson", "event"].iter().map(|s| s.to_string()).collect()
}

fn p(style: PStyle, text: &str) -> Para {
    Para::text_para(style, text)
}

fn rich(rs: Vec<Run>) -> Para {
    Para::new(PStyle::Body, rs)
}

fn bold_run(t: &str) -> Run {
    Run { b: true, ..Run::plain(t) }
}

fn table_para(rows: Vec<Vec<&str>>) -> Para {
    let mut para = Para::default();
    para.table = Some(Table::new(rows.into_iter().map(|r| r.into_iter().map(|s| s.to_string()).collect()).collect(), true, None));
    para
}

fn aligned(mut para: Para, align: i32) -> Para {
    para.align = align;
    para
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// A day of the calendar, for the dates in a template.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Day {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Day {
    /// The day at the place of the person (see [`crate::numfmt::set_clock`]).
    pub fn today() -> Day {
        let (y, m, d) = crate::numfmt::civil(crate::numfmt::now().floor() as i64);
        Day { year: y as i32, month: m as u32, day: d as u32 }
    }

    fn month_name(&self) -> &'static str {
        MONTHS[(self.month.clamp(1, 12) - 1) as usize]
    }

    /// The day `n` days later (or earlier).
    fn plus(&self, n: i64) -> Day {
        let (y, m, d) = crate::numfmt::civil(crate::numfmt::days_from_civil(self.year as i64, self.month.clamp(1, 12) as i64, self.day.max(1) as i64) + n);
        Day { year: y as i32, month: m as u32, day: d as u32 }
    }

    /// 2 December 2026
    fn long(&self) -> String {
        format!("{} {} {}", self.day, self.month_name(), self.year)
    }

    /// 9 Dec
    fn short(&self) -> String {
        format!("{} {}", self.day, &self.month_name()[..3])
    }

    fn formula(&self) -> String {
        format!("=DATE({},{},{})", self.year, self.month, self.day)
    }
}

/// The day that the templates had before they took the day of today.
const SAMPLE_DAY: Day = Day { year: 2026, month: 12, day: 2 };

/// [`template_doc_on`] with a fixed day.
pub fn template_doc(id: &str) -> Doc {
    template_doc_on(id, SAMPLE_DAY)
}

/// A document template by id (unknown ids give the blank document, as the Kotlin `when` did). A letter, meeting notes, a report and a
/// proposal have the date `today`.
pub fn template_doc_on(id: &str, today: Day) -> Doc {
    use PStyle::*;
    let (date, month, due) = (today.long(), format!("{} {}", today.month_name(), today.year), today.plus(7).short());
    let paras = match id {
        "letter" => vec![
            aligned(p(Body, "Your Name"), 2), aligned(p(Body, "12 Street Name, City 100001"), 2), aligned(p(Body, "you@example.com · +91 98765 43210"), 2),
            p(Body, ""),
            p(Body, &date),
            p(Body, ""),
            p(Body, "Recipient Name"), p(Body, "Company Name"), p(Body, "Address line, City"),
            p(Body, ""),
            rich(vec![bold_run("Subject: "), Run::plain("What this letter is about")]),
            p(Body, ""),
            p(Body, "Dear Recipient Name,"),
            p(Body, "Start with the reason you are writing. Keep the first paragraph to two or three sentences so the reader knows at once what you need."),
            p(Body, "Add the details in the second paragraph: dates, amounts, references or anything the reader needs to act on your letter."),
            p(Body, "Close by saying what you expect next and how to reach you. Thank the reader for their time."),
            p(Body, ""),
            p(Body, "Sincerely,"), p(Body, ""), p(Body, "Your Name"),
        ],
        "resume" => vec![
            aligned(p(Title, "Your Name"), 1),
            aligned(p(Body, "City · you@example.com · +91 98765 43210 · linkedin.com/in/you"), 1),
            p(H1, "Summary"),
            p(Body, "Two or three lines about who you are, what you are good at and the kind of role you are looking for."),
            p(H1, "Experience"),
            rich(vec![bold_run("Job Title"), Run::plain(" — Company, City")]), rich(vec![Run { i: true, ..Run::plain("Jan 2023 – Present") }]),
            p(Bullet, "An achievement with a number: grew, cut, shipped or improved something by how much"),
            p(Bullet, "A responsibility that shows the size of your work"),
            p(Bullet, "A project you led and what came of it"),
            rich(vec![bold_run("Previous Job Title"), Run::plain(" — Company, City")]), rich(vec![Run { i: true, ..Run::plain("Jun 2020 – Dec 2022") }]),
            p(Bullet, "What you did and the result"),
            p(Bullet, "Tools or methods you used"),
            p(H1, "Education"),
            rich(vec![bold_run("Degree, Subject"), Run::plain(" — University, 2020")]),
            p(H1, "Skills"),
            p(Body, "Skill one · Skill two · Skill three · Language (fluent) · Tool or software"),
        ],
        "meeting" => vec![
            p(Title, "Meeting notes"),
            table_para(vec![vec!["Date", &date], vec!["Time", "10:00 – 10:45"], vec!["Attendees", "Name, Name, Name"], vec!["Notes by", "Name"]]),
            p(H1, "Agenda"),
            p(Number, "Updates since the last meeting"), p(Number, "Main topic to decide"), p(Number, "Anything else"),
            p(H1, "Notes"),
            p(Bullet, "Key point discussed"), p(Bullet, "Decision made and why"),
            p(H1, "Action items"),
            table_para(vec![vec!["Task", "Owner", "Due"], vec!["What needs to happen", "Name", &due], vec!["", "", ""]]),
            p(H1, "Next meeting"),
            p(Body, "Date, time and place."),
        ],
        "report" => vec![
            p(Title, "Report title"),
            p(Body, &format!("Prepared by Your Name · {month}")),
            p(H1, "Summary"),
            p(Body, "The main finding in one paragraph. Someone who reads only this part should know the result and what you recommend."),
            p(H1, "Background"),
            p(Body, "Why this report was written, what question it answers and what was looked at."),
            p(H1, "Findings"),
            p(H2, "First finding"),
            p(Body, "Explain the finding and the evidence for it."),
            table_para(vec![vec!["Measure", "Before", "After", "Change"], vec!["Measure one", "120", "150", "+25%"], vec!["Measure two", "40", "34", "-15%"]]),
            p(H2, "Second finding"),
            p(Body, "Explain the finding and the evidence for it."),
            p(H1, "Recommendations"),
            p(Number, "What to do first"), p(Number, "What to do next"), p(Number, "What to watch"),
            p(H1, "Conclusion"),
            p(Body, "A short closing paragraph."),
        ],
        "proposal" => vec![
            p(Title, "Project proposal"),
            p(Body, &format!("For: Client or team · From: Your Name · Date: {month}")),
            p(H1, "The problem"),
            p(Body, "What is not working today and who it affects."),
            p(H1, "What we propose"),
            p(Body, "The solution in plain words."),
            p(Bullet, "Deliverable one"), p(Bullet, "Deliverable two"), p(Bullet, "Deliverable three"),
            p(H1, "Timeline"),
            table_para(vec![vec!["Phase", "What happens", "When"], vec!["1. Discovery", "Interviews and research", "Week 1–2"], vec!["2. Build", "Make the first version", "Week 3–6"], vec!["3. Launch", "Release and measure", "Week 7"]]),
            p(H1, "Budget"),
            table_para(vec![vec!["Item", "Cost"], vec!["Work", "₹ 0"], vec!["Tools", "₹ 0"], vec!["Total", "₹ 0"]]),
            p(H1, "Next steps"),
            p(Body, "What you need from the reader to start."),
        ],
        _ => vec![p(Title, ""), Para::default()],
    };
    Doc::new(paras, Looks::default_looks())
}

/// One cell of a sheet template / a converted PDF sheet: row, column and the raw text (formulas start with '=').
#[derive(Clone, Debug, PartialEq)]
pub struct CellText {
    pub row: i32,
    pub col: i32,
    pub value: String,
}

/// The parts of a cell format the templates use (`CellFmt` bold / fill / number-format code).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TemplateFmt {
    pub row: i32,
    pub col: i32,
    pub bold: bool,
    pub fill: i32,
    pub num: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TemplateChart {
    pub chart_type: i32,
    pub r1: i32,
    pub c1: i32,
    pub r2: i32,
    pub c2: i32,
    pub header: bool,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetTemplate {
    pub name: String,
    pub cells: Vec<CellText>,
    pub fmts: Vec<TemplateFmt>,
    pub charts: Vec<TemplateChart>,
}

struct SheetBuilder {
    name: String,
    cells: Vec<CellText>,
    fmts: Vec<TemplateFmt>,
    charts: Vec<TemplateChart>,
}

impl SheetBuilder {
    fn new(name: &str) -> Self {
        SheetBuilder { name: name.into(), cells: Vec::new(), fmts: Vec::new(), charts: Vec::new() }
    }
    /// The Kotlin `Sheet.row`: empty strings are not set.
    fn row(&mut self, r: i32, values: &[&str]) {
        for (c, v) in values.iter().enumerate() {
            if !v.is_empty() {
                self.cells.push(CellText { row: r, col: c as i32, value: v.to_string() });
            }
        }
    }
    fn fmt(&mut self, r: i32, c: i32, f: (bool, i32, i32)) {
        self.fmts.push(TemplateFmt { row: r, col: c, bold: f.0, fill: f.1, num: f.2 });
    }
    fn fmt_row(&mut self, r: i32, cols: std::ops::RangeInclusive<i32>, f: (bool, i32, i32)) {
        for c in cols {
            self.fmt(r, c, f);
        }
    }
    fn build(self) -> SheetTemplate {
        SheetTemplate { name: self.name, cells: self.cells, fmts: self.fmts, charts: self.charts }
    }
}

/// [`template_sheet_on`] with a fixed day.
pub fn template_sheet(id: &str) -> SheetTemplate {
    template_sheet_on(id, SAMPLE_DAY)
}

/// A sheet template by id (unknown ids give a blank "Sheet1"). The sample dates of tasks and expenses are near `today`.
pub fn template_sheet_on(id: &str, today: Day) -> SheetTemplate {
    let day = |n: i64| today.plus(n).formula();
    let head = (true, 0xFFFDE99Bu32 as i32, 0);
    let bold = (true, 0, 0);
    let money = (false, 0, 4);
    let money_bold = (true, 0, 4);
    let pct = (false, 0, 2);
    let date = (false, 0, 5);
    match id {
        "budget" => {
            let mut s = SheetBuilder::new("Budget");
            s.row(0, &["Monthly budget"]);
            s.fmt(0, 0, bold);
            s.row(2, &["Income", "Amount"]);
            s.fmt_row(2, 0..=1, head);
            s.row(3, &["Salary", "60000"]);
            s.row(4, &["Other income", "5000"]);
            s.row(5, &["Total income", "=SUM(B4:B5)"]);
            s.fmt(5, 0, bold);
            s.fmt(5, 1, money_bold);
            for r in 3..=4 {
                s.fmt(r, 1, money);
            }
            s.row(7, &["Expenses", "Budget", "Actual", "Difference", "% of budget"]);
            s.fmt_row(7, 0..=4, head);
            let items = [("Rent", "18000"), ("Groceries", "9000"), ("Transport", "4000"), ("Bills and phone", "3500"), ("Eating out", "3000"), ("Savings", "12000"), ("Other", "3000")];
            for (k, (n, budget)) in items.iter().enumerate() {
                let r = 8 + k as i32;
                let x = r + 1;
                s.row(r, &[n, budget, "", &format!("=B{x}-C{x}"), &format!("=IF(B{x}=0,0,C{x}/B{x})")]);
                for c in 1..=3 {
                    s.fmt(r, c, money);
                }
                s.fmt(r, 4, pct);
            }
            let last = 8 + items.len() as i32;
            let end = last;
            s.row(last, &["Total", &format!("=SUM(B9:B{end})"), &format!("=SUM(C9:C{end})"), &format!("=SUM(D9:D{end})"), &format!("=IF(B{}=0,0,C{}/B{})", last + 1, last + 1, last + 1)]);
            s.fmt(last, 0, bold);
            for c in 1..=3 {
                s.fmt(last, c, money_bold);
            }
            s.fmt(last, 4, (true, 0, 2));
            s.row(last + 2, &["Left over this month", &format!("=B6-C{}", last + 1)]);
            s.fmt(last + 2, 0, bold);
            s.fmt(last + 2, 1, money_bold);
            s.build()
        }
        "invoice" => {
            let mut s = SheetBuilder::new("Invoice");
            s.row(0, &["INVOICE"]);
            s.fmt(0, 0, bold);
            s.row(2, &["From", "Your Business, Address, GSTIN"]);
            s.row(3, &["Bill to", "Client Name, Address"]);
            s.row(4, &["Invoice no.", "INV-001"]);
            s.row(5, &["Date", "=TODAY()"]);
            s.fmt(5, 1, date);
            s.row(6, &["Due", "=B6+30"]);
            s.fmt(6, 1, date);
            for r in 2..=6 {
                s.fmt(r, 0, bold);
            }
            s.row(8, &["Item", "Quantity", "Unit price", "Amount"]);
            s.fmt_row(8, 0..=3, head);
            let items = [("Design work (hours)", "10", "1500"), ("Development (hours)", "20", "2000"), ("Hosting (month)", "1", "800")];
            for (k, (n, q, u)) in items.iter().enumerate() {
                let r = 9 + k as i32;
                let x = r + 1;
                s.row(r, &[n, q, u, &format!("=B{x}*C{x}")]);
                s.fmt(r, 2, money);
                s.fmt(r, 3, money);
            }
            for r in 12..=14 {
                let x = r + 1;
                s.row(r, &["", "", "", &format!("=IF(B{x}=\"\",\"\",B{x}*C{x})")]);
                s.fmt(r, 2, money);
                s.fmt(r, 3, money);
            }
            s.row(16, &["", "", "Subtotal", "=SUM(D10:D15)"]);
            s.fmt(16, 3, money);
            s.row(17, &["", "", "Tax rate", "0.18"]);
            s.fmt(17, 3, pct);
            s.row(18, &["", "", "Tax", "=D17*D18"]);
            s.fmt(18, 3, money);
            s.row(19, &["", "", "Total due", "=D17+D19"]);
            s.fmt(19, 2, bold);
            s.fmt(19, 3, money_bold);
            s.row(21, &["Thank you for your business. Payment by bank transfer to: Bank, Account no., IFSC."]);
            s.build()
        }
        "tasks" => {
            let mut s = SheetBuilder::new("Tasks");
            s.row(0, &["Task", "Owner", "Due", "Status", "Days left"]);
            s.fmt_row(0, 0..=4, head);
            let tasks = [
                ["Write the brief", "Asha", &day(3), "Done"],
                ["Collect quotes", "Ravi", &day(8), "In progress"],
                ["Review designs", "Meera", &day(13), "Not started"],
                ["Launch", "Asha", &day(20), "Not started"],
            ];
            for (k, t) in tasks.iter().enumerate() {
                let r = 1 + k as i32;
                let x = r + 1;
                s.row(r, &[t[0], t[1], t[2], t[3], &format!("=IF(D{x}=\"Done\",\"\",C{x}-TODAY())")]);
                s.fmt(r, 2, date);
            }
            for r in 5..=10 {
                let x = r + 1;
                s.row(r, &["", "", "", "", &format!("=IF(OR(C{x}=\"\",D{x}=\"Done\"),\"\",C{x}-TODAY())")]);
                s.fmt(r, 2, date);
            }
            s.row(12, &["Done", "=COUNTIF(D2:D11,\"Done\")"]);
            s.row(13, &["In progress", "=COUNTIF(D2:D11,\"In progress\")"]);
            s.row(14, &["Not started", "=COUNTIF(D2:D11,\"Not started\")"]);
            s.row(15, &["Complete", "=IFERROR(B13/COUNTA(A2:A11),0)"]);
            s.fmt(15, 1, pct);
            for r in 12..=15 {
                s.fmt(r, 0, bold);
            }
            s.build()
        }
        "grades" => {
            let mut s = SheetBuilder::new("Grades");
            s.row(0, &["Student", "Test 1", "Test 2", "Test 3", "Average", "Grade", "Result"]);
            s.fmt_row(0, 0..=6, head);
            let students = [["Aarav", "78", "85", "91"], ["Diya", "92", "88", "95"], ["Kabir", "55", "61", "48"], ["Isha", "67", "72", "70"], ["Vihaan", "30", "35", "42"]];
            for (k, v) in students.iter().enumerate() {
                let r = 1 + k as i32;
                let x = r + 1;
                s.row(r, &[
                    v[0], v[1], v[2], v[3],
                    &format!("=ROUND(AVERAGE(B{x}:D{x}),1)"),
                    &format!("=IF(E{x}>=90,\"A\",IF(E{x}>=75,\"B\",IF(E{x}>=60,\"C\",IF(E{x}>=40,\"D\",\"F\"))))"),
                    &format!("=IF(E{x}>=40,\"Pass\",\"Fail\")"),
                ]);
            }
            s.row(7, &["Class average", "=ROUND(AVERAGE(B2:B6),1)", "=ROUND(AVERAGE(C2:C6),1)", "=ROUND(AVERAGE(D2:D6),1)", "=ROUND(AVERAGE(E2:E6),1)"]);
            s.row(8, &["Highest", "=MAX(B2:B6)", "=MAX(C2:C6)", "=MAX(D2:D6)", "=MAX(E2:E6)"]);
            s.row(9, &["Passed", "=COUNTIF(G2:G6,\"Pass\")"]);
            for r in 7..=9 {
                s.fmt(r, 0, bold);
            }
            s.build()
        }
        "expenses" => {
            let mut s = SheetBuilder::new("Expenses");
            s.row(0, &["Date", "Description", "Category", "Amount"]);
            s.fmt_row(0, 0..=3, head);
            let entries = [
                [&day(-2), "Train ticket", "Travel", "450"],
                [&day(-2), "Lunch with client", "Food", "1200"],
                [&day(-1), "Printer paper", "Office", "380"],
                [&day(0), "Taxi", "Travel", "260"],
            ];
            for (k, v) in entries.iter().enumerate() {
                let r = 1 + k as i32;
                s.row(r, v);
                s.fmt(r, 0, date);
                s.fmt(r, 3, money);
            }
            for r in 5..=14 {
                s.fmt(r, 0, date);
                s.fmt(r, 3, money);
            }
            s.row(16, &["By category", "", "Total"]);
            s.fmt_row(16, 0..=2, head);
            for (k, c) in ["Travel", "Food", "Office", "Other"].iter().enumerate() {
                let r = 17 + k as i32;
                s.row(r, &[c, "", &format!("=SUMIF(C2:C16,A{},D2:D16)", r + 1)]);
                s.fmt(r, 2, money);
            }
            s.row(21, &["Total", "", "=SUM(D2:D16)"]);
            s.fmt(21, 0, bold);
            s.fmt(21, 2, money_bold);
            s.charts.push(TemplateChart { chart_type: 1, r1: 17, c1: 0, r2: 20, c2: 2, header: false, title: "By category".into() });
            s.build()
        }
        _ => SheetBuilder::new("Sheet1").build(),
    }
}

/// One outline slide (title + one bullet per body line + speaker notes).
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineSlide {
    pub title: String,
    pub body: String,
    pub notes: String,
}

fn slide(title: &str, body: &str, notes: &str) -> OutlineSlide {
    OutlineSlide { title: title.into(), body: body.into(), notes: notes.into() }
}

/// A presentation template by id: the outline and the index of its theme.
pub fn template_deck(id: &str) -> (Vec<OutlineSlide>, i32) {
    match id {
        "pitch" => (vec![
            slide("Company name", "", "Say who you are and what the company does in one sentence. Thank them for their time."),
            slide("The problem", "Who has it\nHow they solve it today\nWhy that is not good enough", "Tell a short story about one real customer with this problem."),
            slide("Our solution", "What we make\nHow it works, in one sentence\nWhy it is better", ""),
            slide("Market", "Who buys it\nHow many of them there are\nWhat they spend today", ""),
            slide("Business model", "How we make money\nPrice and margin", ""),
            slide("Traction", "Users or customers\nGrowth per month\nA quote from a customer", ""),
            slide("Team", "Founder — background\nFounder — background", ""),
            slide("The ask", "How much we are raising\nWhat it pays for\nWhat it gets us to", "Pause after the number. Then say what the next 18 months look like."),
        ], 1),
        "update" => (vec![
            slide("Project update", "", ""),
            slide("Where we are", "Overall status: on track\nMilestone reached this week\nWhat changed since last time", ""),
            slide("Done", "Finished item\nFinished item\nFinished item", ""),
            slide("Next", "Planned item and owner\nPlanned item and owner", ""),
            slide("Risks", "Risk and what we are doing about it\nDependency we are waiting on", ""),
            slide("Help needed", "Decision we need\nPeople or budget we need", "Ask for the decision before the meeting ends; note who owns the follow-up."),
        ], 0),
        "lesson" => (vec![
            slide("Lesson title", "", ""),
            slide("Today you will learn", "Objective one\nObjective two\nObjective three", ""),
            slide("Key idea", "Explain the idea simply\nGive an everyday comparison", ""),
            slide("Example", "Work through one example step by step", ""),
            slide("Try it", "A short exercise\nTime: 5 minutes", "Walk around the room; help the first two who get stuck, then share their fix with everyone."),
            slide("Summary", "What we learnt\nHomework or next lesson", ""),
        ], 2),
        "event" => (vec![
            slide("Event name", "", ""),
            slide("When and where", "Date and time\nVenue and address\nHow to get there", ""),
            slide("Programme", "10:00 Welcome\n10:30 First session\n12:30 Lunch\n14:00 Workshops", ""),
            slide("Speakers", "Name — topic\nName — topic\nName — topic", ""),
            slide("Register", "Link or QR code\nLast date to register", ""),
        ], 3),
        // One title slide with empty boxes: example words would stay in the presentation.
        _ => (vec![slide("", "", "")], 0),
    }
}

// ------------------------------------------------------------------ DocLook (DocLook.kt)

/// Font family names drawn with a serif or monospace face: 0 sans-serif, 1 serif, 2 monospace.
pub fn font_family(name: Option<&str>) -> i32 {
    let Some(name) = name else { return 0 };
    let n = name.to_lowercase();
    const SERIF: &[&str] = &["times", "cambria", "georgia", "garamond", "book antiqua", "palatino", "serif", "baskerville", "bodoni", "century",
        "constantia", "minion", "caslon", "didot", "liberation serif", "dejavu serif", "noto serif", "source serif", "libre baskerville", "merriweather", "lora", "pt serif", "droid serif", "tinos",
        "mincho", "明朝", "simsun", "宋体", "mingliu", "細明體", "batang", "바탕", "song", "fangsong", "仿宋", "gungsuh", "궁서"];
    const MONO: &[&str] = &["courier", "consolas", "menlo", "monaco", "mono", "lucida console", "source code", "inconsolata", "fira code", "cousine"];
    if MONO.iter().any(|m| n.contains(m)) {
        2
    } else if SERIF.iter().any(|m| n.contains(m)) {
        1
    } else {
        0
    }
}

/// Light weights ("Calibri Light", "Segoe UI Light") are drawn lighter.
pub fn font_is_light(name: Option<&str>) -> bool {
    name.map(|n| {
        let n = n.to_lowercase();
        n.contains("light") || n.contains("thin")
    }) == Some(true)
}

/// The same page with values a renderer can use (`PageSetup.sane`): sizes within 1–60 inches, margins leave at
/// least an inch of text, the column gap at most a third of it, and the columns keep half of it.
pub fn page_sane(page: &PageSetup) -> PageSetup {
    fn ok(v: f32, d: f32, lo: f32, hi: f32) -> f32 {
        if v.is_nan() || v.is_infinite() { d } else { v.clamp(lo, hi) }
    }
    let w = ok(page.w, 595.3, 72.0, 4320.0);
    let h = ok(page.h, 841.9, 72.0, 4320.0);
    let mut l = ok(page.left, 72.0, 0.0, w);
    let mut r = ok(page.right, 72.0, 0.0, w);
    if w - l - r < 72.0 {
        let k = ((w - 72.0) / (l + r).max(1.0)).clamp(0.0, 1.0);
        l *= k;
        r *= k;
    }
    let mut t = ok(page.top, 72.0, 0.0, h);
    let mut b = ok(page.bottom, 72.0, 0.0, h);
    if h - t - b < 72.0 {
        let k = ((h - 72.0) / (t + b).max(1.0)).clamp(0.0, 1.0);
        t *= k;
        b *= k;
    }
    let c = page.cols.clamp(1, 4);
    let gap = ok(page.col_gap, 36.0, 0.0, PageSetup::widest_gap(w - l - r, c));
    PageSetup { w, h, left: l, right: r, top: t, bottom: b, cols: c, col_gap: gap, line_numbers: page.line_numbers, line_step: page.line_step, line_restart: page.line_restart, color: page.color, head_at: ok(page.head_at, 36.0, 0.0, h), foot_at: ok(page.foot_at, 36.0, 0.0, h), head_gap: page.head_gap, foot_gap: page.foot_gap, more: page.more.clone(), columns: page.columns.clone(), borders: page.borders.clone() }
}

// ------------------------------------------------------------------ Html (Html.kt)

fn css_color(c: i32) -> String {
    format!("#{:06x}", c & 0xFFFFFF)
}

fn look_css(l: &Look) -> String {
    let mut s = format!(
        "font-family:'{}',{};",
        l.font.replace('\'', ""),
        match font_family(Some(&l.font)) { 1 => "serif", 2 => "monospace", _ => "sans-serif" }
    );
    s.push_str(&format!("font-size:{}pt;margin:{}pt 0 {}pt 0;line-height:{};", kt_float(l.size_pt), kt_float(l.before), kt_float(l.after), kt_float(l.line)));
    if l.color != 0 {
        s.push_str(&format!("color:{};", css_color(l.color)));
    }
    s.push_str(if l.bold { "font-weight:bold;" } else { "font-weight:normal;" });
    if l.italic {
        s.push_str("font-style:italic;");
    }
    s
}

fn html_runs(rs: &[Run], note_count: usize) -> String {
    let mut out = String::new();
    for r in rs {
        let mut x = String::new();
        for (t, n) in notes::split(&r.text, note_count) {
            if n == 0 {
                x.push_str(&xml_escape(&t).replace('\n', "<br>").replace('\t', "&emsp;"));
            } else {
                x.push_str(&format!("<sup><a href=\"#fn{n}\" id=\"ref{n}\">{n}</a></sup>"));
            }
        }
        let mut st = String::new();
        if r.size > 0.0 {
            st.push_str(&format!("font-size:{}pt;", kt_float(r.size)));
        }
        if r.color != 0 {
            st.push_str(&format!("color:{};", css_color(r.color)));
        }
        if r.hl != 0 {
            st.push_str(&format!("background:{};", css_color(r.hl)));
        }
        if r.spacing != 0.0 {
            st.push_str(&format!("letter-spacing:{}pt;", kt_float(r.spacing)));
        }
        if r.small_caps {
            st.push_str("font-variant:small-caps;");
        }
        if r.caps {
            st.push_str("text-transform:uppercase;");
        }
        if r.u && r.u_style != 0 {
            st.push_str(&format!("text-decoration:underline;text-decoration-style:{};", ["solid", "double", "dotted", "wavy", "dashed"][r.u_style.clamp(0, 4) as usize]));
        }
        if let Some(f) = &r.font {
            st.push_str(&format!("font-family:'{}';", f.replace('\'', "")));
        }
        if !st.is_empty() {
            x = format!("<span style=\"{st}\">{x}</span>");
        }
        if r.b {
            x = format!("<b>{x}</b>");
        }
        if r.i {
            x = format!("<i>{x}</i>");
        }
        if r.u {
            x = format!("<u>{x}</u>");
        }
        if r.strike && !r.double_strike {
            x = format!("<s>{x}</s>");
        }
        if r.double_strike {
            x = format!("<s style=\"text-decoration-style:double\">{x}</s>");
        }
        if r.va == 1 {
            x = format!("<sup>{x}</sup>");
        } else if r.va == 2 {
            x = format!("<sub>{x}</sub>");
        }
        if let Some(link) = &r.link {
            x = format!("<a href=\"{}\">{x}</a>", xml_escape(link));
        }
        out.push_str(&x);
    }
    out
}

/// A document as one self-contained web page (`Html.write`): styles as h1–h6 / p / blockquote / pre, nested
/// lists, tables, pictures as data URIs, character formatting as inline CSS, links, footnotes at the end, and
/// the page's look from the document's styles. Tracked changes are accepted first. This is a faithful port of
/// the Kotlin writer (byte-identical output), not the richer `docs::html` writer behind `docToHtml`.
pub fn html_write(doc: &Doc, title: &str) -> String {
    let m = doc.accepted();
    let lk = &m.looks;
    let body = lk.body();
    let mut sb = format!("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{}</title>\n<style>\n", xml_escape(title));
    sb.push_str(&format!("body{{{}max-width:{}pt;margin:2em auto;padding:0 16px}}\n", look_css(&body), kt_float(lk.page.w - lk.page.left - lk.page.right)));
    for (tag, style) in [("h1", PStyle::H1), ("h2", PStyle::H2), ("h3", PStyle::H3), ("h4", PStyle::H4), ("h5", PStyle::H5), ("h6", PStyle::H6),
        (".title", PStyle::Title), (".subtitle", PStyle::Subtitle), ("blockquote", PStyle::Quote), ("pre", PStyle::Code), ("p", PStyle::Body), ("li", PStyle::Bullet)] {
        sb.push_str(&format!("{tag}{{{}}}\n", look_css(lk.style(style).unwrap_or(&body))));
    }
    sb.push_str("pre{white-space:pre-wrap;margin:0}blockquote{margin-left:2em}table{border-collapse:collapse;width:100%}td{padding:2pt 5pt;vertical-align:top}table.b td{border:0.5pt solid #000}img{max-width:100%}.footnotes{font-size:9pt;border-top:1px solid #888;margin-top:2em}\n</style></head><body>\n");
    if !kt_is_blank(&m.header) {
        sb.push_str(&format!("<header>{}</header>\n", xml_escape(&m.header)));
    }
    let note_count = m.footnotes.len();
    // Open lists: a stack of tags, one per level.
    let mut open: Vec<&str> = Vec::new();
    fn close_lists(sb: &mut String, open: &mut Vec<&str>, to: usize) {
        while open.len() > to {
            let Some(tag) = open.pop() else { break };
            sb.push_str(&format!("</li></{tag}>"));
        }
    }
    let mut pre = false;
    for (index, para) in m.paras.iter().enumerate() {
        if pre && para.style != PStyle::Code {
            sb.push_str("</pre>\n");
            pre = false;
        }
        if lists::is_list(para) && para.table.is_none() && para.image.is_none() {
            let tag = if para.style == PStyle::Number { "ol" } else { "ul" };
            let want = (para.level.clamp(0, lists::MAX) + 1) as usize;
            if open.len() >= want && open[want - 1] != tag {
                close_lists(&mut sb, &mut open, want - 1);
            }
            if open.len() < want {
                while open.len() < want {
                    let t = if open.len() == want - 1 { tag } else { "ul" };
                    if t == "ol" {
                        sb.push_str(&format!("<ol type=\"{}\">", ["1", "a", "i"][open.len() % 3]));
                    } else {
                        sb.push_str("<ul>");
                    }
                    open.push(t);
                }
            } else {
                close_lists(&mut sb, &mut open, want);
                sb.push_str("</li>");
            }
            sb.push_str(&format!("<li>{}", html_runs(&para.runs, note_count)));
            continue;
        }
        if !open.is_empty() {
            close_lists(&mut sb, &mut open, 0);
            sb.push('\n');
        }
        let al = match para.align { 1 => "text-align:center;", 2 => "text-align:right;", 3 => "text-align:justify;", _ => "" };
        let mut ind = String::new();
        if para.indent > 0.0 {
            ind.push_str(&format!("margin-left:{}pt;", kt_float(para.indent)));
        }
        if para.first_line != 0.0 {
            ind.push_str(&format!("text-indent:{}pt;", kt_float(para.first_line)));
        }
        if para.page_break {
            ind.push_str("page-break-before:always;");
        }
        let style_attr = if al.is_empty() && ind.is_empty() { String::new() } else { format!(" style=\"{al}{ind}\"") };
        if let Some(im) = &para.image {
            let mime = match im.ext.to_lowercase().as_str() {
                "jpg" | "jpeg" => "image/jpeg",
                "gif" => "image/gif",
                "webp" => "image/webp",
                _ => "image/png",
            };
            sb.push_str(&format!("<p{style_attr}><img src=\"data:{mime};base64,{}\" style=\"width:{}%\" alt=\"\"></p>\n",
                crate::docs::html::base64_encode(&im.bytes), kt_round(im.frac * 100.0)));
        } else if let Some(t) = &para.table {
            sb.push_str(if t.borders { "<table class=\"b\">" } else { "<table>" });
            sb.push_str("<colgroup>");
            for f in t.fractions() {
                sb.push_str(&format!("<col style=\"width:{}%\">", kt_round(f * 100.0)));
            }
            sb.push_str("</colgroup>");
            for (ri, row) in t.rows.iter().enumerate() {
                sb.push_str("<tr>");
                for (ci, cell) in row.iter().enumerate() {
                    let covered = t.spans.iter().any(|((sr, sc), (rs, cs))| {
                        let (sr, sc, rs, cs) = (*sr as usize, *sc as usize, *rs as usize, *cs as usize);
                        (sr != ri || sc != ci) && ri >= sr && ri < sr + rs && ci >= sc && ci < sc + cs
                    });
                    if !covered {
                        let (rs, cs) = t.spans.iter().find(|(k, _)| *k == (ri as u32, ci as u32)).map(|(_, v)| *v).unwrap_or((1, 1));
                        let sh = t.shading.iter().find(|(k, _)| *k == (ri as u32, ci as u32)).map(|(_, v)| format!("background:{};", css_color(*v))).unwrap_or_default();
                        sb.push_str("<td");
                        if cs > 1 {
                            sb.push_str(&format!(" colspan=\"{cs}\""));
                        }
                        if rs > 1 {
                            sb.push_str(&format!(" rowspan=\"{rs}\""));
                        }
                        if !sh.is_empty() {
                            sb.push_str(&format!(" style=\"{sh}\""));
                        }
                        sb.push_str(&format!(">{}</td>", xml_escape(cell).replace('\n', "<br>")));
                    }
                }
                sb.push_str("</tr>");
            }
            sb.push_str("</table>\n");
        } else if let Some(tb) = &para.text_box {
            sb.push_str(&format!("<div style=\"border:1pt solid #888;padding:8pt;{}{}\">{}</div>\n",
                if tb.fill != 0 { format!("background:{};", css_color(tb.fill)) } else { String::new() },
                match tb.shape { 2 => "border-radius:50%;", 1 => "border-radius:12pt;", _ => "" },
                xml_escape(&tb.text).replace('\n', "<br>")));
        } else {
            let mut body_html = String::new();
            for b in m.bookmarks.iter().filter(|b| b.para == Some(index)) {
                body_html.push_str(&format!("<a id=\"{}\"></a>", xml_escape(&b.name)));
            }
            let runs_html = html_runs(&para.runs, note_count);
            body_html.push_str(if runs_html.is_empty() { "<br>" } else { &runs_html });
            match para.style {
                PStyle::Title => sb.push_str(&format!("<p class=\"title\"{style_attr}>{body_html}</p>")),
                PStyle::Subtitle => sb.push_str(&format!("<p class=\"subtitle\"{style_attr}>{body_html}</p>")),
                PStyle::H1 | PStyle::H2 | PStyle::H3 | PStyle::H4 | PStyle::H5 | PStyle::H6 => {
                    let n = para.style.outline();
                    sb.push_str(&format!("<h{n}{style_attr}>{body_html}</h{n}>"));
                }
                PStyle::Quote => sb.push_str(&format!("<blockquote{style_attr}>{body_html}</blockquote>")),
                PStyle::Code => {
                    if !pre {
                        sb.push_str("<pre>");
                    }
                    sb.push_str(&xml_escape(&para.text()));
                    pre = true;
                }
                _ => sb.push_str(&format!("<p{style_attr}>{body_html}</p>")),
            }
            sb.push('\n');
        }
    }
    if pre {
        sb.push_str("</pre>\n");
    }
    if !open.is_empty() {
        close_lists(&mut sb, &mut open, 0);
        sb.push('\n');
    }
    if note_count > 0 {
        sb.push_str("<section class=\"footnotes\"><ol>");
        for (i, t) in m.footnotes.iter().enumerate() {
            sb.push_str(&format!("<li id=\"fn{}\">{} <a href=\"#ref{}\">↩</a></li>", i + 1, xml_escape(t), i + 1));
        }
        sb.push_str("</ol></section>\n");
    }
    if !kt_is_blank(&m.footer) {
        sb.push_str(&format!("<footer>{}</footer>\n", xml_escape(&m.footer)));
    }
    sb.push_str("</body></html>\n");
    sb
}

// ------------------------------------------------------------------ PdfConvert (PdfConvert.kt)

/// Java regex `\s` (without UNICODE_CHARACTER_CLASS).
fn regex_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r')
}

/// The Kotlin `Bullet` regex `^\s*([•▪◦·\-–*]|\d{1,3}[.)]|[a-zA-Z][.)])\s+`: the byte length of the match at
/// the start of [s], or None. (Java `\d` is ASCII digits here.)
fn bullet_match(s: &str) -> Option<usize> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut i = 0;
    while i < chars.len() && regex_space(chars[i].1) {
        i += 1;
    }
    if i >= chars.len() {
        return None;
    }
    // End (char index) of the marker for each alternative, in regex order.
    let mut ends: Vec<usize> = Vec::new();
    if "•▪◦·-–*".contains(chars[i].1) {
        ends.push(i + 1);
    }
    let digits = chars[i..].iter().take_while(|(_, c)| c.is_ascii_digit()).count();
    for take in (1..=digits.min(3)).rev() {
        if chars.get(i + take).is_some_and(|(_, c)| *c == '.' || *c == ')') {
            ends.push(i + take + 1);
        }
    }
    if chars[i].1.is_ascii_alphabetic() && chars.get(i + 1).is_some_and(|(_, c)| *c == '.' || *c == ')') {
        ends.push(i + 2);
    }
    for end in ends {
        let mut j = end;
        while j < chars.len() && regex_space(chars[j].1) {
            j += 1;
        }
        if j > end {
            return Some(if j < chars.len() { chars[j].0 } else { s.len() });
        }
    }
    None
}

/// PDF page texts as a document: one paragraph per run of lines (wrapped lines join, list markers become
/// bullets, headings survive), each page after the first starting on a new page.
pub fn pdf_to_doc(pages: &[String]) -> Doc {
    let mut paras: Vec<Para> = Vec::new();
    for (pi, page) in pages.iter().enumerate() {
        let lines: Vec<&str> = kt_lines(page).into_iter().map(kt_trim_end).collect();
        let longest = lines.iter().map(|l| utf16_len(kt_trim(l))).max().unwrap_or(0);
        let mut texts: Vec<String> = Vec::new();
        let mut cur: Option<String> = None;
        let mut prev_long = false;
        for raw in &lines {
            let line = kt_trim(raw);
            if line.is_empty() {
                if let Some(c) = cur.take() {
                    texts.push(c);
                }
                prev_long = false;
                continue;
            }
            match &mut cur {
                Some(c) if prev_long && bullet_match(line).is_none() => {
                    if c.ends_with('-') && line.chars().next().is_some_and(|ch| ch.is_lowercase()) {
                        c.pop();
                    } else {
                        c.push(' ');
                    }
                    c.push_str(line);
                }
                _ => {
                    if let Some(c) = cur.take() {
                        texts.push(c);
                    }
                    cur = Some(line.to_string());
                }
            }
            prev_long = longest >= 30 && utf16_len(line) as f64 >= longest as f64 * 0.7;
        }
        if let Some(c) = cur.take() {
            texts.push(c);
        }
        if texts.is_empty() {
            texts.push(String::new());
        }
        let more_below = texts.len() > 1;
        for (i, t) in texts.iter().enumerate() {
            let style = if bullet_match(t).is_some()
                && kt_trim_start(t).chars().next().is_some_and(|c| !c.is_alphanumeric())
            {
                PStyle::Bullet
            } else if pdf_heading_level(t, i == 0, more_below) == 1 {
                PStyle::H1
            } else if pdf_heading_level(t, i == 0, more_below) == 2 {
                PStyle::H2
            } else {
                PStyle::Body
            };
            let text = if style == PStyle::Bullet {
                t[bullet_match(t).unwrap_or(0)..].to_string()
            } else {
                t.clone()
            };
            let mut para = Para::text_para(style, &text);
            if i == 0 && pi > 0 {
                para.page_break = true;
            }
            paras.push(para);
        }
    }
    Doc::new(paras, Looks::default_looks())
}

/// One sheet of a converted PDF: its name and its cells.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfSheet {
    pub name: String,
    pub cells: Vec<CellText>,
}

/// One sheet per page with rows; numbers stay numbers (see [`pdf_clean_cell`]). No pages: one blank sheet.
pub fn pdf_to_workbook(pages: &[Vec<Vec<String>>]) -> Vec<PdfSheet> {
    let mut sheets = Vec::new();
    for (pi, rows) in pages.iter().enumerate() {
        if rows.is_empty() {
            continue;
        }
        let mut cells = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                if !kt_is_blank(v) {
                    cells.push(CellText { row: r as i32, col: c as i32, value: pdf_clean_cell(v) });
                }
            }
        }
        sheets.push(PdfSheet { name: format!("Page {}", pi + 1), cells });
    }
    if sheets.is_empty() {
        sheets.push(PdfSheet { name: "Sheet1".into(), cells: Vec::new() });
    }
    sheets
}

/// 1 or 2 when [t] reads as a heading, 0 when it is body text.
pub fn pdf_heading_level(t: &str, first_on_page: bool, more_below: bool) -> i32 {
    let s = kt_trim(t);
    let len = utf16_len(s);
    if !(3..=90).contains(&len) || s.ends_with('.') || s.ends_with(',') {
        return 0;
    }
    // ^(\d+(\.\d+)*)\.?\s+\p{Lu} with regex backtracking: longest numbering first.
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut group_ends: Vec<usize> = Vec::new(); // char index just past a valid numbering group
    let mut i = 0;
    if i < chars.len() && chars[i].1.is_ascii_digit() {
        while i < chars.len() && chars[i].1.is_ascii_digit() {
            i += 1;
        }
        group_ends.push(i);
        while i + 1 < chars.len() && chars[i].1 == '.' && chars[i + 1].1.is_ascii_digit() {
            i += 1;
            while i < chars.len() && chars[i].1.is_ascii_digit() {
                i += 1;
            }
            group_ends.push(i);
        }
    }
    for &end in group_ends.iter().rev() {
        let mut j = end;
        if j < chars.len() && chars[j].1 == '.' {
            j += 1;
        }
        let spaces = j;
        while j < chars.len() && regex_space(chars[j].1) {
            j += 1;
        }
        if j > spaces && j < chars.len() && chars[j].1.is_uppercase() {
            let group = &s[..chars[end - 1].0 + 1];
            return if group.matches('.').count() == 0 { 1 } else { 2 };
        }
        // The optional dot may also be left unconsumed, but then \s+ would have to match it: impossible.
    }
    let letters: Vec<char> = s.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.iter().map(|c| c.len_utf16()).sum::<usize>() >= 4 && letters.iter().all(|c| c.is_uppercase()) {
        return 1;
    }
    if first_on_page && more_below && len <= 60 && s.matches(' ').count() <= 8
        && s.chars().next().is_some_and(|c| c.is_uppercase())
    {
        return 2;
    }
    0
}

/// One outline slide per PDF page (long pages continue on another slide with the same title); speaker notes
/// say which PDF page each slide came from. No pages: one "Untitled" slide.
pub fn pdf_to_deck_outline(pages: &[String]) -> Vec<OutlineSlide> {
    let mut slides = Vec::new();
    for (pi, page) in pages.iter().enumerate() {
        let lines: Vec<&str> = kt_lines(page).into_iter().map(kt_trim).filter(|l| !l.is_empty()).collect();
        if lines.is_empty() {
            slides.push(slide(&format!("Page {}", pi + 1), "", &format!("From PDF page {}", pi + 1)));
            continue;
        }
        let title = kt_take(lines[0], 120);
        let body: Vec<&str> = lines[1..].iter().map(|l| &l[bullet_match(l).unwrap_or(0)..]).collect();
        if body.is_empty() {
            slides.push(slide(title, "", &format!("From PDF page {}", pi + 1)));
        } else {
            for (chunk, part) in body.chunks(12).enumerate() {
                let t = if chunk == 0 { title.to_string() } else { format!("{title} (continued)") };
                slides.push(slide(&t, &part.join("\n"), &format!("From PDF page {}", pi + 1)));
            }
        }
    }
    if slides.is_empty() {
        slides.push(slide("Untitled", "", ""));
    }
    slides
}

fn is_plain_number(s: &str) -> bool {
    // ^-?\d+(\.\d+)?$
    let s = s.strip_prefix('-').unwrap_or(s);
    let (int, frac) = match s.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    !int.is_empty() && int.bytes().all(|b| b.is_ascii_digit())
        && frac.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
}

fn is_grouped_number(s: &str) -> bool {
    // ^-?\d{1,3}(,\d{3})+(\.\d+)?$
    let s = s.strip_prefix('-').unwrap_or(s);
    let (int, frac) = match s.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    if frac.is_some_and(|f| f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    let mut groups = int.split(',');
    let first = groups.next().unwrap_or("");
    if first.is_empty() || first.len() > 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let rest: Vec<&str> = groups.collect();
    !rest.is_empty() && rest.iter().all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()))
}

/// "1,234.50" becomes 1234.50 so it counts as a number; anything that would read as a formula is kept as text.
pub fn pdf_clean_cell(v: &str) -> String {
    let t = kt_trim(v);
    let n = t.replace(',', "");
    if is_plain_number(&n) && (!t.contains(',') || is_grouped_number(t)) {
        return n;
    }
    let second = t.chars().nth(1);
    if t.starts_with('=') || (t.starts_with('+') && utf16_len(t) > 1 && second.is_some_and(|c| !c.is_numeric())) {
        format!("'{t}")
    } else {
        t.to_string()
    }
}

/// A line of a PDF comparison: 0 same, 1 added, 2 removed (the Kotlin `Change` ordinals).
#[derive(Clone, Debug, PartialEq)]
pub struct DiffLine {
    pub change: i32,
    pub text: String,
    pub page_a: i32,
    pub page_b: i32,
}

/// Compares two documents line by line (whitespace normalised, empty lines ignored) with Myers' algorithm.
/// Pages are 1-based; a removed line has the page it was on in [a], an added one the page in [b].
pub fn pdf_compare(a: &[String], b: &[String]) -> Vec<DiffLine> {
    fn flat(pages: &[String]) -> Vec<(String, i32)> {
        let mut out = Vec::new();
        for (p, t) in pages.iter().enumerate() {
            for line in kt_lines(t) {
                // trim, then collapse each run of Java-regex \s to one space
                let trimmed = kt_trim(line);
                let mut norm = String::new();
                let mut in_space = false;
                for c in trimmed.chars() {
                    if regex_space(c) {
                        if !in_space {
                            norm.push(' ');
                        }
                        in_space = true;
                    } else {
                        norm.push(c);
                        in_space = false;
                    }
                }
                if !norm.is_empty() {
                    out.push((norm, p as i32 + 1));
                }
            }
        }
        out
    }
    let x = flat(a);
    let y = flat(b);
    let xa: Vec<&str> = x.iter().map(|(t, _)| t.as_str()).collect();
    let yb: Vec<&str> = y.iter().map(|(t, _)| t.as_str()).collect();
    let ops = pdf_myers(&xa, &yb, 4000);
    let mut out = Vec::with_capacity(ops.len());
    let (mut i, mut j) = (0usize, 0usize);
    for op in ops {
        match op {
            0 => {
                out.push(DiffLine { change: op, text: x[i].0.clone(), page_a: x[i].1, page_b: y[j].1 });
                i += 1;
                j += 1;
            }
            2 => {
                let page_b = y.get(j).or_else(|| y.last()).map(|(_, p)| *p).unwrap_or(0);
                out.push(DiffLine { change: op, text: x[i].0.clone(), page_a: x[i].1, page_b });
                i += 1;
            }
            _ => {
                let page_a = x.get(i).or_else(|| x.last()).map(|(_, p)| *p).unwrap_or(0);
                out.push(DiffLine { change: op, text: y[j].0.clone(), page_a, page_b: y[j].1 });
                j += 1;
            }
        }
    }
    out
}

/// The edit script from [a] to [b] as `Change` ordinals. Past [max_d] differences the rest is reported as
/// removed then added (still correct, less tidy).
pub fn pdf_myers<T: PartialEq>(a: &[T], b: &[T], max_d: i32) -> Vec<i32> {
    // Common start and end first: the usual case (a few edits in a long document) then costs almost nothing.
    let mut pre = 0;
    while pre < a.len() && pre < b.len() && a[pre] == b[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < a.len() - pre && suf < b.len() - pre && a[a.len() - 1 - suf] == b[b.len() - 1 - suf] {
        suf += 1;
    }
    let ca = &a[pre..a.len() - suf];
    let cb = &b[pre..b.len() - suf];
    let (n, m) = (ca.len() as i32, cb.len() as i32);
    let mut mid: Vec<i32> = Vec::new();
    let max = (n + m).min(max_d);
    let off = max + 1;
    let mut v = vec![0i32; (2 * max + 3) as usize];
    let mut trace: Vec<Vec<i32>> = Vec::new();
    let mut found = n == 0 && m == 0;
    if !found {
        'outer: for d in 0..=max {
            trace.push(v.clone());
            let mut k = -d;
            while k <= d {
                let mut xx = if k == -d || (k != d && v[(off + k - 1) as usize] < v[(off + k + 1) as usize]) {
                    v[(off + k + 1) as usize]
                } else {
                    v[(off + k - 1) as usize] + 1
                };
                let mut yy = xx - k;
                while xx < n && yy < m && ca[xx as usize] == cb[yy as usize] {
                    xx += 1;
                    yy += 1;
                }
                v[(off + k) as usize] = xx;
                if xx >= n && yy >= m {
                    found = true;
                    break 'outer;
                }
                k += 2;
            }
        }
    }
    if !found {
        mid.extend(std::iter::repeat_n(2, n as usize));
        mid.extend(std::iter::repeat_n(1, m as usize));
    } else if n + m > 0 {
        let (mut xx, mut yy) = (n, m);
        for d in (0..trace.len() as i32).rev() {
            let vv = &trace[d as usize];
            let k = xx - yy;
            let prev_k = if k == -d || (k != d && vv[(off + k - 1) as usize] < vv[(off + k + 1) as usize]) { k + 1 } else { k - 1 };
            let px = vv[(off + prev_k) as usize];
            let py = px - prev_k;
            while xx > px && yy > py {
                mid.push(0);
                xx -= 1;
                yy -= 1;
            }
            if d > 0 {
                if xx == px {
                    mid.push(1);
                    yy -= 1;
                } else {
                    mid.push(2);
                    xx -= 1;
                }
            }
        }
        mid.reverse();
    }
    let mut out = vec![0i32; pre];
    out.extend(mid);
    out.extend(std::iter::repeat_n(0, suf));
    out
}

/// A readable comparison report: counts, then each change with its page, unchanged lines left out.
pub fn pdf_report(diff: &[DiffLine], name_a: &str, name_b: &str) -> String {
    let added = diff.iter().filter(|d| d.change == 1).count();
    let removed = diff.iter().filter(|d| d.change == 2).count();
    let mut sb = format!("Compared \"{name_a}\" with \"{name_b}\"\n");
    if added == 0 && removed == 0 {
        sb.push_str("The text is the same.\n");
        return sb;
    }
    sb.push_str(&format!("{removed} line(s) removed, {added} line(s) added\n\n"));
    for d in diff {
        match d.change {
            2 => sb.push_str(&format!("− [p{}] {}\n", d.page_a, d.text)),
            1 => sb.push_str(&format!("+ [p{}] {}\n", d.page_b, d.text)),
            _ => {}
        }
    }
    sb
}

// ------------------------------------------------------------------ MailMerge (MailMerge.kt)

/// The placeholder for a field name, as written in the document: `«Name»`.
pub fn merge_mark(name: &str) -> String {
    format!("«{}»", kt_trim(name))
}

/// The field names used in the document (body, tables, header and footer), in order of first use.
pub fn merge_doc_field_names(doc: &Doc) -> Vec<String> {
    let mut texts: Vec<String> = vec![doc.header.clone(), doc.footer.clone()];
    if doc.first_page {
        texts.push(doc.first_header.clone());
        texts.push(doc.first_footer.clone());
    }
    if doc.even_odd {
        texts.push(doc.even_header.clone());
        texts.push(doc.even_footer.clone());
    }
    for para in &doc.paras {
        texts.push(para.text());
        if let Some(t) = &para.table {
            for row in &t.rows {
                texts.extend(row.iter().cloned());
            }
        }
    }
    merge_field_names(&texts)
}

/// Spans (start, end-exclusive in UTF-16 units, name) of «Field» placeholders: 1–64 chars, no nested «, no
/// newline — the Kotlin `FIELD` regex, with offsets as Kotlin string indexes count them.
fn merge_field_spans(text: &str) -> Vec<(usize, usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    // UTF-16 offset of each char index, plus the total at the end.
    let mut offs: Vec<usize> = Vec::with_capacity(chars.len() + 1);
    let mut acc = 0;
    for c in &chars {
        offs.push(acc);
        acc += c.len_utf16();
    }
    offs.push(acc);
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '«' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        let mut name = String::new();
        let mut name_len = 0usize; // UTF-16 units, as Kotlin's {1,64} counts
        let mut ok = false;
        while j < chars.len() {
            let c = chars[j];
            if c == '»' {
                ok = !name.is_empty() && name_len <= 64;
                break;
            }
            if c == '«' || c == '\n' || name_len >= 64 {
                break;
            }
            name.push(c);
            name_len += c.len_utf16();
            j += 1;
        }
        if ok {
            out.push((offs[i], offs[j + 1], name));
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

fn eq_ignore_case(a: &str, b: &str) -> bool {
    // Kotlin String.equals(other, ignoreCase = true): same UTF-16 length, chars equal ignoring case.
    utf16_len(a) == utf16_len(b)
        && a.chars().zip(b.chars()).all(|(x, y)| x == y || x.to_lowercase().eq(y.to_lowercase()) || x.to_uppercase().eq(y.to_uppercase()))
}

/// Runs with each «Field» replaced by the record's value; each value takes the format of its placeholder's
/// first character. Unknown fields stay. One pass over the runs (a big merge fills tens of thousands of
/// paragraphs, so this avoids re-slicing the run list per field).
fn merge_fill_runs(rs: &[Run], rec: &[(String, String)]) -> Vec<Run> {
    let t = runs::plain(rs);
    if !t.contains('«') {
        return rs.to_vec();
    }
    let fields: Vec<(usize, usize, Option<&str>)> = merge_field_spans(&t).into_iter()
        .map(|(start, end, name)| {
            let value = rec.iter().find(|(k, _)| eq_ignore_case(kt_trim(k), kt_trim(&name))).map(|(_, v)| v.as_str());
            (start, end, value)
        })
        .collect();
    if fields.iter().all(|(_, _, v)| v.is_none()) {
        return rs.to_vec();
    }
    // UTF-16 offset of each run's start, and the total.
    let mut offsets: Vec<usize> = Vec::with_capacity(rs.len() + 1);
    let mut acc = 0;
    for r in rs {
        offsets.push(acc);
        acc += utf16_len(&r.text);
    }
    offsets.push(acc);
    // The pieces of the original runs covering the UTF-16 window [from, to).
    let emit = |out: &mut Vec<Run>, from: usize, to: usize| {
        for (idx, r) in rs.iter().enumerate() {
            let (o, len) = (offsets[idx], offsets[idx + 1] - offsets[idx]);
            let (s, e) = (from.max(o), to.min(o + len));
            if s < e {
                let (mut a, mut start, mut end) = (0usize, r.text.len(), r.text.len());
                for (bi, c) in r.text.char_indices() {
                    if a == s - o {
                        start = bi;
                    }
                    if a == e - o {
                        end = bi;
                    }
                    a += c.len_utf16();
                }
                if a == e - o {
                    end = r.text.len();
                }
                if start == r.text.len() && s == o {
                    start = 0;
                }
                out.push(Run { text: r.text[start..end].to_string(), ..r.clone() });
            }
        }
    };
    let mut out: Vec<Run> = Vec::new();
    let mut cursor = 0usize;
    for (start, end, value) in fields {
        let Some(value) = value else { continue };
        emit(&mut out, cursor, start);
        // The format of the placeholder's first character: the run containing offset `start`
        // (Runs.formatAt(start + 1) in the Kotlin version).
        let fmt = rs.iter().zip(&offsets).rev().find(|(_, o)| **o <= start).map(|(r, _)| r.clone()).unwrap_or_else(|| Run::plain(""));
        out.push(Run { text: value.to_string(), ..fmt });
        cursor = end;
    }
    emit(&mut out, cursor, acc);
    runs::norm(out)
}

/// One paragraph of a merged document: its text, the text of its cells with their formats, and the text of its box.
fn merge_para(s: &Para, rec: &[(String, String)], marks: &dyn Fn(&str) -> String) -> Para {
    let text = |t: &str| merge_fill(&marks(t), &rec.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(), &rec.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>());
    let mut para = s.clone();
    para.runs.iter_mut().for_each(|r| r.text = marks(&r.text));
    para.runs = merge_fill_runs(&para.runs, rec);
    if let Some(t) = &mut para.table {
        t.rows.iter_mut().flatten().for_each(|c| *c = text(c));
        t.rich.iter_mut().flat_map(|c| &mut c.1).for_each(|p| *p = merge_para(p, rec, marks));
    }
    if let Some(b) = &mut para.text_box {
        b.text = text(&b.text);
    }
    para
}

/// A new document with one filled copy of [doc] per record, each starting on a new page. All formats, pictures, headers and
/// pages of the document stay. The notes get new numbers across the copies. When the document has sections, or a field in a
/// header or footer, each copy has sections of its own, so that each letter shows its own header. Comments do not carry over.
pub fn merge_doc(doc: &Doc, records: &[Vec<(String, String)>]) -> Doc {
    use crate::doc::{SectionHeads, SectionProps};
    let n = doc.footnotes.len();
    let ne = doc.endnotes.len();
    let breaks = doc.paras.iter().filter(|p| p.section_break).count();
    let heads = [&doc.header, &doc.footer, &doc.first_header, &doc.first_footer, &doc.even_header, &doc.even_footer];
    let own = records.len() > 1 && (breaks > 0 || heads.iter().any(|h| !merge_fields_of(h).is_empty()) || doc.hf_bodies.iter().any(|b| !merge_fields_of(&b.text).is_empty()));
    let mut out = doc.clone();
    out.paras = Vec::new();
    out.comments = Vec::new();
    out.footnotes = Vec::new();
    out.endnotes = Vec::new();
    out.sections = Vec::new();
    out.hf_bodies = Vec::new();
    // A name can be there only one time: those of the first copy stay.
    out.bookmarks = doc.bookmarks.clone();
    for (i, rec) in records.iter().enumerate() {
        let (keys, values): (Vec<String>, Vec<String>) = rec.iter().cloned().unzip();
        let fill = |text: &str| merge_fill(text, &keys, &values);
        // Each copy's marks point at that copy's notes.
        let marks = |t: &str| -> String {
            let t = if n == 0 || i == 0 { t.to_string() } else { notes::split(t, n).into_iter().map(|(t, note)| if note == 0 { t } else { notes::sup(note + i * n) }).collect() };
            if ne > 0 && i > 0 { crate::doc::endnotes::shift_marks(&t, ne, i * ne) } else { t }
        };
        let first = out.paras.len();
        out.paras.extend(doc.paras.iter().map(|s| merge_para(s, rec, &marks)));
        // Also where a section ends before it: an app that shows no sections starts each letter on a new page by this mark.
        if i > 0 {
            if let Some(p) = out.paras.get_mut(first) {
                p.page_break = true;
            }
        }
        if own && i + 1 < records.len() {
            let page = Some(std::sync::Arc::new(doc.looks.page.clone()));
            match out.paras.last_mut().filter(|p| !p.is_block() && !p.section_break) {
                Some(p) => (p.section_break, p.section_page) = (true, page),
                None => out.paras.push(Para { section_break: true, section_page: page, ..Para::default() }),
            }
        }
        if i == 0 || own {
            let base = i * (breaks + 1);
            if i > 0 {
                let heads = SectionHeads { first_page: doc.first_page, first: [fill(&doc.first_header), fill(&doc.first_footer)], even: [fill(&doc.even_header), fill(&doc.even_footer)] };
                out.sections.push(SectionProps { header: fill(&doc.header), footer: fill(&doc.footer), heads: Some(std::sync::Arc::new(heads)) });
            }
            out.sections.extend(doc.sections.iter().take(if own { breaks } else { usize::MAX }).map(|s| SectionProps {
                header: fill(&s.header),
                footer: fill(&s.footer),
                heads: s.heads.as_ref().map(|h| std::sync::Arc::new(SectionHeads { first_page: h.first_page, first: h.first.clone().map(|t| fill(&t)), even: h.even.clone().map(|t| fill(&t)) })),
            }));
            if own {
                // A section without words of its own has those of the document.
                while out.sections.len() < base + breaks {
                    out.sections.push(SectionProps { header: fill(&doc.header), footer: fill(&doc.footer), heads: None });
                }
            }
            out.hf_bodies.extend(doc.hf_bodies.iter().map(|b| crate::doc::geo::HfBody {
                section: b.section + base,
                text: fill(&b.text),
                paras: b.paras.iter().map(|p| merge_para(p, rec, &|t| t.to_string())).collect(),
                ..b.clone()
            }));
        }
        if i == 0 {
            for t in [&mut out.header, &mut out.footer, &mut out.first_header, &mut out.first_footer, &mut out.even_header, &mut out.even_footer] {
                *t = fill(t);
            }
        }
        out.footnotes.extend(doc.footnotes.iter().map(|f| fill(f)));
        out.endnotes.extend(doc.endnotes.iter().map(|f| fill(f)));
    }
    if out.paras.is_empty() {
        out.paras.push(Para::default());
    }
    out
}

fn merge_fields_of(text: &str) -> Vec<String> {
    merge_field_names(std::slice::from_ref(&text.to_string()))
}

/// The names and records of a sheet for a mail merge: its first row names the fields.
pub fn merge_sheet(w: &crate::file::workbook::Workbook, sheet: usize) -> (Vec<String>, Vec<Vec<String>>) {
    let Some(s) = w.book.sheets.get(sheet) else { return Default::default() };
    let cells = s.used_cells();
    let rows = cells.keys().next_back().map_or(0, |r| r + 1).min(100_000);
    let cols = cells.values().flatten().max().map_or(0, |c| c + 1).min(1_000);
    let grid: Vec<Vec<String>> = (0..rows).map(|r| if cells.contains_key(&r) { (0..cols).map(|c| w.shown(sheet, r, c)).collect() } else { Vec::new() }).collect();
    // Some lists have an empty row or a title over the names.
    let head = grid.iter().position(|r| r.iter().filter(|c| !c.trim().is_empty()).count() > 1).unwrap_or(0);
    crate::office_logic::merge_records(&grid[head.min(grid.len())..])
}

/// File names for one file per record: the name of the letter and what the field says, each name only one time.
pub fn merge_file_names(base: &str, names: &[String], records: &[Vec<String>], field: Option<&str>) -> Vec<String> {
    let at = field.and_then(|f| names.iter().position(|n| n == f));
    let mut seen = std::collections::HashSet::new();
    let width = records.len().to_string().len();
    records
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let own: String = at.and_then(|a| r.get(a)).map_or("", String::as_str).chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).take(60).collect();
            let own = own.split_whitespace().collect::<Vec<_>>().join(" ");
            let own = own.trim_matches('.').trim();
            let number = format!("{:0width$}", i + 1);
            let mut name = if own.is_empty() { format!("{base} {number}") } else { format!("{base} {own}") };
            if !seen.insert(name.to_lowercase()) {
                name = format!("{name} {number}");
                seen.insert(name.to_lowercase());
            }
            name
        })
        .collect()
}

// ------------------------------------------------------------------ PlainText (PlainText.kt)

/// Everything a person could search for in a document, as plain text (one line per paragraph or table row).
pub fn plain_text_doc(doc: &Doc) -> String {
    let mut out = String::new();
    if !kt_is_blank(&doc.header) {
        out.push_str(&doc.header);
        out.push('\n');
    }
    for para in &doc.paras {
        match &para.table {
            Some(t) => {
                for row in &t.rows {
                    out.push_str(&row.join("\t"));
                    out.push('\n');
                }
            }
            None => {
                out.push_str(&para.text());
                out.push('\n');
            }
        }
    }
    for f in doc.footnotes.iter().chain(&doc.endnotes) {
        out.push_str(f);
        out.push('\n');
    }
    for c in &doc.comments {
        out.push_str(&c.text);
        out.push('\n');
    }
    if !kt_is_blank(&doc.footer) {
        out.push_str(&doc.footer);
        out.push('\n');
    }
    out
}

/// A workbook as plain text: each sheet's name, then its shown rows (empty cells dropped, tabs between).
/// [grids] holds the shown value of every cell of each sheet, gathered by the caller (it may calculate).
pub fn plain_text_sheets(names: &[String], grids: &[Vec<Vec<String>>]) -> String {
    let mut out = String::new();
    for (name, grid) in names.iter().zip(grids) {
        out.push_str(name);
        out.push('\n');
        for row in grid {
            let line: Vec<&str> = row.iter().map(|s| s.as_str()).filter(|s| !s.is_empty()).collect();
            if !line.is_empty() {
                out.push_str(&line.join("\t"));
                out.push('\n');
            }
        }
    }
    out
}

/// One shape's text for [`plain_text_deck`]: its line texts and, for a table shape, its rows.
#[derive(Clone, Debug, PartialEq)]
pub struct PlainShape {
    pub lines: Vec<String>,
    pub table: Option<Vec<Vec<String>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlainSlide {
    pub shapes: Vec<PlainShape>,
    pub notes: String,
}

/// A deck as plain text (one line per slide line or table row, notes included).
pub fn plain_text_deck(slides: &[PlainSlide]) -> String {
    let mut out = String::new();
    for s in slides {
        for sh in &s.shapes {
            for line in &sh.lines {
                out.push_str(line);
                out.push('\n');
            }
            if let Some(table) = &sh.table {
                for row in table {
                    out.push_str(&row.join("\t"));
                    out.push('\n');
                }
            }
        }
        if !kt_is_blank(&s.notes) {
            out.push_str(&s.notes);
            out.push('\n');
        }
    }
    out
}

/// An outline as plain text.
pub fn plain_text_outline(slides: &[OutlineSlide]) -> String {
    slides.iter()
        .map(|s| [&s.title, &s.body, &s.notes].into_iter().filter(|t| !kt_is_blank(t)).map(|t| t.as_str()).collect::<Vec<_>>().join("\n"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Which reader gives the plain text of a file of this format: 0 document, 1 sheet, 2 pptx, 3 odp, 4 ppt,
/// -1 no text here (PDF, pictures).
pub fn plain_text_kind(format: &str) -> i32 {
    match format {
        "docx" | "odt" | "rtf" | "doc" | "md" | "txt" => 0,
        "xlsx" | "ods" | "csv" | "xls" => 1,
        "pptx" => 2,
        "odp" => 3,
        "ppt" => 4,
        _ => -1,
    }
}

// ------------------------------------------------------------------ Formats (Formats.kt decisions)

/// Which content probes a file head needs, as bits: 1 zip, 2 OLE2, 4 a known binary format (zip/OLE/PDF/RTF),
/// so the text probes (HTML, flat ODF, binary) are skipped.
pub fn format_probes(head: &[u8]) -> i32 {
    let starts = |b: &[u8]| head.len() >= b.len() && head[..b.len()] == *b;
    let zip = starts(&[0x50, 0x4B, 0x03, 0x04]);
    let ole = starts(&[0xD0, 0xCF, 0x11, 0xE0]);
    let known = zip || ole || starts(&[0x25, 0x50, 0x44, 0x46]) || starts(&[0x7B, 0x5C, 0x72, 0x74, 0x66]);
    (zip as i32) | ((ole as i32) << 1) | ((known as i32) << 2)
}

/// The format a zip package names itself as, from its first entries in order: [names] with the text of the
/// `mimetype` / `[Content_Types].xml` entries in [contents] ("" for the rest). Only the first 40 entries are
/// looked at, and a naming entry that names nothing known ends the search, as the Kotlin scan did.
pub fn zip_package_kind(names: &[String], contents: &[String]) -> Option<&'static str> {
    for (name, content) in names.iter().zip(contents).take(40) {
        match name.as_str() {
            "mimetype" => {
                return if content.contains("application/epub+zip") {
                    Some("epub")
                } else if content.contains("opendocument.text") {
                    Some("odt")
                } else if content.contains("opendocument.presentation") {
                    Some("odp")
                } else if content.contains("opendocument.spreadsheet") {
                    Some("ods")
                } else {
                    None
                };
            }
            "[Content_Types].xml" => {
                // The main part says what the file is. Other parts can be of another program: a deck with sheets and documents
                // in it names all three, also as the type of a file name ending.
                let main = content.split("<Override").skip(1).map(|o| o.split('>').next().unwrap_or(o)).find(|o| {
                    o.contains(".main+xml") || o.contains("macroEnabled.main") || o.contains("template.main")
                });
                let kind = |t: &str| {
                    if t.contains("wordprocessingml") || t.contains("ms-word.") {
                        Some("docx")
                    } else if t.contains("presentationml") || t.contains("ms-powerpoint.") {
                        Some("pptx")
                    } else if t.contains("spreadsheetml") || t.contains("ms-excel.") {
                        Some("xlsx")
                    } else {
                        None
                    }
                };
                return main.and_then(kind).or_else(|| kind(content));
            }
            _ if name.starts_with("word/") => return Some("docx"),
            _ if name.starts_with("ppt/") => return Some("pptx"),
            _ if name.starts_with("xl/") => return Some("xlsx"),
            _ => {}
        }
    }
    None
}

/// The legacy format an OLE2 file is, from the stream names it holds.
pub fn ole_package_kind(names: &[String]) -> Option<&'static str> {
    let has = |n: &str| names.iter().any(|x| x == n);
    if has("WordDocument") {
        Some("doc")
    } else if has("PowerPoint Document") {
        Some("ppt")
    } else if has("Workbook") || has("Book") {
        Some("xls")
    } else {
        None
    }
}

/// Which document reader a detected format takes: 0 docx, 1 odt, 2 rtf, 3 doc, 4 html, 5 markdown, 6 text, 7 epub.
pub fn read_doc_kind(format: &str) -> i32 {
    match format {
        "docx" => 0,
        "odt" => 1,
        "rtf" => 2,
        "doc" => 3,
        "html" => 4,
        "md" => 5,
        "epub" => 7,
        _ => 6,
    }
}

/// How a document is written to a file of this name.
#[derive(Clone, Debug, PartialEq)]
pub struct WriteDocPlan {
    /// 0 markdown, 1 text, 2 odt, 3 rtf, 4 html, 5 epub, 6 docx.
    pub action: i32,
    /// True when tracked changes are accepted first (only .docx, .odt and .rtf keep them).
    pub accept: bool,
    /// The file name without its last extension (the HTML page title).
    pub title: String,
    /// The EPUB title: [title], or "Document" when that is blank.
    pub epub_title: String,
}

pub fn write_doc_plan(name: &str) -> WriteDocPlan {
    let ext = format_ext(name);
    let action = match ext.as_str() {
        "md" => 0,
        "txt" => 1,
        "odt" => 2,
        "rtf" => 3,
        "html" | "htm" | "xhtml" => 4,
        "epub" => 5,
        _ => 6,
    };
    let title = match name.rfind('.') {
        Some(i) => name[..i].to_string(),
        None => name.to_string(),
    };
    let epub_title = if kt_is_blank(&title) { "Document".to_string() } else { title.clone() };
    WriteDocPlan { action, accept: !matches!(ext.as_str(), "docx" | "docm" | "odt" | "rtf" | ""), title, epub_title }
}

/// Which sheet reader a detected format takes: 0 csv, 1 ods, 2 xls, 3 xlsx.
pub fn read_sheet_kind(format: &str) -> i32 {
    match format {
        "csv" => 0,
        "ods" => 1,
        "xls" => 2,
        _ => 3,
    }
}

/// Which sheet writer a file name takes: 0 csv, 1 ods, 2 xlsx.
pub fn write_sheet_kind(name: &str) -> i32 {
    match format_ext(name).as_str() {
        "csv" | "tsv" => 0,
        "ods" => 1,
        _ => 2,
    }
}

// ------------------------------------------------------------------ Xml: flat OpenDocument (Xml.kt)

/// True when a package head is a flat OpenDocument XML file rather than a zip (`readZip`'s first look).
pub fn package_head_is_flat(head: &[u8]) -> bool {
    (head.len() >= 2 && head[0] == b'<') || (head.len() >= 4 && head[0] == 0xEF && head[3] == b'<')
}

/// The mimetype entry of a flat OpenDocument kind.
pub fn flat_odf_mime(kind: &str) -> String {
    format!("application/vnd.oasis.opendocument.{}", match kind { "odt" => "text", "odp" => "presentation", _ => "spreadsheet" })
}

/// Java's MIME base64 decoder: non-alphabet characters are ignored; malformed padding fails.
fn base64_mime_decode(s: &str) -> Option<Vec<u8>> {
    let mut vals: Vec<u8> = Vec::new();
    let mut padding = 0usize;
    let mut need = 0usize; // padding chars required to finish the last unit, once padding starts
    for c in s.chars() {
        if padding > 0 && padding < need && c != '=' {
            return None; // the ending unit is not interrupted, even by ignored characters
        }
        let v = match c {
            'A'..='Z' => c as u8 - b'A',
            'a'..='z' => c as u8 - b'a' + 26,
            '0'..='9' => c as u8 - b'0' + 52,
            '+' => 62,
            '/' => 63,
            '=' => {
                if padding == 0 {
                    need = (4 - vals.len() % 4) % 4;
                    if need == 0 {
                        return None;
                    }
                }
                padding += 1;
                continue;
            }
            _ => continue,
        };
        if padding > 0 {
            return None; // data after padding
        }
        vals.push(v);
    }
    if vals.len() % 4 == 1 || (padding > 0 && padding < need) {
        return None;
    }
    let mut out = Vec::with_capacity(vals.len() / 4 * 3 + 3);
    for chunk in vals.chunks(4) {
        let mut buf = 0u32;
        for &v in chunk {
            buf = (buf << 6) | v as u32;
        }
        buf <<= 6 * (4 - chunk.len());
        out.push((buf >> 16) as u8);
        if chunk.len() > 2 {
            out.push((buf >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(buf as u8);
        }
    }
    Some(out)
}

/// Removes every ` xlink:href="..."` / ` office:mimetype='...'` style attribute (the Kotlin regex
/// `\s<name>\s*=\s*("[^"]*"|'[^']*')`, replaced with nothing).
fn strip_attr(attrs: &str, name: &str) -> String {
    let mut out = String::with_capacity(attrs.len());
    let chars: Vec<(usize, char)> = attrs.char_indices().collect();
    let mut i = 0;
    let mut copied = 0; // byte index copied up to
    while i < chars.len() {
        let matched = (|| -> Option<usize> {
            // Returns the char index just past the attribute value.
            if !regex_space(chars[i].1) {
                return None;
            }
            let rest = &attrs[chars[i].0 + chars[i].1.len_utf8()..];
            let rest = rest.strip_prefix(name)?;
            let mut j = i + 1 + name.chars().count();
            let mut k = 0;
            let rc: Vec<char> = rest.chars().collect();
            while k < rc.len() && regex_space(rc[k]) {
                k += 1;
                j += 1;
            }
            if rc.get(k) != Some(&'=') {
                return None;
            }
            k += 1;
            j += 1;
            while k < rc.len() && regex_space(rc[k]) {
                k += 1;
                j += 1;
            }
            let quote = *rc.get(k)?;
            if quote != '"' && quote != '\'' {
                return None;
            }
            k += 1;
            j += 1;
            while k < rc.len() && rc[k] != quote {
                k += 1;
                j += 1;
            }
            if k >= rc.len() {
                return None;
            }
            Some(j + 1)
        })();
        match matched {
            Some(end) => {
                out.push_str(&attrs[copied..chars[i].0]);
                copied = if end < chars.len() { chars[end].0 } else { attrs.len() };
                i = end;
            }
            None => i += 1,
        }
    }
    out.push_str(&attrs[copied..]);
    out
}

/// Package entries in insertion order; re-putting a name keeps its first position (a LinkedHashMap).
struct Package {
    entries: Vec<(String, Vec<u8>)>,
}

impl Package {
    fn put(&mut self, name: String, data: Vec<u8>) {
        if let Some(e) = self.entries.iter_mut().find(|(n, _)| *n == name) {
            e.1 = data;
        } else {
            self.entries.push((name, data));
        }
    }
}

/// Index just past the `</office:document>` that closes the one opening at [start], counting nested documents.
fn flat_matching_end(xml: &str, start: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = start;
    while i < xml.len() {
        let open = xml[i..].find("<office:document").map(|p| i + p).unwrap_or(usize::MAX);
        let shut = i + xml[i..].find("</office:document>")?;
        if open < shut {
            let c = xml[open + "<office:document".len()..].chars().next();
            if matches!(c, Some(' ' | '>' | '\n' | '\t' | '\r')) {
                depth += 1;
            }
            i = open + 1;
        } else {
            depth -= 1;
            i = shut + "</office:document>".len();
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Writes [xml] (one office:document) as content.xml, styles.xml, meta.xml and settings.xml under [prefix].
fn flat_split(xml: &str, prefix: &str, out: &mut Package) -> Result<(), String> {
    // <office:document\b([^>]*)>
    let mut search = 0usize;
    let attrs_raw = loop {
        let Some(start) = xml[search..].find("<office:document").map(|p| search + p) else {
            return Err("Not an OpenDocument file".into());
        };
        let after = start + "<office:document".len();
        let boundary = xml[after..].chars().next().is_some_and(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        match (boundary, xml[after..].find('>').map(|p| after + p)) {
            (true, Some(gt)) => break &xml[after..gt],
            _ => search = start + 1,
        }
    };
    let attrs = strip_attr(attrs_raw, "office:mimetype");
    let part = |tag: &str| -> String {
        let open = format!("<office:{tag}");
        let Some(a) = xml.find(&open) else { return String::new() };
        let Some(gt) = xml[a..].find('>').map(|p| a + p) else { return String::new() };
        if gt > a && xml.as_bytes()[gt - 1] == b'/' {
            return xml[a..=gt].to_string();
        }
        let close = format!("</office:{tag}>");
        match xml[a..].find(&close) {
            Some(end) => xml[a..a + end + close.len()].to_string(),
            None => String::new(),
        }
    };
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    let fonts = part("font-face-decls");
    let auto = part("automatic-styles");
    out.put(format!("{prefix}content.xml"),
        format!("{head}<office:document-content{attrs}>{}{fonts}{auto}{}</office:document-content>", part("scripts"), part("body")).into_bytes());
    out.put(format!("{prefix}styles.xml"),
        format!("{head}<office:document-styles{attrs}>{fonts}{}{auto}{}</office:document-styles>", part("styles"), part("master-styles")).into_bytes());
    let meta = part("meta");
    if !meta.is_empty() {
        out.put(format!("{prefix}meta.xml"), format!("{head}<office:document-meta{attrs}>{meta}</office:document-meta>").into_bytes());
    }
    let settings = part("settings");
    if !settings.is_empty() {
        out.put(format!("{prefix}settings.xml"), format!("{head}<office:document-settings{attrs}>{settings}</office:document-settings>").into_bytes());
    }
    Ok(())
}

/// A flat OpenDocument file as the entries a zipped package would have (`FlatOdf.toPackage`), so every ODF
/// reader takes it unchanged. Embedded pictures become package files; embedded objects (charts) become
/// "Object N/" folders.
pub fn flat_odf_package(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let kind = flat_odf_kind(bytes).ok_or("Not an OpenDocument file")?;
    let mut out = Package { entries: Vec::new() };
    out.put("mimetype".into(), flat_odf_mime(kind).into_bytes());
    let xml = String::from_utf8_lossy(bytes).into_owned();
    // Embedded pictures: <draw:image ...><office:binary-data>base64</office:binary-data>
    let mut replaced = String::with_capacity(xml.len());
    let mut pos = 0usize;
    let mut n = 0usize;
    while let Some(rel) = xml[pos..].find("<draw:image") {
        let at = pos + rel;
        let after = at + "<draw:image".len();
        let boundary = xml[after..].chars().next().is_some_and(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        let matched = (|| -> Option<(usize, &str, &str)> {
            // (end of whole match, attrs, base64 data)
            if !boundary {
                return None;
            }
            let gt = after + xml[after..].find('>')?;
            let attrs = xml[after..gt].strip_suffix('/').unwrap_or(&xml[after..gt]);
            let mut j = gt + 1;
            while let Some(ch) = xml[j..].chars().next().filter(|&c| regex_space(c)) {
                j += ch.len_utf8();
            }
            let data_start = j + "<office:binary-data>".len();
            if !xml[j..].starts_with("<office:binary-data>") {
                return None;
            }
            let data_end = data_start + xml[data_start..].find('<')?;
            if !xml[data_end..].starts_with("</office:binary-data>") {
                return None;
            }
            Some((data_end + "</office:binary-data>".len(), attrs, &xml[data_start..data_end]))
        })();
        match matched {
            Some((end, attrs, data)) => {
                replaced.push_str(&xml[pos..at]);
                match base64_mime_decode(data) {
                    None => replaced.push_str(&format!("<draw:image{attrs}>")),
                    Some(decoded) => {
                        let ext = if decoded.len() > 3 && decoded[0] == 0x89 && decoded[1] == b'P' {
                            "png"
                        } else if decoded.len() > 2 && decoded[0] == 0xFF && decoded[1] == 0xD8 {
                            "jpg"
                        } else if decoded.len() > 3 && decoded[0] == b'G' && decoded[1] == b'I' {
                            "gif"
                        } else {
                            "bin"
                        };
                        n += 1;
                        let path = format!("Pictures/flat{n}.{ext}");
                        out.put(path.clone(), decoded);
                        replaced.push_str(&format!("<draw:image{} xlink:href=\"{path}\">", strip_attr(attrs, "xlink:href")));
                    }
                }
                pos = end;
            }
            None => {
                replaced.push_str(&xml[pos..after]);
                pos = after;
            }
        }
    }
    replaced.push_str(&xml[pos..]);
    let xml = replaced;
    // Embedded objects (charts) are whole documents inside a draw:object; in a package each is its own folder.
    let mut body = String::new();
    let mut pos = 0usize;
    let mut objects = 0usize;
    loop {
        let Some(o) = xml[pos..].find("<draw:object").map(|p| pos + p).filter(|&o| !xml[o..].starts_with("<draw:object-ole")) else { break };
        let Some(tag_end) = xml[o..].find('>').map(|p| o + p) else { break };
        let close = xml[tag_end..].find("</draw:object>").map(|p| tag_end + p);
        let inner = xml[tag_end..].find("<office:document").map(|p| tag_end + p);
        let inner = match inner {
            Some(inner) if xml.as_bytes()[tag_end - 1] != b'/' && close.is_some() && Some(inner) <= close => inner,
            _ => {
                body.push_str(&xml[pos..=tag_end]);
                pos = tag_end + 1;
                continue;
            }
        };
        let Some(doc_end) = flat_matching_end(&xml, inner) else { break };
        objects += 1;
        let name = format!("Object {objects}");
        flat_split(&xml[inner..doc_end], &format!("{name}/"), &mut out)?;
        let attrs = strip_attr(&xml[o + "<draw:object".len()..tag_end], "xlink:href");
        body.push_str(&xml[pos..o]);
        body.push_str(&format!("<draw:object{attrs} xlink:href=\"./{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\">"));
        pos = xml[doc_end..].find("</draw:object>").map(|p| doc_end + p).unwrap_or(doc_end);
    }
    body.push_str(&xml[pos..]);
    flat_split(&body, "", &mut out)?;
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    let mut manifest = format!("{head}<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">\
        <manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{}\"/>", flat_odf_mime(kind));
    for (name, _) in &out.entries {
        if name.starts_with("Object ") && name.ends_with("/content.xml") {
            manifest.push_str(&format!("<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"application/vnd.oasis.opendocument.chart\"/>",
                name.strip_suffix("content.xml").unwrap_or(name)));
        }
    }
    for (name, _) in &out.entries {
        if name != "mimetype" {
            let media = if name.ends_with(".xml") {
                "text/xml".to_string()
            } else {
                format!("image/{}", name.rsplit('.').next().unwrap_or(name).replace("jpg", "jpeg"))
            };
            manifest.push_str(&format!("<manifest:file-entry manifest:full-path=\"{name}\" manifest:media-type=\"{media}\"/>"));
        }
    }
    manifest.push_str("</manifest:manifest>");
    out.put("META-INF/manifest.xml".into(), manifest.into_bytes());
    Ok(out.entries)
}

// ------------------------------------------------------------------ SheetCalc value decoder (SheetCalc.kt)

/// One formula value from the engine's packed buffer: kind 0 number, 1 text, 2 boolean, 3 error code.
#[derive(Clone, Debug, PartialEq)]
pub struct FormulaValue {
    pub row: i32,
    pub col: i32,
    pub kind: i32,
    pub num: f64,
    pub text: String,
    pub flag: bool,
}

/// Reads the `BookEngine.formula_values` buffer: per cell its row and column (i32) and a tagged value,
/// little-endian. A truncated buffer or a bad tag is an error, as the Kotlin decoder threw.
pub fn decode_formula_values(buf: &[u8]) -> Result<Vec<FormulaValue>, String> {
    fn take<'a>(buf: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], String> {
        if *pos + n > buf.len() {
            return Err("Truncated formula values".into());
        }
        let s = &buf[*pos..*pos + n];
        *pos += n;
        Ok(s)
    }
    fn take_n<const N: usize>(buf: &[u8], pos: &mut usize) -> Result<[u8; N], String> {
        take(buf, pos, N)?.try_into().map_err(|_| "Truncated formula values".to_string())
    }
    let mut pos = 0usize;
    let mut out = Vec::new();
    while pos < buf.len() {
        let row = i32::from_le_bytes(take_n(buf, &mut pos)?);
        let col = i32::from_le_bytes(take_n(buf, &mut pos)?);
        let tag = take(buf, &mut pos, 1)?[0] as i8;
        let mut value = FormulaValue { row, col, kind: tag as i32, num: 0.0, text: String::new(), flag: false };
        match tag {
            0 => value.num = f64::from_le_bytes(take_n(buf, &mut pos)?),
            1 | 3 => {
                let len = i32::from_le_bytes(take_n(buf, &mut pos)?);
                if len < 0 {
                    return Err("Truncated formula values".into());
                }
                value.text = String::from_utf8_lossy(take(buf, &mut pos, len as usize)?).into_owned();
            }
            2 => value.flag = take(buf, &mut pos, 1)?[0] != 0,
            _ => return Err(format!("bad value tag {tag}")),
        }
        out.push(value);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_ids_and_docs() {
        assert_eq!(template_doc_ids(), ["blank", "letter", "resume", "meeting", "report", "proposal"]);
        assert_eq!(template_sheet_ids(), ["blank", "budget", "invoice", "tasks", "grades", "expenses"]);
        assert_eq!(template_deck_ids(), ["blank", "pitch", "update", "lesson", "event"]);
        for id in template_doc_ids() {
            assert!(!template_doc(&id).paras.is_empty(), "{id}");
        }
        assert_eq!(template_doc("meeting").paras.iter().filter(|p| p.table.is_some()).count(), 2);
        let letter = template_doc("letter");
        assert_eq!(letter.paras[4].runs[0].text, "2 December 2026");
        assert_eq!(letter.paras[0].align, 2);
        assert_eq!(letter.paras[10].runs[0].text, "Subject: ");
        assert!(letter.paras[10].runs[0].b);
        let blank = template_doc("nope");
        assert_eq!(blank.paras.len(), 2);
        assert_eq!(blank.paras[0].style, PStyle::Title);
        assert_eq!(blank.looks, Looks::default_looks());
    }

    /// Every letter said 2 December 2026, whatever the day.
    #[test]
    fn templates_have_the_date_of_today() {
        let today = Day { year: 2027, month: 12, day: 28 };
        let all = |id: &str| format!("{:?}", template_doc_on(id, today).paras);
        for (id, says) in [("letter", "28 December 2027"), ("meeting", "28 December 2027"), ("meeting", "4 Jan"), ("report", "December 2027"), ("proposal", "Date: December 2027")] {
            assert!(all(id).contains(says), "{id}: {says}");
        }
        for id in template_doc_ids() {
            assert!(!all(&id).contains("2026"), "{id}");
        }
        let cells = |id: &str| template_sheet_on(id, today).cells.iter().map(|c| c.value.clone()).collect::<Vec<_>>().join("|");
        assert!(cells("tasks").contains("=DATE(2027,12,31)") && cells("tasks").contains("=DATE(2028,1,17)"), "{}", cells("tasks"));
        assert!(cells("expenses").contains("=DATE(2027,12,26)") && cells("expenses").contains("=DATE(2027,12,28)"));
        for id in template_sheet_ids() {
            assert!(!cells(&id).contains("2026"), "{id}");
        }
    }

    #[test]
    fn templates_sheets_and_decks() {
        let budget = template_sheet("budget");
        assert_eq!(budget.name, "Budget");
        fn cell<'a>(s: &'a SheetTemplate, r: i32, c: i32) -> Option<&'a str> { s.cells.iter().find(|x| x.row == r && x.col == c).map(|x| x.value.as_str()) }
        assert_eq!(cell(&budget, 5, 1), Some("=SUM(B4:B5)"));
        assert_eq!(cell(&budget, 15, 1), Some("=SUM(B9:B15)"));
        assert_eq!(cell(&budget, 17, 1), Some("=B6-C16"));
        assert!(budget.fmts.iter().any(|f| f.row == 2 && f.col == 0 && f.bold && f.fill == 0xFFFDE99Bu32 as i32));
        let invoice = template_sheet("invoice");
        assert_eq!(cell(&invoice, 12, 3), Some("=IF(B13=\"\",\"\",B13*C13)"));
        assert_eq!(cell(&invoice, 19, 3), Some("=D17+D19"));
        let expenses = template_sheet("expenses");
        assert_eq!(expenses.charts.len(), 1);
        assert_eq!(expenses.charts[0].title, "By category");
        // Formats on otherwise empty rows are kept (the Kotlin setFmt calls).
        assert!(expenses.fmts.iter().any(|f| f.row == 14 && f.col == 3 && f.num == 4));
        assert_eq!(template_sheet("nope").name, "Sheet1");
        assert!(template_sheet("blank").cells.is_empty());
        for id in template_deck_ids() {
            let (outline, theme) = template_deck(&id);
            assert!(!outline.is_empty(), "{id}");
            assert!((0..4).contains(&theme), "{id}");
        }
        assert_eq!(template_deck("pitch").0.len(), 8);
        assert_eq!(template_deck("pitch").1, 1);
        assert_eq!(template_deck("event").1, 3);
    }

    #[test]
    fn html_structure_and_formatting() {
        // Mirrors HtmlExportTest.
        let mut table = Para::default();
        table.table = Some(Table::new(vec![vec!["a".into(), "b".into()]], true, None));
        let mut sub = p(PStyle::Number, "sub");
        sub.level = 1;
        let doc = Doc::new(vec![
            p(PStyle::Title, "A <b> & c"),
            p(PStyle::H2, "Part"),
            rich(vec![bold_run("bold"), Run { link: Some("https://example.org".into()), ..Run::plain(" link") },
                Run { color: 0xFFFF0000u32 as i32, ..Run::plain(" red") }]),
            p(PStyle::Number, "one"), sub, p(PStyle::Number, "two"),
            p(PStyle::Code, "x < 1"), p(PStyle::Code, "y"),
            table,
        ], Looks::default_looks());
        let h = html_write(&doc, "T");
        for want in ["<title>T</title>", "<p class=\"title\">A &lt;b&gt; &amp; c</p>", "<h2>Part</h2>", "<b>bold</b>",
            "<a href=\"https://example.org\"> link</a>", "color:#ff0000",
            "<ol type=\"1\"><li>one<ol type=\"a\"><li>sub</li></ol></li><li>two</li></ol>", "<pre>x &lt; 1\ny", "<td>a</td><td>b</td>",
            "font-family:'Calibri',sans-serif;", "font-size:11.0pt;", "max-width:451.3pt"] {
            assert!(h.contains(want), "missing {want} in\n{h}");
        }
    }

    #[test]
    fn html_looks_notes_and_runs() {
        let mut doc = Doc::new(vec![
            rich(vec![Run { u: true, u_style: 3, small_caps: true, spacing: 1.5, size: 9.5, ..Run::plain("wavy¹") }]),
            p(PStyle::Body, "plain"),
        ], Looks::default_looks());
        doc.header = "Head".into();
        doc.footer = "Foot".into();
        doc.footnotes = vec!["the note".into()];
        let h = html_write(&doc, "Doc");
        for want in ["text-decoration-style:wavy", "font-variant:small-caps", "letter-spacing:1.5pt", "font-size:9.5pt",
            "<sup><a href=\"#fn1\" id=\"ref1\">1</a></sup>", "<li id=\"fn1\">the note <a href=\"#ref1\">↩</a></li>",
            "<header>Head</header>", "<footer>Foot</footer>", "h1{font-family:'Calibri Light',sans-serif;font-size:16.0pt;"] {
            assert!(h.contains(want), "missing {want} in\n{h}");
        }
        // Tracked deletions are accepted away.
        let doc = Doc::new(vec![rich(vec![Run { rev: 2, ..Run::plain("gone") }, Run::plain("kept")])], Looks::default_looks());
        let h = html_write(&doc, "T");
        assert!(h.contains("kept") && !h.contains("gone"), "{h}");
    }

    #[test]
    fn doc_look_family_light_and_sane() {
        assert_eq!(font_family(None), 0);
        assert_eq!(font_family(Some("Calibri")), 0);
        assert_eq!(font_family(Some("Times New Roman")), 1);
        assert_eq!(font_family(Some("Consolas")), 2);
        assert_eq!(font_family(Some("Courier New")), 2); // mono wins over the serif list's "new"? no: courier is mono
        assert!(font_is_light(Some("Calibri Light")));
        assert!(font_is_light(Some("Segoe UI Thin")));
        assert!(!font_is_light(Some("Calibri")));
        assert!(!font_is_light(None));
        let sane = page_sane(&PageSetup::default());
        assert_eq!(sane, PageSetup::default());
        let wild = page_sane(&PageSetup { w: 0.0, h: f32::NAN, left: 500.0, right: 500.0, top: -5.0, bottom: 99999.0, cols: 9, col_gap: 9999.0, line_numbers: true, color: 0, ..Default::default() });
        assert_eq!(wild.w, 72.0);
        assert_eq!(wild.h, 841.9);
        assert!(wild.w - wild.left - wild.right >= 71.9);
        assert_eq!(wild.cols, 4);
        assert!(wild.col_gap <= (wild.w - wild.left - wild.right) / 3.0 + 0.01);
        assert!(wild.line_numbers);
    }

    #[test]
    fn pdf_wrapped_lines_join() {
        let page = "Annual report for the year ending in March, prepared by the\nfinance team with help from every regional office we have.\nShort line.\n\n• first item\n• second item\nThe total came to an exceptionally large amount this year, beat-\ning every forecast.";
        let d = pdf_to_doc(&[page.into(), "Page two".into()]);
        let texts: Vec<String> = d.paras.iter().map(|p| p.text()).collect();
        assert!(texts[0].starts_with("Annual report") && texts[0].contains("the finance team"), "{texts:?}");
        assert!(texts[0].ends_with("we have. Short line."), "{texts:?}");
        let bullets: Vec<String> = d.paras.iter().filter(|p| p.style == PStyle::Bullet).map(|p| p.text()).collect();
        assert_eq!(bullets, ["first item", "second item"]);
        assert!(texts.iter().any(|t| t.contains("beating every forecast.")), "{texts:?}");
        let two = d.paras.iter().find(|p| p.text() == "Page two").unwrap();
        assert!(two.page_break && !d.paras[0].page_break);
        assert_eq!(pdf_to_doc(&[]).paras.len(), 1);
        assert_eq!(pdf_to_doc(&["".into(), "".into()]).paras.len(), 2);
    }

    #[test]
    fn pdf_headings_cells_and_deck() {
        let page = "1 Introduction\n\nSome body text that goes on for a while and ends with a full stop.\n\nRESULTS AND DISCUSSION\n\nMore body text here, also ending properly.\n\n2.1 Methods used\n\nEven more body text follows this heading here.";
        let d = pdf_to_doc(&[page.into()]);
        let style_of = |t: &str| d.paras.iter().find(|p| p.text() == t).map(|p| p.style);
        assert_eq!(style_of("1 Introduction"), Some(PStyle::H1));
        assert_eq!(style_of("RESULTS AND DISCUSSION"), Some(PStyle::H1));
        assert_eq!(style_of("2.1 Methods used"), Some(PStyle::H2));
        assert_eq!(pdf_heading_level("A normal sentence.", true, true), 0);
        assert_eq!(pdf_heading_level("2. Methods", false, false), 1);
        assert_eq!(pdf_clean_cell("1,250.50"), "1250.50");
        assert_eq!(pdf_clean_cell("1,2"), "1,2");
        assert_eq!(pdf_clean_cell("=cmd"), "'=cmd");
        assert_eq!(pdf_clean_cell("+x"), "'+x");
        assert_eq!(pdf_clean_cell("+5"), "+5");
        assert_eq!(pdf_clean_cell(" -42 "), "-42");
        let wb = pdf_to_workbook(&[]);
        assert_eq!(wb.len(), 1);
        assert_eq!(wb[0].name, "Sheet1");
        let w = pdf_to_workbook(&[vec![vec!["Item".into(), "Price".into()], vec!["Tea".into(), "1,250.50".into()]], vec![], vec![vec!["x".into()]]]);
        assert_eq!(w.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Page 1", "Page 3"]);
        assert_eq!(w[0].cells.iter().find(|c| c.row == 1 && c.col == 1).unwrap().value, "1250.50");
        let long_body = (1..=30).map(|i| format!("• point {i}")).collect::<Vec<_>>().join("\n");
        let deck = pdf_to_deck_outline(&["Quarterly review\nRevenue grew\nCosts fell".into(), "".into(), format!("Roadmap\n{long_body}")]);
        assert_eq!(deck.len(), 5);
        assert_eq!(deck[0].title, "Quarterly review");
        assert!(deck[0].body.contains("Revenue grew"));
        assert_eq!(deck[1].title, "Page 2");
        assert!(deck[4].title.contains("continued") && deck[4].body.contains("point 30"));
        assert_eq!(pdf_to_deck_outline(&[]).len(), 1);
    }

    #[test]
    fn pdf_compare_and_myers() {
        let a = vec!["one\ntwo\nthree".to_string(), "four\nfive".to_string()];
        let b = vec!["one\ntwo  changed\nthree".to_string(), "four\nfive\nsix".to_string()];
        let d = pdf_compare(&a, &b);
        assert_eq!(d.iter().filter(|x| x.change == 2).map(|x| x.text.as_str()).collect::<Vec<_>>(), ["two"]);
        assert_eq!(d.iter().filter(|x| x.change == 1).map(|x| x.text.as_str()).collect::<Vec<_>>(), ["two changed", "six"]);
        assert_eq!(d.iter().find(|x| x.text == "six").unwrap().page_b, 2);
        assert!(pdf_report(&pdf_compare(&a, &a), "a", "a").contains("same"));
        assert!(pdf_report(&d, "a", "b").contains("+ [p2] six"));
        // A valid, optimal edit script on small cases (the Kotlin property test, seeded the same way).
        let mut seed = 7u64;
        let mut rnd = move |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) % n) as usize
        };
        for _ in 0..200 {
            let a: Vec<String> = (0..rnd(30)).map(|_| format!("l{}", rnd(6))).collect();
            let b: Vec<String> = (0..rnd(30)).map(|_| format!("l{}", rnd(6))).collect();
            for max in [4000, 3] {
                let ops = pdf_myers(&a, &b, max);
                let (mut i, mut j) = (0usize, 0usize);
                let mut built = Vec::new();
                for op in ops {
                    match op {
                        0 => { assert_eq!(a[i], b[j]); built.push(b[j].clone()); i += 1; j += 1; }
                        2 => i += 1,
                        _ => { built.push(b[j].clone()); j += 1; }
                    }
                }
                assert_eq!(i, a.len());
                assert_eq!(built, b);
            }
        }
        assert_eq!(pdf_myers(&["a", "b", "c"], &["a", "c"], 4000).iter().filter(|&&o| o != 0).count(), 1);
    }

    #[test]
    fn mail_merge_doc() {
        let mut table = Para::default();
        table.table = Some(Table::new(vec![vec!["Item".into(), "«Order»".into()]], true, None));
        let mut m = Doc::new(vec![
            Para::new(PStyle::H1, vec![Run::plain("Dear "), bold_run("«First Name»"), Run::plain(",")]),
            p(PStyle::Body, "Your order «Order» ships to «City». «Unknown» stays."),
            table,
        ], Looks::default_looks());
        m.header = "For «First Name»".into();
        assert_eq!(merge_doc_field_names(&m), ["First Name", "Order", "City", "Unknown"]);
        assert_eq!(merge_mark(" First Name "), "«First Name»");
        let rec = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        let recs = vec![
            rec(&[("First Name", "Asha"), ("City", "Pune"), ("Order", "A-1")]),
            rec(&[("First Name", "Ravi"), ("City", "Delhi"), ("Order", "B-2")]),
        ];
        let out = merge_doc(&m, &recs);
        // The header has a field, so each copy is a section, and a section cannot end in a table.
        assert_eq!(out.paras.len(), 7);
        assert!(out.paras[3].section_break);
        assert_eq!(out.paras[0].text(), "Dear Asha,");
        assert!(out.paras[0].runs.iter().find(|r| r.text == "Asha").unwrap().b);
        assert_eq!(out.paras[1].text(), "Your order A-1 ships to Pune. «Unknown» stays.");
        assert_eq!(out.paras[6].table.as_ref().unwrap().rows[0][1], "B-2");
        assert_eq!(out.paras[4].text(), "Dear Ravi,");
        assert!(out.paras[4].page_break && !out.paras[0].page_break);
        assert_eq!((out.header.as_str(), out.sections[0].header.as_str()), ("For Asha", "For Ravi"));
        m.header = "Letter".into();
        let same = merge_doc(&m, &recs);
        assert_eq!(same.paras.len(), 6);
        assert!(same.paras[3].page_break && same.sections.is_empty() && same.header == "Letter");
        m.header = "For «First Name»".into();
        assert_eq!(merge_doc(&m, &recs[..1]).header, "For Asha");
        assert_eq!(m.paras[0].text(), "Dear «First Name»,");
        // Footnotes renumber per copy.
        let mut m2 = Doc::new(vec![p(PStyle::Body, &format!("Hi «N»{}", notes::sup(1)))], Looks::default_looks());
        m2.footnotes = vec!["Note for «N»".into()];
        let out2 = merge_doc(&m2, &[rec(&[("N", "A")]), rec(&[("N", "B")])]);
        assert_eq!(out2.paras[1].text(), format!("Hi B{}", notes::sup(2)));
        assert_eq!(out2.footnotes, ["Note for A", "Note for B"]);
        // No records: one empty paragraph, header untouched.
        let out3 = merge_doc(&m, &[]);
        assert_eq!(out3.paras.len(), 1);
        assert_eq!(out3.header, "For «First Name»");
    }

    #[test]
    fn plain_text_assembly() {
        let mut table = Para::default();
        table.table = Some(Table::new(vec![vec!["a".into(), "b".into()]], true, None));
        let mut doc = Doc::new(vec![p(PStyle::Title, "Title"), table, p(PStyle::Body, "body")], Looks::default_looks());
        doc.header = "head".into();
        doc.footer = "foot".into();
        doc.footnotes = vec!["note".into()];
        assert_eq!(plain_text_doc(&doc), "head\nTitle\na\tb\nbody\nnote\nfoot\n");
        assert_eq!(
            plain_text_sheets(&["S1".into()], &[vec![vec!["a".into(), "".into(), "b".into()], vec!["".into()]]]),
            "S1\na\tb\n"
        );
        let deck = vec![PlainSlide {
            shapes: vec![
                PlainShape { lines: vec!["Title".into()], table: None },
                PlainShape { lines: vec![], table: Some(vec![vec!["x".into(), "y".into()]]) },
            ],
            notes: "notes".into(),
        }];
        assert_eq!(plain_text_deck(&deck), "Title\nx\ty\nnotes\n");
        assert_eq!(plain_text_outline(&[slide("T", "B", ""), slide("", "", "")]), "T\nB\n");
        assert_eq!(plain_text_kind("docx"), 0);
        assert_eq!(plain_text_kind("ppt"), 4);
        assert_eq!(plain_text_kind("pdf"), -1);
    }

    #[test]
    fn format_decisions() {
        assert_eq!(format_probes(b"PK\x03\x04rest"), 1 | 4);
        assert_eq!(format_probes(&[0xD0, 0xCF, 0x11, 0xE0]), 2 | 4);
        assert_eq!(format_probes(b"%PDF-1.7"), 4);
        assert_eq!(format_probes(b"hello"), 0);
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(zip_package_kind(&names(&["mimetype"]), &names(&["application/vnd.oasis.opendocument.text"])), Some("odt"));
        assert_eq!(zip_package_kind(&names(&["mimetype", "word/document.xml"]), &names(&["application/zip", ""])), None);
        assert_eq!(zip_package_kind(&names(&["[Content_Types].xml"]), &names(&["...wordprocessingml..."])), Some("docx"));
        assert_eq!(zip_package_kind(&names(&["docProps/core.xml", "xl/workbook.xml"]), &names(&["", ""])), Some("xlsx"));
        assert_eq!(zip_package_kind(&names(&["a.txt"]), &names(&[""])), None);
        // A deck with a Word file in it.
        let types = "<Default Extension=\"docx\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document\"/>\
                     <Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>";
        assert_eq!(zip_package_kind(&names(&["[Content_Types].xml"]), &names(&[types])), Some("pptx"));
        assert_eq!(ole_package_kind(&names(&["Workbook"])), Some("xls"));
        assert_eq!(ole_package_kind(&names(&["Book", "WordDocument"])), Some("doc"));
        assert_eq!(ole_package_kind(&names(&["Other"])), None);
        assert_eq!(read_doc_kind("html"), 4);
        assert_eq!(read_doc_kind("whatever"), 6);
        let plan = write_doc_plan("My Letter.html");
        assert_eq!((plan.action, plan.accept, plan.title.as_str()), (4, true, "My Letter"));
        let plan = write_doc_plan("x.docx");
        assert_eq!((plan.action, plan.accept), (6, false));
        assert_eq!(write_doc_plan(".epub").epub_title, "Document");
        assert_eq!(write_doc_plan("noext").accept, false);
        assert_eq!(read_sheet_kind("ods"), 1);
        assert_eq!(write_sheet_kind("x.csv"), 0);
        assert_eq!(write_sheet_kind("x.ods"), 1);
        assert_eq!(write_sheet_kind("x.xlsx"), 2);
    }

    #[test]
    fn flat_odf_package_conversion() {
        // A minimal flat text document with an embedded picture and a chart object.
        let png_b64 = crate::docs::html::base64_encode(&[0x89, b'P', b'N', b'G', 1, 2, 3, 4]);
        let xml = format!(
            "<?xml version=\"1.0\"?><office:document xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
             office:mimetype=\"application/vnd.oasis.opendocument.text\">\
             <office:meta><dc:title>T</dc:title></office:meta>\
             <office:styles/><office:automatic-styles/>\
             <office:body><office:text><text:p>Hi</text:p>\
             <draw:frame><draw:image xlink:href=\"old.png\"><office:binary-data>{png_b64}</office:binary-data></draw:image></draw:frame>\
             <draw:object><office:document office:mimetype=\"application/vnd.oasis.opendocument.chart\">\
             <office:body><office:chart/></office:body></office:document></draw:object>\
             </office:text></office:body></office:document>"
        );
        let entries = flat_odf_package(xml.as_bytes()).unwrap();
        let get = |name: &str| entries.iter().find(|(n, _)| n == name).map(|(_, b)| b.clone());
        assert_eq!(entries[0].0, "mimetype");
        assert_eq!(String::from_utf8(get("mimetype").unwrap()).unwrap(), "application/vnd.oasis.opendocument.text");
        assert_eq!(get("Pictures/flat1.png").unwrap(), vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4]);
        let content = String::from_utf8(get("content.xml").unwrap()).unwrap();
        assert!(content.contains("xlink:href=\"Pictures/flat1.png\""), "{content}");
        assert!(!content.contains("old.png"), "{content}");
        assert!(content.contains("xlink:href=\"./Object 1\""), "{content}");
        assert!(get("Object 1/content.xml").is_some());
        assert!(get("styles.xml").is_some() && get("meta.xml").is_some());
        let manifest = String::from_utf8(get("META-INF/manifest.xml").unwrap()).unwrap();
        assert!(manifest.contains("manifest:full-path=\"Object 1/\""), "{manifest}");
        assert!(manifest.contains("image/png"), "{manifest}");
        assert_eq!(flat_odf_package(b"not xml").unwrap_err(), "Not an OpenDocument file");
        assert!(package_head_is_flat(b"<office:document"));
        assert!(package_head_is_flat(&[0xEF, 0xBB, 0xBF, b'<']));
        assert!(!package_head_is_flat(b"PK\x03\x04"));
        assert_eq!(flat_odf_mime("odp"), "application/vnd.oasis.opendocument.presentation");
        assert_eq!(flat_odf_mime("ods"), "application/vnd.oasis.opendocument.spreadsheet");
    }

    #[test]
    fn formula_values_decode() {
        let mut buf = Vec::new();
        buf.extend(1i32.to_le_bytes());
        buf.extend(2i32.to_le_bytes());
        buf.push(0);
        buf.extend(3.5f64.to_le_bytes());
        buf.extend(0i32.to_le_bytes());
        buf.extend(0i32.to_le_bytes());
        buf.push(1);
        buf.extend(2i32.to_le_bytes());
        buf.extend(b"hi");
        buf.extend(3i32.to_le_bytes());
        buf.extend(1i32.to_le_bytes());
        buf.push(2);
        buf.push(1);
        buf.extend(4i32.to_le_bytes());
        buf.extend(1i32.to_le_bytes());
        buf.push(3);
        buf.extend(5i32.to_le_bytes());
        buf.extend(b"#DIV!");
        let values = decode_formula_values(&buf).unwrap();
        assert_eq!(values.len(), 4);
        assert_eq!((values[0].row, values[0].col, values[0].kind, values[0].num), (1, 2, 0, 3.5));
        assert_eq!(values[1].text, "hi");
        assert!(values[2].flag);
        assert_eq!((values[3].kind, values[3].text.as_str()), (3, "#DIV!"));
        assert!(decode_formula_values(&[]).unwrap().is_empty());
        let mut bad = buf.clone();
        bad[8] = 9;
        assert_eq!(decode_formula_values(&bad).unwrap_err(), "bad value tag 9");
        assert!(decode_formula_values(&buf[..10]).is_err());
    }

    #[test]
    fn kotlin_semantics_helpers() {
        assert_eq!(kt_lines("a\r\nb\rc\n"), ["a", "b", "c"]);
        assert_eq!(kt_lines(""), [""]);
        assert_eq!(kt_lines("a\n\n"), ["a", ""]);
        assert_eq!(kt_trim("\u{a0}x\u{a0}"), "\u{a0}x\u{a0}"); // NBSP is not Java whitespace
        assert!(kt_is_blank(" \t"));
        assert!(!kt_is_blank("\u{a0}"));
        assert_eq!(kt_float(11.0), "11.0");
        assert_eq!(kt_float(1.08), "1.08");
        assert_eq!(kt_float(595.3), "595.3");
        assert_eq!(kt_float(0.0), "0.0");
        assert_eq!(kt_float(10_000_000.0), "1.0E7");
        assert_eq!(kt_float(0.0001), "1.0E-4");
        assert_eq!(bullet_match("• item"), Some("• ".len()));
        assert_eq!(bullet_match("12. item"), Some(4));
        assert_eq!(bullet_match("1234. item"), None);
        assert_eq!(bullet_match("a) item"), Some(3));
        assert_eq!(bullet_match("-item"), None);
        assert_eq!(bullet_match("  - item"), Some(4));
    }

}
