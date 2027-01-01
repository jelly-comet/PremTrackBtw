//! Finds sentences the picture contradicts: true of the match, but said before
//! it happens or after it has changed. Only the finished edit knows that.

use cs2_analysis::replay::Replay;

use crate::claim::Claim;
use crate::overlay::written;
use crate::pick;
use crate::plan::{Line, Part, Plan, Scene};
use crate::take::Take;
use crate::words::number;

/// A word and what it is about are together when they are this close, in seconds.
const HEARD: f32 = 0.25;
/// Hardly moving for longer than this, the film seems to hang, in seconds.
const LONGEST_STILL: f32 = 4.0;
/// Told more than this many seconds of the round after it, a kill is told late.
const LATE: f64 = 0.7;

/// The places in [`Plan::lines`] of what is said at the wrong moment.
pub fn untimely(plan: &Plan, takes: &[Take]) -> Vec<usize> {
    let told = |l: &Line| matches!(l.part_of, Some(Part::Best | Part::Mistake));
    (0..plan.lines.len()).filter(|&i| told(&plan.lines[i]) && !fits(plan, &takes[plan.lines[i].take].replay, &plan.lines[i])).collect()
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

fn fits(plan: &Plan, replay: &Replay, line: &Line) -> bool {
    let Some(me) = replay.player_index(plan.hero) else { return true };
    let shown = |second: f32| plan.at(second).map_or(0, |(_, tick)| tick as i32);
    let words = written(line);
    let bare = |word: &str| word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let holds = |claim: &Claim| match claim {
        Claim::Alive { own, enemies, .. } => {
            let said = [number(*own), "against".into(), number(*enemies)];
            let Some(at) = words.windows(3).find(|w| w.iter().zip(&said).all(|(w, s)| bare(&w.2) == *s)) else { return true };
            let (from, to) = (at[0].0, at[2].1 + HEARD);
            (0..).map(|i| from + i as f32 * 0.03).take_while(|t| *t <= to).any(|t| pick::alive(replay, me, shown(t)) == (*own, *enemies))
        }
        Claim::BombDown { planted_at: Some(planted), .. } | Claim::Planted { tick: planted, .. } => {
            words.iter().find(|w| w.2.to_lowercase().contains("bomb")).is_none_or(|w| shown(w.0 + HEARD / 2.0) >= *planted)
        }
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
