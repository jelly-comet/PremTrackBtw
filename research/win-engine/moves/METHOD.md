# Better-move test: method and pass mark

Written on 26 Dec 2026, before any result of this test was seen. What was already known: the trial's three results (`../trial/README.md`). Changes after this point go in the log at the bottom, with the reason and what had been seen.

## Question
When a player makes the kind of move the engine suggests, does their team win more rounds than when a player in the same situation does not?

This is a comparison of real rounds, not an experiment. A pass means "goes with more wins after everything we can see is made equal". It never means "proven to cause wins", and the app's wording has to say so.

## One decision
- One living player at one moment, taken every 6 s from 10 s after the freeze ends, bomb not down.
- **Place:** each map is cut into 40 places, learned from training matches only.
- **Move:** the place the player is in 4 s later. Staying is a move too. A player killed within the 4 s is given the place they were heading for (last position plus last speed for the time left), so dying on the way is not counted as staying.
- **Options:** places that at least 3% of training players on that map and side reached from the same start. Fewer than two options: no decision.

## What the engine may use
Only what the player could have known at that moment: own team (positions, health, gear, bomb), clock, players alive on each side, score, equipment value of the own team, smokes and fires, and for each enemy the last place a teammate saw them and how long ago. Never the real position, health or gear of an enemy nobody sees. Hidden enemies are averaged over, because the model learns from all rounds that looked the same to the player.

Two ways to suggest a move are allowed, and no more:
- **A, position value:** a win-chance model on the known inputs; each option is scored by putting the player there with 4 s off the clock.
- **B, move value:** a model of how much each option adds to the win chance beyond the forecast, learned from training rounds.

Advice is given only when the best option beats the player's average option by a margin, since a tool that always talks is no help. The choice of A or B and of the margin is made on the tuning events only. The margin must leave advice on at least 10% of decisions.

## Comparison
- **Followers** went to the suggested place. **Others** had the same advice and went elsewhere.
- **Forecast:** a model that sees everything at the start, hidden enemies included, plus the player's place and speed. We count wins beyond it.
- **Matching:** a second model gives the chance of following, from the same inputs. Followers count with weight 1 - chance, others with weight chance, so the two groups have the same mix of situations.
- **Result:** weighted wins beyond forecast, followers minus others, in points.
- **95% range:** 2,000 resamples of whole series.

All models are fitted on other events than the ones scored.

## Events
- Sealed, never opened here: PGL Major Stockholm 2021 and whatever the sealed scoring thread adds.
- Tuning: the trial's training events, each scored by models fitted on the other tuning events.
- Check: the trial's stop and test events (IEM Fall 2021 Europe, BLAST Premier Fall 2021, IEM Katowice 2022, DreamHack Masters Spring 2021, PGL Major Antwerp 2022, IEM Summer 2021, V4 Future Sports 2021, Funspark ULTI Europe 2020; 519 maps). Run once per frozen version, and every run is logged.
- Final: the sealed matches, run once by the thread that holds them.

## Pass mark
All of these, on the check events and again on the sealed matches:
1. Followers win at least **3 points** more, and the 95% range is above zero.
2. The engine's advice beats **the popular move** (always suggest the most common option), range of the difference above zero. Otherwise it only says "do what pros usually do".
3. **Random advice** (a random option in place of the engine's) shows nothing: range includes zero.
4. **The round before** shows nothing: followers did not already win the previous round more often beyond its forecast. If they did, we are measuring good teams, not good moves.
5. **Worst case for deaths:** counting every player killed in the 4 s as a follower, the result is still above zero.

Below 3 points with a range above zero is reported as "a real but small link" and still fails. Nothing is added to the pass mark or removed after seeing results.

## Checks of the test itself, before real outcomes are used
- Outcomes drawn from the forecast alone: the test must find nothing, about 95 times in 100.
- The same with 3 points added for followers: the test must find about 3.

## Also reported, but not deciding
T and CT; 5v5 against later; within the same team, side and half; windows with no death; by kind of move (stay, towards a site, towards a teammate, towards or away from the last seen enemy).

## Log
- 26 Dec, before any result: spelled out the names of the check events. The rule was already fixed; the trial had not named its four stop events.
- 26 Dec, after the first tuning run (`log/tune_4s_first.txt`), check events still unopened. Seen: neither A nor B shows any link at 4 s; the ranges are within about 0.7 points of zero (1 point for the top 10% of advice). The engine's own promised gain is about 1 point for the top 10%, so a 4 s move could not reach 3 points even if every promise held. Change: moves of 8 s and 12 s are tried as well, on the tuning events only, with everything else unchanged. The length is one more thing chosen by tuning; the pass mark stays.
- 26 Dec, before the 8 s and 12 s results: the choosing rule is the highest lower end of the 95% range of result 1, over both ways, all lengths and the four margins (advice on 50, 33, 20 or 10%). One version goes on, even if none looks good.
- 26 Dec, before any 8 s or 12 s result: ESTA frames can list a smoke before it is thrown, as the engine thread found, so my smoke count showed the future. Fixed at the source; all files are rebuilt, the 4 s run is repeated and the first 8 s and 12 s runs were stopped unread.
- 26 Dec, check events still unopened: ESTA's clock starts over when the bomb is planted, so moments and move ends were sometimes looked up wrongly in rounds with a plant. Fixed, and tuning is run again from the start. The runs made with the fault are kept in `log/` (4 s and 8 s: best result 1 was +0.5, range +0.2 to +0.9). The choosing rule is unchanged.
- Same time, extra added, not deciding: whole-team moves (`team.py`), the trial's 10 s test repeated on the tuning events.
- 26 Dec, after the repeated 4 s and 8 s runs, check events still unopened. The clock fault had dropped 10% of the moments, mostly just before a plant, where T won 81% of rounds. Dropping them hid part of the link: at 8 s the top 10% of way A's advice now shows +2.4 (+1.6 to +3.2) instead of +0.1.
- Same time, a flaw in rule 5, reported and not repaired: with a real 3-point effect planted, "every death counts as a follower" still pulls the result to +1.3, and with real outcomes to about -9, because players who die lose far more than any move is worth. No honest tool could pass it. The rule stays in the table as written, so by the letter no version can pass. Whether to drop it is Roman's call, not mine.
- 26 Dec, after the 12 s run (best +2.4, +1.5 to +3.3), check events still unopened. `early.py` added as an extra: when followers are judged by their first 3 s only, so that good news later in the move cannot count, +1.9 (+1.3 to +2.5) of the 8 s link remains, all of it on the T side.
- Same time, version 2: walking distances and sight lines from the match data thread go into every model (8 s and 12 s, same choosing rule across versions 1 and 2). This is the last change before the check.
- 26 Dec, after the version 2 run at 8 s (top 10%: +3.1, +2.2 to +4.0), check events still unopened: rule 5b is written down as a fair form of rule 5. A player follows if they got at least 180 units closer to the suggested place in the first 3 s, whatever happened to them later, death included; the range must be above zero. Both verdicts are printed, with rule 5 as first written and with 5b in its place. Roman decides which counts.
- 26 Dec, all tuning done. By the choosing rule, the version that goes on is version 2, way A, moves of 12 s, advice on the top 10% (margin 0.0305): +3.8 (+2.9 to +4.8) on the tuning events. Its known weak spot there: rule 4 fails (+1.1, +0.2 to +2.0), so part of the link is better teams.
- 26 Dec, **check events opened once** with the version frozen in c8074ec (`log/check_v2.txt`): **fail**. Result 1 is +4.0 (+2.8 to +5.1), but rule 4 fails: the teams that followed had already won the round before by 2.1 points more (+0.8 to +3.3). Judged by the first 3 s only, +0.9 (+0.1 to +1.7) is left. The pass mark needs the check events and the sealed matches, so a good sealed result cannot turn this into a pass; it is run to complete the final table.
- 26 Dec, **sealed matches run once** by the thread that holds them, same frozen version: **fail** (rules 2, 5 and 5b). They are now opened for this question. Nothing was changed afterwards.
- Same time, extra: advice from the win-chance engine, which sees all ten players (`newengine.py`, `log/newengine_12s.txt`). Not deciding.
