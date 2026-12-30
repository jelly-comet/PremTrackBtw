# Where this stands

30 December 2026. The goal: `crates/film` turns a match into a one-minute vertical film in 3D, with a coach's voice: the player's best round and their most costly mistake. On the player's own computer, without the game, nothing uploaded.

## Targets
| What | Target | State |
| --- | --- | --- |
| Player positions against the demo | within 1 unit at every recorded tick shown | not measured |
| Frames with the camera inside a wall | 0 | not measured |
| Spoken facts the match contradicts | 0 in 200 films | not measured |
| Time for one film | under 5 minutes on 4 cores, no gaming card | not measured |
| Cost, uploads | $0, none | by design |
| Real viewers | 20 players, 60% prefer it to a kill clip, 70% agree with the mistake | needs the owner |

## Rules
- `seal.py` says which demos may be opened: `dev` for builders, `sealed` for the examiner only. A Cache match among the `dev` ones is the grenade finder's exam: drop it unread once the header names the map.
- Never commit demos, player names, account IDs, Valve's map files, voices or films.
- Data is outside the repository, in `~/film` (`demos/`, `maps/`, `voice/`, `out/`).
