use super::row::{
    build_row, make_chip_selector, make_tab_page, section_heading, tab_header, RowSpec,
    SettingsBlob, SettingsCtx,
};
use crate::motion::IrisOrigin;
use crate::settings::AnimationPreset;
use gtk::prelude::*;
use gtk::{Align, Box, Label, Orientation, Scale, ScrolledWindow};
use std::cell::RefCell;
use std::rc::Rc;

pub const ID: &str = "motion";
pub const TITLE: &str = "Animasi";
pub const ICON: &str = "preferences-desktop-appearance-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Atur preset spring physics, Circular Iris Reveal, dan perlambatan global tanpa restart shell.",
    ));

    body.append(&section_heading("Preset Animasi"));
    let mut preset_blob = SettingsBlob::new();

    let preset_chips = make_chip_selector(
        ctx,
        &[
            ("Lengkap", AnimationPreset::Lengkap),
            ("Ringan", AnimationPreset::Ringan),
            ("Mati", AnimationPreset::Mati),
        ],
        |s| s.anim_preset,
        |s, v| {
            s.anim_preset = v;
            s.animations = v != AnimationPreset::Mati;
        },
    );
    let (r_preset, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Preset Animasi",
            icon: "media-playback-start-symbolic",
            title: "Preset Animasi",
            desc: "Lengkap: spring + iris reveal • Ringan: spring cepat tanpa iris • Mati: instan tanpa animasi.",
            keywords: "animasi preset lengkap ringan mati spring iris reduced motion",
        },
        &preset_chips,
    );
    preset_blob.add_row(&r_preset);

    let origin_chips = make_chip_selector(
        ctx,
        &[
            ("Kanan Atas", IrisOrigin::TopRight),
            ("Kiri Atas", IrisOrigin::TopLeft),
            ("Tengah", IrisOrigin::Center),
        ],
        |s| s.iris_origin,
        |s, v| s.iris_origin = v,
    );
    let (r_origin, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Preset Animasi",
            icon: "view-reveal-symbolic",
            title: "Asal Iris Reveal",
            desc: "Titik mulai lingkaran buka/tutup pada popup kartu dan App Launcher (aktif di preset Lengkap).",
            keywords: "iris reveal asal origin pojok kanan kiri atas tengah circular",
        },
        &origin_chips,
    );
    preset_blob.add_row(&r_origin);

    body.append(&preset_blob.container);

    body.append(&section_heading("Tempo & Perlambatan"));
    let mut tempo_blob = SettingsBlob::new();

    // Slider slowdown global 1.0x - 1.7x (default 1.0x; gaya Hakuspace 1.7x)
    let slowdown_wrap = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(10)
        .valign(Align::Center)
        .build();
    let init_sd = ctx.state.borrow().anim_slowdown.clamp(1.0, 1.7) as f64;
    let sd_scale = Scale::with_range(Orientation::Horizontal, 1.0, 1.7, 0.05);
    sd_scale.set_value(init_sd);
    sd_scale.set_width_request(156);
    sd_scale.set_draw_value(false);
    sd_scale.set_can_focus(false);
    sd_scale.add_css_class("sp-slider");

    let sd_val_lbl = Label::builder()
        .label(format!("{init_sd:.2}x"))
        .width_chars(5)
        .halign(Align::End)
        .css_classes(["sp-mono-val"])
        .build();
    slowdown_wrap.append(&sd_scale);
    slowdown_wrap.append(&sd_val_lbl);

    let sd_syncing = Rc::new(RefCell::new(false));
    {
        let ctx_c = ctx.clone();
        let lbl_c = sd_val_lbl.clone();
        let sync_c = sd_syncing.clone();
        sd_scale.connect_value_changed(move |sc| {
            let v = ((sc.value() * 20.0).round() / 20.0).clamp(1.0, 1.7) as f32;
            lbl_c.set_label(&format!("{v:.2}x"));
            if *sync_c.borrow() {
                return;
            }
            ctx_c.update(|s| s.anim_slowdown = v);
        });
    }
    {
        let sc_s = sd_scale.clone();
        let lbl_s = sd_val_lbl.clone();
        let sync_s = sd_syncing;
        ctx.on_sync(move |s| {
            let v = s.anim_slowdown.clamp(1.0, 1.7) as f64;
            if (sc_s.value() - v).abs() > 0.005 {
                *sync_s.borrow_mut() = true;
                sc_s.set_value(v);
                lbl_s.set_label(&format!("{v:.2}x"));
                *sync_s.borrow_mut() = false;
            }
        });
    }

    let (r_slowdown, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tempo & Perlambatan",
            icon: "power-profile-performance-symbolic",
            title: "Slowdown Global",
            desc: "1.00x standar responsif hingga 1.70x lebih sinematik (ala Hakuspace). Langsung berlaku tanpa restart.",
            keywords: "slowdown perlambatan kecepatan tempo durasi spring hakuspace",
        },
        &slowdown_wrap,
    );
    tempo_blob.add_row(&r_slowdown);

    body.append(&tempo_blob.container);

    scroller
}
