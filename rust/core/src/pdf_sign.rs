//! Digital signatures in PDF files: checking the signatures a file holds, signing it (as an incremental update, so earlier
//! signatures stay valid) and making a self-signed signing identity.
//!
//! Everything works on bytes and is pure Rust. X.509 certificates and CMS (PKCS #7) signatures are read and written with the small
//! DER reader and writer below; the `rsa`, `p256`, `sha1` and `sha2` crates do the arithmetic.
//!
//! Trust is not checked: there is no certificate store, no chain building, no revocation (CRL/OCSP) and no time-stamp check. A
//! report says whether the signed bytes are unchanged and whether the signature matches the certificate in it; whether that
//! certificate belongs to who it names is for the person to judge (`self_signed` and the fingerprint help).

use crate::pdf::{as_i64, deref, flat_page, literal, number, rgba_xobject, text_string, PageView};
use crate::pdf_edit::pdf_text;
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream, StringFormat};
use rsa::pkcs1v15::Pkcs1v15Sign;
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey};
use rsa::{PrivateKey as RsaPrivateKey, PublicKey as RsaPublicKey};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::collections::{BTreeMap, BTreeSet};

/// Hex digits reserved for the CMS signature in /Contents (8 KB of DER).
const PLACEHOLDER_HEX: usize = 16384;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ------------------------------------------------------------------ DER

/// One DER (or BER) element: its tag, its contents and the whole encoding.
#[derive(Clone, Copy)]
struct Tlv<'a> {
    tag: u8,
    body: &'a [u8],
    raw: &'a [u8],
}

fn read_at(input: &[u8], depth: usize) -> Result<(Tlv<'_>, &[u8]), String> {
    let bad = || "Damaged signature data".to_string();
    if input.len() < 2 || input[0] & 0x1f == 0x1f || depth > 64 {
        return Err(bad());
    }
    let (len, hdr) = match input[1] {
        l if l < 0x80 => (Some(l as usize), 2),
        0x80 => (None, 2),
        l => {
            let n = (l & 0x7f) as usize;
            if n > 4 || input.len() < 2 + n {
                return Err(bad());
            }
            (Some(input[2..2 + n].iter().fold(0usize, |a, &b| a << 8 | b as usize)), 2 + n)
        }
    };
    let (body_end, end) = match len {
        Some(len) => {
            let e = hdr.checked_add(len).filter(|&e| e <= input.len()).ok_or_else(bad)?;
            (e, e)
        }
        // BER indefinite length (constructed only): children up to an end-of-contents marker.
        None => {
            let mut rest = &input[hdr..];
            while !rest.starts_with(&[0, 0]) {
                rest = read_at(rest, depth + 1)?.1;
            }
            let e = input.len() - rest.len();
            (e, e + 2)
        }
    };
    Ok((Tlv { tag: input[0], body: &input[hdr..body_end], raw: &input[..end] }, &input[end..]))
}

fn read(input: &[u8]) -> Result<Tlv<'_>, String> {
    Ok(read_at(input, 0)?.0)
}

/// The elements inside a constructed element's contents.
fn items(mut body: &[u8]) -> Result<Vec<Tlv<'_>>, String> {
    let mut out = Vec::new();
    while !body.is_empty() {
        let (t, rest) = read_at(body, 0)?;
        out.push(t);
        body = rest;
    }
    Ok(out)
}

fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let n = body.len();
    let mut o = vec![tag];
    if n < 0x80 {
        o.push(n as u8);
    } else {
        let b = (n as u32).to_be_bytes();
        let skip = b.iter().take_while(|&&x| x == 0).count();
        o.push(0x80 | (4 - skip) as u8);
        o.extend(&b[skip..]);
    }
    o.extend(body);
    o
}

fn cons(tag: u8, parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(tag, &parts.concat())
}

fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
    cons(0x30, parts)
}

/// Contents of an OBJECT IDENTIFIER from its dotted form.
fn oid_body(s: &str) -> Vec<u8> {
    let n: Vec<u64> = s.split('.').filter_map(|p| p.parse().ok()).collect();
    let mut o = Vec::new();
    for mut v in std::iter::once(n[0] * 40 + n[1]).chain(n[2..].iter().copied()) {
        let mut chunk = vec![(v & 0x7f) as u8];
        v >>= 7;
        while v > 0 {
            chunk.push((v & 0x7f) as u8 | 0x80);
            v >>= 7;
        }
        o.extend(chunk.iter().rev());
    }
    o
}

fn oid(s: &str) -> Vec<u8> {
    tlv(0x06, &oid_body(s))
}

fn is_oid(t: &Tlv, s: &str) -> bool {
    t.tag == 0x06 && t.body == oid_body(s).as_slice()
}

/// `b` without leading zero bytes (keeping at least one byte).
fn strip_zeros(b: &[u8]) -> &[u8] {
    &b[b.iter().take_while(|&&x| x == 0).count().min(b.len().saturating_sub(1))..]
}

/// An INTEGER from big-endian unsigned bytes.
fn uint(b: &[u8]) -> Vec<u8> {
    let b = strip_zeros(b);
    let mut v = if b.first().is_some_and(|&x| x & 0x80 != 0) { vec![0] } else { Vec::new() };
    v.extend(b);
    tlv(0x02, &v)
}

/// AlgorithmIdentifier with a NULL or an absent parameter.
fn alg(o: &str, null: bool) -> Vec<u8> {
    if null { seq(&[oid(o), vec![5, 0]]) } else { seq(&[oid(o)]) }
}

const RSA: &str = "1.2.840.113549.1.1.1";
const RSA_PSS: &str = "1.2.840.113549.1.1.10";
const SHA256_RSA: &str = "1.2.840.113549.1.1.11";
const SHA256: &str = "2.16.840.1.101.3.4.2.1";
const EC_KEY: &str = "1.2.840.10045.2.1";
const P256: &str = "1.2.840.10045.3.1.7";
const DATA: &str = "1.2.840.113549.1.7.1";
const SIGNED_DATA: &str = "1.2.840.113549.1.7.2";
const CONTENT_TYPE: &str = "1.2.840.113549.1.9.3";
const MESSAGE_DIGEST: &str = "1.2.840.113549.1.9.4";
const SIGNING_TIME: &str = "1.2.840.113549.1.9.5";
const SIGNING_CERT: &str = "1.2.840.113549.1.9.16.2.12";
const SIGNING_CERT_V2: &str = "1.2.840.113549.1.9.16.2.47";
const CN: &str = "2.5.4.3";
const ORG: &str = "2.5.4.10";
const EMAIL: &str = "1.2.840.113549.1.9.1";

// ------------------------------------------------------------------ hashes

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    /// The digest named by a digest OID or by a "hash with RSA/ECDSA" signature OID.
    fn of(t: &Tlv) -> Option<Self> {
        let table = [
            ("1.3.14.3.2.26", Hash::Sha1),
            (SHA256, Hash::Sha256),
            ("2.16.840.1.101.3.4.2.2", Hash::Sha384),
            ("2.16.840.1.101.3.4.2.3", Hash::Sha512),
            ("1.2.840.113549.1.1.5", Hash::Sha1),
            (SHA256_RSA, Hash::Sha256),
            ("1.2.840.113549.1.1.12", Hash::Sha384),
            ("1.2.840.113549.1.1.13", Hash::Sha512),
            ("1.2.840.10045.4.1", Hash::Sha1),
            ("1.2.840.10045.4.3.2", Hash::Sha256),
            ("1.2.840.10045.4.3.3", Hash::Sha384),
            ("1.2.840.10045.4.3.4", Hash::Sha512),
        ];
        table.iter().find(|(o, _)| is_oid(t, o)).map(|(_, h)| *h)
    }

    fn name(self) -> &'static str {
        match self {
            Hash::Sha1 => "SHA-1",
            Hash::Sha256 => "SHA-256",
            Hash::Sha384 => "SHA-384",
            Hash::Sha512 => "SHA-512",
        }
    }

    fn digest(self, parts: &[&[u8]]) -> Vec<u8> {
        fn run<D: Digest>(parts: &[&[u8]]) -> Vec<u8> {
            let mut d = D::new();
            parts.iter().for_each(|p| d.update(p));
            d.finalize().to_vec()
        }
        match self {
            Hash::Sha1 => run::<Sha1>(parts),
            Hash::Sha256 => run::<Sha256>(parts),
            Hash::Sha384 => run::<Sha384>(parts),
            Hash::Sha512 => run::<Sha512>(parts),
        }
    }

    fn pkcs1(self) -> Pkcs1v15Sign {
        match self {
            Hash::Sha1 => Pkcs1v15Sign::new::<Sha1>(),
            Hash::Sha256 => Pkcs1v15Sign::new::<Sha256>(),
            Hash::Sha384 => Pkcs1v15Sign::new::<Sha384>(),
            Hash::Sha512 => Pkcs1v15Sign::new::<Sha512>(),
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

// ------------------------------------------------------------------ time

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// (year, month, day, hour, minute, second) of seconds since 1970 (UTC).
fn civil(secs: i64) -> (i64, i64, i64, i64, i64, i64) {
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d, rem / 3600, rem % 3600 / 60, rem % 60)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// "YYYY-MM-DD HH:MM:SS UTC".
fn fmt_utc(secs: i64) -> String {
    let (y, mo, d, h, mi, s) = civil(secs);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02} UTC")
}

/// UTCTime up to 2049, GeneralizedTime from 2050 (RFC 5280).
fn asn1_time(secs: i64) -> Vec<u8> {
    let (y, mo, d, h, mi, s) = civil(secs);
    if (1950..2050).contains(&y) {
        tlv(0x17, format!("{:02}{mo:02}{d:02}{h:02}{mi:02}{s:02}Z", y % 100).as_bytes())
    } else {
        tlv(0x18, format!("{y:04}{mo:02}{d:02}{h:02}{mi:02}{s:02}Z").as_bytes())
    }
}

fn pdf_date(secs: i64) -> String {
    let (y, mo, d, h, mi, s) = civil(secs);
    format!("D:{y:04}{mo:02}{d:02}{h:02}{mi:02}{s:02}Z")
}

fn digits(s: &[u8], at: usize, n: usize) -> Option<i64> {
    let p = s.get(at..at + n)?;
    p.iter().all(u8::is_ascii_digit).then(|| p.iter().fold(0, |a, &c| a * 10 + (c - b'0') as i64))
}

/// Seconds since 1970 of "YYYY[MM[DD[HH[mm[SS[.fff]]]]]]" then an optional "Z", "+HH'mm'" or "+HHmm".
fn parse_stamp(s: &[u8]) -> Option<i64> {
    let y = digits(s, 0, 4)?;
    let get = |at, dflt| digits(s, at, 2).unwrap_or(dflt);
    let mut t = days_from_civil(y, get(4, 1), get(6, 1)) * 86_400 + get(8, 0) * 3600 + get(10, 0) * 60 + get(12, 0);
    let i = s.iter().position(|c| !c.is_ascii_digit() && *c != b'.').unwrap_or(s.len());
    if let Some(&sign @ (b'+' | b'-')) = s.get(i) {
        let tail: Vec<u8> = s[i + 1..].iter().copied().filter(u8::is_ascii_digit).collect();
        let off = digits(&tail, 0, 2).unwrap_or(0) * 3600 + digits(&tail, 2, 2).unwrap_or(0) * 60;
        t -= if sign == b'+' { off } else { -off };
    }
    Some(t)
}

fn parse_asn1_time(t: &Tlv) -> Option<i64> {
    match t.tag {
        0x17 => {
            let yy = digits(t.body, 0, 2)?;
            let mut s = (if yy < 50 { 2000 + yy } else { 1900 + yy }).to_string().into_bytes();
            s.extend(&t.body[2..]);
            parse_stamp(&s)
        }
        0x18 => parse_stamp(t.body),
        _ => None,
    }
}

/// A PDF date ("D:YYYYMMDDHHmmSSOHH'mm'") as seconds since 1970.
fn parse_pdf_date(s: &str) -> Option<i64> {
    parse_stamp(s.trim().trim_start_matches("D:").as_bytes())
}

// ------------------------------------------------------------------ certificates

/// What a certificate says about its holder. Times are "YYYY-MM-DD HH:MM:SS UTC"; hex is upper case without separators.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CertInfo {
    pub subject_cn: String,
    pub email: String,
    pub org: String,
    pub issuer_cn: String,
    pub not_before: String,
    pub not_after: String,
    pub serial_hex: String,
    pub sha256_fingerprint_hex: String,
}

/// The parts of an X.509 certificate this module uses (DER slices of it).
struct Cert<'a> {
    raw: &'a [u8],
    tbs: &'a [u8],
    serial: &'a [u8],
    issuer: &'a [u8],
    subject: &'a [u8],
    validity: (Option<i64>, Option<i64>),
    spki: &'a [u8],
    sig_alg: Tlv<'a>,
    sig: &'a [u8],
    ski: Option<&'a [u8]>,
}

fn bit_string<'a>(t: &Tlv<'a>) -> &'a [u8] {
    if t.tag == 0x03 && !t.body.is_empty() { &t.body[1..] } else { &[] }
}

fn parse_cert(raw: &[u8]) -> Result<Cert<'_>, String> {
    let bad = || "Not a readable certificate".to_string();
    let top = read(raw).map_err(|_| bad())?;
    let parts = items(top.body).map_err(|_| bad())?;
    let [tbs_t, sig_alg, sig_t, ..] = parts[..] else { return Err(bad()) };
    let tbs = items(tbs_t.body).map_err(|_| bad())?;
    let off = usize::from(tbs.first().is_some_and(|t| t.tag == 0xA0)); // [0] version, absent in v1
    let f = |i: usize| tbs.get(off + i).copied().ok_or_else(bad);
    let validity = items(f(3)?.body)?;
    let mut ski = None;
    if let Some(ext) = tbs.iter().find(|t| t.tag == 0xA3) {
        for e in items(read(ext.body)?.body)? {
            let e = items(e.body)?;
            if e.first().is_some_and(|o| is_oid(o, "2.5.29.14")) {
                ski = e.last().and_then(|v| read(v.body).ok()).map(|k| k.body);
            }
        }
    }
    Ok(Cert {
        raw: top.raw,
        tbs: tbs_t.raw,
        serial: f(0)?.body,
        issuer: f(2)?.raw,
        subject: f(4)?.raw,
        validity: (validity.first().and_then(parse_asn1_time), validity.get(1).and_then(parse_asn1_time)),
        spki: f(5)?.raw,
        sig_alg,
        sig: bit_string(&sig_t),
        ski,
    })
}

fn der_string(t: &Tlv) -> String {
    match t.tag {
        0x1E => String::from_utf16_lossy(&t.body.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        0x1C => t.body.chunks_exact(4).filter_map(|c| char::from_u32(u32::from_be_bytes([c[0], c[1], c[2], c[3]]))).collect(),
        0x14 => t.body.iter().map(|&b| b as char).collect(),
        _ => String::from_utf8_lossy(t.body).into_owned(),
    }
}

/// The first value of attribute `o` in a Name.
fn name_attr(name: &[u8], o: &str) -> String {
    let Ok(name) = read(name) else { return String::new() };
    for rdn in items(name.body).unwrap_or_default() {
        for atv in items(rdn.body).unwrap_or_default() {
            if let Ok([k, v]) = items(atv.body).as_deref() {
                if is_oid(k, o) {
                    return der_string(v);
                }
            }
        }
    }
    String::new()
}

impl Cert<'_> {
    fn info(&self) -> CertInfo {
        let time = |t: Option<i64>| t.map(fmt_utc).unwrap_or_default();
        CertInfo {
            subject_cn: name_attr(self.subject, CN),
            email: name_attr(self.subject, EMAIL),
            org: name_attr(self.subject, ORG),
            issuer_cn: name_attr(self.issuer, CN),
            not_before: time(self.validity.0),
            not_after: time(self.validity.1),
            serial_hex: hex(strip_zeros(self.serial)),
            sha256_fingerprint_hex: hex(&Hash::Sha256.digest(&[self.raw])),
        }
    }

    /// Issuer and subject are the same and the certificate's own key verifies it.
    fn self_signed(&self) -> bool {
        self.issuer == self.subject && check_signature(self, &self.sig_alg, None, &[self.tbs], self.sig).unwrap_or(false)
    }
}

/// Holder, issuer, validity, serial and SHA-256 fingerprint of a DER certificate.
pub fn identity_info(cert_der: &[u8]) -> Result<CertInfo, String> {
    Ok(parse_cert(cert_der)?.info())
}

/// Checks `sig` over `parts` (the signed bytes) with the certificate's key. `hash` is the digest the signer named (CMS
/// digestAlgorithm); without it the signature algorithm's own digest is used. `Err` means the algorithm is not supported.
/// Supported: RSA PKCS #1 v1.5, RSASSA-PSS and ECDSA on P-256.
fn check_signature(cert: &Cert, sig_alg: &Tlv, hash: Option<Hash>, parts: &[&[u8]], sig: &[u8]) -> Result<bool, String> {
    let unsupported = || "unsupported signature algorithm".to_string();
    let alg = items(sig_alg.body)?;
    let alg_oid = alg.first().ok_or_else(unsupported)?;
    let spki = items(read(cert.spki)?.body)?;
    let key_alg = items(spki.first().ok_or_else(unsupported)?.body)?;
    let key_oid = key_alg.first().ok_or_else(unsupported)?;
    if is_oid(alg_oid, RSA_PSS) {
        // RSASSA-PSS-params: [0] hash (default SHA-1); the salt length is read from the signature itself.
        let mut h = Hash::Sha1;
        for p in alg.get(1).map(|p| items(p.body)).transpose()?.unwrap_or_default() {
            if p.tag == 0xA0 {
                h = items(read(p.body)?.body)?.first().and_then(Hash::of).ok_or_else(unsupported)?;
            }
        }
        let key = RsaPublicKey::from_public_key_der(cert.spki).map_err(|_| unsupported())?;
        let digest = h.digest(parts);
        fn pss<D: Digest + sha2::digest::FixedOutputReset>() -> rsa::pss::Pss<D> {
            rsa::pss::Pss { blinded: false, digest: D::new(), salt_len: None }
        }
        let r = match h {
            Hash::Sha1 => key.verify(pss::<Sha1>(), &digest, sig),
            Hash::Sha256 => key.verify(pss::<Sha256>(), &digest, sig),
            Hash::Sha384 => key.verify(pss::<Sha384>(), &digest, sig),
            Hash::Sha512 => key.verify(pss::<Sha512>(), &digest, sig),
        };
        return Ok(r.is_ok());
    }
    let h = hash.or_else(|| Hash::of(alg_oid)).ok_or_else(unsupported)?;
    let digest = h.digest(parts);
    if is_oid(key_oid, RSA) && (is_oid(alg_oid, RSA) || Hash::of(alg_oid).is_some()) {
        if alg.get(1).is_some_and(|p| p.raw != [5, 0]) {
            return Ok(false); // PKCS #1 v1.5 takes no parameters but NULL
        }
        let key = RsaPublicKey::from_public_key_der(cert.spki).map_err(|_| unsupported())?;
        return Ok(key.verify(h.pkcs1(), &digest, sig).is_ok());
    }
    if is_oid(key_oid, EC_KEY) && key_alg.get(1).is_some_and(|c| is_oid(c, P256)) && (is_oid(alg_oid, EC_KEY) || Hash::of(alg_oid).is_some()) {
        use p256::ecdsa::signature::hazmat::PrehashVerifier;
        let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(bit_string(spki.get(1).ok_or_else(unsupported)?)).map_err(|_| unsupported())?;
        // ECDSA-Sig-Value ::= SEQUENCE { r INTEGER, s INTEGER }, as 32-byte r || s.
        let rs_items = read(sig).and_then(|t| items(t.body)).unwrap_or_default();
        let [r, s] = rs_items[..] else { return Ok(false) };
        let mut rs = [0u8; 64];
        for (i, v) in [r, s].iter().enumerate() {
            let v = strip_zeros(v.body);
            if v.len() > 32 {
                return Ok(false);
            }
            rs[i * 32 + 32 - v.len()..(i + 1) * 32].copy_from_slice(v);
        }
        let Ok(sig) = p256::ecdsa::Signature::from_slice(&rs) else { return Ok(false) };
        return Ok(key.verify_prehash(&digest, &sig).is_ok());
    }
    Err(unsupported())
}

// ------------------------------------------------------------------ identities

/// A signing identity: an RSA private key (PKCS #8 DER) and its self-signed X.509 v3 certificate (DER).
#[derive(Debug, Clone)]
pub struct Identity {
    pub key_der: Vec<u8>,
    pub cert_der: Vec<u8>,
}

fn random(n: usize) -> Result<Vec<u8>, String> {
    use getrandom::rand_core::TryRng;
    let mut b = vec![0u8; n];
    getrandom::SysRng.try_fill_bytes(&mut b).map_err(|e| format!("No random numbers: {e}"))?;
    Ok(b)
}

fn rdn(o: &str, tag: u8, value: &str) -> Vec<u8> {
    cons(0x31, &[seq(&[oid(o), tlv(tag, value.as_bytes())])])
}

/// A new RSA-2048 key and a self-signed certificate for it (SHA-256 with RSA; key usage digital signature and non-repudiation),
/// valid from now for `years` years (at least one). `email` and `org` may be empty.
pub fn new_identity(name: &str, email: &str, org: &str, years: u32) -> Result<Identity, String> {
    let (name, email, org) = (name.trim(), email.trim(), org.trim());
    if name.is_empty() {
        return Err("A name is needed".into());
    }
    if !email.is_ascii() {
        return Err("The email address can only use plain letters".into());
    }
    let key = RsaPrivateKey::new(&mut getrandom::SysRng, 2048).map_err(|e| format!("Key generation failed: {e}"))?;
    let spki = key.to_public_key().to_public_key_der().map_err(err)?.as_bytes().to_vec();
    let mut dn = Vec::new();
    if !org.is_empty() {
        dn.push(rdn(ORG, 0x0C, org));
    }
    dn.push(rdn(CN, 0x0C, name));
    if !email.is_empty() {
        dn.push(rdn(EMAIL, 0x16, email));
    }
    let dn = seq(&dn);
    let mut serial = random(16)?;
    serial[0] = serial[0] & 0x7f | 0x40; // positive, 16 bytes
    let start = now();
    let (y, mo, d, h, mi, s) = civil(start);
    let end_day = if mo == 2 && d == 29 { 28 } else { d };
    let end = days_from_civil(y + years.max(1) as i64, mo, end_day) * 86_400 + h * 3600 + mi * 60 + s;
    let ext = |o: &str, critical: bool, value: Vec<u8>| {
        let mut e = vec![oid(o)];
        if critical {
            e.push(vec![1, 1, 0xFF]);
        }
        e.push(tlv(0x04, &value));
        seq(&e)
    };
    let exts = seq(&[
        ext("2.5.29.15", true, vec![3, 2, 6, 0xC0]), // keyUsage: digitalSignature, nonRepudiation
        ext("2.5.29.19", false, seq(&[])),           // basicConstraints: not a CA
        ext("2.5.29.14", false, tlv(0x04, &Hash::Sha256.digest(&[&spki])[..20])),
    ]);
    let tbs = seq(&[
        tlv(0xA0, &[2, 1, 2]),
        uint(&serial),
        alg(SHA256_RSA, true),
        dn.clone(),
        seq(&[asn1_time(start), asn1_time(end)]),
        dn,
        spki,
        tlv(0xA3, &exts),
    ]);
    let sig = key.sign(Pkcs1v15Sign::new::<Sha256>(), &Hash::Sha256.digest(&[&tbs])).map_err(err)?;
    let cert_der = seq(&[tbs, alg(SHA256_RSA, true), tlv(0x03, &[&[0u8][..], &sig].concat())]);
    let key_der = key.to_pkcs8_der().map_err(err)?.as_bytes().to_vec();
    Ok(Identity { key_der, cert_der })
}

// ------------------------------------------------------------------ CMS

/// CMS SignedData, detached, SHA-256 with RSA (PKCS #1 v1.5), over a document digest.
fn build_cms(key: &RsaPrivateKey, cert: &Cert, doc_digest: &[u8], time: i64) -> Result<Vec<u8>, String> {
    let attr = |o: &str, value: Vec<u8>| seq(&[oid(o), cons(0x31, &[value])]);
    // ESS signing-certificate-v2: the certificate's SHA-256 (the default hash, so not named) with its issuer and serial.
    let issuer_serial = seq(&[seq(&[tlv(0xA4, cert.issuer)]), tlv(0x02, cert.serial)]);
    let ess = seq(&[seq(&[seq(&[tlv(0x04, &Hash::Sha256.digest(&[cert.raw])), issuer_serial])])]);
    let mut attrs = [
        attr(CONTENT_TYPE, oid(DATA)),
        attr(SIGNING_TIME, asn1_time(time)),
        attr(MESSAGE_DIGEST, tlv(0x04, doc_digest)),
        attr(SIGNING_CERT_V2, ess),
    ];
    attrs.sort(); // DER orders the members of a SET OF by their encodings
    let attrs = attrs.concat();
    let sig = key.sign(Pkcs1v15Sign::new::<Sha256>(), &Hash::Sha256.digest(&[&tlv(0x31, &attrs)])).map_err(err)?;
    let signer = seq(&[
        uint(&[1]),
        seq(&[cert.issuer.to_vec(), tlv(0x02, cert.serial)]),
        alg(SHA256, false),
        tlv(0xA0, &attrs),
        alg(RSA, true),
        tlv(0x04, &sig),
    ]);
    let signed_data = seq(&[uint(&[1]), cons(0x31, &[alg(SHA256, false)]), seq(&[oid(DATA)]), tlv(0xA0, cert.raw), cons(0x31, &[signer])]);
    Ok(seq(&[oid(SIGNED_DATA), tlv(0xA0, &signed_data)]))
}

/// What checking one CMS signature found.
#[derive(Default)]
struct CmsCheck {
    cert: Option<CertInfo>,
    self_signed: bool,
    digest: String,
    algorithm: String,
    time: Option<i64>,
    digest_ok: bool,
    signature_ok: bool,
    problem: String,
}

fn check_cms(cms: &[u8], ranges: &[&[u8]], sub_filter: &str) -> Result<CmsCheck, String> {
    let damaged = || "Damaged signature data".to_string();
    let top = read(cms)?;
    let ci = if top.tag == 0x30 { items(top.body)? } else { Vec::new() };
    if ci.len() < 2 || !is_oid(&ci[0], SIGNED_DATA) {
        return Err("The signature is not CMS signed data".into());
    }
    let sd = items(read(ci[1].body)?.body)?;
    let encap = items(sd.get(2).ok_or_else(damaged)?.body)?;
    // eContent: an OCTET STRING, in BER possibly cut into pieces.
    let econtent: Option<Vec<u8>> = match encap.get(1) {
        Some(e) => {
            let t = read(e.body)?;
            Some(if t.tag == 0x24 { items(t.body)?.iter().flat_map(|p| p.body.to_vec()).collect() } else { t.body.to_vec() })
        }
        None => None,
    };
    let certs: Vec<Cert> = sd.iter().filter(|t| t.tag == 0xA0).flat_map(|t| items(t.body).unwrap_or_default()).filter_map(|c| parse_cert(c.raw).ok()).collect();
    let signers = sd.iter().rev().find(|t| t.tag == 0x31).ok_or("The signature has no signer")?;
    let si = items(items(signers.body)?.first().ok_or("The signature has no signer")?.body)?;
    let (sid, digest_alg) = (si.get(1).ok_or_else(damaged)?, si.get(2).ok_or_else(damaged)?);
    let attrs = si.get(3).filter(|t| t.tag == 0xA0);
    let [sig_alg, sig, ..] = si[if attrs.is_some() { 4 } else { 3 }..] else { return Err(damaged()) };
    if [digest_alg, &sig_alg].iter().any(|t| t.tag != 0x30) || sig.tag != 0x04 || !matches!(sid.tag, 0x30 | 0x80) {
        return Err(damaged());
    }
    let mut out = CmsCheck::default();
    let by_sid = if sid.tag == 0x30 {
        let p = items(sid.body)?;
        certs.iter().find(|c| p.len() == 2 && c.issuer == p[0].raw && p[1].tag == 0x02 && c.serial == p[1].body)
    } else {
        certs.iter().find(|c| c.ski == Some(sid.body))
    };
    let Some(cert) = by_sid else {
        out.problem = "The signer's certificate is not in the file".into();
        return Ok(out);
    };
    out.cert = Some(cert.info());
    out.self_signed = cert.self_signed();
    out.algorithm = alg_name(&sig_alg, cert);
    let Some(hash) = items(digest_alg.body)?.first().and_then(Hash::of) else {
        out.problem = "unsupported digest algorithm".into();
        return Ok(out);
    };
    out.digest = hash.name().into();
    // What the signer hashed: the document, or (adbe.pkcs7.sha1, document time stamps) eContent holding the document's digest.
    let mut content_ok = true;
    let message: Vec<&[u8]> = match &econtent {
        Some(e) if sub_filter == "adbe.pkcs7.sha1" => {
            content_ok = *e == Hash::Sha1.digest(ranges);
            vec![e]
        }
        Some(e) if sub_filter == "ETSI.RFC3161" => {
            // TSTInfo: version, policy, messageImprint { hashAlgorithm, hashedMessage }, ...
            let tst = items(read(e)?.body)?;
            let imprint = items(tst.get(2).ok_or("Damaged time stamp")?.body)?;
            let h = imprint.first().and_then(|a| items(a.body).ok()).and_then(|a| a.first().and_then(Hash::of));
            content_ok = h.is_some_and(|h| imprint.get(1).is_some_and(|m| m.body == h.digest(ranges).as_slice()));
            vec![e]
        }
        _ => ranges.to_vec(),
    };
    let set;
    let signed: Vec<&[u8]> = match attrs {
        Some(a) => {
            let mut md_ok = false;
            let mut cert_ok = true;
            for at in items(a.body)? {
                let at = items(at.body)?;
                let (Some(k), Some(v)) = (at.first(), at.get(1).and_then(|s| items(s.body).ok()).and_then(|v| v.first().copied())) else { continue };
                if is_oid(k, MESSAGE_DIGEST) {
                    md_ok = v.body == hash.digest(&message).as_slice();
                } else if is_oid(k, SIGNING_TIME) {
                    out.time = parse_asn1_time(&v);
                } else if is_oid(k, SIGNING_CERT_V2) || is_oid(k, SIGNING_CERT) {
                    cert_ok = signed_cert_matches(&v, cert, is_oid(k, SIGNING_CERT));
                }
            }
            out.digest_ok = md_ok && content_ok;
            if !cert_ok {
                out.problem = "The certificate in the signature is not the one that was signed".into();
            }
            // The signature covers the attributes encoded as a SET (not as the [0] they are stored under).
            set = tlv(0x31, a.body);
            vec![&set]
        }
        None => message,
    };
    match check_signature(cert, &sig_alg, Some(hash), &signed, sig.body) {
        Ok(ok) => out.signature_ok = ok && out.problem.is_empty(),
        Err(e) => out.problem = e,
    }
    if attrs.is_none() {
        out.digest_ok = out.signature_ok && content_ok;
    }
    Ok(out)
}

/// Whether an ESS signing-certificate (v1: SHA-1) or signing-certificate-v2 attribute names `cert`: its first ESSCertID's hash.
fn signed_cert_matches(v: &Tlv, cert: &Cert, v1: bool) -> bool {
    let first = items(v.body).ok().and_then(|c| c.first().and_then(|ids| items(ids.body).ok())).and_then(|ids| ids.first().and_then(|id| items(id.body).ok()));
    let Some(id) = first else { return false };
    // ESSCertIDv2 ::= SEQUENCE { hashAlgorithm DEFAULT sha256, certHash OCTET STRING, issuerSerial OPTIONAL }
    let (h, at) = match id.first() {
        Some(a) if a.tag == 0x30 => (items(a.body).ok().and_then(|a| a.first().and_then(Hash::of)), 1),
        _ => (Some(if v1 { Hash::Sha1 } else { Hash::Sha256 }), 0),
    };
    h.zip(id.get(at)).is_some_and(|(h, d)| d.body == h.digest(&[cert.raw]).as_slice())
}

fn alg_name(sig_alg: &Tlv, cert: &Cert) -> String {
    if items(sig_alg.body).unwrap_or_default().first().is_some_and(|o| is_oid(o, RSA_PSS)) {
        return "RSA-PSS".into();
    }
    let key_oid = read(cert.spki).and_then(|s| items(s.body)).ok().and_then(|s| s.first().and_then(|k| items(k.body).ok())).and_then(|k| k.first().map(|o| is_oid(o, EC_KEY)));
    if key_oid == Some(true) { "ECDSA".into() } else { "RSA".into() }
}

// ------------------------------------------------------------------ verification

/// One signature in a PDF and what checking it found.
///
/// `digest_ok` and `signature_ok` together mean the signed bytes are unchanged and the signature was made with the key of the
/// certificate in it. Who owns that certificate is not checked (no trust store, chain, revocation or time-stamp checks), so with a
/// self-signed certificate it only shows the bytes are unchanged since someone holding that key signed them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SigReport {
    pub field_name: String,
    pub signer_cn: String,
    pub signer_email: String,
    /// "YYYY-MM-DD HH:MM:SS UTC": the signed signing-time attribute, else the signature's /M (written by the signer's software).
    pub signing_time: String,
    pub reason: String,
    pub location: String,
    pub sub_filter: String,
    pub digest_algorithm: String,
    /// "RSA", "RSA-PSS" or "ECDSA".
    pub signature_algorithm: String,
    /// The byte range covers its whole revision (up to its %%EOF) except the /Contents value.
    pub covers_whole_file: bool,
    /// More was appended (later revisions) after the revision this signature covers.
    pub later_changes: bool,
    pub digest_ok: bool,
    pub signature_ok: bool,
    pub self_signed: bool,
    pub cert: CertInfo,
    pub page: Option<usize>,
    /// Plain words when something could not be checked (for example an unsupported algorithm); empty otherwise.
    pub problem: String,
}

fn str_of(doc: &Document, d: &Dictionary, key: &[u8]) -> String {
    match d.get(key).map(|o| deref(doc, o)) {
        Ok(Object::String(b, _)) => text_string(b),
        Ok(Object::Name(n)) => String::from_utf8_lossy(n).into_owned(),
        _ => String::new(),
    }
}

fn acroform(doc: &Document) -> Option<&Dictionary> {
    deref(doc, doc.catalog().ok()?.get(b"AcroForm").ok()?).as_dict().ok()
}

fn array_of(doc: &Document, d: &Dictionary, key: &[u8]) -> Vec<Object> {
    match d.get(key).map(|o| deref(doc, o)) {
        Ok(Object::Array(a)) => a.clone(),
        _ => Vec::new(),
    }
}

/// Every terminal form field: (full name, field id, inherited /FT).
fn fields(doc: &Document) -> Vec<(String, ObjectId, Vec<u8>)> {
    type Out = Vec<(String, ObjectId, Vec<u8>)>;
    fn walk(doc: &Document, id: ObjectId, parent: &str, ft: &[u8], out: &mut Out, seen: &mut BTreeSet<ObjectId>) {
        let Ok(d) = doc.get_dictionary(id) else { return };
        if !seen.insert(id) || seen.len() > 10_000 {
            return;
        }
        let t = str_of(doc, d, b"T");
        let name = if parent.is_empty() || t.is_empty() { format!("{parent}{t}") } else { format!("{parent}.{t}") };
        let ft = d.get(b"FT").ok().and_then(|o| deref(doc, o).as_name().ok()).unwrap_or(ft).to_vec();
        // Kids without /T are widgets of this field, not fields of their own.
        let kids: Vec<ObjectId> = array_of(doc, d, b"Kids").iter().filter_map(|k| k.as_reference().ok()).filter(|k| doc.get_dictionary(*k).is_ok_and(|kd| kd.has(b"T"))).collect();
        if kids.is_empty() {
            out.push((name, id, ft));
        } else {
            kids.into_iter().for_each(|k| walk(doc, k, &name, &ft, out, seen));
        }
    }
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for f in acroform(doc).map(|a| array_of(doc, a, b"Fields")).unwrap_or_default().iter().filter_map(|o| o.as_reference().ok()) {
        walk(doc, f, "", b"", &mut out, &mut seen);
    }
    out
}

/// The field's widget annotation: the field itself when merged, else its first kid.
fn widget_of(doc: &Document, field: ObjectId) -> ObjectId {
    let kids = doc.get_dictionary(field).map(|d| array_of(doc, d, b"Kids")).unwrap_or_default();
    kids.first().and_then(|k| k.as_reference().ok()).unwrap_or(field)
}

/// Zero-based page of an annotation: its /P, else the page whose /Annots lists it.
fn page_of(doc: &Document, annot: ObjectId) -> Option<usize> {
    let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
    let p = doc.get_dictionary(annot).ok().and_then(|d| d.get(b"P").ok()).and_then(|p| p.as_reference().ok());
    p.and_then(|p| pages.iter().position(|&x| x == p)).or_else(|| {
        pages.iter().position(|&p| doc.get_dictionary(p).is_ok_and(|d| array_of(doc, d, b"Annots").iter().any(|o| o.as_reference().ok() == Some(annot))))
    })
}

fn hex_decode(s: &[u8]) -> Vec<u8> {
    let nib: Vec<u8> = s.iter().filter_map(|&c| (c as char).to_digit(16).map(|v| v as u8)).collect();
    nib.chunks(2).map(|p| p[0] << 4 | p.get(1).copied().unwrap_or(0)).collect()
}

fn trim_end(b: &[u8]) -> &[u8] {
    &b[..b.len() - b.iter().rev().take_while(|c| c.is_ascii_whitespace() || **c == 0).count()]
}

const FORMATS: [&str; 4] = ["adbe.pkcs7.detached", "ETSI.CAdES.detached", "adbe.pkcs7.sha1", "ETSI.RFC3161"];

/// Finds and checks every signed signature field, in the order the signatures were made. Supports the adbe.pkcs7.detached,
/// ETSI.CAdES.detached and adbe.pkcs7.sha1 formats and document time stamps (ETSI.RFC3161); SHA-1/256/384/512 digests; RSA
/// (PKCS #1 v1.5 and PSS) and ECDSA P-256 signatures. Trust (chain, revocation) is not checked; see [`SigReport`].
/// For the fuzz target `cms` only: the DER, X.509 and CMS readers on raw bytes, as a signature's /Contents and a
/// certificate would give them.
#[doc(hidden)]
pub fn fuzz_der(data: &[u8]) {
    let _ = check_cms(data, &[b"signed bytes"], "adbe.pkcs7.detached");
    let _ = check_cms(data, &[b"signed bytes"], "ETSI.RFC3161");
    let _ = identity_info(data);
}

pub fn verify(bytes: &[u8]) -> Result<Vec<SigReport>, String> {
    let doc = crate::pdf::load(bytes)?;
    let mut found = Vec::new();
    for (name, id, ft) in fields(&doc) {
        let Ok(field) = doc.get_dictionary(id) else { continue };
        let Ok(Object::Dictionary(v)) = field.get(b"V").map(|o| deref(&doc, o)) else { continue };
        if ft != b"Sig" {
            continue;
        }
        let mut r = SigReport { field_name: name, page: page_of(&doc, widget_of(&doc, id)), ..Default::default() };
        r.reason = str_of(&doc, v, b"Reason");
        r.location = str_of(&doc, v, b"Location");
        r.sub_filter = str_of(&doc, v, b"SubFilter");
        let m = parse_pdf_date(&str_of(&doc, v, b"M"));
        let br: Vec<i64> = array_of(&doc, v, b"ByteRange").iter().filter_map(|o| as_i64(deref(&doc, o))).collect();
        let pairs: Vec<(usize, usize)> = br.chunks_exact(2).filter_map(|p| Some((usize::try_from(p[0]).ok()?, usize::try_from(p[1]).ok()?))).collect();
        let in_file = !pairs.is_empty() && pairs.len() * 2 == br.len() && pairs.iter().all(|&(s, l)| s.checked_add(l).is_some_and(|e| e <= bytes.len()));
        let end = if in_file { pairs.iter().map(|&(s, l)| s + l).max().unwrap_or(0) } else { 0 };
        // Two ranges with the hex string between them: read the CMS from the file there (encryption cannot alter it).
        let gap = match pairs[..] {
            [(0, a), (b, _)] if in_file && b >= a + 2 => Some(&bytes[a..b]),
            _ => None,
        };
        let gap = gap.filter(|g| g[0] == b'<' && g[g.len() - 1] == b'>' && g[1..g.len() - 1].iter().all(|c| c.is_ascii_hexdigit() || c.is_ascii_whitespace()));
        if in_file {
            r.covers_whole_file = gap.is_some() && (end == bytes.len() || trim_end(&bytes[..end]).ends_with(b"%%EOF"));
            r.later_changes = !trim_end(&bytes[end..]).is_empty();
        }
        let contents = match (gap, v.get(b"Contents")) {
            (Some(g), _) => hex_decode(&g[1..g.len() - 1]),
            (None, Ok(Object::String(s, _))) => s.clone(),
            _ => Vec::new(),
        };
        let cms = read(&contents).map(|t| t.raw.to_vec()).unwrap_or(contents);
        let check = if in_file {
            let ranges: Vec<&[u8]> = pairs.iter().map(|&(s, l)| &bytes[s..s + l]).collect();
            check_cms(&cms, &ranges, &r.sub_filter)
        } else {
            Err("The signed byte range does not fit the file".to_string())
        };
        let mut time = None;
        match check {
            Ok(c) => {
                r.cert = c.cert.unwrap_or_default();
                (r.signer_cn, r.signer_email) = (r.cert.subject_cn.clone(), r.cert.email.clone());
                (r.self_signed, r.digest_algorithm, r.signature_algorithm) = (c.self_signed, c.digest, c.algorithm);
                (r.digest_ok, r.signature_ok, r.problem) = (c.digest_ok, c.signature_ok, c.problem);
                time = c.time;
            }
            Err(e) => r.problem = e,
        }
        r.signing_time = time.or(m).map(fmt_utc).unwrap_or_default();
        if r.problem.is_empty() && !FORMATS.contains(&r.sub_filter.as_str()) {
            r.problem = format!("unsupported signature format {}", r.sub_filter);
        }
        found.push((end, r));
    }
    found.sort_by_key(|(end, _)| *end);
    Ok(found.into_iter().map(|(_, r)| r).collect())
}

// ------------------------------------------------------------------ signing

/// Where and how to sign.
#[derive(Debug, Clone, Default)]
pub struct SignOptions {
    /// Zero-based page of the signature box.
    pub page: usize,
    /// The box on the page as shown (0..1, origin top left): (left, top, right, bottom). `None` signs without a visible box.
    pub rect: Option<(f32, f32, f32, f32)>,
    pub reason: String,
    pub location: String,
    pub contact: String,
    /// A picture drawn left of the text: straight RGBA, width, height.
    pub picture: Option<(Vec<u8>, u32, u32)>,
    /// The signature field's name; empty picks "Signature1", "Signature2", .... Naming an existing unsigned signature field signs
    /// that field, in its own box (`page` and `rect` are then not used).
    pub field_name: String,
}

/// A PDF object in file syntax.
fn write_obj(o: &Object, out: &mut Vec<u8>) {
    match o {
        Object::Null => out.extend(b"null"),
        Object::Boolean(b) => out.extend(if *b { &b"true"[..] } else { b"false" }),
        Object::Integer(i) => out.extend(i.to_string().bytes()),
        Object::Real(r) => out.extend(if r.is_finite() { ((r * 1e6).round() / 1e6).to_string() } else { "0".into() }.bytes()),
        Object::Name(n) => {
            out.push(b'/');
            for &c in n {
                if (0x21..0x7f).contains(&c) && !b"()<>[]{}/%#".contains(&c) {
                    out.push(c);
                } else {
                    out.extend(format!("#{c:02X}").bytes());
                }
            }
        }
        Object::String(s, StringFormat::Hexadecimal) => out.extend(format!("<{}>", hex(s)).bytes()),
        Object::String(s, _) => {
            out.push(b'(');
            for &c in s {
                match c {
                    b'(' | b')' | b'\\' => out.extend([b'\\', c]),
                    b'\r' => out.extend(b"\\r"),
                    _ => out.push(c),
                }
            }
            out.push(b')');
        }
        Object::Array(a) => {
            out.push(b'[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(b' ');
                }
                write_obj(x, out);
            }
            out.push(b']');
        }
        Object::Dictionary(d) => write_dict(d, out),
        Object::Stream(s) => {
            let mut d = s.dict.clone();
            d.set("Length", s.content.len() as i64);
            write_dict(&d, out);
            out.extend(b"\nstream\n");
            out.extend(&s.content);
            out.extend(b"\nendstream");
        }
        Object::Reference((n, g)) => out.extend(format!("{n} {g} R").bytes()),
    }
}

fn write_dict(d: &Dictionary, out: &mut Vec<u8>) {
    out.extend(b"<<");
    for (k, v) in d.iter() {
        write_obj(&Object::Name(k.clone()), out);
        out.push(b' ');
        write_obj(v, out);
    }
    out.extend(b">>");
}

/// Helvetica advance widths (1/1000 em) for ' '..='~'.
const HELV: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278,
    584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944,
    667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500,
    278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

fn helv_width(s: &str) -> f32 {
    s.chars().map(|c| HELV.get((c as usize).wrapping_sub(32)).copied().unwrap_or(556) as f32 / 1000.0).sum()
}

/// Keeps what Helvetica (WinAnsi) can show; anything else becomes '?'.
fn latin(s: &str) -> String {
    s.chars().map(|c| if (' '..='~').contains(&c) || ('\u{a0}'..='\u{ff}').contains(&c) { c } else { '?' }).collect()
}

/// The signature box's look, `w` x `h` as shown: the picture on the left, the text lines on the right. Its /Matrix turns it with the
/// page, so it reads upright on a rotated page.
fn appearance(doc: &mut Document, view: &PageView, w: f32, h: f32, lines: &[String], picture: Option<&(Vec<u8>, u32, u32)>) -> Result<ObjectId, String> {
    let f2 = crate::pdf::f2;
    let pad = (h.min(w) * 0.06).clamp(1.0, 4.0);
    let mut content = Vec::new();
    let mut xobjects = Dictionary::new();
    let mut tx = pad;
    if let Some((rgba, pw, ph)) = picture {
        let img = rgba_xobject(doc, rgba, *pw, *ph)?;
        xobjects.set("Img", Object::Reference(img));
        let s = ((w * 0.4 - pad) / *pw as f32).min((h - 2.0 * pad) / *ph as f32).max(0.0);
        let (iw, ih) = (*pw as f32 * s, *ph as f32 * s);
        content.extend(format!("q {} 0 0 {} {} {} cm /Img Do Q\n", f2(iw), f2(ih), f2(pad), f2((h - ih) / 2.0)).bytes());
        tx = pad * 3.0 + iw;
    }
    let lines: Vec<String> = lines.iter().map(|l| latin(l)).collect();
    let widest = lines.iter().map(|l| helv_width(l)).fold(0.0f32, f32::max).max(1.0);
    let size = ((h - 2.0 * pad) / (lines.len() as f32 * 1.2)).min((w - tx - pad) / widest).clamp(0.5, 14.0);
    let lead = size * 1.2;
    let top = (h + lines.len() as f32 * lead) / 2.0;
    content.extend(format!("BT /Helv {} Tf 0 g {} TL {} {} Td\n", f2(size), f2(lead), f2(tx), f2(top - size)).bytes());
    for (i, l) in lines.iter().enumerate() {
        content.extend(if i > 0 { &b"T* ("[..] } else { b"(" });
        content.extend(literal(l));
        content.extend(b") Tj\n");
    }
    content.extend(b"ET\n");
    let font = dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" };
    let ((rx, ry), (ux, uy)) = view.axes();
    let dict = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Form",
        "BBox" => vec![0.into(), 0.into(), Object::Real(w as f64), Object::Real(h as f64)],
        "Matrix" => [rx, ry, ux, uy, 0.0, 0.0].iter().map(|&v| Object::Integer(v as i64)).collect::<Vec<_>>(),
        "Resources" => dictionary! { "Font" => dictionary! { "Helv" => font }, "XObject" => xobjects },
    };
    let mut s = Stream::new(dict, content);
    s.compress().map_err(err)?;
    Ok(doc.add_object(s))
}

/// Adds `annot` to the page's /Annots (the array object itself when /Annots refers to one).
fn add_annot(doc: &mut Document, page: ObjectId, annot: ObjectId, changed: &mut BTreeSet<ObjectId>) -> Result<(), String> {
    let pd = doc.get_dictionary(page).map_err(err)?;
    if let Ok(&Object::Reference(r)) = pd.get(b"Annots") {
        if let Ok(Object::Array(a)) = doc.get_object_mut(r) {
            a.push(Object::Reference(annot));
            changed.insert(r);
            return Ok(());
        }
    }
    let mut a = array_of(doc, doc.get_dictionary(page).map_err(err)?, b"Annots");
    a.push(Object::Reference(annot));
    doc.get_dictionary_mut(page).map_err(err)?.set("Annots", a);
    changed.insert(page);
    Ok(())
}

/// Sets /SigFlags 3 on the form (making one if needed) and adds `field` to its /Fields.
fn update_form(doc: &mut Document, root: ObjectId, field: Option<ObjectId>, changed: &mut BTreeSet<ObjectId>) -> Result<(), String> {
    let form_ref = doc.catalog().map_err(err)?.get(b"AcroForm").ok().and_then(|o| o.as_reference().ok()).filter(|r| doc.get_dictionary(*r).is_ok());
    let mut form = acroform(doc).cloned().unwrap_or_default();
    if let Some(f) = field {
        let mut list = array_of(doc, &form, b"Fields");
        list.push(Object::Reference(f));
        match form.get(b"Fields") {
            Ok(&Object::Reference(r)) if matches!(doc.get_object(r), Ok(Object::Array(_))) => {
                *doc.get_object_mut(r).map_err(err)? = Object::Array(list);
                changed.insert(r);
            }
            _ => form.set("Fields", list),
        }
    }
    form.set("SigFlags", 3);
    match form_ref {
        Some(r) => {
            *doc.get_object_mut(r).map_err(err)? = Object::Dictionary(form);
            changed.insert(r);
        }
        None => {
            let r = doc.add_object(form);
            doc.catalog_mut().map_err(err)?.set("AcroForm", Object::Reference(r));
            changed.insert(root);
        }
    }
    Ok(())
}

/// The P value of a certification signature's DocMDP transform (1 = no changes allowed).
fn doc_mdp(doc: &Document) -> Option<i64> {
    let perms = deref(doc, doc.catalog().ok()?.get(b"Perms").ok()?).as_dict().ok()?;
    let sig = deref(doc, perms.get(b"DocMDP").ok()?).as_dict().ok()?;
    array_of(doc, sig, b"Reference").iter().filter_map(|r| deref(doc, r).as_dict().ok()).find_map(|r| {
        let t = deref(doc, r.get(b"TransformParams").ok()?).as_dict().ok()?;
        t.get(b"P").ok().and_then(|p| p.as_i64().ok())
    })
}

/// Signs the PDF with `id`: a detached CMS signature (adbe.pkcs7.detached, SHA-256 with RSA, signing time and ESS
/// signing-certificate-v2 attributes) in a signature field. The result is the original bytes unchanged plus an incremental update,
/// so earlier signatures stay valid. Encrypted files are refused.
pub fn sign(bytes: &[u8], id: &Identity, opts: &SignOptions) -> Result<Vec<u8>, String> {
    let mut doc = Document::load_mem(bytes).map_err(|e| format!("Not a readable PDF: {e}"))?;
    if doc.is_encrypted() {
        return Err("Remove the password first".into());
    }
    let key = RsaPrivateKey::from_pkcs8_der(&id.key_der).map_err(|_| "The signing key cannot be read".to_string())?;
    let cert = parse_cert(&id.cert_der)?;
    let info = cert.info();
    let prev = doc.xref_start;
    let xref_stream = match bytes.get(prev..).map(|b| &b[b.iter().take_while(|c| c.is_ascii_whitespace()).count()..]) {
        Some(b) if b.starts_with(b"xref") => false,
        Some(b) if b.first().is_some_and(u8::is_ascii_digit) && b.windows(5).take(512).any(|w| w == b"/XRef") => true,
        _ => return Err("The file's cross-reference table is damaged; save a repaired copy first".into()),
    };
    let root = doc.trailer.get(b"Root").and_then(Object::as_reference).map_err(|_| "The file has no catalog".to_string())?;
    if doc_mdp(&doc) == Some(1) {
        return Err("This document is certified and allows no further changes".into());
    }
    let now = now();
    let mut changed = BTreeSet::new();
    let first_new = doc.max_id + 1;
    let sig_id = doc.new_object_id();
    let mut lines = vec![format!("Digitally signed by {}", info.subject_cn), format!("Date: {}", fmt_utc(now))];
    for (label, v) in [("Reason", &opts.reason), ("Location", &opts.location)] {
        if !v.trim().is_empty() {
            lines.push(format!("{label}: {}", v.trim()));
        }
    }
    let all_fields = fields(&doc);
    let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
    if let Some((name, fid, ft)) = all_fields.iter().find(|(n, _, _)| !opts.field_name.is_empty() && *n == opts.field_name) {
        // An empty signature field the form already has: sign it in its own box.
        let fid = *fid;
        if ft != b"Sig" || doc.get_dictionary(fid).map_err(err)?.has(b"V") {
            return Err(format!("The field {name} is already signed or is not a signature field"));
        }
        let widget = widget_of(&doc, fid);
        let page = page_of(&doc, widget).and_then(|i| pages.get(i)).copied();
        let rect: Vec<f32> = doc.get_dictionary(widget).map(|w| array_of(&doc, w, b"Rect")).unwrap_or_default().iter().filter_map(|o| number(deref(&doc, o))).collect();
        if let (Some(page), &[x0, y0, x1, y1]) = (page, &rect[..]) {
            let view = PageView::of(&doc, &flat_page(&doc, page)?);
            let (pw, ph) = ((x1 - x0).abs(), (y1 - y0).abs());
            let (w, h) = if view.rot % 180 == 90 { (ph, pw) } else { (pw, ph) };
            if w >= 1.0 && h >= 1.0 {
                let ap = appearance(&mut doc, &view, w, h, &lines, opts.picture.as_ref())?;
                doc.get_dictionary_mut(widget).map_err(err)?.set("AP", dictionary! { "N" => Object::Reference(ap) });
                changed.insert(widget);
            }
        }
        doc.get_dictionary_mut(fid).map_err(err)?.set("V", Object::Reference(sig_id));
        changed.insert(fid);
        update_form(&mut doc, root, None, &mut changed)?;
    } else {
        let page = *pages.get(opts.page).ok_or_else(|| format!("The document has no page {}", opts.page + 1))?;
        let name = match opts.field_name.as_str() {
            "" => (1..).map(|n| format!("Signature{n}")).find(|n| !all_fields.iter().any(|(f, _, _)| f == n)).unwrap_or_default(),
            n => n.to_string(),
        };
        let mut widget = dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "FT" => "Sig", "T" => pdf_text(&name), "V" => Object::Reference(sig_id),
            "F" => 132, "P" => Object::Reference(page), "Rect" => vec![0.into(), 0.into(), 0.into(), 0.into()],
        };
        if let Some((l, t, r, b)) = opts.rect {
            let view = PageView::of(&doc, &flat_page(&doc, page)?);
            let (u0, u1, v0, v1) = (l.min(r).clamp(0.0, 1.0), l.max(r).clamp(0.0, 1.0), t.min(b).clamp(0.0, 1.0), t.max(b).clamp(0.0, 1.0));
            let (sw, sh) = view.shown_size();
            let (w, h) = ((u1 - u0) * sw, (v1 - v0) * sh);
            if w < 1.0 || h < 1.0 {
                return Err("The signature box is too small".into());
            }
            let (a, c) = (view.at(u0, v0), view.at(u1, v1));
            let rect = [a.0.min(c.0), a.1.min(c.1), a.0.max(c.0), a.1.max(c.1)];
            widget.set("Rect", rect.iter().map(|&v| Object::Real((v as f64 * 100.0).round() / 100.0)).collect::<Vec<_>>());
            let ap = appearance(&mut doc, &view, w, h, &lines, opts.picture.as_ref())?;
            widget.set("AP", dictionary! { "N" => Object::Reference(ap) });
        }
        let wid = doc.add_object(widget);
        add_annot(&mut doc, page, wid, &mut changed)?;
        update_form(&mut doc, root, Some(wid), &mut changed)?;
    }

    // The update: changed and new objects, the signature dictionary, then the cross-reference section and trailer.
    let mut out = bytes.to_vec();
    if !out.ends_with(b"\n") && !out.ends_with(b"\r") {
        out.push(b'\n');
    }
    let mut offsets: BTreeMap<ObjectId, usize> = BTreeMap::new();
    let new_ids = (first_new..=doc.max_id).map(|n| (n, 0)).filter(|i| *i != sig_id && doc.objects.contains_key(i));
    for oid in changed.iter().copied().chain(new_ids) {
        offsets.insert(oid, out.len());
        out.extend(format!("{} {} obj\n", oid.0, oid.1).bytes());
        write_obj(doc.get_object(oid).map_err(err)?, &mut out);
        out.extend(b"\nendobj\n");
    }
    offsets.insert(sig_id, out.len());
    let mut sig_dict = dictionary! {
        "Type" => "Sig", "Filter" => "Adobe.PPKLite", "SubFilter" => "adbe.pkcs7.detached",
        "M" => Object::string_literal(pdf_date(now)), "Name" => pdf_text(&info.subject_cn),
    };
    for (k, v) in [("Reason", &opts.reason), ("Location", &opts.location), ("ContactInfo", &opts.contact)] {
        if !v.trim().is_empty() {
            sig_dict.set(k, pdf_text(v.trim()));
        }
    }
    sig_dict.set("Prop_Build", dictionary! { "App" => dictionary! { "Name" => "Voffice" } });
    out.extend(format!("{} 0 obj\n", sig_id.0).bytes());
    write_dict(&sig_dict, &mut out);
    out.truncate(out.len() - 2); // reopen the dictionary for the byte range and the placeholder
    out.extend(b"/ByteRange ");
    let br_at = out.len();
    out.extend([b' '; 40]);
    out.extend(b"/Contents ");
    let c0 = out.len();
    out.push(b'<');
    out.extend(std::iter::repeat_n(b'0', PLACEHOLDER_HEX));
    out.push(b'>');
    let c1 = out.len();
    out.extend(b">>\nendobj\n");

    let mut trailer = Dictionary::new();
    for k in [&b"Root"[..], b"Info", b"ID"] {
        if let Ok(v) = doc.trailer.get(k) {
            trailer.set(k.to_vec(), v.clone());
        }
    }
    trailer.set("Prev", prev as i64);
    let xref_at = out.len();
    let runs = |offsets: &BTreeMap<ObjectId, usize>| -> Vec<Vec<(ObjectId, usize)>> {
        let all: Vec<(ObjectId, usize)> = offsets.iter().map(|(k, v)| (*k, *v)).collect();
        all.chunk_by(|a, b| b.0 .0 == a.0 .0 + 1).map(<[_]>::to_vec).collect()
    };
    if xref_stream {
        // The previous section is a cross-reference stream, so this one is too (with its own entry).
        let xid = doc.max_id + 1;
        offsets.insert((xid, 0), xref_at);
        let (mut index, mut data) = (Vec::new(), Vec::new());
        for run in runs(&offsets) {
            index.extend([Object::Integer(run[0].0 .0 as i64), Object::Integer(run.len() as i64)]);
            for (id, off) in run {
                data.push(1);
                data.extend((off as u32).to_be_bytes());
                data.extend(id.1.to_be_bytes());
            }
        }
        trailer.set("Type", "XRef");
        trailer.set("Size", xid as i64 + 1);
        trailer.set("W", vec![1.into(), 4.into(), 2.into()]);
        trailer.set("Index", index);
        out.extend(format!("{xid} 0 obj\n").bytes());
        write_obj(&Object::Stream(Stream::new(trailer, data)), &mut out);
        out.extend(b"\nendobj\n");
    } else {
        out.extend(b"xref\n");
        for run in runs(&offsets) {
            out.extend(format!("{} {}\n", run[0].0 .0, run.len()).bytes());
            for (id, off) in run {
                out.extend(format!("{off:010} {:05} n\r\n", id.1).bytes());
            }
        }
        trailer.set("Size", doc.max_id as i64 + 1);
        out.extend(b"trailer\n");
        write_dict(&trailer, &mut out);
        out.push(b'\n');
    }
    out.extend(format!("startxref\n{xref_at}\n%%EOF\n").bytes());

    // Byte range, digest, signature.
    let br = format!("[0 {c0} {c1} {}]", out.len() - c1);
    out[br_at..br_at + br.len()].copy_from_slice(br.as_bytes());
    let digest = Hash::Sha256.digest(&[&out[..c0], &out[c1..]]);
    let cms = hex(&build_cms(&key, &cert, &digest, now)?);
    if cms.len() > PLACEHOLDER_HEX {
        return Err("The signature is too large".into());
    }
    out[c0 + 1..c0 + 1 + cms.len()].copy_from_slice(cms.as_bytes());
    Ok(out)
}
