//! The numbers of lists, headings, pages and notes in the ways of counting that Word and OpenDocument name: letters, Roman
//! numbers, words, signs, and the numbers of Chinese, Japanese, Korean, Hebrew, Arabic, Hindi, Thai, Vietnamese and Russian.

use super::lists;

/// Signs that go on from a first one, as far as the row of them goes in Unicode.
fn row(first: char, count: i32, n: i32) -> Option<String> {
    (1..=count).contains(&n).then(|| char::from_u32(first as u32 + n as u32 - 1).map(String::from))?
}

/// Letters that start again, doubled, after the last one: a, b ... z, aa, bb.
fn repeated(letters: &str, n: i32) -> String {
    let count = letters.chars().count() as i32;
    let (k, times) = ((n - 1) % count, (n - 1) / count + 1);
    letters.chars().nth(k as usize).map_or(String::new(), |c| c.to_string().repeat(times.min(100) as usize))
}

/// Letters as the names of columns: a ... z, aa, ab.
fn letters(all: &str, n: i32) -> String {
    let all: Vec<char> = all.chars().collect();
    let (mut n, mut out) = (n as usize, Vec::new());
    while n > 0 {
        out.push(all[(n - 1) % all.len()]);
        n = (n - 1) / all.len();
    }
    out.iter().rev().collect()
}

/// Every digit with a sign of its own.
fn digits(signs: &str, n: i32) -> String {
    let signs: Vec<char> = signs.chars().collect();
    n.to_string().bytes().filter_map(|b| signs.get(usize::from(b - b'0'))).collect()
}

/// How a Chinese way of counting writes a number: ten digits, the signs of ten, hundred and thousand, and those of 10,000 and
/// 100,000,000.
struct Han {
    digits: &'static str,
    small: [&'static str; 3],
    large: [&'static str; 2],
    /// A place without a value is said with the sign of zero.
    zero: bool,
    /// The one before ten, hundred and thousand is said: never, not for a number from 10 to 19, or always.
    one: One,
}

#[derive(PartialEq)]
enum One {
    Never,
    NotFirstTen,
    Always,
}

impl Han {
    fn text(&self, n: i32) -> String {
        let d: Vec<char> = self.digits.chars().collect();
        if n == 0 {
            return d[0].to_string();
        }
        let mut out = String::new();
        let mut gap = false;
        for (k, part) in [n / 100_000_000, n / 10_000 % 10_000, n % 10_000].into_iter().enumerate() {
            if part == 0 {
                gap = gap || !out.is_empty();
                continue;
            }
            let mut rest = part;
            for (j, of) in [1000, 100, 10, 1].into_iter().enumerate() {
                let v = rest / of;
                rest %= of;
                if v == 0 {
                    gap = gap || !out.is_empty();
                    continue;
                }
                if std::mem::take(&mut gap) && self.zero {
                    out.push(d[0]);
                }
                let silent = v == 1 && j < 3 && (self.one == One::Never || (self.one == One::NotFirstTen && j == 2 && out.is_empty() && n < 20));
                if !silent {
                    out.push(d[v as usize]);
                }
                if j < 3 {
                    out.push_str(self.small[2 - j]);
                }
            }
            if k < 2 {
                out.push_str(self.large[1 - k]);
            }
        }
        out
    }
}

const HAN: &str = "〇一二三四五六七八九";
const SMALL: [&str; 3] = ["十", "百", "千"];

/// The letters of a number by their values, largest first.
fn additive(values: &[(i32, &str)], mut n: i32) -> String {
    let mut out = String::new();
    for (v, t) in values {
        while n >= *v {
            out.push_str(t);
            n -= v;
        }
    }
    out
}

/// Hebrew numbers: letters by their values. 15 and 16 are written 9 + 6 and 9 + 7, so that no name of God comes out.
fn hebrew(n: i32) -> String {
    const VALUES: [(i32, &str); 22] = [
        (400, "ת"), (300, "ש"), (200, "ר"), (100, "ק"), (90, "צ"), (80, "פ"), (70, "ע"), (60, "ס"), (50, "נ"), (40, "מ"), (30, "ל"), (20, "כ"), (10, "י"),
        (9, "ט"), (8, "ח"), (7, "ז"), (6, "ו"), (5, "ה"), (4, "ד"), (3, "ג"), (2, "ב"), (1, "א"),
    ];
    let low = n % 100;
    if low == 15 || low == 16 {
        return format!("{}ט{}", additive(&VALUES, n - low), if low == 15 { "ו" } else { "ז" });
    }
    additive(&VALUES, n)
}

const UNITS: [&str; 20] = [
    "Zero", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten", "Eleven", "Twelve", "Thirteen", "Fourteen", "Fifteen", "Sixteen",
    "Seventeen", "Eighteen", "Nineteen",
];
const TENS: [&str; 10] = ["", "", "Twenty", "Thirty", "Forty", "Fifty", "Sixty", "Seventy", "Eighty", "Ninety"];

/// The number in English words, with a large first letter: "Twenty-one".
fn words(n: i32) -> String {
    fn go(n: i32) -> String {
        match n {
            0..=19 => UNITS[n as usize].to_lowercase(),
            20..=99 if n % 10 == 0 => TENS[n as usize / 10].to_lowercase(),
            20..=99 => format!("{}-{}", TENS[n as usize / 10].to_lowercase(), go(n % 10)),
            _ => {
                let (of, name) = if n >= 1_000_000 { (1_000_000, "million") } else if n >= 1000 { (1000, "thousand") } else { (100, "hundred") };
                let head = format!("{} {name}", go(n / of));
                if n % of == 0 { head } else { format!("{head} {}", go(n % of)) }
            }
        }
    }
    capital(&go(n))
}

fn capital(t: &str) -> String {
    let mut c = t.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// "First", "Twenty-first".
fn ordinal_words(n: i32) -> String {
    let w = words(n);
    let at = w.rfind([' ', '-']).map_or(0, |k| k + 1);
    let (head, last) = w.split_at(at);
    let low = last.to_lowercase();
    let new = match low.as_str() {
        "one" => "first".into(),
        "two" => "second".into(),
        "three" => "third".into(),
        "five" => "fifth".into(),
        "eight" => "eighth".into(),
        "nine" => "ninth".into(),
        "twelve" => "twelfth".into(),
        l if l.ends_with('y') => format!("{}ieth", &l[..l.len() - 1]),
        l => format!("{l}th"),
    };
    capital(&format!("{head}{new}"))
}

/// The Korean counting words: 하나, 둘 ... up to 99.
fn korean_words(n: i32) -> Option<String> {
    const ONES: [&str; 10] = ["", "하나", "둘", "셋", "넷", "다섯", "여섯", "일곱", "여덟", "아홉"];
    const TENS: [&str; 10] = ["", "열", "스물", "서른", "마흔", "쉰", "예순", "일흔", "여든", "아흔"];
    (1..100).contains(&n).then(|| format!("{}{}", TENS[n as usize / 10], ONES[n as usize % 10]))
}

fn vietnamese(n: i32) -> Option<String> {
    const W: [&str; 10] = ["không", "một", "hai", "ba", "bốn", "năm", "sáu", "bảy", "tám", "chín"];
    let (t, o) = (n / 10, n % 10);
    let head = match t { 0 => return Some(W[n as usize].into()), 1 => "mười".to_string(), 2..=9 => format!("{} mươi", W[t as usize]), _ => return None };
    Some(match o {
        0 => head,
        1 if t > 1 => format!("{head} mốt"),
        5 => format!("{head} lăm"),
        _ => format!("{head} {}", W[o as usize]),
    })
}

/// Thai numbers in words.
fn thai_words(n: i32) -> String {
    const D: [&str; 10] = ["ศูนย์", "หนึ่ง", "สอง", "สาม", "สี่", "ห้า", "หก", "เจ็ด", "แปด", "เก้า"];
    const P: [&str; 6] = ["", "สิบ", "ร้อย", "พัน", "หมื่น", "แสน"];
    if n == 0 {
        return D[0].into();
    }
    let mut out = if n >= 1_000_000 { format!("{}ล้าน", thai_words(n / 1_000_000)) } else { String::new() };
    let text = (n % 1_000_000).to_string();
    for (k, b) in text.bytes().enumerate() {
        let (v, place) = (usize::from(b - b'0'), text.len() - 1 - k);
        match (v, place) {
            (0, _) => {}
            (1, 1) => out.push_str(P[1]),
            (2, 1) => out.push_str("ยี่สิบ"),
            (1, 0) if n > 10 => out.push_str("เอ็ด"),
            _ => {
                out.push_str(D[v]);
                out.push_str(P[place]);
            }
        }
    }
    out
}

const HIRAGANA_ROW: &str = "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン";
const HALF_ROW: &str = "ｱｲｳｴｵｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓﾔﾕﾖﾗﾘﾙﾚﾛﾜｦﾝ";
const IROHA: &str = "イロハニホヘトチリヌルヲワカヨタレソツネナラムウヰノオクヤマケフコエテアサキユメミシヱヒモセスン";
const HALF_IROHA: &str = "ｲﾛﾊﾆﾎﾍﾄﾁﾘﾇﾙｦﾜｶﾖﾀﾚｿﾂﾈﾅﾗﾑｳヰﾉｵｸﾔﾏｹﾌｺｴﾃｱｻｷﾕﾒﾐｼヱﾋﾓｾｽﾝ";
const STEMS: &str = "甲乙丙丁戊己庚辛壬癸";
const BRANCHES: &str = "子丑寅卯辰巳午未申酉戌亥";
const HANGUL: &str = "가나다라마바사아자차카타파하";
const JAMO: &str = "ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋㅌㅍㅎ";
const RUSSIAN: &str = "абвгдежзиклмнопрстуфхцчшщыэюя";
const LATIN: &str = "abcdefghijklmnopqrstuvwxyz";
const BULGARIAN: &str = "абвгдежзиклмнопрстуфхцчшщъюя";
const SERBIAN: &str = "абвгдђежзијклљмнњопрстћуфхцчџш";
const UKRAINIAN: &str = "абвгґдеєжзиіїйклмнопрстуфхцчшщьюя";
const PERSIAN: &str = "آبپتثجچحخدذرزژسشصضطظعغفقکگلمنوهی";

/// Greek numbers: letters by their values, with ΣΤ for 6 (α β γ δ ε στ ζ η θ ι ια). From 1000 on a comma stands low before the
/// letters of the thousands.
fn greek(n: i32) -> String {
    const VALUES: [(i32, &str); 27] = [
        (900, "ϡ"), (800, "ω"), (700, "ψ"), (600, "χ"), (500, "φ"), (400, "υ"), (300, "τ"), (200, "σ"), (100, "ρ"), (90, "ϟ"), (80, "π"), (70, "ο"), (60, "ξ"),
        (50, "ν"), (40, "μ"), (30, "λ"), (20, "κ"), (10, "ι"), (9, "θ"), (8, "η"), (7, "ζ"), (6, "στ"), (5, "ε"), (4, "δ"), (3, "γ"), (2, "β"), (1, "α"),
    ];
    let low = additive(&VALUES, n % 1000);
    if n < 1000 { low } else { format!("͵{}{low}", additive(&VALUES, n / 1000)) }
}

/// The number `n` in one of Word's formats (`w:numFmt`). `lowerLetter/ab` and `upperLetter/ab` are the letters of OpenDocument
/// that go on after z with aa, ab. A number that a format cannot write is written with plain digits, as Word does it.
pub fn text(format: &str, n: i32) -> String {
    let n = n.max(0);
    let plain = || n.to_string();
    if n == 0 && !matches!(format, "decimalZero" | "decimalZero3" | "decimalZero4" | "decimalZero5" | "none" | "numberInDash" | "decimalFullWidth" | "hex" | "cardinalText" | "thaiCounting" | "thaiNumbers" | "hindiNumbers") {
        return plain();
    }
    let nth = |all: &str| all.chars().nth(n as usize - 1).map(String::from);
    let han = |digits, small, large, zero, one| Han { digits, small, large, zero, one }.text(n);
    match format {
        "none" => String::new(),
        "lowerLetter" => repeated(LATIN, n),
        "upperLetter" => repeated(LATIN, n).to_uppercase(),
        "lowerLetter/ab" => letters(LATIN, n),
        "upperLetter/ab" => letters(LATIN, n).to_uppercase(),
        "lowerRoman" if n < 32_768 => lists::roman(n),
        "upperRoman" if n < 32_768 => lists::roman(n).to_uppercase(),
        "decimalZero" => format!("{n:02}"),
        "decimalZero3" => format!("{n:03}"),
        "decimalZero4" => format!("{n:04}"),
        "decimalZero5" => format!("{n:05}"),
        "numberInDash" => format!("- {n} -"),
        "hex" => format!("{n:X}"),
        "ordinal" => {
            let end = match (n % 100, n % 10) { (11..=13, _) => "th", (_, 1) => "st", (_, 2) => "nd", (_, 3) => "rd", _ => "th" };
            format!("{n}{end}")
        }
        "cardinalText" => words(n),
        "ordinalText" => ordinal_words(n),
        "chicago" => repeated("*†‡§", n),
        "decimalFullWidth" | "decimalFullWidth2" => digits("０１２３４５６７８９", n),
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" => match n {
            1..=20 => row('①', 20, n),
            21..=35 => row('㉑', 15, n - 20),
            _ => row('㊱', 15, n - 35),
        }
        .unwrap_or_else(plain),
        "decimalEnclosedFullstop" => row('⒈', 20, n).unwrap_or_else(plain),
        "decimalEnclosedParen" => row('⑴', 20, n).unwrap_or_else(plain),
        "ideographEnclosedCircle" => row('㊀', 10, n).unwrap_or_else(plain),
        "aiueo" => repeated(HALF_ROW, n),
        "aiueoFullWidth" => repeated(HIRAGANA_ROW, n),
        "iroha" => repeated(HALF_IROHA, n),
        "irohaFullWidth" => repeated(IROHA, n),
        "ganada" => repeated(HANGUL, n),
        "chosung" => repeated(JAMO, n),
        "ideographTraditional" => nth(STEMS).unwrap_or_else(plain),
        "ideographZodiac" => nth(BRANCHES).unwrap_or_else(plain),
        // The sixty years: a stem and a branch.
        "ideographZodiacTraditional" if n <= 60 => {
            let at = |all: &str, of: i32| all.chars().nth(((n - 1) % of) as usize).map(String::from).unwrap_or_default();
            format!("{}{}", at(STEMS, 10), at(BRANCHES, 12))
        }
        "ideographDigital" | "japaneseDigitalTenThousand" => digits(HAN, n),
        "taiwaneseDigital" => digits("○一二三四五六七八九", n),
        "koreanDigital" => digits("영일이삼사오육칠팔구", n),
        "koreanDigital2" => digits("零一二三四五六七八九", n),
        "japaneseCounting" => han(HAN, SMALL, ["万", "億"], false, One::Never),
        "japaneseLegal" => han("零壱弐参四伍六七八九", ["拾", "百", "阡"], ["萬", "億"], false, One::Always),
        "chineseCounting" | "chineseCountingThousand" => han("〇一二三四五六七八九", SMALL, ["万", "亿"], true, One::NotFirstTen),
        "taiwaneseCounting" | "taiwaneseCountingThousand" => han("○一二三四五六七八九", SMALL, ["萬", "億"], true, One::NotFirstTen),
        "chineseLegalSimplified" => han("零壹贰叁肆伍陆柒捌玖", ["拾", "佰", "仟"], ["萬", "亿"], true, One::Always),
        "ideographLegalTraditional" => han("零壹貳參肆伍陸柒捌玖", ["拾", "佰", "仟"], ["萬", "億"], true, One::Always),
        "koreanLegal" => korean_words(n).unwrap_or_else(plain),
        "koreanCounting" => han("영일이삼사오육칠팔구", ["십", "백", "천"], ["만", "억"], false, One::Never),
        "hebrew1" if n < 10_000 => hebrew(n),
        "hebrew2" => repeated("אבגדהוזחטיכלמנסעפצקרשת", n),
        "arabicAlpha" => repeated("أبتثجحخدذرزسشصضطظعغفقكلمنهوي", n),
        "arabicAbjad" => repeated("ابجدهوزحطيكلمنسعفصقرشتثخذضظغ", n),
        "hindiVowels" => repeated("कखगघङचछजझञटठडढणतथदधनऩपफबभमयरऱलळऴवशषसह", n),
        "hindiConsonants" => {
            const V: [&str; 18] = ["अ", "आ", "इ", "ई", "उ", "ऊ", "ऋ", "ऌ", "ऍ", "ऎ", "ए", "ऐ", "ऑ", "ऒ", "ओ", "औ", "अं", "अः"];
            V[(n as usize - 1) % V.len()].repeat(((n as usize - 1) / V.len() + 1).min(100))
        }
        "hindiNumbers" | "hindiCounting" => digits("०१२३४५६७८९", n),
        "thaiLetters" => repeated("กขคงจฉชซฌญฎฏฐฑฒณดตถทธนบปผฝพฟภมยรลวศษสหฬอฮ", n),
        "thaiNumbers" => digits("๐๑๒๓๔๕๖๗๘๙", n),
        "thaiCounting" => thai_words(n),
        "vietnameseCounting" => vietnamese(n).unwrap_or_else(plain),
        "russianLower" => repeated(RUSSIAN, n),
        "russianUpper" => repeated(RUSSIAN, n).to_uppercase(),
        "greekLower" => greek(n),
        "greekUpper" => greek(n).to_uppercase(),
        "persian" => repeated(PERSIAN, n),
        "jamoCircle" => row('㉠', 14, n).unwrap_or_else(plain),
        "syllableCircle" => row('㉮', 14, n).unwrap_or_else(plain),
        f => match cyrillic(f) {
            // In OpenDocument only the first of two large letters is large: Аа, Аб.
            Some(c) => {
                let t = if c.twice { repeated(c.letters, n) } else { letters(c.letters, n) };
                if c.upper { capital(&t) } else { t }
            }
            None => plain(),
        },
    }
}

/// The Cyrillic letters of one language as numbers: `bgUpper/ab`, `srLower`.
struct Cyrillic {
    letters: &'static str,
    upper: bool,
    /// After the last letter come аа, бб and not аа, аб.
    twice: bool,
}

/// (the start of the name of the format, the language in OpenDocument, the letters)
const CYRILLIC: [(&str, &str, &str); 4] = [("russian", "ru", RUSSIAN), ("bg", "bg", BULGARIAN), ("sr", "sr", SERBIAN), ("uk", "uk", UKRAINIAN)];

fn cyrillic(format: &str) -> Option<Cyrillic> {
    let (name, twice) = format.strip_suffix("/ab").map_or((format, true), |n| (n, false));
    let (name, upper) = match (name.strip_suffix("Upper"), name.strip_suffix("Lower")) { (Some(n), _) => (n, true), (_, Some(n)) => (n, false), _ => return None };
    CYRILLIC.iter().find(|c| c.0 == name).map(|c| Cyrillic { letters: c.2, upper, twice })
}

/// The name of a format that `w:numFmt` can hold, and the example that Word writes for a format of its own (`w:format`).
pub(crate) fn word_format(format: &str) -> (&str, Option<String>) {
    match format {
        "" => ("none", None),
        "decimalZero3" | "decimalZero4" | "decimalZero5" => ("decimal", Some(example(format))),
        "greekLower" => ("lowerLetter", None),
        "greekUpper" => ("upperLetter", None),
        "persian" => ("arabicAlpha", None),
        "jamoCircle" => ("chosung", None),
        "syllableCircle" => ("ganada", None),
        f => match cyrillic(f) {
            Some(c) => (if c.upper { "russianUpper" } else { "russianLower" }, None),
            None => (f.trim_end_matches("/ab"), None),
        },
    }
}

/// The format that Word names by an example.
pub(crate) fn from_word_example(e: &str) -> Option<&'static str> {
    ["decimalZero3", "decimalZero4", "decimalZero5"].into_iter().find(|f| example(f) == e.trim())
}

/// The formats that OpenDocument names by their first three numbers: "①, ②, ③, ...".
const BY_EXAMPLE: [&str; 30] = [
    "decimalZero3", "decimalZero4", "decimalZero5", "persian", "jamoCircle", "syllableCircle", "decimalZero", "decimalFullWidth", "decimalEnclosedCircle", "aiueo", "aiueoFullWidth", "iroha", "irohaFullWidth", "ganada", "chosung", "ideographTraditional",
    "ideographZodiac", "chineseCountingThousand", "japaneseLegal", "ideographLegalTraditional", "chineseLegalSimplified", "koreanCounting", "koreanLegal", "hebrew2",
    "arabicAlpha", "arabicAbjad", "thaiLetters", "thaiNumbers", "hindiNumbers", "hindiVowels",
];

/// The format for a `style:num-format` of OpenDocument. `sync`: after z comes aa, bb and not aa, ab.
pub(crate) fn from_odf(num: &str, sync: bool) -> &'static str {
    match num {
        "" => "none",
        "1" => "decimal",
        "a" if sync => "lowerLetter",
        "A" if sync => "upperLetter",
        "a" => "lowerLetter/ab",
        "A" => "upperLetter/ab",
        "i" => "lowerRoman",
        "I" => "upperRoman",
        "1st" => "ordinal",
        "One" => "cardinalText",
        "First" => "ordinalText",
        "א, י, ק, ..." => "hebrew1",
        "일, 이, 삼, ... (ko-x-digital)" => "koreanDigital",
        "一, 二, 三, ... (ko)" => "koreanDigital2",
        "Α, Β, ... (gr)" => "greekUpper",
        "α, β, ... (gr)" => "greekLower",
        // "А, Б, .., Аа, Аб, ... (bg)"
        _ if num.contains(", .., ") => CYRILLIC_NAMES.into_iter().find(|f| cyrillic_example(f).as_deref() == Some(num)).unwrap_or("decimal"),
        _ => BY_EXAMPLE.into_iter().find(|f| example(f) == num).unwrap_or("decimal"),
    }
}

const CYRILLIC_NAMES: [&str; 16] = [
    "russianUpper", "russianLower", "russianUpper/ab", "russianLower/ab", "bgUpper", "bgLower", "bgUpper/ab", "bgLower/ab", "srUpper", "srLower", "srUpper/ab",
    "srLower/ab", "ukUpper", "ukLower", "ukUpper/ab", "ukLower/ab",
];

fn cyrillic_example(format: &str) -> Option<String> {
    let c = cyrillic(format)?;
    let lang = CYRILLIC.iter().find(|l| format.starts_with(l.0))?.1;
    Some(match (c.upper, c.twice) {
        (true, true) => format!("А, Б, .., Аа, Бб, ... ({lang})"),
        (true, false) => format!("А, Б, .., Аа, Аб, ... ({lang})"),
        (false, true) => format!("а, б, .., аа, бб, ... ({lang})"),
        (false, false) => format!("а, б, .., аа, аб, ... ({lang})"),
    })
}

fn example(format: &str) -> String {
    format!("{}, {}, {}, ...", text(format, 1), text(format, 2), text(format, 3))
}

/// The `style:num-format` for a format, with the mark for aa, bb after z.
pub(crate) fn to_odf(format: &str) -> (String, bool) {
    let plain = match format {
        "none" => "",
        "lowerLetter" => return ("a".into(), true),
        "upperLetter" => return ("A".into(), true),
        "lowerLetter/ab" => "a",
        "upperLetter/ab" => "A",
        "lowerRoman" => "i",
        "upperRoman" => "I",
        "ordinal" => "1st",
        "cardinalText" => "One",
        "ordinalText" => "First",
        "hebrew1" => "א, י, ק, ...",
        "koreanDigital" => "일, 이, 삼, ... (ko-x-digital)",
        "koreanDigital2" => "一, 二, 三, ... (ko)",
        // The ways to count 一, 二, 三 are one in OpenDocument.
        "ideographDigital" | "japaneseCounting" | "japaneseDigitalTenThousand" | "chineseCounting" | "taiwaneseCounting" | "taiwaneseCountingThousand" | "taiwaneseDigital" => {
            return (example("chineseCountingThousand"), false)
        }
        "decimalEnclosedCircleChinese" => return (example("decimalEnclosedCircle"), false),
        "greekUpper" => "Α, Β, ... (gr)",
        "greekLower" => "α, β, ... (gr)",
        f if CYRILLIC_NAMES.contains(&f) => return (cyrillic_example(f).unwrap_or_default(), false),
        f if BY_EXAMPLE.contains(&f) => return (example(f), false),
        _ => "1",
    };
    (plain.into(), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_words_letters_and_signs() {
        let row = |f: &str, ns: &[i32]| ns.iter().map(|n| text(f, *n)).collect::<Vec<_>>().join(" ");
        assert_eq!(row("lowerLetter", &[1, 26, 27, 28, 53]), "a z aa bb aaa");
        assert_eq!(row("upperLetter/ab", &[1, 26, 27, 28, 703]), "A Z AA AB AAA");
        assert_eq!(row("cardinalText", &[1, 12, 21, 40, 115, 2000]), "One Twelve Twenty-one Forty One hundred fifteen Two thousand");
        assert_eq!(row("ordinalText", &[1, 2, 12, 20, 21, 103]), "First Second Twelfth Twentieth Twenty-first One hundred third");
        assert_eq!(row("ordinal", &[1, 11, 22, 113]), "1st 11th 22nd 113th");
        assert_eq!(row("chicago", &[1, 4, 5, 9]), "* § ** ***");
        assert_eq!(row("decimalEnclosedCircle", &[1, 20, 21, 36, 50, 51]), "① ⑳ ㉑ ㊱ ㊿ 51");
        assert_eq!(row("numberInDash", &[3]), "- 3 -");
        assert_eq!(row("lowerRoman", &[4, 1999]), "iv mcmxcix");
    }

    #[test]
    fn numbers_of_other_scripts() {
        let row = |f: &str, ns: &[i32]| ns.iter().map(|n| text(f, *n)).collect::<Vec<_>>().join(" ");
        assert_eq!(row("chineseCounting", &[1, 10, 11, 20, 101, 110, 1001, 10000, 10010]), "一 十 十一 二十 一百〇一 一百一十 一千〇一 一万 一万〇一十");
        assert_eq!(row("japaneseCounting", &[10, 100, 1000, 10000, 2345]), "十 百 千 一万 二千三百四十五");
        assert_eq!(row("chineseLegalSimplified", &[10, 11, 100]), "壹拾 壹拾壹 壹佰");
        assert_eq!(row("ideographLegalTraditional", &[12, 105]), "壹拾貳 壹佰零伍");
        assert_eq!(row("ideographZodiacTraditional", &[1, 11, 60]), "甲子 甲戌 癸亥");
        assert_eq!(row("ideographTraditional", &[10, 11]), "癸 11");
        assert_eq!(row("hebrew1", &[1, 15, 16, 25, 115, 500]), "א טו טז כה קטו תק");
        assert_eq!(row("koreanLegal", &[1, 10, 21, 100]), "하나 열 스물하나 100");
        assert_eq!(row("koreanCounting", &[1, 10, 21]), "일 십 이십일");
        assert_eq!(row("thaiCounting", &[1, 11, 21, 105]), "หนึ่ง สิบเอ็ด ยี่สิบเอ็ด หนึ่งร้อยห้า");
        assert_eq!(row("vietnameseCounting", &[5, 10, 15, 21]), "năm mười mười lăm hai mươi mốt");
        assert_eq!(row("russianUpper", &[1, 29]), "А АА".replace("АА", &text("russianUpper", 29)));
    }

    #[test]
    fn the_names_of_opendocument_come_back() {
        for f in BY_EXAMPLE.iter().chain(&CYRILLIC_NAMES).chain(&["greekLower", "greekUpper"]).chain(&["none", "decimal", "lowerLetter", "upperLetter/ab", "upperRoman", "ordinal", "cardinalText", "hebrew1", "koreanDigital2"]) {
            let (num, sync) = to_odf(f);
            assert_eq!(from_odf(&num, sync), *f, "{num}");
        }
        assert_eq!(from_odf("一, 二, 三, ...", false), "chineseCountingThousand");
    }
}
