use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn now_nanos() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

/// "baru saja", "5 mnt lalu", "3 jam lalu", "2 hari lalu".
pub fn rel_time(then: u64, now: u64) -> String {
    let d = now.saturating_sub(then);
    match d {
        0..=59 => "baru saja".to_string(),
        60..=3599 => format!("{} mnt lalu", d / 60),
        3600..=86399 => format!("{} jam lalu", d / 3600),
        86400..=2_591_999 => format!("{} hari lalu", d / 86400),
        _ => format!("{} bln lalu", d / 2_592_000),
    }
}

/// Potong berdasarkan jumlah karakter (bukan byte), tambah "…" bila terpotong.
pub fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub fn base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18 & 63) as usize] as char);
        out.push(T[(n >> 12 & 63) as usize] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6 & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
    }
    out
}

/// Ganti kemunculan rahasia (mis. kunci API) dengan ***, agar tak pernah muncul di galat/log.
pub fn redact(text: &str, secret: Option<&str>) -> String {
    match secret {
        Some(s) if s.len() >= 6 => text.replace(s, "***"),
        _ => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel_time_buckets() {
        assert_eq!(rel_time(100, 130), "baru saja");
        assert_eq!(rel_time(0, 300), "5 mnt lalu");
        assert_eq!(rel_time(0, 7200), "2 jam lalu");
        assert_eq!(rel_time(0, 3 * 86400), "3 hari lalu");
    }

    #[test]
    fn truncate_is_char_safe() {
        assert_eq!(truncate_chars("héllo wörld", 5), "héll…");
        assert_eq!(truncate_chars("ok", 5), "ok");
    }

    #[test]
    fn base64_matches_rfc() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn redact_hides_secret() {
        assert_eq!(redact("bad key sk-abcdef123 here", Some("sk-abcdef123")), "bad key *** here");
        assert_eq!(redact("short", Some("ab")), "short");
    }
}
