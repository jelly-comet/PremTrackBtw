#!/usr/bin/env bash
# Collect the built programs and everything of GTK they need into
# dist/windows/PremTrackBtw, for installer.iss. Run in MSYS2's UCRT64 shell.
set -euo pipefail

repo="$(cd "$(dirname "$0")/../.." && pwd)"
bin_dir="${BIN_DIR:-$repo/target/release}"
root=/ucrt64
out="$repo/dist/windows/PremTrackBtw"
rm -rf "${repo:?}/dist/windows/PremTrackBtw"
mkdir -p "$out/bin" "$out/lib" "$out/share/glib-2.0/schemas" "$out/share/icons" "$out/share/licenses"

for program in prem-track-btw prem-track-gui; do strip -o "$out/bin/$program.exe" "$bin_dir/$program.exe"; done
# GTK starts other programs, such as the browser, through these.
cp "$root"/bin/gspawn-win64-helper{,-console}.exe "$out/bin/"
# How GTK reads images; SVG icons need librsvg's plugin.
cp -r "$root/lib/gdk-pixbuf-2.0" "$out/lib/"
find "$out/lib" -name '*.a' -delete
# MSYS2 lists the plugins when it installs them. Below the app's own folder they
# are found by a relative path; one from this machine would fail elsewhere.
while read -r cache; do
  sed -i -E 's#^"[^"]*[/\\]+(lib[/\\]+gdk-pixbuf-2\.0[/\\])#"\1#' "$cache"
  if grep -E '^"([A-Za-z]:|/).*\.dll"' "$cache"; then echo "absolute paths in $cache" >&2; exit 1; fi
done < <(find "$out/lib" -name loaders.cache)

declare -A packages
own() { # remember the package a file is from
  local package
  package="$(pacman -Qqo "$1")"
  packages[$package]=1
}

# Every DLL of MSYS2's the programs load, and those these load. The others are
# Windows' own.
queue=("$out"/bin/*.exe)
while read -r plugin; do queue+=("$plugin"); done < <(find "$out/lib" -name '*.dll')
while [ ${#queue[@]} -gt 0 ]; do
  file="${queue[0]}"
  queue=("${queue[@]:1}")
  while read -r dll; do
    if [ -f "$root/bin/$dll" ] && [ ! -f "$out/bin/$dll" ]; then
      cp "$root/bin/$dll" "$out/bin/"
      own "$root/bin/$dll"
      queue+=("$out/bin/$dll")
    fi
  done < <(objdump -p "$file" | sed -n 's/^\s*DLL Name: \(\S*\)\s*$/\1/p')
done

cp "$root"/share/glib-2.0/schemas/org.gtk.gtk4.*.xml "$out/share/glib-2.0/schemas/"
glib-compile-schemas "$out/share/glib-2.0/schemas"
cp -r "$root"/share/icons/{Adwaita,hicolor} "$out/share/icons/"
own "$root/share/icons/Adwaita/index.theme"
own "$root/bin/librsvg-2-2.dll"

mkdir -p "$out/share/licenses/prem-track-btw"
cp "$repo/LICENSE" "$out/share/licenses/prem-track-btw/"
# The licences of what is bundled ask to be passed on with it.
for package in "${!packages[@]}"; do
  licence="$root/share/licenses/${package#mingw-w64-ucrt-x86_64-}"
  if [ -d "$licence" ]; then cp -r "$licence" "$out/share/licenses/"; else echo "no licence files: $package"; fi
done
echo "$(find "$out/bin" -name '*.dll' | wc -l) DLLs, $(du -sh "$out" | cut -f1)"
