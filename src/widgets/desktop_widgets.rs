use crate::motion;
use crate::settings::Settings;
use crate::widgets::avatar::AvatarView;
use crate::widgets::desktop_widgets_extra as extra;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gdk, gio, glib, Align, Application, ApplicationWindow, Box, Button, EventControllerKey, Fixed,
    GestureDrag, Grid, Image, Label, Orientation, Overlay, Overflow, PolicyType, ProgressBar,
    Revealer, RevealerTransitionType, ScrolledWindow, TextView,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetKind {
    Clock,
    Usage,
    Tasks,
    Media,
    Focus,
    Calendar,
    Network,
    Weather,
    Lyrics,
    Battery,
    Visualizer,
    Notes,
    User,
    Uptime,
    Cloud,
}

impl WidgetKind {
    pub const ALL: [Self; 15] = [
        Self::Clock,
        Self::Usage,
        Self::Tasks,
        Self::Media,
        Self::Focus,
        Self::Calendar,
        Self::Network,
        Self::Weather,
        Self::Lyrics,
        Self::Battery,
        Self::Visualizer,
        Self::Notes,
        Self::User,
        Self::Uptime,
        Self::Cloud,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Clock => "Jam",
            Self::Usage => "System Hub",
            Self::Tasks => "Quick Tasks",
            Self::Media => "Now Playing",
            Self::Focus => "Focus Session",
            Self::Calendar => "Kalender",
            Self::Network => "Jaringan",
            Self::Weather => "Cuaca",
            Self::Lyrics => "Synced Lyrics",
            Self::Battery => "Baterai",
            Self::Visualizer => "Visualizer",
            Self::Notes => "Catatan",
            Self::User => "Profil",
            Self::Uptime => "Uptime",
            Self::Cloud => "Cloud",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Clock => "preferences-system-time-symbolic",
            Self::Usage => "computer-symbolic",
            Self::Tasks => "object-select-symbolic",
            Self::Media => "multimedia-player-symbolic",
            Self::Focus => "alarm-symbolic",
            Self::Calendar => "x-office-calendar-symbolic",
            Self::Network => "network-wireless-symbolic",
            Self::Weather => "weather-few-clouds-symbolic",
            Self::Lyrics => "audio-x-generic-symbolic",
            Self::Battery => "battery-good-symbolic",
            Self::Visualizer => "multimedia-volume-control-symbolic",
            Self::Notes => "accessories-text-editor-symbolic",
            Self::User => "avatar-default-symbolic",
            Self::Uptime => "document-open-recent-symbolic",
            Self::Cloud => "folder-remote-symbolic",
        }
    }

    /// Widget dengan kontrol klik/ketik langsung di desktop (diizinkan menerima pointer
    /// pada area kotaknya sendiri saat mode normal, sementara area lain tetap click-through).
    pub fn is_interactive(self) -> bool {
        matches!(self, Self::Tasks | Self::Focus | Self::Media | Self::Notes)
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
    pub width: Option<i32>,
    #[serde(default)]
    pub height: Option<i32>,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy)]
enum DragMode {
    Move { sx: f64, sy: f64 },
    Resize {
        sx: f64,
        sy: f64,
        sw: f64,
        sh: f64,
        rot_rad: f64,
        top: bool,
        bottom: bool,
        left: bool,
        right: bool,
    },
}

fn default_scale() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct WidgetStore {
    #[serde(default = "default_true")]
    pub(crate) enabled: bool,
    #[serde(default)]
    pub(crate) items: Vec<WidgetInstance>,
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
            width: None,
            height: None,
            rotation_deg: 0.0,
            text: None,
        },
        WidgetInstance {
            id: 2,
            kind: WidgetKind::Usage,
            x: 60.0,
            y: 228.0,
            scale: 1.0,
            style: 0,
            width: None,
            height: None,
            rotation_deg: 0.0,
            text: None,
        },
        WidgetInstance {
            id: 3,
            kind: WidgetKind::Battery,
            x: 276.0,
            y: 228.0,
            scale: 1.0,
            style: 0,
            width: None,
            height: None,
            rotation_deg: 0.0,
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

pub fn dashboard_preset_widgets(screen_w: f64, screen_h: f64) -> Vec<WidgetInstance> {
    let w = screen_w.max(1280.0);
    let h = screen_h.max(760.0);
    let left_x = 36.0;
    let right_x = (w - 346.0).max(680.0);
    let mid_x = ((w - 310.0) * 0.5).clamp(370.0, right_x - 324.0);
    let make = |id: u64, kind: WidgetKind, x: f64, y: f64, style: u8| WidgetInstance {
        id,
        kind,
        x,
        y,
        scale: 1.0,
        style,
        width: None,
        height: None,
        rotation_deg: 0.0,
        text: None,
    };
    vec![
        make(1, WidgetKind::Clock, left_x, 54.0, 1),
        make(2, WidgetKind::Usage, left_x, 282.0, 0),
        make(3, WidgetKind::Tasks, left_x, 428.0, 0),
        make(4, WidgetKind::Media, left_x, (h - 270.0).max(588.0), 0),
        make(5, WidgetKind::Weather, mid_x, (h * 0.44).clamp(320.0, 440.0), 0),
        make(6, WidgetKind::Focus, right_x, 56.0, 0),
        make(7, WidgetKind::Calendar, right_x, 184.0, 0),
        make(8, WidgetKind::Network, right_x, 396.0, 0),
        make(9, WidgetKind::Lyrics, right_x, (h - 266.0).max(500.0), 0),
    ]
}

pub(crate) struct LiveBinding {
    pub(crate) update: std::boxed::Box<dyn Fn(&LiveMetrics)>,
}

pub(crate) struct LiveMetrics {
    pub(crate) time_hm: String,
    pub(crate) time_h: String,
    pub(crate) time_m: String,
    pub(crate) date_full: String,
    pub(crate) day_num: String,
    pub(crate) month_name: String,
    pub(crate) weekday_name: String,
    pub(crate) month_year: String,
    pub(crate) week_num: i32,
    pub(crate) day_of_year: i32,
    pub(crate) hour_f: f64,
    pub(crate) min_f: f64,
    pub(crate) sec_f: f64,
    pub(crate) sec_frac: f64,
    pub(crate) cpu_pct: i32,
    pub(crate) ram_pct: i32,
    pub(crate) ram_used_gb: f64,
    pub(crate) disk_pct: i32,
    pub(crate) cpu_temp_c: Option<i32>,
    pub(crate) net_rx_bps: f64,
    pub(crate) net_tx_bps: f64,
    pub(crate) net_online: bool,
    pub(crate) bat_pct: Option<(i32, bool)>,
    pub(crate) uptime: String,
}

#[derive(Default)]
struct CpuPrev {
    total: u64,
    idle: u64,
    net_rx: u64,
    net_tx: u64,
    net_at: Option<Instant>,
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

fn apply_scale_class(widget: &impl IsA<gtk::Widget>, scale: f64) {
    let idx = scale_step_index(scale);
    for i in 0..SCALE_STEPS.len() {
        motion::set_class(widget, &format!("dw-scale-{i}"), i == idx);
    }
}

fn apply_rotation_class(widget: &impl IsA<gtk::Widget>, deg: f64) {
    let snapped = ((deg / 15.0).round() * 15.0).rem_euclid(360.0) as i32;
    let active = if snapped == 360 { 0 } else { snapped };
    for step in (0..360).step_by(15) {
        motion::set_class(widget, &format!("dw-rot-{step}"), step == active);
    }
}

/// Sistem Widget Desktop + Redactor 100% Native Rust GTK4 (model Serpantinum `WidgetRedactor.qml`):
/// - **Mode normal (`!editing`)**: `Layer::Bottom` dengan **empty input region** sehingga 100% click-through
///   (menu klik kanan desktop tetap langsung masuk ke `DesktopHandle` tanpa pernah terhalang!)
/// - **Mode Redactor (`editing`)**: drag ditangani di `fixed` (koordinat statis layar, **0 flickering**),
///   toolbar mengambang di atas (`Tambah`, `Gaya`, `− / +`, `Hapus`, `Selesai`) terpisah dari area deselect
/// - **0 subprocess**: baca langsung `/proc/stat`, `/proc/meminfo`, `/proc/uptime`, `/sys/class/power_supply`
/// - **1 timer gabungan ringan** tiap 2 detik.
struct WidgetEntry {
    id: u64,
    wrapper: Box,
    clip_scroll: RefCell<Option<ScrolledWindow>>,
    scale_wrap: Box,
    inner: Box,
    explicit_h: Rc<Cell<Option<i32>>>,
}

impl WidgetEntry {
    /// Bungkus `scale_wrap` ke dalam `ScrolledWindow(External)` hanya saat widget diberi
    /// ukuran eksplisit (`width`/`height` > 0), agar widget ukuran default tidak pernah
    /// kolaps ke 0x0 di dalam `gtk::Fixed` namun tetap bisa di-resize bebas mengecil/membesar!
    fn ensure_clip_scroll(&self, editing: bool) {
        if self.clip_scroll.borrow().is_some() {
            return;
        }
        self.wrapper.remove(&self.scale_wrap);
        let sc = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::External)
            .vscrollbar_policy(PolicyType::External)
            .propagate_natural_width(false)
            .propagate_natural_height(false)
            .kinetic_scrolling(false)
            .overflow(Overflow::Hidden)
            .hexpand(true)
            .vexpand(true)
            .can_target(!editing)
            .child(&self.scale_wrap)
            .css_classes(["dw-clip-scroll"])
            .build();
        self.wrapper.append(&sc);
        *self.clip_scroll.borrow_mut() = Some(sc);
    }

    fn set_content_targetable(&self, targetable: bool) {
        if let Some(sc) = self.clip_scroll.borrow().as_ref() {
            sc.set_can_target(targetable);
        } else {
            self.scale_wrap.set_can_target(targetable);
        }
    }
}

#[derive(Clone)]
pub struct DesktopWidgets {
    window: ApplicationWindow,
    root_overlay: Overlay,
    fixed: Fixed,
    toolbar: Box,
    add_revealer: Revealer,
    style_btn: Button,
    script_btn: Button,
    script_lbl: Label,
    align_btn: Button,
    align_icon: Image,
    align_lbl: Label,
    size_pill: Label,
    scale_dn_btn: Button,
    scale_up_btn: Button,
    back_btn: Button,
    front_btn: Button,
    rot_l_btn: Button,
    rot_r_btn: Button,
    del_btn: Button,
    store: Rc<RefCell<WidgetStore>>,
    selected_id: Rc<Cell<Option<u64>>>,
    editing: Rc<Cell<bool>>,
    bindings: Rc<RefCell<Vec<LiveBinding>>>,
    widgets_map: Rc<RefCell<Vec<WidgetEntry>>>,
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
        let preset_btn = make_tool_btn("view-grid-symbolic", "Preset", None);
        let style_btn = make_tool_btn("object-flip-horizontal-symbolic", "Gaya", None);
        let script_lbl = Label::new(Some(settings.borrow().lyrics_script.short_label()));
        let script_inner = Box::new(Orientation::Horizontal, 6);
        script_inner.append(&Image::builder().icon_name("preferences-desktop-locale-symbolic").pixel_size(14).build());
        script_inner.append(&script_lbl);
        let script_btn = Button::builder()
            .child(&script_inner)
            .can_focus(false)
            .visible(false)
            .tooltip_text("Ganti skrip lirik Aeri: Kanji / Romaji / Keduanya")
            .css_classes(["dw-tool-btn"])
            .build();

        let init_align = settings.borrow().lyrics_align;
        let align_icon = Image::builder()
            .icon_name(init_align.icon())
            .pixel_size(14)
            .build();
        let align_lbl = Label::new(Some(init_align.label()));
        let align_inner = Box::new(Orientation::Horizontal, 6);
        align_inner.append(&align_icon);
        align_inner.append(&align_lbl);
        let align_btn = Button::builder()
            .child(&align_inner)
            .can_focus(false)
            .visible(false)
            .tooltip_text("Ganti perataan teks lirik: Kiri / Tengah / Kanan")
            .css_classes(["dw-tool-btn"])
            .build();

        let size_pill = Label::builder()
            .label("")
            .visible(false)
            .css_classes(["dw-size-pill"])
            .build();
        let scale_dn_btn = make_tool_btn("zoom-out-symbolic", "−", None);
        let scale_up_btn = make_tool_btn("zoom-in-symbolic", "+", None);
        let back_btn = make_tool_btn("go-bottom-symbolic", "Belakang", None);
        let front_btn = make_tool_btn("go-top-symbolic", "Depan", None);
        let rot_l_btn = make_tool_btn("object-rotate-left-symbolic", "↺", None);
        let rot_r_btn = make_tool_btn("object-rotate-right-symbolic", "↻", None);
        let del_btn = make_tool_btn("user-trash-symbolic", "Hapus", Some("danger"));
        let done_btn = make_tool_btn("object-select-symbolic", "Selesai", Some("primary"));

        preset_btn.set_tooltip_text(Some("Terapkan tata letak dashboard lengkap (Jam, System Hub, Tasks, Media, Cuaca, Focus, Kalender, Jaringan, Lirik)"));
        back_btn.set_tooltip_text(Some("Kirim ke belakang layer widget lain"));
        front_btn.set_tooltip_text(Some("Bawa ke depan layer widget lain"));
        rot_l_btn.set_tooltip_text(Some("Putar kiri 15°"));
        rot_r_btn.set_tooltip_text(Some("Putar kanan 15°"));

        toolbar.append(&add_btn);
        toolbar.append(&preset_btn);
        toolbar.append(&style_btn);
        toolbar.append(&script_btn);
        toolbar.append(&align_btn);
        toolbar.append(&size_pill);
        toolbar.append(&scale_dn_btn);
        toolbar.append(&scale_up_btn);
        toolbar.append(&back_btn);
        toolbar.append(&front_btn);
        toolbar.append(&rot_l_btn);
        toolbar.append(&rot_r_btn);
        toolbar.append(&del_btn);
        toolbar.append(&done_btn);
        root_overlay.add_overlay(&toolbar);

        // Popup menu pilih widget baru (Grid rapi 5 kolom agar tidak melebar keluar layar)
        let add_revealer = Revealer::builder()
            .transition_type(RevealerTransitionType::SlideDown)
            .transition_duration(180)
            .reveal_child(false)
            .halign(Align::Center)
            .valign(Align::Start)
            .margin_top(100)
            .can_target(true)
            .build();
        let add_menu = Grid::builder()
            .column_spacing(6)
            .row_spacing(6)
            .column_homogeneous(true)
            .css_classes(["dw-add-menu", "dw-add-grid"])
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
            script_btn: script_btn.clone(),
            script_lbl: script_lbl.clone(),
            align_btn: align_btn.clone(),
            align_icon: align_icon.clone(),
            align_lbl: align_lbl.clone(),
            size_pill: size_pill.clone(),
            scale_dn_btn: scale_dn_btn.clone(),
            scale_up_btn: scale_up_btn.clone(),
            back_btn: back_btn.clone(),
            front_btn: front_btn.clone(),
            rot_l_btn: rot_l_btn.clone(),
            rot_r_btn: rot_r_btn.clone(),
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

        // Isi tombol daftar widget di menu "+ Tambah" (Grid 5 kolom x 3 baris)
        for (idx, kind) in WidgetKind::ALL.iter().copied().enumerate() {
            let btn = make_tool_btn(kind.icon(), kind.label(), None);
            let d = dw.clone();
            btn.connect_clicked(move |_| {
                d.add_widget(kind);
                d.add_revealer.set_reveal_child(false);
            });
            add_menu.attach(&btn, (idx % 5) as i32, (idx / 5) as i32, 1, 1);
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
            preset_btn.connect_clicked(move |_| {
                d.add_revealer.set_reveal_child(false);
                d.apply_dashboard_preset();
            });
        }
        {
            let d = dw.clone();
            style_btn.connect_clicked(move |_| d.cycle_selected_style());
        }
        {
            let d = dw.clone();
            script_btn.connect_clicked(move |_| d.cycle_lyrics_script());
        }
        {
            let d = dw.clone();
            align_btn.connect_clicked(move |_| d.cycle_lyrics_align());
        }
        {
            let d = dw.clone();
            back_btn.connect_clicked(move |_| d.move_selected_layer(false));
        }
        {
            let d = dw.clone();
            front_btn.connect_clicked(move |_| d.move_selected_layer(true));
        }
        {
            let d = dw.clone();
            rot_l_btn.connect_clicked(move |_| d.nudge_selected_rotation(-15.0));
        }
        {
            let d = dw.clone();
            rot_r_btn.connect_clicked(move |_| d.nudge_selected_rotation(15.0));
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

        // Drag, pilih, & resize widget **DI `fixed` (Capture phase, koordinat statis layar)** —
        // tombol interaktif di dalam widget tidak pernah mencuri event saat mode Redactor!
        {
            let drag = GestureDrag::builder()
                .button(1)
                .propagation_phase(gtk::PropagationPhase::Capture)
                .build();
            let active_drag: Rc<Cell<Option<(u64, DragMode)>>> = Rc::new(Cell::new(None));
            let did_move = Rc::new(Cell::new(false));
            {
                let d = dw.clone();
                let ad = active_drag.clone();
                let dm = did_move.clone();
                drag.connect_drag_begin(move |gesture, x, y| {
                    if !d.editing.get() {
                        ad.set(None);
                        return;
                    }
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    d.add_revealer.set_reveal_child(false);
                    dm.set(false);
                    if let Some((wid, mode)) = d.hit_test_drag_mode(x, y) {
                        d.select(Some(wid));
                        ad.set(Some((wid, mode)));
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
                    let Some((wid, mode)) = ad.get() else {
                        return;
                    };
                    if ox.abs() > 2.0 || oy.abs() > 2.0 {
                        dm.set(true);
                    }
                    match mode {
                        DragMode::Move { sx, sy } => {
                            let max_x = (d.fixed.width() as f64 - 80.0).max(0.0);
                            let max_y = (d.fixed.height() as f64 - 44.0).max(0.0);
                            // Snap rapi ke grid 8px dalam koordinat statis layar
                            let nx = (((sx + ox) / 8.0).round() * 8.0).clamp(0.0, max_x);
                            // Widget tidak boleh menabrak menu bar / bar atas
                            let ny = (((sy + oy) / 8.0).round() * 8.0).clamp(48.0, max_y.max(48.0));

                            if let Some(entry) =
                                d.widgets_map.borrow().iter().find(|e| e.id == wid)
                            {
                                d.fixed.move_(&entry.wrapper, nx, ny);
                            }
                            if let Some(it) =
                                d.store.borrow_mut().items.iter_mut().find(|i| i.id == wid)
                            {
                                it.x = nx;
                                it.y = ny;
                            }
                        }
                        DragMode::Resize {
                            sx,
                            sy,
                            sw,
                            sh,
                            rot_rad,
                            top,
                            bottom,
                            left,
                            right,
                        } => {
                            let min_w = 110.0;
                            let min_h = 44.0;
                            let max_screen_w = (d.fixed.width() as f64).max(320.0);
                            let max_screen_h = (d.fixed.height() as f64).max(240.0);

                            // Proyeksikan delta pointer ke sumbu lokal widget (agar resize natural saat diputar)
                            let cos_r = (-rot_rad).cos();
                            let sin_r = (-rot_rad).sin();
                            let lox = ox * cos_r - oy * sin_r;
                            let loy = ox * sin_r + oy * cos_r;

                            let mut nw = sw;
                            let mut nh = sh;
                            let mut d_left = 0.0;
                            let mut d_right = 0.0;
                            let mut d_top = 0.0;
                            let mut d_bottom = 0.0;

                            if right {
                                nw = (sw + lox).clamp(min_w, max_screen_w);
                                d_right = nw - sw;
                            }
                            if left {
                                nw = (sw - lox).clamp(min_w, max_screen_w);
                                d_left = -(nw - sw);
                            }
                            if bottom {
                                nh = (sh + loy).clamp(min_h, max_screen_h);
                                d_bottom = nh - sh;
                            }
                            if top {
                                nh = (sh - loy).clamp(min_h, max_screen_h);
                                d_top = -(nh - sh);
                            }

                            // Pertahankan sisi berlawanan tetap terkunci di koordinat layar
                            let local_shift_x = (d_left + d_right) * 0.5;
                            let local_shift_y = (d_top + d_bottom) * 0.5;
                            let cos_f = rot_rad.cos();
                            let sin_f = rot_rad.sin();
                            let world_shift_x = local_shift_x * cos_f - local_shift_y * sin_f;
                            let world_shift_y = local_shift_x * sin_f + local_shift_y * cos_f;

                            let old_cx = sx + sw * 0.5;
                            let old_cy = sy + sh * 0.5;
                            let new_cx = old_cx + world_shift_x;
                            let new_cy = old_cy + world_shift_y;
                            let nx = (new_cx - nw * 0.5).clamp(0.0, (max_screen_w - min_w).max(0.0));
                            let ny = (new_cy - nh * 0.5).clamp(0.0, (max_screen_h - min_h).max(0.0));

                            let iw = nw.round() as i32;
                            let ih = nh.round() as i32;
                            let mut height_changed = false;
                            if let Some(entry) =
                                d.widgets_map.borrow().iter().find(|e| e.id == wid)
                            {
                                // Aktifkan ScrolledWindow(External) dengan ukuran eksplisit `iw x ih`
                                // agar widget bebas diperkecil maupun diperbesar tanpa batas natural GTK4!
                                entry.ensure_clip_scroll(d.editing.get());
                                entry.inner.set_size_request(-1, -1);
                                apply_scale_class(&entry.scale_wrap, 1.0);
                                entry.wrapper.set_size_request(iw, ih);
                                height_changed = entry.explicit_h.replace(Some(ih)) != Some(ih);
                                d.fixed.move_(&entry.wrapper, nx, ny);
                            }
                            if let Some(it) =
                                d.store.borrow_mut().items.iter_mut().find(|i| i.id == wid)
                            {
                                it.x = nx;
                                it.y = ny;
                                it.scale = 1.0;
                                it.width = Some(iw);
                                it.height = Some(ih);
                            }
                            d.size_pill.set_label(&format!("{iw}×{ih}"));
                            d.size_pill.set_visible(true);
                            if height_changed {
                                d.update_all_live();
                            }
                        }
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

            // Ubah kursor otomatis saat hover tepi widget (resize) atau tengah widget (geser)
            let motion_ctrl = gtk::EventControllerMotion::new();
            motion_ctrl.set_propagation_phase(gtk::PropagationPhase::Capture);
            let d_cur = dw.clone();
            motion_ctrl.connect_motion(move |_, x, y| {
                if !d_cur.editing.get() {
                    d_cur.fixed.set_cursor_from_name(None);
                    return;
                }
                let cursor = match d_cur.hit_test_drag_mode(x, y) {
                    Some((_, DragMode::Move { .. })) => Some("grab"),
                    Some((
                        _,
                        DragMode::Resize {
                            top,
                            bottom,
                            left,
                            right,
                            ..
                        },
                    )) => Some(match (top, bottom, left, right) {
                        (true, _, true, _) | (_, true, _, true) => "nwse-resize",
                        (true, _, _, true) | (_, true, true, _) => "nesw-resize",
                        (true, _, _, _) | (_, true, _, _) => "ns-resize",
                        _ => "ew-resize",
                    }),
                    None => None,
                };
                d_cur.fixed.set_cursor_from_name(cursor);
            });
            fixed.add_controller(motion_ctrl);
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
    /// - Mode Redactor (`editing`): penuh seluruh layar agar semua widget & toolbar bisa diklik/digeser.
    /// - Mode normal (`!editing`): hanya gabungan bounding-box widget interaktif (`Tasks`, `Focus`, `Media`, `Notes`)
    ///   sehingga tombol Play/Pause & checklist bekerja langsung di desktop sementara seluruh area kosong tetap 100% click-through!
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
            let region = cairo::Region::create();
            let store = self.store.borrow();
            let mut has_interactive = false;
            for entry in self.widgets_map.borrow().iter() {
                let Some(it) = store.items.iter().find(|i| i.id == entry.id) else {
                    continue;
                };
                if !it.kind.is_interactive() {
                    continue;
                }
                if let Some(b) = entry.wrapper.compute_bounds(&self.window) {
                    let rw = b.width().ceil() as i32;
                    let rh = b.height().ceil() as i32;
                    if rw > 4 && rh > 4 {
                        let rect = cairo::RectangleInt::new(
                            b.x().floor().max(0.0) as i32,
                            b.y().floor().max(0.0) as i32,
                            rw,
                            rh,
                        );
                        let _ = region.union_rectangle(&rect);
                        has_interactive = true;
                    }
                }
            }
            surface.set_input_region(&region);
            self.window.set_keyboard_mode(if has_interactive {
                KeyboardMode::OnDemand
            } else {
                KeyboardMode::None
            });
        }
    }

    fn hit_test_drag_mode(&self, x: f64, y: f64) -> Option<(u64, DragMode)> {
        const EDGE_PX: f64 = 16.0;
        let store = self.store.borrow();
        for entry in self.widgets_map.borrow().iter().rev() {
            let Some(it) = store.items.iter().find(|i| i.id == entry.id) else {
                continue;
            };
            // Selalu gunakan ukuran render aktual `wrapper` agar tepi resize 100% cocok dengan kotak visual!
            let live_w = entry.wrapper.width() as f64;
            let live_h = entry.wrapper.height() as f64;
            let sw = if live_w > 20.0 {
                live_w
            } else {
                it.width.map(|v| v as f64).unwrap_or(160.0)
            };
            let sh = if live_h > 20.0 {
                live_h
            } else {
                it.height.map(|v| v as f64).unwrap_or(64.0)
            };
            let rot_rad = it.rotation_deg.to_radians();
            let cx = it.x + sw * 0.5;
            let cy = it.y + sh * 0.5;

            // Putar balik posisi pointer ke ruang lokal widget sebelum dirotasi
            let dx = x - cx;
            let dy = y - cy;
            let cos_r = (-rot_rad).cos();
            let sin_r = (-rot_rad).sin();
            let lx = dx * cos_r - dy * sin_r + sw * 0.5;
            let ly = dx * sin_r + dy * cos_r + sh * 0.5;

            if lx >= -8.0 && lx <= sw + 8.0 && ly >= -8.0 && ly <= sh + 8.0 {
                let edge_x = EDGE_PX.min(sw * 0.28);
                let edge_y = EDGE_PX.min(sh * 0.30);
                let left = lx <= edge_x;
                let right = lx >= sw - edge_x;
                let top = ly <= edge_y;
                let bottom = ly >= sh - edge_y;
                let mode = if top || bottom || left || right {
                    DragMode::Resize {
                        sx: it.x,
                        sy: it.y,
                        sw,
                        sh,
                        rot_rad,
                        top,
                        bottom,
                        left,
                        right,
                    }
                } else {
                    DragMode::Move { sx: it.x, sy: it.y }
                };
                return Some((entry.id, mode));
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
        for entry in self.widgets_map.borrow().iter() {
            entry.set_content_targetable(!edit);
        }

        if edit {
            self.window.set_layer(Layer::Overlay);
            self.window.set_keyboard_mode(KeyboardMode::Exclusive);
            self.window.set_visible(true);
            self.window.present();
            self.update_input_region();
            self.update_all_live();
            let this = self.clone();
            glib::idle_add_local_once(move || this.update_input_region());
        } else {
            self.select(None);
            save_store(&self.store.borrow());
            self.dirty_notes.set(false);
            self.window.set_layer(Layer::Bottom);
            self.window.set_keyboard_mode(KeyboardMode::None);
            self.update_input_region();
            self.update_all_live();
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

    pub fn apply_dashboard_preset(&self) {
        let w = (self.window.width() as f64).max(1536.0);
        let h = (self.window.height() as f64).max(960.0);
        {
            let mut st = self.store.borrow_mut();
            st.items = dashboard_preset_widgets(w, h);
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
        let is_lyrics = id.is_some_and(|sel_id| {
            self.store
                .borrow()
                .items
                .iter()
                .any(|i| i.id == sel_id && i.kind == WidgetKind::Lyrics)
        });
        self.style_btn.set_sensitive(has_sel);
        self.script_btn.set_visible(is_lyrics);
        self.align_btn.set_visible(is_lyrics);
        if is_lyrics {
            let s = self.settings.borrow();
            self.script_lbl.set_label(s.lyrics_script.short_label());
            self.align_icon.set_icon_name(Some(s.lyrics_align.icon()));
            self.align_lbl.set_label(s.lyrics_align.label());
        }
        if let Some(sel_id) = id {
            if let Some(entry) = self.widgets_map.borrow().iter().find(|e| e.id == sel_id) {
                let w = entry.wrapper.width();
                let h = entry.wrapper.height();
                if w > 0 && h > 0 {
                    self.size_pill.set_label(&format!("{w}×{h}"));
                    self.size_pill.set_visible(true);
                } else {
                    self.size_pill.set_visible(false);
                }
            } else {
                self.size_pill.set_visible(false);
            }
        } else {
            self.size_pill.set_visible(false);
        }
        self.scale_dn_btn.set_sensitive(has_sel);
        self.scale_up_btn.set_sensitive(has_sel);
        self.back_btn.set_sensitive(has_sel);
        self.front_btn.set_sensitive(has_sel);
        self.rot_l_btn.set_sensitive(has_sel);
        self.rot_r_btn.set_sensitive(has_sel);
        self.del_btn.set_sensitive(has_sel);
        for entry in self.widgets_map.borrow().iter() {
            motion::set_class(&entry.wrapper, "selected", Some(entry.id) == id);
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
                width: if kind == WidgetKind::Lyrics {
                    Some(360)
                } else {
                    None
                },
                height: if kind == WidgetKind::Lyrics {
                    Some(136)
                } else {
                    None
                },
                rotation_deg: 0.0,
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
                    WidgetKind::Calendar => 3,
                    WidgetKind::Visualizer => crate::widgets::visualizer::VISUALIZER_STYLE_COUNT,
                    _ => 2,
                };
                item.style = (item.style + 1) % max;
            }
            save_store(&st);
        }
        self.rebuild();
        self.select(Some(id));
    }

    fn cycle_lyrics_script(&self) {
        let next = {
            let mut s = self.settings.borrow_mut();
            s.lyrics_script = s.lyrics_script.next();
            s.save();
            s.lyrics_script
        };
        self.script_lbl.set_label(next.short_label());
        self.update_all_live();
    }

    fn cycle_lyrics_align(&self) {
        let next = {
            let mut s = self.settings.borrow_mut();
            s.lyrics_align = s.lyrics_align.next();
            s.save();
            s.lyrics_align
        };
        self.align_icon.set_icon_name(Some(next.icon()));
        self.align_lbl.set_label(next.label());
        self.update_all_live();
    }

    fn nudge_selected_scale(&self, step_delta: isize) {
        let Some(id) = self.selected_id.get() else {
            return;
        };
        let (new_scale, resized) = {
            let mut st = self.store.borrow_mut();
            let Some(item) = st.items.iter_mut().find(|i| i.id == id) else {
                return;
            };
            if let (Some(w), Some(h)) = (item.width, item.height) {
                let factor = if step_delta > 0 { 1.12 } else { 0.89 };
                let nw = ((w as f64 * factor).round() as i32).clamp(110, 1400);
                let nh = ((h as f64 * factor).round() as i32).clamp(44, 860);
                item.width = Some(nw);
                item.height = Some(nh);
                item.scale = 1.0;
                save_store(&st);
                (1.0, Some((nw, nh)))
            } else {
                let idx = (scale_step_index(item.scale) as isize + step_delta)
                    .clamp(0, (SCALE_STEPS.len() - 1) as isize) as usize;
                item.scale = SCALE_STEPS[idx];
                let s = item.scale;
                save_store(&st);
                (s, None)
            }
        };
        if let Some(entry) = self.widgets_map.borrow().iter().find(|e| e.id == id) {
            if let Some((nw, nh)) = resized {
                entry.ensure_clip_scroll(self.editing.get());
                entry.inner.set_size_request(-1, -1);
                apply_scale_class(&entry.scale_wrap, 1.0);
                entry.wrapper.set_size_request(nw, nh);
                entry.explicit_h.set(Some(nh));
                self.size_pill.set_label(&format!("{nw}×{nh}"));
                self.size_pill.set_visible(true);
            } else {
                apply_scale_class(&entry.scale_wrap, new_scale);
            }
        }
        if resized.is_some() {
            self.update_all_live();
        }
    }

    /// Geser posisi z-order widget terpilih: `forward = true` ke depan (paling atas), `false` ke belakang.
    fn move_selected_layer(&self, forward: bool) {
        let Some(id) = self.selected_id.get() else {
            return;
        };
        let moved = {
            let mut st = self.store.borrow_mut();
            if let Some(pos) = st.items.iter().position(|i| i.id == id) {
                let len = st.items.len();
                if forward && pos + 1 < len {
                    let item = st.items.remove(pos);
                    st.items.push(item);
                    save_store(&st);
                    true
                } else if !forward && pos > 0 {
                    let item = st.items.remove(pos);
                    st.items.insert(0, item);
                    save_store(&st);
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if moved {
            self.rebuild();
            self.select(Some(id));
        }
    }

    /// Putar widget terpilih dalam kelipatan `15°` (wrap `0..360°`).
    fn nudge_selected_rotation(&self, delta_deg: f64) {
        let Some(id) = self.selected_id.get() else {
            return;
        };
        let new_rot = {
            let mut st = self.store.borrow_mut();
            let Some(item) = st.items.iter_mut().find(|i| i.id == id) else {
                return;
            };
            let snapped = ((item.rotation_deg + delta_deg) / 15.0).round() * 15.0;
            item.rotation_deg = snapped.rem_euclid(360.0);
            let r = item.rotation_deg;
            save_store(&st);
            r
        };
        if let Some(entry) = self.widgets_map.borrow().iter().find(|e| e.id == id) {
            apply_rotation_class(&entry.wrapper, new_rot);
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
            let (entry, binding) = self.build_widget_instance(&inst);
            self.fixed.put(&entry.wrapper, inst.x, inst.y.max(48.0));
            self.widgets_map.borrow_mut().push(entry);
            if let Some(b) = binding {
                self.bindings.borrow_mut().push(b);
            }
        }
        self.select(self.selected_id.get());
        self.update_all_live();
        let this = self.clone();
        glib::idle_add_local_once(move || this.update_input_region());
    }

    fn build_widget_instance(&self, inst: &WidgetInstance) -> (WidgetEntry, Option<LiveBinding>) {
        let wrapper = Box::builder()
            .orientation(Orientation::Vertical)
            .css_classes(["dw-item"])
            .build();
        let explicit_h = Rc::new(Cell::new(inst.height));

        let (inner, binding) = match inst.kind {
            WidgetKind::Clock => build_clock_face(inst.style),
            WidgetKind::Battery => build_battery_face(inst.style),
            WidgetKind::Usage => extra::build_system_hub_face(inst.style),
            WidgetKind::Tasks => (
                extra::build_tasks_face(
                    inst.id,
                    inst.text.clone(),
                    inst.style,
                    self.store.clone(),
                    self.dirty_notes.clone(),
                ),
                None,
            ),
            WidgetKind::Media => extra::build_media_face(inst.style),
            WidgetKind::Focus => extra::build_focus_face(inst.style),
            WidgetKind::Calendar => match inst.style {
                0 => extra::build_calendar_week_face(
                    inst.id,
                    inst.text.clone(),
                    self.store.clone(),
                    self.dirty_notes.clone(),
                ),
                1 => build_calendar_face(0),
                _ => build_calendar_face(1),
            },
            WidgetKind::Network => extra::build_network_face(inst.style),
            WidgetKind::Weather => extra::build_weather_face(inst.style),
            WidgetKind::Lyrics => extra::build_lyrics_face(
                inst.style,
                self.settings.clone(),
                self.editing.clone(),
                explicit_h.clone(),
            ),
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
            WidgetKind::Visualizer => (
                crate::widgets::visualizer::build_visualizer_face(
                    inst.style,
                    inst.width,
                    inst.height,
                ),
                None,
            ),
        };
        inner.set_hexpand(true);
        inner.set_vexpand(true);
        inner.set_halign(Align::Fill);
        inner.set_valign(Align::Fill);

        let has_custom_size = inst.width.is_some() || inst.height.is_some();
        if has_custom_size {
            let w = inst.width.unwrap_or(280).max(110);
            let h = inst.height.unwrap_or(96).max(44);
            inner.set_size_request(-1, -1);
            wrapper.set_size_request(w, h);
        }

        // Rotasi dipasang di wrapper luar (.dw-item) agar area/outline seleksi ikut berputar presisi.
        apply_rotation_class(&wrapper, inst.rotation_deg);
        let scale_wrap = Box::builder()
            .orientation(Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .can_target(!self.editing.get())
            .css_classes(["dw-scale-wrap"])
            .build();
        apply_scale_class(&scale_wrap, if has_custom_size { 1.0 } else { inst.scale });
        scale_wrap.append(&inner);

        // Hanya bungkus dengan ScrolledWindow(External) jika punya ukuran kustom eksplisit;
        // jika tidak, pasang `scale_wrap` langsung agar tidak kolaps ke 0x0 di dalam `gtk::Fixed`!
        let clip_scroll = if has_custom_size {
            let sc = ScrolledWindow::builder()
                .hscrollbar_policy(PolicyType::External)
                .vscrollbar_policy(PolicyType::External)
                .propagate_natural_width(false)
                .propagate_natural_height(false)
                .kinetic_scrolling(false)
                .overflow(Overflow::Hidden)
                .hexpand(true)
                .vexpand(true)
                .can_target(!self.editing.get())
                .child(&scale_wrap)
                .css_classes(["dw-clip-scroll"])
                .build();
            wrapper.append(&sc);
            RefCell::new(Some(sc))
        } else {
            wrapper.append(&scale_wrap);
            RefCell::new(None)
        };

        let entry = WidgetEntry {
            id: inst.id,
            wrapper,
            clip_scroll,
            scale_wrap,
            inner,
            explicit_h,
        };
        (entry, binding)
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
    let (time_hm, time_h, time_m, date_full, day_num, month_name, weekday_name, month_year, week_num, day_of_year) = match dt {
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
            d.format("%B %Y")
                .map(|s| s.to_string())
                .unwrap_or_default(),
            d.week_of_year(),
            d.day_of_year(),
        ),
        None => Default::default(),
    };

    let cpu_pct = read_cpu_pct(cpu_prev);
    let (ram_pct, ram_used_gb) = read_ram_usage();
    let disk_pct = read_disk_pct();
    let cpu_temp_c = read_cpu_temp();
    let (net_rx_bps, net_tx_bps, net_online) = read_net_rate(cpu_prev);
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
        month_year,
        week_num,
        day_of_year,
        hour_f,
        min_f,
        sec_f,
        sec_frac: sec_f / 60.0,
        cpu_pct,
        ram_pct,
        ram_used_gb,
        disk_pct,
        cpu_temp_c,
        net_rx_bps,
        net_tx_bps,
        net_online,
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

fn read_ram_usage() -> (i32, f64) {
    let Ok(txt) = fs::read_to_string("/proc/meminfo") else {
        return (0, 0.0);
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
        return (0, 0.0);
    }
    let used = total.saturating_sub(avail);
    let pct = ((used as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as i32;
    let used_gb = used as f64 / 1_048_576.0;
    (pct, used_gb)
}

fn read_disk_pct() -> i32 {
    let file = gio::File::for_path("/");
    let Ok(info) = file.query_filesystem_info(
        "filesystem::size,filesystem::used",
        gio::Cancellable::NONE,
    ) else {
        return 0;
    };
    let size = info.attribute_uint64("filesystem::size");
    let used = info.attribute_uint64("filesystem::used");
    if size == 0 {
        return 0;
    }
    ((used as f64 / size as f64) * 100.0).round().clamp(0.0, 100.0) as i32
}

fn read_cpu_temp() -> Option<i32> {
    if let Ok(rd) = fs::read_dir("/sys/class/hwmon") {
        let mut fallback: Option<i32> = None;
        for entry in rd.flatten() {
            let p = entry.path();
            let name = fs::read_to_string(p.join("name"))
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            let temp = fs::read_to_string(p.join("temp1_input"))
                .ok()
                .and_then(|v| v.trim().parse::<f64>().ok())
                .map(|m| (m / 1000.0).round() as i32)
                .filter(|&c| (5..=125).contains(&c));
            if let Some(c) = temp {
                if name.contains("coretemp") || name.contains("k10temp") || name.contains("zenpower") || name.contains("cpu") {
                    return Some(c);
                }
                if fallback.is_none() {
                    fallback = Some(c);
                }
            }
        }
        if fallback.is_some() {
            return fallback;
        }
    }
    fs::read_to_string("/sys/class/thermal/thermal_zone0/temp")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .map(|m| (m / 1000.0).round() as i32)
        .filter(|&c| (5..=125).contains(&c))
}

fn read_net_rate(prev: &mut CpuPrev) -> (f64, f64, bool) {
    let mut rx_total = 0u64;
    let mut tx_total = 0u64;
    let mut online = false;
    if let Ok(txt) = fs::read_to_string("/proc/net/dev") {
        for line in txt.lines().skip(2) {
            let Some((iface_raw, rest)) = line.split_once(':') else {
                continue;
            };
            let iface = iface_raw.trim();
            if iface == "lo" || iface.starts_with("docker") || iface.starts_with("veth") || iface.starts_with("virbr") {
                continue;
            }
            if fs::read_to_string(format!("/sys/class/net/{iface}/operstate"))
                .map(|s| s.trim() == "up")
                .unwrap_or(false)
            {
                online = true;
            }
            let cols: Vec<u64> = rest
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            if cols.len() >= 9 {
                rx_total = rx_total.saturating_add(cols[0]);
                tx_total = tx_total.saturating_add(cols[8]);
            }
        }
    }
    let now = Instant::now();
    let (rx_bps, tx_bps) = if let Some(prev_at) = prev.net_at {
        let dt = now.duration_since(prev_at).as_secs_f64().max(0.2);
        (
            rx_total.saturating_sub(prev.net_rx) as f64 / dt,
            tx_total.saturating_sub(prev.net_tx) as f64 / dt,
        )
    } else {
        (0.0, 0.0)
    };
    prev.net_rx = rx_total;
    prev.net_tx = tx_total;
    prev.net_at = Some(now);
    (rx_bps, tx_bps, online)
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
