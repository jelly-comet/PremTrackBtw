#!/bin/sh
# The events behind the numbers, one .jsonl per demo, with the app's own code.
#     events.sh DEMO_DIR OUT_DIR SALT_FILE     # the salt has to be the same for every folder exam.py is given
# Needs: cargo build --release -p cs2-analysis --example hand_exam. Names every demo it can't read.
set -eu
tool=$(cd "$(dirname "$0")/../.." && pwd)/target/release/examples/hand_exam
HAND_SALT=$(cat "$3"); out=$2
export HAND_SALT tool out
mkdir -p "$out"
find "$1" -name '*.dem' | sort | xargs -P 6 -I{} sh -c '
    to=$out/$(basename "$1" .dem).jsonl
    if "$tool" "$1" > "$to.part"; then mv "$to.part" "$to"; else rm -f "$to.part"; echo "FAILED $1"; fi' sh {}
echo "$(find "$out" -name '*.jsonl' | wc -l) of $(find "$1" -name '*.dem' | wc -l) demos read"
