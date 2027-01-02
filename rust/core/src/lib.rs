//! Core of the Documents app, in pure Rust.
//!
//! The first module is a port of the Kotlin spreadsheet engine (`Xlsx.kt`): cell references, the formula
//! parser/evaluator, number formatting and row/column editing. Behaviour matches the Kotlin version, including
//! its quirks, so both can be run against the same test cases (see `tests/engine.rs`); intentional differences
//! are listed in `README.md`.

// No unwrap() or expect() outside the tests: a hostile file must give an error, not a panic. CI runs clippy with
// these lints (see .github/workflows/ci.yml).
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

mod blowfish;
pub mod book;
mod stack;
pub mod core_more;
pub mod detect;
pub mod text_doc;
pub mod csv;
pub mod doc;
pub mod epub;
pub mod edit;
pub mod error;
pub mod file;
pub mod font_file;
pub mod formula_help;
pub(crate) mod formula_text;
pub mod docs;
pub mod imaging;
pub mod legacy;
pub mod logic;
pub mod macros;
pub mod metafile;
mod mht;
pub mod office_logic;
pub mod office_more;
pub mod office_crypto;
pub mod odf_crypto;
pub mod spell;
pub mod old_crypto;
mod picture_mean;
pub mod platform_logic;
pub mod number_format;
pub mod numfmt;
pub mod ods;
mod ods_objects;
mod ooo1;
mod ods_page;
pub mod pdf;
pub mod pdf_a;
pub mod pdf_annot;
pub mod pdf_edit;
pub mod pdf_forms;
pub mod pdf_letters;
mod pdf_kept_text;
mod pdf_redact;
pub mod pdf_repair;
pub mod pdf_sign;
mod pdf_cid;
mod pdf_order;
pub mod pdf_text;
mod pdf_widths;
pub mod plot;
pub mod plot_draw;
mod plot_xml;
pub mod refs;
pub mod review_ask;
pub mod save_loss;
mod save_parts;
pub mod scan_export;
pub mod scan_loupe;
pub mod cell_look;
pub mod charts;
pub mod sheet;
pub mod sheet_analysis;
pub mod sheet_grid;
pub mod sheet_base;
pub mod sheet_calc;
pub mod sheet_extra;
pub mod sheet_filter;
pub mod sheet_linked;
mod sheet_controls;
pub mod sheet_objects;
pub mod sheet_kept;
pub mod sheet_parts;
pub mod sheet_rules;
pub mod sheet_print;
pub mod sheet_tools;
pub mod slides;
pub mod spreadsheetml;
mod spreadsheetml_more;
pub mod symbols;
mod table_formula;
pub mod typed;
pub mod value;
mod escher;
mod ppt97;
mod ww8;
mod xls_chart;
mod xls_draw;
mod xls_formula;
mod html_sheet;
mod sylk;
mod xlsb;
mod xlsb_look;
mod xls_more;
mod xls_look;
mod xls_old;
mod xls_page;
pub mod xlsx;
pub mod zip_salvage;

mod funcs;
mod locale_names;
mod odf_geom;
mod odf_numfmt;
mod odf_plot;
mod odf_plot_xml;
mod parser;
pub mod sheet_whatif;
mod xml;

pub use book::Book;
pub use refs::{col_index, col_name, parse_ref, ref_name, rename_sheet_refs, sheet_ref_name};
pub use sheet::{AutoFilter, Border, CellFmt, ChartData, ChartSpec, CondRule, Place, Sheet, SheetPic, Sparkline, Validation};
pub use value::Value;
