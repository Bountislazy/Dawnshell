#!/usr/bin/env bash
set -euo pipefail

# ==============================================================================
# DawnShell Automated Installer (Arch / CachyOS & Void Linux + Umbriel Wayland)
# ==============================================================================

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="$HOME/.local/bin"
UMBRIEL_CFG_DIR="$HOME/.config/umbriel"
UMBRIEL_CFG="$UMBRIEL_CFG_DIR/config.toml"
SESSION_FILE="/usr/share/wayland-sessions/umbriel-dawnshell.desktop"

info()  { printf "\033[1;34m[DawnShell]\033[0m %s\n" "$1"; }
ok()    { printf "\033[1;32m[OK]\033[0m %s\n" "$1"; }
warn()  { printf "\033[1;33m[WARN]\033[0m %s\n" "$1"; }
fail()  { printf "\033[1;31m[ERROR]\033[0m %s\n" "$1"; exit 1; }

# Detect distro package manager
PKG_MGR="unknown"
if command -v pacman >/dev/null 2>&1; then
    PKG_MGR="pacman"
elif command -v xbps-install >/dev/null 2>&1; then
    PKG_MGR="xbps"
fi

# 0. Interactive terminal choice (override with TERM_CHOICE=kitty|alacritty|foot|wezterm|skip)
SELECTED_TERM="${TERM_CHOICE:-}"
if [ -z "$SELECTED_TERM" ]; then
    if [ -t 0 ]; then
        echo ""
        info "Pilih terminal yang ingin diinstal:"
        echo "  1) kitty (direkomendasikan — sinkron tema otomatis)"
        echo "  2) alacritty"
        echo "  3) foot"
        echo "  4) wezterm"
        echo "  5) Lewati (jangan instal terminal)"
        read -rp "Pilihan [1-5, default 1]: " term_ans < /dev/tty || term_ans=1
        case "${term_ans:-1}" in
            1|kitty)     SELECTED_TERM="kitty" ;;
            2|alacritty) SELECTED_TERM="alacritty" ;;
            3|foot)      SELECTED_TERM="foot" ;;
            4|wezterm)   SELECTED_TERM="wezterm" ;;
            5|skip)      SELECTED_TERM="skip" ;;
            *)           SELECTED_TERM="kitty" ;;
        esac
    else
        SELECTED_TERM="kitty"
    fi
fi
info "Terminal dipilih: $SELECTED_TERM"

# 1. Install system dependencies
if [ "$PKG_MGR" = "pacman" ]; then
    info "Installing required packages via pacman (Arch / CachyOS)..."
    # -Syu (bukan -Sy saja): partial upgrade di Arch bisa merusak dependensi
    sudo pacman -Syu --needed --noconfirm \
        git base-devel pkgconf rust \
        gtk4 gtk4-layer-shell \
        ffmpeg grim slurp wl-clipboard brightnessctl \
        wireplumber networkmanager bluez-utils power-profiles-daemon \
        wlsunset rclone xdg-desktop-portal-gtk adwaita-icon-theme hicolor-icon-theme || fail "Gagal memasang dependensi wajib. Periksa koneksi/repo lalu jalankan lagi."

    if [ "$SELECTED_TERM" != "skip" ]; then
        info "Installing terminal '$SELECTED_TERM' via pacman..."
        sudo pacman -S --needed --noconfirm "$SELECTED_TERM" || warn "Could not install terminal '$SELECTED_TERM'."
    fi
elif [ "$PKG_MGR" = "xbps" ]; then
    info "Syncing XBPS repositories & installing required packages (Void Linux)..."
    sudo xbps-install -Sy \
        git base-devel pkg-config rust cargo \
        gtk4-devel gtk4-layer-shell-devel \
        ffmpeg grim slurp wl-clipboard \
        wireplumber NetworkManager bluez power-profiles-daemon \
        wlsunset rclone elogind \
        gst-plugins-good1 gst-libav || warn "Some optional XBPS packages could not be installed; continuing..."

    if [ "$SELECTED_TERM" != "skip" ]; then
        info "Installing terminal '$SELECTED_TERM' via xbps-install..."
        sudo xbps-install -y "$SELECTED_TERM" || warn "Could not install terminal '$SELECTED_TERM' via XBPS."
    fi

    info "Catatan Void Linux (runit): pastikan service berikut aktif jika diperlukan:"
    echo "    sudo ln -s /etc/sv/dbus /var/service/"
    echo "    sudo ln -s /etc/sv/NetworkManager /var/service/"
    echo "    sudo ln -s /etc/sv/bluetoothd /var/service/"
    echo "    sudo ln -s /etc/sv/power-profiles-daemon /var/service/"
else
    warn "No supported package manager (pacman/xbps-install) found."
    warn "Make sure gtk4, gtk4-layer-shell, rust/cargo, ffmpeg, grim, slurp, wl-clipboard, and wireplumber are installed."
fi

# 2. Auto-install rustyfiles
if command -v rustyfiles >/dev/null 2>&1; then
    ok "rustyfiles found: $(command -v rustyfiles)"
else
    info "rustyfiles not found. Installing automatically..."
    RF_INSTALLED=0
    if [ "$PKG_MGR" = "pacman" ]; then
        if sudo pacman -S --needed --noconfirm rustyfiles >/dev/null 2>&1; then
            RF_INSTALLED=1
        elif command -v paru >/dev/null 2>&1 && paru -S --needed --noconfirm rustyfiles; then
            RF_INSTALLED=1
        elif command -v yay >/dev/null 2>&1 && yay -S --needed --noconfirm rustyfiles; then
            RF_INSTALLED=1
        fi
    elif [ "$PKG_MGR" = "xbps" ]; then
        if sudo xbps-install -y rustyfiles >/dev/null 2>&1; then
            RF_INSTALLED=1
        fi
    fi

    if [ "$RF_INSTALLED" -eq 0 ]; then
        info "Trying cargo install rustyfiles..."
        if cargo install rustyfiles --locked 2>/dev/null || cargo install rustyfiles; then
            RF_INSTALLED=1
        else
            warn "Could not auto-install rustyfiles. Install manually later if needed."
        fi
    fi

    if [ "$RF_INSTALLED" -eq 1 ]; then
        ok "rustyfiles installed."
    fi
fi

# 3. Check / install Umbriel compositor
if command -v umbriel >/dev/null 2>&1; then
    ok "Umbriel compositor found: $(command -v umbriel)"
else
    if [ "$PKG_MGR" = "pacman" ]; then
        info "Umbriel not found. Attempting to install via AUR helper..."
        if command -v paru >/dev/null 2>&1; then
            paru -S --needed --noconfirm umbriel || warn "Could not auto-install umbriel with paru."
        elif command -v yay >/dev/null 2>&1; then
            yay -S --needed --noconfirm umbriel || warn "Could not auto-install umbriel with yay."
        else
            warn "No AUR helper (paru/yay) found. Please install 'umbriel' manually before launching the session."
        fi
    else
        warn "Umbriel not found. On Void Linux, build/install 'umbriel' manually before launching the session."
    fi
fi

# 4. Build DawnShell (release mode)
info "Building DawnShell (release mode)..."
cd "$REPO_DIR"
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release
ok "Build complete."

# 5. Install binary & dawnshell-ctl wrapper
info "Installing dawnshell & dawnshell-ctl to $BIN_DIR..."
mkdir -p "$BIN_DIR"
install -m 755 "$REPO_DIR/target/release/dawnshell" "$BIN_DIR/dawnshell"

cat > "$BIN_DIR/dawnshell-ctl" <<'EOF'
#!/bin/sh
exec "$HOME/.local/bin/dawnshell" "$@"
EOF
chmod 755 "$BIN_DIR/dawnshell-ctl"
ok "Installed $BIN_DIR/dawnshell and $BIN_DIR/dawnshell-ctl"
# Matikan shell lama agar binary baru yang jalan (bukan versi lama di memori)
pkill -x dawnshell 2>/dev/null || true

# 6. Configure Umbriel keybinds for DawnShell (idempotent)
info "Configuring Umbriel keybinds in $UMBRIEL_CFG..."
mkdir -p "$UMBRIEL_CFG_DIR"

TERM_BIND=""
if [ "$SELECTED_TERM" != "skip" ]; then
    TERM_BIND="\"Mod+Return\" = { action = \"spawn $SELECTED_TERM\", repeat = false }"
fi

if [ -f "$REPO_DIR/config/umbriel.toml" ]; then
    # Pilihan config: upgrade penuh (keybind bawaan DawnShell) atau
    # pertahankan keybind yang sudah ada di komputer ini.
    CFG_CHOICE="${CONFIG_CHOICE:-}"
    # Instal pertama kali: langsung setup minimal, tanpa ditanya
    if [ -z "$CFG_CHOICE" ] && [ ! -f "$UMBRIEL_CFG" ]; then
        CFG_CHOICE="minimal"
        info "Instal pertama terdeteksi — menjalankan setup minimal."
    fi
    if [ -z "$CFG_CHOICE" ]; then
        echo ""
        info "Pilih konfigurasi Umbriel:"
        echo "  1) Upgrade penuh — dekorasi + keybind bawaan DawnShell (config lama di-backup)"
        echo "  2) Update saja — dekorasi/setting baru, keybind lamamu dipertahankan"
        echo "  3) Minimal — setting ringan untuk PC lemah (blur kecil, tanpa wallpaper live)"
        # Instal pertama (belum ada config): default minimal
        CFG_DEF=1; [ -f "$UMBRIEL_CFG" ] || CFG_DEF=3
        read -rp "Pilihan [1-3, default $CFG_DEF]: " cfg_ans < /dev/tty || cfg_ans=$CFG_DEF
        case "${cfg_ans:-$CFG_DEF}" in
            2|keep)    CFG_CHOICE="keep" ;;
            3|minimal) CFG_CHOICE="minimal" ;;
            *)         CFG_CHOICE="full" ;;
        esac
    fi
    [ -f "$UMBRIEL_CFG" ] && cp "$UMBRIEL_CFG" "${UMBRIEL_CFG}.bak-$(date +%s)"
    if [ "$CFG_CHOICE" = "keep" ] && [ -f "$UMBRIEL_CFG" ] && grep -q "^\[keybinds\]" "$UMBRIEL_CFG"; then
        # Ambil blok [keybinds] lama, gabungkan ke template baru
        python3 - "$REPO_DIR/config/umbriel.toml" "$UMBRIEL_CFG" "$HOME" <<'PYEOF2'
import pathlib, re, sys
tpl = pathlib.Path(sys.argv[1]).read_text().replace("__HOME__", sys.argv[3])
old = pathlib.Path(sys.argv[2]).read_text()
def block(t):
    m = re.search(r"(?ms)^\[keybinds\].*?(?=^\[|\Z)", t)
    return m.group(0) if m else ""
old_kb, tpl_kb = block(old), block(tpl)
if old_kb and tpl_kb:
    tpl = tpl.replace(tpl_kb, old_kb)
pathlib.Path(sys.argv[2]).write_text(tpl)
PYEOF2
        ok "Config diperbarui, keybind lama dipertahankan."
    else
        sed "s|__HOME__|$HOME|g" "$REPO_DIR/config/umbriel.toml" > "$UMBRIEL_CFG"
        ok "Config penuh terpasang (keybind bawaan DawnShell)."
    fi
    mkdir -p "$HOME/.config/dawnshell"
    if [ "$CFG_CHOICE" = "keep" ] && [ -f "$HOME/.config/dawnshell/settings.json" ]; then
        : # pertahankan setting lama
    else
        cp "$REPO_DIR/config/settings.json" "$HOME/.config/dawnshell/settings.json"
    fi
    if [ "$CFG_CHOICE" = "minimal" ]; then
        sed -i "s/^radius = 14/radius = 6/; s/^passes = 3/passes = 2/; s/^scale = 1.25/scale = 1.0/" "$UMBRIEL_CFG"
        python3 - "$HOME/.config/dawnshell/settings.json" <<'PYEOF3'
import json,pathlib,sys
p=pathlib.Path(sys.argv[1]); d=json.loads(p.read_text())
d["live_wallpaper_pause_covered"]=True
d.pop("wallpaper",None)
p.write_text(json.dumps(d,indent=2)+"\n")
PYEOF3
        ok "Profil minimal diterapkan (blur kecil, scale 1.0, tanpa wallpaper live)."
    fi
    ok "Installed full Umbriel config + DawnShell settings from repo template."
elif [ ! -f "$UMBRIEL_CFG" ]; then
    cat > "$UMBRIEL_CFG" <<EOF
# Umbriel configuration (generated by DawnShell installer)
[general]
autostart = ["$BIN_DIR/dawnshell"]

[keybinds]
$TERM_BIND
"Mod" = { action = "spawn $BIN_DIR/dawnshell-ctl launcher", repeat = false }
"Mod+W" = { action = "spawn $BIN_DIR/dawnshell-ctl wallpaper", repeat = false }
"Alt+Tab" = { action = "spawn $BIN_DIR/dawnshell-ctl overview", repeat = false }
"Print" = { action = "spawn $BIN_DIR/dawnshell-ctl capture", repeat = false }
"Mod+Shift+S" = { action = "spawn $BIN_DIR/dawnshell-ctl capture", repeat = false }
"Mod+1" = "workspace-switch --index 1"
"Mod+2" = "workspace-switch --index 2"
"Mod+3" = "workspace-switch --index 3"
"Mod+4" = "workspace-switch --index 4"
"Mod+5" = "workspace-switch --index 5"
"Mod+6" = "workspace-switch --index 6"
"Mod+7" = "workspace-switch --index 7"
"Mod+8" = "workspace-switch --index 8"
"Mod+9" = "workspace-switch --index 9"
"Mod+Shift+1" = "window-move-to-workspace --index 1"
"Mod+Shift+2" = "window-move-to-workspace --index 2"
"Mod+Shift+3" = "window-move-to-workspace --index 3"
"Mod+Shift+4" = "window-move-to-workspace --index 4"
"Mod+Shift+5" = "window-move-to-workspace --index 5"
"Mod+Shift+6" = "window-move-to-workspace --index 6"
"Mod+Shift+7" = "window-move-to-workspace --index 7"
"Mod+Shift+8" = "window-move-to-workspace --index 8"
"Mod+Shift+9" = "window-move-to-workspace --index 9"
"XF86AudioRaiseVolume" = { action = "spawn $BIN_DIR/dawnshell-ctl osd vol up", repeat = true, allow_when_locked = true }
"XF86AudioLowerVolume" = { action = "spawn $BIN_DIR/dawnshell-ctl osd vol down", repeat = true, allow_when_locked = true }
"XF86AudioMute" = { action = "spawn $BIN_DIR/dawnshell-ctl osd vol mute", repeat = false, allow_when_locked = true }
"XF86MonBrightnessUp" = { action = "spawn $BIN_DIR/dawnshell-ctl osd brightness up", repeat = true, allow_when_locked = true }
"XF86MonBrightnessDown" = { action = "spawn $BIN_DIR/dawnshell-ctl osd brightness down", repeat = true, allow_when_locked = true }
EOF
    ok "Created $UMBRIEL_CFG"
elif ! grep -q "dawnshell-ctl" "$UMBRIEL_CFG"; then
    cp "$UMBRIEL_CFG" "${UMBRIEL_CFG}.bak"
    warn "Backed up existing config to ${UMBRIEL_CFG}.bak"
    cat >> "$UMBRIEL_CFG" <<EOF

# === DawnShell Keybinds ===
$TERM_BIND
"Mod" = { action = "spawn $BIN_DIR/dawnshell-ctl launcher", repeat = false }
"Mod+W" = { action = "spawn $BIN_DIR/dawnshell-ctl wallpaper", repeat = false }
"Alt+Tab" = { action = "spawn $BIN_DIR/dawnshell-ctl overview", repeat = false }
"Print" = { action = "spawn $BIN_DIR/dawnshell-ctl capture", repeat = false }
"Mod+Shift+S" = { action = "spawn $BIN_DIR/dawnshell-ctl capture", repeat = false }
"Mod+1" = "workspace-switch --index 1"
"Mod+2" = "workspace-switch --index 2"
"Mod+3" = "workspace-switch --index 3"
"Mod+4" = "workspace-switch --index 4"
"Mod+5" = "workspace-switch --index 5"
"Mod+6" = "workspace-switch --index 6"
"Mod+7" = "workspace-switch --index 7"
"Mod+8" = "workspace-switch --index 8"
"Mod+9" = "workspace-switch --index 9"
"Mod+Shift+1" = "window-move-to-workspace --index 1"
"Mod+Shift+2" = "window-move-to-workspace --index 2"
"Mod+Shift+3" = "window-move-to-workspace --index 3"
"Mod+Shift+4" = "window-move-to-workspace --index 4"
"Mod+Shift+5" = "window-move-to-workspace --index 5"
"Mod+Shift+6" = "window-move-to-workspace --index 6"
"Mod+Shift+7" = "window-move-to-workspace --index 7"
"Mod+Shift+8" = "window-move-to-workspace --index 8"
"Mod+Shift+9" = "window-move-to-workspace --index 9"
"XF86AudioRaiseVolume" = { action = "spawn $BIN_DIR/dawnshell-ctl osd vol up", repeat = true, allow_when_locked = true }
"XF86AudioLowerVolume" = { action = "spawn $BIN_DIR/dawnshell-ctl osd vol down", repeat = true, allow_when_locked = true }
"XF86AudioMute" = { action = "spawn $BIN_DIR/dawnshell-ctl osd vol mute", repeat = false, allow_when_locked = true }
"XF86MonBrightnessUp" = { action = "spawn $BIN_DIR/dawnshell-ctl osd brightness up", repeat = true, allow_when_locked = true }
"XF86MonBrightnessDown" = { action = "spawn $BIN_DIR/dawnshell-ctl osd brightness down", repeat = true, allow_when_locked = true }
EOF
    ok "Appended DawnShell keybinds to $UMBRIEL_CFG"
else
    ok "DawnShell keybinds already present in $UMBRIEL_CFG (skipped)."
fi


# Ikon + tema GTK ikut terpasang
if [ -d "$REPO_DIR/config/icons" ]; then
    mkdir -p "$HOME/.local/share/icons" "$HOME/.config/gtk-3.0" "$HOME/.config/gtk-4.0"
    cp -r "$REPO_DIR/config/icons/." "$HOME/.local/share/icons/"
    for d in gtk-3.0 gtk-4.0; do
        printf "[Settings]\ngtk-icon-theme-name=yet-another-monochrome-icon-set\ngtk-application-prefer-dark-theme=1\n" > "$HOME/.config/$d/settings.ini"
    done
    gtk-update-icon-cache -f "$HOME/.local/share/icons/yet-another-monochrome-icon-set" >/dev/null 2>&1 || true
    ok "Installed icon theme + GTK settings."
fi

if command -v umbriel >/dev/null 2>&1; then
    umbriel config validate -c "$UMBRIEL_CFG" || warn "Please review $UMBRIEL_CFG for any syntax issues."
fi

# 7. Register Wayland login session: Umbriel (DawnShell)
info "Installing Wayland session entry ($SESSION_FILE)..."
sudo tee "$SESSION_FILE" >/dev/null <<EOF
[Desktop Entry]
Name=Umbriel (DawnShell)
Comment=Umbriel Wayland Compositor with DawnShell
Exec=umbriel -s $BIN_DIR/dawnshell-ctl
Type=Application
DesktopNames=Umbriel
EOF
ok "Session entry registered."

# 8. Reload if Umbriel is currently running
if command -v umbriel >/dev/null 2>&1 && pgrep -x umbriel >/dev/null 2>&1; then
    umbriel msg config-reload >/dev/null 2>&1 || true
fi

echo ""
ok "DawnShell installation complete!"
echo "  • Distro:   $PKG_MGR"
echo "  • Terminal: $SELECTED_TERM"
echo "  • Binary:   $BIN_DIR/dawnshell"
echo "  • Control:  $BIN_DIR/dawnshell-ctl"
echo "  • Config:   $UMBRIEL_CFG"
echo "  • Session:  $SESSION_FILE"
echo ""
echo "Next steps:"
echo "  1. Log out and select 'Umbriel (DawnShell)' on your login screen."
echo "  2. Make sure ~/.local/bin (and ~/.cargo/bin) are in your PATH."
echo "  3. Or run right now in Umbriel: $BIN_DIR/dawnshell-ctl &"
