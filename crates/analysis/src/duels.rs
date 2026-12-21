//! Opening duels and clutches, read off a match's timeline from one
//! player's side.

use std::ops::AddAssign;

use crate::timeline::{Death, RoundInfo, RoundPlayer, Timeline};

/// Clutches grouped by how many opponents were left: 1v1 … 1v5 (5 or more).
pub const CLUTCH_SIZES: usize = 5;

/// Rounds a player was left as the last alive on their side, against at
/// least one opponent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Clutches {
    pub played: u32,
    pub won: u32,
    /// Lost, but the player lived through the round.
    pub saved: u32,
    /// Kills from becoming last alive to the round being decided.
    pub kills: u32,
}

impl Clutches {
    pub fn lost(self) -> u32 {
        self.played - self.won
    }
}

impl AddAssign for Clutches {
    fn add_assign(&mut self, o: Self) {
        self.played += o.played;
        self.won += o.won;
        self.saved += o.saved;
        self.kills += o.kills;
    }
}

/// One round a player was left as the last alive on their side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clutch {
    pub round: i32,
    /// Opponents alive when the player was left alone.
    pub opponents: usize,
    pub won: bool,
    /// Lost, but the player lived through the round.
    pub saved: bool,
    /// Kills from being left alone to the round being decided.
    pub kills: u32,
}

/// `steamid`'s clutches in a match, round by round (see [`Duels::of`]).
pub fn clutches(timeline: &Timeline, steamid: u64) -> Vec<Clutch> {
    timeline
        .rounds
        .iter()
        .filter_map(|round| {
            let me = round.players.iter().find(|p| p.steamid == steamid)?;
            clutch_in(round, me, &deaths_in(timeline, round))
        })
        .collect()
}

/// The deaths of `round`, in the order they happened.
fn deaths_in<'a>(timeline: &'a Timeline, round: &RoundInfo) -> Vec<&'a Death> {
    timeline.deaths.iter().filter(|x| x.round == round.number).collect()
}

/// The clutch `me` played in `round`, if they were left alone in it.
fn clutch_in(round: &RoundInfo, me: &RoundPlayer, deaths: &[&Death]) -> Option<Clutch> {
    let steamid = me.steamid;
    // The teammate's death that left the player alone, before they died.
    // Deaths at the same moment count together: a death's own `alive_team`
    // doesn't know of the others.
    let mut mine = round.players.iter().filter(|p| p.side == me.side).count();
    let mut opponents = round.players.len() - mine;
    let mut from = 0;
    while from < deaths.len() {
        let to = from + deaths[from..].iter().take_while(|x| x.seconds == deaths[from].seconds).count();
        let mut teammate_died = false;
        for x in &deaths[from..to] {
            if x.after_round_end || x.victim == steamid {
                return None;
            }
            if x.victim_side == me.side {
                mine = mine.saturating_sub(1);
                teammate_died = true;
            } else {
                opponents = opponents.saturating_sub(1);
            }
        }
        if teammate_died && mine == 1 {
            if opponents == 0 {
                return None;
            }
            let won = round.winner == me.side;
            let kills = deaths[to..]
                .iter()
                .take_while(|x| !x.after_round_end)
                .filter(|x| x.killer == Some(steamid) && !x.teamkill)
                .count() as u32;
            return Some(Clutch { round: round.number, opponents, won, saved: !won && !me.died, kills });
        }
        from = to;
    }
    None
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Duels {
    /// Rounds the player was in.
    pub rounds: u32,
    /// The round's first kill was the player's, or the player was its victim.
    pub opening_kills: u32,
    pub opening_deaths: u32,
    /// Of the opening deaths, the ones a teammate traded.
    pub opening_deaths_traded: u32,
    /// Rounds the player's side won after the player's opening kill, and
    /// after their opening death.
    pub won_after_opening_kill: u32,
    pub won_after_opening_death: u32,
    /// By opponents left, from 1v1 on.
    pub clutches: [Clutches; CLUTCH_SIZES],
}

impl Duels {
    /// `steamid`'s opening duels and clutches in a match. An opening duel is
    /// a kill by an opponent: a first death by a fall, the player's own
    /// grenade or a teammate is none. The size of a clutch is fixed when the
    /// player becomes last alive: a 1v3 stays a 1v3 after they kill two. A
    /// side that starts a round alone never becomes last alive, so that is
    /// no clutch.
    pub fn of(timeline: &Timeline, steamid: u64) -> Self {
        let mut d = Duels::default();
        for round in &timeline.rounds {
            let Some(me) = round.players.iter().find(|p| p.steamid == steamid) else { continue };
            d.rounds += 1;
            let won = round.winner == me.side;
            let deaths = deaths_in(timeline, round);

            if let Some(first) = deaths.iter().find(|x| x.opening).filter(|x| x.killer.is_some() && !x.teamkill) {
                if first.victim == steamid {
                    d.opening_deaths += 1;
                    d.opening_deaths_traded += u32::from(first.traded);
                    d.won_after_opening_death += u32::from(won);
                } else if first.killer == Some(steamid) {
                    d.opening_kills += 1;
                    d.won_after_opening_kill += u32::from(won);
                }
            }

            let Some(clutch) = clutch_in(round, me, &deaths) else { continue };
            let c = &mut d.clutches[clutch.opponents.min(CLUTCH_SIZES) - 1];
            c.played += 1;
            c.won += u32::from(clutch.won);
            c.saved += u32::from(clutch.saved);
            c.kills += clutch.kills;
        }
        d
    }

    /// Every clutch, whatever its size.
    pub fn all_clutches(&self) -> Clutches {
        let mut all = Clutches::default();
        for c in self.clutches {
            all += c;
        }
        all
    }
}

impl AddAssign for Duels {
    fn add_assign(&mut self, o: Self) {
        self.rounds += o.rounds;
        self.opening_kills += o.opening_kills;
        self.opening_deaths += o.opening_deaths;
        self.opening_deaths_traded += o.opening_deaths_traded;
        self.won_after_opening_kill += o.won_after_opening_kill;
        self.won_after_opening_death += o.won_after_opening_death;
        for (c, o) in self.clutches.iter_mut().zip(o.clutches) {
            *c += o;
        }
    }
}

impl<'a> std::iter::Sum<&'a Duels> for Duels {
    fn sum<I: Iterator<Item = &'a Duels>>(iter: I) -> Self {
        let mut total = Duels::default();
        for d in iter {
            total += *d;
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::{Death, RoundInfo, RoundPlayer};

    fn player(steamid: u64, side: &str, died: bool) -> RoundPlayer {
        RoundPlayer { steamid, side: side.into(), died, ..Default::default() }
    }

    fn death(round: i32, victim: u64, side: &str, killer: u64) -> Death {
        Death { round, victim, victim_side: side.into(), killer: Some(killer), ..Default::default() }
    }

    /// Me (1) and a teammate (2) on CT against 8 and 9.
    fn round(number: i32, winner: &str, me_died: bool, deaths: Vec<Death>) -> (RoundInfo, Vec<Death>) {
        let players = vec![player(1, "CT", me_died), player(2, "CT", true), player(8, "T", false), player(9, "T", false)];
        (RoundInfo { number, winner: winner.into(), players, ..Default::default() }, deaths)
    }

    fn timeline(rounds: Vec<(RoundInfo, Vec<Death>)>) -> Timeline {
        let mut t = Timeline::default();
        for (r, mut deaths) in rounds {
            if let Some(first) = deaths.first_mut().filter(|d| !d.after_round_end) {
                first.opening = true;
            }
            // One after the other, unless the test set when.
            for (i, d) in deaths.iter_mut().enumerate().filter(|(_, d)| d.seconds == 0.0) {
                d.seconds = (i + 1) as f32;
            }
            t.rounds.push(r);
            t.deaths.extend(deaths);
        }
        t
    }

    #[test]
    fn a_clutch_is_counted_by_the_opponents_left_when_alone() {
        let t = timeline(vec![
            // 2 dies, leaving me in a 1v2 that I win with two kills.
            round(1, "CT", false, vec![
                death(1, 2, "CT", 8),
                death(1, 8, "T", 1),
                death(1, 9, "T", 1),
            ]),
            // I kill 8 first, 2 dies: a 1v1 I lose but live through.
            round(2, "T", false, vec![death(2, 8, "T", 1), death(2, 2, "CT", 9)]),
            // I die first: no clutch, and the death is traded.
            round(3, "T", true, vec![Death { traded: true, ..death(3, 1, "CT", 8) }]),
            // A kill after the round is decided leaves nobody in a clutch.
            round(4, "T", false, vec![Death { after_round_end: true, ..death(4, 2, "CT", 9) }]),
        ]);
        let d = Duels::of(&t, 1);
        assert_eq!(d.rounds, 4);
        assert_eq!(d.clutches[1], Clutches { played: 1, won: 1, saved: 0, kills: 2 });
        assert_eq!(d.clutches[0], Clutches { played: 1, won: 0, saved: 1, kills: 0 });
        assert_eq!(d.all_clutches(), Clutches { played: 2, won: 1, saved: 1, kills: 2 });
        assert_eq!(
            clutches(&t, 1),
            [
                Clutch { round: 1, opponents: 2, won: true, saved: false, kills: 2 },
                Clutch { round: 2, opponents: 1, won: false, saved: true, kills: 0 },
            ],
            "round by round, as the totals count them"
        );
        assert_eq!((d.opening_kills, d.won_after_opening_kill), (1, 0));
        assert_eq!((d.opening_deaths, d.opening_deaths_traded, d.won_after_opening_death), (1, 1, 0));
        // The teammate died first in round 1; round 4's death came after it ended.
        let mate = Duels::of(&t, 2);
        assert_eq!(mate.opening_deaths, 1);
        // My death in round 3 left them in a 1v2, which they lost and died in.
        assert_eq!(mate.clutches[1], Clutches { played: 1, won: 0, saved: 0, kills: 0 });
    }

    #[test]
    fn deaths_at_the_same_moment_count_together() {
        let players = |me_died| vec![
            player(1, "CT", me_died),
            player(2, "CT", true),
            player(3, "CT", true),
            player(8, "T", false),
            player(9, "T", false),
        ];
        let at = |seconds, d: Death| Death { seconds, ..d };
        let t = timeline(vec![
            // One grenade kills both teammates: a 1v2.
            (RoundInfo { number: 1, winner: "T".into(), players: players(false), ..Default::default() }, vec![
                at(5.0, death(1, 2, "CT", 8)),
                at(5.0, death(1, 3, "CT", 8)),
            ]),
            // 3 dies, then 2 and 8 trade at once: a 1v1, and 9 is my one kill in it.
            (RoundInfo { number: 2, winner: "CT".into(), players: players(false), ..Default::default() }, vec![
                at(3.0, death(2, 3, "CT", 9)),
                at(7.0, death(2, 2, "CT", 8)),
                at(7.0, death(2, 8, "T", 2)),
                at(9.0, death(2, 9, "T", 1)),
            ]),
            // I die with my last teammate: nobody is left to clutch.
            (RoundInfo { number: 3, winner: "T".into(), players: players(true), ..Default::default() }, vec![
                at(3.0, death(3, 3, "CT", 9)),
                at(7.0, death(3, 2, "CT", 8)),
                at(7.0, death(3, 1, "CT", 8)),
            ]),
        ]);
        let d = Duels::of(&t, 1);
        assert_eq!(d.clutches[1], Clutches { played: 1, won: 0, saved: 1, kills: 0 });
        assert_eq!(d.clutches[0], Clutches { played: 1, won: 1, saved: 0, kills: 1 });
        assert_eq!(d.all_clutches().played, 2);
    }

    #[test]
    fn a_first_death_without_an_opponent_is_no_opening_duel() {
        let t = timeline(vec![
            // My own grenade.
            round(1, "T", true, vec![Death { killer: None, ..death(1, 1, "CT", 0) }]),
            // A teammate kills me, and I kill a teammate.
            round(2, "T", true, vec![Death { teamkill: true, ..death(2, 1, "CT", 2) }]),
            round(3, "T", false, vec![Death { teamkill: true, ..death(3, 2, "CT", 1) }]),
        ]);
        let d = Duels::of(&t, 1);
        assert_eq!((d.rounds, d.opening_kills, d.opening_deaths, d.opening_deaths_traded), (3, 0, 0, 0));
    }

    #[test]
    fn duels_add_up_over_matches() {
        let t = timeline(vec![round(1, "CT", false, vec![death(1, 2, "CT", 8)])]);
        let one = Duels::of(&t, 1);
        let two: Duels = [one, one].iter().sum();
        assert_eq!(two.rounds, 2);
        assert_eq!(two.clutches[1].played, 2);
    }
}
