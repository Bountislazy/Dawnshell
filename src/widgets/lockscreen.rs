use crate::desktop::is_video_path;
use crate::motion;
use crate::settings::Settings;
use crate::widgets::avatar;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, Button, ContentFit, EventControllerKey,
    GestureClick, Image, Label, Orientation, Overlay, PasswordEntry, Picture, Revealer,
    RevealerTransitionType,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// Lockscreen native GTK4 bergaya Serpantinum (`LockScreen.qml` + `LockClock.qml` + `LockDashboard.qml`):
/// - State 1: Wallpaper layar penuh + jam editorial raksasa mengambang + tanggal + status baterai
/// - State 2: Smooth morph ke kartu unlock kaca gelap dengan avatar bulat, verifikasi password nyata
///   via `/usr/bin/unix_chkpwd`, animasi shake saat password salah, dan tombol power kanan bawah
/// - 0 timer aktif saat tidak terkunci (hemat CPU & RAM)
#[derive(Clone)]
pub struct Lockscreen {
    window: ApplicationWindow,
    backdrop: Picture,
    scrim: Box,
    clock_stage: Box,
    time_label: Label,
    date_label: Label,
    battery_pill: Box,
    battery_lbl: Label,
    card: Box,
    avatar_view: avatar::AvatarView,
    username_lbl: Label,
    card_clock_lbl: Label,
    input_row: Box,
    pass_entry: PasswordEntry,
    submit_btn: Button,
    error_lbl: Label,
    power_wrap: Box,
    power_revealer: Revealer,
    settings: Rc<RefCell<Settings>>,
    input_active: Rc<Cell<bool>>,
    verifying: Rc<Cell<bool>>,
    tick_active: Rc<Cell<bool>>,
    css_scrim: gtk::CssProvider,
}

impl Lockscreen {
    pub fn new(app: &Application, settings: Rc<RefCell<Settings>>) -> Self {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["lock-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-lockscreen");
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        window.set_exclusive_zone(-1);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Right, true);

        let root_overlay = Overlay::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .build();

        let backdrop = Picture::builder()
            .content_fit(ContentFit::Fill)
            .can_shrink(true)
            .hexpand(true)
            .vexpand(true)
            .build();
        root_overlay.set_child(Some(&backdrop));

        let scrim = Box::builder()
            .orientation(Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .css_classes(["lock-scrim"])
            .build();
        root_overlay.add_overlay(&scrim);

        // Provider CSS dinamis untuk kegelapan scrim & skala jam dari Settings
        let css_scrim = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &css_scrim,
                gtk::STYLE_PROVIDER_PRIORITY_USER + 2,
            );
        }

        // Badge baterai kanan atas
        let battery_pill = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .halign(Align::End)
            .valign(Align::Start)
            .margin_top(22)
            .margin_end(26)
            .can_target(false)
            .css_classes(["lock-status-pill"])
            .build();
        let bat_icon = Image::builder()
            .icon_name("battery-good-symbolic")
            .pixel_size(14)
            .build();
        let battery_lbl = Label::new(Some("--%"));
        battery_pill.append(&bat_icon);
        battery_pill.append(&battery_lbl);
        root_overlay.add_overlay(&battery_pill);

        // State 1: Jam editorial besar di tengah (`LockClock.qml`)
        let clock_stage = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .halign(Align::Center)
            .valign(Align::Center)
            .can_target(false)
            .css_classes(["lock-clock-stage"])
            .build();

        let time_label = Label::builder()
            .label("00:00")
            .halign(Align::Center)
            .css_classes(["lock-time"])
            .build();
        let date_label = Label::builder()
            .label("")
            .halign(Align::Center)
            .css_classes(["lock-date"])
            .build();
        let hint_pill = Label::builder()
            .label("Tekan tombol atau klik untuk membuka")
            .halign(Align::Center)
            .margin_top(22)
            .css_classes(["lock-hint-pill"])
            .build();

        clock_stage.append(&time_label);
        clock_stage.append(&date_label);
        clock_stage.append(&hint_pill);
        root_overlay.add_overlay(&clock_stage);

        // State 2: Kartu Dashboard Unlock (`LockDashboard.qml`)
        let card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .halign(Align::Center)
            .valign(Align::Center)
            .visible(false)
            .css_classes(["lock-card"])
            .build();

        let avatar_view = avatar::AvatarView::new(84, settings.borrow().profile_avatar.as_deref());
        avatar_view.area.set_halign(Align::Center);

        let username_lbl = Label::builder()
            .label(resolve_display_name(&settings.borrow()))
            .halign(Align::Center)
            .css_classes(["lock-username"])
            .build();

        let card_clock_lbl = Label::builder()
            .label("")
            .halign(Align::Center)
            .css_classes(["lock-card-clock"])
            .build();

        let input_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .valign(Align::Center)
            .margin_top(8)
            .css_classes(["lock-input-row"])
            .build();

        let pass_entry = PasswordEntry::builder()
            .placeholder_text("Masukkan password...")
            .show_peek_icon(true)
            .hexpand(true)
            .css_classes(["lock-pass-entry"])
            .build();

        let submit_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("go-next-symbolic")
                    .pixel_size(16)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Buka Kunci (Enter)")
            .css_classes(["lock-submit-btn"])
            .build();

        input_row.append(&pass_entry);
        input_row.append(&submit_btn);

        let error_lbl = Label::builder()
            .label("")
            .halign(Align::Center)
            .css_classes(["lock-error"])
            .build();

        card.append(&avatar_view.area);
        card.append(&username_lbl);
        card.append(&card_clock_lbl);
        card.append(&input_row);
        card.append(&error_lbl);
        root_overlay.add_overlay(&card);

        // Tombol & Menu Power Kanan Bawah (`LockPowerControls.qml`)
        let power_wrap = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .halign(Align::End)
            .valign(Align::End)
            .margin_bottom(22)
            .margin_end(26)
            .build();

        let power_revealer = Revealer::builder()
            .transition_type(RevealerTransitionType::SlideUp)
            .transition_duration(220)
            .reveal_child(false)
            .build();

        let power_menu = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .css_classes(["lock-power-menu"])
            .build();

        let make_power_item = |icon: &str, label: &str, danger: bool| {
            let row = Box::new(Orientation::Horizontal, 10);
            row.append(&Image::builder().icon_name(icon).pixel_size(15).build());
            row.append(&Label::new(Some(label)));
            let btn = Button::builder()
                .child(&row)
                .can_focus(false)
                .css_classes(if danger {
                    vec!["lock-power-item", "danger"]
                } else {
                    vec!["lock-power-item"]
                })
                .build();
            power_menu.append(&btn);
            btn
        };
        let sleep_btn = make_power_item("weather-clear-night-symbolic", "Sleep", false);
        let reboot_btn = make_power_item("system-reboot-symbolic", "Restart", false);
        let shutdown_btn = make_power_item("system-shutdown-symbolic", "Shut down", true);
        power_revealer.set_child(Some(&power_menu));

        let power_toggle = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("system-shutdown-symbolic")
                    .pixel_size(18)
                    .build(),
            )
            .halign(Align::End)
            .can_focus(false)
            .tooltip_text("Menu Daya")
            .css_classes(["lock-power-toggle"])
            .build();

        power_wrap.append(&power_revealer);
        power_wrap.append(&power_toggle);
        root_overlay.add_overlay(&power_wrap);

        window.set_child(Some(&root_overlay));

        let lock = Self {
            window: window.clone(),
            backdrop,
            scrim: scrim.clone(),
            clock_stage,
            time_label,
            date_label,
            battery_pill,
            battery_lbl,
            card: card.clone(),
            avatar_view,
            username_lbl,
            card_clock_lbl,
            input_row,
            pass_entry: pass_entry.clone(),
            submit_btn: submit_btn.clone(),
            error_lbl,
            power_wrap,
            power_revealer: power_revealer.clone(),
            settings,
            input_active: Rc::new(Cell::new(false)),
            verifying: Rc::new(Cell::new(false)),
            tick_active: Rc::new(Cell::new(false)),
            css_scrim,
        };

        // Klik di latar belakang untuk membangunkan kartu unlock
        {
            let l = lock.clone();
            let click = GestureClick::builder().button(1).build();
            click.connect_pressed(move |_, _, _, _| {
                if l.power_revealer.reveals_child() {
                    l.power_revealer.set_reveal_child(false);
                }
                if !l.input_active.get() {
                    l.show_dashboard();
                }
            });
            scrim.add_controller(click);
        }

        // Toggle power menu
        {
            let rev = power_revealer.clone();
            power_toggle.connect_clicked(move |_| {
                rev.set_reveal_child(!rev.reveals_child());
            });
        }
        sleep_btn.connect_clicked(|_| spawn_systemctl("suspend"));
        reboot_btn.connect_clicked(|_| spawn_systemctl("reboot"));
        shutdown_btn.connect_clicked(|_| spawn_systemctl("poweroff"));

        // Submit password
        {
            let l = lock.clone();
            pass_entry.connect_activate(move |_| l.try_unlock());
        }
        {
            let l = lock.clone();
            submit_btn.connect_clicked(move |_| l.try_unlock());
        }

        // Keyboard controller: tekan sembarang tombol untuk memunculkan dashboard, Esc untuk kembali ke jam
        let key_ctrl = EventControllerKey::new();
        key_ctrl.set_propagation_phase(gtk::PropagationPhase::Capture);
        let l_key = lock.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if l_key.power_revealer.reveals_child() {
                    l_key.power_revealer.set_reveal_child(false);
                    return glib::Propagation::Stop;
                }
                if l_key.input_active.get() && l_key.pass_entry.text().is_empty() {
                    l_key.hide_dashboard();
                    return glib::Propagation::Stop;
                }
                return glib::Propagation::Stop;
            }
            if !l_key.input_active.get() {
                l_key.show_dashboard();
                return glib::Propagation::Proceed;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key_ctrl);

        lock.apply_settings();
        lock
    }

    pub fn lock(&self) {
        self.apply_settings();
        self.refresh_clock_and_battery();
        self.input_active.set(false);
        self.verifying.set(false);
        self.pass_entry.set_text("");
        self.error_lbl.set_label("");
        self.input_row.remove_css_class("error");
        self.card.remove_css_class("open");
        self.card.set_visible(false);
        self.clock_stage.remove_css_class("concealed");
        self.scrim.remove_css_class("active");
        self.power_revealer.set_reveal_child(false);
        self.submit_btn.set_sensitive(true);
        self.pass_entry.set_sensitive(true);

        self.window.present();
        self.start_clock_loop();
    }

    pub fn unlock(&self) {
        self.window.set_visible(false);
        self.pass_entry.set_text("");
        self.error_lbl.set_label("");
        self.power_revealer.set_reveal_child(false);
        self.tick_active.set(false);
        // Bebaskan tekstur wallpaper & avatar dari RAM saat lockscreen tertutup
        self.backdrop.set_paintable(None::<&gdk::Paintable>);
        self.avatar_view.set_path(None);
    }

    pub fn apply_settings(&self) {
        let s = self.settings.borrow();
        self.avatar_view.area.set_visible(s.lock_show_avatar);
        self.avatar_view.set_path(s.profile_avatar.as_deref());
        self.username_lbl.set_label(&resolve_display_name(&s));
        self.date_label.set_visible(s.lock_show_date);
        self.battery_pill.set_visible(s.lock_show_battery);
        self.power_wrap.set_visible(s.lock_show_power);

        match s.wallpaper.as_deref().map(Path::new) {
            Some(p) if p.is_file() && !is_video_path(p) => {
                self.backdrop.set_filename(Some(p));
            }
            // Kosong/video/file hilang: selalu bersihkan backdrop lama.
            _ => self.backdrop.set_paintable(None::<&gdk::Paintable>),
        }

        let font_px = (96.0 * s.lock_clock_scale).round() as i32;
        let dim = s.lock_dim_opacity.clamp(0.15, 0.80);
        let dim_active = (dim + 0.16).min(0.88);
        self.css_scrim.load_from_data(&format!(
            ".lock-time {{ font-size: {font_px}px; }}\n\
             .lock-scrim {{ background-color: rgba(8, 10, 15, {dim:.2}); }}\n\
             .lock-scrim.active {{ background-color: rgba(8, 10, 15, {dim_active:.2}); }}"
        ));
    }

    fn show_dashboard(&self) {
        if self.input_active.replace(true) {
            return;
        }
        self.clock_stage.add_css_class("concealed");
        self.scrim.add_css_class("active");
        self.card.set_visible(true);
        let card = self.card.clone();
        let entry = self.pass_entry.clone();
        glib::idle_add_local_once(move || {
            card.add_css_class("open");
            entry.grab_focus();
        });
    }

    fn hide_dashboard(&self) {
        if !self.input_active.replace(false) {
            return;
        }
        self.card.remove_css_class("open");
        self.clock_stage.remove_css_class("concealed");
        self.scrim.remove_css_class("active");
        self.error_lbl.set_label("");
        self.input_row.remove_css_class("error");
        let card = self.card.clone();
        let active = self.input_active.clone();
        glib::timeout_add_local_once(Duration::from_millis(240), move || {
            if !active.get() {
                card.set_visible(false);
            }
        });
    }

    fn try_unlock(&self) {
        if self.verifying.get() {
            return;
        }
        let pw = self.pass_entry.text().to_string();
        if pw.is_empty() {
            self.trigger_error("Masukkan password terlebih dahulu");
            return;
        }

        self.verifying.set(true);
        self.submit_btn.set_sensitive(false);
        self.pass_entry.set_sensitive(false);
        self.error_lbl.set_label("");
        self.input_row.remove_css_class("error");

        let user = std::env::var("USER")
            .or_else(|_| std::env::var("LOGNAME"))
            .unwrap_or_default();
        let (tx, rx) = mpsc::channel::<bool>();
        thread::spawn(move || {
            let ok = verify_password_unix_chkpwd(&user, &pw);
            let _ = tx.send(ok);
        });

        let this = self.clone();
        glib::timeout_add_local(Duration::from_millis(25), move || match rx.try_recv() {
            Ok(ok) => {
                this.verifying.set(false);
                this.submit_btn.set_sensitive(true);
                this.pass_entry.set_sensitive(true);
                if ok {
                    this.unlock();
                } else {
                    this.pass_entry.set_text("");
                    this.pass_entry.grab_focus();
                    this.trigger_error("Password salah");
                }
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => {
                this.verifying.set(false);
                this.submit_btn.set_sensitive(true);
                this.pass_entry.set_sensitive(true);
                glib::ControlFlow::Break
            }
        });
    }

    fn trigger_error(&self, msg: &str) {
        self.error_lbl.set_label(msg);
        self.input_row.add_css_class("error");
        self.card.remove_css_class("shake");
        let card = self.card.clone();
        glib::idle_add_local_once(move || {
            card.add_css_class("shake");
        });
    }

    fn start_clock_loop(&self) {
        if self.tick_active.replace(true) {
            return;
        }
        let this = self.clone();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            if !this.tick_active.get() || !this.window.is_visible() {
                this.tick_active.set(false);
                return glib::ControlFlow::Break;
            }
            this.refresh_clock_and_battery();
            glib::ControlFlow::Continue
        });
    }

    fn refresh_clock_and_battery(&self) {
        let now = glib::DateTime::now_local().ok();
        if let Some(dt) = now {
            let (show_sec, is_24h) = {
                let s = self.settings.borrow();
                (s.lock_show_seconds, s.clock_24h)
            };
            let time_fmt = match (is_24h, show_sec) {
                (true, true) => "%H:%M:%S",
                (true, false) => "%H:%M",
                (false, true) => "%I:%M:%S %p",
                (false, false) => "%I:%M %p",
            };
            if let Ok(t) = dt.format(time_fmt) {
                self.time_label.set_label(&t);
            }
            if let Ok(d) = dt.format("%A, %e %B") {
                let ds = d.to_string().trim().to_string();
                self.date_label.set_label(&ds);
                if let Ok(short_t) = dt.format("%H:%M") {
                    self.card_clock_lbl
                        .set_label(&format!("{short_t}  •  {ds}"));
                }
            }
        }

        if let Some((pct, charging)) = read_battery_quick() {
            let suffix = if charging { " • Charging" } else { "" };
            self.battery_lbl.set_label(&format!("{pct}%{suffix}"));
            self.battery_pill
                .set_visible(self.settings.borrow().lock_show_battery);
        } else {
            self.battery_pill.set_visible(false);
        }
        motion::set_class(&self.card, "lock-reduced", motion::reduced_motion());
    }
}

fn resolve_display_name(s: &Settings) -> String {
    s.profile_name
        .clone()
        .filter(|n| !n.trim().is_empty())
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_else(|| "User".to_string())
}

fn read_battery_quick() -> Option<(i32, bool)> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with("BAT") {
            let dir = entry.path();
            let pct: i32 = fs::read_to_string(dir.join("capacity"))
                .ok()?
                .trim()
                .parse()
                .ok()?;
            let charging = fs::read_to_string(dir.join("status"))
                .map(|s| s.trim() == "Charging")
                .unwrap_or(false);
            return Some((pct.clamp(0, 100), charging));
        }
    }
    None
}

/// Verifikasi password user aktif via `/usr/bin/unix_chkpwd` (setuid PAM helper standar Linux).
fn verify_password_unix_chkpwd(user: &str, password: &str) -> bool {
    if user.is_empty() {
        return false;
    }
    let Ok(mut child) = Command::new("/usr/bin/unix_chkpwd")
        .args([user, "nullok"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(password.as_bytes());
        let _ = stdin.write_all(b"\0");
    }
    child.wait().is_ok_and(|st| st.success())
}

fn spawn_systemctl(action: &str) {
    let _ = Command::new("systemctl")
        .arg(action)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}
