//! Embedded fonts: reading the obfuscated fonts of word/fontTable.xml, and writing them back.
use super::*;

/// The most fonts kept from one file, and the largest size of one font.
pub(super) const FONTS_MAX: usize = 32;
pub(super) const FONT_BYTES_MAX: usize = 16 * 1024 * 1024;

/// The key of an obfuscated font (ECMA-376 part 2, 17.8.1): the 16 bytes of the font's GUID, last byte first.
pub(super) fn font_key(guid: &str) -> Option<[u8; 16]> {
    let hex: String = guid.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 32 {
        return None;
    }
    let mut k = [0u8; 16];
    for i in 0..16 {
        k[15 - i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(k)
}

/// Removes (or adds: the operation is its own inverse) the obfuscation of the first 32 bytes of a font.
pub(super) fn xor_font(data: &mut [u8], key: &[u8; 16]) {
    for (i, b) in data.iter_mut().take(32).enumerate() {
        *b ^= key[i % 16];
    }
}

/// True for bytes that start like a TrueType, OpenType or TrueType collection font.
pub(super) fn is_font(b: &[u8]) -> bool {
    b.len() > 12 && (b.starts_with(&[0, 1, 0, 0]) || b.starts_with(b"OTTO") || b.starts_with(b"true") || b.starts_with(b"ttcf"))
}

/// The fonts that word/fontTable.xml embeds. A font whose part is missing or is not a font is left out:
/// the text then shows in the fallback font for its family name.
pub(super) fn read_fonts(z: &HashMap<String, Vec<u8>>) -> Vec<DocFont> {
    let Some(table) = z.get("word/fontTable.xml").and_then(|b| parse_part(b).ok()) else { return Vec::new() };
    let rels: HashMap<String, String> = z
        .get("word/_rels/fontTable.xml.rels")
        .and_then(|b| parse_part(b).ok())
        .map(|r| r.all("Relationship").iter().filter_map(|n| Some((n.attr("Id")?.to_string(), n.attr("Target")?.to_string()))).collect())
        .unwrap_or_default();
    let mut out: Vec<DocFont> = Vec::new();
    for f in table.all("w:font") {
        let Some(family) = f.attr("w:name").map(trim).filter(|n| !n.is_empty()) else { continue };
        for (tag, bold, italic) in [("w:embedRegular", false, false), ("w:embedBold", true, false), ("w:embedItalic", false, true), ("w:embedBoldItalic", true, true)] {
            let Some(e) = f.child(tag) else { continue };
            let Some(bytes) = e.attr("r:id").and_then(|id| rels.get(id)).and_then(|t| part_bytes(z, t)) else { continue };
            if bytes.len() > FONT_BYTES_MAX || out.len() >= FONTS_MAX {
                continue;
            }
            let mut data = bytes.to_vec();
            if !is_font(&data) {
                if let Some(k) = e.attr("w:fontKey").and_then(font_key) {
                    xor_font(&mut data, &k);
                }
            }
            if is_font(&data) {
                out.push(DocFont { family: family.to_string(), bold, italic, data });
            }
        }
    }
    out
}

/// A key for a font that the writer obfuscates: made from the font's bytes, so the same font gives the same file.
pub(super) fn font_guid(data: &[u8], n: usize) -> String {
    let mut h: [u64; 2] = [0xcbf2_9ce4_8422_2325, 0x8422_2325_cbf2_9ce4 ^ n as u64];
    for (i, b) in data.iter().enumerate() {
        let k = i & 1;
        h[k] = (h[k] ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    let x = format!("{:016X}{:016X}", h[0], h[1]);
    format!("{{{}-{}-{}-{}-{}}}", &x[0..8], &x[8..12], &x[12..16], &x[16..20], &x[20..32])
}

/// word/fontTable.xml, its relationships and the obfuscated font parts, for the fonts a document carries.
pub(super) fn fonts_parts(fonts: &[DocFont]) -> (String, String, Vec<(String, Vec<u8>)>) {
    let mut table = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:fonts xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">",
    );
    let mut rels = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
    let mut parts = Vec::new();
    let mut families: Vec<&str> = Vec::new();
    for f in fonts {
        if !families.contains(&f.family.as_str()) {
            families.push(&f.family);
        }
    }
    let mut n = 0;
    for fam in families {
        table.push_str(&format!("<w:font w:name=\"{}\">", esc(fam)));
        for (tag, bold, italic) in [("embedRegular", false, false), ("embedBold", true, false), ("embedItalic", false, true), ("embedBoldItalic", true, true)] {
            let Some(f) = fonts.iter().find(|f| f.family == fam && f.bold == bold && f.italic == italic) else { continue };
            n += 1;
            let guid = font_guid(&f.data, n);
            let mut data = f.data.clone();
            if let Some(k) = font_key(&guid) {
                xor_font(&mut data, &k);
            }
            table.push_str(&format!("<w:{tag} r:id=\"rIdFont{n}\" w:fontKey=\"{guid}\"/>"));
            rels.push_str(&format!(
                "<Relationship Id=\"rIdFont{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/font\" Target=\"fonts/font{n}.odttf\"/>"
            ));
            parts.push((format!("word/fonts/font{n}.odttf"), data));
        }
        table.push_str("</w:font>");
    }
    table.push_str("</w:fonts>");
    rels.push_str("</Relationships>");
    (table, rels, parts)
}
