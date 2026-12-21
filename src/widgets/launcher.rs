use crate::context_menu::{self, MenuItem};
use crate::dock::DockHandle;
use crate::icons;
use crate::motion;
use crate::motion::backdrop_blur;
use crate::settings::{PinnedApp, Settings};
use gtk::prelude::*;
use gtk::{
    gdk, gio, glib, Align, Application, ApplicationWindow, Box, Button, ContentFit, Entry,
    EventControllerKey, EventControllerScroll, EventControllerScrollFlags, GestureClick, Grid,
    Image, Label, Orientation, Overlay, Picture, PositionType, Stack, StackTransitionType,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

const DEFAULT_COLS: usize = 7;
const ROWS: usize = 4;

#[derive(Clone)]
struct AppEntry {
    info: gio::AppInfo,
    name: String,
    search_blob: String,
    app_id: String,
    bin: String,
    icon_name: Option<String>,
}

/// App Launcher bergaya macOS Launchpad + backdrop blur adaptasi Niri Overview:
/// - Lapisan blur wallpaper lembut 3-pass (144 KB GPU texture) dipadukan blur compositor Umbriel
/// - Bilah pencarian pill di tengah atas ("Search Applications")
/// - Grid 7x4 ikon besar berhalaman di dalam `gtk::Stack` (`SlideLeftRight` GPU halus)
/// - Scroll mouse / klik titik / Left-Right / PageUp-PageDown untuk berpindah halaman mulus
/// - Tanpa focus ring untuk tampilan minimalis
#[derive(Clone)]
pub struct AppLauncher {
    window: ApplicationWindow,
    root_overlay: Overlay,
    blur_pic: Picture,
    backdrop: Box,
    search_box: Box,
    search_entry: Entry,
    clear_btn: Button,
    pages_stack: Stack,
    dots_box: Box,
    dock: DockHandle,
    settings: Rc<RefCell<Settings>>,
    cached_blur: Rc<RefCell<(Option<String>, Option<gdk::MemoryTexture>)>>,
    all_apps: Rc<RefCell<Vec<AppEntry>>>,
    filtered: Rc<RefCell<Vec<AppEntry>>>,
    page: Rc<Cell<usize>>,
    last_scroll: Rc<Cell<Option<Instant>>>,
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
            .content_fit(ContentFit::Cover)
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
            .spacing(24)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .css_classes(["launcher-backdrop"])
            .build();

        // 1. Pill pencarian bergaya macOS Launchpad di atas tengah
        let search_box = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .halign(Align::Center)
            .valign(Align::Center)
            .width_request(340)
            .css_classes(["launcher-search-pill"])
            .build();

        let search_icon = Image::builder()
            .icon_name("system-search-symbolic")
            .pixel_size(15)
            .css_classes(["launcher-search-icon"])
            .build();

        let search_entry = Entry::builder()
            .placeholder_text("Search Applications")
            .hexpand(true)
            .has_frame(false)
            .css_classes(["launcher-search-input"])
            .build();

        let clear_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(13)
                    .build(),
            )
            .visible(false)
            .can_focus(false)
            .tooltip_text("Bersihkan pencarian")
            .css_classes(["launcher-search-clear"])
            .build();

        search_box.append(&search_icon);
        search_box.append(&search_entry);
        search_box.append(&clear_btn);

        // 2. Stack halaman untuk animasi geser kanan-kiri halus bergaya macOS Launchpad
        let pages_stack = Stack::builder()
            .transition_type(StackTransitionType::SlideLeftRight)
            .transition_duration(260)
            .hhomogeneous(true)
            .vhomogeneous(true)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["launcher-stack"])
            .build();

        // 3. Indikator halaman titik (dot pagination) di bawah grid
        let dots_box = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["launcher-dots"])
            .build();

        backdrop.append(&search_box);
        backdrop.append(&pages_stack);
        backdrop.append(&dots_box);

        root_overlay.set_child(Some(&blur_pic));
        root_overlay.add_overlay(&backdrop);

        if motion::reduced_motion() {
            window.add_css_class("reduced-motion");
            pages_stack.set_transition_duration(0);
        }

        window.set_child(Some(&root_overlay));

        let launcher = Self {
            window: window.clone(),
            root_overlay: root_overlay.clone(),
            blur_pic,
            backdrop: backdrop.clone(),
            search_box: search_box.clone(),
            search_entry: search_entry.clone(),
            clear_btn: clear_btn.clone(),
            pages_stack: pages_stack.clone(),
            dots_box: dots_box.clone(),
            dock,
            settings,
            cached_blur: Rc::new(RefCell::new((None, None))),
            all_apps: Rc::new(RefCell::new(Vec::new())),
            filtered: Rc::new(RefCell::new(Vec::new())),
            page: Rc::new(Cell::new(0)),
            last_scroll: Rc::new(Cell::new(None)),
        };

        // Pencarian real-time
        let l_change = launcher.clone();
        search_entry.connect_changed(move |entry| {
            let text = entry.text();
            l_change.clear_btn.set_visible(!text.is_empty());
            l_change.apply_filter(&text);
        });

        // Enter langsung meluncurkan aplikasi teratas hasil pencarian
        let l_activate = launcher.clone();
        search_entry.connect_activate(move |_| {
            let first = l_activate.filtered.borrow().first().cloned();
            if let Some(app) = first {
                l_activate.launch_app(&app);
            }
        });

        let l_clear = launcher.clone();
        clear_btn.connect_clicked(move |_| {
            l_clear.search_entry.set_text("");
            l_clear.search_entry.grab_focus();
        });

        // Navigasi keyboard: Esc tutup, Left/Right/PageUp/PageDown pindah halaman halus
        let key_ctrl = EventControllerKey::new();
        let l_key = launcher.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, _| match key {
            gdk::Key::Escape => {
                l_key.close();
                glib::Propagation::Stop
            }
            gdk::Key::Page_Down => {
                l_key.step_page(1);
                glib::Propagation::Stop
            }
            gdk::Key::Page_Up => {
                l_key.step_page(-1);
                glib::Propagation::Stop
            }
            gdk::Key::Right if l_key.search_entry.text().is_empty() => {
                l_key.step_page(1);
                glib::Propagation::Stop
            }
            gdk::Key::Left if l_key.search_entry.text().is_empty() => {
                l_key.step_page(-1);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        window.add_controller(key_ctrl);

        // Scroll roda mouse / touchpad untuk berpindah halaman halus
        let scroll_ctrl = EventControllerScroll::new(
            EventControllerScrollFlags::BOTH_AXES | EventControllerScrollFlags::DISCRETE,
        );
        let l_scroll = launcher.clone();
        scroll_ctrl.connect_scroll(move |_, dx, dy| {
            let now = Instant::now();
            if l_scroll
                .last_scroll
                .get()
                .is_some_and(|prev| now.duration_since(prev) < Duration::from_millis(210))
            {
                return glib::Propagation::Stop;
            }
            let delta = if dx.abs() > dy.abs() { dx } else { dy };
            if delta > 0.1 {
                l_scroll.last_scroll.set(Some(now));
                l_scroll.step_page(1);
                return glib::Propagation::Stop;
            } else if delta < -0.1 {
                l_scroll.last_scroll.set(Some(now));
                l_scroll.step_page(-1);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        backdrop.add_controller(scroll_ctrl);

        // Klik di area kosong luar ikon/search/dots -> tutup launcher
        let click_bg = GestureClick::builder().button(1).build();
        let l_bg = launcher.clone();
        click_bg.connect_pressed(move |_, _, x, y| {
            let pt = gtk::graphene::Point::new(x as f32, y as f32);
            let on_search = l_bg
                .search_box
                .compute_bounds(&l_bg.backdrop)
                .is_some_and(|b| b.contains_point(&pt));
            let on_dots = l_bg
                .dots_box
                .compute_bounds(&l_bg.backdrop)
                .is_some_and(|b| b.contains_point(&pt));
            if on_search || on_dots {
                return;
            }

            let mut hit_tile = false;
            if let Some(vis) = l_bg.pages_stack.visible_child() {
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
            if !hit_tile {
                l_bg.close();
            }
        });
        backdrop.add_controller(click_bg);

        launcher
    }

    pub fn toggle(&self) {
        if self.window.is_visible() {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn open(&self) {
        self.sync_overview_blur();

        let had_query = !self.search_entry.text().is_empty();
        *self.all_apps.borrow_mut() = load_installed_apps();
        self.clear_btn.set_visible(false);
        if had_query {
            // `set_text("")` otomatis memicu `connect_changed` -> `apply_filter("")` sekali saja
            self.search_entry.set_text("");
        } else {
            self.apply_filter("");
        }

        self.root_overlay.remove_css_class("open");
        self.window.present();

        let root = self.root_overlay.clone();
        let entry = self.search_entry.clone();
        glib::idle_add_local_once(move || {
            root.add_css_class("open");
            entry.grab_focus();
        });
    }

    pub fn close(&self) {
        self.root_overlay.remove_css_class("open");
        self.window.set_visible(false);
        // Bebaskan ubin & tekstur ikon 64px saat launcher tertutup agar RAM tetap rendah
        while let Some(child) = self.pages_stack.first_child() {
            self.pages_stack.remove(&child);
        }
        self.all_apps.borrow_mut().clear();
        self.filtered.borrow_mut().clear();
    }

    /// Sinkronkan tekstur blur backdrop gaya Niri Overview (di-cache per path wallpaper).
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

    pub fn set_reduced_motion(&self, reduced: bool) {
        motion::set_class(&self.window, "reduced-motion", reduced);
        self.pages_stack
            .set_transition_duration(if reduced { 0 } else { motion::dur(260) });
    }

    fn grid_dims(&self) -> (usize, usize) {
        let cols = self.settings.borrow().launcher_cols.clamp(4, 9);
        let cols = if cols == 0 { DEFAULT_COLS } else { cols };
        (cols, cols * ROWS)
    }

    fn page_count(&self) -> usize {
        let (_, per_page) = self.grid_dims();
        let len = self.filtered.borrow().len();
        len.div_ceil(per_page).max(1)
    }

    fn step_page(&self, delta: isize) {
        let total = self.page_count();
        if total <= 1 {
            return;
        }
        let cur = self.page.get() as isize;
        let next = (cur + delta).clamp(0, (total - 1) as isize) as usize;
        self.go_to_page(next);
    }

    fn go_to_page(&self, next: usize) {
        let total = self.page_count();
        let clamped = next.min(total.saturating_sub(1));
        if clamped == self.page.get() {
            return;
        }
        self.page.set(clamped);
        let dur = if motion::reduced_motion() {
            0
        } else {
            motion::dur(260)
        };
        self.pages_stack.set_transition_duration(dur);
        self.pages_stack
            .set_transition_type(StackTransitionType::SlideLeftRight);
        self.pages_stack
            .set_visible_child_name(&format!("page-{clamped}"));
        self.render_dots(total, clamped);
    }

    fn apply_filter(&self, query: &str) {
        let q = query.trim().to_ascii_lowercase();
        let matched: Vec<AppEntry> = self
            .all_apps
            .borrow()
            .iter()
            .filter(|a| q.is_empty() || a.search_blob.contains(&q))
            .cloned()
            .collect();

        *self.filtered.borrow_mut() = matched;
        self.page.set(0);
        self.rebuild_pages();
    }

    fn rebuild_pages(&self) {
        // Nonaktifkan transisi saat membangun ulang daftar hasil pencarian agar instan
        self.pages_stack
            .set_transition_type(StackTransitionType::None);

        while let Some(child) = self.pages_stack.first_child() {
            self.pages_stack.remove(&child);
        }

        let items = self.filtered.borrow().clone();
        if items.is_empty() {
            let empty_grid = Grid::builder()
                .halign(Align::Center)
                .valign(Align::Center)
                .build();
            let empty = Label::builder()
                .label("Tidak ada aplikasi yang cocok")
                .halign(Align::Center)
                .valign(Align::Center)
                .css_classes(["launcher-empty"])
                .build();
            empty_grid.attach(&empty, 0, 0, 1, 1);
            self.pages_stack.add_named(&empty_grid, Some("page-0"));
            self.pages_stack.set_visible_child_name("page-0");
            self.render_dots(1, 0);
            return;
        }

        let (cols, per_page) = self.grid_dims();
        let total_pages = self.page_count();
        for p in 0..total_pages {
            let grid = Grid::builder()
                .column_homogeneous(true)
                .row_homogeneous(true)
                .column_spacing(22)
                .row_spacing(18)
                .halign(Align::Center)
                .valign(Align::Center)
                .css_classes(["launcher-grid"])
                .build();

            let start = p * per_page;
            let end = (start + per_page).min(items.len());
            for (idx, entry) in items[start..end].iter().enumerate() {
                let col = (idx % cols) as i32;
                let row = (idx / cols) as i32;
                let tile = self.build_app_tile(entry);
                grid.attach(&tile, col, row, 1, 1);
            }

            self.pages_stack
                .add_named(&grid, Some(&format!("page-{p}")));
        }

        self.pages_stack.set_visible_child_name("page-0");
        self.pages_stack
            .set_transition_type(StackTransitionType::SlideLeftRight);
        self.render_dots(total_pages, 0);
    }

    fn build_app_tile(&self, entry: &AppEntry) -> Button {
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();

        let icon = Image::builder()
            .pixel_size(64)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["launcher-app-icon"])
            .build();

        if let Some(gicon) = entry.info.icon() {
            icons::apply_app_gicon(&icon, &gicon, 64);
        } else {
            icon.set_icon_name(Some("application-x-executable"));
        }

        let icon_frame = Box::builder()
            .width_request(76)
            .height_request(76)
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
            .width_request(132)
            .height_request(120)
            .can_focus(false)
            .tooltip_text(&entry.name)
            .css_classes(["launcher-tile"])
            .build();

        let this = self.clone();
        let entry_click = entry.clone();
        btn.connect_clicked(move |_| {
            this.launch_app(&entry_click);
        });

        // Klik kanan pada ubin aplikasi: Buka / Pin ke Dock
        let this_ctx = self.clone();
        let entry_ctx = entry.clone();
        context_menu::attach_right_click(&btn, move |target, _, _| {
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
                items.push(MenuItem::action("window-pin", "Unpin dari Dock", move || {
                    d.unpin_app(&id);
                }));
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

        btn
    }

    fn render_dots(&self, total: usize, current: usize) {
        while let Some(child) = self.dots_box.first_child() {
            self.dots_box.remove(&child);
        }

        if total <= 1 {
            self.dots_box.set_visible(false);
            return;
        }
        self.dots_box.set_visible(true);

        for idx in 0..total {
            let dot = Button::builder()
                .can_focus(false)
                .tooltip_text(format!("Halaman {}", idx + 1))
                .css_classes(if idx == current {
                    vec!["launcher-dot", "active"]
                } else {
                    vec!["launcher-dot"]
                })
                .build();

            let this = self.clone();
            dot.connect_clicked(move |_| {
                this.go_to_page(idx);
            });

            self.dots_box.append(&dot);
        }
    }

    fn launch_app(&self, entry: &AppEntry) {
        let _ = entry.info.launch(&[], gio::AppLaunchContext::NONE);
        if self.settings.borrow().launcher_close_on_launch {
            self.close();
        }
    }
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
        let desc = info.description().map(|s| s.to_string()).unwrap_or_default();
        let icon_name = info
            .icon()
            .and_then(|g| g.downcast::<gio::ThemedIcon>().ok())
            .and_then(|t| t.names().first().map(|s| s.to_string()));

        let search_blob = format!(
            "{} {} {} {}",
            key,
            app_id.to_ascii_lowercase(),
            bin.to_ascii_lowercase(),
            desc.to_ascii_lowercase()
        );

        apps.push(AppEntry {
            info,
            name,
            search_blob,
            app_id,
            bin,
            icon_name,
        });
    }

    apps.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    apps
}
