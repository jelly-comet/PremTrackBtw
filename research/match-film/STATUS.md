# Where this stands

2 January 2027, at work. The goal: `crates/film` turns a match into a one-minute film in 3D with a coach's voice: the player's mistakes, their good rounds, or one of each, as they choose. On the player's own computer, without the game, nothing uploaded. 16:9 by default (the owner's wish: a desktop app), 9:16 as a choice.

The first whole 16:9 film with the voice is made (58 s, Mirage). It and films from Dust2, Inferno and Nuke are on the owner's private page (`page/index.html` is its template).

| Part | File | State |
| --- | --- | --- |
| Reading a round, choosing the moments | `take.rs`, `pick.rs` | Works. A match without a clear mistake gets a second good round instead |
| Script and what it claims | `script.rs`, `claim.rs`, `words.rs` | Works, 125 to 145 words |
| Edit and camera | `edit.rs`, `camera.rs` | Made for each shape and measured on four maps with the real voice: 59.5 s at most, every kill shown. What the first exam found is fixed; over 92 development films `check_camera.py` finds no wall, one kill not shown and 13 pictures without the hero |
| 3D pictures | `render/` | Works on an ordinary processor |
| The same on a graphics card | `crates/trainer/src/film/` | Works on a real card (RTX 4080, Vulkan, Linux). Compared with the processor's pictures at every second of six films: faint stripes on flat walls are fixed, and what still differs is meant to (finer flames, sharper metal). When the card is lost partway, the processor goes on and the film is whole: tried with the card taken away after 20, 900 and 1,700 pictures (`--lose N`), not with a driver that really crashes. AMD and Intel cards untested |
| Captions, score, encoder | `overlay/`, `encode.rs` | Works. WebM with AV1 (SVT-AV1 4.2, `crates/av1`) and Opus, all of it open, free for any use and built in; the owner's choice of 1 January, knowing that iPhones before the 15 Pro, some sites and TikTok's own list leave AV1 out. 34 MB where H.264 took 55, and nearer to the drawn pictures. Chromium, GStreamer and ffmpeg play it |
| Sound, voice | `sound/`, `voice/`, `VOICE.md` | Works, -14 LUFS. The download at first use works, and says so without a network. "Queue up" is misheard by a recogniser |
| Button in the app | `crates/desktop/src/films.rs`, `pages/film.rs` | Works on Linux. On Windows untried: the film maker itself makes whole films there under Wine, the button needs a real PC |
| Checkers | `check.py`, `check_written.py`, `check_camera.py`, `story.py`, `spoil.py` | Caught all 9,585 lies put into the development films; on six films of the owner's matches 1,435 of 1,473, and what they missed is mostly win chances, which nothing here can work out again. `check_camera.py` asks every picture for walls, smoke, a hidden hero and missed kills, apart from the Rust |

## Targets
| What | Target | State |
| --- | --- | --- |
| Player positions against the demo | within 1 unit at every recorded tick shown | 0 over in the fourth exam (2.7 million), the fifth and the sixth (3.1 million) |
| Frames with the camera inside a wall | 0 | 1 of 436,863 in the first exam, 0 of 604,574 in the second, 0 of 538,716 in the third, 11 of 381,051 in the fourth, 0 of 503,292 in the fifth, 0 of 575,016 in the sixth |
| Spoken facts the match contradicts | 0 in 200 films | 2 films of 249 in the first exam, 8 of 287 in the second, 4 of 248 in the third, 5 of 220 in the fourth, 1 of 243 in the fifth, 7 of 330 in the sixth |
| Time for one film | under 5 minutes on 4 cores, no gaming card | 127 s on 4 cores of an i7-14700K (up to 5.5 GHz), without a card. With an RTX 4080: 14 s, or 23 s with 4 cores. Not measured on a laptop |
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

## The second exam (`3642aa4`): not passed
287 films in 16:9 and 58 in 9:16, of 29 matches nobody had opened, six maps. Positions (0 of 3.49 million over), walls (0 of 604,574 pictures), smoke, kills and deaths shown, speed (205 and 237 s on 4 cores), sound and stability pass. Facts fail: 8 films say something that is not so while it is heard, and the checkers of the time saw none of it.
| Found | Done |
| --- | --- |
| The bomb "down" before it is (4), a clutch announced once won (2), a count their own death had changed (2), a count told before the last kill of a group (33) | `timely.rs` compares every such sentence with the picture it is heard over; the coach then finds other words. `story.py` asks the same on its own: 75 places in the 92 old development films |
| The win chance panel over a decided round (11) | It ends with the round |
| Planting or defusing told off for empty hands (5) | Nobody is blamed while at the bomb |
| Unused grenades as the catch-all: the first reason in 119 films, right in about 28 | Only for someone who stepped out, not early, not traded at once, not blind, burning or with one in hand |
| 103 films told a mistake "gently", right in 4 | Without a clear mistake there is a second good round. About half the films now |
| A death worth 12 points or less (30) | Not a mistake |
| A team kill praised (1), "worth it" after losing the round (2), kills never mentioned (17) | Not shown; not said; the total is told |
| The ring on an empty wall | Not drawn when a wall hides the enemy |

Open: a near stand-still of 4.5 to 7.5 s (8 films), the hero hidden for up to 3 s (4), drops of 45 points for one death that viewers may not believe (7).

## The third exam (`155eed0`): not passed
258 films in 16:9 and 52 in 9:16, of 27 matches nobody had opened, 16 of them professional. Positions (0 of 3.0 million over), walls (0 of 538,716 pictures), kills and deaths shown, speed (167 and 204 s), sound, and numbers against the picture pass.
| Found | Done |
| --- | --- |
| A whole match refused: the server began a new one in the recording's last seconds, and the parser forgets what was before | `timeline::rounds` reads the longest match in a recording. Every report in the app gains by it |
| A recording that starts mid-match counted from round 1 and 0-0 | Rounds and score go by the game's own count |
| Smoke over the player (11 of 60 films looked at) | Smoke is drawn thin wherever it would hide the hero, or whoever the camera is close to |
| 4 films with a sentence that wasn't so (against zero, kills told before they are seen, "the rest takes a while" over 1.3 s), 3 with "and you win it" for someone dead by then | Each has its rule, and its question in the checkers |
| Mistakes: right in 35 of 67, partly in 30, wrong in 2. About 30 clear ones passed over for a second good round | A sniper's quick knife is no knife fight, an even opening duel isn't lost for want of a grenade, two enemies in sight count less when one did it all; being up on players counts more |
| 17 of 191 second good rounds not worth showing | A thin one gives way to a mistake, told gently |
| The same four tips, two in a row | Sixteen, one a film, and a word on the two rounds before it |
| One film of 61.8 s | The end of a round and the advice may go before the minute does |
| The hero behind a crate for 2.5 s, over a corpse | Counts as a fault now also when the camera hangs on someone dead |

Open: near stand-stills of 4 to 6 s before a mistake (7 films); the last kill told only after the player has died on screen.

## The fourth exam (`81a2e6d`): not passed
220 films in 16:9 and 44 in 9:16, of 22 matches nobody had opened, 13 of them ordinary; 2 more gave no film. Positions (0 of 2.7 million over), smoke, sound, length (59.5 s at most) and speed (169 s for a whole film) pass, and both recordings that failed the third exam now give right films.
| Found | Done |
| --- | --- |
| 2 matches of 2023 refused with "the player never hurt an enemy" | The recordings lack the list that names the game's events, so nothing in them can be told apart. The film now says that. Reading them would need such a list for every build of the game |
| Whoever took over a bot after dying stayed dead: wrong counts on the board and in 3 films' words | A death counts only when it is newer than the picture (`pick::died_since`), and the checkers read bots too. Tested with made-up rounds only: no development match has a takeover |
| 2 films with "you don't walk away from it yourself" over a death after the round | A death after the round that no enemy caused is said to be just that |
| Clear mistakes passed over in about 50 of 187 films, mostly up on players in a round then lost | A death that gives a lead away counts for its share of the round (`pick::thrown_away`), and is told so. Where there is nothing to blame anyone for, the coach says that rather than "found none worth your time" |
| Mistakes: right in 18 of 33, partly in 14, wrong in 1, which never said what was wrong | Told only with a fault to name, else as nobody's fault |
| 11 pictures from inside a wall in one film | The camera comes closer until it is out of it |
| 8 of 751 kills not shown | The top of a head behind a crate no longer counts as shown |
| "AK47_TXZ16" in the kill list | A platform's skins go by the gun's own name, in the whole app |

Open: the last kill told only after the player has died on screen (9 films), near stand-stills of 4 to 5 s (3).
Over 92 development films since: nothing false, 0 of 160,408 pictures from inside a wall, the hero never hidden, all 320 kills and 115 deaths shown; 2 kills told over the player's death, 7 stretches that hardly move for 4 to 6 s.

## The fifth exam (`9b30929`): not passed, but close
243 films in 16:9 and 49 in 9:16, of 25 matches nobody had opened, 19 of them not professional, nine maps; 1 more gave no film. Positions, walls (0 of 503,292 pictures), all 1,022 kills shown, the hero never hidden for more than 0.7 s, sound, length and speed (165 s for a whole film) pass. Takeovers of bots are right in all four real matches that have them. By the examiner's own judgement 201 of 243 films have no fault a viewer would mind.
| Found | Done |
| --- | --- |
| "None of them were on you" over second good rounds: fair in 122 of 174, untrue in 31 | The coach no longer says anything about the deaths there. "Some death wasn't your fault" is more than the program knows |
| Mistakes passed over: 31 clear ones, of 180 | A grenade or knife in hand for two seconds while ahead counts even if the enemy came as a surprise; so does being far from everyone with two or fewer enemies left, and running at them while two or more up (`Reason::Pushing`) |
| A matchmaking recording refused: its events write the players in a way the parser doesn't find | `cs2_analysis::named` finds them by their slots. On ten recordings with the names taken out, all come back. The match reports don't use it yet |
| Whoever joins mid-round counted as alive (1 film) | They have health but no body, at the map's origin: left out, in the whole app |
| "You'd made them pay first" without a kill (1 film) | Needs the kill, and `story.py` asks |
| Mistakes: right in 39 of 62, partly in 22, wrong in 1 | The crosshair isn't blamed on who is blind, has a grenade in hand or has just won another fight; with 20 health or less, that comes first |
| Two openings in 39% of the films; "fix that" after nothing was wrong | Ten openings; goodbyes that need a mistake are said only after one |

The examiner tried the faulty recordings again on `cba5a7c`: the one without names gives ten right films (160 of 160 deaths, 735 of 735 hits, 129 of 129 blinds by its own reading), and whoever joins mid-round no longer counts. Two things were left:
| Found | Done |
| --- | --- |
| "Gets you back ... that trade" without a kill | Every such sentence needs the kill, and a won round |
| Only 3 of 20 passed-over mistakes told | A grenade in hand for 1.75 s counts at any numbers, a knife for 1.25 s when ahead; running at the enemy needs half a second; with 35 health or less and two up, being on the move counts; two up, a kill 1.5 s ago no longer excuses the next death. To be tried on those matches |
| A kill told after the player has died on screen | "... before they get you" where the death comes within 1.5 s |

On `1ebb347` 5 of those 20 heard of a mistake (4 right, 1 partly); the examiner withdrew 3, calls 5 arguable, and 7 clear ones were still missed. "You've got more players" was said while it was still four against four. Since then a lead has to have lasted 2.5 s, running is looked for over the last three seconds rather than up to the contact, a defender one up counts when far from everyone or low on the move, and a grenade in hand on a site before the plant is fine. To be tried on those matches again.

On `36ecc12` none of the nine missed cases was told, and the examiner found why: **recordings of older builds (patch 14029 to 14088; 14129 has them) store every player's speed as zero.** Nobody stepped out, ran or pushed there, so 7 of its 11 matches had 5 mistakes in 70 films. All ten development matches have speeds, which is how it stayed hidden. Speed now comes from the positions when a recording has none (`take::with_speed`). With the speeds blanked in the development matches all 92 films choose the same moments. The app's reports and the replay's win chance had the same fault and get their speeds the same way since analysis version 26 (`cs2_analysis::speed`): with the speeds blanked in three matches, the average speed at a shot comes back within 3 units a second for every player, and 158 of 169 grenade throws are read, where 22 were.

On `7f70a2c` the same 109 films of 11 matches: 44 of 70 from older recordings tell a mistake (5 before), 11 of 39 from newer ones; 38 right, 16 partly, 1 wrong. 101 of 109 have no fault a viewer would mind, where the fifth exam's version had 83; the examiner knows these matches well by now, so only new ones can confirm it. Since then: running on a shot isn't blamed from nearer than 8 m, long before the death or with 20 health or less; unused grenades not in the first 40 s and only after any other reason; a kill 1.5 s before the death takes "time was theirs" and "alone" off the table; the crosshair and two enemies in view count only for the last second; words about a shot or lost health wait for it; a remark goes when the picture would hang for 4 s.

On `a3d09f6`, the same 109 films: 49 mistakes told, 39 right, 10 partly, 0 wrong; one clearly right one was lost to the 1 s limit on the crosshair. 108 of 109 have no fault a viewer would mind, no false sentence, 0 of 188,393 pictures in a wall, all 375 kills shown, the longest stand-still 5.1 s. The rules were tuned on these matches, so this shows progress, not the score of an exam.

Over 92 development films: nothing false among 1,956 claims and 2,185 facts, 246 claims nothing here can check, 0 of 159,828 pictures in a wall, all 318 kills and 104 deaths shown, no kill told over the player's death; 3 stretches that hardly move for 4 to 5 s; 38 tell a mistake. `demo_facts.py` counts a taken-over bot as dead, so its complaints in such matches are to be looked at by hand.
The public sources of ordinary matches are used up: a sixth exam needs the owner's own recordings.

## On a real computer, 1 January 2027
i7-14700K, 31 GB, RTX 4080 (driver 620.85), Arch Linux. A film of 59 s, 1,775 pictures, one at a time:
| | Card | 4 cores and the card | 4 cores, no card |
| --- | --- | --- | --- |
| H.264 as it was | 25 s | | 121 s |
| AV1 | 14 s | 23 s | 127 s |

- **The card's own encoder** (NVENC, AMF, Quick Sync) isn't used. It would save 2.5 s of the 14, at most 12 s of the 23, for a file as large; each maker needs its own code or Vulkan's, and only NVIDIA's can be tried here.
- **Memory:** planning one film takes 2.1 GB, making it 2.5 (the encoder is held to 4 of its 6 levels, or it would be 3.1), checking it 1.4. Fifteen at once used up 31 GB and the system closed the owner's programs. Three at a time stay under 6 GB. Run batches with a hard limit (`systemd-run --user --scope -p MemoryMax=10G`), and no build beside them.
- **A trap:** `fetch.py` puts the map before a demo's name. `seal.py` and `sealed.py` go by the original path, and call the local names sealed.

## Practice on the owner's matches
65 recordings of the owner's, ordinary matches; 33 set aside by file hash, 32 to practise on. 320 films of these, none refused: nothing false among 6,832 claims, 923 claims (12%) nothing here can check, 0 of 2.97 million positions off, 0 of 555,774 pictures in a wall, the hero never hidden, all 1,114 kills and 344 deaths shown, 59.5 s at most.
| Found | Done |
| --- | --- |
| "They get you straight after", "then it's your turn to go down" up to 55 s after the last kill (3 films): only the bomb had been planted in between | Needs the kill within the 3 s before |
| The picture all but stopped for 4.7 to 5.8 s (10 films) | What the words need is spread over the whole stretch (`CREEP`), and words on how a round stands begin earlier. One is left, where the recording ends right after the death |
| The checkers called true sentences false: a count from a plant on, a death after one's own defuse, a speed one tick off, waiting alone with the bomb down | Corrected. A player whose name is an everyday word still sets off "a player's name is said" |

The film program of the first 320 lacked only the earlier start of such words; the one film it was for was made and checked again.
A slip: the saved statistics page of one of the 33 was opened in the app by mistake, not its recording.
The owner saw four of these films (Ancient, Inferno, Anubis, Dust2), would post them, and calls all four mistakes real. They were picked by the builder, each for another kind of mistake, so this is no sample. The voice is good and stays.

## The sixth exam (`451b544`): not passed
330 films in 16:9 of the 33 matches of the owner's set aside before, by an examiner who built nothing. Positions (0 of 3.1 million over), walls (0 of 575,016 pictures), smoke, all 1,193 kills and 391 deaths shown, the hero never hidden, length (59.5 s at most) pass; none refused, no stand-still, no name said, no hint at cheating. Facts fail.
| Found | Exam 6 | Exam 5 |
| --- | --- | --- |
| Films with a false sentence | 7 of 330 (2.1%); the checkers saw 3 | 1 of 243 (0.4%) |
| Mistakes right, partly, wrong | 123, 54, 7 of 184 (67% right) | 39, 22, 1 of 62 (63%) |
| Films without a fault a viewer would mind | 236 of 330 (72%) | 201 of 243 (83%) |
| Clear mistakes passed over, in films that tell none | 9 of 40 looked at (23%) | 31 of 180 (17%) |
| Second good rounds worth showing | 121 of 146 (83%) | not counted |

The last four are one examiner's opinion, and not the same examiner's.
False: "you step out" or "looking for them" over someone who did not (4), "again to the same enemy" over a single burst (1), a count of players told too early (1), a distance 3 m off (1). Two of the checkers' complaints were their own fault.
Partly right or wrong, mostly: the player hardly moved and the enemy came to them; shot by someone they couldn't see; attacking with teammates, when they had to go in some time; something else was the main reason. Unused grenades: 0 of 4 right. The weak second rounds are a single ordinary kill. Six films say the same sentence about a kill twice.
Not judged: pictures and sound (nothing was drawn), the win chances, 9:16, and whether a told mistake was the worst one.
The examiner's notes on single matches are in `~/film/work/exam6` on the owner's computer, closed to builders. These matches are used up as an exam.

## After the sixth exam: the false sentences
Worked out on the 32 practice matches only; the examiner's notes stayed closed.
| Kind | Cause | Now |
| --- | --- | --- |
| "You step out" | A moment of speed across the view was enough, 20 cm of it too | They come a metre or more, and it wasn't the enemy's walk over the last second that opened the line. "Looking for them": 3 m in 2 s, at least half of it towards them |
| "To them again" | Nothing asked for a break after the last hit | 2 s without a hit from that enemy |
| A count told too early | No example in practice. Likely: after 8 tries the wrong sentences are cut out, which moves the others, and that cut was not looked at again | Looked at until nothing is wrong |
| Distance to a teammate | Never compared with the picture | Within 1.5 m of what is shown while it is said, else without a number |
| "Somebody else had to fix that" | | Only with a teammate left |

The checkers ask the same from the recording, in code of their own. They find these faults in 15 of the 320 practice films that had passed before, and in none of the 320 new ones, nor in 92 of the development demos. 149 of the 320 tell a mistake, before 157. Still there: one death blamed though the bomb ticked against them (40 s left), one picture that hardly moves for 4.7 s and one for 4.3 s.
This is practice, tuned on these matches, and no proof.

## After the sixth exam: the coach's judgement
Worked out on the 320 practice films and 92 of the development demos. Agents that built nothing read sheets of measurements, old and new choices mixed, without knowing which was which.
| Told mistakes | Before | Now |
| --- | --- | --- |
| Told in 412 films | 185 | 143 |
| Right, by judges who saw them for the first time | 32 of 65 (49%) | 45 of 73 (62%) |
| Right, counting those the rules were then tuned on | 94 of 179 (53%) | 97 of 133 (73%) |
| Films where the judges found a clear mistake and the film tells none | 15 of 35 | 14 of 35 |
| Films without a clear mistake that tell one all the same | 14 of 35 | 7 of 35 |
| Second rounds that show one ordinary kill | 49 | 59: fewer mistakes leave more rounds to fill, and these matches have no better one |

So: fewer unfair mistakes, hardly fewer missed ones, and the weak second rounds are not solved. The 62% was measured before the last three small changes (teammates 21.5 m apart instead of 18 without a lead, no "same enemy" over someone who hardly moved, gentler when the team is still ahead). A first round of changes had looked far better to the builder (60 unfair down to 18) than to the judges (54% to 60%).

What changed: who is found isn't told they went looking; less blame while others are still shooting, after a duel nearly won, or with a round that is safe; low health counts only if it was low for 2.5 s; a shot on the run only when really running and with time for another; a knife in hand counts less against a sniper; grenades left over are a remark, never the main thing. What the judges still don't like: distance to teammates named where something else decided the fight, and a second, bigger mistake left out.

166 of the 412 films came out different. In all of them: no false sentence, every kill and death shown, at most 4 pictures called "wall" that turn out to be a clear view from above the roofs, and 9 in thin smoke. Lies put into 92 films: 10,804 of 10,924 caught, what was missed mostly win chances. None of these were drawn.
This is practice on matches the rules were made with, and no proof.

Four more films of the owner's matches were then drawn and shown (three Dust2, one Nuke), picked by lot from the practice films of the owner that name a mistake (11 of 32), without the four matches shown before. The owner calls all four mistakes real. The blind judges had called two of these right and two partly right, so they are the stricter ones. The stills were looked at, nobody but the owner has listened.

Two things seen in these films, both fixed:
| Seen | Cause | Now |
| --- | --- | --- |
| A black wedge on the wall at B doors on Dust2, with and without the card | The outer layer of the wall has a gap there, and the inner one, 4 units behind it, was lit as if sealed in | What lies up to 6 units under a layer of the same wall is lit like that wall. The same black gaps are gone on Cache, Nuke, Ancient and Inferno; the light of a map is worked out anew once |
| The bar said 64% just before the death, the coach about fifty | The coach's number was asked right before the last bullet, with 81 of 100 health already gone | The chance before a death or a kill is asked before the first bullet of that fight (no more than 0.75 s between two hits, and not from before another death or the plant). The bar is asked at the same tick. Of 143 told deaths, 22 had been 10 points or more off within the last second. Which mistakes are told hasn't changed |

All 412 films planned anew: no false sentence, all 1,426 kills and 367 deaths shown, the hero never hidden. Of 714,158 pictures 4 are called "wall" and 26 "smoke"; stills of each place show a clear view or thin haze. Two films have a picture that hardly moves for 4.7 and 4.3 s, as before. Lies put into 92 films: 10,814 of 10,946 caught, what was missed mostly win chances. Only stills were drawn with the fixes, no whole film.

## Clear mistakes passed over
Four judges who had built nothing read 120 practice films that named no mistake, half of them to learn from and half (other matches) kept closed until the rules stood. In 55 of the 120 they found a clear mistake. Two judges on the same death agree only about half the time (22 of 44), so no rule can get near all of them.
| | Before | Now |
| --- | --- | --- |
| Films of 412 that name a mistake | 138 | 187 |
| Clear mistake, and the film names none: 60 films learned from | 27 | 17 |
| The same: 70 films of the earlier judges, also learned from | 16 | 11 |
| The same: 60 films kept closed | 28 | 25 |
| Right, by two fresh judges who read the coach's words | 20 of 30 (67%) | the newly named ones: 30 of 53 (57%), 22 partly, 1 wrong |
| The same, only films not learned from | | 18 of 35 (51%) |

So the gain is real in the films the rules were made with and small in the closed ones. The newly named mistakes are somewhat less often right than the ones named before. The closed half is used up now.

What changed: a grenade thrown is no longer taken for a shot fired, which had excused people with a grenade in hand; a knife out for a second after a sniper shot counts; no gun in hand counts for more when the enemy was in view for 0.4 s, and when a teammate got the killer; going round a corner at the enemy counts as going for them; ahead and going for them alone counts from 14 m to the next teammate, not 17 to 18; next to dead while ahead counts after 1.5 s, not 2.5; going back to the same enemy counts when walking up to them too; a death that cost 15 points is told in a won round as well, unless the team was still ahead afterwards.

Tried and taken out again: blaming defenders who leave the others to look for the enemy with no bomb down. It had looked best of all in the films learned from, and the fresh judges found only 11 of 26 right and 2 wrong. As it was taken out after their verdict, the 57% is a little flattering.

123 films were planned again and checked, 76 of them say something else: no false sentence, all 425 kills and 201 deaths shown, the camera never in a wall, 26 pictures in thin smoke in the two films known for it. Lies put into 92 films: 10,824 of 10,956 caught. Workspace tests: 619 passed. Three films of the owner's with newly named mistakes (Cache, Inferno, Mirage) were drawn and sent; only stills of them were looked at. The owner calls all three mistakes real, so the rules stay as they are. The fresh judges had called one of these right and two partly right: again the stricter ones.

## Two kills told alike
No sentence was ever used twice in a film, but several sound like the same one: "One with the AK, ten metres out" and "Headshot with the AK, eleven metres out". The coach now takes a sentence with a turn of phrase he has used before only when there is no other, and has six more sentences for kills. `check_written.py` reports two of a kind ("says a kill alike"), from a list of five kinds made by the builder; other likenesses aren't counted.
| Films of 412 that tell two kills alike | Before | Now |
| --- | --- | --- |
| All | 176 | 6 |
| One with the gun / the gun gets one | 102 | 1 |
| One down / you take one down | 47 | 5 |
| Kills inside so many seconds | 32 | 0 |
| Seconds later, another one | 5 | 0 |
| You find one | 2 | 0 |

Five of the six left are a kill right before the player's own death, for which there are few sentences.

All 412 films were planned again, 381 with other words somewhere: no false sentence, all 1,430 kills and 456 deaths shown. Lies put into 92 films: 10,778 of 10,918 caught. Workspace tests: 620 passed. Other words move the cuts a little: the camera check now reports 5 pictures in a wall (one film) and 10 without the player in sight (two films) that weren't there before, and 25 in thin smoke. Looked at: the first is a clear view from roof height, in the others the player is out of the picture or behind smoke for up to 0.2 s while the enemy falls. Nothing was changed for them. One film of the owner's (Nuke) was drawn with the new sentences and sent; only stills of it were looked at.

## Weak second rounds
When no mistake is named, the second half shows the next best round. That went by how much the win chance moved, so one kill late in a close round came before two in a lost one. The note above that these matches "have no better one" was wrong for about half of them.

Now, when the next best round is one ordinary kill, the order is: more than one thing done in a round that was won (kills, a plant, a defuse); one kill that ended the round or moved it by 28 points; two or more kills in a lost round; then the rest as before. Films that name a mistake (187) stay as they are.
| | Before | Now |
| --- | --- | --- |
| Second halves the film itself calls thin, of 412 films | 53 | 37 (6 of them a kill with a plant or defuse) |

25 films show another round. Two fresh judges compared the old and the new second half by the coach's words, without the praise and without knowing which was which:
- First version, 34 pairs: two or more kills were preferred over one ordinary kill (33 votes of 44), and single kills "with a story" (answering for a teammate, first of the round, a headshot) were not (3 of 24 votes). That part was taken out, and the order above made from these verdicts.
- Final version, 11 pairs no judge had seen: the new one preferred in 8, the old one in 3, both judges the same each time. The three are a last enemy cleaned up by three to five players. They still called the new half weak in 10 of 22 votes, the old one in 11: what is left in these matches is often ordinary too.

Checked on the 30 films planned again: no false sentence, all 100 kills and 19 deaths shown, no picture in a wall or smoke. Lies put into 120 films: 13,992 of 14,159 caught. Workspace tests: 621 passed. Two films of the owner's (both Nuke) were drawn and sent; only stills were looked at.

## What the film shows is the player's choice, 2 January 2027
The owner prefers films about mistakes to films with two good rounds, and asked for a choice. The app has one beside Make Film, remembered for the next match, and the program takes `--show mistakes|good|both`:
- **Mistakes** (where the app starts): the two most costly clear mistakes, the worse one last and the advice about it. The second has to have cost at least 0.04 (chance lost, times blame): of 61 players with two clear ones, 14 had only such a trifle. Without two, the film opens with the one mistake, or else the death that cost most, told gently and titled "the one that hurt", and ends on the best round.
- **Good rounds**: the two best rounds, nothing about deaths.
- **Both**: as before. 60 films planned again are the same but for the timings. One more, planned later, has another title: where the coach blames nobody it says "one that hurt", no longer "the one to fix".

Of the 412 practice films, 47 would show two mistakes, 135 one and a good round, about 48 a small thing told gently, and 182 a death nobody is to blame for, or none: the rules find nothing in those.

Checked: 200 films of mistakes and 110 of good rounds without a sentence the match contradicts; 58 of the first kind (101,838 pictures) with no camera in a wall, every kill and death shown and the player hidden for 3 pictures; 5,218 of 5,298 lies caught, most of the others win chances. Made with the button in the app, on a copy of the owner's data. The checkers now take each mistake of a film by itself.

The owner saw two films of mistakes from their own practice matches, two mistakes in each, and called all four real. The rules stay as they are. That is two second mistakes, seen by the player, and no match was new; what judges say is below. Two findings of the fairness check stand (a bomb ticking against the player, a round won anyway). So do five films that tell two kills alike and one that hardly moves for 4.9 s.

A grenade is named once it is in hand, 2 January 2027: the edit starts the last words before a death early, so that the picture doesn't stand still, and so 12 of 42 sentences about a grenade came before the grenade, by up to a second of the round. Now `edit.rs` starts them only so early that the word falls after it, and `timely.rs` checks it: 42 of 42. Of 100 films planned again 13 changed, all with such a sentence, and nothing else did. Two of them lose a remark beside it, because the picture would have stood still for over 4 seconds. In one the player is out of the picture for 19 pictures. The checkers found nothing new, and no camera in a wall.

The knife waits in the same way since later that day: 3 of 25 sentences named it too early, now none does. Of the same 100 films those three changed and no other; none lost a sentence, and in none is the player hidden.

## Are the second mistakes real? 2 January 2027
All 47 films of the 412 practice films that tell two mistakes, planned with the newest program. Four fresh judges who had built nothing read the coach's words beside measurements from the recording; each mistake was read by two. First and second mistakes were mixed, without the sentence that gives away which is which, and no judge had both of one film.

| | right | partly | wrong |
|---|---|---|---|
| The second mistakes, 94 votes | 51 (54%) | 42 | 1 |
| The worst mistakes of the same films, 94 votes | 60 (64%) | 33 | 1 |

Both judges call 23 of the 47 second mistakes right, and 28 of the 47 worst ones. They agree with each other on 83 of 94. The difference between 54% and 64% may be chance: 47 films are too few to tell. In the 38 films no rule was learned from, it is 57% and 64%.

Going ahead alone with more players is the surest kind (10 of 12 votes for the second ones). The weakest is going back to the enemy who had just hit them: 1 of 8 votes, but only 4 mistakes. A grenade in hand is often a normal moment to throw one. The other complaints are the known ones: the enemy came to the player, still in the same fight, distance to teammates that wasn't the reason. One sheet counts "three against two" when it was two against two at the death: true when the player set off.

No rule was changed: the owner saw these scores and keeps all second mistakes. The judges read words and numbers, they did not see the films, and these are practice matches, not new ones.

## What a code review found, 2 January 2027
Six bugs, all fixed, each a rare case:
- A bomb defused in the last half second was told as an explosion.
- A longer game that was given up before a restart took the place of the real match, in reports too. Now an earlier game counts only if it was played to its end, or if no round came after it.
- The title said "to fix" when the coach had nothing left to say against the player. The script now decides the title. With two mistakes, one of them nobody's fault, it says "two rounds that hurt".
- Taking out a remark at a bad moment could take out other lines too.
- The 9:16 choice in the app jumped back to 16:9 when Sync was done.
- The licence of the film's font was missing from the notices.

All 628 tests pass. The same 99 films planned again are the same as before, so none of these cases is among them: the first three are shown by new unit tests only, on made-up rounds. The fourth has no test of its own. The choice of 9:16 was seen to stay in the app when the page loads anew, and the notices now have the font's licence.

## Next
1. A seventh exam, on new recordings of the owner's: only that shows whether the false sentences are gone and the coach is fairer.
2. Second rounds in matches with nothing but single kills: several short moments instead of one would need a new kind of scene. Clear mistakes are still passed over in many films; more rules from the same matches are unlikely to help.
3. The button on Windows. The setup made on GitHub from `d0f0125` installs and the app starts there; no film has been made on a real Windows PC.
4. Viewers.

## Needed from the owner
Help finding 20 viewers, and a test on a normal Windows PC.

## Rules
- `seal.py` says which demos may be opened: `dev` for builders, `sealed` for the examiner only. No sealed one has been opened. A Cache match among the `dev` ones is the grenade finder's exam: drop it unread once the header names the map (`fetch.py` does).
- Never commit demos, player names, account IDs, Valve's map files, voices or films.

## Making it again
Data lives outside the repository and went with the cloud machine. `~/film/demos`: the two Mirage matches of awpy-fixtures, and `fetch.py dev 8 ~/film/demos`. `~/film/maps`: `geometry.zip` of awpy-data's release 2000955. Then `cargo run --release -p cs2-film --example film -- --help`; the voice is downloaded at first use, and the build needs cmake and nasm. `prem-track-trainer film` draws on the graphics card.

The checkers need Python with demoparser2 0.42, numpy, pandas, pyarrow and numba. `all.py` plans the films of a whole folder of demos, without drawing, and runs every checker over them.
