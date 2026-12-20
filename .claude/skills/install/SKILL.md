---
name: install
description: Install, update or uninstall this repo's cs2a CLI and the cs2a-gnome desktop app (GTK 4 / libadwaita) on this machine, including the app-grid launcher. Use it whenever the user wants to install, reinstall, update or upgrade cs2a or "the app", get it into GNOME's app grid/Activities, put the latest build on their system after changes, or remove it, even if they don't say "install".
---

# Install cs2a

This repo builds two programs: `cs2a` (the CLI, `crates/cli`) and `cs2a-gnome`
(the desktop app, `crates/gnome`). `scripts/install.sh` installs both with
`cargo install` into `~/.cargo/bin` and puts a launcher in
`~/.local/share/applications`.

## Steps

1. **Pick the mode from the request.**
   - Both programs (the default, and what "update" or "reinstall" means):
     `.claude/skills/install/scripts/install.sh`
   - CLI only, e.g. on a machine without GTK: `… install.sh --cli`
   - AI reviews by Claude need no feature, only the `claude` command. For
     reviews by a local model as well, add `--features vulkan` to run it on the
     GPU (NVIDIA, AMD or Intel), or `--features ai` for CPU only.
     Check whether the installed build has it with
     `cs2a review --model gemma-12b` (a build without it says so), and keep
     the same one when updating: a plain install would silently drop it.
   - Removal: `… install.sh --uninstall`. It keeps the match database and
     settings; say so, and delete those only if the user asks in so many words,
     since they hold every analyzed match.

2. **Check prerequisites first:** `… install.sh --check`. If something is
   missing, the script prints the package to install for Arch, Fedora and
   Debian/Ubuntu. Don't run `sudo` or a package manager yourself: show the user
   the one command for their distro (this machine is Arch: `/etc/os-release`)
   and wait for them to run it, because installing system packages changes the
   whole system.

3. **Run the install** in the background or with a long timeout: a release
   build of both crates takes a few minutes from scratch and well under one
   when only this repo's code changed. With `--features`, the first build also
   compiles llama.cpp, which adds about 2 minutes. It builds in the repo's
   `target/`, so later installs reuse that build.

4. **Verify** and report what's installed:
   - `~/.cargo/bin/cs2a --version`
   - `ls -l ~/.cargo/bin/cs2a-gnome`
   - `grep ^Exec ~/.local/share/applications/io.github.cs2a.Dashboard.desktop`
     shows the absolute path to `cs2a-gnome`.

   Don't launch the app unless asked; it opens a window on the user's screen.
   If the user has it open, tell them to close and reopen it to get the new
   build (a running instance keeps the old one, and a second launch only
   raises the first window).

5. **First-run hints**, only when they apply:
   - No `~/.local/share/cs2-demo/maps/*.mesh`: suggest `cs2a maps update`
     (needed for crosshair placement and time to damage).
   - No `~/.local/share/cs2-demo/matches.db`: the app will be empty until
     `cs2a fetch` or `cs2a import` has run; the README's "Fetching your demos"
     section covers setup.

## Why the script does what it does

- **Absolute `Exec=` path.** GNOME starts launchers with the session's PATH,
  which usually lacks `~/.cargo/bin` (it does on this machine), so
  `Exec=cs2a-gnome` would silently fail from the app grid. The script rewrites
  the line to the installed binary instead of editing the repo's desktop file,
  which stays portable.
- **`--locked`** builds with the checked-in `Cargo.lock`, so the installed build
  matches what was tested.
- **`--force`** reinstalls even when the version number hasn't changed, which is
  almost always the case here; without it cargo can keep an older build.
- **`--target-dir`** points `cargo install` at the repo's `target/`. Without
  it, cargo builds each program in a new temporary folder and compiles
  everything, llama.cpp included, from scratch on every install.

## If the build fails

- `system-deps`/`pkg-config` errors naming `gtk4` or `libadwaita-1`: the
  development packages are missing or too old (GTK 4.18+ and libadwaita 1.7+
  are needed). Run `--check` and follow its hint.
- `glib-compile-resources` not found: install the distro's glib2 development
  package.
- Anything else: show the first error from cargo's output, not the whole log,
  and fix it in the code if it's this repo's.
