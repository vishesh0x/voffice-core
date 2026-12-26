//! Letters of the symbol fonts of Windows (Symbol, Wingdings, Wingdings 2 and 3, Webdings, Zapf Dingbats) as the Unicode signs that they
//! show. A file has them as plain letters or as private-use characters (U+F0xx); without the font of Windows, a text with
//! them shows wrong letters or empty boxes.

/// Whether a font has signs in place of letters.
pub fn is_symbol_font(font: &str) -> bool {
    table(font).is_some()
}

/// The sign that `c` shows in `font`. None: the font is no symbol font, or the sign is not known.
pub fn sign(font: &str, c: char) -> Option<char> {
    let n = match c as u32 {
        n @ 0x20..=0xFF => n,
        n @ 0xF020..=0xF0FF => n - 0xF000,
        _ => return None,
    };
    let t = table(font)?;
    t.iter().find_map(|(from, signs)| signs.chars().nth(n.checked_sub(*from)? as usize)).filter(|c| *c != '\u{1}')
}

/// A text in a symbol font as it shows. A sign that is not known shows as a small square; a text in another font stays.
pub fn text(font: &str, s: &str) -> String {
    if !is_symbol_font(font) {
        return s.to_string();
    }
    s.chars()
        .map(|c| match sign(font, c) {
            Some(g) => g,
            None if matches!(c as u32, 0x21..=0xFF | 0xF020..=0xF0FF) => '▪',
            None => c,
        })
        .collect()
}

type Table = &'static [(u32, &'static str)];

fn table(font: &str) -> Option<Table> {
    Some(match font.trim().to_ascii_lowercase().as_str() {
        "symbol" | "symbol mt" | "symbolps" | "standard symbols ps" => SYMBOL,
        "wingdings" => WINGDINGS,
        "wingdings 2" => WINGDINGS2,
        "wingdings 3" => WINGDINGS3,
        "webdings" => WEBDINGS,
        "monotype sorts" | "zapf dingbats" | "zapfdingbats" | "itc zapf dingbats" => DINGBATS,
        _ => return None,
    })
}

// Each row: the first code, then the signs of that code and the ones after it. U+0001: not known.

const DINGBATS: Table = &[(0x21, "✁✂✃✄☎✆✇✈✉☛☞✌✍✎✏✐✑✒✓✔✕✖✗✘✙✚✛✜✝✞✟"), (0x40, "✠✡✢✣✤✥✦✧★✩✪✫✬✭✮✯✰✱✲✳✴✵✶✷✸✹✺✻✼✽✾✿❀❁❂❃❄❅❆❇❈❉❊❋●❍■❏❐❑❒▲▼◆❖◗❘❙❚❛❜❝❞"), (0xA1, "❡❢❣❤❥❦❧♣♦♥♠①②③④⑤⑥⑦⑧⑨⑩❶❷❸❹❺❻❼❽❾❿➀➁➂➃➄➅➆➇➈➉➊➋➌➍➎➏➐➑➒➓➔→↔↕➘➙➚➛➜➝➞➟➠➡➢➣➤➥➦➧➨➩➪➫➬➭➮➯"), (0xF1, "➱➲➳➴➵➶➷➸➹➺➻➼➽➾")];

const SYMBOL: Table = &[
    (0x20, " !∀#∃%&∋()∗+,−./0123456789:;<=>?"),
    (0x40, "≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_"),
    (0x60, "‾αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼"),
    (0xA0, "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…⏐⎯↵"),
    (0xC0, "ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓"),
    (0xE0, "◊⟨®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪\u{1}⟩∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭"),
];

const WINGDINGS: Table = &[
    (0x20, " ✏✂✁👓🔔📖🕯☎✆✉✉📪📫📬📭📁📂📄📄📑🗄⌛⌨🖱🖲💻💾💾💾✇✍"),
    (0x40, "✍✌👌👍👎☜☞☝☟✋☺😐☹💣☠⚐⚑✈☼💧❄✞✞✠✠✡☪☯ॐ☸♈♉"),
    (0x60, "♊♋♌♍♎♏♐♑♒♓&&●❍■□□❑❒⬧⧫◆❖◆⌧⍓⌘❀✿❝❞"),
    (0x80, "⓪①②③④⑤⑥⑦⑧⑨⑩⓿❶❷❸❹❺❻❼❽❾❿❧❧❧❧❧❧❧❧·•"),
    (0xA0, "▪○◯◯◉◎❍▪◻✦✦★✶✴✹✵⌖⌖◊⌑\u{1}✪✰🕐🕑🕒🕓🕔🕕🕖🕗🕘"),
    (0xC0, "🕙🕚🕛⮰⮱⮲⮳⮴⮵⮶⮷❧❧❧❧❧❧❧❧❧❧⌫⌦◄➢▲▼⬅➲⬆⬇←"),
    (0xE0, "→↑↓↖↗↙↘⬅➔⬆⬇↖↗↙↘⇦⇨⇧⇩⬄⇳⇖⇗⇙⇘▭▫✗✓☒☑"),
];

const WINGDINGS2: Table = &[
    (0x4F, "✗✓☒☑☒☒"),
    (0x69, "⓪①②③④⑤⑥⑦⑧⑨⑩⓿❶❷❸❹❺❻❼❽❾❿"),
    (0x95, "·•●●"),
    (0xA0, "▪■■□□"),
];

const WINGDINGS3: Table = &[(0x66, "←→↑↓↖↗↙↘↔↕▲▼△▽◀▶◁▷◣◢◤◥◂▸▴▾▾")];

const WEBDINGS: Table = &[(0x33, "◀▶▲▼⏪⏩⏮⏭⏸⏹⏺"), (0x61, "✔\u{1}□\u{1}\u{1}\u{1}■"), (0x6E, "●\u{1}\u{1}\u{1}✖")];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_of_symbol_fonts() {
        for (font, c, want) in [
            ("Monotype Sorts", 'l', '●'),
            ("Wingdings", '§', '▪'),
            ("Wingdings", '\u{F0A7}', '▪'),
            ("Wingdings", 'Ø', '➢'),
            ("Wingdings", 'ü', '✓'),
            ("Wingdings", 'v', '❖'),
            ("Wingdings", 'q', '❑'),
            ("Wingdings", 'l', '●'),
            ("Wingdings", 'n', '■'),
            ("Wingdings", 'à', '→'),
            ("Wingdings", 'þ', '☑'),
            ("wingdings 2", 'P', '✓'),
            ("Wingdings 2", '£', '□'),
            ("Wingdings 3", '}', '▸'),
            ("Symbol", '\u{F0B7}', '•'),
            ("Symbol", 'a', 'α'),
            ("Symbol", 'W', 'Ω'),
            ("Symbol", '¥', '∞'),
            ("Symbol", 'å', '∑'),
            ("Webdings", 'a', '✔'),
        ] {
            assert_eq!(sign(font, c), Some(want), "{font} {c}");
        }
        assert_eq!(sign("Arial", 'a'), None);
        assert_eq!(text("Arial", "§"), "§");
        assert_eq!(text("Symbol", "p r^2"), "π ρ⊥2");
        assert_eq!(text("Wingdings", "ü 日"), "✓ 日");
    }
}
