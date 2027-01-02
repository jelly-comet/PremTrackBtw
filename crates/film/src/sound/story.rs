//! What happens when, in film time: what the music is built on and the
//! effects are placed by.

use crate::plan::{Camera, Part, Plan, Scene};
use crate::take::Take;
use crate::world::{length, sub, unit, dot};

/// A stretch of film with one mood.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub part: Part,
    pub start: f32,
    pub end: f32,
    /// The moment it is about: the decisive kill, or where the mistake is paid for.
    pub turn: Option<f32>,
}

/// A kill by the film's player, as shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kill {
    pub at: f32,
    pub headshot: bool,
    /// Counted from 0 within its section.
    pub order: usize,
    pub decisive: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Story {
    /// The same for the same film, different for another match.
    pub seed: u64,
    pub seconds: f32,
    pub sections: Vec<Section>,
    pub kills: Vec<Kill>,
    /// When the player dies.
    pub deaths: Vec<f32>,
    /// Where the picture jumps, in time or in place.
    pub cuts: Vec<f32>,
}

/// When a scene shows a tick, and how fast time runs there (1 is as played).
pub fn shown(scene: &Scene, tick: f64, tickrate: f32) -> Option<(f32, f32)> {
    let pair = scene.time.windows(2).find(|p| tick >= p[0].1 && tick < p[1].1)?;
    let (seconds, ticks) = (f64::from(pair[1].0 - pair[0].0), pair[1].1 - pair[0].1);
    let at = pair[0].0 + ((tick - pair[0].1) / ticks * seconds) as f32;
    let speed = ticks / f64::from(tickrate) / seconds.max(1e-6);
    (at >= scene.start && at < scene.end).then_some((at, speed as f32))
}

impl Story {
    pub fn of(plan: &Plan, takes: &[Take], cameras: &[Camera]) -> Story {
        let mut story = Story { seed: seed(plan, takes), seconds: plan.seconds, ..Story::default() };
        for (i, scene) in plan.scenes.iter().enumerate() {
            let goes_on = i > 0 && (plan.scenes[i - 1].part, plan.scenes[i - 1].take) == (scene.part, scene.take);
            match story.sections.last_mut() {
                Some(last) if goes_on => last.end = scene.end,
                _ => story.sections.push(Section { part: scene.part, start: scene.start, end: scene.end, turn: None }),
            }
            let Some(take) = takes.get(scene.take) else { continue };
            let Some(hero) = take.replay.player_index(plan.hero) else { continue };
            for kill in &take.replay.kills {
                let Some((at, _)) = shown(scene, f64::from(kill.tick), take.replay.tickrate) else { continue };
                if kill.victim == hero {
                    story.deaths.push(at);
                } else if kill.killer == Some(hero) {
                    let start = story.sections.last().expect("just added").start;
                    let order = story.kills.iter().filter(|k| k.at >= start).count();
                    story.kills.push(Kill { at, headshot: kill.headshot, order, decisive: false });
                }
            }
        }
        story.cuts = cuts(plan, cameras);
        story.find_turns(plan, takes);
        story
    }

    fn find_turns(&mut self, plan: &Plan, takes: &[Take]) {
        for section in &mut self.sections {
            let within = |at: &f32| *at >= section.start && *at < section.end;
            section.turn = match section.part {
                Part::Best => {
                    let kills: Vec<f32> = self.kills.iter().map(|k| k.at).filter(within).collect();
                    // The last kill decides, unless the film leaves it no time to land.
                    let lands = |at: &&f32| section.end - **at >= 2.0;
                    kills.iter().rev().find(lands).or(kills.last()).copied()
                }
                Part::Mistake => self.deaths.iter().copied().find(within).or_else(|| spoken_moment(plan, takes, Part::Mistake)),
                Part::Hook | Part::Outro => None,
            };
            for kill in self.kills.iter_mut().filter(|k| section.part == Part::Best && Some(k.at) == section.turn) {
                kill.decisive = true;
            }
        }
    }
}

/// When the first tick a part's lines are about is on the screen.
fn spoken_moment(plan: &Plan, takes: &[Take], part: Part) -> Option<f32> {
    let lines = plan.lines.iter().filter(|l| l.part_of == Some(part));
    lines.filter_map(|l| Some((l.take, l.about?))).find_map(|(take, tick)| {
        let rate = takes.get(take)?.replay.tickrate;
        plan.scenes.iter().filter(|s| s.part == part && s.take == take).find_map(|s| shown(s, f64::from(tick), rate)).map(|s| s.0)
    })
}

/// Scene starts, and frames where the camera jumps instead of moving.
fn cuts(plan: &Plan, cameras: &[Camera]) -> Vec<f32> {
    let mut out: Vec<f32> = plan.scenes.iter().skip(1).map(|s| s.start).collect();
    let step = |a: &Camera, b: &Camera| length(sub(a.eye, b.eye));
    let ahead = |c: &Camera| unit(sub(c.target, c.eye));
    for (i, three) in cameras.windows(3).enumerate() {
        let jump = step(&three[1], &three[2]) > 60.0 + 4.0 * step(&three[0], &three[1]);
        let turn = dot(ahead(&three[1]), ahead(&three[2])) < 0.77;
        if jump || turn {
            out.push((i + 2) as f32 / crate::plan::FPS as f32);
        }
    }
    out.sort_by(f32::total_cmp);
    out.dedup_by(|b, a| *b - *a < 0.1);
    out
}

/// Made from what happened, so each match gets its own music.
fn seed(plan: &Plan, takes: &[Take]) -> u64 {
    let ticks = takes.iter().flat_map(|t| t.replay.kills.iter().map(|k| k.tick as u64).chain([t.replay.round as u64]));
    let map = plan.map.bytes().map(u64::from);
    map.chain([plan.hero]).chain(ticks).fold(0xCBF2_9CE4_8422_2325, |hash, x| (hash ^ x).wrapping_mul(0x0100_0000_01B3).rotate_left(23))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tick_is_heard_when_the_film_shows_it() {
        let scene = Scene {
            part: Part::Best,
            take: 0,
            start: 2.0,
            end: 6.0,
            time: vec![(2.0, 1000.0), (3.0, 1064.0), (4.0, 1064.0), (6.0, 1096.0)],
        };
        assert_eq!(shown(&scene, 1032.0, 64.0), Some((2.5, 1.0)));
        // Time stands still from 3 to 4: what happens then is heard after it.
        assert_eq!(shown(&scene, 1064.0, 64.0), Some((4.0, 0.25)));
        assert_eq!(shown(&scene, 999.0, 64.0), None);
        assert_eq!(shown(&scene, 1096.0, 64.0), None);
    }
}
