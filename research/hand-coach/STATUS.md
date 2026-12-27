# Where this stands

27 December 2026. The goal: show a player what their hand does, next to players 5,000 Premier points higher, each number linked to its moment in the replay.

## Done
- **Reader** (`crates/analysis/src/inputs.rs`): equals demoparser2 0.42.2 (with `demoparser2.patch`) on 13 matches and about 670 million values. A demo without input data reads as no commands.
- **Hand** (`crates/analysis/src/hand/`): key timing, flicks, sprays, and how the mouse turns the view, with the in-game sensitivity. In `PlayerMetrics::hand` as sums, in `MatchReport::hands` moment by moment, and in the store's `matches.hands`. Analysis version 20.
- **In the app without further work:** seven `hand_*` metrics in `trends.rs`, so they show on the Aim page, in Compare and in focus areas.
- **Speed:** 0.8 s more on the 438 MB FACEIT match on 4 cores (2.8 to 3.6 s, without map data). With map data it isn't measured.

- **Desktop app:** builds, and all tests pass.
- **Matches in a row:** one player's 50 Premier matches in the order played, in five blocks of ten. Real steadiness: the spread between players over that plus the spread between the blocks. `prompt` 0.98, `late` 0.97, `fast` 0.93, `low` 0.92, `miss` 0.92, `uneven` 0.91, `wait` 0.88, `climb` 0.87. Five blocks of one player leave wide ranges: the lowest ends are 0.44 (`climb`) to 0.86 (`prompt`), and only `prompt` and `late` stay over 0.7 throughout. From match to match, no number changes clearly more than chance.
- **Sensitivity:** equals the saved mouse setting in all 10 matches that have one, to a millionth. In the others it is always a plausible setting of two digits, and shows when it was changed.

## Not done
1. **The exam** (`EXAM.md`). Rehearsed on the 109 development matches on 27 December 2026: all eight numbers pass there, also on a third of the matches with the players of the others left out. That is where they were chosen, so it only shows that the tools work. Next: someone who builds nothing runs it once, by "Running the exam" below. Drop what fails from `trends.rs` and `skills.rs`.
2. **ESEA**, the source kept for the very end: `esea-de_dust2-2c5bdd12` in awpy-fixtures. Compare the reader on it, and read one full report.
3. **A page in the app** for the hand: the habit to train, the numbers next to players 5,000 points higher (`baseline.py`), and each moment opening in the replay. "No input data" where there is none.
4. **Gear:** compare the sensitivity a match shows with the saved mouse setting (`crates/store/src/gear.rs`), within 0.005.
5. **Real use:** whether a named habit improves over the next 20 matches more than one that isn't shown.
6. README, and tests of the whole analysis on a real demo.

## Targets missed or out of reach
- The trigger is within 4 ms of the player's own frames in 77.5% of shots: frames are often further apart than that. Keys are at 98.7%, stops at 98.2%.
- Turn rebuilt from mouse counts within 2% on 95% of ticks: the demo has only the last frame's counts per tick. The view itself turns in whole counts, which gives the sensitivity and the real count. Where the last frame shows, 89.8% are within 2%, and 99.4% within 2% or one unit.
- Ten-match steadiness in the exam is a projection from halves of single matches. Measured on one player only, see above.

## Running the exam
From a clean checkout of the commit it is about, with numpy, the listing of `dkmgaming/cs2-demos` at `REV` in `fetch.py`, and the events of the development matches (`events.sh`, same salt):

    cargo build --release -p cs2-analysis --example hand_exam
    python fetch.py listing.json SEALED sealed
    ./events.sh SEALED SEALED_EVENTS SALT_FILE
    python exam.py SEALED_EVENTS DEV_EVENTS

## Making the data again
`fetch.py ... dev` downloads the development matches; `events.sh` and `baseline.py` make what the app compares with. For the research scripts:
Development matches are the lines `seal.py` prints as `dev` for Hugging Face's listing of `dkmgaming/cs2-demos`. `hand_dump` and `pack.py` turn each into an `.npz`; `keys.py extract`, `flicks.py extract` and `sprays.py extract` make the caches. The scripts have their folders at the top. The dataset names no terms, so ship totals only.
