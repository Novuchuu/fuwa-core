use base64::{engine::general_purpose::STANDARD as B64, Engine};
use blake2::{Blake2b512, Digest};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use getrandom::getrandom;

const MAGIC: &[u8] = b"FUWAKEY1";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const KDF_ROUNDS: u32 = 120_000;

pub fn wrap_key(key: &[u8; 32], passphrase: &str) -> Result<String, String> {
    if passphrase.trim().len() < 4 {
        return Err("Use a longer passphrase.".into());
    }
    let mut salt = [0u8; SALT_LEN];
    getrandom(&mut salt).map_err(|e| e.to_string())?;
    let mut nonce_b = [0u8; NONCE_LEN];
    getrandom(&mut nonce_b).map_err(|e| e.to_string())?;
    let dk = stretch(passphrase, &salt);
    let cipher = ChaCha20Poly1305::new(Key::from_slice(&dk));
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_b), key.as_slice())
        .map_err(|_| "Couldn't lock the key.".to_string())?;
    let mut out = Vec::with_capacity(MAGIC.len() + SALT_LEN + NONCE_LEN + ct.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce_b);
    out.extend_from_slice(&ct);
    Ok(B64.encode(out))
}

pub fn unwrap_key(blob: &str, passphrase: &str) -> Result<[u8; 32], String> {
    let bytes = B64.decode(blob.trim()).map_err(|_| "That code isn't valid.".to_string())?;
    if bytes.len() < MAGIC.len() + SALT_LEN + NONCE_LEN + 16 || &bytes[..MAGIC.len()] != MAGIC {
        return Err("That code isn't valid.".into());
    }
    let salt = &bytes[MAGIC.len()..MAGIC.len() + SALT_LEN];
    let nonce = &bytes[MAGIC.len() + SALT_LEN..MAGIC.len() + SALT_LEN + NONCE_LEN];
    let ct = &bytes[MAGIC.len() + SALT_LEN + NONCE_LEN..];
    let dk = stretch(passphrase, salt);
    let cipher = ChaCha20Poly1305::new(Key::from_slice(&dk));
    let plain = cipher
        .decrypt(Nonce::from_slice(nonce), ct)
        .map_err(|_| "Wrong passphrase.".to_string())?;
    if plain.len() != 32 {
        return Err("That code isn't valid.".into());
    }
    let mut k = [0u8; 32];
    k.copy_from_slice(&plain);
    Ok(k)
}

fn stretch(passphrase: &str, salt: &[u8]) -> [u8; 32] {
    let mut h = Blake2b512::new();
    h.update(passphrase.as_bytes());
    h.update(salt);
    let mut block = h.finalize();
    for _ in 0..KDF_ROUNDS {
        let mut h2 = Blake2b512::new();
        h2.update(block);
        h2.update(salt);
        block = h2.finalize();
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&block[..32]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_passphrase_fails() {
        let key = [7u8; 32];
        let blob = wrap_key(&key, "rose-garden").unwrap();
        assert!(unwrap_key(&blob, "wrong").is_err());
        assert_eq!(unwrap_key(&blob, "rose-garden").unwrap(), key);
    }
}