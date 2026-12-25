use super::icons::{apply_svg, draw_rounded_rect};
use super::UiRefs;
use crate::motion;
use crate::settings::MediaArtStyle;
use crate::theme;
use gtk::cairo;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Adjustment, Align, ApplicationWindow, Box, Button, DrawingArea, Image, Label,
    Orientation, Scale,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

pub(super) fn start_media_spin(window: &ApplicationWindow, ui: &UiRefs) {
    if ui.media_art_spinning.replace(true) {
        return;
    }
    let win = window.clone();
    let area = ui.media_art_area.clone();
    let angle = ui.media_art_angle.clone();
    let playing = ui.media_art_playing.clone();
    let style = ui.media_art_style.clone();
    let spinning = ui.media_art_spinning.clone();
    glib::timeout_add_local(Duration::from_millis(33), move || {
        if !win.is_visible()
            || !playing.get()
            || style.get() != MediaArtStyle::RoundedSpin
            || motion::reduced_motion()
        {
            spinning.set(false);
            return glib::ControlFlow::Break;
        }
        let next = (angle.get() + 0.022) % std::f64::consts::TAU;
        angle.set(next);
        area.queue_draw();
        glib::ControlFlow::Continue
    });
}

pub(super) fn draw_media_art(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    pixbuf: Option<&Pixbuf>,
    style: MediaArtStyle,
    angle: f64,
) {
    let size = w.min(h);
    if size <= 2.0 {
        return;
    }
    let cx = w * 0.5;
    let cy = h * 0.5;
    let pal = theme::current_palette();
    let (surf_r, surf_g, surf_b) = parse_rgb_hex(pal.bg);
    let (bd_r, bd_g, bd_b) = pal.border_rgb();
    let (acc_r, acc_g, acc_b) = parse_rgb_hex(pal.accent);

    match style {
        MediaArtStyle::Full => {
            let r = 18.0;
            draw_rounded_rect(cr, 1.0, 1.0, w - 2.0, h - 2.0, r);
            cr.set_source_rgb(surf_r, surf_g, surf_b);
            let _ = cr.fill_preserve();

            let _ = cr.save();
            cr.clip();
            if let Some(pb) = pixbuf {
                draw_cover_pixbuf(cr, pb, 0.0, 0.0, w, h);
            } else {
                draw_music_placeholder(cr, cx, cy, size * 0.22, (acc_r, acc_g, acc_b));
            }
            let _ = cr.restore();

            draw_rounded_rect(cr, 0.75, 0.75, w - 1.5, h - 1.5, r);
            cr.set_source_rgba(bd_r, bd_g, bd_b, 0.85);
            cr.set_line_width(1.2);
            let _ = cr.stroke();
        }
        MediaArtStyle::RoundedSpin => {
            let r = size * 0.5 - 3.0;
            // Bayangan piringan halus di bawah lingkaran
            cr.arc(cx, cy + 2.0, r, 0.0, std::f64::consts::TAU);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.24);
            let _ = cr.fill();

            let _ = cr.save();
            cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
            cr.clip();
            cr.set_source_rgb(surf_r, surf_g, surf_b);
            let _ = cr.paint();

            cr.translate(cx, cy);
            cr.rotate(angle);
            cr.translate(-cx, -cy);

            if let Some(pb) = pixbuf {
                draw_cover_pixbuf(cr, pb, cx - r, cy - r, r * 2.0, r * 2.0);
            } else {
                draw_music_placeholder(cr, cx, cy, r * 0.44, (acc_r, acc_g, acc_b));
            }
            let _ = cr.restore();

            // Cincin tepi & lubang tengah ala vinyl
            cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
            cr.set_source_rgba(bd_r, bd_g, bd_b, 0.95);
            cr.set_line_width(2.0);
            let _ = cr.stroke();

            cr.arc(cx, cy, 11.0, 0.0, std::f64::consts::TAU);
            cr.set_source_rgb(surf_r, surf_g, surf_b);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(acc_r, acc_g, acc_b, 0.75);
            cr.set_line_width(1.6);
            let _ = cr.stroke();

            cr.arc(cx, cy, 3.6, 0.0, std::f64::consts::TAU);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.55);
            let _ = cr.fill();
        }
    }
}

fn draw_cover_pixbuf(cr: &cairo::Context, pb: &Pixbuf, x: f64, y: f64, w: f64, h: f64) {
    let pw = pb.width() as f64;
    let ph = pb.height() as f64;
    if pw <= 0.0 || ph <= 0.0 {
        return;
    }
    let scale = (w / pw).max(h / ph);
    let dw = pw * scale;
    let dh = ph * scale;
    let _ = cr.save();
    cr.translate(x + (w - dw) * 0.5, y + (h - dh) * 0.5);
    cr.scale(scale, scale);
    cr.set_source_pixbuf(pb, 0.0, 0.0);
    let _ = cr.paint();
    let _ = cr.restore();
}

fn draw_music_placeholder(cr: &cairo::Context, cx: f64, cy: f64, r: f64, rgb: (f64, f64, f64)) {
    cr.set_source_rgba(rgb.0, rgb.1, rgb.2, 0.14);
    cr.arc(cx, cy, r * 1.4, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();

    cr.set_source_rgba(rgb.0, rgb.1, rgb.2, 0.90);
    cr.set_line_width(3.0);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    cr.move_to(cx - r * 0.3, cy + r * 0.35);
    cr.line_to(cx - r * 0.3, cy - r * 0.45);
    cr.line_to(cx + r * 0.48, cy - r * 0.65);
    cr.line_to(cx + r * 0.48, cy + r * 0.18);
    let _ = cr.stroke();
    cr.arc(cx - r * 0.48, cy + r * 0.38, r * 0.22, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
    cr.arc(cx + r * 0.30, cy + r * 0.22, r * 0.22, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
}

fn parse_rgb_hex(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.14, 0.16, 0.20);
    }
    let b = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(40) as f64 / 255.0;
    (b(0), b(2), b(4))
}

pub(super) fn build_wavy_slider_row(
    name: &str,
    svg: &'static str,
) -> (Box, Rc<Cell<f64>>, DrawingArea, Label) {
    let row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .valign(Align::Center)
        .css_classes(["cc-slider-row"])
        .build();

    let title = Label::builder()
        .label(name)
        .width_chars(11)
        .xalign(0.0)
        .css_classes(["cc-slider-name"])
        .build();

    let icon = Image::builder()
        .pixel_size(15)
        .width_request(18)
        .css_classes(["cc-slider-icon"])
        .build();
    apply_svg(&icon, &row, svg);

    let val = Rc::new(Cell::new(0.5_f64));
    let wave = DrawingArea::builder()
        .hexpand(true)
        .content_height(26)
        .valign(Align::Center)
        .build();
    wave.set_cursor(gdk::Cursor::from_name("pointer", None).as_ref());

    let val_draw = val.clone();
    wave.set_draw_func(move |_, cr, w, h| {
        draw_wavy_slider(cr, w as f64, h as f64, val_draw.get());
    });

    let pct = Label::builder()
        .label("--%")
        .width_chars(4)
        .xalign(1.0)
        .css_classes(["cc-slider-pct"])
        .build();

    row.append(&title);
    row.append(&icon);
    row.append(&wave);
    row.append(&pct);

    (row, val, wave, pct)
}

pub(super) fn draw_wavy_slider(cr: &cairo::Context, w: f64, h: f64, fraction: f64) {
    let pad = 6.0;
    let len = (w - pad * 2.0).max(10.0);
    let mid = h * 0.5;
    let hi = fraction.clamp(0.0, 1.0) * len;
    let gap = 7.0;
    let pal = theme::current_palette();
    let (ar, ag, ab) = parse_hex_rgb(pal.accent);
    let (tr, tg, tb) = parse_hex_rgb(pal.border);

    let rb = pad + hi + gap;
    if pad + len - rb > 1.0 {
        cr.set_source_rgb(tr, tg, tb);
        cr.set_line_width(4.0);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.new_path();
        cr.move_to(rb.min(pad + len), mid);
        cr.line_to(pad + len, mid);
        let _ = cr.stroke();
    }

    let wb = (hi - gap).max(0.0);
    if wb >= 2.0 {
        let edge = 10.0_f64.min(wb * 0.5);
        let k2 = std::f64::consts::TAU / 28.0;
        let amp = 3.2;
        cr.set_source_rgb(ar, ag, ab);
        cr.set_line_width(4.0);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.new_path();
        let mut x = 0.0_f64;
        let mut first = true;
        loop {
            let px = x.min(wb);
            let k = 1.0_f64.min(px / edge).min((wb - px) / edge);
            let y = mid + amp * k * (px * k2).sin();
            if first {
                cr.move_to(pad + px, y);
                first = false;
            } else {
                cr.line_to(pad + px, y);
            }
            if px >= wb {
                break;
            }
            x += 2.0;
        }
        let _ = cr.stroke();
    }

    let hx = pad + hi - 3.0;
    let hy = mid - 10.0;
    cr.set_source_rgb(ar, ag, ab);
    fill_rounded_rect(cr, hx, hy, 6.0, 20.0, 3.0);
}

pub(super) fn draw_vinyl_disc(cr: &cairo::Context, w: f64, h: f64, has_media: bool) {
    if !has_media {
        return;
    }
    let r = (h * 0.46).min(66.0);
    let cx = (w - r - 6.0).max(r * 0.35);
    let cy = h * 0.5;
    let pal = theme::current_palette();
    let (sr, sg, sb) = parse_hex_rgb(pal.bg);
    let (ar, ag, ab) = parse_hex_rgb(pal.accent);
    let (br, bg, bb) = parse_hex_rgb(pal.surface);

    cr.set_source_rgb(sr * 0.75, sg * 0.75, sb * 0.75);
    cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();

    cr.set_source_rgba(0.0, 0.0, 0.0, 0.32);
    cr.set_line_width(1.2);
    for inset in [12.0, 24.0, 36.0] {
        if r - inset > 14.0 {
            cr.arc(cx, cy, r - inset, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
        }
    }

    cr.set_source_rgb(ar, ag, ab);
    cr.arc(cx, cy, 16.0, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();

    cr.set_source_rgb(br, bg, bb);
    cr.arc(cx, cy, 5.0, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
}

fn fill_rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_path();
    cr.arc(x + w - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, std::f64::consts::FRAC_PI_2);
    cr.arc(
        x + r,
        y + h - r,
        r,
        std::f64::consts::FRAC_PI_2,
        std::f64::consts::PI,
    );
    cr.arc(
        x + r,
        y + r,
        r,
        std::f64::consts::PI,
        3.0 * std::f64::consts::FRAC_PI_2,
    );
    cr.close_path();
    let _ = cr.fill();
}

fn parse_hex_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.53, 0.75, 0.82);
    }
    let byte = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(160) as f64 / 255.0;
    (byte(0), byte(2), byte(4))
}

pub(super) fn build_slider_row(name: &str, icon_name: &str) -> (Box, Image, Adjustment, Scale, Label) {
    let row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .valign(Align::Center)
        .css_classes(["cc-slider-row"])
        .build();

    let title = Label::builder()
        .label(name)
        .width_chars(11)
        .xalign(0.0)
        .css_classes(["cc-slider-name"])
        .build();

    let icon = Image::builder()
        .icon_name(icon_name)
        .pixel_size(15)
        .width_request(18)
        .css_classes(["cc-slider-icon"])
        .build();

    let adj = Adjustment::new(50.0, 0.0, 100.0, 1.0, 5.0, 0.0);
    let scale = Scale::builder()
        .orientation(Orientation::Horizontal)
        .adjustment(&adj)
        .draw_value(false)
        .hexpand(true)
        .css_classes(["cc-scale"])
        .build();

    let pct = Label::builder()
        .label("--%")
        .width_chars(4)
        .xalign(1.0)
        .css_classes(["cc-slider-pct"])
        .build();

    row.append(&title);
    row.append(&icon);
    row.append(&scale);
    row.append(&pct);

    (row, icon, adj, scale, pct)
}

pub(super) fn build_power_action(svg: &'static str, label: &str, danger: bool) -> (Button, Image) {
    let inner = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(4)
        .halign(Align::Center)
        .valign(Align::Center)
        .build();
    let img = Image::builder().pixel_size(19).build();
    inner.append(&img);
    // Ikon saja: tanpa label teks agar tidak ada bug teks saat kartu
    // menyempit; nama aksi tetap terbaca lewat tooltip.
    let _ = label;

    let btn = Button::builder()
        .child(&inner)
        .hexpand(true)
        .height_request(48)
        .tooltip_text(label)
        .can_focus(false)
        .css_classes(if danger {
            vec!["cc-power-btn", "danger"]
        } else {
            vec!["cc-power-btn"]
        })
        .build();

    apply_svg(&img, &btn, svg);
    (btn, img)
}

