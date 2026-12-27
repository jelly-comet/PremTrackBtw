# The exam on sealed matches

Written on 27 December 2026, before any sealed match was downloaded.

## What is tested
The app's own code at one commit, on the 57 Valve matches `seal.py` keeps back. Eight numbers, each as the app adds it up:

| Key | Number | Should go with a higher rating |
| --- | --- | --- |
| `fast` | first rifle shots after a run fired over 34% of the gun's top speed | down |
| `prompt` | those fired within 100 ms after the stop, still slow enough | up |
| `wait` | milliseconds from stop to shot, for shots after a stop | down |
| `late` | stops with the opposite key more than 2 ms after the release | down |
| `low` | flicks whose main movement ends over 1° below the head | down |
| `miss` | degrees from the head at the shot after a flick, 3 at most | down |
| `uneven` | degrees each spray bullet lands above or below the last | down |
| `climb` | the same with its sign: up is positive | down |

## Who counts
- Players with a Premier rating whose view the mouse explains (`Hand::mouse` isn't false), and who are in no development match.
- Player-matches count by their events.

## Passing
A number is shown in the app only if both hold:
1. **It differs with rating:** the slope per 5,000 points goes the way the table says, with its 95% range clear of zero. The range comes from drawing whole matches again, 4,000 times.
2. **It is steady:** the correlation between random halves of a player's events in a match, carried to 10 matches with Spearman-Brown, is at least 0.7. This is a projection: too few players appear in many matches to measure it.

Nothing about a number may change after its exam. One that fails is dropped, or changed and tested on matches nobody has opened.

## Openings
| Date | Commit | Matches | Result |
| --- | --- | --- | --- |
| 27 December 2026, 14:20 UTC | 95a2a17 | 57 of 57, 447 rated player-matches | All eight pass, table below. Run once by an examiner who built none of it. |

| Number | Players | Events | Mean | Half a match | Ten matches | Per 5,000 points | 95% range | |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `fast` | 358 | 5451 | 0.424 | 0.56 | 0.95 | -0.0409 | -0.0587 to -0.0206 | passes |
| `prompt` | 358 | 5451 | 0.273 | 0.41 | 0.92 | +0.0526 | +0.0415 to +0.0648 | passes |
| `wait` | 327 | 3410 | 151.443 | 0.25 | 0.82 | -12.9621 | -17.1021 to -9.5711 | passes |
| `late` | 326 | 3627 | 0.273 | 0.73 | 0.97 | -0.0477 | -0.0750 to -0.0209 | passes |
| `low` | 388 | 7646 | 0.340 | 0.40 | 0.93 | -0.0441 | -0.0610 to -0.0259 | passes |
| `miss` | 388 | 7646 | 1.585 | 0.48 | 0.94 | -0.0813 | -0.1238 to -0.0356 | passes |
| `uneven` | 350 | 2837 | 0.578 | 0.38 | 0.90 | -0.0558 | -0.0695 to -0.0421 | passes |
| `climb` | 350 | 2837 | 0.102 | 0.26 | 0.84 | -0.0208 | -0.0356 to -0.0047 | passes |

"Players" counts player-matches. `climb` passes most narrowly, and nothing here corrects for testing eight numbers at once. The slopes compare players with each other: they don't show that training a habit raises a rating.
