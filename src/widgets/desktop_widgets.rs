use crate::motion;
use crate::settings::Settings;
use crate::widgets::avatar::AvatarView;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, Button, EventControllerKey, Fixed,
    GestureClick, GestureDrag, Image, Label, Orientation, Overlay, ProgressBar, Revealer,
    RevealerTransitionType, TextView,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetKind {
    Clock,
    Battery,
    Usage,
    Calendar,
    User,
    Notes,
    Uptime,
    Cloud,
}

impl WidgetKind {
    pub const ALL: [Self; 8] = [
        Self::Clock,
        Self::Battery,
        Self::Usage,
        Self::Calendar,
        Self::User,
        Self::Notes,
        Self::Uptime,
        Self::Cloud,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Clock => "Jam",
            Self::Battery => "Baterai",
            Self::Usage => "CPU & RAM",
            Self::Calendar => "Kalender",
            Self::User => "Profil",
            Self::Notes => "Catatan",
            Self::Uptime => "Uptime",
            Self::Cloud => "Cloud",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Clock => "preferences-system-time-symbolic",
            Self::Battery => "battery-good-symbolic",
            Self::Usage => "utilities-system-monitor-symbolic",
            Self::Calendar => "x-office-calendar-symbolic",
            Self::User => "avatar-default-symbolic",
            Self::Notes => "accessories-text-editor-symbolic",
            Self::Uptime => "preferences-system-time-symbolic",
            Self::Cloud => "folder-remote-symbolic",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WidgetInstance {
    pub id: u64,
    pub kind: WidgetKind,
    pub x: f64,
    pub y: f64,
    #[serde(default = "default_scale")]
    pub scale: f64,
    #[serde(default)]
    pub style: u8,
    #[serde(default)]
    pub text: Option<String>,
}

fn default_scale() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WidgetStore {
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    items: Vec<WidgetInstance>,
}

fn default_true() -> bool {
    true
}

impl Default for WidgetStore {
    fn default() -> Self {
        Self {
            enabled: true,
            items: default_widgets(),
        }
    }
}

pub fn default_widgets() -> Vec<WidgetInstance> {
    vec![
        WidgetInstance {
            id: 1,
            kind: WidgetKind::Clock,
            x: 60.0,
            y: 84.0,
            scale: 1.0,
            style: 0,
            text: None,
        },
        WidgetInstance {
            id: 2,
            kind: WidgetKind::Usage,
            x: 60.0,
            y: 228.0,
            scale: 1.0,
            style: 0,
            text: None,
        },
        WidgetInstance {
            id: 3,
            kind: WidgetKind::Battery,
            x: 276.0,
            y: 228.0,
            scale: 1.0,
            style: 0,
            text: None,
        },
    ]
}

fn store_path() -> Option<PathBuf> {
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("dawnshell/desktop-widgets.json"))
}

fn load_store() -> WidgetStore {
    let Some(p) = store_path() else {
        return WidgetStore::default();
    };
    let Ok(txt) = fs::read_to_string(p) else {
        return WidgetStore::default();
    };
    serde_json::from_str(&txt).unwrap_or_default()
}

fn save_store(store: &WidgetStore) {
    let Some(p) = store_path() else {
        return;
    };
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(store) {
        let _ = fs::write(p, json);
    }
}

struct LiveBinding {
    update: std::boxed::Box<dyn Fn(&LiveMetrics)>,
}

struct LiveMetrics {
    time_hm: String,
    time_h: String,
    time_m: String,
    date_full: String,
    day_num: String,
    month_name: String,
    weekday_name: String,
    hour_f: f64,
    min_f: f64,
    sec_f: f64,
    sec_frac: f64,
    cpu_pct: i32,
    ram_pct: i32,
    bat_pct: Option<(i32, bool)>,
    uptime: String,
}

#[derive(Default)]
struct CpuPrev {
    total: u64,
    idle: u64,
}

const SCALE_STEPS: [f64; 6] = [0.75, 0.88, 1.0, 1.15, 1.30, 1.45];

fn scale_step_index(scale: f64) -> usize {
    SCALE_STEPS
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| ((*a - scale).abs()).partial_cmp(&(*b - scale).abs()).unwrap())
        .map(|(i, _)| i)
        .unwrap_or(2)
}

fn apply_scale_class(widget: &Box, scale: f64) {
    let idx = scale_step_index(scale);
    for i in 0..SCALE_STEPS.len() {
        motion::set_class(widget, &format!("dw-scale-{i}"), i == idx);
    }
}

/// Sistem Widget Desktop + Redactor 100% Native Rust GTK4 (model Serpantinum `WidgetRedactor.qml`):
/// - **Mode normal (`!editing`)**: `Layer::Bottom` dengan **empty input region** sehingga 100% click-through
///   (menu klik kanan desktop tetap langsung masuk ke `DesktopHandle` tanpa pernah terhalang!)
/// - **Mode Redactor (`editing`)**: drag ditangani di `fixed` (koordinat statis layar, **0 flickering**),
///   toolbar mengambang di atas (`Tambah`, `Gaya`, `− / +`, `Hapus`, `Selesai`) terpisah dari area deselect
/// - **0 subprocess**: baca langsung `/proc/stat`, `/proc/meminfo`, `/proc/uptime`, `/sys/class/power_supply`
/// - **1 timer gabungan ringan** tiap 2 detik.
#[derive(Clone)]
pub struct DesktopWidgets {
    window: ApplicationWindow,
    root_overlay: Overlay,
    fixed: Fixed,
    toolbar: Box,
    add_revealer: Revealer,
    style_btn: Button,
    scale_dn_btn: Button,
    scale_up_btn: Button,
    del_btn: Button,
    store: Rc<RefCell<WidgetStore>>,
    selected_id: Rc<Cell<Option<u64>>>,
    editing: Rc<Cell<bool>>,
    bindings: Rc<RefCell<Vec<LiveBinding>>>,
    widgets_map: Rc<RefCell<Vec<(u64, Box)>>>,
    settings: Rc<RefCell<Settings>>,
    cpu_prev: Rc<RefCell<CpuPrev>>,
    dirty_notes: Rc<Cell<bool>>,
}

impl DesktopWidgets {
    pub fn new(app: &Application, settings: Rc<RefCell<Settings>>) -> Self {
        let store = Rc::new(RefCell::new(load_store()));
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["dw-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-widgets");
        window.set_layer(Layer::Bottom);
        window.set_keyboard_mode(KeyboardMode::None);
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
            .css_classes(["dw-canvas"])
            .build();

        let fixed = Fixed::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .can_target(true)
            .build();
        root_overlay.set_child(Some(&fixed));

        // Toolbar Redactor mengambang di atas (hanya tampil saat Edit Mode)
        let toolbar = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .halign(Align::Center)
            .valign(Align::Start)
            .margin_top(48)
            .visible(false)
            .css_classes(["dw-toolbar"])
            .build();

        let make_tool_btn = |icon: &str, label: &str, class: Option<&str>| {
            let inner = Box::new(Orientation::Horizontal, 6);
            inner.append(&Image::builder().icon_name(icon).pixel_size(14).build());
            inner.append(&Label::new(Some(label)));
            let mut classes = vec!["dw-tool-btn"];
            if let Some(c) = class {
                classes.push(c);
            }
            Button::builder()
                .child(&inner)
                .can_focus(false)
                .css_classes(classes)
                .build()
        };

        let add_btn = make_tool_btn("list-add-symbolic", "Tambah", None);
        let style_btn = make_tool_btn("object-flip-horizontal-symbolic", "Gaya", None);
        let scale_dn_btn = make_tool_btn("zoom-out-symbolic", "−", None);
        let scale_up_btn = make_tool_btn("zoom-in-symbolic", "+", None);
        let del_btn = make_tool_btn("user-trash-symbolic", "Hapus", Some("danger"));
        let done_btn = make_tool_btn("object-select-symbolic", "Selesai", Some("primary"));

        toolbar.append(&add_btn);
        toolbar.append(&style_btn);
        toolbar.append(&scale_dn_btn);
        toolbar.append(&scale_up_btn);
        toolbar.append(&del_btn);
        toolbar.append(&done_btn);
        root_overlay.add_overlay(&toolbar);

        // Popup menu pilih widget baru
        let add_revealer = Revealer::builder()
            .transition_type(RevealerTransitionType::SlideDown)
            .transition_duration(180)
            .reveal_child(false)
            .halign(Align::Center)
            .valign(Align::Start)
            .margin_top(100)
            .can_target(true)
            .build();
        let add_menu = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .css_classes(["dw-add-menu"])
            .build();
        add_revealer.set_child(Some(&add_menu));
        root_overlay.add_overlay(&add_revealer);

        window.set_child(Some(&root_overlay));

        let dw = Self {
            window: window.clone(),
            root_overlay: root_overlay.clone(),
            fixed: fixed.clone(),
            toolbar,
            add_revealer: add_revealer.clone(),
            style_btn: style_btn.clone(),
            scale_dn_btn: scale_dn_btn.clone(),
            scale_up_btn: scale_up_btn.clone(),
            del_btn: del_btn.clone(),
            store,
            selected_id: Rc::new(Cell::new(None)),
            editing: Rc::new(Cell::new(false)),
            bindings: Rc::new(RefCell::new(Vec::new())),
            widgets_map: Rc::new(RefCell::new(Vec::new())),
            settings,
            cpu_prev: Rc::new(RefCell::new(CpuPrev::default())),
            dirty_notes: Rc::new(Cell::new(false)),
        };

        // Pastikan di mode normal seluruh area window click-through ke desktop di bawahnya
        {
            let d = dw.clone();
            window.connect_map(move |_| {
                d.update_input_region();
            });
            let d2 = dw.clone();
            window.connect_default_width_notify(move |_| d2.update_input_region());
        }

        // Isi tombol daftar widget di menu "+ Tambah"
        for kind in WidgetKind::ALL {
            let btn = make_tool_btn(kind.icon(), kind.label(), None);
            let d = dw.clone();
            btn.connect_clicked(move |_| {
                d.add_widget(kind);
                d.add_revealer.set_reveal_child(false);
            });
            add_menu.append(&btn);
        }

        // Toolbar handlers (terpisah dari `fixed`, sehingga klik toolbar tidak pernah membatalkan pilihan!)
        {
            let rev = add_revealer.clone();
            add_btn.connect_clicked(move |_| {
                rev.set_reveal_child(!rev.reveals_child());
            });
        }
        {
            let d = dw.clone();
            style_btn.connect_clicked(move |_| d.cycle_selected_style());
        }
        {
            let d = dw.clone();
            scale_dn_btn.connect_clicked(move |_| d.nudge_selected_scale(-1));
        }
        {
            let d = dw.clone();
            scale_up_btn.connect_clicked(move |_| d.nudge_selected_scale(1));
        }
        {
            let d = dw.clone();
            del_btn.connect_clicked(move |_| d.delete_selected());
        }
        {
            let d = dw.clone();
            done_btn.connect_clicked(move |_| d.set_edit_mode(false));
        }

        // Drag & pilih widget **DI `fixed` (koordinat statis layar)** — 100% BEBAS FLICKER!
        {
            let drag = GestureDrag::builder().button(1).build();
            let active_drag: Rc<Cell<Option<(u64, f64, f64)>>> = Rc::new(Cell::new(None));
            let did_move = Rc::new(Cell::new(false));
            {
                let d = dw.clone();
                let ad = active_drag.clone();
                let dm = did_move.clone();
                drag.connect_drag_begin(move |_, x, y| {
                    if !d.editing.get() {
                        ad.set(None);
                        return;
                    }
                    d.add_revealer.set_reveal_child(false);
                    dm.set(false);
                    if let Some((wid, sx, sy)) = d.hit_test_widget(x, y) {
                        d.select(Some(wid));
                        ad.set(Some((wid, sx, sy)));
                    } else {
                        d.select(None);
                        ad.set(None);
                    }
                });
            }
            {
                let d = dw.clone();
                let ad = active_drag.clone();
                let dm = did_move.clone();
                drag.connect_drag_update(move |_, ox, oy| {
                    let Some((wid, sx, sy)) = ad.get() else {
                        return;
                    };
                    if ox.abs() > 2.0 || oy.abs() > 2.0 {
                        dm.set(true);
                    }
                    let max_x = (d.fixed.width() as f64 - 80.0).max(0.0);
                    let max_y = (d.fixed.height() as f64 - 48.0).max(0.0);
                    // Snap rapi ke grid 12px dalam koordinat statis layar
                    let nx = (((sx + ox) / 12.0).round() * 12.0).clamp(0.0, max_x);
                    let ny = (((sy + oy) / 12.0).round() * 12.0).clamp(0.0, max_y);

                    if let Some((_, wrap)) = d.widgets_map.borrow().iter().find(|(id, _)| *id == wid) {
                        d.fixed.move_(wrap, nx, ny);
                    }
                    if let Some(it) = d.store.borrow_mut().items.iter_mut().find(|i| i.id == wid) {
                        it.x = nx;
                        it.y = ny;
                    }
                });
            }
            {
                let d = dw.clone();
                let ad = active_drag.clone();
                let dm = did_move.clone();
                drag.connect_drag_end(move |_, _, _| {
                    if ad.take().is_some() && dm.replace(false) {
                        save_store(&d.store.borrow());
                    }
                });
            }
            fixed.add_controller(drag);
        }

        // Klik sederhana di ruang kosong `fixed` menutup menu "+ Tambah" & deselect
        {
            let d = dw.clone();
            let click = GestureClick::builder().button(1).build();
            click.connect_pressed(move |_, _, x, y| {
                if !d.editing.get() {
                    return;
                }
                d.add_revealer.set_reveal_child(false);
                if let Some((wid, _, _)) = d.hit_test_widget(x, y) {
                    d.select(Some(wid));
                } else {
                    d.select(None);
                }
            });
            fixed.add_controller(click);
        }

        // Esc untuk simpan & keluar dari Redactor mode
        {
            let key = EventControllerKey::new();
            key.set_propagation_phase(gtk::PropagationPhase::Capture);
            let d = dw.clone();
            key.connect_key_pressed(move |_, k, _, _| {
                if !d.editing.get() {
                    return glib::Propagation::Proceed;
                }
                match k {
                    gdk::Key::Escape => {
                        d.set_edit_mode(false);
                        glib::Propagation::Stop
                    }
                    gdk::Key::Delete if d.selected_id.get().is_some() => {
                        d.delete_selected();
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                }
            });
            window.add_controller(key);
        }

        dw.rebuild();
        dw.select(None);
        dw.sync_visibility();
        dw.start_timer();

        // Sinkronkan input_region setiap pass layout agar klik tidak terpotong saat ukuran layar berubah
        let dw_layout = dw.clone();
        window.connect_realize(move |win| {
            if let Some(surface) = win.surface() {
                let d = dw_layout.clone();
                surface.connect_layout(move |_, _, _| {
                    d.update_input_region();
                });
            }
        });

        dw
    }

    /// Update input region Wayland:
    /// - Mode normal (`!editing`): kosong (0x0) sehingga seluruh klik kanan/kiri langsung menembus ke desktop!
    /// - Mode Redactor (`editing`): penuh seluruh layar agar semua widget & toolbar bisa diklik/digeser.
    fn update_input_region(&self) {
        let Some(native) = self.window.native() else {
            return;
        };
        let Some(surface) = native.surface() else {
            return;
        };
        if self.editing.get() {
            let w = self.window.width().max(1);
            let h = self.window.height().max(1);
            let rect = cairo::RectangleInt::new(0, 0, w, h);
            let full = cairo::Region::create_rectangle(&rect);
            surface.set_input_region(&full);
        } else {
            let empty = cairo::Region::create();
            surface.set_input_region(&empty);
        }
    }

    fn hit_test_widget(&self, x: f64, y: f64) -> Option<(u64, f64, f64)> {
        let pt = gtk::graphene::Point::new(x as f32, y as f32);
        // Cek dari widget teratas (paling akhir di list = z-order paling depan)
        for (wid, wrap) in self.widgets_map.borrow().iter().rev() {
            if let Some(bounds) = wrap.compute_bounds(&self.fixed) {
                if bounds.contains_point(&pt) {
                    if let Some(it) = self.store.borrow().items.iter().find(|i| i.id == *wid) {
                        return Some((*wid, it.x, it.y));
                    }
                }
            }
        }
        None
    }

    pub fn toggle_edit_mode(&self) {
        self.set_edit_mode(!self.editing.get());
    }

    pub fn set_edit_mode(&self, edit: bool) {
        if self.editing.replace(edit) == edit {
            return;
        }
        motion::set_class(&self.root_overlay, "editing", edit);
        self.toolbar.set_visible(edit);
        self.add_revealer.set_reveal_child(false);

        if edit {
            self.window.set_layer(Layer::Overlay);
            self.window.set_keyboard_mode(KeyboardMode::Exclusive);
            self.window.set_visible(true);
            self.window.present();
            self.update_input_region();
            let this = self.clone();
            glib::idle_add_local_once(move || this.update_input_region());
        } else {
            self.select(None);
            save_store(&self.store.borrow());
            self.dirty_notes.set(false);
            self.window.set_layer(Layer::Bottom);
            self.window.set_keyboard_mode(KeyboardMode::None);
            self.update_input_region();
            self.sync_visibility();
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        {
            let mut st = self.store.borrow_mut();
            st.enabled = enabled;
            save_store(&st);
        }
        self.sync_visibility();
    }

    pub fn is_enabled(&self) -> bool {
        self.store.borrow().enabled
    }

    pub fn reset_default(&self) {
        {
            let mut st = self.store.borrow_mut();
            st.items = default_widgets();
            st.enabled = true;
            save_store(&st);
        }
        self.selected_id.set(None);
        self.rebuild();
        self.sync_visibility();
    }

    pub fn refresh_theme_and_avatar(&self) {
        self.rebuild();
    }

    fn sync_visibility(&self) {
        let vis = self.editing.get() || self.store.borrow().enabled;
        self.window.set_visible(vis);
    }

    fn select(&self, id: Option<u64>) {
        self.selected_id.set(id);
        let has_sel = id.is_some();
        self.style_btn.set_sensitive(has_sel);
        self.scale_dn_btn.set_sensitive(has_sel);
        self.scale_up_btn.set_sensitive(has_sel);
        self.del_btn.set_sensitive(has_sel);
        for (wid, container) in self.widgets_map.borrow().iter() {
            motion::set_class(container, "selected", Some(*wid) == id);
        }
    }

    fn add_widget(&self, kind: WidgetKind) {
        let next_id = self
            .store
            .borrow()
            .items
            .iter()
            .map(|i| i.id)
            .max()
            .unwrap_or(0)
            + 1;
        let offset = ((next_id % 6) as f64) * 32.0;
        {
            let mut st = self.store.borrow_mut();
            st.items.push(WidgetInstance {
                id: next_id,
                kind,
                x: 240.0 + offset,
                y: 168.0 + offset,
                scale: 1.0,
                style: 0,
                text: if kind == WidgetKind::Notes {
                    Some("Tulis catatan singkat di sini...".to_string())
                } else {
                    None
                },
            });
            save_store(&st);
        }
        self.rebuild();
        self.select(Some(next_id));
    }

    fn cycle_selected_style(&self) {
        let Some(id) = self.selected_id.get() else {
            return;
        };
        {
            let mut st = self.store.borrow_mut();
            if let Some(item) = st.items.iter_mut().find(|i| i.id == id) {
                let max = match item.kind {
                    WidgetKind::Clock => 4,
                    _ => 2,
                };
                item.style = (item.style + 1) % max;
            }
            save_store(&st);
        }
        self.rebuild();
        self.select(Some(id));
    }

    fn nudge_selected_scale(&self, step_delta: isize) {
        let Some(id) = self.selected_id.get() else {
            return;
        };
        let new_scale = {
            let mut st = self.store.borrow_mut();
            let Some(item) = st.items.iter_mut().find(|i| i.id == id) else {
                return;
            };
            let idx = (scale_step_index(item.scale) as isize + step_delta)
                .clamp(0, (SCALE_STEPS.len() - 1) as isize) as usize;
            item.scale = SCALE_STEPS[idx];
            let s = item.scale;
            save_store(&st);
            s
        };
        if let Some((_, wrap)) = self.widgets_map.borrow().iter().find(|(wid, _)| *wid == id) {
            apply_scale_class(wrap, new_scale);
        }
    }

    fn delete_selected(&self) {
        let Some(id) = self.selected_id.get() else {
            return;
        };
        {
            let mut st = self.store.borrow_mut();
            st.items.retain(|i| i.id != id);
            save_store(&st);
        }
        self.selected_id.set(None);
        self.rebuild();
        self.select(None);
    }

    fn rebuild(&self) {
        while let Some(child) = self.fixed.first_child() {
            self.fixed.remove(&child);
        }
        self.bindings.borrow_mut().clear();
        self.widgets_map.borrow_mut().clear();

        let items = self.store.borrow().items.clone();
        for inst in items {
            let (wrapper, binding) = self.build_widget_instance(&inst);
            apply_scale_class(&wrapper, inst.scale);
            self.fixed.put(&wrapper, inst.x, inst.y);
            self.widgets_map.borrow_mut().push((inst.id, wrapper));
            if let Some(b) = binding {
                self.bindings.borrow_mut().push(b);
            }
        }
        self.select(self.selected_id.get());
        self.update_all_live();
    }

    fn build_widget_instance(&self, inst: &WidgetInstance) -> (Box, Option<LiveBinding>) {
        let wrapper = Box::builder()
            .orientation(Orientation::Vertical)
            .css_classes(["dw-item"])
            .build();

        let (inner, binding) = match inst.kind {
            WidgetKind::Clock => build_clock_face(inst.style),
            WidgetKind::Battery => build_battery_face(inst.style),
            WidgetKind::Usage => build_usage_face(inst.style),
            WidgetKind::Calendar => build_calendar_face(inst.style),
            WidgetKind::User => (build_user_face(&self.settings.borrow(), inst.style), None),
            WidgetKind::Notes => (
                build_notes_face(
                    inst.id,
                    inst.text.clone(),
                    self.store.clone(),
                    self.dirty_notes.clone(),
                ),
                None,
            ),
            WidgetKind::Uptime => build_uptime_face(inst.style),
            WidgetKind::Cloud => build_cloud_face(),
        };
        wrapper.append(&inner);
        (wrapper, binding)
    }

    fn start_timer(&self) {
        let this = self.clone();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            if this.dirty_notes.replace(false) {
                save_store(&this.store.borrow());
            }
            if this.window.is_visible() {
                this.update_all_live();
            }
            glib::ControlFlow::Continue
        });
    }

    fn update_all_live(&self) {
        if self.bindings.borrow().is_empty() {
            return;
        }
        let metrics = read_live_metrics(
            &mut self.cpu_prev.borrow_mut(),
            self.settings.borrow().clock_24h,
        );
        for b in self.bindings.borrow().iter() {
            (b.update)(&metrics);
        }
    }
}

fn hex_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (1.0, 1.0, 1.0);
    }
    let b = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(255) as f64 / 255.0;
    (b(0), b(2), b(4))
}

/// Canvas analog orbital: cincin menit, jarum jam/menit/detik, inti matahari
/// aksen + bintang deterministik. Digambar ulang 1x/detik (ringan).
type AnalogState = Rc<Cell<(f64, f64, f64)>>;
pub(crate) fn build_analog_canvas(size: i32) -> (gtk::DrawingArea, AnalogState) {
    let state = Rc::new(Cell::new((0.0f64, 0.0f64, 0.0f64))); // h, m, s
    let area = gtk::DrawingArea::builder()
        .width_request(size)
        .height_request(size)
        .css_classes(["dw-clock-analog"])
        .build();
    let st = state.clone();
    area.set_draw_func(move |_, cr, w, h| {
        let (hh, mm, ss) = st.get();
        let pal = crate::theme::current_palette();
        let (ar, ag, ab) = hex_rgb(pal.accent);
        let (tr, tg, tb) = hex_rgb(pal.text);
        let cx = w as f64 / 2.0;
        let cy = h as f64 / 2.0;
        let r = (w.min(h) as f64) / 2.0 - 4.0;
        // halo matahari
        let halo = cairo::RadialGradient::new(cx, cy, 0.0, cx, cy, r);
        halo.add_color_stop_rgba(0.0, ar, ag, ab, 0.34);
        halo.add_color_stop_rgba(0.55, ar, ag, ab, 0.10);
        halo.add_color_stop_rgba(1.0, ar, ag, ab, 0.0);
        cr.set_source(&halo).ok();
        cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
        // bintang deterministik
        for i in 0..36u32 {
            let seed = (i.wrapping_mul(2654435761) >> 8) as f64;
            let ang = seed % std::f64::consts::TAU;
            let rad = r * (0.35 + ((seed / 7.0) % 0.6));
            let tw = 0.25 + 0.55 * ((ss * 0.9 + i as f64 * 1.7).sin() * 0.5 + 0.5);
            cr.set_source_rgba(tr, tg, tb, tw * 0.7);
            cr.arc(cx + rad * ang.cos(), cy + rad * ang.sin(), if i % 7 == 0 { 1.6 } else { 0.9 }, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        }
        // cincin luar + arc menit
        cr.set_line_width(2.0);
        cr.set_source_rgba(tr, tg, tb, 0.14);
        cr.arc(cx, cy, r - 2.0, 0.0, std::f64::consts::TAU);
        let _ = cr.stroke();
        cr.set_line_width(3.5);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_source_rgba(ar, ag, ab, 0.95);
        let mfrac = (mm + ss / 60.0) / 60.0;
        cr.arc(cx, cy, r - 2.0, -std::f64::consts::FRAC_PI_2, -std::f64::consts::FRAC_PI_2 + mfrac * std::f64::consts::TAU);
        let _ = cr.stroke();
        // tick jam
        for i in 0..12 {
            let a = i as f64 / 12.0 * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
            let (r1, r2) = if i % 3 == 0 { (r - 16.0, r - 8.0) } else { (r - 13.0, r - 8.0) };
            cr.set_line_width(if i % 3 == 0 { 3.0 } else { 1.6 });
            cr.set_source_rgba(tr, tg, tb, if i % 3 == 0 { 0.9 } else { 0.45 });
            cr.move_to(cx + r1 * a.cos(), cy + r1 * a.sin());
            cr.line_to(cx + r2 * a.cos(), cy + r2 * a.sin());
            let _ = cr.stroke();
        }
        let hand = |cr: &cairo::Context, frac: f64, len: f64, width: f64, rgba: (f64, f64, f64, f64)| {
            let a = frac * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
            cr.set_line_width(width);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.set_source_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
            cr.move_to(cx - len * 0.14 * a.cos(), cy - len * 0.14 * a.sin());
            cr.line_to(cx + len * a.cos(), cy + len * a.sin());
            let _ = cr.stroke();
        };
        hand(cr, ((hh % 12.0) + mm / 60.0) / 12.0, r * 0.52, 6.0, (tr, tg, tb, 0.96));
        hand(cr, (mm + ss / 60.0) / 60.0, r * 0.76, 4.0, (tr, tg, tb, 0.88));
        hand(cr, ss / 60.0, r * 0.84, 1.8, (ar, ag, ab, 1.0));
        // inti matahari
        let core = cairo::RadialGradient::new(cx, cy, 0.0, cx, cy, 9.0);
        core.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 1.0);
        core.add_color_stop_rgba(0.45, ar, ag, ab, 1.0);
        core.add_color_stop_rgba(1.0, ar, ag, ab, 0.0);
        cr.set_source(&core).ok();
        cr.arc(cx, cy, 9.0, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
    });
    (area, state)
}

fn clock_date_pill() -> Label {
    Label::builder()
        .label("")
        .halign(Align::Start)
        .css_classes(["dw-clock-date-pill"])
        .build()
}

fn clock_sec_bar() -> (Box, Box) {
    let track = Box::builder()
        .orientation(Orientation::Horizontal)
        .css_classes(["dw-clock-sec-track"])
        .build();
    let fill = Box::builder()
        .css_classes(["dw-clock-sec-fill"])
        .halign(Align::Start)
        .build();
    track.append(&fill);
    (track, fill)
}

fn build_clock_face(style: u8) -> (Box, Option<LiveBinding>) {
    use crate::motion::digit::DigitText;
    match style {
        // Gaya 1: stack raksasa — digit bergulir, halo bernapas, pill tanggal,
        // bar detik menyapu, titik kolon berdenyut.
        1 => {
            let root = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(2)
                .css_classes(["dw-clock-hero", "dw-clock-enter"])
                .build();
            let h_digits = DigitText::new("00", "dw-clock-stack-h", 620);
            let m_row = Box::new(Orientation::Horizontal, 10);
            let m_digits = DigitText::new("00", "dw-clock-stack-m", 620);
            let pulse = Label::builder()
                .label("●")
                .valign(Align::Center)
                .css_classes(["dw-clock-pulse"])
                .build();
            m_row.append(&m_digits.container);
            m_row.append(&pulse);
            let pill = clock_date_pill();
            let (track, fill) = clock_sec_bar();
            track.set_width_request(168);
            root.append(&h_digits.container);
            root.append(&m_row);
            root.append(&pill);
            root.append(&track);
            let binding = LiveBinding {
                update: std::boxed::Box::new(move |m| {
                    h_digits.set_text(&m.time_h);
                    m_digits.set_text(&m.time_m);
                    pill.set_label(&m.date_full.to_uppercase());
                    fill.set_width_request((168.0 * m.sec_frac).round() as i32);
                }),
            };
            (root, Some(binding))
        }
        // Gaya 2: kartu glass + analog orbital mini + digital bergulir.
        2 => {
            let card = Box::builder()
                .orientation(Orientation::Horizontal)
                .spacing(14)
                .css_classes(["dw-card", "dw-clock-card", "dw-clock-enter"])
                .build();
            let (analog, astate) = build_analog_canvas(92);
            let col = Box::new(Orientation::Vertical, 2);
            col.set_valign(Align::Center);
            let t_digits = DigitText::new("00:00", "dw-clock-card-time", 620);
            let pill = clock_date_pill();
            let (track, fill) = clock_sec_bar();
            track.set_width_request(132);
            col.append(&t_digits.container);
            col.append(&pill);
            col.append(&track);
            card.append(&analog);
            card.append(&col);
            let binding = LiveBinding {
                update: std::boxed::Box::new(move |m| {
                    t_digits.set_text(&m.time_hm);
                    pill.set_label(&m.date_full.to_uppercase());
                    fill.set_width_request((132.0 * m.sec_frac).round() as i32);
                    astate.set((m.hour_f, m.min_f, m.sec_f));
                    analog.queue_draw();
                }),
            };
            (card, Some(binding))
        }
        // Gaya 3: analog orbital penuh + digital kecil di bawahnya.
        3 => {
            let root = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(4)
                .css_classes(["dw-clock-enter"])
                .build();
            let (analog, astate) = build_analog_canvas(196);
            analog.set_halign(Align::Center);
            let t_digits = DigitText::new("00:00", "dw-clock-analog-time", 620);
            t_digits.container.set_halign(Align::Center);
            let pill = clock_date_pill();
            pill.set_halign(Align::Center);
            root.append(&analog);
            root.append(&t_digits.container);
            root.append(&pill);
            let binding = LiveBinding {
                update: std::boxed::Box::new(move |m| {
                    t_digits.set_text(&m.time_hm);
                    pill.set_label(&m.date_full.to_uppercase());
                    astate.set((m.hour_f, m.min_f, m.sec_f));
                    analog.queue_draw();
                }),
            };
            (root, Some(binding))
        }
        // Gaya 0: horizontal raksasa, kolon berdenyut, bar detik, pill tanggal.
        _ => {
            let root = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(4)
                .css_classes(["dw-clock-hero", "dw-clock-enter"])
                .build();
            let t_digits = DigitText::new("00:00", "dw-clock-time", 620);
            let pill = clock_date_pill();
            let (track, fill) = clock_sec_bar();
            track.set_width_request(220);
            root.append(&t_digits.container);
            root.append(&pill);
            root.append(&track);
            let binding = LiveBinding {
                update: std::boxed::Box::new(move |m| {
                    t_digits.set_text(&m.time_hm);
                    pill.set_label(&m.date_full.to_uppercase());
                    fill.set_width_request((220.0 * m.sec_frac).round() as i32);
                }),
            };
            (root, Some(binding))
        }
    }
}

fn build_battery_face(style: u8) -> (Box, Option<LiveBinding>) {
    if style == 1 {
        let pill = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .css_classes(["dw-card"])
            .build();
        let val = Label::builder()
            .label("--%")
            .css_classes(["dw-value"])
            .build();
        pill.append(&Image::builder().icon_name("battery-good-symbolic").pixel_size(18).build());
        pill.append(&val);
        let binding = LiveBinding {
            update: std::boxed::Box::new(move |m| {
                if let Some((pct, charging)) = m.bat_pct {
                    val.set_label(&format!("{pct}%{}", if charging { " ⚡" } else { "" }));
                } else {
                    val.set_label("AC");
                }
            }),
        };
        return (pill, Some(binding));
    }

    let card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(6)
        .width_request(186)
        .css_classes(["dw-card"])
        .build();
    card.append(
        &Label::builder()
            .label("BATERAI")
            .halign(Align::Start)
            .css_classes(["dw-title"])
            .build(),
    );
    let val = Label::builder()
        .label("--%")
        .halign(Align::Start)
        .css_classes(["dw-value"])
        .build();
    let bar = ProgressBar::builder()
        .fraction(0.0)
        .css_classes(["dw-bar"])
        .build();
    card.append(&val);
    card.append(&bar);

    let binding = LiveBinding {
        update: std::boxed::Box::new(move |m| {
            if let Some((pct, charging)) = m.bat_pct {
                let suffix = if charging { " • Charging" } else { "" };
                val.set_label(&format!("{pct}%{suffix}"));
                bar.set_fraction((pct as f64 / 100.0).clamp(0.0, 1.0));
                motion::set_class(&bar, "low", !charging && pct <= 20);
            } else {
                val.set_label("AC");
                bar.set_fraction(1.0);
            }
        }),
    };
    (card, Some(binding))
}

fn build_usage_face(style: u8) -> (Box, Option<LiveBinding>) {
    if style == 1 {
        let row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .css_classes(["dw-card"])
            .build();
        let val = Label::builder()
            .label("CPU --%  •  RAM --%")
            .css_classes(["dw-sub"])
            .build();
        row.append(&val);
        let binding = LiveBinding {
            update: std::boxed::Box::new(move |m| {
                val.set_label(&format!("CPU {}%  •  RAM {}%", m.cpu_pct, m.ram_pct));
            }),
        };
        return (row, Some(binding));
    }

    let card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(6)
        .width_request(196)
        .css_classes(["dw-card"])
        .build();
    card.append(
        &Label::builder()
            .label("SISTEM")
            .halign(Align::Start)
            .css_classes(["dw-title"])
            .build(),
    );
    let cpu_lbl = Label::builder()
        .label("CPU --%")
        .halign(Align::Start)
        .css_classes(["dw-sub"])
        .build();
    let cpu_bar = ProgressBar::builder().css_classes(["dw-bar"]).build();
    let ram_lbl = Label::builder()
        .label("RAM --%")
        .halign(Align::Start)
        .css_classes(["dw-sub"])
        .build();
    let ram_bar = ProgressBar::builder().css_classes(["dw-bar"]).build();
    card.append(&cpu_lbl);
    card.append(&cpu_bar);
    card.append(&ram_lbl);
    card.append(&ram_bar);

    let binding = LiveBinding {
        update: std::boxed::Box::new(move |m| {
            cpu_lbl.set_label(&format!("CPU {}%", m.cpu_pct));
            cpu_bar.set_fraction((m.cpu_pct as f64 / 100.0).clamp(0.0, 1.0));
            ram_lbl.set_label(&format!("RAM {}%", m.ram_pct));
            ram_bar.set_fraction((m.ram_pct as f64 / 100.0).clamp(0.0, 1.0));
        }),
    };
    (card, Some(binding))
}

fn build_calendar_face(style: u8) -> (Box, Option<LiveBinding>) {
    if style == 1 {
        let row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .valign(Align::Center)
            .css_classes(["dw-card"])
            .build();
        let day = Label::builder()
            .label("--")
            .css_classes(["dw-cal-day"])
            .build();
        let info = Box::new(Orientation::Vertical, 1);
        let wd = Label::builder()
            .label("")
            .halign(Align::Start)
            .css_classes(["dw-title"])
            .build();
        let mo = Label::builder()
            .label("")
            .halign(Align::Start)
            .css_classes(["dw-sub"])
            .build();
        info.append(&wd);
        info.append(&mo);
        row.append(&day);
        row.append(&info);
        let binding = LiveBinding {
            update: std::boxed::Box::new(move |m| {
                day.set_label(&m.day_num);
                wd.set_label(&m.weekday_name.to_uppercase());
                mo.set_label(&m.month_name);
            }),
        };
        return (row, Some(binding));
    }

    let card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(2)
        .width_request(154)
        .css_classes(["dw-card"])
        .build();
    let weekday = Label::builder()
        .label("")
        .halign(Align::Start)
        .css_classes(["dw-title"])
        .build();
    let day = Label::builder()
        .label("--")
        .halign(Align::Start)
        .css_classes(["dw-cal-day"])
        .build();
    let month = Label::builder()
        .label("")
        .halign(Align::Start)
        .css_classes(["dw-sub"])
        .build();
    card.append(&weekday);
    card.append(&day);
    card.append(&month);

    let binding = LiveBinding {
        update: std::boxed::Box::new(move |m| {
            weekday.set_label(&m.weekday_name.to_uppercase());
            day.set_label(&m.day_num);
            month.set_label(&m.month_name);
        }),
    };
    (card, Some(binding))
}

fn build_user_face(s: &Settings, style: u8) -> Box {
    let av = AvatarView::new(if style == 1 { 56 } else { 42 }, s.profile_avatar.as_deref());
    let name = s
        .profile_name
        .clone()
        .filter(|n| !n.trim().is_empty())
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_else(|| "User".to_string());

    if style == 1 {
        let card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .halign(Align::Center)
            .css_classes(["dw-card"])
            .build();
        av.area.set_halign(Align::Center);
        card.append(&av.area);
        card.append(
            &Label::builder()
                .label(&name)
                .halign(Align::Center)
                .css_classes(["dw-value"])
                .build(),
        );
        return card;
    }

    let card = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(12)
        .valign(Align::Center)
        .css_classes(["dw-card"])
        .build();
    let col = Box::new(Orientation::Vertical, 1);
    col.append(
        &Label::builder()
            .label("SELAMAT DATANG")
            .halign(Align::Start)
            .css_classes(["dw-title"])
            .build(),
    );
    col.append(
        &Label::builder()
            .label(&name)
            .halign(Align::Start)
            .css_classes(["dw-value"])
            .build(),
    );
    card.append(&av.area);
    card.append(&col);
    card
}

fn build_notes_face(
    id: u64,
    text: Option<String>,
    store: Rc<RefCell<WidgetStore>>,
    dirty_notes: Rc<Cell<bool>>,
) -> Box {
    let card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(6)
        .width_request(230)
        .height_request(130)
        .css_classes(["dw-card"])
        .build();
    card.append(
        &Label::builder()
            .label("CATATAN")
            .halign(Align::Start)
            .css_classes(["dw-title"])
            .build(),
    );
    let tv = TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .hexpand(true)
        .vexpand(true)
        .css_classes(["dw-note-text"])
        .build();
    let buf = tv.buffer();
    buf.set_text(text.as_deref().unwrap_or(""));
    buf.connect_changed(move |b| {
        let start = b.start_iter();
        let end = b.end_iter();
        let val = b.text(&start, &end, false).to_string();
        if let Some(it) = store.borrow_mut().items.iter_mut().find(|i| i.id == id) {
            it.text = Some(val);
        }
        dirty_notes.set(true);
    });
    card.append(&tv);
    card
}

fn build_cloud_face() -> (Box, Option<LiveBinding>) {
    let card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(4)
        .width_request(196)
        .css_classes(["dw-card"])
        .build();
    let head = Box::new(Orientation::Horizontal, 6);
    head.append(
        &Image::builder()
            .icon_name("folder-remote-symbolic")
            .pixel_size(14)
            .build(),
    );
    head.append(
        &Label::builder()
            .label("GOOGLE DRIVE")
            .halign(Align::Start)
            .css_classes(["dw-title"])
            .build(),
    );
    let val = Label::builder()
        .label("--")
        .halign(Align::Start)
        .css_classes(["dw-sub"])
        .build();
    let sub = Label::builder()
        .label("")
        .halign(Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(24)
        .css_classes(["dw-title"])
        .build();
    card.append(&head);
    card.append(&val);
    card.append(&sub);

    let tick_count = Rc::new(Cell::new(0u32));
    let binding = LiveBinding {
        update: std::boxed::Box::new(move |_| {
            let n = tick_count.get();
            tick_count.set(n.wrapping_add(1));
            // Perbarui status cloud hanya tiap ~15 tick (~30 dtk) agar 0 beban CPU
            if n.is_multiple_of(15) {
                let (connected, count, summary) = crate::cloud::status_summary();
                val.set_label(if connected { "Terhubung" } else { "Belum Login" });
                sub.set_label(&if count > 0 {
                    format!("{count} folder • {summary}")
                } else {
                    summary
                });
            }
        }),
    };
    (card, Some(binding))
}

fn build_uptime_face(style: u8) -> (Box, Option<LiveBinding>) {
    if style == 1 {
        let pill = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .css_classes(["dw-card"])
            .build();
        let val = Label::builder()
            .label("--")
            .css_classes(["dw-sub"])
            .build();
        pill.append(&Image::builder().icon_name("preferences-system-time-symbolic").pixel_size(14).build());
        pill.append(&val);
        let binding = LiveBinding {
            update: std::boxed::Box::new(move |m| {
                val.set_label(&format!("Up {}", m.uptime));
            }),
        };
        return (pill, Some(binding));
    }

    let card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(2)
        .width_request(156)
        .css_classes(["dw-card"])
        .build();
    card.append(
        &Label::builder()
            .label("UPTIME")
            .halign(Align::Start)
            .css_classes(["dw-title"])
            .build(),
    );
    let val = Label::builder()
        .label("--")
        .halign(Align::Start)
        .css_classes(["dw-value"])
        .build();
    card.append(&val);

    let binding = LiveBinding {
        update: std::boxed::Box::new(move |m| {
            val.set_label(&m.uptime);
        }),
    };
    (card, Some(binding))
}

fn read_live_metrics(cpu_prev: &mut CpuPrev, is_24h: bool) -> LiveMetrics {
    let dt = glib::DateTime::now_local().ok();
    let (hour_f, min_f, sec_f) = dt
        .as_ref()
        .map(|d| (d.hour() as f64, d.minute() as f64, d.second() as f64))
        .unwrap_or_default();
    let (time_hm, time_h, time_m, date_full, day_num, month_name, weekday_name) = match dt {
        Some(d) => (
            d.format(if is_24h { "%H:%M" } else { "%I:%M %p" })
                .map(|s| s.to_string())
                .unwrap_or_else(|_| "00:00".to_string()),
            d.format(if is_24h { "%H" } else { "%I" })
                .map(|s| s.to_string())
                .unwrap_or_else(|_| "00".to_string()),
            d.format("%M")
                .map(|s| s.to_string())
                .unwrap_or_else(|_| "00".to_string()),
            d.format("%A, %e %B")
                .map(|s| s.to_string().trim().to_string())
                .unwrap_or_default(),
            d.format("%e")
                .map(|s| s.to_string().trim().to_string())
                .unwrap_or_default(),
            d.format("%B")
                .map(|s| s.to_string())
                .unwrap_or_default(),
            d.format("%A")
                .map(|s| s.to_string())
                .unwrap_or_default(),
        ),
        None => Default::default(),
    };

    let cpu_pct = read_cpu_pct(cpu_prev);
    let ram_pct = read_ram_pct();
    let bat_pct = read_bat_quick();
    let uptime = read_uptime();

    LiveMetrics {
        time_hm,
        time_h,
        time_m,
        date_full,
        day_num,
        month_name,
        weekday_name,
        hour_f,
        min_f,
        sec_f,
        sec_frac: sec_f / 60.0,
        cpu_pct,
        ram_pct,
        bat_pct,
        uptime,
    }
}

fn read_cpu_pct(prev: &mut CpuPrev) -> i32 {
    let Ok(txt) = fs::read_to_string("/proc/stat") else {
        return 0;
    };
    let Some(line) = txt.lines().next() else {
        return 0;
    };
    let vals: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|v| v.parse().ok())
        .collect();
    if vals.len() < 4 {
        return 0;
    }
    let idle = vals[3] + vals.get(4).copied().unwrap_or(0);
    let total: u64 = vals.iter().sum();
    let d_total = total.saturating_sub(prev.total);
    let d_idle = idle.saturating_sub(prev.idle);
    prev.total = total;
    prev.idle = idle;
    if d_total == 0 {
        return 0;
    }
    (((d_total - d_idle) as f64 / d_total as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as i32
}

fn read_ram_pct() -> i32 {
    let Ok(txt) = fs::read_to_string("/proc/meminfo") else {
        return 0;
    };
    let mut total = 0u64;
    let mut avail = 0u64;
    for line in txt.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        }
    }
    if total == 0 {
        return 0;
    }
    (((total.saturating_sub(avail)) as f64 / total as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as i32
}

fn read_bat_quick() -> Option<(i32, bool)> {
    let rd = fs::read_dir("/sys/class/power_supply").ok()?;
    for e in rd.flatten() {
        if e.file_name().to_string_lossy().starts_with("BAT") {
            let p = e.path();
            let pct: i32 = fs::read_to_string(p.join("capacity")).ok()?.trim().parse().ok()?;
            let charging = fs::read_to_string(p.join("status"))
                .map(|s| s.trim() == "Charging")
                .unwrap_or(false);
            return Some((pct.clamp(0, 100), charging));
        }
    }
    None
}

fn read_uptime() -> String {
    let secs: u64 = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|f| f as u64)
        .unwrap_or(0);
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h > 0 {
        format!("{h}j {m:02}m")
    } else {
        format!("{m}m")
    }
}
