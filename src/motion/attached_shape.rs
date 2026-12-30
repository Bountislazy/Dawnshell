use gtk::cairo;
use gtk::prelude::*;
use gtk::{Align, DrawingArea};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::f64::consts::{FRAC_PI_2, PI};
use std::rc::Rc;

/// Radius sudut keluar (concave ear) agar lengkungan terlihat jelas dan tegas.
pub const EAR_RADIUS: f64 = 18.0;
/// Radius sudut rounded ke dalam (convex) untuk sudut bebas kartu.
pub const CARD_RADIUS: f64 = 14.0;
/// Padding konten di dalam kartu popup.
pub const CARD_PADDING: i32 = 12;

/// Durasi standar efek Circular Iris Reveal (ms) sesuai Hakuspace `niri-animation.kdl`.
pub const IRIS_DURATION_MS: f64 = 200.0;
/// Lebar feather tepi lingkaran dalam unit ternormalisasi tinggi kartu (Hakuspace `feather = 0.03`).
pub const IRIS_FEATHER: f64 = 0.03;

/// Titik asal lingkaran Iris Reveal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IrisOrigin {
    /// Radius membesar dari pojok kanan atas kartu (tidak bentrok dengan hot corner kiri atas).
    #[default]
    TopRight,
    /// Radius membesar dari pojok kiri atas kartu (Hakuspace `OpenTopLeftCorner`).
    TopLeft,
    /// Radius membesar dari titik tengah kartu (`OpenCenterCircular`).
    Center,
}

impl IrisOrigin {
    pub fn label(self) -> &'static str {
        match self {
            Self::TopRight => "Pojok Kanan Atas",
            Self::TopLeft => "Pojok Kiri Atas",
            Self::Center => "Tengah",
        }
    }
}

/// Kurva `ease-out-quad`: `1 - (1 - t)^2` (identik dengan Hakuspace `curve "ease-out-quad"`).
pub fn ease_out_quad(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    1.0 - inv * inv
}

/// Geometri Iris Reveal siap render untuk satu frame.
#[derive(Debug, Clone, Copy)]
pub struct IrisMetrics {
    pub cx: f64,
    pub cy: f64,
    pub radius: f64,
    pub inner_radius: f64,
    /// Faktor alpha global fade-in/out (`smoothstep(0.0, 0.2, reveal)`).
    pub fade_alpha: f64,
    /// True bila lingkaran sudah terbuka penuh (fast-path tanpa clip/mask).
    pub full: bool,
    /// True bila tertutup penuh (skip render).
    pub hidden: bool,
}

/// Hitung geometri Iris Reveal pada kotak `(bx, by, bw, bh)` untuk progres `reveal` (`0.0..=1.0`).
pub fn compute_iris_metrics(
    bx: f64,
    by: f64,
    bw: f64,
    bh: f64,
    reveal: f64,
    origin: IrisOrigin,
) -> IrisMetrics {
    let r = reveal.clamp(0.0, 1.0);
    let w = bw.max(1.0);
    let h = bh.max(1.0);
    let (cx, cy, max_radius) = match origin {
        IrisOrigin::TopRight => (bx + w, by, w.hypot(h)),
        IrisOrigin::TopLeft => (bx, by, w.hypot(h)),
        IrisOrigin::Center => (bx + w * 0.5, by + h * 0.5, (w * 0.5).hypot(h * 0.5)),
    };
    let feather_px = (IRIS_FEATHER * h).max(1.0);
    let radius = (max_radius + feather_px) * r;
    let inner_radius = (radius - feather_px).max(0.0);
    let fade_alpha = smoothstep(0.0, 0.2, r);
    IrisMetrics {
        cx,
        cy,
        radius,
        inner_radius,
        fade_alpha,
        full: r >= 0.999,
        hidden: r <= 0.001,
    }
}

/// 5 titik henti Hermite smoothstep pada rentang feather `[0..=1]` untuk gradien radial
/// (setara GLSL `smoothstep(current_radius, current_radius - feather, dist)`).
pub const IRIS_FEATHER_STOPS: [(f64, f64); 5] = [
    (0.00, 1.00000),
    (0.25, 0.84375),
    (0.50, 0.50000),
    (0.75, 0.15625),
    (1.00, 0.00000),
];

/// Animator Circular Iris Reveal berbasis `FrameClock` (`200ms`, `ease-out-quad`).
/// - Open: `reveal` naik `0 -> 1` mengikuti `ease_out_quad(t)`.
/// - Close: `reveal` turun `1 -> 0` mengikuti `1 - ease_out_quad(t)` (radius menyusut).
/// - Retargeting mid-flight mulus tanpa lonjakan (inversi analitik dari posisi `reveal` aktual).
#[derive(Debug, Clone, Copy)]
pub struct IrisAnimator {
    opening: bool,
    t: f64,
    reveal: f64,
    active: bool,
}

impl Default for IrisAnimator {
    fn default() -> Self {
        Self {
            opening: false,
            t: 0.0,
            reveal: 0.0,
            active: false,
        }
    }
}

impl IrisAnimator {
    pub fn reveal(&self) -> f64 {
        self.reveal
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn snap(&mut self, reveal: f64) {
        let r = reveal.clamp(0.0, 1.0);
        self.reveal = r;
        self.opening = r >= 0.5;
        self.t = 1.0;
        self.active = false;
    }

    pub fn start_open(&mut self) {
        if crate::motion::reduced_motion() || !crate::motion::iris_enabled() {
            self.snap(1.0);
            return;
        }
        let r0 = self.reveal.clamp(0.0, 1.0);
        self.opening = true;
        // Inversi `r = 1 - (1 - t)^2` => `t = 1 - sqrt(1 - r)`
        self.t = (1.0 - (1.0 - r0).max(0.0).sqrt()).clamp(0.0, 1.0);
        self.active = self.t < 1.0;
    }

    pub fn start_close(&mut self) {
        if crate::motion::reduced_motion() || !crate::motion::iris_enabled() {
            self.snap(0.0);
            return;
        }
        let r0 = self.reveal.clamp(0.0, 1.0);
        self.opening = false;
        // Inversi `r = (1 - t)^2` => `t = 1 - sqrt(r)`
        self.t = (1.0 - r0.max(0.0).sqrt()).clamp(0.0, 1.0);
        self.active = self.t < 1.0;
    }

    /// Langkah waktu berbasis `FrameClock` (`dt_secs`), mengembalikan `true` selama masih berjalan.
    pub fn step(&mut self, dt_secs: f64) -> bool {
        if !self.active {
            return false;
        }
        if crate::motion::reduced_motion() || !crate::motion::iris_enabled() {
            let target = if self.opening { 1.0 } else { 0.0 };
            self.snap(target);
            return false;
        }
        let dur_secs = (IRIS_DURATION_MS / 1000.0)
            * crate::motion::slowdown()
            * crate::motion::duration_scale()
            / (crate::motion::anim_speed() as f64);
        let eff_dur = dur_secs.max(0.02);
        if dt_secs > 0.0 {
            self.t = (self.t + dt_secs / eff_dur).clamp(0.0, 1.0);
        }
        let p = ease_out_quad(self.t);
        self.reveal = if self.opening { p } else { (1.0 - p).clamp(0.0, 1.0) };
        if self.t >= 1.0 {
            self.reveal = if self.opening { 1.0 } else { 0.0 };
            self.active = false;
            false
        } else {
            true
        }
    }
}

/// Posisi tepi layar/bar tempat elemen menempel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachEdge {
    Top,
    Bottom,
}

/// Posisi horizontal popup terhadap layar, dideteksi otomatis dari posisi widget pemicu di bar.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockSide {
    /// Menempel tepi kiri layar (rounded keluar di sisi kanan-bar & tepi kiri layar).
    Left,
    /// Di tengah bar/layar (rounded keluar di kedua sisi tepi, rounded kedalam di kedua sudut luar).
    Center,
    /// Menempel tepi kanan layar (rounded keluar di sisi kiri-bar & tepi kanan layar).
    Right,
}

/// Hasil kalkulasi posisi otomatis popup berdasarkan posisi widget pemicu di bar.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoPlacement {
    pub side: DockSide,
    /// Margin kiri (hanya dipakai saat `DockSide::Center`).
    pub left_margin: i32,
}

/// Tentukan `DockSide` & margin secara otomatis dari posisi widget pemicu (`trigger_x`, `trigger_w`)
/// di dalam bar selebar `bar_w` untuk kartu popup selebar `card_w`.
#[allow(dead_code)]
pub fn compute_placement(trigger_x: f32, trigger_w: f32, bar_w: f32, card_w: f32) -> AutoPlacement {
    if bar_w <= 1.0 {
        return AutoPlacement {
            side: DockSide::Right,
            left_margin: 0,
        };
    }

    let edge_snap = 72.0_f32;
    let trigger_right = trigger_x + trigger_w;
    let center = trigger_x + trigger_w * 0.5;
    let ear = EAR_RADIUS as f32;

    if (bar_w - trigger_right) <= edge_snap || center >= bar_w - (card_w * 0.5) {
        AutoPlacement {
            side: DockSide::Right,
            left_margin: 0,
        }
    } else if trigger_x <= edge_snap || center <= card_w * 0.5 {
        AutoPlacement {
            side: DockSide::Left,
            left_margin: 0,
        }
    } else {
        let total_w = card_w + 2.0 * ear;
        let max_left = (bar_w - total_w).max(0.0);
        let left = (center - total_w * 0.5).clamp(0.0, max_left).round() as i32;
        AutoPlacement {
            side: DockSide::Center,
            left_margin: left,
        }
    }
}

/// Margin konten `(start, end, top, bottom)` agar isi selalu pas di dalam kartu
/// tanpa bertabrakan dengan telinga (concave ear).
#[allow(dead_code)]
pub fn content_margins(edge: AttachEdge, side: DockSide) -> (i32, i32, i32, i32) {
    content_margins_with(edge, side, EAR_RADIUS as i32, CARD_PADDING)
}

pub fn content_margins_with(
    edge: AttachEdge,
    side: DockSide,
    ear: i32,
    pad: i32,
) -> (i32, i32, i32, i32) {
    let (start, end) = match side {
        DockSide::Right => (ear + pad, pad),
        DockSide::Left => (pad, ear + pad),
        DockSide::Center => (ear + pad, ear + pad),
    };

    let (top, bottom) = match (edge, side) {
        (AttachEdge::Top, DockSide::Left | DockSide::Right) => (pad, ear + pad),
        (AttachEdge::Bottom, DockSide::Left | DockSide::Right) => (ear + pad, pad),
        (_, DockSide::Center) => (pad, pad),
    };

    (start, end, top, bottom)
}

/// Smoothstep Hermite 0..1 untuk transisi radius telinga & sudut tanpa patah.
pub fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    if (edge1 - edge0).abs() <= f64::EPSILON {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Lapisan latar vector Cairo untuk popup & dock menempel tepi: menggambar kartu + rounded kedalam
/// + rounded keluar (concave fillet) dalam satu path utuh tanpa garis sambungan internal.
#[derive(Clone)]
pub struct AttachedShape {
    pub area: DrawingArea,
    edge: Rc<Cell<AttachEdge>>,
    side: Rc<Cell<DockSide>>,
    ear_r: f64,
    ear_scale: Rc<Cell<f64>>,
}

impl AttachedShape {
    #[allow(dead_code)]
    pub fn new(edge: AttachEdge, initial_side: DockSide) -> Self {
        Self::with_radii(edge, initial_side, EAR_RADIUS, CARD_RADIUS)
    }

    pub fn with_radii(
        initial_edge: AttachEdge,
        initial_side: DockSide,
        ear_r: f64,
        card_r: f64,
    ) -> Self {
        let edge = Rc::new(Cell::new(initial_edge));
        let side = Rc::new(Cell::new(initial_side));
        let ear_scale = Rc::new(Cell::new(1.0_f64));
        let area = DrawingArea::new();
        area.set_can_target(false);
        area.set_hexpand(true);
        area.set_vexpand(true);
        area.set_halign(Align::Fill);
        area.set_valign(Align::Fill);
        area.add_css_class("popup-shape");

        let edge_draw = edge.clone();
        let side_draw = side.clone();
        let scale_draw = ear_scale.clone();
        area.set_draw_func(move |_, cr, width, height| {
            draw_shape(
                cr,
                width as f64,
                height as f64,
                edge_draw.get(),
                side_draw.get(),
                ear_r * scale_draw.get().clamp(0.0, 1.0),
                card_r,
            );
        });

        // Gambar ulang otomatis setiap kali tema warna diganti
        let weak_area = area.downgrade();
        crate::theme::on_change(move || {
            if let Some(a) = weak_area.upgrade() {
                a.queue_draw();
            }
        });

        Self {
            area,
            edge,
            side,
            ear_r,
            ear_scale,
        }
    }

    #[allow(dead_code)]
    pub fn set_ear_scale(&self, scale: f64) {
        let clamped = scale.clamp(0.0, 1.0);
        if (self.ear_scale.get() - clamped).abs() > 0.002 {
            self.ear_scale.set(clamped);
            self.area.queue_draw();
        }
    }

    #[allow(dead_code)]
    pub fn set_edge(&self, edge: AttachEdge) {
        if self.edge.replace(edge) != edge {
            self.area.queue_draw();
        }
    }

    #[allow(dead_code)]
    pub fn set_side(&self, side: DockSide) {
        if self.side.get() != side {
            self.side.set(side);
            self.area.queue_draw();
        }
    }

    #[allow(dead_code)]
    pub fn content_margins(&self) -> (i32, i32, i32, i32) {
        content_margins_with(
            self.edge.get(),
            self.side.get(),
            self.ear_r as i32,
            CARD_PADDING,
        )
    }
}

fn theme_rgb() -> ((f64, f64, f64), (f64, f64, f64)) {
    let pal = crate::theme::current_palette();
    (pal.bg_rgb(), pal.border_rgb())
}

fn draw_shape(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    edge: AttachEdge,
    side: DockSide,
    ear_r: f64,
    card_r: f64,
) {
    if w < 4.0 || h < 4.0 {
        return;
    }

    // Pastikan seluruh area di luar path benar-benar transparan
    let _ = cr.save();
    cr.set_operator(cairo::Operator::Clear);
    let _ = cr.paint();
    let _ = cr.restore();

    let ear = ear_r.min(w * 0.30).min(h * 0.35);
    let cr_r = card_r.min((w - ear) * 0.35).min((h - ear) * 0.45).max(2.0);

    let _ = cr.save();
    cr.set_operator(cairo::Operator::Over);

    // Simetri cermin Cairo untuk ke-6 kombinasi posisi (Top/Bottom x Left/Center/Right)
    match (edge, side) {
        (AttachEdge::Top, DockSide::Right) => {}
        (AttachEdge::Top, DockSide::Left) => {
            cr.translate(w, 0.0);
            cr.scale(-1.0, 1.0);
        }
        (AttachEdge::Bottom, DockSide::Right) => {
            cr.translate(0.0, h);
            cr.scale(1.0, -1.0);
        }
        (AttachEdge::Bottom, DockSide::Left) => {
            cr.translate(w, h);
            cr.scale(-1.0, -1.0);
        }
        (AttachEdge::Top, DockSide::Center) => {}
        (AttachEdge::Bottom, DockSide::Center) => {
            cr.translate(0.0, h);
            cr.scale(1.0, -1.0);
        }
    }

    match side {
        DockSide::Right | DockSide::Left => draw_corner_docked(cr, w, h, ear, cr_r),
        DockSide::Center => draw_center_docked(cr, w, h, ear, cr_r),
    }

    let _ = cr.restore();
}

/// Gambar kartu popout dinamis yang menempel ke bar dan bisa me-morph posisi/ukuran
/// secara mulus (adaptasi liquid blob & dynamic corner-fill Caelestia dalam Cairo murni):
/// - `bx, bw, bh`: kotak bodi kartu (tidak termasuk telinga concave luar)
/// - `stage_h`: tinggi total canvas (dipakai untuk pencerminan `AttachEdge::Bottom`)
/// - `ear_left`, `ear_right`: radius telinga concave atas-kiri/kanan yang menempel ke bar
/// - `edge_ear_left`, `edge_ear_right`: radius telinga concave tepi kiri/kanan layar
#[allow(clippy::too_many_arguments)]
pub fn draw_morph_attached(
    cr: &cairo::Context,
    bx: f64,
    bw: f64,
    bh: f64,
    stage_h: f64,
    edge: AttachEdge,
    ear_left: f64,
    ear_right: f64,
    edge_ear_left: f64,
    edge_ear_right: f64,
    card_r: f64,
    bottom_tab: f64,
) {
    if bw < 6.0 || bh < 2.0 {
        return;
    }

    let el = ear_left.clamp(0.0, EAR_RADIUS).min(bh * 0.48).min(bw * 0.30);
    let er = ear_right.clamp(0.0, EAR_RADIUS).min(bh * 0.48).min(bw * 0.30);
    let bl_ear = edge_ear_left.clamp(0.0, EAR_RADIUS).min(bh * 0.45);
    let br_ear = edge_ear_right.clamp(0.0, EAR_RADIUS).min(bh * 0.45);

    let bl_blend = (bl_ear / EAR_RADIUS.max(1.0)).clamp(0.0, 1.0);
    let br_blend = (br_ear / EAR_RADIUS.max(1.0)).clamp(0.0, 1.0);
    let max_cr = (bw * 0.42).min(bh * 0.48);
    let r_bl = (card_r * (1.0 - bl_blend)).min(max_cr).max(0.0);
    let r_br = (card_r * (1.0 - br_blend)).min(max_cr).max(0.0);

    let _ = cr.save();
    cr.set_operator(cairo::Operator::Over);
    if edge == AttachEdge::Bottom {
        cr.translate(0.0, stage_h);
        cr.scale(1.0, -1.0);
    }

    cr.new_path();
    cr.move_to(bx - el, 0.0);
    cr.line_to(bx + bw + er, 0.0);

    // Telinga concave kanan atas (menempel ke bar)
    if er > 0.4 {
        cr.arc_negative(bx + bw + er, er, er, -FRAC_PI_2, PI);
    }

    // Tab tengah bawah (mis. judul Wi-Fi): sisi bawah naik, tab menonjol ke bh
    // dengan lekukan concave di kedua sisinya.
    let tab = bottom_tab.clamp(0.0, bh * 0.35);
    let base = bh - tab;

    // Sisi kanan + sudut kanan bawah (concave ke tepi layar kanan ATAU convex rounded)
    if br_ear > 0.4 {
        cr.line_to(bx + bw, base + br_ear);
        cr.arc_negative(bx + bw - br_ear, base + br_ear, br_ear, 0.0, -FRAC_PI_2);
    } else if r_br > 0.4 {
        cr.line_to(bx + bw, base - r_br);
        cr.arc(bx + bw - r_br, base - r_br, r_br, 0.0, FRAC_PI_2);
    } else {
        cr.line_to(bx + bw, base);
    }

    if tab > 0.4 {
        let tab_w = 170.0_f64.min(bw * 0.55);
        let cx = bx + bw / 2.0;
        let tx1 = cx - tab_w / 2.0;
        let tx2 = cx + tab_w / 2.0;
        let curve = 18.0_f64.min(tab);
        let tab_r = 14.0_f64.min(tab * 0.6);
        cr.line_to(tx2 + curve, base);
        cr.arc_negative(tx2 + curve, base + curve, curve, -FRAC_PI_2, PI);
        cr.line_to(tx2, bh - tab_r);
        cr.arc(tx2 - tab_r, bh - tab_r, tab_r, 0.0, FRAC_PI_2);
        cr.line_to(tx1 + tab_r, bh);
        cr.arc(tx1 + tab_r, bh - tab_r, tab_r, FRAC_PI_2, PI);
        cr.line_to(tx1, base + curve);
        cr.arc_negative(tx1 - curve, base + curve, curve, 0.0, -FRAC_PI_2);
    }

    // Sisi bawah + sudut kiri bawah (concave ke tepi layar kiri ATAU convex rounded)
    if bl_ear > 0.4 {
        cr.line_to(bx + bl_ear, base);
        cr.arc_negative(bx + bl_ear, base + bl_ear, bl_ear, -FRAC_PI_2, PI);
    } else if r_bl > 0.4 {
        cr.line_to(bx + r_bl, base);
        cr.arc(bx + r_bl, base - r_bl, r_bl, FRAC_PI_2, PI);
    } else {
        cr.line_to(bx, base);
    }

    // Sisi kiri + telinga concave kiri atas (menempel ke bar)
    cr.line_to(bx, el);
    if el > 0.4 {
        cr.arc_negative(bx - el, el, el, 0.0, -FRAC_PI_2);
    }
    cr.close_path();

    let (fill_rgb, _) = theme_rgb();
    stroke_soft_shadow(cr);

    cr.set_source_rgba(fill_rgb.0, fill_rgb.1, fill_rgb.2, 1.0);
    let _ = cr.fill();
    let _ = cr.restore();
}

/// Gambar kartu popout mengambang (mode Detached: macOS / Island / Pill) dengan morph mulus.
pub fn draw_morph_detached(
    cr: &cairo::Context,
    bx: f64,
    by: f64,
    bw: f64,
    bh: f64,
    radius: f64,
    macos: bool,
    light: bool,
    opacity: f64,
) {
    if bw < 6.0 || bh < 6.0 || opacity <= 0.01 {
        return;
    }
    let r = radius.min(bw * 0.5).min(bh * 0.5).max(2.0);
    let trace = |cr: &cairo::Context| {
        cr.new_path();
        cr.arc(bx + bw - r, by + r, r, -FRAC_PI_2, 0.0);
        cr.arc(bx + bw - r, by + bh - r, r, 0.0, FRAC_PI_2);
        cr.arc(bx + r, by + bh - r, r, FRAC_PI_2, PI);
        cr.arc(bx + r, by + r, r, PI, 3.0 * FRAC_PI_2);
        cr.close_path();
    };

    let _ = cr.save();
    cr.set_operator(cairo::Operator::Over);

    // Bayangan lembut multi-lapis (mode macOS tanpa shadow)
    for (dy, lw, a) in if macos {
        [(0.0, 0.0, 0.0), (0.0, 0.0, 0.0), (0.0, 0.0, 0.0)]
    } else {
        [(4.0, 12.0, 0.06), (2.0, 6.0, 0.09), (1.0, 2.5, 0.12)]
    } {
        let _ = cr.save();
        cr.translate(0.0, dy);
        trace(cr);
        cr.set_source_rgba(0.0, 0.0, 0.0, a * opacity);
        cr.set_line_width(lw);
        let _ = cr.stroke();
        let _ = cr.restore();
    }

    trace(cr);
    if macos {
        // Mode macOS: morph transparan, latar digambar kartu itu sendiri
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.0);
    } else if light {
        cr.set_source_rgba(244.0 / 255.0, 244.0 / 255.0, 246.0 / 255.0, 0.92 * opacity);
    } else {
        let (fill_rgb, _) = theme_rgb();
        cr.set_source_rgba(fill_rgb.0, fill_rgb.1, fill_rgb.2, opacity);
    }
    let _ = cr.fill();

    // Hairline sheen atas tipis (atau border halus kaca untuk mode macOS)
    if macos {
        // Tanpa outline luar di mode macOS
    } else if light {
        trace(cr);
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.08 * opacity);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
    } else if macos {
        trace(cr);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.16 * opacity);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
    } else {
        cr.new_path();
        cr.move_to(bx + r, by + 0.5);
        cr.line_to(bx + bw - r, by + 0.5);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.07 * opacity);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
    }

    let _ = cr.restore();
}

/// Bentuk kanonik `Top + Right`:
/// - Atas-kiri: rounded keluar menyatu ke tepi bawah bar
/// - Bawah-kiri: rounded kedalam (convex)
/// - Bawah-kanan: rounded keluar menyatu ke tepi kanan layar
fn draw_corner_docked(cr: &cairo::Context, w: f64, h: f64, ear: f64, cr_r: f64) {
    let x_card = ear;
    let y_card_bot = h - ear;

    // 1. Isi penuh (termasuk kedua telinga concave)
    cr.new_path();
    cr.move_to(0.0, 0.0);
    cr.line_to(w, 0.0);
    cr.line_to(w, h);
    // Bawah-kanan: rounded keluar kanan
    cr.arc_negative(w - ear, h, ear, 0.0, -FRAC_PI_2);
    // Bawah-kiri: rounded kedalam
    cr.line_to(x_card + cr_r, y_card_bot);
    cr.arc(x_card + cr_r, y_card_bot - cr_r, cr_r, FRAC_PI_2, PI);
    // Atas-kiri: rounded keluar ke bar
    cr.line_to(x_card, ear);
    cr.arc_negative(0.0, ear, ear, 0.0, -FRAC_PI_2);
    cr.close_path();

    // 1. Bayangan lembut keluar mengikuti kontur kartu (tertutup rapi oleh fill di bagian dalam)
    let (fill_rgb, _) = theme_rgb();
    stroke_soft_shadow(cr);

    // 2. Isi penuh (termasuk kedua telinga concave) menyatu mulus dengan bar tanpa outline putus
    cr.set_source_rgba(fill_rgb.0, fill_rgb.1, fill_rgb.2, 1.0);
    let _ = cr.fill();
}

/// Bentuk kanonik `Top + Center` (dicerminkan vertikal untuk `Bottom + Center` seperti Dock):
/// - Kedua sudut yang menempel tepi bar/layar: rounded keluar (concave)
/// - Kedua sudut bebas: rounded kedalam (convex)
fn draw_center_docked(cr: &cairo::Context, w: f64, h: f64, ear: f64, cr_r: f64) {
    let x_l = ear;
    let x_r = w - ear;

    // 1. Isi penuh
    cr.new_path();
    cr.move_to(0.0, 0.0);
    cr.line_to(w, 0.0);
    // Atas-kanan: rounded keluar
    cr.arc_negative(w, ear, ear, -FRAC_PI_2, PI);
    // Bawah-kanan: rounded kedalam
    cr.line_to(x_r, h - cr_r);
    cr.arc(x_r - cr_r, h - cr_r, cr_r, 0.0, FRAC_PI_2);
    // Bawah-kiri: rounded kedalam
    cr.line_to(x_l + cr_r, h);
    cr.arc(x_l + cr_r, h - cr_r, cr_r, FRAC_PI_2, PI);
    // Atas-kiri: rounded keluar
    cr.line_to(x_l, ear);
    cr.arc_negative(0.0, ear, ear, 0.0, -FRAC_PI_2);
    cr.close_path();

    // 1. Bayangan lembut keluar mengikuti kontur kartu (tertutup rapi oleh fill di bagian dalam)
    let (fill_rgb, _) = theme_rgb();
    stroke_soft_shadow(cr);

    // 2. Isi penuh (termasuk kedua telinga concave) menyatu mulus dengan bar tanpa outline putus
    cr.set_source_rgba(fill_rgb.0, fill_rgb.1, fill_rgb.2, 1.0);
    let _ = cr.fill();
}

/// Stroke 3 lapis transparan tipis sebelum fill agar bayangan luar halus menempel pada kontur vector.
fn stroke_soft_shadow(cr: &cairo::Context) {
    for (width, alpha) in [(9.0, 0.06), (5.0, 0.09), (2.5, 0.12)] {
        cr.set_source_rgba(0.0, 0.0, 0.0, alpha);
        cr.set_line_width(width);
        let _ = cr.stroke_preserve();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_placement_detects_right_left_and_center() {
        let right = compute_placement(1860.0, 36.0, 1920.0, 300.0);
        assert_eq!(right.side, DockSide::Right);

        let left = compute_placement(12.0, 36.0, 1920.0, 300.0);
        assert_eq!(left.side, DockSide::Left);

        let center = compute_placement(920.0, 80.0, 1920.0, 300.0);
        assert_eq!(center.side, DockSide::Center);
        assert!((center.left_margin - 792).abs() <= 1);
    }

    #[test]
    fn smoothstep_is_bounded_and_smooth() {
        assert!((smoothstep(0.0, 0.4, -0.2) - 0.0).abs() < 1e-6);
        assert!((smoothstep(0.0, 0.4, 0.0) - 0.0).abs() < 1e-6);
        assert!((smoothstep(0.0, 0.4, 0.2) - 0.5).abs() < 1e-6);
        assert!((smoothstep(0.0, 0.4, 0.4) - 1.0).abs() < 1e-6);
        assert!((smoothstep(0.0, 0.4, 1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn margins_reserve_exact_ear_space() {
        assert_eq!(
            content_margins(AttachEdge::Top, DockSide::Right),
            (30, 12, 12, 30)
        );
        assert_eq!(
            content_margins(AttachEdge::Top, DockSide::Left),
            (12, 30, 12, 30)
        );
        assert_eq!(
            content_margins(AttachEdge::Top, DockSide::Center),
            (30, 30, 12, 12)
        );
        assert_eq!(
            content_margins(AttachEdge::Bottom, DockSide::Right),
            (30, 12, 30, 12)
        );
    }

    #[test]
    fn iris_metrics_top_left_and_center_match_hakuspace() {
        assert!((ease_out_quad(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_out_quad(0.5) - 0.75).abs() < 1e-6);
        assert!((ease_out_quad(1.0) - 1.0).abs() < 1e-6);

        let tr = compute_iris_metrics(10.0, 20.0, 400.0, 300.0, 0.5, IrisOrigin::TopRight);
        assert!((tr.cx - 410.0).abs() < 1e-6);
        assert!((tr.cy - 20.0).abs() < 1e-6);
        assert!((tr.radius - (500.0 + 9.0) * 0.5).abs() < 1e-6);

        let tl = compute_iris_metrics(10.0, 20.0, 400.0, 300.0, 0.5, IrisOrigin::TopLeft);
        assert!((tl.cx - 10.0).abs() < 1e-6);
        assert!((tl.cy - 20.0).abs() < 1e-6);
        assert!((tl.radius - (500.0 + 9.0) * 0.5).abs() < 1e-6);
        assert!(((tl.radius - tl.inner_radius) - 9.0).abs() < 1e-6);
        assert!((tl.fade_alpha - 1.0).abs() < 1e-6);
        assert!(!tl.full && !tl.hidden);

        let early = compute_iris_metrics(0.0, 0.0, 400.0, 300.0, 0.1, IrisOrigin::Center);
        assert!((early.cx - 200.0).abs() < 1e-6);
        assert!((early.cy - 150.0).abs() < 1e-6);
        assert!((early.radius - (250.0 + 9.0) * 0.1).abs() < 1e-6);
        assert!((early.fade_alpha - 0.5).abs() < 1e-6);

        let full = compute_iris_metrics(0.0, 0.0, 400.0, 300.0, 1.0, IrisOrigin::TopLeft);
        assert!(full.full && !full.hidden);

        let hidden = compute_iris_metrics(0.0, 0.0, 400.0, 300.0, 0.0, IrisOrigin::TopLeft);
        assert!(hidden.hidden && !hidden.full);
    }

    #[test]
    fn iris_animator_opens_closes_and_retargets_smoothly() {
        let _guard = crate::motion::TEST_GLOBAL_LOCK.lock().unwrap();
        crate::motion::set_animations_enabled(true);
        crate::motion::set_iris_enabled(true);
        crate::motion::set_slowdown(1.0);
        crate::motion::set_duration_scale(1.0);

        let mut anim = IrisAnimator::default();
        anim.start_open();
        assert!(anim.is_active());
        let mut steps = 0;
        let mut prev = 0.0;
        while anim.step(1.0 / 60.0) {
            assert!(anim.reveal() >= prev);
            prev = anim.reveal();
            steps += 1;
            assert!(steps <= 20, "200ms @ 60Hz harus selesai <= 20 frame");
        }
        assert!((anim.reveal() - 1.0).abs() < 1e-6);
        assert!(!anim.is_active());

        // Tutup separuh lalu balik buka lagi tanpa lompatan
        anim.start_close();
        assert!(anim.step(0.08));
        let mid = anim.reveal();
        assert!(mid > 0.05 && mid < 0.95);
        anim.start_open();
        assert!(anim.step(0.0));
        assert!((anim.reveal() - mid).abs() < 0.02);
    }
}
