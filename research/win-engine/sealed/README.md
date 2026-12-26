# Sealed matches

Nobody opens, trains on, tunes on or looks inside these matches. One thread holds them, runs frozen engines on them and reports only the results table. The matches are public, so this is a rule, not a lock.

| Set | What is sealed | Matches |
| --- | --- | --- |
| Pro CS:GO | PGL Major Stockholm 2021, all of it in ESTA | 70 maps |
| Pro CS2 | IEM Cologne Major 2026, all stages | 219 demos from 106 matches |
| CS2 Premier | 120 of the 286 Valve demos in `dkmgaming/cs2-demos`, picked by hash of the match number | 120 |

`sealed.json` has the exact list. It was chosen on 26 December 2026 from event and file names only, before any CS2 demo there was opened (`seal.py` shows how).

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

## Free to use
- ESTA without Stockholm: 1,488 maps. The trial's four test events have been opened, so they are development data.
- CS2: CAC 2026 in `cs2povarchive/cs2-demos` (64 demos), the unsealed part of `skkwowee/chimera-cs2` (480), `aldigobbler/cs2demos` (177), and 166 Valve demos in `dkmgaming/cs2-demos`. Check the licences before shipping weights trained on them.
