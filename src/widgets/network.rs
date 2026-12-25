use crate::icons;
use crate::motion;
use gtk::gdk_pixbuf::{Pixbuf, PixbufLoader};
use gtk::prelude::*;
use gtk::{glib, Button, Image};
use std::cell::RefCell;
use std::collections::HashMap;
use std::process::Command;

thread_local! {
    /// Cache raster SVG ikon network per (template, warna): status network
    /// yang berubah tidak perlu me-parse ulang ikon yang sama.
    static NET_SVG_CACHE: RefCell<HashMap<(String, String), Pixbuf>> =
        RefCell::new(HashMap::new());
}
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

// SVG Wi-Fi (Fontisto by Kenan Gundogan, MIT License)
const WIFI_SVG_TEMPLATE: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -5 34 34" width="18" height="18" fill="{COLOR}">
  <path d="m16.807 0c-.014 0-.029 0-.045 0-6.19 0-11.82 2.4-16.01 6.319l.013-.012-.765.713 3.862 3.826.72-.66c3.201-2.952 7.494-4.763 12.21-4.763s9.009 1.81 12.222 4.774l-.012-.011.72.66 3.862-3.826-.765-.713c-4.169-3.907-9.791-6.307-15.974-6.307-.014 0-.027 0-.041 0h.002z"/>
  <path d="m27.405 12.03c-2.783-2.531-6.498-4.08-10.575-4.08-.002 0-.005 0-.007 0h-.667l-.007.015c-3.847.159-7.313 1.674-9.958 4.076l.013-.012-.787.713 3.893 3.855.72-.63c1.791-1.606 4.171-2.587 6.78-2.587s4.989.982 6.79 2.596l-.01-.008.72.63 3.893-3.854z"/>
  <path d="m16.815 24 5.475-5.415-.87-.713c-1.188-.938-2.708-1.505-4.359-1.505-.089 0-.178.002-.266.005h.013c-.02 0-.043 0-.066 0-1.712 0-3.293.563-4.567 1.515l.02-.014-.862.713.795.787 3.96 3.915z"/>
</svg>
"#;

// SVG Wi-Fi terputus (garis silang diagonal tipis)
const WIFI_OFF_SVG_TEMPLATE: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -5 34 34" width="18" height="18" fill="{COLOR}">
  <path opacity="0.35" d="m16.807 0c-.014 0-.029 0-.045 0-6.19 0-11.82 2.4-16.01 6.319l.013-.012-.765.713 3.862 3.826.72-.66c3.201-2.952 7.494-4.763 12.21-4.763s9.009 1.81 12.222 4.774l-.012-.011.72.66 3.862-3.826-.765-.713c-4.169-3.907-9.791-6.307-15.974-6.307-.014 0-.027 0-.041 0h.002z"/>
  <path opacity="0.35" d="m27.405 12.03c-2.783-2.531-6.498-4.08-10.575-4.08-.002 0-.005 0-.007 0h-.667l-.007.015c-3.847.159-7.313 1.674-9.958 4.076l.013-.012-.787.713 3.893 3.855.72-.63c1.791-1.606 4.171-2.587 6.78-2.587s4.989.982 6.79 2.596l-.01-.008.72.63 3.893-3.854z"/>
  <path opacity="0.35" d="m16.815 24 5.475-5.415-.87-.713c-1.188-.938-2.708-1.505-4.359-1.505-.089 0-.178.002-.266.005h.013c-.02 0-.043 0-.066 0-1.712 0-3.293.563-4.567 1.515l.02-.014-.862.713.795.787 3.96 3.915z"/>
  <line x1="3" y1="-2" x2="31" y2="26" stroke="{COLOR}" stroke-width="3" stroke-linecap="round"/>
</svg>
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
enum NetStatus {
    Wifi(String),
    Ethernet,
    Disconnected,
}

pub struct NetworkWidget {
    pub button: Button,
}

impl NetworkWidget {
    pub fn new<F>(on_click: F) -> Self
    where
        F: Fn(&Button) + 'static,
    {
        let icon = Image::builder().pixel_size(18).build();

        let button = Button::builder()
            .child(&icon)
            .tooltip_text("NetworkManager")
            .css_classes(["net-btn", "disconnected"])
            .build();

        // Render SVG awal menggunakan warna `color` dari CSS `.net-btn.disconnected` (`var(--red)`)
        apply_svg(&icon, &button, WIFI_OFF_SVG_TEMPLATE);

        button.connect_clicked(move |btn| {
            on_click(btn);
        });

        let (tx, rx) = mpsc::channel::<NetStatus>();
        thread::spawn(move || {
            let mut last: Option<NetStatus> = None;
            let mut last_sysfs_sig = String::new();
            let mut ticks_since_nmcli = 5u8;
            loop {
                let sig = read_net_operstate_sig();
                if sig != last_sysfs_sig || ticks_since_nmcli >= 5 {
                    last_sysfs_sig = sig;
                    ticks_since_nmcli = 0;
                    let status = fetch_network_status();
                    if last.as_ref() != Some(&status) {
                        last = Some(status.clone());
                        if tx.send(status).is_err() {
                            return;
                        }
                    }
                } else {
                    ticks_since_nmcli = ticks_since_nmcli.saturating_add(1);
                }
                thread::sleep(Duration::from_secs(3));
            }
        });

        let btn_clone = button.clone();
        let icon_clone = icon.clone();
        // Poll ringan tiap 4 detik (turun 8x dari 500ms agar hemat CPU & proses)
        glib::timeout_add_local(Duration::from_secs(4), move || {
            let mut latest = None;
            while let Ok(status) = rx.try_recv() {
                latest = Some(status);
            }
            if let Some(status) = latest {
                update_ui(&btn_clone, &icon_clone, status);
            }
            glib::ControlFlow::Continue
        });

        Self { button }
    }
}

/// Mengambil warna teks aktif (`color: var(--frost)` / `var(--red)`) dari CSS GTK
/// agar SVG selalu selaras dengan tema DawnShell tanpa hardcode hex.
fn current_css_color_hex(button: &Button) -> String {
    let rgba = button.color();
    let r = (rgba.red().clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgba.green().clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgba.blue().clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn apply_svg(image: &Image, button: &Button, template: &str) {
    let color = current_css_color_hex(button);
    let key = (template.to_string(), color.clone());
    let cached = NET_SVG_CACHE.with(|c| c.borrow().get(&key).cloned());
    let pix = match cached {
        Some(pixbuf) => Some(pixbuf),
        None => {
            let svg = template.replace("{COLOR}", &color);
            let rendered = render_svg_pixbuf(&svg);
            if let Some(pixbuf) = &rendered {
                NET_SVG_CACHE.with(|c| {
                    let mut cache = c.borrow_mut();
                    if cache.len() >= 64 {
                        cache.clear();
                    }
                    cache.insert(key, pixbuf.clone());
                });
            }
            rendered
        }
    };
    if let Some(pixbuf) = pix {
        image.set_from_pixbuf(Some(&pixbuf));
    }
}

fn render_svg_pixbuf(svg: &str) -> Option<Pixbuf> {
    let loader = PixbufLoader::with_type("svg").ok()?;
    loader.write(svg.as_bytes()).ok()?;
    loader.close().ok()?;
    loader.pixbuf()
}

fn read_net_operstate_sig() -> String {
    let Ok(entries) = std::fs::read_dir("/sys/class/net") else {
        return String::new();
    };
    let mut parts: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if name == "lo" {
                return None;
            }
            let state = std::fs::read_to_string(e.path().join("operstate")).unwrap_or_default();
            Some(format!("{name}={}", state.trim()))
        })
        .collect();
    parts.sort();
    parts.join(",")
}

fn fetch_network_status() -> NetStatus {
    let output = match Command::new("nmcli")
        .args(["-t", "-f", "TYPE,STATE,CONNECTION", "device"])
        .output()
    {
        Ok(out) if out.status.success() => out,
        _ => return NetStatus::Disconnected,
    };

    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() >= 3 && parts[1] == "connected" {
            return match parts[0] {
                "wifi" => NetStatus::Wifi(parts[2].to_string()),
                "ethernet" => NetStatus::Ethernet,
                _ => continue,
            };
        }
    }

    NetStatus::Disconnected
}

fn update_ui(button: &Button, icon: &Image, status: NetStatus) {
    let connected = matches!(status, NetStatus::Wifi(_) | NetStatus::Ethernet);
    motion::set_class(button, "connected", connected);
    motion::set_class(button, "disconnected", !connected);

    match status {
        NetStatus::Wifi(ssid) => {
            apply_svg(icon, button, WIFI_SVG_TEMPLATE);
            button.set_tooltip_text(Some(&format!("Wi-Fi: {ssid}")));
        }
        NetStatus::Ethernet => {
            icons::apply(
                icon,
                &["ethernet", "wired", "wifi"],
                "network-wired-activated-symbolic",
            );
            button.set_tooltip_text(Some("Ethernet Connected"));
        }
        NetStatus::Disconnected => {
            apply_svg(icon, button, WIFI_OFF_SVG_TEMPLATE);
            button.set_tooltip_text(Some("Disconnected"));
        }
    }
}
