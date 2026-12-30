use crate::icons;
use crate::ipc::Workspace;
use crate::motion;
use crate::popup::{BarPosition, PopupCard, PopupManager};
use crate::settings::{BarEdge, BarStyle, Settings};
use crate::theme;
use crate::widgets::ai_agent::{AiPopup, AiWidget};
use crate::widgets::audio::AudioWidget;
use crate::widgets::cloud_popup::CloudPopup;
use crate::widgets::audio_popup::AudioPopup;
use crate::widgets::avatar::AvatarView;
use crate::widgets::battery::BatteryWidget;
use crate::widgets::battery_popup::BatteryPopup;
use crate::widgets::calendar_popup::CalendarPopup;
use crate::widgets::clock::ClockWidget;
use crate::widgets::control_center::ControlCenter;
use crate::widgets::layout_mode::LayoutModeWidget;
use crate::widgets::music_popup::MusicPopup;
use crate::widgets::network::NetworkWidget;
use crate::widgets::network_popup::NetworkPopup;
use crate::widgets::profile_popup::ProfilePopup;
use crate::widgets::radial_menu::{RadialAction, RadialMenu};
use crate::widgets::vpn::VpnWidget;
use crate::widgets::vpn_popup::VpnPopup;
use crate::widgets::zotero::{ZoteroPopup, ZoteroWidget};
use crate::widgets::workspaces::WorkspacesWidget;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, Button, CenterBox, DrawingArea,
    EventControllerMotion, Image, Label, Orientation,
};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use std::cell::Cell;
use std::f64::consts::{FRAC_PI_2, PI};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Radius sudut rounded keluar (concave ear) di tepi kiri & kanan bar (pas untuk layar laptop).
const BAR_EAR_RADIUS: i32 = 10;
/// Tebal strip pemicu hover (px) saat auto-hide aktif agar bar mudah dimunculkan kembali.
const AUTO_HIDE_PEEK_PX: i32 = 4;
/// Jeda sebelum bar auto-hide menyembunyikan diri setelah kursor keluar (ms).
const AUTO_HIDE_DELAY_MS: u64 = 450;
/// Margin atas/bawah & kiri/kanan untuk mode Floating Island dan Pill Islands.
const FLOATING_EDGE_MARGIN: i32 = 6;
const FLOATING_SIDE_MARGIN: i32 = 12;

#[derive(Clone)]
pub struct BarHandle {
    window: ApplicationWindow,
    outer: Box,
    ears_area: DrawingArea,
    workspaces: WorkspacesWidget,
    radial_menu: RadialMenu,
    layout_mode: LayoutModeWidget,
    clock: ClockWidget,
    capture_btn: Button,
    music_btn: Button,
    music_popup: Rc<MusicPopup>,
    zotero_btn: Button,
    warp_btn: Button,
    cloud_btn: Button,
    zotero_popup: Rc<ZoteroPopup>,
    audio_btn: Button,
    audio_popup: Rc<AudioPopup>,
    battery_btn: Button,
    battery_popup: Rc<BatteryPopup>,
    calendar_popup: Rc<CalendarPopup>,
    net_btn: Button,
    net_popup: Rc<NetworkPopup>,
    avatar: AvatarView,
    profile_popup: Rc<ProfilePopup>,
    profile_settings: Rc<std::cell::RefCell<Settings>>,
    popups: Rc<PopupManager>,
    bar_root: CenterBox,
    center_section: Box,
    macos_popup_layout: Rc<Cell<bool>>,
    app_menu: Box,
    app_menu_name: Label,
    right_section: Box,
    position: Rc<Cell<crate::settings::BarEdge>>,
    style: Rc<Cell<BarStyle>>,
    auto_hide: Rc<Cell<bool>>,
    reserve_space: Rc<Cell<bool>>,
    hidden: Rc<Cell<bool>>,
    pointer_inside: Rc<Cell<bool>>,
    popup_open: Rc<Cell<bool>>,
    hide_gen: Rc<Cell<u64>>,
    rec_btn: Button,
    rec_label: Label,
    rec_active: Rc<Cell<bool>>,
    rec_started: Rc<Cell<Option<Instant>>>,
}

impl BarHandle {
    pub fn update_active_app(&self, windows: &[crate::ipc::WindowInfo]) {
        let name = windows
            .iter()
            .find(|w| w.active)
            .map(|w| {
                let base = w.app_id.rsplit('.').next().unwrap_or(&w.app_id);
                let mut c = base.chars();
                match c.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    None => "DawnShell".to_string(),
                }
            })
            .unwrap_or_else(|| "DawnShell".to_string());
        self.app_menu_name.set_label(&name);
    }

    pub fn update_workspaces(&self, workspaces: &[Workspace]) {
        if let Some(active) = workspaces.iter().find(|w| w.focused) {
            self.layout_mode.set_layout(active.layout);
        }
        self.workspaces.update(workspaces);
    }

    pub fn set_reduced_motion(&self, reduced: bool) {
        motion::set_class(&self.bar_root, "reduced-motion", reduced);
        motion::set_class(&self.outer, "reduced-motion", reduced);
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
            self.style.get(),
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

    pub fn connect_popup_state<F>(&self, cb: F)
    where
        F: Fn(Option<&str>) + 'static,
    {
        self.popups.connect_state_changed(cb);
    }

    pub fn toggle_zotero(&self) {
        let z = self.zotero_popup.clone();
        self.popups
            .toggle_for("zotero", &self.zotero_btn, &self.bar_root, move || {
                z.refresh();
            });
    }

    pub fn toggle_music(&self) {
        self.radial_menu.close();
        let m = self.music_popup.clone();
        self.popups
            .toggle_for("music", &self.music_btn, &self.bar_root, move || {
                m.on_open();
            });
    }

    pub fn toggle_profile(&self) {
        self.radial_menu.close();
        let p = self.profile_popup.clone();
        self.popups
            .toggle_for("profile", &self.avatar.area, &self.bar_root, move || {
                p.refresh();
            });
    }

    pub fn toggle_calendar(&self) {
        self.radial_menu.close();
        let cal = self.calendar_popup.clone();
        self.popups
            .toggle_for("calendar", &self.clock.button, &self.bar_root, move || {
                cal.refresh();
            });
    }

    pub fn toggle_audio(&self) {
        self.radial_menu.close();
        let aud = self.audio_popup.clone();
        self.popups
            .toggle_for("audio", &self.audio_btn, &self.bar_root, move || {
                aud.refresh();
            });
    }

    pub fn toggle_battery(&self) {
        self.radial_menu.close();
        let bat = self.battery_popup.clone();
        self.popups
            .toggle_for("battery", &self.battery_btn, &self.bar_root, move || {
                bat.refresh();
            });
    }

    pub fn toggle_wifi(&self) {
        self.radial_menu.close();
        let net = self.net_popup.clone();
        self.popups
            .toggle_for("wifi", &self.net_btn, &self.bar_root, move || {
                net.refresh();
            });
    }

    pub fn toggle_radial(&self) {
        self.popups.close_all();
        self.radial_menu.toggle_from(&self.bar_root);
    }

    pub fn close_radial(&self) {
        self.radial_menu.close();
    }

    /// Terapkan seluruh kustomisasi Bar & Jam secara real-time tanpa restart.
    pub fn apply_settings(&self, s: &Settings) {
        self.zotero_btn.set_visible(s.zotero_show_in_bar);
        self.warp_btn.set_visible(s.warp_enabled);
        self.cloud_btn.set_visible(s.cloud_enabled);
        self.style.set(s.bar_style);
        self.set_position(s.bar_position);
        apply_bar_edge(
            &self.window,
            &self.outer,
            &self.bar_root,
            &self.ears_area,
            s.bar_position,
            s.bar_style,
        );

        let is_frame = s.bar_style == BarStyle::Frame;
        let is_transparent = s.bar_style == BarStyle::Transparent;
        let is_detached = s.bar_style.is_detached();

        motion::set_class(&self.bar_root, "bar-transparent", is_transparent);
        // Bar macOS: jam di kanan berkelompok dengan ikon status,
        // tengah kosong. Frame: jam kembali terkunci di tengah.
        {
            let clock_btn = &self.clock.button;
            let target = if is_transparent {
                &self.right_section
            } else {
                &self.center_section
            };
            let already = clock_btn
                .parent()
                .map(|p| p == target.clone().upcast::<gtk::Widget>())
                .unwrap_or(false);
            if !already {
                if let Some(parent) = clock_btn.parent() {
                    if let Ok(parent_box) = parent.downcast::<Box>() {
                        parent_box.remove(clock_btn);
                    }
                }
                target.append(clock_btn);
            }
        }
        motion::set_class(&self.outer, "bar-edge-top", s.bar_position == BarEdge::Top);
        motion::set_class(&self.outer, "bar-edge-bottom", s.bar_position == BarEdge::Bottom);

        self.ears_area.set_visible(is_frame);
        if is_frame {
            self.ears_area.queue_draw();
        }
        self.popups.set_detached(is_detached);
        self.popups.set_macos(is_transparent);
        // Popup macOS: judul tab bawah pindah ke atas (bottom-tab hanya
        // untuk Frame attached). Hanya reorder saat mode berubah.
        if self.macos_popup_layout.replace(is_transparent) != is_transparent {
            for content in [
                &self.net_popup.content,
                &self.battery_popup.content,
                &self.audio_popup.content,
            ] {
                if is_transparent {
                    if let Some(last) = content.last_child() {
                        content.reorder_child_after(&last, None::<&gtk::Widget>);
                    }
                } else if let (Some(first), Some(last)) =
                    (content.first_child(), content.last_child())
                {
                    if first != last {
                        content.reorder_child_after(&first, Some(&last));
                    }
                }
            }
        }
        self.workspaces.set_dot_mode(is_transparent);
        self.app_menu.set_visible(is_transparent);
        self.workspaces.container.set_visible(!is_transparent);
        self.avatar.set_path(s.profile_avatar.as_deref());
        *self.profile_settings.borrow_mut() = s.clone();
        self.avatar.area.set_visible(!is_transparent);
        // Responsif terhadap display scale: lebar logis menyusut saat scale
        // dibesarkan, jadi bar otomatis compact agar ikon tidak keluar batas.
        let logical_w = {
            let display = gtk::prelude::WidgetExt::display(&self.window);
            let monitors = display.monitors();
            let mut w = 1920;
            for i in 0..monitors.n_items() {
                if let Some(obj) = monitors.item(i) {
                    if let Ok(m) = obj.downcast::<gtk::gdk::Monitor>() {
                        w = w.max(m.geometry().width());
                    }
                }
            }
            w
        };
        motion::set_class(
            &self.bar_root,
            "bar-compact",
            s.bar_compact || logical_w < 1250,
        );
        motion::set_class(&self.bar_root, "bar-narrow", logical_w < 980);
        self.layout_mode.button.set_visible(s.bar_show_layout && !is_transparent);
        self.capture_btn.set_visible(s.bar_show_capture);
        self.clock
            .apply_config(s.clock_show_date, s.clock_24h, s.clock_show_seconds, s.clock_bar_analog, s.clock_animations);

        self.reserve_space.set(s.bar_reserve_space);
        self.set_auto_hide(s.bar_auto_hide);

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

    pub fn set_auto_hide(&self, enabled: bool) {
        self.auto_hide.set(enabled);
        motion::set_class(&self.outer, "bar-auto-hide", enabled);
        // Batalkan timer hide yang tertunda setiap kali toggle berubah
        self.hide_gen.set(self.hide_gen.get().wrapping_add(1));

        if !enabled {
            self.set_hidden(false);
        } else if !self.pointer_inside.get() && !self.popup_open.get() {
            self.set_hidden(true);
        } else {
            self.set_hidden(false);
        }
        self.sync_surface_metrics();
    }

    fn set_hidden(&self, hidden: bool) {
        if self.hidden.replace(hidden) == hidden {
            return;
        }
        motion::set_class(&self.outer, "bar-hidden", hidden);
        self.ears_area
            .set_visible(self.style.get() == BarStyle::Frame && !hidden);
        self.sync_surface_metrics();
    }

    fn schedule_auto_hide(&self) {
        if !self.auto_hide.get() || self.pointer_inside.get() || self.popup_open.get() {
            return;
        }
        let gen = self.hide_gen.get().wrapping_add(1);
        self.hide_gen.set(gen);
        let this = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(AUTO_HIDE_DELAY_MS), move || {
            if this.hide_gen.get() != gen {
                return;
            }
            if this.auto_hide.get() && !this.pointer_inside.get() && !this.popup_open.get() {
                this.set_hidden(true);
            }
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
        if !self.reserve_space.get() || self.auto_hide.get() {
            return 0;
        }
        match self.style.get() {
            BarStyle::Frame => (bar_h - 4).max(22),
            // Mode transparan tidak memiliki frame penuh: reserve tipis agar jendela dekat ke bar
            BarStyle::Transparent => (bar_h - 10).max(20),
            // Mode floating island & pill: jangan double-count margin layer-shell
        }
    }

    fn sync_surface_metrics(&self) {
        let ear_h = self.ear_height();
        let (bar_h, eff_excl) = if let Some(surface) = self.window.surface() {
            let w = surface.width().max(self.window.width()).max(1);
            let h = surface.height().max(self.window.height()).max(26 + ear_h);
            let bh = (h - ear_h).max(self.bar_root.height()).max(26);
            let excl = self.exclusive_zone_for(bh);
            self.window.set_exclusive_zone(excl);
            apply_bar_input_region(
                &surface,
                w,
                h,
                bh,
                self.position.get(),
                self.auto_hide.get() && self.hidden.get(),
            );
            (bh, excl)
        } else {
            let bh = self.bar_height();
            let excl = self.exclusive_zone_for(bh);
            self.window.set_exclusive_zone(excl);
            (bh, excl)
        };
        // Pastikan kartu popup tidak pernah memotong ikon widget bar saat reserve_space < bar_h
        // atau pada mode Floating Island / Pill / Auto-Hide.
        let extra_margin = match self.style.get() {
            BarStyle::Frame | BarStyle::Transparent => (bar_h - eff_excl).max(0),
        };
        self.popups.set_edge_clearance(extra_margin);
        self.radial_menu
            .set_bar_geometry(self.position.get(), self.style.get(), extra_margin);
    }
}

pub fn build_bar<C, K, S, R>(
    app: &Application,
    initial: &Settings,
    control_center: ControlCenter,
    on_before_control: C,
    on_open_capture: K,
    on_stop_recording: S,
    on_radial_action: R,
) -> BarHandle
where
    C: Fn() + 'static,
    K: Fn() + 'static,
    S: Fn() + 'static,
    R: Fn(RadialAction) + 'static,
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
    let auto_hide = Rc::new(Cell::new(initial.bar_auto_hide));
    let reserve_space = Rc::new(Cell::new(initial.bar_reserve_space));
    let hidden = Rc::new(Cell::new(false));
    let pointer_inside = Rc::new(Cell::new(false));
    let popup_open = Rc::new(Cell::new(false));
    let hide_gen = Rc::new(Cell::new(0u64));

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

    apply_bar_edge(&window, &outer, &root, &ears_area, initial_pos, initial.bar_style);

    let popup_pos = match initial_pos {
        crate::settings::BarEdge::Top => BarPosition::Top,
        crate::settings::BarEdge::Bottom => BarPosition::Bottom,
    };

    // Koordinator kartu popup mandiri (Wi-Fi, Volume, Baterai, Kalender)
    let popups = PopupManager::new();

    let net_popup = Rc::new(NetworkPopup::new());
    let audio_popup = Rc::new(AudioPopup::new());
    let battery_popup = Rc::new(BatteryPopup::new());
    let calendar_popup = Rc::new(CalendarPopup::new());
    let music_popup = Rc::new(MusicPopup::new());
    let vpn_popup = Rc::new(VpnPopup::new());
    let ai_popup = Rc::new(AiPopup::new());
    let zotero_popup = Rc::new(ZoteroPopup::new());
    let profile_settings = Rc::new(std::cell::RefCell::new(initial.clone()));
    let profile_popup = Rc::new(ProfilePopup::new(profile_settings.clone()));
    let cloud_popup = Rc::new(CloudPopup::new());

    // Stack Audio
    let audio_stack = gtk::Stack::new();
    audio_stack.set_interpolate_size(true);
    audio_stack.set_hhomogeneous(false);
    audio_stack.set_vhomogeneous(false);
    audio_stack.add_named(&audio_popup.content, Some("classic"));
    audio_stack.set_visible_child_name("classic");

    // Stack Baterai
    let battery_stack = gtk::Stack::new();
    battery_stack.set_interpolate_size(true);
    battery_stack.set_hhomogeneous(false);
    battery_stack.set_vhomogeneous(false);
    battery_stack.add_named(&battery_popup.content, Some("classic"));
    battery_stack.set_visible_child_name("classic");

    // Stack Kalender
    let calendar_stack = gtk::Stack::new();
    calendar_stack.set_interpolate_size(true);
    // Non-homogeneous: mode yang tidak aktif tidak ikut diukur/dialokasikan,
    // jadi membuka popup tidak membayar layout dua mode sekaligus.
    calendar_stack.set_hhomogeneous(false);
    calendar_stack.set_vhomogeneous(false);
    calendar_stack.add_named(&calendar_popup.content, Some("classic"));
    calendar_stack.set_visible_child_name("classic");

    // Stack Wi-Fi & Bluetooth
    let net_stack = gtk::Stack::new();
    net_stack.set_interpolate_size(true);
    net_stack.set_hhomogeneous(false);
    net_stack.set_vhomogeneous(false);
    net_stack.add_named(&net_popup.content, Some("classic"));
    net_stack.set_visible_child_name("classic");

    popups.register(
        "wifi",
        PopupCard::new(app, popup_pos, 337, "popup-wifi", &net_stack),
    );
    popups.register(
        "audio",
        PopupCard::new(app, popup_pos, 380, "popup-audio", &audio_stack),
    );
    popups.register(
        "music",
        PopupCard::new(app, popup_pos, 600, "popup-music", &music_popup.content),
    );
    popups.register(
        "battery",
        PopupCard::new(app, popup_pos, 286, "popup-battery", &battery_stack),
    );
    popups.register(
        "ai",
        PopupCard::new(app, popup_pos, 310, "popup-ai", &ai_popup.content),
    );
    popups.register(
        "vpn",
        PopupCard::new(app, popup_pos, 290, "popup-vpn", &vpn_popup.content),
    );
    popups.register(
        "zotero",
        PopupCard::new(app, popup_pos, 330, "popup-zotero", &zotero_popup.content),
    );
    popups.register(
        "profile",
        PopupCard::new(app, popup_pos, 396, "popup-profile", &profile_popup.content),
    );
    popups.register(
        "cloud",
        PopupCard::new(app, popup_pos, 290, "popup-cloud", &cloud_popup.content),
    );
    popups.register(
        "calendar",
        PopupCard::new(app, popup_pos, 560, "popup-calendar", &calendar_stack),
    );
    popups.register(
        "control",
        PopupCard::new(
            app,
            popup_pos,
            396,
            "popup-control",
            &control_center.embed_in_popup(),
        ),
    );

    // Section Kiri: Workspaces pill track + Menu Radial Iris ala Hakuspace + toggle layout Umbriel
    let left_section = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .halign(Align::Start)
        .valign(Align::Center)
        .hexpand(false)
        .css_classes(["bar-section", "bar-left"])
        .build();
    let ws_widget = WorkspacesWidget::new();
    ws_widget.container.set_halign(Align::Start);
    ws_widget.container.set_hexpand(false);
    let radial_menu = RadialMenu::new(app, initial_pos, initial.bar_style, on_radial_action);
    {
        let rm_click = radial_menu.clone();
        let popups_rm = popups.clone();
        let root_rm = root.clone();
        radial_menu.trigger.connect_clicked(move |_| {
            popups_rm.close_all();
            rm_click.toggle_from(&root_rm);
        });
    }
    {
        let rm_close = radial_menu.clone();
        popups.connect_state_changed(move |active| {
            if active.is_some() {
                rm_close.close();
            }
        });
    }
    let layout_widget = LayoutModeWidget::new();
    // Menu aplikasi ala macOS: nama aplikasi aktif + File/Edit/View/Window/Help
    let app_menu = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(14)
        .valign(Align::Center)
        .css_classes(["macos-app-menu"])
        .build();
    let app_menu_name = Label::builder()
        .label("DawnShell")
        .css_classes(["macos-app-name"])
        .build();
    app_menu.append(&app_menu_name);
    for item in ["File", "Edit", "View", "Window", "Help"] {
        let btn = Button::builder()
            .label(item)
            .css_classes(["macos-menu-item", "macos-menu-btn"])
            .build();
        if item == "File" {
            // File membuka file manager default perangkat (mime inode/directory,
            // di laptop Bagus: Neo), bukan aplikasi yang sedang aktif.
            btn.connect_clicked(|_| {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/".to_string());
                let _ = std::process::Command::new("xdg-open")
                    .arg(home)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
            });
        }
        app_menu.append(&btn);
    }
    left_section.append(&radial_menu.trigger);
    left_section.append(&app_menu);
    left_section.append(&ws_widget.container);
    left_section.append(&layout_widget.button);
    // Section Tengah: Jam & Tanggal (terkunci tepat di tengah layar)
    let center_section = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .halign(Align::Center)
        .valign(Align::Center)
        .hexpand(false)
        .css_classes(["bar-section", "bar-center"])
        .build();

    let popups_cal = popups.clone();
    let cal_click = calendar_popup.clone();
    let root_cal = root.clone();
    let clock_widget = ClockWidget::new(move |btn| {
        let cal_refresh = cal_click.clone();
        popups_cal.toggle_for("calendar", btn, &root_cal, move || {
            cal_refresh.refresh();
        });
    });
    let island_lbl = Label::builder()
        .label("●")
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(28)
        .css_classes(["dynamic-island-label"])
        .build();
    let island = Box::builder()
        .orientation(Orientation::Horizontal)
        .halign(Align::Center)
        .valign(Align::Center)
        .css_classes(["dynamic-island"])
        .build();
    island.append(&island_lbl);
    center_section.append(&clock_widget.button);

    // Section Kanan: Telemetry (Audio, Baterai, Wi-Fi) | Aksi (Capture, Control Center)
    let right_section = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(4)
        .halign(Align::End)
        .valign(Align::Center)
        .hexpand(false)
        .css_classes(["bar-section", "bar-right"])
        .build();

    let popups_audio = popups.clone();
    let audio_click = audio_popup.clone();
    let root_audio = root.clone();
    let audio_widget = AudioWidget::new(move |btn| {
        let audio_refresh = audio_click.clone();
        popups_audio.toggle_for("audio", btn, &root_audio, move || {
            audio_refresh.refresh();
        });
    });

    let music_icon = Image::builder()
        .icon_name("audio-x-generic-symbolic")
        .pixel_size(16)
        .build();
    let music_lbl = Label::builder()
        .label("")
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(24)
        .visible(false)
        .css_classes(["now-playing"])
        .build();
    let music_inner = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .build();
    music_inner.append(&music_icon);
    music_inner.append(&music_lbl);
    let music_btn = Button::builder()
        .child(&music_inner)
        .tooltip_text("Music Player, Equalizer & Lyrics")
        .css_classes(["audio-btn"])
        .build();
    {
        // Widget Media berubah jadi Now Playing saat musik berputar
        let (tx, rx) = std::sync::mpsc::channel::<crate::widgets::music_popup::TrackInfo>();
        std::thread::spawn(move || loop {
            let info = crate::widgets::music_popup::fetch_mpris_track();
            if tx.send(info).is_err() { break; }
            std::thread::sleep(Duration::from_secs(2));
        });
        let lbl = music_lbl.clone();
        let btn = music_btn.clone();
        let island_lbl2 = island_lbl.clone();
        let island2 = island.clone();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            let mut latest = None;
            while let Ok(info) = rx.try_recv() { latest = Some(info); }
            if let Some(info) = latest {
                let playing = info.playing && !info.title.is_empty();
                lbl.set_visible(false); // Now Playing pindah ke Dynamic Island
                if playing {
                    let text = if info.artist.is_empty() {
                        info.title.clone()
                    } else {
                        format!("{} · {}", info.title, info.artist)
                    };
                    if lbl.text().as_str() != text { lbl.set_label(&text); }
                }
                crate::motion::set_class(&btn, "now-playing-pill", playing);
                if playing {
                    let text = if info.artist.is_empty() {
                        info.title.clone()
                    } else {
                        format!("{} · {}", info.title, info.artist)
                    };
                    island_lbl2.set_label(&text);
                    island2.add_css_class("expanded");
                } else {
                    island_lbl2.set_label("●");
                    island2.remove_css_class("expanded");
                }
            }
            glib::ControlFlow::Continue
        });
    }
    {
        // Pre-warm: hover tombol Media memulai fetch track sebelum klik
        let m_hover = music_popup.clone();
        let hover_ctrl = EventControllerMotion::new();
        hover_ctrl.connect_enter(move |_, _, _| {
            m_hover.prewarm();
        });
        music_btn.add_controller(hover_ctrl);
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
    let root_bat = root.clone();
    let battery_widget = BatteryWidget::new(move |btn| {
        let bat_refresh = bat_click.clone();
        popups_bat.toggle_for("battery", btn, &root_bat, move || {
            bat_refresh.refresh();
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

    let popups_ai = popups.clone();
    let ai_click = ai_popup.clone();
    let root_ai = root.clone();
    let ai_widget = AiWidget::new(move |btn| {
        let ai_refresh = ai_click.clone();
        popups_ai.toggle_for("ai", btn, &root_ai, move || {
            ai_refresh.refresh();
        });
    });

    let popups_vpn = popups.clone();
    let vpn_click = vpn_popup.clone();
    let root_vpn = root.clone();
    let vpn_widget = VpnWidget::new(move |btn| {
        let vpn_refresh = vpn_click.clone();
        popups_vpn.toggle_for("vpn", btn, &root_vpn, move || {
            vpn_refresh.refresh();
        });
    });

    let popups_zot = popups.clone();
    let zot_click = zotero_popup.clone();
    let root_zot = root.clone();
    let zotero_widget = ZoteroWidget::new(move |btn| {
        let zot_refresh = zot_click.clone();
        popups_zot.toggle_for("zotero", btn, &root_zot, move || {
            zot_refresh.refresh();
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

    let pre_ctrl: Rc<std::boxed::Box<dyn Fn()>> = Rc::new(std::boxed::Box::new(on_before_control));

    let control_btn = Button::builder()
        .child(&icons::image(
            &["settings", "control", "gear"],
            "preferences-system",
            18,
        ))
        .tooltip_text("Control Center")
        .css_classes(["settings-btn"])
        .build();
    {
        let popups_ctrl = popups.clone();
        let root_ctrl = root.clone();
        let cc_open = control_center.clone();
        let pre_open = pre_ctrl.clone();
        control_btn.connect_clicked(move |btn| {
            // Ikon gear berputar sekali setiap klik (hormati reduced-motion).
            if !motion::reduced_motion() {
                btn.remove_css_class("gear-spin");
                let b = btn.clone();
                glib::idle_add_local_once(move || {
                    b.add_css_class("gear-spin");
                    let b2 = b.clone();
                    glib::timeout_add_local_once(std::time::Duration::from_millis(700), move || {
                        b2.remove_css_class("gear-spin");
                    });
                });
            }
            let cc_c = cc_open.clone();
            let pre_c = pre_open.clone();
            popups_ctrl.toggle_for("control", btn, &root_ctrl, move || {
                pre_c();
                cc_c.prepare_for_popup("controls");
            });
        });
    }

    // Hook agar tombol tutup / `dawnshell-ctl control` juga menutup & me-morph melalui host yang sama
    {
        let popups_close = popups.clone();
        let popups_tog = popups.clone();
        let btn_tog = control_btn.clone();
        let root_tog = root.clone();
        let cc_tog = control_center.clone();
        let pre_tog = pre_ctrl.clone();
        control_center.set_popup_hooks(
            move || popups_close.close_all(),
            move || {
                let cc_c = cc_tog.clone();
                let pre_c = pre_tog.clone();
                popups_tog.toggle_for("control", &btn_tog, &root_tog, move || {
                    pre_c();
                    cc_c.prepare_for_popup("controls");
                });
            },
        );
    }

    // Sinkronkan highlight tombol aktif di bar dengan kartu popup yang sedang terbuka
    let ctrl_btn_state = control_btn.clone();
    let cc_state_ref = control_center.clone();
    let clock_btn_state = clock_widget.button.clone();
    let audio_btn_state = audio_widget.button.clone();
    let music_btn_state = music_btn.clone();
    let music_state_ref = music_popup.clone();
    let bat_btn_state = battery_widget.button.clone();
    let net_btn_state = net_widget.button.clone();
    let vpn_btn_state = vpn_widget.button.clone();
    let zot_btn_state = zotero_widget.button.clone();
    let popup_open_flag = popup_open.clone();
    let auto_hide_popup = auto_hide.clone();
    let hidden_popup = hidden.clone();
    let outer_popup = outer.clone();
    let ears_popup = ears_area.clone();
    let style_popup = style.clone();
    let ptr_popup = pointer_inside.clone();
    let hide_gen_popup = hide_gen.clone();
    let win_popup = window.clone();
    let root_popup = root.clone();
    let pos_popup = position.clone();
    popups.connect_state_changed(move |active_page| {
        let any_open = active_page.is_some();
        popup_open_flag.set(any_open);
        if any_open {
            hide_gen_popup.set(hide_gen_popup.get().wrapping_add(1));
            if hidden_popup.replace(false) {
                motion::set_class(&outer_popup, "bar-hidden", false);
                ears_popup.set_visible(style_popup.get() == BarStyle::Frame);
                if let Some(surface) = win_popup.surface() {
                    let ear_h = if style_popup.get() == BarStyle::Frame {
                        BAR_EAR_RADIUS
                    } else {
                        0
                    };
                    let w = surface.width().max(win_popup.width()).max(1);
                    let h = surface.height().max(win_popup.height()).max(26 + ear_h);
                    let bar_h = (h - ear_h).max(root_popup.height()).max(26);
                    apply_bar_input_region(&surface, w, h, bar_h, pos_popup.get(), false);
                }
            }
        } else if auto_hide_popup.get() && !ptr_popup.get() {
            let gen = hide_gen_popup.get().wrapping_add(1);
            hide_gen_popup.set(gen);
            let gen_chk = hide_gen_popup.clone();
            let ah = auto_hide_popup.clone();
            let ptr = ptr_popup.clone();
            let po = popup_open_flag.clone();
            let hid = hidden_popup.clone();
            let out = outer_popup.clone();
            let ears = ears_popup.clone();
            let win = win_popup.clone();
            let rt = root_popup.clone();
            let ps = pos_popup.clone();
            let st = style_popup.clone();
            glib::timeout_add_local_once(Duration::from_millis(AUTO_HIDE_DELAY_MS), move || {
                if gen_chk.get() != gen || !ah.get() || ptr.get() || po.get() {
                    return;
                }
                if !hid.replace(true) {
                    motion::set_class(&out, "bar-hidden", true);
                    ears.set_visible(false);
                    if let Some(surface) = win.surface() {
                        let ear_h = if st.get() == BarStyle::Frame {
                            BAR_EAR_RADIUS
                        } else {
                            0
                        };
                        let w = surface.width().max(win.width()).max(1);
                        let h = surface.height().max(win.height()).max(26 + ear_h);
                        let bar_h = (h - ear_h).max(rt.height()).max(26);
                        apply_bar_input_region(&surface, w, h, bar_h, ps.get(), true);
                    }
                }
            });
        }

        let cal_open = active_page == Some("calendar");
        motion::set_class(&clock_btn_state, "popup-open", cal_open);
        let audio_open = active_page == Some("audio");
        motion::set_class(&audio_btn_state, "popup-open", audio_open);
        let music_open = active_page == Some("music");
        motion::set_class(&music_btn_state, "popup-open", music_open);
        if !music_open {
            music_state_ref.on_close();
        }
        let bat_open = active_page == Some("battery");
        motion::set_class(&bat_btn_state, "popup-open", bat_open);
        let wifi_open = active_page == Some("wifi");
        motion::set_class(&net_btn_state, "popup-open", wifi_open);
        let vpn_open = active_page == Some("vpn");
        motion::set_class(&vpn_btn_state, "popup-open", vpn_open);
        let zot_open = active_page == Some("zotero");
        motion::set_class(&zot_btn_state, "popup-open", zot_open);
        let ctrl_open = active_page == Some("control");
        motion::set_class(&ctrl_btn_state, "popup-open", ctrl_open);
        if !ctrl_open {
            cc_state_ref.on_popup_closed();
        }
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
    avatar.area.set_cursor_from_name(Some("pointer"));
    avatar.area.set_tooltip_text(Some("Control Center"));
    {
        let popups_p = popups.clone();
        let profile_click = profile_popup.clone();
        let cc_avatar = control_center.clone();
        let pre_avatar = pre_ctrl.clone();
        let root_p = root.clone();
        let area = avatar.area.clone();
        let click = gtk::GestureClick::builder().button(1).build();
        click.connect_released(move |_, _, _, _| {
            let refresh = profile_click.clone();
            let _ = &refresh;
            let cc_c = cc_avatar.clone();
            let pre_c = pre_avatar.clone();
            popups_p.toggle_for("control", &area, &root_p, move || {
                pre_c();
                cc_c.prepare_for_popup("controls");
            });
        });
        avatar.area.add_controller(click);
    }

    let cloud_btn = Button::builder()
        .child(&icons::image(&["cloud", "backup"], "folder-remote-symbolic", 16))
        .tooltip_text("Backup Google Drive")
        .css_classes(["settings-btn"])
        .build();
    {
        let popups_cloud = popups.clone();
        let cloud_ref = cloud_popup.clone();
        let root_cloud = root.clone();
        cloud_btn.connect_clicked(move |btn| {
            let c = cloud_ref.clone();
            popups_cloud.toggle_for("cloud", btn, &root_cloud, move || c.refresh());
        });
    }
    right_section.append(&rec_btn);
    right_section.append(&music_btn);
    right_section.append(&audio_widget.button);
    right_section.append(&battery_widget.button);
    right_section.append(&net_widget.button);
    ai_widget.button.set_visible(false); // AI dinonaktifkan (laptop panas)
    right_section.append(&cloud_btn);
    right_section.append(&vpn_widget.button);
    right_section.append(&zotero_widget.button);
    right_section.append(&right_sep);
    right_section.append(&capture_btn);
    let gear_btn = Button::builder()
        .child(&Image::builder().icon_name("emblem-system-symbolic").pixel_size(16).build())
        .tooltip_text("Settings")
        .css_classes(["settings-btn"])
        .build();
    gear_btn.connect_clicked(move |_| {
        let _ = std::process::Command::new("/home/bagus/dawnshell/target/release/dawnshell")
            .arg("settings")
            .spawn();
    });
    right_section.append(&gear_btn);
    control_btn.set_visible(false);
    right_section.append(&control_btn);
    right_section.append(&avatar.area);

    // Menu Dynamic Island di dalam island sendiri: hover membesar,
    // klik menu menampilkan info di label island (bukan popup lain)
    {
        let island_h = island.clone();
        let hover = EventControllerMotion::new();
        hover.connect_enter(move |_, _, _| {
            island_h.add_css_class("expanded");
        });
        let island_h2 = island.clone();
        hover.connect_leave(move |_| {
            island_h2.remove_css_class("expanded");
        });
        island.add_controller(hover);
    }
    for (icon, text) in [
        ("x-office-calendar-symbolic", "Calendar"),
        ("utilities-system-monitor-symbolic", "Monitor"),
        ("audio-x-generic-symbolic", "Music"),
        ("avatar-default-symbolic", "Profile"),
    ] {
        let b = Button::builder()
            .child(&Image::builder().icon_name(icon).pixel_size(13).build())
            .can_focus(false)
            .css_classes(["dynamic-island-btn"])
            .build();
        let lbl = island_lbl.clone();
        b.connect_clicked(move |_| {
            if text == "Calendar" {
                let now = glib::DateTime::now_local().unwrap();
                lbl.set_label(&now.format("%A, %d %B %Y").unwrap());
            } else {
                lbl.set_label(text);
            }
        });
        island.append(&b);
    }

    // Dynamic Island modular (src/island): layer Overlay terpisah
    let island_window = crate::island::window::build(app);
    let _ = &island_window;
    let _ = &island;

    root.set_start_widget(Some(&left_section));
    root.set_center_widget(Some(&center_section));
    root.set_end_widget(Some(&right_section));

    if motion::reduced_motion() {
        root.add_css_class("reduced-motion");
        outer.add_css_class("reduced-motion");
    }

    window.set_child(Some(&outer));

    let handle = BarHandle {
        window: window.clone(),
        outer: outer.clone(),
        ears_area,
        workspaces: ws_widget,
        radial_menu,
        layout_mode: layout_widget,
        clock: clock_widget,
        capture_btn,
        music_btn,
        music_popup,
        zotero_btn: zotero_widget.button.clone(),
        warp_btn: vpn_widget.button.clone(),
        cloud_btn: cloud_btn.clone(),
        zotero_popup,
        audio_btn: audio_widget.button.clone(),
        audio_popup,
        battery_btn: battery_widget.button.clone(),
        battery_popup,
        calendar_popup,
        net_btn: net_widget.button.clone(),
        net_popup,
        avatar,
        profile_popup,
        profile_settings,
        popups,
        bar_root: root.clone(),
        center_section: center_section.clone(),
        macos_popup_layout: Rc::new(Cell::new(false)),
        app_menu,
        app_menu_name,
        right_section: right_section.clone(),
        position: position.clone(),
        style,
        auto_hide,
        reserve_space,
        hidden,
        pointer_inside,
        popup_open,
        hide_gen,
        rec_btn,
        rec_label,
        rec_active: Rc::new(Cell::new(false)),
        rec_started: Rc::new(Cell::new(None)),
    };

    // Hover controller untuk auto-hide: masuk tepi langsung muncul, keluar menunggu delay.
    let motion_ctrl = EventControllerMotion::new();
    {
        let h = handle.clone();
        motion_ctrl.connect_enter(move |_, _, _| {
            h.pointer_inside.set(true);
            h.hide_gen.set(h.hide_gen.get().wrapping_add(1));
            if h.auto_hide.get() {
                h.set_hidden(false);
            }
        });
    }
    {
        let h = handle.clone();
        motion_ctrl.connect_motion(move |_, _, _| {
            h.pointer_inside.set(true);
            h.hide_gen.set(h.hide_gen.get().wrapping_add(1));
            if h.auto_hide.get() && h.hidden.get() {
                h.set_hidden(false);
            }
        });
    }
    {
        let h = handle.clone();
        motion_ctrl.connect_leave(move |_| {
            h.pointer_inside.set(false);
            h.schedule_auto_hide();
        });
    }
    outer.add_controller(motion_ctrl);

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
                apply_bar_input_region(
                    surf,
                    w,
                    total_h,
                    bar_h,
                    h.position.get(),
                    h.auto_hide.get() && h.hidden.get(),
                );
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
    _style: BarStyle,
) {
    let floating = false; // mode floating dihapus: hanya Full Bar & macOS
    window.set_margin(Edge::Left, if floating { FLOATING_SIDE_MARGIN } else { 0 });
    window.set_margin(Edge::Right, if floating { FLOATING_SIDE_MARGIN } else { 0 });

    match pos {
        BarEdge::Top => {
            window.set_anchor(Edge::Bottom, false);
            window.set_anchor(Edge::Top, true);
            window.set_margin(Edge::Bottom, 0);
            window.set_margin(Edge::Top, if floating { FLOATING_EDGE_MARGIN } else { 0 });
            outer.reorder_child_after(ears_area, Some(bar_root));
        }
        BarEdge::Bottom => {
            window.set_anchor(Edge::Top, false);
            window.set_anchor(Edge::Bottom, true);
            window.set_margin(Edge::Top, 0);
            window.set_margin(Edge::Bottom, if floating { FLOATING_EDGE_MARGIN } else { 0 });
            outer.reorder_child_after(bar_root, Some(ears_area));
        }
    }
}

fn apply_bar_input_region(
    surface: &gdk::Surface,
    w: i32,
    total_h: i32,
    bar_h: i32,
    pos: BarEdge,
    hidden_peek: bool,
) {
    let active_h = if hidden_peek {
        AUTO_HIDE_PEEK_PX
    } else {
        bar_h.max(1)
    };
    let rect = match pos {
        BarEdge::Top => cairo::RectangleInt::new(0, 0, w.max(1), active_h),
        BarEdge::Bottom => {
            cairo::RectangleInt::new(0, (total_h - active_h).max(0), w.max(1), active_h)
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
