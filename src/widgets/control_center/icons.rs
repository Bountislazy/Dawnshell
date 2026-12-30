use crate::theme;
use gtk::cairo;
use gtk::gdk_pixbuf::{Pixbuf, PixbufAnimation, PixbufAnimationIter, PixbufLoader};
use gtk::prelude::*;
use gtk::Image;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

thread_local! {
    /// Cache hasil raster SVG per (template, warna, ukuran). Tanpa ini,
    /// membuka Control Center me-render ulang belasan ikon yang sama
    /// secara sinkron di jalur animasi buka.
    static SVG_PIXBUF_CACHE: RefCell<HashMap<(String, String, i32), Pixbuf>> =
        RefCell::new(HashMap::new());
}

// === Kumpulan SVG Inline Material You (24x24 seragam, warna otomatis mengikuti tema via `{COLOR}`) ===

pub(super) const SVG_WIFI: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M2.5 8.5a15.5 15.5 0 0 1 19 0" stroke="{COLOR}" stroke-width="2.1" stroke-linecap="round"/>
  <path d="M5.9 12.2a10.5 10.5 0 0 1 12.2 0" stroke="{COLOR}" stroke-width="2.1" stroke-linecap="round"/>
  <path d="M9.3 15.8a5.4 5.4 0 0 1 5.4 0" stroke="{COLOR}" stroke-width="2.1" stroke-linecap="round"/>
  <circle cx="12" cy="19.1" r="1.7" fill="{COLOR}"/>
</svg>
"#;

pub(super) const SVG_BLUETOOTH: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M6.8 7.5 17.2 16.8 12 21.2V2.8l5.2 4.4L6.8 16.5" fill="{COLOR}" fill-opacity="0.16" stroke="{COLOR}" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"#;

pub(super) const SVG_DND: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <circle cx="12" cy="12" r="9" fill="{COLOR}" fill-opacity="0.20" stroke="{COLOR}" stroke-width="2"/>
  <line x1="8" y1="12" x2="16" y2="12" stroke="{COLOR}" stroke-width="2.4" stroke-linecap="round"/>
</svg>
"#;

pub(super) const SVG_NIGHT_LIGHT: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M20.2 14.6A8.2 8.2 0 0 1 9.4 3.8a8.4 8.4 0 1 0 10.8 10.8Z" fill="{COLOR}" fill-opacity="0.22" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
  <circle cx="17.5" cy="5.8" r="1.1" fill="{COLOR}"/>
  <circle cx="20.4" cy="9.2" r="0.8" fill="{COLOR}" opacity="0.75"/>
</svg>
"#;

pub(super) const SVG_AWAKE: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M17 8h1.5a3 3 0 0 1 0 6H17" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
  <path d="M4.5 8h12.5v6.5A4.5 4.5 0 0 1 12.5 19h-3.5A4.5 4.5 0 0 1 4.5 14.5V8Z" fill="{COLOR}" fill-opacity="0.20" stroke="{COLOR}" stroke-width="2" stroke-linejoin="round"/>
  <path d="M7.5 2.5v2.2M10.8 2.5v2.2M14 2.5v2.2" stroke="{COLOR}" stroke-width="1.8" stroke-linecap="round"/>
</svg>
"#;

pub(super) const SVG_AIRPLANE: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M21 15.5v-1.8l-8-5V4a1.5 1.5 0 0 0-3 0v4.7l-8 5v1.8l8-2.4v5.1l-2.2 1.6v1.6L11.5 20l3.7 1.4v-1.6L13 18.2v-5.1l8 2.4Z" fill="{COLOR}" fill-opacity="0.24" stroke="{COLOR}" stroke-width="1.7" stroke-linejoin="round"/>
</svg>
"#;

pub(super) const SVG_POWER_MODE: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M13.2 2.5 4.8 13.4h6.4l-1.2 8.1 9.2-11h-6.6l0.6-8Z" fill="{COLOR}" fill-opacity="0.24" stroke="{COLOR}" stroke-width="1.9" stroke-linejoin="round"/>
</svg>
"#;

pub(super) const SVG_WALLPAPER: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <rect x="3" y="4" width="18" height="16" rx="3.2" fill="{COLOR}" fill-opacity="0.16" stroke="{COLOR}" stroke-width="2"/>
  <circle cx="8.6" cy="9.2" r="1.8" fill="{COLOR}"/>
  <path d="m20.5 16.2-4.6-4.7a1.5 1.5 0 0 0-2.1 0l-3.4 3.4-1.8-1.8a1.4 1.4 0 0 0-2 0L3.5 16.2" stroke="{COLOR}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"#;

pub(super) const SVG_THEME: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M12 3a9 9 0 1 0 0 18c1.2 0 2-0.8 2-1.8 0-0.5-0.2-0.9-0.5-1.2-0.3-0.3-0.5-0.7-0.5-1.2 0-1 0.8-1.8 1.8-1.8H17a4 4 0 0 0 4-4c0-4.4-4-8-9-8Z" fill="{COLOR}" fill-opacity="0.18" stroke="{COLOR}" stroke-width="2" stroke-linejoin="round"/>
  <circle cx="7.6" cy="11.2" r="1.2" fill="{COLOR}"/>
  <circle cx="10.4" cy="7.4" r="1.2" fill="{COLOR}"/>
  <circle cx="15" cy="7.6" r="1.2" fill="{COLOR}"/>
</svg>
"#;

pub(super) const SVG_SLIDER: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <circle cx="12" cy="12" r="4.2" fill="{COLOR}" fill-opacity="0.24" stroke="{COLOR}" stroke-width="2"/>
  <g stroke="{COLOR}" stroke-width="2" stroke-linecap="round">
    <line x1="12" y1="2.5" x2="12" y2="4.8"/>
    <line x1="12" y1="19.2" x2="12" y2="21.5"/>
    <line x1="2.5" y1="12" x2="4.8" y2="12"/>
    <line x1="19.2" y1="12" x2="21.5" y2="12"/>
    <line x1="5.2" y1="5.2" x2="6.8" y2="6.8"/>
    <line x1="17.2" y1="17.2" x2="18.8" y2="18.8"/>
    <line x1="17.2" y1="6.8" x2="18.8" y2="5.2"/>
    <line x1="5.2" y1="18.8" x2="6.8" y2="17.2"/>
  </g>
</svg>
"#;

pub(super) const SVG_MEDIA_ALBUM: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <rect x="2.5" y="2.5" width="19" height="19" rx="5" fill="{COLOR}" fill-opacity="0.16" stroke="{COLOR}" stroke-width="1.6"/>
  <path d="M9.5 16.2V8.8l7-1.6v7.4" stroke="{COLOR}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/>
  <circle cx="7.6" cy="16.2" r="2" fill="{COLOR}"/>
  <circle cx="14.6" cy="14.6" r="2" fill="{COLOR}"/>
</svg>
"#;

// Power Actions SVG (selaras dengan format viewBox 0 0 24 24 monokrom)
pub(super) const SVG_LOCK: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <rect x="4" y="10" width="16" height="11" rx="2.5" stroke="{COLOR}" stroke-width="2"/>
  <path d="M8 10V7a4 4 0 0 1 8 0v3" stroke="{COLOR}" stroke-width="2" stroke-linecap="round"/>
  <circle cx="12" cy="15.5" r="1.5" fill="{COLOR}"/>
</svg>
"#;

pub(super) const SVG_SLEEP: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M20 14.5A8.5 8.5 0 0 1 9.5 4a8.5 8.5 0 1 0 10.5 10.5Z" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"#;

pub(super) const SVG_LOGOUT: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
  <path d="M16 17l5-5-5-5M21 12H9" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"#;

pub(super) const SVG_RESTART: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M21 12a9 9 0 1 1-2.64-6.36L21 8" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
  <path d="M21 3v5h-5" stroke="{COLOR}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"#;

pub(super) const SVG_POWEROFF: &str = r#"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
  <path d="M12 3v9" stroke="{COLOR}" stroke-width="2" stroke-linecap="round"/>
  <path d="M6.34 6.34a8 8 0 1 0 11.32 0" stroke="{COLOR}" stroke-width="2" stroke-linecap="round"/>
</svg>
"#;

pub(super) fn render_svg_pixbuf_sized(svg: &str, px: i32) -> Option<Pixbuf> {
    let loader = PixbufLoader::with_type("svg").ok()?;
    loader.set_size(px, px);
    loader.write(svg.as_bytes()).ok()?;
    loader.close().ok()?;
    loader.pixbuf()
}

pub(super) fn icon_color_for_widget(widget: &impl IsA<gtk::Widget>) -> &'static str {
    let pal = theme::current_palette();
    if widget.has_css_class("danger") {
        return pal.red;
    }
    // Quick toggle aktif memakai lingkaran aksen solid -> ikon gelap `on_accent`
    // Mode macOS: ikon di lingkaran biru aktif/hero harus putih solid
    {
        let mut w = widget.clone().upcast::<gtk::Widget>();
        let mut macos = false;
        loop {
            if w.has_css_class("cc-macos") { macos = true; break; }
            match w.parent() { Some(parent) => w = parent, None => break }
        }
        if macos && widget.has_css_class("cc-tile")
            && (widget.has_css_class("active") || widget.has_css_class("hero"))
            && !widget.has_css_class("tile-nav") {
            return "#ffffff";
        }
    }
    if widget.has_css_class("active") && widget.has_css_class("cc-tile") && !widget.has_css_class("hero") {
        return pal.on_accent;
    }
    if widget.has_css_class("active")
        || widget.has_css_class("cc-slider-row")
        || widget.has_css_class("cc-media-art")
        || widget.has_css_class("cc-media-title")
    {
        return pal.accent;
    }
    // Panel frosted terang macOS: ikon gelap agar terbaca
    let mut w = widget.clone().upcast::<gtk::Widget>();
    loop {
        if w.has_css_class("cc-macos") {
            return "#1c1c1e";
        }
        match w.parent() {
            Some(parent) => w = parent,
            None => break,
        }
    }
    pal.subtext
}

/// Muat background hero: gambar statis (PNG/JPG/WebP) atau GIF
/// beranimasi (iterator frame dikembalikan untuk diputar).
pub(super) fn load_hero_bg(
    raw_path: Option<&str>,
) -> (Option<Pixbuf>, Option<PixbufAnimationIter>) {
    let Some(raw) = raw_path.map(|r| r.trim()).filter(|r| !r.is_empty()) else {
        return (None, None);
    };
    let path = if let Some(rest) = raw.strip_prefix("~/") {
        std::env::var("HOME")
            .ok()
            .map(|h| PathBuf::from(h).join(rest))
            .unwrap_or_else(|| PathBuf::from(raw))
    } else {
        PathBuf::from(raw)
    };
    if !path.is_file() {
        return (None, None);
    }
    let is_gif = path
        .extension()
        .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("gif"));
    if is_gif {
        if let Ok(anim) = PixbufAnimation::from_file(&path) {
            if !anim.is_static_image() {
                let iter = anim.iter(None);
                return (Some(iter.pixbuf()), Some(iter));
            }
        }
    }
    (Pixbuf::from_file_at_scale(&path, 640, 420, true).ok(), None)
}

pub(super) fn draw_rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    let q = std::f64::consts::FRAC_PI_2;
    let pi = std::f64::consts::PI;
    cr.new_path();
    cr.arc(x + w - r, y + r, r, -q, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, q);
    cr.arc(x + r, y + h - r, r, q, pi);
    cr.arc(x + r, y + r, r, pi, 1.5 * pi);
    cr.close_path();
}

pub(super) fn apply_svg(image: &Image, color_source: &impl IsA<gtk::Widget>, template: &str) {
    let color = icon_color_for_widget(color_source);
    let px = if template == SVG_MEDIA_ALBUM { 128 } else { 64 };
    let key = (template.to_string(), color.to_string(), px);
    let cached = SVG_PIXBUF_CACHE.with(|c| c.borrow().get(&key).cloned());
    let pix = match cached {
        Some(pixbuf) => Some(pixbuf),
        None => {
            let svg = template.replace("{COLOR}", color);
            let rendered = render_svg_pixbuf_sized(&svg, px);
            if let Some(pixbuf) = &rendered {
                SVG_PIXBUF_CACHE.with(|c| {
                    let mut cache = c.borrow_mut();
                    // Warna tema/matugen bisa berganti; batasi ukuran cache.
                    if cache.len() >= 96 {
                        cache.clear();
                    }
                    cache.insert(key, pixbuf.clone());
                });
            }
            rendered
        }
    };
    if let Some(pixbuf) = pix {
        image.set_from_pixbuf(Some(&pixbuf));
    }
}

