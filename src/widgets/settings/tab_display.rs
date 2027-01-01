use super::row::{
    build_row, make_chip_selector, make_synced_switch, make_tab_page, section_heading, tab_header,
    RowSpec, SettingsBlob, SettingsCtx,
};
use crate::settings::ReadingPreset;
use crate::{idle, motion, screen_filter};
use gtk::prelude::*;
use gtk::{glib, Align, Box, Button, Label, Orientation, ScrolledWindow, Switch};
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::thread;

pub const ID: &str = "display";
pub const TITLE: &str = "Display & Daya";
pub const ICON: &str = "video-display-symbolic";

const SCALES: [(&str, f64); 6] = [
    ("80%", 0.8),
    ("90%", 0.9),
    ("100%", 1.0),
    ("110%", 1.1),
    ("125%", 1.25),
    ("150%", 1.5),
];

const DIM_BATTERY_OPTS: [(&str, u32); 7] = [
    ("Off", 0),
    ("30d", 30),
    ("1m", 60),
    ("2m", 120),
    ("3m", 180),
    ("5m", 300),
    ("10m", 600),
];

const SLEEP_BATTERY_OPTS: [(&str, u32); 6] = [
    ("Off", 0),
    ("2m", 120),
    ("5m", 300),
    ("10m", 600),
    ("15m", 900),
    ("30m", 1800),
];

const DIM_CHARGING_OPTS: [(&str, u32); 7] = [
    ("Off", 0),
    ("1m", 60),
    ("2m", 120),
    ("3m", 180),
    ("5m", 300),
    ("10m", 600),
    ("15m", 900),
];

const SLEEP_CHARGING_OPTS: [(&str, u32); 6] = [
    ("Off", 0),
    ("5m", 300),
    ("10m", 600),
    ("20m", 1200),
    ("30m", 1800),
    ("1j", 3600),
];

const DIM_PERCENT_OPTS: [(&str, u8); 5] = [
    ("5%", 5),
    ("10%", 10),
    ("15%", 15),
    ("20%", 20),
    ("30%", 30),
];

const NIGHT_TEMP_OPTS: [(&str, u32); 6] = [
    ("2500K", 2500),
    ("3000K", 3000),
    ("3500K", 3500),
    ("3800K", 3800),
    ("4500K", 4500),
    ("5000K", 5000),
];

const NIGHT_SCHED_OPTS: [(&str, (u8, u8)); 5] = [
    ("18–06", (18, 6)),
    ("19–06", (19, 6)),
    ("20–06", (20, 6)),
    ("21–07", (21, 7)),
    ("22–06", (22, 6)),
];

const READING_PRESET_OPTS: [(&str, ReadingPreset); 3] = [
    ("Kertas Hangat", ReadingPreset::WarmPaper),
    ("Sepia Klasik", ReadingPreset::Sepia),
    ("Redup Lembut", ReadingPreset::SoftFocus),
];

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Skala monitor, manajemen redup layar & sleep otomatis (baterai vs charging), serta perilaku touchpad.",
    ));

    // --- Display scale ---
    body.append(&section_heading("Display"));
    let mut display_blob = SettingsBlob::new();
    let output = primary_output();
    let initial_scale = current_scale(&output);

    let chips = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(2)
        .valign(Align::Center)
        .css_classes(["sp-chip-group"])
        .build();
    let mut chip_buttons: Vec<(f64, Button)> = Vec::new();
    for (label, scale) in SCALES {
        let btn = Button::builder()
            .label(label)
            .can_focus(false)
            .css_classes(["sp-chip"])
            .build();
        motion::set_class(&btn, "active", (scale - initial_scale).abs() < 0.01);
        chips.append(&btn);
        chip_buttons.push((scale, btn));
    }
    let chips_ref = Rc::new(chip_buttons);
    for (scale, btn) in chips_ref.iter() {
        let scale = *scale;
        let output_c = output.clone();
        let all = chips_ref.clone();
        btn.connect_clicked(move |_| {
            apply_scale(&output_c, scale);
            for (s, b) in all.iter() {
                motion::set_class(b, "active", (*s - scale).abs() < 0.01);
            }
        });
    }
    {
        let out_sync = output.clone();
        let all_sync = chips_ref.clone();
        ctx.on_sync(move |_| {
            let cur = current_scale(&out_sync);
            for (s, b) in all_sync.iter() {
                motion::set_class(b, "active", (*s - cur).abs() < 0.01);
            }
        });
    }

    let (r_scale, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Display",
            icon: "video-display-symbolic",
            title: "Skala Tampilan",
            desc: "Mengatur fractional scaling seluruh jendela & UI shell (disimpan ke config.toml Umbriel).",
            keywords: "display scale skala tampilan zoom dpi fractional text icon",
        },
        &chips,
    );
    display_blob.add_row(&r_scale);

    let out_pill = Label::builder()
        .label(format!("{output} • Aktif"))
        .css_classes(["sp-status-pill", "ok"])
        .build();
    let (r_out, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Display",
            icon: "computer-symbolic",
            title: "Output Utama",
            desc: "Konfigurasi ditulis otomatis ke ~/.config/umbriel/config.toml.",
            keywords: "display output monitor edp hdmi umbriel config",
        },
        &out_pill,
    );
    display_blob.add_row(&r_out);
    body.append(&display_blob.container);

    // --- Night Light & Mode Baca (hardware Wayland gamma LUT) ---
    body.append(&section_heading("Night Light & Mode Baca"));
    let mut filter_blob = SettingsBlob::new();

    let filter_status_pill = Label::builder()
        .css_classes(["sp-status-pill", "ok"])
        .build();
    let (r_filter_status, filter_status_desc) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Night Light & Mode Baca",
            icon: "weather-clear-night-symbolic",
            title: "Status Filter Layar",
            desc: "",
            keywords: "night light mode baca reading sepia kertas hangat filter cahaya biru gamma",
        },
        &filter_status_pill,
    );
    filter_blob.add_row(&r_filter_status);

    let sw_night = make_synced_switch(
        ctx,
        |s| s.night_light_enabled,
        |s, v| {
            s.night_light_enabled = v;
            if v {
                s.reading_mode_enabled = false;
            }
        },
    );
    let (r_night, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Night Light & Mode Baca",
            icon: "weather-clear-night-symbolic",
            title: "Night Light (Filter Cahaya Biru)",
            desc: "Menghangatkan warna layar secara halus via hardware gamma Wayland agar mata rileks di malam hari.",
            keywords: "night light cahaya biru hangat malam kelvin gamma wlsunset",
        },
        &sw_night,
    );
    filter_blob.add_row(&r_night);

    let night_temp_chips = make_chip_selector(
        ctx,
        &NIGHT_TEMP_OPTS,
        |s| nearest_u32(s.night_light_temp, &NIGHT_TEMP_OPTS),
        |s, v| s.night_light_temp = v,
    );
    let (r_night_temp, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Night Light & Mode Baca",
            icon: "display-brightness-symbolic",
            title: "Suhu Warna Night Light",
            desc: "Makin rendah (2500K–3500K) makin hangat dan redup cahaya birunya; 3800K–4500K lebih natural.",
            keywords: "night light suhu warna temperatur kelvin 2500k 3000k 3800k 4500k",
        },
        &night_temp_chips,
    );
    filter_blob.add_row(&r_night_temp);

    let sw_night_sched = make_synced_switch(
        ctx,
        |s| s.night_light_schedule,
        |s, v| s.night_light_schedule = v,
    );
    let (r_night_sched, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Night Light & Mode Baca",
            icon: "preferences-system-time-symbolic",
            title: "Jadwal Otomatis Malam",
            desc: "Aktifkan Night Light secara otomatis sesuai rentang jam malam tanpa perlu klik manual.",
            keywords: "night light jadwal schedule otomatis malam sunset jam",
        },
        &sw_night_sched,
    );
    filter_blob.add_row(&r_night_sched);

    let night_sched_chips = make_chip_selector(
        ctx,
        &NIGHT_SCHED_OPTS,
        |s| nearest_sched((s.night_light_start_hour, s.night_light_end_hour)),
        |s, (start_h, end_h)| {
            s.night_light_start_hour = start_h;
            s.night_light_end_hour = end_h;
        },
    );
    let (r_night_hours, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Night Light & Mode Baca",
            icon: "alarm-symbolic",
            title: "Rentang Jam Malam",
            desc: "Jam mulai dan berakhirnya jadwal otomatis Night Light.",
            keywords: "night light jam jadwal 18 19 20 21 06 07",
        },
        &night_sched_chips,
    );
    filter_blob.add_row(&r_night_hours);

    let sw_reading = make_synced_switch(
        ctx,
        |s| s.reading_mode_enabled,
        |s, v| s.reading_mode_enabled = v,
    );
    let (r_reading, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Night Light & Mode Baca",
            icon: "accessories-text-editor-symbolic",
            title: "Mode Baca (Reading Mode)",
            desc: "Melembutkan putih silau & menaikkan nuansa kertas matte untuk membaca PDF, artikel, atau Zotero berlama-lama.",
            keywords: "mode baca reading mode kertas sepia pdf zotero artikel mata nyaman",
        },
        &sw_reading,
    );
    filter_blob.add_row(&r_reading);

    let reading_chips = make_chip_selector(
        ctx,
        &READING_PRESET_OPTS,
        |s| s.reading_mode_preset,
        |s, v| s.reading_mode_preset = v,
    );
    let (r_reading_preset, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Night Light & Mode Baca",
            icon: "preferences-desktop-appearance-symbolic",
            title: "Profil Mode Baca",
            desc: "Kertas Hangat (~3300K matte), Sepia Klasik (~2750K), atau Redup Lembut (~4300K tanpa terlalu kuning).",
            keywords: "mode baca profil preset kertas hangat sepia klasik redup lembut",
        },
        &reading_chips,
    );
    filter_blob.add_row(&r_reading_preset);
    body.append(&filter_blob.container);

    let sync_filter_ui: Rc<dyn Fn(&crate::settings::Settings)> = {
        let pill = filter_status_pill.clone();
        let desc = filter_status_desc.clone();
        let row_hours = r_night_hours.clone();
        let sw_nl = sw_night.clone();
        let sw_rm = sw_reading.clone();
        Rc::new(move |s| {
            let (tag, detail) = screen_filter::describe_status(s);
            pill.set_label(tag);
            desc.set_label(&detail);
            desc.set_visible(true);
            row_hours.set_sensitive(s.night_light_schedule);
            if sw_nl.is_active() != s.night_light_enabled {
                sw_nl.set_active(s.night_light_enabled);
            }
            if sw_rm.is_active() != s.reading_mode_enabled {
                sw_rm.set_active(s.reading_mode_enabled);
            }
        })
    };
    sync_filter_ui(&ctx.state.borrow());
    {
        let f = sync_filter_ui.clone();
        ctx.on_sync(move |s| f(s));
    }
    for sw in [&sw_night, &sw_night_sched, &sw_reading] {
        let st = ctx.state.clone();
        let f = sync_filter_ui.clone();
        sw.connect_active_notify(move |_| {
            let st_c = st.clone();
            let f_c = f.clone();
            glib::idle_add_local_once(move || f_c(&st_c.borrow()));
        });
    }
    for container in [&night_temp_chips, &night_sched_chips, &reading_chips] {
        let mut child = container.first_child();
        while let Some(w) = child {
            if let Ok(btn) = w.clone().downcast::<Button>() {
                let st = ctx.state.clone();
                let f = sync_filter_ui.clone();
                btn.connect_clicked(move |_| f(&st.borrow()));
            }
            child = w.next_sibling();
        }
    }

    // --- Manajemen Layar & Daya (Dim Screen & Sleep: Charging vs On Battery) ---
    body.append(&section_heading("Manajemen Layar & Daya"));
    let mut power_general_blob = SettingsBlob::new();

    let power_status_pill = Label::builder()
        .css_classes(["sp-status-pill", "ok"])
        .build();
    let (r_power_status, power_status_desc) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Manajemen Layar & Daya",
            icon: "power-profile-balanced-symbolic",
            title: "Status Daya Saat Ini",
            desc: "",
            keywords: "daya power status baterai charging ac dim redup sleep layar",
        },
        &power_status_pill,
    );
    power_general_blob.add_row(&r_power_status);

    let sw_keep_awake = make_synced_switch(
        ctx,
        |s| s.keep_awake_on_charging,
        |s, v| s.keep_awake_on_charging = v,
    );
    let (r_keep_awake, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Manajemen Layar & Daya",
            icon: "battery-full-charging-symbolic",
            title: "Tetap Menyala Saat Mengisi Daya",
            desc: "Aktif: layar & sistem tetap menyala terus saat charging. Nonaktif: ikuti timer redup & sleep charging di bawah.",
            keywords: "keep awake tetap menyala charging cas ac tidur sleep dim redup",
        },
        &sw_keep_awake,
    );
    power_general_blob.add_row(&r_keep_awake);

    let dim_pct_chips = make_chip_selector(
        ctx,
        &DIM_PERCENT_OPTS,
        |s| nearest_u8(s.screen_dim_percent, &DIM_PERCENT_OPTS),
        |s, v| s.screen_dim_percent = v,
    );
    let (r_dim_pct, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Manajemen Layar & Daya",
            icon: "display-brightness-symbolic",
            title: "Kecerahan Saat Redup",
            desc: "Target kecerahan layar ketika timer redup aktif (tidak menerangkan jika layar sudah lebih gelap).",
            keywords: "dim redup brightness kecerahan layar persen",
        },
        &dim_pct_chips,
    );
    power_general_blob.add_row(&r_dim_pct);
    body.append(&power_general_blob.container);

    // --- Mode Mengisi Daya (Charging / AC) ---
    body.append(&section_heading("Saat Mengisi Daya (Charging / AC)"));
    let mut charging_blob = SettingsBlob::new();

    let dim_chg_chips = make_chip_selector(
        ctx,
        &DIM_CHARGING_OPTS,
        |s| nearest_u32(s.screen_dim_charging_secs, &DIM_CHARGING_OPTS),
        |s, v| s.screen_dim_charging_secs = v,
    );
    let (r_dim_chg, dim_chg_desc) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Saat Mengisi Daya (Charging / AC)",
            icon: "display-brightness-symbolic",
            title: "Redup Layar (Charging)",
            desc: "Batas waktu tidak aktif sebelum layar meredup saat terhubung ke charger.",
            keywords: "dim redup layar charging ac cas timeout durasi",
        },
        &dim_chg_chips,
    );
    charging_blob.add_row(&r_dim_chg);

    let sleep_chg_chips = make_chip_selector(
        ctx,
        &SLEEP_CHARGING_OPTS,
        |s| nearest_u32(s.screen_sleep_charging_secs, &SLEEP_CHARGING_OPTS),
        |s, v| s.screen_sleep_charging_secs = v,
    );
    let (r_sleep_chg, sleep_chg_desc) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Saat Mengisi Daya (Charging / AC)",
            icon: "weather-clear-night-symbolic",
            title: "Sleep / Tidur (Charging)",
            desc:
                "Batas waktu tidak aktif sebelum sistem masuk mode sleep saat terhubung ke charger.",
            keywords: "sleep tidur suspend charging ac cas timeout durasi",
        },
        &sleep_chg_chips,
    );
    charging_blob.add_row(&r_sleep_chg);
    body.append(&charging_blob.container);

    // --- Mode Baterai (On Battery) ---
    body.append(&section_heading("Saat Menggunakan Baterai (On Battery)"));
    let mut battery_blob = SettingsBlob::new();

    let dim_bat_chips = make_chip_selector(
        ctx,
        &DIM_BATTERY_OPTS,
        |s| nearest_u32(s.screen_dim_battery_secs, &DIM_BATTERY_OPTS),
        |s, v| s.screen_dim_battery_secs = v,
    );
    let (r_dim_bat, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Saat Menggunakan Baterai (On Battery)",
            icon: "battery-good-symbolic",
            title: "Redup Layar (Baterai)",
            desc: "Batas waktu tidak aktif sebelum layar meredup saat menggunakan daya baterai.",
            keywords: "dim redup layar baterai battery timeout durasi hemat daya",
        },
        &dim_bat_chips,
    );
    battery_blob.add_row(&r_dim_bat);

    let sleep_bat_chips = make_chip_selector(
        ctx,
        &SLEEP_BATTERY_OPTS,
        |s| nearest_u32(s.screen_sleep_battery_secs, &SLEEP_BATTERY_OPTS),
        |s, v| s.screen_sleep_battery_secs = v,
    );
    let (r_sleep_bat, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Saat Menggunakan Baterai (On Battery)",
            icon: "weather-clear-night-symbolic",
            title: "Sleep / Tidur (Baterai)",
            desc: "Batas waktu tidak aktif sebelum sistem masuk mode sleep saat menggunakan daya baterai.",
            keywords: "sleep tidur suspend baterai battery timeout durasi hemat daya",
        },
        &sleep_bat_chips,
    );
    battery_blob.add_row(&r_sleep_bat);
    body.append(&battery_blob.container);

    // Sinkronkan status live daya + sensitivitas baris charging saat keep_awake_on_charging berubah
    let sync_power_ui: Rc<dyn Fn(&crate::settings::Settings)> = {
        let pill = power_status_pill.clone();
        let desc = power_status_desc.clone();
        let row_dim = r_dim_chg.clone();
        let row_slp = r_sleep_chg.clone();
        let d_desc = dim_chg_desc.clone();
        let s_desc = sleep_chg_desc.clone();
        Rc::new(move |s| {
            let mode = idle::current_power_mode();
            pill.set_label(mode.label());
            let policy = idle::describe_effective_policy(s, mode);
            desc.set_label(&format!("Kebijakan aktif: {policy}"));
            desc.set_visible(true);

            let timers_active = !s.keep_awake_on_charging;
            row_dim.set_sensitive(timers_active);
            row_slp.set_sensitive(timers_active);
            if timers_active {
                d_desc.set_label(
                    "Batas waktu tidak aktif sebelum layar meredup saat terhubung ke charger.",
                );
                s_desc.set_label(
                    "Batas waktu tidak aktif sebelum sistem masuk mode sleep saat terhubung ke charger.",
                );
            } else {
                d_desc.set_label(
                    "Diabaikan sementara karena opsi Tetap Menyala Saat Mengisi Daya sedang aktif.",
                );
                s_desc.set_label(
                    "Diabaikan sementara karena opsi Tetap Menyala Saat Mengisi Daya sedang aktif.",
                );
            }
        })
    };

    sync_power_ui(&ctx.state.borrow());
    {
        let f = sync_power_ui.clone();
        ctx.on_sync(move |s| f(s));
    }
    // Perbarui UI status & sensitivitas segera saat pengguna mengubah toggle / chip di halaman ini
    {
        let st = ctx.state.clone();
        let f = sync_power_ui.clone();
        sw_keep_awake.connect_active_notify(move |_| {
            let st_c = st.clone();
            let f_c = f.clone();
            glib::idle_add_local_once(move || f_c(&st_c.borrow()));
        });
    }
    for container in [
        &dim_pct_chips,
        &dim_chg_chips,
        &sleep_chg_chips,
        &dim_bat_chips,
        &sleep_bat_chips,
    ] {
        let mut child = container.first_child();
        while let Some(w) = child {
            if let Ok(btn) = w.clone().downcast::<Button>() {
                let st = ctx.state.clone();
                let f = sync_power_ui.clone();
                btn.connect_clicked(move |_| {
                    f(&st.borrow());
                });
            }
            child = w.next_sibling();
        }
    }

    // --- Touchpad ---
    body.append(&section_heading("Touchpad"));
    let mut input_blob = SettingsBlob::new();

    let sw_scroll = Switch::builder()
        .active(read_umbriel_bool("input.touchpad.natural_scroll", true))
        .can_focus(false)
        .valign(Align::Center)
        .css_classes(["settings-switch"])
        .build();
    sw_scroll.connect_state_set(|_, state| {
        apply_umbriel_bool("input.touchpad", "natural_scroll", state);
        glib::Propagation::Proceed
    });
    {
        let sw = sw_scroll.clone();
        ctx.on_sync(move |_| {
            let want = read_umbriel_bool("input.touchpad.natural_scroll", true);
            if sw.is_active() != want {
                sw.set_active(want);
            }
        });
    }
    let (r_scroll, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Touchpad",
            icon: "input-touchpad-symbolic",
            title: "Natural Scroll",
            desc: "Aktif: konten mengikuti arah jari (seperti layar sentuh). Nonaktif: arah scroll tradisional.",
            keywords: "touchpad natural scroll gulir arah jari",
        },
        &sw_scroll,
    );
    input_blob.add_row(&r_scroll);

    let sw_tap = Switch::builder()
        .active(read_umbriel_bool("input.touchpad.tap", true))
        .can_focus(false)
        .valign(Align::Center)
        .css_classes(["settings-switch"])
        .build();
    sw_tap.connect_state_set(|_, state| {
        apply_umbriel_bool("input.touchpad", "tap", state);
        glib::Propagation::Proceed
    });
    {
        let sw = sw_tap.clone();
        ctx.on_sync(move |_| {
            let want = read_umbriel_bool("input.touchpad.tap", true);
            if sw.is_active() != want {
                sw.set_active(want);
            }
        });
    }
    let (r_tap, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Touchpad",
            icon: "input-mouse-symbolic",
            title: "Ketuk untuk Klik (Tap-to-Click)",
            desc: "Ketuk 1 jari untuk klik kiri dan 2 jari untuk klik kanan tanpa menekan fisik touchpad.",
            keywords: "touchpad tap click klik kanan dua jari",
        },
        &sw_tap,
    );
    input_blob.add_row(&r_tap);
    body.append(&input_blob.container);

    scroller
}

fn umbriel_config_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join(".config/umbriel/config.toml")
}

fn primary_output() -> String {
    if let Ok(out) = Command::new("umbriel").arg("outputs").output() {
        let text = String::from_utf8_lossy(&out.stdout);
        if let Some(first) = text.lines().next() {
            if let Some(name) = first.split_whitespace().next() {
                return name.to_string();
            }
        }
    }
    "eDP-1".to_string()
}

fn is_hyprland() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

fn current_scale(output: &str) -> f64 {
    if is_hyprland() {
        if let Ok(out) = Command::new("hyprctl").args(["-j", "monitors"]).output() {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                if let Some(scale) = v[0]["scale"].as_f64() {
                    return scale;
                }
            }
        }
        return 1.0;
    }
    let Ok(text) = std::fs::read_to_string(umbriel_config_path()) else {
        return 1.0;
    };
    let header = format!("[output.{output}]");
    let mut in_section = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_section = l == header;
            continue;
        }
        if in_section {
            if let Some(v) = l.strip_prefix("scale") {
                if let Some((_, val)) = v.split_once('=') {
                    if let Ok(s) = val.trim().parse::<f64>() {
                        return s;
                    }
                }
            }
        }
    }
    1.0
}

fn read_umbriel_bool(full_key: &str, default_val: bool) -> bool {
    if let Ok(out) = Command::new("umbriel")
        .args(["config", "get", full_key])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        match text.trim() {
            "true" => return true,
            "false" => return false,
            _ => {}
        }
    }
    default_val
}

fn apply_scale(output: &str, scale: f64) {
    let out_name = output.to_string();
    thread::spawn(move || {
        if is_hyprland() {
            let _ = Command::new("hyprctl")
                .args([
                    "eval",
                    &format!(
                        "hl.monitor({{ output = \"{out_name}\", mode = \"preferred\", position = \"auto\", scale = {scale} }})"
                    ),
                ])
                .output();
            if let Ok(home) = std::env::var("HOME") {
                let path = PathBuf::from(home).join(".config/hypr/hyprland.lua");
                if let Ok(text) = std::fs::read_to_string(&path) {
                    let mut out = String::new();
                    for line in text.lines() {
                        if line.trim_start().starts_with("scale") && line.contains('=') {
                            out.push_str(&format!("    scale    = {scale},\n"));
                        } else {
                            out.push_str(line);
                            out.push('\n');
                        }
                    }
                    let _ = std::fs::write(&path, out);
                }
            }
            return;
        }
        set_toml_key(&format!("output.{out_name}"), "scale", &format!("{scale}"));
    });
}

fn apply_umbriel_bool(section: &str, key: &str, enabled: bool) {
    let sec = section.to_string();
    let k = key.to_string();
    let val = if enabled { "true" } else { "false" };
    thread::spawn(move || {
        let full = format!("{sec}.{k}");
        let _ = Command::new("umbriel")
            .args(["config", "set", &full, val])
            .output();
        set_toml_key(&sec, &k, val);
    });
}

/// Tulis/ubah satu key di section TOML config Umbriel, mempertahankan isi lain.
fn set_toml_key(section: &str, key: &str, value: &str) {
    let path = umbriel_config_path();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let header = format!("[{section}]");
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let mut section_idx: Option<usize> = None;
    let mut key_idx: Option<usize> = None;
    let mut in_section = false;
    for (i, line) in lines.iter().enumerate() {
        let l = line.trim();
        if l.starts_with('[') {
            in_section = l == header;
            if in_section {
                section_idx = Some(i);
            }
            continue;
        }
        if in_section && l.starts_with(key) {
            let after = l[key.len()..].trim_start();
            if after.starts_with('=') {
                key_idx = Some(i);
                break;
            }
        }
    }
    let entry = format!("{key} = {value}");
    if let Some(ki) = key_idx {
        lines[ki] = entry;
    } else if let Some(si) = section_idx {
        lines.insert(si + 1, entry);
    } else {
        if !lines.last().is_none_or(|l| l.is_empty()) {
            lines.push(String::new());
        }
        lines.push(header);
        lines.push(entry);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    let _ = std::fs::write(&path, out);
}

fn nearest_u32(val: u32, opts: &[(&str, u32)]) -> u32 {
    opts.iter()
        .map(|&(_, v)| v)
        .min_by_key(|&v| v.abs_diff(val))
        .unwrap_or(0)
}

fn nearest_u8(val: u8, opts: &[(&str, u8)]) -> u8 {
    opts.iter()
        .map(|&(_, v)| v)
        .min_by_key(|&v| v.abs_diff(val))
        .unwrap_or(15)
}

fn nearest_sched(pair: (u8, u8)) -> (u8, u8) {
    NIGHT_SCHED_OPTS
        .iter()
        .map(|&(_, p)| p)
        .min_by_key(|&(s, e)| s.abs_diff(pair.0) as u16 + e.abs_diff(pair.1) as u16)
        .unwrap_or((19, 6))
}
