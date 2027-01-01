use crate::capture::{self, CaptureScope};
use crate::motion;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, Button, DrawingArea, EventControllerKey,
    GestureDrag, Image, Label, Orientation, Overlay,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::f64::consts::TAU;
use std::rc::Rc;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DrawTool {
    Pen,
    Highlighter,
    Arrow,
    Rect,
    Circle,
}

impl DrawTool {
    const ALL: [Self; 5] = [
        Self::Pen,
        Self::Highlighter,
        Self::Arrow,
        Self::Rect,
        Self::Circle,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Pen => "Pena",
            Self::Highlighter => "Stabilo",
            Self::Arrow => "Panah",
            Self::Rect => "Kotak",
            Self::Circle => "Lingkaran",
        }
    }
}

#[derive(Clone)]
struct Stroke {
    tool: DrawTool,
    color: (f64, f64, f64),
    width: f64,
    points: Vec<(f64, f64)>,
}

const PALETTE: [(&str, (f64, f64, f64), &str); 6] = [
    ("Merah", (0.95, 0.42, 0.50), "swatch-red"),
    ("Amber", (0.96, 0.68, 0.16), "swatch-amber"),
    ("Hijau", (0.58, 0.85, 0.56), "swatch-green"),
    ("Biru", (0.48, 0.72, 0.98), "swatch-blue"),
    ("Ungu", (0.78, 0.62, 0.96), "swatch-purple"),
    ("Putih", (0.96, 0.97, 0.99), "swatch-white"),
];

const WIDTHS: [(&str, f64); 3] = [("S", 3.2), ("M", 6.0), ("L", 11.0)];

/// Overlay Coretan / Anotasi Layar Langsung native GTK4 + Cairo (`dawnshell-draw`):
/// - Menggambar langsung di atas desktop aktif (Pena, Stabilo, Panah, Kotak, Lingkaran)
/// - Undo (`Ctrl+Z`), Hapus Semua (`C`), Simpan & Salin Screenshot (`Ctrl+S`), Tutup (`Esc`)
/// - 0% CPU & 0 timer latar saat tertutup.
#[derive(Clone)]
pub struct ScreenDrawOverlay {
    window: ApplicationWindow,
    canvas: DrawingArea,
    toolbar: Box,
    strokes: Rc<RefCell<Vec<Stroke>>>,
    active_stroke: Rc<RefCell<Option<Stroke>>>,
    tool: Rc<Cell<DrawTool>>,
    color_idx: Rc<Cell<usize>>,
    width_idx: Rc<Cell<usize>>,
}

impl ScreenDrawOverlay {
    pub fn new(app: &Application) -> Self {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["draw-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-draw");
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(-1);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Right, true);

        let strokes: Rc<RefCell<Vec<Stroke>>> = Rc::new(RefCell::new(Vec::new()));
        let active_stroke: Rc<RefCell<Option<Stroke>>> = Rc::new(RefCell::new(None));
        let tool = Rc::new(Cell::new(DrawTool::Pen));
        let color_idx = Rc::new(Cell::new(1usize)); // Amber default
        let width_idx = Rc::new(Cell::new(1usize)); // M (6px) default

        let canvas = DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .build();
        canvas.set_cursor(gdk::Cursor::from_name("crosshair", None).as_ref());

        {
            let st_draw = strokes.clone();
            let act_draw = active_stroke.clone();
            canvas.set_draw_func(move |_, cr, _, _| {
                let _ = cr.save();
                cr.set_operator(cairo::Operator::Clear);
                let _ = cr.paint();
                let _ = cr.restore();

                cr.set_operator(cairo::Operator::Over);
                for s in st_draw.borrow().iter() {
                    render_stroke(cr, s);
                }
                if let Some(ref cur) = *act_draw.borrow() {
                    render_stroke(cr, cur);
                }
            });
        }

        // === Toolbar Pill Flat-Tonal Mengambang di Bawah Layar ===
        let toolbar = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .halign(Align::Center)
            .valign(Align::End)
            .margin_bottom(74)
            .css_classes(["draw-toolbar"])
            .build();

        // 1. Pemilih Alat (Pena, Stabilo, Panah, Kotak, Lingkaran)
        let tool_group = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(3)
            .css_classes(["draw-group"])
            .build();
        let mut tool_btns: Vec<(DrawTool, Button)> = Vec::new();
        for t in DrawTool::ALL {
            let btn = Button::builder()
                .label(t.label())
                .can_focus(false)
                .css_classes(["draw-tool-btn"])
                .build();
            motion::set_class(&btn, "active", t == tool.get());
            tool_group.append(&btn);
            tool_btns.push((t, btn));
        }
        let tool_btns = Rc::new(tool_btns);
        for &(t, ref btn) in tool_btns.iter() {
            let tool_c = tool.clone();
            let all = tool_btns.clone();
            btn.connect_clicked(move |_| {
                tool_c.set(t);
                for &(ot, ref ob) in all.iter() {
                    motion::set_class(ob, "active", ot == t);
                }
            });
        }
        toolbar.append(&tool_group);

        // 2. Pilihan Warna (6 swatch bulat)
        let color_group = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(5)
            .valign(Align::Center)
            .css_classes(["draw-group"])
            .build();
        let mut color_btns: Vec<(usize, Button)> = Vec::new();
        for (idx, &(name, _, css_cls)) in PALETTE.iter().enumerate() {
            let dot = Box::builder()
                .width_request(14)
                .height_request(14)
                .halign(Align::Center)
                .valign(Align::Center)
                .css_classes(["draw-swatch-dot", css_cls])
                .build();
            let btn = Button::builder()
                .child(&dot)
                .can_focus(false)
                .tooltip_text(name)
                .css_classes(["draw-swatch-btn"])
                .build();
            motion::set_class(&btn, "active", idx == color_idx.get());
            color_group.append(&btn);
            color_btns.push((idx, btn));
        }
        let color_btns = Rc::new(color_btns);
        for &(idx, ref btn) in color_btns.iter() {
            let c_slot = color_idx.clone();
            let all = color_btns.clone();
            btn.connect_clicked(move |_| {
                c_slot.set(idx);
                for &(oi, ref ob) in all.iter() {
                    motion::set_class(ob, "active", oi == idx);
                }
            });
        }
        toolbar.append(&color_group);

        // 3. Ketebalan Goresan (S / M / L)
        let width_group = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(3)
            .css_classes(["draw-group"])
            .build();
        let mut width_btns: Vec<(usize, Button)> = Vec::new();
        for (idx, &(lbl, _)) in WIDTHS.iter().enumerate() {
            let btn = Button::builder()
                .label(lbl)
                .can_focus(false)
                .css_classes(["draw-size-btn"])
                .build();
            motion::set_class(&btn, "active", idx == width_idx.get());
            width_group.append(&btn);
            width_btns.push((idx, btn));
        }
        let width_btns = Rc::new(width_btns);
        for &(idx, ref btn) in width_btns.iter() {
            let w_slot = width_idx.clone();
            let all = width_btns.clone();
            btn.connect_clicked(move |_| {
                w_slot.set(idx);
                for &(oi, ref ob) in all.iter() {
                    motion::set_class(ob, "active", oi == idx);
                }
            });
        }
        toolbar.append(&width_group);

        // 4. Aksi: Undo, Clear, Save+Copy, Close
        let act_group = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(4)
            .css_classes(["draw-group"])
            .build();
        let undo_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("edit-undo-symbolic")
                    .pixel_size(14)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Undo (Ctrl+Z)")
            .css_classes(["draw-icon-btn"])
            .build();
        let clear_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("user-trash-symbolic")
                    .pixel_size(14)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Hapus Semua (C)")
            .css_classes(["draw-icon-btn"])
            .build();

        let save_inner = Box::new(Orientation::Horizontal, 5);
        save_inner.append(
            &Image::builder()
                .icon_name("document-save-symbolic")
                .pixel_size(14)
                .build(),
        );
        save_inner.append(&Label::new(Some("Simpan")));
        let save_btn = Button::builder()
            .child(&save_inner)
            .can_focus(false)
            .tooltip_text("Simpan & Salin Screenshot Coretan (Ctrl+S)")
            .css_classes(["draw-save-btn"])
            .build();

        let close_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(14)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Selesai (Esc)")
            .css_classes(["draw-close-btn"])
            .build();

        act_group.append(&undo_btn);
        act_group.append(&clear_btn);
        act_group.append(&save_btn);
        act_group.append(&close_btn);
        toolbar.append(&act_group);

        let overlay = Overlay::builder().hexpand(true).vexpand(true).build();
        overlay.set_child(Some(&canvas));
        overlay.add_overlay(&toolbar);
        window.set_child(Some(&overlay));

        let this = Self {
            window: window.clone(),
            canvas: canvas.clone(),
            toolbar: toolbar.clone(),
            strokes: strokes.clone(),
            active_stroke: active_stroke.clone(),
            tool: tool.clone(),
            color_idx: color_idx.clone(),
            width_idx: width_idx.clone(),
        };

        // Drag menggambar pada kanvas
        {
            let drag = GestureDrag::builder().button(1).build();
            let origin = Rc::new(Cell::new((0.0_f64, 0.0_f64)));

            let d_begin = this.clone();
            let orig_b = origin.clone();
            drag.connect_drag_begin(move |_, x, y| {
                orig_b.set((x, y));
                let cur_tool = d_begin.tool.get();
                let color = PALETTE[d_begin.color_idx.get() % PALETTE.len()].1;
                let base_w = WIDTHS[d_begin.width_idx.get() % WIDTHS.len()].1;
                let width = if cur_tool == DrawTool::Highlighter {
                    base_w * 3.2
                } else {
                    base_w
                };
                *d_begin.active_stroke.borrow_mut() = Some(Stroke {
                    tool: cur_tool,
                    color,
                    width,
                    points: vec![(x, y)],
                });
                d_begin.canvas.queue_draw();
            });

            let d_upd = this.clone();
            let orig_u = origin.clone();
            drag.connect_drag_update(move |_, dx, dy| {
                let (ox, oy) = orig_u.get();
                let nx = ox + dx;
                let ny = oy + dy;
                if let Some(ref mut st) = *d_upd.active_stroke.borrow_mut() {
                    match st.tool {
                        DrawTool::Pen | DrawTool::Highlighter => {
                            let push = st
                                .points
                                .last()
                                .is_none_or(|&(lx, ly)| (nx - lx).hypot(ny - ly) >= 1.8);
                            if push {
                                st.points.push((nx, ny));
                            }
                        }
                        DrawTool::Arrow | DrawTool::Rect | DrawTool::Circle => {
                            if st.points.len() < 2 {
                                st.points.push((nx, ny));
                            } else {
                                st.points[1] = (nx, ny);
                            }
                        }
                    }
                }
                d_upd.canvas.queue_draw();
            });

            let d_end = this.clone();
            drag.connect_drag_end(move |_, _, _| {
                if let Some(finished) = d_end.active_stroke.borrow_mut().take() {
                    if !finished.points.is_empty() {
                        d_end.strokes.borrow_mut().push(finished);
                    }
                }
                d_end.canvas.queue_draw();
            });
            canvas.add_controller(drag);
        }

        // Wiring tombol toolbar
        {
            let d = this.clone();
            undo_btn.connect_clicked(move |_| d.undo());
        }
        {
            let d = this.clone();
            clear_btn.connect_clicked(move |_| d.clear());
        }
        {
            let d = this.clone();
            save_btn.connect_clicked(move |_| d.save_and_copy());
        }
        {
            let d = this.clone();
            close_btn.connect_clicked(move |_| d.close());
        }

        // Keyboard: Esc tutup, Ctrl+Z undo, C clear, Ctrl+S simpan
        {
            let key_ctrl = EventControllerKey::new();
            let d = this.clone();
            key_ctrl.connect_key_pressed(move |_, key, _, mods| {
                let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
                match key {
                    gdk::Key::Escape => {
                        d.close();
                        glib::Propagation::Stop
                    }
                    gdk::Key::z | gdk::Key::Z if ctrl => {
                        d.undo();
                        glib::Propagation::Stop
                    }
                    gdk::Key::s | gdk::Key::S if ctrl => {
                        d.save_and_copy();
                        glib::Propagation::Stop
                    }
                    gdk::Key::c | gdk::Key::C if !ctrl => {
                        d.clear();
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                }
            });
            window.add_controller(key_ctrl);
        }

        this
    }

    pub fn toggle(&self) {
        if self.window.is_visible() {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn open(&self) {
        self.toolbar.set_visible(true);
        self.window.set_keyboard_mode(KeyboardMode::Exclusive);
        self.canvas.queue_draw();
        self.window.present();
    }

    pub fn close(&self) {
        self.window.set_keyboard_mode(KeyboardMode::None);
        self.window.set_visible(false);
        self.strokes.borrow_mut().clear();
        *self.active_stroke.borrow_mut() = None;
    }

    fn undo(&self) {
        self.strokes.borrow_mut().pop();
        self.canvas.queue_draw();
    }

    fn clear(&self) {
        self.strokes.borrow_mut().clear();
        *self.active_stroke.borrow_mut() = None;
        self.canvas.queue_draw();
    }

    /// Sembunyikan toolbar sejenak agar hasil `grim` hanya berisi layar + coretan bersih,
    /// lalu simpan ke folder Screenshots & salin ke clipboard Wayland.
    fn save_and_copy(&self) {
        self.toolbar.set_visible(false);
        let d = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(80), move || {
            let res = capture::save_screenshot_from_source_opts(
                None,
                CaptureScope::Fullscreen,
                None,
                true,
            );
            d.close();
            match res {
                Ok((saved, copied)) => {
                    let msg = if copied {
                        format!("Disimpan & disalin: {}", saved.display())
                    } else {
                        format!("Tersimpan di {}", saved.display())
                    };
                    capture::notify("Coretan Layar Disimpan", &msg);
                }
                Err(err) => {
                    capture::notify("Gagal Menyimpan Coretan", &err);
                }
            }
        });
    }
}

fn render_stroke(cr: &cairo::Context, st: &Stroke) {
    if st.points.is_empty() {
        return;
    }
    let (r, g, b) = st.color;
    let alpha = if st.tool == DrawTool::Highlighter {
        0.36
    } else {
        0.96
    };

    let _ = cr.save();
    cr.set_source_rgba(r, g, b, alpha);
    cr.set_line_width(st.width);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);

    match st.tool {
        DrawTool::Pen | DrawTool::Highlighter => {
            if st.points.len() == 1 {
                let (x, y) = st.points[0];
                cr.arc(x, y, st.width * 0.5, 0.0, TAU);
                let _ = cr.fill();
            } else {
                cr.new_path();
                let (x0, y0) = st.points[0];
                cr.move_to(x0, y0);
                for win in st.points.windows(2) {
                    let (ax, ay) = win[0];
                    let (bx, by) = win[1];
                    let mx = (ax + bx) * 0.5;
                    let my = (ay + by) * 0.5;
                    cr.curve_to(ax, ay, ax, ay, mx, my);
                }
                if let Some(&(lx, ly)) = st.points.last() {
                    cr.line_to(lx, ly);
                }
                let _ = cr.stroke();
            }
        }
        DrawTool::Arrow => {
            if st.points.len() >= 2 {
                let (x1, y1) = st.points[0];
                let (x2, y2) = st.points[1];
                cr.new_path();
                cr.move_to(x1, y1);
                cr.line_to(x2, y2);
                let _ = cr.stroke();

                let ang = (y2 - y1).atan2(x2 - x1);
                let head = (st.width * 3.0).clamp(12.0, 28.0);
                let spread = 0.46;
                cr.new_path();
                cr.move_to(x2, y2);
                cr.line_to(
                    x2 - head * (ang - spread).cos(),
                    y2 - head * (ang - spread).sin(),
                );
                cr.move_to(x2, y2);
                cr.line_to(
                    x2 - head * (ang + spread).cos(),
                    y2 - head * (ang + spread).sin(),
                );
                let _ = cr.stroke();
            }
        }
        DrawTool::Rect => {
            if st.points.len() >= 2 {
                let (x1, y1) = st.points[0];
                let (x2, y2) = st.points[1];
                let rx = x1.min(x2);
                let ry = y1.min(y2);
                let rw = (x2 - x1).abs();
                let rh = (y2 - y1).abs();
                if rw > 1.0 && rh > 1.0 {
                    let rad = 8.0_f64.min(rw * 0.25).min(rh * 0.25);
                    cr.new_path();
                    cr.arc(
                        rx + rw - rad,
                        ry + rad,
                        rad,
                        -std::f64::consts::FRAC_PI_2,
                        0.0,
                    );
                    cr.arc(
                        rx + rw - rad,
                        ry + rh - rad,
                        rad,
                        0.0,
                        std::f64::consts::FRAC_PI_2,
                    );
                    cr.arc(
                        rx + rad,
                        ry + rh - rad,
                        rad,
                        std::f64::consts::FRAC_PI_2,
                        std::f64::consts::PI,
                    );
                    cr.arc(
                        rx + rad,
                        ry + rad,
                        rad,
                        std::f64::consts::PI,
                        1.5 * std::f64::consts::PI,
                    );
                    cr.close_path();
                    let _ = cr.stroke();
                }
            }
        }
        DrawTool::Circle => {
            if st.points.len() >= 2 {
                let (x1, y1) = st.points[0];
                let (x2, y2) = st.points[1];
                let cx = (x1 + x2) * 0.5;
                let cy = (y1 + y2) * 0.5;
                let rx = ((x2 - x1) * 0.5).abs();
                let ry = ((y2 - y1) * 0.5).abs();
                if rx > 1.0 && ry > 1.0 {
                    cr.translate(cx, cy);
                    cr.scale(rx, ry);
                    cr.new_path();
                    cr.arc(0.0, 0.0, 1.0, 0.0, TAU);
                    let _ = cr.restore();
                    let _ = cr.save();
                    cr.set_source_rgba(r, g, b, alpha);
                    cr.set_line_width(st.width);
                    let _ = cr.stroke();
                }
            }
        }
    }

    let _ = cr.restore();
}
