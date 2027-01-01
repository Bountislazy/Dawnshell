mod slanted;
mod thumbs;

use slanted::SlantedView;
use thumbs::{ensure_thumb, list_media, prune_thumb_cache, thumb_cache_path, ThumbProfile};

use crate::desktop::{default_wallpaper_dir, is_video_path, DesktopHandle, IMAGE_EXTS, VIDEO_EXTS};
use crate::motion;
use crate::settings::{BarEdge, BarStyle, Settings, WallpaperLayout};
use gtk::prelude::*;
use gtk::{
    gdk, gio, glib, Align, Application, ApplicationWindow, Box, Button, ContentFit, Entry,
    EventControllerKey, EventControllerScroll, EventControllerScrollFlags, FileDialog, FileFilter,
    FlowBox, GestureClick, Image, Label, Orientation, Overflow, Overlay, Picture, ScrolledWindow,
    SelectionMode, Stack, StackTransitionType,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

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
    toolbar_pill: Box,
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
    pub fn new(app: &Application, desktop: DesktopHandle, settings: Rc<RefCell<Settings>>) -> Self {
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
                .icon_name("preferences-desktop-wallpaper-symbolic")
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
            toolbar_pill: toolbar_pill.clone(),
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
                        let bias = if ox.abs() > 40.0
                            && (snap - p_end.slanted_target.get()).abs() < 0.15
                        {
                            if ox < 0.0 {
                                1.0
                            } else {
                                -1.0
                            }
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
        motion::set_class(
            &self.static_tab_btn,
            "active",
            init_mode == WallMode::Static,
        );
        motion::set_class(&self.live_tab_btn, "active", init_mode == WallMode::Live);

        self.apply_toolbar_mode();
        self.apply_responsive_stage();
        // Pruning cache di background, sekali per buka picker.
        std::thread::spawn(prune_thumb_cache);
        self.start_dir_watcher(gen);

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

    // Fullbar/Frame: toolbar jadi kartu menempel di bawah bar
    // (radius hanya bawah, meluncur keluar dari bar). Mode pill
    // lain: tetap pill mengambang, diturunkan agar tidak menumpuk bar.
    fn apply_toolbar_mode(&self) {
        let (style, edge) = {
            let s = self.settings.borrow();
            (s.bar_style, s.bar_position)
        };
        let frame = style == BarStyle::Frame;
        motion::set_class(&self.scrim, "frame-mode", frame);
        motion::set_class(&self.toolbar_pill, "frame-card", frame);
        // Sama-sama diturunkan di bawah bar, frame maupun pill.
        let top = if edge == BarEdge::Top { 58 } else { 18 };
        self.toolbar_pill.set_margin_top(top);
    }

    // Stage mengikuti geometri monitor aktif: lebar 92% layar
    // (maks 1180), tinggi 84% (maks 760), kolom grid menyesuaikan.
    fn apply_responsive_stage(&self) {
        let (sw, sh) = gdk::Display::default()
            .and_then(|d| d.monitors().item(0).and_downcast::<gdk::Monitor>())
            .map(|m| {
                let g = m.geometry();
                (g.width() as f64, g.height() as f64)
            })
            .unwrap_or((1536.0, 960.0));
        if self.settings.borrow().wallpaper_layout != WallpaperLayout::Slanted {
            let stage_w = (sw * 0.92).clamp(560.0, 1180.0) as i32;
            let stage_h = (sh * 0.84).clamp(420.0, 760.0) as i32;
            self.stage.set_width_request(stage_w);
            self.stage.set_height_request(stage_h);
            let cols = ((stage_w as f64) / 230.0).floor().clamp(2.0, 6.0) as u32;
            for g in &self.grids {
                g.set_min_children_per_line(cols.min(3));
                g.set_max_children_per_line(cols);
            }
        }
    }

    // Watcher ringan: cek tanda tangan daftar file tiap 3 detik
    // selama picker terbuka; rescan hanya bila berubah (debounce
    // alami oleh interval). Berhenti saat generasi berubah/tutup.
    fn start_dir_watcher(&self, gen: u64) {
        let this = self.clone();
        let gen_ref = self.anim_gen.clone();
        let mut last_sig = String::new();
        glib::timeout_add_local(Duration::from_secs(3), move || {
            if gen_ref.get() != gen || !this.window.is_visible() {
                return glib::ControlFlow::Break;
            }
            let dir = this.wallpaper_dir();
            let exts = match this.mode.get() {
                WallMode::Static => IMAGE_EXTS,
                WallMode::Live => VIDEO_EXTS,
            };
            let files = list_media(&dir, exts);
            let sig = files
                .iter()
                .map(|f| f.to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join("|");
            if !last_sig.is_empty() && sig != last_sig {
                this.reload_files(false);
            }
            last_sig = sig;
            glib::ControlFlow::Continue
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
        default_wallpaper_dir().unwrap_or_else(|| PathBuf::from("/tmp"))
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
            self.apply_responsive_stage();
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

            let cached = thumb_cache_path(&path, ThumbProfile::Grid);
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
            for (idx, path, _is_live) in src_jobs {
                if cancel_bg.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(thumb) = ensure_thumb(&path, ThumbProfile::Grid) {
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
        let dialog = FileDialog::builder()
            .title("Pilih Folder Wallpaper")
            .build();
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
