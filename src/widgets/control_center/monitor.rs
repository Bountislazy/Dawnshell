use crate::motion;
use crate::widgets::battery::{draw_battery, BatteryState};
use gtk::prelude::*;
use gtk::{cairo, Align, Box, DrawingArea, Grid, Image, Label, Orientation, ProgressBar};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::rc::Rc;
use std::time::Instant;

const HISTORY_LEN: usize = 32;

pub(super) struct MonitorRefs {
    cpu_val: Label,
    cpu_sub: Label,
    cpu_hist: Rc<RefCell<VecDeque<f64>>>,
    cpu_graph: DrawingArea,

    ram_val: Label,
    ram_sub: Label,
    ram_hist: Rc<RefCell<VecDeque<f64>>>,
    ram_graph: DrawingArea,

    net_val: Label,
    net_sub: Label,
    net_rx_hist: Rc<RefCell<VecDeque<f64>>>,
    net_tx_hist: Rc<RefCell<VecDeque<f64>>>,
    net_graph: DrawingArea,
    prev_net: Cell<(u64, u64)>,
    prev_time: Cell<Option<Instant>>,

    bat_card: Box,
    bat_bar: ProgressBar,
    bat_val: Label,
    bat_sub: Label,
    bat_icon: DrawingArea,
    bat_state: Rc<Cell<BatteryState>>,

    uptime_val: Label,
    uptime_sub: Label,

    stat_procs: Label,
    stat_load: Label,
    stat_swap: Label,

    prev_cpu: Cell<(u64, u64)>,
}

fn new_history() -> Rc<RefCell<VecDeque<f64>>> {
    let mut dq = VecDeque::with_capacity(HISTORY_LEN);
    dq.resize(HISTORY_LEN, 0.0);
    Rc::new(RefCell::new(dq))
}

fn push_history(hist: &RefCell<VecDeque<f64>>, val: f64) {
    let mut dq = hist.borrow_mut();
    if dq.len() >= HISTORY_LEN {
        dq.pop_front();
    }
    dq.push_back(val);
}

/// Gambar grafik area bergaya Windows Task Manager (grid tipis + garis halus + fill tonal).
fn draw_perf_graph(
    area: &DrawingArea,
    cr: &cairo::Context,
    w: i32,
    h: i32,
    primary: &VecDeque<f64>,
    secondary: Option<&VecDeque<f64>>,
    max_val: f64,
    grid_rows: i32,
    grid_cols: i32,
) {
    let wf = w as f64;
    let hf = h as f64;
    if wf < 4.0 || hf < 4.0 {
        return;
    }

    let c = area.color();
    let (r, g, b) = (c.red() as f64, c.green() as f64, c.blue() as f64);
    let pad = 1.0;
    let iw = (wf - pad * 2.0).max(1.0);
    let ih = (hf - pad * 2.0).max(1.0);
    let rad = 8.0_f64.min(ih * 0.25);

    // Clip rounded rect agar grafik menyatu rapi di dalam kartu
    let rounded = |cr: &cairo::Context| {
        cr.new_sub_path();
        cr.arc(wf - rad, rad, rad, -std::f64::consts::FRAC_PI_2, 0.0);
        cr.arc(wf - rad, hf - rad, rad, 0.0, std::f64::consts::FRAC_PI_2);
        cr.arc(
            rad,
            hf - rad,
            rad,
            std::f64::consts::FRAC_PI_2,
            std::f64::consts::PI,
        );
        cr.arc(
            rad,
            rad,
            rad,
            std::f64::consts::PI,
            3.0 * std::f64::consts::FRAC_PI_2,
        );
        cr.close_path();
    };

    cr.save().ok();
    rounded(cr);
    cr.clip();

    // Latar belakang sangat lembut
    cr.set_source_rgba(r, g, b, 0.055);
    cr.paint().ok();

    // Grid garis horizontal & vertikal ala Task Manager
    cr.set_line_width(0.8);
    cr.set_source_rgba(r, g, b, 0.14);
    for i in 1..grid_rows {
        let y = pad + ih * (i as f64 / grid_rows as f64);
        cr.move_to(0.0, y);
        cr.line_to(wf, y);
    }
    for i in 1..grid_cols {
        let x = pad + iw * (i as f64 / grid_cols as f64);
        cr.move_to(x, 0.0);
        cr.line_to(x, hf);
    }
    cr.stroke().ok();

    let denom = max_val.max(1e-6);
    let trace_line = |cr: &cairo::Context, data: &VecDeque<f64>, fill: bool, stroke_alpha: f64| {
        let n = data.len();
        if n < 2 {
            return;
        }
        let step = iw / (n - 1) as f64;
        let pt = |i: usize| -> (f64, f64) {
            let v = (data[i] / denom).clamp(0.0, 1.0);
            let x = pad + i as f64 * step;
            let y = pad + ih * (1.0 - v);
            (x, y)
        };

        if fill {
            cr.new_path();
            cr.move_to(pad, pad + ih);
            let (x0, y0) = pt(0);
            cr.line_to(x0, y0);
            for i in 1..n {
                let (xp, yp) = pt(i - 1);
                let (xc, yc) = pt(i);
                let mx = (xp + xc) * 0.5;
                cr.curve_to(mx, yp, mx, yc, xc, yc);
            }
            cr.line_to(pad + iw, pad + ih);
            cr.close_path();

            let grad = cairo::LinearGradient::new(0.0, pad, 0.0, pad + ih);
            grad.add_color_stop_rgba(0.0, r, g, b, 0.30);
            grad.add_color_stop_rgba(1.0, r, g, b, 0.03);
            cr.set_source(&grad).ok();
            cr.fill().ok();
        }

        cr.new_path();
        let (x0, y0) = pt(0);
        cr.move_to(x0, y0);
        for i in 1..n {
            let (xp, yp) = pt(i - 1);
            let (xc, yc) = pt(i);
            let mx = (xp + xc) * 0.5;
            cr.curve_to(mx, yp, mx, yc, xc, yc);
        }
        cr.set_source_rgba(r, g, b, stroke_alpha);
        cr.set_line_width(if fill { 1.8 } else { 1.25 });
        if !fill {
            cr.set_dash(&[3.0, 2.5], 0.0);
        }
        cr.stroke().ok();
        if !fill {
            cr.set_dash(&[], 0.0);
        }

        // Titik aktif datar di ujung kanan (tanpa glow)
        if fill {
            let (lx, ly) = pt(n - 1);
            cr.set_source_rgba(r, g, b, 0.95);
            cr.arc(lx, ly, 2.6, 0.0, std::f64::consts::TAU);
            cr.fill().ok();
        }
    };

    if let Some(sec) = secondary {
        trace_line(cr, sec, false, 0.55);
    }
    trace_line(cr, primary, true, 0.95);

    cr.restore().ok();

    // Bingkai tipis di sekitar kotak grafik
    rounded(cr);
    cr.set_source_rgba(r, g, b, 0.22);
    cr.set_line_width(1.0);
    cr.stroke().ok();
}

pub(super) fn build_monitor_tab() -> (Box, MonitorRefs) {
    let page = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(8)
        .vexpand(false)
        .hexpand(true)
        .margin_top(4)
        .margin_bottom(4)
        .build();

    let sym = |name: &str| -> Image {
        Image::builder()
            .icon_name(name)
            .pixel_size(14)
            .css_classes(["cc-mon-icon"])
            .build()
    };

    // === 1. HERO CARD: CPU Performance (ala Windows Task Manager) ===
    let cpu_card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(8)
        .hexpand(true)
        .css_classes(["cc-mon-card", "cc-mon-hero"])
        .build();

    let cpu_head = Box::new(Orientation::Horizontal, 8);
    cpu_head.set_valign(Align::Center);
    cpu_head.append(&sym("computer-symbolic"));

    let cpu_title_col = Box::new(Orientation::Vertical, 0);
    cpu_title_col.set_hexpand(true);
    cpu_title_col.append(
        &Label::builder()
            .label("CPU")
            .halign(Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["cc-mon-title"])
            .build(),
    );
    let cores = read_cpu_cores();
    let cpu_sub = Label::builder()
        .label(format!("{cores} cores"))
        .halign(Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["cc-mon-sub"])
        .build();
    cpu_title_col.append(&cpu_sub);
    cpu_head.append(&cpu_title_col);

    let cpu_val = Label::builder()
        .label("0%")
        .halign(Align::End)
        .css_classes(["cc-mon-pill"])
        .build();
    cpu_head.append(&cpu_val);

    let cpu_hist = new_history();
    let cpu_graph = DrawingArea::builder()
        .content_height(78)
        .hexpand(true)
        .css_classes(["cc-mon-graph", "cc-mon-accent"])
        .build();
    {
        let h = cpu_hist.clone();
        cpu_graph.set_draw_func(move |area, cr, w, hh| {
            draw_perf_graph(area, cr, w, hh, &h.borrow(), None, 100.0, 4, 8);
        });
    }

    cpu_card.append(&cpu_head);
    cpu_card.append(&cpu_graph);
    page.append(&cpu_card);

    // === 2. GRID 2×2 KOMPAK: RAM, Network, Battery, Uptime ===
    let grid = Grid::builder()
        .column_homogeneous(true)
        .row_homogeneous(false)
        .column_spacing(8)
        .row_spacing(8)
        .hexpand(true)
        .build();

    // -- Card: Memory (RAM) --
    let ram_card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(6)
        .hexpand(true)
        .css_classes(["cc-mon-card", "cc-mon-tile"])
        .build();
    let ram_top = Box::new(Orientation::Horizontal, 6);
    ram_top.set_valign(Align::Center);
    ram_top.append(&sym("drive-harddisk-symbolic"));
    ram_top.append(
        &Label::builder()
            .label("Memory")
            .hexpand(true)
            .halign(Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["cc-mon-title"])
            .build(),
    );
    let ram_val = Label::builder()
        .label("0%")
        .halign(Align::End)
        .css_classes(["cc-mon-val", "cc-mon-green"])
        .build();
    ram_top.append(&ram_val);

    let ram_hist = new_history();
    let ram_graph = DrawingArea::builder()
        .content_height(46)
        .hexpand(true)
        .css_classes(["cc-mon-graph", "cc-mon-green"])
        .build();
    {
        let h = ram_hist.clone();
        ram_graph.set_draw_func(move |area, cr, w, hh| {
            draw_perf_graph(area, cr, w, hh, &h.borrow(), None, 100.0, 3, 5);
        });
    }
    let ram_sub = Label::builder()
        .label("-- / -- GiB")
        .halign(Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["cc-mon-sub"])
        .build();
    ram_card.append(&ram_top);
    ram_card.append(&ram_graph);
    ram_card.append(&ram_sub);

    // -- Card: Network (Download solid, Upload dashed) --
    let net_card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(6)
        .hexpand(true)
        .css_classes(["cc-mon-card", "cc-mon-tile"])
        .build();
    let net_top = Box::new(Orientation::Horizontal, 6);
    net_top.set_valign(Align::Center);
    net_top.append(&sym("network-wireless-symbolic"));
    net_top.append(
        &Label::builder()
            .label("Network")
            .hexpand(true)
            .halign(Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["cc-mon-title"])
            .build(),
    );
    let net_val = Label::builder()
        .label("0 KB/s")
        .halign(Align::End)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["cc-mon-val"])
        .build();
    net_top.append(&net_val);

    let net_rx_hist = new_history();
    let net_tx_hist = new_history();
    let net_graph = DrawingArea::builder()
        .content_height(46)
        .hexpand(true)
        .css_classes(["cc-mon-graph", "cc-mon-accent"])
        .build();
    {
        let rx = net_rx_hist.clone();
        let tx = net_tx_hist.clone();
        net_graph.set_draw_func(move |area, cr, w, hh| {
            let rx_b = rx.borrow();
            let tx_b = tx.borrow();
            let peak = rx_b
                .iter()
                .chain(tx_b.iter())
                .copied()
                .fold(64.0_f64, f64::max);
            draw_perf_graph(area, cr, w, hh, &rx_b, Some(&tx_b), peak * 1.15, 3, 5);
        });
    }
    let net_sub = Label::builder()
        .label("↓ 0  ↑ 0")
        .halign(Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["cc-mon-sub"])
        .build();
    net_card.append(&net_top);
    net_card.append(&net_graph);
    net_card.append(&net_sub);

    // -- Card: Battery --
    let bat_card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(6)
        .hexpand(true)
        .css_classes(["cc-mon-card", "cc-mon-tile"])
        .build();
    let bat_state = Rc::new(Cell::new(BatteryState {
        capacity: 0,
        charging: false,
    }));
    let bat_icon = DrawingArea::builder()
        .content_width(24)
        .content_height(15)
        .valign(Align::Center)
        .css_classes(["cc-mon-bat-icon"])
        .build();
    {
        let st = bat_state.clone();
        bat_icon.set_draw_func(move |area, cr, w, h| {
            draw_battery(area, cr, w, h, st.get());
        });
    }
    let bat_top = Box::new(Orientation::Horizontal, 6);
    bat_top.set_valign(Align::Center);
    bat_top.append(&bat_icon);
    bat_top.append(
        &Label::builder()
            .label("Battery")
            .hexpand(true)
            .halign(Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["cc-mon-title"])
            .build(),
    );
    let bat_val = Label::builder()
        .label("--")
        .halign(Align::End)
        .css_classes(["cc-mon-val"])
        .build();
    bat_top.append(&bat_val);

    let bat_bar = ProgressBar::builder()
        .fraction(0.0)
        .hexpand(true)
        .css_classes(["battery-level-bar", "cc-mon-bar"])
        .build();
    let bat_sub = Label::builder()
        .label("Checking…")
        .halign(Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["cc-mon-sub"])
        .build();
    bat_card.append(&bat_top);
    bat_card.append(&bat_bar);
    bat_card.append(&bat_sub);

    // -- Card: Uptime --
    let up_card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(4)
        .hexpand(true)
        .css_classes(["cc-mon-card", "cc-mon-tile"])
        .build();
    let up_top = Box::new(Orientation::Horizontal, 6);
    up_top.set_valign(Align::Center);
    up_top.append(&sym("preferences-system-time-symbolic"));
    up_top.append(
        &Label::builder()
            .label("Uptime")
            .hexpand(true)
            .halign(Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["cc-mon-title"])
            .build(),
    );
    let uptime_val = Label::builder()
        .label("--")
        .halign(Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["cc-mon-big"])
        .build();
    let uptime_sub = Label::builder()
        .label("Active session")
        .halign(Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["cc-mon-sub"])
        .build();
    up_card.append(&up_top);
    up_card.append(&uptime_val);
    up_card.append(&uptime_sub);

    grid.attach(&ram_card, 0, 0, 1, 1);
    grid.attach(&net_card, 1, 0, 1, 1);
    grid.attach(&bat_card, 0, 1, 1, 1);
    grid.attach(&up_card, 1, 1, 1, 1);
    page.append(&grid);

    // === 3. QUICK STATS STRIP (ala baris bawah Task Manager) ===
    let strip = Box::builder()
        .orientation(Orientation::Horizontal)
        .homogeneous(true)
        .spacing(6)
        .hexpand(true)
        .css_classes(["cc-mon-card", "cc-mon-strip"])
        .build();

    let make_stat = |label: &str| {
        let col = Box::new(Orientation::Vertical, 1);
        col.set_halign(Align::Center);
        let k = Label::builder()
            .label(label)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["cc-mon-stat-k"])
            .build();
        let v = Label::builder()
            .label("--")
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["cc-mon-stat-v"])
            .build();
        col.append(&k);
        col.append(&v);
        (col, v)
    };

    let (p_col, stat_procs) = make_stat("Processes");
    let (l_col, stat_load) = make_stat("Load Avg");
    let (s_col, stat_swap) = make_stat("Swap");
    strip.append(&p_col);
    strip.append(&l_col);
    strip.append(&s_col);
    page.append(&strip);

    let refs = MonitorRefs {
        cpu_val,
        cpu_sub,
        cpu_hist,
        cpu_graph,
        ram_val,
        ram_sub,
        ram_hist,
        ram_graph,
        net_val,
        net_sub,
        net_rx_hist,
        net_tx_hist,
        net_graph,
        prev_net: Cell::new(read_net_bytes()),
        prev_time: Cell::new(Some(Instant::now())),
        bat_card,
        bat_bar,
        bat_val,
        bat_sub,
        bat_icon,
        bat_state,
        uptime_val,
        uptime_sub,
        stat_procs,
        stat_load,
        stat_swap,
        prev_cpu: Cell::new(read_cpu_totals()),
    };
    (page, refs)
}

pub(super) fn update_monitor_ui(mon: &MonitorRefs) {
    let now = Instant::now();
    let elapsed = mon
        .prev_time
        .replace(Some(now))
        .map(|t| now.duration_since(t).as_secs_f64())
        .unwrap_or(1.5)
        .max(0.2);

    // CPU
    let (idle, total) = read_cpu_totals();
    let (p_idle, p_total) = mon.prev_cpu.replace((idle, total));
    let dt = total.saturating_sub(p_total);
    let di = idle.saturating_sub(p_idle);
    let cpu_pct = if dt > 0 {
        ((dt.saturating_sub(di)) as f64 / dt as f64 * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    push_history(&mon.cpu_hist, cpu_pct);
    mon.cpu_graph.queue_draw();
    mon.cpu_val.set_label(&format!("{cpu_pct:.0}%"));
    let cores = read_cpu_cores();
    if let Some(ghz) = read_cpu_ghz() {
        mon.cpu_sub
            .set_label(&format!("{cores} cores · {ghz:.2} GHz"));
    } else {
        mon.cpu_sub.set_label(&format!("{cores} cores"));
    }

    // Memory & Swap
    if let Some((used_mb, total_mb, swap_used, swap_total)) = read_mem_and_swap_mb() {
        let pct = (used_mb as f64 / total_mb.max(1) as f64 * 100.0).clamp(0.0, 100.0);
        push_history(&mon.ram_hist, pct);
        mon.ram_graph.queue_draw();
        mon.ram_val.set_label(&format!("{pct:.0}%"));
        mon.ram_sub.set_label(&format!(
            "{:.1} / {:.1} GiB",
            used_mb as f64 / 1024.0,
            total_mb as f64 / 1024.0
        ));
        if swap_total > 0 {
            mon.stat_swap.set_label(&format!(
                "{:.1}/{:.1}G",
                swap_used as f64 / 1024.0,
                swap_total as f64 / 1024.0
            ));
        } else {
            mon.stat_swap.set_label("Off");
        }
    }

    // Network (KB/s)
    let (rx_now, tx_now) = read_net_bytes();
    let (rx_prev, tx_prev) = mon.prev_net.replace((rx_now, tx_now));
    let rx_kbps = rx_now.saturating_sub(rx_prev) as f64 / 1024.0 / elapsed;
    let tx_kbps = tx_now.saturating_sub(tx_prev) as f64 / 1024.0 / elapsed;
    push_history(&mon.net_rx_hist, rx_kbps);
    push_history(&mon.net_tx_hist, tx_kbps);
    mon.net_graph.queue_draw();
    mon.net_val.set_label(&fmt_rate(rx_kbps));
    mon.net_sub.set_label(&format!(
        "↓ {} · ↑ {}",
        fmt_rate(rx_kbps),
        fmt_rate(tx_kbps)
    ));

    // Battery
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
        mon.bat_val.set_label(&format!("{cap}%"));
        mon.bat_sub.set_label(if charging {
            "Charging"
        } else if low {
            "Low battery"
        } else {
            "Discharging"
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
        mon.bat_sub.set_label("Plugged in");
    }

    // Uptime & Load / Processes
    mon.uptime_val.set_label(&read_uptime());
    if let Some((load1, load5, procs)) = read_loadavg() {
        mon.uptime_sub.set_label(&format!("Load {load1}"));
        mon.stat_load.set_label(&format!("{load1} / {load5}"));
        mon.stat_procs.set_label(&procs);
    }
}

fn fmt_rate(kbps: f64) -> String {
    if kbps >= 1024.0 {
        format!("{:.1}M/s", kbps / 1024.0)
    } else {
        format!("{kbps:.0}K/s")
    }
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
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

fn read_cpu_cores() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
}

fn read_cpu_ghz() -> Option<f64> {
    let text = fs::read_to_string("/proc/cpuinfo").ok()?;
    let mut sum = 0.0_f64;
    let mut count = 0usize;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("cpu MHz") {
            if let Some(val) = rest
                .split(':')
                .nth(1)
                .and_then(|v| v.trim().parse::<f64>().ok())
            {
                sum += val;
                count += 1;
            }
        }
    }
    if count == 0 {
        None
    } else {
        Some((sum / count as f64) / 1000.0)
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

fn read_mem_and_swap_mb() -> Option<(u64, u64, u64, u64)> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let mut total = 0u64;
    let mut avail = 0u64;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = rest.split_whitespace().next()?.parse().ok()?;
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail = rest.split_whitespace().next()?.parse().ok()?;
        } else if let Some(rest) = line.strip_prefix("SwapTotal:") {
            swap_total = rest.split_whitespace().next()?.parse().ok()?;
        } else if let Some(rest) = line.strip_prefix("SwapFree:") {
            swap_free = rest.split_whitespace().next()?.parse().ok()?;
        }
    }
    if total == 0 {
        return None;
    }
    Some((
        total.saturating_sub(avail) / 1024,
        total / 1024,
        swap_total.saturating_sub(swap_free) / 1024,
        swap_total / 1024,
    ))
}

fn read_net_bytes() -> (u64, u64) {
    let Ok(text) = fs::read_to_string("/proc/net/dev") else {
        return (0, 0);
    };
    let mut rx = 0u64;
    let mut tx = 0u64;
    for line in text.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface.trim();
        if iface == "lo" {
            continue;
        }
        let cols: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|s| s.parse::<u64>().ok())
            .collect();
        if cols.len() >= 9 {
            rx = rx.saturating_add(cols[0]);
            tx = tx.saturating_add(cols[8]);
        }
    }
    (rx, tx)
}

fn read_loadavg() -> Option<(String, String, String)> {
    let text = fs::read_to_string("/proc/loadavg").ok()?;
    let parts: Vec<&str> = text.split_whitespace().collect();
    if parts.len() < 4 {
        return None;
    }
    let procs = parts[3].split('/').nth(1).unwrap_or(parts[3]).to_string();
    Some((parts[0].to_string(), parts[1].to_string(), procs))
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
