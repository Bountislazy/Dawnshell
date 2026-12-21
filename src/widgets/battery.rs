use crate::motion;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{gdk_pixbuf, gio, glib, Box, Button, DrawingArea, Image, Label, Orientation};
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BatteryState {
    pub(crate) capacity: i32,
    pub(crate) charging: bool,
}

pub struct BatteryWidget {
    pub button: Button,
}

impl BatteryWidget {
    pub fn new<F>(on_click: F) -> Self
    where
        F: Fn(&Button) + 'static,
    {
        // Placeholder, langsung ditimpa oleh update_battery
        let icon = Image::new();
        icon.set_pixel_size(25);

        let label = Label::new(Some("--%"));
        label.add_css_class("battery-label");
        label.set_xalign(0.0);

        // Jarak ikon-teks dibuat rapat
        let inner = Box::new(Orientation::Horizontal, 4);
        inner.set_valign(gtk::Align::Center);
        inner.append(&icon);
        inner.append(&label);

        let button = Button::builder()
            .child(&inner)
            .tooltip_text("Baterai & Profil Daya")
            .css_classes(["battery", "battery-btn"])
            .build();

        button.connect_clicked(move |btn| {
            on_click(btn);
        });

        let bat_path = find_battery_path();
        if let Some(path) = bat_path {
            let last = Cell::new(None);
            let btn_clone = button.clone();
            let icon_clone = icon.clone();
            let label_clone = label.clone();
            update_battery(&btn_clone, &icon_clone, &label_clone, &path, &last);

            glib::timeout_add_local(Duration::from_secs(10), move || {
                update_battery(&btn_clone, &icon_clone, &label_clone, &path, &last);
                glib::ControlFlow::Continue
            });
        } else {
            button.set_visible(false); // Sembunyikan otomatis jika di PC tanpa baterai
        }

        Self { button }
    }
}

fn find_battery_path() -> Option<PathBuf> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("BAT") {
            return Some(entry.path());
        }
    }
    None
}

fn battery_svg(capacity: i32, charging: bool, low: bool) -> String {
    let color = if charging {
        "#a6e3a1" // hijau
    } else if low {
        "#f38ba8" // merah
    } else {
        "#cdd6f4" // normal
    };

    // Lebar isi maksimal 22 satuan
    let fill_w = 22.0 * capacity as f64 / 100.0;

    // Petir hanya muncul saat mengisi daya
    let bolt = if charging {
        r##"<polygon points="17,3.5 10,11 14.5,11 12.5,16.5 20.5,8.5 16,8.5"
                fill="#1e1e2e" stroke="#ffffff" stroke-width="0.8"
                stroke-linejoin="round"/>"##
    } else {
        ""
    };

    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 20">
  <rect x="1" y="2" width="26" height="16" rx="4.5" fill="none"
        stroke="{color}" stroke-width="1.6" opacity="0.9"/>
  <rect x="28.5" y="7" width="2.5" height="6" rx="1.2" fill="{color}"/>
  <rect x="3.5" y="4.5" width="{fill_w:.2}" height="11" rx="2.2" fill="{color}"/>
  {bolt}
</svg>"##
    )
}

fn svg_to_pixbuf(svg: &str, width: i32, height: i32) -> Option<gdk_pixbuf::Pixbuf> {
    let bytes = glib::Bytes::from(svg.as_bytes());
    let stream = gio::MemoryInputStream::from_bytes(&bytes);
    gdk_pixbuf::Pixbuf::from_stream_at_scale(&stream, width, height, true, gio::Cancellable::NONE)
        .ok()
}

fn update_battery(
    button: &Button,
    icon: &Image,
    label: &Label,
    path: &Path,
    last: &Cell<Option<BatteryState>>,
) {
    let capacity: i32 = fs::read_to_string(path.join("capacity"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
        .clamp(0, 100);

    let charging = fs::read_to_string(path.join("status"))
        .map(|s| s.trim() == "Charging")
        .unwrap_or(false);

    let state = BatteryState { capacity, charging };
    if last.get() == Some(state) {
        return;
    }
    last.set(Some(state));

    let low = !charging && capacity <= 20;
    motion::set_class(button, "charging", charging);
    motion::set_class(button, "low", low);

    if let Some(pixbuf) = svg_to_pixbuf(&battery_svg(capacity, charging, low), 40, 25) {
        icon.set_from_pixbuf(Some(&pixbuf));
    }
    label.set_label(&format!("{capacity}%"));
}

/// Menggambar ikon baterai via Cairo mengikuti warna CSS (`color`) widget `DrawingArea`.
pub(crate) fn draw_battery(
    area: &DrawingArea,
    cr: &cairo::Context,
    w: i32,
    h: i32,
    state: BatteryState,
) {
    let rgba = area.color();
    let (r, g, b, a) = (
        rgba.red() as f64,
        rgba.green() as f64,
        rgba.blue() as f64,
        rgba.alpha() as f64,
    );

    let wf = w.max(1) as f64;
    let hf = h.max(1) as f64;
    let scale = (wf / 32.0).min(hf / 20.0);
    let ox = (wf - 32.0 * scale) * 0.5;
    let oy = (hf - 20.0 * scale) * 0.5;

    let _ = cr.save();
    cr.translate(ox, oy);
    cr.scale(scale, scale);

    // Rangka luar baterai
    cr.set_source_rgba(r, g, b, a * 0.9);
    cr.set_line_width(1.6);
    rounded_rect(cr, 1.0, 2.0, 26.0, 16.0, 4.5);
    let _ = cr.stroke();

    // Terminal positif di kanan
    cr.set_source_rgba(r, g, b, a);
    rounded_rect(cr, 28.5, 7.0, 2.5, 6.0, 1.2);
    let _ = cr.fill();

    // Batang isi kapasitas
    let cap = state.capacity.clamp(0, 100);
    if cap > 0 {
        let fill_w = (21.0 * cap as f64 / 100.0).max(2.5);
        cr.set_source_rgba(r, g, b, a);
        rounded_rect(cr, 3.5, 4.5, fill_w, 11.0, 2.2);
        let _ = cr.fill();
    }

    // Ikon petir saat charging
    if state.charging {
        cr.new_path();
        cr.move_to(17.0, 3.5);
        cr.line_to(10.0, 11.0);
        cr.line_to(14.5, 11.0);
        cr.line_to(12.5, 16.5);
        cr.line_to(20.5, 8.5);
        cr.line_to(16.0, 8.5);
        cr.close_path();

        cr.set_source_rgba(0.12, 0.12, 0.18, a);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(1.0, 1.0, 1.0, a * 0.9);
        cr.set_line_width(0.8);
        cr.set_line_join(cairo::LineJoin::Round);
        let _ = cr.stroke();
    }

    let _ = cr.restore();
}

fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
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
}
