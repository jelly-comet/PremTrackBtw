#!/usr/bin/env bash
# Install (or update) the cs2a CLI and the cs2a-gnome desktop app from this checkout.
#
#   install.sh            CLI and desktop app
#   install.sh --cli      CLI only (no GTK needed)
#   install.sh --check    only check prerequisites, install nothing
#   install.sh --uninstall
#
# Run from anywhere; paths are resolved from the repo root.
set -euo pipefail

repo="$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
app_id="io.github.cs2a.Dashboard"
apps_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
desktop="$apps_dir/$app_id.desktop"
cargo_bin="${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}/bin"

mode="all"
case "${1:-}" in
  --cli) mode="cli" ;;
  --check) mode="check" ;;
  --uninstall) mode="uninstall" ;;
  "") ;;
  *) echo "unknown option: $1" >&2; exit 2 ;;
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
has() { command -v "$1" >/dev/null 2>&1 && echo 1 || echo 0; }

need cargo "$(has cargo)" "install Rust from https://rustup.rs"
if [ "$mode" != cli ]; then
  need pkg-config "$(has pkg-config)" "install pkg-config (Arch: pkgconf)"
  need glib-compile-resources "$(has glib-compile-resources)" "install glib2 development files"
  if command -v pkg-config >/dev/null; then
    gtk_ok=$(pkg-config --atleast-version=4.18 gtk4 && echo 1 || echo 0)
    adw_ok=$(pkg-config --atleast-version=1.7 libadwaita-1 && echo 1 || echo 0)
    need "GTK 4.18+ ($(pkg-config --modversion gtk4 2>/dev/null || echo none))" "$gtk_ok" \
      "Arch: pacman -S gtk4 · Fedora: dnf install gtk4-devel · Debian/Ubuntu: apt install libgtk-4-dev"
    need "libadwaita 1.7+ ($(pkg-config --modversion libadwaita-1 2>/dev/null || echo none))" "$adw_ok" \
      "Arch: pacman -S libadwaita · Fedora: dnf install libadwaita-devel · Debian/Ubuntu: apt install libadwaita-1-dev"
  fi
fi
if [ "$missing" = 1 ]; then
  echo "Install the missing pieces above, then run this again." >&2
  exit 1
fi
[ "$mode" = check ] && exit 0

cd "$repo"
# --force: the version number rarely changes, and without it cargo would
# keep an older build of the same version.
cargo install --locked --force --path crates/cli
if [ "$mode" = cli ]; then
  echo "Installed: $cargo_bin/cs2a"
  exit 0
fi
cargo install --locked --force --path crates/gnome

# The desktop session often has no ~/.cargo/bin on its PATH, so point the
# launcher at the binary itself.
mkdir -p "$apps_dir"
sed "s|^Exec=.*|Exec=$cargo_bin/cs2a-gnome|" "crates/gnome/data/$app_id.desktop" > "$desktop"
chmod 644 "$desktop"
command -v desktop-file-validate >/dev/null && desktop-file-validate "$desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$apps_dir" || true

echo
echo "Installed: $cargo_bin/cs2a, $cargo_bin/cs2a-gnome"
echo "Launcher:  $desktop (search for \"cs2a\" in Activities)"
case ":$PATH:" in
  *":$cargo_bin:"*) ;;
  *) echo "Note: $cargo_bin is not on this shell's PATH, so type the full path or add it to PATH." ;;
esac
