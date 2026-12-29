# How a grenade flies in CS2, as measured

Every number here was measured in development demos (101 demos, six maps, December 2026; Cache was left out). Demos hold a flying grenade's position to 1/32 unit, its speed to 1/64 and its number of bounces on every tick, so each rule was tested one tick at a time and then over whole flights.

| Rule | Value | How it was measured |
| --- | --- | --- |
| Fall | 320 units/s², nothing else in the air | every free tick lowers the speed by exactly 5 |
| Steps | two halves of a 1/64 s tick. Each lowers the speed by 2.5 first and moves by the average of before and after | bounces in the first and second half differ exactly by the second 2.5; whole flights drift 1 unit in 51 ticks with any other order |
| Shape | an upright box 4 units wide, stopped 1/32 before a surface | `m_vecMins`/`m_vecMaxs`; height at rest |
| Bounce | mirrored at the surface, times 0.45 | 57,000 bounces |
| Hard ground hits | leaving ground faster than about 310 units/s, with more than half of the speed upright: also times 1.5 less the upright share | 885 hits: 1.502 - 1.002 x share, median error 0.0006. The change lies between 306 and 311 |
| Rest | leaving ground slower than 20 units/s: stays where it hit | 100% below 19, 0% above 20 |
| Ground | the normal's upward part over 0.7 | |
| First tick | one whole step from `m_vInitialPosition` with `m_vInitialVelocity` | error 0.015 units median |
| Flash, HE | go off 104 ticks after the release | every one |

What stops it is what its own mask says (`m_nInteractsWith`): solid shapes, `window`, `passbullets` and `csgo_grenadeclip`; not `sky`, `playerclip` or `npcclip`. Shapes that exclude `csgo_thrown_grenade` let it through.

## Why the first trial missed
The trial kept 45% at every bounce and used the meshes made for sight lines. That model on 1,824 Mirage smokes misses 503 by over 20 units:
- 397 because hard ground hits lose more speed;
- 59 because the smoke landed in a fire, which sets it off at once;
- 6 because of surfaces the sight mesh lacks (more on Inferno, where grenades fly through 714,000 triangles that stop bullets);
- 41 are left, mostly players in the way.

## Sources
The lineup finder's PHYSICS.md (MIT) named the hard-hit rule and cites leaked code for it. Nothing was copied: the rule, its slope and both limits were measured above from demos alone, and the leaked file in that repository was not opened.

## The release: from what the player does to the grenade's first position and speed

Measured on 28,390 throws in the 101 development demos against `m_vInitialPosition` and `m_vInitialVelocity`, which the demo has as full floats. In code: `crates/throws/src/release.rs`; checked by `examples/from_aim.rs`.

| Rule | Value | How it was measured |
| --- | --- | --- |
| Way | the aim, raised by 10° x (90 - \|pitch\|) / 90 | standing throws: 0.0001° median |
| Speed | 675 x (0.3 + 0.7 x strength) | 675, 438.75 and 202.5, and every strength in between that was seen |
| Strength | left button 1, right 0, both 0.5. While the pin is out it moves to what is held by 1.3 a second; within 0.1 of a half it counts as a half | 0.419 to 0.541 throw as 0.5, 0.398 does not |
| Own movement | 1.25 times the player's velocity is added, upwards too | 14,900 running throws: 0.009 units/s median error in speed |
| Place | 16 units from the eye along the raised aim, and 12 x (1 - strength) lower | 0.0001 units |
| When | 0.1 s after the button is let go (to a fraction of a tick), in the first tick that begins after that. Place, movement, aim and eye are those at the end of that tick, not those when the button was let go | with the tick before instead: 3.3 units off |
| Eye | 64 over the feet, 46 ducked, in between while ducking (`m_vecViewOffset`) | |
| Uneven ground | the eye is lower, by about three quarters of how far the ground is below the feet's middle | exact on level ground. Elsewhere it differs with how the player got there (0.4 to 0.9): 0.1 units off in the middle, 2.6 in the worst twentieth |
| Walls | nothing within 16 units of the eye in any throw, so what happens there is unknown | builds up to 10772 pulled the hand back: 22 units forward with the grenade's box, then 6 back. Seen twice; five throws of builds from 10896 on, as close to a wall, were not pulled back |

### Jump throws
- 0.1 s (6.4 ticks) after the jump the game notes the player's place, movement and aim (`m_fStashGrenadeParameterWhen`). A jump throw starts from the note, not from where the player is when the grenade comes out.
- It counts as one if the button is let go from 0.1 s before the jump to about 0.19 s after it. A third of all jump throws were let go before the jump. If the 0.1 s are over before the note is there, the game waits another 0.1 s. Later than that it is an ordinary throw from the air.
- So the moment of letting go doesn't matter within that window. What counts is the aim 0.1 s after the jump.
- From a standstill the feet are 25.89 units up by then, rising at 218.87 (a jump starts at 298.87 and loses 800 a second).
- Keys held in the air speed the player up to 30 units/s in their direction (acceleration 12).
- The aim is that at the start of the tick with the note.

### Running up
From standing with forward held: acceleration 5.5, friction 5.2 (as if at least 80 units/s), top speed 245 with a grenade; walking 127.4, sped up as from 130. Distance is the average of the speed before and after each tick. Checked on 2,693 starts: 0.03 units/s and 0.02 units off in the middle, over up to 50 ticks.

### How exact
| Thrower | Throws | Place, units (median / 95% / 99%) | Way, degrees | Speed, units/s |
| --- | --- | --- | --- | --- |
| standing | 3,496 | 0.0001 / 0.0001 / 0.0002 | 0.0001 / 0.0002 / 0.0002 | 0.0000 / 0.0001 / 0.0001 |
| ducked, also partly | 678 | 0.0001 / 0.0001 / 0.0002 | 0.0002 / 0.0020 / 0.0039 | 0.001 / 0.017 / 0.022 |
| below 130 units/s | 4,704 | 0.0001 / 0.0001 / 0.0002 | 0.0008 / 0.0021 / 0.0041 | 0.009 / 0.020 / 0.023 |
| running | 14,891 | 0.0001 / 0.0001 / 0.0002 | 0.0006 / 0.0014 / 0.0020 | 0.009 / 0.020 / 0.024 |
| in the air, no jump throw | 116 | 0.0001 / 0.0001 / 0.0002 | 0.0004 / 0.0015 / 0.0019 | 0.004 / 0.013 / 0.017 |
| jump throw | 4,507 | 0.005 / 0.014 / 0.252 | 0.0005 / 0.0012 / 0.034 | 0.006 / 0.014 / 0.053 |

Smokes that came to rest within 20 units, from the thrower's inputs (from the recorded release): Ancient 96.9% (97.7), Anubis 98.5 (98.5), Dust2 98.1 (98.2), Inferno 96.4 (96.6), Mirage 97.2 (97.7), Nuke 97.9 (98.1). The release moves 25 of 7,120 landings by more than 20 units, 21 of them jump throws.

A third of the demos (by the hash of their name) gives the same numbers. It is not an independent check: the rules were found while looking at all demos.

### Not explained, 0.4% of throws
- 44 jump throws in newer builds, of which 29 are off by more than 1 unit/s. Most of those pressed a movement key against a wall in the air: the speed into the wall is then anywhere between none and all of what the key gives. One Mirage line-up is like that, and most of its smokes land 70 to 570 units off.
- Jump throws in the one demo of build 10680 (42 of its 99): the eye was up to 3.5 units lower.
- Thrown while hit by a bullet: the aim is off by up to 48° (9 throws, all hit within 12 ticks before). The punch is in the demo but was not worked out.
- One demo in which a player's pitch is beyond straight down (8 throws).
- **Not throws:** 44 grenades were dropped by a dying player. They have no throw time, or one that never came, and fall with the player's own speed. The exam should count them apart.

### What a player has to do
- **Stand / crouch:** stand still (crouched: all the way down), aim, let go, and keep still and on the aim for another 0.1 s.
- **Both buttons:** let go of the two within 0.07 s of each other.
- **Jump throw:** stand still, touch no movement key, aim, hold the button, jump, let go at about the same time, and keep the aim until the grenade is out.
- **Run / walk:** from the spot hold forward only, straight at the aim, for the given time, let go of the button and keep running. A tick more or less is 3.8 units at full speed.
- **Run and jump throw:** the same, then jump with forward held. The letting go is as free as for the jump throw; the moment of the jump is not.

# What a smoke covers, as measured (28 December 2026)

101 development demos, six maps (no Cache), 7,453 smokes. Code: `crates/throws/src/smoke.rs`; check: `crates/throws/examples/smoke_check.rs CSGO DUMPS LIST THREADS` (1 minute with 6 cores).

## m_VoxelFrameData
Little-endian frames, one every 7 ticks: number u16, length of the rest u16, fading u8 (1 from frame 174, 19 s), contents u8 (1 sources, 2 tiles).
- Sources (first frame only): count u8, then 8 bytes each: x, y, z, strength (5; about 8% have 0), four zeros. About 40-44, on a net of 40 units.
- Tiles: count u16, then 10 bytes each: index u16 and 64 bits, 1 = solid. A tile is 4x4x4 voxels and is sent when the smoke first gets there.
- A 0 ends the frame. All 7,453 smokes parse to the last byte.
- Grid 32x32x32, voxel 20 units, its middle exactly at `m_vSmokeDetonationPos`. Index and bits take the bits of x, y, z in turns (x lowest).
- There is NO density in it. Sources and walls are networked, the rest is simulated by server and client.

## What holds smoke back
A voxel is solid when its 20-unit box overlaps a solid shape or `window`, also shapes that let grenades or players through. Not: `passbullets`, all clips, sky, `blocksound`. Props: physics props yes, `func_brush`/`prop_dynamic` when on; doors left out (14% solid). From the map alone 99.9% of 36.5 million voxels are right.

## Model
1. From the resting place fill the 250 nearest voxels (a step up costs 1.25, down 0.6, no cutting corners).
2. Spread by up to 2.35 voxels: hides. By 3.52: the game calls a kill `thrusmoke`. At least 10 units of the line have to be inside.
Where exactly the net of sources lies jumps by a voxel between nearly equal throws (the grenade sits on a voxel corner), so nobody can predict it: two real smokes within 1.5 units of each other share 0.90 on average, a quarter of the pairs less than 0.78 (56 pairs). Predicted and real share 0.74 (median).

## Truths used
- `thrusmoke` of `player_death`: of 922 flagged kills with positions, 921 are within 400 units of a decoded smoke.
- `m_bSpottedByMask`: bit = the viewer's slot. The server looks every 32 ticks, all viewers of one target at once, so a change of the mask gives the exact tick. With a clear view and no smoke near, 5.4% are still not marked: noise that also sits in the numbers below.
- The two differ: a kill counts as through smoke with less smoke than it takes to hide somebody.

## Held-out demos (33 of 101)
The limits were set on the other 68. The model's form was looked for in all, so the exam is the clean test.

| | ball 140 | real voxels | predicted |
| --- | --- | --- | --- |
| lines between places within 400 units, agree with real | 94.7% | | 96.4% |
| of those the real smoke blocks | 96.1% | | 89.8% |
| of those it leaves open | 94.2% | | 98.7% |
| kills, agree with `thrusmoke` | 89.4% | 91.3% | 91.4% |
| of 252 through smoke | 73.8% | 79.8% | 82.5% |
| of 734 not | 94.7% | 95.2% | 94.4% |
| kills not through smoke but called hidden | 39 | 8 | 8 (1.1%) |
| server's sight, agree | 86.6% | 91.8% | 91.5% |
| of 364 not seen | 60.7% | 59.1% | 53.0% |
| of 1,988 seen | 91.3% | 97.8% | 98.5% |

By map (predicted: agree / blocked / open): Ancient 96.8/92.3/98.7, Anubis 96.8/91.0/99.0, Dust2 96.0/88.9/98.6, Inferno 96.6/93.3/98.4, Mirage 96.4/89.6/98.5, Nuke 97.0/85.9/99.3.

## Time
Nothing is hidden before tick 32 (0 of 39 deep kills flagged). From tick 32 on every one is, until about 1,300 (20 s); `UNTIL` is 1,280. After 1,344 none.

## Flash
`player_blind`'s duration is (5.359 - 0.001785 x distance) s, times 1 within 53 degrees of the view, 0.7 to 72.5, 0.4 to 101.5, else 0.2. 93% within 0.1 s, reaches 3,000 units. Some (6.5%) without a clear line are blinded too, mostly for a fifth or less.

## Fire
At most 16 flames, about 37 units apart, within 150 units of a molotov and 110 of an incendiary, for 7 s. `burns` (walkable flood on the ground): 91% of flames in the area, 85% of the area within 40 units of a flame.

## Speed
0.73 ms a smoke and 0.23 ms to look up its views, on one core: 10,000 rest places in 10 s.

## Not modelled
- HE and bullets. The server's truths don't notice them: all 78 kills through the middle of a smoke after an HE went off within 250 units of it are still flagged. What a player sees through the hole can't be read from a demo.
- Drift: the older the smoke, the less exact (AUC on kills 0.98 in the first 2 s, 0.91 at the end). Of the kills through smoke, 8% pass more than 200 units from the rest place and 3% more than 240.
- Growing (first half second) and thinning out (from 19 s) only as limits. Doors, and glass and props broken in the round.
- Several smokes together: each line is asked of each smoke alone.

## What a grenade meets on its way

Measured 28 December 2026 on two thirds of the 101 development demos (18,000 flights) and checked once on the other third (by file hash, 10,672 flights). In code: `flight.rs` (rules), `world.rs` (what is there), `replay.rs` (what was there in a demo). All of it is checked by `examples/landing.rs` (whole flights) and `examples/ticks.rs` (each tick on its own).

| Rule | Value | How it was measured |
| --- | --- | --- |
| When a surface is hit | as soon as a half tick would end within 0.025 of it. The grenade still stops 1/32 before it | between 0.022 and 0.027; ticks that don't fit: 206 without it, 119 with it |
| Second surface in the same half tick, off the ground | waits there for the next half | |
| ... off a wall | with more than half of what is left of its way to go: that rest is mirrored at full length, the speed isn't. Otherwise it waits | 137 clear cases, about 2 don't fit |
| Glass and props that break | speed times 0.4, same direction, waits for the next half tick, the thing is gone. Not counted as a bounce | all seen cases |
| Players | only enemies of the thrower, and only the first one hit. Counts when the grenade's middle is within 3 units of the player's box (32 wide, 72 tall, 54 when all the way ducked). Speed times 0.3, mirrored along the line from the middle of the player. Not counted as a bounce | 2.8 and 3.2 fit worse; the grenade at the end of the last tick, the player on the next one |
| Bottle that hit a player | has no fuse any more, only ground sets it off | 27 of 27; all others burst after exactly 129 ticks, breaking glass changes nothing |
| Bottle on the ground | bursts where it hits, on ground less steep than 30 degrees | 0.02 units off in the middle |
| Smoke in a fire | on a bounce off the map: the rest of the half tick is flown, then the first burning flame (in the game's order) counts whose line from the flame to 40 above it is within 70 units, if nothing is between the smoke and the point 40 above the flame. The smoke moves towards that flame until something stops it, flies one more half tick through everything and goes off | 91 to 98% of these smokes within 20 units, against 11% without |

No sign of dead bodies, chickens or team-mates: nothing is left in 28,000 flights that is slowed to 0.3 without an enemy there. Ladders and water were not looked at apart; no leftover pointed to them.

### Where the fire is
The fire's own place is usually right where the bottle burst. Near walls it is put into free space (up to 36 units sideways, up to 15 up), which looks random. After 129 ticks in the air there is a fire only if ground is within 128 units below. A smoke usually prevents the fire: of 93 bottles that burst on ground without one, 41 had a smoke within 130 units, of 2,973 with one only 3. Why the other 52 made no fire was not found. **So the exam has to compare the burst** (the last of the path, flown on to the ground; after 129 ticks the last of the path itself), not the fire's place: of 2,126 fires 18.5% start more than 20 units from the burst and 36% more than 5 (those after 129 ticks in the air are straight below it).

### Which entities of the map count
| Entity | |
| --- | --- |
| `func_brush` | solid, unless `StartDisabled` or `Solidity` 1 |
| `prop_dynamic` | solid, unless `StartDisabled` or `solid` 0. Breaks if its model has a `break_list` |
| `func_breakable` | breaks |
| `prop_door_rotating` | solid at its angle. A shot door turns into the models `damage1` to `damage4` named in its own, which have holes |
| `prop_physics*`, `func_clip_vphysics`, `func_button` | grenades fly through |

`world::there` says this for a fresh round, `replay::Moment` for a moment in a demo. For the search: on Nuke the doors are usually open when somebody throws. With all doors shut 14% of the real Nuke smokes miss, with none 2.4%.

### Flights from the recorded release, held-out demos
Within 20 / within 5 units, in %. "Before" is the bare map; both are compared to the same truth (for bottles the burst). Smokes that landed in a fire count.

| Map | Smokes | before | after | Flash after | HE after | Fire before | after |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Ancient | 229 | 95.2 / 92.6 | 99.1 / 99.1 | 99.6 / 99.6 | 100 / 99.5 | 98.1 / 94.4 | 99.4 / 99.4 |
| Anubis | 250 | 96.4 / 95.2 | 99.6 / 99.6 | 100 / 100 | 99.1 / 99.1 | 98.9 / 92.0 | 100 / 100 |
| Dust2 | 844 | 93.4 / 91.9 | 99.3 / 98.9 | 99.7 / 99.7 | 100 / 99.9 | 96.6 / 89.7 | 100 / 100 |
| Inferno | 451 | 91.4 / 89.8 | 99.6 / 99.1 | 99.8 / 99.8 | 99.8 / 99.3 | 95.4 / 91.9 | 100 / 99.7 |
| Mirage | 812 | 92.9 / 91.4 | 99.4 / 98.4 | 99.9 / 99.7 | 100 / 99.8 | 99.2 / 95.4 | 100 / 99.5 |
| Nuke | 260 | 92.7 / 92.3 | 99.6 / 99.6 | 99.6 / 99.6 | 99.3 / 99.3 | 97.4 / 91.0 | 100 / 100 |

These use the players, fires, doors and glass that were there. A suggested throw knows none of them: over all maps 97.6% of the smokes that came to rest are then right with the bare map (Nuke 97.6, Mirage 97.3, Inferno 96.7).

### What is still more than 20 units off: 66 of 28,415
| | |
| --- | --- |
| no single tick is wrong; the 1/32 to which positions are known decides whether an edge is met | 29 |
| both hit, but another side or edge of the thing | 17 |
| smoke in a fire: another flame, or a wall's edge between | 10 |
| both hit the same side, then differ | 4 |
| ours hits something the real one passes | 4 |
| the real one hits something ours lacks | 2 |

Builds: newest (10955) 0.1 to 0.8% of flights with a leftover, older ones up to 2.6%, but no place stands out in more than one or two old demos. Places with more than one leftover:
- Mirage (-1975, -322, -152), a thin post by a wall, all builds, 9 smokes 6 to 11 units off: not explained.
- Mirage crates and carts at x 244 to 354, y -770 to -500, z -140 to -85, all builds: about 10 flights.
- Ancient (420 to 485, -400 to -340, 250), one demo of build 10896: 3 flights.
- Dust2 (-2035, 1770, 80 to 143), builds 10896 and 10924: 3 flights.
- Inferno (139 to 155, 599, 83), build 10924: 2 flights go through a floor.
- One smoke on Anubis got wedged under a ceiling and kept 0.45 of its speed without turning round.

### For better dumps
Players on every tick instead of every 4th, and flames more often: with the usual dumps 91% of the smokes in a fire are right instead of 98%, everything else is the same to 0.2 points.
