//! One round explained without an AI model: the same [`Explanation`] the
//! model gives, at once and on any computer.
//!
//! What was wrong with a death is judged by [`cs2_moments::pick`], which the
//! match film is made with too: every reason is something the demo shows, and
//! what speaks for the player counts. The moment that decided the round is the
//! one the model is told. Which of several wordings is used goes by the match
//! and the round, so a round always reads the same and the next one differs.

use std::path::Path;

use anyhow::{Context, Result, bail};
use cs2_analysis::economy::{self, Buy};
use cs2_analysis::replay::{BombAction, Clock, Demo, Kill, Replay, Side};
use cs2_analysis::timeline::{Death, RoundInfo, Timeline};
use cs2_analysis::weapons::{self, Kind};
use cs2_moments::pick::{self, Act, CLEARLY_AVOIDABLE, Mistake, Reason};
use cs2_moments::take::Take;
use cs2_moments::world::World;
use cs2_moments::{UNITS_PER_METRE, advice, words};
use cs2_store::Store;

use crate::deaths::clock;
use crate::explain::{self, Better, Decisive, Explanation};
use crate::knowledge;

/// An event that moves the win chance by less than this decides nothing.
const DECIDES: f64 = 0.12;
/// A single kill that lifts the chance by this much is worth a word of praise.
const GOOD_KILL: f64 = 0.1;
/// Less damage than this is a scratch.
const SCRATCH: i32 = 15;
/// At most so many things to do better, and so many done well.
const MOST_BETTER: usize = 3;
const MOST_DONE_WELL: usize = 2;
/// At most so many facts about a death nobody can be blamed for.
const MOST_FACTS: usize = 2;
/// Seeing each other this close together is at once.
const AT_ONCE: f32 = 0.25;
/// Names are cut to this many characters, as on the replay's map.
const NAME: usize = 16;

/// Explains round `number` of the match from its `demo`. `maps` is the folder
/// with the map meshes: without the map's, nothing is said about who could
/// see whom.
pub fn explain(demo: &Demo, store: &Store, maps: &Path, steamid: u64, match_id: i64, number: i32) -> Result<Explanation> {
    let timeline = store.timeline(match_id)?.context("this match was saved before rounds were recorded: sync to read it again")?;
    let mesh = maps.join(format!("{}.mesh", demo.map()));
    // A map without a mesh, or with one that can't be read, still has the rest.
    let world = World::read(&mesh).ok();
    let take = Take::read(demo, number)?;
    tell(&take, world.as_ref(), &timeline, steamid, match_id)
}

/// The same from what was read before.
pub fn tell(take: &Take, world: Option<&World>, timeline: &Timeline, steamid: u64, match_id: i64) -> Result<Explanation> {
    let number = take.replay.round;
    let round = timeline.round(number).with_context(|| format!("no round {number} is saved"))?;
    let Some(me) = take.replay.player_index(steamid).filter(|_| round.players.iter().any(|p| p.steamid == steamid)) else {
        bail!("you weren't in round {number}")
    };
    let teller = Teller { take, me, seed: usize::try_from(match_id + i64::from(number)).unwrap_or(0) };
    let deaths: Vec<&Death> = timeline.deaths.iter().filter(|d| d.round == number).collect();
    let (_, turning) = explain::decided(round, &deaths, teller.side(), &take.replay);
    // A death after the round was decided costs nothing, so it teaches nothing.
    let death = deaths.iter().copied().find(|d| d.victim == steamid && !d.after_round_end);
    let mistake = pick::mistake_of(take, world, steamid).filter(|_| death.is_some());

    let mut better: Vec<Better> = mistake.iter().filter_map(|m| teller.lesson(m)).collect();
    let taught = !better.is_empty();
    better.extend(teller.buys(timeline, steamid));
    let nothing = better.is_empty().then(|| "Nothing stands out that you clearly should have done differently.".to_string());
    let blameless = match &mistake {
        Some(m) => (!taught).then(|| teller.blameless(m, death)),
        None => nothing,
    };
    better.extend(mistake.iter().filter_map(|m| teller.place_to_play(m)));
    better.truncate(MOST_BETTER);
    Ok(Explanation {
        what_happened: teller.what_happened(round, timeline),
        turning_point: turning.map_or_else(|| "No kill and no plant decided this round.".into(), |t| teller.turning_point(&t, steamid)),
        better,
        done_well: teller.done_well(),
        turning_time: turning.map(|t| clock(t.seconds)),
        blameless,
    })
}

/// "two seconds".
fn seconds(ticks: i32, tickrate: f32) -> String {
    let whole = (ticks as f32 / tickrate).round().max(1.0) as usize;
    if whole == 1 { "a second".into() } else { words::counted(whole, "second") }
}

pub(crate) fn percent(chance: f64) -> String {
    format!("{:.0}%", 100.0 * chance)
}

/// "X", "X and Y", "X, Y and Z".
pub(crate) fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Where someone is: "in connector", or by the map's own name.
pub(crate) fn spot(map: &str, place: &str) -> String {
    match place {
        "CTSpawn" => "in CT spawn".into(),
        "TSpawn" => "in T spawn".into(),
        _ => words::place(map, place).unwrap_or_else(|| format!("at {}", apart(place))),
    }
}

/// "T Ramp" for the map's own "TRamp".
fn apart(place: &str) -> String {
    let letters: Vec<char> = place.chars().collect();
    let mut out = String::new();
    for (i, c) in letters.iter().enumerate() {
        let begins_a_word = c.is_uppercase() && letters.get(i + 1).is_some_and(|next| next.is_lowercase());
        if begins_a_word && i > 0 && letters[i - 1].is_uppercase() {
            out.push(' ');
        }
        out.push(*c);
    }
    out
}

/// " with the AK", " with a grenade"; empty for what has no name worth saying.
fn with(weapon: &str) -> String {
    match words::weapon(weapon) {
        Some((name @ ("knife" | "grenade"), _)) => format!(" with a {name}"),
        Some(("fire", _)) => " with a molotov".into(),
        Some((name, _)) => format!(" with the {name}"),
        None => String::new(),
    }
}

/// A film's advice without the words that lead up to it there: "Homework. Ten
/// minutes of stopping…".
fn plain(advice: &str) -> String {
    const LEADS: [&str; 6] = ["One thing for next time. ", "Write this down. ", "Homework. ", "So, next time: ", "So, next time, ", "So, "];
    let said = LEADS.iter().find_map(|lead| advice.strip_prefix(lead)).unwrap_or(advice);
    words::sentences(said)
}

fn buy(buy: Buy) -> &'static str {
    match buy {
        Buy::Pistol => "pistols",
        Buy::Eco => "an eco",
        Buy::SemiEco => "a semi-eco",
        Buy::Force => "a force buy",
        Buy::Full => "a full buy",
    }
}

/// Something the player did in the round.
enum Did {
    /// In a row, nothing else of theirs in between. They index [`Replay::kills`].
    Kills(Vec<usize>),
    Plant,
    Defuse,
    /// The last one left, against so many.
    Alone(usize),
    Died(usize),
}

struct Teller<'a> {
    take: &'a Take,
    me: u8,
    seed: usize,
}

impl Teller<'_> {
    fn replay(&self) -> &Replay {
        &self.take.replay
    }

    fn side(&self) -> Side {
        pick::side_of(self.replay(), self.me)
    }

    fn won(&self) -> bool {
        self.replay().winner == Some(self.side())
    }

    /// One of several wordings.
    fn one_of<'s>(&self, wordings: &[&'s str]) -> &'s str {
        wordings[self.seed % wordings.len()]
    }

    fn name(&self, player: u8) -> String {
        let name = self.replay().players[usize::from(player)].name.trim();
        name.chars().take(NAME).collect::<String>().trim_end().to_string()
    }

    /// " in connector", where a player was just before `tick`.
    fn place(&self, player: u8, tick: i32) -> String {
        let pose = self.take.pose_at(player, (tick - 1).into());
        let place = pose.as_ref().and_then(|p| self.take.place_of(p));
        place.map(|p| format!(" {}", spot(&self.replay().map, p))).unwrap_or_default()
    }

    fn time(&self, tick: i32) -> String {
        clock(self.replay().seconds_at(tick.into()).max(0.0) as f32)
    }

    fn chance(&self, tick: i32) -> f64 {
        pick::chance(self.replay(), self.side(), tick)
    }

    fn is_enemy(&self, player: u8) -> bool {
        pick::side_of(self.replay(), player) != self.side()
    }

    /// The player's kills of enemies before the round was decided.
    fn kills(&self) -> Vec<usize> {
        let replay = self.replay();
        let counts = |k: &Kill| k.killer == Some(self.me) && self.is_enemy(k.victim) && k.tick <= replay.end_tick;
        replay.kills.iter().enumerate().filter(|(_, k)| counts(k)).map(|(i, _)| i).collect()
    }

    /// The player's own death, whoever it was by.
    fn death(&self) -> Option<usize> {
        self.replay().kills.iter().position(|k| k.victim == self.me)
    }

    // ── What happened ──

    fn what_happened(&self, round: &RoundInfo, timeline: &Timeline) -> String {
        let mut said = vec![self.buys_told(round, timeline)];
        let did = self.did();
        let kills = did.iter().any(|d| matches!(d.1, Did::Kills(_)));
        if !kills {
            said.extend(self.damage_told());
        }
        for (i, (_, what)) in did.iter().enumerate() {
            said.push(match what {
                Did::Kills(kills) => self.kills_told(kills, i > 0),
                Did::Plant => format!("You plant the bomb{}.", self.planted_at()),
                Did::Defuse => "You defuse the bomb.".into(),
                Did::Alone(against) => format!("You're the last one left, 1v{against}."),
                Did::Died(death) => self.death_told(*death),
            });
        }
        let after = self.death().is_some_and(|d| self.replay().kills[d].tick > self.replay().end_tick);
        let end = self.ending(round, did.iter().any(|d| matches!(d.1, Did::Defuse)));
        match self.death() {
            None if self.won() => said.push(format!("{end} {}", self.one_of(&["You survive.", "You're still alive at the end.", "You come out of it alive."]))),
            None => said.push(format!("{end} You're still alive at that point.")),
            Some(_) if after => said.push(format!("{end} You die after that, which costs nothing.")),
            Some(_) => said.push(end),
        }
        said.join(" ")
    }

    fn buys_told(&self, round: &RoundInfo, timeline: &Timeline) -> String {
        let side = self.side().short();
        let (own, enemy) = economy::team_buys(round, side, economy::Format::of(timeline));
        if own == Buy::Pistol {
            return format!("It's the pistol round, and you're on the {side} side.");
        }
        let (own, enemy) = (buy(own), buy(enemy));
        match self.seed % 2 {
            0 => format!("You're on the {side} side, with {own} against {enemy}."),
            _ => format!("Your team has {own} against {enemy}, on the {side} side."),
        }
    }

    /// What the player did, in order, up to the end of the round.
    fn did(&self) -> Vec<(i32, Did)> {
        let replay = self.replay();
        let mut out: Vec<(i32, Did)> = self.kills().into_iter().map(|i| (replay.kills[i].tick, Did::Kills(vec![i]))).collect();
        for b in replay.bomb.iter().filter(|b| b.tick <= replay.end_tick && pick::at_the_bomb(replay, b.action, b.tick) == Some(self.me)) {
            out.push((b.tick, if b.action == BombAction::Planted { Did::Plant } else { Did::Defuse }));
        }
        let death = self.death().filter(|&d| replay.kills[d].tick <= replay.end_tick);
        out.extend(death.map(|d| (replay.kills[d].tick, Did::Died(d))));
        out.extend(pick::clutch_of(replay, self.me).map(|c| (c.tick, Did::Alone(c.against))));
        // Killed in the same moment, their own death comes last.
        out.sort_by_key(|(tick, what)| (*tick, matches!(what, Did::Died(_))));
        let mut told: Vec<(i32, Did)> = Vec::new();
        for (tick, what) in out {
            match (told.last_mut(), what) {
                (Some((_, Did::Kills(row))), Did::Kills(more)) => row.extend(more),
                (_, what) => told.push((tick, what)),
            }
        }
        told
    }

    fn planted_at(&self) -> String {
        let planted = self.replay().bomb.iter().find(|b| b.action == BombAction::Planted);
        planted.map(|b| self.place(self.me, b.tick)).unwrap_or_default()
    }

    fn damage_told(&self) -> Option<String> {
        let mine = self.take.hits.iter().filter(|h| h.by == Some(self.me) && self.is_enemy(h.who) && h.tick <= self.replay().end_tick);
        let damage: i32 = mine.map(|h| h.damage).sum();
        (damage >= SCRATCH).then(|| format!("You do {damage} damage but don't get a kill."))
    }

    fn kills_told(&self, kills: &[usize], then: bool) -> String {
        let replay = self.replay();
        let whom = |&i: &usize| {
            let k = &replay.kills[i];
            format!("{}{}", self.name(k.victim), self.place(k.victim, k.tick))
        };
        let (first, last) = (&replay.kills[kills[0]], &replay.kills[kills[kills.len() - 1]]);
        if kills.len() == 1 {
            let you = if then { self.one_of(&["Then you kill", "Then you get"]) } else { self.one_of(&["You kill", "You get"]) };
            return format!("{you} {}{}.", whom(&kills[0]), with(&first.weapon));
        }
        let took = (last.tick - first.tick) as f32 / replay.tickrate;
        let within = if took <= 15.0 { format!(" within {}", seconds(last.tick - first.tick, replay.tickrate)) } else { String::new() };
        let named: Vec<String> = kills.iter().map(whom).collect();
        let you = if then { "Then you get" } else { "You get" };
        format!("{you} {} kills{within}: {}.", words::number(kills.len()), listed(&named))
    }

    fn death_told(&self, death: usize) -> String {
        let replay = self.replay();
        let kill = &replay.kills[death];
        let here = self.place(self.me, kill.tick);
        let Some(killer) = kill.killer.filter(|&k| k != self.me) else {
            return if kill.weapon.contains("c4") { format!("The bomb kills you{here}.") } else { format!("You die{here}, and not to an enemy.") };
        };
        if !self.is_enemy(killer) {
            return format!("{}, a teammate, kills you{here}.", self.name(killer));
        }
        let gun = with(&kill.weapon);
        let apart = self.take.pose_at(self.me, (kill.tick - 1).into()).zip(self.take.pose_at(killer, (kill.tick - 1).into()));
        // How far away says little about a grenade.
        let far = apart.filter(|_| weapons::kind(&kill.weapon) == Kind::Gun).map(|(a, b)| {
            let way = cs2_moments::world::length(cs2_moments::world::sub(a.at, b.at));
            format!(" from {:.0} m", way / UNITS_PER_METRE)
        });
        let far = far.unwrap_or_default();
        let fell = match self.seed % 2 {
            0 => format!("{} kills you{here}{gun}{far}", self.name(killer)),
            _ => format!("You die{here}: {} gets you{gun}{far}", self.name(killer)),
        };
        let avenger = replay.kills.iter().find(|k| k.victim == killer && k.tick >= kill.tick && k.killer.is_some_and(|by| !self.is_enemy(by)));
        let avenger = avenger.filter(|k| (k.tick - kill.tick) as f32 <= pick::TRADE_SECONDS * replay.tickrate);
        let others = pick::alive(replay, self.me, kill.tick).0 > 0;
        match avenger.and_then(|k| Some((k.killer.filter(|&by| by != self.me)?, k.tick))) {
            Some((by, tick)) => format!("{fell}, and {} trades you within {}.", self.name(by), seconds(tick - kill.tick, replay.tickrate)),
            None if others && !pick::traded_within(replay, killer, self.side(), kill.tick, pick::NEVER_TRADED_SECONDS) => format!("{fell}, and nobody trades you."),
            None => format!("{fell}."),
        }
    }

    fn ending(&self, round: &RoundInfo, own_defuse: bool) -> String {
        let (won, side) = (self.won(), self.side());
        match (round.reason.as_str(), won) {
            ("bomb_defused", true) if own_defuse => "That wins the round.",
            ("bomb_defused", true) => "Your team defuses the bomb and wins the round.",
            ("bomb_defused", false) => "The CTs defuse the bomb, and the round is lost.",
            ("target_bombed", true) => "The bomb goes off, and the round is won.",
            ("target_bombed", false) => "The bomb goes off, and the round is lost.",
            ("target_saved", true) => "The Ts run out of time, and the round is won.",
            ("target_saved", false) => "Your team runs out of time, and the round is lost.",
            ("ct_win" | "terrorists_win", true) => "Your team wins the round by killing all of them.",
            ("ct_win" | "terrorists_win", false) => "They kill your whole team, and the round is lost.",
            (_, true) => "Your team wins the round.",
            (_, false) if self.replay().winner == Some(side.other()) => "The round is lost.",
            _ => "The demo doesn't say who won the round.",
        }
        .into()
    }

    // ── The turning point ──

    fn turning_point(&self, t: &Decisive, steamid: u64) -> String {
        let replay = self.replay();
        let called = |id: u64| replay.player_index(id).map_or_else(|| "someone".into(), |p| self.name(p));
        let at = |place: &Option<String>| place.as_deref().map(|p| format!(" {}", spot(&replay.map, p))).unwrap_or_default();
        let (from, to) = (percent(t.before), percent(t.after));
        let kill = if t.death.is_some_and(|d| d.teamkill) { "teamkill" } else { "kill" };
        let what = match t.death {
            None => format!("The plant{}", if self.side() == Side::T { "" } else { " against you" }),
            Some(d) if d.victim == steamid => format!("Your death{}", at(&d.place)),
            Some(d) if d.killer == Some(steamid) => format!("Your {kill} on {}{}", called(d.victim), at(&d.place)),
            Some(d) => match d.killer {
                Some(k) => format!("{}'s {kill} on {}{}", called(k), called(d.victim), at(&d.place)),
                None => format!("{}'s death{}", called(d.victim), at(&d.place)),
            },
        };
        let (own, enemies) = t.alive;
        let left = if t.death.is_some() && own > 0 && enemies > 0 { format!(", with {own}v{enemies} left") } else { String::new() };
        if t.change().abs() < DECIDES {
            return format!("No single moment decides this round. The biggest step is this one: {} takes your team from {from} to {to}{left}.", lower_first(&what));
        }
        let moves = if t.change() < 0.0 { self.one_of(&["drops your team's chance", "cuts your team's chance"]) } else { self.one_of(&["lifts your team's chance", "raises your team's chance"]) };
        format!("{what} {moves} from {from} to {to}{left}.")
    }

    // ── What to do better ──

    /// What was wrong with the player's death, if anything clearly was.
    fn lesson(&self, m: &Mistake) -> Option<Better> {
        let first = m.lesson()?;
        let second = m.reasons.iter().find(|r| *r != first && !m.beside_the_point(r) && !self.covered(first, r));
        let mut said = vec![self.claim(m, first)];
        said.extend(second.map(|r| self.also(m, r)));
        // The film's words: why it matters, then what to do instead.
        for lines in [advice::why(Some(first)), advice::next(Some(first))] {
            said.push(plain(lines[self.seed % lines.len()].0));
        }
        said.extend(self.excuse(m).filter(|_| m.avoidable < CLEARLY_AVOIDABLE).map(|e| format!("In fairness, {e}.")));
        Some(Better { time: self.time(self.about(m, first)), advice: said.join(" ") })
    }

    /// Whether the first reason already says what the other would.
    fn covered(&self, first: &Reason, other: &Reason) -> bool {
        matches!(
            (first, other),
            (Reason::SameEnemy { .. }, Reason::Low { .. })
                | (Reason::NoGun { .. }, Reason::CrosshairOff { .. })
                | (Reason::Ahead, Reason::Pushing { .. })
                | (Reason::Pushing { .. }, Reason::Ahead)
        )
    }

    /// When a reason shows.
    fn about(&self, m: &Mistake, reason: &Reason) -> i32 {
        match reason {
            Reason::Running { shot, .. } => *shot,
            Reason::Pushing { tick, .. } => *tick,
            Reason::Blind { .. } | Reason::NoGun { .. } => m.death - 1,
            _ => m.choice,
        }
    }

    fn killer(&self, m: &Mistake) -> u8 {
        self.replay().kills[m.kill].killer.expect("a mistake has a killer")
    }

    /// "step out", "go looking for them": how they met the enemy, if that was their doing.
    fn went(&self, m: &Mistake) -> Option<&'static str> {
        let sought = m.contact.is_some_and(|c| pick::went_looking(self.take, self.me, self.killer(m), c));
        if sought { Some("go looking for them") } else { m.stepped_out.then_some("step out") }
    }

    fn numbers(&self, tick: i32) -> String {
        let (own, enemies) = pick::alive(self.replay(), self.me, tick);
        format!("{own}v{enemies}")
    }

    fn metres(units: f32) -> String {
        format!("{:.0} m", units / UNITS_PER_METRE)
    }

    /// The main thing that was wrong.
    fn claim(&self, m: &Mistake, reason: &Reason) -> String {
        let killer = self.name(self.killer(m));
        let went = self.went(m);
        let go = went.unwrap_or("show yourself");
        match reason {
            Reason::SameEnemy { damage, .. } => {
                let health = self.take.pose_at(self.me, m.choice.into()).map_or(0, |p| p.health);
                format!("{killer} has already taken {damage} health off you, and on {health} health you {go} again.")
            }
            Reason::TimeWasTheirs => match self.replay().clock_at(m.choice.into()) {
                Clock::Bomb(_) => format!("The bomb is down, so they have to come to you, and you {go} anyway."),
                Clock::Round(left) => format!("They have {} left and no bomb down. They have to hurry, and you {go} first.", words::counted(left.max(1.0) as usize, "second")),
            },
            Reason::Ahead => format!("You're ahead, {}, so they need something to happen. You {go} and offer it.", self.numbers(m.choice)),
            Reason::Pushing { tick, .. } => format!("You're ahead, {}, with no hurry at all, and you run at them.", self.numbers(*tick)),
            Reason::Alone { units, .. } => match went {
                Some(went) => format!("You {went} with your nearest teammate {} away, too far to trade you.", Self::metres(*units)),
                None => format!("Your nearest teammate is {} away, too far to trade you.", Self::metres(*units)),
            },
            Reason::TwoAngles { enemies } => format!("You step out into the view of {} enemies at once.", words::number(enemies.len())),
            Reason::Low { health } => {
                let mates = words::counted(pick::alive(self.replay(), self.me, m.choice).0.saturating_sub(1), "teammate");
                let going = went.map_or("keep moving", |w| w);
                format!("You're on {health} health with {mates} still alive, and you {going}.")
            }
            Reason::Running { .. } => "Your first shot of the fight goes off while you're still running.".into(),
            Reason::NoGun { weapon } => format!("You have {} in your hands when {killer} kills you, not a gun.", held(weapon)),
            Reason::Blind { blind, .. } => {
                let own = self.take.blinded[*blind].by == Some(self.me);
                format!("You're blind from {} flash, and you keep moving towards them.", if own { "your own" } else { "a" })
            }
            Reason::CrosshairOff { degrees } => format!("When {killer} comes into view, your crosshair is {degrees:.0}° away from them."),
            Reason::Unused => format!("You die with {} unused.", self.grenades(m)),
        }
    }

    /// Something else that was wrong, after the main thing.
    fn also(&self, m: &Mistake, reason: &Reason) -> String {
        format!("{} {}.", self.one_of(&["On top of that,", "Also,"]), self.fact(m, reason))
    }

    /// What a reason is made of, as part of a sentence and without blame.
    fn fact(&self, m: &Mistake, reason: &Reason) -> String {
        match reason {
            Reason::SameEnemy { damage, .. } => format!("{} has already taken {damage} health off you", self.name(self.killer(m))),
            Reason::TimeWasTheirs => "time is on your side".into(),
            Reason::Ahead | Reason::Pushing { .. } => format!("your team is {} up", self.numbers(m.choice)),
            Reason::Alone { units, .. } => format!("your nearest teammate is {} away", Self::metres(*units)),
            Reason::TwoAngles { enemies } => format!("{} enemies can see you at once", words::number(enemies.len())),
            Reason::Low { health } => format!("you're down to {health} health"),
            Reason::Running { .. } => "your first shot goes off while you're still running".into(),
            Reason::NoGun { weapon } => format!("you have {} in your hands, not a gun", held(weapon)),
            Reason::Blind { .. } => "you walk on while you're blind".into(),
            Reason::CrosshairOff { degrees } => format!("your crosshair is {degrees:.0}° away from them when they come into view"),
            Reason::Unused => format!("you still have {} on you", self.grenades(m)),
        }
    }

    /// What the demo shows about a death nobody can be blamed for.
    fn worth_knowing(&self, m: &Mistake, death: Option<&Death>) -> Option<String> {
        let shown = |r: &&Reason| !m.beside_the_point(r) && !(m.excuses.flashed.is_some() && matches!(r, Reason::Blind { .. }));
        let mut facts: Vec<String> = m.reasons.iter().filter(shown).map(|r| self.fact(m, r)).collect();
        facts.extend(death.and_then(first_seen));
        facts.truncate(MOST_FACTS);
        (!facts.is_empty()).then(|| format!("Worth knowing: {}.", listed(&facts)))
    }

    fn grenades(&self, m: &Mistake) -> String {
        let state = self.replay().states_at((m.death - 1).into()).into_iter().find(|s| s.player == self.me);
        state.map(|s| s.gear).map_or_else(|| "grenades".into(), |g| words::grenades(g.flashes, g.smokes, g.hes, g.fires))
    }

    /// What speaks for the player.
    fn excuse(&self, m: &Mistake) -> Option<String> {
        let (replay, e) = (self.replay(), &m.excuses);
        if e.pressed && self.side() == Side::Ct {
            Some("the bomb was ticking, so somebody had to go".to_string())
        } else if e.pressed {
            Some("the clock was running out, so somebody had to go".into())
        } else if e.last_alive {
            Some(format!("you were the last one left, {}", self.numbers(m.choice)))
        } else if e.flashed.is_some() {
            Some("an enemy's flash had you blind".into())
        } else if let Some(got) = e.got_one {
            Some(format!("you had just killed {}", self.name(replay.kills[got].victim)))
        } else if e.trade.is_some() {
            Some("your team got the killer right back".into())
        } else {
            None
        }
    }

    /// That the death was nobody's fault, and what there is to know about it.
    fn blameless(&self, m: &Mistake, death: Option<&Death>) -> String {
        let verdict = match self.excuse(m) {
            Some(excuse) => format!("There's little to blame you for in this death: {excuse}."),
            None => "The demo shows nothing you clearly did wrong before this death.".into(),
        };
        match self.worth_knowing(m, death) {
            Some(known) => format!("{verdict} {known}"),
            None => verdict,
        }
    }

    /// The map guide on the place they died at.
    fn place_to_play(&self, m: &Mistake) -> Option<Better> {
        // Who did nothing wrong there doesn't need to be told how it's done.
        if m.lesson().is_none() && self.excuse(m).is_some() {
            return None;
        }
        let pose = self.take.pose_at(self.me, (m.death - 1).into())?;
        let place = self.take.place_of(&pose)?;
        let guide = knowledge::guide(&self.replay().map)?;
        let side = self.side().short();
        let how = guide.advice(place, side)?;
        let called = match place {
            "CTSpawn" => "CT spawn",
            "TSpawn" => "T spawn",
            _ => place,
        };
        Some(Better { time: self.time(m.death), advice: format!("In general, {called} on the {side} side: {how}") })
    }

    fn buys(&self, timeline: &Timeline, steamid: u64) -> Vec<Better> {
        let rounds = economy::rounds(timeline, steamid).unwrap_or_default();
        let here = rounds.iter().filter(|r| r.number == self.replay().round).flat_map(|r| &r.mistakes);
        here.map(|m| Better { time: clock(0.0), advice: format!("{} {}", m.detail, m.kind.advice()) }).collect()
    }

    // ── What went well ──

    fn done_well(&self) -> Vec<String> {
        let replay = self.replay();
        let mut out = Vec::new();
        let best = pick::best_of(replay, self.me);
        let kills = self.kills();
        if let Some(clutch) = best.as_ref().and_then(|b| b.clutch) {
            out.push(format!("You win the round alone against {}.", words::number(clutch.against)));
        }
        if best.as_ref().is_some_and(|b| b.contested_defuse) {
            out.push("You get the defuse done with an enemy still alive.".into());
        }
        if let Some(best) = &best {
            let beats: Vec<_> = best.beats.iter().filter(|b| matches!(b.act, Act::Kill(_))).collect();
            if let [first, .., last] = beats[..]
                && last.after - first.before >= GOOD_KILL
            {
                let count = words::number(beats.len());
                out.push(format!("Your {count} kills bring your team from {} to {}.", percent(first.before), percent(last.after)));
            } else if kills.len() >= 2 {
                out.push(format!("You get {} kills in the round.", words::number(kills.len())));
            }
        }
        out.extend(self.flash_that_helped());
        out.extend(kills.iter().find_map(|&i| self.trade(i)));
        if let [only] = kills[..] {
            let kill = &replay.kills[only];
            let (from, to) = (self.chance(pick::fight_began(self.take, self.me, kill.victim, kill.tick)), self.chance(pick::around(replay, kill.tick).1));
            let opening = replay.kills.iter().all(|k| k.tick >= kill.tick);
            let lifts = (to - from >= GOOD_KILL).then(|| format!("{} to {}", percent(from), percent(to)));
            match (opening, lifts) {
                (true, Some(lifts)) => out.push(format!("You get the first kill of the round, which lifts your team from {lifts}.")),
                (true, None) => out.push("You get the first kill of the round.".into()),
                (false, Some(lifts)) => out.push(format!("Your kill on {} lifts your team from {lifts}.", self.name(kill.victim))),
                (false, None) => {}
            }
        }
        out.truncate(MOST_DONE_WELL);
        out
    }

    /// An enemy killed while blind from the player's flash.
    fn flash_that_helped(&self) -> Option<String> {
        let replay = self.replay();
        let mine = self.take.blinded.iter().filter(|b| b.by == Some(self.me) && self.is_enemy(b.who));
        mine.filter_map(|b| {
            let until = b.tick + (b.seconds * replay.tickrate) as i32;
            let kill = replay.kills.iter().find(|k| k.victim == b.who && (b.tick + 1..until.min(replay.end_tick + 1)).contains(&k.tick))?;
            let by = kill.killer.filter(|&k| !self.is_enemy(k))?;
            let who = self.name(b.who);
            Some(if by == self.me { format!("You flash {who} and kill them while they're blind.") } else { format!("Your flash blinds {who}, and {} kills them in it.", self.name(by)) })
        })
        .next()
    }

    /// A kill of whoever had just killed a teammate.
    fn trade(&self, kill: usize) -> Option<String> {
        let replay = self.replay();
        let Kill { tick, victim, .. } = replay.kills[kill];
        let soon = (pick::TRADE_SECONDS * replay.tickrate) as i32;
        let fell = replay.kills.iter().rfind(|k| k.killer == Some(victim) && k.victim != self.me && !self.is_enemy(k.victim) && (tick - soon..tick).contains(&k.tick))?;
        Some(format!("You trade {} within {}.", self.name(fell.victim), seconds(tick - fell.tick, replay.tickrate)))
    }
}

/// Who had whom in view first, where it was the killer.
fn first_seen(d: &Death) -> Option<String> {
    match (d.victim_saw_seconds, d.killer_saw_seconds) {
        (Some(you), Some(they)) if they - you > AT_ONCE => Some(format!("they have you in view {:.1} s before you see them", they - you)),
        (None, Some(_)) if !d.through_smoke && !d.wallbang => Some("you never have them in view".into()),
        _ => None,
    }
}

/// "a knife", "a grenade", "the bomb".
fn held(weapon: &str) -> &'static str {
    match weapons::kind(weapon) {
        Kind::Knife => "a knife",
        Kind::Grenade(_) => "a grenade",
        _ => "the bomb",
    }
}

/// "Your death" in the middle of a sentence. A name keeps its letters.
fn lower_first(what: &str) -> String {
    match what.split_once(' ') {
        Some((first @ ("Your" | "The"), rest)) => format!("{} {rest}", first.to_lowercase()),
        _ => what.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_places_own_name_is_readable() {
        assert_eq!(spot("de_inferno", "TRamp"), "at T Ramp");
        assert_eq!(spot("de_dust2", "Extended A"), "at Extended A");
        assert_eq!(spot("de_dust2", "CTSpawn"), "in CT spawn");
    }

    use cs2_analysis::replay::{Bomb, Frame, Player, State};
    use cs2_analysis::timeline::RoundPlayer;
    use cs2_moments::take::{Instant, Pose};

    /// Two Ts (1, 2) against two CTs (3, 4), all standing still at 64 ticks a
    /// second. `deaths` are (victim, killer, second), by player index.
    fn round(reason: &str, winner: Side, deaths: &[(u8, u8, i32)], end: i32) -> (Take, Timeline) {
        let side = |i: u8| if i < 2 { Side::T } else { Side::Ct };
        let kill = |&(victim, killer, at): &(u8, u8, i32)| Kill {
            tick: at * 64,
            killer: Some(killer),
            victim,
            weapon: "ak47".into(),
            headshot: false,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        };
        let stands = |player: u8| State { player, x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, health: 100, blinded: false, weapon: None, gear: Default::default() };
        let alive = |tick: i32| (0..4u8).filter(move |p| !deaths.iter().any(|d| d.0 == *p && tick >= d.2 * 64));
        let frames = (0..(end + 5) * 32).map(|i| Frame { tick: i * 2, states: alive(i * 2).map(stands).collect() }).collect();
        let replay = Replay {
            map: "de_test".into(),
            tickrate: 64.0,
            round: 1,
            live_tick: 0,
            timers: Default::default(),
            first_tick: 0,
            last_tick: (end + 5) * 64,
            end_tick: end * 64,
            winner: Some(winner),
            players: (0..4u8).map(|i| Player { steamid: u64::from(i) + 1, name: format!("p{}", i + 1), side: side(i) }).collect(),
            frames,
            shots: vec![],
            kills: deaths.iter().map(kill).collect(),
            grenades: vec![],
            smokes: vec![],
            fires: vec![],
            bomb: vec![],
        };
        let pose = |player: u8| Pose { player, at: [525.0 * f32::from(player), 0.0, 0.0], health: 100, ..Default::default() };
        let instants = (0..(end + 5) * 64).map(|tick| Instant { tick, poses: alive(tick).map(pose).collect() }).collect();
        let take = Take { replay, instants, places: vec![String::new()], hits: vec![], blinded: vec![] };
        let players = (0..4u8).map(|i| RoundPlayer { steamid: u64::from(i) + 1, side: side(i).short().into(), ..Default::default() }).collect();
        let info = RoundInfo { number: 1, winner: winner.short().into(), reason: reason.into(), seconds: end as f32, players, ..Default::default() };
        let death = |&(victim, killer, at): &(u8, u8, i32)| Death {
            round: 1,
            seconds: at as f32,
            after_round_end: at > end,
            victim: u64::from(victim) + 1,
            victim_side: side(victim).short().into(),
            killer: Some(u64::from(killer) + 1),
            weapon: "ak47".into(),
            ..Default::default()
        };
        let timeline = Timeline { rounds: vec![info], deaths: deaths.iter().map(death).collect(), ..Default::default() };
        (take, timeline)
    }

    fn told(round: &(Take, Timeline), steamid: u64) -> Explanation {
        tell(&round.0, None, &round.1, steamid, 1).unwrap()
    }

    #[test]
    fn a_round_is_told_from_the_players_side() {
        let r = round("terrorists_win", Side::T, &[(2, 0, 20), (0, 3, 22), (3, 1, 24)], 24);
        let (first, trader, loser) = (told(&r, 1), told(&r, 2), told(&r, 4));
        assert!(first.what_happened.contains("p3") && first.what_happened.contains("and p2 trades you within two seconds"), "{}", first.what_happened);
        assert!(first.what_happened.ends_with("Your team wins the round by killing all of them."), "{}", first.what_happened);
        assert!(trader.done_well.iter().any(|w| w == "You trade p1 within two seconds."), "{:?}", trader.done_well);
        assert!(loser.what_happened.contains("kills you") || loser.what_happened.contains("You die"), "{}", loser.what_happened);
        assert!(loser.what_happened.ends_with("They kill your whole team, and the round is lost."), "{}", loser.what_happened);
        assert!(loser.turning_point.contains('%') && loser.turning_time.is_some());
    }

    #[test]
    fn a_death_after_the_round_is_no_lesson() {
        let r = round("target_bombed", Side::T, &[(2, 0, 10), (3, 0, 32)], 30);
        let e = told(&r, 4);
        assert!(e.what_happened.ends_with("You die after that, which costs nothing."), "{}", e.what_happened);
        assert!(e.better.is_empty());
        assert_eq!(e.blameless.as_deref(), Some("Nothing stands out that you clearly should have done differently."));
    }

    #[test]
    fn the_last_death_ends_the_round_and_not_after_it() {
        let r = round("ct_win", Side::Ct, &[(0, 2, 10), (1, 3, 20)], 20);
        let e = told(&r, 2);
        assert!(!e.what_happened.contains("after that"), "{}", e.what_happened);
        assert!(e.what_happened.contains("You're the last one left, 1v2."), "{}", e.what_happened);
    }

    #[test]
    fn a_bomb_that_goes_off_loses_the_ct_round() {
        let mut r = round("target_bombed", Side::T, &[], 60);
        r.0.replay.bomb = vec![Bomb { tick: 20 * 64, action: BombAction::Planted, x: 0.0, y: 0.0, z: 0.0 }];
        r.1.rounds[0].bomb_planted = Some(20.0);
        let said = told(&r, 3).what_happened;
        assert!(said.ends_with("The bomb goes off, and the round is lost. You're still alive at that point."), "{said}");
    }

    #[test]
    fn a_teamkill_that_decides_the_round_is_called_one() {
        let mut r = round("ct_win", Side::Ct, &[(0, 1, 10)], 20);
        r.1.deaths[0].teamkill = true;
        assert!(told(&r, 3).turning_point.to_lowercase().contains("p2's teamkill on p1"), "{}", told(&r, 3).turning_point);
        assert!(told(&r, 2).turning_point.to_lowercase().contains("your teamkill on p1"), "{}", told(&r, 2).turning_point);
    }

    #[test]
    fn a_stranger_gets_no_explanation() {
        let r = round("ct_win", Side::Ct, &[], 20);
        assert!(tell(&r.0, None, &r.1, 99, 1).is_err());
    }

    #[test]
    fn advice_drops_the_films_lead_ins() {
        assert_eq!(plain("Homework. Ten minutes of stopping."), "Ten minutes of stopping.");
        assert_eq!(plain("So, next time: aim at the corner first."), "Aim at the corner first.");
        assert_eq!(plain("Next time, stand still."), "Next time, stand still.");
    }

    #[test]
    fn lists_read_like_sentences() {
        let l = |items: &[&str]| listed(&items.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!([l(&["a"]), l(&["a", "b"]), l(&["a", "b", "c"])], ["a", "a and b", "a, b and c"]);
    }
}
