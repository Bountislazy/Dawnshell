use crate::desktop::is_video_path;
use gtk::gdk_pixbuf::Pixbuf;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(super) fn thumb_cache_path(path: &Path, is_live: bool) -> PathBuf {
    let cache_base = std::env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            PathBuf::from(home).join(".cache")
        });
    let sub = if is_live {
        "dawnshell/vthumbs"
    } else {
        "dawnshell/wthumbs"
    };
    let thumb_dir = cache_base.join(sub);
    let _ = std::fs::create_dir_all(&thumb_dir);

    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut hasher);
    }
    thumb_dir.join(format!("{:016x}.jpg", hasher.finish()))
}

pub(super) fn extract_video_thumb(path: &Path, thumb: &Path, width: u32) -> bool {
    let is_gif = path
        .extension()
        .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("gif"));
    if is_gif {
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

pub(super) fn ensure_cached_thumb(path: &Path, is_live: bool) -> Option<PathBuf> {
    let thumb = thumb_cache_path(path, is_live);
    if std::fs::metadata(&thumb).is_ok_and(|m| m.len() > 0) {
        return Some(thumb);
    }

    if is_live {
        return extract_video_thumb(path, &thumb, 320).then_some(thumb);
    }

    let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, 260, 152, true).ok()?;
    pixbuf.savev(&thumb, "jpeg", &[("quality", "88")]).ok()?;
    std::fs::metadata(&thumb)
        .is_ok_and(|m| m.len() > 0)
        .then_some(thumb)
}

/// Pindai file gambar/video di folder & 1 tingkat subfolder.
pub(super) fn list_media(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut subdirs = Vec::new();

    let collect = |folder: &Path, collect_subs: bool, out: &mut Vec<PathBuf>, subs: &mut Vec<PathBuf>| {
        let Ok(rd) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if p.is_dir() {
                if collect_subs {
                    subs.push(p);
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
    };

    collect(dir, true, &mut out, &mut subdirs);
    for sub in subdirs {
        collect(&sub, false, &mut out, &mut Vec::new());
    }
    out.sort_by_key(|p| p.to_string_lossy().to_ascii_lowercase());
    out
}


pub(super) fn ensure_slanted_cached_thumb(path: &Path) -> Option<PathBuf> {
    let cache_base = std::env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            PathBuf::from(home).join(".cache")
        });
    let dir = cache_base.join("dawnshell/slanted");
    let _ = std::fs::create_dir_all(&dir);

    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut hasher);
    }
    let thumb = dir.join(format!("{:016x}.jpg", hasher.finish()));
    if std::fs::metadata(&thumb).is_ok_and(|m| m.len() > 0) {
        return Some(thumb);
    }
    if is_video_path(path) {
        return extract_video_thumb(path, &thumb, 680).then_some(thumb);
    }
    let pb = Pixbuf::from_file_at_scale(path, 680, 440, true).ok()?;
    pb.savev(&thumb, "jpeg", &[("quality", "88")]).ok()?;
    std::fs::metadata(&thumb)
        .is_ok_and(|m| m.len() > 0)
        .then_some(thumb)
}
