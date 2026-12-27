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
- **The exam** (`EXAM.md`): run once by someone who built none of it, on 57 sealed matches at 95a2a17. All eight numbers pass, so none is dropped. `climb` passed most narrowly.
- **The page** (`crates/desktop/src/pages/hand.rs`): the habit to train, the numbers next to players 5,000 points higher, and each moment opening in the replay. "No input data" where there is none. It warns where the sensitivity a match shows isn't the saved mouse setting (over 0.005 off). The numbers and the habit are in `crates/analysis/src/hand/coach.rs`.
- **ESEA** (`esea-de_dust2-2c5bdd12` in awpy-fixtures, opened last): the reader equals demoparser2 on all 80,454,720 values. The full report has the published result and all 11 published player values. All ten players' turns fit their mouse, at settings of two or three digits, none of the moments is from the knife round, and the coach who sits in the match without playing gets no numbers.

## Not done
1. **Real use:** whether a named habit improves over the next 20 matches more than one that isn't shown.
2. The app's own README, and tests of the whole analysis on a real demo.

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
