use super::{
    angle_to_ring_fraction, draw_orbit_arc, draw_orbit_half, OrbitStroke, draw_planet, draw_rounded_box,
    draw_solar_core, parse_rgb, project_orbit, unproject_orbit_polar, Spring,
};
use crate::motion;
use crate::theme;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    glib, Align, Box, DrawingArea, EventControllerMotion, EventControllerScroll,
    EventControllerScrollFlags, GestureClick, Label, Orientation,
};
use std::cell::RefCell;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::rc::Rc;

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
    draw_orbit_half(cr, cx, cy, CAL_NAV_R * bloom, true, OrbitStroke { color: bd, alpha: 0.42, width: 1.0 });
    draw_orbit_half(cr, cx, cy, CAL_DAY_R * bloom, true, OrbitStroke { color: bd, alpha: 0.55, width: 1.2 });
    draw_orbit_half(cr, cx, cy, CAL_MIN_R * bloom, true, OrbitStroke { color: bd, alpha: 0.72, width: 1.6 });
    draw_orbit_half(cr, cx, cy, CAL_SEC_R * bloom, true, OrbitStroke { color: bd, alpha: 0.78, width: 1.3 });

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
    draw_orbit_half(cr, cx, cy, CAL_NAV_R * bloom, false, OrbitStroke { color: bd, alpha: 0.65, width: 1.15 });
    draw_orbit_half(cr, cx, cy, CAL_DAY_R * bloom, false, OrbitStroke { color: bd, alpha: 0.80, width: 1.35 });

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

