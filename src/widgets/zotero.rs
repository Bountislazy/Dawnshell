//! Widget Zotero: jembatan cepat DawnShell <-> Zotero <-> ONLYOFFICE.
//!
//! - Baca library langsung dari `~/Zotero/zotero.sqlite` (read-only, via CLI
//!   `sqlite3 -json`) di background thread — pencarian instan tanpa membuka
//!   aplikasi Zotero yang berat. Database tidak pernah ditulis dari shell.
//! - Tambah referensi dari DOI/ISBN/URL lewat konektor lokal Zotero
//!   (`http://127.0.0.1:23119/connector/saveItems`), jalur resmi yang sama
//!   dengan ekstensi browser. Zotero dijalankan otomatis bila belum jalan,
//!   karena plugin ONLYOFFICE mode lokal juga membutuhkannya.
//! - Salin sitasi APA sederhana, buka PDF lampiran, atau lompat ke item di
//!   Zotero (`zotero://select/...`). Sitasi footnote/bodynote + daftar pustaka
//!   otomatis di dokumen ditangani plugin Zotero resmi di ONLYOFFICE.
//! - Tampilan memakai variabel tema (`--surface`, `--accent`, dst.) sehingga
//!   menyesuaikan semua tema + matugen; mode macOS ditangani di `zotero.css`.

use crate::icons;
use gtk::prelude::*;
use gtk::{glib, Align, Box, Button, Entry, Label, Orientation, PolicyType, ScrolledWindow};
use std::cell::Cell;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
struct ZItem {
    key: String,
    item_type: String,
    title: String,
    creators: String,
    date: String,
    publication: String,
    doi: String,
    pdf_path: String,
}

impl ZItem {
    fn year(&self) -> String {
        self.date.chars().take(4).collect()
    }
    fn citation(&self) -> String {
        // Gaya dari Settings (tab Zotero & Ukuran); default APA.
        let style = std::env::var("HOME")
            .map(|h| format!("{h}/.config/dawnshell/settings.json"))
            .ok()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|v| {
                v.get("zotero_citation_style")
                    .and_then(|s| s.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "APA".to_string());
        if style == "Chicago" {
            let mut out = String::new();
            if !self.creators.is_empty() {
                out.push_str(&self.creators);
                out.push_str(". ");
            }
            out.push_str(&format!("\u{201c}{}.\u{201d}", self.title.trim_end_matches('.')));
            if !self.publication.is_empty() {
                out.push_str(&format!(" {}", self.publication));
            }
            let y = self.year();
            if y.len() == 4 {
                out.push_str(&format!(" ({y})"));
            }
            out.push('.');
            if !self.doi.is_empty() {
                out.push_str(&format!(" https://doi.org/{}", self.doi));
            }
            return out;
        }
        self.apa()
    }

    fn apa(&self) -> String {
        let mut s = String::new();
        if !self.creators.is_empty() {
            s.push_str(&self.creators);
            s.push(' ');
        }
        let y = self.year();
        if y.chars().all(|c| c.is_ascii_digit()) && y.len() == 4 {
            s.push_str(&format!("({y}). "));
        }
        s.push_str(&self.title);
        if !s.ends_with('.') {
            s.push('.');
        }
        if !self.publication.is_empty() {
            s.push_str(&format!(" {}.", self.publication));
        }
        if !self.doi.is_empty() {
            s.push_str(&format!(" https://doi.org/{}", self.doi));
        }
        s
    }
}

fn zotero_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home).join("Zotero")
}

/// Ambil item dari database Zotero (read-only). `query` kosong = terbaru.
fn fetch_items(query: &str) -> Vec<ZItem> {
    let db = zotero_dir().join("zotero.sqlite");
    if !db.exists() {
        return Vec::new();
    }
    let q = query.replace('\'', "''");
    let filter = if q.trim().is_empty() {
        String::new()
    } else {
        format!(
            "AND (title LIKE '%{q}%' OR creators LIKE '%{q}%' OR date LIKE '%{q}%')"
        )
    };
    let sql = format!(
        "SELECT key, item_type, title, creators, date, publication, doi, pdf_path FROM (\
         SELECT i.key AS key, t.typeName AS item_type, \
         (SELECT v.value FROM itemData d JOIN fields f ON f.fieldID=d.fieldID AND f.fieldName='title' \
          JOIN itemDataValues v ON v.valueID=d.valueID WHERE d.itemID=i.itemID) AS title, \
         COALESCE((SELECT group_concat(c.lastName, ', ') FROM itemCreators ic \
          JOIN creators c ON c.creatorID=ic.creatorID WHERE ic.itemID=i.itemID), '') AS creators, \
         COALESCE((SELECT v.value FROM itemData d JOIN fields f ON f.fieldID=d.fieldID AND f.fieldName='date' \
          JOIN itemDataValues v ON v.valueID=d.valueID WHERE d.itemID=i.itemID), '') AS date, \
         COALESCE((SELECT v.value FROM itemData d JOIN fields f ON f.fieldID=d.fieldID AND f.fieldName='publicationTitle' \
          JOIN itemDataValues v ON v.valueID=d.valueID WHERE d.itemID=i.itemID), '') AS publication, \
         COALESCE((SELECT v.value FROM itemData d JOIN fields f ON f.fieldID=d.fieldID AND f.fieldName='DOI' \
          JOIN itemDataValues v ON v.valueID=d.valueID WHERE d.itemID=i.itemID), '') AS doi, \
         COALESCE((SELECT ai.key || '/' || substr(a.path, 9) FROM itemAttachments a \
          JOIN items ai ON ai.itemID=a.itemID \
          WHERE a.parentItemID=i.itemID AND a.contentType='application/pdf' \
          AND a.path LIKE 'storage:%' LIMIT 1), '') AS pdf_path, \
         i.dateAdded AS added \
         FROM items i JOIN itemTypes t ON t.itemTypeID=i.itemTypeID \
         WHERE t.typeName NOT IN ('attachment','note','annotation') \
         AND i.itemID NOT IN (SELECT itemID FROM deletedItems)) \
         WHERE title IS NOT NULL {filter} ORDER BY added DESC LIMIT 30;"
    );
    let out = Command::new("sqlite3")
        .args(["-readonly", "-json"])
        .arg(&db)
        .arg(&sql)
        .output();
    let Ok(out) = out else { return Vec::new() };
    let text = String::from_utf8_lossy(&out.stdout);
    let Ok(rows) = serde_json::from_str::<Vec<serde_json::Value>>(&text) else {
        return Vec::new();
    };
    rows.iter()
        .map(|r| {
            let get = |k: &str| {
                r.get(k)
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string()
            };
            ZItem {
                key: get("key"),
                item_type: get("item_type"),
                title: get("title"),
                creators: get("creators"),
                date: get("date"),
                publication: get("publication"),
                doi: get("doi"),
                pdf_path: get("pdf_path"),
            }
        })
        .collect()
}

fn copy_to_clipboard(text: &str) {
    if let Ok(mut child) = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

fn open_detached(cmd: &str, arg: &str) {
    let _ = Command::new(cmd)
        .arg(arg)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Pastikan Zotero jalan (konektor lokal + plugin ONLYOFFICE membutuhkannya).
fn ensure_zotero_running() {
    let running = Command::new("pgrep")
        .args(["-x", "zotero"])
        .stdout(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !running {
        let _ = Command::new("zotero")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

/// Tambah referensi dari DOI / ISBN / URL lewat konektor lokal Zotero.
/// Mengembalikan pesan status untuk ditampilkan di card.
fn add_reference(input: &str) -> Result<String, String> {
    let input = input.trim().to_string();
    if input.is_empty() {
        return Err("Isi DOI, ISBN, atau URL dulu.".into());
    }
    ensure_zotero_running();
    // Tunggu konektor lokal siap (maks ~20 detik).
    let mut ready = false;
    for _ in 0..40 {
        let ok = Command::new("curl")
            .args(["-s", "-m", "2", "http://127.0.0.1:23119/connector/ping"])
            .output()
            .map(|o| o.status.success() && !o.stdout.is_empty())
            .unwrap_or(false);
        if ok {
            ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(500));
    }
    if !ready {
        return Err("Zotero belum siap — buka Zotero lalu coba lagi.".into());
    }

    let item = build_item(&input)?;
    let title = item
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("Referensi")
        .to_string();
    let payload = serde_json::json!({
        "sessionID": format!("dawnshell-{}", std::process::id()),
        "items": [item],
    });
    let mut child = Command::new("curl")
        .args([
            "-s",
            "-m",
            "15",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
            "http://127.0.0.1:23119/connector/saveItems",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.to_string().as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(format!("Ditambahkan ke Zotero: {title}"))
    } else {
        Err("Gagal menambahkan — cek Zotero.".into())
    }
}

/// Bangun item Zotero dari DOI (Crossref), ISBN (OpenLibrary), atau URL.
fn build_item(input: &str) -> Result<serde_json::Value, String> {
    let doi = input
        .trim()
        .trim_start_matches("https://doi.org/")
        .trim_start_matches("http://doi.org/")
        .trim_start_matches("doi:");
    if doi.starts_with("10.") && doi.contains('/') {
        let url = format!("https://api.crossref.org/works/{doi}");
        let out = Command::new("curl")
            .args(["-s", "-4", "-m", "15", &url])
            .output()
            .map_err(|e| e.to_string())?;
        let v: serde_json::Value =
            serde_json::from_slice(&out.stdout).map_err(|_| "DOI tidak ditemukan.".to_string())?;
        let m = &v["message"];
        let title = m["title"][0].as_str().unwrap_or_default().to_string();
        if title.is_empty() {
            return Err("DOI tidak ditemukan.".into());
        }
        let creators: Vec<serde_json::Value> = m["author"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|au| {
                        serde_json::json!({
                            "creatorType": "author",
                            "firstName": au["given"].as_str().unwrap_or_default(),
                            "lastName": au["family"].as_str().unwrap_or_default(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let year = m["issued"]["date-parts"][0][0]
            .as_i64()
            .map(|y| y.to_string())
            .unwrap_or_default();
        return Ok(serde_json::json!({
            "itemType": "journalArticle",
            "title": title,
            "creators": creators,
            "date": year,
            "publicationTitle": m["container-title"][0].as_str().unwrap_or_default(),
            "DOI": doi,
            "url": format!("https://doi.org/{doi}"),
        }));
    }
    let isbn: String = input.chars().filter(|c| c.is_ascii_digit() || *c == 'X').collect();
    if (isbn.len() == 10 || isbn.len() == 13) && !input.starts_with("http") {
        let url = format!("https://openlibrary.org/isbn/{isbn}.json");
        let out = Command::new("curl")
            .args(["-s", "-4", "-L", "-m", "15", &url])
            .output()
            .map_err(|e| e.to_string())?;
        let v: serde_json::Value =
            serde_json::from_slice(&out.stdout).map_err(|_| "ISBN tidak ditemukan.".to_string())?;
        let title = v["title"].as_str().unwrap_or_default().to_string();
        if title.is_empty() {
            return Err("ISBN tidak ditemukan.".into());
        }
        return Ok(serde_json::json!({
            "itemType": "book",
            "title": title,
            "creators": [],
            "date": v["publish_date"].as_str().unwrap_or_default(),
            "ISBN": isbn,
            "publisher": v["publishers"][0].as_str().unwrap_or_default(),
        }));
    }
    if input.starts_with("http://") || input.starts_with("https://") {
        return Ok(serde_json::json!({
            "itemType": "webpage",
            "title": input,
            "creators": [],
            "url": input,
            "accessDate": "CURRENT_TIMESTAMP",
        }));
    }
    Err("Format tidak dikenali — pakai DOI, ISBN, atau URL.".into())
}

pub struct ZoteroWidget {
    pub button: Button,
}

impl ZoteroWidget {
    pub fn new<F>(on_click: F) -> Self
    where
        F: Fn(&Button) + 'static,
    {
        let inner = Box::new(Orientation::Horizontal, 4);
        inner.append(&icons::image(
            &["zotero", "book"],
            "accessories-dictionary-symbolic",
            16,
        ));
        let button = Button::builder()
            .child(&inner)
            .tooltip_text("Zotero — cari & tambah referensi")
            .css_classes(["zotero-btn"])
            .build();
        button.connect_clicked(move |btn| on_click(btn));
        Self { button }
    }
}

pub struct ZoteroPopup {
    pub content: Box,
    list: Box,
    status: Label,
    search: Entry,
    gen: Rc<Cell<u64>>,
}

impl ZoteroPopup {
    pub fn new() -> Self {
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .css_classes(["zotero-popup"])
            .build();

        let header = Box::new(Orientation::Horizontal, 6);
        let title = Label::builder()
            .label("Zotero")
            .halign(Align::Start)
            .hexpand(true)
            .css_classes(["popup-title"])
            .build();
        header.append(&title);
        let open_btn = Button::builder()
            .label("Buka Zotero")
            .can_focus(false)
            .css_classes(["zotero-action-btn"])
            .build();
        open_btn.connect_clicked(|_| ensure_zotero_running());
        header.append(&open_btn);
        content.append(&header);

        let subtitle = Label::builder()
            .label("Cari referensi, salin sitasi, atau tambah dari DOI/ISBN/URL. Footnote & daftar pustaka otomatis lewat plugin Zotero di ONLYOFFICE.")
            .halign(Align::Start)
            .wrap(true)
            .css_classes(["zotero-subtitle"])
            .build();
        content.append(&subtitle);

        let search = Entry::builder()
            .placeholder_text("Cari judul, penulis, atau tahun…")
            .css_classes(["zotero-search"])
            .build();
        content.append(&search);

        let list = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(6)
            .build();
        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .height_request(340)
            .child(&list)
            .build();
        content.append(&scroll);

        let divider = Box::builder().css_classes(["zotero-divider"]).build();
        content.append(&divider);

        let add_row = Box::new(Orientation::Horizontal, 6);
        let add_entry = Entry::builder()
            .placeholder_text("Tempel DOI / ISBN / URL untuk menambah referensi…")
            .hexpand(true)
            .css_classes(["zotero-add-entry"])
            .build();
        let add_btn = Button::builder()
            .label("Tambah")
            .can_focus(false)
            .css_classes(["zotero-add-btn"])
            .build();
        add_row.append(&add_entry);
        add_row.append(&add_btn);
        content.append(&add_row);

        let status = Label::builder()
            .label("")
            .halign(Align::Start)
            .wrap(true)
            .css_classes(["zotero-status"])
            .build();
        content.append(&status);

        let popup = Rc::new(Self {
            content,
            list,
            status,
            search: search.clone(),
            gen: Rc::new(Cell::new(0)),
        });

        // Pencarian langsung (debounce ringan lewat generation counter).
        {
            let p = popup.clone();
            search.connect_changed(move |e| {
                let q = e.text().to_string();
                p.load(q);
            });
        }
        // Tambah referensi.
        {
            let p = popup.clone();
            let entry = add_entry.clone();
            let do_add = move || {
                let input = entry.text().to_string();
                if input.trim().is_empty() {
                    return;
                }
                p.set_status("Menambahkan ke Zotero…", "");
                let (tx, rx) = mpsc::channel::<Result<String, String>>();
                thread::spawn(move || {
                    let _ = tx.send(add_reference(&input));
                });
                let p2 = p.clone();
                let entry2 = entry.clone();
                glib::timeout_add_local(Duration::from_millis(300), move || {
                    match rx.try_recv() {
                        Ok(Ok(msg)) => {
                            p2.set_status(&msg, "ok");
                            entry2.set_text("");
                            p2.load(p2.search.text().to_string());
                            glib::ControlFlow::Break
                        }
                        Ok(Err(msg)) => {
                            p2.set_status(&msg, "err");
                            glib::ControlFlow::Break
                        }
                        Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                        Err(_) => glib::ControlFlow::Break,
                    }
                });
            };
            let do_add2 = do_add.clone();
            add_btn.connect_clicked(move |_| do_add2());
            add_entry.connect_activate(move |_| do_add());
        }

        popup.load(String::new());
        // Kembalikan kepemilikan: content/list/status/search adalah widget GTK
        // (refcounted), jadi aman dipindah keluar dari Rc.
        Rc::try_unwrap(popup).unwrap_or_else(|rc| Self {
            content: rc.content.clone(),
            list: rc.list.clone(),
            status: rc.status.clone(),
            search: rc.search.clone(),
            gen: rc.gen.clone(),
        })
    }

    fn set_status(&self, msg: &str, kind: &str) {
        self.status.set_text(msg);
        if kind.is_empty() {
            self.status.set_css_classes(&["zotero-status"]);
        } else {
            self.status.set_css_classes(&["zotero-status", kind]);
        }
    }

    pub fn refresh(&self) {
        self.load(self.search.text().to_string());
    }

    fn load(&self, query: String) {
        let gen = self.gen.get() + 1;
        self.gen.set(gen);
        let (tx, rx) = mpsc::channel::<Vec<ZItem>>();
        thread::spawn(move || {
            let _ = tx.send(fetch_items(&query));
        });
        let list = self.list.clone();
        let status = self.status.clone();
        let gen_cell = self.gen.clone();
        glib::timeout_add_local(Duration::from_millis(120), move || {
            if gen_cell.get() != gen {
                return glib::ControlFlow::Break;
            }
            match rx.try_recv() {
                Ok(items) => {
                    render_items(&list, &status, items);
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(_) => glib::ControlFlow::Break,
            }
        });
    }
}

fn render_items(list: &Box, status: &Label, items: Vec<ZItem>) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    if items.is_empty() {
        let lbl = Label::builder()
            .label("Tidak ada referensi yang cocok.")
            .halign(Align::Start)
            .css_classes(["zotero-subtitle"])
            .build();
        list.append(&lbl);
        return;
    }
    for item in items {
        let card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(3)
            .css_classes(["zotero-item"])
            .build();

        let top = Box::new(Orientation::Horizontal, 6);
        let title = Label::builder()
            .label(&item.title)
            .halign(Align::Start)
            .hexpand(true)
            .wrap(true)
            .css_classes(["zotero-item-title"])
            .build();
        top.append(&title);
        let chip = Label::builder()
            .label(&item.item_type)
            .valign(Align::Start)
            .css_classes(["zotero-chip"])
            .build();
        top.append(&chip);
        card.append(&top);

        let mut meta = item.creators.clone();
        let y = item.year();
        if !y.is_empty() {
            if !meta.is_empty() {
                meta.push_str(" · ");
            }
            meta.push_str(&y);
        }
        if !item.publication.is_empty() {
            if !meta.is_empty() {
                meta.push_str(" · ");
            }
            meta.push_str(&item.publication);
        }
        if !meta.is_empty() {
            let meta_lbl = Label::builder()
                .label(&meta)
                .halign(Align::Start)
                .wrap(true)
                .css_classes(["zotero-item-meta"])
                .build();
            card.append(&meta_lbl);
        }

        let actions = Box::new(Orientation::Horizontal, 5);
        if !item.pdf_path.is_empty() {
            let pdf_btn = Button::builder()
                .label("PDF")
                .can_focus(false)
                .css_classes(["zotero-action-btn"])
                .build();
            let path = zotero_dir().join("storage").join(&item.pdf_path);
            pdf_btn.connect_clicked(move |_| {
                open_detached("xdg-open", &path.to_string_lossy());
            });
            actions.append(&pdf_btn);
        }
        let copy_btn = Button::builder()
            .label("Salin sitasi")
            .can_focus(false)
            .css_classes(["zotero-action-btn"])
            .build();
        {
            let apa = item.citation();
            let status = status.clone();
            copy_btn.connect_clicked(move |_| {
                copy_to_clipboard(&apa);
                status.set_text("Sitasi tersalin — tempel di ONLYOFFICE, atau pakai plugin Zotero untuk footnote otomatis.");
                status.set_css_classes(&["zotero-status", "ok"]);
            });
        }
        actions.append(&copy_btn);
        let zot_btn = Button::builder()
            .label("Di Zotero")
            .can_focus(false)
            .css_classes(["zotero-action-btn"])
            .build();
        {
            let key = item.key.clone();
            zot_btn.connect_clicked(move |_| {
                ensure_zotero_running();
                open_detached(
                    "xdg-open",
                    &format!("zotero://select/library/items/{key}"),
                );
            });
        }
        actions.append(&zot_btn);
        card.append(&actions);
        list.append(&card);
    }
}
