use super::row::{
    build_row, make_chip_selector, make_synced_switch, make_tab_page, section_heading, tab_header,
    RowSpec, SettingsBlob, SettingsCtx,
};
use crate::settings::BarEdge;
use gtk::prelude::*;
use gtk::ScrolledWindow;

pub const ID: &str = "bar";
pub const TITLE: &str = "Status Bar & Jam";
pub const ICON: &str = "view-dual-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Atur posisi, gaya tampilan, modul di status bar, serta format jam di tengah bar.",
    ));

    // Tataletak & Modul Bar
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

    let sw_compact = make_synced_switch(ctx, |s| s.bar_compact, |s, v| s.bar_compact = v);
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

    let sw_notch = make_synced_switch(ctx, |s| s.notch_enabled, |s, v| s.notch_enabled = v);
    let (r_notch, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Tataletak & Modul Bar",
            icon: "media-playback-start-symbolic",
            title: "Dynamic Island Notch",
            desc: "Tampilkan notch Dynamic Island di tengah atas layar. Berlaku setelah shell direstart.",
            keywords: "notch dynamic island on off aktif",
        },
        &sw_notch,
    );
    bar_blob.add_row(&r_notch);

    let sw_auto_hide = make_synced_switch(ctx, |s| s.bar_auto_hide, |s, v| s.bar_auto_hide = v);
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

    let sw_reserve =
        make_synced_switch(ctx, |s| s.bar_reserve_space, |s, v| s.bar_reserve_space = v);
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

    let sw_layout = make_synced_switch(ctx, |s| s.bar_show_layout, |s, v| s.bar_show_layout = v);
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

    let sw_cap = make_synced_switch(ctx, |s| s.bar_show_capture, |s, v| s.bar_show_capture = v);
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

    let sw_date = make_synced_switch(ctx, |s| s.clock_show_date, |s, v| s.clock_show_date = v);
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

    let sw_analog = make_synced_switch(ctx, |s| s.clock_bar_analog, |s, v| s.clock_bar_analog = v);
    let (r_analog, _) = build_row(ctx, &scroller, RowSpec {
        tab_id: ID, tab_title: TITLE, section: "Jam di Tengah Bar",
        icon: "preferences-system-time-symbolic",
        title: "Analog Mini di Bar",
        desc: "Jam analog kecil (jarum detik, arc menit, inti aksen) di samping jam digital bar, semua variasi bar.",
        keywords: "jam analog mini bar clock",
    }, &sw_analog);
    clock_blob.add_row(&r_analog);

    let sw_anim = make_synced_switch(ctx, |s| s.clock_animations, |s, v| s.clock_animations = v);
    let (r_anim, _) = build_row(ctx, &scroller, RowSpec {
        tab_id: ID, tab_title: TITLE, section: "Jam di Tengah Bar",
        icon: "media-playback-start-symbolic",
        title: "Animasi Jam Penuh",
        desc: "Denyut detik, shimmer, halo bernapas, dan ring popup-open pada jam bar & kartu kalender.",
        keywords: "jam animasi denyut pulse shimmer clock animation",
    }, &sw_anim);
    clock_blob.add_row(&r_anim);

    body.append(&clock_blob.container);

    scroller
}
