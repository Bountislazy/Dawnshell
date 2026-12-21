use crate::theme;
use gtk::prelude::*;
use gtk::{gdk, gdk_pixbuf, gio, glib, Align, Box, Button, Image, Label, Orientation};
use std::cell::Cell;
use std::fs;
use std::io::Cursor;
use std::rc::Rc;
use std::time::Duration;

const ICON_PX: i32 = 14;

/// Widget monitoring sistem sederhana & ringan di bar:
/// membaca `/proc/stat` dan `/proc/meminfo` langsung (tanpa spawn proses eksternal) tiap 3 detik.
#[derive(Clone)]
pub struct SysmonWidget {
    pub button: Button,
}

impl SysmonWidget {
    pub fn new<F>(on_click: F) -> Self
    where
        F: Fn() + 'static,
    {
        let icon = Image::builder()
            .pixel_size(ICON_PX)
            .valign(Align::Center)
            .build();
        let cpu_lbl = Label::builder()
            .label("0%")
            .valign(Align::Center)
            .css_classes(["sysmon-val", "sysmon-cpu"])
            .build();
        let dot = Label::builder()
            .label("•")
            .valign(Align::Center)
            .css_classes(["sysmon-dot"])
            .build();
        let ram_lbl = Label::builder()
            .label("0%")
            .valign(Align::Center)
            .css_classes(["sysmon-val", "sysmon-ram"])
            .build();

        let inner = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(5)
            .valign(Align::Center)
            .build();
        inner.append(&icon);
        inner.append(&cpu_lbl);
        inner.append(&dot);
        inner.append(&ram_lbl);

        let button = Button::builder()
            .child(&inner)
            .can_focus(false)
            .tooltip_text("System Monitor")
            .css_classes(["sysmon-btn"])
            .build();

        button.connect_clicked(move |_| on_click());

        let apply_icon = {
            let icon = icon.clone();
            move || {
                let pal = theme::current_palette();
                let svg = svg_chip(pal.teal);
                if let Some(tex) = render_svg(&svg, ICON_PX * 2) {
                    icon.set_paintable(Some(&tex));
                }
            }
        };
        apply_icon();
        theme::on_change(apply_icon);

        let prev_cpu = Rc::new(Cell::new(read_cpu_times().unwrap_or((0, 0))));
        let update_ui = {
            let cpu_lbl = cpu_lbl.clone();
            let ram_lbl = ram_lbl.clone();
            let btn = button.clone();
            let prev_cpu = prev_cpu.clone();
            move || {
                let cpu_pct = if let Some((idle, total)) = read_cpu_times() {
                    let (p_idle, p_total) = prev_cpu.replace((idle, total));
                    let d_total = total.saturating_sub(p_total);
                    let d_idle = idle.saturating_sub(p_idle);
                    if d_total > 0 {
                        (((d_total.saturating_sub(d_idle)) as f64 / d_total as f64) * 100.0)
                            .round()
                            .clamp(0.0, 100.0) as u8
                    } else {
                        0
                    }
                } else {
                    0
                };

                let (ram_pct, used_gb, total_gb) = read_mem_info().unwrap_or((0, 0.0, 0.0));
                cpu_lbl.set_label(&format!("{cpu_pct}%"));
                ram_lbl.set_label(&format!("{ram_pct}%"));
                let tip = match read_cpu_temp_c() {
                    Some(t) => format!(
                        "CPU: {cpu_pct}%  •  Suhu: {t}°C\nRAM: {ram_pct}% ({used_gb:.1} / {total_gb:.1} GB)"
                    ),
                    None => format!(
                        "CPU: {cpu_pct}%\nRAM: {ram_pct}% ({used_gb:.1} / {total_gb:.1} GB)"
                    ),
                };
                btn.set_tooltip_text(Some(&tip));
            }
        };
        update_ui();
        glib::timeout_add_local(Duration::from_secs(3), move || {
            update_ui();
            glib::ControlFlow::Continue
        });

        Self { button }
    }
}

fn svg_chip(color: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
            <rect x="6" y="6" width="12" height="12" rx="2.5" fill="{color}" fill-opacity="0.22" stroke="{color}" stroke-width="2"/>
            <rect x="9.5" y="9.5" width="5" height="5" rx="1" fill="{color}"/>
            <g stroke="{color}" stroke-width="1.9" stroke-linecap="round">
                <line x1="9" y1="2.5" x2="9" y2="5.5"/>
                <line x1="15" y1="2.5" x2="15" y2="5.5"/>
                <line x1="9" y1="18.5" x2="9" y2="21.5"/>
                <line x1="15" y1="18.5" x2="15" y2="21.5"/>
                <line x1="2.5" y1="9" x2="5.5" y2="9"/>
                <line x1="2.5" y1="15" x2="5.5" y2="15"/>
                <line x1="18.5" y1="9" x2="21.5" y2="9"/>
                <line x1="18.5" y1="15" x2="21.5" y2="15"/>
            </g>
        </svg>"#
    )
}

fn render_svg(svg: &str, size_px: i32) -> Option<gdk::Texture> {
    let cursor = Cursor::new(svg.as_bytes());
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from(cursor.into_inner()));
    let pb =
        gdk_pixbuf::Pixbuf::from_stream_at_scale(&stream, size_px, size_px, true, gio::Cancellable::NONE)
            .ok()?;
    Some(gdk::Texture::for_pixbuf(&pb))
}

fn read_cpu_times() -> Option<(u64, u64)> {
    let content = fs::read_to_string("/proc/stat").ok()?;
    let line = content.lines().next()?;
    let mut parts = line.split_whitespace();
    if parts.next()? != "cpu" {
        return None;
    }
    let vals: Vec<u64> = parts.filter_map(|p| p.parse::<u64>().ok()).collect();
    if vals.len() < 4 {
        return None;
    }
    let idle = vals[3] + vals.get(4).copied().unwrap_or(0);
    let total: u64 = vals.iter().sum();
    Some((idle, total))
}

fn read_mem_info() -> Option<(u8, f32, f32)> {
    let content = fs::read_to_string("/proc/meminfo").ok()?;
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest.split_whitespace().next()?.parse().ok()?;
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest.split_whitespace().next()?.parse().ok()?;
        }
    }
    if total_kb == 0 {
        return None;
    }
    let used_kb = total_kb.saturating_sub(avail_kb);
    let pct = ((used_kb as f64 / total_kb as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u8;
    let used_gb = used_kb as f32 / (1024.0 * 1024.0);
    let total_gb = total_kb as f32 / (1024.0 * 1024.0);
    Some((pct, used_gb, total_gb))
}

fn read_cpu_temp_c() -> Option<i32> {
    for i in 0..8 {
        let path = format!("/sys/class/thermal/thermal_zone{i}/temp");
        if let Ok(raw) = fs::read_to_string(path) {
            if let Ok(milli) = raw.trim().parse::<i32>() {
                if milli > 10_000 && milli < 120_000 {
                    return Some((milli as f32 / 1000.0).round() as i32);
                }
            }
        }
    }
    None
}
