# Frozen engine 3-mixed on the sealed matches

Commit 33047d0db6bce757a315b8304df868b205c5c17e, scored once on 26 December 2026 by a thread that did not build it. Nothing was changed after seeing the results.

**The final check passes for the win chance:** in all four sets the engine beats the app's formula and its own version without player positions, with both 95% ranges above zero.

Two of the brief's stretch targets are missed, and one is met in three of the four sets:

| Target in `BRIEF.md` | Result | |
| --- | --- | --- |
| CS:GO: at least 0.065 better than the app | 0.0704 (0.0613 to 0.0800) | met |
| CS2: better than the app on 100+ unseen matches, range above zero | three sets of 105 to 213 maps | met |
| CS:GO: at least 0.010 from positions, range above zero | 0.0086 (0.0067 to 0.0108) | **missed**: above zero, but smaller |
| 5v5, bomb not down: AUC 0.75 | 0.688 to 0.720 | **missed** in every set |
| Calibration error under 0.015, also in CS2 | 0.0140, 0.0109, 0.0118; CS2CD 0.0194 | **missed** in CS2CD only |

Limits: at the ordinary-player level, the gain from positions in 5v5 is not clear of zero. The Valve demos come from one collection, so some players may also be in its training half; the matches are different. 5 pro and 7 Valve recordings could not be used, 1 pro recording was stored twice, and 16 CS2CD matches were on hostage maps.

## Pro CS:GO: PGL Major Stockholm 2021

70 maps from 40 series, 1864 rounds, 85927 moments.

| Forecast | Log loss | AUC | Calibration error | 5v5, bomb not down: log loss | AUC |
| --- | --- | --- | --- | --- | --- |
| App's formula today | 0.5196 | 0.7867 | 0.0311 | 0.6904 | 0.5000 |
| Engine without positions | 0.4578 | 0.8504 | 0.0198 | 0.5997 | 0.7028 |
| Engine | 0.4492 | 0.8563 | 0.0140 | 0.5951 | 0.7127 |

| Gain in log loss (more is better) | All moments (95% range) | 5v5, bomb not down (95% range) |
| --- | --- | --- |
| Engine over app's formula today | 0.0704 (0.0613 to 0.0800) | 0.0953 (0.0785 to 0.1122) |
| Engine without positions over app's formula today | 0.0618 (0.0528 to 0.0715) | 0.0907 (0.0736 to 0.1074) |
| Engine over engine without positions | 0.0086 (0.0067 to 0.0108) | 0.0047 (0.0028 to 0.0063) |

## Pro CS2: IEM Cologne Major 2026

213 maps from 106 series, 4222 rounds, 196036 moments.

| Forecast | Log loss | AUC | Calibration error | 5v5, bomb not down: log loss | AUC |
| --- | --- | --- | --- | --- | --- |
| App's formula today | 0.5198 | 0.7856 | 0.0278 | 0.6911 | 0.5000 |
| Engine without positions | 0.4532 | 0.8551 | 0.0121 | 0.5930 | 0.7157 |
| Engine | 0.4464 | 0.8589 | 0.0109 | 0.5898 | 0.7199 |

| Gain in log loss (more is better) | All moments (95% range) | 5v5, bomb not down (95% range) |
| --- | --- | --- |
| Engine over app's formula today | 0.0734 (0.0673 to 0.0799) | 0.1013 (0.0912 to 0.1114) |
| Engine without positions over app's formula today | 0.0666 (0.0604 to 0.0730) | 0.0981 (0.0882 to 0.1082) |
| Engine over engine without positions | 0.0069 (0.0053 to 0.0083) | 0.0032 (0.0012 to 0.0052) |

## CS2, Valve matches

113 maps from 113 series, 2317 rounds, 78533 moments.

| Forecast | Log loss | AUC | Calibration error | 5v5, bomb not down: log loss | AUC |
| --- | --- | --- | --- | --- | --- |
| App's formula today | 0.5101 | 0.8102 | 0.0108 | 0.6928 | 0.5000 |
| Engine without positions | 0.4702 | 0.8527 | 0.0115 | 0.6383 | 0.6854 |
| Engine | 0.4642 | 0.8565 | 0.0118 | 0.6364 | 0.6881 |

| Gain in log loss (more is better) | All moments (95% range) | 5v5, bomb not down (95% range) |
| --- | --- | --- |
| Engine over app's formula today | 0.0459 (0.0359 to 0.0557) | 0.0564 (0.0406 to 0.0712) |
| Engine without positions over app's formula today | 0.0399 (0.0299 to 0.0498) | 0.0545 (0.0391 to 0.0696) |
| Engine over engine without positions | 0.0060 (0.0034 to 0.0085) | 0.0019 (-0.0016 to 0.0052) |

## CS2, ordinary players: CS2CD

105 maps from 105 series, 1742 rounds, 55534 moments.

| Forecast | Log loss | AUC | Calibration error | 5v5, bomb not down: log loss | AUC |
| --- | --- | --- | --- | --- | --- |
| App's formula today | 0.5245 | 0.7969 | 0.0171 | 0.6944 | 0.5000 |
| Engine without positions | 0.4804 | 0.8437 | 0.0178 | 0.6340 | 0.6968 |
| Engine | 0.4770 | 0.8462 | 0.0194 | 0.6335 | 0.6984 |

| Gain in log loss (more is better) | All moments (95% range) | 5v5, bomb not down (95% range) |
| --- | --- | --- |
| Engine over app's formula today | 0.0474 (0.0353 to 0.0595) | 0.0610 (0.0410 to 0.0798) |
| Engine without positions over app's formula today | 0.0441 (0.0328 to 0.0548) | 0.0605 (0.0421 to 0.0790) |
| Engine over engine without positions | 0.0034 (0.0003 to 0.0064) | 0.0005 (-0.0037 to 0.0042) |
