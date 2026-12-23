use crate::icons;
use crate::ipc::{self, WindowInfo, Workspace};
use crate::motion;
use crate::theme;
use gtk::cairo;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, Button, CenterBox, DrawingArea,
    EventControllerKey, GestureClick, Image, Label, Orientation, PolicyType, Revealer,
    RevealerTransitionType, ScrolledWindow,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::f64::consts::{FRAC_PI_2, PI};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const EAR_R: f64 = 18.0;
const CAPTURE_DEBOUNCE_MS: u64 = 100;
const CAPTURE_COOLDOWN_MS: u64 = 2000;
const FRESH_ACTIVE_SECS: u64 = 10;
const FRESH_BG_SECS: u64 = 45;

#[derive(Clone)]
pub struct SidebarOverview {
    window: ApplicationWindow,
    scrim: CenterBox,
    revealer: Revealer,
    sidebar_bg: DrawingArea,
    panel: Box,
    ws_list: Box,
    count_lbl: Label,
    workspaces: Rc<RefCell<Vec<Workspace>>>,
    windows: Rc<RefCell<Vec<WindowInfo>>>,
    snapshots: Rc<RefCell<HashMap<i32, (PathBuf, Instant)>>>,
    dirty_ws: Rc<RefCell<HashSet<i32>>>,
    last_capture_at: Rc<Cell<Option<Instant>>>,
    last_ws_id: Rc<Cell<Option<i32>>>,
    selected_idx: Rc<Cell<usize>>,
    anim_gen: Rc<Cell<u64>>,
    cap_gen: Rc<Cell<u64>>,
}

impl SidebarOverview {
    pub fn new(app: &Application) -> Self {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["sov-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-overview");
        window.set_layer(Layer::Top);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        window.set_exclusive_zone(0);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Right, true);
        window.set_margin(Edge::Top, -1);

        let scrim = CenterBox::builder()
            .orientation(Orientation::Horizontal)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .css_classes(["sov-scrim"])
            .build();

        let panel = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .width_request(336)
            .margin_end(EAR_R as i32)
            .vexpand(true)
            .halign(Align::Start)
            .valign(Align::Fill)
            .css_classes(["sov-panel"])
            .build();

        // Header ringkas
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
                .label("WORKSPACES")
                .halign(Align::Start)
                .css_classes(["sov-eyebrow"])
                .build(),
        );
        title_col.append(
            &Label::builder()
                .label("Live Screen")
                .halign(Align::Start)
                .css_classes(["sov-title"])
                .build(),
        );

        let count_lbl = Label::builder()
            .label("0")
            .valign(Align::Center)
            .css_classes(["sov-count"])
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
        header.append(&close_btn);

        // Hanya daftar kartu live screen per workspace (vertikal, scrollable)
        let ws_list = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .vexpand(true)
            .build();

        let scroll = ScrolledWindow::builder()
            .hscrollbar_policy(PolicyType::Never)
            .vscrollbar_policy(PolicyType::Automatic)
            .vexpand(true)
            .child(&ws_list)
            .build();

        panel.append(&header);
        panel.append(&scroll);

        // Satu path Cairo tunggal menyatu dengan fullbar (rounded keluar kanan-atas & kanan-bawah)
        let sidebar_bg = DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .can_target(false)
            .build();
        sidebar_bg.set_draw_func(move |_, cr, w, h| {
            let wf = w as f64;
            let hf = h as f64;
            let r = EAR_R.min(hf * 0.25).min(wf * 0.25);
            if wf <= r + 1.0 || hf <= 2.0 * r {
                return;
            }
            let _ = cr.save();
            cr.set_operator(cairo::Operator::Clear);
            let _ = cr.paint();
            let _ = cr.restore();

            let _ = cr.save();
            cr.set_operator(cairo::Operator::Over);
            cr.new_path();
            cr.move_to(0.0, 0.0);
            cr.line_to(wf, 0.0);
            cr.arc_negative(wf, r, r, -FRAC_PI_2, PI);
            cr.line_to(wf - r, hf - r);
            cr.arc_negative(wf, hf - r, r, PI, FRAC_PI_2);
            cr.line_to(0.0, hf);
            cr.close_path();

            let (br, bg, bb) = theme::current_palette().bg_rgb();
            cr.set_source_rgb(br, bg, bb);
            let _ = cr.fill();
            let _ = cr.restore();
        });
        {
            let weak_bg = sidebar_bg.downgrade();
            theme::on_change(move || {
                if let Some(a) = weak_bg.upgrade() {
                    a.queue_draw();
                }
            });
        }

        let shell = gtk::Overlay::builder()
            .vexpand(true)
            .valign(Align::Fill)
            .halign(Align::Start)
            .build();
        shell.set_child(Some(&sidebar_bg));
        shell.add_overlay(&panel);
        shell.set_measure_overlay(&panel, true);

        let revealer = Revealer::builder()
            .transition_type(RevealerTransitionType::SlideRight)
            .transition_duration(0)
            .reveal_child(false)
            .vexpand(true)
            .halign(Align::Start)
            .valign(Align::Fill)
            .child(&shell)
            .build();

        scrim.set_start_widget(Some(&revealer));
        window.set_child(Some(&scrim));

        let ov = Self {
            window: window.clone(),
            scrim: scrim.clone(),
            revealer,
            sidebar_bg,
            panel: panel.clone(),
            ws_list,
            count_lbl,
            workspaces: Rc::new(RefCell::new(Vec::new())),
            windows: Rc::new(RefCell::new(Vec::new())),
            snapshots: Rc::new(RefCell::new(HashMap::new())),
            dirty_ws: Rc::new(RefCell::new(HashSet::new())),
            last_capture_at: Rc::new(Cell::new(None)),
            last_ws_id: Rc::new(Cell::new(None)),
            selected_idx: Rc::new(Cell::new(0)),
            anim_gen: Rc::new(Cell::new(0)),
            cap_gen: Rc::new(Cell::new(0)),
        };

        let ov_close = ov.clone();
        close_btn.connect_clicked(move |_| ov_close.close());

        // Klik di luar panel menutup sidebar
        let click_scrim = GestureClick::builder().button(1).build();
        let ov_scrim = ov.clone();
        let panel_ref = panel;
        click_scrim.connect_pressed(move |_, _, x, y| {
            let inside = panel_ref
                .compute_bounds(&ov_scrim.window)
                .is_some_and(|b| b.contains_point(&gtk::graphene::Point::new(x as f32, y as f32)));
            if !inside {
                ov_scrim.close();
            }
        });
        scrim.add_controller(click_scrim);

        // Hold Alt + tekan Tab berulang kali untuk berpindah workspace;
        // Lepas Alt untuk langsung pindah ke workspace terpilih & tutup sidebar!
        let key_ctrl = EventControllerKey::new();
        {
            let ov_k = ov.clone();
            key_ctrl.connect_key_pressed(move |_, key, _, mods| match key {
                gdk::Key::Escape => {
                    ov_k.close();
                    glib::Propagation::Stop
                }
                gdk::Key::Tab | gdk::Key::Down => {
                    let delta = if mods.contains(gdk::ModifierType::SHIFT_MASK) && key == gdk::Key::Tab {
                        -1
                    } else {
                        1
                    };
                    ov_k.step_selection(delta);
                    glib::Propagation::Stop
                }
                gdk::Key::ISO_Left_Tab | gdk::Key::Up => {
                    ov_k.step_selection(-1);
                    glib::Propagation::Stop
                }
                gdk::Key::Return | gdk::Key::KP_Enter => {
                    ov_k.commit_selection();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            });
        }
        {
            let ov_r = ov.clone();
            key_ctrl.connect_key_released(move |_, key, _, _| {
                if matches!(key, gdk::Key::Alt_L | gdk::Key::Alt_R | gdk::Key::Meta_L | gdk::Key::Meta_R) {
                    ov_r.commit_selection();
                }
            });
        }
        window.add_controller(key_ctrl);

        ov
    }

    pub fn update(&self, workspaces: &[Workspace], windows: &[WindowInfo]) {
        *self.workspaces.borrow_mut() = workspaces.to_vec();
        *self.windows.borrow_mut() = windows.to_vec();

        // Bersihkan cache snapshot untuk workspace yang sudah ditutup
        let alive: HashSet<i32> = workspaces.iter().map(|w| w.id).collect();
        self.snapshots.borrow_mut().retain(|id, (p, _)| {
            if alive.contains(id) {
                true
            } else {
                let _ = std::fs::remove_file(p);
                false
            }
        });
        self.dirty_ws.borrow_mut().retain(|id| alive.contains(id));

        // Strategi smart preview ala iNiR `WindowPreviewService`:
        // tandai workspace lama dirty saat berpindah, debounce 100ms, dan cooldown 2s antar capture
        if let Some(active_ws) = workspaces.iter().find(|w| w.focused) {
            let prev = self.last_ws_id.replace(Some(active_ws.id));
            if let Some(old_id) = prev {
                if old_id != active_ws.id {
                    self.dirty_ws.borrow_mut().insert(old_id);
                }
            }
            if prev != Some(active_ws.id) && !self.window.is_visible() {
                let ws_id = active_ws.id;
                let needs = self.needs_capture(ws_id, true);
                if needs {
                    let gen = self.cap_gen.get().wrapping_add(1);
                    self.cap_gen.set(gen);
                    let ov = self.clone();
                    let cg = self.cap_gen.clone();
                    glib::timeout_add_local_once(
                        Duration::from_millis(CAPTURE_DEBOUNCE_MS),
                        move || {
                            if cg.get() == gen && !ov.window.is_visible() {
                                ov.capture_workspace_snapshot(ws_id, false, false);
                            }
                        },
                    );
                }
            }
        }

        if self.window.is_visible() {
            let len = workspaces.len();
            if len == 0 {
                self.selected_idx.set(0);
            } else if self.selected_idx.get() >= len {
                self.selected_idx.set(len - 1);
            }
            self.rebuild_workspaces();
        }
    }

    fn needs_capture(&self, ws_id: i32, is_active: bool) -> bool {
        if self.dirty_ws.borrow().contains(&ws_id) {
            return true;
        }
        let max_age = Duration::from_secs(if is_active {
            FRESH_ACTIVE_SECS
        } else {
            FRESH_BG_SECS
        });
        match self.snapshots.borrow().get(&ws_id) {
            Some((_, ts)) => ts.elapsed() > max_age,
            None => true,
        }
    }

    fn capture_workspace_snapshot(&self, ws_id: i32, redraw_after: bool, force: bool) {
        if !force {
            if let Some(last) = self.last_capture_at.get() {
                if last.elapsed() < Duration::from_millis(CAPTURE_COOLDOWN_MS) {
                    return;
                }
            }
        }
        self.last_capture_at.set(Some(Instant::now()));

        let out_path = PathBuf::from(format!("/tmp/dawnshell-ws-{ws_id}.jpg"));
        let path_bg = out_path.clone();
        let (tx, rx) = mpsc::channel::<bool>();
        thread::spawn(move || {
            let ok = Command::new("grim")
                .args([
                    "-t",
                    "jpeg",
                    "-q",
                    "72",
                    "-s",
                    "0.25",
                    path_bg.to_string_lossy().as_ref(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            let _ = tx.send(ok && std::fs::metadata(&path_bg).is_ok_and(|m| m.len() > 0));
        });

        let ov = self.clone();
        let ticks = Cell::new(0u8);
        glib::timeout_add_local(Duration::from_millis(25), move || match rx.try_recv() {
            Ok(true) => {
                ov.dirty_ws.borrow_mut().remove(&ws_id);
                ov.snapshots
                    .borrow_mut()
                    .insert(ws_id, (out_path.clone(), Instant::now()));
                if redraw_after && ov.window.is_visible() {
                    ov.rebuild_workspaces();
                }
                glib::ControlFlow::Break
            }
            Ok(false) | Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
            Err(mpsc::TryRecvError::Empty) => {
                let n = ticks.get().saturating_add(1);
                ticks.set(n);
                if n >= 60 {
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            }
        });
    }

    /// Jika sidebar sudah terbuka (mis. pengguna menahan Alt lalu menekan Tab lagi),
    /// langsung geser seleksi ke workspace berikutnya alih-alih menutup!
    pub fn toggle(&self) {
        if self.window.is_visible() {
            self.step_selection(1);
        } else {
            self.open();
        }
    }

    fn step_selection(&self, delta: isize) {
        let len = self.workspaces.borrow().len();
        if len == 0 {
            return;
        }
        let next = (self.selected_idx.get() as isize + delta).rem_euclid(len as isize) as usize;
        self.selected_idx.set(next);
        self.rebuild_workspaces();
    }

    fn commit_selection(&self) {
        let sel = self.selected_idx.get();
        let target = self.workspaces.borrow().get(sel).cloned();
        if let Some(ws) = target {
            ipc::switch_workspace(ws.id, ws.output);
        }
        self.close();
    }

    pub fn open(&self) {
        // Mode macOS: panel kaca mengambang ringkas, bukan full-height.
        let macos = crate::settings::Settings::load().bar_style
            == crate::settings::BarStyle::Transparent;
        motion::set_class(&self.panel, "sov-macos", macos);
        self.sidebar_bg.set_visible(!macos);
        self.panel.set_width_request(if macos { 360 } else { 336 });
        self.panel.set_height_request(if macos { 640 } else { -1 });
        self.panel.set_margin_start(if macos { 12 } else { 0 });
        self.panel.set_margin_top(if macos { 44 } else { 0 });
        self.panel.set_margin_bottom(if macos { 12 } else { 0 });
        self.panel.set_margin_end(if macos { 0 } else { EAR_R as i32 });
        self.panel.set_valign(if macos { Align::Start } else { Align::Fill });
        self.panel.set_vexpand(!macos);
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);

        let ws_list = self.workspaces.borrow();
        let len = ws_list.len();
        let cur = ws_list.iter().position(|w| w.focused).unwrap_or(0);
        let active_ws_id = ws_list.iter().find(|w| w.focused).map(|w| w.id);
        drop(ws_list);
        let initial = if len > 1 { (cur + 1) % len } else { cur };
        self.selected_idx.set(initial);

        // Segarkan snapshot workspace aktif tepat sebelum sidebar muncul menutupi tepi kiri
        if let Some(ws_id) = active_ws_id {
            self.capture_workspace_snapshot(ws_id, true, true);
        }

        self.sidebar_bg.queue_draw();
        self.rebuild_workspaces();

        self.scrim.remove_css_class("open");
        if motion::reduced_motion() {
            self.revealer.set_transition_duration(0);
            self.revealer.set_reveal_child(true);
            self.scrim.add_css_class("open");
            self.window.present();
            return;
        }

        self.revealer.set_transition_duration(0);
        self.revealer.set_reveal_child(false);
        self.window.present();

        let rev = self.revealer.clone();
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
                rev.set_transition_duration(motion::dur(300));
                rev.set_reveal_child(true);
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
        if motion::reduced_motion() {
            self.revealer.set_transition_duration(0);
            self.revealer.set_reveal_child(false);
            self.window.set_visible(false);
            return;
        }

        self.revealer.set_transition_duration(motion::dur(220));
        self.revealer.set_reveal_child(false);
        let win = self.window.clone();
        let gen_ref = self.anim_gen.clone();
        glib::timeout_add_local_once(Duration::from_millis(motion::dur(240) as u64), move || {
            if gen_ref.get() == gen {
                win.set_visible(false);
            }
        });
    }

    fn rebuild_workspaces(&self) {
        while let Some(c) = self.ws_list.first_child() {
            self.ws_list.remove(&c);
        }
        let all_ws = self.workspaces.borrow();
        let all_wins = self.windows.borrow();
        self.count_lbl.set_label(&format!("{}", all_ws.len()));

        let sel = self.selected_idx.get();
        let mon_w = 1920.0_f64;
        let mon_h = 1200.0_f64;

        for (idx, ws) in all_ws.iter().enumerate() {
            let ws_key = format!("ws-{}", ws.id);
            let ws_wins: Vec<WindowInfo> = all_wins
                .iter()
                .filter(|w| {
                    w.workspace.as_deref() == Some(ws_key.as_str())
                        || (ws.name.is_some() && w.workspace == ws.name)
                })
                .cloned()
                .collect();

            // Live Screen mini-monitor untuk workspace ini
            let live_area = DrawingArea::builder()
                .content_width(288)
                .content_height(152)
                .can_target(false)
                .build();
            let draw_wins: Vec<(i32, i32, i32, i32, bool, bool, String)> = ws_wins
                .iter()
                .map(|w| {
                    let short = if w.title.is_empty() {
                        w.app_id.clone()
                    } else {
                        w.title.clone()
                    };
                    (w.x, w.y, w.width, w.height, w.active, w.minimized, short)
                })
                .collect();
            let ws_focused = ws.focused;
            let snap_pb: Option<Pixbuf> = self
                .snapshots
                .borrow()
                .get(&ws.id)
                .filter(|(p, _)| p.is_file())
                .and_then(|(p, _)| Pixbuf::from_file_at_scale(p, 288, 152, false).ok());
            live_area.set_draw_func(move |_, cr, pw, ph| {
                let wf = pw as f64;
                let hf = ph as f64;
                let pal = theme::current_palette();
                let parse = |hex: &str| -> (f64, f64, f64) {
                    let s = hex.trim_start_matches('#');
                    if s.len() < 6 {
                        return (0.2, 0.22, 0.25);
                    }
                    let b = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(40) as f64 / 255.0;
                    (b(0), b(2), b(4))
                };
                let bg = parse(pal.bg);
                let surf = parse(pal.surface_hover);
                let acc = parse(pal.accent);
                let tx = parse(pal.text);
                let mut_c = parse(pal.muted);

                draw_rounded_rect(cr, 0.0, 0.0, wf, hf, 10.0);
                cr.set_source_rgba(bg.0, bg.1, bg.2, 0.96);
                let _ = cr.fill();

                // Jika ada snapshot layar asli via `grim`, tampilkan penuh cover-fit!
                if let Some(ref pb) = snap_pb {
                    let pw_img = pb.width() as f64;
                    let ph_img = pb.height() as f64;
                    if pw_img > 0.0 && ph_img > 0.0 {
                        let _ = cr.save();
                        draw_rounded_rect(cr, 0.0, 0.0, wf, hf, 10.0);
                        cr.clip();
                        let scale = (wf / pw_img).max(hf / ph_img);
                        let dw = pw_img * scale;
                        let dh = ph_img * scale;
                        cr.translate((wf - dw) * 0.5, (hf - dh) * 0.5);
                        cr.scale(scale, scale);
                        cr.set_source_pixbuf(pb, 0.0, 0.0);
                        let _ = cr.paint();
                        let _ = cr.restore();
                        return;
                    }
                }

                // Fallback sebelum snapshot pertama diambil: mini-layout real-time
                draw_rounded_rect(cr, 3.0, 3.0, wf - 6.0, 6.0, 3.0);
                cr.set_source_rgba(
                    if ws_focused { acc.0 } else { mut_c.0 },
                    if ws_focused { acc.1 } else { mut_c.1 },
                    if ws_focused { acc.2 } else { mut_c.2 },
                    if ws_focused { 0.80 } else { 0.30 },
                );
                let _ = cr.fill();

                let visible_wins: Vec<_> = draw_wins.iter().filter(|w| !w.5).collect();
                if draw_wins.is_empty() {
                    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
                    cr.set_font_size(11.0);
                    if let Ok(ext) = cr.text_extents("Workspace Kosong") {
                        cr.set_source_rgba(mut_c.0, mut_c.1, mut_c.2, 0.65);
                        cr.move_to(wf * 0.5 - ext.width() * 0.5, hf * 0.56);
                        let _ = cr.show_text("Workspace Kosong");
                    }
                    return;
                }

                // Gambar semua jendela yang sedang tampil sesuai posisi & ukuran aslinya
                for (wx, wy, ww, wh, active, _, title) in visible_wins {
                    let rx = (*wx as f64 / mon_w * wf).clamp(4.0, wf - 28.0);
                    let ry = (*wy as f64 / mon_h * hf).clamp(12.0, hf - 20.0);
                    let rw = (*ww as f64 / mon_w * wf).clamp(24.0, wf - rx - 4.0);
                    let rh = (*wh as f64 / mon_h * hf).clamp(18.0, hf - ry - 4.0);

                    draw_rounded_rect(cr, rx, ry, rw, rh, 5.0);
                    if *active {
                        cr.set_source_rgba(acc.0, acc.1, acc.2, 0.28);
                    } else {
                        cr.set_source_rgba(surf.0, surf.1, surf.2, 0.90);
                    }
                    let _ = cr.fill_preserve();
                    cr.set_source_rgba(
                        if *active { acc.0 } else { mut_c.0 },
                        if *active { acc.1 } else { mut_c.1 },
                        if *active { acc.2 } else { mut_c.2 },
                        if *active { 0.85 } else { 0.45 },
                    );
                    cr.set_line_width(1.2);
                    let _ = cr.stroke();

                    // Judul ringkas di dalam kotak jendela
                    let max_chars = ((rw - 10.0) / 5.6).floor().max(0.0) as usize;
                    if max_chars >= 3 && rh >= 22.0 {
                        let clipped: String = title.chars().take(max_chars).collect();
                        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
                        cr.set_font_size(8.5);
                        cr.set_source_rgba(tx.0, tx.1, tx.2, 0.90);
                        cr.move_to(rx + 5.0, ry + 13.0);
                        let _ = cr.show_text(&clipped);
                    }
                }
            });

            // Header kartu workspace
            let meta = Box::builder()
                .orientation(Orientation::Horizontal)
                .spacing(6)
                .halign(Align::Fill)
                .build();
            let ws_title = if ws.focused {
                format!("Workspace {} · Aktif", ws.id)
            } else {
                format!("Workspace {}", ws.id)
            };
            meta.append(
                &Label::builder()
                    .label(&ws_title)
                    .hexpand(true)
                    .halign(Align::Start)
                    .css_classes(["sov-ws-name"])
                    .build(),
            );
            meta.append(
                &Label::builder()
                    .label(format!("{} app", ws_wins.len()))
                    .halign(Align::End)
                    .css_classes(["sov-ws-count"])
                    .build(),
            );

            // Daftar ikon & nama semua aplikasi berjalan di workspace ini (termasuk minimized!)
            let apps_strip = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(4)
                .build();
            for w in &ws_wins {
                let row = Box::builder()
                    .orientation(Orientation::Horizontal)
                    .spacing(6)
                    .valign(Align::Center)
                    .css_classes(if w.minimized {
                        vec!["sov-mini-app", "minimized"]
                    } else {
                        vec!["sov-mini-app"]
                    })
                    .build();
                row.append(&icons::image(
                    &[w.app_id.as_str(), "application-x-executable"],
                    "application-x-executable",
                    15,
                ));
                let title_str = if w.title.is_empty() {
                    w.app_id.as_str()
                } else {
                    w.title.as_str()
                };
                row.append(
                    &Label::builder()
                        .label(title_str)
                        .hexpand(true)
                        .halign(Align::Start)
                        .xalign(0.0)
                        .ellipsize(gtk::pango::EllipsizeMode::End)
                        .css_classes(["sov-mini-app-lbl"])
                        .build(),
                );
                if w.minimized {
                    row.append(
                        &Label::builder()
                            .label("min")
                            .css_classes(["sov-mini-badge"])
                            .build(),
                    );
                }
                apps_strip.append(&row);
            }

            let inner = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(7)
                .build();
            inner.append(&meta);
            inner.append(&live_area);
            if !ws_wins.is_empty() {
                inner.append(&apps_strip);
            }

            let mut classes = vec!["sov-ws-card"];
            if idx == sel {
                classes.push("selected");
            }
            if ws.focused {
                classes.push("active");
            }
            let card = Button::builder()
                .child(&inner)
                .can_focus(false)
                .css_classes(classes)
                .build();
            let id = ws.id;
            let out = ws.output.clone();
            let ov = self.clone();
            card.connect_clicked(move |_| {
                ipc::switch_workspace(id, out.clone());
                ov.close();
            });
            self.ws_list.append(&card);
        }
    }
}

fn draw_rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}
