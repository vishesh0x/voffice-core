//! The Blowfish cipher (Bruce Schneier, 1993) for OpenDocument files with a password from OpenOffice 3 and older. Only opening
//! needs it: a save uses AES.

use std::sync::OnceLock;

/// 18 round keys and four boxes of 256 words. At the start they are the first digits of pi after the point.
const WORDS: usize = 18 + 4 * 256;

/// The start values: pi = 16 atan(1/5) - 4 atan(1/239), as a fraction of 32-bit words.
fn pi() -> &'static [u32; WORDS] {
    static PI: OnceLock<[u32; WORDS]> = OnceLock::new();
    PI.get_or_init(|| {
        // One word before the point, and four more at the end for what the divisions cut off.
        const N: usize = WORDS + 5;
        fn divide(a: &mut [u32; N], by: u32) -> bool {
            let mut rest = 0u64;
            let mut some = false;
            for w in a.iter_mut() {
                let v = rest << 32 | u64::from(*w);
                *w = (v / u64::from(by)) as u32;
                rest = v % u64::from(by);
                some |= *w != 0;
            }
            some
        }
        fn add(a: &mut [u32; N], b: &[u32; N], minus: bool) {
            let mut carry = 0i64;
            for (x, y) in a.iter_mut().zip(b).rev() {
                let v = i64::from(*x) + if minus { -i64::from(*y) } else { i64::from(*y) } + carry;
                *x = v as u32;
                carry = v >> 32;
            }
        }
        let mut sum = [0u32; N];
        for (times, x, minus) in [(16u32, 5u32, false), (4, 239, true)] {
            let mut power = [0u32; N];
            power[0] = times;
            divide(&mut power, x);
            for k in 0u32.. {
                let mut term = power;
                if !divide(&mut term, 2 * k + 1) {
                    break;
                }
                add(&mut sum, &term, minus != (k % 2 == 1));
                divide(&mut power, x * x);
            }
        }
        let mut out = [0u32; WORDS];
        out.copy_from_slice(&sum[1..=WORDS]);
        out
    })
}

struct Blowfish(Box<[u32; WORDS]>);

impl Blowfish {
    fn new(key: &[u8]) -> Blowfish {
        let mut b = Blowfish(Box::new(*pi()));
        let mut bytes = key.iter().cycle();
        for p in &mut b.0[..18] {
            *p ^= (0..4).fold(0, |w, _| w << 8 | u32::from(*bytes.next().unwrap_or(&0)));
        }
        let (mut l, mut r) = (0, 0);
        for i in (0..WORDS).step_by(2) {
            (l, r) = b.block(l, r);
            (b.0[i], b.0[i + 1]) = (l, r);
        }
        b
    }

    fn block(&self, mut l: u32, mut r: u32) -> (u32, u32) {
        let s = |k: usize, v: u32| self.0[18 + k * 256 + (v >> (24 - 8 * k) & 255) as usize];
        for i in 0..16 {
            l ^= self.0[i];
            r ^= (s(0, l).wrapping_add(s(1, l)) ^ s(2, l)).wrapping_add(s(3, l));
            (l, r) = (r, l);
        }
        (r ^ self.0[17], l ^ self.0[16])
    }
}

/// Decrypts in cipher feedback mode with whole blocks.
pub(crate) fn cfb_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if key.is_empty() || iv.len() != 8 {
        return None;
    }
    let cipher = Blowfish::new(key);
    let mut last: [u8; 8] = iv[..8].try_into().ok()?;
    let mut out = Vec::with_capacity(data.len());
    for part in data.chunks(8) {
        let v = u64::from_be_bytes(last);
        let (l, r) = cipher.block((v >> 32) as u32, v as u32);
        let pad = (u64::from(l) << 32 | u64::from(r)).to_be_bytes();
        out.extend(part.iter().zip(pad).map(|(a, b)| a ^ b));
        if let Ok(p) = part.try_into() {
            last = p;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        assert_eq!((pi()[0], pi()[1], pi()[17], pi()[WORDS - 1]), (0x243F_6A88, 0x85A3_08D3, 0x8979_FB1B, 0x3AC3_72E6));
        // The published test vectors of the cipher.
        assert_eq!(Blowfish::new(&[0; 8]).block(0, 0), (0x4EF9_9745, 0x6198_DD78));
        assert_eq!(Blowfish::new(&[0xFF; 8]).block(u32::MAX, u32::MAX), (0x5186_6FD5, 0xB85E_CB8A));
    }
}
