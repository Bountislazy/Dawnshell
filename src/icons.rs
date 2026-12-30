use gtk::prelude::*;
use gtk::{gio, IconLookupFlags, IconTheme, Image, TextDirection};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

static APP_DEFAULT_ICONS: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// `IconTheme` terpisah bertema `Adwaita` (+ `hicolor`/`pixmaps`) khusus untuk ikon asli
    /// bawaan aplikasi agar widget shell tetap konsisten memakai YAMIS tanpa glitch.
    static APP_DEFAULT_THEME: RefCell<Option<IconTheme>> = const { RefCell::new(None) };
}

pub fn set_app_default_mode(enabled: bool) {
    APP_DEFAULT_ICONS.store(enabled, Ordering::Relaxed);
}

pub fn app_default_mode() -> bool {
    APP_DEFAULT_ICONS.load(Ordering::Relaxed)
}

fn with_app_default_theme<R>(f: impl FnOnce(&IconTheme) -> R) -> R {
    APP_DEFAULT_THEME.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let theme = borrow.get_or_insert_with(|| {
            let t = IconTheme::new();
            t.set_theme_name(Some("Adwaita"));
            t
        });
        f(theme)
    })
}

/// Direktori ikon kustom pengguna untuk widget shell: `~/.config/dawnshell/icons/`
/// Pengguna cukup meletakkan file `<nama>.svg`, `<nama>-symbolic.svg`, atau `<nama>.png`
/// di folder ini untuk mengganti ikon bar/dock tanpa mengubah kode.
pub fn custom_icons_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("dawnshell/icons");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home).join(".config/dawnshell/icons")
}

/// Cari file ikon kustom di `~/.config/dawnshell/icons/` berdasarkan daftar kunci prioritas.
pub fn find_custom_icon(keys: &[&str]) -> Option<PathBuf> {
    find_custom_icon_in(&custom_icons_dir(), keys)
}

fn find_custom_icon_in(dir: &Path, keys: &[&str]) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }

    for key in keys {
        for ext in ["-symbolic.svg", ".svg", ".png"] {
            let candidate = dir.join(format!("{key}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Terapkan ikon widget shell: prioritas file override `~/.config/dawnshell/icons/`,
/// lalu selalu fallback ke tema widget shell aktif (YAMIS).
pub fn apply(image: &Image, custom_keys: &[&str], fallback_icon_name: &str) {
    if let Some(path) = find_custom_icon(custom_keys) {
        let gicon = gio::FileIcon::new(&gio::File::for_path(&path));
        image.set_from_gicon(&gicon);
        return;
    }
    image.set_icon_name(Some(fallback_icon_name));
}

/// Buat `gtk::Image` untuk widget shell dengan dukungan override ikon kustom otomatis.
pub fn image(custom_keys: &[&str], fallback_icon_name: &str, pixel_size: i32) -> Image {
    let img = Image::builder().pixel_size(pixel_size).build();
    apply(&img, custom_keys, fallback_icon_name);
    img
}

/// Terapkan ikon aplikasi (Launcher) berdasarkan `gio::Icon` sesuai setelan `Ikon Aplikasi`.
pub fn apply_app_gicon(image: &Image, gicon: &gio::Icon, pixel_size: i32) {
    // Hindari warning Gtk saat file .desktop menunjuk path ikon absolut yang sudah hilang
    // (contoh: /usr/share/icons/Humanity/devices/48/printer.svg dari hp-uiscan.desktop).
    if let Some(file_icon) = gicon.downcast_ref::<gio::FileIcon>() {
        if let Some(path) = file_icon.file().path() {
            if !path.exists() {
                image.set_icon_name(Some("application-x-executable"));
                return;
            }
        }
    }

    if app_default_mode() {
        let resolved = with_app_default_theme(|theme| {
            if !theme.has_gicon(gicon) {
                return None;
            }
            let paintable = theme.lookup_by_gicon(
                gicon,
                pixel_size,
                1,
                TextDirection::None,
                IconLookupFlags::empty(),
            );
            let is_missing = paintable
                .file()
                .and_then(|f| f.basename())
                .is_some_and(|b| b.to_string_lossy().contains("image-missing"));
            if is_missing {
                None
            } else {
                Some(paintable)
            }
        });
        if let Some(paintable) = resolved {
            image.set_paintable(Some(&paintable));
            return;
        }
    }
    image.set_from_gicon(gicon);
}

/// Cari file ikon di hicolor/Adwaita/pixmaps (semua ukuran) sebagai
/// jaring pengaman permanen: ikon aplikasi yang hanya ada di hicolor
/// (mis. kitty, neo) tetap muncul walau tema widget tidak memilikinya
/// atau tema Adwaita gagal me-resolve-nya.
fn find_icon_file_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    for dir in dirs {
        for ext in ["svg", "png", "xpm"] {
            let direct = dir.join(format!("{name}.{ext}"));
            if direct.is_file() {
                return Some(direct);
            }
        }
        if let Ok(sizes) = std::fs::read_dir(dir) {
            for size in sizes.flatten() {
                for sub in ["apps", "devices", "places", "categories", "mimetypes"] {
                    for ext in ["svg", "png", "xpm"] {
                        let cand = size.path().join(sub).join(format!("{name}.{ext}"));
                        if cand.is_file() {
                            return Some(cand);
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn find_icon_file(name: &str) -> Option<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    let dirs = vec![
        PathBuf::from(&home).join(".local/share/icons/hicolor"),
        PathBuf::from("/usr/share/icons/hicolor"),
        PathBuf::from("/usr/share/icons/Adwaita"),
        PathBuf::from("/usr/share/pixmaps"),
    ];
    find_icon_file_in(&dirs, name)
}

/// Terapkan ikon aplikasi (Dock) berdasarkan nama ikon sesuai setelan `Ikon Aplikasi`.
/// Rantai permanen: tema app-default -> file hicolor/Adwaita/pixmaps ->
/// tema widget -> ikon generik. Tidak pernah kosong/invisible.
pub fn apply_app_icon_name(image: &Image, icon_name: &str, pixel_size: i32) {
    if app_default_mode() {
        // File ikon langsung + trim padding transparan lebih dulu:
        // artwork sebagian ikon (mis. kitty) hanya ~45% kanvasnya,
        // tanpa trim tampil kecil di dock.
        if let Some(path) = find_icon_file(icon_name) {
            if let Ok(pixbuf) =
                gtk::gdk_pixbuf::Pixbuf::from_file_at_size(&path, 256, 256)
            {
                if let Some(trimmed) = trim_transparent(&pixbuf) {
                    let texture = gtk::gdk::Texture::for_pixbuf(&trimmed);
                    image.set_paintable(Some(&texture));
                    return;
                }
            }
        }
        let resolved = with_app_default_theme(|theme| {
            if !theme.has_icon(icon_name) {
                return None;
            }
            let paintable = theme.lookup_icon(
                icon_name,
                &[],
                pixel_size,
                1,
                TextDirection::None,
                IconLookupFlags::empty(),
            );
            let is_missing = paintable
                .file()
                .and_then(|f| f.basename())
                .is_some_and(|b| b.to_string_lossy().contains("image-missing"));
            if is_missing {
                None
            } else {
                Some(paintable)
            }
        });
        if let Some(paintable) = resolved {
            image.set_paintable(Some(&paintable));
            return;
        }
        if let Some(path) = find_icon_file(icon_name) {
            let gicon = gio::FileIcon::new(&gio::File::for_path(&path));
            image.set_from_gicon(&gicon);
            return;
        }
    }
    image.set_icon_name(Some(icon_name));
}

/// Ambil ikon langsung dari .desktop aplikasi (gio::DesktopAppInfo),
/// sumber resmi yang sama dengan launcher. True bila berhasil.
pub fn apply_desktop_app_icon(
    image: &Image,
    app_id: &str,
    bin: &str,
    pixel_size: i32,
) -> bool {
    let mut candidates: Vec<String> = Vec::new();
    for id in [app_id, bin] {
        if id.is_empty() {
            continue;
        }
        candidates.push(format!("{id}.desktop"));
        candidates.push(format!("{}.desktop", id.to_ascii_lowercase()));
        if let Some(last) = id.rsplit('.').next() {
            candidates.push(format!("{}.desktop", last.to_ascii_lowercase()));
        }
    }
    candidates.dedup();
    for desktop_id in candidates {
        if let Some(info) = gio::DesktopAppInfo::new(&desktop_id) {
            if let Some(gicon) = info.icon() {
                if let Some(themed) = gicon.downcast_ref::<gio::ThemedIcon>() {
                    if let Some(name) = themed.names().first() {
                        apply_app_icon_name(image, name, pixel_size);
                        return true;
                    }
                }
                apply_app_gicon(image, &gicon, pixel_size);
                return true;
            }
        }
    }
    false
}

/// Potong border transparan pixbuf; None bila tidak ada alpha / kosong.
fn trim_transparent(pixbuf: &gtk::gdk_pixbuf::Pixbuf) -> Option<gtk::gdk_pixbuf::Pixbuf> {
    if !pixbuf.has_alpha() {
        return None;
    }
    let (w, h) = (pixbuf.width(), pixbuf.height());
    let stride = pixbuf.rowstride() as usize;
    let nch = pixbuf.n_channels() as usize;
    let pixels = pixbuf.read_pixel_bytes();
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, -1i32, -1i32);
    for y in 0..h {
        for x in 0..w {
            let a = pixels[y as usize * stride + x as usize * nch + 3];
            if a > 8 {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if max_x < 0 || (min_x == 0 && min_y == 0 && max_x == w - 1 && max_y == h - 1) {
        return None;
    }
    Some(pixbuf.new_subpixbuf(min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn custom_icon_lookup_prefers_symbolic_svg_and_key_priority() {
        let dir = std::env::temp_dir().join(format!(
            "dawnshell-icons-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let fallback_png = dir.join("wifi.png");
        let symbolic_svg = dir.join("wifi-connected-symbolic.svg");
        fs::write(&fallback_png, b"").unwrap();
        fs::write(&symbolic_svg, b"").unwrap();

        let found = find_custom_icon_in(&dir, &["wifi-connected", "wifi"]);
        assert_eq!(found.as_deref(), Some(symbolic_svg.as_path()));

        let only_fallback = find_custom_icon_in(&dir, &["wifi-off", "wifi"]);
        assert_eq!(only_fallback.as_deref(), Some(fallback_png.as_path()));

        assert!(find_custom_icon_in(&dir, &["missing"]).is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
