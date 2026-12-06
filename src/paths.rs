//! Lokasi file ZVX. Dapat dialihkan lewat ZVX_CONFIG_DIR / ZVX_DATA_DIR (dipakai tes).

use std::path::PathBuf;

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("ZVX_CONFIG_DIR") {
        return PathBuf::from(d);
    }
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(x).join("zvx");
    }
    home().join(".config").join("zvx")
}

pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("ZVX_DATA_DIR") {
        return PathBuf::from(d);
    }
    if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(x).join("zvx");
    }
    home().join(".local").join("share").join("zvx")
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.toml")
}
pub fn auth_file() -> PathBuf {
    config_dir().join("auth.toml")
}
pub fn commands_dir() -> PathBuf {
    config_dir().join("commands")
}
pub fn sessions_dir() -> PathBuf {
    data_dir().join("sessions")
}
