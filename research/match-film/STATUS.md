# Where this stands

30 December 2026, at work again. The goal: `crates/film` turns a match into a one-minute film in 3D with a coach's voice: the player's best round and their most costly mistake. On the player's own computer, without the game, nothing uploaded. 16:9 by default (the owner's wish: a desktop app), 9:16 as a choice.

The first whole 16:9 film with the voice is made (58 s, Mirage). It and films from Dust2, Inferno and Nuke are on the owner's private page (`page/index.html` is its template).

| Part | File | State |
| --- | --- | --- |
| Reading a round, choosing the moments | `take.rs`, `pick.rs` | Works. A match without a clear mistake gets a second good round instead |
| Script and what it claims | `script.rs`, `claim.rs`, `words.rs` | Works, 125 to 145 words |
| Edit and camera | `edit.rs`, `camera.rs` | Made for each shape and measured on four maps. 14 of 184 films run over 60 s, up to 63; one Mirage player has no air after a decisive kill (-0.9 s); one kill of 66 on Nuke is not shown |
| 3D pictures | `render/` | Works on an ordinary processor |
| The same on a graphics card | `crates/trainer/src/film/`, branch `film-engine` | Draws; the trainer's film mode is untested. wgpu, the layer under Bevy, with the processor as the fallback |
| Captions, score, encoder | `overlay/`, `encode.rs` | Works. OpenH264 by Cisco, AAC by `ruaac` |
| Sound, voice | `sound/`, `voice/`, `VOICE.md` | Works, -14 LUFS. The download at first use is untested. "Queue up" is misheard by a recogniser |
| Checkers | `check.py`, `check_written.py`, `spoil.py` | Finished; catch all of 9,155 lies put in on purpose |

## Targets
| What | Target | State |
| --- | --- | --- |
| Player positions against the demo | within 1 unit at every recorded tick shown | 0.000 units in 20 films |
| Frames with the camera inside a wall | 0 | 0 of 325,788 in 184 films (92 players, both shapes, four maps) |
| Spoken facts the match contradicts | 0 in 200 films | 0 in 92 scripts of ten development demos |
| Time for one film | under 5 minutes on 4 cores, no gaming card | 331 s in the cloud, of which 312 s drawing and encoding |
| Cost, uploads | $0, none | by design |
| Real viewers | 20 players, 60% prefer it to a kill clip, 70% agree with the mistake | needs the owner |

## Next
1. The film mode of the trainer's program, and under 5 minutes without a card.
2. Films of 60 s at most; the kill without air and the one not shown.
3. More development demos up to 200 films, then the examiner's run on sealed matches.
4. The button in the app.

## Needed from the owner
Ten or more of their own recent demos, help finding 20 viewers, their opinion of the first films, a test on a normal Windows PC.

## Rules
- `seal.py` says which demos may be opened: `dev` for builders, `sealed` for the examiner only. No sealed one has been opened. A Cache match among the `dev` ones is the grenade finder's exam: drop it unread once the header names the map (`fetch.py` does).
- Never commit demos, player names, account IDs, Valve's map files, voices or films.

## Making it again
Data lives outside the repository and went with the cloud machine. `~/film/demos`: the two Mirage matches of awpy-fixtures, and `fetch.py dev 8 ~/film/demos`. `~/film/maps`: `geometry.zip` of awpy-data's release 2000955. Then `cargo run --release -p cs2-film --example film -- --help`.
