# Match data for the win engine

One `.npz` file per map played, the same for CS:GO and CS2, in the folders `csgo` and `cs2`. A moment is stored every half second, with all ten players, who has a clear line to whom, and walking distances. Read it with `load.py`, or with plain NumPy.

Raw facts and derived tables are in separate files with the same name, because an engine on a player's computer has to work out the second kind itself. Existing arrays will not change meaning without a new `format` number in `info`.

## Arrays
`F` moments, `R` rounds, `K` kills. Player slots 0-4 are T and 5-9 are CT. A player keeps their slot for the whole round, **not** across rounds: use `r_player` for that.

| Array | Shape | What it is |
| --- | --- | --- |
| `info` | text | JSON: `format`, `game` (`csgo`/`cs2`), `source`, `match`, `series`, `event`, `level` (`pro`/`ranked`), `map`, `date` (empty if unknown), `tick_rate`, `rating` (mean Premier rating, null if unknown) |
| `r_num`, `r_t_win`, `r_t_score`, `r_ct_score` | R | round number; 1 if T won; score before the round, -1 if the recording starts mid-way |
| `r_t_eq`, `r_ct_eq` | R | team equipment value when freeze time ended |
| `r_reason` | R | how it ended: 0 unknown, 1 T killed all, 2 CT killed all, 3 bomb exploded, 4 defused, 5 time ran out |
| `r_site` | R | site of the plant: 0 A, 1 B, -1 none |
| `r_live_tick`, `r_plant_tick`, `r_end_tick` | R | freeze end, plant (-1 if none), round decided |
| `r_player` | R x 10 | who is in each slot: index into `players` |
| `r_team` | R x 2 | T and CT team: index into `teams` |
| `players`, `teams` | list | hashed player ids; team names, empty for ranked matches |
| `f_round`, `f_tick` | F | row in the `r_` arrays; tick |
| `f_sec` | F | seconds since freeze time ended (does not restart at the plant) |
| `f_plant` | F | seconds since the plant, -1 if not planted |
| `f_bomb` | F x 3 | where the bomb is |
| `f_bomb_state` | F | 0 carried, 1 dropped, 2 planted |
| `p` | F x 10 x C | player state; `p_cols` names the C columns |
| `spot` | F x 5 x 5 | the game's own "spotted" mark: 1 T spotted by that CT, 2 CT spotted by that T |
| `s` | S x 6 | smokes: round, start tick, end tick, x, y, z |
| `fi` | N x 4 | fires burning: moment (index into F), x, y, z |
| `k` | K x 13 | kills; `k_cols` names the columns |

Slots of `r_player` with no Steam account are counted in `r_bots` (R).

`p_cols`: `hp armor helmet kit eq x y z yaw pitch vx vy primary active smoke flash he fire bomb blind scoped defusing planting duck`. A dead player is all zeros. `primary` is 0 none, 1 SMG/shotgun/machine gun, 2 rifle, 3 scout, 4 sniper. `active` is what is in hand: 0 knife or bomb, 1 grenade, 2 pistol, 3 primary. `z` is the feet. `yaw` is degrees counter-clockwise from +x; `pitch` is positive looking down.

## Derived files
In `geo/csgo` and `geo/cs2`, made by `derive.py`:

| Array | Shape | What it is |
| --- | --- | --- |
| `los` | F x 5 x 5 | clear lines, T player by CT player. Add up: 1 T has a line to CT, 2 CT has a line to T, 4 and 8 the same two ignoring smoke |
| `walk` | F x 10 x 10 | walking distance from the row player to the column player, in game units; 65535 none or dead |
| `walk_site` | F x 10 x 2 | walking distance to bomb site A and B, 0 inside it |
| `walk_bomb` | F x 10 | walking distance to the bomb |
| `ctrl` | F x 6 | share of the walkable floor T reaches first: whole map, around A, around B; then share where the two sides are within 250 units of a tie; share within 700 units of a living T; same for CT |

`load.py` joins the two: `matches(raw_folder, geo_folder)`. For CS:GO, `los` comes from the CS2 version of the map. That fits seven maps well enough but de_train not at all, so CS:GO matches on de_train have no `los` array.

For places where nobody stands, `maps.py` gives `Map(game, name, maps_folder, mesh_folder)`: `walk(positions, alive, bomb)` for walking distances from any points to any points, and `vis.is_visible_many(a, b)` for clear lines.

## What to keep in mind
- **No future leaks in the `f_`, `p`, `los`, `walk` and `ctrl` arrays**: each row uses only that moment. The `r_` arrays hold the result, `r_reason`, `r_site`, `r_plant_tick` and `r_end_tick`: never use those as inputs.
- `s` lists every smoke of the round: use only rows whose start tick has passed (`load.py` `smokes_up`), and never the end tick, which is cut at the round's end.
- A clear line means nothing solid or smoky between the eyes of one and the head or chest of the other. It says nothing about where they look; use `yaw`.
- Every kept round has five players a side, but in ordinary matches one can be gone (all zeros) from the first moment: about 1 round in 400.
- Scores are -1 when the recording starts partway through a match.
- `chimera-cs2` names no events. `hltv block N` is a guess from gaps in HLTV's match numbers, and `unknown` means a file without a number. The 15 files that repeat another one, seven of them from CAC 2026, are left out (`duplicates.txt`), so that event can be held out whole. Unnumbered files of two teams share one `series` even when they met more than once.
- Split by `event`, never by round or moment. Resample whole `series` for ranges.
- `los` and `walk` show all ten players. Advice to a player may only use what that player's team knew.

## Rebuild
See `README.md` here. Files the sealed list names are refused.
