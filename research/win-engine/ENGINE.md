# How the win-chance engine is called

The engine is the crate `crates/engine` (`cs2-engine`). It takes one moment of a round and returns the T side's chance to win that round. It runs on the player's computer: plain Rust, one CPU thread, no network, the model built into the program. It does not depend on `cs2-analysis`, so that crate, the app or a web page (wasm) can use it.

```rust
let engine = cs2_engine::Engine::load();          // once
let t = engine.t_chance(&snapshot);               // 0 to 1, for the T side; CT is 1 - t
let plain = engine.t_chance_without_positions(&snapshot); // the comparison version
cs2_engine::VERSION                               // changes with every model
```

**Until the first trained model is in, both calls return the app's formula** (`VERSION` is `0-formula`). The signatures will stay.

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
- Any map name is accepted; on a map it was not trained on, it uses what does not depend on the map.
