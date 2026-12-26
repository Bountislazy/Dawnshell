use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, OnceLock};
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    #[default]
    Copy,
    Sync,
    Bisync,
}

impl SyncMode {
    pub fn as_rclone_cmd(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Sync => "sync",
            Self::Bisync => "bisync",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Copy => "Backup (Copy)",
            Self::Sync => "Mirror (Sync)",
            Self::Bisync => "2 Arah (Bisync)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_remote_name")]
    pub remote_name: String,
    #[serde(default = "default_remote_root")]
    pub remote_root: String,
    #[serde(default)]
    pub mode: SyncMode,
    #[serde(default)]
    pub interval_mins: u32,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub last_sync: Option<String>,
    #[serde(default)]
    pub last_status: Option<String>,
}

fn default_remote_name() -> String {
    "gdrive".to_string()
}

fn default_remote_root() -> String {
    "DawnShell-Backup".to_string()
}

impl Default for CloudConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            remote_name: default_remote_name(),
            remote_root: default_remote_root(),
            mode: SyncMode::Copy,
            interval_mins: 0,
            folders: Vec::new(),
            last_sync: None,
            last_status: None,
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum SyncEvent {
    Started(usize),
    Finished { ok: usize, failed: usize, summary: String },
}

fn config_path() -> Option<PathBuf> {
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("dawnshell/cloud.json"))
}

pub fn load_config() -> CloudConfig {
    let Some(p) = config_path() else {
        return CloudConfig::default();
    };
    let Ok(txt) = fs::read_to_string(p) else {
        return CloudConfig::default();
    };
    serde_json::from_str(&txt).unwrap_or_default()
}

pub fn save_config(cfg: &CloudConfig) {
    let Some(p) = config_path() else {
        return;
    };
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(p, json);
    }
}

pub fn is_rclone_installed() -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| dir.join("rclone").is_file())
    })
}

pub fn list_remotes() -> Vec<String> {
    if !is_rclone_installed() {
        return Vec::new();
    }
    let Ok(out) = Command::new("rclone")
        .arg("listremotes")
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().trim_end_matches(':').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn is_connected(remote_name: &str) -> bool {
    if !list_remotes().iter().any(|r| r == remote_name) {
        return false;
    }
    // Remote ada belum tentu token OAuth ada: cek rclone.conf
    let conf = std::env::var("HOME")
        .map(|h| PathBuf::from(h).join(".config/rclone/rclone.conf"))
        .unwrap_or_default();
    let Ok(text) = std::fs::read_to_string(conf) else {
        return false;
    };
    let mut in_section = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_section = line == format!("[{remote_name}]");
        } else if in_section {
            if let Some(tok) = line.strip_prefix("token") {
                let tok = tok.trim().trim_start_matches('=').trim();
                return tok.len() > 10;
            }
        }
    }
    false
}

/// Hubungkan ulang OAuth remote yang tokennya kosong/kedaluwarsa.
#[allow(dead_code)]
pub fn launch_reconnect(remote_name: &str) -> Result<(), String> {
    if !is_rclone_installed() {
        return Err("rclone belum terpasang".to_string());
    }
    let script = format!(
        "echo '=== Menghubungkan ulang Google Drive ({remote_name}) ==='; \
         rclone config reconnect '{remote_name}:'; \
         echo ''; echo 'Selesai! Tutup jendela ini lalu kembali ke DawnShell.'; \
         read -r -p 'Tekan Enter untuk menutup...'"
    );
    for (term, args) in [
        ("kitty", vec!["-e", "sh", "-c", &script]),
        ("alacritty", vec!["-e", "sh", "-c", &script]),
        ("foot", vec!["sh", "-c", &script]),
        ("wezterm", vec!["start", "--", "sh", "-c", &script]),
    ] {
        if Command::new(term)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
    }
    Err("Tidak menemukan terminal".to_string())
}

/// Buka login OAuth resmi Google Drive via `rclone config create` di jendela terminal
/// agar browser terbuka aman dan token disimpan di `~/.config/rclone/rclone.conf`.
pub fn launch_google_drive_login(remote_name: &str) -> Result<(), String> {
    if !is_rclone_installed() {
        return Err("rclone belum terpasang. Jalankan: sudo pacman -S rclone".to_string());
    }
    let script = format!(
        "echo '=== Menghubungkan Google Drive ({remote_name}) ==='; \
         rclone config create '{remote_name}' drive scope drive; \
         echo ''; echo 'Selesai! Tutup jendela ini lalu kembali ke DawnShell → Cloud Backup.'; \
         read -r -p 'Tekan Enter untuk menutup...'"
    );
    for (term, args) in [
        ("kitty", vec!["-e", "sh", "-c", &script]),
        ("alacritty", vec!["-e", "sh", "-c", &script]),
        ("foot", vec!["sh", "-c", &script]),
        ("wezterm", vec!["start", "--", "sh", "-c", &script]),
    ] {
        if Command::new(term)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
    }
    Err("Tidak menemukan terminal (kitty/alacritty/foot/wezterm)".to_string())
}

pub fn disconnect_remote(remote_name: &str) -> bool {
    if !is_rclone_installed() {
        return false;
    }
    Command::new("rclone")
        .args(["config", "delete", remote_name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Jalankan sinkronisasi Google Drive di background thread tanpa membekukan UI.
pub fn spawn_sync(cfg: CloudConfig) -> mpsc::Receiver<SyncEvent> {
    let (tx, rx) = mpsc::channel::<SyncEvent>();
    thread::spawn(move || {
        let valid_folders: Vec<String> = cfg
            .folders
            .iter()
            .filter(|f| Path::new(f).is_dir())
            .cloned()
            .collect();

        if !is_rclone_installed() {
            let _ = tx.send(SyncEvent::Finished {
                ok: 0,
                failed: 1,
                summary: "rclone belum terpasang (sudo pacman -S rclone)".to_string(),
            });
            return;
        }
        if !is_connected(&cfg.remote_name) {
            let _ = tx.send(SyncEvent::Finished {
                ok: 0,
                failed: 1,
                summary: format!("Google Drive '{}' belum terhubung", cfg.remote_name),
            });
            return;
        }
        if valid_folders.is_empty() {
            let _ = tx.send(SyncEvent::Finished {
                ok: 0,
                failed: 0,
                summary: "Belum ada folder backup yang dipilih".to_string(),
            });
            return;
        }

        let _ = tx.send(SyncEvent::Started(valid_folders.len()));
        let mut ok = 0usize;
        let mut failed = 0usize;

        for folder in &valid_folders {
            let name = Path::new(folder)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Folder".to_string());
            let dest = format!(
                "{}:{}/{}",
                cfg.remote_name,
                cfg.remote_root.trim_matches('/'),
                name
            );
            let mut cmd = Command::new("rclone");
            cmd.arg(cfg.mode.as_rclone_cmd()).arg(folder).arg(&dest);
            if cfg.mode == SyncMode::Bisync {
                cmd.arg("--resync");
            }
            cmd.args(["--create-empty-src-dirs", "--fast-list"]);
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if cmd.status().is_ok_and(|s| s.success()) {
                ok += 1;
            } else {
                failed += 1;
            }
        }

        let now = glib_timestamp();
        let summary = if failed == 0 {
            format!("{ok} folder tersinkron ({now})")
        } else {
            format!("{ok} berhasil, {failed} gagal ({now})")
        };

        let mut updated = load_config();
        updated.last_sync = Some(now);
        updated.last_status = Some(summary.clone());
        save_config(&updated);

        let _ = tx.send(SyncEvent::Finished { ok, failed, summary });
    });
    rx
}

fn glib_timestamp() -> String {
    gtk::glib::DateTime::now_local()
        .ok()
        .and_then(|d| d.format("%d/%m %H:%M").ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "baru saja".to_string())
}

/// Slot global ringan untuk memicu refresh widget Cloud jika sedang terbuka.
#[allow(dead_code)]
pub fn status_summary() -> (bool, usize, String) {
    let cfg = load_config();
    let connected = is_connected(&cfg.remote_name);
    let count = cfg.folders.len();
    let label = if !is_rclone_installed() {
        "rclone belum terpasang".to_string()
    } else if !connected {
        "Belum terhubung".to_string()
    } else if let Some(ref st) = cfg.last_status {
        st.clone()
    } else if count == 0 {
        "Terhubung • Belum ada folder".to_string()
    } else {
        format!("Siap • {count} folder")
    };
    let _ = OnceLock::<()>::new();
    (connected, count, label)
}
