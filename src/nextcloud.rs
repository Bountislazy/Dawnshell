//! Backup Nextcloud via WebDAV + app password (pengguna membuat
//! app password di pengaturan keamanan Nextcloud-nya).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NextcloudConfig {
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub app_password: String,
}

fn config_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config/dawnshell/nextcloud.json"))
}

pub fn load() -> NextcloudConfig {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(cfg: &NextcloudConfig) {
    if let Some(p) = config_path() {
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(s) = serde_json::to_string_pretty(cfg) {
            let _ = std::fs::write(p, s);
        }
    }
}

pub fn is_configured() -> bool {
    let c = load();
    !c.server.is_empty() && !c.username.is_empty() && !c.app_password.is_empty()
}

fn dav_base(cfg: &NextcloudConfig) -> String {
    format!(
        "{}/remote.php/dav/files/{}",
        cfg.server.trim_end_matches('/'),
        cfg.username
    )
}

pub fn validate(cfg: &NextcloudConfig) -> Result<(), String> {
    let out = Command::new("curl")
        .args([
            "-s", "-o", "/dev/null", "-w", "%{http_code}",
            "-X", "PROPFIND", "-H", "Depth: 0",
            "-u", &format!("{}:{}", cfg.username, cfg.app_password),
            &dav_base(cfg),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    let code = String::from_utf8_lossy(&out.stdout).to_string();
    if code.starts_with('2') {
        Ok(())
    } else {
        Err(format!("Nextcloud menolak (HTTP {code}). Periksa server, username, dan app password."))
    }
}

fn mkcol(cfg: &NextcloudConfig, url: &str) {
    let _ = Command::new("curl")
        .args([
            "-s", "-o", "/dev/null", "-X", "MKCOL",
            "-u", &format!("{}:{}", cfg.username, cfg.app_password),
            url,
        ])
        .output();
}

fn upload(cfg: &NextcloudConfig, path: &Path, url: &str) -> bool {
    let out = Command::new("curl")
        .args([
            "-s", "-o", "/dev/null", "-w", "%{http_code}",
            "-u", &format!("{}:{}", cfg.username, cfg.app_password),
            "-T",
        ])
        .arg(path)
        .arg(url)
        .output();
    matches!(out, Ok(o) if String::from_utf8_lossy(&o.stdout).starts_with('2'))
}

pub fn spawn_backup(folders: Vec<String>, prefix: String) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let cfg = load();
        let base = dav_base(&cfg);
        let root = format!("{base}/{}", prefix.trim_matches('/'));
        mkcol(&cfg, &root);
        let (mut ok, mut failed) = (0usize, 0usize);
        for folder in &folders {
            let base_dir = Path::new(folder);
            for file in walk_files(base_dir) {
                let rel = file.strip_prefix(base_dir).unwrap_or(&file);
                // Buat subfolder bertingkat bila perlu
                let mut dir_url = root.clone();
                if let Some(parent) = rel.parent() {
                    for part in parent.components() {
                        dir_url = format!("{dir_url}/{}", part.as_os_str().to_string_lossy());
                        mkcol(&cfg, &dir_url);
                    }
                }
                let url = format!("{root}/{}", rel.display());
                if upload(&cfg, &file, &url) { ok += 1; } else { failed += 1; }
            }
        }
        let _ = tx.send(format!("Backup Nextcloud: {ok} berhasil, {failed} gagal"));
    });
    rx
}

fn walk_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if dir.is_file() { out.push(dir.to_path_buf()); return out; }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() { out.extend(walk_files(&p)); }
            else if p.is_file() { out.push(p); }
        }
    }
    out
}
