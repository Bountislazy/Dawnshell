use crate::motion;
use crate::settings::{BarEdge, BarStyle};
use crate::theme;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Button, DrawingArea, EventControllerKey,
    EventControllerMotion, GestureClick,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::rc::Rc;

/// Aksi pada 3 sektor radial 120° ala Hakuspace `NavigationPanel.qml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadialAction {
    Clipboard,
    Ocr,
    Drawing,
}

impl RadialAction {
    const ALL: [Self; 3] = [Self::Clipboard, Self::Ocr, Self::Drawing];

    fn title(self) -> &'static str {
        match self {
            Self::Clipboard => "Clipboard",
            Self::Ocr => "OCR Teks",
            Self::Drawing => "Drawing",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Self::Clipboard => "Riwayat salinan",
            Self::Ocr => "Ekstrak teks layar",
            Self::Drawing => "Coretan langsung di layar",
        }
    }

    /// Sudut sektor (derajat, 0° kanan, 90° bawah) mengikuti `NavigationGeometry.js` Hakuspace.
    fn sector_angles(self, bottom_edge: bool) -> (f64, f64, f64) {
        let (s, e, mid) = match self {
            Self::Clipboard => (210.0, 330.0, 270.0),
            Self::Ocr => (90.0, 210.0, 150.0),
            Self::Drawing => (330.0, 450.0, 30.0),
        };
        if !bottom_edge {
            (s, e, mid)
        } else {
            let ns = ((-e) % 360.0 + 360.0) % 360.0;
            let nmid = ((-mid) % 360.0 + 360.0) % 360.0;
            (ns, ns + 120.0, nmid)
        }
    }
}

const WHEEL_RADIUS: f64 = 88.0;
const OUTER_SECTOR_R: f64 = 79.0;
const INNER_SECTOR_R: f64 = 27.0;
const HUB_RADIUS: f64 = 21.0;
const FLARE_EAR_R: f64 = 18.0;

struct RadialState {
    open_spring: motion::Spring,
    angle_spring: motion::Spring,
    hover_spring: motion::Spring,
    frame_delta: motion::FrameDelta,
    opening: bool,
    tick_active: bool,
    selected: usize,
    hovered: Option<usize>,
    hub_hovered: bool,
    anchor_x: f64,
    bar_edge: BarEdge,
    bar_style: BarStyle,
}

impl Default for RadialState {
    fn default() -> Self {
        Self {
            open_spring: motion::Spring::at(0.0, motion::SPRING_MAIN),
            angle_spring: motion::Spring::at(270.0, motion::SPRING_MAIN),
            hover_spring: motion::Spring::at(0.0, motion::SPRING_MAIN),
            frame_delta: motion::FrameDelta::new(),
            opening: false,
            tick_active: false,
            selected: 0,
            hovered: None,
            hub_hovered: false,
            anchor_x: 132.0,
            bar_edge: BarEdge::Top,
            bar_style: BarStyle::Frame,
        }
    }
}

type ActionCallback = Rc<dyn Fn(RadialAction)>;

/// Menu shortcut radial berbentuk iris lingkaran 3-sektor ala Hakuspace (`NavigationPanel.qml`):
/// - Berada tepat di samping Workspaces di bar (`Clipboard`, `OCR`, `Drawing`)
/// - Sektor aksen 120° berputar mulus mengikuti kursor/keyboard via `SPRING_MAIN` (`FrameClock`)
/// - Telinga concave menyatu mulus ke tepi bar (`Frame`) atau lingkaran mengambang (`Transparent`)
/// - 0% CPU & 0 tick aktif saat tertutup maupun saat diam.
#[derive(Clone)]
pub struct RadialMenu {
    pub trigger: Button,
    window: ApplicationWindow,
    canvas: DrawingArea,
    state: Rc<RefCell<RadialState>>,
    edge_clearance: Rc<Cell<i32>>,
    on_action: ActionCallback,
}

impl RadialMenu {
    pub fn new<F>(
        app: &Application,
        initial_edge: BarEdge,
        initial_style: BarStyle,
        on_action: F,
    ) -> Self
    where
        F: Fn(RadialAction) + 'static,
    {
        // Tombol pemicu lingkaran mini berikon iris 3-bilah di samping Workspaces
        let glyph_area = DrawingArea::builder()
            .content_width(16)
            .content_height(16)
            .halign(Align::Center)
            .valign(Align::Center)
            .can_target(false)
            .build();

        let trigger = Button::builder()
            .child(&glyph_area)
            .can_focus(false)
            .valign(Align::Center)
            .tooltip_text("Menu Pintasan Radial (Clipboard • OCR • Drawing)")
            .css_classes(["radial-trigger-btn"])
            .build();

        let trigger_draw = trigger.clone();
        glyph_area.set_draw_func(move |_, cr, w, h| {
            let active = trigger_draw.has_css_class("open");
            draw_trigger_iris_glyph(cr, w as f64, h as f64, active);
        });
        {
            let weak_g = glyph_area.downgrade();
            theme::on_change(move || {
                if let Some(g) = weak_g.upgrade() {
                    g.queue_draw();
                }
            });
        }

        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["radial-menu-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-radial");
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Right, true);

        let canvas = DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .build();
        window.set_child(Some(&canvas));

        let mut init_st = RadialState::default();
        init_st.bar_edge = initial_edge;
        init_st.bar_style = initial_style;
        let (_, _, init_mid) = RadialAction::Clipboard.sector_angles(initial_edge == BarEdge::Bottom);
        init_st.angle_spring.snap(init_mid);
        let state = Rc::new(RefCell::new(init_st));
        let edge_clearance = Rc::new(Cell::new(3));

        let this = Self {
            trigger: trigger.clone(),
            window: window.clone(),
            canvas: canvas.clone(),
            state: state.clone(),
            edge_clearance,
            on_action: Rc::new(on_action),
        };

        this.apply_edge_margins();

        // Render Cairo roda radial 3-sektor ala Hakuspace
        {
            let st_draw = state.clone();
            canvas.set_draw_func(move |_, cr, w, h| {
                draw_radial_wheel(cr, w as f64, h as f64, &st_draw.borrow());
            });
        }
        {
            let weak_c = canvas.downgrade();
            theme::on_change(move || {
                if let Some(c) = weak_c.upgrade() {
                    c.queue_draw();
                }
            });
        }

        // Hover pointer pada sektor radial & hub tengah
        {
            let motion_ctrl = EventControllerMotion::new();
            let rm_m = this.clone();
            motion_ctrl.connect_motion(move |_, x, y| {
                rm_m.handle_pointer_move(x, y);
            });
            let rm_l = this.clone();
            motion_ctrl.connect_leave(move |_| {
                let changed = {
                    let mut st = rm_l.state.borrow_mut();
                    let was = st.hovered.take().is_some() || st.hub_hovered;
                    st.hub_hovered = false;
                    st.hover_spring.set_target(0.0);
                    was
                };
                if changed {
                    rm_l.ensure_tick();
                    rm_l.canvas.queue_draw();
                }
            });
            canvas.add_controller(motion_ctrl);
        }

        // Klik kiri: eksekusi sektor, tutup jika klik hub tengah atau di luar lingkaran
        {
            let click = GestureClick::builder().button(1).build();
            let rm_c = this.clone();
            click.connect_pressed(move |_, _, x, y| {
                rm_c.handle_click(x, y);
            });
            canvas.add_controller(click);
        }

        // Klik kanan di mana saja -> tutup cepat
        {
            let rclick = GestureClick::builder().button(3).build();
            let rm_r = this.clone();
            rclick.connect_pressed(move |_, _, _, _| {
                rm_r.close();
            });
            canvas.add_controller(rclick);
        }

        // Navigasi keyboard: Esc tutup, Left/Right/Tab putar sektor, Enter eksekusi, 1/2/3 langsung
        {
            let key_ctrl = EventControllerKey::new();
            let rm_k = this.clone();
            key_ctrl.connect_key_pressed(move |_, key, _, _| match key {
                gdk::Key::Escape => {
                    rm_k.close();
                    glib::Propagation::Stop
                }
                gdk::Key::Left | gdk::Key::Up | gdk::Key::ISO_Left_Tab => {
                    rm_k.step_selection(-1);
                    glib::Propagation::Stop
                }
                gdk::Key::Right | gdk::Key::Down | gdk::Key::Tab => {
                    rm_k.step_selection(1);
                    glib::Propagation::Stop
                }
                gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space => {
                    let idx = rm_k.state.borrow().selected;
                    rm_k.activate_index(idx);
                    glib::Propagation::Stop
                }
                gdk::Key::_1 => {
                    rm_k.activate_index(0);
                    glib::Propagation::Stop
                }
                gdk::Key::_2 => {
                    rm_k.activate_index(1);
                    glib::Propagation::Stop
                }
                gdk::Key::_3 => {
                    rm_k.activate_index(2);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            });
            window.add_controller(key_ctrl);
        }

        this
    }

    pub fn set_bar_geometry(&self, edge: BarEdge, style: BarStyle, extra_clearance: i32) {
        let mut st = self.state.borrow_mut();
        let edge_changed = st.bar_edge != edge;
        st.bar_edge = edge;
        st.bar_style = style;
        if edge_changed {
            let (_, _, mid) = RadialAction::ALL[st.selected].sector_angles(edge == BarEdge::Bottom);
            st.angle_spring.snap(mid);
        }
        drop(st);
        self.edge_clearance.set(extra_clearance.max(0));
        self.apply_edge_margins();
        self.canvas.queue_draw();
    }

    fn apply_edge_margins(&self) {
        let (edge, style) = {
            let st = self.state.borrow();
            (st.bar_edge, st.bar_style)
        };
        let extra = self.edge_clearance.get();
        let offset = match style {
            BarStyle::Frame => extra.saturating_sub(1).max(0),
            BarStyle::Transparent => extra + 6,
        };
        match edge {
            BarEdge::Top => {
                self.window.set_margin(Edge::Top, offset);
                self.window.set_margin(Edge::Bottom, 0);
            }
            BarEdge::Bottom => {
                self.window.set_margin(Edge::Top, 0);
                self.window.set_margin(Edge::Bottom, offset);
            }
        }
    }

    pub fn toggle_from(&self, bar_root: &impl IsA<gtk::Widget>) {
        if self.window.is_visible() && self.state.borrow().opening {
            self.close();
            return;
        }
        let ref_w: gtk::Widget = bar_root
            .root()
            .map(|r| r.upcast())
            .unwrap_or_else(|| bar_root.clone().upcast());
        let anchor_x = self
            .trigger
            .compute_bounds(&ref_w)
            .map(|b| b.x() as f64 + b.width() as f64 * 0.5)
            .unwrap_or(132.0);
        self.open_at(anchor_x);
    }

    pub fn open_at(&self, anchor_x: f64) {
        self.apply_edge_margins();
        self.window.set_keyboard_mode(KeyboardMode::Exclusive);
        motion::set_class(&self.trigger, "open", true);
        if let Some(child) = self.trigger.child() {
            child.queue_draw();
        }

        if motion::reduced_motion() {
            {
                let mut st = self.state.borrow_mut();
                st.anchor_x = anchor_x;
                st.opening = true;
                st.hovered = None;
                st.hub_hovered = false;
                st.open_spring.snap(1.0);
                st.hover_spring.snap(0.0);
                let (_, _, mid) =
                    RadialAction::ALL[st.selected].sector_angles(st.bar_edge == BarEdge::Bottom);
                st.angle_spring.snap(mid);
                st.tick_active = false;
            }
            self.canvas.queue_draw();
            self.window.present();
            return;
        }

        {
            let mut st = self.state.borrow_mut();
            st.anchor_x = anchor_x;
            if !self.window.is_visible() {
                st.open_spring.snap(0.0);
                st.hover_spring.snap(0.0);
                let (_, _, mid) =
                    RadialAction::ALL[st.selected].sector_angles(st.bar_edge == BarEdge::Bottom);
                st.angle_spring.snap(mid);
                st.frame_delta.reset();
            }
            st.opening = true;
            st.hovered = None;
            st.hub_hovered = false;
            st.open_spring.set_target(1.0);
            st.hover_spring.set_target(0.0);
        }
        self.canvas.queue_draw();
        self.window.present();
        self.ensure_tick();
    }

    pub fn close(&self) {
        self.window.set_keyboard_mode(KeyboardMode::None);
        motion::set_class(&self.trigger, "open", false);
        if let Some(child) = self.trigger.child() {
            child.queue_draw();
        }

        if !self.window.is_visible() || motion::reduced_motion() {
            {
                let mut st = self.state.borrow_mut();
                st.opening = false;
                st.hovered = None;
                st.hub_hovered = false;
                st.open_spring.snap(0.0);
                st.hover_spring.snap(0.0);
                st.tick_active = false;
            }
            self.window.set_visible(false);
            return;
        }

        {
            let mut st = self.state.borrow_mut();
            st.opening = false;
            st.hovered = None;
            st.hub_hovered = false;
            st.open_spring.set_target(0.0);
            st.hover_spring.set_target(0.0);
        }
        self.ensure_tick();
    }

    fn wheel_center(&self, width: f64, height: f64, st: &RadialState) -> (f64, f64) {
        wheel_center_coords(width, height, st.anchor_x, st.bar_edge, st.bar_style)
    }

    fn handle_pointer_move(&self, x: f64, y: f64) {
        let w = self.canvas.width() as f64;
        let h = self.canvas.height() as f64;
        if w <= 1.0 || h <= 1.0 {
            return;
        }

        let (need_tick, cursor_hand) = {
            let mut st = self.state.borrow_mut();
            if !st.opening {
                return;
            }
            let (cx, cy) = self.wheel_center(w, h, &st);
            let hit = hit_test_wheel(x - cx, y - cy, st.bar_edge == BarEdge::Bottom);
            match hit {
                WheelHit::Sector(idx) => {
                    let prev_h = st.hovered;
                    st.hovered = Some(idx);
                    st.hub_hovered = false;
                    let sel_changed = st.selected != idx;
                    st.selected = idx;
                    if sel_changed || prev_h != Some(idx) {
                        let (_, _, tgt) = RadialAction::ALL[idx]
                            .sector_angles(st.bar_edge == BarEdge::Bottom);
                        let cur_ang = st.angle_spring.value();
                        let next_ang = shortest_angle_target(cur_ang, tgt);
                        st.angle_spring.set_target(next_ang);
                        st.hover_spring.set_target(1.0);
                        (true, true)
                    } else {
                        (false, true)
                    }
                }
                WheelHit::Hub => {
                    let changed = st.hovered.take().is_some() || !st.hub_hovered;
                    st.hub_hovered = true;
                    st.hover_spring.set_target(0.0);
                    (changed, true)
                }
                WheelHit::Outside => {
                    let changed = st.hovered.take().is_some() || st.hub_hovered;
                    st.hub_hovered = false;
                    st.hover_spring.set_target(0.0);
                    (changed, false)
                }
            }
        };

        let cursor = if cursor_hand { "pointer" } else { "default" };
        self.canvas
            .set_cursor(gdk::Cursor::from_name(cursor, None).as_ref());
        if need_tick {
            self.ensure_tick();
            self.canvas.queue_draw();
        }
    }

    fn handle_click(&self, x: f64, y: f64) {
        let w = self.canvas.width() as f64;
        let h = self.canvas.height() as f64;
        let hit = {
            let st = self.state.borrow();
            let (cx, cy) = self.wheel_center(w, h, &st);
            hit_test_wheel(x - cx, y - cy, st.bar_edge == BarEdge::Bottom)
        };
        match hit {
            WheelHit::Sector(idx) => self.activate_index(idx),
            WheelHit::Hub | WheelHit::Outside => self.close(),
        }
    }

    fn step_selection(&self, delta: isize) {
        {
            let mut st = self.state.borrow_mut();
            let count = RadialAction::ALL.len() as isize;
            let next = (st.selected as isize + delta).rem_euclid(count) as usize;
            st.selected = next;
            st.hovered = Some(next);
            let (_, _, tgt) =
                RadialAction::ALL[next].sector_angles(st.bar_edge == BarEdge::Bottom);
            let cur_ang = st.angle_spring.value();
            st.angle_spring
                .set_target(shortest_angle_target(cur_ang, tgt));
            st.hover_spring.set_target(1.0);
        }
        self.ensure_tick();
        self.canvas.queue_draw();
    }

    fn activate_index(&self, idx: usize) {
        let action = RadialAction::ALL[idx.min(RadialAction::ALL.len() - 1)];
        self.close();
        let cb = self.on_action.clone();
        // Jalankan aksi pada tick idle berikut agar layer radial mulai menutup mulus dulu
        glib::idle_add_local_once(move || cb(action));
    }

    fn ensure_tick(&self) {
        let start = {
            let mut st = self.state.borrow_mut();
            if st.tick_active {
                false
            } else {
                st.tick_active = true;
                st.frame_delta.reset();
                true
            }
        };
        if !start {
            return;
        }
        let this = self.clone();
        self.window.add_tick_callback(move |_, frame_clock| {
            let (keep, hide_win) = {
                let mut st = this.state.borrow_mut();
                if !st.tick_active {
                    return glib::ControlFlow::Break;
                }
                let dt = st.frame_delta.step(frame_clock);
                let m_open = st.open_spring.step(dt);
                let m_ang = st.angle_spring.step(dt);
                let m_hov = st.hover_spring.step(dt);
                let p = st.open_spring.value();
                if !st.opening && (!m_open || p <= 0.005) {
                    st.open_spring.snap(0.0);
                    st.hover_spring.snap(0.0);
                    st.tick_active = false;
                    (false, true)
                } else if !m_open && !m_ang && !m_hov {
                    st.tick_active = false;
                    (false, false)
                } else {
                    (true, false)
                }
            };

            this.canvas.queue_draw();
            if hide_win {
                this.window.set_visible(false);
            }
            if keep {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WheelHit {
    Hub,
    Sector(usize),
    Outside,
}

fn wheel_center_coords(
    _width: f64,
    height: f64,
    _anchor_x: f64,
    edge: BarEdge,
    style: BarStyle,
) -> (f64, f64) {
    let shell_r = WHEEL_RADIUS + 6.0;
    let cx = match style {
        // Menempel rata di pojok kiri layar (`x = 0`) ala Hakuspace `NavigationPanel.qml`
        BarStyle::Frame => shell_r,
        BarStyle::Transparent => shell_r + 10.0,
    };
    let cy_from_edge = match style {
        BarStyle::Frame => shell_r,
        BarStyle::Transparent => shell_r + 8.0,
    };
    let cy = match edge {
        BarEdge::Top => cy_from_edge,
        BarEdge::Bottom => (height - cy_from_edge).max(cy_from_edge),
    };
    (cx, cy)
}

fn normalize_deg(deg: f64) -> f64 {
    let a = deg % 360.0;
    if a < 0.0 { a + 360.0 } else { a }
}

fn shortest_angle_target(current: f64, target_deg: f64) -> f64 {
    let mut diff = (target_deg - current) % 360.0;
    if diff > 180.0 {
        diff -= 360.0;
    } else if diff < -180.0 {
        diff += 360.0;
    }
    current + diff
}

fn angle_in_sector(deg: f64, start_deg: f64, end_deg: f64) -> bool {
    let a = normalize_deg(deg);
    let s = normalize_deg(start_deg);
    let e = normalize_deg(end_deg);
    if s <= e {
        a >= s && a < e
    } else {
        a >= s || a < e
    }
}

fn hit_test_wheel(dx: f64, dy: f64, bottom_edge: bool) -> WheelHit {
    let dist = dx.hypot(dy);
    if dist <= HUB_RADIUS + 3.0 {
        return WheelHit::Hub;
    }
    if dist > WHEEL_RADIUS + 10.0 {
        return WheelHit::Outside;
    }
    let deg = normalize_deg(dy.atan2(dx).to_degrees());
    for (idx, act) in RadialAction::ALL.iter().enumerate() {
        let (s, e, _) = act.sector_angles(bottom_edge);
        if angle_in_sector(deg, s, e) {
            return WheelHit::Sector(idx);
        }
    }
    WheelHit::Outside
}

/// Gambar ikon mini iris 3-sektor di tombol pemicu bar samping Workspaces.
fn draw_trigger_iris_glyph(cr: &cairo::Context, w: f64, h: f64, open: bool) {
    let cx = w * 0.5;
    let cy = h * 0.5;
    let r_out = (w.min(h) * 0.45).max(5.5);
    let r_in = (r_out * 0.36).max(2.0);
    let pal = theme::current_palette();
    let (ar, ag, ab) = hex_to_rgb(pal.accent);
    let (tr, tg, tb) = hex_to_rgb(pal.text);
    let (br, bg, bb) = pal.bg_rgb();

    let _ = cr.save();
    cr.set_operator(cairo::Operator::Clear);
    let _ = cr.paint();
    let _ = cr.restore();

    let _ = cr.save();
    // 3 sektor mini berjarak rapi seperti roda radial Hakuspace
    let gap = 0.16_f64;
    for i in 0..3 {
        let a0 = -FRAC_PI_2 - PI / 3.0 + (i as f64) * (TAU / 3.0) + gap;
        let a1 = a0 + (TAU / 3.0) - gap * 2.0;
        cr.new_path();
        cr.arc(cx, cy, r_out, a0, a1);
        cr.arc_negative(cx, cy, r_in, a1, a0);
        cr.close_path();
        if open || i == 0 {
            cr.set_source_rgba(ar, ag, ab, if open { 1.0 } else { 0.95 });
        } else {
            cr.set_source_rgba(tr, tg, tb, 0.72);
        }
        let _ = cr.fill();
    }

    // Titik hub tengah
    cr.new_path();
    cr.arc(cx, cy, r_in * 0.52, 0.0, TAU);
    cr.set_source_rgba(br, bg, bb, 0.95);
    let _ = cr.fill();
    let _ = cr.restore();
}

/// Gambar penuh menu shortcut radial Hakuspace (concave flare backing + 3 sektor + accent wedge berputar + hub + label).
fn draw_radial_wheel(cr: &cairo::Context, w: f64, h: f64, st: &RadialState) {
    let _ = cr.save();
    cr.set_operator(cairo::Operator::Clear);
    let _ = cr.paint();
    let _ = cr.restore();

    let p = st.open_spring.value().clamp(0.0, 1.0);
    if p <= 0.004 || w <= 10.0 || h <= 10.0 {
        return;
    }

    let pal = theme::current_palette();
    let (bg_r, bg_g, bg_b) = pal.bg_rgb();
    let (sf_r, sf_g, sf_b) = hex_to_rgb(pal.surface);
    let (sh_r, sh_g, sh_b) = hex_to_rgb(pal.surface_hover);
    let (ac_r, ac_g, ac_b) = hex_to_rgb(pal.accent);
    let (oa_r, oa_g, oa_b) = hex_to_rgb(pal.on_accent);
    let (tx_r, tx_g, tx_b) = hex_to_rgb(pal.text);
    let (mu_r, mu_g, mu_b) = hex_to_rgb(pal.muted);

    let (cx_full, cy_full) = wheel_center_coords(w, h, st.anchor_x, st.bar_edge, st.bar_style);
    let bottom = st.bar_edge == BarEdge::Bottom;
    let attached = st.bar_style == BarStyle::Frame;
    let scale = 0.45 + 0.55 * p;
    let hov = st.hover_spring.value().clamp(0.0, 1.0);

    // Saat animasi buka/tutup di mode Frame, pusat lingkaran ikut memekar dari pojok kiri atas (0, 0)
    let shell_r = (WHEEL_RADIUS + 6.0) * scale;
    let (cx, cy) = if attached {
        let local_y = shell_r;
        (shell_r, if bottom { h - local_y } else { local_y })
    } else {
        (cx_full, cy_full)
    };

    let _ = cr.save();
    cr.set_operator(cairo::Operator::Over);

    // 1. Latar kubah pojok kiri atas ala Hakuspace (`x = 0` & `y = 0` rata tepi layar + bar):
    //    telinga concave atas-kanan menyatu ke bar, telinga concave bawah-kiri menyatu ke tepi kiri layar,
    //    busur lingkaran mulus memeluk kuadran kanan-bawah roda radial.
    let ear = FLARE_EAR_R * p;
    if attached {
        let _ = cr.save();
        if bottom {
            cr.translate(0.0, h);
            cr.scale(1.0, -1.0);
        }
        let dome_r = shell_r;
        let dome_edge = dome_r * 2.0;

        cr.new_path();
        cr.move_to(0.0, 0.0);
        cr.line_to(dome_edge + ear, 0.0);
        // Telinga concave atas-kanan (meleleh mulus ke tepi bar)
        if ear > 0.5 {
            cr.arc_negative(dome_edge + ear, ear, ear, -FRAC_PI_2, PI);
        }
        cr.line_to(dome_edge, dome_r);
        // Busur seperempat lingkaran kanan-bawah mengikuti kontur roda radial
        cr.arc(dome_r, dome_r, dome_r, 0.0, FRAC_PI_2);
        cr.line_to(ear, dome_edge);
        // Telinga concave bawah-kiri (meleleh mulus ke tepi kiri layar x = 0)
        if ear > 0.5 {
            cr.arc_negative(ear, dome_edge + ear, ear, -FRAC_PI_2, PI);
        }
        cr.line_to(0.0, 0.0);
        cr.close_path();

        for (lw, a) in [(12.0, 0.06), (6.0, 0.09), (2.5, 0.13)] {
            cr.set_source_rgba(0.0, 0.0, 0.0, a * p);
            cr.set_line_width(lw);
            let _ = cr.stroke_preserve();
        }
        cr.set_source_rgba(bg_r, bg_g, bg_b, 0.98 * p);
        let _ = cr.fill();
        let _ = cr.restore();
    } else {
        // Mode floating (macOS / Transparent): lingkaran kaca gelap lembut di pojok kiri atas
        cr.new_path();
        cr.arc(cx, cy, shell_r, 0.0, TAU);
        for (lw, a) in [(14.0, 0.07), (7.0, 0.11), (3.0, 0.15)] {
            cr.set_source_rgba(0.0, 0.0, 0.0, a * p);
            cr.set_line_width(lw);
            let _ = cr.stroke_preserve();
        }
        cr.set_source_rgba(bg_r, bg_g, bg_b, 0.95 * p);
        let _ = cr.fill();
    }

    // 2. Transformasi terpusat pada roda radial (cx, cy)
    let _ = cr.save();
    cr.translate(cx, cy);
    cr.scale(scale, scale);

    // Bingkai cincin tipis hairline di tepi luar roda
    cr.new_path();
    cr.arc(0.0, 0.0, WHEEL_RADIUS - 2.0, 0.0, TAU);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.08 * p);
    cr.set_line_width(1.25);
    let _ = cr.stroke();

    // 3. Tiga sektor dasar (120° masing-masing) dengan garis pemisah gelap membulat
    for act in RadialAction::ALL {
        let (s_deg, e_deg, _) = act.sector_angles(bottom);
        let s = s_deg.to_radians();
        let e = e_deg.to_radians();
        cr.new_path();
        cr.arc(0.0, 0.0, OUTER_SECTOR_R, s, e);
        cr.arc_negative(0.0, 0.0, INNER_SECTOR_R, e, s);
        cr.close_path();
        cr.set_source_rgba(sf_r, sf_g, sf_b, 0.94 * p);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(bg_r, bg_g, bg_b, p);
        cr.set_line_width(4.2);
        cr.set_line_join(cairo::LineJoin::Round);
        cr.set_line_cap(cairo::LineCap::Round);
        let _ = cr.stroke();
    }

    // 4. Sektor aksen 120° yang berputar mulus ala Hakuspace `activeWedgeCanvas`
    {
        let mid_deg = st.angle_spring.value();
        let s = (mid_deg - 60.0).to_radians();
        let e = (mid_deg + 60.0).to_radians();
        let wedge_scale = 1.0 + 0.045 * hov;

        let _ = cr.save();
        cr.scale(wedge_scale, wedge_scale);
        cr.new_path();
        cr.arc(0.0, 0.0, OUTER_SECTOR_R, s, e);
        cr.arc_negative(0.0, 0.0, INNER_SECTOR_R, e, s);
        cr.close_path();
        cr.set_source_rgba(ac_r, ac_g, ac_b, 0.96 * p);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(bg_r, bg_g, bg_b, p);
        cr.set_line_width(4.2);
        cr.set_line_join(cairo::LineJoin::Round);
        let _ = cr.stroke();
        let _ = cr.restore();
    }

    // 5. Ikon vektor tajam pada tiap sektor (bergeser keluar halus saat aktif/hover)
    let active_idx = st.hovered.unwrap_or(st.selected);
    for (idx, act) in RadialAction::ALL.iter().enumerate() {
        let (_, _, mid_deg) = act.sector_angles(bottom);
        let rad = mid_deg.to_radians();
        let is_active = idx == active_idx;
        let is_hov = st.hovered == Some(idx);
        let icon_r = (INNER_SECTOR_R + OUTER_SECTOR_R) * 0.5 + if is_hov { 3.5 * hov } else { 0.0 };
        let ix = icon_r * rad.cos();
        let iy = icon_r * rad.sin();
        let (ir, ig, ib) = if is_active {
            (oa_r, oa_g, oa_b)
        } else {
            (tx_r, tx_g, tx_b)
        };
        let iscale = if is_hov { 1.0 + 0.14 * hov } else { 1.0 };

        let _ = cr.save();
        cr.translate(ix, iy);
        cr.scale(iscale, iscale);
        draw_sector_icon(cr, *act, ir, ig, ib, p);
        let _ = cr.restore();
    }

    // 6. Hub lingkaran tengah (ikon iris atau `×` saat di-hover untuk menutup)
    cr.new_path();
    cr.arc(0.0, 0.0, HUB_RADIUS, 0.0, TAU);
    if st.hub_hovered {
        cr.set_source_rgba(sh_r, sh_g, sh_b, p);
    } else {
        cr.set_source_rgba(bg_r, bg_g, bg_b, p);
    }
    let _ = cr.fill_preserve();
    cr.set_source_rgba(ac_r, ac_g, ac_b, if st.hub_hovered { 0.95 } else { 0.65 } * p);
    cr.set_line_width(1.8);
    let _ = cr.stroke();

    if st.hub_hovered {
        let d = 5.5;
        cr.new_path();
        cr.move_to(-d, -d);
        cr.line_to(d, d);
        cr.move_to(d, -d);
        cr.line_to(-d, d);
        cr.set_source_rgba(tx_r, tx_g, tx_b, p);
        cr.set_line_width(2.0);
        cr.set_line_cap(cairo::LineCap::Round);
        let _ = cr.stroke();
    } else {
        // Emblem pusat kecil bergaya lensa/aperture
        cr.new_path();
        cr.arc(0.0, 0.0, 5.2, 0.0, TAU);
        cr.set_source_rgba(ac_r, ac_g, ac_b, 0.9 * p);
        let _ = cr.fill();
    }

    let _ = cr.restore(); // keluar transform roda

    // 7. Kapsul label aktif tepat di bawah (atau di atas saat bar bawah) roda radial
    let active_act = RadialAction::ALL[active_idx];
    let title = if st.hub_hovered {
        "Tutup Menu"
    } else {
        active_act.title()
    };
    let sub = if st.hub_hovered {
        "Esc / klik luar"
    } else {
        active_act.subtitle()
    };
    let pill_y = if bottom {
        cy - shell_r - 36.0
    } else {
        cy + shell_r + 12.0
    };
    draw_caption_pill(
        cr,
        cx,
        pill_y,
        title,
        sub,
        (bg_r, bg_g, bg_b),
        (tx_r, tx_g, tx_b),
        (mu_r, mu_g, mu_b),
        (ac_r, ac_g, ac_b),
        p,
    );

    let _ = cr.restore();
}

/// Gambar ikon vektor crisp (24x24 lokal) untuk Clipboard, OCR, dan Drawing.
fn draw_sector_icon(cr: &cairo::Context, act: RadialAction, r: f64, g: f64, b: f64, alpha: f64) {
    cr.set_source_rgba(r, g, b, alpha);
    cr.set_line_width(2.0);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);

    match act {
        RadialAction::Clipboard => {
            // Papan clipboard + penjepit atas + 2 baris teks
            rounded_rect(cr, -7.5, -7.0, 15.0, 17.0, 2.8);
            let _ = cr.stroke();
            rounded_rect(cr, -3.5, -9.8, 7.0, 4.2, 1.5);
            let _ = cr.fill();
            cr.new_path();
            cr.move_to(-3.8, 0.5);
            cr.line_to(3.8, 0.5);
            cr.move_to(-3.8, 4.8);
            cr.line_to(1.8, 4.8);
            let _ = cr.stroke();
        }
        RadialAction::Ocr => {
            // 4 siku scanner sudut + huruf "T" di tengah
            let s = 9.2;
            let k = 4.2;
            cr.new_path();
            // Kiri atas
            cr.move_to(-s, -s + k);
            cr.line_to(-s, -s);
            cr.line_to(-s + k, -s);
            // Kanan atas
            cr.move_to(s - k, -s);
            cr.line_to(s, -s);
            cr.line_to(s, -s + k);
            // Kanan bawah
            cr.move_to(s, s - k);
            cr.line_to(s, s);
            cr.line_to(s - k, s);
            // Kiri bawah
            cr.move_to(-s + k, s);
            cr.line_to(-s, s);
            cr.line_to(-s, s - k);
            let _ = cr.stroke();

            // Huruf T tajam di tengah
            cr.set_line_width(2.2);
            cr.new_path();
            cr.move_to(-4.5, -3.6);
            cr.line_to(4.5, -3.6);
            cr.move_to(0.0, -3.6);
            cr.line_to(0.0, 5.2);
            let _ = cr.stroke();
        }
        RadialAction::Drawing => {
            // Pena diagonal + guratan tinta melengkung halus
            cr.new_path();
            cr.move_to(-8.2, 8.2);
            cr.line_to(-5.8, 2.4);
            cr.line_to(4.6, -8.0);
            cr.line_to(8.0, -4.6);
            cr.line_to(-2.4, 5.8);
            cr.close_path();
            let _ = cr.stroke();

            // Garis aksen tinta melengkung di bawah
            cr.new_path();
            cr.move_to(-1.0, 8.6);
            cr.curve_to(2.5, 6.2, 5.5, 10.2, 9.2, 7.6);
            let _ = cr.stroke();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_caption_pill(
    cr: &cairo::Context,
    cx: f64,
    top_y: f64,
    title: &str,
    sub: &str,
    bg: (f64, f64, f64),
    tx: (f64, f64, f64),
    mu: (f64, f64, f64),
    ac: (f64, f64, f64),
    alpha: f64,
) {
    cr.select_font_face("Ubuntu", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(11.5);
    let t_ext = cr.text_extents(title).ok();
    cr.select_font_face("Ubuntu", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
    cr.set_font_size(10.5);
    let s_ext = cr.text_extents(sub).ok();

    let tw = t_ext.map_or(60.0, |e| e.x_advance());
    let sw = s_ext.map_or(70.0, |e| e.x_advance());
    let sep_w = 14.0;
    let pad_x = 14.0;
    let pill_w = (tw + sep_w + sw + pad_x * 2.0).max(120.0);
    let pill_h = 26.0;
    let x = (cx - pill_w * 0.5).max(10.0);

    rounded_rect(cr, x, top_y, pill_w, pill_h, pill_h * 0.5);
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.22 * alpha);
    cr.set_line_width(4.0);
    let _ = cr.stroke_preserve();
    cr.set_source_rgba(bg.0, bg.1, bg.2, 0.96 * alpha);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.09 * alpha);
    cr.set_line_width(1.0);
    let _ = cr.stroke();

    let baseline = top_y + pill_h * 0.5 + 3.8;
    cr.select_font_face("Ubuntu", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(11.5);
    cr.set_source_rgba(tx.0, tx.1, tx.2, alpha);
    cr.move_to(x + pad_x, baseline);
    let _ = cr.show_text(title);

    // Titik pemisah aksen
    cr.new_path();
    cr.arc(x + pad_x + tw + sep_w * 0.5, top_y + pill_h * 0.5, 2.0, 0.0, TAU);
    cr.set_source_rgba(ac.0, ac.1, ac.2, 0.9 * alpha);
    let _ = cr.fill();

    cr.select_font_face("Ubuntu", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
    cr.set_font_size(10.5);
    cr.set_source_rgba(mu.0, mu.1, mu.2, alpha);
    cr.move_to(x + pad_x + tw + sep_w, baseline);
    let _ = cr.show_text(sub);
}

fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * FRAC_PI_2);
    cr.close_path();
}

fn hex_to_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.53, 0.75, 0.82);
    }
    let byte = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0) as f64 / 255.0;
    (byte(0), byte(2), byte(4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_test_covers_all_three_sectors_and_hub() {
        assert_eq!(hit_test_wheel(0.0, 0.0, false), WheelHit::Hub);
        assert_eq!(hit_test_wheel(0.0, -55.0, false), WheelHit::Sector(0)); // Clipboard (Atas)
        assert_eq!(hit_test_wheel(-50.0, 30.0, false), WheelHit::Sector(1)); // OCR (Kiri Bawah)
        assert_eq!(hit_test_wheel(50.0, 30.0, false), WheelHit::Sector(2)); // Drawing (Kanan Bawah)
        assert_eq!(hit_test_wheel(140.0, 0.0, false), WheelHit::Outside);
    }

    #[test]
    fn shortest_angle_wraps_cleanly_across_360() {
        assert!((shortest_angle_target(30.0, 270.0) - (-90.0)).abs() < 1e-6);
        assert!((shortest_angle_target(270.0, 30.0) - 390.0).abs() < 1e-6);
        assert!((shortest_angle_target(150.0, 270.0) - 270.0).abs() < 1e-6);
    }
}
