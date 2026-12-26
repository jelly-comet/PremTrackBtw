#!/bin/sh
# Downloads the map files into the folder given: walkable areas of CS:GO (from awpy 1.3.1) and,
# for CS2, walkable areas, solid geometry and place names (from awpy-data, pinned).
# They are Valve's: use them, do not add them to this repository.
set -eu
mkdir -p "$1/csgo" "$1/navs" "$1/geo"; cd "$1"
base=https://github.com/pnxenopoulos/awpy-data/releases/download/2000955
for f in geometry.zip navs.zip callouts.json; do [ -f $f ] || curl -sfL --retry 4 -o $f $base/$f; done
unzip -qo geometry.zip -d geo; unzip -qo navs.zip -d navs
pip download -q awpy==1.3.1 --no-deps --no-binary :all: -d . 2>/dev/null || pip download -q awpy==1.3.1 --no-deps -d .
tar xzf awpy-1.3.1.tar.gz -C csgo --strip-components=4 awpy-1.3.1/awpy/data/nav
