#!/usr/bin/env bash
# Collect the built programs and the DLLs they need into
# dist/windows/PremTrackBtw, for installer.iss. Run in MSYS2's UCRT64 shell.
set -euo pipefail

repo="$(cd "$(dirname "$0")/../.." && pwd)"
bin_dir="${BIN_DIR:-$repo/target/release}"
root=/ucrt64
out="$repo/dist/windows/PremTrackBtw"
rm -rf "${repo:?}/dist/windows/PremTrackBtw"
mkdir -p "$out/bin" "$out/share/licenses/prem-track-btw"

strip -o "$out/bin/prem-track-btw.exe" "$bin_dir/prem-track-btw.exe"
# The app keeps the name it is installed under, whatever its crate is called.
strip -o "$out/bin/prem-track-gui.exe" "$bin_dir/prem-track-desktop.exe"

# Every DLL of MSYS2's the programs load, and those these load: the C++ runtime,
# OpenMP and the Vulkan loader, for the AI features. The others are Windows' own.
declare -A packages
queue=("$out"/bin/*.exe)
while [ ${#queue[@]} -gt 0 ]; do
  file="${queue[0]}"
  queue=("${queue[@]:1}")
  while read -r dll; do
    if [ -f "$root/bin/$dll" ] && [ ! -f "$out/bin/$dll" ]; then
      cp "$root/bin/$dll" "$out/bin/"
      package="$(pacman -Qqo "$root/bin/$dll")"
      packages[$package]=1
      queue+=("$out/bin/$dll")
    fi
  done < <(objdump -p "$file" | sed -n 's/^\s*DLL Name: \(\S*\)\s*$/\1/p')
done

cp "$repo/LICENSE" "$out/share/licenses/prem-track-btw/"
"$repo/packaging/notices.sh" x86_64-pc-windows-gnu > "$out/share/licenses/prem-track-btw/THIRD-PARTY.txt"
# The licences of what is bundled ask to be passed on with it.
for package in "${!packages[@]}"; do
  licence="$root/share/licenses/${package#mingw-w64-ucrt-x86_64-}"
  if [ -d "$licence" ]; then cp -r "$licence" "$out/share/licenses/"; else echo "no licence files: $package"; fi
done
echo "$(find "$out/bin" -name '*.dll' | wc -l) DLLs, $(du -sh "$out" | cut -f1)"
