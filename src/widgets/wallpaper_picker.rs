use crate::desktop::{is_video_path, DesktopHandle, VIDEO_EXTS};
use crate::motion;
use crate::settings::{Settings, WallpaperLayout};
use crate::theme;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{
    gdk, gio, glib, graphene, gsk, Align, Application, ApplicationWindow, Box, Button, ContentFit,
    Entry, EventControllerKey, EventControllerScroll, EventControllerScrollFlags, FileDialog,
    FileFilter, FlowBox, GestureClick, Image, Label, Orientation, Overflow, Overlay, Picture,
    ScrolledWindow, SelectionMode, Stack, StackTransitionType,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "avif"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WallMode {
    Static,
    Live,
}

/// Pemilih wallpaper dengan koreografi animasi Serpantinum (`WallpaperPicker.qml` + `WallpaperStyleCard.qml`):
/// - Pill toolbar mengambang di atas turun lembut (`translateY -44 -> 0`) saat dibuka
/// - Panggung galeri skala & fade halus (`scale 0.95 -> 1.0`) dengan crossfade antar mode **Biasa ⇄ Live**
/// - Thumbnail di-decode asinkron di background + cache disk 260px sehingga buka picker instan (<30ms)
///   dan tiap kartu fade-in halus saat siap (`.wallpick-pic.ready`), tanpa membekukan animasi GTK
/// - Kartu memiliki dim veil yang terangkat saat hover/aktif serta cincin aksen yang berpindah in-place.
#[derive(Clone)]
pub struct WallpaperPicker {
    window: ApplicationWindow,
    scrim: Box,
    stage: Box,
    stage_meta: Box,
    stage_stack: Stack,
    grids: [FlowBox; 2],
    active_grid: Rc<Cell<usize>>,
    cards: Rc<RefCell<Vec<(PathBuf, Button)>>>,
    dir_label: Label,
    search_entry: Entry,
    clear_search_btn: Button,
    static_tab_btn: Button,
    live_tab_btn: Button,
    clear_btn: Button,
    mode: Rc<Cell<WallMode>>,
    desktop: DesktopHandle,
    settings: Rc<RefCell<Settings>>,
    all_files: Rc<RefCell<Vec<PathBuf>>>,
    anim_gen: Rc<Cell<u64>>,
    thumb_cancel: Rc<RefCell<Option<Arc<AtomicBool>>>>,
    slanted_view: SlantedView,
    slanted_caption: Label,
    slanted_files: Rc<RefCell<Vec<PathBuf>>>,
    slanted_cache: Rc<RefCell<std::collections::HashMap<PathBuf, Option<gdk::Texture>>>>,
    slanted_pending: Rc<RefCell<std::collections::HashSet<PathBuf>>>,
    slanted_idx: Rc<Cell<usize>>,
    slanted_pos: Rc<Cell<f64>>,
    slanted_target: Rc<Cell<f64>>,
    slanted_animating: Rc<Cell<bool>>,
    slanted_scroll_accum: Rc<Cell<f64>>,
    slanted_last_frame_us: Rc<Cell<i64>>,
}

impl WallpaperPicker {
    pub fn new(
        app: &Application,
        desktop: DesktopHandle,
        settings: Rc<RefCell<Settings>>,
    ) -> Self {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["wallpick-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-wallpaper");
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        window.set_exclusive_zone(-1);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Right, true);

        let scrim = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(16)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .css_classes(["wallpick-scrim"])
            .build();

        // 1. Pill Toolbar atas mengambang ala `filterBarBackground` Serpantinum
        let toolbar_pill = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(10)
            .halign(Align::Center)
            .valign(Align::Start)
            .css_classes(["wallpick-toolbar-pill"])
            .build();

        let mode_tabs = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(3)
            .css_classes(["wallpick-tabs"])
            .build();

        let static_tab_btn = make_tab_btn("image-x-generic-symbolic", "Biasa");
        static_tab_btn.add_css_class("active");
        let live_tab_btn = make_tab_btn("video-x-generic-symbolic", "Live");
        mode_tabs.append(&static_tab_btn);
        mode_tabs.append(&live_tab_btn);

        let search_box = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .width_request(230)
            .css_classes(["wallpick-search-box"])
            .build();
        search_box.append(
            &Image::builder()
                .icon_name("system-search-symbolic")
                .pixel_size(14)
                .css_classes(["wallpick-search-icon"])
                .build(),
        );
        let search_entry = Entry::builder()
            .placeholder_text("Cari wallpaper...")
            .hexpand(true)
            .has_frame(false)
            .css_classes(["wallpick-search-input"])
            .build();
        let clear_search_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(12)
                    .build(),
            )
            .visible(false)
            .can_focus(false)
            .css_classes(["wallpick-mini-close"])
            .build();
        search_box.append(&search_entry);
        search_box.append(&clear_search_btn);

        let folder_btn = make_toolbar_action(
            "folder-open-symbolic",
            "Folder",
            "Ubah folder sumber wallpaper",
            "wallpick-action-btn",
        );
        let file_btn = make_toolbar_action(
            "document-open-symbolic",
            "File",
            "Pilih satu file gambar atau video live",
            "wallpick-action-btn",
        );
        let clear_btn = make_toolbar_action(
            "edit-clear-symbolic",
            "Hapus",
            "Kembali ke latar belakang tema",
            "wallpick-action-btn",
        );
        clear_btn.add_css_class("danger");

        let close_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(15)
                    .build(),
            )
            .width_request(30)
            .height_request(30)
            .can_focus(false)
            .tooltip_text("Tutup (Esc)")
            .css_classes(["wallpick-close-btn"])
            .build();

        toolbar_pill.append(&mode_tabs);
        toolbar_pill.append(&search_box);
        toolbar_pill.append(&folder_btn);
        toolbar_pill.append(&file_btn);
        toolbar_pill.append(&clear_btn);
        toolbar_pill.append(&close_btn);

        // 2. Panggung Galeri tengah (`styleLoader` Serpantinum)
        let stage = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .width_request(920)
            .height_request(540)
            .halign(Align::Center)
            .valign(Align::Center)
            .vexpand(true)
            .css_classes(["wallpick-stage"])
            .build();

        let stage_meta = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .css_classes(["wallpick-stage-header"])
            .build();
        stage_meta.append(
            &Image::builder()
                .icon_name("preferences-desktop-wallpaper")
                .pixel_size(16)
                .css_classes(["wallpick-stage-icon"])
                .build(),
        );
        stage_meta.append(
            &Label::builder()
                .label("Wallpapers")
                .css_classes(["wallpick-title"])
                .build(),
        );
        let dir_label = Label::builder()
            .label("")
            .halign(Align::End)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .css_classes(["wallpick-subtitle"])
            .build();
        stage_meta.append(&dir_label);

        let stage_stack = Stack::builder()
            .transition_type(StackTransitionType::Crossfade)
            .transition_duration(if motion::reduced_motion() {
                0
            } else {
                motion::dur(200)
            })
            .hexpand(true)
            .vexpand(true)
            .build();

        let make_grid_page = || {
            let flow = FlowBox::builder()
                .selection_mode(SelectionMode::None)
                .homogeneous(true)
                .min_children_per_line(3)
                .max_children_per_line(4)
                .row_spacing(12)
                .column_spacing(12)
                .valign(Align::Start)
                .css_classes(["wallpick-grid"])
                .build();
            let sc = ScrolledWindow::builder()
                .child(&flow)
                .hexpand(true)
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build();
            (flow, sc)
        };

        let (grid_a, sc_a) = make_grid_page();
        let (grid_b, sc_b) = make_grid_page();
        stage_stack.add_named(&sc_a, Some("g0"));
        stage_stack.add_named(&sc_b, Some("g1"));

        // Mode Carousel Miring (GPU-accelerated GSK Snapshot ala Serpantinum SceneGraph)
        let slanted_files: Rc<RefCell<Vec<PathBuf>>> = Rc::new(RefCell::new(Vec::new()));
        let slanted_cache: Rc<RefCell<std::collections::HashMap<PathBuf, Option<gdk::Texture>>>> =
            Rc::new(RefCell::new(std::collections::HashMap::new()));
        let slanted_pending: Rc<RefCell<std::collections::HashSet<PathBuf>>> =
            Rc::new(RefCell::new(std::collections::HashSet::new()));
        let slanted_idx = Rc::new(Cell::new(0usize));
        let slanted_pos = Rc::new(Cell::new(0.0_f64));
        let slanted_target = Rc::new(Cell::new(0.0_f64));
        let slanted_animating = Rc::new(Cell::new(false));
        let slanted_scroll_accum = Rc::new(Cell::new(0.0_f64));
        let slanted_last_frame_us = Rc::new(Cell::new(0i64));

        let slanted_view = SlantedView::new(
            slanted_files.clone(),
            slanted_cache.clone(),
            slanted_pos.clone(),
            settings.clone(),
        );
        let slanted_prev_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("go-previous-symbolic")
                    .pixel_size(15)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Sebelumnya (←)")
            .css_classes(["wallpick-slanted-arrow"])
            .build();
        let slanted_caption = Label::builder()
            .label("")
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .max_width_chars(44)
            .css_classes(["wallpick-slanted-caption"])
            .build();
        let slanted_next_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("go-next-symbolic")
                    .pixel_size(15)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Berikutnya (→)")
            .css_classes(["wallpick-slanted-arrow"])
            .build();
        let slanted_nav = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(4)
            .halign(Align::Center)
            .valign(Align::End)
            .margin_bottom(76)
            .css_classes(["wallpick-slanted-nav"])
            .build();
        slanted_nav.append(&slanted_prev_btn);
        slanted_nav.append(&slanted_caption);
        slanted_nav.append(&slanted_next_btn);

        let slanted_overlay = Overlay::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .child(&slanted_view)
            .build();
        slanted_overlay.add_overlay(&slanted_nav);
        stage_stack.add_named(&slanted_overlay, Some("slanted"));
        stage_stack.set_visible_child_name("g0");

        stage.append(&stage_meta);
        stage.append(&stage_stack);

        scrim.append(&toolbar_pill);
        scrim.append(&stage);

        if motion::reduced_motion() {
            window.add_css_class("reduced-motion");
        }
        window.set_child(Some(&scrim));

        let picker = Self {
            window: window.clone(),
            scrim: scrim.clone(),
            stage: stage.clone(),
            stage_meta: stage_meta.clone(),
            stage_stack,
            grids: [grid_a, grid_b],
            active_grid: Rc::new(Cell::new(0)),
            cards: Rc::new(RefCell::new(Vec::new())),
            dir_label,
            search_entry: search_entry.clone(),
            clear_search_btn: clear_search_btn.clone(),
            static_tab_btn: static_tab_btn.clone(),
            live_tab_btn: live_tab_btn.clone(),
            clear_btn: clear_btn.clone(),
            mode: Rc::new(Cell::new(WallMode::Static)),
            desktop,
            settings,
            all_files: Rc::new(RefCell::new(Vec::new())),
            anim_gen: Rc::new(Cell::new(0)),
            thumb_cancel: Rc::new(RefCell::new(None)),
            slanted_view: slanted_view.clone(),
            slanted_caption,
            slanted_files,
            slanted_cache,
            slanted_pending,
            slanted_idx,
            slanted_pos,
            slanted_target,
            slanted_animating,
            slanted_scroll_accum,
            slanted_last_frame_us,
        };

        // Tombol panah kiri/kanan pada pill caption mengambang
        {
            let p_prev = picker.clone();
            slanted_prev_btn.connect_clicked(move |_| p_prev.step_slanted(-1));
            let p_next = picker.clone();
            slanted_next_btn.connect_clicked(move |_| p_next.step_slanted(1));
        }
        // Interaksi scroll dengan akumulasi ala Serpantinum (`scrollAccum` + `scrollThreshold`)
        {
            let p_scroll = picker.clone();
            let sc = EventControllerScroll::new(
                EventControllerScrollFlags::VERTICAL | EventControllerScrollFlags::HORIZONTAL,
            );
            sc.connect_scroll(move |_, dx, dy| {
                let d = if dy.abs() >= dx.abs() { dy } else { dx };
                if d.abs() > 0.01 {
                    let accum = p_scroll.slanted_scroll_accum.get() + d;
                    if accum.abs() >= 0.72 {
                        let steps = (accum.abs() / 0.72).floor().min(3.0) as isize;
                        let dir = if accum > 0.0 { 1 } else { -1 };
                        p_scroll.step_slanted(dir * steps);
                        p_scroll.slanted_scroll_accum.set(0.0);
                    } else {
                        p_scroll.slanted_scroll_accum.set(accum);
                    }
                }
                glib::Propagation::Stop
            });
            slanted_view.add_controller(sc);
        }
        // Interaksi drag / swipe mouse & touchpad agar bisa digeser bebas tanpa scroll!
        {
            let drag = gtk::GestureDrag::builder().button(1).build();
            let drag_start_pos = Rc::new(Cell::new(0.0_f64));
            let dragged = Rc::new(Cell::new(false));
            {
                let p_begin = picker.clone();
                let dsp = drag_start_pos.clone();
                let dg = dragged.clone();
                drag.connect_drag_begin(move |_, _, _| {
                    dsp.set(p_begin.slanted_target.get());
                    dg.set(false);
                });
            }
            {
                let p_upd = picker.clone();
                let dsp = drag_start_pos.clone();
                let dg = dragged.clone();
                drag.connect_drag_update(move |_, ox, _| {
                    if ox.abs() > 6.0 {
                        dg.set(true);
                    }
                    if dg.get() {
                        let len = p_upd.slanted_files.borrow().len();
                        if len == 0 {
                            return;
                        }
                        let next_t = dsp.get() - ox / 170.0;
                        p_upd.slanted_target.set(next_t);
                        p_upd.slanted_pos.set(next_t);
                        let li = (next_t.round() as isize).rem_euclid(len as isize) as usize;
                        if li != p_upd.slanted_idx.get() {
                            p_upd.slanted_idx.set(li);
                            p_upd.update_slanted_caption();
                            p_upd.prefetch_slanted_thumbs(li);
                        }
                        p_upd.slanted_view.queue_draw();
                    }
                });
            }
            {
                let p_end = picker.clone();
                let dg = dragged.clone();
                drag.connect_drag_end(move |_, ox, _| {
                    if dg.get() {
                        let len = p_end.slanted_files.borrow().len();
                        if len == 0 {
                            return;
                        }
                        let snap = p_end.slanted_target.get().round();
                        // Sedikit bias arah bila swipe cukup jauh
                        let bias = if ox.abs() > 40.0 && (snap - p_end.slanted_target.get()).abs() < 0.15 {
                            if ox < 0.0 { 1.0 } else { -1.0 }
                        } else {
                            0.0
                        };
                        let final_t = snap + bias;
                        p_end.slanted_target.set(final_t);
                        let li = (final_t.round() as isize).rem_euclid(len as isize) as usize;
                        p_end.slanted_idx.set(li);
                        p_end.update_slanted_caption();
                        p_end.prefetch_slanted_thumbs(li);
                        p_end.ensure_slanted_anim();
                    }
                });
            }
            {
                let p_click = picker.clone();
                let dg = dragged.clone();
                let click = GestureClick::builder().button(1).build();
                click.connect_released(move |_, _, x, y| {
                    if !dg.replace(false) {
                        p_click.handle_slanted_click(x, y);
                    }
                });
                slanted_view.add_controller(click);
            }
            slanted_view.add_controller(drag);
        }

        // Tab mode Biasa ⇄ Live
        let p_static = picker.clone();
        static_tab_btn.connect_clicked(move |_| p_static.set_mode(WallMode::Static));
        let p_live = picker.clone();
        live_tab_btn.connect_clicked(move |_| p_live.set_mode(WallMode::Live));

        // Esc & navigasi panah/Enter untuk Carousel Miring (Capture phase agar tidak tertelan GtkEntry)
        let key_ctrl = EventControllerKey::new();
        key_ctrl.set_propagation_phase(gtk::PropagationPhase::Capture);
        let p_esc = picker.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if !p_esc.search_entry.text().is_empty() {
                    p_esc.search_entry.set_text("");
                } else {
                    p_esc.close();
                }
                return glib::Propagation::Stop;
            }
            if p_esc.settings.borrow().wallpaper_layout == WallpaperLayout::Slanted {
                let search_has_text = !p_esc.search_entry.text().is_empty();
                let search_focused =
                    p_esc.search_entry.has_focus() || p_esc.search_entry.is_focus();
                let typing_query = search_focused && search_has_text;

                match key {
                    gdk::Key::Left | gdk::Key::KP_Left if !typing_query => {
                        p_esc.step_slanted(-1);
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::Right | gdk::Key::KP_Right if !typing_query => {
                        p_esc.step_slanted(1);
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::Return | gdk::Key::KP_Enter if !typing_query => {
                        p_esc.apply_slanted_current();
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::h if !search_focused => {
                        p_esc.step_slanted(-1);
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::l if !search_focused => {
                        p_esc.step_slanted(1);
                        return glib::Propagation::Stop;
                    }
                    _ => {}
                }
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key_ctrl);

        // Klik scrim di luar pill toolbar & stage galeri -> tutup mulus
        let click_scrim = GestureClick::builder().button(1).build();
        let p_scrim = picker.clone();
        let stage_ref = stage.clone();
        let tool_ref = toolbar_pill.clone();
        let scrim_ref = scrim.clone();
        click_scrim.connect_pressed(move |_, _, x, y| {
            let pt = gtk::graphene::Point::new(x as f32, y as f32);
            let on_stage = stage_ref
                .compute_bounds(&scrim_ref)
                .is_some_and(|b| b.contains_point(&pt));
            let on_tool = tool_ref
                .compute_bounds(&scrim_ref)
                .is_some_and(|b| b.contains_point(&pt));
            if !on_stage && !on_tool {
                p_scrim.close();
            }
        });
        scrim.add_controller(click_scrim);

        let p_close = picker.clone();
        close_btn.connect_clicked(move |_| p_close.close());

        let p_clear = picker.clone();
        clear_btn.connect_clicked(move |_| {
            p_clear.desktop.set_wallpaper(None);
            p_clear.sync_active_cards();
            p_clear.clear_btn.set_sensitive(false);
        });

        let p_folder = picker.clone();
        folder_btn.connect_clicked(move |_| p_folder.pick_folder());

        let p_file = picker.clone();
        file_btn.connect_clicked(move |_| p_file.pick_single_file());

        let p_search = picker.clone();
        search_entry.connect_changed(move |e| {
            p_search.clear_search_btn.set_visible(!e.text().is_empty());
            p_search.render_grid(false);
        });

        let p_clear_s = picker.clone();
        clear_search_btn.connect_clicked(move |_| {
            p_clear_s.search_entry.set_text("");
            p_clear_s.search_entry.grab_focus();
        });

        picker
    }

    pub fn toggle(&self) {
        if self.window.is_visible() && self.scrim.has_css_class("open") {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn open(&self) {
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);

        self.search_entry.set_text("");
        self.clear_search_btn.set_visible(false);

        let (active_is_live, has_wall) = {
            let s = self.settings.borrow();
            (
                s.wallpaper
                    .as_deref()
                    .is_some_and(|p| is_video_path(Path::new(p))),
                s.wallpaper.is_some(),
            )
        };
        self.clear_btn.set_sensitive(has_wall);

        let init_mode = if active_is_live {
            WallMode::Live
        } else {
            WallMode::Static
        };
        self.mode.set(init_mode);
        motion::set_class(&self.static_tab_btn, "active", init_mode == WallMode::Static);
        motion::set_class(&self.live_tab_btn, "active", init_mode == WallMode::Live);

        // Tampilkan window dulu agar animasi pembukaan langsung berjalan tanpa tunggu decode gambar!
        self.scrim.remove_css_class("open");
        self.window.present();

        let this = self.clone();
        let gen_ref = self.anim_gen.clone();
        glib::idle_add_local_once(move || {
            if gen_ref.get() == gen {
                this.scrim.add_css_class("open");
                this.reload_files(false);
            }
        });
    }

    pub fn close(&self) {
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);
        self.cancel_thumb_worker();

        self.scrim.remove_css_class("open");

        let dur = motion::dur(220);
        if dur == 0 || !self.window.is_visible() {
            self.finish_close();
            return;
        }
        let this = self.clone();
        let gen_ref = self.anim_gen.clone();
        glib::timeout_add_local_once(Duration::from_millis(dur as u64), move || {
            if gen_ref.get() == gen {
                this.finish_close();
            }
        });
    }

    fn finish_close(&self) {
        self.window.set_visible(false);
        self.slanted_animating.set(false);
        // Bebaskan tekstur thumbnail dari RAM segera setelah animasi keluar selesai
        self.cards.borrow_mut().clear();
        self.slanted_cache.borrow_mut().clear();
        self.slanted_pending.borrow_mut().clear();
        for g in &self.grids {
            while let Some(child) = g.first_child() {
                g.remove(&child);
            }
        }
    }

    pub fn set_reduced_motion(&self, reduced: bool) {
        motion::set_class(&self.window, "reduced-motion", reduced);
        self.stage_stack
            .set_transition_duration(if reduced { 0 } else { motion::dur(200) });
    }

    fn cancel_thumb_worker(&self) {
        if let Some(prev) = self.thumb_cancel.borrow_mut().take() {
            prev.store(true, Ordering::Relaxed);
        }
    }

    fn set_mode(&self, next: WallMode) {
        if self.mode.replace(next) == next {
            return;
        }
        motion::set_class(&self.static_tab_btn, "active", next == WallMode::Static);
        motion::set_class(&self.live_tab_btn, "active", next == WallMode::Live);
        self.reload_files(true);
    }

    fn reload_files(&self, crossfade: bool) {
        let mode = self.mode.get();
        let exts = match mode {
            WallMode::Static => IMAGE_EXTS,
            WallMode::Live => VIDEO_EXTS,
        };
        let dir = self.wallpaper_dir();
        let mut files = list_media(&dir, exts);
        if mode == WallMode::Live {
            files.retain(|p| is_video_path(p));
        }

        self.dir_label.set_label(&dir.to_string_lossy());
        *self.all_files.borrow_mut() = files;
        self.render_grid(crossfade);
    }

    fn wallpaper_dir(&self) -> PathBuf {
        if let Some(d) = self.settings.borrow().wallpaper_dir.as_deref() {
            let p = PathBuf::from(d);
            if p.is_dir() {
                return p;
            }
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        let wp = PathBuf::from(&home).join("Pictures/Wallpapers");
        if wp.is_dir() {
            return wp;
        }
        let pics = PathBuf::from(&home).join("Pictures");
        if pics.is_dir() {
            return pics;
        }
        PathBuf::from(home)
    }

    fn render_grid(&self, crossfade: bool) {
        self.cancel_thumb_worker();

        let target_idx = if crossfade {
            1 - self.active_grid.get()
        } else {
            self.active_grid.get()
        };
        let target_grid = &self.grids[target_idx];

        while let Some(child) = target_grid.first_child() {
            target_grid.remove(&child);
        }
        self.cards.borrow_mut().clear();

        let mode = self.mode.get();
        let query = self.search_entry.text().to_string().to_ascii_lowercase();
        let active_wall = self.settings.borrow().wallpaper.clone();
        let files: Vec<PathBuf> = self
            .all_files
            .borrow()
            .iter()
            .filter(|p| {
                query.is_empty()
                    || p.file_name()
                        .map(|n| n.to_string_lossy().to_ascii_lowercase().contains(&query))
                        .unwrap_or(false)
            })
            .cloned()
            .collect();

        // Sinkronkan juga sumber data mode Carousel Miring
        let active_layout = self.settings.borrow().wallpaper_layout;
        *self.slanted_files.borrow_mut() = files.clone();
        if !files.is_empty() {
            let cur = self.slanted_idx.get().min(files.len() - 1);
            let idx = active_wall
                .as_deref()
                .and_then(|aw| files.iter().position(|p| p.to_string_lossy() == aw))
                .unwrap_or(cur);
            self.slanted_idx.set(idx);
            self.slanted_pos.set(idx as f64);
            self.slanted_target.set(idx as f64);
        } else {
            self.slanted_idx.set(0);
            self.slanted_pos.set(0.0);
            self.slanted_target.set(0.0);
        }
        if active_layout == WallpaperLayout::Slanted {
            self.scrim.add_css_class("slanted-mode");
            self.stage.add_css_class("slanted-mode");
            self.stage.set_halign(Align::Fill);
            self.stage.set_valign(Align::Fill);
            self.stage.set_hexpand(true);
            self.stage.set_vexpand(true);
            self.stage.set_width_request(-1);
            self.stage.set_height_request(-1);
            self.stage_meta.set_visible(false);
            self.stage_stack.set_visible_child_name("slanted");
            self.update_slanted_caption();
            self.prefetch_slanted_thumbs(self.slanted_idx.get());
            self.slanted_view.queue_draw();
            return;
        } else {
            self.slanted_animating.set(false);
            self.scrim.remove_css_class("slanted-mode");
            self.stage.remove_css_class("slanted-mode");
            self.stage.set_halign(Align::Center);
            self.stage.set_valign(Align::Center);
            self.stage.set_hexpand(false);
            self.stage.set_vexpand(true);
            self.stage.set_width_request(920);
            self.stage.set_height_request(540);
            self.stage_meta.set_visible(true);
            self.stage_stack
                .set_visible_child_name(if target_idx == 0 { "g0" } else { "g1" });
        }

        if files.is_empty() {
            let empty = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(8)
                .halign(Align::Center)
                .valign(Align::Center)
                .margin_top(60)
                .build();
            let text = match mode {
                WallMode::Static => {
                    "Belum ada gambar di folder ini.\nKlik 'Folder' atau 'File' di pill atas."
                }
                WallMode::Live => {
                    "Belum ada video wallpaper (.mp4 / .webm / .mkv / .gif) di folder ini.\nKlik 'Folder' atau 'File' untuk memilih video live."
                }
            };
            let msg = Label::builder()
                .label(text)
                .justify(gtk::Justification::Center)
                .css_classes(["popup-status"])
                .build();
            empty.append(&msg);
            target_grid.insert(&empty, -1);
            if crossfade {
                self.switch_stage_to(target_idx);
            }
            return;
        }

        let mut new_cards = Vec::with_capacity(files.len());
        let mut pending: Vec<(Picture, PathBuf, bool)> = Vec::new();

        for path in files {
            let is_active = active_wall
                .as_deref()
                .is_some_and(|cur| Path::new(cur) == path.as_path());
            let is_live = is_video_path(&path);

            let thumb_wrap = Overlay::builder()
                .width_request(202)
                .height_request(118)
                .overflow(Overflow::Hidden)
                .css_classes(["wallpick-thumb-wrap"])
                .build();

            let pic = Picture::builder()
                .content_fit(ContentFit::Cover)
                .can_shrink(true)
                .hexpand(true)
                .vexpand(true)
                .css_classes(["wallpick-pic"])
                .build();

            let cached = thumb_cache_path(&path, is_live);
            if cached.is_file() {
                pic.set_filename(Some(&cached));
                pic.add_css_class("ready");
            } else {
                pending.push((pic.clone(), path.clone(), is_live));
            }
            thumb_wrap.set_child(Some(&pic));

            // Dim veil ala `WallpaperStyleCard.qml` (terangkat lembut saat hover atau aktif)
            let dim_veil = Box::builder()
                .hexpand(true)
                .vexpand(true)
                .can_target(false)
                .css_classes(["wallpick-dim-veil"])
                .build();
            thumb_wrap.add_overlay(&dim_veil);

            if is_live {
                let live_badge = Label::builder()
                    .label("LIVE")
                    .halign(Align::End)
                    .valign(Align::Start)
                    .margin_top(7)
                    .margin_end(7)
                    .css_classes(["wallpick-live-badge"])
                    .build();
                thumb_wrap.add_overlay(&live_badge);
            }

            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Wallpaper".to_string());
            let name_lbl = Label::builder()
                .label(&name)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(22)
                .halign(Align::Start)
                .css_classes(["wallpick-name"])
                .build();

            let item = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(6)
                .build();
            item.append(&thumb_wrap);
            item.append(&name_lbl);

            let btn = Button::builder()
                .child(&item)
                .can_focus(false)
                .tooltip_text(path.to_string_lossy().as_ref())
                .css_classes(["wallpick-item"])
                .build();
            motion::set_class(&btn, "active", is_active);

            let this = self.clone();
            let p_apply = path.clone();
            btn.connect_clicked(move |_| {
                this.desktop.set_wallpaper(Some(p_apply.clone()));
                this.clear_btn.set_sensitive(true);
                this.sync_active_cards();
            });

            target_grid.insert(&btn, -1);
            new_cards.push((path, btn));
        }

        *self.cards.borrow_mut() = new_cards;
        if crossfade {
            self.switch_stage_to(target_idx);
        }

        // Decode & cache thumbnail yang belum ada di background thread (0% freeze UI, 0 timer setelah selesai)
        if !pending.is_empty() {
            self.spawn_thumb_worker(pending);
        }
    }

    fn spawn_thumb_worker(&self, jobs: Vec<(Picture, PathBuf, bool)>) {
        let cancel = Arc::new(AtomicBool::new(false));
        *self.thumb_cancel.borrow_mut() = Some(cancel.clone());

        let pic_refs: Vec<Picture> = jobs.iter().map(|(p, _, _)| p.clone()).collect();
        let src_jobs: Vec<(usize, PathBuf, bool)> = jobs
            .into_iter()
            .enumerate()
            .map(|(i, (_, path, is_live))| (i, path, is_live))
            .collect();

        let (tx, rx) = mpsc::channel::<(usize, PathBuf)>();
        let cancel_bg = cancel.clone();
        thread::spawn(move || {
            for (idx, path, is_live) in src_jobs {
                if cancel_bg.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(thumb) = ensure_cached_thumb(&path, is_live) {
                    if tx.send((idx, thumb)).is_err() {
                        return;
                    }
                }
            }
        });

        glib::timeout_add_local(Duration::from_millis(16), move || {
            if cancel.load(Ordering::Relaxed) {
                return glib::ControlFlow::Break;
            }
            loop {
                match rx.try_recv() {
                    Ok((idx, thumb)) => {
                        if let Some(pic) = pic_refs.get(idx) {
                            pic.set_filename(Some(&thumb));
                            pic.add_css_class("ready");
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
                    Err(mpsc::TryRecvError::Disconnected) => return glib::ControlFlow::Break,
                }
            }
        });
    }

    fn switch_stage_to(&self, next_idx: usize) {
        let prev_idx = self.active_grid.replace(next_idx);
        let dur = motion::dur(200);
        self.stage_stack.set_transition_duration(dur);
        self.stage_stack
            .set_visible_child_name(if next_idx == 0 { "g0" } else { "g1" });

        if prev_idx != next_idx {
            let old_grid = self.grids[prev_idx].clone();
            glib::timeout_add_local_once(Duration::from_millis((dur + 30) as u64), move || {
                while let Some(child) = old_grid.first_child() {
                    old_grid.remove(&child);
                }
            });
        }
    }

    /// Update kelas `.active` in-place agar animasi scale, cincin aksen, dan dim veil
    /// berjalan mulus tanpa memuat ulang thumbnail dari disk.
    fn sync_active_cards(&self) {
        let active_wall = self.settings.borrow().wallpaper.clone();
        for (path, btn) in self.cards.borrow().iter() {
            let active = active_wall
                .as_deref()
                .is_some_and(|cur| Path::new(cur) == path.as_path());
            motion::set_class(btn, "active", active);
        }
    }

    fn pick_folder(&self) {
        let dialog = FileDialog::builder().title("Pilih Folder Wallpaper").build();
        dialog.set_initial_folder(Some(&gio::File::for_path(self.wallpaper_dir())));

        self.close();
        let this = self.clone();
        dialog.select_folder(
            None::<&ApplicationWindow>,
            gio::Cancellable::NONE,
            move |res| {
                if let Ok(folder) = res {
                    if let Some(path) = folder.path() {
                        let mut s = this.settings.borrow_mut();
                        s.wallpaper_dir = Some(path.to_string_lossy().to_string());
                        s.save();
                    }
                }
                this.open();
            },
        );
    }

    fn pick_single_file(&self) {
        let img_filter = FileFilter::new();
        img_filter.set_name(Some("Wallpaper Biasa (PNG, JPG, WebP)"));
        img_filter.add_mime_type("image/*");

        let vid_filter = FileFilter::new();
        vid_filter.set_name(Some("Wallpaper Live (MP4, WebM, MKV, GIF)"));
        vid_filter.add_mime_type("video/*");
        vid_filter.add_mime_type("image/gif");

        let filters = gio::ListStore::new::<FileFilter>();
        if self.mode.get() == WallMode::Live {
            filters.append(&vid_filter);
            filters.append(&img_filter);
        } else {
            filters.append(&img_filter);
            filters.append(&vid_filter);
        }

        let dialog = FileDialog::builder()
            .title("Pilih File Wallpaper")
            .filters(&filters)
            .build();
        dialog.set_initial_folder(Some(&gio::File::for_path(self.wallpaper_dir())));

        self.close();
        let this = self.clone();
        dialog.open(
            None::<&ApplicationWindow>,
            gio::Cancellable::NONE,
            move |res| {
                if let Ok(file) = res {
                    if let Some(path) = file.path() {
                        if let Some(parent) = path.parent() {
                            let mut s = this.settings.borrow_mut();
                            s.wallpaper_dir = Some(parent.to_string_lossy().to_string());
                            s.save();
                        }
                        this.desktop.set_wallpaper(Some(path));
                    }
                }
            },
        );
    }
}

fn make_tab_btn(icon: &str, label: &str) -> Button {
    let inner = Box::new(Orientation::Horizontal, 6);
    inner.set_halign(Align::Center);
    inner.append(&Image::builder().icon_name(icon).pixel_size(14).build());
    inner.append(&Label::new(Some(label)));
    Button::builder()
        .child(&inner)
        .can_focus(false)
        .css_classes(["wallpick-tab"])
        .build()
}

fn make_toolbar_action(icon: &str, label: &str, tooltip: &str, css: &str) -> Button {
    let inner = Box::new(Orientation::Horizontal, 5);
    inner.set_halign(Align::Center);
    inner.append(&Image::builder().icon_name(icon).pixel_size(13).build());
    inner.append(&Label::new(Some(label)));
    Button::builder()
        .child(&inner)
        .can_focus(false)
        .tooltip_text(tooltip)
        .css_classes([css])
        .build()
}

fn thumb_cache_path(path: &Path, is_live: bool) -> PathBuf {
    let cache_base = std::env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            PathBuf::from(home).join(".cache")
        });
    let sub = if is_live {
        "dawnshell/vthumbs"
    } else {
        "dawnshell/wthumbs"
    };
    let thumb_dir = cache_base.join(sub);
    let _ = std::fs::create_dir_all(&thumb_dir);

    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut hasher);
    }
    thumb_dir.join(format!("{:016x}.jpg", hasher.finish()))
}

fn extract_video_thumb(path: &Path, thumb: &Path, width: u32) -> bool {
    let is_gif = path
        .extension()
        .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("gif"));
    if is_gif {
        let h = ((width as f64) * 0.6).round() as i32;
        if let Ok(pb) = Pixbuf::from_file_at_scale(path, width as i32, h, true) {
            if pb.savev(thumb, "jpeg", &[("quality", "88")]).is_ok()
                && std::fs::metadata(thumb).is_ok_and(|m| m.len() > 0)
            {
                return true;
            }
        }
    }

    let scale = format!("scale={width}:-2");
    for seek in ["00:00:00.5", "0"] {
        let ok = Command::new("ffmpeg")
            .args([
                "-y",
                "-loglevel",
                "error",
                "-ss",
                seek,
                "-i",
                path.to_string_lossy().as_ref(),
                "-frames:v",
                "1",
                "-vf",
                &scale,
                "-q:v",
                "4",
                "-f",
                "image2",
                thumb.to_string_lossy().as_ref(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if ok && std::fs::metadata(thumb).is_ok_and(|m| m.len() > 0) {
            return true;
        }
        let _ = std::fs::remove_file(thumb);
    }
    false
}

fn ensure_cached_thumb(path: &Path, is_live: bool) -> Option<PathBuf> {
    let thumb = thumb_cache_path(path, is_live);
    if std::fs::metadata(&thumb).is_ok_and(|m| m.len() > 0) {
        return Some(thumb);
    }

    if is_live {
        return extract_video_thumb(path, &thumb, 320).then_some(thumb);
    }

    let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, 260, 152, true).ok()?;
    pixbuf.savev(&thumb, "jpeg", &[("quality", "88")]).ok()?;
    std::fs::metadata(&thumb)
        .is_ok_and(|m| m.len() > 0)
        .then_some(thumb)
}

/// Pindai file gambar/video di folder & 1 tingkat subfolder.
fn list_media(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut subdirs = Vec::new();

    let collect = |folder: &Path, collect_subs: bool, out: &mut Vec<PathBuf>, subs: &mut Vec<PathBuf>| {
        let Ok(rd) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if p.is_dir() {
                if collect_subs {
                    subs.push(p);
                }
                continue;
            }
            if std::fs::metadata(&p).is_ok_and(|m| m.len() == 0) {
                continue;
            }
            let ext = p
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if p.is_file() && exts.contains(&ext.as_str()) {
                out.push(p);
            }
        }
    };

    collect(dir, true, &mut out, &mut subdirs);
    for sub in subdirs {
        collect(&sub, false, &mut out, &mut Vec::new());
    }
    out.sort_by_key(|p| p.to_string_lossy().to_ascii_lowercase());
    out
}

struct SlantedState {
    files: Rc<RefCell<Vec<PathBuf>>>,
    cache: Rc<RefCell<std::collections::HashMap<PathBuf, Option<gdk::Texture>>>>,
    pos: Rc<Cell<f64>>,
    settings: Rc<RefCell<Settings>>,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct SlantedView {
        pub(super) state: RefCell<Option<SlantedState>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SlantedView {
        const NAME: &'static str = "DawnShellSlantedView";
        type Type = super::SlantedView;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for SlantedView {}

    impl WidgetImpl for SlantedView {
        fn measure(&self, orientation: Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                Orientation::Horizontal => (320, 1280, -1, -1),
                Orientation::Vertical => (360, 560, -1, -1),
                _ => (0, 0, -1, -1),
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let w = widget.width() as f32;
            let h = widget.height() as f32;
            if w <= 4.0 || h <= 4.0 {
                return;
            }
            let guard = self.state.borrow();
            let Some(st) = guard.as_ref() else {
                return;
            };
            let files = st.files.borrow();
            if files.is_empty() {
                return;
            }
            let cache = st.cache.borrow();
            let pos = st.pos.get();
            let active_wall = st.settings.borrow().wallpaper.clone();
            snapshot_slanted_carousel(snapshot, w, h, &files, &cache, pos, active_wall.as_deref());
        }
    }
}

glib::wrapper! {
    pub struct SlantedView(ObjectSubclass<imp::SlantedView>)
        @extends gtk::Widget;
}

impl SlantedView {
    fn new(
        files: Rc<RefCell<Vec<PathBuf>>>,
        cache: Rc<RefCell<std::collections::HashMap<PathBuf, Option<gdk::Texture>>>>,
        pos: Rc<Cell<f64>>,
        settings: Rc<RefCell<Settings>>,
    ) -> Self {
        let obj: Self = glib::Object::new();
        obj.set_hexpand(true);
        obj.set_vexpand(true);
        obj.set_can_target(true);
        *obj.imp().state.borrow_mut() = Some(SlantedState {
            files,
            cache,
            pos,
            settings,
        });
        obj
    }
}

impl WallpaperPicker {
    fn update_slanted_caption(&self) {
        let files = self.slanted_files.borrow();
        if files.is_empty() {
            self.slanted_caption.set_label("Belum ada wallpaper di folder ini");
            return;
        }
        let len = files.len();
        let idx = self.slanted_idx.get().min(len - 1);
        let name = files[idx]
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.slanted_caption
            .set_label(&format!("{}  •  {}/{}", name, idx + 1, len));
    }

    fn step_slanted(&self, delta: isize) {
        let len = self.slanted_files.borrow().len();
        if len == 0 {
            return;
        }
        let mut target = self.slanted_target.get() + delta as f64;
        if len <= 15 {
            target = target.clamp(0.0, (len - 1) as f64);
        }
        self.slanted_target.set(target);
        let logical_idx = (target.round() as isize).rem_euclid(len as isize) as usize;
        self.slanted_idx.set(logical_idx);
        self.update_slanted_caption();
        self.prefetch_slanted_thumbs(logical_idx);
        if motion::reduced_motion() {
            self.slanted_pos.set(target);
            self.slanted_view.queue_draw();
        } else {
            self.ensure_slanted_anim();
        }
    }

    fn apply_slanted_current(&self) {
        let path = self
            .slanted_files
            .borrow()
            .get(self.slanted_idx.get())
            .cloned();
        if let Some(p) = path {
            let p_str = p.to_string_lossy().to_string();
            self.desktop.set_wallpaper(Some(p));
            {
                let mut s = self.settings.borrow_mut();
                s.wallpaper = Some(p_str);
                s.save();
            }
            self.clear_btn.set_sensitive(true);
            self.slanted_view.queue_draw();
        }
    }

    fn handle_slanted_click(&self, click_x: f64, click_y: f64) {
        let w = self.slanted_view.width() as f64;
        let h = self.slanted_view.height() as f64;
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        let center_h = (h * 0.56).clamp(280.0, 440.0);
        let cy = h * 0.46;
        // Klik area kosong jauh di atas/bawah carousel -> tutup picker
        if click_y < cy - center_h * 0.56 || click_y > cy + center_h * 0.56 {
            self.close();
            return;
        }
        let center_w = (w * 0.36).clamp(380.0, 560.0);
        let cx = w * 0.5;
        let left_bound = cx - center_w * 0.5;
        let right_bound = cx + center_w * 0.5;

        if click_x >= left_bound && click_x <= right_bound {
            self.apply_slanted_current();
        } else {
            let side_step = (w * 0.088).clamp(96.0, 148.0);
            let delta = if click_x < left_bound {
                -(((left_bound - click_x) / side_step).floor() as isize + 1).clamp(1, 5)
            } else {
                (((click_x - right_bound) / side_step).floor() as isize + 1).clamp(1, 5)
            };
            self.step_slanted(delta);
        }
    }

    /// Loop animasi tersinkronisasi VSync monitor (`add_tick_callback`),
    /// otomatis berhenti begitu posisi tenang (0% CPU saat idle).
    fn ensure_slanted_anim(&self) {
        if self.slanted_animating.replace(true) {
            return;
        }
        self.slanted_last_frame_us.set(0);
        let pos_cell = self.slanted_pos.clone();
        let target_cell = self.slanted_target.clone();
        let animating = self.slanted_animating.clone();
        let last_us_cell = self.slanted_last_frame_us.clone();

        self.slanted_view.add_tick_callback(move |widget, clock| {
            if !animating.get() {
                return glib::ControlFlow::Break;
            }
            let now_us = clock.frame_time();
            let prev_us = last_us_cell.replace(now_us);
            let dt = if prev_us > 0 {
                ((now_us - prev_us) as f64 / 1_000_000.0).clamp(0.001, 0.05)
            } else {
                1.0 / 60.0
            };

            let pos = pos_cell.get();
            let target = target_cell.get();
            let diff = target - pos;
            if diff.abs() < 0.001 {
                pos_cell.set(target);
                animating.set(false);
                widget.queue_draw();
                return glib::ControlFlow::Break;
            }
            // Frame-rate independent exponential ease-out (rasa OutCubic/OutQuint Serpantinum)
            let alpha = 1.0 - (-dt * 11.5).exp();
            pos_cell.set(pos + diff * alpha);
            widget.queue_draw();
            glib::ControlFlow::Continue
        });
    }

    /// Prefetch thumbnail di sekitar indeks aktif ke cache disk & unggah `gdk::Texture` sekali ke GPU.
    fn prefetch_slanted_thumbs(&self, center_idx: usize) {
        let files = self.slanted_files.borrow();
        let len = files.len();
        if len == 0 {
            return;
        }

        let mut to_load: Vec<PathBuf> = Vec::new();
        let radius = 7isize.min((len as isize + 1) / 2);
        {
            let cache = self.slanted_cache.borrow();
            let mut pending = self.slanted_pending.borrow_mut();
            for off in 0..=radius {
                let candidates = if off == 0 {
                    vec![0isize]
                } else {
                    vec![off, -off]
                };
                for d in candidates {
                    let i = (center_idx as isize + d).rem_euclid(len as isize) as usize;
                    let p = &files[i];
                    if !cache.contains_key(p) && !pending.contains(p) {
                        pending.insert(p.clone());
                        to_load.push(p.clone());
                    }
                }
            }
        }

        if to_load.is_empty() {
            return;
        }

        let (tx, rx) = mpsc::channel::<(PathBuf, Option<PathBuf>)>();
        thread::spawn(move || {
            for path in to_load {
                let thumb = ensure_slanted_cached_thumb(&path);
                if tx.send((path, thumb)).is_err() {
                    return;
                }
            }
        });

        let cache_ref = self.slanted_cache.clone();
        let pending_ref = self.slanted_pending.clone();
        let view = self.slanted_view.clone();
        let files_ref = self.slanted_files.clone();
        let idx_ref = self.slanted_idx.clone();

        glib::timeout_add_local(Duration::from_millis(16), move || {
            let mut updated = false;
            loop {
                match rx.try_recv() {
                    Ok((path, thumb_opt)) => {
                        pending_ref.borrow_mut().remove(&path);
                        let tex = thumb_opt.and_then(|t| gdk::Texture::from_filename(&t).ok());
                        let mut c = cache_ref.borrow_mut();
                        if c.len() > 48 {
                            let cur = idx_ref.get();
                            let fl = files_ref.borrow();
                            let keep: std::collections::HashSet<&PathBuf> = (-12..=12isize)
                                .filter_map(|d| {
                                    if fl.is_empty() {
                                        None
                                    } else {
                                        let i = (cur as isize + d).rem_euclid(fl.len() as isize) as usize;
                                        fl.get(i)
                                    }
                                })
                                .collect();
                            c.retain(|k, _| keep.contains(k));
                        }
                        c.insert(path, tex);
                        updated = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        if updated {
                            view.queue_draw();
                        }
                        return glib::ControlFlow::Continue;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if updated {
                            view.queue_draw();
                        }
                        return glib::ControlFlow::Break;
                    }
                }
            }
        });
    }
}

/// Interpolasi smoothstep untuk morphing lebar/tinggi kartu saat digeser
fn smoothstep(t: f64) -> f64 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn slanted_card_dims(
    dist_abs: f64,
    center_w: f64,
    center_h: f64,
    side_base_w: f64,
    side_base_h: f64,
) -> (f64, f64) {
    let focus = smoothstep(1.0 - dist_abs);
    let side_step = (dist_abs - 1.0).max(0.0);
    let side_scale = 0.88_f64.powf(side_step).max(0.58);
    let side_h_scale = 0.90_f64.powf(side_step).max(0.62);
    let sw = side_base_w * side_scale;
    let sh = side_base_h * side_h_scale;
    let cw = sw + (center_w - sw) * focus;
    let ch = sh + (center_h - sh) * focus;
    (cw, ch)
}

fn parse_rgba(hex: &str, alpha: f32, fb: (f32, f32, f32)) -> gdk::RGBA {
    let s = hex.trim_start_matches('#');
    if s.len() >= 6 {
        let b = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(160) as f32 / 255.0;
        gdk::RGBA::new(b(0), b(2), b(4), alpha)
    } else {
        gdk::RGBA::new(fb.0, fb.1, fb.2, alpha)
    }
}

/// Render carousel miring **100% di GPU via GTK4 GSK Snapshot + `gsk::Transform::skew`**.
/// Zero CPU pixel copying per frame — terkunci 60/120fps mulus seperti Qt SceneGraph Serpantinum!
fn snapshot_slanted_carousel(
    snapshot: &gtk::Snapshot,
    w: f32,
    h: f32,
    files: &[PathBuf],
    cache: &std::collections::HashMap<PathBuf, Option<gdk::Texture>>,
    pos: f64,
    active_wall: Option<&str>,
) {
    let pal = theme::current_palette();
    let bg_color = parse_rgba(&pal.bg, 0.72, (0.10, 0.11, 0.15));

    let len = files.len();
    let base_idx = pos.floor() as isize;
    let frac = pos - pos.floor();

    let wf = w as f64;
    let hf = h as f64;
    let center_w = (wf * 0.36).clamp(380.0, 560.0);
    let center_h = (hf * 0.56).clamp(280.0, 440.0);
    let side_base_w = (wf * 0.095).clamp(108.0, 152.0);
    let side_base_h = center_h * 0.88;
    let gap = 12.0_f64;
    let cy = hf * 0.46;
    let cx = wf * 0.5;
    let skew_deg = -14.0_f32; // seragam dengan `skewFactor` Serpantinum, GPU shear transform!

    let max_vis = 7isize;
    let mut raw: Vec<(isize, f64, f64, f64)> = Vec::with_capacity((max_vis * 2 + 1) as usize);
    for rel in -max_vis..=max_vis {
        let dist = rel as f64 - frac;
        let (cw, ch) = slanted_card_dims(dist.abs(), center_w, center_h, side_base_w, side_base_h);
        raw.push((rel, dist, cw, ch));
    }

    let idx0 = max_vis as usize;
    let idx1 = idx0 + 1;
    let dist_0_to_1 = (raw[idx0].2 + raw[idx1].2) * 0.5 + gap;
    let mut centers = vec![0.0_f64; raw.len()];
    centers[idx0] = cx - frac * dist_0_to_1;
    for i in (idx0 + 1)..raw.len() {
        centers[i] = centers[i - 1] + (raw[i - 1].2 + raw[i].2) * 0.5 + gap;
    }
    for i in (0..idx0).rev() {
        centers[i] = centers[i + 1] - (raw[i + 1].2 + raw[i].2) * 0.5 - gap;
    }

    struct Slot {
        dist: f64,
        file_idx: usize,
        x_center: f64,
        cw: f64,
        ch: f64,
    }
    let allow_wrap = len > raw.len();
    let mut slots: Vec<Slot> = raw
        .iter()
        .enumerate()
        .filter_map(|(i, &(rel, dist, cw, ch))| {
            let abs_idx = base_idx + rel;
            let file_idx = if allow_wrap {
                abs_idx.rem_euclid(len as isize) as usize
            } else if abs_idx >= 0 && abs_idx < len as isize {
                abs_idx as usize
            } else {
                return None;
            };
            Some(Slot {
                dist,
                file_idx,
                x_center: centers[i],
                cw,
                ch,
            })
        })
        .collect();

    // Kartu paling jauh digambar dulu supaya kartu tengah berada paling depan
    slots.sort_by(|a, b| {
        b.dist
            .abs()
            .partial_cmp(&a.dist.abs())
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    for s in &slots {
        let cw = s.cw as f32;
        let ch = s.ch as f32;
        let xc = s.x_center as f32;
        let yc = cy as f32;

        // Cull cepat untuk kartu yang di luar layar
        if xc + cw < -120.0 || xc - cw > w + 120.0 {
            continue;
        }

        let focus = smoothstep(1.0 - s.dist.abs()) as f32;
        let dim_alpha = ((1.0 - focus) * (0.16 + s.dist.abs() as f32 * 0.11)).clamp(0.0, 0.72);
        let p = &files[s.file_idx];
        let is_active = active_wall.is_some_and(|aw| p.to_string_lossy() == aw);

        let local_rect = graphene::Rect::new(-cw * 0.5, -ch * 0.5, cw, ch);
        let corner_r = 10.0 * (0.7 + focus * 0.3);
        let rounded = gsk::RoundedRect::from_rect(local_rect, corner_r);

        // GPU transform: geser ke pusat kartu lalu miringkan (shear) di GPU!
        let transform = gsk::Transform::new()
            .translate(&graphene::Point::new(xc, yc))
            .skew(skew_deg, 0.0);

        snapshot.save();
        snapshot.transform(Some(&transform));

        // Shadow melayang halus (GPU outset shadow, super ringan!)
        let shadow_color = gdk::RGBA::new(0.0, 0.0, 0.0, 0.28 + focus * 0.22);
        snapshot.append_outset_shadow(
            &rounded,
            &shadow_color,
            0.0,
            6.0 + focus * 6.0,
            0.0,
            14.0 + focus * 12.0,
        );

        // Clip rounded parallelogram + gambar tekstur GPU
        snapshot.push_rounded_clip(&rounded);
        if let Some(Some(tex)) = cache.get(p) {
            let tw = tex.width() as f32;
            let th = tex.height() as f32;
            if tw > 0.0 && th > 0.0 {
                let scale = (cw / tw).max(ch / th);
                let dw = tw * scale;
                let dh = th * scale;
                let img_rect = graphene::Rect::new(-dw * 0.5, -dh * 0.5, dw, dh);
                snapshot.append_texture(tex, &img_rect);
            }
        } else {
            snapshot.append_color(&bg_color, &local_rect);
        }

        if dim_alpha > 0.005 {
            let dim = gdk::RGBA::new(0.03, 0.04, 0.07, dim_alpha);
            snapshot.append_color(&dim, &local_rect);
        }
        snapshot.pop();

        // Border miring tipis & elegan ala Serpantinum
        let (border_rgba, bw) = if is_active {
            (parse_rgba(&pal.accent, 0.65 + focus * 0.30, (0.53, 0.75, 0.82)), 1.6 + focus * 1.1)
        } else if focus > 0.05 {
            (gdk::RGBA::new(1.0, 1.0, 1.0, 0.22 + focus * 0.62), 1.0 + focus * 1.1)
        } else {
            (gdk::RGBA::new(1.0, 1.0, 1.0, 0.16), 0.9)
        };
        snapshot.append_border(
            &rounded,
            &[bw, bw, bw, bw],
            &[border_rgba, border_rgba, border_rgba, border_rgba],
        );

        snapshot.restore();
    }
}

fn ensure_slanted_cached_thumb(path: &Path) -> Option<PathBuf> {
    let cache_base = std::env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
            PathBuf::from(home).join(".cache")
        });
    let dir = cache_base.join("dawnshell/slanted");
    let _ = std::fs::create_dir_all(&dir);

    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut hasher);
    }
    let thumb = dir.join(format!("{:016x}.jpg", hasher.finish()));
    if std::fs::metadata(&thumb).is_ok_and(|m| m.len() > 0) {
        return Some(thumb);
    }
    if is_video_path(path) {
        return extract_video_thumb(path, &thumb, 680).then_some(thumb);
    }
    let pb = Pixbuf::from_file_at_scale(path, 680, 440, true).ok()?;
    pb.savev(&thumb, "jpeg", &[("quality", "88")]).ok()?;
    std::fs::metadata(&thumb)
        .is_ok_and(|m| m.len() > 0)
        .then_some(thumb)
}
