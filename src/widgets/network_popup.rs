use crate::context_menu::{self, MenuItem};
use crate::motion;
use crate::motion::reveal;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Box, Button, Image, Label, Orientation, PasswordEntry, PositionType, Revealer,
    RevealerTransitionType, ScrolledWindow,
};
use std::cell::{Cell, RefCell};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
struct WifiNetwork {
    in_use: bool,
    ssid: String,
    signal: String,
    is_secured: bool,
}

enum ConnectOutcome {
    Connected,
    NeedsPassword,
    Failed(&'static str),
}

type PwDialogState = (
    gtk::Separator,
    Revealer,
    PasswordEntry,
    Label,
    Rc<RefCell<String>>,
);

thread_local! {
    static PW_DIALOG: RefCell<Option<PwDialogState>> = const { RefCell::new(None) };
}

pub struct NetworkPopup {
    pub content: Box,
    list_box: Box,
    pw_sep: gtk::Separator,
    pw_dialog: Revealer,
    pw_entry: PasswordEntry,
    status_label: Label,
    scan_gen: Rc<Cell<u64>>,
    has_items: Rc<Cell<bool>>,
    last_networks: Rc<RefCell<Vec<WifiNetwork>>>,
}

impl NetworkPopup {
    pub fn new() -> Self {
        let content = Box::new(Orientation::Vertical, 4);

        let title = Label::builder()
            .label("Wi-Fi Networks")
            .halign(gtk::Align::Start)
            .hexpand(true)
            .xalign(0.0)
            .css_classes(["popup-title"])
            .build();

        let refresh_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("view-refresh-symbolic")
                    .pixel_size(15)
                    .build(),
            )
            .tooltip_text("Scan ulang")
            .valign(gtk::Align::Center)
            .css_classes(["popup-icon-btn"])
            .build();

        let footer = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .halign(gtk::Align::Fill)
            .hexpand(true)
            .build();
        footer.append(&title);
        footer.append(&refresh_btn);

        let list_box = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .css_classes(["popup-list"])
            .build();

        // Tinggi otomatis mengikuti banyaknya item Wi-Fi (maks 260px dengan scroll)
        let scroller = ScrolledWindow::builder()
            .child(&list_box)
            .max_content_height(260)
            .propagate_natural_height(true)
            .vexpand(false)
            .build();

        let status_label = Label::builder()
            .label("")
            .visible(false)
            .halign(gtk::Align::Start)
            .css_classes(["popup-status"])
            .build();

        content.append(&scroller);
        let pw_sep = gtk::Separator::builder()
            .orientation(Orientation::Horizontal)
            .css_classes(["wifi-separator"])
            .build();
        content.append(&pw_sep);

        let pw_ssid = Rc::new(RefCell::new(String::new()));
        let pw_dialog =
            reveal::slide_revealer(RevealerTransitionType::SlideDown, motion::ENTER_MS, false);
        let pw_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(6)
            .css_classes(["wifi-pw-dialog"])
            .build();
        let pw_title = Label::builder()
            .label("")
            .halign(gtk::Align::Start)
            .css_classes(["wifi-pw-title"])
            .build();
        let pw_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(4)
            .build();
        let pw_entry = PasswordEntry::builder()
            .placeholder_text("Password Wi-Fi...")
            .hexpand(true)
            .show_peek_icon(true)
            .build();
        let pw_btn = Button::builder()
            .label("Sambung")
            .css_classes(["wifi-connect-btn"])
            .build();
        pw_row.append(&pw_entry);
        pw_row.append(&pw_btn);
        pw_col.append(&pw_title);
        pw_col.append(&pw_row);
        pw_dialog.set_child(Some(&pw_col));
        pw_dialog.set_reveal_child(false);
        {
            let sep_h = pw_sep.clone();
            pw_dialog.connect_child_revealed_notify(move |rev| {
                if !rev.reveals_child() && !rev.is_child_revealed() {}
            });
        }
        content.append(&pw_dialog);
        content.append(&status_label);
        content.append(&footer);

        let scan_gen = Rc::new(Cell::new(0u64));
        let has_items = Rc::new(Cell::new(false));
        let last_networks: Rc<RefCell<Vec<WifiNetwork>>> = Rc::new(RefCell::new(Vec::new()));

        let list_clone = list_box.clone();
        let status_clone = status_label.clone();
        let gen_clone = scan_gen.clone();
        let items_clone = has_items.clone();
        let cache_clone = last_networks.clone();
        refresh_btn.connect_clicked(move |btn| {
            btn.add_css_class("wifi-refreshing");
            let b = btn.clone();
            glib::timeout_add_local_once(Duration::from_millis(1400), move || {
                b.remove_css_class("wifi-refreshing");
            });
            // Ikon putar sudah menjadi indikator scan; jangan menambah tinggi kartu sementara.
            load_wifi_async(
                &list_clone,
                &status_clone,
                &gen_clone,
                &items_clone,
                &cache_clone,
                false,
            );
        });

        // Tombol Sambung dialog password
        {
            let entry = pw_entry.clone();
            let ssid_c = pw_ssid.clone();
            let status_c = status_label.clone();
            let sep_c = pw_sep.clone();
            let dlg = pw_dialog.clone();
            let list_c = list_box.clone();
            let gen_c = scan_gen.clone();
            let items_c = has_items.clone();
            let cache_c = last_networks.clone();
            let do_conn = move || {
                let password = entry.text().to_string();
                let ssid = ssid_c.borrow().clone();
                if password.is_empty() || ssid.is_empty() {
                    return;
                }
                status_c.set_label(&format!("Menyambungkan ke {ssid}..."));
                status_c.set_visible(true);
                let ssid_bg = ssid.clone();
                run_connect_async(
                    move || {
                        let ok = Command::new("nmcli")
                            .args(["device", "wifi", "connect", &ssid_bg, "password", &password])
                            .output()
                            .is_ok_and(|o| o.status.success());
                        if ok {
                            ConnectOutcome::Connected
                        } else {
                            ConnectOutcome::Failed("Gagal terhubung (password salah?)")
                        }
                    },
                    &ssid,
                    &status_c,
                    &sep_c,
                    &dlg,
                    &entry,
                    &list_c,
                    &gen_c,
                    &items_c,
                    &cache_c,
                );
            };
            let d2 = do_conn.clone();
            pw_entry.connect_activate(move |_| d2());
            pw_btn.connect_clicked(move |_| do_conn());
        }
        PW_DIALOG.with(|d| {
            *d.borrow_mut() = Some((
                pw_sep.clone(),
                pw_dialog.clone(),
                pw_entry.clone(),
                pw_title.clone(),
                pw_ssid.clone(),
            ));
        });
        let this = Self {
            content,
            list_box,
            pw_sep,
            pw_dialog,
            pw_entry,
            status_label,
            scan_gen,
            has_items,
            last_networks,
        };
        // Preload ringan di background agar ukuran kartu sudah pas sejak pertama kali dibuka
        this.refresh();
        this
    }

    pub fn refresh(&self) {
        // Bersihkan status sementara / laci password lama sebelum pengukuran dimensi popup,
        // lalu perbarui daftar Wi-Fi diam-diam di latar tanpa menaikkan tinggi kartu (+22px).
        if self.pw_dialog.is_visible() || self.pw_dialog.reveals_child() {
            self.pw_dialog.set_transition_duration(0);
            self.pw_dialog.set_reveal_child(false);
            self.pw_entry.set_text("");
        }
        if self.status_label.is_visible() {
            self.status_label.set_label("");
            self.status_label.set_visible(false);
        }
        load_wifi_async(
            &self.list_box,
            &self.status_label,
            &self.scan_gen,
            &self.has_items,
            &self.last_networks,
            false,
        );
    }
}

fn show_pw_dialog(sep: &gtk::Separator, rev: &Revealer, entry: &PasswordEntry) {
    sep.set_visible(true);
    rev.set_visible(true);
    reveal::set_revealed_timed(rev, true, motion::ENTER_MS, motion::EXIT_MS);
    entry.grab_focus();
}

fn hide_pw_dialog(sep: &gtk::Separator, rev: &Revealer) {
    if motion::reduced_motion() {
        rev.set_transition_duration(0);
        rev.set_reveal_child(false);
    } else {
        reveal::set_revealed_timed(rev, false, motion::ENTER_MS, motion::EXIT_MS);
    }
}

/// Mengambil daftar Wi-Fi di background thread agar UI thread GTK4 tidak pernah nge-lag
fn load_wifi_async(
    list_box: &Box,
    status_label: &Label,
    scan_gen: &Rc<Cell<u64>>,
    has_items: &Rc<Cell<bool>>,
    last_networks: &Rc<RefCell<Vec<WifiNetwork>>>,
    show_status: bool,
) {
    let gen = scan_gen.get().wrapping_add(1);
    scan_gen.set(gen);

    // Jangan hapus daftar lama saat buka/morph; tampilkan placeholder hanya jika benar-benar kosong.
    if !has_items.get() {
        while let Some(child) = list_box.first_child() {
            list_box.remove(&child);
        }
        list_box.append(
            &Label::builder()
                .label("Memindai jaringan...")
                .css_classes(["popup-status"])
                .halign(gtk::Align::Start)
                .build(),
        );
    } else if show_status {
        status_label.set_label("Memperbarui daftar...");
        status_label.set_visible(true);
    }

    let (tx, rx) = mpsc::channel::<Vec<WifiNetwork>>();

    thread::spawn(move || {
        let mut networks = Vec::new();
        if let Ok(out) = Command::new("nmcli")
            .args([
                "-t",
                "-f",
                "IN-USE,SSID,SIGNAL,SECURITY",
                "device",
                "wifi",
                "list",
                "--rescan",
                "no",
            ])
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    let parts: Vec<&str> = line.split(':').collect();
                    if parts.len() < 3 || parts[1].is_empty() {
                        continue;
                    }
                    let security = parts.get(3).copied().unwrap_or("");
                    networks.push(WifiNetwork {
                        in_use: parts[0] == "*",
                        ssid: parts[1].to_string(),
                        signal: parts[2].to_string(),
                        is_secured: !security.is_empty() && security != "--",
                    });
                }
            }
        }
        let _ = tx.send(networks);
    });

    let list_clone = list_box.clone();
    let status_clone = status_label.clone();
    let gen_ref = scan_gen.clone();
    let items_ref = has_items.clone();
    let cache_ref = last_networks.clone();
    glib::timeout_add_local(Duration::from_millis(40), move || {
        if gen_ref.get() != gen {
            return glib::ControlFlow::Break;
        }
        match rx.try_recv() {
            Ok(networks) => {
                if show_status && status_clone.is_visible() {
                    status_clone.set_label("");
                    status_clone.set_visible(false);
                }
                render_wifi_list(
                    &list_clone,
                    &status_clone,
                    &gen_ref,
                    &items_ref,
                    &cache_ref,
                    networks,
                );
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        }
    });
}

fn render_wifi_list(
    list_box: &Box,
    status_label: &Label,
    scan_gen: &Rc<Cell<u64>>,
    has_items: &Rc<Cell<bool>>,
    last_networks: &Rc<RefCell<Vec<WifiNetwork>>>,
    networks: Vec<WifiNetwork>,
) {
    // Jika daftar Wi-Fi sama persis dengan cache yang sudah dirender, hindari bongkar-pasang widget.
    if has_items.get() && *last_networks.borrow() == networks {
        return;
    }

    while let Some(child) = list_box.first_child() {
        list_box.remove(&child);
    }

    if networks.is_empty() {
        has_items.set(false);
        last_networks.borrow_mut().clear();
        list_box.append(&Label::new(Some("Tidak ada jaringan Wi-Fi ditemukan")));
        return;
    }

    has_items.set(true);
    *last_networks.borrow_mut() = networks.clone();

    for net in networks {
        let item_wrapper = Box::new(Orientation::Vertical, 2);

        let row = Button::builder()
            .css_classes(if net.in_use {
                vec!["wifi-item", "active"]
            } else {
                vec!["wifi-item"]
            })
            .build();

        let row_box = Box::new(Orientation::Horizontal, 8);
        if net.is_secured && !net.in_use {
            let lock_img = Image::builder()
                .icon_name("changes-prevent-symbolic")
                .pixel_size(13)
                .build();
            row_box.append(&lock_img);
        }
        let name_label = Label::builder()
            .label(&net.ssid)
            .hexpand(true)
            .halign(gtk::Align::Start)
            .build();
        let sig_label = Label::builder()
            .label(format!("{}%", net.signal))
            .css_classes(["wifi-signal"])
            .build();

        if net.in_use {
            let conn = Label::builder()
                .label("Connected")
                .css_classes(["wifi-connected"])
                .build();
            row_box.append(&name_label);
            row_box.append(&conn);
        } else {
            row_box.append(&name_label);
        }
        row_box.append(&sig_label);
        row.set_child(Some(&row_box));

        let Some((pw_sep, pw_revealer, pw_entry, pw_title, pw_ssid)) =
            PW_DIALOG.with(|d| d.borrow().clone())
        else {
            item_wrapper.append(&row);
            list_box.append(&item_wrapper);
            continue;
        };
        item_wrapper.append(&row);

        let ssid_click = net.ssid.clone();
        let status_click = status_label.clone();
        let pw_sep_toggle = pw_sep.clone();
        let pw_rev_toggle = pw_revealer.clone();
        let entry_focus = pw_entry.clone();
        let pw_ssid_click = pw_ssid.clone();
        let pw_title_click = pw_title.clone();
        let list_click = list_box.clone();
        let gen_click = scan_gen.clone();
        let items_click = has_items.clone();
        let cache_click = last_networks.clone();
        row.connect_clicked(move |_| {
            if net.in_use {
                return;
            }

            if pw_rev_toggle.reveals_child() && *pw_ssid_click.borrow() == ssid_click {
                hide_pw_dialog(&pw_sep_toggle, &pw_rev_toggle);
                return;
            }

            if !net.is_secured {
                status_click.set_label(&format!("Menyambungkan ke {ssid_click}..."));
                status_click.set_visible(true);
                let ssid_bg = ssid_click.clone();
                run_connect_async(
                    move || {
                        let ok = Command::new("nmcli")
                            .args(["device", "wifi", "connect", &ssid_bg])
                            .output()
                            .is_ok_and(|o| o.status.success());
                        if ok {
                            ConnectOutcome::Connected
                        } else {
                            ConnectOutcome::Failed("Gagal terhubung ke jaringan")
                        }
                    },
                    &ssid_click,
                    &status_click,
                    &pw_sep_toggle,
                    &pw_rev_toggle,
                    &entry_focus,
                    &list_click,
                    &gen_click,
                    &items_click,
                    &cache_click,
                );
                return;
            }

            *pw_ssid_click.borrow_mut() = ssid_click.clone();
            pw_title_click.set_label(&format!("Password untuk {ssid_click}"));
            status_click.set_label(&format!("Memeriksa profil {ssid_click}..."));
            status_click.set_visible(true);
            let ssid_bg = ssid_click.clone();
            run_connect_async(
                move || {
                    let saved = Command::new("nmcli")
                        .args(["connection", "show", &ssid_bg])
                        .output()
                        .is_ok_and(|o| o.status.success());
                    if saved {
                        let ok = Command::new("nmcli")
                            .args(["connection", "up", &ssid_bg])
                            .output()
                            .is_ok_and(|o| o.status.success());
                        if ok {
                            return ConnectOutcome::Connected;
                        }
                    }
                    ConnectOutcome::NeedsPassword
                },
                &ssid_click,
                &status_click,
                &pw_sep_toggle,
                &pw_rev_toggle,
                &entry_focus,
                &list_click,
                &gen_click,
                &items_click,
                &cache_click,
            );
        });

        // Klik kanan pada jaringan Wi-Fi: Salin SSID, Lupakan Jaringan, Scan Ulang
        let ssid_ctx = net.ssid.clone();
        let in_use_ctx = net.in_use;
        let list_ctx = list_box.clone();
        let status_ctx = status_label.clone();
        let gen_ctx = scan_gen.clone();
        let items_ctx = has_items.clone();
        let cache_ctx = last_networks.clone();
        let row_for_connect = row.clone();
        context_menu::attach_right_click(&row, move |target, x, y| {
            let mut items = vec![MenuItem::header(ssid_ctx.clone())];

            if !in_use_ctx {
                let r = row_for_connect.clone();
                items.push(MenuItem::action(
                    "network-wireless-signal-excellent-symbolic",
                    "Sambungkan",
                    move || {
                        r.emit_clicked();
                    },
                ));
            }

            let ssid_copy = ssid_ctx.clone();
            let status_copy = status_ctx.clone();
            items.push(MenuItem::action(
                "edit-copy-symbolic",
                "Salin Nama SSID",
                move || {
                    if let Some(display) = gdk::Display::default() {
                        display.clipboard().set_text(&ssid_copy);
                        status_copy.set_label(&format!("SSID \"{ssid_copy}\" disalin"));
                        status_copy.set_visible(true);
                    }
                },
            ));

            let ssid_forget = ssid_ctx.clone();
            let list_forget = list_ctx.clone();
            let status_forget = status_ctx.clone();
            let gen_forget = gen_ctx.clone();
            let items_forget = items_ctx.clone();
            let cache_forget = cache_ctx.clone();
            items.push(MenuItem::danger(
                "edit-delete-symbolic",
                "Lupakan Jaringan",
                move || {
                    let ssid_bg = ssid_forget.clone();
                    status_forget.set_label(&format!("Melupakan {ssid_bg}..."));
                    status_forget.set_visible(true);
                    let (tx, rx) = mpsc::channel::<bool>();
                    thread::spawn(move || {
                        let ok = Command::new("nmcli")
                            .args(["connection", "delete", &ssid_bg])
                            .output()
                            .is_ok_and(|o| o.status.success());
                        let _ = tx.send(ok);
                    });
                    let l = list_forget.clone();
                    let st = status_forget.clone();
                    let g = gen_forget.clone();
                    let hi = items_forget.clone();
                    let ch = cache_forget.clone();
                    let name = ssid_forget.clone();
                    glib::timeout_add_local(Duration::from_millis(50), move || {
                        match rx.try_recv() {
                            Ok(true) => {
                                st.set_label(&format!("Profil {name} dihapus"));
                                load_wifi_async(&l, &st, &g, &hi, &ch, false);
                                glib::ControlFlow::Break
                            }
                            Ok(false) => {
                                st.set_label("Tidak ada profil tersimpan");
                                glib::ControlFlow::Break
                            }
                            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                            Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
                        }
                    });
                },
            ));

            items.push(MenuItem::sep());
            let l_scan = list_ctx.clone();
            let st_scan = status_ctx.clone();
            let g_scan = gen_ctx.clone();
            let hi_scan = items_ctx.clone();
            let ch_scan = cache_ctx.clone();
            items.push(MenuItem::action(
                "view-refresh-symbolic",
                "Scan Ulang",
                move || {
                    load_wifi_async(&l_scan, &st_scan, &g_scan, &hi_scan, &ch_scan, false);
                },
            ));

            let rect = gdk::Rectangle::new(x.round() as i32, y.round() as i32, 1, 1);
            context_menu::show::<fn()>(target, Some(rect), PositionType::Bottom, items, None);
        });

        list_box.append(&item_wrapper);
    }
}

/// Jalankan operasi `nmcli` di background thread agar animasi popup & bar tetap mulus
#[allow(clippy::too_many_arguments)]
fn run_connect_async<F>(
    job: F,
    ssid: &str,
    status_label: &Label,
    pw_sep: &gtk::Separator,
    pw_revealer: &Revealer,
    entry: &PasswordEntry,
    list_box: &Box,
    scan_gen: &Rc<Cell<u64>>,
    has_items: &Rc<Cell<bool>>,
    last_networks: &Rc<RefCell<Vec<WifiNetwork>>>,
) where
    F: FnOnce() -> ConnectOutcome + Send + 'static,
{
    let (tx, rx) = mpsc::channel::<ConnectOutcome>();
    thread::spawn(move || {
        let _ = tx.send(job());
    });

    let ssid = ssid.to_string();
    let status = status_label.clone();
    let sep = pw_sep.clone();
    let rev = pw_revealer.clone();
    let entry = entry.clone();
    let list = list_box.clone();
    let gen = scan_gen.clone();
    let items = has_items.clone();
    let cache = last_networks.clone();

    glib::timeout_add_local(Duration::from_millis(50), move || match rx.try_recv() {
        Ok(ConnectOutcome::Connected) => {
            hide_pw_dialog(&sep, &rev);
            status.set_label(&format!("Terhubung ke {ssid}"));
            status.set_visible(true);
            load_wifi_async(&list, &status, &gen, &items, &cache, false);
            glib::ControlFlow::Break
        }
        Ok(ConnectOutcome::NeedsPassword) => {
            status.set_label("");
            show_pw_dialog(&sep, &rev, &entry);
            glib::ControlFlow::Break
        }
        Ok(ConnectOutcome::Failed(msg)) => {
            status.set_label(msg);
            status.set_visible(true);
            glib::ControlFlow::Break
        }
        Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
    });
}
