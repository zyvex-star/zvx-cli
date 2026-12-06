//! config.toml (pengaturan) dan auth.toml (kunci API, izin 600).

use crate::paths;
use crate::presets::{self, Kind, ProviderDef};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub default_provider: Option<String>,
    #[serde(default)]
    pub default_model: Option<String>,
    /// Prompt sistem opsional untuk semua percakapan.
    #[serde(default)]
    pub system: Option<String>,
    /// Batas token jawaban untuk adapter yang mewajibkannya (Anthropic).
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// Provider kustom atau penimpa preset (id sama = menimpa).
    #[serde(default, rename = "provider")]
    pub providers: Vec<ProviderDef>,
    /// Izin per tool: "allow" | "ask" | "deny" (lihat /permissions).
    #[serde(default)]
    pub permission: BTreeMap<String, String>,
    /// Matikan seluruh kemampuan agen dengan `tools = false`.
    #[serde(default)]
    pub tools: Option<bool>,
    /// Nama tema warna: teal, biru, hijau, ungu, oranye, mono.
    #[serde(default)]
    pub theme: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Auth {
    #[serde(default)]
    pub keys: BTreeMap<String, String>,
}

pub fn load_config() -> Config {
    load_config_from(&paths::config_file()).unwrap_or_default()
}

pub fn load_config_from(path: &Path) -> Result<Config> {
    match fs::read_to_string(path) {
        Ok(s) => toml::from_str(&s).with_context(|| format!("config.toml tidak valid: {}", path.display())),
        Err(_) => Ok(Config::default()),
    }
}

pub fn save_config(cfg: &Config) -> Result<()> {
    let path = paths::config_file();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    write_atomic(&path, toml::to_string_pretty(cfg)?.as_bytes(), false)
}

pub fn load_auth() -> Auth {
    fs::read_to_string(paths::auth_file())
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_auth(auth: &Auth) -> Result<()> {
    let path = paths::auth_file();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    write_atomic(&path, toml::to_string_pretty(auth)?.as_bytes(), true)
}

/// Tulis lewat file sementara lalu rename. `private` = izin 600 (hanya pemilik).
pub fn write_atomic(path: &Path, bytes: &[u8], private: bool) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if private { 0o600 } else { 0o644 };
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = private;
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn set_key(provider_id: &str, key: &str) -> Result<()> {
    let mut auth = load_auth();
    auth.keys.insert(provider_id.to_string(), key.trim().to_string());
    save_auth(&auth)
}

pub fn remove_key(provider_id: &str) -> Result<bool> {
    let mut auth = load_auth();
    let had = auth.keys.remove(provider_id).is_some();
    save_auth(&auth)?;
    Ok(had)
}

/// Semua provider yang dikenal: preset, ditimpa/ditambah oleh config.toml.
pub fn all_providers(cfg: &Config) -> Vec<ProviderDef> {
    let mut out = presets::presets();
    for custom in &cfg.providers {
        if let Some(slot) = out.iter_mut().find(|p| p.id == custom.id) {
            *slot = custom.clone();
        } else {
            out.push(custom.clone());
        }
    }
    out
}

pub fn find_provider(cfg: &Config, id: &str) -> Option<ProviderDef> {
    all_providers(cfg).into_iter().find(|p| p.id == id)
}

/// Variabel lingkungan untuk provider kustom tanpa daftar `env`: ZVX_<ID>_API_KEY.
fn fallback_env(id: &str) -> String {
    let up: String = id.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect();
    format!("ZVX_{up}_API_KEY")
}

/// Cari kunci: variabel lingkungan dulu, lalu auth.toml. Tidak pernah mencetak nilainya.
pub fn resolve_key(def: &ProviderDef, auth: &Auth) -> Option<String> {
    let mut names = def.env.clone();
    names.push(fallback_env(&def.id));
    for n in names {
        if let Ok(v) = std::env::var(&n) {
            if !v.trim().is_empty() {
                return Some(v.trim().to_string());
            }
        }
    }
    auth.keys.get(&def.id).filter(|k| !k.is_empty()).cloned()
}

/// Provider dianggap "terhubung" bila tidak butuh kunci, atau kuncinya ditemukan.
pub fn is_connected(def: &ProviderDef, auth: &Auth) -> bool {
    !def.needs_key || resolve_key(def, auth).is_some()
}

/// Sumber kunci untuk ditampilkan ke pengguna (tanpa nilainya).
pub fn key_source(def: &ProviderDef, auth: &Auth) -> &'static str {
    if !def.needs_key {
        return "tanpa kunci";
    }
    let mut names = def.env.clone();
    names.push(fallback_env(&def.id));
    if names.iter().any(|n| std::env::var(n).map(|v| !v.trim().is_empty()).unwrap_or(false)) {
        "variabel lingkungan"
    } else if auth.keys.get(&def.id).map(|k| !k.is_empty()).unwrap_or(false) {
        "auth.toml"
    } else {
        "belum ada kunci"
    }
}

/// Bangun provider kustom (kompatibel OpenAI secara bawaan).
pub fn custom_provider(id: &str, name: &str, base_url: &str, kind: Kind, needs_key: bool) -> ProviderDef {
    ProviderDef {
        id: id.to_string(),
        name: name.to_string(),
        kind,
        base_url: base_url.trim_end_matches('/').to_string(),
        env: vec![],
        needs_key,
    }
}

/// Simpan provider kustom ke config.toml (menimpa id yang sama).
pub fn upsert_provider(def: ProviderDef) -> Result<()> {
    let mut cfg = load_config();
    cfg.providers.retain(|p| p.id != def.id);
    cfg.providers.push(def);
    save_config(&cfg)
}

/// "provider/model" → (provider, model). Model boleh mengandung "/" (mis. OpenRouter).
pub fn split_model_ref(s: &str) -> Option<(String, String)> {
    let (p, m) = s.split_once('/')?;
    if p.is_empty() || m.is_empty() {
        return None;
    }
    Some((p.to_string(), m.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_ref_keeps_slashes_in_model() {
        assert_eq!(split_model_ref("openrouter/meta/llama"), Some(("openrouter".into(), "meta/llama".into())));
        assert_eq!(split_model_ref("openai"), None);
        assert_eq!(split_model_ref("/x"), None);
    }

    #[test]
    fn custom_overrides_preset_and_appends() {
        let mut cfg = Config::default();
        cfg.providers.push(custom_provider("openai", "Proxy", "http://proxy/v1/", Kind::Openai, true));
        cfg.providers.push(custom_provider("baru", "Baru", "http://x/v1", Kind::Openai, false));
        let all = all_providers(&cfg);
        assert_eq!(all.iter().find(|p| p.id == "openai").unwrap().base_url, "http://proxy/v1");
        assert!(all.iter().any(|p| p.id == "baru"));
        assert_eq!(all.iter().filter(|p| p.id == "openai").count(), 1);
    }

    #[test]
    fn env_beats_file_and_keyless_is_connected() {
        let def = custom_provider("zz_test", "T", "http://x", Kind::Openai, true);
        let mut auth = Auth::default();
        auth.keys.insert("zz_test".into(), "dari-file".into());
        assert_eq!(resolve_key(&def, &auth).as_deref(), Some("dari-file"));
        std::env::set_var("ZVX_ZZ_TEST_API_KEY", "dari-env");
        assert_eq!(resolve_key(&def, &auth).as_deref(), Some("dari-env"));
        std::env::remove_var("ZVX_ZZ_TEST_API_KEY");
        let local = custom_provider("lokal", "L", "http://x", Kind::Openai, false);
        assert!(is_connected(&local, &Auth::default()));
    }
}
