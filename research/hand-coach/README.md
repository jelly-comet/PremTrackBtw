# Reading the hand

Research behind the app's hand coach: what players' mice and keys did, from the demo's `svc_UserCmds`.

## Rules
- **Build only on development matches.** `seal.py` decides which those are. The sealed ones aren't downloaded. ESEA is sealed whole.
- Never open a match sealed for the win-chance engine (`../win-engine/sealed`). `seal.py` leaves them out.
- Never commit a demo, a name, an account ID, a player code or a match code. Results are totals over many players.
- The Valve demos were kept for later review and say themselves that being there accuses nobody. Neither do we: a player whose view turns without mouse data is left out of baselines (a turn key or another device does that) and never named or called anything.
- A metric ships only if its split-half correlation is at least 0.7 over 10 matches' worth of play, and it differs with rating on sealed matches with the 95% range clear of zero.

## Files
- `turn.py`, `keys.py`, `flicks.py`, `sprays.py`: how each number was found, with those that failed. `baseline.py`: what is normal at each rating. `EXAM.md`: the test on sealed matches, with rules set before it.
- `seal.py`: development or sealed. `parity.py`: the reader against demoparser2, with `demoparser2.patch` applied (at 857808f): without it, a cleared list of key steps keeps showing the last one, and a command without buttons or angles shows older ones. Its build fetches Valve's newest `.proto` files, which `protoc` 24 to 37 stumble over, since they use Valve's own options (`additional_includes`, `boxed_type`, `synthetic_default`): delete those from the files, they don't change the format.
- `pack.py`: `load(npz)` gives `info` (map, patch, ranks, seats, rounds, shots, damages, kills), `c` (commands), `t` (every player's state each tick), `steps`, `moments`.
- `../../crates/analysis/src/inputs.rs`: the reader. `examples/hand_dump.rs`: makes the dumps.

## What the columns mean
- `c.tick` is the demo tick the command came in; there can be two in a tick or none. `c.pitch/yaw` is the view at the command's end, `c.dx/dy` the mouse in its last frame only (counts times sensitivity, cut to a whole number; `turn.py` finds the real counts from the view), `c.held/changed` buttons (see `inputs::button`).
- `steps[c.step_at : +c.steps]`: when (0 to 1 within the tick), button bit, pressed, analog forward and left, pitch and yaw. `moments[c.moment_at : +c.moments]`: the view at each of the player's frames; `c.attack` is the one a shot was fired at.
- Players are salted codes: the same person has the same code in every match. `info.ranks[code]`: kind 11 is Premier, `before` the rating (0: none).
- `info.seats` is [tick, slot, code]: who sat in a slot from that tick on.
