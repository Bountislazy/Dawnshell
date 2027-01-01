use super::row::{
    build_row, make_action_button, make_chip_selector, make_tab_page, section_heading, tab_header,
    RowSpec, SettingsBlob, SettingsCtx,
};
use crate::settings::{LyricsAlign, LyricsScript};
use crate::widgets::desktop_widgets::WidgetKind;
use crate::widgets::heat_hold;
use gtk::prelude::*;
use gtk::{glib, Align, Box, Grid, Image, Label, Orientation, ScrolledWindow, Switch};
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub const ID: &str = "widgets";
pub const TITLE: &str = "Widget Desktop";
pub const ICON: &str = "view-grid-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Kelola 15 widget desktop interaktif langsung di layar utama melalui Redactor.",
    ));

    body.append(&section_heading("Visibilitas & Redactor"));
    let mut act_blob = SettingsBlob::new();

    let sw_enabled = Switch::builder()
        .active(read_widgets_enabled())
        .can_focus(false)
        .valign(Align::Center)
        .css_classes(["settings-switch"])
        .build();
    sw_enabled.connect_state_set(|_, active| {
        spawn_self(&["widgets", if active { "on" } else { "off" }]);
        glib::Propagation::Proceed
    });
    {
        let sw = sw_enabled.clone();
        ctx.on_sync(move |_| {
            let want = read_widgets_enabled();
            if sw.is_active() != want {
                sw.set_active(want);
            }
        });
    }
    let (r_vis, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Visibilitas & Redactor",
            icon: "view-reveal-symbolic",
            title: "Tampilkan Widget Desktop",
            desc: "Aktifkan lapisan widget di desktop. Widget interaktif (Tasks, Focus, Media, Catatan) dapat langsung diklik tanpa membuka Redactor.",
            keywords: "widget desktop tampil aktif visible on off",
        },
        &sw_enabled,
    );
    act_blob.add_row(&r_vis);

    let script_opts: Vec<(&str, LyricsScript)> =
        LyricsScript::ALL.iter().map(|s| (s.label(), *s)).collect();
    let script_chips = make_chip_selector(
        ctx,
        &script_opts,
        |s| s.lyrics_script,
        |s, v| s.lyrics_script = v,
    );
    let (r_lyrics, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Visibilitas & Redactor",
            icon: "audio-x-generic-symbolic",
            title: "Skrip Lirik Tersinkron (Aeri / LRCLIB)",
            desc: "Pilih tampilan Kanji/Asli, Romaji, atau keduanya untuk widget lirik transparan & popup musik.",
            keywords: "lirik lyrics kanji romaji romanji aeri ytm transparan skrip",
        },
        &script_chips,
    );
    act_blob.add_row(&r_lyrics);

    let align_opts: Vec<(&str, LyricsAlign)> =
        LyricsAlign::ALL.iter().map(|a| (a.label(), *a)).collect();
    let align_chips = make_chip_selector(
        ctx,
        &align_opts,
        |s| s.lyrics_align,
        |s, v| s.lyrics_align = v,
    );
    let (r_align, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Visibilitas & Redactor",
            icon: "format-justify-center-symbolic",
            title: "Perataan Teks Lirik",
            desc: "Atur teks lirik desktop menjadi rata kiri, rata tengah, atau rata kanan. Jumlah baris mengikuti tinggi widget.",
            keywords: "lirik align rata kiri tengah kanan left center right",
        },
        &align_chips,
    );
    act_blob.add_row(&r_align);

    let edit_btn = make_action_button("document-edit-symbolic", "Buka Redactor", "sp-btn-primary");
    {
        let ctx_edit = ctx.clone();
        edit_btn.connect_clicked(move |_| {
            (ctx_edit.close_settings)();
            spawn_self(&["widgets"]);
        });
    }
    let (r_edit, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Visibilitas & Redactor",
            icon: "document-edit-symbolic",
            title: "Atur, Geser & Resize di Redactor",
            desc: "Tambah widget baru, seret tepi untuk ubah ukuran, ganti gaya, atur urutan layer, atau putar sudut 15°.",
            keywords: "widget redactor desktop edit geser tambah hapus resize putar",
        },
        &edit_btn,
    );
    act_blob.add_row(&r_edit);

    let preset_btn = make_action_button("view-grid-symbolic", "Terapkan Preset", "sp-btn");
    {
        let ctx_p = ctx.clone();
        let sw = sw_enabled.clone();
        preset_btn.connect_clicked(move |_| {
            sw.set_active(true);
            (ctx_p.close_settings)();
            spawn_self(&["widgets", "preset"]);
        });
    }
    let (r_preset, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Visibilitas & Redactor",
            icon: "starred-symbolic",
            title: "Preset Dashboard Lengkap",
            desc: "Pasang susunan siap pakai: Jam, System Hub, Quick Tasks, Now Playing, Cuaca, Focus Session, Kalender, Jaringan, & Synced Lyrics.",
            keywords: "widget preset dashboard lengkap mockup focus weather lyrics tasks media",
        },
        &preset_btn,
    );
    act_blob.add_row(&r_preset);

    let reset_btn = make_action_button("view-refresh-symbolic", "Tahan Reset", "sp-btn-danger");
    let reset_hold = heat_hold::wrap_button(&reset_btn, 900, 10.0, || {
        spawn_self(&["widgets", "reset"]);
    });
    let (r_reset, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Visibilitas & Redactor",
            icon: "edit-undo-symbolic",
            title: "Reset Susunan Minimal",
            desc: "Tahan ~1 detik untuk mengembalikan ke tata letak minimal (Jam, System Hub, Baterai).",
            keywords: "widget reset default posisi minimal",
        },
        &reset_hold,
    );
    act_blob.add_row(&r_reset);
    body.append(&act_blob.container);

    // Katalog widget yang tersedia di Redactor
    body.append(&section_heading("Widget Tersedia di Redactor"));
    let mut cat_blob = SettingsBlob::new();
    let grid = Grid::builder()
        .column_spacing(8)
        .row_spacing(8)
        .column_homogeneous(true)
        .css_classes(["sp-blob-pad"])
        .build();
    for (idx, kind) in WidgetKind::ALL.iter().copied().enumerate() {
        let chip = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .valign(Align::Center)
            .css_classes(if kind.is_interactive() {
                vec!["sp-widget-chip", "interactive"]
            } else {
                vec!["sp-widget-chip"]
            })
            .build();
        chip.append(
            &Image::builder()
                .icon_name(kind.icon())
                .pixel_size(14)
                .build(),
        );
        chip.append(
            &Label::builder()
                .label(kind.label())
                .halign(Align::Start)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build(),
        );
        grid.attach(&chip, (idx % 3) as i32, (idx / 3) as i32, 1, 1);
    }
    cat_blob.add_widget(&grid);
    body.append(&cat_blob.container);

    scroller
}

fn read_widgets_enabled() -> bool {
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".config"))
        });
    let Some(path) = base.map(|b| b.join("dawnshell/desktop-widgets.json")) else {
        return true;
    };
    let Ok(txt) = std::fs::read_to_string(path) else {
        return true;
    };
    serde_json::from_str::<serde_json::Value>(&txt)
        .ok()
        .and_then(|v| v.get("enabled").and_then(|e| e.as_bool()))
        .unwrap_or(true)
}

fn spawn_self(args: &[&str]) {
    let exe = std::env::current_exe().ok();
    let spawned = exe.as_deref().is_some_and(|p| {
        Command::new(p)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
    });
    if !spawned {
        let _ = Command::new("dawnshell-ctl")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}
