//! Finds sentences the picture contradicts: true of the match, but said before
//! it happens or after it has changed. Only the finished edit knows that.

use cs2_analysis::replay::Replay;

use crate::claim::Claim;
use crate::overlay::written;
use crate::pick;
use crate::plan::{Line, Part, Plan};
use crate::take::Take;
use crate::words::number;

/// A word and what it is about are together when they are this close, in seconds.
const HEARD: f32 = 0.25;

/// The places in [`Plan::lines`] of what is said at the wrong moment.
pub fn untimely(plan: &Plan, takes: &[Take]) -> Vec<usize> {
    let told = |l: &Line| matches!(l.part_of, Some(Part::Best | Part::Mistake));
    (0..plan.lines.len()).filter(|&i| told(&plan.lines[i]) && !fits(plan, &takes[plan.lines[i].take].replay, &plan.lines[i])).collect()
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
        Claim::Killed { tick, killer, .. } if *killer == plan.hero && line.part_of == Some(Part::Best) => {
            let end = words.iter().find(|w| w.2.ends_with(['.', '!', '?'])).map_or(line.end, |w| w.1);
            shown(end + HEARD) >= *tick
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
    }
}
