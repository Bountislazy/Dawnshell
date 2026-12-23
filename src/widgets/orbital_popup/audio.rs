use super::{
    angle_to_ring_fraction, draw_orbit_arc, draw_orbit_half, OrbitStroke, draw_planet, draw_solar_core,
    parse_rgb, project_orbit, unproject_orbit_polar, Spring,
};
use crate::motion;
use crate::theme;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gio, glib, Align, Box, DrawingArea, EventControllerMotion, EventControllerScroll,
    EventControllerScrollFlags, GestureClick, GestureDrag, Label, Orientation,
};
use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::process::Command;
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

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
        draw_orbit_half(cr, cx, cy, orbit_r * bloom, true, OrbitStroke { color: bd, alpha: 0.48, width: 1.1 });
    }
    draw_orbit_half(cr, cx, cy, AUDIO_VOL_R * bloom, true, OrbitStroke { color: bd, alpha: 0.78, width: 2.0 });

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
        draw_orbit_half(cr, cx, cy, orbit_r * bloom, false, OrbitStroke { color: bd, alpha: 0.72, width: 1.25 });
    }
    draw_orbit_half(cr, cx, cy, AUDIO_VOL_R * bloom, false, OrbitStroke { color: bd, alpha: 0.90, width: 2.0 });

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
