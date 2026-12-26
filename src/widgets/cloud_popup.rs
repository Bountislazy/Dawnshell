use crate::cloud;
use crate::dropbox::{self, DropboxConfig};
use crate::gdrive;
use crate::nextcloud::{self, NextcloudConfig};
use gtk::prelude::*;
use gtk::{glib, Align, Box, Button, Entry, Label, Orientation, Stack};
use std::rc::Rc;
use std::time::Duration;

/// Widget backup: 3 platform (GDrive, NextCloud, Dropbox).
/// Belum terhubung -> form API key. Setelah key tersimpan & valid,
/// form hilang berganti tombol Sinkronkan Sekarang.
pub struct CloudPopup {
    pub content: Box,
    status_lbl: Label,
    #[allow(dead_code)]
    stack: Stack,
    pages: Rc<Vec<(&'static str, Box, Box)>>, // (id, form, sync)
}

fn entry(placeholder: &str, password: bool) -> Entry {
    Entry::builder()
        .placeholder_text(placeholder)
        .visibility(!password)
        .hexpand(true)
        .css_classes(["sp-search-pill"])
        .build()
}

fn hint(text: &str) -> Label {
    Label::builder().label(text).halign(Align::Start).wrap(true)
        .css_classes(["profile-sub"]).build()
}


fn info_block(tutorial: &str) -> (Button, Box) {
    let info_btn = Button::builder().label("Info").css_classes(["sp-chip"]).halign(Align::End).build();
    let info_box = Box::new(Orientation::Vertical, 8);
    info_box.append(&hint(tutorial));
    let close_btn = Button::builder().label("Tutup").css_classes(["sp-btn"]).halign(Align::End).build();
    info_box.append(&close_btn);
    info_box.set_visible(false);
    {
        let info_box_c = info_box.clone();
        let info_btn_c = info_btn.clone();
        info_btn.connect_clicked(move |_| {
            info_box_c.set_visible(true);
            info_btn_c.set_visible(false);
        });
    }
    {
        let info_box_c = info_box.clone();
        let info_btn_c = info_btn.clone();
        close_btn.connect_clicked(move |_| {
            info_box_c.set_visible(false);
            info_btn_c.set_visible(true);
        });
    }
    (info_btn, info_box)
}

impl CloudPopup {
    pub fn new() -> Self {
        let content = Box::new(Orientation::Vertical, 10);
        let title = Label::builder().label("Backup Cloud").halign(Align::Start)
            .css_classes(["profile-name"]).build();
        content.append(&title);

        // Pemilih platform
        let tab_row = Box::new(Orientation::Horizontal, 6);
        tab_row.add_css_class("sp-chip-group");
        let stack = Stack::new();
        stack.set_hhomogeneous(false);
        stack.set_vhomogeneous(false);

        let status_lbl = Label::builder().halign(Align::Start).wrap(true)
            .css_classes(["profile-sub"]).build();

        let mut pages: Vec<(&'static str, Box, Box)> = Vec::new();

        // ---------- GDrive ----------
        let (g_form, g_sync) = Self::gdrive_page(&status_lbl);
        pages.push(("gdrive", g_form, g_sync));
        // ---------- NextCloud ----------
        let (n_form, n_sync) = Self::nextcloud_page(&status_lbl);
        pages.push(("nextcloud", n_form, n_sync));
        // ---------- Dropbox ----------
        let (d_form, d_sync) = Self::dropbox_page(&status_lbl);
        pages.push(("dropbox", d_form, d_sync));

        let pages = Rc::new(pages);
        for (id, label) in [("gdrive", "GDrive"), ("nextcloud", "NextCloud"), ("dropbox", "Dropbox")] {
            let btn = Button::builder().label(label).css_classes(["sp-chip"]).build();
            if id == "gdrive" { btn.add_css_class("active"); }
            let stack_c = stack.clone();
            let tab_row_c = tab_row.clone();
            btn.connect_clicked(move |b| {
                stack_c.set_visible_child_name(id);
                let mut child = tab_row_c.first_child();
                while let Some(c) = child {
                    c.remove_css_class("active");
                    child = c.next_sibling();
                }
                b.add_css_class("active");
            });
            tab_row.append(&btn);
        }
        content.append(&tab_row);

        for (id, form, sync) in pages.iter() {
            let page = Box::new(Orientation::Vertical, 8);
            page.append(form);
            page.append(sync);
            stack.add_named(&page, Some(id));
        }
        content.append(&stack);
        content.append(&status_lbl);

        let this = Self { content, status_lbl, stack, pages };
        this.refresh();
        // Form <-> tombol sync berganti otomatis begitu key valid/tersimpan
        let pages_c = this.pages.clone();
        glib::timeout_add_local(Duration::from_millis(800), move || {
            let connected = [gdrive::is_logged_in(), nextcloud::is_configured(), dropbox::is_configured()];
            for ((_, form, sync), conn) in pages_c.iter().zip(connected) {
                form.set_visible(!conn);
                sync.set_visible(conn);
            }
            glib::ControlFlow::Continue
        });
        this
    }

    fn sync_page(on_sync: impl Fn(Label) + 'static, status: &Label, on_change: impl Fn() + 'static) -> Box {
        let sync_box = Box::new(Orientation::Vertical, 8);
        sync_box.append(&hint("Terhubung. API key tersimpan di shell."));
        let row = Box::new(Orientation::Horizontal, 8);
        let sync_btn = Button::builder().label("Sinkronkan Sekarang")
            .css_classes(["sp-btn-primary"]).hexpand(true).build();
        let change_btn = Button::builder().label("Ganti Key")
            .css_classes(["sp-btn"]).build();
        row.append(&sync_btn);
        row.append(&change_btn);
        sync_box.append(&row);
        let status_c = status.clone();
        let on_sync = Rc::new(on_sync);
        sync_btn.connect_clicked(move |_| on_sync(status_c.clone()));
        change_btn.connect_clicked(move |_| on_change());
        sync_box
    }

    fn gdrive_page(status: &Label) -> (Box, Box) {
        let form = Box::new(Orientation::Vertical, 8);
        let (info_btn, info_box) = info_block("Tutorial GDrive:\n1. Buka console.cloud.google.com, buat project.\n2. Aktifkan Google Drive API (APIs & Services > Library).\n3. OAuth consent screen: External, isi nama+email, Publish app.\n4. Credentials > Create OAuth client ID > Desktop app.\n5. Tempel Client ID & Secret di sini, isi link folder Drive tujuan bila ada.\n6. Klik Simpan & Login Google, setujui di browser.\n7. Menu berganti tombol Sinkronkan Sekarang.");
        form.append(&info_btn);
        form.append(&info_box);
        form.append(&hint("Login ke Google Cloud Console, buat OAuth client (Desktop), tempel Client ID & Secret, simpan, lalu login akun Google kamu."));
        let cfg = gdrive::load();
        let id_entry = entry("Client ID", false);
        id_entry.set_text(&cfg.client_id);
        let secret_entry = entry("Client Secret", true);
        secret_entry.set_text(&cfg.client_secret);
        form.append(&id_entry);
        form.append(&secret_entry);
        let folder_entry = entry("Link folder Drive tujuan (opsional)", false);
        if !cfg.folder_id.is_empty() {
            folder_entry.set_text(&format!("https://drive.google.com/drive/folders/{}", cfg.folder_id));
        }
        form.append(&folder_entry);
        let save_btn = Button::builder().label("Simpan & Login Google")
            .css_classes(["sp-btn-primary"]).build();
        form.append(&save_btn);
        {
            let status_c = status.clone();
            save_btn.connect_clicked(move |_| {
                let mut cfg = gdrive::load();
                cfg.client_id = id_entry.text().trim().to_string();
                cfg.client_secret = secret_entry.text().trim().to_string();
                let link = folder_entry.text().trim().to_string();
                cfg.folder_id = link
                    .split("/folders/")
                    .nth(1)
                    .map(|rest| rest.split(['?', '/']).next().unwrap_or("").to_string())
                    .unwrap_or(link);
                if cfg.client_id.is_empty() || cfg.client_secret.is_empty() {
                    status_c.set_label("Client ID dan Secret wajib diisi.");
                    return;
                }
                gdrive::save(&cfg);
                status_c.set_label("Membuka login Google di browser...");
                let rx = gdrive::spawn_login();
                let status2 = status_c.clone();
                glib::timeout_add_local(Duration::from_millis(400), move || match rx.try_recv() {
                    Ok(Ok(())) => { status2.set_label("GDrive terhubung. Menu berganti ke tombol sinkronisasi."); glib::ControlFlow::Break }
                    Ok(Err(e)) => { status2.set_label(&format!("Login GDrive gagal: {e}")); glib::ControlFlow::Break }
                    Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                    Err(_) => glib::ControlFlow::Break,
                });
            });
        }
        let sync = Self::sync_page(|status| {
            status.set_label("Menyinkronkan ke GDrive...");
            let cfg = cloud::load_config();
            let rx = gdrive::spawn_backup(cfg.folders.clone(), cfg.remote_root.clone());
            poll(rx, status);
        }, status, || {
            let mut cfg = gdrive::load();
            cfg.refresh_token.clear();
            gdrive::save(&cfg);
        });
        (form, sync)
    }

    fn nextcloud_page(status: &Label) -> (Box, Box) {
        let form = Box::new(Orientation::Vertical, 8);
        let (info_btn, info_box) = info_block("Tutorial NextCloud:\n1. Login ke Nextcloud kamu.\n2. Pengaturan > Keamanan > Perangkat & sesi > buat app password baru.\n3. Tempel alamat server (mis. https://cloud.contoh.com), username, dan app password di sini.\n4. Klik Simpan & Validasi.\n5. Bila valid, menu berganti tombol Sinkronkan Sekarang.");
        form.append(&info_btn);
        form.append(&info_box);
        form.append(&hint("Login ke Nextcloud kamu, buat app password (Pengaturan > Keamanan), lalu tempel di sini."));
        let cfg = nextcloud::load();
        let server = entry("Server, mis. https://cloud.contoh.com", false);
        server.set_text(&cfg.server);
        let user = entry("Username", false);
        user.set_text(&cfg.username);
        let pass = entry("App Password", true);
        pass.set_text(&cfg.app_password);
        form.append(&server);
        form.append(&user);
        form.append(&pass);
        let save_btn = Button::builder().label("Simpan & Validasi")
            .css_classes(["sp-btn-primary"]).build();
        form.append(&save_btn);
        {
            let status_c = status.clone();
            save_btn.connect_clicked(move |_| {
                let cfg = NextcloudConfig {
                    server: server.text().trim().to_string(),
                    username: user.text().trim().to_string(),
                    app_password: pass.text().trim().to_string(),
                };
                if cfg.server.is_empty() || cfg.username.is_empty() || cfg.app_password.is_empty() {
                    status_c.set_label("Server, username, dan app password wajib diisi.");
                    return;
                }
                status_c.set_label("Memvalidasi ke Nextcloud...");
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let res = nextcloud::validate(&cfg);
                    if res.is_ok() { nextcloud::save(&cfg); }
                    let _ = tx.send(res);
                });
                let status2 = status_c.clone();
                glib::timeout_add_local(Duration::from_millis(300), move || match rx.try_recv() {
                    Ok(Ok(())) => { status2.set_label("NextCloud terhubung. Menu berganti ke tombol sinkronisasi."); glib::ControlFlow::Break }
                    Ok(Err(e)) => { status2.set_label(&e); glib::ControlFlow::Break }
                    Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                    Err(_) => glib::ControlFlow::Break,
                });
            });
        }
        let sync = Self::sync_page(|status| {
            status.set_label("Menyinkronkan ke NextCloud...");
            let cfg = cloud::load_config();
            let rx = nextcloud::spawn_backup(cfg.folders.clone(), cfg.remote_root.clone());
            poll(rx, status);
        }, status, || {
            nextcloud::save(&NextcloudConfig::default());
        });
        (form, sync)
    }

    fn dropbox_page(status: &Label) -> (Box, Box) {
        let form = Box::new(Orientation::Vertical, 8);
        let (info_btn, info_box) = info_block("Tutorial Dropbox:\n1. Login ke dropbox.com/developers/apps, buat app (Scoped access, Full Dropbox).\n2. Tab Permissions: centang files.content.write dan files.metadata.read, lalu Submit.\n3. Tab Settings: klik Generate access token.\n4. Tempel token di sini, klik Simpan & Validasi.\n5. Bila valid, menu berganti tombol Sinkronkan Sekarang.");
        form.append(&info_btn);
        form.append(&info_box);
        form.append(&hint("Login ke dropbox.com/developers, buat app, generate access token, lalu tempel di sini."));
        let cfg = dropbox::load();
        let token = entry("Access Token Dropbox", true);
        token.set_text(&cfg.access_token);
        form.append(&token);
        let save_btn = Button::builder().label("Simpan & Validasi")
            .css_classes(["sp-btn-primary"]).build();
        form.append(&save_btn);
        {
            let status_c = status.clone();
            save_btn.connect_clicked(move |_| {
                let tok = token.text().trim().to_string();
                if tok.is_empty() {
                    status_c.set_label("Access token wajib diisi.");
                    return;
                }
                status_c.set_label("Memvalidasi ke Dropbox...");
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let res = dropbox::validate(&tok);
                    if res.is_ok() {
                        dropbox::save(&DropboxConfig { access_token: tok });
                    }
                    let _ = tx.send(res);
                });
                let status2 = status_c.clone();
                glib::timeout_add_local(Duration::from_millis(300), move || match rx.try_recv() {
                    Ok(Ok(email)) => { status2.set_label(&format!("Dropbox terhubung ({email}). Menu berganti ke tombol sinkronisasi.")); glib::ControlFlow::Break }
                    Ok(Err(e)) => { status2.set_label(&e); glib::ControlFlow::Break }
                    Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                    Err(_) => glib::ControlFlow::Break,
                });
            });
        }
        let sync = Self::sync_page(|status| {
            status.set_label("Menyinkronkan ke Dropbox...");
            let cfg = cloud::load_config();
            let rx = dropbox::spawn_backup(cfg.folders.clone(), cfg.remote_root.clone());
            poll(rx, status);
        }, status, || {
            dropbox::save(&DropboxConfig::default());
        });
        (form, sync)
    }

    pub fn refresh(&self) {
        let connected = [
            gdrive::is_logged_in(),
            nextcloud::is_configured(),
            dropbox::is_configured(),
        ];
        for ((_, form, sync), conn) in self.pages.iter().zip(connected) {
            form.set_visible(!conn);
            sync.set_visible(conn);
        }
        let cfg = cloud::load_config();
        let folders = if cfg.folders.is_empty() {
            "belum ada folder".to_string()
        } else {
            cfg.folders.join(", ")
        };
        self.status_lbl.set_label(&format!("Folder backup: {folders}"));
    }
}

fn poll(rx: std::sync::mpsc::Receiver<String>, status: Label) {
    glib::timeout_add_local(Duration::from_millis(400), move || match rx.try_recv() {
        Ok(summary) => { status.set_label(&summary); glib::ControlFlow::Break }
        Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        Err(_) => glib::ControlFlow::Break,
    });
}
