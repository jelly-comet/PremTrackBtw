# Where this stands

28 December 2026. The goal, its finish line and the rules are in `EXAM.md`; the flight's rules in `PHYSICS.md`; what may be opened in `seal.py`.

## Done
- **Sealed set:** 103 demos, 9,806 smokes, at least 529 a map. Held by an examiner who builds nothing.
- **Shapes:** `crates/throws` reads the full collision data of all seven maps from the installed CS2 in under a second (Inferno: 4 s with its tree).
- **Reader:** `crates/analysis/src/throws.rs` and `examples/throw_dump.rs`, everything a demo has on a throw.
- **Flight from the recorded release** (development demos, smokes that came to rest, within 20 units): Mirage 97.7%, Dust2 98.2%, Nuke 98.1%, Ancient 97.7%, Anubis 98.5%, Inferno 96.6%. Median error 0.02 units.

## Next
Release from the aim, players and fires in the way, search, smoke shape, the page, then the exam.

## Things to know
- **Data** is in `~/.cache/prem-track-grenades/`: `dev/` demos, `dumps1/` throws, `exam/` (examiner only), `csgo` (link to the game's folder), `bin/` scripts, `dev-list.tsv` (private).
- **Map versions** (from the checksums in awpy-data's releases since July 2026): Dust2, Nuke, Anubis unchanged. Ancient and Mirage changed on 23 September, Mirage, Inferno and Cache on 17 December, Inferno also on 24 November, Cache also on 4 August, 10 and 23 September.
- KEDevO/CounterQuant-CS2-Demos can't be reached (HTTP 401, not listed): not used.
- `ANALYSIS_VERSION` is 22.
