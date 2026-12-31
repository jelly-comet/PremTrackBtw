# Where this stands

31 December 2026, at work. The goal: `crates/film` turns a match into a one-minute film in 3D with a coach's voice: the player's best round and their most costly mistake. On the player's own computer, without the game, nothing uploaded. 16:9 by default (the owner's wish: a desktop app), 9:16 as a choice.

The first whole 16:9 film with the voice is made (58 s, Mirage). It and films from Dust2, Inferno and Nuke are on the owner's private page (`page/index.html` is its template).

| Part | File | State |
| --- | --- | --- |
| Reading a round, choosing the moments | `take.rs`, `pick.rs` | Works. A match without a clear mistake gets a second good round instead |
| Script and what it claims | `script.rs`, `claim.rs`, `words.rs` | Works, 125 to 145 words |
| Edit and camera | `edit.rs`, `camera.rs` | Made for each shape and measured on four maps with the real voice: 59.5 s at most, every kill shown. What the first exam found is fixed; over 92 development films `check_camera.py` finds no wall, one kill not shown and 13 pictures without the hero |
| 3D pictures | `render/` | Works on an ordinary processor |
| The same on a graphics card | `crates/trainer/src/film/` | Works with software Vulkan; no real card has drawn yet. wgpu, the layer under Bevy, with the processor as the fallback. If a card fails partway, the processor should take over: untested |
| Captions, score, encoder | `overlay/`, `encode.rs` | Works. OpenH264 by Cisco, AAC by `ruaac` |
| Sound, voice | `sound/`, `voice/`, `VOICE.md` | Works, -14 LUFS. The download at first use works, and says so without a network. "Queue up" is misheard by a recogniser |
| Button in the app | `crates/desktop/src/films.rs`, `pages/film.rs` | Works on Linux in every state. On Windows only compiled |
| Checkers | `check.py`, `check_written.py`, `check_camera.py`, `story.py`, `spoil.py` | Catch all 9,585 lies put in on purpose. `check_camera.py` asks every picture for walls, smoke, a hidden hero and missed kills, apart from the Rust |

## Targets
| What | Target | State |
| --- | --- | --- |
| Player positions against the demo | within 1 unit at every recorded tick shown | First exam: 72 of 100,479 over, worst 3.9, all at the end of a recording; fixed since |
| Frames with the camera inside a wall | 0 | 1 of 436,863 in the first exam (16:9), 0 in 9:16 |
| Spoken facts the match contradicts | 0 in 200 films | 2 films of 249 in the first exam, both causes fixed since; 0 in 92 development scripts |
| Time for one film | under 5 minutes on 4 cores, no gaming card | 181 to 307 s in the cloud, with other work running; not measured on a laptop |
| Cost, uploads | $0, none | by design |
| Real viewers | 20 players, 60% prefer it to a kill clip, 70% agree with the mistake | needs the owner |

## The first exam (release candidate `066bdd8`): not passed
249 films of 25 sealed matches, six maps. No crash, none over 60 s, 0 wrong written pictures of 436,863. Failures, and what was done:
- 2 films with a false sentence (health lost told too early; a blinded enemy counted as seeing the player): fixed.
- 26 films praised the player over their own death, 105 said "that's the round" too early: the end is now told as it was.
- Unfair remarks (quick change of an AWP called a knife, "I'd have saved" with their own bomb ticking, defending a site alone, tiny mistakes called expensive): fixed.
- 5 films stood still where the match's last round ended: that round is now read three seconds further.
- 4 kills not shown, the hero hidden in 2 films, 1 frame in a wall, the camera in smoke in 2: fixed.

Found since, by looking at the films: "Stop there" said over the body (11 of 92), a small mistake opened as the expensive one (4), and a win chance on the board that wasn't the one being said. All fixed, and checked for by `check_written.py`, but for the last.
Every sealed Valve match has been used: the next exam needs new ones, set aside by the examiner.

## Next
1. The second exam, of `3642aa4`, on matches nobody has seen: running. Its folder is for the examiner only.
2. The button in the app is built and merged; it still has to be tried on Windows and with a real graphics card.
3. Speed on real computers, with and without a card.
4. Viewers.

## Needed from the owner
Ten or more of their own recent demos, help finding 20 viewers, their opinion of the first films, a test on a normal Windows PC.

## Rules
- `seal.py` says which demos may be opened: `dev` for builders, `sealed` for the examiner only. No sealed one has been opened. A Cache match among the `dev` ones is the grenade finder's exam: drop it unread once the header names the map (`fetch.py` does).
- Never commit demos, player names, account IDs, Valve's map files, voices or films.

## Making it again
Data lives outside the repository and went with the cloud machine. `~/film/demos`: the two Mirage matches of awpy-fixtures, and `fetch.py dev 8 ~/film/demos`. `~/film/maps`: `geometry.zip` of awpy-data's release 2000955. Then `cargo run --release -p cs2-film --example film -- --help`.
