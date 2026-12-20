# cs2-demo

A CS2 demo analyzer: match stats plus aim, movement and utility metrics, with
coaching notes on what to improve.

Parsing is done by [awpy](https://docs.rs/awpy) (Rust). This project adds the
analysis on top.

## Usage

```bash
cargo install --path crates/cli        # installs the `cs2a` command
cargo install --path crates/gnome      # optional: the `cs2a-gnome` desktop app (needs GTK 4 and libadwaita)
                                       # both build llama.cpp for AI reviews; see "AI review"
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
cs2a skills                            # percentile per skill and your focus areas
cs2a compare                           # vs the other players in your own matches
cs2a deaths                            # how you died in your newest match, death by death
cs2a review                            # an AI coach's review of your newest match (see "AI review")
cs2a model pull                        # the AI model suggested for your graphics card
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
`cs2a import` will re-analyze any stored demo it comes across again; the
app's Sync does it for every saved match whose demo is still there. A match
analyzed again keeps its reviews.

Valve demos come with a `.dem.info` file. When it's present, the real match
time and Valve match ID are read from it. Otherwise the demo file's date is used.

Trends combine matches by volume (accuracy over 10 matches is total hits ÷
total shots), so one short match can't skew them. Tracked metrics are defined in
`crates/analysis/src/trends.rs`.

## Fetching your demos

`cs2a fetch` finds matches you played since last time, downloads their demos
from Valve into `~/.local/share/cs2-demo/demos`, and adds them to your history.

**Setup (once)**, in the app's **Preferences → Steam** (Ctrl+,) or by hand:

1. Fill in the settings. In the app the link buttons next to each field open
   the page it comes from; by hand, run `cs2a fetch` once, which creates
   `~/.config/cs2-demo/fetch.toml` (readable only by you), and fill that in:
   - `steam_api_key`: from https://steamcommunity.com/dev/apikey
   - `auth_code` and `known_share_code`: on Steam's
     [match history page](https://help.steampowered.com/en/wizard/HelpWithGameIssue/?appid=730&issueid=128),
     create the authentication code and copy the share code of a recent match
   - `account_name`: your Steam login name
   - `steam_id`: only if it isn't the account logged in to Steam on this computer

   **Check with Steam** in the app asks the Steam Web API whether it accepts them.
2. Log in once: **Log In** in the app, or `cs2a fetch` in a terminal. Type your
   Steam password, then approve the login in the Steam mobile app or type the
   Steam Guard code (from the app, or emailed).

After that, fetching logs in with a saved token (about 200 days) and won't
ask again until it expires. The app shows until when, and **Log Out** forgets
it.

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
  `~/.local/share/cs2-demo/`, readable only by you. Your password is never
  stored, by the app or the command.

## Skills and focus areas

`cs2a skills` ranks your last 10 matches (`--last`) against the players in your matches.
For every metric it shows your value, the group's average, and "better than
X%": the share of the group's single matches you beat, with
words (Poor, Subpar, Average, Good, Great) and the change from your 10 matches
before. Single matches spread wider than a 10-match average, so percentiles
lean towards the middle; 80% is a real strength.

The group is everyone else in your saved matchmaking games, so roughly your
own rank.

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
analyzed again: `cs2a import` does that for every demo it finds.

## AI review

`cs2a review` has an AI coach review one match (`cs2a review 3` for your
third-newest). The model runs on this computer with
[llama.cpp](https://github.com/ggml-org/llama.cpp), so nothing leaves it. It
gets the match's stats, every skill against your earlier matches (`--last`)
and its rank among the players in your matches (as in `cs2a skills`), every
round, and every one of your deaths as `cs2a deaths` shows them. It writes:

- a summary of how the match went;
- two to four things to work on, each with the rounds it showed in, the facts
  behind it and what to do about it;
- what went well;
- rounds worth rewatching in the demo, with the time and what to look for;
- a short plan for the next match.

```bash
cs2a model pull                # the model suggested for your graphics card
cs2a review                    # review your newest match with the default model
cs2a review --fresh            # write a new one instead of showing the saved one
cs2a review --facts            # print exactly what the model is given, and stop
cs2a review --model gemma-12b-q3   # another model, or the path of a .gguf file
```

Other players appear as "Enemy 1" or "Teammate 2"; their names aren't in
the facts. Numbers in a review that aren't in the facts are flagged below it.

**Models.** Two are known to write full reviews, both Gemma 4 12B from
unsloth on Hugging Face:

| Name | File | Suggested for | Video memory for a review |
|---|---|---|---|
| `gemma-12b` | 4-bit (QAT), 6.7 GB | 12 GB of video memory or more | about 7.4 GB; 7.9 GB with notes filling 32k |
| `gemma-12b-q3` | 3-bit, 6.0 GB | 8 GB | about 6.6 GB; about 7 GB with notes filling 32k |

The 3-bit one finds the same patterns; its advice is a little more generic.
A review takes about 25 seconds on an RTX 4080. The memory figures are
measured on top of what the desktop already uses. `cs2a model list` shows
your graphics card, which model it suggests and what is installed. A
download that breaks off continues where it stopped, and the file is checked
against its checksum. The model is loaded for the one review and unloaded
again, so it doesn't hold video memory while you play.

**Your own model files.** Any chat model in GGUF format works:

```bash
cs2a model add ~/models/some-model.gguf          # --full for a full review
cs2a model test ~/models/some-model.gguf         # does this build's llama.cpp run it?
cs2a model default ~/models/some-model.gguf      # or a name; --clear for the best installed
cs2a model remove ~/models/some-model.gguf       # forget it (the file stays)
```

A model file of your own writes a brief review (a summary, up to three things
to work on and what went well, from the match's stats and a summary of where
and how you died) unless it is added with `--full`: only models of about 12B
parameters or more handle every round and death. `.gguf` files put in
`~/.local/share/cs2-demo/models` are found without adding them. These
settings live in `~/.config/cs2-demo/ai.toml`, shared with the app.

**How you died, and where.** Fixed rules label each of your deaths with what
it shows, such as "caught by an enemy who saw you first", "no teammate close
enough to trade you" or "died with a flash, HE or molotov unused"; `cs2a
deaths` prints them too. On the Active Duty maps (Ancient, Anubis, Cache,
Dust II, Inferno, Mirage and Nuke) a full review also gets what each place in
your deaths is, how to play it on the side you were on, and notes on the
angles you were shot from. The guides are keyed by the game's own place names
and live in `crates/cli/knowledge/`.

**Coaching notes.** Every `.md` or `.txt` file in
`~/.local/share/cs2-demo/knowledge/` is given to the model with each full
review, as reference to explain what it sees and choose advice from: map
callouts and default setups, utility line-ups, your role, what you are
working on. What doesn't fit the context next to the match is cut off. The
context is 32,768 tokens unless set otherwise (`context` in `ai.toml`, or the
app's preferences); a 30-round match takes about 13,000 of them with the
answer, so the rest is room for notes. More context takes more video
memory and time only when your notes fill it: with the 4-bit model, a review
with 128k of notes took 8.5 GB and almost two minutes. On an 8 GB card stay at
24k or 32k; if a review fails for lack of memory, pick 24k.

**Building.** Both programs build llama.cpp by default and run the model on
any GPU through Vulkan, which needs the Vulkan and SPIR-V headers and the
`glslc` shader compiler (`install.sh --check` says what's missing). The
first build compiles llama.cpp, which takes about two minutes:

```bash
cargo install --path crates/cli                                  # GPU (Vulkan)
cargo install --path crates/cli --no-default-features --features ai   # CPU only (slow)
cargo install --path crates/cli --no-default-features            # no AI reviews
```

Reviews are saved in the match database per model and comparison, so asking
again shows the saved one at once.

The desktop app shows the same on a match's page, in an **AI review** group
for the player picked: the saved review, or a button to write one. A dropdown
in the group's header picks another installed model for that match; each
model keeps its own review of a match. Downloading models, adding your own,
testing them and picking the default are under **Preferences → AI Models**
(Ctrl+,).

## Older matches

`cs2a fetch` only walks forward from the last match it knows. To pick up
earlier ones while Valve still keeps their demos (about four weeks):

- `cs2a fetch --recent` asks the Game Coordinator for the matches in CS2's
  "Your Matches" list (your last 8).
- `cs2a fetch --from <share code>` walks forward from an older match. Share
  codes are under "Open in CS2" on a Leetify match page, or in CS2's match
  history. Matches you already have are skipped, and expired demos aren't retried.

## Desktop app

`cs2a-gnome` is a native GNOME app (GTK 4 and libadwaita) over the same match
database. It follows the system's dark mode and accent colour, and switches to
a bottom tab bar in narrow windows. Its six tabs:

- **Overview:** your last 10 matches against the 10 before them, focus areas,
  your Premier rating, what your latest match flagged, and recent matches.
- **Matches:** every saved match, filterable by map. Open one for both
  scoreboards and any player's full breakdown, compared with your own average.
  The scoreboards show each player's Premier rating going into the match, with the average per team and for the match.
- **Maps:** your record, CT and T round win rates, K/D and ADR on every map.
  Pick a map for a heatmap of where you got your kills and where you died,
  filterable by side (and by level on Nuke, Train and Vertigo), with the
  places you die and kill in most. Matches saved before positions were
  recorded get them at the next sync.
- **Skills:** a percentile for every skill against the players in your
  matches, with your focus areas and practice advice.
- **Trends:** a chart per metric: the line is the average of the last 5
  matches at each point, dots are single matches (win rate has a win/loss
  strip). Hover for a match's values. The dashed line is the average of the
  other players in your matches.
- **Compare:** your recent matches next to the players in your matches, or
  one player, with a dot per baseline on each row.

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
app: it downloads your new matchmaking demos, analyzes them, analyzes saved
matches again if an update changed the analysis. It never asks for your Steam password: if the
saved login has expired, log in again under Preferences → Steam. While CS2 is
running it fetches nothing, because fetching logs your account in and
could drop you from a match, and it leaves saved matches for the next sync,
because analyzing them all again takes every core for minutes. When fetching fails (no `fetch.toml`, no
network), saved matches are still brought up to date. A demo the new analysis
can't read is left alone until the analysis changes again.

The player button at the top left (Ctrl+P) switches to anyone in your
database. Matches added by `cs2a fetch` or `cs2a import` show up in the
open app by themselves, a moment after they are saved. It reads `CS2A_DB` like the CLI
and remembers its choices in `~/.config/cs2-demo/app.json`.

**Preferences** (Ctrl+, or the main menu) has two pages. **Steam** holds the
settings Sync needs, a check of them with Steam, and the Steam login (see
"Fetching your demos"). **AI Models** shows your graphics card, downloads the
model suggested for it (or the other one), tests model files with this
build's llama.cpp, adds model files from anywhere, and picks the default model
and the context size; it also opens the folder for your coaching notes. A
download carries on when the preferences are closed.

To install or update both programs, with a launcher in the app grid:

```bash
.claude/skills/install/scripts/install.sh              # --cli for the CLI only, --check, --uninstall
```

It runs `cargo install` for both crates and writes the launcher with the full
path to `cs2a-gnome`, because GNOME's session PATH usually doesn't include
`~/.cargo/bin`. In Claude Code, `/install` does the same and checks the
prerequisites (GTK 4.18+ and libadwaita 1.7+ development packages) first.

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
| `crates/fetch` | share codes, Steam Web API, Game Coordinator login and requests, demo download and unpacking |
| `crates/cli` | `cs2a` binary: analyze, fetch, import, history, trends, compare, maps; its modules double as a library for the app |
| `crates/gnome` | `cs2a-gnome`: the GTK 4 / libadwaita desktop app (pages in `src/pages`, charts in `src/chart.rs`) |

Examples in `crates/analysis/examples` help when adding or checking a metric:
`probe` (raw awpy rows), `fields` (a class's networked fields), `sightings`
(line-of-sight coverage and crosshair angles) and `sprays` (each spray, bullet by
bullet). Run one with `cargo run --release -p cs2-analysis --example <name> -- …`.

## Metrics

- **Aim:** accuracy, accuracy with an enemy in view, first-bullet accuracy (first shot after a 0.5 s pause), spray accuracy (bullets 4+ of a full-auto spray), headshot share of hits, kill distance, kills by weapon
- **When an enemy appears:** crosshair distance from their head (median, share within 5°, and whether it sits low), reaction time to your first shot, time to damage
- **Movement:** shots fired above 34% of the weapon's max speed (missed counter-strafe), mid-air and crouched shots, speed at shot
- **Utility:** grenades thrown, enemies and teammates flashed, blind seconds, flash assists, flashes that blinded an enemy your team killed while blind, HE and fire damage, grenade value still held at death
- **Deaths:** traded share, died while blind or reloading
- **Trading:** teammates' deaths you traded, and your deaths that were traded, counting only those with a teammate within 800 units (about 15 m)
- **Rating:** one number per match in the style of HLTV's Rating 3.0, whose formula isn't public, so this is the tool's own. Six sub-ratings, each 1.00 for an average match: kills per round (25%) and survival (12%), both weighted by the equipment gap in each fight, damage (15%), KAST (10%), multi-kills (8%) and round swing (30%), which is the impact rating below. The averages come from 500 player-matches around 15,000 Premier rating, where nine in ten matches rate between 0.66 and 1.34. It will not match HLTV's number for the same match
- **Impact rating:** win probability added per round, in percentage points. Each kill moves the chance of winning the round (from who is alive and whether the bomb is down); the victim loses that change and the enemies who damaged them share it by damage, and planting the bomb earns its change too. The odds are a fit to 8,240 round states from 50 matches around 15,000 Premier rating. Over 459 player-matches it correlated 0.92 with Leetify's rating, which works on the same idea
- **Premier rating:** read from the demo for every player: the rating going into the match, and the one the game predicted for its result. The app's Overview shows where you stand and Trends charts it match by match
- **From awpy:** K/D/A, ADR, KAST, HS%, opening duels, multi-kills, clutches

The coaching thresholds in `insights.rs` are rules of thumb until real baselines exist.

## Roadmap

1. ~~Parse a local demo and print stats~~
2. ~~More metrics: time to damage, crosshair placement, reaction time, spray control~~
3. ~~Store matches and show trends over time~~
4. ~~Fetch new matchmaking demos automatically~~ (run by hand; a timer can come later)
5. ~~Import FACEIT demos to build baselines per skill level~~ (removed again: comparisons use the players in your own matches; demos unpacked to `~/.local/share/cs2-demo/faceit` can be deleted)
6. ~~Dashboard~~ (now the `cs2a-gnome` desktop app)
