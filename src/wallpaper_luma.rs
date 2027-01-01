use gtk::gdk_pixbuf::Pixbuf;
use std::path::Path;

/// Hitung rata-rata relative luminance (ITU-R BT.709) dari gambar wallpaper.
/// Mengembalikan nilai `0.0` (gelap penuh) hingga `1.0` (terang penuh).
/// Gambar di-scale ke `24x24` sehingga sangat cepat & hemat RAM.
pub fn sample_luminance(path: &Path) -> Option<f32> {
    if !path.is_file() {
        return None;
    }
    let pb = Pixbuf::from_file_at_scale(path, 24, 24, false).ok()?;
    let w = pb.width();
    let h = pb.height();
    let ch = pb.n_channels() as usize;
    let rs = pb.rowstride() as usize;
    if w <= 0 || h <= 0 || ch < 3 {
        return None;
    }

    // SAFETY: slice hanya dibaca sementara `pb` masih hidup dalam scope ini.
    let pixels = unsafe { pb.pixels() };
    let mut sum = 0.0_f64;
    let mut count = 0u64;
    for y in 0..h as usize {
        let row = y * rs;
        for x in 0..w as usize {
            let i = row + x * ch;
            if i + 2 >= pixels.len() {
                continue;
            }
            let r = pixels[i] as f64 / 255.0;
            let g = pixels[i + 1] as f64 / 255.0;
            let b = pixels[i + 2] as f64 / 255.0;
            sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            count += 1;
        }
    }
    if count == 0 {
        None
    } else {
        Some((sum / count as f64).clamp(0.0, 1.0) as f32)
    }
}

/// Kembalikan `true` jika wallpaper tergolong terang (luminance >= 0.58).
#[allow(dead_code)]
pub fn is_light_wallpaper(path: &Path) -> bool {
    sample_luminance(path).is_some_and(|l| l >= 0.58)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_returns_none() {
        assert_eq!(
            sample_luminance(Path::new("/tmp/definitely-missing-wall.png")),
            None
        );
        assert!(!is_light_wallpaper(Path::new(
            "/tmp/definitely-missing-wall.png"
        )));
    }
}
