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

## Discovery
- **Known pro throws:** smokes, flashes and fires of the sealed CAC 2026 matches, grouped by technique, standing spot (within 48 units) and landing (within 48 units). A group thrown in at least two rounds is a known throw. The examiner makes the list.
- **Found:** the search's own list for the map, made without any pro throw, has one with the same technique, standing within 64 units and landing within 40 units of the group's middle. Technique: standing, crouching, walking or running, jumping, by the thrower's movement at release; and the throw strength (left, both, right).
- **Pass:** 90% of the known smokes on each map. Flashes and fires apart. Single pro throws are reported too.
- Cache has no pro demos: no discovery result there.

## Usefulness
- **Shape:** against the real smoke volumes in sealed demos: of the sight lines between places players stand, the share on which the model and the real smoke agree, and separately of those the real smoke blocks and of those it leaves open.
- **Real rounds:** of the moments in which a player died, the share of lines the model calls blocked. It has to be far below the share of all lines near the smoke.

## In the game
The owner throws 50 suggested line-ups; 45 have to land within 40 units of the promised place, judged in the game.

## Openings
| Date | Commit | Result |
| --- | --- | --- |
