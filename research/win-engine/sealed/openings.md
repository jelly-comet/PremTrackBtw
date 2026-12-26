# Openings of the sealed matches

One row per opening, written before the results are read.

| When (UTC) | Set | Engine (commit) | Why |
| --- | --- | --- | --- |
| 2026-12-26 11:12 | IEM Cologne Major 2026 (219 demos), Valve (120) and CS2CD (121) | none | Converted to the match data format with `cs2.py` at e67d975, then again at 93a31f9 after a converter bug; finally at ea74f8b, which is the version that counts. Nothing scored or looked at; only counts of converted and skipped demos were read. |
| 2026-12-26 12:09 | PGL Major Stockholm 2021 (70 maps) | better-move test, c8074ec | First and only run of the frozen better-move test. It had already failed on the open check events, so this completes the table and cannot turn it into a pass. |
