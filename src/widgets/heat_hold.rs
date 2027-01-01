use crate::motion;
use crate::theme;
use gtk::cairo;
use gtk::glib;
use gtk::prelude::*;
use gtk::{Button, DrawingArea, EventControllerMotion, GestureClick, Overlay, PropagationPhase};
use std::cell::RefCell;
use std::f64::consts::{FRAC_PI_2, PI};
use std::rc::Rc;

const DRAIN_MS: f64 = 180.0;

struct HoldState {
    hold: f64,
    pressing: bool,
    fired: bool,
    tick_active: bool,
    last_frame_us: i64,
    hold_ms: f64,
    radius: f64,
}

impl HoldState {
    fn new(hold_ms: u64, radius: f64) -> Self {
        // Selaras dengan HeatHold.qml: jangan pernah runtuh ke 0ms agar aksi destruktif tetap disengaja.
        Self {
            hold: 0.0,
            pressing: false,
            fired: false,
            tick_active: false,
            last_frame_us: 0,
            hold_ms: (hold_ms.max(700)) as f64,
            radius,
        }
    }
}

/// Membungkus tombol destruktif dengan mekanik tekan-tahan ala `iNiR HeatHold.qml`:
/// - `hold` terisi `0 → 1` selama `hold_ms` (min `700ms`, default disarankan `950–1100ms`)
/// - Otomatis membatalkan & menguras (`drain`) saat kursor keluar atau tombol dilepas sebelum penuh
/// - `fired` latch mencegah pelepasan setelah konfirmasi terbaca ulang
/// - **0 timer** saat idle (tick callback berhenti otomatis setelah `hold == 0`).
pub fn wrap_button<F>(button: &Button, hold_ms: u64, radius: f64, on_confirm: F) -> Overlay
where
    F: Fn() + 'static,
{
    let overlay = Overlay::new();
    overlay.set_child(Some(button));

    let fill_area = DrawingArea::builder()
        .can_target(false)
        .hexpand(true)
        .vexpand(true)
        .build();
    overlay.add_overlay(&fill_area);
    overlay.set_measure_overlay(&fill_area, false);

    let state = Rc::new(RefCell::new(HoldState::new(hold_ms, radius)));
    let on_confirm = Rc::new(on_confirm);

    {
        let st = state.clone();
        fill_area.set_draw_func(move |_, cr, w, h| {
            let s = st.borrow();
            if s.hold <= 0.001 {
                return;
            }
            draw_heat_fill(cr, w as f64, h as f64, s.hold.clamp(0.0, 1.0), s.radius);
        });
    }

    let start_tick = {
        let st_ref = state.clone();
        let area = fill_area.clone();
        let confirm_cb = on_confirm.clone();
        move || {
            {
                let mut st = st_ref.borrow_mut();
                if st.tick_active {
                    return;
                }
                st.tick_active = true;
                st.last_frame_us = 0;
            }
            let st_t = st_ref.clone();
            let cb_t = confirm_cb.clone();
            area.add_tick_callback(move |w, fc| {
                let fire_now = {
                    let mut st = st_t.borrow_mut();
                    let now_us = fc.frame_time();
                    let dt_ms = if st.last_frame_us == 0 {
                        16.6
                    } else {
                        ((now_us - st.last_frame_us) as f64 / 1_000.0).clamp(1.0, 60.0)
                    };
                    st.last_frame_us = now_us;

                    let mut should_fire = false;
                    if st.pressing && !st.fired {
                        st.hold = (st.hold + dt_ms / st.hold_ms).min(1.0);
                        if st.hold >= 1.0 {
                            st.fired = true;
                            st.pressing = false;
                            should_fire = true;
                        }
                    } else if motion::reduced_motion() {
                        st.hold = 0.0;
                    } else {
                        st.hold = (st.hold - dt_ms / DRAIN_MS).max(0.0);
                    }
                    should_fire
                };

                w.queue_draw();
                if fire_now {
                    cb_t();
                }

                let mut st = st_t.borrow_mut();
                if !st.pressing && st.hold <= 0.001 {
                    st.hold = 0.0;
                    st.tick_active = false;
                    st.last_frame_us = 0;
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        }
    };

    let click = GestureClick::builder()
        .button(1)
        .propagation_phase(PropagationPhase::Capture)
        .build();
    {
        let st = state.clone();
        let tick = start_tick.clone();
        click.connect_pressed(move |_, _, _, _| {
            {
                let mut s = st.borrow_mut();
                s.pressing = true;
                s.fired = false;
            }
            tick();
        });
    }
    {
        let st = state.clone();
        click.connect_released(move |_, _, _, _| {
            st.borrow_mut().pressing = false;
        });
    }
    {
        let st = state.clone();
        click.connect_cancel(move |_, _| {
            st.borrow_mut().pressing = false;
        });
    }
    button.add_controller(click);

    let motion_ctrl = EventControllerMotion::new();
    {
        let st = state.clone();
        motion_ctrl.connect_leave(move |_| {
            st.borrow_mut().pressing = false;
        });
    }
    button.add_controller(motion_ctrl);

    overlay
}

fn draw_heat_fill(cr: &cairo::Context, w: f64, h: f64, hold: f64, radius: f64) {
    if w <= 2.0 || h <= 2.0 {
        return;
    }
    // Sedikit ease-out agar rasa tekan-tahan terasa mantap seperti HeatHold.qml
    let eased = ease_out_cubic(hold);
    let r = radius.min(w * 0.5).min(h * 0.5);
    let (rr, rg, rb) = parse_rgb(theme::current_palette().red);

    rounded_rect(cr, 0.0, 0.0, w, h, r);
    cr.clip();

    // Lapisan heat fill dari kiri ke kanan
    let fill_w = w * eased;
    let grad = cairo::LinearGradient::new(0.0, 0.0, fill_w.max(1.0), 0.0);
    grad.add_color_stop_rgba(0.0, rr, rg, rb, 0.20 + 0.14 * eased);
    grad.add_color_stop_rgba(1.0, rr, rg, rb, 0.36 + 0.22 * eased);
    let _ = cr.set_source(&grad);
    cr.rectangle(0.0, 0.0, fill_w, h);
    let _ = cr.fill();

    // Garis kilap tipis pada ujung progress
    cr.set_source_rgba(
        1.0,
        1.0,
        1.0,
        0.22 * (1.0 - (eased - 0.85).max(0.0) * 4.0).clamp(0.0, 1.0),
    );
    cr.rectangle((fill_w - 2.0).max(0.0), 0.0, 2.0, h);
    let _ = cr.fill();
}

#[inline]
fn ease_out_cubic(t: f64) -> f64 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    cr.new_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn parse_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.75, 0.38, 0.42);
    }
    let byte = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(160) as f64 / 255.0;
    (byte(0), byte(2), byte(4))
}

#[cfg(test)]
mod tests {
    use super::ease_out_cubic;

    #[test]
    fn heat_hold_ease_bounds() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5);
    }
}
