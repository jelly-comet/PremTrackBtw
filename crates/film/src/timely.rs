//! Finds sentences the picture contradicts: true of the match, but said before
//! it happens or after it has changed. Only the finished edit knows that.

use crate::claim::{Claim, UNITS_PER_METRE};
use crate::overlay::written;
use crate::pick;
use crate::plan::{Line, Part, Plan, Scene};
use crate::take::Take;
use crate::words::number;

/// A word and what it is about are together when they are this close, in seconds.
const HEARD: f32 = 0.25;
/// Hardly moving for longer than this, the film seems to hang, in seconds.
const LONGEST_STILL: f32 = 4.0;
/// A distance may be this much off what is shown, in metres.
const ABOUT: f32 = 1.5;
/// Told more than this many seconds of the round after it, a kill is told late.
const LATE: f64 = 0.7;

/// The places in [`Plan::lines`] of what is said at the wrong moment.
pub fn untimely(plan: &Plan, takes: &[Take]) -> Vec<usize> {
    let told = |l: &Line| matches!(l.part_of, Some(Part::Best | Part::Mistake));
    (0..plan.lines.len()).filter(|&i| told(&plan.lines[i]) && !fits(plan, &takes[plan.lines[i].take], &plan.lines[i])).collect()
}

/// The place of a remark that makes the coach late for a kill: what is said
/// before the kill can wait, or go.
pub fn in_the_way(plan: &Plan) -> Option<usize> {
    let late = |line: &Line| {
        let kill = line.claims.iter().any(|c| matches!(c, Claim::Killed { tick, killer, .. } if *killer == plan.hero && Some(*tick) >= line.about));
        let (Some(about), Some((_, tick))) = (line.about, plan.at(line.start)) else { return false };
        kill && tick - f64::from(about) > LATE * 64.0
    };
    (1..plan.lines.len()).find(|&i| plan.lines[i - 1].spare >= 3 && plan.lines[i - 1].part_of == plan.lines[i].part_of && late(&plan.lines[i])).map(|i| i - 1)
}

/// A remark over a picture that hardly moves for too long before a mistake.
pub fn stuck(plan: &Plan) -> Option<usize> {
    let step = 0.1;
    let still = |from: f32| {
        let (a, b) = (plan.at(from)?, plan.at(from + LONGEST_STILL)?);
        (a.0.part == Part::Mistake && b.0.part == Part::Mistake && a.0.take == b.0.take && (0.0..16.0).contains(&(b.1 - a.1))).then_some(from)
    };
    let from = (0..(plan.seconds / step) as usize).find_map(|i| still(i as f32 * step))?;
    // The last that can go and is heard while it stands.
    (0..plan.lines.len()).rev().find(|&i| {
        let line = &plan.lines[i];
        line.spare >= 2 && line.part_of == Some(Part::Mistake) && line.start < from + LONGEST_STILL && line.end > from
    })
}

/// The grenade or knife a line names: the second it is named, and the tick
/// since which the player has it in hand.
pub fn in_hand(take: &Take, who: u8, line: &Line) -> Option<(f32, i32)> {
    let tick = line.claims.iter().find_map(|c| if let Claim::Holding { tick, .. } = c { Some(*tick) } else { None })?;
    let (name, since) = pick::in_hand_since(take, who, tick)?;
    let word = written(line).into_iter().find(|w| w.2.to_lowercase().contains(name))?;
    Some((word.0, since))
}

fn fits(plan: &Plan, take: &Take, line: &Line) -> bool {
    let replay = &take.replay;
    let Some(me) = replay.player_index(plan.hero) else { return true };
    let shown = |second: f32| plan.at(second).map_or(0, |(_, tick)| tick as i32);
    let during = |from: f32, to: f32| (0..).map(move |i| from + i as f32 * 0.03).take_while(move |t| *t <= to).map(shown);
    let words = written(line);
    let bare = |word: &str| word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let holds = |claim: &Claim| match claim {
        Claim::Alive { own, enemies, .. } => {
            let said = [number(*own), "against".into(), number(*enemies)];
            let Some(at) = words.windows(3).find(|w| w.iter().zip(&said).all(|(w, s)| bare(&w.2) == *s)) else {
                // Nobody left, or how many: their own side is what is told.
                let told = words.iter().find(|w| matches!(bare(&w.2).as_str(), "gone" | "alone" | "teammate" | "teammates"));
                return told.is_none_or(|w| during(w.0, w.1 + HEARD).any(|tick| pick::alive(replay, me, tick).0 == *own));
            };
            during(at[0].0, at[2].1 + HEARD).any(|tick| pick::alive(replay, me, tick) == (*own, *enemies))
        }
        // The picture may still be on its way there, but not long past it.
        Claim::NearestTeammate { units, .. } if line.text.contains("metre") => during(line.start, line.end + HEARD)
            .any(|tick| pick::nearest_teammate(take, me, tick).is_some_and(|(_, now)| (now - units).abs() <= ABOUT * UNITS_PER_METRE)),
        Claim::BombDown { planted_at: Some(planted), .. } | Claim::Planted { tick: planted, .. } => {
            words.iter().find(|w| w.2.to_lowercase().contains("bomb")).is_none_or(|w| shown(w.0 + HEARD / 2.0) >= *planted)
        }
        // A grenade or a knife is in hand when it is named.
        Claim::Holding { .. } => in_hand(take, me, line).is_none_or(|(named, since)| shown(named + HEARD / 2.0) >= since),
        // A kill has been seen when the first sentence is over.
        Claim::Killed { tick, killer, .. } if *killer == plan.hero => {
            let end = words.iter().find(|w| w.2.ends_with(['.', '!', '?'])).map_or(line.end, |w| w.1);
            // Or earlier on: the picture may have gone back since.
            let seen = |s: &Scene| s.take == line.take && Some(s.part) == line.part_of && s.time.iter().any(|t| t.0 <= end && t.1 >= f64::from(*tick));
            shown(end + HEARD) >= *tick || plan.scenes.iter().any(seen)
        }
        _ => true,
    };
    line.claims.iter().all(holds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::Scene;
    use cs2_analysis::replay::{Frame, State};

    #[test]
    fn a_distance_is_said_while_it_is_shown() {
        let mut take = crate::edit::tests::take(&[2000]);
        // The teammate walks off, a metre in ten ticks.
        let pose = |player: u8, x: f32| crate::take::Pose { player, at: [x, 0.0, 0.0], health: 100, ..Default::default() };
        take.instants = (1000..2600).map(|tick| crate::take::Instant { tick, poses: vec![pose(0, 0.0), pose(1, UNITS_PER_METRE * (tick - 1000) as f32 / 10.0)] }).collect();
        take.replay.players[1].side = take.replay.players[0].side;
        let units = pick::nearest_teammate(&take, 0, 1300).expect("a teammate").1;
        let line = |start: f32| Line { part_of: Some(Part::Mistake), start, end: start + 1.0, text: "Nearest teammate: three metres away.".into(), claims: vec![Claim::NearestTeammate { tick: 1300, player: 7, teammate: 9, units }], ..Default::default() };
        let scene = Scene { part: Part::Mistake, take: 0, start: 0.0, end: 20.0, time: vec![(0.0, 1000.0), (20.0, 2280.0)] };
        let plan = Plan { hero: 7, map: "de_test".into(), shape: Default::default(), scenes: vec![scene], lines: vec![line(4.0), line(7.0)], seconds: 20.0 };
        assert_eq!(untimely(&plan, &[take]), [1]);
    }

    #[test]
    fn numbers_and_kills_are_said_while_they_are_so() {
        // Player 0 kills player 1 at tick 2000: one against one before, one against none after.
        let mut takes = [crate::edit::tests::take(&[2000])];
        let state = |player| State { player, x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, health: 100, blinded: false, weapon: None, gear: Default::default() };
        takes[0].replay.frames = vec![Frame { tick: 0, states: vec![state(0), state(1)] }];
        let scene = Scene { part: Part::Best, take: 0, start: 0.0, end: 20.0, time: vec![(0.0, 1360.0), (20.0, 2640.0)] };
        let line = |text: &str, start: f32, claims: Vec<Claim>| {
            let words = text.split(' ').enumerate().map(|(i, w)| (start + i as f32 * 0.3, start + i as f32 * 0.3 + 0.25, w.to_string())).collect();
            Line { part_of: Some(Part::Best), text: text.into(), start, end: start + 2.0, words, claims, ..Default::default() }
        };
        let replay = &takes[0].replay;
        let (own, enemies) = pick::alive(replay, 0, 1990);
        let count = |start| line(&format!("{} against {}.", number(own), number(enemies)), start, vec![Claim::Alive { tick: 1990, player: 7, own, enemies }]);
        let kill = |start| line("You take one down. Nice.", start, vec![Claim::Killed { round: 1, tick: 2000, killer: 7, victim: 8, weapon: "ak47".into(), headshot: false }]);
        let plan = Plan { hero: 7, map: "de_test".into(), shape: Default::default(), scenes: vec![scene], lines: vec![count(2.0), count(12.0), kill(5.0), kill(10.2)], seconds: 20.0 };
        assert_eq!(untimely(&plan, &takes), [1, 2]);

        // Told at twelve seconds, over tick 2128, with a remark before it.
        let kill = |start| Line { about: Some(2000), ..kill(start) };
        let remark = Line { spare: 3, ..line("Look at that.", 8.0, vec![]) };
        let late = Plan { lines: vec![remark.clone(), kill(12.0)], ..plan.clone() };
        assert_eq!((in_the_way(&late), in_the_way(&Plan { lines: vec![remark, kill(10.0)], ..plan })), (Some(0), None));
    }
}
