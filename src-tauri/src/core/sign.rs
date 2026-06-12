//! Plan signing (ed25519) — authenticity.
//!
//! The private key is stored in the Windows Credential Manager (`keyring`):
//! encrypted per-user by the OS, no password. We sign the *plaintext* plan; the
//! manifest carries the public key + signature. Verification uses the public
//! key from the file (proves the plan wasn't changed after signing and that it
//! was made by the holder of the corresponding private key).

use anyhow::{anyhow, Context};
use base64::Engine as _;
use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};

const B64: base64::engine::general_purpose::GeneralPurpose =
    base64::engine::general_purpose::STANDARD;

#[cfg(windows)]
const SERVICE: &str = "io.swap.phoenix";
#[cfg(windows)]
const KEY_USER: &str = "signing-key";

/// Load the stored private key (None if not created yet).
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
        .context("store key in Credential Manager")?;
    Ok(())
}

/// Get the signing key, creating and storing a new one if absent.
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
        // off Windows — ephemeral key (storage not implemented yet)
        Ok(SigningKey::generate(&mut rand::rngs::OsRng))
    }
}

/// Public key (base64) if a key already exists — WITHOUT creating a new one.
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

/// Sign a message. Returns (signature b64, public key b64).
pub fn sign(msg: &[u8]) -> anyhow::Result<(String, String)> {
    let key = load_or_create()?;
    let sig = key.sign(msg);
    Ok((
        B64.encode(sig.to_bytes()),
        B64.encode(key.verifying_key().to_bytes()),
    ))
}

/// Verify a message signature with the public key (all base64).
pub fn verify(msg: &[u8], sig_b64: &str, pub_b64: &str) -> bool {
    fn inner(msg: &[u8], sig_b64: &str, pub_b64: &str) -> anyhow::Result<()> {
        let sig_bytes: [u8; 64] = B64
            .decode(sig_b64)?
            .try_into()
            .map_err(|_| anyhow!("signature length"))?;
        let pub_bytes: [u8; 32] = B64
            .decode(pub_b64)?
            .try_into()
            .map_err(|_| anyhow!("key length"))?;
        let vk = VerifyingKey::from_bytes(&pub_bytes)?;
        vk.verify(msg, &ed25519_dalek::Signature::from_bytes(&sig_bytes))?;
        Ok(())
    }
    inner(msg, sig_b64, pub_b64).is_ok()
}

/// Short key fingerprint for display (first 10 base64 chars).
pub fn fingerprint(pub_b64: &str) -> String {
    pub_b64.chars().take(10).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_verify_roundtrip_and_tamper() {
        // generate a key in memory (no keyring)
        let key = SigningKey::generate(&mut rand::rngs::OsRng);
        let msg = b"phoenix plan bytes";
        let sig = B64.encode(key.sign(msg).to_bytes());
        let pk = B64.encode(key.verifying_key().to_bytes());

        assert!(verify(msg, &sig, &pk), "a valid signature should pass");
        assert!(!verify(b"tampered", &sig, &pk), "a tampered message should not");

        let other = SigningKey::generate(&mut rand::rngs::OsRng);
        let other_pk = B64.encode(other.verifying_key().to_bytes());
        assert!(!verify(msg, &sig, &other_pk), "a foreign key should not");
    }
}
