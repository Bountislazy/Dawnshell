use crate::easyeffects::{self, EqState, EQ_LABELS, EQ_PRESETS};
use crate::motion;
use crate::theme;
use crate::widgets::state_layer;
use gtk::cairo;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{
    gio, glib, Adjustment, Align, Box, Button, DrawingArea, FlowBox, GestureClick, Image, Label,
    Orientation, Scale, ScrolledWindow, SelectionMode, Stack, StackTransitionType,
};
use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::f64::consts::TAU;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

#[derive(Clone)]
struct EqAnim {
    from: [f64; 10],
    to: [f64; 10],
    start_us: i64,
    gen: u64,
    active: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TrackInfo {
    pub(crate) bus_name: Option<String>,
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) player_name: String,
    pub(crate) art_url: Option<String>,
    pub(crate) playing: bool,
    pub(crate) position_us: i64,
    pub(crate) length_us: i64,
}

#[derive(Debug, Clone)]
pub(crate) struct LyricLine {
    pub(crate) time_ms: i64,
    pub(crate) text: String,
    pub(crate) roman: Option<String>,
}

/// Konten popup Music Player bergaya Serpantinum yang dipasang langsung di `PopupCard` bar
/// (mengikuti animasi attached `Frame` maupun detached `macOS` seperti Audio, Wi-Fi, & Baterai):
/// - Vinyl disc album art berputar + cincin visualizer melingkar (30fps **hanya saat terbuka & playing**)
/// - Info lagu live via MPRIS, badge sink (`Speaker`) & sumber aplikasi (`Via Firefox`)
/// - Wave seek progress bar interaktif dengan timestamp `MM:SS`
/// - Tab **Equalizer** 10-band terintegrasi ke **EasyEffects 8.3.3** (+ 8 preset Serpantinum)
/// - Tab **Lyrics** tersinkronisasi otomatis via **LRCLIB API**.
#[derive(Clone)]
pub struct MusicPopup {
    pub content: Box,
    disc_area: DrawingArea,
    wave_area: DrawingArea,
    title_lbl: Label,
    artist_lbl: Label,
    sink_chip: Label,
    source_chip: Label,
    pos_lbl: Label,
    len_lbl: Label,
    play_icon: Image,
    stack: Stack,
    eq_tab_btn: Button,
    lyrics_tab_btn: Button,
    eq_state: Rc<RefCell<EqState>>,
    eq_adjs: Rc<RefCell<[Adjustment; 10]>>,
    eq_preset_btns: Rc<RefCell<Vec<(&'static str, Button)>>>,
    bypass_btn: Button,
    eq_updating: Rc<Cell<bool>>,
    eq_sweep_area: DrawingArea,
    eq_anim: Rc<RefCell<EqAnim>>,
    lyrics_box: Box,
    lyrics_scroll: ScrolledWindow,
    lyrics_lines: Rc<RefCell<Vec<(LyricLine, Label)>>>,
    lyrics_key: Rc<RefCell<String>>,
    last_active_lyric: Rc<Cell<Option<usize>>>,
    track: Rc<RefCell<TrackInfo>>,
    art_pixbuf: Rc<RefCell<Option<Pixbuf>>>,
    art_url_loaded: Rc<RefCell<Option<String>>>,
    spin_angle: Rc<Cell<f64>>,
    viz_phase: Rc<Cell<f64>>,
    active: Rc<Cell<bool>>,
    anim_running: Rc<Cell<bool>>,
    poll_running: Rc<Cell<bool>>,
}

impl MusicPopup {
    pub fn new() -> Self {
        let eq_state = Rc::new(RefCell::new(easyeffects::load_state()));

        let content = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(16)
            .valign(Align::Center)
            .css_classes(["music-popup"])
            .build();

        // === LEFT COLUMN: Vinyl Disc + Visualizer | Info + Wave Seek + Transport ===
        let hero_row = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(6)
            .width_request(228)
            .hexpand(false)
            .valign(Align::Center)
            .build();

        let disc_area = DrawingArea::builder()
            .content_width(108)
            .content_height(108)
            .halign(Align::Center)
            .hexpand(false)
            .vexpand(false)
            .build();

        let info_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .hexpand(true)
            .valign(Align::Center)
            .build();

        let title_lbl = Label::builder()
            .label("Nothing playing")
            .halign(Align::Center)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(22)
            .css_classes(["music-title"])
            .build();

        let artist_lbl = Label::builder()
            .label("Putar lagu di aplikasi apapun")
            .halign(Align::Center)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(26)
            .css_classes(["music-artist"])
            .build();

        let chips_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(5)
            .halign(Align::Center)
            .margin_top(1)
            .build();
        let sink_chip = Label::builder()
            .label("Speaker")
            .css_classes(["music-chip"])
            .build();
        let source_chip = Label::builder()
            .label("MPRIS")
            .css_classes(["music-chip"])
            .build();
        chips_row.append(&sink_chip);
        chips_row.append(&source_chip);

        let wave_area = DrawingArea::builder()
            .content_height(28)
            .hexpand(true)
            .margin_top(4)
            .can_target(true)
            .build();

        let time_row = Box::builder().orientation(Orientation::Horizontal).build();
        let pos_lbl = Label::builder()
            .label("00:00")
            .halign(Align::Start)
            .hexpand(true)
            .css_classes(["music-time"])
            .build();
        let len_lbl = Label::builder()
            .label("00:00")
            .halign(Align::End)
            .css_classes(["music-time"])
            .build();
        time_row.append(&pos_lbl);
        time_row.append(&len_lbl);

        // Transport Prev / Play-Pause / Next
        let transport_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .halign(Align::Center)
            .margin_top(2)
            .build();

        let prev_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("media-skip-backward-symbolic")
                    .pixel_size(17)
                    .build(),
            )
            .can_focus(false)
            .css_classes(["music-transport-btn"])
            .build();

        let play_icon = Image::builder()
            .icon_name("media-playback-start-symbolic")
            .pixel_size(19)
            .build();
        let play_btn = Button::builder()
            .child(&play_icon)
            .can_focus(false)
            .css_classes(["music-transport-btn", "play"])
            .build();

        let next_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("media-skip-forward-symbolic")
                    .pixel_size(17)
                    .build(),
            )
            .can_focus(false)
            .css_classes(["music-transport-btn"])
            .build();

        transport_row.append(&prev_btn);
        transport_row.append(&play_btn);
        transport_row.append(&next_btn);

        info_col.append(&title_lbl);
        info_col.append(&artist_lbl);
        info_col.append(&chips_row);
        info_col.append(&wave_area);
        info_col.append(&time_row);
        info_col.append(&transport_row);

        hero_row.append(&disc_area);
        hero_row.append(&info_col);

        let divider = Box::builder()
            .width_request(1)
            .vexpand(true)
            .css_classes(["music-divider"])
            .build();

        let right_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .hexpand(true)
            .valign(Align::Fill)
            .build();

        // === TAB BAR: Equalizer (EasyEffects) | Lyrics ===
        let tab_header = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .build();

        let tabs = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(2)
            .css_classes(["music-tabs"])
            .build();

        let eq_tab_btn = Button::builder()
            .label("Equalizer")
            .can_focus(false)
            .css_classes(["music-tab-btn", "active"])
            .build();
        let lyrics_tab_btn = Button::builder()
            .label("Lyrics")
            .can_focus(false)
            .css_classes(["music-tab-btn"])
            .build();
        tabs.append(&eq_tab_btn);
        tabs.append(&lyrics_tab_btn);

        let spacer = Box::builder().hexpand(true).build();

        let bypass_btn = Button::builder()
            .label("Bypass")
            .can_focus(false)
            .tooltip_text("Aktifkan/nonaktifkan bypass EasyEffects")
            .css_classes(["music-action-btn"])
            .build();
        let open_ee_btn = Button::builder()
            .label("EasyEffects")
            .can_focus(false)
            .tooltip_text("Buka jendela EasyEffects")
            .css_classes(["music-action-btn"])
            .build();

        tab_header.append(&tabs);
        tab_header.append(&spacer);
        tab_header.append(&bypass_btn);
        tab_header.append(&open_ee_btn);

        // === STACK: Equalizer | Lyrics ===
        let stack = Stack::builder()
            .transition_type(StackTransitionType::SlideLeftRight)
            .transition_duration(220)
            .hexpand(true)
            .vexpand(true)
            .height_request(158)
            .build();

        // --- TAB 1: Equalizer 10-band EasyEffects ---
        let eq_page = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .build();

        let bands_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(4)
            .homogeneous(true)
            .vexpand(true)
            .build();

        let init_bands = eq_state.borrow().bands;
        let eq_adjs_vec: Vec<Adjustment> = (0..10)
            .map(|i| Adjustment::new(init_bands[i], -12.0, 12.0, 1.0, 2.0, 0.0))
            .collect();
        let eq_adjs: Rc<RefCell<[Adjustment; 10]>> =
            Rc::new(RefCell::new(eq_adjs_vec.try_into().expect("10 bands")));

        for (i, band_label) in EQ_LABELS.iter().enumerate() {
            let col = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(4)
                .halign(Align::Center)
                .build();
            let adj = eq_adjs.borrow()[i].clone();
            let scale = Scale::builder()
                .orientation(Orientation::Vertical)
                .inverted(true)
                .adjustment(&adj)
                .draw_value(false)
                .vexpand(true)
                .css_classes(["eq-scale"])
                .build();
            let lbl = Label::builder()
                .label(*band_label)
                .css_classes(["eq-band-lbl"])
                .build();
            col.append(&scale);
            col.append(&lbl);
            bands_row.append(&col);
        }

        // FlowBox 5 per baris: 10 preset tidak lagi memaksa card melebar keluar layar
        let presets_row = FlowBox::builder()
            .max_children_per_line(5)
            .min_children_per_line(5)
            .column_spacing(5)
            .row_spacing(5)
            .homogeneous(true)
            .selection_mode(SelectionMode::None)
            .build();
        let eq_preset_btns: Rc<RefCell<Vec<(&'static str, Button)>>> =
            Rc::new(RefCell::new(Vec::new()));
        for (name, _) in EQ_PRESETS {
            let btn = Button::builder()
                .label(name)
                .can_focus(false)
                .css_classes(["eq-preset-btn"])
                .build();
            presets_row.insert(&state_layer::wrap(&btn, 11.0), -1);
            eq_preset_btns.borrow_mut().push((name, btn));
        }

        let eq_sweep_area = DrawingArea::builder()
            .can_target(false)
            .hexpand(true)
            .vexpand(true)
            .build();
        let eq_anim: Rc<RefCell<EqAnim>> = Rc::new(RefCell::new(EqAnim {
            from: init_bands,
            to: init_bands,
            start_us: 0,
            gen: 0,
            active: false,
        }));
        {
            let anim = eq_anim.clone();
            let adjs = eq_adjs.clone();
            eq_sweep_area.set_draw_func(move |_, cr, w, h| {
                draw_eq_sweep(cr, w as f64, h as f64, &anim.borrow(), &adjs.borrow());
            });
        }
        let bands_overlay = gtk::Overlay::builder().vexpand(true).build();
        bands_overlay.set_child(Some(&bands_row));
        bands_overlay.add_overlay(&eq_sweep_area);
        bands_overlay.set_measure_overlay(&eq_sweep_area, false);
        eq_page.append(&bands_overlay);
        eq_page.append(&presets_row);

        // --- TAB 2: Lyrics synced (LRCLIB) ---
        let lyrics_scroll = ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .hexpand(true)
            .build();
        let lyrics_box = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(6)
            .valign(Align::Start)
            .margin_top(10)
            .margin_bottom(10)
            .build();
        lyrics_box.append(
            &Label::builder()
                .label("Putar lagu untuk memuat lirik otomatis")
                .halign(Align::Center)
                .css_classes(["lyric-line"])
                .build(),
        );
        lyrics_scroll.set_child(Some(&lyrics_box));

        stack.add_named(&eq_page, Some("eq"));
        stack.add_named(&lyrics_scroll, Some("lyrics"));
        stack.set_visible_child_name("eq");

        right_col.append(&tab_header);
        right_col.append(&stack);

        content.append(&hero_row);
        content.append(&divider);
        content.append(&right_col);

        let track = Rc::new(RefCell::new(TrackInfo::default()));
        let art_pixbuf: Rc<RefCell<Option<Pixbuf>>> = Rc::new(RefCell::new(None));
        let art_url_loaded: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let spin_angle = Rc::new(Cell::new(0.0_f64));
        let viz_phase = Rc::new(Cell::new(0.0_f64));
        let eq_updating = Rc::new(Cell::new(false));

        {
            let ap = art_pixbuf.clone();
            let ang = spin_angle.clone();
            let vp = viz_phase.clone();
            let tr = track.clone();
            disc_area.set_draw_func(move |_, cr, w, h| {
                draw_vinyl_visualizer(
                    cr,
                    w as f64,
                    h as f64,
                    ap.borrow().as_ref(),
                    ang.get(),
                    vp.get(),
                    tr.borrow().playing,
                );
            });
        }

        {
            let tr = track.clone();
            let vp = viz_phase.clone();
            wave_area.set_draw_func(move |_, cr, w, h| {
                let t = tr.borrow();
                let frac = if t.length_us > 0 {
                    (t.position_us as f64 / t.length_us as f64).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                draw_wave_seek(cr, w as f64, h as f64, frac, vp.get(), t.playing);
            });
        }

        let mp = Self {
            content,
            disc_area,
            wave_area: wave_area.clone(),
            title_lbl,
            artist_lbl,
            sink_chip,
            source_chip,
            pos_lbl,
            len_lbl,
            play_icon,
            stack,
            eq_tab_btn: eq_tab_btn.clone(),
            lyrics_tab_btn: lyrics_tab_btn.clone(),
            eq_state,
            eq_adjs: eq_adjs.clone(),
            eq_preset_btns: eq_preset_btns.clone(),
            bypass_btn: bypass_btn.clone(),
            eq_updating,
            eq_sweep_area,
            eq_anim,
            lyrics_box,
            lyrics_scroll,
            lyrics_lines: Rc::new(RefCell::new(Vec::new())),
            lyrics_key: Rc::new(RefCell::new(String::new())),
            last_active_lyric: Rc::new(Cell::new(None)),
            track,
            art_pixbuf,
            art_url_loaded,
            spin_angle,
            viz_phase,
            active: Rc::new(Cell::new(false)),
            anim_running: Rc::new(Cell::new(false)),
            poll_running: Rc::new(Cell::new(false)),
        };

        mp.sync_eq_preset_buttons();

        // Tab switchers
        {
            let m = mp.clone();
            eq_tab_btn.connect_clicked(move |_| m.set_tab("eq"));
            let m2 = mp.clone();
            lyrics_tab_btn.connect_clicked(move |_| m2.set_tab("lyrics"));
        }

        // EQ sliders -> EasyEffects
        for i in 0..10 {
            let adj = eq_adjs.borrow()[i].clone();
            let m = mp.clone();
            adj.connect_value_changed(move |a| {
                if m.eq_updating.get() {
                    return;
                }
                // Input manual mengambil alih: batalkan morph + sweep
                {
                    let mut anim = m.eq_anim.borrow_mut();
                    anim.active = false;
                    anim.gen = anim.gen.wrapping_add(1);
                }
                m.eq_sweep_area.queue_draw();
                let st = {
                    let mut s = m.eq_state.borrow_mut();
                    s.bands[i] = a.value().round();
                    s.preset = "Custom".to_string();
                    s.clone()
                };
                m.sync_eq_preset_buttons();
                thread::spawn(move || easyeffects::apply_state(&st));
            });
        }

        // EQ presets
        for (name, btn) in eq_preset_btns.borrow().iter() {
            let pname = *name;
            let m = mp.clone();
            btn.connect_clicked(move |_| m.apply_preset(pname));
        }

        // Bypass & EasyEffects UI
        {
            let m = mp.clone();
            bypass_btn.connect_clicked(move |_| {
                let st = {
                    let mut s = m.eq_state.borrow_mut();
                    s.bypass = !s.bypass;
                    s.clone()
                };
                motion::set_class(&m.bypass_btn, "active", st.bypass);
                thread::spawn(move || easyeffects::apply_state(&st));
            });
            open_ee_btn.connect_clicked(|_| easyeffects::launch_easyeffects_ui());
        }

        // Transport
        {
            let m = mp.clone();
            prev_btn.connect_clicked(move |_| m.send_mpris("Previous"));
            let m2 = mp.clone();
            play_btn.connect_clicked(move |_| m2.send_mpris("PlayPause"));
            let m3 = mp.clone();
            next_btn.connect_clicked(move |_| m3.send_mpris("Next"));
        }

        // Seek on wave progress bar
        {
            let m = mp.clone();
            let click = GestureClick::builder().button(1).build();
            click.connect_pressed(move |_, _, x, _| {
                let w = m.wave_area.width() as f64;
                if w <= 1.0 {
                    return;
                }
                let frac = (x / w).clamp(0.0, 1.0);
                let (bus, len) = {
                    let t = m.track.borrow();
                    (t.bus_name.clone(), t.length_us)
                };
                if let (Some(b), l) = (bus, len) {
                    if l > 0 {
                        let target = (frac * l as f64) as i64;
                        m.track.borrow_mut().position_us = target;
                        m.pos_lbl.set_label(&fmt_us(target));
                        m.wave_area.queue_draw();
                        seek_mpris(&b, target);
                    }
                }
            });
            wave_area.add_controller(click);
        }

        mp
    }

    pub fn prewarm(&self) {
        if !self.active.get() {
            self.refresh_now();
        }
    }

    pub fn on_open(&self) {
        self.active.set(true);
        self.refresh_now();
        let this = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(360), move || {
            if this.active.get() {
                this.start_loops();
            }
        });
    }

    pub fn on_close(&self) {
        self.active.set(false);
        self.anim_running.set(false);
        self.poll_running.set(false);
        // Album art dipertahankan sebagai cache: buka lagi instan tanpa fetch ulang
    }

    fn set_tab(&self, tab: &str) {
        let is_eq = tab == "eq";
        motion::set_class(&self.eq_tab_btn, "active", is_eq);
        motion::set_class(&self.lyrics_tab_btn, "active", !is_eq);
        self.stack.set_visible_child_name(tab);
    }

    fn apply_preset(&self, name: &str) {
        let Some((_, bands)) = EQ_PRESETS.iter().find(|(n, _)| *n == name) else {
            return;
        };
        let st = {
            let mut s = self.eq_state.borrow_mut();
            s.bands = *bands;
            s.preset = name.to_string();
            s.bypass = false;
            s.clone()
        };
        self.sync_eq_preset_buttons();
        thread::spawn(move || easyeffects::apply_state(&st));
        if motion::reduced_motion() {
            self.eq_updating.set(true);
            for (i, &val) in bands.iter().enumerate() {
                self.eq_adjs.borrow()[i].set_value(val);
            }
            self.eq_updating.set(false);
            return;
        }
        let from: [f64; 10] = {
            let adjs = self.eq_adjs.borrow();
            std::array::from_fn(|i| adjs[i].value())
        };
        let gen = {
            let mut anim = self.eq_anim.borrow_mut();
            anim.from = from;
            anim.to = *bands;
            anim.start_us = 0;
            anim.gen = anim.gen.wrapping_add(1);
            anim.active = true;
            anim.gen
        };
        let m = self.clone();
        self.eq_sweep_area.add_tick_callback(move |area, fc| {
            let now = fc.frame_time();
            let (elapsed_ms, done) = {
                let mut anim = m.eq_anim.borrow_mut();
                if !anim.active || anim.gen != gen {
                    return glib::ControlFlow::Break;
                }
                if anim.start_us == 0 {
                    anim.start_us = now;
                }
                let elapsed = (now - anim.start_us) as f64 / 1000.0;
                let total = motion::EQ_MORPH_MS + motion::EQ_STAGGER_MS * 9.0;
                (elapsed, elapsed >= total.max(motion::EQ_SWEEP_MS))
            };
            // Morph tiap band dengan stagger kiri->kanan + spring
            m.eq_updating.set(true);
            {
                let anim = m.eq_anim.borrow();
                let adjs = m.eq_adjs.borrow();
                for i in 0..10 {
                    let local = ((elapsed_ms - motion::EQ_STAGGER_MS * i as f64)
                        / motion::EQ_MORPH_MS)
                        .clamp(0.0, 1.0);
                    let v = anim.from[i] + (anim.to[i] - anim.from[i]) * motion::eq_spring(local);
                    adjs[i].set_value(v.clamp(-12.0, 12.0));
                }
            }
            m.eq_updating.set(false);
            area.queue_draw();
            if done {
                m.eq_anim.borrow_mut().active = false;
                area.queue_draw();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }

    fn sync_eq_preset_buttons(&self) {
        let st = self.eq_state.borrow();
        for (name, btn) in self.eq_preset_btns.borrow().iter() {
            motion::set_class(btn, "active", st.preset == *name);
        }
        motion::set_class(&self.bypass_btn, "active", st.bypass);
    }

    fn send_mpris(&self, method: &str) {
        let Some(bus) = self.track.borrow().bus_name.clone() else {
            return;
        };
        let m = method.to_string();
        if method == "PlayPause" {
            let mut t = self.track.borrow_mut();
            t.playing = !t.playing;
            self.play_icon.set_icon_name(Some(if t.playing {
                "media-playback-pause-symbolic"
            } else {
                "media-playback-start-symbolic"
            }));
        }
        thread::spawn(move || {
            let _ = Command::new("busctl")
                .args([
                    "--user",
                    "call",
                    &bus,
                    "/org/mpris/MediaPlayer2",
                    "org.mpris.MediaPlayer2.Player",
                    &m,
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
    }

    fn start_loops(&self) {
        if !self.anim_running.replace(true) {
            let this = self.clone();
            glib::timeout_add_local(Duration::from_millis(33), move || {
                if !this.anim_running.get() || !this.active.get() {
                    this.anim_running.set(false);
                    return glib::ControlFlow::Break;
                }
                if this.track.borrow().playing && !motion::reduced_motion() {
                    this.spin_angle.set((this.spin_angle.get() + 0.018) % TAU);
                    this.viz_phase.set(this.viz_phase.get() + 0.14);
                    this.disc_area.queue_draw();
                    this.wave_area.queue_draw();
                }
                glib::ControlFlow::Continue
            });
        }

        if !self.poll_running.replace(true) {
            let this = self.clone();
            glib::timeout_add_local(Duration::from_secs(2), move || {
                if !this.poll_running.get() || !this.active.get() {
                    this.poll_running.set(false);
                    return glib::ControlFlow::Break;
                }
                this.refresh_now();
                glib::ControlFlow::Continue
            });
        }
    }

    fn refresh_now(&self) {
        let (tx, rx) = mpsc::channel::<(TrackInfo, String)>();
        thread::spawn(move || {
            let tr = fetch_mpris_track();
            let sink = fetch_sink_name();
            let _ = tx.send((tr, sink));
        });
        let this = self.clone();
        glib::timeout_add_local(Duration::from_millis(30), move || match rx.try_recv() {
            Ok((info, sink)) => {
                this.apply_track(info, sink);
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        });
    }

    fn apply_track(&self, info: TrackInfo, sink: String) {
        self.title_lbl.set_label(if info.title.is_empty() {
            "Nothing playing"
        } else {
            &info.title
        });
        self.artist_lbl.set_label(&if info.artist.is_empty() {
            "Putar lagu di aplikasi apapun".to_string()
        } else {
            format!("By {}", info.artist)
        });
        self.sink_chip.set_label(&sink);
        self.source_chip.set_label(&if info.player_name.is_empty() {
            "MPRIS".to_string()
        } else {
            format!("Via {}", info.player_name)
        });
        self.pos_lbl.set_label(&fmt_us(info.position_us));
        self.len_lbl.set_label(&fmt_us(info.length_us));
        self.play_icon.set_icon_name(Some(if info.playing {
            "media-playback-pause-symbolic"
        } else {
            "media-playback-start-symbolic"
        }));

        if info.art_url != *self.art_url_loaded.borrow() {
            *self.art_url_loaded.borrow_mut() = info.art_url.clone();
            if let Some(ref url) = info.art_url {
                self.fetch_album_art(url.clone());
            } else {
                *self.art_pixbuf.borrow_mut() = None;
                self.disc_area.queue_draw();
            }
        }

        let key = format!("{}||{}", info.artist.trim(), info.title.trim());
        let lyrics_visible = self.stack.visible_child_name().as_deref() == Some("lyrics");
        if lyrics_visible && !info.title.is_empty() && key != *self.lyrics_key.borrow() {
            *self.lyrics_key.borrow_mut() = key;
            self.fetch_lyrics(info.artist.clone(), info.title.clone());
        }

        let pos_ms = info.position_us / 1000;
        *self.track.borrow_mut() = info;
        self.highlight_active_lyric(pos_ms);
        self.disc_area.queue_draw();
        self.wave_area.queue_draw();
    }

    fn fetch_album_art(&self, url: String) {
        let (tx, rx) = mpsc::channel::<Option<PathBuf>>();
        thread::spawn(move || {
            let p = if let Some(local) = url.strip_prefix("file://") {
                let pb = PathBuf::from(local.replace("%20", " "));
                pb.is_file().then_some(pb)
            } else if url.starts_with("http://") || url.starts_with("https://") {
                let mut h = DefaultHasher::new();
                url.hash(&mut h);
                let cache =
                    std::env::temp_dir().join(format!("dawnshell-music-art-{:016x}", h.finish()));
                if cache.is_file() {
                    Some(cache)
                } else {
                    let ok = Command::new("curl")
                        .args([
                            "-sL",
                            "--max-time",
                            "5",
                            "-o",
                            cache.to_string_lossy().as_ref(),
                            &url,
                        ])
                        .status()
                        .is_ok_and(|s| s.success());
                    (ok && cache.is_file()).then_some(cache)
                }
            } else {
                None
            };
            let _ = tx.send(p);
        });
        let this = self.clone();
        glib::timeout_add_local(Duration::from_millis(40), move || match rx.try_recv() {
            Ok(Some(path)) => {
                *this.art_pixbuf.borrow_mut() =
                    Pixbuf::from_file_at_scale(&path, 220, 220, true).ok();
                this.disc_area.queue_draw();
                glib::ControlFlow::Break
            }
            Ok(None) | Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        });
    }

    fn fetch_lyrics(&self, artist: String, title: String) {
        while let Some(c) = self.lyrics_box.first_child() {
            self.lyrics_box.remove(&c);
        }
        self.lyrics_lines.borrow_mut().clear();
        self.last_active_lyric.set(None);
        self.lyrics_box.append(
            &Label::builder()
                .label("Mencari lirik...")
                .halign(Align::Center)
                .css_classes(["lyric-line"])
                .build(),
        );

        let (tx, rx) = mpsc::channel::<Vec<LyricLine>>();
        thread::spawn(move || {
            let lines = fetch_best_lyrics(&artist, &title, 0);
            let _ = tx.send(lines);
        });
        let this = self.clone();
        glib::timeout_add_local(Duration::from_millis(80), move || match rx.try_recv() {
            Ok(lines) => {
                while let Some(c) = this.lyrics_box.first_child() {
                    this.lyrics_box.remove(&c);
                }
                if lines.is_empty() {
                    this.lyrics_box.append(
                        &Label::builder()
                            .label("Lirik tidak ditemukan untuk lagu ini")
                            .halign(Align::Center)
                            .css_classes(["lyric-line"])
                            .build(),
                    );
                } else {
                    let mut stored = Vec::with_capacity(lines.len());
                    let script = crate::settings::Settings::load().lyrics_script;
                    for l in lines {
                        let shown = format_lyric_for_script(&l, script);
                        let lbl = Label::builder()
                            .label(&shown)
                            .halign(Align::Start)
                            .wrap(true)
                            .css_classes(["lyric-line"])
                            .build();
                        this.lyrics_box.append(&lbl);
                        stored.push((l, lbl));
                    }
                    *this.lyrics_lines.borrow_mut() = stored;
                }
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        });
    }

    fn highlight_active_lyric(&self, pos_ms: i64) {
        let lines = self.lyrics_lines.borrow();
        if lines.is_empty() {
            return;
        }
        let active = lines.iter().rposition(|(l, _)| l.time_ms <= pos_ms);
        if active == self.last_active_lyric.get() {
            return;
        }
        self.last_active_lyric.set(active);
        for (i, (_, lbl)) in lines.iter().enumerate() {
            let is_act = active == Some(i);
            let is_near = active.is_some_and(|a| (i as isize - a as isize).abs() == 1);
            motion::set_class(lbl, "active", is_act);
            motion::set_class(lbl, "near", is_near);
        }
        if let Some(idx) = active {
            let frac = idx as f64 / lines.len().max(1) as f64;
            let vadj = self.lyrics_scroll.vadjustment();
            let target = ((vadj.upper() - vadj.page_size()) * frac).max(0.0);
            vadj.set_value(target);
        }
    }
}

/// Sweep listrik kiri->kanan menempel di ujung atas tiap band:
/// arc bercahaya mengikuti kurva gain saat band morph, leading edge
/// terang + trailing glow + micro-sparks deterministik.
fn draw_eq_sweep(cr: &cairo::Context, w: f64, h: f64, anim: &EqAnim, adjs: &[Adjustment; 10]) {
    if !anim.active || w < 40.0 || h < 40.0 {
        return;
    }
    let now_us = glib::monotonic_time();
    let elapsed_ms = if anim.start_us == 0 {
        0.0
    } else {
        (now_us - anim.start_us) as f64 / 1000.0
    };
    let sweep_t = (elapsed_ms / motion::EQ_SWEEP_MS).clamp(0.0, 1.0);
    // Fade out bersih setelah sweep selesai
    let fade = if sweep_t >= 1.0 {
        (1.0 - (elapsed_ms - motion::EQ_SWEEP_MS) / 220.0).clamp(0.0, 1.0)
    } else {
        1.0
    };
    if fade <= 0.0 {
        return;
    }
    let col_w = w / 10.0;
    // Area slider: sisakan ruang label di bawah
    let top = 10.0;
    let bottom = h - 24.0;
    let pts: Vec<(f64, f64)> = (0..10)
        .map(|i| {
            let x = col_w * (i as f64 + 0.5);
            let frac = ((adjs[i].value() + 12.0) / 24.0).clamp(0.0, 1.0);
            let y = bottom - frac * (bottom - top);
            (x, y)
        })
        .collect();
    let head_x = sweep_t * w;
    let pal = theme::current_palette();
    let (ar, ag, ab) = pal.accent_rgb();
    let alpha = motion::EQ_SWEEP_INTENSITY * fade;

    // Trailing glow: kurva band di belakang leading edge, 3 lapis bloom
    for (width, a) in [(7.0, 0.10), (3.5, 0.22), (1.6, 0.75)] {
        cr.set_source_rgba(ar, ag, ab, a * alpha);
        cr.set_line_width(width);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        let mut started = false;
        for &(x, y) in &pts {
            if x > head_x {
                break;
            }
            if started {
                cr.line_to(x, y);
            } else {
                cr.move_to(x, y);
                started = true;
            }
        }
        // Ujung kurva menempel ke posisi sweep saat ini (interpolasi)
        if sweep_t > 0.0 && sweep_t < 1.0 {
            let idx = (sweep_t * 9.0).floor() as usize;
            let f = sweep_t * 9.0 - idx as f64;
            if idx + 1 < 10 {
                let (x0, y0) = pts[idx];
                let (x1, y1) = pts[idx + 1];
                cr.line_to(x0 + (x1 - x0) * f, y0 + (y1 - y0) * f);
            }
        }
        let _ = cr.stroke();
    }

    // Leading edge: inti terang + halo
    if sweep_t > 0.0 && sweep_t < 1.0 {
        let idx = (sweep_t * 9.0).floor() as usize;
        let f = sweep_t * 9.0 - idx as f64;
        let (hx, hy) = if idx + 1 < 10 {
            let (x0, y0) = pts[idx];
            let (x1, y1) = pts[idx + 1];
            (x0 + (x1 - x0) * f, y0 + (y1 - y0) * f)
        } else {
            pts[9]
        };
        for (r, a) in [(11.0, 0.16), (6.0, 0.35), (2.6, 0.95)] {
            cr.set_source_rgba(1.0, 1.0, 1.0, a * alpha);
            cr.arc(hx, hy, r, 0.0, TAU);
            let _ = cr.fill();
        }
        // Micro-sparks deterministik di sekitar leading edge
        let seed = (elapsed_ms / 16.0) as u64;
        for k in 0..7u64 {
            let mut s = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(k * 97 + 13);
            s ^= s >> 33;
            let ang = (s % 628) as f64 / 100.0;
            let dist = 6.0 + ((s >> 8) % 16) as f64;
            let sx = hx + ang.cos() * dist;
            let sy = hy + ang.sin() * dist * 0.7;
            cr.set_source_rgba(ar, ag, ab, 0.8 * alpha);
            cr.arc(sx, sy, 1.1, 0.0, TAU);
            let _ = cr.fill();
        }
    }
}

fn draw_vinyl_visualizer(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    art: Option<&Pixbuf>,
    angle: f64,
    phase: f64,
    playing: bool,
) {
    let cx = w * 0.5;
    let cy = h * 0.5;
    let disc_r = w.min(h) * 0.38;
    let pal = theme::current_palette();
    let (ar, ag, ab) = parse_rgb(pal.accent);

    let bars = 44usize;
    for i in 0..bars {
        let a = (i as f64 / bars as f64) * TAU;
        let wave = if playing {
            (a * 5.0 + phase).sin().abs() * 0.55 + (a * 3.0 - phase * 1.3).cos().abs() * 0.45
        } else {
            0.12
        };
        let len = 4.0 + wave * 13.0;
        let r0 = disc_r + 3.0;
        let r1 = r0 + len;
        cr.set_source_rgba(ar, ag, ab, if playing { 0.45 + wave * 0.5 } else { 0.25 });
        cr.set_line_width(2.1);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.move_to(cx + a.cos() * r0, cy + a.sin() * r0);
        cr.line_to(cx + a.cos() * r1, cy + a.sin() * r1);
        let _ = cr.stroke();
    }

    let _ = cr.save();
    cr.arc(cx, cy, disc_r, 0.0, TAU);
    cr.clip();
    cr.translate(cx, cy);
    cr.rotate(angle);
    if let Some(pb) = art {
        let pw = pb.width() as f64;
        let ph = pb.height() as f64;
        let scale = (disc_r * 2.0 / pw).max(disc_r * 2.0 / ph);
        cr.scale(scale, scale);
        cr.set_source_pixbuf(pb, -pw * 0.5, -ph * 0.5);
        let _ = cr.paint();
    } else {
        cr.set_source_rgba(0.14, 0.17, 0.24, 1.0);
        let _ = cr.paint();
    }
    let _ = cr.restore();

    cr.arc(cx, cy, disc_r, 0.0, TAU);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.18);
    cr.set_line_width(1.2);
    let _ = cr.stroke();

    cr.arc(cx, cy, disc_r * 0.22, 0.0, TAU);
    cr.set_source_rgba(0.08, 0.09, 0.12, 0.96);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(ar, ag, ab, 0.45);
    cr.set_line_width(1.5);
    let _ = cr.stroke();

    cr.arc(cx, cy, disc_r * 0.08, 0.0, TAU);
    cr.set_source_rgba(0.24, 0.26, 0.32, 0.95);
    let _ = cr.fill();
}

fn draw_wave_seek(cr: &cairo::Context, w: f64, h: f64, frac: f64, phase: f64, playing: bool) {
    let mid_y = h * 0.5;
    let pad = 8.0;
    let track_w = (w - pad * 2.0).max(1.0);
    let knob_x = pad + track_w * frac.clamp(0.0, 1.0);
    let pal = theme::current_palette();
    let (ar, ag, ab) = parse_rgb(pal.accent);

    cr.set_source_rgba(1.0, 1.0, 1.0, 0.16);
    cr.set_line_width(4.0);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.move_to(pad, mid_y);
    cr.line_to(pad + track_w, mid_y);
    let _ = cr.stroke();

    cr.set_source_rgba(ar, ag, ab, 0.95);
    cr.set_line_width(4.0);
    cr.new_path();
    let steps = 40usize;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let x = pad + (knob_x - pad) * t;
        let amp = if playing {
            4.2 * (t * std::f64::consts::PI).sin()
        } else {
            0.0
        };
        let y = mid_y + (t * 14.0 - phase * 0.7).sin() * amp;
        if i == 0 {
            cr.move_to(x, y);
        } else {
            cr.line_to(x, y);
        }
    }
    let _ = cr.stroke();

    cr.arc(knob_x, mid_y, 7.0, 0.0, TAU);
    cr.set_source_rgba(ar, ag, ab, 1.0);
    let _ = cr.fill();
}

pub(crate) fn fetch_mpris_track() -> TrackInfo {
    let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return TrackInfo::default();
    };
    let Ok(res) = conn.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
        None,
        Some(glib::VariantTy::new("(as)").unwrap()),
        gio::DBusCallFlags::NONE,
        600,
        gio::Cancellable::NONE,
    ) else {
        return TrackInfo::default();
    };

    let names: Vec<String> = res.child_value(0).get().unwrap_or_default();
    let mut best: Option<TrackInfo> = None;

    for bus in names
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
    {
        let status = conn
            .call_sync(
                Some(&bus),
                "/org/mpris/MediaPlayer2",
                "org.freedesktop.DBus.Properties",
                "Get",
                Some(&("org.mpris.MediaPlayer2.Player", "PlaybackStatus").to_variant()),
                Some(glib::VariantTy::new("(v)").unwrap()),
                gio::DBusCallFlags::NONE,
                400,
                gio::Cancellable::NONE,
            )
            .ok()
            .and_then(|v| v.child_value(0).get::<glib::Variant>())
            .and_then(|v| v.get::<String>())
            .unwrap_or_default();
        let playing = status == "Playing";

        let meta_var = conn
            .call_sync(
                Some(&bus),
                "/org/mpris/MediaPlayer2",
                "org.freedesktop.DBus.Properties",
                "Get",
                Some(&("org.mpris.MediaPlayer2.Player", "Metadata").to_variant()),
                Some(glib::VariantTy::new("(v)").unwrap()),
                gio::DBusCallFlags::NONE,
                400,
                gio::Cancellable::NONE,
            )
            .ok()
            .and_then(|v| v.child_value(0).get::<glib::Variant>());

        let mut title = String::new();
        let mut artist = String::new();
        let mut art_url = None;
        let mut length_us = 0i64;
        if let Some(dict) = meta_var {
            for i in 0..dict.n_children() {
                let entry = dict.child_value(i);
                let k = entry.child_value(0).get::<String>().unwrap_or_default();
                let val = entry.child_value(1).get::<glib::Variant>();
                match (k.as_str(), val) {
                    ("xesam:title", Some(v)) => title = v.get::<String>().unwrap_or_default(),
                    ("xesam:artist", Some(v)) => {
                        if let Some(arr) = v.get::<Vec<String>>() {
                            artist = arr.join(", ");
                        }
                    }
                    ("mpris:artUrl", Some(v)) => {
                        art_url = v.get::<String>().filter(|s| !s.is_empty());
                    }
                    ("mpris:length", Some(v)) => {
                        length_us = v
                            .get::<i64>()
                            .or_else(|| v.get::<u64>().map(|u| u as i64))
                            .unwrap_or(0);
                    }
                    _ => {}
                }
            }
        }

        let position_us = conn
            .call_sync(
                Some(&bus),
                "/org/mpris/MediaPlayer2",
                "org.freedesktop.DBus.Properties",
                "Get",
                Some(&("org.mpris.MediaPlayer2.Player", "Position").to_variant()),
                Some(glib::VariantTy::new("(v)").unwrap()),
                gio::DBusCallFlags::NONE,
                400,
                gio::Cancellable::NONE,
            )
            .ok()
            .and_then(|v| v.child_value(0).get::<glib::Variant>())
            .and_then(|v| v.get::<i64>())
            .unwrap_or(0);

        let player_name = bus
            .trim_start_matches("org.mpris.MediaPlayer2.")
            .split('.')
            .next()
            .unwrap_or("Player")
            .to_string();

        let info = TrackInfo {
            bus_name: Some(bus),
            title,
            artist,
            player_name,
            art_url,
            playing,
            position_us,
            length_us,
        };
        if playing {
            return info;
        }
        if best.is_none() && !info.title.is_empty() {
            best = Some(info);
        }
    }
    best.unwrap_or_default()
}

fn seek_mpris(bus: &str, pos_us: i64) {
    let b = bus.to_string();
    thread::spawn(move || {
        let _ = Command::new("busctl")
            .args([
                "--user",
                "call",
                &b,
                "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player",
                "SetPosition",
                "ox",
                "/org/mpris/MediaPlayer2/TrackList/NoTrack",
                &pos_us.to_string(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

fn fetch_sink_name() -> String {
    Command::new("wpctl")
        .args(["inspect", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            let txt = String::from_utf8_lossy(&o.stdout);
            for key in ["node.nick", "node.description"] {
                if let Some(line) = txt.lines().find(|l| l.contains(key)) {
                    if let Some((_, rhs)) = line.split_once('=') {
                        let s = rhs.trim().trim_matches('"').trim();
                        if !s.is_empty() {
                            return Some(s.to_string());
                        }
                    }
                }
            }
            None
        })
        .unwrap_or_else(|| "Speaker".to_string())
}

pub(crate) fn fetch_lrclib_synced(artist: &str, title: &str) -> Vec<LyricLine> {
    let enc = |s: &str| {
        let mut out = String::new();
        for b in s.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(b as char),
                b' ' => out.push('+'),
                _ => out.push_str(&format!("%{b:02X}")),
            }
        }
        out
    };
    let get_json = |url: &str| -> Option<serde_json::Value> {
        let out = Command::new("curl")
            .args([
                "-sL",
                "--max-time",
                "6",
                "-A",
                "DawnShell/0.1 (lyrics)",
                url,
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        serde_json::from_slice(&out.stdout).ok()
    };
    let synced_of = |v: &serde_json::Value| -> Vec<LyricLine> {
        v.get("syncedLyrics")
            .and_then(|x| x.as_str())
            .map(parse_lrc)
            .unwrap_or_default()
    };
    let plain_of = |v: &serde_json::Value| -> Vec<LyricLine> {
        // Lirik polos tanpa sinkronisasi: tampilkan utuh, tanpa highlight aktif.
        v.get("plainLyrics")
            .and_then(|x| x.as_str())
            .map(|text| {
                text.lines()
                    .map(|l| LyricLine {
                        time_ms: i64::MAX / 2,
                        text: if l.trim().is_empty() {
                            " ".to_string()
                        } else {
                            l.trim().to_string()
                        },
                        roman: None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    };

    // Judul dari pemutar (mis. Aeri/YouTube Music) sering berbentuk
    // "ソラニン - Soranin" atau "Judul (Official Video)": coba varian bersihnya.
    let mut candidates: Vec<String> = vec![title.to_string()];
    for sep in [" - ", " (", " [", " | "] {
        if let Some((head, _)) = title.split_once(sep) {
            let head = head.trim().to_string();
            if !head.is_empty() && !candidates.contains(&head) {
                candidates.push(head);
            }
        }
        if let Some((_, tail)) = title.rsplit_once(sep) {
            let tail = tail.trim().trim_end_matches([')', ']']).trim().to_string();
            if !tail.is_empty() && !candidates.contains(&tail) {
                candidates.push(tail);
            }
        }
    }

    let mut plain_fallback: Vec<LyricLine> = Vec::new();
    for cand in &candidates {
        let url = format!(
            "https://lrclib.net/api/get?artist_name={}&track_name={}",
            enc(artist),
            enc(cand)
        );
        if let Some(val) = get_json(&url) {
            let lines = synced_of(&val);
            if !lines.is_empty() {
                return lines;
            }
            if plain_fallback.is_empty() {
                plain_fallback = plain_of(&val);
            }
        }
    }
    // Pencarian bebas LRCLIB: ambil hasil pertama yang punya lirik tersinkron.
    for cand in &candidates {
        let url = format!(
            "https://lrclib.net/api/search?artist_name={}&track_name={}",
            enc(artist),
            enc(cand)
        );
        if let Some(serde_json::Value::Array(results)) = get_json(&url) {
            for val in &results {
                let lines = synced_of(val);
                if !lines.is_empty() {
                    return lines;
                }
                if plain_fallback.is_empty() {
                    plain_fallback = plain_of(val);
                }
            }
        }
    }
    plain_fallback
}

fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut out = Vec::new();
    for line in lrc.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('[') {
            continue;
        }
        let Some((ts, text)) = trimmed[1..].split_once(']') else {
            continue;
        };
        let Some((mm, ss)) = ts.split_once(':') else {
            continue;
        };
        let Ok(m) = mm.trim().parse::<i64>() else {
            continue;
        };
        let Ok(s) = ss.trim().parse::<f64>() else {
            continue;
        };
        let text = text.trim().to_string();
        if !text.is_empty() {
            out.push(LyricLine {
                time_ms: m * 60_000 + (s * 1000.0) as i64,
                text,
                roman: None,
            });
        }
    }
    out
}

/// Format teks satu baris lirik sesuai pilihan Kanji / Romaji / Keduanya.
pub(crate) fn format_lyric_for_script(
    line: &LyricLine,
    script: crate::settings::LyricsScript,
) -> String {
    use crate::settings::LyricsScript;
    let rom = line
        .roman
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| kana_fallback_romaji(&line.text));
    match script {
        LyricsScript::Original => line.text.clone(),
        LyricsScript::Romaji => rom.unwrap_or_else(|| line.text.clone()),
        LyricsScript::Both => match rom {
            Some(r) if r != line.text => format!("{}\n{}", line.text, r),
            _ => line.text.clone(),
        },
    }
}

/// Ambil lirik terbaik: prioritas cache lokal Aeri (`ytm-rs`, sudah lengkap dengan Kanji + Romaji
/// tersinkron presisi milidetik), fallback ke LRCLIB untuk pemutar musik lain.
pub(crate) fn fetch_best_lyrics(artist: &str, title: &str, length_us: i64) -> Vec<LyricLine> {
    if let Some(lines) = fetch_aeri_lyrics(artist, title, length_us) {
        if !lines.is_empty() {
            return lines;
        }
    }
    fetch_lrclib_synced(artist, title)
}

fn aeri_data_dir() -> Option<PathBuf> {
    let base = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".local/share"))
        })?;
    let dir = base.join("ytm-rs");
    dir.is_dir().then_some(dir)
}

fn fetch_aeri_lyrics(artist: &str, title: &str, _length_us: i64) -> Option<Vec<LyricLine>> {
    let dir = aeri_data_dir()?;
    let video_id = find_aeri_video_id(&dir, artist, title)?;
    let cache_dir = dir.join("lyrics_cache");
    let gz_path = std::fs::read_dir(&cache_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&format!("{video_id}-")) && n.ends_with(".json.gz"))
        })?;

    let out = Command::new("gzip")
        .args(["-dc"])
        .arg(&gz_path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let root: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let sources = root.get("set")?.get("sources")?.as_array()?;

    // Cek cache romanisasi/terjemahan opsional dari Aeri (`translations/<video_id>_*.json`)
    let extra_roman: Vec<Option<String>> = load_aeri_translation_roman(&dir, &video_id);

    // Pilih source terbaik yang memiliki baris lirik (prioritas yang sudah punya `romanization`)
    let mut best_lines: Vec<LyricLine> = Vec::new();
    let mut best_has_roman = false;
    for src in sources {
        let Some(arr) = src.get("lines").and_then(|l| l.as_array()) else {
            continue;
        };
        let mut parsed = Vec::new();
        let mut has_roman = false;
        for (idx, item) in arr.iter().enumerate() {
            if item.get("instrumental").and_then(|b| b.as_bool()) == Some(true) {
                continue;
            }
            let text = item
                .get("text")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if text.is_empty() {
                continue;
            }
            let time_ms = item.get("start").and_then(|v| v.as_i64()).unwrap_or(0);
            let roman = item
                .get("romanization")
                .and_then(|s| s.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| extra_roman.get(idx).and_then(|o| o.clone()));
            if roman.is_some() {
                has_roman = true;
            }
            parsed.push(LyricLine {
                time_ms,
                text,
                roman,
            });
        }
        if !parsed.is_empty() && (best_lines.is_empty() || (has_roman && !best_has_roman)) {
            best_lines = parsed;
            best_has_roman = has_roman;
        }
    }
    (!best_lines.is_empty()).then_some(best_lines)
}

fn load_aeri_translation_roman(dir: &std::path::Path, video_id: &str) -> Vec<Option<String>> {
    let trans_dir = dir.join("translations");
    let Ok(rd) = std::fs::read_dir(&trans_dir) else {
        return Vec::new();
    };
    let prefix = format!("{video_id}_");
    for entry in rd.flatten() {
        let p = entry.path();
        if !p
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".json"))
        {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&p) {
            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                if let Some(arr) = val.get("roman").and_then(|r| r.as_array()) {
                    return arr
                        .iter()
                        .map(|x| {
                            x.as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                        })
                        .collect();
                }
            }
        }
    }
    Vec::new()
}

fn find_aeri_video_id(dir: &std::path::Path, artist: &str, title: &str) -> Option<String> {
    let ron_txt = std::fs::read_to_string(dir.join("app.ron")).ok()?;
    let session_json_raw = extract_ron_string_field(&ron_txt, "session")?;
    let session: serde_json::Value = serde_json::from_str(&session_json_raw).ok()?;
    let queue = session.get("queue")?.as_array()?;
    let cur_idx = session
        .get("index")
        .and_then(|i| i.as_u64())
        .map(|i| i as usize);

    let want_t = normalize_match(title);
    let want_a = normalize_match(artist);

    let matches_track = |item: &serde_json::Value| -> bool {
        let qt = item
            .get("title")
            .and_then(|s| s.as_str())
            .map(normalize_match)
            .unwrap_or_default();
        if qt.is_empty() || want_t.is_empty() {
            return false;
        }
        let title_ok = qt == want_t || qt.contains(&want_t) || want_t.contains(&qt);
        if !title_ok {
            return false;
        }
        if want_a.is_empty() {
            return true;
        }
        item.get("artists")
            .and_then(|a| a.as_array())
            .is_some_and(|arr| {
                arr.iter().any(|ar| {
                    ar.get("name")
                        .and_then(|s| s.as_str())
                        .map(normalize_match)
                        .is_some_and(|na| {
                            na == want_a || na.contains(&want_a) || want_a.contains(&na)
                        })
                })
            })
    };

    // 1. Cek item aktif di `queue[index]` lebih dulu
    if let Some(idx) = cur_idx {
        if let Some(item) = queue.get(idx) {
            if matches_track(item) {
                if let Some(id) = item.get("id").and_then(|s| s.as_str()) {
                    return Some(id.to_string());
                }
            }
        }
    }
    // 2. Cari di seluruh antrean Aeri (jika `index` di app.ron belum sempat di-flush)
    for item in queue {
        if matches_track(item) {
            if let Some(id) = item.get("id").and_then(|s| s.as_str()) {
                return Some(id.to_string());
            }
        }
    }
    // 3. Fallback cocok judul saja
    for item in queue {
        let qt = item
            .get("title")
            .and_then(|s| s.as_str())
            .map(normalize_match)
            .unwrap_or_default();
        if !qt.is_empty()
            && !want_t.is_empty()
            && (qt == want_t || qt.contains(&want_t) || want_t.contains(&qt))
        {
            if let Some(id) = item.get("id").and_then(|s| s.as_str()) {
                return Some(id.to_string());
            }
        }
    }
    None
}

fn extract_ron_string_field(ron: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\": \"");
    let start = ron.find(&needle)? + needle.len();
    let bytes = ron.as_bytes();
    let mut out = String::new();
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'n' => out.push('\n'),
                b't' => out.push('\t'),
                b'r' => out.push('\r'),
                other => out.push(other as char),
            }
            i += 2;
        } else if b == b'"' {
            return Some(out);
        } else {
            let ch = ron[i..].chars().next()?;
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    None
}

fn normalize_match(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .replace(['　', '・', '‐', '–', '—'], " ")
}

/// Fallback ringan konversi Hiragana/Katakana ke Romaji Hepburn (dipakai hanya saat sumber
/// lirik non-Aeri tidak menyediakan field `romanization` dan baris hanya berisi kana).
fn kana_fallback_romaji(s: &str) -> Option<String> {
    let has_kana = s.chars().any(|c| ('\u{3040}'..='\u{30FF}').contains(&c));
    let has_kanji = s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
    if !has_kana || has_kanji {
        return None;
    }
    // Normalisasi Katakana ke Hiragana agar satu tabel cukup
    let chars: Vec<char> = s
        .chars()
        .map(|c| {
            if ('\u{30A1}'..='\u{30F6}').contains(&c) {
                char::from_u32(c as u32 - 0x60).unwrap_or(c)
            } else {
                c
            }
        })
        .collect();
    let mut out = String::with_capacity(chars.len() * 2);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == 'っ' {
            if let Some(next_rom) = chars.get(i + 1).and_then(|&nc| hira_one(nc)) {
                if let Some(first) = next_rom.chars().next() {
                    out.push(first);
                }
            }
            i += 1;
            continue;
        }
        if c == 'ー' {
            if let Some(last) = out.chars().last() {
                out.push(last);
            }
            i += 1;
            continue;
        }
        if i + 1 < chars.len() {
            if let Some(dig) = hira_digraph(c, chars[i + 1]) {
                out.push_str(dig);
                i += 2;
                continue;
            }
        }
        if let Some(rom) = hira_one(c) {
            out.push_str(rom);
        } else {
            out.push(c);
        }
        i += 1;
    }
    Some(out)
}

fn hira_digraph(a: char, b: char) -> Option<&'static str> {
    Some(match (a, b) {
        ('き', 'ゃ') => "kya",
        ('き', 'ゅ') => "kyu",
        ('き', 'ょ') => "kyo",
        ('し', 'ゃ') => "sha",
        ('し', 'ゅ') => "shu",
        ('し', 'ょ') => "sho",
        ('ち', 'ゃ') => "cha",
        ('ち', 'ゅ') => "chu",
        ('ち', 'ょ') => "cho",
        ('に', 'ゃ') => "nya",
        ('に', 'ゅ') => "nyu",
        ('に', 'ょ') => "nyo",
        ('ひ', 'ゃ') => "hya",
        ('ひ', 'ゅ') => "hyu",
        ('ひ', 'ょ') => "hyo",
        ('み', 'ゃ') => "mya",
        ('み', 'ゅ') => "myu",
        ('み', 'ょ') => "myo",
        ('り', 'ゃ') => "rya",
        ('り', 'ゅ') => "ryu",
        ('り', 'ょ') => "ryo",
        ('ぎ', 'ゃ') => "gya",
        ('ぎ', 'ゅ') => "gyu",
        ('ぎ', 'ょ') => "gyo",
        ('じ', 'ゃ') => "ja",
        ('じ', 'ゅ') => "ju",
        ('じ', 'ょ') => "jo",
        ('び', 'ゃ') => "bya",
        ('び', 'ゅ') => "byu",
        ('び', 'ょ') => "byo",
        ('ぴ', 'ゃ') => "pya",
        ('ぴ', 'ゅ') => "pyu",
        ('ぴ', 'ょ') => "pyo",
        _ => return None,
    })
}

fn hira_one(c: char) -> Option<&'static str> {
    Some(match c {
        'あ' | 'ぁ' => "a",
        'い' | 'ぃ' => "i",
        'う' | 'ぅ' => "u",
        'え' | 'ぇ' => "e",
        'お' | 'ぉ' => "o",
        'か' => "ka",
        'き' => "ki",
        'く' => "ku",
        'け' => "ke",
        'こ' => "ko",
        'さ' => "sa",
        'し' => "shi",
        'す' => "su",
        'せ' => "se",
        'そ' => "so",
        'た' => "ta",
        'ち' => "chi",
        'つ' => "tsu",
        'て' => "te",
        'と' => "to",
        'な' => "na",
        'に' => "ni",
        'ぬ' => "nu",
        'ね' => "ne",
        'の' => "no",
        'は' => "ha",
        'ひ' => "hi",
        'ふ' => "fu",
        'へ' => "he",
        'ほ' => "ho",
        'ま' => "ma",
        'み' => "mi",
        'む' => "mu",
        'め' => "me",
        'も' => "mo",
        'や' | 'ゃ' => "ya",
        'ゆ' | 'ゅ' => "yu",
        'よ' | 'ょ' => "yo",
        'ら' => "ra",
        'り' => "ri",
        'る' => "ru",
        'れ' => "re",
        'ろ' => "ro",
        'わ' => "wa",
        'を' => "o",
        'ん' => "n",
        'が' => "ga",
        'ぎ' => "gi",
        'ぐ' => "gu",
        'げ' => "ge",
        'ご' => "go",
        'ざ' => "za",
        'じ' => "ji",
        'ず' => "zu",
        'ぜ' => "ze",
        'ぞ' => "zo",
        'だ' => "da",
        'ぢ' => "ji",
        'づ' => "zu",
        'で' => "de",
        'ど' => "do",
        'ば' => "ba",
        'び' => "bi",
        'ぶ' => "bu",
        'べ' => "be",
        'ぼ' => "bo",
        'ぱ' => "pa",
        'ぴ' => "pi",
        'ぷ' => "pu",
        'ぺ' => "pe",
        'ぽ' => "po",
        _ => return None,
    })
}

pub(crate) fn fmt_us(us: i64) -> String {
    let secs = (us / 1_000_000).max(0);
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

fn parse_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() >= 6 {
        let b = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(180) as f64 / 255.0;
        (b(0), b(2), b(4))
    } else {
        (0.65, 0.78, 0.55)
    }
}
