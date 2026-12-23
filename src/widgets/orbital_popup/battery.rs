use super::{
    draw_orbit_arc, draw_orbit_half, OrbitStroke, draw_planet, draw_solar_core, parse_rgb, project_orbit,
    Spring,
};
use crate::motion;
use crate::theme;
use crate::widgets::battery_popup::PowerProfile;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{Align, Box, DrawingArea, EventControllerMotion, GestureClick, Label, Orientation};
use gtk::glib;
use std::cell::RefCell;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::fs;
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;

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
        draw_orbit_half(cr, cx, cy, orbit_r * bloom, true, OrbitStroke { color: bd, alpha: 0.48, width: 1.1 });
    }
    draw_orbit_half(cr, cx, cy, BAT_ARC_R * bloom, true, OrbitStroke { color: bd, alpha: 0.78, width: 2.2 });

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
        draw_orbit_half(cr, cx, cy, orbit_r * bloom, false, OrbitStroke { color: bd, alpha: 0.72, width: 1.25 });
    }
    draw_orbit_half(cr, cx, cy, BAT_ARC_R * bloom, false, OrbitStroke { color: bd, alpha: 0.88, width: 2.2 });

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

