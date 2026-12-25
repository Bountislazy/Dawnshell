use crate::motion;
use crate::widgets::battery::{draw_battery, BatteryState};
use gtk::prelude::*;
use gtk::{Align, Box, DrawingArea, Grid, Image, Label, Orientation, ProgressBar};
use std::cell::Cell;
use std::fs;
use std::rc::Rc;

pub(super) struct MonitorRefs {
    cpu_bar: ProgressBar,
    cpu_val: Label,
    ram_bar: ProgressBar,
    ram_val: Label,
    bat_card: Box,
    bat_bar: ProgressBar,
    bat_val: Label,
    bat_icon: DrawingArea,
    bat_state: Rc<Cell<BatteryState>>,
    uptime_val: Label,
    prev_cpu: Cell<(u64, u64)>,
}


pub(super) fn build_monitor_tab() -> (Box, MonitorRefs) {
    let page = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(16)
        .vexpand(false)
        .margin_top(6)
        .margin_bottom(6)
        .build();

    let grid = Grid::builder()
        .column_homogeneous(true)
        .row_homogeneous(true)
        .column_spacing(16)
        .row_spacing(16)
        .build();

    let make_card = |icon: gtk::Widget, title: &str| {
        let card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .css_classes(["cc-mon-card"])
            .build();
        let top = Box::new(Orientation::Horizontal, 8);
        top.set_valign(Align::Center);
        top.append(&icon);
        top.append(
            &Label::builder()
                .label(title)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(10)
                .hexpand(true)
                .halign(Align::Start)
                .css_classes(["cc-tile-title"])
                .build(),
        );
        let val = Label::builder()
            .label("--")
            .css_classes(["cc-mon-val"])
            .build();
        top.append(&val);
        let bar = ProgressBar::builder()
            .fraction(0.0)
            .css_classes(["battery-level-bar"])
            .build();
        card.append(&top);
        card.append(&bar);
        (card, bar, val)
    };

    let sym = |name: &str| -> gtk::Widget {
        Image::builder()
            .icon_name(name)
            .pixel_size(16)
            .build()
            .upcast()
    };

    let (cpu_card, cpu_bar, cpu_val) = make_card(sym("cpu-symbolic"), "CPU Usage");
    let (ram_card, ram_bar, ram_val) = make_card(sym("drive-harddisk-symbolic"), "Memory (RAM)");

    let bat_state = Rc::new(Cell::new(BatteryState {
        capacity: 0,
        charging: false,
    }));
    let bat_icon = DrawingArea::builder()
        .content_width(34)
        .content_height(21)
        .valign(Align::Center)
        .css_classes(["cc-mon-bat-icon"])
        .build();
    {
        let st = bat_state.clone();
        bat_icon.set_draw_func(move |area, cr, w, h| {
            draw_battery(area, cr, w, h, st.get());
        });
    }
    let (bat_card, bat_bar, bat_val) = make_card(bat_icon.clone().upcast(), "Battery");

    let up_card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(8)
        .css_classes(["cc-mon-card"])
        .build();
    let up_top = Box::new(Orientation::Horizontal, 8);
    up_top.append(
        &Image::builder()
            .icon_name("preferences-system-time-symbolic")
            .pixel_size(16)
            .build(),
    );
    up_top.append(
        &Label::builder()
            .label("System Uptime")
            .halign(Align::Start)
            .css_classes(["cc-tile-title"])
            .build(),
    );
    let uptime_val = Label::builder()
        .label("--")
        .halign(Align::Start)
        .css_classes(["cc-mon-big"])
        .build();
    up_card.append(&up_top);
    up_card.append(&uptime_val);

    grid.attach(&cpu_card, 0, 0, 1, 1);
    grid.attach(&ram_card, 1, 0, 1, 1);
    grid.attach(&bat_card, 0, 1, 1, 1);
    grid.attach(&up_card, 1, 1, 1, 1);
    page.append(&grid);

    let refs = MonitorRefs {
        cpu_bar,
        cpu_val,
        ram_bar,
        ram_val,
        bat_card: bat_card.clone(),
        bat_bar,
        bat_val,
        bat_icon,
        bat_state,
        uptime_val,
        prev_cpu: Cell::new(read_cpu_totals()),
    };
    (page, refs)
}

pub(super) fn update_monitor_ui(mon: &MonitorRefs) {
    let (idle, total) = read_cpu_totals();
    let (p_idle, p_total) = mon.prev_cpu.replace((idle, total));
    let dt = total.saturating_sub(p_total);
    let di = idle.saturating_sub(p_idle);
    let cpu_pct = if dt > 0 {
        ((dt.saturating_sub(di)) as f64 / dt as f64 * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    mon.cpu_bar.set_fraction(cpu_pct / 100.0);
    mon.cpu_val.set_label(&format!("{cpu_pct:.0}%"));

    if let Some((used_mb, total_mb)) = read_mem_mb() {
        let frac = (used_mb as f64 / total_mb.max(1) as f64).clamp(0.0, 1.0);
        mon.ram_bar.set_fraction(frac);
        mon.ram_val.set_label(&format!(
            "{:.1} / {:.1} GiB",
            used_mb as f64 / 1024.0,
            total_mb as f64 / 1024.0
        ));
    }

    if let Some((cap, charging)) = read_battery_info() {
        let low = !charging && cap <= 20;
        mon.bat_state.set(BatteryState {
            capacity: cap,
            charging,
        });
        mon.bat_icon.queue_draw();
        motion::set_class(&mon.bat_card, "charging", charging);
        motion::set_class(&mon.bat_card, "low", low);
        motion::set_class(&mon.bat_bar, "charging", charging);
        motion::set_class(&mon.bat_bar, "low", low);
        mon.bat_bar.set_fraction(cap as f64 / 100.0);
        mon.bat_val.set_label(&if charging {
            format!("{cap}% · Charging")
        } else {
            format!("{cap}%")
        });
    } else {
        mon.bat_state.set(BatteryState {
            capacity: 0,
            charging: false,
        });
        mon.bat_icon.queue_draw();
        motion::set_class(&mon.bat_card, "charging", false);
        motion::set_class(&mon.bat_card, "low", false);
        motion::set_class(&mon.bat_bar, "charging", false);
        motion::set_class(&mon.bat_bar, "low", false);
        mon.bat_bar.set_fraction(0.0);
        mon.bat_val.set_label("AC");
    }

    mon.uptime_val.set_label(&read_uptime());
}


pub(super) fn read_uptime() -> String {
    let secs: u64 = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|v| v as u64)
        .unwrap_or(0);
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{m} min")
    }
}

fn read_cpu_totals() -> (u64, u64) {
    let Ok(text) = fs::read_to_string("/proc/stat") else {
        return (0, 0);
    };
    let Some(line) = text.lines().next() else {
        return (0, 0);
    };
    let vals: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    if vals.len() < 4 {
        return (0, 0);
    }
    let idle = vals[3] + vals.get(4).copied().unwrap_or(0);
    let total: u64 = vals.iter().sum();
    (idle, total)
}

fn read_mem_mb() -> Option<(u64, u64)> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let mut total = 0u64;
    let mut avail = 0u64;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = rest.split_whitespace().next()?.parse().ok()?;
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail = rest.split_whitespace().next()?.parse().ok()?;
        }
    }
    if total == 0 {
        return None;
    }
    Some((total.saturating_sub(avail) / 1024, total / 1024))
}

fn read_battery_info() -> Option<(i32, bool)> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with("BAT") {
            let path = entry.path();
            let cap = fs::read_to_string(path.join("capacity"))
                .ok()?
                .trim()
                .parse::<i32>()
                .ok()?
                .clamp(0, 100);
            let charging = fs::read_to_string(path.join("status"))
                .map(|s| s.trim() == "Charging")
                .unwrap_or(false);
            return Some((cap, charging));
        }
    }
    None
}

