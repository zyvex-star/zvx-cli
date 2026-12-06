//! Riwayat percakapan: satu file JSON per sesi di ~/.local/share/zvx/sessions/.

use crate::chat::{ChatMessage, Role};
use crate::config::write_atomic;
use crate::paths;
use crate::util::{now_nanos, now_secs, truncate_chars};
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone)]
pub struct SessionMeta {
    pub id: String,
    pub title: String,
    pub updated_at: u64,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub count: usize,
}

impl Session {
    pub fn new() -> Self {
        let now = now_secs();
        Self {
            id: new_id(),
            title: "Percakapan baru".to_string(),
            created_at: now,
            updated_at: now,
            provider: None,
            model: None,
            messages: Vec::new(),
        }
    }

    pub fn has_default_title(&self) -> bool {
        self.title == "Percakapan baru"
    }

    /// Judul otomatis dari sebuah teks (baris pertama yang tidak kosong, maks. 48 karakter).
    pub fn title_from(text: &str) -> Option<String> {
        let line = text.lines().find(|l| !l.trim().is_empty())?.trim();
        Some(truncate_chars(line, 48))
    }

    /// Judul otomatis dari pesan pertama pengguna.
    pub fn auto_title(&mut self) {
        if !self.has_default_title() {
            return;
        }
        if let Some(first) = self.messages.iter().find(|m| m.role == Role::User) {
            if let Some(t) = Self::title_from(&first.content) {
                self.title = t;
            }
        }
    }

    /// Kembalikan judul bawaan bila judul sekarang hasil otomatis dari `text` (bukan nama buatan pengguna).
    pub fn reset_auto_title(&mut self, text: &str) {
        if Self::title_from(text).as_deref() == Some(self.title.as_str()) {
            self.title = "Percakapan baru".to_string();
        }
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

/// Transkrip Markdown sederhana (untuk /export dan /compact).
pub fn transcript(messages: &[ChatMessage]) -> String {
    let mut out = String::new();
    for m in messages {
        match m.role {
            Role::User => {
                out.push_str("## Pengguna\n\n");
                out.push_str(m.content.trim());
                out.push_str("\n\n");
            }
            Role::Assistant => {
                out.push_str("## ZVX\n\n");
                if !m.content.trim().is_empty() {
                    out.push_str(m.content.trim());
                    out.push_str("\n\n");
                }
                for c in &m.tool_calls {
                    out.push_str(&format!("- Tool: {}\n", crate::tools::describe(c).title));
                }
                if !m.tool_calls.is_empty() {
                    out.push('\n');
                }
            }
            Role::Tool => {
                let first = m.content.lines().next().unwrap_or("");
                out.push_str(&format!("  - hasil{}: {}\n", if m.is_error { " (galat)" } else { "" }, truncate_chars(first, 160)));
            }
        }
    }
    out
}

pub fn new_id() -> String {
    // detik + nanodetik dalam heksadesimal: terurut menurut waktu dan cukup unik untuk satu pengguna.
    format!("{:x}{:08x}", now_secs(), (now_nanos() % 0xFFFF_FFFF) as u64)
}

fn path_for(id: &str) -> Result<PathBuf> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(anyhow!("ID sesi tidak valid"));
    }
    Ok(paths::sessions_dir().join(format!("{id}.json")))
}

pub fn save(session: &mut Session) -> Result<()> {
    session.updated_at = now_secs();
    let dir = paths::sessions_dir();
    fs::create_dir_all(&dir).with_context(|| format!("tidak bisa membuat {}", dir.display()))?;
    let json = serde_json::to_vec_pretty(session)?;
    write_atomic(&path_for(&session.id)?, &json, true)
}

pub fn load(id: &str) -> Result<Session> {
    let p = path_for(id)?;
    let s = fs::read_to_string(&p).with_context(|| format!("sesi {id} tidak ditemukan"))?;
    serde_json::from_str(&s).with_context(|| format!("sesi {id} rusak"))
}

/// Cari sesi lewat ID penuh atau awalan unik.
pub fn resolve(prefix: &str) -> Result<String> {
    let metas = list();
    if metas.iter().any(|m| m.id == prefix) {
        return Ok(prefix.to_string());
    }
    let hits: Vec<_> = metas.iter().filter(|m| m.id.starts_with(prefix)).collect();
    match hits.len() {
        0 => Err(anyhow!("Sesi \"{prefix}\" tidak ditemukan")),
        1 => Ok(hits[0].id.clone()),
        n => Err(anyhow!("Awalan \"{prefix}\" cocok dengan {n} sesi; tulis lebih panjang")),
    }
}

pub fn delete(id: &str) -> Result<()> {
    let p = path_for(id)?;
    fs::remove_file(&p).with_context(|| format!("sesi {id} tidak ditemukan"))
}

/// Daftar sesi, terbaru lebih dulu. File yang rusak dilewati.
pub fn list() -> Vec<SessionMeta> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(paths::sessions_dir()) else { return out };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else { continue };
        let Ok(s) = serde_json::from_str::<Session>(&text) else { continue };
        out.push(SessionMeta {
            id: s.id,
            title: s.title,
            updated_at: s.updated_at,
            provider: s.provider,
            model: s.model,
            count: s.messages.len(),
        });
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_tmp<T>(f: impl FnOnce() -> T) -> T {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("ZVX_DATA_DIR", dir.path());
        let r = f();
        std::env::remove_var("ZVX_DATA_DIR");
        r
    }

    // Tes yang menyentuh ZVX_DATA_DIR digabung dalam satu fungsi agar tidak balapan antar-thread.
    #[test]
    fn session_lifecycle() {
        with_tmp(|| {
            let mut s = Session::new();
            s.messages.push(ChatMessage::user("Jelaskan rust ownership dengan contoh\nbaris dua"));
            s.provider = Some("openai".into());
            s.auto_title();
            assert_eq!(s.title, "Jelaskan rust ownership dengan contoh");
            save(&mut s).unwrap();

            let loaded = load(&s.id).unwrap();
            assert_eq!(loaded.messages.len(), 1);
            assert_eq!(loaded.provider.as_deref(), Some("openai"));

            let mut s2 = Session::new();
            s2.id = format!("{}z", s.id);
            s2.updated_at = 0;
            save(&mut s2).unwrap();
            assert_eq!(list().len(), 2);

            assert!(resolve(&s.id[..s.id.len() - 3]).unwrap_err().to_string().contains("cocok"));
            assert_eq!(resolve(&s2.id).unwrap(), s2.id);

            delete(&s.id).unwrap();
            assert!(load(&s.id).is_err());
            assert!(path_for("../etc/passwd").is_err());

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(path_for(&s2.id).unwrap()).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600);
            }
        });
    }
}
