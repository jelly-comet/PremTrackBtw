# Build an engine that finds the move that would have won you the round

## Goal
Like Stockfish for chess, but for Counter-Strike 2. It gives a win chance for every second of a round, marks the moment you threw it away, and shows the better move on the map, judged only on what you could have known. It is for players of PremTrackBtw, a free MIT desktop app that reads CS2 match files ("demos"), and it must run on their own computer. Today they see numbers; they would see which choice cost them the round. If 1 in 100 players used it, a paid coach built on it is guessed at $400k a year.

## How it is measured
On real matches; made-up rounds only find bugs. Log loss: lower is better. Ranges are 95%, resampling whole series. Baseline: the app's formula. Targets are proposals.

| Check | Today | Target |
|---|---|---|
| Win chance, 174 unseen pro CS:GO matches | app 0.515, trial engine 0.4495 | on the sealed events, at least 0.065 better than the app |
| Gain from positions alone, same matches | 0.0064 (0.0042 to 0.0084) | at least 0.010, range above zero |
| Win chance in CS2 | app 0.459 (7 demos, 137 rounds) | better on 100+ unseen matches, range above zero |
| 5v5, bomb not down: telling wins from losses (AUC, 0.5 = guessing) | app 0.500, trial 0.721 | 0.75 |
| Calibration error | app 0.030, trial 0.015 | under 0.015, also in CS2 |
| Better move: players who made it, against matched players who did not, wins beyond the engine's forecast | not shown | 3 points or more, range above zero |
| "The moment you lost it": blind choice by experienced players, engine or app, 50 rounds | none | engine preferred in 70% |

If the better-move row fails, ship the win-chance bar and the lost moment, and leave the moves out.

## Sealed tests
- Split by event, never by frame or round: neighbouring frames leak the answer.
- Seal PGL Major Stockholm 2021 and train from scratch without it: the trial trained on it. The trial's test events (IEM Fall Europe 2021, BLAST Premier Fall 2021, IEM Katowice 2022, DreamHack Masters Spring 2021) have been opened, so use them for development.
- For CS2, set aside whole events and whole Premier matches before anyone looks at them. The seven public demos below are already used.
- One checking agent holds the sealed files, runs frozen engines and returns only the table. It opens them once per milestone and logs it. The pro data is public, so this is a rule, not a lock.

## What exists
- `crates/analysis/src/impact.rs:81`: a formula on players alive and bomb down, fitted to 8,240 states from 50 matches near 15,000 rating. It was built to value kills. It feeds 30% of the match rating (`crates/analysis/src/rating.rs:41`) and the coach's "win chance" (`crates/cli/src/review.rs:271`). At round start it always says 49% for T; in the 7 demos, T won 12% when much poorer (25 rounds) and 82% when much richer (22).
- `crates/analysis/src/engagements.rs:346`: who can see whom, by ray casts on map meshes. The trial used neither these nor walking distances: the first thing to add.
- `crates/analysis/src/replay.rs:16`: players every 2 ticks; `crates/desktop/src/pages/replay.rs:665` draws the 2D replay.
- **Data:** ESTA, https://github.com/pnxenopoulos/esta : 1,558 pro CS:GO matches, 41,782 rounds, 2 snapshots a second, CC BY-SA 4.0 (credit, share alike; check what that means for published weights). CS2 demos: https://github.com/pnxenopoulos/awpy-fixtures/releases (six) and `src/parser/test_demo.dem` in github.com/LaihoE/demoparser. Meshes: `geometry.zip`, https://github.com/pnxenopoulos/awpy-data/releases .
- **Trial, 25 Dec 2026:** boosted trees, 514 training matches. Health, gear and clock took log loss from 0.515 to 0.456; positions to 0.4495. With 91 training matches positions gained nothing measurable, so data size matters. A small neural network did worse alone (0.461).
- **Do positions matter?** In 5v5, T teams in the third of shapes the engine liked most won 49.2%, against 42.5% in the third it liked least. Within the same team, side and half, and beyond the no-positions forecast, the gap was 9.3 points (5.9 to 13.0). For CT it was 3.4 (0.0 to 6.8), unclear. Teams whose shape improved over 10 s did not win significantly more (T 1.8 points, -0.5 to 4.1). This is association, not proof that moving there wins.
- **Rivals:** Leetify scores events by win chance. No product found names the better choice; a few searches are not proof. DemoTracer is AGPL: copy none of its code into this MIT project.

## The hardest part
"Winners stand here" is not "standing here wins". The engine also sees all ten players; you did not, so advice must average over where enemies could have been, given what you saw and heard. And pro CS:GO is not CS2 at 15,000 rating.

## Needed from the developer
- Allow huggingface.co in the session's network settings, for CS2 demos in volume (check licences). Without it, only the CS:GO engine can be proven.
- Own Premier demos, kept private, as the test at the players' level. Without them, say it is untested there.
- A few experienced players for the blind test.

## Finish line
The sealed table, run once on a frozen engine by an agent that did not build it, failures included. As soon as the win-chance bar works, publish a page where anyone can play a pro round with it, players shown as T1 to CT5. Then CS2, hidden information and moves. Keep going with many subagents.
