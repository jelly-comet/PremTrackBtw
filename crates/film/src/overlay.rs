//! The text and marks on the pictures, as a coach would put them there with a
//! marker: white words, one bright green-yellow for the player and what matters, one red for
//! danger, and rings and lines drawn by hand.
//!
//! Every word and number is decided in [`Overlay::page`], which is also what
//! the film's record keeps for the checkers. [`wide`] and [`tall`] only lay a
//! [`Page`] out, clear of what [`Shape::covered`] says and, for a phone, of
//! TikTok's buttons on the right.

mod canvas;
mod captions;
mod tall;
mod wide;

use cs2_analysis::replay::{BombAction, Clock, Side};
use cs2_analysis::weapons::{self, Kind};
use serde::Serialize;

use crate::claim::Claim;
use crate::pick::{self, Eyes, eye};
use crate::plan::{Camera, Line, Part, Picture, Plan, Scene, Shape};
use crate::take::Take;
use crate::words;
use crate::world::{V3, World, add, cross, dot, length, scale, sub, unit};
use canvas::{ACCENT, CT, Canvas, Face, INK, PAPER, RED, Rgb, T, Taken, Words, ease};
use captions::{Caption, bare, captions};
pub(crate) use captions::written;

/// Where a point of the map is in the picture, and how far it is in front.
struct View {
    camera: Camera,
    right: V3,
    up: V3,
    ahead: V3,
    /// The picture's units per unit of width at distance 1.
    zoom: f32,
    middle: [f32; 2],
    size: [f32; 2],
}

impl View {
    fn new(camera: &Camera, [width, height]: [f32; 2]) -> View {
        let ahead = unit(sub(camera.target, camera.eye));
        let flat = cross(ahead, [0.0, 0.0, 1.0]);
        let flat = if length(flat) < 1e-4 { [0.0, -1.0, 0.0] } else { unit(flat) };
        let high = cross(flat, ahead);
        let (sin, cos) = camera.roll.to_radians().sin_cos();
        let right = sub(scale(flat, cos), scale(high, sin));
        let up = add(scale(high, cos), scale(flat, sin));
        let zoom = height / 2.0 / (camera.fov.to_radians() / 2.0).tan();
        View { camera: *camera, right, up, ahead, zoom, middle: [width / 2.0, height / 2.0], size: [width, height] }
    }

    /// `(x, y, distance)`; `None` behind the camera.
    fn point(&self, at: V3) -> Option<[f32; 3]> {
        let away = sub(at, self.camera.eye);
        let far = dot(away, self.ahead);
        (far > 8.0).then(|| {
            let k = self.zoom / far;
            [self.middle[0] + dot(away, self.right) * k, self.middle[1] - dot(away, self.up) * k, far]
        })
    }

    /// Both ends of a line, cut where it goes behind the camera.
    fn line(&self, a: V3, b: V3) -> Option<[[f32; 2]; 2]> {
        let far = |p: V3| dot(sub(p, self.camera.eye), self.ahead) - 9.0;
        let (fa, fb) = (far(a), far(b));
        if fa <= 0.0 && fb <= 0.0 {
            return None;
        }
        let cut = add(a, scale(sub(b, a), fa / (fa - fb)));
        let (a, b) = (if fa < 0.0 { cut } else { a }, if fb < 0.0 { cut } else { b });
        let flat = |p: V3| self.point(p).map(|p| [p[0], p[1]]);
        Some([flat(a)?, flat(b)?])
    }
}

/// The round as it stands at the tick a picture shows. All of it is what holds
/// at the last recorded tick at or before that one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Board {
    /// Living players of the hero's side, the hero counted, and of the other:
    /// [`Claim::Alive`].
    pub own: usize,
    pub enemies: usize,
    /// Rounds won by the hero's team and the other before this round, and
    /// this one too once it is decided: [`Claim::Score`], [`Claim::RoundWon`].
    pub score: [usize; 2],
    /// Time left in whole seconds, rounded down: [`Claim::TimeLeft`]. It stops
    /// when the round is decided.
    pub clock: String,
    pub on_bomb: bool,
    /// The hero's side's chance to win, in whole percent and never 0 or 100,
    /// at `chance_tick`: [`Claim::WinChance`]. It is asked every half second,
    /// and after each kill, plant and defuse, until the round is decided.
    pub chance: Option<String>,
    pub chance_tick: i32,
    /// The voice names another chance, of another moment: two numbers at once
    /// contradict each other, so this one isn't shown.
    pub quiet: bool,
    /// Once the round is decided: whether the hero's side won it.
    pub won: Option<bool>,
    /// The chance as a bar, from 0 to 1, on its way to what the number says.
    #[serde(skip)]
    bar: f32,
    #[serde(skip)]
    side: Option<Side>,
    /// Players a side: five, or two in a Wingman match.
    #[serde(skip)]
    team: usize,
    #[serde(skip)]
    alpha: f32,
}

/// A death as the game's own event has it: [`Claim::Killed`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Notice {
    pub tick: i32,
    /// "YOU", "ENEMY 3", and their Steam IDs, for the checkers.
    pub killer: Option<String>,
    pub killer_id: Option<u64>,
    pub weapon: String,
    pub headshot: bool,
    pub victim: String,
    pub victim_id: u64,
    #[serde(skip)]
    second: f32,
    #[serde(skip)]
    inks: [Rgb; 2],
    /// The hero's own kill, or their death.
    #[serde(skip)]
    mark: Option<Rgb>,
}

/// "About twenty percent" and 23% are the same to a listener.
const SAME_CHANCE: f64 = 0.06;

/// The win chance moving by a lot, as it is said or as it happens: two
/// [`Claim::WinChance`]s.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Swing {
    pub round: i32,
    pub ticks: [i32; 2],
    /// "81%" and "24%". Only these two are ever shown, nothing between them.
    pub before: String,
    pub after: String,
    #[serde(skip)]
    fell: bool,
    /// When it is shown, when the second number comes, and when it goes.
    #[serde(skip)]
    times: [f32; 3],
}

/// The words that open a part.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Title {
    /// The map, and the round it is about.
    pub small: String,
    pub rows: [&'static str; 2],
    #[serde(skip)]
    danger: bool,
    #[serde(skip)]
    times: [f32; 2],
}

/// All that one picture says besides itself.
#[derive(Debug, Serialize)]
pub struct Page<'a> {
    pub board: Option<Board>,
    pub notices: Vec<&'a Notice>,
    pub swing: Option<&'a Swing>,
    pub title: Option<&'a Title>,
    /// Words of the script, [`Line::text`].
    pub caption: Option<String>,
    /// Enemies with a ring around them, by Steam ID: they see the hero, or
    /// did a moment ago ([`Claim::SeenBy`]).
    pub ringed: Vec<u64>,
    #[serde(skip)]
    words: Option<&'a Caption>,
    #[serde(skip)]
    second: f32,
    /// Seconds since the maker's name came, at the end.
    #[serde(skip)]
    credit: Option<f32>,
}

/// An enemy with the hero in view, from the first to the last tick.
struct Seen {
    by: u8,
    from: i32,
    to: i32,
}

/// What is shown beside the best round, or twice instead of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Second {
    /// Another good round.
    Good,
    /// A mistake with something to do differently, or two.
    ToFix,
    /// A death that was nobody's fault, or two with one of those among them.
    Hurt,
}

pub struct Overlay<'a> {
    second: Second,
    plan: &'a Plan,
    takes: &'a [Take],
    /// Rounds won before each take's, by the hero's team and the other.
    scores: &'a [(usize, usize)],
    captions: Vec<Caption>,
    /// Per take: when the chance was asked, and the hero's side's answer.
    chances: Vec<Vec<(i32, f64)>>,
    swings: Vec<Swing>,
    titles: Vec<Title>,
    /// Per scene, and per take.
    notices: Vec<Vec<Notice>>,
    seen: Vec<Vec<Seen>>,
    world: Option<&'a World>,
}

/// How long a death stays on the picture, in seconds of film.
const NOTICE_SECONDS: f32 = 3.2;
/// How long the second number of a swing stays; half of it at least when the
/// next part comes.
const SWING_SECONDS: f32 = 3.0;
const CREDIT_SECONDS: f32 = 2.4;

/// The film second a scene shows a tick at, if it does.
fn second_of(scene: &Scene, tick: f64) -> Option<f32> {
    let i = scene.time.windows(2).position(|w| w[0].1 <= tick && tick <= w[1].1 && w[1].1 > w[0].1)?;
    let (a, b) = (scene.time[i], scene.time[i + 1]);
    Some(a.0 + (b.0 - a.0) * ((tick - a.1) / (b.1 - a.1)) as f32)
}

/// Whole percent; 0 and 100 only for what is decided.
fn percent(chance: f64) -> String {
    let whole = (chance * 100.0).round();
    format!("{:.0}%", if chance > 0.0 && chance < 1.0 { whole.clamp(1.0, 99.0) } else { whole })
}

fn weapon(name: &str) -> String {
    match weapons::short_name(name) {
        "hegrenade" => "HE".into(),
        "inferno" | "molotov" | "incgrenade" => "Fire".into(),
        "planted_c4" | "c4" => "Bomb".into(),
        "taser" => "Zeus".into(),
        "world" | "worldspawn" | "" => "Fall".into(),
        knife if weapons::kind(knife) == Kind::Knife => "Knife".into(),
        gun => weapons::display_name(gun),
    }
}

fn ink_of(side: Side) -> Rgb {
    if side == Side::T { T } else { CT }
}

impl<'a> Overlay<'a> {
    /// `scores` are the rounds won before each take's, `world` is the map, to
    /// know who sees the hero.
    pub fn new(plan: &'a Plan, takes: &'a [Take], scores: &'a [(usize, usize)], world: Option<&'a World>, second: Second) -> Overlay<'a> {
        let (swings, titles, notices, seen) = Default::default();
        let captions = captions(&plan.lines, plan.shape);
        let mut overlay = Overlay { second, plan, takes, scores, captions, chances: vec![], swings, titles, notices, seen, world };
        overlay.chances = takes.iter().map(|take| overlay.asked(take)).collect();
        overlay.notices = plan.scenes.iter().map(|scene| overlay.kills(scene)).collect();
        overlay.titles = (0..plan.scenes.len()).filter_map(|i| overlay.title(i)).collect();
        overlay.swings = overlay.swings();
        overlay.seen = (0..takes.len()).map(|take| overlay.watchers(take, world)).collect();
        overlay
    }

    fn hero(&self, take: &Take) -> Option<u8> {
        take.replay.player_index(self.plan.hero)
    }

    fn hero_side(&self, take: &Take) -> Side {
        self.hero(take).map_or(Side::T, |h| pick::side_of(&take.replay, h))
    }

    /// The chance of the hero's side every half second, after everything that
    /// moves it and where the voice names it, until the round is decided.
    fn asked(&self, take: &Take) -> Vec<(i32, f64)> {
        let (replay, side) = (&take.replay, self.hero_side(take));
        let step = ((replay.tickrate / 2.0) as usize).max(1);
        let events = replay.kills.iter().map(|k| k.tick).chain(replay.bomb.iter().map(|b| b.tick));
        let mut ticks: Vec<i32> = (replay.first_tick..replay.end_tick).step_by(step).chain(events.map(|t| pick::around(replay, t).1)).collect();
        ticks.extend(self.plan.lines.iter().flat_map(|l| &l.claims).filter_map(|c| match c {
            Claim::WinChance { round, tick, .. } if *round == replay.round => Some(*tick),
            _ => None,
        }));
        ticks.retain(|t| (replay.first_tick..replay.end_tick).contains(t));
        ticks.sort_unstable();
        ticks.dedup();
        ticks.into_iter().map(|tick| (tick, pick::chance(replay, side, tick))).collect()
    }

    fn kills(&self, scene: &Scene) -> Vec<Notice> {
        let take = &self.takes[scene.take];
        let hero = self.hero(take);
        let id = |player: u8| take.replay.players[usize::from(player)].steamid;
        let kills = take.replay.kills.iter().filter_map(|k| {
            let second = second_of(scene, k.tick.into())?;
            let killer = k.killer.filter(|killer| *killer != k.victim);
            let (victim, victim_ink) = self.label(take, k.victim);
            let mark = if hero == Some(k.victim) { Some(RED) } else { (killer.is_some() && killer == hero).then_some(ACCENT) };
            Some(Notice {
                tick: k.tick,
                killer: killer.map(|p| self.label(take, p).0),
                killer_id: killer.map(id),
                weapon: weapon(&k.weapon),
                headshot: k.headshot,
                victim,
                victim_id: id(k.victim),
                second,
                inks: [killer.map_or(victim_ink, |p| self.label(take, p).1), victim_ink],
                mark,
            })
        });
        kills.collect()
    }

    /// The rounds told, in the order of the film.
    fn rounds(&self) -> Vec<(Part, usize)> {
        let mut rounds: Vec<(Part, usize)> = self.plan.scenes.iter().map(|s| (s.part, s.take)).filter(|r| matches!(r.0, Part::Best | Part::Mistake)).collect();
        // The scenes of one are side by side.
        rounds.dedup();
        rounds
    }

    /// One change of the win chance for each part: as it is said, or else as it
    /// happens.
    fn swings(&self) -> Vec<Swing> {
        let mut all: Vec<Swing> = Vec::new();
        for (part, take) in self.rounds() {
            let of_part = |line: &&Line| line.part_of == Some(part) && line.take == take;
            let said = self.plan.lines.iter().rev().filter(of_part).find_map(|line| self.said(line));
            let happens = || {
                let scenes = self.plan.scenes.iter().filter(|s| (s.part, s.take) == (part, take)).filter_map(|s| self.swing(s));
                scenes.max_by(|a, b| a.0.total_cmp(&b.0)).map(|s| s.1)
            };
            all.extend(said.or_else(happens));
        }
        for swing in &mut all {
            let [start, turn, end] = &mut swing.times;
            // On a phone both have the same place.
            let title = self.titles.iter().find(|t| self.plan.shape == Shape::Tall && *start < t.times[1] && *turn > t.times[0]);
            *start = title.map_or(*start, |t| t.times[1]);
            *turn = turn.max(*start + 0.4);
            *end = *turn + SWING_SECONDS;
            // Once the round is decided there is no chance left to speak of.
            let decided = |s: &Scene| second_of(s, self.takes[s.take].replay.end_tick.into()).filter(|at| *at > *start && self.takes[s.take].replay.round == swing.round);
            *end = self.plan.scenes.iter().filter_map(decided).fold(*end, f32::min);
            if let Some(next) = self.titles.iter().map(|t| t.times[0]).find(|t| *t > *turn + SWING_SECONDS / 2.0) {
                *end = end.min(next);
            }
        }
        // Both numbers can be read, or neither is shown; nor is one said over the round's end.
        all.retain(|s| s.times[2] - s.times[1] >= 0.5 && !self.over(s.times[0] + 0.05));
        all
    }

    /// Whether the round shown at a film second is decided.
    fn over(&self, second: f32) -> bool {
        self.plan.at(second).is_some_and(|(s, tick)| tick >= self.takes[s.take].replay.end_tick.into())
    }

    fn swing_of(&self, round: i32, before: (i32, f64), after: (i32, f64), start: f32, turn: f32) -> Swing {
        let times = [start, turn, turn];
        Swing { round, ticks: [before.0, after.0], before: percent(before.1), after: percent(after.1), fell: after.1 < before.1, times }
    }

    /// The change a line tells of. The second number comes as it is spoken.
    fn said(&self, line: &Line) -> Option<Swing> {
        let mut chances = line.claims.iter().filter_map(|c| match c {
            Claim::WinChance { round, tick, chance, .. } => Some((*round, (*tick, *chance))),
            _ => None,
        });
        let ((round, before), (_, after)) = (chances.next()?, chances.next()?);
        if after.0 <= before.0 || (after.1 - before.1).abs() <= 0.1 {
            return None;
        }
        let number = words::percent(after.1);
        let number = bare(number.rsplit(' ').next().unwrap_or(&number));
        let heard = written(line).into_iter().rfind(|w| bare(&w.2) == number).map(|w| w.0);
        Some(self.swing_of(round, before, after, line.start, heard.unwrap_or((line.start + line.end) / 2.0)))
    }

    /// The biggest rise in a good round, the biggest fall in the mistake,
    /// within two seconds, and how big it is.
    fn swing(&self, scene: &Scene) -> Option<(f64, Swing)> {
        let way = if scene.part == Part::Mistake && self.second != Second::Good { -1.0 } else { 1.0 };
        let take = &self.takes[scene.take];
        let shown = |c: &&(i32, f64)| second_of(scene, c.0.into()).is_some();
        let asked: Vec<(i32, f64)> = self.chances[scene.take].iter().filter(shown).copied().collect();
        let most = (take.replay.tickrate * 2.0) as i32;
        let pairs = asked.iter().enumerate().flat_map(|(i, a)| asked[i..].iter().take_while(|b| b.0 - a.0 <= most).map(move |b| (*a, *b)));
        // Of two as big, the quicker.
        let gain = |(a, b): &((i32, f64), (i32, f64))| (b.1 - a.1) * way - 0.0001 * f64::from(b.0 - a.0);
        let (before, after) = pairs.max_by(|a, b| gain(a).total_cmp(&gain(b)))?;
        let moved = (after.1 - before.1) * way;
        let turn = second_of(scene, after.0.into())?;
        (moved > 0.15).then(|| (moved, self.swing_of(take.replay.round, before, after, turn - 0.4, turn)))
    }

    /// When which enemy could see the hero, by the rules of [`Claim::SeenBy`]
    /// and not blinded, while the film shows it.
    fn watchers(&self, index: usize, world: Option<&World>) -> Vec<Seen> {
        let take = &self.takes[index];
        let (Some(world), Some(hero)) = (world, self.hero(take)) else { return vec![] };
        let eyes = Eyes { take, world };
        let gap = (take.replay.tickrate * 0.3) as i32;
        let shown = |tick: i32| self.plan.scenes.iter().any(|s| s.take == index && second_of(s, tick.into()).is_some());
        let mut all: Vec<Seen> = Vec::new();
        for now in take.instants.iter().step_by(4).filter(|now| shown(now.tick)) {
            let sees = |p: u8| now.poses.iter().any(|pose| pose.player == p && !pose.blinded);
            for by in eyes.seen_by(now.tick, hero).into_iter().filter(|p| sees(*p)) {
                match all.iter_mut().rev().find(|s| s.by == by).filter(|s| now.tick - s.to <= gap) {
                    Some(seen) => seen.to = now.tick,
                    None => all.push(Seen { by, from: now.tick, to: now.tick }),
                }
            }
        }
        all
    }

    /// Who has a ring at a tick: the enemy, how long already in seconds, and
    /// how clearly it shows.
    fn ringed(&self, take: usize, tick: f64) -> impl Iterator<Item = (u8, f32, f32)> {
        let rate = f64::from(self.takes[take].replay.tickrate);
        self.seen[take].iter().filter_map(move |seen| {
            let since = ((tick - f64::from(seen.from)) / rate) as f32;
            let left = ((f64::from(seen.to) - tick) / rate) as f32 + 0.35;
            let alpha = (since / 0.1).min(left / 0.2).clamp(0.0, 1.0);
            (alpha > 0.0).then_some((seen.by, since, alpha))
        })
    }

    /// "YOU", "ENEMY 3": the others' names stay out of the film.
    fn label(&self, take: &Take, player: u8) -> (String, Rgb) {
        let side = |p: u8| take.replay.players[usize::from(p)].side;
        let hero = self.hero(take);
        let ink = ink_of(side(player));
        if hero == Some(player) {
            return ("YOU".into(), ACCENT);
        }
        let number = (0..=player).filter(|&p| side(p) == side(player) && hero != Some(p)).count();
        let what = if side(player) == self.hero_side(take) { "TEAMMATE" } else { "ENEMY" };
        (format!("{what} {number}"), ink)
    }

    /// Whether the voice is at a chance that isn't the one of the picture. The
    /// short opening keeps still about it from start to end.
    fn told_another(&self, scene: &Scene, second: f32, chance: f64) -> bool {
        let opening = scene.part == Part::Hook;
        let heard = |l: &&Line| if opening { l.part_of == Some(Part::Hook) } else { (l.start..l.end).contains(&second) };
        self.plan.lines.iter().filter(heard).any(|line| {
            let said = line.claims.iter().rev().find_map(|c| if let Claim::WinChance { chance, .. } = c { Some(*chance) } else { None });
            said.is_some_and(|said| opening || (said - chance).abs() > SAME_CHANCE)
        })
    }

    fn board(&self, scene: &Scene, second: f32, tick: f64) -> Option<Board> {
        let take = &self.takes[scene.take];
        let (replay, side, now) = (&take.replay, self.hero_side(take), tick.floor() as i32);
        let (own, enemies) = pick::alive(replay, self.hero(take)?, now);
        let won = replay.winner.filter(|_| now >= replay.end_tick).map(|winner| winner == side);
        let before = self.scores.get(scene.take).copied().unwrap_or_default();
        let score = [before.0 + usize::from(won == Some(true)), before.1 + usize::from(won == Some(false))];
        let clock = replay.clock_at(tick.floor().min(replay.end_tick.into()));
        let (left, on_bomb) = match clock {
            Clock::Round(left) => (left as i32, false),
            Clock::Bomb(left) => (left as i32, true),
        };
        let chances = &self.chances[scene.take];
        let i = chances.partition_point(|c| c.0 <= now).saturating_sub(1);
        let (chance_tick, chance) = *chances.get(i)?;
        let earlier = chances[i.saturating_sub(1)].1;
        let since = second - second_of(scene, chance_tick.into()).unwrap_or(scene.start - 1.0);
        let decided = won.map(|won| f64::from(u8::from(won)));
        let alpha = if scene.part == Part::Hook { ease(second - scene.start - 0.2, 0.4) } else { 1.0 };
        Some(Board {
            own,
            enemies,
            score,
            clock: format!("{}:{:02}", left / 60, left % 60),
            on_bomb: on_bomb && !replay.bomb.iter().any(|b| b.action == BombAction::Defused && b.tick <= now),
            chance: won.is_none().then(|| percent(chance)),
            chance_tick,
            quiet: won.is_none() && self.told_another(scene, second, chance),
            won,
            bar: decided.unwrap_or(earlier + (chance - earlier) * f64::from(ease(since, 0.35))) as f32,
            side: Some(side),
            team: replay.players.len().div_ceil(2).min(5),
            alpha,
        })
    }

    /// The words that open each round. It can have several scenes: only its
    /// first has a title.
    fn title(&self, index: usize) -> Option<Title> {
        let scene = &self.plan.scenes[index];
        if self.plan.goes_on(index) {
            return None;
        }
        let map = self.plan.map.trim_start_matches("de_").trim_start_matches("cs_").to_uppercase();
        let round = format!("{map}  ·  ROUND {}", self.takes[scene.take].replay.round);
        let rounds = self.rounds();
        let to_fix = self.second != Second::Good && rounds.iter().any(|r| r.0 == Part::Mistake);
        let twice = rounds.iter().all(|r| r.0 == Part::Mistake);
        let opens = rounds.first().is_some_and(|r| r.0 == Part::Mistake);
        let first = rounds.first().is_some_and(|r| r.1 == scene.take);
        let hurt = self.second == Second::Hurt;
        // Whether it was avoidable is a judgement: the title doesn't say more than the coach does.
        // Red marks what went wrong, so not a title that ends on the best round.
        let (small, rows, stay, danger) = match scene.part {
            Part::Hook if to_fix && twice => (map, ["TWO ROUNDS", if hurt { "THAT HURT" } else { "TO FIX" }], 2.6, true),
            Part::Hook if to_fix && opens && hurt => (map, ["THE ONE THAT HURT", "AND YOUR BEST ROUND"], 2.6, false),
            Part::Hook if to_fix && opens => (map, ["THE ONE TO FIX", "AND YOUR BEST ROUND"], 2.6, false),
            Part::Hook if to_fix && hurt => (map, ["YOUR BEST ROUND", "AND ONE THAT HURT"], 2.6, true),
            Part::Hook if to_fix => (map, ["YOUR BEST ROUND", "AND THE ONE TO FIX"], 2.6, true),
            Part::Hook => (map, ["YOUR", "BEST ROUND"], 2.6, false),
            Part::Best => (round, ["YOUR BEST", "ROUND"], 2.0, false),
            Part::Mistake if self.second == Second::Good => (round, ["ANOTHER", "GOOD ONE"], 2.0, false),
            Part::Mistake if twice => (round, [if first { "THE FIRST" } else { "THE SECOND" }, if hurt { "THAT HURT" } else { "TO FIX" }], 2.2, true),
            Part::Mistake if hurt => (round, ["THE ONE", "THAT HURT"], 2.2, true),
            Part::Mistake => (round, ["THE ONE", "TO FIX"], 2.2, true),
            Part::Outro => return None,
        };
        Some(Title { small, rows, danger, times: [scene.start, scene.start + stay] })
    }

    /// Everything written on the picture at a film second.
    pub fn page(&self, second: f32) -> Option<Page<'_>> {
        let (scene, tick) = self.plan.at(second)?;
        let index = self.plan.scenes.iter().position(|s| std::ptr::eq(s, scene)).unwrap_or(0);
        let ending = scene.part == Part::Outro;
        let players = &self.takes[scene.take].replay.players;
        let words = self.captions.iter().find(|c| second >= c.start && second < c.end);
        let ended = second - (self.plan.seconds - CREDIT_SECONDS);
        let notices = self.notices[index].iter().filter(|n| !ending && second >= n.second && second < n.second + NOTICE_SECONDS);
        Some(Page {
            board: self.board(scene, second, tick).filter(|_| !ending),
            notices: notices.collect(),
            swing: self.swings.iter().find(|s| second >= s.times[0] && second < s.times[2]),
            title: self.titles.iter().find(|t| second >= t.times[0] && second < t.times[1]),
            caption: words.map(Caption::text),
            ringed: self.ringed(scene.take, tick).map(|(by, ..)| players[usize::from(by)].steamid).collect(),
            words,
            second,
            credit: (ended >= 0.0).then_some(ended),
        })
    }

    /// Draws all that belongs on the picture at a film second.
    pub fn draw(&self, picture: &mut Picture, second: f32, camera: &Camera) {
        let (Some(page), Some((scene, tick))) = (self.page(second), self.plan.at(second)) else { return };
        let units = self.plan.shape.size().map(|n| n as f32);
        let lay_out = match self.plan.shape {
            Shape::Wide => wide::lay_out,
            Shape::Tall => tall::lay_out,
        };
        let view = View::new(camera, units);
        let mut canvas = Canvas::new(picture, units[0]);
        // The marks make way for the text, and lie under it.
        let mut trial = Canvas::trial(canvas.scale());
        lay_out(&mut trial, &page);
        self.marks(&mut canvas, scene, second, tick, &view, &trial.taken);
        lay_out(&mut canvas, &page);
    }

    /// The hero's chevron, a ring around every enemy who sees them, and in the
    /// mistake the line they see along.
    fn marks(&self, canvas: &mut Canvas, scene: &Scene, second: f32, tick: f64, view: &View, text: &[Taken]) {
        let take = &self.takes[scene.take];
        let poses = take.poses_at(tick);
        let of = |player: u8| poses.iter().find(|p| p.player == player);
        let Some(hero) = self.hero(take) else { return };
        let me = of(hero);
        let [_, high] = view.size;
        // Lines are as thick for the eye on a desktop's picture as on a phone's.
        let thick = if self.plan.shape == Shape::Wide { 0.62 } else { 1.0 };
        for (by, since, alpha) in self.ringed(scene.take, tick) {
            let Some(enemy) = of(by) else { continue };
            if scene.part == Part::Mistake
                && let Some(me) = me
                && let Some([a, b]) = view.line(eye(enemy), add(eye(me), [0.0, 0.0, -10.0]))
            {
                dashes(canvas, [a, b], ease(since, 0.35), second, alpha * 0.9, thick, view.size);
            }
            let (Some(head), Some(feet)) = (view.point(add(eye(enemy), [0.0, 0.0, 12.0])), view.point(enemy.at)) else { continue };
            let middle = [(head[0] + feet[0]) / 2.0, (head[1] + feet[1]) / 2.0];
            let tall = ((head[0] - feet[0]).hypot(head[1] - feet[1]) / 2.0).clamp(10.0, high);
            // Behind a wall there is nobody to be seen in the ring.
            let from = view.camera.eye;
            if self.world.is_some_and(|w| !w.sees(from, eye(enemy)) && !w.sees(from, add(enemy.at, [0.0, 0.0, 40.0]))) {
                continue;
            }
            let width = (tall * 0.09).clamp(5.0, 13.0) * thick.max(0.7);
            let radius = [tall * 0.78 + 14.0 * thick, tall * 1.15 + 14.0 * thick];
            // Someone who fills the picture needs no pointing at.
            let alpha = alpha * ((high * 0.22 - tall) / (high * 0.03)).clamp(0.0, 1.0);
            canvas.ring(middle, radius, ease(since, 0.4), width + 5.0 * thick, INK, alpha * 0.45);
            canvas.ring(middle, radius, ease(since, 0.4), width, RED, alpha);
        }
        // In the player's own eyes there is nothing to point at.
        if let Some(me) = me
            && let Some([x, y, far]) = view.point(add(eye(me), [0.0, 0.0, 22.0]))
            && far > 90.0
        {
            let size = (view.zoom * 16.0 / far).clamp(20.0 * thick.max(0.75), 46.0 * thick);
            let y = y - size * 0.5 - 4.0 * thick * (second * 4.0).sin();
            let letters = 42.0 * thick.max(0.72);
            let top = y - size - letters * 0.62;
            let name = Words::new("YOU", Face::Heavy, letters, ACCENT).edged();
            let half = canvas.width(name) / 2.0;
            let clear = free_of(text, [x - half, top - letters * 0.4, x + half, y + size], 18.0 * thick);
            // On a phone, what is above the score is under TikTok's own words.
            let hidden = self.plan.shape == Shape::Tall && top < high * self.plan.shape.covered()[0];
            let clear = if hidden { 0.0 } else { clear };
            pointer(canvas, [x, y], size, 7.0 * thick, clear);
            canvas.centred(name.alpha(clear), x, top);
        }
    }
}

impl Board {
    /// "72% TO WIN", or how it ended.
    fn verdict(&self) -> String {
        match self.won {
            Some(true) => "ROUND WON".into(),
            Some(false) => "ROUND LOST".into(),
            None => format!("{} TO WIN", self.chance.as_deref().unwrap_or_default()),
        }
    }
}

impl Swing {
    fn ink(&self) -> Rgb {
        if self.fell { RED } else { ACCENT }
    }
}

impl Title {
    fn ink(&self) -> Rgb {
        if self.danger { RED } else { ACCENT }
    }
}

impl Notice {
    /// The names' size and the weapon's decide the space between, too.
    fn words(&self, [name, weapon]: [f32; 2]) -> [Words<'_>; 3] {
        let killer = self.killer.as_deref().unwrap_or_default();
        [
            Words::new(killer, Face::Heavy, name, self.inks[0]),
            Words::new(&self.weapon, Face::Plain, weapon, PAPER).alpha(0.9),
            Words::new(&self.victim, Face::Heavy, name, self.inks[1]),
        ]
    }

    fn width(&self, canvas: &Canvas, size: [f32; 2]) -> f32 {
        let [killer, weapon, victim] = self.words(size).map(|w| canvas.width(w));
        let killer = if self.killer.is_some() { killer + size[0] * 0.4 } else { 0.0 };
        let head = if self.headshot { size[0] } else { 0.0 };
        killer + weapon + head + victim + size[0] * 1.5
    }

    /// Killer, weapon, a mark for a shot to the head, victim, on a slab with
    /// its left end at `x` and its middle at `y`.
    fn draw(&self, canvas: &mut Canvas, [x, y]: [f32; 2], width: f32, high: f32, size: [f32; 2], second: f32) {
        let alpha = canvas::shown(second, self.second, self.second + NOTICE_SECONDS);
        let em = size[0];
        let (top, bottom) = (y - high / 2.0, y + high / 2.0);
        canvas.slab([x, top, x + width, bottom], high * 0.16, INK, 0.82 * alpha);
        if let Some(ink) = self.mark {
            canvas.slab([x, top, x + em * 0.18, bottom], em * 0.08, ink, alpha);
        }
        let [killer, weapon, victim] = self.words(size).map(|w| w.alpha(alpha));
        let mut x = x + em * 0.55;
        if self.killer.is_some() {
            x += canvas.text(killer, x, y) + em * 0.4;
        }
        x += canvas.text(weapon, x, y);
        if self.headshot {
            let (cx, r) = (x + em * 0.6, em * 0.25);
            canvas.shape([cx - em * 0.4, y - em * 0.4, cx + em * 0.4, y + em * 0.4], PAPER, alpha, |px, py| {
                let from = (px - cx).hypot(py - y);
                ((from - r).abs() - em * 0.045).min(from - em * 0.09)
            });
            x += em;
        }
        canvas.text(victim, x + em * 0.4, y);
    }
}

/// From 1 to 0: how much of a mark can show without running into text.
fn free_of(text: &[Taken], [x0, y0, x1, y1]: [f32; 4], room: f32) -> f32 {
    let meets = |[a0, b0, a1, b1]: [f32; 4]| x0 < a1 + room && a0 - room < x1 && y0 < b1 + room && b0 - room < y1;
    text.iter().filter(|t| meets(t.area)).map(|t| 1.0 - t.alpha).fold(1.0, f32::min)
}

fn pointer(canvas: &mut Canvas, at: [f32; 2], size: f32, edge: f32, alpha: f32) {
    chevron(canvas, at, size + edge, INK, 0.8 * alpha);
    chevron(canvas, at, size, ACCENT, alpha);
}

fn chevron(canvas: &mut Canvas, [x, y]: [f32; 2], size: f32, ink: Rgb, alpha: f32) {
    canvas.shape([x - size, y - size, x + size, y + size], ink, alpha, |px, py| {
        // A triangle that points down, with a notch in its top.
        let (dx, dy) = ((px - x).abs(), py - y);
        let side = (dx * 0.9 + (dy - size * 0.75) * 0.75) / 1.17;
        let notch = (-dy - size * 0.55 + (size * 0.5 - dx) * 0.55) / 1.14;
        side.max(notch)
    });
}

/// A dashed line that is drawn from the first point to the second and runs
/// along itself.
fn dashes(canvas: &mut Canvas, [a, b]: [[f32; 2]; 2], drawn: f32, second: f32, alpha: f32, thick: f32, size: [f32; 2]) {
    // Only what is near the picture is worth drawing.
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let long = dx.hypot(dy);
    if long < 2.0 {
        return;
    }
    let (dash, gap) = (30.0 * thick, 18.0 * thick);
    let along = |t: f32| [a[0] + dx * t / long, a[1] + dy * t / long];
    let mut t = (second * 90.0 * thick) % (dash + gap) - dash - gap;
    while t < (long * drawn).min(20_000.0) {
        let (from, to) = (along(t.max(0.0)), along((t + dash).min(long * drawn)));
        let near = |p: [f32; 2]| (0..2).all(|i| (-60.0..size[i] + 60.0).contains(&p[i]));
        if t + dash > 0.0 && (near(from) || near(to)) {
            canvas.stroke(from, to, 11.0 * thick, INK, alpha * 0.5);
            canvas.stroke(from, to, 6.5 * thick, RED, alpha);
        }
        t += dash + gap;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_analysis::replay::{Bomb, Frame, Kill, Player, Replay, State, Timers};
    use crate::take::{Instant, Pose};

    const HERO: u64 = 100;

    /// Two against two for 40 seconds: player 0, the hero, kills player 2 at 20 s and 3 at 30 s.
    fn take() -> Take {
        let side = |p: u8| if p < 2 { Side::T } else { Side::Ct };
        let players = (0..4).map(|p| Player { steamid: HERO + u64::from(p), name: "secret".into(), side: side(p) }).collect();
        let kill = |tick, victim, weapon: &str| Kill { tick, killer: Some(0), victim, weapon: weapon.into(), headshot: victim == 2, x: 0.0, y: 0.0, z: 0.0 };
        let state = |player| State { player, x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, health: 100, blinded: false, weapon: Some("ak47"), gear: Default::default() };
        let there = |tick: i32, p: u8| !(p == 2 && tick >= 1280 || p == 3 && tick >= 1920);
        let frame = |tick| Frame { tick, states: (0..4).filter(|p| there(tick, *p)).map(state).collect() };
        let pose = |player| Pose { player, health: 100, at: [f32::from(player) * 100.0, 0.0, 0.0], ..Default::default() };
        let instant = |tick| Instant { tick, poses: (0..4).filter(|p| there(tick, *p)).map(pose).collect() };
        let replay = Replay {
            map: "de_test".into(),
            tickrate: 64.0,
            round: 7,
            live_tick: 0,
            timers: Timers::default(),
            first_tick: 0,
            last_tick: 2560,
            end_tick: 1920,
            winner: Some(Side::T),
            players,
            frames: (0..=1280).map(|i| frame(i * 2)).collect(),
            shots: vec![],
            kills: vec![kill(1280, 2, "ak47"), kill(1920, 3, "knife_karambit")],
            grenades: vec![],
            smokes: vec![],
            fires: vec![],
            bomb: vec![],
        };
        Take { replay, instants: (0..=2560).map(instant).collect(), places: vec![String::new()], hits: vec![], blinded: vec![] }
    }

    /// Shown at the round's own speed from 10 s into it.
    fn plan(shape: Shape, lines: Vec<Line>) -> Plan {
        let scene = |part, start: f32, end: f32| Scene { part, take: 0, start, end, time: vec![(start, 640.0 + f64::from(start) * 64.0), (end, 640.0 + f64::from(end) * 64.0)] };
        Plan { hero: HERO, map: "de_test".into(), shape, scenes: vec![scene(Part::Best, 0.0, 28.0), scene(Part::Outro, 28.0, 30.0)], lines, seconds: 30.0 }
    }

    #[test]
    fn the_board_says_what_holds_at_the_tick_shown() {
        let (takes, plan) = ([take()], plan(Shape::Wide, vec![]));
        let overlay = Overlay::new(&plan, &takes, &[(4, 2)], None, Second::ToFix);
        let board = |second| overlay.page(second).unwrap().board.unwrap();
        let before = board(9.9);
        assert_eq!((before.own, before.enemies, before.score, before.clock.as_str()), (2, 2, [4, 2], "1:35"), "115 s less 19.9, rounded down");
        assert_eq!(board(10.0).enemies, 1, "from the tick of the kill on");
        let chance = |b: &Board| b.chance.as_ref().unwrap().trim_end_matches('%').parse::<i32>().unwrap();
        assert!(chance(&board(10.1)) > chance(&before) + 10);
        assert_eq!(board(10.1).chance, Some(percent(pick::chance(&takes[0].replay, Side::T, 1280))));
        let after = board(24.0);
        assert_eq!((after.score, after.won, after.clock.as_str()), ([5, 2], Some(true), "1:25"), "the clock stops when the round is decided");
        assert_eq!(after.verdict(), "ROUND WON");
        assert!(overlay.page(29.0).unwrap().board.is_none());
    }

    #[test]
    fn the_titles_say_what_is_shown() {
        let takes = [take(), take()];
        let titles = |parts: &[(Part, usize)], second| {
            let scene = |(i, &(part, take)): (usize, &(Part, usize))| {
                let start = i as f32 * 5.0;
                Scene { part, take, start, end: start + 5.0, time: vec![(start, 640.0), (start + 5.0, 960.0)] }
            };
            let plan = Plan { scenes: parts.iter().enumerate().map(scene).collect(), ..plan(Shape::Wide, vec![]) };
            let overlay = Overlay::new(&plan, &takes, &[(4, 2), (5, 2)], None, second);
            overlay.titles.iter().map(|t| t.rows.join(" ")).collect::<Vec<_>>()
        };
        use Part::{Best, Hook, Mistake};
        assert_eq!(titles(&[(Hook, 0), (Best, 0), (Mistake, 1)], Second::ToFix), ["YOUR BEST ROUND AND THE ONE TO FIX", "YOUR BEST ROUND", "THE ONE TO FIX"]);
        assert_eq!(titles(&[(Hook, 0), (Best, 0), (Mistake, 1)], Second::Good), ["YOUR BEST ROUND", "YOUR BEST ROUND", "ANOTHER GOOD ONE"]);
        assert_eq!(titles(&[(Hook, 1), (Mistake, 0), (Mistake, 0), (Mistake, 1)], Second::ToFix), ["TWO ROUNDS TO FIX", "THE FIRST TO FIX", "THE SECOND TO FIX"]);
        assert_eq!(titles(&[(Hook, 0), (Mistake, 0), (Best, 1)], Second::ToFix), ["THE ONE TO FIX AND YOUR BEST ROUND", "THE ONE TO FIX", "YOUR BEST ROUND"]);
        assert_eq!(titles(&[(Hook, 0), (Mistake, 0), (Best, 1)], Second::Hurt)[1], "THE ONE THAT HURT");
    }

    #[test]
    fn a_planted_bomb_takes_over_the_clock_until_it_is_defused() {
        let mut take = take();
        let bomb = |tick, action| Bomb { tick, action, x: 0.0, y: 0.0, z: 0.0 };
        take.replay.bomb = vec![bomb(960, BombAction::Planted), bomb(1920, BombAction::Defused)];
        let (takes, plan) = ([take], plan(Shape::Wide, vec![]));
        let overlay = Overlay::new(&plan, &takes, &[(0, 0)], None, Second::ToFix);
        let board = |second| overlay.page(second).unwrap().board.unwrap();
        assert_eq!((board(4.9).on_bomb, board(5.0).on_bomb, board(21.0).on_bomb), (false, true, false));
        assert_eq!(board(7.0).clock, "0:38");
    }

    #[test]
    fn deaths_are_the_demos_own_and_nobody_is_named() {
        let (takes, plan) = ([take()], plan(Shape::Wide, vec![]));
        let overlay = Overlay::new(&plan, &takes, &[(0, 0)], None, Second::ToFix);
        let page = overlay.page(20.5).unwrap();
        let [notice] = page.notices[..] else { panic!("{:?}", page.notices) };
        assert_eq!((notice.killer.as_deref(), notice.weapon.as_str(), notice.victim.as_str()), (Some("YOU"), "Knife", "ENEMY 2"));
        assert!((notice.killer_id, notice.victim_id, notice.headshot) == (Some(HERO), HERO + 3, false));
        assert!(!serde_json::to_string(&page).unwrap().contains("secret"));
    }

    #[test]
    fn a_chance_said_is_the_only_one_shown() {
        let claims = |chance| vec![Claim::WinChance { round: 7, tick: 640, player: HERO, chance }];
        let line = |chance| Line { part_of: Some(Part::Best), start: 5.0, end: 7.0, claims: claims(chance), ..Default::default() };
        let quiet = |chance: f64, second| {
            let (takes, plan) = ([take()], plan(Shape::Wide, vec![line(chance)]));
            Overlay::new(&plan, &takes, &[(0, 0)], None, Second::ToFix).page(second).unwrap().board.unwrap().quiet
        };
        let shown = pick::chance(&take().replay, Side::T, 768);
        assert!(!quiet(shown, 6.0));
        assert!(quiet(shown + 0.2, 6.0) && !quiet(shown + 0.2, 8.0));
    }

    #[test]
    fn a_swing_shows_the_two_chances_claimed_and_rests_on_the_second() {
        let chance = |tick, chance| Claim::WinChance { round: 7, tick, player: HERO, chance };
        let text = "From about ten percent to forty-five. Nice.";
        let words = text.split(' ').enumerate().map(|(i, w)| (12.0 + i as f32, 12.9 + i as f32, w.to_string())).collect();
        let said = Line { part_of: Some(Part::Best), text: text.into(), start: 12.0, end: 19.0, words, claims: vec![chance(1278, 0.1), chance(1282, 0.449)], ..Default::default() };
        let (takes, plan) = ([take()], plan(Shape::Wide, vec![said]));
        let overlay = Overlay::new(&plan, &takes, &[(0, 0)], None, Second::ToFix);
        let [swing] = &overlay.swings[..] else { panic!() };
        assert_eq!((swing.before.as_str(), swing.after.as_str(), swing.fell), ("10%", "45%", false));
        assert_eq!(swing.times, [12.0, 17.0, 20.0], "the second number comes with its word");
    }

    #[test]
    fn without_words_for_it_the_biggest_change_shown_is_the_swing() {
        let (takes, plan) = ([take()], plan(Shape::Tall, vec![]));
        let overlay = Overlay::new(&plan, &takes, &[(0, 0)], None, Second::ToFix);
        let swing = &overlay.swings[0];
        assert_eq!(swing.ticks[1], 1280);
        assert_eq!(swing.after, percent(pick::chance(&takes[0].replay, Side::T, 1280)));
        assert!((swing.times[1] - 10.0).abs() < 0.01);
    }

    #[test]
    fn a_chance_is_only_certain_when_the_round_is_over() {
        assert_eq!([0.0, 0.001, 0.448, 0.999, 1.0].map(percent), ["0%", "1%", "45%", "99%", "100%"]);
    }

    #[test]
    fn text_stays_in_the_picture_and_the_middle_stays_free() {
        let line = Line { part_of: Some(Part::Best), text: "Hold on, that is one with the M4.".into(), start: 9.0, end: 13.0, ..Default::default() };
        let words: Vec<_> = line.text.split(' ').enumerate().map(|(i, w)| (9.0 + 0.4 * i as f32, 9.4 + 0.4 * i as f32, w.to_string())).collect();
        for shape in [Shape::Wide, Shape::Tall] {
            let (takes, plan) = ([take()], plan(shape, vec![Line { words: Clone::clone(&words), ..line.clone() }]));
            let overlay = Overlay::new(&plan, &takes, &[(14, 13)], None, Second::ToFix);
            let [wide, high] = shape.size().map(|n| n as f32);
            let [top, bottom] = shape.covered();
            for i in 0..300 {
                let page = overlay.page(i as f32 / 10.0).unwrap();
                let mut canvas = Canvas::trial(1.0);
                match shape {
                    Shape::Wide => wide::lay_out(&mut canvas, &page),
                    Shape::Tall => tall::lay_out(&mut canvas, &page),
                }
                let right = if shape == Shape::Tall { 951.0 } else { wide - 40.0 };
                for Taken { area: [x0, y0, x1, y1], .. } in canvas.taken {
                    assert!(x0 >= 20.0 && x1 <= right && y0 >= 20.0 && y1 <= high - 40.0, "{shape:?} {i}: {x0} {y0} {x1} {y1}");
                    let middle = x0 < wide * 0.6 && x1 > wide * 0.4 && y1 > high * (top + 0.04) && y0 < high * (1.0 - bottom);
                    assert!(shape == Shape::Tall || !middle, "{i}: {x0} {y0} {x1} {y1}");
                }
            }
        }
    }

    #[test]
    fn a_mark_makes_way_for_text() {
        let text = [Taken { area: [100.0, 100.0, 300.0, 150.0], alpha: 1.0 }];
        assert_eq!(free_of(&text, [280.0, 120.0, 340.0, 180.0], 10.0), 0.0);
        assert_eq!(free_of(&text, [380.0, 120.0, 440.0, 180.0], 10.0), 1.0);
    }

    #[test]
    fn what_the_camera_looks_at_is_in_the_middle_and_up_is_up() {
        let camera = Camera { eye: [0.0, 0.0, 100.0], target: [500.0, 0.0, 100.0], roll: 0.0, fov: 60.0 };
        let view = View::new(&camera, [1080.0, 1920.0]);
        let [x, y, far] = view.point(camera.target).unwrap();
        assert!((x - 540.0).abs() < 0.01 && (y - 960.0).abs() < 0.01 && (far - 500.0).abs() < 0.01);
        let [_, y, _] = view.point([500.0, 0.0, 200.0]).unwrap();
        assert!(y < 960.0);
        // Looking along +x, +y is on the left.
        let [x, _, _] = view.point([500.0, 100.0, 100.0]).unwrap();
        assert!(x < 540.0);
        assert!(view.point([-10.0, 0.0, 100.0]).is_none());
    }

    #[test]
    fn a_second_is_found_for_a_tick_that_is_shown() {
        let scene = Scene { part: Part::Best, take: 0, start: 2.0, end: 5.0, time: vec![(2.0, 100.0), (3.0, 164.0), (4.0, 164.0), (5.0, 196.0)] };
        assert_eq!(second_of(&scene, 132.0), Some(2.5));
        assert_eq!(second_of(&scene, 180.0), Some(4.5));
        assert_eq!(second_of(&scene, 300.0), None);
    }
}
