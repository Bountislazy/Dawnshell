use super::{
    draw_orbit_arc, draw_orbit_half, OrbitStroke, draw_planet, draw_rounded_box, draw_solar_core, parse_rgb,
    project_orbit, Spring,
};
use crate::motion;
use crate::theme;
use gtk::cairo;
use gtk::glib;
use gtk::prelude::*;
use gtk::{Align, Box, Button, DrawingArea, EventControllerMotion, GestureClick, Label, Orientation};
use std::cell::RefCell;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

// ============================================================================
// Network Orbital (Wi-Fi & Bluetooth ala iNiR QuickToggles dalam tata surya 3D)
// ============================================================================

const NET_W: f64 = 356.0;
const NET_H: f64 = 222.0;
const NET_CORE_R: f64 = 31.0;
const NET_ARC_R: f64 = 72.0;

/// Posisi orbit tetap untuk maksimal 4 planet perangkat/jaringan terdekat.
const NET_ORBITS: [(f64, f64, f64); 4] = [
    (112.0, 2.55, 0.24),
    (132.0, 0.60, 0.19),
    (150.0, -0.95, 0.15),
    (162.0, -2.35, 0.12),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetOrbMode {
    Wifi,
    Bluetooth,
}

#[derive(Debug, Clone)]
struct WifiNode {
    ssid: String,
    signal: i32,
    in_use: bool,
}

#[derive(Debug, Clone)]
struct BtNode {
    mac: String,
    name: String,
    connected: bool,
}

enum NetSnapshot {
    Wifi {
        radio_on: bool,
        nodes: Vec<WifiNode>,
    },
    Bluetooth {
        powered: bool,
        nodes: Vec<BtNode>,
    },
}

enum NetCmd {
    ToggleWifi(bool),
    ConnectWifi(String),
    ToggleBt(bool),
    ToggleBtDevice { mac: String, connect: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitTarget {
    Core,
    Planet(usize),
}

struct NetOrbState {
    mode: NetOrbMode,
    wifi_on: bool,
    wifi_nodes: Vec<WifiNode>,
    bt_on: bool,
    bt_nodes: Vec<BtNode>,
    hover: Option<HitTarget>,
    bloom: Spring,
    arc_spring: Spring,
    orbit_phase: f64,
    pulse_phase: f64,
    is_open: bool,
    tick_active: bool,
    last_frame_us: i64,
    busy_msg: Option<String>,
}

impl NetOrbState {
    fn new() -> Self {
        Self {
            mode: NetOrbMode::Wifi,
            wifi_on: true,
            wifi_nodes: Vec::new(),
            bt_on: false,
            bt_nodes: Vec::new(),
            hover: None,
            bloom: Spring::new(0.0, 11.5),
            arc_spring: Spring::new(0.0, 12.0),
            orbit_phase: 0.0,
            pulse_phase: 0.0,
            is_open: false,
            tick_active: false,
            last_frame_us: 0,
            busy_msg: None,
        }
    }

    fn active_arc_target(&self) -> f64 {
        match self.mode {
            NetOrbMode::Wifi => {
                if !self.wifi_on {
                    0.0
                } else {
                    self.wifi_nodes
                        .iter()
                        .find(|n| n.in_use)
                        .map(|n| (n.signal as f64 / 100.0).clamp(0.05, 1.0))
                        .unwrap_or(0.0)
                }
            }
            NetOrbMode::Bluetooth => {
                if !self.bt_on {
                    0.0
                } else if self.bt_nodes.is_empty() {
                    0.25
                } else {
                    let conn = self.bt_nodes.iter().filter(|n| n.connected).count() as f64;
                    (conn / self.bt_nodes.len().max(1) as f64).clamp(0.18, 1.0)
                }
            }
        }
    }

    fn planet_count(&self) -> usize {
        match self.mode {
            NetOrbMode::Wifi => self.wifi_nodes.len().min(NET_ORBITS.len()),
            NetOrbMode::Bluetooth => self.bt_nodes.len().min(NET_ORBITS.len()),
        }
    }
}

fn short_label(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        s.to_string()
    } else {
        let head: String = chars.into_iter().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

fn fetch_wifi_snapshot() -> NetSnapshot {
    let radio_on = Command::new("nmcli")
        .args(["radio", "wifi"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "enabled");

    let mut nodes: Vec<WifiNode> = Vec::new();
    if radio_on {
        if let Ok(out) = Command::new("nmcli")
            .args([
                "-t",
                "-f",
                "IN-USE,SSID,SIGNAL",
                "device",
                "wifi",
                "list",
                "--rescan",
                "no",
            ])
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    let parts: Vec<&str> = line.split(':').collect();
                    if parts.len() < 3 || parts[1].is_empty() {
                        continue;
                    }
                    let ssid = parts[1].to_string();
                    if nodes.iter().any(|n| n.ssid == ssid) {
                        continue;
                    }
                    let signal = parts[2].trim().parse::<i32>().unwrap_or(0).clamp(0, 100);
                    nodes.push(WifiNode {
                        in_use: parts[0] == "*",
                        ssid,
                        signal,
                    });
                }
            }
        }
        nodes.sort_by(|a, b| b.in_use.cmp(&a.in_use).then_with(|| b.signal.cmp(&a.signal)));
        nodes.truncate(NET_ORBITS.len());
    }

    NetSnapshot::Wifi { radio_on, nodes }
}

fn fetch_bt_snapshot() -> NetSnapshot {
    let powered = Command::new("bluetoothctl")
        .arg("show")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("Powered: yes"));

    let mut nodes: Vec<BtNode> = Vec::new();
    if powered {
        let connected_macs: Vec<String> = Command::new("bluetoothctl")
            .args(["devices", "Connected"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter_map(|l| l.strip_prefix("Device ").and_then(|r| r.split_whitespace().next()))
                    .map(|m| m.to_string())
                    .collect()
            })
            .unwrap_or_default();

        if let Ok(out) = Command::new("bluetoothctl")
            .args(["devices", "Paired"])
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    if let Some(rest) = line.strip_prefix("Device ") {
                        let mut it = rest.splitn(2, ' ');
                        if let (Some(mac), Some(name)) = (it.next(), it.next()) {
                            nodes.push(BtNode {
                                mac: mac.to_string(),
                                name: name.trim().to_string(),
                                connected: connected_macs.iter().any(|m| m == mac),
                            });
                        }
                    }
                }
            }
        }
        nodes.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.cmp(&b.name)));
        nodes.truncate(NET_ORBITS.len());
    }

    NetSnapshot::Bluetooth { powered, nodes }
}

fn hit_test_net(
    x: f64,
    y: f64,
    cx: f64,
    cy: f64,
    st: &NetOrbState,
) -> Option<HitTarget> {
    let bloom = st.bloom.value.clamp(0.0, 1.1);
    let count = st.planet_count();
    for (idx, &(orbit_r, base_ang, speed)) in NET_ORBITS.iter().take(count).enumerate() {
        let ang = base_ang + st.orbit_phase * speed;
        let (px, py, _, dsc) = project_orbit(cx, cy, orbit_r * bloom, ang);
        if (x - px).abs() <= 40.0 * dsc && (y - py).abs() <= 18.0 * dsc {
            return Some(HitTarget::Planet(idx));
        }
    }
    if (x - cx).hypot(y - cy) <= NET_CORE_R * (0.65 + 0.35 * bloom) + 4.0 {
        return Some(HitTarget::Core);
    }
    None
}

#[derive(Clone)]
pub struct NetworkOrbital {
    pub content: Box,
    area: DrawingArea,
    status_lbl: Label,
    wifi_btn: Button,
    bt_btn: Button,
    state: Rc<RefCell<NetOrbState>>,
    cmd_tx: mpsc::Sender<NetCmd>,
    done_rx: Rc<RefCell<Option<mpsc::Receiver<()>>>>,
}

impl NetworkOrbital {
    pub fn new() -> Self {
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(6)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["orbital-pane"])
            .build();

        // Switch pill flat tonal [Wi-Fi | Bluetooth] (adaptasi iNiR QuickToggles)
        let mode_wrap = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(2)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["orbital-toggle"])
            .build();
        let wifi_btn = Button::builder()
            .label("Wi-Fi")
            .can_focus(false)
            .css_classes(["orbital-toggle-btn", "active"])
            .build();
        let bt_btn = Button::builder()
            .label("Bluetooth")
            .can_focus(false)
            .css_classes(["orbital-toggle-btn"])
            .build();
        mode_wrap.append(&wifi_btn);
        mode_wrap.append(&bt_btn);

        let area = DrawingArea::builder()
            .content_width(NET_W as i32)
            .content_height(NET_H as i32)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["orbital-canvas"])
            .build();
        let status_lbl = Label::builder()
            .label("Wi-Fi Orbital")
            .halign(Align::Center)
            .css_classes(["orbital-status"])
            .build();

        content.append(&mode_wrap);
        content.append(&area);
        content.append(&status_lbl);

        let state = Rc::new(RefCell::new(NetOrbState::new()));
        {
            let st_d = state.clone();
            area.set_draw_func(move |_, cr, w, h| {
                draw_network_orbital(cr, w as f64, h as f64, &st_d.borrow());
            });
        }
        let weak_area = area.downgrade();
        theme::on_change(move || {
            if let Some(a) = weak_area.upgrade() {
                a.queue_draw();
            }
        });

        let (cmd_tx, cmd_rx) = mpsc::channel::<NetCmd>();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        thread::spawn(move || {
            for cmd in cmd_rx {
                match cmd {
                    NetCmd::ToggleWifi(on) => {
                        let _ = Command::new("nmcli")
                            .args(["radio", "wifi", if on { "on" } else { "off" }])
                            .status();
                    }
                    NetCmd::ConnectWifi(ssid) => {
                        let ok = Command::new("nmcli")
                            .args(["connection", "up", &ssid])
                            .output()
                            .is_ok_and(|o| o.status.success());
                        if !ok {
                            let _ = Command::new("nmcli")
                                .args(["device", "wifi", "connect", &ssid])
                                .status();
                        }
                    }
                    NetCmd::ToggleBt(on) => {
                        let _ = Command::new("bluetoothctl")
                            .args(["power", if on { "on" } else { "off" }])
                            .status();
                    }
                    NetCmd::ToggleBtDevice { mac, connect } => {
                        let _ = Command::new("bluetoothctl")
                            .args([if connect { "connect" } else { "disconnect" }, &mac])
                            .status();
                    }
                }
                let _ = done_tx.send(());
            }
        });

        let orb = Self {
            content,
            area: area.clone(),
            status_lbl,
            wifi_btn: wifi_btn.clone(),
            bt_btn: bt_btn.clone(),
            state,
            cmd_tx,
            done_rx: Rc::new(RefCell::new(Some(done_rx))),
        };

        {
            let o = orb.clone();
            wifi_btn.connect_clicked(move |_| o.set_mode(NetOrbMode::Wifi));
        }
        {
            let o = orb.clone();
            bt_btn.connect_clicked(move |_| o.set_mode(NetOrbMode::Bluetooth));
        }

        let motion_ctrl = EventControllerMotion::new();
        {
            let o = orb.clone();
            motion_ctrl.connect_motion(move |_, x, y| {
                let (cx, cy) = (o.area.width() as f64 * 0.5, o.area.height() as f64 * 0.5);
                let changed = {
                    let mut st = o.state.borrow_mut();
                    let h = hit_test_net(x, y, cx, cy, &st);
                    if h != st.hover {
                        st.hover = h;
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    o.area.set_cursor_from_name(if o.state.borrow().hover.is_some() {
                        Some("pointer")
                    } else {
                        None
                    });
                    o.area.queue_draw();
                }
            });
        }
        {
            let o = orb.clone();
            motion_ctrl.connect_leave(move |_| {
                o.state.borrow_mut().hover = None;
                o.area.set_cursor_from_name(None);
                o.area.queue_draw();
            });
        }
        area.add_controller(motion_ctrl);

        let click_ctrl = GestureClick::builder().button(1).build();
        {
            let o = orb.clone();
            click_ctrl.connect_released(move |_, _, x, y| {
                let (cx, cy) = (o.area.width() as f64 * 0.5, o.area.height() as f64 * 0.5);
                let action = {
                    let st = o.state.borrow();
                    match hit_test_net(x, y, cx, cy, &st) {
                        Some(hit) => match (st.mode, hit) {
                        (NetOrbMode::Wifi, HitTarget::Core) => {
                            let next = !st.wifi_on;
                            Some((
                                NetCmd::ToggleWifi(next),
                                if next {
                                    "Menyalakan Wi-Fi..."
                                } else {
                                    "Mematikan Wi-Fi..."
                                }
                                .to_string(),
                            ))
                        }
                        (NetOrbMode::Wifi, HitTarget::Planet(idx)) => st
                            .wifi_nodes
                            .get(idx)
                            .filter(|n| !n.in_use)
                            .map(|n| {
                                (
                                    NetCmd::ConnectWifi(n.ssid.clone()),
                                    format!("Menyambung ke {}...", short_label(&n.ssid, 16)),
                                )
                            }),
                        (NetOrbMode::Bluetooth, HitTarget::Core) => {
                            let next = !st.bt_on;
                            Some((
                                NetCmd::ToggleBt(next),
                                if next {
                                    "Menyalakan Bluetooth..."
                                } else {
                                    "Mematikan Bluetooth..."
                                }
                                .to_string(),
                            ))
                        }
                        (NetOrbMode::Bluetooth, HitTarget::Planet(idx)) => {
                            st.bt_nodes.get(idx).map(|n| {
                                let connect = !n.connected;
                                (
                                    NetCmd::ToggleBtDevice {
                                        mac: n.mac.clone(),
                                        connect,
                                    },
                                    format!(
                                        "{} {}...",
                                        if connect { "Menyambung" } else { "Memutus" },
                                        short_label(&n.name, 14)
                                    ),
                                )
                            })
                        }
                        },
                        None => None,
                    }
                };
                if let Some((cmd, msg)) = action {
                    o.state.borrow_mut().busy_msg = Some(msg);
                    o.sync_status();
                    let _ = o.cmd_tx.send(cmd);
                    o.poll_command_done();
                }
            });
        }
        area.add_controller(click_ctrl);

        orb
    }

    pub fn set_mode(&self, mode: NetOrbMode) {
        {
            let mut st = self.state.borrow_mut();
            if st.mode == mode {
                return;
            }
            st.mode = mode;
            st.hover = None;
            st.busy_msg = None;
            let target = st.active_arc_target();
            st.arc_spring.set_target(target);
            if motion::reduced_motion() {
                st.bloom.snap(1.0);
                st.arc_spring.snap(target);
            } else {
                st.bloom.value = 0.72;
                st.bloom.vel = 0.0;
                st.bloom.set_target(1.0);
            }
        }
        motion::set_class(&self.wifi_btn, "active", mode == NetOrbMode::Wifi);
        motion::set_class(&self.bt_btn, "active", mode == NetOrbMode::Bluetooth);
        self.sync_status();
        self.fetch_async(mode);
        self.area.queue_draw();
    }

    pub fn refresh(&self) {
        let mode = {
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
            st.mode
        };
        self.sync_status();
        self.fetch_async(mode);
        self.ensure_tick();
    }

    pub fn on_close(&self) {
        let mut st = self.state.borrow_mut();
        st.is_open = false;
        st.hover = None;
        st.last_frame_us = 0;
    }

    fn fetch_async(&self, mode: NetOrbMode) {
        let (tx, rx) = mpsc::channel::<NetSnapshot>();
        thread::spawn(move || {
            let snap = match mode {
                NetOrbMode::Wifi => fetch_wifi_snapshot(),
                NetOrbMode::Bluetooth => fetch_bt_snapshot(),
            };
            let _ = tx.send(snap);
        });

        let this = self.clone();
        glib::timeout_add_local(Duration::from_millis(45), move || match rx.try_recv() {
            Ok(snap) => {
                {
                    let mut st = this.state.borrow_mut();
                    match snap {
                        NetSnapshot::Wifi { radio_on, nodes } => {
                            st.wifi_on = radio_on;
                            st.wifi_nodes = nodes;
                        }
                        NetSnapshot::Bluetooth { powered, nodes } => {
                            st.bt_on = powered;
                            st.bt_nodes = nodes;
                        }
                    }
                    st.busy_msg = None;
                    let target = st.active_arc_target();
                    st.arc_spring.set_target(target);
                    if motion::reduced_motion() {
                        st.arc_spring.snap(target);
                    }
                }
                this.sync_status();
                this.area.queue_draw();
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        });
    }

    fn poll_command_done(&self) {
        let this = self.clone();
        glib::timeout_add_local(Duration::from_millis(90), move || {
            let ready = this
                .done_rx
                .borrow()
                .as_ref()
                .is_some_and(|rx| rx.try_recv().is_ok());
            if ready {
                let mode = this.state.borrow().mode;
                this.fetch_async(mode);
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }

    fn sync_status(&self) {
        let st = self.state.borrow();
        let text = if let Some(msg) = st.busy_msg.as_deref() {
            msg.to_string()
        } else {
            match st.mode {
                NetOrbMode::Wifi => {
                    if !st.wifi_on {
                        "Wi-Fi Mati · Klik inti untuk menyalakan".to_string()
                    } else if let Some(active) = st.wifi_nodes.iter().find(|n| n.in_use) {
                        format!("{} · {}%", short_label(&active.ssid, 20), active.signal)
                    } else {
                        "Wi-Fi Aktif · Belum terhubung".to_string()
                    }
                }
                NetOrbMode::Bluetooth => {
                    if !st.bt_on {
                        "Bluetooth Mati · Klik inti untuk menyalakan".to_string()
                    } else if let Some(active) = st.bt_nodes.iter().find(|n| n.connected) {
                        format!("Terhubung · {}", short_label(&active.name, 20))
                    } else if st.bt_nodes.is_empty() {
                        "Bluetooth Aktif · Tidak ada perangkat paired".to_string()
                    } else {
                        "Bluetooth Aktif · Pilih perangkat".to_string()
                    }
                }
            }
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
                st.arc_spring.snap_to_target();
                w.queue_draw();
                st.tick_active = false;
                return glib::ControlFlow::Break;
            }
            st.bloom.step(dt);
            st.arc_spring.step(dt);
            st.pulse_phase = (st.pulse_phase + dt * 2.4) % TAU;
            if st.hover.is_none() {
                st.orbit_phase = (st.orbit_phase + dt) % (TAU * 100.0);
            }
            w.queue_draw();
            glib::ControlFlow::Continue
        });
    }
}

fn draw_network_orbital(cr: &cairo::Context, w: f64, h: f64, st: &NetOrbState) {
    let (cx, cy) = (w * 0.5, h * 0.5);
    let pal = theme::current_palette();
    let bg = parse_rgb(pal.bg);
    let surf = parse_rgb(pal.surface);
    let tx = parse_rgb(pal.text);
    let sub = parse_rgb(pal.subtext);
    let acc = parse_rgb(pal.accent);
    let bloom = st.bloom.value.clamp(0.0, 1.12);

    // Latar kartu flat tonal ala iNiR PillTheme (cardTop -> cardBot + sheen halus, tanpa outline ramai)
    let card_r = 18.0;
    draw_rounded_box(cr, 1.0, 1.0, w - 2.0, h - 2.0, card_r);
    let card_grad = cairo::LinearGradient::new(0.0, 0.0, 0.0, h);
    card_grad.add_color_stop_rgba(0.0, surf.0, surf.1, surf.2, 0.55);
    card_grad.add_color_stop_rgba(1.0, bg.0, bg.1, bg.2, 0.35);
    let _ = cr.set_source(&card_grad);
    let _ = cr.fill();

    // Hairline atas (sheen: alpha(cream, 0.07))
    draw_rounded_box(cr, 1.0, 1.0, w - 2.0, h - 2.0, card_r);
    cr.set_source_rgba(tx.0, tx.1, tx.2, 0.07);
    cr.set_line_width(1.0);
    let _ = cr.stroke();

    let (is_on, core_text, main_c) = match st.mode {
        NetOrbMode::Wifi => {
            let txt = if !st.wifi_on {
                "OFF".to_string()
            } else if let Some(n) = st.wifi_nodes.iter().find(|n| n.in_use) {
                format!("{}%", n.signal)
            } else {
                "Wi-Fi".to_string()
            };
            (st.wifi_on, txt, if st.wifi_on { acc } else { sub })
        }
        NetOrbMode::Bluetooth => {
            let txt = if st.bt_on { "BT ON" } else { "OFF" }.to_string();
            (st.bt_on, txt, if st.bt_on { acc } else { sub })
        }
    };

    let glow = if is_on {
        0.55 + 0.35 * st.pulse_phase.sin()
    } else {
        0.2
    };
    let count = st.planet_count();

    // 1. Setengah BELAKANG lintasan elips 3D (hairSoft: alpha(cream, 0.08))
    for &(orbit_r, _, _) in NET_ORBITS.iter().take(count) {
        draw_orbit_half(cr, cx, cy, orbit_r * bloom, true, OrbitStroke { color: tx, alpha: 0.08, width: 1.0 });
    }
    draw_orbit_half(cr, cx, cy, NET_ARC_R * bloom, true, OrbitStroke { color: tx, alpha: 0.13, width: 1.8 });

    // Planet di belakang
    for idx in 0..count {
        let (orbit_r, base_ang, speed) = NET_ORBITS[idx];
        let ang = base_ang + st.orbit_phase * speed;
        let (px, py, dz, dsc) = project_orbit(cx, cy, orbit_r * bloom, ang);
        if dz < 0.0 {
            let (label, active) = match st.mode {
                NetOrbMode::Wifi => (short_label(&st.wifi_nodes[idx].ssid, 9), st.wifi_nodes[idx].in_use),
                NetOrbMode::Bluetooth => (short_label(&st.bt_nodes[idx].name, 9), st.bt_nodes[idx].connected),
            };
            let hov = st.hover == Some(HitTarget::Planet(idx));
            let tint = if active || hov { acc } else { sub };
            draw_planet(cr, px, py, 8.6 * dsc, tint, surf, tx, &label, dz, hov, active);
        }
    }

    // Arc status / kekuatan sinyal di lintasan miring (flameGlow)
    draw_orbit_arc(
        cr,
        cx,
        cy,
        NET_ARC_R * bloom,
        -FRAC_PI_2,
        st.arc_spring.value.clamp(0.0, 1.0) * TAU,
        main_c,
        3.0,
        0.0,
        0.0,
    );

    // 2. Core pusat Wi-Fi / Bluetooth (flameCore / flameGlow ala iNiR PillTheme)
    let core_glow = if st.hover == Some(HitTarget::Core) {
        (glow + 0.35).min(1.1)
    } else {
        glow
    };
    draw_solar_core(cr, cx, cy, NET_CORE_R * (0.65 + 0.35 * bloom), surf, main_c, core_glow);
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(12.5);
    if let Ok(ext) = cr.text_extents(&core_text) {
        cr.set_source_rgba(tx.0, tx.1, tx.2, if is_on { 0.96 } else { 0.62 });
        cr.move_to(cx - ext.width() * 0.5 - ext.x_bearing(), cy + ext.height() * 0.5 - 1.0);
        let _ = cr.show_text(&core_text);
    }

    // 3. Setengah DEPAN lintasan elips 3D (hair: alpha(cream, 0.13))
    for &(orbit_r, _, _) in NET_ORBITS.iter().take(count) {
        draw_orbit_half(cr, cx, cy, orbit_r * bloom, false, OrbitStroke { color: tx, alpha: 0.13, width: 1.1 });
    }
    draw_orbit_half(cr, cx, cy, NET_ARC_R * bloom, false, OrbitStroke { color: tx, alpha: 0.16, width: 1.8 });

    // Planet di depan
    for idx in 0..count {
        let (orbit_r, base_ang, speed) = NET_ORBITS[idx];
        let ang = base_ang + st.orbit_phase * speed;
        let (px, py, dz, dsc) = project_orbit(cx, cy, orbit_r * bloom, ang);
        if dz >= 0.0 {
            let (label, active) = match st.mode {
                NetOrbMode::Wifi => (short_label(&st.wifi_nodes[idx].ssid, 9), st.wifi_nodes[idx].in_use),
                NetOrbMode::Bluetooth => (short_label(&st.bt_nodes[idx].name, 9), st.bt_nodes[idx].connected),
            };
            let hov = st.hover == Some(HitTarget::Planet(idx));
            let tint = if active || hov { acc } else { sub };
            draw_planet(cr, px, py, 8.6 * dsc, tint, surf, tx, &label, dz, hov, active);
        }
    }
}
