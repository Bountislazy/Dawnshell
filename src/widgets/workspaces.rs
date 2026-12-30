use crate::ipc::{cycle_workspace, switch_workspace, Workspace};
use crate::motion;
use crate::motion::reveal;
use crate::theme;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    glib, Align, Box, Button, DrawingArea, EventControllerScroll, EventControllerScrollFlags,
    Orientation, Overlay, Revealer, RevealerTransitionType,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::f64::consts::FRAC_PI_2;
use std::rc::Rc;

type WsKey = (Option<String>, i32);

struct WsEntry {
    revealer: Revealer,
    button: Button,
    label: String,
    occupied: bool,
    closing: bool,
}

struct HighlightAnim {
    active_key: Option<WsKey>,
    urgent: bool,
    start_spring: motion::Spring,
    end_spring: motion::Spring,
    frame_delta: motion::FrameDelta,
    actual_start: f64,
    actual_end: f64,
    target_start: f64,
    target_end: f64,
    running: bool,
    has_pos: bool,
    wait_frames: u8,
}

impl Default for HighlightAnim {
    fn default() -> Self {
        Self {
            active_key: None,
            urgent: false,
            start_spring: motion::Spring::at(0.0, motion::SPRING_WORKSPACE),
            end_spring: motion::Spring::at(0.0, motion::SPRING_WORKSPACE),
            frame_delta: motion::FrameDelta::new(),
            actual_start: 0.0,
            actual_end: 0.0,
            target_start: 0.0,
            target_end: 0.0,
            running: false,
            has_pos: false,
            wait_frames: 0,
        }
    }
}

/// Widget Workspaces bergaya `PillsFace` + `SlidingHighlight` Serpantinum:
/// - Berada di dalam kapsul pill `.workspaces-track` dengan ujung membulat penuh
/// - Pill sorot aktif meluncur & meregang elastis (`OutQuint`, leading-edge lebih cepat)
/// - 0% CPU timer saat diam (animasi otomatis berhenti tepat setelah posisi mendarat).
#[derive(Clone)]
pub struct WorkspacesWidget {
    pub container: Overlay,
    row_box: Box,
    highlight_area: DrawingArea,
    entries: Rc<RefCell<HashMap<WsKey, WsEntry>>>,
    order: Rc<RefCell<Vec<WsKey>>>,
    anim: Rc<RefCell<HighlightAnim>>,
    initialized: Rc<Cell<bool>>,
    dot_mode: Rc<Cell<bool>>,
}

impl WorkspacesWidget {
    pub fn new() -> Self {
        let container = Overlay::builder()
            .valign(Align::Center)
            .css_classes(["workspaces-track"])
            .build();

        let highlight_area = DrawingArea::builder()
            .can_target(false)
            .hexpand(true)
            .vexpand(true)
            .build();

        let row_box = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(3)
            .valign(Align::Center)
            .css_classes(["workspaces"])
            .build();

        container.set_child(Some(&highlight_area));
        container.add_overlay(&row_box);
        container.set_measure_overlay(&row_box, true);

        // Scroll roda mouse di kapsul workspace langsung pindah workspace sebelum/sesudah
        let scroll = EventControllerScroll::new(EventControllerScrollFlags::VERTICAL);
        scroll.connect_scroll(|_, _, dy| {
            if dy > 0.0 {
                cycle_workspace(true);
                glib::Propagation::Stop
            } else if dy < 0.0 {
                cycle_workspace(false);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        container.add_controller(scroll);

        let entries: Rc<RefCell<HashMap<WsKey, WsEntry>>> = Rc::new(RefCell::new(HashMap::new()));
        let anim = Rc::new(RefCell::new(HighlightAnim::default()));
        let dot_mode = Rc::new(Cell::new(false));

        let entries_draw = entries.clone();
        let hl_ref = highlight_area.clone();
        let anim_draw = anim.clone();
        let dot_draw = dot_mode.clone();
        highlight_area.set_draw_func(move |_, cr, w, h| {
            draw_sliding_highlight(
                cr,
                w as f64,
                h as f64,
                &hl_ref,
                &entries_draw,
                &anim_draw,
                dot_draw.get(),
            );
        });

        let weak_hl = highlight_area.downgrade();
        theme::on_change(move || {
            if let Some(area) = weak_hl.upgrade() {
                area.queue_draw();
            }
        });

        Self {
            container,
            row_box,
            highlight_area,
            entries,
            order: Rc::new(RefCell::new(Vec::new())),
            anim,
            initialized: Rc::new(Cell::new(false)),
            dot_mode,
        }
    }

    /// Ganti mode tampilan workspace: angka normal vs titik (dot) ala iOS.
    pub fn set_dot_mode(&self, dot: bool) {
        if self.dot_mode.replace(dot) == dot {
            return;
        }
        motion::set_class(&self.container, "ws-dot-mode", dot);
        for entry in self.entries.borrow().values() {
            let target = if dot { "" } else { entry.label.as_str() };
            if entry.button.label().as_deref() != Some(target) {
                entry.button.set_label(target);
            }
            entry.button.queue_resize();
        }
        // Reset posisi animasi highlight agar tidak memakai koordinat/ukuran dari mode sebelumnya
        {
            let mut st = self.anim.borrow_mut();
            st.has_pos = false;
            st.running = false;
            st.wait_frames = 0;
        }
        self.row_box.queue_resize();
        self.container.queue_resize();
        self.highlight_area.queue_draw();
    }

    /// Reconcile tombol workspace secara keyed & in-place + jalankan `SlidingHighlight`.
    pub fn update(&self, workspaces: &[Workspace]) {
        let first_load = !self.initialized.replace(true);
        let dot_mode = self.dot_mode.get();
        let mut entries = self.entries.borrow_mut();
        let mut new_order = Vec::with_capacity(workspaces.len());
        let mut next_active: Option<(usize, WsKey, bool)> = None;

        // 1. Buat atau perbarui tombol untuk setiap workspace aktif
        for (idx, ws) in workspaces.iter().enumerate() {
            let key: WsKey = (ws.output.clone(), ws.id);
            let label = ws_label(ws);
            let display_label = if dot_mode { "" } else { label.as_str() };
            if ws.focused {
                next_active = Some((idx, key.clone(), ws.urgent));
            }

            if let Some(entry) = entries.get_mut(&key) {
                if entry.closing {
                    entry.closing = false;
                    reveal::set_revealed_timed(
                        &entry.revealer,
                        true,
                        motion::WS_REVEAL_MS,
                        motion::EXIT_MS,
                    );
                }
                entry.label = label.clone();
                entry.occupied = ws.occupied;
                if entry.button.label().as_deref() != Some(display_label) {
                    entry.button.set_label(display_label);
                }
                apply_classes(&entry.button, ws);
            } else {
                let btn = Button::builder()
                    .label(display_label)
                    .can_focus(false)
                    .valign(Align::Center)
                    .css_classes(["ws-btn"])
                    .build();

                let ws_id = ws.id;
                let ws_output = ws.output.clone();
                btn.connect_clicked(move |_| {
                    switch_workspace(ws_id, ws_output.clone());
                });

                apply_classes(&btn, ws);

                let rev = reveal::slide_revealer(
                    RevealerTransitionType::SlideRight,
                    motion::WS_REVEAL_MS,
                    first_load,
                );
                rev.set_valign(Align::Center);
                rev.set_child(Some(&btn));
                self.row_box.append(&rev);

                let row_rm = self.row_box.clone();
                let entries_rm = self.entries.clone();
                let key_rm = key.clone();
                rev.connect_child_revealed_notify(move |r| {
                    if !r.is_child_revealed() && !r.reveals_child() {
                        let should_remove = entries_rm
                            .borrow()
                            .get(&key_rm)
                            .is_some_and(|e| e.closing);
                        if should_remove {
                            if r.parent().is_some() {
                                row_rm.remove(r);
                            }
                            entries_rm.borrow_mut().remove(&key_rm);
                        }
                    }
                });

                if !first_load {
                    let rev_open = rev.clone();
                    glib::idle_add_local_once(move || {
                        reveal::set_revealed_timed(
                            &rev_open,
                            true,
                            motion::WS_REVEAL_MS,
                            motion::EXIT_MS,
                        );
                    });
                }

                entries.insert(
                    key.clone(),
                    WsEntry {
                        revealer: rev,
                        button: btn,
                        label,
                        occupied: ws.occupied,
                        closing: false,
                    },
                );
            }

            new_order.push(key);
        }

        // 2. Susun ulang child secara in-place bila urutan berubah
        if *self.order.borrow() != new_order {
            let mut prev: Option<Revealer> = None;
            for key in &new_order {
                if let Some(entry) = entries.get(key) {
                    self.row_box
                        .reorder_child_after(&entry.revealer, prev.as_ref());
                    prev = Some(entry.revealer.clone());
                }
            }
            *self.order.borrow_mut() = new_order.clone();
        }

        // 3. Tutup halus workspace yang sudah hilang
        let stale_keys: Vec<WsKey> = entries
            .iter()
            .filter(|(k, e)| !e.closing && !new_order.contains(k))
            .map(|(k, _)| k.clone())
            .collect();

        for key in stale_keys {
            if let Some(entry) = entries.get_mut(&key) {
                entry.closing = true;
                let rev = entry.revealer.clone();

                if motion::reduced_motion() {
                    if rev.parent().is_some() {
                        self.row_box.remove(&rev);
                    }
                    entries.remove(&key);
                    continue;
                }

                reveal::set_revealed_timed(&rev, false, motion::WS_REVEAL_MS, motion::EXIT_MS);
            }
        }
        drop(entries);

        // 4. Picu SlidingHighlight hanya saat workspace fokus berubah (0 timer saat diam)
        self.trigger_highlight(next_active, first_load);
    }

    fn trigger_highlight(&self, next_active: Option<(usize, WsKey, bool)>, first_load: bool) {
        let mut st = self.anim.borrow_mut();
        let Some((_idx, key, urgent)) = next_active else {
            st.active_key = None;
            st.running = false;
            st.has_pos = false;
            drop(st);
            self.highlight_area.queue_draw();
            return;
        };

        let key_changed = st.active_key.as_ref() != Some(&key);
        st.active_key = Some(key.clone());
        st.urgent = urgent;

        if first_load || !st.has_pos || motion::reduced_motion() {
            st.running = false;
            drop(st);
            self.highlight_area.queue_draw();
            return;
        }

        if !key_changed {
            drop(st);
            self.highlight_area.queue_draw();
            return;
        }

        // Ambil target awal langsung bila bounds tombol sudah tersedia (SPRING_WORKSPACE ζ=1.2, k=1000)
        let area_w = self.highlight_area.width() as f64;
        if area_w > 1.0 {
            let entries_ref = self.entries.borrow();
            if let Some(b) = entries_ref
                .get(&key)
                .filter(|e| !e.closing)
                .and_then(|e| e.button.compute_bounds(&self.highlight_area))
            {
                let bx = (b.x() as f64).clamp(0.0, area_w);
                let bw = (b.width() as f64).max(1.0);
                let end = (bx + bw).min(area_w);
                st.target_start = bx;
                st.target_end = end;
                st.start_spring.set_target(bx);
                st.end_spring.set_target(end);
            }
        }

        let need_tick = !st.running;
        if need_tick {
            st.frame_delta.reset();
        }
        st.wait_frames = 0;
        st.running = true;
        drop(st);

        self.highlight_area.queue_draw();

        // Integrasi SPRING_WORKSPACE pada Wayland VSync frame clock (0% CPU saat diam)
        if need_tick {
            let anim_tick = self.anim.clone();
            let entries_tick = self.entries.clone();
            self.highlight_area
                .add_tick_callback(move |area, frame_clock| {
                    let keep = {
                        let mut st = anim_tick.borrow_mut();
                        if !st.running {
                            return glib::ControlFlow::Break;
                        }
                        let width = area.width() as f64;
                        let live_bounds = st.active_key.as_ref().and_then(|k| {
                            entries_tick
                                .borrow()
                                .get(k)
                                .filter(|e| !e.closing)
                                .and_then(|e| e.button.compute_bounds(area))
                        });
                        if width > 1.0 {
                            if let Some(b) = live_bounds {
                                let bx = (b.x() as f64).clamp(0.0, width);
                                let bw = (b.width() as f64).max(1.0);
                                let end = (bx + bw).min(width);
                                st.target_start = bx;
                                st.target_end = end;
                                st.start_spring.set_target(bx);
                                st.end_spring.set_target(end);
                                st.wait_frames = 0;
                            } else {
                                st.wait_frames = st.wait_frames.saturating_add(1);
                            }
                        }

                        let dt = st.frame_delta.step(frame_clock);
                        let m1 = st.start_spring.step(dt);
                        let m2 = st.end_spring.step(dt);

                        if width > 1.0 {
                            let s = st.start_spring.value().clamp(0.0, width);
                            let e = st.end_spring.value().clamp(s + 2.0, width);
                            st.actual_start = s;
                            st.actual_end = e;
                        }

                        if (!m1 && !m2) || st.wait_frames >= 8 {
                            let ts = st.target_start;
                            let te = st.target_end;
                            st.actual_start = ts;
                            st.actual_end = te;
                            st.start_spring.snap(ts);
                            st.end_spring.snap(te);
                            st.running = false;
                            false
                        } else {
                            true
                        }
                    };

                    area.queue_draw();
                    if keep {
                        glib::ControlFlow::Continue
                    } else {
                        glib::ControlFlow::Break
                    }
                });
        }
    }
}

fn draw_sliding_highlight(
    cr: &cairo::Context,
    width: f64,
    height: f64,
    ref_widget: &DrawingArea,
    entries: &Rc<RefCell<HashMap<WsKey, WsEntry>>>,
    anim: &Rc<RefCell<HighlightAnim>>,
    dot_mode: bool,
) {
    if width <= 1.0 || height <= 1.0 {
        return;
    }
    let mut st = anim.borrow_mut();
    let Some(ref key) = st.active_key else {
        return;
    };

    let entries_ref = entries.borrow();
    let live_bounds = entries_ref
        .get(key)
        .filter(|e| !e.closing)
        .and_then(|e| e.button.compute_bounds(ref_widget));

    let (pill_y_box, pill_h_box) = if let Some(b) = live_bounds {
        let bx = (b.x() as f64).clamp(0.0, width);
        let bw = (b.width() as f64).max(1.0);
        st.target_start = bx;
        st.target_end = (bx + bw).min(width);
        let by = (b.y() as f64).clamp(0.0, height);
        let bh = (b.height() as f64).clamp(2.0, height - by);
        (by, bh)
    } else if !st.has_pos {
        return;
    } else {
        (0.0, height)
    };

    if !st.has_pos || !st.running || motion::reduced_motion() {
        let ts = st.target_start;
        let te = st.target_end;
        st.actual_start = ts;
        st.actual_end = te;
        st.start_spring.snap(ts);
        st.end_spring.snap(te);
        st.has_pos = true;
        st.running = false;
    }

    let x = st.actual_start;
    let w = (st.actual_end - st.actual_start).max(2.0);
    let active_cx = (st.actual_start + st.actual_end) * 0.5;
    let is_moving = st.running;
    let urgent = st.urgent;
    drop(st);

    let pal = theme::current_palette();
    let hex = if urgent { pal.red } else { pal.accent };
    let (r, g, b) = parse_hex(hex);

    if dot_mode {
        // Mode dot: titik pasif bundar, titik aktif meregang elastis saat meluncur lalu membulat
        let cy = height * 0.5;
        let inactive_r = 3.2;
        let active_r = 5.4;

        for entry in entries_ref.values() {
            if entry.closing {
                continue;
            }
            if let Some(bounds) = entry.button.compute_bounds(ref_widget) {
                let cx = bounds.x() as f64 + bounds.width() as f64 * 0.5;
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.45);
                cr.arc(cx, cy + 0.8, inactive_r, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();

                let alpha = if entry.occupied { 0.85 } else { 0.48 };
                cr.set_source_rgba(1.0, 1.0, 1.0, alpha);
                cr.arc(cx, cy, inactive_r, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
        }
        drop(entries_ref);

        let pill_h = active_r * 2.0;
        let pill_w = if is_moving {
            w.max(pill_h)
        } else {
            pill_h
        };
        let pill_x = active_cx - pill_w * 0.5;
        let pill_y = cy - active_r;

        cr.set_source_rgba(0.0, 0.0, 0.0, 0.48);
        fill_pill(cr, pill_x, pill_y + 1.0, pill_w, pill_h);

        cr.set_source_rgb(r, g, b);
        fill_pill(cr, pill_x, pill_y, pill_w, pill_h);
    } else {
        drop(entries_ref);
        cr.set_source_rgb(r, g, b);
        fill_pill(cr, x, pill_y_box, w, pill_h_box);
    }
}

fn fill_pill(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64) {
    let r = (h * 0.5).min(w * 0.5);
    cr.new_path();
    cr.arc(x + r, y + r, r, FRAC_PI_2, 3.0 * FRAC_PI_2);
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, FRAC_PI_2);
    cr.close_path();
    let _ = cr.fill();
}

fn parse_hex(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.53, 0.75, 0.82);
    }
    let byte = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(160) as f64 / 255.0;
    (byte(0), byte(2), byte(4))
}

fn ws_label(ws: &Workspace) -> String {
    ws.name.clone().unwrap_or_else(|| ws.id.to_string())
}

fn apply_classes(btn: &Button, ws: &Workspace) {
    motion::set_class(btn, "focused", ws.focused);
    motion::set_class(btn, "occupied", !ws.focused && ws.occupied);
    motion::set_class(btn, "urgent", ws.urgent);
}

