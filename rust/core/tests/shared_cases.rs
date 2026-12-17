//! Runs rust/testdata/engine_cases.tsv, the same file the Kotlin SharedCasesTest runs.
use documents_core::{parse_ref, Sheet};

const CASES: &str = include_str!("../../testdata/engine_cases.tsv");

#[test]
fn shared_engine_cases() {
    let mut failures = Vec::new();
    let mut name = String::new();
    let mut sheet = Sheet::new();
    let mut count = 0;
    for line in CASES.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.splitn(3, '\t').collect();
        match parts[0] {
            "case" => {
                name = parts[1].to_string();
                sheet = Sheet::new();
            }
            "cell" => {
                let (r, c) = parse_ref(parts[1]).unwrap();
                sheet.set(r, c, parts.get(2).copied().unwrap_or(""));
            }
            "expect" => {
                count += 1;
                let (r, c) = parse_ref(parts[1]).unwrap();
                let got = sheet.display(r, c);
                if got != parts[2] {
                    failures.push(format!("{name}: {} expected {:?} got {:?}", parts[1], parts[2], got));
                }
            }
            other => panic!("unknown line kind {other}"),
        }
    }
    assert!(count > 60, "only {count} expectations ran");
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
