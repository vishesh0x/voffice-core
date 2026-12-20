//! Opening password-protected Office files (.docx, .xlsx, .pptx and their macro and template kinds).
//!
//! Word, Excel and PowerPoint (2010 and later) and LibreOffice save a protected file as an OLE2 compound file with two
//! streams: `EncryptionInfo` (how the key is made) and `EncryptedPackage` (the normal zip package, encrypted). This is
//! "Agile Encryption" in [MS-OFFCRYPTO] 2.3.4.10 to 2.3.4.15: the password is hashed with a salt many times
//! (100,000 times by default), the hash makes a key that decrypts the file's own secret key, and the secret key decrypts
//! the package in segments of 4096 bytes (AES in CBC mode).
//!
//! [`decrypt`] gives back the zip package, which the normal readers then open. The older "Standard Encryption" of Office
//! 2007 and the RC4 encryption of the binary formats (.doc, .xls, .ppt) are not supported: they get a message that says so.

use crate::legacy::Cfb;
use aes::cipher::{BlockModeDecrypt, KeyIvInit};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};

/// The message when a file needs a password and none was given.
pub const PASSWORD_NEEDED: &str = "This file is protected with a password";
/// The message when the password does not open the file.
pub const WRONG_PASSWORD: &str = "Incorrect password";
/// The message for a kind of encryption that Voffice cannot open.
pub const UNSUPPORTED: &str = "This file uses a kind of protection that Voffice cannot open";

/// The most times the password may be hashed: a hostile file with a huge spin count would hang the app.
const MAX_SPIN: u32 = 10_000_000;
/// The largest package to decrypt (the same as the other package limits).
const MAX_PACKAGE: u64 = 512 * 1024 * 1024;

/// True when `bytes` is an OLE2 file that holds an encrypted Office package.
pub fn is_encrypted_package(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
        && Cfb::new(bytes.to_vec()).ok().is_some_and(|c| c.open("EncryptionInfo").is_some() && c.open("EncryptedPackage").is_some())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    fn of(name: &str) -> Option<Hash> {
        Some(match name.to_ascii_uppercase().replace('-', "").as_str() {
            "SHA1" => Hash::Sha1,
            "SHA256" => Hash::Sha256,
            "SHA384" => Hash::Sha384,
            "SHA512" => Hash::Sha512,
            _ => return None,
        })
    }

    fn digest(self, parts: &[&[u8]]) -> Vec<u8> {
        fn run<D: Digest>(parts: &[&[u8]]) -> Vec<u8> {
            let mut d = D::new();
            for p in parts {
                d.update(p);
            }
            d.finalize().to_vec()
        }
        match self {
            Hash::Sha1 => run::<Sha1>(parts),
            Hash::Sha256 => run::<Sha256>(parts),
            Hash::Sha384 => run::<Sha384>(parts),
            Hash::Sha512 => run::<Sha512>(parts),
        }
    }
}

/// The parameters of one `keyData` or `p:encryptedKey` element.
#[derive(Debug, Default)]
struct Params {
    salt: Vec<u8>,
    block_size: usize,
    key_bits: usize,
    hash_size: usize,
    hash: Option<Hash>,
    spin: u32,
    verifier_input: Vec<u8>,
    verifier_hash: Vec<u8>,
    key_value: Vec<u8>,
    aes: bool,
    cbc: bool,
}

fn params(n: &crate::xml::Node) -> Params {
    let b64 = |k: &str| n.attr_local(k).and_then(crate::docs::html::base64_decode).unwrap_or_default();
    let num = |k: &str| n.attr_local(k).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
    Params {
        salt: b64("saltValue"),
        block_size: num("blockSize"),
        key_bits: num("keyBits"),
        hash_size: num("hashSize"),
        hash: n.attr_local("hashAlgorithm").and_then(Hash::of),
        spin: n.attr_local("spinCount").and_then(|v| v.trim().parse().ok()).unwrap_or(0),
        verifier_input: b64("encryptedVerifierHashInput"),
        verifier_hash: b64("encryptedVerifierHashValue"),
        key_value: b64("encryptedKeyValue"),
        aes: n.attr_local("cipherAlgorithm").is_some_and(|c| c.eq_ignore_ascii_case("AES")),
        cbc: n.attr_local("cipherChaining").is_some_and(|c| c.eq_ignore_ascii_case("ChainingModeCBC")),
    }
}

/// `data` decrypted with AES-CBC (no padding: the lengths are whole blocks), or None for a bad key, IV or length.
fn aes_cbc(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() % 16 != 0 || iv.len() < 16 {
        return None;
    }
    let iv = &iv[..16];
    let mut buf = data.to_vec();
    macro_rules! run {
        ($t:ty) => {{
            let d = cbc::Decryptor::<$t>::new_from_slices(key, iv).ok()?;
            d.decrypt_padded::<aes::cipher::block_padding::NoPadding>(&mut buf).ok()?;
        }};
    }
    match key.len() {
        16 => run!(aes::Aes128),
        24 => run!(aes::Aes192),
        32 => run!(aes::Aes256),
        _ => return None,
    }
    Some(buf)
}

/// `bytes` cut or padded (with 0x36) to `len`, as [MS-OFFCRYPTO] 2.3.4.11 asks.
fn fit(mut bytes: Vec<u8>, len: usize, pad: u8) -> Vec<u8> {
    bytes.resize(len, pad);
    bytes
}

const BLOCK_VERIFIER_INPUT: [u8; 8] = [0xfe, 0xa7, 0xd2, 0x76, 0x3b, 0x4b, 0x9e, 0x79];
const BLOCK_VERIFIER_HASH: [u8; 8] = [0xd7, 0xaa, 0x0f, 0x6d, 0x30, 0x61, 0x34, 0x4e];
const BLOCK_KEY: [u8; 8] = [0x14, 0x6e, 0x0b, 0xe7, 0xab, 0xac, 0xd0, 0xd6];

/// The decrypted package (a zip) of an encrypted Office file. Errors: [`PASSWORD_NEEDED`] when `password` is empty,
/// [`WRONG_PASSWORD`], [`UNSUPPORTED`], or a message for a damaged file.
pub fn decrypt(bytes: &[u8], password: &str) -> Result<Vec<u8>, String> {
    let cfb = Cfb::new(bytes.to_vec())?;
    let (Some(info), Some(pkg)) = (cfb.open("EncryptionInfo"), cfb.open("EncryptedPackage")) else {
        return Err("Not an encrypted Office file".into());
    };
    if password.is_empty() {
        return Err(PASSWORD_NEEDED.into());
    }
    let damaged = || "This protected file is damaged".to_string();
    if info.len() < 8 {
        return Err(damaged());
    }
    let (major, minor) = (u16::from_le_bytes([info[0], info[1]]), u16::from_le_bytes([info[2], info[3]]));
    if !(major == 4 && minor == 4) {
        // 3.2 / 4.2 Standard Encryption (Office 2007), 4.3 Extensible: not supported.
        return Err(UNSUPPORTED.into());
    }
    let doc = crate::xml::parse_lenient(&info[8..]).map_err(|_| damaged())?;
    let key_data = doc.all_local("keyData").first().map(|n| params(n)).ok_or_else(damaged)?;
    let enc = doc
        .all_local("encryptedKey")
        .into_iter()
        .map(params)
        .find(|p| !p.key_value.is_empty())
        // A file protected with a certificate only has no password key.
        .ok_or_else(|| UNSUPPORTED.to_string())?;
    let (Some(hash), Some(data_hash)) = (enc.hash, key_data.hash) else { return Err(UNSUPPORTED.into()) };
    if !enc.aes || !enc.cbc || !key_data.aes || !key_data.cbc || enc.spin > MAX_SPIN || enc.key_bits % 8 != 0 || enc.key_bits == 0 {
        return Err(UNSUPPORTED.into());
    }

    // The password hash: H0 = H(salt + password), then H(i + H) for each spin.
    let pw: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut h = hash.digest(&[&enc.salt, &pw]);
    for i in 0..enc.spin {
        h = hash.digest(&[&i.to_le_bytes(), &h]);
    }
    let key_len = enc.key_bits / 8;
    let key_for = |block: &[u8]| fit(hash.digest(&[&h, block]), key_len, 0x36);

    // The verifier: the decrypted input, hashed, must equal the decrypted hash.
    let input = aes_cbc(&key_for(&BLOCK_VERIFIER_INPUT), &enc.salt, &enc.verifier_input).ok_or_else(damaged)?;
    let expect = aes_cbc(&key_for(&BLOCK_VERIFIER_HASH), &enc.salt, &enc.verifier_hash).ok_or_else(damaged)?;
    let input = &input[..enc.salt.len().min(input.len())];
    let got = hash.digest(&[input]);
    let n = enc.hash_size.min(got.len()).min(expect.len());
    if n == 0 || got[..n] != expect[..n] {
        return Err(WRONG_PASSWORD.into());
    }
    let secret = aes_cbc(&key_for(&BLOCK_KEY), &enc.salt, &enc.key_value).ok_or_else(damaged)?;
    let secret = &secret[..key_len.min(secret.len())];

    // The package: its size, then segments of 4096 bytes, each with its own IV H(keyData salt + segment number).
    let size = u64::from_le_bytes(pkg.get(..8).ok_or_else(damaged)?.try_into().map_err(|_| damaged())?);
    if size > MAX_PACKAGE {
        return Err("The package is too large to open".into());
    }
    let block = key_data.block_size.clamp(16, 64);
    let mut out = Vec::with_capacity(size as usize);
    for (i, seg) in pkg[8..].chunks(4096).enumerate() {
        let iv = fit(data_hash.digest(&[&key_data.salt, &(i as u32).to_le_bytes()]), block, 0x36);
        // The last segment is padded to the block size in the file; a cut file can end in the middle of a block.
        let whole = seg.len() - seg.len() % 16;
        out.extend(aes_cbc(secret, &iv, &seg[..whole]).ok_or_else(damaged)?);
        if out.len() as u64 >= size {
            break;
        }
    }
    if (out.len() as u64) < size {
        return Err(damaged());
    }
    out.truncate(size as usize);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/encrypted/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_default()
    }
    const PW: &str = "Voffice-pässword 1";

    #[test]
    fn agile_files_open_with_their_password() {
        let docx = decrypt(&fixture("agile-report.docx"), PW).expect("docx");
        assert!(docx.starts_with(b"PK"));
        let doc = crate::doc::docx::read(&docx, false, true).expect("the decrypted package reads");
        assert!(!doc.paras.is_empty());
        let xlsx = decrypt(&fixture("agile-sales.xlsx"), PW).expect("xlsx");
        assert!(!crate::xlsx::read(&xlsx).expect("sheet").sheets.is_empty());
        let pptx = decrypt(&fixture("agile-launch.pptx"), PW).expect("pptx");
        assert!(!crate::slides::pptx::read(&pptx).expect("deck").slides.is_empty());
    }

    #[test]
    fn wrong_or_missing_password_is_said_plainly() {
        let f = fixture("agile-report.docx");
        assert!(is_encrypted_package(&f));
        assert_eq!(decrypt(&f, "wrong").unwrap_err(), WRONG_PASSWORD);
        assert_eq!(decrypt(&f, "").unwrap_err(), PASSWORD_NEEDED);
        assert_eq!(crate::error::kind_of(WRONG_PASSWORD), crate::error::ErrorKind::WrongPassword);
        assert_eq!(crate::error::kind_of(PASSWORD_NEEDED), crate::error::ErrorKind::PasswordRequired);
        assert_eq!(crate::error::kind_of(UNSUPPORTED), crate::error::ErrorKind::Unsupported);
    }

    #[test]
    fn damaged_and_other_files_never_panic() {
        assert!(decrypt(b"not an OLE file", "x").is_err());
        assert!(!is_encrypted_package(b"PK\x03\x04"));
        let mut f = fixture("agile-report.docx");
        f.truncate(f.len() / 2);
        assert!(decrypt(&f, PW).is_err());
    }
}
