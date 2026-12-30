#!/usr/bin/env bash
# Check that an installed package runs: smoke-test.sh <command> <app> [<trainer>],
# each one argument (may hold arguments of its own). Needs xvfb-run and dbus-run-session,
# and Mesa, which draws the app on the CPU where there is no graphics card.
set -euo pipefail

# shellcheck disable=SC2086 # split into words on purpose
$1 --version
home="$(mktemp -d)"
log="$home/log"
# A runtime folder of its own, so that the services this starts leave those of a
# desktop session alone.
mkdir -m 700 "$home/run"
# Each has to stay open until it is stopped, which `timeout` reports as 124.
stays_open() { # stays_open <what> <program>
  local status=0
  # shellcheck disable=SC2086
  env -u WAYLAND_DISPLAY -u XDG_DATA_HOME -u XDG_CONFIG_HOME HOME="$home" XDG_RUNTIME_DIR="$home/run" LIBGL_ALWAYS_SOFTWARE=1 \
    xvfb-run -a -s "-screen 0 1280x860x24" dbus-run-session -- timeout 15 $2 > "$log" 2>&1 || status=$?
  cat "$log"
  if [ "$status" != 124 ]; then echo "the $1 stopped by itself ($status)" >&2; exit 1; fi
  if grep -iE 'panicked|error while loading|symbol lookup' "$log"; then exit 1; fi
}
stays_open app "$2"
# It makes its database once its window opens.
if [ ! -f "$home/.local/share/prem-track-btw/matches.db" ]; then echo "the app did not get to start" >&2; exit 1; fi
echo "the app runs"
if [ $# -gt 2 ]; then stays_open trainer "$3"; echo "the trainer runs"; fi
