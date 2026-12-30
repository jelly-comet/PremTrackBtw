# Where this stands

30 December 2026, **paused at the owner's request**. It goes on after the aim trainer job, because that brings a real 3D engine into the app.

The goal: `crates/film` turns a match into a one-minute vertical film in 3D, with a coach's voice: the player's best round and their most costly mistake. On the player's own computer, without the game, nothing uploaded.

## What there is
The whole chain runs: a first film (55 s, Mirage, the public FACEIT match) was made with real rounds, script, camera, 3D pictures, captions and sound, **but with a stand-in instead of the voice**. All 66 tests of the crate pass. Nothing is in the app yet, and no stored report changed.

| Part | File | State |
| --- | --- | --- |
| Reading a round, choosing the moments | `take.rs`, `pick.rs` | Works. Uses the trained win-chance engine; `best_moments` in `crates/cli/src/review.rs` rests on the older formula |
| Script and what it claims | `script.rs`, `claim.rs`, `words.rs` | Works. Praise and sign-offs repeat across ten films. No line on reloads or late rotations |
| Edit and camera | `edit.rs`, `camera.rs` | First version checked on 18 Mirage films: 0 of 31,186 frames in a wall, hero hidden in 16. The second pass (other maps, air after the decisive kill) was cut off, its results not measured |
| 3D pictures | `render/` | Works on an ordinary processor. The last small changes were never looked at |
| Captions, score, encoder | `overlay.rs`, `encode.rs` | Work. H.264 by Cisco's own OpenH264 build, downloaded when needed; AAC by `ruaac` |
| Sound and music | `sound/` | Works, all synthetic, -14 LUFS. Nobody has listened to it |
| Voice | `voice.rs`, `voice/` | Written (Phonon 31m, Apache-2.0, by Gradium), compiles, **not yet used by `make.rs`** (`rough::speak` stands in there). Quality, speed and licences still to be confirmed |
| Joining it all | `make.rs`, `examples/film.rs` | Works |
| Checker for false sentences | `check.py`, `demo_facts.py`, `sight.py` here | Unfinished, never run over all scripts |

## Targets
| What | Target | State |
| --- | --- | --- |
| Player positions against the demo | within 1 unit at every recorded tick shown | not measured |
| Frames with the camera inside a wall | 0 | 0 on 18 development films, one map |
| Spoken facts the match contradicts | 0 in 200 films | not measured |
| Time for one film | under 5 minutes on 4 cores, no gaming card | not measured on a quiet machine |
| Cost, uploads | $0, none | by design |
| Real viewers | 20 players, 60% prefer it to a kill clip, 70% agree with the mistake | needs the owner |

## When it goes on
1. **Decide who draws.** See what the aim trainer's engine can do: read awpy's map meshes, draw to a picture off screen, run on Windows and Linux without a gaming card. If it can, it takes the place of `render/`; the figures, colours and light there can move over. Everything else only needs `Renderer::draw`'s job done: a `Moment`, a `plan::Camera`, a `plan::Picture`. The renderer here can stay as the fallback, and it needs no graphics card.
   **Shape of the picture:** the owner suggested 16:9 on 30 December 2026, because this is a desktop app. Plan: 16:9 (1920x1080) by default, 9:16 as a choice for TikTok. `plan::WIDTH` and `HEIGHT` are fixed at 1080x1920 now, and `camera.rs` (framing, what TikTok's buttons cover) and `overlay.rs` (where text goes) are laid out for that: make the shape a setting of the film, and film each shape anew instead of cropping.
2. Put the voice into `make.rs`.
3. Finish the checker, run it over every player of the development demos, fix what it finds.
4. Second pass of the camera on Dust2, Inferno and Nuke; then speed.
5. The owner's page (`page/index.html` is a draft with capitals where values go): films, a form for each, what is needed. Never published.
6. The examiner's run on sealed matches, then the button in the app.

Seen in the first film: the "YOU" arrow runs into the title; captions split "AK" into "A K"; the closing shot repeats the opening one.

## Needed from the owner
Ten or more of their own recent demos, help finding 20 viewers, their opinion of the first films, a test on a normal Windows PC.

## Rules
- `seal.py` says which demos may be opened: `dev` for builders, `sealed` for the examiner only. No sealed one has been opened. A Cache match among the `dev` ones is the grenade finder's exam: drop it unread once the header names the map (`fetch.py` does).
- Never commit demos, player names, account IDs, Valve's map files, voices or films.

## Making it again
Data lives outside the repository and went with the cloud machine. `~/film/demos`: the two Mirage matches of awpy-fixtures, and `fetch.py dev 8 ~/film/demos`. `~/film/maps`: `geometry.zip` of awpy-data's release 2000955. Then `cargo run --release -p cs2-film --example film -- --help`.
