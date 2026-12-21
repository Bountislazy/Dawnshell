use gtk::cairo;
use gtk::prelude::*;
use gtk::{Align, DrawingArea};
use std::cell::Cell;
use std::f64::consts::{FRAC_PI_2, PI};
use std::rc::Rc;

/// Radius sudut keluar (concave ear) agar lengkungan terlihat jelas dan tegas.
pub const EAR_RADIUS: f64 = 18.0;
/// Radius sudut rounded ke dalam (convex) untuk sudut bebas kartu.
pub const CARD_RADIUS: f64 = 14.0;
/// Padding konten di dalam kartu popup.
pub const CARD_PADDING: i32 = 12;

/// Posisi tepi layar/bar tempat elemen menempel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachEdge {
    Top,
    Bottom,
}

/// Posisi horizontal popup terhadap layar, dideteksi otomatis dari posisi widget pemicu di bar.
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoPlacement {
    pub side: DockSide,
    /// Margin kiri (hanya dipakai saat `DockSide::Center`).
    pub left_margin: i32,
}

/// Tentukan `DockSide` & margin secara otomatis dari posisi widget pemicu (`trigger_x`, `trigger_w`)
/// di dalam bar selebar `bar_w` untuk kartu popup selebar `card_w`.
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

/// Lapisan latar vector Cairo untuk popup & dock menempel tepi: menggambar kartu + rounded kedalam
/// + rounded keluar (concave fillet) dalam satu path utuh tanpa garis sambungan internal.
#[derive(Clone)]
pub struct AttachedShape {
    pub area: DrawingArea,
    edge: Rc<Cell<AttachEdge>>,
    side: Rc<Cell<DockSide>>,
    ear_r: f64,
}

impl AttachedShape {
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
        let area = DrawingArea::new();
        area.set_can_target(false);
        area.set_hexpand(true);
        area.set_vexpand(true);
        area.set_halign(Align::Fill);
        area.set_valign(Align::Fill);
        area.add_css_class("popup-shape");

        let edge_draw = edge.clone();
        let side_draw = side.clone();
        area.set_draw_func(move |_, cr, width, height| {
            draw_shape(
                cr,
                width as f64,
                height as f64,
                edge_draw.get(),
                side_draw.get(),
                ear_r,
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
        }
    }

    pub fn set_edge(&self, edge: AttachEdge) {
        if self.edge.replace(edge) != edge {
            self.area.queue_draw();
        }
    }

    pub fn set_side(&self, side: DockSide) {
        if self.side.get() != side {
            self.side.set(side);
            self.area.queue_draw();
        }
    }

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
    let (fill_rgb, border_rgb) = theme_rgb();
    stroke_soft_shadow(cr);

    // 2. Isi penuh (termasuk kedua telinga concave)
    cr.set_source_rgba(fill_rgb.0, fill_rgb.1, fill_rgb.2, 1.0);
    let _ = cr.fill();

    // 2. Garis tepi 1px kontinu di sisi terbuka
    let o = 0.5;
    let r_card = (cr_r - o).max(1.0);
    let r_ear = ear + o;

    cr.new_path();
    cr.arc_negative(w - ear - 1.0, h, r_ear, 0.0, -FRAC_PI_2);
    cr.line_to(x_card + cr_r, y_card_bot - o);
    cr.arc(x_card + cr_r, y_card_bot - cr_r, r_card, FRAC_PI_2, PI);
    cr.line_to(x_card + o, ear + 1.0);
    cr.arc_negative(0.0, ear + 1.0, r_ear, 0.0, -FRAC_PI_2);

    cr.set_source_rgba(border_rgb.0, border_rgb.1, border_rgb.2, 1.0);
    cr.set_line_width(1.0);
    let _ = cr.stroke();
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
    let (fill_rgb, border_rgb) = theme_rgb();
    stroke_soft_shadow(cr);

    // 2. Isi penuh (termasuk kedua telinga concave)
    cr.set_source_rgba(fill_rgb.0, fill_rgb.1, fill_rgb.2, 1.0);
    let _ = cr.fill();

    // 2. Garis tepi 1px kontinu di sisi kanan, bawah, dan kiri
    let o = 0.5;
    let r_card = (cr_r - o).max(1.0);
    let r_ear = ear + o;

    cr.new_path();
    cr.arc_negative(w, ear + 1.0, r_ear, -FRAC_PI_2, PI);
    cr.line_to(x_r - o, h - cr_r);
    cr.arc(x_r - cr_r, h - cr_r, r_card, 0.0, FRAC_PI_2);
    cr.line_to(x_l + cr_r, h - o);
    cr.arc(x_l + cr_r, h - cr_r, r_card, FRAC_PI_2, PI);
    cr.line_to(x_l + o, ear + 1.0);
    cr.arc_negative(0.0, ear + 1.0, r_ear, 0.0, -FRAC_PI_2);

    cr.set_source_rgba(border_rgb.0, border_rgb.1, border_rgb.2, 1.0);
    cr.set_line_width(1.0);
    let _ = cr.stroke();
}

/// Stroke 3 lapis transparan tipis sebelum fill agar bayangan luar halus menempel pada kontur vector.
fn stroke_soft_shadow(cr: &cairo::Context) {
    for (width, alpha) in [(6.0, 0.05), (3.5, 0.08), (1.8, 0.11)] {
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
}
