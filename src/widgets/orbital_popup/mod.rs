mod audio;
mod battery;
mod calendar;
mod network;

pub use audio::AudioOrbital;
pub use battery::BatteryOrbital;
pub use calendar::CalendarOrbital;
pub use network::NetworkOrbital;

use crate::motion;
use crate::theme;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{Align, Box, Button, Orientation, Stack, StackTransitionType};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::rc::Rc;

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
const ORBIT_SQUASH: f64 = 0.54;

/// Proyeksikan koordinat polar `(r, angle)` di bidang orbit 3D ke layar 2D.
/// Mengembalikan `(sx, sy, depth_z, depth_scale)`:
/// - `depth_z` ∈ `[-1.0, 1.0]` (`< 0` di belakang matahari/core, `>= 0` di depan kamera)
/// - `depth_scale` ∈ `[0.82, 1.18]` (efek perspektif ukuran jauh/dekat)
#[inline]
pub(super) fn project_orbit(cx: f64, cy: f64, r: f64, angle: f64) -> (f64, f64, f64, f64) {
    let lx = r * angle.cos();
    let ly = r * angle.sin() * ORBIT_SQUASH;
    let cos_t = ORBIT_TILT.cos();
    let sin_t = ORBIT_TILT.sin();
    let sx = cx + lx * cos_t - ly * sin_t;
    let sy = cy + lx * sin_t + ly * cos_t;
    let depth_z = angle.sin();
    let depth_scale = 1.0 + depth_z * 0.21;
    (sx, sy, depth_z, depth_scale)
}

/// Kebalikan proyeksi `project_orbit` untuk hit-testing / drag di bidang orbit miring.
#[inline]
pub(super) fn unproject_orbit_polar(x: f64, y: f64, cx: f64, cy: f64) -> (f64, f64) {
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
pub(super) fn angle_to_ring_fraction(angle: f64) -> f64 {
    let shifted = (angle + FRAC_PI_2).rem_euclid(TAU);
    (shifted / TAU).clamp(0.0, 1.0)
}

pub(super) fn parse_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.53, 0.75, 0.82);
    }
    let byte = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(160) as f64 / 255.0;
    (byte(0), byte(2), byte(4))
}

/// Gaya garis lintasan orbit.
#[derive(Clone, Copy)]
pub(super) struct OrbitStroke {
    pub color: (f64, f64, f64),
    pub alpha: f64,
    pub width: f64,
}

/// Gambar setengah elips lintasan orbit (`back = true` di belakang core, `false` di depan core).
pub(super) fn draw_orbit_half(
    cr: &cairo::Context,
    cx: f64,
    cy: f64,
    r: f64,
    back: bool,
    stroke: OrbitStroke,
) {
    let (color, alpha, line_w) = (stroke.color, stroke.alpha, stroke.width);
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
    cr.set_source_rgba(color.0, color.1, color.2, alpha * 0.35);
    cr.set_line_width(line_w + 2.6);
    let _ = cr.stroke_preserve();
    cr.set_source_rgba(color.0, color.1, color.2, alpha);
    cr.set_line_width(line_w);
    let _ = cr.stroke();
}

/// Gambar arc progress pada lintasan elips 3D (dengan `filter_front` untuk painter's Z-order).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_orbit_arc(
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
pub(super) fn draw_solar_core(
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
    let glow = glow.clamp(0.15, 1.2);
    // Warna matahari: aksen tema dicampur putih-kuning hangat
    let sun = (
        (accent.0 * 0.45 + 0.55).min(1.0),
        (accent.1 * 0.45 + 0.50).min(1.0),
        (accent.2 * 0.45 + 0.32).min(1.0),
    );

    // --- Bintang-bintang deterministik di sekeliling orbit ---
    // Posisi pseudo-random stabil (hash indeks), kelap-kelip mengikuti glow.
    let field_r = r * 4.6 + 70.0;
    for i in 0..90u32 {
        let h1 = (i.wrapping_mul(2654435761) >> 8) as f64 / 16_777_216.0;
        let h2 = (i.wrapping_mul(2246822519) >> 8) as f64 / 16_777_216.0;
        let ang = h1 * TAU;
        let dist = r * 1.35 + h2 * field_r;
        let (sx, sy) = (cx + dist * ang.cos(), cy + dist * ang.sin() * 0.72);
        let twinkle = 0.45 + 0.55 * ((i as f64 * 1.7 + glow * 6.0).sin() * 0.5 + 0.5);
        let star_r = if i % 11 == 0 { 1.7 } else if i % 4 == 0 { 1.15 } else { 0.75 };
        cr.set_source_rgba(1.0, 0.98, 0.92, 0.55 * twinkle);
        cr.arc(sx, sy, star_r, 0.0, TAU);
        let _ = cr.fill();
        // Bintang besar: kilau empat arah
        if i % 11 == 0 {
            cr.set_source_rgba(1.0, 0.98, 0.92, 0.35 * twinkle);
            cr.set_line_width(0.8);
            cr.move_to(sx - 4.5, sy);
            cr.line_to(sx + 4.5, sy);
            cr.move_to(sx, sy - 4.5);
            cr.line_to(sx, sy + 4.5);
            let _ = cr.stroke();
        }
    }

    // --- Halo matahari terang di belakang planet-planet ---
    let halo_r = r * 3.4 + 46.0;
    let halo = cairo::RadialGradient::new(cx, cy, r * 0.2, cx, cy, halo_r);
    halo.add_color_stop_rgba(0.0, sun.0, sun.1, sun.2, 0.34 * glow);
    halo.add_color_stop_rgba(0.35, sun.0, sun.1, sun.2, 0.16 * glow);
    halo.add_color_stop_rgba(0.7, accent.0, accent.1, accent.2, 0.06 * glow);
    halo.add_color_stop_rgba(1.0, accent.0, accent.1, accent.2, 0.0);
    let _ = cr.set_source(&halo);
    cr.arc(cx, cy, halo_r, 0.0, TAU);
    let _ = cr.fill();

    // --- Sinar matahari lembut berputar perlahan mengikuti glow ---
    cr.save().ok();
    cr.translate(cx, cy);
    cr.rotate(glow * 0.6);
    for i in 0..12 {
        let a = i as f64 / 12.0 * TAU;
        let len = r + 20.0 + if i % 2 == 0 { 12.0 } else { 0.0 };
        cr.set_source_rgba(sun.0, sun.1, sun.2, 0.10 * glow);
        cr.set_line_width(3.2);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.move_to(a.cos() * (r + 3.0), a.sin() * (r + 3.0));
        cr.line_to(a.cos() * len, a.sin() * len);
        let _ = cr.stroke();
    }
    cr.restore().ok();

    // --- Korona ---
    let corona = cairo::RadialGradient::new(cx, cy, r * 0.25, cx, cy, r + 30.0);
    corona.add_color_stop_rgba(0.0, sun.0, sun.1, sun.2, 0.55 * glow);
    corona.add_color_stop_rgba(0.45, sun.0, sun.1, sun.2, 0.20 * glow);
    corona.add_color_stop_rgba(1.0, sun.0, sun.1, sun.2, 0.0);
    let _ = cr.set_source(&corona);
    cr.arc(cx, cy, r + 30.0, 0.0, TAU);
    let _ = cr.fill();

    // --- Badan matahari: putih panas di tengah, aksen di tepi ---
    let body = cairo::RadialGradient::new(cx - r * 0.25, cy - r * 0.25, 1.0, cx, cy, r);
    body.add_color_stop_rgba(0.0, 1.0, 0.99, 0.94, 1.0);
    body.add_color_stop_rgba(0.38, sun.0, sun.1, sun.2, 0.98);
    body.add_color_stop_rgba(0.78, accent.0, accent.1, accent.2, 0.92);
    body.add_color_stop_rgba(1.0, surf.0, surf.1, surf.2, 0.96);
    let _ = cr.set_source(&body);
    cr.arc(cx, cy, r, 0.0, TAU);
    let _ = cr.fill();

    cr.set_source_rgba(sun.0, sun.1, sun.2, 0.65 + 0.3 * glow);
    cr.set_line_width(1.6);
    cr.arc(cx, cy, r - 0.5, 0.0, TAU);
    let _ = cr.stroke();
}

pub(super) fn draw_rounded_box(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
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
pub(super) fn draw_planet(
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
    let bh = (30.0 * scale).max(27.0);
    let bx = x - bw * 0.5;
    let by = y - bh * 0.5;
    let rad = 11.0 * scale;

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
#[allow(dead_code)]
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

