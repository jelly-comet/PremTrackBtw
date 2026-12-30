#!/usr/bin/env bash
# Install PremTrackBtw from this folder: the prem-track-gui desktop app, its
# launcher and the prem-track-btw command. Run it again with a newer version to
# update.
#
#   ./install.sh                             for you only, into ~/.local
#   sudo ./install.sh --prefix /usr/local    for everyone
#   ./install.sh --uninstall                 with the same --prefix, if any
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
app_id="io.github.PremTrackBtw"
prefix="$HOME/.local"
uninstall=0
while [ $# -gt 0 ]; do
  case "$1" in
    --prefix)
      [ -n "${2:-}" ] || { echo "--prefix needs a folder" >&2; exit 2; }
      prefix="$(realpath -m "$2")"; shift ;;
    --uninstall) uninstall=1 ;;
    -h | --help) sed -n '2,/^set /{/^#/s/^# \{0,1\}//p}' "$0"; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
  shift
done

files=(
  bin/prem-track-btw
  bin/prem-track-gui
  bin/prem-track-trainer
  "share/applications/$app_id.desktop"
  "share/icons/hicolor/scalable/apps/$app_id.svg"
  "share/icons/hicolor/symbolic/apps/$app_id-symbolic.svg"
  share/licenses/prem-track-btw/LICENSE
  share/licenses/prem-track-btw/THIRD-PARTY.txt
  "share/metainfo/$app_id.metainfo.xml"
)

refresh() { # have the desktop notice the launcher and icon
  if command -v update-desktop-database >/dev/null; then update-desktop-database -q "$prefix/share/applications" || true; fi
  if [ -f "$prefix/share/icons/hicolor/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null; then
    gtk-update-icon-cache -qtf "$prefix/share/icons/hicolor" || true
  fi
}

if [ "$uninstall" = 1 ]; then
  for f in "${files[@]}"; do
    if [ -f "$prefix/$f" ]; then rm "${prefix:?}/${f:?}" && echo "removed $prefix/$f"; fi
  done
  refresh
  echo "Your match database and settings in ~/.local/share/prem-track-btw and ~/.config/prem-track-btw are kept."
  exit 0
fi

# Libraries that are missing, or too old for the app or its trainer.
problems="$(LC_ALL=C ldd -r "$here/bin/prem-track-gui" "$here/bin/prem-track-trainer" 2>&1 |
  grep -E 'not found|undefined symbol' | awk '!seen[$0]++' || true)"
if [ -n "$problems" ]; then
  echo "This system can't run the app:" >&2
  echo "$problems" | head -5 >&2
  cat >&2 <<'HELP'

It needs glibc 2.41 or newer, the Vulkan loader, xkbcommon, ALSA and OpenMP:
  Arch           sudo pacman -S vulkan-icd-loader libxkbcommon-x11 alsa-lib gcc-libs
  Fedora 42+     sudo dnf install vulkan-loader libxkbcommon-x11 alsa-lib libgomp
  Debian 13+, Ubuntu 25.04+
                 sudo apt install libvulkan1 libxkbcommon-x11-0 libasound2t64 libgomp1
On an older system, use the Flatpak instead: it brings its own.
HELP
  exit 1
fi

for f in "${files[@]}"; do
  mode=644
  case "$f" in bin/*) mode=755 ;; esac
  install -Dm"$mode" "$here/$f" "$prefix/$f"
done
# The desktop session often has no ~/.local/bin on its PATH, so the launcher
# names the program in full.
sed -i "s|^Exec=.*|Exec=\"$prefix/bin/prem-track-gui\"|" "$prefix/share/applications/$app_id.desktop"
refresh

echo "Installed into $prefix. Look for PremTrackBtw among your apps."
case ":$PATH:" in
  *":$prefix/bin:"*) ;;
  *) echo "For the prem-track-btw command, add $prefix/bin to your PATH." ;;
esac
