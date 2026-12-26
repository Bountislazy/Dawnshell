pub mod attached_shape;
pub mod backdrop_blur;
pub mod digit;
pub mod reveal;

use gtk::prelude::*;
use gtk::{glib, Widget};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Durasi standar (ms) selaras kurva critically-damped Orbital (`cubic-bezier(0.16, 1, 0.3, 1)`):
/// start responsif lalu meluncur panjang & halus hingga berhenti tanpa sentakan.
pub const ENTER_MS: u32 = 380;
pub const EXIT_MS: u32 = 280;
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

static ANIMATIONS_ENABLED: AtomicBool = AtomicBool::new(true);
static ANIM_SPEED_MILLI: AtomicU32 = AtomicU32::new(1000);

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
    gtk::is_initialized()
        && gtk::Settings::default().is_some_and(|s| !s.is_gtk_enable_animations())
}

/// Kembalikan 0 ms jika reduced motion aktif, selain itu durasi diskalakan oleh `anim_speed()`.
pub fn dur(ms: u32) -> u32 {
    if reduced_motion() || ms == 0 {
        return 0;
    }
    ((ms as f32) / anim_speed()).round().max(1.0) as u32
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
pub fn animate_value<W, F>(
    widget: &W,
    from: f32,
    to: f32,
    ms: u32,
    curve: [f32; 4],
    mut on_step: F,
) where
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
}
