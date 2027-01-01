use crate::motion;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, Button, CenterBox, Entry,
    EventControllerKey, GestureClick, Image, Label, Orientation, PolicyType, ScrolledWindow,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const MAX_HISTORY: usize = 60;

fn history_path() -> PathBuf {
    let base = std::env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            PathBuf::from(home).join(".cache")
        });
    let dir = base.join("dawnshell");
    let _ = fs::create_dir_all(&dir);
    dir.join("clipboard.json")
}

fn load_history() -> Vec<String> {
    let p = history_path();
    let Ok(raw) = fs::read_to_string(p) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

fn save_history(items: &[String]) {
    if let Ok(json) = serde_json::to_string(items) {
        let _ = fs::write(history_path(), json);
    }
}

/// Panel riwayat Clipboard native (terinspirasi iNiR `clipboard/`).
/// - Event-driven lewat `wl-paste --type text --watch` (0% CPU idle saat tidak ada copy baru)
/// - Tidak butuh `cliphist`, cukup `wl-paste` & `wl-copy`
/// - Persistensi lokal di `~/.cache/dawnshell/clipboard.json`
#[derive(Clone)]
pub struct ClipboardPopup {
    window: ApplicationWindow,
    scrim: CenterBox,
    search_entry: Entry,
    list_box: Box,
    count_lbl: Label,
    items: Rc<RefCell<Vec<String>>>,
    anim_gen: Rc<Cell<u64>>,
}

impl ClipboardPopup {
    pub fn new(app: &Application) -> Self {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["clip-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-clipboard");
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        window.set_exclusive_zone(-1);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Right, true);

        let scrim = CenterBox::builder()
            .orientation(Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["clip-scrim"])
            .build();

        let card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .width_request(460)
            .height_request(500)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["clip-card"])
            .build();

        // Header
        let header = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .valign(Align::Center)
            .build();
        let title_col = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(1)
            .hexpand(true)
            .build();
        title_col.append(
            &Label::builder()
                .label("CLIPBOARD")
                .halign(Align::Start)
                .css_classes(["clip-eyebrow"])
                .build(),
        );
        title_col.append(
            &Label::builder()
                .label("Riwayat Salinan")
                .halign(Align::Start)
                .css_classes(["clip-title"])
                .build(),
        );

        let count_lbl = Label::builder()
            .label("0")
            .css_classes(["clip-count"])
            .build();

        let clear_btn = Button::builder()
            .label("Hapus")
            .can_focus(false)
            .tooltip_text("Bersihkan semua riwayat clipboard")
            .css_classes(["clip-clear-btn"])
            .build();

        let close_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(14)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Tutup (Esc)")
            .css_classes(["popup-icon-btn"])
            .build();

        header.append(&title_col);
        header.append(&count_lbl);
        header.append(&clear_btn);
        header.append(&close_btn);

        let search_entry = Entry::builder()
            .placeholder_text("Cari teks clipboard...")
            .css_classes(["clip-search"])
            .build();

        let list_box = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(6)
            .vexpand(true)
            .build();

        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .vexpand(true)
            .child(&list_box)
            .build();

        card.append(&header);
        card.append(&search_entry);
        card.append(&scroll);
        scrim.set_center_widget(Some(&card));
        window.set_child(Some(&scrim));

        let items = Rc::new(RefCell::new(load_history()));
        let cp = Self {
            window: window.clone(),
            scrim: scrim.clone(),
            search_entry: search_entry.clone(),
            list_box,
            count_lbl,
            items: items.clone(),
            anim_gen: Rc::new(Cell::new(0)),
        };

        // Listener event-driven `wl-paste --watch` (nol polling!)
        let (tx, rx) = mpsc::channel::<String>();
        thread::spawn(move || {
            let Ok(mut child) = Command::new("wl-paste")
                .args([
                    "--type",
                    "text",
                    "--no-newline",
                    "--watch",
                    "sh",
                    "-c",
                    "base64 -w0; printf '\\n'",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                return;
            };
            let Some(stdout) = child.stdout.take() else {
                return;
            };
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some(decoded) = decode_base64_utf8(trimmed) {
                    if !decoded.trim().is_empty() && tx.send(decoded).is_err() {
                        break;
                    }
                }
            }
            let _ = child.kill();
        });

        let cp_rx = cp.clone();
        glib::timeout_add_local(Duration::from_millis(350), move || {
            let mut changed = false;
            while let Ok(text) = rx.try_recv() {
                if text.len() > 20_000 {
                    continue;
                }
                let mut list = cp_rx.items.borrow_mut();
                list.retain(|x| x != &text);
                list.insert(0, text);
                if list.len() > MAX_HISTORY {
                    list.truncate(MAX_HISTORY);
                }
                save_history(&list);
                changed = true;
            }
            if changed && cp_rx.window.is_visible() {
                cp_rx.rebuild_list();
            }
            glib::ControlFlow::Continue
        });

        let cp_s = cp.clone();
        search_entry.connect_changed(move |_| cp_s.rebuild_list());

        let cp_clr = cp.clone();
        clear_btn.connect_clicked(move |_| {
            cp_clr.items.borrow_mut().clear();
            save_history(&[]);
            cp_clr.rebuild_list();
        });

        let cp_c = cp.clone();
        close_btn.connect_clicked(move |_| cp_c.close());

        let click_scrim = GestureClick::builder().button(1).build();
        let cp_sc = cp.clone();
        let card_ref = card;
        click_scrim.connect_pressed(move |_, _, x, y| {
            let inside = card_ref
                .compute_bounds(&cp_sc.window)
                .is_some_and(|b| b.contains_point(&gtk::graphene::Point::new(x as f32, y as f32)));
            if !inside {
                cp_sc.close();
            }
        });
        scrim.add_controller(click_scrim);

        let key_ctrl = EventControllerKey::new();
        let cp_k = cp.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                cp_k.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key_ctrl);

        cp
    }

    pub fn toggle(&self) {
        if self.window.is_visible() {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn open(&self) {
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);
        self.search_entry.set_text("");
        self.rebuild_list();
        self.scrim.remove_css_class("open");
        self.window.present();
        self.search_entry.grab_focus();

        if motion::reduced_motion() {
            self.scrim.add_css_class("open");
            return;
        }
        let scrim = self.scrim.clone();
        let gen_ref = self.anim_gen.clone();
        let ticks = Cell::new(0u8);
        self.window.add_tick_callback(move |_, _| {
            if gen_ref.get() != gen {
                return glib::ControlFlow::Break;
            }
            let n = ticks.get().saturating_add(1);
            ticks.set(n);
            if n >= 1 {
                scrim.add_css_class("open");
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }

    pub fn close(&self) {
        if !self.window.is_visible() {
            return;
        }
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);
        self.scrim.remove_css_class("open");
        let dur = motion::dur(160);
        if dur == 0 {
            self.window.set_visible(false);
            return;
        }
        let win = self.window.clone();
        let gen_ref = self.anim_gen.clone();
        glib::timeout_add_local_once(Duration::from_millis(dur as u64), move || {
            if gen_ref.get() == gen {
                win.set_visible(false);
            }
        });
    }

    fn rebuild_list(&self) {
        while let Some(c) = self.list_box.first_child() {
            self.list_box.remove(&c);
        }
        let q = self.search_entry.text().to_string().to_ascii_lowercase();
        let all = self.items.borrow();
        let filtered: Vec<(usize, String)> = all
            .iter()
            .enumerate()
            .filter(|(_, s)| q.is_empty() || s.to_ascii_lowercase().contains(&q))
            .map(|(i, s)| (i, s.clone()))
            .collect();
        self.count_lbl.set_label(&format!("{}", all.len()));

        if filtered.is_empty() {
            self.list_box.append(
                &Label::builder()
                    .label(if all.is_empty() {
                        "Belum ada salinan"
                    } else {
                        "Tidak ada hasil yang cocok"
                    })
                    .halign(Align::Center)
                    .margin_top(28)
                    .css_classes(["clip-empty"])
                    .build(),
            );
            return;
        }

        for (orig_idx, text) in filtered {
            let preview = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .take(2)
                .collect::<Vec<_>>()
                .join(" ");
            let preview = if preview.chars().count() > 96 {
                let mut s: String = preview.chars().take(96).collect();
                s.push('…');
                s
            } else {
                preview
            };

            let row = Box::builder()
                .orientation(Orientation::Horizontal)
                .spacing(8)
                .valign(Align::Center)
                .build();
            let lbl = Label::builder()
                .label(&preview)
                .hexpand(true)
                .halign(Align::Start)
                .xalign(0.0)
                .wrap(true)
                .lines(2)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["clip-item-text"])
                .build();

            let del_btn = Button::builder()
                .child(
                    &Image::builder()
                        .icon_name("user-trash-symbolic")
                        .pixel_size(12)
                        .build(),
                )
                .can_focus(false)
                .tooltip_text("Hapus item ini")
                .css_classes(["clip-item-del"])
                .build();
            let cp_d = self.clone();
            del_btn.connect_clicked(move |_| {
                let mut list = cp_d.items.borrow_mut();
                if orig_idx < list.len() {
                    list.remove(orig_idx);
                    save_history(&list);
                }
                drop(list);
                cp_d.rebuild_list();
            });

            row.append(&lbl);
            row.append(&del_btn);

            let btn = Button::builder()
                .child(&row)
                .can_focus(false)
                .css_classes(["clip-item"])
                .build();
            let val = text.clone();
            let cp_c = self.clone();
            btn.connect_clicked(move |_| {
                copy_to_clipboard(&val);
                cp_c.close();
            });
            self.list_box.append(&btn);
        }
    }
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

fn decode_base64_utf8(input: &str) -> Option<String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decode_works() {
        assert_eq!(
            decode_base64_utf8("SGVsbG8sIERhd25TaGVsbCE=").as_deref(),
            Some("Hello, DawnShell!")
        );
    }
}
