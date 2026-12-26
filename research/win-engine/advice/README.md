# Better-move advice from what a player could have known: second try

**Verdict: it fails its own check by one rule out of five, narrowly, so moves stay out of the app and the sealed matches were not opened.** On 171 CS2 maps never used for moves, players who ended up where the advice pointed won 4.9 points more rounds than matched players who did not (95% range 2.4 to 7.5). But judged only by who *set off* that way, before anyone died, 1.6 points are left and the range touches zero (-0.2 to 3.4).

The method and pass mark were written before any result: [METHOD.md](METHOD.md), with a log of every change since.

## Result on the check matches, opened once
CAC 2026 and ordinary CS2 matches; moves of 8 s; the strongest tenth of the advice; 18,670 decisions in 2,879 rounds, 137 series. Full table: `log/check.txt`.

| Rule | Points (95% range) | |
| --- | --- | --- |
| 1. Reached the suggested place: at least 3, range above zero | +4.9 (+2.4 to +7.5) | pass |
| 2. Better than always suggesting the popular move | +6.3 (+3.0 to +9.6) | pass |
| 3. Random advice shows nothing | -1.5 (-3.7 to +0.7) | pass |
| 4. The round before shows nothing | -1.0 (-3.4 to +1.5) | pass |
| 5. Set off that way in the first 3 s, before anyone died: range above zero | +1.6 (-0.2 to +3.4) | **fail** |

- Rule 4, which sank the first try, holds here: the followers' teams were not already winning more.
- Rule 5 is the one that rules out "they won the fight first and walked in afterwards". So that explanation is still open for part of the 4.9 points.
- The check was too small for rule 5. The effect on the tuning matches was +1.4, and 171 maps can only tell about 1.8 points from zero.
- Pros and ordinary players look alike (set off +1.5 and +1.7), each with a range across zero.
- 93% of the advice is "go towards a bomb site", as in the first try.

## Tuning, 598 maps, mostly CS:GO
The chosen version: set off +1.4 (+0.6 to +2.2), reached +2.7 (+1.6 to +3.8), the round before +1.0 (-0.1 to +2.0). On its 97 CS2 maps alone, setting off showed nothing (-0.1, -2.4 to +2.2). All 12 versions are in `log/tune.txt`.

**What knowing the enemies would add:** the engine that sees all ten players gets +2.3 for setting off and +3.9 for reaching the place on the same matches. The guess of enemy positions recovers more than half of that.

## How well unseen enemies are guessed
Which of the map's 24 regions an unseen enemy is in, 104,213 cases on tuning matches. Lower log loss is better.

| | Log loss | First pick right |
| --- | --- | --- |
| Side and time only | 2.570 | 17% |
| Each enemy followed alone: last sight, usual walks, places watched | 2.447 | 20% |
| All placed together, with everything the team knows | 2.303 | 24% |

For enemies seen in the last 20 s it is right in 55%. Most unseen enemies (90%) had not been seen at all that round. Sounds and voice are not in the data.

## Can the test be trusted?
- With rounds drawn from the forecast, the range held the truth in 93% of 200 trials; with 3 points planted, in 94%, and it found 3.00 on average.
- A leak was found and fixed during tuning, before the check: later rounds of the same map gave this round's result away. It is in the log.
- It compares real rounds; it is not an experiment. What a player heard or was told may explain both the move and the win.

## Run it again
```
python prep.py DATA_DIR ROWS --split                    # DATA_DIR: csgo/ and cs2/ in the match data format
cargo build --release                                   # target/release/win-engine-advice, called advice below
advice learn ROWS LEARN.txt tables.bin                  # LEARN.txt: files with split 0 in ROWS/index.json
advice belief ROWS SOME.txt tables.bin                  # how good the guesses are
advice guesses ROWS PART.txt tables.bin 0.25 g.f32      # then: python guess.py g.f32 g_test.f32 guess.bin
advice compare ROWS SOME.txt tables.bin                 # the faster engine call against the engine itself
advice advise ROWS TUNE.txt tables.bin guess.bin OUT 8
python tune.py ROWS OUT 8                               # add `real` for the engine that sees everyone
python run_test.py - WORK OUT.txt check DATA_DIR        # the frozen test
```
`frozen/` holds the choice and the guessing model. The tables (14 MB) are in the project's shared folder, `win-engine-data/advice/tables.bin`, checked by hash. Both are learned from ESTA (github.com/pnxenopoulos/esta, CC BY-SA 4.0) and the CS2 collections named in `../ENGINE.md`.
