#!/usr/bin/env bash
# Install (or update) the cs2a CLI and the cs2a-gnome desktop app from this checkout.
#
#   install.sh            CLI and desktop app
#   install.sh --cli      CLI only (no GTK needed)
#   install.sh --check    only check prerequisites, install nothing
#   install.sh --uninstall
#   install.sh --features ai      the AI coach on the CPU only, or none for no AI
#                                 coach; the default, vulkan, runs it on the GPU
#                                 (any make). Goes with the default mode or --cli
#
# Run from anywhere; paths are resolved from the repo root.
set -euo pipefail

repo="$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
app_id="io.github.cs2a.Dashboard"
apps_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
desktop="$apps_dir/$app_id.desktop"
cargo_bin="${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}/bin"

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
# Both crates take the same features; vulkan (their default) and ai compile
# llama.cpp into them.
case "$features" in
  vulkan) feature_args=() ;;
  ai) feature_args=(--no-default-features --features ai) ;;
  none) feature_args=(--no-default-features) ;;
  *) echo "unknown feature: $features (use vulkan, ai or none)" >&2; exit 2 ;;
esac

if [ "$mode" = uninstall ]; then
  for pkg in cs2-gnome cs2-cli; do
    cargo uninstall "$pkg" 2>/dev/null && echo "removed $pkg" || echo "$pkg was not installed"
  done
  if [ -f "$desktop" ]; then
    rm "$desktop"
    command -v update-desktop-database >/dev/null && update-desktop-database "$apps_dir" || true
    echo "removed $desktop"
  fi
  echo "Your match database and settings in ~/.local/share/cs2-demo and ~/.config/cs2-demo are kept."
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
  need glib-compile-resources "$(has glib-compile-resources)" "install glib2 development files"
  if command -v pkg-config >/dev/null; then
    need "GTK 4.18+ ($(pkg-config --modversion gtk4 2>/dev/null || echo none))" \
      "$(ok pkg-config --atleast-version=4.18 gtk4)" \
      "Arch: pacman -S gtk4 · Fedora: dnf install gtk4-devel · Debian/Ubuntu: apt install libgtk-4-dev"
    need "libadwaita 1.7+ ($(pkg-config --modversion libadwaita-1 2>/dev/null || echo none))" \
      "$(ok pkg-config --atleast-version=1.7 libadwaita-1)" \
      "Arch: pacman -S libadwaita · Fedora: dnf install libadwaita-devel · Debian/Ubuntu: apt install libadwaita-1-dev"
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
# for each of the two programs. In the repo's own target/ both share one
# build, and the next install only rebuilds what changed.
install_args=(--locked --force --target-dir "$repo/target" "${feature_args[@]}")
cargo install "${install_args[@]}" --path crates/cli
if [ "$mode" = cli ]; then
  echo "Installed: $cargo_bin/cs2a"
  exit 0
fi
cargo install "${install_args[@]}" --path crates/gnome

# The desktop session often has no ~/.cargo/bin on its PATH, so point the
# launcher at the binary itself.
mkdir -p "$apps_dir"
sed "s|^Exec=.*|Exec=$cargo_bin/cs2a-gnome|" "crates/gnome/data/$app_id.desktop" > "$desktop"
chmod 644 "$desktop"
# A complaint about the launcher is no reason to stop: everything is installed.
if command -v desktop-file-validate >/dev/null && ! desktop-file-validate "$desktop"; then
  echo "warning: desktop-file-validate complains about $desktop (see above)" >&2
fi
command -v update-desktop-database >/dev/null && update-desktop-database "$apps_dir" || true

echo
echo "Installed: $cargo_bin/cs2a, $cargo_bin/cs2a-gnome"
echo "Launcher:  $desktop (search for \"cs2a\" in Activities)"
case ":$PATH:" in
  *":$cargo_bin:"*) ;;
  *) echo "Note: $cargo_bin is not on this shell's PATH, so type the full path or add it to PATH." ;;
esac
