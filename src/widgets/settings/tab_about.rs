use super::row::{
    build_row, make_action_button, make_tab_page, section_heading, tab_header, RowSpec,
    SettingsBlob, SettingsCtx,
};
use crate::settings::Settings;
use crate::widgets::heat_hold;
use gtk::prelude::*;
use gtk::{Label, ScrolledWindow};

pub const ID: &str = "about";
pub const TITLE: &str = "Tentang";
pub const ICON: &str = "help-about-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Informasi arsitektur DawnShell, file konfigurasi, dan pemulihan pengaturan.",
    ));

    body.append(&section_heading("Ringkasan Shell"));
    let mut info_blob = SettingsBlob::new();

    let lbl_ver = Label::builder()
        .label(format!("v{}", env!("CARGO_PKG_VERSION")))
        .css_classes(["sp-theme-badge"])
        .build();
    let (r_shell, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Ringkasan Shell",
            icon: "computer-symbolic",
            title: "DawnShell (GTK4 + Layer Shell)",
            desc: "Shell modular ringan di atas compositor Wayland Umbriel.",
            keywords: "about tentang dawnshell versi version umbriel gtk4",
        },
        &lbl_ver,
    );
    info_blob.add_row(&r_shell);

    let cfg_path = Settings::config_file_path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "~/.config/dawnshell/settings.json".to_string());
    let open_cfg_btn = make_action_button("folder-open-symbolic", "Buka Folder", "sp-btn");
    open_cfg_btn.connect_clicked(|_| {
        if let Some(dir) =
            Settings::config_file_path().and_then(|p| p.parent().map(|d| d.to_path_buf()))
        {
            let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
        }
    });
    let (r_cfg, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Ringkasan Shell",
            icon: "document-properties-symbolic",
            title: "Lokasi Konfigurasi",
            desc: &cfg_path,
            keywords: "config json settings file path lokasi",
        },
        &open_cfg_btn,
    );
    info_blob.add_row(&r_cfg);

    body.append(&info_blob.container);

    // Reset Pengaturan (tekan-tahan HeatHold ala iNiR ~1s agar tidak kepencet tidak sengaja)
    body.append(&section_heading("Pemulihan"));
    let mut reset_blob = SettingsBlob::new();

    let reset_btn = make_action_button(
        "view-refresh-symbolic",
        "Tahan untuk Reset",
        "sp-btn-danger",
    );
    let ctx_r = ctx.clone();
    let reset_hold = heat_hold::wrap_button(&reset_btn, 1000, 9.0, move || {
        ctx_r.reset_all_to_default();
    });

    let (r_reset, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Pemulihan",
            icon: "edit-undo-symbolic",
            title: "Kembalikan ke Pengaturan Bawaan",
            desc: "Tekan dan tahan ~1 detik untuk mengembalikan seluruh pengaturan ke default.",
            keywords: "reset default restore kembalikan bawaan tahan",
        },
        &reset_hold,
    );
    reset_blob.add_row(&r_reset);
    body.append(&reset_blob.container);

    scroller
}
