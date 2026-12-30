//! Real sentences for the grammar check. `fixtures/grammar/faults.txt` has sentences with a fault and the right sentence;
//! `correct.txt` has sentences that are right, many of them with words that look like a fault. They were written before the
//! rules, so they say what a person needs and not what the code can do.
use documents_core::docs::grammar::check;

const FAULTS: &str = include_str!("fixtures/grammar/faults.txt");
const CORRECT: &str = include_str!("fixtures/grammar/correct.txt");

fn lines(t: &str) -> impl Iterator<Item = &str> {
    t.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty())
}

/// The text after a person takes the first suggestion of each problem.
fn repaired(text: &str) -> String {
    let mut u: Vec<u16> = text.encode_utf16().collect();
    let mut issues = check(text, "en-IN");
    issues.sort_by_key(|i| std::cmp::Reverse(i.start));
    let mut last = u32::MAX;
    for i in issues {
        if i.end <= last && !i.suggestions.is_empty() {
            last = i.start;
            u.splice(i.start as usize..i.end as usize, i.suggestions[0].encode_utf16());
        }
    }
    String::from_utf16(&u).unwrap()
}

#[test]
fn a_sentence_with_a_fault_is_repaired() {
    let mut wrong = Vec::new();
    let mut n = 0;
    for l in lines(FAULTS) {
        let (fault, right) = l.split_once(" => ").unwrap();
        let got = repaired(fault);
        n += 1;
        if got != right {
            wrong.push(format!("{fault}\n    wanted: {right}\n    got:    {got}"));
        }
    }
    assert!(wrong.is_empty(), "{} of {n} sentences are not repaired:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn a_correct_sentence_gives_no_warning() {
    let wrong: Vec<String> = lines(CORRECT)
        .chain(lines(FAULTS).map(|l| l.split_once(" => ").unwrap().1))
        .filter_map(|l| {
            let v = check(l, "en-IN");
            (!v.is_empty()).then(|| format!("{l}\n    {:?}", v.iter().map(|i| (&i.rule, &i.suggestions)).collect::<Vec<_>>()))
        })
        .collect();
    assert!(wrong.is_empty(), "{} correct sentences have a warning:\n{}", wrong.len(), wrong.join("\n"));
}
