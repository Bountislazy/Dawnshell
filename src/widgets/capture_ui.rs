use crate::capture::{
    self, CaptureMode, CaptureScope, RecorderBackend, RecordingController, Region,
};
use crate::motion;
use crate::settings::Settings;
use crate::theme;
use crate::widgets::capture_review::{run_bg, ReviewModal};
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gdk, glib, Align, Application, ApplicationWindow, Box, Button, ContentFit, DrawingArea,
    EventControllerKey, GestureClick, GestureDrag, Image, Label, Orientation, Overlay, Picture,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

type RecordingCallback = Rc<dyn Fn(bool)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragKind {
    Draw,
    Move,
    ResizeL,
    ResizeR,
    ResizeT,
    ResizeB,
    ResizeTL,
    ResizeTR,
    ResizeBL,
    ResizeBR,
}

/// Overlay Screenshot & Rekam Layar bergaya Serpantinum (`ScreenshotOverlay.qml`):
/// - Membekukan tampilan layar sebelum overlay terbuka pada mode Foto
/// - Kotak seleksi interaktif (tarik baru, geser posisi, atau resize tepi/sudut, serta toggle Full Screen)
/// - Pill kontrol mengambang di bawah layar dengan switch Foto ⇄ Video, toggle Audio Internal/Mic,
///   aksi cepat Anotasi / Scan QR / OCR / Full Screen, dan tombol shutter lingkaran khas Serpantinum.
#[derive(Clone)]
pub struct CaptureOverlay {
    window: ApplicationWindow,
    freeze_pic: Picture,
    canvas: DrawingArea,
    mode: Rc<Cell<CaptureMode>>,
    scope: Rc<Cell<CaptureScope>>,
    audio_internal: Rc<Cell<bool>>,
    audio_mic: Rc<Cell<bool>>,
    backend: Rc<Cell<Option<RecorderBackend>>>,
    selection: Rc<Cell<Option<Region>>>,
    saved_area: Rc<Cell<Option<Region>>>,
    drag_kind: Rc<Cell<DragKind>>,
    drag_origin: Rc<Cell<Option<(f64, f64)>>>,
    drag_init_reg: Rc<Cell<Option<Region>>>,
    freeze_path: Rc<RefCell<Option<PathBuf>>>,
    recorder: RecordingController,
    on_recording_changed: RecordingCallback,
    review: ReviewModal,
    settings: Rc<RefCell<Settings>>,
    auto_ocr: Rc<Cell<bool>>,
    // Widget pill bawah
    toolbar: Box,
    foto_btn: Button,
    video_btn: Button,
    foto_tools_box: Box,
    video_tools_box: Box,
    backend_lbl: Label,
    desk_btn: Button,
    desk_icon: Image,
    mic_btn: Button,
    mic_icon: Image,
    max_btn: Button,
    max_icon: Image,
    shutter_btn: Button,
    shutter_box: Box,
}

impl CaptureOverlay {
    pub fn new<F>(
        app: &Application,
        settings: Rc<RefCell<Settings>>,
        on_recording_changed: F,
    ) -> Self
    where
        F: Fn(bool) + 'static,
    {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["capture-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-capture");
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        window.set_exclusive_zone(-1);
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Right, true);

        let mode = Rc::new(Cell::new(CaptureMode::Screenshot));
        let scope = Rc::new(Cell::new(CaptureScope::Area));
        let audio_internal = Rc::new(Cell::new(settings.borrow().capture_default_audio_internal));
        let audio_mic = Rc::new(Cell::new(settings.borrow().capture_default_audio_mic));
        let backend = Rc::new(Cell::new(capture::detect_recorder()));
        let selection: Rc<Cell<Option<Region>>> = Rc::new(Cell::new(None));
        let saved_area: Rc<Cell<Option<Region>>> = Rc::new(Cell::new(None));
        let drag_kind = Rc::new(Cell::new(DragKind::Draw));
        let drag_origin: Rc<Cell<Option<(f64, f64)>>> = Rc::new(Cell::new(None));
        let drag_init_reg: Rc<Cell<Option<Region>>> = Rc::new(Cell::new(None));
        let freeze_path: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let auto_ocr = Rc::new(Cell::new(false));

        let overlay = Overlay::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .build();

        // Lapisan latar belakang beku (frozen frame gaya Serpantinum)
        let freeze_pic = Picture::builder()
            .content_fit(ContentFit::Fill)
            .can_shrink(true)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .can_target(false)
            .visible(false)
            .build();

        // Kanvas interaktif dimmer + kotak seleksi area
        let canvas = DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .can_target(true)
            .build();
        canvas.set_cursor(gdk::Cursor::from_name("crosshair", None).as_ref());

        let sel_draw = selection.clone();
        let scope_draw = scope.clone();
        let mode_draw = mode.clone();
        let ocr_draw = auto_ocr.clone();
        canvas.set_draw_func(move |_, cr, w, h| {
            draw_serpantinum_overlay(
                cr,
                w as f64,
                h as f64,
                scope_draw.get(),
                mode_draw.get(),
                sel_draw.get(),
                ocr_draw.get(),
            );
        });

        // === Pill Toolbar Bawah Gaya Serpantinum (2-Tier Rounded Card) ===
        let toolbar = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .halign(Align::Center)
            .valign(Align::End)
            .margin_bottom(24)
            .css_classes(["sp-toolbar"])
            .build();
        toolbar.set_cursor(gdk::Cursor::from_name("default", None).as_ref());

        // --- Baris Atas: Mode Switch + Tool Icons ---
        let top_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();

        // Mode Switch Pill (Foto ⇄ Video) gaya Serpantinum Switch
        let mode_switch = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(2)
            .homogeneous(true)
            .css_classes(["sp-mode-switch"])
            .build();

        let foto_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("camera-photo-symbolic")
                    .pixel_size(16)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Mode Screenshot")
            .css_classes(["sp-switch-opt", "active"])
            .build();

        let video_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("media-record-symbolic")
                    .pixel_size(15)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Mode Rekam Layar")
            .css_classes(["sp-switch-opt"])
            .build();

        mode_switch.append(&foto_btn);
        mode_switch.append(&video_btn);
        top_row.append(&mode_switch);

        // Grup Ikon Mode Foto: Anotasi, Scan QR, OCR
        let foto_tools_box = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .build();

        let edit_btn = make_tool_icon("document-edit-symbolic", "Anotasi / Edit");
        let qr_btn = make_tool_icon("view-grid-symbolic", "Scan QR Code");
        let ocr_btn = make_tool_icon("accessories-character-map-symbolic", "Ekstrak Teks (OCR)");
        foto_tools_box.append(&edit_btn);
        foto_tools_box.append(&qr_btn);
        foto_tools_box.append(&ocr_btn);
        top_row.append(&foto_tools_box);

        // Grup Kontrol Mode Video: Backend + Audio Internal + Audio Mic
        let video_tools_box = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .visible(false)
            .build();

        let backend_lbl = Label::new(Some("Recorder"));
        let backend_inner = Box::new(Orientation::Horizontal, 5);
        backend_inner.append(
            &Image::builder()
                .icon_name("video-x-generic-symbolic")
                .pixel_size(14)
                .build(),
        );
        backend_inner.append(&backend_lbl);
        let backend_btn = Button::builder()
            .child(&backend_inner)
            .can_focus(false)
            .tooltip_text("Ganti backend rekam layar")
            .css_classes(["sp-backend-btn"])
            .build();

        let desk_icon = Image::builder()
            .icon_name("audio-speakers-symbolic")
            .pixel_size(16)
            .build();
        let desk_btn = Button::builder()
            .child(&desk_icon)
            .can_focus(false)
            .tooltip_text("Audio Internal (Desktop)")
            .css_classes(["sp-icon-btn", "active"])
            .build();

        let mic_icon = Image::builder()
            .icon_name("microphone-sensitivity-muted-symbolic")
            .pixel_size(16)
            .build();
        let mic_btn = Button::builder()
            .child(&mic_icon)
            .can_focus(false)
            .tooltip_text("Audio Eksternal (Mikrofon)")
            .css_classes(["sp-icon-btn"])
            .build();

        video_tools_box.append(&backend_btn);
        video_tools_box.append(&desk_btn);
        video_tools_box.append(&mic_btn);
        top_row.append(&video_tools_box);

        // Tombol Toggle Full Screen <-> Area & Close merah khas Serpantinum
        let max_icon = Image::builder()
            .icon_name("view-fullscreen-symbolic")
            .pixel_size(16)
            .build();
        let max_btn = Button::builder()
            .child(&max_icon)
            .can_focus(false)
            .tooltip_text("Toggle Full Screen / Area")
            .css_classes(["sp-icon-btn"])
            .build();

        let close_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(16)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Batal (Esc / Klik Kanan)")
            .css_classes(["sp-close-btn"])
            .build();

        top_row.append(&max_btn);
        top_row.append(&close_btn);

        // --- Baris Bawah: Track Garis Kiri + Shutter Lingkaran + Track Garis Kanan ---
        let shutter_box = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .hexpand(true)
            .halign(Align::Fill)
            .valign(Align::Center)
            .css_classes(["sp-shutter-row"])
            .build();

        let track_left = Box::builder()
            .hexpand(true)
            .valign(Align::Center)
            .css_classes(["sp-track", "sp-track-left"])
            .build();
        let track_right = Box::builder()
            .hexpand(true)
            .valign(Align::Center)
            .css_classes(["sp-track", "sp-track-right"])
            .build();

        let shutter_btn = Button::builder()
            .can_focus(false)
            .width_request(38)
            .height_request(38)
            .halign(Align::Center)
            .valign(Align::Center)
            .tooltip_text("Ambil Screenshot / Mulai Rekam (Enter)")
            .css_classes(["sp-shutter-btn"])
            .build();

        shutter_box.append(&track_left);
        shutter_box.append(&shutter_btn);
        shutter_box.append(&track_right);

        toolbar.append(&top_row);
        toolbar.append(&shutter_box);

        overlay.set_child(Some(&freeze_pic));
        overlay.add_overlay(&canvas);
        overlay.add_overlay(&toolbar);
        window.set_child(Some(&overlay));

        let recapture_slot: Rc<RefCell<Option<CaptureOverlay>>> = Rc::new(RefCell::new(None));
        let recapture_ref = recapture_slot.clone();
        let review = ReviewModal::new(app, move || {
            if let Some(ov) = recapture_ref.borrow().as_ref() {
                ov.open();
            }
        });

        let this = Self {
            window: window.clone(),
            freeze_pic,
            canvas: canvas.clone(),
            mode,
            scope,
            audio_internal,
            audio_mic,
            backend,
            selection,
            saved_area,
            drag_kind,
            drag_origin,
            drag_init_reg,
            freeze_path,
            recorder: RecordingController::new(),
            on_recording_changed: Rc::new(on_recording_changed),
            review,
            toolbar,
            foto_btn: foto_btn.clone(),
            video_btn: video_btn.clone(),
            foto_tools_box,
            video_tools_box,
            backend_lbl,
            desk_btn: desk_btn.clone(),
            desk_icon,
            mic_btn: mic_btn.clone(),
            mic_icon,
            max_btn: max_btn.clone(),
            max_icon,
            shutter_btn: shutter_btn.clone(),
            shutter_box,
            settings: settings.clone(),
            auto_ocr,
        };

        // Wiring Mode Switch (Foto ⇄ Video)
        {
            let c = this.clone();
            foto_btn.connect_clicked(move |_| {
                if c.mode.replace(CaptureMode::Screenshot) != CaptureMode::Screenshot {
                    c.sync_toolbar();
                    c.canvas.queue_draw();
                }
            });
        }
        {
            let c = this.clone();
            video_btn.connect_clicked(move |_| {
                if c.mode.replace(CaptureMode::Record) != CaptureMode::Record {
                    c.sync_toolbar();
                    c.canvas.queue_draw();
                }
            });
        }

        // Wiring Backend recorder cycler
        {
            let c = this.clone();
            backend_btn.connect_clicked(move |_| {
                let list = capture::available_recorders();
                if list.len() > 1 {
                    let cur = c.backend.get();
                    let idx = list.iter().position(|b| Some(*b) == cur).unwrap_or(0);
                    c.backend.set(Some(list[(idx + 1) % list.len()]));
                    c.sync_toolbar();
                }
            });
        }

        // Wiring Audio Internal & Eksternal (Mic) toggles
        {
            let c = this.clone();
            desk_btn.connect_clicked(move |_| {
                c.audio_internal.set(!c.audio_internal.get());
                c.sync_toolbar();
            });
        }
        {
            let c = this.clone();
            mic_btn.connect_clicked(move |_| {
                c.audio_mic.set(!c.audio_mic.get());
                c.sync_toolbar();
            });
        }

        // Wiring Full Screen / Area toggle
        {
            let c = this.clone();
            max_btn.connect_clicked(move |_| c.toggle_fullscreen_scope());
        }

        // Wiring Anotasi / QR / OCR langsung dari toolbar Foto
        {
            let c = this.clone();
            edit_btn.connect_clicked(move |_| c.run_foto_with_annotate());
        }
        {
            let c = this.clone();
            qr_btn.connect_clicked(move |_| c.run_scan_qr());
        }
        {
            let c = this.clone();
            ocr_btn.connect_clicked(move |_| c.run_ocr());
        }

        // Wiring Shutter & Close
        {
            let c = this.clone();
            shutter_btn.connect_clicked(move |_| c.trigger_shutter());
        }
        {
            let c = this.clone();
            close_btn.connect_clicked(move |_| c.close());
        }

        // Keyboard: Esc batal, Enter eksekusi shutter
        let key_ctrl = EventControllerKey::new();
        let c_key = this.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, _| match key {
            gdk::Key::Escape => {
                c_key.close();
                glib::Propagation::Stop
            }
            gdk::Key::Return | gdk::Key::KP_Enter => {
                c_key.trigger_shutter();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        window.add_controller(key_ctrl);

        // Klik kanan di kanvas -> batal langsung (seperti Serpantinum)
        let right_click = GestureClick::builder().button(3).build();
        let c_rc = this.clone();
        right_click.connect_pressed(move |_, _, _, _| c_rc.close());
        canvas.add_controller(right_click);

        // Drag seleksi area gaya Serpantinum (tarik baru, geser, resize tepi/sudut)
        let drag = GestureDrag::builder().button(1).build();
        let c_ds = this.clone();
        drag.connect_drag_begin(move |_, x, y| {
            // Saat mode Fullscreen aktif, drag di area mana pun langsung memulai seleksi region baru
            // (sebelumnya selalu dianggap DragKind::Move karena hit_test mengenai rect 0..w x 0..h).
            let kind = if c_ds.scope.get() == CaptureScope::Fullscreen {
                DragKind::Draw
            } else {
                hit_test_selection(x, y, c_ds.effective_selection())
            };
            let cur_sel = c_ds.effective_selection();
            c_ds.drag_kind.set(kind);
            c_ds.drag_origin.set(Some((x, y)));
            c_ds.drag_init_reg.set(cur_sel);
            if kind == DragKind::Draw {
                c_ds.scope.set(CaptureScope::Area);
                c_ds.selection.set(Some(Region::from_points(x, y, x, y)));
                c_ds.sync_toolbar();
            }
            c_ds.canvas.queue_draw();
        });

        let c_du = this.clone();
        drag.connect_drag_update(move |_, dx, dy| {
            let Some((ox, oy)) = c_du.drag_origin.get() else {
                return;
            };
            let w_max = c_du.canvas.width() as f64;
            let h_max = c_du.canvas.height() as f64;
            let kind = c_du.drag_kind.get();

            if kind == DragKind::Draw {
                let cx = (ox + dx).clamp(0.0, w_max);
                let cy = (oy + dy).clamp(0.0, h_max);
                c_du.selection
                    .set(Some(Region::from_points(ox, oy, cx, cy)));
            } else if let Some(init) = c_du.drag_init_reg.get() {
                c_du.scope.set(CaptureScope::Area);
                let updated = apply_drag_transform(kind, init, dx, dy, w_max, h_max);
                c_du.selection.set(Some(updated));
                c_du.sync_toolbar();
            }
            c_du.canvas.queue_draw();
        });

        let c_de = this.clone();
        drag.connect_drag_end(move |_, dx, dy| {
            let Some((ox, oy)) = c_de.drag_origin.take() else {
                return;
            };
            let kind = c_de.drag_kind.get();
            if kind == DragKind::Draw {
                let reg = Region::from_points(
                    ox,
                    oy,
                    (ox + dx).clamp(0.0, c_de.canvas.width() as f64),
                    (oy + dy).clamp(0.0, c_de.canvas.height() as f64),
                );
                if reg.is_valid() {
                    c_de.selection.set(Some(reg));
                    c_de.saved_area.set(Some(reg));
                    if c_de.auto_ocr.get() {
                        c_de.run_ocr();
                        return;
                    }
                } else {
                    c_de.selection.set(None);
                }
            } else if let Some(reg) = c_de.selection.get().filter(|r| r.is_valid()) {
                c_de.saved_area.set(Some(reg));
            }
            c_de.canvas.queue_draw();
        });
        canvas.add_controller(drag);

        *recapture_slot.borrow_mut() = Some(this.clone());
        this.sync_toolbar();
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
        self.auto_ocr.set(false);
        self.open_internal();
    }

    /// Buka overlay seleksi langsung dalam mode OCR satu-tarik:
    /// begitu pengguna melepas kotak seleksi di atas teks, OCR (`tesseract`) langsung dieksekusi & disalin ke clipboard.
    pub fn open_for_ocr(&self) {
        self.mode.set(CaptureMode::Screenshot);
        self.selection.set(None);
        self.auto_ocr.set(true);
        self.open_internal();
    }

    fn open_internal(&self) {
        self.review.close();
        self.drag_origin.set(None);
        // Selalu mulai di mode Area agar pengguna bisa langsung menarik kotak region
        self.scope.set(CaptureScope::Area);
        self.backend.set(capture::detect_recorder());
        {
            let s = self.settings.borrow();
            self.audio_internal.set(s.capture_default_audio_internal);
            self.audio_mic.set(s.capture_default_audio_mic);
        }

        // Jika mode default Screenshot & belum ada freeze: tangkap layar dulu sebelum overlay tampil (gaya Serpantinum)
        let this = self.clone();
        run_bg(capture::capture_fullscreen_freeze, move |res| {
            if let Ok(path) = res {
                this.freeze_pic.set_filename(Some(&path));
                this.freeze_pic
                    .set_visible(this.mode.get() == CaptureMode::Screenshot);
                if let Some(old) = this.freeze_path.borrow_mut().replace(path) {
                    let _ = fs::remove_file(old);
                }
            } else {
                this.freeze_pic.set_visible(false);
            }
            this.sync_toolbar();
            this.canvas.queue_draw();
            this.window.present();
        });
    }

    pub fn close(&self) {
        self.auto_ocr.set(false);
        self.drag_origin.set(None);
        self.window.set_visible(false);
        self.freeze_pic.set_filename(None::<&std::path::Path>);
        self.freeze_pic.set_visible(false);
        if let Some(old) = self.freeze_path.borrow_mut().take() {
            let _ = fs::remove_file(old);
        }
    }

    /// Hentikan rekaman layar secara bersih (`SIGINT` + `wait()`), lalu buka Review video.
    pub fn stop_recording(&self) {
        if !self.recorder.is_recording() {
            return;
        }
        let rec = self.recorder.clone();
        let on_change = self.on_recording_changed.clone();
        let review = self.review.clone();
        let show_review = self.settings.borrow().capture_show_review;

        run_bg(
            move || rec.stop(),
            move |res| {
                on_change(false);
                match res {
                    Ok(path) => {
                        if show_review {
                            review.show_recording(path);
                        } else {
                            capture::notify(
                                "Rekam Layar Disimpan",
                                &format!("Video tersimpan di {}", path.display()),
                            );
                        }
                    }
                    Err(err) => review.show_error("Rekam Layar Gagal", &err),
                }
            },
        );
    }

    fn effective_selection(&self) -> Option<Region> {
        if self.scope.get() == CaptureScope::Fullscreen {
            let w = self.canvas.width();
            let h = self.canvas.height();
            if w > 0 && h > 0 {
                return Some(Region { x: 0, y: 0, w, h });
            }
        }
        self.selection.get()
    }

    fn resolve_target(&self) -> (CaptureScope, Option<Region>) {
        if self.scope.get() == CaptureScope::Fullscreen {
            return (CaptureScope::Fullscreen, None);
        }
        match self.selection.get().filter(|r| r.is_valid()) {
            Some(reg) => (CaptureScope::Area, Some(reg)),
            None => (CaptureScope::Fullscreen, None),
        }
    }

    fn toggle_fullscreen_scope(&self) {
        if self.scope.get() == CaptureScope::Fullscreen {
            self.scope.set(CaptureScope::Area);
            self.selection.set(self.saved_area.get());
        } else {
            if let Some(cur) = self.selection.get().filter(|r| r.is_valid()) {
                self.saved_area.set(Some(cur));
            }
            self.scope.set(CaptureScope::Fullscreen);
        }
        self.sync_toolbar();
        self.canvas.queue_draw();
    }

    fn trigger_shutter(&self) {
        if self.mode.get() == CaptureMode::Record {
            if self.recorder.is_recording() {
                self.close();
                self.stop_recording();
                return;
            }
            let (sc, reg) = self.resolve_target();
            let internal = self.audio_internal.get();
            let mic = self.audio_mic.get();
            let bk = self.backend.get();
            let rec = self.recorder.clone();
            let on_rec = self.on_recording_changed.clone();
            let review = self.review.clone();

            self.close();
            run_bg(
                move || rec.start(sc, reg, internal, mic, bk),
                move |res| match res {
                    Ok(path) => {
                        on_rec(true);
                        capture::notify(
                            "Rekam Layar Dimulai",
                            &format!("Merekam ke {}", path.display()),
                        );
                    }
                    Err(err) => {
                        on_rec(false);
                        review.show_error("Rekam Layar Gagal", &err);
                    }
                },
            );
            return;
        }

        // Mode Foto: otomatis simpan ke folder Screenshots + salin jika aktif + buka Review Modal
        let (sc, reg) = self.resolve_target();
        let freeze_copy = self.take_or_clone_freeze();
        let reg = self.scale_region_for_freeze(reg, freeze_copy.as_deref());
        let review = self.review.clone();
        let (auto_copy, show_review) = {
            let s = self.settings.borrow();
            (s.capture_auto_copy, s.capture_show_review)
        };
        self.close();

        run_bg(
            move || {
                let res = capture::save_screenshot_from_source_opts(
                    freeze_copy.as_deref(),
                    sc,
                    reg,
                    auto_copy,
                );
                if let Some(tmp) = freeze_copy {
                    let _ = fs::remove_file(tmp);
                }
                res
            },
            move |res| match res {
                Ok((saved, copied)) => {
                    capture::notify(
                        "Screenshot Disimpan",
                        &format!("Tersimpan di {}", saved.display()),
                    );
                    if show_review {
                        review.show_screenshot(saved, copied);
                    }
                }
                Err(err) => review.show_error("Screenshot Gagal", &err),
            },
        );
    }

    fn run_foto_with_annotate(&self) {
        let (sc, reg) = self.resolve_target();
        let freeze_copy = self.take_or_clone_freeze();
        let reg = self.scale_region_for_freeze(reg, freeze_copy.as_deref());
        let review = self.review.clone();
        let auto_copy = self.settings.borrow().capture_auto_copy;
        self.close();

        run_bg(
            move || -> Result<(PathBuf, bool), String> {
                let res = capture::save_screenshot_from_source_opts(
                    freeze_copy.as_deref(),
                    sc,
                    reg,
                    auto_copy,
                );
                if let Some(tmp) = freeze_copy {
                    let _ = fs::remove_file(tmp);
                }
                let (saved, copied) = res?;
                if capture::has_bin("satty") {
                    let annotated = capture::annotate_image_file(&saved)?;
                    let c = if auto_copy {
                        capture::copy_image_file(&annotated).is_ok() || copied
                    } else {
                        copied
                    };
                    Ok((annotated, c))
                } else {
                    Ok((saved, copied))
                }
            },
            move |res| match res {
                Ok((path, copied)) => {
                    capture::notify(
                        "Screenshot Disimpan",
                        &format!("Tersimpan di {}", path.display()),
                    );
                    review.show_screenshot(path, copied)
                }
                Err(err) => review.show_error("Anotasi Gagal", &err),
            },
        );
    }

    fn run_scan_qr(&self) {
        let (sc, reg) = self.resolve_target();
        let freeze_copy = self.take_or_clone_freeze();
        let reg = self.scale_region_for_freeze(reg, freeze_copy.as_deref());
        let review = self.review.clone();
        self.close();

        run_bg(
            move || {
                let img = capture::capture_temp_from_source(freeze_copy.as_deref(), sc, reg)?;
                if let Some(tmp) = freeze_copy {
                    let _ = fs::remove_file(tmp);
                }
                match capture::qr_image_file(&img) {
                    Ok((text, copied)) => Ok((img, text, copied)),
                    Err(err) => {
                        let _ = fs::remove_file(&img);
                        Err(err)
                    }
                }
            },
            move |res| match res {
                Ok((img, text, copied)) => review.show_text(true, text, Some(img), copied, true),
                Err(err) => review.show_error("Scan QR Gagal", &err),
            },
        );
    }

    fn run_ocr(&self) {
        let (sc, reg) = self.resolve_target();
        let freeze_copy = self.take_or_clone_freeze();
        let reg = self.scale_region_for_freeze(reg, freeze_copy.as_deref());
        let review = self.review.clone();
        self.close();

        run_bg(
            move || {
                let img = capture::capture_temp_from_source(freeze_copy.as_deref(), sc, reg)?;
                if let Some(tmp) = freeze_copy {
                    let _ = fs::remove_file(tmp);
                }
                match capture::ocr_image_file(&img) {
                    Ok((text, copied)) => Ok((img, text, copied)),
                    Err(err) => {
                        let _ = fs::remove_file(&img);
                        Err(err)
                    }
                }
            },
            move |res| match res {
                Ok((img, text, copied)) => review.show_text(false, text, Some(img), copied, true),
                Err(err) => review.show_error("OCR Teks Gagal", &err),
            },
        );
    }

    /// Sesuaikan koordinat region logis GTK ke resolusi piksel asli PNG freeze (penting untuk HiDPI / fractional scale).
    fn scale_region_for_freeze(
        &self,
        reg: Option<Region>,
        freeze: Option<&std::path::Path>,
    ) -> Option<Region> {
        let r = reg?;
        let cw = self.canvas.width() as f64;
        let ch = self.canvas.height() as f64;
        if cw <= 1.0 || ch <= 1.0 {
            return Some(r);
        }
        let Some(src) = freeze.filter(|p| p.is_file()) else {
            return Some(r);
        };
        let Some((_, pw, ph)) = gtk::gdk_pixbuf::Pixbuf::file_info(src) else {
            return Some(r);
        };
        if pw <= 0 || ph <= 0 {
            return Some(r);
        }
        let sx = pw as f64 / cw;
        let sy = ph as f64 / ch;
        Some(Region {
            x: (r.x as f64 * sx).round() as i32,
            y: (r.y as f64 * sy).round() as i32,
            w: (r.w as f64 * sx).round().max(1.0) as i32,
            h: (r.h as f64 * sy).round().max(1.0) as i32,
        })
    }

    fn take_or_clone_freeze(&self) -> Option<PathBuf> {
        let cur = self.freeze_path.borrow_mut().take()?;
        let dst = std::env::temp_dir().join(format!(
            "dawnshell-work-{}-{}.png",
            std::process::id(),
            cur.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
        ));
        if fs::rename(&cur, &dst).is_ok() {
            Some(dst)
        } else {
            Some(cur)
        }
    }

    fn sync_toolbar(&self) {
        let is_video = self.mode.get() == CaptureMode::Record;
        let is_full = self.scope.get() == CaptureScope::Fullscreen;

        motion::set_class(&self.foto_btn, "active", !is_video);
        motion::set_class(&self.video_btn, "active", is_video);
        self.foto_tools_box.set_visible(!is_video);
        self.video_tools_box.set_visible(is_video);
        self.freeze_pic
            .set_visible(!is_video && self.freeze_path.borrow().is_some());

        let bk_label = self
            .backend
            .get()
            .map(RecorderBackend::label)
            .unwrap_or("No Recorder");
        self.backend_lbl.set_label(bk_label);

        let desk_on = self.audio_internal.get();
        motion::set_class(&self.desk_btn, "active", desk_on);
        motion::set_class(&self.desk_btn, "muted", !desk_on);
        self.desk_icon.set_icon_name(Some(if desk_on {
            "audio-speakers-symbolic"
        } else {
            "audio-volume-muted-symbolic"
        }));

        let mic_on = self.audio_mic.get();
        motion::set_class(&self.mic_btn, "active", mic_on);
        motion::set_class(&self.mic_btn, "muted", !mic_on);
        self.mic_icon.set_icon_name(Some(if mic_on {
            "audio-input-microphone-symbolic"
        } else {
            "microphone-sensitivity-muted-symbolic"
        }));

        motion::set_class(&self.max_btn, "active", is_full);
        self.max_icon.set_icon_name(Some(if is_full {
            "view-restore-symbolic"
        } else {
            "view-fullscreen-symbolic"
        }));

        motion::set_class(&self.shutter_btn, "recording", is_video);
        motion::set_class(&self.shutter_box, "recording", is_video);
        let _ = &self.toolbar;
    }
}

fn make_tool_icon(icon_name: &str, tooltip: &str) -> Button {
    Button::builder()
        .child(&Image::builder().icon_name(icon_name).pixel_size(16).build())
        .can_focus(false)
        .tooltip_text(tooltip)
        .css_classes(["sp-icon-btn"])
        .build()
}

fn hit_test_selection(x: f64, y: f64, reg: Option<Region>) -> DragKind {
    let Some(r) = reg.filter(|r| r.is_valid()) else {
        return DragKind::Draw;
    };
    let rx = r.x as f64;
    let ry = r.y as f64;
    let rw = r.w as f64;
    let rh = r.h as f64;
    let m = 18.0;

    let on_l = (x - rx).abs() <= m;
    let on_r = (x - (rx + rw)).abs() <= m;
    let on_t = (y - ry).abs() <= m;
    let on_b = (y - (ry + rh)).abs() <= m;
    let in_x = x >= rx - m && x <= rx + rw + m;
    let in_y = y >= ry - m && y <= ry + rh + m;

    if on_t && on_l {
        DragKind::ResizeTL
    } else if on_t && on_r {
        DragKind::ResizeTR
    } else if on_b && on_l {
        DragKind::ResizeBL
    } else if on_b && on_r {
        DragKind::ResizeBR
    } else if on_t && in_x {
        DragKind::ResizeT
    } else if on_b && in_x {
        DragKind::ResizeB
    } else if on_l && in_y {
        DragKind::ResizeL
    } else if on_r && in_y {
        DragKind::ResizeR
    } else if x > rx && x < rx + rw && y > ry && y < ry + rh {
        DragKind::Move
    } else {
        DragKind::Draw
    }
}

fn apply_drag_transform(
    kind: DragKind,
    init: Region,
    dx: f64,
    dy: f64,
    w_max: f64,
    h_max: f64,
) -> Region {
    let ix = init.x as f64;
    let iy = init.y as f64;
    let iw = init.w as f64;
    let ih = init.h as f64;
    let min_sz = 16.0;

    let (nx, ny, nw, nh) = match kind {
        DragKind::Move => {
            let tx = (ix + dx).clamp(0.0, (w_max - iw).max(0.0));
            let ty = (iy + dy).clamp(0.0, (h_max - ih).max(0.0));
            (tx, ty, iw, ih)
        }
        DragKind::ResizeL => {
            let tx = (ix + dx).clamp(0.0, ix + iw - min_sz);
            (tx, iy, iw + (ix - tx), ih)
        }
        DragKind::ResizeR => (ix, iy, (iw + dx).clamp(min_sz, w_max - ix), ih),
        DragKind::ResizeT => {
            let ty = (iy + dy).clamp(0.0, iy + ih - min_sz);
            (ix, ty, iw, ih + (iy - ty))
        }
        DragKind::ResizeB => (ix, iy, iw, (ih + dy).clamp(min_sz, h_max - iy)),
        DragKind::ResizeTL => {
            let tx = (ix + dx).clamp(0.0, ix + iw - min_sz);
            let ty = (iy + dy).clamp(0.0, iy + ih - min_sz);
            (tx, ty, iw + (ix - tx), ih + (iy - ty))
        }
        DragKind::ResizeTR => {
            let ty = (iy + dy).clamp(0.0, iy + ih - min_sz);
            (ix, ty, (iw + dx).clamp(min_sz, w_max - ix), ih + (iy - ty))
        }
        DragKind::ResizeBL => {
            let tx = (ix + dx).clamp(0.0, ix + iw - min_sz);
            (tx, iy, iw + (ix - tx), (ih + dy).clamp(min_sz, h_max - iy))
        }
        DragKind::ResizeBR => (
            ix,
            iy,
            (iw + dx).clamp(min_sz, w_max - ix),
            (ih + dy).clamp(min_sz, h_max - iy),
        ),
        DragKind::Draw => (ix, iy, iw, ih),
    };

    Region {
        x: nx.round() as i32,
        y: ny.round() as i32,
        w: nw.round() as i32,
        h: nh.round() as i32,
    }
}

fn draw_serpantinum_overlay(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    scope: CaptureScope,
    mode: CaptureMode,
    selection: Option<Region>,
    auto_ocr: bool,
) {
    let pal = theme::current_palette();
    let (ar, ag, ab) = if mode == CaptureMode::Record {
        parse_hex(pal.red)
    } else {
        parse_hex(pal.accent)
    };

    // Scrim gelap lembut seperti `ThemeBackend.crust` Serpantinum
    cr.set_operator(cairo::Operator::Source);
    let scrim_alpha = if scope == CaptureScope::Fullscreen {
        0.18
    } else {
        0.58
    };
    cr.set_source_rgba(0.05, 0.07, 0.10, scrim_alpha);
    let _ = cr.paint();

    if auto_ocr && selection.is_none() {
        let banner = "OCR — Tarik kotak di atas teks untuk ekstrak & salin otomatis (Esc batal)";
        cr.set_operator(cairo::Operator::Over);
        cr.select_font_face("Ubuntu", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(12.5);
        if let Ok(ext) = cr.text_extents(banner) {
            let pad_x = 18.0;
            let bw = ext.width() + pad_x * 2.0;
            let bh = 34.0;
            let bx = (w - bw) * 0.5;
            let by = 52.0;
            let r = bh * 0.5;
            let (br, bg, bb) = pal.bg_rgb();
            cr.new_path();
            cr.arc(bx + bw - r, by + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
            cr.arc(
                bx + bw - r,
                by + bh - r,
                r,
                0.0,
                std::f64::consts::FRAC_PI_2,
            );
            cr.arc(
                bx + r,
                by + bh - r,
                r,
                std::f64::consts::FRAC_PI_2,
                std::f64::consts::PI,
            );
            cr.arc(
                bx + r,
                by + r,
                r,
                std::f64::consts::PI,
                1.5 * std::f64::consts::PI,
            );
            cr.close_path();
            cr.set_source_rgba(br, bg, bb, 0.94);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(ar, ag, ab, 0.65);
            cr.set_line_width(1.2);
            let _ = cr.stroke();
            cr.set_source_rgba(ar, ag, ab, 1.0);
            cr.move_to(bx + pad_x, by + bh * 0.5 + 4.2);
            let _ = cr.show_text(banner);
        }
        cr.set_operator(cairo::Operator::Source);
    }

    if scope == CaptureScope::Fullscreen {
        cr.set_operator(cairo::Operator::Over);
        cr.set_source_rgba(ar, ag, ab, 0.92);
        cr.set_line_width(3.0);
        cr.rectangle(1.5, 1.5, (w - 3.0).max(1.0), (h - 3.0).max(1.0));
        let _ = cr.stroke();
        return;
    }

    let Some(reg) = selection.filter(|r| r.w > 4 && r.h > 4) else {
        return;
    };

    let rx = reg.x as f64;
    let ry = reg.y as f64;
    let rw = reg.w as f64;
    let rh = reg.h as f64;

    // Lubangi area seleksi agar layar beku / live terlihat jernih 100%
    cr.set_operator(cairo::Operator::Clear);
    cr.rectangle(rx, ry, rw, rh);
    let _ = cr.fill();

    // Bingkai seleksi tipis + pegangan sudut khas Serpantinum
    cr.set_operator(cairo::Operator::Over);
    cr.set_source_rgba(ar, ag, ab, 0.95);
    cr.set_line_width(2.0);
    cr.rectangle(rx + 0.5, ry + 0.5, (rw - 1.0).max(1.0), (rh - 1.0).max(1.0));
    let _ = cr.stroke();

    // 4 titik sudut agar mudah terlihat bahwa kotak bisa di-resize
    let handle_r = 4.5;
    for (cx, cy) in [(rx, ry), (rx + rw, ry), (rx, ry + rh), (rx + rw, ry + rh)] {
        cr.arc(cx, cy, handle_r, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
    }

    // Pill label dimensi live (W × H)
    let dim_text = format!("{} × {}", reg.w, reg.h);
    cr.select_font_face(
        "sans-serif",
        cairo::FontSlant::Normal,
        cairo::FontWeight::Bold,
    );
    cr.set_font_size(11.5);
    if let Ok(ext) = cr.text_extents(&dim_text) {
        let pad_x = 9.0;
        let pad_y = 5.0;
        let bw = ext.width() + pad_x * 2.0;
        let bh = ext.height() + pad_y * 2.0;
        let bx = rx.clamp(8.0, (w - bw - 8.0).max(8.0));
        let by = if ry > bh + 12.0 {
            ry - bh - 8.0
        } else {
            ry + 8.0
        };

        let (br, bg, bb) = pal.bg_rgb();
        cr.set_source_rgba(br, bg, bb, 0.92);
        cr.rectangle(bx, by, bw, bh);
        let _ = cr.fill();

        cr.set_source_rgba(ar, ag, ab, 1.0);
        cr.move_to(bx + pad_x, by + bh - pad_y - 1.0);
        let _ = cr.show_text(&dim_text);
    }
}

fn parse_hex(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.53, 0.75, 0.82);
    }
    let byte = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(180) as f64 / 255.0;
    (byte(0), byte(2), byte(4))
}
