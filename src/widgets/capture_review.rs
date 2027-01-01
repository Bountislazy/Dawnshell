use crate::capture;
use crate::motion;
use crate::theme;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{
    gdk, gio, glib, Align, Application, ApplicationWindow, Box, Button, CenterBox, ContentFit,
    DrawingArea, EventControllerKey, FileDialog, GestureClick, GestureDrag, Image, Label,
    MediaFile, Orientation, Picture, ScrolledWindow, TextView, Video, WrapMode,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// Modal Review pasca-tangkap (Screenshot / Rekam Layar / OCR / Scan QR):
/// - Screenshot: preview gambar + Salin Gambar, Simpan Sebagai, Anotasi (`satty` atau Cairo brush bawaan), OCR, Scan QR, Hapus
/// - Rekam Layar: pemutar preview video + Salin Video, Simpan Sebagai, Buka Folder, Hapus
/// - OCR / Scan QR: langsung menampilkan teks hasil ekstrak di kotak teks editable + Salin / Simpan `.txt`
/// - Error: tampil jelas di layar apabila sebuah backend belum terpasang (0 dependency daemon notifikasi).
#[derive(Clone)]
pub struct ReviewModal {
    window: ApplicationWindow,
    title_icon: Image,
    title_lbl: Label,
    meta_badge: Label,
    body_box: Box,
    status_lbl: Label,
    actions_box: Box,
    active_media: Rc<RefCell<Option<MediaFile>>>,
    temp_cleanup: Rc<RefCell<Option<PathBuf>>>,
    on_recapture: Rc<dyn Fn()>,
}

impl ReviewModal {
    pub fn new<F>(app: &Application, on_recapture: F) -> Self
    where
        F: Fn() + 'static,
    {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(true)
            .css_classes(["review-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-review");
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
            .halign(Align::Fill)
            .valign(Align::Fill)
            .css_classes(["cc-scrim"])
            .build();

        let card = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .width_request(760)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["review-card"])
            .build();

        // Header
        let header = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .valign(Align::Center)
            .css_classes(["popup-header"])
            .build();

        let title_icon = Image::builder()
            .icon_name("camera-photo-symbolic")
            .pixel_size(18)
            .css_classes(["review-title-icon"])
            .build();

        let title_lbl = Label::builder()
            .label("Review Hasil")
            .halign(Align::Start)
            .hexpand(true)
            .css_classes(["cc-header-title"])
            .build();

        let meta_badge = Label::builder()
            .label("")
            .visible(false)
            .css_classes(["settings-badge"])
            .build();

        let close_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("window-close-symbolic")
                    .pixel_size(15)
                    .build(),
            )
            .can_focus(false)
            .tooltip_text("Tutup (Esc)")
            .css_classes(["popup-icon-btn"])
            .build();

        header.append(&title_icon);
        header.append(&title_lbl);
        header.append(&meta_badge);
        header.append(&close_btn);

        let body_box = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .build();

        let status_lbl = Label::builder()
            .label("")
            .halign(Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .visible(false)
            .css_classes(["review-status"])
            .build();

        let actions_box = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .halign(Align::End)
            .valign(Align::Center)
            .css_classes(["review-actions"])
            .build();

        card.append(&header);
        card.append(&body_box);
        card.append(&status_lbl);
        card.append(&actions_box);
        scrim.set_center_widget(Some(&card));

        if motion::reduced_motion() {
            window.add_css_class("reduced-motion");
        }
        window.set_child(Some(&scrim));

        let modal = Self {
            window: window.clone(),
            title_icon,
            title_lbl,
            meta_badge,
            body_box,
            status_lbl,
            actions_box,
            active_media: Rc::new(RefCell::new(None)),
            temp_cleanup: Rc::new(RefCell::new(None)),
            on_recapture: Rc::new(on_recapture),
        };

        let key_ctrl = EventControllerKey::new();
        let m_esc = modal.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                m_esc.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key_ctrl);

        let click_scrim = GestureClick::builder().button(1).build();
        let m_scrim = modal.clone();
        let card_ref = card;
        click_scrim.connect_pressed(move |_, _, x, y| {
            let inside = card_ref
                .compute_bounds(&m_scrim.window)
                .is_some_and(|b| b.contains_point(&gtk::graphene::Point::new(x as f32, y as f32)));
            if !inside {
                m_scrim.close();
            }
        });
        scrim.add_controller(click_scrim);

        let m_close = modal.clone();
        close_btn.connect_clicked(move |_| m_close.close());

        modal
    }

    pub fn close(&self) {
        self.release_resources();
        self.window.set_visible(false);
    }

    /// Tampilkan review hasil screenshot (`auto_copied` menandakan gambar sudah otomatis masuk clipboard).
    pub fn show_screenshot(&self, path: PathBuf, auto_copied: bool) {
        self.reset_content();

        self.title_icon.set_icon_name(Some("camera-photo-symbolic"));
        self.title_lbl.set_label("Hasil Screenshot");

        let size_text = capture::format_file_size(&path);
        let dims = gtk::gdk_pixbuf::Pixbuf::file_info(&path)
            .map(|(_, w, h)| format!("{w} × {h}"))
            .unwrap_or_default();
        let meta = match (dims.is_empty(), size_text.is_empty()) {
            (false, false) => format!("{dims}  •  {size_text}"),
            (false, true) => dims,
            (true, false) => size_text,
            (true, true) => String::new(),
        };
        self.set_meta(&meta);

        let frame = Box::builder()
            .orientation(Orientation::Vertical)
            .halign(Align::Fill)
            .valign(Align::Center)
            .height_request(360)
            .css_classes(["review-media-frame"])
            .build();

        let pic = Picture::builder()
            .content_fit(ContentFit::Contain)
            .can_shrink(true)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .build();
        pic.set_filename(Some(&path));
        frame.append(&pic);
        self.body_box.append(&frame);

        if auto_copied {
            self.set_status(
                &format!("✓ Disimpan & disalin ke clipboard: {}", path.display()),
                true,
            );
        } else {
            self.set_status(&format!("✓ Otomatis disimpan: {}", path.display()), true);
        }

        let copy_btn = make_action_btn("edit-copy-symbolic", "Salin Gambar", "review-btn-primary");
        let save_as_btn = make_action_btn(
            "document-save-as-symbolic",
            "Simpan Sebagai...",
            "review-btn",
        );
        let folder_btn = make_action_btn("folder-open-symbolic", "Buka Folder", "review-btn");
        let annotate_btn = make_action_btn("document-edit-symbolic", "Anotasi", "review-btn");
        let ocr_btn = make_action_btn(
            "accessories-character-map-symbolic",
            "OCR Teks",
            "review-btn",
        );
        let qr_btn = make_action_btn("view-grid-symbolic", "Scan QR", "review-btn");
        let delete_btn = make_action_btn("user-trash-symbolic", "Hapus", "review-btn-danger");
        let retake_btn = make_action_btn("view-refresh-symbolic", "Ulangi", "review-btn");

        // 1. Salin Gambar ke clipboard (`wl-copy --type image/png`)
        {
            let m = self.clone();
            let p = path.clone();
            copy_btn.connect_clicked(move |btn| {
                btn.set_sensitive(false);
                let b = btn.clone();
                let m2 = m.clone();
                let p2 = p.clone();
                run_bg(
                    move || capture::copy_image_file(&p2),
                    move |res| {
                        b.set_sensitive(true);
                        match res {
                            Ok(()) => {
                                m2.set_status("✓ Gambar disalin ke clipboard (wl-copy)", true)
                            }
                            Err(err) => m2.set_status(&err, false),
                        }
                    },
                );
            });
        }

        // 2. Simpan Sebagai...
        {
            let m = self.clone();
            let p = path.clone();
            save_as_btn.connect_clicked(move |_| {
                let dialog = FileDialog::builder()
                    .title("Simpan Screenshot Sebagai")
                    .initial_name(
                        p.file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "Screenshot.png".to_string()),
                    )
                    .build();
                dialog
                    .set_initial_folder(Some(&gio::File::for_path(capture::screenshots_folder())));
                let m2 = m.clone();
                let src = p.clone();
                // Parent layer-shell exclusive membuat FileDialog portal
                // mengekspor parent handle tidak valid -> Wayland protocol
                // error & shell disconnect. Lepas keyboard, tanpa parent.
                m.window.set_keyboard_mode(KeyboardMode::None);
                dialog.save(None::<&gtk::Window>, gio::Cancellable::NONE, move |res| {
                    m2.window.set_keyboard_mode(KeyboardMode::Exclusive);
                    if let Ok(file) = res {
                        if let Some(dst) = file.path() {
                            match fs::copy(&src, &dst) {
                                Ok(_) => m2.set_status(
                                    &format!("✓ Disimpan salinan: {}", dst.display()),
                                    true,
                                ),
                                Err(err) => {
                                    m2.set_status(&format!("Gagal menyimpan: {err}"), false)
                                }
                            }
                        }
                    }
                });
            });
        }

        folder_btn.connect_clicked(move |_| {
            let _ = Command::new("xdg-open")
                .arg(capture::screenshots_folder())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        });

        // 3. Anotasi: gunakan `satty` bila terpasang, atau editor coretan Cairo bawaan!
        {
            let m = self.clone();
            let p = path.clone();
            annotate_btn.connect_clicked(move |_| {
                if capture::has_bin("satty") {
                    m.window.set_visible(false);
                    let m2 = m.clone();
                    let p2 = p.clone();
                    run_bg(
                        move || capture::annotate_image_file(&p2),
                        move |res| match res {
                            Ok(saved) => m2.show_screenshot(saved, true),
                            Err(err) => {
                                m2.window.present();
                                m2.set_status(&err, false);
                            }
                        },
                    );
                } else {
                    m.show_builtin_annotator(p.clone());
                }
            });
        }

        // 4. OCR langsung dari gambar ini
        {
            let m = self.clone();
            let p = path.clone();
            ocr_btn.connect_clicked(move |btn| {
                btn.set_sensitive(false);
                m.set_status("Membaca teks dari gambar (OCR)...", false);
                let b = btn.clone();
                let m2 = m.clone();
                let p_work = p.clone();
                let p_show = p.clone();
                run_bg(
                    move || capture::ocr_image_file(&p_work),
                    move |res| {
                        b.set_sensitive(true);
                        match res {
                            Ok((text, copied)) => {
                                m2.show_text(false, text, Some(p_show.clone()), copied, false);
                            }
                            Err(err) => m2.set_status(&err, false),
                        }
                    },
                );
            });
        }

        // 5. Scan QR langsung dari gambar ini
        {
            let m = self.clone();
            let p = path.clone();
            qr_btn.connect_clicked(move |btn| {
                btn.set_sensitive(false);
                m.set_status("Memindai QR code...", false);
                let b = btn.clone();
                let m2 = m.clone();
                let p_work = p.clone();
                let p_show = p.clone();
                run_bg(
                    move || capture::qr_image_file(&p_work),
                    move |res| {
                        b.set_sensitive(true);
                        match res {
                            Ok((text, copied)) => {
                                m2.show_text(true, text, Some(p_show.clone()), copied, false);
                            }
                            Err(err) => m2.set_status(&err, false),
                        }
                    },
                );
            });
        }

        // 6. Hapus hasil screenshot bila tidak diinginkan
        {
            let m = self.clone();
            let p = path;
            delete_btn.connect_clicked(move |_| {
                let _ = fs::remove_file(&p);
                m.close();
            });
        }

        // 7. Ulangi screenshot
        {
            let m = self.clone();
            retake_btn.connect_clicked(move |_| {
                m.close();
                (m.on_recapture)();
            });
        }

        self.actions_box.append(&delete_btn);
        self.actions_box.append(&retake_btn);
        self.actions_box.append(&folder_btn);
        self.actions_box.append(&ocr_btn);
        self.actions_box.append(&qr_btn);
        self.actions_box.append(&annotate_btn);
        self.actions_box.append(&save_as_btn);
        self.actions_box.append(&copy_btn);
        self.window.present();
    }

    /// Editor anotasi Cairo bawaan (berjalan native bahkan tanpa `satty`):
    /// coret bebas pada preview screenshot lalu simpan ke `~/Pictures/Screenshots/`.
    fn show_builtin_annotator(&self, path: PathBuf) {
        let Ok(pixbuf) = gtk::gdk_pixbuf::Pixbuf::from_file(&path) else {
            self.set_status("Gagal membuka gambar untuk anotasi", false);
            return;
        };

        self.reset_content();
        self.title_icon
            .set_icon_name(Some("document-edit-symbolic"));
        self.title_lbl.set_label("Anotasi Cepat");
        self.set_meta("Seret di atas gambar untuk mencoret");

        let img_w = pixbuf.width() as f64;
        let img_h = pixbuf.height() as f64;
        type StrokeList = Rc<RefCell<Vec<Vec<(f64, f64)>>>>;
        let strokes: StrokeList = Rc::new(RefCell::new(Vec::new()));
        let active_stroke: Rc<RefCell<Vec<(f64, f64)>>> = Rc::new(RefCell::new(Vec::new()));

        let frame = Box::builder()
            .orientation(Orientation::Vertical)
            .halign(Align::Fill)
            .valign(Align::Center)
            .height_request(380)
            .css_classes(["review-media-frame"])
            .build();

        let area = DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .build();
        area.set_cursor(gdk::Cursor::from_name("crosshair", None).as_ref());

        let pb_draw = pixbuf.clone();
        let strokes_draw = strokes.clone();
        let active_draw = active_stroke.clone();
        area.set_draw_func(move |_, cr, w, h| {
            let (ox, oy, scale) = fit_transform(w as f64, h as f64, img_w, img_h);
            cr.save().ok();
            cr.translate(ox, oy);
            cr.scale(scale, scale);
            cr.set_source_pixbuf(&pb_draw, 0.0, 0.0);
            let _ = cr.paint();

            let pal = theme::current_palette();
            let (r, g, b) = parse_hex_color(pal.red);
            cr.set_source_rgb(r, g, b);
            cr.set_line_width((4.0 / scale).max(2.0));
            cr.set_line_cap(cairo::LineCap::Round);
            cr.set_line_join(cairo::LineJoin::Round);

            for st in strokes_draw.borrow().iter() {
                draw_cairo_stroke(cr, st);
            }
            draw_cairo_stroke(cr, &active_draw.borrow());
            cr.restore().ok();
        });

        let drag = GestureDrag::builder().button(1).build();
        let a_begin = area.clone();
        let cur_begin = active_stroke.clone();
        drag.connect_drag_begin(move |_, x, y| {
            let (ox, oy, scale) = fit_transform(
                a_begin.width() as f64,
                a_begin.height() as f64,
                img_w,
                img_h,
            );
            let ix = ((x - ox) / scale).clamp(0.0, img_w);
            let iy = ((y - oy) / scale).clamp(0.0, img_h);
            let mut cur = cur_begin.borrow_mut();
            cur.clear();
            cur.push((ix, iy));
            a_begin.queue_draw();
        });

        let a_upd = area.clone();
        let cur_upd = active_stroke.clone();
        drag.connect_drag_update(move |gesture, dx, dy| {
            let Some((sx, sy)) = gesture.start_point() else {
                return;
            };
            let (ox, oy, scale) =
                fit_transform(a_upd.width() as f64, a_upd.height() as f64, img_w, img_h);
            let ix = ((sx + dx - ox) / scale).clamp(0.0, img_w);
            let iy = ((sy + dy - oy) / scale).clamp(0.0, img_h);
            cur_upd.borrow_mut().push((ix, iy));
            a_upd.queue_draw();
        });

        let a_end = area.clone();
        let cur_end = active_stroke.clone();
        let all_end = strokes.clone();
        drag.connect_drag_end(move |_, _, _| {
            let done = std::mem::take(&mut *cur_end.borrow_mut());
            if !done.is_empty() {
                all_end.borrow_mut().push(done);
            }
            a_end.queue_draw();
        });
        area.add_controller(drag);

        frame.append(&area);
        self.body_box.append(&frame);
        self.set_status("Seret mouse untuk memberi tanda pada screenshot", false);

        let cancel_btn = make_action_btn("window-close-symbolic", "Batal", "review-btn");
        let undo_btn = make_action_btn("edit-undo-symbolic", "Urungkan", "review-btn");
        let save_btn = make_action_btn(
            "document-save-symbolic",
            "Simpan Coretan",
            "review-btn-primary",
        );

        {
            let m = self.clone();
            let p = path.clone();
            cancel_btn.connect_clicked(move |_| m.show_screenshot(p.clone(), false));
        }
        {
            let s = strokes.clone();
            let a = area;
            undo_btn.connect_clicked(move |_| {
                s.borrow_mut().pop();
                a.queue_draw();
            });
        }
        {
            let m = self.clone();
            let p = path;
            let s = strokes;
            let pb_save = pixbuf;
            save_btn.connect_clicked(move |_| {
                let iw = pb_save.width();
                let ih = pb_save.height();
                if let Ok(mut surf) = cairo::ImageSurface::create(cairo::Format::ARgb32, iw, ih) {
                    if let Ok(cr) = cairo::Context::new(&surf) {
                        cr.set_source_pixbuf(&pb_save, 0.0, 0.0);
                        let _ = cr.paint();
                        let pal = theme::current_palette();
                        let (r, g, b) = parse_hex_color(pal.red);
                        cr.set_source_rgb(r, g, b);
                        cr.set_line_width(4.0);
                        cr.set_line_cap(cairo::LineCap::Round);
                        cr.set_line_join(cairo::LineJoin::Round);
                        for st in s.borrow().iter() {
                            draw_cairo_stroke(&cr, st);
                        }
                    }
                    if let Some(out_pb) = argb32_surface_to_pixbuf(&mut surf) {
                        let _ = out_pb.savev(&p, "png", &[]);
                    }
                }
                let p_copy = p.clone();
                let m2 = m.clone();
                let p_show = p.clone();
                run_bg(
                    move || capture::copy_image_file(&p_copy).is_ok(),
                    move |copied| m2.show_screenshot(p_show, copied),
                );
            });
        }

        self.actions_box.append(&cancel_btn);
        self.actions_box.append(&undo_btn);
        self.actions_box.append(&save_btn);
        self.window.present();
    }

    /// Tampilkan review hasil rekam layar lengkap dengan player preview + menu salin/simpan/hapus.
    pub fn show_recording(&self, path: PathBuf) {
        self.reset_content();

        self.title_icon.set_icon_name(Some("media-record-symbolic"));
        self.title_lbl.set_label("Hasil Rekam Layar");

        let fname = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Recording.mp4".to_string());
        let size = capture::format_file_size(&path);
        self.set_meta(&if size.is_empty() {
            fname
        } else {
            format!("{fname}  •  {size}")
        });

        let frame = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .halign(Align::Fill)
            .valign(Align::Center)
            .css_classes(["review-media-frame"])
            .build();

        let mf = MediaFile::for_filename(&path);
        mf.set_loop(true);
        mf.set_muted(false);
        mf.set_playing(true);

        // GtkVideo: player sungguhan dengan kontrol bawaan, bukan
        // Picture paintable yang bisa tampil kosong.
        let pic = Video::builder()
            .media_stream(&mf)
            .autoplay(true)
            .loop_(true)
            .hexpand(true)
            .vexpand(true)
            .height_request(330)
            .width_request(560)
            .build();

        let controls = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .halign(Align::Center)
            .margin_bottom(6)
            .build();

        let play_icon = Image::builder()
            .icon_name("media-playback-pause-symbolic")
            .pixel_size(14)
            .build();
        let play_lbl = Label::new(Some("Jeda"));
        let play_inner = Box::new(Orientation::Horizontal, 5);
        play_inner.append(&play_icon);
        play_inner.append(&play_lbl);
        let play_btn = Button::builder()
            .child(&play_inner)
            .can_focus(false)
            .css_classes(["review-mini-btn"])
            .build();

        let mute_icon = Image::builder()
            .icon_name("audio-volume-high-symbolic")
            .pixel_size(14)
            .build();
        let mute_btn = Button::builder()
            .child(&mute_icon)
            .can_focus(false)
            .tooltip_text("Bisukan Preview")
            .css_classes(["review-mini-btn"])
            .build();

        {
            let mf_p = mf.clone();
            let ic = play_icon;
            let lb = play_lbl;
            play_btn.connect_clicked(move |_| {
                let next = !mf_p.is_playing();
                mf_p.set_playing(next);
                ic.set_icon_name(Some(if next {
                    "media-playback-pause-symbolic"
                } else {
                    "media-playback-start-symbolic"
                }));
                lb.set_label(if next { "Jeda" } else { "Putar" });
            });
        }
        {
            let mf_m = mf.clone();
            let ic = mute_icon;
            mute_btn.connect_clicked(move |_| {
                let next = !mf_m.is_muted();
                mf_m.set_muted(next);
                ic.set_icon_name(Some(if next {
                    "audio-volume-muted-symbolic"
                } else {
                    "audio-volume-high-symbolic"
                }));
            });
        }

        controls.append(&play_btn);
        controls.append(&mute_btn);
        frame.append(&pic);
        frame.append(&controls);
        self.body_box.append(&frame);

        *self.active_media.borrow_mut() = Some(mf);
        self.set_status(&format!("✓ Otomatis disimpan: {}", path.display()), true);

        let copy_btn = make_action_btn("edit-copy-symbolic", "Salin Video", "review-btn-primary");
        let save_as_btn = make_action_btn(
            "document-save-as-symbolic",
            "Simpan Sebagai...",
            "review-btn",
        );
        let folder_btn = make_action_btn("folder-open-symbolic", "Buka Folder", "review-btn");
        let delete_btn = make_action_btn("user-trash-symbolic", "Hapus", "review-btn-danger");
        let retake_btn = make_action_btn("view-refresh-symbolic", "Rekam Ulang", "review-btn");

        {
            let m = self.clone();
            let p = path.clone();
            copy_btn.connect_clicked(move |btn| {
                btn.set_sensitive(false);
                let b = btn.clone();
                let m2 = m.clone();
                let p2 = p.clone();
                run_bg(
                    move || capture::copy_file_uri(&p2),
                    move |res| {
                        b.set_sensitive(true);
                        match res {
                            Ok(()) => m2.set_status(
                                "✓ File video disalin ke clipboard (Ctrl+V untuk paste)",
                                true,
                            ),
                            Err(err) => m2.set_status(&err, false),
                        }
                    },
                );
            });
        }

        {
            let m = self.clone();
            let p = path.clone();
            save_as_btn.connect_clicked(move |_| {
                let dialog = FileDialog::builder()
                    .title("Simpan Rekaman Layar Sebagai")
                    .initial_name(
                        p.file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "Recording.mp4".to_string()),
                    )
                    .build();
                dialog.set_initial_folder(Some(&gio::File::for_path(capture::recordings_folder())));
                let m2 = m.clone();
                let src = p.clone();
                // Parent layer-shell exclusive membuat FileDialog portal
                // mengekspor parent handle tidak valid -> Wayland protocol
                // error & shell disconnect. Lepas keyboard, tanpa parent.
                m.window.set_keyboard_mode(KeyboardMode::None);
                dialog.save(None::<&gtk::Window>, gio::Cancellable::NONE, move |res| {
                    m2.window.set_keyboard_mode(KeyboardMode::Exclusive);
                    if let Ok(file) = res {
                        if let Some(dst) = file.path() {
                            match fs::copy(&src, &dst) {
                                Ok(_) => m2.set_status(
                                    &format!("✓ Disimpan salinan: {}", dst.display()),
                                    true,
                                ),
                                Err(err) => {
                                    m2.set_status(&format!("Gagal menyimpan: {err}"), false)
                                }
                            }
                        }
                    }
                });
            });
        }

        folder_btn.connect_clicked(move |_| {
            let _ = Command::new("xdg-open")
                .arg(capture::recordings_folder())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        });

        {
            let m = self.clone();
            let p = path;
            delete_btn.connect_clicked(move |_| {
                let _ = fs::remove_file(&p);
                m.close();
            });
        }

        {
            let m = self.clone();
            retake_btn.connect_clicked(move |_| {
                m.close();
                (m.on_recapture)();
            });
        }

        self.actions_box.append(&delete_btn);
        self.actions_box.append(&retake_btn);
        self.actions_box.append(&folder_btn);
        self.actions_box.append(&save_as_btn);
        self.actions_box.append(&copy_btn);
        self.window.present();
    }

    /// Tampilkan teks hasil OCR atau QR Scan langsung di modal review agar mudah dicek/disalin/disimpan.
    pub fn show_text(
        &self,
        is_qr: bool,
        text: String,
        source_image: Option<PathBuf>,
        auto_copied: bool,
        cleanup_source: bool,
    ) {
        self.reset_content();
        if cleanup_source {
            *self.temp_cleanup.borrow_mut() = source_image.clone();
        }

        if is_qr {
            self.title_icon.set_icon_name(Some("view-grid-symbolic"));
            self.title_lbl.set_label("Hasil Scan QR Code");
        } else {
            self.title_icon
                .set_icon_name(Some("accessories-character-map-symbolic"));
            self.title_lbl.set_label("Hasil OCR Teks");
        }

        let chars = text.chars().count();
        let lines = text.lines().count().max(1);
        self.set_meta(&format!("{chars} karakter  •  {lines} baris"));

        let row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .build();

        if let Some(ref img_path) = source_image {
            if img_path.is_file() {
                let thumb_box = Box::builder()
                    .width_request(180)
                    .height_request(220)
                    .css_classes(["review-media-frame"])
                    .build();
                let thumb = Picture::builder()
                    .content_fit(ContentFit::Contain)
                    .can_shrink(true)
                    .hexpand(true)
                    .vexpand(true)
                    .build();
                thumb.set_filename(Some(img_path));
                thumb_box.append(&thumb);
                row.append(&thumb_box);
            }
        }

        let text_view = TextView::builder()
            .editable(true)
            .cursor_visible(true)
            .wrap_mode(WrapMode::WordChar)
            .left_margin(12)
            .right_margin(12)
            .top_margin(10)
            .bottom_margin(10)
            .css_classes(["review-text-view"])
            .build();
        text_view.buffer().set_text(&text);

        let scroller = ScrolledWindow::builder()
            .child(&text_view)
            .hexpand(true)
            .vexpand(true)
            .min_content_height(220)
            .max_content_height(360)
            .css_classes(["review-text-scroll"])
            .build();
        row.append(&scroller);
        self.body_box.append(&row);

        if auto_copied {
            self.set_status(
                "✓ Teks otomatis disalin ke clipboard (bisa langsung diedit di atas)",
                true,
            );
        } else {
            self.set_status(
                "Teks terdeteksi — klik Salin Teks untuk menyalin ke clipboard",
                false,
            );
        }

        let copy_btn = make_action_btn("edit-copy-symbolic", "Salin Teks", "review-btn-primary");
        let save_btn = make_action_btn("document-save-symbolic", "Simpan (.txt)", "review-btn");
        let retake_btn = make_action_btn("view-refresh-symbolic", "Scan Ulang", "review-btn");

        {
            let m = self.clone();
            let tv = text_view.clone();
            copy_btn.connect_clicked(move |btn| {
                let buf = tv.buffer();
                let current = buf
                    .text(&buf.start_iter(), &buf.end_iter(), false)
                    .to_string();
                btn.set_sensitive(false);
                let b = btn.clone();
                let m2 = m.clone();
                run_bg(
                    move || capture::copy_text(&current),
                    move |res| {
                        b.set_sensitive(true);
                        match res {
                            Ok(()) => m2.set_status("✓ Teks disalin ke clipboard", true),
                            Err(err) => m2.set_status(&err, false),
                        }
                    },
                );
            });
        }

        {
            let m = self.clone();
            let tv = text_view;
            let prefix = if is_qr { "QR" } else { "OCR" };
            save_btn.connect_clicked(move |btn| {
                let buf = tv.buffer();
                let current = buf
                    .text(&buf.start_iter(), &buf.end_iter(), false)
                    .to_string();
                btn.set_sensitive(false);
                let b = btn.clone();
                let m2 = m.clone();
                run_bg(
                    move || capture::save_text_file(&current, prefix),
                    move |res| {
                        b.set_sensitive(true);
                        match res {
                            Ok(path) => {
                                m2.set_status(&format!("✓ Disimpan: {}", path.display()), true)
                            }
                            Err(err) => m2.set_status(&err, false),
                        }
                    },
                );
            });
        }

        {
            let m = self.clone();
            retake_btn.connect_clicked(move |_| {
                m.close();
                (m.on_recapture)();
            });
        }

        self.actions_box.append(&retake_btn);

        let trimmed = text.trim().to_string();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            let open_btn = make_action_btn("web-browser-symbolic", "Buka Link", "review-btn");
            open_btn.connect_clicked(move |_| {
                let _ = Command::new("xdg-open")
                    .arg(&trimmed)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
            });
            self.actions_box.append(&open_btn);
        }

        self.actions_box.append(&save_btn);
        self.actions_box.append(&copy_btn);
        self.window.present();
    }

    /// Tampilkan pesan error langsung di layar (agar tetap jelas meski tanpa daemon notifikasi).
    pub fn show_error(&self, title: &str, detail: &str) {
        self.reset_content();
        self.title_icon
            .set_icon_name(Some("dialog-warning-symbolic"));
        self.title_lbl.set_label(title);

        let err_lbl = Label::builder()
            .label(detail)
            .wrap(true)
            .halign(Align::Start)
            .css_classes(["popup-status"])
            .build();
        let box_msg = Box::builder()
            .orientation(Orientation::Vertical)
            .css_classes(["review-media-frame"])
            .build();
        box_msg.append(&err_lbl);
        self.body_box.append(&box_msg);

        let retry_btn = make_action_btn("view-refresh-symbolic", "Coba Lagi", "review-btn");
        let close_btn = make_action_btn("window-close-symbolic", "Tutup", "review-btn-primary");
        {
            let m = self.clone();
            retry_btn.connect_clicked(move |_| {
                m.close();
                (m.on_recapture)();
            });
        }
        {
            let m = self.clone();
            close_btn.connect_clicked(move |_| m.close());
        }
        self.actions_box.append(&retry_btn);
        self.actions_box.append(&close_btn);
        self.window.present();
    }

    fn reset_content(&self) {
        self.release_resources();
        while let Some(c) = self.body_box.first_child() {
            self.body_box.remove(&c);
        }
        while let Some(c) = self.actions_box.first_child() {
            self.actions_box.remove(&c);
        }
        self.status_lbl.set_visible(false);
        self.meta_badge.set_visible(false);
    }

    fn release_resources(&self) {
        if let Some(mf) = self.active_media.borrow_mut().take() {
            mf.set_playing(false);
            mf.clear();
        }
        if let Some(tmp) = self.temp_cleanup.borrow_mut().take() {
            let _ = fs::remove_file(tmp);
        }
    }

    fn set_meta(&self, text: &str) {
        if text.is_empty() {
            self.meta_badge.set_visible(false);
        } else {
            self.meta_badge.set_label(text);
            self.meta_badge.set_visible(true);
        }
    }

    fn set_status(&self, msg: &str, ok: bool) {
        self.status_lbl.set_label(msg);
        motion::set_class(&self.status_lbl, "ok", ok);
        self.status_lbl.set_visible(!msg.is_empty());
    }
}

fn fit_transform(view_w: f64, view_h: f64, img_w: f64, img_h: f64) -> (f64, f64, f64) {
    let scale = (view_w / img_w.max(1.0))
        .min(view_h / img_h.max(1.0))
        .max(0.05);
    let ox = (view_w - img_w * scale) * 0.5;
    let oy = (view_h - img_h * scale) * 0.5;
    (ox, oy, scale)
}

fn argb32_surface_to_pixbuf(surf: &mut cairo::ImageSurface) -> Option<gtk::gdk_pixbuf::Pixbuf> {
    let w = surf.width();
    let h = surf.height();
    if w <= 0 || h <= 0 {
        return None;
    }
    let stride = surf.stride() as usize;
    let data = surf.data().ok()?;
    let uw = w as usize;
    let uh = h as usize;
    let mut rgba = vec![0u8; uw * uh * 4];
    for y in 0..uh {
        let src = &data[y * stride..y * stride + uw * 4];
        let dst = &mut rgba[y * uw * 4..(y + 1) * uw * 4];
        for (px_s, px_d) in src
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst.as_chunks_mut::<4>().0.iter_mut())
        {
            let [b, g, r, a] = *px_s;
            if a == 0 {
                px_d.fill(0);
            } else if a == 255 {
                px_d[0] = r;
                px_d[1] = g;
                px_d[2] = b;
                px_d[3] = 255;
            } else {
                let unmul = |c: u8| ((c as u16 * 255 + (a as u16 / 2)) / a as u16).min(255) as u8;
                px_d[0] = unmul(r);
                px_d[1] = unmul(g);
                px_d[2] = unmul(b);
                px_d[3] = a;
            }
        }
    }
    drop(data);
    Some(gtk::gdk_pixbuf::Pixbuf::from_bytes(
        &glib::Bytes::from_owned(rgba),
        gtk::gdk_pixbuf::Colorspace::Rgb,
        true,
        8,
        w,
        h,
        w * 4,
    ))
}

fn draw_cairo_stroke(cr: &cairo::Context, pts: &[(f64, f64)]) {
    let Some((first, rest)) = pts.split_first() else {
        return;
    };
    cr.new_path();
    cr.move_to(first.0, first.1);
    if rest.is_empty() {
        cr.line_to(first.0 + 0.1, first.1 + 0.1);
    } else {
        for p in rest {
            cr.line_to(p.0, p.1);
        }
    }
    let _ = cr.stroke();
}

fn parse_hex_color(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.75, 0.38, 0.42);
    }
    let byte = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(180) as f64 / 255.0;
    (byte(0), byte(2), byte(4))
}

fn make_action_btn(icon_name: &str, label: &str, css_class: &str) -> Button {
    let inner = Box::new(Orientation::Horizontal, 6);
    inner.set_halign(Align::Center);
    inner.append(&Image::builder().icon_name(icon_name).pixel_size(14).build());
    inner.append(&Label::new(Some(label)));

    Button::builder()
        .child(&inner)
        .can_focus(false)
        .css_classes([css_class])
        .build()
}

/// Jalankan tugas berat di `std::thread` lalu panggil `on_done` sekali di thread GTK4 (0 timer saat idle).
pub fn run_bg<T, F, C>(work: F, on_done: C)
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
    C: FnOnce(T) + 'static,
{
    let (tx, rx) = mpsc::channel::<T>();
    thread::spawn(move || {
        let _ = tx.send(work());
    });

    let rx_slot = Rc::new(RefCell::new(Some(rx)));
    let mut cb = Some(on_done);
    glib::timeout_add_local(Duration::from_millis(30), move || {
        let done = rx_slot.borrow().as_ref().and_then(|r| r.try_recv().ok());
        if let Some(res) = done {
            *rx_slot.borrow_mut() = None;
            if let Some(f) = cb.take() {
                f(res);
            }
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}
