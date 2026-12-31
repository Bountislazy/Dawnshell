#!/usr/bin/env bash
set -euo pipefail

# ==============================================================================
# DawnShell v0.2.1 — Interactive Installer (Arch / CachyOS & Void Linux)
# Wayland Desktop Shell for Umbriel (GTK4 + gtk4-layer-shell + Cairo)
# ==============================================================================

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="$HOME/.local/bin"
SYS_BIN_DIR="/usr/local/bin"
FONT_DIR="$HOME/.local/share/fonts"
ICON_DIR="$HOME/.local/share/icons"
UMBRIEL_CFG_DIR="$HOME/.config/umbriel"
UMBRIEL_CFG="$UMBRIEL_CFG_DIR/config.toml"
DAWNSHELL_CFG_DIR="$HOME/.config/dawnshell"
SESSION_FILE="/usr/share/wayland-sessions/umbriel-dawnshell.desktop"
LOGIN_BG_DEST="/usr/share/backgrounds/dawnshell-login.png"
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
GREETER_CHOICE="${GREETER_CHOICE:-regreet}"    # regreet | tuigreet | skip

OPT_FONTS="${OPT_FONTS:-1}"                    # Red Hat Display, Ubuntu, Spline Sans Mono, JetBrainsMono Nerd, Nerd Symbols, Noto CJK & Emoji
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
MENU=0

apply_preset_full() {
    SELECTED_TERM="kitty"
    CFG_CHOICE="full"
    WIDGET_PRESET="dashboard"
    ICON_CHOICE="yamis"
    GREETER_CHOICE="regreet"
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
    GREETER_CHOICE="regreet"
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
  ./install.sh              Instal LENGKAP otomatis (cukup tekan Enter)
  ./install.sh --menu       Menu interaktif lengkap (pengguna mahir)
  ./install.sh --check      Cek status dependensi, font, ikon & greeter (tanpa instal)
  ./install.sh --full       Instalasi otomatis profil Lengkap (tanpa menu)
  ./install.sh --minimal    Instalasi otomatis profil Minimal ringan (tanpa menu)
  ./install.sh --yes        Jalankan langsung dengan opsi saat ini (non-interaktif)
  ./install.sh --help       Tampilkan bantuan ini

Variabel lingkungan opsional:
  TERM_CHOICE=kitty|alacritty|foot|wezterm|skip
  CONFIG_CHOICE=full|keep|minimal|skip
  WIDGET_PRESET=dashboard|minimal|keep
  ICON_CHOICE=yamis|papirus|adwaita|skip
  GREETER_CHOICE=regreet|tuigreet|skip
  CARGO_BUILD_JOBS=2
EOF
}

for arg in "$@"; do
    case "$arg" in
        --help|-h)    show_help; exit 0 ;;
        --check|-c)   CHECK_ONLY=1 ;;
        --yes|-y)     NON_INTERACTIVE=1 ;;
        --menu)       MENU=1 ;;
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

cycle_greeter() {
    case "$GREETER_CHOICE" in
        regreet)  GREETER_CHOICE="tuigreet" ;;
        tuigreet) GREETER_CHOICE="skip" ;;
        *)        GREETER_CHOICE="regreet" ;;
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
        yamis)   echo "YAMIS + Papirus + Breeze + Adwaita" ;;
        papirus) echo "Papirus + Breeze + Adwaita" ;;
        adwaita) echo "Adwaita + Legacy + Breeze" ;;
        *)       echo "Lewati pemasangan ikon" ;;
    esac
}

greeter_label() {
    case "$GREETER_CHOICE" in
        regreet)  echo "ReGreet + Cage (GUI DawnShell - otomatis)" ;;
        tuigreet) echo "tuigreet (TUI ringan - otomatis)" ;;
        *)        echo "Lewati (pakai Display Manager yang ada)" ;;
    esac
}

check_cmd() {
    local label="$1" bin="$2"
    if command -v "$bin" >/dev/null 2>&1; then
        printf "  ${C_GRN}✓${C_RST} %-28s ${C_DIM}(%s)${C_RST}\n" "$label" "$(command -v "$bin")"
    else
        printf "  ${C_ACC}✗${C_RST} %-28s ${C_DIM}(belum terpasang)${C_RST}\n" "$label"
    fi
}

check_dir_any() {
    local label="$1"; shift
    for p in "$@"; do
        if [ -d "$p" ] || [ -f "$p" ]; then
            printf "  ${C_GRN}✓${C_RST} %-28s ${C_DIM}(%s)${C_RST}\n" "$label" "$p"
            return 0
        fi
    done
    printf "  ${C_ACC}✗${C_RST} %-28s ${C_DIM}(akan diinstal)${C_RST}\n" "$label"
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
        printf "  ${C_GRN}✓${C_RST} Font %-23s ${C_DIM}(terpasang)${C_RST}\n" "$label"
    else
        printf "  ${C_ACC}✗${C_RST} Font %-23s ${C_DIM}(akan diinstal)${C_RST}\n" "$label"
    fi
}

show_system_check() {
    echo ""
    printf "${C_CYN}╔══════════════════════════════════════════════════════════════════╗${C_RST}\n"
    printf "${C_CYN}║${C_RST}  ${C_BOLD}Status Kesiapan Sistem - DawnShell v0.2.1${C_RST}                       ${C_CYN}║${C_RST}\n"
    printf "${C_CYN}╚══════════════════════════════════════════════════════════════════╝${C_RST}\n"
    printf "  Distro: ${C_BOLD}%s${C_RST}  |  AUR: ${C_BOLD}%s${C_RST}  |  Init: ${C_BOLD}%s${C_RST}\n\n" "$DISTRO_LABEL" "$AUR_HELPER" "$INIT_SYS"

    printf "${C_BOLD}Inti Shell, Compositor & Greeter:${C_RST}\n"
    check_cmd "Rust / Cargo" cargo
    check_cmd "Umbriel Compositor" umbriel
    check_cmd "Greeter Daemon (greetd)" greetd
    check_cmd "ReGreet (GUI Greeter)" regreet
    check_cmd "Cage (Wayland Kiosk)" cage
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

    printf "\n${C_BOLD}Tipografi, Ikon, Kursor & Logo DawnShell:${C_RST}\n"
    check_font "Red Hat Display" "Red Hat Display"
    check_font "Ubuntu" "Ubuntu"
    check_font "Spline Sans Mono" "Spline Sans Mono"
    check_font "JetBrainsMono Nerd" "JetBrainsMono"
    check_font "Symbols Nerd Font" "Symbols Nerd Font"
    check_font "Noto Sans CJK" "Noto Sans CJK"
    check_dir_any "Ikon YAMIS Monochrome" "$ICON_DIR/$YAMIS_NAME/index.theme" "/usr/share/icons/$YAMIS_NAME/index.theme"
    check_dir_any "Ikon Papirus-Dark" "/usr/share/icons/Papirus-Dark"
    check_dir_any "Ikon Breeze-Dark" "/usr/share/icons/breeze-dark"
    check_dir_any "Ikon Adwaita + Legacy" "/usr/share/icons/AdwaitaLegacy" "/usr/share/icons/Adwaita"
    check_dir_any "Kursor Adwaita" "/usr/share/icons/Adwaita/cursors"
    check_dir_any "Wallpaper Login Greeter" "$LOGIN_BG_DEST"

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
        printf "${C_CYN}║${C_RST}  ${C_ACC}PENGATURAN UTAMA${C_RST} ${C_DIM}(tekan 1-5 untuk ganti pilihan)${C_RST}                ${C_CYN}║${C_RST}\n"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[1]${C_RST} Terminal      : ${C_GRN}%-42s${C_RST} ${C_CYN}║${C_RST}\n" "$(term_label | cut -c1-42)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[2]${C_RST} Config Umbriel: ${C_GRN}%-42s${C_RST} ${C_CYN}║${C_RST}\n" "$(cfg_label | cut -c1-42)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[3]${C_RST} Preset Widget : ${C_GRN}%-42s${C_RST} ${C_CYN}║${C_RST}\n" "$(widget_label | cut -c1-42)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[4]${C_RST} Tema Ikon     : ${C_GRN}%-42s${C_RST} ${C_CYN}║${C_RST}\n" "$(icon_label | cut -c1-42)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[5]${C_RST} Greeter Login : ${C_GRN}%-42s${C_RST} ${C_CYN}║${C_RST}\n" "$(greeter_label | cut -c1-42)"
        printf "${C_CYN}╠══════════════════════════════════════════════════════════════════╣${C_RST}\n"
        printf "${C_CYN}║${C_RST}  ${C_ACC}PAKET & FITUR${C_RST} ${C_DIM}(tekan 6-9 / a-e / g untuk aktif/nonaktif)${C_RST}        ${C_CYN}║${C_RST}\n"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[6]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_FONTS")" "Font Lengkap + Nerd Symbols (Red Hat, Ubuntu, CJK)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[7]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_RUSTYFILES")" "File Manager RustyFiles"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[8]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_EASYEFFECTS")" "Audio Equalizer (EasyEffects + LSP Plugins)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[9]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_CAPTURE_PRO")" "Capture Pro (wf-recorder, satty, OCR, QR)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[a]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_MATUGEN")" "Matugen (Tema Warna Dinamis dari Wallpaper)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[b]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_FASTFETCH")" "Fastfetch (sinkron profil terminal)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[c]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_CLOUD")" "Cloud Backup (rclone: GDrive/Nextcloud/Dropbox)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[d]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_WARP")" "Cloudflare WARP VPN (warp-cli, opsional)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[e]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_NOTIFY")" "Notifikasi & Portal (mako, libnotify, portal-gtk)"
        printf "${C_CYN}║${C_RST}   ${C_BOLD}[g]${C_RST} %b %-54s ${C_CYN}║${C_RST}\n" "$(box_mark "$OPT_SESSION")" "Sesi Login Wayland + Aktifkan Service Sistem"
        printf "${C_CYN}╠══════════════════════════════════════════════════════════════════╣${C_RST}\n"
        printf "${C_CYN}║${C_RST}  ${C_BOLD}[F]${C_RST} Preset Penuh   ${C_BOLD}[M]${C_RST} Preset Minimal   ${C_BOLD}[I]${C_RST} Cek Status Sistem   ${C_CYN}║${C_RST}\n"
        printf "${C_CYN}║${C_RST}  ${C_GRN}${C_BOLD}[S] Mulai Instalasi${C_RST}                           ${C_RED}${C_BOLD}[Q] Batal${C_RST}         ${C_CYN}║${C_RST}\n"
        printf "${C_CYN}╚══════════════════════════════════════════════════════════════════╝${C_RST}\n"

        read -rp "Pilih menu [1-9, a-e, g, F, M, I, S, Q]: " choice < /dev/tty || choice="q"
        case "$choice" in
            1)     cycle_term ;;
            2)     cycle_cfg ;;
            3)     cycle_widgets ;;
            4)     cycle_icons ;;
            5)     cycle_greeter ;;
            6)     toggle_var OPT_FONTS ;;
            7)     toggle_var OPT_RUSTYFILES ;;
            8)     toggle_var OPT_EASYEFFECTS ;;
            9)     toggle_var OPT_CAPTURE_PRO ;;
            a|A)   toggle_var OPT_MATUGEN ;;
            b|B)   toggle_var OPT_FASTFETCH ;;
            c|C)   toggle_var OPT_CLOUD ;;
            d|D)   toggle_var OPT_WARP ;;
            e|E)   toggle_var OPT_NOTIFY ;;
            g|G)   toggle_var OPT_SESSION ;;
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
                echo "  • Greeter Login  : $(greeter_label)"
                echo "  • Font + Symbols : $([ "$OPT_FONTS" = "1" ] && echo "Ya (Red Hat Display, Ubuntu, Spline Mono, Nerd Symbols, CJK)" || echo "Tidak")"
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

if [ "$MENU" -eq 1 ] && [ -t 0 ]; then
    run_interactive_menu
elif [ "$NON_INTERACTIVE" -eq 0 ] && [ -t 0 ]; then
    # Jalur orang awam: semua dependensi/ikon/settingan ikut, satu Enter.
    apply_preset_full
    echo ""
    printf "${C_BOLD}DawnShell akan dipasang LENGKAP otomatis:${C_RST}\n"
    echo "  • Semua dependensi, ikon, font, settingan & path disiapkan"
    echo "  • Terminal kitty, greeter ReGreet, sesi Umbriel (DawnShell)"
    echo "  • Config lama (kalau ada) dibackup, tidak dihapus"
    echo ""
    read -rp "Tekan Enter untuk mulai, Ctrl+C untuk batal... " _ < /dev/tty || true
else
    info "Mode non-interaktif aktif (Terminal=$SELECTED_TERM, Config=$CFG_CHOICE, Widget=$WIDGET_PRESET, Ikon=$ICON_CHOICE, Greeter=$GREETER_CHOICE)."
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
# 6. Pasang Dependensi Inti Shell, GTK4, SVG, & Paket Ikon Dasar
# ------------------------------------------------------------------------------
step "1/9 Dependensi Inti Sistem, GTK4 & Paket Ikon Dasar"

if [ "$PKG_MGR" = "pacman" ]; then
    info "Memasang paket wajib DawnShell via pacman..."
    sudo pacman -Syu --needed --noconfirm \
        git base-devel pkgconf rust curl gzip tar xz openssl python sqlite util-linux fontconfig xdg-utils mesa \
        gtk4 gtk4-layer-shell gdk-pixbuf2 librsvg gtk-update-icon-cache \
        adwaita-icon-theme adwaita-icon-theme-legacy adwaita-cursors hicolor-icon-theme papirus-icon-theme breeze-icons \
        pipewire pipewire-pulse wireplumber libnotify \
        ffmpeg gst-plugins-base gst-plugins-good gst-libav grim slurp wl-clipboard brightnessctl \
        networkmanager bluez bluez-utils power-profiles-daemon wlsunset \
        pavucontrol zenity playerctl polkit gvfs udisks2 upower dunst procps-ng iproute2 \
        xdg-desktop-portal xdg-desktop-portal-gtk \
        || fail "Gagal memasang paket wajib pacman. Periksa koneksi/mirror Anda."

    if [ "$SELECTED_TERM" != "skip" ]; then
        info "Memasang terminal '$SELECTED_TERM'..."
        sudo pacman -S --needed --noconfirm "$SELECTED_TERM" || warn "Gagal memasang terminal '$SELECTED_TERM'."
    fi
elif [ "$PKG_MGR" = "xbps" ]; then
    info "Memasang paket wajib DawnShell via xbps-install (Void Linux)..."
    sudo xbps-install -Sy \
        git base-devel pkg-config rust cargo curl gzip tar xz openssl python3 sqlite util-linux fontconfig xdg-utils mesa-dri \
        gtk4-devel gtk4-layer-shell-devel librsvg librsvg-devel gdk-pixbuf \
        adwaita-icon-theme hicolor-icon-theme papirus-icon-theme breeze-icons \
        pipewire wireplumber pulseaudio-utils libnotify \
        ffmpeg gst-plugins-base1 gst-plugins-good1 gst-libav grim slurp wl-clipboard brightnessctl \
        NetworkManager bluez power-profiles-daemon wlsunset elogind \
        pavucontrol zenity playerctl polkit gvfs udisks2 upower dunst procps-ng iproute2 \
        xdg-desktop-portal xdg-desktop-portal-gtk \
        || warn "Sebagian paket XBPS tidak ditemukan; proses dilanjutkan..."

    if [ "$SELECTED_TERM" != "skip" ]; then
        info "Memasang terminal '$SELECTED_TERM'..."
        sudo xbps-install -y "$SELECTED_TERM" || warn "Gagal memasang terminal '$SELECTED_TERM'."
    fi
else
    warn "Package manager (pacman/xbps) tidak terdeteksi. Pastikan gtk4, gtk4-layer-shell, librsvg, adwaita-icon-theme, papirus-icon-theme, breeze-icons, rust/cargo, pipewire, wireplumber, ffmpeg, grim, slurp, wl-clipboard, dan nmcli sudah terpasang."
fi

# ------------------------------------------------------------------------------
# 7. Pasang Paket Fitur Opsional Sesuai Pilihan Menu
# ------------------------------------------------------------------------------
step "2/9 Komponen & Modul Tambahan"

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
    install_pkg_optional "gpu-screen-recorder" "" "GPU Screen Recorder"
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
# 8. Font Tipografi Lengkap + Nerd Fonts Symbols (untuk Dock/Widget/Terminal)
# ------------------------------------------------------------------------------
step "3/9 Tipografi, Font Lengkap & Nerd Symbols"

if [ "$OPT_FONTS" = "1" ]; then
    if [ "$PKG_MGR" = "pacman" ]; then
        info "Memasang Ubuntu, JetBrainsMono Nerd, Nerd Fonts Symbols, Noto CJK & Emoji..."
        sudo pacman -S --needed --noconfirm \
            ttf-ubuntu-font-family ttf-jetbrains-mono-nerd \
            ttf-nerd-fonts-symbols ttf-nerd-fonts-symbols-mono \
            noto-fonts noto-fonts-cjk noto-fonts-emoji \
            || warn "Sebagian paket font pacman tidak ditemukan."
    elif [ "$PKG_MGR" = "xbps" ]; then
        info "Memasang paket font Noto CJK, Emoji, Ubuntu & Nerd Symbols via XBPS..."
        sudo xbps-install -y noto-fonts-ttf noto-fonts-cjk noto-fonts-emoji font-ubuntu-ttf nerd-fonts-symbols-ttf 2>/dev/null \
            || sudo xbps-install -y noto-fonts-ttf noto-fonts-cjk noto-fonts-emoji 2>/dev/null \
            || warn "Sebagian paket font XBPS tidak ditemukan; fallback unduhan langsung tetap dijalankan."
    fi

    # Pasang Red Hat Display & Spline Sans Mono (Variable TTF resmi Google Fonts)
    mkdir -p "$FONT_DIR/redhat-display" "$FONT_DIR/spline-sans-mono"
    dl_font() {
        local url="$1" dest="$2"
        if [ ! -s "$dest" ]; then
            curl -fsSL --retry 2 --max-time 20 "$url" -o "$dest" || warn "Gagal mengunduh font: $(basename "$dest")"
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

    # Fallback JetBrainsMono Nerd Font (untuk Void / distro tanpa paket AUR)
    if ! has_font "JetBrainsMono"; then
        info "Mengunduh JetBrainsMono Nerd Font ke $FONT_DIR/jetbrains-mono-nerd..."
        mkdir -p "$FONT_DIR/jetbrains-mono-nerd"
        if command -v tar >/dev/null 2>&1; then
            curl -fsSL --retry 2 --max-time 40 \
                "https://github.com/ryanoasis/nerd-fonts/releases/latest/download/JetBrainsMono.tar.xz" \
                -o /tmp/dawnshell-jbm.tar.xz 2>/dev/null \
                && tar -xf /tmp/dawnshell-jbm.tar.xz -C "$FONT_DIR/jetbrains-mono-nerd" --wildcards '*.ttf' 2>/dev/null \
                || warn "Gagal mengunduh fallback JetBrainsMono Nerd Font."
            rm -f /tmp/dawnshell-jbm.tar.xz
        fi
    fi

    # Fallback Nerd Fonts Symbols Only (agar glyph Dock/Launcher/Widget tidak pernah jadi kotak)
    if ! has_font "Symbols Nerd Font"; then
        info "Mengunduh Nerd Fonts Symbols ke $FONT_DIR/nerd-fonts-symbols..."
        mkdir -p "$FONT_DIR/nerd-fonts-symbols"
        if command -v tar >/dev/null 2>&1; then
            curl -fsSL --retry 2 --max-time 40 \
                "https://github.com/ryanoasis/nerd-fonts/releases/latest/download/NerdFontsSymbolsOnly.tar.xz" \
                -o /tmp/dawnshell-nfs.tar.xz 2>/dev/null \
                && tar -xf /tmp/dawnshell-nfs.tar.xz -C "$FONT_DIR/nerd-fonts-symbols" --wildcards '*.ttf' 2>/dev/null \
                || warn "Gagal mengunduh fallback Nerd Fonts Symbols."
            rm -f /tmp/dawnshell-nfs.tar.xz
        fi
    fi

    fc-cache -f "$FONT_DIR" >/dev/null 2>&1 || true
    ok "Seluruh font tipografi & Nerd Symbols DawnShell siap."
else
    info "Pemasangan font dilewati sesuai pilihan menu."
fi

# ------------------------------------------------------------------------------
# 9. Tema Ikon, Kursor, Logo DawnShell, & Sinkronisasi GTK3/GTK4
# ------------------------------------------------------------------------------
step "4/9 Tema Ikon, Logo DawnShell & Konfigurasi GTK3/GTK4"

GTK_ICON_NAME="Adwaita"

if [ "$ICON_CHOICE" != "skip" ]; then
    mkdir -p "$ICON_DIR" "$ICON_DIR/hicolor/scalable/apps" "$HOME/.config/gtk-3.0" "$HOME/.config/gtk-4.0"

    if [ "$ICON_CHOICE" = "yamis" ]; then
        if [ -f "$REPO_DIR/config/icons/$YAMIS_NAME/index.theme" ]; then
            info "Menyalin paket ikon YAMIS lokal ke $ICON_DIR..."
            rm -rf "$ICON_DIR/$YAMIS_NAME"
            cp -r "$REPO_DIR/config/icons/$YAMIS_NAME" "$ICON_DIR/$YAMIS_NAME"
        elif [ ! -f "$ICON_DIR/$YAMIS_NAME/index.theme" ]; then
            info "Mengkloning YAMIS Monochrome Icon Set ke $ICON_DIR/$YAMIS_NAME..."
            rm -rf "$ICON_DIR/$YAMIS_NAME"
            git clone --depth 1 "$YAMIS_REPO" "$ICON_DIR/$YAMIS_NAME" \
                || git clone --depth 1 "$YAMIS_REPO" "$ICON_DIR/$YAMIS_NAME" \
                || warn "Gagal clone YAMIS; fallback ke Papirus-Dark / breeze-dark / Adwaita."
        else
            ok "Ikon YAMIS sudah ada di $ICON_DIR/$YAMIS_NAME."
        fi

        if [ -f "$ICON_DIR/$YAMIS_NAME/index.theme" ]; then
            GTK_ICON_NAME="$YAMIS_NAME"
            # Pasang juga ke /usr/share/icons agar ReGreet (user greeter) & semua aplikasi dapat membaca YAMIS
            sudo rm -rf "/usr/share/icons/$YAMIS_NAME"
            sudo cp -r "$ICON_DIR/$YAMIS_NAME" "/usr/share/icons/$YAMIS_NAME"
            sudo chmod -R a+rX "/usr/share/icons/$YAMIS_NAME"
            gtk-update-icon-cache -f "$ICON_DIR/$YAMIS_NAME" >/dev/null 2>&1 || true
            sudo gtk-update-icon-cache -f "/usr/share/icons/$YAMIS_NAME" >/dev/null 2>&1 || true
        elif [ -d "/usr/share/icons/Papirus-Dark" ]; then
            GTK_ICON_NAME="Papirus-Dark"
        elif [ -d "/usr/share/icons/breeze-dark" ]; then
            GTK_ICON_NAME="breeze-dark"
        fi
    elif [ "$ICON_CHOICE" = "papirus" ]; then
        if [ -d "/usr/share/icons/Papirus-Dark" ]; then
            GTK_ICON_NAME="Papirus-Dark"
        elif [ -d "/usr/share/icons/breeze-dark" ]; then
            GTK_ICON_NAME="breeze-dark"
        fi
    fi

    # Pasang Logo SVG DawnShell ke hicolor (lokal + sistem)
    if [ -f "$REPO_DIR/config/assets/dawnshell-logo.svg" ]; then
        cp "$REPO_DIR/config/assets/dawnshell-logo.svg" "$ICON_DIR/hicolor/scalable/apps/dawnshell.svg"
        sudo mkdir -p /usr/share/icons/hicolor/scalable/apps
        sudo cp "$REPO_DIR/config/assets/dawnshell-logo.svg" /usr/share/icons/hicolor/scalable/apps/dawnshell.svg
        sudo chmod 644 /usr/share/icons/hicolor/scalable/apps/dawnshell.svg
    fi

    # Perbarui cache ikon & loader SVG gdk-pixbuf agar ikon widget/SVG tidak gagal render di VM baru
    gtk-update-icon-cache -f "$ICON_DIR/hicolor" >/dev/null 2>&1 || true
    sudo gtk-update-icon-cache -f /usr/share/icons/hicolor >/dev/null 2>&1 || true
    sudo gtk-update-icon-cache -f /usr/share/icons/Adwaita >/dev/null 2>&1 || true
    if command -v gdk-pixbuf-query-loaders >/dev/null 2>&1; then
        sudo gdk-pixbuf-query-loaders --update-cache >/dev/null 2>&1 || true
    fi

    # Tulis konfigurasi GTK3 & GTK4 (user + system-wide)
    for d in gtk-3.0 gtk-4.0; do
        cat > "$HOME/.config/$d/settings.ini" <<EOF
[Settings]
gtk-icon-theme-name=$GTK_ICON_NAME
gtk-cursor-theme-name=Adwaita
gtk-font-name=Ubuntu 10
gtk-application-prefer-dark-theme=1
EOF
        sudo mkdir -p "/etc/$d"
        sudo tee "/etc/$d/settings.ini" >/dev/null <<EOF
[Settings]
gtk-icon-theme-name=$GTK_ICON_NAME
gtk-cursor-theme-name=Adwaita
gtk-font-name=Ubuntu 10
gtk-application-prefer-dark-theme=1
EOF
    done

    if command -v gsettings >/dev/null 2>&1; then
        gsettings set org.gnome.desktop.interface icon-theme "$GTK_ICON_NAME" 2>/dev/null || true
        gsettings set org.gnome.desktop.interface cursor-theme "Adwaita" 2>/dev/null || true
        gsettings set org.gnome.desktop.interface font-name "Ubuntu 10" 2>/dev/null || true
        gsettings set org.gnome.desktop.interface color-scheme "prefer-dark" 2>/dev/null || true
    fi
    ok "Tema ikon aktif: $GTK_ICON_NAME + Papirus/Breeze/Adwaita + kursor Adwaita & logo DawnShell siap."
else
    info "Pemasangan tema ikon dilewati."
fi

# ------------------------------------------------------------------------------
# 10. Cek / Pasang Compositor Umbriel
# ------------------------------------------------------------------------------
step "5/9 Compositor Wayland Umbriel"

if command -v umbriel >/dev/null 2>&1; then
    ok "Umbriel compositor terdeteksi: $(command -v umbriel)"
else
    if [ "$PKG_MGR" = "pacman" ]; then
        info "Umbriel belum terpasang. Mencoba memasang via pacman / AUR ($AUR_HELPER)..."
        sudo pacman -S --needed --noconfirm umbriel 2>/dev/null \
            || aur_install umbriel 2>/dev/null \
            || aur_install umbriel-git 2>/dev/null \
            || warn "Tidak dapat memasang 'umbriel' otomatis. Pasang 'umbriel' (repo CachyOS / AUR) sebelum masuk sesi Wayland."
    else
        warn "Umbriel belum terpasang. Di Void Linux, build/pasang 'umbriel' secara manual terlebih dahulu."
    fi
fi

# ------------------------------------------------------------------------------
# 11. Build Release DawnShell & Pasang Binary (User + System /usr/local/bin)
# ------------------------------------------------------------------------------
step "6/9 Build DawnShell (Release) & Pemasangan Binary"

cd "$REPO_DIR"
info "Menjalankan cargo build --release --bins (CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2})..."
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release --bins
ok "Build release selesai."

mkdir -p "$BIN_DIR" "$HOME/.local/share/applications"
install -m 755 "$REPO_DIR/target/release/dawnshell" "$BIN_DIR/dawnshell"
install -m 755 "$REPO_DIR/target/release/dawnshell-settings" "$BIN_DIR/dawnshell-settings"
cat > "$BIN_DIR/dawnshell-ctl" <<'EOF'
#!/bin/sh
if [ -x "$HOME/.local/bin/dawnshell" ]; then
    exec "$HOME/.local/bin/dawnshell" "$@"
fi
exec /usr/local/bin/dawnshell "$@"
EOF
chmod 755 "$BIN_DIR/dawnshell-ctl"

cat > "$HOME/.local/share/applications/dawnshell-settings.desktop" <<EOF
[Desktop Entry]
Name=DawnShell Settings
GenericName=Pengaturan Shell
Comment=Pengaturan tampilan, bar, dock, widget, animasi, dan daya DawnShell
Exec=$BIN_DIR/dawnshell-settings
Icon=dawnshell
Terminal=false
Type=Application
Categories=Settings;DesktopSettings;GTK;
Keywords=dawnshell;settings;theme;wallpaper;bar;dock;night light;
StartupNotify=false
EOF

# Pasang juga ke /usr/local/bin agar sesi Wayland dari ReGreet/tuigreet selalu menemukan binary tanpa masalah $PATH
sudo mkdir -p "$SYS_BIN_DIR"
sudo install -m 755 "$REPO_DIR/target/release/dawnshell" "$SYS_BIN_DIR/dawnshell"
sudo install -m 755 "$REPO_DIR/target/release/dawnshell-settings" "$SYS_BIN_DIR/dawnshell-settings"
sudo install -m 755 "$BIN_DIR/dawnshell-ctl" "$SYS_BIN_DIR/dawnshell-ctl"
ok "Terpasang: $BIN_DIR/dawnshell, dawnshell-settings & $SYS_BIN_DIR/* (+ dawnshell-ctl)"

# Hentikan instance lama agar binary baru aktif saat reload
pkill -x dawnshell 2>/dev/null || true
pkill -f 'dawnshell-settings' 2>/dev/null || true

# ------------------------------------------------------------------------------
# 12. Konfigurasi Umbriel, Settings DawnShell, Wallpaper Default & Preset Widget
# ------------------------------------------------------------------------------
step "7/9 Konfigurasi Umbriel, Settings & Preset Widget"

mkdir -p "$UMBRIEL_CFG_DIR" "$DAWNSHELL_CFG_DIR" "$DAWNSHELL_CFG_DIR/icons" "$HOME/Pictures/Wallpapers"

# Salin wallpaper bawaan jika folder Pictures/Wallpapers masih kosong (VM / instalasi baru)
DEFAULT_WALL_PATH=""
if [ -f "$REPO_DIR/config/regreet/dawnshell-login.png" ]; then
    if [ -z "$(find "$HOME/Pictures/Wallpapers" -maxdepth 1 -type f 2>/dev/null | head -n 1)" ]; then
        cp "$REPO_DIR/config/regreet/dawnshell-login.png" "$HOME/Pictures/Wallpapers/dawnshell-night.png"
        DEFAULT_WALL_PATH="$HOME/Pictures/Wallpapers/dawnshell-night.png"
        ok "Wallpaper bawaan disalin ke $DEFAULT_WALL_PATH."
    fi
fi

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
                python3 - "$DAWNSHELL_CFG_DIR/settings.json" "$SELECTED_TERM" "$ICON_CHOICE" "$OPT_MATUGEN" "$OPT_FASTFETCH" "$DEFAULT_WALL_PATH" "$HOME/Pictures/Wallpapers" <<'PYEOF_SYNC'
import json, pathlib, sys
p = pathlib.Path(sys.argv[1])
term, icon_choice, opt_matugen, opt_ff, def_wall, wall_dir = sys.argv[2:8]
d = json.loads(p.read_text())
if opt_matugen != "1" and d.get("theme") == "wallpaper":
    d["theme"] = "slate_amber"
if icon_choice == "yamis":
    d["icon_mode"] = "custom"
elif icon_choice in ("papirus", "adwaita"):
    d["icon_mode"] = "app_default"
d["bar_style"] = "frame"
d["fastfetch_enabled"] = (opt_ff == "1")
d["wallpaper_dir"] = wall_dir
if def_wall:
    d["wallpaper"] = def_wall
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
p.write_text(json.dumps(d, indent=2) + "\n")
PYEOF2
            fi
            ok "Profil minimal diterapkan (blur ringan, scale 1.0, hemat daya)."
        fi
    elif [ ! -f "$UMBRIEL_CFG" ]; then
        cat > "$UMBRIEL_CFG" <<EOF
# Umbriel configuration (generated by DawnShell installer)
[general]
autostart = ["$SYS_BIN_DIR/dawnshell"]

[keybinds]
$TERM_BIND
"Mod" = { action = "spawn $SYS_BIN_DIR/dawnshell-ctl launcher", repeat = false }
"Mod+W" = { action = "spawn $SYS_BIN_DIR/dawnshell-ctl wallpaper", repeat = false }
"Alt+Tab" = { action = "spawn $SYS_BIN_DIR/dawnshell-ctl overview", repeat = false }
"Mod+V" = { action = "spawn $SYS_BIN_DIR/dawnshell-ctl clipboard", repeat = false }
"Mod+Slash" = { action = "spawn $SYS_BIN_DIR/dawnshell-ctl cheatsheet", repeat = false }
"Print" = { action = "spawn $SYS_BIN_DIR/dawnshell-ctl capture", repeat = false }
"Mod+Shift+S" = { action = "spawn $SYS_BIN_DIR/dawnshell-ctl capture", repeat = false }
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
"XF86AudioRaiseVolume" = { action = "spawn $SYS_BIN_DIR/dawnshell-ctl osd vol up", repeat = true, allow_when_locked = true }
"XF86AudioLowerVolume" = { action = "spawn $SYS_BIN_DIR/dawnshell-ctl osd vol down", repeat = true, allow_when_locked = true }
"XF86AudioMute" = { action = "spawn $SYS_BIN_DIR/dawnshell-ctl osd vol mute", repeat = false, allow_when_locked = true }
"XF86MonBrightnessUp" = { action = "spawn $SYS_BIN_DIR/dawnshell-ctl osd brightness up", repeat = true, allow_when_locked = true }
"XF86MonBrightnessDown" = { action = "spawn $SYS_BIN_DIR/dawnshell-ctl osd brightness down", repeat = true, allow_when_locked = true }
EOF
        ok "Membuat config Umbriel baru di $UMBRIEL_CFG."
    fi

    if command -v umbriel >/dev/null 2>&1; then
        umbriel config validate -c "$UMBRIEL_CFG" || warn "Silakan periksa kembali sintaks $UMBRIEL_CFG."
    fi
else
    info "Konfigurasi Umbriel dilewati."
fi

# Preset Desktop Widgets (koordinat aman untuk resolusi VM 1280x800 hingga 1920x1200)
WIDGETS_FILE="$DAWNSHELL_CFG_DIR/desktop-widgets.json"
if [ "$WIDGET_PRESET" = "dashboard" ]; then
    cat > "$WIDGETS_FILE" <<'EOF'
{
  "enabled": true,
  "items": [
    { "id": 1, "kind": "clock",    "x": 28.0,  "y": 52.0,  "scale": 1.0, "style": 1, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 2, "kind": "usage",    "x": 28.0,  "y": 274.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 3, "kind": "tasks",    "x": 28.0,  "y": 414.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 4, "kind": "media",    "x": 420.0, "y": 52.0,  "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 5, "kind": "weather",  "x": 420.0, "y": 244.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 6, "kind": "focus",    "x": 880.0, "y": 52.0,  "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 7, "kind": "calendar", "x": 880.0, "y": 178.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 8, "kind": "network",  "x": 880.0, "y": 388.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 9, "kind": "lyrics",   "x": 880.0, "y": 496.0, "scale": 1.0, "style": 0, "width": 340,  "height": 150,  "rotation_deg": 0.0, "text": null }
  ]
}
EOF
    ok "Preset Dashboard 9 widget terpasang di $WIDGETS_FILE."
elif [ "$WIDGET_PRESET" = "minimal" ]; then
    cat > "$WIDGETS_FILE" <<'EOF'
{
  "enabled": true,
  "items": [
    { "id": 1, "kind": "clock",   "x": 36.0,  "y": 56.0,  "scale": 1.0, "style": 1, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 2, "kind": "usage",   "x": 36.0,  "y": 284.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null },
    { "id": 3, "kind": "battery", "x": 364.0, "y": 284.0, "scale": 1.0, "style": 0, "width": null, "height": null, "rotation_deg": 0.0, "text": null }
  ]
}
EOF
    ok "Preset Minimal 3 widget terpasang di $WIDGETS_FILE."
fi

# ------------------------------------------------------------------------------
# 13. Instalasi & Konfigurasi Greeter Otomatis (greetd + ReGreet/Cage atau tuigreet)
# ------------------------------------------------------------------------------
step "8/9 Instalasi & Konfigurasi Greeter Login ($GREETER_CHOICE)"

GREETER_INSTALLED="none"
if [ "$GREETER_CHOICE" != "skip" ]; then
    EFFECTIVE_GREETER="$GREETER_CHOICE"

    if [ "$EFFECTIVE_GREETER" = "regreet" ]; then
        info "Memasang greetd + cage + ReGreet..."
        if [ "$PKG_MGR" = "pacman" ]; then
            sudo pacman -S --needed --noconfirm greetd cage greetd-regreet \
                || warn "Gagal memasang greetd-regreet via pacman."
        elif [ "$PKG_MGR" = "xbps" ]; then
            if ! sudo xbps-install -y greetd cage regreet 2>/dev/null; then
                warn "Paket 'regreet' belum tersedia di XBPS; beralih otomatis ke 'tuigreet'..."
                EFFECTIVE_GREETER="tuigreet"
                sudo xbps-install -y greetd tuigreet || warn "Gagal memasang greetd/tuigreet di Void."
            fi
        fi
    fi

    if [ "$EFFECTIVE_GREETER" = "tuigreet" ]; then
        info "Memasang greetd + tuigreet..."
        if [ "$PKG_MGR" = "pacman" ]; then
            sudo pacman -S --needed --noconfirm greetd greetd-tuigreet \
                || warn "Gagal memasang greetd-tuigreet via pacman."
        elif [ "$PKG_MGR" = "xbps" ]; then
            sudo xbps-install -y greetd tuigreet || warn "Gagal memasang greetd/tuigreet via XBPS."
        fi
    fi

    # Pastikan user 'greeter' & direktori log/cache ReGreet tersedia
    if ! id greeter >/dev/null 2>&1; then
        sudo useradd -M -G video -s /sbin/nologin greeter 2>/dev/null || true
    else
        sudo usermod -aG video greeter 2>/dev/null || true
    fi

    sudo mkdir -p /etc/greetd /var/log/regreet /var/cache/regreet /usr/share/backgrounds
    sudo chown -R greeter:greeter /var/log/regreet /var/cache/regreet 2>/dev/null || true

    # Pasang wallpaper login DawnShell
    if [ -f "$REPO_DIR/config/regreet/dawnshell-login.png" ]; then
        sudo cp "$REPO_DIR/config/regreet/dawnshell-login.png" "$LOGIN_BG_DEST"
        sudo chmod 644 "$LOGIN_BG_DEST"
    elif [ -f "$REPO_DIR/screenshoot/Home.png" ] && [ ! -f "$LOGIN_BG_DEST" ]; then
        sudo cp "$REPO_DIR/screenshoot/Home.png" "$LOGIN_BG_DEST"
        sudo chmod 644 "$LOGIN_BG_DEST"
    fi

    if [ "$EFFECTIVE_GREETER" = "regreet" ] && command -v regreet >/dev/null 2>&1 && command -v cage >/dev/null 2>&1; then
        sudo tee /etc/greetd/config.toml >/dev/null <<'EOF'
[terminal]
vt = 1

[default_session]
command = "cage -s -m last -- regreet"
user = "greeter"
EOF

        if [ "$INIT_SYS" = "runit" ]; then
            REBOOT_CMD='["loginctl", "reboot"]'
            POWEROFF_CMD='["loginctl", "poweroff"]'
        else
            REBOOT_CMD='["systemctl", "reboot"]'
            POWEROFF_CMD='["systemctl", "poweroff"]'
        fi

        sudo tee /etc/greetd/regreet.toml >/dev/null <<EOF
[background]
path = "$LOGIN_BG_DEST"
fit = "Cover"

[GTK]
application_prefer_dark_theme = true
cursor_theme_name = "Adwaita"
icon_theme_name = "$GTK_ICON_NAME"
font_name = "Ubuntu 11"

[appearance]
greeting_msg = "Selamat datang kembali"

[commands]
reboot = $REBOOT_CMD
poweroff = $POWEROFF_CMD
EOF

        if [ -f "$REPO_DIR/config/regreet/regreet.css" ]; then
            sudo cp "$REPO_DIR/config/regreet/regreet.css" /etc/greetd/regreet.css
        fi
        sudo chmod 644 /etc/greetd/config.toml /etc/greetd/regreet.toml 2>/dev/null || true
        [ -f /etc/greetd/regreet.css ] && sudo chmod 644 /etc/greetd/regreet.css

        # Simpan salinan referensi di ~/.config/dawnshell/regreet/
        mkdir -p "$DAWNSHELL_CFG_DIR/regreet"
        cp /etc/greetd/config.toml "$DAWNSHELL_CFG_DIR/regreet/greetd-config.toml" 2>/dev/null || true
        cp /etc/greetd/regreet.toml "$DAWNSHELL_CFG_DIR/regreet/regreet.toml" 2>/dev/null || true
        [ -f /etc/greetd/regreet.css ] && cp /etc/greetd/regreet.css "$DAWNSHELL_CFG_DIR/regreet/regreet.css" 2>/dev/null || true

        GREETER_INSTALLED="greetd + cage + regreet"
        ok "Greeter GUI DawnShell (greetd + cage + ReGreet) terkonfigurasi di /etc/greetd/."
    elif command -v tuigreet >/dev/null 2>&1; then
        sudo tee /etc/greetd/config.toml >/dev/null <<'EOF'
[terminal]
vt = 1

[default_session]
command = "tuigreet --time --remember --remember-session --sessions /usr/share/wayland-sessions"
user = "greeter"
EOF
        sudo chmod 644 /etc/greetd/config.toml
        GREETER_INSTALLED="greetd + tuigreet"
        ok "Greeter TUI (greetd + tuigreet) terkonfigurasi di /etc/greetd/."
    else
        warn "Binary greeter (regreet/tuigreet) belum ditemukan; konfigurasi greetd dilewati."
    fi
else
    info "Instalasi greeter dilewati sesuai pilihan menu."
fi

# ------------------------------------------------------------------------------
# 14. Sesi Login Wayland & Aktivasi Service Sistem + Greeter
# ------------------------------------------------------------------------------
step "9/9 Sesi Login Wayland & Service Sistem"

if [ "$OPT_SESSION" = "1" ]; then
    info "Mendaftarkan sesi Wayland ($SESSION_FILE)..."
    sudo mkdir -p "$(dirname "$SESSION_FILE")"
    sudo tee "$SESSION_FILE" >/dev/null <<EOF
[Desktop Entry]
Name=Umbriel (DawnShell)
Comment=Umbriel Wayland Compositor with DawnShell
Exec=umbriel -s $SYS_BIN_DIR/dawnshell-ctl
Icon=dawnshell
Type=Application
DesktopNames=Umbriel
EOF
    ok "Sesi login 'Umbriel (DawnShell)' terdaftar ($SESSION_FILE)."

    if [ "$INIT_SYS" = "systemd" ]; then
        info "Mengaktifkan service inti (NetworkManager, bluetooth, power-profiles-daemon)..."
        for svc in NetworkManager bluetooth power-profiles-daemon; do
            sudo systemctl enable --now "$svc" >/dev/null 2>&1 || true
        done
        systemctl --user enable --now pipewire pipewire-pulse wireplumber >/dev/null 2>&1 || true

        if [ "$GREETER_INSTALLED" != "none" ]; then
            info "Menonaktifkan Display Manager lain & mengaktifkan greetd..."
            for dm in sddm gdm lightdm lxdm ly plasma-login-manager emptty; do
                sudo systemctl disable "$dm" >/dev/null 2>&1 || true
            done
            sudo systemctl enable greetd >/dev/null 2>&1 \
                && ok "greetd.service diaktifkan (aktif otomatis saat reboot)." \
                || warn "Gagal mengaktifkan greetd.service secara otomatis."
        fi
        ok "Service systemd selesai dikonfigurasi."
    elif [ "$INIT_SYS" = "runit" ]; then
        info "Mengaktifkan service Void Linux (runit)..."
        for svc in dbus NetworkManager bluetoothd power-profiles-daemon; do
            if [ -d "/etc/sv/$svc" ] && [ ! -e "/var/service/$svc" ]; then
                sudo ln -s "/etc/sv/$svc" "/var/service/" || true
            fi
        done
        if [ "$GREETER_INSTALLED" != "none" ] && [ -d "/etc/sv/greetd" ]; then
            for dm in sddm gdm lightdm lxdm ly emptty; do
                [ -L "/var/service/$dm" ] && sudo rm -f "/var/service/$dm" || true
            done
            if [ ! -e "/var/service/greetd" ]; then
                sudo ln -s "/etc/sv/greetd" "/var/service/" || true
            fi
            ok "Service runit greetd aktif (/var/service/greetd)."
        fi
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
# 14b. Verifikasi Akhir: semua dependensi/ikon/settingan/path wajib ada
# ------------------------------------------------------------------------------
step "Verifikasi Akhir (semua komponen wajib terpasang)"
MISSING=()
for cmd in dawnshell dawnshell-ctl umbriel kitty grim slurp wl-copy wl-paste \
           nmcli bluetoothctl brightnessctl wpctl pactl notify-send mako \
           ffmpeg ffprobe matugen rclone easyeffects wf-recorder satty \
           tesseract zbarimg pavucontrol zenity playerctl rustyfiles \
           powerprofilesctl rfkill sqlite3 curl openssl fc-list xdg-open; do
    command -v "$cmd" >/dev/null 2>&1 || [ -x "$BIN_DIR/$cmd" ] || [ -x "$SYS_BIN_DIR/$cmd" ] \
        || MISSING+=("perintah: $cmd")
done
[ -x "$BIN_DIR/dawnshell" ] || MISSING+=("binary: $BIN_DIR/dawnshell")
[ -f "$UMBRIEL_CFG" ] || MISSING+=("config: $UMBRIEL_CFG")
[ -f "$DAWNSHELL_CFG_DIR/settings.json" ] || MISSING+=("settingan: $DAWNSHELL_CFG_DIR/settings.json")
[ -d "$ICON_DIR/$YAMIS_NAME" ] || [ -d "/usr/share/icons/Papirus-Dark" ] \
    || MISSING+=("tema ikon: $ICON_DIR/$YAMIS_NAME")
[ -f "$SESSION_FILE" ] || MISSING+=("sesi login: $SESSION_FILE")
if [ "${#MISSING[@]}" -eq 0 ]; then
    ok "Semua dependensi, ikon, settingan, dan path terverifikasi lengkap."
else
    warn "Komponen berikut belum terpasang (fitur terkait mungkin tidak jalan):"
    for m in "${MISSING[@]}"; do echo "    - $m"; done
    echo "  Jalankan ulang ./install.sh setelah koneksi/repo diperbaiki."
fi

# ------------------------------------------------------------------------------
# 15. Ringkasan Akhir
# ------------------------------------------------------------------------------
echo ""
printf "${C_GRN}╔══════════════════════════════════════════════════════════════════╗${C_RST}\n"
printf "${C_GRN}║${C_RST}          ${C_BOLD}Instalasi DawnShell v0.2.1 Selesai!${C_RST}                     ${C_GRN}║${C_RST}\n"
printf "${C_GRN}╚══════════════════════════════════════════════════════════════════╝${C_RST}\n"
echo "  • Distro         : $DISTRO_LABEL"
echo "  • Terminal       : $SELECTED_TERM"
echo "  • Binary         : $BIN_DIR/dawnshell (+ $SYS_BIN_DIR/dawnshell)"
echo "  • Controller     : $SYS_BIN_DIR/dawnshell-ctl"
echo "  • Config Umbriel : $UMBRIEL_CFG"
echo "  • Preset Widget  : $WIDGET_PRESET"
echo "  • Tema Ikon      : $GTK_ICON_NAME (YAMIS/Papirus/Breeze/Adwaita + Nerd Symbols)"
echo "  • Greeter Login  : $GREETER_INSTALLED"
echo ""

if [[ ":$PATH:" != *":$BIN_DIR:"* ]]; then
    warn "$BIN_DIR belum masuk \$PATH! Tambahkan ke ~/.bashrc / ~/.zshrc / ~/.config/fish/config.fish:"
    echo "    export PATH=\"\$HOME/.local/bin:\$HOME/.cargo/bin:\$PATH\""
    echo ""
fi

echo "Langkah selanjutnya:"
echo "  1. Reboot (atau log out) -> ReGreet / greeter akan muncul otomatis."
echo "  2. Pilih sesi 'Umbriel (DawnShell)' lalu login."
echo "  3. Cek status kesiapan kapan saja dengan: ./install.sh --check"
