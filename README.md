# cs2-demo

A CS2 demo analyzer: match stats plus aim, movement and utility metrics, with
coaching notes on what to improve.

Parsing is done by [awpy](https://docs.rs/awpy) (Rust). This project adds the
analysis on top.

## Usage

```bash
cargo install --path crates/cli        # installs the `cs2a` command
cs2a maps update                       # one-time: map meshes for line-of-sight metrics (~50 MB)

cs2a analyze                           # newest demo in your CS2 replays folder (saved to history)
cs2a analyze path/to/match.dem         # a specific demo
cs2a analyze --player "name"           # someone else (SteamID64 or part of a name)
cs2a analyze --json                    # full report as JSON
cs2a import                            # save every demo in your replays folder (or pass files/folders)
cs2a history                           # your saved matches, newest first
cs2a trends --last 10                  # last 10 matches vs the 10 before, plus per-map results
```

If you don't pass `--player`, the report is for the Steam account logged in on
this machine (read from `loginusers.vdf`).

## Match history

Matches are stored in SQLite at `~/.local/share/cs2-demo/matches.db` (change it
with `--db` or `CS2A_DB`). Every player in the demo is saved, not just you, so
lobby comparisons are possible later. Demos are identified by a hash of their
contents, so importing the same file twice does nothing. Bump
`ANALYSIS_VERSION` in `crates/analysis/src/lib.rs` when metrics change, and
`cs2a import` will re-analyze any stored demo it comes across again.

Valve demos come with a `.dem.info` file. When it's present, the real match
time and Valve match ID are read from it. Otherwise the demo file's date is used.

Trends combine matches by volume (accuracy over 10 matches is total hits ÷
total shots), so one short match can't skew them. Tracked metrics are defined in
`crates/analysis/src/trends.rs`.

## Line of sight

Crosshair placement, reaction time and time to damage need to know when an
enemy *appears*. That comes from ray casts against each map's collision mesh,
from awpy's data releases ([awpy-data](https://github.com/pnxenopoulos/awpy-data),
`geometry.zip`). `cs2a maps update` downloads them into
`~/.local/share/cs2-demo/maps` (change with `--maps` or `CS2A_MAPS`); `cs2a maps
status` lists them. Without a mesh for the demo's map those metrics are skipped.

An enemy counts as seen while there is a clear line from your eyes to their
head or chest, no smoke in between, and they are on your screen (inside CS2's
default field of view). A sighting starts when that begins after at least a
second without it. Positions are sampled every 2 ticks. On the test demo, 100 of
the 103 gun kills that weren't wallbangs or through smoke were preceded by a
sighting of the victim.

The game's own "spotted" flag can't be used for this: it is only set once an
enemy is already near the observer's crosshair, which makes everyone's
placement and reaction look far better than it is.

## Layout

| Crate | What it does |
|---|---|
| `crates/analysis` | `analyze(path, maps_dir) -> MatchReport`: awpy stats plus the metrics in `metrics.rs`, line of sight in `engagements.rs` and the coaching rules in `insights.rs` |
| `crates/store` | SQLite match history: save reports, read a player's matches |
| `crates/cli` | `cs2a` binary: analyze, import, history, trends, maps |

Examples in `crates/analysis/examples` help when adding or checking a metric:
`probe` (raw awpy rows), `fields` (a class's networked fields), `sightings`
(line-of-sight coverage and crosshair angles) and `sprays` (each spray, bullet by
bullet). Run one with `cargo run --release -p cs2-analysis --example <name> -- …`.

## Metrics

- **Aim:** accuracy, first-bullet accuracy (first shot after a 0.5 s pause), spray accuracy (bullets 4+ of a full-auto spray), headshot share of hits, kill distance, kills by weapon
- **When an enemy appears:** crosshair distance from their head (median, share within 5°, and whether it sits low), reaction time to your first shot, time to damage
- **Movement:** shots fired above 34% of the weapon's max speed (missed counter-strafe), mid-air and crouched shots, speed at shot
- **Utility:** grenades thrown, enemies and teammates flashed, blind seconds, flash assists, HE and fire damage, grenade value still held at death
- **Deaths:** traded share, died while blind or reloading
- **From awpy:** K/D/A, ADR, KAST, HS%, opening duels, multi-kills, clutches

The coaching thresholds in `insights.rs` are rules of thumb until real baselines exist.

## Roadmap

1. ~~Parse a local demo and print stats~~
2. ~~More metrics: time to damage, crosshair placement, reaction time, spray control~~
3. ~~Store matches and show trends over time~~
4. Fetch new matchmaking demos automatically (share codes, Game Coordinator bot)
5. Import FACEIT demos to build baselines per skill level
6. Web dashboard
