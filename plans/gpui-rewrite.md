# Rewrite the desktop app from GTK to GPUI

Started 2026-12-24 on the branch `gpui`, released as 0.2.0 on 2026-12-25. The
GTK app is gone since; its last version is in the tag `v0.2.0`, in
`crates/gnome`.

## Decisions

- **Toolkit:** [GPUI](https://gpui.rs) 0.3 through `gpui-kit` 1.1, which pins
  the matching GPUI and adds the components: sidebar, selects, dialogs,
  notifications, tooltips.
- **Look:** GPUI Kit's own default dark theme and Lucide icons, not a copy of
  libadwaita. Only colours that mean something in CS2 are ours: Premier tiers,
  rating and scoreboard grades, T and CT.
- **A second crate, not an edit in place:** `crates/desktop`
  (`prem-track-desktop`) grows next to `crates/gnome`, so both can be run on
  the same data and compared until the end.
- **Shared code moves to `crates/view`:** the database reads, the settings
  file, wording and grades. Both apps use it. Logic that lives inside a GTK
  page is carried over with its tests, and the original goes with the GTK app.
- **No new features during the port.** Same pages, same texts, same settings
  file (`app.json`).

## How it is built

- `State` (one GPUI entity) holds the settings, the account and every read.
  A read is a shared task, kept until the next reload, so pages that need the
  same data wait for one read instead of starting their own.
- `Shell` draws the title bar, sidebar and page, and opens match pages.
- Each page is a view: it loads in the background, keeps its old content
  while it reloads, and drops a load that a newer one replaced.
- Charts, the radar, heatmaps and the crosshair preview are painted on a
  GPUI `canvas`.

## Steps

Each step ends with a build, tests, a look at it on a copy of real data, and a
commit. Progress pictures go to `plans/gpui-progress/` (made-up names only:
the repository is public).

- [x] 1. Shared crate, window, sidebar, dark theme, reload when the database changes
- [x] 2. Overview, Matches
- [x] 3. Match page: scoreboards and player breakdown
- [x] 4. Impact, Aim, Utility with trend charts; Compare; Economy
- [x] 5. Weapons with recoil plots, Crosshair, Gear
- [x] 6. Maps with heatmaps
- [x] 7. Replay
- [x] 8. AI: match review, round explanations, Report, Ask, Profile
- [x] 9. Sync, Preferences, first-run setup, About
- [x] 10. Parity check against the GTK app: its texts, shortcuts and actions compared with this app's
  - Still to try by hand, since tests can't: logging in to Steam and its Steam Guard code, a sync that
    fetches new matches, downloading a model, and the file and folder pickers
  - On Windows, only the first page was seen, in the workflow's picture
- [x] 11. Packaging: Windows without the GTK bundle, deb, rpm, AppImage, Flatpak, CI.
      The workflow built and started all of them for 0.2.0
- [x] 12. Remove `crates/gnome`, rename the program to `prem-track-gui`, update README and the install skill

## Risks

- **Graphics:** GPUI needs a working GPU driver (Vulkan or GL on Linux,
  DirectX 11 on Windows). On Linux, Mesa's drivers draw on the CPU where there
  is no graphics card, which works; the deb and rpm recommend them. Windows
  without a graphics card works too: the workflow's machine has none.
- **Fonts:** GPUI stops the app when it finds none of a few known fonts, so on
  Linux the app brings Noto Sans for systems without it.
- **GPUI is before 1.0:** versions are pinned in `Cargo.lock`; upgrade on purpose.
- **Accessibility:** GTK gave most of it for free. Buttons, lists and charts
  need labels of their own; checked in step 10.
- **Licence:** GPUI and GPUI Kit are Apache-2.0, which fits this MIT project;
  the packages include their notices, and those of all other crates
  (`packaging/notices.sh`).
