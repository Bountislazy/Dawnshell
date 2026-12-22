use crate::icons;
use crate::ipc::Workspace;
use crate::motion;
use crate::popup::{BarPosition, PopupCard, PopupManager};
use crate::settings::{BarEdge, BarStyle, Settings};
use crate::theme;
use crate::widgets::audio::AudioWidget;
use crate::widgets::audio_popup::AudioPopup;
use crate::widgets::avatar::AvatarView;
use crate::widgets::battery::BatteryWidget;
use crate::widgets::battery_popup::BatteryPopup;
use crate::widgets::calendar_popup::CalendarPopup;
use crate::widgets::clock::ClockWidget;
use crate::widgets::layout_mode::LayoutModeWidget;
use crate::widgets::music_popup::MusicPopup;
use crate::widgets::network::NetworkWidget;
use crate::widgets::network_popup::NetworkPopup;
use crate::widgets::orbital_popup::{
    build_view_toggle, AudioOrbital, BatteryOrbital, CalendarOrbital,
};
use crate::widgets::sysmon::SysmonWidget;
use crate::widgets::workspaces::WorkspacesWidget;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, Button, CenterBox, DrawingArea, Image,
    Label, Orientation,
};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use std::cell::Cell;
use std::f64::consts::{FRAC_PI_2, PI};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Radius sudut rounded keluar (concave ear) di tepi kiri & kanan bar (pas untuk layar laptop).
const BAR_EAR_RADIUS: i32 = 10;

#[derive(Clone)]
pub struct BarHandle {
    window: ApplicationWindow,
    outer: Box,
    ears_area: DrawingArea,
    workspaces: WorkspacesWidget,
    layout_mode: LayoutModeWidget,
    clock: ClockWidget,
    capture_btn: Button,
    music_btn: Button,
    music_popup: Rc<MusicPopup>,
    avatar: AvatarView,
    popups: Rc<PopupManager>,
    bar_root: CenterBox,
    position: Rc<Cell<crate::settings::BarEdge>>,
    style: Rc<Cell<BarStyle>>,
    rec_btn: Button,
    rec_label: Label,
    rec_active: Rc<Cell<bool>>,
    rec_started: Rc<Cell<Option<Instant>>>,
}

impl BarHandle {
    pub fn update_workspaces(&self, workspaces: &[Workspace]) {
        if let Some(active) = workspaces.iter().find(|w| w.focused) {
            self.layout_mode.set_layout(active.layout);
        }
        self.workspaces.update(workspaces);
    }

    pub fn set_reduced_motion(&self, reduced: bool) {
        motion::set_class(&self.bar_root, "reduced-motion", reduced);
        self.popups.set_reduced_motion(reduced);
    }

    /// Tampilkan atau sembunyikan indikator `REC MM:SS` di bar (0 timer saat tidak merekam).
    pub fn set_recording(&self, active: bool) {
        if self.rec_active.replace(active) == active {
            return;
        }
        self.rec_btn.set_visible(active);
        if !active {
            self.rec_started.set(None);
            self.rec_label.set_label("REC 00:00");
            return;
        }

        let started = Instant::now();
        self.rec_started.set(Some(started));
        self.rec_label.set_label("REC 00:00");

        let active_flag = self.rec_active.clone();
        let lbl = self.rec_label.clone();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            if !active_flag.get() {
                return glib::ControlFlow::Break;
            }
            let secs = started.elapsed().as_secs();
            lbl.set_label(&format!("REC {:02}:{:02}", secs / 60, secs % 60));
            glib::ControlFlow::Continue
        });
    }

    pub fn position(&self) -> crate::settings::BarEdge {
        self.position.get()
    }

    /// Ganti posisi bar (Atas <-> Bawah) secara langsung:
    /// - Membalik anchor layer-shell & arah rounded keluar (bawah kiri/kanan <-> atas kiri/kanan)
    /// - Membalik arah popup yang menempel ke bar
    pub fn set_position(&self, pos: crate::settings::BarEdge) {
        if self.position.replace(pos) == pos {
            return;
        }
        apply_bar_edge(
            &self.window,
            &self.outer,
            &self.bar_root,
            &self.ears_area,
            pos,
        );
        self.ears_area.queue_draw();

        let popup_pos = match pos {
            crate::settings::BarEdge::Top => BarPosition::Top,
            crate::settings::BarEdge::Bottom => BarPosition::Bottom,
        };
        self.popups.set_bar_position(popup_pos);

        let this = self.clone();
        glib::idle_add_local_once(move || this.sync_surface_metrics());
    }

    pub fn toggle_music(&self) {
        let m = self.music_popup.clone();
        self.popups
            .toggle_for("music", &self.music_btn, &self.bar_root, move || {
                m.on_open();
            });
    }

    /// Terapkan seluruh kustomisasi Bar & Jam secara real-time tanpa restart.
    pub fn apply_settings(&self, s: &Settings) {
        self.set_position(s.bar_position);
        let is_transparent = s.bar_style == BarStyle::Transparent;
        self.style.set(s.bar_style);
        motion::set_class(&self.bar_root, "bar-transparent", is_transparent);
        self.ears_area.set_visible(!is_transparent);
        if !is_transparent {
            self.ears_area.queue_draw();
        }
        self.popups.set_detached(is_transparent);
        self.workspaces.set_dot_mode(is_transparent);
        self.avatar.set_path(s.profile_avatar.as_deref());
        self.avatar.area.set_visible(!is_transparent);
        motion::set_class(&self.bar_root, "bar-compact", s.bar_compact);
        self.layout_mode.button.set_visible(s.bar_show_layout);
        self.capture_btn.set_visible(s.bar_show_capture);
        self.clock
            .apply_config(s.clock_show_date, s.clock_24h, s.clock_show_seconds);

        // Paksa re-layout & redraw seluruh elemen bar tanpa restart
        self.bar_root.queue_resize();
        self.bar_root.queue_draw();
        self.outer.queue_resize();
        self.window.queue_resize();
        self.sync_surface_metrics();

        let this = self.clone();
        glib::idle_add_local_once(move || {
            this.sync_surface_metrics();
            if this.style.get() == BarStyle::Frame {
                this.ears_area.queue_draw();
            }
            this.bar_root.queue_draw();
        });
    }

    fn ear_height(&self) -> i32 {
        match self.style.get() {
            BarStyle::Frame => BAR_EAR_RADIUS,
            BarStyle::Transparent => 0,
        }
    }

    /// Tinggi terukur strip bar inti (tidak termasuk strip telinga rounded keluar).
    pub fn bar_height(&self) -> i32 {
        let from_win = self.window.height() - self.ear_height();
        self.bar_root.height().max(from_win).max(30)
    }

    fn exclusive_zone_for(&self, bar_h: i32) -> i32 {
        match self.style.get() {
            BarStyle::Frame => bar_h.max(24),
            // Mode transparan tidak memiliki frame penuh: kurangi reserve space agar jendela tidak terlalu jauh dari bar
            BarStyle::Transparent => (bar_h - 8).max(22),
        }
    }

    fn sync_surface_metrics(&self) {
        let ear_h = self.ear_height();
        if let Some(surface) = self.window.surface() {
            let w = surface.width().max(self.window.width()).max(1);
            let h = surface.height().max(self.window.height()).max(26 + ear_h);
            let bar_h = (h - ear_h).max(self.bar_root.height()).max(26);
            self.window.set_exclusive_zone(self.exclusive_zone_for(bar_h));
            apply_bar_input_region(&surface, w, h, bar_h, self.position.get());
        } else {
            self.window
                .set_exclusive_zone(self.exclusive_zone_for(self.bar_height()));
        }
    }
}

pub fn build_bar<C, K, S>(
    app: &Application,
    initial: &Settings,
    on_toggle_control: C,
    on_open_capture: K,
    on_stop_recording: S,
) -> BarHandle
where
    C: Fn() + 'static,
    K: Fn() + 'static,
    S: Fn() + 'static,
{
    let initial_pos = initial.bar_position;
    // Wajib `resizable(true)` agar layer-shell (`Edge::Left` + `Edge::Right`)
    // mengikuti lebar penuh layar (mis. 1920px) dan tidak menyusut (shrink).
    let window = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .resizable(true)
        .build();

    window.init_layer_shell();
    window.set_namespace("dawnshell-bar");
    window.set_layer(Layer::Top);
    window.set_anchor(Edge::Left, true);
    window.set_anchor(Edge::Right, true);
    // Reserve space hanya setinggi strip bar inti (tanpa strip telinga rounded keluar)
    window.set_exclusive_zone(32);

    let position = Rc::new(Cell::new(initial_pos));
    let style = Rc::new(Cell::new(initial.bar_style));

    // CenterBox membagi bar menjadi 3 section sejati (left, center, right)
    // sehingga section tengah (Jam) selalu terkunci tepat di tengah layar.
    let root = CenterBox::builder()
        .hexpand(true)
        .css_classes(["bar-container"])
        .build();

    // Strip transparan di sisi dalam bar untuk menggambar rounded keluar (kiri & kanan)
    // dengan klik-tembus (click-through) agar area kerja di bawah/atas bar tetap bisa diklik.
    let ears_area = DrawingArea::builder()
        .height_request(BAR_EAR_RADIUS)
        .hexpand(true)
        .can_target(false)
        .build();

    let pos_draw = position.clone();
    let style_draw = style.clone();
    ears_area.set_draw_func(move |_, cr, width, height| {
        if style_draw.get() != BarStyle::Frame {
            let _ = cr.save();
            cr.set_operator(cairo::Operator::Clear);
            let _ = cr.paint();
            let _ = cr.restore();
            return;
        }
        draw_bar_ears(cr, width as f64, height as f64, pos_draw.get());
    });

    let weak_ears = ears_area.downgrade();
    theme::on_change(move || {
        if let Some(area) = weak_ears.upgrade() {
            area.queue_draw();
        }
    });

    let outer = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(0)
        .hexpand(true)
        .css_classes(["bar-outer"])
        .build();
    outer.append(&root);
    outer.append(&ears_area);

    apply_bar_edge(&window, &outer, &root, &ears_area, initial_pos);

    let popup_pos = match initial_pos {
        crate::settings::BarEdge::Top => BarPosition::Top,
        crate::settings::BarEdge::Bottom => BarPosition::Bottom,
    };

    // Koordinator kartu popup mandiri (Wi-Fi, Volume, Baterai, Kalender)
    let popups = PopupManager::new();

    let net_popup = Rc::new(NetworkPopup::new());
    let audio_popup = Rc::new(AudioPopup::new());
    let audio_orbital = Rc::new(AudioOrbital::new());
    let battery_popup = Rc::new(BatteryPopup::new());
    let battery_orbital = Rc::new(BatteryOrbital::new());
    let calendar_popup = Rc::new(CalendarPopup::new());
    let calendar_orbital = Rc::new(CalendarOrbital::new());
    let music_popup = Rc::new(MusicPopup::new());

    let save_orbital_pref = |field: &'static str, is_orbital: bool| {
        let mut s = Settings::load();
        match field {
            "audio" => s.orbital_audio = is_orbital,
            "calendar" => s.orbital_calendar = is_orbital,
            "battery" => s.orbital_battery = is_orbital,
            _ => {}
        }
        s.save();
    };

    // Wrapper Audio dengan toggle [Orbital | Klasik] + persistensi
    let audio_wrapper = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(8)
        .build();
    let audio_stack = gtk::Stack::new();
    audio_stack.add_named(&audio_orbital.content, Some("orbital"));
    audio_stack.add_named(&audio_popup.content, Some("classic"));
    audio_stack.set_visible_child_name(if initial.orbital_audio {
        "orbital"
    } else {
        "classic"
    });
    let audio_toggle_bar = {
        let ao_ref = audio_orbital.clone();
        let ac_ref = audio_popup.clone();
        build_view_toggle(&audio_stack, initial.orbital_audio, move |is_orbital| {
            save_orbital_pref("audio", is_orbital);
            if is_orbital {
                ao_ref.refresh();
            } else {
                ao_ref.on_close();
                ac_ref.refresh();
            }
        })
    };
    audio_wrapper.append(&audio_toggle_bar);
    audio_wrapper.append(&audio_stack);

    // Wrapper Baterai dengan toggle [Orbital | Klasik] + persistensi
    let battery_wrapper = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(8)
        .build();
    let battery_stack = gtk::Stack::new();
    battery_stack.add_named(&battery_orbital.content, Some("orbital"));
    battery_stack.add_named(&battery_popup.content, Some("classic"));
    battery_stack.set_visible_child_name(if initial.orbital_battery {
        "orbital"
    } else {
        "classic"
    });
    let battery_toggle_bar = {
        let bo_ref = battery_orbital.clone();
        let bc_ref = battery_popup.clone();
        build_view_toggle(&battery_stack, initial.orbital_battery, move |is_orbital| {
            save_orbital_pref("battery", is_orbital);
            if is_orbital {
                bo_ref.refresh();
            } else {
                bo_ref.on_close();
                bc_ref.refresh();
            }
        })
    };
    battery_wrapper.append(&battery_toggle_bar);
    battery_wrapper.append(&battery_stack);

    // Wrapper Kalender dengan toggle [Orbital | Klasik] + persistensi
    let calendar_wrapper = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(8)
        .build();
    let calendar_stack = gtk::Stack::new();
    calendar_stack.add_named(&calendar_orbital.content, Some("orbital"));
    calendar_stack.add_named(&calendar_popup.content, Some("classic"));
    calendar_stack.set_visible_child_name(if initial.orbital_calendar {
        "orbital"
    } else {
        "classic"
    });
    let calendar_toggle_bar = {
        let co_ref = calendar_orbital.clone();
        let cc_ref = calendar_popup.clone();
        build_view_toggle(&calendar_stack, initial.orbital_calendar, move |is_orbital| {
            save_orbital_pref("calendar", is_orbital);
            if is_orbital {
                co_ref.refresh();
            } else {
                co_ref.on_close();
                cc_ref.refresh();
            }
        })
    };
    calendar_wrapper.append(&calendar_toggle_bar);
    calendar_wrapper.append(&calendar_stack);

    popups.register(
        "wifi",
        PopupCard::new(app, popup_pos, 300, "popup-wifi", &net_popup.content),
    );
    popups.register(
        "audio",
        PopupCard::new(app, popup_pos, 396, "popup-audio", &audio_wrapper),
    );
    popups.register(
        "music",
        PopupCard::new(app, popup_pos, 520, "popup-music", &music_popup.content),
    );
    popups.register(
        "battery",
        PopupCard::new(app, popup_pos, 396, "popup-battery", &battery_wrapper),
    );
    popups.register(
        "calendar",
        PopupCard::new(app, popup_pos, 490, "popup-calendar", &calendar_wrapper),
    );

    // Section Kiri: Workspaces pill track + toggle layout Umbriel (gaya Serpantinum BarLayout)
    let left_section = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .valign(Align::Center)
        .css_classes(["bar-section", "bar-left"])
        .build();
    let ws_widget = WorkspacesWidget::new();
    let layout_widget = LayoutModeWidget::new();
    left_section.append(&ws_widget.container);
    left_section.append(&layout_widget.button);

    // Section Tengah: Jam & Tanggal (terkunci tepat di tengah layar)
    let center_section = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .valign(Align::Center)
        .css_classes(["bar-section", "bar-center"])
        .build();

    let popups_cal = popups.clone();
    let cal_click = calendar_popup.clone();
    let cal_orb_click = calendar_orbital.clone();
    let cal_stack_click = calendar_stack.clone();
    let root_cal = root.clone();
    let clock_widget = ClockWidget::new(move |btn| {
        let cal_refresh = cal_click.clone();
        let orb_refresh = cal_orb_click.clone();
        let st = cal_stack_click.clone();
        popups_cal.toggle_for("calendar", btn, &root_cal, move || {
            if st.visible_child_name().as_deref() == Some("orbital") {
                orb_refresh.refresh();
            } else {
                cal_refresh.refresh();
            }
        });
    });
    center_section.append(&clock_widget.button);

    // Section Kanan: Telemetry (Audio, Baterai, Wi-Fi) | Aksi (Capture, Control Center)
    let right_section = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(4)
        .valign(Align::Center)
        .css_classes(["bar-section", "bar-right"])
        .build();

    let popups_audio = popups.clone();
    let audio_click = audio_popup.clone();
    let audio_orb_click = audio_orbital.clone();
    let audio_stack_click = audio_stack.clone();
    let root_audio = root.clone();
    let audio_widget = AudioWidget::new(move |btn| {
        let audio_refresh = audio_click.clone();
        let orb_refresh = audio_orb_click.clone();
        let st = audio_stack_click.clone();
        popups_audio.toggle_for("audio", btn, &root_audio, move || {
            if st.visible_child_name().as_deref() == Some("orbital") {
                orb_refresh.refresh();
            } else {
                audio_refresh.refresh();
            }
        });
    });

    let music_btn = Button::builder()
        .child(
            &Image::builder()
                .icon_name("audio-x-generic-symbolic")
                .pixel_size(16)
                .build(),
        )
        .tooltip_text("Music Player, Equalizer & Lyrics")
        .css_classes(["audio-btn"])
        .build();
    {
        let popups_m = popups.clone();
        let m_click = music_popup.clone();
        let root_m = root.clone();
        music_btn.connect_clicked(move |btn| {
            let m_open = m_click.clone();
            popups_m.toggle_for("music", btn, &root_m, move || {
                m_open.on_open();
            });
        });
    }

    let popups_bat = popups.clone();
    let bat_click = battery_popup.clone();
    let bat_orb_click = battery_orbital.clone();
    let bat_stack_click = battery_stack.clone();
    let root_bat = root.clone();
    let battery_widget = BatteryWidget::new(move |btn| {
        let bat_refresh = bat_click.clone();
        let orb_refresh = bat_orb_click.clone();
        let st = bat_stack_click.clone();
        popups_bat.toggle_for("battery", btn, &root_bat, move || {
            if st.visible_child_name().as_deref() == Some("orbital") {
                orb_refresh.refresh();
            } else {
                bat_refresh.refresh();
            }
        });
    });

    let popups_wifi = popups.clone();
    let net_popup_click = net_popup.clone();
    let root_wifi = root.clone();
    let net_widget = NetworkWidget::new(move |btn| {
        let net_refresh = net_popup_click.clone();
        popups_wifi.toggle_for("wifi", btn, &root_wifi, move || {
            net_refresh.refresh();
        });
    });

    // Indikator status merekam layar di bar (tersembunyi saat idle; klik untuk berhenti)
    let rec_inner = Box::new(Orientation::Horizontal, 5);
    rec_inner.append(
        &Image::builder()
            .icon_name("media-record-symbolic")
            .pixel_size(13)
            .build(),
    );
    let rec_label = Label::new(Some("REC 00:00"));
    rec_inner.append(&rec_label);
    let rec_btn = Button::builder()
        .child(&rec_inner)
        .visible(false)
        .tooltip_text("Sedang merekam — klik untuk berhenti")
        .css_classes(["bar-rec-btn"])
        .build();
    rec_btn.connect_clicked(move |_| on_stop_recording());

    let capture_btn = Button::builder()
        .child(&icons::image(
            &["capture", "screenshot"],
            "camera-photo-symbolic",
            18,
        ))
        .tooltip_text("Screenshot & Rekam Layar (Print / Mod+Shift+S)")
        .css_classes(["capture-btn"])
        .build();
    let popups_cap = popups.clone();
    capture_btn.connect_clicked(move |_| {
        popups_cap.close_all();
        on_open_capture();
    });

    let popups_sys = popups.clone();
    let sys_toggle = Rc::new(on_toggle_control);
    let sys_cb = sys_toggle.clone();
    let sysmon_widget = SysmonWidget::new(move || {
        popups_sys.close_all();
        sys_cb();
    });

    let control_btn = Button::builder()
        .child(&icons::image(
            &["settings", "control", "gear"],
            "preferences-system",
            18,
        ))
        .tooltip_text("Control Center")
        .css_classes(["settings-btn"])
        .build();
    let popups_ctrl = popups.clone();
    control_btn.connect_clicked(move |_| {
        popups_ctrl.close_all();
        sys_toggle();
    });

    // Sinkronkan highlight tombol aktif di bar dengan kartu popup yang sedang terbuka
    let clock_btn_state = clock_widget.button.clone();
    let cal_orb_state = calendar_orbital.clone();
    let audio_btn_state = audio_widget.button.clone();
    let audio_orb_state = audio_orbital.clone();
    let music_btn_state = music_btn.clone();
    let music_state_ref = music_popup.clone();
    let bat_btn_state = battery_widget.button.clone();
    let bat_orb_state = battery_orbital.clone();
    let net_btn_state = net_widget.button.clone();
    popups.connect_state_changed(move |active_page| {
        let cal_open = active_page == Some("calendar");
        motion::set_class(&clock_btn_state, "popup-open", cal_open);
        if !cal_open {
            cal_orb_state.on_close();
        }
        let audio_open = active_page == Some("audio");
        motion::set_class(&audio_btn_state, "popup-open", audio_open);
        if !audio_open {
            audio_orb_state.on_close();
        }
        let music_open = active_page == Some("music");
        motion::set_class(&music_btn_state, "popup-open", music_open);
        if !music_open {
            music_state_ref.on_close();
        }
        let bat_open = active_page == Some("battery");
        motion::set_class(&bat_btn_state, "popup-open", bat_open);
        if !bat_open {
            bat_orb_state.on_close();
        }
        motion::set_class(&net_btn_state, "popup-open", active_page == Some("wifi"));
    });

    let right_sep = Box::builder()
        .width_request(1)
        .height_request(14)
        .valign(Align::Center)
        .css_classes(["bar-sep"])
        .build();

    let avatar = AvatarView::new(22, initial.profile_avatar.as_deref());
    avatar.area.set_valign(Align::Center);
    avatar.area.set_margin_start(4);

    right_section.append(&rec_btn);
    right_section.append(&sysmon_widget.button);
    right_section.append(&music_btn);
    right_section.append(&audio_widget.button);
    right_section.append(&battery_widget.button);
    right_section.append(&net_widget.button);
    right_section.append(&right_sep);
    right_section.append(&capture_btn);
    right_section.append(&control_btn);
    right_section.append(&avatar.area);

    root.set_start_widget(Some(&left_section));
    root.set_center_widget(Some(&center_section));
    root.set_end_widget(Some(&right_section));

    if motion::reduced_motion() {
        root.add_css_class("reduced-motion");
    }

    window.set_child(Some(&outer));

    let handle = BarHandle {
        window: window.clone(),
        outer,
        ears_area,
        workspaces: ws_widget,
        layout_mode: layout_widget,
        clock: clock_widget,
        capture_btn,
        music_btn,
        music_popup,
        avatar,
        popups,
        bar_root: root.clone(),
        position: position.clone(),
        style,
        rec_btn,
        rec_label,
        rec_active: Rc::new(Cell::new(false)),
        rec_started: Rc::new(Cell::new(None)),
    };
    handle.apply_settings(initial);

    // Sinkronkan `exclusive_zone` & `input_region` setiap pass layout agar strip telinga click-through
    let h_layout = handle.clone();
    window.connect_realize(move |win| {
        if let Some(surface) = win.surface() {
            let h = h_layout.clone();
            surface.connect_layout(move |surf, w, total_h| {
                let ear_h = h.ear_height();
                let bar_h = (total_h - ear_h)
                    .max(h.bar_root.height())
                    .max(26);
                h.window.set_exclusive_zone(h.exclusive_zone_for(bar_h));
                apply_bar_input_region(surf, w, total_h, bar_h, h.position.get());
            });
        }
    });

    window.present();

    let h_init = handle.clone();
    glib::idle_add_local_once(move || h_init.sync_surface_metrics());

    handle
}

fn apply_bar_edge(
    window: &ApplicationWindow,
    outer: &Box,
    bar_root: &CenterBox,
    ears_area: &DrawingArea,
    pos: BarEdge,
) {
    match pos {
        BarEdge::Top => {
            window.set_anchor(Edge::Bottom, false);
            window.set_anchor(Edge::Top, true);
            outer.reorder_child_after(ears_area, Some(bar_root));
        }
        BarEdge::Bottom => {
            window.set_anchor(Edge::Top, false);
            window.set_anchor(Edge::Bottom, true);
            outer.reorder_child_after(bar_root, Some(ears_area));
        }
    }
}

fn apply_bar_input_region(surface: &gdk::Surface, w: i32, total_h: i32, bar_h: i32, pos: BarEdge) {
    let rect = match pos {
        BarEdge::Top => cairo::RectangleInt::new(0, 0, w.max(1), bar_h.max(1)),
        BarEdge::Bottom => {
            cairo::RectangleInt::new(0, (total_h - bar_h).max(0), w.max(1), bar_h.max(1))
        }
    };
    let region = cairo::Region::create_rectangle(&rect);
    surface.set_input_region(&region);
}

/// Gambar sepasang sudut rounded keluar (concave ear) di tepi kiri & kanan bar
/// plus garis tepi tipis menyambung mulus mengikuti posisi bar (Atas atau Bawah).
fn draw_bar_ears(cr: &cairo::Context, w: f64, h: f64, pos: BarEdge) {
    let _ = cr.save();
    cr.set_operator(cairo::Operator::Clear);
    let _ = cr.paint();
    let _ = cr.restore();

    let r = h.min(BAR_EAR_RADIUS as f64).min(w * 0.25);
    if r < 2.0 || w < r * 2.0 + 4.0 {
        return;
    }

    let palette = theme::current_palette();
    let (br, bg, bb) = palette.bg_rgb();
    let (lr, lg, lb) = palette.border_rgb();

    cr.set_operator(cairo::Operator::Over);
    cr.set_source_rgb(br, bg, bb);

    match pos {
        BarEdge::Top => {
            // Telinga kiri bawah (melengkung keluar ke bawah di tepi kiri layar)
            cr.new_path();
            cr.move_to(0.0, 0.0);
            cr.line_to(r, 0.0);
            cr.arc_negative(r, r, r, -FRAC_PI_2, PI);
            cr.close_path();
            let _ = cr.fill();

            // Telinga kanan bawah (melengkung keluar ke bawah di tepi kanan layar)
            cr.new_path();
            cr.move_to(w, 0.0);
            cr.line_to(w, r);
            cr.arc_negative(w - r, r, r, 0.0, -FRAC_PI_2);
            cr.close_path();
            let _ = cr.fill();

            // Garis border tipis menyambung mulus melintasi kedua lengkungan & tepi bawah bar
            cr.new_path();
            cr.set_line_width(1.0);
            cr.set_source_rgb(lr, lg, lb);
            cr.arc(r, r, (r - 0.5).max(1.0), PI, 1.5 * PI);
            cr.line_to(w - r, 0.5);
            cr.arc(w - r, r, (r - 0.5).max(1.0), 1.5 * PI, 2.0 * PI);
            let _ = cr.stroke();
        }
        BarEdge::Bottom => {
            // Telinga kiri atas (melengkung keluar ke atas di tepi kiri layar)
            cr.new_path();
            cr.move_to(0.0, h);
            cr.line_to(r, h);
            cr.arc(r, h - r, r, FRAC_PI_2, PI);
            cr.close_path();
            let _ = cr.fill();

            // Telinga kanan atas (melengkung keluar ke atas di tepi kanan layar)
            cr.new_path();
            cr.move_to(w, h);
            cr.line_to(w, h - r);
            cr.arc(w - r, h - r, r, 0.0, FRAC_PI_2);
            cr.close_path();
            let _ = cr.fill();

            // Garis border tipis menyambung mulus melintasi kedua lengkungan & tepi atas bar
            cr.new_path();
            cr.set_line_width(1.0);
            cr.set_source_rgb(lr, lg, lb);
            cr.arc_negative(r, h - r, (r - 0.5).max(1.0), PI, FRAC_PI_2);
            cr.line_to(w - r, h - 0.5);
            cr.arc_negative(w - r, h - r, (r - 0.5).max(1.0), FRAC_PI_2, 0.0);
            let _ = cr.stroke();
        }
    }
}
