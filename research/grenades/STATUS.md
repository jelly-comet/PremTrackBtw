# Where this stands

28 December 2026, 16:30, **paused by the owner**. The finish line and its rules are in `EXAM.md`, the flight's rules in `PHYSICS.md`, a sceptic's review in `SCEPTIC.md`; what may be opened is in `seal.py`. Branch `grenade-finder`; nothing is pushed.

## The finish line
| Goal | State |
| --- | --- |
| 95% of real smokes land within 20 units, each map | **Met**, sealed: 98.8% (Ancient) to 99.4%. Opened once, commit 0c96e13 |
| Flashes and fires, apart | Sealed: flashes 99.6% or more, fires 99.3% or more on every map |
| The search finds 90% of hidden pro throws | Not opened yet: needs the lists of all maps. Development demos of Mirage: 213 of 217 repeated smokes in the full list |
| Blocked views checked by rays and real rounds | Rays: 96.7% of lines agree with real smokes, sealed (best ball 96.2%). Real rounds: **not met as written** (`EXAM.md`) |
| 45 of 50 land in the game | The owner's turn. Ten first throws are on the page |

## What there is
- **Shapes** (`crates/throws`): the full collision data of all seven maps from the installed CS2, read only, never written to disk.
- **Flight and release** (`flight.rs`, `release.rs`, `world.rs`, `replay.rs`): from the thrower's place, speed and aim, with players, fires, doors and glass.
- **Search** (`search.rs`, `spots.rs`, `examples/find.rs`): ten ways of throwing from every standing place, all kinds at once, about half an hour a map on 22 threads.
- **Smoke shape** (`smoke.rs`), views it closes (`examples/covers.rs`), line of sight (`examples/sight.rs`).
- **App** (merged from `grenade-app`): `ANALYSIS_VERSION` 23, a Smokes section on the match page and in `prem-track-btw deaths`. Aim tips say "if this smoke was meant for": demos don't show what a player meant.
- **Page:** a private artifact, "Grenade finder" (https://claude.ai/artifact/CY4y4AJ9iEt6SyZVnoo3dP). The owner's marks are in its database, collection `tests`.

## Making the page
In `page/`: `learn.py KIND MAP...` (what players tend to throw, from development demos), `pick.py MAP KIND OUTDIR`, `floor.py OUTDIR MAP...`, `meta.py OUTDIR`, `check.py`. The sealed rates are in `exam.json`. `pick.py` also writes the list without the throws seen in demos, for the exam.

## Known limits
- **The shown list is not the full list.** The full one has tens of millions of throws a map. The page's 20 a landing place hold 45 of Mirage's 217 repeated smokes; the others are added from development demos and marked. Where the search has none, or only one that needs too exact an aim, the players' own place and aim is added if it lands there as a recipe (`examples/recipe.rs`), among them the most thrown smoke of all (63 rounds). Of Mirage's flashes 27 repeated ones stay out, all thrown on the run. From the recorded movement their throws land within 20 units, so the flight is right, but no recipe says how those players moved: 11 had a slower or shorter run-up, 8 ran sideways or diagonally, 3 a little off their aim, 4 straight at full speed, and 1 was a running jump throw with the right button. Jump throws with the right or both buttons are only added from players: the search doesn't try them (`search::MORE`).
- **Running throws** keep their promise less often: 88% within 40 units against 97% from a standstill. They come later in the list.
- **Standing places 28 to 32 units apart are too coarse for some throws.** Mirage's standing smoke from (1148, -1184) to (-451, -1607) (11 rounds in the development demos) only works from a 16 unit stretch of a wall, x 1140 to 1156. The search tried 1136 and 1168, where next to no aim gets there. From 1148 the aims it tries would have hit (`examples/aims.rs`). Closer places along walls would find it, for a longer search.
- **Inferno's current version** is in one sealed match only: its rate rests on older ones.
- **Cache** has no pro demos: no discovery result there.

## Paused
The search stops by itself once Inferno is saved. `found/v2` then holds Nuke, Ancient, Anubis, Dust2 and Inferno; a map's files appear there only once they are whole. Cache and Mirage are left, 30 to 54 minutes each on 22 threads:

    ~/.cache/prem-track-grenades/bin/find-all.sh cache mirage

Until Mirage has run again, its lists are those in `found/v1`, without the flashes that go off more than 200 units above the ground. The page's files as they were are in `~/.cache/prem-track-grenades/paused-2026-12-28/page`; use that folder as OUTDIR.

## Next
Only when the owner says to go on.

0. The search of Cache and Mirage. 1. All lists: `page/build.sh OUTDIR MAP...`, then `whole.py MAP KIND`. 2. The sealed discovery exam with the full lists and `shown/`, opened once by an agent that builds nothing, with its frozen script in `exam/`. 3. Leave out maps below target. 4. The owner's 50 throws.

## Things to know
- **Data** is in `~/.cache/prem-track-grenades/`: `dumps1/` throws of the development demos, `exam/` (examiner only), `csgo` (link to the game's folder), `bin/`, `found/`, `dev-list.tsv` (private).
- **Map versions** (from the checksums in awpy-data's releases since July 2026): Dust2, Nuke, Anubis unchanged. Ancient and Mirage changed on 23 September, Mirage, Inferno and Cache on 17 December, Inferno also on 24 November, Cache also on 4 August, 10 and 23 September.
- **Licences:** the CAC 2026 pro demos (cs2povarchive) are Apache 2.0. The Valve demos (dkmgaming) say "other" without terms, and awpy-fixtures has no licence. So nothing made from those two may ship: that concerns the marks "thrown in real rounds" and `page/weights-*.json`. The app contains neither; it only uses the player's own matches and their own copy of CS2.
- KEDevO/CounterQuant-CS2-Demos can't be reached (HTTP 401, not listed): not used.
