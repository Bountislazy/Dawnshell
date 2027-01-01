use crate::context_menu::{self, MenuItem};
use crate::ipc;
use crate::settings::Settings;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, ContentFit, MediaFile, Orientation,
    Overflow, Picture, PositionType,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;

pub const VIDEO_EXTS: &[&str] = &["mp4", "webm", "mkv", "mov", "m4v", "avi", "ogv"];
pub const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "avif"];

/// Klasifikasi media bersama untuk picker, dialog, desktop, Wallhaven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Image,
    Gif,
    Video,
    Unknown,
}

pub fn classify_media(path: &Path) -> MediaKind {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "gif" {
        MediaKind::Gif
    } else if VIDEO_EXTS.contains(&ext.as_str()) {
        MediaKind::Video
    } else if IMAGE_EXTS.contains(&ext.as_str()) {
        MediaKind::Image
    } else {
        MediaKind::Unknown
    }
}

/// GIF diperlakukan sebagai wallpaper live (animasi) di desktop.
pub fn is_video_path(path: &Path) -> bool {
    matches!(classify_media(path), MediaKind::Video | MediaKind::Gif)
}

/// Ekstensi aman dari MIME (prioritas) atau URL (whitelist).
pub fn wallpaper_ext_for(mime: Option<&str>, url: &str) -> &'static str {
    match mime.map(|m| m.split(';').next().unwrap_or("").trim()) {
        Some("image/jpeg") => return "jpg",
        Some("image/png") => return "png",
        Some("image/webp") => return "webp",
        Some("image/avif") => return "avif",
        Some("image/bmp") => return "bmp",
        _ => {}
    }
    let ext = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "jpg",
        "png" => "png",
        "webp" => "webp",
        "avif" => "avif",
        "bmp" => "bmp",
        _ => "jpg",
    }
}

/// Folder wallpaper bawaan tunggal untuk picker & tab Settings.
pub fn default_wallpaper_dir() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    let cand = PathBuf::from(&home).join("Pictures/Wallpapers");
    if cand.is_dir() {
        Some(cand)
    } else {
        Some(PathBuf::from(home).join("Pictures"))
    }
}

pub fn content_fit_for(fit: &str) -> ContentFit {
    match fit {
        "contain" => ContentFit::Contain,
        "fill" => ContentFit::Fill,
        _ => ContentFit::Cover,
    }
}

/// Surface latar belakang layar utama (`Layer::Background`, penuh 100% layar):
///    - Mendukung wallpaper gambar statis dan wallpaper live (video via GTK4 `MediaFile` native)
///    - `resizable(true)` + `ContentFit::Fill` mengisi 100% layar penuh tanpa di-crop
///    - Klik kanan di titik mana saja pada layar utama membuka context menu Desktop
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallpaperKind {
    None,
    Image,
    Video,
}

// Nilai state wallpaper aktif; kesetaraan ditentukan nilai, bukan
///    string notifikasi. `fit`/`muted`/`loop_enabled` ikut dibandingkan
// agar perubahan opsi terdeteksi walau path sama.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallpaperSpec {
    pub path: Option<PathBuf>,
    pub kind: WallpaperKind,
    pub fit: &'static str,
    pub muted: bool,
    pub loop_enabled: bool,
}

impl WallpaperSpec {
    pub fn from_path(path: Option<PathBuf>) -> Self {
        let path = path.filter(|p| p.is_file());
        let kind = match &path {
            None => WallpaperKind::None,
            Some(p) if is_video_path(p) => WallpaperKind::Video,
            Some(_) => WallpaperKind::Image,
        };
        Self {
            path,
            kind,
            fit: "cover",
            muted: true,
            loop_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ApplyOptions {
    pub force: bool,
    pub persist: bool,
}

impl Default for ApplyOptions {
    fn default() -> Self {
        Self {
            force: false,
            persist: true,
        }
    }
}

pub struct DesktopSurface {
    window: ApplicationWindow,
    picture: Picture,
    media: Option<MediaFile>,
    connector: String,
}

/// Kebijakan penempatan monitor wallpaper.
// API kebijakan monitor; UI pemilih per-monitor menyusul.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonitorPolicy {
    AllMonitors,
    PerMonitor(String),
}

#[derive(Clone)]
pub struct DesktopHandle {
    surfaces: Rc<RefCell<Vec<DesktopSurface>>>,
    settings: Rc<RefCell<Settings>>,
    active_spec: Rc<RefCell<Option<WallpaperSpec>>>,
    paused: Rc<std::cell::Cell<bool>>,
    covered: Rc<std::cell::Cell<bool>>,
    card_open: Rc<std::cell::Cell<bool>>,
    policy: Rc<RefCell<MonitorPolicy>>,
}

impl DesktopHandle {
    // Wrapper kompatibel untuk caller lama; semua jalur masuk
    // `apply_wallpaper` yang idempoten.
    pub fn set_wallpaper(&self, path: Option<PathBuf>) {
        let mut spec = WallpaperSpec::from_path(path);
        spec.fit = match self.settings.borrow().wallpaper_fit.as_str() {
            "contain" => "contain",
            "fill" => "fill",
            _ => "cover",
        };
        self.apply_wallpaper(spec, ApplyOptions::default());
    }

    // Satu pintu penerapan wallpaper. Idempoten: spec sama tanpa
    // `force` tidak decode ulang dan tidak `save()` lagi.
    // Mengembalikan true bila state benar-benar berubah.
    pub fn apply_wallpaper(&self, spec: WallpaperSpec, opts: ApplyOptions) -> bool {
        if !opts.force && self.active_spec.borrow().as_ref() == Some(&spec) {
            return false;
        }
        self.apply_media_or_image(&spec);
        *self.active_spec.borrow_mut() = Some(spec.clone());

        let is_wall_theme = {
            let mut s = self.settings.borrow_mut();
            s.wallpaper = spec.path.as_ref().map(|p| p.to_string_lossy().to_string());
            if opts.persist {
                s.save();
            }
            s.theme == crate::theme::ThemeId::Wallpaper
        };

        if is_wall_theme {
            // Async + generasi: hasil lama dibuang bila ada klik lebih baru.
            crate::matugen::apply_from_wallpaper(spec.path.as_deref());
        }
        true
    }

    /// Jeda atau lanjutkan pemutaran live video wallpaper (dipakai Game Mode saat fullscreen).
    pub fn set_paused(&self, paused: bool) {
        self.paused.set(paused);
        self.apply_playing_state();
    }

    /// Desktop tertutup window maximized/fullscreen: jeda wallpaper
    /// live bila setting-nya aktif.
    pub fn set_covered(&self, covered: bool) {
        if self.covered.replace(covered) != covered {
            self.apply_playing_state();
        }
    }

    /// Pengecualian: saat kartu popup bar terbuka (profil, Wi-Fi,
    /// VPN, dll) wallpaper live tetap jalan walau desktop tertutup.
    pub fn set_card_open(&self, open: bool) {
        if self.card_open.replace(open) != open {
            self.apply_playing_state();
        }
    }

    fn effective_paused(&self) -> bool {
        self.paused.get()
            || (self.covered.get()
                && !self.card_open.get()
                && self.settings.borrow().live_wallpaper_pause_covered)
    }

    fn apply_playing_state(&self) {
        let playing = !self.effective_paused();
        for surf in self.surfaces.borrow().iter() {
            if let Some(mf) = &surf.media {
                mf.set_playing(playing);
            }
        }
    }

    #[allow(dead_code)]
    pub fn set_monitor_policy(&self, policy: MonitorPolicy) {
        *self.policy.borrow_mut() = policy;
        if let Some(spec) = self.active_spec.borrow().clone() {
            self.apply_media_or_image(&spec);
        }
    }

    fn apply_media_or_image(&self, spec: &WallpaperSpec) {
        let policy = self.policy.borrow().clone();
        for surf in self.surfaces.borrow_mut().iter_mut() {
            if let Some(prev) = surf.media.take() {
                prev.set_playing(false);
                prev.clear();
            }
            let targeted = match &policy {
                MonitorPolicy::AllMonitors => true,
                MonitorPolicy::PerMonitor(name) => &surf.connector == name,
            };
            surf.picture.set_content_fit(content_fit_for(spec.fit));
            match (&spec.path, targeted) {
                (Some(p), true) if spec.kind == WallpaperKind::Video => {
                    // Wallpaper live resolusi > layar: putar salinan
                    // cache teroptimasi (lebar maks 1920, 30fps) agar
                    // lancar tanpa kehilangan kualitas terlihat.
                    let play_path = optimized_video_path(p, self);
                    let mf = MediaFile::for_filename(&play_path);
                    mf.set_muted(spec.muted);
                    // Satu mekanisme loop saja: set_loop.
                    mf.set_loop(spec.loop_enabled);
                    let paused = self.paused.clone();
                    let covered = self.covered.clone();
                    let card_open = self.card_open.clone();
                    let settings_ref = self.settings.clone();
                    mf.connect_prepared_notify(move |m| {
                        if m.is_prepared() {
                            m.set_muted(true);
                            m.set_loop(true);
                            m.set_playing(
                                !(paused.get()
                                    || (covered.get()
                                        && !card_open.get()
                                        && settings_ref.borrow().live_wallpaper_pause_covered)),
                            );
                        }
                    });
                    mf.set_playing(!self.effective_paused());
                    surf.picture.set_paintable(Some(&mf));
                    surf.picture.set_visible(true);
                    surf.media = Some(mf);
                }
                (Some(p), true) => {
                    surf.picture.set_filename(Some(p));
                    surf.picture.set_visible(true);
                }
                _ => {
                    surf.picture.set_paintable(None::<&gdk::Paintable>);
                    surf.picture.set_visible(false);
                }
            }
        }
    }
}

/// Path cache salinan teroptimasi untuk wallpaper video.
fn optimized_cache_path(src: &std::path::Path) -> Option<PathBuf> {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let meta = std::fs::metadata(src).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let mut h = DefaultHasher::new();
    src.hash(&mut h);
    meta.len().hash(&mut h);
    mtime.hash(&mut h);
    let cache = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(cache)
            .join(".cache/dawnshell/live-opt")
            .join(format!("{:016x}.mp4", h.finish())),
    )
}

/// Kembalikan path yang diputar: salinan cache bila sudah ada; bila
/// belum dan video melebihi 1920px/30fps, transcode di background
/// lalu terapkan ulang wallpaper aktif saat selesai.
fn optimized_video_path(src: &std::path::Path, handle: &DesktopHandle) -> PathBuf {
    let Some(cache) = optimized_cache_path(src) else {
        return src.to_path_buf();
    };
    if cache.is_file() {
        return cache;
    }
    // Hindari transcode ganda untuk file yang sama
    thread_local! {
        static IN_FLIGHT: std::cell::RefCell<std::collections::HashSet<PathBuf>> =
            std::cell::RefCell::new(std::collections::HashSet::new());
    }
    let fresh = IN_FLIGHT.with(|f| f.borrow_mut().insert(cache.clone()));
    if !fresh {
        return src.to_path_buf();
    }
    let src_owned = src.to_path_buf();
    let cache_owned = cache.clone();
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    std::thread::spawn(move || {
        let ok = transcode_optimized(&src_owned, &cache_owned);
        let _ = tx.send(ok);
    });
    let handle = handle.clone();
    let src_check = src.to_path_buf();
    glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
        match rx.try_recv() {
            Ok(true) => {
                IN_FLIGHT.with(|f| {
                    f.borrow_mut().remove(&cache);
                });
                // Terapkan ulang hanya bila wallpaper ini masih aktif
                if let Some(spec) = handle.active_spec.borrow().clone() {
                    if spec.path.as_deref() == Some(src_check.as_path()) {
                        handle.apply_media_or_image(&spec);
                    }
                }
                glib::ControlFlow::Break
            }
            Ok(false) => {
                IN_FLIGHT.with(|f| {
                    f.borrow_mut().remove(&cache);
                });
                glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        }
    });
    src.to_path_buf()
}

/// Transcode hanya bila perlu (lebar >1920 atau fps >30).
fn transcode_optimized(src: &std::path::Path, dst: &std::path::Path) -> bool {
    let probe = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,r_frame_rate",
            "-of",
            "csv=p=0",
        ])
        .arg(src)
        .output();
    let Ok(out) = probe else { return false };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut parts = text.trim().split(',');
    let width: u32 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let fps: f64 = parts
        .next()
        .and_then(|v| {
            let (a, b) = v.split_once('/')?;
            Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?.max(1.0))
        })
        .unwrap_or(0.0);
    if width <= 1920 && fps <= 31.0 {
        return false;
    }
    if let Some(parent) = dst.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let tmp = dst.with_extension("tmp.mp4");
    let status = std::process::Command::new("ffmpeg")
        .args(["-y", "-v", "error", "-i"])
        .arg(src)
        .args([
            "-vf",
            "scale='min(1920,iw)':-2,fps=30",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
            "-an",
            "-movflags",
            "+faststart",
        ])
        .arg(&tmp)
        .status();
    match status {
        Ok(s) if s.success() => std::fs::rename(&tmp, dst).is_ok(),
        _ => {
            let _ = std::fs::remove_file(&tmp);
            false
        }
    }
}

pub fn build_desktop<C, F, W, L, K>(
    app: &Application,
    settings: Rc<RefCell<Settings>>,
    on_open_control: C,
    on_open_settings: F,
    on_open_wallpaper: W,
    on_open_launcher: L,
    on_open_capture: K,
) -> DesktopHandle
where
    C: Fn() + 'static,
    F: Fn() + 'static,
    W: Fn() + 'static,
    L: Fn() + 'static,
    K: Fn() + 'static,
{
    let handle = DesktopHandle {
        surfaces: Rc::new(RefCell::new(Vec::new())),
        settings: settings.clone(),
        active_spec: Rc::new(RefCell::new(None)),
        paused: Rc::new(std::cell::Cell::new(false)),
        covered: Rc::new(std::cell::Cell::new(false)),
        card_open: Rc::new(std::cell::Cell::new(false)),
        policy: Rc::new(RefCell::new(MonitorPolicy::AllMonitors)),
    };
    let open_control: Rc<dyn Fn()> = Rc::new(on_open_control);
    let open_settings: Rc<dyn Fn()> = Rc::new(on_open_settings);
    let open_wallpaper: Rc<dyn Fn()> = Rc::new(on_open_wallpaper);
    let open_launcher: Rc<dyn Fn()> = Rc::new(on_open_launcher);
    let open_capture: Rc<dyn Fn()> = Rc::new(on_open_capture);

    let initial_wall = settings.borrow().wallpaper.clone().map(PathBuf::from);
    let mut initial_spec = WallpaperSpec::from_path(initial_wall);
    initial_spec.fit = match settings.borrow().wallpaper_fit.as_str() {
        "contain" => "contain",
        "fill" => "fill",
        _ => "cover",
    };
    *handle.active_spec.borrow_mut() = Some(initial_spec);

    // Satu surface layer-shell per GdkMonitor (set_monitor), dibuat/
    // dibuang mengikuti hotplug agar tidak ada surface yatim.
    let sync_surfaces: Rc<dyn Fn()> = {
        let app = app.clone();
        let handle = handle.clone();
        let open_control = open_control.clone();
        let open_settings = open_settings.clone();
        let open_wallpaper = open_wallpaper.clone();
        let open_launcher = open_launcher.clone();
        let open_capture = open_capture.clone();
        Rc::new(move || {
            let Some(display) = gdk::Display::default() else {
                return;
            };
            let monitors = display.monitors();
            let mut wanted: Vec<(String, gdk::Monitor)> = Vec::new();
            for i in 0..monitors.n_items() {
                if let Some(mon) = monitors.item(i).and_downcast::<gdk::Monitor>() {
                    let name = mon
                        .connector()
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| format!("monitor-{i}"));
                    wanted.push((name, mon));
                }
            }
            if wanted.is_empty() {
                return; // hotplug berikutnya akan memicu sync lagi
            }
            // Buang surface monitor yang dicabut.
            handle.surfaces.borrow_mut().retain(|surf| {
                let keep = wanted.iter().any(|(n, _)| n == &surf.connector);
                if !keep {
                    surf.window.close();
                }
                keep
            });
            for (name, mon) in &wanted {
                if handle
                    .surfaces
                    .borrow()
                    .iter()
                    .any(|s| &s.connector == name)
                {
                    continue;
                }
                let window = ApplicationWindow::builder()
                    .application(&app)
                    .decorated(false)
                    .resizable(true)
                    .css_classes(["desktop-window"])
                    .build();
                window.init_layer_shell();
                window.set_namespace("dawnshell-desktop");
                window.set_layer(Layer::Background);
                window.set_keyboard_mode(KeyboardMode::None);
                window.set_exclusive_zone(-1);
                window.set_anchor(Edge::Top, true);
                window.set_anchor(Edge::Bottom, true);
                window.set_anchor(Edge::Left, true);
                window.set_anchor(Edge::Right, true);
                window.set_monitor(mon);
                let root = Box::builder()
                    .orientation(Orientation::Vertical)
                    .hexpand(true)
                    .vexpand(true)
                    .halign(Align::Fill)
                    .valign(Align::Fill)
                    .overflow(Overflow::Hidden)
                    .can_target(true)
                    .css_classes(["desktop-root"])
                    .build();
                let picture = Picture::builder()
                    .content_fit(ContentFit::Cover)
                    .hexpand(true)
                    .vexpand(true)
                    .halign(Align::Fill)
                    .valign(Align::Fill)
                    .can_shrink(true)
                    .can_target(false)
                    .build();
                root.append(&picture);
                window.set_child(Some(&root));
                attach_desktop_menu(
                    &root,
                    handle.clone(),
                    open_control.clone(),
                    open_settings.clone(),
                    open_wallpaper.clone(),
                    open_launcher.clone(),
                    open_capture.clone(),
                );
                window.present();
                handle.surfaces.borrow_mut().push(DesktopSurface {
                    window,
                    picture,
                    media: None,
                    connector: name.clone(),
                });
            }
            if let Some(spec) = handle.active_spec.borrow().clone() {
                handle.apply_media_or_image(&spec);
            }
        })
    };
    sync_surfaces();
    if let Some(display) = gdk::Display::default() {
        let sync = sync_surfaces.clone();
        display
            .monitors()
            .connect_items_changed(move |_, _, _, _| sync());
    }

    // Kebijakan hemat daya: jeda video saat baterai <=20% & discharging,
    // resume saat kondisi normal (tidak menimpa jeda Game Mode manual
    // karena hanya mengubah state bila kebijakan baterai yang memicu).
    {
        let handle_batt = handle.clone();
        let battery_paused = Rc::new(std::cell::Cell::new(false));
        gtk::glib::timeout_add_local(std::time::Duration::from_secs(60), move || {
            let low = battery_low_discharging();
            if low && !battery_paused.get() {
                battery_paused.set(true);
                handle_batt.set_paused(true);
            } else if !low && battery_paused.get() {
                battery_paused.set(false);
                handle_batt.set_paused(false);
            }
            gtk::glib::ControlFlow::Continue
        });
    }
    handle
}

fn battery_low_discharging() -> bool {
    let Ok(rd) = std::fs::read_dir("/sys/class/power_supply") else {
        return false;
    };
    for entry in rd.flatten() {
        let base = entry.path();
        let kind = std::fs::read_to_string(base.join("type")).unwrap_or_default();
        if kind.trim() != "Battery" {
            continue;
        }
        let status = std::fs::read_to_string(base.join("status")).unwrap_or_default();
        let cap: i32 = std::fs::read_to_string(base.join("capacity"))
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(100);
        if status.trim() == "Discharging" && cap <= 20 {
            return true;
        }
    }
    false
}

fn attach_desktop_menu(
    root: &Box,
    handle: DesktopHandle,
    open_control: Rc<dyn Fn()>,
    open_settings: Rc<dyn Fn()>,
    open_wallpaper: Rc<dyn Fn()>,
    open_launcher: Rc<dyn Fn()>,
    open_capture: Rc<dyn Fn()>,
) {
    context_menu::attach_right_click(root, move |target, x, y| {
        let has_wall = handle.settings.borrow().wallpaper.is_some();
        let mut items = vec![
            MenuItem::header("Desktop"),
            MenuItem::action("view-grid-symbolic", "App Launcher (Mod)", {
                let cb = open_launcher.clone();
                move || cb()
            }),
            MenuItem::action("camera-photo-symbolic", "Screenshot & Rekam Layar", {
                let cb = open_capture.clone();
                move || cb()
            }),
            MenuItem::action(
                "preferences-desktop-wallpaper",
                "Pilih Wallpaper (Mod+W)",
                {
                    let cb = open_wallpaper.clone();
                    move || cb()
                },
            ),
        ];
        if has_wall {
            let h = handle.clone();
            items.push(MenuItem::action(
                "edit-delete-symbolic",
                "Hapus Wallpaper",
                move || h.set_wallpaper(None),
            ));
        }
        items.push(MenuItem::sep());
        items.push(MenuItem::action(
            "document-edit-symbolic",
            "Edit Widget Desktop",
            || {
                let _ = Command::new("dawnshell-ctl")
                    .arg("widgets")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
            },
        ));
        items.push(MenuItem::action(
            "audio-x-generic-symbolic",
            "Music Player & EQ",
            || {
                let _ = Command::new("dawnshell-ctl")
                    .arg("music")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
            },
        ));
        items.push(MenuItem::action(
            "preferences-other-symbolic",
            "Control Center",
            {
                let cb = open_control.clone();
                move || cb()
            },
        ));
        items.push(MenuItem::action("preferences-system", "Pengaturan", {
            let cb = open_settings.clone();
            move || cb()
        }));
        items.push(MenuItem::action(
            "utilities-terminal",
            "Buka Terminal",
            launch_terminal,
        ));
        items.push(MenuItem::action(
            "preferences-desktop-activities",
            "Toggle Overview",
            ipc::toggle_overview,
        ));
        let rect = gdk::Rectangle::new(x.round() as i32, y.round() as i32, 1, 1);
        context_menu::show::<fn()>(target, Some(rect), PositionType::Bottom, items, None);
    });
}

fn launch_terminal() {
    for bin in ["kitty", "alacritty", "foot", "wezterm"] {
        if Command::new(bin)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return;
        }
    }
}
