use crate::motion;
use crate::settings::{BarEdge, BarStyle, Settings};
use crate::theme;
use gtk::prelude::*;
use gtk::{
    gdk, gdk_pixbuf, gio, glib, Align, Application, ApplicationWindow, Box, GestureClick, Image,
    Label, Orientation, ProgressBar,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

const ICON_PX: i32 = 28;
const LEVEL_HIDE_MS: u64 = 1350;
const NOTIFY_HIDE_MS: u64 = 1700;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OsdEvent {
    Volume { percent: u8, muted: bool },
    Brightness { percent: u8 },
    KeyboardLight { percent: u8 },
    Airplane { enabled: bool },
    Notification { title: String, body: String },
}

#[derive(Clone)]
pub struct OsdHandle {
    window: ApplicationWindow,
    card: Box,
    icon: Image,
    title_lbl: Label,
    value_lbl: Label,
    body_lbl: Label,
    progress: ProgressBar,
    current_event: Rc<RefCell<Option<OsdEvent>>>,
    bar_style: Rc<Cell<BarStyle>>,
    bar_position: Rc<Cell<BarEdge>>,
    anim_gen: Rc<Cell<u64>>,
    hide_gen: Rc<Cell<u64>>,
}

impl OsdHandle {
    pub fn new(app: &Application, initial: &Settings) -> Self {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(false)
            .css_classes(["osd-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-osd");
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);

        let icon = Image::builder()
            .pixel_size(ICON_PX)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["osd-icon"])
            .build();

        let title_lbl = Label::builder()
            .halign(Align::Start)
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["osd-title"])
            .build();

        let value_lbl = Label::builder()
            .halign(Align::End)
            .valign(Align::Center)
            .css_classes(["osd-value"])
            .build();

        let header = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .hexpand(true)
            .build();
        header.append(&title_lbl);
        header.append(&value_lbl);

        let body_lbl = Label::builder()
            .halign(Align::Start)
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(38)
            .visible(false)
            .css_classes(["osd-body"])
            .build();

        let progress = ProgressBar::builder()
            .hexpand(true)
            .fraction(0.0)
            .css_classes(["osd-progress"])
            .build();

        let text_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .hexpand(true)
            .valign(Align::Center)
            .build();
        text_col.append(&header);
        text_col.append(&body_lbl);
        text_col.append(&progress);

        let icon_wrap = Box::builder()
            .width_request(44)
            .height_request(44)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["osd-icon-wrap"])
            .build();
        let icon_center = gtk::CenterBox::builder()
            .width_request(44)
            .height_request(44)
            .hexpand(false)
            .vexpand(false)
            .build();
        icon_center.set_center_widget(Some(&icon));
        icon_wrap.append(&icon_center);

        let card = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(14)
            .valign(Align::Center)
            .halign(Align::Center)
            .css_classes(["osd-card"])
            .build();
        card.append(&icon_wrap);
        card.append(&text_col);

        let outer = Box::builder()
            .orientation(Orientation::Vertical)
            .css_classes(["osd-outer"])
            .build();
        outer.append(&card);

        window.set_child(Some(&outer));

        let current_event: Rc<RefCell<Option<OsdEvent>>> = Rc::new(RefCell::new(None));
        let bar_style = Rc::new(Cell::new(initial.bar_style));
        let bar_position = Rc::new(Cell::new(initial.bar_position));
        let anim_gen = Rc::new(Cell::new(0u64));
        let hide_gen = Rc::new(Cell::new(0u64));

        let handle = Self {
            window,
            card,
            icon,
            title_lbl,
            value_lbl,
            body_lbl,
            progress,
            current_event,
            bar_style,
            bar_position,
            anim_gen,
            hide_gen,
        };

        // Klik pada kartu OSD langsung menutupnya
        let click = GestureClick::builder().button(1).build();
        let h_click = handle.clone();
        click.connect_pressed(move |_, _, _, _| h_click.hide());
        handle.card.add_controller(click);

        // Render ulang SVG otomatis saat palet tema berubah
        let h_theme = handle.clone();
        theme::on_change(move || {
            let ev = h_theme.current_event.borrow().clone();
            if let Some(ev) = ev {
                h_theme.render_event(&ev);
            }
        });

        handle.apply_settings(initial);
        handle
    }

    pub fn set_reduced_motion(&self, reduced: bool) {
        motion::set_class(&self.window, "reduced-motion", reduced);
    }

    /// Sesuaikan tampilan & posisi OSD mengikuti tema dan jenis bar di Settings.
    pub fn apply_settings(&self, s: &Settings) {
        self.bar_style.set(s.bar_style);
        self.bar_position.set(s.bar_position);
        self.set_reduced_motion(motion::reduced_motion());

        let is_ios = s.bar_style == BarStyle::Transparent;
        motion::set_class(&self.card, "osd-transparent", is_ios);
        motion::set_class(&self.card, "osd-frame", !is_ios);

        // Mode iOS (Transparent): pill mengambang ala Dynamic Island di dekat bar.
        // Mode Frame: kartu Monolith ringkas di sisi berlawanan dari bar.
        let anchor_top = match (is_ios, s.bar_position) {
            (true, BarEdge::Top) => true,
            (true, BarEdge::Bottom) => false,
            (false, BarEdge::Top) => false,
            (false, BarEdge::Bottom) => true,
        };

        if anchor_top {
            self.window.set_anchor(Edge::Bottom, false);
            self.window.set_anchor(Edge::Top, true);
            self.window.set_margin(Edge::Bottom, 0);
            self.window.set_margin(Edge::Top, if is_ios { 42 } else { 54 });
            motion::set_class(&self.card, "from-top", true);
            motion::set_class(&self.card, "from-bottom", false);
        } else {
            self.window.set_anchor(Edge::Top, false);
            self.window.set_anchor(Edge::Bottom, true);
            self.window.set_margin(Edge::Top, 0);
            self.window.set_margin(Edge::Bottom, if is_ios { 42 } else { 58 });
            motion::set_class(&self.card, "from-top", false);
            motion::set_class(&self.card, "from-bottom", true);
        }

        self.card.queue_resize();
        self.card.queue_draw();
        self.window.queue_resize();

        let ev = self.current_event.borrow().clone();
        if let Some(ev) = ev {
            self.render_event(&ev);
        }
    }

    pub fn show(&self, event: OsdEvent) {
        let hide_ms = match &event {
            OsdEvent::Notification { .. } => NOTIFY_HIDE_MS,
            _ => LEVEL_HIDE_MS,
        };
        self.render_event(&event);
        *self.current_event.borrow_mut() = Some(event);

        let was_visible = self.window.is_visible();
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);

        if motion::reduced_motion() {
            motion::set_class(&self.card, "open", true);
            self.window.present();
        } else if !was_visible {
            motion::set_class(&self.card, "open", false);
            self.window.present();
            let card = self.card.clone();
            let gen_ref = self.anim_gen.clone();
            glib::timeout_add_local_once(Duration::from_millis(16), move || {
                if gen_ref.get() == gen {
                    motion::set_class(&card, "open", true);
                }
            });
        } else {
            motion::set_class(&self.card, "open", true);
        }

        // Reset auto-hide timer setiap kali ada input baru (mis. menahan Fn+Volume)
        let h_gen = self.hide_gen.get().wrapping_add(1);
        self.hide_gen.set(h_gen);
        let this = self.clone();
        let hide_ref = self.hide_gen.clone();
        glib::timeout_add_local_once(Duration::from_millis(hide_ms), move || {
            if hide_ref.get() == h_gen {
                this.hide();
            }
        });
    }

    pub fn hide(&self) {
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);
        motion::set_class(&self.card, "open", false);

        let exit_ms = motion::dur(180);
        if exit_ms == 0 {
            self.window.set_visible(false);
            return;
        }
        let win = self.window.clone();
        let gen_ref = self.anim_gen.clone();
        glib::timeout_add_local_once(Duration::from_millis(exit_ms as u64 + 20), move || {
            if gen_ref.get() == gen {
                win.set_visible(false);
            }
        });
    }

    fn render_event(&self, event: &OsdEvent) {
        let pal = theme::current_palette();
        motion::set_class(&self.card, "is-muted", false);
        motion::set_class(&self.card, "is-alert", false);
        motion::set_class(&self.card, "is-active", false);
        motion::set_class(&self.card, "is-notify", false);

        match event {
            OsdEvent::Volume { percent, muted } => {
                let pct = (*percent).min(100);
                self.title_lbl.set_label(if *muted { "Suara Dibisukan" } else { "Volume" });
                self.value_lbl.set_label(&if *muted {
                    "Mute".to_string()
                } else {
                    format!("{pct}%")
                });
                self.value_lbl.set_visible(true);
                self.body_lbl.set_visible(false);
                self.progress.set_visible(true);
                self.set_progress(if *muted { 0 } else { pct });
                motion::set_class(&self.card, "is-muted", *muted);

                let color = if *muted { pal.red } else { pal.accent };
                let svg = svg_volume(color, pct, *muted);
                self.set_svg(&svg);
            }
            OsdEvent::Brightness { percent } => {
                let pct = (*percent).min(100);
                self.title_lbl.set_label("Kecerahan Layar");
                self.value_lbl.set_label(&format!("{pct}%"));
                self.value_lbl.set_visible(true);
                self.body_lbl.set_visible(false);
                self.progress.set_visible(true);
                self.set_progress(pct);

                let svg = svg_brightness(pal.accent, pct);
                self.set_svg(&svg);
            }
            OsdEvent::KeyboardLight { percent } => {
                let pct = (*percent).min(100);
                self.title_lbl.set_label("Lampu Keyboard");
                self.value_lbl.set_label(&if pct == 0 {
                    "Mati".to_string()
                } else {
                    format!("{pct}%")
                });
                self.value_lbl.set_visible(true);
                self.body_lbl.set_visible(false);
                self.progress.set_visible(true);
                self.set_progress(pct);

                let color = if pct == 0 { pal.muted } else { pal.accent };
                let svg = svg_keyboard_light(color, pct);
                self.set_svg(&svg);
            }
            OsdEvent::Airplane { enabled } => {
                self.title_lbl.set_label("Mode Pesawat");
                self.value_lbl
                    .set_label(if *enabled { "Aktif" } else { "Mati" });
                self.value_lbl.set_visible(true);
                self.body_lbl.set_label(if *enabled {
                    "Wi-Fi dan Bluetooth dinonaktifkan"
                } else {
                    "Koneksi nirkabel kembali aktif"
                });
                self.body_lbl.set_visible(true);
                self.progress.set_visible(false);
                motion::set_class(&self.card, "is-alert", *enabled);
                motion::set_class(&self.card, "is-active", !*enabled);

                let color = if *enabled { pal.accent } else { pal.muted };
                let svg = svg_airplane(color, *enabled);
                self.set_svg(&svg);
            }
            OsdEvent::Notification { title, body } => {
                self.title_lbl.set_label(title);
                self.value_lbl.set_visible(false);
                self.body_lbl.set_label(body);
                self.body_lbl.set_visible(!body.trim().is_empty());
                self.progress.set_visible(false);
                motion::set_class(&self.card, "is-notify", true);

                let svg = svg_notification(pal.accent, pal.accent);
                self.set_svg(&svg);
            }
        }
    }

    fn set_progress(&self, percent: u8) {
        let frac = (percent.min(100) as f64) / 100.0;
        self.progress.set_fraction(frac);
    }

    fn set_svg(&self, svg: &str) {
        if let Some(texture) = render_svg_texture(svg, ICON_PX * 2) {
            self.icon.set_paintable(Some(&texture));
        }
    }
}

fn render_svg_texture(svg: &str, size_px: i32) -> Option<gdk::Texture> {
    let cursor = Cursor::new(svg.as_bytes());
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from(cursor.into_inner()));
    let pb =
        gdk_pixbuf::Pixbuf::from_stream_at_scale(&stream, size_px, size_px, true, gio::Cancellable::NONE)
            .ok()?;
    Some(gdk::Texture::for_pixbuf(&pb))
}

fn svg_volume(color: &str, percent: u8, muted: bool) -> String {
    let waves = if muted || percent == 0 {
        format!(
            r#"<line x1="22" y1="9" x2="16" y2="15" stroke="{color}" stroke-width="2.2" stroke-linecap="round"/>
               <line x1="16" y1="9" x2="22" y2="15" stroke="{color}" stroke-width="2.2" stroke-linecap="round"/>"#
        )
    } else if percent < 45 {
        format!(
            r#"<path d="M15.5 8.5a5 5 0 0 1 0 7" fill="none" stroke="{color}" stroke-width="2.2" stroke-linecap="round"/>"#
        )
    } else {
        format!(
            r#"<path d="M15.5 8.5a5 5 0 0 1 0 7" fill="none" stroke="{color}" stroke-width="2.1" stroke-linecap="round"/>
               <path d="M18.8 5.6a9.2 9.2 0 0 1 0 12.8" fill="none" stroke="{color}" stroke-width="2.1" stroke-linecap="round" opacity="0.88"/>"#
        )
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
            <path d="M11 5L6 9H3a1 1 0 0 0-1 1v4a1 1 0 0 0 1 1h3l5 4a1 1 0 0 0 1.6-.8V5.8A1 1 0 0 0 11 5z"
                  fill="{color}" fill-opacity="0.22" stroke="{color}" stroke-width="2" stroke-linejoin="round"/>
            {waves}
        </svg>"#
    )
}

fn svg_brightness(color: &str, percent: u8) -> String {
    let ray_opacity = if percent == 0 { "0.35" } else { "1" };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
            <circle cx="12" cy="12" r="4.2" fill="{color}" fill-opacity="0.28" stroke="{color}" stroke-width="2.1"/>
            <g stroke="{color}" stroke-width="2.1" stroke-linecap="round" opacity="{ray_opacity}">
                <line x1="12" y1="2.2" x2="12" y2="4.6"/>
                <line x1="12" y1="19.4" x2="12" y2="21.8"/>
                <line x1="2.2" y1="12" x2="4.6" y2="12"/>
                <line x1="19.4" y1="12" x2="21.8" y2="12"/>
                <line x1="5.0" y1="5.0" x2="6.7" y2="6.7"/>
                <line x1="17.3" y1="17.3" x2="19.0" y2="19.0"/>
                <line x1="17.3" y1="6.7" x2="19.0" y2="5.0"/>
                <line x1="5.0" y1="19.0" x2="6.7" y2="17.3"/>
            </g>
        </svg>"#
    )
}

fn svg_keyboard_light(color: &str, percent: u8) -> String {
    let rays = if percent > 0 {
        format!(
            r#"<g stroke="{color}" stroke-width="1.9" stroke-linecap="round">
                <line x1="12" y1="3.5" x2="12" y2="6.2"/>
                <line x1="7.2" y1="5.5" x2="8.8" y2="7.5"/>
                <line x1="16.8" y1="5.5" x2="15.2" y2="7.5"/>
            </g>"#
        )
    } else {
        String::new()
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
            {rays}
            <rect x="2.5" y="10.5" width="19" height="9.5" rx="2.4" fill="{color}" fill-opacity="0.20" stroke="{color}" stroke-width="2"/>
            <g fill="{color}">
                <rect x="5.5" y="13" width="2" height="1.7" rx="0.5"/>
                <rect x="9" y="13" width="2" height="1.7" rx="0.5"/>
                <rect x="13" y="13" width="2" height="1.7" rx="0.5"/>
                <rect x="16.5" y="13" width="2" height="1.7" rx="0.5"/>
                <rect x="7" y="16" width="10" height="1.8" rx="0.7"/>
            </g>
        </svg>"#
    )
}

fn svg_airplane(color: &str, enabled: bool) -> String {
    let slash = if enabled {
        String::new()
    } else {
        format!(
            r#"<line x1="4" y1="20" x2="20" y2="4" stroke="{color}" stroke-width="2.2" stroke-linecap="round" opacity="0.8"/>"#
        )
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
            <path d="M21 16v-2l-8-5V3.5a1.5 1.5 0 0 0-3 0V9l-8 5v2l8-2.5V19l-2 1.5V22l3.5-1 3.5 1v-1.5L13 19v-5.5l8 2.5z"
                  fill="{color}" fill-opacity="0.24" stroke="{color}" stroke-width="1.6" stroke-linejoin="round"/>
            {slash}
        </svg>"#
    )
}

fn svg_notification(color: &str, badge_color: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
            <path d="M18 8a6 6 0 0 0-12 0c0 7-3 9-3 9h18s-3-2-3-9"
                  fill="{color}" fill-opacity="0.22" stroke="{color}" stroke-width="2" stroke-linejoin="round"/>
            <path d="M13.73 21a2 2 0 0 1-3.46 0" fill="none" stroke="{color}" stroke-width="2" stroke-linecap="round"/>
            <circle cx="17.5" cy="6.2" r="3.1" fill="{badge_color}"/>
        </svg>"#
    )
}

/// Parse argumen CLI `dawnshell-ctl osd ...` dan eksekusi aksi sistem bila diminta.
pub fn handle_cli_args(args: &[String]) -> Option<OsdEvent> {
    let idx = args.iter().position(|a| a == "osd" || a == "--osd")?;
    let rest = &args[idx + 1..];
    let kind = rest.first().map(String::as_str)?;
    let arg1 = rest.get(1).map(String::as_str);
    let arg2 = rest.get(2).map(String::as_str);

    match kind {
        "vol" | "volume" => match arg1.unwrap_or("show") {
            "up" => {
                let _ = Command::new("wpctl")
                    .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "0"])
                    .status();
                let _ = Command::new("wpctl")
                    .args(["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", "5%+"])
                    .status();
                Some(read_volume_event())
            }
            "down" => {
                let _ = Command::new("wpctl")
                    .args(["set-volume", "@DEFAULT_AUDIO_SINK@", "5%-"])
                    .status();
                Some(read_volume_event())
            }
            "mute" | "toggle" => {
                let _ = Command::new("wpctl")
                    .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
                    .status();
                Some(read_volume_event())
            }
            "set" => {
                if let Some(p) = arg2.and_then(|s| s.parse::<u8>().ok()) {
                    let pct = p.min(100);
                    let frac = format!("{:.2}", pct as f32 / 100.0);
                    let _ = Command::new("wpctl")
                        .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &frac])
                        .status();
                    return Some(OsdEvent::Volume {
                        percent: pct,
                        muted: false,
                    });
                }
                Some(read_volume_event())
            }
            _ => Some(read_volume_event()),
        },
        "brightness" | "br" => Some(adjust_brightness(arg1, arg2)),
        "kbd" | "keyboard" => Some(adjust_kbd_light(arg1, arg2)),
        "airplane" | "rfkill" => Some(adjust_airplane(arg1)),
        "notify" | "notif" => {
            let title = arg1.unwrap_or("Notifikasi").to_string();
            let body = if rest.len() > 2 {
                rest[2..].join(" ")
            } else {
                String::new()
            };
            Some(OsdEvent::Notification { title, body })
        }
        _ => None,
    }
}

fn read_volume_event() -> OsdEvent {
    let out = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok();
    if let Some(o) = out {
        let s = String::from_utf8_lossy(&o.stdout);
        let muted = s.contains("[MUTED]");
        let pct = s
            .split_whitespace()
            .nth(1)
            .and_then(|v| v.parse::<f32>().ok())
            .map(|v| (v * 100.0).round().clamp(0.0, 100.0) as u8)
            .unwrap_or(0);
        OsdEvent::Volume { percent: pct, muted }
    } else {
        OsdEvent::Volume {
            percent: 0,
            muted: false,
        }
    }
}

fn adjust_brightness(action: Option<&str>, value: Option<&str>) -> OsdEvent {
    let act = action.unwrap_or("show");
    match act {
        "up" => {
            if !run_brightnessctl(&["set", "5%+"]) {
                step_sysfs_dir("/sys/class/backlight", 5);
            }
        }
        "down" => {
            if !run_brightnessctl(&["set", "5%-"]) {
                step_sysfs_dir("/sys/class/backlight", -5);
            }
        }
        "set" => {
            if let Some(p) = value.and_then(|s| s.parse::<u8>().ok()) {
                let pct = p.min(100);
                if !run_brightnessctl(&["set", &format!("{pct}%")]) {
                    set_sysfs_dir("/sys/class/backlight", pct);
                }
                return OsdEvent::Brightness { percent: pct };
            }
        }
        _ => {}
    }
    let pct = read_sysfs_percent("/sys/class/backlight", None).unwrap_or(50);
    OsdEvent::Brightness { percent: pct }
}

fn adjust_kbd_light(action: Option<&str>, value: Option<&str>) -> OsdEvent {
    let act = action.unwrap_or("show");
    match act {
        "up" => {
            if !run_brightnessctl(&["-d", "*kbd_backlight*", "set", "25%+"]) {
                step_sysfs_dir_filter("/sys/class/leds", Some("kbd_backlight"), 25);
            }
        }
        "down" => {
            if !run_brightnessctl(&["-d", "*kbd_backlight*", "set", "25%-"]) {
                step_sysfs_dir_filter("/sys/class/leds", Some("kbd_backlight"), -25);
            }
        }
        "cycle" => {
            let cur = read_sysfs_percent("/sys/class/leds", Some("kbd_backlight")).unwrap_or(0);
            let next = if cur < 25 {
                50
            } else if cur < 75 {
                100
            } else {
                0
            };
            if !run_brightnessctl(&["-d", "*kbd_backlight*", "set", &format!("{next}%")]) {
                set_sysfs_dir_filter("/sys/class/leds", Some("kbd_backlight"), next);
            }
            return OsdEvent::KeyboardLight { percent: next };
        }
        "set" => {
            if let Some(p) = value.and_then(|s| s.parse::<u8>().ok()) {
                let pct = p.min(100);
                if !run_brightnessctl(&["-d", "*kbd_backlight*", "set", &format!("{pct}%")]) {
                    set_sysfs_dir_filter("/sys/class/leds", Some("kbd_backlight"), pct);
                }
                return OsdEvent::KeyboardLight { percent: pct };
            }
        }
        _ => {}
    }
    let pct = read_sysfs_percent("/sys/class/leds", Some("kbd_backlight")).unwrap_or(0);
    OsdEvent::KeyboardLight { percent: pct }
}

fn adjust_airplane(action: Option<&str>) -> OsdEvent {
    let act = action.unwrap_or("toggle");
    let currently_on = is_airplane_on();
    let target = match act {
        "on" => true,
        "off" => false,
        "show" => currently_on,
        _ => !currently_on,
    };
    if act != "show" {
        let radio = if target { "off" } else { "on" };
        let ok = Command::new("nmcli")
            .args(["radio", "all", radio])
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            let rf = if target { "block" } else { "unblock" };
            let _ = Command::new("rfkill").args([rf, "all"]).status();
        }
    }
    OsdEvent::Airplane {
        enabled: if act == "show" { currently_on } else { target },
    }
}

fn is_airplane_on() -> bool {
    if let Ok(out) = Command::new("nmcli").args(["radio", "all"]).output() {
        let s = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
        let wifi_disabled = s.contains("disabled");
        if wifi_disabled && !s.contains("enabled") {
            return true;
        }
    }
    if let Ok(out) = Command::new("rfkill").args(["list"]).output() {
        let s = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
        if s.contains("soft blocked: yes") {
            return true;
        }
    }
    false
}

fn run_brightnessctl(args: &[&str]) -> bool {
    Command::new("brightnessctl")
        .args(args)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn find_sysfs_device(base: &str, filter: Option<&str>) -> Option<PathBuf> {
    let entries = fs::read_dir(base).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if let Some(sub) = filter {
            if !name.contains(sub) {
                continue;
            }
        }
        let path = entry.path();
        if path.join("brightness").exists() && path.join("max_brightness").exists() {
            return Some(path);
        }
    }
    None
}

fn read_sysfs_percent(base: &str, filter: Option<&str>) -> Option<u8> {
    let dev = find_sysfs_device(base, filter)?;
    let cur: f32 = fs::read_to_string(dev.join("brightness"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let max: f32 = fs::read_to_string(dev.join("max_brightness"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    if max <= 0.0 {
        return None;
    }
    Some(((cur / max) * 100.0).round().clamp(0.0, 100.0) as u8)
}

fn step_sysfs_dir(base: &str, delta_pct: i32) {
    step_sysfs_dir_filter(base, None, delta_pct);
}

fn step_sysfs_dir_filter(base: &str, filter: Option<&str>, delta_pct: i32) {
    let Some(cur) = read_sysfs_percent(base, filter) else {
        return;
    };
    let next = (cur as i32 + delta_pct).clamp(0, 100) as u8;
    set_sysfs_dir_filter(base, filter, next);
}

fn set_sysfs_dir(base: &str, pct: u8) {
    set_sysfs_dir_filter(base, None, pct);
}

fn set_sysfs_dir_filter(base: &str, filter: Option<&str>, pct: u8) {
    let Some(dev) = find_sysfs_device(base, filter) else {
        return;
    };
    let Ok(max_str) = fs::read_to_string(dev.join("max_brightness")) else {
        return;
    };
    let Ok(max) = max_str.trim().parse::<f32>() else {
        return;
    };
    let raw = ((max * pct.min(100) as f32) / 100.0).round() as u32;
    if fs::write(dev.join("brightness"), raw.to_string()).is_ok() {
        return;
    }
    // Fallback resmi tanpa sudo/brightnessctl: systemd-logind SetBrightness D-Bus
    let subsystem = if base.ends_with("leds") {
        "leds"
    } else {
        "backlight"
    };
    let Some(dev_name) = dev.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let _ = Command::new("busctl")
        .args([
            "call",
            "org.freedesktop.login1",
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
            "SetBrightness",
            "ssu",
            subsystem,
            dev_name,
            &raw.to_string(),
        ])
        .output();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osd_svgs_are_well_formed() {
        for svg in [
            svg_volume("#88c0d0", 60, false),
            svg_volume("#bf616a", 0, true),
            svg_brightness("#ebcb8b", 75),
            svg_keyboard_light("#8fbcbb", 50),
            svg_airplane("#ebcb8b", true),
            svg_airplane("#a3be8c", false),
            svg_notification("#88c0d0", "#bf616a"),
        ] {
            assert!(svg.starts_with("<svg"));
            assert!(svg.ends_with("</svg>"));
        }
    }
}
