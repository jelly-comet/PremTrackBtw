# Sealed matches

Nobody opens, trains on, tunes on or looks inside these matches. One thread holds them, runs frozen engines on them and reports only the results table. The matches are public, so this is a rule, not a lock.

| Set | What is sealed | Matches |
| --- | --- | --- |
| Pro CS:GO | PGL Major Stockholm 2021, all of it in ESTA | 70 maps |
| Pro CS2 | IEM Cologne Major 2026, all stages | 219 demos from 106 matches |
| CS2 Premier | 120 of the 286 Valve demos in `dkmgaming/cs2-demos`, picked by hash of the match number | 120 |
| CS2, ordinary players | About a quarter of `CS2CD/CS2CD.Counter-Strike_2_Cheat_Detection`, by hash of folder and number | 121 without a cheater, 75 with |

`sealed.json` has the exact list, except the CS2CD matches, which `sealed.py` works out from the path. It was chosen on 26 December 2026 from event and file names only, before any CS2 demo there was opened (`seal.py` shows how).

**The seal follows the match, not the file.** The Cologne Major is also in other collections on Hugging Face, so it is off limits there too:
- `skkwowee/chimera-cs2`: 87 demos. Some carry the HLTV match number. Others give only the two teams, and every pair that met in Cologne is off limits, because it may be the same match.
- `PriceWang/cs2dem`: the folder `iem-cologne-major-2026`.
- `ArnieRamesh/CounterStrike-Dataset`: any match whose `hltv_url` is a Cologne Major match.

## Before you open a file
```python
from sealed import is_sealed          # sealed.py, no dependencies
is_sealed(path_or_url, event=competition_name, hltv=match_number)   # the last two are optional
```
or `python sealed.py < paths.txt > allowed.txt`. Pass the event or HLTV number whenever the source has one: a renamed file cannot be recognised by its path.

## Rules
- A frozen engine is a commit. It is scored once per milestone, and every opening goes into `openings.md`, whatever the result.
- The table is published whole, failures included. No per-match results, rounds, or examples leave this thread.
- What an engine scored here must not be used to tune it. Use the development events for that.

## Scoring
```
python score.py FILES.txt "ENGINE COMMAND"     # prints the table; needs numpy and orjson
python check.py DEVELOPMENT_FILES.txt          # checks the scoring itself
```
- The engine command reads one snapshot per line (`ENGINE.md` on the engine's branch) and writes `{"full": p, "no_positions": p}` per line, the T side's chance.
- It gets the moments of all matches shuffled, one at a time and without outcomes, so it cannot use what happens later.
- The script works out the outcome and the app's formula itself. Moments are every 2 s, as in the trial. Ranges are 95%, resampling whole series 2,000 times.
- Sealed files are refused unless `--open REASON --set NAME --commit COMMIT` is given, and that adds the row to `openings.md` first.
- **Tried on development matches only:** on the trial's 174 held-out matches it finds the same 203,570 moments and the same score for the app's formula (0.5153; 5v5 0.6910).
- It reads ESTA's CS:GO files, and CS2 demos turned into `.npz` by `research/win-engine/data/cs2.py` (on the match data branch for now). A converted match is checked against the seal by the source written inside it.
- CS2 rounds with a bot, or without five players on each side at the start, are left out. This was fixed before any sealed match was scored.
- **CS2, tried on 15 development demos:** the formula scores 0.5173 on 8 pro maps and 0.4932 on 7 Valve matches. That is too few to conclude anything, but it shows the path works.

## What the sealed CS2 matches came to
Converted with `cs2.py` and `cs2cd.py` at ea74f8b, before any engine was scored on them.

| Set | Sealed | Used | Left out |
| --- | --- | --- | --- |
| Pro | 219 | 213 | 5 recordings without a finished round, 1 stored twice |
| Valve | 120 | 113 | 7 that two demo readers read differently |
| CS2CD, no cheater | 121 | 105 | 16 on hostage maps |

None of them shares kills with any of the 1,005 CS2 training files, compared by the exact places of killer and victim.

## Free to use
- ESTA without Stockholm: 1,488 maps. The trial's four test events have been opened, so they are development data.
- CS2: CAC 2026 in `cs2povarchive/cs2-demos` (64 demos), the unsealed part of `skkwowee/chimera-cs2` (480), `aldigobbler/cs2demos` (177), 166 Valve demos in `dkmgaming/cs2-demos`, and the rest of CS2CD. Check the licences before shipping weights trained on them.
