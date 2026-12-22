//! detect_format_bytes gives each corpus file its real format from the bytes alone, and flat_odf_zip turns a flat
//! OpenDocument file into a package that the ODF readers open.

use documents_core::detect::{detect_format_bytes, flat_odf_zip};

fn corpus(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/corpus/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn corpus_files_detect_by_content() {
    let cases = [
        ("report.docx", "docx"), ("report.odt", "odt"), ("report.rtf", "rtf"), ("report.doc", "doc"),
        ("sales.xlsx", "xlsx"), ("sales.ods", "ods"), ("sales.xls", "xls"), ("table.csv", "csv"),
        ("launch.pptx", "pptx"), ("launch.odp", "odp"), ("launch.ppt", "ppt"), ("letter.pdf", "pdf"),
        ("notes.md", "md"), ("plain.txt", "txt"), ("report.fodt", "odt"), ("sales.fods", "ods"), ("launch.fodp", "odp"),
    ];
    for (file, want) in cases {
        assert_eq!(detect_format_bytes(file, &corpus(file)), want, "{file}");
    }
}

#[test]
fn wrong_or_missing_names_do_not_decide() {
    assert_eq!(detect_format_bytes("attachment.bin", &corpus("report.docx")), "docx");
    assert_eq!(detect_format_bytes("sheet.docx", &corpus("sales.xlsx")), "xlsx");
    assert_eq!(detect_format_bytes("noext", &corpus("launch.ppt")), "ppt");
    assert_eq!(detect_format_bytes("x.doc", &corpus("report.rtf")), "rtf");
}

#[test]
fn junk_and_empty_files_give_an_answer() {
    assert_eq!(detect_format_bytes("a.zip", &[0x50, 0x4B, 0x03, 0x04, 1, 2, 3]), "unsupported");
    // A damaged Office zip keeps the kind its name gives, so the reader can explain the damage.
    assert_eq!(detect_format_bytes("a.docx", &[0x50, 0x4B, 0x03, 0x04, 1, 2, 3]), "docx");
    assert_eq!(detect_format_bytes("a.xls", &[0xD0, 0xCF, 0x11, 0xE0, 0, 0]), "xls");
    let _ = detect_format_bytes("empty.txt", &[]);
    let _ = detect_format_bytes("", &[]);
}

#[test]
fn flat_odf_becomes_a_readable_package() {
    let zipped = flat_odf_zip(&corpus("sales.fods")).unwrap();
    assert_eq!(detect_format_bytes("sales.ods", &zipped), "ods");
    assert!(documents_core::ods::read(&zipped).is_ok());
    assert!(flat_odf_zip(b"not xml").is_err());
}
