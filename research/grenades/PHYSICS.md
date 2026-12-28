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
