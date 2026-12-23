#!/usr/bin/env bash
# Check that an installed package runs: smoke-test.sh <command> <app>, each one
# argument (may hold arguments of its own). Needs xvfb-run and dbus-run-session.
set -euo pipefail

# shellcheck disable=SC2086 # split into words on purpose
$1 --version
# The app has to stay open until it is stopped, which `timeout` reports as 124.
log="$(mktemp)"
status=0
# shellcheck disable=SC2086
GDK_BACKEND=x11 GSK_RENDERER=cairo HOME="$(mktemp -d)" \
  xvfb-run -a dbus-run-session -- timeout 15 $2 > "$log" 2>&1 || status=$?
cat "$log"
if [ "$status" != 124 ]; then echo "the app stopped by itself ($status)" >&2; exit 1; fi
if grep -iE 'panicked|error while loading|symbol lookup|Failed to load icon|Unrecognized image' "$log"; then exit 1; fi
echo "the app runs"
