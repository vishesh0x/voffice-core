//! Opening password-protected Office files (.docx, .xlsx, .pptx and their macro and template kinds).
//!
//! Word, Excel and PowerPoint (2010 and later) and LibreOffice save a protected file as an OLE2 compound file with two
//! streams: `EncryptionInfo` (how the key is made) and `EncryptedPackage` (the normal zip package, encrypted). This is
//! "Agile Encryption" in [MS-OFFCRYPTO] 2.3.4.10 to 2.3.4.15: the password is hashed with a salt many times
//! (100,000 times by default), the hash makes a key that decrypts the file's own secret key, and the secret key decrypts
//! the package in segments of 4096 bytes (AES in CBC mode).
//!
//! [`decrypt`] gives back the zip package, which the normal readers then open. [`encrypt`] does the reverse for a save:
//! it protects a package with a password as Office 2010 and later do (SHA-512, AES-256, 100,000 hashes, with the data
//! integrity check). The "Standard Encryption" of Office 2007 (AES in ECB mode) opens too. The binary
//! formats (.doc, .xls, .ppt) are in [`crate::old_crypto`]. Extensible Encryption is not supported: it gets a message that
//! says so.

use crate::legacy::Cfb;
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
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

/// `data` encrypted with AES-CBC; `data` is padded with zeros to whole blocks first.
fn aes_cbc_encrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if iv.len() < 16 {
        return None;
    }
    let iv = &iv[..16];
    let mut buf = data.to_vec();
    buf.resize(data.len().div_ceil(16) * 16, 0);
    let n = buf.len();
    macro_rules! run {
        ($t:ty) => {{
            let e = cbc::Encryptor::<$t>::new_from_slices(key, iv).ok()?;
            e.encrypt_padded::<aes::cipher::block_padding::NoPadding>(&mut buf, n).ok()?;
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
    if matches!(major, 2..=4) && minor == 2 {
        return decrypt_standard(&info, &pkg, password);
    }
    if !(major == 4 && minor == 4) {
        // 4.3 Extensible Encryption: not supported.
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
    // Only AES key sizes: a hostile keyBits must not size an allocation before AES rejects it.
    // Salts are 16 bytes in real files; cap them so a huge saltValue cannot force large hashing.
    if !enc.aes || !enc.cbc || !key_data.aes || !key_data.cbc || enc.spin > MAX_SPIN
        || !matches!(enc.key_bits, 128 | 192 | 256) || !matches!(key_data.key_bits, 128 | 192 | 256)
        || enc.salt.is_empty() || enc.salt.len() > 64 || key_data.salt.is_empty() || key_data.salt.len() > 64
    {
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

/// `data` decrypted with AES in ECB mode (Standard Encryption has no IV), or None for a bad key or length.
fn aes_ecb(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    use aes::cipher::{Array, BlockCipherDecrypt, KeyInit};
    if data.len() % 16 != 0 {
        return None;
    }
    let mut out = data.to_vec();
    macro_rules! run {
        ($t:ty) => {{
            let c = <$t>::new_from_slice(key).ok()?;
            for chunk in out.chunks_exact_mut(16) {
                let block: &mut Array<u8, _> = chunk.try_into().ok()?;
                c.decrypt_block(block);
            }
        }};
    }
    match key.len() {
        16 => run!(aes::Aes128),
        24 => run!(aes::Aes192),
        32 => run!(aes::Aes256),
        _ => return None,
    }
    Some(out)
}

/// "Standard Encryption" of Office 2007 ([MS-OFFCRYPTO] 2.3.4.5 to 2.3.4.9): SHA-1 hashed 50,000 times, AES in ECB mode.
fn decrypt_standard(info: &[u8], pkg: &[u8], password: &str) -> Result<Vec<u8>, String> {
    let damaged = || "This protected file is damaged".to_string();
    let u32_at = |b: &[u8], at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
    let flags = u32_at(info, 4).ok_or_else(damaged)?;
    let header_size = u32_at(info, 8).ok_or_else(damaged)? as usize;
    let header = info.get(12..12 + header_size).ok_or_else(damaged)?;
    let (alg, alg_hash, key_bits) = (u32_at(header, 8).ok_or_else(damaged)?, u32_at(header, 12).ok_or_else(damaged)?, u32_at(header, 16).ok_or_else(damaged)?);
    // AES (fAES 0x20, with fCryptoAPI 0x04) and SHA-1 only; RC4 CryptoAPI and external keys are not supported.
    let aes = matches!(alg, 0x660E..=0x6610) || (alg == 0 && flags & 0x20 != 0);
    if !aes || flags & 0x10 != 0 || !(alg_hash == 0x8004 || alg_hash == 0) {
        return Err(UNSUPPORTED.into());
    }
    let key_len = match key_bits {
        0 | 128 => 16,
        192 => 24,
        256 => 32,
        _ => return Err(UNSUPPORTED.into()),
    };
    let v = info.get(12 + header_size..).ok_or_else(damaged)?;
    let salt_size = u32_at(v, 0).ok_or_else(damaged)? as usize;
    if salt_size != 16 {
        return Err(damaged());
    }
    let salt = v.get(4..20).ok_or_else(damaged)?;
    let enc_verifier = v.get(20..36).ok_or_else(damaged)?;
    let hash_size = u32_at(v, 36).ok_or_else(damaged)? as usize;
    let enc_hash = v.get(40..72).ok_or_else(damaged)?;

    let pw: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let sha1 = Hash::Sha1;
    let mut h = sha1.digest(&[salt, &pw]);
    for i in 0..50_000u32 {
        h = sha1.digest(&[&i.to_le_bytes(), &h]);
    }
    let h = sha1.digest(&[&h, &0u32.to_le_bytes()]);
    let derive = |pad: u8| {
        let mut buf = [pad; 64];
        for (b, x) in buf.iter_mut().zip(&h) {
            *b ^= x;
        }
        sha1.digest(&[&buf])
    };
    let mut x = derive(0x36);
    x.extend(derive(0x5c));
    let key = &x[..key_len];

    let verifier = aes_ecb(key, enc_verifier).ok_or_else(damaged)?;
    let expect = aes_ecb(key, enc_hash).ok_or_else(damaged)?;
    let n = hash_size.min(20);
    if n == 0 || sha1.digest(&[&verifier])[..n] != expect[..n] {
        return Err(WRONG_PASSWORD.into());
    }
    let size = u64::from_le_bytes(pkg.get(..8).ok_or_else(damaged)?.try_into().map_err(|_| damaged())?);
    if size > MAX_PACKAGE {
        return Err("The package is too large to open".into());
    }
    let body = &pkg[8..];
    let whole = body.len() - body.len() % 16;
    let mut out = aes_ecb(key, &body[..whole]).ok_or_else(damaged)?;
    if (out.len() as u64) < size {
        return Err(damaged());
    }
    out.truncate(size as usize);
    Ok(out)
}

const BLOCK_INTEGRITY_KEY: [u8; 8] = [0x5f, 0xb2, 0xad, 0x01, 0x0c, 0xb9, 0xe1, 0xf6];
const BLOCK_INTEGRITY_VALUE: [u8; 8] = [0xa0, 0x67, 0x7f, 0x02, 0xb2, 0x2c, 0x84, 0x33];
/// The hash count that Office 2010 and later write.
const SPIN: u32 = 100_000;

fn random(n: usize) -> Result<Vec<u8>, String> {
    use getrandom::rand_core::TryRng;
    let mut b = vec![0u8; n];
    getrandom::SysRng.try_fill_bytes(&mut b).map_err(|e| format!("No random numbers: {e}"))?;
    Ok(b)
}

/// HMAC with SHA-512 (RFC 2104; the block of SHA-512 is 128 bytes).
fn hmac_sha512(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut k = if key.len() > 128 { Sha512::digest(key).to_vec() } else { key.to_vec() };
    k.resize(128, 0);
    let inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let h = Hash::Sha512.digest(&[&inner, data]);
    Hash::Sha512.digest(&[&outer, &h])
}

/// `package` (a .docx, .xlsx or .pptx zip) protected with `password`, as Word, Excel and PowerPoint 2010 and later save
/// it: an OLE2 compound file with the `EncryptionInfo` and `EncryptedPackage` streams and the `\u{6}DataSpaces` storage.
/// Errors: [`PASSWORD_NEEDED`] for an empty password, or a message when the package is too large.
pub fn encrypt(package: &[u8], password: &str) -> Result<Vec<u8>, String> {
    if password.is_empty() {
        return Err(PASSWORD_NEEDED.into());
    }
    if package.len() as u64 > MAX_PACKAGE {
        return Err("The package is too large to protect".into());
    }
    let h = Hash::Sha512;
    let fail = || "The file could not be protected".to_string();
    let (key_salt, pw_salt, secret, verifier, hmac_key) = (random(16)?, random(16)?, random(32)?, random(16)?, random(64)?);

    // The key from the password, as in decrypt.
    let pw: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut ph = h.digest(&[&pw_salt, &pw]);
    for i in 0..SPIN {
        ph = h.digest(&[&i.to_le_bytes(), &ph]);
    }
    let key_for = |block: &[u8]| fit(h.digest(&[&ph, block]), 32, 0x36);
    let verifier_input = aes_cbc_encrypt(&key_for(&BLOCK_VERIFIER_INPUT), &pw_salt, &verifier).ok_or_else(fail)?;
    let verifier_hash = aes_cbc_encrypt(&key_for(&BLOCK_VERIFIER_HASH), &pw_salt, &h.digest(&[&verifier])).ok_or_else(fail)?;
    let key_value = aes_cbc_encrypt(&key_for(&BLOCK_KEY), &pw_salt, &secret).ok_or_else(fail)?;

    // The package: its size, then segments of 4096 bytes.
    let mut pkg = Vec::with_capacity(package.len() + 24);
    pkg.extend_from_slice(&(package.len() as u64).to_le_bytes());
    for (i, seg) in package.chunks(4096).enumerate() {
        let iv = fit(h.digest(&[&key_salt, &(i as u32).to_le_bytes()]), 16, 0x36);
        pkg.extend(aes_cbc_encrypt(&secret, &iv, seg).ok_or_else(fail)?);
    }

    // The data integrity check: an HMAC of the whole EncryptedPackage stream, with a key of its own.
    let iv_key = fit(h.digest(&[&key_salt, &BLOCK_INTEGRITY_KEY]), 16, 0x36);
    let iv_value = fit(h.digest(&[&key_salt, &BLOCK_INTEGRITY_VALUE]), 16, 0x36);
    let hmac_key_enc = aes_cbc_encrypt(&secret, &iv_key, &hmac_key).ok_or_else(fail)?;
    let hmac_value_enc = aes_cbc_encrypt(&secret, &iv_value, &hmac_sha512(&hmac_key, &pkg)).ok_or_else(fail)?;

    let b64 = crate::docs::html::base64_encode;
    let alg = r#"saltSize="16" blockSize="16" keyBits="256" hashSize="64" cipherAlgorithm="AES" cipherChaining="ChainingModeCBC" hashAlgorithm="SHA512""#;
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<encryption xmlns=\"http://schemas.microsoft.com/office/2006/encryption\" xmlns:p=\"http://schemas.microsoft.com/office/2006/keyEncryptor/password\" xmlns:c=\"http://schemas.microsoft.com/office/2006/keyEncryptor/certificate\"><keyData {alg} saltValue=\"{}\"/><dataIntegrity encryptedHmacKey=\"{}\" encryptedHmacValue=\"{}\"/><keyEncryptors><keyEncryptor uri=\"http://schemas.microsoft.com/office/2006/keyEncryptor/password\"><p:encryptedKey spinCount=\"{SPIN}\" {alg} saltValue=\"{}\" encryptedVerifierHashInput=\"{}\" encryptedVerifierHashValue=\"{}\" encryptedKeyValue=\"{}\"/></keyEncryptor></keyEncryptors></encryption>",
        b64(&key_salt),
        b64(&hmac_key_enc),
        b64(&hmac_value_enc),
        b64(&pw_salt),
        b64(&verifier_input),
        b64(&verifier_hash),
        b64(&key_value),
    );
    // Version 4.4, flags 0x40 (agile).
    let mut info = vec![4, 0, 4, 0, 0x40, 0, 0, 0];
    info.extend_from_slice(xml.as_bytes());

    let ds = "\u{6}DataSpaces";
    Ok(compound(&[
        (format!("{ds}/Version"), data_space_version()),
        (format!("{ds}/DataSpaceMap"), data_space_map()),
        (format!("{ds}/DataSpaceInfo/StrongEncryptionDataSpace"), data_space_definition()),
        (format!("{ds}/TransformInfo/StrongEncryptionTransform/\u{6}Primary"), transform_info()),
        ("EncryptionInfo".into(), info),
        ("EncryptedPackage".into(), pkg),
    ]))
}

/// A UNICODE-LP-P4 string of [MS-OFFCRYPTO]: its length in bytes, the UTF-16 text, padded to 4 bytes.
fn lp_p4(out: &mut Vec<u8>, s: &str) {
    let text: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(&text);
    out.resize(out.len().div_ceil(4) * 4, 0);
}

fn u32s(out: &mut Vec<u8>, v: &[u32]) {
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
}

fn data_space_version() -> Vec<u8> {
    let mut v = Vec::new();
    lp_p4(&mut v, "Microsoft.Container.DataSpaces");
    u32s(&mut v, &[1, 1, 1]);
    v
}

fn data_space_map() -> Vec<u8> {
    let mut entry = Vec::new();
    u32s(&mut entry, &[1, 0]);
    lp_p4(&mut entry, "EncryptedPackage");
    lp_p4(&mut entry, "StrongEncryptionDataSpace");
    let mut v = Vec::new();
    u32s(&mut v, &[8, 1, entry.len() as u32 + 4]);
    v.extend(entry);
    v
}

fn data_space_definition() -> Vec<u8> {
    let mut v = Vec::new();
    u32s(&mut v, &[8, 1]);
    lp_p4(&mut v, "StrongEncryptionTransform");
    v
}

fn transform_info() -> Vec<u8> {
    let mut id = Vec::new();
    lp_p4(&mut id, "{FF9A3F03-56EF-4613-BDD5-5A41C1D07246}");
    let mut v = Vec::new();
    u32s(&mut v, &[8 + id.len() as u32, 1]);
    v.extend(id);
    lp_p4(&mut v, "Microsoft.Container.EncryptionTransform");
    // Reader, updater and writer versions 1.0, then an empty encryption name, block size 0, cipher mode 0, reserved 4.
    u32s(&mut v, &[1, 1, 1, 0, 0, 0, 4]);
    v
}

const FREE: u32 = 0xFFFF_FFFF;
const END: u32 = 0xFFFF_FFFE;
const FAT_SECT: u32 = 0xFFFF_FFFD;
const DIF_SECT: u32 = 0xFFFF_FFFC;
const NONE: u32 = 0xFFFF_FFFF;

/// One directory entry of the compound file being written.
struct Dir {
    name: String,
    /// 1 storage, 2 stream, 5 root.
    kind: u8,
    children: Vec<usize>,
    data: Vec<u8>,
    start: u32,
    left: u32,
    right: u32,
    child: u32,
}

/// The order of names in a storage ([MS-CFB] 2.6.4): shorter first, then by upper-case UTF-16.
fn cfb_order(a: &str, b: &str) -> std::cmp::Ordering {
    let up = |s: &str| s.encode_utf16().map(|u| char::from_u32(u as u32).map_or(u, |c| c.to_uppercase().next().map_or(u, |c| c as u16))).collect::<Vec<u16>>();
    let (ua, ub) = (up(a), up(b));
    ua.len().cmp(&ub.len()).then(ua.cmp(&ub))
}

/// A version 3 compound file (512-byte sectors) with these streams; a path's parts are its storages. Streams below
/// 4096 bytes go in the mini stream, as the format asks.
pub(crate) fn compound(streams: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut dirs = vec![Dir { name: "Root Entry".into(), kind: 5, children: vec![], data: vec![], start: END, left: NONE, right: NONE, child: NONE }];
    for (path, data) in streams {
        let parts: Vec<&str> = path.split('/').collect();
        let mut at = 0;
        for (i, part) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            let found = dirs[at].children.iter().copied().find(|&c| dirs[c].name == *part);
            at = match found {
                Some(c) => c,
                None => {
                    let kind = if last { 2 } else { 1 };
                    let data = if last { data.clone() } else { vec![] };
                    dirs.push(Dir { name: (*part).into(), kind, children: vec![], data, start: END, left: NONE, right: NONE, child: NONE });
                    let id = dirs.len() - 1;
                    dirs[at].children.push(id);
                    id
                }
            };
        }
    }
    // Each storage's children as a balanced tree.
    fn tree(dirs: &mut [Dir], ids: &[usize]) -> u32 {
        if ids.is_empty() {
            return NONE;
        }
        let mid = ids.len() / 2;
        let (l, r) = (tree(dirs, &ids[..mid]), tree(dirs, &ids[mid + 1..]));
        dirs[ids[mid]].left = l;
        dirs[ids[mid]].right = r;
        ids[mid] as u32
    }
    for i in 0..dirs.len() {
        let mut kids = std::mem::take(&mut dirs[i].children);
        kids.sort_by(|&a, &b| cfb_order(&dirs[a].name, &dirs[b].name));
        dirs[i].child = tree(&mut dirs, &kids);
        dirs[i].children = kids;
    }

    // The mini stream and its FAT.
    let mut mini = Vec::new();
    let mut mini_fat: Vec<u32> = Vec::new();
    for d in dirs.iter_mut().filter(|d| d.kind == 2 && d.data.len() < 4096 && !d.data.is_empty()) {
        let first = (mini.len() / 64) as u32;
        let n = d.data.len().div_ceil(64);
        mini.extend_from_slice(&d.data);
        mini.resize(mini.len().div_ceil(64) * 64, 0);
        for k in 0..n {
            mini_fat.push(if k + 1 == n { END } else { first + k as u32 + 1 });
        }
        d.start = first;
    }
    let sectors = |len: usize| len.div_ceil(512);
    let big: Vec<usize> = (0..dirs.len()).filter(|&i| dirs[i].kind == 2 && dirs[i].data.len() >= 4096).collect();
    let mini_fat_bytes = mini_fat.len() * 4;
    let dir_bytes = dirs.len() * 128;
    let data_sectors = sectors(mini.len()) + big.iter().map(|&i| sectors(dirs[i].data.len())).sum::<usize>() + sectors(mini_fat_bytes) + sectors(dir_bytes);
    // FAT and DIFAT sectors count themselves too.
    let (mut fat_n, mut dif_n) = (1usize, 0usize);
    loop {
        let total = data_sectors + fat_n + dif_n;
        let f = total.div_ceil(128);
        let x = f.saturating_sub(109).div_ceil(127);
        if f == fat_n && x == dif_n {
            break;
        }
        (fat_n, dif_n) = (f, x);
    }

    let mut fat: Vec<u32> = Vec::new();
    let mut body: Vec<u8> = Vec::new();
    let put = |bytes: &[u8], fat: &mut Vec<u32>, body: &mut Vec<u8>| -> u32 {
        if bytes.is_empty() {
            return END;
        }
        let first = fat.len() as u32;
        let n = sectors(bytes.len());
        for k in 0..n {
            fat.push(if k + 1 == n { END } else { first + k as u32 + 1 });
        }
        body.extend_from_slice(bytes);
        body.resize(body.len().div_ceil(512) * 512, 0);
        first
    };
    dirs[0].start = put(&mini, &mut fat, &mut body);
    for &i in &big {
        let data = std::mem::take(&mut dirs[i].data);
        dirs[i].start = put(&data, &mut fat, &mut body);
        dirs[i].data = data;
    }
    let mf: Vec<u8> = mini_fat.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mini_fat_start = put(&mf, &mut fat, &mut body);
    let mut dir_bytes = Vec::with_capacity(dirs.len() * 128);
    for (i, d) in dirs.iter().enumerate() {
        let mut e = [0u8; 128];
        let name: Vec<u16> = d.name.encode_utf16().take(31).collect();
        for (k, u) in name.iter().enumerate() {
            e[k * 2..k * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        e[64..66].copy_from_slice(&(((name.len() + 1) * 2) as u16).to_le_bytes());
        e[66] = d.kind;
        e[67] = 1; // black
        e[68..72].copy_from_slice(&d.left.to_le_bytes());
        e[72..76].copy_from_slice(&d.right.to_le_bytes());
        e[76..80].copy_from_slice(&d.child.to_le_bytes());
        let size = if i == 0 { mini.len() } else { d.data.len() } as u64;
        let start = if d.kind == 1 { 0 } else { d.start };
        e[116..120].copy_from_slice(&start.to_le_bytes());
        e[120..128].copy_from_slice(&size.to_le_bytes());
        dir_bytes.extend_from_slice(&e);
    }
    let dir_start = put(&dir_bytes, &mut fat, &mut body);
    let fat_start = fat.len() as u32;
    fat.extend(std::iter::repeat_n(FAT_SECT, fat_n));
    let dif_start = fat.len() as u32;
    fat.extend(std::iter::repeat_n(DIF_SECT, dif_n));
    fat.resize(fat_n * 128, FREE);
    let fat_ids: Vec<u32> = (0..fat_n as u32).map(|k| fat_start + k).collect();
    for x in &fat {
        body.extend_from_slice(&x.to_le_bytes());
    }
    // DIFAT sectors: 127 FAT sector numbers each, then the next DIFAT sector.
    for k in 0..dif_n {
        let mut s: Vec<u32> = fat_ids.iter().skip(109 + k * 127).take(127).copied().collect();
        s.resize(127, FREE);
        s.push(if k + 1 == dif_n { END } else { dif_start + k as u32 + 1 });
        for x in s {
            body.extend_from_slice(&x.to_le_bytes());
        }
    }

    let mut out = Vec::with_capacity(512 + body.len());
    out.extend_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&[0x3E, 0, 3, 0, 0xFE, 0xFF, 9, 0, 6, 0]);
    out.extend_from_slice(&[0; 6]);
    let mini_fat_n = sectors(mini_fat_bytes) as u32;
    let head = [0, fat_n as u32, dir_start, 0, 4096, if mini_fat_n == 0 { END } else { mini_fat_start }, mini_fat_n, if dif_n == 0 { END } else { dif_start }, dif_n as u32];
    for x in head {
        out.extend_from_slice(&x.to_le_bytes());
    }
    for k in 0..109 {
        out.extend_from_slice(&fat_ids.get(k).copied().unwrap_or(FREE).to_le_bytes());
    }
    out.extend_from_slice(&body);
    out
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
    fn agile_key_bits_must_be_an_aes_size() {
        // 512 bits is not an AES key size: refuse before any key-sized allocation.
        let mut f = fixture("agile-report.docx");
        let needle = b"keyBits=\"256\"";
        let mut replaced = 0;
        for i in 0..f.len().saturating_sub(needle.len()) {
            if &f[i..i + needle.len()] == needle {
                f[i + 9..i + 12].copy_from_slice(b"512");
                replaced += 1;
            }
        }
        assert!(replaced > 0, "the fixture names its key size");
        assert_eq!(decrypt(&f, PW).unwrap_err(), UNSUPPORTED);
    }

    #[test]
    fn damaged_and_other_files_never_panic() {
        assert!(decrypt(b"not an OLE file", "x").is_err());
        assert!(!is_encrypted_package(b"PK\x03\x04"));
        let mut f = fixture("agile-report.docx");
        f.truncate(f.len() / 2);
        assert!(decrypt(&f, PW).is_err());
    }
    #[test]
    fn a_package_protected_here_opens_again_with_its_password() {
        let plain = decrypt(&fixture("agile-sales.xlsx"), PW).expect("xlsx");
        let protected = encrypt(&plain, PW).expect("encrypt");
        assert!(is_encrypted_package(&protected));
        assert_eq!(decrypt(&protected, PW).expect("decrypt"), plain);
        assert_eq!(decrypt(&protected, "Voffice-password 1").unwrap_err(), WRONG_PASSWORD);
        assert_eq!(encrypt(&plain, "").unwrap_err(), PASSWORD_NEEDED);
        // The DataSpaces streams are byte for byte what Office writes (taken from a file that Office tools made).
        let reference = Cfb::new(fixture("agile-report.docx")).expect("reference");
        let ours = Cfb::new(protected.clone()).expect("ours");
        for name in ["Version", "DataSpaceMap", "StrongEncryptionDataSpace", "\u{6}Primary"] {
            assert_eq!(ours.open(name), reference.open(name), "{name}");
        }
        // Two saves with one password use new salts and keys.
        assert_ne!(encrypt(&plain, PW).expect("again"), protected);
    }

    #[test]
    fn large_packages_get_a_difat_and_tiny_ones_still_work() {
        // Above 109 FAT sectors (about 7 MB) the compound file needs DIFAT sectors.
        let big: Vec<u8> = (0..9_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
        let protected = encrypt(&big, "x").expect("encrypt");
        assert_eq!(u32::from_le_bytes(protected[72..76].try_into().unwrap()), 1, "one DIFAT sector");
        assert_eq!(decrypt(&protected, "x").expect("decrypt"), big);
        let tiny = encrypt(b"PK", "x").expect("tiny");
        assert_eq!(decrypt(&tiny, "x").expect("decrypt tiny"), b"PK");
    }
    #[test]
    fn office_2007_standard_encryption_opens_too() {
        let f = fixture("standard-report.docx");
        assert!(is_encrypted_package(&f));
        let plain = decrypt(&f, PW).expect("standard");
        assert_eq!(plain, decrypt(&fixture("agile-report.docx"), PW).expect("agile"));
        assert_eq!(decrypt(&f, "wrong").unwrap_err(), WRONG_PASSWORD);
        let mut cut = f.clone();
        cut.truncate(f.len() - 4096);
        assert!(decrypt(&cut, PW).is_err());
    }
}
