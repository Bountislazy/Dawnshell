use super::row::{
    build_row, make_chip_selector, make_synced_switch, make_tab_page, section_heading, tab_header,
    RowSpec, SettingsBlob, SettingsCtx,
};
use gtk::prelude::*;
use gtk::ScrolledWindow;

pub const ID: &str = "motion";
pub const TITLE: &str = "Animasi";
pub const ICON: &str = "preferences-desktop-appearance-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Atur kehalusan transisi antar popup, launcher, bar, dan dock.",
    ));

    body.append(&section_heading("Efek & Kecepatan"));
    let mut anim_blob = SettingsBlob::new();

    let sw_anim = make_synced_switch(ctx, |s| s.animations, |s, v| s.animations = v);
    let (r_anim, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Efek & Kecepatan",
            icon: "media-playback-start-symbolic",
            title: "Animasi Halus",
            desc: "Aktifkan transisi slide & fade ringan. Matikan untuk mode instan (reduced motion).",
            keywords: "animasi animations smooth reduced motion slide fade",
        },
        &sw_anim,
    );
    anim_blob.add_row(&r_anim);

    let speed_chips = make_chip_selector(
        ctx,
        &[
            ("0.5x", 0.50f32),
            ("0.75x", 0.75f32),
            ("1.0x", 1.00f32),
            ("1.5x", 1.50f32),
            ("2.0x", 2.00f32),
        ],
        |s| nearest_speed_preset(s.anim_speed),
        |s, v| s.anim_speed = v,
    );
    let (r_speed, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Efek & Kecepatan",
            icon: "power-profile-performance-symbolic",
            title: "Skala Kecepatan Animasi",
            desc: "0.75x lebih santai agar mudah diamati, 1.0x normal, 1.5x–2.0x lebih gesit.",
            keywords: "speed kecepatan durasi anim_speed lambat normal cepat",
        },
        &speed_chips,
    );
    anim_blob.add_row(&r_speed);

    body.append(&anim_blob.container);

    scroller
}

fn nearest_speed_preset(v: f32) -> f32 {
    const PRESETS: [f32; 5] = [0.5, 0.75, 1.0, 1.5, 2.0];
    PRESETS
        .into_iter()
        .min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs()))
        .unwrap_or(1.0)
}
