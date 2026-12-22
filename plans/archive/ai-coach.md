# AI coach: more from the local model

Today the model writes one match's review and drafts the Coaching profile.
This adds six things, in this order, each usable on its own. The rule stays
the same throughout: the app does the counting and gives the model finished
facts; the model picks what matters and says it. Every answer follows a JSON
schema, and numbers that aren't in the facts are flagged.

## 1. Better facts for match reviews
- Each death says what it cost: the team's chance to win the round before and
  after it. The kills that swung rounds most are listed too.
- Rounds carry your buy mistakes; clutches are listed round by round.
- Done when: `review --facts` shows them, and a new review uses them.

## 2. Coach report over your last matches
- `habits`: facts over several matches (sides, how and where you die with
  example rounds, costliest deaths, economy, duels), filtered by map.
- `prem-track-btw coach`, and a report on the Coaching tab: up to three
  priorities, each with example rounds that open in the 2D replay.
- Saved per player, model and number of matches; says how many matches are
  newer than it.

## 3. Goals
- A priority can be tracked as a goal. Each has one measure the app can
  compute (a tracked metric, a way of dying, buy mistakes).
- The app compares the matches since with those before; the verdict is the
  app's, never the model's, and only after 5 matches.
- Goals go into match reviews, reports and answers. At most 3 at a time.

## 4. Explain a round
- The replay gets an Explain button: what happened, the turning point (click
  to jump there), what you could have done.
- Built from the demo: everyone's places over time, kills with the win chance,
  grenades, the bomb. What the player couldn't see is marked as such.

## 5. Map briefing
- On the Maps tab and as `prem-track-btw brief <map>`: half a page for T and
  CT from your matches there, your spots and the map guide. Written ahead of
  playing and saved.

## 6. Ask your coach
- `prem-track-btw ask "…"` and on the Coaching tab. The model first picks
  from a fixed list of lookups, the app runs them, the model answers from
  what they gave. No SQL from the model.

## Decisions
| Decision | Chosen | Why |
| --- | --- | --- |
| Storage | One `ai_texts` table for reports, rounds, briefings; `goals` | Same shape for all; `reviews` stays as it is |
| Where | Coaching tab gets Report / Ask / Profile views; Maps; replay | No new sidebar tabs |
| Chat | Two one-shot JSON answers per question | No conversation mode needed in the engine |
| Match numbers | 1 = your newest, as `history` counts | The model never sees database IDs |
| Automatic runs | None | Uses the graphics card; you may be playing |

## Always / Never
- Always: other players without names in anything the model reads.
- Never: let the model compute, judge progress, or write SQL.

## Progress
| Part | Status |
| --- | --- |
| 1 | done: win chance per death, your swing, buy mistakes, clutches, best moments |
| 2 | done: `coach`, Coaching → Report |
| 3 | done: `goals`, tracked from the report |
| 4 | done: `explain`, Explain in the replay |
| 5 | done: `brief`, Maps |
| 6 | done: `ask`, Coaching → Ask |
