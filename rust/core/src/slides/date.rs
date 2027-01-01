//! The dates and times that slides show as they are now: the automatic fields of PowerPoint and LibreOffice.

use crate::{locale_names, numfmt};

/// The time of the user, in days from 1899-12-30.
pub(super) fn now() -> f64 {
    numfmt::now() - numfmt::epoch() as f64
}

/// What a PowerPoint field `kind` ("datetime1" to "datetime13", or "datetime") shows at the time `v` in the language `lang`
/// ("de-DE"). None: the field shows no such date, or nobody knows its words in this language; the text of the file then stays.
pub(super) fn field(kind: &str, lang: &str, v: f64) -> Option<String> {
    let n: u32 = match kind.strip_prefix("datetime")? {
        "" => 1,
        n => n.parse().ok()?,
    };
    let (l, c) = lang.split_once(['-', '_']).unwrap_or((lang, ""));
    let l = if l.is_empty() { "en".to_string() } else { l.to_ascii_lowercase() };
    let id = locale_names::lcid(&l, c);
    let american = l == "en" && !matches!(c, "GB" | "AU" | "NZ" | "IE" | "ZA" | "IN" | "SG" | "CA");
    let short = match l.as_str() {
        "en" if american => "m/d/yyyy",
        "de" | "ru" | "uk" | "pl" | "cs" | "sk" | "tr" | "ro" | "nb" | "nn" | "no" | "fi" | "bg" | "et" | "hr" | "sl" => "dd.mm.yyyy",
        "nl" | "da" => "dd-mm-yyyy",
        "sv" | "lt" | "ko" => "yyyy-mm-dd",
        "ja" | "zh" | "eu" => "yyyy/mm/dd",
        "hu" => "yyyy\\. mm\\. dd\\.",
        "lv" => "dd.mm.yyyy\\.",
        _ => "dd/mm/yyyy",
    };
    let long = match l.as_str() {
        "en" if american => "mmmm d, yyyy",
        "de" | "nb" | "nn" | "no" | "fi" | "da" | "cs" | "sk" | "et" | "hr" | "sl" => "d\\. mmmm yyyy",
        "es" | "pt" | "gl" => "d \"de\" mmmm \"de\" yyyy",
        "hu" => "yyyy\\. mmmm d\\.",
        "ja" | "zh" => "yyyy\"年\"m\"月\"d\"日\"",
        "ko" => "yyyy\"년\" m\"월\" d\"일\"",
        _ => "d mmmm yyyy",
    };
    let day = match l.as_str() {
        "ja" | "zh" | "hu" | "ko" => format!("{long} dddd"),
        "en" if american => format!("dddd, {long}"),
        "de" | "es" | "pt" | "ru" | "nb" | "nn" | "no" | "da" | "gl" | "hi" | "id" | "ro" | "pl" => format!("dddd, {long}"),
        _ => format!("dddd {long}"),
    };
    let code = match n {
        1 => short.to_string(),
        2 => day,
        3 if american => "d mmmm yyyy".into(),
        3 | 4 => long.to_string(),
        5 => "dd-mmm-yy".into(),
        6 => "mmmm yy".into(),
        7 => "mmm-yy".into(),
        8 => format!("{short} h:mm AM/PM"),
        9 => format!("{short} h:mm:ss AM/PM"),
        10 => "hh:mm".into(),
        11 => "hh:mm:ss".into(),
        12 => "h:mm AM/PM".into(),
        13 => "h:mm:ss AM/PM".into(),
        _ => return None,
    };
    if id == 0 && (2..=7).contains(&n) {
        return None;
    }
    Some(numfmt::fmt_custom(v, &if id == 0 { code } else { format!("[$-{id:X}]{code}") }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_has_the_form_of_its_language() {
        // Friday, 1 January 2027, 6:21:33 PM
        let v = 46_388.0 + (18.0 * 3600.0 + 21.0 * 60.0 + 33.2) / 86_400.0;
        let all = |lang: &str| (1..=13).map(|n| field(&format!("datetime{n}"), lang, v).unwrap()).collect::<Vec<_>>();
        assert_eq!(
            all("en-US"),
            [
                "1/1/2027", "Friday, January 1, 2027", "1 January 2027", "January 1, 2027", "01-Jan-27", "January 27", "Jan-27", "1/1/2027 6:21 PM", "1/1/2027 6:21:33 PM",
                "18:21", "18:21:33", "6:21 PM", "6:21:33 PM"
            ]
        );
        assert_eq!(all("en-IN")[..4], ["01/01/2027", "Friday 1 January 2027", "1 January 2027", "1 January 2027"]);
        assert_eq!(all("de-DE")[..4], ["01.01.2027", "Freitag, 1. Januar 2027", "1. Januar 2027", "1. Januar 2027"]);
        assert_eq!(all("fr-FR")[..3], ["01/01/2027", "vendredi 1 janvier 2027", "1 janvier 2027"]);
        assert_eq!(all("es-ES")[1], "viernes, 1 de enero de 2027");
        assert_eq!(all("ja-JP")[3], "2027年1月1日");
        assert_eq!(field("datetime", "en-US", v).unwrap(), "1/1/2027");
        // No language is the one of the program; words that are not known stay as in the file.
        assert_eq!(field("datetime2", "", v).unwrap(), "Friday, January 1, 2027");
        assert_eq!((field("datetime2", "sw-KE", v), field("datetime1", "sw-KE", v).as_deref()), (None, Some("01/01/2027")));
        for other in ["datetimeFigureOut", "datetime14", "datetime0", "slidenum", "footer"] {
            assert_eq!(field(other, "en-US", v), None, "{other}");
        }
    }
}
