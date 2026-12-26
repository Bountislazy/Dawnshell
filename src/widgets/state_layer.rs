//! Material 3 Radial Ripple (`StateLayer` ringan di Cairo, adaptasi Caelestia `StateLayer.qml`).
//!
//! - Gelombang radial lembut mengembang dari titik klik `(x, y)` dengan klip sudut membulat
//! - Menggunakan `area.color()` sehingga otomatis adaptif di tema gelap, terang, maupun Matugen
//! - Tersinkron langsung ke Wayland VSync `add_tick_callback` — **0 timer / 0% CPU saat idle**
//! - Otomatis nonaktif bila `motion::reduced_motion()` aktif.

use crate::motion;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{glib, Align, Button, DrawingArea, GestureClick, Overlay, PropagationPhase, Widget};
use std::cell::RefCell;
use std::f64::consts::{FRAC_PI_2, PI};
use std::rc::Rc;
use std::time::Instant;

const EXPAND_MS: u32 = 420;
const FADE_MS: u32 = 240;
const MAX_ALPHA: f64 = 0.14;

struct RippleState {
    cx: f64,
    cy: f64,
    end_radius: f64,
    cur_radius: f64,
    alpha: f64,
    pressed: bool,
    fading: bool,
    expand_started: Instant,
    fade_started: Instant,
    fade_from: f64,
    active: bool,
    tick_running: bool,
}

impl Default for RippleState {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            cx: 0.0,
            cy: 0.0,
            end_radius: 1.0,
            cur_radius: 0.0,
            alpha: 0.0,
            pressed: false,
            fading: false,
            expand_started: now,
            fade_started: now,
            fade_from: 0.0,
            active: false,
            tick_running: false,
        }
    }
}

/// Bungkus `Button` dengan lapisan ripple edge-to-edge di dalam `Overlay` baru.
/// Cocok untuk tombol profil baterai, preset EQ, dan tombol aksi tanpa mengubah `&Button`.
pub fn wrap(btn: &Button, radius: f64) -> Overlay {
    let overlay = Overlay::builder()
        .hexpand(btn.hexpands())
        .vexpand(btn.vexpands())
        .halign(btn.halign())
        .valign(btn.valign())
        .build();
    overlay.set_child(Some(btn));
    attach_overlay(btn, &overlay, radius);
    overlay
}

/// Pasang ripple di dalam `Button` dengan membungkus child-nya ke dalam `Overlay`
/// (mempertahankan kepemilikan `Button` secara langsung, mis. untuk `Tile` di `gtk::Fixed`).
pub fn attach_child(btn: &Button, radius: f64) {
    let Some(child) = btn.child() else {
        return;
    };
    btn.set_child(None::<&Widget>);
    let overlay = Overlay::builder()
        .hexpand(true)
        .vexpand(true)
        .halign(Align::Fill)
        .valign(Align::Fill)
        .build();
    overlay.set_child(Some(&child));
    btn.set_child(Some(&overlay));
    attach_overlay(btn, &overlay, radius);
}

/// Pasang lapisan ripple langsung ke `Overlay` yang sudah ada (mis. kartu Hero Wi-Fi).
pub fn attach_overlay(target: &impl IsA<Widget>, overlay: &Overlay, radius: f64) {
    let ripple_area = DrawingArea::builder()
        .can_target(false)
        .hexpand(true)
        .vexpand(true)
        .halign(Align::Fill)
        .valign(Align::Fill)
        .build();

    let state = Rc::new(RefCell::new(RippleState::default()));

    {
        let st_draw = state.clone();
        ripple_area.set_draw_func(move |area, cr, w, h| {
            let (active, cx, cy, cur_r, alpha) = {
                let st = st_draw.borrow();
                (st.active, st.cx, st.cy, st.cur_radius, st.alpha)
            };
            if !active || alpha <= 0.002 || w <= 2 || h <= 2 {
                return;
            }
            let wf = w as f64;
            let hf = h as f64;
            let rad = radius.min(wf * 0.5).min(hf * 0.5).max(0.0);

            let _ = cr.save();
            // Klip rapi mengikuti sudut membulat tombol
            cr.new_path();
            if rad > 0.5 {
                cr.arc(wf - rad, rad, rad, -FRAC_PI_2, 0.0);
                cr.arc(wf - rad, hf - rad, rad, 0.0, FRAC_PI_2);
                cr.arc(rad, hf - rad, rad, FRAC_PI_2, PI);
                cr.arc(rad, rad, rad, PI, 3.0 * FRAC_PI_2);
            } else {
                cr.rectangle(0.0, 0.0, wf, hf);
            }
            cr.close_path();
            cr.clip();

            // Warna adaptif mengikuti `area.color()` (foreground tombol aktif)
            let c = area.color();
            let (r, g, b) = (c.red() as f64, c.green() as f64, c.blue() as f64);

            let soft_r = cur_r.max(1.0);
            let grad = cairo::RadialGradient::new(cx, cy, 0.0, cx, cy, soft_r);
            grad.add_color_stop_rgba(0.0, r, g, b, alpha);
            grad.add_color_stop_rgba(0.76, r, g, b, alpha * 0.88);
            grad.add_color_stop_rgba(1.0, r, g, b, 0.0);
            let _ = cr.set_source(&grad);
            let _ = cr.paint();
            let _ = cr.restore();
        });
    }

    overlay.add_overlay(&ripple_area);
    overlay.set_measure_overlay(&ripple_area, false);

    // GestureClick fase Capture agar tidak menghalangi `connect_clicked` atau drag tombol
    let click = GestureClick::builder()
        .button(1)
        .propagation_phase(PropagationPhase::Capture)
        .build();

    {
        let st_press = state.clone();
        let area_press = ripple_area.clone();
        click.connect_pressed(move |_, _, x, y| {
            if motion::reduced_motion() {
                return;
            }
            let w = area_press.width() as f64;
            let h = area_press.height() as f64;
            if w <= 2.0 || h <= 2.0 {
                return;
            }
            let end_r = farthest_corner_radius(x, y, w, h) * 1.15;
            let now = Instant::now();
            let need_tick = {
                let mut st = st_press.borrow_mut();
                st.cx = x.clamp(0.0, w);
                st.cy = y.clamp(0.0, h);
                st.end_radius = end_r.max(8.0);
                st.cur_radius = 0.0;
                st.alpha = MAX_ALPHA;
                st.pressed = true;
                st.fading = false;
                st.expand_started = now;
                st.active = true;
                !st.tick_running
            };
            area_press.queue_draw();
            if need_tick {
                start_ripple_tick(&area_press, &st_press);
            }
        });
    }

    {
        let st_rel = state.clone();
        click.connect_released(move |_, _, _, _| {
            let mut st = st_rel.borrow_mut();
            st.pressed = false;
            if st.active && !st.fading {
                st.fading = true;
                st.fade_started = Instant::now();
                st.fade_from = st.alpha;
            }
        });
    }

    {
        let st_cancel = state;
        click.connect_stopped(move |_| {
            let mut st = st_cancel.borrow_mut();
            st.pressed = false;
            if st.active && !st.fading {
                st.fading = true;
                st.fade_started = Instant::now();
                st.fade_from = st.alpha;
            }
        });
    }

    target.add_controller(click);
}

fn start_ripple_tick(area: &DrawingArea, state: &Rc<RefCell<RippleState>>) {
    state.borrow_mut().tick_running = true;
    let st_ref = state.clone();
    area.add_tick_callback(move |a, _| {
        let keep_going = {
            let mut st = st_ref.borrow_mut();
            if !st.active {
                st.tick_running = false;
                return glib::ControlFlow::Break;
            }

            let exp_dur = motion::dur(EXPAND_MS).max(1) as f64;
            let t_exp = (st.expand_started.elapsed().as_secs_f64() * 1000.0 / exp_dur)
                .clamp(0.0, 1.0) as f32;
            let p_exp = motion::cubic_bezier(motion::CURVE_M3_DEFAULT_EFFECTS, t_exp) as f64;
            st.cur_radius = st.end_radius * p_exp;

            if !st.pressed && !st.fading && t_exp >= 0.85 {
                st.fading = true;
                st.fade_started = Instant::now();
                st.fade_from = st.alpha;
            }

            if st.fading {
                let fade_dur = motion::dur(FADE_MS).max(1) as f64;
                let t_fade = (st.fade_started.elapsed().as_secs_f64() * 1000.0 / fade_dur)
                    .clamp(0.0, 1.0) as f32;
                let p_fade = motion::cubic_bezier(motion::CURVE_M3_SLOW_EFFECTS, t_fade) as f64;
                st.alpha = (st.fade_from * (1.0 - p_fade)).max(0.0);
                if t_fade >= 1.0 || st.alpha <= 0.002 {
                    st.active = false;
                    st.alpha = 0.0;
                    st.tick_running = false;
                    false
                } else {
                    true
                }
            } else {
                true
            }
        };

        a.queue_draw();
        if keep_going {
            glib::ControlFlow::Continue
        } else {
            glib::ControlFlow::Break
        }
    });
}

fn farthest_corner_radius(px: f64, py: f64, w: f64, h: f64) -> f64 {
    let corners = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)];
    corners
        .into_iter()
        .map(|(cx, cy)| ((px - cx).powi(2) + (py - cy).powi(2)).sqrt())
        .fold(0.0_f64, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farthest_corner_matches_diagonal_and_center() {
        // Dari sudut (0,0) ke (30,40) = 50
        assert!((farthest_corner_radius(0.0, 0.0, 30.0, 40.0) - 50.0).abs() < 1e-6);
        // Dari pusat (15,20) ke tiap sudut = 25
        assert!((farthest_corner_radius(15.0, 20.0, 30.0, 40.0) - 25.0).abs() < 1e-6);
    }
}
