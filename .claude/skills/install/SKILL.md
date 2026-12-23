---
name: install
description: Install, update or uninstall this repo's prem-track-btw CLI and the prem-track-gui desktop app (GTK 4 / libadwaita) on this machine, including the app-grid launcher. Use it whenever the user wants to install, reinstall, update or upgrade PremTrackBtw or "the app", get it into GNOME's app grid/Activities, put the latest build on their system after changes, or remove it, even if they don't say "install".
---

# Install PremTrackBtw

This repo builds two programs: `prem-track-btw` (the CLI, `crates/cli`) and `prem-track-gui`
(the desktop app, `crates/gnome`). `scripts/install.sh` installs both with
`cargo install` into `~/.cargo/bin` and puts a launcher in
`~/.local/share/applications`.

## Steps

1. **Pick the mode from the request.**
   - Both programs (the default, and what "update" or "reinstall" means):
     `.claude/skills/install/scripts/install.sh`
   - CLI only, e.g. on a machine without GTK: `… install.sh --cli`
   - AI reviews run a model with llama.cpp, which both programs build with
     by default on the GPU through Vulkan (NVIDIA, AMD or Intel). Only if the
     user asks: `--features ai` for CPU only, `--features none` for no AI
     reviews (and no llama.cpp to compile). Keep the same choice when updating.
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
   when only this repo's code changed. The first build also compiles
   llama.cpp, which adds about 2 minutes (not with `--features none`). It builds in the repo's
   `target/`, so later installs reuse that build.

4. **Verify** and report what's installed:
   - `~/.cargo/bin/prem-track-btw --version`
   - `ls -l ~/.cargo/bin/prem-track-gui`
   - `grep ^Exec ~/.local/share/applications/io.github.PremTrackBtw.desktop`
     shows the absolute path to `prem-track-gui`.

   Don't launch the app unless asked; it opens a window on the user's screen.
   If the user has it open, tell them to close and reopen it to get the new
   build (a running instance keeps the old one, and a second launch only
   raises the first window).

5. **First-run hints**, only when they apply:
   - No `~/.local/share/prem-track-btw/maps/*.mesh`: suggest `prem-track-btw maps update`
     (needed for crosshair placement and time to damage).
   - No `~/.local/share/prem-track-btw/matches.db`: the app will be empty until
     its Sync, `prem-track-btw fetch` or `prem-track-btw import` has run. The Steam settings and
     login for Sync are in the app's Preferences (Ctrl+,); the README's
     "Fetching your demos" section covers them.
   - No `.gguf` in the models folder: AI reviews need a model, downloaded
     under Preferences → AI Models or with `prem-track-btw model pull`. The
     folder is `models_dir` in `~/.config/prem-track-btw/ai.toml` when that
     is set (`grep ^models_dir ~/.config/prem-track-btw/ai.toml`), else
     `~/.local/share/prem-track-btw/models`; it is changed under
     Preferences → AI Models. Don't suggest a download because the default
     folder is empty while another one is set.

## Why the script does what it does

- **Absolute `Exec=` path.** GNOME starts launchers with the session's PATH,
  which usually lacks `~/.cargo/bin` (it does on this machine), so
  `Exec=prem-track-gui` would silently fail from the app grid. The script rewrites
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
