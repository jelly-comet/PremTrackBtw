# How the win-chance engine is called

The engine is the crate `crates/engine` (`cs2-engine`). It takes one moment of a round and returns the T side's chance to win that round. It runs on the player's computer: plain Rust, one CPU thread, no network, the model built into the program. It does not depend on `cs2-analysis`, so that crate, the app or a web page (wasm) can use it.

```rust
let engine = cs2_engine::Engine::load();          // once; Engine::for_csgo() for CS:GO demos
let t = engine.t_chance(&snapshot);               // 0 to 1, for the T side; CT is 1 - t
let plain = engine.t_chance_without_positions(&snapshot); // the comparison version
cs2_engine::VERSION                               // changes with every model
```

The signatures stay; `VERSION` changes with every model.

To score snapshots from anywhere, one JSON object per line in and one per line out, in the same order:

```
cargo build --release -p cs2-engine --example score
target/release/examples/score < snapshots.jsonl     # {"full": 0.61, "no_positions": 0.58}
target/release/examples/score --csgo < esta.jsonl   # the same for CS:GO matches
```

## How good it is
Version `3-mixed`, frozen on 26 December 2026 for the sealed test. Trained on 983 pro CS:GO matches (without PGL Major Stockholm 2021) and 712 CS2 maps, about half of them pro; another 165 matches and 104 maps decided when training stopped. Log loss on matches it never trained on, lower is better:

| | App's formula | Without positions | Engine | Engine's gain over the formula | Gain from positions (95% range) |
| --- | --- | --- | --- | --- | --- |
| CS:GO, the trial's 174 matches | 0.5153 | 0.4506 | **0.4447** | 0.071 | 0.0059 (0.0044 to 0.0073) |
| CS:GO, all four test events, 340 matches | 0.5155 | 0.4524 | **0.4462** | 0.069 | 0.0062 (0.0053 to 0.0072) |
| CS2, ordinary players, 125 matches | 0.5206 | 0.4815 | **0.4777** | 0.043 | 0.0037 (0.0012 to 0.0061) |
| CS2, pro (CAC 2026), 64 maps | 0.5152 | 0.4580 | **0.4500** | 0.065 | 0.0080 (0.0055 to 0.0106) |

- These are development matches: settings were chosen on them or beside them, so the sealed matches decide.
- **Short of the targets:** positions gain 0.004 to 0.008, not 0.010. The AUC in 5v5 before the plant is 0.68 to 0.73, not 0.75. The calibration error is under 0.015 for pros in both games, but 0.017 for ordinary CS2 players.
- The trial's 0.4495 counted smokes that had not been thrown yet, so it is flattered.
- Tried without a clear gain: other tree sizes and speeds, leaving out regions, and a small attention network over the players, alone or averaged with the trees.

**Sealed test, run once on commit 33047d0 by the sealed scoring thread. It beats the formula and the version without positions in all four sets, with ranges above zero.**

| | App's formula | Without positions | Engine | Gain from positions (95% range) | AUC in 5v5 | Calibration error |
| --- | --- | --- | --- | --- | --- | --- |
| Pro CS:GO, Stockholm 2021, 70 maps | 0.5196 | 0.4578 | **0.4492** | 0.0086 (0.0067 to 0.0108) | 0.713 | 0.0140 |
| Pro CS2, Cologne 2026, 213 maps | 0.5198 | 0.4532 | **0.4464** | 0.0069 (0.0053 to 0.0083) | 0.720 | 0.0109 |
| CS2, Valve matches, 113 maps | 0.5101 | 0.4702 | **0.4642** | 0.0060 (0.0034 to 0.0085) | 0.688 | 0.0118 |
| CS2, CS2CD, 105 maps | 0.5245 | 0.4804 | **0.4770** | 0.0034 (0.0003 to 0.0064) | 0.698 | 0.0194 |

Missed there too: 0.010 from positions, 0.75 in 5v5, and calibration in CS2CD. Do not tune on this table.

## What goes in
`Snapshot`, in `crates/engine/src/snapshot.rs`. As JSON:

```json
{"map": "de_mirage", "seconds": 31.5,
 "bomb": {"state": "carried"},
 "smokes": [[-500, -700, 12]], "fires": [],
 "players": [
  {"side": "T", "health": 100, "armor": 100, "helmet": true, "kit": false, "equipment": 4700,
   "primary": "rifle", "smoke": 1, "flash": 2, "he": 0, "fire": 1, "bomb": true,
   "blinded": false, "scoped": false, "defusing": false,
   "at": [-487.7, -1447.5, 144.0], "yaw": 91.2, "velocity": [210, 0]}]}
```

- `bomb` is `{"state": "carried"}`, `{"state": "dropped", "at": [x, y, z]}` or `{"state": "planted", "at": [x, y, z], "seconds": 12.5}` (seconds since the plant).
- `seconds` counts from the end of freeze time. `side` is `T` or `CT`.
- `primary` is the best primary weapon carried, held or not: `none`, `close` (SMG, shotgun, machine gun), `rifle`, `scout`, `sniper`. `Primary::from_name` maps CS2 weapon names.
- A dead player can be left out or have `health` 0. `smokes` and `fires` hold only those up at that moment.
- In `awpy`'s CS2 `PlayerState`: `equipment_value`, `has_defuser`, `is_defusing`, `velocity_x`, `velocity_y`.

**In ESTA, a frame's `smokes` can list a smoke that starts later** (`startTick` after the frame's `tick`), and the same one twice. Keep only those with `startTick <= tick` and at most 18 s old, once each. Otherwise the engine is shown the future.

## What to expect
- It scores a moment on its own. It does not smooth over time, know the score, or know who plays.
- It sees all ten players, which no player in the round did.
- When one side is dead and the bomb is not down, it returns 0 or 1. After the round is decided, do not ask it.
- Any map name is accepted. On a map it was not trained on, `t_chance` gives the same as without positions. It knows Ancient, Anubis, Cache, Dust II, Inferno, Mirage, Nuke, Overpass, Train and Vertigo. CS2 rebuilt Train, so CS:GO's Train counts as unknown.

## Where it comes from
`train/` prepares the matches and trains the models; each script says how to run it, in this order: `extract.py`, `cs2.py`, `places.py`, the example `tables`, `gather.py`, the example `features`, `trees.py`, `pack.py`. The numbers a model takes are worked out in `crates/engine/src/features.rs`, in training and in the app alike. The CS:GO matches are ESTA (github.com/pnxenopoulos/esta, CC BY-SA 4.0). The CS2 matches come from the match data thread's files (`dkmgaming/cs2-demos`, which states no licence, CS2CD, CC BY 4.0, `skkwowee/chimera-cs2`, MIT by its uploader's word, and, held out only, `cs2povarchive/cs2-demos`): settle what that means before shipping the model. The walking times and sight lines come from the CS2 navigation and map meshes in github.com/pnxenopoulos/awpy-data.
