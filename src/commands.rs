//! Daftar command "/" : bawaan (Rust) dan kustom (skrip Python di ~/.config/zvx/commands/).

use crate::paths;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

#[derive(Debug, Clone, PartialEq)]
pub enum CmdKind {
    Builtin,
    Custom(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandInfo {
    pub name: String,
    pub desc: String,
    pub args_hint: Option<String>,
    pub kind: CmdKind,
    pub aliases: Vec<String>,
}

impl CommandInfo {
    pub fn is_custom(&self) -> bool {
        matches!(self.kind, CmdKind::Custom(_))
    }
}

fn b(name: &str, desc: &str, args: Option<&str>, aliases: &[&str]) -> CommandInfo {
    CommandInfo {
        name: name.into(),
        desc: desc.into(),
        args_hint: args.map(String::from),
        kind: CmdKind::Builtin,
        aliases: aliases.iter().map(|a| a.to_string()).collect(),
    }
}

pub fn builtin() -> Vec<CommandInfo> {
    vec![
        b("help", "Tampilkan bantuan dan semua tombol", None, &["?"]),
        b("new", "Mulai percakapan baru", None, &[]),
        b("sessions", "Lihat dan lanjutkan riwayat percakapan", None, &["resume", "continue"]),
        b("rename", "Ganti nama percakapan ini", Some("<judul baru>"), &[]),
        b("delete", "Hapus percakapan ini", None, &[]),
        b("models", "Ganti model", None, &["model"]),
        b("connect", "Tambah provider dan kunci API", None, &[]),
        b("disconnect", "Hapus kunci API yang tersimpan", None, &[]),
        b("providers", "Pilih provider aktif", None, &["provider"]),
        b("copy", "Salin jawaban terakhir (\"/copy kode\" = blok kode terakhir)", Some("[kode]"), &[]),
        b("clear", "Kosongkan isi percakapan ini", None, &[]),
        b("undo", "Batalkan pesan terakhir (file yang sudah diubah TIDAK dikembalikan)", None, &[]),
        b("redo", "Pulihkan pesan yang dibatalkan", None, &[]),
        b("retry", "Minta jawaban baru untuk pesan terakhir", None, &["regenerate"]),
        b("compact", "Ringkas percakapan agar konteks lebih pendek", None, &["summarize"]),
        b("export", "Simpan percakapan ke file Markdown di folder kerja", None, &[]),
        b("info", "Info sesi, model, izin, dan folder kerja", None, &["status"]),
        b("details", "Tampilkan/sembunyikan detail hasil tool", None, &[]),
        b("theme", "Ganti tema warna", None, &["themes"]),
        b("tools", "Aktif/nonaktifkan kemampuan agen (membuat file/folder, perintah)", None, &[]),
        b("permissions", "Atur izin tiap tool: otomatis / tanya / tolak", None, &["izin"]),
        b("pwd", "Tampilkan folder kerja", None, &["cwd"]),
        b("exit", "Keluar dari ZVX", None, &["quit", "q"]),
    ]
}

/// Ubah alias menjadi nama command bawaan (mis. "quit" → "exit"); selain itu kembalikan apa adanya.
pub fn canonical(name: &str) -> String {
    let n = name.to_lowercase();
    for c in builtin() {
        if c.name == n || c.aliases.contains(&n) {
            return c.name;
        }
    }
    n
}

/// Nama command kustom hanya huruf kecil, angka, "-" dan "_".
pub fn valid_command_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// Metadata dibaca dari komentar di awal skrip: `# zvx: deskripsi` dan `# zvx-args: <petunjuk>`.
pub fn parse_metadata(source: &str) -> (Option<String>, Option<String>) {
    let (mut desc, mut args) = (None, None);
    for line in source.lines().take(20) {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("# zvx-args:") {
            args = Some(rest.trim().to_string());
        } else if let Some(rest) = l.strip_prefix("# zvx:") {
            desc = Some(rest.trim().to_string());
        }
    }
    (desc, args)
}

pub fn discover_custom(dir: &Path) -> Vec<CommandInfo> {
    let reserved: Vec<String> = builtin().into_iter().flat_map(|c| std::iter::once(c.name).chain(c.aliases)).collect();
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("py") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        if !valid_command_name(stem) || reserved.iter().any(|r| r == stem) {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap_or_default();
        let (desc, args) = parse_metadata(&src);
        out.push(CommandInfo {
            name: stem.to_string(),
            desc: desc.unwrap_or_else(|| "Command kustom (Python)".to_string()),
            args_hint: args,
            kind: CmdKind::Custom(path),
            aliases: Vec::new(),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn all_commands() -> Vec<CommandInfo> {
    let mut v = builtin();
    v.extend(discover_custom(&paths::commands_dir()));
    v
}

/// Saring untuk palet: awalan nama dulu, lalu yang mengandung kata, lalu cocok di deskripsi.
pub fn filter<'a>(cmds: &'a [CommandInfo], query: &str) -> Vec<&'a CommandInfo> {
    let q = query.trim().trim_start_matches('/').to_lowercase();
    if q.is_empty() {
        return cmds.iter().collect();
    }
    let mut prefix = Vec::new();
    let mut contains = Vec::new();
    let mut desc = Vec::new();
    for c in cmds {
        if c.name.starts_with(&q) || c.aliases.iter().any(|a| a.starts_with(&q)) {
            prefix.push(c);
        } else if c.name.contains(&q) {
            contains.push(c);
        } else if c.desc.to_lowercase().contains(&q) {
            desc.push(c);
        }
    }
    prefix.extend(contains);
    prefix.extend(desc);
    prefix
}

/// Pisahkan "/nama sisa argumen" → (nama, argumen).
pub fn split_command(input: &str) -> Option<(String, String)> {
    let t = input.trim_start();
    let rest = t.strip_prefix('/')?;
    let (name, args) = match rest.split_once(char::is_whitespace) {
        Some((n, a)) => (n, a.trim()),
        None => (rest, ""),
    };
    Some((name.to_lowercase(), args.to_string()))
}

// ---------- command kustom Python ----------

#[derive(Debug, Clone, PartialEq)]
pub enum CustomOutput {
    /// Tampilkan sebagai pesan sistem.
    Message(String),
    /// Kirim sebagai prompt ke model.
    Prompt(String),
    /// Taruh di kotak input tanpa mengirim.
    Insert(String),
}

pub fn parse_output(stdout: &str) -> CustomOutput {
    let t = stdout.trim();
    if t.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<Value>(t) {
            let text = v.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string();
            return match v.get("action").and_then(|a| a.as_str()) {
                Some("prompt") => CustomOutput::Prompt(text),
                Some("insert") => CustomOutput::Insert(text),
                _ => CustomOutput::Message(text),
            };
        }
    }
    CustomOutput::Message(t.to_string())
}

pub struct CustomInput<'a> {
    pub args: &'a str,
    pub provider: Option<&'a str>,
    pub model: Option<&'a str>,
    pub session_id: &'a str,
    pub title: &'a str,
    pub messages: Vec<(&'a str, &'a str)>,
}

pub fn input_json(i: &CustomInput) -> Value {
    let msgs: Vec<Value> = i.messages.iter().map(|(r, c)| json!({"role": r, "content": c})).collect();
    let last = i.messages.iter().rev().find(|(r, _)| *r == "assistant").map(|(_, c)| *c).unwrap_or("");
    json!({
        "version": 1,
        "args": i.args,
        "provider": i.provider,
        "model": i.model,
        "session": { "id": i.session_id, "title": i.title, "messages": msgs },
        "last_answer": last,
    })
}

pub async fn run_custom(script: &Path, input: &CustomInput<'_>) -> Result<CustomOutput> {
    let payload = serde_json::to_vec(&input_json(input))?;
    let mut last_err = None;
    for exe in ["python3", "python"] {
        let spawned = Command::new(exe)
            .arg(script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn();
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                last_err = Some(anyhow!("Python tidak ditemukan. Di Termux: pkg install python"));
                continue;
            }
            Err(e) => return Err(anyhow!("Gagal menjalankan Python: {e}")),
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&payload).await;
        }
        let out = tokio::time::timeout(Duration::from_secs(30), child.wait_with_output())
            .await
            .map_err(|_| anyhow!("Command kustom melewati batas 30 detik dan dihentikan"))??;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let tail: String = err.lines().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
            return Err(anyhow!("Command kustom gagal: {}", if tail.is_empty() { "tanpa pesan galat".into() } else { tail }));
        }
        return Ok(parse_output(&String::from_utf8_lossy(&out.stdout)));
    }
    Err(last_err.unwrap_or_else(|| anyhow!("Python tidak ditemukan")))
}

/// Contoh command kustom yang ikut di dalam biner (ditulis oleh `zvx commands init`).
pub const EXAMPLES: [(&str, &str); 3] = [
    ("ringkas", include_str!("../python/commands/ringkas.py")),
    ("waktu", include_str!("../python/commands/waktu.py")),
    ("statistik", include_str!("../python/commands/statistik.py")),
];

pub fn init_examples(dir: &Path) -> Result<Vec<String>> {
    std::fs::create_dir_all(dir)?;
    let mut written = Vec::new();
    for (name, src) in EXAMPLES {
        let p = dir.join(format!("{name}.py"));
        if !p.exists() {
            std::fs::write(&p, src)?;
            written.push(name.to_string());
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_filter_orders_prefix_first() {
        let cmds = builtin();
        let names: Vec<_> = filter(&cmds, "/se").iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names.first(), Some(&"sessions"));
        assert_eq!(filter(&cmds, "").len(), cmds.len());
        assert!(filter(&cmds, "zzzz").is_empty());
        // cocok lewat deskripsi
        assert!(filter(&cmds, "riwayat").iter().any(|c| c.name == "sessions"));
        // alias ikut dicari
        assert_eq!(filter(&cmds, "quit")[0].name, "exit");
        assert_eq!(canonical("QUIT"), "exit");
        assert_eq!(canonical("resume"), "sessions");
        assert_eq!(canonical("halo"), "halo");
    }

    #[test]
    fn builtin_names_and_aliases_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for c in builtin() {
            assert!(seen.insert(c.name.clone()), "duplikat {}", c.name);
            for a in &c.aliases {
                assert!(seen.insert(a.clone()), "alias duplikat {a}");
            }
        }
        assert!(builtin().len() >= 20);
    }

    #[test]
    fn splits_command_and_args() {
        assert_eq!(split_command("/rename Judul baru"), Some(("rename".into(), "Judul baru".into())));
        assert_eq!(split_command("  /Exit "), Some(("exit".into(), "".into())));
        assert_eq!(split_command("halo"), None);
    }

    #[test]
    fn metadata_and_names() {
        let (d, a) = parse_metadata("#!/usr/bin/env python3\n# zvx: Ringkas jawaban\n# zvx-args: <jumlah>\nprint(1)");
        assert_eq!(d.as_deref(), Some("Ringkas jawaban"));
        assert_eq!(a.as_deref(), Some("<jumlah>"));
        assert!(valid_command_name("my-cmd_2"));
        assert!(!valid_command_name("Besar"));
        assert!(!valid_command_name("../x"));
    }

    #[test]
    fn output_parsing() {
        assert_eq!(parse_output("halo\n"), CustomOutput::Message("halo".into()));
        assert_eq!(parse_output(r#"{"action":"prompt","text":"tanya"}"#), CustomOutput::Prompt("tanya".into()));
        assert_eq!(parse_output(r#"{"action":"insert","text":"x"}"#), CustomOutput::Insert("x".into()));
        assert_eq!(parse_output("{bukan json"), CustomOutput::Message("{bukan json".into()));
    }

    #[test]
    fn discovery_skips_reserved_and_invalid() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("ringkas.py"), "# zvx: Ringkas\nprint(1)").unwrap();
        std::fs::write(dir.path().join("help.py"), "print(1)").unwrap();
        std::fs::write(dir.path().join("Besar.py"), "print(1)").unwrap();
        std::fs::write(dir.path().join("catatan.txt"), "x").unwrap();
        let found = discover_custom(dir.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "ringkas");
        assert_eq!(found[0].desc, "Ringkas");
        assert!(found[0].is_custom());
    }
}
