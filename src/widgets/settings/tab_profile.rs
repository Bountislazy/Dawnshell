use super::row::{
    build_row, make_action_button, make_tab_page, section_heading, tab_header, RowSpec,
    SettingsBlob, SettingsCtx,
};
use crate::settings::Settings;
use crate::widgets::avatar::AvatarView;
use gtk::cairo;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{
    glib, Align, Box, Button, DrawingArea, Entry, GestureDrag, Label, Orientation, Revealer,
    RevealerTransitionType, Scale, ScrolledWindow,
};
use std::cell::{Cell, RefCell};
use std::f64::consts::TAU;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

pub const ID: &str = "profile";
pub const TITLE: &str = "Profil Pengguna";
pub const ICON: &str = "avatar-default-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Atur nama tampilan dan foto profil lingkaran (crop bebas) untuk Control Center, Fullbar, & lockscreen (~/.face).",
    ));

    body.append(&section_heading("Foto & Identitas"));
    let mut card = SettingsBlob::new();

    // Hero preview foto + tombol aksi
    let hero = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(18)
        .valign(Align::Center)
        .css_classes(["sp-blob-pad"])
        .build();

    let init_avatar = ctx.state.borrow().profile_avatar.clone();
    let avatar_view = AvatarView::new(82, init_avatar.as_deref());

    let info_col = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(6)
        .hexpand(true)
        .valign(Align::Center)
        .build();
    let name_preview = Label::builder()
        .label(ctx.state.borrow().display_name())
        .halign(Align::Start)
        .xalign(0.0)
        .css_classes(["sp-tab-title"])
        .build();
    let hint_lbl = Label::builder()
        .label("Foto tersimpan di ~/.config/dawnshell/avatar.png dan disalin ke ~/.face untuk lockscreen.")
        .halign(Align::Start)
        .xalign(0.0)
        .wrap(true)
        .css_classes(["sp-row-desc"])
        .build();

    let btn_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .margin_top(4)
        .build();
    let pick_btn =
        make_action_button("document-open-symbolic", "Pilih Foto…", "sp-btn-primary");
    let files_btn =
        make_action_button("system-file-manager-symbolic", "Buka RustyFiles", "sp-btn");
    let clip_btn =
        make_action_button("edit-paste-symbolic", "Dari Clipboard", "sp-btn");
    let clear_btn = make_action_button("user-trash-symbolic", "Hapus", "sp-btn-danger");
    clear_btn.set_visible(init_avatar.is_some());
    btn_row.append(&pick_btn);
    btn_row.append(&files_btn);
    btn_row.append(&clip_btn);
    btn_row.append(&clear_btn);

    let status_lbl = Label::builder()
        .halign(Align::Start)
        .xalign(0.0)
        .wrap(true)
        .visible(false)
        .css_classes(["sp-row-desc"])
        .build();

    info_col.append(&name_preview);
    info_col.append(&hint_lbl);
    info_col.append(&btn_row);
    info_col.append(&status_lbl);

    hero.append(&avatar_view.area);
    hero.append(&info_col);
    card.add_widget(&hero);

    // Input path manual (berguna jika copy path dari RustyFiles)
    let path_wrap = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .valign(Align::Center)
        .build();
    let path_entry = Entry::builder()
        .placeholder_text("~/Pictures/foto.png")
        .width_chars(24)
        .css_classes(["sp-search-pill"])
        .build();
    let load_path_btn = Button::builder()
        .label("Muat")
        .can_focus(false)
        .css_classes(["sp-btn"])
        .build();
    path_wrap.append(&path_entry);
    path_wrap.append(&load_path_btn);

    let (r_path, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Foto & Identitas",
            icon: "folder-pictures-symbolic",
            title: "Path File Foto",
            desc: "Tempel path gambar atau salin file di RustyFiles lalu tekan \"Dari Clipboard\".",
            keywords: "profile profil foto gambar path file rustyfiles clipboard",
        },
        &path_wrap,
    );
    card.add_row(&r_path);

    // Nama tampilan
    let name_entry = Entry::builder()
        .text(ctx.state.borrow().profile_name.clone().unwrap_or_default())
        .placeholder_text(
            std::env::var("USER")
                .ok()
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| "User".to_string()),
        )
        .width_chars(22)
        .valign(Align::Center)
        .css_classes(["sp-search-pill"])
        .build();

    let (r_name, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Foto & Identitas",
            icon: "user-info-symbolic",
            title: "Nama Tampilan",
            desc: "Nama yang muncul di Control Center dan halaman profil.",
            keywords: "profile profil nama user display name",
        },
        &name_entry,
    );
    card.add_row(&r_name);
    body.append(&card.container);

    // === Cropper Inline (tanpa modal window di atas Layer::Overlay) ===
    let crop_revealer = Revealer::builder()
        .transition_type(RevealerTransitionType::SlideDown)
        .transition_duration(240)
        .reveal_child(false)
        .build();

    let crop_card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(12)
        .css_classes(["sp-blob", "sp-blob-pad"])
        .build();

    crop_card.append(
        &Label::builder()
            .label("Geser foto untuk memposisikan & atur zoom")
            .halign(Align::Center)
            .css_classes(["sp-row-title"])
            .build(),
    );

    let view_size = 240.0_f64;
    let crop_pb: Rc<RefCell<Option<Pixbuf>>> = Rc::new(RefCell::new(None));
    let zoom = Rc::new(Cell::new(1.0_f64));
    let off_x = Rc::new(Cell::new(0.0_f64));
    let off_y = Rc::new(Cell::new(0.0_f64));

    let crop_area = DrawingArea::builder()
        .content_width(view_size as i32)
        .content_height(view_size as i32)
        .halign(Align::Center)
        .build();

    {
        let pb_draw = crop_pb.clone();
        let z_draw = zoom.clone();
        let ox_draw = off_x.clone();
        let oy_draw = off_y.clone();
        crop_area.set_draw_func(move |_, cr, w, h| {
            let wf = w as f64;
            let hf = h as f64;
            let cx = wf * 0.5;
            let cy = hf * 0.5;
            let r = wf.min(hf) * 0.44;

            cr.set_source_rgb(0.09, 0.10, 0.13);
            let _ = cr.paint();

            if let Some(ref pb) = *pb_draw.borrow() {
                let pw = pb.width() as f64;
                let ph = pb.height() as f64;
                if pw > 0.0 && ph > 0.0 {
                    let base_scale = (2.0 * r / pw).max(2.0 * r / ph);
                    let scale = base_scale * z_draw.get();
                    let dw = pw * scale;
                    let dh = ph * scale;

                    let _ = cr.save();
                    cr.translate(cx + ox_draw.get() - dw * 0.5, cy + oy_draw.get() - dh * 0.5);
                    cr.scale(scale, scale);
                    cr.set_source_pixbuf(pb, 0.0, 0.0);
                    let _ = cr.paint();
                    let _ = cr.restore();
                }
            }

            let _ = cr.save();
            cr.set_fill_rule(cairo::FillRule::EvenOdd);
            cr.rectangle(0.0, 0.0, wf, hf);
            cr.arc(cx, cy, r, 0.0, TAU);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.58);
            let _ = cr.fill();
            let _ = cr.restore();

            cr.arc(cx, cy, r, 0.0, TAU);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.88);
            cr.set_line_width(2.0);
            let _ = cr.stroke();
        });
    }

    let drag = GestureDrag::new();
    let start_x = Rc::new(Cell::new(0.0_f64));
    let start_y = Rc::new(Cell::new(0.0_f64));
    {
        let sx = start_x.clone();
        let sy = start_y.clone();
        let ox = off_x.clone();
        let oy = off_y.clone();
        drag.connect_drag_begin(move |_, _, _| {
            sx.set(ox.get());
            sy.set(oy.get());
        });
    }
    {
        let sx = start_x;
        let sy = start_y;
        let ox = off_x.clone();
        let oy = off_y.clone();
        let area_d = crop_area.clone();
        drag.connect_drag_update(move |_, dx, dy| {
            ox.set((sx.get() + dx).clamp(-260.0, 260.0));
            oy.set((sy.get() + dy).clamp(-260.0, 260.0));
            area_d.queue_draw();
        });
    }
    crop_area.add_controller(drag);

    let zoom_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(10)
        .halign(Align::Center)
        .build();
    zoom_row.append(
        &Label::builder()
            .label("Zoom")
            .css_classes(["sp-row-desc"])
            .build(),
    );
    let zoom_scale = Scale::with_range(Orientation::Horizontal, 1.0, 3.5, 0.05);
    zoom_scale.set_value(1.0);
    zoom_scale.set_width_request(180);
    {
        let z = zoom.clone();
        let area_z = crop_area.clone();
        zoom_scale.connect_value_changed(move |sc| {
            z.set(sc.value());
            area_z.queue_draw();
        });
    }
    zoom_row.append(&zoom_scale);

    let crop_actions = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .halign(Align::Center)
        .build();
    let cancel_crop_btn = Button::builder()
        .label("Batal")
        .can_focus(false)
        .css_classes(["sp-btn"])
        .build();
    let save_crop_btn = Button::builder()
        .label("Simpan Foto")
        .can_focus(false)
        .css_classes(["sp-btn-primary"])
        .build();
    crop_actions.append(&cancel_crop_btn);
    crop_actions.append(&save_crop_btn);

    crop_card.append(&crop_area);
    crop_card.append(&zoom_row);
    crop_card.append(&crop_actions);
    crop_revealer.set_child(Some(&crop_card));
    body.append(&crop_revealer);

    // Helper buka foto ke cropper inline
    let open_in_cropper = {
        let pb_slot = crop_pb.clone();
        let z_slot = zoom.clone();
        let ox_slot = off_x.clone();
        let oy_slot = off_y.clone();
        let zs_slot = zoom_scale.clone();
        let crop_rev = crop_revealer.clone();
        let area_slot = crop_area.clone();
        let status = status_lbl.clone();
        let pe = path_entry.clone();
        Rc::new(move |path: &Path| match Pixbuf::from_file(path) {
            Ok(pb) => {
                *pb_slot.borrow_mut() = Some(pb);
                z_slot.set(1.0);
                ox_slot.set(0.0);
                oy_slot.set(0.0);
                zs_slot.set_value(1.0);
                pe.set_text(&path.to_string_lossy());
                status.set_visible(false);
                crop_rev.set_reveal_child(true);
                area_slot.queue_draw();
            }
            Err(_) => {
                status.set_label(
                    "Gagal membuka gambar. Pastikan path & format valid (PNG/JPG/WebP).",
                );
                status.set_visible(true);
            }
        })
    };

    // Wiring tombol "Pilih Foto…" -> gunakan zenity/kdialog/yad (proses terpisah, 0 konflik layer-shell!),
    // atau fallback otomatis membuka Thunar di ~/Pictures.
    {
        let ctx_c = ctx.clone();
        let open_cb = open_in_cropper.clone();
        let status = status_lbl.clone();
        pick_btn.connect_clicked(move |_| {
            let chooser = detect_external_chooser();
            let Some(tool) = chooser else {
                open_files_pictures();
                ctx_c.close_settings.as_ref()();
                status.set_label(
                    "RustyFiles dibuka. Salin foto (Ctrl+C) lalu klik \"Dari Clipboard\" di Settings.",
                );
                status.set_visible(true);
                return;
            };

            let (tx, rx) = mpsc::channel::<Option<PathBuf>>();
            // Tutup sementara overlay Settings agar dialog eksternal selalu di atas & fokus
            (ctx_c.close_settings)();

            thread::spawn(move || {
                let picked = run_external_chooser(tool);
                let _ = tx.send(picked);
            });

            let open_r = open_cb.clone();
            let status_r = status.clone();
            glib::timeout_add_local(Duration::from_millis(80), move || match rx.try_recv() {
                Ok(Some(path)) => {
                    open_r(&path);
                    glib::ControlFlow::Break
                }
                Ok(None) => {
                    status_r.set_label("Pemilihan foto dibatalkan.");
                    status_r.set_visible(true);
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
            });
        });
    }

    // Wiring tombol "Buka RustyFiles"
    {
        let status = status_lbl.clone();
        files_btn.connect_clicked(move |_| {
            open_files_pictures();
            status.set_label(
                "RustyFiles dibuka. Pilih foto -> Ctrl+C, lalu kembali dan klik \"Dari Clipboard\".",
            );
            status.set_visible(true);
        });
    }

    // Wiring tombol "Dari Clipboard" (membaca path/URI file yang disalin dari RustyFiles via wl-paste)
    {
        let open_cb = open_in_cropper.clone();
        let status = status_lbl.clone();
        clip_btn.connect_clicked(move |_| match read_image_path_from_clipboard() {
            Some(path) => open_cb(&path),
            None => {
                status.set_label(
                    "Clipboard belum berisi path gambar. Di RustyFiles, klik foto lalu tekan Ctrl+C.",
                );
                status.set_visible(true);
            }
        });
    }

    // Wiring path entry + Muat
    {
        let entry = path_entry.clone();
        let open_cb = open_in_cropper.clone();
        load_path_btn.connect_clicked(move |_| {
            let p = expand_tilde(entry.text().trim());
            open_cb(&p);
        });
    }
    {
        let open_cb = open_in_cropper;
        path_entry.connect_activate(move |entry| {
            let p = expand_tilde(entry.text().trim());
            open_cb(&p);
        });
    }

    // Wiring nama tampilan
    {
        let ctx_c = ctx.clone();
        let preview = name_preview.clone();
        name_entry.connect_changed(move |entry| {
            let txt = entry.text().trim().to_string();
            ctx_c.update(|s| {
                s.profile_name = if txt.is_empty() { None } else { Some(txt) };
            });
            preview.set_label(&ctx_c.state.borrow().display_name());
        });
    }

    // Wiring batal & simpan crop inline
    {
        let rev = crop_revealer.clone();
        let pb_slot = crop_pb.clone();
        cancel_crop_btn.connect_clicked(move |_| {
            rev.set_reveal_child(false);
            *pb_slot.borrow_mut() = None;
        });
    }
    {
        let ctx_c = ctx.clone();
        let av = avatar_view.clone();
        let cb = clear_btn.clone();
        let rev = crop_revealer;
        let pb_slot = crop_pb;
        let z_slot = zoom;
        let ox_slot = off_x;
        let oy_slot = off_y;
        save_crop_btn.connect_clicked(move |_| {
            if let Some(ref pb) = *pb_slot.borrow() {
                if let Some(out_path) = save_cropped_avatar(
                    pb,
                    view_size,
                    z_slot.get(),
                    ox_slot.get(),
                    oy_slot.get(),
                ) {
                    let p_str = out_path.to_string_lossy().to_string();
                    ctx_c.update(|s| s.profile_avatar = Some(p_str.clone()));
                    av.set_path(Some(&p_str));
                    cb.set_visible(true);
                }
            }
            rev.set_reveal_child(false);
            *pb_slot.borrow_mut() = None;
        });
    }

    // Wiring hapus foto
    {
        let ctx_c = ctx.clone();
        let av = avatar_view.clone();
        let cb = clear_btn.clone();
        clear_btn.connect_clicked(move |_| {
            if let Some(p) = Settings::avatar_file_path() {
                let _ = fs::remove_file(p);
            }
            ctx_c.update(|s| s.profile_avatar = None);
            av.set_path(None);
            cb.set_visible(false);
        });
    }

    // Sinkronisasi saat settings di-reset
    {
        let av = avatar_view;
        let cb = clear_btn;
        let np = name_preview;
        let ne = name_entry;
        ctx.on_sync(move |s| {
            av.set_path(s.profile_avatar.as_deref());
            cb.set_visible(s.profile_avatar.is_some());
            np.set_label(&s.display_name());
            let want = s.profile_name.as_deref().unwrap_or("");
            if ne.text().as_str() != want {
                ne.set_text(want);
            }
        });
    }

    scroller
}

fn detect_external_chooser() -> Option<&'static str> {
    for bin in ["zenity", "kdialog", "yad"] {
        if Command::new("which")
            .arg(bin)
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return Some(bin);
        }
    }
    None
}

fn run_external_chooser(tool: &str) -> Option<PathBuf> {
    let start_dir = std::env::var("HOME")
        .map(|h| format!("{h}/Pictures/"))
        .unwrap_or_else(|_| "/".to_string());
    let out = match tool {
        "zenity" => Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Pilih Foto Profil",
                &format!("--filename={start_dir}"),
                "--file-filter=Gambar | *.png *.jpg *.jpeg *.webp",
            ])
            .output()
            .ok()?,
        "kdialog" => Command::new("kdialog")
            .args([
                "--getopenfilename",
                &start_dir,
                "*.png *.jpg *.jpeg *.webp | Gambar",
            ])
            .output()
            .ok()?,
        _ => Command::new("yad")
            .args([
                "--file",
                "--title=Pilih Foto Profil",
                &format!("--filename={start_dir}"),
            ])
            .output()
            .ok()?,
    };
    if !out.status.success() {
        return None;
    }
    let path_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if path_str.is_empty() {
        return None;
    }
    Some(PathBuf::from(path_str))
}

fn open_files_pictures() {
    let dir = std::env::var("HOME")
        .map(|h| PathBuf::from(h).join("Pictures"))
        .unwrap_or_else(|_| PathBuf::from("/"));
    let _ = Command::new("rustyfiles").arg(dir).spawn();
}

fn read_image_path_from_clipboard() -> Option<PathBuf> {
    for mime in ["text/uri-list", "text/plain"] {
        let Ok(out) = Command::new("wl-paste")
            .args(["--no-newline", "--type", mime])
            .output()
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let raw = String::from_utf8_lossy(&out.stdout);
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let candidate = if let Some(rest) = trimmed.strip_prefix("file://") {
                PathBuf::from(rest.replace("%20", " "))
            } else {
                expand_tilde(trimmed)
            };
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}

fn save_cropped_avatar(
    pixbuf: &Pixbuf,
    view_size: f64,
    zoom: f64,
    off_x: f64,
    off_y: f64,
) -> Option<PathBuf> {
    let out_path = Settings::avatar_file_path()?;
    if let Some(parent) = out_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let out_px = 256;
    let r = view_size * 0.44;
    let crop_d = 2.0 * r;
    let ratio = out_px as f64 / crop_d;

    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, out_px, out_px).ok()?;
    {
        let cr = cairo::Context::new(&surface).ok()?;
        let pw = pixbuf.width() as f64;
        let ph = pixbuf.height() as f64;
        let base_scale = (crop_d / pw).max(crop_d / ph);
        let total_scale = base_scale * zoom * ratio;
        let dw = pw * total_scale;
        let dh = ph * total_scale;
        let cx = out_px as f64 * 0.5 + off_x * ratio;
        let cy = out_px as f64 * 0.5 + off_y * ratio;

        cr.translate(cx - dw * 0.5, cy - dh * 0.5);
        cr.scale(total_scale, total_scale);
        cr.set_source_pixbuf(pixbuf, 0.0, 0.0);
        let _ = cr.paint();
    }
    surface.flush();

    let bgra = surface.data().ok()?;
    let mut rgba = Vec::with_capacity(bgra.len());
    for px in bgra.chunks_exact(4) {
        let b = px[0] as u32;
        let g = px[1] as u32;
        let r = px[2] as u32;
        let a = px[3] as u32;
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            rgba.extend_from_slice(&[r as u8, g as u8, b as u8, 255]);
        } else {
            rgba.extend_from_slice(&[
                ((r * 255) / a).min(255) as u8,
                ((g * 255) / a).min(255) as u8,
                ((b * 255) / a).min(255) as u8,
                a as u8,
            ]);
        }
    }
    drop(bgra);
    let bytes = gtk::glib::Bytes::from_owned(rgba);
    let out_pb = Pixbuf::from_bytes(
        &bytes,
        gtk::gdk_pixbuf::Colorspace::Rgb,
        true,
        8,
        out_px,
        out_px,
        out_px * 4,
    );
    out_pb.savev(&out_path, "png", &[]).ok()?;

    if let Ok(home) = std::env::var("HOME") {
        let _ = fs::copy(&out_path, PathBuf::from(home).join(".face"));
    }
    Some(out_path)
}
