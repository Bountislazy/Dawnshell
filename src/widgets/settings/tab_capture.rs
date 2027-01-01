use super::row::{
    build_row, make_action_button, make_icon_action_button, make_synced_switch, make_tab_page,
    pick_folder, section_heading, tab_header, RowSpec, SettingsBlob, SettingsCtx,
};
use crate::capture;
use crate::motion;
use crate::settings::Settings;
use gtk::prelude::*;
use gtk::{Align, Box, Label, Orientation, ScrolledWindow};
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub const ID: &str = "capture";
pub const TITLE: &str = "Screenshot & Rekam";
pub const ICON: &str = "camera-photo-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Atur perilaku setelah tangkap layar, default audio rekaman, folder penyimpanan, dan cek tool sistem.",
    ));

    // 1. Perilaku Tangkap & Review
    body.append(&section_heading("Perilaku Screenshot & Rekam"));
    let mut cap_blob = SettingsBlob::new();

    let sw_copy = make_synced_switch(ctx, |s| s.capture_auto_copy, |s, v| s.capture_auto_copy = v);
    let (r_copy, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku Screenshot & Rekam",
            icon: "edit-copy-symbolic",
            title: "Salin Otomatis ke Clipboard",
            desc: "Salin hasil PNG ke clipboard (wl-copy) tepat setelah screenshot diambil.",
            keywords: "capture screenshot clipboard wl-copy salin otomatis",
        },
        &sw_copy,
    );
    cap_blob.add_row(&r_copy);

    let sw_rev = make_synced_switch(
        ctx,
        |s| s.capture_show_review,
        |s, v| s.capture_show_review = v,
    );
    let (r_rev, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku Screenshot & Rekam",
            icon: "image-x-generic-symbolic",
            title: "Buka Modal Review Otomatis",
            desc: "Tampilkan jendela preview dengan aksi Salin, Simpan, Anotasi, OCR, dan Scan QR setelah menangkap.",
            keywords: "capture review modal preview ocr qr anotasi",
        },
        &sw_rev,
    );
    cap_blob.add_row(&r_rev);

    let sw_int = make_synced_switch(
        ctx,
        |s| s.capture_default_audio_internal,
        |s, v| s.capture_default_audio_internal = v,
    );
    let (r_int, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku Screenshot & Rekam",
            icon: "audio-speakers-symbolic",
            title: "Audio Internal Aktif Secara Default",
            desc: "Status awal tombol audio sistem ketika membuka mode rekam video.",
            keywords: "record video audio internal sistem default",
        },
        &sw_int,
    );
    cap_blob.add_row(&r_int);

    let sw_mic = make_synced_switch(
        ctx,
        |s| s.capture_default_audio_mic,
        |s, v| s.capture_default_audio_mic = v,
    );
    let (r_mic, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Perilaku Screenshot & Rekam",
            icon: "audio-input-microphone-symbolic",
            title: "Mikrofon Aktif Secara Default",
            desc: "Status awal tombol mikrofon eksternal ketika membuka mode rekam video.",
            keywords: "record video mic mikrofon audio eksternal default",
        },
        &sw_mic,
    );
    cap_blob.add_row(&r_mic);

    body.append(&cap_blob.container);

    // 2. Folder Penyimpanan
    body.append(&section_heading("Folder Penyimpanan"));
    let mut dir_blob = SettingsBlob::new();

    // Screenshot folder
    let shot_btns = Box::new(Orientation::Horizontal, 6);
    let shot_open = make_icon_action_button("folder-open-symbolic", "Buka folder screenshot");
    let shot_reset =
        make_icon_action_button("view-refresh-symbolic", "Kembalikan ke folder default");
    let shot_pick = make_action_button("document-edit-symbolic", "Ubah", "sp-btn");
    shot_btns.append(&shot_open);
    shot_btns.append(&shot_reset);
    shot_btns.append(&shot_pick);

    let shot_desc = format!("Saat ini: {}", capture::screenshots_folder().display());
    let (r_shot_dir, shot_desc_lbl) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Folder Penyimpanan",
            icon: "folder-pictures-symbolic",
            title: "Folder Screenshot",
            desc: &shot_desc,
            keywords: "folder screenshot simpan pictures screenshots",
        },
        &shot_btns,
    );
    dir_blob.add_row(&r_shot_dir);

    // Recording folder
    let rec_btns = Box::new(Orientation::Horizontal, 6);
    let rec_open = make_icon_action_button("folder-open-symbolic", "Buka folder rekaman");
    let rec_reset =
        make_icon_action_button("view-refresh-symbolic", "Kembalikan ke folder default");
    let rec_pick = make_action_button("document-edit-symbolic", "Ubah", "sp-btn");
    rec_btns.append(&rec_open);
    rec_btns.append(&rec_reset);
    rec_btns.append(&rec_pick);

    let rec_desc = format!("Saat ini: {}", capture::recordings_folder().display());
    let (r_rec_dir, rec_desc_lbl) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Folder Penyimpanan",
            icon: "folder-videos-symbolic",
            title: "Folder Rekam Layar",
            desc: &rec_desc,
            keywords: "folder video recordings rekam simpan",
        },
        &rec_btns,
    );
    dir_blob.add_row(&r_rec_dir);

    let open_cap_btn =
        make_action_button("camera-photo-symbolic", "Buka Capture", "sp-btn-primary");
    {
        let open_cap = ctx.open_capture.clone();
        let close_set = ctx.close_settings.clone();
        open_cap_btn.connect_clicked(move |_| {
            close_set();
            open_cap();
        });
    }
    let (r_launch_cap, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Folder Penyimpanan",
            icon: "media-record-symbolic",
            title: "Luncurkan Overlay Capture",
            desc: "Buka toolbar tangkap layar & rekam video bergaya Serpantinum sekarang.",
            keywords: "capture buka overlay screenshot rekam",
        },
        &open_cap_btn,
    );
    dir_blob.add_row(&r_launch_cap);

    body.append(&dir_blob.container);

    // Wiring tombol folder
    shot_open.connect_clicked(|_| open_dir_in_manager(capture::screenshots_folder()));
    rec_open.connect_clicked(|_| open_dir_in_manager(capture::recordings_folder()));

    {
        let ctx_c = ctx.clone();
        let lbl = shot_desc_lbl.clone();
        shot_pick.connect_clicked(move |_| {
            let ctx2 = ctx_c.clone();
            let lbl2 = lbl.clone();
            pick_folder(
                &ctx_c.window,
                "Pilih Folder Screenshot",
                Some(capture::screenshots_folder()),
                move |path| {
                    let s_path = path.to_string_lossy().to_string();
                    ctx2.update(|s| s.capture_screenshots_dir = Some(s_path));
                    lbl2.set_label(&format!(
                        "Saat ini: {}",
                        capture::screenshots_folder().display()
                    ));
                },
            );
        });
    }
    {
        let ctx_c = ctx.clone();
        let lbl = shot_desc_lbl.clone();
        shot_reset.connect_clicked(move |_| {
            ctx_c.update(|s| s.capture_screenshots_dir = None);
            lbl.set_label(&format!(
                "Saat ini: {}",
                capture::screenshots_folder().display()
            ));
        });
    }
    {
        let ctx_c = ctx.clone();
        let lbl = rec_desc_lbl.clone();
        rec_pick.connect_clicked(move |_| {
            let ctx2 = ctx_c.clone();
            let lbl2 = lbl.clone();
            pick_folder(
                &ctx_c.window,
                "Pilih Folder Rekam Layar",
                Some(capture::recordings_folder()),
                move |path| {
                    let s_path = path.to_string_lossy().to_string();
                    ctx2.update(|s| s.capture_recordings_dir = Some(s_path));
                    lbl2.set_label(&format!(
                        "Saat ini: {}",
                        capture::recordings_folder().display()
                    ));
                },
            );
        });
    }
    {
        let ctx_c = ctx.clone();
        let lbl = rec_desc_lbl.clone();
        rec_reset.connect_clicked(move |_| {
            ctx_c.update(|s| s.capture_recordings_dir = None);
            lbl.set_label(&format!(
                "Saat ini: {}",
                capture::recordings_folder().display()
            ));
        });
    }

    // 3. Status Ketersediaan Tool Backend Nyata
    body.append(&section_heading("Status Tool Sistem"));
    let mut tools_blob = SettingsBlob::new();
    let tools_box = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(0)
        .hexpand(true)
        .build();
    tools_blob.add_widget(&tools_box);
    body.append(&tools_blob.container);

    refresh_tools_list(&tools_box);

    let tools_sync = tools_box;
    let shot_sync = shot_desc_lbl;
    let rec_sync = rec_desc_lbl;
    ctx.on_sync(move |_: &Settings| {
        shot_sync.set_label(&format!(
            "Saat ini: {}",
            capture::screenshots_folder().display()
        ));
        rec_sync.set_label(&format!(
            "Saat ini: {}",
            capture::recordings_folder().display()
        ));
        refresh_tools_list(&tools_sync);
    });

    scroller
}

fn refresh_tools_list(container: &Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }

    let specs = [
        ("wl-copy", "Clipboard gambar & teks", "Wajib untuk salin"),
        ("zbarimg", "Scan QR Code", "Opsional (zbar)"),
        ("tesseract", "Ekstrak Teks (OCR)", "Opsional (tesseract)"),
        (
            "satty",
            "Anotasi eksternal (fallback: editor Cairo bawaan)",
            "Opsional",
        ),
        ("wf-recorder", "Perekam layar Wayland", "Untuk rekam layar"),
        (
            "gpu-screen-recorder",
            "Perekam layar akselerasi GPU",
            "Alternatif rekam",
        ),
        (
            "grim",
            "Tangkap frame Wayland (fallback: xdg-desktop-portal)",
            "Opsional",
        ),
    ];

    for (idx, (bin, role, note)) in specs.into_iter().enumerate() {
        if idx > 0 {
            container.append(
                &Box::builder()
                    .height_request(1)
                    .hexpand(true)
                    .css_classes(["sp-row-divider"])
                    .build(),
            );
        }

        let installed = capture::has_bin(bin);
        let row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .css_classes(["sp-row"])
            .build();

        let text_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(1)
            .hexpand(true)
            .build();
        text_col.append(
            &Label::builder()
                .label(bin)
                .halign(Align::Start)
                .css_classes(["sp-row-title"])
                .build(),
        );
        text_col.append(
            &Label::builder()
                .label(format!("{role} • {note}"))
                .halign(Align::Start)
                .css_classes(["sp-row-desc"])
                .build(),
        );

        let badge = Label::builder()
            .label(if installed { "Terpasang" } else { "Tidak Ada" })
            .valign(Align::Center)
            .css_classes(["sp-status-pill"])
            .build();
        motion::set_class(&badge, "ok", installed);

        row.append(&text_col);
        row.append(&badge);
        container.append(&row);
    }
}

fn open_dir_in_manager(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = Command::new("xdg-open")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}
