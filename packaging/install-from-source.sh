#!/usr/bin/env bash
# Install (or update) the prem-track-btw CLI and the prem-track-gui desktop app, with its trainer, from this checkout.
#
#   install-from-source.sh            CLI and desktop app
#   install-from-source.sh --cli      CLI only
#   install-from-source.sh --check    only check prerequisites, install nothing
#   install-from-source.sh --uninstall
#   install-from-source.sh --features ai      the AI coach on the CPU only, or none for no AI
#                                 coach; the default, vulkan, runs it on the GPU
#                                 (any make). Goes with the default mode or --cli
#
# Run from anywhere; paths are resolved from the repo root.
set -euo pipefail

repo="$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
app_id="io.github.PremTrackBtw"
apps_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
desktop="$apps_dir/$app_id.desktop"
cargo_bin="${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}/bin"
icons_dir="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor"
# Before the app was named PremTrackBtw: the packages that installed
# cs2a and cs2a-gnome, and their launcher.
old_packages=(cs2-gnome cs2-cli)
# In 0.2.0 the app's crate had a name of its own: the app of this name replaces it.
old_app=prem-track-desktop
old_desktop="$apps_dir/io.github.cs2a.Dashboard.desktop"

# Removes the programs and launcher of the old name, if they are installed.
remove_old() {
  [ "$mode" = cli ] || old_packages+=("$old_app")
  for pkg in "${old_packages[@]}"; do
    if cargo install --list | grep "^$pkg " >/dev/null; then
      cargo uninstall "$pkg" && echo "removed $pkg (the old name)"
    fi
  done
  if [ -f "$old_desktop" ]; then rm "$old_desktop" && echo "removed $old_desktop"; fi
}

mode="all"
features="vulkan"
while [ $# -gt 0 ]; do
  case "$1" in
    --cli) mode="cli" ;;
    --check) mode="check" ;;
    --uninstall) mode="uninstall" ;;
    --features)
      [ $# -ge 2 ] || { echo "--features needs a value: vulkan, ai or none" >&2; exit 2; }
      features="$2"; shift ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done
# The command and the app take the same features; vulkan (their default) and ai compile
# llama.cpp into them.
case "$features" in
  vulkan) feature_args=() ;;
  ai) feature_args=(--no-default-features --features ai) ;;
  none) feature_args=(--no-default-features) ;;
  *) echo "unknown feature: $features (use vulkan, ai or none)" >&2; exit 2 ;;
esac

if [ "$mode" = uninstall ]; then
  for pkg in prem-track-gui prem-track-trainer prem-track-btw; do
    cargo uninstall "$pkg" 2>/dev/null && echo "removed $pkg" || echo "$pkg was not installed"
  done
  remove_old
  for f in "$desktop" "$icons_dir/scalable/apps/$app_id.svg" "$icons_dir/symbolic/apps/$app_id-symbolic.svg"; do
    if [ -f "$f" ]; then rm "$f" && echo "removed $f"; fi
  done
  command -v update-desktop-database >/dev/null && update-desktop-database "$apps_dir" || true
  echo "Your match database and settings in ~/.local/share/prem-track-btw and ~/.config/prem-track-btw are kept."
  exit 0
fi

missing=0
need() { # need <what> <ok?> <hint>
  if [ "$2" = 1 ]; then echo "ok    $1"; else echo "MISSING $1: $3"; missing=1; fi
}
ok() { "$@" >/dev/null 2>&1 && echo 1 || echo 0; } # 1 if the command succeeds
has() { ok command -v "$1"; }

need cargo "$(has cargo)" "install Rust from https://rustup.rs"
if [ "$mode" != cli ]; then
  need pkg-config "$(has pkg-config)" "install pkg-config (Arch: pkgconf)"
  if command -v pkg-config >/dev/null; then
    lib() { # lib <pkg-config name> <Arch> <Fedora> <Debian/Ubuntu>
      need "$1" "$(ok pkg-config --exists "$1")" "Arch: pacman -S $2 · Fedora: dnf install $3 · Debian/Ubuntu: apt install $4"
    }
    lib xcb libxcb libxcb-devel libxcb1-dev
    lib xkbcommon libxkbcommon libxkbcommon-devel libxkbcommon-dev
    lib xkbcommon-x11 libxkbcommon-x11 libxkbcommon-x11-devel libxkbcommon-x11-dev
    lib fontconfig fontconfig fontconfig-devel libfontconfig-dev
    lib wayland-client wayland wayland-devel libwayland-dev
    lib alsa alsa-lib alsa-lib-devel libasound2-dev
  fi
fi
# The film's video encoder, in the trainer, needs these without the AI coach too.
if [ "$mode" != cli ]; then
  if [ "$(uname -m)" = x86_64 ]; then need nasm "$(has nasm)" "install nasm (the film's video encoder is built with it)"; fi
  if [ "$features" = none ]; then
    need cmake "$(has cmake)" "install cmake (the film's video encoder is built with it)"
    need "a C++ compiler" "$(has c++)" "Arch: pacman -S base-devel · Fedora: dnf install gcc-c++ · Debian/Ubuntu: apt install build-essential"
  fi
fi
if [ "$features" != none ]; then
  need cmake "$(has cmake)" "install cmake (llama.cpp is built with it)"
  need "a C++ compiler" "$(has c++)" "Arch: pacman -S base-devel · Fedora: dnf install gcc-c++ · Debian/Ubuntu: apt install build-essential"
fi
if [ "$features" = vulkan ]; then
  # What llama.cpp's Vulkan backend needs to build: without the headers its
  # CMake step fails a few minutes in.
  need "Vulkan headers" "$(ok test -f /usr/include/vulkan/vulkan.h)" \
    "Arch: pacman -S vulkan-headers · Fedora: dnf install vulkan-headers · Debian/Ubuntu: apt install libvulkan-dev"
  need "SPIR-V headers" "$(ok test -d /usr/include/spirv)" \
    "Arch: pacman -S spirv-headers · Fedora: dnf install spirv-headers-devel · Debian/Ubuntu: apt install spirv-headers"
  need "glslc (shader compiler)" "$(has glslc)" \
    "Arch: pacman -S shaderc · Fedora: dnf install glslc · Debian/Ubuntu: apt install glslc"
  need "Vulkan loader" "$(ok pkg-config --exists vulkan)" \
    "Arch: pacman -S vulkan-icd-loader · Fedora: dnf install vulkan-loader-devel · Debian/Ubuntu: apt install libvulkan-dev"
fi
if [ "$missing" = 1 ]; then
  echo "Install the missing pieces above, then run this again." >&2
  exit 1
fi
[ "$mode" = check ] && exit 0

cd "$repo"
# --force: the version number rarely changes, and without it cargo would
# keep an older build of the same version.
# --target-dir: cargo install otherwise builds in a new temporary folder each
# time, compiling everything (llama.cpp too, for minutes) from scratch, and
# for each of the programs. In the repo's own target/ they share one
# build, and the next install only rebuilds what changed.
install_args=(--locked --force --target-dir "$repo/target")
cargo install "${install_args[@]}" "${feature_args[@]}" --path crates/cli
# The new programs move the old data and settings folders on their first run.
if [ "$mode" = cli ]; then
  remove_old
  echo "Installed: $cargo_bin/prem-track-btw"
  exit 0
fi
cargo install "${install_args[@]}" "${feature_args[@]}" --path crates/desktop
cargo install "${install_args[@]}" --path crates/trainer
remove_old

# The desktop session often has no ~/.cargo/bin on its PATH, so point the
# launcher at the binary itself.
mkdir -p "$apps_dir"
sed "s|^Exec=.*|Exec=$cargo_bin/prem-track-gui|" "packaging/linux/$app_id.desktop" > "$desktop"
chmod 644 "$desktop"
# The app icon, found by the launcher's Icon= (the app ID) in the user's icon theme.
install -Dm644 crates/desktop/assets/icons/app.svg "$icons_dir/scalable/apps/$app_id.svg"
install -Dm644 crates/desktop/assets/icons/app-symbolic.svg "$icons_dir/symbolic/apps/$app_id-symbolic.svg"
# Refresh the theme's cache only if it has one; without one the desktop reads the folder.
if [ -f "$icons_dir/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null; then
  gtk-update-icon-cache -qtf "$icons_dir" || true
else
  touch "$icons_dir"
fi
# A complaint about the launcher is no reason to stop: everything is installed.
if command -v desktop-file-validate >/dev/null && ! desktop-file-validate "$desktop"; then
  echo "warning: desktop-file-validate complains about $desktop (see above)" >&2
fi
command -v update-desktop-database >/dev/null && update-desktop-database "$apps_dir" || true

echo
echo "Installed: $cargo_bin/prem-track-btw, $cargo_bin/prem-track-gui, $cargo_bin/prem-track-trainer"
echo "Launcher:  $desktop (search for \"PremTrackBtw\" in Activities)"
case ":$PATH:" in
  *":$cargo_bin:"*) ;;
  *) echo "Note: $cargo_bin is not on this shell's PATH, so type the full path or add it to PATH." ;;
esac
