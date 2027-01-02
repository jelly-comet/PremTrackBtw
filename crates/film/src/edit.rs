//! Fits a round's time to the words: which ticks are shown when, how fast,
//! and when each line is said.
//!
//! Every line has a tick it is about. The picture reaches that tick as the
//! line starts, so the time between two such ticks has to last as long as the
//! words said meanwhile. Walking is sped up or cut out to make it fit; when
//! the words need longer than the round gives, the picture slows down, and
//! only then stands still. Fights keep their real speed.

use std::ops::Range;

use cs2_analysis::replay::Kill;

use crate::claim::Claim;
use crate::pick::{self, Best, Mistake, Moments};
use crate::plan::{Line, Part, Plan, Scene};
use crate::take::Take;

/// A part of a round the film shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Stretch {
    pub part: Part,
    pub take: usize,
    /// The ticks that may be shown.
    pub from: i32,
    pub to: i32,
    /// The decisive ticks in it: kills, a death, a plant.
    pub keys: Vec<i32>,
}

/// The parts of the chosen rounds the film shows, in its order. Without a
/// mistake the next best round takes its place.
pub fn stretches(moments: &Moments) -> Vec<Stretch> {
    let shine = |part, best: &Best| Stretch { part, take: best.take, from: best.from, to: best.to, keys: best.beats.iter().map(|b| b.tick).collect() };
    let fell = |m: &Mistake| Stretch { part: Part::Mistake, take: m.take, from: m.from, to: m.to, keys: vec![m.death] };
    let mut out: Vec<Stretch> = moments.best.iter().map(|best| shine(Part::Best, best)).collect();
    out.extend(moments.lesser.iter().chain(&moments.mistake).map(fell));
    out.extend(moments.encore.iter().filter(|_| moments.mistake.is_none()).map(|encore| shine(Part::Mistake, encore)));
    out.sort_by_key(|stretch| stretch.take);
    out
}

pub const SHORTEST: f32 = 45.0;
pub const LONGEST: f32 = 60.0;
/// The longest the film may go without a word or a fight, in seconds.
pub const SILENCE: f32 = 1.5;

/// Film seconds per second of the round.
const FASTEST: f64 = 1.0 / 2.2;
const SLOW: f64 = 1.0 / 0.35;
const SLOWEST: f64 = 1.0 / 0.22;
/// Slower still, where the words need it: it hardly moves, but does not stop.
const CREEP: f64 = 1.0 / 0.08;
/// The first kill of the film lands after this long, in film seconds.
const BEFORE_HOOK: f64 = 0.7;
/// The ticks between two points of a scene's time.
const STEP: i32 = 2;

/// How roomy the edit is: seconds.
#[derive(Clone, Copy)]
struct Pace {
    /// A breath between two lines.
    breath: f64,
    /// Before the first line of a part, and after its last one.
    lead: f64,
    tail: f64,
    /// The kill that decides, or the hero's death, has the sound for itself
    /// this long.
    landing: f64,
}

/// Fits the film together. The lines come as the voice spoke them: `start`
/// is 0, `end` how long they last, and `words` count from the line's start.
/// Lines that name no part belong to the one before them.
pub fn plan(hero: u64, map: &str, takes: &[Take], stretches: &[Stretch], lines: Vec<Line>) -> Plan {
    plan_and_dropped(hero, map, takes, stretches, lines).0
}

/// The plan, and the lines left out because the words didn't fit into a
/// minute. The script says which can go: when it needs the rest, the film is a
/// little longer.
pub fn plan_and_dropped(hero: u64, map: &str, takes: &[Take], stretches: &[Stretch], mut lines: Vec<Line>) -> (Plan, Vec<Line>) {
    let mut dropped = vec![];
    let mut part = Part::Hook;
    for line in &mut lines {
        part = *line.part_of.get_or_insert(part);
    }
    let order = |l: &Line| match l.part_of {
        Some(Part::Hook) | None => 0,
        Some(Part::Outro) => stretches.len() + 1,
        Some(part) => stretches.iter().position(|s| (s.part, s.take) == (part, l.take)).map_or(stretches.len(), |i| i + 1),
    };
    lines.sort_by_key(order);
    loop {
        let mut shortest = None;
        for roomy in [1.0, 0.75, 0.5, 0.25, 0.0, -0.3] {
            let pace = Pace { breath: 0.18 + 0.3 * roomy, lead: 0.4 + 0.4 * roomy, tail: 0.4 + 0.4 * roomy, landing: if roomy < 0.0 { 0.62 } else { 0.66 } };
            let plan = fit(hero, map, takes, stretches, &lines, pace);
            let fits = plan.seconds <= LONGEST - 0.5;
            if fits && (roomy <= 0.0 || dead_air(&plan, takes) <= SILENCE - 0.1) {
                return (plan, dropped);
            }
            shortest = Some(plan);
        }
        match (crate::script::least_needed(&lines), shortest) {
            (Some(i), _) => dropped.push(lines.remove(i)),
            (None, Some(plan)) => return (plan, dropped),
            (None, None) => unreachable!("one pace is always tried"),
        }
    }
}

/// The film being put together.
struct Cutter<'a> {
    takes: &'a [Take],
    pace: Pace,
    hero: u64,
    plan: Plan,
    /// When the last line ends.
    said: f64,
}

/// A line, or several said in one go, and the tick shown as they start.
struct Said {
    at: i32,
    /// Whether `at` is a kill or a death: the words wait for the shots.
    fight: bool,
    /// Whether the hero dies right after: the words belong on the way there.
    last_words: bool,
    /// Film seconds between it and the words.
    pause: f64,
    lines: Vec<Line>,
}

fn fit(hero: u64, map: &str, takes: &[Take], stretches: &[Stretch], lines: &[Line], pace: Pace) -> Plan {
    let plan = Plan { hero, map: map.into(), shape: Default::default(), scenes: vec![], lines: vec![], seconds: 0.0 };
    let mut cutter = Cutter { takes, pace, hero, plan, said: 0.0 };
    let of = |part: Part| lines.iter().filter(move |l| l.part_of == Some(part)).cloned().collect::<Vec<_>>();
    let best = stretches.iter().find(|s| s.part == Part::Best).or(stretches.first());
    let hook = of(Part::Hook);
    if let Some(stretch) = stretches.iter().find(|s| s.part == Part::Hook).or(best) {
        cutter.hook(stretch, stretches, hook);
    }
    for stretch in stretches.iter().filter(|s| matches!(s.part, Part::Best | Part::Mistake)) {
        cutter.round(stretch, of(stretch.part).into_iter().filter(|l| l.take == stretch.take).collect());
    }
    cutter.outro(stretches, of(Part::Outro));
    cutter.plan
}

impl Cutter<'_> {
    /// Opens on the kill the first line is about, in slow motion: it lands
    /// within the first second, hits at full speed, and time slows again for
    /// the rest of the words.
    fn hook(&mut self, stretch: &Stretch, all: &[Stretch], lines: Vec<Line>) {
        let about = lines.iter().find_map(|l| l.about.map(|tick| (l.take, tick)));
        let own = stretch.keys.last().map(|&k| (stretch.take, k));
        let Some((take, key)) = about.or(own).filter(|(take, _)| *take < self.takes.len()) else { return };
        // The film's best key near what the line is about, not just its tick.
        let near = all.iter().filter(|s| s.take == take).flat_map(|s| &s.keys).min_by_key(|k| (*k - key).abs());
        let key = near.copied().filter(|k| (*k - key).abs() < 64).unwrap_or(key);
        let words: f64 = lines.iter().map(|l| f64::from(l.end) + self.pace.breath).sum();
        let seconds = (0.1 + words + 0.15).max(2.2);
        let rate = f64::from(self.takes[take].replay.tickrate);
        let ends = ends(&self.takes[take]);
        let start = (key - (BEFORE_HOOK / SLOW * rate) as i32).max(ends.start);
        let start = start - (start - key).rem_euclid(STEP);
        let ramp = 0.2;
        let mut weights = vec![SLOW; ((key - start) / STEP) as usize];
        let slow = (seconds - f64::from(key - start) / rate * SLOW - ramp).max(0.3);
        weights.extend(vec![1.0; (ramp * rate) as usize / STEP as usize]);
        let left = f64::from(ends.end - key) / rate - ramp;
        let shown = (slow / SLOW).min(left).max(0.05);
        let steps = ((shown * rate) as usize / STEP as usize).max(1);
        weights.extend(vec![slow / (steps as f64 * f64::from(STEP) / rate); steps]);
        self.scene(Part::Hook, take, start, &weights);
        self.said = 0.1 - self.pace.breath;
        self.speak(lines, 0.1);
        self.close();
    }

    /// One part of the film: the lines in order, each with its tick on
    /// screen. A line about an earlier tick than the one before it goes back
    /// with a cut.
    fn round(&mut self, stretch: &Stretch, lines: Vec<Line>) {
        let Some(take) = self.takes.get(stretch.take) else { return };
        let rate = f64::from(take.replay.tickrate);
        let ends = ends(take);
        let speech = |lines: &[Line]| lines.iter().map(|l| f64::from(l.end)).sum::<f64>();
        let (from, to) = (stretch.from.max(ends.start), stretch.to.min(ends.end));
        let mut opening: Vec<Line> = vec![];
        let mut passes: Vec<Vec<Said>> = vec![vec![]];
        for line in lines {
            let pass = passes.last_mut().expect("never empty");
            let Some(about) = line.about.map(|t| t.clamp(from, to)) else {
                match pass.last_mut() {
                    Some(said) => said.lines.push(line),
                    None => opening.push(line),
                }
                continue;
            };
            // Several kills in one breath are told once the last of them is seen.
            let last = line.claims.iter().find_map(|c| if let Claim::KillsBetween { from, to, .. } = c && *from == about { Some(*to) } else { None });
            let about = last.filter(|k| (from..=to).contains(k)).unwrap_or(about);
            let me = take.replay.player_index(self.hero);
            // What went wrong just before the hero's death is said before it, not over the body.
            let fall = take.replay.kills.iter().find(|k| Some(k.victim) == me).map(|k| k.tick);
            let tells = |line: &Line| line.claims.iter().any(|c| matches!(c, Claim::Killed { victim, .. } if *victim == self.hero));
            if let Some(fall) = fall.filter(|fall| stretch.part == Part::Mistake && about < *fall && fall - about <= SAME && !tells(&line)) {
                let at = (fall - SAME).max(from);
                match pass.last_mut() {
                    Some(said) if said.last_words => said.lines.push(line),
                    Some(said) if said.at >= at => said.lines.push(line),
                    _ => pass.push(Said { at, fight: false, last_words: true, pause: 0.0, lines: vec![line] }),
                }
                continue;
            }
            // Words about a fight are about the kill in it, the hero's death before all.
            // How a round stands at the start is no fight, whoever falls just then.
            let own = |k: &Kill| k.killer == me || Some(k.victim) == me;
            let there = take.replay.kills.iter().filter(|k| about > from && (k.tick - about).abs() <= if own(k) { SAME } else { 4 });
            let kill = there.min_by_key(|k| (Some(k.victim) != me, (k.tick - about).abs())).map(|k| k.tick.clamp(from, to));
            let (about, fight) = (kill.unwrap_or(about), kill.is_some());
            // "The last two" waits for the second of them.
            let decisive = stretch.keys.iter().rev().find(|k| take.replay.kills.iter().any(|kill| kill.killer == me && (kill.tick - **k).abs() <= 4)).copied();
            let mine = take.replay.kills.iter().any(|k| k.killer == me && k.tick == about);
            let about = decisive.filter(|k| mine && (0..=GROUP).contains(&(k - about))).map_or(about, |k| k.clamp(from, to));
            let death = take.replay.kills.iter().any(|k| Some(k.victim) == me && (k.tick - about).abs() <= 4);
            let ends = |k: &i32| (k - about).abs() <= 4;
            let decides = death || stretch.keys.last().is_some_and(ends) || decisive.as_ref().is_some_and(ends);
            let pause = if !fight { 0.0 } else if decides { self.pace.landing } else { AFTER_KILL };
            let before = pass.last().map(|s| s.at);
            match before {
                Some(before) if f64::from(before - about) > rate => passes.push(vec![Said { at: about, fight, last_words: false, pause, lines: vec![line] }]),
                Some(before) if about <= before + 4 => pass.last_mut().expect("has one").lines.push(line),
                _ => pass.push(Said { at: about, fight, last_words: false, pause, lines: vec![line] }),
            }
        }
        // The kill that decides is a moment of its own, even without a word.
        let me = take.replay.player_index(self.hero);
        let fell = |at: i32| take.replay.kills.iter().any(|k| Some(k.victim) == me && (k.tick - at).abs() <= 4);
        // Without a mistake to show, the second part is a good round as well.
        let mistake = stretch.part == Part::Mistake && stretch.keys.last().is_some_and(|k| fell(*k));
        let decisive = stretch.keys.last().map(|k| (*k).clamp(from, to)).filter(|_| !mistake);
        if let (Some(at), Some(pass)) = (decisive, passes.first_mut().filter(|p| !p.is_empty())) {
            if pass.iter().all(|s| (s.at - at).abs() > 8) {
                let place = pass.partition_point(|s| s.at < at);
                pass.insert(place, Said { at, fight: true, last_words: false, pause: self.pace.landing, lines: vec![] });
            }
        }
        // Two fights so close together leave no room for words between them:
        // what doesn't fit is said after the second, or the picture would stand still.
        // Before a mistake's death they stay: what went wrong is said in time.
        for pass in passes.iter_mut().filter(|_| !mistake) {
            for i in 1..pass.len() {
                let gap = f64::from(pass[i].at - pass[i - 1].at) / rate;
                let fits = gap * SLOWEST + 0.5 >= pass[i - 1].pause + speech(&pass[i - 1].lines);
                if !fits && pass[i - 1].fight && pass[i].fight {
                    let before = std::mem::take(&mut pass[i - 1].lines);
                    pass[i].lines.splice(0..0, before);
                }
            }
        }
        // Long talk about a death that has been shown: watch it once more.
        let last = passes.last_mut().and_then(|p| p.last_mut()).filter(|s| (s.fight || decisive == Some(s.at)) && s.lines.len() > 1);
        // After the best moment, the kill is shown again, not the hero lying dead.
        let again = last.filter(|s| speech(&s.lines) > if mistake { 7.0 } else if fell(s.at) { 3.0 } else { 6.0 }).map(|s| {
            let enough = if !mistake && fell(s.at) { 0.0 } else { 3.0 };
            let keep = (1..s.lines.len()).find(|&n| speech(&s.lines[..n]) > enough).unwrap_or(1);
            (if mistake { s.at } else { decisive.unwrap_or(s.at) }, s.lines.split_off(keep))
        });
        let again = again.filter(|(_, lines)| !lines.is_empty());
        let (roomy, count) = (self.pace, passes.len() + usize::from(again.is_some()));
        for (i, pass) in passes.into_iter().enumerate() {
            // Going back over the same ticks is one thought: no pause for it.
            self.pace.lead = if i == 0 { roomy.lead } else { 0.2 };
            self.pace.tail = if i + 1 == count { roomy.tail } else { 0.1 };
            self.pass(stretch, from..to, std::mem::take(&mut opening), pass);
        }
        if let Some((at, lines)) = again {
            (self.pace.lead, self.pace.tail) = (0.2, roomy.tail);
            let from = at - ((speech(&lines) as f32 * 0.55).min(4.5) * take.replay.tickrate) as i32;
            self.pass(stretch, from.max(ends.start)..to, lines, vec![Said { at, fight: true, last_words: false, pause: AFTER_KILL, lines: vec![] }]);
        }
        self.pace = roomy;
    }

    /// One way through a stretch, from early to late.
    fn pass(&mut self, stretch: &Stretch, ticks: Range<i32>, opening: Vec<Line>, mut said: Vec<Said>) {
        let take = &self.takes[stretch.take];
        let rate = f64::from(take.replay.tickrate);
        let game = |seconds: f64| (seconds * rate) as i32;
        if said.is_empty() {
            let Some(&key) = stretch.keys.last() else { return };
            said.push(Said { at: key.clamp(ticks.start, ticks.end), fight: true, last_words: false, pause: AFTER_KILL, lines: vec![] });
        }
        // A death that isn't part of the story isn't run into by accident.
        let me = take.replay.player_index(self.hero);
        let death = take.replay.kills.iter().find(|k| Some(k.victim) == me && k.tick > ticks.end).map_or(i32::MAX, |k| k.tick - 8);
        let limit = ends(take).end.min(death);
        let action = action(take, self.hero, &stretch.keys);
        let speech = |lines: &[Line]| lines.iter().map(|l| f64::from(l.end) + self.pace.breath).sum::<f64>();
        let decisive = *stretch.keys.last().unwrap_or(&said[0].at);
        let section = |from: i32, to: i32| {
            let ticks = || (from..to).step_by(STEP as usize);
            let slowed = |t: i32| t >= decisive - game(0.05) && t < decisive + game(0.3);
            Section { busy: ticks().map(|t| action.iter().any(|r| r.contains(&t))).collect(), slowed: ticks().map(slowed).collect(), step: f64::from(STEP) / rate }
        };
        // How the round stands has been so since the last death. With the next
        // moment close behind, the words begin that much earlier on the way.
        if let [now, next, ..] = &said[..]
            && !now.fight
            && now.at == ticks.start
        {
            let need = speech(&now.lines) + room(take, self.hero, next);
            let gap = f64::from(next.at - now.at) / rate;
            let since = take.replay.kills.iter().map(|k| k.tick + 1).filter(|k| *k <= now.at).max();
            let since = since.unwrap_or(i32::MIN).max(take.replay.live_tick).max(ends(take).start);
            if need > gap * SLOWEST && since < now.at {
                said[0].at = (now.at - game(need * 0.6 - gap)).max(since);
            }
        }
        let first = said[0].at;
        let ticks = ticks.start.min(first)..ticks.end;

        // The first tick shown leaves just the time for the first words.
        let opens = speech(&opening) + self.pace.lead + room(take, self.hero, &said[0]);
        let mut start = (first - game(opens * 1.15)).max(ticks.start);
        start -= (start - first).rem_euclid(STEP);
        // Rounded up: a kill has happened when the words about it wait for it.
        said.iter_mut().for_each(|s| s.at += (first - s.at).rem_euclid(STEP));
        let last = said.last().expect("not empty").at;
        let mut marks = vec![(start, opens)];
        for (i, s) in said.iter().enumerate() {
            let after = said.get(i + 1);
            let next = after.map_or(self.pace.tail, |n| room(take, self.hero, n));
            marks.push((s.at, s.pause + speech(&s.lines) + next));
        }
        // The end: a key that comes while the last words are said, or as long as
        // there are words.
        // Words about a place may begin on the way there, if that evens out the
        // speed: the picture arrives before the first of them ends.
        let mut early = vec![0.0; said.len()];
        for i in 0..said.len() {
            let after = marks.get(i + 2).map_or(0.0, |m| f64::from(m.0 - marks[i + 1].0));
            let before = f64::from(marks[i + 1].0 - marks[i].0);
            // Nobody says that the bomb is down before it is.
            let fresh = |c: &Claim| matches!(c, Claim::Planted { tick: planted, .. } | Claim::Defused { tick: planted, .. } | Claim::BombDown { planted_at: Some(planted), .. } if f64::from(said[i].at - planted) < 8.0 * rate);
            let fresh = said[i].lines.iter().flat_map(|l| &l.claims).any(fresh);
            if fresh || said[i].fight || after + before <= 0.0 || after == 0.0 {
                continue;
            }
            let even = (marks[i + 1].1 * before - marks[i].1 * after) / (after + before);
            // That they are hurt, or shoot, is nearly so when it is said.
            let soon = |c: &Claim| matches!(c, Claim::Damage { to: since, .. } | Claim::FirstShot { tick: since, .. } if f64::from(said[i].at - since) < 2.0 * rate);
            let share = if said[i].lines.iter().flat_map(|l| &l.claims).any(soon) { 0.3 } else { 0.75 };
            let most = if said[i].last_words { speech(&said[i].lines) } else { said[i].lines.first().map_or(0.0, |l| f64::from(l.end)) };
            early[i] = even.clamp(0.0, share * most);
            // A grenade or a knife is named once it is in hand: the words wait for it.
            if let Some((word, out)) = self.in_hand(take, &said[i].lines) {
                let gap = section(marks[i].0, marks[i + 1].0);
                let shown = |early: f64| {
                    let (weights, kept) = gap.fit(marks[i].1 + early, i == 0);
                    let since = ((out - marks[i].0).max(0) / STEP) as usize;
                    weights.iter().zip(&kept).skip(since).filter(|(_, kept)| **kept).map(|(w, _)| w * gap.step).sum::<f64>()
                };
                while early[i] > 0.0 && early[i] - word > shown(early[i]) {
                    early[i] = (early[i] - 0.05).max(0.0);
                }
            }
            marks[i].1 += early[i];
            marks[i + 1].1 -= early[i];
        }
        let needs = marks.last().expect("not empty").1;
        let keys = stretch.keys.iter().filter(|k| **k > last && **k <= (last + game(needs)).min(ticks.end)).max();
        let end = keys.map_or(last, |k| k + game(0.5)).max(last + game(needs.min(1.6))).min(limit);
        let end = end.max(last + STEP);
        let end = end + (first - end).rem_euclid(STEP);
        // Past the last tick recorded, everyone would freeze.
        let end = if end > limit && end - STEP > last { end - STEP } else { end };
        marks.push((end, 0.0));

        let opened = self.plan.seconds;
        let mut run_from = start;
        let mut run: Vec<f64> = vec![];
        let mut starts = vec![];
        for pair in marks.windows(2) {
            let ((a, need), (b, _)) = (pair[0], pair[1]);
            if b <= a {
                continue;
            }
            starts.push((a, self.shown(&run)));
            let (weights, kept) = section(a, b).fit(need, a == start);
            for (i, weight) in weights.into_iter().enumerate() {
                if !kept[i] {
                    continue;
                }
                if i > 0 && !kept[i - 1] {
                    self.scene(stretch.part, stretch.take, run_from, &run);
                    run_from = a + i as i32 * STEP;
                    run = vec![];
                }
                run.push(weight);
            }
        }
        self.scene(stretch.part, stretch.take, run_from, &run);

        self.speak(opening, f64::from(opened) + self.pace.lead * 0.35);
        for (s, early) in said.into_iter().zip(early) {
            let at = starts.iter().find(|p| p.0 == s.at).map_or(f64::from(opened), |p| p.1) - early;
            self.speak(s.lines, at + s.pause);
        }
        self.close();
    }

    /// The grenade or knife that lines said in one go name: how long after they start, in
    /// film seconds, and the tick since which the hero has it in hand.
    fn in_hand(&self, take: &Take, lines: &[Line]) -> Option<(f64, i32)> {
        let me = take.replay.player_index(self.hero)?;
        let mut before = 0.0;
        for line in lines {
            let tick = line.claims.iter().find_map(|c| if let Claim::Holding { tick, .. } = c { Some(*tick) } else { None });
            if let Some((name, since)) = tick.and_then(|tick| pick::in_hand_since(take, me, tick)) {
                let word = crate::overlay::written(line).into_iter().find(|w| w.2.to_lowercase().contains(name))?;
                return Some((before + f64::from(word.0), since));
            }
            before += f64::from(line.end) + self.pace.breath;
        }
        None
    }

    /// The film time a run not yet in the film would end at.
    fn shown(&self, run: &[f64]) -> f64 {
        let rate = f64::from(self.takes[0].replay.tickrate);
        f64::from(self.plan.seconds) + run.iter().sum::<f64>() * f64::from(STEP) / rate
    }

    /// The last words, over what the film hasn't shown of the best round: the
    /// player after their last kill, or else on the way there. Between two
    /// mistakes, of the one with more left to show.
    fn outro(&mut self, stretches: &[Stretch], lines: Vec<Line>) {
        if lines.is_empty() {
            return;
        }
        let words: f64 = lines.iter().map(|l| f64::from(l.end) + self.pace.breath).sum();
        let seconds = 0.2 + words + self.pace.tail * 0.5;
        let best = stretches.iter().find(|s| s.part == Part::Best);
        let most = || stretches.iter().max_by_key(|s| self.left_over(s, seconds).map_or(0, |(from, until)| until - from));
        let Some(stretch) = best.or_else(most) else { return };
        let Some((from, until)) = self.left_over(stretch, seconds) else { return };
        let rate = f64::from(self.takes[stretch.take].replay.tickrate);
        let steps = ((until - from) / STEP).max(1);
        self.scene(Part::Outro, stretch.take, from, &vec![seconds / (f64::from(steps * STEP) / rate); steps as usize]);
        self.speak(lines, f64::from(self.plan.seconds) - seconds + 0.2);
        self.close();
    }

    /// The ticks of a round the film hasn't shown that fill the last `seconds` best.
    fn left_over(&self, best: &Stretch, seconds: f64) -> Option<(i32, i32)> {
        let take = self.takes.get(best.take)?;
        let rate = f64::from(take.replay.tickrate);
        let own = self.plan.scenes.iter().filter(|s| s.part == best.part && s.take == best.take);
        let shown: Vec<i32> = own.flat_map(|s| [s.time[0].1 as i32, s.time[s.time.len() - 1].1 as i32]).collect();
        let first = shown.iter().min().copied().unwrap_or(best.from);
        let last = shown.iter().max().copied().unwrap_or(best.to);
        let me = take.replay.player_index(self.hero);
        let death = take.replay.kills.iter().find(|k| Some(k.victim) == me).map_or(i32::MAX, |k| k.tick - 8);
        // Calm, but not standing still.
        let wish = (seconds / 1.4 * rate) as i32;
        let left = ends(take).end.min(death) - last;
        let from = if left * 2 >= wish { last } else { (first - wish).max(ends(take).start) };
        let until = if left * 2 >= wish { last + left.min(wish) } else { first };
        Some((from, until))
    }

    /// Adds a scene: `weights` are film seconds per second of the round, for
    /// each [`STEP`] ticks from `from`.
    fn scene(&mut self, part: Part, take: usize, from: i32, weights: &[f64]) {
        if weights.is_empty() {
            return;
        }
        let step = f64::from(STEP) / f64::from(self.takes[take].replay.tickrate);
        let start = f64::from(self.plan.seconds);
        let (mut second, mut tick) = (start, from);
        let mut time = vec![(start as f32, f64::from(from))];
        for weight in eased(weights) {
            second += weight * step;
            tick += STEP;
            time.push((second as f32, f64::from(tick)));
        }
        self.plan.scenes.push(Scene { part, take, start: start as f32, end: second as f32, time });
        self.plan.seconds = second as f32;
    }

    /// Says lines one after another, the first at `at` or a breath after the
    /// line before.
    fn speak(&mut self, lines: Vec<Line>, at: f64) {
        let mut at = at;
        for mut line in lines {
            let start = at.max(self.said + self.pace.breath) as f32;
            let long = line.end;
            line.words.iter_mut().for_each(|w| (w.0, w.1) = (w.0 + start, w.1 + start));
            (line.start, line.end) = (start, start + long);
            self.said = f64::from(line.end);
            at = self.said;
            self.plan.lines.push(line);
        }
    }

    /// Holds the last picture until the last word is out.
    fn close(&mut self) {
        let until = self.said as f32 + 0.15;
        if let Some(scene) = self.plan.scenes.last_mut().filter(|s| s.end < until) {
            let last = scene.time[scene.time.len() - 1];
            scene.time.push((until, last.1 + 0.01));
            scene.end = until;
            self.plan.seconds = until;
        }
    }
}

/// Ticks this near to each other are the same moment.
const SAME: i32 = 12;
/// Kills this near to each other are told in one breath.
const GROUP: i32 = 80;
/// Words about a kill start this long after it, in film seconds.
const AFTER_KILL: f64 = 0.15;

/// The shots before a kill that should be heard without a voice over them.
fn room(take: &Take, hero: u64, said: &Said) -> f64 {
    if !said.fight {
        return 0.0;
    }
    let rate = take.replay.tickrate;
    let hero = take.replay.player_index(hero);
    let early = said.at - (1.1 * rate) as i32;
    let first = take.replay.shots.iter().filter(|s| Some(s.player) == hero && s.tick >= early && s.tick <= said.at).map(|s| s.tick).min();
    f64::from(((said.at - first.unwrap_or(said.at)) as f32 / rate).max(0.35)) + 0.15
}

fn ends(take: &Take) -> Range<i32> {
    match (take.instants.first(), take.instants.last()) {
        // A match can end a few ticks before its last kill is noted.
        (Some(a), Some(b)) => a.tick..take.replay.kills.iter().map(|k| k.tick + 2).filter(|k| k - b.tick < 16).fold(b.tick, i32::max),
        _ => take.replay.first_tick..take.replay.last_tick,
    }
}

/// When the hero fights, in ticks: worth real time. Shots long before any of
/// the keys, if there are some, are only noise on the way.
fn action(take: &Take, hero: u64, keys: &[i32]) -> Vec<Range<i32>> {
    let rate = take.replay.tickrate;
    let around = |tick: i32, before: f32, after: f32| tick - (before * rate) as i32..tick + (after * rate) as i32;
    let me = take.replay.player_index(hero);
    let near = |tick: i32| keys.is_empty() || keys.iter().any(|&k| tick <= k + rate as i32 && tick >= k - (4.0 * rate) as i32);
    let mut all: Vec<_> = keys.iter().map(|&k| around(k, 0.9, 0.45)).collect();
    all.extend(take.replay.kills.iter().filter(|k| (k.killer == me || Some(k.victim) == me) && near(k.tick)).map(|k| around(k.tick, 0.9, 0.45)));
    all.extend(take.replay.shots.iter().filter(|s| Some(s.player) == me && near(s.tick)).map(|s| around(s.tick, 0.3, 0.2)));
    all.extend(take.hits.iter().filter(|h| (h.by == me || Some(h.who) == me) && near(h.tick)).map(|h| around(h.tick, 0.3, 0.3)));
    all
}

/// The time between two marks.
struct Section {
    /// For each step: whether the hero fights, and whether it is the
    /// decisive instant, shown in slow motion.
    busy: Vec<bool>,
    slowed: Vec<bool>,
    /// The seconds of the round one step lasts.
    step: f64,
}

impl Section {
    fn weights(&self, dead: f64) -> Vec<f64> {
        let one = |(busy, slowed): (&bool, &bool)| if *slowed { SLOW } else if *busy { 1.0 } else { dead };
        self.busy.iter().zip(&self.slowed).map(one).collect()
    }

    /// Film seconds per second for each step, so that the whole takes `need`
    /// seconds, or longer if fights do; and which steps to keep.
    fn fit(&self, need: f64, opening: bool) -> (Vec<f64>, Vec<bool>) {
        let all = vec![true; self.busy.len()];
        let long = |w: &[f64]| w.iter().sum::<f64>() * self.step;
        let mut weights = self.weights(1.0);
        let missing = need - long(&weights);
        if missing >= 0.0 {
            slow_down(&mut weights, missing, self.step, opening);
            return (weights, all);
        }
        let fast = self.weights(FASTEST);
        if long(&fast) <= need {
            let (a, b) = (long(&fast), long(&weights));
            let dead = FASTEST + (1.0 - FASTEST) * (need - a) / (b - a).max(1e-9);
            return (self.weights(dead), all);
        }
        // Too long even in a hurry: cut out the middle of the longest walks,
        // and show what is left of them at a calmer speed.
        let calm = self.weights(1.0 / 1.4);
        let mut extra = ((long(&calm) - need) / self.step * 1.4) as i32;
        let mut kept = all;
        let mut walks: Vec<bool> = self.busy.iter().zip(&self.slowed).map(|(b, s)| !b && !s).collect();
        // The first picture of a part has to last long enough to be seen.
        let ends = |walk: &Range<usize>, left: f64| {
            let first = if opening && walk.start == 0 { left.max(1.2) } else { left };
            [first, left].map(|seconds| (seconds / self.step) as usize)
        };
        // Where cutting that much isn't enough, less of each walk is left.
        let could: usize = walks.chunk_by(|a, b| a == b).filter(|w| w[0]).map(|w| w.len().saturating_sub((1.0 / self.step) as usize)).sum();
        let left = if (could as i32) < extra { 0.2 } else { 0.5 };
        while let Some(walk) = longest(&walks).filter(|w| extra > 10 && w.len() > ends(w, left).iter().sum::<usize>() + 10) {
            let [before, after] = ends(&walk, left);
            let out = (extra as usize).min(walk.len() - before - after);
            // The arrival matters more than the departure.
            kept[walk.start + before..walk.start + before + out].fill(false);
            walks[walk].fill(false);
            extra -= out as i32;
        }
        if kept.iter().all(|k| *k) { (fast, kept) } else { (calm, kept) }
    }
}

/// Makes a section last `missing` seconds longer: slow motion where it
/// starts, then everywhere, slower and slower, and what is still missing as a
/// stand-still.
fn slow_down(weights: &mut [f64], mut missing: f64, step: f64, opening: bool) {
    let n = weights.len();
    let first = ((0.45 / step) as usize).min(n);
    // A part opens calmly and gets to its fight at full speed.
    let stages = if opening { [(0..n, 1.0 / 0.6), (0..n, SLOW), (0..n, CREEP)] } else { [(0..first, SLOW), (0..n, SLOWEST), (0..n, CREEP)] };
    for (steps, most) in stages {
        let could: f64 = weights[steps.clone()].iter().map(|w| (most - w).max(0.0) * step).sum();
        let share = (missing / could.max(1e-9)).min(1.0);
        weights[steps].iter_mut().for_each(|w| *w += (most - *w).max(0.0) * share);
        missing -= could * share;
    }
    if missing > 1e-6 && n > 0 {
        let hold = if opening { 0..n.min(3) } else { let at = (n / 8).min(n - 1); at..(at + 3).min(n) };
        let each = missing / step / hold.len() as f64;
        weights[hold].iter_mut().for_each(|w| *w += each);
    }
}

/// The longest run of `true`.
fn longest(of: &[bool]) -> Option<Range<usize>> {
    let (mut best, mut from) = (0..0, 0);
    for (i, yes) in of.iter().enumerate() {
        if !yes {
            from = i + 1;
        } else if i + 1 - from > best.len() {
            best = from..i + 1;
        }
    }
    (!best.is_empty()).then_some(best)
}

/// Rounds off changes of speed, keeping the total.
fn eased(weights: &[f64]) -> Vec<f64> {
    let n = weights.len() as i32;
    let reach = 3i32;
    let mut out = vec![0.0; weights.len()];
    for i in 0..n {
        // A stand-still stays where it is: spread out, it would come too early.
        let weight = weights[i as usize].min(SLOWEST);
        out[i as usize] += weights[i as usize] - weight;
        // What would fall off an end stays at it.
        for d in -reach..=reach {
            let share = f64::from(reach + 1 - d.abs()) / f64::from((reach + 1) * (reach + 1));
            out[(i + d).clamp(0, n - 1) as usize] += weight * share;
        }
    }
    out
}

/// How long the voice is silent after each decisive kill and each death of
/// the hero in their part of the film, in seconds; less than 0 when it speaks
/// over it.
pub fn air(plan: &Plan, takes: &[Take], stretches: &[Stretch]) -> Vec<f32> {
    let mut out = vec![];
    for stretch in stretches {
        let killed = |key: &&i32| takes[stretch.take].replay.kills.iter().any(|k| (k.tick - **key).abs() <= 4);
        let Some(&key) = stretch.keys.iter().rev().find(killed) else { continue };
        let scenes = plan.scenes.iter().filter(|s| s.part == stretch.part);
        let rate = takes[stretch.take].replay.tickrate;
        for (at, _) in scenes.filter_map(|s| crate::sound::story::shown(s, f64::from(key), rate)) {
            let spoken = plan.lines.iter().find(|l| l.end > at + 0.02);
            out.push(spoken.map_or(9.0, |l| l.start - at));
        }
    }
    out
}

/// The longest silence in a film with nothing going on, in seconds: no word,
/// and the hero in no fight.
pub fn dead_air(plan: &Plan, takes: &[Take]) -> f32 {
    let busy: Vec<_> = takes.iter().map(|t| action(t, plan.hero, &[])).collect();
    let (mut worst, mut now) = (0.0f32, 0.0f32);
    for frame in 0..plan.frames() {
        let second = frame as f32 / crate::plan::FPS as f32;
        let spoken = plan.lines.iter().any(|l| second >= l.start && second < l.end);
        let fight = plan.at(second).is_some_and(|(s, tick)| busy[s.take].iter().any(|r| r.contains(&(tick as i32))));
        now = if spoken || fight { 0.0 } else { now + 1.0 / crate::plan::FPS as f32 };
        worst = worst.max(now);
    }
    worst
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::take::{Instant, Pose};
    use cs2_analysis::replay::{Kill, Player, Replay, Shot, Side, Timers};

    /// A round of 100 seconds in which player 0 kills player 1 at each of
    /// `kills`, walking along x meanwhile.
    pub fn take(kills: &[i32]) -> Take {
        let player = |id, side| Player { steamid: id, name: String::new(), side };
        let kill = |&tick: &i32| Kill { tick, killer: Some(0), victim: 1, weapon: "ak47".into(), headshot: true, x: 0.0, y: 0.0, z: 0.0 };
        let replay = Replay {
            map: "de_test".into(),
            tickrate: 64.0,
            round: 1,
            live_tick: 0,
            timers: Timers::default(),
            first_tick: 0,
            last_tick: 6400,
            end_tick: 6200,
            winner: None,
            players: vec![player(7, Side::T), player(8, Side::Ct)],
            frames: vec![],
            shots: kills.iter().flat_map(|&k| [k - 20, k]).map(|tick| Shot { tick, player: 0 }).collect(),
            kills: kills.iter().map(kill).collect(),
            grenades: vec![],
            smokes: vec![],
            fires: vec![],
            bomb: vec![],
        };
        let pose = |player, x| Pose { player, at: [x, 0.0, 0.0], health: 100, ..Pose::default() };
        let instants = (0..=6400).map(|tick| Instant { tick, poses: vec![pose(0, tick as f32), pose(1, tick as f32 + 500.0)] });
        Take { replay, instants: instants.collect(), places: vec![], hits: vec![], blinded: vec![] }
    }

    fn line(part: Part, take: usize, about: Option<i32>, seconds: f32) -> Line {
        let words = vec![(0.0, seconds / 2.0, "one".into()), (seconds / 2.0, seconds, "two".into())];
        Line { part_of: Some(part), take, about, end: seconds, words, text: "one two".into(), ..Line::default() }
    }

    fn film() -> (Plan, Vec<Take>) {
        let takes = vec![take(&[2000, 2600, 4200]), take(&[3000])];
        let stretches = [
            Stretch { part: Part::Best, take: 0, from: 800, to: 4400, keys: vec![2000, 2600, 4200] },
            Stretch { part: Part::Mistake, take: 1, from: 2000, to: 3200, keys: vec![3000] },
        ];
        let lines = vec![
            line(Part::Hook, 0, Some(4200), 2.6),
            line(Part::Best, 0, None, 3.0),
            line(Part::Best, 0, Some(2000), 4.0),
            line(Part::Best, 0, Some(2600), 4.5),
            line(Part::Best, 0, Some(4200), 4.0),
            line(Part::Mistake, 1, None, 3.0),
            line(Part::Mistake, 1, Some(2700), 6.0),
            line(Part::Mistake, 1, Some(3000), 5.0),
            line(Part::Mistake, 1, Some(2700), 6.0),
            line(Part::Outro, 0, None, 3.0),
        ];
        (plan(7, "de_test", &takes, &stretches, lines), takes)
    }

    #[test]
    fn a_film_lasts_about_a_minute_and_shows_no_time_twice_in_a_scene() {
        let (plan, _) = film();
        assert!((SHORTEST..=LONGEST).contains(&plan.seconds), "{}", plan.seconds);
        let mut end = 0.0;
        for scene in &plan.scenes {
            assert!((scene.start - end).abs() < 1e-3);
            end = scene.end;
            assert_eq!((scene.time[0].0, scene.time[scene.time.len() - 1].0), (scene.start, scene.end));
            assert!(scene.time.windows(2).all(|w| w[1].0 > w[0].0 && w[1].1 >= w[0].1));
        }
        assert!((end - plan.seconds).abs() < 1e-3);
    }

    #[test]
    fn lines_never_overlap_and_the_picture_is_at_what_they_are_about() {
        let (plan, takes) = film();
        assert_eq!(plan.lines.len(), 10);
        for pair in plan.lines.windows(2) {
            assert!(pair[1].start - pair[0].end > 0.12, "{} after {}", pair[1].start, pair[0].end);
        }
        for line in &plan.lines[1..] {
            assert!((line.words[0].0 - line.start).abs() < 1e-3 && line.end <= plan.seconds);
            if let Some(about) = line.about {
                // A place may be reached while the line is said; a kill is there at once.
                let (scene, tick) = plan.at(line.start).unwrap();
                assert_eq!(scene.take, line.take);
                assert!(tick - f64::from(about) < 32.0, "at {tick}, not {about}");
                let until = plan.at(line.end - 0.2).unwrap().1;
                assert!(until > f64::from(about) - 2.0, "only at {until}, not {about}");
            }
        }
        // The kill that decides and the death have the sound for themselves first.
        for (about, part) in [(4200, Part::Best), (3000, Part::Mistake)] {
            let line = plan.lines.iter().find(|l| l.about == Some(about) && l.part_of == Some(part)).unwrap();
            let (_, tick) = plan.at(line.start - 0.45).unwrap();
            assert!(tick <= f64::from(about) + 8.0, "words follow at once: {tick}");
        }
        assert!(dead_air(&plan, &takes) <= SILENCE, "{}", dead_air(&plan, &takes));
    }

    #[test]
    fn a_kill_as_the_recording_ends_still_lands_before_the_words() {
        let mut takes = vec![take(&[6390, 6399])];
        takes[0].instants.truncate(6398);
        let stretches = [Stretch { part: Part::Best, take: 0, from: 5800, to: 6399, keys: vec![6390, 6399] }];
        let plan = plan(7, "de_test", &takes, &stretches, vec![line(Part::Best, 0, None, 3.0), line(Part::Best, 0, Some(6390), 4.0)]);
        assert!(air(&plan, &takes, &stretches)[0] >= 0.5);
    }

    #[test]
    fn a_later_death_of_the_hero_is_not_run_into() {
        let mut takes = vec![take(&[2000, 2150])];
        (takes[0].replay.kills[1].killer, takes[0].replay.kills[1].victim) = (Some(1), 0);
        let stretches = [Stretch { part: Part::Best, take: 0, from: 800, to: 2100, keys: vec![2000] }];
        let lines = vec![line(Part::Best, 0, None, 3.0), line(Part::Best, 0, Some(2000), 4.0), line(Part::Best, 0, Some(2100), 5.0)];
        let plan = plan(7, "de_test", &takes, &stretches, lines);
        assert!(plan.scenes.iter().flat_map(|s| &s.time).all(|t| t.1 < 2150.0));
    }

    #[test]
    fn a_grenade_or_a_knife_is_named_once_it_is_in_hand() {
        for (weapon, text) in [("flashbang", "Look at your hands. That's a grenade. It was never going to win this one."), ("knife", "Look at your hands. Knife out. Very sporting, and it was never going to win.")] {
            named_in_hand(weapon, text);
        }
    }

    fn named_in_hand(weapon: &'static str, text: &str) {
        let mut takes = vec![take(&[3000])];
        (takes[0].replay.kills[0].killer, takes[0].replay.kills[0].victim) = (Some(1), 0);
        for instant in &mut takes[0].instants {
            instant.poses[0].weapon = Some(if instant.tick < 2940 { "ak47" } else { weapon });
        }
        let stretches = [Stretch { part: Part::Mistake, take: 0, from: 2400, to: 3200, keys: vec![3000] }];
        let words = text.split(' ').enumerate().map(|(i, w)| (i as f32 * 0.35, i as f32 * 0.35 + 0.3, w.to_string())).collect();
        let holding = Claim::Holding { tick: 2998, player: 7, weapon: weapon.into() };
        let named = Line { text: text.into(), words, claims: vec![holding], ..line(Part::Mistake, 0, Some(2999), 5.2) };
        let at = |named: Line| {
            let plan = plan(7, "de_test", &takes, &stretches, vec![line(Part::Mistake, 0, None, 3.0), named, line(Part::Mistake, 0, Some(3000), 4.0)]);
            let said = plan.lines.iter().find(|l| l.text == text).expect("is said");
            let word = said.words.iter().find(|w| w.2 == "grenade." || w.2 == "Knife").expect("is named");
            plan.at(word.0).expect("in the film").1
        };
        assert!(at(Line { claims: vec![], ..named.clone() }) < 2940.0, "it would come too early");
        let named = at(named);
        assert!((2940.0..3000.0).contains(&named), "named at {named}");
    }

    #[test]
    fn what_went_wrong_is_said_before_the_death_it_led_to() {
        let mut takes = vec![take(&[2000]), take(&[3000])];
        (takes[1].replay.kills[0].killer, takes[1].replay.kills[0].victim) = (Some(1), 0);
        let stretches = [
            Stretch { part: Part::Best, take: 0, from: 800, to: 2100, keys: vec![2000] },
            Stretch { part: Part::Mistake, take: 1, from: 2000, to: 3200, keys: vec![3000] },
        ];
        let death = Claim::Killed { round: 1, tick: 3000, killer: 8, victim: 7, weapon: "ak47".into(), headshot: true };
        let lines = vec![
            line(Part::Best, 0, Some(2000), 4.0),
            line(Part::Mistake, 1, None, 4.0),
            line(Part::Mistake, 1, Some(2999), 4.0),
            line(Part::Mistake, 1, Some(2999), 2.0),
            Line { claims: vec![death], ..line(Part::Mistake, 1, Some(3000), 3.0) },
        ];
        let plan = plan(7, "de_test", &takes, &stretches, lines);
        let shown = |second| plan.at(second).unwrap().1;
        assert!(shown(plan.lines[3].end) < 3000.0, "all said while the hero lives");
        assert!(shown(plan.lines[4].start) >= 3000.0, "the death is told once it is seen");
    }

    #[test]
    fn words_about_two_quick_kills_wait_for_the_second() {
        let takes = vec![take(&[2000, 2030])];
        let stretches = [Stretch { part: Part::Best, take: 0, from: 800, to: 2400, keys: vec![2000, 2030] }];
        let plan = plan(7, "de_test", &takes, &stretches, vec![line(Part::Best, 0, None, 3.0), line(Part::Best, 0, Some(2000), 4.0)]);
        assert!(air(&plan, &takes, &stretches)[0] >= 0.5);
    }

    #[test]
    fn words_about_a_start_with_no_time_left_begin_earlier() {
        // The last teammate falls 6 ticks into the part, and the one before at 1000.
        let mut all = take(&[1000, 1606, 2400]);
        all.replay.kills[0].killer = Some(1);
        all.replay.kills[1].killer = Some(1);
        all.replay.shots.retain(|s| s.tick > 2000);
        let stretches = [Stretch { part: Part::Best, take: 0, from: 1600, to: 2600, keys: vec![2400] }];
        let lines = vec![line(Part::Best, 0, Some(1600), 4.2), line(Part::Best, 0, Some(1606), 2.5), line(Part::Best, 0, Some(2400), 3.0)];
        let plan = plan(7, "de_test", &[all], &stretches, lines);
        let time = &plan.scenes.iter().find(|s| s.time[0].1 <= 1600.0).expect("the start is shown").time;
        assert!(time[0].1 > 1000.0 && time[0].1 < 1500.0, "starts after the death before: {}", time[0].1);
        let slowest = time.windows(2).filter(|w| w[1].1 <= 1606.0).map(|w| (w[1].1 - w[0].1) / f64::from(w[1].0 - w[0].0)).fold(f64::MAX, f64::min);
        assert!(slowest > 10.0, "{slowest} ticks a second");
    }

    #[test]
    fn words_that_do_not_fit_between_two_kills_come_after_both() {
        let takes = vec![take(&[2000, 2040])];
        let stretches = [Stretch { part: Part::Best, take: 0, from: 800, to: 2400, keys: vec![2000, 2040] }];
        let lines = vec![line(Part::Best, 0, None, 3.0), line(Part::Best, 0, Some(2000), 4.0), line(Part::Best, 0, Some(2000), 4.0), line(Part::Best, 0, Some(2040), 3.0)];
        let plan = plan(7, "de_test", &takes, &stretches, lines);
        let crawl = (0..plan.frames()).filter(|&i| {
            let tick = |i: u32| plan.at(i as f32 / 30.0).unwrap().1;
            (0.0..0.5).contains(&(tick(i as u32 + 1) - tick(i as u32)))
        });
        assert!(crawl.count() < 60, "the picture hardly moves");
    }

    #[test]
    fn the_first_kill_lands_within_the_first_second() {
        let (plan, _) = film();
        assert!(plan.at(0.0).unwrap().1 < 4200.0);
        assert!(plan.at(1.1).unwrap().1 >= 4200.0);
    }

    #[test]
    fn a_film_with_too_many_words_drops_only_spare_opinions() {
        let takes = vec![take(&[2000])];
        let stretches = [Stretch { part: Part::Best, take: 0, from: 800, to: 2400, keys: vec![2000] }];
        let mut lines = vec![line(Part::Best, 0, Some(2000), 30.0), line(Part::Best, 0, None, 20.0)];
        lines.extend([1, 3].map(|spare| Line { spare, ..line(Part::Best, 0, None, 10.0) }));
        let (plan, dropped) = plan_and_dropped(7, "de_test", &takes, &stretches, lines);
        assert!(plan.lines.iter().all(|l| l.spare == 0) && dropped.len() == 2);
        assert_eq!(dropped[0].spare, 3);
    }

    #[test]
    fn two_mistakes_are_told_one_after_the_other() {
        let mut takes = vec![take(&[]), take(&[])];
        for take in &mut takes {
            let mut fall = take.replay.kills.first().cloned().unwrap_or_else(|| super::tests::take(&[3000]).replay.kills.remove(0));
            (fall.killer, fall.victim, fall.tick) = (Some(fall.victim), fall.killer.expect("the hero's"), 3000);
            take.replay.kills = vec![fall];
        }
        let stretches = [0, 1].map(|take| Stretch { part: Part::Mistake, take, from: 2000, to: 3200, keys: vec![3000] });
        let mut lines = vec![line(Part::Hook, 1, Some(3000), 2.6)];
        for take in [0, 1] {
            lines.extend([line(Part::Mistake, take, None, 3.0), line(Part::Mistake, take, Some(2700), 4.0), line(Part::Mistake, take, Some(3000), 5.0)]);
        }
        lines.push(line(Part::Outro, 1, None, 3.0));
        let plan = plan(7, "de_test", &takes, &stretches, lines);
        let mut order: Vec<(Part, usize)> = plan.scenes.iter().map(|s| (s.part, s.take)).collect();
        order.dedup();
        assert_eq!(order[..3], [(Part::Hook, 1), (Part::Mistake, 0), (Part::Mistake, 1)]);
        assert_eq!(order.len(), 4, "{order:?}");
        for line in &plan.lines[..plan.lines.len() - 1] {
            assert_eq!(plan.at(line.start).unwrap().0.take, line.take, "{line:?}");
        }
        // The last words are over the player on their feet, and time goes on under them.
        let end = plan.scenes.last().unwrap();
        assert!(end.part == Part::Outro && end.time.last().unwrap().1 < 3000.0 && end.time.last().unwrap().1 - end.time[0].1 > 64.0, "{:?}", end.time);
    }
}
