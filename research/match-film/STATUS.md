# Where this stands

30 December 2026, at work again. The goal: `crates/film` turns a match into a one-minute film in 3D with a coach's voice: the player's best round and their most costly mistake. On the player's own computer, without the game, nothing uploaded. 16:9 by default (the owner's wish: a desktop app), 9:16 as a choice.

The first whole 16:9 film with the voice is made (58 s, Mirage). It and films from Dust2, Inferno and Nuke are on the owner's private page (`page/index.html` is its template).

| Part | File | State |
| --- | --- | --- |
| Reading a round, choosing the moments | `take.rs`, `pick.rs` | Works. A match without a clear mistake gets a second good round instead |
| Script and what it claims | `script.rs`, `claim.rs`, `words.rs` | Works, 125 to 145 words |
| Edit and camera | `edit.rs`, `camera.rs` | Made for each shape and measured on four maps with the real voice: 59.5 s at most, every kill shown. One Mirage film stands still for 8 s, because its recording ends with the last kill |
| 3D pictures | `render/` | Works on an ordinary processor |
| The same on a graphics card | `crates/trainer/src/film/` | Works with software Vulkan; no real card has drawn yet. wgpu, the layer under Bevy, with the processor as the fallback. If a card fails partway, the processor should take over: untested |
| Captions, score, encoder | `overlay/`, `encode.rs` | Works. OpenH264 by Cisco, AAC by `ruaac` |
| Sound, voice | `sound/`, `voice/`, `VOICE.md` | Works, -14 LUFS. The download at first use works, and says so without a network. "Queue up" is misheard by a recogniser |
| Button in the app | `crates/desktop/src/films.rs`, `pages/film.rs` | Works on Linux in every state. On Windows only compiled |
| Checkers | `check.py`, `check_written.py`, `spoil.py` | Finished; catch all of 9,155 lies put in on purpose |

## Targets
| What | Target | State |
| --- | --- | --- |
| Player positions against the demo | within 1 unit at every recorded tick shown | 0.000 units in 20 films |
| Frames with the camera inside a wall | 0 | 0 of 325,788 in 184 films (92 players, both shapes, four maps) |
| Spoken facts the match contradicts | 0 in 200 films | 0 in 92 scripts of ten development demos |
| Time for one film | under 5 minutes on 4 cores, no gaming card | 271 s in the cloud, with other work running; not measured on a laptop |
| Cost, uploads | $0, none | by design |
| Real viewers | 20 players, 60% prefer it to a kill clip, 70% agree with the mistake | needs the owner |

## Next
1. The button in the app, tried on Windows and with a real graphics card.
2. The examiner's run on sealed matches: false sentences, positions, camera.
3. Speed on real computers, with and without a card.
4. Viewers.

## Needed from the owner
Ten or more of their own recent demos, help finding 20 viewers, their opinion of the first films, a test on a normal Windows PC.

## Rules
- `seal.py` says which demos may be opened: `dev` for builders, `sealed` for the examiner only. No sealed one has been opened. A Cache match among the `dev` ones is the grenade finder's exam: drop it unread once the header names the map (`fetch.py` does).
- Never commit demos, player names, account IDs, Valve's map files, voices or films.

## Making it again
Data lives outside the repository and went with the cloud machine. `~/film/demos`: the two Mirage matches of awpy-fixtures, and `fetch.py dev 8 ~/film/demos`. `~/film/maps`: `geometry.zip` of awpy-data's release 2000955. Then `cargo run --release -p cs2-film --example film -- --help`.
