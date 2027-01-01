use super::row::{
    build_row, make_action_button, make_chip_selector, make_synced_switch, make_tab_page,
    section_heading, tab_header, RowSpec, SettingsBlob, SettingsCtx,
};
use crate::motion;
use crate::settings::LauncherStyle;
use gtk::prelude::*;
use gtk::{Align, Box, Button, Grid, Image, Label, Orientation, ScrolledWindow};
use std::rc::Rc;

pub const ID: &str = "launcher";
pub const TITLE: &str = "App Launcher";
pub const ICON: &str = "system-search-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Pilih 4 gaya App Launcher (Spotlight, Split Sidebar, Command Palette, Bento Grid), backdrop blur, dan perilaku peluncuran.",
    ));

    body.append(&section_heading(
        "Gaya App Launcher (Ctrl+1..4 saat terbuka)",
    ));
    let mut style_blob = SettingsBlob::new();
    let style_grid = Grid::builder()
        .column_homogeneous(true)
        .row_homogeneous(false)
        .column_spacing(10)
        .row_spacing(10)
        .css_classes(["sp-blob-pad"])
        .build();

    let cur_style = ctx.state.borrow().launcher_style;
    let mut style_btns: Vec<(LauncherStyle, Button)> = Vec::new();
    for (idx, st) in LauncherStyle::ALL.into_iter().enumerate() {
        let card_inner = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(6)
            .halign(Align::Fill)
            .valign(Align::Start)
            .build();

        let head = Box::new(Orientation::Horizontal, 8);
        head.set_valign(Align::Center);
        head.append(
            &Image::builder()
                .icon_name(st.icon())
                .pixel_size(16)
                .css_classes(["sp-row-icon-inline"])
                .build(),
        );
        head.append(
            &Label::builder()
                .label(st.label())
                .halign(Align::Start)
                .hexpand(true)
                .css_classes(["sp-row-title"])
                .build(),
        );
        head.append(
            &Label::builder()
                .label(st.badge())
                .css_classes(["sp-status-pill", "ok"])
                .build(),
        );

        let desc = Label::builder()
            .label(st.desc())
            .halign(Align::Start)
            .xalign(0.0)
            .wrap(true)
            .css_classes(["sp-row-desc"])
            .build();

        card_inner.append(&head);
        card_inner.append(&desc);

        let btn = Button::builder()
            .child(&card_inner)
            .can_focus(false)
            .hexpand(true)
            .css_classes(["sp-style-card"])
            .build();
        motion::set_class(&btn, "active", st == cur_style);

        style_grid.attach(&btn, (idx % 2) as i32, (idx / 2) as i32, 1, 1);
        style_btns.push((st, btn));
    }

    let style_btns_rc = Rc::new(style_btns);
    for &(st, ref btn) in style_btns_rc.iter() {
        let ctx_c = ctx.clone();
        let all = style_btns_rc.clone();
        btn.connect_clicked(move |_| {
            ctx_c.update(|s| s.launcher_style = st);
            for &(other, ref b) in all.iter() {
                motion::set_class(b, "active", other == st);
            }
        });
    }
    {
        let all = style_btns_rc.clone();
        ctx.on_sync(move |s| {
            for &(st, ref b) in all.iter() {
                motion::set_class(b, "active", st == s.launcher_style);
            }
        });
    }
    style_blob.add_widget(&style_grid);
    body.append(&style_blob.container);

    body.append(&section_heading("Grid & Tampilan"));
    let mut grid_blob = SettingsBlob::new();

    let cols_chips = make_chip_selector(
        ctx,
        &[("5 Kolom", 5), ("6 Kolom", 6), ("7 Kolom", 7)],
        |s| s.launcher_cols,
        |s, cols| s.launcher_cols = cols,
    );
    let (r_cols, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Grid & Tampilan",
            icon: "view-grid-symbolic",
            title: "Jumlah Kolom Spotlight",
            desc: "Mengatur jumlah ikon per baris pada gaya Fullscreen Spotlight (V1).",
            keywords: "launcher kolom grid spotlight macos launchpad app apps",
        },
        &cols_chips,
    );
    grid_blob.add_row(&r_cols);

    let sw_blur = make_synced_switch(
        ctx,
        |s| s.launcher_blur_backdrop,
        |s, v| s.launcher_blur_backdrop = v,
    );
    let (r_blur, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Grid & Tampilan",
            icon: "weather-fog-symbolic",
            title: "Blur Backdrop Wallpaper",
            desc: "Lapisi latar belakang launcher dengan tekstur wallpaper yang di-blur halus.",
            keywords: "launcher blur backdrop overview wallpaper background",
        },
        &sw_blur,
    );
    grid_blob.add_row(&r_blur);

    body.append(&grid_blob.container);

    body.append(&section_heading("Perilaku"));
    let mut beh_blob = SettingsBlob::new();

    let sw_close = make_synced_switch(
        ctx,
        |s| s.launcher_close_on_launch,
        |s, v| s.launcher_close_on_launch = v,
    );
    let (r_close, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku",
            icon: "system-run-symbolic",
            title: "Tutup Setelah Meluncurkan Aplikasi",
            desc: "Otomatis menutup App Launcher saat aplikasi dipilih atau ditekan Enter.",
            keywords: "launcher tutup close launch open aplikasi",
        },
        &sw_close,
    );
    beh_blob.add_row(&r_close);

    let open_btn = make_action_button("view-app-grid-symbolic", "Buka Launcher", "sp-btn-primary");
    {
        let open_l = ctx.open_launcher.clone();
        let close_s = ctx.close_settings.clone();
        open_btn.connect_clicked(move |_| {
            close_s();
            open_l();
        });
    }
    let (r_test, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku",
            icon: "media-playback-start-symbolic",
            title: "Pratinjau App Launcher",
            desc: "Buka App Launcher langsung untuk mencoba gaya yang dipilih (tekan Ctrl+1..4 untuk berganti gaya live).",
            keywords: "launcher buka test preview shortcut mod spotlight sidebar palette bento",
        },
        &open_btn,
    );
    beh_blob.add_row(&r_test);

    let sw_ov = make_synced_switch(ctx, |s| s.overview_custom, |s, v| s.overview_custom = v);
    let (r_ov, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku",
            icon: "view-grid-symbolic",
            title: "Overview Live Custom DawnShell",
            desc: "Alt+Tab membuka overview custom. Mati: Alt+Tab jatuh ke overview bawaan Umbriel (juga di Win+Tab / Mod+O).",
            keywords: "overview live custom umbriel alt tab win tab workspace",
        },
        &sw_ov,
    );
    beh_blob.add_row(&r_ov);

    body.append(&beh_blob.container);

    scroller
}
