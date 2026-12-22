use crate::motion;
use crate::theme;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{glib, Align, Box, Button, DrawingArea, Label, Orientation};
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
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
        let state = Rc::new(Cell::new(BatteryState {
            capacity: 0,
            charging: false,
        }));

        let icon = DrawingArea::builder()
            .content_width(28)
            .content_height(18)
            .valign(Align::Center)
            .can_target(false)
            .css_classes(["battery-icon"])
            .build();

        let state_draw = state.clone();
        icon.set_draw_func(move |area, cr, w, h| {
            draw_battery(area, cr, w, h, state_draw.get());
        });

        let weak_icon = icon.downgrade();
        theme::on_change(move || {
            if let Some(a) = weak_icon.upgrade() {
                a.queue_draw();
            }
        });

        let label = Label::new(Some("--%"));
        label.add_css_class("battery-label");
        label.set_xalign(0.0);

        // Jarak ikon-teks dibuat rapat & sejajar optis
        let inner = Box::new(Orientation::Horizontal, 6);
        inner.set_valign(Align::Center);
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
            let state_clone = state.clone();
            update_battery(
                &btn_clone,
                &icon_clone,
                &label_clone,
                &path,
                &last,
                &state_clone,
            );

            glib::timeout_add_local(Duration::from_secs(10), move || {
                update_battery(
                    &btn_clone,
                    &icon_clone,
                    &label_clone,
                    &path,
                    &last,
                    &state_clone,
                );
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

fn update_battery(
    button: &Button,
    icon: &DrawingArea,
    label: &Label,
    path: &Path,
    last: &Cell<Option<BatteryState>>,
    state_ref: &Cell<BatteryState>,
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
    state_ref.set(state);

    let low = !charging && capacity <= 20;
    let full = capacity >= 98;
    motion::set_class(button, "charging", charging);
    motion::set_class(button, "low", low);
    motion::set_class(button, "full", full && !low);

    icon.queue_draw();
    label.set_label(&format!("{capacity}%"));
    let tip = if charging {
        format!("Baterai {capacity}% — Mengisi daya")
    } else if low {
        format!("Baterai {capacity}% — Daya rendah")
    } else {
        format!("Baterai {capacity}% — Klik untuk profil daya")
    };
    button.set_tooltip_text(Some(&tip));
}

/// Menggambar ikon baterai flat tonal via Cairo mengikuti warna CSS (`color`) widget `DrawingArea`.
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

    // Track latar halus di dalam kapsul baterai (flat tonal, tanpa outline ramai)
    cr.set_source_rgba(r, g, b, a * 0.16);
    rounded_rect(cr, 1.0, 2.5, 26.0, 15.0, 5.0);
    let _ = cr.fill();

    // Rangka tipis kapsul baterai
    cr.set_source_rgba(r, g, b, a * 0.58);
    cr.set_line_width(1.3);
    rounded_rect(cr, 1.0, 2.5, 26.0, 15.0, 5.0);
    let _ = cr.stroke();

    // Terminal positif di kanan
    cr.set_source_rgba(r, g, b, a * 0.72);
    rounded_rect(cr, 28.4, 7.0, 2.4, 6.0, 1.2);
    let _ = cr.fill();

    // Batang isi kapasitas
    let cap = state.capacity.clamp(0, 100);
    if cap > 0 {
        let fill_w = (21.6 * cap as f64 / 100.0).max(3.2);
        cr.set_source_rgba(r, g, b, a * 0.96);
        rounded_rect(cr, 3.2, 4.7, fill_w, 10.6, 3.0);
        let _ = cr.fill();
    }

    // Ikon petir kontras saat charging
    if state.charging {
        cr.new_path();
        cr.move_to(16.2, 3.2);
        cr.line_to(9.8, 10.8);
        cr.line_to(14.0, 10.8);
        cr.line_to(11.8, 16.8);
        cr.line_to(18.6, 9.0);
        cr.line_to(14.4, 9.0);
        cr.close_path();

        let (br, bg, bb) = theme::current_palette().bg_rgb();
        cr.set_source_rgba(br, bg, bb, 0.92);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(1.0, 1.0, 1.0, a * 0.92);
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
