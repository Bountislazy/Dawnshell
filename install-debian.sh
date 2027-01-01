#!/usr/bin/env bash
# DawnShell installer untuk Debian / Debian-based (apt).
# Default wajib: Frame / full bar di semua lapisan.
# Pakai: ./install-debian.sh [--dry-run] [--user-only] [--skip-apt]
#   --dry-run   : cetak rencana, tidak mengubah apa pun
#   --user-only : hanya config + binary ke ~/.local/bin (tanpa sudo/apt)
#   --skip-apt  : lewati pemasangan paket (sudah dipasang manual)
set -euo pipefail

DRY_RUN=0; USER_ONLY=0; SKIP_APT=0
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    --user-only) USER_ONLY=1; SKIP_APT=1 ;;
    --skip-apt) SKIP_APT=1 ;;
    *) echo "Argumen tidak dikenal: $arg" >&2; exit 2 ;;
  esac
done

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="$HOME/.local/bin"
CFG_DIR="$HOME/.config/dawnshell"
UMBRIEL_CFG="$HOME/.config/umbriel/config.toml"

info() { printf '[dawnshell] %s\n' "$*"; }
fail() { printf '[dawnshell] GAGAL: %s\n' "$*" >&2; exit 1; }
run() {
  if [ "$DRY_RUN" -eq 1 ]; then printf '  DRY-RUN: %s\n' "$*"; else "$@"; fi
}

# --- 0. Pastikan ini Debian-based -------------------------------------------
if [ "$SKIP_APT" -eq 0 ] && [ "$DRY_RUN" -eq 0 ]; then
  command -v apt-get >/dev/null 2>&1 || fail "apt-get tidak ditemukan. Script ini untuk Debian/Debian-based; di Arch pakai install.sh."
  [ -r /etc/os-release ] && . /etc/os-release
  info "Distro: ${PRETTY_NAME:-tidak diketahui}"
  case "${VERSION_CODENAME:-}" in
    bookworm|bullseye|buster)
      echo "[dawnshell] PERINGATAN: Debian ${VERSION_CODENAME} (stable lama) library GTK4-nya tua." >&2
      echo "[dawnshell] DawnShell butuh GTK4 >= 4.10. Bila build gagal, pakai Debian testing/sid." >&2
      ;;
  esac
fi

# --- 1. Paket apt ------------------------------------------------------------
# Nama paket Debian berbeda dari Arch: gtk4 -> libgtk-4-dev, dst.
APT_PACKAGES=(
  git curl ca-certificates build-essential pkg-config python3 sqlite3
  libssl-dev libgtk-4-dev libgtk4-layer-shell-dev librsvg2-dev
  libgdk-pixbuf-2.0-dev adwaita-icon-theme hicolor-icon-theme
  papirus-icon-theme breeze-icon-theme fonts-noto fonts-noto-color-emoji
  pipewire pipewire-pulse wireplumber libnotify-bin
  ffmpeg gstreamer1.0-plugins-base gstreamer1.0-plugins-good
  gstreamer1.0-libav grim slurp wl-clipboard brightnessctl
  network-manager bluez power-profiles-daemon wlsunset
  pavucontrol zenity playerctl polkitd gvfs udisks2 upower dunst
  procps iproute2 xdg-utils xdg-desktop-portal xdg-desktop-portal-gtk
  kitty greetd
)
if [ "$SKIP_APT" -eq 0 ]; then
  info "Memasang ${#APT_PACKAGES[@]} paket via apt (sudo)..."
  run sudo apt-get update
  # Langkah wajib: gagal = berhenti jelas, tidak ditelan.
  run sudo apt-get install -y --no-install-recommends "${APT_PACKAGES[@]}" \
    || fail "apt-get install gagal. Periksa nama paket untuk rilis Debian Anda di atas."
fi

# --- 2. Versi library: berhenti jelas bila terlalu tua -----------------------
if command -v pkg-config >/dev/null 2>&1; then
  if pkg-config --exists gtk4; then
    GTK_VER="$(pkg-config --modversion gtk4)"
    info "GTK4 terdeteksi: $GTK_VER"
    if ! pkg-config --atleast-version=4.10 gtk4; then
      fail "GTK4 $GTK_VER terlalu tua (butuh >= 4.10). Pakai Debian testing/sid atau backports."
    fi
  elif [ "$DRY_RUN" -eq 0 ] && [ "$SKIP_APT" -eq 0 ]; then
    fail "gtk4 tidak ditemukan pkg-config sesudah apt. libgtk-4-dev belum terpasang?"
  fi
  if [ "$DRY_RUN" -eq 0 ] && [ "$SKIP_APT" -eq 0 ]; then
    pkg-config --exists gtk4-layer-shell-0 \
      || fail "gtk4-layer-shell tidak ditemukan. Paket libgtk4-layer-shell-dev mungkin tidak ada di rilis Debian Anda (baru ada di trixie/testing ke atas); build manual dari https://github.com/wmww/gtk4-layer-shell"
  fi
fi

# --- 3. Rust: pakai cargo sistem bila cukup baru, else rustup ----------------
if ! command -v cargo >/dev/null 2>&1; then
  info "cargo tidak ada, memasang rustup (user-local)..."
  run bash -c 'curl --proto "=https" --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal'
  # shellcheck disable=SC1091
  [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
fi
command -v cargo >/dev/null 2>&1 || [ "$DRY_RUN" -eq 1 ] \
  || fail "cargo tetap tidak ditemukan sesudah rustup."

# --- 4. matugen: tidak ada di repo Debian, build via cargo -------------------
if ! command -v matugen >/dev/null 2>&1; then
  info "matugen tidak ada di repo Debian; membangun via cargo (bisa lama)..."
  run cargo install matugen --locked \
    || fail "Build matugen gagal. DawnShell tetap jalan tanpa matugen (tema wallpaper tidak dinamis), pasang manual: cargo install matugen"
fi

# --- 5. Umbriel: tidak ada di repo Debian ------------------------------------
if command -v umbriel >/dev/null 2>&1; then
  info "Umbriel terdeteksi: $(command -v umbriel)"
else
  echo "[dawnshell] Umbriel TIDAK ada di repo Debian dan tidak dipasang script ini." >&2
  echo "[dawnshell] DawnShell hanya untuk Umbriel. Build manual Umbriel dari sumbernya," >&2
  echo "[dawnshell] lalu jalankan ulang script ini. Installer TIDAK mengklaim sesi siap." >&2
  UMBRIEL_MISSING=1
fi

# --- 6. Build + pasang binary -------------------------------------------------
info "Build release kedua binary (CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}, bisa lama/panas)..."
run env CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release --bins --manifest-path "$REPO_DIR/Cargo.toml"
run mkdir -p "$BIN_DIR"
run install -Dm755 "$REPO_DIR/target/release/dawnshell" "$BIN_DIR/dawnshell"
run install -Dm755 "$REPO_DIR/target/release/dawnshell-settings" "$BIN_DIR/dawnshell-settings"

# --- 7. Config: default Frame dipaksa -----------------------------------------
run mkdir -p "$CFG_DIR" "$(dirname "$UMBRIEL_CFG")" "$HOME/.local/share/applications"
if [ -f "$CFG_DIR/settings.json" ]; then
  info "settings.json lama dipertahankan (backup .bak-debian-installer), bar_style dipaksa frame."
  run cp "$CFG_DIR/settings.json" "$CFG_DIR/settings.json.bak-debian-installer"
else
  run cp "$REPO_DIR/config/settings.json" "$CFG_DIR/settings.json"
fi
if [ "$DRY_RUN" -eq 0 ]; then
  python3 - "$CFG_DIR/settings.json" <<'PYEOF'
import json, sys
p = sys.argv[1]
with open(p) as f: d = json.load(f)
d["bar_style"] = "frame"  # wajib full bar, jangan campur mode lain
with open(p, "w") as f: json.dump(d, f, indent=2)
print("[dawnshell] bar_style dipaksa: frame")
PYEOF
fi
if [ -f "$REPO_DIR/config/umbriel.toml" ] && [ ! -f "$UMBRIEL_CFG" ]; then
  if [ "$DRY_RUN" -eq 0 ]; then
    sed "s|__HOME__|$HOME|g" "$REPO_DIR/config/umbriel.toml" > "$UMBRIEL_CFG"
  else
    echo "  DRY-RUN: tulis $UMBRIEL_CFG dari config/umbriel.toml"
  fi
fi

# Entri aplikasi Settings + autostart user
if [ "$DRY_RUN" -eq 0 ]; then
  cat > "$HOME/.local/share/applications/dawnshell-settings.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=DawnShell Settings
Exec=$BIN_DIR/dawnshell-settings
Icon=emblem-system-symbolic
Categories=Settings;
EOF
  mkdir -p "$HOME/.config/autostart"
  cat > "$HOME/.config/autostart/dawnshell.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=DawnShell
Exec=$BIN_DIR/dawnshell
X-GNOME-Autostart-enabled=true
EOF
fi

# --- 8. Sesi Wayland (butuh sudo, hanya bila Umbriel ada) ---------------------
if [ "$USER_ONLY" -eq 0 ] && command -v umbriel >/dev/null 2>&1; then
  info "Memasang sesi Wayland Umbriel (DawnShell) ke /usr/share/wayland-sessions (sudo)..."
  if [ "$DRY_RUN" -eq 0 ]; then
    printf '[Desktop Entry]\nName=Umbriel (DawnShell)\nExec=umbriel\nType=Application\nDesktopNames=Umbriel\n' \
      | sudo tee /usr/share/wayland-sessions/umbriel-dawnshell.desktop >/dev/null \
      || fail "Gagal menulis sesi Wayland."
  else
    echo "  DRY-RUN: tulis /usr/share/wayland-sessions/umbriel-dawnshell.desktop"
  fi
fi

info "Selesai. Binary: $BIN_DIR/dawnshell + dawnshell-settings"
if [ "${UMBRIEL_MISSING:-0}" -eq 1 ]; then
  info "INGAT: Umbriel belum ada, sesi DawnShell belum bisa masuk sebelum Umbriel terpasang."
fi
info "Pastikan $BIN_DIR ada di PATH, lalu logout dan pilih sesi Umbriel (DawnShell)."
