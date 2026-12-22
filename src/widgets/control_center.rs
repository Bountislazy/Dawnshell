use crate::desktop::is_video_path;
use crate::ipc;
use crate::motion;
use crate::settings::{BarEdge, BarStyle, ControlCenterStyle, MediaArtStyle, Settings};
use crate::theme::{self, ThemeId};
use crate::widgets::avatar::AvatarView;
use crate::widgets::battery::{draw_battery, BatteryState};
use crate::widgets::battery_popup::PowerProfile;
use gtk::cairo;
use gtk::gdk_pixbuf::{Pixbuf, PixbufLoader};
use gtk::prelude::*;
use gtk::{
    gdk, gio, glib, Adjustment, Align, Application, ApplicationWindow, Box, Button, CenterBox,
    DrawingArea, EventControllerKey, GestureClick, GestureDrag, Grid, Image, Label, Orientation,
    ProgressBar, Revealer, RevealerTransitionType, Scale, Stack, StackTransitionType,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

// === Kumpulan SVG Inline Material You (24x24 seragam, warna otomatis mengikuti tema via `{COLOR}`) ===

const SVG_WIFI: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M2.5 8.5a15.5 15.5 0 0 1 19 0" stroke="{COLOR}" stroke-width="2.1" stroke-linecap="round"/>
  <path d="M5.9 12.2a10.5 10.5 0 0 1 12.2 0" stroke="{COLOR}" stroke-width="2.1" stroke-linecap="round"/>
  <path d="M9.3 15.8a5.4 5.4 0 0 1 5.4 0" stroke="{COLOR}" stroke-width="2.1" stroke-linecap="round"/>
  <circle cx="12" cy="19.1" r="1.7" fill="{COLOR}"/>
</svg>
"#;

const SVG_BLUETOOTH: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M6.8 7.5 17.2 16.8 12 21.2V2.8l5.2 4.4L6.8 16.5" fill="{COLOR}" fill-opacity="0.16" stroke="{COLOR}" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"#;

const SVG_DND: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <circle cx="12" cy="12" r="9" fill="{COLOR}" fill-opacity="0.20" stroke="{COLOR}" stroke-width="2"/>
  <line x1="8" y1="12" x2="16" y2="12" stroke="{COLOR}" stroke-width="2.4" stroke-linecap="round"/>
</svg>
"#;

const SVG_NIGHT_LIGHT: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M20.2 14.6A8.2 8.2 0 0 1 9.4 3.8a8.4 8.4 0 1 0 10.8 10.8Z" fill="{COLOR}" fill-opacity="0.22" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
  <circle cx="17.5" cy="5.8" r="1.1" fill="{COLOR}"/>
  <circle cx="20.4" cy="9.2" r="0.8" fill="{COLOR}" opacity="0.75"/>
</svg>
"#;

const SVG_AWAKE: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M17 8h1.5a3 3 0 0 1 0 6H17" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
  <path d="M4.5 8h12.5v6.5A4.5 4.5 0 0 1 12.5 19h-3.5A4.5 4.5 0 0 1 4.5 14.5V8Z" fill="{COLOR}" fill-opacity="0.20" stroke="{COLOR}" stroke-width="2" stroke-linejoin="round"/>
  <path d="M7.5 2.5v2.2M10.8 2.5v2.2M14 2.5v2.2" stroke="{COLOR}" stroke-width="1.8" stroke-linecap="round"/>
</svg>
"#;

const SVG_AIRPLANE: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M21 15.5v-1.8l-8-5V4a1.5 1.5 0 0 0-3 0v4.7l-8 5v1.8l8-2.4v5.1l-2.2 1.6v1.6L11.5 20l3.7 1.4v-1.6L13 18.2v-5.1l8 2.4Z" fill="{COLOR}" fill-opacity="0.24" stroke="{COLOR}" stroke-width="1.7" stroke-linejoin="round"/>
</svg>
"#;

const SVG_POWER_MODE: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M13.2 2.5 4.8 13.4h6.4l-1.2 8.1 9.2-11h-6.6l0.6-8Z" fill="{COLOR}" fill-opacity="0.24" stroke="{COLOR}" stroke-width="1.9" stroke-linejoin="round"/>
</svg>
"#;

const SVG_WALLPAPER: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <rect x="3" y="4" width="18" height="16" rx="3.2" fill="{COLOR}" fill-opacity="0.16" stroke="{COLOR}" stroke-width="2"/>
  <circle cx="8.6" cy="9.2" r="1.8" fill="{COLOR}"/>
  <path d="m20.5 16.2-4.6-4.7a1.5 1.5 0 0 0-2.1 0l-3.4 3.4-1.8-1.8a1.4 1.4 0 0 0-2 0L3.5 16.2" stroke="{COLOR}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"#;

const SVG_THEME: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M12 3a9 9 0 1 0 0 18c1.2 0 2-0.8 2-1.8 0-0.5-0.2-0.9-0.5-1.2-0.3-0.3-0.5-0.7-0.5-1.2 0-1 0.8-1.8 1.8-1.8H17a4 4 0 0 0 4-4c0-4.4-4-8-9-8Z" fill="{COLOR}" fill-opacity="0.18" stroke="{COLOR}" stroke-width="2" stroke-linejoin="round"/>
  <circle cx="7.6" cy="11.2" r="1.2" fill="{COLOR}"/>
  <circle cx="10.4" cy="7.4" r="1.2" fill="{COLOR}"/>
  <circle cx="15" cy="7.6" r="1.2" fill="{COLOR}"/>
</svg>
"#;

const SVG_SLIDER: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <circle cx="12" cy="12" r="4.2" fill="{COLOR}" fill-opacity="0.24" stroke="{COLOR}" stroke-width="2"/>
  <g stroke="{COLOR}" stroke-width="2" stroke-linecap="round">
    <line x1="12" y1="2.5" x2="12" y2="4.8"/>
    <line x1="12" y1="19.2" x2="12" y2="21.5"/>
    <line x1="2.5" y1="12" x2="4.8" y2="12"/>
    <line x1="19.2" y1="12" x2="21.5" y2="12"/>
    <line x1="5.2" y1="5.2" x2="6.8" y2="6.8"/>
    <line x1="17.2" y1="17.2" x2="18.8" y2="18.8"/>
    <line x1="17.2" y1="6.8" x2="18.8" y2="5.2"/>
    <line x1="5.2" y1="18.8" x2="6.8" y2="17.2"/>
  </g>
</svg>
"#;

const SVG_MEDIA_ALBUM: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <rect x="2.5" y="2.5" width="19" height="19" rx="5" fill="{COLOR}" fill-opacity="0.16" stroke="{COLOR}" stroke-width="1.6"/>
  <path d="M9.5 16.2V8.8l7-1.6v7.4" stroke="{COLOR}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>
  <circle cx="7.6" cy="16.2" r="2" fill="{COLOR}"/>
  <circle cx="14.6" cy="14.6" r="2" fill="{COLOR}"/>
</svg>
"#;

// Power Actions SVG (selaras dengan format viewBox 0 0 24 24 monokrom)
const SVG_LOCK: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <rect x="4" y="10" width="16" height="11" rx="2.5" stroke="{COLOR}" stroke-width="2"/>
  <path d="M8 10V7a4 4 0 0 1 8 0v3" stroke="{COLOR}" stroke-width="2" stroke-linecap="round"/>
  <circle cx="12" cy="15.5" r="1.5" fill="{COLOR}"/>
</svg>
"#;

const SVG_SLEEP: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M20 14.5A8.5 8.5 0 0 1 9.5 4a8.5 8.5 0 1 0 10.5 10.5Z" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"#;

const SVG_LOGOUT: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
  <path d="M16 17l5-5-5-5M21 12H9" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"#;

const SVG_RESTART: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M21 12a9 9 0 1 1-2.64-6.36L21 8" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
  <path d="M21 3v5h-5" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"#;

const SVG_POWEROFF: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M12 3v9" stroke="{COLOR}" stroke-width="2" stroke-linecap="round"/>
  <path d="M6.34 6.34a8 8 0 1 0 11.32 0" stroke="{COLOR}" stroke-width="2" stroke-linecap="round"/>
</svg>
"#;

fn render_svg_pixbuf(svg: &str) -> Option<Pixbuf> {
    let loader = PixbufLoader::with_type("svg").ok()?;
    loader.set_size(64, 64);
    loader.write(svg.as_bytes()).ok()?;
    loader.close().ok()?;
    loader.pixbuf()
}

fn render_svg_pixbuf_sized(svg: &str, px: i32) -> Option<Pixbuf> {
    let loader = PixbufLoader::with_type("svg").ok()?;
    loader.set_size(px, px);
    loader.write(svg.as_bytes()).ok()?;
    loader.close().ok()?;
    loader.pixbuf()
}

fn icon_color_for_widget(widget: &impl IsA<gtk::Widget>) -> &'static str {
    let pal = theme::current_palette();
    if widget.has_css_class("danger") {
        return pal.red;
    }
    if widget.has_css_class("active")
        || widget.has_css_class("cc-media-art")
        || widget.has_css_class("cc-media-title")
    {
        return pal.accent;
    }
    pal.subtext
}

fn load_hero_bg_pixbuf(raw_path: Option<&str>) -> Option<Pixbuf> {
    let raw = raw_path?.trim();
    if raw.is_empty() {
        return None;
    }
    let path = if let Some(rest) = raw.strip_prefix("~/") {
        std::env::var("HOME")
            .ok()
            .map(|h| PathBuf::from(h).join(rest))
            .unwrap_or_else(|| PathBuf::from(raw))
    } else {
        PathBuf::from(raw)
    };
    if !path.is_file() {
        return None;
    }
    Pixbuf::from_file_at_scale(&path, 640, 420, true).ok()
}

fn draw_rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    let q = std::f64::consts::FRAC_PI_2;
    let pi = std::f64::consts::PI;
    cr.new_path();
    cr.arc(x + w - r, y + r, r, -q, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, q);
    cr.arc(x + r, y + h - r, r, q, pi);
    cr.arc(x + r, y + r, r, pi, 1.5 * pi);
    cr.close_path();
}

fn apply_svg(image: &Image, color_source: &impl IsA<gtk::Widget>, template: &str) {
    let color = icon_color_for_widget(color_source);
    let svg = template.replace("{COLOR}", color);
    let is_album = template == SVG_MEDIA_ALBUM;
    let pix = if is_album {
        render_svg_pixbuf_sized(&svg, 128)
    } else {
        render_svg_pixbuf(&svg)
    };
    if let Some(pixbuf) = pix {
        image.set_from_pixbuf(Some(&pixbuf));
    }
}

#[derive(Debug, Clone)]
struct MprisState {
    bus_name: Option<String>,
    playing: bool,
    title: String,
    artist: String,
    art_url: Option<String>,
}

impl Default for MprisState {
    fn default() -> Self {
        Self {
            bus_name: None,
            playing: false,
            title: "Nothing playing".to_string(),
            artist: "Play something and it shows up here".to_string(),
            art_url: None,
        }
    }
}

#[derive(Debug, Clone)]
struct ControlSnapshot {
    wifi_on: bool,
    wifi_sub: String,
    bt_available: bool,
    bt_on: bool,
    bt_sub: String,
    airplane_on: bool,
    power_profile: PowerProfile,
    vol_pct: i32,
    vol_muted: bool,
    mic_pct: i32,
    mic_muted: bool,
    bright_pct: Option<i32>,
    mpris: MprisState,
    uptime: String,
}

enum ControlCmd {
    Refresh(u64),
    ToggleWifi(u64, bool),
    ToggleBluetooth(u64, bool),
    ToggleAirplane(u64, bool),
    CyclePower(u64, PowerProfile),
    SetVolume(i32),
    SetMic(i32),
    SetBrightness(i32),
    MprisAction(u64, String, &'static str),
}

#[derive(Clone)]
struct QuickTile {
    button: Button,
    icon: Image,
    subtitle: Label,
    svg: &'static str,
    bg_pixbuf: Option<Rc<RefCell<Option<Pixbuf>>>>,
    bg_area: Option<DrawingArea>,
}

impl QuickTile {
    /// Tile kompak dengan SVG dinamis (squircle icon 34px di kiri + judul & status di kanan).
    fn new(svg: &'static str, title: &str, subtitle_text: &str) -> Self {
        let root = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .hexpand(true)
            .halign(Align::Fill)
            .valign(Align::Center)
            .build();

        let icon_circle = Box::builder()
            .width_request(38)
            .height_request(38)
            .hexpand(false)
            .vexpand(false)
            .halign(Align::Start)
            .valign(Align::Center)
            .css_classes(["cc-tile-icon-circle"])
            .build();

        let icon = Image::builder()
            .pixel_size(18)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["cc-tile-icon"])
            .build();
        icon_circle.append(&icon);

        let text_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .halign(Align::Fill)
            .valign(Align::Center)
            .build();

        let title_lbl = Label::builder()
            .label(title)
            .halign(Align::Start)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["cc-tile-title"])
            .build();

        let subtitle = Label::builder()
            .label(subtitle_text)
            .halign(Align::Start)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["cc-tile-sub"])
            .build();

        text_col.append(&title_lbl);
        text_col.append(&subtitle);

        root.append(&icon_circle);
        root.append(&text_col);

        let button = Button::builder()
            .child(&root)
            .height_request(86)
            .can_focus(false)
            .css_classes(["cc-tile"])
            .build();

        apply_svg(&icon, &button, svg);

        Self {
            button,
            icon,
            subtitle,
            svg,
            bg_pixbuf: None,
            bg_area: None,
        }
    }

    /// Hero tile 2x2 (Wi-Fi besar di kiri atas + 4 bar sinyal + opsional background PNG estetik).
    fn new_hero(svg: &'static str, title: &str, subtitle_text: &str, initial_bg: Option<&str>) -> Self {
        let root = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .css_classes(["cc-hero-inner"])
            .build();

        let top = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .halign(Align::Fill)
            .valign(Align::Start)
            .build();

        let icon_circle = Box::builder()
            .width_request(48)
            .height_request(48)
            .hexpand(false)
            .vexpand(false)
            .halign(Align::Start)
            .valign(Align::Center)
            .css_classes(["cc-tile-icon-circle", "hero"])
            .build();

        let icon = Image::builder()
            .pixel_size(23)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["cc-tile-icon"])
            .build();
        icon_circle.append(&icon);

        let spacer = Box::builder().hexpand(true).build();
        let bars = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(3)
            .valign(Align::Start)
            .margin_top(2)
            .css_classes(["cc-sig-bars"])
            .build();
        for h in [6, 9, 12, 15] {
            bars.append(
                &Box::builder()
                    .width_request(4)
                    .height_request(h)
                    .valign(Align::End)
                    .css_classes(["cc-sig-bar"])
                    .build(),
            );
        }

        top.append(&icon_circle);
        top.append(&spacer);
        top.append(&bars);

        let bottom = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(2)
            .halign(Align::Fill)
            .valign(Align::End)
            .vexpand(true)
            .build();

        let title_lbl = Label::builder()
            .label(title)
            .halign(Align::Start)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["cc-tile-title", "hero"])
            .build();

        let subtitle = Label::builder()
            .label(subtitle_text)
            .halign(Align::Start)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["cc-tile-sub"])
            .build();

        let hint = Label::builder()
            .label("Klik untuk Wi-Fi")
            .halign(Align::Start)
            .xalign(0.0)
            .css_classes(["cc-tile-hint"])
            .build();

        bottom.append(&title_lbl);
        bottom.append(&subtitle);
        bottom.append(&hint);

        root.append(&top);
        root.append(&bottom);

        let bg_pixbuf: Rc<RefCell<Option<Pixbuf>>> =
            Rc::new(RefCell::new(load_hero_bg_pixbuf(initial_bg)));
        let bg_area = DrawingArea::builder()
            .can_target(false)
            .hexpand(true)
            .vexpand(true)
            .build();
        {
            let pb_draw = bg_pixbuf.clone();
            bg_area.set_draw_func(move |_, cr, w, h| {
                let wf = w as f64;
                let hf = h as f64;
                if wf <= 2.0 || hf <= 2.0 {
                    return;
                }
                let Some(ref pb) = *pb_draw.borrow() else {
                    return;
                };
                let pw = pb.width() as f64;
                let ph = pb.height() as f64;
                if pw <= 0.0 || ph <= 0.0 {
                    return;
                }

                // Clip sudut membulat mengikuti radius kartu hero
                draw_rounded_rect(cr, 0.0, 0.0, wf, hf, 13.0);
                cr.clip();

                // Cover-fit otomatis agar gambar selalu penuh tanpa gepeng
                let scale = (wf / pw).max(hf / ph);
                let dw = pw * scale;
                let dh = ph * scale;
                let _ = cr.save();
                cr.translate((wf - dw) * 0.5, (hf - dh) * 0.5);
                cr.scale(scale, scale);
                cr.set_source_pixbuf(pb, 0.0, 0.0);
                let _ = cr.paint();
                let _ = cr.restore();

                // Scrim gradasi halus agar ikon, sinyal, dan teks Wi-Fi selalu jelas terbaca
                let (br, bg, bb) = theme::current_palette().bg_rgb();
                let grad = cairo::LinearGradient::new(0.0, 0.0, 0.0, hf);
                if theme::current_id().is_dark() {
                    grad.add_color_stop_rgba(0.0, br, bg, bb, 0.22);
                    grad.add_color_stop_rgba(0.55, br, bg, bb, 0.52);
                    grad.add_color_stop_rgba(1.0, br, bg, bb, 0.86);
                } else {
                    grad.add_color_stop_rgba(0.0, br, bg, bb, 0.16);
                    grad.add_color_stop_rgba(0.55, br, bg, bb, 0.48);
                    grad.add_color_stop_rgba(1.0, br, bg, bb, 0.84);
                }
                let _ = cr.set_source(&grad);
                let _ = cr.paint();
            });
        }

        let overlay = gtk::Overlay::builder()
            .hexpand(true)
            .vexpand(true)
            .build();
        overlay.set_child(Some(&bg_area));
        overlay.add_overlay(&root);
        overlay.set_measure_overlay(&root, true);

        let button = Button::builder()
            .child(&overlay)
            .height_request(184)
            .can_focus(false)
            .css_classes(["cc-tile", "hero"])
            .build();
        motion::set_class(&button, "has-bg", bg_pixbuf.borrow().is_some());

        apply_svg(&icon, &button, svg);

        Self {
            button,
            icon,
            subtitle,
            svg,
            bg_pixbuf: Some(bg_pixbuf),
            bg_area: Some(bg_area),
        }
    }

    fn set_bg_path(&self, path: Option<&str>) {
        if let (Some(slot), Some(area)) = (&self.bg_pixbuf, &self.bg_area) {
            let next = load_hero_bg_pixbuf(path);
            let has = next.is_some();
            *slot.borrow_mut() = next;
            motion::set_class(&self.button, "has-bg", has);
            area.queue_draw();
        }
    }

    fn set_state(&self, active: bool, sub: &str) {
        motion::set_class(&self.button, "active", active);
        self.subtitle.set_label(sub);
        apply_svg(&self.icon, &self.button, self.svg);
    }

    fn refresh_icon(&self) {
        apply_svg(&self.icon, &self.button, self.svg);
    }
}

struct UiRefs {
    avatar_view: AvatarView,
    greeting_lbl: Label,
    head_clock_lbl: Label,
    sub_lbl: Label,
    wifi_tile: QuickTile,
    bt_tile: QuickTile,
    dnd_tile: QuickTile,
    night_tile: QuickTile,
    awake_tile: QuickTile,
    airplane_tile: QuickTile,
    power_tile: QuickTile,
    wall_tile: QuickTile,
    theme_tile: QuickTile,
    vol_adj: Adjustment,
    vol_pct: Label,
    vol_icon: Image,
    mic_adj: Adjustment,
    mic_pct: Label,
    mic_icon: Image,
    bright_row: Box,
    bright_val: Rc<Cell<f64>>,
    bright_wave: DrawingArea,
    bright_pct: Label,
    media_tag_lbl: Label,
    media_tag_icon: Image,
    media_title: Label,
    media_artist: Label,
    media_play_icon: Image,
    media_art_area: DrawingArea,
    media_art_pix: Rc<RefCell<Option<Pixbuf>>>,
    media_art_style: Rc<Cell<MediaArtStyle>>,
    media_art_angle: Rc<Cell<f64>>,
    media_art_playing: Rc<Cell<bool>>,
    media_art_spinning: Rc<Cell<bool>>,
    media_art_url: RefCell<Option<String>>,
    media_has: Rc<Cell<bool>>,
    media_disc: DrawingArea,
    mpris_bus: RefCell<Option<String>>,
    wifi_state: Cell<bool>,
    bt_state: Cell<bool>,
    bt_avail: Cell<bool>,
    airplane_state: Cell<bool>,
    power_state: Cell<PowerProfile>,
    updating_sliders: Cell<bool>,
    power_icons: Vec<(Button, Image, &'static str)>,
}

struct MonitorRefs {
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

struct TileAnimState {
    id: &'static str,
    button: Button,
    cur_x: f64,
    cur_y: f64,
    cur_w: f64,
    cur_h: f64,
    tgt_x: f64,
    tgt_y: f64,
    tgt_w: f64,
    tgt_h: f64,
}

const TILE_GAP: f64 = 12.0;
const TILE_ROW_H: f64 = 86.0;
const TILE_GRID_H: i32 = (4.0 * TILE_ROW_H + 3.0 * TILE_GAP) as i32; // 380

#[derive(Clone)]
pub struct ControlCenter {
    window: ApplicationWindow,
    scrim: CenterBox,
    sidebar_revealer: Revealer,
    sidebar_shell: gtk::Overlay,
    sidebar_bg: DrawingArea,
    card: Box,
    head_row: Box,
    time_col: Box,
    head_sep: Box,
    tab_bar: Box,
    controls_body: Box,
    right_col: Box,
    tiles_fixed: gtk::Fixed,
    tile_states: Rc<RefCell<Vec<TileAnimState>>>,
    tile_dragging: Rc<Cell<Option<&'static str>>>,
    tile_animating: Rc<Cell<bool>>,
    tile_last_width: Rc<Cell<i32>>,
    wifi_anchor: Rc<Cell<(i32, i32)>>,
    edit_btn: Button,
    edit_mode: Rc<Cell<bool>>,
    edit_pick: Rc<Cell<Option<&'static str>>>,
    tile_order: Rc<RefCell<Vec<&'static str>>>,
    stack: Stack,
    tab_buttons: Rc<Vec<(&'static str, Button)>>,
    settings: Rc<RefCell<Settings>>,
    cmd_tx: mpsc::Sender<ControlCmd>,
    snap_rx: Arc<Mutex<mpsc::Receiver<(u64, ControlSnapshot)>>>,
    ui: Rc<UiRefs>,
    monitor: Rc<MonitorRefs>,
    polling: Rc<Cell<bool>>,
    latest_req: Rc<Cell<u64>>,
    monitor_active: Rc<Cell<bool>>,
    anim_gen: Rc<Cell<u64>>,
    inhibit_child: Rc<RefCell<Option<Child>>>,
    dnd_on: Rc<Cell<bool>>,
    night_on: Rc<Cell<bool>>,
}

impl ControlCenter {
    pub fn new<W, K, S>(
        app: &Application,
        settings: Rc<RefCell<Settings>>,
        on_open_wallpaper: W,
        on_open_capture: K,
        on_open_settings: S,
    ) -> Self
    where
        W: Fn() + 'static,
        K: Fn() + 'static,
        S: Fn() + 'static,
    {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["cc-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-control");
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        window.set_exclusive_zone(-1);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Right, true);

        let scrim = CenterBox::builder()
            .orientation(Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .css_classes(["cc-scrim"])
            .build();

        let card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(18)
            .width_request(1060)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["cc-card"])
            .build();

        // === Header Tunggal ===
        let head_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(16)
            .valign(Align::Center)
            .css_classes(["cc-head-row"])
            .build();

        let avatar_view = AvatarView::new(48, settings.borrow().profile_avatar.as_deref());
        let avatar = avatar_view.area.clone();

        let greet_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(0)
            .hexpand(true)
            .valign(Align::Center)
            .build();
        greet_col.append(
            &Label::builder()
                .label("CONTROL CENTER")
                .halign(Align::Start)
                .css_classes(["cc-eyebrow"])
                .build(),
        );
        let greeting_lbl = Label::builder()
            .label(format_greeting())
            .halign(Align::Start)
            .css_classes(["cc-greeting"])
            .build();
        greet_col.append(&greeting_lbl);

        let time_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(2)
            .halign(Align::End)
            .valign(Align::Center)
            .build();
        let time_top = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .halign(Align::End)
            .valign(Align::Baseline)
            .build();
        let head_clock_lbl = Label::builder()
            .label(format_head_clock())
            .valign(Align::Baseline)
            .css_classes(["cc-head-clock"])
            .build();
        let head_date_lbl = Label::builder()
            .label(format_head_date())
            .valign(Align::Baseline)
            .css_classes(["cc-head-date"])
            .build();
        time_top.append(&head_clock_lbl);
        time_top.append(&head_date_lbl);

        let sub_lbl = Label::builder()
            .label(format!("up {}", read_uptime()))
            .halign(Align::End)
            .css_classes(["cc-date-sub"])
            .build();
        time_col.append(&time_top);
        time_col.append(&sub_lbl);

        let head_sep = Box::builder()
            .width_request(1)
            .height_request(26)
            .valign(Align::Center)
            .css_classes(["cc-head-sep"])
            .build();

        let tab_bar = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(4)
            .valign(Align::Center)
            .css_classes(["cc-tabs"])
            .build();

        let tab_specs = [
            ("controls", "preferences-other-symbolic", "Controls"),
            ("overview", "view-grid-symbolic", "Overview"),
            ("monitor", "utilities-system-monitor-symbolic", "Monitor"),
            ("settings", "preferences-system-symbolic", "Settings"),
        ];
        let mut tab_buttons = Vec::new();
        for (id, icon_name, label) in tab_specs {
            let inner = Box::new(Orientation::Horizontal, 6);
            inner.set_halign(Align::Center);
            inner.append(&Image::builder().icon_name(icon_name).pixel_size(14).build());
            inner.append(&Label::new(Some(label)));
            let btn = Button::builder()
                .child(&inner)
                .can_focus(false)
                .css_classes(if id == "controls" {
                    vec!["cc-tab", "active"]
                } else {
                    vec!["cc-tab"]
                })
                .build();
            tab_bar.append(&btn);
            tab_buttons.push((id, btn));
        }
        let tab_buttons = Rc::new(tab_buttons);

        let util_box = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(4)
            .valign(Align::Center)
            .build();
        let edit_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("document-edit-symbolic")
                    .pixel_size(15)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Atur Posisi Widget")
            .css_classes(["popup-icon-btn"])
            .build();
        let capture_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("camera-photo-symbolic")
                    .pixel_size(15)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Screenshot & Rekam Layar")
            .css_classes(["popup-icon-btn"])
            .build();
        let close_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(15)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Tutup (Esc)")
            .css_classes(["popup-icon-btn"])
            .build();
        util_box.append(&edit_btn);
        util_box.append(&capture_btn);
        util_box.append(&close_btn);

        let head_top = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .valign(Align::Center)
            .hexpand(true)
            .build();
        head_top.append(&avatar);
        head_top.append(&greet_col);
        head_top.append(&util_box);

        head_row.append(&head_top);
        head_row.append(&time_col);
        head_row.append(&head_sep);
        head_row.append(&tab_bar);

        // === Stack Konten Tab (slide directional + morph + interpolasi tinggi) ===
        let stack = Stack::builder()
            .transition_type(StackTransitionType::SlideLeftRight)
            .transition_duration(if motion::reduced_motion() {
                0
            } else {
                motion::dur(320)
            })
            .interpolate_size(true)
            .hhomogeneous(true)
            .vhomogeneous(false)
            .css_classes(["cc-stack"])
            .build();

        // --- TAB 1: CONTROLS ---
        let controls_body = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(20)
            .hexpand(true)
            .build();

        let left_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(16)
            .hexpand(true)
            .build();

        let tiles_fixed = gtk::Fixed::builder()
            .hexpand(true)
            .vexpand(false)
            .height_request(TILE_GRID_H)
            .overflow(gtk::Overflow::Hidden)
            .build();

        let wifi_tile = QuickTile::new_hero(
            SVG_WIFI,
            "Wi-Fi",
            "...",
            settings.borrow().wifi_card_bg.as_deref(),
        );
        let bt_tile = QuickTile::new(SVG_BLUETOOTH, "Bluetooth", "...");
        let dnd_tile = QuickTile::new(SVG_DND, "Do not disturb", "Off");
        let night_tile = QuickTile::new(SVG_NIGHT_LIGHT, "Night light", "Off");
        let awake_tile = QuickTile::new(SVG_AWAKE, "Stay awake", "Off");
        let airplane_tile = QuickTile::new(SVG_AIRPLANE, "Airplane mode", "Off");
        let power_tile = QuickTile::new(SVG_POWER_MODE, "Power mode", "Balanced");
        let wall_tile = QuickTile::new(SVG_WALLPAPER, "Wallpaper", "Static / Live");
        let theme_tile = QuickTile::new(SVG_THEME, "Theme", settings.borrow().theme.label());

        dnd_tile.button.add_css_class("tone-mauve");
        night_tile.button.add_css_class("tone-yellow");
        awake_tile.button.add_css_class("tone-green");
        airplane_tile.button.add_css_class("tone-yellow");
        power_tile.button.add_css_class("tone-teal");

        let (initial_anchor, initial_order) =
            load_tile_layout(settings.borrow().cc_tile_order.as_deref());
        let wifi_anchor = Rc::new(Cell::new(initial_anchor));
        let tile_order: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(initial_order));

        let make_state = |id: &'static str, btn: &Button| TileAnimState {
            id,
            button: btn.clone(),
            cur_x: 0.0,
            cur_y: 0.0,
            cur_w: 180.0,
            cur_h: if id == "wifi" {
                2.0 * TILE_ROW_H + TILE_GAP
            } else {
                TILE_ROW_H
            },
            tgt_x: 0.0,
            tgt_y: 0.0,
            tgt_w: 180.0,
            tgt_h: if id == "wifi" {
                2.0 * TILE_ROW_H + TILE_GAP
            } else {
                TILE_ROW_H
            },
        };
        let tile_states: Rc<RefCell<Vec<TileAnimState>>> = Rc::new(RefCell::new(vec![
            make_state("wifi", &wifi_tile.button),
            make_state("bt", &bt_tile.button),
            make_state("dnd", &dnd_tile.button),
            make_state("night", &night_tile.button),
            make_state("awake", &awake_tile.button),
            make_state("airplane", &airplane_tile.button),
            make_state("power", &power_tile.button),
            make_state("wall", &wall_tile.button),
            make_state("theme", &theme_tile.button),
        ]));
        for st in tile_states.borrow().iter() {
            st.button.set_hexpand(false);
            st.button.set_vexpand(false);
            st.button.set_halign(Align::Start);
            st.button.set_valign(Align::Start);
            tiles_fixed.put(&st.button, 0.0, 0.0);
        }
        let tile_dragging: Rc<Cell<Option<&'static str>>> = Rc::new(Cell::new(None));
        let tile_animating: Rc<Cell<bool>> = Rc::new(Cell::new(false));
        let tile_last_width: Rc<Cell<i32>> = Rc::new(Cell::new(0));
        // Penempatan awal (snap sesuai lebar default mode Center / Sidebar)
        let init_w = if settings.borrow().cc_style == ControlCenterStyle::Sidebar {
            394.0
        } else {
            610.0
        };
        apply_tile_targets(
            &tiles_fixed,
            &tile_states,
            &tile_order.borrow(),
            wifi_anchor.get(),
            init_w,
            true,
        );

        // 3 Slider Card
        let sliders_box = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .css_classes(["cc-sliders"])
            .build();

        let (vol_row, vol_icon, vol_adj, vol_scale, vol_pct) =
            build_slider_row("Volume", "audio-volume-high-symbolic");
        let (mic_row, mic_icon, mic_adj, mic_scale, mic_pct) =
            build_slider_row("Microphone", "audio-input-microphone-symbolic");
        let (bright_row, bright_val, bright_wave, bright_pct) =
            build_wavy_slider_row("Brightness", SVG_SLIDER);

        sliders_box.append(&vol_row);
        sliders_box.append(&mic_row);
        sliders_box.append(&bright_row);

        left_col.append(&tiles_fixed);
        left_col.append(&sliders_box);

        // Kolom Kanan: Media Card + 5 Tombol Daya
        let right_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(16)
            .width_request(380)
            .build();

        let media_card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .vexpand(true)
            .css_classes(["cc-media-card"])
            .build();

        let media_tag = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .halign(Align::Start)
            .valign(Align::Center)
            .css_classes(["cc-media-tag"])
            .build();
        let media_tag_icon = Image::builder()
            .icon_name("audio-x-generic-symbolic")
            .pixel_size(13)
            .build();
        let media_tag_lbl = Label::builder()
            .label("NOTHING PLAYING")
            .css_classes(["cc-media-tag-lbl"])
            .build();
        media_tag.append(&media_tag_icon);
        media_tag.append(&media_tag_lbl);

        // Konten tengah media card agar gap tidak terlalu besar
        let media_body = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .valign(Align::Center)
            .vexpand(true)
            .build();

        let media_stage = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(0)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();

        let art_box = Box::builder()
            .width_request(184)
            .height_request(184)
            .hexpand(false)
            .vexpand(false)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();

        let media_art_pix: Rc<RefCell<Option<Pixbuf>>> = Rc::new(RefCell::new(None));
        let media_art_style = Rc::new(Cell::new(settings.borrow().media_art_style));
        let media_art_angle = Rc::new(Cell::new(0.0_f64));
        let media_art_playing = Rc::new(Cell::new(false));
        let media_art_spinning = Rc::new(Cell::new(false));

        let media_art_area = DrawingArea::builder()
            .content_width(184)
            .content_height(184)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();
        {
            let pb_draw = media_art_pix.clone();
            let st_draw = media_art_style.clone();
            let ang_draw = media_art_angle.clone();
            media_art_area.set_draw_func(move |_, cr, w, h| {
                draw_media_art(
                    cr,
                    w as f64,
                    h as f64,
                    pb_draw.borrow().as_ref(),
                    st_draw.get(),
                    ang_draw.get(),
                );
            });
        }
        art_box.append(&media_art_area);

        let media_has = Rc::new(Cell::new(false));
        let media_disc = DrawingArea::builder()
            .content_width(0)
            .content_height(0)
            .valign(Align::Center)
            .visible(false)
            .build();
        let has_draw = media_has.clone();
        media_disc.set_draw_func(move |_, cr, w, h| {
            draw_vinyl_disc(cr, w as f64, h as f64, has_draw.get());
        });

        media_stage.append(&art_box);

        let media_meta = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(3)
            .halign(Align::Center)
            .build();

        let media_title = Label::builder()
            .label("Nothing playing")
            .halign(Align::Center)
            .xalign(0.5)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(28)
            .css_classes(["cc-media-title"])
            .build();

        let media_artist = Label::builder()
            .label("Play something and it shows up here")
            .halign(Align::Center)
            .xalign(0.5)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(34)
            .css_classes(["cc-media-artist"])
            .build();

        media_meta.append(&media_title);
        media_meta.append(&media_artist);

        media_body.append(&media_stage);
        media_body.append(&media_meta);

        let transport_row = CenterBox::builder().hexpand(true).build();
        let transport = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .halign(Align::Center)
            .build();

        let prev_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("media-skip-backward-symbolic")
                    .pixel_size(16)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Sebelumnya")
            .css_classes(["cc-media-btn"])
            .build();

        let media_play_icon = Image::builder()
            .icon_name("media-playback-start-symbolic")
            .pixel_size(20)
            .build();
        let play_btn = Button::builder()
            .child(&media_play_icon)
            .can_focus(false)
            .tooltip_text("Putar / Jeda")
            .css_classes(["cc-media-play"])
            .build();

        let next_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("media-skip-forward-symbolic")
                    .pixel_size(16)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Berikutnya")
            .css_classes(["cc-media-btn"])
            .build();

        let raise_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("view-fullscreen-symbolic")
                    .pixel_size(15)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Buka pemutar media")
            .css_classes(["cc-media-btn"])
            .build();

        transport.append(&prev_btn);
        transport.append(&play_btn);
        transport.append(&next_btn);
        transport_row.set_center_widget(Some(&transport));
        transport_row.set_end_widget(Some(&raise_btn));

        media_card.append(&media_tag);
        media_card.append(&media_body);
        media_card.append(&transport_row);

        // 5 Tombol Daya (SVG dinamis)
        let power_actions = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .homogeneous(true)
            .build();

        let (lock_btn, lock_img) = build_power_action(SVG_LOCK, "Lock", false);
        let (sleep_btn, sleep_img) = build_power_action(SVG_SLEEP, "Sleep", false);
        let (logout_btn, logout_img) = build_power_action(SVG_LOGOUT, "Log out", false);
        let (restart_btn, restart_img) = build_power_action(SVG_RESTART, "Restart", false);
        let (off_btn, off_img) = build_power_action(SVG_POWEROFF, "Shut down", true);

        let power_icons = vec![
            (lock_btn.clone(), lock_img, SVG_LOCK),
            (sleep_btn.clone(), sleep_img, SVG_SLEEP),
            (logout_btn.clone(), logout_img, SVG_LOGOUT),
            (restart_btn.clone(), restart_img, SVG_RESTART),
            (off_btn.clone(), off_img, SVG_POWEROFF),
        ];

        power_actions.append(&lock_btn);
        power_actions.append(&sleep_btn);
        power_actions.append(&logout_btn);
        power_actions.append(&restart_btn);
        power_actions.append(&off_btn);

        right_col.append(&media_card);
        right_col.append(&power_actions);

        controls_body.append(&left_col);
        controls_body.append(&right_col);
        stack.add_named(&controls_body, Some("controls"));

        // --- TAB 2: MONITOR ---
        let (monitor_page, monitor_refs) = build_monitor_tab();
        stack.add_named(&monitor_page, Some("monitor"));

        card.append(&head_row);
        card.append(&stack);

        // Satu path Cairo utuh untuk mode Sidebar menyatu dengan bar:
        // top-left concave ear + seluruh background card + bottom-left concave ear (100% tanpa seam warna!)
        let sidebar_bg = DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .can_target(false)
            .visible(false)
            .build();
        sidebar_bg.set_draw_func(move |_, cr, w, h| {
            let wf = w as f64;
            let hf = h as f64;
            let r = 18.0_f64.min(hf * 0.25).min(wf * 0.25);
            if wf <= r + 1.0 || hf <= 2.0 * r {
                return;
            }
            let _ = cr.save();
            cr.set_operator(cairo::Operator::Clear);
            let _ = cr.paint();
            let _ = cr.restore();

            let _ = cr.save();
            cr.set_operator(cairo::Operator::Over);
            cr.new_path();
            cr.move_to(0.0, 0.0);
            cr.line_to(wf, 0.0);
            cr.line_to(wf, hf);
            cr.line_to(0.0, hf);
            // Bottom-left concave ear (rounded keluar ke tepi bawah layar)
            cr.arc_negative(0.0, hf - r, r, std::f64::consts::FRAC_PI_2, 0.0);
            // Sisi kiri lurus
            cr.line_to(r, r);
            // Top-left concave ear (rounded keluar menyatu ke bar atas)
            cr.arc_negative(0.0, r, r, 0.0, -std::f64::consts::FRAC_PI_2);
            cr.close_path();

            let pal = theme::current_palette();
            let (br, bg, bb) = pal.bg_rgb();
            cr.set_source_rgb(br, bg, bb);
            let _ = cr.fill();
            let _ = cr.restore();
        });
        {
            let weak_bg = sidebar_bg.downgrade();
            theme::on_change(move || {
                if let Some(a) = weak_bg.upgrade() {
                    a.queue_draw();
                }
            });
        }

        let sidebar_shell = gtk::Overlay::builder()
            .vexpand(true)
            .valign(Align::Fill)
            .halign(Align::End)
            .build();
        sidebar_shell.set_child(Some(&sidebar_bg));
        sidebar_shell.add_overlay(&card);
        sidebar_shell.set_measure_overlay(&card, true);

        let sidebar_revealer = Revealer::builder()
            .transition_type(RevealerTransitionType::None)
            .transition_duration(0)
            .reveal_child(true)
            .vexpand(true)
            .valign(Align::Fill)
            .halign(Align::Fill)
            .child(&sidebar_shell)
            .build();
        scrim.set_center_widget(Some(&sidebar_revealer));

        if motion::reduced_motion() {
            window.add_css_class("reduced-motion");
            stack.set_transition_duration(0);
        }

        window.set_child(Some(&scrim));

        let (cmd_tx, cmd_rx) = mpsc::channel::<ControlCmd>();
        let (snap_tx, snap_rx) = mpsc::channel::<(u64, ControlSnapshot)>();
        let snap_rx = Arc::new(Mutex::new(snap_rx));

        thread::spawn(move || {
            for cmd in cmd_rx {
                let reply_id = match cmd {
                    ControlCmd::Refresh(id) => Some(id),
                    ControlCmd::ToggleWifi(id, on) => {
                        let arg = if on { "on" } else { "off" };
                        let _ = Command::new("nmcli").args(["radio", "wifi", arg]).status();
                        Some(id)
                    }
                    ControlCmd::ToggleBluetooth(id, on) => {
                        let arg = if on { "on" } else { "off" };
                        let _ = Command::new("bluetoothctl").args(["power", arg]).status();
                        Some(id)
                    }
                    ControlCmd::ToggleAirplane(id, on) => {
                        let arg = if on { "off" } else { "on" };
                        let _ = Command::new("nmcli").args(["radio", "all", arg]).status();
                        let _ = Command::new("rfkill")
                            .args([if on { "block" } else { "unblock" }, "all"])
                            .status();
                        Some(id)
                    }
                    ControlCmd::CyclePower(id, next) => {
                        let _ = Command::new("powerprofilesctl")
                            .args(["set", next.as_cli()])
                            .status();
                        Some(id)
                    }
                    ControlCmd::SetVolume(pct) => {
                        let val = format!("{:.2}", pct.clamp(0, 100) as f32 / 100.0);
                        let _ = Command::new("wpctl")
                            .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "0"])
                            .status();
                        let _ = Command::new("wpctl")
                            .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &val])
                            .status();
                        None
                    }
                    ControlCmd::SetMic(pct) => {
                        let val = format!("{:.2}", pct.clamp(0, 100) as f32 / 100.0);
                        let _ = Command::new("wpctl")
                            .args(["set-mute", "@DEFAULT_AUDIO_SOURCE@", "0"])
                            .status();
                        let _ = Command::new("wpctl")
                            .args(["set-volume", "@DEFAULT_AUDIO_SOURCE@", &val])
                            .status();
                        None
                    }
                    ControlCmd::SetBrightness(pct) => {
                        set_backlight_percent(pct.clamp(5, 100));
                        None
                    }
                    ControlCmd::MprisAction(id, bus, method) => {
                        call_mpris_method(&bus, method);
                        Some(id)
                    }
                };

                if let Some(id) = reply_id {
                    if snap_tx.send((id, read_control_snapshot())).is_err() {
                        return;
                    }
                }
            }
        });

        let ui = Rc::new(UiRefs {
            avatar_view,
            greeting_lbl,
            head_clock_lbl,
            sub_lbl,
            wifi_tile,
            bt_tile,
            dnd_tile,
            night_tile,
            awake_tile,
            airplane_tile,
            power_tile,
            wall_tile,
            theme_tile,
            vol_adj,
            vol_pct,
            vol_icon,
            mic_adj,
            mic_pct,
            mic_icon,
            bright_row,
            bright_val,
            bright_wave,
            bright_pct,
            media_tag_lbl,
            media_tag_icon,
            media_title,
            media_artist,
            media_play_icon,
            media_art_area,
            media_art_pix,
            media_art_style,
            media_art_angle,
            media_art_playing,
            media_art_spinning,
            media_art_url: RefCell::new(None),
            media_has,
            media_disc,
            mpris_bus: RefCell::new(None),
            wifi_state: Cell::new(false),
            bt_state: Cell::new(false),
            bt_avail: Cell::new(false),
            airplane_state: Cell::new(false),
            power_state: Cell::new(PowerProfile::Balanced),
            updating_sliders: Cell::new(false),
            power_icons,
        });

        let cc = Self {
            window: window.clone(),
            scrim: scrim.clone(),
            sidebar_revealer,
            sidebar_shell,
            sidebar_bg,
            card: card.clone(),
            head_row: head_row.clone(),
            time_col: time_col.clone(),
            head_sep: head_sep.clone(),
            tab_bar: tab_bar.clone(),
            controls_body: controls_body.clone(),
            right_col: right_col.clone(),
            tiles_fixed: tiles_fixed.clone(),
            tile_states,
            tile_dragging,
            tile_animating,
            tile_last_width,
            wifi_anchor,
            edit_btn: edit_btn.clone(),
            edit_mode: Rc::new(Cell::new(false)),
            edit_pick: Rc::new(Cell::new(None)),
            tile_order,
            stack: stack.clone(),
            tab_buttons: tab_buttons.clone(),
            settings: settings.clone(),
            cmd_tx: cmd_tx.clone(),
            snap_rx,
            ui: ui.clone(),
            monitor: Rc::new(monitor_refs),
            polling: Rc::new(Cell::new(false)),
            latest_req: Rc::new(Cell::new(0)),
            monitor_active: Rc::new(Cell::new(false)),
            anim_gen: Rc::new(Cell::new(0)),
            inhibit_child: Rc::new(RefCell::new(None)),
            dnd_on: Rc::new(Cell::new(false)),
            night_on: Rc::new(Cell::new(false)),
        };
        cc.apply_layout_mode(settings.borrow().cc_style);

        let key_ctrl = EventControllerKey::new();
        let cc_esc = cc.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if cc_esc.edit_mode.get() {
                    cc_esc.set_edit_mode(false);
                } else {
                    cc_esc.close();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key_ctrl);

        let click_scrim = GestureClick::builder().button(1).build();
        let cc_scrim = cc.clone();
        let card_ref = card.clone();
        click_scrim.connect_pressed(move |_, _, x, y| {
            let inside = card_ref
                .compute_bounds(&cc_scrim.window)
                .is_some_and(|b| b.contains_point(&gtk::graphene::Point::new(x as f32, y as f32)));
            if !inside {
                cc_scrim.close();
            }
        });
        scrim.add_controller(click_scrim);

        let cc_close = cc.clone();
        close_btn.connect_clicked(move |_| cc_close.close());

        let cc_edit = cc.clone();
        edit_btn.connect_clicked(move |_| cc_edit.toggle_edit_mode());

        // Drag-to-reorder cair 60fps untuk SEMUA 9 widget (termasuk Wi-Fi 2x2, Bluetooth, DND).
        // Tile yang diseret mengikuti kursor 1:1; tile lain mengalir halus mengisi ruang kosong seperti air!
        {
            let drag_reorder = GestureDrag::builder()
                .button(1)
                .propagation_phase(gtk::PropagationPhase::Capture)
                .build();
            let drag_start: Rc<Cell<(f64, f64)>> = Rc::new(Cell::new((0.0, 0.0)));
            let grab_off: Rc<Cell<(f64, f64)>> = Rc::new(Cell::new((0.0, 0.0)));
            let drag_claimed: Rc<Cell<bool>> = Rc::new(Cell::new(false));
            let drag_dirty: Rc<Cell<bool>> = Rc::new(Cell::new(false));
            let drag_id_slot: Rc<Cell<Option<&'static str>>> = Rc::new(Cell::new(None));

            // Snap otomatis ketika lebar tiles_fixed berubah (misal pindah Center <-> Sidebar)
            {
                let tf = cc.tiles_fixed.clone();
                let st_r = cc.tile_states.clone();
                let ord_r = cc.tile_order.clone();
                let anc_r = cc.wifi_anchor.clone();
                let lw = cc.tile_last_width.clone();
                let drg = cc.tile_dragging.clone();
                cc.tiles_fixed.add_tick_callback(move |w, _| {
                    let cur_w = w.width();
                    if cur_w > 40 && cur_w != lw.get() && drg.get().is_none() {
                        lw.set(cur_w);
                        apply_tile_targets(
                            &tf,
                            &st_r,
                            &ord_r.borrow(),
                            anc_r.get(),
                            cur_w as f64,
                            true,
                        );
                    }
                    glib::ControlFlow::Continue
                });
            }

            let cc_b = cc.clone();
            let start_b = drag_start.clone();
            let off_b = grab_off.clone();
            let claimed_b = drag_claimed.clone();
            let dirty_b = drag_dirty.clone();
            let id_b = drag_id_slot.clone();
            drag_reorder.connect_drag_begin(move |_, x, y| {
                id_b.set(None);
                claimed_b.set(false);
                dirty_b.set(false);
                if !cc_b.edit_mode.get() {
                    return;
                }
                let hit = cc_b.tile_states.borrow().iter().find_map(|st| {
                    if x >= st.cur_x
                        && x <= st.cur_x + st.cur_w
                        && y >= st.cur_y
                        && y <= st.cur_y + st.cur_h
                    {
                        Some((st.id, x - st.cur_x, y - st.cur_y))
                    } else {
                        None
                    }
                });
                if let Some((tid, ox, oy)) = hit {
                    id_b.set(Some(tid));
                    start_b.set((x, y));
                    off_b.set((ox, oy));
                }
            });

            let cc_u = cc.clone();
            let start_u = drag_start.clone();
            let off_u = grab_off.clone();
            let claimed_u = drag_claimed.clone();
            let dirty_u = drag_dirty.clone();
            let id_u = drag_id_slot.clone();
            drag_reorder.connect_drag_update(move |gesture, dx, dy| {
                let Some(moving_id) = id_u.get() else {
                    return;
                };
                if !cc_u.edit_mode.get() {
                    return;
                }
                if !claimed_u.get() {
                    if dx.hypot(dy) <= 6.0 {
                        return;
                    }
                    claimed_u.set(true);
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    cc_u.edit_pick.set(None);
                    cc_u.tile_dragging.set(Some(moving_id));
                    // Naikkan tile yang diseret ke lapisan paling atas
                    if let Some(btn) = cc_u
                        .tile_states
                        .borrow()
                        .iter()
                        .find(|s| s.id == moving_id)
                        .map(|s| s.button.clone())
                    {
                        btn.insert_before(&cc_u.tiles_fixed, None::<&gtk::Widget>);
                    }
                    for (tid, btn) in cc_u.movable_tiles() {
                        motion::set_class(btn, "cc-tile-pick", tid == moving_id);
                    }
                }

                let total_w = (cc_u.tiles_fixed.width() as f64).max(300.0);
                let col_w = (total_w - 2.0 * TILE_GAP) / 3.0;
                let step_x = col_w + TILE_GAP;
                let step_y = TILE_ROW_H + TILE_GAP;

                // Posisikan tile yang diseret 1:1 mengikuti kursor, namun TERKUNCI di dalam batas grid
                // agar ukuran Control Center tidak pernah melar saat digeser!
                let (mw, mh) = {
                    let states = cc_u.tile_states.borrow();
                    let Some(st) = states.iter().find(|s| s.id == moving_id) else {
                        return;
                    };
                    (st.cur_w, st.cur_h)
                };
                let (sx, sy) = start_u.get();
                let (ox, oy) = off_u.get();
                let ptr_x = sx + dx;
                let ptr_y = sy + dy;
                let nx = (ptr_x - ox).clamp(0.0, (total_w - mw).max(0.0));
                let ny = (ptr_y - oy).clamp(0.0, (TILE_GRID_H as f64 - mh).max(0.0));

                {
                    let mut states = cc_u.tile_states.borrow_mut();
                    if let Some(st) = states.iter_mut().find(|s| s.id == moving_id) {
                        st.cur_x = nx;
                        st.cur_y = ny;
                    }
                }
                if let Some(btn) = cc_u
                    .tile_states
                    .borrow()
                    .iter()
                    .find(|s| s.id == moving_id)
                    .map(|s| s.button.clone())
                {
                    cc_u.tiles_fixed.move_(&btn, nx, ny);
                }

                let mut changed = false;
                if moving_id == "wifi" {
                    // Hitung anchor 2x2 terdekat dari titik tengah Wi-Fi
                    let cx = nx + mw * 0.5;
                    let cy = ny + mh * 0.5;
                    let acol = ((cx / step_x) - 1.0).round().clamp(0.0, 1.0) as i32;
                    let arow = ((cy / step_y) - 1.0).round().clamp(0.0, 2.0) as i32;
                    let next_anc = (acol, arow);
                    if next_anc != cc_u.wifi_anchor.get() {
                        cc_u.wifi_anchor.set(next_anc);
                        changed = true;
                    }
                } else {
                    // Hit-test pointer terhadap 8 slot non-wifi (berurutan kiri->kanan, atas->bawah)
                    let slots = free_cells_for_anchor(cc_u.wifi_anchor.get());
                    let hit_slot = slots.iter().position(|&(c, r)| {
                        let bx = c as f64 * step_x;
                        let by = r as f64 * step_y;
                        ptr_x >= bx - 4.0
                            && ptr_x <= bx + col_w + 4.0
                            && ptr_y >= by - 4.0
                            && ptr_y <= by + TILE_ROW_H + 4.0
                    });
                    if let Some(to_idx) = hit_slot {
                        let mut order = cc_u.tile_order.borrow_mut();
                        if let Some(from_idx) = order.iter().position(|&k| k == moving_id) {
                            if from_idx != to_idx && to_idx < order.len() {
                                let moved = order.remove(from_idx);
                                order.insert(to_idx, moved);
                                changed = true;
                            }
                        }
                    }
                }

                if changed {
                    dirty_u.set(true);
                    apply_tile_targets(
                        &cc_u.tiles_fixed,
                        &cc_u.tile_states,
                        &cc_u.tile_order.borrow(),
                        cc_u.wifi_anchor.get(),
                        total_w,
                        false,
                    );
                    start_tile_anim(
                        &cc_u.tiles_fixed,
                        &cc_u.tile_states,
                        &cc_u.tile_dragging,
                        &cc_u.tile_animating,
                    );
                }
            });

            let cc_e = cc.clone();
            let claimed_e = drag_claimed;
            let dirty_e = drag_dirty;
            let id_e = drag_id_slot;
            drag_reorder.connect_drag_end(move |_, _, _| {
                let _ = id_e.take();
                let was_claimed = claimed_e.replace(false);
                let was_dirty = dirty_e.replace(false);
                cc_e.tile_dragging.set(None);

                if was_claimed {
                    for (_, btn) in cc_e.movable_tiles() {
                        motion::set_class(btn, "cc-tile-pick", false);
                    }
                    // Biarkan tile yang baru dilepas meluncur halus masuk ke slot tujuannya!
                    start_tile_anim(
                        &cc_e.tiles_fixed,
                        &cc_e.tile_states,
                        &cc_e.tile_dragging,
                        &cc_e.tile_animating,
                    );
                }
                if was_dirty {
                    cc_e.save_tile_layout();
                }
            });

            tiles_fixed.add_controller(drag_reorder);
        }

        let cc_cap = cc.clone();
        let open_cap = Rc::new(on_open_capture);
        capture_btn.connect_clicked(move |_| {
            cc_cap.close();
            open_cap();
        });

        let open_set = Rc::new(on_open_settings);
        for &(id, ref btn) in tab_buttons.iter() {
            let cc_tab = cc.clone();
            let set_cb = open_set.clone();
            btn.connect_clicked(move |_| {
                if id == "overview" {
                    cc_tab.close();
                    ipc::toggle_overview();
                    return;
                }
                if id == "settings" {
                    cc_tab.close();
                    set_cb();
                    return;
                }
                cc_tab.select_tab(id);
            });
        }

        let cc_wifi = cc.clone();
        ui.wifi_tile.button.connect_clicked(move |_| {
            if cc_wifi.handle_edit_tile_click("wifi") {
                return;
            }
            let next = !cc_wifi.ui.wifi_state.get();
            cc_wifi.ui.wifi_state.set(next);
            cc_wifi
                .ui
                .wifi_tile
                .set_state(next, if next { "Menyambungkan..." } else { "Off" });
            cc_wifi.send_tracked(move |id| ControlCmd::ToggleWifi(id, next));
        });

        let cc_bt = cc.clone();
        ui.bt_tile.button.connect_clicked(move |_| {
            if cc_bt.handle_edit_tile_click("bt") {
                return;
            }
            if !cc_bt.ui.bt_avail.get() {
                return;
            }
            let next = !cc_bt.ui.bt_state.get();
            cc_bt.ui.bt_state.set(next);
            cc_bt
                .ui
                .bt_tile
                .set_state(next, if next { "On" } else { "Off" });
            cc_bt.send_tracked(move |id| ControlCmd::ToggleBluetooth(id, next));
        });

        let cc_dnd = cc.clone();
        ui.dnd_tile.button.connect_clicked(move |_| {
            if cc_dnd.handle_edit_tile_click("dnd") {
                return;
            }
            let next = !cc_dnd.dnd_on.get();
            cc_dnd.dnd_on.set(next);
            cc_dnd
                .ui
                .dnd_tile
                .set_state(next, if next { "On" } else { "Off" });
            toggle_dnd_daemon(next);
        });

        let cc_night = cc.clone();
        ui.night_tile.button.connect_clicked(move |_| {
            if cc_night.handle_edit_tile_click("night") {
                return;
            }
            let next = !cc_night.night_on.get();
            cc_night.night_on.set(next);
            cc_night
                .ui
                .night_tile
                .set_state(next, if next { "On" } else { "Off" });
            toggle_night_light(next);
        });

        let cc_awake = cc.clone();
        ui.awake_tile.button.connect_clicked(move |_| {
            if cc_awake.handle_edit_tile_click("awake") {
                return;
            }
            let mut slot = cc_awake.inhibit_child.borrow_mut();
            if let Some(mut child) = slot.take() {
                let _ = child.kill();
                let _ = child.wait();
                cc_awake.ui.awake_tile.set_state(false, "Off");
            } else {
                let child = Command::new("systemd-inhibit")
                    .args([
                        "--what=idle",
                        "--who=DawnShell",
                        "--why=Stay awake",
                        "sleep",
                        "infinity",
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok();
                let active = child.is_some();
                *slot = child;
                cc_awake
                    .ui
                    .awake_tile
                    .set_state(active, if active { "On" } else { "Off" });
            }
        });

        let cc_air = cc.clone();
        ui.airplane_tile.button.connect_clicked(move |_| {
            if cc_air.handle_edit_tile_click("airplane") {
                return;
            }
            let next = !cc_air.ui.airplane_state.get();
            cc_air.ui.airplane_state.set(next);
            cc_air
                .ui
                .airplane_tile
                .set_state(next, if next { "On" } else { "Off" });
            cc_air.send_tracked(move |id| ControlCmd::ToggleAirplane(id, next));
        });

        let cc_pwr = cc.clone();
        ui.power_tile.button.connect_clicked(move |_| {
            if cc_pwr.handle_edit_tile_click("power") {
                return;
            }
            let next = match cc_pwr.ui.power_state.get() {
                PowerProfile::PowerSaver => PowerProfile::Balanced,
                PowerProfile::Balanced => PowerProfile::Performance,
                PowerProfile::Performance => PowerProfile::PowerSaver,
            };
            cc_pwr.ui.power_state.set(next);
            cc_pwr
                .ui
                .power_tile
                .set_state(next == PowerProfile::Performance, next.label());
            cc_pwr.send_tracked(move |id| ControlCmd::CyclePower(id, next));
        });

        let cc_wall = cc.clone();
        let open_wall = Rc::new(on_open_wallpaper);
        ui.wall_tile.button.connect_clicked(move |_| {
            if cc_wall.handle_edit_tile_click("wall") {
                return;
            }
            cc_wall.close();
            open_wall();
        });

        let cc_theme = cc.clone();
        ui.theme_tile.button.connect_clicked(move |_| {
            if cc_theme.handle_edit_tile_click("theme") {
                return;
            }
            let next = {
                let mut s = cc_theme.settings.borrow_mut();
                let target = if s.theme.is_dark() {
                    ThemeId::NordLight
                } else {
                    ThemeId::Nord
                };
                s.theme = target;
                s.save();
                target
            };
            crate::theme::apply(next);
            cc_theme
                .ui
                .theme_tile
                .set_state(!next.is_dark(), next.label());
            cc_theme.refresh_all_svgs();
        });

        let ui_v = ui.clone();
        let tx_v = cmd_tx.clone();
        vol_scale.connect_value_changed(move |s| {
            let val = s.value().round() as i32;
            ui_v.vol_pct.set_label(&format!("{val}%"));
            if !ui_v.updating_sliders.get() {
                let _ = tx_v.send(ControlCmd::SetVolume(val));
            }
        });

        let ui_m = ui.clone();
        let tx_m = cmd_tx.clone();
        mic_scale.connect_value_changed(move |s| {
            let val = s.value().round() as i32;
            ui_m.mic_pct.set_label(&format!("{val}%"));
            if !ui_m.updating_sliders.get() {
                let _ = tx_m.send(ControlCmd::SetMic(val));
            }
        });

        let drag_b = GestureDrag::builder().button(1).build();
        let drag_start_x = Rc::new(Cell::new(0.0));
        {
            let wv = ui.bright_wave.clone();
            let bval = ui.bright_val.clone();
            let bpct = ui.bright_pct.clone();
            let tx_b = cmd_tx.clone();
            let sx = drag_start_x.clone();
            drag_b.connect_drag_begin(move |_, x, _| {
                sx.set(x);
                let frac = (x / (wv.width() as f64).max(1.0)).clamp(0.05, 1.0);
                bval.set(frac);
                let pct = (frac * 100.0).round() as i32;
                bpct.set_label(&format!("{pct}%"));
                wv.queue_draw();
                let _ = tx_b.send(ControlCmd::SetBrightness(pct));
            });
        }
        {
            let wv = ui.bright_wave.clone();
            let bval = ui.bright_val.clone();
            let bpct = ui.bright_pct.clone();
            let tx_b = cmd_tx.clone();
            let sx = drag_start_x;
            drag_b.connect_drag_update(move |_, dx, _| {
                let x = sx.get() + dx;
                let frac = (x / (wv.width() as f64).max(1.0)).clamp(0.05, 1.0);
                bval.set(frac);
                let pct = (frac * 100.0).round() as i32;
                bpct.set_label(&format!("{pct}%"));
                wv.queue_draw();
                let _ = tx_b.send(ControlCmd::SetBrightness(pct));
            });
        }
        ui.bright_wave.add_controller(drag_b);

        for (btn, method) in [
            (prev_btn, "Previous"),
            (play_btn, "PlayPause"),
            (next_btn, "Next"),
            (raise_btn, "Raise"),
        ] {
            let cc_m = cc.clone();
            btn.connect_clicked(move |_| {
                if let Some(bus) = cc_m.ui.mpris_bus.borrow().clone() {
                    cc_m.send_tracked(move |id| ControlCmd::MprisAction(id, bus, method));
                }
            });
        }

        let cc_lock = cc.clone();
        lock_btn.connect_clicked(move |_| {
            cc_lock.close();
            lock_session();
        });
        let cc_sleep = cc.clone();
        sleep_btn.connect_clicked(move |_| {
            cc_sleep.close();
            spawn_detached("systemctl", &["suspend"]);
        });
        let cc_logout = cc.clone();
        logout_btn.connect_clicked(move |_| {
            cc_logout.close();
            spawn_detached("umbriel", &["msg", "session-quit"]);
        });
        let cc_restart = cc.clone();
        restart_btn.connect_clicked(move |_| {
            cc_restart.close();
            spawn_detached("systemctl", &["reboot"]);
        });
        let cc_off = cc.clone();
        off_btn.connect_clicked(move |_| {
            cc_off.close();
            spawn_detached("systemctl", &["poweroff"]);
        });

        cc
    }

    pub fn toggle(&self) {
        if self.window.is_visible() {
            self.close();
        } else {
            self.open("controls");
        }
    }

    pub fn open(&self, tab: &'static str) {
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);

        self.apply_layout_mode(self.settings.borrow().cc_style);
        self.set_edit_mode(false);
        self.select_tab(tab);
        self.sync_local_tiles();
        self.refresh_all_svgs();
        self.send_tracked(ControlCmd::Refresh);

        self.scrim.remove_css_class("open");
        let is_sidebar = self.settings.borrow().cc_style == ControlCenterStyle::Sidebar;
        if is_sidebar && !motion::reduced_motion() {
            // Slide fisik kanan → kiri via GTK4 Revealer native (tanpa pop/fade!)
            self.sidebar_revealer
                .set_transition_type(RevealerTransitionType::SlideLeft);
            self.sidebar_revealer.set_transition_duration(0);
            self.sidebar_revealer.set_reveal_child(false);
            self.scrim.add_css_class("open");
            self.window.present();

            let rev = self.sidebar_revealer.clone();
            let gen_ref = self.anim_gen.clone();
            let ticks = Cell::new(0u8);
            self.window.add_tick_callback(move |_, _| {
                if gen_ref.get() != gen {
                    return glib::ControlFlow::Break;
                }
                let n = ticks.get().saturating_add(1);
                ticks.set(n);
                if n >= 1 {
                    rev.set_transition_duration(motion::dur(320));
                    rev.set_reveal_child(true);
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        } else {
            self.sidebar_revealer
                .set_transition_type(RevealerTransitionType::None);
            self.sidebar_revealer.set_transition_duration(0);
            self.sidebar_revealer.set_reveal_child(true);
            self.window.present();

            let scrim = self.scrim.clone();
            let gen_ref = self.anim_gen.clone();
            let ticks = Cell::new(0u8);
            self.window.add_tick_callback(move |_, _| {
                if gen_ref.get() != gen {
                    return glib::ControlFlow::Break;
                }
                let n = ticks.get().saturating_add(1);
                ticks.set(n);
                if n >= 2 {
                    scrim.add_css_class("open");
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        }
    }

    pub fn close(&self) {
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);

        self.set_edit_mode(false);
        self.monitor_active.set(false);
        let is_sidebar = self.settings.borrow().cc_style == ControlCenterStyle::Sidebar;
        if is_sidebar && !motion::reduced_motion() {
            self.sidebar_revealer
                .set_transition_duration(motion::dur(240));
            self.sidebar_revealer.set_reveal_child(false);
        }
        self.scrim.remove_css_class("open");

        let dur = motion::dur(if is_sidebar { 260 } else { 160 });
        if dur == 0 || !self.window.is_visible() {
            self.window.set_visible(false);
            return;
        }
        let win = self.window.clone();
        let gen_ref = self.anim_gen.clone();
        glib::timeout_add_local_once(Duration::from_millis(dur as u64), move || {
            if gen_ref.get() == gen {
                win.set_visible(false);
            }
        });
    }

    fn apply_layout_mode(&self, style: ControlCenterStyle) {
        let is_sidebar = style == ControlCenterStyle::Sidebar;
        let (bar_style, bar_edge) = {
            let s = self.settings.borrow();
            (s.bar_style, s.bar_position)
        };
        let attach_frame = is_sidebar && bar_style == BarStyle::Frame;

        motion::set_class(&self.scrim, "sidebar-mode", is_sidebar);
        motion::set_class(&self.scrim, "bar-attached", attach_frame);
        motion::set_class(&self.card, "sidebar-mode", is_sidebar);
        motion::set_class(&self.card, "bar-attached", attach_frame);
        motion::set_class(
            &self.card,
            "bar-bottom",
            attach_frame && bar_edge == BarEdge::Bottom,
        );

        self.sidebar_bg.set_visible(attach_frame);
        self.card.set_margin_start(if attach_frame { 18 } else { 0 });
        if attach_frame {
            self.sidebar_bg.queue_draw();
        }

        self.scrim.set_center_widget(None::<&gtk::Widget>);
        self.scrim.set_end_widget(None::<&gtk::Widget>);
        if is_sidebar {
            // Biarkan top/bottom bar tetap terlihat 100% dan kartu menyatu tepat di tepinya
            self.window.set_layer(Layer::Top);
            self.window.set_exclusive_zone(0);
            self.window.set_margin(
                Edge::Top,
                if attach_frame && bar_edge == BarEdge::Top {
                    -1
                } else {
                    0
                },
            );
            self.window.set_margin(
                Edge::Bottom,
                if attach_frame && bar_edge == BarEdge::Bottom {
                    -1
                } else {
                    0
                },
            );

            self.scrim.set_orientation(Orientation::Horizontal);
            self.sidebar_shell.set_halign(Align::End);
            self.sidebar_shell.set_valign(Align::Fill);
            self.sidebar_shell.set_vexpand(true);
            self.sidebar_revealer.set_halign(Align::End);
            self.sidebar_revealer.set_valign(Align::Fill);
            self.sidebar_revealer.set_vexpand(true);
            self.card.set_halign(Align::End);
            self.card.set_vexpand(true);
            self.card.set_valign(Align::Fill);
            self.card.set_width_request(430);
            self.head_row.set_orientation(Orientation::Vertical);
            self.head_row.set_spacing(10);
            self.time_col.set_visible(false);
            self.head_sep.set_visible(false);
            self.tab_bar.set_homogeneous(true);
            self.tab_bar.set_hexpand(true);
            self.controls_body.set_orientation(Orientation::Vertical);
            self.right_col.set_width_request(-1);
            self.right_col.set_hexpand(true);
            self.scrim.set_end_widget(Some(&self.sidebar_revealer));
        } else {
            self.window.set_layer(Layer::Overlay);
            self.window.set_exclusive_zone(-1);
            self.window.set_margin(Edge::Top, 0);
            self.window.set_margin(Edge::Bottom, 0);

            self.scrim.set_orientation(Orientation::Vertical);
            self.sidebar_shell.set_halign(Align::Center);
            self.sidebar_shell.set_valign(Align::Center);
            self.sidebar_shell.set_vexpand(false);
            self.sidebar_revealer
                .set_transition_type(RevealerTransitionType::None);
            self.sidebar_revealer.set_reveal_child(true);
            self.sidebar_revealer.set_halign(Align::Center);
            self.sidebar_revealer.set_valign(Align::Center);
            self.sidebar_revealer.set_vexpand(false);
            self.card.set_halign(Align::Center);
            self.card.set_vexpand(false);
            self.card.set_valign(Align::Center);
            self.card.set_width_request(-1);
            self.head_row.set_orientation(Orientation::Horizontal);
            self.head_row.set_spacing(16);
            self.time_col.set_visible(true);
            self.head_sep.set_visible(true);
            self.tab_bar.set_homogeneous(false);
            self.tab_bar.set_hexpand(false);
            self.controls_body.set_orientation(Orientation::Horizontal);
            self.right_col.set_width_request(380);
            self.right_col.set_hexpand(false);
            self.scrim.set_center_widget(Some(&self.sidebar_revealer));
        }
    }

    fn toggle_edit_mode(&self) {
        let next = !self.edit_mode.get();
        self.set_edit_mode(next);
    }

    fn set_edit_mode(&self, on: bool) {
        self.edit_mode.set(on);
        self.edit_pick.set(None);
        self.tile_dragging.set(None);
        motion::set_class(&self.edit_btn, "cc-edit-active", on);
        for (_, btn) in self.movable_tiles() {
            motion::set_class(btn, "cc-editing", on);
            motion::set_class(btn, "cc-tile-pick", false);
        }
    }

    fn movable_tiles(&self) -> [(&'static str, &Button); 9] {
        [
            ("wifi", &self.ui.wifi_tile.button),
            ("bt", &self.ui.bt_tile.button),
            ("dnd", &self.ui.dnd_tile.button),
            ("night", &self.ui.night_tile.button),
            ("awake", &self.ui.awake_tile.button),
            ("airplane", &self.ui.airplane_tile.button),
            ("power", &self.ui.power_tile.button),
            ("wall", &self.ui.wall_tile.button),
            ("theme", &self.ui.theme_tile.button),
        ]
    }

    fn save_tile_layout(&self) {
        let (ac, ar) = self.wifi_anchor.get();
        let mut saved: Vec<String> = Vec::with_capacity(9);
        saved.push(format!("wifi@{ac},{ar}"));
        for id in self.tile_order.borrow().iter() {
            saved.push((*id).to_string());
        }
        let mut s = self.settings.borrow_mut();
        s.cc_tile_order = Some(saved);
        s.save();
    }

    fn handle_edit_tile_click(&self, id: &'static str) -> bool {
        if !self.edit_mode.get() {
            return false;
        }
        let Some(first) = self.edit_pick.get() else {
            self.edit_pick.set(Some(id));
            for (tid, btn) in self.movable_tiles() {
                motion::set_class(btn, "cc-tile-pick", tid == id);
            }
            return true;
        };
        if first == id {
            self.edit_pick.set(None);
            for (_, btn) in self.movable_tiles() {
                motion::set_class(btn, "cc-tile-pick", false);
            }
            return true;
        }

        // Tukar posisi kedua tile (termasuk Wi-Fi 2x2 yang berpindah anchor secara otomatis!)
        if first == "wifi" || id == "wifi" {
            let other = if first == "wifi" { id } else { first };
            let slots = free_cells_for_anchor(self.wifi_anchor.get());
            if let Some(pos) = self.tile_order.borrow().iter().position(|&k| k == other) {
                if let Some(&(c, r)) = slots.get(pos) {
                    let next_anc = (c.clamp(0, 1), r.clamp(0, 2));
                    self.wifi_anchor.set(next_anc);
                }
            }
        } else {
            let mut order = self.tile_order.borrow_mut();
            if let (Some(a), Some(b)) = (
                order.iter().position(|&k| k == first),
                order.iter().position(|&k| k == id),
            ) {
                order.swap(a, b);
            }
        }
        self.save_tile_layout();
        self.edit_pick.set(None);
        for (_, btn) in self.movable_tiles() {
            motion::set_class(btn, "cc-tile-pick", false);
        }

        let total_w = (self.tiles_fixed.width() as f64).max(300.0);
        apply_tile_targets(
            &self.tiles_fixed,
            &self.tile_states,
            &self.tile_order.borrow(),
            self.wifi_anchor.get(),
            total_w,
            false,
        );
        start_tile_anim(
            &self.tiles_fixed,
            &self.tile_states,
            &self.tile_dragging,
            &self.tile_animating,
        );
        true
    }

    pub fn set_reduced_motion(&self, reduced: bool) {
        motion::set_class(&self.window, "reduced-motion", reduced);
        self.stack
            .set_transition_duration(if reduced { 0 } else { motion::dur(320) });
    }

    pub fn apply_settings(&self, s: &Settings) {
        self.apply_layout_mode(s.cc_style);
        self.ui.avatar_view.set_path(s.profile_avatar.as_deref());
        self.ui.wifi_tile.set_bg_path(s.wifi_card_bg.as_deref());
        self.ui.media_art_style.set(s.media_art_style);
        self.ui.media_art_area.queue_draw();
        if s.media_art_style == MediaArtStyle::RoundedSpin && self.ui.media_art_playing.get() {
            start_media_spin(&self.window, &self.ui);
        }
        let name = s.display_name();
        self.ui
            .greeting_lbl
            .set_label(&format!("{}, {name}", format_greeting()));
    }

    fn refresh_all_svgs(&self) {
        let is_dark = theme::current_id().is_dark();
        motion::set_class(&self.window, "cc-dark", is_dark);
        motion::set_class(&self.window, "cc-light", !is_dark);

        self.ui.wifi_tile.refresh_icon();
        self.ui.bt_tile.refresh_icon();
        self.ui.dnd_tile.refresh_icon();
        self.ui.night_tile.refresh_icon();
        self.ui.awake_tile.refresh_icon();
        self.ui.airplane_tile.refresh_icon();
        self.ui.power_tile.refresh_icon();
        self.ui.wall_tile.refresh_icon();
        self.ui.theme_tile.refresh_icon();
        if self.ui.media_art_url.borrow().is_none() {
            self.ui.media_art_area.queue_draw();
        }
        for (btn, img, svg) in &self.ui.power_icons {
            apply_svg(img, btn, svg);
        }
    }

    fn select_tab(&self, tab: &str) {
        let same = self.stack.visible_child_name().as_deref() == Some(tab);
        self.stack.set_visible_child_name(tab);
        for &(id, ref btn) in self.tab_buttons.iter() {
            motion::set_class(btn, "active", id == tab);
        }

        if !same && !motion::reduced_motion() {
            self.stack.add_css_class("tab-morph");
            let stack = self.stack.clone();
            glib::timeout_add_local_once(Duration::from_millis(24), move || {
                stack.remove_css_class("tab-morph");
            });
        }

        if tab == "monitor" {
            self.start_monitor_loop();
        } else {
            self.monitor_active.set(false);
        }
    }

    fn sync_local_tiles(&self) {
        self.ui.greeting_lbl.set_label(&format_greeting());
        self.ui.head_clock_lbl.set_label(&format_head_clock());
        let s = self.settings.borrow();
        let wall_sub = match s.wallpaper.as_deref() {
            Some(p) if is_video_path(Path::new(p)) => "Live video",
            Some(_) => "Gambar statis",
            None => "Tema warna",
        };
        self.ui.wall_tile.set_state(s.wallpaper.is_some(), wall_sub);
        self.ui
            .theme_tile
            .set_state(!s.theme.is_dark(), s.theme.label());
    }

    fn send_tracked<F>(&self, build: F)
    where
        F: FnOnce(u64) -> ControlCmd,
    {
        let id = self.latest_req.get().wrapping_add(1);
        self.latest_req.set(id);
        let _ = self.cmd_tx.send(build(id));
        schedule_control_receive(
            self.snap_rx.clone(),
            self.ui.clone(),
            self.polling.clone(),
            self.latest_req.clone(),
        );
    }

    fn start_monitor_loop(&self) {
        update_monitor_ui(&self.monitor);
        if self.monitor_active.replace(true) {
            return;
        }
        let mon = self.monitor.clone();
        let active = self.monitor_active.clone();
        glib::timeout_add_local(Duration::from_millis(1500), move || {
            if !active.get() {
                return glib::ControlFlow::Break;
            }
            update_monitor_ui(&mon);
            glib::ControlFlow::Continue
        });
    }
}

fn schedule_control_receive(
    snap_rx: Arc<Mutex<mpsc::Receiver<(u64, ControlSnapshot)>>>,
    ui: Rc<UiRefs>,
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
                apply_control_snapshot(&ui, &snap);
                polling.set(false);
                return glib::ControlFlow::Break;
            }
            ticks.set(0);
        }

        let n = ticks.get().saturating_add(1);
        ticks.set(n);
        if n >= 80 {
            polling.set(false);
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

fn apply_control_snapshot(ui: &UiRefs, snap: &ControlSnapshot) {
    ui.head_clock_lbl.set_label(&format_head_clock());
    ui.sub_lbl.set_label(&format!("up {}", snap.uptime));

    ui.wifi_state.set(snap.wifi_on);
    ui.wifi_tile.set_state(snap.wifi_on, &snap.wifi_sub);

    ui.bt_avail.set(snap.bt_available);
    ui.bt_state.set(snap.bt_on);
    ui.bt_tile.set_state(snap.bt_on, &snap.bt_sub);

    ui.airplane_state.set(snap.airplane_on);
    ui.airplane_tile.set_state(
        snap.airplane_on,
        if snap.airplane_on { "On" } else { "Off" },
    );

    ui.power_state.set(snap.power_profile);
    ui.power_tile.set_state(
        snap.power_profile == PowerProfile::Performance,
        snap.power_profile.label(),
    );

    ui.updating_sliders.set(true);
    ui.vol_adj.set_value(snap.vol_pct as f64);
    ui.vol_pct.set_label(&format!("{}%", snap.vol_pct));
    ui.vol_icon
        .set_icon_name(Some(if snap.vol_muted || snap.vol_pct == 0 {
            "audio-volume-muted-symbolic"
        } else if snap.vol_pct < 45 {
            "audio-volume-low-symbolic"
        } else {
            "audio-volume-high-symbolic"
        }));

    ui.mic_adj.set_value(snap.mic_pct as f64);
    ui.mic_pct.set_label(&format!("{}%", snap.mic_pct));
    ui.mic_icon
        .set_icon_name(Some(if snap.mic_muted || snap.mic_pct == 0 {
            "microphone-sensitivity-muted-symbolic"
        } else {
            "audio-input-microphone-symbolic"
        }));

    if let Some(b) = snap.bright_pct {
        ui.bright_row.set_visible(true);
        ui.bright_val.set((b as f64 / 100.0).clamp(0.0, 1.0));
        ui.bright_pct.set_label(&format!("{b}%"));
        ui.bright_wave.queue_draw();
    } else {
        ui.bright_row.set_visible(false);
    }
    ui.updating_sliders.set(false);

    let has_media = snap.mpris.bus_name.is_some();
    *ui.mpris_bus.borrow_mut() = snap.mpris.bus_name.clone();
    ui.media_has.set(has_media);
    ui.media_art_playing.set(snap.mpris.playing);
    ui.media_disc.set_visible(false);
    ui.media_tag_lbl.set_label(if has_media {
        "NOW PLAYING"
    } else {
        "NOTHING PLAYING"
    });
    ui.media_tag_icon.set_icon_name(Some(if has_media {
        "audio-x-generic-symbolic"
    } else {
        "multimedia-player-symbolic"
    }));
    ui.media_title.set_label(&snap.mpris.title);
    ui.media_artist.set_label(&snap.mpris.artist);
    ui.media_play_icon
        .set_icon_name(Some(if snap.mpris.playing {
            "media-playback-pause-symbolic"
        } else {
            "media-playback-start-symbolic"
        }));
    let next_art = snap.mpris.art_url.clone();
    if *ui.media_art_url.borrow() != next_art {
        *ui.media_art_url.borrow_mut() = next_art.clone();
        let loaded = next_art.and_then(|url| load_album_art_pixbuf(&url, 320));
        *ui.media_art_pix.borrow_mut() = loaded;
        ui.media_art_area.queue_draw();
    }
    if snap.mpris.playing && ui.media_art_style.get() == MediaArtStyle::RoundedSpin {
        if let Some(root) = ui.media_art_area.root() {
            if let Some(win) = root.downcast_ref::<ApplicationWindow>() {
                start_media_spin(win, ui);
            }
        }
    }
}

fn start_media_spin(window: &ApplicationWindow, ui: &UiRefs) {
    if ui.media_art_spinning.replace(true) {
        return;
    }
    let win = window.clone();
    let area = ui.media_art_area.clone();
    let angle = ui.media_art_angle.clone();
    let playing = ui.media_art_playing.clone();
    let style = ui.media_art_style.clone();
    let spinning = ui.media_art_spinning.clone();
    glib::timeout_add_local(Duration::from_millis(33), move || {
        if !win.is_visible()
            || !playing.get()
            || style.get() != MediaArtStyle::RoundedSpin
            || motion::reduced_motion()
        {
            spinning.set(false);
            return glib::ControlFlow::Break;
        }
        let next = (angle.get() + 0.022) % std::f64::consts::TAU;
        angle.set(next);
        area.queue_draw();
        glib::ControlFlow::Continue
    });
}

fn draw_media_art(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    pixbuf: Option<&Pixbuf>,
    style: MediaArtStyle,
    angle: f64,
) {
    let size = w.min(h);
    if size <= 2.0 {
        return;
    }
    let cx = w * 0.5;
    let cy = h * 0.5;
    let pal = theme::current_palette();
    let (surf_r, surf_g, surf_b) = parse_rgb_hex(pal.bg);
    let (bd_r, bd_g, bd_b) = pal.border_rgb();
    let (acc_r, acc_g, acc_b) = parse_rgb_hex(pal.accent);

    match style {
        MediaArtStyle::Full => {
            let r = 18.0;
            draw_rounded_rect(cr, 1.0, 1.0, w - 2.0, h - 2.0, r);
            cr.set_source_rgb(surf_r, surf_g, surf_b);
            let _ = cr.fill_preserve();

            let _ = cr.save();
            cr.clip();
            if let Some(pb) = pixbuf {
                draw_cover_pixbuf(cr, pb, 0.0, 0.0, w, h);
            } else {
                draw_music_placeholder(cr, cx, cy, size * 0.22, (acc_r, acc_g, acc_b));
            }
            let _ = cr.restore();

            draw_rounded_rect(cr, 0.75, 0.75, w - 1.5, h - 1.5, r);
            cr.set_source_rgba(bd_r, bd_g, bd_b, 0.85);
            cr.set_line_width(1.2);
            let _ = cr.stroke();
        }
        MediaArtStyle::RoundedSpin => {
            let r = size * 0.5 - 3.0;
            // Bayangan piringan halus di bawah lingkaran
            cr.arc(cx, cy + 2.0, r, 0.0, std::f64::consts::TAU);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.24);
            let _ = cr.fill();

            let _ = cr.save();
            cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
            cr.clip();
            cr.set_source_rgb(surf_r, surf_g, surf_b);
            let _ = cr.paint();

            cr.translate(cx, cy);
            cr.rotate(angle);
            cr.translate(-cx, -cy);

            if let Some(pb) = pixbuf {
                draw_cover_pixbuf(cr, pb, cx - r, cy - r, r * 2.0, r * 2.0);
            } else {
                draw_music_placeholder(cr, cx, cy, r * 0.44, (acc_r, acc_g, acc_b));
            }
            let _ = cr.restore();

            // Cincin tepi & lubang tengah ala vinyl
            cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
            cr.set_source_rgba(bd_r, bd_g, bd_b, 0.95);
            cr.set_line_width(2.0);
            let _ = cr.stroke();

            cr.arc(cx, cy, 11.0, 0.0, std::f64::consts::TAU);
            cr.set_source_rgb(surf_r, surf_g, surf_b);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(acc_r, acc_g, acc_b, 0.75);
            cr.set_line_width(1.6);
            let _ = cr.stroke();

            cr.arc(cx, cy, 3.6, 0.0, std::f64::consts::TAU);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.55);
            let _ = cr.fill();
        }
    }
}

fn draw_cover_pixbuf(cr: &cairo::Context, pb: &Pixbuf, x: f64, y: f64, w: f64, h: f64) {
    let pw = pb.width() as f64;
    let ph = pb.height() as f64;
    if pw <= 0.0 || ph <= 0.0 {
        return;
    }
    let scale = (w / pw).max(h / ph);
    let dw = pw * scale;
    let dh = ph * scale;
    let _ = cr.save();
    cr.translate(x + (w - dw) * 0.5, y + (h - dh) * 0.5);
    cr.scale(scale, scale);
    cr.set_source_pixbuf(pb, 0.0, 0.0);
    let _ = cr.paint();
    let _ = cr.restore();
}

fn draw_music_placeholder(cr: &cairo::Context, cx: f64, cy: f64, r: f64, rgb: (f64, f64, f64)) {
    cr.set_source_rgba(rgb.0, rgb.1, rgb.2, 0.14);
    cr.arc(cx, cy, r * 1.4, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();

    cr.set_source_rgba(rgb.0, rgb.1, rgb.2, 0.90);
    cr.set_line_width(3.0);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    cr.move_to(cx - r * 0.3, cy + r * 0.35);
    cr.line_to(cx - r * 0.3, cy - r * 0.45);
    cr.line_to(cx + r * 0.48, cy - r * 0.65);
    cr.line_to(cx + r * 0.48, cy + r * 0.18);
    let _ = cr.stroke();
    cr.arc(cx - r * 0.48, cy + r * 0.38, r * 0.22, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
    cr.arc(cx + r * 0.30, cy + r * 0.22, r * 0.22, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
}

fn parse_rgb_hex(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.14, 0.16, 0.20);
    }
    let b = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(40) as f64 / 255.0;
    (b(0), b(2), b(4))
}

fn build_wavy_slider_row(
    name: &str,
    svg: &'static str,
) -> (Box, Rc<Cell<f64>>, DrawingArea, Label) {
    let row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .valign(Align::Center)
        .css_classes(["cc-slider-row"])
        .build();

    let title = Label::builder()
        .label(name)
        .width_chars(11)
        .xalign(0.0)
        .css_classes(["cc-slider-name"])
        .build();

    let icon = Image::builder()
        .pixel_size(15)
        .width_request(18)
        .css_classes(["cc-slider-icon"])
        .build();
    apply_svg(&icon, &row, svg);

    let val = Rc::new(Cell::new(0.5_f64));
    let wave = DrawingArea::builder()
        .hexpand(true)
        .content_height(26)
        .valign(Align::Center)
        .build();
    wave.set_cursor(gdk::Cursor::from_name("pointer", None).as_ref());

    let val_draw = val.clone();
    wave.set_draw_func(move |_, cr, w, h| {
        draw_wavy_slider(cr, w as f64, h as f64, val_draw.get());
    });

    let pct = Label::builder()
        .label("--%")
        .width_chars(4)
        .xalign(1.0)
        .css_classes(["cc-slider-pct"])
        .build();

    row.append(&title);
    row.append(&icon);
    row.append(&wave);
    row.append(&pct);

    (row, val, wave, pct)
}

fn draw_wavy_slider(cr: &cairo::Context, w: f64, h: f64, fraction: f64) {
    let pad = 6.0;
    let len = (w - pad * 2.0).max(10.0);
    let mid = h * 0.5;
    let hi = fraction.clamp(0.0, 1.0) * len;
    let gap = 7.0;
    let pal = theme::current_palette();
    let (ar, ag, ab) = parse_hex_rgb(pal.accent);
    let (tr, tg, tb) = parse_hex_rgb(pal.border);

    let rb = pad + hi + gap;
    if pad + len - rb > 1.0 {
        cr.set_source_rgb(tr, tg, tb);
        cr.set_line_width(4.0);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.new_path();
        cr.move_to(rb.min(pad + len), mid);
        cr.line_to(pad + len, mid);
        let _ = cr.stroke();
    }

    let wb = (hi - gap).max(0.0);
    if wb >= 2.0 {
        let edge = 10.0_f64.min(wb * 0.5);
        let k2 = std::f64::consts::TAU / 28.0;
        let amp = 3.2;
        cr.set_source_rgb(ar, ag, ab);
        cr.set_line_width(4.0);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.new_path();
        let mut x = 0.0_f64;
        let mut first = true;
        loop {
            let px = x.min(wb);
            let k = 1.0_f64.min(px / edge).min((wb - px) / edge);
            let y = mid + amp * k * (px * k2).sin();
            if first {
                cr.move_to(pad + px, y);
                first = false;
            } else {
                cr.line_to(pad + px, y);
            }
            if px >= wb {
                break;
            }
            x += 2.0;
        }
        let _ = cr.stroke();
    }

    let hx = pad + hi - 3.0;
    let hy = mid - 10.0;
    cr.set_source_rgb(ar, ag, ab);
    fill_rounded_rect(cr, hx, hy, 6.0, 20.0, 3.0);
}

fn draw_vinyl_disc(cr: &cairo::Context, w: f64, h: f64, has_media: bool) {
    if !has_media {
        return;
    }
    let r = (h * 0.46).min(66.0);
    let cx = (w - r - 6.0).max(r * 0.35);
    let cy = h * 0.5;
    let pal = theme::current_palette();
    let (sr, sg, sb) = parse_hex_rgb(pal.bg);
    let (ar, ag, ab) = parse_hex_rgb(pal.accent);
    let (br, bg, bb) = parse_hex_rgb(pal.surface);

    cr.set_source_rgb(sr * 0.75, sg * 0.75, sb * 0.75);
    cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();

    cr.set_source_rgba(0.0, 0.0, 0.0, 0.32);
    cr.set_line_width(1.2);
    for inset in [12.0, 24.0, 36.0] {
        if r - inset > 14.0 {
            cr.arc(cx, cy, r - inset, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
        }
    }

    cr.set_source_rgb(ar, ag, ab);
    cr.arc(cx, cy, 16.0, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();

    cr.set_source_rgb(br, bg, bb);
    cr.arc(cx, cy, 5.0, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
}

fn fill_rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_path();
    cr.arc(x + w - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, std::f64::consts::FRAC_PI_2);
    cr.arc(
        x + r,
        y + h - r,
        r,
        std::f64::consts::FRAC_PI_2,
        std::f64::consts::PI,
    );
    cr.arc(
        x + r,
        y + r,
        r,
        std::f64::consts::PI,
        3.0 * std::f64::consts::FRAC_PI_2,
    );
    cr.close_path();
    let _ = cr.fill();
}

fn parse_hex_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.53, 0.75, 0.82);
    }
    let byte = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(160) as f64 / 255.0;
    (byte(0), byte(2), byte(4))
}

fn build_slider_row(name: &str, icon_name: &str) -> (Box, Image, Adjustment, Scale, Label) {
    let row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .valign(Align::Center)
        .css_classes(["cc-slider-row"])
        .build();

    let title = Label::builder()
        .label(name)
        .width_chars(11)
        .xalign(0.0)
        .css_classes(["cc-slider-name"])
        .build();

    let icon = Image::builder()
        .icon_name(icon_name)
        .pixel_size(15)
        .width_request(18)
        .css_classes(["cc-slider-icon"])
        .build();

    let adj = Adjustment::new(50.0, 0.0, 100.0, 1.0, 5.0, 0.0);
    let scale = Scale::builder()
        .orientation(Orientation::Horizontal)
        .adjustment(&adj)
        .draw_value(false)
        .hexpand(true)
        .css_classes(["cc-scale"])
        .build();

    let pct = Label::builder()
        .label("--%")
        .width_chars(4)
        .xalign(1.0)
        .css_classes(["cc-slider-pct"])
        .build();

    row.append(&title);
    row.append(&icon);
    row.append(&scale);
    row.append(&pct);

    (row, icon, adj, scale, pct)
}

fn build_power_action(svg: &'static str, label: &str, danger: bool) -> (Button, Image) {
    let inner = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(4)
        .halign(Align::Center)
        .valign(Align::Center)
        .build();
    let img = Image::builder().pixel_size(17).build();
    inner.append(&img);
    inner.append(
        &Label::builder()
            .label(label)
            .css_classes(["cc-power-lbl"])
            .build(),
    );

    let btn = Button::builder()
        .child(&inner)
        .height_request(60)
        .can_focus(false)
        .css_classes(if danger {
            vec!["cc-power-btn", "danger"]
        } else {
            vec!["cc-power-btn"]
        })
        .build();

    apply_svg(&img, &btn, svg);
    (btn, img)
}

fn build_monitor_tab() -> (Box, MonitorRefs) {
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

fn update_monitor_ui(mon: &MonitorRefs) {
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

fn read_control_snapshot() -> ControlSnapshot {
    let (wifi_on, wifi_sub) = read_wifi_state();
    let (bt_available, bt_on, bt_sub) = read_bluetooth_state();
    let airplane_on = !wifi_on && (!bt_available || !bt_on);
    let power_profile = Command::new("powerprofilesctl")
        .arg("get")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| PowerProfile::parse(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or(PowerProfile::Balanced);

    let (vol_pct, vol_muted) = read_wpctl_volume("@DEFAULT_AUDIO_SINK@");
    let (mic_pct, mic_muted) = read_wpctl_volume("@DEFAULT_AUDIO_SOURCE@");
    let bright_pct = read_backlight_percent();
    let mpris = read_mpris_state();

    ControlSnapshot {
        wifi_on,
        wifi_sub,
        bt_available,
        bt_on,
        bt_sub,
        airplane_on,
        power_profile,
        vol_pct,
        vol_muted,
        mic_pct,
        mic_muted,
        bright_pct,
        mpris,
        uptime: read_uptime(),
    }
}

fn read_wifi_state() -> (bool, String) {
    let enabled = Command::new("nmcli")
        .args(["radio", "wifi"])
        .output()
        .ok()
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "enabled");
    if !enabled {
        return (false, "Off".to_string());
    }
    let ssid = Command::new("nmcli")
        .args(["-t", "-f", "ACTIVE,SSID", "dev", "wifi"])
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .find_map(|l| l.strip_prefix("yes:"))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "On".to_string());
    (true, ssid)
}

fn read_bluetooth_state() -> (bool, bool, String) {
    let has_adapter = fs::read_dir("/sys/class/bluetooth")
        .ok()
        .is_some_and(|mut rd| rd.next().is_some());
    if !has_adapter {
        return (false, false, "No adapter".to_string());
    }
    let powered = Command::new("bluetoothctl")
        .arg("show")
        .output()
        .ok()
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("Powered: yes"));
    (
        true,
        powered,
        if powered { "On" } else { "Off" }.to_string(),
    )
}

fn read_wpctl_volume(target: &str) -> (i32, bool) {
    Command::new("wpctl")
        .args(["get-volume", target])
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
        .unwrap_or((0, true))
}

fn find_backlight() -> Option<(String, PathBuf)> {
    let entries = fs::read_dir("/sys/class/backlight").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if path.join("brightness").is_file() && path.join("max_brightness").is_file() {
            return Some((name, path));
        }
    }
    None
}

fn read_backlight_percent() -> Option<i32> {
    let (_, path) = find_backlight()?;
    let cur: f64 = fs::read_to_string(path.join("brightness"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let max: f64 = fs::read_to_string(path.join("max_brightness"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    if max <= 0.0 {
        return None;
    }
    Some(((cur / max) * 100.0).round().clamp(0.0, 100.0) as i32)
}

fn set_backlight_percent(pct: i32) {
    let Some((name, path)) = find_backlight() else {
        return;
    };
    let Ok(max) = fs::read_to_string(path.join("max_brightness"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .ok_or(())
    else {
        return;
    };
    let target = ((max as f64 * pct.clamp(5, 100) as f64) / 100.0)
        .round()
        .clamp(1.0, max as f64) as u32;

    if let Ok(conn) = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE) {
        let args = ("backlight", name.as_str(), target).to_variant();
        let _ = conn.call_sync(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
            "SetBrightness",
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            1000,
            gio::Cancellable::NONE,
        );
    }
}

fn read_mpris_state() -> MprisState {
    let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return MprisState::default();
    };
    let Ok(reply) = conn.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
        None,
        None,
        gio::DBusCallFlags::NONE,
        600,
        gio::Cancellable::NONE,
    ) else {
        return MprisState::default();
    };

    let Some(names_var) = reply.child_value(0).get::<Vec<String>>() else {
        return MprisState::default();
    };

    let players: Vec<String> = names_var
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
        .collect();

    let mut fallback: Option<MprisState> = None;
    for bus in players {
        let status = get_mpris_prop(&conn, &bus, "PlaybackStatus")
            .and_then(|v| v.get::<String>())
            .unwrap_or_default();
        let playing = status == "Playing";

        let (title, artist, art_url) = get_mpris_prop(&conn, &bus, "Metadata")
            .map(|v| parse_mpris_metadata(&v))
            .unwrap_or_default();

        // Jika URL gambar berupa http/https, cache lokal di worker thread agar UI tidak nge-lag
        let resolved_art = art_url.and_then(|u| resolve_art_to_local_path(&u));

        let state = MprisState {
            bus_name: Some(bus),
            playing,
            title: if title.is_empty() {
                "Media aktif".to_string()
            } else {
                title
            },
            artist: if artist.is_empty() {
                if playing {
                    "Sedang diputar".to_string()
                } else {
                    "Dijeda".to_string()
                }
            } else {
                artist
            },
            art_url: resolved_art,
        };

        if playing {
            return state;
        }
        if fallback.is_none() {
            fallback = Some(state);
        }
    }

    fallback.unwrap_or_default()
}

fn get_mpris_prop(conn: &gio::DBusConnection, bus: &str, prop: &str) -> Option<glib::Variant> {
    let args = ("org.mpris.MediaPlayer2.Player", prop).to_variant();
    let reply = conn
        .call_sync(
            Some(bus),
            "/org/mpris/MediaPlayer2",
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            500,
            gio::Cancellable::NONE,
        )
        .ok()?;
    reply.child_value(0).get::<glib::Variant>()
}

fn parse_mpris_metadata(meta: &glib::Variant) -> (String, String, Option<String>) {
    let mut title = String::new();
    let mut artist = String::new();
    let mut art_url: Option<String> = None;
    let n = meta.n_children();
    for i in 0..n {
        let entry = meta.child_value(i);
        if entry.n_children() < 2 {
            continue;
        }
        let Some(key) = entry.child_value(0).get::<String>() else {
            continue;
        };
        let Some(val) = entry.child_value(1).get::<glib::Variant>() else {
            continue;
        };
        if key == "xesam:title" {
            if let Some(t) = val.get::<String>() {
                title = t;
            }
        } else if key == "xesam:artist" {
            if let Some(arr) = val.get::<Vec<String>>() {
                artist = arr.join(", ");
            }
        } else if key == "mpris:artUrl" {
            if let Some(u) = val.get::<String>() {
                if !u.trim().is_empty() {
                    art_url = Some(u);
                }
            }
        }
    }
    (title, artist, art_url)
}

fn resolve_art_to_local_path(url: &str) -> Option<String> {
    if let Some(rest) = url.strip_prefix("file://") {
        let file = gio::File::for_uri(url);
        if let Some(p) = file.path() {
            if p.exists() {
                return Some(p.to_string_lossy().to_string());
            }
        }
        let decoded = rest.replace("%20", " ");
        if Path::new(&decoded).exists() {
            return Some(decoded);
        }
        return None;
    }
    if url.starts_with("http://") || url.starts_with("https://") {
        let hash = url
            .bytes()
            .fold(14695981039346656037u64, |acc, b| acc.wrapping_mul(1099511628211) ^ b as u64);
        let cache_path = format!("/tmp/dawnshell-art-{hash:x}");
        if Path::new(&cache_path).exists() {
            return Some(cache_path);
        }
        let ok = Command::new("curl")
            .args(["-fsSL", "--max-time", "4", "-o", &cache_path, url])
            .status()
            .is_ok_and(|s| s.success());
        if ok && Path::new(&cache_path).exists() {
            return Some(cache_path);
        }
        let _ = fs::remove_file(&cache_path);
        return None;
    }
    if Path::new(url).exists() {
        return Some(url.to_string());
    }
    None
}

fn load_album_art_pixbuf(path: &str, size: i32) -> Option<Pixbuf> {
    Pixbuf::from_file_at_scale(path, size, size, true).ok()
}

fn call_mpris_method(bus: &str, method: &str) {
    let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return;
    };
    let iface = if method == "Raise" {
        "org.mpris.MediaPlayer2"
    } else {
        "org.mpris.MediaPlayer2.Player"
    };
    let _ = conn.call_sync(
        Some(bus),
        "/org/mpris/MediaPlayer2",
        iface,
        method,
        None,
        None,
        gio::DBusCallFlags::NONE,
        600,
        gio::Cancellable::NONE,
    );
}

fn format_head_clock() -> String {
    glib::DateTime::now_local()
        .and_then(|dt| dt.format("%H:%M"))
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "--:--".to_string())
}

fn format_head_date() -> String {
    glib::DateTime::now_local()
        .and_then(|dt| dt.format("%A %-d %B"))
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn format_greeting() -> String {
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
    let hour = glib::DateTime::now_local()
        .map(|dt| dt.hour())
        .unwrap_or(12);
    let greet = match hour {
        5..=11 => "Good morning",
        12..=16 => "Good afternoon",
        17..=20 => "Good evening",
        _ => "Good night",
    };
    format!("{greet}, {user}")
}

fn read_uptime() -> String {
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

fn toggle_dnd_daemon(on: bool) {
    let _ = Command::new("makoctl")
        .args(["mode", if on { "-a" } else { "-r" }, "do-not-disturb"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let _ = Command::new("dunstctl")
        .args(["set-paused", if on { "true" } else { "false" }])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn toggle_night_light(on: bool) {
    if on {
        let _ = Command::new("wlsunset")
            .args(["-T", "4500"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    } else {
        let _ = Command::new("pkill")
            .args(["-x", "wlsunset"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

fn lock_session() {
    for (bin, args) in [
        ("dawnshell-ctl", &["lock"][..]),
        ("hyprlock", &[][..]),
        ("swaylock", &[][..]),
        ("loginctl", &["lock-session"][..]),
    ] {
        if Command::new(bin)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return;
        }
    }
}

fn load_tile_layout(saved: Option<&[String]>) -> ((i32, i32), Vec<&'static str>) {
    const DEFAULT_SMALL: [&str; 8] = [
        "bt", "dnd", "night", "awake", "airplane", "power", "wall", "theme",
    ];
    let mut anchor = (0, 0);
    let Some(list) = saved else {
        return (anchor, DEFAULT_SMALL.to_vec());
    };
    let mut out: Vec<&'static str> = Vec::with_capacity(8);
    for raw in list {
        if let Some(coords) = raw.strip_prefix("wifi@") {
            let mut parts = coords.split(',');
            if let (Some(c), Some(r)) = (
                parts.next().and_then(|v| v.parse::<i32>().ok()),
                parts.next().and_then(|v| v.parse::<i32>().ok()),
            ) {
                anchor = (c.clamp(0, 1), r.clamp(0, 2));
            }
            continue;
        }
        if let Some(&k) = DEFAULT_SMALL.iter().find(|&&d| d == raw.as_str()) {
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    for &k in &DEFAULT_SMALL {
        if !out.contains(&k) {
            out.push(k);
        }
    }
    (anchor, out)
}

/// 8 sel kosong (kiri->kanan, atas->bawah) di grid 3x4 setelah Wi-Fi 2x2 menempati `(ac, ar)`.
fn free_cells_for_anchor(anchor: (i32, i32)) -> [(i32, i32); 8] {
    let ac = anchor.0.clamp(0, 1);
    let ar = anchor.1.clamp(0, 2);
    let mut out = [(0, 0); 8];
    let mut idx = 0;
    for r in 0..4 {
        for c in 0..3 {
            let in_wifi = c >= ac && c < ac + 2 && r >= ar && r < ar + 2;
            if !in_wifi && idx < 8 {
                out[idx] = (c, r);
                idx += 1;
            }
        }
    }
    out
}

fn apply_tile_targets(
    fixed: &gtk::Fixed,
    tile_states: &Rc<RefCell<Vec<TileAnimState>>>,
    order: &[&'static str],
    wifi_anchor: (i32, i32),
    total_w: f64,
    snap: bool,
) {
    let col_w = ((total_w - 2.0 * TILE_GAP) / 3.0).max(60.0);
    let step_x = col_w + TILE_GAP;
    let step_y = TILE_ROW_H + TILE_GAP;
    let ac = wifi_anchor.0.clamp(0, 1);
    let ar = wifi_anchor.1.clamp(0, 2);
    let slots = free_cells_for_anchor((ac, ar));

    let mut states = tile_states.borrow_mut();
    for st in states.iter_mut() {
        let (tx, ty, tw, th) = if st.id == "wifi" {
            (
                ac as f64 * step_x,
                ar as f64 * step_y,
                2.0 * col_w + TILE_GAP,
                2.0 * TILE_ROW_H + TILE_GAP,
            )
        } else {
            let pos = order.iter().position(|&k| k == st.id).unwrap_or(0).min(7);
            let (c, r) = slots[pos];
            (c as f64 * step_x, r as f64 * step_y, col_w, TILE_ROW_H)
        };
        st.tgt_x = tx;
        st.tgt_y = ty;
        st.tgt_w = tw;
        st.tgt_h = th;
        if snap {
            st.cur_x = tx;
            st.cur_y = ty;
            st.cur_w = tw;
            st.cur_h = th;
            st.button
                .set_size_request(tw.round() as i32, th.round() as i32);
            fixed.move_(&st.button, tx, ty);
        }
    }
}

/// Animasi 60fps VSync cairan (exponential smooth glide) agar perpindahan setiap tile terlihat jelas.
fn start_tile_anim(
    fixed: &gtk::Fixed,
    tile_states: &Rc<RefCell<Vec<TileAnimState>>>,
    dragging: &Rc<Cell<Option<&'static str>>>,
    animating: &Rc<Cell<bool>>,
) {
    if animating.replace(true) {
        return;
    }
    let st_ref = tile_states.clone();
    let drg_ref = dragging.clone();
    let anim_ref = animating.clone();
    let last_us = Cell::new(0i64);
    fixed.add_tick_callback(move |w, fc| {
        let now_us = fc.frame_time();
        let prev = last_us.replace(now_us);
        let dt = if prev == 0 {
            1.0 / 60.0
        } else {
            ((now_us - prev) as f64 / 1_000_000.0).clamp(0.001, 0.05)
        };
        let k = if motion::reduced_motion() {
            1.0
        } else {
            1.0 - (-dt * 14.0).exp()
        };

        let cur_drag = drg_ref.get();
        let mut any_moving = false;
        let Some(fixed_w) = w.downcast_ref::<gtk::Fixed>() else {
            anim_ref.set(false);
            return glib::ControlFlow::Break;
        };

        for st in st_ref.borrow_mut().iter_mut() {
            if cur_drag == Some(st.id) {
                any_moving = true;
                continue;
            }
            let dx = st.tgt_x - st.cur_x;
            let dy = st.tgt_y - st.cur_y;
            let dw = st.tgt_w - st.cur_w;
            let dh = st.tgt_h - st.cur_h;
            if dx.abs() > 0.35 || dy.abs() > 0.35 || dw.abs() > 0.35 || dh.abs() > 0.35 {
                st.cur_x += dx * k;
                st.cur_y += dy * k;
                st.cur_w += dw * k;
                st.cur_h += dh * k;
                any_moving = true;
            } else {
                st.cur_x = st.tgt_x;
                st.cur_y = st.tgt_y;
                st.cur_w = st.tgt_w;
                st.cur_h = st.tgt_h;
            }
            st.button
                .set_size_request(st.cur_w.round() as i32, st.cur_h.round() as i32);
            fixed_w.move_(&st.button, st.cur_x, st.cur_y);
        }

        if any_moving {
            glib::ControlFlow::Continue
        } else {
            anim_ref.set(false);
            glib::ControlFlow::Break
        }
    });
}

fn spawn_detached(bin: &str, args: &[&str]) {
    let _ = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}
