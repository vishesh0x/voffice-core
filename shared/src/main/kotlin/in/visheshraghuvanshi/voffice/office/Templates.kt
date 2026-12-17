package `in`.visheshraghuvanshi.voffice.office

/**
 * Starting points for new files, built from the same models the editors use (so a template is an ordinary new file: edit it, save it
 * as any format). Names and descriptions shown in the app are translated there; the sample content here is English.
 */
object Templates {
    // ------------------------------------------------------------------ documents

    val docIds = listOf("blank", "letter", "resume", "meeting", "report", "proposal")

    private fun p(style: PStyle, text: String) = Para(style, text)
    private fun rich(vararg runs: Run) = Para(PStyle.BODY, runs.toList())
    private fun b(t: String) = Run(t, b = true)
    private fun t(t: String) = Run(t)
    private fun table(vararg rows: List<String>) = Para().also { it.table = TableData(rows.toList()) }
    private fun center(para: Para) = para.also { it.align = 1 }
    private fun right(para: Para) = para.also { it.align = 2 }

    fun doc(id: String): DocModel = when (id) {
        "letter" -> DocModel(listOf(
            right(p(PStyle.BODY, "Your Name")), right(p(PStyle.BODY, "12 Street Name, City 100001")), right(p(PStyle.BODY, "you@example.com · +91 98765 43210")),
            p(PStyle.BODY, ""),
            p(PStyle.BODY, "2 December 2026"),
            p(PStyle.BODY, ""),
            p(PStyle.BODY, "Recipient Name"), p(PStyle.BODY, "Company Name"), p(PStyle.BODY, "Address line, City"),
            p(PStyle.BODY, ""),
            rich(b("Subject: "), t("What this letter is about")),
            p(PStyle.BODY, ""),
            p(PStyle.BODY, "Dear Recipient Name,"),
            p(PStyle.BODY, "Start with the reason you are writing. Keep the first paragraph to two or three sentences so the reader knows at once what you need."),
            p(PStyle.BODY, "Add the details in the second paragraph: dates, amounts, references or anything the reader needs to act on your letter."),
            p(PStyle.BODY, "Close by saying what you expect next and how to reach you. Thank the reader for their time."),
            p(PStyle.BODY, ""),
            p(PStyle.BODY, "Sincerely,"), p(PStyle.BODY, ""), p(PStyle.BODY, "Your Name"),
        ))
        "resume" -> DocModel(listOf(
            center(p(PStyle.TITLE, "Your Name")),
            center(p(PStyle.BODY, "City · you@example.com · +91 98765 43210 · linkedin.com/in/you")),
            p(PStyle.H1, "Summary"),
            p(PStyle.BODY, "Two or three lines about who you are, what you are good at and the kind of role you are looking for."),
            p(PStyle.H1, "Experience"),
            rich(b("Job Title"), t(" — Company, City")), rich(Run("Jan 2023 – Present", i = true)),
            p(PStyle.BULLET, "An achievement with a number: grew, cut, shipped or improved something by how much"),
            p(PStyle.BULLET, "A responsibility that shows the size of your work"),
            p(PStyle.BULLET, "A project you led and what came of it"),
            rich(b("Previous Job Title"), t(" — Company, City")), rich(Run("Jun 2020 – Dec 2022", i = true)),
            p(PStyle.BULLET, "What you did and the result"),
            p(PStyle.BULLET, "Tools or methods you used"),
            p(PStyle.H1, "Education"),
            rich(b("Degree, Subject"), t(" — University, 2020")),
            p(PStyle.H1, "Skills"),
            p(PStyle.BODY, "Skill one · Skill two · Skill three · Language (fluent) · Tool or software"),
        ))
        "meeting" -> DocModel(listOf(
            p(PStyle.TITLE, "Meeting notes"),
            table(listOf("Date", "2 December 2026"), listOf("Time", "10:00 – 10:45"), listOf("Attendees", "Name, Name, Name"), listOf("Notes by", "Name")),
            p(PStyle.H1, "Agenda"),
            p(PStyle.NUMBER, "Updates since the last meeting"), p(PStyle.NUMBER, "Main topic to decide"), p(PStyle.NUMBER, "Anything else"),
            p(PStyle.H1, "Notes"),
            p(PStyle.BULLET, "Key point discussed"), p(PStyle.BULLET, "Decision made and why"),
            p(PStyle.H1, "Action items"),
            table(listOf("Task", "Owner", "Due"), listOf("What needs to happen", "Name", "9 Dec"), listOf("", "", "")),
            p(PStyle.H1, "Next meeting"),
            p(PStyle.BODY, "Date, time and place."),
        ))
        "report" -> DocModel(listOf(
            p(PStyle.TITLE, "Report title"),
            p(PStyle.BODY, "Prepared by Your Name · December 2026"),
            p(PStyle.H1, "Summary"),
            p(PStyle.BODY, "The main finding in one paragraph. Someone who reads only this part should know the result and what you recommend."),
            p(PStyle.H1, "Background"),
            p(PStyle.BODY, "Why this report was written, what question it answers and what was looked at."),
            p(PStyle.H1, "Findings"),
            p(PStyle.H2, "First finding"),
            p(PStyle.BODY, "Explain the finding and the evidence for it."),
            table(listOf("Measure", "Before", "After", "Change"), listOf("Measure one", "120", "150", "+25%"), listOf("Measure two", "40", "34", "-15%")),
            p(PStyle.H2, "Second finding"),
            p(PStyle.BODY, "Explain the finding and the evidence for it."),
            p(PStyle.H1, "Recommendations"),
            p(PStyle.NUMBER, "What to do first"), p(PStyle.NUMBER, "What to do next"), p(PStyle.NUMBER, "What to watch"),
            p(PStyle.H1, "Conclusion"),
            p(PStyle.BODY, "A short closing paragraph."),
        ))
        "proposal" -> DocModel(listOf(
            p(PStyle.TITLE, "Project proposal"),
            p(PStyle.BODY, "For: Client or team · From: Your Name · Date: December 2026"),
            p(PStyle.H1, "The problem"),
            p(PStyle.BODY, "What is not working today and who it affects."),
            p(PStyle.H1, "What we propose"),
            p(PStyle.BODY, "The solution in plain words."),
            p(PStyle.BULLET, "Deliverable one"), p(PStyle.BULLET, "Deliverable two"), p(PStyle.BULLET, "Deliverable three"),
            p(PStyle.H1, "Timeline"),
            table(listOf("Phase", "What happens", "When"), listOf("1. Discovery", "Interviews and research", "Week 1–2"), listOf("2. Build", "Make the first version", "Week 3–6"), listOf("3. Launch", "Release and measure", "Week 7")),
            p(PStyle.H1, "Budget"),
            table(listOf("Item", "Cost"), listOf("Work", "₹ 0"), listOf("Tools", "₹ 0"), listOf("Total", "₹ 0")),
            p(PStyle.H1, "Next steps"),
            p(PStyle.BODY, "What you need from the reader to start."),
        ))
        else -> DocModel(listOf(Para(PStyle.TITLE, ""), Para()))
    }

    // ------------------------------------------------------------------ sheets

    val sheetIds = listOf("blank", "budget", "invoice", "tasks", "grades", "expenses")

    private fun Sheet.row(r: Int, vararg v: String) { v.forEachIndexed { c, s -> if (s.isNotEmpty()) set(r, c, s) } }
    private fun Sheet.fmt(r: Int, c: Int, f: CellFmt) = setFmt(r, c, f)
    private fun Sheet.fmtRow(r: Int, cols: IntRange, f: CellFmt) { for (c in cols) setFmt(r, c, f) }
    private val head = CellFmt(bold = true, fill = 0xFFFDE99B.toInt())
    private val bold = CellFmt(bold = true)
    private val money = CellFmt(num = 4)
    private val moneyBold = CellFmt(bold = true, num = 4)
    private val pct = CellFmt(num = 2)
    private val date = CellFmt(num = 5)

    fun sheet(id: String): Workbook = Workbook(mutableListOf(when (id) {
        "budget" -> Sheet("Budget").apply {
            row(0, "Monthly budget"); fmt(0, 0, CellFmt(bold = true))
            row(2, "Income", "Amount"); fmtRow(2, 0..1, head)
            row(3, "Salary", "60000"); row(4, "Other income", "5000")
            row(5, "Total income", "=SUM(B4:B5)"); fmt(5, 0, bold); fmt(5, 1, moneyBold)
            for (r in 3..4) fmt(r, 1, money)
            row(7, "Expenses", "Budget", "Actual", "Difference", "% of budget"); fmtRow(7, 0..4, head)
            val items = listOf("Rent" to "18000", "Groceries" to "9000", "Transport" to "4000", "Bills and phone" to "3500", "Eating out" to "3000", "Savings" to "12000", "Other" to "3000")
            items.forEachIndexed { k, (n, budget) ->
                val r = 8 + k; val x = r + 1
                row(r, n, budget, "", "=B$x-C$x", "=IF(B$x=0,0,C$x/B$x)")
                for (c in 1..3) fmt(r, c, money); fmt(r, 4, pct)
            }
            val last = 8 + items.size; val end = last
            row(last, "Total", "=SUM(B9:B$end)", "=SUM(C9:C$end)", "=SUM(D9:D$end)", "=IF(B${last + 1}=0,0,C${last + 1}/B${last + 1})")
            fmt(last, 0, bold); for (c in 1..3) fmt(last, c, moneyBold); fmt(last, 4, CellFmt(bold = true, num = 2))
            row(last + 2, "Left over this month", "=B6-C${last + 1}"); fmt(last + 2, 0, bold); fmt(last + 2, 1, moneyBold)
        }
        "invoice" -> Sheet("Invoice").apply {
            row(0, "INVOICE"); fmt(0, 0, CellFmt(bold = true))
            row(2, "From", "Your Business, Address, GSTIN"); row(3, "Bill to", "Client Name, Address")
            row(4, "Invoice no.", "INV-001")
            row(5, "Date", "=TODAY()"); fmt(5, 1, date)
            row(6, "Due", "=B6+30"); fmt(6, 1, date)
            for (r in 2..6) fmt(r, 0, bold)
            row(8, "Item", "Quantity", "Unit price", "Amount"); fmtRow(8, 0..3, head)
            val items = listOf(Triple("Design work (hours)", "10", "1500"), Triple("Development (hours)", "20", "2000"), Triple("Hosting (month)", "1", "800"))
            items.forEachIndexed { k, (n, q, u) -> val r = 9 + k; val x = r + 1; row(r, n, q, u, "=B$x*C$x"); fmt(r, 2, money); fmt(r, 3, money) }
            for (r in 12..14) { val x = r + 1; row(r, "", "", "", "=IF(B$x=\"\",\"\",B$x*C$x)"); fmt(r, 2, money); fmt(r, 3, money) }
            row(16, "", "", "Subtotal", "=SUM(D10:D15)"); fmt(16, 3, money)
            row(17, "", "", "Tax rate", "0.18"); fmt(17, 3, pct)
            row(18, "", "", "Tax", "=D17*D18"); fmt(18, 3, money)
            row(19, "", "", "Total due", "=D17+D19"); fmt(19, 2, bold); fmt(19, 3, moneyBold)
            row(21, "Thank you for your business. Payment by bank transfer to: Bank, Account no., IFSC.")
        }
        "tasks" -> Sheet("Tasks").apply {
            row(0, "Task", "Owner", "Due", "Status", "Days left"); fmtRow(0, 0..4, head)
            val tasks = listOf(listOf("Write the brief", "Asha", "=DATE(2026,12,5)", "Done"), listOf("Collect quotes", "Ravi", "=DATE(2026,12,10)", "In progress"),
                listOf("Review designs", "Meera", "=DATE(2026,12,15)", "Not started"), listOf("Launch", "Asha", "=DATE(2026,12,22)", "Not started"))
            tasks.forEachIndexed { k, t -> val r = 1 + k; val x = r + 1; row(r, t[0], t[1], t[2], t[3], "=IF(D$x=\"Done\",\"\",C$x-TODAY())"); fmt(r, 2, date) }
            for (r in 5..10) { val x = r + 1; row(r, "", "", "", "", "=IF(OR(C$x=\"\",D$x=\"Done\"),\"\",C$x-TODAY())"); fmt(r, 2, date) }
            row(12, "Done", "=COUNTIF(D2:D11,\"Done\")"); row(13, "In progress", "=COUNTIF(D2:D11,\"In progress\")")
            row(14, "Not started", "=COUNTIF(D2:D11,\"Not started\")"); row(15, "Complete", "=IFERROR(B13/COUNTA(A2:A11),0)"); fmt(15, 1, pct)
            for (r in 12..15) fmt(r, 0, bold)
        }
        "grades" -> Sheet("Grades").apply {
            row(0, "Student", "Test 1", "Test 2", "Test 3", "Average", "Grade", "Result"); fmtRow(0, 0..6, head)
            val s = listOf(listOf("Aarav", "78", "85", "91"), listOf("Diya", "92", "88", "95"), listOf("Kabir", "55", "61", "48"), listOf("Isha", "67", "72", "70"), listOf("Vihaan", "30", "35", "42"))
            s.forEachIndexed { k, v -> val r = 1 + k; val x = r + 1
                row(r, v[0], v[1], v[2], v[3], "=ROUND(AVERAGE(B$x:D$x),1)", "=IF(E$x>=90,\"A\",IF(E$x>=75,\"B\",IF(E$x>=60,\"C\",IF(E$x>=40,\"D\",\"F\"))))", "=IF(E$x>=40,\"Pass\",\"Fail\")") }
            row(7, "Class average", "=ROUND(AVERAGE(B2:B6),1)", "=ROUND(AVERAGE(C2:C6),1)", "=ROUND(AVERAGE(D2:D6),1)", "=ROUND(AVERAGE(E2:E6),1)")
            row(8, "Highest", "=MAX(B2:B6)", "=MAX(C2:C6)", "=MAX(D2:D6)", "=MAX(E2:E6)")
            row(9, "Passed", "=COUNTIF(G2:G6,\"Pass\")")
            for (r in 7..9) fmt(r, 0, bold)
        }
        "expenses" -> Sheet("Expenses").apply {
            row(0, "Date", "Description", "Category", "Amount"); fmtRow(0, 0..3, head)
            val e = listOf(listOf("=DATE(2026,12,1)", "Train ticket", "Travel", "450"), listOf("=DATE(2026,12,1)", "Lunch with client", "Food", "1200"),
                listOf("=DATE(2026,12,2)", "Printer paper", "Office", "380"), listOf("=DATE(2026,12,3)", "Taxi", "Travel", "260"))
            e.forEachIndexed { k, v -> val r = 1 + k; row(r, v[0], v[1], v[2], v[3]); fmt(r, 0, date); fmt(r, 3, money) }
            for (r in 5..14) { fmt(r, 0, date); fmt(r, 3, money) }
            row(16, "By category", "", "Total"); fmtRow(16, 0..2, head)
            listOf("Travel", "Food", "Office", "Other").forEachIndexed { k, c -> val r = 17 + k; row(r, c, "", "=SUMIF(C2:C16,A${r + 1},D2:D16)"); fmt(r, 2, money) }
            row(21, "Total", "", "=SUM(D2:D16)"); fmt(21, 0, bold); fmt(21, 2, moneyBold)
            charts += ChartSpec(1, 17, 0, 20, 2, header = false, title = "By category")
        }
        else -> Sheet("Sheet1")
    }))

    // ------------------------------------------------------------------ presentations

    val deckIds = listOf("blank", "pitch", "update", "lesson", "event")

    /** An outline (title + one bullet per line) and the index of its theme in [BThemes]. */
    fun deck(id: String): Pair<List<BSlide>, Int> = when (id) {
        "pitch" -> listOf(
            BSlide("Company name", "", "Say who you are and what the company does in one sentence. Thank them for their time."),
            BSlide("The problem", "Who has it\nHow they solve it today\nWhy that is not good enough", "Tell a short story about one real customer with this problem."),
            BSlide("Our solution", "What we make\nHow it works, in one sentence\nWhy it is better"),
            BSlide("Market", "Who buys it\nHow many of them there are\nWhat they spend today"),
            BSlide("Business model", "How we make money\nPrice and margin"),
            BSlide("Traction", "Users or customers\nGrowth per month\nA quote from a customer"),
            BSlide("Team", "Founder — background\nFounder — background"),
            BSlide("The ask", "How much we are raising\nWhat it pays for\nWhat it gets us to", "Pause after the number. Then say what the next 18 months look like."),
        ) to 1
        "update" -> listOf(
            BSlide("Project update", ""),
            BSlide("Where we are", "Overall status: on track\nMilestone reached this week\nWhat changed since last time"),
            BSlide("Done", "Finished item\nFinished item\nFinished item"),
            BSlide("Next", "Planned item and owner\nPlanned item and owner"),
            BSlide("Risks", "Risk and what we are doing about it\nDependency we are waiting on"),
            BSlide("Help needed", "Decision we need\nPeople or budget we need", "Ask for the decision before the meeting ends; note who owns the follow-up."),
        ) to 0
        "lesson" -> listOf(
            BSlide("Lesson title", ""),
            BSlide("Today you will learn", "Objective one\nObjective two\nObjective three"),
            BSlide("Key idea", "Explain the idea simply\nGive an everyday comparison"),
            BSlide("Example", "Work through one example step by step"),
            BSlide("Try it", "A short exercise\nTime: 5 minutes", "Walk around the room; help the first two who get stuck, then share their fix with everyone."),
            BSlide("Summary", "What we learnt\nHomework or next lesson"),
        ) to 2
        "event" -> listOf(
            BSlide("Event name", ""),
            BSlide("When and where", "Date and time\nVenue and address\nHow to get there"),
            BSlide("Programme", "10:00 Welcome\n10:30 First session\n12:30 Lunch\n14:00 Workshops"),
            BSlide("Speakers", "Name — topic\nName — topic\nName — topic"),
            BSlide("Register", "Link or QR code\nLast date to register"),
        ) to 3
        else -> listOf(BSlide("Title", ""), BSlide("Slide title", "First point\nSecond point")) to 0
    }
}
