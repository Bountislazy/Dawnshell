use super::row::{
    build_row, make_action_button, make_tab_page, section_heading, tab_header, RowSpec,
    SettingsBlob, SettingsCtx,
};
use crate::cloud::{self, CloudConfig, SyncEvent, SyncMode};
use crate::motion;
use gtk::glib;
use gtk::prelude::*;
use gtk::{Align, Box, Button, Entry, Label, Orientation, ScrolledWindow};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

pub const ID: &str = "cloud";
pub const TITLE: &str = "Cloud Backup";
pub const ICON: &str = "folder-remote-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    let state = Rc::new(RefCell::new(cloud::load_config()));

    body.append(&tab_header(
        TITLE,
        "Backup & sinkronisasi folder pilihan Anda langsung ke Google Drive via rclone (0% RAM saat idle).",
    ));

    // 1. Akun Google Drive
    body.append(&section_heading("Akun Google Drive"));
    let mut acct_blob = SettingsBlob::new();

    let status_lbl = Label::builder()
        .label("")
        .halign(Align::End)
        .css_classes(["sp-row-desc"])
        .build();

    let btn_row = Box::new(Orientation::Horizontal, 8);
    let login_btn = make_action_button(
        "network-workgroup-symbolic",
        "Hubungkan",
        "sp-action-btn",
    );
    let sync_btn = make_action_button("emblem-synchronizing-symbolic", "Sync Sekarang", "sp-action-btn");
    btn_row.append(&login_btn);
    btn_row.append(&sync_btn);

    let (r_acct, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Akun Google Drive",
            icon: "folder-remote-symbolic",
            title: "Status Koneksi",
            desc: "Login menggunakan OAuth resmi browser (token disimpan aman di ~/.config/rclone/rclone.conf).",
            keywords: "cloud google drive gdrive rclone login oauth backup",
        },
        &btn_row,
    );
    acct_blob.add_row(&r_acct);

    let (r_status, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Akun Google Drive",
            icon: "emblem-default-symbolic",
            title: "Status Terakhir",
            desc: "Kondisi rclone dan hasil sinkronisasi terakhir.",
            keywords: "cloud status sync terakhir",
        },
        &status_lbl,
    );
    acct_blob.add_row(&r_status);
    body.append(&acct_blob.container);

    // 2. Pengaturan Backup
    body.append(&section_heading("Mode & Jadwal"));
    let mut opt_blob = SettingsBlob::new();

    let mode_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .build();
    let mode_btns: Rc<RefCell<Vec<(SyncMode, Button)>>> = Rc::new(RefCell::new(Vec::new()));
    for mode in [SyncMode::Copy, SyncMode::Sync, SyncMode::Bisync] {
        let btn = Button::builder()
            .label(mode.label())
            .can_focus(false)
            .css_classes(["sp-chip"])
            .build();
        motion::set_class(&btn, "active", state.borrow().mode == mode);
        let st = state.clone();
        let mbs = mode_btns.clone();
        btn.connect_clicked(move |_| {
            {
                let mut c = st.borrow_mut();
                c.mode = mode;
                cloud::save_config(&c);
            }
            for (m, b) in mbs.borrow().iter() {
                motion::set_class(b, "active", *m == mode);
            }
        });
        mode_row.append(&btn);
        mode_btns.borrow_mut().push((mode, btn));
    }
    let (r_mode, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Mode & Jadwal",
            icon: "preferences-system-symbolic",
            title: "Mode Sinkronisasi",
            desc: "Copy: backup aman 1 arah • Sync: mirror • Bisync: 2 arah seperti OneDrive.",
            keywords: "cloud mode copy sync bisync mirror onedrive",
        },
        &mode_row,
    );
    opt_blob.add_row(&r_mode);

    let int_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .build();
    let int_btns: Rc<RefCell<Vec<(u32, Button)>>> = Rc::new(RefCell::new(Vec::new()));
    for (lbl, mins) in [("Manual", 0u32), ("15m", 15), ("30m", 30), ("1j", 60)] {
        let btn = Button::builder()
            .label(lbl)
            .can_focus(false)
            .css_classes(["sp-chip"])
            .build();
        motion::set_class(&btn, "active", state.borrow().interval_mins == mins);
        let st = state.clone();
        let ibs = int_btns.clone();
        btn.connect_clicked(move |_| {
            {
                let mut c = st.borrow_mut();
                c.interval_mins = mins;
                cloud::save_config(&c);
            }
            for (v, b) in ibs.borrow().iter() {
                motion::set_class(b, "active", *v == mins);
            }
        });
        int_row.append(&btn);
        int_btns.borrow_mut().push((mins, btn));
    }
    let (r_int, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Mode & Jadwal",
            icon: "preferences-system-time-symbolic",
            title: "Jadwal Otomatis",
            desc: "Interval backup otomatis di latar belakang (saat manual: 0% CPU).",
            keywords: "cloud jadwal interval otomatis timer",
        },
        &int_row,
    );
    opt_blob.add_row(&r_int);

    let dest_entry = Entry::builder()
        .text(state.borrow().remote_root.clone())
        .width_chars(20)
        .css_classes(["sp-entry"])
        .build();
    {
        let st = state.clone();
        dest_entry.connect_changed(move |e| {
            let mut c = st.borrow_mut();
            let v = e.text().trim().to_string();
            c.remote_root = if v.is_empty() {
                "DawnShell-Backup".to_string()
            } else {
                v
            };
            cloud::save_config(&c);
        });
    }
    let (r_dest, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Mode & Jadwal",
            icon: "folder-symbolic",
            title: "Folder Tujuan di Drive",
            desc: "Nama folder induk di Google Drive tempat seluruh backup disimpan.",
            keywords: "cloud folder tujuan gdrive",
        },
        &dest_entry,
    );
    opt_blob.add_row(&r_dest);
    body.append(&opt_blob.container);

    // 3. Daftar Folder Backup Pilihan User
    body.append(&section_heading("Folder yang Di-Backup"));
    let mut folder_blob = SettingsBlob::new();

    let add_box = Box::new(Orientation::Horizontal, 6);
    let path_entry = Entry::builder()
        .placeholder_text("/home/bagus/Documents atau /mnt/Windows/...")
        .width_chars(28)
        .css_classes(["sp-entry"])
        .build();
    let add_btn = make_action_button("list-add-symbolic", "Tambah", "sp-action-btn");
    add_box.append(&path_entry);
    add_box.append(&add_btn);

    let (r_add, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Folder yang Di-Backup",
            icon: "folder-new-symbolic",
            title: "Tambah Folder",
            desc: "Masukkan path folder lokal atau partisi Windows (/mnt/Windows/...) yang ingin di-backup.",
            keywords: "cloud tambah folder backup dokumen gambar windows",
        },
        &add_box,
    );
    folder_blob.add_row(&r_add);

    // Tombol pintas folder umum
    let quick_row = Box::new(Orientation::Horizontal, 6);
    let list_box = Box::new(Orientation::Vertical, 6);
    body.append(&folder_blob.container);
    body.append(&quick_row);
    body.append(&list_box);

    let refresh_status = {
        let sl = status_lbl.clone();
        let st = state.clone();
        let lb = login_btn.clone();
        Rc::new(move || {
            let installed = cloud::is_rclone_installed();
            let connected = installed && cloud::is_connected(&st.borrow().remote_name);
            let txt = if !installed {
                "rclone belum terpasang (sudo pacman -S rclone)".to_string()
            } else if !connected {
                "Belum terhubung — klik Hubungkan".to_string()
            } else if let Some(ref last) = st.borrow().last_status {
                last.clone()
            } else {
                format!("Terhubung ({}:)", st.borrow().remote_name)
            };
            sl.set_label(&txt);
            lb.set_label(if connected { "Putuskan" } else { "Hubungkan" });
        })
    };

    let rebuild_list = {
        let lb = list_box.clone();
        let st = state.clone();
        let ctx_c = ctx.clone();
        let sc_c = scroller.clone();
        type RebuildFn = Rc<RefCell<Option<Rc<dyn Fn()>>>>;
        let out_fn: RebuildFn = Rc::new(RefCell::new(None));
        let self_ref = out_fn.clone();
        let f: Rc<dyn Fn()> = Rc::new(move || {
            while let Some(c) = lb.first_child() {
                lb.remove(&c);
            }
            let folders = st.borrow().folders.clone();
            if folders.is_empty() {
                lb.append(
                    &Label::builder()
                        .label("Belum ada folder dipilih. Tambahkan folder di atas atau gunakan pintas cepat.")
                        .halign(Align::Start)
                        .css_classes(["sp-row-desc"])
                        .build(),
                );
                return;
            }
            let mut blob = SettingsBlob::new();
            for (idx, path) in folders.into_iter().enumerate() {
                let del_btn = make_action_button("user-trash-symbolic", "Hapus", "sp-action-btn");
                let st_d = st.clone();
                let sf = self_ref.clone();
                del_btn.connect_clicked(move |_| {
                    {
                        let mut c = st_d.borrow_mut();
                        if idx < c.folders.len() {
                            c.folders.remove(idx);
                            cloud::save_config(&c);
                        }
                    }
                    if let Some(ref r) = *sf.borrow() {
                        r();
                    }
                });
                let (row, _) = build_row(
                    &ctx_c,
                    &sc_c,
                    RowSpec {
                        tab_id: ID,
                        tab_title: TITLE,
                        section: "Folder yang Di-Backup",
                        icon: "folder-symbolic",
                        title: &path.clone(),
                        desc: "Aktif ikut dalam jadwal & sync manual.",
                        keywords: "cloud folder",
                    },
                    &del_btn,
                );
                blob.add_row(&row);
            }
            lb.append(&blob.container);
        });
        *out_fn.borrow_mut() = Some(f.clone());
        f
    };

    // Quick add presets
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/bagus".to_string());
    for (lbl, rel) in [
        ("+ Documents", "Documents"),
        ("+ Pictures", "Pictures"),
        ("+ Desktop", "Desktop"),
    ] {
        let p = PathBuf::from(&home).join(rel);
        let btn = Button::builder()
            .label(lbl)
            .can_focus(false)
            .css_classes(["sp-chip"])
            .build();
        let st = state.clone();
        let rl = rebuild_list.clone();
        btn.connect_clicked(move |_| {
            let s = p.to_string_lossy().to_string();
            let mut c = st.borrow_mut();
            if !c.folders.contains(&s) {
                c.folders.push(s);
                cloud::save_config(&c);
            }
            drop(c);
            rl();
        });
        quick_row.append(&btn);
    }

    // Add manual path
    {
        let st = state.clone();
        let pe = path_entry.clone();
        let rl = rebuild_list.clone();
        let sl = status_lbl.clone();
        add_btn.connect_clicked(move |_| {
            let raw = pe.text().trim().to_string();
            if raw.is_empty() {
                return;
            }
            let p = PathBuf::from(&raw);
            if !p.is_dir() {
                sl.set_label("Folder tidak ditemukan!");
                return;
            }
            {
                let mut c = st.borrow_mut();
                if !c.folders.contains(&raw) {
                    c.folders.push(raw);
                    cloud::save_config(&c);
                }
            }
            pe.set_text("");
            rl();
        });
    }

    // Login / Disconnect button
    {
        let st = state.clone();
        let sl = status_lbl.clone();
        let rs = refresh_status.clone();
        login_btn.connect_clicked(move |_| {
            let remote = st.borrow().remote_name.clone();
            if cloud::is_rclone_installed() && cloud::is_connected(&remote) {
                cloud::disconnect_remote(&remote);
                rs();
            } else {
                match cloud::launch_google_drive_login(&remote) {
                    Ok(()) => sl.set_label("Selesaikan login Google di browser/terminal..."),
                    Err(e) => sl.set_label(&e),
                }
            }
        });
    }

    // Sync now button
    {
        let st = state.clone();
        let sl = status_lbl.clone();
        let sb = sync_btn.clone();
        let rs = refresh_status.clone();
        sync_btn.connect_clicked(move |_| {
            let cfg: CloudConfig = st.borrow().clone();
            sb.set_sensitive(false);
            sl.set_label("Menyinkronkan ke Google Drive...");
            let rx = cloud::spawn_sync(cfg);
            let sl2 = sl.clone();
            let sb2 = sb.clone();
            let st2 = st.clone();
            let rs2 = rs.clone();
            glib::timeout_add_local(Duration::from_millis(120), move || match rx.try_recv() {
                Ok(SyncEvent::Started(n)) => {
                    sl2.set_label(&format!("Mengunggah {n} folder ke Google Drive..."));
                    glib::ControlFlow::Continue
                }
                Ok(SyncEvent::Finished { summary, .. }) => {
                    *st2.borrow_mut() = cloud::load_config();
                    sl2.set_label(&summary);
                    sb2.set_sensitive(true);
                    let _ = &rs2;
                    glib::ControlFlow::Break
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    sb2.set_sensitive(true);
                    glib::ControlFlow::Break
                }
            });
        });
    }

    refresh_status();
    rebuild_list();
    scroller
}
