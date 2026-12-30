# Where this stands

29 December 2026, 13:40. The finish line and its rules are in `EXAM.md`, the flight's rules in `PHYSICS.md`, a sceptic's review in `SCEPTIC.md`; what may be opened is in `seal.py`. Branch `grenade-finder`; nothing is pushed.

## The finish line
| Goal | State |
| --- | --- |
| 95% of real smokes land within 20 units, each map | **Met**, sealed: 98.8% (Ancient) to 99.4%. Opened once, commit 0c96e13 |
| Flashes and fires, apart | Sealed: flashes 99.6% or more, fires 99.3% or more on every map |
| The search finds 90% of hidden pro throws | Sealed, opened once at 9759800: **met on Ancient (93.9%), Anubis (91.3), Dust2 (96.4), Inferno (90.6) and Nuke (97.5), not on Mirage (88.6)**. Cache has no pro throws, so no result |
| Blocked views checked by rays and real rounds | Rays: 96.7% of lines agree with real smokes, sealed (best ball 96.2%). Real rounds: **not met as written** (`EXAM.md`) |
| 45 of 50 land in the game | The owner's turn: the 50 are on the page, none thrown yet |

## What there is
- **Shapes** (`crates/throws`): the full collision data of all seven maps from the installed CS2, read only, never written to disk.
- **Flight and release** (`flight.rs`, `release.rs`, `world.rs`, `replay.rs`): from the thrower's place, speed and aim, with players, fires, doors and glass.
- **Search** (`search.rs`, `spots.rs`, `examples/find.rs`): ten ways of throwing from every standing place, all kinds at once, about half an hour a map on 22 threads.
- **Smoke shape** (`smoke.rs`), views it closes (`examples/covers.rs`), line of sight (`examples/sight.rs`).
- **App** (merged from `grenade-app`): `ANALYSIS_VERSION` 24, a Smokes section on the match page and in `prem-track-btw deaths`. Aim tips say "if this smoke was meant for": demos don't show what a player meant.
- **The app's finder** ("Find a throw" on the Maps page, `crates/cli/src/finder.rs`, `crates/desktop/src/pages/finder.rs`): all seven maps, from `crates/cli/line-ups/de_*.zst` (23 MB, 2.0 million throws). The owner asked for Mirage and Cache on 29 December 2026, after the exam: the page says under the map that Mirage is just short of the goal and that Cache's search couldn't be tested. `page/app.py MAP OUTDIR` makes them. They hold no player's throws, and their ranking (`page/weights-app-*.json`, `learn.py --app KIND MAP...`) is learned from the CAC 2026 demos alone. Of the development demos' repeated throws they hold about as many as the private page's lists without players' throws (smokes on Ancient 17 and 17 of 67, Nuke 13 and 14 of 72, Dust2 12 and 12 of 258, Inferno 16 and 20 of 136, Anubis 3 and 2 of 53; Mirage's list holds 42 of 215, and Cache has none to compare). Marks come from the user's own matches. After CS2 changes a map the app says so; the example `finder DB STEAMID` tries the lists again on the installed maps: on 29 December 2026 99.8% or more of a sample landed within 20 units.
- **"Would have hidden you" tips** are on for all maps, on Mirage and Cache since 29 December 2026 at the owner's request. Thrown again tick by tick with doors and windows (`examples/smokes.rs`, `all de_mirage` and `all de_cache`), all 428 tips for everyone in the 22 matches there landed in the same place, hid the player and were there in time, as on the other maps. What the exam found missing there means a death can go without a tip, not that a tip is wrong.
- **Page:** a private artifact, "Grenade finder" (https://claude.ai/artifact/CY4y4AJ9iEt6SyZVnoo3dP). The owner's marks are in its database, collection `tests`. Its source was removed from the repository on 30 December 2026, at the owner's request: the app's finder took its place. The last version is in commit 3ea72c8 (`page/index.html`, `build.sh`, `floor.py`, `meta.py`).

## Making the lists
In `page/`: `app.py MAP OUTDIR` (the app's lists), `learn.py KIND MAP...` (what players tend to throw, from development demos), `pick.py MAP KIND OUTDIR` (the private page's lists), `check.py`. The sealed rates are in `exam.json`. `pick.py` also writes the list without the throws seen in demos, for the exam.

## Known limits
- **The shown list is not the full list.** The full one has tens of millions of throws a map. The page's 20 a landing place hold 45 of Mirage's 217 repeated smokes; the others are added from development demos and marked. Where the search has none, or only one that needs too exact an aim, the players' own place and aim is added if it lands there as a recipe (`examples/recipe.rs`), among them the most thrown smoke of all (63 rounds). Of Mirage's flashes 27 repeated ones stay out, all thrown on the run. From the recorded movement their throws land within 20 units, so the flight is right, but no recipe says how those players moved: 11 had a slower or shorter run-up, 8 ran sideways or diagonally, 3 a little off their aim, 4 straight at full speed, and 1 was a running jump throw with the right button. The ways in `search::MORE` are only added from players, except for Ancient's flashes, which the search tries them for.
- **Running throws** keep their promise less often: 88% within 40 units against 97% from a standstill. They come later in the list.
- **Standing places 28 to 32 units apart are too coarse for some throws.** Mirage's standing smoke from (1148, -1184) to (-451, -1607) (11 rounds in the development demos) only works from a 16 unit stretch of a wall, x 1140 to 1156. The search tried 1136 and 1168, where next to no aim gets there. From 1148 the aims it tries would have hit (`examples/aims.rs`). Closer places along walls would find it, for a longer search.
- **A jump with the right key pressed at the same moment** often goes wrong even from the recorded movement: 9 of 12 such smokes on Mirage, all much the same throw, miss by 70 to 570 units. The speed is off by 1.4 to 3.8 units a second, and the smoke then goes another way.
- **Inferno's current version** is in one sealed match only: its rate rests on older ones.
- **Cache** has no pro demos: no discovery result there.

## The lists
All seven maps are searched (`found/v2`) and have their lists. The page shows all seven, since 29 December 2026 at the owner's request; for Mirage and Cache it says what the exam found. The 50 test throws stay on the five maps that pass. All seven maps' page files are in `~/.cache/prem-track-grenades/paused-2026-12-28/page7`.

Repeated throws of the development demos that the full lists hold:

| Map | Smokes | Fires | Flashes |
| --- | --- | --- | --- |
| Ancient | 64 of 67 | 39 of 43 | 27 of 42, 37 with the added ways |
| Anubis | 52 of 53 | 28 of 29 | 33 of 36 |
| Dust2 | 255 of 258 | 206 of 211 | 262 of 281 |
| Inferno | 129 of 136 | 137 of 140 | 75 of 82 |
| Mirage | 209 of 215 | 124 of 128 | 111 of 133 |
| Nuke | 71 of 72 | 44 of 45 | 35 of 39 |

**Ancient's flashes** were also searched with the 13 ways of `search::MORE` (`find CSGO MAP THREADS OUT 10,11,...,22`), at the owner's wish: jump throws and forward runs with other buttons, then full runs with only the left or right key, and running jump throws half to a side. `found/v2/ancient-flash.bin` holds all; the list with the usual ways alone is `found/more/ancient-flash-usual.bin`. Of the 11 repeated flashes that needed another button, it finds 10, 7 with an aim within 2 degrees of a player's and 3 within 4. The last one is thrown from a slower run to the side (203 to 214 units a second instead of 245). Also missing: 2 crouched, 1 on the move and 1 jump throw with the left button.

Against real throws of all development demos (`from_aim`, line-ups from a standstill, any kind): runs with one side key alone 3 of 4, running jumps with the left key 9 of 10 within 40 units. Too few to give a rate. Runs half to a side: one throw, 8 units off; jumps from such a run: none.

`pick.py` needs up to 6 GB for a smoke or fire list, `learn.py` 8 GB; flashes more.

## Next
Only the owner's 50 throws are left (page, "What I need from you"; 45 have to land). Read the marks with `db_list`, collection `tests`.

**The search stays as it is:** the owner decided that on 29 December 2026, after Mirage fell short. The app and the private page show Mirage and Cache all the same, at the owner's request. What would be next for the search: over all maps, 23 of the 36 missed pro smokes were thrown with both buttons, which the search only tries from a standstill (8 of 10 are missing in the development demos too). `find CSGO MAP THREADS OUT 10,11,12,13,14` adds those ways. It would have to be the same for all maps and a new release candidate, and the sealed set has been used once.

## Things to know
- **Data** is in `~/.cache/prem-track-grenades/`: `dumps1/` throws of the development demos, `exam/` (examiner only), `csgo` (link to the game's folder), `bin/`, `found/`, `dev-list.tsv` (private).
- **Map versions** (from the checksums in awpy-data's releases since July 2026): Dust2, Nuke, Anubis unchanged. Ancient and Mirage changed on 23 September, Mirage, Inferno and Cache on 17 December, Inferno also on 24 November, Cache also on 4 August, 10 and 23 September.
- **Licences:** the CAC 2026 pro demos (cs2povarchive) are Apache 2.0. The Valve demos (dkmgaming) say "other" without terms, and awpy-fixtures has no licence. So nothing made from those two may ship: that concerns the marks "thrown in real rounds" and `page/weights-smoke.json`, `-flash` and `-fire`. Those three files are kept out of the repository: `learn.py KIND MAP...` makes them, and `pick.py` needs them. The app contains neither; besides the finder's lists it only uses the player's own matches and their own copy of CS2.
- KEDevO/CounterQuant-CS2-Demos can't be reached (HTTP 401, not listed): not used.
