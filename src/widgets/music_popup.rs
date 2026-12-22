use crate::easyeffects::{self, EqState, EQ_LABELS, EQ_PRESETS};
use crate::motion;
use crate::theme;
use gtk::cairo;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{
    gio, glib, Adjustment, Align, Box, Button, DrawingArea, GestureClick, Image, Label,
    Orientation, Scale, ScrolledWindow, Stack, StackTransitionType,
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

#[derive(Debug, Clone, Default)]
struct TrackInfo {
    bus_name: Option<String>,
    title: String,
    artist: String,
    player_name: String,
    art_url: Option<String>,
    playing: bool,
    position_us: i64,
    length_us: i64,
}

#[derive(Debug, Clone)]
struct LyricLine {
    time_ms: i64,
    text: String,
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
            .orientation(Orientation::Vertical)
            .spacing(14)
            .css_classes(["music-popup"])
            .build();

        // === HERO TOP ROW: Vinyl Disc + Visualizer Ring | Info + Wave Seek + Transport ===
        let hero_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(18)
            .valign(Align::Center)
            .build();

        let disc_area = DrawingArea::builder()
            .content_width(136)
            .content_height(136)
            .hexpand(false)
            .vexpand(false)
            .build();

        let info_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(5)
            .hexpand(true)
            .valign(Align::Center)
            .build();

        let title_lbl = Label::builder()
            .label("Nothing playing")
            .halign(Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(24)
            .css_classes(["music-title"])
            .build();

        let artist_lbl = Label::builder()
            .label("Putar lagu di aplikasi apapun")
            .halign(Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(30)
            .css_classes(["music-artist"])
            .build();

        let chips_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .margin_top(2)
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

        let divider = Box::builder().css_classes(["music-divider"]).build();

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
            .height_request(196)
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

        for i in 0..10 {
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
                .label(EQ_LABELS[i])
                .css_classes(["eq-band-lbl"])
                .build();
            col.append(&scale);
            col.append(&lbl);
            bands_row.append(&col);
        }

        let presets_row = Box::builder()
            .orientation(Orientation::Horizontal)
                .spacing(5)
            .homogeneous(true)
            .build();
        let eq_preset_btns: Rc<RefCell<Vec<(&'static str, Button)>>> =
            Rc::new(RefCell::new(Vec::new()));
        for (name, _) in EQ_PRESETS {
            let btn = Button::builder()
                .label(name)
                .can_focus(false)
                .css_classes(["eq-preset-btn"])
                .build();
            presets_row.append(&btn);
            eq_preset_btns.borrow_mut().push((name, btn));
        }

        eq_page.append(&bands_row);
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

        content.append(&hero_row);
        content.append(&divider);
        content.append(&tab_header);
        content.append(&stack);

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

    pub fn on_open(&self) {
        self.active.set(true);
        self.refresh_now();
        self.start_loops();
    }

    pub fn on_close(&self) {
        self.active.set(false);
        self.anim_running.set(false);
        self.poll_running.set(false);
        // Bebaskan tekstur album art dari RAM saat popup ditutup
        *self.art_pixbuf.borrow_mut() = None;
        *self.art_url_loaded.borrow_mut() = None;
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
        self.eq_updating.set(true);
        for (i, &val) in bands.iter().enumerate() {
            self.eq_adjs.borrow()[i].set_value(val);
        }
        self.eq_updating.set(false);
        self.sync_eq_preset_buttons();
        thread::spawn(move || easyeffects::apply_state(&st));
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
                if this.track.borrow().playing {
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
            glib::timeout_add_local(Duration::from_secs(1), move || {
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
        if !info.title.is_empty() && key != *self.lyrics_key.borrow() {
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
            let lines = fetch_lrclib_synced(&artist, &title);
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
                            .label("Lirik tersinkronisasi tidak ditemukan")
                            .halign(Align::Center)
                            .css_classes(["lyric-line"])
                            .build(),
                    );
                } else {
                    let mut stored = Vec::with_capacity(lines.len());
                    for l in lines {
                        let lbl = Label::builder()
                            .label(&l.text)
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

fn fetch_mpris_track() -> TrackInfo {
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

fn fetch_lrclib_synced(artist: &str, title: &str) -> Vec<LyricLine> {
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
    let url = format!(
        "https://lrclib.net/api/get?artist_name={}&track_name={}",
        enc(artist),
        enc(title)
    );
    let Ok(out) = Command::new("curl")
        .args(["-sL", "--max-time", "6", &url])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return Vec::new();
    };
    let Some(lrc) = val.get("syncedLyrics").and_then(|v| v.as_str()) else {
        return Vec::new();
    };
    parse_lrc(lrc)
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
            });
        }
    }
    out
}

fn fmt_us(us: i64) -> String {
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
