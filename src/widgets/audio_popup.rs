use crate::context_menu::{self, MenuItem};
use crate::motion;
use gtk::prelude::*;
use gtk::{gdk, glib, Adjustment, Box, Button, Image, Label, Orientation, PositionType, Scale};
use std::cell::Cell;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
struct VolumeSnapshot {
    pct: i32,
    muted: bool,
    device: String,
}

enum AudioCmd {
    Refresh(u64),
    SetVolume(u64, i32),
    ToggleMute(u64),
}

struct AudioUiRefs {
    adj: Adjustment,
    scale: Scale,
    pct_label: Label,
    mute_btn: Button,
    mute_icon: Image,
    device_label: Label,
    device_sub: Label,
    preset_btns: [(i32, Button); 5],
    updating: Rc<Cell<bool>>,
    animating: Rc<Cell<bool>>,
}

/// Popup Audio Volume hemat CPU & RAM:
/// - Timer penerimaan bersifat on-demand (0 timer aktif saat popup tertutup)
/// - `req_id` monotonik mencegah balasan lama menimpa perubahan terbaru
pub struct AudioPopup {
    pub content: Box,
    cmd_tx: mpsc::Sender<AudioCmd>,
    snap_rx: Arc<Mutex<mpsc::Receiver<(u64, VolumeSnapshot)>>>,
    ui: Rc<AudioUiRefs>,
    polling: Rc<Cell<bool>>,
    latest_req: Rc<Cell<u64>>,
}

impl AudioPopup {
    pub fn new() -> Self {
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .css_classes(["audio-popup"])
            .build();

        // Judul + persen di tab bawah (bottom-tab attached card, sama seperti Wi-Fi/Baterai)
        let title = Label::builder()
            .label("Audio")
            .halign(gtk::Align::Center)
            .xalign(0.5)
            .css_classes(["popup-title"])
            .build();

        let pct_label = Label::builder()
            .label("--%")
            .width_chars(4)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .xalign(0.5)
            .css_classes(["audio-pct"])
            .build();

        let footer = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .halign(gtk::Align::Center)
            .build();
        footer.append(&title);
        footer.append(&pct_label);

        // 1 Main Card: Mute icon + Device info + Modern Slider
        let main_card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .css_classes(["audio-main-card"])
            .build();

        let device_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .valign(gtk::Align::Center)
            .build();

        let mute_icon = Image::builder()
            .icon_name("audio-volume-high-symbolic")
            .pixel_size(18)
            .build();
        let mute_btn = Button::builder()
            .child(&mute_icon)
            .can_focus(false)
            .tooltip_text("Toggle Mute")
            .css_classes(["audio-mute-btn"])
            .build();

        let device_text = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(1)
            .hexpand(true)
            .build();

        let device_label = Label::builder()
            .label("Default Output")
            .halign(gtk::Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(24)
            .css_classes(["audio-device"])
            .build();

        let device_sub = Label::builder()
            .label("Output Aktif")
            .halign(gtk::Align::Start)
            .css_classes(["audio-device-sub"])
            .build();

        device_text.append(&device_label);
        device_text.append(&device_sub);
        device_row.append(&mute_btn);
        device_row.append(&device_text);

        let adj = Adjustment::new(50.0, 0.0, 100.0, 1.0, 5.0, 0.0);
        let scale = Scale::builder()
            .orientation(Orientation::Horizontal)
            .adjustment(&adj)
            .draw_value(false)
            .hexpand(true)
            .css_classes(["audio-scale"])
            .build();

        main_card.append(&device_row);
        main_card.append(&scale);

        // Mini Preset Cards Row (0 / 25 / 50 / 75 / 100%)
        let presets = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .homogeneous(true)
            .css_classes(["audio-presets"])
            .build();

        // Satu tombol pintas bersih ke Mixer (tanpa menduplikasi tombol Mute yang sudah ada di card utama)
        let mixer_inner = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .halign(gtk::Align::Center)
            .build();
        mixer_inner.append(
            &Image::builder()
                .icon_name("multimedia-volume-control-symbolic")
                .pixel_size(14)
                .build(),
        );
        mixer_inner.append(&Label::new(Some("Buka Mixer")));
        let mixer_card = Button::builder()
            .child(&mixer_inner)
            .can_focus(false)
            .tooltip_text("Buka pavucontrol")
            .css_classes(["audio-action-card"])
            .build();

        let (cmd_tx, cmd_rx) = mpsc::channel::<AudioCmd>();
        let (snap_tx, snap_rx) = mpsc::channel::<(u64, VolumeSnapshot)>();
        let snap_rx = Arc::new(Mutex::new(snap_rx));

        // Worker background pasif dengan coalescing perintah `SetVolume`:
        // saat slider digeser cepat, hanya nilai terakhir yang dieksekusi ke `wpctl` (jauh lebih ringan!)
        thread::spawn(move || {
            while let Ok(mut cmd) = cmd_rx.recv() {
                if matches!(cmd, AudioCmd::SetVolume(_, _)) {
                    while let Ok(next) = cmd_rx.try_recv() {
                        match next {
                            AudioCmd::SetVolume(_, _) => cmd = next,
                            other => {
                                cmd = other;
                                break;
                            }
                        }
                    }
                }
                let id = match cmd {
                    AudioCmd::Refresh(id) => id,
                    AudioCmd::SetVolume(id, pct) => {
                        let clamped = pct.clamp(0, 100);
                        let _ = Command::new("wpctl")
                            .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "0"])
                            .status();
                        let _ = Command::new("wpctl")
                            .args([
                                "set-volume",
                                "@DEFAULT_AUDIO_SINK@",
                                &format!("{:.2}", clamped as f32 / 100.0),
                            ])
                            .status();
                        id
                    }
                    AudioCmd::ToggleMute(id) => {
                        let _ = Command::new("wpctl")
                            .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
                            .status();
                        id
                    }
                };
                if snap_tx.send((id, read_snapshot())).is_err() {
                    return;
                }
            }
        });

        let make_preset = |level: i32| {
            let btn = Button::builder()
                .label(format!("{level}%"))
                .can_focus(false)
                .css_classes(["audio-preset-btn"])
                .build();
            presets.append(&btn);
            (level, btn)
        };
        let preset_btns = [
            make_preset(0),
            make_preset(25),
            make_preset(50),
            make_preset(75),
            make_preset(100),
        ];

        let updating = Rc::new(Cell::new(false));
        let ui = Rc::new(AudioUiRefs {
            adj: adj.clone(),
            scale: scale.clone(),
            pct_label: pct_label.clone(),
            mute_btn: mute_btn.clone(),
            mute_icon: mute_icon.clone(),
            device_label: device_label.clone(),
            device_sub: device_sub.clone(),
            preset_btns,
            updating: updating.clone(),
            animating: Rc::new(Cell::new(false)),
        });
        let polling = Rc::new(Cell::new(false));
        let latest_req = Rc::new(Cell::new(0u64));

        for (level, btn) in &ui.preset_btns {
            let lvl = *level;
            let tx = cmd_tx.clone();
            let rx = snap_rx.clone();
            let ui_ref = ui.clone();
            let poll_ref = polling.clone();
            let req_ref = latest_req.clone();
            btn.connect_clicked(move |_| {
                // Animasi slider menuju preset (ease-out, berhenti total di akhir)
                let start = ui_ref.adj.value();
                let target = lvl as f64;
                let adj_a = ui_ref.adj.clone();
                let upd_a = ui_ref.updating.clone();
                ui_ref.animating.set(true);
                let anim_a = ui_ref.animating.clone();
                let t0 = std::time::Instant::now();
                glib::timeout_add_local(Duration::from_millis(16), move || {
                    let t = (t0.elapsed().as_millis() as f64 / 320.0).min(1.0);
                    let e = 1.0 - (1.0 - t).powi(3);
                    upd_a.set(true);
                    adj_a.set_value(start + (target - start) * e);
                    upd_a.set(false);
                    if t >= 1.0 { anim_a.set(false); glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
                });
                update_instant_visuals(&ui_ref, lvl, false);
                let id = req_ref.get().wrapping_add(1);
                req_ref.set(id);
                let _ = tx.send(AudioCmd::SetVolume(id, lvl));
                schedule_audio_receive(rx.clone(), ui_ref.clone(), poll_ref.clone(), req_ref.clone());
            });
        }

        let toggle_mute = {
            let tx_m = cmd_tx.clone();
            let rx_m = snap_rx.clone();
            let ui_m = ui.clone();
            let poll_m = polling.clone();
            let req_m = latest_req.clone();
            move || {
                let id = req_m.get().wrapping_add(1);
                req_m.set(id);
                let _ = tx_m.send(AudioCmd::ToggleMute(id));
                schedule_audio_receive(rx_m.clone(), ui_m.clone(), poll_m.clone(), req_m.clone());
            }
        };
        {
            let f = toggle_mute.clone();
            mute_btn.connect_clicked(move |_| f());
        }
        mixer_card.connect_clicked(|_| {
            let _ = Command::new("pavucontrol")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        });

        let tx_scale = cmd_tx.clone();
        let rx_scale = snap_rx.clone();
        let ui_scale = ui.clone();
        let poll_scale = polling.clone();
        let req_scale = latest_req.clone();
        scale.connect_value_changed(move |s| {
            let val = s.value().round() as i32;
            update_instant_visuals(&ui_scale, val, false);
            if ui_scale.updating.get() {
                return;
            }
            let id = req_scale.get().wrapping_add(1);
            req_scale.set(id);
            let _ = tx_scale.send(AudioCmd::SetVolume(id, val));
            schedule_audio_receive(
                rx_scale.clone(),
                ui_scale.clone(),
                poll_scale.clone(),
                req_scale.clone(),
            );
        });

        content.append(&main_card);
        content.append(&presets);
        content.append(&mixer_card);
        content.append(
            &gtk::Separator::builder()
                .orientation(Orientation::Horizontal)
                .css_classes(["wifi-separator"])
                .build(),
        );
        content.append(&footer);

        // Klik kanan pada kartu Volume: Toggle Mute, Reset 50%, Buka Mixer
        let tx_ctx = cmd_tx.clone();
        let rx_ctx = snap_rx.clone();
        let ui_ctx = ui.clone();
        let poll_ctx = polling.clone();
        let req_ctx = latest_req.clone();
        context_menu::attach_right_click(&content, move |target, x, y| {
            let tx_m = tx_ctx.clone();
            let rx_m = rx_ctx.clone();
            let ui_m = ui_ctx.clone();
            let poll_m = poll_ctx.clone();
            let req_m = req_ctx.clone();

            let tx_r = tx_ctx.clone();
            let rx_r = rx_ctx.clone();
            let ui_r = ui_ctx.clone();
            let poll_r = poll_ctx.clone();
            let req_r = req_ctx.clone();

            let items = vec![
                MenuItem::header("Audio Volume"),
                MenuItem::action("audio-volume-muted-symbolic", "Toggle Mute", move || {
                    let id = req_m.get().wrapping_add(1);
                    req_m.set(id);
                    let _ = tx_m.send(AudioCmd::ToggleMute(id));
                    schedule_audio_receive(rx_m.clone(), ui_m.clone(), poll_m.clone(), req_m.clone());
                }),
                MenuItem::action("audio-volume-medium-symbolic", "Reset ke 50%", move || {
                    ui_r.updating.set(true);
                    ui_r.adj.set_value(50.0);
                    ui_r.pct_label.set_label("50%");
                    ui_r.updating.set(false);
                    let id = req_r.get().wrapping_add(1);
                    req_r.set(id);
                    let _ = tx_r.send(AudioCmd::SetVolume(id, 50));
                    schedule_audio_receive(rx_r.clone(), ui_r.clone(), poll_r.clone(), req_r.clone());
                }),
                MenuItem::sep(),
                MenuItem::action(
                    "multimedia-volume-control",
                    "Buka Mixer (pavucontrol)",
                    || {
                        let _ = Command::new("pavucontrol")
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn();
                    },
                ),
            ];

            let rect = gdk::Rectangle::new(x.round() as i32, y.round() as i32, 1, 1);
            context_menu::show::<fn()>(target, Some(rect), PositionType::Bottom, items, None);
        });

        Self {
            content,
            cmd_tx,
            snap_rx,
            ui,
            polling,
            latest_req,
        }
    }

    pub fn refresh(&self) {
        let id = self.latest_req.get().wrapping_add(1);
        self.latest_req.set(id);
        let _ = self.cmd_tx.send(AudioCmd::Refresh(id));
        schedule_audio_receive(
            self.snap_rx.clone(),
            self.ui.clone(),
            self.polling.clone(),
            self.latest_req.clone(),
        );
    }
}

fn update_instant_visuals(ui: &AudioUiRefs, pct: i32, muted: bool) {
    ui.pct_label
        .set_label(&if muted { "Mute".to_string() } else { format!("{pct}%") });
    motion::set_class(&ui.pct_label, "muted", muted);
    motion::set_class(&ui.scale, "muted", muted);
    motion::set_class(&ui.mute_btn, "muted", muted);
    ui.device_sub
        .set_label(if muted { "Dibisukan" } else { "Output Aktif" });
    ui.mute_icon.set_icon_name(Some(if muted || pct == 0 {
        "audio-volume-muted-symbolic"
    } else if pct < 35 {
        "audio-volume-low-symbolic"
    } else if pct < 70 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    }));
    for (lvl, btn) in &ui.preset_btns {
        motion::set_class(btn, "active", !muted && pct == *lvl);
    }
}

fn schedule_audio_receive(
    snap_rx: Arc<Mutex<mpsc::Receiver<(u64, VolumeSnapshot)>>>,
    ui: Rc<AudioUiRefs>,
    polling: Rc<Cell<bool>>,
    latest_req: Rc<Cell<u64>>,
) {
    if polling.replace(true) {
        return;
    }

    let ticks = Cell::new(0u8);
    glib::timeout_add_local(Duration::from_millis(40), move || {
        let mut latest = None;
        if let Ok(rx) = snap_rx.lock() {
            while let Ok(item) = rx.try_recv() {
                latest = Some(item);
            }
        }

        let target = latest_req.get();
        if let Some((req_id, snap)) = latest {
            if req_id == target {
                if !ui.animating.get() {
                    ui.updating.set(true);
                    ui.adj.set_value(snap.pct as f64);
                    ui.updating.set(false);
                }

                ui.device_label.set_label(&snap.device);
                update_instant_visuals(&ui, snap.pct, snap.muted);
                polling.set(false);
                return glib::ControlFlow::Break;
            }
            ticks.set(0);
        }

        let n = ticks.get().saturating_add(1);
        ticks.set(n);
        if n >= 60 {
            polling.set(false);
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

fn read_snapshot() -> VolumeSnapshot {
    let (pct, muted) = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            let text = String::from_utf8_lossy(&o.stdout);
            let muted = text.contains("[MUTED]");
            let pct = text
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<f32>().ok())
                .map(|v| (v * 100.0).round() as i32)
                .unwrap_or(0)
                .clamp(0, 100);
            (pct, muted)
        })
        .unwrap_or((0, false));

    let device = Command::new("wpctl")
        .args(["inspect", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            let text = String::from_utf8_lossy(&o.stdout);
            for key in ["node.description", "node.nick", "device.description"] {
                if let Some(line) = text.lines().find(|l| l.contains(key)) {
                    if let Some((_, rhs)) = line.split_once('=') {
                        let name = rhs.trim().trim_matches('"').trim();
                        if !name.is_empty() {
                            return Some(name.to_string());
                        }
                    }
                }
            }
            None
        })
        .unwrap_or_else(|| "Default Output".to_string());

    VolumeSnapshot { pct, muted, device }
}
