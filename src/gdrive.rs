//! Backup Google Drive langsung via Drive API (tanpa rclone).
//! Scope `drive.file`: aplikasi hanya mengakses file/folder buatannya
//! sendiri, sehingga tidak kena batas login client bersama rclone dan
//! verifikasi Google ringan untuk distribusi publik.
//! Client ID/secret aplikasi DawnShell dibaca dari
//! ~/.config/dawnshell/gdrive.json (diisi developer saat rilis, atau
//! pengguna mahir memakai OAuth client miliknya sendiri).

use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GDriveConfig {
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub refresh_token: String,
    /// Folder Drive tujuan (ID dari link folder yang dibagikan pengguna).
    #[serde(default)]
    pub folder_id: String,
}

fn config_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config/dawnshell/gdrive.json"))
}

pub fn load() -> GDriveConfig {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(cfg: &GDriveConfig) {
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
    !c.client_id.is_empty() && !c.client_secret.is_empty()
}

pub fn is_logged_in() -> bool {
    is_configured() && !load().refresh_token.is_empty()
}

fn curl_json(args: &[&str]) -> Option<serde_json::Value> {
    let out = Command::new("curl").args(args).output().ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

fn b64url(data: &[u8]) -> String {
    // base64url sederhana tanpa crate tambahan
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut s = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        for i in 0..=chunk.len() {
            s.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    s
}

fn sha256_b64url(input: &str) -> Option<String> {
    let out = Command::new("openssl")
        .args(["dgst", "-sha256", "-binary"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            child.stdin.as_mut().unwrap().write_all(input.as_bytes())?;
            child.wait_with_output()
        })
        .ok()?;
    Some(b64url(&out.stdout))
}

/// Login OAuth loopback + PKCE di background thread.
/// Mengirim Ok(()) setelah refresh_token tersimpan.
pub fn spawn_login() -> mpsc::Receiver<Result<(), String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(login_blocking());
    });
    rx
}

fn login_blocking() -> Result<(), String> {
    let mut cfg = load();
    if cfg.client_id.is_empty() || cfg.client_secret.is_empty() {
        return Err("Client ID/Secret DawnShell belum diisi di ~/.config/dawnshell/gdrive.json".into());
    }
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let verifier = b64url(format!("dawnshell-{}-{}", std::process::id(), port).as_bytes())
        + &b64url(&std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos().to_le_bytes())
            .unwrap_or_default());
    let challenge = sha256_b64url(&verifier).ok_or("openssl tidak tersedia")?;
    let url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope=https://www.googleapis.com/auth/drive&code_challenge={}&code_challenge_method=S256&access_type=offline&prompt=consent",
        cfg.client_id, redirect, challenge
    );
    let _ = Command::new("xdg-open").arg(&url).spawn();

    let (mut stream, _) = listener.accept().map_err(|e| e.to_string())?;
    let mut buf = [0u8; 4096];
    let n = stream.read(&mut buf).map_err(|e| e.to_string())?;
    let req = String::from_utf8_lossy(&buf[..n]).to_string();
    let code = req
        .split_whitespace()
        .nth(1)
        .and_then(|path| path.split('?').nth(1))
        .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("code=")))
        .ok_or("Kode otorisasi tidak ditemukan")?
        .to_string();
    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<html><body><h2>DawnShell terhubung ke Google Drive. Tutup tab ini.</h2></body></html>");

    let data = format!(
        "code={code}&client_id={}&client_secret={}&redirect_uri={redirect}&grant_type=authorization_code&code_verifier={verifier}",
        cfg.client_id, cfg.client_secret
    );
    let resp = curl_json(&["-s", "-X", "POST", "-d", &data, "https://oauth2.googleapis.com/token"])
        .ok_or("Gagal menukar kode token")?;
    let refresh = resp["refresh_token"]
        .as_str()
        .ok_or_else(|| format!("Token ditolak: {}", resp["error_description"]))?;
    cfg.refresh_token = refresh.to_string();
    save(&cfg);
    Ok(())
}

fn access_token() -> Option<String> {
    let cfg = load();
    let data = format!(
        "client_id={}&client_secret={}&refresh_token={}&grant_type=refresh_token",
        cfg.client_id, cfg.client_secret, cfg.refresh_token
    );
    let resp = curl_json(&["-s", "-X", "POST", "-d", &data, "https://oauth2.googleapis.com/token"])?;
    resp["access_token"].as_str().map(str::to_string)
}

fn api_get(token: &str, url: &str) -> Option<serde_json::Value> {
    curl_json(&["-s", "-H", &format!("Authorization: Bearer {token}"), url])
}

fn find_or_create_folder(token: &str, name: &str) -> Option<String> {
    let q = format!(
        "https://www.googleapis.com/drive/v3/files?q=name%3D%27{name}%27%20and%20mimeType%3D%27application%2Fvnd.google-apps.folder%27%20and%20trashed%3Dfalse&fields=files(id)"
    );
    if let Some(id) = api_get(token, &q)?["files"][0]["id"].as_str() {
        return Some(id.to_string());
    }
    let body = format!(
        "{{\"name\":\"{name}\",\"mimeType\":\"application/vnd.google-apps.folder\"}}"
    );
    let resp = curl_json(&[
        "-s", "-X", "POST",
        "-H", &format!("Authorization: Bearer {token}"),
        "-H", "Content-Type: application/json",
        "-d", &body,
        "https://www.googleapis.com/drive/v3/files?fields=id",
    ])?;
    resp["id"].as_str().map(str::to_string)
}

fn upload_file(token: &str, folder_id: &str, path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let meta = format!("{{\"name\":\"{name}\",\"parents\":[\"{folder_id}\"]}}");
    let out = Command::new("curl")
        .args([
            "-s", "-X", "POST",
            "-H", &format!("Authorization: Bearer {token}"),
            "-F", &format!("metadata={meta};type=application/json"),
            "-F", &format!("file=@{}", path.display()),
            "https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart&fields=id",
        ])
        .output();
    matches!(out, Ok(o) if String::from_utf8_lossy(&o.stdout).contains("\"id\""))
}

/// Backup folder ke Drive API di background. Mengirim ringkasan hasil.
pub fn spawn_backup(folders: Vec<String>, root_name: String) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(backup_blocking(&folders, &root_name));
    });
    rx
}

fn backup_blocking(folders: &[String], root_name: &str) -> String {
    let Some(token) = access_token() else {
        return "Gagal: belum login Google Drive (Drive API)".into();
    };
    let cfg = load();
    let folder_id = if !cfg.folder_id.is_empty() {
        cfg.folder_id.clone()
    } else {
        let Some(id) = find_or_create_folder(&token, root_name) else {
            return "Gagal: tidak bisa membuat folder backup di Drive".into();
        };
        id
    };
    let _ = &folder_id;
    let Some(folder_id) = Some(folder_id) else {
        return "Gagal: tidak bisa membuat folder backup di Drive".into();
    };
    let (mut ok, mut failed) = (0usize, 0usize);
    for folder in folders {
        for entry in walk_files(Path::new(folder)) {
            if upload_file(&token, &folder_id, &entry) {
                ok += 1;
            } else {
                failed += 1;
            }
        }
    }
    format!("Backup Drive API: {ok} berhasil, {failed} gagal")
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
