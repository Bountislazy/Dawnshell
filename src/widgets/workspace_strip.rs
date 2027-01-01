use crate::ipc::{switch_workspace, WindowInfo, Workspace};
use crate::motion;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, Button, CenterBox, EventControllerKey,
    GestureClick, Label, Orientation, PolicyType, ScrolledWindow,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// Overview ringan Workspace Strip Cards ala `iNiR WorkspaceStripCard.qml`:
/// - Kartu horizontal rounded `20px` flat tonal dengan hairline `sheen` tanpa outline ramai
/// - Highlight lembut untuk workspace aktif + daftar ringkas jendela di tiap workspace
/// - Mendukung klik kartu, tombol angka `1..9`, dan `Esc` untuk tutup
/// - **0 timer** saat tertutup (hanya diperbarui dari IPC Umbriel yang sudah ada).
#[derive(Clone)]
pub struct WorkspaceStrip {
    window: ApplicationWindow,
    scrim: CenterBox,
    cards_box: Box,
    workspaces: Rc<RefCell<Vec<Workspace>>>,
    windows: Rc<RefCell<Vec<WindowInfo>>>,
    visible_flag: Rc<Cell<bool>>,
    anim_gen: Rc<Cell<u64>>,
}

impl WorkspaceStrip {
    pub fn new(app: &Application) -> Self {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["ws-strip-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-workspace-strip");
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        window.set_exclusive_zone(-1);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Right, true);

        let scrim = CenterBox::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .css_classes(["ws-strip-scrim"])
            .build();

        let shell = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["ws-strip-shell"])
            .build();

        let header = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .build();
        header.append(
            &Label::builder()
                .label("Workspaces")
                .halign(Align::Start)
                .hexpand(true)
                .css_classes(["ws-strip-title"])
                .build(),
        );
        header.append(
            &Label::builder()
                .label("1–9 Pilih  •  Esc Tutup")
                .halign(Align::End)
                .css_classes(["ws-strip-hint"])
                .build(),
        );

        let cards_box = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["ws-strip-row"])
            .build();

        let scroller = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Automatic)
            .vscrollbar_policy(PolicyType::Never)
            .propagate_natural_width(true)
            .propagate_natural_height(true)
            .max_content_width(1160)
            .child(&cards_box)
            .build();

        shell.append(&header);
        shell.append(&scroller);
        scrim.set_center_widget(Some(&shell));
        window.set_child(Some(&scrim));

        let strip = Self {
            window: window.clone(),
            scrim: scrim.clone(),
            cards_box,
            workspaces: Rc::new(RefCell::new(Vec::new())),
            windows: Rc::new(RefCell::new(Vec::new())),
            visible_flag: Rc::new(Cell::new(false)),
            anim_gen: Rc::new(Cell::new(0)),
        };

        // Klik di luar shell menutup strip
        let click_scrim = GestureClick::builder().button(1).build();
        let strip_scrim = strip.clone();
        let shell_bounds = shell.clone();
        let scrim_ref = scrim.clone();
        click_scrim.connect_pressed(move |_, _, x, y| {
            let pt = gtk::graphene::Point::new(x as f32, y as f32);
            let inside = shell_bounds
                .compute_bounds(&scrim_ref)
                .is_some_and(|b| b.contains_point(&pt));
            if !inside {
                strip_scrim.close();
            }
        });
        scrim.add_controller(click_scrim);

        // Esc untuk tutup, angka 1..9 untuk pindah workspace langsung
        let key_ctrl = EventControllerKey::new();
        let strip_key = strip.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                strip_key.close();
                return glib::Propagation::Stop;
            }
            if let Some(ch) = key.to_unicode() {
                if let Some(d) = ch.to_digit(10) {
                    if (1..=9).contains(&d) {
                        let target = strip_key
                            .workspaces
                            .borrow()
                            .iter()
                            .find(|w| w.id == d as i32)
                            .map(|w| (w.id, w.output.clone()));
                        if let Some((id, output)) = target {
                            switch_workspace(id, output);
                            strip_key.close();
                            return glib::Propagation::Stop;
                        }
                    }
                }
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key_ctrl);

        strip
    }

    pub fn update(&self, workspaces: &[Workspace], windows: &[WindowInfo]) {
        *self.workspaces.borrow_mut() = workspaces.to_vec();
        *self.windows.borrow_mut() = windows.to_vec();
        if self.visible_flag.get() {
            self.rebuild_cards();
        }
    }

    pub fn toggle(&self) {
        if self.visible_flag.get() {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn open(&self) {
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);
        self.visible_flag.set(true);
        motion::set_class(&self.scrim, "reduced-motion", motion::reduced_motion());
        self.rebuild_cards();

        self.scrim.remove_css_class("open");
        self.window.present();

        let scrim = self.scrim.clone();
        let gen_ref = self.anim_gen.clone();
        glib::idle_add_local_once(move || {
            if gen_ref.get() == gen {
                scrim.add_css_class("open");
            }
        });
    }

    pub fn close(&self) {
        if !self.visible_flag.replace(false) {
            return;
        }
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);

        self.scrim.remove_css_class("open");
        let dur = motion::dur(180);
        if dur == 0 || !self.window.is_visible() {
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

    fn rebuild_cards(&self) {
        while let Some(child) = self.cards_box.first_child() {
            self.cards_box.remove(&child);
        }

        let ws_list = self.workspaces.borrow();
        let win_list = self.windows.borrow();

        if ws_list.is_empty() {
            self.cards_box.append(
                &Label::builder()
                    .label("Tidak ada workspace aktif")
                    .css_classes(["ws-strip-empty"])
                    .build(),
            );
            return;
        }

        for ws in ws_list.iter() {
            let ws_key = ws.name.clone().unwrap_or_else(|| ws.id.to_string());
            let id_str = ws.id.to_string();
            let matching: Vec<&WindowInfo> = win_list
                .iter()
                .filter(|win| {
                    win.workspace.as_deref() == Some(ws_key.as_str())
                        || win.workspace.as_deref() == Some(id_str.as_str())
                })
                .collect();

            let card_body = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(8)
                .width_request(186)
                .height_request(112)
                .build();

            let top_row = Box::builder()
                .orientation(Orientation::Horizontal)
                .spacing(6)
                .build();
            let title_text = ws
                .name
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("WS {}", ws.id));
            top_row.append(
                &Label::builder()
                    .label(&title_text)
                    .halign(Align::Start)
                    .hexpand(true)
                    .css_classes(["ws-card-title"])
                    .build(),
            );
            let count_text = if matching.is_empty() {
                "Kosong".to_string()
            } else {
                format!("{} win", matching.len())
            };
            top_row.append(
                &Label::builder()
                    .label(&count_text)
                    .halign(Align::End)
                    .css_classes(["ws-card-badge"])
                    .build(),
            );
            card_body.append(&top_row);

            let preview = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(4)
                .vexpand(true)
                .valign(Align::Start)
                .build();

            if matching.is_empty() {
                preview.append(
                    &Label::builder()
                        .label("Ruang kerja siap dipakai")
                        .halign(Align::Start)
                        .css_classes(["ws-card-empty"])
                        .build(),
                );
            } else {
                for win in matching.iter().take(3) {
                    let chip_text = short_label(
                        if win.app_id.is_empty() {
                            &win.title
                        } else {
                            &win.app_id
                        },
                        18,
                    );
                    preview.append(
                        &Label::builder()
                            .label(&chip_text)
                            .halign(Align::Fill)
                            .xalign(0.0)
                            .ellipsize(gtk::pango::EllipsizeMode::End)
                            .css_classes(if win.active {
                                vec!["ws-card-win", "active"]
                            } else {
                                vec!["ws-card-win"]
                            })
                            .build(),
                    );
                }
            }
            card_body.append(&preview);

            let mut classes = vec!["ws-strip-card"];
            if ws.focused {
                classes.push("focused");
            }
            if ws.urgent {
                classes.push("urgent");
            }

            let btn = Button::builder()
                .child(&card_body)
                .can_focus(false)
                .css_classes(classes)
                .build();

            let ws_id = ws.id;
            let ws_output = ws.output.clone();
            let this = self.clone();
            btn.connect_clicked(move |_| {
                switch_workspace(ws_id, ws_output.clone());
                this.close();
            });

            self.cards_box.append(&btn);
        }
    }
}

fn short_label(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        s.to_string()
    } else {
        let head: String = chars
            .into_iter()
            .take(max_chars.saturating_sub(1))
            .collect();
        format!("{head}…")
    }
}

#[cfg(test)]
mod tests {
    use super::short_label;

    #[test]
    fn truncates_workspace_window_label() {
        assert_eq!(short_label("kitty", 18), "kitty");
        assert_eq!(
            short_label("org.mozilla.firefox.nightly", 12),
            "org.mozilla…"
        );
    }
}
