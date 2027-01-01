use crate::desktop::{classify_media, MediaKind};
use gtk::gdk_pixbuf::Pixbuf;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

/// Profil ukuran thumbnail terpadu untuk semua konsumen picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThumbProfile {
    Grid,
    Slanted,
}

impl ThumbProfile {
    fn tag(self) -> &'static str {
        match self {
            ThumbProfile::Grid => "grid260",
            ThumbProfile::Slanted => "slanted680",
        }
    }
    fn dims(self) -> (i32, i32) {
        match self {
            ThumbProfile::Grid => (260, 152),
            ThumbProfile::Slanted => (680, 440),
        }
    }
}

fn cache_dir() -> PathBuf {
    let base = std::env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            PathBuf::from(home).join(".cache")
        });
    let dir = base.join("dawnshell/thumbs");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Kunci cache kuat: path + ukuran + mtime_ns + profil + kind.
/// File ditimpa dengan ukuran byte sama tetap menghasilkan kunci baru
/// karena mtime berubah. Fallback mtime 0 bila tidak tersedia.
pub(super) fn thumb_cache_path(path: &Path, profile: ThumbProfile) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut hasher);
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        mtime_ns.hash(&mut hasher);
    }
    profile.tag().hash(&mut hasher);
    format!("{:?}", classify_media(path)).hash(&mut hasher);
    cache_dir().join(format!("{}-{:016x}.jpg", profile.tag(), hasher.finish()))
}

pub(super) fn extract_video_thumb(path: &Path, thumb: &Path, width: u32) -> bool {
    if classify_media(path) == MediaKind::Gif {
        let h = ((width as f64) * 0.6).round() as i32;
        if let Ok(pb) = Pixbuf::from_file_at_scale(path, width as i32, h, true) {
            if pb.savev(thumb, "jpeg", &[("quality", "88")]).is_ok()
                && std::fs::metadata(thumb).is_ok_and(|m| m.len() > 0)
            {
                return true;
            }
        }
    }
    let scale = format!("scale={width}:-2");
    for seek in ["00:00:00.5", "0"] {
        let ok = Command::new("ffmpeg")
            .args([
                "-y",
                "-loglevel",
                "error",
                "-ss",
                seek,
                "-i",
                path.to_string_lossy().as_ref(),
                "-frames:v",
                "1",
                "-vf",
                &scale,
                "-q:v",
                "4",
                "-f",
                "image2",
                thumb.to_string_lossy().as_ref(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if ok && std::fs::metadata(thumb).is_ok_and(|m| m.len() > 0) {
            return true;
        }
        let _ = std::fs::remove_file(thumb);
    }
    false
}

/// Satu API thumbnail untuk grid, slanted, gambar, GIF, dan video.
pub(super) fn ensure_thumb(path: &Path, profile: ThumbProfile) -> Option<PathBuf> {
    let thumb = thumb_cache_path(path, profile);
    if std::fs::metadata(&thumb).is_ok_and(|m| m.len() > 0) {
        return Some(thumb);
    }
    let (w, h) = profile.dims();
    match classify_media(path) {
        MediaKind::Video | MediaKind::Gif => {
            extract_video_thumb(path, &thumb, w as u32).then_some(thumb)
        }
        MediaKind::Image => {
            let pixbuf = Pixbuf::from_file_at_scale(path, w, h, true).ok()?;
            pixbuf.savev(&thumb, "jpeg", &[("quality", "88")]).ok()?;
            std::fs::metadata(&thumb)
                .is_ok_and(|m| m.len() > 0)
                .then_some(thumb)
        }
        MediaKind::Unknown => None,
    }
}

/// Pruning LRU: hapus cache lebih tua dari 90 hari, lalu bila total
/// melebihi 256 MB hapus yang paling lama diakses (atime, fallback
/// mtime) sampai di bawah batas. Termasuk folder cache lama
/// wthumbs/vthumbs/slanted agar migrasi tidak meninggalkan sampah.
/// Wajib dipanggil dari background thread.
pub(super) fn prune_thumb_cache() {
    let base = cache_dir().parent().map(|p| p.to_path_buf());
    let mut dirs = vec![cache_dir()];
    if let Some(b) = base {
        for legacy in ["wthumbs", "vthumbs", "slanted"] {
            dirs.push(b.join(legacy));
        }
    }
    let now = SystemTime::now();
    let max_age = Duration::from_secs(90 * 24 * 3600);
    let mut entries: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let accessed = meta.accessed().or_else(|_| meta.modified()).unwrap_or(now);
            if now.duration_since(accessed).is_ok_and(|age| age > max_age) {
                let _ = std::fs::remove_file(&p);
                continue;
            }
            entries.push((p, meta.len(), accessed));
        }
    }
    const MAX_TOTAL: u64 = 256 * 1024 * 1024;
    let mut total: u64 = entries.iter().map(|e| e.1).sum();
    if total <= MAX_TOTAL {
        return;
    }
    entries.sort_by_key(|e| e.2);
    for (p, len, _) in entries {
        if total <= MAX_TOTAL {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

/// Pindai media rekursif terkontrol (maks kedalaman 3, tanpa symlink
/// direktori agar tidak berputar), terurut nama.
pub(super) fn list_media(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    fn walk(folder: &Path, depth: usize, exts: &[&str], out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let p = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                if depth < 3 {
                    walk(&p, depth + 1, exts, out);
                }
                continue;
            }
            if std::fs::metadata(&p).is_ok_and(|m| m.len() == 0) {
                continue;
            }
            let ext = p
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if p.is_file() && exts.contains(&ext.as_str()) {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, 0, exts, &mut out);
    out.sort_by_key(|p| p.to_string_lossy().to_ascii_lowercase());
    out
}
