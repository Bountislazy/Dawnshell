use super::row::{
    build_row, make_action_button, make_chip_selector, make_synced_switch, make_tab_page,
    section_heading, tab_header, RowSpec, SettingsBlob, SettingsCtx,
};
use gtk::prelude::*;
use gtk::ScrolledWindow;
use std::process::{Command, Stdio};

pub const ID: &str = "lockscreen";
pub const TITLE: &str = "Lockscreen";
pub const ICON: &str = "system-lock-screen-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Kustomisasi tampilan dan elemen widget pada Lockscreen bergaya Serpantinum.",
    ));

    // 1. Pratinjau & Aksi Cepat
    body.append(&section_heading("Pratinjau"));
    let mut act_blob = SettingsBlob::new();
    let preview_btn = make_action_button(
        "system-lock-screen-symbolic",
        "Uji Lockscreen",
        "sp-action-btn",
    );
    preview_btn.connect_clicked(|_| {
        let _ = Command::new("dawnshell-ctl")
            .arg("lock")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    });
    let (r_prev, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Pratinjau",
            icon: "system-lock-screen-symbolic",
            title: "Tampilkan Lockscreen Sekarang",
            desc: "Buka lockscreen untuk mencoba tampilan dan verifikasi password akun Anda.",
            keywords: "lockscreen kunci layar preview uji test",
        },
        &preview_btn,
    );
    act_blob.add_row(&r_prev);
    body.append(&act_blob.container);

    // 2. Elemen Widget (ala Redactor Serpantinum)
    body.append(&section_heading("Elemen Widget"));
    let mut elem_blob = SettingsBlob::new();

    let sw_avatar = make_synced_switch(
        ctx,
        |s| s.lock_show_avatar,
        |s, v| s.lock_show_avatar = v,
    );
    let (r_avatar, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Elemen Widget",
            icon: "avatar-default-symbolic",
            title: "Tampilkan Avatar Pengguna",
            desc: "Menampilkan foto profil bulat di kartu unlock.",
            keywords: "lockscreen avatar foto profil redactor",
        },
        &sw_avatar,
    );
    elem_blob.add_row(&r_avatar);

    let sw_date = make_synced_switch(ctx, |s| s.lock_show_date, |s, v| s.lock_show_date = v);
    let (r_date, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Elemen Widget",
            icon: "x-office-calendar-symbolic",
            title: "Tampilkan Tanggal",
            desc: "Menampilkan hari dan tanggal di bawah jam besar.",
            keywords: "lockscreen tanggal hari kalender redactor",
        },
        &sw_date,
    );
    elem_blob.add_row(&r_date);

    let sw_sec = make_synced_switch(
        ctx,
        |s| s.lock_show_seconds,
        |s, v| s.lock_show_seconds = v,
    );
    let (r_sec, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Elemen Widget",
            icon: "preferences-system-time-symbolic",
            title: "Tampilkan Detik Jam",
            desc: "Sertakan angka detik pada jam besar di layar kunci.",
            keywords: "lockscreen jam detik waktu",
        },
        &sw_sec,
    );
    elem_blob.add_row(&r_sec);

    let sw_bat = make_synced_switch(
        ctx,
        |s| s.lock_show_battery,
        |s, v| s.lock_show_battery = v,
    );
    let (r_bat, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Elemen Widget",
            icon: "battery-good-symbolic",
            title: "Tampilkan Status Baterai",
            desc: "Menampilkan badge persentase baterai di sudut kanan atas.",
            keywords: "lockscreen baterai daya status",
        },
        &sw_bat,
    );
    elem_blob.add_row(&r_bat);

    let sw_pwr = make_synced_switch(
        ctx,
        |s| s.lock_show_power,
        |s, v| s.lock_show_power = v,
    );
    let (r_pwr, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Elemen Widget",
            icon: "system-shutdown-symbolic",
            title: "Tampilkan Menu Power",
            desc: "Tombol Sleep, Restart, dan Shut down di sudut kanan bawah.",
            keywords: "lockscreen power shutdown restart sleep",
        },
        &sw_pwr,
    );
    elem_blob.add_row(&r_pwr);
    body.append(&elem_blob.container);

    // 3. Tampilan & Proporsi
    body.append(&section_heading("Tampilan"));
    let mut style_blob = SettingsBlob::new();

    let scale_chips = make_chip_selector(
        ctx,
        &[("80%", 80i32), ("100%", 100), ("120%", 120), ("140%", 140)],
        |s| (s.lock_clock_scale * 100.0).round() as i32,
        |s, v| s.lock_clock_scale = v as f32 / 100.0,
    );
    let (r_scale, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tampilan",
            icon: "zoom-in-symbolic",
            title: "Ukuran Jam",
            desc: "Skala jam utama di tengah layar kunci.",
            keywords: "lockscreen jam ukuran skala font",
        },
        &scale_chips,
    );
    style_blob.add_row(&r_scale);

    let dim_chips = make_chip_selector(
        ctx,
        &[("25%", 25i32), ("42%", 42), ("60%", 60), ("75%", 75)],
        |s| (s.lock_dim_opacity * 100.0).round() as i32,
        |s, v| s.lock_dim_opacity = v as f32 / 100.0,
    );
    let (r_dim, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tampilan",
            icon: "weather-clear-night-symbolic",
            title: "Kegelapan Latar",
            desc: "Tingkat redup wallpaper agar jam dan kartu unlock tetap jelas.",
            keywords: "lockscreen dim gelap transparansi opacity wallpaper",
        },
        &dim_chips,
    );
    style_blob.add_row(&r_dim);
    body.append(&style_blob.container);

    scroller
}
