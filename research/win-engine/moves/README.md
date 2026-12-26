# Does the kind of move the engine suggests go with more round wins?

**Verdict: the test fails, so the moves stay out of the app.** On 519 pro CS:GO maps the test had never seen, players who made the suggested move won 4.0 points more rounds than matched players who did not (95% range 2.8 to 5.1). But the teams that made it had already won the round *before* 2.1 points more often (0.8 to 3.3), so part of the link is better teams, not better moves. Judged by the first 3 seconds only, before the fight can open the way, 0.9 points are left (0.1 to 1.7).

The pass mark was written down before any result: [METHOD.md](METHOD.md), with a log of every change since.

## Result on the check events, opened once
12-second moves, the strongest tenth of the advice, 146,265 decisions in 10,926 rounds, 278 series.

| Rule | Result, points (95% range) | |
| --- | --- | --- |
| 1. Followers minus others: at least 3, range above zero | +4.0 (+2.8 to +5.1) | pass |
| 2. Better than always suggesting the popular move | +4.7 (+3.2 to +6.1) | pass |
| 3. Random advice shows nothing | +0.1 (-0.8 to +1.0) | pass |
| 4. The round before shows nothing | +2.1 (+0.8 to +3.3) | **fail** |
| 5. Every death counted as a follower: still above zero | -12.6 (-13.6 to -11.7) | **fail** |
| 5b. Followers judged by their first 3 s, later deaths included | +0.9 (+0.1 to +1.7) | pass |

- Rule 5 was badly made: players who die lose so many rounds that no honest tool could pass it. 5b was written as its fair form before these events were opened. The test fails with either.
- Within the same team, side and half, +3.2 is left (+2.1 to +4.1).
- 95% of the advice is "go towards a bomb site", almost all of it to T. For CT there is no measurable link (+0.8, -6.7 to +7.9).

## What was tried on the 969 tuning maps (top tenth of advice)
| Moves of | Straight-line distances | Walking distances and sight lines added |
| --- | --- | --- |
| 4 s | +0.3 (-0.5 to +1.0) | |
| 8 s | +2.4 (+1.6 to +3.2) | +3.1 (+2.2 to +4.0) |
| 12 s | +2.4 (+1.5 to +3.3) | +3.8 (+2.9 to +4.8) |

- Learning the value of moves directly (way B in the method) found nothing at any length.
- `team.py` and the first-3-seconds check of version 1 (`early.py`) were made before the walking distances went in.
- The link grows with the length of the move. That fits a real effect, and also fits winning fights first and walking in afterwards. The first 3 seconds say it is largely the second.
- Whole teams (`team.py`): T sides whose shape improved most over 8 s won 2.0 points more than those whose shape improved least (1.6 to 2.4), where the trial could not tell. CT: 0.5 (0.1 to 1.0). Of each point the engine promised, 0.30 arrived for T and 0.07 for CT.

## Result on the sealed matches, run once by the thread that holds them
70 maps of PGL Major Stockholm 2021, 1,516 rounds, 40 series: **fail** as well. The full table is on branch `claude/project-thread-y5htcx`, `research/win-engine/sealed/results/better-move-stockholm-2021.txt`.

| Rule | Result | |
| --- | --- | --- |
| 1 | +4.0 (+0.8 to +7.1) | pass |
| 2 | +2.4 (-1.7 to +6.9) | **fail** |
| 3 | +0.7 (-1.5 to +2.9) | pass |
| 4 | +0.3 (-3.4 to +4.3) | pass, with a range too wide to say much |
| 5 | -14.0 (-16.7 to -11.3) | **fail** |
| 5b | +0.5 (-1.6 to +2.6) | **fail** |

## Extra: advice from the win-chance engine itself (`1-csgo`)
This engine sees all ten players, so its advice uses enemies the player could not see. It can't be shown as "what you should have done", and it was not part of the pass mark. On its 340 development maps, 12 s moves, top tenth of its advice: +5.5 (+4.1 to +6.9), the round before +0.3 (-1.2 to +1.7), first 3 s only +1.9 (+0.9 to +3.0). Rules 2 and 3 were not measured for it. So there is more to find when hidden enemies are known, which is where a next attempt should look: better guesses of where enemies could be. It needs sealed matches not used here.

## Can the test be trusted?
- With outcomes drawn from the forecast alone, the range held the truth in 96% of 200 trials; with 3 points planted, in 93%, and it found 2.99 on average.
- Two faults were found and fixed before the check events were opened: smokes listed before they were thrown, and a clock that starts over at the plant, which had hidden part of the link. Both are in the log.

## Limits
- Real rounds compared, not an experiment. What a player heard or was told is not in the data.
- Pro CS:GO. Nothing here says anything about CS2 or about ranked players.
- The sealed set has only 70 maps, so its ranges are about three times as wide.

## Run it again
```
python extract.py LIST RAW_DIR NPZ_DIR 4                 # LIST: ESTA paths such as lan/<id>.json.xz; sealed matches are refused
python build.py NPZ_DIR - 4 PLACES.pkl --fit             # map places, from tuning events
python tables.py PLACES.pkl MAPS_DIR GEO_DIR DATA_CODE_DIR
export MOVE_SECONDS=12
python build.py NPZ_DIR ROWS.npz 4 PLACES.pkl
python tune.py ROWS.npz PLACES.pkl OUT_DIR               # log/tune_*.txt
python freeze.py ROWS.npz PLACES.pkl frozen A 0.0305
python check.py ROWS.npz PLACES.pkl frozen               # log/check_v2.txt
python newengine.py ROWS.npz PLACES.pkl NPZ_DIR FLAT_DIR CHANCES frozen   # log/newengine_12s.txt
python team.py ROWS.npz PLACES.pkl OUT_DIR               # log/team.txt
python run_test.py RAW_DIR OUT.txt                       # the frozen test on a folder of raw matches
```
Data and the models in `frozen/`: from ESTA (github.com/pnxenopoulos/esta), CC BY-SA 4.0.
