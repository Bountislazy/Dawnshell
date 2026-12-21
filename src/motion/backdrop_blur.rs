use crate::desktop::is_video_path;
use gtk::gdk;
use gtk::glib;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Lebar target kecil untuk blur cepat gaya Niri Overview / Monolith (`~144 KB` RGBA).
/// GPU GTK4 akan melakukan upscaling bilinear halus ke resolusi layar penuh (`1920x1200`).
const BLUR_W: i32 = 240;
const BLUR_H: i32 = 150;
const BLUR_RADIUS: usize = 4;
const BLUR_PASSES: usize = 3;

/// Bangun tekstur wallpaper ter-blur bergaya Niri Overview (`overview.background_blur`):
/// - Downscale ke `240x150` (~144 KB RAM)
/// - 3-pass separable box blur (mendekati Gaussian blur lembut dalam < 2ms)
/// - Sedikit digelapkan + gradasi vertikal halus agar ikon & teks launcher sangat terbaca
pub fn build_overview_backdrop(wallpaper_path: &Path) -> Option<gdk::MemoryTexture> {
    if !wallpaper_path.is_file() {
        return None;
    }

    let source = if is_video_path(wallpaper_path) {
        video_frame_for_blur(wallpaper_path)?
    } else {
        wallpaper_path.to_path_buf()
    };

    let raw = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(&source, BLUR_W, BLUR_H, true).ok()?;
    let rgba = if raw.has_alpha() {
        raw
    } else {
        raw.add_alpha(false, 0, 0, 0).ok()?
    };

    let w = rgba.width() as usize;
    let h = rgba.height() as usize;
    let stride = rgba.rowstride() as usize;
    if w < 4 || h < 4 || rgba.n_channels() != 4 {
        return None;
    }

    // Salin pixel rapat per baris agar bebas dari padding rowstride
    let src_bytes = rgba.read_pixel_bytes();
    let src = src_bytes.as_ref();
    let mut buf = vec![0u8; w * h * 4];
    for y in 0..h {
        let src_row = &src[y * stride..y * stride + w * 4];
        let dst_row = &mut buf[y * w * 4..(y + 1) * w * 4];
        dst_row.copy_from_slice(src_row);
    }

    box_blur_rgba(&mut buf, w, h, BLUR_RADIUS, BLUR_PASSES);
    apply_overview_shade(&mut buf, w, h);

    let bytes = glib::Bytes::from_owned(buf);
    Some(gdk::MemoryTexture::new(
        w as i32,
        h as i32,
        gdk::MemoryFormat::R8g8b8a8,
        &bytes,
        w * 4,
    ))
}

/// Separable multi-pass box blur O(W * H * passes) memakai sliding window (hemat CPU).
pub fn box_blur_rgba(px: &mut [u8], w: usize, h: usize, radius: usize, passes: usize) {
    if radius == 0 || passes == 0 || w == 0 || h == 0 {
        return;
    }
    let mut tmp = vec![0u8; px.len()];

    for _ in 0..passes {
        // Horizontal pass
        for y in 0..h {
            let row_off = y * w * 4;
            for x in 0..w {
                let lo = x.saturating_sub(radius);
                let hi = (x + radius).min(w - 1);
                let count = (hi - lo + 1) as u32;
                let mut acc = [0u32; 4];
                for k in lo..=hi {
                    let i = row_off + k * 4;
                    acc[0] += px[i] as u32;
                    acc[1] += px[i + 1] as u32;
                    acc[2] += px[i + 2] as u32;
                    acc[3] += px[i + 3] as u32;
                }
                let out = row_off + x * 4;
                tmp[out] = (acc[0] / count) as u8;
                tmp[out + 1] = (acc[1] / count) as u8;
                tmp[out + 2] = (acc[2] / count) as u8;
                tmp[out + 3] = (acc[3] / count) as u8;
            }
        }

        // Vertical pass
        for x in 0..w {
            for y in 0..h {
                let lo = y.saturating_sub(radius);
                let hi = (y + radius).min(h - 1);
                let count = (hi - lo + 1) as u32;
                let mut acc = [0u32; 4];
                for k in lo..=hi {
                    let i = (k * w + x) * 4;
                    acc[0] += tmp[i] as u32;
                    acc[1] += tmp[i + 1] as u32;
                    acc[2] += tmp[i + 2] as u32;
                    acc[3] += tmp[i + 3] as u32;
                }
                let out = (y * w + x) * 4;
                px[out] = (acc[0] / count) as u8;
                px[out + 1] = (acc[1] / count) as u8;
                px[out + 2] = (acc[2] / count) as u8;
                px[out + 3] = (acc[3] / count) as u8;
            }
        }
    }
}

/// Gelapkan secara lembut dengan gradasi gelap makin dalam ke bawah (adaptasi Niri Overview).
fn apply_overview_shade(px: &mut [u8], w: usize, h: usize) {
    let denom = h.saturating_sub(1).max(1) as f32;
    for y in 0..h {
        let t = y as f32 / denom;
        // Faktor kecerahan: 0.68 di atas -> 0.50 di bawah (kontras optimal untuk teks putih)
        let gain = 0.68 - 0.18 * t;
        let row = &mut px[y * w * 4..(y + 1) * w * 4];
        for p in row.as_chunks_mut::<4>().0 {
            p[0] = (p[0] as f32 * gain).round().clamp(0.0, 255.0) as u8;
            p[1] = (p[1] as f32 * gain).round().clamp(0.0, 255.0) as u8;
            p[2] = (p[2] as f32 * gain).round().clamp(0.0, 255.0) as u8;
            p[3] = 255;
        }
    }
}

/// Ambil frame JPEG cache untuk wallpaper live agar blur tetap instan & hemat RAM.
fn video_frame_for_blur(video: &Path) -> Option<PathBuf> {
    let cache_base = std::env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            PathBuf::from(home).join(".cache")
        });
    let thumb_dir = cache_base.join("dawnshell/vthumbs");
    let _ = std::fs::create_dir_all(&thumb_dir);

    let mut hasher = DefaultHasher::new();
    video.to_string_lossy().hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(video) {
        meta.len().hash(&mut hasher);
    }
    let thumb = thumb_dir.join(format!("{:016x}.jpg", hasher.finish()));
    if thumb.is_file() {
        return Some(thumb);
    }

    let ok = Command::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "error",
            "-ss",
            "00:00:01",
            "-i",
            video.to_string_lossy().as_ref(),
            "-vframes",
            "1",
            "-vf",
            "scale=240:-2",
            thumb.to_string_lossy().as_ref(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());

    if ok && thumb.is_file() {
        Some(thumb)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_blur_smooths_sharp_impulse_and_preserves_alpha() {
        let (w, h) = (9, 9);
        let mut px = vec![0u8; w * h * 4];
        for p in px.as_chunks_mut::<4>().0 {
            p[3] = 255;
        }
        // Titik terang di tengah
        let center = (4 * w + 4) * 4;
        px[center] = 255;
        px[center + 1] = 255;
        px[center + 2] = 255;

        box_blur_rgba(&mut px, w, h, 2, 2);

        // Titik tengah menyebar ke tetangga, dan alpha tetap utuh
        assert!(px[center] < 200);
        assert!(px[center] > 0);
        let neighbor = (4 * w + 5) * 4;
        assert!(px[neighbor] > 0);
        assert_eq!(px[neighbor + 3], 255);
    }
}
