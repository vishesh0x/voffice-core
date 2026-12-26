//! CSV files: a save gives the same text back, and the numbers in it count.
use documents_core::file::{Content, open_bytes, prepare};
use documents_core::{csv, xlsx};

/// Opens a file and saves it with no change.
fn again(name: &str, b: &[u8]) -> Vec<u8> {
    let (mut c, o) = open_bytes(name, b.to_vec(), None).unwrap();
    prepare(&mut c, &o, name).unwrap().bytes
}

#[test]
fn a_save_gives_the_same_file_back() {
    let files: [(&str, &[u8]); 12] = [
        ("codes.csv", b"id,phone,card,price\r\n00123,+919812345678,1234567890123456,1.50\r\n007,0044123,12345678901234567890,1e3\r\n"),
        ("semi.csv", "sep=;\n\"a\";\"b\"\n\"1,5\";\"2\"\n".as_bytes()),
        ("euro.csv", "Preis;Datum;Anteil\n1.234,50;31.12.2024;12,5 %\n0,99;01.02.2025;3 %".as_bytes()),
        ("tab.tsv", b"n\tv\n1\t0.1234567890123456\n"),
        ("old.csv", b"n,v\nCaf\xe9,1\n"),
        ("mark.csv", b"\xef\xbb\xbfn,v\nx,1\n"),
        ("us.csv", b"d,t,w\n12/31/2024,10:30 PM,1/2/24\n1/2/2024,9:05 AM,12/31/24\n"),
        ("in.csv", "d,m\n31/12/2024,\"1,20,000.50\"\n01/02/2024,\"-12,34,56,789\"\n".as_bytes()),
        ("money.csv", "a,b,c,d\n$5.00,-$5.00,($5.00),\"$1,234\"\n€5,5 €,₹1.5,5%\n".as_bytes()),
        ("dates.csv", b"a,b,c\n2024-12-31,2024-12-31T10:30:00,31-Dec-24\n1 Jan 2025,\"December 31, 2024\",2025/01/02\n"),
        ("words.csv", b"a,b,c\nNaN,Infinity,'x\nTRUE,#N/A,5 A\n  7 ,1/2,3-4\n"),
        ("lines.csv", b"a,\"two\nlines\"\r\n\"say \"\"hi\"\"\",\r\n"),
    ];
    for (name, b) in files {
        assert_eq!(String::from_utf8_lossy(&again(name, b)), String::from_utf8_lossy(b), "{name}");
    }
}

#[test]
fn numbers_in_a_file_of_text_count() {
    let mut s = csv::read("a;b;c\n1.234,50;31.12.2024;12,5 %\n0,99;01.02.2025;3 %\n=SUM(A2:A3);=B3-B2;=SUM(C2:C3)\n");
    assert_eq!([s.shown(3, 0), s.shown(3, 1), s.shown(3, 2)], ["1235.49", "32", "0.155"]);
    s = csv::read("a,b,c\n$5.00,\"1,20,000.50\",3/4/2024\n($2.00),10,4/13/2024\n=SUM(A2:A3),=SUM(B2:B3),=C3-C2\n");
    assert_eq!([s.shown(3, 0), s.shown(3, 1), s.shown(3, 2)], ["3", "120010.5", "40"], "the month is first in this column");
}

#[test]
fn a_workbook_saves_its_dates_as_dates() {
    let mut s = documents_core::Sheet::named("S");
    s.set(0, 0, "45657");
    s.set_fmt(0, 0, documents_core::CellFmt { num: 5, ..Default::default() });
    s.set(0, 1, "=1/3");
    s.set(0, 2, "0.30000000000000004");
    s.set(0, 3, "=A1+0");
    let b = xlsx::write(&xlsx::Workbook { sheets: vec![s] }).unwrap();
    let (mut c, o) = open_bytes("a.xlsx", b, None).unwrap();
    assert!(matches!(c, Content::Sheet(_)));
    assert_eq!(String::from_utf8(prepare(&mut c, &o, "a.csv").unwrap().bytes).unwrap(), "2024-12-31,0.333333333333333,0.3,45657\n");
}
