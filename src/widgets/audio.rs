use crate::icons;
use crate::motion;
use gtk::prelude::*;
use gtk::{glib, Box, Button, Image, Label, Orientation};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AudioState {
    muted: bool,
    pct: Option<i32>,
}

pub struct AudioWidget {
    pub button: Button,
}

impl AudioWidget {
    pub fn new<F>(on_click: F) -> Self
    where
        F: Fn(&Button) + 'static,
    {
        let icon = icons::image(&["volume-high", "volume"], "audio-volume-high-symbolic", 18);
        let label = Label::new(Some("--%"));

        let inner = Box::new(Orientation::Horizontal, 6);
        inner.append(&icon);
        inner.append(&label);

        let button = Button::builder()
            .child(&inner)
            .tooltip_text("Audio Volume")
            .css_classes(["audio-btn"])
            .build();

        let (state_tx, state_rx) = mpsc::channel::<AudioState>();

        thread::spawn(move || {
            let mut last: Option<AudioState> = None;
            loop {
                let state = fetch_audio_state();
                if last != Some(state) {
                    last = Some(state);
                    if state_tx.send(state).is_err() {
                        return;
                    }
                }
                thread::sleep(Duration::from_secs(2));
            }
        });

        button.connect_clicked(move |btn| {
            on_click(btn);
        });

        let btn_ui = button.clone();
        let icon_ui = icon.clone();
        let label_ui = label.clone();
        // Poll ringan tiap 2 detik (turun 5.7x dari 350ms agar hemat CPU & proses)
        glib::timeout_add_local(Duration::from_secs(2), move || {
            let mut latest = None;
            while let Ok(state) = state_rx.try_recv() {
                latest = Some(state);
            }
            if let Some(state) = latest {
                apply_audio_ui(&btn_ui, &icon_ui, &label_ui, state);
            }
            glib::ControlFlow::Continue
        });

        Self { button }
    }
}

fn fetch_audio_state() -> AudioState {
    let output = match Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
    {
        Ok(out) if out.status.success() => out,
        _ => {
            return AudioState {
                muted: false,
                pct: None,
            };
        }
    };

    let text = String::from_utf8_lossy(&output.stdout);
    let muted = text.contains("[MUTED]");
    let pct = text
        .split_whitespace()
        .nth(1)
        .and_then(|v| v.parse::<f32>().ok())
        .map(|v| (v * 100.0).round() as i32);

    AudioState { muted, pct }
}

fn apply_audio_ui(button: &Button, icon: &Image, label: &Label, state: AudioState) {
    motion::set_class(button, "muted", state.muted);

    if state.muted {
        icons::apply(
            icon,
            &["volume-muted", "volume-off", "volume"],
            "audio-volume-muted-symbolic",
        );
        label.set_label("Mute");
        return;
    }

    match state.pct {
        Some(pct) => {
            let (custom_key, name) = if pct == 0 {
                ("volume-muted", "audio-volume-muted-symbolic")
            } else if pct < 35 {
                ("volume-low", "audio-volume-low-symbolic")
            } else if pct < 70 {
                ("volume-medium", "audio-volume-medium-symbolic")
            } else {
                ("volume-high", "audio-volume-high-symbolic")
            };
            icons::apply(icon, &[custom_key, "volume"], name);
            label.set_label(&format!("{pct}%"));
        }
        None => {
            icons::apply(
                icon,
                &["volume-muted", "volume-off", "volume"],
                "audio-volume-muted-symbolic",
            );
            label.set_label("--");
        }
    }
}
