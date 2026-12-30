# The exam

Written on 28 December 2026, before any sealed throw was simulated. Only the examiner opens the sealed demos (`seal.py`), once per release candidate, a commit. Every opening goes into the table at the end, whatever the result.

## Landing
- **Start:** the thrower's recorded position, movement, view and buttons (`state`, `commands`, `steps`, `moments` up to the release). Never the projectile's own fields, such as `m_vInitialPosition`.
- **Truth:** the place of the `smokegrenade_detonate` event. Error: the straight distance in 3D.
- **Who counts:** every smoke that came to rest and whose thrower's commands are in the demo. A smoke that a fire set off never came to rest: reported apart. Smokes that touched a player count. Grenades that a dying player dropped are not throws (no throw time, or one that never came): counted apart, decided on 28 December 2026 before any sealed throw was simulated. Smokes left out for missing data are counted in the report.
- **What the simulation may know of the world:** doors, breakables, players and fires as they were at the time.
- **Pass, for each map alone:** 95% within 20 units. The table also gives the 95% range from drawing whole matches again 4,000 times, the share within 5 units, the median, the result for matches on the map's current version, and the result without knowing players and fires.
- **Apart:** flashes and HE (place of going off, 20 units), molotovs and incendiaries (where the bottle bursts, on the ground or in the air, 20 units; not where the game then puts the fire, up to 35 units away).
- **Cache** is the map nothing is tuned on.

- **Also reported** (added on 28 December 2026 after a sceptic's review of the development results, before any sealed throw was simulated): the share with smokes in fires counted in, and the share from the recipe alone (`lx,ly,lz` of `from_aim`: standing place, technique and aim, without the recorded speed and eye height), by technique, within 20 and 40 units.

## Discovery
- **Known pro throws:** smokes, flashes and fires of the sealed CAC 2026 matches, grouped by technique, standing spot (within 48 units) and landing (within 48 units). A group thrown in at least two rounds is a known throw. The examiner makes the list.
- **Found:** the search's own list for the map, made without any pro throw, has one with the same technique, standing within 64 units and landing within 40 units of the group's middle. Technique: standing, crouching, walking or running, jumping, by the thrower's movement at release; and the throw strength (left, both, right).
- **Also reported** (added with the same review, because the full list holds tens of millions of throws): the chance level, which is how often the same rule finds another real landing 150 to 400 units away from the same place; the share whose aim is also within 3 and 1.5 degrees of the real one; and the share found in the list a user is shown on the page. A pass on the full list alone only says that the search can do the throw, not that it would suggest it.
- **Two shown lists** (added on 28 December 2026 before any list was compared with sealed throws): `shown/MAP-KIND.bin`, chosen without any place seen in a demo, and `shown/MAP-KIND-page.bin`, the same with the throws that development demos have in two rounds or more, also those the search itself doesn't have, at the players' own place (its places are in `shown/MAP-KIND-page.spots`; there `way` 10 is a jump throw with the right button and 11 one with both, which the search doesn't try). The second is what the page shows; only the first can count as found by the search.
- **Changed since part 1**, also before: the search keeps flashes up to 1,100 units above the ground instead of 200, and no longer measures how exact a hopeless throw is. Flight and release are the same as at 0c96e13.
- **More ways on Ancient, for flashes only** (added on 29 December 2026 at the owner's wish, before the discovery test was opened): jump throws with the right button and with both, short and full forward runs with both, and the running jump throw with the right button. The same day also full runs with only the left or only the right key, with each button, and running jump throws with the right button and two keys (forward and left, forward and right). They are 10 to 22 in the lists: `search::WAYS`, then `search::MORE`. Chosen after seeing which flashes of Ancient's development demos were missing. The exam reports Ancient's flashes with and without them. No other list has them, except as players' own throws in the `-page` lists.
- **A run counts whatever its direction:** the rule for "found" asks for the technique, the place and the landing. Players also run sideways, up to 100 degrees off their aim, which the search only does for Ancient's flashes; it can be credited with such a throw for another one that runs forward. So the exam also reports, for throws on the move, how many the players made within 25 degrees of straight ahead, and the share found of those.
- **Settled before the opening** (29 December 2026): a group is on the move if most of its throws are, for jumps faster than 40 units a second along the ground; it goes straight ahead if most of those go within 25 degrees of the aim. A run's list entry only has the height of its start, so the standing place may be 96 units higher or lower. The examiner's script is frozen with the hash f1d7ee392e27.
- **The shown flash lists** use bigger landing places than those of smokes and fires (128 units instead of 64), set before the opening: a flash goes off anywhere in the air, and the lists were too big for a page.
- **The `-page` lists were corrected before the opening** (29 December 2026): about one in five throws marked as thrown by players had an aim more than 5 degrees off theirs, so it was another throw between the same places. Those are no longer marked, and the players' own throw is added where it works as a recipe. A first go-ahead for the lists before that (540be30) came to nothing: the examiner's command failed before the script started, and no list was compared. The whole lists are the same, and so are the shown lists without players' throws, but for one of Anubis's 191,548 flashes, where two had the same score.
- **Ranges:** the 95% range from drawing whole matches again, and the missed smokes by way of throwing, come from the examiner's `ranges.py` (hash 36ad291f3617), written before the opening. It uses the frozen script's own rule.
- **Pass:** 90% of the known smokes on each map. Flashes and fires apart. Single pro throws are reported too.
- Cache has no pro demos: no discovery result there.

## Usefulness
- **Shape:** against the real smoke volumes in sealed demos: of the sight lines between places players stand, the share on which the model and the real smoke agree, and separately of those the real smoke blocks and of those it leaves open.
- **Also reported:** balanced accuracy, and the same for the best-sized ball and for calling nothing blocked.
- **Real rounds:** of the moments in which a player died, the share of lines the model calls blocked. It has to be far below the share of all lines near the smoke.

## In the game
The owner throws 50 suggested line-ups; 45 have to land within 40 units of the promised place, judged in the game. Drawn on 29 December 2026 before any was thrown: for ten random landing places on each of the five maps that pass, the smoke the page puts first there (`page/meta.py`, in commit 3ea72c8). 41 are thrown standing, 7 are jump throws, 2 are full runs. Smokes only: where a flash or a bottle goes off is hard to judge by eye.

## Openings
The commits 540be30 and 9759800 were edd8517 and e1567f2 when the set was opened. Before the branch was made public, three files learned from demos without a clear licence were taken out of its history, which changed nothing else.

| Date | Commit | Result |
| --- | --- | --- |
| 2026-12-28 | 0c96e13 | Part 1 of 2. Landing within 20 units: Ancient 98.8%, Anubis 99.4, Cache 99.2, Dust2 99.4, Inferno 99.4, Mirage 99.2, Nuke 99.4: pass on all seven. Smoke shape: agrees on 96.7% of lines (balanced 94.3); best-sized ball 96.2 (94.5). Deaths near a smoke that the model calls blocked: 15.9%, all lines near a smoke: 22.3%. Discovery to follow. |
| 2026-12-29 | 540be30 | Never ran: the examiner's command failed before the script started. Nothing was compared. |
| 2026-12-29 | 9759800 | Part 2 of 2, discovery (scripts f1d7ee392e27, ranges.py 36ad291f3617). Known pro smokes in the whole list: Ancient 93.9%, Anubis 91.3, Dust2 96.4, Inferno 90.6, Nuke 97.5: pass. **Mirage 88.6: fail** (101 of 114, 103 needed). Cache not tested, no pro throws. |

### Release candidate 1, part 1, in full
| Map | Smokes (matches) | Within 20, % | 95% range | Bare map | With smokes in fires | Current version (n) | Flashes | HE | Fires |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Ancient | 1262 (12) | 98.8 | 97.9-99.8 | 97.3 | 97.3 | 100.0 (314) | 99.6 | 99.5 | 99.3 |
| Anubis | 631 (8) | 99.4 | 98.6-99.9 | 97.8 | 99.1 | 99.3 (434) | 100.0 | 100.0 | 99.6 |
| Cache | 514 (6) | 99.2 | 97.9-100 | 96.9 | 98.7 | 100.0 (163) | 99.8 | 100.0 | 100.0 |
| Dust2 | 2319 (30) | 99.4 | 99.0-99.6 | 97.6 | 98.8 | 99.3 (1535) | 99.8 | 99.8 | 99.7 |
| Inferno | 1899 (20) | 99.4 | 99.1-99.7 | 96.3 | 99.1 | one match only | 99.7 | 99.7 | 99.5 |
| Mirage | 1696 (19) | 99.2 | 98.6-99.6 | 97.3 | 98.7 | 100.0 (196) | 99.7 | 99.5 | 99.9 |
| Nuke | 869 (8) | 99.4 | 99.0-99.9 | 97.0 | 98.7 | 100.0 (150) | 100.0 | 100.0 | 99.6 |

- "Bare map" knows no players, fires, doors or glass. With the projectile's own fields removed from the dumps all 34,983 landings stay the same.
- From the recipe alone (place, way of throwing, aim), within 40 units: standing 97.0% (1,783), crouched 98.0 (102), jump throw 97.1 (1,421), running 88.0 (607), run and jump 83.7 (178), walking 77.4 (84). Fewer than half of the smokes follow such a recipe.
- Fires: the truth is the program's own reading of where the bottle burst. The examiner's, from the height of the fire, gives 89.3 to 98.4%; it goes wrong where the game moves the fire.
- **Usefulness is not met as written.** 15.9% of the deaths near a smoke are called blocked against 22.3% of all lines, which is not "far below". The real smoke gives 17.3%: players do die through smoke. Of the deaths the game doesn't call through smoke, the model calls 0.4% blocked. No number was set beforehand, and none is set now.

### Release candidate 1, part 2, in full
Known throws found in the whole list. "Chance": the same rule for another real landing 150 to 400 units away. Range: 95%, throws taken as independent / whole matches drawn again.

| Map | Smokes | Range | Chance | Aim within 3 / 1.5 | Fires (chance) | Flashes (chance) |
| --- | --- | --- | --- | --- | --- | --- |
| Ancient | 93 of 99, 93.9% | 87-97 / 91-97 | 77.4 | 80.8 / 65.7 | 72 of 93, 77.4% (59.3) | 64 of 68, 94.1% (45.5) |
| Anubis | 21 of 23, 91.3% | 73-98 / two matches only | 82.7 | 73.9 / 65.2 | 16 of 22, 72.7% (33.7) | 8 of 11, 72.7% (31.5) |
| Dust2 | 80 of 83, 96.4% | 90-99 / 94-99 | 83.6 | 91.6 / 77.1 | 72 of 81, 88.9% (67.1) | 68 of 75, 90.7% (41.5) |
| Inferno | 96 of 106, 90.6% | 84-95 / 88-94 | 81.7 | 82.1 / 70.8 | 97 of 104, 93.3% (65.7) | 79 of 89, 88.8% (37.2) |
| **Mirage** | 101 of 114, 88.6% | 82-93 / 85-92 | 75.0 | 81.6 / 73.7 | 51 of 59, 86.4% (58.8) | 65 of 78, 83.3% (40.3) |
| Nuke | 78 of 80, 97.5% | 91-99 / 94-100 | 75.7 | 92.5 / 87.5 | 53 of 65, 81.5% (44.6) | 48 of 48, 100% (38.1) |

- All maps: smokes 469 of 505 (92.9%), fires 361 of 424 (85.1%), flashes 332 of 369 (90.0%).
- **A pass is weak evidence for smokes:** the lists are so dense that three quarters or more are reached by chance. One smoke fewer would have failed Inferno or Anubis, two more would have passed Mirage.
- **The lists a user sees** hold far less: of the known smokes 15.2% without and 31.9% with the throws of the development demos (fires 24.3 and 32.3, flashes 9.5 and 17.9). On the development demos themselves the second figure is far higher, because those throws come from there: not a hit rate.
- **Thrown in one round only:** smokes 88.8% (Anubis) to 94.8, fires 90.5 to 96.3, flashes 72.5 to 84.5.
- **On the move:** nearly all go straight ahead (smokes 203 of 212, fires 360 of 369, flashes 215 of 223). Found of the flashes: 90.2% of those straight ahead, 3 of 8 of the others.
- **Ancient's flashes** with the usual ways only: 61 of 68, 89.7%.
- **Missed smokes, all maps:** 36 of 505. 30 are jump throws. By button: 23 of the 27 with both, 11 of 471 with the left, 2 of 7 with the right. The search has both buttons only from a standstill. The development demos show the same gap (8 of 10): a next release candidate has to be built on those.
- **This set has now been used.** A second candidate made after these counts gets a less independent test.
