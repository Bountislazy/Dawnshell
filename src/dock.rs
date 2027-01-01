use crate::context_menu::{self, MenuItem};
use crate::icons;
use crate::ipc::{close_window, focus_window, kill_window, minimize_window, WindowInfo};
use crate::motion;
use crate::motion::attached_shape::{content_margins_with, AttachEdge, AttachedShape, DockSide};
use crate::settings::{DockStyle, PinnedApp, Settings};
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, Button, DropTarget,
    EventControllerMotion, IconTheme, Image, Label, Orientation, Overflow, Overlay, PositionType,
    PropagationPhase, Separator,
};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

const DOCK_EAR_RADIUS: f64 = 18.0;
const DOCK_CARD_RADIUS: f64 = 14.0;
const DOCK_PADDING: i32 = 8;
/// Tinggi strip input di tepi bawah layar (px) saat dock auto-hide.
const HOVER_STRIP_PX: i32 = 8;

struct DefaultCandidate {
    name: &'static str,
    bin: &'static str,
    app_id: &'static str,
    icons: &'static [&'static str],
    fallback_glyph: &'static str,
}

/// Kelompok aplikasi bawaan yang di-pin jika pengguna belum mengubah pin.
const DEFAULT_GROUPS: &[&[DefaultCandidate]] = &[
    &[
        DefaultCandidate {
            name: "Kitty",
            bin: "kitty",
            app_id: "kitty",
            icons: &["kitty", "utilities-terminal"],
            fallback_glyph: "󰄛",
        },
        DefaultCandidate {
            name: "Alacritty",
            bin: "alacritty",
            app_id: "alacritty",
            icons: &["Alacritty", "alacritty", "utilities-terminal"],
            fallback_glyph: "󰆍",
        },
        DefaultCandidate {
            name: "Foot",
            bin: "foot",
            app_id: "foot",
            icons: &["foot", "utilities-terminal"],
            fallback_glyph: "󰆍",
        },
    ],
    &[
        DefaultCandidate {
            name: "Firefox",
            bin: "firefox",
            app_id: "firefox",
            icons: &["firefox", "web-browser"],
            fallback_glyph: "󰈹",
        },
        DefaultCandidate {
            name: "Chromium",
            bin: "chromium",
            app_id: "chromium",
            icons: &["chromium", "web-browser"],
            fallback_glyph: "󰊯",
        },
        DefaultCandidate {
            name: "Zen Browser",
            bin: "zen-browser",
            app_id: "zen",
            icons: &["zen-browser", "web-browser"],
            fallback_glyph: "󰖟",
        },
    ],
    &[
        DefaultCandidate {
            name: "Files",
            bin: "rustyfiles",
            app_id: "rustyfiles",
            icons: &["rustyfiles", "system-file-manager"],
            fallback_glyph: "󰉋",
        },
        DefaultCandidate {
            name: "Files",
            bin: "nautilus",
            app_id: "org.gnome.nautilus",
            icons: &["org.gnome.Nautilus", "system-file-manager"],
            fallback_glyph: "󰉋",
        },
        DefaultCandidate {
            name: "Files",
            bin: "dolphin",
            app_id: "org.kde.dolphin",
            icons: &["org.kde.dolphin", "system-file-manager"],
            fallback_glyph: "󰉋",
        },
    ],
    &[
        DefaultCandidate {
            name: "Zed",
            bin: "zeditor",
            app_id: "dev.zed.zed",
            icons: &["dev.zed.Zed", "zed", "text-editor"],
            fallback_glyph: "󰨞",
        },
        DefaultCandidate {
            name: "Zed",
            bin: "zed",
            app_id: "dev.zed.zed",
            icons: &["dev.zed.Zed", "zed", "text-editor"],
            fallback_glyph: "󰨞",
        },
        DefaultCandidate {
            name: "VS Code",
            bin: "code",
            app_id: "code",
            icons: &["visual-studio-code", "code", "text-editor"],
            fallback_glyph: "󰨞",
        },
    ],
    &[DefaultCandidate {
        name: "Volume Control",
        bin: "pavucontrol",
        app_id: "org.pulseaudio.pavucontrol",
        icons: &["multimedia-volume-control", "audio-volume-high"],
        fallback_glyph: "󰕾",
    }],
];

#[derive(Clone)]
pub struct DockHandle {
    window: ApplicationWindow,
    wrapper: Overlay,
    items: Box,
    shape: AttachedShape,
    settings: Rc<RefCell<Settings>>,
    pinned: Rc<RefCell<Vec<PinnedApp>>>,
    last_windows: Rc<RefCell<Vec<WindowInfo>>>,
    auto_hide: Rc<Cell<bool>>,
    visible_pref: Rc<Cell<bool>>,
    show_running: Rc<Cell<bool>>,
    icon_size: Rc<Cell<i32>>,
    has_maximized: Rc<Cell<bool>>,
    peeking: Rc<Cell<bool>>,
    menu_open: Rc<Cell<bool>>,
    /// Disembunyikan paksa (Settings attach-bawah sedang menggantikan dock).
    suppressed: Rc<Cell<bool>>,
    /// Tanda tangan render terakhir; geometri window berubah tidak perlu
    /// membangun ulang seluruh tombol dock.
    last_render_sig: Rc<RefCell<String>>,
    hidden: Rc<Cell<bool>>,
    leave_gen: Rc<Cell<u64>>,
    on_open_launcher: Rc<dyn Fn()>,
    on_open_settings: Rc<dyn Fn()>,
}

impl DockHandle {
    /// Perbarui daftar aplikasi aktif/diminimize sekaligus cek apakah Dock harus
    /// auto-hide (smart dodge: sembunyi saat window maximized ATAU window aktif menghalangi area Dock).
    pub fn update_windows(&self, windows: &[WindowInfo]) {
        if *self.last_windows.borrow() == windows {
            return;
        }
        *self.last_windows.borrow_mut() = windows.to_vec();

        let should_dodge = self.dock_is_obstructed(windows);
        if self.has_maximized.replace(should_dodge) != should_dodge {
            if !should_dodge {
                self.peeking.set(false);
            }
            self.sync_visibility();
        }

        self.render(windows);
    }

    fn dock_is_obstructed(&self, windows: &[WindowInfo]) -> bool {
        let (mon_x, mon_y, mon_w, mon_h) = self
            .window
            .surface()
            .and_then(|s| gtk::prelude::WidgetExt::display(&self.window).monitor_at_surface(&s))
            .map(|m| {
                let g = m.geometry();
                (g.x(), g.y(), g.width(), g.height())
            })
            .unwrap_or((0, 0, 1920, 1080));

        let dock_w = self.wrapper.width().max(260);
        let dock_h = self.wrapper.height().max(56);
        let dock_x1 = mon_x + (mon_w - dock_w) / 2;
        let dock_x2 = dock_x1 + dock_w;
        let dock_y1 = mon_y + mon_h - dock_h - 6;
        let dock_y2 = mon_y + mon_h;

        windows.iter().any(|w| {
            if !w.visible || w.minimized {
                return false;
            }
            if w.maximized || w.fullscreen {
                return true;
            }
            // Semua window terlihat (float/drift/tile) yang menimpa area dock,
            // bukan hanya yang aktif.
            w.width > 0
                && w.height > 0
                && w.x < dock_x2
                && (w.x + w.width) > dock_x1
                && w.y < dock_y2
                && (w.y + w.height) > dock_y1
        })
    }

    pub fn set_auto_hide(&self, enabled: bool) {
        if self.auto_hide.replace(enabled) != enabled {
            if !enabled {
                self.peeking.set(false);
            }
            self.sync_visibility();
        }
    }

    /// Sembunyikan/tampilkan dock paksa, di luar preferensi & auto-hide
    /// (dipakai saat Settings attach-bawah menggantikan posisi dock).
    pub fn set_suppressed(&self, suppressed: bool) {
        if self.suppressed.replace(suppressed) != suppressed {
            if suppressed {
                self.peeking.set(false);
                self.sync_visibility();
            } else {
                // Tampilkan dock sesaat saat kembali menggantikan Settings,
                // walau auto-hide sedang aktif karena window maximized;
                // sembunyi lagi bila pointer tidak menghampirinya.
                self.peeking.set(true);
                self.sync_visibility();
                let gen = self.leave_gen.get().wrapping_add(1);
                self.leave_gen.set(gen);
                let h = self.clone();
                glib::timeout_add_local_once(Duration::from_millis(1600), move || {
                    if h.leave_gen.get() == gen && !h.menu_open.get() {
                        h.peeking.set(false);
                        h.sync_visibility();
                    }
                });
            }
        }
    }

    pub fn set_visible_pref(&self, visible: bool) {
        if self.visible_pref.replace(visible) != visible {
            self.peeking.set(false);
            self.sync_visibility();
        }
    }

    pub fn set_reduced_motion(&self, reduced: bool) {
        motion::set_class(&self.window, "reduced-motion", reduced);
    }

    /// Render ulang ikon dock segera setelah mode ikon diganti di pengaturan.
    pub fn refresh_icons(&self) {
        // Paksa render ulang walau tanda tangan window tidak berubah
        // (mode ikon/tema baru saja diganti).
        self.last_render_sig.borrow_mut().clear();
        let wins = self.last_windows.borrow().clone();
        self.render(&wins);
    }

    /// Terapkan seluruh kustomisasi Dock secara real-time.
    pub fn apply_settings(&self, s: &Settings) {
        self.apply_dock_style(s.dock_style);
        self.apply_dock_scale(s.dock_scale);
        self.set_auto_hide(s.dock_auto_hide);
        self.set_visible_pref(s.dock_visible);
        let mut need_render = self.show_running.replace(s.dock_show_running) != s.dock_show_running;
        let next_px = s.dock_icon_size.clamp(16, 40);
        if self.icon_size.replace(next_px) != next_px {
            need_render = true;
        }
        let target_pins = s.pinned_apps.clone().unwrap_or_else(detect_default_pinned);
        if *self.pinned.borrow() != target_pins {
            *self.pinned.borrow_mut() = target_pins;
            need_render = true;
        }
        if need_render {
            let wins = self.last_windows.borrow().clone();
            self.render(&wins);
        }
    }

    /// Gaya dock berlaku untuk semua tema: warna dari variabel tema,
    /// bentuk/kilap dari kelas CSS. Klasik memakai bentuk menempel
    /// Cairo; gaya lain mengambang dengan latar CSS.
    fn apply_dock_scale(&self, scale: f32) {
        for class in [
            "dock-scale-60",
            "dock-scale-70",
            "dock-scale-80",
            "dock-scale-90",
        ] {
            self.wrapper.remove_css_class(class);
        }
        let pct = (scale.clamp(0.6, 1.0) * 100.0).round() as i32;
        if pct < 100 {
            self.wrapper.add_css_class(&format!("dock-scale-{pct}"));
        }
    }

    fn apply_dock_style(&self, style: DockStyle) {
        for class in [
            "dock-style-classic",
            "dock-style-glossy",
            "dock-style-pill",
            "dock-style-glass",
            "dock-style-minimal",
        ] {
            self.wrapper.remove_css_class(class);
        }
        self.wrapper.add_css_class(style.css_class());
        self.shape.area.set_visible(style == DockStyle::Classic);
    }

    pub fn pinned_apps_snapshot(&self) -> Vec<PinnedApp> {
        self.pinned.borrow().clone()
    }

    pub fn reset_default_pins(&self) {
        let defaults = detect_default_pinned();
        *self.pinned.borrow_mut() = defaults;
        {
            let mut s = self.settings.borrow_mut();
            s.pinned_apps = None;
            s.save();
        }
        let wins = self.last_windows.borrow().clone();
        self.render(&wins);
    }

    pub fn is_pinned(&self, app_id: &str) -> bool {
        self.pinned
            .borrow()
            .iter()
            .any(|p| p.app_id.eq_ignore_ascii_case(app_id))
    }

    pub fn pin_app(&self, app: PinnedApp) {
        {
            let mut list = self.pinned.borrow_mut();
            if list
                .iter()
                .any(|p| p.app_id.eq_ignore_ascii_case(&app.app_id))
            {
                return;
            }
            list.push(app);
            let mut s = self.settings.borrow_mut();
            s.pinned_apps = Some(list.clone());
            s.save();
        }
        let wins = self.last_windows.borrow().clone();
        self.render(&wins);
    }

    pub fn unpin_app(&self, app_id: &str) {
        {
            let mut list = self.pinned.borrow_mut();
            let before = list.len();
            list.retain(|p| !p.app_id.eq_ignore_ascii_case(app_id));
            if list.len() == before {
                return;
            }
            let mut s = self.settings.borrow_mut();
            s.pinned_apps = Some(list.clone());
            s.save();
        }
        let wins = self.last_windows.borrow().clone();
        self.render(&wins);
    }

    /// Satu surface Wayland (`Layer::Top`, `exclusive_zone = 0`):
    /// - Tetap berada di atas semua window aplikasi (normal, floating, maupun maximized),
    ///   namun berada di bawah modal `Layer::Overlay` (App Launcher, Control Center, Wallpaper)
    ///   agar ikut ter-blur di belakang pop up modal.
    /// - Saat auto-hide aktif, dock bergeser turun (`translateY`) dan input_region menyempit
    ///   hanya ke strip 8px di tepi bawah agar klik di atasnya langsung tembus ke window.
    fn sync_visibility(&self) {
        self.window.set_layer(Layer::Top);
        self.window.set_exclusive_zone(0);

        if !self.visible_pref.get() || self.suppressed.get() {
            self.hidden.set(true);
            motion::set_class(&self.wrapper, "dock-hidden", true);
            self.window.set_visible(false);
            return;
        }

        if !self.window.is_visible() {
            self.window.present();
        }

        let should_hide = self.auto_hide.get()
            && self.has_maximized.get()
            && !self.peeking.get()
            && !self.menu_open.get();
        self.hidden.set(should_hide);
        motion::set_class(&self.wrapper, "dock-hidden", should_hide);
        self.apply_input_region();
    }

    fn apply_input_region(&self) {
        let Some(surface) = self.window.surface() else {
            return;
        };
        let w = surface.width().max(self.window.width()).max(1);
        let h = surface.height().max(self.window.height()).max(1);
        apply_region_for(&surface, w, h, self.hidden.get());
    }

    fn render(&self, windows: &[WindowInfo]) {
        // Dock hanya peduli identitas/status window, bukan geometrinya:
        // lewati rebuild penuh bila tanda tangannya sama.
        let mut sig = format!(
            "{}|{}|{:?}|",
            self.icon_size.get(),
            self.show_running.get(),
            self.pinned.borrow()
        );
        for w in windows {
            sig.push_str(&format!(
                "{}:{}:{}:{}:{}:{};",
                w.id, w.app_id, w.title, w.active, w.minimized, w.urgent
            ));
        }
        if *self.last_render_sig.borrow() == sig && self.items.first_child().is_some() {
            return;
        }
        *self.last_render_sig.borrow_mut() = sig;
        dock_log(&format!(
            "render windows={:?}",
            windows
                .iter()
                .map(|w| format!(
                    "{}|{}|active={}|min={}",
                    w.app_id, w.title, w.active, w.minimized
                ))
                .collect::<Vec<_>>()
        ));
        while let Some(child) = self.items.first_child() {
            self.items.remove(&child);
        }

        let icon_theme = gdk::Display::default().map(|d| IconTheme::for_display(&d));
        let pinned_snapshot = self.pinned.borrow().clone();
        let mut matched_ids: Vec<&str> = Vec::new();

        let icon_px = self.icon_size.get();
        // 0. Tombol App Launcher (gaya macOS Launchpad) di sisi kiri dock
        let launcher_btn = self.build_launcher_button(icon_theme.as_ref(), icon_px);
        self.items.append(&launcher_btn);
        let sep_launch = Separator::builder()
            .orientation(Orientation::Vertical)
            .css_classes(["dock-sep"])
            .build();
        self.items.append(&sep_launch);

        // 1. Aplikasi pinned + status running / active / minimized
        for app in &pinned_snapshot {
            let matches: Vec<WindowInfo> = windows
                .iter()
                .filter(|w| matches_pinned(app, &w.app_id, &w.title))
                .map(|w| {
                    matched_ids.push(w.id.as_str());
                    w.clone()
                })
                .collect();

            // Ikon pinned diterima apa adanya; resolusi file lintas tema
            // ditangani icons::apply_app_icon_name (jaring permanen).
            let icon_name = app
                .icon
                .clone()
                .or_else(|| {
                    icon_theme
                        .as_ref()
                        .and_then(|theme| resolve_app_icon(theme, &app.app_id))
                })
                .or_else(|| {
                    icon_theme
                        .as_ref()
                        .and_then(|theme| resolve_app_icon(theme, &app.bin))
                })
                .or_else(|| Some("application-x-executable".to_string()));

            let btn =
                self.build_dock_button(app.clone(), true, icon_name.as_deref(), icon_px, &matches);
            self.items.append(&btn);
        }

        // 2. Aplikasi running / minimized lain di luar daftar pinned
        if self.show_running.get() {
            let unpinned: Vec<&WindowInfo> = windows
                .iter()
                .filter(|w| !matched_ids.contains(&w.id.as_str()))
                .collect();

            if !unpinned.is_empty() && !pinned_snapshot.is_empty() {
                let sep = Separator::builder()
                    .orientation(Orientation::Vertical)
                    .css_classes(["dock-sep"])
                    .build();
                self.items.append(&sep);
            }

            for win in unpinned {
                let (name, bin, desktop_icon) = resolve_desktop_entry(&win.app_id, &win.title);
                let icon_name = desktop_icon
                    .clone()
                    .or_else(|| {
                        icon_theme
                            .as_ref()
                            .and_then(|theme| resolve_app_icon(theme, &win.app_id))
                    })
                    .or_else(|| Some("application-x-executable".to_string()));

                let app = PinnedApp {
                    name,
                    bin,
                    app_id: win.app_id.clone(),
                    icon: icon_name.clone().or(desktop_icon),
                    fallback_glyph: "󰣆".to_string(),
                };

                let btn = self.build_dock_button(
                    app,
                    false,
                    icon_name.as_deref(),
                    icon_px,
                    std::slice::from_ref(win),
                );
                self.items.append(&btn);
            }
        }

        self.shape.area.queue_draw();

        let this = self.clone();
        glib::idle_add_local_once(move || this.apply_input_region());
    }

    fn build_launcher_button(&self, icon_theme: Option<&IconTheme>, icon_px: i32) -> Button {
        let fallback_icon = icon_theme
            .and_then(|t| {
                ["view-app-grid-symbolic", "view-grid-symbolic", "start-here"]
                    .into_iter()
                    .find(|n| t.has_icon(n))
            })
            .unwrap_or("view-grid-symbolic");

        let img = icons::image(&["launcher", "apps"], fallback_icon, icon_px);
        img.add_css_class("dock-icon");
        img.add_css_class("dock-launcher-icon");

        let dot = Box::builder()
            .halign(Align::Center)
            .css_classes(["dock-dot"])
            .build();

        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(3)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();
        content.append(&img);
        content.append(&dot);

        let btn = Button::builder()
            .child(&content)
            .tooltip_text("App Launcher (Mod)")
            .css_classes(["dock-item", "dock-launcher-btn"])
            .build();

        let cb = self.on_open_launcher.clone();
        btn.connect_clicked(move |_| cb());

        btn
    }

    fn build_dock_button(
        &self,
        app: PinnedApp,
        is_pinned: bool,
        icon_name: Option<&str>,
        icon_px: i32,
        windows: &[WindowInfo],
    ) -> Button {
        let any_running = !windows.is_empty();
        let any_active = windows.iter().any(|w| w.active);
        let any_minimized = windows.iter().any(|w| w.minimized);
        let all_minimized = any_running && windows.iter().all(|w| w.minimized);
        let any_urgent = windows.iter().any(|w| w.urgent);

        let mut classes = vec!["dock-item"];
        if any_active {
            classes.push("active");
        } else if all_minimized {
            classes.push("minimized");
        } else if any_running {
            classes.push("running");
        }

        let tooltip = if windows.len() == 1 {
            let w = &windows[0];
            let title = if w.title.is_empty() {
                app.name.as_str()
            } else {
                w.title.as_str()
            };
            if w.minimized {
                format!("{title} (Minimized — klik: buka, klik kanan: menu)")
            } else if w.active {
                format!("{title} (Aktif — klik: minimize, klik kanan: menu)")
            } else {
                format!("{title} (Klik: fokus, klik kanan: menu)")
            }
        } else if windows.len() > 1 {
            let min_count = windows.iter().filter(|w| w.minimized).count();
            if min_count > 0 {
                format!(
                    "{} ({} jendela, {min_count} minimized)",
                    app.name,
                    windows.len()
                )
            } else {
                format!("{} ({} jendela aktif)", app.name, windows.len())
            }
        } else {
            format!("{} (Klik kanan: menu)", app.name)
        };

        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(3)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();

        if let Some(name) = icon_name {
            let img = Image::builder()
                .pixel_size(icon_px)
                .css_classes(["dock-icon"])
                .build();
            // Sumber utama: ikon langsung dari .desktop aplikasi.
            if !icons::apply_desktop_app_icon(&img, &app.app_id, &app.bin, icon_px) {
                icons::apply_app_icon_name(&img, name, icon_px);
            }
            content.append(&img);
        } else {
            let lbl = Label::builder()
                .label(&app.fallback_glyph)
                .css_classes(["dock-glyph"])
                .build();
            content.append(&lbl);
        }

        let dot = Box::builder()
            .halign(Align::Center)
            .css_classes(indicator_classes(
                any_active,
                any_minimized,
                any_running,
                any_urgent,
            ))
            .build();
        content.append(&dot);

        let btn = Button::builder()
            .child(&content)
            .tooltip_text(&tooltip)
            .css_classes(classes)
            .build();

        // Drag & drop berkas dari jendela mana pun:
        // - drag masuk dock -> dock muncul (peek)
        // - hover ikon 650ms sambil drag -> aplikasi dibuka/diangkat
        //   (spring-loaded), drag bisa dilanjut masuk ke jendelanya
        // - drop di ikon -> aplikasi dibuka dengan berkas tersebut
        {
            let drop = DropTarget::new(
                gdk::FileList::static_type(),
                gdk::DragAction::COPY | gdk::DragAction::MOVE,
            );
            let hover_gen = Rc::new(Cell::new(0u64));
            let h_enter = self.clone();
            let gen_enter = hover_gen.clone();
            let wins_enter = windows.to_vec();
            let bin_enter = app.bin.clone();
            drop.connect_enter(move |_, _, _| {
                h_enter.peeking.set(true);
                h_enter.sync_visibility();
                let gen = gen_enter.get().wrapping_add(1);
                gen_enter.set(gen);
                let gen2 = gen_enter.clone();
                let wins = wins_enter.clone();
                let bin = bin_enter.clone();
                glib::timeout_add_local_once(Duration::from_millis(650), move || {
                    if gen2.get() != gen {
                        return;
                    }
                    if let Some(w) = wins.first() {
                        focus_window(&w.id);
                    } else if !bin.is_empty() {
                        spawn_app(&bin);
                    }
                });
                gdk::DragAction::COPY
            });
            let gen_leave = hover_gen.clone();
            drop.connect_leave(move |_| {
                gen_leave.set(gen_leave.get().wrapping_add(1));
            });
            let wins_drop = windows.to_vec();
            let bin_drop = app.bin.clone();
            drop.connect_drop(move |_, value, _, _| {
                let Ok(list) = value.get::<gdk::FileList>() else {
                    return false;
                };
                let paths: Vec<String> = list
                    .files()
                    .iter()
                    .filter_map(|f| f.path())
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
                if paths.is_empty() {
                    return false;
                }
                dock_log(&format!("drop bin={bin_drop} files={paths:?}"));
                if let Some(w) = wins_drop.first() {
                    focus_window(&w.id);
                }
                if !bin_drop.is_empty() {
                    let mut parts = bin_drop.split_whitespace();
                    if let Some(bin) = parts.next() {
                        let _ = Command::new(bin)
                            .args(parts)
                            .args(&paths)
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn();
                    }
                }
                true
            });
            btn.add_controller(drop);
        }

        // Klik kiri: fokus/restore/minimize atau luncurkan jika belum berjalan
        let wins_left = windows.to_vec();
        let bin_left = app.bin.clone();
        let log_name = app.name.clone();
        let log_id = app.app_id.clone();
        btn.connect_clicked(move |_| {
            dock_log(&format!(
                "click app={log_name} app_id={log_id} bin={bin_left} windows={}",
                wins_left.len()
            ));
            if wins_left.is_empty() {
                spawn_app(&bin_left);
                return;
            }
            if let Some(w) = wins_left.iter().find(|w| w.minimized) {
                focus_window(&w.id);
            } else if let Some(w) = wins_left.iter().find(|w| !w.active) {
                focus_window(&w.id);
            } else if let Some(w) = wins_left.first() {
                minimize_window(&w.id);
            }
        });

        // Klik kanan: Context Menu (Open New Window, Pin/Unpin, Minimize/Restore, Close, End Task)
        let dock_ctx = self.clone();
        let app_ctx = app.clone();
        let wins_ctx = windows.to_vec();
        context_menu::attach_right_click(&btn, move |target, _, _| {
            dock_ctx.menu_open.set(true);
            dock_ctx
                .leave_gen
                .set(dock_ctx.leave_gen.get().wrapping_add(1));

            let mut items = vec![MenuItem::header(app_ctx.name.clone())];

            if !app_ctx.bin.is_empty() {
                let bin = app_ctx.bin.clone();
                items.push(MenuItem::action(
                    "window-new-symbolic",
                    "Open New Window",
                    move || {
                        spawn_app(&bin);
                    },
                ));
            }

            if is_pinned {
                let h = dock_ctx.clone();
                let id = app_ctx.app_id.clone();
                items.push(MenuItem::action(
                    "window-pin",
                    "Unpin dari Dock",
                    move || {
                        h.unpin_app(&id);
                    },
                ));
            } else if !app_ctx.app_id.is_empty() {
                let h = dock_ctx.clone();
                let pin_item = app_ctx.clone();
                items.push(MenuItem::action("window-pin", "Pin ke Dock", move || {
                    h.pin_app(pin_item.clone());
                }));
            }

            if !wins_ctx.is_empty() {
                items.push(MenuItem::sep());

                if let Some(w) = wins_ctx.iter().find(|w| w.minimized) {
                    let wid = w.id.clone();
                    items.push(MenuItem::action(
                        "window-restore-symbolic",
                        "Restore Window",
                        move || {
                            focus_window(&wid);
                        },
                    ));
                } else if let Some(w) = wins_ctx.iter().find(|w| w.active) {
                    let wid = w.id.clone();
                    items.push(MenuItem::action(
                        "window-minimize-symbolic",
                        "Minimize",
                        move || {
                            minimize_window(&wid);
                        },
                    ));
                } else if let Some(w) = wins_ctx.first() {
                    let wid = w.id.clone();
                    items.push(MenuItem::action(
                        "window-restore-symbolic",
                        "Fokuskan Window",
                        move || {
                            focus_window(&wid);
                        },
                    ));
                }

                // Close (graceful)
                let close_target = wins_ctx
                    .iter()
                    .find(|w| w.active)
                    .or_else(|| wins_ctx.first())
                    .map(|w| w.id.clone());
                if let Some(wid) = close_target {
                    items.push(MenuItem::action(
                        "window-close-symbolic",
                        "Close",
                        move || {
                            close_window(&wid);
                        },
                    ));
                }

                // End Task (kill paksa semua jendela/PID terkait)
                let kill_targets: Vec<(String, u32)> =
                    wins_ctx.iter().map(|w| (w.id.clone(), w.pid)).collect();
                items.push(MenuItem::danger(
                    "process-stop-symbolic",
                    "End Task",
                    move || {
                        for (wid, pid) in &kill_targets {
                            kill_window(wid, *pid);
                        }
                    },
                ));
            }

            let h_closed = dock_ctx.clone();
            context_menu::show(
                target,
                None,
                PositionType::Top,
                items,
                Some(move || {
                    h_closed.menu_open.set(false);
                    if h_closed.peeking.get() {
                        let gen = h_closed.leave_gen.get().wrapping_add(1);
                        h_closed.leave_gen.set(gen);
                        let h = h_closed.clone();
                        glib::timeout_add_local_once(Duration::from_millis(380), move || {
                            if h.leave_gen.get() == gen && h.peeking.get() && !h.menu_open.get() {
                                h.peeking.set(false);
                                h.sync_visibility();
                            }
                        });
                    }
                }),
            );
        });

        btn
    }
}

fn apply_region_for(surface: &gdk::Surface, w: i32, h: i32, hidden: bool) {
    let rect = if hidden {
        let strip = HOVER_STRIP_PX.min(h).max(1);
        cairo::RectangleInt::new(0, (h - strip).max(0), w.max(1), strip)
    } else {
        cairo::RectangleInt::new(0, 0, w.max(1), h.max(1))
    };
    let region = cairo::Region::create_rectangle(&rect);
    surface.set_input_region(&region);
}

pub fn build_dock<F, L>(
    app: &Application,
    settings: Rc<RefCell<Settings>>,
    on_open_settings: F,
    on_open_launcher: L,
) -> DockHandle
where
    F: Fn() + 'static,
    L: Fn() + 'static,
{
    let initial_auto_hide = settings.borrow().dock_auto_hide;
    let initial_visible = settings.borrow().dock_visible;
    let initial_show_running = settings.borrow().dock_show_running;
    let initial_icon_size = settings.borrow().dock_icon_size.clamp(16, 40);
    let initial_pinned = settings
        .borrow()
        .pinned_apps
        .clone()
        .unwrap_or_else(detect_default_pinned);

    // Dock terpisah dari layout window (`exclusive_zone = 0`) di `Layer::Top`:
    // selalu di atas jendela aplikasi (termasuk maximized), tapi di bawah modal `Layer::Overlay`
    // agar ikut ter-blur saat App Launcher / Control Center dibuka.
    let window = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .resizable(false)
        .build();

    window.init_layer_shell();
    window.set_namespace("dawnshell-dock");
    window.set_layer(Layer::Top);
    window.set_anchor(Edge::Bottom, true);
    window.set_margin(Edge::Bottom, 0);
    window.set_exclusive_zone(0);

    let items = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .css_classes(["dock-items"])
        .build();

    let shape = AttachedShape::with_radii(
        AttachEdge::Bottom,
        DockSide::Center,
        DOCK_EAR_RADIUS,
        DOCK_CARD_RADIUS,
    );
    let (start, end, top, bottom) = content_margins_with(
        AttachEdge::Bottom,
        DockSide::Center,
        DOCK_EAR_RADIUS as i32,
        DOCK_PADDING,
    );
    items.set_margin_start(start);
    items.set_margin_end(end);
    items.set_margin_top(top);
    items.set_margin_bottom(bottom);

    let wrapper = Overlay::builder().css_classes(["dock-container"]).build();
    wrapper.set_child(Some(&shape.area));
    wrapper.add_overlay(&items);
    wrapper.set_measure_overlay(&items, true);

    let clip = Box::builder()
        .orientation(Orientation::Vertical)
        .overflow(Overflow::Hidden)
        .can_target(true)
        .css_classes(["dock-clip"])
        .build();
    clip.append(&wrapper);

    if motion::reduced_motion() {
        window.add_css_class("reduced-motion");
    }
    {
        let style = settings.borrow().dock_style;
        wrapper.add_css_class(style.css_class());
        let pct = (settings.borrow().dock_scale.clamp(0.6, 1.0) * 100.0).round() as i32;
        if pct < 100 {
            wrapper.add_css_class(&format!("dock-scale-{pct}"));
        }
        shape.area.set_visible(style == DockStyle::Classic);
    }

    window.set_child(Some(&clip));

    let handle = DockHandle {
        window: window.clone(),
        wrapper: wrapper.clone(),
        items,
        shape,
        settings,
        pinned: Rc::new(RefCell::new(initial_pinned)),
        last_windows: Rc::new(RefCell::new(Vec::new())),
        auto_hide: Rc::new(Cell::new(initial_auto_hide)),
        visible_pref: Rc::new(Cell::new(initial_visible)),
        show_running: Rc::new(Cell::new(initial_show_running)),
        icon_size: Rc::new(Cell::new(initial_icon_size)),
        has_maximized: Rc::new(Cell::new(false)),
        peeking: Rc::new(Cell::new(false)),
        menu_open: Rc::new(Cell::new(false)),
        suppressed: Rc::new(Cell::new(false)),
        last_render_sig: Rc::new(RefCell::new(String::new())),
        hidden: Rc::new(Cell::new(!initial_visible)),
        leave_gen: Rc::new(Cell::new(0)),
        on_open_launcher: Rc::new(on_open_launcher),
        on_open_settings: Rc::new({
            let cb = Rc::new(on_open_settings);
            let cb2 = cb.clone();
            move || cb2()
        }),
    };

    // Context menu saat klik kanan pada area kosong dock
    let h_bg = handle.clone();
    let open_set = handle.on_open_settings.clone();
    context_menu::attach_right_click(&wrapper, move |target, x, y| {
        h_bg.menu_open.set(true);
        let auto_now = h_bg.auto_hide.get();
        let h_toggle = h_bg.clone();
        let cb_set = open_set.clone();

        let items = vec![
            MenuItem::header("Dock"),
            MenuItem::action(
                if auto_now {
                    "object-select-symbolic"
                } else {
                    "list-remove-symbolic"
                },
                "Auto-hide saat Maximize",
                move || {
                    let next = !auto_now;
                    h_toggle.set_auto_hide(next);
                    let mut s = h_toggle.settings.borrow_mut();
                    s.dock_auto_hide = next;
                    s.save();
                },
            ),
            MenuItem::action("preferences-system", "Buka Pengaturan", move || cb_set()),
        ];

        let rect = gdk::Rectangle::new(x.round() as i32, y.round() as i32, 1, 1);
        let h_close = h_bg.clone();
        context_menu::show(
            target,
            Some(rect),
            PositionType::Top,
            items,
            Some(move || h_close.menu_open.set(false)),
        );
    });

    // Pertahankan input_region yang tepat setelah setiap pass layout surface GTK4
    let hidden_layout = handle.hidden.clone();
    window.connect_realize(move |win| {
        if let Some(surface) = win.surface() {
            let hidden_ref = hidden_layout.clone();
            surface.connect_layout(move |surf, w, h| {
                apply_region_for(surf, w, h, hidden_ref.get());
            });
        }
    });

    // Tangkap pointer enter/motion/leave pada clip box
    let motion_ctrl = EventControllerMotion::new();
    motion_ctrl.set_propagation_phase(PropagationPhase::Capture);

    let on_hover = {
        let h = handle.clone();
        move || {
            h.leave_gen.set(h.leave_gen.get().wrapping_add(1));
            if h.visible_pref.get()
                && h.auto_hide.get()
                && h.has_maximized.get()
                && !h.peeking.get()
            {
                h.peeking.set(true);
                h.sync_visibility();
            }
        }
    };
    let on_enter = on_hover.clone();
    motion_ctrl.connect_enter(move |_, _, _| on_enter());
    motion_ctrl.connect_motion(move |_, _, _| on_hover());

    let h_leave = handle.clone();
    motion_ctrl.connect_leave(move |_| {
        if !h_leave.peeking.get() || h_leave.menu_open.get() {
            return;
        }
        let gen = h_leave.leave_gen.get().wrapping_add(1);
        h_leave.leave_gen.set(gen);
        let h = h_leave.clone();
        glib::timeout_add_local_once(Duration::from_millis(380), move || {
            if h.leave_gen.get() == gen && h.peeking.get() && !h.menu_open.get() {
                h.peeking.set(false);
                h.sync_visibility();
            }
        });
    });
    clip.add_controller(motion_ctrl);

    // Drag berkas masuk strip dock -> dock muncul agar ikon bisa dituju.
    let dock_drop = DropTarget::new(
        gdk::FileList::static_type(),
        gdk::DragAction::COPY | gdk::DragAction::MOVE,
    );
    let h_drag = handle.clone();
    dock_drop.connect_enter(move |_, _, _| {
        h_drag.peeking.set(true);
        h_drag.sync_visibility();
        gdk::DragAction::COPY
    });
    clip.add_controller(dock_drop);

    handle.render(&[]);
    if initial_visible {
        handle.window.present();
    }
    handle
}

fn spawn_app(cmd_line: &str) {
    let mut parts = cmd_line.split_whitespace();
    let Some(bin) = parts.next() else {
        return;
    };
    let args: Vec<&str> = parts.collect();
    let _ = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn indicator_classes(
    active: bool,
    minimized: bool,
    running: bool,
    urgent: bool,
) -> Vec<&'static str> {
    let mut c = vec!["dock-dot"];
    if urgent {
        c.push("urgent");
    } else if active {
        c.push("active");
    } else if minimized {
        c.push("minimized");
    } else if running {
        c.push("running");
    }
    c
}

fn matches_pinned(app: &PinnedApp, app_id: &str, title: &str) -> bool {
    if app_id.is_empty() {
        // Aplikasi tanpa app_id Wayland (mis. Neo/GPUI): cocokkan judul
        // window dengan nama/bin pinned agar indikator aktif muncul.
        let t = title.trim().to_ascii_lowercase();
        return t == app.name.to_ascii_lowercase() || t == app.bin.to_ascii_lowercase();
    }
    let lower = app_id.to_ascii_lowercase();
    let pin_id = app.app_id.to_ascii_lowercase();
    let pin_bin = app.bin.to_ascii_lowercase();
    if lower == pin_id || lower == pin_bin {
        return true;
    }
    if let Some(last) = lower.rsplit('.').next() {
        if last == pin_id || last == pin_bin {
            return true;
        }
    }
    false
}

/// Cari metadata `.desktop` (Nama, perintah `Exec`, dan `Icon`) dari `app_id` aplikasi aktif.
pub fn dock_log(msg: &str) {
    use std::io::Write;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("/tmp/dawnshell-dock.log")
    {
        let _ = writeln!(f, "[{ts}] {msg}");
    }
}

fn resolve_desktop_entry(app_id: &str, fallback_title: &str) -> (String, String, Option<String>) {
    if let Some(found) = find_desktop_file(app_id) {
        if let Ok(text) = fs::read_to_string(found) {
            let mut in_main = false;
            let mut name = None;
            let mut exec = None;
            let mut icon = None;
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('[') {
                    in_main = line == "[Desktop Entry]";
                    continue;
                }
                if !in_main {
                    continue;
                }
                if name.is_none() {
                    if let Some(v) = line.strip_prefix("Name=") {
                        name = Some(v.trim().to_string());
                    }
                }
                if exec.is_none() {
                    if let Some(v) = line.strip_prefix("Exec=") {
                        let cleaned = v
                            .split_whitespace()
                            .filter(|tok| !tok.starts_with('%'))
                            .collect::<Vec<_>>()
                            .join(" ");
                        if !cleaned.is_empty() {
                            exec = Some(cleaned);
                        }
                    }
                }
                if icon.is_none() {
                    if let Some(v) = line.strip_prefix("Icon=") {
                        icon = Some(v.trim().to_string());
                    }
                }
            }
            if let Some(cmd) = exec {
                let label = name.unwrap_or_else(|| fallback_name(app_id, fallback_title));
                return (label, cmd, icon);
            }
        }
    }

    let candidate_bin = app_id
        .rsplit('.')
        .next()
        .unwrap_or(app_id)
        .to_ascii_lowercase();
    let bin = if bin_exists(&candidate_bin) {
        candidate_bin
    } else if bin_exists(app_id) {
        app_id.to_string()
    } else {
        String::new()
    };

    (fallback_name(app_id, fallback_title), bin, None)
}

fn fallback_name(app_id: &str, title: &str) -> String {
    if !app_id.is_empty() {
        app_id.rsplit('.').next().unwrap_or(app_id).to_string()
    } else if !title.is_empty() {
        title.to_string()
    } else {
        "Aplikasi".to_string()
    }
}

fn find_desktop_file(app_id: &str) -> Option<PathBuf> {
    if app_id.is_empty() {
        return None;
    }
    let mut dirs = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }
    dirs.push(PathBuf::from("/usr/share/applications"));

    let lower = app_id.to_ascii_lowercase();
    let last = lower.rsplit('.').next().unwrap_or(&lower);
    let targets = [
        format!("{app_id}.desktop"),
        format!("{lower}.desktop"),
        format!("{last}.desktop"),
    ];

    for dir in dirs {
        for t in &targets {
            let p = dir.join(t);
            if p.is_file() {
                return Some(p);
            }
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if fname == format!("{lower}.desktop") || fname == format!("{last}.desktop") {
                    return Some(entry.path());
                }
            }
        }
    }
    None
}

fn resolve_app_icon(theme: &IconTheme, app_id: &str) -> Option<String> {
    if app_id.is_empty() {
        return None;
    }
    if theme.has_icon(app_id) {
        return Some(app_id.to_string());
    }
    let lower = app_id.to_ascii_lowercase();
    if theme.has_icon(&lower) {
        return Some(lower);
    }
    if let Some(last) = app_id.rsplit('.').next() {
        if theme.has_icon(last) {
            return Some(last.to_string());
        }
        let last_lower = last.to_ascii_lowercase();
        if theme.has_icon(&last_lower) {
            return Some(last_lower);
        }
    }
    None
}

pub fn detect_default_pinned() -> Vec<PinnedApp> {
    let mut found = Vec::new();
    for group in DEFAULT_GROUPS {
        if let Some(app) = group.iter().find(|c| bin_exists(c.bin)) {
            found.push(PinnedApp {
                name: app.name.to_string(),
                bin: app.bin.to_string(),
                app_id: app.app_id.to_string(),
                icon: app.icons.first().map(|s| (*s).to_string()),
                fallback_glyph: app.fallback_glyph.to_string(),
            });
        }
    }
    found
}

fn bin_exists(bin: &str) -> bool {
    let Ok(paths) = std::env::var("PATH") else {
        return false;
    };
    paths
        .split(':')
        .filter(|dir| !dir.is_empty())
        .any(|dir| Path::new(dir).join(bin).is_file())
}
