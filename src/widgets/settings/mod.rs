pub mod row;
mod tab_about;
mod tab_appearance;
mod tab_bar;
mod tab_capture;
mod tab_display;
mod tab_cloud;
mod tab_dock;
mod tab_kitty;
mod tab_launcher;
mod tab_lockscreen;
mod tab_motion;
mod tab_profile;
mod tab_wallpaper;
mod tab_zotero;
mod tab_widgets;

use crate::dock::DockHandle;
use crate::motion;
use crate::motion::attached_shape::{AttachEdge, AttachedShape, DockSide};
use crate::settings::Settings;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, Button, CenterBox, Entry,
    EventControllerKey, GestureClick, Image, Label, Orientation, Overlay, Revealer,
    RevealerTransitionType, ScrolledWindow, Stack, StackTransitionType,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use row::{SearchEntry, SettingsCtx};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

type Callback = Rc<dyn Fn()>;
type ChangeCallback = Rc<dyn Fn(&Settings)>;

struct BuiltUi {
    window: ApplicationWindow,
    scrim: CenterBox,
    card: Box,
    shape: AttachedShape,
    revealer: Revealer,
    pane_stack: Stack,
    content_stack: Stack,
    nav_buttons: Vec<(&'static str, Button)>,
    nav_groups: Vec<(Vec<&'static str>, gtk::Revealer, Image)>,
    ctx: SettingsCtx,
    search_entry: Entry,
    search_results_box: Box,
    search_btn: Button,
    search_active: Rc<Cell<bool>>,
    active_tab_idx: Rc<Cell<usize>>,
    anim_gen: Rc<Cell<u64>>,
    search_matches: Rc<RefCell<Vec<SearchEntry>>>,
}

/// Jendela Settings terpisah bergaya Material You / iOS (`1020x680`):
/// - **Lazy initialization**: 0 alokasi widget & surface sampai Settings pertama kali dibuka
/// - **Animasi GPU-only** fade+scale saat buka/tutup & crossfade antar tab/pencarian
/// - **Sidebar kiri + Pencarian live (`GuideSearch`)** + halaman modular per fitur yang ada di DawnShell
/// - **0 polling** saat terbuka maupun tertutup.
#[derive(Clone)]
pub struct SettingsWindow {
    app: Application,
    state: Rc<RefCell<Settings>>,
    dock: DockHandle,
    on_change: ChangeCallback,
    on_open_wallpaper: Callback,
    on_clear_wallpaper: Callback,
    on_open_launcher: Callback,
    on_open_capture: Callback,
    ui: Rc<RefCell<Option<BuiltUi>>>,
}

impl SettingsWindow {
    #[allow(clippy::too_many_arguments)]
    pub fn new<C, W, CW, L, K>(
        app: &Application,
        state: Rc<RefCell<Settings>>,
        dock: DockHandle,
        on_change: C,
        on_open_wallpaper: W,
        on_clear_wallpaper: CW,
        on_open_launcher: L,
        on_open_capture: K,
    ) -> Self
    where
        C: Fn(&Settings) + 'static,
        W: Fn() + 'static,
        CW: Fn() + 'static,
        L: Fn() + 'static,
        K: Fn() + 'static,
    {
        Self {
            app: app.clone(),
            state,
            dock,
            on_change: Rc::new(on_change),
            on_open_wallpaper: Rc::new(on_open_wallpaper),
            on_clear_wallpaper: Rc::new(on_clear_wallpaper),
            on_open_launcher: Rc::new(on_open_launcher),
            on_open_capture: Rc::new(on_open_capture),
            ui: Rc::new(RefCell::new(None)),
        }
    }

    pub fn toggle(&self) {
        let is_vis = self
            .ui
            .borrow()
            .as_ref()
            .is_some_and(|u| u.window.is_visible());
        if is_vis {
            self.close();
        } else {
            self.open(None);
        }
    }

    pub fn open(&self, initial_tab: Option<&str>) {
        if self.ui.borrow().is_none() {
            let built = self.build_lazy();
            *self.ui.borrow_mut() = Some(built);
        }

        if let Some(ui) = self.ui.borrow().as_ref() {
            let gen = ui.anim_gen.get().wrapping_add(1);
            ui.anim_gen.set(gen);

            ui.set_search_active(false);
            ui.set_reduced_motion(motion::reduced_motion());
            if let Some(tab) = initial_tab {
                ui.select_tab(tab);
            }
            // Mode attach bawah: kartu menempel tepi bawah seperti widget
            // jam dan menggantikan dock selama Settings terbuka.
            let attach = self.state.borrow().settings_attach_bottom;
            ui.apply_attach_mode(attach);
            self.dock.set_suppressed(attach);

            ui.scrim.remove_css_class("open");
            ui.revealer.remove_css_class("sp-slide-out");
            ui.revealer.remove_css_class("sp-slide-in");
            ui.revealer.remove_css_class("sp-slide-start");
            // Slide transform murni seperti dock: tanpa fade, tanpa
            // resize surface per frame.
            ui.revealer
                .set_transition_type(RevealerTransitionType::None);
            ui.revealer.set_transition_duration(0);
            ui.revealer.set_reveal_child(true);
            // Posisikan kartu di bawah layar SEBELUM window tampil,
            // agar tidak muncul sekali di posisi akhir lalu meluncur
            // lagi (bug muncul 2x).
            if attach && !motion::reduced_motion() {
                ui.revealer.add_css_class("sp-slide-start");
            }
            ui.window.present();

            // Frame pertama tampil dulu; sinkronisasi semua tab (termasuk
            // rebuild daftar pin/tools) menyusul di idle, bukan menghalangi
            // jalur buka.
            let scrim = ui.scrim.clone();
            let ctx = ui.ctx.clone();
            let rev = ui.revealer.clone();
            let gen_ref = ui.anim_gen.clone();
            glib::idle_add_local_once(move || {
                if gen_ref.get() == gen {
                    scrim.add_css_class("open");
                    if attach && !motion::reduced_motion() {
                        rev.remove_css_class("sp-slide-start");
                        rev.add_css_class("sp-slide-in");
                        // sync_all berat: tunda sampai slide selesai
                        // agar animasi tidak patah di tengah.
                        let ctx2 = ctx.clone();
                        let gen2 = gen_ref.clone();
                        glib::timeout_add_local_once(
                            Duration::from_millis(780),
                            move || {
                                if gen2.get() == gen {
                                    ctx2.sync_all();
                                }
                            },
                        );
                    } else {
                        ctx.sync_all();
                    }
                }
            });
        }
    }

    pub fn close(&self) {
        if let Some(ui) = self.ui.borrow().as_ref() {
            let gen = ui.anim_gen.get().wrapping_add(1);
            ui.anim_gen.set(gen);

            ui.set_search_active(false);
            ui.scrim.remove_css_class("open");
            let attach = self.state.borrow().settings_attach_bottom;
            if attach && !motion::reduced_motion() {
                ui.revealer.remove_css_class("sp-slide-in");
                ui.revealer.add_css_class("sp-slide-out");
            }

            let dur = motion::dur(if attach { 540 } else { 260 });
            if dur == 0 || !ui.window.is_visible() {
                ui.window.set_visible(false);
                self.dock.set_suppressed(false);
                return;
            }
            let win = ui.window.clone();
            let dock = self.dock.clone();
            let gen_ref = ui.anim_gen.clone();
            glib::timeout_add_local_once(Duration::from_millis(dur as u64), move || {
                if gen_ref.get() == gen {
                    win.set_visible(false);
                    dock.set_suppressed(false);
                }
            });
        }
    }

    pub fn set_reduced_motion(&self, reduced: bool) {
        if let Some(ui) = self.ui.borrow().as_ref() {
            ui.set_reduced_motion(reduced);
        }
    }

    fn build_lazy(&self) -> BuiltUi {
        let window = ApplicationWindow::builder()
            .application(&self.app)
            .decorated(false)
            .resizable(true)
            .css_classes(["sp-settings-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-settings");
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
            .css_classes(["cc-scrim"])
            .build();

        let card = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(0)
            .width_request(1020)
            .height_request(680)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["sp-settings-card"])
            .build();

        // Tutup saat klik scrim di luar card
        let click_scrim = GestureClick::builder().button(1).build();
        let this_scrim = self.clone();
        let card_bounds = card.clone();
        let scrim_ref = scrim.clone();
        click_scrim.connect_pressed(move |_, _, x, y| {
            let pt = gtk::graphene::Point::new(x as f32, y as f32);
            let inside = card_bounds
                .compute_bounds(&scrim_ref)
                .is_some_and(|b| b.contains_point(&pt));
            if !inside {
                this_scrim.close();
            }
        });
        scrim.add_controller(click_scrim);

        let this_close = self.clone();
        let close_cb: Callback = Rc::new(move || this_close.close());
        let ctx = SettingsCtx::new(
            self.state.clone(),
            self.on_change.clone(),
            self.dock.clone(),
            window.clone(),
            self.on_open_wallpaper.clone(),
            self.on_clear_wallpaper.clone(),
            self.on_open_launcher.clone(),
            self.on_open_capture.clone(),
            close_cb,
        );

        // === 1. Sidebar Kiri (gaya Material You / iOS) ===
        let sidebar = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .width_request(248)
            .vexpand(true)
            .css_classes(["sp-sidebar"])
            .build();

        let side_header = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .height_request(36)
            .css_classes(["sp-sidebar-header"])
            .build();
        side_header.append(
            &Label::builder()
                .label("Settings")
                .hexpand(true)
                .halign(Align::Start)
                .css_classes(["sp-sidebar-title"])
                .build(),
        );

        let search_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("system-search-symbolic")
                    .pixel_size(15)
                    .build(),
            )
            .width_request(34)
            .height_request(34)
            .can_focus(false)
            .tooltip_text("Cari pengaturan (Ctrl+F / /)")
            .css_classes(["sp-search-toggle"])
            .build();
        side_header.append(&search_btn);
        sidebar.append(&side_header);

        let nav_scroll = ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .build();
        let nav_list = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(3)
            .css_classes(["sp-nav-list"])
            .build();
        nav_scroll.set_child(Some(&nav_list));
        sidebar.append(&nav_scroll);

        // === 2. Area Konten Kanan + Search Stack (`GuideContent.qml`) ===
        let right_wrap = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(6)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["sp-content-pane"])
            .build();

        // Topbar kanan sejajar dengan header sidebar kiri
        let top_bar = CenterBox::builder()
            .hexpand(true)
            .height_request(36)
            .css_classes(["sp-content-topbar"])
            .build();
        let esc_hint = Label::builder()
            .label("Ctrl+F Cari  •  Ctrl+Tab Pindah Tab  •  Esc Tutup")
            .halign(Align::Start)
            .valign(Align::Center)
            .css_classes(["sp-key-hint", "sp-key-pill"])
            .build();
        let close_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(14)
                    .build(),
            )
            .width_request(32)
            .height_request(32)
            .valign(Align::Center)
            .can_focus(false)
            .tooltip_text("Tutup Settings (Esc)")
            .css_classes(["sp-settings-close"])
            .build();
        top_bar.set_start_widget(Some(&esc_hint));
        top_bar.set_end_widget(Some(&close_btn));

        let pane_stack = Stack::builder()
            .transition_type(StackTransitionType::Crossfade)
            .transition_duration(if motion::reduced_motion() {
                0
            } else {
                motion::dur(160)
            })
            .hexpand(true)
            .vexpand(true)
            .build();

        let content_stack = Stack::builder()
            .transition_type(StackTransitionType::Crossfade)
            .transition_duration(if motion::reduced_motion() {
                0
            } else {
                motion::dur(150)
            })
            .hexpand(true)
            .vexpand(true)
            .build();

        struct TabDef {
            id: &'static str,
            title: &'static str,
            icon: &'static str,
            page: ScrolledWindow,
        }

        struct GroupDef {
            title: &'static str,
            icon: &'static str,
            expanded: bool,
            tabs: Vec<TabDef>,
        }

        let groups = vec![
            GroupDef {
                title: "Tampilan",
                icon: "applications-graphics-symbolic",
                expanded: true,
                tabs: vec![
                    TabDef {
                        id: tab_appearance::ID,
                        title: tab_appearance::TITLE,
                        icon: tab_appearance::ICON,
                        page: tab_appearance::build(&ctx),
                    },
                    TabDef {
                        id: tab_wallpaper::ID,
                        title: tab_wallpaper::TITLE,
                        icon: tab_wallpaper::ICON,
                        page: tab_wallpaper::build(&ctx),
                    },
                    TabDef {
                        id: tab_profile::ID,
                        title: tab_profile::TITLE,
                        icon: tab_profile::ICON,
                        page: tab_profile::build(&ctx),
                    },
                    TabDef {
                        id: tab_kitty::ID,
                        title: tab_kitty::TITLE,
                        icon: tab_kitty::ICON,
                        page: tab_kitty::build(&ctx),
                    },
                ],
            },
            GroupDef {
                title: "Shell",
                icon: "view-dual-symbolic",
                expanded: false,
                tabs: vec![
                    TabDef {
                        id: tab_bar::ID,
                        title: tab_bar::TITLE,
                        icon: tab_bar::ICON,
                        page: tab_bar::build(&ctx),
                    },
                    TabDef {
                        id: tab_dock::ID,
                        title: tab_dock::TITLE,
                        icon: tab_dock::ICON,
                        page: tab_dock::build(&ctx),
                    },
                    TabDef {
                        id: tab_lockscreen::ID,
                        title: tab_lockscreen::TITLE,
                        icon: tab_lockscreen::ICON,
                        page: tab_lockscreen::build(&ctx),
                    },
                    TabDef {
                        id: tab_widgets::ID,
                        title: tab_widgets::TITLE,
                        icon: tab_widgets::ICON,
                        page: tab_widgets::build(&ctx),
                    },
                    TabDef {
                        id: tab_cloud::ID,
                        title: tab_cloud::TITLE,
                        icon: tab_cloud::ICON,
                        page: tab_cloud::build(&ctx),
                    },
                    TabDef {
                        id: tab_zotero::ID,
                        title: tab_zotero::TITLE,
                        icon: tab_zotero::ICON,
                        page: tab_zotero::build(&ctx),
                    },
                    TabDef {
                        id: tab_launcher::ID,
                        title: tab_launcher::TITLE,
                        icon: tab_launcher::ICON,
                        page: tab_launcher::build(&ctx),
                    },
                ],
            },
            GroupDef {
                title: "Sistem",
                icon: "preferences-system-symbolic",
                expanded: false,
                tabs: vec![
                    TabDef {
                        id: tab_capture::ID,
                        title: tab_capture::TITLE,
                        icon: tab_capture::ICON,
                        page: tab_capture::build(&ctx),
                    },
                    TabDef {
                        id: tab_display::ID,
                        title: tab_display::TITLE,
                        icon: tab_display::ICON,
                        page: tab_display::build(&ctx),
                    },
                    TabDef {
                        id: tab_motion::ID,
                        title: tab_motion::TITLE,
                        icon: tab_motion::ICON,
                        page: tab_motion::build(&ctx),
                    },
                    TabDef {
                        id: tab_about::ID,
                        title: tab_about::TITLE,
                        icon: tab_about::ICON,
                        page: tab_about::build(&ctx),
                    },
                ],
            },
        ];

        let mut nav_buttons: Vec<(&'static str, Button)> = Vec::new();
        let mut nav_groups: Vec<(Vec<&'static str>, gtk::Revealer, Image)> = Vec::new();
        let mut first_tab = true;

        for (g_idx, grp) in groups.into_iter().enumerate() {
            if g_idx > 0 {
                nav_list.append(
                    &Box::builder()
                        .height_request(1)
                        .hexpand(true)
                        .css_classes(["sp-nav-divider"])
                        .build(),
                );
            }

            let head_row = Box::new(Orientation::Horizontal, 10);
            head_row.set_valign(Align::Center);
            head_row.append(&Image::builder().icon_name(grp.icon).pixel_size(15).build());
            head_row.append(
                &Label::builder()
                    .label(grp.title)
                    .halign(Align::Start)
                    .hexpand(true)
                    .build(),
            );
            let chevron = Image::builder()
                .icon_name(if grp.expanded {
                    "pan-down-symbolic"
                } else {
                    "pan-end-symbolic"
                })
                .pixel_size(12)
                .css_classes(["sp-nav-chevron"])
                .build();
            head_row.append(&chevron);

            let head_btn = Button::builder()
                .child(&head_row)
                .can_focus(false)
                .css_classes(["sp-nav-group-btn"])
                .build();

            let rev = gtk::Revealer::builder()
                .transition_type(gtk::RevealerTransitionType::SlideDown)
                .transition_duration(200)
                .reveal_child(grp.expanded)
                .build();
            let sub_list = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(2)
                .css_classes(["sp-nav-sublist"])
                .build();

            let mut tab_ids = Vec::new();
            for t in grp.tabs {
                let row = Box::new(Orientation::Horizontal, 10);
                row.set_valign(Align::Center);
                row.append(&Image::builder().icon_name(t.icon).pixel_size(14).build());
                row.append(
                    &Label::builder()
                        .label(t.title)
                        .halign(Align::Start)
                        .hexpand(true)
                        .build(),
                );

                let btn = Button::builder()
                    .child(&row)
                    .can_focus(false)
                    .css_classes(["sp-nav-btn", "sp-nav-sub"])
                    .build();
                motion::set_class(&btn, "active", first_tab);
                first_tab = false;

                sub_list.append(&btn);
                content_stack.add_named(&t.page, Some(t.id));
                tab_ids.push(t.id);
                nav_buttons.push((t.id, btn));
            }

            rev.set_child(Some(&sub_list));
            {
                let rev_t = rev.clone();
                let chev_t = chevron.clone();
                head_btn.connect_clicked(move |_| {
                    let next = !rev_t.reveals_child();
                    rev_t.set_reveal_child(next);
                    chev_t.set_icon_name(Some(if next {
                        "pan-down-symbolic"
                    } else {
                        "pan-end-symbolic"
                    }));
                });
            }

            nav_list.append(&head_btn);
            nav_list.append(&rev);
            nav_groups.push((tab_ids, rev, chevron));
        }

        // Halaman Search Live (`GuideSearch`) dalam `pane_stack` agar transisi Crossfade halus
        let search_page = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .hexpand(true)
            .vexpand(true)
            .css_classes(["sp-search-overlay"])
            .build();

        let search_bar_wrap = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .css_classes(["sp-search-pill"])
            .build();
        search_bar_wrap.append(
            &Image::builder()
                .icon_name("system-search-symbolic")
                .pixel_size(15)
                .build(),
        );
        let search_entry = Entry::builder()
            .placeholder_text("Cari pengaturan...")
            .hexpand(true)
            .has_frame(false)
            .css_classes(["sp-search-input"])
            .build();
        let search_clear = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(13)
                    .build(),
            )
            .width_request(28)
            .height_request(28)
            .can_focus(false)
            .tooltip_text("Tutup pencarian")
            .css_classes(["sp-settings-close"])
            .build();
        search_bar_wrap.append(&search_entry);
        search_bar_wrap.append(&search_clear);
        search_page.append(&search_bar_wrap);

        let search_scroll = ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let search_results_box = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .css_classes(["sp-search-results"])
            .build();
        search_scroll.set_child(Some(&search_results_box));
        search_page.append(&search_scroll);

        pane_stack.add_named(&content_stack, Some("tabs"));
        pane_stack.add_named(&search_page, Some("search"));
        pane_stack.set_visible_child_name("tabs");

        right_wrap.append(&top_bar);
        right_wrap.append(&pane_stack);

        card.append(&sidebar);
        card.append(&right_wrap);

        // Latar vector menempel bawah (rounded keluar di kedua sudut bawah,
        // rounded kedalam di sudut atas) seperti kartu popup lainnya;
        // hanya terlihat pada mode attach bawah.
        let shape = AttachedShape::with_radii(AttachEdge::Bottom, DockSide::Center, 18.0, 14.0);
        shape.area.set_visible(false);
        let overlay = Overlay::new();
        overlay.set_child(Some(&shape.area));
        overlay.add_overlay(&card);
        overlay.set_measure_overlay(&card, true);
        let revealer = Revealer::builder()
            .transition_type(RevealerTransitionType::None)
            .transition_duration(0)
            .reveal_child(true)
            .halign(Align::Center)
            .valign(Align::Center)
            .child(&overlay)
            .build();
        scrim.set_center_widget(Some(&revealer));

        if motion::reduced_motion() {
            window.add_css_class("reduced-motion");
        }
        window.set_child(Some(&scrim));

        let built = BuiltUi {
            window,
            scrim,
            card,
            shape,
            revealer,
            pane_stack,
            content_stack,
            nav_buttons,
            nav_groups,
            ctx,
            search_entry,
            search_results_box,
            search_btn,
            search_active: Rc::new(Cell::new(false)),
            active_tab_idx: Rc::new(Cell::new(0)),
            anim_gen: Rc::new(Cell::new(0)),
            search_matches: Rc::new(RefCell::new(Vec::new())),
        };

        // Wiring klik Tab
        for &(id, ref btn) in &built.nav_buttons {
            let ui_ref = self.ui.clone();
            btn.connect_clicked(move |_| {
                if let Some(u) = ui_ref.borrow().as_ref() {
                    u.set_search_active(false);
                    u.select_tab(id);
                }
            });
        }

        // Wiring Search toggle, clear, & live filter
        {
            let ui_ref = self.ui.clone();
            built.search_btn.connect_clicked(move |_| {
                if let Some(u) = ui_ref.borrow().as_ref() {
                    let next = !u.search_active.get();
                    u.set_search_active(next);
                }
            });
        }
        {
            let ui_ref = self.ui.clone();
            search_clear.connect_clicked(move |_| {
                if let Some(u) = ui_ref.borrow().as_ref() {
                    if !u.search_entry.text().is_empty() {
                        u.search_entry.set_text("");
                        u.search_entry.grab_focus();
                    } else {
                        u.set_search_active(false);
                    }
                }
            });
        }
        {
            let ui_ref = self.ui.clone();
            built.search_entry.connect_changed(move |entry| {
                if let Some(u) = ui_ref.borrow().as_ref() {
                    u.populate_search_results(&entry.text());
                }
            });
        }
        {
            let ui_ref = self.ui.clone();
            built.search_entry.connect_activate(move |_| {
                let first = ui_ref
                    .borrow()
                    .as_ref()
                    .and_then(|u| u.search_matches.borrow().first().cloned());
                if let (Some(u), Some(entry)) = (ui_ref.borrow().as_ref(), first) {
                    u.jump_to_entry(&entry);
                }
            });
        }

        // Wiring Close & Keyboard shortcuts (Esc / Ctrl+F / Slash / Ctrl+Tab)
        {
            let this_c = self.clone();
            close_btn.connect_clicked(move |_| this_c.close());
        }

        let key_ctrl = EventControllerKey::new();
        let this_k = self.clone();
        let ui_k = self.ui.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, mods| {
            let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
            match key {
                gdk::Key::Escape => {
                    if let Some(u) = ui_k.borrow().as_ref() {
                        if u.search_active.get() {
                            u.set_search_active(false);
                            return glib::Propagation::Stop;
                        }
                    }
                    this_k.close();
                    glib::Propagation::Stop
                }
                gdk::Key::f | gdk::Key::F if ctrl => {
                    if let Some(u) = ui_k.borrow().as_ref() {
                        u.set_search_active(true);
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::Tab | gdk::Key::ISO_Left_Tab | gdk::Key::Page_Down | gdk::Key::Page_Up
                    if ctrl =>
                {
                    if let Some(u) = ui_k.borrow().as_ref() {
                        let back = key == gdk::Key::ISO_Left_Tab
                            || key == gdk::Key::Page_Up
                            || (key == gdk::Key::Tab && shift);
                        u.step_tab(if back { -1 } else { 1 });
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::slash => {
                    if let Some(u) = ui_k.borrow().as_ref() {
                        if !u.search_active.get() {
                            u.set_search_active(true);
                            return glib::Propagation::Stop;
                        }
                    }
                    glib::Propagation::Proceed
                }
                _ => glib::Propagation::Proceed,
            }
        });
        built.window.add_controller(key_ctrl);

        built
    }
}

impl BuiltUi {
    fn set_reduced_motion(&self, reduced: bool) {
        motion::set_class(&self.window, "reduced-motion", reduced);
        self.content_stack
            .set_transition_duration(if reduced { 0 } else { motion::dur(150) });
        self.pane_stack
            .set_transition_duration(if reduced { 0 } else { motion::dur(160) });
    }

    /// Terapkan mode tampilan: kartu tengah (default) atau attach bawah
    /// menempel tepi layar seperti kartu widget jam.
    fn apply_attach_mode(&self, attach: bool) {
        motion::set_class(&self.card, "sp-attach-bottom", attach);
        motion::set_class(&self.scrim, "sp-attach-bottom", attach);
        self.shape.area.set_visible(attach);
        if attach {
            self.shape.area.queue_draw();
        }
        // Ruang telinga (rounded keluar) di kiri-kanan kartu saat attach.
        self.card.set_margin_start(if attach { 18 } else { 0 });
        self.card.set_margin_end(if attach { 18 } else { 0 });
        self.card.set_overflow(if attach {
            gtk::Overflow::Hidden
        } else {
            gtk::Overflow::Visible
        });
        self.revealer
            .set_valign(if attach { Align::End } else { Align::Center });
    }

    fn select_tab(&self, id: &str) {
        if self.content_stack.visible_child_name().as_deref() == Some(id) {
            return;
        }
        self.content_stack.set_visible_child_name(id);
        for (idx, &(btn_id, ref btn)) in self.nav_buttons.iter().enumerate() {
            let active = btn_id == id;
            motion::set_class(btn, "active", active);
            if active {
                self.active_tab_idx.set(idx);
            }
        }
        // Pastikan grup sidebar induk otomatis terbuka saat pindah tab via search / Ctrl+Tab
        for (ids, rev, chevron) in &self.nav_groups {
            if ids.contains(&id) {
                rev.set_reveal_child(true);
                chevron.set_icon_name(Some("pan-down-symbolic"));
            }
        }
    }

    fn step_tab(&self, delta: isize) {
        if self.nav_buttons.is_empty() {
            return;
        }
        self.set_search_active(false);
        let len = self.nav_buttons.len() as isize;
        let next = (self.active_tab_idx.get() as isize + delta).rem_euclid(len) as usize;
        if let Some(&(id, _)) = self.nav_buttons.get(next) {
            self.select_tab(id);
        }
    }

    fn set_search_active(&self, active: bool) {
        if !active && !self.search_active.get() {
            return;
        }
        self.search_active.set(active);
        motion::set_class(&self.search_btn, "active", active);
        if active {
            self.populate_search_results(&self.search_entry.text());
            self.pane_stack.set_visible_child_name("search");
            self.search_entry.grab_focus();
        } else {
            self.pane_stack.set_visible_child_name("tabs");
            self.search_entry.set_text("");
        }
    }

    fn populate_search_results(&self, raw_query: &str) {
        while let Some(child) = self.search_results_box.first_child() {
            self.search_results_box.remove(&child);
        }

        let tokens: Vec<String> = raw_query
            .trim()
            .to_ascii_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect();

        let entries = self.ctx.search_index.borrow();
        let matched: Vec<SearchEntry> = entries
            .iter()
            .filter(|e| {
                if tokens.is_empty() {
                    return true;
                }
                let hay = format!(
                    "{} {} {} {} {}",
                    e.title, e.desc, e.section, e.tab_title, e.keywords
                )
                .to_ascii_lowercase();
                tokens.iter().all(|t| hay.contains(t.as_str()))
            })
            .cloned()
            .collect();
        drop(entries);

        *self.search_matches.borrow_mut() = matched.clone();

        if matched.is_empty() {
            self.search_results_box.append(
                &Label::builder()
                    .label("Tidak ada pengaturan yang cocok")
                    .halign(Align::Center)
                    .css_classes(["sp-row-desc", "sp-search-empty"])
                    .build(),
            );
            return;
        }

        for entry in matched {
            let row = Box::builder()
                .orientation(Orientation::Horizontal)
                .spacing(12)
                .build();

            let text_col = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(2)
                .hexpand(true)
                .build();
            text_col.append(
                &Label::builder()
                    .label(format!("{} › {}", entry.tab_title, entry.section))
                    .halign(Align::Start)
                    .css_classes(["sp-search-crumb"])
                    .build(),
            );
            text_col.append(
                &Label::builder()
                    .label(&entry.title)
                    .halign(Align::Start)
                    .css_classes(["sp-row-title"])
                    .build(),
            );
            if !entry.desc.is_empty() {
                text_col.append(
                    &Label::builder()
                        .label(&entry.desc)
                        .halign(Align::Start)
                        .wrap(true)
                        .css_classes(["sp-row-desc"])
                        .build(),
                );
            }

            row.append(&text_col);
            row.append(
                &Image::builder()
                    .icon_name("go-next-symbolic")
                    .pixel_size(14)
                    .build(),
            );

            let btn = Button::builder()
                .child(&row)
                .can_focus(false)
                .css_classes(["sp-search-item"])
                .build();

            let stack_ref = self.content_stack.clone();
            let pane_ref = self.pane_stack.clone();
            let nav_btns = self.nav_buttons.clone();
            let nav_grps = self.nav_groups.clone();
            let tab_idx_ref = self.active_tab_idx.clone();
            let sbtn_ref = self.search_btn.clone();
            let sact_ref = self.search_active.clone();
            let sentry_ref = self.search_entry.clone();
            let e_jump = entry.clone();

            btn.connect_clicked(move |_| {
                sact_ref.set(false);
                motion::set_class(&sbtn_ref, "active", false);
                pane_ref.set_visible_child_name("tabs");
                sentry_ref.set_text("");

                stack_ref.set_visible_child_name(e_jump.tab_id);
                for (idx, &(bid, ref b)) in nav_btns.iter().enumerate() {
                    let active = bid == e_jump.tab_id;
                    motion::set_class(b, "active", active);
                    if active {
                        tab_idx_ref.set(idx);
                    }
                }
                for (ids, rev, chev) in &nav_grps {
                    if ids.contains(&e_jump.tab_id) {
                        rev.set_reveal_child(true);
                        chev.set_icon_name(Some("pan-down-symbolic"));
                    }
                }
                scroll_and_flash(&e_jump);
            });

            self.search_results_box.append(&btn);
        }
    }

    fn jump_to_entry(&self, entry: &SearchEntry) {
        self.set_search_active(false);
        self.select_tab(entry.tab_id);
        scroll_and_flash(entry);
    }
}

fn scroll_and_flash(entry: &SearchEntry) {
    let e = entry.clone();
    glib::idle_add_local_once(move || {
        if let Some(child) = e.scroller.child() {
            if let Some(bounds) = e.row_box.compute_bounds(&child) {
                let vadj = e.scroller.vadjustment();
                let target_y = (bounds.y() as f64 - 80.0).max(0.0);
                let max_y = (vadj.upper() - vadj.page_size()).max(0.0);
                vadj.set_value(target_y.min(max_y));
            }
        }
        e.flash_highlight();
    });
}
