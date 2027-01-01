use crate::context_menu::{self, MenuItem};
use crate::dock::DockHandle;
use crate::icons;
use crate::motion;
use crate::motion::backdrop_blur;
use crate::settings::{LauncherStyle, PinnedApp, Settings};
use crate::widgets::heat_hold;
use gtk::prelude::*;
use gtk::{
    gdk, gio, glib, Align, Application, ApplicationWindow, Box, Button, ContentFit, Entry,
    EventControllerKey, EventControllerMotion, EventControllerScroll, EventControllerScrollFlags,
    GestureClick, Grid, Image, Label, Orientation, Overlay, Picture, PolicyType, PositionType,
    ScrolledWindow, Stack, StackTransitionType,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

const SPOTLIGHT_ROWS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppCategory {
    All,
    Internet,
    Dev,
    Media,
    System,
    Office,
    Utility,
}

impl AppCategory {
    const ALL: [Self; 7] = [
        Self::All,
        Self::Internet,
        Self::Dev,
        Self::Media,
        Self::System,
        Self::Office,
        Self::Utility,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => "Semua",
            Self::Internet => "Internet",
            Self::Dev => "Pengembangan",
            Self::Media => "Media",
            Self::System => "Sistem",
            Self::Office => "Kantor",
            Self::Utility => "Utilitas",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::All => "view-grid-symbolic",
            Self::Internet => "web-browser-symbolic",
            Self::Dev => "utilities-terminal-symbolic",
            Self::Media => "applications-multimedia-symbolic",
            Self::System => "preferences-system-symbolic",
            Self::Office => "accessories-text-editor-symbolic",
            Self::Utility => "applications-utilities-symbolic",
        }
    }

    fn from_desktop_cats(raw: &str) -> Self {
        for token in raw.split(';').map(str::trim) {
            match token {
                "Network" | "WebBrowser" | "Email" | "Chat" | "InstantMessaging" => {
                    return Self::Internet;
                }
                "Development" | "IDE" | "TerminalEmulator" | "Building" | "Debugger" => {
                    return Self::Dev;
                }
                "AudioVideo" | "Audio" | "Video" | "Graphics" | "Music" | "Player" => {
                    return Self::Media;
                }
                "System" | "Settings" | "Monitor" | "PackageManager" | "HardwareSettings" => {
                    return Self::System;
                }
                "Office" | "TextEditor" | "Calendar" | "WordProcessor" | "Spreadsheet" => {
                    return Self::Office;
                }
                _ => {}
            }
        }
        Self::Utility
    }
}

#[derive(Clone)]
struct AppEntry {
    info: gio::AppInfo,
    name: String,
    description: String,
    search_blob: String,
    app_id: String,
    bin: String,
    icon_name: Option<String>,
    category: AppCategory,
}

#[derive(Clone, Copy)]
enum PowerAction {
    Logout,
    Restart,
    PowerOff,
}

impl PowerAction {
    fn label(self) -> &'static str {
        match self {
            Self::Logout => "Logout",
            Self::Restart => "Restart",
            Self::PowerOff => "Power",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Self::Logout => "Keluar sesi",
            Self::Restart => "Mulai ulang",
            Self::PowerOff => "Matikan daya",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Logout => "system-log-out-symbolic",
            Self::Restart => "system-reboot-symbolic",
            Self::PowerOff => "system-shutdown-symbolic",
        }
    }

    fn css_role(self) -> &'static str {
        match self {
            Self::Logout => "logout",
            Self::Restart => "restart",
            Self::PowerOff => "power",
        }
    }

    fn tooltip(self) -> &'static str {
        match self {
            Self::Logout => "Tahan ~1 detik untuk Logout sesi Umbriel",
            Self::Restart => "Tahan ~1 detik untuk Restart sistem",
            Self::PowerOff => "Tahan ~1 detik untuk mematikan perangkat",
        }
    }

    fn execute(self) {
        match self {
            Self::Logout => spawn_detached("umbriel", &["msg", "session-quit"]),
            Self::Restart => {
                if Path::new("/run/systemd/system").exists() {
                    spawn_detached("umbriel", &["msg", "spawn", "systemctl reboot"]);
                } else {
                    spawn_detached("loginctl", &["reboot"]);
                }
            }
            Self::PowerOff => {
                if Path::new("/run/systemd/system").exists() {
                    spawn_detached("umbriel", &["msg", "spawn", "systemctl poweroff"]);
                } else {
                    spawn_detached("loginctl", &["poweroff"]);
                }
            }
        }
    }
}

/// Callback aktif milik gaya launcher yang sedang terpasang di `content_host`.
struct ActiveView {
    search_entry: Entry,
    hit_targets: Vec<gtk::Widget>,
    spotlight_stack: Option<Stack>,
    on_step_page: Option<Rc<dyn Fn(isize)>>,
    on_move_sel: Option<Rc<dyn Fn(isize)>>,
    on_launch_index: Option<Rc<dyn Fn(usize)>>,
}

struct LauncherAnimState {
    spring: motion::Spring,
    iris: motion::IrisAnimator,
    frame_delta: motion::FrameDelta,
    opening: bool,
    tick_active: bool,
}

impl Default for LauncherAnimState {
    fn default() -> Self {
        Self {
            spring: motion::Spring::at(0.0, motion::SPRING_MAIN),
            iris: motion::IrisAnimator::default(),
            frame_delta: motion::FrameDelta::new(),
            opening: false,
            tick_active: false,
        }
    }
}

/// App Launcher modular dengan 4 gaya visual (V1 Spotlight, V2 Split Sidebar & Pinned,
/// V3 Command Palette, V4 Bento Grid).
/// - Seluruh widget & tekstur ikon dibangun saat `open()` dan dibebaskan penuh saat `close()` (0 timer idle)
/// - `Ctrl+1..4` berpindah gaya langsung secara live; `Esc` menutup; `Enter` meluncurkan app terpilih
/// - Tombol Logout / Restart / Power dilindungi mekanik tekan-tahan `HeatHold` (~900ms)
#[derive(Clone)]
pub struct AppLauncher {
    window: ApplicationWindow,
    anim_bin: motion::SpringTransformBin,
    root_overlay: Overlay,
    blur_pic: Picture,
    backdrop: Box,
    content_host: Box,
    dock: DockHandle,
    settings: Rc<RefCell<Settings>>,
    cached_blur: Rc<RefCell<(Option<String>, Option<gdk::MemoryTexture>)>>,
    all_apps: Rc<RefCell<Vec<AppEntry>>>,
    active_view: Rc<RefCell<Option<ActiveView>>>,
    last_scroll: Rc<Cell<Option<Instant>>>,
    anim_state: Rc<RefCell<LauncherAnimState>>,
}

impl AppLauncher {
    pub fn new(app: &Application, dock: DockHandle, settings: Rc<RefCell<Settings>>) -> Self {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["launcher-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-launcher");
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        window.set_exclusive_zone(-1);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Right, true);

        let root_overlay = Overlay::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .css_classes(["launcher-root"])
            .build();

        let blur_pic = Picture::builder()
            .content_fit(ContentFit::Fill)
            .can_shrink(true)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .can_target(false)
            .visible(false)
            .css_classes(["launcher-blur-bg"])
            .build();

        let backdrop = Box::builder()
            .orientation(Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .css_classes(["launcher-backdrop"])
            .build();

        let content_host = Box::builder()
            .orientation(Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .build();
        backdrop.append(&content_host);

        root_overlay.set_child(Some(&blur_pic));
        root_overlay.add_overlay(&backdrop);

        if motion::reduced_motion() {
            window.add_css_class("reduced-motion");
        }

        let anim_bin = motion::SpringTransformBin::new(&root_overlay);
        anim_bin.set_hexpand(true);
        anim_bin.set_vexpand(true);
        anim_bin.set_halign(Align::Fill);
        anim_bin.set_valign(Align::Fill);
        window.set_child(Some(&anim_bin));

        let launcher = Self {
            window: window.clone(),
            anim_bin,
            root_overlay: root_overlay.clone(),
            blur_pic,
            backdrop: backdrop.clone(),
            content_host,
            dock,
            settings,
            cached_blur: Rc::new(RefCell::new((None, None))),
            all_apps: Rc::new(RefCell::new(Vec::new())),
            active_view: Rc::new(RefCell::new(None)),
            last_scroll: Rc::new(Cell::new(None)),
            anim_state: Rc::new(RefCell::new(LauncherAnimState::default())),
        };

        // Navigasi keyboard global (Esc, Ctrl+1..4 ganti gaya, Up/Down, Left/Right, PageUp/Down, Alt+1..9)
        let key_ctrl = EventControllerKey::new();
        let l_key = launcher.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, mods| {
            if key == gdk::Key::Escape {
                l_key.close();
                return glib::Propagation::Stop;
            }

            if mods.contains(gdk::ModifierType::CONTROL_MASK) {
                let target_style = match key {
                    gdk::Key::_1 => Some(LauncherStyle::Spotlight),
                    gdk::Key::_2 => Some(LauncherStyle::Sidebar),
                    gdk::Key::_3 => Some(LauncherStyle::Palette),
                    gdk::Key::_4 => Some(LauncherStyle::Bento),
                    _ => None,
                };
                if let Some(st) = target_style {
                    l_key.switch_style_live(st);
                    return glib::Propagation::Stop;
                }
            }

            if mods.contains(gdk::ModifierType::ALT_MASK) {
                let idx = match key {
                    gdk::Key::_1 => Some(0),
                    gdk::Key::_2 => Some(1),
                    gdk::Key::_3 => Some(2),
                    gdk::Key::_4 => Some(3),
                    gdk::Key::_5 => Some(4),
                    gdk::Key::_6 => Some(5),
                    gdk::Key::_7 => Some(6),
                    gdk::Key::_8 => Some(7),
                    gdk::Key::_9 => Some(8),
                    _ => None,
                };
                if let Some(i) = idx {
                    let cb = l_key
                        .active_view
                        .borrow()
                        .as_ref()
                        .and_then(|v| v.on_launch_index.clone());
                    if let Some(f) = cb {
                        f(i);
                        return glib::Propagation::Stop;
                    }
                }
            }

            let view_snap = l_key.active_view.borrow();
            let Some(v) = view_snap.as_ref() else {
                return glib::Propagation::Proceed;
            };

            match key {
                gdk::Key::Down => {
                    if let Some(f) = v.on_move_sel.clone() {
                        drop(view_snap);
                        f(1);
                        return glib::Propagation::Stop;
                    }
                }
                gdk::Key::Up => {
                    if let Some(f) = v.on_move_sel.clone() {
                        drop(view_snap);
                        f(-1);
                        return glib::Propagation::Stop;
                    }
                }
                gdk::Key::Page_Down => {
                    if let Some(f) = v.on_step_page.clone() {
                        drop(view_snap);
                        f(1);
                        return glib::Propagation::Stop;
                    }
                }
                gdk::Key::Page_Up => {
                    if let Some(f) = v.on_step_page.clone() {
                        drop(view_snap);
                        f(-1);
                        return glib::Propagation::Stop;
                    }
                }
                gdk::Key::Right if v.search_entry.text().is_empty() => {
                    if let Some(f) = v.on_step_page.clone() {
                        drop(view_snap);
                        f(1);
                        return glib::Propagation::Stop;
                    }
                }
                gdk::Key::Left if v.search_entry.text().is_empty() => {
                    if let Some(f) = v.on_step_page.clone() {
                        drop(view_snap);
                        f(-1);
                        return glib::Propagation::Stop;
                    }
                }
                _ => {}
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key_ctrl);

        // Scroll roda mouse / touchpad untuk berpindah halaman pada gaya Spotlight (V1)
        let scroll_ctrl = EventControllerScroll::new(
            EventControllerScrollFlags::BOTH_AXES | EventControllerScrollFlags::DISCRETE,
        );
        let l_scroll = launcher.clone();
        scroll_ctrl.connect_scroll(move |_, dx, dy| {
            let step_cb = l_scroll
                .active_view
                .borrow()
                .as_ref()
                .and_then(|v| v.on_step_page.clone());
            let Some(step_fn) = step_cb else {
                return glib::Propagation::Proceed;
            };
            let now = Instant::now();
            if l_scroll
                .last_scroll
                .get()
                .is_some_and(|prev| now.duration_since(prev) < Duration::from_millis(200))
            {
                return glib::Propagation::Stop;
            }
            let delta = if dx.abs() > dy.abs() { dx } else { dy };
            if delta > 0.1 {
                l_scroll.last_scroll.set(Some(now));
                step_fn(1);
                return glib::Propagation::Stop;
            } else if delta < -0.1 {
                l_scroll.last_scroll.set(Some(now));
                step_fn(-1);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        backdrop.add_controller(scroll_ctrl);

        // Klik di area kosong luar kartu / ubin -> tutup launcher
        let click_bg = GestureClick::builder().button(1).build();
        let l_bg = launcher.clone();
        click_bg.connect_pressed(move |_, _, x, y| {
            let pt = gtk::graphene::Point::new(x as f32, y as f32);
            let inside = {
                let view_ref = l_bg.active_view.borrow();
                if let Some(v) = view_ref.as_ref() {
                    let hit_direct = v.hit_targets.iter().any(|w| {
                        w.is_visible()
                            && w.compute_bounds(&l_bg.backdrop)
                                .is_some_and(|b| b.contains_point(&pt))
                    });
                    if hit_direct {
                        true
                    } else if let Some(ref stack) = v.spotlight_stack {
                        let mut hit_tile = false;
                        if let Some(vis) = stack.visible_child() {
                            let mut child = vis.first_child();
                            while let Some(w) = child {
                                if w.compute_bounds(&l_bg.backdrop)
                                    .is_some_and(|b| b.contains_point(&pt))
                                {
                                    hit_tile = true;
                                    break;
                                }
                                child = w.next_sibling();
                            }
                        }
                        hit_tile
                    } else {
                        false
                    }
                } else {
                    false
                }
            };
            if !inside {
                l_bg.close();
            }
        });
        backdrop.add_controller(click_bg);

        launcher
    }

    pub fn toggle(&self) {
        if self.window.is_visible() && self.anim_state.borrow().opening {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn open(&self) {
        self.window.set_keyboard_mode(KeyboardMode::Exclusive);

        if self.all_apps.borrow().is_empty() || self.active_view.borrow().is_none() {
            self.sync_overview_blur();
            *self.all_apps.borrow_mut() = load_installed_apps();
            let style = self.settings.borrow().launcher_style;
            self.mount_style(style, "");
        }

        self.root_overlay.add_css_class("open");

        if motion::reduced_motion() {
            {
                let mut st = self.anim_state.borrow_mut();
                st.spring.snap(1.0);
                st.iris.snap(1.0);
                st.opening = true;
                st.tick_active = false;
            }
            self.anim_bin.reset_transform();
            self.window.present();
        } else {
            let need_tick = {
                let mut st = self.anim_state.borrow_mut();
                let use_iris = motion::iris_enabled();
                if !self.window.is_visible() {
                    st.spring.snap(0.0);
                    st.iris.snap(0.0);
                    st.frame_delta.reset();
                } else if !st.tick_active {
                    st.frame_delta.reset();
                }
                st.opening = true;
                st.spring.set_target(1.0);
                if use_iris {
                    st.iris.start_open();
                } else {
                    st.iris.snap(1.0);
                }
                let p = st.spring.value().clamp(0.0, 1.0);
                let alpha = if use_iris { 1.0 } else { p as f32 };
                self.anim_bin
                    .set_transform(0.0, 0.0, (1.02 - 0.02 * p) as f32, alpha);
                if use_iris {
                    self.anim_bin
                        .set_iris(st.iris.reveal(), motion::iris_origin(), 0.0, 0.0);
                } else {
                    self.anim_bin.clear_iris();
                }
                let start = !st.tick_active;
                if start {
                    st.tick_active = true;
                }
                start
            };
            self.window.present();
            if need_tick {
                self.start_anim_tick();
            }
        }

        let entry = self
            .active_view
            .borrow()
            .as_ref()
            .map(|v| v.search_entry.clone());
        glib::idle_add_local_once(move || {
            if let Some(e) = entry {
                e.grab_focus();
            }
        });
    }

    pub fn close(&self) {
        self.window.set_keyboard_mode(KeyboardMode::None);
        self.root_overlay.remove_css_class("open");

        if !self.window.is_visible() || motion::reduced_motion() {
            {
                let mut st = self.anim_state.borrow_mut();
                st.spring.snap(0.0);
                st.iris.snap(0.0);
                st.opening = false;
                st.tick_active = false;
            }
            self.anim_bin.reset_transform();
            self.window.set_visible(false);
            self.clear_mounted_view();
            self.all_apps.borrow_mut().clear();
            glib::idle_add_local_once(crate::trim_heap);
            return;
        }

        let need_tick = {
            let mut st = self.anim_state.borrow_mut();
            st.opening = false;
            st.spring.set_target(0.0);
            if motion::iris_enabled() {
                st.iris.start_close();
            } else {
                st.iris.snap(1.0);
            }
            let start = !st.tick_active;
            if start {
                st.frame_delta.reset();
                st.tick_active = true;
            }
            start
        };
        if need_tick {
            self.start_anim_tick();
        }
    }

    fn start_anim_tick(&self) {
        let this = self.clone();
        self.window.add_tick_callback(move |_, frame_clock| {
            let (p, iris_rev, use_iris, opening, settled) = {
                let mut st = this.anim_state.borrow_mut();
                if !st.tick_active {
                    return glib::ControlFlow::Break;
                }
                let use_iris = motion::iris_enabled();
                let dt = st.frame_delta.step(frame_clock);
                let moving_sp = st.spring.step(dt);
                let moving_ir = st.iris.step(dt);
                let p = st.spring.value().clamp(0.0, 1.0);
                let ir = st.iris.reveal();
                let close_done = !st.opening
                    && if use_iris {
                        !moving_ir || ir <= 0.002
                    } else {
                        !moving_sp || p <= 0.002
                    };
                let open_done = st.opening && !moving_sp && (!use_iris || !moving_ir);
                if close_done || open_done {
                    let target = if st.opening { 1.0 } else { 0.0 };
                    st.spring.snap(target);
                    st.iris.snap(target);
                    st.tick_active = false;
                    (target, target, use_iris, st.opening, true)
                } else {
                    (p, ir, use_iris, st.opening, false)
                }
            };

            if settled {
                this.anim_bin.reset_transform();
                if !opening {
                    this.window.set_visible(false);
                    this.clear_mounted_view();
                    this.all_apps.borrow_mut().clear();
                    glib::idle_add_local_once(crate::trim_heap);
                }
                glib::ControlFlow::Break
            } else {
                let alpha = if use_iris { 1.0 } else { p as f32 };
                this.anim_bin
                    .set_transform(0.0, 0.0, (1.02 - 0.02 * p) as f32, alpha);
                if use_iris && iris_rev < 0.999 {
                    this.anim_bin
                        .set_iris(iris_rev, motion::iris_origin(), 0.0, 0.0);
                } else {
                    this.anim_bin.clear_iris();
                }
                glib::ControlFlow::Continue
            }
        });
    }

    pub fn set_reduced_motion(&self, reduced: bool) {
        motion::set_class(&self.window, "reduced-motion", reduced);
    }

    fn switch_style_live(&self, next: LauncherStyle) {
        let cur = self.settings.borrow().launcher_style;
        if cur == next {
            return;
        }
        let query = self
            .active_view
            .borrow()
            .as_ref()
            .map(|v| v.search_entry.text().to_string())
            .unwrap_or_default();
        {
            let mut s = self.settings.borrow_mut();
            s.launcher_style = next;
            s.save();
        }
        self.mount_style(next, &query);
        if let Some(entry) = self
            .active_view
            .borrow()
            .as_ref()
            .map(|v| v.search_entry.clone())
        {
            let len = entry.text().chars().count() as i32;
            glib::idle_add_local_once(move || {
                entry.grab_focus();
                entry.set_position(len);
            });
        }
    }

    fn clear_mounted_view(&self) {
        *self.active_view.borrow_mut() = None;
        while let Some(child) = self.content_host.first_child() {
            self.content_host.remove(&child);
        }
    }

    fn mount_style(&self, style: LauncherStyle, initial_query: &str) {
        self.clear_mounted_view();

        for cls in [
            "launcher-mode-spotlight",
            "launcher-mode-sidebar",
            "launcher-mode-palette",
            "launcher-mode-bento",
        ] {
            self.backdrop.remove_css_class(cls);
        }
        self.backdrop.add_css_class(match style {
            LauncherStyle::Spotlight => "launcher-mode-spotlight",
            LauncherStyle::Sidebar => "launcher-mode-sidebar",
            LauncherStyle::Palette => "launcher-mode-palette",
            LauncherStyle::Bento => "launcher-mode-bento",
        });

        let view = match style {
            LauncherStyle::Spotlight => self.build_v1_spotlight(initial_query),
            LauncherStyle::Sidebar => self.build_v2_sidebar(initial_query),
            LauncherStyle::Palette => self.build_v3_palette(initial_query),
            LauncherStyle::Bento => self.build_v4_bento(initial_query),
        };
        *self.active_view.borrow_mut() = Some(view);
    }

    fn sync_overview_blur(&self) {
        let (use_blur, current_wall) = {
            let s = self.settings.borrow();
            (s.launcher_blur_backdrop, s.wallpaper.clone())
        };
        if !use_blur {
            self.blur_pic.set_paintable(None::<&gdk::Paintable>);
            self.blur_pic.set_visible(false);
            return;
        }
        let mut cache = self.cached_blur.borrow_mut();
        if cache.0 != current_wall {
            let tex = current_wall
                .as_deref()
                .and_then(|p| backdrop_blur::build_overview_backdrop(Path::new(p)));
            *cache = (current_wall, tex);
        }
        if let Some(tex) = cache.1.as_ref() {
            self.blur_pic.set_paintable(Some(tex));
            self.blur_pic.set_visible(true);
        } else {
            self.blur_pic.set_paintable(None::<&gdk::Paintable>);
            self.blur_pic.set_visible(false);
        }
    }

    // =========================================================================
    // V1 — Fullscreen Spotlight (grid ikon mengambang + search pill + kapsul power)
    // =========================================================================
    fn build_v1_spotlight(&self, initial_query: &str) -> ActiveView {
        let wrap = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(18)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .css_classes(["ln-v1-wrap"])
            .build();

        // 1. Top Search Pill (proporsi ringkas & seimbang di layar 1.25x)
        let search_pill = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .halign(Align::Center)
            .valign(Align::Start)
            .width_request(340)
            .css_classes(["launcher-search-pill"])
            .build();

        let search_icon = Image::builder()
            .icon_name("system-search-symbolic")
            .pixel_size(16)
            .css_classes(["launcher-search-icon"])
            .build();

        let search_entry = Entry::builder()
            .placeholder_text("Type to launch an app...")
            .hexpand(true)
            .has_frame(false)
            .css_classes(["launcher-search-input"])
            .build();
        if !initial_query.is_empty() {
            search_entry.set_text(initial_query);
        }

        let clear_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(12)
                    .build(),
            )
            .visible(!initial_query.is_empty())
            .can_focus(false)
            .tooltip_text("Bersihkan pencarian")
            .css_classes(["launcher-search-clear"])
            .build();

        let count_badge = Label::builder()
            .label("0")
            .valign(Align::Center)
            .css_classes(["ln-count-badge"])
            .build();

        search_pill.append(&search_icon);
        search_pill.append(&search_entry);
        search_pill.append(&clear_btn);
        search_pill.append(&count_badge);

        // 2. Center Floating Grid Stack + Pagination Dots
        let center_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(22)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .build();

        let pages_stack = Stack::builder()
            .transition_type(StackTransitionType::SlideLeftRight)
            .transition_duration(if motion::reduced_motion() {
                0
            } else {
                motion::dur(240)
            })
            .hhomogeneous(true)
            .vhomogeneous(true)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["launcher-stack"])
            .build();

        let dots_box = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["launcher-dots"])
            .build();

        center_col.append(&pages_stack);
        center_col.append(&dots_box);

        // 3. Bottom Session & Power Capsule
        let power_capsule = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .halign(Align::Center)
            .valign(Align::End)
            .css_classes(["ln-power-capsule"])
            .build();

        let user_name = self.settings.borrow().display_name();
        let session_lbl = Label::builder()
            .label(format!("{user_name}  •  Umbriel"))
            .css_classes(["ln-session-meta"])
            .build();
        let sep = Box::builder()
            .width_request(1)
            .height_request(18)
            .valign(Align::Center)
            .css_classes(["ln-capsule-sep"])
            .build();

        power_capsule.append(&session_lbl);
        power_capsule.append(&sep);
        for action in [
            PowerAction::Logout,
            PowerAction::Restart,
            PowerAction::PowerOff,
        ] {
            power_capsule.append(&self.build_power_pill(action, 999.0));
        }

        wrap.append(&search_pill);
        wrap.append(&center_col);
        wrap.append(&power_capsule);
        self.content_host.append(&wrap);

        // State lokal V1
        let filtered: Rc<RefCell<Vec<AppEntry>>> = Rc::new(RefCell::new(Vec::new()));
        let page = Rc::new(Cell::new(0usize));
        let cols = self.settings.borrow().launcher_cols.clamp(4, 9);
        let per_page = cols * SPOTLIGHT_ROWS;

        let render_dots: Rc<dyn Fn(usize, usize, Rc<dyn Fn(usize)>)> = {
            let dots_box_c = dots_box.clone();
            Rc::new(move |total, cur, go_cb| {
                while let Some(c) = dots_box_c.first_child() {
                    dots_box_c.remove(&c);
                }
                if total <= 1 {
                    dots_box_c.set_visible(false);
                    return;
                }
                dots_box_c.set_visible(true);
                for i in 0..total {
                    let dot = Button::builder()
                        .can_focus(false)
                        .tooltip_text(format!("Halaman {}", i + 1))
                        .css_classes(if i == cur {
                            vec!["launcher-dot", "active"]
                        } else {
                            vec!["launcher-dot"]
                        })
                        .build();
                    let go_c = go_cb.clone();
                    dot.connect_clicked(move |_| go_c(i));
                    dots_box_c.append(&dot);
                }
            })
        };

        let go_to_page_slot: Rc<RefCell<Option<Rc<dyn Fn(usize)>>>> = Rc::new(RefCell::new(None));
        let go_to_page: Rc<dyn Fn(usize)> = {
            let filtered_c = filtered.clone();
            let page_c = page.clone();
            let stack_c = pages_stack.clone();
            let render_dots_c = render_dots.clone();
            let self_slot = go_to_page_slot.clone();
            Rc::new(move |next| {
                let total = filtered_c.borrow().len().div_ceil(per_page).max(1);
                let clamped = next.min(total.saturating_sub(1));
                if clamped == page_c.get() {
                    return;
                }
                page_c.set(clamped);
                stack_c.set_transition_duration(if motion::reduced_motion() {
                    0
                } else {
                    motion::dur(240)
                });
                stack_c.set_transition_type(StackTransitionType::SlideLeftRight);
                stack_c.set_visible_child_name(&format!("page-{clamped}"));
                if let Some(go_cb) = self_slot.borrow().as_ref().cloned() {
                    render_dots_c(total, clamped, go_cb);
                }
            })
        };
        *go_to_page_slot.borrow_mut() = Some(go_to_page.clone());

        let rebuild: Rc<dyn Fn(&str)> = {
            let this = self.clone();
            let filtered_c = filtered.clone();
            let page_c = page.clone();
            let stack_c = pages_stack.clone();
            let badge_c = count_badge.clone();
            let render_dots_c = render_dots.clone();
            let go_cb = go_to_page.clone();
            Rc::new(move |query| {
                let items = filter_apps(&this.all_apps.borrow(), query, AppCategory::All);
                badge_c.set_label(&items.len().to_string());
                *filtered_c.borrow_mut() = items.clone();
                page_c.set(0);

                stack_c.set_transition_type(StackTransitionType::None);
                while let Some(c) = stack_c.first_child() {
                    stack_c.remove(&c);
                }

                if items.is_empty() {
                    let empty = Label::builder()
                        .label("Tidak ada aplikasi yang cocok")
                        .halign(Align::Center)
                        .valign(Align::Center)
                        .css_classes(["launcher-empty"])
                        .build();
                    stack_c.add_named(&empty, Some("page-0"));
                    stack_c.set_visible_child_name("page-0");
                    render_dots_c(1, 0, go_cb.clone());
                    return;
                }

                let total_pages = items.len().div_ceil(per_page).max(1);
                for p in 0..total_pages {
                    let grid = Grid::builder()
                        .column_homogeneous(true)
                        .row_homogeneous(true)
                        .column_spacing(28)
                        .row_spacing(24)
                        .halign(Align::Center)
                        .valign(Align::Center)
                        .css_classes(["launcher-grid"])
                        .build();
                    let start = p * per_page;
                    let end = (start + per_page).min(items.len());
                    for (idx, entry) in items[start..end].iter().enumerate() {
                        let tile = this.build_spotlight_tile(entry);
                        grid.attach(&tile, (idx % cols) as i32, (idx / cols) as i32, 1, 1);
                    }
                    stack_c.add_named(&grid, Some(&format!("page-{p}")));
                }

                stack_c.set_visible_child_name("page-0");
                stack_c.set_transition_type(StackTransitionType::SlideLeftRight);
                render_dots_c(total_pages, 0, go_cb.clone());
            })
        };

        rebuild(initial_query);

        {
            let rebuild_c = rebuild.clone();
            let clear_c = clear_btn.clone();
            search_entry.connect_changed(move |e| {
                let txt = e.text();
                clear_c.set_visible(!txt.is_empty());
                rebuild_c(&txt);
            });
        }
        {
            let entry_c = search_entry.clone();
            clear_btn.connect_clicked(move |_| {
                entry_c.set_text("");
                entry_c.grab_focus();
            });
        }

        let on_launch_selected: Rc<dyn Fn()> = {
            let this = self.clone();
            let filtered_c = filtered.clone();
            Rc::new(move || {
                if let Some(app) = filtered_c.borrow().first().cloned() {
                    this.launch_app(&app);
                }
            })
        };
        {
            let launch_c = on_launch_selected.clone();
            search_entry.connect_activate(move |_| launch_c());
        }

        let on_step_page: Rc<dyn Fn(isize)> = {
            let filtered_c = filtered.clone();
            let page_c = page.clone();
            let go_c = go_to_page.clone();
            Rc::new(move |delta| {
                let total = filtered_c.borrow().len().div_ceil(per_page).max(1);
                if total <= 1 {
                    return;
                }
                let next = (page_c.get() as isize + delta).clamp(0, (total - 1) as isize) as usize;
                go_c(next);
            })
        };

        ActiveView {
            search_entry,
            hit_targets: vec![
                search_pill.upcast(),
                dots_box.upcast(),
                power_capsule.upcast(),
            ],
            spotlight_stack: Some(pages_stack),
            on_step_page: Some(on_step_page),
            on_move_sel: None,
            on_launch_index: None,
        }
    }

    // =========================================================================
    // V2 — Split Sidebar & Pinned (kategori + power di kiri, Pinned + grid di kanan)
    // =========================================================================
    fn build_v2_sidebar(&self, initial_query: &str) -> ActiveView {
        let card = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(0)
            .width_request(860)
            .height_request(520)
            .hexpand(false)
            .vexpand(false)
            .halign(Align::Center)
            .valign(Align::Center)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["ln-card", "ln-v2-card"])
            .build();

        // --- Panel Kiri: Kategori vertikal + tombol power bertumpuk ---
        let sidebar = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .width_request(210)
            .hexpand(false)
            .vexpand(true)
            .css_classes(["ln-v2-sidebar"])
            .build();

        let side_head = Box::new(Orientation::Horizontal, 8);
        side_head.set_valign(Align::Center);
        side_head.add_css_class("ln-v2-head");
        side_head.append(
            &Label::builder()
                .label("KATEGORI")
                .halign(Align::Start)
                .hexpand(true)
                .css_classes(["ln-section-cap"])
                .build(),
        );
        let total_badge = Label::builder()
            .label(self.all_apps.borrow().len().to_string())
            .css_classes(["ln-count-badge"])
            .build();
        side_head.append(&total_badge);
        sidebar.append(&side_head);

        let cat_list = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(3)
            .vexpand(true)
            .build();

        let active_cat = Rc::new(Cell::new(AppCategory::All));
        let mut cat_btns: Vec<(AppCategory, Button)> = Vec::new();
        {
            let apps_ref = self.all_apps.borrow();
            for cat in AppCategory::ALL {
                let count = if cat == AppCategory::All {
                    apps_ref.len()
                } else {
                    apps_ref.iter().filter(|a| a.category == cat).count()
                };
                if cat != AppCategory::All && count == 0 {
                    continue;
                }
                let row = Box::new(Orientation::Horizontal, 9);
                row.set_valign(Align::Center);
                row.append(
                    &Image::builder()
                        .icon_name(cat.icon())
                        .pixel_size(15)
                        .css_classes(["ln-v2-cat-icon"])
                        .build(),
                );
                row.append(
                    &Label::builder()
                        .label(cat.label())
                        .halign(Align::Start)
                        .hexpand(true)
                        .css_classes(["ln-v2-cat-label"])
                        .build(),
                );
                row.append(
                    &Label::builder()
                        .label(count.to_string())
                        .css_classes(["ln-v2-cat-count"])
                        .build(),
                );

                let btn = Button::builder()
                    .child(&row)
                    .can_focus(false)
                    .css_classes(if cat == AppCategory::All {
                        vec!["ln-v2-cat-btn", "active"]
                    } else {
                        vec!["ln-v2-cat-btn"]
                    })
                    .build();
                cat_list.append(&btn);
                cat_btns.push((cat, btn));
            }
        }
        sidebar.append(&cat_list);

        let side_div = Box::builder()
            .height_request(1)
            .hexpand(true)
            .css_classes(["ln-h-div"])
            .build();
        sidebar.append(&side_div);

        let power_stack = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(6)
            .css_classes(["ln-v2-power-stack"])
            .build();
        for action in [
            PowerAction::Logout,
            PowerAction::Restart,
            PowerAction::PowerOff,
        ] {
            power_stack.append(&self.build_power_row(action));
        }
        sidebar.append(&power_stack);

        let v_div = Box::builder()
            .width_request(1)
            .vexpand(true)
            .css_classes(["ln-v-div"])
            .build();

        // --- Panel Kanan: Search + Pinned + Library Grid ---
        let right = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["ln-v2-main"])
            .build();

        let search_bar = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .hexpand(true)
            .css_classes(["ln-card-search"])
            .build();
        search_bar.append(
            &Image::builder()
                .icon_name("system-search-symbolic")
                .pixel_size(15)
                .css_classes(["launcher-search-icon"])
                .build(),
        );
        let search_entry = Entry::builder()
            .placeholder_text("Cari aplikasi atau ketik nama paket...")
            .hexpand(true)
            .has_frame(false)
            .css_classes(["launcher-search-input"])
            .build();
        if !initial_query.is_empty() {
            search_entry.set_text(initial_query);
        }
        let clear_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(12)
                    .build(),
            )
            .visible(!initial_query.is_empty())
            .can_focus(false)
            .css_classes(["launcher-search-clear"])
            .build();
        search_bar.append(&search_entry);
        search_bar.append(&clear_btn);
        right.append(&search_bar);

        let scroll = ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .build();
        let scroll_body = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(14)
            .hexpand(true)
            .css_classes(["ln-v2-body"])
            .build();
        scroll.set_child(Some(&scroll_body));
        right.append(&scroll);

        card.append(&sidebar);
        card.append(&v_div);
        card.append(&right);

        let host_wrap = Box::builder()
            .orientation(Orientation::Vertical)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .build();
        host_wrap.append(&card);
        self.content_host.append(&host_wrap);

        let filtered: Rc<RefCell<Vec<AppEntry>>> = Rc::new(RefCell::new(Vec::new()));

        let rebuild: Rc<dyn Fn(&str, AppCategory)> = {
            let this = self.clone();
            let body_c = scroll_body.clone();
            let filtered_c = filtered.clone();
            Rc::new(move |query, cat| {
                while let Some(c) = body_c.first_child() {
                    body_c.remove(&c);
                }

                let all_apps = this.all_apps.borrow();
                let items = filter_apps(&all_apps, query, cat);
                *filtered_c.borrow_mut() = items.clone();

                // Bagian Pinned hanya tampil saat pencarian kosong & kategori "Semua"
                if query.trim().is_empty() && cat == AppCategory::All {
                    let pinned = this.resolve_pinned_entries(&all_apps);
                    if !pinned.is_empty() {
                        body_c.append(
                            &Label::builder()
                                .label("TERSEMAT (PINNED)")
                                .halign(Align::Start)
                                .css_classes(["ln-section-cap"])
                                .build(),
                        );
                        let pin_grid = Grid::builder()
                            .column_homogeneous(false)
                            .column_spacing(10)
                            .row_spacing(10)
                            .halign(Align::Start)
                            .valign(Align::Start)
                            .hexpand(false)
                            .build();
                        for (i, entry) in pinned.iter().take(4).enumerate() {
                            let tile = this.build_pinned_card(entry);
                            pin_grid.attach(&tile, (i % 4) as i32, (i / 4) as i32, 1, 1);
                        }
                        body_c.append(&pin_grid);
                    }
                }

                let lib_title = if query.trim().is_empty() {
                    format!("PUSTAKA • {} ({})", cat.label().to_uppercase(), items.len())
                } else {
                    format!("HASIL PENCARIAN ({})", items.len())
                };
                body_c.append(
                    &Label::builder()
                        .label(lib_title)
                        .halign(Align::Start)
                        .css_classes(["ln-section-cap"])
                        .build(),
                );

                if items.is_empty() {
                    body_c.append(
                        &Label::builder()
                            .label("Tidak ada aplikasi yang cocok")
                            .halign(Align::Center)
                            .valign(Align::Center)
                            .vexpand(true)
                            .css_classes(["launcher-empty"])
                            .build(),
                    );
                    return;
                }

                // Grid 1x1 tetap (tanpa hexpand) agar 1..4 aplikasi tetap berbentuk kotak 1:1 proporsional
                let grid = Grid::builder()
                    .column_homogeneous(true)
                    .row_homogeneous(true)
                    .column_spacing(10)
                    .row_spacing(10)
                    .halign(Align::Start)
                    .valign(Align::Start)
                    .hexpand(false)
                    .vexpand(false)
                    .build();
                for (i, entry) in items.iter().enumerate() {
                    let tile = this.build_compact_card(entry);
                    grid.attach(&tile, (i % 5) as i32, (i / 5) as i32, 1, 1);
                }
                body_c.append(&grid);
            })
        };

        rebuild(initial_query, AppCategory::All);

        let cat_btns_rc = Rc::new(cat_btns);
        for &(cat, ref btn) in cat_btns_rc.iter() {
            let all_btns = cat_btns_rc.clone();
            let active_c = active_cat.clone();
            let entry_c = search_entry.clone();
            let rebuild_c = rebuild.clone();
            btn.connect_clicked(move |_| {
                active_c.set(cat);
                for &(c, ref b) in all_btns.iter() {
                    motion::set_class(b, "active", c == cat);
                }
                rebuild_c(&entry_c.text(), cat);
            });
        }

        {
            let rebuild_c = rebuild.clone();
            let active_c = active_cat.clone();
            let clear_c = clear_btn.clone();
            search_entry.connect_changed(move |e| {
                let txt = e.text();
                clear_c.set_visible(!txt.is_empty());
                rebuild_c(&txt, active_c.get());
            });
        }
        {
            let entry_c = search_entry.clone();
            clear_btn.connect_clicked(move |_| {
                entry_c.set_text("");
                entry_c.grab_focus();
            });
        }

        let on_launch_selected: Rc<dyn Fn()> = {
            let this = self.clone();
            let filtered_c = filtered.clone();
            Rc::new(move || {
                if let Some(app) = filtered_c.borrow().first().cloned() {
                    this.launch_app(&app);
                }
            })
        };
        {
            let launch_c = on_launch_selected.clone();
            search_entry.connect_activate(move |_| launch_c());
        }

        ActiveView {
            search_entry,
            hit_targets: vec![card.upcast()],
            spotlight_stack: None,
            on_step_page: None,
            on_move_sel: None,
            on_launch_index: None,
        }
    }

    // =========================================================================
    // V3 — Command Palette (daftar vertikal + shortcut di kiri, pratinjau + sesi di kanan)
    // =========================================================================
    fn build_v3_palette(&self, initial_query: &str) -> ActiveView {
        let card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(0)
            .width_request(740)
            .height_request(456)
            .hexpand(false)
            .vexpand(false)
            .halign(Align::Center)
            .valign(Align::Center)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["ln-card", "ln-v3-card"])
            .build();

        // 1. Top Search Header
        let head = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .hexpand(true)
            .css_classes(["ln-v3-header"])
            .build();

        head.append(
            &Image::builder()
                .icon_name("power-profile-performance-symbolic")
                .pixel_size(18)
                .css_classes(["ln-v3-bolt"])
                .build(),
        );
        let search_entry = Entry::builder()
            .placeholder_text("Run command or filter applications...")
            .hexpand(true)
            .has_frame(false)
            .css_classes(["launcher-search-input", "ln-v3-input"])
            .build();
        if !initial_query.is_empty() {
            search_entry.set_text(initial_query);
        }
        let clear_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(12)
                    .build(),
            )
            .visible(!initial_query.is_empty())
            .can_focus(false)
            .css_classes(["launcher-search-clear"])
            .build();
        let keycap = Label::builder()
            .label("Mod")
            .valign(Align::Center)
            .css_classes(["ln-keycap"])
            .build();
        head.append(&search_entry);
        head.append(&clear_btn);
        head.append(&keycap);
        card.append(&head);

        card.append(
            &Box::builder()
                .height_request(1)
                .hexpand(true)
                .css_classes(["ln-h-div"])
                .build(),
        );

        // 2. Split 2-Column Body
        let split = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(0)
            .hexpand(true)
            .vexpand(true)
            .build();

        // Left: vertical list (lebar tetap agar card tidak pernah melebar)
        let list_scroll = ScrolledWindow::builder()
            .width_request(374)
            .hexpand(false)
            .vexpand(true)
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .css_classes(["ln-v3-list-scroll"])
            .build();
        let list_box = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .css_classes(["ln-v3-list"])
            .build();
        list_scroll.set_child(Some(&list_box));

        let v_div = Box::builder()
            .width_request(1)
            .vexpand(true)
            .css_classes(["ln-v-div"])
            .build();

        // Right: preview card + session controls (lebar terkunci 364px agar tidak mengembang)
        let right = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .width_request(364)
            .hexpand(false)
            .vexpand(true)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["ln-v3-right"])
            .build();

        let preview_card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .hexpand(false)
            .vexpand(true)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["ln-v3-preview"])
            .build();

        let prev_inner = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .halign(Align::Fill)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .build();

        let prev_icon_frame = Box::builder()
            .width_request(58)
            .height_request(58)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["ln-v3-prev-icon-box"])
            .build();
        let prev_icon = Image::builder()
            .pixel_size(32)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .build();
        prev_icon_frame.append(&prev_icon);

        let prev_title = Label::builder()
            .label("—")
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .width_chars(18)
            .max_width_chars(22)
            .xalign(0.5)
            .halign(Align::Center)
            .css_classes(["ln-v3-prev-title"])
            .build();

        // Wrap ke bawah & rata tengah dengan lebar terkunci agar deskripsi panjang TIDAK melebarkan card
        let prev_desc = Label::builder()
            .label("Pilih aplikasi untuk melihat detail")
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(3)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .width_chars(28)
            .max_width_chars(30)
            .justify(gtk::Justification::Center)
            .xalign(0.5)
            .halign(Align::Center)
            .css_classes(["ln-v3-prev-desc"])
            .build();

        let prev_badge = Label::builder()
            .label("Enter untuk buka")
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(24)
            .halign(Align::Center)
            .css_classes(["ln-v3-shortcut-pill"])
            .build();

        prev_inner.append(&prev_icon_frame);
        prev_inner.append(&prev_title);
        prev_inner.append(&prev_desc);
        prev_inner.append(&prev_badge);
        preview_card.append(&prev_inner);

        let sess_box = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .build();
        sess_box.append(
            &Label::builder()
                .label("SESSION CONTROLS")
                .halign(Align::Start)
                .css_classes(["ln-section-cap"])
                .build(),
        );
        let sess_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .homogeneous(true)
            .build();
        for action in [
            PowerAction::Logout,
            PowerAction::Restart,
            PowerAction::PowerOff,
        ] {
            sess_row.append(&self.build_power_tile_compact(action));
        }
        sess_box.append(&sess_row);

        right.append(&preview_card);
        right.append(&sess_box);

        split.append(&list_scroll);
        split.append(&v_div);
        split.append(&right);
        card.append(&split);

        let host_wrap = Box::builder()
            .orientation(Orientation::Vertical)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .build();
        host_wrap.append(&card);
        self.content_host.append(&host_wrap);

        // State lokal V3
        let filtered: Rc<RefCell<Vec<AppEntry>>> = Rc::new(RefCell::new(Vec::new()));
        let row_btns: Rc<RefCell<Vec<Button>>> = Rc::new(RefCell::new(Vec::new()));
        let selected_idx = Rc::new(Cell::new(0usize));

        let update_preview: Rc<dyn Fn(usize)> = {
            let filtered_c = filtered.clone();
            let btns_c = row_btns.clone();
            let sel_c = selected_idx.clone();
            let p_icon = prev_icon.clone();
            let p_title = prev_title.clone();
            let p_desc = prev_desc.clone();
            let p_badge = prev_badge.clone();
            let scroll_c = list_scroll.clone();
            Rc::new(move |idx| {
                let items = filtered_c.borrow();
                if items.is_empty() {
                    p_icon.set_icon_name(Some("system-search-symbolic"));
                    p_title.set_label("Tidak ditemukan");
                    p_desc.set_label("Coba kata kunci lain untuk menyaring aplikasi.");
                    p_badge.set_label("Esc tutup");
                    return;
                }
                let clamped = idx.min(items.len() - 1);
                sel_c.set(clamped);

                let btns = btns_c.borrow();
                for (i, b) in btns.iter().enumerate() {
                    motion::set_class(b, "active", i == clamped);
                }

                // Pastikan baris aktif terlihat saat navigasi Up/Down
                if let Some(active_btn) = btns.get(clamped) {
                    let vadj = scroll_c.vadjustment();
                    if let Some(parent) = active_btn.parent() {
                        if let Some(bounds) = active_btn.compute_bounds(&parent) {
                            let top = bounds.y() as f64;
                            let bot = (bounds.y() + bounds.height()) as f64;
                            let cur = vadj.value();
                            let page_sz = vadj.page_size();
                            if top < cur {
                                vadj.set_value((top - 8.0).max(0.0));
                            } else if bot > cur + page_sz {
                                vadj.set_value((bot - page_sz + 8.0).max(0.0));
                            }
                        }
                    }
                }

                let app = &items[clamped];
                set_entry_icon(&p_icon, app, 34);
                p_title.set_label(&app.name);
                if app.description.is_empty() {
                    p_desc.set_label(&format!("Kategori: {}", app.category.label()));
                } else {
                    p_desc.set_label(&app.description);
                }
                if clamped < 9 {
                    p_badge.set_label(&format!("Shortcut: Alt+{}", clamped + 1));
                } else if !app.bin.is_empty() {
                    p_badge.set_label(&format!("Exec: {}", app.bin));
                } else {
                    p_badge.set_label("Enter untuk buka");
                }
            })
        };

        let rebuild: Rc<dyn Fn(&str)> = {
            let this = self.clone();
            let list_c = list_box.clone();
            let filtered_c = filtered.clone();
            let btns_c = row_btns.clone();
            let upd_c = update_preview.clone();
            Rc::new(move |query| {
                while let Some(c) = list_c.first_child() {
                    list_c.remove(&c);
                }
                btns_c.borrow_mut().clear();

                let items = filter_apps(&this.all_apps.borrow(), query, AppCategory::All);
                *filtered_c.borrow_mut() = items.clone();

                if items.is_empty() {
                    list_c.append(
                        &Label::builder()
                            .label("Tidak ada aplikasi yang cocok")
                            .halign(Align::Center)
                            .valign(Align::Center)
                            .vexpand(true)
                            .css_classes(["launcher-empty"])
                            .build(),
                    );
                    upd_c(0);
                    return;
                }

                for (i, entry) in items.iter().enumerate() {
                    let row = Box::new(Orientation::Horizontal, 10);
                    row.set_valign(Align::Center);

                    let ic = Image::builder()
                        .pixel_size(20)
                        .css_classes(["ln-v3-row-icon"])
                        .build();
                    set_entry_icon(&ic, entry, 20);
                    row.append(&ic);

                    row.append(
                        &Label::builder()
                            .label(&entry.name)
                            .ellipsize(gtk::pango::EllipsizeMode::End)
                            .halign(Align::Start)
                            .hexpand(true)
                            .css_classes(["ln-v3-row-name"])
                            .build(),
                    );

                    let hint_txt = if i < 9 {
                        format!("Alt+{}", i + 1)
                    } else {
                        entry.category.label().to_string()
                    };
                    row.append(
                        &Label::builder()
                            .label(hint_txt)
                            .css_classes(["ln-v3-row-hint"])
                            .build(),
                    );

                    let btn = Button::builder()
                        .child(&row)
                        .can_focus(false)
                        .css_classes(["ln-v3-row"])
                        .build();

                    let this_clk = this.clone();
                    let entry_clk = entry.clone();
                    btn.connect_clicked(move |_| this_clk.launch_app(&entry_clk));

                    let motion_ctrl = EventControllerMotion::new();
                    let upd_hover = upd_c.clone();
                    motion_ctrl.connect_enter(move |_, _, _| upd_hover(i));
                    btn.add_controller(motion_ctrl);

                    this.attach_app_context_menu(&btn, entry);
                    list_c.append(&btn);
                    btns_c.borrow_mut().push(btn);
                }

                upd_c(0);
            })
        };

        rebuild(initial_query);

        {
            let rebuild_c = rebuild.clone();
            let clear_c = clear_btn.clone();
            search_entry.connect_changed(move |e| {
                let txt = e.text();
                clear_c.set_visible(!txt.is_empty());
                rebuild_c(&txt);
            });
        }
        {
            let entry_c = search_entry.clone();
            clear_btn.connect_clicked(move |_| {
                entry_c.set_text("");
                entry_c.grab_focus();
            });
        }

        let on_move_sel: Rc<dyn Fn(isize)> = {
            let filtered_c = filtered.clone();
            let sel_c = selected_idx.clone();
            let upd_c = update_preview.clone();
            Rc::new(move |delta| {
                let len = filtered_c.borrow().len();
                if len == 0 {
                    return;
                }
                let next = (sel_c.get() as isize + delta).clamp(0, (len - 1) as isize) as usize;
                upd_c(next);
            })
        };

        let on_launch_index: Rc<dyn Fn(usize)> = {
            let this = self.clone();
            let filtered_c = filtered.clone();
            Rc::new(move |idx| {
                if let Some(app) = filtered_c.borrow().get(idx).cloned() {
                    this.launch_app(&app);
                }
            })
        };

        let on_launch_selected: Rc<dyn Fn()> = {
            let this = self.clone();
            let filtered_c = filtered.clone();
            let sel_c = selected_idx.clone();
            Rc::new(move || {
                let idx = sel_c.get();
                if let Some(app) = filtered_c.borrow().get(idx).cloned() {
                    this.launch_app(&app);
                }
            })
        };
        {
            let launch_c = on_launch_selected.clone();
            search_entry.connect_activate(move |_| launch_c());
        }

        ActiveView {
            search_entry,
            hit_targets: vec![card.upcast()],
            spotlight_stack: None,
            on_step_page: None,
            on_move_sel: Some(on_move_sel),
            on_launch_index: Some(on_launch_index),
        }
    }

    // =========================================================================
    // V4 — Bento Grid (2 kartu utama besar + grid pustaka di kiri, kolom power penuh di kanan)
    // =========================================================================
    fn build_v4_bento(&self, initial_query: &str) -> ActiveView {
        let card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .width_request(860)
            .height_request(506)
            .hexpand(false)
            .vexpand(false)
            .halign(Align::Center)
            .valign(Align::Center)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["ln-card", "ln-v4-card"])
            .build();

        // 1. Top Search Bar
        let search_bar = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .hexpand(true)
            .css_classes(["ln-card-search"])
            .build();
        search_bar.append(
            &Image::builder()
                .icon_name("system-search-symbolic")
                .pixel_size(15)
                .css_classes(["launcher-search-icon"])
                .build(),
        );
        let search_entry = Entry::builder()
            .placeholder_text("Cari aplikasi di Bento Launcher...")
            .hexpand(true)
            .has_frame(false)
            .css_classes(["launcher-search-input"])
            .build();
        if !initial_query.is_empty() {
            search_entry.set_text(initial_query);
        }
        let clear_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(12)
                    .build(),
            )
            .visible(!initial_query.is_empty())
            .can_focus(false)
            .css_classes(["launcher-search-clear"])
            .build();
        let count_badge = Label::builder()
            .label("0")
            .css_classes(["ln-count-badge"])
            .build();
        search_bar.append(&search_entry);
        search_bar.append(&clear_btn);
        search_bar.append(&count_badge);
        card.append(&search_bar);

        // 2. Asymmetric Body: Left (2 Hero Cards + App Grid), Right (3 Tall Power Cards)
        let body = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(14)
            .hexpand(true)
            .vexpand(true)
            .build();

        let left_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .hexpand(true)
            .vexpand(true)
            .build();

        let hero_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .homogeneous(true)
            .height_request(84)
            .vexpand(false)
            .build();

        let grid_scroll = ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .build();
        let grid_host = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .hexpand(true)
            .build();
        grid_scroll.set_child(Some(&grid_host));

        left_col.append(&hero_row);
        left_col.append(&grid_scroll);

        let right_power = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .homogeneous(true)
            .width_request(170)
            .hexpand(false)
            .vexpand(true)
            .css_classes(["ln-v4-power-col"])
            .build();
        for action in [
            PowerAction::Logout,
            PowerAction::Restart,
            PowerAction::PowerOff,
        ] {
            right_power.append(&self.build_power_bento_card(action));
        }

        body.append(&left_col);
        body.append(&right_power);
        card.append(&body);

        let host_wrap = Box::builder()
            .orientation(Orientation::Vertical)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .build();
        host_wrap.append(&card);
        self.content_host.append(&host_wrap);

        let filtered: Rc<RefCell<Vec<AppEntry>>> = Rc::new(RefCell::new(Vec::new()));

        let rebuild: Rc<dyn Fn(&str)> = {
            let this = self.clone();
            let hero_c = hero_row.clone();
            let grid_host_c = grid_host.clone();
            let filtered_c = filtered.clone();
            let badge_c = count_badge.clone();
            Rc::new(move |query| {
                while let Some(c) = hero_c.first_child() {
                    hero_c.remove(&c);
                }
                while let Some(c) = grid_host_c.first_child() {
                    grid_host_c.remove(&c);
                }

                let all_apps = this.all_apps.borrow();
                let mut items = filter_apps(&all_apps, query, AppCategory::All);
                badge_c.set_label(&items.len().to_string());

                // Saat pencarian kosong, prioritaskan aplikasi Pinned di 2 kartu hero utama
                let mut heroes: Vec<AppEntry> = Vec::new();
                if query.trim().is_empty() {
                    let pinned = this.resolve_pinned_entries(&all_apps);
                    for p in pinned.into_iter().take(2) {
                        heroes.push(p);
                    }
                    let hero_ids: HashSet<String> =
                        heroes.iter().map(|h| h.app_id.clone()).collect();
                    items.retain(|a| !hero_ids.contains(&a.app_id));
                    while heroes.len() < 2 && !items.is_empty() {
                        heroes.push(items.remove(0));
                    }
                } else {
                    for _ in 0..2 {
                        if !items.is_empty() {
                            heroes.push(items.remove(0));
                        }
                    }
                }

                let mut combined = heroes.clone();
                combined.extend(items.iter().cloned());
                *filtered_c.borrow_mut() = combined;

                hero_c.set_visible(!heroes.is_empty());
                for (idx, h) in heroes.iter().enumerate() {
                    hero_c.append(&this.build_bento_hero_card(h, idx == 0));
                }

                if heroes.is_empty() && items.is_empty() {
                    grid_host_c.append(
                        &Label::builder()
                            .label("Tidak ada aplikasi yang cocok")
                            .halign(Align::Center)
                            .valign(Align::Center)
                            .vexpand(true)
                            .css_classes(["launcher-empty"])
                            .build(),
                    );
                    return;
                }

                if !items.is_empty() {
                    let grid = Grid::builder()
                        .column_homogeneous(true)
                        .row_homogeneous(true)
                        .column_spacing(10)
                        .row_spacing(10)
                        .halign(Align::Start)
                        .valign(Align::Start)
                        .hexpand(false)
                        .vexpand(false)
                        .build();
                    for (i, entry) in items.iter().enumerate() {
                        let tile = this.build_compact_card(entry);
                        grid.attach(&tile, (i % 5) as i32, (i / 5) as i32, 1, 1);
                    }
                    grid_host_c.append(&grid);
                }
            })
        };

        rebuild(initial_query);

        {
            let rebuild_c = rebuild.clone();
            let clear_c = clear_btn.clone();
            search_entry.connect_changed(move |e| {
                let txt = e.text();
                clear_c.set_visible(!txt.is_empty());
                rebuild_c(&txt);
            });
        }
        {
            let entry_c = search_entry.clone();
            clear_btn.connect_clicked(move |_| {
                entry_c.set_text("");
                entry_c.grab_focus();
            });
        }

        let on_launch_selected: Rc<dyn Fn()> = {
            let this = self.clone();
            let filtered_c = filtered.clone();
            Rc::new(move || {
                if let Some(app) = filtered_c.borrow().first().cloned() {
                    this.launch_app(&app);
                }
            })
        };
        {
            let launch_c = on_launch_selected.clone();
            search_entry.connect_activate(move |_| launch_c());
        }

        ActiveView {
            search_entry,
            hit_targets: vec![card.upcast()],
            spotlight_stack: None,
            on_step_page: None,
            on_move_sel: None,
            on_launch_index: None,
        }
    }

    // =========================================================================
    // Builder Ubin & Tombol Power Bersama (Flat Tonal + HeatHold)
    // =========================================================================
    fn build_spotlight_tile(&self, entry: &AppEntry) -> Button {
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(7)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();

        let icon = Image::builder()
            .pixel_size(56)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["launcher-app-icon"])
            .build();
        set_entry_icon(&icon, entry, 56);

        let icon_frame = Box::builder()
            .width_request(72)
            .height_request(72)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["launcher-icon-frame"])
            .build();
        icon_frame.append(&icon);

        let name_lbl = Label::builder()
            .label(&entry.name)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(14)
            .lines(1)
            .halign(Align::Center)
            .css_classes(["launcher-app-name"])
            .build();

        content.append(&icon_frame);
        content.append(&name_lbl);

        let btn = Button::builder()
            .child(&content)
            .width_request(118)
            .height_request(112)
            .can_focus(false)
            .tooltip_text(&entry.name)
            .css_classes(["launcher-tile"])
            .build();

        let this = self.clone();
        let entry_c = entry.clone();
        btn.connect_clicked(move |_| this.launch_app(&entry_c));
        self.attach_app_context_menu(&btn, entry);
        btn
    }

    fn build_pinned_card(&self, entry: &AppEntry) -> Button {
        let inner = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(9)
            .valign(Align::Center)
            .build();

        let ic_box = Box::builder()
            .width_request(34)
            .height_request(34)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["ln-mini-icon-box"])
            .build();
        let ic = Image::builder()
            .pixel_size(20)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .build();
        set_entry_icon(&ic, entry, 20);
        ic_box.append(&ic);

        let col = Box::new(Orientation::Vertical, 1);
        col.set_valign(Align::Center);
        col.set_hexpand(true);
        col.append(
            &Label::builder()
                .label(&entry.name)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(12)
                .halign(Align::Start)
                .css_classes(["ln-card-app-title"])
                .build(),
        );
        col.append(
            &Label::builder()
                .label("Pinned")
                .halign(Align::Start)
                .css_classes(["ln-card-app-sub"])
                .build(),
        );

        inner.append(&ic_box);
        inner.append(&col);

        let btn = Button::builder()
            .child(&inner)
            .width_request(146)
            .height_request(54)
            .hexpand(false)
            .vexpand(false)
            .can_focus(false)
            .tooltip_text(&entry.name)
            .css_classes(["ln-pinned-tile"])
            .build();
        let this = self.clone();
        let e = entry.clone();
        btn.connect_clicked(move |_| this.launch_app(&e));
        self.attach_app_context_menu(&btn, entry);
        btn
    }

    fn build_compact_card(&self, entry: &AppEntry) -> Button {
        let inner = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(6)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();

        let ic_box = Box::builder()
            .width_request(44)
            .height_request(44)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["ln-mini-icon-box"])
            .build();
        let ic = Image::builder()
            .pixel_size(24)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .build();
        set_entry_icon(&ic, entry, 24);
        ic_box.append(&ic);

        inner.append(&ic_box);
        inner.append(
            &Label::builder()
                .label(&entry.name)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(11)
                .halign(Align::Center)
                .css_classes(["ln-grid-app-name"])
                .build(),
        );

        // Kotak persegi 1:1 tetap (102x102) agar tidak pernah melebar meski aplikasi hanya 1..4 item
        let btn = Button::builder()
            .child(&inner)
            .width_request(102)
            .height_request(102)
            .hexpand(false)
            .vexpand(false)
            .halign(Align::Start)
            .valign(Align::Start)
            .can_focus(false)
            .tooltip_text(&entry.name)
            .css_classes(["ln-grid-tile"])
            .build();
        let this = self.clone();
        let e = entry.clone();
        btn.connect_clicked(move |_| this.launch_app(&e));
        self.attach_app_context_menu(&btn, entry);
        btn
    }

    fn build_bento_hero_card(&self, entry: &AppEntry, primary: bool) -> Button {
        let inner = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .valign(Align::Center)
            .hexpand(true)
            .build();

        let ic_box = Box::builder()
            .width_request(44)
            .height_request(44)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["ln-bento-hero-icon"])
            .build();
        let ic = Image::builder()
            .pixel_size(24)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .build();
        set_entry_icon(&ic, entry, 24);
        ic_box.append(&ic);

        let col = Box::new(Orientation::Vertical, 2);
        col.set_valign(Align::Center);
        col.set_hexpand(true);
        col.append(
            &Label::builder()
                .label(if primary { "UTAMA" } else { "CEPAT" })
                .halign(Align::Start)
                .css_classes(["ln-bento-tag"])
                .build(),
        );
        col.append(
            &Label::builder()
                .label(&entry.name)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(20)
                .halign(Align::Start)
                .css_classes(["ln-bento-hero-title"])
                .build(),
        );
        let sub = if entry.description.is_empty() {
            entry.category.label().to_string()
        } else {
            entry.description.clone()
        };
        col.append(
            &Label::builder()
                .label(sub)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(24)
                .halign(Align::Start)
                .css_classes(["ln-card-app-sub"])
                .build(),
        );

        inner.append(&ic_box);
        inner.append(&col);

        let btn = Button::builder()
            .child(&inner)
            .can_focus(false)
            .hexpand(true)
            .vexpand(false)
            .height_request(82)
            .tooltip_text(&entry.name)
            .css_classes(if primary {
                vec!["ln-bento-hero", "primary"]
            } else {
                vec!["ln-bento-hero"]
            })
            .build();
        let this = self.clone();
        let e = entry.clone();
        btn.connect_clicked(move |_| this.launch_app(&e));
        self.attach_app_context_menu(&btn, entry);
        btn
    }

    fn build_power_pill(&self, action: PowerAction, radius: f64) -> Overlay {
        let inner = Box::new(Orientation::Horizontal, 6);
        inner.set_halign(Align::Center);
        inner.set_valign(Align::Center);
        inner.append(
            &Image::builder()
                .icon_name(action.icon())
                .pixel_size(13)
                .build(),
        );
        inner.append(&Label::new(Some(action.label())));

        let btn = Button::builder()
            .child(&inner)
            .can_focus(false)
            .tooltip_text(action.tooltip())
            .css_classes(["ln-pwr-pill", action.css_role()])
            .build();
        let this = self.clone();
        heat_hold::wrap_button(&btn, 900, radius, move || {
            this.close();
            action.execute();
        })
    }

    fn build_power_row(&self, action: PowerAction) -> Overlay {
        let inner = Box::new(Orientation::Horizontal, 9);
        inner.set_valign(Align::Center);
        inner.append(
            &Image::builder()
                .icon_name(action.icon())
                .pixel_size(14)
                .build(),
        );
        inner.append(
            &Label::builder()
                .label(action.label())
                .halign(Align::Start)
                .hexpand(true)
                .build(),
        );

        let btn = Button::builder()
            .child(&inner)
            .can_focus(false)
            .hexpand(true)
            .tooltip_text(action.tooltip())
            .css_classes(["ln-pwr-row", action.css_role()])
            .build();
        let this = self.clone();
        heat_hold::wrap_button(&btn, 900, 12.0, move || {
            this.close();
            action.execute();
        })
    }

    fn build_power_tile_compact(&self, action: PowerAction) -> Overlay {
        let inner = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(5)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();
        inner.append(
            &Image::builder()
                .icon_name(action.icon())
                .pixel_size(15)
                .build(),
        );
        inner.append(
            &Label::builder()
                .label(action.label())
                .css_classes(["ln-pwr-tile-lbl"])
                .build(),
        );

        let btn = Button::builder()
            .child(&inner)
            .can_focus(false)
            .hexpand(true)
            .height_request(58)
            .tooltip_text(action.tooltip())
            .css_classes(["ln-pwr-tile", action.css_role()])
            .build();
        let this = self.clone();
        heat_hold::wrap_button(&btn, 900, 13.0, move || {
            this.close();
            action.execute();
        })
    }

    fn build_power_bento_card(&self, action: PowerAction) -> Overlay {
        let inner = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(6)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();
        let ic_wrap = Box::builder()
            .width_request(36)
            .height_request(36)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["ln-bento-pwr-ic"])
            .build();
        ic_wrap.append(
            &Image::builder()
                .icon_name(action.icon())
                .pixel_size(18)
                .halign(Align::Center)
                .valign(Align::Center)
                .hexpand(true)
                .vexpand(true)
                .build(),
        );
        inner.append(&ic_wrap);
        inner.append(
            &Label::builder()
                .label(action.label())
                .css_classes(["ln-bento-pwr-title"])
                .build(),
        );
        inner.append(
            &Label::builder()
                .label(action.subtitle())
                .css_classes(["ln-bento-pwr-sub"])
                .build(),
        );

        let btn = Button::builder()
            .child(&inner)
            .can_focus(false)
            .hexpand(true)
            .vexpand(true)
            .tooltip_text(action.tooltip())
            .css_classes(["ln-bento-pwr-card", action.css_role()])
            .build();
        let this = self.clone();
        heat_hold::wrap_button(&btn, 900, 16.0, move || {
            this.close();
            action.execute();
        })
    }

    fn resolve_pinned_entries(&self, all_apps: &[AppEntry]) -> Vec<AppEntry> {
        let pins = self.dock.pinned_apps_snapshot();
        let mut out = Vec::new();
        let mut used = HashSet::new();
        for p in pins {
            let needle_id = p.app_id.to_ascii_lowercase();
            let needle_bin = p.bin.to_ascii_lowercase();
            if let Some(found) = all_apps.iter().find(|a| {
                !used.contains(&a.app_id)
                    && (a.app_id.eq_ignore_ascii_case(&needle_id)
                        || a.bin.eq_ignore_ascii_case(&needle_bin)
                        || a.app_id.to_ascii_lowercase().contains(&needle_id))
            }) {
                used.insert(found.app_id.clone());
                out.push(found.clone());
            }
        }
        out
    }

    fn attach_app_context_menu(&self, btn: &Button, entry: &AppEntry) {
        let this_ctx = self.clone();
        let entry_ctx = entry.clone();
        context_menu::attach_right_click(btn, move |target, _, _| {
            let t_open = this_ctx.clone();
            let e_open = entry_ctx.clone();
            let dock_pin = this_ctx.dock.clone();
            let e_pin = entry_ctx.clone();
            let already_pinned = dock_pin.is_pinned(&e_pin.app_id);

            let mut items = vec![
                MenuItem::header(e_open.name.clone()),
                MenuItem::action("window-new-symbolic", "Buka Aplikasi", move || {
                    t_open.launch_app(&e_open);
                }),
            ];

            if already_pinned {
                let d = dock_pin.clone();
                let id = e_pin.app_id.clone();
                items.push(MenuItem::action(
                    "window-pin",
                    "Unpin dari Dock",
                    move || {
                        d.unpin_app(&id);
                    },
                ));
            } else if !e_pin.app_id.is_empty() && !e_pin.bin.is_empty() {
                let d = dock_pin.clone();
                let pinned = PinnedApp {
                    name: e_pin.name.clone(),
                    bin: e_pin.bin.clone(),
                    app_id: e_pin.app_id.clone(),
                    icon: e_pin.icon_name.clone(),
                    fallback_glyph: "󰣆".to_string(),
                };
                items.push(MenuItem::action("window-pin", "Pin ke Dock", move || {
                    d.pin_app(pinned.clone());
                }));
            }

            context_menu::show::<fn()>(target, None, PositionType::Bottom, items, None);
        });
    }

    fn launch_app(&self, entry: &AppEntry) {
        let _ = entry.info.launch(&[], gio::AppLaunchContext::NONE);
        if self.settings.borrow().launcher_close_on_launch {
            self.close();
        }
    }
}

fn set_entry_icon(image: &Image, entry: &AppEntry, size: i32) {
    if let Some(gicon) = entry.info.icon() {
        icons::apply_app_gicon(image, &gicon, size);
    } else {
        image.set_icon_name(Some("application-x-executable"));
    }
}

fn filter_apps(all: &[AppEntry], query: &str, cat: AppCategory) -> Vec<AppEntry> {
    let q = query.trim().to_ascii_lowercase();
    let mut matched: Vec<AppEntry> = all
        .iter()
        .filter(|a| {
            let cat_ok = cat == AppCategory::All || a.category == cat;
            let q_ok = q.is_empty() || a.search_blob.contains(&q);
            cat_ok && q_ok
        })
        .cloned()
        .collect();

    if !q.is_empty() {
        matched.sort_by_key(|a| {
            let lower = a.name.to_ascii_lowercase();
            let rank = if lower == q {
                0
            } else if lower.starts_with(&q) {
                1
            } else if lower.contains(&q) {
                2
            } else {
                3
            };
            (rank, lower)
        });
    }
    matched
}

fn spawn_detached(bin: &str, args: &[&str]) {
    let _ = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Pindai aplikasi `.desktop` terpasang secara native via GLib `AppInfo::all()`.
fn load_installed_apps() -> Vec<AppEntry> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();

    for info in gio::AppInfo::all() {
        if !info.should_show() {
            continue;
        }
        let name = info.display_name().trim().to_string();
        if name.is_empty() {
            continue;
        }
        let key = name.to_ascii_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }

        let id_raw = info.id().map(|s| s.to_string()).unwrap_or_default();
        let app_id = id_raw
            .strip_suffix(".desktop")
            .unwrap_or(&id_raw)
            .to_string();
        let bin = info
            .executable()
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let description = info
            .description()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let icon_name = info
            .icon()
            .and_then(|g| g.downcast::<gio::ThemedIcon>().ok())
            .and_then(|t| t.names().first().map(|s| s.to_string()));
        let raw_cats = info
            .downcast_ref::<gio::DesktopAppInfo>()
            .and_then(|d| d.categories())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let category = AppCategory::from_desktop_cats(&raw_cats);

        let search_blob = format!(
            "{} {} {} {}",
            key,
            app_id.to_ascii_lowercase(),
            bin.to_ascii_lowercase(),
            description.to_ascii_lowercase()
        );

        apps.push(AppEntry {
            info,
            name,
            description,
            search_blob,
            app_id,
            bin,
            icon_name,
            category,
        });
    }

    apps.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    apps
}
