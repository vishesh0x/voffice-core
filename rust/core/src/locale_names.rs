//! Names of months and days in the languages that number formats ask for ("[$-407]mmmm" in Excel files, number:language
//! in OpenDocument files), and the Windows language numbers that Excel uses for them.

/// The names of one language. `months` and `days` (from Sunday) hold the full names; the short names are given when they
/// are not the first letters of the full name.
pub(crate) struct Names {
    /// The primary part (10 bits) of the Windows language number.
    id: u32,
    pub(crate) months: [&'static str; 12],
    /// The form of the month name next to a day number ("1 января"), when the language has one.
    genitive: Option<[&'static str; 12]>,
    pub(crate) months_short: [&'static str; 12],
    pub(crate) days: [&'static str; 7],
    pub(crate) days_short: [&'static str; 7],
}

impl Names {
    /// The full month name (0 = January); `with_day` when the format also shows the day of the month.
    pub(crate) fn month(&self, m: usize, with_day: bool) -> &'static str {
        match (&self.genitive, with_day) {
            (Some(g), true) => g[m],
            _ => self.months[m],
        }
    }
}

const fn n(id: u32, months: [&'static str; 12], months_short: [&'static str; 12], days: [&'static str; 7], days_short: [&'static str; 7]) -> Names {
    Names { id, months, genitive: None, months_short, days, days_short }
}

pub(crate) static ENGLISH: Names = n(
    0x09,
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
    ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
    ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
);

static OTHERS: &[Names] = &[
    n(
        0x07,
        ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"],
        ["Jan", "Feb", "Mrz", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"],
        ["Sonntag", "Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag"],
        ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"],
    ),
    n(
        0x0C,
        ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"],
        ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."],
        ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"],
        ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
    ),
    n(
        0x0A,
        ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"],
        ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"],
        ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"],
        ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"],
    ),
    n(
        0x10,
        ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"],
        ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"],
        ["domenica", "lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato"],
        ["dom", "lun", "mar", "mer", "gio", "ven", "sab"],
    ),
    n(
        0x16,
        ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"],
        ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"],
        ["domingo", "segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado"],
        ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"],
    ),
    n(
        0x13,
        ["januari", "februari", "maart", "april", "mei", "juni", "juli", "augustus", "september", "oktober", "november", "december"],
        ["jan", "feb", "mrt", "apr", "mei", "jun", "jul", "aug", "sep", "okt", "nov", "dec"],
        ["zondag", "maandag", "dinsdag", "woensdag", "donderdag", "vrijdag", "zaterdag"],
        ["zo", "ma", "di", "wo", "do", "vr", "za"],
    ),
    n(
        0x1D,
        ["januari", "februari", "mars", "april", "maj", "juni", "juli", "augusti", "september", "oktober", "november", "december"],
        ["jan", "feb", "mar", "apr", "maj", "jun", "jul", "aug", "sep", "okt", "nov", "dec"],
        ["söndag", "måndag", "tisdag", "onsdag", "torsdag", "fredag", "lördag"],
        ["sön", "mån", "tis", "ons", "tor", "fre", "lör"],
    ),
    n(
        0x06,
        ["januar", "februar", "marts", "april", "maj", "juni", "juli", "august", "september", "oktober", "november", "december"],
        ["jan", "feb", "mar", "apr", "maj", "jun", "jul", "aug", "sep", "okt", "nov", "dec"],
        ["søndag", "mandag", "tirsdag", "onsdag", "torsdag", "fredag", "lørdag"],
        ["sø", "ma", "ti", "on", "to", "fr", "lø"],
    ),
    n(
        0x14,
        ["januar", "februar", "mars", "april", "mai", "juni", "juli", "august", "september", "oktober", "november", "desember"],
        ["jan", "feb", "mar", "apr", "mai", "jun", "jul", "aug", "sep", "okt", "nov", "des"],
        ["søndag", "mandag", "tirsdag", "onsdag", "torsdag", "fredag", "lørdag"],
        ["søn", "man", "tir", "ons", "tor", "fre", "lør"],
    ),
    n(
        0x0B,
        ["tammikuu", "helmikuu", "maaliskuu", "huhtikuu", "toukokuu", "kesäkuu", "heinäkuu", "elokuu", "syyskuu", "lokakuu", "marraskuu", "joulukuu"],
        ["tammi", "helmi", "maalis", "huhti", "touko", "kesä", "heinä", "elo", "syys", "loka", "marras", "joulu"],
        ["sunnuntai", "maanantai", "tiistai", "keskiviikko", "torstai", "perjantai", "lauantai"],
        ["su", "ma", "ti", "ke", "to", "pe", "la"],
    ),
    Names {
        id: 0x15,
        months: ["styczeń", "luty", "marzec", "kwiecień", "maj", "czerwiec", "lipiec", "sierpień", "wrzesień", "październik", "listopad", "grudzień"],
        genitive: Some(["stycznia", "lutego", "marca", "kwietnia", "maja", "czerwca", "lipca", "sierpnia", "września", "października", "listopada", "grudnia"]),
        months_short: ["sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru"],
        days: ["niedziela", "poniedziałek", "wtorek", "środa", "czwartek", "piątek", "sobota"],
        days_short: ["niedz.", "pon.", "wt.", "śr.", "czw.", "pt.", "sob."],
    },
    Names {
        id: 0x05,
        months: ["leden", "únor", "březen", "duben", "květen", "červen", "červenec", "srpen", "září", "říjen", "listopad", "prosinec"],
        genitive: Some(["ledna", "února", "března", "dubna", "května", "června", "července", "srpna", "září", "října", "listopadu", "prosince"]),
        months_short: ["led", "úno", "bře", "dub", "kvě", "čvn", "čvc", "srp", "zář", "říj", "lis", "pro"],
        days: ["neděle", "pondělí", "úterý", "středa", "čtvrtek", "pátek", "sobota"],
        days_short: ["ne", "po", "út", "st", "čt", "pá", "so"],
    },
    n(
        0x0E,
        ["január", "február", "március", "április", "május", "június", "július", "augusztus", "szeptember", "október", "november", "december"],
        ["jan.", "febr.", "márc.", "ápr.", "máj.", "jún.", "júl.", "aug.", "szept.", "okt.", "nov.", "dec."],
        ["vasárnap", "hétfő", "kedd", "szerda", "csütörtök", "péntek", "szombat"],
        ["V", "H", "K", "Sze", "Cs", "P", "Szo"],
    ),
    Names {
        id: 0x19,
        months: ["Январь", "Февраль", "Март", "Апрель", "Май", "Июнь", "Июль", "Август", "Сентябрь", "Октябрь", "Ноябрь", "Декабрь"],
        genitive: Some(["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"]),
        months_short: ["янв", "фев", "мар", "апр", "май", "июн", "июл", "авг", "сен", "окт", "ноя", "дек"],
        days: ["воскресенье", "понедельник", "вторник", "среда", "четверг", "пятница", "суббота"],
        days_short: ["Вс", "Пн", "Вт", "Ср", "Чт", "Пт", "Сб"],
    },
    Names {
        id: 0x22,
        months: ["січень", "лютий", "березень", "квітень", "травень", "червень", "липень", "серпень", "вересень", "жовтень", "листопад", "грудень"],
        genitive: Some(["січня", "лютого", "березня", "квітня", "травня", "червня", "липня", "серпня", "вересня", "жовтня", "листопада", "грудня"]),
        months_short: ["січ", "лют", "бер", "кві", "тра", "чер", "лип", "сер", "вер", "жов", "лис", "гру"],
        days: ["неділя", "понеділок", "вівторок", "середа", "четвер", "п’ятниця", "субота"],
        days_short: ["Нд", "Пн", "Вт", "Ср", "Чт", "Пт", "Сб"],
    },
    n(
        0x1F,
        ["Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım", "Aralık"],
        ["Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara"],
        ["Pazar", "Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma", "Cumartesi"],
        ["Paz", "Pzt", "Sal", "Çar", "Per", "Cum", "Cmt"],
    ),
    n(
        0x18,
        ["ianuarie", "februarie", "martie", "aprilie", "mai", "iunie", "iulie", "august", "septembrie", "octombrie", "noiembrie", "decembrie"],
        ["ian.", "feb.", "mar.", "apr.", "mai", "iun.", "iul.", "aug.", "sept.", "oct.", "nov.", "dec."],
        ["duminică", "luni", "marți", "miercuri", "joi", "vineri", "sâmbătă"],
        ["D", "L", "Ma", "Mi", "J", "V", "S"],
    ),
    n(
        0x39,
        ["जनवरी", "फ़रवरी", "मार्च", "अप्रैल", "मई", "जून", "जुलाई", "अगस्त", "सितंबर", "अक्टूबर", "नवंबर", "दिसंबर"],
        ["जन॰", "फ़र॰", "मार्च", "अप्रैल", "मई", "जून", "जुल॰", "अग॰", "सित॰", "अक्टू॰", "नव॰", "दिस॰"],
        ["रविवार", "सोमवार", "मंगलवार", "बुधवार", "गुरुवार", "शुक्रवार", "शनिवार"],
        ["रवि", "सोम", "मंगल", "बुध", "गुरु", "शुक्र", "शनि"],
    ),
    n(
        0x21,
        ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober", "November", "Desember"],
        ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des"],
        ["Minggu", "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu"],
        ["Min", "Sen", "Sel", "Rab", "Kam", "Jum", "Sab"],
    ),
    n(
        0x11,
        ["1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月"],
        ["1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月"],
        ["日曜日", "月曜日", "火曜日", "水曜日", "木曜日", "金曜日", "土曜日"],
        ["日", "月", "火", "水", "木", "金", "土"],
    ),
    n(
        0x04,
        ["一月", "二月", "三月", "四月", "五月", "六月", "七月", "八月", "九月", "十月", "十一月", "十二月"],
        ["1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月"],
        ["星期日", "星期一", "星期二", "星期三", "星期四", "星期五", "星期六"],
        ["周日", "周一", "周二", "周三", "周四", "周五", "周六"],
    ),
    n(
        0x12,
        ["1월", "2월", "3월", "4월", "5월", "6월", "7월", "8월", "9월", "10월", "11월", "12월"],
        ["1월", "2월", "3월", "4월", "5월", "6월", "7월", "8월", "9월", "10월", "11월", "12월"],
        ["일요일", "월요일", "화요일", "수요일", "목요일", "금요일", "토요일"],
        ["일", "월", "화", "수", "목", "금", "토"],
    ),
];

/// The names for a Windows language number (0x407 German of Germany); English when the language is not in the list.
pub(crate) fn names(lcid: u32) -> &'static Names {
    let id = lcid & 0x3FF;
    OTHERS.iter().find(|n| id != 0 && n.id == id).unwrap_or(&ENGLISH)
}

/// Language and country of OpenDocument with their Windows language numbers. The first entry of a language is the one for
/// a country that is not in the list.
const LCIDS: &[(&str, &str, u32)] = &[
    ("en", "US", 0x409), ("en", "GB", 0x809), ("en", "AU", 0xC09), ("en", "CA", 0x1009), ("en", "NZ", 0x1409), ("en", "IE", 0x1809),
    ("en", "ZA", 0x1C09), ("en", "IN", 0x4009), ("en", "SG", 0x4809), ("de", "DE", 0x407), ("de", "CH", 0x807), ("de", "AT", 0xC07),
    ("de", "LU", 0x1007), ("fr", "FR", 0x40C), ("fr", "BE", 0x80C), ("fr", "CA", 0xC0C), ("fr", "CH", 0x100C), ("es", "ES", 0xC0A),
    ("es", "MX", 0x80A), ("es", "AR", 0x2C0A), ("es", "CL", 0x340A), ("es", "CO", 0x240A), ("es", "PE", 0x280A), ("it", "IT", 0x410),
    ("it", "CH", 0x810), ("pt", "PT", 0x816), ("pt", "BR", 0x416), ("nl", "NL", 0x413), ("nl", "BE", 0x813), ("sv", "SE", 0x41D),
    ("da", "DK", 0x406), ("nb", "NO", 0x414), ("nn", "NO", 0x814), ("fi", "FI", 0x40B), ("pl", "PL", 0x415), ("cs", "CZ", 0x405),
    ("sk", "SK", 0x41B), ("hu", "HU", 0x40E), ("ru", "RU", 0x419), ("uk", "UA", 0x422), ("tr", "TR", 0x41F), ("ro", "RO", 0x418),
    ("el", "GR", 0x408), ("bg", "BG", 0x402), ("hr", "HR", 0x41A), ("sl", "SI", 0x424), ("et", "EE", 0x425), ("lv", "LV", 0x426),
    ("lt", "LT", 0x427), ("hi", "IN", 0x439), ("bn", "IN", 0x445), ("ta", "IN", 0x449), ("te", "IN", 0x44A), ("mr", "IN", 0x44E),
    ("gu", "IN", 0x447), ("pa", "IN", 0x446), ("ja", "JP", 0x411), ("zh", "CN", 0x804), ("zh", "TW", 0x404), ("zh", "HK", 0xC04),
    ("ko", "KR", 0x412), ("th", "TH", 0x41E), ("vi", "VN", 0x42A), ("id", "ID", 0x421), ("ms", "MY", 0x43E), ("ar", "SA", 0x401),
    ("ar", "EG", 0xC01), ("ar", "AE", 0x3801), ("he", "IL", 0x40D), ("fa", "IR", 0x429), ("ur", "PK", 0x420), ("af", "ZA", 0x436),
    ("ca", "ES", 0x403), ("eu", "ES", 0x42D), ("gl", "ES", 0x456),
];

/// The Windows language number of an OpenDocument language and country (0 when it is not known).
pub(crate) fn lcid(language: &str, country: &str) -> u32 {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    LCIDS
        .iter()
        .find(|(l, c, _)| same(l, language) && same(c, country))
        .or_else(|| LCIDS.iter().find(|(l, _, _)| same(l, language)))
        .map_or(0, |e| e.2)
}

/// Language and country for a Windows language number.
pub(crate) fn language(lcid: u32) -> Option<(&'static str, &'static str)> {
    LCIDS.iter().find(|e| e.2 == lcid & 0xFFFF).map(|e| (e.0, e.1))
}
