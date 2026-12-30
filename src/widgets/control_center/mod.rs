mod backend;
mod icons;
mod media;
mod monitor;

use backend::{
    call_mpris_method, load_album_art_pixbuf, lock_session, read_control_snapshot,
    set_backlight_percent, spawn_detached, toggle_dnd_daemon, ControlCmd,
    ControlSnapshot,
};
use icons::{
    apply_svg, draw_rounded_rect, load_hero_bg, SVG_AIRPLANE, SVG_AWAKE, SVG_BLUETOOTH,
    SVG_DND, SVG_LOCK, SVG_LOGOUT, SVG_NIGHT_LIGHT, SVG_POWEROFF, SVG_POWER_MODE, SVG_RESTART,
    SVG_SLEEP, SVG_SLIDER, SVG_THEME, SVG_WALLPAPER, SVG_WIFI,
};
use media::{
    build_power_action, build_slider_row, build_wavy_slider_row, draw_media_art, draw_vinyl_disc,
    start_media_spin,
};
use monitor::{build_monitor_tab, read_uptime, update_monitor_ui, MonitorRefs};

use crate::desktop::is_video_path;
use crate::ipc;
use crate::motion;
use crate::motion::attached_shape::smoothstep;
use crate::settings::{BarEdge, BarStyle, ControlCenterStyle, MediaArtStyle, ReadingPreset, Settings};
use crate::theme::{self, ThemeId};
use crate::widgets::avatar::AvatarView;
use crate::widgets::battery_popup::PowerProfile;
use crate::widgets::state_layer;
use gtk::cairo;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Adjustment, Align, Application, ApplicationWindow, Box, Button, CenterBox,
    DrawingArea, EventControllerKey, GestureClick, GestureDrag, Image, Label, Orientation,
    Overflow, PolicyType, ScrolledWindow, Stack, StackTransitionType,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;


#[derive(Clone)]
struct QuickTile {
    button: Button,
    icon: Image,
    title: Label,
    subtitle: Label,
    svg: &'static str,
    bg_pixbuf: Option<Rc<RefCell<Option<Pixbuf>>>>,
    bg_area: Option<DrawingArea>,
    bg_anim: Option<Rc<RefCell<Option<gtk::gdk_pixbuf::PixbufAnimationIter>>>>,
    bg_anim_gen: Rc<std::cell::Cell<u64>>,
}

impl QuickTile {
    /// Tile kompak dengan SVG dinamis (ikon lingkaran di kiri + judul & status + opsional panah `>`).
    fn new(svg: &'static str, title: &str, subtitle_text: &str) -> Self {
        Self::new_inner(svg, title, subtitle_text, false)
    }

    fn new_chained(svg: &'static str, title: &str, subtitle_text: &str) -> Self {
        Self::new_inner(svg, title, subtitle_text, true)
    }

    fn new_inner(svg: &'static str, title: &str, subtitle_text: &str, has_chevron: bool) -> Self {
        let root = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .hexpand(true)
            .halign(Align::Fill)
            .valign(Align::Center)
            .build();

        let icon_circle = Box::builder()
            .width_request(30)
            .height_request(30)
            .hexpand(false)
            .vexpand(false)
            .halign(Align::Start)
            .valign(Align::Center)
            .css_classes(["cc-tile-icon-circle"])
            .build();

        let icon = Image::builder()
            .pixel_size(15)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["cc-tile-icon"])
            .build();
        icon_circle.append(&icon);

        let text_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(1)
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
        if has_chevron {
            let chev = Image::builder()
                .icon_name("go-next-symbolic")
                .pixel_size(12)
                .halign(Align::End)
                .valign(Align::Center)
                .css_classes(["cc-tile-chevron"])
                .build();
            root.append(&chev);
        }

        let button = Button::builder()
            .child(&root)
            .height_request(54)
            .can_focus(false)
            .css_classes(["cc-tile"])
            .build();
        state_layer::attach_child(&button, 13.0);

        apply_svg(&icon, &button, svg);

        Self {
            button,
            icon,
            title: title_lbl,
            subtitle,
            svg,
            bg_pixbuf: None,
            bg_area: None,
            bg_anim: None,
            bg_anim_gen: Rc::new(std::cell::Cell::new(0)),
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
            .width_request(40)
            .height_request(40)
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
            .label("Click for Wi-Fi")
            .halign(Align::Start)
            .xalign(0.0)
            .css_classes(["cc-tile-hint"])
            .build();

        bottom.append(&title_lbl);
        bottom.append(&subtitle);
        bottom.append(&hint);

        root.append(&top);
        root.append(&bottom);

        let (initial_pix, initial_iter) = load_hero_bg(initial_bg);
        let bg_pixbuf: Rc<RefCell<Option<Pixbuf>>> = Rc::new(RefCell::new(initial_pix));
        let bg_anim = Rc::new(RefCell::new(initial_iter));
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
                draw_rounded_rect(cr, 0.0, 0.0, wf, hf, 13.5);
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
                    grad.add_color_stop_rgba(0.0, br, bg, bb, 0.24);
                    grad.add_color_stop_rgba(0.52, br, bg, bb, 0.58);
                    grad.add_color_stop_rgba(1.0, br, bg, bb, 0.90);
                } else {
                    grad.add_color_stop_rgba(0.0, br, bg, bb, 0.18);
                    grad.add_color_stop_rgba(0.52, br, bg, bb, 0.54);
                    grad.add_color_stop_rgba(1.0, br, bg, bb, 0.88);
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
        state_layer::attach_overlay(&button, &overlay, 13.5);
        motion::set_class(&button, "has-bg", bg_pixbuf.borrow().is_some());

        apply_svg(&icon, &button, svg);

        Self {
            button,
            icon,
            title: title_lbl,
            subtitle,
            svg,
            bg_pixbuf: Some(bg_pixbuf),
            bg_area: Some(bg_area),
            bg_anim: Some(bg_anim),
            bg_anim_gen: Rc::new(std::cell::Cell::new(0)),
        }
    }

    fn set_bg_path(&self, path: Option<&str>) {
        if let (Some(slot), Some(area)) = (&self.bg_pixbuf, &self.bg_area) {
            let (next, iter) = load_hero_bg(path);
            let has = next.is_some();
            *slot.borrow_mut() = next;
            if let Some(anim_slot) = &self.bg_anim {
                *anim_slot.borrow_mut() = iter;
            }
            motion::set_class(&self.button, "has-bg", has);
            area.queue_draw();
            self.start_bg_animation();
        }
    }

    fn stop_bg_animation(&self) {
        self.bg_anim_gen.set(self.bg_anim_gen.get().wrapping_add(1));
    }

    /// Putar frame GIF mengikuti delay tiap frame; berhenti sendiri
    /// saat background diganti statis/kosong atau Control Center ditutup.
    fn start_bg_animation(&self) {
        let gen = self.bg_anim_gen.get().wrapping_add(1);
        self.bg_anim_gen.set(gen);
        let (Some(slot), Some(area), Some(anim_slot)) =
            (&self.bg_pixbuf, &self.bg_area, &self.bg_anim)
        else {
            return;
        };
        if anim_slot.borrow().is_none() || motion::reduced_motion() {
            return;
        }
        let slot = slot.clone();
        let area = area.clone();
        let anim_slot = anim_slot.clone();
        let gen_ref = self.bg_anim_gen.clone();
        fn step(
            slot: Rc<RefCell<Option<Pixbuf>>>,
            area: DrawingArea,
            anim_slot: Rc<RefCell<Option<gtk::gdk_pixbuf::PixbufAnimationIter>>>,
            gen_ref: Rc<std::cell::Cell<u64>>,
            gen: u64,
        ) {
            let delay = {
                let mut guard = anim_slot.borrow_mut();
                let Some(iter) = guard.as_mut() else { return };
                let delay = iter.delay_time().map(|d| d.as_millis() as u64).unwrap_or(100).max(20);
                iter.advance(std::time::SystemTime::now());
                *slot.borrow_mut() = Some(iter.pixbuf());
                delay
            };
            area.queue_draw();
            glib::timeout_add_local_once(
                std::time::Duration::from_millis(delay),
                move || {
                    if gen_ref.get() == gen {
                        // Tetap lanjut walau belum mapped (CC baru
                        // dibuka); frame berikutnya tampil saat mapped.
                        step(slot, area, anim_slot, gen_ref, gen);
                    }
                },
            );
        }
        step(slot, area, anim_slot, gen_ref, gen);
    }

    fn set_state(&self, active: bool, sub: &str) {
        motion::set_class(&self.button, "active", active);
        self.subtitle.set_label(sub);
        apply_svg(&self.icon, &self.button, self.svg);
    }

    fn set_title(&self, title: &str) {
        self.title.set_label(title);
    }

    fn refresh_icon(&self) {
        apply_svg(&self.icon, &self.button, self.svg);
    }
}

pub(super) struct UiRefs {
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
    bright_adj: Adjustment,
    bright_pct2: Label,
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

const TILE_GAP: f64 = 8.0;
thread_local! {
    static TILE_ROW_H_CELL: Cell<f64> = const { Cell::new(86.0) };
    static TILE_COLS_CELL: Cell<i32> = const { Cell::new(3) };
}
/// Kolom grid dari lebar konten bersih target (bukan alokasi lama):
/// 3 kolom bila muat >=380px, selain itu 2 kolom (reflow penuh).
fn cols_for_width(avail_w: f64) -> i32 {
    if avail_w >= 380.0 { 3 } else { 2 }
}
fn tile_cols() -> i32 {
    TILE_COLS_CELL.with(|c| c.get())
}
fn set_tile_cols(cols: i32) {
    TILE_COLS_CELL.with(|c| c.set(cols));
}
fn tile_row_h() -> f64 {
    TILE_ROW_H_CELL.with(|c| c.get())
}
fn set_tile_row_h(h: f64) {
    TILE_ROW_H_CELL.with(|c| c.set(h));
}
fn tile_rows() -> i32 {
    if tile_cols() >= 3 { 4 } else { 6 }
}
/// Anchor maksimum Wi-Fi: kolom terakhir yang muat span-nya dan
/// baris terbawah yang muat tinggi 2 baris (2 kolom: baris 4).
fn max_wifi_anchor() -> (i32, i32) {
    let cols = tile_cols();
    ((cols - 2.min(cols)).max(0), (tile_rows() - 2).max(0))
}
fn tile_grid_h() -> i32 {
    // 3 kolom: Wi-Fi 2x2 + 8 tile = 4 baris. 2 kolom: Wi-Fi span 2
    // (2 baris) + 8 tile (4 baris) = 6 baris, tidak ada item hilang.
    let rows = if tile_cols() >= 3 { 4.0 } else { 6.0 };
    (rows * tile_row_h() + (rows - 1.0) * TILE_GAP) as i32
}

/// Lebar/tinggi logis monitor utama (mengecil saat display scale dibesarkan).
fn logical_screen_size(window: &ApplicationWindow) -> (i32, i32) {
    // Window layer-shell ter-anchor semua tepi: lebar alokasinya adalah
    // lebar logis layar yang sebenarnya (memperhitungkan display scale).
    let (ww, wh) = (window.width(), window.height());
    if ww > 400 && wh > 300 {
        // Alokasi window GTK sudah logis (memperhitungkan scale).
        return (ww, wh);
    }
    // Belum ter-map: geometri monitor GDK di Umbriel melaporkan ukuran
    // fisik, jadi bagi dengan scale dari config Umbriel.
    let display = gtk::prelude::WidgetExt::display(window);
    // Window belum ter-map (apply_layout dipanggil sebelum present):
    // surface belum ada, jadi ambil monitor pertama dari display.
    let monitor = window
        .surface()
        .and_then(|s| display.monitor_at_surface(&s))
        .or_else(|| {
            display
                .monitors()
                .item(0)
                .and_downcast::<gtk::gdk::Monitor>()
        });
    if let Some(m) = monitor {
        let g = m.geometry();
        if g.width() > 0 {
            // Geometri monitor GDK sudah logis (memperhitungkan scale).
            return (g.width(), g.height());
        }
    }
    (1920, 1200)
}

#[derive(Clone)]
pub struct ControlCenter {
    window: ApplicationWindow,
    scrim: CenterBox,
    card_bin: motion::SpringTransformBin,
    sidebar_clip: ScrolledWindow,
    sidebar_shell: gtk::Overlay,
    sidebar_bg: DrawingArea,
    sidebar_ear_scale: Rc<Cell<f64>>,
    sidebar_full_w: Rc<Cell<i32>>,
    sidebar_offset: Rc<Cell<f64>>,
    sidebar_vel: Rc<Cell<f64>>,
    center_progress: Rc<Cell<f64>>,
    center_vel: Rc<Cell<f64>>,
    embedded: Rc<Cell<bool>>,
    popup_close_hook: Rc<RefCell<Option<std::boxed::Box<dyn Fn()>>>>,
    popup_toggle_hook: Rc<RefCell<Option<std::boxed::Box<dyn Fn()>>>>,
    card: Box,
    head_row: Box,
    time_col: Box,
    head_sep: Box,
    tab_bar: Box,
    controls_body: Box,
    left_col: Box,
    sliders_box: Box,
    right_col: Box,
    tiles_fixed: gtk::Fixed,
    tile_states: Rc<RefCell<Vec<TileAnimState>>>,
    tile_dragging: Rc<Cell<Option<&'static str>>>,
    tile_animating: Rc<Cell<bool>>,
    tile_last_width: Rc<Cell<i32>>,
    wifi_anchor: Rc<Cell<(i32, i32)>>,
    edit_btn: Button,
    settings_btn: Button,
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
    last_svg_theme: Rc<Cell<Option<ThemeId>>>,
    /// Kunci layout terakhir yang diterapkan; apply_layout_mode dilewati
    /// bila tidak ada yang berubah (menghindari detach/reattach revealer
    /// + puluhan set properti + relayout di setiap buka CC).
    layout_key: Rc<RefCell<Option<String>>>,
    inhibit_child: Rc<RefCell<Option<Child>>>,
    dnd_on: Rc<Cell<bool>>,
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
            .width_request(350)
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

        let greet_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(0)
            .hexpand(true)
            .valign(Align::Center)
            .build();
        let cc_title = Label::builder()
            .label("CONTROL CENTER")
            .halign(Align::Center)
            .xalign(0.5)
            .css_classes(["cc-eyebrow"])
            .build();
        let greeting_lbl = Label::builder()
            .label(format_greeting())
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(18)
            .halign(Align::Start)
            .css_classes(["cc-greeting"])
            .build();
        greeting_lbl.set_visible(false);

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

        // Kapsul tab dua baris: Controls/Overview/Monitor di atas,
        // util edit dll di bawahnya, pas di atas menu Wi-Fi (solusi Bagus).
        let tab_bar = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(0)
            .valign(Align::Center)
            .build();
        let tabs_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(4)
            .css_classes(["cc-tabs"])
            .build();
        tab_bar.append(&tabs_row);

        let tab_specs = [
            ("controls", "preferences-other-symbolic", "Controls"),
            ("monitor", "computer-symbolic", "Monitor"),
        ];
        let mut tab_buttons = Vec::new();
        for (id, icon_name, label) in tab_specs {
            let inner = Box::new(Orientation::Horizontal, 6);
            inner.set_halign(Align::Center);
            inner.append(&Image::builder().icon_name(icon_name).pixel_size(14).build());
            inner.append(
                &Label::builder()
                    .label(label)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .build(),
            );
            let btn = Button::builder()
                .child(&inner)
                .can_focus(false)
                .hexpand(true)
                .css_classes(if id == "controls" {
                    vec!["cc-tab", "active"]
                } else {
                    vec!["cc-tab"]
                })
                .build();
            tabs_row.append(&btn);
            tab_buttons.push((id, btn));
        }
        let tab_buttons = Rc::new(tab_buttons);

        let util_box = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(3)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["cc-util-wrap"])
            .build();
        let edit_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("document-edit-symbolic")
                    .pixel_size(14)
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
                    .pixel_size(14)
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
                    .pixel_size(14)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Tutup (Esc)")
            .css_classes(["popup-icon-btn"])
            .build();
        let settings_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("preferences-system-symbolic")
                    .pixel_size(14)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Settings")
            .css_classes(["popup-icon-btn", "cc-settings-btn"])
            .build();
        util_box.append(&edit_btn);
        util_box.append(&settings_btn);
        util_box.append(&capture_btn);
        util_box.append(&close_btn);

        let head_top = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .valign(Align::Center)
            .hexpand(true)
            .build();
        head_top.append(&greet_col);
        head_top.set_visible(false);
        // Menu util menggantikan Overview: Controls - (menu) - Monitor (ide Bagus)
        util_box.set_hexpand(true); util_box.set_halign(gtk::Align::End); tabs_row.append(&util_box);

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
            .hhomogeneous(false)
            .vhomogeneous(false)
            .css_classes(["cc-stack"])
            .build();

        // --- TAB 1: CONTROLS ---
        let controls_body = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(20)
            .hexpand(true)
            .vexpand(true)
            .build();

        let left_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(16)
            .hexpand(true)
            .vexpand(true)
            .build();

        let tiles_fixed = gtk::Fixed::builder()
            .hexpand(true)
            .vexpand(false)
            .height_request(tile_grid_h())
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
        let night_tile = QuickTile::new_chained(SVG_NIGHT_LIGHT, "Night light", "Off");
        let awake_tile = QuickTile::new(SVG_AWAKE, "Stay awake", "Off");
        let airplane_tile = QuickTile::new(SVG_AIRPLANE, "Airplane mode", "Off");
        let power_tile = QuickTile::new_chained(SVG_POWER_MODE, "Power mode", "Balanced");
        let wall_tile = QuickTile::new_chained(SVG_WALLPAPER, "Wallpaper", "Static image");
        let theme_tile = QuickTile::new_chained(
            SVG_THEME,
            "Theme",
            short_theme_label(settings.borrow().theme),
        );

        dnd_tile.button.add_css_class("tone-mauve");
        night_tile.button.add_css_class("tone-yellow");
        awake_tile.button.add_css_class("tone-green");
        airplane_tile.button.add_css_class("tone-yellow");
        power_tile.button.add_css_class("tone-teal");
        wifi_tile.button.add_css_class("tile-wifi");
        power_tile.button.add_css_class("tile-power");
        theme_tile.button.add_css_class("tile-nav");
        wall_tile.button.add_css_class("tile-nav");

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
                2.0 * tile_row_h() + TILE_GAP
            } else {
                tile_row_h()
            },
            tgt_x: 0.0,
            tgt_y: 0.0,
            tgt_w: 180.0,
            tgt_h: if id == "wifi" {
                2.0 * tile_row_h() + TILE_GAP
            } else {
                tile_row_h()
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
            308.0
        } else {
            524.0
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
            .vexpand(true)
            .valign(Align::End)
            .css_classes(["cc-sliders"])
            .build();

        let (vol_row, vol_icon, vol_adj, vol_scale, vol_pct) =
            build_slider_row("Volume", "audio-volume-high-symbolic");
        let (mic_row, mic_icon, mic_adj, mic_scale, mic_pct) =
            build_slider_row("Microphone", "audio-input-microphone-symbolic");
        let (bright_row, bright_val, bright_wave, bright_pct) =
            build_wavy_slider_row("Brightness", SVG_SLIDER);
        bright_row.set_visible(false);
        let (bright_pill_row, _bright_icon, bright_adj, bright_scale, bright_pct2) =
            build_slider_row("Brightness", "display-brightness-symbolic");

        sliders_box.append(&vol_row);
        sliders_box.append(&mic_row);
        sliders_box.append(&bright_row);
        sliders_box.append(&bright_pill_row);

        left_col.append(&tiles_fixed);
        left_col.append(&sliders_box);

        // Kolom Kanan: Media Card + 5 Tombol Daya
        let right_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(16)
            .width_request(340)
            .vexpand(true)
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
            .pixel_size(14)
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

        // 5 Tombol Daya (SVG dinamis, homogeneous agar semua lebar sama persis)
        let power_actions = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .homogeneous(true)
            .build();

        let (lock_btn, lock_img) = build_power_action(SVG_LOCK, "Lock", false);
        let (sleep_btn, sleep_img) = build_power_action(SVG_SLEEP, "Sleep", false);
        let (logout_btn, logout_img) = build_power_action(SVG_LOGOUT, "Log out (tahan)", false);
        let (restart_btn, restart_img) = build_power_action(SVG_RESTART, "Restart (tahan)", false);
        let (off_btn, off_img) = build_power_action(SVG_POWEROFF, "Shut down (tahan)", true);

        logout_btn.set_tooltip_text(Some("Tahan ~1 detik untuk Log out"));
        restart_btn.set_tooltip_text(Some("Tahan ~1 detik untuk Restart"));
        off_btn.set_tooltip_text(Some("Tahan ~1 detik untuk Shut down"));

        let power_icons = vec![
            (lock_btn.clone(), lock_img, SVG_LOCK),
            (sleep_btn.clone(), sleep_img, SVG_SLEEP),
            (logout_btn.clone(), logout_img, SVG_LOGOUT),
            (restart_btn.clone(), restart_img, SVG_RESTART),
            (off_btn.clone(), off_img, SVG_POWEROFF),
        ];

        power_actions.append(&lock_btn);
        power_actions.append(&sleep_btn);
        // Slot overlay HeatHold dibuat & diisi setelah `cc` terbentuk
        let logout_slot = Box::builder()
            .orientation(Orientation::Vertical)
            .hexpand(true)
            .build();
        let restart_slot = Box::builder()
            .orientation(Orientation::Vertical)
            .hexpand(true)
            .build();
        let off_slot = Box::builder()
            .orientation(Orientation::Vertical)
            .hexpand(true)
            .build();
        power_actions.append(&logout_slot);
        power_actions.append(&restart_slot);
        power_actions.append(&off_slot);

        power_actions.set_valign(Align::End);
        // Media player dihapus dari Control Center agar ringkas;
        // widget-nya tidak lagi dipasang ke layout.
        let _ = &media_card;
        right_col.append(&power_actions);

        controls_body.append(&left_col);
        controls_body.append(&right_col);
        stack.add_named(&controls_body, Some("controls"));

        // --- TAB 2: MONITOR ---
        let (monitor_page, monitor_refs) = build_monitor_tab();
        monitor_page.set_overflow(gtk::Overflow::Hidden);
        stack.add_named(&monitor_page, Some("monitor"));
        stack.set_vexpand(true);

        // Footer bottom-tab: garis pembatas penuh seperti di atas judul Wi-Fi,
        // tepat di atas judul card.
        let cc_sep = gtk::Separator::builder()
            .orientation(Orientation::Horizontal)
            .css_classes(["wifi-separator"])
            .build();
        let cc_footer = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(2)
            .halign(Align::Center)
            .css_classes(["cc-bottom-footer"])
            .build();
        cc_footer.append(&cc_title);

        card.append(&head_row);
        card.append(&stack);
        card.append(&cc_sep);
        card.append(&cc_footer);

        // Satu path Cairo utuh untuk mode Sidebar menyatu dengan bar:
        // top-left concave ear + seluruh background card + bottom-left concave ear,
        // dengan radius telinga dinamis mengikuti `sidebar_ear_scale` (Caelestia offsetScale).
        let sidebar_ear_scale = Rc::new(Cell::new(1.0_f64));
        let sidebar_bg = DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .can_target(false)
            .visible(false)
            .build();
        {
            let ear_draw = sidebar_ear_scale.clone();
            sidebar_bg.set_draw_func(move |_, cr, w, h| {
                let wf = w as f64;
                let hf = h as f64;
                let ear_slot = 18.0_f64.min(hf * 0.25).min(wf * 0.25);
                if wf <= ear_slot + 1.0 || hf <= 2.0 * ear_slot {
                    return;
                }
                let r = (ear_slot * ear_draw.get().clamp(0.0, 1.0)).min(ear_slot);
                let x_edge = ear_slot - r;

                let _ = cr.save();
                cr.set_operator(cairo::Operator::Clear);
                let _ = cr.paint();
                let _ = cr.restore();

                let _ = cr.save();
                cr.set_operator(cairo::Operator::Over);
                cr.new_path();
                cr.move_to(x_edge, 0.0);
                cr.line_to(wf, 0.0);
                cr.line_to(wf, hf);
                cr.line_to(x_edge, hf);
                if r > 0.4 {
                    // Bottom-left concave ear (meleleh keluar ke tepi bawah layar)
                    cr.arc_negative(x_edge, hf - r, r, std::f64::consts::FRAC_PI_2, 0.0);
                    // Sisi kiri lurus
                    cr.line_to(ear_slot, r);
                    // Top-left concave ear (meleleh keluar menyatu ke bar atas)
                    cr.arc_negative(x_edge, r, r, 0.0, -std::f64::consts::FRAC_PI_2);
                } else {
                    cr.line_to(ear_slot, hf);
                    cr.line_to(ear_slot, 0.0);
                }
                cr.close_path();

                let pal = theme::current_palette();
                let (br, bg, bb) = pal.bg_rgb();
                cr.set_source_rgb(br, bg, bb);
                let _ = cr.fill();
                let _ = cr.restore();
            });
        }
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

        let sidebar_clip = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::External)
            .vscrollbar_policy(PolicyType::External)
            .propagate_natural_width(false)
            .propagate_natural_height(true)
            .kinetic_scrolling(false)
            .overflow(Overflow::Hidden)
            .vexpand(true)
            .valign(Align::Fill)
            .halign(Align::End)
            .child(&sidebar_shell)
            .build();
        let card_bin = motion::SpringTransformBin::new(&sidebar_clip);
        scrim.set_center_widget(Some(&card_bin));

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
            bright_adj: bright_adj.clone(),
            bright_pct2: bright_pct2.clone(),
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
            card_bin,
            sidebar_clip,
            sidebar_shell,
            sidebar_bg,
            sidebar_ear_scale,
            sidebar_full_w: Rc::new(Cell::new(350)),
            sidebar_offset: Rc::new(Cell::new(1.0)),
            sidebar_vel: Rc::new(Cell::new(0.0)),
            center_progress: Rc::new(Cell::new(0.0)),
            center_vel: Rc::new(Cell::new(0.0)),
            embedded: Rc::new(Cell::new(false)),
            popup_close_hook: Rc::new(RefCell::new(None)),
            popup_toggle_hook: Rc::new(RefCell::new(None)),
            card: card.clone(),
            head_row: head_row.clone(),
            time_col: time_col.clone(),
            head_sep: head_sep.clone(),
            tab_bar: tab_bar.clone(),
            controls_body: controls_body.clone(),
            left_col: left_col.clone(),
            sliders_box: sliders_box.clone(),
            right_col: right_col.clone(),
            tiles_fixed: tiles_fixed.clone(),
            tile_states,
            tile_dragging,
            tile_animating,
            tile_last_width,
            wifi_anchor,
            edit_btn: edit_btn.clone(),
            settings_btn: settings_btn.clone(),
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
            last_svg_theme: Rc::new(Cell::new(None)),
            layout_key: Rc::new(RefCell::new(None)),
            inhibit_child: Rc::new(RefCell::new(None)),
            dnd_on: Rc::new(Cell::new(false)),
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

                let cols = tile_cols() as f64;
                let total_w = (cc_u.tiles_fixed.width() as f64).max(200.0);
                let col_w = (total_w - (cols - 1.0) * TILE_GAP) / cols;
                let step_x = col_w + TILE_GAP;
                let step_y = tile_row_h() + TILE_GAP;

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
                let ny = (ptr_y - oy).clamp(0.0, (tile_grid_h() as f64 - mh).max(0.0));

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
                    let (max_ac, max_ar) = max_wifi_anchor();
                    let acol = ((cx / step_x) - 1.0).round().clamp(0.0, max_ac as f64) as i32;
                    let arow = ((cy / step_y) - 1.0).round().clamp(0.0, max_ar as f64) as i32;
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
                            && ptr_y <= by + tile_row_h() + 4.0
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
        {
            let cc_set = cc.clone();
            let set_cb = open_set.clone();
            cc.settings_btn.connect_clicked(move |btn| {
                if !motion::reduced_motion() {
                    btn.remove_css_class("gear-spin");
                    let b = btn.clone();
                    gtk::glib::idle_add_local_once(move || {
                        b.add_css_class("gear-spin");
                        let b2 = b.clone();
                        gtk::glib::timeout_add_local_once(
                            std::time::Duration::from_millis(700),
                            move || b2.remove_css_class("gear-spin"),
                        );
                    });
                }
                cc_set.close();
                set_cb();
            });
        }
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

        // Sinkronkan status awal tile Night Light / Mode Baca dari settings.json
        cc.sync_screen_filter_tile(&cc.settings.borrow());

        // Klik kiri: putar Off -> Night Light -> Mode Baca -> Off
        let cc_night = cc.clone();
        ui.night_tile.button.connect_clicked(move |_| {
            if cc_night.handle_edit_tile_click("night") {
                return;
            }
            let snap = {
                let mut s = cc_night.settings.borrow_mut();
                if s.reading_mode_enabled {
                    s.reading_mode_enabled = false;
                    s.night_light_enabled = false;
                } else if s.night_light_enabled {
                    s.night_light_enabled = false;
                    s.reading_mode_enabled = true;
                } else {
                    s.night_light_enabled = true;
                    s.reading_mode_enabled = false;
                }
                s.save();
                s.clone()
            };
            crate::screen_filter::apply_settings(&snap);
            cc_night.sync_screen_filter_tile(&snap);
        });

        // Klik kanan: pilih langsung Night Light, profil Mode Baca, atau Matikan
        let cc_night_ctx = cc.clone();
        crate::context_menu::attach_right_click(&ui.night_tile.button, move |target, _, _| {
            let temp = cc_night_ctx.settings.borrow().night_light_temp;
            let make_pick = |nl: bool, rm: bool, preset: Option<ReadingPreset>| {
                let cc_c = cc_night_ctx.clone();
                move || {
                    let snap = {
                        let mut s = cc_c.settings.borrow_mut();
                        s.night_light_enabled = nl;
                        s.reading_mode_enabled = rm;
                        if let Some(p) = preset {
                            s.reading_mode_preset = p;
                        }
                        s.save();
                        s.clone()
                    };
                    crate::screen_filter::apply_settings(&snap);
                    cc_c.sync_screen_filter_tile(&snap);
                }
            };
            let items = vec![
                crate::context_menu::MenuItem::header("Filter Layar & Kenyamanan Mata"),
                crate::context_menu::MenuItem::action(
                    "weather-clear-night-symbolic",
                    format!("Night Light ({temp}K)"),
                    make_pick(true, false, None),
                ),
                crate::context_menu::MenuItem::action(
                    "accessories-text-editor-symbolic",
                    "Mode Baca — Kertas Hangat",
                    make_pick(false, true, Some(ReadingPreset::WarmPaper)),
                ),
                crate::context_menu::MenuItem::action(
                    "accessories-text-editor-symbolic",
                    "Mode Baca — Sepia Klasik",
                    make_pick(false, true, Some(ReadingPreset::Sepia)),
                ),
                crate::context_menu::MenuItem::action(
                    "display-brightness-symbolic",
                    "Mode Baca — Redup Lembut",
                    make_pick(false, true, Some(ReadingPreset::SoftFocus)),
                ),
                crate::context_menu::MenuItem::action(
                    "window-close-symbolic",
                    "Matikan Filter Layar",
                    make_pick(false, false, None),
                ),
            ];
            crate::context_menu::show::<fn()>(
                target,
                None,
                gtk::PositionType::Bottom,
                items,
                None,
            );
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
                crate::idle::set_manual_stay_awake(false);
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
                crate::idle::set_manual_stay_awake(active);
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
            cc_pwr.ui.power_tile.set_state(true, next.label());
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
            let (next, wall_path, snap) = {
                let mut s = cc_theme.settings.borrow_mut();
                let pos = ThemeId::ALL
                    .iter()
                    .position(|&t| t == s.theme)
                    .unwrap_or(0);
                let target = ThemeId::ALL[(pos + 1) % ThemeId::ALL.len()];
                s.theme = target;
                s.save();
                (target, s.wallpaper.clone(), s.clone())
            };
            if next == ThemeId::Wallpaper {
                crate::matugen::apply_from_wallpaper(
                    wall_path.as_deref().map(std::path::Path::new),
                );
            }
            crate::theme::apply(next);
            crate::kitty::apply(&snap);
            cc_theme
                .ui
                .theme_tile
                .set_state(true, short_theme_label(next));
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

        {
            let ui_b = ui.clone();
            let tx_b2 = cmd_tx.clone();
            bright_scale.connect_value_changed(move |sc| {
                if ui_b.updating_sliders.get() {
                    return;
                }
                let pct = sc.value().round() as i32;
                ui_b.bright_pct2.set_label(&format!("{pct}%"));
                let _ = tx_b2.send(ControlCmd::SetBrightness(pct));
            });
        }
        let drag_b = GestureDrag::builder().button(1).build();
        let drag_start_x = Rc::new(Cell::new(0.0));
        let bright_last_sent = Rc::new(Cell::new(-1i32));
        {
            let wv = ui.bright_wave.clone();
            let bval = ui.bright_val.clone();
            let bpct = ui.bright_pct.clone();
            let tx_b = cmd_tx.clone();
            let sx = drag_start_x.clone();
            let last_b = bright_last_sent.clone();
            drag_b.connect_drag_begin(move |_, x, _| {
                sx.set(x);
                let frac = (x / (wv.width() as f64).max(1.0)).clamp(0.05, 1.0);
                bval.set(frac);
                let pct = (frac * 100.0).round() as i32;
                bpct.set_label(&format!("{pct}%"));
                wv.queue_draw();
                if last_b.get() != pct {
                    last_b.set(pct);
                    let _ = tx_b.send(ControlCmd::SetBrightness(pct));
                }
            });
        }
        {
            let wv = ui.bright_wave.clone();
            let bval = ui.bright_val.clone();
            let bpct = ui.bright_pct.clone();
            let tx_b = cmd_tx.clone();
            let sx = drag_start_x;
            let last_b = bright_last_sent;
            drag_b.connect_drag_update(move |_, dx, _| {
                let x = sx.get() + dx;
                let frac = (x / (wv.width() as f64).max(1.0)).clamp(0.05, 1.0);
                bval.set(frac);
                let pct = (frac * 100.0).round() as i32;
                bpct.set_label(&format!("{pct}%"));
                wv.queue_draw();
                if last_b.get() != pct {
                    last_b.set(pct);
                    let _ = tx_b.send(ControlCmd::SetBrightness(pct));
                }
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
            spawn_detached("umbriel", &["msg", "spawn", "systemctl suspend"]);
        });

        // Aksi destruktif (Log out, Restart, Shut down) wajib tekan-tahan HeatHold ~950ms
        let cc_logout = cc.clone();
        let logout_hold = crate::widgets::heat_hold::wrap_button(&logout_btn, 950, 14.0, move || {
            cc_logout.close();
            spawn_detached("umbriel", &["msg", "session-quit"]);
        });
        logout_slot.append(&logout_hold);

        let cc_restart = cc.clone();
        let restart_hold =
            crate::widgets::heat_hold::wrap_button(&restart_btn, 950, 14.0, move || {
                cc_restart.close();
                spawn_detached("umbriel", &["msg", "spawn", "systemctl reboot"]);
            });
        restart_slot.append(&restart_hold);

        let cc_off = cc.clone();
        let off_hold = crate::widgets::heat_hold::wrap_button(&off_btn, 950, 14.0, move || {
            cc_off.close();
            spawn_detached("umbriel", &["msg", "spawn", "systemctl poweroff"]);
        });
        off_slot.append(&off_hold);

        cc
    }

    /// Lepas `card` dari window standalone dan kembalikan untuk disematkan langsung
    /// di dalam `PopupManager` (Single Morphing Bar Popout Host) agar animasi morph
    /// menyatu penuh dengan Wi-Fi, Baterai, Audio, Musik, dan Kalender.
    pub fn embed_in_popup(&self) -> Box {
        if !self.embedded.replace(true) {
            self.sidebar_shell.remove_overlay(&self.card);
        }
        self.apply_popout_layout();
        self.card.clone()
    }

    pub fn set_popup_hooks<C, T>(&self, on_close: C, on_toggle: T)
    where
        C: Fn() + 'static,
        T: Fn() + 'static,
    {
        *self.popup_close_hook.borrow_mut() = Some(std::boxed::Box::new(on_close));
        *self.popup_toggle_hook.borrow_mut() = Some(std::boxed::Box::new(on_toggle));
    }

    /// Dipanggil oleh `PopupManager::toggle_for("control", ...)` tepat sebelum morph/buka.
    pub fn prepare_for_popup(&self, tab: &'static str) {
        self.apply_popout_layout();
        self.set_edit_mode(false);
        self.select_tab(tab);
        self.sync_local_tiles();
        if true {
            self.refresh_all_svgs();
        }
        self.ui.wifi_tile.start_bg_animation();
        self.send_tracked(ControlCmd::Refresh);
    }

    /// Dipanggil otomatis saat popout berpindah ke menu lain atau ditutup.
    pub fn on_popup_closed(&self) {
        self.set_edit_mode(false);
        self.monitor_active.set(false);
        self.ui.wifi_tile.stop_bg_animation();
    }

    fn apply_popout_layout(&self) {
        const POPOUT_INNER_W: i32 = 372;
        const POPOUT_ROW_H: f64 = 54.0;
        motion::set_class(&self.card, "cc-popout", true);
        motion::set_class(&self.card, "cc-compact", true);
        motion::set_class(&self.card, "sidebar-mode", false);
        motion::set_class(&self.card, "bar-attached", false);
        motion::set_class(
            &self.card,
            "cc-macos",
            self.settings.borrow().bar_style == BarStyle::Transparent,
        );

        self.card.set_margin_start(0);
        self.card.set_margin_end(0);
        self.card.set_margin_top(0);
        self.card.set_margin_bottom(0);
        self.card.set_spacing(8);
        self.card.set_opacity(1.0);
        self.card.set_halign(Align::Fill);
        self.card.set_valign(Align::Start);
        self.card.set_hexpand(true);
        self.card.set_vexpand(false);
        self.card.set_width_request(POPOUT_INNER_W);
        self.card.set_height_request(-1);

        // Mode macOS: hero Wi-Fi tanpa gambar latar, kartu putih ringkas
        let macos = self.settings.borrow().bar_style == BarStyle::Transparent;
        if let Some(area) = &self.ui.wifi_tile.bg_area {
            area.set_visible(!macos);
        }
        self.ui
            .wifi_tile
            .button
            .set_height_request(if macos { -1 } else { 184 });
        self.ui
            .wifi_tile
            .button
            .set_overflow(gtk::Overflow::Hidden);

        self.head_row.set_orientation(Orientation::Vertical);
        self.head_row.set_spacing(8);
        self.time_col.set_visible(false);
        self.head_sep.set_visible(false);
        self.tab_bar.set_homogeneous(false);
        self.tab_bar.set_hexpand(true);

        self.controls_body.set_orientation(Orientation::Vertical);
        self.controls_body.set_spacing(8);
        self.controls_body.set_vexpand(false);
        self.left_col.set_spacing(8);
        self.left_col.set_vexpand(false);
        self.sliders_box.set_spacing(4);
        self.sliders_box.set_vexpand(false);
        self.sliders_box.set_valign(Align::Start);
        self.right_col.set_spacing(6);
        self.right_col.set_vexpand(false);
        self.right_col.set_width_request(-1);
        self.right_col.set_hexpand(true);

        self.stack.set_vexpand(false);
        self.stack.set_hhomogeneous(false);
        self.stack.set_vhomogeneous(false);
        self.stack.set_width_request(-1);
        self.stack.set_hexpand(true);

        set_tile_cols(2);
        set_tile_row_h(POPOUT_ROW_H);
        let grid_h = tile_grid_h();
        self.tile_last_width.set(POPOUT_INNER_W);
        self.tiles_fixed.set_halign(Align::Fill);
        self.tiles_fixed.set_hexpand(true);
        self.tiles_fixed.set_vexpand(false);
        self.tiles_fixed.set_size_request(POPOUT_INNER_W, grid_h);
        apply_tile_targets(
            &self.tiles_fixed,
            &self.tile_states,
            &self.tile_order.borrow(),
            self.wifi_anchor.get(),
            POPOUT_INNER_W as f64,
            true,
        );
    }

    pub fn toggle(&self) {
        if self.embedded.get() {
            if let Some(cb) = self.popup_toggle_hook.borrow().as_ref() {
                cb();
            }
            return;
        }
        if self.window.is_visible() {
            self.close();
        } else {
            self.open("controls");
        }
    }

    pub fn open(&self, tab: &'static str) {
        if self.embedded.get() {
            self.select_tab(tab);
            if let Some(cb) = self.popup_toggle_hook.borrow().as_ref() {
                cb();
            }
            return;
        }
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);

        self.apply_layout_mode(self.settings.borrow().cc_style);
        self.set_edit_mode(false);
        self.select_tab(tab);
        self.sync_local_tiles();
        if true {
            self.refresh_all_svgs();
        }

            let alloc_w = self.tiles_fixed.width();
            if alloc_w >= 190 && self.tile_last_width.get() != alloc_w {
                let this_fit = self.clone();
                glib::idle_add_local_once(move || {
                    this_fit.sync_tiles_to_allocated_width();
                });
            }

        self.window.set_keyboard_mode(KeyboardMode::Exclusive);
        self.scrim.add_css_class("open");
        let is_sidebar = self.settings.borrow().cc_style == ControlCenterStyle::Sidebar;
        let attach_frame = is_sidebar && self.settings.borrow().bar_style == BarStyle::Frame;

        if motion::reduced_motion() {
            self.ui.wifi_tile.start_bg_animation();
            self.send_tracked(ControlCmd::Refresh);
            self.sidebar_offset.set(0.0);
            self.sidebar_vel.set(0.0);
            self.center_progress.set(1.0);
            self.center_vel.set(0.0);
            self.sidebar_ear_scale.set(1.0);
            self.card.set_opacity(1.0);
            self.scrim.set_opacity(1.0);
            self.card_bin.reset_transform();
            if is_sidebar {
                let full_w = self.sidebar_full_w.get().max(260);
                self.sidebar_clip.set_propagate_natural_width(false);
                self.sidebar_clip.set_size_request(full_w, -1);
                self.sidebar_clip.set_valign(Align::Fill);
                self.sidebar_clip.set_vexpand(true);
            } else {
                self.sidebar_clip.set_propagate_natural_width(true);
                self.sidebar_clip.set_size_request(-1, -1);
            }
            self.sidebar_bg.queue_draw();
            self.window.present();
            return;
        }

        if is_sidebar {
            // Spring physics terpusat (`SPRING_MAIN`) pada FrameClock Wayland:
            // slide kanan → kiri + ear morph + opacity.
            let full_w = self.sidebar_full_w.get().max(260) as f64;
            let from_offset = if self.window.is_visible() {
                self.sidebar_offset.get().clamp(0.0, 1.0)
            } else {
                1.0
            };
            let init_vel = if self.window.is_visible() {
                self.sidebar_vel.get()
            } else {
                0.0
            };

            self.card_bin.reset_transform();
            self.sidebar_clip.set_propagate_natural_width(false);
            self.sidebar_clip.set_halign(Align::End);
            self.sidebar_clip.set_valign(Align::Fill);
            self.sidebar_clip.set_vexpand(true);
            let init_prog = (1.0 - from_offset).clamp(0.0, 1.0);
            let init_w = (full_w * init_prog).clamp(1.0, full_w).round() as i32;
            self.sidebar_clip.set_size_request(init_w, -1);
            self.sidebar_clip.hadjustment().set_value(0.0);
            self.sidebar_ear_scale
                .set(smoothstep(0.0, 0.42, init_prog));
            if attach_frame {
                self.scrim.set_opacity(1.0);
                self.card.set_opacity(init_prog);
            } else {
                self.scrim.set_opacity(init_prog);
                self.card.set_opacity(1.0);
            }
            self.sidebar_bg.queue_draw();
            self.window.present();

            let mut sp = motion::Spring::at(from_offset, motion::SPRING_MAIN);
            sp.set_velocity(init_vel);
            sp.set_target(0.0);
            let anim = RefCell::new((sp, motion::FrameDelta::new()));
            let gen_ref = self.anim_gen.clone();
            let this_anim = self.clone();
            self.window.add_tick_callback(move |_, frame_clock| {
                if gen_ref.get() != gen {
                    return glib::ControlFlow::Break;
                }
                let (offset, vel, moving) = {
                    let mut st = anim.borrow_mut();
                    let dt = st.1.step(frame_clock);
                    let m = st.0.step(dt);
                    (st.0.value().clamp(0.0, 1.0), st.0.velocity(), m)
                };
                let progress = (1.0 - offset).clamp(0.0, 1.0);
                let vis_w = (full_w * progress).clamp(1.0, full_w).round() as i32;

                this_anim.sidebar_offset.set(offset);
                this_anim.sidebar_vel.set(vel);
                this_anim.sidebar_clip.set_size_request(vis_w, -1);
                this_anim.sidebar_clip.hadjustment().set_value(0.0);
                this_anim
                    .sidebar_ear_scale
                    .set(smoothstep(0.0, 0.42, progress));
                if attach_frame {
                    this_anim.scrim.set_opacity(1.0);
                    this_anim.card.set_opacity(progress);
                } else {
                    this_anim.scrim.set_opacity(progress);
                    this_anim.card.set_opacity(1.0);
                }
                this_anim.sidebar_bg.queue_draw();

                if !moving {
                    this_anim.sidebar_offset.set(0.0);
                    this_anim.sidebar_vel.set(0.0);
                    this_anim.sidebar_clip.set_size_request(full_w.round() as i32, -1);
                    this_anim.sidebar_ear_scale.set(1.0);
                    this_anim.scrim.set_opacity(1.0);
                    this_anim.card.set_opacity(1.0);
                    this_anim.sidebar_bg.queue_draw();
                    this_anim.sync_tiles_to_allocated_width();
                    this_anim.ui.wifi_tile.start_bg_animation();
                    this_anim.send_tracked(ControlCmd::Refresh);
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        } else {
            // Mode Tengah: Spring physics (`SPRING_MAIN`) pada FrameClock menggerakkan
            // translateY(10px -> 0) + scale(0.96 -> 1.0) + opacity(0 -> 1) via GSK snapshot.
            let from_p = if self.window.is_visible() {
                self.center_progress.get().clamp(0.0, 1.0)
            } else {
                0.0
            };
            let init_vel = if self.window.is_visible() {
                self.center_vel.get()
            } else {
                0.0
            };

            self.ui.wifi_tile.start_bg_animation();
            self.send_tracked(ControlCmd::Refresh);
            self.sidebar_offset.set(0.0);
            self.sidebar_ear_scale.set(1.0);
            self.card.set_opacity(1.0);
            self.sidebar_clip.set_propagate_natural_width(true);
            self.sidebar_clip.set_size_request(-1, -1);
            self.sidebar_bg.queue_draw();
            self.scrim.set_opacity(from_p);
            self.card_bin.set_transform(
                0.0,
                ((1.0 - from_p) * 10.0) as f32,
                (0.96 + 0.04 * from_p) as f32,
                1.0,
            );
            self.window.present();

            let mut sp = motion::Spring::at(from_p, motion::SPRING_MAIN);
            sp.set_velocity(init_vel);
            sp.set_target(1.0);
            let anim = RefCell::new((sp, motion::FrameDelta::new()));
            let gen_ref = self.anim_gen.clone();
            let this_anim = self.clone();
            self.window.add_tick_callback(move |_, frame_clock| {
                if gen_ref.get() != gen {
                    return glib::ControlFlow::Break;
                }
                let (p, vel, moving) = {
                    let mut st = anim.borrow_mut();
                    let dt = st.1.step(frame_clock);
                    let m = st.0.step(dt);
                    (st.0.value().clamp(0.0, 1.0), st.0.velocity(), m)
                };
                this_anim.center_progress.set(p);
                this_anim.center_vel.set(vel);
                this_anim.scrim.set_opacity(p);
                this_anim.card_bin.set_transform(
                    0.0,
                    ((1.0 - p) * 10.0) as f32,
                    (0.96 + 0.04 * p) as f32,
                    1.0,
                );
                if !moving {
                    this_anim.center_progress.set(1.0);
                    this_anim.center_vel.set(0.0);
                    this_anim.scrim.set_opacity(1.0);
                    this_anim.card_bin.reset_transform();
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        }
    }

    pub fn close(&self) {
        if self.embedded.get() {
            self.on_popup_closed();
            if let Some(cb) = self.popup_close_hook.borrow().as_ref() {
                cb();
            }
            return;
        }
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);

        self.set_edit_mode(false);
        self.monitor_active.set(false);
        self.ui.wifi_tile.stop_bg_animation();
        self.scrim.remove_css_class("open");
        self.window.set_keyboard_mode(KeyboardMode::None);

        let is_sidebar = self.settings.borrow().cc_style == ControlCenterStyle::Sidebar;
        let attach_frame = is_sidebar && self.settings.borrow().bar_style == BarStyle::Frame;
        if !self.window.is_visible() || motion::reduced_motion() {
            self.sidebar_offset.set(1.0);
            self.sidebar_vel.set(0.0);
            self.center_progress.set(0.0);
            self.center_vel.set(0.0);
            self.card_bin.reset_transform();
            self.window.set_visible(false);
            return;
        }

        if is_sidebar {
            let full_w = self.sidebar_full_w.get().max(260) as f64;
            let from_offset = self.sidebar_offset.get().clamp(0.0, 1.0);
            let mut sp = motion::Spring::at(from_offset, motion::SPRING_MAIN);
            sp.set_velocity(self.sidebar_vel.get());
            sp.set_target(1.0);
            let anim = RefCell::new((sp, motion::FrameDelta::new()));
            let gen_ref = self.anim_gen.clone();
            let this_anim = self.clone();
            self.window.add_tick_callback(move |_, frame_clock| {
                if gen_ref.get() != gen {
                    return glib::ControlFlow::Break;
                }
                let (offset, vel, moving) = {
                    let mut st = anim.borrow_mut();
                    let dt = st.1.step(frame_clock);
                    let m = st.0.step(dt);
                    (st.0.value().clamp(0.0, 1.0), st.0.velocity(), m)
                };
                let progress = (1.0 - offset).clamp(0.0, 1.0);
                let vis_w = (full_w * progress).clamp(1.0, full_w).round() as i32;

                this_anim.sidebar_offset.set(offset);
                this_anim.sidebar_vel.set(vel);
                this_anim.sidebar_clip.set_size_request(vis_w, -1);
                this_anim.sidebar_clip.hadjustment().set_value(0.0);
                this_anim
                    .sidebar_ear_scale
                    .set(smoothstep(0.0, 0.42, progress));
                if attach_frame {
                    this_anim.scrim.set_opacity(1.0);
                    this_anim.card.set_opacity(progress);
                } else {
                    this_anim.scrim.set_opacity(progress);
                    this_anim.card.set_opacity(1.0);
                }
                this_anim.sidebar_bg.queue_draw();

                if !moving {
                    this_anim.sidebar_offset.set(1.0);
                    this_anim.sidebar_vel.set(0.0);
                    this_anim.window.set_visible(false);
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
            return;
        }

        let from_p = self.center_progress.get().clamp(0.0, 1.0);
        let mut sp = motion::Spring::at(from_p, motion::SPRING_MAIN);
        sp.set_velocity(self.center_vel.get());
        sp.set_target(0.0);
        let anim = RefCell::new((sp, motion::FrameDelta::new()));
        let gen_ref = self.anim_gen.clone();
        let this_anim = self.clone();
        self.window.add_tick_callback(move |_, frame_clock| {
            if gen_ref.get() != gen {
                return glib::ControlFlow::Break;
            }
            let (p, vel, moving) = {
                let mut st = anim.borrow_mut();
                let dt = st.1.step(frame_clock);
                let m = st.0.step(dt);
                (st.0.value().clamp(0.0, 1.0), st.0.velocity(), m)
            };
            this_anim.center_progress.set(p);
            this_anim.center_vel.set(vel);
            this_anim.scrim.set_opacity(p);
            this_anim.card_bin.set_transform(
                0.0,
                ((1.0 - p) * 10.0) as f32,
                (0.96 + 0.04 * p) as f32,
                1.0,
            );
            if !moving {
                this_anim.center_progress.set(0.0);
                this_anim.center_vel.set(0.0);
                this_anim.card_bin.reset_transform();
                this_anim.window.set_visible(false);
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }

    /// Density vertikal mengikuti tinggi logis: scale 110-150% membuat
    /// layar logis pendek (1090/960/800), konten harus menyusut agar
    /// tombol daya di bawah media tidak keluar layar.
    fn apply_height_density(&self, screen_h: i32, compact_w: bool) {
        let short = screen_h < 1150;
        let xshort = screen_h < 900;
        motion::set_class(&self.card, "cc-short", short);
        motion::set_class(&self.card, "cc-xshort", xshort);
        let item_scale = self.settings.borrow().cc_item_scale.clamp(0.7, 1.3) as f64;
        motion::set_class(&self.card, "cc-items-compact", item_scale < 0.95);
        motion::set_class(&self.card, "cc-items-large", item_scale > 1.05);
        // Item fleksibel sampai bawah: tinggi baris tile dihitung dari
        // sisa tinggi layar setelah header/tab/slider/tombol daya,
        // sehingga grid mengisi panel tanpa ruang kosong di bawah.
        let sidebar = self.card.has_css_class("sidebar-mode");
        let rows = if tile_cols() >= 3 { 4.0 } else { 6.0 };
        let row_h = if sidebar {
            // Tinggi chrome aktual sidebar (header + tab + slider + tombol daya + padding)
            // sekitar ~335px; kurangi sisa ruang agar 6 baris tile mengisi panel rapat & rapi.
            let avail = screen_h as f64 - 335.0 - (rows - 1.0) * TILE_GAP;
            (avail / rows * item_scale).clamp(56.0, 118.0)
        } else {
            (if short {
                58.0
            } else if compact_w {
                70.0
            } else {
                86.0
            }) * item_scale
        };
        set_tile_row_h(row_h);
        self.tiles_fixed.set_height_request(tile_grid_h());
        self.controls_body.set_spacing(if short { 10 } else { 20 });
        self.right_col.set_spacing(if short { 8 } else { 16 });
    }

    fn apply_layout_mode(&self, style: ControlCenterStyle) {
        if self.embedded.get() {
            self.apply_popout_layout();
            return;
        }
        let is_sidebar = style == ControlCenterStyle::Sidebar;
        let (bar_style, bar_edge, cc_item_scale) = {
            let s = self.settings.borrow();
            (s.bar_style, s.bar_position, s.cc_item_scale)
        };
        let (screen_w0, screen_h0) = logical_screen_size(&self.window);
        let target_bucket = if is_sidebar { 350 } else { 920 };
        let cols_bucket = cols_for_width(if is_sidebar {
            308.0
        } else {
            524.0
        });
        let key = format!(
            "{style:?}|{bar_style:?}|{bar_edge:?}|{screen_w0}x{screen_h0}|cols{cols_bucket}|w{target_bucket}|h{}|scale{}|{cc_item_scale:.2}",
            screen_h0 / 100,
            self.window.scale_factor()
        );
        if self.layout_key.borrow().as_deref() == Some(key.as_str()) {
            return;
        }
        *self.layout_key.borrow_mut() = Some(key);
        let attach_frame = is_sidebar && bar_style == BarStyle::Frame;
        // Mode macOS: Control Center kartu mengambang ringkas di bawah bar,
        // bukan panel full-height (itu khusus mode Frame/full bar).
        let macos = is_sidebar && bar_style == BarStyle::Transparent;
        motion::set_class(&self.card, "cc-macos", macos);
        motion::set_class(&self.scrim, "cc-macos", macos);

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
        self.card.set_margin_end(0);
        if attach_frame {
            self.sidebar_bg.queue_draw();
        }

        self.scrim.set_center_widget(None::<&gtk::Widget>);
        self.scrim.set_end_widget(None::<&gtk::Widget>);
        if is_sidebar {
            // Biarkan top/bottom bar tetap terlihat 100% dan kartu menyatu tepat di tepinya
            self.window.set_layer(Layer::Top);
            self.window.set_exclusive_zone(0);
            // Mode Frame/full bar: menempel langsung pada tepi bar tanpa celah
            // agar animasi SlideDown/SlideUp terasa tumbuh keluar dari bar.
            self.window.set_margin(Edge::Top, 0);
            self.window.set_margin(Edge::Bottom, 0);

            self.window.set_margin(Edge::Right, if macos { 0 } else { -2 });
            self.scrim.set_orientation(Orientation::Horizontal);
            // Tinggi penuh layar, menempel tepi kanan, slide kanan → kiri
            self.sidebar_shell.set_halign(Align::End);
            self.sidebar_shell.set_valign(Align::Fill);
            self.sidebar_shell.set_vexpand(true);
            self.sidebar_clip.set_propagate_natural_width(false);
            self.sidebar_clip.set_halign(Align::End);
            self.sidebar_clip.set_valign(Align::Fill);
            self.sidebar_clip.set_vexpand(true);
            self.card.set_halign(Align::End);
            self.card.set_vexpand(true);
            self.card.set_valign(Align::Fill);
            self.card.set_height_request(-1);
            // macOS: kartu mengambang di tengah vertikal area di bawah
            // bar (margin atas 44, bawah 12) agar pas di tengah.
            self.card.set_margin_top(if macos {
                if bar_edge == BarEdge::Top { 38 } else { 12 }
            } else {
                0
            });
            self.card.set_margin_bottom(if macos {
                if bar_edge == BarEdge::Bottom { 38 } else { 12 }
            } else {
                0
            });
            self.card.set_margin_end(if macos { 12 } else { 0 });
            let (screen_w, screen_h) = logical_screen_size(&self.window);
            // Lebar dari Settings (persen layar logis): proporsional di
            // semua display scale, tetap diklem agar tidak keluar batas.
            // Lebar sidebar tetap ramping & fleksibel mengikuti layar
            // sempit; tidak ada lagi pengaturan lebar di Settings.
            let cc_w = 350.min((screen_w - 16).max(280));
            let ear = if attach_frame { 18 } else { 0 };
            let total_clip_w = cc_w + if macos { 12 } else { 0 };
            self.sidebar_full_w.set(total_clip_w);
            self.sidebar_clip.set_size_request(total_clip_w, -1);
            self.card.set_width_request(cc_w - ear);
            self.card.set_overflow(gtk::Overflow::Hidden);
            self.stack.set_overflow(gtk::Overflow::Hidden);
            self.tiles_fixed.set_overflow(gtk::Overflow::Hidden);
            set_tile_cols(cols_for_width((cc_w - ear - 24) as f64));
            let compact = macos || cc_w < 470 || self.settings.borrow().cc_item_scale < 0.95;
            motion::set_class(&self.card, "cc-compact", compact);
            self.apply_height_density(if macos { screen_h.min(1120) } else { screen_h }, compact);
            self.tile_last_width.set(0);
            self.tiles_fixed.set_halign(Align::Fill);
            self.tiles_fixed.set_hexpand(true);
            self.tiles_fixed.set_vexpand(true);
            let grid_w = (cc_w - ear - 24).max(190) as f64;
            self.tiles_fixed.set_size_request(-1, tile_grid_h());
            apply_tile_targets(
                &self.tiles_fixed,
                &self.tile_states,
                &self.tile_order.borrow(),
                self.wifi_anchor.get(),
                grid_w,
                true,
            );
            // Sinkronkan ulang ke lebar alokasi nyata setelah GTK layout
            // selesai agar tidak ada gap kosong di sisi kanan tile grid.
            let this_sync = self.clone();
            glib::idle_add_local_once(move || {
                this_sync.sync_tiles_to_allocated_width();
            });
            self.head_row.set_orientation(Orientation::Vertical);
            self.head_row.set_spacing(10);
            self.time_col.set_visible(false);
            self.head_sep.set_visible(false);
            self.tab_bar.set_homogeneous(false);
            self.tab_bar.set_hexpand(true);
            self.controls_body.set_orientation(Orientation::Vertical);
            self.controls_body.set_valign(Align::Fill);
            self.right_col.set_valign(Align::Fill);
            self.right_col.set_width_request(-1);
            self.right_col.set_hexpand(true);
            self.stack.set_hhomogeneous(false);
            self.stack.set_vhomogeneous(false);
            self.stack.set_width_request(-1);
            self.stack.set_hexpand(true);
            self.card_bin.reset_transform();
            self.card_bin.set_halign(Align::End);
            self.card_bin.set_valign(Align::Fill);
            self.card_bin.set_vexpand(true);
            self.scrim.set_end_widget(Some(&self.card_bin));
        } else {
            self.window.set_layer(Layer::Overlay);
            self.window.set_exclusive_zone(-1);
            self.window.set_margin(Edge::Right, 0);
            self.window.set_margin(Edge::Top, 0);
            self.window.set_margin(Edge::Bottom, 0);

            self.scrim.set_orientation(Orientation::Vertical);
            self.sidebar_shell.set_halign(Align::Center);
            self.sidebar_shell.set_valign(Align::Center);
            self.sidebar_shell.set_vexpand(false);
            self.sidebar_clip.set_propagate_natural_width(true);
            self.sidebar_clip.set_size_request(-1, -1);
            self.sidebar_clip.set_halign(Align::Center);
            self.sidebar_clip.set_valign(Align::Center);
            self.sidebar_clip.set_vexpand(false);
            self.card_bin.set_halign(Align::Center);
            self.card_bin.set_valign(Align::Center);
            self.card_bin.set_vexpand(false);
            self.sidebar_ear_scale.set(1.0);
            self.card.set_opacity(1.0);
            self.card.set_halign(Align::Center);
            self.card.set_vexpand(false);
            self.card.set_valign(Align::Center);
            self.card.set_height_request(-1);
            let (screen_w, screen_h) = logical_screen_size(&self.window);
            motion::set_class(&self.card, "cc-compact", screen_w < 1150);
            self.apply_height_density(screen_h, screen_w < 1150);
            self.tile_last_width.set(0);
            let center_w = 920.min((screen_w as f64 * 0.94) as i32);
            self.card.set_width_request(center_w);
            self.head_row.set_orientation(Orientation::Horizontal);
            self.head_row.set_spacing(16);
            self.time_col.set_visible(true);
            self.head_sep.set_visible(true);
            self.tab_bar.set_homogeneous(false);
            self.tab_bar.set_hexpand(false);
            if screen_w < 1150 {
                // Scale besar / layar sempit: satu kolom agar tidak ada yang keluar batas
                self.controls_body.set_orientation(Orientation::Vertical);
                self.right_col.set_width_request(-1);
                self.right_col.set_hexpand(true);
            } else {
                self.controls_body.set_orientation(Orientation::Horizontal);
                self.right_col.set_width_request(340);
                self.right_col.set_hexpand(false);
            }
            self.scrim.set_center_widget(Some(&self.card_bin));
        }
    }

    fn toggle_edit_mode(&self) {
        let next = !self.edit_mode.get();
        self.set_edit_mode(next);
    }

    fn set_edit_mode(&self, on: bool) {
        // Jalur buka/tutup CC selalu memanggil set_edit_mode(false);
        // lewati loop kelas tile bila memang sudah mati dan bersih.
        if !on
            && !self.edit_mode.get()
            && self.edit_pick.get().is_none()
            && self.tile_dragging.get().is_none()
        {
            return;
        }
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
                    let (max_ac, max_ar) = max_wifi_anchor();
                    let next_anc = (c.clamp(0, max_ac), r.clamp(0, max_ar));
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
        self.sync_screen_filter_tile(s);
    }

    fn sync_screen_filter_tile(&self, s: &Settings) {
        if s.reading_mode_enabled {
            self.ui.night_tile.set_title("Mode baca");
            self.ui
                .night_tile
                .set_state(true, s.reading_mode_preset.label());
        } else if s.night_light_enabled {
            self.ui.night_tile.set_title("Night light");
            self.ui
                .night_tile
                .set_state(true, &format!("{}K", s.night_light_temp));
        } else if s.night_light_schedule {
            let active_now = crate::screen_filter::is_hour_in_schedule(
                crate::screen_filter::current_local_hour(),
                s.night_light_start_hour,
                s.night_light_end_hour,
            );
            self.ui.night_tile.set_title("Night light");
            if active_now {
                self.ui
                    .night_tile
                    .set_state(true, &format!("Auto {}K", s.night_light_temp));
            } else {
                self.ui.night_tile.set_state(
                    false,
                    &format!("{:02}-{:02}", s.night_light_start_hour, s.night_light_end_hour),
                );
            }
        } else {
            self.ui.night_tile.set_title("Night light");
            self.ui.night_tile.set_state(false, "Off");
        }
    }

    fn refresh_all_svgs(&self) {
        let current = theme::current_id();
        self.last_svg_theme.set(Some(current));
        let is_dark = current.is_dark();
        motion::set_class(&self.window, "cc-dark", is_dark);
        motion::set_class(&self.window, "cc-light", !is_dark);
        motion::set_class(&self.card, "cc-dark", is_dark);
        motion::set_class(&self.card, "cc-light", !is_dark);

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
        if !same {
            self.stack.set_visible_child_name(tab);
            for &(id, ref btn) in self.tab_buttons.iter() {
                motion::set_class(btn, "active", id == tab);
            }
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
        // set_label dengan teks yang sama tetap memicu relayout; bandingkan dulu.
        let greeting = format_greeting();
        if self.ui.greeting_lbl.text() != greeting {
            self.ui.greeting_lbl.set_label(&greeting);
        }
        let clock = format_head_clock();
        if self.ui.head_clock_lbl.text() != clock {
            self.ui.head_clock_lbl.set_label(&clock);
        }
        let s = self.settings.borrow();
        let wall_sub = match s.wallpaper.as_deref() {
            Some(p) if is_video_path(Path::new(p)) => "Live video",
            Some(_) => "Static image",
            None => "Tema warna",
        };
        self.ui.wall_tile.set_state(s.wallpaper.is_some(), wall_sub);
        self.ui
            .theme_tile
            .set_state(true, short_theme_label(s.theme));
        self.ui
            .power_tile
            .set_state(true, self.ui.power_state.get().label());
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
    ui.power_tile.set_state(true, snap.power_profile.label());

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
        ui.bright_row.set_visible(false);
        ui.bright_val.set((b as f64 / 100.0).clamp(0.0, 1.0));
        ui.bright_pct.set_label(&format!("{b}%"));
        ui.bright_adj.set_value(b as f64);
        ui.bright_pct2.set_label(&format!("{b}%"));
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
                anchor = (c.clamp(0, 1), r.clamp(0, 4));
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

/// 8 sel kosong (kiri->kanan, atas->bawah) setelah Wi-Fi span
/// min(2, cols) x 2 menempati `(ac, ar)`. Reflow penuh: semua tile
/// tetap tampil, baris bertambah saat 2 kolom.
fn free_cells_for_anchor(anchor: (i32, i32)) -> [(i32, i32); 8] {
    let cols = tile_cols();
    let span = 2.min(cols);
    let ac = anchor.0.clamp(0, (cols - span).max(0));
    let ar = anchor.1.clamp(0, max_wifi_anchor().1);
    let mut out = [(0, 0); 8];
    let mut idx = 0;
    for r in 0..8 {
        for c in 0..cols {
            let in_wifi = c >= ac && c < ac + span && r >= ar && r < ar + 2;
            if !in_wifi && idx < 8 {
                out[idx] = (c, r);
                idx += 1;
            }
        }
        if idx >= 8 {
            break;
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
    // Satu-satunya sumber kebenaran: total_w adalah lebar target dari
    // apply_layout_mode, bukan alokasi lama tiles_fixed.
    let cols = cols_for_width(total_w);
    set_tile_cols(cols);
    let col_w = ((total_w - (cols as f64 - 1.0) * TILE_GAP) / cols as f64).max(60.0);
    let step_x = col_w + TILE_GAP;
    let step_y = tile_row_h() + TILE_GAP;
    let span = 2.min(cols);
    let ac = wifi_anchor.0.clamp(0, (cols - span).max(0));
    let ar = wifi_anchor.1.clamp(0, max_wifi_anchor().1);
    let slots = free_cells_for_anchor((ac, ar));

    let mut states = tile_states.borrow_mut();
    for st in states.iter_mut() {
        let (tx, ty, tw, th) = if st.id == "wifi" {
            (
                ac as f64 * step_x,
                ar as f64 * step_y,
                span as f64 * col_w + (span as f64 - 1.0) * TILE_GAP,
                2.0 * tile_row_h() + TILE_GAP,
            )
        } else {
            let pos = order.iter().position(|&k| k == st.id).unwrap_or(0).min(7);
            let (c, r) = slots[pos];
            (c as f64 * step_x, r as f64 * step_y, col_w, tile_row_h())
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
            st.button.set_size_request(-1, -1);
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

fn short_theme_label(id: ThemeId) -> &'static str {
    match id {
        ThemeId::Wallpaper => "Matugen",
        other => other.label(),
    }
}

impl ControlCenter {
    fn sync_tiles_to_allocated_width(&self) {
        let w = self.tiles_fixed.width();
        if w < 190 {
            return;
        }
        let mut changed = self.tile_last_width.get() != w;
        if self.card.has_css_class("sidebar-mode") {
            let h = self.tiles_fixed.height();
            let rows = if cols_for_width(w as f64) >= 3 {
                4.0
            } else {
                6.0
            };
            if h >= 280 {
                let exact_row_h =
                    ((h as f64 - (rows - 1.0) * TILE_GAP) / rows).clamp(52.0, 128.0);
                if (exact_row_h - tile_row_h()).abs() > 1.5 {
                    set_tile_row_h(exact_row_h);
                    changed = true;
                }
            }
        }
        if !changed {
            return;
        }
        self.tile_last_width.set(w);
        apply_tile_targets(
            &self.tiles_fixed,
            &self.tile_states,
            &self.tile_order.borrow(),
            self.wifi_anchor.get(),
            w as f64,
            true,
        );
    }
}

