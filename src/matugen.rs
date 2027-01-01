use crate::theme::{self, Palette};
use gtk::gdk_pixbuf::Pixbuf;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// Generasi permintaan tema wallpaper; hanya hasil generasi terbaru
///    yang boleh menyentuh state/CSS aktif (anti-race klik cepat).
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Menghasilkan palet warna dinamis dari wallpaper menggunakan pendekatan hybrid:
///    1. Prioritas: CLI `matugen image <path> --json hex` (jika terinstal di sistem).
///    2. Fallback: Ekstraksi warna dominan native Rust via `Pixbuf` (0 dependensi eksternal).
// Minta palet dari wallpaper di background thread. CLI matugen dan
// decode Pixbuf tidak pernah berjalan di UI thread. Setiap panggilan
// menaikkan generasi, termasuk saat wallpaper dikosongkan/video,
// sehingga hasil job lama otomatis dibuang.
pub fn apply_from_wallpaper(path: Option<&Path>) {
    let job_gen = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let Some(p) = path.filter(|p| p.is_file() && !crate::desktop::is_video_path(p)) else {
        return;
    };
    let path_buf: PathBuf = p.to_path_buf();
    let (tx, rx) = std::sync::mpsc::channel::<Option<(Palette, bool)>>();
    std::thread::spawn(move || {
        let _ = tx.send(generate_from_wallpaper(&path_buf));
    });
    gtk::glib::idle_add_local_once(move || {
        // Tunggu hasil tanpa memblokir UI: poll ringan via timeout.
        fn poll(rx: std::sync::mpsc::Receiver<Option<(Palette, bool)>>, job_gen: u64) {
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(16), move || {
                match rx.try_recv() {
                    Ok(result) => {
                        if job_gen != GENERATION.load(Ordering::SeqCst) {
                            return; // sudah ada wallpaper lebih baru
                        }
                        if let Some((pal, is_dark)) = result {
                            theme::set_dynamic_palette(pal, is_dark);
                            if theme::current_id() == theme::ThemeId::Wallpaper {
                                theme::apply(theme::ThemeId::Wallpaper);
                            }
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        if job_gen == GENERATION.load(Ordering::SeqCst) {
                            poll(rx, job_gen);
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        eprintln!("[dawnshell] matugen worker terputus");
                    }
                }
            });
        }
        poll(rx, job_gen);
    });
}

pub fn generate_from_wallpaper(path: &Path) -> Option<(Palette, bool)> {
    let is_light = crate::wallpaper_luma::is_light_wallpaper(path);
    let is_dark = !is_light;

    if let Some(pal) = try_matugen_cli(path, is_dark) {
        return Some((pal, is_dark));
    }
    extract_native_pixbuf(path, is_dark).map(|pal| (pal, is_dark))
}

fn try_matugen_cli(path: &Path, is_dark: bool) -> Option<Palette> {
    let mode = if is_dark { "dark" } else { "light" };
    let out = match Command::new("matugen")
        .args([
            "image",
            &path.to_string_lossy(),
            "-m",
            mode,
            "--json",
            "hex",
        ])
        .output()
    {
        Ok(out) => out,
        Err(e) => {
            eprintln!("[dawnshell] matugen tidak dijalankan: {e}");
            return None;
        }
    };
    if !out.status.success() {
        eprintln!("[dawnshell] matugen gagal: {}", out.status);
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_matugen_json(&text, is_dark)
}

fn parse_matugen_json(json_str: &str, is_dark: bool) -> Option<Palette> {
    let root: Value = serde_json::from_str(json_str).ok()?;
    let mode_key = if is_dark { "dark" } else { "light" };
    let colors = root.get("colors")?;

    let pick = |name: &str, fallback: &str| -> &'static str {
        let val = colors
            .get(name)
            .and_then(|v| v.get(mode_key).or(Some(v)))
            .and_then(|v| v.as_str())
            .filter(|s| s.starts_with('#') && s.len() >= 7);
        leak_hex(val.unwrap_or(fallback))
    };

    let bg = pick("background", if is_dark { "#1c1f26" } else { "#eceff4" });
    let surface = pick(
        "surface_container",
        if is_dark { "#262a33" } else { "#e5e9f0" },
    );
    let surface_hover = pick(
        "surface_container_high",
        if is_dark { "#303540" } else { "#d8dee9" },
    );
    let surface_active = pick(
        "surface_container_highest",
        if is_dark { "#384152" } else { "#cbd4e1" },
    );
    let border = pick(
        "outline_variant",
        if is_dark { "#3b4252" } else { "#cfd6e3" },
    );
    let text = pick("on_surface", if is_dark { "#e5e9f0" } else { "#2e3440" });
    let subtext = pick(
        "on_surface_variant",
        if is_dark { "#c8d0de" } else { "#434c5e" },
    );
    let muted = pick("outline", if is_dark { "#8a99ad" } else { "#606c80" });
    let dim = if is_dark { "#5f6a7d" } else { "#8a99ad" };
    let accent = pick("primary", "#88c0d0");
    let accent_hover = pick("primary", accent);
    let on_accent = pick("on_primary", if is_dark { "#181c24" } else { "#f8fafc" });
    let secondary = pick("secondary", "#81a1c1");
    let tertiary = pick("tertiary", "#b48ead");
    let error = pick("error", "#bf616a");

    Some(Palette {
        bg,
        surface,
        surface_hover,
        surface_active,
        border,
        text,
        subtext,
        muted,
        dim,
        accent,
        accent_hover,
        on_accent,
        frost: accent,
        blue: secondary,
        green: if is_dark { "#a3be8c" } else { "#4c7a3f" },
        yellow: if is_dark { "#ebcb8b" } else { "#9a7b1e" },
        mauve: tertiary,
        red: error,
        teal: accent_hover,
        drift_bg: surface_active,
        drift_border: border,
        tile_bg: surface_hover,
        tile_border: border,
        float_bg: surface_active,
        float_border: border,
    })
}

/// Ekstraksi warna dominan murni Rust dari gambar (di-scale 32x32, sangat cepat & hemat RAM).
fn extract_native_pixbuf(path: &Path, is_dark: bool) -> Option<Palette> {
    let pb = Pixbuf::from_file_at_scale(path, 32, 32, false).ok()?;
    let w = pb.width();
    let h = pb.height();
    let ch = pb.n_channels() as usize;
    let rs = pb.rowstride() as usize;
    if w <= 0 || h <= 0 || ch < 3 {
        return None;
    }

    // Histogram hue 24 bucket untuk memilih warna aksen paling hidup & dominan
    let mut hue_weight = [0.0_f64; 24];
    let mut hue_sum = [0.0_f64; 24];
    let mut sat_sum = [0.0_f64; 24];

    // SAFETY: slice hanya dibaca sementara `pb` masih hidup.
    let pixels = unsafe { pb.pixels() };
    for y in 0..h as usize {
        let row = y * rs;
        for x in 0..w as usize {
            let i = row + x * ch;
            if i + 2 >= pixels.len() {
                continue;
            }
            let (hue, sat, lit) = rgb_to_hsl(pixels[i], pixels[i + 1], pixels[i + 2]);
            if sat < 0.14 || !(0.12..=0.88).contains(&lit) {
                continue;
            }
            let bucket = ((hue / 360.0) * 24.0).floor() as usize % 24;
            let weight = sat * (1.0 - (lit - 0.5).abs() * 1.4).max(0.15);
            hue_weight[bucket] += weight;
            hue_sum[bucket] += hue * weight;
            sat_sum[bucket] += sat * weight;
        }
    }

    let (best_idx, best_w) = hue_weight
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, &w)| (i, w))
        .unwrap_or((12, 0.0));

    let (h_deg, base_sat) = if best_w > 0.0 {
        (
            hue_sum[best_idx] / best_w,
            (sat_sum[best_idx] / best_w).clamp(0.32, 0.72),
        )
    } else {
        (195.0, 0.38)
    };

    Some(build_tonal_palette(h_deg, base_sat, is_dark))
}

fn build_tonal_palette(h: f64, s: f64, is_dark: bool) -> Palette {
    let accent_s = s.clamp(0.36, 0.76);
    let tint_s = (s * 0.24).clamp(0.06, 0.18);

    if is_dark {
        let bg = leak_hex(&hsl_to_hex(h, tint_s, 0.13));
        let surface = leak_hex(&hsl_to_hex(h, tint_s, 0.17));
        let surface_hover = leak_hex(&hsl_to_hex(h, tint_s * 1.1, 0.22));
        let surface_active = leak_hex(&hsl_to_hex(h, (tint_s * 1.35).min(0.26), 0.26));
        let border = leak_hex(&hsl_to_hex(h, tint_s, 0.24));
        let accent = leak_hex(&hsl_to_hex(h, accent_s, 0.68));
        let accent_hover = leak_hex(&hsl_to_hex(h, accent_s, 0.74));
        let mauve = leak_hex(&hsl_to_hex((h + 48.0) % 360.0, accent_s * 0.72, 0.70));
        let blue = leak_hex(&hsl_to_hex((h + 332.0) % 360.0, accent_s * 0.78, 0.68));

        Palette {
            bg,
            surface,
            surface_hover,
            surface_active,
            border,
            text: "#e5e9f0",
            subtext: "#c8d0de",
            muted: "#8f9bb0",
            dim: "#626d82",
            accent,
            accent_hover,
            on_accent: "#161920",
            frost: accent,
            blue,
            green: "#a3be8c",
            yellow: "#ebcb8b",
            mauve,
            red: "#bf616a",
            teal: accent_hover,
            drift_bg: surface_active,
            drift_border: border,
            tile_bg: surface_hover,
            tile_border: border,
            float_bg: surface_active,
            float_border: border,
        }
    } else {
        let bg = leak_hex(&hsl_to_hex(h, tint_s * 0.85, 0.94));
        let surface = leak_hex(&hsl_to_hex(h, tint_s * 0.75, 0.90));
        let surface_hover = leak_hex(&hsl_to_hex(h, tint_s, 0.85));
        let surface_active = leak_hex(&hsl_to_hex(h, (tint_s * 1.3).min(0.24), 0.81));
        let border = leak_hex(&hsl_to_hex(h, tint_s, 0.78));
        let accent = leak_hex(&hsl_to_hex(h, accent_s, 0.42));
        let accent_hover = leak_hex(&hsl_to_hex(h, accent_s, 0.36));
        let mauve = leak_hex(&hsl_to_hex((h + 48.0) % 360.0, accent_s * 0.7, 0.46));
        let blue = leak_hex(&hsl_to_hex((h + 332.0) % 360.0, accent_s * 0.75, 0.45));

        Palette {
            bg,
            surface,
            surface_hover,
            surface_active,
            border,
            text: "#242933",
            subtext: "#3b4252",
            muted: "#606c80",
            dim: "#8894a6",
            accent,
            accent_hover,
            on_accent: "#f8fafc",
            frost: accent,
            blue,
            green: "#4f7a4a",
            yellow: "#9e7523",
            mauve,
            red: "#a53f48",
            teal: accent_hover,
            drift_bg: surface_active,
            drift_border: border,
            tile_bg: surface_hover,
            tile_border: border,
            float_bg: surface_active,
            float_border: border,
        }
    }
}

fn leak_hex(s: &str) -> &'static str {
    use std::collections::HashSet;
    use std::sync::Mutex;
    static INTERN: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut guard = INTERN.lock().unwrap();
    let set = guard.get_or_insert_with(HashSet::new);
    if let Some(existing) = set.get(s) {
        return existing;
    }
    let leaked: &'static str = Box::leak(s.to_string().into_boxed_str());
    set.insert(leaked);
    leaked
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let l = (max + min) * 0.5;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if (max - rf).abs() < 1e-6 {
        60.0 * (((gf - bf) / d).rem_euclid(6.0))
    } else if (max - gf).abs() < 1e-6 {
        60.0 * (((bf - rf) / d) + 2.0)
    } else {
        60.0 * (((rf - gf) / d) + 4.0)
    };
    (h, s, l)
}

fn hsl_to_hex(h: f64, s: f64, l: f64) -> String {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - ((hp.rem_euclid(2.0)) - 1.0).abs());
    let (r1, g1, b1) = match hp as u8 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c * 0.5;
    let to_u8 = |v: f64| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", to_u8(r1), to_u8(g1), to_u8(b1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_matugen_hex_json() {
        let sample = r##"{
            "colors": {
                "background": {"dark": "#101418", "light": "#f7f9fc"},
                "surface_container": {"dark": "#1c2026"},
                "primary": {"dark": "#9ccbfb"}
            }
        }"##;
        let pal = parse_matugen_json(sample, true).unwrap();
        assert_eq!(pal.bg, "#101418");
        assert_eq!(pal.surface, "#1c2026");
        assert_eq!(pal.accent, "#9ccbfb");
    }

    #[test]
    fn hsl_hex_roundtrip_is_valid() {
        let hex = hsl_to_hex(200.0, 0.5, 0.6);
        assert!(hex.starts_with('#') && hex.len() == 7);
    }
}
