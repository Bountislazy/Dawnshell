use super::thumbs::{ensure_thumb, ThumbProfile};
use super::WallpaperPicker;
use crate::motion;
use crate::settings::Settings;
use crate::theme;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk, Orientation};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

pub(super) struct SlantedState {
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
                Orientation::Horizontal => (240, 1280, -1, -1),
                Orientation::Vertical => (260, 560, -1, -1),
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
    pub(super) fn new(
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
    pub(super) fn update_slanted_caption(&self) {
        let files = self.slanted_files.borrow();
        if files.is_empty() {
            self.slanted_caption
                .set_label("Belum ada wallpaper di folder ini");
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

    pub(super) fn step_slanted(&self, delta: isize) {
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

    pub(super) fn apply_slanted_current(&self) {
        let path = self
            .slanted_files
            .borrow()
            .get(self.slanted_idx.get())
            .cloned();
        if let Some(p) = path {
            // set_wallpaper sudah mutasi state + save() sekali.
            self.desktop.set_wallpaper(Some(p));
            self.clear_btn.set_sensitive(true);
            self.slanted_view.queue_draw();
        }
    }

    pub(super) fn handle_slanted_click(&self, click_x: f64, click_y: f64) {
        let w = self.slanted_view.width() as f64;
        let h = self.slanted_view.height() as f64;
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        let center_h = (h * 0.56).clamp(200.0, (h * 0.8).clamp(200.0, 440.0));
        let cy = h * 0.46;
        // Klik area kosong jauh di atas/bawah carousel -> tutup picker
        if click_y < cy - center_h * 0.56 || click_y > cy + center_h * 0.56 {
            self.close();
            return;
        }
        let center_w = (w * 0.36).clamp(260.0, (w * 0.62).clamp(260.0, 560.0));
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
    pub(super) fn ensure_slanted_anim(&self) {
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
    pub(super) fn prefetch_slanted_thumbs(&self, center_idx: usize) {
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
                let thumb = ensure_thumb(&path, ThumbProfile::Slanted);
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
                                        let i = (cur as isize + d).rem_euclid(fl.len() as isize)
                                            as usize;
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
    let bg_color = parse_rgba(pal.bg, 0.72, (0.10, 0.11, 0.15));

    let len = files.len();
    let base_idx = pos.floor() as isize;
    let frac = pos - pos.floor();

    let wf = w as f64;
    let hf = h as f64;
    let center_w = (wf * 0.36).clamp(260.0, (wf * 0.62).clamp(260.0, 560.0));
    let center_h = (hf * 0.56).clamp(200.0, (hf * 0.8).clamp(200.0, 440.0));
    let side_base_w = (wf * 0.095).clamp(72.0, 152.0);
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
            (
                parse_rgba(pal.accent, 0.65 + focus * 0.30, (0.53, 0.75, 0.82)),
                1.6 + focus * 1.1,
            )
        } else if focus > 0.05 {
            (
                gdk::RGBA::new(1.0, 1.0, 1.0, 0.22 + focus * 0.62),
                1.0 + focus * 1.1,
            )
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
