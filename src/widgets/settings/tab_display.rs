use super::row::{
    build_row, make_tab_page, section_heading, tab_header, RowSpec, SettingsBlob, SettingsCtx,
};
use crate::motion;
use gtk::prelude::*;
use gtk::{glib, Align, Box, Button, Label, Orientation, ScrolledWindow, Switch};
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::thread;

pub const ID: &str = "display";
pub const TITLE: &str = "Display & Input";
pub const ICON: &str = "video-display-symbolic";

const SCALES: [(&str, f64); 6] = [
    ("80%", 0.8),
    ("90%", 0.9),
    ("100%", 1.0),
    ("110%", 1.1),
    ("125%", 1.25),
    ("150%", 1.5),
];

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Skala tampilan monitor dan perilaku touchpad Umbriel. Perubahan diterapkan langsung dan tersimpan permanen.",
    ));

    // --- Display scale ---
    body.append(&section_heading("Display"));
    let mut display_blob = SettingsBlob::new();
    let output = primary_output();
    let initial_scale = current_scale(&output);

    let chips = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(2)
        .valign(Align::Center)
        .css_classes(["sp-chip-group"])
        .build();
    let mut chip_buttons: Vec<(f64, Button)> = Vec::new();
    for (label, scale) in SCALES {
        let btn = Button::builder()
            .label(label)
            .can_focus(false)
            .css_classes(["sp-chip"])
            .build();
        motion::set_class(&btn, "active", (scale - initial_scale).abs() < 0.01);
        chips.append(&btn);
        chip_buttons.push((scale, btn));
    }
    let chips_ref = Rc::new(chip_buttons);
    for (scale, btn) in chips_ref.iter() {
        let scale = *scale;
        let output_c = output.clone();
        let all = chips_ref.clone();
        btn.connect_clicked(move |_| {
            apply_scale(&output_c, scale);
            for (s, b) in all.iter() {
                motion::set_class(b, "active", (*s - scale).abs() < 0.01);
            }
        });
    }
    {
        let out_sync = output.clone();
        let all_sync = chips_ref.clone();
        ctx.on_sync(move |_| {
            let cur = current_scale(&out_sync);
            for (s, b) in all_sync.iter() {
                motion::set_class(b, "active", (*s - cur).abs() < 0.01);
            }
        });
    }

    let (r_scale, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Display",
            icon: "video-display-symbolic",
            title: "Skala Tampilan",
            desc: "Mengatur fractional scaling seluruh jendela & UI shell (disimpan ke config.toml Umbriel).",
            keywords: "display scale skala tampilan zoom dpi fractional text icon",
        },
        &chips,
    );
    display_blob.add_row(&r_scale);

    let out_pill = Label::builder()
        .label(format!("{output} • Aktif"))
        .css_classes(["sp-status-pill", "ok"])
        .build();
    let (r_out, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Display",
            icon: "computer-symbolic",
            title: "Output Utama",
            desc: "Konfigurasi ditulis otomatis ke ~/.config/umbriel/config.toml.",
            keywords: "display output monitor edp hdmi umbriel config",
        },
        &out_pill,
    );
    display_blob.add_row(&r_out);
    body.append(&display_blob.container);

    // --- Touchpad ---
    body.append(&section_heading("Touchpad"));
    let mut input_blob = SettingsBlob::new();

    let sw_scroll = Switch::builder()
        .active(read_umbriel_bool("input.touchpad.natural_scroll", true))
        .can_focus(false)
        .valign(Align::Center)
        .css_classes(["settings-switch"])
        .build();
    sw_scroll.connect_state_set(|_, state| {
        apply_umbriel_bool("input.touchpad", "natural_scroll", state);
        glib::Propagation::Proceed
    });
    {
        let sw = sw_scroll.clone();
        ctx.on_sync(move |_| {
            let want = read_umbriel_bool("input.touchpad.natural_scroll", true);
            if sw.is_active() != want {
                sw.set_active(want);
            }
        });
    }
    let (r_scroll, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Touchpad",
            icon: "input-touchpad-symbolic",
            title: "Natural Scroll",
            desc: "Aktif: konten mengikuti arah jari (seperti layar sentuh). Nonaktif: arah scroll tradisional.",
            keywords: "touchpad natural scroll gulir arah jari",
        },
        &sw_scroll,
    );
    input_blob.add_row(&r_scroll);

    let sw_tap = Switch::builder()
        .active(read_umbriel_bool("input.touchpad.tap", true))
        .can_focus(false)
        .valign(Align::Center)
        .css_classes(["settings-switch"])
        .build();
    sw_tap.connect_state_set(|_, state| {
        apply_umbriel_bool("input.touchpad", "tap", state);
        glib::Propagation::Proceed
    });
    {
        let sw = sw_tap.clone();
        ctx.on_sync(move |_| {
            let want = read_umbriel_bool("input.touchpad.tap", true);
            if sw.is_active() != want {
                sw.set_active(want);
            }
        });
    }
    let (r_tap, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Touchpad",
            icon: "input-mouse-symbolic",
            title: "Ketuk untuk Klik (Tap-to-Click)",
            desc: "Ketuk 1 jari untuk klik kiri dan 2 jari untuk klik kanan tanpa menekan fisik touchpad.",
            keywords: "touchpad tap click klik kanan dua jari",
        },
        &sw_tap,
    );
    input_blob.add_row(&r_tap);
    body.append(&input_blob.container);

    scroller
}

fn umbriel_config_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join(".config/umbriel/config.toml")
}

fn primary_output() -> String {
    if let Ok(out) = Command::new("umbriel").arg("outputs").output() {
        let text = String::from_utf8_lossy(&out.stdout);
        if let Some(first) = text.lines().next() {
            if let Some(name) = first.split_whitespace().next() {
                return name.to_string();
            }
        }
    }
    "eDP-1".to_string()
}

fn is_hyprland() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

fn current_scale(output: &str) -> f64 {
    if is_hyprland() {
        if let Ok(out) = Command::new("hyprctl").args(["-j", "monitors"]).output() {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                if let Some(scale) = v[0]["scale"].as_f64() {
                    return scale;
                }
            }
        }
        return 1.0;
    }
    let Ok(text) = std::fs::read_to_string(umbriel_config_path()) else {
        return 1.0;
    };
    let header = format!("[output.{output}]");
    let mut in_section = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_section = l == header;
            continue;
        }
        if in_section {
            if let Some(v) = l.strip_prefix("scale") {
                if let Some((_, val)) = v.split_once('=') {
                    if let Ok(s) = val.trim().parse::<f64>() {
                        return s;
                    }
                }
            }
        }
    }
    1.0
}

fn read_umbriel_bool(full_key: &str, default_val: bool) -> bool {
    if let Ok(out) = Command::new("umbriel")
        .args(["config", "get", full_key])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        match text.trim() {
            "true" => return true,
            "false" => return false,
            _ => {}
        }
    }
    default_val
}

fn apply_scale(output: &str, scale: f64) {
    let out_name = output.to_string();
    thread::spawn(move || {
        if is_hyprland() {
            let _ = Command::new("hyprctl")
                .args([
                    "eval",
                    &format!(
                        "hl.monitor({{ output = \"{out_name}\", mode = \"preferred\", position = \"auto\", scale = {scale} }})"
                    ),
                ])
                .output();
            if let Ok(home) = std::env::var("HOME") {
                let path = PathBuf::from(home).join(".config/hypr/hyprland.lua");
                if let Ok(text) = std::fs::read_to_string(&path) {
                    let mut out = String::new();
                    for line in text.lines() {
                        if line.trim_start().starts_with("scale") && line.contains('=') {
                            out.push_str(&format!("    scale    = {scale},\n"));
                        } else {
                            out.push_str(line);
                            out.push('\n');
                        }
                    }
                    let _ = std::fs::write(&path, out);
                }
            }
            return;
        }
        set_toml_key(&format!("output.{out_name}"), "scale", &format!("{scale}"));
    });
}

fn apply_umbriel_bool(section: &str, key: &str, enabled: bool) {
    let sec = section.to_string();
    let k = key.to_string();
    let val = if enabled { "true" } else { "false" };
    thread::spawn(move || {
        let full = format!("{sec}.{k}");
        let _ = Command::new("umbriel")
            .args(["config", "set", &full, val])
            .output();
        set_toml_key(&sec, &k, val);
    });
}

/// Tulis/ubah satu key di section TOML config Umbriel, mempertahankan isi lain.
fn set_toml_key(section: &str, key: &str, value: &str) {
    let path = umbriel_config_path();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let header = format!("[{section}]");
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let mut section_idx: Option<usize> = None;
    let mut key_idx: Option<usize> = None;
    let mut in_section = false;
    for (i, line) in lines.iter().enumerate() {
        let l = line.trim();
        if l.starts_with('[') {
            in_section = l == header;
            if in_section {
                section_idx = Some(i);
            }
            continue;
        }
        if in_section && l.starts_with(key) {
            let after = l[key.len()..].trim_start();
            if after.starts_with('=') {
                key_idx = Some(i);
                break;
            }
        }
    }
    let entry = format!("{key} = {value}");
    if let Some(ki) = key_idx {
        lines[ki] = entry;
    } else if let Some(si) = section_idx {
        lines.insert(si + 1, entry);
    } else {
        if !lines.last().is_none_or(|l| l.is_empty()) {
            lines.push(String::new());
        }
        lines.push(header);
        lines.push(entry);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    let _ = std::fs::write(&path, out);
}
