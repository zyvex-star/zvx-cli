//! Tool agen: model boleh meminta aksi (buat folder, tulis file, jalankan perintah), tetapi
//! setiap aksi yang mengubah sesuatu butuh izin pengguna. Semua path dikurung di folder kerja.

use crate::chat::{ToolCall, ToolSpec};
use crate::config::Config;
use crate::paths;
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

pub const MAX_ROUNDS: usize = 12;
const MAX_READ_BYTES: u64 = 256 * 1024;
const MAX_WRITE_BYTES: usize = 1024 * 1024;
const MAX_OUTPUT_CHARS: usize = 16_000;
const MAX_LIST: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    Read,
    Write,
    Exec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Allow,
    Ask,
    Deny,
}

impl Mode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Mode::Allow => "allow",
            Mode::Ask => "ask",
            Mode::Deny => "deny",
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Mode::Allow => "otomatis",
            Mode::Ask => "tanya dulu",
            Mode::Deny => "tolak",
        }
    }
    pub fn next(&self) -> Mode {
        match self {
            Mode::Allow => Mode::Ask,
            Mode::Ask => Mode::Deny,
            Mode::Deny => Mode::Allow,
        }
    }
    fn parse(s: &str) -> Option<Mode> {
        match s.trim().to_lowercase().as_str() {
            "allow" => Some(Mode::Allow),
            "ask" => Some(Mode::Ask),
            "deny" => Some(Mode::Deny),
            _ => None,
        }
    }
}

pub struct ToolInfo {
    pub name: &'static str,
    pub risk: Risk,
    pub label: &'static str,
}

pub const TOOLS: [ToolInfo; 7] = [
    ToolInfo { name: "list_dir", risk: Risk::Read, label: "Melihat isi folder" },
    ToolInfo { name: "read_file", risk: Risk::Read, label: "Membaca file" },
    ToolInfo { name: "make_dir", risk: Risk::Write, label: "Membuat folder" },
    ToolInfo { name: "write_file", risk: Risk::Write, label: "Menulis file" },
    ToolInfo { name: "edit_file", risk: Risk::Write, label: "Mengubah file" },
    ToolInfo { name: "delete_path", risk: Risk::Write, label: "Menghapus file/folder" },
    ToolInfo { name: "run_command", risk: Risk::Exec, label: "Menjalankan perintah shell" },
];

pub fn info(name: &str) -> Option<&'static ToolInfo> {
    TOOLS.iter().find(|t| t.name == name)
}

/// Mode izin: bawaan baca = otomatis, ubah/jalankan = tanya; bisa ditimpa di config.toml [permission].
pub fn mode_for(cfg: &Config, name: &str) -> Mode {
    if let Some(m) = cfg.permission.get(name).and_then(|v| Mode::parse(v)) {
        return m;
    }
    match info(name).map(|t| t.risk) {
        Some(Risk::Read) => Mode::Allow,
        Some(_) => Mode::Ask,
        None => Mode::Deny,
    }
}

pub fn specs() -> Vec<ToolSpec> {
    let s = |name: &str, description: &str, parameters: Value| ToolSpec { name: name.into(), description: description.into(), parameters };
    vec![
        s(
            "list_dir",
            "Lihat isi sebuah folder (relatif terhadap folder kerja). Folder ditandai dengan akhiran /.",
            json!({"type":"object","properties":{"path":{"type":"string","description":"Path folder; kosong = folder kerja"}}}),
        ),
        s(
            "read_file",
            "Baca isi file teks. Gunakan offset/limit (nomor baris) untuk file besar.",
            json!({"type":"object","properties":{"path":{"type":"string"},"offset":{"type":"integer","description":"baris awal, mulai dari 1"},"limit":{"type":"integer","description":"jumlah baris maksimum"}},"required":["path"]}),
        ),
        s(
            "make_dir",
            "Buat folder (beserta folder induknya bila belum ada). Butuh izin pengguna.",
            json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
        ),
        s(
            "write_file",
            "Buat file baru atau timpa file yang ada dengan isi lengkap. Folder induk dibuat otomatis. Butuh izin pengguna.",
            json!({"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"]}),
        ),
        s(
            "edit_file",
            "Ubah file dengan mengganti teks `old` (harus persis dan muncul tepat sekali) menjadi `new`. Butuh izin pengguna.",
            json!({"type":"object","properties":{"path":{"type":"string"},"old":{"type":"string"},"new":{"type":"string"}},"required":["path","old","new"]}),
        ),
        s(
            "delete_path",
            "Hapus file atau folder (beserta isinya). Butuh izin pengguna; gunakan dengan hati-hati.",
            json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
        ),
        s(
            "run_command",
            "Jalankan perintah shell di folder kerja (maks. 60 detik secara bawaan). Selalu butuh izin pengguna untuk setiap perintah.",
            json!({"type":"object","properties":{"command":{"type":"string"},"timeout_seconds":{"type":"integer","description":"1-300"}},"required":["command"]}),
        ),
    ]
}

pub fn system_prompt(root: &Path, extra: Option<&str>) -> String {
    let mut s = format!(
        "Kamu adalah ZVX AI CLI, asisten di terminal. Folder kerja: {}\n\
         Kamu boleh memakai tool untuk melihat, membuat, dan mengubah file atau folder di dalam folder kerja, \
         serta menjalankan perintah shell. Pengguna akan diminta izin untuk setiap aksi yang mengubah sesuatu; \
         jika ditolak, terima dengan baik dan tawarkan alternatif. Jangan mencoba menyentuh path di luar folder kerja. \
         Gunakan path relatif. Setelah selesai, jelaskan singkat apa yang kamu lakukan. \
         Balas dalam bahasa yang dipakai pengguna.",
        root.display()
    );
    if let Some(e) = extra.filter(|e| !e.trim().is_empty()) {
        s.push_str("\n\n");
        s.push_str(e.trim());
    }
    s
}

// ---------- deskripsi untuk UI ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Described {
    pub title: String,
    pub detail: Option<String>,
}

fn arg_str<'a>(call: &'a ToolCall, key: &str) -> Option<&'a str> {
    call.arguments.get(key).and_then(|v| v.as_str())
}

fn preview(text: &str, max_lines: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<String> = lines.iter().take(max_lines).map(|l| crate::util::truncate_chars(l, 160)).collect();
    if lines.len() > max_lines {
        out.push(format!("… {} baris lagi", lines.len() - max_lines));
    }
    out.join("\n")
}

pub fn describe(call: &ToolCall) -> Described {
    let path = arg_str(call, "path").unwrap_or("");
    match call.name.as_str() {
        "list_dir" => Described { title: format!("Melihat isi folder {}", if path.is_empty() { "." } else { path }), detail: None },
        "read_file" => Described { title: format!("Membaca file {path}"), detail: None },
        "make_dir" => Described { title: format!("Membuat folder {path}"), detail: None },
        "write_file" => Described {
            title: format!("Menulis file {path}"),
            detail: arg_str(call, "content").map(|c| format!("{} byte\n{}", c.len(), preview(c, 12))),
        },
        "edit_file" => Described {
            title: format!("Mengubah file {path}"),
            detail: Some(format!(
                "- {}\n+ {}",
                preview(arg_str(call, "old").unwrap_or(""), 6).replace('\n', "\n- "),
                preview(arg_str(call, "new").unwrap_or(""), 6).replace('\n', "\n+ ")
            )),
        },
        "delete_path" => Described { title: format!("MENGHAPUS {path}"), detail: Some("Tindakan ini tidak bisa dibatalkan.".into()) },
        "run_command" => Described {
            title: "Menjalankan perintah shell".into(),
            detail: Some(arg_str(call, "command").unwrap_or("").to_string()),
        },
        other => Described { title: format!("Tool tidak dikenal: {other}"), detail: None },
    }
}

// ---------- keamanan path ----------

/// Ubah path dari model menjadi path absolut yang DIJAMIN berada di dalam `root` (sudah canonical).
pub fn resolve(root: &Path, raw: &str) -> Result<PathBuf, String> {
    if raw.trim().is_empty() {
        return Err("path kosong".into());
    }
    if raw.contains('\0') {
        return Err("path tidak valid".into());
    }
    let p = Path::new(raw);
    let joined = if p.is_absolute() { p.to_path_buf() } else { root.join(p) };
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::Prefix(_) | Component::RootDir => out.push(c.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return Err("path keluar dari folder kerja".into());
                }
            }
            Component::Normal(s) => out.push(s),
        }
    }
    let outside = || format!("path di luar folder kerja ({}) — ditolak", root.display());
    if !out.starts_with(root) {
        return Err(outside());
    }
    // lawan symlink: ancestor terdekat yang ada harus tetap di dalam root setelah di-canonicalize
    let mut anc = out.clone();
    while !anc.exists() {
        if !anc.pop() {
            return Err(outside());
        }
    }
    let anc_c = anc.canonicalize().map_err(|e| format!("path tidak bisa diperiksa: {e}"))?;
    if !anc_c.starts_with(root) {
        return Err(outside());
    }
    let cfg_dir = paths::config_dir();
    let cfg_c = cfg_dir.canonicalize().unwrap_or(cfg_dir);
    if out.starts_with(&cfg_c) || anc_c.starts_with(&cfg_c) {
        return Err("folder konfigurasi ZVX (berisi kunci API) dilindungi dari tool".into());
    }
    Ok(out)
}

fn touches_git(root: &Path, p: &Path) -> bool {
    p.strip_prefix(root).map(|rel| rel.components().any(|c| c.as_os_str() == ".git")).unwrap_or(false)
}

// ---------- eksekusi ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub ok: bool,
    pub text: String,
}

fn ok(text: impl Into<String>) -> Outcome {
    Outcome { ok: true, text: text.into() }
}
fn err(text: impl Into<String>) -> Outcome {
    Outcome { ok: false, text: text.into() }
}

fn clip(s: &str) -> String {
    if s.chars().count() <= MAX_OUTPUT_CHARS {
        return s.to_string();
    }
    let head: String = s.chars().take(MAX_OUTPUT_CHARS).collect();
    format!("{head}\n… (dipotong, melebihi {MAX_OUTPUT_CHARS} karakter)")
}

pub async fn execute(call: &ToolCall, root: &Path) -> Outcome {
    if let Some(raw) = call.arguments.get("_invalid_arguments").and_then(|v| v.as_str()) {
        return err(format!("Argumen tool bukan JSON yang valid: {}", crate::util::truncate_chars(raw, 200)));
    }
    match call.name.as_str() {
        "list_dir" => list_dir(call, root),
        "read_file" => read_file(call, root),
        "make_dir" => make_dir(call, root),
        "write_file" => write_file(call, root),
        "edit_file" => edit_file(call, root),
        "delete_path" => delete_path(call, root),
        "run_command" => run_command(call, root).await,
        other => err(format!("Tool \"{other}\" tidak dikenal.")),
    }
}

fn need_path(call: &ToolCall, root: &Path, write: bool) -> Result<PathBuf, Outcome> {
    let raw = arg_str(call, "path").ok_or_else(|| err("Argumen \"path\" wajib diisi (string)."))?;
    let p = resolve(root, raw).map_err(err)?;
    if write && touches_git(root, &p) {
        return Err(err("Folder .git dilindungi dari perubahan oleh tool."));
    }
    Ok(p)
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).map(|r| if r.as_os_str().is_empty() { ".".to_string() } else { r.display().to_string() }).unwrap_or_else(|_| p.display().to_string())
}

fn list_dir(call: &ToolCall, root: &Path) -> Outcome {
    let raw = arg_str(call, "path").filter(|p| !p.trim().is_empty()).unwrap_or(".");
    let p = match resolve(root, raw) {
        Ok(p) => p,
        Err(e) => return err(e),
    };
    let rd = match std::fs::read_dir(&p) {
        Ok(r) => r,
        Err(e) => return err(format!("Tidak bisa membaca folder {}: {e}", rel(root, &p))),
    };
    let mut entries: Vec<(bool, String)> = rd
        .flatten()
        .map(|e| {
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            (is_dir, e.file_name().to_string_lossy().to_string())
        })
        .collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let total = entries.len();
    let mut lines: Vec<String> = entries.into_iter().take(MAX_LIST).map(|(d, n)| if d { format!("{n}/") } else { n }).collect();
    if total > MAX_LIST {
        lines.push(format!("… {} entri lagi", total - MAX_LIST));
    }
    if lines.is_empty() {
        return ok(format!("{} kosong.", rel(root, &p)));
    }
    ok(lines.join("\n"))
}

fn read_file(call: &ToolCall, root: &Path) -> Outcome {
    let p = match need_path(call, root, false) {
        Ok(p) => p,
        Err(o) => return o,
    };
    let meta = match std::fs::metadata(&p) {
        Ok(m) => m,
        Err(e) => return err(format!("Tidak bisa membuka {}: {e}", rel(root, &p))),
    };
    if meta.is_dir() {
        return err(format!("{} adalah folder; pakai list_dir.", rel(root, &p)));
    }
    if meta.len() > MAX_READ_BYTES {
        return err(format!("File terlalu besar ({} byte, batas {MAX_READ_BYTES}).", meta.len()));
    }
    let text = match std::fs::read(&p).map(String::from_utf8) {
        Ok(Ok(t)) => t,
        Ok(Err(_)) => return err("File bukan teks UTF-8 (kemungkinan biner)."),
        Err(e) => return err(format!("Gagal membaca: {e}")),
    };
    let offset = call.arguments.get("offset").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
    let limit = call.arguments.get("limit").and_then(|v| v.as_u64()).map(|l| l as usize);
    let lines: Vec<&str> = text.lines().collect();
    let slice: Vec<&str> = lines.iter().skip(offset - 1).take(limit.unwrap_or(usize::MAX)).copied().collect();
    let mut out = slice.join("\n");
    if offset > 1 || limit.is_some() {
        out = format!("[baris {}–{} dari {}]\n{}", offset, offset + slice.len().saturating_sub(1), lines.len(), out);
    }
    ok(clip(&out))
}

fn make_dir(call: &ToolCall, root: &Path) -> Outcome {
    let p = match need_path(call, root, true) {
        Ok(p) => p,
        Err(o) => return o,
    };
    if p.is_file() {
        return err(format!("{} sudah ada sebagai file.", rel(root, &p)));
    }
    let existed = p.is_dir();
    match std::fs::create_dir_all(&p) {
        Ok(()) if existed => ok(format!("Folder {} sudah ada.", rel(root, &p))),
        Ok(()) => ok(format!("Folder {} dibuat.", rel(root, &p))),
        Err(e) => err(format!("Gagal membuat folder: {e}")),
    }
}

fn write_file(call: &ToolCall, root: &Path) -> Outcome {
    let p = match need_path(call, root, true) {
        Ok(p) => p,
        Err(o) => return o,
    };
    let Some(content) = arg_str(call, "content") else {
        return err("Argumen \"content\" wajib diisi (string).");
    };
    if content.len() > MAX_WRITE_BYTES {
        return err(format!("Isi terlalu besar ({} byte, batas {MAX_WRITE_BYTES}).", content.len()));
    }
    if p.is_dir() {
        return err(format!("{} adalah folder.", rel(root, &p)));
    }
    let existed = p.exists();
    if let Some(parent) = p.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            return err(format!("Gagal membuat folder induk: {e}"));
        }
    }
    match std::fs::write(&p, content) {
        Ok(()) => ok(format!("{} {} ({} byte).", if existed { "Menimpa" } else { "Membuat" }, rel(root, &p), content.len())),
        Err(e) => err(format!("Gagal menulis: {e}")),
    }
}

fn edit_file(call: &ToolCall, root: &Path) -> Outcome {
    let p = match need_path(call, root, true) {
        Ok(p) => p,
        Err(o) => return o,
    };
    let (Some(old), Some(new)) = (arg_str(call, "old"), arg_str(call, "new")) else {
        return err("Argumen \"old\" dan \"new\" wajib diisi (string).");
    };
    if old.is_empty() {
        return err("\"old\" tidak boleh kosong.");
    }
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) => return err(format!("Tidak bisa membaca {}: {e}", rel(root, &p))),
    };
    match text.matches(old).count() {
        0 => err("Teks \"old\" tidak ditemukan di file. Baca file dulu lalu salin persis."),
        1 => match std::fs::write(&p, text.replacen(old, new, 1)) {
            Ok(()) => ok(format!("{} diubah.", rel(root, &p))),
            Err(e) => err(format!("Gagal menulis: {e}")),
        },
        n => err(format!("Teks \"old\" muncul {n} kali; sertakan lebih banyak konteks agar unik.")),
    }
}

fn delete_path(call: &ToolCall, root: &Path) -> Outcome {
    let p = match need_path(call, root, true) {
        Ok(p) => p,
        Err(o) => return o,
    };
    if p == root {
        return err("Folder kerja tidak boleh dihapus.");
    }
    let r = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
    match r {
        Ok(()) => ok(format!("{} dihapus.", rel(root, &p))),
        Err(e) => err(format!("Gagal menghapus: {e}")),
    }
}

async fn run_command(call: &ToolCall, root: &Path) -> Outcome {
    let Some(cmd) = arg_str(call, "command").filter(|c| !c.trim().is_empty()) else {
        return err("Argumen \"command\" wajib diisi (string).");
    };
    let secs = call.arguments.get("timeout_seconds").and_then(|v| v.as_u64()).unwrap_or(60).clamp(1, 300);
    let child = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn();
    let child = match child {
        Ok(c) => c,
        Err(e) => return err(format!("Gagal menjalankan shell: {e}")),
    };
    match tokio::time::timeout(Duration::from_secs(secs), child.wait_with_output()).await {
        Err(_) => err(format!("Perintah dihentikan setelah {secs} detik.")),
        Ok(Err(e)) => err(format!("Gagal menunggu perintah: {e}")),
        Ok(Ok(out)) => {
            let mut text = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr);
            if !stderr.trim().is_empty() {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push_str("[stderr]\n");
                text.push_str(&stderr);
            }
            let code = out.status.code().map(|c| c.to_string()).unwrap_or_else(|| "sinyal".into());
            let text = clip(text.trim_end());
            let body = if text.is_empty() { format!("(tanpa keluaran) kode keluar: {code}") } else { format!("{text}\n[kode keluar: {code}]") };
            Outcome { ok: out.status.success(), text: body }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: Value) -> ToolCall {
        ToolCall { id: "c1".into(), name: name.into(), arguments: args, signature: None }
    }
    fn root() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let r = d.path().canonicalize().unwrap();
        (d, r)
    }
    fn run(c: &ToolCall, r: &Path) -> Outcome {
        tokio::runtime::Runtime::new().unwrap().block_on(execute(c, r))
    }

    #[test]
    fn make_dir_write_edit_read_list_delete_roundtrip() {
        let (_d, r) = root();
        assert!(run(&call("make_dir", json!({"path": "src/baru"})), &r).ok);
        assert!(r.join("src/baru").is_dir());
        assert!(run(&call("make_dir", json!({"path": "src/baru"})), &r).text.contains("sudah ada"));

        let w = run(&call("write_file", json!({"path": "src/baru/a.txt", "content": "halo\ndunia\n"})), &r);
        assert!(w.ok && w.text.contains("Membuat"), "{w:?}");
        assert!(run(&call("write_file", json!({"path": "src/baru/a.txt", "content": "x"})), &r).text.contains("Menimpa"));
        run(&call("write_file", json!({"path": "src/baru/a.txt", "content": "halo\ndunia\n"})), &r);

        assert!(run(&call("edit_file", json!({"path": "src/baru/a.txt", "old": "dunia", "new": "ZVX"})), &r).ok);
        assert_eq!(std::fs::read_to_string(r.join("src/baru/a.txt")).unwrap(), "halo\nZVX\n");
        assert!(run(&call("edit_file", json!({"path": "src/baru/a.txt", "old": "tidak ada", "new": "x"})), &r).text.contains("tidak ditemukan"));
        std::fs::write(r.join("dup.txt"), "aa aa").unwrap();
        assert!(run(&call("edit_file", json!({"path": "dup.txt", "old": "aa", "new": "b"})), &r).text.contains("2 kali"));

        let rd = run(&call("read_file", json!({"path": "src/baru/a.txt", "offset": 2, "limit": 1})), &r);
        assert!(rd.ok && rd.text.contains("ZVX") && rd.text.contains("[baris 2"), "{rd:?}");
        let ls = run(&call("list_dir", json!({"path": "src"})), &r);
        assert_eq!(ls.text, "baru/");
        assert!(run(&call("delete_path", json!({"path": "src"})), &r).ok);
        assert!(!r.join("src").exists());
    }

    #[test]
    fn paths_cannot_escape_the_working_directory() {
        let (_d, r) = root();
        for bad in ["../luar", "a/../../luar", "/etc/passwd", "/tmp/zvx-luar"] {
            let o = run(&call("write_file", json!({"path": bad, "content": "x"})), &r);
            assert!(!o.ok && o.text.contains("luar"), "{bad} → {o:?}");
        }
        assert!(!run(&call("read_file", json!({"path": "../../etc/passwd"})), &r).ok);
        assert!(run(&call("make_dir", json!({"path": r.join("mutlak-di-dalam").to_str().unwrap()})), &r).ok);
        assert!(!run(&call("delete_path", json!({"path": "."})), &r).ok || r.exists());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_escape_is_blocked() {
        let (_d, r) = root();
        let (_d2, outside) = root();
        std::os::unix::fs::symlink(&outside, r.join("pintu")).unwrap();
        let o = run(&call("write_file", json!({"path": "pintu/rahasia.txt", "content": "x"})), &r);
        assert!(!o.ok, "{o:?}");
        assert!(!outside.join("rahasia.txt").exists());
    }

    #[test]
    fn git_directory_and_zvx_config_are_protected() {
        let (_d, r) = root();
        std::fs::create_dir(r.join(".git")).unwrap();
        let o = run(&call("write_file", json!({"path": ".git/config", "content": "x"})), &r);
        assert!(!o.ok && o.text.contains(".git"));
        let cfg = r.join("cfg");
        std::fs::create_dir(&cfg).unwrap();
        std::fs::write(cfg.join("auth.toml"), "[keys]\nx='rahasia'").unwrap();
        std::env::set_var("ZVX_CONFIG_DIR", &cfg);
        let o = run(&call("read_file", json!({"path": "cfg/auth.toml"})), &r);
        std::env::remove_var("ZVX_CONFIG_DIR");
        assert!(!o.ok && o.text.contains("dilindungi"), "{o:?}");
        assert!(!o.text.contains("rahasia"));
    }

    #[test]
    fn invalid_arguments_and_unknown_tools_report_errors() {
        let (_d, r) = root();
        assert!(run(&call("make_dir", json!({})), &r).text.contains("wajib"));
        assert!(run(&call("make_dir", json!({"_invalid_arguments": "{rusak"})), &r).text.contains("bukan JSON"));
        assert!(run(&call("hapus_semua", json!({})), &r).text.contains("tidak dikenal"));
        assert!(run(&call("read_file", json!({"path": "tidak-ada.txt"})), &r).text.contains("Tidak bisa"));
    }

    #[test]
    fn run_command_captures_output_exit_code_and_timeout() {
        let (_d, r) = root();
        let o = run(&call("run_command", json!({"command": "echo halo; echo galat >&2; pwd"})), &r);
        assert!(o.ok && o.text.contains("halo") && o.text.contains("[stderr]") && o.text.contains(r.to_str().unwrap()), "{o:?}");
        let o = run(&call("run_command", json!({"command": "exit 3"})), &r);
        assert!(!o.ok && o.text.contains("kode keluar: 3"));
        let o = run(&call("run_command", json!({"command": "sleep 5", "timeout_seconds": 1})), &r);
        assert!(!o.ok && o.text.contains("dihentikan"), "{o:?}");
    }

    #[test]
    fn permission_defaults_and_overrides() {
        let mut cfg = Config::default();
        assert_eq!(mode_for(&cfg, "read_file"), Mode::Allow);
        assert_eq!(mode_for(&cfg, "make_dir"), Mode::Ask);
        assert_eq!(mode_for(&cfg, "run_command"), Mode::Ask);
        assert_eq!(mode_for(&cfg, "tidak_ada"), Mode::Deny);
        cfg.permission.insert("make_dir".into(), "allow".into());
        cfg.permission.insert("read_file".into(), "deny".into());
        cfg.permission.insert("write_file".into(), "salah".into());
        assert_eq!(mode_for(&cfg, "make_dir"), Mode::Allow);
        assert_eq!(mode_for(&cfg, "read_file"), Mode::Deny);
        assert_eq!(mode_for(&cfg, "write_file"), Mode::Ask, "nilai tak valid jatuh ke bawaan");
        assert_eq!(Mode::Allow.next().next().next(), Mode::Allow);
    }

    #[test]
    fn descriptions_are_human_readable() {
        let d = describe(&call("make_dir", json!({"path": "proyek/baru"})));
        assert_eq!(d.title, "Membuat folder proyek/baru");
        let d = describe(&call("run_command", json!({"command": "ls -la"})));
        assert_eq!(d.detail.as_deref(), Some("ls -la"));
        let d = describe(&call("write_file", json!({"path": "a.txt", "content": "satu\ndua"})));
        assert!(d.detail.unwrap().contains("satu"));
        assert_eq!(specs().len(), TOOLS.len());
        assert!(specs().iter().all(|s| s.parameters["type"] == "object"));
    }
}
