# cs2-demo

A CS2 demo analyzer: match stats plus aim, movement and utility metrics, with
coaching notes on what to improve.

Parsing is done by [awpy](https://docs.rs/awpy) (Rust). This project adds the
analysis on top.

## Usage

```bash
cargo install --path crates/cli        # installs the `cs2a` command
cargo install --path crates/gnome      # optional: the `cs2a-gnome` desktop app (needs GTK 4 and libadwaita)
cs2a maps update                       # one-time: map meshes for line-of-sight metrics, radars for replays (~50 MB)

cs2a analyze                           # newest demo in your CS2 replays folder (saved to history)
cs2a analyze path/to/match.dem         # a specific demo
cs2a analyze --player "name"           # someone else (SteamID64 or part of a name)
cs2a analyze --json                    # full report as JSON
cs2a fetch                             # download your new matchmaking demos and add them to history
cs2a import                            # save every demo in your replays folder (or pass files/folders)
cs2a history                           # your saved matches, newest first
cs2a trends --last 10                  # last 10 matches vs the 10 before, plus per-map results
cs2a fetch --recent                    # your last 8 matches from CS2's "Your Matches" list
cs2a fetch --from CSGO-xxxxx-…         # every match since an older share code (demos last ~4 weeks)
cs2a leetify sync                      # attach Leetify's stats to your saved matches
cs2a faceit matches <nickname>         # a FACEIT player's recent match rooms, to download demos from
cs2a faceit import                     # import FACEIT demos from ~/Downloads with every player's level
cs2a skills [--group lobbies|L10|2.5k] # percentile per skill and your focus areas
cs2a compare --lobbies                 # vs the other players in your own matches
cs2a deaths                            # how you died in your newest match, death by death
cs2a review                            # an AI coach's review of your newest match (see "AI review")
cs2a compare [--level 10]              # your recent matches vs FACEIT players by skill level
cs2a compare --elo                     # vs level-10 Elo bands: 2.0k, 2.5k, 2.8k, 3.2k+
cs2a compare --vs donk                 # vs one player's stored matches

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

## Fetching your demos

`cs2a fetch` finds matches you played since last time, downloads their demos
from Valve into `~/.local/share/cs2-demo/demos`, and adds them to your history.

**Setup (once):**

1. Run `cs2a fetch`. It creates `~/.config/cs2-demo/fetch.toml`, readable only by you.
2. Fill it in:
   - `steam_api_key`: from https://steamcommunity.com/dev/apikey
   - `auth_code` and `known_share_code`: on Steam's
     [match history page](https://help.steampowered.com/en/wizard/HelpWithGameIssue/?appid=730&issueid=128),
     create the authentication code and copy the share code of a recent match
   - `account_name`: your Steam login name
3. Run `cs2a fetch` again in a terminal. Type your Steam password when asked,
   then approve the login in the Steam mobile app (or type the Steam Guard code).

After that, `cs2a fetch` logs in with a saved token (about 200 days) and won't
ask again until it expires.

**How it works:**

1. The Steam Web API (`GetNextMatchSharingCode`) walks your share codes from
   the last one seen to your latest match.
2. For each match, the tool logs in to Steam and asks CS2's Game Coordinator
   for the match details. Those include the demo's download link.
3. The `.dem.bz2` is downloaded and unpacked, and a `.dem.info` with the match
   details is written next to it, the same way CS2 does.

Progress lives in `~/.local/share/cs2-demo/fetch-state.json`. A match that fails
is retried on later runs, up to 3 times. Valve deletes demos after about a
month, so fetch at least that often.

**Things to know:**

- Fetching logs your account in and shows it as playing CS2 for a few seconds.
  Don't run it while you're in a CS2 match: Steam allows one game session, so
  it can disconnect you.
- Only Valve matchmaking (Premier, Competitive, Wingman) has share codes.
  FACEIT matches aren't included.
- Login data (`steam-login.json`, `steam-guard.json`) is kept in
  `~/.local/share/cs2-demo/`, readable only by you. Your password is never stored.

## Skills and focus areas

`cs2a skills` ranks your last 10 matches (`--last`) against a group of players.
For every metric it shows your value, the group's average, and "better than
X%": the share of the group's single matches you beat, with Leetify-style
words (Poor, Subpar, Average, Good, Great) and the change from your 10 matches
before. Single matches spread wider than a 10-match average, so percentiles
lean towards the middle; 80% is a real strength.

The default group is **players in your matches**: everyone else in your saved
matchmaking games, so roughly your own rank. `--group L10` or an Elo band
(`--group 2.5k`) ranks you against imported FACEIT players instead.

Metrics are grouped into skill areas (crosshair placement, reaction, headshots,
first-bullet accuracy, spray control, counter-strafing, opening duels, trading,
flashbangs, utility). The three weakest are your **focus areas**, each with
concrete practice advice; the strongest are listed as strengths. The desktop
app has the same on its Skills tab and the focus areas on the Overview.

## Deaths

`cs2a deaths` lists your deaths in one match (`cs2a deaths 3` for your
third-newest), each with what was going on around it:

```
Round 11  0:40  T   Bombsite B  (3v4)
    by SHARMAN from Shop: m4a1_silencer, headshot, 21 m
    not traded · nearest teammate 36 m away · they saw you 0.6 s before you saw them · still holding flash
```

That is: the round and time, your side, where you stood, how many were alive
on each side, who killed you from where and how, whether a teammate traded
you and how far the nearest one was, who had whom in view first, whether you
were flashed, reloading or running, the health you went into the fight with,
and the grenades you died holding. `--json` prints the whole match: every
round (winner, reason, bomb plant, each player's side, equipment, kills and
damage) and every player's deaths.

Place names and who-saw-whom need the map's mesh (`cs2a maps update`).
Matches saved before this existed have no deaths until their demos are
analyzed again: `cs2a import` does that for every demo it finds, and keeps
their Leetify stats.

## AI review

`cs2a review` has an AI coach review one match (`cs2a review 3` for your
third-newest). By default that is **Claude**, through the
[Claude Code](https://claude.com/claude-code) command and the account it is
signed in with (`claude auth login`), so reviews count against that account's
usage. Claude gets the match's stats, every skill against your earlier matches
(`--last`) and its rank in a group (`--group`, as in `cs2a skills`), every
round, and every one of your deaths as `cs2a deaths` shows them. It writes:

- a summary of how the match went;
- two to four things to work on, each with the rounds it showed in, the facts
  behind it and what to do about it;
- what went well;
- rounds worth rewatching in the demo, with the time and what to look for;
- a short plan for the next match.

```bash
cs2a review                    # Claude Sonnet
cs2a review --model opus       # a stronger, slower model
cs2a review --fresh            # write a new one instead of showing the saved one
cs2a review --facts            # print exactly what the model is given, and stop
```

Claude runs without tools and without your own Claude Code setup: it gets the
facts and returns the review. Other players appear as "Enemy 1" or
"Teammate 2"; their names are not sent. Numbers in a review that aren't in the
facts are flagged below it.

**How you died, and where.** Fixed rules label each of your deaths with what
it shows, such as "caught by an enemy who saw you first", "no teammate close
enough to trade you" or "died with a flash, HE or molotov unused"; `cs2a
deaths` prints them too. On the Active Duty maps (Ancient, Anubis, Cache,
Dust II, Inferno, Mirage and Nuke) the review also gets what each place in
your deaths is, how to play it on the side you were on, and notes on the
angles you were shot from. The guides are keyed by the game's own place names
and live in `crates/cli/knowledge/`.

**Coaching knowledge.** Every `.md` or `.txt` file in
`~/.local/share/cs2-demo/knowledge/` is given to Claude with each match, as
reference to explain what it sees and choose advice from: map callouts and
default setups, utility line-ups, your role, what you are working on.

**A local model instead.** Nothing leaves your machine. Gemma 4 12B gets the
same facts and instructions as Claude and writes the same kind of review, if
a shallower one: it finds fewer patterns, and its advice is less tied to the
map. It doesn't get the reference knowledge. A smaller model, or a model file
of your own, writes a brief review: a summary, up to three things to work on
and what went well, from the match's stats and a summary of where and how
you died. It needs a build that compiles
[llama.cpp](https://github.com/ggml-org/llama.cpp), which takes about two
minutes the first time. It runs the model on any GPU through Vulkan, which
needs the Vulkan and SPIR-V headers and the `glslc` shader compiler
(`install.sh --features vulkan --check` says what's missing):

```bash
cargo install --path crates/cli --features vulkan   # GPU
cargo install --path crates/cli --features ai       # CPU only (slow)

cs2a model pull                # Gemma 4 12B, 6.7 GB; needs about 8 GB of video memory
cs2a model list                # known models and which are installed
cs2a review --model gemma-12b  # or the path of any chat model in GGUF format
```

A local model is also what `cs2a review` uses when Claude Code isn't installed.
A download that breaks off continues where it stopped, and the file is checked
against its checksum. The model is loaded for the one review and unloaded
again, so it doesn't hold video memory while you play.

Reviews are saved in the match database per model and comparison, so asking
again shows the saved one at once. They are dropped when the match is analyzed
again or gets new Leetify stats.

The desktop app shows the same on a match's page, in an **AI review** group
for the player picked: the saved review, or a button to write one. A dropdown
in the group's header picks who writes it (Claude Sonnet, Opus, Fable or
Haiku, or an installed local model); the app remembers the choice, and each
model keeps its own review of a match. It takes
the same build features for local models (`cargo install --path crates/gnome
--features vulkan`).

## Older matches

`cs2a fetch` only walks forward from the last match it knows. To pick up
earlier ones while Valve still keeps their demos (about four weeks):

- `cs2a fetch --recent` asks the Game Coordinator for the matches in CS2's
  "Your Matches" list (your last 8).
- `cs2a fetch --from <share code>` walks forward from an older match. Share
  codes are under "Open in CS2" on a Leetify match page, or in CS2's match
  history. Matches you already have are skipped, and expired demos aren't retried.

## Leetify

With `leetify_api_key = "…"` in `~/.config/cs2-demo/fetch.toml` (or
`LEETIFY_API_KEY`), `cs2a leetify sync` fetches Leetify's stats for your last
100 matches and stores them with the matching saved matches (same map, score
and time), for every player in them. It also tries the imported FACEIT demos.
`cs2a fetch` runs it after importing.

The synced numbers appear as extra metrics in `trends`, `compare` and the
desktop app, marked "(Leetify)": Leetify rating, preaim, reaction time, accuracy
when an enemy is spotted, counter-strafing, trade success and flashes leading
to kills. The app's Overview also shows your overall Leetify ratings. Leetify's
definitions differ from this tool's (their preaim is not our crosshair angle),
so the two sets are kept apart rather than merged.

Leetify's developer guidelines ask apps not to store their data beyond an
8-hour cache; this is a personal tool that does, so the key could be revoked.

## Desktop app

`cs2a-gnome` is a native GNOME app (GTK 4 and libadwaita) over the same match
database. It follows the system's dark mode and accent colour, and switches to
a bottom tab bar in narrow windows. Its five tabs:

- **Overview:** your last 10 matches against the 10 before them, focus areas,
  your Leetify ratings, what your latest match flagged, and recent matches.
- **Matches:** every saved match, filterable by map. Open one for both
  scoreboards and any player's full breakdown, compared with your own average.
- **Skills:** a percentile for every skill against players in your matches,
  a FACEIT level or an Elo band, with your focus areas and practice advice.
- **Trends:** a chart per metric: the line is the average of the last 5
  matches at each point, dots are single matches (win rate has a win/loss
  strip). Hover for a match's values. An optional reference line shows a
  group's average.
- **Compare:** the same comparisons as `cs2a compare` (lobbies, levels, Elo
  bands, one player), with a dot per baseline on each row.

On a match page, each round an AI review says to rewatch opens a **2D replay**
of that round on the map's radar, starting at the review's time. It shows
everyone's position, view and health, shots, grenades in flight, smokes, fires,
kills and the bomb. Space plays and pauses, the arrow keys jump 5 seconds,
scrolling zooms, dragging pans and a double-click shows the whole map. On Nuke,
Train and Vertigo it shows the level you are on. **Copy for CS2** copies a
console command (`playdemo <demo> start=<tick>`) to paste into CS2's console;
the button then copies `spec_player "<you>"`, to paste once the demo plays, so
you watch the same moment through your own eyes.
Radar images come from awpy-data (`images.zip`, ~3 MB) and are downloaded the
first time you open a replay, or with `cs2a maps update`.

The **Sync** button in the header (Ctrl+S) does what `cs2a fetch` does from the
app: it downloads your new matchmaking demos, analyzes them, then attaches any
Leetify stats that are ready (it checks Leetify every time, since Leetify takes
a while to process a match). It never asks for your Steam password: if the
saved login has expired, run `cs2a fetch` in a terminal once. While CS2 is
running it only checks Leetify, because fetching logs your account in and
could drop you from a match.

The player button at the top left (Ctrl+P) switches to anyone in your
database; Ctrl+R reloads after a `cs2a fetch`. It reads `CS2A_DB` like the CLI
and remembers its choices in `~/.config/cs2-demo/app.json`.

To install or update both programs, with a launcher in the app grid:

```bash
.claude/skills/install/scripts/install.sh              # --cli for the CLI only, --check, --uninstall
```

It runs `cargo install` for both crates and writes the launcher with the full
path to `cs2a-gnome`, because GNOME's session PATH usually doesn't include
`~/.cargo/bin`. In Claude Code, `/install` does the same and checks the
prerequisites (GTK 4.18+ and libadwaita 1.7+ development packages) first.

## Comparing with FACEIT levels

`cs2a compare` puts your recent averages next to FACEIT players at each skill
level (1–10). With `--level N` it shows how far you are from that level. The
baselines come from FACEIT demos you import: every player in them counts
towards their own level, and your own games are left out. A level needs at
least 10 player-matches before it is shown. `--elo` splits level 10 into Elo
bands (2001–2299, 2300–2649, 2650–2999, 3000+), and `--vs <name>` compares you
with one player's imported matches, such as a pro's FACEIT games.

**Setup (once):** create a server-side API key at https://developers.faceit.com
(App Studio → API Keys) and add it to `~/.config/cs2-demo/fetch.toml`:

```toml
faceit_api_key = "…"
```

`FACEIT_API_KEY` in the environment works too.

**Collecting demos:**

1. `cs2a faceit matches <nickname>` lists a player's recent match rooms. Use
   players around the levels you want to compare with, e.g. level-10 players
   from the FACEIT rankings. Matches already imported are marked ✓.
2. Open a room and click **Watch demo** to download the `.dem.zst`.
3. `cs2a faceit import` imports every FACEIT demo in `~/Downloads`, or pass
   files or folders. It unpacks them to `~/.local/share/cs2-demo/faceit` and
   asks FACEIT's Data API for each player's level. The file name must still
   contain the match ID (`1-xxxxxxxx-…`).

Levels and Elo can also come from `~/.local/share/cs2-demo/faceit/matches.json`
instead of the API (Elo is only available this way), keyed by match ID:

```json
{"1-…": {"started_at": 1766000000,
         "players": [{"steamid": "7656…", "level": 10, "elo": 2510}]}}
```

Demos have to be downloaded by hand because FACEIT's Downloads API, the only
way to fetch them automatically, isn't accepting new applications. The Data API
used for levels and match lists is free.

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
| `crates/fetch` | share codes, Steam Web API, Game Coordinator login and requests, demo download, FACEIT Data API, unpacking `.zst`/`.gz`/`.bz2` |
| `crates/cli` | `cs2a` binary: analyze, fetch, import, history, trends, compare, faceit, maps; its modules double as a library for the app |
| `crates/gnome` | `cs2a-gnome`: the GTK 4 / libadwaita desktop app (pages in `src/pages`, charts in `src/chart.rs`) |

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
4. ~~Fetch new matchmaking demos automatically~~ (run by hand; a timer can come later)
5. ~~Import FACEIT demos to build baselines per skill level~~ (demos downloaded by hand)
6. ~~Dashboard~~ (now the `cs2a-gnome` desktop app)
