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

files=() names=() # the licence texts found, and whose each is
crates="$(cargo tree --locked -p prem-track-btw -p prem-track-gui -p prem-track-trainer -e normal --target "$target" --prefix none \
  -f '{p}|{l}' | tr -d '\r' | sed -E 's/ \((proc-macro|\*)\)//g' | grep -v ' (' | sort -u)"

echo "PremTrackBtw contains these Rust crates:"
echo
while IFS='|' read -r crate licence; do
  [ -n "$crate" ] || continue
  crate="${crate/ v/ }"
  echo "  $crate: $licence"
  for file in "$sources"/*/"${crate/ /-}"/{LICEN[SC]E,COPYING,NOTICE,UNLICENSE,licen[sc]e}*; do
    if [ -f "$file" ]; then files+=("$file") names+=("${crate% *}"); fi
  done
done <<< "$crates"
cat <<'END'

The win-chance engine was trained on other people's match data: ESTA by Peter
Xenopoulos and Claudio Silva (https://github.com/pnxenopoulos/esta, CC BY-SA
4.0), CS2CD (CC BY 4.0) and public CS2 demos. The full list is in
https://github.com/jelly-comet/PremTrackBtw/blob/master/research/win-engine/ENGINE.md
END
[ ${#files[@]} -gt 0 ] || { echo "no licence texts found below $sources" >&2; exit 1; }

# llama.cpp, which the AI features are built with, comes inside a crate.
for file in "$sources"/*/llama-cpp-sys-2-*/llama.cpp/LICENSE; do
  if [ -f "$file" ]; then files+=("$file") names+=("llama.cpp"); fi
done

# SVT-AV1, which makes the film's pictures, is only the source in a crate, and
# the crate around libopus has a licence of its own.
for file in "$sources"/*/hwcodec-svt-av1-src-*/upstream/{LICENSE,LICENSE-BSD2,PATENTS}.md; do
  if [ -f "$file" ]; then files+=("$file") names+=("SVT-AV1"); fi
done
for file in "$sources"/*/opusic-sys-*/opus/COPYING; do
  if [ -f "$file" ]; then files+=("$file") names+=("libopus"); fi
done

# The font of the trainer, and of the app on Linux systems that have none.
files+=(crates/desktop/assets/fonts/OFL.txt) names+=("Noto Sans")
# The font of the films.
files+=(crates/film/assets/fonts/OFL.txt) names+=("Barlow Condensed")

declare -A users texts # by a text's checksum: whose it is, and a file with it
i=0
while read -r sum _; do
  sum="${sum#\\}" # before the checksum of a file whose name has a backslash
  texts[$sum]="${files[i]}"
  users[$sum]+="${users[$sum]:+, }${names[i]}"
  i=$((i + 1))
done < <(sha256sum "${files[@]}")

for sum in $(printf '%s\n' "${!texts[@]}" | sort); do
  printf '\n%s\n%s\n\n' "--------------------------------------------------------------------------------" "${users[$sum]}:"
  tr -d '\r' < "${texts[$sum]}"
done
