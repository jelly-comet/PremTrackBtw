# Engine trial: do player positions help predict who wins the round?

**Answer: yes, a little, now measurably.** With 514 training matches, positions improve the forecast on 174 unseen matches by 0.0064 log loss (95% range 0.0042 to 0.0084). That is about a tenth of the total improvement over the app's formula (0.066); health, gear, utility and clock give the rest (0.059).
**"Better move" advice is not proven.** Team shapes the model likes do go with more wins on T side, but *changing* towards such a shape within 10 s showed no clear link with winning.

## Setup
- Data: 779 of ESTA's 1,558 matches (pro CS:GO, CC BY-SA 4.0, github.com/pnxenopoulos/esta), picked by file-name hash.
- Split by event, from names only: 514 train (12 event groups), 91 to decide when to stop training (4), 174 held out (4 groups: IEM Fall 2021 Europe, BLAST Premier Fall 2021, IEM Katowice 2022, DreamHack Masters Spring 2021).
- Held out: 203,570 states, one every 2 s; about 40% are 5v5 with no bomb down.
- 95% ranges resample whole series (127 of them), since maps of one series are related.
- Position inputs: sorted distances to both bomb sites, nearest enemy, nearest teammate and bomb; spread; team centre; players near each site; where each player looks relative to the nearest enemy; how many are spotted; share of the map (and of each site) closer to one team, in a straight line.

## Results on held-out matches (log loss: lower is better; AUC: higher is better)
| Model | Log loss | AUC | 5v5 no bomb: log loss | 5v5 no bomb: AUC |
| --- | --- | --- | --- | --- |
| App's formula today | 0.5153 | 0.7924 | 0.6910 | 0.5000 |
| Trees, no positions | 0.4559 | 0.8544 | 0.5959 | 0.7117 |
| Trees + full positions | **0.4495** | **0.8587** | **0.5924** | **0.7207** |
| Small network, no positions | 0.4672 | 0.8521 | 0.6073 | 0.7077 |
| Small network + positions | 0.4614 | 0.8548 | 0.6023 | 0.7116 |

| Gain from positions | All states (95% range) | 5v5 no bomb (95% range) |
| --- | --- | --- |
| Trees, 514 matches | 0.0064 (0.0042 to 0.0084) | 0.0035 (0.0006 to 0.0065) |
| Network, 514 matches | 0.0059 (0.0032 to 0.0086) | 0.0050 (0.0014 to 0.0086) |
| Trees, 91 matches | 0.0023 (-0.0002 to 0.0047) | -0.0026 (-0.0073 to 0.0019) |

- Two different model types agree, and the network's gain is positive in all 7 held-out event names.
- The last row explains the first test: about 90 matches are too few to see it. The gain grew with data; whether it keeps growing is unknown.
- AUC gain from positions (trees): 0.0025 to 0.0062 overall, 0.0037 to 0.0149 in 5v5 (60 resamples only, so rough).

## Better moves, smallest form: association only
Held-out 5v5 states with no bomb down, 15-90 s into the round (46,083 states, 3,462 rounds). A model that sees only one team's own positions, plus the no-position inputs, scores that team's shape. Within the same map, 20 s window and baseline win chance, the best-liked third is compared with the least-liked third.

| | T side | CT side |
| --- | --- | --- |
| Rounds won, liked v disliked shape | 49.2% v 42.5% | 55.3% v 53.3% |
| Gap beyond the no-position forecast, points | **8.4 (4.8 to 12.2)** | 2.5 (-0.8 to 6.1) |
| Same, within one team, side and match half | 9.3 (5.9 to 13.0) | 3.4 (0.0 to 6.8) |
| Shape got better v worse over the next 10 s, wins beyond the full forecast | 1.8 (-0.5 to 4.1) | -0.2 (-2.1 to 1.6) |

- On T side the gap survives comparing a team with itself, so it is not just "better teams stand better".
- It is still not cause: a good shape can be the *result* of information or an opening already won. The 10 s test is closest to "make this move", and it is not clear of zero on either side. It also only includes rounds still 5v5 after 10 s.
- CT-only positions did not improve the overall forecast (0.4559 with and without); T-only did (0.4530).

## Go / no-go
- **Evaluation bar: go.** It beats today's formula clearly, most of all in 5v5, where the app shows one number.
- **"Better move": not yet.** Show "teams in this kind of position won more often", not "you should have moved here". Next: all 1,558 matches, real sight lines and walking distance, then the 10 s test again.

## Limits
- Pro CS:GO, not CS2 near 15,000 rating, where the app's formula was fitted. A shipped model needs CS2 data.
- No real sight lines or walking distances; per-map models were not run (map is an input instead).
- An early trial on 152 matches, 33 of them from the held-out events, was seen before the full run. Afterwards tree settings were changed once, for speed only, before any full-run tree result with positions was seen. The held-out score chose nothing.
- To save time the 514-match trees trained on one state per 8 s, the 91-match ones on one per 4 s.
- The network's percentages are less well calibrated (average error 4.5 to 5.1 points, against 1.4 to 1.5 for the trees).

## Running it again
`matches.txt` lists the 779 matches used, as paths under `https://raw.githubusercontent.com/pnxenopoulos/esta/main/data/` (add `.json.xz`). Python needs numpy, orjson, scikit-learn, lightgbm, jax and optax.

```
python extract.py RAW_DIR NPZ_DIR STOP_TIME   # STOP_TIME: unix time to stop at
python feat.py NPZ_DIR feat.npz               # inputs, and the split by event
python net.py feat.npz SECONDS                # small network
python fit2.py feat.npz THREADS               # trees, and the results table (fit_all.txt)
python moves.py feat.npz                      # liked shapes against wins (moves.txt)
python export.py feat.npz RAW_DIR OUT_DIR TMP_DIR   # sample rounds as JSON
```

This is quick trial code, kept as a record and a baseline to beat, not as a design to follow. The four test events have been looked at: use them for development and seal new ones.
