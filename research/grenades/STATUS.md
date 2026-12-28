# Where this stands

28 December 2026. The goal, its finish line and the rules are in `EXAM.md`; the flight's rules in `PHYSICS.md`; what may be opened in `seal.py`.

## Done
- **Sealed set:** 103 demos, 9,806 smokes, at least 529 a map. Held by an examiner who builds nothing.
- **Shapes:** `crates/throws` reads the full collision data of all seven maps from the installed CS2 in under a second (Inferno: 4 s with its tree).
- **Reader:** `crates/analysis/src/throws.rs` and `examples/throw_dump.rs`, everything a demo has on a throw.
- **Flight from the recorded release** (development demos, smokes that came to rest, within 20 units): Mirage 97.7%, Dust2 98.2%, Nuke 98.1%, Ancient 97.7%, Anubis 98.5%, Inferno 96.6%. Median error 0.02 units.

- **From the aim** (`release.rs`, `examples/from_aim.rs`), same demos: Mirage 97.1%, Dust2 98.0%, Nuke 97.9%, Anubis 98.5%, Ancient 96.8%, Inferno 96.4%. Not the exam: the rules were found on these demos.
- **Search** (`search.rs`, `spots.rs`, `examples/find.rs`): 65,000 smokes a second per core. Mirage, ten ways of throwing. First run: 184 of 198 repeated smokes of the development demos and 835 of 878 single ones found, in a list of 21 million throws. The misses stood on ledges or needed a finer net; both are changed since.
- **Smoke shape** (`smoke.rs`): agrees with real smokes on 96.4% of sight lines (a ball of 140: 94.7%).
- **Page:** a private artifact, "Grenade finder" (https://claude.ai/artifact/CY4y4AJ9iEt6SyZVnoo3dP), Mirage smokes with ten test throws. The owner's marks are in its database, collection `tests`. Its files are made by scripts (`pick.py`, `meta.py`, `floor.py`), kept in `page/` here.

## Running
Players, fires, doors and molotovs (notes will be in `notes/world.md`); a sceptic (`notes/sceptic.md`); the examiner makes the list of pro throws.

## Next
The other maps, flashes and fires in the search, the exam, the app.

## Things to know
- **Data** is in `~/.cache/prem-track-grenades/`: `dev/` demos, `dumps1/` throws, `exam/` (examiner only), `csgo` (link to the game's folder), `bin/` scripts, `dev-list.tsv` (private).
- **Map versions** (from the checksums in awpy-data's releases since July 2026): Dust2, Nuke, Anubis unchanged. Ancient and Mirage changed on 23 September, Mirage, Inferno and Cache on 17 December, Inferno also on 24 November, Cache also on 4 August, 10 and 23 September.
- KEDevO/CounterQuant-CS2-Demos can't be reached (HTTP 401, not listed): not used.
- `ANALYSIS_VERSION` is 22.
