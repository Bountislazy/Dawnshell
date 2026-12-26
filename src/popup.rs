use crate::motion;
use crate::motion::attached_shape::{
    draw_morph_attached, draw_morph_detached, smoothstep, AttachEdge, CARD_PADDING, CARD_RADIUS,
    EAR_RADIUS,
};
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, DrawingArea, EventControllerKey, Fixed,
    Orientation, Overflow, Overlay, PolicyType, ScrolledWindow, Stack, StackTransitionType, Widget,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarPosition {
    Top,
    Bottom,
}

type StateListener = std::boxed::Box<dyn Fn(Option<&str>)>;

const DETACHED_GAP: i32 = 8;
const DETACHED_EDGE_PAD: f64 = 10.0;
const OPEN_MS: u32 = 340;
const MORPH_MS: u32 = 380;
const CLOSE_MS: u32 = 210;
const FOCUS_CLOSE_GRACE_MS: u64 = 160;

/// Deskriptor ringan untuk satu halaman popup di dalam Single Morphing Bar Popout Host.
pub struct PopupCard {
    app: Application,
    position: BarPosition,
    card_width: i32,
    css_class: String,
    content: Widget,
}

impl PopupCard {
    pub fn new(
        app: &Application,
        position: BarPosition,
        card_width: i32,
        css_class: &str,
        content: &impl IsA<Widget>,
    ) -> Rc<Self> {
        Rc::new(Self {
            app: app.clone(),
            position,
            card_width,
            css_class: css_class.to_string(),
            content: content.clone().upcast::<Widget>(),
        })
    }
}

struct RegisteredPage {
    page: Box,
    card_width: i32,
    css_class: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnimMode {
    Idle,
    Opening,
    Morphing,
    Closing,
}

struct MorphState {
    mode: AnimMode,
    started_at: Instant,
    dur_ms: u32,
    // Geometri bodi kartu (tidak termasuk telinga concave 18px)
    from_x: f64,
    from_w: f64,
    from_h: f64,
    to_x: f64,
    to_w: f64,
    to_h: f64,
    cur_x: f64,
    cur_w: f64,
    cur_h: f64,
    // Progress reveal vertikal 0..1 (membuka dari bar / menarik kembali ke bar)
    from_reveal: f64,
    to_reveal: f64,
    cur_reveal: f64,
    cur_opacity: f64,
    // Dimensi layar logis terakhir
    bar_w: f64,
    tick_active: bool,
    recheck_height: bool,
    pending_resize_sync: bool,
}

impl Default for MorphState {
    fn default() -> Self {
        Self {
            mode: AnimMode::Idle,
            started_at: Instant::now(),
            dur_ms: OPEN_MS,
            from_x: 0.0,
            from_w: 290.0,
            from_h: 220.0,
            to_x: 0.0,
            to_w: 290.0,
            to_h: 220.0,
            cur_x: 0.0,
            cur_w: 290.0,
            cur_h: 220.0,
            from_reveal: 0.0,
            to_reveal: 0.0,
            cur_reveal: 0.0,
            cur_opacity: 0.0,
            bar_w: 1920.0,
            tick_active: false,
            recheck_height: false,
            pending_resize_sync: false,
        }
    }
}

struct MorphHost {
    window: ApplicationWindow,
    morph_bg: DrawingArea,
    fixed: Fixed,
    /// `ScrolledWindow` (External, propagate=false) memaksa alokasi tepat `w_px x h_px`
    /// di dalam `Fixed` hingga 1px, dan saat terbuka penuh (`upper == page_size`) semua
    /// event scroll diteruskan alami ke daftar dalam (Wi-Fi / Lyrics).
    card_clip: ScrolledWindow,
    content_stack: Stack,
    position: Cell<BarPosition>,
    detached: Cell<bool>,
    macos: Cell<bool>,
    edge_clearance: Cell<i32>,
    is_open: Rc<Cell<bool>>,
    active_name: Rc<RefCell<Option<String>>>,
    active_css: Rc<RefCell<Option<String>>>,
    last_closed: Rc<RefCell<Option<(String, Instant)>>>,
    close_grace_gen: Rc<Cell<u64>>,
    state: Rc<RefCell<MorphState>>,
}

/// Koordinator Single Morphing Bar Popout (adaptasi Caelestia `popouts/Wrapper.qml`):
/// - Satu `ApplicationWindow` transparan penuh (`Top|Bottom|Left|Right`, `resizable(true)`)
///   dengan `input_region` tepat seukuran kartu (area di luar kartu 100% click-through)
/// - Perpindahan antar widget bar (Kalender ↔ Musik ↔ Audio ↔ Baterai ↔ Wi-Fi) me-morph
///   posisi `x`, `width`, `height`, dan telinga concave secara kontinu pada Wayland VSync
/// - 0% CPU / 0 timer saat popup tertutup atau sudah diam.
pub struct PopupManager {
    host: RefCell<Option<Rc<MorphHost>>>,
    pages: Rc<RefCell<HashMap<String, RegisteredPage>>>,
    listeners: Rc<RefCell<Vec<StateListener>>>,
    pending_reduced: Cell<bool>,
    pending_detached: Cell<bool>,
    pending_macos: Cell<bool>,
    pending_clearance: Cell<i32>,
    pending_position: Cell<Option<BarPosition>>,
}

impl PopupManager {
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            host: RefCell::new(None),
            pages: Rc::new(RefCell::new(HashMap::new())),
            listeners: Rc::new(RefCell::new(Vec::new())),
            pending_reduced: Cell::new(motion::reduced_motion()),
            pending_detached: Cell::new(false),
            pending_macos: Cell::new(false),
            pending_clearance: Cell::new(0),
            pending_position: Cell::new(None),
        })
    }

    fn ensure_host(&self, app: &Application, initial_pos: BarPosition) -> Rc<MorphHost> {
        if let Some(h) = self.host.borrow().as_ref() {
            return h.clone();
        }
        let pos = self.pending_position.get().unwrap_or(initial_pos);
        let host = build_morph_host(
            app,
            pos,
            self.pending_detached.get(),
            self.pending_macos.get(),
            self.pending_clearance.get(),
            self.pending_reduced.get(),
            self.listeners.clone(),
        );
        *self.host.borrow_mut() = Some(host.clone());
        host
    }

    pub fn register(&self, name: &str, card: Rc<PopupCard>) {
        let host = self.ensure_host(&card.app, card.position);

        let page = Box::builder()
            .orientation(Orientation::Vertical)
            .hexpand(true)
            .vexpand(false)
            .margin_start(CARD_PADDING)
            .margin_end(CARD_PADDING)
            .margin_top(CARD_PADDING)
            .margin_bottom(CARD_PADDING)
            .css_classes(["popup-page", &card.css_class])
            .build();
        card.content
            .set_width_request((card.card_width - 2 * CARD_PADDING).max(160));
        page.append(&card.content);

        host.content_stack.add_named(&page, Some(name));
        self.pages.borrow_mut().insert(
            name.to_string(),
            RegisteredPage {
                page,
                card_width: card.card_width,
                css_class: card.css_class.clone(),
            },
        );
    }

    pub fn connect_state_changed<F>(&self, cb: F)
    where
        F: Fn(Option<&str>) + 'static,
    {
        self.listeners.borrow_mut().push(std::boxed::Box::new(cb));
    }

    pub fn set_reduced_motion(&self, reduced: bool) {
        self.pending_reduced.set(reduced);
        if let Some(host) = self.host.borrow().as_ref() {
            motion::set_class(&host.window, "reduced-motion", reduced);
            host.content_stack
                .set_transition_duration(if reduced { 0 } else { motion::dur(180) });
        }
    }

    pub fn set_bar_position(&self, position: BarPosition) {
        self.pending_position.set(Some(position));
        if let Some(host) = self.host.borrow().as_ref() {
            if host.position.replace(position) != position {
                if host.is_open.get() {
                    start_close(host, &self.listeners, true);
                }
                apply_host_edge(host);
            }
        }
    }

    pub fn set_detached(&self, detached: bool) {
        self.pending_detached.set(detached);
        if let Some(host) = self.host.borrow().as_ref() {
            if host.detached.replace(detached) != detached {
                if host.is_open.get() {
                    start_close(host, &self.listeners, true);
                }
                motion::set_class(&host.card_clip, "detached", detached);
                apply_host_edge(host);
                host.morph_bg.queue_draw();
            }
        }
    }

    pub fn set_macos(&self, macos: bool) {
        self.pending_macos.set(macos);
        if let Some(host) = self.host.borrow().as_ref() {
            if host.macos.replace(macos) != macos {
                motion::set_class(&host.card_clip, "macos", macos);
                host.morph_bg.queue_draw();
            }
        }
    }

    pub fn set_edge_clearance(&self, clearance: i32) {
        let clamped = clearance.max(0);
        self.pending_clearance.set(clamped);
        if let Some(host) = self.host.borrow().as_ref() {
            if host.edge_clearance.replace(clamped) != clamped {
                apply_host_edge(host);
            }
        }
    }

    pub fn close_all(&self) {
        if let Some(host) = self.host.borrow().as_ref() {
            if host.is_open.get() {
                start_close(host, &self.listeners, false);
            }
        }
    }

    /// Buka, tutup, atau **morph mulus** ke kartu `name` tanpa menutup host terlebih dahulu.
    pub fn toggle_for<F>(
        &self,
        name: &str,
        trigger: &impl IsA<Widget>,
        bar_root: &impl IsA<Widget>,
        on_open: F,
    ) where
        F: FnOnce() + 'static,
    {
        let Some(host) = self.host.borrow().as_ref().cloned() else {
            return;
        };
        let Some((page, card_width, css_class)) = self
            .pages
            .borrow()
            .get(name)
            .map(|p| (p.page.clone(), p.card_width, p.css_class.clone()))
        else {
            return;
        };

        // Batalkan pending auto-close dari focus-loss klik tombol bar
        host.close_grace_gen
            .set(host.close_grace_gen.get().wrapping_add(1));

        let currently_open = host.is_open.get();
        let same_active = currently_open && host.active_name.borrow().as_deref() == Some(name);

        if same_active {
            *host.last_closed.borrow_mut() = Some((name.to_string(), Instant::now()));
            start_close(&host, &self.listeners, false);
            return;
        }

        let just_closed_same = !currently_open
            && host
                .last_closed
                .borrow()
                .as_ref()
                .is_some_and(|(n, t)| n == name && t.elapsed() < Duration::from_millis(180));
        if just_closed_same {
            *host.last_closed.borrow_mut() = None;
            return;
        }

        // 1. Refresh data konten sebelum pengukuran
        on_open();

        // 2. Sinkronkan CSS class kartu aktif dan tampilkan halaman target di stack SEBELUM measure
        if let Some(prev_css) = host.active_css.borrow_mut().replace(css_class.clone()) {
            if prev_css != css_class {
                host.card_clip.remove_css_class(&prev_css);
            }
        }
        host.card_clip.add_css_class(&css_class);
        *host.active_name.borrow_mut() = Some(name.to_string());
        host.is_open.set(true);

        // Boleh langsung morph jika host masih terbuka atau baru mulai menutup (reveal > 0.20)
        let is_morph = host.window.is_visible() && host.state.borrow().cur_reveal > 0.20;
        let reduced = motion::reduced_motion();

        if is_morph && !reduced {
            host.content_stack.set_transition_duration(motion::dur(180));
            host.content_stack.set_visible_child_name(name);
        } else {
            host.content_stack.set_transition_duration(0);
            host.content_stack.set_visible_child_name(name);
            host.content_stack
                .set_transition_duration(if reduced { 0 } else { motion::dur(180) });
        }

        // 3. Hitung dimensi & posisi target terhadap window root bar (lebar penuh monitor
        // tanpa terpotong padding CSS `.bar-container`) agar tepi kiri/kanan benar-benar rata layar.
        let ref_widget: Widget = bar_root
            .root()
            .map(|r| r.upcast())
            .unwrap_or_else(|| bar_root.clone().upcast());
        let bar_w = (ref_widget.width() as f64)
            .max(host.window.width() as f64)
            .max(360.0);
        let (_, nat_w, _, _) = page.measure(Orientation::Horizontal, -1);
        let to_w = (card_width.max(nat_w) as f64).min((bar_w - 8.0).max(220.0));
        let (_, nat_h, _, _) = page.measure(Orientation::Vertical, to_w.round() as i32);
        let to_h = (nat_h as f64).max(110.0);

        let detached = host.detached.get();
        let to_x = compute_target_x(trigger, &ref_widget, bar_w, to_w, detached);

        let need_tick = {
            let mut st = host.state.borrow_mut();
            st.bar_w = bar_w;
            if reduced {
                st.mode = AnimMode::Idle;
                st.from_x = to_x;
                st.from_w = to_w;
                st.from_h = to_h;
                st.to_x = to_x;
                st.to_w = to_w;
                st.to_h = to_h;
                st.cur_x = to_x;
                st.cur_w = to_w;
                st.cur_h = to_h;
                st.from_reveal = 1.0;
                st.to_reveal = 1.0;
                st.cur_reveal = 1.0;
                st.cur_opacity = 1.0;
                st.recheck_height = false;
                false
            } else if is_morph {
                let live_h = host.content_stack.height() as f64;
                if st.mode == AnimMode::Idle && live_h > 40.0 {
                    st.cur_h = live_h;
                }
                st.mode = AnimMode::Morphing;
                st.started_at = Instant::now();
                st.dur_ms = motion::dur(MORPH_MS).max(1);
                st.from_x = st.cur_x;
                st.from_w = st.cur_w;
                st.from_h = st.cur_h;
                st.to_x = to_x;
                st.to_w = to_w;
                st.to_h = to_h;
                st.from_reveal = st.cur_reveal.clamp(0.0, 1.0);
                st.to_reveal = 1.0;
                st.recheck_height = true;
                !st.tick_active
            } else {
                st.mode = AnimMode::Opening;
                st.started_at = Instant::now();
                st.dur_ms = motion::dur(OPEN_MS).max(1);
                st.from_x = to_x;
                st.from_w = to_w;
                st.from_h = to_h;
                st.to_x = to_x;
                st.to_w = to_w;
                st.to_h = to_h;
                st.cur_x = to_x;
                st.cur_w = to_w;
                st.cur_h = to_h;
                st.from_reveal = 0.0;
                st.to_reveal = 1.0;
                st.cur_reveal = 0.02;
                st.cur_opacity = 0.0;
                st.recheck_height = true;
                !st.tick_active
            }
        };

        // 4. Presentasikan window terlebih dahulu agar surface & frame clock aktif di Wayland
        host.window.present();
        apply_geometry_frame(&host);

        if need_tick {
            start_tick_loop(&host);
        }

        notify_listeners(&self.listeners, Some(name));
    }
}

fn build_morph_host(
    app: &Application,
    position: BarPosition,
    detached: bool,
    macos: bool,
    clearance: i32,
    reduced: bool,
    listeners: Rc<RefCell<Vec<StateListener>>>,
) -> Rc<MorphHost> {
    // Full-screen layer-shell transparan (`resizable(true)`, sama persis dengan ControlCenter)
    // dengan `input_region` hanya pada kotak kartu agar tidak perlu resize surface Wayland
    // tiap frame morph dan area di luar kartu 100% click-through.
    let window = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .resizable(true)
        .css_classes(["popup-host-window"])
        .build();

    window.init_layer_shell();
    window.set_namespace("dawnshell-popup");
    window.set_layer(Layer::Top);
    window.set_keyboard_mode(KeyboardMode::OnDemand);
    window.set_exclusive_zone(0);
    window.set_anchor(Edge::Top, true);
    window.set_anchor(Edge::Bottom, true);
    window.set_anchor(Edge::Left, true);
    window.set_anchor(Edge::Right, true);

    let morph_bg = DrawingArea::builder()
        .can_target(false)
        .hexpand(true)
        .vexpand(true)
        .halign(Align::Fill)
        .valign(Align::Fill)
        .css_classes(["popup-shape"])
        .build();

    let content_stack = Stack::builder()
        .transition_type(StackTransitionType::Crossfade)
        .transition_duration(if reduced { 0 } else { motion::dur(180) })
        .hhomogeneous(false)
        .vhomogeneous(false)
        .hexpand(false)
        .vexpand(false)
        .halign(Align::Start)
        .valign(Align::Start)
        .build();

    let card_clip = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::External)
        .vscrollbar_policy(PolicyType::External)
        .propagate_natural_width(false)
        .propagate_natural_height(false)
        .kinetic_scrolling(false)
        .overflow(Overflow::Hidden)
        .child(&content_stack)
        .css_classes(["popup-container", "popup-morph-card"])
        .build();
    if detached {
        card_clip.add_css_class("detached");
    }
    if macos {
        card_clip.add_css_class("macos");
    }

    let fixed = Fixed::builder()
        .hexpand(true)
        .vexpand(true)
        .halign(Align::Fill)
        .valign(Align::Fill)
        .build();
    fixed.put(&card_clip, 0.0, 0.0);

    let stage = Overlay::builder()
        .hexpand(true)
        .vexpand(true)
        .halign(Align::Fill)
        .valign(Align::Fill)
        .css_classes(["popup-clip"])
        .build();
    stage.set_child(Some(&morph_bg));
    stage.add_overlay(&fixed);

    if reduced {
        window.add_css_class("reduced-motion");
    }
    window.set_child(Some(&stage));

    let state = Rc::new(RefCell::new(MorphState::default()));
    let is_open = Rc::new(Cell::new(false));
    let active_name: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let active_css: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let last_closed: Rc<RefCell<Option<(String, Instant)>>> = Rc::new(RefCell::new(None));
    let close_grace_gen = Rc::new(Cell::new(0u64));

    let host = Rc::new(MorphHost {
        window: window.clone(),
        morph_bg: morph_bg.clone(),
        fixed,
        card_clip: card_clip.clone(),
        content_stack,
        position: Cell::new(position),
        detached: Cell::new(detached),
        macos: Cell::new(macos),
        edge_clearance: Cell::new(clearance),
        is_open: is_open.clone(),
        active_name: active_name.clone(),
        active_css,
        last_closed: last_closed.clone(),
        close_grace_gen: close_grace_gen.clone(),
        state: state.clone(),
    });

    apply_host_edge(&host);

    // Pastikan input_region langsung tepat saat surface Wayland pertama kali di-map
    {
        let host_weak = Rc::downgrade(&host);
        window.connect_map(move |_| {
            if let Some(h) = host_weak.upgrade() {
                apply_geometry_frame(&h);
            }
        });
    }

    // Cairo draw: latar belakang popout yang me-morph mulus (Attached concave-ear / Detached)
    {
        let host_weak = Rc::downgrade(&host);
        morph_bg.set_draw_func(move |_, cr, width, height| {
            let _ = cr.save();
            cr.set_operator(cairo::Operator::Clear);
            let _ = cr.paint();
            let _ = cr.restore();

            let Some(h) = host_weak.upgrade() else {
                return;
            };
            let (bx, bw, bh, rev, op, bar_w, need_sync) = {
                let mut st = h.state.borrow_mut();
                if st.cur_reveal <= 0.002 && st.mode == AnimMode::Idle {
                    return;
                }
                let mut sync_flag = false;
                // Sinkronisasi tinggi dinamis saat konten (mis. scan Wi-Fi) bertambah tinggi
                if st.mode == AnimMode::Idle && h.is_open.get() {
                    if let Some(child) = h.content_stack.visible_child() {
                        let (_, nat_h, _, _) =
                            child.measure(Orientation::Vertical, st.cur_w.round() as i32);
                        let live_h = (nat_h as f64).max(96.0);
                        if (live_h - st.cur_h).abs() > 2.0 {
                            st.cur_h = live_h;
                            st.to_h = live_h;
                            if !st.pending_resize_sync {
                                st.pending_resize_sync = true;
                                sync_flag = true;
                            }
                        }
                    }
                }
                let eff_w = if width > 100 { width as f64 } else { st.bar_w };
                let vis_h = (st.cur_h * st.cur_reveal).max(0.0);
                (
                    st.cur_x,
                    st.cur_w,
                    vis_h,
                    st.cur_reveal,
                    st.cur_opacity,
                    eff_w,
                    sync_flag,
                )
            };

            if need_sync {
                let h_sync = h.clone();
                glib::idle_add_local_once(move || {
                    h_sync.state.borrow_mut().pending_resize_sync = false;
                    apply_geometry_frame(&h_sync);
                });
            }

            if bh < 1.0 || height <= 4 {
                return;
            }

            let stage_h = height as f64;
            let pos = h.position.get();
            if h.detached.get() {
                let mac = h.macos.get();
                let rad = if mac { 18.0 } else { 20.0 };
                let gap = DETACHED_GAP as f64;
                let slide_offset = (1.0 - rev) * 14.0;
                let by = match pos {
                    BarPosition::Top => gap - slide_offset,
                    BarPosition::Bottom => (stage_h - gap - bh) + slide_offset,
                };
                draw_morph_detached(cr, bx, by, bw, bh, rad, mac, op);
            } else {
                let edge = match pos {
                    BarPosition::Top => AttachEdge::Top,
                    BarPosition::Bottom => AttachEdge::Bottom,
                };
                // Dynamic concave-ear morph (Caelestia corner-fill + melt out of bar)
                let ear_grow = smoothstep(0.0, 0.40, rev);
                let dist_left = bx.max(0.0);
                let dist_right = (bar_w - (bx + bw)).max(0.0);
                let ear_left = EAR_RADIUS * ear_grow * smoothstep(2.0, 24.0, dist_left);
                let ear_right = EAR_RADIUS * ear_grow * smoothstep(2.0, 24.0, dist_right);
                let edge_ear_left = EAR_RADIUS * ear_grow * (1.0 - smoothstep(0.0, 12.0, dist_left));
                let edge_ear_right =
                    EAR_RADIUS * ear_grow * (1.0 - smoothstep(0.0, 12.0, dist_right));
                draw_morph_attached(
                    cr,
                    bx,
                    bw,
                    bh,
                    stage_h,
                    edge,
                    ear_left,
                    ear_right,
                    edge_ear_left,
                    edge_ear_right,
                    CARD_RADIUS,
                );
            }
        });
    }

    // Redraw otomatis saat tema warna berubah
    {
        let weak_bg = morph_bg.downgrade();
        crate::theme::on_change(move || {
            if let Some(bg) = weak_bg.upgrade() {
                bg.queue_draw();
            }
        });
    }

    // Auto-close saat klik di luar kartu — beri jeda 75ms agar klik ke ikon bar lain
    // langsung masuk ke jalur morph tanpa sempat menutup & membuka ulang.
    {
        let host_weak = Rc::downgrade(&host);
        let listeners_focus = listeners.clone();
        window.connect_is_active_notify(move |win| {
            let Some(h) = host_weak.upgrade() else {
                return;
            };
            if !win.is_active() && h.is_open.get() {
                let gen = h.close_grace_gen.get().wrapping_add(1);
                h.close_grace_gen.set(gen);
                let h_delayed = h.clone();
                let listeners_delayed = listeners_focus.clone();
                glib::timeout_add_local_once(
                    Duration::from_millis(FOCUS_CLOSE_GRACE_MS),
                    move || {
                        if h_delayed.close_grace_gen.get() == gen
                            && h_delayed.is_open.get()
                            && !h_delayed.window.is_active()
                        {
                            if let Some(active) = h_delayed.active_name.borrow().clone() {
                                *h_delayed.last_closed.borrow_mut() = Some((active, Instant::now()));
                            }
                            start_close(&h_delayed, &listeners_delayed, false);
                        }
                    },
                );
            }
        });
    }

    // Tutup halus dengan tombol Escape
    {
        let key_ctrl = EventControllerKey::new();
        let host_weak = Rc::downgrade(&host);
        let listeners_esc = listeners;
        key_ctrl.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if let Some(h) = host_weak.upgrade() {
                    if h.is_open.get() {
                        start_close(&h, &listeners_esc, false);
                        return glib::Propagation::Stop;
                    }
                }
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key_ctrl);
    }

    host
}

fn start_close(
    host: &Rc<MorphHost>,
    listeners: &RefCell<Vec<StateListener>>,
    immediate: bool,
) {
    host.is_open.set(false);
    *host.active_name.borrow_mut() = None;
    notify_listeners(listeners, None);

    let reduced = immediate || motion::reduced_motion();
    if reduced {
        {
            let mut st = host.state.borrow_mut();
            st.mode = AnimMode::Idle;
            st.cur_reveal = 0.0;
            st.cur_opacity = 0.0;
        }
        host.window.set_visible(false);
        return;
    }

    let need_tick = {
        let mut st = host.state.borrow_mut();
        st.mode = AnimMode::Closing;
        st.started_at = Instant::now();
        st.dur_ms = motion::dur(CLOSE_MS).max(1);
        st.from_x = st.cur_x;
        st.from_w = st.cur_w;
        st.from_h = st.cur_h;
        st.to_x = st.cur_x;
        st.to_w = st.cur_w;
        st.to_h = st.cur_h;
        st.from_reveal = st.cur_reveal.clamp(0.0, 1.0);
        st.to_reveal = 0.0;
        !st.tick_active
    };

    if need_tick {
        start_tick_loop(host);
    }
}

fn start_tick_loop(host: &Rc<MorphHost>) {
    host.state.borrow_mut().tick_active = true;
    let host_ref = host.clone();
    // Tempelkan tick callback langsung pada `window` (selalu punya FrameClock aktif saat presented)
    host.window.add_tick_callback(move |_, _| {
        let (done, hide_window) = {
            let mut st = host_ref.state.borrow_mut();
            let mode = st.mode;
            if mode == AnimMode::Idle {
                st.tick_active = false;
                return glib::ControlFlow::Break;
            }

            // Re-measure tinggi target sekali setelah window ter-realize agar akurat di buka pertama
            if st.recheck_height {
                st.recheck_height = false;
                if let Some(child) = host_ref.content_stack.visible_child() {
                    let (_, nat_h, _, _) =
                        child.measure(Orientation::Vertical, st.to_w.round() as i32);
                    let real_h = (nat_h as f64).max(96.0);
                    if (real_h - st.to_h).abs() > 2.0 {
                        st.to_h = real_h;
                        if mode == AnimMode::Opening {
                            st.from_h = real_h;
                            st.cur_h = real_h;
                        }
                    }
                }
            }

            let elapsed_ms = st.started_at.elapsed().as_secs_f64() * 1000.0;
            let t = (elapsed_ms / st.dur_ms.max(1) as f64).clamp(0.0, 1.0) as f32;

            let spatial_curve = match mode {
                AnimMode::Closing => motion::CURVE_M3_DEFAULT_EFFECTS,
                _ => motion::CURVE_M3_DEFAULT_SPATIAL,
            };
            let p_spatial = motion::cubic_bezier(spatial_curve, t) as f64;
            let p_effects = motion::cubic_bezier(motion::CURVE_M3_DEFAULT_EFFECTS, t) as f64;

            st.cur_x = st.from_x + (st.to_x - st.from_x) * p_spatial;
            st.cur_w = (st.from_w + (st.to_w - st.from_w) * p_spatial).max(24.0);
            st.cur_h = (st.from_h + (st.to_h - st.from_h) * p_spatial).max(24.0);

            let win_w = host_ref.window.width() as f64;
            if win_w > 100.0 {
                st.bar_w = win_w;
            }
            let max_x = (st.bar_w - st.cur_w).max(0.0);
            st.cur_x = st.cur_x.clamp(0.0, max_x);

            let raw_rev = st.from_reveal + (st.to_reveal - st.from_reveal) * p_spatial;
            st.cur_reveal = match mode {
                AnimMode::Closing => raw_rev.clamp(0.0, 1.0),
                _ => raw_rev.clamp(0.0, 1.015),
            };
            st.cur_opacity = match mode {
                AnimMode::Opening => p_effects.clamp(0.0, 1.0),
                AnimMode::Morphing => 1.0,
                AnimMode::Closing => (1.0 - p_effects).clamp(0.0, 1.0),
                AnimMode::Idle => 1.0,
            };

            if t >= 1.0 {
                st.cur_x = st.to_x;
                st.cur_w = st.to_w;
                st.cur_h = st.to_h;
                st.cur_reveal = st.to_reveal;
                st.cur_opacity = if mode == AnimMode::Closing { 0.0 } else { 1.0 };
                let was_closing = mode == AnimMode::Closing;
                st.mode = AnimMode::Idle;
                st.tick_active = false;
                (true, was_closing)
            } else {
                (false, false)
            }
        };

        apply_geometry_frame(&host_ref);

        if done {
            if hide_window {
                host_ref.window.set_visible(false);
            }
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

fn apply_geometry_frame(host: &MorphHost) {
    let (bx, bw, full_h, vis_h, rev, op) = {
        let st = host.state.borrow();
        let vis_h = (st.cur_h * st.cur_reveal).max(1.0);
        (st.cur_x, st.cur_w, st.cur_h, vis_h, st.cur_reveal, st.cur_opacity)
    };

    let stage_h = (host.window.height() as f64).max(full_h + 64.0);
    let pos = host.position.get();
    let detached = host.detached.get();
    let by = if detached {
        let gap = DETACHED_GAP as f64;
        let slide = (1.0 - rev) * 14.0;
        match pos {
            BarPosition::Top => gap - slide,
            BarPosition::Bottom => (stage_h - gap - vis_h) + slide,
        }
    } else {
        match pos {
            BarPosition::Top => 0.0,
            BarPosition::Bottom => (stage_h - vis_h).max(0.0),
        }
    };

    let w_px = bw.round().max(1.0) as i32;
    let h_px = vis_h.round().max(1.0) as i32;
    let full_h_px = full_h.round().max(1.0) as i32;

    // `content_stack` berukuran penuh (`w_px x full_h_px`), digeser mulus lewat `vadjustment`
    // di dalam `card_clip` (`ScrolledWindow` External) sehingga kartu benar-benar tumbuh dari bar!
    host.content_stack.set_size_request(w_px, full_h_px);
    host.content_stack.set_opacity(op);
    host.card_clip.set_size_request(w_px, h_px);
    let scroll_y = match pos {
        BarPosition::Top => (full_h - vis_h).max(0.0),
        BarPosition::Bottom => 0.0,
    };
    host.card_clip.vadjustment().set_value(scroll_y);
    host.fixed.move_(&host.card_clip, bx.round(), by.round());
    host.morph_bg.queue_draw();

    // Input region Wayland tepat seukuran kartu agar area di luar kartu 100% click-through
    update_input_region(&host.window, bx.round() as i32, by.round() as i32, w_px, h_px);
}

fn update_input_region(window: &ApplicationWindow, x: i32, y: i32, w: i32, h: i32) {
    let Some(surface) = window.surface() else {
        return;
    };
    let rect = cairo::RectangleInt::new(x.max(0), y.max(0), w.max(1), h.max(1));
    let region = cairo::Region::create_rectangle(&rect);
    surface.set_input_region(&region);
}

fn apply_host_edge(host: &MorphHost) {
    let pos = host.position.get();
    let detached = host.detached.get();
    let extra = host.edge_clearance.get();
    let gap = if detached {
        extra
    } else {
        extra.saturating_sub(1).max(0)
    };
    match pos {
        BarPosition::Top => {
            host.window.set_margin(Edge::Top, gap);
            host.window.set_margin(Edge::Bottom, 0);
            motion::set_class(&host.card_clip, "from-top", true);
            motion::set_class(&host.card_clip, "from-bottom", false);
        }
        BarPosition::Bottom => {
            host.window.set_margin(Edge::Top, 0);
            host.window.set_margin(Edge::Bottom, gap);
            motion::set_class(&host.card_clip, "from-top", false);
            motion::set_class(&host.card_clip, "from-bottom", true);
        }
    }
}

fn compute_target_x(
    trigger: &impl IsA<Widget>,
    bar_root: &impl IsA<Widget>,
    bar_w: f64,
    card_w: f64,
    detached: bool,
) -> f64 {
    let Some(bounds) = trigger.compute_bounds(bar_root) else {
        return if detached {
            (bar_w - card_w - DETACHED_EDGE_PAD).max(0.0)
        } else {
            (bar_w - card_w).max(0.0)
        };
    };

    let tx = bounds.x() as f64;
    let tw = bounds.width() as f64;
    let center = tx + tw * 0.5;

    if detached {
        let min_x = DETACHED_EDGE_PAD;
        let max_x = (bar_w - card_w - DETACHED_EDGE_PAD).max(min_x);
        return (center - card_w * 0.5).clamp(min_x, max_x);
    }

    let edge_snap = 72.0;
    if (bar_w - (tx + tw)) <= edge_snap || center >= bar_w - card_w * 0.5 {
        (bar_w - card_w).max(0.0)
    } else if tx <= edge_snap || center <= card_w * 0.5 {
        0.0
    } else {
        let min_x = EAR_RADIUS;
        let max_x = (bar_w - card_w - EAR_RADIUS).max(min_x);
        (center - card_w * 0.5).clamp(min_x, max_x)
    }
}

fn notify_listeners(listeners: &RefCell<Vec<StateListener>>, active_page: Option<&str>) {
    for cb in listeners.borrow().iter() {
        cb(active_page);
    }
}
