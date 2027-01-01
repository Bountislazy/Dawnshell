//! Dynamic Island Layer-Shell Window (Idle/Compact Notch <-> Bento Expanded Dashboard).
use crate::motion;
use crate::theme;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{glib, pango, Align, Application, ApplicationWindow, Button, Label, Orientation};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use super::config::{LEAVE_DELAY_MS, MORPH_MS};
use super::state::IslandState;

thread_local! {
    static TOGGLE_HOOK: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Toggle Dynamic Island Expanded/Idle dari `dawnshell-ctl island`.
pub fn toggle_expanded() {
    TOGGLE_HOOK.with(|slot| {
        if let Some(cb) = slot.borrow().as_ref().cloned() {
            cb();
        }
    });
}

#[derive(Clone, Default)]
struct IslandMedia {
    playing: bool,
    title: String,
    artist: String,
    art_path: Option<PathBuf>,
    fraction: f64,
}

#[derive(Clone, Copy)]
struct LiveControls {
    volume: f64,
    brightness: f64,
    batt_pct: i32,
    batt_charging: bool,
}

pub fn build(app: &Application) -> ApplicationWindow {
    let notch_on = std::fs::read_to_string(
        std::path::Path::new(&std::env::var("HOME").unwrap_or_default())
            .join(".config/dawnshell/settings.json"),
    )
    .map(|t| !t.contains("\"notch_enabled\": false"))
    .unwrap_or(true);
    let (island, label) = super::widgets::compact::build();
    label.set_visible(false);

    // =========================================================================
    // Bento Grid Dashboard (Expanded):
    // - Kiri (hexpand): Media Card (atas) + Sliders Card (bawah, vexpand=true)
    // - Kanan (208px): Battery Card (atas) + 2x2 Quick Toggle Grid (bawah)
    // Kedua kolom rata atas & rata bawah secara presisi.
    // =========================================================================
    let dash = gtk::Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(10)
        .hexpand(true)
        .vexpand(true)
        .valign(Align::Fill)
        .visible(false)
        .css_classes(["island-dash"])
        .build();

    let left = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(10)
        .hexpand(true)
        .vexpand(true)
        .valign(Align::Fill)
        .build();

    let right = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(10)
        .width_request(208)
        .hexpand(false)
        .vexpand(true)
        .valign(Align::Fill)
        .build();

    // --- 1. Kartu Media (Kiri Atas) ---
    let media_card = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(8)
        .hexpand(true)
        .valign(Align::Start)
        .css_classes(["bento-card", "island-media-card"])
        .build();

    let media_row = gtk::Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(10)
        .valign(Align::Center)
        .build();

    // Satu piringan vinyl Cairo terpadu (52x52): cover album ter-clip lingkaran sempurna
    // dengan cincin spektrum bertema (tidak ada kotak ganda tajam di sebelahnya).
    let art = gtk::DrawingArea::builder()
        .content_width(52)
        .content_height(52)
        .halign(Align::Center)
        .valign(Align::Center)
        .hexpand(false)
        .vexpand(false)
        .build();
    let art_t = Rc::new(Cell::new(0.0_f64));
    let art_playing = Rc::new(Cell::new(false));
    let art_pixbuf: Rc<RefCell<Option<Pixbuf>>> = Rc::new(RefCell::new(None));
    {
        let art_t_draw = art_t.clone();
        let art_pb_draw = art_pixbuf.clone();
        art.set_draw_func(move |_, cr, w, h| {
            let t = art_t_draw.get();
            let (cx, cy) = (w as f64 * 0.5, h as f64 * 0.5);
            let pal = theme::current_palette();
            let (ar, ag, ab) = hex_rgb(pal.accent);
            let (sr, sg, sb) = hex_rgb(pal.surface_active);
            let (br, bg, bb) = hex_rgb(pal.bg);

            // Cincin sinar spektrum halus mengikuti aksen tema aktif
            cr.set_line_width(1.8);
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            let spokes = 24;
            for i in 0..spokes {
                let a = t * 0.35 + i as f64 * TAU / spokes as f64;
                let wave = 0.5 + 0.5 * (t * 2.4 + i as f64 * 0.85).sin();
                let inner = 20.5;
                let len = 2.4 + wave * 3.0;
                cr.set_source_rgba(ar, ag, ab, 0.38 + wave * 0.45);
                cr.move_to(cx + a.cos() * inner, cy + a.sin() * inner);
                cr.line_to(cx + a.cos() * (inner + len), cy + a.sin() * (inner + len));
                let _ = cr.stroke();
            }

            // Piringan cover album bulat sempurna (atau vinyl fallback bertema)
            let disc_r = 18.0;
            let _ = cr.save();
            cr.arc(cx, cy, disc_r, 0.0, TAU);
            cr.clip();

            if let Some(ref pb) = *art_pb_draw.borrow() {
                let pw = pb.width() as f64;
                let ph = pb.height() as f64;
                if pw > 0.0 && ph > 0.0 {
                    let s = (disc_r * 2.0 / pw).max(disc_r * 2.0 / ph);
                    cr.translate(cx, cy);
                    cr.rotate(t * 0.5);
                    cr.scale(s, s);
                    cr.set_source_pixbuf(pb, -pw * 0.5, -ph * 0.5);
                    let _ = cr.paint();
                }
            } else {
                cr.set_source_rgb(sr, sg, sb);
                let _ = cr.paint();
                cr.set_source_rgba(ar, ag, ab, 0.42);
                cr.arc(cx, cy, disc_r * 0.72, t * 0.6, t * 0.6 + PI * 1.15);
                cr.line_to(cx, cy);
                cr.close_path();
                let _ = cr.fill();
            }
            let _ = cr.restore();

            // Ring tepi halus + spindle tengah
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.14);
            cr.set_line_width(1.0);
            cr.arc(cx, cy, disc_r, 0.0, TAU);
            let _ = cr.stroke();

            cr.set_source_rgb(br, bg, bb);
            cr.arc(cx, cy, 4.0, 0.0, TAU);
            let _ = cr.fill();
            cr.set_source_rgba(ar, ag, ab, 0.75);
            cr.arc(cx, cy, 1.6, 0.0, TAU);
            let _ = cr.fill();
        });
    }
    media_row.append(&art);

    let media_text = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(2)
        .hexpand(true)
        .valign(Align::Center)
        .build();
    let media_lbl = Label::builder()
        .label("Tidak ada pemutar")
        .halign(Align::Start)
        .ellipsize(pango::EllipsizeMode::End)
        .max_width_chars(20)
        .css_classes(["island-dash-title"])
        .build();
    let artist_lbl = Label::builder()
        .label("Putar musik untuk kontrol")
        .halign(Align::Start)
        .ellipsize(pango::EllipsizeMode::End)
        .max_width_chars(22)
        .css_classes(["island-artist"])
        .build();
    media_text.append(&media_lbl);
    media_text.append(&artist_lbl);
    media_row.append(&media_text);

    // Kontrol media: lingkaran presisi terpusat vertikal (tidak meregang jadi oval!)
    let controls = gtk::Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .valign(Align::Center)
        .halign(Align::End)
        .hexpand(false)
        .vexpand(false)
        .build();

    let play_icon = gtk::Image::builder()
        .icon_name("media-playback-start-symbolic")
        .pixel_size(15)
        .build();

    for (idx, (icon, action)) in [
        ("media-skip-backward-symbolic", "Previous"),
        ("media-playback-start-symbolic", "PlayPause"),
        ("media-skip-forward-symbolic", "Next"),
    ]
    .iter()
    .enumerate()
    {
        let is_primary = idx == 1;
        let sz = if is_primary { 36 } else { 32 };
        let child_img = if is_primary {
            play_icon.clone()
        } else {
            gtk::Image::builder()
                .icon_name(*icon)
                .pixel_size(14)
                .build()
        };
        let b = Button::builder()
            .child(&child_img)
            .width_request(sz)
            .height_request(sz)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(false)
            .vexpand(false)
            .can_focus(false)
            .css_classes(if is_primary {
                vec!["island-media-btn", "primary"]
            } else {
                vec!["island-media-btn"]
            })
            .build();
        let method = *action;
        b.connect_clicked(move |_| {
            thread::spawn(move || {
                let _ = Command::new("sh")
                    .arg("-c")
                    .arg(format!(
                        "for n in $(busctl --user list --no-legend | awk '/mpris/{{print $1}}'); do \
                         busctl --user call \"$n\" /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player {method}; done"
                    ))
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            });
        });
        controls.append(&b);
    }
    media_row.append(&controls);
    media_card.append(&media_row);

    let progress = gtk::ProgressBar::builder()
        .fraction(0.0)
        .hexpand(true)
        .css_classes(["island-progress"])
        .build();
    media_card.append(&progress);
    left.append(&media_card);

    // --- 2. Kartu Sliders (Kiri Bawah, vexpand=true agar rata bawah dengan kolom kanan) ---
    let slider_card = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(8)
        .hexpand(true)
        .vexpand(true)
        .valign(Align::Fill)
        .css_classes(["bento-card", "island-sliders-card"])
        .build();

    let syncing_sliders = Rc::new(Cell::new(false));
    let (vol_scale, vol_pct_lbl) = build_slider_row(
        "audio-volume-high-symbolic",
        "wpctl set-volume @DEFAULT_AUDIO_SINK@",
        &syncing_sliders,
    );
    let (bri_scale, bri_pct_lbl) = build_slider_row(
        "display-brightness-symbolic",
        "brightnessctl set",
        &syncing_sliders,
    );
    slider_card.append(&vol_scale.0);
    slider_card.append(&bri_scale.0);
    left.append(&slider_card);

    // --- 3. Kartu Battery (Kanan Atas, ikon symbolic bersih bukan emoji) ---
    let batt_card = gtk::Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(7)
        .hexpand(true)
        .valign(Align::Start)
        .css_classes(["bento-card", "island-batt-card"])
        .build();

    let batt_head = gtk::Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .valign(Align::Center)
        .build();
    let batt_icon = gtk::Image::builder()
        .icon_name("battery-good-symbolic")
        .pixel_size(15)
        .valign(Align::Center)
        .css_classes(["island-batt-icon"])
        .build();
    let batt_pct_lbl = Label::builder()
        .label("--%")
        .halign(Align::Start)
        .valign(Align::Center)
        .css_classes(["island-dash-title", "island-tnum"])
        .build();
    let batt_state_lbl = Label::builder()
        .label("Baterai")
        .halign(Align::End)
        .valign(Align::Center)
        .hexpand(true)
        .ellipsize(pango::EllipsizeMode::End)
        .css_classes(["island-artist"])
        .build();
    batt_head.append(&batt_icon);
    batt_head.append(&batt_pct_lbl);
    batt_head.append(&batt_state_lbl);
    batt_card.append(&batt_head);

    let batt_bar = gtk::ProgressBar::builder()
        .fraction(0.0)
        .hexpand(true)
        .css_classes(["island-progress"])
        .build();
    batt_card.append(&batt_bar);
    right.append(&batt_card);

    // --- 4. Grid Quick Toggle 2x2 (Kanan Bawah, seluruh tile dapat diklik, ikon seragam terang) ---
    let grid = gtk::Grid::builder()
        .row_spacing(8)
        .column_spacing(8)
        .row_homogeneous(true)
        .column_homogeneous(true)
        .hexpand(true)
        .vexpand(true)
        .valign(Align::Fill)
        .build();

    for (i, (icon, name, subcmd)) in [
        ("network-wireless-symbolic", "Wi-Fi", "wifi"),
        ("bluetooth-symbolic", "Bluetooth", "control"),
        ("action-unavailable-symbolic", "DND", "control"),
        ("emblem-system-symbolic", "Settings", "settings"),
    ]
    .iter()
    .enumerate()
    {
        let inner = gtk::Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(5)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();

        let icon_badge = gtk::Box::builder()
            .width_request(30)
            .height_request(30)
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["island-tile-icon"])
            .build();
        let img = gtk::Image::builder()
            .icon_name(*icon)
            .pixel_size(15)
            .halign(Align::Center)
            .valign(Align::Center)
            .hexpand(true)
            .vexpand(true)
            .build();
        icon_badge.append(&img);
        inner.append(&icon_badge);

        let lbl = Label::builder()
            .label(*name)
            .halign(Align::Center)
            .css_classes(["island-tile-label"])
            .build();
        inner.append(&lbl);

        let tile = Button::builder()
            .child(&inner)
            .hexpand(true)
            .vexpand(true)
            .halign(Align::Fill)
            .valign(Align::Fill)
            .can_focus(false)
            .css_classes(["bento-card", "island-tile"])
            .build();

        let arg: &'static str = *subcmd;
        tile.connect_clicked(move |_| {
            let exe = std::env::current_exe()
                .unwrap_or_else(|_| PathBuf::from("/home/bagus/.local/bin/dawnshell"));
            thread::spawn(move || {
                let _ = Command::new(exe)
                    .arg(arg)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            });
        });

        grid.attach(&tile, (i % 2) as i32, (i / 2) as i32, 1, 1);
    }
    right.append(&grid);

    dash.append(&left);
    dash.append(&right);
    island.append(&dash);

    // =========================================================================
    // Compact Mini Visualizer (Idle/Playing state, di kiri label notch)
    // =========================================================================
    let viz = gtk::DrawingArea::builder()
        .content_width(54)
        .content_height(16)
        .halign(Align::Center)
        .valign(Align::Center)
        .visible(false)
        .build();
    let viz_t = Rc::new(Cell::new(0.0_f64));
    {
        let viz_t2 = viz_t.clone();
        viz.set_draw_func(move |_, cr, w, h| {
            let t = viz_t2.get();
            let pal = theme::current_palette();
            let (ar, ag, ab) = hex_rgb(pal.accent);
            cr.set_source_rgba(ar, ag, ab, 0.92);
            let bars = 10;
            let bw = w as f64 / bars as f64;
            for i in 0..bars {
                let phase = t * 5.6 + i as f64 * 0.9;
                let amp = 0.30
                    + 0.70
                        * (phase.sin() * 0.5 + 0.5)
                        * ((t * 2.1 + i as f64 * 0.7).cos() * 0.5 + 0.5);
                let bh = (h as f64 * amp).max(3.0);
                let x = i as f64 * bw + 1.0;
                let y = (h as f64 - bh) * 0.5;
                let rw = (bw - 2.2).max(1.5);
                let r = (rw * 0.5).min(bh * 0.5);
                rounded_rect(cr, x, y, rw, bh, r);
                let _ = cr.fill();
            }
        });
    }
    island.prepend(&viz);

    // Tick callback on-demand (hanya aktif saat animasi perlu berjalan & !reduced_motion)
    let viz_tick_active = Rc::new(Cell::new(false));
    let ensure_viz_tick = {
        let viz_w = viz.clone();
        let viz_t_ref = viz_t.clone();
        let active_flag = viz_tick_active.clone();
        Rc::new(move || {
            if motion::reduced_motion() || !viz_w.is_visible() || active_flag.replace(true) {
                return;
            }
            let t_c = viz_t_ref.clone();
            let flag_c = active_flag.clone();
            let last_us = Cell::new(0i64);
            viz_w.add_tick_callback(move |w, fc| {
                if !w.is_visible() || !w.is_mapped() || motion::reduced_motion() {
                    flag_c.set(false);
                    return glib::ControlFlow::Break;
                }
                let now = fc.frame_time();
                let prev = last_us.replace(now);
                let dt = if prev == 0 {
                    1.0 / 60.0
                } else {
                    ((now - prev) as f64 / 1_000_000.0).clamp(0.001, 0.05)
                };
                t_c.set((t_c.get() + dt) % (TAU * 64.0));
                w.queue_draw();
                glib::ControlFlow::Continue
            });
        })
    };

    let art_tick_active = Rc::new(Cell::new(false));
    let ensure_art_tick = {
        let art_w = art.clone();
        let art_t_ref = art_t.clone();
        let playing_ref = art_playing.clone();
        let active_flag = art_tick_active.clone();
        Rc::new(move || {
            if motion::reduced_motion()
                || !art_w.is_visible()
                || !playing_ref.get()
                || active_flag.replace(true)
            {
                return;
            }
            let t_c = art_t_ref.clone();
            let pl_c = playing_ref.clone();
            let flag_c = active_flag.clone();
            let last_us = Cell::new(0i64);
            art_w.add_tick_callback(move |w, fc| {
                if !w.is_visible() || !w.is_mapped() || !pl_c.get() || motion::reduced_motion() {
                    flag_c.set(false);
                    return glib::ControlFlow::Break;
                }
                let now = fc.frame_time();
                let prev = last_us.replace(now);
                let dt = if prev == 0 {
                    1.0 / 60.0
                } else {
                    ((now - prev) as f64 / 1_000_000.0).clamp(0.001, 0.05)
                };
                t_c.set((t_c.get() + dt * 0.9) % (TAU * 64.0));
                w.queue_draw();
                glib::ControlFlow::Continue
            });
        })
    };

    // Sinkronkan Volume, Brightness, dan Baterai di background saat Expanded dibuka
    let refresh_controls = {
        let sync_flag = syncing_sliders.clone();
        let vol_sc = vol_scale.1.clone();
        let vol_lb = vol_pct_lbl.clone();
        let bri_sc = bri_scale.1.clone();
        let bri_lb = bri_pct_lbl.clone();
        let b_icon = batt_icon.clone();
        let b_pct = batt_pct_lbl.clone();
        let b_st = batt_state_lbl.clone();
        let b_bar = batt_bar.clone();
        Rc::new(move || {
            let (tx, rx) = mpsc::channel::<LiveControls>();
            thread::spawn(move || {
                let _ = tx.send(read_live_controls());
            });
            let sf = sync_flag.clone();
            let vs = vol_sc.clone();
            let vl = vol_lb.clone();
            let bs = bri_sc.clone();
            let bl = bri_lb.clone();
            let bi = b_icon.clone();
            let bp = b_pct.clone();
            let bst = b_st.clone();
            let bb = b_bar.clone();
            glib::timeout_add_local(Duration::from_millis(30), move || match rx.try_recv() {
                Ok(c) => {
                    sf.set(true);
                    vs.set_value(c.volume);
                    vl.set_label(&format!("{}%", c.volume.round() as i32));
                    bs.set_value(c.brightness);
                    bl.set_label(&format!("{}%", c.brightness.round() as i32));
                    sf.set(false);

                    let pct = c.batt_pct.clamp(0, 100);
                    bp.set_label(&format!("{pct}%"));
                    bst.set_label(if c.batt_charging {
                        "Charging"
                    } else if pct >= 99 {
                        "Full"
                    } else {
                        "On Battery"
                    });
                    bi.set_icon_name(Some(battery_icon_name(pct, c.batt_charging)));
                    bb.set_fraction(pct as f64 / 100.0);
                    glib::ControlFlow::Break
                }
                Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
            });
        })
    };
    // Initial battery/slider populate
    refresh_controls();

    // =========================================================================
    // Expand / Collapse State Machine (hover + grace leave + CLI toggle)
    // =========================================================================
    let expanded = Rc::new(Cell::new(false));
    let pinned_by_cli = Rc::new(Cell::new(false));
    let leave_gen = Rc::new(Cell::new(0u64));
    let anim_gen = Rc::new(Cell::new(0u64));

    let animate_size = {
        let island_a = island.clone();
        let gen_a = anim_gen.clone();
        Rc::new(move |target: IslandState| {
            let gen = gen_a.get().wrapping_add(1);
            gen_a.set(gen);
            let (tw, th) = target.size();
            if motion::reduced_motion() {
                island_a.set_size_request(tw, th);
                return;
            }
            let sw = island_a.width().max(1);
            let sh = island_a.height().max(1);
            let dur_ms = motion::dur(MORPH_MS).max(1) as f64;
            let start = Instant::now();
            let island_t = island_a.clone();
            let gen_t = gen_a.clone();
            island_a.add_tick_callback(move |w, _| {
                if gen_t.get() != gen {
                    return glib::ControlFlow::Break;
                }
                let t = (start.elapsed().as_secs_f64() * 1000.0 / dur_ms).clamp(0.0, 1.0);
                let e = 1.0 - (1.0 - t).powi(3);
                let cw = sw as f64 + (tw - sw) as f64 * e;
                let ch = sh as f64 + (th - sh) as f64 * e;
                island_t.set_size_request(cw.round() as i32, ch.round() as i32);
                if t >= 1.0 {
                    w.set_size_request(tw, th);
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        })
    };

    let set_expanded = {
        let island_s = island.clone();
        let dash_s = dash.clone();
        let viz_s = viz.clone();
        let lbl_s = label.clone();
        let exp_s = expanded.clone();
        let art_pl_s = art_playing.clone();
        let anim_s = animate_size.clone();
        let ref_ctrl = refresh_controls.clone();
        let start_art = ensure_art_tick.clone();
        let start_viz = ensure_viz_tick.clone();
        Rc::new(move |open: bool| {
            if exp_s.replace(open) == open {
                return;
            }
            if open {
                ref_ctrl();
                viz_s.set_visible(false);
                lbl_s.set_visible(false);
                dash_s.set_visible(true);
                island_s.add_css_class("expanded");
                anim_s(IslandState::Expanded);
                start_art();
            } else {
                dash_s.set_visible(false);
                island_s.remove_css_class("expanded");
                lbl_s.set_visible(true);
                let show_viz = art_pl_s.get();
                viz_s.set_visible(show_viz);
                anim_s(IslandState::Idle);
                if show_viz {
                    start_viz();
                }
            }
        })
    };

    // Daftarkan hook CLI `dawnshell-ctl island`
    {
        let exp_cli = expanded.clone();
        let pin_cli = pinned_by_cli.clone();
        let set_cli = set_expanded.clone();
        TOGGLE_HOOK.with(|slot| {
            *slot.borrow_mut() = Some(Rc::new(move || {
                let next = !exp_cli.get();
                pin_cli.set(next);
                set_cli(next);
            }));
        });
    }

    {
        let hover = gtk::EventControllerMotion::new();
        hover.set_propagation_phase(gtk::PropagationPhase::Capture);
        let lgen_in = leave_gen.clone();
        let set_in = set_expanded.clone();
        hover.connect_enter(move |_, _, _| {
            lgen_in.set(lgen_in.get().wrapping_add(1));
            set_in(true);
        });
        let lgen_out = leave_gen.clone();
        let set_out = set_expanded.clone();
        let pin_out = pinned_by_cli.clone();
        hover.connect_leave(move |_| {
            if pin_out.get() {
                return;
            }
            let g = lgen_out.get().wrapping_add(1);
            lgen_out.set(g);
            let lgen_c = lgen_out.clone();
            let set_c = set_out.clone();
            let pin_c = pin_out.clone();
            glib::timeout_add_local_once(Duration::from_millis(LEAVE_DELAY_MS as u64), move || {
                if lgen_c.get() == g && !pin_c.get() {
                    set_c(false);
                }
            });
        });
        island.add_controller(hover);
    }

    let (w, h) = IslandState::Idle.size();
    island.set_size_request(w, h);

    // =========================================================================
    // Concave Ears: membaca palet `surface` aktif secara dinamis + redraw saat ganti tema
    // =========================================================================
    let build_ear = |flip: bool| {
        let da = gtk::DrawingArea::builder()
            .content_width(18)
            .content_height(18)
            .valign(Align::Start)
            .can_target(false)
            .build();
        da.set_draw_func(move |_, cr, w, h| {
            let pal = theme::current_palette();
            let (r, g, b) = hex_rgb(pal.surface);
            cr.set_source_rgba(r, g, b, 1.0);
            let wf = w as f64;
            let hf = h as f64;
            if flip {
                // Ear kiri: lengkung cekung menyatu ke sudut kiri atas notch
                cr.move_to(0.0, 0.0);
                cr.arc(0.0, hf, wf, -FRAC_PI_2, 0.0);
                cr.line_to(wf, 0.0);
            } else {
                // Ear kanan: cermin
                cr.move_to(wf, 0.0);
                cr.arc_negative(wf, hf, wf, -FRAC_PI_2, PI);
                cr.line_to(0.0, 0.0);
            }
            cr.close_path();
            let _ = cr.fill();
        });
        let weak = da.downgrade();
        theme::on_change(move || {
            if let Some(d) = weak.upgrade() {
                d.queue_draw();
            }
        });
        da
    };

    let ear_left = build_ear(true);
    let ear_right = build_ear(false);
    let outer = gtk::Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(0)
        .halign(Align::Center)
        .build();
    outer.append(&ear_left);
    outer.append(&island);
    outer.append(&ear_right);

    // =========================================================================
    // Polling MPRIS + Cover Art di Thread Latar (0 blocking di UI thread GTK!)
    // =========================================================================
    let (m_tx, m_rx) = mpsc::channel::<IslandMedia>();
    thread::spawn(move || {
        let mut last_art_url = String::new();
        let mut cached_art: Option<PathBuf> = None;
        loop {
            let snap = fetch_island_media(&mut last_art_url, &mut cached_art);
            if m_tx.send(snap).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(1200));
        }
    });

    {
        let label_m = label.clone();
        let viz_m = viz.clone();
        let media_m = media_lbl.clone();
        let artist_m = artist_lbl.clone();
        let play_ic = play_icon.clone();
        let prog_m = progress.clone();
        let expanded_m = expanded.clone();
        let art_pb = art_pixbuf.clone();
        let art_da = art.clone();
        let art_pl = art_playing.clone();
        let start_art = ensure_art_tick.clone();
        let start_viz = ensure_viz_tick.clone();
        let last_loaded_path: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));

        glib::timeout_add_local(Duration::from_millis(500), move || {
            let mut latest = None;
            while let Ok(snap) = m_rx.try_recv() {
                latest = Some(snap);
            }
            let Some(snap) = latest else {
                return glib::ControlFlow::Continue;
            };

            art_pl.set(snap.playing);
            let want_icon = if snap.playing {
                "media-playback-pause-symbolic"
            } else {
                "media-playback-start-symbolic"
            };
            if play_ic.icon_name().as_deref() != Some(want_icon) {
                play_ic.set_icon_name(Some(want_icon));
            }
            if (prog_m.fraction() - snap.fraction).abs() > 0.002 {
                prog_m.set_fraction(snap.fraction);
            }

            if *last_loaded_path.borrow() != snap.art_path {
                *last_loaded_path.borrow_mut() = snap.art_path.clone();
                let pb = snap
                    .art_path
                    .as_deref()
                    .and_then(|p| Pixbuf::from_file_at_scale(p, 96, 96, true).ok());
                *art_pb.borrow_mut() = pb;
                art_da.queue_draw();
            }

            if !snap.title.is_empty() {
                if media_m.text().as_str() != snap.title {
                    media_m.set_label(&snap.title);
                }
                let artist_txt = if snap.artist.is_empty() {
                    if snap.playing {
                        "Sedang diputar".to_string()
                    } else {
                        "Dijeda".to_string()
                    }
                } else {
                    snap.artist.clone()
                };
                if artist_m.text().as_str() != artist_txt {
                    artist_m.set_label(&artist_txt);
                }

                if snap.playing {
                    let shown = marquee_title(&snap.title, 22);
                    if label_m.text().as_str() != shown {
                        label_m.set_label(&shown);
                    }
                    if !expanded_m.get() {
                        label_m.set_visible(true);
                        if !viz_m.is_visible() {
                            viz_m.set_visible(true);
                        }
                        start_viz();
                    } else {
                        start_art();
                    }
                    return glib::ControlFlow::Continue;
                }
            } else {
                if media_m.text().as_str() != "Tidak ada pemutar" {
                    media_m.set_label("Tidak ada pemutar");
                }
                if artist_m.text().as_str() != "Putar musik untuk kontrol" {
                    artist_m.set_label("Putar musik untuk kontrol");
                }
            }

            let greet = greeting_for_now();
            if label_m.text().as_str() != greet {
                label_m.set_label(greet);
            }
            if !expanded_m.get() {
                label_m.set_visible(true);
            }
            if viz_m.is_visible() {
                viz_m.set_visible(false);
            }
            glib::ControlFlow::Continue
        });
    }

    let window = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .resizable(false)
        .child(&outer)
        .build();
    window.init_layer_shell();
    window.set_namespace("dawnshell-island");
    window.set_layer(Layer::Overlay);
    window.set_anchor(Edge::Top, true);
    window.set_margin(Edge::Top, 0);
    window.set_exclusive_zone(-1);
    window.set_keyboard_mode(gtk4_layer_shell::KeyboardMode::None);
    if notch_on {
        window.present();
    }
    window
}

fn build_slider_row(
    icon: &str,
    cmd_prefix: &'static str,
    syncing: &Rc<Cell<bool>>,
) -> ((gtk::Box, gtk::Scale), Label) {
    let row = gtk::Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(10)
        .hexpand(true)
        .vexpand(true)
        .valign(Align::Center)
        .build();

    let ic = gtk::Image::builder()
        .icon_name(icon)
        .pixel_size(15)
        .valign(Align::Center)
        .css_classes(["island-slider-icon"])
        .build();
    row.append(&ic);

    let scale = gtk::Scale::with_range(Orientation::Horizontal, 0.0, 100.0, 1.0);
    scale.set_value(50.0);
    scale.set_hexpand(true);
    scale.set_valign(Align::Center);
    scale.set_draw_value(false);
    row.append(&scale);

    let pct = Label::builder()
        .label("50%")
        .width_chars(4)
        .xalign(1.0)
        .valign(Align::Center)
        .css_classes(["island-pct", "island-tnum"])
        .build();
    row.append(&pct);

    let pct_c = pct.clone();
    let sync_c = syncing.clone();
    scale.connect_value_changed(move |sc| {
        let v = sc.value().round() as i32;
        pct_c.set_label(&format!("{v}%"));
        if sync_c.get() {
            return;
        }
        let arg = format!("{cmd_prefix} {v}%");
        thread::spawn(move || {
            let _ = Command::new("sh")
                .arg("-c")
                .arg(arg)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
    });

    ((row, scale), pct)
}

fn fetch_island_media(last_art_url: &mut String, cached_art: &mut Option<PathBuf>) -> IslandMedia {
    let track = crate::widgets::music_popup::fetch_mpris_track();
    if let Some(ref url) = track.art_url {
        if url != last_art_url {
            *last_art_url = url.clone();
            *cached_art = resolve_art_path(url);
        }
    } else if !last_art_url.is_empty() {
        last_art_url.clear();
        *cached_art = None;
    }

    let fraction = if track.length_us > 0 {
        (track.position_us as f64 / track.length_us as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };

    IslandMedia {
        playing: track.playing,
        title: track.title,
        artist: track.artist,
        art_path: cached_art.clone(),
        fraction,
    }
}

fn resolve_art_path(url: &str) -> Option<PathBuf> {
    if let Some(rest) = url.strip_prefix("file://") {
        let p = PathBuf::from(rest.replace("%20", " "));
        return p.is_file().then_some(p);
    }
    if url.starts_with("http://") || url.starts_with("https://") {
        let mut h: u64 = 14695981039346656037;
        for b in url.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(1099511628211);
        }
        let dir = PathBuf::from("/tmp/dawnshell-island-art");
        let _ = std::fs::create_dir_all(&dir);
        let dst = dir.join(format!("{h:016x}.img"));
        if dst.is_file() {
            return Some(dst);
        }
        let ok = Command::new("curl")
            .args(["-sL", "--max-time", "4", "-o"])
            .arg(&dst)
            .arg(url)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if ok && dst.is_file() {
            return Some(dst);
        }
    }
    None
}

fn read_live_controls() -> LiveControls {
    let volume = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .ok()
        .and_then(|o| {
            let s = String::from_utf8_lossy(&o.stdout);
            s.split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<f64>().ok())
                .map(|v| (v * 100.0).clamp(0.0, 100.0))
        })
        .unwrap_or(50.0);

    let brightness = Command::new("brightnessctl")
        .args(["-m"])
        .output()
        .ok()
        .and_then(|o| {
            let s = String::from_utf8_lossy(&o.stdout);
            s.split(',')
                .nth(3)
                .and_then(|p| p.trim().trim_end_matches('%').parse::<f64>().ok())
                .map(|v| v.clamp(0.0, 100.0))
        })
        .unwrap_or(50.0);

    let (batt_pct, batt_charging) = read_battery_sysfs();

    LiveControls {
        volume,
        brightness,
        batt_pct,
        batt_charging,
    }
}

fn read_battery_sysfs() -> (i32, bool) {
    let base = std::fs::read_dir("/sys/class/power_supply")
        .ok()
        .and_then(|rd| {
            rd.flatten().map(|e| e.path()).find(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("BAT"))
            })
        })
        .unwrap_or_else(|| PathBuf::from("/sys/class/power_supply/BAT0"));

    let pct = std::fs::read_to_string(base.join("capacity"))
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0);
    let status = std::fs::read_to_string(base.join("status")).unwrap_or_default();
    let charging = status.trim().eq_ignore_ascii_case("Charging");
    (pct, charging)
}

fn battery_icon_name(pct: i32, charging: bool) -> &'static str {
    match (pct, charging) {
        (90..=100, true) => "battery-full-charging-symbolic",
        (90..=100, false) => "battery-full-symbolic",
        (60..=89, true) => "battery-good-charging-symbolic",
        (60..=89, false) => "battery-good-symbolic",
        (25..=59, true) => "battery-low-charging-symbolic",
        (25..=59, false) => "battery-low-symbolic",
        (_, true) => "battery-caution-charging-symbolic",
        (_, false) => "battery-caution-symbolic",
    }
}

fn marquee_title(title: &str, max_chars: usize) -> String {
    let len = title.chars().count();
    if len <= max_chars {
        return title.to_string();
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as usize)
        .unwrap_or(0);
    let offset = secs % (len + 4);
    let padded = format!("{title}    {title}");
    padded.chars().skip(offset).take(max_chars).collect()
}

fn greeting_for_now() -> &'static str {
    let hour = glib::DateTime::now_local().map(|d| d.hour()).unwrap_or(12);
    match hour {
        4..=10 => "Selamat pagi",
        11..=14 => "Selamat siang",
        15..=18 => "Selamat sore",
        _ => "Selamat malam",
    }
}

fn hex_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.16, 0.16, 0.19);
    }
    let b = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(42) as f64 / 255.0;
    (b(0), b(2), b(4))
}

fn rounded_rect(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}
