use super::row::{
    build_row, make_action_button, make_chip_selector, make_synced_switch, make_tab_page,
    section_heading, tab_header, RowSpec, SettingsBlob, SettingsCtx, ICON_BOX_SIZE,
};
use crate::settings::DockStyle;
use gtk::prelude::*;
use gtk::{Align, Box, Button, Image, Label, Orientation, ScrolledWindow};

pub const ID: &str = "dock";
pub const TITLE: &str = "Dock & Pin";
pub const ICON: &str = "view-app-grid-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Konfigurasi visibilitas, perilaku auto-hide, ukuran ikon, dan aplikasi ter-pin di Dock.",
    ));

    // 1. Perilaku & Ukuran Dock
    body.append(&section_heading("Perilaku Dock"));
    let mut dock_blob = SettingsBlob::new();

    let sw_vis = make_synced_switch(ctx, |s| s.dock_visible, |s, v| s.dock_visible = v);
    let (r_vis, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku Dock",
            icon: "view-more-horizontal-symbolic",
            title: "Tampilkan Dock",
            desc: "Tampilkan bilah dock aplikasi di bagian bawah layar.",
            keywords: "dock tampil visible taskbar panel bawah",
        },
        &sw_vis,
    );
    dock_blob.add_row(&r_vis);

    let sw_auto = make_synced_switch(ctx, |s| s.dock_auto_hide, |s, v| s.dock_auto_hide = v);
    let (r_auto, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku Dock",
            icon: "pan-down-symbolic",
            title: "Auto-hide saat Window Maximize",
            desc: "Dock turun otomatis ketika ada jendela maximized dan muncul kembali saat pointer menyentuh tepi bawah.",
            keywords: "dock autohide auto hide hover maximize",
        },
        &sw_auto,
    );
    dock_blob.add_row(&r_auto);

    let sw_run = make_synced_switch(ctx, |s| s.dock_show_running, |s, v| s.dock_show_running = v);
    let (r_run, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku Dock",
            icon: "window-new-symbolic",
            title: "Tampilkan Aplikasi Aktif / Minimized",
            desc: "Menampilkan ikon sementara di sisi kanan dock untuk aplikasi berjalan yang belum di-pin.",
            keywords: "dock running minimized active windows aplikasi aktif",
        },
        &sw_run,
    );
    dock_blob.add_row(&r_run);

    let size_chips = make_chip_selector(
        ctx,
        &[
            ("16px", 16),
            ("18px", 18),
            ("20px", 20),
            ("22px", 22),
            ("24px", 24),
            ("28px", 28),
            ("32px", 32),
        ],
        |s| s.dock_icon_size,
        |s, px| s.dock_icon_size = px,
    );
    let (r_size, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku Dock",
            icon: "zoom-in-symbolic",
            title: "Ukuran Ikon Dock",
            desc: "Sesuaikan ukuran ikon aplikasi di dock (pixel).",
            keywords: "dock size ukuran icon ikon pixel",
        },
        &size_chips,
    );
    dock_blob.add_row(&r_size);

    let scale_chips = make_chip_selector(
        ctx,
        &[
            ("60%", 0.6f32),
            ("70%", 0.7),
            ("80%", 0.8),
            ("90%", 0.9),
            ("100%", 1.0),
        ],
        |s| s.dock_scale,
        |s, v| s.dock_scale = v,
    );
    let (r_scale, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku Dock",
            icon: "zoom-out-symbolic",
            title: "Skala Dock",
            desc: "Mengecilkan keseluruhan dock (ikon, padding, dan tinggi) tanpa mengubah ukuran ikon dasar.",
            keywords: "dock scale skala kecil shrink ukuran",
        },
        &scale_chips,
    );
    dock_blob.add_row(&r_scale);

    let style_chips = make_chip_selector(
        ctx,
        &[
            (DockStyle::Classic.label(), DockStyle::Classic),
            (DockStyle::Glossy.label(), DockStyle::Glossy),
            (DockStyle::Pill.label(), DockStyle::Pill),
            (DockStyle::Glass.label(), DockStyle::Glass),
            (DockStyle::Minimal.label(), DockStyle::Minimal),
        ],
        |s| s.dock_style,
        |s, v| s.dock_style = v,
    );
    let (r_style, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku Dock",
            icon: "applications-graphics-symbolic",
            title: "Gaya Dock",
            desc: "Bentuk dock untuk semua tema: Klasik menempel, Glossy kilap macOS, Pill kapsul, Glass kaca, Minimal tanpa latar.",
            keywords: "dock gaya style glossy pill glass minimal tema macos",
        },
        &style_chips,
    );
    dock_blob.add_row(&r_style);

    body.append(&dock_blob.container);

    // 2. Manajer Aplikasi Ter-pin (`pinned_apps`)
    let pins_header_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .build();
    let pins_heading = section_heading("Aplikasi Ter-pin di Dock");
    pins_heading.set_hexpand(true);
    pins_heading.set_valign(Align::Center);
    let reset_pins_btn = make_action_button("view-refresh-symbolic", "Reset Default", "sp-btn");
    pins_header_row.append(&pins_heading);
    pins_header_row.append(&reset_pins_btn);
    body.append(&pins_header_row);

    let mut pins_blob = SettingsBlob::new();
    let pins_list = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(0)
        .hexpand(true)
        .build();
    pins_blob.add_widget(&pins_list);
    body.append(&pins_blob.container);

    rebuild_pins_list(&pins_list, ctx);

    {
        let ctx_r = ctx.clone();
        let list_r = pins_list.clone();
        reset_pins_btn.connect_clicked(move |_| {
            ctx_r.reset_default_pins();
            rebuild_pins_list(&list_r, &ctx_r);
        });
    }

    {
        let ctx_s = ctx.clone();
        let list_s = pins_list;
        ctx.on_sync(move |_| {
            rebuild_pins_list(&list_s, &ctx_s);
        });
    }

    scroller
}

fn rebuild_pins_list(list_box: &Box, ctx: &SettingsCtx) {
    while let Some(child) = list_box.first_child() {
        list_box.remove(&child);
    }

    let pinned = ctx.pinned_apps_snapshot();
    if pinned.is_empty() {
        let empty = Label::builder()
            .label("Belum ada aplikasi yang di-pin. Klik kanan aplikasi di App Launcher atau Dock lalu pilih 'Pin ke Dock'.")
            .halign(Align::Start)
            .wrap(true)
            .css_classes(["sp-row-desc", "sp-blob-pad"])
            .build();
        list_box.append(&empty);
        return;
    }

    for (idx, app) in pinned.into_iter().enumerate() {
        if idx > 0 {
            let div = Box::builder()
                .height_request(1)
                .hexpand(true)
                .css_classes(["sp-row-divider"])
                .build();
            list_box.append(&div);
        }

        let row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(14)
            .hexpand(true)
            .valign(Align::Center)
            .css_classes(["sp-row"])
            .build();

        let icon_wrap = Box::builder()
            .width_request(ICON_BOX_SIZE)
            .height_request(ICON_BOX_SIZE)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["sp-row-icon"])
            .build();
        let img = Image::builder()
            .icon_name(app.icon.as_deref().unwrap_or("application-x-executable"))
            .pixel_size(16)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .build();
        icon_wrap.append(&img);

        let text_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(1)
            .hexpand(true)
            .build();
        text_col.append(
            &Label::builder()
                .label(&app.name)
                .halign(Align::Start)
                .css_classes(["sp-row-title"])
                .build(),
        );
        text_col.append(
            &Label::builder()
                .label(format!("{} • {}", app.bin, app.app_id))
                .halign(Align::Start)
                .css_classes(["sp-row-desc"])
                .build(),
        );

        let unpin_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("list-remove-symbolic")
                    .pixel_size(14)
                    .build(),
            )
            .tooltip_text("Unpin dari Dock")
            .can_focus(false)
            .css_classes(["sp-btn"])
            .build();

        let ctx_u = ctx.clone();
        let app_id = app.app_id.clone();
        let list_u = list_box.clone();
        unpin_btn.connect_clicked(move |_| {
            ctx_u.unpin_app(&app_id);
            rebuild_pins_list(&list_u, &ctx_u);
        });

        row.append(&icon_wrap);
        row.append(&text_col);
        row.append(&unpin_btn);
        list_box.append(&row);
    }
}
