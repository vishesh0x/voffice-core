#![no_main]
//! The legacy binary formats in an OLE2 compound file: Word 97-2003 (.doc, .wps), Excel 97-2003 (BIFF8 .xls)
//! and PowerPoint 97-2003 (.ppt). One target for all of them, because they share the compound-file reader.
use documents_core::legacy;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = legacy::read_doc(data);
    let _ = legacy::read_xls(data);
    let _ = legacy::read_ppt(data);
});
