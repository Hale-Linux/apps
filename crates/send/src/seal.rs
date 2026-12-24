//! Locks what goes over the network.
//!
//! A page without a certificate gets no help with this from the browser, so `page/seal.js` does the same
//! with its own hands: XChaCha20-Poly1305 for the messages, HChaCha20 to make keys from the secret.

use chacha20::{cipher::consts::U10, hchacha};
use chacha20poly1305::{AeadInPlace, KeyInit, Tag, XChaCha20Poly1305, XNonce};

/// A key.
pub type Key = [u8; 32];
/// How much longer a locked message is.
pub const TAG: usize = 16;

/// Makes a key from another one and 16 bytes that say what it is for.
pub fn derive(key: &Key, what: &[u8; 16]) -> Key {
    hchacha::<U10>(key.into(), what.into()).into()
}

fn nonce(counter: u64) -> XNonce {
    let mut n = [0; 24];
    n[..8].copy_from_slice(&counter.to_le_bytes());
    n.into()
}

/// Locks a message. The same counter must never be used twice with one key.
pub fn lock(key: &Key, counter: u64, about: &[u8], mut message: Vec<u8>) -> Vec<u8> {
    let cipher = XChaCha20Poly1305::new(key.into());
    match cipher.encrypt_in_place_detached(&nonce(counter), about, &mut message) {
        Ok(tag) => message.extend_from_slice(&tag),
        // Only for messages of more than 256 GB.
        Err(_) => message.clear(),
    }
    message
}

/// Unlocks a message; `None` when anything about it is not right.
pub fn unlock(key: &Key, counter: u64, about: &[u8], mut message: Vec<u8>) -> Option<Vec<u8>> {
    let at = message.len().checked_sub(TAG)?;
    let tag = Tag::clone_from_slice(&message[at..]);
    message.truncate(at);
    XChaCha20Poly1305::new(key.into()).decrypt_in_place_detached(&nonce(counter), about, &mut message, &tag).ok()?;
    Some(message)
}

/// Random bytes from the system.
pub fn random<const N: usize>() -> std::io::Result<[u8; N]> {
    let mut all = [0; N];
    let n = rustix::rand::getrandom(&mut all, rustix::rand::GetRandomFlags::empty())?;
    if n == N { Ok(all) } else { Err(std::io::ErrorKind::UnexpectedEof.into()) }
}

/// The keys of one visit of a phone.
#[derive(Clone)]
pub struct Keys {
    /// For what the phone says.
    pub from_phone: Key,
    /// For what the computer says.
    pub from_here: Key,
    /// The number that both show.
    pub code: u16,
}

impl Keys {
    /// Both sides give 16 random bytes, so nothing that was heard before can be used again.
    pub fn new(secret: &Key, phone: &[u8; 16], here: &[u8; 16]) -> Self {
        let both = derive(&derive(secret, phone), here);
        let code = derive(&both, b"hale-send code  ");
        Self {
            from_phone: derive(&both, b"hale-send phone "),
            from_here: derive(&both, b"hale-send here  "),
            code: (u32::from_le_bytes([code[0], code[1], code[2], code[3]]) % 10_000) as u16,
        }
    }
}

/// The key for the first message of a phone.
pub fn hello(secret: &Key) -> Key {
    derive(secret, b"hale-send hello ")
}

/// Bytes as they stand in an address.
pub fn in_address(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let n = three.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - three.len()));
        for i in 0..=three.len() {
            out.push(char::from(LETTERS[(n >> (18 - 6 * i) & 63) as usize]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_only_opens_as_it_was_locked() {
        let key = [7; 32];
        let locked = lock(&key, 5, b"id", b"merhaba".to_vec());
        assert_eq!(unlock(&key, 5, b"id", locked.clone()).unwrap(), b"merhaba");
        assert!(unlock(&key, 6, b"id", locked.clone()).is_none());
        assert!(unlock(&key, 5, b"ie", locked.clone()).is_none());
        assert!(unlock(&[8; 32], 5, b"id", locked.clone()).is_none());
        for i in 0..locked.len() {
            let mut bad = locked.clone();
            bad[i] ^= 1;
            assert!(unlock(&key, 5, b"id", bad).is_none());
        }
        assert!(unlock(&key, 5, b"id", vec![1; 15]).is_none());
    }

    #[test]
    fn hchacha_as_in_its_draft() {
        // draft-irtf-cfrg-xchacha-03, 2.2.1
        let key: Key = std::array::from_fn(|i| i as u8);
        let what = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0, 0x31, 0x41, 0x59, 0x27];
        let made = derive(&key, &what);
        assert_eq!(made[..8], [0x82, 0x41, 0x3b, 0x42, 0x27, 0xb2, 0x7b, 0xfe]);
        assert_eq!(made[24..], [0xc1, 0x2e, 0xc4, 0x13, 0x26, 0xd3, 0xec, 0xdc]);
    }

    #[test]
    fn addresses_carry_any_bytes() {
        assert_eq!(in_address(&[0xfb, 0xff, 0xfe]), "-__-");
        assert_eq!(in_address(b"ab"), "YWI");
        assert_eq!(in_address(&[0; 32]).len(), 43);
    }
}
