use crate::icons;
use gtk::prelude::*;
use gtk::{glib, Box, Button, Label, Orientation};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
enum VpnStatus {
    Connected(String),
    Disconnected,
    NotInstalled,
}

pub struct VpnWidget {
    pub button: Button,
}

impl VpnWidget {
    pub fn new<F>(on_click: F) -> Self
    where
        F: Fn(&Button) + 'static,
    {
        let inner = Box::new(Orientation::Horizontal, 4);
        inner.append(&icons::image(
            &["vpn", "shield"],
            "network-vpn-symbolic",
            16,
        ));
        let label = Label::new(Some("--"));
        inner.append(&label);

        let button = Button::builder()
            .child(&inner)
            .tooltip_text("1.1.1.1 WARP")
            .css_classes(["vpn-btn", "disconnected"])
            .build();

        // Klik: buka/tutup card VPN (koordinasi popup dari bar).
        button.connect_clicked(move |btn| {
            on_click(btn);
        });

        let (tx, rx) = mpsc::channel::<VpnStatus>();
        thread::spawn(move || {
            let mut last: Option<VpnStatus> = None;
            loop {
                let status = fetch_vpn_status();
                if last.as_ref() != Some(&status) {
                    last = Some(status.clone());
                    if tx.send(status).is_err() {
                        return;
                    }
                }
                thread::sleep(Duration::from_secs(5));
            }
        });

        let btn_clone = button.clone();
        let label_clone = label.clone();
        glib::timeout_add_local(Duration::from_secs(2), move || {
            let mut latest = None;
            while let Ok(status) = rx.try_recv() {
                latest = Some(status);
            }
            if let Some(status) = latest {
                update_ui(&btn_clone, &label_clone, status);
            }
            glib::ControlFlow::Continue
        });

        Self { button }
    }
}

fn update_ui(button: &Button, label: &Label, status: VpnStatus) {
    match status {
        VpnStatus::Connected(location) => {
            button.set_css_classes(&["vpn-btn", "connected"]);
            label.set_text(&short_location(&location));
            button.set_tooltip_text(Some(&format!(
                "VPN terhubung: {location} — klik untuk disconnect"
            )));
        }
        VpnStatus::Disconnected => {
            button.set_css_classes(&["vpn-btn", "disconnected"]);
            label.set_text("--");
            button.set_tooltip_text(Some(
                "WARP mati — klik untuk membuka card",
            ));
        }
        VpnStatus::NotInstalled => {
            button.set_css_classes(&["vpn-btn", "disconnected"]);
            label.set_text("--");
            button.set_tooltip_text(Some(
                "WARP belum terinstall — yay -S cloudflare-warp-bin",
            ));
        }
    }
}

/// Ringkas nama lokasi jadi kode pendek untuk label bar, mis. "US", "IN".
fn short_location(location: &str) -> String {
    if location.contains("WARP") {
        return "1.1.1.1".to_string();
    }
    let lower = location.to_lowercase();
    for (needle, code) in [
        ("united states", "US"),
        ("usa", "US"),
        ("india", "IN"),
        ("singapore", "SG"),
        ("netherlands", "NL"),
        ("germany", "DE"),
        ("united kingdom", "UK"),
        ("canada", "CA"),
        ("hong kong", "HK"),
        ("france", "FR"),
        ("switzerland", "CH"),
        ("norway", "NO"),
        ("romania", "RO"),
    ] {
        if lower.contains(needle) {
            return code.to_string();
        }
    }
    location
        .split_whitespace()
        .next()
        .unwrap_or("VPN")
        .chars()
        .take(4)
        .collect::<String>()
        .to_uppercase()
}


fn fetch_vpn_status() -> VpnStatus {
    match Command::new("warp-cli").args(["--accept-tos", "status"]).output() {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout).to_lowercase()
                + &String::from_utf8_lossy(&out.stderr).to_lowercase();
            if text.contains("connected") && !text.contains("disconnected") {
                VpnStatus::Connected("1.1.1.1 WARP".to_string())
            } else {
                VpnStatus::Disconnected
            }
        }
        Err(_) => VpnStatus::NotInstalled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    fn short_location_india() {
        assert_eq!(short_location("India - Mumbai"), "IN");
    }
}
