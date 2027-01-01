use crate::context_menu::{self, MenuItem};
use crate::icons;
use crate::motion;
use crate::widgets::state_layer;
use gtk::prelude::*;
use gtk::{gdk, glib, Align, Box, Button, Image, Label, Orientation, PositionType, ProgressBar};
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerProfile {
    PowerSaver,
    Balanced,
    Performance,
}

impl PowerProfile {
    pub const ALL: [Self; 3] = [Self::PowerSaver, Self::Balanced, Self::Performance];

    pub fn as_cli(self) -> &'static str {
        match self {
            Self::PowerSaver => "power-saver",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PowerSaver => "Energy Saver",
            Self::Balanced => "Balanced",
            Self::Performance => "Performance",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::PowerSaver => "Saver",
            Self::Balanced => "Balanced",
            Self::Performance => "Performance",
        }
    }

    pub fn icon_name(self) -> &'static str {
        match self {
            Self::PowerSaver => "power-profile-power-saver-symbolic",
            Self::Balanced => "power-profile-balanced-symbolic",
            Self::Performance => "power-profile-performance-symbolic",
        }
    }

    pub fn custom_keys(self) -> &'static [&'static str] {
        match self {
            Self::PowerSaver => &["profile-saver", "power-saver"],
            Self::Balanced => &["profile-balanced", "balanced"],
            Self::Performance => &["profile-performance", "performance"],
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "power-saver" => Some(Self::PowerSaver),
            "balanced" => Some(Self::Balanced),
            "performance" => Some(Self::Performance),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BatteryStatus {
    Charging,
    Discharging,
    Full,
    NotCharging,
    Unknown,
}

impl BatteryStatus {
    fn parse(raw: &str) -> Self {
        match raw.trim() {
            "Charging" => Self::Charging,
            "Discharging" => Self::Discharging,
            "Full" => Self::Full,
            "Not charging" => Self::NotCharging,
            _ => Self::Unknown,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Charging => "Mengisi Daya",
            Self::Discharging => "Menggunakan Baterai",
            Self::Full => "Penuh",
            Self::NotCharging => "Tercolok (Stabil)",
            Self::Unknown => "Status Tidak Diketahui",
        }
    }
}

#[derive(Debug, Clone)]
struct BatterySnapshot {
    capacity: i32,
    status: BatteryStatus,
    watts: Option<f64>,
    eta: Option<String>,
    health_pct: Option<i32>,
    cycle_count: Option<u32>,
    active_profile: Option<PowerProfile>,
    available_profiles: Vec<PowerProfile>,
}

enum PowerCmd {
    Refresh(u64),
    SetProfile(u64, PowerProfile),
}

struct UiRefs {
    hero_icon: Image,
    pct_label: Label,
    status_label: Label,
    eta_label: Label,
    bar: ProgressBar,
    stats_row: Box,
    watts_val: Label,
    health_val: Label,
    cycle_card: Box,
    cycle_val: Label,
    profile_buttons: [(PowerProfile, Button); 3],
}

/// Popup Baterai & Profil Daya bergaya Monolith (`powerprofilesctl` + sysfs langsung):
/// - 0 polling saat popup tertutup (timer one-shot hanya aktif saat ada request)
/// - `req_id` monotonik mencegah balasan lama menimpa klik profil terbaru
/// - 0 crate eksternal tambahan, hemat RAM & CPU
pub struct BatteryPopup {
    pub content: Box,
    cmd_tx: mpsc::Sender<PowerCmd>,
    snap_rx: Arc<Mutex<mpsc::Receiver<(u64, BatterySnapshot)>>>,
    ui: Rc<UiRefs>,
    polling: Rc<Cell<bool>>,
    latest_req: Rc<Cell<u64>>,
}

impl BatteryPopup {
    pub fn new() -> Self {
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .css_classes(["battery-popup"])
            .build();

        // Judul di tab bawah (tampilan bottom-tab, sama seperti Wi-Fi)
        let title = Label::builder()
            .label("Battery")
            .halign(Align::Center)
            .xalign(0.5)
            .css_classes(["popup-title"])
            .build();

        // 1 Main Card: ikon dalam badge + persen besar + status & ETA (tanpa terpotong) + bar level
        let hero = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .css_classes(["battery-hero"])
            .build();

        let hero_top = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .valign(Align::Center)
            .build();

        let icon_wrap = Box::builder()
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["battery-hero-icon-wrap"])
            .build();
        let hero_icon = icons::image(&["battery-100", "battery"], "battery-full-symbolic", 24);
        hero_icon.add_css_class("battery-hero-icon");
        hero_icon.set_halign(Align::Center);
        hero_icon.set_valign(Align::Center);
        hero_icon.set_hexpand(true);
        icon_wrap.append(&hero_icon);

        let hero_text = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(1)
            .hexpand(true)
            .build();

        let pct_label = Label::builder()
            .label("--%")
            .halign(Align::Start)
            .css_classes(["battery-hero-pct"])
            .build();

        let status_label = Label::builder()
            .label("Memuat status baterai...")
            .halign(Align::Start)
            .css_classes(["battery-hero-status"])
            .build();

        let eta_label = Label::builder()
            .label("")
            .halign(Align::Start)
            .visible(false)
            .css_classes(["battery-hero-eta"])
            .build();

        hero_text.append(&pct_label);
        hero_text.append(&status_label);
        hero_text.append(&eta_label);
        hero_top.append(&icon_wrap);
        hero_top.append(&hero_text);

        // Progress bar level baterai tipis & bersih di dalam main card
        let bar = ProgressBar::builder()
            .fraction(0.0)
            .css_classes(["battery-level-bar"])
            .build();

        hero.append(&hero_top);
        hero.append(&bar);

        // Mini-stat cards kecil (Daya, Kesehatan, Siklus)
        let make_stat_card = |label: &str| {
            let card = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(2)
                .css_classes(["battery-stat-card"])
                .build();
            card.append(
                &Label::builder()
                    .label(label)
                    .halign(Align::Start)
                    .css_classes(["battery-stat-lbl"])
                    .build(),
            );
            let val = Label::builder()
                .label("--")
                .halign(Align::Start)
                .css_classes(["battery-stat-val"])
                .build();
            card.append(&val);
            (card, val)
        };

        let stats_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .homogeneous(true)
            .build();
        let (watts_card, watts_val) = make_stat_card("Daya");
        let (health_card, health_val) = make_stat_card("Kesehatan");
        let (cycle_card, cycle_val) = make_stat_card("Siklus");
        cycle_card.set_visible(false);
        stats_row.append(&watts_card);
        stats_row.append(&health_card);
        stats_row.append(&cycle_card);

        // Section Profil Daya (3 kartu kecil segmented: Saver, Balanced, Perf)
        let prof_title = Label::builder()
            .label("")
            .halign(Align::Start)
            .css_classes(["battery-section-lbl"])
            .build();

        let profile_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .homogeneous(true)
            .css_classes(["battery-profile-row"])
            .build();

        let (cmd_tx, cmd_rx) = mpsc::channel::<PowerCmd>();
        let (snap_tx, snap_rx) = mpsc::channel::<(u64, BatterySnapshot)>();
        let snap_rx = Arc::new(Mutex::new(snap_rx));

        // Satu worker background pasif: tidur saat tidak ada perintah (0 CPU saat idle)
        thread::spawn(move || {
            for cmd in cmd_rx {
                let req_id = match cmd {
                    PowerCmd::Refresh(id) => id,
                    PowerCmd::SetProfile(id, profile) => {
                        let _ = Command::new("powerprofilesctl")
                            .args(["set", profile.as_cli()])
                            .status();
                        id
                    }
                };
                if snap_tx.send((req_id, read_snapshot())).is_err() {
                    return;
                }
            }
        });

        let make_profile_btn = |profile: PowerProfile| {
            let inner = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(4)
                .halign(Align::Center)
                .valign(Align::Center)
                .build();
            let icon = icons::image(profile.custom_keys(), profile.icon_name(), 16);
            let lbl = Label::builder()
                .label(profile.short_label())
                .css_classes(["battery-profile-lbl"])
                .build();
            inner.append(&icon);
            inner.append(&lbl);

            let btn = Button::builder()
                .child(&inner)
                .tooltip_text(profile.label())
                .css_classes(["battery-profile-btn"])
                .build();
            profile_row.append(&state_layer::wrap(&btn, 12.0));
            (profile, btn)
        };

        let profile_buttons = [
            make_profile_btn(PowerProfile::PowerSaver),
            make_profile_btn(PowerProfile::Balanced),
            make_profile_btn(PowerProfile::Performance),
        ];

        hero.set_visible(false);
        stats_row.set_visible(false);
        prof_title.set_visible(false);
        content.append(&hero);
        content.append(&stats_row);
        content.append(&prof_title);
        content.append(&profile_row);
        content.append(
            &gtk::Separator::builder()
                .orientation(Orientation::Horizontal)
                .css_classes(["wifi-separator"])
                .build(),
        );
        content.append(&title);

        let ui = Rc::new(UiRefs {
            hero_icon,
            pct_label,
            status_label,
            eta_label,
            bar,
            stats_row,
            watts_val,
            health_val,
            cycle_card,
            cycle_val,
            profile_buttons,
        });
        let polling = Rc::new(Cell::new(false));
        let latest_req = Rc::new(Cell::new(0u64));

        // Hubungkan klik masing-masing tombol profil (optimistic highlight + eksekusi worker)
        for (profile, btn) in &ui.profile_buttons {
            let p = *profile;
            let tx = cmd_tx.clone();
            let rx = snap_rx.clone();
            let ui_ref = ui.clone();
            let poll_ref = polling.clone();
            let req_ref = latest_req.clone();
            btn.connect_clicked(move |_| {
                let id = req_ref.get().wrapping_add(1);
                req_ref.set(id);
                apply_profile_visual(&ui_ref, Some(p));
                let _ = tx.send(PowerCmd::SetProfile(id, p));
                schedule_receive(
                    rx.clone(),
                    ui_ref.clone(),
                    poll_ref.clone(),
                    req_ref.clone(),
                );
            });
        }

        // Klik kanan pada kartu Baterai: ganti profil cepat atau segarkan
        let tx_ctx = cmd_tx.clone();
        let rx_ctx = snap_rx.clone();
        let ui_ctx = ui.clone();
        let poll_ctx = polling.clone();
        let req_ctx = latest_req.clone();
        context_menu::attach_right_click(&content, move |target, x, y| {
            let mut items = vec![MenuItem::header("Profil Daya")];
            for profile in PowerProfile::ALL {
                let tx = tx_ctx.clone();
                let rx = rx_ctx.clone();
                let ui_r = ui_ctx.clone();
                let poll_r = poll_ctx.clone();
                let req_r = req_ctx.clone();
                items.push(MenuItem::action(
                    profile.icon_name(),
                    profile.label(),
                    move || {
                        let id = req_r.get().wrapping_add(1);
                        req_r.set(id);
                        apply_profile_visual(&ui_r, Some(profile));
                        let _ = tx.send(PowerCmd::SetProfile(id, profile));
                        schedule_receive(rx.clone(), ui_r.clone(), poll_r.clone(), req_r.clone());
                    },
                ));
            }
            items.push(MenuItem::sep());
            let tx_r = tx_ctx.clone();
            let rx_r = rx_ctx.clone();
            let ui_r = ui_ctx.clone();
            let poll_r = poll_ctx.clone();
            let req_r = req_ctx.clone();
            items.push(MenuItem::action(
                "view-refresh-symbolic",
                "Segarkan Status",
                move || {
                    let id = req_r.get().wrapping_add(1);
                    req_r.set(id);
                    let _ = tx_r.send(PowerCmd::Refresh(id));
                    schedule_receive(rx_r.clone(), ui_r.clone(), poll_r.clone(), req_r.clone());
                },
            ));

            let rect = gdk::Rectangle::new(x.round() as i32, y.round() as i32, 1, 1);
            context_menu::show::<fn()>(target, Some(rect), PositionType::Bottom, items, None);
        });

        // Isi data awal baterai agar animasi slide terbuka mulus tanpa jeda "--%"
        let init_snap = read_battery_sysfs();
        if init_snap.status != BatteryStatus::Unknown || init_snap.capacity > 0 {
            apply_sysfs_only(&ui, &init_snap);
        }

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
        let _ = self.cmd_tx.send(PowerCmd::Refresh(id));
        schedule_receive(
            self.snap_rx.clone(),
            self.ui.clone(),
            self.polling.clone(),
            self.latest_req.clone(),
        );
    }
}

/// Timer on-demand: mengabaikan balasan lama (`req_id < latest_req`) agar klik profil
/// tidak pernah tertimpa `Refresh` yang masih berjalan, lalu berhenti otomatis (0 timer idle).
fn schedule_receive(
    snap_rx: Arc<Mutex<mpsc::Receiver<(u64, BatterySnapshot)>>>,
    ui: Rc<UiRefs>,
    polling: Rc<Cell<bool>>,
    latest_req: Rc<Cell<u64>>,
) {
    if polling.replace(true) {
        return;
    }

    let ticks = Cell::new(0u8);
    glib::timeout_add_local(Duration::from_millis(40), move || {
        let mut latest: Option<(u64, BatterySnapshot)> = None;
        if let Ok(rx) = snap_rx.lock() {
            while let Ok(item) = rx.try_recv() {
                latest = Some(item);
            }
        }

        let target_id = latest_req.get();
        if let Some((req_id, snap)) = latest {
            if req_id == target_id {
                apply_snapshot(&ui, &snap);
                polling.set(false);
                return glib::ControlFlow::Break;
            }
            // Balasan lama diterima saat perintah baru masih berjalan -> reset timeout & tunggu perintah terbaru
            ticks.set(0);
        }

        let n = ticks.get().saturating_add(1);
        ticks.set(n);
        if n >= 75 {
            // Timeout aman ~3 detik agar timer tidak pernah menggantung
            polling.set(false);
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

fn apply_sysfs_only(ui: &UiRefs, snap: &BatterySnapshot) {
    let charging = snap.status == BatteryStatus::Charging;
    let low = !charging && snap.capacity <= 20;

    let bucket = ((snap.capacity + 5) / 10 * 10).clamp(0, 100);
    let active_theme = gtk::gdk::Display::default().map(|d| gtk::IconTheme::for_display(&d));
    let pick_battery_icon = |yamis_name: String, adw_name: String, generic: &str| -> String {
        if let Some(ref t) = active_theme {
            if t.has_icon(&yamis_name) {
                return yamis_name;
            }
            if t.has_icon(&adw_name) {
                return adw_name;
            }
        }
        generic.to_string()
    };
    if charging {
        let exact = format!("battery-{bucket:03}-charging");
        let fallback = pick_battery_icon(
            format!("battery-{bucket:03}-charging-symbolic"),
            format!("battery-level-{bucket}-charging-symbolic"),
            "battery-full-charging-symbolic",
        );
        icons::apply(
            &ui.hero_icon,
            &[&exact, "battery-charging", "battery"],
            &fallback,
        );
    } else {
        let exact = format!("battery-{bucket:03}");
        let generic = if low {
            "battery-low-symbolic"
        } else if bucket >= 90 {
            "battery-full-symbolic"
        } else {
            "battery-good-symbolic"
        };
        let fallback = pick_battery_icon(
            format!("battery-{bucket:03}-symbolic"),
            format!("battery-level-{bucket}-symbolic"),
            generic,
        );
        let level_key = if low { "battery-low" } else { "battery" };
        icons::apply(&ui.hero_icon, &[&exact, level_key, "battery"], &fallback);
    }

    motion::set_class(&ui.hero_icon, "charging", charging);
    motion::set_class(&ui.hero_icon, "low", low);
    motion::set_class(&ui.bar, "charging", charging);
    motion::set_class(&ui.bar, "low", low);

    ui.pct_label.set_label(&format!("{}%", snap.capacity));
    ui.bar
        .set_fraction((snap.capacity as f64 / 100.0).clamp(0.0, 1.0));
    ui.status_label.set_label(snap.status.label());

    if let Some(eta) = &snap.eta {
        ui.eta_label.set_label(eta);
        ui.eta_label.set_visible(true);
    } else {
        ui.eta_label.set_visible(false);
    }

    let mut any_stat = false;
    if let Some(w) = snap.watts {
        ui.watts_val.set_label(&format!("{w:.1} W"));
        any_stat = true;
    } else {
        ui.watts_val.set_label("--");
    }
    if let Some(h) = snap.health_pct {
        ui.health_val.set_label(&format!("{h}%"));
        any_stat = true;
    } else {
        ui.health_val.set_label("--");
    }
    if let Some(c) = snap.cycle_count.filter(|&c| c > 0) {
        ui.cycle_val.set_label(&format!("{c}"));
        ui.cycle_card.set_visible(true);
        any_stat = true;
    } else {
        ui.cycle_card.set_visible(false);
    }
    let _ = any_stat;
    ui.stats_row.set_visible(false);
}

fn apply_snapshot(ui: &UiRefs, snap: &BatterySnapshot) {
    apply_sysfs_only(ui, snap);

    let has_ppd = !snap.available_profiles.is_empty();
    for (profile, btn) in &ui.profile_buttons {
        let supported = !has_ppd || snap.available_profiles.contains(profile);
        btn.set_sensitive(has_ppd && supported);
    }

    if has_ppd {
        apply_profile_visual(ui, snap.active_profile);
    } else {
        for (_, btn) in &ui.profile_buttons {
            btn.remove_css_class("active");
        }
    }
}

fn apply_profile_visual(ui: &UiRefs, active: Option<PowerProfile>) {
    for (profile, btn) in &ui.profile_buttons {
        let is_active = active == Some(*profile);
        motion::set_class(btn, "active", is_active);
    }
}

fn read_snapshot() -> BatterySnapshot {
    let mut snap = read_battery_sysfs();
    snap.active_profile = read_active_profile();
    snap.available_profiles = read_available_profiles();
    snap
}

fn read_active_profile() -> Option<PowerProfile> {
    let out = Command::new("powerprofilesctl").arg("get").output().ok()?;
    if !out.status.success() {
        return None;
    }
    PowerProfile::parse(&String::from_utf8_lossy(&out.stdout))
}

fn read_available_profiles() -> Vec<PowerProfile> {
    let Ok(out) = Command::new("powerprofilesctl").arg("list").output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_profile_list(&String::from_utf8_lossy(&out.stdout))
}

fn parse_profile_list(output: &str) -> Vec<PowerProfile> {
    let mut found = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim().trim_start_matches('*').trim();
        if let Some(name) = trimmed.strip_suffix(':') {
            if let Some(p) = PowerProfile::parse(name) {
                if !found.contains(&p) {
                    found.push(p);
                }
            }
        }
    }
    found
}

fn find_battery_path() -> Option<PathBuf> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with("BAT") {
            return Some(entry.path());
        }
    }
    None
}

fn read_u64(dir: &Path, file: &str) -> Option<u64> {
    fs::read_to_string(dir.join(file))
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
}

fn read_battery_sysfs() -> BatterySnapshot {
    let Some(path) = find_battery_path() else {
        return BatterySnapshot {
            capacity: 0,
            status: BatteryStatus::Unknown,
            watts: None,
            eta: None,
            health_pct: None,
            cycle_count: None,
            active_profile: None,
            available_profiles: Vec::new(),
        };
    };

    let capacity = read_u64(&path, "capacity")
        .map(|v| (v as i32).clamp(0, 100))
        .unwrap_or(0);
    let status = fs::read_to_string(path.join("status"))
        .map(|s| BatteryStatus::parse(&s))
        .unwrap_or(BatteryStatus::Unknown);
    let cycle_count = read_u64(&path, "cycle_count").map(|v| v as u32);

    // Dukung dua standar Linux sysfs: `energy_*`/`power_now` (µWh/µW) dan `charge_*`/`current_now` (µAh/µA)
    let (watts, eta, health_pct) = compute_metrics(
        status,
        read_u64(&path, "energy_now"),
        read_u64(&path, "energy_full"),
        read_u64(&path, "energy_full_design"),
        read_u64(&path, "power_now"),
        read_u64(&path, "charge_now"),
        read_u64(&path, "charge_full"),
        read_u64(&path, "charge_full_design"),
        read_u64(&path, "current_now"),
        read_u64(&path, "voltage_now"),
    );

    BatterySnapshot {
        capacity,
        status,
        watts,
        eta,
        health_pct,
        cycle_count,
        active_profile: None,
        available_profiles: Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_metrics(
    status: BatteryStatus,
    energy_now: Option<u64>,
    energy_full: Option<u64>,
    energy_design: Option<u64>,
    power_now: Option<u64>,
    charge_now: Option<u64>,
    charge_full: Option<u64>,
    charge_design: Option<u64>,
    current_now: Option<u64>,
    voltage_now: Option<u64>,
) -> (Option<f64>, Option<String>, Option<i32>) {
    let watts = power_now
        .filter(|&p| p > 0)
        .map(|p| p as f64 / 1_000_000.0)
        .or_else(|| match (current_now, voltage_now) {
            (Some(i), Some(v)) if i > 0 && v > 0 => {
                Some((i as f64 * v as f64) / 1_000_000_000_000.0)
            }
            _ => None,
        });

    let health_pct = match (energy_full, energy_design) {
        (Some(full), Some(design)) if design > 0 => Some(
            ((full as f64 / design as f64) * 100.0)
                .round()
                .clamp(1.0, 100.0) as i32,
        ),
        _ => match (charge_full, charge_design) {
            (Some(full), Some(design)) if design > 0 => Some(
                ((full as f64 / design as f64) * 100.0)
                    .round()
                    .clamp(1.0, 100.0) as i32,
            ),
            _ => None,
        },
    };

    let hours = match status {
        BatteryStatus::Discharging => match (energy_now, power_now) {
            (Some(now), Some(rate)) if rate > 0 => Some(now as f64 / rate as f64),
            _ => match (charge_now, current_now) {
                (Some(now), Some(rate)) if rate > 0 => Some(now as f64 / rate as f64),
                _ => None,
            },
        },
        BatteryStatus::Charging => match (energy_now, energy_full, power_now) {
            (Some(now), Some(full), Some(rate)) if rate > 0 && full > now => {
                Some((full - now) as f64 / rate as f64)
            }
            _ => match (charge_now, charge_full, current_now) {
                (Some(now), Some(full), Some(rate)) if rate > 0 && full > now => {
                    Some((full - now) as f64 / rate as f64)
                }
                _ => None,
            },
        },
        _ => None,
    };

    let eta = hours
        .filter(|h| h.is_finite() && *h > 0.0 && *h < 48.0)
        .map(|h| format_eta(h, status == BatteryStatus::Charging));

    (watts, eta, health_pct)
}

fn format_eta(hours: f64, charging: bool) -> String {
    let total_mins = (hours * 60.0).round().max(1.0) as u32;
    let h = total_mins / 60;
    let m = total_mins % 60;
    let suffix = if charging { "sampai penuh" } else { "tersisa" };
    if h > 0 {
        format!("~{h}j {m:02}m {suffix}")
    } else {
        format!("~{m}m {suffix}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_powerprofilesctl_list_output() {
        let sample = "\
  performance:
    CpuDriver:\tamd_pstate

* balanced:
    CpuDriver:\tamd_pstate

  power-saver:
    CpuDriver:\tamd_pstate
";
        let list = parse_profile_list(sample);
        assert_eq!(
            list,
            vec![
                PowerProfile::Performance,
                PowerProfile::Balanced,
                PowerProfile::PowerSaver
            ]
        );
    }

    #[test]
    fn computes_charge_based_battery_metrics_accurately() {
        let (watts, eta, health) = compute_metrics(
            BatteryStatus::Discharging,
            None,
            None,
            None,
            None,
            Some(3_878_000),
            Some(4_121_000),
            Some(5_022_000),
            Some(581_000),
            Some(12_499_000),
        );
        let w = watts.expect("watts");
        assert!((w - 7.26).abs() < 0.05);
        assert_eq!(eta.as_deref(), Some("~6j 40m tersisa"));
        assert_eq!(health, Some(82));
    }
}
