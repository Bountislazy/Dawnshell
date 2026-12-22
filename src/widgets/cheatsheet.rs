use crate::motion;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, Button, CenterBox, Entry,
    EventControllerKey, GestureClick, Image, Label, Orientation, PolicyType, ScrolledWindow,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

/// Overlay Cheatsheet Keybinds (`Mod+/`, terinspirasi iNiR `cheatsheet/`).
/// Membaca langsung dari `~/.config/umbriel/config.toml` dengan pencarian cepat.
#[derive(Clone)]
pub struct Cheatsheet {
    window: ApplicationWindow,
    scrim: CenterBox,
    search_entry: Entry,
    list_box: Box,
    anim_gen: Rc<Cell<u64>>,
}

impl Cheatsheet {
    pub fn new(app: &Application) -> Self {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["cheat-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-cheatsheet");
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
            .css_classes(["cheat-scrim"])
            .build();

        let card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .width_request(560)
            .height_request(520)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["cheat-card"])
            .build();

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
                .label("SHORTCUTS")
                .halign(Align::Start)
                .css_classes(["cheat-eyebrow"])
                .build(),
        );
        title_col.append(
            &Label::builder()
                .label("Keybind Cheatsheet")
                .halign(Align::Start)
                .css_classes(["cheat-title"])
                .build(),
        );

        let close_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(14)
                    .build(),
            )
            .can_focus(false)
            .css_classes(["popup-icon-btn"])
            .build();

        header.append(&title_col);
        header.append(&close_btn);

        let search_entry = Entry::builder()
            .placeholder_text("Cari shortcut atau aksi...")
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

        let cs = Self {
            window: window.clone(),
            scrim: scrim.clone(),
            search_entry: search_entry.clone(),
            list_box,
            anim_gen: Rc::new(Cell::new(0)),
        };

        let cs_s = cs.clone();
        search_entry.connect_changed(move |_| cs_s.rebuild_list());

        let cs_c = cs.clone();
        close_btn.connect_clicked(move |_| cs_c.close());

        let click_scrim = GestureClick::builder().button(1).build();
        let cs_sc = cs.clone();
        let card_ref = card;
        click_scrim.connect_pressed(move |_, _, x, y| {
            let inside = card_ref
                .compute_bounds(&cs_sc.window)
                .is_some_and(|b| b.contains_point(&gtk::graphene::Point::new(x as f32, y as f32)));
            if !inside {
                cs_sc.close();
            }
        });
        scrim.add_controller(click_scrim);

        let key_ctrl = EventControllerKey::new();
        let cs_k = cs.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                cs_k.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key_ctrl);

        cs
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
        let binds = parse_umbriel_keybinds();
        for (key, action) in binds {
            if !q.is_empty()
                && !key.to_ascii_lowercase().contains(&q)
                && !action.to_ascii_lowercase().contains(&q)
            {
                continue;
            }
            let row = Box::builder()
                .orientation(Orientation::Horizontal)
                .spacing(12)
                .valign(Align::Center)
                .css_classes(["cheat-row"])
                .build();
            let k_lbl = Label::builder()
                .label(&key)
                .halign(Align::Start)
                .css_classes(["cheat-key"])
                .build();
            let a_lbl = Label::builder()
                .label(&action)
                .hexpand(true)
                .halign(Align::End)
                .xalign(1.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["cheat-action"])
                .build();
            row.append(&k_lbl);
            row.append(&a_lbl);
            self.list_box.append(&row);
        }
    }
}

fn parse_umbriel_keybinds() -> Vec<(String, String)> {
    let home = std::env::var("HOME").unwrap_or_default();
    let path = PathBuf::from(home).join(".config/umbriel/config.toml");
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut in_binds = false;
    let mut out = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_binds = t == "[keybinds]";
            continue;
        }
        if !in_binds || t.is_empty() || t.starts_with('#') {
            continue;
        }
        let Some((lhs, rhs)) = t.split_once('=') else {
            continue;
        };
        let key = lhs.trim().trim_matches('"').to_string();
        let action = if let Some(start) = rhs.find("action") {
            let sub = &rhs[start..];
            sub.split('"').nth(1).unwrap_or(rhs.trim()).to_string()
        } else {
            rhs.trim().trim_matches('"').to_string()
        };
        let clean = action
            .replace("/home/", "~/")
            .split('/')
            .next_back()
            .map(|tail| {
                if action.contains("dawnshell-ctl") {
                    tail.to_string()
                } else {
                    action.clone()
                }
            })
            .unwrap_or(action);
        out.push((key, clean));
    }
    out
}
