//! Kerangka window layer-shell Dynamic Island (Langkah 1: Idle <-> Expanded dummy).
use gtk::prelude::*;
use gtk::{Application, ApplicationWindow, Button, Label};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use std::cell::Cell;
use std::rc::Rc;

use super::state::IslandState;

pub fn build(app: &Application) -> ApplicationWindow {
    let (island, label) = super::widgets::compact::build();

    label.set_visible(false);
    // Dashboard Expanded: Media + Volume/Brightness + Power/Quick Toggle
    let dash = gtk::Box::new(gtk::Orientation::Vertical, 10);
    dash.add_css_class("island-dash");
    dash.set_visible(false);
    let media_lbl = Label::new(Some("Now Playing"));
    media_lbl.add_css_class("island-dash-title");
    media_lbl.set_halign(gtk::Align::Start);
    dash.append(&media_lbl);
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    for (icon, action) in [
        ("media-skip-backward-symbolic", "previous"),
        ("media-playback-start-symbolic", "play-pause"),
        ("media-skip-forward-symbolic", "next"),
    ] {
        let b = Button::builder()
            .child(&gtk::Image::builder().icon_name(icon).pixel_size(18).build())
            .css_classes(["dynamic-island-btn"])
            .build();
        b.connect_clicked(move |_| {
            let method = match action {
                "previous" => "Previous",
                "next" => "Next",
                _ => "PlayPause",
            };
            let _ = std::process::Command::new("sh").arg("-c").arg(format!(
                "for n in $(busctl --user list --no-legend | awk '/mpris/{{print $1}}'); do busctl --user call $n /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player {}; done",
                method
            )).spawn();
        });
        controls.append(&b);
    }
    controls.set_halign(gtk::Align::End);
    dash.append(&controls);
    for (icon, cmd) in [
        ("audio-volume-high-symbolic", "wpctl set-volume @DEFAULT_AUDIO_SINK@"),
        ("display-brightness-symbolic", "brightnessctl set"),
    ] {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&gtk::Image::builder().icon_name(icon).pixel_size(16).build());
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
        scale.set_value(50.0);
        scale.set_hexpand(true);
        scale.set_draw_value(false);
        let cmd_owned = cmd.to_string();
        scale.connect_value_changed(move |sc| {
            let v = sc.value() as i32;
            let arg = if cmd_owned.starts_with("wpctl") {
                format!("{}%", v)
            } else {
                format!("{}%", v)
            };
            let _ = std::process::Command::new("sh")
                .arg("-c")
                .arg(format!("{} {}", cmd_owned, arg))
                .spawn();
        });
        row.append(&scale);
        let pct = Label::new(Some("50%"));
        pct.add_css_class("island-dash-title");
        let pct_c = pct.clone();
        scale.connect_value_changed(move |sc| {
            pct_c.set_label(&format!("{}%", sc.value() as i32));
        });
        row.append(&pct);
        dash.append(&row);
    }
    let status = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let batt_pct = std::fs::read_to_string("/sys/class/power_supply/BAT0/capacity")
        .unwrap_or_else(|_| "?".into());
    let batt_status = std::fs::read_to_string("/sys/class/power_supply/BAT0/status")
        .unwrap_or_default();
    let batt = Label::new(Some(&format!(
        "🔋 {}% • {}",
        batt_pct.trim(),
        batt_status.trim()
    )));
    batt.add_css_class("island-dash-title");
    status.append(&batt);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    status.append(&spacer);
    for (icon, cmd) in [
        ("network-wireless-symbolic", "/home/bagus/dawnshell/target/release/dawnshell wifi"),
        ("bluetooth-symbolic", "/home/bagus/dawnshell/target/release/dawnshell control"),
        ("notifications-disabled-symbolic", "/home/bagus/dawnshell/target/release/dawnshell control"),
        ("emblem-system-symbolic", "/home/bagus/dawnshell/target/release/dawnshell settings"),
    ] {
        let b = Button::builder()
            .child(&gtk::Image::builder().icon_name(icon).pixel_size(16).build())
            .css_classes(["dynamic-island-btn"])
            .build();
        b.connect_clicked(move |btn| {
            let _ = btn;
            let _ = std::fs::OpenOptions::new().create(true).append(true)
                .open("/tmp/dawnshell-island.log")
                .map(|mut f| { use std::io::Write; let _ = writeln!(f, "toggle click: {}", cmd); });
            let _ = std::process::Command::new("sh").arg("-c").arg(cmd).spawn();
        });
        status.append(&b);
    }
    dash.append(&status);
    island.append(&dash);
    let viz = gtk::DrawingArea::new();
    viz.set_size_request(72, 18);
    viz.set_halign(gtk::Align::Center);
    viz.set_visible(false);
    let viz_t = Rc::new(Cell::new(0f64));
    {
        let viz_t2 = viz_t.clone();
        viz.set_draw_func(move |_, cr, w, h| {
            let t = viz_t2.get();
            cr.set_source_rgba(0.45, 0.42, 0.18, 1.0);
            let bars = 12;
            let bw = w as f64 / bars as f64;
            for i in 0..bars {
                let phase = t * 6.0 + i as f64 * 0.9;
                let amp = 0.35 + 0.65 * (phase.sin() * 0.5 + 0.5) * ((t * 2.3 + i as f64).cos() * 0.5 + 0.5);
                let bh = (h as f64 * amp).max(3.0);
                let x = i as f64 * bw + 1.0;
                let y = (h as f64 - bh) / 2.0;
                cr.rectangle(x, y, bw - 2.0, bh);
                let _ = cr.fill();
            }
        });
    }
    island.prepend(&viz);
    let viz_anim = viz.clone();
    let viz_t3 = viz_t.clone();
    gtk::glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
        if viz_anim.is_visible() {
            viz_t3.set(viz_t3.get() + 0.016);
            viz_anim.queue_draw();
        }
        gtk::glib::ControlFlow::Continue
    });
    let dash_hover = dash.clone();
    let expanded = Rc::new(Cell::new(false));
    {
        // Morph halus: interpolasi ukuran per frame 280ms easeOutCubic
        let anim = Rc::new(Cell::new(0u64));
        let animate = {
            let island_a = island.clone();
            let anim_a = anim.clone();
            move |target: IslandState| {
                let gen = anim_a.get() + 1;
                anim_a.set(gen);
                let (tw, th) = target.size();
                let (sw, sh) = (island_a.width().max(1), island_a.height().max(1));
                let start = std::time::Instant::now();
                let island_t = island_a.clone();
                let anim_t = anim_a.clone();
                gtk::glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
                    if anim_t.get() != gen {
                        return gtk::glib::ControlFlow::Break;
                    }
                    let t = (start.elapsed().as_millis() as f64 / 280.0).min(1.0);
                    let e = 1.0 - (1.0 - t).powi(3);
                    let w = sw as f64 + (tw - sw) as f64 * e;
                    let h = sh as f64 + (th - sh) as f64 * e;
                    island_t.set_size_request(w as i32, h as i32);
                    if t >= 1.0 {
                        gtk::glib::ControlFlow::Break
                    } else {
                        gtk::glib::ControlFlow::Continue
                    }
                });
            }
        };
        let island_h = island.clone();
        let animate_in = animate.clone();
        let hover = gtk::EventControllerMotion::new(); hover.set_propagation_phase(gtk::PropagationPhase::Capture);
        let dash_in = dash_hover.clone();
        let expanded_in = expanded.clone();
        let viz_in = viz.clone();
        let label_in = label.clone();
        hover.connect_enter(move |_, _, _| {
            let _ = std::fs::OpenOptions::new().create(true).append(true)
                .open("/tmp/dawnshell-island.log")
                .map(|mut f| { use std::io::Write; let _ = writeln!(f, "hover enter"); });
            expanded_in.set(true);
            dash_in.set_visible(true);
            viz_in.set_visible(false);
            label_in.set_visible(false);
            island_h.add_css_class("expanded");
            animate_in(IslandState::Expanded);
        });
        let island_h2 = island.clone();
        let expanded_out = expanded.clone();
        hover.connect_leave(move |_| {
            expanded_out.set(false);
            dash_hover.set_visible(false);
            island_h2.remove_css_class("expanded");
            animate(IslandState::Idle);
        });
        island.add_controller(hover);
    }
    let (w, h) = IslandState::Idle.size();
    island.set_size_request(w, h);

    // Ears: rounded keluar (cekung) di pojok atas kiri/kanan notch
    let ear = |flip: bool| {
        let da = gtk::DrawingArea::new();
        da.set_size_request(18, 18);
        da.set_valign(gtk::Align::Start);
        da.set_draw_func(move |_, cr, w, h| {
            let c = gtk::gdk::RGBA::parse("#2a2a30").unwrap();
            cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, 1.0);
            if flip {
                // ear kiri: lengkung cekung dari (0,0) ke (w,h)
                cr.move_to(0.0, 0.0);
                cr.arc(0.0, h as f64, w as f64, -std::f64::consts::FRAC_PI_2, 0.0);
                cr.line_to(w as f64, 0.0);
            } else {
                // ear kanan: cermin
                cr.move_to(w as f64, 0.0);
                cr.arc_negative(w as f64, h as f64, w as f64, -std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
                cr.line_to(0.0, 0.0);
            }
            cr.close_path();
            let _ = cr.fill();
            let _ = h;
        });
        da
    };
    let outer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    outer.set_halign(gtk::Align::Center);
    outer.append(&ear(true));
    outer.append(&island);
    outer.append(&ear(false));

    {
        let label_m = label.clone();
        let viz_m = viz.clone();
        let media_m = media_lbl.clone();
        let expanded_m = expanded.clone();
        gtk::glib::timeout_add_local(std::time::Duration::from_millis(400), move || {
            let out = std::process::Command::new("sh")
                .arg("-c")
                .arg("for n in $(busctl --user list --no-legend | awk '/mpris/{print $1}'); do st=$(busctl --user get-property $n /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player PlaybackStatus 2>/dev/null); if echo \"$st\" | grep -q Playing; then t=$(busctl --user --json=short get-property $n /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player Metadata 2>/dev/null); echo \"Playing|$t\"; exit; fi; done")
                .output();
            if let Ok(o) = out {
                let text = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if let Some((status, title)) = text.split_once('|') {
                    let title = title
                        .split("\"xesam:title\"")
                        .nth(1)
                        .and_then(|r| r.split("\"data\":\"").nth(1))
                        .and_then(|r| r.split('"').next())
                        .unwrap_or(title);
                    if status == "Playing" && !title.is_empty() {
                        label_m.set_label(title);
                        media_m.set_label(title);
                        if !expanded_m.get() {
                            label_m.set_visible(true);
                            viz_m.set_visible(true);
                        }
                        return gtk::glib::ControlFlow::Continue;
                    }
                }
            }
            let hour = gtk::glib::DateTime::now_local()
                .map(|d| d.hour())
                .unwrap_or(12);
            let greet = match hour {
                4..=10 => "Selamat pagi",
                11..=14 => "Selamat siang",
                15..=18 => "Selamat sore",
                _ => "Selamat malam",
            };
            label_m.set_label(greet);
            label_m.set_visible(true);
            viz_m.set_visible(false);
            gtk::glib::ControlFlow::Continue
        });
    }
    let window = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .resizable(false)
        .child(&outer)
        .build();
    window.init_layer_shell();
    window.set_namespace("dawnshell-island");
    window.set_layer(Layer::Overlay);
    window.set_anchor(Edge::Top, true);
    window.set_margin(Edge::Top, 0);
    window.set_exclusive_zone(-1);
    window.set_keyboard_mode(gtk4_layer_shell::KeyboardMode::None);
    window
}
