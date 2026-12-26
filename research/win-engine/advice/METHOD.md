# Better-move advice, second try: method and pass mark

Written on 26 Dec 2026, before any result of this try was seen. Known beforehand: everything in the first try's write-up (`research/win-engine/moves/README.md` on branch `claude/project-thread-bsdfgq`), which failed. Changes after this point go in the log at the bottom, with the reason and what had been seen.

## Question
When a player makes the kind of move the engine suggests, using only what their team could have known, does their team win more rounds than when a player in the same situation does not?

This compares real rounds. It is not an experiment. A pass means "goes with more wins after what we can see is made equal", never "proven to cause wins", and the app's wording would have to say so.

## What is new
1. **Where unseen enemies probably are.** For every living enemy, a chance for each of the map's 448 cells, updated every second. It starts from where that side usually is at that time, moves the way players move, jumps to the spot when a teammate sees them, and drops the places a teammate is watching without seeing anyone.
2. **Advice averaged over guesses.** The frozen win-chance engine (3-mixed) scores each option in a number of guessed worlds, with enemies drawn from step 1. The real place, health and gear of an unseen enemy never go in. Enemies get full health, and gear worth what a side in that economy usually has, judged from rounds won and lost before.
3. **A fairer comparison.** The first try failed because followers' teams were already winning more, and because good news during the move made people follow.

## One decision
- A living player at one moment, every 8 s from 10 s after the freeze ends, bomb not down. Rounds with bots or without five a side are left out.
- **Options:** where players of that side went from that cell within the move's length in training matches, grouped to within 1.5 s of walking, each at least 3% of them, at most 7. Staying is an option when it is common. Fewer than two options: no decision.
- **Value of an option:** the engine's chance with the player there, halfway and at the end of the move, averaged over the guessed worlds. The player looks where players usually look from there, in every option alike.
- **Advice:** the best option, given only when it beats the player's average option by a margin.

Chosen by tuning, and nothing else is: the length of the move (4 or 8 s), the margin (advice on 33, 20 or 10% of decisions), and whether options are ranked by mean gain, or by mean gain divided by its spread over the worlds. That is 12 versions. The one with the highest lower end of the range in rule 5 goes on, even if none looks good.

## Who followed
- **Full move:** at the end of the move the player is at the suggested option. A player killed on the way is given the place they were heading for.
- **Set off:** judged over the first 3 s, or up to the first death of anyone if that comes sooner, so that news from a fight cannot make a follower. The player must have come closer to the suggested place by at least a third of running speed. If the advice is to stay, they must have moved less than that. Players who die later stay counted where they were.

## Making the groups equal
- **Forecast of the round:** boosted trees on everything at the start, unseen enemies included: the engine's own chance and inputs, the player's situation, the score, and **how the team did beyond the engine's forecast in the other rounds of that map**, leaving out this round, the one before and the one after.
- **Chance of following:** a second model on the same inputs, plus the suggestion, how common it is, speed towards it, and what the engine that sees everyone thinks of it.
- Followers count with weight 1 - chance, others with weight chance. Result: wins beyond forecast, followers minus others, in points. 95% range: 2,000 resamples of whole series.
- Both models are fitted in 5 folds of whole series, by hash of the series' name; a match is never scored by a model that saw its series. Rows from the open matches are added to every fold's training data. Settings and seeds are in the code.

## Matches
- The engine's forecasts are honest only on matches it did not train on, so only those are scored.
- **Tuning:** the trial's four CS:GO test events without Train (used for moves before), and the matches that only decided when the engine's training stopped.
- **Check, never used for moves, opened once per frozen version:** CAC 2026 (64 pro CS2 maps) and the engine's 125 held-out ordinary CS2 matches.
- **Final, sealed, run once by the thread that holds them:** IEM Cologne Major 2026, 120 Valve matches and a quarter of CS2CD, 431 maps in all. Only if the check passes. After that no sealed CS2 set is left unused for this question.
- Movement, options and enemy positions are learned from the engine's training matches only.

## Pass mark
All of these, on the check and again on the sealed matches, both pooled:
1. **Full move:** followers win at least **3 points** more, range above zero. The same bar as the first try.
2. **Beats the popular move:** the advice does better than always suggesting the most common option, range of the difference above zero.
3. **Random advice** shows nothing: range includes zero.
4. **The round before** shows nothing: range includes zero.
5. **Set off:** the range is above zero.
6. **Ordinary matches alone** (sealed run only, where there are enough): rule 1 at least 1.5 points and rule 5 above zero, both as plain estimates. The app is for ordinary players.

Rule 5 replaces the first try's rule 5 (every death counted as a follower), which its write-up showed no honest tool could pass, and tightens its 5b. Rule 6 is new.

If the check fails, the sealed matches are not opened and the moves stay out. Nothing is added to the pass mark or removed after seeing results.

## Checks of the test itself
- Outcomes drawn from the forecast alone: the range should miss the truth about 5 times in 100.
- With 3 points added for followers: it should find about 3.

## Is the guess of enemy positions any good?
Reported, not deciding, on tuning matches: log loss of the true cell of unseen enemies, against knowing only the side and the time.

## Also reported, not deciding
T and CT; pro and ordinary; kinds of advice; the same test with an engine that sees all ten players; balance between the groups.

## Log
- 26 Dec, before any result with outcomes was seen: the forecast takes the engine's chance as its starting point and the player's situation, but no longer the engine's 270 separate inputs. They made fitting take over 20 minutes and are already in the engine's chance.
- Same time, spelled out: the guess of enemy positions got a second part, a model that places unseen enemies one after the other in the map's 24 regions, so that a guessed world hangs together (`src/guess.rs`, `guess.py`). Log loss of the true region of unseen enemies on tuning matches: 2.570 from side and time alone, 2.447 when each enemy is followed alone, 2.303 with this model; its first pick is right in 24%, against 17%. Unseen enemies stay hard to guess.
- Same time: who follows is learned on the half of the decisions with the best advice, not on all.
- 26 Dec, **a leak found in the comparison**, check matches unopened. The first tuning run (8 s, mean gain) gave the forecast a log loss of 0.461 against the engine's 0.514, which is too good. Cause: "how the team did in the other rounds of that map" included later rounds. A map ends when a team reaches a fixed number of wins, so the score plus all other rounds nearly give this round away. Seen in that run, not to be trusted: set off +0.8, +1.2, +1.3 for advice on 33, 20, 10%; full move +1.7, +2.1, +2.2. Fixed: only rounds up to two before this one count, plus how the team did on its maps in other series, where team names are known (pro matches). Nothing else changed.
- 26 Dec, tuning done (`log/tune.txt`), check matches unopened. By the choosing rule: moves of 8 s, ranked by mean gain, advice on the top 10%. Its lower end in rule 5 is +0.589, against +0.586 for the top 20%, so the two are as good as tied. Set off +1.4 (+0.6 to +2.2), full move +2.7 (+1.6 to +3.8), the round before +1.0 (-0.1 to +2.0). Known weak spots before the check: the full move is under the bar of 3 points, the round before is close to failing, and on the 97 CS2 maps alone setting off shows nothing (-0.1, -2.4 to +2.2). An engine that sees all ten players reaches +3.9 there, so the bar sits close to what even perfect knowledge of enemy positions gives.
- The version is frozen in `frozen/` and the check is opened next, once.
- 26 Dec, **check matches opened once** with the version frozen in 9e3cedd (`log/check.txt`): **fail**. Rules 1 to 4 pass; rule 5 does not: set off +1.6 (-0.2 to +3.4). By the rule above, the sealed matches are not opened and the moves stay out. Nothing was changed afterwards.
- 26 Dec: Roman was asked whether to run the sealed test although the check failed, and chose to stop. The sealed matches stay closed for this question and the moves stay out.
- 26 Dec: the commits of this branch were rewritten without changing their files, so they have new IDs. The frozen version, 9e3cedd above and in `log/check.txt`, is now b63aada.
