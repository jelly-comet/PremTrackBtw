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
