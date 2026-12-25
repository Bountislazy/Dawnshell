use super::row::{
    build_row, make_tab_page, section_heading, tab_header, RowSpec, SettingsBlob, SettingsCtx,
};
use gtk::prelude::*;
use gtk::{glib, Box, Button, Label, Orientation, ScrolledWindow, Switch};
use std::path::PathBuf;
use std::process::Command;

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
        "Skala tampilan menyeluruh dan perilaku touchpad (Umbriel). Perubahan langsung diterapkan dan tersimpan permanen.",
    ));

    // --- Display scale ---
    body.append(&section_heading("Display"));
    let mut display_blob = SettingsBlob::new();
    let output = primary_output();
    let current_scale = current_scale(&output);

    let chips = Box::new(Orientation::Horizontal, 6);
    let mut chip_buttons: Vec<(f64, Button)> = Vec::new();
    for (label, scale) in SCALES {
        let btn = Button::builder()
            .label(label)
            .css_classes(["wifi-item"])
            .build();
        if (scale - current_scale).abs() < 0.01 {
            btn.add_css_class("active");
        }
        chips.append(&btn);
        chip_buttons.push((scale, btn));
    }
    let chips_ref = std::rc::Rc::new(chip_buttons);
    for (scale, btn) in chips_ref.iter() {
        let scale = *scale;
        let output_c = output.clone();
        let all = chips_ref.clone();
        btn.connect_clicked(move |_| {
            apply_scale(&output_c, scale);
            for (s, b) in all.iter() {
                if (*s - scale).abs() < 0.01 {
                    b.add_css_class("active");
                } else {
                    b.remove_css_class("active");
                }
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
            desc: "Memperbesar/memperkecil semua aspek: teks, ikon, jendela, dan UI shell. 100% adalah bawaan.",
            keywords: "display scale skala tampilan zoom dpi fractional text icon",
        },
        &chips,
    );
    display_blob.add_row(&r_scale);
    body.append(&display_blob.container);

    // --- Touchpad ---
    body.append(&section_heading("Touchpad"));
    let mut input_blob = SettingsBlob::new();
    let sw = Switch::builder()
        .active(current_natural_scroll())
        .can_focus(false)
        .valign(gtk::Align::Center)
        .css_classes(["settings-switch"])
        .build();
    sw.connect_state_set(|_, state| {
        apply_natural_scroll(state);
        glib::Propagation::Proceed
    });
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
        &sw,
    );
    input_blob.add_row(&r_scroll);
    body.append(&input_blob.container);

    let note = Label::builder()
        .label(format!(
            "Output terdeteksi: {output}. Pengaturan ditulis ke ~/.config/umbriel/config.toml dan diterapkan Umbriel saat file tersimpan."
        ))
        .wrap(true)
        .halign(gtk::Align::Start)
        .css_classes(["popup-status"])
        .build();
    body.append(&note);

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
    // Baca dari config.toml [output.<name>] scale; default 1.0.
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

fn current_natural_scroll() -> bool {
    if let Ok(out) = Command::new("umbriel")
        .args(["config", "get", "input.touchpad.natural_scroll"])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        if text.trim() == "true" {
            return true;
        }
        if text.trim() == "false" {
            return false;
        }
    }
    false
}

fn apply_scale(output: &str, scale: f64) {
    if is_hyprland() {
        // Terapkan langsung ke Hyprland + simpan di hyprland.lua
        let _ = Command::new("hyprctl")
            .args([
                "eval",
                &format!(
                    "hl.monitor({{ output = \"{output}\", mode = \"preferred\", position = \"auto\", scale = {scale} }})"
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
    set_toml_key(
        &format!("output.{output}"),
        "scale",
        &format!("{scale}"),
    );
}

fn apply_natural_scroll(enabled: bool) {
    // Terapkan langsung + simpan permanen.
    let _ = Command::new("umbriel")
        .args([
            "config",
            "set",
            "input.touchpad.natural_scroll",
            if enabled { "true" } else { "false" },
        ])
        .output();
    set_toml_key(
        "input.touchpad",
        "natural_scroll",
        if enabled { "true" } else { "false" },
    );
}

/// Tulis/ubah satu key di section TOML config Umbriel, mempertahankan isi lain.
/// Umbriel memantau file dan menerapkan perubahan valid saat tersimpan.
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
            if let Some((k, _)) = l.split_once('=') {
                if k.trim() == key {
                    key_idx = Some(i);
                }
            }
        }
    }
    let entry = format!("{key} = {value}");
    match (section_idx, key_idx) {
        (_, Some(i)) => lines[i] = entry,
        (Some(i), None) => lines.insert(i + 1, entry),
        (None, None) => {
            if !lines.is_empty() && !lines.last().map(|l| l.is_empty()).unwrap_or(false) {
                lines.push(String::new());
            }
            lines.push(header);
            lines.push(entry);
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    // Tulis atomik: tmp + rename agar Umbriel tidak membaca file setengah jadi.
    let tmp = path.with_extension("toml.tmp");
    if std::fs::write(&tmp, out).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}
