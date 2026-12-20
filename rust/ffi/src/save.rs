//! The check after a save over an existing file: put back what can go back unchanged, and list what is still lost.

use documents_core::save_loss as s;

/// One kind of content that a save drops (`id` is stable: "pivot_tables", "macros", "excel_tables" ...).
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SaveLoss {
    pub id: String,
    /// Items of this kind in the file before the save.
    pub before: u32,
    /// Items left after the save.
    pub after: u32,
}

/// The bytes to write over the original file, what they still drop, and the kinds of content that were put back.
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct SaveCheck {
    pub bytes: Vec<u8>,
    pub losses: Vec<SaveLoss>,
    pub kept: Vec<String>,
}

/// Checks a save of `file_name` (its extension names the format): `original` is the file as it is now, `saved` what
/// the writer made. For a format this check does not know, or a file that is not a package, the saved bytes come back
/// unchanged with no losses, so the check never stops a save.
#[uniffi::export]
pub fn save_check(file_name: String, original: Vec<u8>, saved: Vec<u8>) -> SaveCheck {
    let Some(kind) = s::PkgKind::from_name(&file_name) else {
        return SaveCheck { bytes: saved, losses: Vec::new(), kept: Vec::new() };
    };
    let r = s::report(kind, &original, saved);
    SaveCheck {
        bytes: r.bytes,
        losses: r.losses.into_iter().map(|l| SaveLoss { id: l.id.to_string(), before: l.before, after: l.after }).collect(),
        kept: r.kept.into_iter().map(str::to_string).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_formats_pass_through() {
        let c = save_check("notes.txt".into(), b"a".to_vec(), b"b".to_vec());
        assert_eq!(c.bytes, b"b".to_vec());
        assert!(c.losses.is_empty());
    }
}
