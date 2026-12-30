use crate::motion;
use crate::settings::{BarEdge, BarStyle, Settings};
use crate::theme;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gdk, gdk_pixbuf, gio, glib, Align, Application, ApplicationWindow, Box, DrawingArea,
    GestureClick, Image, Label, Orientation, Overlay, ProgressBar,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, PI};
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

const ICON_PX: i32 = 20;
const LEVEL_HIDE_MS: u64 = 1350;
const NOTIFY_HIDE_MS: u64 = 1700;

struct LevelSpring {
    spring: motion::Spring,
    frame_delta: motion::FrameDelta,
    running: bool,
    vertical: bool,
}

impl Default for LevelSpring {
    fn default() -> Self {
        Self {
            spring: motion::Spring::at(0.0, motion::SPRING_OSD),
            frame_delta: motion::FrameDelta::new(),
            running: false,
            vertical: true,
        }
    }
}

struct OsdVisAnim {
    spring: motion::Spring,
    frame_delta: motion::FrameDelta,
    showing: bool,
    vertical: bool,
    from_top: bool,
    tick_active: bool,
}

impl Default for OsdVisAnim {
    fn default() -> Self {
        Self {
            spring: motion::Spring::at(0.0, motion::SPRING_OSD),
            frame_delta: motion::FrameDelta::new(),
            showing: false,
            vertical: false,
            from_top: true,
            tick_active: false,
        }
    }
}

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
    outer: Box,
    stack: gtk::Stack,
    // Horizontal card (KeyboardLight, Airplane, Notification)
    h_bin: motion::SpringTransformBin,
    card: Box,
    icon: Image,
    title_lbl: Label,
    value_lbl: Label,
    body_lbl: Label,
    progress: ProgressBar,
    // Vertical left-edge card (Volume & Brightness: % -> bar -> icon)
    v_bin: motion::SpringTransformBin,
    v_shell: Overlay,
    v_bg: DrawingArea,
    v_card: Box,
    v_value_lbl: Label,
    v_bar_area: DrawingArea,
    v_bar_frac: Rc<Cell<f64>>,
    v_bar_muted: Rc<Cell<bool>>,
    v_icon: Image,

    current_event: Rc<RefCell<Option<OsdEvent>>>,
    bar_style: Rc<Cell<BarStyle>>,
    bar_position: Rc<Cell<BarEdge>>,
    last_vertical: Rc<Cell<Option<bool>>>,
    hide_gen: Rc<Cell<u64>>,
    vis_anim: Rc<RefCell<OsdVisAnim>>,
    level_spring: Rc<RefCell<LevelSpring>>,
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
            .spacing(6)
            .hexpand(true)
            .valign(Align::Center)
            .build();
        text_col.append(&header);
        text_col.append(&body_lbl);
        text_col.append(&progress);

        let icon_wrap = Box::builder()
            .width_request(34)
            .height_request(34)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["osd-icon-wrap"])
            .build();
        let icon_center = gtk::CenterBox::builder()
            .width_request(34)
            .height_request(34)
            .hexpand(false)
            .vexpand(false)
            .build();
        icon_center.set_center_widget(Some(&icon));
        icon_wrap.append(&icon_center);

        let card = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .valign(Align::Center)
            .halign(Align::Center)
            .css_classes(["osd-card"])
            .build();
        card.append(&icon_wrap);
        card.append(&text_col);

        // === Vertical left-edge attached card (Volume & Brightness): % -> bar -> icon ===
        let v_value_lbl = Label::builder()
            .label("0%")
            .width_chars(4)
            .halign(Align::Center)
            .xalign(0.5)
            .css_classes(["osd-v-value"])
            .build();

        let v_bar_frac = Rc::new(Cell::new(0.0_f64));
        let v_bar_muted = Rc::new(Cell::new(false));
        let v_bar_area = DrawingArea::builder()
            .content_width(14)
            .content_height(118)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();
        {
            let frac_draw = v_bar_frac.clone();
            let muted_draw = v_bar_muted.clone();
            v_bar_area.set_draw_func(move |_, cr, w, h| {
                draw_vertical_bar(cr, w as f64, h as f64, frac_draw.get(), muted_draw.get());
            });
        }

        let v_icon = Image::builder()
            .pixel_size(18)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["osd-icon"])
            .build();

        let v_icon_wrap = Box::builder()
            .width_request(34)
            .height_request(34)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["osd-v-icon-wrap"])
            .build();
        let v_icon_center = gtk::CenterBox::builder()
            .width_request(34)
            .height_request(34)
            .hexpand(false)
            .vexpand(false)
            .build();
        v_icon_center.set_center_widget(Some(&v_icon));
        v_icon_wrap.append(&v_icon_center);

        let v_card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .width_request(56)
            .halign(Align::Start)
            .valign(Align::Center)
            .margin_top(16)
            .margin_bottom(16)
            .margin_start(0)
            .margin_end(22)
            .css_classes(["osd-vertical-inner"])
            .build();
        v_card.append(&v_value_lbl);
        v_card.append(&v_bar_area);
        v_card.append(&v_icon_wrap);

        // Latar vector Cairo menempel rata di tepi kiri layar dengan telinga concave atas & bawah
        // sehingga 0% shadow kotak terpotong dan menyatu alami ke tepi monitor.
        let v_bg = DrawingArea::builder()
            .can_target(false)
            .hexpand(true)
            .vexpand(true)
            .build();
        v_bg.set_draw_func(move |_, cr, w, h| {
            draw_left_attached_osd_bg(cr, w as f64, h as f64);
        });

        let v_shell = Overlay::builder()
            .halign(Align::Start)
            .valign(Align::Center)
            .css_classes(["osd-v-shell", "from-left"])
            .build();
        v_shell.set_child(Some(&v_bg));
        v_shell.add_overlay(&v_card);
        v_shell.set_measure_overlay(&v_card, true);

        let h_bin = motion::SpringTransformBin::new(&card);
        h_bin.set_halign(Align::Center);
        h_bin.set_valign(Align::Center);

        let v_bin = motion::SpringTransformBin::new(&v_shell);
        v_bin.set_halign(Align::Start);
        v_bin.set_valign(Align::Center);

        let stack = gtk::Stack::new();
        stack.set_hhomogeneous(false);
        stack.set_vhomogeneous(false);
        stack.add_named(&h_bin, Some("h"));
        stack.add_named(&v_bin, Some("v"));
        stack.set_visible_child_name("h");

        let outer = Box::builder()
            .orientation(Orientation::Vertical)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["osd-outer", "osd-mode-horizontal"])
            .build();
        outer.append(&stack);

        window.set_child(Some(&outer));

        let current_event: Rc<RefCell<Option<OsdEvent>>> = Rc::new(RefCell::new(None));
        let bar_style = Rc::new(Cell::new(initial.bar_style));
        let bar_position = Rc::new(Cell::new(initial.bar_position));
        let last_vertical = Rc::new(Cell::new(None));
        let hide_gen = Rc::new(Cell::new(0u64));

        let handle = Self {
            window,
            outer,
            stack,
            h_bin,
            card,
            icon,
            title_lbl,
            value_lbl,
            body_lbl,
            progress,
            v_bin,
            v_shell,
            v_bg,
            v_card,
            v_value_lbl,
            v_bar_area,
            v_bar_frac,
            v_bar_muted,
            v_icon,
            current_event,
            bar_style,
            bar_position,
            last_vertical,
            hide_gen,
            vis_anim: Rc::new(RefCell::new(OsdVisAnim::default())),
            level_spring: Rc::new(RefCell::new(LevelSpring::default())),
        };

        // Klik pada kartu OSD langsung menutupnya
        let click_h = GestureClick::builder().button(1).build();
        let h_click = handle.clone();
        click_h.connect_pressed(move |_, _, _, _| h_click.hide());
        handle.card.add_controller(click_h);

        let click_v = GestureClick::builder().button(1).build();
        let v_click = handle.clone();
        click_v.connect_pressed(move |_, _, _, _| v_click.hide());
        handle.v_card.add_controller(click_v);

        // Render ulang SVG & canvas Cairo otomatis saat palet tema berubah
        let h_theme = handle.clone();
        theme::on_change(move || {
            h_theme.v_bg.queue_draw();
            h_theme.v_bar_area.queue_draw();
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

        let is_ios = s.bar_style.is_detached();
        motion::set_class(&self.card, "osd-transparent", is_ios);
        motion::set_class(&self.card, "osd-frame", !is_ios);
        motion::set_class(&self.v_card, "osd-transparent", is_ios);
        motion::set_class(&self.v_card, "osd-frame", !is_ios);

        let ev = self.current_event.borrow().clone();
        let is_vertical = matches!(
            ev.as_ref(),
            Some(OsdEvent::Volume { .. } | OsdEvent::Brightness { .. })
        );
        self.apply_anchor(is_vertical);

        self.card.queue_resize();
        self.v_card.queue_resize();
        self.window.queue_resize();

        if let Some(ev) = ev {
            self.render_event(&ev);
        }
    }

    fn apply_anchor(&self, vertical: bool) {
        motion::set_class(&self.outer, "osd-mode-vertical", vertical);
        motion::set_class(&self.outer, "osd-mode-horizontal", !vertical);
        if vertical {
            // Volume & Brightness: menempel 100% rata di sisi kiri layar (tengah vertikal)
            self.window.set_anchor(Edge::Left, true);
            self.window.set_anchor(Edge::Right, false);
            self.window.set_anchor(Edge::Top, false);
            self.window.set_anchor(Edge::Bottom, false);
            self.window.set_margin(Edge::Left, 0);
            self.window.set_margin(Edge::Right, 0);
            self.window.set_margin(Edge::Top, 0);
            self.window.set_margin(Edge::Bottom, 0);
            self.outer.set_halign(Align::Start);
            self.stack.set_visible_child_name("v");
            motion::set_class(&self.v_shell, "from-left", true);
            self.v_bg.queue_draw();
        } else {
            let anchor_top = self.bar_position.get() == BarEdge::Top;
            self.window.set_anchor(Edge::Left, false);
            self.window.set_anchor(Edge::Right, false);
            self.window.set_margin(Edge::Left, 0);
            self.window.set_margin(Edge::Right, 0);
            self.outer.set_halign(Align::Center);
            if anchor_top {
                self.window.set_anchor(Edge::Bottom, false);
                self.window.set_anchor(Edge::Top, true);
                self.window.set_margin(Edge::Bottom, 0);
                self.window.set_margin(Edge::Top, 4);
                motion::set_class(&self.card, "from-top", true);
                motion::set_class(&self.card, "from-bottom", false);
            } else {
                self.window.set_anchor(Edge::Top, false);
                self.window.set_anchor(Edge::Bottom, true);
                self.window.set_margin(Edge::Top, 0);
                self.window.set_margin(Edge::Bottom, 4);
                motion::set_class(&self.card, "from-top", false);
                motion::set_class(&self.card, "from-bottom", true);
            }
            self.stack.set_visible_child_name("h");
        }
    }

    pub fn show(&self, event: OsdEvent) {
        let hide_ms = match &event {
            OsdEvent::Notification { .. } => NOTIFY_HIDE_MS,
            _ => LEVEL_HIDE_MS,
        };
        let is_vertical = matches!(event, OsdEvent::Volume { .. } | OsdEvent::Brightness { .. });
        let axis_changed = self.last_vertical.replace(Some(is_vertical)) != Some(is_vertical);
        if axis_changed && self.window.is_visible() {
            // Lepas surface sejenak saat berganti anchor (Horizontal <-> Vertical) agar
            // Wayland tidak pernah menampilkan 1 frame ukuran lama di tepi baru.
            self.window.set_visible(false);
            self.vis_anim.borrow_mut().spring.snap(0.0);
        }

        self.apply_anchor(is_vertical);
        self.render_event(&event);
        *self.current_event.borrow_mut() = Some(event);

        motion::set_class(&self.v_shell, "open", is_vertical);
        motion::set_class(&self.card, "open", !is_vertical);
        let from_top = self.bar_position.get() == BarEdge::Top;

        if motion::reduced_motion() {
            {
                let mut st = self.vis_anim.borrow_mut();
                st.spring.snap(1.0);
                st.showing = true;
                st.vertical = is_vertical;
                st.from_top = from_top;
                st.tick_active = false;
            }
            self.h_bin.reset_transform();
            self.v_bin.reset_transform();
            self.window.present();
        } else {
            let need_tick = {
                let mut st = self.vis_anim.borrow_mut();
                if !self.window.is_visible() {
                    st.spring.snap(0.0);
                    st.frame_delta.reset();
                } else if !st.tick_active {
                    st.frame_delta.reset();
                }
                st.showing = true;
                st.vertical = is_vertical;
                st.from_top = from_top;
                st.spring.set_target(1.0);
                let p = st.spring.value();
                apply_osd_vis_frame(&self.h_bin, &self.v_bin, is_vertical, from_top, p);
                let start = !st.tick_active;
                if start {
                    st.tick_active = true;
                }
                start
            };
            self.window.present();
            if need_tick {
                self.start_vis_tick();
            }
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
        motion::set_class(&self.card, "open", false);
        motion::set_class(&self.v_shell, "open", false);

        if !self.window.is_visible() || motion::reduced_motion() {
            {
                let mut st = self.vis_anim.borrow_mut();
                st.spring.snap(0.0);
                st.showing = false;
                st.tick_active = false;
            }
            self.h_bin.reset_transform();
            self.v_bin.reset_transform();
            self.window.set_visible(false);
            return;
        }

        let need_tick = {
            let mut st = self.vis_anim.borrow_mut();
            st.showing = false;
            st.spring.set_target(0.0);
            let start = !st.tick_active;
            if start {
                st.frame_delta.reset();
                st.tick_active = true;
            }
            start
        };
        if need_tick {
            self.start_vis_tick();
        }
    }

    fn start_vis_tick(&self) {
        let this = self.clone();
        self.window.add_tick_callback(move |_, frame_clock| {
            let (p, showing, vertical, from_top, done) = {
                let mut st = this.vis_anim.borrow_mut();
                if !st.tick_active {
                    return glib::ControlFlow::Break;
                }
                let dt = st.frame_delta.step(frame_clock);
                let moving = st.spring.step(dt);
                let p = st.spring.value();
                let hide_done = !st.showing && (!moving || p <= 0.002);
                let show_done = st.showing && !moving;
                if hide_done {
                    st.spring.snap(0.0);
                    st.tick_active = false;
                    (0.0, false, st.vertical, st.from_top, true)
                } else if show_done {
                    st.spring.snap(1.0);
                    st.tick_active = false;
                    (1.0, true, st.vertical, st.from_top, true)
                } else {
                    (p, st.showing, st.vertical, st.from_top, false)
                }
            };

            if done {
                this.h_bin.reset_transform();
                this.v_bin.reset_transform();
                if !showing {
                    this.window.set_visible(false);
                }
                glib::ControlFlow::Break
            } else {
                apply_osd_vis_frame(&this.h_bin, &this.v_bin, vertical, from_top, p);
                glib::ControlFlow::Continue
            }
        });
    }

    fn render_event(&self, event: &OsdEvent) {
        let pal = theme::current_palette();
        for c in [&self.card, &self.v_card] {
            motion::set_class(c, "is-muted", false);
            motion::set_class(c, "is-alert", false);
            motion::set_class(c, "is-active", false);
            motion::set_class(c, "is-notify", false);
        }
        self.v_bar_muted.set(false);

        match event {
            OsdEvent::Volume { percent, muted } => {
                let pct = (*percent).min(100);
                let val_txt = if *muted {
                    "Mute".to_string()
                } else {
                    format!("{pct}%")
                };
                self.v_value_lbl.set_label(&val_txt);
                self.v_bar_muted.set(*muted);
                self.animate_level(if *muted { 0 } else { pct }, true);
                motion::set_class(&self.v_card, "is-muted", *muted);
                self.v_bar_area.queue_draw();

                let color = if *muted { pal.red } else { pal.accent };
                let svg = svg_volume(color, pct, *muted);
                self.set_svg_v(&svg);
            }
            OsdEvent::Brightness { percent } => {
                let pct = (*percent).min(100);
                self.v_value_lbl.set_label(&format!("{pct}%"));
                self.v_bar_muted.set(false);
                self.animate_level(pct, true);
                self.v_bar_area.queue_draw();

                let svg = svg_brightness(pal.accent, pct);
                self.set_svg_v(&svg);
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
        self.animate_level(percent, false);
    }

    /// Interpolasi level bar secara cair pada Wayland VSync (`SPRING_OSD`, ζ=0.6 k=1000)
    /// sehingga menahan Fn+Volume/Brightness terasa responsif dan elastis.
    fn animate_level(&self, percent: u8, vertical: bool) {
        let target = (percent.min(100) as f64) / 100.0;
        let was_visible = self.window.is_visible();

        if motion::reduced_motion() || !was_visible {
            let mut sp = self.level_spring.borrow_mut();
            sp.spring.snap(target);
            sp.vertical = vertical;
            sp.running = false;
            if vertical {
                self.v_bar_frac.set(target);
                self.v_bar_area.queue_draw();
            } else {
                self.progress.set_fraction(target);
            }
            return;
        }

        let need_tick = {
            let mut sp = self.level_spring.borrow_mut();
            let switched_axis = sp.vertical != vertical;
            if switched_axis {
                let start_val = if vertical {
                    self.v_bar_frac.get()
                } else {
                    self.progress.fraction()
                };
                sp.spring.snap(start_val);
                sp.vertical = vertical;
            }
            if (sp.spring.value() - target).abs() < 0.001 && !sp.running {
                sp.spring.snap(target);
                if vertical {
                    self.v_bar_frac.set(target);
                    self.v_bar_area.queue_draw();
                } else {
                    self.progress.set_fraction(target);
                }
                return;
            }
            sp.spring.set_target(target);
            let start_loop = !sp.running;
            if start_loop {
                sp.frame_delta.reset();
                sp.running = true;
            }
            start_loop
        };

        if need_tick {
            let sp_ref = self.level_spring.clone();
            let v_frac = self.v_bar_frac.clone();
            let v_area = self.v_bar_area.clone();
            let h_bar = self.progress.clone();
            self.window.add_tick_callback(move |_, frame_clock| {
                let (frac, is_vert, keep) = {
                    let mut sp = sp_ref.borrow_mut();
                    if !sp.running {
                        return glib::ControlFlow::Break;
                    }
                    let dt = sp.frame_delta.step(frame_clock);
                    let moving = sp.spring.step(dt);
                    let v = sp.spring.value().clamp(0.0, 1.0);
                    if !moving {
                        sp.running = false;
                        (sp.spring.target().clamp(0.0, 1.0), sp.vertical, false)
                    } else {
                        (v, sp.vertical, true)
                    }
                };
                if is_vert {
                    v_frac.set(frac);
                    v_area.queue_draw();
                } else {
                    h_bar.set_fraction(frac);
                }
                if keep {
                    glib::ControlFlow::Continue
                } else {
                    glib::ControlFlow::Break
                }
            });
        }
    }

    fn set_svg(&self, svg: &str) {
        if let Some(texture) = render_svg_texture(svg, ICON_PX * 2) {
            self.icon.set_paintable(Some(&texture));
        }
    }

    fn set_svg_v(&self, svg: &str) {
        if let Some(texture) = render_svg_texture(svg, ICON_PX * 2) {
            self.v_icon.set_paintable(Some(&texture));
        }
    }
}

fn apply_osd_vis_frame(
    h_bin: &motion::SpringTransformBin,
    v_bin: &motion::SpringTransformBin,
    vertical: bool,
    from_top: bool,
    p: f64,
) {
    let alpha = p.clamp(0.0, 1.0) as f32;
    if vertical {
        // Slide dari tepi kiri; klem <= 0 agar sisi kiri tidak pernah lepas dari tepi layar x=0 saat overshoot
        let tx = ((p - 1.0) * 20.0).min(0.0) as f32;
        v_bin.set_transform(tx, 0.0, 1.0, alpha);
        h_bin.reset_transform();
    } else {
        let sign = if from_top { -1.0 } else { 1.0 };
        let ty = ((1.0 - p) * sign * 12.0) as f32;
        h_bin.set_transform(0.0, ty, 1.0, alpha);
        v_bin.reset_transform();
    }
}

/// Gambar kartu OSD vertikal menempel rata ke tepi kiri layar (`x = 0`)
/// dengan telinga concave atas & bawah serta bayangan halus tanpa kotak terpotong.
fn draw_left_attached_osd_bg(cr: &cairo::Context, w: f64, h: f64) {
    let ear = 16.0_f64;
    let right_pad = 22.0_f64;
    let body_w = (w - right_pad).max(32.0);
    let body_top = ear;
    let body_bot = (h - ear).max(body_top + 32.0);
    let r = 16.0_f64.min((body_bot - body_top) * 0.4).min(body_w * 0.45);

    let _ = cr.save();
    cr.set_operator(cairo::Operator::Clear);
    let _ = cr.paint();
    let _ = cr.restore();

    let _ = cr.save();
    cr.set_operator(cairo::Operator::Over);
    cr.new_path();
    cr.move_to(0.0, 0.0);
    // Telinga concave atas-kiri (meleleh ke tepi kiri layar)
    cr.arc_negative(ear, 0.0, ear, PI, FRAC_PI_2);
    // Garis atas ke sudut kanan-atas membulat
    cr.line_to(body_w - r, body_top);
    cr.arc(body_w - r, body_top + r, r, -FRAC_PI_2, 0.0);
    // Garis kanan ke sudut kanan-bawah membulat
    cr.line_to(body_w, body_bot - r);
    cr.arc(body_w - r, body_bot - r, r, 0.0, FRAC_PI_2);
    // Garis bawah ke telinga concave bawah-kiri
    cr.line_to(ear, body_bot);
    cr.arc_negative(ear, h, ear, -FRAC_PI_2, PI);
    cr.close_path();

    // Bayangan kontur halus (tidak terpotong karena ada ruang 22px di kanan)
    for (lw, a) in [(12.0, 0.05), (6.0, 0.08), (2.5, 0.11)] {
        cr.set_source_rgba(0.0, 0.0, 0.0, a);
        cr.set_line_width(lw);
        let _ = cr.stroke_preserve();
    }

    let (br, bg, bb) = theme::current_palette().bg_rgb();
    cr.set_source_rgb(br, bg, bb);
    let _ = cr.fill();
    let _ = cr.restore();
}

/// Gambar batang progres vertikal anti-aliased (pill track + liquid fill dari bawah ke atas).
fn draw_vertical_bar(cr: &cairo::Context, w: f64, h: f64, frac: f64, muted: bool) {
    if w < 4.0 || h < 12.0 {
        return;
    }
    let bar_w = 8.0_f64.min(w - 2.0);
    let x = (w - bar_w) * 0.5;
    let y = 2.0;
    let track_h = (h - 4.0).max(8.0);
    let r = bar_w * 0.5;

    let pal = theme::current_palette();
    let (sr, sg, sb) = hex_to_rgb(pal.surface);
    let (fr, fg, fb) = hex_to_rgb(if muted { pal.red } else { pal.accent });

    // Trough kapsul bulat sempurna
    draw_pill_path(cr, x, y, bar_w, track_h, r);
    cr.set_source_rgb(sr, sg, sb);
    let _ = cr.fill();

    // Active fill dari bawah ke atas (di-clip ke dalam trough agar ujung selalu mulus)
    let fill_h = (track_h * frac.clamp(0.0, 1.0)).max(0.0);
    if fill_h > 0.5 {
        let _ = cr.save();
        draw_pill_path(cr, x, y, bar_w, track_h, r);
        cr.clip();
        let eff_h = fill_h.max(bar_w);
        let fy = (y + track_h - eff_h).max(y);
        draw_pill_path(cr, x, fy, bar_w, eff_h, r);
        cr.set_source_rgb(fr, fg, fb);
        let _ = cr.fill();
        let _ = cr.restore();
    }
}

fn draw_pill_path(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn hex_to_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.53, 0.75, 0.82);
    }
    let b = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(160) as f64 / 255.0;
    (b(0), b(2), b(4))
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
