use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use blake2::{Blake2b512, Digest};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use getrandom::getrandom;

const MAGIC_V1: &[u8] = b"FUWAKEY1";
const MAGIC_V2: &[u8] = b"FUWAKEY2";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const KDF_ROUNDS: u32 = 120_000;
const ARGON2_M_COST: u32 = 19_456;
const ARGON2_T_COST: u32 = 2;
const ARGON2_P_COST: u32 = 1;

pub fn wrap_key(key: &[u8; 32], passphrase: &str) -> Result<String, String> {
    if passphrase.trim().len() < 4 {
        return Err("Use a longer passphrase.".into());
    }
    let mut salt = [0u8; SALT_LEN];
    getrandom(&mut salt).map_err(|e| e.to_string())?;
    let mut nonce_b = [0u8; NONCE_LEN];
    getrandom(&mut nonce_b).map_err(|e| e.to_string())?;
    let dk = stretch_argon2id(passphrase, &salt)?;
    let cipher = ChaCha20Poly1305::new(Key::from_slice(&dk));
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_b), key.as_slice())
        .map_err(|_| "Couldn't lock the key.".to_string())?;
    let mut out = Vec::with_capacity(MAGIC_V2.len() + SALT_LEN + NONCE_LEN + ct.len());
    out.extend_from_slice(MAGIC_V2);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce_b);
    out.extend_from_slice(&ct);
    Ok(B64.encode(out))
}

pub fn unwrap_key(blob: &str, passphrase: &str) -> Result<[u8; 32], String> {
    let bytes = B64.decode(blob.trim()).map_err(|_| "That code isn't valid.".to_string())?;
    let min = MAGIC_V1.len() + SALT_LEN + NONCE_LEN + 16;
    if bytes.len() < min {
        return Err("That code isn't valid.".into());
    }
    let magic = &bytes[..8];
    let dk = if magic == MAGIC_V2 {
        let salt = &bytes[MAGIC_V2.len()..MAGIC_V2.len() + SALT_LEN];
        stretch_argon2id(passphrase, salt)?
    } else if magic == MAGIC_V1 {
        let salt = &bytes[MAGIC_V1.len()..MAGIC_V1.len() + SALT_LEN];
        stretch_blake2(passphrase, salt)
    } else {
        return Err("That code isn't valid.".into());
    };
    let nonce = &bytes[MAGIC_V1.len() + SALT_LEN..MAGIC_V1.len() + SALT_LEN + NONCE_LEN];
    let ct = &bytes[MAGIC_V1.len() + SALT_LEN + NONCE_LEN..];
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

fn stretch_argon2id(passphrase: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let params = Params::new(ARGON2_M_COST, ARGON2_T_COST, ARGON2_P_COST, Some(32))
        .map_err(|e| e.to_string())?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; 32];
    argon
        .hash_password_into(passphrase.as_bytes(), salt, &mut out)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn stretch_blake2(passphrase: &str, salt: &[u8]) -> [u8; 32] {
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

    fn wrap_key_v1(key: &[u8; 32], passphrase: &str) -> Result<String, String> {
        let mut salt = [0u8; SALT_LEN];
        getrandom(&mut salt).map_err(|e| e.to_string())?;
        let mut nonce_b = [0u8; NONCE_LEN];
        getrandom(&mut nonce_b).map_err(|e| e.to_string())?;
        let dk = stretch_blake2(passphrase, &salt);
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&dk));
        let ct = cipher
            .encrypt(Nonce::from_slice(&nonce_b), key.as_slice())
            .map_err(|_| "Couldn't lock the key.".to_string())?;
        let mut out = Vec::with_capacity(MAGIC_V1.len() + SALT_LEN + NONCE_LEN + ct.len());
        out.extend_from_slice(MAGIC_V1);
        out.extend_from_slice(&salt);
        out.extend_from_slice(&nonce_b);
        out.extend_from_slice(&ct);
        Ok(B64.encode(out))
    }

    #[test]
    fn wrong_passphrase_fails() {
        let key = [7u8; 32];
        let blob = wrap_key(&key, "rose-garden").unwrap();
        assert!(unwrap_key(&blob, "wrong").is_err());
        assert_eq!(unwrap_key(&blob, "rose-garden").unwrap(), key);
    }

    #[test]
    fn new_exports_use_argon2_format() {
        let key = [8u8; 32];
        let blob = wrap_key(&key, "rose-garden").unwrap();
        let raw = B64.decode(&blob).unwrap();
        assert_eq!(&raw[..8], MAGIC_V2);
    }

    #[test]
    fn legacy_blake2_export_still_imports() {
        let key = [9u8; 32];
        let blob = wrap_key_v1(&key, "rose-garden").unwrap();
        let raw = B64.decode(&blob).unwrap();
        assert_eq!(&raw[..8], MAGIC_V1);
        assert_eq!(unwrap_key(&blob, "rose-garden").unwrap(), key);
    }
}
