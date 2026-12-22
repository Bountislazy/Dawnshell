use crate::motion;
use crate::theme;
use crate::widgets::battery_popup::PowerProfile;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gio, glib, Align, Box, Button, DrawingArea, EventControllerMotion,
    EventControllerScroll, EventControllerScrollFlags, GestureClick, GestureDrag, Label,
    Orientation, Stack, StackTransitionType,
};
use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::fs;
use std::process::Command;
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

// ============================================================================
// Fisika Critically-Damped Spring (gaya Serpantinum, berbasis dt frame clock)
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f64,
    pub target: f64,
    pub vel: f64,
    pub omega: f64,
}

impl Spring {
    pub fn new(initial: f64, omega: f64) -> Self {
        Self {
            value: initial,
            target: initial,
            vel: 0.0,
            omega,
        }
    }

    pub fn set_target(&mut self, target: f64) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f64) {
        self.value = value;
        self.target = value;
        self.vel = 0.0;
    }

    pub fn snap_to_target(&mut self) {
        self.value = self.target;
        self.vel = 0.0;
    }

    /// Integrasi Euler semi-implisit critically-damped (zeta = 1.0):
    /// a = -ω²(x - target) - 2ωv
    pub fn step(&mut self, dt: f64) {
        let disp = self.value - self.target;
        let accel = -self.omega * self.omega * disp - 2.0 * self.omega * self.vel;
        self.vel += accel * dt;
        self.value += self.vel * dt;
        if self.is_settled(0.001) {
            self.value = self.target;
            self.vel = 0.0;
        }
    }

    pub fn is_settled(&self, eps: f64) -> bool {
        (self.target - self.value).abs() < eps && self.vel.abs() < eps * 2.0
    }
}

// ============================================================================
// Proyeksi Orbit 3D Diagonal (perspektif tata surya dari atas-samping)
// ============================================================================

/// Sudut kemiringan bidang orbit (-18° diagonal kanan-atas ke kiri-bawah).
const ORBIT_TILT: f64 = -0.31;
/// Rasio pemipihan perspektif vertikal (makin kecil = makin miring dari samping).
const ORBIT_SQUASH: f64 = 0.44;

/// Proyeksikan koordinat polar `(r, angle)` di bidang orbit 3D ke layar 2D.
/// Mengembalikan `(sx, sy, depth_z, depth_scale)`:
/// - `depth_z` ∈ `[-1.0, 1.0]` (`< 0` di belakang matahari/core, `>= 0` di depan kamera)
/// - `depth_scale` ∈ `[0.82, 1.18]` (efek perspektif ukuran jauh/dekat)
#[inline]
fn project_orbit(cx: f64, cy: f64, r: f64, angle: f64) -> (f64, f64, f64, f64) {
    let lx = r * angle.cos();
    let ly = r * angle.sin() * ORBIT_SQUASH;
    let cos_t = ORBIT_TILT.cos();
    let sin_t = ORBIT_TILT.sin();
    let sx = cx + lx * cos_t - ly * sin_t;
    let sy = cy + lx * sin_t + ly * cos_t;
    let depth_z = angle.sin();
    let depth_scale = 1.0 + depth_z * 0.16;
    (sx, sy, depth_z, depth_scale)
}

/// Kebalikan proyeksi `project_orbit` untuk hit-testing / drag di bidang orbit miring.
#[inline]
fn unproject_orbit_polar(x: f64, y: f64, cx: f64, cy: f64) -> (f64, f64) {
    let dx = x - cx;
    let dy = y - cy;
    let cos_t = (-ORBIT_TILT).cos();
    let sin_t = (-ORBIT_TILT).sin();
    let lx = dx * cos_t - dy * sin_t;
    let ly = (dx * sin_t + dy * cos_t) / ORBIT_SQUASH;
    let r = lx.hypot(ly);
    let mut ang = ly.atan2(lx);
    if ang < 0.0 {
        ang += TAU;
    }
    (r, ang)
}

#[inline]
fn angle_to_ring_fraction(angle: f64) -> f64 {
    let shifted = (angle + FRAC_PI_2).rem_euclid(TAU);
    (shifted / TAU).clamp(0.0, 1.0)
}

fn parse_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.53, 0.75, 0.82);
    }
    let byte = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(160) as f64 / 255.0;
    (byte(0), byte(2), byte(4))
}

/// Gambar setengah elips lintasan orbit (`back = true` di belakang core, `false` di depan core).
fn draw_orbit_half(
    cr: &cairo::Context,
    cx: f64,
    cy: f64,
    r: f64,
    back: bool,
    color: (f64, f64, f64),
    alpha: f64,
    line_w: f64,
) {
    if r <= 2.0 {
        return;
    }
    let (a0, a1) = if back { (PI, TAU) } else { (0.0, PI) };
    let steps = 48usize;
    cr.set_line_cap(cairo::LineCap::Round);
    cr.new_path();
    for i in 0..=steps {
        let ang = a0 + (a1 - a0) * (i as f64 / steps as f64);
        let (px, py, _, _) = project_orbit(cx, cy, r, ang);
        if i == 0 {
            cr.move_to(px, py);
        } else {
            cr.line_to(px, py);
        }
    }
    cr.set_source_rgba(color.0, color.1, color.2, alpha);
    cr.set_line_width(line_w);
    let _ = cr.stroke();
}

/// Gambar arc progress pada lintasan elips 3D (dengan `filter_front` untuk painter's Z-order).
#[allow(clippy::too_many_arguments)]
fn draw_orbit_arc(
    cr: &cairo::Context,
    cx: f64,
    cy: f64,
    r: f64,
    start_ang: f64,
    sweep: f64,
    color: (f64, f64, f64),
    line_w: f64,
    wave_amp: f64,
    wave_phase: f64,
) {
    if r <= 2.0 || sweep.abs() < 0.01 {
        return;
    }
    let steps = ((sweep.abs() / TAU) * 96.0).ceil().max(10.0) as usize;
    cr.set_line_cap(cairo::LineCap::Round);
    cr.new_path();
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let ang = start_ang + t * sweep;
        let edge = (t * 8.0).min((1.0 - t) * 8.0).clamp(0.0, 1.0);
        let rr = r + wave_amp * edge * (ang * 8.0 + wave_phase).sin();
        let (px, py, _, _) = project_orbit(cx, cy, rr, ang);
        if i == 0 {
            cr.move_to(px, py);
        } else {
            cr.line_to(px, py);
        }
    }
    cr.set_source_rgba(color.0, color.1, color.2, 0.14);
    cr.set_line_width(line_w + 2.4);
    let _ = cr.stroke_preserve();
    cr.set_source_rgba(color.0, color.1, color.2, 0.96);
    cr.set_line_width(line_w);
    let _ = cr.stroke();
}

/// Matahari / Core pusat bercahaya seperti di referensi tata surya.
fn draw_solar_core(
    cr: &cairo::Context,
    cx: f64,
    cy: f64,
    r: f64,
    surf: (f64, f64, f64),
    accent: (f64, f64, f64),
    glow: f64,
) {
    if r <= 2.0 {
        return;
    }
    let corona = cairo::RadialGradient::new(cx, cy, r * 0.25, cx, cy, r + 26.0);
    corona.add_color_stop_rgba(0.0, accent.0, accent.1, accent.2, 0.42 * glow);
    corona.add_color_stop_rgba(0.45, accent.0, accent.1, accent.2, 0.14 * glow);
    corona.add_color_stop_rgba(1.0, accent.0, accent.1, accent.2, 0.0);
    let _ = cr.set_source(&corona);
    cr.arc(cx, cy, r + 26.0, 0.0, TAU);
    let _ = cr.fill();

    let body = cairo::RadialGradient::new(cx, cy, 1.0, cx, cy, r);
    body.add_color_stop_rgba(0.0, accent.0, accent.1, accent.2, 0.28);
    body.add_color_stop_rgba(0.75, surf.0, surf.1, surf.2, 0.96);
    body.add_color_stop_rgba(1.0, surf.0, surf.1, surf.2, 1.0);
    let _ = cr.set_source(&body);
    cr.arc(cx, cy, r, 0.0, TAU);
    let _ = cr.fill();

    cr.set_source_rgba(accent.0, accent.1, accent.2, 0.55 + 0.35 * glow);
    cr.set_line_width(1.6);
    cr.arc(cx, cy, r - 0.5, 0.0, TAU);
    let _ = cr.stroke();
}

fn draw_rounded_box(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

/// Tombol pilihan kecil di lintasan orbit bergaya rounded-box modern (selaras tema DawnShell)
/// dengan kedalaman Z (lebih redup di belakang core, lebih menonjol saat di depan / hover).
#[allow(clippy::too_many_arguments)]
fn draw_planet(
    cr: &cairo::Context,
    x: f64,
    y: f64,
    r: f64,
    color: (f64, f64, f64),
    surf: (f64, f64, f64),
    label_color: (f64, f64, f64),
    label: &str,
    depth_z: f64,
    hovered: bool,
    active: bool,
) {
    let dim = if depth_z < 0.0 && !hovered && !active {
        0.74 + 0.26 * (1.0 + depth_z)
    } else {
        1.0
    };

    let scale = (r / 8.5).clamp(0.92, 1.24);
    let font_sz = 11.0 * scale;
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(font_sz);

    let (tw, th, xb) = cr
        .text_extents(label)
        .map(|e| (e.width(), e.height(), e.x_bearing()))
        .unwrap_or((30.0, 11.0, 0.0));
    let bw = (tw + 22.0 * scale).max(52.0 * scale);
    let bh = (28.0 * scale).max(26.0);
    let bx = x - bw * 0.5;
    let by = y - bh * 0.5;
    let rad = 9.0 * scale;

    // Shadow lembut di bawah pill
    draw_rounded_box(cr, bx, by + 2.0, bw, bh, rad);
    cr.set_source_rgba(0.0, 0.0, 0.0, if hovered || active { 0.34 } else { 0.22 });
    let _ = cr.fill();

    // Glow tipis saat hover/aktif
    if hovered || active {
        draw_rounded_box(cr, bx - 2.0, by - 2.0, bw + 4.0, bh + 4.0, rad + 2.0);
        cr.set_source_rgba(color.0, color.1, color.2, if hovered { 0.24 } else { 0.16 });
        let _ = cr.fill();
    }

    // Isi pill (flat tonal: aksen lembut saat aktif, surface saat normal)
    draw_rounded_box(cr, bx, by, bw, bh, rad);
    if active {
        cr.set_source_rgba(color.0, color.1, color.2, 0.94);
    } else if hovered {
        cr.set_source_rgba(
            (surf.0 + 0.07).min(1.0),
            (surf.1 + 0.07).min(1.0),
            (surf.2 + 0.07).min(1.0),
            0.98,
        );
    } else {
        cr.set_source_rgba(surf.0, surf.1, surf.2, 0.96 * dim);
    }
    let _ = cr.fill();

    // Teks label rapi di tengah pill
    if !label.is_empty() {
        let tc = if active {
            parse_rgb(theme::current_palette().on_accent)
        } else if hovered {
            color
        } else {
            label_color
        };
        cr.set_source_rgba(tc.0, tc.1, tc.2, if active || hovered { 1.0 } else { 0.90 * dim });
        cr.move_to(x - tw * 0.5 - xb, y + th * 0.5 - 1.0);
        let _ = cr.show_text(label);
    }
}

/// Komponen toggle pill `[Orbital | Klasik]` yang dipakai bersama di header popup.
pub fn build_view_toggle(
    stack: &Stack,
    initial_orbital: bool,
    on_switch: impl Fn(bool) + 'static,
) -> Box {
    let wrap = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(2)
        .halign(Align::Center)
        .valign(Align::Center)
        .css_classes(["orbital-toggle"])
        .build();

    let orb_btn = Button::builder()
        .label("Orbital")
        .can_focus(false)
        .css_classes(if initial_orbital {
            vec!["orbital-toggle-btn", "active"]
        } else {
            vec!["orbital-toggle-btn"]
        })
        .build();
    let cls_btn = Button::builder()
        .label("Klasik")
        .can_focus(false)
        .css_classes(if initial_orbital {
            vec!["orbital-toggle-btn"]
        } else {
            vec!["orbital-toggle-btn", "active"]
        })
        .build();

    let cb = Rc::new(on_switch);
    {
        let st = stack.clone();
        let ob = orb_btn.clone();
        let cbb = cls_btn.clone();
        let f = cb.clone();
        orb_btn.connect_clicked(move |_| {
            st.set_visible_child_name("orbital");
            motion::set_class(&ob, "active", true);
            motion::set_class(&cbb, "active", false);
            f(true);
        });
    }
    {
        let st = stack.clone();
        let ob = orb_btn.clone();
        let cbb = cls_btn.clone();
        let f = cb;
        cls_btn.connect_clicked(move |_| {
            st.set_visible_child_name("classic");
            motion::set_class(&ob, "active", false);
            motion::set_class(&cbb, "active", true);
            f(false);
        });
    }

    stack.set_transition_type(StackTransitionType::Crossfade);
    stack.set_transition_duration(if motion::reduced_motion() {
        0
    } else {
        motion::dur(220)
    });
    stack.set_interpolate_size(true);

    wrap.append(&orb_btn);
    wrap.append(&cls_btn);
    wrap
}

// ============================================================================
// 1. Audio Orbital (Tata Surya Diagonal: Core Mute + Ring Volume + 4 Planet)
// ============================================================================

const AUDIO_W: f64 = 356.0;
const AUDIO_H: f64 = 212.0;
const AUDIO_CORE_R: f64 = 28.0;
const AUDIO_VOL_R: f64 = 74.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AudioTarget {
    Core,
    VolumeRing,
    Mic,
    Prev,
    PlayPause,
    Next,
}

/// Setiap satelit punya radius orbit berbeda (seperti planet tata surya!) & sudut awal.
const AUDIO_PLANETS: [(AudioTarget, f64, f64, f64, &str); 4] = [
    (AudioTarget::Mic, 102.0, -0.55, 0.30, "Mic"),
    (AudioTarget::Prev, 124.0, 2.55, 0.22, "Prev"),
    (AudioTarget::PlayPause, 146.0, 1.15, 0.16, "Play"),
    (AudioTarget::Next, 162.0, -1.95, 0.12, "Next"),
];

#[derive(Debug, Clone)]
struct AudioOrbSnapshot {
    vol_pct: i32,
    vol_muted: bool,
    mic_muted: bool,
    device: String,
    mpris_bus: Option<String>,
    mpris_playing: bool,
    mpris_title: String,
}

enum AudioOrbCmd {
    Refresh(u64),
    SetVolume(i32),
    ToggleMute(u64),
    ToggleMicMute(u64),
    Mpris(u64, String, &'static str),
}

struct AudioOrbState {
    vol_pct: i32,
    vol_muted: bool,
    mic_muted: bool,
    mpris_playing: bool,
    mpris_bus: Option<String>,
    hover: Option<AudioTarget>,
    pressed: Option<AudioTarget>,
    dragging_ring: bool,
    bloom: Spring,
    vol_spring: Spring,
    ring_glow: Spring,
    wave_amp: Spring,
    wave_phase: f64,
    orbit_phase: f64,
    is_open: bool,
    tick_active: bool,
    last_frame_us: i64,
    last_cmd_send: Instant,
}

impl AudioOrbState {
    fn new() -> Self {
        Self {
            vol_pct: 50,
            vol_muted: false,
            mic_muted: false,
            mpris_playing: false,
            mpris_bus: None,
            hover: None,
            pressed: None,
            dragging_ring: false,
            bloom: Spring::new(0.0, 11.5),
            vol_spring: Spring::new(0.5, 16.0),
            ring_glow: Spring::new(0.0, 14.0),
            wave_amp: Spring::new(0.0, 10.0),
            wave_phase: 0.0,
            orbit_phase: 0.0,
            is_open: false,
            tick_active: false,
            last_frame_us: 0,
            last_cmd_send: Instant::now() - Duration::from_secs(1),
        }
    }

    fn update_targets(&mut self) {
        self.ring_glow.set_target(if self.dragging_ring {
            1.0
        } else if self.hover == Some(AudioTarget::VolumeRing) {
            0.65
        } else {
            0.0
        });
        self.wave_amp.set_target(if self.dragging_ring {
            1.0
        } else if self.mpris_playing && !self.vol_muted {
            0.5
        } else {
            0.0
        });
    }

    fn step_all(&mut self, dt: f64) -> bool {
        if motion::reduced_motion() {
            self.bloom.snap_to_target();
            self.vol_spring.snap_to_target();
            self.ring_glow.snap_to_target();
            self.wave_amp.snap(0.0);
            return false;
        }
        self.bloom.step(dt);
        self.vol_spring.step(dt);
        self.ring_glow.step(dt);
        self.wave_amp.step(dt);
        let wave_active = self.wave_amp.value > 0.02 || self.wave_amp.target > 0.02;
        if wave_active {
            self.wave_phase = (self.wave_phase + dt * 5.0) % TAU;
        }
        // Berputar halus mengitari orbit; berhenti sejenak saat hover agar mudah diklik
        if self.hover.is_none() && !self.dragging_ring {
            self.orbit_phase = (self.orbit_phase + dt) % (TAU * 100.0);
        }
        true
    }
}

fn hit_test_audio(x: f64, y: f64, cx: f64, cy: f64, bloom: f64, orbit_phase: f64) -> Option<AudioTarget> {
    let b = bloom.clamp(0.0, 1.1);
    for &(target, orbit_r, base_ang, speed, _) in &AUDIO_PLANETS {
        let ang = base_ang + orbit_phase * speed;
        let (sx, sy, _, dsc) = project_orbit(cx, cy, orbit_r * b, ang);
        if (x - sx).abs() <= 30.0 * dsc && (y - sy).abs() <= 17.0 * dsc {
            return Some(target);
        }
    }
    if (x - cx).hypot(y - cy) <= AUDIO_CORE_R + 4.0 {
        return Some(AudioTarget::Core);
    }
    let (ur, _) = unproject_orbit_polar(x, y, cx, cy);
    if (ur - AUDIO_VOL_R * b).abs() <= 16.0 {
        return Some(AudioTarget::VolumeRing);
    }
    None
}

#[derive(Clone)]
pub struct AudioOrbital {
    pub content: Box,
    area: DrawingArea,
    status_lbl: Label,
    state: Rc<RefCell<AudioOrbState>>,
    cmd_tx: mpsc::Sender<AudioOrbCmd>,
    snap_rx: Arc<Mutex<mpsc::Receiver<(u64, AudioOrbSnapshot)>>>,
    polling: Rc<Cell<bool>>,
    latest_req: Rc<Cell<u64>>,
}

impl AudioOrbital {
    pub fn new() -> Self {
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["orbital-pane"])
            .build();
        let area = DrawingArea::builder()
            .content_width(AUDIO_W as i32)
            .content_height(AUDIO_H as i32)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["orbital-canvas"])
            .build();
        let status_lbl = Label::builder()
            .label("Audio Orbital")
            .halign(Align::Center)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(38)
            .css_classes(["orbital-status"])
            .build();
        content.append(&area);
        content.append(&status_lbl);

        let state = Rc::new(RefCell::new(AudioOrbState::new()));
        {
            let st_d = state.clone();
            area.set_draw_func(move |_, cr, w, h| {
                draw_audio_orbital(cr, w as f64, h as f64, &st_d.borrow());
            });
        }
        let weak_area = area.downgrade();
        theme::on_change(move || {
            if let Some(a) = weak_area.upgrade() {
                a.queue_draw();
            }
        });

        let (cmd_tx, cmd_rx) = mpsc::channel::<AudioOrbCmd>();
        let (snap_tx, snap_rx) = mpsc::channel::<(u64, AudioOrbSnapshot)>();
        let snap_rx = Arc::new(Mutex::new(snap_rx));
        thread::spawn(move || {
            for cmd in cmd_rx {
                let reply_id = match cmd {
                    AudioOrbCmd::Refresh(id) => Some(id),
                    AudioOrbCmd::SetVolume(pct) => {
                        let val = format!("{:.2}", pct.clamp(0, 100) as f32 / 100.0);
                        let _ = Command::new("wpctl")
                            .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "0"])
                            .status();
                        let _ = Command::new("wpctl")
                            .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &val])
                            .status();
                        None
                    }
                    AudioOrbCmd::ToggleMute(id) => {
                        let _ = Command::new("wpctl")
                            .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
                            .status();
                        Some(id)
                    }
                    AudioOrbCmd::ToggleMicMute(id) => {
                        let _ = Command::new("wpctl")
                            .args(["set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"])
                            .status();
                        Some(id)
                    }
                    AudioOrbCmd::Mpris(id, bus, method) => {
                        call_mpris(&bus, method);
                        Some(id)
                    }
                };
                if let Some(id) = reply_id {
                    if snap_tx.send((id, read_audio_snapshot())).is_err() {
                        return;
                    }
                }
            }
        });

        let orbital = Self {
            content,
            area: area.clone(),
            status_lbl,
            state,
            cmd_tx,
            snap_rx,
            polling: Rc::new(Cell::new(false)),
            latest_req: Rc::new(Cell::new(0)),
        };

        let motion_ctrl = EventControllerMotion::new();
        {
            let orb = orbital.clone();
            motion_ctrl.connect_motion(move |_, x, y| {
                let (cx, cy) = (orb.area.width() as f64 * 0.5, orb.area.height() as f64 * 0.5);
                let changed = {
                    let mut st = orb.state.borrow_mut();
                    let h = if st.dragging_ring {
                        Some(AudioTarget::VolumeRing)
                    } else {
                        hit_test_audio(x, y, cx, cy, st.bloom.value, st.orbit_phase)
                    };
                    if h != st.hover {
                        st.hover = h;
                        st.update_targets();
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    orb.area.set_cursor_from_name(if orb.state.borrow().hover.is_some() {
                        Some("pointer")
                    } else {
                        None
                    });
                    orb.ensure_tick();
                }
            });
        }
        {
            let orb = orbital.clone();
            motion_ctrl.connect_leave(move |_| {
                {
                    let mut st = orb.state.borrow_mut();
                    if !st.dragging_ring {
                        st.hover = None;
                        st.pressed = None;
                        st.update_targets();
                    }
                }
                orb.area.set_cursor_from_name(None);
                orb.ensure_tick();
            });
        }
        area.add_controller(motion_ctrl);

        let click_ctrl = GestureClick::builder().button(1).build();
        {
            let orb = orbital.clone();
            click_ctrl.connect_pressed(move |_, _, x, y| {
                let (cx, cy) = (orb.area.width() as f64 * 0.5, orb.area.height() as f64 * 0.5);
                let mut st = orb.state.borrow_mut();
                st.pressed = hit_test_audio(x, y, cx, cy, st.bloom.value, st.orbit_phase);
            });
        }
        {
            let orb = orbital.clone();
            click_ctrl.connect_released(move |_, _, x, y| {
                let (cx, cy) = (orb.area.width() as f64 * 0.5, orb.area.height() as f64 * 0.5);
                let action = {
                    let mut st = orb.state.borrow_mut();
                    let prev = st.pressed.take();
                    let h = hit_test_audio(x, y, cx, cy, st.bloom.value, st.orbit_phase);
                    if prev == h { h } else { None }
                };
                if let Some(t) = action {
                    orb.handle_action(t);
                }
            });
        }
        area.add_controller(click_ctrl);

        let drag_ctrl = GestureDrag::builder().button(1).build();
        let drag_start = Rc::new(Cell::new((0.0_f64, 0.0_f64)));
        {
            let orb = orbital.clone();
            let ds = drag_start.clone();
            drag_ctrl.connect_drag_begin(move |_, x, y| {
                ds.set((x, y));
                let (cx, cy) = (orb.area.width() as f64 * 0.5, orb.area.height() as f64 * 0.5);
                let (r, ang) = unproject_orbit_polar(x, y, cx, cy);
                if (r - AUDIO_VOL_R).abs() <= 18.0 {
                    orb.apply_drag_volume(angle_to_ring_fraction(ang), true);
                }
            });
        }
        {
            let orb = orbital.clone();
            let ds = drag_start;
            drag_ctrl.connect_drag_update(move |_, dx, dy| {
                if !orb.state.borrow().dragging_ring {
                    return;
                }
                let (sx, sy) = ds.get();
                let (cx, cy) = (orb.area.width() as f64 * 0.5, orb.area.height() as f64 * 0.5);
                let (_, ang) = unproject_orbit_polar(sx + dx, sy + dy, cx, cy);
                orb.apply_drag_volume(angle_to_ring_fraction(ang), false);
            });
        }
        {
            let orb = orbital.clone();
            drag_ctrl.connect_drag_end(move |_, _, _| {
                let pct = {
                    let mut st = orb.state.borrow_mut();
                    if !st.dragging_ring {
                        return;
                    }
                    st.dragging_ring = false;
                    st.pressed = None;
                    st.update_targets();
                    st.vol_pct
                };
                let _ = orb.cmd_tx.send(AudioOrbCmd::SetVolume(pct));
                orb.ensure_tick();
            });
        }
        area.add_controller(drag_ctrl);

        let scroll_ctrl = EventControllerScroll::new(EventControllerScrollFlags::VERTICAL);
        {
            let orb = orbital.clone();
            scroll_ctrl.connect_scroll(move |_, _, dy| {
                let step = if dy < 0.0 { 3 } else { -3 };
                let pct = {
                    let mut st = orb.state.borrow_mut();
                    let next = (st.vol_pct + step).clamp(0, 100);
                    st.vol_pct = next;
                    st.vol_muted = next == 0;
                    st.vol_spring.set_target(next as f64 / 100.0);
                    next
                };
                let _ = orb.cmd_tx.send(AudioOrbCmd::SetVolume(pct));
                orb.ensure_tick();
                glib::Propagation::Stop
            });
        }
        area.add_controller(scroll_ctrl);

        orbital
    }

    pub fn refresh(&self) {
        {
            let mut st = self.state.borrow_mut();
            st.is_open = true;
            st.last_frame_us = 0;
            if motion::reduced_motion() {
                st.bloom.snap(1.0);
            } else {
                st.bloom.value = 0.0;
                st.bloom.vel = 0.0;
                st.bloom.set_target(1.0);
            }
            st.update_targets();
        }
        self.ensure_tick();
        self.send_tracked(AudioOrbCmd::Refresh);
    }

    pub fn on_close(&self) {
        let mut st = self.state.borrow_mut();
        st.is_open = false;
        st.dragging_ring = false;
        st.hover = None;
        st.pressed = None;
        st.last_frame_us = 0;
    }

    fn apply_drag_volume(&self, frac: f64, begin: bool) {
        let pct = (frac * 100.0).round() as i32;
        let send = {
            let mut st = self.state.borrow_mut();
            if begin {
                st.dragging_ring = true;
                st.pressed = Some(AudioTarget::VolumeRing);
            }
            st.vol_pct = pct;
            st.vol_muted = pct == 0;
            st.vol_spring.set_target(frac);
            st.update_targets();
            let now = Instant::now();
            if begin || now.duration_since(st.last_cmd_send) >= Duration::from_millis(50) {
                st.last_cmd_send = now;
                true
            } else {
                false
            }
        };
        if send {
            let _ = self.cmd_tx.send(AudioOrbCmd::SetVolume(pct));
        }
        self.ensure_tick();
    }

    fn handle_action(&self, target: AudioTarget) {
        match target {
            AudioTarget::Core => {
                {
                    let mut st = self.state.borrow_mut();
                    st.vol_muted = !st.vol_muted;
                    st.update_targets();
                }
                self.ensure_tick();
                self.send_tracked(AudioOrbCmd::ToggleMute);
            }
            AudioTarget::Mic => {
                self.state.borrow_mut().mic_muted ^= true;
                self.area.queue_draw();
                self.send_tracked(AudioOrbCmd::ToggleMicMute);
            }
            AudioTarget::Prev => {
                if let Some(bus) = self.state.borrow().mpris_bus.clone() {
                    self.send_tracked(move |id| AudioOrbCmd::Mpris(id, bus, "Previous"));
                }
            }
            AudioTarget::PlayPause => {
                if let Some(bus) = self.state.borrow().mpris_bus.clone() {
                    self.send_tracked(move |id| AudioOrbCmd::Mpris(id, bus, "PlayPause"));
                }
            }
            AudioTarget::Next => {
                if let Some(bus) = self.state.borrow().mpris_bus.clone() {
                    self.send_tracked(move |id| AudioOrbCmd::Mpris(id, bus, "Next"));
                }
            }
            AudioTarget::VolumeRing => {}
        }
    }

    fn ensure_tick(&self) {
        {
            let mut st = self.state.borrow_mut();
            if st.tick_active || !st.is_open {
                return;
            }
            st.tick_active = true;
            st.last_frame_us = 0;
        }
        let st_ref = self.state.clone();
        self.area.add_tick_callback(move |w, fc| {
            let mut st = st_ref.borrow_mut();
            if !st.is_open || !w.is_visible() {
                st.tick_active = false;
                st.last_frame_us = 0;
                return glib::ControlFlow::Break;
            }
            let now_us = fc.frame_time();
            let dt = if st.last_frame_us == 0 {
                1.0 / 60.0
            } else {
                ((now_us - st.last_frame_us) as f64 / 1_000_000.0).clamp(0.001, 0.05)
            };
            st.last_frame_us = now_us;
            let keep = st.step_all(dt);
            w.queue_draw();
            if keep {
                glib::ControlFlow::Continue
            } else {
                st.tick_active = false;
                st.last_frame_us = 0;
                glib::ControlFlow::Break
            }
        });
    }

    fn send_tracked<F>(&self, build: F)
    where
        F: FnOnce(u64) -> AudioOrbCmd,
    {
        let id = self.latest_req.get().wrapping_add(1);
        self.latest_req.set(id);
        let _ = self.cmd_tx.send(build(id));
        if self.polling.replace(true) {
            return;
        }
        let rx_arc = self.snap_rx.clone();
        let st_ref = self.state.clone();
        let lbl = self.status_lbl.clone();
        let polling = self.polling.clone();
        let latest = self.latest_req.clone();
        let orb = self.clone();
        let ticks = Cell::new(0u8);
        glib::timeout_add_local(Duration::from_millis(35), move || {
            let mut newest = None;
            if let Ok(rx) = rx_arc.lock() {
                while let Ok(item) = rx.try_recv() {
                    newest = Some(item);
                }
            }
            if let Some((req_id, snap)) = newest {
                if req_id == latest.get() {
                    {
                        let mut st = st_ref.borrow_mut();
                        if !st.dragging_ring {
                            st.vol_pct = snap.vol_pct;
                            st.vol_spring.set_target(snap.vol_pct as f64 / 100.0);
                        }
                        st.vol_muted = snap.vol_muted;
                        st.mic_muted = snap.mic_muted;
                        st.mpris_playing = snap.mpris_playing;
                        st.mpris_bus = snap.mpris_bus;
                        st.update_targets();
                    }
                    lbl.set_label(if !snap.mpris_title.is_empty() {
                        &snap.mpris_title
                    } else {
                        &snap.device
                    });
                    orb.ensure_tick();
                    polling.set(false);
                    return glib::ControlFlow::Break;
                }
                ticks.set(0);
            }
            let n = ticks.get().saturating_add(1);
            ticks.set(n);
            if n >= 60 {
                polling.set(false);
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }
}

fn draw_audio_orbital(cr: &cairo::Context, w: f64, h: f64, st: &AudioOrbState) {
    let (cx, cy) = (w * 0.5, h * 0.5);
    let pal = theme::current_palette();
    let surf = parse_rgb(pal.surface);
    let bd = parse_rgb(pal.border);
    let tx = parse_rgb(pal.text);
    let sub = parse_rgb(pal.subtext);
    let mut_c = parse_rgb(pal.muted);
    let acc = parse_rgb(pal.accent);
    let red = parse_rgb(pal.red);
    let active_c = if st.vol_muted { mut_c } else { acc };
    let bloom = st.bloom.value.clamp(0.0, 1.12);

    // 1. Setengah BELAKANG semua lintasan elips 3D (di belakang matahari/core)
    for &(_, orbit_r, _, _, _) in &AUDIO_PLANETS {
        draw_orbit_half(cr, cx, cy, orbit_r * bloom, true, bd, 0.48, 1.1);
    }
    draw_orbit_half(cr, cx, cy, AUDIO_VOL_R * bloom, true, bd, 0.78, 2.0);

    // 2. Planet di BELAKANG core (`depth_z < 0`)
    for &(target, orbit_r, base_ang, speed, label) in &AUDIO_PLANETS {
        let ang = base_ang + st.orbit_phase * speed;
        let (px, py, dz, dsc) = project_orbit(cx, cy, orbit_r * bloom, ang);
        if dz < 0.0 {
            let hovered = st.hover == Some(target);
            let active = (target == AudioTarget::Mic && st.mic_muted)
                || (target == AudioTarget::PlayPause && st.mpris_playing);
            let tint = if target == AudioTarget::Mic && st.mic_muted {
                red
            } else if active || hovered {
                acc
            } else {
                sub
            };
            let lbl = if target == AudioTarget::PlayPause && st.mpris_playing {
                "Pause"
            } else {
                label
            };
            draw_planet(cr, px, py, 8.5 * dsc, tint, surf, tx, lbl, dz, hovered, active);
        }
    }

    // 3. Volume arc (sebagian di belakang & di depan)
    let frac = st.vol_spring.value.clamp(0.0, 1.0);
    draw_orbit_arc(
        cr,
        cx,
        cy,
        AUDIO_VOL_R * bloom,
        -FRAC_PI_2,
        frac * TAU,
        active_c,
        2.8 + 0.8 * st.ring_glow.value,
        2.0 * st.wave_amp.value,
        st.wave_phase,
    );

    // 4. Matahari / Core pusat
    draw_solar_core(
        cr,
        cx,
        cy,
        AUDIO_CORE_R * (0.65 + 0.35 * bloom),
        surf,
        active_c,
        if st.hover == Some(AudioTarget::Core) { 1.0 } else { 0.65 },
    );
    let core_lbl = if st.vol_muted {
        "MUTE".to_string()
    } else {
        format!("{}%", st.vol_pct)
    };
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(if st.vol_muted { 11.0 } else { 14.5 });
    if let Ok(ext) = cr.text_extents(&core_lbl) {
        let tc = if st.vol_muted { red } else { tx };
        cr.set_source_rgb(tc.0, tc.1, tc.2);
        cr.move_to(cx - ext.width() * 0.5 - ext.x_bearing(), cy + ext.height() * 0.5 - 1.0);
        let _ = cr.show_text(&core_lbl);
    }

    // 5. Setengah DEPAN semua lintasan elips 3D (melintas di depan matahari/core)
    for &(_, orbit_r, _, _, _) in &AUDIO_PLANETS {
        draw_orbit_half(cr, cx, cy, orbit_r * bloom, false, bd, 0.72, 1.25);
    }
    draw_orbit_half(cr, cx, cy, AUDIO_VOL_R * bloom, false, bd, 0.90, 2.0);

    // Handle volume titik terang di lintasan
    if frac > 0.01 {
        let (hx, hy, _, hsc) = project_orbit(cx, cy, AUDIO_VOL_R * bloom, -FRAC_PI_2 + frac * TAU);
        cr.set_source_rgba(active_c.0, active_c.1, active_c.2, 0.98);
        cr.arc(hx, hy, 4.8 * hsc, 0.0, TAU);
        let _ = cr.fill();
    }

    // 6. Planet di DEPAN core (`depth_z >= 0`)
    for &(target, orbit_r, base_ang, speed, label) in &AUDIO_PLANETS {
        let ang = base_ang + st.orbit_phase * speed;
        let (px, py, dz, dsc) = project_orbit(cx, cy, orbit_r * bloom, ang);
        if dz >= 0.0 {
            let hovered = st.hover == Some(target);
            let active = (target == AudioTarget::Mic && st.mic_muted)
                || (target == AudioTarget::PlayPause && st.mpris_playing);
            let tint = if target == AudioTarget::Mic && st.mic_muted {
                red
            } else if active || hovered {
                acc
            } else {
                sub
            };
            let lbl = if target == AudioTarget::PlayPause && st.mpris_playing {
                "Pause"
            } else {
                label
            };
            draw_planet(cr, px, py, 8.5 * dsc, tint, surf, tx, lbl, dz, hovered, active);
        }
    }
}

// ============================================================================
// 2. Kalender Orbital (Tata Surya Diagonal: Jam Core + Orbit Detik/Menit/Tanggal)
// ============================================================================

const CAL_W: f64 = 420.0;
const CAL_H: f64 = 240.0;
const CAL_CORE_R: f64 = 32.0;
const CAL_SEC_R: f64 = 58.0;
const CAL_MIN_R: f64 = 78.0;
const CAL_DAY_R: f64 = 126.0;
const CAL_NAV_R: f64 = 172.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CalTarget {
    Day(i32),
    PrevMonth,
    Today,
    NextMonth,
}

const CAL_NAV_PLANETS: [(CalTarget, f64, &str); 3] = [
    (CalTarget::PrevMonth, 2.80, "‹ Prev"),
    (CalTarget::Today, 1.50, "Today"),
    (CalTarget::NextMonth, -0.35, "Next ›"),
];

struct CalOrbState {
    year: i32,
    month: i32,
    selected_day: i32,
    hover: Option<CalTarget>,
    bloom: Spring,
    orbit_phase: f64,
    is_open: bool,
    tick_active: bool,
    last_frame_us: i64,
}

impl CalOrbState {
    fn new() -> Self {
        let now = glib::DateTime::now_local();
        let (y, m, d) = now
            .as_ref()
            .map(|dt| (dt.year(), dt.month(), dt.day_of_month()))
            .unwrap_or((2026, 1, 1));
        Self {
            year: y,
            month: m,
            selected_day: d,
            hover: None,
            bloom: Spring::new(0.0, 11.5),
            orbit_phase: 0.0,
            is_open: false,
            tick_active: false,
            last_frame_us: 0,
        }
    }

    fn shift_month(&mut self, delta: i32) {
        let total = self.year * 12 + (self.month - 1) + delta;
        self.year = total.div_euclid(12);
        self.month = total.rem_euclid(12) + 1;
        let max_d = days_in_month(self.year, self.month);
        self.selected_day = self.selected_day.clamp(1, max_d);
    }

    fn go_today(&mut self) {
        if let Ok(dt) = glib::DateTime::now_local() {
            self.year = dt.year();
            self.month = dt.month();
            self.selected_day = dt.day_of_month();
        }
    }
}

fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

fn month_label(month: i32) -> &'static str {
    match month {
        1 => "Januari",
        2 => "Februari",
        3 => "Maret",
        4 => "April",
        5 => "Mei",
        6 => "Juni",
        7 => "Juli",
        8 => "Agustus",
        9 => "September",
        10 => "Oktober",
        11 => "November",
        12 => "Desember",
        _ => "",
    }
}

fn hit_test_cal(x: f64, y: f64, cx: f64, cy: f64, st: &CalOrbState) -> Option<CalTarget> {
    let b = st.bloom.value.clamp(0.0, 1.1);
    for &(target, base_ang, _) in &CAL_NAV_PLANETS {
        let ang = base_ang + st.orbit_phase * 0.14;
        let (px, py, _, dsc) = project_orbit(cx, cy, CAL_NAV_R * b, ang);
        if (x - px).abs() <= 34.0 * dsc && (y - py).abs() <= 18.0 * dsc {
            return Some(target);
        }
    }
    let (ur, uang) = unproject_orbit_polar(x, y, cx, cy);
    if (ur - CAL_DAY_R * b).abs() <= 18.0 {
        let max_d = days_in_month(st.year, st.month);
        let day = ((angle_to_ring_fraction(uang) * max_d as f64).round() as i32 % max_d) + 1;
        return Some(CalTarget::Day(day.clamp(1, max_d)));
    }
    None
}

#[derive(Clone)]
pub struct CalendarOrbital {
    pub content: Box,
    area: DrawingArea,
    month_lbl: Label,
    state: Rc<RefCell<CalOrbState>>,
}

impl CalendarOrbital {
    pub fn new() -> Self {
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["orbital-pane"])
            .build();
        let area = DrawingArea::builder()
            .content_width(CAL_W as i32)
            .content_height(CAL_H as i32)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["orbital-canvas"])
            .build();
        let month_lbl = Label::builder()
            .label("")
            .halign(Align::Center)
            .css_classes(["orbital-status"])
            .build();
        content.append(&area);
        content.append(&month_lbl);

        let state = Rc::new(RefCell::new(CalOrbState::new()));
        {
            let st_d = state.clone();
            area.set_draw_func(move |_, cr, w, h| {
                draw_calendar_orbital(cr, w as f64, h as f64, &st_d.borrow());
            });
        }
        let weak_area = area.downgrade();
        theme::on_change(move || {
            if let Some(a) = weak_area.upgrade() {
                a.queue_draw();
            }
        });

        let cal = Self {
            content,
            area: area.clone(),
            month_lbl,
            state,
        };
        cal.sync_label();

        let motion_ctrl = EventControllerMotion::new();
        {
            let c = cal.clone();
            motion_ctrl.connect_motion(move |_, x, y| {
                let (cx, cy) = (c.area.width() as f64 * 0.5, c.area.height() as f64 * 0.5);
                let changed = {
                    let mut st = c.state.borrow_mut();
                    let h = hit_test_cal(x, y, cx, cy, &st);
                    if h != st.hover {
                        st.hover = h;
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    c.area.set_cursor_from_name(if c.state.borrow().hover.is_some() {
                        Some("pointer")
                    } else {
                        None
                    });
                    c.area.queue_draw();
                }
            });
        }
        {
            let c = cal.clone();
            motion_ctrl.connect_leave(move |_| {
                c.state.borrow_mut().hover = None;
                c.area.set_cursor_from_name(None);
                c.area.queue_draw();
            });
        }
        area.add_controller(motion_ctrl);

        let click_ctrl = GestureClick::builder().button(1).build();
        {
            let c = cal.clone();
            click_ctrl.connect_released(move |_, _, x, y| {
                let (cx, cy) = (c.area.width() as f64 * 0.5, c.area.height() as f64 * 0.5);
                let hit = {
                    let st = c.state.borrow();
                    hit_test_cal(x, y, cx, cy, &st)
                };
                if let Some(target) = hit {
                    {
                        let mut st = c.state.borrow_mut();
                        match target {
                            CalTarget::Day(d) => st.selected_day = d,
                            CalTarget::PrevMonth => st.shift_month(-1),
                            CalTarget::Today => st.go_today(),
                            CalTarget::NextMonth => st.shift_month(1),
                        }
                    }
                    c.sync_label();
                    c.ensure_tick();
                }
            });
        }
        area.add_controller(click_ctrl);

        let scroll_ctrl = EventControllerScroll::new(EventControllerScrollFlags::VERTICAL);
        {
            let c = cal.clone();
            scroll_ctrl.connect_scroll(move |_, _, dy| {
                c.state.borrow_mut().shift_month(if dy < 0.0 { -1 } else { 1 });
                c.sync_label();
                c.ensure_tick();
                glib::Propagation::Stop
            });
        }
        area.add_controller(scroll_ctrl);

        cal
    }

    pub fn refresh(&self) {
        {
            let mut st = self.state.borrow_mut();
            st.is_open = true;
            st.last_frame_us = 0;
            st.go_today();
            if motion::reduced_motion() {
                st.bloom.snap(1.0);
            } else {
                st.bloom.value = 0.0;
                st.bloom.vel = 0.0;
                st.bloom.set_target(1.0);
            }
        }
        self.sync_label();
        self.ensure_tick();
    }

    pub fn on_close(&self) {
        let mut st = self.state.borrow_mut();
        st.is_open = false;
        st.hover = None;
        st.last_frame_us = 0;
    }

    fn sync_label(&self) {
        let st = self.state.borrow();
        self.month_lbl.set_label(&format!(
            "{} {} {} · Kalender Orbital",
            st.selected_day,
            month_label(st.month),
            st.year
        ));
    }

    fn ensure_tick(&self) {
        {
            let mut st = self.state.borrow_mut();
            if st.tick_active || !st.is_open {
                return;
            }
            st.tick_active = true;
            st.last_frame_us = 0;
        }
        let st_ref = self.state.clone();
        self.area.add_tick_callback(move |w, fc| {
            let mut st = st_ref.borrow_mut();
            if !st.is_open || !w.is_visible() {
                st.tick_active = false;
                st.last_frame_us = 0;
                return glib::ControlFlow::Break;
            }
            let now_us = fc.frame_time();
            let dt = if st.last_frame_us == 0 {
                1.0 / 60.0
            } else {
                ((now_us - st.last_frame_us) as f64 / 1_000_000.0).clamp(0.001, 0.05)
            };
            st.last_frame_us = now_us;
            if motion::reduced_motion() {
                st.bloom.snap_to_target();
            } else {
                st.bloom.step(dt);
                if st.hover.is_none() {
                    st.orbit_phase = (st.orbit_phase + dt) % (TAU * 100.0);
                }
            }
            w.queue_draw();
            glib::ControlFlow::Continue
        });
    }
}

fn draw_calendar_orbital(cr: &cairo::Context, w: f64, h: f64, st: &CalOrbState) {
    let (cx, cy) = (w * 0.5, h * 0.5);
    let pal = theme::current_palette();
    let surf = parse_rgb(pal.surface);
    let bd = parse_rgb(pal.border);
    let tx = parse_rgb(pal.text);
    let sub = parse_rgb(pal.subtext);
    let acc = parse_rgb(pal.accent);
    let grn = parse_rgb(pal.green);
    let bloom = st.bloom.value.clamp(0.0, 1.12);

    let now = glib::DateTime::now_local().ok();
    let (cur_y, cur_m, cur_d, hh, mm, ss, us) = now
        .as_ref()
        .map(|dt| {
            (
                dt.year(),
                dt.month(),
                dt.day_of_month(),
                dt.hour(),
                dt.minute(),
                dt.second(),
                dt.microsecond(),
            )
        })
        .unwrap_or((st.year, st.month, st.selected_day, 12, 0, 0, 0));

    let sec_frac = (ss as f64 + us as f64 / 1_000_000.0) / 60.0;
    let min_frac = (mm as f64 + sec_frac) / 60.0;
    let max_d = days_in_month(st.year, st.month);

    // 1. Setengah BELAKANG lintasan orbit 3D
    draw_orbit_half(cr, cx, cy, CAL_NAV_R * bloom, true, bd, 0.42, 1.0);
    draw_orbit_half(cr, cx, cy, CAL_DAY_R * bloom, true, bd, 0.55, 1.2);
    draw_orbit_half(cr, cx, cy, CAL_MIN_R * bloom, true, bd, 0.72, 1.6);
    draw_orbit_half(cr, cx, cy, CAL_SEC_R * bloom, true, bd, 0.78, 1.3);

    // Tanggal di belakang
    for d in 1..=max_d {
        let ang = -FRAC_PI_2 + ((d - 1) as f64 / max_d as f64) * TAU;
        let (dx, dy, dz, _) = project_orbit(cx, cy, CAL_DAY_R * bloom, ang);
        if dz < 0.0 {
            draw_cal_day_node(cr, dx, dy, d, st, cur_y, cur_m, cur_d, surf, acc, grn, tx, sub, dz);
        }
    }
    for &(target, base_ang, label) in &CAL_NAV_PLANETS {
        let ang = base_ang + st.orbit_phase * 0.14;
        let (px, py, dz, dsc) = project_orbit(cx, cy, CAL_NAV_R * bloom, ang);
        if dz < 0.0 {
            let hov = st.hover == Some(target);
            draw_planet(cr, px, py, 8.0 * dsc, if hov { acc } else { sub }, surf, tx, label, dz, hov, target == CalTarget::Today);
        }
    }

    // Arc detik & menit real-time
    draw_orbit_arc(cr, cx, cy, CAL_SEC_R * bloom, -FRAC_PI_2, sec_frac * TAU, grn, 2.0, 0.0, 0.0);
    draw_orbit_arc(cr, cx, cy, CAL_MIN_R * bloom, -FRAC_PI_2, min_frac * TAU, acc, 2.6, 0.0, 0.0);

    // 2. Matahari / Core jam real-time
    draw_solar_core(cr, cx, cy, CAL_CORE_R * (0.65 + 0.35 * bloom), surf, acc, 0.65);
    let clock_str = format!("{hh:02}:{mm:02}");
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(14.5);
    if let Ok(ext) = cr.text_extents(&clock_str) {
        cr.set_source_rgb(tx.0, tx.1, tx.2);
        cr.move_to(cx - ext.width() * 0.5 - ext.x_bearing(), cy + 2.0);
        let _ = cr.show_text(&clock_str);
    }
    let day_str = now
        .as_ref()
        .and_then(|dt| dt.format("%a %d").ok())
        .map(|s| s.to_string())
        .unwrap_or_default();
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
    cr.set_font_size(8.8);
    if let Ok(ext) = cr.text_extents(&day_str) {
        cr.set_source_rgba(sub.0, sub.1, sub.2, 0.85);
        cr.move_to(cx - ext.width() * 0.5 - ext.x_bearing(), cy + 15.0);
        let _ = cr.show_text(&day_str);
    }

    // 3. Setengah DEPAN lintasan orbit 3D
    draw_orbit_half(cr, cx, cy, CAL_NAV_R * bloom, false, bd, 0.65, 1.15);
    draw_orbit_half(cr, cx, cy, CAL_DAY_R * bloom, false, bd, 0.80, 1.35);

    // Tanggal di depan
    for d in 1..=max_d {
        let ang = -FRAC_PI_2 + ((d - 1) as f64 / max_d as f64) * TAU;
        let (dx, dy, dz, _) = project_orbit(cx, cy, CAL_DAY_R * bloom, ang);
        if dz >= 0.0 {
            draw_cal_day_node(cr, dx, dy, d, st, cur_y, cur_m, cur_d, surf, acc, grn, tx, sub, dz);
        }
    }
    for &(target, base_ang, label) in &CAL_NAV_PLANETS {
        let ang = base_ang + st.orbit_phase * 0.14;
        let (px, py, dz, dsc) = project_orbit(cx, cy, CAL_NAV_R * bloom, ang);
        if dz >= 0.0 {
            let hov = st.hover == Some(target);
            draw_planet(cr, px, py, 8.0 * dsc, if hov || target == CalTarget::Today { acc } else { sub }, surf, tx, label, dz, hov, target == CalTarget::Today);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_cal_day_node(
    cr: &cairo::Context,
    dx: f64,
    dy: f64,
    d: i32,
    st: &CalOrbState,
    cur_y: i32,
    cur_m: i32,
    cur_d: i32,
    _surf: (f64, f64, f64),
    acc: (f64, f64, f64),
    grn: (f64, f64, f64),
    tx: (f64, f64, f64),
    sub: (f64, f64, f64),
    dz: f64,
) {
    let is_today = st.year == cur_y && st.month == cur_m && d == cur_d;
    let is_sel = d == st.selected_day;
    let is_hov = st.hover == Some(CalTarget::Day(d));
    let show_num = is_sel || is_today || is_hov || d == 1 || d % 5 == 0;

    if is_sel {
        draw_rounded_box(cr, dx - 12.5, dy - 10.5, 25.0, 21.0, 6.5);
        cr.set_source_rgb(acc.0, acc.1, acc.2);
        let _ = cr.fill();
        let on_acc = parse_rgb(theme::current_palette().on_accent);
        cr.set_source_rgb(on_acc.0, on_acc.1, on_acc.2);
    } else if is_today {
        draw_rounded_box(cr, dx - 12.5, dy - 10.5, 25.0, 21.0, 6.5);
        cr.set_source_rgba(grn.0, grn.1, grn.2, 0.28);
        let _ = cr.fill();
        cr.set_source_rgb(grn.0, grn.1, grn.2);
    } else if is_hov {
        draw_rounded_box(cr, dx - 11.5, dy - 10.0, 23.0, 20.0, 6.0);
        cr.set_source_rgba(acc.0, acc.1, acc.2, 0.26);
        let _ = cr.fill();
        cr.set_source_rgb(tx.0, tx.1, tx.2);
    } else if show_num {
        let a = if dz >= 0.0 { 0.92 } else { 0.58 };
        cr.set_source_rgba(sub.0, sub.1, sub.2, a);
    } else {
        cr.set_source_rgba(sub.0, sub.1, sub.2, if dz >= 0.0 { 0.45 } else { 0.25 });
        cr.arc(dx, dy, 1.5, 0.0, TAU);
        let _ = cr.fill();
        return;
    }

    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(8.4);
    let txt = format!("{d}");
    if let Ok(ext) = cr.text_extents(&txt) {
        cr.move_to(dx - ext.width() * 0.5 - ext.x_bearing(), dy + ext.height() * 0.5);
        let _ = cr.show_text(&txt);
    }
}

// ============================================================================
// 3. Baterai Orbital (Tata Surya Diagonal: Core Baterai + 3 Planet Power Profile)
// ============================================================================

const BAT_W: f64 = 356.0;
const BAT_H: f64 = 212.0;
const BAT_CORE_R: f64 = 30.0;
const BAT_ARC_R: f64 = 72.0;

const BAT_PLANETS: [(PowerProfile, f64, f64, f64, &str); 3] = [
    (PowerProfile::PowerSaver, 110.0, 2.35, 0.28, "Saver"),
    (PowerProfile::Balanced, 134.0, 0.55, 0.20, "Balanced"),
    (PowerProfile::Performance, 156.0, -1.05, 0.14, "Perf"),
];

struct BatOrbState {
    capacity: i32,
    charging: bool,
    present: bool,
    profile: PowerProfile,
    hover: Option<PowerProfile>,
    bloom: Spring,
    pct_spring: Spring,
    pulse_phase: f64,
    orbit_phase: f64,
    is_open: bool,
    tick_active: bool,
    last_frame_us: i64,
}

impl BatOrbState {
    fn new() -> Self {
        Self {
            capacity: 0,
            charging: false,
            present: false,
            profile: PowerProfile::Balanced,
            hover: None,
            bloom: Spring::new(0.0, 11.5),
            pct_spring: Spring::new(0.0, 12.0),
            pulse_phase: 0.0,
            orbit_phase: 0.0,
            is_open: false,
            tick_active: false,
            last_frame_us: 0,
        }
    }
}

fn read_bat_sysfs() -> (bool, i32, bool) {
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return (false, 0, false);
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("BAT") {
            let p = entry.path();
            let cap = fs::read_to_string(p.join("capacity"))
                .ok()
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(0)
                .clamp(0, 100);
            let charging = fs::read_to_string(p.join("status"))
                .is_ok_and(|s| s.trim() == "Charging");
            return (true, cap, charging);
        }
    }
    (false, 0, false)
}

fn hit_test_bat(x: f64, y: f64, cx: f64, cy: f64, bloom: f64, orbit_phase: f64) -> Option<PowerProfile> {
    let b = bloom.clamp(0.0, 1.1);
    for &(prof, orbit_r, base_ang, speed, _) in &BAT_PLANETS {
        let ang = base_ang + orbit_phase * speed;
        let (px, py, _, dsc) = project_orbit(cx, cy, orbit_r * b, ang);
        if (x - px).abs() <= 34.0 * dsc && (y - py).abs() <= 18.0 * dsc {
            return Some(prof);
        }
    }
    None
}

#[derive(Clone)]
pub struct BatteryOrbital {
    pub content: Box,
    area: DrawingArea,
    status_lbl: Label,
    state: Rc<RefCell<BatOrbState>>,
    cmd_tx: mpsc::Sender<PowerProfile>,
}

impl BatteryOrbital {
    pub fn new() -> Self {
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["orbital-pane"])
            .build();
        let area = DrawingArea::builder()
            .content_width(BAT_W as i32)
            .content_height(BAT_H as i32)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["orbital-canvas"])
            .build();
        let status_lbl = Label::builder()
            .label("Baterai Orbital")
            .halign(Align::Center)
            .css_classes(["orbital-status"])
            .build();
        content.append(&area);
        content.append(&status_lbl);

        let state = Rc::new(RefCell::new(BatOrbState::new()));
        {
            let st_d = state.clone();
            area.set_draw_func(move |_, cr, w, h| {
                draw_battery_orbital(cr, w as f64, h as f64, &st_d.borrow());
            });
        }
        let weak_area = area.downgrade();
        theme::on_change(move || {
            if let Some(a) = weak_area.upgrade() {
                a.queue_draw();
            }
        });

        let (cmd_tx, cmd_rx) = mpsc::channel::<PowerProfile>();
        thread::spawn(move || {
            for prof in cmd_rx {
                let _ = Command::new("powerprofilesctl")
                    .args(["set", prof.as_cli()])
                    .status();
            }
        });

        let bat = Self {
            content,
            area: area.clone(),
            status_lbl,
            state,
            cmd_tx,
        };

        let motion_ctrl = EventControllerMotion::new();
        {
            let b = bat.clone();
            motion_ctrl.connect_motion(move |_, x, y| {
                let (cx, cy) = (b.area.width() as f64 * 0.5, b.area.height() as f64 * 0.5);
                let changed = {
                    let mut st = b.state.borrow_mut();
                    let h = hit_test_bat(x, y, cx, cy, st.bloom.value, st.orbit_phase);
                    if h != st.hover {
                        st.hover = h;
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    b.area.set_cursor_from_name(if b.state.borrow().hover.is_some() {
                        Some("pointer")
                    } else {
                        None
                    });
                    b.area.queue_draw();
                }
            });
        }
        {
            let b = bat.clone();
            motion_ctrl.connect_leave(move |_| {
                b.state.borrow_mut().hover = None;
                b.area.set_cursor_from_name(None);
                b.area.queue_draw();
            });
        }
        area.add_controller(motion_ctrl);

        let click_ctrl = GestureClick::builder().button(1).build();
        {
            let b = bat.clone();
            click_ctrl.connect_released(move |_, _, x, y| {
                let (cx, cy) = (b.area.width() as f64 * 0.5, b.area.height() as f64 * 0.5);
                let hit = {
                    let st = b.state.borrow();
                    hit_test_bat(x, y, cx, cy, st.bloom.value, st.orbit_phase)
                };
                if let Some(prof) = hit {
                    b.state.borrow_mut().profile = prof;
                    let _ = b.cmd_tx.send(prof);
                    b.sync_status();
                    b.area.queue_draw();
                }
            });
        }
        area.add_controller(click_ctrl);

        bat
    }

    pub fn refresh(&self) {
        let (present, cap, charging) = read_bat_sysfs();
        let prof = Command::new("powerprofilesctl")
            .arg("get")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| PowerProfile::parse(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or(PowerProfile::Balanced);
        {
            let mut st = self.state.borrow_mut();
            st.is_open = true;
            st.present = present;
            st.capacity = cap;
            st.charging = charging;
            st.profile = prof;
            st.pct_spring.set_target(cap as f64 / 100.0);
            st.last_frame_us = 0;
            if motion::reduced_motion() {
                st.bloom.snap(1.0);
                st.pct_spring.snap(cap as f64 / 100.0);
            } else {
                st.bloom.value = 0.0;
                st.bloom.vel = 0.0;
                st.bloom.set_target(1.0);
            }
        }
        self.sync_status();
        self.ensure_tick();
    }

    pub fn on_close(&self) {
        let mut st = self.state.borrow_mut();
        st.is_open = false;
        st.hover = None;
        st.last_frame_us = 0;
    }

    fn sync_status(&self) {
        let st = self.state.borrow();
        let text = if !st.present {
            format!("AC Power · {}", st.profile.label())
        } else if st.charging {
            format!("Mengisi Daya · {}%", st.capacity)
        } else {
            format!("Baterai {}% · {}", st.capacity, st.profile.label())
        };
        self.status_lbl.set_label(&text);
    }

    fn ensure_tick(&self) {
        {
            let mut st = self.state.borrow_mut();
            if st.tick_active || !st.is_open {
                return;
            }
            st.tick_active = true;
            st.last_frame_us = 0;
        }
        let st_ref = self.state.clone();
        self.area.add_tick_callback(move |w, fc| {
            let mut st = st_ref.borrow_mut();
            if !st.is_open || !w.is_visible() {
                st.tick_active = false;
                st.last_frame_us = 0;
                return glib::ControlFlow::Break;
            }
            let now_us = fc.frame_time();
            let dt = if st.last_frame_us == 0 {
                1.0 / 60.0
            } else {
                ((now_us - st.last_frame_us) as f64 / 1_000_000.0).clamp(0.001, 0.05)
            };
            st.last_frame_us = now_us;
            if motion::reduced_motion() {
                st.bloom.snap_to_target();
                st.pct_spring.snap_to_target();
                w.queue_draw();
                st.tick_active = false;
                return glib::ControlFlow::Break;
            }
            st.bloom.step(dt);
            st.pct_spring.step(dt);
            if st.charging {
                st.pulse_phase = (st.pulse_phase + dt * 3.0) % TAU;
            }
            if st.hover.is_none() {
                st.orbit_phase = (st.orbit_phase + dt) % (TAU * 100.0);
            }
            w.queue_draw();
            glib::ControlFlow::Continue
        });
    }
}

fn draw_battery_orbital(cr: &cairo::Context, w: f64, h: f64, st: &BatOrbState) {
    let (cx, cy) = (w * 0.5, h * 0.5);
    let pal = theme::current_palette();
    let surf = parse_rgb(pal.surface);
    let bd = parse_rgb(pal.border);
    let tx = parse_rgb(pal.text);
    let sub = parse_rgb(pal.subtext);
    let acc = parse_rgb(pal.accent);
    let grn = parse_rgb(pal.green);
    let red = parse_rgb(pal.red);
    let bloom = st.bloom.value.clamp(0.0, 1.12);

    let main_c = if st.charging {
        grn
    } else if st.present && st.capacity <= 20 {
        red
    } else {
        acc
    };
    let breathe = if st.charging {
        0.55 + 0.45 * st.pulse_phase.sin()
    } else {
        0.65
    };

    // 1. Setengah BELAKANG lintasan elips 3D
    for &(_, orbit_r, _, _, _) in &BAT_PLANETS {
        draw_orbit_half(cr, cx, cy, orbit_r * bloom, true, bd, 0.48, 1.1);
    }
    draw_orbit_half(cr, cx, cy, BAT_ARC_R * bloom, true, bd, 0.78, 2.2);

    // Planet di belakang
    for &(prof, orbit_r, base_ang, speed, label) in &BAT_PLANETS {
        let ang = base_ang + st.orbit_phase * speed;
        let (px, py, dz, dsc) = project_orbit(cx, cy, orbit_r * bloom, ang);
        if dz < 0.0 {
            let active = st.profile == prof;
            let hov = st.hover == Some(prof);
            let tint = if active { main_c } else if hov { acc } else { sub };
            draw_planet(cr, px, py, 8.8 * dsc, tint, surf, tx, label, dz, hov, active);
        }
    }

    // Arc kapasitas baterai di lintasan miring
    draw_orbit_arc(
        cr,
        cx,
        cy,
        BAT_ARC_R * bloom,
        -FRAC_PI_2,
        st.pct_spring.value.clamp(0.0, 1.0) * TAU,
        main_c,
        3.2,
        0.0,
        0.0,
    );

    // 2. Matahari / Core baterai
    draw_solar_core(cr, cx, cy, BAT_CORE_R * (0.65 + 0.35 * bloom), surf, main_c, breathe);
    let pct_str = if st.present {
        format!("{}%", st.capacity)
    } else {
        "AC".to_string()
    };
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(14.5);
    if let Ok(ext) = cr.text_extents(&pct_str) {
        cr.set_source_rgb(tx.0, tx.1, tx.2);
        cr.move_to(cx - ext.width() * 0.5 - ext.x_bearing(), cy + if st.charging { 8.0 } else { 5.0 });
        let _ = cr.show_text(&pct_str);
    }
    if st.charging {
        let (bx, by) = (cx, cy - 13.0);
        cr.set_source_rgba(main_c.0, main_c.1, main_c.2, 0.78 + 0.22 * breathe);
        cr.new_path();
        cr.move_to(bx + 1.5, by - 7.0);
        cr.line_to(bx - 4.0, by + 1.0);
        cr.line_to(bx, by + 1.0);
        cr.line_to(bx - 1.5, by + 7.0);
        cr.line_to(bx + 4.0, by - 1.0);
        cr.line_to(bx, by - 1.0);
        cr.close_path();
        let _ = cr.fill();
    }

    // 3. Setengah DEPAN lintasan elips 3D
    for &(_, orbit_r, _, _, _) in &BAT_PLANETS {
        draw_orbit_half(cr, cx, cy, orbit_r * bloom, false, bd, 0.72, 1.25);
    }
    draw_orbit_half(cr, cx, cy, BAT_ARC_R * bloom, false, bd, 0.88, 2.2);

    // Planet di depan
    for &(prof, orbit_r, base_ang, speed, label) in &BAT_PLANETS {
        let ang = base_ang + st.orbit_phase * speed;
        let (px, py, dz, dsc) = project_orbit(cx, cy, orbit_r * bloom, ang);
        if dz >= 0.0 {
            let active = st.profile == prof;
            let hov = st.hover == Some(prof);
            let tint = if active { main_c } else if hov { acc } else { sub };
            draw_planet(cr, px, py, 8.8 * dsc, tint, surf, tx, label, dz, hov, active);
        }
    }
}

// ============================================================================
// Helper Audio / MPRIS
// ============================================================================

fn read_audio_snapshot() -> AudioOrbSnapshot {
    let (vol_pct, vol_muted) = read_wpctl("@DEFAULT_AUDIO_SINK@");
    let (_, mic_muted) = read_wpctl("@DEFAULT_AUDIO_SOURCE@");
    let device = Command::new("wpctl")
        .args(["inspect", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .find_map(|l| {
                    let t = l.trim();
                    t.strip_prefix("node.description = \"")
                        .or_else(|| t.strip_prefix("node.nick = \""))
                        .map(|s| s.trim_end_matches('"').to_string())
                })
        })
        .unwrap_or_else(|| "Default Output".to_string());
    let (mpris_bus, mpris_playing, mpris_title) = read_mpris_brief();
    AudioOrbSnapshot {
        vol_pct,
        vol_muted,
        mic_muted,
        device,
        mpris_bus,
        mpris_playing,
        mpris_title,
    }
}

fn read_wpctl(target: &str) -> (i32, bool) {
    Command::new("wpctl")
        .args(["get-volume", target])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            let txt = String::from_utf8_lossy(&o.stdout);
            let muted = txt.contains("[MUTED]");
            let pct = txt
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<f32>().ok())
                .map(|v| (v * 100.0).round() as i32)
                .unwrap_or(0)
                .clamp(0, 100);
            (pct, muted)
        })
        .unwrap_or((0, true))
}

fn read_mpris_brief() -> (Option<String>, bool, String) {
    let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return (None, false, String::new());
    };
    let Ok(reply) = conn.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
        None,
        None,
        gio::DBusCallFlags::NONE,
        400,
        gio::Cancellable::NONE,
    ) else {
        return (None, false, String::new());
    };
    let Some(names) = reply.child_value(0).get::<Vec<String>>() else {
        return (None, false, String::new());
    };
    let mut fallback = None;
    for bus in names
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
    {
        let playing = get_mpris_prop(&conn, &bus, "PlaybackStatus")
            .and_then(|v| v.get::<String>())
            .is_some_and(|s| s == "Playing");
        let title = get_mpris_prop(&conn, &bus, "Metadata")
            .and_then(|meta| {
                for i in 0..meta.n_children() {
                    let e = meta.child_value(i);
                    if e.n_children() >= 2
                        && e.child_value(0).get::<String>().as_deref() == Some("xesam:title")
                    {
                        return e
                            .child_value(1)
                            .get::<glib::Variant>()
                            .and_then(|v| v.get::<String>());
                    }
                }
                None
            })
            .unwrap_or_default();
        if playing {
            return (Some(bus), true, title);
        }
        if fallback.is_none() {
            fallback = Some((Some(bus), false, title));
        }
    }
    fallback.unwrap_or((None, false, String::new()))
}

fn get_mpris_prop(conn: &gio::DBusConnection, bus: &str, prop: &str) -> Option<glib::Variant> {
    let args = ("org.mpris.MediaPlayer2.Player", prop).to_variant();
    let reply = conn
        .call_sync(
            Some(bus),
            "/org/mpris/MediaPlayer2",
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            400,
            gio::Cancellable::NONE,
        )
        .ok()?;
    reply.child_value(0).get::<glib::Variant>()
}

fn call_mpris(bus: &str, method: &str) {
    if let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
        let _ = conn.call_sync(
            Some(bus),
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
            method,
            None,
            None,
            gio::DBusCallFlags::NONE,
            500,
            gio::Cancellable::NONE,
        );
    }
}
