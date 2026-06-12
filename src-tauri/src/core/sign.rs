//! Підпис планів (ed25519) — автентичність.
//!
//! Приватний ключ зберігається у Windows Credential Manager (`keyring`):
//! зашифровано per-user засобами ОС, без пароля. Підписуємо *відкритий* план;
//! у маніфест кладемо публічний ключ + підпис. Перевірка — публічним ключем
//! із файлу (доводить, що план не змінювали після підпису й що його зробив
//! власник відповідного приватного ключа).

use anyhow::{anyhow, Context};
use base64::Engine as _;
use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};

const B64: base64::engine::general_purpose::GeneralPurpose =
    base64::engine::general_purpose::STANDARD;

#[cfg(windows)]
const SERVICE: &str = "io.swap.phoenix";
#[cfg(windows)]
const KEY_USER: &str = "signing-key";

/// Завантажити збережений приватний ключ (None, якщо ще не створювали).
#[cfg(windows)]
fn load_key() -> Option<SigningKey> {
    let entry = keyring::Entry::new(SERVICE, KEY_USER).ok()?;
    let b64 = entry.get_password().ok()?;
    let bytes = B64.decode(b64).ok()?;
    let arr: [u8; 32] = bytes.try_into().ok()?;
    Some(SigningKey::from_bytes(&arr))
}

#[cfg(windows)]
fn store_key(key: &SigningKey) -> anyhow::Result<()> {
    let entry = keyring::Entry::new(SERVICE, KEY_USER).context("keyring entry")?;
    entry
        .set_password(&B64.encode(key.to_bytes()))
        .context("збереження ключа у Credential Manager")?;
    Ok(())
}

/// Отримати ключ підпису, створивши й зберігши новий за відсутності.
pub fn load_or_create() -> anyhow::Result<SigningKey> {
    #[cfg(windows)]
    {
        if let Some(k) = load_key() {
            return Ok(k);
        }
        let key = SigningKey::generate(&mut rand::rngs::OsRng);
        store_key(&key)?;
        Ok(key)
    }
    #[cfg(not(windows))]
    {
        // поза Windows — ефемерний ключ (зберігання ще не реалізовано)
        Ok(SigningKey::generate(&mut rand::rngs::OsRng))
    }
}

/// Публічний ключ (base64), якщо ключ уже існує — БЕЗ створення нового.
pub fn existing_public_key_b64() -> Option<String> {
    #[cfg(windows)]
    {
        load_key().map(|k| B64.encode(k.verifying_key().to_bytes()))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Підписати повідомлення. Повертає (підпис b64, публічний ключ b64).
pub fn sign(msg: &[u8]) -> anyhow::Result<(String, String)> {
    let key = load_or_create()?;
    let sig = key.sign(msg);
    Ok((
        B64.encode(sig.to_bytes()),
        B64.encode(key.verifying_key().to_bytes()),
    ))
}

/// Перевірити підпис повідомлення публічним ключем (усе base64).
pub fn verify(msg: &[u8], sig_b64: &str, pub_b64: &str) -> bool {
    fn inner(msg: &[u8], sig_b64: &str, pub_b64: &str) -> anyhow::Result<()> {
        let sig_bytes: [u8; 64] = B64
            .decode(sig_b64)?
            .try_into()
            .map_err(|_| anyhow!("довжина підпису"))?;
        let pub_bytes: [u8; 32] = B64
            .decode(pub_b64)?
            .try_into()
            .map_err(|_| anyhow!("довжина ключа"))?;
        let vk = VerifyingKey::from_bytes(&pub_bytes)?;
        vk.verify(msg, &ed25519_dalek::Signature::from_bytes(&sig_bytes))?;
        Ok(())
    }
    inner(msg, sig_b64, pub_b64).is_ok()
}

/// Короткий відбиток ключа для показу (перші 10 символів base64).
pub fn fingerprint(pub_b64: &str) -> String {
    pub_b64.chars().take(10).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_verify_roundtrip_and_tamper() {
        // генеруємо ключ у памʼяті (без keyring)
        let key = SigningKey::generate(&mut rand::rngs::OsRng);
        let msg = b"phoenix plan bytes";
        let sig = B64.encode(key.sign(msg).to_bytes());
        let pk = B64.encode(key.verifying_key().to_bytes());

        assert!(verify(msg, &sig, &pk), "валідний підпис має пройти");
        assert!(!verify(b"tampered", &sig, &pk), "змінене повідомлення — ні");

        let other = SigningKey::generate(&mut rand::rngs::OsRng);
        let other_pk = B64.encode(other.verifying_key().to_bytes());
        assert!(!verify(msg, &sig, &other_pk), "чужий ключ — ні");
    }
}
