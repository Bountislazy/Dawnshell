use super::row::{
    build_row, make_action_button, make_chip_selector, make_icon_action_button, make_synced_switch,
    make_tab_page, pick_folder, section_heading, tab_header, RowSpec, SettingsBlob, SettingsCtx,
};
use crate::desktop;
use crate::desktop::{default_wallpaper_dir, wallpaper_ext_for};
use crate::settings::{Settings, WallpaperLayout};
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{
    glib, Align, Box, Button, Entry, Grid, Image, Label, Orientation, Overflow, ScrolledWindow,
};
use serde::Deserialize;
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

pub const ID: &str = "wallpaper";
pub const TITLE: &str = "Wallpaper";
pub const ICON: &str = "preferences-desktop-wallpaper-symbolic";

#[derive(Debug, Clone, Deserialize)]
struct WhSearchResponse {
    data: Vec<WhWallpaper>,
    meta: WhMeta,
}

#[derive(Debug, Clone, Deserialize)]
struct WhMeta {
    current_page: u32,
    last_page: u32,
}

#[derive(Debug, Clone, Deserialize)]
struct WhWallpaper {
    id: String,
    resolution: String,
    path: String,
    thumbs: WhThumbs,
}

#[derive(Debug, Clone, Deserialize)]
struct WhThumbs {
    small: String,
}

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Kelola wallpaper statis/live video, gaya carousel pemilih wallpaper, dan cari langsung dari Wallhaven.",
    ));

    body.append(&section_heading("Wallpaper Aktif & Layout"));
    let mut wall_blob = SettingsBlob::new();

    let btn_box = Box::new(Orientation::Horizontal, 6);
    let pick_btn = make_action_button("view-grid-symbolic", "Pilih Wallpaper", "sp-btn-primary");
    let clear_btn = make_action_button("edit-clear-symbolic", "Hapus", "sp-btn");
    btn_box.append(&clear_btn);
    btn_box.append(&pick_btn);

    let active_desc = describe_wallpaper(ctx.state.borrow().wallpaper.as_deref());
    let (row_active, active_desc_lbl) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Wallpaper Aktif & Layout",
            icon: "preferences-desktop-wallpaper-symbolic",
            title: "Latar Layar Utama",
            desc: &active_desc,
            keywords: "wallpaper background live video mp4 gambar desktop mod+w",
        },
        &btn_box,
    );
    wall_blob.add_row(&row_active);

    let layout_opts: Vec<(&str, WallpaperLayout)> = WallpaperLayout::ALL
        .iter()
        .map(|l| (l.label(), *l))
        .collect();
    let layout_chips = make_chip_selector(
        ctx,
        &layout_opts,
        |s| s.wallpaper_layout,
        |s, l| s.wallpaper_layout = l,
    );
    let (row_layout, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Wallpaper Aktif & Layout",
            icon: "view-dual-symbolic",
            title: "Layout Pemilih Wallpaper (Mod+W)",
            desc:
                "Pilih tampilan Grid klasik atau Carousel Miring (slanted strips) ala Serpantinum.",
            keywords: "wallpaper layout grid slanted carousel miring serpantinum",
        },
        &layout_chips,
    );
    wall_blob.add_row(&row_layout);

    let pause_switch = make_synced_switch(
        ctx,
        |s| s.live_wallpaper_pause_covered,
        |s, v| s.live_wallpaper_pause_covered = v,
    );
    let (row_pause, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Wallpaper Aktif & Layout",
            icon: "media-playback-pause-symbolic",
            title: "Jeda Wallpaper Live Saat Tertutup",
            desc: "Hentikan video wallpaper saat desktop tertutup window maximized/fullscreen, lanjut lagi saat terlihat. Menghemat CPU tanpa mengurangi kualitas.",
            keywords: "wallpaper live jeda pause tertutup covered hemat cpu",
        },
        &pause_switch,
    );
    wall_blob.add_row(&row_pause);

    {
        let open_wall = ctx.open_wallpaper.clone();
        let close_set = ctx.close_settings.clone();
        pick_btn.connect_clicked(move |_| {
            close_set();
            open_wall();
        });
    }
    {
        let clear_wall = ctx.clear_wallpaper.clone();
        let lbl = active_desc_lbl.clone();
        let clr = clear_btn.clone();
        clear_btn.connect_clicked(move |_| {
            clear_wall();
            lbl.set_label(&describe_wallpaper(None));
            clr.set_sensitive(false);
        });
    }

    body.append(&wall_blob.container);

    // Folder sumber wallpaper
    body.append(&section_heading("Sumber Koleksi Lokal"));
    let mut dir_blob = SettingsBlob::new();

    let dir_btns = Box::new(Orientation::Horizontal, 6);
    let dir_reset =
        make_icon_action_button("view-refresh-symbolic", "Kembalikan ke folder default");
    let dir_pick = make_action_button("folder-open-symbolic", "Ubah Folder", "sp-btn");
    dir_btns.append(&dir_reset);
    dir_btns.append(&dir_pick);

    let dir_desc = describe_wall_dir(ctx.state.borrow().wallpaper_dir.as_deref());
    let (row_dir, dir_desc_lbl) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Sumber Koleksi Lokal",
            icon: "folder-pictures-symbolic",
            title: "Folder Pemilih Wallpaper",
            desc: &dir_desc,
            keywords: "wallpaper folder direktori directory path pictures",
        },
        &dir_btns,
    );
    dir_blob.add_row(&row_dir);
    body.append(&dir_blob.container);

    {
        let ctx_c = ctx.clone();
        let lbl = dir_desc_lbl.clone();
        dir_pick.connect_clicked(move |_| {
            let init = ctx_c
                .state
                .borrow()
                .wallpaper_dir
                .as_deref()
                .map(PathBuf::from)
                .or_else(default_wallpaper_dir);
            let ctx2 = ctx_c.clone();
            let lbl2 = lbl.clone();
            pick_folder(&ctx_c.window, "Pilih Folder Wallpaper", init, move |path| {
                let s_path = path.to_string_lossy().to_string();
                ctx2.update(|s| s.wallpaper_dir = Some(s_path.clone()));
                lbl2.set_label(&describe_wall_dir(Some(&s_path)));
            });
        });
    }
    {
        let ctx_c = ctx.clone();
        let lbl = dir_desc_lbl.clone();
        dir_reset.connect_clicked(move |_| {
            ctx_c.update(|s| s.wallpaper_dir = None);
            lbl.set_label(&describe_wall_dir(None));
        });
    }

    // === Wallhaven API v1 Browser ===
    body.append(&section_heading("Jelajahi Wallhaven (Online)"));
    let mut wh_blob = SettingsBlob::new();

    let wh_pad = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(12)
        .css_classes(["sp-blob-pad"])
        .build();

    // Baris pencarian + API key
    let search_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .build();
    let query_entry = Entry::builder()
        .placeholder_text("Cari wallpaper (mis. anime, mountain, dark abstract)...")
        .hexpand(true)
        .css_classes(["sp-entry"])
        .build();
    let search_btn = make_action_button("system-search-symbolic", "Cari", "sp-btn-primary");
    search_row.append(&query_entry);
    search_row.append(&search_btn);

    let key_entry = Entry::builder()
        .text(
            ctx.state
                .borrow()
                .wallhaven_api_key
                .clone()
                .unwrap_or_default(),
        )
        .placeholder_text("API Key Wallhaven (opsional)")
        .visibility(false)
        .hexpand(true)
        .css_classes(["sp-entry"])
        .build();
    let save_key_btn = Button::builder()
        .label("Simpan Key")
        .can_focus(false)
        .css_classes(["sp-btn"])
        .build();
    let key_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .build();
    key_row.append(&key_entry);
    key_row.append(&save_key_btn);

    // Index kategori cepat
    let cat_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(5)
        .build();
    let sort_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .build();

    let active_query = Rc::new(RefCell::new(String::new()));
    let active_cats = Rc::new(RefCell::new("111".to_string()));
    let active_sort = Rc::new(RefCell::new("toplist".to_string()));
    let current_page = Rc::new(Cell::new(1u32));
    let last_page = Rc::new(Cell::new(1u32));

    let status_lbl = Label::builder()
        .label("Pilih kategori atau ketik kata kunci lalu klik Cari.")
        .halign(Align::Start)
        .css_classes(["sp-row-desc"])
        .build();

    let results_grid = Grid::builder()
        .column_spacing(10)
        .row_spacing(10)
        .column_homogeneous(true)
        .hexpand(true)
        .build();

    let pager_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .halign(Align::Center)
        .visible(false)
        .build();
    let prev_btn = Button::builder()
        .label("◀ Seb")
        .can_focus(false)
        .css_classes(["sp-btn"])
        .build();
    let page_lbl = Label::builder()
        .label("Hal 1 / 1")
        .css_classes(["sp-status-pill"])
        .build();
    let next_btn = Button::builder()
        .label("Ber ▶")
        .can_focus(false)
        .css_classes(["sp-btn"])
        .build();
    pager_row.append(&prev_btn);
    pager_row.append(&page_lbl);
    pager_row.append(&next_btn);

    // Fungsi fetch async ke API v1 Wallhaven
    let trigger_search = {
        let ctx_c = ctx.clone();
        let grid = results_grid.clone();
        let status = status_lbl.clone();
        let pager = pager_row.clone();
        let plbl = page_lbl.clone();
        let prev = prev_btn.clone();
        let next = next_btn.clone();
        let aq = active_query.clone();
        let ac = active_cats.clone();
        let asort = active_sort.clone();
        let cur_p = current_page.clone();
        let last_p = last_page.clone();
        Rc::new(move |page: u32| {
            let q = aq.borrow().clone();
            let cats = ac.borrow().clone();
            let sort = asort.borrow().clone();
            let api_key = ctx_c.state.borrow().wallhaven_api_key.clone();

            status.set_label("Memuat wallpaper dari Wallhaven...");
            while let Some(ch) = grid.first_child() {
                grid.remove(&ch);
            }

            let url = build_wallhaven_url(&q, &cats, &sort, page, api_key.as_deref());
            let (tx, rx) = mpsc::channel::<Result<WhSearchResponse, String>>();
            thread::spawn(move || {
                let res = fetch_wallhaven(&url);
                let _ = tx.send(res);
            });

            let grid_r = grid.clone();
            let status_r = status.clone();
            let pager_r = pager.clone();
            let plbl_r = plbl.clone();
            let prev_r = prev.clone();
            let next_r = next.clone();
            let cur_pr = cur_p.clone();
            let last_pr = last_p.clone();
            let ctx_r = ctx_c.clone();
            glib::timeout_add_local(Duration::from_millis(80), move || match rx.try_recv() {
                Ok(Ok(resp)) => {
                    cur_pr.set(resp.meta.current_page);
                    last_pr.set(resp.meta.last_page.max(1));
                    plbl_r.set_label(&format!(
                        "Hal {} / {}",
                        resp.meta.current_page,
                        resp.meta.last_page.max(1)
                    ));
                    prev_r.set_sensitive(resp.meta.current_page > 1);
                    next_r.set_sensitive(resp.meta.current_page < resp.meta.last_page);
                    pager_r.set_visible(!resp.data.is_empty());

                    if resp.data.is_empty() {
                        status_r.set_label("Tidak ada hasil ditemukan.");
                        return glib::ControlFlow::Break;
                    }
                    status_r.set_label(&format!("Menampilkan {} wallpaper.", resp.data.len()));

                    for (idx, item) in resp.data.into_iter().take(12).enumerate() {
                        let card = build_wh_card(&ctx_r, item, &status_r);
                        grid_r.attach(&card, (idx % 3) as i32, (idx / 3) as i32, 1, 1);
                    }
                    glib::ControlFlow::Break
                }
                Ok(Err(e)) => {
                    status_r.set_label(&format!("Gagal memuat Wallhaven: {e}"));
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
            });
        })
    };

    // Index kategori cepat
    let categories = [
        ("Semua", "", "111"),
        ("Anime", "anime", "010"),
        ("Abstrak", "abstract", "100"),
        ("Landscape", "landscape", "100"),
        ("Minimal", "minimalist", "100"),
        ("Cyberpunk", "cyberpunk", "111"),
        ("Space", "space", "100"),
        ("Dark", "dark", "111"),
    ];
    for (label, q_val, cats_val) in categories {
        let btn = Button::builder()
            .label(label)
            .can_focus(false)
            .css_classes(["sp-chip"])
            .build();
        let aq = active_query.clone();
        let ac = active_cats.clone();
        let qe = query_entry.clone();
        let ts = trigger_search.clone();
        btn.connect_clicked(move |_| {
            *aq.borrow_mut() = q_val.to_string();
            *ac.borrow_mut() = cats_val.to_string();
            qe.set_text(q_val);
            ts(1);
        });
        cat_row.append(&btn);
    }

    // Sorting chips
    sort_row.append(
        &Label::builder()
            .label("Urutkan:")
            .css_classes(["sp-row-desc"])
            .build(),
    );
    for (label, s_val) in [
        ("Toplist", "toplist"),
        ("Terbaru", "date_added"),
        ("Acak", "random"),
        ("Favorit", "favorites"),
    ] {
        let btn = Button::builder()
            .label(label)
            .can_focus(false)
            .css_classes(["sp-chip"])
            .build();
        let asort = active_sort.clone();
        let ts = trigger_search.clone();
        btn.connect_clicked(move |_| {
            *asort.borrow_mut() = s_val.to_string();
            ts(1);
        });
        sort_row.append(&btn);
    }

    // Wiring search, API key, & pagination
    {
        let aq = active_query.clone();
        let qe = query_entry.clone();
        let ts = trigger_search.clone();
        search_btn.connect_clicked(move |_| {
            *aq.borrow_mut() = qe.text().trim().to_string();
            ts(1);
        });
    }
    {
        let aq = active_query;
        let ts = trigger_search.clone();
        query_entry.connect_activate(move |entry| {
            *aq.borrow_mut() = entry.text().trim().to_string();
            ts(1);
        });
    }
    {
        let ctx_c = ctx.clone();
        let ke = key_entry;
        let st = status_lbl.clone();
        save_key_btn.connect_clicked(move |_| {
            let txt = ke.text().trim().to_string();
            ctx_c.update(|s| {
                s.wallhaven_api_key = if txt.is_empty() { None } else { Some(txt) };
            });
            st.set_label("API Key Wallhaven disimpan.");
        });
    }
    {
        let cp = current_page.clone();
        let ts = trigger_search.clone();
        prev_btn.connect_clicked(move |_| {
            let p = cp.get();
            if p > 1 {
                ts(p - 1);
            }
        });
    }
    {
        let cp = current_page;
        let lp = last_page;
        let ts = trigger_search;
        next_btn.connect_clicked(move |_| {
            let p = cp.get();
            if p < lp.get() {
                ts(p + 1);
            }
        });
    }

    wh_pad.append(&search_row);
    wh_pad.append(&key_row);
    wh_pad.append(&cat_row);
    wh_pad.append(&sort_row);
    wh_pad.append(&status_lbl);
    wh_pad.append(&results_grid);
    wh_pad.append(&pager_row);
    wh_blob.add_widget(&wh_pad);
    body.append(&wh_blob.container);

    // Sinkronisasi otomatis setiap Settings dibuka
    let active_lbl_sync = active_desc_lbl;
    let clear_sync = clear_btn;
    let dir_lbl_sync = dir_desc_lbl;
    ctx.on_sync(move |s: &Settings| {
        active_lbl_sync.set_label(&describe_wallpaper(s.wallpaper.as_deref()));
        clear_sync.set_sensitive(s.wallpaper.is_some());
        dir_lbl_sync.set_label(&describe_wall_dir(s.wallpaper_dir.as_deref()));
    });

    scroller
}

fn build_wh_card(ctx: &SettingsCtx, item: WhWallpaper, status_lbl: &Label) -> Box {
    let card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(6)
        .css_classes(["sp-theme-card"])
        .build();

    let thumb_wrap = Box::builder()
        .height_request(100)
        .hexpand(true)
        .overflow(Overflow::Hidden)
        .build();
    let img = Image::builder()
        .icon_name("image-x-generic-symbolic")
        .pixel_size(100)
        .hexpand(true)
        .vexpand(true)
        .build();
    thumb_wrap.append(&img);

    // Unduh thumbnail secara asinkron ke /tmp agar UI tetap responsif
    let thumb_url = item.thumbs.small.clone();
    let thumb_id = item.id.clone();
    let (tx, rx) = mpsc::channel::<Option<String>>();
    thread::spawn(move || {
        let dest = format!("/tmp/dawnshell-wh-{thumb_id}.jpg");
        if !Path::new(&dest).exists() {
            let _ = Command::new("curl")
                .args(["-fsSL", "--max-time", "6", "-o", &dest, &thumb_url])
                .status();
        }
        let _ = tx.send(if Path::new(&dest).exists() {
            Some(dest)
        } else {
            None
        });
    });
    let img_r = img.clone();
    glib::timeout_add_local(Duration::from_millis(80), move || match rx.try_recv() {
        Ok(Some(path)) => {
            if let Ok(pb) = Pixbuf::from_file_at_scale(&path, 280, 160, true) {
                img_r.set_from_pixbuf(Some(&pb));
            }
            glib::ControlFlow::Break
        }
        Ok(None) | Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
    });

    let meta = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .valign(Align::Center)
        .build();
    meta.append(
        &Label::builder()
            .label(&item.resolution)
            .halign(Align::Start)
            .hexpand(true)
            .css_classes(["sp-row-desc"])
            .build(),
    );
    let apply_btn = Button::builder()
        .label("Pasang")
        .can_focus(false)
        .css_classes(["sp-btn-primary"])
        .build();
    meta.append(&apply_btn);

    let ctx_c = ctx.clone();
    let status_c = status_lbl.clone();
    let full_url = item.path;
    let id = item.id;
    apply_btn.connect_clicked(move |btn| {
        btn.set_sensitive(false);
        btn.set_label("Unduh...");
        status_c.set_label(&format!("Mengunduh wallpaper {id}..."));

        let save_dir = ctx_c
            .state
            .borrow()
            .wallpaper_dir
            .as_deref()
            .map(PathBuf::from)
            .or_else(default_wallpaper_dir)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        // Ekstensi final ditentukan Content-Type saat unduh; nama
        // awal dari URL whitelist sebagai placeholder.
        let ext = wallpaper_ext_for(None, &full_url);
        let dest = save_dir.join(format!("wallhaven-{id}.{ext}"));
        let url_c = full_url.clone();
        let dest_c = dest.clone();

        let (tx, rx) = mpsc::channel::<Option<PathBuf>>();
        thread::spawn(move || {
            let _ = fs::create_dir_all(dest_c.parent().unwrap_or(Path::new("/tmp")));
            let result: Option<PathBuf> = if dest_c.exists() {
                Some(dest_c.clone())
            } else {
                // -w mencetak Content-Type; ekstensi divalidasi dari
                // MIME, file diganti nama bila perlu.
                let out = Command::new("curl")
                    .args([
                        "-fsSL",
                        "--max-time",
                        "30",
                        "-o",
                        &dest_c.to_string_lossy(),
                        "-w",
                        "%{content_type}",
                        &url_c,
                    ])
                    .output();
                match out {
                    Ok(o) if o.status.success() => {
                        let mime = String::from_utf8_lossy(&o.stdout).to_string();
                        let real_ext = wallpaper_ext_for(Some(&mime), &url_c);
                        if dest_c.extension().is_some_and(|e| e != real_ext) {
                            let renamed = dest_c.with_extension(real_ext);
                            if fs::rename(&dest_c, &renamed).is_ok() {
                                Some(renamed)
                            } else {
                                Some(dest_c.clone())
                            }
                        } else {
                            Some(dest_c.clone())
                        }
                    }
                    _ => None,
                }
            };
            let _ = tx.send(result.filter(|d| d.exists()));
        });

        let btn_r = btn.clone();
        let ctx_r = ctx_c.clone();
        let status_r = status_c.clone();
        glib::timeout_add_local(Duration::from_millis(100), move || match rx.try_recv() {
            Ok(Some(final_dest)) => {
                let p_str = final_dest.to_string_lossy().to_string();
                ctx_r.update(|s| s.wallpaper = Some(p_str.clone()));
                status_r.set_label("Wallpaper berhasil diunduh & dipasang!");
                btn_r.set_label("Aktif");
                btn_r.set_sensitive(true);
                glib::ControlFlow::Break
            }
            Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                status_r.set_label("Gagal mengunduh wallpaper.");
                btn_r.set_label("Pasang");
                btn_r.set_sensitive(true);
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        });
    });

    card.append(&thumb_wrap);
    card.append(&meta);
    card
}

fn build_wallhaven_url(
    query: &str,
    categories: &str,
    sorting: &str,
    page: u32,
    api_key: Option<&str>,
) -> String {
    let encoded_q = query
        .trim()
        .replace(' ', "+")
        .replace('&', "%26")
        .replace('#', "%23");
    let mut url = format!(
        "https://wallhaven.cc/api/v1/search?q={encoded_q}&categories={categories}&purity=100&sorting={sorting}&page={page}"
    );
    if let Some(k) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        url.push_str("&apikey=");
        url.push_str(k);
    }
    url
}

fn fetch_wallhaven(url: &str) -> Result<WhSearchResponse, String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "10", url])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("koneksi gagal / rate limit (45/mnt)".to_string());
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

fn describe_wallpaper(path: Option<&str>) -> String {
    match path {
        Some(p) if !p.is_empty() => {
            let pb = Path::new(p);
            let name = pb
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.to_string());
            let kind = if desktop::is_video_path(pb) {
                "Live Video"
            } else {
                "Gambar Statis"
            };
            format!("Aktif ({kind}): {name}")
        }
        _ => "Tidak ada wallpaper aktif (latar solid tema)".to_string(),
    }
}

fn describe_wall_dir(dir: Option<&str>) -> String {
    match dir {
        Some(d) if !d.is_empty() => format!("Folder saat ini: {d}"),
        _ => "Default otomatis (~/Pictures/Wallpapers atau ~/Pictures)".to_string(),
    }
}
