use crate::motion;
use crate::theme;
use gtk::cairo;
use gtk::glib;
use gtk::prelude::*;
use gtk::{Align, Box, DrawingArea, Orientation};
use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Mutex, OnceLock,
};
use std::thread;

pub const VISUALIZER_STYLE_COUNT: u8 = 5;
const BANDS: usize = 28;
const SAMPLE_RATE: f32 = 22050.0;
const CHUNK_SAMPLES: usize = 512;

/// State audio spectrum global yang dipakai bersama oleh seluruh instance Visualizer.
/// Thread capture hanya berjalan saat minimal 1 widget Visualizer sedang hidup/terpasang.
struct SharedAudio {
    bands: Mutex<[f32; BANDS]>,
    energy: Mutex<f32>,
    active_clients: AtomicUsize,
    running: AtomicBool,
    live_signal: AtomicBool,
}

impl SharedAudio {
    fn new() -> Self {
        Self {
            bands: Mutex::new([0.0; BANDS]),
            energy: Mutex::new(0.0),
            active_clients: AtomicUsize::new(0),
            running: AtomicBool::new(false),
            live_signal: AtomicBool::new(false),
        }
    }
}

fn shared_audio() -> &'static Arc<SharedAudio> {
    static INSTANCE: OnceLock<Arc<SharedAudio>> = OnceLock::new();
    INSTANCE.get_or_init(|| Arc::new(SharedAudio::new()))
}

pub(crate) struct AudioLease;

impl AudioLease {
    pub(crate) fn acquire() -> Self {
        let audio = shared_audio();
        audio.active_clients.fetch_add(1, Ordering::SeqCst);
        if !audio.running.swap(true, Ordering::SeqCst) {
            let a = audio.clone();
            thread::spawn(move || capture_loop(a));
        }
        Self
    }
}

pub(crate) fn read_spectrum_snapshot() -> ([f32; BANDS], f32) {
    let audio = shared_audio();
    let bands = audio.bands.lock().map(|b| *b).unwrap_or([0.0; BANDS]);
    let energy = audio.energy.lock().map(|e| *e).unwrap_or(0.0);
    (bands, energy)
}

impl Drop for AudioLease {
    fn drop(&mut self) {
        let audio = shared_audio();
        audio.active_clients.fetch_sub(1, Ordering::SeqCst);
    }
}

fn spawn_monitor_stream() -> Option<Child> {
    // 1. Prioritas: `parecord` langsung ke `<default-sink>.monitor` (paling akurat untuk output speaker/headset)
    let sink_monitor = Command::new("pactl")
        .args(["get-default-sink"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| format!("{}.monitor", String::from_utf8_lossy(&o.stdout).trim()))
        .filter(|s| s != ".monitor");

    if let Some(dev) = sink_monitor {
        if let Ok(child) = Command::new("parecord")
            .args([
                "--raw",
                "--format=s16le",
                "--rate=22050",
                "--channels=1",
                "--latency-msec=20",
                "-d",
                &dev,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            return Some(child);
        }
    }

    // 2. Fallback: PipeWire native monitor (`pw-cat`)
    Command::new("pw-cat")
        .args([
            "--record",
            "--raw",
            "--format=s16",
            "--rate=22050",
            "--channels=1",
            "-P",
            "{ stream.capture.sink = true }",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// Thread background yang membaca PCM S16LE dan menghitung 28 pita frekuensi logaritmik (Goertzel/DFT)
/// dengan Auto Gain Control (AGC) + kurva logaritmik agar akurat di volume pelan maupun kencang.
fn capture_loop(audio: Arc<SharedAudio>) {
    let freqs: [f32; BANDS] = std::array::from_fn(|i| {
        let t = i as f32 / (BANDS - 1) as f32;
        48.0 * (9500.0_f32 / 48.0).powf(t)
    });
    let hann: Vec<f32> = (0..CHUNK_SAMPLES)
        .map(|n| 0.5 * (1.0 - (TAU as f32 * n as f32 / (CHUNK_SAMPLES - 1) as f32).cos()))
        .collect();
    let coeffs: [f32; BANDS] = std::array::from_fn(|b| {
        let k = freqs[b] * CHUNK_SAMPLES as f32 / SAMPLE_RATE;
        2.0 * (TAU as f32 * k / CHUNK_SAMPLES as f32).cos()
    });
    let tilts: [f32; BANDS] = std::array::from_fn(|b| {
        let t = b as f32 / (BANDS - 1) as f32;
        // Kompensasi slope pink-noise agar bass, vokal (mid), dan hi-hat (treble) seimbang
        0.78 + t.powf(1.35) * 3.1
    });

    while audio.active_clients.load(Ordering::SeqCst) > 0 {
        let Some(mut child) = spawn_monitor_stream() else {
            // Tidak ada stream audio aktif: tidur singkat lalu biarkan UI menampilkan idle wave halus
            thread::sleep(std::time::Duration::from_millis(800));
            continue;
        };
        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            thread::sleep(std::time::Duration::from_millis(800));
            continue;
        };

        let mut byte_buf = [0u8; CHUNK_SAMPLES * 2];
        let mut samples = [0.0_f32; CHUNK_SAMPLES];
        let mut raw_bands = [0.0_f32; BANDS];
        let mut smoothed = [0.0_f32; BANDS];
        let mut auto_gain = 10.0_f32; // Referensi puncak adaptif (AGC)
        let log_norm = (1.0_f32 + 5.5).ln();
        let mut settled_silent = false;

        while audio.active_clients.load(Ordering::SeqCst) > 0 {
            if stdout.read_exact(&mut byte_buf).is_err() {
                break;
            }
            let mut rms_acc = 0.0_f32;
            for i in 0..CHUNK_SAMPLES {
                let s = i16::from_le_bytes([byte_buf[i * 2], byte_buf[i * 2 + 1]]) as f32 / 32768.0;
                rms_acc += s * s;
                samples[i] = s * hann[i];
            }
            let rms = (rms_acc / CHUNK_SAMPLES as f32).sqrt();

            // Noise gate ringan agar sunyi total tidak memicu gerakan palsu
            let active = rms > 0.0025;
            if !active && settled_silent {
                continue;
            }
            let mut frame_peak = 0.0_f32;

            for b in 0..BANDS {
                if !active {
                    raw_bands[b] = 0.0;
                    continue;
                }
                let c = coeffs[b];
                let (mut s1, mut s2) = (0.0_f32, 0.0_f32);
                for &x in &samples {
                    let s0 = x + c * s1 - s2;
                    s2 = s1;
                    s1 = s0;
                }
                let power = (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt();
                let weighted = power * tilts[b];
                if weighted > frame_peak {
                    frame_peak = weighted;
                }
                raw_bands[b] = weighted;
            }

            // AGC: naik cepat saat lagu kencang, turun perlahan saat lagu pelan
            if active && frame_peak > 0.0 {
                let agc_rate = if frame_peak > auto_gain { 0.25 } else { 0.012 };
                auto_gain = (auto_gain + (frame_peak - auto_gain) * agc_rate).max(4.5);
            }

            // Normalisasi logaritmik agar rentang dinamis selalu hidup tanpa clipping datar
            let mut shaped = [0.0_f32; BANDS];
            for b in 0..BANDS {
                let ratio = (raw_bands[b] / auto_gain).clamp(0.0, 1.35);
                shaped[b] = ((1.0 + ratio * 5.5).ln() / log_norm).clamp(0.0, 1.0);
            }

            // Penghalusan spasial tipis [0.14, 0.72, 0.14] agar transisi antar bar musikal & rapi
            let mut max_band = 0.0_f32;
            for b in 0..BANDS {
                let left = if b > 0 { shaped[b - 1] } else { shaped[b] };
                let right = if b + 1 < BANDS { shaped[b + 1] } else { shaped[b] };
                let target = (left * 0.14 + shaped[b] * 0.72 + right * 0.14).clamp(0.0, 1.0);
                let rate = if target > smoothed[b] { 0.70 } else { 0.14 };
                smoothed[b] += (target - smoothed[b]) * rate;
                if smoothed[b] > max_band {
                    max_band = smoothed[b];
                }
            }

            let mut cur_e = 0.0_f32;
            if let Ok(mut dst) = audio.bands.lock() {
                if !active && max_band < 0.0005 {
                    smoothed = [0.0; BANDS];
                }
                *dst = smoothed;
            }
            if let Ok(mut e) = audio.energy.lock() {
                let target_e = if active {
                    ((rms / (auto_gain / 28.0).max(0.06))).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let r = if target_e > *e { 0.56 } else { 0.12 };
                *e += (target_e - *e) * r;
                if !active && *e < 0.0005 {
                    *e = 0.0;
                }
                cur_e = *e;
            }
            let has_live = active || max_band > 0.02 || cur_e > 0.015;
            audio.live_signal.store(has_live, Ordering::Relaxed);
            settled_silent = !active && max_band < 0.0005 && cur_e == 0.0;
        }

        let _ = child.kill();
        let _ = child.wait();
    }

    if let Ok(mut dst) = audio.bands.lock() {
        *dst = [0.0; BANDS];
    }
    if let Ok(mut e) = audio.energy.lock() {
        *e = 0.0;
    }
    audio.live_signal.store(false, Ordering::Relaxed);
    audio.running.store(false, Ordering::SeqCst);
}

struct VizState {
    style: u8,
    bars: [f64; BANDS],
    peaks: [f64; BANDS],
    peak_vel: [f64; BANDS],
    energy: f64,
    phase: f64,
    bass_pulse: f64,
    last_us: i64,
    idle_acc_us: i64,
    last_signal: bool,
}

impl VizState {
    fn new(style: u8) -> Self {
        Self {
            style: style % VISUALIZER_STYLE_COUNT,
            bars: [0.08; BANDS],
            peaks: [0.12; BANDS],
            peak_vel: [0.0; BANDS],
            energy: 0.0,
            phase: 0.0,
            bass_pulse: 0.0,
            last_us: 0,
            idle_acc_us: 0,
            last_signal: false,
        }
    }

    fn step(&mut self, dt: f64) -> bool {
        let audio = shared_audio();
        let raw = audio.bands.lock().map(|b| *b).unwrap_or([0.0; BANDS]);
        let raw_energy = audio.energy.lock().map(|e| *e as f64).unwrap_or(0.0);

        self.phase += dt * (1.8 + self.energy * 2.2);
        let has_signal = raw_energy > 0.015 || raw.iter().any(|&v| v > 0.02);

        for i in 0..BANDS {
            let t = i as f64 / (BANDS - 1) as f64;
            let live = raw[i] as f64;
            // Saat audio diam, hadirkan gelombang organik lembut agar widget selalu terasa hidup & fluid
            let idle = (0.14
                + 0.11 * (self.phase * 1.15 + t * 5.2).sin()
                + 0.06 * (self.phase * 0.72 - t * 9.4).cos()
                + 0.05 * (t * PI).sin())
            .clamp(0.05, 0.42);

            let target = if has_signal {
                (live * 0.94 + idle * 0.10).clamp(0.04, 1.0)
            } else {
                idle
            };

            let accel = if target > self.bars[i] { 18.0 } else { 7.5 };
            self.bars[i] += (target - self.bars[i]) * (accel * dt).min(1.0);

            if self.bars[i] >= self.peaks[i] {
                self.peaks[i] = self.bars[i];
                self.peak_vel[i] = 0.0;
            } else {
                self.peak_vel[i] += dt * 1.45;
                self.peaks[i] = (self.peaks[i] - self.peak_vel[i] * dt).max(self.bars[i]);
            }
        }

        let target_energy = if has_signal {
            raw_energy
        } else {
            0.16 + 0.08 * self.phase.sin().abs()
        };
        self.energy += (target_energy - self.energy) * (9.0 * dt).min(1.0);

        let bass = (self.bars[0] + self.bars[1] + self.bars[2] + self.bars[3]) * 0.25;
        let pulse_r = if bass > self.bass_pulse { 16.0 } else { 5.5 };
        self.bass_pulse += (bass - self.bass_pulse) * (pulse_r * dt).min(1.0);
        self.last_signal = has_signal;
        has_signal
    }
}

/// Membangun face Music Visualizer 5 gaya cantik (full 60/120 FPS VSync fluid):
/// - `0`: Aurora Bars (mirror pill bars + peak caps melayang)
/// - `1`: Liquid Wave (3 lapisan ribbon Bézier mengalir)
/// - `2`: Orbital Ring (spektrum radial 36 spokes + core berdenyut)
/// - `3`: Silk Horizon (gelombang simetris dengan pantulan halus)
/// - `4`: Prism Matrix (grid equalizer LED rounded)
pub fn build_visualizer_face(style: u8, width: Option<i32>, height: Option<i32>) -> Box {
    let style = style % VISUALIZER_STYLE_COUNT;
    let (def_w, def_h) = match style {
        2 => (240, 240), // Orbital Ring persegi
        4 => (300, 148), // Prism Matrix
        _ => (340, 138), // Aurora / Liquid Wave / Silk Horizon
    };
    let cw = width.unwrap_or(def_w).max(120);
    let ch = height.unwrap_or(def_h).max(64);

    let wrap = Box::builder()
        .orientation(Orientation::Vertical)
        .halign(Align::Fill)
        .valign(Align::Fill)
        .hexpand(true)
        .vexpand(true)
        .css_classes(["dw-visualizer"])
        .build();

    let area = DrawingArea::builder()
        .content_width(cw)
        .content_height(ch)
        .halign(Align::Fill)
        .valign(Align::Fill)
        .hexpand(true)
        .vexpand(true)
        .can_target(false)
        .build();

    let state = Rc::new(RefCell::new(VizState::new(style)));
    let _lease = Rc::new(AudioLease::acquire());

    {
        let st = state.clone();
        let lease_keep = _lease.clone();
        area.set_draw_func(move |_, cr, w, h| {
            let _ = &lease_keep;
            draw_visualizer(cr, w as f64, h as f64, &st.borrow());
        });
    }

    let st_tick = state.clone();
    let lease_tick = _lease;
    let was_reduced = Cell::new(false);
    area.add_tick_callback(move |w, fc| {
        let _ = &lease_tick;
        if !w.is_visible() || !w.is_mapped() {
            let mut st = st_tick.borrow_mut();
            st.last_us = 0;
            st.idle_acc_us = 0;
            return glib::ControlFlow::Continue;
        }
        if motion::reduced_motion() {
            let mut st = st_tick.borrow_mut();
            st.last_us = 0;
            st.idle_acc_us = 0;
            drop(st);
            if !was_reduced.replace(true) {
                w.queue_draw();
            }
            return glib::ControlFlow::Continue;
        }
        was_reduced.set(false);

        let now = fc.frame_time();
        let mut st = st_tick.borrow_mut();
        let frame_dt_us = if st.last_us == 0 {
            16_667
        } else {
            (now - st.last_us).clamp(1_000, 100_000)
        };
        st.last_us = now;

        // Saat audio aktif: penuh native VSync 60/120Hz.
        // Saat audio sunyi total: pacing gelombang ambient ~20 FPS (hemat CPU/GPU ~70%).
        let live_now = shared_audio().live_signal.load(Ordering::Relaxed);
        let dt = if live_now || st.last_signal {
            st.idle_acc_us = 0;
            (frame_dt_us as f64 / 1_000_000.0).clamp(0.001, 0.05)
        } else {
            st.idle_acc_us += frame_dt_us;
            if st.idle_acc_us < 50_000 {
                return glib::ControlFlow::Continue;
            }
            let acc = st.idle_acc_us;
            st.idle_acc_us = 0;
            (acc as f64 / 1_000_000.0).clamp(0.001, 0.08)
        };

        let _ = st.step(dt);
        drop(st);
        w.queue_draw();
        glib::ControlFlow::Continue
    });

    wrap.append(&area);
    wrap
}

fn draw_visualizer(cr: &cairo::Context, w: f64, h: f64, st: &VizState) {
    if w <= 8.0 || h <= 8.0 {
        return;
    }
    let pal = theme::current_palette();
    let acc = parse_rgb(pal.accent);
    let mauve = parse_rgb(pal.mauve);
    let teal = parse_rgb(pal.teal);
    let blue = parse_rgb(pal.blue);
    let bg = parse_rgb(pal.bg);
    let tx = parse_rgb(pal.text);

    match st.style {
        0 => draw_aurora_bars(cr, w, h, st, acc, mauve, teal),
        1 => draw_liquid_wave(cr, w, h, st, acc, mauve, teal),
        2 => draw_orbital_ring(cr, w, h, st, bg, acc, mauve, teal, tx),
        3 => draw_silk_horizon(cr, w, h, st, acc, mauve, teal),
        _ => draw_prism_matrix(cr, w, h, st, acc, blue, mauve, teal),
    }
}

/// Gaya 0: Aurora Bars — 28 batang pill simetris dengan gradasi lembut & peak-hold caps
fn draw_aurora_bars(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    st: &VizState,
    acc: (f64, f64, f64),
    mauve: (f64, f64, f64),
    teal: (f64, f64, f64),
) {
    let pad_x = 12.0;
    let cy = h * 0.5;
    let max_half = (h - 22.0) * 0.5;
    let usable_w = w - pad_x * 2.0;
    let step = usable_w / BANDS as f64;
    let bw = (step * 0.62).clamp(3.0, 9.0);

    for i in 0..BANDS {
        let t = i as f64 / (BANDS - 1) as f64;
        // Susun frekuensi simetris: bass kuat di tengah, treble mengalir ke pinggir
        let sym_idx = (((t - 0.5).abs() * 2.0) * (BANDS - 1) as f64).round() as usize;
        let val = st.bars[sym_idx.min(BANDS - 1)];
        let peak = st.peaks[sym_idx.min(BANDS - 1)];
        let half_h = (val * max_half).max(3.5);
        let x = pad_x + i as f64 * step + (step - bw) * 0.5;

        let c = blend3(teal, acc, mauve, t);

        // Glow ambient lembut di belakang bar
        rounded_rect(cr, x - 2.0, cy - half_h - 2.0, bw + 4.0, (half_h + 2.0) * 2.0, bw);
        cr.set_source_rgba(c.0, c.1, c.2, 0.16 * (0.4 + val));
        let _ = cr.fill();

        // Bar utama bergradasi vertikal
        let grad = cairo::LinearGradient::new(0.0, cy - half_h, 0.0, cy + half_h);
        grad.add_color_stop_rgba(0.0, c.0, c.1, c.2, 0.96);
        grad.add_color_stop_rgba(0.5, acc.0, acc.1, acc.2, 0.88);
        grad.add_color_stop_rgba(1.0, c.0, c.1, c.2, 0.96);
        rounded_rect(cr, x, cy - half_h, bw, half_h * 2.0, bw * 0.5);
        let _ = cr.set_source(&grad);
        let _ = cr.fill();

        // Peak-hold cap melayang di atas & bawah
        let py = (peak * max_half + 4.0).min(max_half + 6.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.52 * peak.clamp(0.2, 1.0));
        rounded_rect(cr, x, cy - py - 2.0, bw, 3.0, 1.5);
        let _ = cr.fill();
        rounded_rect(cr, x, cy + py - 1.0, bw, 3.0, 1.5);
        let _ = cr.fill();
    }
}

/// Gaya 1: Liquid Wave — 3 lapisan ribbon Bézier fluida transparan
fn draw_liquid_wave(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    st: &VizState,
    acc: (f64, f64, f64),
    mauve: (f64, f64, f64),
    teal: (f64, f64, f64),
) {
    let layers = [
        (mauve, 0.34, 0.85, 0.0, 0.92),
        (teal, 0.42, 1.15, 1.8, 0.84),
        (acc, 0.56, 1.45, 3.2, 1.0),
    ];

    for (col, alpha, freq, offset, amp_scale) in layers {
        let base_y = h * 0.62;
        let pts = 32usize;
        let mut xs = [0.0_f64; 33];
        let mut ys = [0.0_f64; 33];
        for i in 0..=pts {
            let t = i as f64 / pts as f64;
            let env = (t * PI).sin().powf(0.75);
            let b_idx = ((t * (BANDS - 1) as f64).round() as usize).min(BANDS - 1);
            let energy = st.bars[b_idx];
            let wave = (t * TAU * freq + st.phase * 1.3 + offset).sin();
            let amp = (energy * 0.72 + 0.14) * amp_scale * (h * 0.46) * env;
            xs[i] = t * w;
            ys[i] = base_y - amp * (0.62 + 0.38 * wave);
        }

        // Fill ribbon lembut ke bawah
        cr.new_path();
        cr.move_to(0.0, h * 0.88);
        cr.line_to(xs[0], ys[0]);
        for i in 1..=pts {
            let mx = (xs[i - 1] + xs[i]) * 0.5;
            cr.curve_to(mx, ys[i - 1], mx, ys[i], xs[i], ys[i]);
        }
        cr.line_to(w, h * 0.88);
        cr.close_path();

        let grad = cairo::LinearGradient::new(0.0, h * 0.12, 0.0, h * 0.90);
        grad.add_color_stop_rgba(0.0, col.0, col.1, col.2, alpha);
        grad.add_color_stop_rgba(1.0, col.0, col.1, col.2, 0.03);
        let _ = cr.set_source(&grad);
        let _ = cr.fill();

        // Garis puncak bercahaya halus
        cr.new_path();
        cr.move_to(xs[0], ys[0]);
        for i in 1..=pts {
            let mx = (xs[i - 1] + xs[i]) * 0.5;
            cr.curve_to(mx, ys[i - 1], mx, ys[i], xs[i], ys[i]);
        }
        cr.set_source_rgba(col.0, col.1, col.2, (alpha + 0.35).min(0.95));
        cr.set_line_width(2.2);
        cr.set_line_cap(cairo::LineCap::Round);
        let _ = cr.stroke();
    }
}

/// Gaya 2: Orbital Ring — spektrum radial 36 spokes + core berdenyut mengikuti bass
#[allow(clippy::too_many_arguments)]
fn draw_orbital_ring(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    st: &VizState,
    bg: (f64, f64, f64),
    acc: (f64, f64, f64),
    mauve: (f64, f64, f64),
    teal: (f64, f64, f64),
    tx: (f64, f64, f64),
) {
    let cx = w * 0.5;
    let cy = h * 0.5;
    let min_dim = w.min(h);
    let base_r = min_dim * 0.25 + st.bass_pulse * 7.0;
    let max_len = min_dim * 0.21;

    // Halo cahaya luar bernapas mengikuti bass
    let halo = cairo::RadialGradient::new(cx, cy, base_r * 0.4, cx, cy, base_r + max_len * 0.95);
    halo.add_color_stop_rgba(0.0, acc.0, acc.1, acc.2, 0.26 * (0.5 + st.bass_pulse));
    halo.add_color_stop_rgba(0.55, mauve.0, mauve.1, mauve.2, 0.10 * (0.4 + st.energy));
    halo.add_color_stop_rgba(1.0, acc.0, acc.1, acc.2, 0.0);
    let _ = cr.set_source(&halo);
    cr.arc(cx, cy, base_r + max_len * 0.95, 0.0, TAU);
    let _ = cr.fill();

    // 36 spoke radial simetris berputar perlahan
    let spokes = 36usize;
    let rot = st.phase * 0.22;
    cr.set_line_cap(cairo::LineCap::Round);
    for i in 0..spokes {
        let t = i as f64 / spokes as f64;
        let ang = rot + t * TAU - FRAC_PI_2;
        let sym = (((t - 0.5).abs() * 2.0) * (BANDS - 1) as f64).round() as usize;
        let val = st.bars[sym.min(BANDS - 1)];
        let len = (val * max_len + 4.0).max(4.0);
        let c = blend3(teal, acc, mauve, t);

        let x0 = cx + base_r * ang.cos();
        let y0 = cy + base_r * ang.sin();
        let x1 = cx + (base_r + len) * ang.cos();
        let y1 = cy + (base_r + len) * ang.sin();

        cr.set_source_rgba(c.0, c.1, c.2, 0.22);
        cr.set_line_width(7.0);
        cr.move_to(x0, y0);
        cr.line_to(x1, y1);
        let _ = cr.stroke();

        cr.set_source_rgba(c.0, c.1, c.2, 0.95);
        cr.set_line_width(3.4);
        cr.move_to(x0, y0);
        cr.line_to(x1, y1);
        let _ = cr.stroke();
    }

    // Core pusat flat tonal
    cr.set_source_rgba(bg.0, bg.1, bg.2, 0.86);
    cr.arc(cx, cy, base_r - 4.0, 0.0, TAU);
    let _ = cr.fill();

    // Cincin aksen tipis
    cr.set_source_rgba(acc.0, acc.1, acc.2, 0.55 + 0.35 * st.bass_pulse);
    cr.set_line_width(1.8);
    cr.arc(cx, cy, base_r - 4.0, 0.0, TAU);
    let _ = cr.stroke();

    // Titik energi pusat
    cr.set_source_rgba(tx.0, tx.1, tx.2, 0.85);
    cr.arc(cx, cy, 4.5 + st.bass_pulse * 4.5, 0.0, TAU);
    let _ = cr.fill();
}

/// Gaya 3: Silk Horizon — gelombang simetris penuh dengan pantulan halus
fn draw_silk_horizon(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    st: &VizState,
    acc: (f64, f64, f64),
    mauve: (f64, f64, f64),
    teal: (f64, f64, f64),
) {
    let cy = h * 0.5;
    let max_h = (h - 24.0) * 0.48;
    let pts = 34usize;
    let mut xs = [0.0_f64; 35];
    let mut offs = [0.0_f64; 35];

    for i in 0..=pts {
        let t = i as f64 / pts as f64;
        let sym = (((t - 0.5).abs() * 2.0) * (BANDS - 1) as f64).round() as usize;
        let val = st.bars[sym.min(BANDS - 1)];
        let env = (t * PI).sin().powf(0.55);
        let ripple = 0.82 + 0.18 * (t * 14.0 + st.phase * 2.0).sin();
        xs[i] = t * w;
        offs[i] = (val * max_h * ripple * env).max(2.5);
    }

    // Bentuk simetris penuh
    cr.new_path();
    cr.move_to(xs[0], cy - offs[0]);
    for i in 1..=pts {
        let mx = (xs[i - 1] + xs[i]) * 0.5;
        cr.curve_to(mx, cy - offs[i - 1], mx, cy - offs[i], xs[i], cy - offs[i]);
    }
    for i in (0..=pts).rev() {
        if i == pts {
            cr.line_to(xs[i], cy + offs[i] * 0.72);
        } else {
            let mx = (xs[i + 1] + xs[i]) * 0.5;
            cr.curve_to(
                mx,
                cy + offs[i + 1] * 0.72,
                mx,
                cy + offs[i] * 0.72,
                xs[i],
                cy + offs[i] * 0.72,
            );
        }
    }
    cr.close_path();

    let grad = cairo::LinearGradient::new(0.0, 0.0, w, 0.0);
    grad.add_color_stop_rgba(0.0, teal.0, teal.1, teal.2, 0.45);
    grad.add_color_stop_rgba(0.5, acc.0, acc.1, acc.2, 0.88);
    grad.add_color_stop_rgba(1.0, mauve.0, mauve.1, mauve.2, 0.45);
    let _ = cr.set_source(&grad);
    let _ = cr.fill();

    // Garis horizon tengah berkilau tipis
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.36);
    cr.set_line_width(1.2);
    cr.move_to(10.0, cy);
    cr.line_to(w - 10.0, cy);
    let _ = cr.stroke();
}

/// Gaya 4: Prism Matrix — grid equalizer LED rounded 16x10
#[allow(clippy::too_many_arguments)]
fn draw_prism_matrix(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    st: &VizState,
    acc: (f64, f64, f64),
    blue: (f64, f64, f64),
    mauve: (f64, f64, f64),
    teal: (f64, f64, f64),
) {
    let cols = 16usize;
    let rows = 10usize;
    let pad = 10.0;
    let gap = 4.0;
    let cw = (w - pad * 2.0 - gap * (cols - 1) as f64) / cols as f64;
    let rh = (h - pad * 2.0 - gap * (rows - 1) as f64) / rows as f64;

    for col in 0..cols {
        let t = col as f64 / (cols - 1) as f64;
        let idx = ((t * (BANDS - 1) as f64).round() as usize).min(BANDS - 1);
        let lit = (st.bars[idx] * rows as f64).ceil() as usize;
        let peak_row = ((st.peaks[idx] * (rows - 1) as f64).round() as usize).min(rows - 1);
        let x = pad + col as f64 * (cw + gap);

        for row in 0..rows {
            let y = h - pad - (row + 1) as f64 * rh - row as f64 * gap;
            let rt = row as f64 / (rows - 1) as f64;
            let c = if rt < 0.45 {
                teal
            } else if rt < 0.78 {
                blend3(acc, blue, mauve, (rt - 0.45) / 0.33)
            } else {
                mauve
            };

            rounded_rect(cr, x, y, cw, rh, 3.0);
            if row < lit {
                cr.set_source_rgba(c.0, c.1, c.2, 0.90);
                let _ = cr.fill();
            } else if row == peak_row && st.peaks[idx] > 0.14 {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.62);
                let _ = cr.fill();
            } else {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.06);
                let _ = cr.fill();
            }
        }
    }
}

#[inline]
fn blend3(
    a: (f64, f64, f64),
    b: (f64, f64, f64),
    c: (f64, f64, f64),
    t: f64,
) -> (f64, f64, f64) {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        let u = t * 2.0;
        (
            a.0 + (b.0 - a.0) * u,
            a.1 + (b.1 - a.1) * u,
            a.2 + (b.2 - a.2) * u,
        )
    } else {
        let u = (t - 0.5) * 2.0;
        (
            b.0 + (c.0 - b.0) * u,
            b.1 + (c.1 - b.1) * u,
            b.2 + (c.2 - b.2) * u,
        )
    }
}

fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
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
        return (0.53, 0.75, 0.82);
    }
    let byte = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(160) as f64 / 255.0;
    (byte(0), byte(2), byte(4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend3_interpolates_endpoints() {
        let a = (0.0, 0.0, 0.0);
        let b = (0.5, 0.5, 0.5);
        let c = (1.0, 1.0, 1.0);
        assert_eq!(blend3(a, b, c, 0.0), a);
        assert_eq!(blend3(a, b, c, 0.5), b);
        assert_eq!(blend3(a, b, c, 1.0), c);
    }
}
