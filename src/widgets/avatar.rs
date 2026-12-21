use crate::theme;
use gtk::cairo;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::DrawingArea;
use std::cell::RefCell;
use std::f64::consts::TAU;
use std::path::Path;
use std::rc::Rc;

/// Widget avatar lingkaran bersama (untuk Control Center, Dynamic Island, Fullbar, & Settings).
#[derive(Clone)]
pub struct AvatarView {
    pub area: DrawingArea,
    pixbuf: Rc<RefCell<Option<Pixbuf>>>,
}

impl AvatarView {
    pub fn new(size: i32, initial_path: Option<&str>) -> Self {
        let area = DrawingArea::builder()
            .content_width(size)
            .content_height(size)
            .hexpand(false)
            .vexpand(false)
            .css_classes(["ds-avatar"])
            .build();
        let pixbuf = Rc::new(RefCell::new(load_avatar_pixbuf(initial_path, size * 2)));

        let pb_draw = pixbuf.clone();
        area.set_draw_func(move |_, cr, w, h| {
            draw_avatar_circle(cr, w as f64, h as f64, pb_draw.borrow().as_ref());
        });

        let weak = area.downgrade();
        theme::on_change(move || {
            if let Some(a) = weak.upgrade() {
                a.queue_draw();
            }
        });

        Self { area, pixbuf }
    }

    pub fn set_path(&self, path: Option<&str>) {
        let size = self.area.content_width().max(24) * 2;
        *self.pixbuf.borrow_mut() = load_avatar_pixbuf(path, size);
        self.area.queue_draw();
    }
}

pub fn load_avatar_pixbuf(path: Option<&str>, size: i32) -> Option<Pixbuf> {
    let p = path?;
    if !Path::new(p).exists() {
        return None;
    }
    Pixbuf::from_file_at_scale(p, size, size, true).ok()
}

pub fn draw_avatar_circle(cr: &cairo::Context, w: f64, h: f64, pixbuf: Option<&Pixbuf>) {
    let size = w.min(h);
    if size <= 2.0 {
        return;
    }
    let cx = w * 0.5;
    let cy = h * 0.5;
    let r = size * 0.5 - 1.0;

    let pal = theme::current_palette();
    let (bg_r, bg_g, bg_b) = parse_hex(pal.surface);
    let (acc_r, acc_g, acc_b) = parse_hex(pal.accent);
    let (bd_r, bd_g, bd_b) = parse_hex(pal.border);

    let _ = cr.save();
    cr.arc(cx, cy, r, 0.0, TAU);
    cr.clip();

    if let Some(pb) = pixbuf {
        let pw = pb.width() as f64;
        let ph = pb.height() as f64;
        if pw > 0.0 && ph > 0.0 {
            let scale = (size / pw).max(size / ph);
            let dw = pw * scale;
            let dh = ph * scale;
            cr.translate(cx - dw * 0.5, cy - dh * 0.5);
            cr.scale(scale, scale);
            cr.set_source_pixbuf(pb, 0.0, 0.0);
            let _ = cr.paint();
        }
    } else {
        // Latar tonal + siluet ikon user sederhana
        cr.set_source_rgb(bg_r, bg_g, bg_b);
        let _ = cr.paint();

        cr.set_source_rgba(acc_r, acc_g, acc_b, 0.85);
        cr.arc(cx, cy - r * 0.16, r * 0.30, 0.0, TAU);
        let _ = cr.fill();

        cr.arc(cx, cy + r * 0.72, r * 0.56, 0.0, TAU);
        let _ = cr.fill();
    }
    let _ = cr.restore();

    // Cincin tepi halus
    cr.arc(cx, cy, r, 0.0, TAU);
    cr.set_source_rgba(bd_r, bd_g, bd_b, 0.9);
    cr.set_line_width(1.2);
    let _ = cr.stroke();
}

fn parse_hex(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.3, 0.35, 0.42);
    }
    let b = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(128) as f64 / 255.0;
    (b(0), b(2), b(4))
}
