//! Backup S3-compatible (Cloudflare R2, Backblaze B2, Wasabi, MinIO).
//! Pengguna login ke platformnya, membuat API key (access key + secret),
//! menyimpannya di shell, lalu sinkronisasi memakai SigV4 via curl.
#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct S3Config {
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub bucket: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub access_key: String,
    #[serde(default)]
    pub secret_key: String,
}

fn config_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config/dawnshell/s3.json"))
}

pub fn load() -> S3Config {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(cfg: &S3Config) {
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
    !c.endpoint.is_empty() && !c.bucket.is_empty() && !c.access_key.is_empty() && !c.secret_key.is_empty()
}

fn upload(cfg: &S3Config, path: &Path, key: &str) -> bool {
    let region = if cfg.region.is_empty() { "auto" } else { &cfg.region };
    let url = format!(
        "{}/{}/{}",
        cfg.endpoint.trim_end_matches('/'),
        cfg.bucket,
        key
    );
    let out = Command::new("curl")
        .args([
            "-s", "-o", "/dev/null", "-w", "%{http_code}",
            "--aws-sigv4", &format!("aws:amz:{region}:s3"),
            "--user", &format!("{}:{}", cfg.access_key, cfg.secret_key),
            "-T",
        ])
        .arg(path)
        .arg(&url)
        .output();
    matches!(out, Ok(o) if String::from_utf8_lossy(&o.stdout).starts_with('2'))
}

pub fn spawn_backup(folders: Vec<String>, prefix: String) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let cfg = load();
        if !is_configured() {
            let _ = tx.send("Isi API key S3 dulu, lalu simpan.".into());
            return;
        }
        let (mut ok, mut failed) = (0usize, 0usize);
        for folder in &folders {
            let base = Path::new(folder);
            for file in walk_files(base) {
                let rel = file.strip_prefix(base).unwrap_or(&file);
                let key = format!("{}/{}", prefix.trim_matches('/'), rel.display());
                if upload(&cfg, &file, &key) {
                    ok += 1;
                } else {
                    failed += 1;
                }
            }
        }
        let _ = tx.send(format!("Backup S3: {ok} berhasil, {failed} gagal"));
    });
    rx
}

fn walk_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if dir.is_file() {
        out.push(dir.to_path_buf());
        return out;
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk_files(&p));
            } else if p.is_file() {
                out.push(p);
            }
        }
    }
    out
}
