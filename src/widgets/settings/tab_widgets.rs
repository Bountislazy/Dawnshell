use super::row::{
    build_row, make_action_button, make_tab_page, section_heading, tab_header, RowSpec,
    SettingsBlob, SettingsCtx,
};
use gtk::prelude::*;
use gtk::ScrolledWindow;
use std::process::{Command, Stdio};

pub const ID: &str = "widgets";
pub const TITLE: &str = "Widget Desktop";
pub const ICON: &str = "view-grid-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Kelola widget native Rust bergaya Serpantinum langsung di layar utama.",
    ));

    body.append(&section_heading("Redactor"));
    let mut act_blob = SettingsBlob::new();

    let edit_btn = make_action_button(
        "document-edit-symbolic",
        "Buka Redactor",
        "sp-action-btn",
    );
    edit_btn.connect_clicked(|_| {
        let _ = Command::new("dawnshell-ctl")
            .arg("widgets")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    });
    let (r_edit, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Redactor",
            icon: "document-edit-symbolic",
            title: "Atur & Geser Widget Desktop",
            desc: "Buka mode edit untuk menambah, menggeser, mengganti gaya, atau menghapus widget.",
            keywords: "widget redactor desktop edit geser tambah hapus",
        },
        &edit_btn,
    );
    act_blob.add_row(&r_edit);

    let reset_btn = make_action_button("view-refresh-symbolic", "Reset", "sp-action-btn");
    reset_btn.connect_clicked(|_| {
        let _ = Command::new("dawnshell-ctl")
            .args(["widgets", "reset"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    });
    let (r_reset, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Redactor",
            icon: "view-refresh-symbolic",
            title: "Reset Susunan Default",
            desc: "Kembalikan posisi widget ke tata letak awal (Jam, CPU & RAM, Baterai).",
            keywords: "widget reset default posisi",
        },
        &reset_btn,
    );
    act_blob.add_row(&r_reset);
    body.append(&act_blob.container);

    scroller
}
