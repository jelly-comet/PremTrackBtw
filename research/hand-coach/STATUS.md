# Where this stands

27 December 2026. The goal: show a player what their hand does, next to players 5,000 Premier points higher, each number linked to its moment in the replay.

## Done
- **Reader** (`crates/analysis/src/inputs.rs`): equals demoparser2 0.42.2 (with `demoparser2.patch`) on 13 matches and about 670 million values. A demo without input data reads as no commands.
- **Hand** (`crates/analysis/src/hand/`): key timing, flicks, sprays, and how the mouse turns the view, with the in-game sensitivity. In `PlayerMetrics::hand` as sums, in `MatchReport::hands` moment by moment, and in the store's `matches.hands`. Analysis version 20.
- **In the app without further work:** seven `hand_*` metrics in `trends.rs`, so they show on the Aim page, in Compare and in focus areas.
- **Speed:** 0.8 s more on the 438 MB FACEIT match on 4 cores (2.8 to 3.6 s, without map data). With map data it isn't measured.

## Not done
1. **The exam** (`EXAM.md`). No sealed match has been downloaded or opened. Rehearse `hand_exam` and `exam.py` on development matches first, commit, then have someone who builds nothing run it once. Drop what fails from `trends.rs` and `skills.rs`.
2. **ESEA**, the source kept for the very end: `esea-de_dust2-2c5bdd12` in awpy-fixtures. Compare the reader on it, and read one full report.
3. **A page in the app** for the hand: the habit to train, the numbers next to players 5,000 points higher (`baseline.py`, which doesn't know sprays yet), and each moment opening in the replay. "No input data" where there is none.
4. **Gear:** compare the sensitivity a match shows with the saved mouse setting (`crates/store/src/gear.rs`), within 0.005.
5. **An owner's matches in a row:** the only real test of whether numbers stay the same from match to match. Nearly every development player is in one match.
6. **Real use:** whether a named habit improves over the next 20 matches more than one that isn't shown.
7. README, and tests of the whole analysis on a real demo.

## Targets missed or out of reach
- The trigger is within 4 ms of the player's own frames in 77.5% of shots: frames are often further apart than that. Keys are at 98.7%, stops at 98.2%.
- Turn rebuilt from mouse counts within 2% on 95% of ticks: the demo has only the last frame's counts per tick. The view itself turns in whole counts, which gives the sensitivity and the real count. Where the last frame shows, 89.8% are within 2%, and 99.4% within 2% or one unit.
- Ten-match steadiness is a projection from halves of single matches.

## Making the data again
Development matches are the lines `seal.py` prints as `dev` for Hugging Face's listing of `dkmgaming/cs2-demos`. `hand_dump` and `pack.py` turn each into an `.npz`; `keys.py extract`, `flicks.py extract` and `sprays.py extract` make the caches. The scripts have their folders at the top. The dataset names no terms, so ship totals only.
