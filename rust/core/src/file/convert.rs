//! Converting files from a command line: the options, which format fits a file, where the new file goes and what to warn
//! about. The app reads and writes the disk, and makes the PDF.

use super::{drops_password, loss_lines, prepare, writable, Content, Family, Origin, Problem};
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Help,
    Version,
    Convert(Convert),
    /// Nothing for the command line: open the program with these files.
    Gui,
}

/// Where the password of the files comes from.
#[derive(Clone, PartialEq, Eq, Default)]
pub enum Secret {
    #[default]
    None,
    Text(String),
    /// The first line of a file, or of the standard input (`-`).
    File(PathBuf),
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Secret::None => "None",
            Secret::Text(_) => "Text(..)",
            Secret::File(_) => "File(..)",
        })
    }
}

/// The password in what was read from a password file: its first line.
pub fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or("")
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Convert {
    /// The ending of the new files, lower case, no dot: "odt", "pdf" ...
    pub format: String,
    pub out_dir: Option<PathBuf>,
    pub password: Secret,
    pub overwrite: bool,
    pub inputs: Vec<PathBuf>,
}

pub const HELP: &str = "\
Voffice: documents, sheets, slides and PDF files, offline.

Use:
  voffice [FILE...]                  open files in windows
  voffice --convert-to FORMAT [OPTION...] FILE...
                                     convert files, with no window

Options for converting:
  --convert-to FORMAT   the format to write: docx odt rtf md txt html epub
                        xlsx ods csv pptx odp pdf (what fits the file)
  --out-dir DIR         write the new files in DIR (default: next to each file)
  --password-file FILE  read the password of the files from the first line of
                        FILE; with - it comes from the standard input
  --password PASSWORD   the password itself. Other users of this computer can
                        see it while the program runs, and the shell can keep
                        it in its history: --password-file is safer
  --overwrite           write over a file that is already there
  -h, --help            show this text
  -V, --version         show the version

The new file keeps the name of the old one, with the new ending. A file that
is already there is not written over without --overwrite, and a file is never
written over itself. A new docx, xlsx, pptx, odt, ods or odp file has the
password of the old one; other formats have none, and a warning says so.
Parts of a file that the new format cannot keep are named on the error
output; the conversion still happens.

Exit codes: 0 all files converted, 1 a file failed, 2 wrong command line.
";

/// Reads the arguments (without the program name). An error is the text to show.
///
/// Without an option for converting, the arguments are files for the windows, also when their names are not UTF-8.
pub fn parse<S: AsRef<OsStr>>(args: &[S]) -> Result<Action, String> {
    let mut c = Convert::default();
    let mut format: Option<String> = None;
    let mut headless = false;
    // What looks like an option but is none of ours. The windows have options of their own.
    let mut strange: Option<String> = None;
    let mut it = args.iter().map(AsRef::as_ref);
    while let Some(a) = it.next() {
        let text = a.to_str().unwrap_or("");
        let (flag, inline) = match text.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(OsString::from(v))),
            _ => (text, None),
        };
        let mut value = || inline.clone().or_else(|| it.next().map(OsStr::to_os_string)).ok_or_else(|| format!("{flag} needs a value.\n\n{HELP}"));
        let words = |v: OsString| v.into_string().map_err(|_| format!("The value of {flag} is not readable text.\n\n{HELP}"));
        match flag {
            "-h" | "--help" => return Ok(Action::Help),
            "-V" | "--version" => return Ok(Action::Version),
            "--convert-to" => format = Some(words(value()?)?.trim().trim_start_matches('.').to_lowercase()),
            "--out-dir" => c.out_dir = Some(value()?.into()),
            "--password" => c.password = Secret::Text(words(value()?)?),
            "--password-file" => c.password = Secret::File(value()?.into()),
            "--overwrite" => c.overwrite = true,
            "--" => {
                c.inputs.extend(it.map(PathBuf::from));
                break;
            }
            _ => {
                if flag.len() > 1 && flag.starts_with('-') {
                    strange.get_or_insert_with(|| flag.to_string());
                }
                c.inputs.push(a.into());
                continue;
            }
        }
        headless = true;
    }
    if !headless {
        return Ok(Action::Gui);
    }
    if let Some(flag) = strange {
        return Err(format!("Voffice does not know the option {flag}. Put -- before a file name that starts with -.\n\n{HELP}"));
    }
    let Some(format) = format else {
        return Err(format!("--convert-to FORMAT is missing.\n\n{HELP}"));
    };
    if format.is_empty() || !known(&format) {
        return Err(format!("Voffice cannot write .{format} files. The formats are in the help text.\n\n{HELP}"));
    }
    if c.inputs.is_empty() {
        return Err(format!("No file to convert.\n\n{HELP}"));
    }
    Ok(Action::Convert(Convert { format, ..c }))
}

/// Whether some kind of file can become this format.
fn known(format: &str) -> bool {
    format == "pdf" || [Family::Word, Family::Sheet, Family::Slides, Family::Pdf].iter().any(|f| writable(*f).iter().any(|(e, _)| *e == format))
}

/// Where the new file goes.
pub fn target(input: &Path, c: &Convert) -> PathBuf {
    let mut name = input.file_stem().unwrap_or(OsStr::new("file")).to_os_string();
    name.push(".");
    name.push(&c.format);
    c.out_dir.as_deref().or(input.parent()).unwrap_or(Path::new("")).join(name)
}

/// The bytes of the new file and the warnings to show. `pdf` draws the pages; it is asked only for a PDF of a file that is none.
pub fn convert(content: &mut Content, origin: &Origin, out: &Path, format: &str, pdf: &dyn Fn(&mut Content, &str) -> Result<Vec<u8>, String>) -> Result<(Vec<u8>, Vec<String>), String> {
    let family = content.family();
    let draw = format == "pdf" && family != Family::Pdf;
    if !draw && !writable(family).iter().any(|(e, _)| *e == format) {
        let fits: Vec<&str> = writable(family).iter().map(|(e, _)| *e).chain((family != Family::Pdf).then_some("pdf")).collect();
        return Err(format!("this file cannot become .{format}; it can become {}.", fits.join(", ")));
    }
    let mut warnings = Vec::new();
    if origin.damaged {
        warnings.push("the file is damaged; only what could be read was converted".into());
    }
    if draw {
        if origin.password.is_some() {
            warnings.push("the PDF has no password".into());
        }
        let title = out.file_stem().unwrap_or_default().to_string_lossy();
        return Ok((pdf(content, &title)?, warnings));
    }
    let name = format!("file.{format}");
    if drops_password(origin, &name) {
        warnings.push("the new file has no password".into());
    }
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| prepare(content, origin, &name)))
        .unwrap_or_else(|_| Err(Problem::new("Voffice could not make the file.")))
        .map_err(|e| e.to_string())?;
    warnings.extend(loss_lines(&made.losses, 20).into_iter().map(|l| format!("not kept: {l}")));
    Ok((made.bytes, warnings))
}

/// A path without `.` and `..`, for a comparison of two paths of which one is not on the disk yet.
pub fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_options() {
        assert_eq!(parse::<&str>(&[]), Ok(Action::Gui));
        assert_eq!(parse(&["a.docx"]), Ok(Action::Gui));
        assert_eq!(parse(&["--gapplication-service"]), Ok(Action::Gui));
        assert_eq!(parse(&["--help"]), Ok(Action::Help));
        assert_eq!(parse(&["-V"]), Ok(Action::Version));
        let want = Convert { format: "odt".into(), out_dir: Some("/tmp/x".into()), overwrite: true, inputs: vec!["a.docx".into(), "-b.docx".into()], ..Default::default() };
        assert_eq!(parse(&["a.docx", "--convert-to", ".ODT", "--out-dir=/tmp/x", "--overwrite", "--", "-b.docx"]), Ok(Action::Convert(want)));
        let Ok(Action::Convert(c)) = parse(&["--convert-to=pdf", "--password-file", "-", "a.docx"]) else { panic!() };
        assert_eq!(c.password, Secret::File("-".into()));
        assert_eq!(first_line("pass word\r\nmore"), "pass word");
        // The password stays out of a log.
        assert!(!format!("{:?}", Secret::Text("pass".into())).contains("pass"));
    }

    #[test]
    fn refuses_a_wrong_command_line() {
        for a in [
            &["--convert-to", "odt"][..],
            &["--convert-to", "xyz", "a.docx"],
            &["--convert-to"],
            &["--out-dir", "/tmp", "a.docx"],
            &["--convert-to", "odt", "--bogus", "a.docx"],
            // Also before the option for converting.
            &["--bogus", "--convert-to", "odt", "a.docx"],
        ] {
            assert!(parse(a).is_err(), "{a:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_utf8_is_a_file() {
        use std::os::unix::ffi::OsStrExt;
        let name = OsStr::from_bytes(b"caf\xe9.docx");
        assert_eq!(parse(&[name]), Ok(Action::Gui));
        let Ok(Action::Convert(c)) = parse(&[OsStr::new("--convert-to"), OsStr::new("odt"), name]) else { panic!() };
        assert_eq!(c.inputs, [PathBuf::from(name)]);
        assert_eq!(target(&c.inputs[0], &c).as_os_str().as_bytes(), b"caf\xe9.odt");
    }

    #[test]
    fn names_what_another_format_cannot_hold() {
        let mut w = crate::file::workbook::Workbook::template("blank");
        w.add_sheet();
        w.add_sheet();
        let mut c = Content::Sheet(w);
        let no_pdf = |_: &mut Content, _: &str| Err(String::new());
        let (_, warnings) = convert(&mut c, &Origin::new_file("xlsx"), Path::new("a.csv"), "csv", &no_pdf).unwrap();
        assert_eq!(warnings, ["not kept: Other sheets (2)"]);
        assert!(convert(&mut c, &Origin::new_file("xlsx"), Path::new("a.odt"), "odt", &no_pdf).unwrap_err().contains("xlsx"));
    }
}
