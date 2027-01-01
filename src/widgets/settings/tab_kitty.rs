use super::row::{
    build_row, make_action_button, make_chip_selector, make_synced_switch, make_tab_page,
    section_heading, tab_header, RowSpec, SettingsBlob, SettingsCtx,
};
use crate::kitty;
use gtk::prelude::*;
use gtk::{Align, Box, DropDown, Label, Orientation, Scale, ScrolledWindow, StringList};
use std::cell::RefCell;
use std::process::Command;
use std::rc::Rc;

pub const ID: &str = "kitty";
pub const TITLE: &str = "Kitty & Fastfetch";
pub const ICON: &str = "utilities-terminal-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Atur tema otomatis, font, ukuran, transparansi terminal Kitty, serta tampilan Fastfetch langsung dari sini.",
    ));

    // 1. Kitty Terminal
    body.append(&section_heading("Terminal Kitty"));
    let mut kitty_blob = SettingsBlob::new();

    let sw_sync = make_synced_switch(ctx, |s| s.kitty_sync_theme, |s, v| s.kitty_sync_theme = v);
    let (r_sync, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Terminal Kitty",
            icon: "applications-graphics-symbolic",
            title: "Sinkronkan Tema DawnShell",
            desc: "Otomatis mengikuti warna Nord, Nord Light, Tokyo, atau Mocha & reload Kitty via SIGUSR1.",
            keywords: "kitty tema theme sync warna nord tokyo mocha",
        },
        &sw_sync,
    );
    kitty_blob.add_row(&r_sync);

    // DropDown jenis font monospace yang terpasang
    let fonts = kitty::available_mono_fonts();
    let font_refs: Vec<&str> = fonts.iter().map(String::as_str).collect();
    let model = StringList::new(&font_refs);
    let cur_font = ctx.state.borrow().kitty_font_family.clone();
    let init_idx = fonts.iter().position(|f| f == &cur_font).unwrap_or(0) as u32;
    let font_dd = DropDown::builder()
        .model(&model)
        .selected(init_idx)
        .enable_search(true)
        .valign(Align::Center)
        .build();
    let syncing_font = Rc::new(RefCell::new(false));
    {
        let ctx_c = ctx.clone();
        let fonts_c = fonts.clone();
        let flag = syncing_font.clone();
        font_dd.connect_selected_notify(move |dd| {
            if *flag.borrow() {
                return;
            }
            if let Some(name) = fonts_c.get(dd.selected() as usize) {
                let chosen = name.clone();
                ctx_c.update(|s| s.kitty_font_family = chosen);
            }
        });
    }
    {
        let dd_s = font_dd.clone();
        let fonts_s = fonts;
        let flag = syncing_font;
        ctx.on_sync(move |s| {
            if let Some(pos) = fonts_s.iter().position(|f| f == &s.kitty_font_family) {
                if dd_s.selected() != pos as u32 {
                    *flag.borrow_mut() = true;
                    dd_s.set_selected(pos as u32);
                    *flag.borrow_mut() = false;
                }
            }
        });
    }
    let (r_font, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Terminal Kitty",
            icon: "font-x-generic-symbolic",
            title: "Jenis Font",
            desc: "Daftar font monospace yang terpasang di sistem Anda.",
            keywords: "kitty font family jetbrains monospace huruf",
        },
        &font_dd,
    );
    kitty_blob.add_row(&r_font);

    // Slider Ukuran Font (8.0 - 24.0 pt)
    let (size_ctrl, size_lbl, size_scale) = make_slider_with_label(
        8.0,
        24.0,
        0.5,
        ctx.state.borrow().kitty_font_size as f64,
        &format!("{:.1} pt", ctx.state.borrow().kitty_font_size),
    );
    {
        let ctx_c = ctx.clone();
        let lbl = size_lbl.clone();
        size_scale.connect_value_changed(move |sc| {
            let v = (sc.value() * 2.0).round() / 2.0;
            lbl.set_label(&format!("{v:.1} pt"));
            ctx_c.update(|s| s.kitty_font_size = v as f32);
        });
    }
    {
        let sc = size_scale;
        let lbl = size_lbl;
        ctx.on_sync(move |s| {
            let want = s.kitty_font_size as f64;
            if (sc.value() - want).abs() > 0.05 {
                sc.set_value(want);
            }
            lbl.set_label(&format!("{want:.1} pt"));
        });
    }
    let (r_size, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Terminal Kitty",
            icon: "zoom-in-symbolic",
            title: "Ukuran Font",
            desc: "Perbesar atau perkecil ukuran huruf terminal Kitty.",
            keywords: "kitty ukuran font size pt besar kecil",
        },
        &size_ctrl,
    );
    kitty_blob.add_row(&r_size);

    // Slider Opacity (40% - 100%)
    let (op_ctrl, op_lbl, op_scale) = make_slider_with_label(
        40.0,
        100.0,
        1.0,
        (ctx.state.borrow().kitty_opacity * 100.0).round() as f64,
        &format!(
            "{}%",
            (ctx.state.borrow().kitty_opacity * 100.0).round() as i32
        ),
    );
    {
        let ctx_c = ctx.clone();
        let lbl = op_lbl.clone();
        op_scale.connect_value_changed(move |sc| {
            let pct = sc.value().round() as i32;
            lbl.set_label(&format!("{pct}%"));
            ctx_c.update(|s| s.kitty_opacity = pct as f32 / 100.0);
        });
    }
    {
        let sc = op_scale;
        let lbl = op_lbl;
        ctx.on_sync(move |s| {
            let pct = (s.kitty_opacity * 100.0).round() as f64;
            if (sc.value() - pct).abs() > 0.5 {
                sc.set_value(pct);
            }
            lbl.set_label(&format!("{}%", pct as i32));
        });
    }
    let (r_op, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Terminal Kitty",
            icon: "display-brightness-symbolic",
            title: "Transparansi Background",
            desc: "Atur kepekatan latar belakang terminal Kitty.",
            keywords: "kitty opacity transparansi transparan blur background",
        },
        &op_ctrl,
    );
    kitty_blob.add_row(&r_op);

    // Slider Padding (0 - 36 px)
    let (pad_ctrl, pad_lbl, pad_scale) = make_slider_with_label(
        0.0,
        36.0,
        1.0,
        ctx.state.borrow().kitty_padding as f64,
        &format!("{} px", ctx.state.borrow().kitty_padding),
    );
    {
        let ctx_c = ctx.clone();
        let lbl = pad_lbl.clone();
        pad_scale.connect_value_changed(move |sc| {
            let px = sc.value().round() as i32;
            lbl.set_label(&format!("{px} px"));
            ctx_c.update(|s| s.kitty_padding = px);
        });
    }
    {
        let sc = pad_scale;
        let lbl = pad_lbl;
        ctx.on_sync(move |s| {
            let want = s.kitty_padding as f64;
            if (sc.value() - want).abs() > 0.5 {
                sc.set_value(want);
            }
            lbl.set_label(&format!("{} px", s.kitty_padding));
        });
    }
    let (r_pad, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Terminal Kitty",
            icon: "view-fullscreen-symbolic",
            title: "Padding Jendela",
            desc: "Ruang tepi antara teks terminal dan sisi jendela Kitty.",
            keywords: "kitty padding margin ruang tepi",
        },
        &pad_ctrl,
    );
    kitty_blob.add_row(&r_pad);

    // Bentuk Kursor
    let cursor_chips = make_chip_selector(
        ctx,
        &[
            ("Beam", "beam"),
            ("Block", "block"),
            ("Underline", "underline"),
        ],
        |s| match s.kitty_cursor_shape.as_str() {
            "block" => "block",
            "underline" => "underline",
            _ => "beam",
        },
        |s, v| s.kitty_cursor_shape = v.to_string(),
    );
    let (r_cursor, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Terminal Kitty",
            icon: "input-keyboard-symbolic",
            title: "Bentuk Kursor",
            desc: "Pilih gaya kursor garis (beam), kotak (block), atau garis bawah.",
            keywords: "kitty kursor cursor beam block underline",
        },
        &cursor_chips,
    );
    kitty_blob.add_row(&r_cursor);

    body.append(&kitty_blob.container);

    // 2. Fastfetch
    body.append(&section_heading("Fastfetch"));
    let mut ff_blob = SettingsBlob::new();

    let sw_ff = make_synced_switch(ctx, |s| s.fastfetch_enabled, |s, v| s.fastfetch_enabled = v);
    let (r_ff, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Fastfetch",
            icon: "computer-symbolic",
            title: "Kelola Konfigurasi Fastfetch",
            desc: "Menulis ~/.config/fastfetch/config.jsonc selaras dengan palet tema DawnShell.",
            keywords: "fastfetch fetch config jsonc tema",
        },
        &sw_ff,
    );
    ff_blob.add_row(&r_ff);

    let ff_style = make_chip_selector(
        ctx,
        &[
            ("Minimal", "minimal"),
            ("Ringkas", "compact"),
            ("Lengkap", "detailed"),
        ],
        |s| match s.fastfetch_style.as_str() {
            "compact" => "compact",
            "detailed" => "detailed",
            _ => "minimal",
        },
        |s, v| s.fastfetch_style = v.to_string(),
    );
    let (r_ff_style, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Fastfetch",
            icon: "view-list-symbolic",
            title: "Gaya Fastfetch",
            desc: "Pilih jumlah informasi sistem yang ditampilkan saat menjalankan fastfetch.",
            keywords: "fastfetch gaya style minimal compact detailed lengkap",
        },
        &ff_style,
    );
    ff_blob.add_row(&r_ff_style);

    let sw_logo = make_synced_switch(
        ctx,
        |s| s.fastfetch_show_logo,
        |s, v| s.fastfetch_show_logo = v,
    );
    let (r_logo, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Fastfetch",
            icon: "image-x-generic-symbolic",
            title: "Tampilkan Logo ASCII",
            desc: "Tampilkan logo distro kecil berwarna aksen tema di sisi kiri fastfetch.",
            keywords: "fastfetch logo ascii distro icon",
        },
        &sw_logo,
    );
    ff_blob.add_row(&r_logo);

    let preview_btn = make_action_button(
        "media-playback-start-symbolic",
        "Preview di Kitty",
        "sp-btn-primary",
    );
    preview_btn.connect_clicked(move |_| {
        let _ = Command::new("kitty")
            .args([
                "-e",
                "sh",
                "-c",
                "fastfetch; echo ''; printf 'Tekan Enter untuk menutup... '; read -r _",
            ])
            .spawn();
    });
    let (r_prev, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Fastfetch",
            icon: "utilities-terminal-symbolic",
            title: "Uji Tampilan",
            desc: "Buka jendela Kitty baru untuk langsung melihat hasil font, tema, dan fastfetch.",
            keywords: "kitty fastfetch preview test buka",
        },
        &preview_btn,
    );
    ff_blob.add_row(&r_prev);

    body.append(&ff_blob.container);

    scroller
}

fn make_slider_with_label(
    min: f64,
    max: f64,
    step: f64,
    init: f64,
    text: &str,
) -> (Box, Label, Scale) {
    let wrap = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(10)
        .valign(Align::Center)
        .build();
    let scale = Scale::with_range(Orientation::Horizontal, min, max, step);
    scale.set_value(init);
    scale.set_width_request(140);
    scale.set_draw_value(false);

    let lbl = Label::builder()
        .label(text)
        .width_chars(7)
        .xalign(1.0)
        .css_classes(["sp-status-pill"])
        .build();

    wrap.append(&scale);
    wrap.append(&lbl);
    (wrap, lbl, scale)
}
