//! Backup Dropbox via API token (pengguna membuat token di
//! dropbox.com/developers, menempelnya ke shell, lalu sinkronisasi).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DropboxConfig {
    #[serde(default)]
    pub access_token: String,
}

fn config_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config/dawnshell/dropbox.json"))
}

pub fn load() -> DropboxConfig {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(cfg: &DropboxConfig) {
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
    !load().access_token.is_empty()
}

pub fn validate(token: &str) -> Result<String, String> {
    let out = Command::new("curl")
        .args([
            "-s", "-X", "POST",
            "-H", &format!("Authorization: Bearer {token}"),
            "-H", "Content-Type: application/json",
            "-d", "null",
            "https://api.dropboxapi.com/2/users/get_current_account",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|_| "Respons Dropbox tidak valid".to_string())?;
    if let Some(email) = v["email"].as_str() {
        Ok(email.to_string())
    } else {
        Err(format!("API key Dropbox ditolak: {}", v["error_summary"].as_str().unwrap_or("token tidak valid"))) 
    }
}

fn upload(token: &str, path: &Path, dest: &str) -> bool {
    let arg = format!(
        "{{\"path\":\"{dest}\",\"mode\":\"overwrite\",\"mute\":true}}"
    );
    let out = Command::new("curl")
        .args([
            "-s", "-X", "POST",
            "-H", &format!("Authorization: Bearer {token}"),
            "-H", "Content-Type: application/octet-stream",
            "-H", &format!("Dropbox-API-Arg: {arg}"),
            "--data-binary",
        ])
        .arg(format!("@{}", path.display()))
        .arg("https://content.dropboxapi.com/2/files/upload")
        .output();
    matches!(out, Ok(o) if String::from_utf8_lossy(&o.stdout).contains("\"id\""))
}

pub fn spawn_backup(folders: Vec<String>, prefix: String) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let cfg = load();
        let (mut ok, mut failed) = (0usize, 0usize);
        for folder in &folders {
            let base = Path::new(folder);
            for file in walk_files(base) {
                let rel = file.strip_prefix(base).unwrap_or(&file);
                let dest = format!("/{}/{}", prefix.trim_matches('/'), rel.display());
                if upload(&cfg.access_token, &file, &dest) { ok += 1; } else { failed += 1; }
            }
        }
        let _ = tx.send(format!("Backup Dropbox: {ok} berhasil, {failed} gagal"));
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
