//! Impact rating: how much each player moved their team's chance of winning
//! the round, kill by kill.
//!
//! Every moment of a round has a chance that the T side wins it, given who
//! is alive and whether the bomb is down. A kill changes that chance: the
//! victim loses the change, and the enemies who damaged them share it by
//! damage dealt. Planting the bomb earns its change too. The rating is the
//! sum per round, in percentage points: +2 means two points of win
//! probability added every round.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::timeline::{self, Inputs};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImpactStats {
    /// Rounds the player was alive in when they went live.
    pub rounds: u32,
    /// Win probability added over those rounds, each round counting from −1 to 1.
    pub win_prob_added: f32,
    /// Percentage points of win probability added per round.
    pub rating: f32,
}

/// What moved a player's win probability.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwingKind {
    /// Their damage in an enemy's death: the whole change if they dealt it all.
    #[default]
    Kill,
    /// Their own death.
    Death,
    /// A teammate they killed: the change counts against them.
    TeamKill,
    /// Planting the bomb.
    Plant,
}

/// One change to one player's win probability: the match's events add up
/// to each player's `win_prob_added`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SwingEvent {
    pub player: u64,
    /// From 1, as in the timeline.
    pub round: i32,
    /// Seconds into the round, from freeze time ending.
    pub seconds: f32,
    pub kind: SwingKind,
    /// The victim of a kill or team kill, the killer of a death (if any).
    pub other: Option<u64>,
    /// Players alive on the player's side and the enemy's just before it.
    pub alive: (u32, u32),
    /// The bomb was down before it.
    pub planted: bool,
    /// Their share of a kill by damage dealt; 1 for the rest.
    pub share: f32,
    /// For a kill: they landed it, not only damaged the victim (who may
    /// have died to a teammate, the bomb or a fall).
    pub killed: bool,
    /// Win probability it added to the player, from −1 to 1: the change to
    /// their side's chance, times `share`.
    pub change: f32,
}

impl Default for SwingEvent {
    fn default() -> Self {
        Self { player: 0, round: 0, seconds: 0.0, kind: SwingKind::Kill, other: None, alive: (0, 0), planted: false, share: 1.0, killed: false, change: 0.0 }
    }
}

/// The chance that the T side wins a round with `t` and `ct` players alive.
///
/// A logistic fit to 8,240 round states from 50 Premier and FACEIT matches
/// around 15,000 rating, where it is within a few points of what happened
/// for every state seen 50 times or more.
pub fn t_win_probability(t: u32, ct: u32, planted: bool) -> f64 {
    match (t, ct, planted) {
        (_, 0, _) => return 1.0,
        // With the bomb down, the last T dying doesn't end the round.
        (0, _, false) => return 0.0,
        _ => {}
    }
    let (t, ct, planted) = (f64::from(t), f64::from(ct), f64::from(u8::from(planted)));
    let lead = t - ct;
    let logit = -0.0517 + 0.4948 * lead + 0.8138 * planted + 0.3014 * planted * lead + 3.6613 * lead / (t + ct);
    1.0 / (1.0 + (-logit).exp())
}

/// How much planting the bomb raises the T side's odds.
fn plant_value(t: u32, ct: u32) -> f64 {
    t_win_probability(t, ct, true) - t_win_probability(t, ct, false)
}

/// Every player's impact over the match, and the events it adds up from,
/// in the order they happened.
pub fn compute(inp: &Inputs) -> (HashMap<u64, ImpactStats>, Vec<SwingEvent>) {
    let mut out: HashMap<u64, ImpactStats> = HashMap::new();
    let mut events = Vec::new();
    let deaths = timeline::deaths_of(inp.rounds, inp.kills);
    let roster: HashSet<u64> = inp.snapshots.keys().map(|(_, id)| *id).collect();
    for (i, round) in inp.rounds.iter().enumerate() {
        let live = timeline::live_tick(round);
        // Who is on which side, and still alive.
        let mut alive: HashMap<u64, bool> = roster
            .iter()
            .filter_map(|id| inp.snapshots.get(&(live, *id)).filter(|s| s.health > 0).map(|s| (*id, s)))
            .filter_map(|(id, s)| match timeline::side(s.side) {
                "T" => Some((id, true)),
                "CT" => Some((id, false)),
                _ => None,
            })
            .collect();
        let is_t: HashMap<u64, bool> = alive.clone();
        for id in is_t.keys() {
            out.entry(*id).or_default().rounds += 1;
        }
        let count = |alive: &HashMap<u64, bool>, t: bool| alive.values().filter(|side| **side == t).count() as u32;
        let (mut t, mut ct) = (count(&alive, true), count(&alive, false));
        let plant = inp
            .bomb
            .iter()
            .filter(|b| b.event == "finish_plant" && b.tick >= live && b.tick <= round.end_tick)
            .min_by_key(|b| b.tick);
        let mut planted = false;
        let number = i as i32 + 1;
        let seconds = |tick: i32| (tick - live) as f32 / inp.tickrate;
        let mut add = |player: u64, change: f64, event: SwingEvent| {
            out.entry(player).or_default().win_prob_added += change as f32;
            events.push(SwingEvent { player, round: number, change: change as f32, ..event });
        };
        let plant_event = |tick: i32, t: u32, ct: u32| SwingEvent {
            seconds: seconds(tick),
            kind: SwingKind::Plant,
            alive: (t, ct),
            ..Default::default()
        };
        // For the T side if `for_t`, else for the CT side.
        let signed = |change: f64, for_t: bool| if for_t { change } else { -change };

        // Only while the round is undecided: later kills change nothing.
        for (k, victim, _) in deaths.iter().filter(|(k, _, r)| *r == i && k.tick <= round.end_tick) {
            if let Some(b) = plant.filter(|b| !planted && b.tick <= k.tick) {
                planted = true;
                if let Some(planter) = b.steamid {
                    add(planter, plant_value(t, ct), plant_event(b.tick, t, ct));
                }
            }
            let Some(victim_is_t) = alive.remove(victim) else { continue };
            // The situation before the kill, from the victim's side and their enemies'.
            let (theirs, enemies) = if victim_is_t { ((t, ct), (ct, t)) } else { ((ct, t), (t, ct)) };
            let event = SwingEvent { seconds: seconds(k.tick), alive: theirs, planted, ..Default::default() };
            let enemies = SwingEvent { alive: enemies, ..event };
            let before = t_win_probability(t, ct, planted);
            if victim_is_t { t -= 1 } else { ct -= 1 }
            // What the victim's side lost.
            let lost = -signed(t_win_probability(t, ct, planted) - before, victim_is_t);
            let killer = timeline::killer_of(k, *victim);
            if let Some(teammate) = killer.filter(|id| is_t.get(id) == Some(&victim_is_t)) {
                // A team kill is the killer's loss, not the victim's.
                add(teammate, -lost, SwingEvent { kind: SwingKind::TeamKill, other: Some(*victim), ..event });
                continue;
            }
            add(*victim, -lost, SwingEvent { kind: SwingKind::Death, other: killer, ..event });
            let enemy = |id: Option<u64>| id.filter(|id| is_t.get(id) == Some(&!victim_is_t));
            let mut damage: HashMap<u64, i32> = HashMap::new();
            for d in inp.damages.iter().filter(|d| d.victim_steamid == Some(*victim) && d.tick >= live && d.tick <= k.tick) {
                if let Some(attacker) = enemy(d.attacker_steamid) {
                    *damage.entry(attacker).or_default() += timeline::dealt(d);
                }
            }
            let total: i32 = damage.values().sum();
            if total > 0 {
                for (attacker, dealt) in damage {
                    let share = f64::from(dealt) / f64::from(total);
                    let killed = killer == Some(attacker);
                    add(attacker, lost * share, SwingEvent { other: Some(*victim), share: share as f32, killed, ..enemies });
                }
            } else if let Some(killer) = enemy(killer) {
                add(killer, lost, SwingEvent { other: Some(*victim), killed: true, ..enemies });
            }
        }
        if let Some(b) = plant.filter(|_| !planted)
            && let Some(planter) = b.steamid
        {
            add(planter, plant_value(t, ct), plant_event(b.tick, t, ct));
        }
    }
    for stats in out.values_mut() {
        stats.rating = if stats.rounds == 0 { 0.0 } else { 100.0 * stats.win_prob_added / stats.rounds as f32 };
    }
    (out, events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use awpy::{BombEvent, Damage, Kill, PlayerState, Round};

    const T: &str = "terrorist";
    const CT: &str = "counter-terrorist";

    #[test]
    fn the_odds_follow_the_players_alive_and_the_bomb() {
        assert!((t_win_probability(5, 5, false) - 0.49).abs() < 0.01);
        assert!(t_win_probability(5, 4, false) > t_win_probability(5, 5, false));
        assert!(t_win_probability(2, 2, true) > t_win_probability(2, 2, false));
        assert_eq!(t_win_probability(1, 0, false), 1.0);
        assert_eq!(t_win_probability(0, 2, false), 0.0);
        let after_plant = t_win_probability(0, 2, true);
        assert!(after_plant > 0.0 && after_plant < 0.1, "the bomb can still go off");
    }

    #[test]
    fn kills_are_shared_by_damage_and_cost_the_victim() {
        let round = Round { round_num: 1, start_tick: Some(0), freeze_end_tick: Some(100), end_tick: 1000, ..Default::default() };
        let rounds = [&round];
        let state = |id: u64, side: &'static str| {
            ((100, id), PlayerState { tick: 100, steamid: Some(id), side: Some(side), health: 100, ..Default::default() })
        };
        // T players 1 and 2 against CT players 8 and 9.
        let snapshots: HashMap<(i32, u64), PlayerState> = [state(1, T), state(2, T), state(8, CT), state(9, CT)].into();
        let kill = |tick, attacker: u64, victim: u64| Kill {
            tick,
            attacker_steamid: Some(attacker),
            victim_steamid: Some(victim),
            ..Default::default()
        };
        let hit = |tick, attacker: u64, victim: u64, dmg| Damage {
            tick,
            attacker_steamid: Some(attacker),
            victim_steamid: Some(victim),
            dmg_health: dmg,
            health_pre: 100,
            ..Default::default()
        };
        // 2 takes 8 down to 25, 1 finishes them; 1 plants; 9 kills 2 after the round is decided.
        let kills = vec![kill(300, 1, 8), kill(1100, 9, 2)];
        let damages = vec![hit(200, 2, 8, 75), hit(300, 1, 8, 25)];
        let bomb = vec![BombEvent { tick: 500, event: "finish_plant".into(), steamid: Some(1), ..Default::default() }];
        let (impact, events) = compute(&Inputs {
            tickrate: 64.0,
            rounds: &rounds,
            kills: &kills,
            damages: &damages,
            bomb: &bomb,
            snapshots: &snapshots,
            sightings: &[],
            contacts: &[],
            frames: &[],
            places: &[],
        });
        let kill_value = t_win_probability(2, 1, false) - t_win_probability(2, 2, false);
        let plant_value = t_win_probability(2, 1, true) - t_win_probability(2, 1, false);
        let near = |id: u64, expected: f64| {
            let got = f64::from(impact[&id].win_prob_added);
            assert!((got - expected).abs() < 1e-5, "player {id}: {got} vs {expected}");
        };
        near(1, 0.25 * kill_value + plant_value);
        near(2, 0.75 * kill_value);
        near(8, -kill_value);
        near(9, 0.0);
        assert_eq!(impact[&2].rounds, 1);
        // The events add up to the total, and say what happened.
        let of = |id: u64| events.iter().filter(move |e| e.player == id);
        for (id, stats) in &impact {
            let sum: f32 = of(*id).map(|e| e.change).sum();
            assert!((sum - stats.win_prob_added).abs() < 1e-6);
        }
        let kinds = |id: u64| of(id).map(|e| (e.kind, e.other, e.alive, e.planted)).collect::<Vec<_>>();
        assert_eq!(kinds(1), [(SwingKind::Kill, Some(8), (2, 2), false), (SwingKind::Plant, None, (2, 1), false)]);
        assert_eq!(kinds(8), [(SwingKind::Death, Some(1), (2, 2), false)]);
        assert!(kinds(9).is_empty(), "the kill after the round was decided");
        let assist = of(2).next().expect("player 2's share of the kill");
        assert_eq!((assist.round, assist.share, assist.seconds, assist.killed), (1, 0.75, 200.0 / 64.0, false));
        assert!(of(1).next().expect("player 1's kill").killed, "player 1 landed it");
        assert!((f64::from(impact[&8].rating) + 100.0 * kill_value).abs() < 1e-3);
    }
}
