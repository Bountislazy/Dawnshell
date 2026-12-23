use crate::context_menu::{self, MenuItem};
use crate::ipc;
use crate::settings::Settings;
use gtk::prelude::*;
use gtk::{
    gdk, Align, Application, ApplicationWindow, Box, ContentFit, MediaFile, Orientation, Overflow,
    Picture, PositionType,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;

pub const VIDEO_EXTS: &[&str] = &["mp4", "webm", "mkv", "mov", "m4v", "avi", "ogv", "gif"];

pub fn is_video_path(path: &Path) -> bool {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|ext| VIDEO_EXTS.contains(&ext.as_str()))
}

/// Surface latar belakang layar utama (`Layer::Background`, penuh 100% layar):
/// - Mendukung wallpaper gambar statis dan wallpaper live (video via GTK4 `MediaFile` native)
/// - `resizable(true)` + `ContentFit::Fill` mengisi 100% layar penuh tanpa di-crop
/// - Klik kanan di titik mana saja pada layar utama membuka context menu Desktop
#[derive(Clone)]
pub struct DesktopHandle {
    picture: Picture,
    media: Rc<RefCell<Option<MediaFile>>>,
    settings: Rc<RefCell<Settings>>,
}

impl DesktopHandle {
    pub fn set_wallpaper(&self, path: Option<PathBuf>) {
        self.apply_media_or_image(path.as_deref());
        if let Some(ref p) = path {
            if !is_video_path(p) {
                let _ = crate::wallpaper_luma::sample_luminance(p);
            }
        }

        let mut s = self.settings.borrow_mut();
        s.wallpaper = path
            .filter(|p| p.is_file())
            .map(|p| p.to_string_lossy().to_string());
        let is_wall_theme = s.theme == crate::theme::ThemeId::Wallpaper;
        let wall_path = s.wallpaper.clone();
        s.save();
        drop(s);

        if is_wall_theme {
            crate::matugen::apply_from_wallpaper(wall_path.as_deref().map(Path::new));
            crate::theme::apply(crate::theme::ThemeId::Wallpaper);
        }
    }

    /// Jeda atau lanjutkan pemutaran live video wallpaper (dipakai Game Mode saat fullscreen).
    pub fn set_paused(&self, paused: bool) {
        if let Some(ref mf) = *self.media.borrow() {
            mf.set_playing(!paused);
        }
    }

    fn apply_media_or_image(&self, path: Option<&Path>) {
        // Hentikan dan bebaskan decoder video lama segera agar RAM selalu hemat
        if let Some(prev) = self.media.borrow_mut().take() {
            prev.set_playing(false);
            prev.clear();
        }

        match path {
            Some(p) if p.is_file() && is_video_path(p) => {
                let mf = MediaFile::for_filename(p);
                mf.set_muted(true);
                mf.set_loop(true);
                // Pastikan video selalu auto-reload/replay di backend GStreamer GTK4
                mf.connect_ended_notify(|m| {
                    if m.is_ended() {
                        m.seek(0);
                        m.set_playing(true);
                    }
                });
                mf.connect_prepared_notify(|m| {
                    if m.is_prepared() {
                        m.set_muted(true);
                        m.set_loop(true);
                        m.set_playing(true);
                    }
                });
                mf.set_playing(true);
                self.picture.set_paintable(Some(&mf));
                self.picture.set_visible(true);
                *self.media.borrow_mut() = Some(mf);
            }
            Some(p) if p.is_file() => {
                self.picture.set_filename(Some(p));
                self.picture.set_visible(true);
            }
            _ => {
                self.picture.set_paintable(None::<&gdk::Paintable>);
                self.picture.set_visible(false);
            }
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
    let window = ApplicationWindow::builder()
        .application(app)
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
        .content_fit(ContentFit::Fill)
        .hexpand(true)
        .vexpand(true)
        .halign(Align::Fill)
        .valign(Align::Fill)
        .can_shrink(true)
        .can_target(false)
        .build();

    root.append(&picture);
    window.set_child(Some(&root));

    let handle = DesktopHandle {
        picture,
        media: Rc::new(RefCell::new(None)),
        settings: settings.clone(),
    };

    let initial_wall = settings.borrow().wallpaper.clone().map(PathBuf::from);
    handle.apply_media_or_image(initial_wall.as_deref());

    // Context menu klik kanan penuh 1 layar
    let handle_menu = handle.clone();
    let open_control = Rc::new(on_open_control);
    let open_settings = Rc::new(on_open_settings);
    let open_wallpaper = Rc::new(on_open_wallpaper);
    let open_launcher = Rc::new(on_open_launcher);
    let open_capture = Rc::new(on_open_capture);
    context_menu::attach_right_click(&root, move |target, x, y| {
        let has_wall = handle_menu.settings.borrow().wallpaper.is_some();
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
            let h = handle_menu.clone();
            items.push(MenuItem::action(
                "edit-delete-symbolic",
                "Hapus Wallpaper",
                move || {
                    h.set_wallpaper(None);
                },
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
        items.push(MenuItem::action("preferences-other-symbolic", "Control Center", {
            let cb = open_control.clone();
            move || cb()
        }));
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

    window.present();
    handle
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
