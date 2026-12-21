use super::row::{
    build_row, make_action_button, make_tab_page, section_heading, tab_header, RowSpec,
    SettingsBlob, SettingsCtx,
};
use crate::settings::Settings;
use gtk::prelude::*;
use gtk::{glib, Label, ScrolledWindow};
use std::cell::Cell;
use std::rc::Rc;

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
        if let Some(dir) = Settings::config_file_path().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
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

    // Reset Pengaturan (konfirmasi 2 klik aman)
    body.append(&section_heading("Pemulihan"));
    let mut reset_blob = SettingsBlob::new();

    let armed = Rc::new(Cell::new(false));
    let reset_btn = make_action_button("view-refresh-symbolic", "Reset Semua", "sp-btn-danger");
    {
        let ctx_r = ctx.clone();
        let armed_c = armed.clone();
        let btn_c = reset_btn.clone();
        reset_btn.connect_clicked(move |_| {
            if !armed_c.get() {
                armed_c.set(true);
                if let Some(box_child) = btn_c.child().and_then(|w| w.downcast::<gtk::Box>().ok()) {
                    if let Some(lbl) = box_child.last_child().and_then(|w| w.downcast::<Label>().ok()) {
                        lbl.set_label("Klik Lagi untuk Reset");
                    }
                }
                let a_timeout = armed_c.clone();
                let b_timeout = btn_c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || {
                    a_timeout.set(false);
                    if let Some(box_child) =
                        b_timeout.child().and_then(|w| w.downcast::<gtk::Box>().ok())
                    {
                        if let Some(lbl) =
                            box_child.last_child().and_then(|w| w.downcast::<Label>().ok())
                        {
                            lbl.set_label("Reset Semua");
                        }
                    }
                });
                return;
            }
            armed_c.set(false);
            if let Some(box_child) = btn_c.child().and_then(|w| w.downcast::<gtk::Box>().ok()) {
                if let Some(lbl) = box_child.last_child().and_then(|w| w.downcast::<Label>().ok()) {
                    lbl.set_label("Reset Semua");
                }
            }
            ctx_r.reset_all_to_default();
        });
    }

    let (r_reset, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Pemulihan",
            icon: "edit-undo-symbolic",
            title: "Kembalikan ke Pengaturan Bawaan",
            desc: "Mengembalikan tema Nord, tata letak bar/dock/launcher, dan opsi capture ke default.",
            keywords: "reset default restore kembalikan bawaan",
        },
        &reset_btn,
    );
    reset_blob.add_row(&r_reset);
    body.append(&reset_blob.container);

    scroller
}
