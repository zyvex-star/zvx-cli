//! Salin teks ke clipboard: Termux, Wayland, X11, macOS; cadangan OSC 52 (banyak terminal modern).

use crate::util::base64;
use std::io::Write;
use std::process::{Command, Stdio};

fn try_cmd(prog: &str, args: &[&str], text: &str) -> bool {
    let Ok(mut child) = Command::new(prog).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        if stdin.write_all(text.as_bytes()).is_err() {
            return false;
        }
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

/// Mengembalikan nama metode yang berhasil dipakai.
pub fn copy(text: &str) -> Result<&'static str, String> {
    let candidates: [(&str, &[&str], &str); 5] = [
        ("termux-clipboard-set", &[], "termux"),
        ("wl-copy", &[], "wl-copy"),
        ("xclip", &["-selection", "clipboard"], "xclip"),
        ("xsel", &["--clipboard", "--input"], "xsel"),
        ("pbcopy", &[], "pbcopy"),
    ];
    for (prog, args, label) in candidates {
        if try_cmd(prog, args, text) {
            return Ok(label);
        }
    }
    // OSC 52: dibatasi agar tidak membanjiri terminal.
    if text.len() <= 100_000 {
        let seq = format!("\x1b]52;c;{}\x07", base64(text.as_bytes()));
        let mut out = std::io::stdout();
        if out.write_all(seq.as_bytes()).and_then(|_| out.flush()).is_ok() {
            return Ok("osc52");
        }
    }
    Err("Tidak ada alat clipboard. Di Termux: pkg install termux-api".to_string())
}

/// Ambil blok kode terakhir dari teks Markdown (tanpa pagar ```).
pub fn last_code_block(md: &str) -> Option<String> {
    let mut blocks: Vec<String> = Vec::new();
    let mut cur: Option<Vec<&str>> = None;
    for line in md.lines() {
        if line.trim_start().starts_with("```") {
            match cur.take() {
                Some(buf) => blocks.push(buf.join("\n")),
                None => cur = Some(Vec::new()),
            }
        } else if let Some(buf) = cur.as_mut() {
            buf.push(line);
        }
    }
    blocks.pop()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_last_code_block() {
        let md = "teks\n```rust\nfn a() {}\n```\nlagi\n```\nprintln!(1);\nx\n```\nakhir";
        assert_eq!(last_code_block(md).as_deref(), Some("println!(1);\nx"));
        assert_eq!(last_code_block("tanpa kode"), None);
    }
}
