#!/bin/sh
# Everything the page shows, from the found lists: build.sh OUTDIR MAP...
# Two of the three kinds run at a time: a list takes a few gigabytes of memory.
here=$(dirname "$0"); out=$1; shift; mkdir -p "$out"
pro=$(for m in "$@"; do [ $m = cache ] || echo $m; done)   # Cache has no pro demos to learn from
one() { nice python3 "$here/learn.py" $1 $pro > "$out/../learn-$1.log" 2>&1 && for m in $maps; do nice python3 "$here/pick.py" $m $1 "$out" $2 || return 1; done; }
maps="$*"
{ one smoke 21 & one fire 15 & wait; one flash 12; } 2>&1 | tee "$out/../pick.log"
python3 "$here/floor.py" "$out" "$@" && python3 "$here/meta.py" "$out" && cp "$here/index.html" "$out/"
