pub mod attached_shape;
pub mod backdrop_blur;
pub mod digit;
pub mod reveal;
pub mod spring_bin;

pub use attached_shape::{IrisAnimator, IrisOrigin};
pub use spring_bin::SpringTransformBin;

use gtk::prelude::*;
use gtk::{gdk, glib, Widget};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Durasi standar (ms) selaras kurva heroOut (`cubic-bezier(0.16, 1, 0.3, 1)`):
/// start responsif lalu meluncur panjang & halus hingga berhenti tanpa sentakan.
pub const ENTER_MS: u32 = 340;
pub const EXIT_MS: u32 = 240;
pub const MORPH_MS: u32 = 340;
pub const DIGIT_MS: u32 = 420;
pub const WS_REVEAL_MS: u32 = 360;

/// Kurva cubic Bézier (x1, y1, x2, y2) dasar DawnShell (non-overshoot).
#[allow(dead_code)]
pub const CURVE_ORBITAL: [f32; 4] = [0.16, 1.0, 0.3, 1.0];
#[allow(dead_code)]
pub const CURVE_STANDARD: [f32; 4] = [0.16, 1.0, 0.3, 1.0];
#[allow(dead_code)]
pub const CURVE_ENTER: [f32; 4] = [0.16, 1.0, 0.3, 1.0];
#[allow(dead_code)]
pub const CURVE_AWAY: [f32; 4] = [0.4, 0.0, 0.2, 1.0];
#[allow(dead_code)]
pub const CURVE_OUT_CUBIC: [f32; 4] = [0.16, 1.0, 0.3, 1.0];

/// Token Kurva & Durasi Material 3 Expressive (adaptasi Caelestia `tokens.hpp`):
/// - **Spatial** (posisi, ukuran, scale, slide): spring overshoot halus & hidup
/// - **Effects** (opacity, warna, tint): mulus tanpa overshoot agar tidak berkedip
#[allow(dead_code)]
pub const M3_FAST_SPATIAL_MS: u32 = 350;
#[allow(dead_code)]
pub const M3_DEFAULT_SPATIAL_MS: u32 = 460;
#[allow(dead_code)]
pub const M3_SLOW_SPATIAL_MS: u32 = 600;
#[allow(dead_code)]
pub const M3_FAST_EFFECTS_MS: u32 = 150;
#[allow(dead_code)]
pub const M3_DEFAULT_EFFECTS_MS: u32 = 200;
#[allow(dead_code)]
pub const M3_SLOW_EFFECTS_MS: u32 = 300;

#[allow(dead_code)]
pub const CURVE_M3_FAST_SPATIAL: [f32; 4] = [0.42, 1.67, 0.21, 0.90];
#[allow(dead_code)]
pub const CURVE_M3_DEFAULT_SPATIAL: [f32; 4] = [0.38, 1.21, 0.22, 1.00];
#[allow(dead_code)]
pub const CURVE_M3_SLOW_SPATIAL: [f32; 4] = [0.39, 1.29, 0.35, 0.98];
#[allow(dead_code)]
pub const CURVE_M3_FAST_EFFECTS: [f32; 4] = [0.31, 0.94, 0.34, 1.00];
#[allow(dead_code)]
pub const CURVE_M3_DEFAULT_EFFECTS: [f32; 4] = [0.34, 0.80, 0.34, 1.00];
#[allow(dead_code)]
pub const CURVE_M3_SLOW_EFFECTS: [f32; 4] = [0.34, 0.88, 0.34, 1.00];

/// Equalizer preset morph + electric sweep (tunable di sini).
/// Durasi morph tiap band (ms), sebelum stagger.
pub const EQ_MORPH_MS: f64 = 560.0;
/// Delay antar band kiri->kanan (ms): gelombang organik.
pub const EQ_STAGGER_MS: f64 = 38.0;
/// Durasi sweep listrik melintasi 10 band (ms).
pub const EQ_SWEEP_MS: f64 = 780.0;
/// Intensitas glow/spark sweep 0.0..=1.0.
pub const EQ_SWEEP_INTENSITY: f64 = 0.9;
/// Overshoot spring morph (easeOutBack s).
pub const EQ_SPRING_OVERSHOOT: f64 = 1.35;

/// easeOutBack: melampaui target sedikit lalu settle (spring feel).
pub fn eq_spring(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let u = t - 1.0;
    1.0 + (EQ_SPRING_OVERSHOOT + 1.0) * u * u * u + EQ_SPRING_OVERSHOOT * u * u
}

/// Parameter fisika spring terpusat (meniru profil Hakuspace `animations.kdl`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringParams {
    pub damping_ratio: f64,
    pub stiffness: f64,
    pub epsilon: f64,
}

/// Gerak utama (Popup card, Control Center, App Launcher):
/// critically damped (ζ = 1.0, k = 800, ε = 0.0001) — cepat, presisi, tanpa overshoot.
pub const SPRING_MAIN: SpringParams = SpringParams {
    damping_ratio: 1.0,
    stiffness: 800.0,
    epsilon: 0.0001,
};

/// Notifikasi & OSD (Volume, Brightness, Keyboard Light, Airplane, Notification):
/// underdamped (ζ = 0.6, k = 1000, ε = 0.001) — responsif dengan pantulan halus yang hidup.
pub const SPRING_OSD: SpringParams = SpringParams {
    damping_ratio: 0.6,
    stiffness: 1000.0,
    epsilon: 0.001,
};

/// Indikator perpindahan Workspace:
/// overdamped (ζ = 1.2, k = 1000, ε = 0.0001) — meluncur mantap dan terkendali tanpa overshoot.
pub const SPRING_WORKSPACE: SpringParams = SpringParams {
    damping_ratio: 1.2,
    stiffness: 1000.0,
    epsilon: 0.0001,
};

/// Rentang slowdown global (default 1.0; Hakuspace 1.7).
pub const SLOWDOWN_MIN: f32 = 1.0;
pub const SLOWDOWN_MAX: f32 = 1.7;

static ANIMATIONS_ENABLED: AtomicBool = AtomicBool::new(true);
static ANIM_SPEED_MILLI: AtomicU32 = AtomicU32::new(1000);
static SLOWDOWN_MILLI: AtomicU32 = AtomicU32::new(1000);
static DURATION_SCALE_MILLI: AtomicU32 = AtomicU32::new(1000);
static IRIS_ENABLED: AtomicBool = AtomicBool::new(true);
static IRIS_ORIGIN_CODE: AtomicU8 = AtomicU8::new(0); // 0 = TopRight, 1 = Center, 2 = TopLeft

fn env_reduced_motion() -> bool {
    static REDUCED: OnceLock<bool> = OnceLock::new();
    *REDUCED.get_or_init(|| {
        std::env::var("DAWNSHELL_REDUCED_MOTION")
            .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    })
}

fn env_anim_speed() -> Option<f32> {
    static SPEED: OnceLock<Option<f32>> = OnceLock::new();
    *SPEED.get_or_init(|| {
        std::env::var("DAWNSHELL_ANIM_SPEED")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .map(|v| v.clamp(0.25, 3.0))
    })
}

fn env_slowdown() -> Option<f64> {
    static SLOWDOWN: OnceLock<Option<f64>> = OnceLock::new();
    *SLOWDOWN.get_or_init(|| {
        std::env::var("DAWNSHELL_SLOWDOWN")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .map(|v| v.clamp(SLOWDOWN_MIN as f64, SLOWDOWN_MAX as f64))
    })
}

/// Atur faktor perlambatan spring global (`1.0..=1.7`, default `1.0`).
pub fn set_slowdown(factor: f32) {
    let clamped = factor.clamp(SLOWDOWN_MIN, SLOWDOWN_MAX);
    SLOWDOWN_MILLI.store((clamped * 1000.0).round() as u32, Ordering::Relaxed);
}

/// Faktor perlambatan spring global aktif (`1.0..=1.7`, default `1.0`; env `DAWNSHELL_SLOWDOWN` prioritas).
pub fn slowdown() -> f64 {
    if let Some(env) = env_slowdown() {
        return env;
    }
    (SLOWDOWN_MILLI.load(Ordering::Relaxed) as f64 / 1000.0)
        .clamp(SLOWDOWN_MIN as f64, SLOWDOWN_MAX as f64)
}

/// Aktif/nonaktifkan efek Circular Iris Reveal secara runtime (mis. preset `Lengkap` vs `Ringan`).
pub fn set_iris_enabled(enabled: bool) {
    IRIS_ENABLED.store(enabled, Ordering::Relaxed);
}

/// Apakah Circular Iris Reveal sedang aktif.
pub fn iris_enabled() -> bool {
    !reduced_motion() && IRIS_ENABLED.load(Ordering::Relaxed)
}

/// Atur titik asal Circular Iris Reveal (`TopRight`, `TopLeft`, atau `Center`).
pub fn set_iris_origin(origin: IrisOrigin) {
    let code = match origin {
        IrisOrigin::TopRight => 0,
        IrisOrigin::Center => 1,
        IrisOrigin::TopLeft => 2,
    };
    IRIS_ORIGIN_CODE.store(code, Ordering::Relaxed);
}

/// Titik asal Circular Iris Reveal aktif.
pub fn iris_origin() -> IrisOrigin {
    match IRIS_ORIGIN_CODE.load(Ordering::Relaxed) {
        1 => IrisOrigin::Center,
        2 => IrisOrigin::TopLeft,
        _ => IrisOrigin::TopRight,
    }
}

/// Skala durasi tambahan untuk preset (`1.0` = Lengkap, `0.65` = Ringan / dipangkas).
pub fn set_duration_scale(scale: f32) {
    let clamped = scale.clamp(0.4, 2.0);
    DURATION_SCALE_MILLI.store((clamped * 1000.0).round() as u32, Ordering::Relaxed);
}

/// Skala durasi aktif dari preset (`1.0` = Lengkap, `< 1.0` = lebih cepat/dipangkas).
pub fn duration_scale() -> f64 {
    (DURATION_SCALE_MILLI.load(Ordering::Relaxed) as f64 / 1000.0).clamp(0.4, 2.0)
}

/// Terapkan preset animasi (`Lengkap` / `Ringan` / `Mati`), slowdown global (`1.0..=1.7`),
/// dan origin iris secara live tanpa restart shell.
pub fn apply_settings(
    preset: crate::settings::AnimationPreset,
    slowdown_factor: f32,
    origin: IrisOrigin,
    speed: f32,
) {
    use crate::settings::AnimationPreset;
    match preset {
        AnimationPreset::Lengkap => {
            set_animations_enabled(true);
            set_iris_enabled(false);
            set_duration_scale(1.0);
        }
        AnimationPreset::Ringan => {
            set_animations_enabled(true);
            set_iris_enabled(false);
            set_duration_scale(0.65);
        }
        AnimationPreset::Mati => {
            set_animations_enabled(false);
            set_iris_enabled(false);
            set_duration_scale(1.0);
        }
    }
    set_slowdown(slowdown_factor);
    set_iris_origin(origin);
    set_anim_speed(speed);
}

/// Pelacak langkah waktu (`dt` detik) berbasis `gdk::FrameClock::frame_time()`.
/// Memberi `dt` stabil lintas refresh rate (60/120/240Hz) dan diklem `1ms..=50ms` agar kebal lonjakan.
#[derive(Debug, Clone, Copy, Default)]
pub struct FrameDelta {
    last_us: Option<i64>,
}

impl FrameDelta {
    pub fn new() -> Self {
        Self { last_us: None }
    }

    pub fn reset(&mut self) {
        self.last_us = None;
    }

    pub fn step(&mut self, frame_clock: &gdk::FrameClock) -> f64 {
        let now_us = frame_clock.frame_time();
        let dt = match self.last_us {
            None => 1.0 / 60.0,
            Some(prev) if now_us > prev => {
                ((now_us - prev) as f64 / 1_000_000.0).clamp(0.001, 0.05)
            }
            Some(_) => 0.0,
        };
        self.last_us = Some(now_us);
        dt
    }
}

/// Integrator osilator harmonik teredam (closed-form analitik) untuk animasi berbasis FrameClock.
/// - Stabil tanpa syarat pada semua refresh rate dan nilai `stiffness`
/// - Mendukung underdamped (`ζ < 1`), critically damped (`ζ == 1`), dan overdamped (`ζ > 1`)
/// - Otomatis berhenti total (`false`) saat simpangan & energi kecepatan berada dalam `epsilon`.
#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pos: f64,
    vel: f64,
    target: f64,
    amplitude: f64,
    params: SpringParams,
}

impl Spring {
    pub fn at(value: f64, params: SpringParams) -> Self {
        Self {
            pos: value,
            vel: 0.0,
            target: value,
            amplitude: 1.0,
            params,
        }
    }

    pub fn value(&self) -> f64 {
        self.pos
    }

    pub fn velocity(&self) -> f64 {
        self.vel
    }

    pub fn target(&self) -> f64 {
        self.target
    }

    pub fn set_velocity(&mut self, vel: f64) {
        self.vel = vel;
    }

    pub fn snap(&mut self, value: f64) {
        self.pos = value;
        self.target = value;
        self.vel = 0.0;
        self.amplitude = 1.0;
    }

    pub fn set_target(&mut self, target: f64) {
        if (target - self.target).abs() <= f64::EPSILON {
            return;
        }
        self.target = target;
        self.vel = 0.0;
        self.amplitude = (self.pos - target).abs().max(1.0);
    }

    pub fn is_settled(&self) -> bool {
        let k = self.params.stiffness;
        if k <= 0.0 || self.params.damping_ratio <= 0.0 {
            return true;
        }
        let omega0 = k.sqrt();
        let eps = self.params.epsilon * self.amplitude.max(1.0);
        let dx = (self.pos - self.target).abs();
        let dv = (self.vel / omega0).abs();
        dx <= eps && dv <= eps
    }

    /// Langkah integrasi analitik mentah (tanpa membaca global `slowdown`/`reduced_motion`).
    /// Mengembalikan `true` selama masih bergerak, `false` saat sudah berhenti total di `target`.
    pub fn step_raw(&mut self, dt_secs: f64) -> bool {
        let k = self.params.stiffness;
        let zeta = self.params.damping_ratio;
        if k <= 0.0 || zeta <= 0.0 {
            self.pos = self.target;
            self.vel = 0.0;
            return false;
        }
        if self.is_settled() {
            self.pos = self.target;
            self.vel = 0.0;
            return false;
        }
        if dt_secs <= 0.0 {
            return true;
        }

        let x0 = self.pos - self.target;
        let v0 = self.vel;
        let omega0 = k.sqrt();
        let t = dt_secs;

        let (x, v) = if (zeta - 1.0).abs() < 1e-6 {
            // Critically damped (ζ == 1.0)
            let e = (-omega0 * t).exp();
            let c1 = x0;
            let c2 = v0 + omega0 * x0;
            (e * (c1 + c2 * t), e * (v0 - omega0 * c2 * t))
        } else if zeta < 1.0 {
            // Underdamped (0 < ζ < 1.0)
            let alpha = zeta * omega0;
            let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
            let e = (-alpha * t).exp();
            let (s, c) = (omega_d * t).sin_cos();
            let a = x0;
            let b = (v0 + alpha * x0) / omega_d;
            let x = e * (a * c + b * s);
            let v = e * ((b * omega_d - a * alpha) * c - (a * omega_d + b * alpha) * s);
            (x, v)
        } else {
            // Overdamped (ζ > 1.0)
            let gamma = omega0 * (zeta * zeta - 1.0).sqrt();
            let r1 = -zeta * omega0 + gamma;
            let r2 = -zeta * omega0 - gamma;
            let denom = r1 - r2;
            let c1 = (v0 - r2 * x0) / denom;
            let c2 = x0 - c1;
            let e1 = (r1 * t).exp();
            let e2 = (r2 * t).exp();
            (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
        };

        if !x.is_finite() || !v.is_finite() {
            self.pos = self.target;
            self.vel = 0.0;
            return false;
        }

        self.pos = self.target + x;
        self.vel = v;

        if self.is_settled() {
            self.pos = self.target;
            self.vel = 0.0;
            false
        } else {
            true
        }
    }

    /// Langkah integrasi spring yang menghormati `reduced_motion()`, `anim_speed()`, dan `slowdown()`.
    /// Mengembalikan `true` selama masih bergerak, `false` saat sudah berhenti total di `target`.
    pub fn step(&mut self, dt_secs: f64) -> bool {
        if reduced_motion() {
            self.pos = self.target;
            self.vel = 0.0;
            return false;
        }
        if dt_secs <= 0.0 {
            return !self.is_settled();
        }
        let scale = (anim_speed() as f64) / (slowdown() * duration_scale());
        let dt_eff = (dt_secs.clamp(0.001, 0.05) * scale).clamp(0.0002, 0.15);
        self.step_raw(dt_eff)
    }
}

/// Atur aktif/nonaktif animasi secara runtime (dari menu Pengaturan).
pub fn set_animations_enabled(enabled: bool) {
    ANIMATIONS_ENABLED.store(enabled, Ordering::Relaxed);
}

/// Atur kecepatan animasi secara runtime (`0.25..=3.0`, dari menu Pengaturan).
pub fn set_anim_speed(speed: f32) {
    let clamped = (speed.clamp(0.25, 3.0) * 1000.0).round() as u32;
    ANIM_SPEED_MILLI.store(clamped, Ordering::Relaxed);
}

/// Pengali kecepatan animasi (default 1.0, rentang 0.25..=3.0; env `DAWNSHELL_ANIM_SPEED` prioritas).
pub fn anim_speed() -> f32 {
    if let Some(env) = env_anim_speed() {
        return env;
    }
    (ANIM_SPEED_MILLI.load(Ordering::Relaxed) as f32 / 1000.0).clamp(0.25, 3.0)
}

/// Cek apakah animasi harus dimatikan (mengikuti env override, pengaturan app, atau setting GTK).
pub fn reduced_motion() -> bool {
    if env_reduced_motion() || !ANIMATIONS_ENABLED.load(Ordering::Relaxed) {
        return true;
    }
    gtk::is_initialized() && gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations())
}

/// Kembalikan 0 ms jika reduced motion aktif, selain itu durasi diskalakan oleh `anim_speed()`,
/// `slowdown()`, dan `duration_scale()`.
pub fn dur(ms: u32) -> u32 {
    if reduced_motion() || ms == 0 {
        return 0;
    }
    let eff = (ms as f64) * slowdown() * duration_scale() / (anim_speed() as f64);
    eff.round().max(1.0) as u32
}

/// Evaluasi kurva cubic Bézier di x (0.0..=1.0), diadaptasi dari Monolith `draw::curve`.
pub fn cubic_bezier(c: [f32; 4], x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let at = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..20 {
        let mid = (lo + hi) * 0.5;
        if at(c[0], c[2], mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(c[1], c[3], (lo + hi) * 0.5)
}

/// Nilai yang bergerak halus ke target mengikuti kurva cubic Bézier (diadaptasi dari
/// Monolith `draw::Tween`). Jika target diubah di tengah jalan, bergerak lanjut dari posisi saat ini.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct Tween {
    from: f32,
    to: f32,
    started: Instant,
    secs: f32,
    curve: [f32; 4],
}

#[allow(dead_code)]
impl Tween {
    pub fn at(v: f32) -> Self {
        Self {
            from: v,
            to: v,
            started: Instant::now(),
            secs: 0.0,
            curve: CURVE_STANDARD,
        }
    }

    pub fn goal(&self) -> f32 {
        self.to
    }

    pub fn now(&self) -> f32 {
        self.now_at(Instant::now())
    }

    pub fn now_at(&self, when: Instant) -> f32 {
        if self.secs <= 0.0 {
            return self.to;
        }
        let t = when.saturating_duration_since(self.started).as_secs_f32() / self.secs;
        if t >= 1.0 {
            self.to
        } else {
            self.from + (self.to - self.from) * cubic_bezier(self.curve, t)
        }
    }

    pub fn moving(&self) -> bool {
        self.secs > 0.0
            && self.started.elapsed().as_secs_f32() < self.secs
            && (self.from - self.to).abs() > f32::EPSILON
    }

    pub fn go(&mut self, to: f32, ms: u32, curve: [f32; 4]) {
        if (to - self.to).abs() <= f32::EPSILON {
            return;
        }
        let secs = dur(ms) as f32 / 1000.0;
        *self = Self {
            from: self.now(),
            to,
            started: Instant::now(),
            secs,
            curve,
        };
    }
}

/// Jalankan animasi nilai yang tersinkron ke Wayland frame clock (VSync 60/120/240Hz)
/// lewat GTK4 `add_tick_callback`, otomatis berhenti saat selesai (0% CPU saat diam).
#[allow(dead_code)]
pub fn animate_value<W, F>(widget: &W, from: f32, to: f32, ms: u32, curve: [f32; 4], mut on_step: F)
where
    W: IsA<Widget>,
    F: FnMut(&W, f32) + 'static,
{
    let duration = dur(ms);
    if duration == 0 || (from - to).abs() <= f32::EPSILON {
        on_step(widget, to);
        return;
    }

    let mut tween = Tween::at(from);
    tween.go(to, ms, curve);
    on_step(widget, from);
    let step = RefCell::new(on_step);

    widget.add_tick_callback(move |w, _| {
        let mut f = step.borrow_mut();
        if tween.moving() {
            f(w, tween.now());
            glib::ControlFlow::Continue
        } else {
            f(w, tween.goal());
            glib::ControlFlow::Break
        }
    });
}

/// Toggle CSS class secara idempoten agar tidak memicu ulang transisi CSS GTK saat polling.
pub fn set_class(widget: &impl IsA<Widget>, class: &str, enabled: bool) {
    if enabled {
        if !widget.has_css_class(class) {
            widget.add_css_class(class);
        }
    } else if widget.has_css_class(class) {
        widget.remove_css_class(class);
    }
}

thread_local! {
    static FLASH_GEN: RefCell<HashMap<(usize, &'static str), u64>> = RefCell::new(HashMap::new());
}

/// Tambahkan CSS class sesaat (mis. highlight singkat), lalu hapus otomatis.
/// Menggunakan token generasi agar pemicuan beruntun memperpanjang durasi dengan rapi.
#[allow(dead_code)]
pub fn flash_class(widget: &impl IsA<Widget>, class: &'static str, ms: u32) {
    let duration = dur(ms);
    if duration == 0 {
        return;
    }
    let key = (widget.upcast_ref::<Widget>().as_ptr() as usize, class);
    let gen = FLASH_GEN.with(|m| {
        let mut m = m.borrow_mut();
        let next = m.get(&key).copied().unwrap_or(0).wrapping_add(1);
        m.insert(key, next);
        next
    });

    set_class(widget, class, true);
    let weak = widget.downgrade();
    glib::timeout_add_local_once(Duration::from_millis(duration as u64), move || {
        let is_latest = FLASH_GEN.with(|m| {
            let mut m = m.borrow_mut();
            if m.get(&key).copied() == Some(gen) {
                m.remove(&key);
                true
            } else {
                false
            }
        });
        if is_latest {
            if let Some(w) = weak.upgrade() {
                w.remove_css_class(class);
            }
        }
    });
}

/// Pelacak arah perpindahan workspace (diadaptasi dari Monolith `wsfx::Seen`).
/// Mengembalikan -1 (mundur), 1 (maju), atau 0 (load awal / tidak berubah).
#[allow(dead_code)]
#[derive(Default)]
pub struct WorkspaceSeen {
    last_id: Option<i32>,
}

#[allow(dead_code)]
impl WorkspaceSeen {
    pub fn step(&mut self, active_id: Option<i32>) -> i8 {
        let Some(id) = active_id else {
            return 0;
        };
        match self.last_id.replace(id) {
            Some(prev) if id > prev => 1,
            Some(prev) if id < prev => -1,
            _ => 0,
        }
    }
}

#[cfg(test)]
pub(crate) static TEST_GLOBAL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezier_endpoints_and_monotonic() {
        assert!((cubic_bezier(CURVE_STANDARD, 0.0) - 0.0).abs() < 0.001);
        assert!((cubic_bezier(CURVE_STANDARD, 1.0) - 1.0).abs() < 0.001);
        let a = cubic_bezier(CURVE_STANDARD, 0.25);
        let b = cubic_bezier(CURVE_STANDARD, 0.75);
        assert!(a < b && a > 0.25);
        // Semua kurva aktif tetap dalam rentang 0..=1 (tanpa overshoot/bounce)
        for c in [CURVE_STANDARD, CURVE_ENTER, CURVE_AWAY, CURVE_OUT_CUBIC] {
            for i in 0..=50 {
                let y = cubic_bezier(c, i as f32 / 50.0);
                assert!((-0.001..=1.001).contains(&y));
            }
        }
    }

    #[test]
    fn tween_retargets_and_settles() {
        let _guard = TEST_GLOBAL_LOCK.lock().unwrap();
        set_animations_enabled(true);
        set_anim_speed(1.0);
        set_slowdown(1.0);
        set_duration_scale(1.0);
        let mut tw = Tween::at(0.0);
        tw.go(10.0, 20, CURVE_STANDARD);
        assert!(tw.moving());
        std::thread::sleep(Duration::from_millis(30));
        assert!(!tw.moving());
        assert!((tw.now() - 10.0).abs() < 0.001);
    }

    #[test]
    fn m3_expressive_curves_spatial_vs_effects() {
        // Effects: ujung tepat 0..1 dan tanpa overshoot
        for c in [
            CURVE_M3_FAST_EFFECTS,
            CURVE_M3_DEFAULT_EFFECTS,
            CURVE_M3_SLOW_EFFECTS,
        ] {
            assert!((cubic_bezier(c, 0.0) - 0.0).abs() < 0.001);
            assert!((cubic_bezier(c, 1.0) - 1.0).abs() < 0.001);
            for i in 0..=40 {
                let y = cubic_bezier(c, i as f32 / 40.0);
                assert!((-0.001..=1.001).contains(&y));
            }
        }
        // Spatial: ujung tepat 0..1 dan memiliki spring overshoot halus (> 1.0) di tengah
        for c in [
            CURVE_M3_FAST_SPATIAL,
            CURVE_M3_DEFAULT_SPATIAL,
            CURVE_M3_SLOW_SPATIAL,
        ] {
            assert!((cubic_bezier(c, 0.0) - 0.0).abs() < 0.001);
            assert!((cubic_bezier(c, 1.0) - 1.0).abs() < 0.001);
            let peak = (0..=40)
                .map(|i| cubic_bezier(c, i as f32 / 40.0))
                .fold(0.0f32, f32::max);
            assert!(peak > 1.0, "spatial curve harus memiliki overshoot halus");
        }
    }

    #[test]
    fn workspace_seen_ignores_initial_load() {
        let mut seen = WorkspaceSeen::default();
        assert_eq!(seen.step(Some(2)), 0);
        assert_eq!(seen.step(Some(2)), 0);
        assert_eq!(seen.step(Some(3)), 1);
        assert_eq!(seen.step(Some(1)), -1);
    }

    #[test]
    fn spring_main_critically_damped_no_overshoot_and_settles() {
        let mut sp = Spring::at(0.0, SPRING_MAIN);
        sp.set_target(1.0);
        let dt = 1.0 / 60.0;
        let mut max_val = 0.0_f64;
        let mut frames = 0;
        while sp.step_raw(dt) {
            let v = sp.value();
            assert!(
                v >= -1e-9 && v <= 1.0 + 1e-6,
                "SPRING_MAIN tidak boleh overshoot: {v}"
            );
            max_val = max_val.max(v);
            frames += 1;
            assert!(frames < 120, "SPRING_MAIN harus berhenti < 2 detik");
        }
        assert!((sp.value() - 1.0).abs() <= f64::EPSILON);
        assert!(
            frames >= 15 && frames <= 40,
            "SPRING_MAIN settle di ~250-650ms (frames={frames})"
        );
    }

    #[test]
    fn spring_osd_underdamped_overshoots_and_settles() {
        let mut sp = Spring::at(0.0, SPRING_OSD);
        sp.set_target(1.0);
        let dt = 1.0 / 60.0;
        let mut peak = 0.0_f64;
        let mut frames = 0;
        while sp.step_raw(dt) {
            peak = peak.max(sp.value());
            frames += 1;
            assert!(frames < 120, "SPRING_OSD harus berhenti < 2 detik");
        }
        assert!(
            peak > 1.05 && peak < 1.15,
            "SPRING_OSD harus punya overshoot ~9.5% (peak={peak})"
        );
        assert!((sp.value() - 1.0).abs() <= f64::EPSILON);
    }

    #[test]
    fn spring_workspace_overdamped_no_overshoot_and_settles() {
        let mut sp = Spring::at(0.0, SPRING_WORKSPACE);
        sp.set_target(120.0);
        let dt = 1.0 / 60.0;
        let mut prev = -1.0_f64;
        let mut frames = 0;
        while sp.step_raw(dt) {
            let v = sp.value();
            assert!(v >= prev - 1e-9, "SPRING_WORKSPACE harus monoton naik");
            assert!(v <= 120.0 + 1e-6, "SPRING_WORKSPACE tidak boleh overshoot");
            prev = v;
            frames += 1;
            assert!(frames < 120, "SPRING_WORKSPACE harus berhenti < 2 detik");
        }
        assert!((sp.value() - 120.0).abs() <= f64::EPSILON);
    }

    #[test]
    fn spring_slowdown_and_reduced_motion() {
        let _guard = TEST_GLOBAL_LOCK.lock().unwrap();
        set_duration_scale(1.0);
        // Verifikasi clamping slowdown 1.0..=1.7
        set_slowdown(0.5);
        assert!((slowdown() - 1.0).abs() < 0.001);
        set_slowdown(2.5);
        assert!((slowdown() - 1.7).abs() < 0.001);

        // Slowdown 1.7 membuat frame settle lebih panjang dibanding 1.0
        set_animations_enabled(true);
        set_anim_speed(1.0);
        set_slowdown(1.0);
        let mut fast = Spring::at(0.0, SPRING_MAIN);
        fast.set_target(1.0);
        let mut f_fast = 0;
        while fast.step(1.0 / 60.0) {
            f_fast += 1;
        }

        set_slowdown(1.7);
        let mut slow = Spring::at(0.0, SPRING_MAIN);
        slow.set_target(1.0);
        let mut f_slow = 0;
        while slow.step(1.0 / 60.0) {
            f_slow += 1;
        }
        assert!(
            f_slow > f_fast,
            "slowdown 1.7 ({f_slow}) harus lebih lambat dari 1.0 ({f_fast})"
        );

        // Reduced motion langsung snap ke target di 1 panggilan
        set_animations_enabled(false);
        let mut rm = Spring::at(0.0, SPRING_MAIN);
        rm.set_target(1.0);
        assert!(!rm.step(1.0 / 60.0));
        assert!((rm.value() - 1.0).abs() <= f64::EPSILON);

        // Kembalikan default global agar tidak mengganggu test lain
        set_slowdown(1.0);
        set_animations_enabled(true);
    }

    #[test]
    fn preset_lengkap_ringan_mati_behavior() {
        use crate::settings::AnimationPreset;
        let _guard = TEST_GLOBAL_LOCK.lock().unwrap();

        apply_settings(AnimationPreset::Lengkap, 1.0, IrisOrigin::TopLeft, 1.0);
        assert!(!reduced_motion());
        assert!(!iris_enabled());
        assert_eq!(iris_origin(), IrisOrigin::TopLeft);
        assert!((duration_scale() - 1.0).abs() < 0.001);

        apply_settings(AnimationPreset::Ringan, 1.2, IrisOrigin::Center, 1.0);
        assert!(!reduced_motion());
        assert!(!iris_enabled());
        assert_eq!(iris_origin(), IrisOrigin::Center);
        assert!(duration_scale() < 0.8);
        assert!((slowdown() - 1.2).abs() < 0.01);

        apply_settings(AnimationPreset::Mati, 1.0, IrisOrigin::TopLeft, 1.0);
        assert!(reduced_motion());
        assert!(!iris_enabled());
        assert_eq!(dur(200), 0);

        // Kembalikan default
        apply_settings(AnimationPreset::Lengkap, 1.0, IrisOrigin::TopLeft, 1.0);
    }
}
