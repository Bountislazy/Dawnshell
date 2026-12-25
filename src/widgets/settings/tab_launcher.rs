use super::row::{
    build_row, make_action_button, make_chip_selector, make_synced_switch, make_tab_page,
    section_heading, tab_header, RowSpec, SettingsBlob, SettingsCtx,
};
use gtk::prelude::*;
use gtk::ScrolledWindow;

pub const ID: &str = "launcher";
pub const TITLE: &str = "App Launcher";
pub const ICON: &str = "system-search-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Sesuaikan grid aplikasi Launchpad, backdrop blur wallpaper, dan perilaku peluncuran.",
    ));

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
            title: "Jumlah Kolom Aplikasi",
            desc: "Mengatur berapa ikon per baris pada setiap halaman App Launcher.",
            keywords: "launcher kolom grid macos launchpad app apps",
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
            title: "Blur Backdrop Wallpaper (Niri Overview)",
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
            desc: "Buka App Launcher langsung untuk mencoba susunan grid saat ini.",
            keywords: "launcher buka test preview shortcut mod",
        },
        &open_btn,
    );
    beh_blob.add_row(&r_test);


    let sw_ov = make_synced_switch(ctx, |s| s.overview_custom, |s, v| s.overview_custom = v);
    let (r_ov, _) = build_row(ctx, &scroller, RowSpec {
        tab_id: ID, tab_title: TITLE, section: "Perilaku",
        icon: "view-grid-symbolic",
        title: "Overview Live Custom DawnShell",
        desc: "Alt+Tab membuka overview custom. Mati: Alt+Tab jatuh ke overview bawaan Umbriel (juga di Win+Tab / Mod+O).",
        keywords: "overview live custom umbriel alt tab win tab workspace",
    }, &sw_ov);
    beh_blob.add_row(&r_ov);

    body.append(&beh_blob.container);

    scroller
}
