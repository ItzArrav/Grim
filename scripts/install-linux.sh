#!/usr/bin/env bash
set -euo pipefail

# Installer / builder for Grim on Linux Mint XFCE, Ubuntu, and Fedora.
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

echo "[grim] Detecting Linux distribution..."
if command -v apt-get >/dev/null 2>&1; then
    echo "[grim] Installing Ubuntu / Linux Mint build + runtime dependencies..."
    sudo apt-get update
    sudo apt-get install -y \
        build-essential cmake clang libclang-dev pkg-config \
        libasound2-dev libxkbcommon-dev libwayland-dev libx11-dev libdbus-1-dev \
        curl xdotool xclip pipewire-bin
    # Wayland injection helpers (best-effort; some older Mint releases don't need them on X11)
    sudo apt-get install -y ydotool wl-clipboard wtype 2>/dev/null || true
    sudo apt-get install -y libvulkan-dev glslc 2>/dev/null || true
elif command -v dnf >/dev/null 2>&1; then
    echo "[grim] Installing Fedora build + runtime dependencies..."
    sudo dnf install -y \
        gcc-c++ cmake clang clang-devel pkg-config \
        alsa-lib-devel libxkbcommon-devel wayland-devel libX11-devel dbus-devel \
        curl xdotool xclip pipewire-utils
    sudo dnf install -y ydotool wl-clipboard wtype 2>/dev/null || true
    sudo dnf install -y vulkan-loader-devel glslc 2>/dev/null || true
else
    echo "[grim] Unsupported package manager (install build-essential, cmake, clang, alsa-lib-dev, dbus-dev, xdotool manually)."
fi

if ! command -v cargo >/dev/null 2>&1; then
    echo "[grim] Installing Rust toolchain via rustup..."
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
    # shellcheck disable=SC1091
    source "$HOME/.cargo/env"
fi

# Global hotkey capture uses non-exclusive /dev/input/event* evdev reads (works on both X11 and Wayland).
if ! id -nG "$USER" | tr ' ' '\n' | grep -qx input; then
    echo "[grim] Adding $USER to the 'input' group for global hotkey support..."
    sudo usermod -aG input "$USER"
    NEED_RELOGIN=1
else
    NEED_RELOGIN=0
fi

mkdir -p models
if [ ! -f models/ggml-base-q5_1.bin ]; then
    echo "[grim] Downloading default ggml-base-q5_1.bin (~57 MB)..."
    curl -L --fail --progress-bar \
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base-q5_1.bin" \
        -o models/ggml-base-q5_1.bin
fi

if command -v glslc >/dev/null 2>&1; then
    echo "[grim] Building release binary with Vulkan GPU support..."
    if ! cargo build --release --features gpu; then
        echo "[grim] Vulkan GPU build failed; falling back to CPU release build..."
        cargo build --release
    fi
else
    echo "[grim] glslc not found; building CPU release binary..."
    cargo build --release
fi

mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.config/grim"
cp -f target/release/grim "$HOME/.local/bin/grim"
chmod +x "$HOME/.local/bin/grim"

cat > "$HOME/.local/share/applications/grim.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Grim
Comment=Low-memory dictation tray app
Exec="$HOME/.local/bin/grim" --config "$ROOT/grim.toml" --ui
Terminal=false
Categories=Utility;AudioVideo;
EOF

if [ "${XDG_SESSION_TYPE:-}" = "wayland" ] && command -v ydotoold >/dev/null 2>&1; then
    echo "[grim] Wayland detected: ensure ydotoold is running for text injection (e.g. 'systemctl --user enable --now ydotool')."
fi

echo
echo "[grim] Installed to $HOME/.local/bin/grim"
echo "[grim] Run silently in tray:  grim --config \"$ROOT/grim.toml\""
echo "[grim] Open dashboard:        grim --config \"$ROOT/grim.toml\" --ui"
if [ "$NEED_RELOGIN" = "1" ]; then
    echo "[grim] NOTE: Log out and log back in once so your 'input' group membership activates global hotkeys."
fi
