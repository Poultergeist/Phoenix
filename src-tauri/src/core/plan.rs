//! Контейнер плану `.phx`.
//!
//! zip-архів із версіонованим маніфестом — розширюваний формат (як `.docx`).
//!
//! ```text
//! plan.phx (zip)
//! ├── manifest.json   ЗАВЖДИ відкритий: метадані, integrity, прапорці
//! │                   signed/encrypted + параметри KDF
//! └── plan.json        вміст (відкритий)         — якщо без пароля
//!     plan.bin         вміст (AES-256-GCM)       — якщо з паролем
//! ```
//!
//! Ключова ідея: `manifest.json` НЕ шифрується. Тому Phoenix завжди може
//! прочитати «я під паролем» (`encrypted: true`) ще ДО розшифрування і
//! запросити пароль у користувача. Шифрується лише payload.
//!
//! Крипто:
//! - **integrity**: blake3 від *відкритого* plan (перевіряється після розшифрування).
//! - **encryption**: AES-256-GCM, ключ — Argon2id(пароль, salt). salt/nonce/кост
//!   лежать у відкритому маніфесті (вони не секретні).
//! - **signing**: ed25519 — зарезервовано (прапорець `signed`), наступний крок.

use crate::core::model::App;
use anyhow::{anyhow, Context};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const FORMAT_VERSION: u32 = 1;
pub const EXTENSION: &str = "phx";

const MANIFEST_NAME: &str = "manifest.json";
const PLAN_NAME: &str = "plan.json";
const PLAN_ENC_NAME: &str = "plan.bin";

const B64: base64::engine::general_purpose::GeneralPurpose = base64::engine::general_purpose::STANDARD;

#[derive(Serialize, Deserialize)]
pub struct Manifest {
    pub format_version: u32,
    pub created_at: u64,
    pub generator: String,
    pub app_count: usize,
    pub integrity: Integrity,
    pub signed: bool,
    pub encrypted: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub encryption: Option<Encryption>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub signature: Option<SignatureInfo>,
}

/// Підпис ed25519 над *відкритим* планом.
#[derive(Serialize, Deserialize)]
pub struct SignatureInfo {
    pub algorithm: String,  // "ed25519"
    pub public_key: String, // base64
    pub signature: String,  // base64
}

#[derive(Serialize, Deserialize)]
pub struct Integrity {
    pub algorithm: String,
    /// Хеш *відкритого* plan.
    pub plan_hash: String,
}

/// Відкриті (несекретні) параметри шифрування — щоб відтворити ключ із пароля.
#[derive(Serialize, Deserialize)]
pub struct Encryption {
    pub algorithm: String, // "aes-256-gcm"
    pub kdf: String,       // "argon2id"
    pub salt: String,      // base64
    pub nonce: String,     // base64
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

#[derive(Serialize, Deserialize)]
struct Plan {
    apps: Vec<App>,
}

/// Результат завантаження — для UI.
#[derive(Serialize)]
pub struct PlanInfo {
    pub apps: Vec<App>,
    pub created_at: u64,
    pub app_count: usize,
    pub integrity_ok: bool,
    pub signed: bool,
    /// Чи зійшовся підпис (лише коли signed).
    pub signature_ok: bool,
    /// Хто підписав: "ви" або короткий fingerprint чужого ключа.
    pub signer: Option<String>,
    pub encrypted: bool,
    /// `true`, коли файл під паролем, а пароль не надано — фронт має запитати.
    pub needs_password: bool,
}

/// Зберегти план. `password = Some(..)` → шифрування; `sign = true` → підпис.
pub fn save(path: &Path, apps: &[App], password: Option<&str>, sign: bool) -> anyhow::Result<()> {
    let plan_bytes = serde_json::to_vec_pretty(&Plan { apps: apps.to_vec() })?;
    let plan_hash = blake3::hash(&plan_bytes).to_hex().to_string();

    // підпис — над *відкритим* планом, до шифрування
    let signature = if sign {
        let (sig, pubkey) = crate::core::sign::sign(&plan_bytes)?;
        Some(SignatureInfo {
            algorithm: "ed25519".to_string(),
            public_key: pubkey,
            signature: sig,
        })
    } else {
        None
    };

    let (payload_name, payload, encryption) = match password {
        Some(pw) if !pw.is_empty() => {
            let (cipher, enc) = encrypt(&plan_bytes, pw)?;
            (PLAN_ENC_NAME, cipher, Some(enc))
        }
        _ => (PLAN_NAME, plan_bytes, None),
    };

    let manifest = Manifest {
        format_version: FORMAT_VERSION,
        created_at: now_secs(),
        generator: format!("Phoenix {}", env!("CARGO_PKG_VERSION")),
        app_count: apps.len(),
        integrity: Integrity {
            algorithm: "blake3".to_string(),
            plan_hash,
        },
        signed: signature.is_some(),
        encrypted: encryption.is_some(),
        encryption,
        signature,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;

    let file = std::fs::File::create(path)
        .with_context(|| format!("не вдалося створити {}", path.display()))?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    zip.start_file(MANIFEST_NAME, opts)?;
    zip.write_all(&manifest_bytes)?;
    zip.start_file(payload_name, opts)?;
    zip.write_all(&payload)?;
    zip.finish()?;
    Ok(())
}

/// Завантажити план. Якщо файл під паролем, а `password` не надано —
/// повертає `PlanInfo { needs_password: true, .. }` без вмісту.
pub fn load(path: &Path, password: Option<&str>) -> anyhow::Result<PlanInfo> {
    let file = std::fs::File::open(path)
        .with_context(|| format!("не вдалося відкрити {}", path.display()))?;
    let mut zip = zip::ZipArchive::new(file).context("файл не є валідним .phx (zip)")?;

    let manifest: Manifest = {
        let mut f = zip
            .by_name(MANIFEST_NAME)
            .context("у контейнері відсутній manifest.json")?;
        let mut s = String::new();
        f.read_to_string(&mut s)?;
        serde_json::from_str(&s).context("пошкоджений manifest.json")?
    };

    // Під паролем, але пароля нема — сигналимо фронту запросити пароль.
    if manifest.encrypted && password.is_none() {
        let signer = manifest
            .signature
            .as_ref()
            .map(|s| signer_label(&s.public_key));
        return Ok(PlanInfo {
            apps: Vec::new(),
            created_at: manifest.created_at,
            app_count: manifest.app_count,
            integrity_ok: false,
            signed: manifest.signed,
            signature_ok: false,
            signer,
            encrypted: true,
            needs_password: true,
        });
    }

    let plan_bytes = if manifest.encrypted {
        let enc = manifest
            .encryption
            .as_ref()
            .context("позначено encrypted, але немає параметрів шифрування")?;
        let mut ct = Vec::new();
        zip.by_name(PLAN_ENC_NAME)
            .context("у контейнері відсутній plan.bin")?
            .read_to_end(&mut ct)?;
        decrypt(&ct, password.unwrap(), enc)?
    } else {
        let mut buf = Vec::new();
        zip.by_name(PLAN_NAME)
            .context("у контейнері відсутній plan.json")?
            .read_to_end(&mut buf)?;
        buf
    };

    let actual = blake3::hash(&plan_bytes).to_hex().to_string();
    let integrity_ok =
        manifest.integrity.algorithm == "blake3" && actual == manifest.integrity.plan_hash;

    let plan: Plan = serde_json::from_slice(&plan_bytes).context("пошкоджений plan")?;

    // перевірка підпису над відкритим планом
    let (signature_ok, signer) = match (manifest.signed, &manifest.signature) {
        (true, Some(s)) => (
            crate::core::sign::verify(&plan_bytes, &s.signature, &s.public_key),
            Some(signer_label(&s.public_key)),
        ),
        _ => (false, None),
    };

    Ok(PlanInfo {
        apps: plan.apps,
        created_at: manifest.created_at,
        app_count: manifest.app_count,
        integrity_ok,
        signed: manifest.signed,
        signature_ok,
        signer,
        encrypted: manifest.encrypted,
        needs_password: false,
    })
}

/// "ви", якщо публічний ключ збігається з нашим, інакше короткий fingerprint.
fn signer_label(public_key: &str) -> String {
    if crate::core::sign::existing_public_key_b64().as_deref() == Some(public_key) {
        "ви".to_string()
    } else {
        crate::core::sign::fingerprint(public_key)
    }
}

fn encrypt(plaintext: &[u8], password: &str) -> anyhow::Result<(Vec<u8>, Encryption)> {
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes256Gcm, Key, Nonce};
    use rand::RngCore;

    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    rand::rngs::OsRng.fill_bytes(&mut nonce);

    let (m, t, p) = (19_456u32, 2u32, 1u32); // ~19 MiB, 2 ітерації
    let key = derive_key(password, &salt, m, t, p)?;

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce), plaintext)
        .map_err(|e| anyhow!("шифрування не вдалося: {e}"))?;

    Ok((
        ct,
        Encryption {
            algorithm: "aes-256-gcm".to_string(),
            kdf: "argon2id".to_string(),
            salt: B64.encode(salt),
            nonce: B64.encode(nonce),
            m_cost: m,
            t_cost: t,
            p_cost: p,
        },
    ))
}

fn decrypt(ciphertext: &[u8], password: &str, enc: &Encryption) -> anyhow::Result<Vec<u8>> {
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes256Gcm, Key, Nonce};

    let salt = B64.decode(&enc.salt).context("salt")?;
    let nonce = B64.decode(&enc.nonce).context("nonce")?;
    let key = derive_key(password, &salt, enc.m_cost, enc.t_cost, enc.p_cost)?;

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    cipher
        .decrypt(Nonce::from_slice(&nonce), ciphertext)
        .map_err(|_| anyhow!("невірний пароль або пошкоджені дані"))
}

fn derive_key(password: &str, salt: &[u8], m: u32, t: u32, p: u32) -> anyhow::Result<[u8; 32]> {
    let params = argon2::Params::new(m, t, p, Some(32))
        .map_err(|e| anyhow!("параметри argon2: {e}"))?;
    let argon2 = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut key = [0u8; 32];
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| anyhow!("деривація ключа: {e}"))?;
    Ok(key)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::Source;

    fn sample() -> Vec<App> {
        vec![App {
            name: "Git".into(),
            publisher: None,
            version: Some("2.51.2".into()),
            winget_id: Some("Git.Git".into()),
            choco_id: Some("git".into()),
            steam_app_id: None,
            sources: vec![Source::Registry, Source::Winget],
            is_system_component: false,
        }]
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("phoenix_{tag}_{}.phx", std::process::id()))
    }

    #[test]
    fn plain_roundtrips() {
        let path = tmp("plain");
        save(&path, &sample(), None, false).unwrap();
        let info = load(&path, None).unwrap();
        assert!(info.integrity_ok && !info.encrypted && !info.needs_password);
        assert_eq!(info.apps.len(), 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn encrypted_roundtrips_and_signals_password() {
        let path = tmp("enc");
        save(&path, &sample(), Some("hunter2"), false).unwrap();

        // без пароля — лише сигнал, без вмісту
        let probe = load(&path, None).unwrap();
        assert!(probe.encrypted && probe.needs_password);
        assert!(probe.apps.is_empty());

        // правильний пароль — вміст + integrity
        let ok = load(&path, Some("hunter2")).unwrap();
        assert!(ok.integrity_ok && ok.encrypted && !ok.needs_password);
        assert_eq!(ok.apps[0].winget_id.as_deref(), Some("Git.Git"));

        // невірний пароль — помилка
        assert!(load(&path, Some("wrong")).is_err());

        let _ = std::fs::remove_file(&path);
    }
}
