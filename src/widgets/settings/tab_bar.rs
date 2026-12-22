use super::row::{
    build_row, make_chip_selector, make_synced_switch, make_tab_page, section_heading, tab_header,
    RowSpec, SettingsBlob, SettingsCtx,
};
use crate::motion;
use crate::settings::{BarEdge, BarStyle};
use crate::theme;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{Align, Box, Button, DrawingArea, Grid, Label, Orientation, ScrolledWindow};
use std::f64::consts::{FRAC_PI_2, PI};
use std::rc::Rc;

pub const ID: &str = "bar";
pub const TITLE: &str = "Status Bar & Jam";
pub const ICON: &str = "view-dual-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Atur posisi, gaya tampilan, modul di status bar, serta format jam di tengah bar.",
    ));

    // 1. Gaya Tampilan Bar dengan kartu pratinjau vektor ala iOS / Material You
    body.append(&section_heading("Gaya Tampilan Bar"));
    let mut style_blob = SettingsBlob::new();

    let style_grid = Grid::builder()
        .column_spacing(12)
        .row_spacing(12)
        .column_homogeneous(true)
        .hexpand(true)
        .build();

    let current_style = ctx.state.borrow().bar_style;
    let mut style_cards: Vec<(BarStyle, Button)> = Vec::new();
    let specs = [
        (
            BarStyle::Frame,
            BarStyle::Frame.label(),
            "Bar menyatu dengan sudut rounded keluar & popup menempel.",
            "Klasik",
        ),
        (
            BarStyle::Transparent,
            BarStyle::Transparent.label(),
            "Tanpa background bar, workspace dot, & popup mengambang.",
            "macOS",
        ),
        (
            BarStyle::Island,
            BarStyle::Island.label(),
            "Satu kapsul tonal mengambang di tepi layar dengan sudut pill penuh.",
            "iNiR",
        ),
        (
            BarStyle::Pill,
            BarStyle::Pill.label(),
            "Tiga pulau pill terpisah (kiri, tengah, kanan) flat tonal.",
            "Pill",
        ),
    ];

    for (idx, (st, label, subtitle, badge_text)) in specs.into_iter().enumerate() {
        let col = (idx % 2) as i32;
        let row = (idx / 2) as i32;
        let inner = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .hexpand(true)
            .build();

        let preview = DrawingArea::builder()
            .content_width(220)
            .content_height(92)
            .hexpand(true)
            .css_classes(["sp-style-preview"])
            .build();
        preview.set_draw_func(move |_, cr, w, h| {
            draw_bar_style_preview(cr, w as f64, h as f64, st);
        });
        let weak_p = preview.downgrade();
        theme::on_change(move || {
            if let Some(p) = weak_p.upgrade() {
                p.queue_draw();
            }
        });

        let text_box = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(2)
            .build();
        let title_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .build();
        title_row.append(
            &Label::builder()
                .label(label)
                .halign(Align::Start)
                .xalign(0.0)
                .hexpand(true)
                .css_classes(["sp-row-title"])
                .build(),
        );
        let badge = Label::builder()
            .label(badge_text)
            .css_classes(["sp-theme-badge"])
            .build();
        title_row.append(&badge);

        text_box.append(&title_row);
        text_box.append(
            &Label::builder()
                .label(subtitle)
                .halign(Align::Start)
                .xalign(0.0)
                .wrap(true)
                .css_classes(["sp-row-desc"])
                .build(),
        );

        inner.append(&preview);
        inner.append(&text_box);

        let btn = Button::builder()
            .child(&inner)
            .can_focus(false)
            .css_classes(["sp-style-card"])
            .build();
        motion::set_class(&btn, "active", st == current_style);
        style_grid.attach(&btn, col, row, 1, 1);
        style_cards.push((st, btn));
    }

    let cards_rc = Rc::new(style_cards);
    for &(st, ref btn) in cards_rc.iter() {
        let ctx_c = ctx.clone();
        let all = cards_rc.clone();
        btn.connect_clicked(move |_| {
            ctx_c.update(|s| s.bar_style = st);
            for &(other, ref obtn) in all.iter() {
                motion::set_class(obtn, "active", other == st);
            }
        });
    }
    {
        let all = cards_rc;
        ctx.on_sync(move |s| {
            for &(other, ref obtn) in all.iter() {
                motion::set_class(obtn, "active", other == s.bar_style);
            }
        });
    }

    let style_wrap = Box::builder()
        .orientation(Orientation::Vertical)
        .css_classes(["sp-blob-pad"])
        .build();
    style_wrap.append(&style_grid);
    style_blob.add_widget(&style_wrap);
    body.append(&style_blob.container);

    // 2. Tataletak & Modul Bar
    body.append(&section_heading("Tataletak & Modul Bar"));
    let mut bar_blob = SettingsBlob::new();

    let pos_opts: Vec<(&str, BarEdge)> = BarEdge::ALL.iter().map(|e| (e.label(), *e)).collect();
    let pos_chips = make_chip_selector(
        ctx,
        &pos_opts,
        |s| s.bar_position,
        |s, pos| s.bar_position = pos,
    );
    let (r_pos, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tataletak & Modul Bar",
            icon: "pan-up-symbolic",
            title: "Posisi Status Bar",
            desc: "Otomatis membalik arah rounded keluar dan posisi kartu popup.",
            keywords: "bar posisi atas bawah top bottom edge",
        },
        &pos_chips,
    );
    bar_blob.add_row(&r_pos);

    let sw_compact = make_synced_switch(
        ctx,
        |s| s.bar_compact,
        |s, v| s.bar_compact = v,
    );
    let (r_compact, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tataletak & Modul Bar",
            icon: "zoom-fit-best-symbolic",
            title: "Mode Bar Kompak",
            desc: "Mengurangi padding vertikal agar bar lebih ramping pada layar laptop.",
            keywords: "bar kompak compact padding tinggi laptop",
        },
        &sw_compact,
    );
    bar_blob.add_row(&r_compact);

    let sw_auto_hide = make_synced_switch(
        ctx,
        |s| s.bar_auto_hide,
        |s, v| s.bar_auto_hide = v,
    );
    let (r_auto_hide, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tataletak & Modul Bar",
            icon: "view-conceal-symbolic",
            title: "Auto-Hide Status Bar",
            desc: "Sembunyikan bar otomatis agar ruang layar penuh; arahkan kursor ke tepi untuk memunculkan.",
            keywords: "bar auto hide sembunyi hover tepi layar",
        },
        &sw_auto_hide,
    );
    bar_blob.add_row(&r_auto_hide);

    let sw_reserve = make_synced_switch(
        ctx,
        |s| s.bar_reserve_space,
        |s, v| s.bar_reserve_space = v,
    );
    let (r_reserve, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tataletak & Modul Bar",
            icon: "object-flip-vertical-symbolic",
            title: "Reserve Space Status Bar",
            desc: "Matikan agar window tidak terdorong/terpental menjauh dari tepi layar (exclusive zone 0).",
            keywords: "bar reserve space exclusive zone window terpental dorong",
        },
        &sw_reserve,
    );
    bar_blob.add_row(&r_reserve);

    let sw_layout = make_synced_switch(
        ctx,
        |s| s.bar_show_layout,
        |s, v| s.bar_show_layout = v,
    );
    let (r_layout, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tataletak & Modul Bar",
            icon: "view-paged-symbolic",
            title: "Tombol Mode Layout Umbriel",
            desc: "Tampilkan toggle cepat Drift / Tile / Float di samping daftar workspace.",
            keywords: "umbriel layout mode tile drift float workspace bar",
        },
        &sw_layout,
    );
    bar_blob.add_row(&r_layout);

    let sw_cap = make_synced_switch(
        ctx,
        |s| s.bar_show_capture,
        |s, v| s.bar_show_capture = v,
    );
    let (r_cap, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tataletak & Modul Bar",
            icon: "camera-photo-symbolic",
            title: "Tombol Cepat Capture di Bar",
            desc: "Tampilkan ikon Screenshot & Rekam Layar di sisi kanan bar.",
            keywords: "bar screenshot capture rekam kamera tombol",
        },
        &sw_cap,
    );
    bar_blob.add_row(&r_cap);

    body.append(&bar_blob.container);

    // 3. Jam & Kalender Bar
    body.append(&section_heading("Jam di Tengah Bar"));
    let mut clock_blob = SettingsBlob::new();

    let clock_fmt = make_chip_selector(
        ctx,
        &[("24 Jam", true), ("12 Jam", false)],
        |s| s.clock_24h,
        |s, v| s.clock_24h = v,
    );
    let (r_24h, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Jam di Tengah Bar",
            icon: "preferences-system-time-symbolic",
            title: "Format Jam",
            desc: "Pilih tampilan waktu 24 jam (14:30) atau 12 jam (02:30 PM).",
            keywords: "jam waktu clock 24h 12h format am pm",
        },
        &clock_fmt,
    );
    clock_blob.add_row(&r_24h);

    let sw_sec = make_synced_switch(
        ctx,
        |s| s.clock_show_seconds,
        |s, v| s.clock_show_seconds = v,
    );
    let (r_sec, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Jam di Tengah Bar",
            icon: "alarm-symbolic",
            title: "Tampilkan Detik",
            desc: "Sertakan angka detik berjalan pada jam bar.",
            keywords: "jam detik seconds clock",
        },
        &sw_sec,
    );
    clock_blob.add_row(&r_sec);

    let sw_date = make_synced_switch(
        ctx,
        |s| s.clock_show_date,
        |s, v| s.clock_show_date = v,
    );
    let (r_date, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Jam di Tengah Bar",
            icon: "x-office-calendar-symbolic",
            title: "Tampilkan Tanggal",
            desc: "Sembunyikan jika Anda hanya ingin jam ringkas di tengah bar.",
            keywords: "tanggal kalender date calendar bar clock",
        },
        &sw_date,
    );
    clock_blob.add_row(&r_date);

    body.append(&clock_blob.container);

    // 4. Mode Tampilan Popup Orbital (dipusatkan di Settings)
    body.append(&section_heading("Tampilan Popup Orbital"));
    let mut orb_blob = SettingsBlob::new();

    let sw_orb_audio = make_synced_switch(
        ctx,
        |s| s.orbital_audio,
        |s, v| s.orbital_audio = v,
    );
    let (r_orb_audio, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tampilan Popup Orbital",
            icon: "audio-volume-high-symbolic",
            title: "Orbital Audio",
            desc: "Gunakan tampilan tata surya orbital untuk popup volume (matikan untuk daftar klasik).",
            keywords: "orbital audio volume suara klasik popup",
        },
        &sw_orb_audio,
    );
    orb_blob.add_row(&r_orb_audio);

    let sw_orb_bat = make_synced_switch(
        ctx,
        |s| s.orbital_battery,
        |s, v| s.orbital_battery = v,
    );
    let (r_orb_bat, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tampilan Popup Orbital",
            icon: "battery-good-symbolic",
            title: "Orbital Baterai",
            desc: "Gunakan tampilan orbital untuk popup baterai & profil daya.",
            keywords: "orbital battery baterai power klasik popup",
        },
        &sw_orb_bat,
    );
    orb_blob.add_row(&r_orb_bat);

    let sw_orb_cal = make_synced_switch(
        ctx,
        |s| s.orbital_calendar,
        |s, v| s.orbital_calendar = v,
    );
    let (r_orb_cal, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tampilan Popup Orbital",
            icon: "x-office-calendar-symbolic",
            title: "Orbital Kalender",
            desc: "Gunakan tampilan orbital untuk popup jam & kalender.",
            keywords: "orbital calendar kalender jam klasik popup",
        },
        &sw_orb_cal,
    );
    orb_blob.add_row(&r_orb_cal);

    let sw_orb_net = make_synced_switch(
        ctx,
        |s| s.orbital_wifi,
        |s, v| {
            s.orbital_wifi = v;
            s.orbital_bluetooth = v;
        },
    );
    let (r_orb_net, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tampilan Popup Orbital",
            icon: "network-wireless-symbolic",
            title: "Orbital Wi-Fi & Bluetooth",
            desc: "Gunakan tampilan orbital ala iNiR untuk popup Wi-Fi & Bluetooth.",
            keywords: "orbital wifi bluetooth network klasik popup",
        },
        &sw_orb_net,
    );
    orb_blob.add_row(&r_orb_net);

    body.append(&orb_blob.container);

    scroller
}

fn draw_bar_style_preview(cr: &cairo::Context, w: f64, h: f64, style: BarStyle) {
    if w <= 4.0 || h <= 4.0 {
        return;
    }
    let pal = theme::current_palette();
    let (bg_r, bg_g, bg_b) = pal.bg_rgb();
    let (acc_r, acc_g, acc_b) = parse_hex(pal.accent);
    let (bd_r, bd_g, bd_b) = pal.border_rgb();
    let (mauve_r, mauve_g, mauve_b) = parse_hex(pal.mauve);
    let (txt_r, txt_g, txt_b) = parse_hex(pal.text);

    // Clip seluruh pratinjau menjadi kartu layar mini rounded
    rounded_rect(cr, 0.5, 0.5, w - 1.0, h - 1.0, 12.0);
    cr.clip();

    // Wallpaper gradient lembut (adaptif palet tema)
    let grad = cairo::LinearGradient::new(0.0, 0.0, w, h);
    grad.add_color_stop_rgb(0.0, bg_r * 0.72 + acc_r * 0.28, bg_g * 0.72 + acc_g * 0.28, bg_b * 0.72 + acc_b * 0.28);
    grad.add_color_stop_rgb(1.0, bg_r * 0.68 + mauve_r * 0.32, bg_g * 0.68 + mauve_g * 0.32, bg_b * 0.68 + mauve_b * 0.32);
    let _ = cr.set_source(&grad);
    let _ = cr.paint();

    // Aksen lingkaran bokeh wallpaper
    cr.set_source_rgba(acc_r, acc_g, acc_b, 0.24);
    cr.arc(w * 0.22, h * 0.72, h * 0.38, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();
    cr.set_source_rgba(mauve_r, mauve_g, mauve_b, 0.22);
    cr.arc(w * 0.78, h * 0.36, h * 0.34, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();

    let bar_h = 20.0;

    match style {
        BarStyle::Frame => {
            // Bar solid + sudut rounded keluar (concave ears)
            cr.set_source_rgb(bg_r, bg_g, bg_b);
            cr.rectangle(0.0, 0.0, w, bar_h);
            let _ = cr.fill();

            let ear = 8.0;
            cr.new_path();
            cr.move_to(0.0, bar_h);
            cr.line_to(ear, bar_h);
            cr.arc_negative(ear, bar_h + ear, ear, -FRAC_PI_2, PI);
            cr.close_path();
            let _ = cr.fill();

            cr.new_path();
            cr.move_to(w, bar_h);
            cr.line_to(w, bar_h + ear);
            cr.arc_negative(w - ear, bar_h + ear, ear, 0.0, -FRAC_PI_2);
            cr.close_path();
            let _ = cr.fill();

            // Workspaces pill di kiri
            rounded_rect(cr, 10.0, 4.0, 40.0, 12.0, 6.0);
            cr.set_source_rgba(txt_r, txt_g, txt_b, 0.14);
            let _ = cr.fill();
            rounded_rect(cr, 13.0, 6.0, 14.0, 8.0, 4.0);
            cr.set_source_rgb(acc_r, acc_g, acc_b);
            let _ = cr.fill();
            cr.set_source_rgba(txt_r, txt_g, txt_b, 0.45);
            cr.arc(33.0, 10.0, 2.2, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
            cr.arc(42.0, 10.0, 2.2, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();

            // Jam di tengah
            rounded_rect(cr, w * 0.5 - 18.0, 6.5, 36.0, 7.0, 3.5);
            cr.set_source_rgb(acc_r, acc_g, acc_b);
            let _ = cr.fill();

            // Ikon kanan
            for i in 0..3 {
                cr.set_source_rgba(txt_r, txt_g, txt_b, 0.65);
                cr.arc(w - 14.0 - i as f64 * 10.0, 10.0, 2.5, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }

            // Attached popup card di sisi kanan
            let pw = 66.0;
            let ph = 42.0;
            let px = w - pw;
            let py = bar_h;
            cr.set_source_rgb(bg_r, bg_g, bg_b);
            rounded_rect(cr, px, py - 2.0, pw, ph + 2.0, 10.0);
            let _ = cr.fill();
            // Isi baris popup
            for i in 0..3 {
                rounded_rect(cr, px + 8.0, py + 7.0 + i as f64 * 11.0, pw - 16.0, 6.0, 3.0);
                cr.set_source_rgba(txt_r, txt_g, txt_b, if i == 0 { 0.32 } else { 0.16 });
                let _ = cr.fill();
            }

            // Garis bawah bar tipis
            cr.set_source_rgb(bd_r, bd_g, bd_b);
            cr.set_line_width(1.0);
            cr.move_to(0.0, bar_h + 0.5);
            cr.line_to(px, bar_h + 0.5);
            let _ = cr.stroke();
        }
        BarStyle::Transparent => {
            // Dot workspaces (kecil non-aktif + besar aktif)
            cr.set_source_rgb(acc_r, acc_g, acc_b);
            cr.arc(16.0, 11.0, 4.2, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.65);
            cr.arc(26.5, 11.0, 2.3, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
            cr.arc(34.5, 11.0, 2.3, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();

            // Jam tebal di tengah (dengan bayangan halus)
            rounded_rect(cr, w * 0.5 - 20.0, 8.0, 40.0, 8.0, 4.0);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.45);
            let _ = cr.fill();
            rounded_rect(cr, w * 0.5 - 20.0, 7.0, 40.0, 8.0, 4.0);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.95);
            let _ = cr.fill();

            // Ikon kanan mengambang
            for i in 0..3 {
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.4);
                cr.arc(w - 14.0 - i as f64 * 10.0, 11.8, 2.7, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.92);
                cr.arc(w - 14.0 - i as f64 * 10.0, 11.0, 2.7, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }

            // Detached floating popup card ala iOS/Android
            let pw = 68.0;
            let ph = 48.0;
            let px = w - pw - 8.0;
            let py = bar_h + 7.0;
            // Shadow mengambang
            rounded_rect(cr, px, py + 2.5, pw, ph, 12.0);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.34);
            let _ = cr.fill();
            // Kartu utama
            rounded_rect(cr, px, py, pw, ph, 12.0);
            cr.set_source_rgb(bg_r, bg_g, bg_b);
            let _ = cr.fill();
            rounded_rect(cr, px + 0.5, py + 0.5, pw - 1.0, ph - 1.0, 11.5);
            cr.set_source_rgb(bd_r, bd_g, bd_b);
            cr.set_line_width(1.0);
            let _ = cr.stroke();
            // Isi kartu popup
            for i in 0..3 {
                rounded_rect(cr, px + 8.0, py + 9.0 + i as f64 * 12.0, pw - 16.0, 7.0, 3.5);
                cr.set_source_rgba(txt_r, txt_g, txt_b, if i == 0 { 0.35 } else { 0.16 });
                let _ = cr.fill();
            }
        }
        BarStyle::Island => {
            // Satu kapsul flat tonal mengambang di tepi layar
            let mx = 10.0;
            let my = 6.0;
            let iw = w - mx * 2.0;
            let ih = 18.0;
            // Bayangan halus
            rounded_rect(cr, mx, my + 2.0, iw, ih, ih * 0.5);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.28);
            let _ = cr.fill();
            // Badan kapsul
            rounded_rect(cr, mx, my, iw, ih, ih * 0.5);
            cr.set_source_rgb(bg_r, bg_g, bg_b);
            let _ = cr.fill();

            // Workspaces pill di kiri
            rounded_rect(cr, mx + 8.0, my + 5.0, 14.0, 8.0, 4.0);
            cr.set_source_rgb(acc_r, acc_g, acc_b);
            let _ = cr.fill();
            cr.set_source_rgba(txt_r, txt_g, txt_b, 0.45);
            cr.arc(mx + 28.0, my + 9.0, 2.2, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
            cr.arc(mx + 36.0, my + 9.0, 2.2, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();

            // Jam di tengah
            rounded_rect(cr, w * 0.5 - 18.0, my + 5.5, 36.0, 7.0, 3.5);
            cr.set_source_rgba(txt_r, txt_g, txt_b, 0.85);
            let _ = cr.fill();

            // Ikon kanan
            for i in 0..3 {
                cr.set_source_rgba(txt_r, txt_g, txt_b, 0.65);
                cr.arc(w - mx - 10.0 - i as f64 * 9.0, my + 9.0, 2.3, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }

            // Detached floating popup card
            let pw = 66.0;
            let ph = 42.0;
            let px = w - pw - 10.0;
            let py = my + ih + 7.0;
            rounded_rect(cr, px, py + 2.0, pw, ph, 12.0);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.26);
            let _ = cr.fill();
            rounded_rect(cr, px, py, pw, ph, 12.0);
            cr.set_source_rgb(bg_r, bg_g, bg_b);
            let _ = cr.fill();
            for i in 0..3 {
                rounded_rect(cr, px + 8.0, py + 8.0 + i as f64 * 11.0, pw - 16.0, 6.0, 3.0);
                cr.set_source_rgba(txt_r, txt_g, txt_b, if i == 0 { 0.34 } else { 0.16 });
                let _ = cr.fill();
            }
        }
        BarStyle::Pill => {
            // Tiga pulau pill terpisah flat tonal (kiri / tengah / kanan)
            let my = 6.0;
            let ih = 18.0;

            let pills = [
                (10.0, 48.0),            // kiri
                (w * 0.5 - 26.0, 52.0),  // tengah
                (w - 64.0, 54.0),        // kanan
            ];
            for (px, pw) in pills {
                rounded_rect(cr, px, my + 2.0, pw, ih, ih * 0.5);
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.26);
                let _ = cr.fill();
                rounded_rect(cr, px, my, pw, ih, ih * 0.5);
                cr.set_source_rgb(bg_r, bg_g, bg_b);
                let _ = cr.fill();
            }

            // Isi pill kiri (workspaces)
            rounded_rect(cr, 18.0, my + 5.0, 14.0, 8.0, 4.0);
            cr.set_source_rgb(acc_r, acc_g, acc_b);
            let _ = cr.fill();
            cr.set_source_rgba(txt_r, txt_g, txt_b, 0.45);
            cr.arc(38.0, my + 9.0, 2.2, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
            cr.arc(46.0, my + 9.0, 2.2, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();

            // Isi pill tengah (jam)
            rounded_rect(cr, w * 0.5 - 16.0, my + 5.5, 32.0, 7.0, 3.5);
            cr.set_source_rgba(txt_r, txt_g, txt_b, 0.88);
            let _ = cr.fill();

            // Isi pill kanan (ikon)
            for i in 0..3 {
                cr.set_source_rgba(txt_r, txt_g, txt_b, 0.65);
                cr.arc(w - 22.0 - i as f64 * 10.0, my + 9.0, 2.3, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }

            // Detached floating popup card
            let pw = 66.0;
            let ph = 42.0;
            let px = w - pw - 10.0;
            let py = my + ih + 7.0;
            rounded_rect(cr, px, py + 2.0, pw, ph, 12.0);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.26);
            let _ = cr.fill();
            rounded_rect(cr, px, py, pw, ph, 12.0);
            cr.set_source_rgb(bg_r, bg_g, bg_b);
            let _ = cr.fill();
            for i in 0..3 {
                rounded_rect(cr, px + 8.0, py + 8.0 + i as f64 * 11.0, pw - 16.0, 6.0, 3.0);
                cr.set_source_rgba(txt_r, txt_g, txt_b, if i == 0 { 0.34 } else { 0.16 });
                let _ = cr.fill();
            }
        }
    }

    // Border halus sekeliling pratinjau
    cr.reset_clip();
    rounded_rect(cr, 0.5, 0.5, w - 1.0, h - 1.0, 12.0);
    cr.set_source_rgba(bd_r, bd_g, bd_b, 0.7);
    cr.set_line_width(1.0);
    let _ = cr.stroke();
}

fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn parse_hex(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.53, 0.75, 0.82);
    }
    let b = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(160) as f64 / 255.0;
    (b(0), b(2), b(4))
}
