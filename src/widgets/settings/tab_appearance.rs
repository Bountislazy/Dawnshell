use super::row::{
    build_row, make_chip_selector, make_synced_switch, make_tab_page, section_heading,
    tab_header, RowSpec, SettingsBlob, SettingsCtx,
};
use crate::motion;
use crate::settings::{ControlCenterStyle, IconMode, MediaArtStyle};
use crate::theme::{Palette, ThemeId};
use gtk::prelude::*;
use gtk::{Align, Box, Button, DrawingArea, Grid, Image, Label, Orientation, ScrolledWindow};
use std::rc::Rc;

pub const ID: &str = "appearance";
pub const TITLE: &str = "Tema & Ikon";
pub const ICON: &str = "applications-graphics-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Atur palet warna Monolith (Nord, Tokyo, Mocha) dan gaya ikon aplikasi.",
    ));

    // 1. Palet Tema Warna dengan kartu pratinjau swatch
    body.append(&section_heading("Palet Tema"));

    let mut theme_blob = SettingsBlob::new();
    let grid = Grid::builder()
        .column_spacing(10)
        .row_spacing(10)
        .column_homogeneous(true)
        .hexpand(true)
        .css_classes(["sp-theme-grid"])
        .build();

    let current_theme = ctx.state.borrow().theme;
    let mut cards: Vec<(ThemeId, Button)> = Vec::new();
    for (idx, id) in ThemeId::ALL.iter().copied().enumerate() {
        let pal = Palette::of(id);
        let card_inner = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .hexpand(true)
            .build();

        // Strip pratinjau palet tema (bg, surface, accent, mauve, green) via Cairo ringan
        let hexes = [pal.bg, pal.surface, pal.accent, pal.mauve, pal.green];
        let swatch = DrawingArea::builder()
            .content_width(92)
            .content_height(16)
            .halign(Align::Start)
            .build();
        swatch.set_draw_func(move |_, cr, _, h| {
            let r = 6.0;
            let cy = h as f64 * 0.5;
            for (i, hex) in hexes.iter().enumerate() {
                let cx = 7.0 + i as f64 * 18.0;
                let (cr_c, cg_c, cb_c) = parse_hex(hex);
                cr.set_source_rgb(cr_c, cg_c, cb_c);
                cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
        });

        let title_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .build();
        let icon_name = if id.is_dark() {
            "weather-clear-night-symbolic"
        } else {
            "weather-clear-symbolic"
        };
        title_row.append(&Image::builder().icon_name(icon_name).pixel_size(14).build());
        title_row.append(
            &Label::builder()
                .label(id.label())
                .halign(Align::Start)
                .hexpand(true)
                .css_classes(["sp-row-title"])
                .build(),
        );
        title_row.append(
            &Label::builder()
                .label(if id == ThemeId::Wallpaper {
                    "Auto"
                } else if id.is_dark() {
                    "Dark"
                } else {
                    "Light"
                })
                .css_classes(["sp-theme-badge"])
                .build(),
        );

        card_inner.append(&swatch);
        card_inner.append(&title_row);

        let btn = Button::builder()
            .child(&card_inner)
            .can_focus(false)
            .css_classes(["sp-theme-card"])
            .build();
        motion::set_class(&btn, "active", id == current_theme);
        grid.attach(&btn, (idx % 2) as i32, (idx / 2) as i32, 1, 1);
        cards.push((id, btn));
    }

    let cards_rc = Rc::new(cards);
    for &(id, ref btn) in cards_rc.iter() {
        let ctx_c = ctx.clone();
        let all = cards_rc.clone();
        btn.connect_clicked(move |_| {
            if id == ThemeId::Wallpaper {
                let wall = ctx_c.state.borrow().wallpaper.clone();
                crate::matugen::apply_from_wallpaper(wall.as_deref().map(std::path::Path::new));
            }
            ctx_c.update(|s| s.theme = id);
            for &(other, ref obtn) in all.iter() {
                motion::set_class(obtn, "active", other == id);
            }
        });
    }
    {
        let all = cards_rc;
        ctx.on_sync(move |s| {
            for &(other, ref obtn) in all.iter() {
                motion::set_class(obtn, "active", other == s.theme);
            }
        });
    }

    let theme_wrap = Box::builder()
        .orientation(Orientation::Vertical)
        .css_classes(["sp-blob-pad"])
        .build();
    theme_wrap.append(&grid);
    theme_blob.add_widget(&theme_wrap);
    body.append(&theme_blob.container);

    // 2. Ikon Aplikasi
    body.append(&section_heading("Gaya Ikon"));
    let mut icon_blob = SettingsBlob::new();

    let icon_opts: Vec<(&str, IconMode)> = IconMode::ALL.iter().map(|m| (m.label(), *m)).collect();
    let mode_chips = make_chip_selector(
        ctx,
        &icon_opts,
        |s| s.icon_mode,
        |s, mode| s.icon_mode = mode,
    );
    let (row_icon, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Gaya Ikon",
            icon: "starred-symbolic",
            title: "Ikon Aplikasi Dock & Launcher",
            desc: "Widget bar & popup tetap memakai ikon monochrome YAMIS; aplikasi dapat mengikuti ikon asli atau custom YAMIS.",
            keywords: "icon ikon yamis monochrome theme app default",
        },
        &mode_chips,
    );
    icon_blob.add_row(&row_icon);
    body.append(&icon_blob.container);

    // 3. Background Kartu Wi-Fi (Control Center)
    body.append(&section_heading("Kartu Wi-Fi Control Center"));
    let mut wifi_blob = SettingsBlob::new();

    let wifi_wrap = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .valign(Align::Center)
        .build();
    let wifi_entry = gtk::Entry::builder()
        .text(ctx.state.borrow().wifi_card_bg.clone().unwrap_or_default())
        .placeholder_text("~/Pictures/wifi.png atau animasi.gif")
        .width_chars(22)
        .css_classes(["sp-search-pill"])
        .build();
    let wifi_apply = Button::builder()
        .label("Terapkan")
        .can_focus(false)
        .css_classes(["sp-btn-primary"])
        .build();
    let wifi_clear = Button::builder()
        .label("Hapus")
        .can_focus(false)
        .css_classes(["sp-btn-danger"])
        .build();
    wifi_wrap.append(&wifi_entry);
    wifi_wrap.append(&wifi_apply);
    wifi_wrap.append(&wifi_clear);

    {
        let ctx_c = ctx.clone();
        let entry = wifi_entry.clone();
        wifi_apply.connect_clicked(move |_| {
            let txt = entry.text().trim().to_string();
            ctx_c.update(|s| {
                s.wifi_card_bg = if txt.is_empty() { None } else { Some(txt) };
            });
        });
    }
    {
        let ctx_c = ctx.clone();
        wifi_entry.connect_activate(move |entry| {
            let txt = entry.text().trim().to_string();
            ctx_c.update(|s| {
                s.wifi_card_bg = if txt.is_empty() { None } else { Some(txt) };
            });
        });
    }
    {
        let ctx_c = ctx.clone();
        let entry = wifi_entry.clone();
        wifi_clear.connect_clicked(move |_| {
            entry.set_text("");
            ctx_c.update(|s| s.wifi_card_bg = None);
        });
    }
    {
        let entry = wifi_entry;
        ctx.on_sync(move |s| {
            let want = s.wifi_card_bg.as_deref().unwrap_or("");
            if entry.text().as_str() != want {
                entry.set_text(want);
            }
        });
    }

    let (row_wifi_bg, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Kartu Wi-Fi Control Center",
            icon: "image-x-generic-symbolic",
            title: "Gambar Background Kartu Wi-Fi",
            desc: "Tempel path PNG/JPG/WebP (otomatis cover-crop & gradasi agar teks tetap jelas).",
            keywords: "wifi card background gambar png jpg control center",
        },
        &wifi_wrap,
    );
    wifi_blob.add_row(&row_wifi_bg);

    let art_opts: Vec<(&str, MediaArtStyle)> =
        MediaArtStyle::ALL.iter().map(|m| (m.label(), *m)).collect();
    let art_chips = make_chip_selector(
        ctx,
        &art_opts,
        |s| s.media_art_style,
        |s, st| s.media_art_style = st,
    );
    let (row_art_style, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Kartu Wi-Fi Control Center",
            icon: "audio-x-generic-symbolic",
            title: "Gaya Album Art (Now Playing)",
            desc: "Pilih gambar penuh persegi rounded (cover-crop) atau bulat berputar ala vinyl.",
            keywords: "album art musik vinyl rounded spin penuh control center",
        },
        &art_chips,
    );
    wifi_blob.add_row(&row_art_style);

    let cc_opts: Vec<(&str, ControlCenterStyle)> = ControlCenterStyle::ALL
        .iter()
        .map(|m| (m.label(), *m))
        .collect();
    let cc_chips = make_chip_selector(
        ctx,
        &cc_opts,
        |s| s.cc_style,
        |s, st| s.cc_style = st,
    );
    let (row_cc_style, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Kartu Wi-Fi Control Center",
            icon: "view-sidebar-end-symbolic",
            title: "Layout Control Center",
            desc: "Pilih kartu mengambang di tengah atau sidebar penuh dari atas sampai bawah.",
            keywords: "control center layout sidebar tengah attach bar",
        },
        &cc_chips,
    );
    wifi_blob.add_row(&row_cc_style);

    let attach_switch = make_synced_switch(
        ctx,
        |s| s.settings_attach_bottom,
        |s, v| s.settings_attach_bottom = v,
    );
    let (row_attach, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Kartu Wi-Fi Control Center",
            icon: "view-bottom-pane-symbolic",
            title: "Settings Attach Bawah",
            desc: "Settings menempel di tepi bawah seperti kartu widget jam dan menggantikan dock selama terbuka.",
            keywords: "settings attach bawah dock menempel kartu jam animasi",
        },
        &attach_switch,
    );
    wifi_blob.add_row(&row_attach);
    body.append(&wifi_blob.container);

    // 4. Ukuran font shell
    body.append(&section_heading("Ukuran Font"));
    let mut font_blob = SettingsBlob::new();
    let font_chips = make_chip_selector(
        ctx,
        &[
            ("90%", 90u16),
            ("100%", 100),
            ("110%", 110),
            ("125%", 125),
            ("140%", 140),
        ],
        |s| (s.font_scale * 100.0).round() as u16,
        |s, v| s.font_scale = v as f32 / 100.0,
    );
    let (row_font, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Ukuran Font",
            icon: "format-text-size-symbolic",
            title: "Skala Font Shell",
            desc: "Memperbesar/memperkecil semua teks shell (bar, popup, Control Center, Settings) tanpa mengubah skala layar. Berlaku langsung.",
            keywords: "font ukuran teks skala besar kecil huruf",
        },
        &font_chips,
    );
    font_blob.add_row(&row_font);
    body.append(&font_blob.container);

    // 5. Control Center (ukuran item; lebar tetap ramping)
    body.append(&section_heading("Control Center"));
    let mut cc_blob = SettingsBlob::new();
    let item_chips = make_chip_selector(
        ctx,
        &[("Kompak", 85u16), ("Normal", 100), ("Besar", 115)],
        |s| (s.cc_item_scale * 100.0).round() as u16,
        |s, v| s.cc_item_scale = v as f32 / 100.0,
    );
    let (row_cc_item, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Control Center",
            icon: "view-grid-symbolic",
            title: "Ukuran Item Control Center",
            desc: "Tinggi tile, album art, dan kepadatan isi menyesuaikan pilihan ini sekaligus lebar kartu dan tinggi layar logis.",
            keywords: "control center item tile ukuran kompak besar density",
        },
        &item_chips,
    );
    cc_blob.add_row(&row_cc_item);
    body.append(&cc_blob.container);

    scroller
}

fn parse_hex(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.5, 0.5, 0.5);
    }
    let b = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(128) as f64 / 255.0;
    (b(0), b(2), b(4))
}
