# How the win-chance engine is called

The engine is the crate `crates/engine` (`cs2-engine`). It takes one moment of a round and returns the T side's chance to win that round. It runs on the player's computer: plain Rust, one CPU thread, no network, the model built into the program. It does not depend on `cs2-analysis`, so that crate, the app or a web page (wasm) can use it.

```rust
let engine = cs2_engine::Engine::load();          // once
let t = engine.t_chance(&snapshot);               // 0 to 1, for the T side; CT is 1 - t
let plain = engine.t_chance_without_positions(&snapshot); // the comparison version
cs2_engine::VERSION                               // changes with every model
```

The signatures stay; `VERSION` changes with every model.

To score snapshots from anywhere, one JSON object per line in and one per line out, in the same order:

```
cargo build --release -p cs2-engine --example score
target/release/examples/score < snapshots.jsonl     # {"full": 0.61, "no_positions": 0.58}
```

## How good it is
Version `1-csgo`, trained on 983 pro CS:GO matches without PGL Major Stockholm 2021. Development matches (the trial's 174 held-out ones, opened long ago), log loss, lower is better:

| | All moments | 5v5, bomb not down | AUC in 5v5 |
| --- | --- | --- | --- |
| App's formula | 0.5153 | 0.6910 | 0.500 |
| Trial engine | 0.4495 | 0.5924 | 0.721 |
| This engine without positions | 0.4515 | 0.5945 | 0.715 |
| **This engine** | **0.4460** | **0.5902** | **0.723** |

Positions gain 0.0055 (95% range 0.0038 to 0.0072); the target is 0.010. It has not seen CS2 yet, so on CS2 demos it is untested.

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
- Any map name is accepted. On a map it was not trained on, `t_chance` gives the same as without positions. It knows Ancient, Dust II, Inferno, Mirage, Nuke, Overpass, Train and Vertigo.

## Where it comes from
`train/` prepares the matches and trains the models; each script says how to run it. The numbers a model takes are worked out in `crates/engine/src/features.rs`, in training and in the app alike. The matches are ESTA (github.com/pnxenopoulos/esta, CC BY-SA 4.0). The walking times and sight lines come from the CS2 navigation and map meshes in github.com/pnxenopoulos/awpy-data.
