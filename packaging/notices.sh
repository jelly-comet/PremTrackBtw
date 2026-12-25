#!/usr/bin/env bash
# Print the licences of the Rust crates built into the programs, which ask to be
# passed on with them. Needs the crates' sources, so run it after the build.
#
#   notices.sh [target]     such as x86_64-pc-windows-gnu; this machine's by default
set -euo pipefail

cd "$(dirname "$0")/.."
target="${1:-$(rustc -vV | sed -n 's/^host: //p')}"
sources="${CARGO_HOME:-$HOME/.cargo}"
# Cargo on Windows uses the Windows home folder, not MSYS2's.
if command -v cygpath >/dev/null; then sources="$(cygpath -u "${CARGO_HOME:-$USERPROFILE/.cargo}")"; fi
sources="$sources/registry/src"

declare -A users texts # by a licence text's checksum: the crates with it, and a file with it
crates="$(cargo tree --locked -p prem-track-btw -p prem-track-desktop -e normal --target "$target" --prefix none \
  -f '{p}|{l}' | tr -d '\r' | sed -E 's/ \((proc-macro|\*)\)//g' | grep -v ' (' | sort -u)"

echo "PremTrackBtw contains these Rust crates:"
echo
while IFS='|' read -r crate licence; do
  [ -n "$crate" ] || continue
  crate="${crate/ v/ }"
  echo "  $crate: $licence"
  for file in "$sources"/*/"${crate/ /-}"/{LICEN[SC]E,COPYING,NOTICE,UNLICENSE,licen[sc]e}*; do
    [ -f "$file" ] || continue
    sum="$(sha256sum < "$file" | cut -d' ' -f1)"
    texts[$sum]="$file"
    users[$sum]+="${users[$sum]:+, }${crate% *}"
  done
done <<< "$crates"
[ ${#texts[@]} -gt 0 ] || { echo "no licence texts found below $sources" >&2; exit 1; }

# llama.cpp, which the AI features are built with, comes inside a crate.
for file in "$sources"/*/llama-cpp-sys-2-*/llama.cpp/LICENSE; do
  if [ -f "$file" ]; then
    sum="$(sha256sum < "$file" | cut -d' ' -f1)"
    texts[$sum]="$file"
    users[$sum]="llama.cpp"
  fi
done

# The font for Linux systems that have none.
font=crates/desktop/assets/fonts/OFL.txt
sum="$(sha256sum < "$font" | cut -d' ' -f1)"
texts[$sum]="$font"
users[$sum]="Noto Sans"

for sum in $(printf '%s\n' "${!texts[@]}" | sort); do
  printf '\n%s\n%s\n\n' "--------------------------------------------------------------------------------" "${users[$sum]}:"
  tr -d '\r' < "${texts[$sum]}"
done
