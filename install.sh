#!/usr/bin/env bash
set -euo pipefail

# ==============================================================================
# DawnShell v0.2.1 — Interactive Installer (Arch / CachyOS & Void Linux)
# Wayland Desktop Shell for Umbriel (GTK4 + gtk4-layer-shell + Cairo)
# ==============================================================================

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="$HOME/.local/bin"
FONT_DIR="$HOME/.local/share/fonts"
ICON_DIR="$HOME/.local/share/icons"
UMBRIEL_CFG_DIR="$HOME/.config/umbriel"
UMBRIEL_CFG="$UMBRIEL_CFG_DIR/config.toml"
DAWNSHELL_CFG_DIR="$HOME/.config/dawnshell"
SESSION_FILE="/usr/share/wayland-sessions/umbriel-dawnshell.desktop"
YAMIS_REPO="https://bitbucket.org/dirn-typo/yet-another-monochrome-icon-set.git"
YAMIS_NAME="yet-another-monochrome-icon-set"

# ANSI Colors
C_RST="\033[0m"
C_BOLD="\033[1m"
C_DIM="\033[2m"
C_ACC="\033[1;33m"
C_BLU="\033[1;34m"
C_CYN="\033[1;36m"
C_GRN="\033[1;32m"
C_RED="\033[1;31m"

info()  { printf "${C_BLU}[DawnShell]${C_RST} %s\n" "$1"; }
ok()    { printf "${C_GRN}[OK]${C_RST} %s\n" "$1"; }
warn()  { printf "${C_ACC}[WARN]${C_RST} %s\n" "$1"; }
fail()  { printf "${C_RED}[ERROR]${C_RST} %s\n" "$1"; exit 1; }
step()  { printf "\n${C_CYN}━━━ %s ━━━${C_RST}\n" "$1"; }

# ------------------------------------------------------------------------------
# 1. Deteksi Distro, AUR Helper, & Init System
# ------------------------------------------------------------------------------
PKG_MGR="unknown"
DISTRO_LABEL="Linux (Manual)"
if command -v pacman >/dev/null 2>&1; then
    PKG_MGR="pacman"
    DISTRO_LABEL="Arch / CachyOS (pacman)"
elif command -v xbps-install >/dev/null 2>&1; then
    PKG_MGR="xbps"
    DISTRO_LABEL="Void Linux (xbps)"
fi

AUR_HELPER="none"
if [ "$PKG_MGR" = "pacman" ]; then
    if command -v paru >/dev/null 2>&1; then
        AUR_HELPER="paru"
    elif command -v yay >/dev/null 2>&1; then
        AUR_HELPER="yay"
    fi
fi

INIT_SYS="unknown"
if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
    INIT_SYS="systemd"
elif [ -d /etc/sv ] && [ -d /var/service ]; then
    INIT_SYS="runit"
fi

# ------------------------------------------------------------------------------
# 2. Default Pilihan Instalasi (dapat diubah di menu interaktif atau via env/flag)
# ------------------------------------------------------------------------------
SELECTED_TERM="${TERM_CHOICE:-kitty}"          # kitty | alacritty | foot | wezterm | skip
CFG_CHOICE="${CONFIG_CHOICE:-full}"            # full | keep | minimal | skip
WIDGET_PRESET="${WIDGET_PRESET:-dashboard}"    # dashboard | minimal | keep
ICON_CHOICE="${ICON_CHOICE:-yamis}"            # yamis | papirus | adwaita | skip

OPT_FONTS="${OPT_FONTS:-1}"                    # Red Hat Display, Ubuntu, Spline Sans Mono, JetBrainsMono Nerd, Noto CJK & Emoji
OPT_RUSTYFILES="${OPT_RUSTYFILES:-1}"          # File manager rustyfiles
OPT_EASYEFFECTS="${OPT_EASYEFFECTS:-1}"        # EasyEffects + LSP plugins (10-band EQ)
OPT_CAPTURE_PRO="${OPT_CAPTURE_PRO:-1}"        # wf-recorder, satty, tesseract OCR, zbar QR
OPT_MATUGEN="${OPT_MATUGEN:-1}"                # Dynamic wallpaper color theme
OPT_FASTFETCH="${OPT_FASTFETCH:-1}"            # Terminal fetch synced with Settings
OPT_CLOUD="${OPT_CLOUD:-1}"                    # rclone (Google Drive / Nextcloud / Dropbox)
OPT_WARP="${OPT_WARP:-0}"                      # Cloudflare WARP (opsional, default OFF)
OPT_NOTIFY="${OPT_NOTIFY:-1}"                  # mako + libnotify + xdg-desktop-portal-gtk
OPT_SESSION="${OPT_SESSION:-1}"                # Wayland session entry + system services

NON_INTERACTIVE=0
CHECK_ONLY=0

apply_preset_full() {
    SELECTED_TERM="kitty"
    CFG_CHOICE="full"
    WIDGET_PRESET="dashboard"
    ICON_CHOICE="yamis"
    OPT_FONTS=1
    OPT_RUSTYFILES=1
    OPT_EASYEFFECTS=1
    OPT_CAPTURE_PRO=1
    OPT_MATUGEN=1
    OPT_FASTFETCH=1
    OPT_CLOUD=1
    OPT_WARP=0
    OPT_NOTIFY=1
    OPT_SESSION=1
}

apply_preset_minimal() {
    SELECTED_TERM="kitty"
    CFG_CHOICE="minimal"
    WIDGET_PRESET="minimal"
    ICON_CHOICE="yamis"
    OPT_FONTS=1
    OPT_RUSTYFILES=1
    OPT_EASYEFFECTS=0
    OPT_CAPTURE_PRO=0
    OPT_MATUGEN=0
    OPT_FASTFETCH=0
    OPT_CLOUD=0
    OPT_WARP=0
    OPT_NOTIFY=1
    OPT_SESSION=1
}

show_help() {
    cat <<'EOF'
DawnShell Interactive Installer (Arch / CachyOS & Void Linux)

Pemakaian:
  ./install.sh              Buka menu interaktif lengkap sebelum instalasi
  ./install.sh --check      Cek status dependensi, font, & ikon saat ini (tanpa instal)
  ./install.sh --full       Instalasi otomatis profil Lengkap (tanpa menu)
  ./install.sh --minimal    Instalasi otomatis profil Minimal ringan (tanpa menu)
  ./install.sh --yes        Jalankan langsung dengan opsi saat ini (non-interaktif)
  ./install.sh --help       Tampilkan bantuan ini

Variabel lingkungan opsional:
  TERM_CHOICE=kitty|alacritty|foot|wezterm|skip
  CONFIG_CHOICE=full|keep|minimal|skip
  WIDGET_PRESET=dashboard|minimal|keep
  ICON_CHOICE=yamis|papirus|adwaita|skip
  CARGO_BUILD_JOBS=2
EOF
}

for arg in "$@"; do
    case "$arg" in
        --help|-h)    show_help; exit 0 ;;
        --check|-c)   CHECK_ONLY=1 ;;
        --yes|-y)     NON_INTERACTIVE=1 ;;
        --full)       apply_preset_full; NON_INTERACTIVE=1 ;;
        --minimal)    apply_preset_minimal; NON_INTERACTIVE=1 ;;
        *)            warn "Argumen tidak dikenal: $arg (abaikan, lihat --help)" ;;
    esac
done

# ------------------------------------------------------------------------------
# 3. Helper TUI & Cek Status Sistem
# ------------------------------------------------------------------------------
box_mark() {
    if [ "$1" = "1" ]; then
        printf "${C_GRN}[x]${C_RST}"
    else
        printf "${C_DIM}[ ]${C_RST}"
    fi
}

toggle_var() {
    local name="$1"
    if [ "${!name}" = "1" ]; then
        printf -v "$name" "0"
    else
        printf -v "$name" "1"
    fi
}

cycle_term() {
    case "$SELECTED_TERM" in
        kitty)     SELECTED_TERM="alacritty" ;;
        alacritty) SELECTED_TERM="foot" ;;
        foot)      SELECTED_TERM="wezterm" ;;
        wezterm)   SELECTED_TERM="skip" ;;
        *)         SELECTED_TERM="kitty" ;;
    esac
}

cycle_cfg() {
    case "$CFG_CHOICE" in
        full)    CFG_CHOICE="keep" ;;
        keep)    CFG_CHOICE="minimal" ;;
        minimal) CFG_CHOICE="skip" ;;
        *)       CFG_CHOICE="full" ;;
    esac
}

cycle_widgets() {
    case "$WIDGET_PRESET" in
        dashboard) WIDGET_PRESET="minimal" ;;
        minimal)   WIDGET_PRESET="keep" ;;
        *)         WIDGET_PRESET="dashboard" ;;
    esac
}

cycle_icons() {
    case "$ICON_CHOICE" in
        yamis)   ICON_CHOICE="papirus" ;;
        papirus) ICON_CHOICE="adwaita" ;;
        adwaita) ICON_CHOICE="skip" ;;
        *)       ICON_CHOICE="yamis" ;;
    esac
}

term_label() {
    case "$SELECTED_TERM" in
        kitty)     echo "kitty (rekomendasi - sinkron tema)" ;;
        alacritty) echo "alacritty" ;;
        foot)      echo "foot (ringan Wayland)" ;;
        wezterm)   echo "wezterm" ;;
        *)         echo "Lewati (jangan instal terminal)" ;;
    esac
}

cfg_label() {
    case "$CFG_CHOICE" in
        full)    echo "Upgrade Penuh (keybind DawnShell + backup)" ;;
        keep)    echo "Update Dekorasi (pertahankan keybind lama)" ;;
        minimal) echo "Minimal Ringan (blur ringan, scale 1.0)" ;;
        *)       echo "Lewati (jangan ubah config Umbriel)" ;;
    esac
}

widget_label() {
    case "$WIDGET_PRESET" in
        dashboard) echo "Dashboard Lengkap (9 widget + Lirik Aeri)" ;;
        minimal)   echo "Minimal (Jam, System Hub, Baterai)" ;;
        *)         echo "Pertahankan susunan widget yang ada" ;;
    esac
}

icon_label() {
    case "$ICON_CHOICE" in
        yamis)   echo "YAMIS Monochrome + Papirus + Adwaita" ;;
        papirus) echo "Papirus + Adwaita" ;;
        adwaita) echo "Adwaita bawaan GTK4 saja" ;;
        *)       echo "Lewati pemasangan ikon" ;;
    esac
}

check_cmd() {
    local label="$1" bin="$2"
    if command -v "$bin" >/dev/null 2>&1; then
        printf "  ${C_GRN}✓${C_RST} %-26s ${C_DIM}(%s)${C_RST}\n" "$label" "$(command -v "$bin")"
    else
        printf "  ${C_ACC}✗${C_RST} %-26s ${C_DIM}(belum terpasang)${C_RST}\n" "$label"
    fi
}

has_font() {
    local query="$1"
    command -v fc-list >/dev/null 2>&1 || return 1
    local families
    families="$(fc-list : family 2>/dev/null || true)"
    grep -qi "$query" <<< "$families"
}

check_font() {
    local label="$1" query="$2"
    if has_font "$query"; then
        printf "  ${C_GRN}✓${C_RST} Font %-21s ${C_DIM}(terpasang)${C_RST}\n" "$label"
    else
        printf "  ${C_ACC}✗${C_RST} Font %-21s ${C_DIM}(akan diinstal)${C_RST}\n" "$label"
    fi
}

show_system_check() {
    echo ""
    printf "${C_CYN}╔══════════════════════════════════════════════════════════════════╗${C_RST}\n"
    printf "${C_CYN}║${C_RST}  ${C_BOLD}Status Kesiapan Sistem - DawnShell v0.2.1${C_RST}                       ${C_CYN}║${C_RST}\n"
    printf "${C_CYN}╚══════════════════════════════════════════════════════════════════╝${C_RST}\n"
    printf "  Distro: ${C_BOLD}%s${C_RST}  |  AUR: ${C_BOLD}%s${C_RST}  |  Init: ${C_BOLD}%s${C_RST}\n\n" "$DISTRO_LABEL" "$AUR_HELPER" "$INIT_SYS"

    printf "${C_BOLD}Inti Shell & Build:${C_RST}\n"
    check_cmd "Rust / Cargo" cargo
    check_cmd "Umbriel Compositor" umbriel
    check_cmd "WirePlumber (wpctl)" wpctl
    check_cmd "PipeWire Pulse (pactl)" pactl
    check_cmd "NetworkManager (nmcli)" nmcli
    check_cmd "Bluetooth (bluetoothctl)" bluetoothctl
    check_cmd "Power Profiles" powerprofilesctl
    check_cmd "Brightness (brightnessctl)" brightnessctl
    check_cmd "Night Light (wlsunset)" wlsunset
    check_cmd "Clipboard (wl-copy)" wl-copy
    check_cmd "Screenshot (grim)" grim
    check_cmd "FFmpeg (Live Wallpaper)" ffmpeg

    printf "\n${C_BOLD}Tipografi & Ikon DawnShell:${C_RST}\n"
    check_font "Red Hat Display" "Red Hat Display"
    check_font "Ubuntu" "Ubuntu"
    check_font "Spline Sans Mono" "Spline Sans Mono"
    check_font "JetBrainsMono Nerd" "JetBrainsMono"
    check_font "Noto Sans CJK" "Noto Sans CJK"
    if [ -d "$ICON_DIR/$YAMIS_NAME" ] || [ -d "/usr/share/icons/$YAMIS_NAME" ]; then
        printf "  ${C_GRN}✓${C_RST} %-26s ${C_DIM}(terpasang)${C_RST}\n" "Ikon YAMIS Monochrome"
    else
        printf "  ${C_ACC}✗${C_RST} %-26s ${C_DIM}(akan diinstal)${C_RST}\n" "Ikon YAMIS Monochrome"
    fi

    printf "\n${C_BOLD}Modul Opsional:${C_RST}\n"
    check_cmd "RustyFiles" rustyfiles
    check_cmd "EasyEffects (10-band EQ)" easyeffects
    check_cmd "wf-recorder (Rekam Layar)" wf-recorder
    check_cmd "Satty (Anotasi)" satty
    check_cmd "Tesseract (OCR)" tesseract
    check_cmd "ZBar (QR Scanner)" zbarimg
    check_cmd "Matugen (Tema Wallpaper)" matugen
    check_cmd "Fastfetch" fastfetch
    check_cmd "rclone (Cloud Backup)" rclone
    check_cmd "Cloudflare WARP" warp-cli
    echo ""
}

if [ "$CHECK_ONLY" -eq 1 ]; then
    show_system_check
    exit 0
fi

# ------------------------------------------------------------------------------
# 4. Menu Interaktif Utama Sebelum Instalasi
# ------------------------------------------------------------------------------
run_interactive_menu() {
    while true; do
        clear 2>/dev/null || true
        printf "${C_CYN}╔══════════════════════════════════════════════════════════════════╗${C_RST}\n"
        printf "${C_CYN}║${C_RST}         ${C_BOLD}DawnShell v0.2.1 - Installer Interaktif${C_RST}                  ${C_CYN}║${C_RST}\n"
        printf "${C_CYN}║${C_RST}  ${C_DIM}%-62s${C_RST}  ${C_CYN}║${C_RST}\n" "Distro: $DISTRO_LABEL | AUR: $AUR_HELPER | Init: $INIT_SYS"
        printf "${C_CYN}╠══════════════════════════════════════════════════════════════════╣${C_RST}\n"
        printf "${C_CYN}║${C_RST}  ${C_ACC}PENGATURAN UTAMA${C_RST} ${C_DIM}(tekan 1-4 untuk ganti pilihan)${C_RST}                ${C_CYN}║${C_RST}\n"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[1]${C_RST} Terminal      : ${C_GRN}%-42s${C_RST} ${C_CYN}║${C_RST}\n" "$(term_label | cut -c1-42)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[2]${C_RST} Config Umbriel: ${C_GRN}%-42s${C_RST} ${C_CYN}║${C_RST}\n" "$(cfg_label | cut -c1-42)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[3]${C_RST} Preset Widget : ${C_GRN}%-42s${C_RST} ${C_CYN}║${C_RST}\n" "$(widget_label | cut -c1-42)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[4]${C_RST} Tema Ikon     : ${C_GRN}%-42s${C_RST} ${C_CYN}║${C_RST}\n" "$(icon_label | cut -c1-42)"
        printf "${C_CYN}╠══════════════════════════════════════════════════════════════════╣${C_RST}\n"
        printf "${C_CYN}║${C_RST}  ${C_ACC}PAKET & FITUR${C_RST} ${C_DIM}(tekan 5-9 / a-e untuk aktif/nonaktif)${C_RST}            ${C_CYN}║${C_RST}\n"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[5]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_FONTS")" "Font Lengkap (Red Hat, Ubuntu, Spline, Nerd, CJK)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[6]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_RUSTYFILES")" "File Manager RustyFiles"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[7]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_EASYEFFECTS")" "Audio Equalizer (EasyEffects + LSP Plugins)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[8]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_CAPTURE_PRO")" "Capture Pro (wf-recorder, satty, OCR, QR)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[9]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_MATUGEN")" "Matugen (Tema Warna Dinamis dari Wallpaper)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[a]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_FASTFETCH")" "Fastfetch (sinkron profil terminal)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[b]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_CLOUD")" "Cloud Backup (rclone: GDrive/Nextcloud/Dropbox)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[c]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_WARP")" "Cloudflare WARP VPN (warp-cli, opsional)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[d]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_NOTIFY")" "Notifikasi & Portal (mako, libnotify, portal-gtk)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[e]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_SESSION")" "Sesi Login Wayland + Aktifkan Service Sistem"
        printf "${C_CYN}╠══════════════════════════════════════════════════════════════════╣${C_RST}\n"
        printf "${C_CYN}║${C_RST}  ${C_BOLD}[F]${C_RST} Preset Penuh   ${C_BOLD}[M]${C_RST} Preset Minimal   ${C_BOLD}[I]${C_RST} Cek Status Sistem   ${C_CYN}║${C_RST}\n"
        printf "${C_CYN}║${C_RST}  ${C_GRN}${C_BOLD}[S] Mulai Instalasi${C_RST}                           ${C_RED}${C_BOLD}[Q] Batal${C_RST}         ${C_CYN}║${C_RST}\n"
        printf "${C_CYN}╚══════════════════════════════════════════════════════════════════╝${C_RST}\n"

        read -rp "Pilih menu [1-9, a-e, F, M, I, S, Q]: " choice < /dev/tty || choice="q"
        case "$choice" in
            1)     cycle_term ;;
            2)     cycle_cfg ;;
            3)     cycle_widgets ;;
            4)     cycle_icons ;;
            5)     toggle_var OPT_FONTS ;;
            6)     toggle_var OPT_RUSTYFILES ;;
            7)     toggle_var OPT_EASYEFFECTS ;;
            8)     toggle_var OPT_CAPTURE_PRO ;;
            9)     toggle_var OPT_MATUGEN ;;
            a|A)   toggle_var OPT_FASTFETCH ;;
            b|B)   toggle_var OPT_CLOUD ;;
            c|C)   toggle_var OPT_WARP ;;
            d|D)   toggle_var OPT_NOTIFY ;;
            e|E)   toggle_var OPT_SESSION ;;
            f|F)   apply_preset_full ;;
            m|M)   apply_preset_minimal ;;
            i|I)   show_system_check; read -rp "Tekan Enter untuk kembali ke menu..." _ < /dev/tty || true ;;
            s|S|"")
                echo ""
                printf "${C_BOLD}Ringkasan sebelum instalasi:${C_RST}\n"
                echo "  • Distro         : $DISTRO_LABEL"
                echo "  • Terminal       : $(term_label)"
                echo "  • Config Umbriel : $(cfg_label)"
                echo "  • Preset Widget  : $(widget_label)"
                echo "  • Tema Ikon      : $(icon_label)"
                echo "  • Font Lengkap   : $([ "$OPT_FONTS" = "1" ] && echo "Ya (Red Hat Display, Ubuntu, Spline Mono, Nerd, CJK)" || echo "Tidak")"
                echo "  • Fitur Tambahan : RustyFiles=$OPT_RUSTYFILES EQ=$OPT_EASYEFFECTS CapturePro=$OPT_CAPTURE_PRO Matugen=$OPT_MATUGEN Fastfetch=$OPT_FASTFETCH Cloud=$OPT_CLOUD WARP=$OPT_WARP"
                echo ""
                read -rp "Lanjutkan instalasi sekarang? [Y/n]: " confirm < /dev/tty || confirm="y"
                case "${confirm:-y}" in
                    y|Y|yes|YES) break ;;
                    *) continue ;;
                esac
                ;;
            q|Q)
                info "Instalasi dibatalkan oleh pengguna."
                exit 0
                ;;
        esac
    done
}

if [ "$NON_INTERACTIVE" -eq 0 ] && [ -t 0 ]; then
    run_interactive_menu
else
    info "Mode non-interaktif aktif (Terminal=$SELECTED_TERM, Config=$CFG_CHOICE, Widget=$WIDGET_PRESET, Ikon=$ICON_CHOICE)."
fi

# ------------------------------------------------------------------------------
# 5. Helper Pemasangan Paket Lintas Distro
# ------------------------------------------------------------------------------
aur_install() {
    if [ "$AUR_HELPER" = "paru" ]; then
        paru -S --needed --noconfirm "$@"
    elif [ "$AUR_HELPER" = "yay" ]; then
        yay -S --needed --noconfirm "$@"
    else
        return 1
    fi
}

install_pkg_optional() {
    local arch_pkg="$1" void_pkg="$2" label="$3"
    local pkgs=()
    if [ "$PKG_MGR" = "pacman" ] && [ -n "$arch_pkg" ]; then
        read -ra pkgs <<< "$arch_pkg"
        sudo pacman -S --needed --noconfirm "${pkgs[@]}" 2>/dev/null \
            || aur_install "${pkgs[@]}" 2>/dev/null \
            || warn "Paket opsional '$label' ($arch_pkg) belum tersedia di repo/AUR - dilewati."
    elif [ "$PKG_MGR" = "xbps" ] && [ -n "$void_pkg" ]; then
        read -ra pkgs <<< "$void_pkg"
        sudo xbps-install -y "${pkgs[@]}" 2>/dev/null \
            || warn "Paket opsional '$label' ($void_pkg) belum tersedia di XBPS - dilewati."
    fi
}

# ------------------------------------------------------------------------------
# 6. Pasang Dependensi Inti Shell
# ------------------------------------------------------------------------------
step "1/8 Dependensi Inti Sistem & GTK4"

if [ "$PKG_MGR" = "pacman" ]; then
    info "Memasang paket wajib DawnShell via pacman..."
    sudo pacman -Syu --needed --noconfirm \
        git base-devel pkgconf rust curl gzip tar xz openssl python sqlite util-linux fontconfig xdg-utils \
        gtk4 gtk4-layer-shell gdk-pixbuf2 librsvg \
        pipewire pipewire-pulse wireplumber libnotify \
        ffmpeg gst-plugins-base gst-plugins-good gst-libav grim slurp wl-clipboard brightnessctl \
        networkmanager bluez bluez-utils power-profiles-daemon wlsunset \
        xdg-desktop-portal xdg-desktop-portal-gtk \
        adwaita-icon-theme hicolor-icon-theme \
        || fail "Gagal memasang paket wajib pacman. Periksa koneksi/mirror Anda."

    if [ "$SELECTED_TERM" != "skip" ]; then
        info "Memasang terminal '$SELECTED_TERM'..."
        sudo pacman -S --needed --noconfirm "$SELECTED_TERM" || warn "Gagal memasang terminal '$SELECTED_TERM'."
    fi
elif [ "$PKG_MGR" = "xbps" ]; then
    info "Memasang paket wajib DawnShell via xbps-install (Void Linux)..."
    sudo xbps-install -Sy \
        git base-devel pkg-config rust cargo curl gzip tar xz openssl python3 sqlite util-linux fontconfig xdg-utils \
        gtk4-devel gtk4-layer-shell-devel librsvg-devel \
        pipewire wireplumber pulseaudio-utils libnotify \
        ffmpeg gst-plugins-base1 gst-plugins-good1 gst-libav grim slurp wl-clipboard brightnessctl \
        NetworkManager bluez power-profiles-daemon wlsunset elogind \
        xdg-desktop-portal xdg-desktop-portal-gtk \
        adwaita-icon-theme hicolor-icon-theme \
        || warn "Sebagian paket XBPS tidak ditemukan; proses dilanjutkan..."

    if [ "$SELECTED_TERM" != "skip" ]; then
        info "Memasang terminal '$SELECTED_TERM'..."
        sudo xbps-install -y "$SELECTED_TERM" || warn "Gagal memasang terminal '$SELECTED_TERM'."
    fi
else
    warn "Package manager (pacman/xbps) tidak terdeteksi. Pastikan gtk4, gtk4-layer-shell, rust/cargo, pipewire, wireplumber, ffmpeg, grim, slurp, wl-clipboard, dan nmcli sudah terpasang."
fi

# ------------------------------------------------------------------------------
# 7. Pasang Paket Fitur Opsional Sesuai Pilihan Menu
# ------------------------------------------------------------------------------
step "2/8 Komponen & Modul Tambahan"

if [ "$OPT_NOTIFY" = "1" ]; then
    if ! command -v mako >/dev/null 2>&1 && ! command -v dunst >/dev/null 2>&1; then
        install_pkg_optional "mako" "mako" "Notification Daemon (mako)"
    else
        ok "Notification daemon sudah tersedia."
    fi
fi

if [ "$OPT_EASYEFFECTS" = "1" ]; then
    info "Memasang EasyEffects + LSP Plugins (10-band EQ)..."
    install_pkg_optional "easyeffects lsp-plugins" "easyeffects lsp-plugins" "EasyEffects EQ"
fi

if [ "$OPT_CAPTURE_PRO" = "1" ]; then
    info "Memasang Capture Pro (wf-recorder, satty, OCR tesseract, QR zbar)..."
    install_pkg_optional "wf-recorder" "wf-recorder" "wf-recorder"
    install_pkg_optional "satty" "satty" "satty"
    install_pkg_optional "tesseract tesseract-data-eng tesseract-data-ind" "tesseract-ocr" "Tesseract OCR"
    install_pkg_optional "zbar" "zbar" "ZBar QR Scanner"
fi

if [ "$OPT_MATUGEN" = "1" ]; then
    if command -v matugen >/dev/null 2>&1; then
        ok "matugen sudah terpasang: $(command -v matugen)"
    else
        info "Memasang Matugen (tema warna dinamis dari wallpaper)..."
        if [ "$PKG_MGR" = "pacman" ]; then
            sudo pacman -S --needed --noconfirm matugen 2>/dev/null \
                || aur_install matugen-bin 2>/dev/null \
                || aur_install matugen 2>/dev/null \
                || cargo install matugen --locked 2>/dev/null \
                || warn "Gagal memasang matugen otomatis (tema preset tetap berjalan normal)."
        elif [ "$PKG_MGR" = "xbps" ]; then
            sudo xbps-install -y matugen 2>/dev/null \
                || cargo install matugen --locked 2>/dev/null \
                || warn "Gagal memasang matugen otomatis."
        fi
    fi
fi

if [ "$OPT_FASTFETCH" = "1" ]; then
    install_pkg_optional "fastfetch" "fastfetch" "Fastfetch"
fi

if [ "$OPT_CLOUD" = "1" ]; then
    install_pkg_optional "rclone" "rclone" "rclone (Cloud Backup)"
fi

if [ "$OPT_WARP" = "1" ]; then
    if ! command -v warp-cli >/dev/null 2>&1; then
        if [ "$PKG_MGR" = "pacman" ]; then
            aur_install cloudflare-warp-bin || warn "Gagal memasang cloudflare-warp-bin (butuh AUR helper paru/yay)."
        else
            warn "Cloudflare WARP perlu dipasang manual di distro non-Arch."
        fi
    else
        ok "warp-cli sudah terpasang."
    fi
fi

if [ "$OPT_RUSTYFILES" = "1" ]; then
    if command -v rustyfiles >/dev/null 2>&1; then
        ok "rustyfiles sudah terpasang: $(command -v rustyfiles)"
    else
        info "Memasang File Manager RustyFiles..."
        RF_OK=0
        if [ "$PKG_MGR" = "pacman" ]; then
            (sudo pacman -S --needed --noconfirm rustyfiles 2>/dev/null || aur_install rustyfiles 2>/dev/null) && RF_OK=1
        elif [ "$PKG_MGR" = "xbps" ]; then
            sudo xbps-install -y rustyfiles 2>/dev/null && RF_OK=1
        fi
        if [ "$RF_OK" -eq 0 ]; then
            (cargo install rustyfiles --locked 2>/dev/null || cargo install rustyfiles 2>/dev/null) && RF_OK=1 || true
        fi
        [ "$RF_OK" -eq 1 ] && ok "rustyfiles terpasang." || warn "rustyfiles gagal dipasang otomatis; bisa dipasang manual nanti."
    fi
fi

# ------------------------------------------------------------------------------
# 8. Font Tipografi Lengkap DawnShell
# ------------------------------------------------------------------------------
step "3/8 Tipografi & Font Lengkap"

if [ "$OPT_FONTS" = "1" ]; then
    if [ "$PKG_MGR" = "pacman" ]; then
        info "Memasang paket font Ubuntu, JetBrainsMono Nerd, Noto CJK & Emoji..."
        sudo pacman -S --needed --noconfirm \
            ttf-ubuntu-font-family ttf-jetbrains-mono-nerd noto-fonts noto-fonts-cjk noto-fonts-emoji \
            || warn "Sebagian paket font pacman tidak ditemukan."
    elif [ "$PKG_MGR" = "xbps" ]; then
        info "Memasang paket font Noto CJK & Emoji via XBPS..."
        sudo xbps-install -y noto-fonts-ttf noto-fonts-cjk noto-fonts-emoji font-ubuntu-ttf 2>/dev/null \
            || warn "Sebagian paket font XBPS tidak ditemukan; fallback Google Fonts tetap dipasang."
    fi

    # Pasang Red Hat Display & Spline Sans Mono (Variable TTF resmi Google Fonts)
    mkdir -p "$FONT_DIR/redhat-display" "$FONT_DIR/spline-sans-mono"
    dl_font() {
        local url="$1" dest="$2"
        if [ ! -s "$dest" ]; then
            curl -fsSL --max-time 15 "$url" -o "$dest" || warn "Gagal mengunduh font: $(basename "$dest")"
        fi
    }
    info "Memastikan Red Hat Display & Spline Sans Mono terpasang di $FONT_DIR..."
    dl_font "https://raw.githubusercontent.com/google/fonts/main/ofl/redhatdisplay/RedHatDisplay%5Bwght%5D.ttf" \
            "$FONT_DIR/redhat-display/RedHatDisplay-Variable.ttf"
    dl_font "https://raw.githubusercontent.com/google/fonts/main/ofl/redhatdisplay/RedHatDisplay-Italic%5Bwght%5D.ttf" \
            "$FONT_DIR/redhat-display/RedHatDisplay-Italic-Variable.ttf"
    dl_font "https://raw.githubusercontent.com/google/fonts/main/ofl/splinesansmono/SplineSansMono%5Bwght%5D.ttf" \
            "$FONT_DIR/spline-sans-mono/SplineSansMono-Variable.ttf"
    dl_font "https://raw.githubusercontent.com/google/fonts/main/ofl/splinesansmono/SplineSansMono-Italic%5Bwght%5D.ttf" \
            "$FONT_DIR/spline-sans-mono/SplineSansMono-Italic-Variable.ttf"

    # Fallback JetBrainsMono Nerd Font untuk Void Linux / sistem tanpa paket AUR
    if ! has_font "JetBrainsMono"; then
        info "Mengunduh JetBrainsMono Nerd Font ke $FONT_DIR/jetbrains-mono-nerd..."
        mkdir -p "$FONT_DIR/jetbrains-mono-nerd"
        if command -v tar >/dev/null 2>&1; then
            curl -fsSL --max-time 30 \
                "https://github.com/ryanoasis/nerd-fonts/releases/latest/download/JetBrainsMono.tar.xz" \
                -o /tmp/dawnshell-jbm.tar.xz 2>/dev/null \
                && tar -xf /tmp/dawnshell-jbm.tar.xz -C "$FONT_DIR/jetbrains-mono-nerd" --wildcards '*.ttf' 2>/dev/null \
                || warn "Gagal mengunduh fallback JetBrainsMono Nerd Font."
            rm -f /tmp/dawnshell-jbm.tar.xz
        fi
    fi

    fc-cache -f "$FONT_DIR" >/dev/null 2>&1 || true
    ok "Seluruh font tipografi DawnShell siap (Red Hat Display, Ubuntu, Spline Sans Mono, Nerd, CJK)."
else
    info "Pemasangan font dilewati sesuai pilihan menu."
fi

# ------------------------------------------------------------------------------
# 9. Tema Ikon & Konfigurasi GTK3/GTK4
# ------------------------------------------------------------------------------
step "4/8 Tema Ikon & GTK3/GTK4"

if [ "$ICON_CHOICE" != "skip" ]; then
    mkdir -p "$ICON_DIR" "$HOME/.config/gtk-3.0" "$HOME/.config/gtk-4.0"

    if [ "$ICON_CHOICE" = "yamis" ] || [ "$ICON_CHOICE" = "papirus" ]; then
        install_pkg_optional "papirus-icon-theme" "papirus-icon-theme" "Papirus Icon Theme"
    fi

    GTK_ICON_NAME="Adwaita"
    if [ "$ICON_CHOICE" = "yamis" ]; then
        if [ -d "$REPO_DIR/config/icons/$YAMIS_NAME" ]; then
            info "Menyalin paket ikon YAMIS lokal ke $ICON_DIR..."
            cp -r "$REPO_DIR/config/icons/$YAMIS_NAME" "$ICON_DIR/"
        elif [ ! -d "$ICON_DIR/$YAMIS_NAME" ]; then
            info "Mengkloning YAMIS Monochrome Icon Set ke $ICON_DIR/$YAMIS_NAME..."
            git clone --depth 1 "$YAMIS_REPO" "$ICON_DIR/$YAMIS_NAME" \
                || warn "Gagal clone YAMIS; fallback ke Papirus/Adwaita."
        else
            ok "Ikon YAMIS sudah ada di $ICON_DIR/$YAMIS_NAME."
        fi
        if [ -d "$ICON_DIR/$YAMIS_NAME" ]; then
            GTK_ICON_NAME="$YAMIS_NAME"
            gtk-update-icon-cache -f "$ICON_DIR/$YAMIS_NAME" >/dev/null 2>&1 || true
        elif [ -d "/usr/share/icons/Papirus-Dark" ]; then
            GTK_ICON_NAME="Papirus-Dark"
        fi
    elif [ "$ICON_CHOICE" = "papirus" ] && [ -d "/usr/share/icons/Papirus-Dark" ]; then
        GTK_ICON_NAME="Papirus-Dark"
    fi

    for d in gtk-3.0 gtk-4.0; do
        cat > "$HOME/.config/$d/settings.ini" <<EOF
[Settings]
gtk-icon-theme-name=$GTK_ICON_NAME
gtk-font-name=Ubuntu 10
gtk-application-prefer-dark-theme=1
EOF
    done
    if command -v gsettings >/dev/null 2>&1; then
        gsettings set org.gnome.desktop.interface icon-theme "$GTK_ICON_NAME" 2>/dev/null || true
        gsettings set org.gnome.desktop.interface font-name "Ubuntu 10" 2>/dev/null || true
        gsettings set org.gnome.desktop.interface color-scheme "prefer-dark" 2>/dev/null || true
    fi
    ok "Tema ikon aktif: $GTK_ICON_NAME (GTK3, GTK4, & gsettings disinkronkan)."
else
    info "Pemasangan tema ikon dilewati."
fi

# ------------------------------------------------------------------------------
# 10. Cek / Pasang Compositor Umbriel
# ------------------------------------------------------------------------------
step "5/8 Compositor Wayland Umbriel"

if command -v umbriel >/dev/null 2>&1; then
    ok "Umbriel compositor terdeteksi: $(command -v umbriel)"
else
    if [ "$PKG_MGR" = "pacman" ]; then
        info "Umbriel belum terpasang. Mencoba memasang via AUR ($AUR_HELPER)..."
        aur_install umbriel || warn "Tidak dapat memasang 'umbriel' otomatis. Pasang manual sebelum masuk sesi Wayland."
    else
        warn "Umbriel belum terpasang. Di Void Linux, build/pasang 'umbriel' secara manual terlebih dahulu."
    fi
fi

# ------------------------------------------------------------------------------
# 11. Build Release DawnShell & Pasang Binary
# ------------------------------------------------------------------------------
step "6/8 Build DawnShell (Release) & Pemasangan Binary"

cd "$REPO_DIR"
info "Menjalankan cargo build --release (CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2})..."
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release
ok "Build release selesai."

mkdir -p "$BIN_DIR"
install -m 755 "$REPO_DIR/target/release/dawnshell" "$BIN_DIR/dawnshell"
cat > "$BIN_DIR/dawnshell-ctl" <<'EOF'
#!/bin/sh
exec "$HOME/.local/bin/dawnshell" "$@"
EOF
chmod 755 "$BIN_DIR/dawnshell-ctl"
ok "Terpasang: $BIN_DIR/dawnshell dan $BIN_DIR/dawnshell-ctl"

# Hentikan instance lama agar binary baru aktif saat reload
pkill -x dawnshell 2>/dev/null || true

# ------------------------------------------------------------------------------
# 12. Konfigurasi Umbriel, Settings DawnShell, & Preset Desktop Widgets
# ------------------------------------------------------------------------------
step "7/8 Konfigurasi Umbriel & Preset Widget"

mkdir -p "$UMBRIEL_CFG_DIR" "$DAWNSHELL_CFG_DIR" "$DAWNSHELL_CFG_DIR/icons"

TERM_BIND=""
if [ "$SELECTED_TERM" != "skip" ]; then
    TERM_BIND="\"Mod+Return\" = { action = \"spawn $SELECTED_TERM\", repeat = false }"
fi

if [ "$CFG_CHOICE" != "skip" ]; then
    if [ -f "$REPO_DIR/config/umbriel.toml" ]; then
        [ -f "$UMBRIEL_CFG" ] && cp "$UMBRIEL_CFG" "${UMBRIEL_CFG}.bak-$(date +%s)"
        if [ "$CFG_CHOICE" = "keep" ] && [ -f "$UMBRIEL_CFG" ] && grep -q "^\[keybinds\]" "$UMBRIEL_CFG"; then
            python3 - "$REPO_DIR/config/umbriel.toml" "$UMBRIEL_CFG" "$HOME" <<'PYEOF'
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
PYEOF
            ok "Config Umbriel diperbarui, keybind lama dipertahankan."
        else
            sed "s|__HOME__|$HOME|g" "$REPO_DIR/config/umbriel.toml" > "$UMBRIEL_CFG"
            if [ "$SELECTED_TERM" != "skip" ] && [ "$SELECTED_TERM" != "kitty" ]; then
                sed -i "s|spawn kitty|spawn $SELECTED_TERM|g" "$UMBRIEL_CFG"
            fi
            ok "Config Umbriel penuh terpasang ($UMBRIEL_CFG)."
        fi

        if [ "$CFG_CHOICE" != "keep" ] || [ ! -f "$DAWNSHELL_CFG_DIR/settings.json" ]; then
            if [ -f "$REPO_DIR/config/settings.json" ]; then
                cp "$REPO_DIR/config/settings.json" "$DAWNSHELL_CFG_DIR/settings.json"
                python3 - "$DAWNSHELL_CFG_DIR/settings.json" "$SELECTED_TERM" "$ICON_CHOICE" "$OPT_MATUGEN" "$OPT_FASTFETCH" <<'PYEOF_SYNC'
import json, pathlib, sys
p = pathlib.Path(sys.argv[1])
term, icon_choice, opt_matugen, opt_ff = sys.argv[2:6]
d = json.loads(p.read_text())
if opt_matugen != "1" and d.get("theme") == "wallpaper":
    d["theme"] = "slate_amber"
if icon_choice == "yamis":
    d["icon_mode"] = "custom"
elif icon_choice in ("papirus", "adwaita"):
    d["icon_mode"] = "app_default"
d["fastfetch_enabled"] = (opt_ff == "1")
if term not in ("kitty", "skip"):
    d["kitty_sync_theme"] = False
    for app in d.get("pinned_apps", []):
        if app.get("bin") == "kitty":
            app["name"] = term.capitalize()
            app["bin"] = term
            app["app_id"] = term
            app["icon"] = term
p.write_text(json.dumps(d, indent=2) + "\n")
PYEOF_SYNC
            fi
        fi

        if [ "$CFG_CHOICE" = "minimal" ]; then
            sed -i "s/^radius = 14/radius = 6/; s/^passes = 3/passes = 2/; s/^scale = 1.25/scale = 1.0/" "$UMBRIEL_CFG"
            if [ -f "$DAWNSHELL_CFG_DIR/settings.json" ]; then
                python3 - "$DAWNSHELL_CFG_DIR/settings.json" <<'PYEOF2'
import json, pathlib, sys
p = pathlib.Path(sys.argv[1])
d = json.loads(p.read_text())
d["live_wallpaper_pause_covered"] = True
d.pop("wallpaper", None)
p.write_text(json.dumps(d, indent=2) + "\n")
PYEOF2
            fi
            ok "Profil minimal diterapkan (blur ringan, scale 1.0, hemat daya)."
        fi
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
"Mod+V" = { action = "spawn $BIN_DIR/dawnshell-ctl clipboard", repeat = false }
"Mod+Slash" = { action = "spawn $BIN_DIR/dawnshell-ctl cheatsheet", repeat = false }
"Print" = { action = "spawn $BIN_DIR/dawnshell-ctl capture", repeat = false }
"Mod+Shift+S" = { action = "spawn $BIN_DIR/dawnshell-ctl capture", repeat = false }
"Mod+1" = "workspace-switch 1 --create"
"Mod+2" = "workspace-switch 2 --create"
"Mod+3" = "workspace-switch 3 --create"
"Mod+4" = "workspace-switch 4 --create"
"Mod+5" = "workspace-switch 5 --create"
"Mod+6" = "workspace-switch 6 --create"
"Mod+7" = "workspace-switch 7 --create"
"Mod+8" = "workspace-switch 8 --create"
"Mod+9" = "workspace-switch 9 --create"
"Mod+Shift+1" = "window-move-to-workspace 1 --create"
"Mod+Shift+2" = "window-move-to-workspace 2 --create"
"Mod+Shift+3" = "window-move-to-workspace 3 --create"
"Mod+Shift+4" = "window-move-to-workspace 4 --create"
"Mod+Shift+5" = "window-move-to-workspace 5 --create"
"Mod+Shift+6" = "window-move-to-workspace 6 --create"
"Mod+Shift+7" = "window-move-to-workspace 7 --create"
"Mod+Shift+8" = "window-move-to-workspace 8 --create"
"Mod+Shift+9" = "window-move-to-workspace 9 --create"
"XF86AudioRaiseVolume" = { action = "spawn $BIN_DIR/dawnshell-ctl osd vol up", repeat = true, allow_when_locked = true }
"XF86AudioLowerVolume" = { action = "spawn $BIN_DIR/dawnshell-ctl osd vol down", repeat = true, allow_when_locked = true }
"XF86AudioMute" = { action = "spawn $BIN_DIR/dawnshell-ctl osd vol mute", repeat = false, allow_when_locked = true }
"XF86MonBrightnessUp" = { action = "spawn $BIN_DIR/dawnshell-ctl osd brightness up", repeat = true, allow_when_locked = true }
"XF86MonBrightnessDown" = { action = "spawn $BIN_DIR/dawnshell-ctl osd brightness down", repeat = true, allow_when_locked = true }
EOF
        ok "Membuat config Umbriel baru di $UMBRIEL_CFG."
    fi

    if command -v umbriel >/dev/null 2>&1; then
        umbriel config validate -c "$UMBRIEL_CFG" || warn "Silakan periksa kembali sintaks $UMBRIEL_CFG."
    fi
else
    info "Konfigurasi Umbriel dilewati."
fi

# Preset Desktop Widgets
WIDGETS_FILE="$DAWNSHELL_CFG_DIR/desktop-widgets.json"
if [ "$WIDGET_PRESET" = "dashboard" ]; then
    cat > "$WIDGETS_FILE" <<'EOF'
{
  "enabled": true,
  "items": [
    { "id": 1, "kind": "clock",    "x": 36.0,   "y": 54.0,  "scale": 1.0, "style": 1, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 2, "kind": "usage",    "x": 36.0,   "y": 282.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 3, "kind": "tasks",    "x": 36.0,   "y": 428.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 4, "kind": "media",    "x": 36.0,   "y": 690.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 5, "kind": "weather",  "x": 613.0,  "y": 422.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 6, "kind": "focus",    "x": 1190.0, "y": 56.0,  "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 7, "kind": "calendar", "x": 1190.0, "y": 184.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 8, "kind": "network",  "x": 1190.0, "y": 396.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 9, "kind": "lyrics",   "x": 1190.0, "y": 680.0, "scale": 1.0, "style": 0, "width": 340,  "height": 150,  "rotation_deg": 0.0, "text": null }
  ]
}
EOF
    ok "Preset Dashboard 9 widget terpasang di $WIDGETS_FILE."
elif [ "$WIDGET_PRESET" = "minimal" ]; then
    cat > "$WIDGETS_FILE" <<'EOF'
{
  "enabled": true,
  "items": [
    { "id": 1, "kind": "clock",   "x": 48.0,  "y": 64.0,  "scale": 1.0, "style": 1, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 2, "kind": "usage",   "x": 48.0,  "y": 292.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 3, "kind": "battery", "x": 376.0, "y": 292.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null }
  ]
}
EOF
    ok "Preset Minimal 3 widget terpasang di $WIDGETS_FILE."
fi

# ------------------------------------------------------------------------------
# 13. Sesi Login Wayland & Service Sistem
# ------------------------------------------------------------------------------
step "8/8 Sesi Login Wayland & Service Sistem"

if [ "$OPT_SESSION" = "1" ]; then
    info "Mendaftarkan sesi Wayland ($SESSION_FILE)..."
    sudo mkdir -p "$(dirname "$SESSION_FILE")"
    sudo tee "$SESSION_FILE" >/dev/null <<EOF
[Desktop Entry]
Name=Umbriel (DawnShell)
Comment=Umbriel Wayland Compositor with DawnShell
Exec=umbriel -s $BIN_DIR/dawnshell-ctl
Type=Application
DesktopNames=Umbriel
EOF
    ok "Sesi login 'Umbriel (DawnShell)' terdaftar."

    if [ "$INIT_SYS" = "systemd" ]; then
        info "Mengaktifkan service inti (NetworkManager, bluetooth, power-profiles-daemon)..."
        for svc in NetworkManager bluetooth power-profiles-daemon; do
            sudo systemctl enable --now "$svc" >/dev/null 2>&1 || true
        done
        systemctl --user enable --now pipewire pipewire-pulse wireplumber >/dev/null 2>&1 || true
        ok "Service systemd aktif."
    elif [ "$INIT_SYS" = "runit" ]; then
        info "Mengaktifkan service Void Linux (runit)..."
        for svc in dbus NetworkManager bluetoothd power-profiles-daemon; do
            if [ -d "/etc/sv/$svc" ] && [ ! -e "/var/service/$svc" ]; then
                sudo ln -s "/etc/sv/$svc" "/var/service/" || true
            fi
        done
        ok "Symlink runit selesai diperiksa."
    fi
else
    info "Pendaftaran sesi & service dilewati."
fi

# Reload Umbriel jika sedang berjalan
if command -v umbriel >/dev/null 2>&1 && pgrep -x umbriel >/dev/null 2>&1; then
    umbriel msg config-reload >/dev/null 2>&1 || true
fi

# ------------------------------------------------------------------------------
# 14. Ringkasan Akhir
# ------------------------------------------------------------------------------
echo ""
printf "${C_GRN}╔══════════════════════════════════════════════════════════════════╗${C_RST}\n"
printf "${C_GRN}║${C_RST}          ${C_BOLD}Instalasi DawnShell v0.2.1 Selesai!${C_RST}                     ${C_GRN}║${C_RST}\n"
printf "${C_GRN}╚══════════════════════════════════════════════════════════════════╝${C_RST}\n"
echo "  • Distro         : $DISTRO_LABEL"
echo "  • Terminal       : $SELECTED_TERM"
echo "  • Binary         : $BIN_DIR/dawnshell"
echo "  • Controller     : $BIN_DIR/dawnshell-ctl"
echo "  • Config Umbriel : $UMBRIEL_CFG"
echo "  • Preset Widget  : $WIDGET_PRESET"
echo "  • Tema Ikon      : $ICON_CHOICE"
echo ""

if [[ ":$PATH:" != *":$BIN_DIR:"* ]]; then
    warn "$BIN_DIR belum masuk \$PATH! Tambahkan ke ~/.bashrc / ~/.zshrc / ~/.config/fish/config.fish:"
    echo "    export PATH=\"\$HOME/.local/bin:\$HOME/.cargo/bin:\$PATH\""
    echo ""
fi

echo "Langkah selanjutnya:"
echo "  1. Log out lalu pilih sesi 'Umbriel (DawnShell)' di display manager."
echo "  2. Atau jalankan langsung di sesi Umbriel sekarang: $BIN_DIR/dawnshell &"
echo "  3. Cek status kesiapan kapan saja dengan: ./install.sh --check"
