//! Opening password-protected files of Office 97 to 2003 (.doc, .xls, .ppt).
//!
//! These files keep their form: only the bytes in the streams are changed with a stream cipher. Three kinds are in use
//! ([MS-OFFCRYPTO] 2.3.5 to 2.3.7): RC4 with a key from MD5 (Office 97 and 2000), RC4 with a key from SHA-1 (the
//! "CryptoAPI" kinds of Office XP and 2003), and a simple XOR with the password (Excel 5 and 95, and small files of later
//! versions). [`decrypt`] gives the same file back with plain streams, which the usual readers then open.

use crate::legacy::Cfb;
use crate::office_crypto::{PASSWORD_NEEDED, UNSUPPORTED, WRONG_PASSWORD};
use md5::Md5;
use sha1::{Digest, Sha1};

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|x| u16::from_le_bytes([x[0], x[1]]))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at.checked_add(4)?).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}

fn damaged() -> String {
    "This protected file is damaged".into()
}

/// The RC4 stream cipher.
struct Rc4 {
    s: [u8; 256],
    i: u8,
    j: u8,
}

impl Rc4 {
    fn new(key: &[u8]) -> Rc4 {
        let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
        let mut j = 0u8;
        for i in 0..256 {
            j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
            s.swap(i, usize::from(j));
        }
        Rc4 { s, i: 0, j: 0 }
    }

    fn next(&mut self) -> u8 {
        self.i = self.i.wrapping_add(1);
        self.j = self.j.wrapping_add(self.s[usize::from(self.i)]);
        self.s.swap(usize::from(self.i), usize::from(self.j));
        self.s[usize::from(self.s[usize::from(self.i)].wrapping_add(self.s[usize::from(self.j)]))]
    }

    fn run(&mut self, data: &mut [u8]) {
        data.iter_mut().for_each(|b| *b ^= self.next());
    }
}

/// What the key of each block is made from.
enum Secret {
    /// The first five bytes of a hash of the password and the salt.
    Md5([u8; 5]),
    /// The hash of the salt and the password, and the length of a key in bytes.
    Sha1([u8; 20], usize),
}

impl Secret {
    /// The secret that the header of an encryption and a password give; the header starts with its version.
    fn of(info: &[u8], password: &str) -> Result<Secret, String> {
        let (major, minor) = (u16_at(info, 0).ok_or_else(damaged)?, u16_at(info, 2).ok_or_else(damaged)?);
        let pw: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let part = |at: usize, len: usize| info.get(at..at.saturating_add(len)).ok_or_else(damaged);
        if (major, minor) == (1, 1) {
            let salt = part(4, 16)?;
            let first = Md5::digest(&pw);
            let mut mix = Vec::with_capacity(336);
            for _ in 0..16 {
                mix.extend_from_slice(&first[..5]);
                mix.extend_from_slice(salt);
            }
            let h = Md5::digest(&mix);
            let secret = Secret::Md5([h[0], h[1], h[2], h[3], h[4]]);
            let (mut test, mut hash) = (part(20, 16)?.to_vec(), part(36, 16)?.to_vec());
            let mut c = secret.cipher(0);
            c.run(&mut test);
            c.run(&mut hash);
            return if Md5::digest(&test)[..] == hash[..] { Ok(secret) } else { Err(WRONG_PASSWORD.into()) };
        }
        if !(matches!(major, 2..=4) && minor == 2) {
            return Err(UNSUPPORTED.into());
        }
        let size = u32_at(info, 8).ok_or_else(damaged)? as usize;
        let head = part(12, size)?;
        let (kind, bits) = (u32_at(head, 8).ok_or_else(damaged)?, u32_at(head, 16).ok_or_else(damaged)?);
        // RC4 only (0 says the usual one). The usual length of a key is 40 bits.
        if !matches!(kind, 0 | 0x6801) || bits > 128 || bits % 8 != 0 {
            return Err(UNSUPPORTED.into());
        }
        let at = 12 + size;
        if u32_at(info, at) != Some(16) {
            return Err(damaged());
        }
        let h = Sha1::new().chain_update(part(at + 4, 16)?).chain_update(&pw).finalize();
        let secret = Secret::Sha1(h.into(), if bits == 0 { 5 } else { bits as usize / 8 });
        let (mut test, mut hash) = (part(at + 20, 16)?.to_vec(), part(at + 40, 20)?.to_vec());
        let mut c = secret.cipher(0);
        c.run(&mut test);
        c.run(&mut hash);
        if Sha1::digest(&test)[..] == hash[..] { Ok(secret) } else { Err(WRONG_PASSWORD.into()) }
    }

    fn cipher(&self, block: u32) -> Rc4 {
        match self {
            Secret::Md5(h) => Rc4::new(&Md5::new().chain_update(h).chain_update(block.to_le_bytes()).finalize()),
            Secret::Sha1(h, len) => {
                let key = Sha1::new().chain_update(h).chain_update(block.to_le_bytes()).finalize();
                let mut key = key[..*len].to_vec();
                if *len == 5 {
                    key.resize(16, 0);
                }
                Rc4::new(&key)
            }
        }
    }

    /// Makes a stream plain that has a new key at each `block` bytes. `plain` says which bytes are plain already.
    fn stream(&self, data: &mut [u8], block: usize, plain: impl Fn(usize) -> bool) {
        for (n, part) in data.chunks_mut(block).enumerate() {
            let mut c = self.cipher(n as u32);
            for (i, b) in part.iter_mut().enumerate() {
                let k = c.next();
                if !plain(n * block + i) {
                    *b ^= k;
                }
            }
        }
    }
}

/// The 16 bytes that a file with the XOR kind is mixed with. `turn`: 2 for Excel, 7 for Word. None: another password.
fn xor_key(password: &str, turn: u32, key: u16, check: u16) -> Option<[u8; 16]> {
    let (bytes, _, _) = encoding_rs::WINDOWS_1252.encode(password);
    let pw = &bytes[..bytes.len().min(15)];
    let mut sum = 0u16;
    for (i, c) in pw.iter().enumerate() {
        let (c, n) = (u32::from(*c), (i as u32 + 1) % 15);
        sum ^= ((c << n | c >> (15 - n)) & 0x7FFF) as u16;
    }
    sum ^= pw.len() as u16 ^ 0xCE4B;
    let step = |v: u16| {
        let v = v.rotate_left(1);
        if v & 1 != 0 { v ^ 0x1020 } else { v }
    };
    let (mut base, mut end, mut own) = (0x8000u16, 0xFFFFu16, 0u16);
    for c in pw.iter().rev() {
        for bit in 0..8 {
            base = step(base);
            if bit < 7 && c >> bit & 1 != 0 {
                own ^= base;
            }
            end = step(end);
        }
    }
    if (own ^ end, sum) != (key, check) {
        return None;
    }
    const FILL: [u8; 16] = [0xBB, 0xFF, 0xFF, 0xBA, 0xFF, 0xFF, 0xB9, 0x80, 0x00, 0xBE, 0x0F, 0x00, 0xBF, 0x0F, 0x00, 0x00];
    Some(std::array::from_fn(|i| {
        let b = pw.get(i).copied().unwrap_or_else(|| FILL[i - pw.len()]);
        (b ^ key.to_le_bytes()[i & 1]).rotate_left(turn)
    }))
}

/// The records of a workbook that are never encrypted.
fn open_record(id: u16) -> bool {
    matches!(id, 0x0009 | 0x0209 | 0x0409 | 0x0809 | 0x002F | 0x00E1 | 0x0138 | 0x0194 | 0x0195 | 0x0196)
}

/// Where the record is that says how a workbook is protected, and its length.
fn workbook_lock(s: &[u8]) -> Option<(usize, usize)> {
    let mut at = 0;
    // It stands near the start of the first part, before any cell.
    for _ in 0..200 {
        let (id, len) = (u16_at(s, at)?, usize::from(u16_at(s, at + 2)?));
        match id {
            0x002F => return Some((at, len)),
            0x000A => return None,
            _ => at += 4 + len,
        }
    }
    None
}

fn workbook(s: &mut [u8], password: &str) -> Result<(), String> {
    let (lock, len) = workbook_lock(s).ok_or_else(damaged)?;
    let info = s.get(lock + 4..lock + 4 + len).ok_or_else(damaged)?.to_vec();
    // Excel 5 and 95 have the two numbers of the XOR kind alone.
    let xor = if len == 4 { Some(0) } else { (u16_at(&info, 0) == Some(0)).then_some(2) };
    let key = match xor {
        Some(at) => Err(xor_key(password, 2, u16_at(&info, at).ok_or_else(damaged)?, u16_at(&info, at + 2).ok_or_else(damaged)?).ok_or(WRONG_PASSWORD)?),
        None => Ok(Secret::of(&info[2..], password)?),
    };
    // Which bytes are plain: the head of each record, some whole records, and the place of a sheet.
    let mut plain = vec![false; s.len()];
    let mut at = 0;
    while let (Some(id), Some(len)) = (u16_at(s, at), u16_at(s, at + 2)) {
        let end = (at + 4 + usize::from(len)).min(s.len());
        let open = if open_record(id) { end } else if id == 0x0085 { (at + 8).min(end) } else { at + 4 };
        plain[at..open].fill(true);
        if let Err(key) = &key {
            for i in open..end {
                // The key starts at another byte in each record.
                s[i] = s[i].rotate_left(3) ^ key[(end + i - (at + 4)) % 16];
            }
        }
        at = end;
    }
    if let Ok(secret) = &key {
        secret.stream(s, 1024, |i| plain[i]);
    }
    // A record that no reader knows takes the place of the lock.
    s[lock..lock + 2].copy_from_slice(&0x0FFFu16.to_le_bytes());
    Ok(())
}

/// The bytes at the start of a Word document that are always plain.
const WORD_HEAD: usize = 68;

/// Which table stream a Word document has.
fn table_name(main: &[u8]) -> &'static str {
    if u16_at(main, 10).unwrap_or(0) & 0x0200 != 0 { "1Table" } else { "0Table" }
}

fn word(cfb: &Cfb, password: &str) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    let mut main = cfb.open("WordDocument").ok_or_else(damaged)?;
    let (flags, key) = (u16_at(&main, 10).ok_or_else(damaged)?, u32_at(&main, 14).ok_or_else(damaged)?);
    let name = table_name(&main);
    let (mut table, mut data) = (cfb.open(name).unwrap_or_default(), cfb.open("Data").unwrap_or_default());
    if flags & 0x8000 != 0 {
        let k = xor_key(password, 7, (key >> 16) as u16, key as u16).ok_or(WRONG_PASSWORD)?;
        for (s, from) in [(&mut main, WORD_HEAD), (&mut table, 0), (&mut data, 0)] {
            for (i, b) in s.iter_mut().enumerate().skip(from) {
                let c = *b ^ k[i % 16];
                if *b != 0 && c != 0 {
                    *b = c;
                }
            }
        }
    } else {
        let secret = Secret::of(&table, password)?;
        secret.stream(&mut main, 512, |i| i < WORD_HEAD);
        secret.stream(&mut table, 512, |i| i < key as usize);
        secret.stream(&mut data, 512, |_| false);
    }
    main[10..12].copy_from_slice(&(flags & !0x8100).to_le_bytes());
    main[14..18].fill(0);
    Ok(vec![("WordDocument", main), (name, table), ("Data", data)])
}

const SLIDES: &str = "PowerPoint Document";
const USER: &str = "Current User";
const SLIDES_LOCKED: u32 = 0xF3D1_C4DF;

fn slides(cfb: &Cfb, password: &str) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    let mut main = cfb.open(SLIDES).ok_or_else(damaged)?;
    let mut user = cfb.open(USER).ok_or_else(damaged)?;
    // Each save adds its objects and a list of where they are.
    let mut parts: Vec<(u32, usize)> = Vec::new();
    let mut lock = None;
    let mut at = u32_at(&user, 16).ok_or_else(damaged)? as usize;
    for _ in 0..1000 {
        if u16_at(&main, at + 2) != Some(0x0FF5) {
            break;
        }
        let long = u32_at(&main, at + 4).is_some_and(|n| n >= 32);
        lock = lock.or(u32_at(&main, at + 8 + 28).filter(|n| long && *n != 0));
        let list = u32_at(&main, at + 8 + 12).ok_or_else(damaged)? as usize;
        if u16_at(&main, list.saturating_add(2)) == Some(0x1772) {
            let end = list + 8 + u32_at(&main, list + 4).ok_or_else(damaged)? as usize;
            let mut p = list + 8;
            while p + 4 <= end {
                let head = u32_at(&main, p).ok_or_else(damaged)?;
                p += 4;
                for k in 0..head >> 20 {
                    parts.push(((head & 0xF_FFFF) + k, u32_at(&main, p).ok_or_else(damaged)? as usize));
                    p += 4;
                }
            }
        }
        let before = u32_at(&main, at + 8 + 8).unwrap_or(0) as usize;
        if before == 0 || before >= at {
            break;
        }
        at = before;
    }
    let lock = lock.ok_or(UNSUPPORTED)?;
    let place = parts.iter().find(|p| p.0 == lock).ok_or_else(damaged)?.1;
    if u16_at(&main, place + 2) != Some(0x2F14) {
        return Err(UNSUPPORTED.into());
    }
    let len = u32_at(&main, place + 4).ok_or_else(damaged)? as usize;
    let secret = Secret::of(main.get(place + 8..place.saturating_add(8 + len)).ok_or_else(damaged)?, password)?;
    parts.sort_unstable_by_key(|p| p.1);
    let mut done = 0;
    for (id, at) in parts.into_iter().filter(|p| p.0 != lock) {
        // One place, one time.
        if at < done {
            continue;
        }
        let mut c = secret.cipher(id);
        let Some(head) = main.get_mut(at..at.saturating_add(8)) else { continue };
        c.run(head);
        let len = u32_at(&main, at + 4).unwrap_or(0) as usize;
        let end = (at + 8).saturating_add(len).min(main.len());
        c.run(&mut main[at + 8..end]);
        done = end;
    }
    user[12..16].copy_from_slice(&0xE391_C05Fu32.to_le_bytes());
    let mut out = vec![(SLIDES, main), (USER, user)];
    if let Some(mut p) = cfb.open("Pictures") {
        pictures(&secret, &mut p);
        out.push(("Pictures", p));
    }
    Ok(out)
}

/// The pictures of a presentation: the cipher starts again at each part of a picture.
fn pictures(secret: &Secret, s: &mut [u8]) {
    let mut at = 0;
    while at + 8 <= s.len() {
        secret.cipher(0).run(&mut s[at..at + 8]);
        let (inst, kind) = (u16_at(s, at).unwrap_or(0) >> 4, u16_at(s, at + 2).unwrap_or(0));
        let end = (at + 8).saturating_add(u32_at(s, at + 4).unwrap_or(0) as usize).min(s.len());
        at += 8;
        if !(0xF018..=0xF117).contains(&kind) {
            return;
        }
        let two = matches!(inst, 0x217 | 0x3D5 | 0x46B | 0x543 | 0x6E1 | 0x6E3 | 0x6E5 | 0x7A9);
        let head = if matches!(kind, 0xF01A..=0xF01C) { 34 } else { 1 };
        for len in [16, if two { 16 } else { 0 }, head, usize::MAX] {
            let to = at.saturating_add(len).min(end);
            secret.cipher(0).run(&mut s[at..to]);
            at = to;
        }
    }
}

/// The kind of a protected file, and its container.
fn locked(bytes: &[u8]) -> Option<(&'static str, Cfb)> {
    if !bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return None;
    }
    let cfb = Cfb::new(bytes.to_vec()).ok()?;
    let kind = if cfb.has_own("WordDocument") {
        let main = cfb.open("WordDocument")?;
        // Word 97 and later; the versions before have another form.
        (u16_at(&main, 10)? & 0x0100 != 0 && u16_at(&main, 2)? >= 0xC0).then_some("WordDocument")
    } else if cfb.has_own(SLIDES) {
        (u32_at(&cfb.open(USER)?, 12)? == SLIDES_LOCKED).then_some(SLIDES)
    } else {
        ["Workbook", "Book"].into_iter().find(|n| cfb.has_own(n)).filter(|n| cfb.open(n).is_some_and(|s| workbook_lock(&s).is_some()))
    }?;
    Some((kind, cfb))
}

/// True for a .doc, .xls or .ppt file with a password.
pub fn is_encrypted(bytes: &[u8]) -> bool {
    locked(bytes).is_some()
}

/// The same file with plain streams. Errors: [`PASSWORD_NEEDED`] when `password` is empty, [`WRONG_PASSWORD`],
/// [`UNSUPPORTED`], or a message for a damaged file.
pub fn decrypt(bytes: &[u8], password: &str) -> Result<Vec<u8>, String> {
    let (kind, mut cfb) = locked(bytes).ok_or("Not a protected Office file")?;
    if password.is_empty() {
        return Err(PASSWORD_NEEDED.into());
    }
    let streams = match kind {
        "WordDocument" => word(&cfb, password)?,
        SLIDES => slides(&cfb, password)?,
        name => {
            let mut s = cfb.open(name).ok_or_else(damaged)?;
            workbook(&mut s, password)?;
            vec![(name, s)]
        }
    };
    for (name, s) in streams {
        cfb.put(name, &s);
    }
    Ok(cfb.into_bytes())
}
