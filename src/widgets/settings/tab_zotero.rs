use super::row::{
    build_row, make_chip_selector, make_synced_switch, make_tab_page, section_heading,
    tab_header, RowSpec, SettingsBlob, SettingsCtx,
};
use gtk::prelude::*;
use gtk::ScrolledWindow;

pub const ID: &str = "zotero";
pub const TITLE: &str = "Zotero";
pub const ICON: &str = "accessories-dictionary-symbolic";

pub fn build(ctx: &SettingsCtx) -> ScrolledWindow {
    let (scroller, body) = make_tab_page();
    body.append(&tab_header(
        TITLE,
        "Jembatan referensi ke Zotero dan ONLYOFFICE: cari, salin sitasi, dan tambah referensi dari bar.",
    ));

    // --- Zotero ---
    body.append(&section_heading("Zotero"));
    let mut zot_blob = SettingsBlob::new();

    let show_sw = make_synced_switch(
        ctx,
        |s| s.zotero_show_in_bar,
        |s, v| s.zotero_show_in_bar = v,
    );
    let (r, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Zotero",
            icon: "accessories-dictionary-symbolic",
            title: "Tampilkan Widget Zotero di Bar",
            desc: "Ikon buku di bar untuk mencari, menyalin sitasi, dan menambah referensi DOI/ISBN/URL tanpa membuka Zotero.",
            keywords: "zotero referensi daftar pustaka sitasi doi isbn onlyoffice footnote",
        },
        &show_sw,
    );
    zot_blob.add_row(&r);

    let style_chips = make_chip_selector(
        ctx,
        &[("APA", 0u8), ("Chicago", 1u8)],
        |s| if s.zotero_citation_style == "Chicago" { 1 } else { 0 },
        |s, v| {
            s.zotero_citation_style = if v == 1 { "Chicago" } else { "APA" }.to_string()
        },
    );
    let (r, _) = build_row(
        ctx,
        &scroller,
        RowSpec {
            tab_id: ID,
            tab_title: TITLE,
            section: "Zotero",
            icon: "format-text-rich-symbolic",
            title: "Gaya Sitasi Salin",
            desc: "Format tombol Salin sitasi di widget. Footnote/bodynote + daftar pustaka otomatis di dokumen lewat plugin Zotero di ONLYOFFICE (Plugins → Zotero → Work with local Zotero).",
            keywords: "zotero sitasi apa chicago footnote bodynote onlyoffice gaya",
        },
        &style_chips,
    );
    zot_blob.add_row(&r);
    body.append(&zot_blob.container);

    scroller
}
