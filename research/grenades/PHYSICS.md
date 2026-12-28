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
| Corners | one bounce per half tick; what is met on the way out waits for the next half | |
| First tick | one whole step from `m_vInitialPosition` with `m_vInitialVelocity` | error 0.015 units median |
| Flash, HE | go off 104 ticks after the release | every one |
| Molotov | on ground, or in the air after 129 ticks (being checked) | |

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
