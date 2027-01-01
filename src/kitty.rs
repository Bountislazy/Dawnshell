use crate::settings::Settings;
use crate::theme::{Palette, ThemeId};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// Tulis konfigurasi Kitty & Fastfetch mengikuti pengaturan & tema aktif DawnShell,
/// lalu reload langsung seluruh jendela Kitty yang sedang berjalan (`SIGUSR1`).
pub fn apply(s: &Settings) {
    let Some(cfg_dir) = xdg_config_home() else {
        return;
    };

    // 1. Kitty
    let kitty_dir = cfg_dir.join("kitty");
    if fs::create_dir_all(&kitty_dir).is_ok() {
        let theme_conf = render_kitty_theme(s.theme);
        let _ = fs::write(kitty_dir.join("dawnshell-theme.conf"), theme_conf);

        let kitty_conf = render_kitty_conf(s);
        let _ = fs::write(kitty_dir.join("kitty.conf"), kitty_conf);

        // Kirim SIGUSR1 ke Kitty agar semua jendela aktif langsung berubah tanpa restart
        let _ = Command::new("pkill").args(["-USR1", "kitty"]).status();
    }

    // 2. Fastfetch
    if s.fastfetch_enabled {
        let ff_dir = cfg_dir.join("fastfetch");
        if fs::create_dir_all(&ff_dir).is_ok() {
            let ff_conf = render_fastfetch_conf(s);
            let _ = fs::write(ff_dir.join("config.jsonc"), ff_conf);
        }
    }
}

/// Ambil daftar font monospace yang terpasang di sistem (via `fc-list`).
pub fn available_mono_fonts() -> Vec<String> {
    let mut set = BTreeSet::new();
    for fallback in [
        "JetBrainsMono Nerd Font",
        "FantasqueSansM Nerd Font",
        "Adwaita Mono",
        "DejaVu Sans Mono",
    ] {
        set.insert(fallback.to_string());
    }
    if let Ok(out) = Command::new("fc-list").args([":mono", "family"]).output() {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let first = line.split(',').next().unwrap_or("").trim();
                if !first.is_empty() && !first.ends_with("NFM") {
                    set.insert(first.to_string());
                }
            }
        }
    }
    set.into_iter().collect()
}

pub fn render_kitty_conf(s: &Settings) -> String {
    let include_line = if s.kitty_sync_theme {
        "include dawnshell-theme.conf\n"
    } else {
        "# Tema DawnShell dinonaktifkan dari Settings\n"
    };
    let cursor = match s.kitty_cursor_shape.as_str() {
        "block" => "block",
        "underline" => "underline",
        _ => "beam",
    };

    format!(
        "# Dihasilkan otomatis oleh DawnShell Settings\n\
         # Ubah melalui Settings -> Kitty & Fastfetch\n\n\
         font_family      {}\n\
         bold_font        auto\n\
         italic_font      auto\n\
         bold_italic_font auto\n\
         font_size        {:.1}\n\n\
         background_opacity         {:.2}\n\
         dynamic_background_opacity yes\n\
         window_padding_width       {}\n\
         confirm_os_window_close    0\n\
         enable_audio_bell          no\n\
         remember_window_size       yes\n\n\
         cursor_shape          {}\n\
         cursor_blink_interval 0.5\n\n\
         tab_bar_edge            bottom\n\
         tab_bar_style           powerline\n\
         tab_powerline_style     slanted\n\n\
         {}\n",
        s.kitty_font_family.trim(),
        s.kitty_font_size,
        s.kitty_opacity,
        s.kitty_padding,
        cursor,
        include_line,
    )
}

pub fn render_kitty_theme(id: ThemeId) -> String {
    let p = Palette::of(id);
    format!(
        "# DawnShell Theme: {}\n\
         background            {}\n\
         foreground            {}\n\
         selection_background  {}\n\
         selection_foreground  {}\n\
         cursor                {}\n\
         cursor_text_color     {}\n\
         url_color             {}\n\n\
         active_tab_background   {}\n\
         active_tab_foreground   {}\n\
         inactive_tab_background {}\n\
         inactive_tab_foreground {}\n\
         tab_bar_background      {}\n\n\
         active_border_color   {}\n\
         inactive_border_color {}\n\n\
         # ANSI 0-7 (normal)\n\
         color0  {}\n\
         color1  {}\n\
         color2  {}\n\
         color3  {}\n\
         color4  {}\n\
         color5  {}\n\
         color6  {}\n\
         color7  {}\n\n\
         # ANSI 8-15 (bright)\n\
         color8  {}\n\
         color9  {}\n\
         color10 {}\n\
         color11 {}\n\
         color12 {}\n\
         color13 {}\n\
         color14 {}\n\
         color15 {}\n",
        id.label(),
        p.bg,
        p.text,
        p.surface_active,
        p.text,
        p.accent,
        p.on_accent,
        p.frost,
        p.accent,
        p.on_accent,
        p.surface,
        p.muted,
        p.bg,
        p.accent,
        p.border,
        p.surface,
        p.red,
        p.green,
        p.yellow,
        p.blue,
        p.mauve,
        p.teal,
        p.subtext,
        p.dim,
        p.red,
        p.green,
        p.yellow,
        p.frost,
        p.mauve,
        p.accent_hover,
        p.text,
    )
}

pub fn render_fastfetch_conf(s: &Settings) -> String {
    let p = Palette::of(s.theme);
    let logo_block = if s.fastfetch_show_logo {
        format!(
            r#"  "logo": {{
    "type": "small",
    "padding": {{
      "top": 1,
      "left": 2,
      "right": 2
    }},
    "color": {{
      "1": "{accent}",
      "2": "{mauve}"
    }}
  }},"#,
            accent = p.accent,
            mauve = p.mauve
        )
    } else {
        r#"  "logo": {
    "type": "none"
  },"#
        .to_string()
    };

    let modules = match s.fastfetch_style.as_str() {
        "compact" => {
            r#"[
    "title",
    "os",
    "kernel",
    "uptime",
    "memory",
    "colors"
  ]"#
        }
        "detailed" => {
            r#"[
    "title",
    "separator",
    "os",
    "host",
    "kernel",
    "uptime",
    "packages",
    "shell",
    "display",
    "wm",
    "terminal",
    "terminalfont",
    "cpu",
    "gpu",
    "memory",
    "disk",
    "battery",
    "break",
    "colors"
  ]"#
        }
        _ => {
            r#"[
    "title",
    "separator",
    "os",
    "kernel",
    "wm",
    "shell",
    "terminal",
    "cpu",
    "memory",
    "uptime",
    "break",
    "colors"
  ]"#
        }
    };

    format!(
        r#"{{
  "$schema": "https://github.com/fastfetch-cli/fastfetch/raw/dev/doc/json_schema.json",
{logo_block}
  "display": {{
    "separator": "  ->  ",
    "color": {{
      "keys": "{keys}",
      "title": "{title}"
    }}
  }},
  "modules": {modules}
}}
"#,
        keys = p.accent,
        title = p.frost,
    )
}

fn xdg_config_home() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg));
        }
    }
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_kitty_and_fastfetch_configs() {
        let s = Settings::default();
        let kitty = render_kitty_conf(&s);
        let theme = render_kitty_theme(s.theme);
        let ff = render_fastfetch_conf(&s);

        assert!(kitty.contains("include dawnshell-theme.conf"));
        assert!(kitty.contains("font_size"));
        assert!(theme.contains("background"));
        assert!(theme.contains("color15"));
        assert!(ff.contains("\"modules\""));
        assert!(serde_json::from_str::<serde_json::Value>(&ff).is_ok());
    }
}
