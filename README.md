# PremTrackBtw

A desktop app for Windows and Linux that reads your CS2 demos and shows you what
to work on: match stats, aim, movement, utility and economy, what your mouse and
keys do, a finder for smokes and other throws, a 2D replay of every round, and
an AI coach that runs on your own computer.

![The Overview page: Premier rating, the last 10 matches against the 10 before, and focus areas](docs/screenshots/overview.webp)

- **Gets your matches by itself.** Sync downloads your new matchmaking demos from Valve and analyzes them.
- **Compares you with your own lobbies.** Every skill is ranked against the players in your matches, weakest first, with what to practise.
- **Shows what your hands do.** From the input data in your demos: when you shoot after a stop, where your flicks end, how your sprays follow the recoil.
- **Finds your grenades.** Click a spot on a map and get smokes, flashes and molotovs for it. After a match, see which smokes missed, and which would have hidden you from who shot you.
- **Reviews your matches and explains your rounds.** What to work on, with the rounds that show it, at once and without an AI model.
- **Coaches you with a local AI model, if you like.** It writes reviews and reports in its own words and answers questions. Nothing leaves your computer.
- **Also works in a terminal.** The `prem-track-btw` command has the stats, the demo download and the AI coach without the app.

Demos are parsed by [awpy](https://docs.rs/awpy) (Rust); this project adds the
analysis on top.

## Contents

**The app**
- [A look at the app](#a-look-at-the-app): what each page shows, in screenshots
- [The AI coach](#the-ai-coach): reviews, explained rounds, reports and questions
- [Install](#install): packages for Windows and Linux
- [Desktop app](#desktop-app): every page, Sync and the preferences in detail

**Using it**
- [Fetching your demos](#fetching-your-demos): the Steam setup, once
- [Older matches](#older-matches): pick up what you played before
- [AI review](#ai-review): models, video memory and your own notes
- [Skills and focus areas](#skills-and-focus-areas): how you are ranked
- [Deaths](#deaths): what was going on around each one
- [Finding throws](#finding-throws): smokes, flashes and molotovs for a spot, and smoke tips after a match
- [Command line](#command-line): all commands

**Behind the numbers**
- [Match history](#match-history): where matches are stored
- [Line of sight](#line-of-sight): how the app knows when an enemy appears
- [Metrics](#metrics): what is measured, and how
- [Glossary](#glossary): ADR, KAST, trades and the rest in one line each

**For developers**
- [Layout](#layout): the crates
- [Releases](#releases): how packages are built
- [License](#license)

## A look at the app

The matches in these screenshots are real; the player names are made up. Those
of the Trainer show example matches and runs.

### Every match, with both scoreboards

Pick any player for their full breakdown: rating, aim, positioning, utility and
economy, each compared with your own average.

![A match page with both teams' scoreboards](docs/screenshots/match.webp)

### Watch any round as a 2D replay

Everyone's position, view and health, with shots, grenades, smokes, kills and
the bomb. The bar on the left is each side's chance to win from there, by an
engine that learned from CS:GO and CS2 matches. The graph over the timeline is
that chance through the whole round, with a red line where the round was lost;
the line below says how, and a click takes you there. The replay also copies a
console command that opens the same moment in CS2.

![The 2D replay of a round on Mirage, with the win-chance bar, its graph and where the round was lost](docs/screenshots/replay.webp)

### See where you win and lose fights

A heatmap per map of your kills and deaths, with the places you die in most.

![The Maps page with a heatmap of kills and deaths on Mirage](docs/screenshots/maps.webp)

### Learn how to play a map

The Guide on the Maps page shows where CTs usually stand. Click a position to
see its job and what to do when they hit your site, smoke you off or plant the
bomb, next to your own kills and deaths there. For the T side, walk through a
default, taking mid, executes and splits step by step, with the ways to go and
the smokes on the map. It knows Ancient, Anubis, Cache, Dust2, Inferno, Mirage and
Nuke.

### Find a smoke, flash or molotov for any spot

Click where it should land, or where you stand, and get the throws for it, best
first, with how to throw each. A button copies the console commands to try one
in a practice match. It knows Ancient, Anubis, Cache, Dust2, Inferno, Mirage and
Nuke.

![Find a throw on the Maps page: smokes for Jungle on Mirage, with the steps of the picked one](docs/screenshots/find-a-throw.webp)

### See which smokes would have helped

Your match's page shows the smokes that missed a spot you often smoke, and why,
and for deaths in the open the smoke that would have hidden you from who shot
you. Each opens in the replay.

![Smoke tips on a match page](docs/screenshots/smokes.webp)

### See what your mouse and keys do

The **Hand** page puts your stops, flicks and sprays next to those of players
5,000 Premier points higher, and names the one habit to train first. Pick a
number to see what it means, as a short animation, and the moments behind it.

![The Hand page with the habit to train first and an explained number](docs/screenshots/hand.webp)

### Train what it finds

The **Trainer** has eight short aim drills, from spray control to
counter-strafing, and recommends those for what your matches show. They run with
the sensitivity and crosshair of your newest match, CS2's field of view and, if
you like, your stretched 4:3.

![The Trainer page with recommended drills and two playlists](docs/screenshots/trainer.webp)

| | |
|---|---|
| **Spray control**: follow the red dots, then see where your bullets went<br>![Spray control after a spray, with the bullets in the circle](docs/screenshots/trainer-spray.webp) | **Counter-strafing**: run out, stop, shoot; the bar is your speed<br>![Counter-strafing with a player beside the wall and the speed bar](docs/screenshots/trainer-strafe.webp) |
| **Holding an angle**: wait at the edge for whoever swings out<br>![Holding an angle as a player comes out from behind the wall](docs/screenshots/trainer-angle.webp) | **Many heads**: clear six heads in any order<br>![Many heads with six heads to shoot](docs/screenshots/trainer-heads.webp) |

Charts show how each drill goes from run to run.

![Progress charts of the counter-strafing drill](docs/screenshots/trainer-progress.webp)

### Make a film of a match

On a match's page, **Make Film** turns it into a one-minute film in 3D, talked
through by a coach. You pick what it shows: your mistakes, your good rounds, or
both. It is made on your computer in some minutes, nothing about the match is
uploaded, and the coach's voice is made by a computer.

### Compare your spray with the recoil pattern

Your average spray, bullet by bullet, over the movement that would cancel the
gun's recoil.

![Recoil control for the AK-47 and M4A4](docs/screenshots/recoil.webp)

### And more

| | |
|---|---|
| **Trends** for every skill, against the players in your matches<br>![Trend charts on the Aim page](docs/screenshots/trends.webp) | **Compare** every metric with your lobbies<br>![The Compare page](docs/screenshots/compare.webp) |
| **Economy**: how your rounds go by what you bought<br>![The Economy page](docs/screenshots/economy.webp) | **Crosshair**: how you did with each one you played<br>![The Crosshair page](docs/screenshots/crosshair.webp) |
| **Gear**: your mouse and keyboard settings, and your results with them<br>![The Gear page](docs/screenshots/gear.webp) | **Sensitivity**: each one you played with, and how you did<br>![The Sensitivity page](docs/screenshots/sensitivity.webp) |
| **Weapons**: every gun you used, and where your hits landed<br>![The Weapons page](docs/screenshots/weapons.webp) | **Matches**: all of them, with your Premier rating<br>![The Matches page](docs/screenshots/matches.webp) |

## The AI coach

The model runs on your graphics card with
[llama.cpp](https://github.com/ggml-org/llama.cpp): no account, no API key, and
nothing is sent anywhere. It writes only when you ask it to. The program counts
the facts; the model picks what matters and puts it into words. It can still get
things wrong, so the rounds it names open in the replay for you to check.

### A review of your match

What to work on, with the rounds it showed in and what to do about it, what went
well, and rounds worth rewatching. It is there as soon as the match is
analyzed, without a model; **AI coach** next to it has the model write one.

![An AI review on a match page](docs/screenshots/ai-review.webp)

### A round, explained

**Explain** in the replay tells what decided the round, and what you could have
done with what you could know then. It does so at once and without a model, from
the demo; **AI coach** beside it has the model write it instead.

![The replay with the model's explanation of the round](docs/screenshots/ai-explain.webp)

### A report over your last matches

What repeats from match to match. **Track** makes a priority a goal, and the app
measures whether it gets better.

![The coach's report with goals](docs/screenshots/ai-report.webp)

### Ask about your matches

It looks up your stats, answers, and says what it looked at.

![An answered question with rounds to rewatch](docs/screenshots/ai-ask.webp)

### Pick a model for your graphics card

The app suggests one, downloads it, and can use model files of your own.

<img src="docs/screenshots/ai-models.webp" alt="The AI Models page in the preferences" width="500">

There is also a short briefing for each map, on the **Maps** page.
[AI review](#ai-review) has the details.

## Install

The [releases page](https://github.com/jelly-comet/PremTrackBtw/releases) has a
package for each system (64-bit Intel/AMD). All hold the desktop app and the `prem-track-btw`
command.

| System | File | How |
|---|---|---|
| Windows 10 and 11 | `…-windows-x64-setup.exe` | Run it. It isn't signed, so Windows warns first: **More info → Run anyway** |
| Any Linux | `….flatpak` | `flatpak install --user PremTrackBtw-….flatpak` |
| Linux, without installing | `….AppImage` | Make it executable and run it; `….AppImage cli …` is the command |
| Debian 13+, Ubuntu 25.04+ | `….deb` | `sudo apt install ./prem-track-btw_….deb` |
| Fedora 42+ | `….rpm` | `sudo dnf install ./prem-track-btw-….rpm` |
| Other Linux with glibc 2.41+ | `…-linux-x86_64.zip` | Unpack it and run `./install.sh` (`--help` for more) |

The app draws with your graphics card: it needs a driver with Vulkan or OpenGL on Linux, and
Direct3D 11 on Windows.

The Flatpak keeps its matches and settings apart from the other packages, in
`~/.var/app/io.github.PremTrackBtw`. Its command is
`flatpak run --command=prem-track-btw io.github.PremTrackBtw`. It may run
commands outside its sandbox, which it needs to see whether CS2 is running and
which NVIDIA card you have.

## Desktop app

**First start.** With no matches saved, the app opens a setup in five steps: log
in to Steam, fill in the match history settings (checked with Steam before
going on), run the first sync, download an AI model if you want one, and see
where things are. The first sync also fetches your recent matches (see [Older matches](#older-matches)). Closed before its end, the setup comes back at the next start while there are no matches,
and the empty pages have a button for it.

`prem-track-gui` is a native app, drawn with [GPUI](https://gpui.rs), over the same match
database. It is always dark. In narrow windows the sidebar shows only its icons. Everything
you can click also works with the keyboard: Tab goes from one to the next, Enter or Space
opens it, Esc goes back. Starting the app again shows the window that is open. Its pages:

- **Overview:** your Premier rating and your last matches against as many before
  them, focus areas, what to work on and your strengths from your latest match,
  duels and clutches, and recent matches.
  How many matches count (5, 10, 20 or 30) is one choice, shared with the
  skill area pages.
- **Matches:** every saved match, filterable by map. Open one for both
  scoreboards and any player's full breakdown, compared with your own average.
  The scoreboards show each player's Premier rating going into the match, with the average per team and for the match,
  their K/D, headshot kills (HS%), accuracy with an enemy in view (S. Acc) and counter-strafing (C-Str),
  and count enemies flashed (EF), first kill difference (FKD), clutches won by size and rounds with 3, 4 and 5 kills.
  They also show the in-game sensitivity each player used (Sens), worked out from the demo's input data;
  a demo doesn't show a mouse's DPI.
  The Steam icon next to a name opens that player's profile in the browser.
  Your own breakdown also has [smoke tips](#smoke-tips).
- **Maps:** your record, CT and T round win rates, K/D and ADR on every map.
  Pick a map and one of its tabs. **Your numbers** has a heatmap of where you
  got your kills and where you died,
  filterable by side (and by level on Nuke, Train and Vertigo), with the
  places you die and kill in most. Matches saved before positions were
  recorded get them at the next sync. A **briefing** for your next match on
  the map is written on request.
  **Guide** says how to play the map: the CT positions, with what to do in each
  as a round goes on and how your fights there went, and the T side's plans,
  step by step, for Ancient, Anubis, Cache, Dust2, Inferno, Mirage and Nuke.
  **Find a throw** gives you smokes, flashes and molotovs for a spot:
  see [Finding throws](#finding-throws).
- **Weapons:** every gun you used, over all your matches: kills, headshot
  kills, accuracy, damage, and where your hits landed (head, chest, stomach,
  arms, legs). Under it, **recoil control**: for the automatic guns you pick,
  your average spray drawn over the gun's recoil pattern, bullet by bullet
  to the end of the magazine, with how far off it you were on average. Both
  are drawn as mouse movement from the first bullet at the top: the pattern
  is the movement that cancels the recoil, measured from every hit in your
  saved matches (anyone's), since the game reports how far recoil pushed
  each bullet that hits; yours is how your aim moved through each spray. A
  perfect spray covers the pattern. The late bullets of a spray seldom hit,
  so the end of a pattern rests on few hits and fills in as matches add up.
- **Crosshair:** the crosshair you played each match with, read from the
  demo, and how you did with each: win rate, rating, headshot kills, K/D,
  ADR, spray accuracy and crosshair placement. The current one is drawn
  with its settings and code (a button copies the code for the game); pick
  any earlier one to see its numbers. Codes are CS2's own since
  30 September 2026 (`CS` and 44 characters); the preview is drawn from the
  code's settings at rest, so a dynamic crosshair opens up in game.
- **Sensitivity:** the in-game sensitivity you played each match with, worked
  out from the demo's input data, and how you did with each: win rate,
  rating, headshot kills, K/D, ADR, spray accuracy, crosshair placement, and
  how your flicks and sprays went. A match you changed it in counts for the
  one you used most. A demo doesn't show your DPI: with a mouse set for the
  matches, on the Gear page or a match's own, you also see your eDPI.
- **Gear:** your mice (DPI) and keyboards (actuation point
  and rapid trigger), as you enter them, and how you did with each
  configuration. A mouse shows the same numbers as a crosshair; a keyboard
  shows win rate, rating, K/D, ADR, counter-strafing and how often you shot
  while still moving. The configuration marked as in use counts for every match played
  from then on, going by when it was played, not when it was synced. A
  match imported from a demo without Valve's match info (its `.dem.info`
  file) doesn't say when it was played, so it counts for none until you
  pick one. A match's page has a picker for matches played with something
  else, and "Apply to Past Matches" gives a configuration to every match
  that has none yet.
- **Impact, Aim, Utility:** a page per skill area; Impact includes
  positioning and Aim includes movement. Each has its focus areas with
  practice advice (weakest first), a
  percentile for each of its skills against the players in your matches, and
  a trend chart per skill, both over your last matches: the line is the
  average of the last 5 matches at each point, dots are single
  matches (win rate has a win/loss strip). Hover for a match's values. The
  dashed line is the average of the other players in your matches.
- **Hand:** what your mouse and keys did, read from the input data in your
  demos: whether you fire before you have slowed down, how long you wait after
  the stop, whether the opposite key comes late, where your flicks end and how
  your rifle sprays follow the recoil. Each number is next to that of players
  5,000 Premier points higher (at most 29,000), with how far it can be off by
  luck; the one furthest behind, by more than luck, is the habit to train
  first. Pick a number to see what it means, as a short animation of the habit
  and of how it should look, and its moments; each opens in the replay. The
  comparison comes from 109 other Premier matches and needs a Premier rating
  of this season.
- **Economy:** how your rounds go by what you bought and against what the enemy
  bought, on either side, and the buys that cost your team, such as a full buy
  without grenades or saving while your team bought.
- **Compare:** your recent matches next to the other players in your
  matches, with a dot for each on every row.
- **Trainer**, under Coaching: eight drills in a window of their own, with the
  sensitivity (and `m_yaw`) and the crosshair of your newest matches. **Spray
  control** is ten sprays of a whole magazine with the AK-47, M4A4, M4A1-S,
  Galil AR or FAMAS; red dots show the way to pull, with a ring that moves along
  them at the gun's speed, and after each spray you see where your bullets went
  and which one was furthest off. The view climbs with the recoil, as in the
  game. **Small fixes** is a minute of heads 1° to 4° from each other, three
  hits each. **Head-height flicks** is a minute of players at different
  distances, as far apart as your own flicks were, those that went wrong more
  often. **Counter-strafing** is a minute of running out from behind a wall with
  A or D (or the arrow keys) by the game's own friction and acceleration,
  stopping with the opposite key and shooting a head; a bar shows when you are
  slow enough to shoot straight, and each shot says how early or late it and the
  opposite key were. In the other four, all a minute long, you hold a wall's
  edge for whoever swings out (**Holding an angle**, with your time from their
  head showing to the hit), shoot a player who runs left and right (**Strafing
  heads**), clear six heads in any order (**Many heads**), or keep the crosshair
  on a running head (**Tracking**). Two playlists play drills one after the
  other: a **warm-up** of 5 minutes and a **training** of about 15, with more of
  the drills recommended for you. Finished runs are saved with the numbers of
  the Hand page, counted the same way (so for sprays, the first ten bullets),
  and the share of bullets in the circle. **Your progress** charts each number
  of a drill from run to run, with the average of five runs, your best, and from
  ten runs on how you did in your first five; for sprays, each gun by itself.
  **Recommended for you** lists the drills for what your matches show: Hand
  numbers clearly behind better players, then aim skills in which you beat fewer
  than 40% of the players in your matches. The **sensitivity finder** plays 15
  rounds of 20 seconds at five sensitivities from 0.62 to 1.62 times yours,
  without saying which is which, and compares the time per head. It names a
  better one only if luck alone would hardly make the difference; runs add up
  until then. A soft tick sounds for each hit, a chime for the last one at a
  head. Ctrl shoots like the left button. Escape pauses and closes it, F11
  leaves full screen.
  Under **Settings**: your newest match's sensitivity or a custom one, how loud
  hits sound, and the resolution (CS2's own by default, read from its settings
  on this computer), stretched or with black bars, smooth edges and V-Sync. The
  field of view is always CS2's: 90° across at 4:3, 106° at 16:9.
- **Report, Ask, Profile**, under Coaching: the coach's report with your
  goals (**Track** makes a priority one), questions about your matches, and
  your profile, which full reviews read. Rounds the coach names open in the
  2D replay.

On a match page, **Film** makes a one-minute film of the match for the player
picked, in 16:9 or 9:16, from its demo and the map's collision mesh. **Mistakes** shows the two
most costly mistakes; in a match with fewer than two clear ones it starts with the death that says
most and ends on the best round. **Good Rounds** shows the two best rounds, and **Both** the best
round and the most costly mistake. The graphics card draws it, or the
processor where there is none that can. It works in the background, one film at a time, until it is
done, cancelled or the app is closed, and saves the film to a `PremTrackBtw` folder in your videos
(without one, to `~/.local/share/prem-track-btw/films`), where the page finds it again. The other
players' names don't show. The first film downloads the coach's voice (65 MB) from Hugging Face
to `~/.local/share/prem-track-btw/film`; nothing is sent but that request. Films are WebM files with
AV1 pictures and Opus sound, which are open and free for any use; some phones (iPhones before the
15 Pro) and some sites don't take them. If a film fails, `film.log` next to that folder says why in full.

On a match page, each round an AI review says to rewatch opens a **2D replay**
of that round on the map's radar, starting at the review's time. It shows
everyone's position, view and health, shots, grenades in flight, smokes, fires,
kills and the bomb. Space plays and pauses, the arrow keys jump 5 seconds,
scrolling zooms, dragging pans and a double-click shows the whole map. On Nuke,
Train and Vertigo it shows the level you are on. **Copy for CS2** copies a
console command (`playdemo "<demo>" start=<tick>`) to paste into CS2's console;
the button then copies `spec_player "<you>"`, to paste once the demo plays, so
you watch the same moment through your own eyes. **Explain** tells
what happened in the round, under the map; clicking the turning point or
a piece of advice jumps to it. It needs no AI model: the same rules that pick
the mistake for a [match film](#layout) judge your death in the round, so it
blames you only for what the demo shows, and says so when it shows nothing.

The bar beside the map is each side's chance to win from there, yours at the
bottom, and the graph over the timeline is that chance through the round. The
round counts as lost at the biggest fall after the losing side last had an even
chance; clicking the line under the timeline jumps to just before it. The
engine learned from CS:GO and CS2 matches and sees all ten players, so it can
know of a flank that you couldn't. [Metrics](#metrics) has the details.

Radar images come from awpy-data (`images.zip`, ~3 MB) and are downloaded the
first time you open a replay, by Sync, or with `prem-track-btw maps update`.

The **Sync** button in the title bar (Ctrl+S) does what `prem-track-btw fetch` does from the
app: it downloads your new matchmaking demos, analyzes them, analyzes saved
matches again if an update changed the analysis. It also downloads the data of new and changed
maps, as `prem-track-btw maps update` does. It never asks for your Steam password: if the
saved login has expired, log in again under Preferences → Steam. While CS2 is
running it fetches nothing, because fetching logs your account in and
could drop you from a match (unless you log in with a
[second account](#a-second-account-for-syncing)), and it leaves saved matches for the next sync,
because analyzing them all again takes every core for minutes. When fetching fails (no `fetch.toml`, no
network), saved matches are still brought up to date. A demo the new analysis
can't read is left alone until the analysis changes again.

The app shows the matches of your Steam account: the SteamID64 under
Preferences → Steam, or else the account Sync is logged in with, or else the one
logged in to Steam on this computer.
It goes by that ID, so you can change your Steam name whenever you like.
Matches added by `prem-track-btw fetch` or `prem-track-btw import` show up in the
open app by themselves, a moment after they are saved. It reads `PREMTRACK_DB` like the CLI
and remembers its choices in `~/.config/prem-track-btw/app.json`.

**Preferences** (Ctrl+, or the gear in the title bar) has two pages. **Steam** holds the
Steam login (see [Fetching your demos](#fetching-your-demos)), the settings Sync needs and a check of
them with Steam. It also shows the demos folder and deletes the demos whose
matches are saved (the matches keep their stats and reviews, but can't be
replayed, watched in CS2 or analyzed again). **AI Models** shows your graphics
card, downloads the model suggested for it (or the other one), tests model
files with this build's llama.cpp, adds model files from anywhere, and picks
the default model and the context size. It also shows the models folder and
moves it elsewhere. A download carries on when the preferences are closed.

To build the programs yourself:

```bash
cargo install --path crates/cli       # the `prem-track-btw` command
cargo install --path crates/desktop   # the app, `prem-track-gui`
cargo install --path crates/trainer   # the trainer the app opens, `prem-track-trainer`
```

On Linux, `packaging/install-from-source.sh` does all three and adds a launcher. Run it
again to update; `--uninstall` removes them. The build needs the development
packages of libxcb, libxkbcommon, fontconfig, Wayland and Vulkan;
[the release workflow](.github/workflows/release.yml) lists them for Debian and for Windows.

## Fetching your demos

`prem-track-btw fetch` finds matches you played since last time, downloads their demos
from Valve into `~/.local/share/prem-track-btw/demos`, and adds them to your history.

**Setup (once)**: the app walks you through it when it has no matches yet (see [Desktop app](#desktop-app)). It is also under **Preferences → Steam** (Ctrl+,), or by hand:

1. Fill in the settings. In the app the link buttons next to each field open
   the page it comes from; by hand, run `prem-track-btw fetch` once, which creates
   `~/.config/prem-track-btw/fetch.toml` (readable only by you), and fill that in:
   - `steam_api_key`: from https://steamcommunity.com/dev/apikey
   - `auth_code` and `known_share_code`: on Steam's
     [match history page](https://help.steampowered.com/en/wizard/HelpWithGameIssue/?appid=730&issueid=128),
     create the authentication code and copy the share code of a recent match
   - `account_name`: your Steam login name
   - `steam_id`: only for another account than the one you log in with (see
     [A second account for syncing](#a-second-account-for-syncing))

   In the app, both fields take a login name or a SteamID64, for an account
   Steam remembers on this computer.

   **Check with Steam** in the app asks the Steam Web API whether it accepts them.
2. Log in once: **Log In** in the app, or `prem-track-btw fetch` in a terminal. Type your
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

Progress lives in `~/.local/share/prem-track-btw/fetch-state.json`. A match that fails
is retried on later runs, up to 3 times. Valve deletes demos after about a
month, so fetch at least that often.

**Things to know:**

- Fetching logs your account in and shows it as playing CS2 for a few seconds.
  Don't run it while you're in a CS2 match on that account: Steam allows one
  game session, so it can disconnect you.
- Only Valve matchmaking (Premier, Competitive, Wingman) has share codes.
  FACEIT matches aren't included.
- Login data (`steam-login.json`, `steam-guard.json`) is kept in
  `~/.local/share/prem-track-btw/`, readable only by you. Your password is never
  stored, by the app or the command.

### A second account for syncing

The account that logs in only asks for the demos' download links; it doesn't
have to be the one whose matches you want. So you can log in with a second
account, and the one you play on is never logged in by a sync:

- `account_name` (**Login** in the app): the second account
- `steam_id` (**Show another account's matches**): the account you play on
- `auth_code` and `known_share_code`: from the account you play on

Sync then fetches new matches while CS2 is running too. It still doesn't when
the account that logs in is the one last logged in to Steam on this computer,
as when you play on it and follow a friend's matches, or when Steam's list of
accounts (`loginusers.vdf`) can't be found, as with Steam from Flathub.

## Older matches

While no fetched match is saved yet, `prem-track-btw fetch` and Sync also get the
matches in CS2's "Your Matches" list (your last 8), since the share code is
usually that of the latest. If Steam doesn't send the list, the next ones ask
again; `fetch --no-import` gets it only once. The same goes for the first run after
you switch to another Steam account. After that they only walk forward
from the last match they know. To pick up earlier ones while Valve still keeps their demos (about four weeks):

- `prem-track-btw fetch --recent` asks the Game Coordinator for that list again.
- `prem-track-btw fetch --from <share code>` walks forward from an older match. Share
  codes are under "Open in CS2" on a Leetify match page, or in CS2's match
  history. Matches you already have are skipped, and expired demos aren't retried.

## AI review

**Without a model.** `prem-track-btw review` reviews one match at once (`prem-track-btw review 3`
for your third-newest), from what is saved of it, so the demo may be gone. It
picks up to three things to work on:

- a way of dying, when it was at least three of your deaths and you did it
  clearly more often than the other players in the match (most people die
  untraded now and then);
- a place you died at three times or more on one side, and more often than the
  others who played it, with the map guide's advice;
- a skill you beat fewer than 35% of the players in your matches in (or, until
  there are enough of them to compare with, one below a rule of thumb);
- a mistake in your buys.

What cost your team the most chance of winning rounds comes first, and two
that are about the same rounds are told as one. When nothing stands out, it
says so. Below are your costliest deaths to rewatch, and one thing to keep in
mind for each thing to work on.

**With a model.** `prem-track-btw review --ai` has an AI coach write the
review instead. It sees more: every round and every death at once, and your
own notes. The model runs on this computer with
[llama.cpp](https://github.com/ggml-org/llama.cpp), so nothing leaves it. It
gets the match's stats, every skill against your earlier matches (`--last`)
and its rank among the players in your matches (as in `prem-track-btw skills`), every
round, and every one of your deaths as `prem-track-btw deaths` shows them, with how far
each moved your team's chance of winning the round, your buy mistakes, your
clutches and your best moments. It writes:

- a summary of how the match went;
- two to four things to work on, each with the rounds it showed in, the facts
  behind it and what to do about it;
- what went well;
- rounds worth rewatching in the demo, with the time and what to look for;
- a short plan for the next match.

```bash
prem-track-btw model pull                    # the model suggested for your graphics card
prem-track-btw review                        # review your newest match, without a model
prem-track-btw review --ai                   # have the default model write it
prem-track-btw review --fresh                # write a new one instead of showing the saved one
prem-track-btw review --facts                # print exactly what the model is given, and stop
prem-track-btw review --model gemma-e4b      # another model, or the path of a .gguf file
```

Other players appear as "Enemy 1" or "Teammate 2"; their names aren't in
the facts. Numbers in a review that aren't in the facts are flagged below it.

**Beyond one match.** The same model does more. Like its review,
each is written from facts the program counts, which `--facts` prints; the
model only picks what matters and puts it into words. All but answers are
saved, and `--fresh` writes a new one.

- `prem-track-btw coach` looks for what repeats over your last 10 matches
  (`--last`): up to three things to work on, each with rounds that show it.
- `prem-track-btw goals track 1` makes the report's first priority a goal. It
  is measured by one number, such as the share of your deaths with nobody
  close enough to trade you. After 5 more matches the program (not the model)
  says whether it got better, against your 10 matches before. Reviews and reports
  take your goals into account. Up to 3 at a time; `goals close 1` ends one.
- `prem-track-btw explain 12 3` explains round 12 of your third-newest match from
  its demo: what happened, the moment that decided it by the
  [win chance](#metrics), and what you could have done with what you could
  know then. It needs no model; with `--ai` (or `--model`) a model writes it.
- `prem-track-btw brief mirage` is a short plan for both sides of a map, from
  your matches there, your spots in the profile and the map guide.
- `prem-track-btw ask "…"` answers a question. The model first picks up to three
  lookups from a fixed list (how or where you die, your buys, one round, …),
  the program runs them, and the model answers from what they give. It says
  below the answer what was looked at.

A small model can still misread its facts: check a claim against the rounds
it names.

**Models.** Three are known to write full reviews, all Gemma 4 from unsloth
on Hugging Face:

| Name | File | Suggested for | Video memory for a review |
|---|---|---|---|
| `gemma-12b` | 4-bit (QAT), 6.7 GB | 10 GB of video memory or more | about 7.4 GB; 7.9 GB with notes filling 32k |
| `gemma-e4b` | 4-bit, 5.0 GB | 6 to 9 GB | about 3.6 GB |
| `gemma-e2b` | 4-bit, 3.1 GB | less than 6 GB | about 2.0 GB |

A review takes about 25 seconds on an RTX 4080. The memory figures are
measured on top of what the desktop already uses. `prem-track-btw model list` shows
your graphics card, which model it suggests and what is installed. A
download that breaks off continues where it stopped, and the file is checked
against its checksum. The model is loaded for the one review and unloaded
again, so it doesn't hold video memory while you play.

**Your own model files.** Any chat model in GGUF format works:

```bash
prem-track-btw model add ~/models/some-model.gguf       # --full for a full review
prem-track-btw model test ~/models/some-model.gguf      # does this build's llama.cpp run it?
prem-track-btw model default ~/models/some-model.gguf   # or a name; --clear for the best installed
prem-track-btw model remove ~/models/some-model.gguf    # forget it (the file stays)
```

A model file of your own writes a brief review (a summary, up to three things
to work on and what went well, from the match's stats and a summary of where
and how you died) unless it is added with `--full`: only capable models,
such as Gemma 4 E2B or bigger, handle every round and death. `.gguf` files put in
the models folder are found without adding them. These settings live in
`~/.config/prem-track-btw/ai.toml`, shared with the app.

**The models folder.** Models are downloaded to
`~/.local/share/prem-track-btw/models` unless you pick another folder, on a
bigger disk say: in the app under **Preferences → AI Models**, which offers to
move the model files there, or by hand with `models_dir = "/path/to/models"`
in `ai.toml` (then move the files yourself). Model files of your own and the
default follow the files the app moves; a file whose name the new folder
already has stays where it is.

**How you died, and where.** Fixed rules label each of your deaths with what
it shows, such as "caught by an enemy who saw you first", "no teammate close
enough to trade you" or "died with a flash, HE or molotov unused"; `prem-track-btw
deaths` prints them too. On the Active Duty maps (Ancient, Anubis, Cache,
Dust II, Inferno, Mirage and Nuke) a full review also gets what each place in
your deaths is, how to play it on the side you were on, and notes on the
angles you were shot from: the common lines of fire on each map, which cover
about 60% of all deaths in the matches they were checked on, and how to hold
the main ones yourself. The guides are keyed by the game's own place names
and live in `crates/cli/knowledge/`. Every review also gets, for the one or
two guns you sprayed with most in the match, how that gun's spray moves and
how to control it (`knowledge/sprays.toml`, every automatic gun, written from
Valve's weapon data and training guides and checked against the recoil
measured in the demos).

**Economy, roles and tactics.** Each round in a full review is labelled with
both teams' buy (pistol round, eco, force buy or full buy, from what they
carried when the round went live), and the review reads a guide to the game
as a whole (`knowledge/game.toml`): how to play each kind of buy, playing
against an eco, the loss bonus, saving and dropping weapons; the roles (entry
fragger or opener, second entry, support, AWPer, lurker, anchor, rotator,
in-game leader, closer); tactics such as defaults, executes, rushes,
splits, fakes, stacks, retakes, post-plants, crossfires and trading; and how
angles work: holding and clearing them, peeker's advantage, kinds of peek,
peeking again, off-angles, and being open to several enemies. It takes
about 4,300 tokens of the context, ahead of your own notes.

**Coaching notes.** Every `.md` or `.txt` file in
`~/.local/share/prem-track-btw/knowledge/` is given to the model with each full
review, as reference to explain what it sees and choose advice from: map
callouts and default setups, utility line-ups, your role, what you are
working on. The app's **Profile** page, under Coaching, writes one of them,
`my-profile.md`, from a form: your role, where you play each map, what you are
working on and your strengths, filled in from your stats or suggested by the
local model.
What doesn't fit the context next to the match is cut off. The
context is 32,768 tokens unless set otherwise (`context` in `ai.toml`, or the
app's preferences); a 30-round match takes about 13,000 of them with the
answer, so the rest is room for notes. More context takes more video
memory and time only when your notes fill it: with `gemma-12b`, a review
with 128k of notes took 8.5 GB and almost two minutes. If a review fails for
lack of memory, pick 24k.

**Building.** Both programs build llama.cpp by default and run the model on
any GPU through Vulkan, which needs the Vulkan and SPIR-V headers and the
`glslc` shader compiler (`packaging/install-from-source.sh --check` says what's missing). The
first build compiles llama.cpp, which takes about two minutes. The app's trainer also builds the
film's video encoder, which needs `cmake` and `nasm`:

```bash
cargo install --path crates/cli                                  # GPU (Vulkan)
cargo install --path crates/cli --no-default-features --features ai   # CPU only (slow)
cargo install --path crates/cli --no-default-features            # no AI coach
```

Reviews are saved in the match database per model and comparison, so asking
again shows the saved one at once.

The desktop app has the report with your goals, and questions, under **Coaching**
in the sidebar, a briefing under each map on **Maps**, and **AI coach** under
**Explain** in the 2D replay. Nothing is written until you ask for it, since it uses the graphics card.
A match's page shows the review without a model for the player picked, in a
**Review** group. **AI coach** there has the model's: the saved one, or a button to write one. A dropdown
in the group's header picks another installed model for that match; each
model keeps its own review of a match. Downloading models, adding your own,
testing them and picking the default are under **Preferences → AI Models**
(Ctrl+,).

## Skills and focus areas

`prem-track-btw skills` ranks your last 10 matches (`--last`) against the players in your matches.
For every metric it shows your value, the group's average, and "better than
X%": the share of the group's single matches you beat, with
words (Poor, Subpar, Average, Good, Great) and the change from your 10 matches
before. Single matches spread wider than a 10-match average, so percentiles
lean towards the middle; 80% is a real strength.

The group is everyone else in your saved matchmaking games, so roughly your
own rank.

Metrics are grouped into skill areas (crosshair placement, holding angles,
peeking, reaction, headshots, first-bullet accuracy, spray control, counter-strafing,
opening duels, angles you are open to, trading, flashbangs, utility). The three weakest are your **focus areas**, each with
concrete practice advice; the strongest are listed as strengths. The desktop
app has them on its skill area pages, and the three weakest on the Overview.

## Deaths

`prem-track-btw deaths` lists your deaths in one match (`prem-track-btw deaths 3` for your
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

Place names and who-saw-whom need the map's mesh (`prem-track-btw maps update`).
Matches saved before this existed have no deaths until their demos are
analyzed again: `prem-track-btw import` does that for every demo it finds.

## Finding throws

**Find a throw** is a tab of each map on the **Maps** page, for
Ancient, Anubis, Cache, Dust2, Inferno, Mirage and Nuke. Pick smokes, flashes or
molotovs and click the map:

- **Spot to hit** is where it should land, **Where I stand** is where you throw
  from. Use either, or both.
- **Close the view between** lists smokes that block the view between two places.
- The filters keep only one way of throwing: standing, crouched, a jump throw,
  running or a running jump.

You get up to 30 throws, best first. Pick one to see its steps, how far off it
lands if your aim is a little off, how often real smokes thrown that way landed
where they should, and what it blocks. It also says when a throw was used in two
or more rounds of your own matches. **Copy practice commands** copies the console
commands that put you in the right place with the right aim, for a practice match
with cheats on.

The throws come from a search of every standing place on each map, by the flight
of real grenades measured in demos. [How well it does](research/grenades/EXAM.md)
was tested on matches kept apart for that: on every map, 98.8% or more of real
smokes landed within 20 units of where they were worked out to. Of the smokes
pros throw again and again, the search had 90% or more on five maps and 88.6%
on Mirage, just short of the goal; Cache had no pro matches to test it with. The
app shows only the best of each search, so a good throw can be missing. The order
they are kept in was learned from the CAC 2026 demos in
[cs2povarchive/cs2-demos](https://huggingface.co/datasets/cs2povarchive/cs2-demos)
(Apache 2.0).

### Smoke tips

Your breakdown on a match's page has a **Smokes** group, and `prem-track-btw
deaths` prints the same below your deaths:

- **Smokes that missed.** A usual spot is one that smokes landed at in two or
  more rounds of your matches. If yours came down near one, it says by how much,
  and what went wrong: the aim, still moving, an enemy in the way, a fire, or a
  closed door or window. Whether you meant that spot can't always be told, so the
  tip then starts with "If".
- **Smokes that would have hidden you.** For up to three deaths by gun, a throw
  from a place you had been at shortly before that would have blocked the view of
  who shot you.

Each tip opens the round in the replay and has the commands to practice it. They
are tried out on the walls of the maps in your own CS2, so they need CS2 on the
same computer. A match on an older version of the map has none. One saved before
throws were recorded gets them once Sync has analyzed it again, if its demo is
still there.

## Command line

```bash
cargo install --path crates/cli            # installs the `prem-track-btw` command
cargo install --path crates/desktop        # optional: the desktop app, `prem-track-gui`
                                           # both build llama.cpp for AI reviews; see "AI review"
prem-track-btw maps update                 # map meshes for line-of-sight metrics, radars for replays (~50 MB the first time)

prem-track-btw analyze                     # newest demo in your CS2 replays folder (saved to history)
prem-track-btw analyze path/to/match.dem   # a specific demo
prem-track-btw analyze --player "name"     # someone else (SteamID64 or part of a name)
prem-track-btw analyze --json              # full report as JSON
prem-track-btw fetch                       # download your new matchmaking demos and add them to history
prem-track-btw import                      # save every demo in your replays folder (or pass files/folders)
prem-track-btw history                     # your saved matches, newest first
prem-track-btw trends --last 10            # last 10 matches vs the 10 before, plus per-map results
prem-track-btw fetch --recent              # your last 8 matches from CS2's "Your Matches" list
prem-track-btw fetch --from CSGO-xxxxx-…   # every match since an older share code (demos last ~4 weeks)
prem-track-btw skills                      # percentile per skill and your focus areas
prem-track-btw compare                     # vs the other players in your own matches
prem-track-btw deaths                      # how you died in your newest match, death by death, and smoke tips
prem-track-btw review                      # what to work on from your newest match, without a model (see "AI review")
prem-track-btw coach                       # what to work on, from your last matches together
prem-track-btw goals                       # what you track from that report, and whether it gets better
prem-track-btw explain 12                  # what decided round 12 of your newest match, without a model
prem-track-btw brief mirage                # how to play your next match on a map
prem-track-btw ask "why do I lose my T sides?"   # a question about your matches
prem-track-btw model pull                  # the AI model suggested for your graphics card
prem-track-btw compare --vs donk           # vs one player's stored matches

```

If you don't pass `--player`, every command reports on your own account, the same
one the app shows: the `steam_id` in `fetch.toml` (**Preferences → Steam** in the
app), or else the account Sync is logged in with, or else the Steam account
logged in on this machine (read from `loginusers.vdf`).

## Match history

Matches are stored in SQLite at `~/.local/share/prem-track-btw/matches.db` (change it
with `--db` or `PREMTRACK_DB`). Every player in the demo is saved, not just you, so
lobby comparisons are possible later. Demos are identified by a hash of their
contents, so importing the same file twice does nothing. Bump
`ANALYSIS_VERSION` in `crates/analysis/src/lib.rs` when metrics change, and
`prem-track-btw import` will re-analyze any stored demo it comes across again; the
app's Sync does it for every saved match whose demo is still there. A match
analyzed again keeps its reviews.

Valve demos come with a `.dem.info` file. When it's present, the real match
time and Valve match ID are read from it. Otherwise the demo file's date is used.

Trends combine matches by volume (accuracy over 10 matches is total hits ÷
total shots), so one short match can't skew them. Tracked metrics are defined in
`crates/analysis/src/trends.rs`.

## Line of sight

Crosshair placement, reaction time and time to damage need to know when an
enemy *appears*. That comes from ray casts against each map's collision mesh,
from awpy's data releases ([awpy-data](https://github.com/pnxenopoulos/awpy-data),
`geometry.zip`). `prem-track-btw maps update` downloads them into
`~/.local/share/prem-track-btw/maps` (change with `--maps` or `PREMTRACK_MAPS`); `prem-track-btw maps
status` lists them. The app's Sync does the same by itself, once a day at most. awpy-data has a release for about every
CS2 update; only the maps that changed are downloaded. Without a mesh for the demo's map those
metrics are skipped, and once Sync has downloaded one, the matches saved without it are analyzed
again if their demos are still there.

An enemy counts as seen while there is a clear line from your eyes to their
head or chest, no smoke in between, and they are on your screen (inside CS2's
default field of view). A sighting starts when that begins after at least a
second without it. Positions are sampled every 2 ticks. On the test demo, 100 of
the 103 gun kills that weren't wallbangs or through smoke were preceded by a
sighting of the victim.

The game's own "spotted" flag can't be used for this: it is only set once an
enemy is already near the observer's crosshair, which makes everyone's
placement and reaction look far better than it is.

## Metrics

- **Aim:** accuracy, accuracy with an enemy in view, first-bullet accuracy (first shot after a 0.5 s pause), spray accuracy (bullets 4+ of a full-auto spray), headshot share of hits, kill distance, kills by weapon
- **Weapons:** per gun, kills, headshot kills, shots, hits, damage and hits per body part; per automatic gun, how the aim moved through each spray of 4 bullets or more (cut where it jumps more than 8° between two bullets, a switch to another target), and the gun's recoil per bullet from every hit in the match (`guns.rs`)
- **Crosshair:** each player's crosshair code, read from their controller (`crosshair.rs` decodes it)
- **When an enemy appears:** crosshair distance from their head (median, share within 5°, and whether it sits low), reaction time to your first shot, time to damage
- **Angles:** what you did when a line of sight opened between you and an enemy (`angles.rs`): the share of enemies who stepped out while you held still that met your crosshair within 5° of the head, the same share for enemies you stepped out on, how often you were moving across the enemy's view rather than towards or away from them as a fight began, and of your fights (gun damage within 3 s), the share with an enemy who wasn't on your screen and the share begun in view of a second enemy. In 7,200 fights to the death from 47 matches, players holding still won 65% with the crosshair within 5° and under half beyond 10°, 15% against an enemy who wasn't on their screen, and about a third with a second enemy looking on, whichever team had more players left. Peeks won 60% with the crosshair within 5° and under half beyond 10°, and moving across the enemy's view won 54% against 49% for moving more towards them. How far from the corner each player stood and whether a peek was run or shift-walked made no difference, so neither is measured
- **Movement:** shots fired above 34% of the weapon's max speed (missed counter-strafe); counter-strafing as Leetify's glossary defines it: of the rifle shots with an enemy in view and not crouched, the share at or below that speed; mid-air and crouched shots, speed at shot
- **Utility:** grenades thrown, enemies and teammates flashed, blind seconds, flash assists, flashes that blinded an enemy your team killed while blind, HE and fire damage, grenade value still held at death
- **Throws:** how every grenade was thrown (place, aim, movement and button) and where it landed or went off, for the [smoke tips](#smoke-tips)
- **Hand:** from the input data, which shows what happened between two ticks. For the first rifle shots after a run: the share fired while still too fast to shoot straight, the share within 100 ms of being slow enough, and the average wait from there to the shot. For stops: the share where the opposite key came more than 2 ms after you let go of the first. For flicks: the share whose main movement ends more than 1° below the head, and how far the first shot after it is from the head (up to 3°). For rifle sprays: how far each bullet lands above or below the last, and how far the spray climbs with each. How these were chosen and tested: [EXAM.md](research/hand-coach/EXAM.md)
- **Sensitivity:** the in-game sensitivity, from how far each mouse count turned the view
- **Deaths:** traded share, died while blind or reloading
- **Trading:** teammates' deaths you traded, and your deaths that were traded, counting only those with a teammate within 800 units (about 15 m)
- **Rating:** one number per match in the style of HLTV's Rating 3.0, whose formula isn't public, so this is the tool's own. Six sub-ratings, each 1.00 for an average match: kills per round (25%) and survival (12%), both weighted by the equipment gap in each fight, damage (15%), KAST (10%), multi-kills (8%) and round swing (30%), which is the impact rating below. The averages come from 500 player-matches around 15,000 Premier rating, where nine in ten matches rate between 0.66 and 1.34. It will not match HLTV's number for the same match
- **Impact rating:** win probability added per round, in percentage points. Each kill moves the chance of winning the round (from who is alive and whether the bomb is down); the victim loses that change and the enemies who damaged them share it by damage, and planting the bomb earns its change too. The odds are a fit to 8,240 round states from 50 matches around 15,000 Premier rating. Over 459 player-matches it correlated 0.92 with Leetify's rating, which works on the same idea
- **Win chance in the replay:** each side's chance to win the round from a moment on, every quarter of a second, from health, armor, weapons, grenades, the clock, the bomb, smokes, fires and, on the maps it knows, where all ten players are. It is a trained model of its own (`crates/engine`), built into the app, and runs on the processor. **Explain** goes by it too, and takes the moment the round was lost as its turning point when a kill or the plant made it. The impact rating and AI reviews use the simpler odds above, from who is alive and the bomb, so their numbers can differ from the bar's. How it was trained and how good it is: [ENGINE.md](research/win-engine/ENGINE.md)
- **Premier rating:** read from the demo for every player: the rating going into the match, and the one the game predicted for its result. The app's Overview shows where you stand and the Impact page charts it match by match. A new season starts over: until the 10 wins that give you a rating, the app shows how many you have (`4/10`). A rating that ran out because you didn't play shows as Expired until your next win. The win that brings a rating doesn't say which, so it shows once the next match is saved. A new season is told by your win count starting again, not by a date, and averages, comparisons and trends of the rating count only this season's matches
- **From awpy:** K/D/A, ADR, KAST, HS%, opening duels, multi-kills, clutches

The coaching thresholds in `insights.rs` are rules of thumb until real baselines exist.

## Glossary

| Term | Meaning |
|---|---|
| **ADR** | Average damage per round |
| **Buy** | What you carry into a round, by value: eco (little), force buy (what you can afford) or full buy (rifle, armor, grenades) |
| **Clutch** | A round you win as the last one alive on your team, such as 1v2 |
| **Counter-strafe** | Tapping the opposite movement key to stand still before you shoot |
| **C-Str** | Counter-strafing: share of your rifle shots, with an enemy in view and not crouched, that you had slowed down enough for |
| **Crosshair placement (Xhair)** | How far your crosshair is from an enemy's head when they appear, in degrees |
| **EF** | Enemies flashed |
| **eDPI** | Mouse DPI × in-game sensitivity |
| **FKD** | First kill difference: rounds you got the first kill in, minus those you were the first to die in |
| **Flick** | A quick mouse movement onto an enemy, before a shot |
| **Focus area** | One of your three weakest skills, compared with the players in your matches |
| **HS%** | Share of your kills that were headshots |
| **Impact rating** | How much you moved your team's chance of winning, per round |
| **KAST** | Share of rounds in which you got a kill or an assist, survived or were traded |
| **Lobbies** | The other players in your saved matches: who you are compared with |
| **Line-up** | A place and an aim that land a grenade on the same spot every time |
| **Opening duel** | The first kill of a round |
| **Peek** | Stepping out from cover to look or shoot |
| **Premier rating** | Your number in CS2's Premier mode |
| **Rating** | One number per match; 1.00 is average |
| **S. Acc** | Accuracy with an enemy in view |
| **Share code** | The `CSGO-…` code that stands for one match; Sync uses it to find your demos |
| **Trade** | A teammate kills your killer soon after you die |
| **TTD** | Time to damage: from an enemy appearing to your first hit |
| **Utility** | Grenades: smokes, flashes, HE and fire |

## Layout

| Crate | What it does |
|---|---|
| `crates/analysis` | `analyze(path, maps_dir) -> MatchReport`: awpy stats plus the metrics in `metrics.rs`, line of sight in `engagements.rs` and the coaching rules in `insights.rs` |
| `crates/engine` | the win-chance engine behind the replay's bar, with its trained model |
| `crates/throws` | where a thrown grenade goes: CS2's collision shapes, the flight through them, a smoke's shape, and the search for throws |
| `crates/store` | SQLite match history: save reports, read a player's matches |
| `crates/fetch` | share codes, Steam Web API, Game Coordinator login and requests, demo download and unpacking |
| `crates/cli` | `prem-track-btw` binary: analyze, fetch, import, history, trends, compare, maps; its modules double as a library for the app |
| `crates/coach` | what the AI coach reads and writes: prompts, reviews and running the model |
| `crates/drills` | the trainer's drills without an engine: what to aim at, how the view turns, how a run went |
| `crates/view` | what the app shows, without its toolkit: reading the database, settings, wording and grades |
| `crates/desktop` | `prem-track-gui`: the desktop app, made with GPUI (pages in `src/pages`, charts in `src/chart.rs`) |
| `crates/moments` | what a player did well in a round and why a death was avoidable: what films and **Explain** are told from |
| `crates/film` | turns a demo into a one-minute film: picking the moments, the script, the camera, the voice, the pictures and the mp4 |
| `crates/trainer` | `prem-track-trainer`: the window the drills run in, made with [Bevy](https://bevy.org), which the app opens; `prem-track-trainer film` makes the films |

Examples in `crates/analysis/examples` help when adding or checking a metric:
`probe` (raw awpy rows), `fields` (a class's networked fields), `sightings`
(line-of-sight coverage and crosshair angles), `angles` (every line that opens
between two enemies, and who won the fight), `sprays` (each spray, bullet by
bullet) and `win` (the win chance through a round). Run one with
`cargo run --release -p cs2-analysis --example <name> -- …`. Those in
`crates/throws/examples` check and search grenade throws (`-p cs2-throws`).

A map's Guide is a text file, `crates/cli/playbooks/<map>.toml`: to write one for
another map, start from Mirage's and add it to `crates/cli/src/playbook.rs`.
`cargo test -p prem-track-btw --lib playbook` checks that its places are on the
map and that the finder has its throws. On a map with two levels, such as Nuke,
points on the lower level have their height too: `[x, y, z]`.

## Releases

`.github/workflows/release.yml` builds every package on GitHub. To release:

1. Set `version` in `Cargo.toml`, run `cargo check` so `Cargo.lock` follows, and commit.
2. Tag that commit and push the tag: `git tag v0.2.0 && git push origin v0.2.0`.
3. The run makes a draft release with the packages and their checksums. Look it over and publish it.

Pull requests that change the packaging build the packages too, without a
release. `packaging/linux/package.sh` packs a local build the same way.

## License

MIT, see [LICENSE](LICENSE).

The win-chance engine in `crates/engine/model` was trained on other people's
match data: [ESTA](https://github.com/pnxenopoulos/esta) by Peter Xenopoulos
and Claudio Silva (CC BY-SA 4.0), CS2CD (CC BY 4.0) and public CS2 demos.
[ENGINE.md](research/win-engine/ENGINE.md) lists them all.
