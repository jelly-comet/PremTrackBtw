//! Finds throws for a spot on a map: smokes, flashes and fires from a search
//! of every standing place, which the app brings along. How each map's search
//! did in a sealed test is in `research/grenades/EXAM.md`; the app says it too.
//!
//! The lists are made by `research/grenades/page/app.py`. How often players of
//! your own matches threw one comes from the match database.

use std::io::Read;
use std::ops::Range;

use anyhow::{Context, Result, ensure};
use cs2_analysis::thrown::{How, Kind, Thrown};
use cs2_store::Store;
use cs2_throws::release::Technique;
use cs2_throws::search::{WAYS, Way, way};
use cs2_throws::{away, world};

use crate::local;
use crate::smokes::{Known, button, place_name, practice, way_name};

/// A map's list, and how it did in the sealed test.
struct Map {
    name: &'static str,
    list: &'static [u8],
    /// The share of real smokes that landed within 20 units of where they were
    /// worked out to, in percent.
    lands: f64,
    /// The smokes pros throw again and again: how many the whole search has, of how many.
    /// `None` without pro matches to test it with.
    found: Option<(u32, u32)>,
}

/// The share of the pros' smokes that a search should have, in percent.
const GOAL: u32 = 90;

impl Map {
    /// How it did, for people to read.
    fn tested(&self) -> String {
        let lands = format!("In sealed tests here, {:.1}% of real smokes landed within 20 units of where they were worked out to", self.lands);
        let missing = "This list is only the best of the search: a good throw can be missing.";
        match self.found {
            Some((found, known)) => {
                let short = if found * 100 < known * GOAL { format!(", just short of the goal of {GOAL}%") } else { String::new() };
                format!("{lands}, and the search had {found} of the {known} smokes pros throw again and again{short}. {missing}")
            }
            None => format!("{lands}. There were no pro matches here to test which throws the search misses. {missing}"),
        }
    }
}

const MAPS: [Map; 7] = [
    Map { name: "de_ancient", list: include_bytes!("../line-ups/de_ancient.zst"), lands: 98.8, found: Some((93, 99)) },
    Map { name: "de_anubis", list: include_bytes!("../line-ups/de_anubis.zst"), lands: 99.4, found: Some((21, 23)) },
    Map { name: "de_cache", list: include_bytes!("../line-ups/de_cache.zst"), lands: 99.2, found: None },
    Map { name: "de_dust2", list: include_bytes!("../line-ups/de_dust2.zst"), lands: 99.4, found: Some((80, 83)) },
    Map { name: "de_inferno", list: include_bytes!("../line-ups/de_inferno.zst"), lands: 99.4, found: Some((96, 106)) },
    Map { name: "de_mirage", list: include_bytes!("../line-ups/de_mirage.zst"), lands: 99.2, found: Some((101, 114)) },
    Map { name: "de_nuke", list: include_bytes!("../line-ups/de_nuke.zst"), lands: 99.4, found: Some((78, 80)) },
];

/// A player's throw is one of the list's if they stood, landed and aimed this
/// close to it: in units and degrees.
const STOOD: f64 = 64.0;
const LANDED: f64 = 40.0;
const AIMED: f64 = 5.0;
/// In how many rounds players have to have thrown it.
const ROUNDS: usize = 2;
/// To leave out none.
const NO_ROUND: (i64, i32) = (0, 0);
/// How far from the picked spot throws may land or stand, in units. Flashes go
/// off in the air, and work from further away.
const REACH: f64 = 70.0;
const FLASH_REACH: f64 = 110.0;
const STAND_REACH: f64 = 120.0;
/// Within this height of each other, two points are on the same floor.
const SAME_HEIGHT: f64 = 20.0;
/// Throws from places this close together, thrown the same way, are shown once.
const APART: f64 = 110.0;
/// How many are shown.
pub const MOST: usize = 30;

/// The ways of throwing, as the filter groups them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Stand,
    Crouch,
    Jump,
    Run,
    RunJump,
}

/// A place to stand.
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    pub feet: [f64; 3],
    /// 0 in a corner, 1 against a wall, 2 in the open.
    hold: u8,
    place: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LineUp {
    spot: u16,
    /// The number of its [`way`].
    pub way: u8,
    pub pitch: f64,
    pub yaw: f64,
    pub at: [f64; 3],
    ticks: u16,
    bounces: u8,
    /// How far off it lands with the aim a quarter of a degree off, in units.
    loose: f64,
    place: u8,
    /// Whether a flash blinds who throws it, if they don't turn away.
    own: bool,
    /// How much it is like the throws that players use, around 0.
    score: f64,
    /// Which of the list's views it closes, or a flash is seen from.
    views: Range<u32>,
    /// In how many rounds of your matches somebody threw it, if in two or more.
    pub rounds: usize,
}

/// What a smoke closes, or where a flash is seen from: the share in percent and
/// one or two places.
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    share: u8,
    places: [u8; 2],
}

/// Everything the finder has for a map.
pub struct LineUps {
    /// The places' names, "" for none.
    names: Vec<String>,
    spots: Vec<Spot>,
    /// Of smokes, flashes and fires.
    kinds: [(Vec<LineUp>, Vec<View>); 3],
    /// The checksum of the map's walls when it was searched.
    version: u32,
    /// Whether the installed map has other walls by now.
    pub changed: bool,
    /// How the map did in the sealed test, in a sentence.
    pub tested: String,
}

/// One level of a map that has two.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    /// The height between them.
    pub split: f64,
    pub lower: bool,
}

impl Level {
    fn has(self, at: [f64; 3]) -> bool {
        (at[2] < self.split) == self.lower
    }
}

/// A place picked on the map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub at: [f64; 2],
    /// The level it was picked on, if the map has two.
    pub level: Option<Level>,
}

impl Place {
    /// How far `at` is from it, seen from above; `None` on the other level.
    fn away(self, at: [f64; 3]) -> Option<f64> {
        self.level.is_none_or(|level| level.has(at)).then(|| (at[0] - self.at[0]).hypot(at[1] - self.at[1]))
    }
}

/// What to look for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Query {
    pub kind: Kind,
    /// Where it should land, and where to stand.
    pub to: Option<Place>,
    pub from: Option<Place>,
    /// Two places a smoke should close the view between, from [`LineUps::closed`].
    pub between: Option<[u8; 2]>,
    pub how: Option<Move>,
    /// With no place picked, only what lands on this level.
    pub level: Option<Level>,
}

impl Query {
    /// The view to close: only smokes do.
    pub fn view(&self) -> Option<[u8; 2]> {
        self.between.filter(|_| self.kind == Kind::Smoke)
    }

    /// Whether anything is asked for.
    pub fn asks(&self) -> bool {
        self.to.is_some() || self.from.is_some() || self.view().is_some()
    }
}

/// Whether there is a list for a map.
pub fn has(map: &str) -> bool {
    MAPS.iter().any(|m| m.name == map)
}

/// A map's throws, with the marks from `steamid`'s matches. `None` if the map
/// has no list. Takes a moment: not for a window's thread.
pub fn line_ups(store: &Store, steamid: u64, map: &str) -> Result<Option<LineUps>> {
    let Some(m) = MAPS.iter().find(|m| m.name == map) else { return Ok(None) };
    let mut list = LineUps::read(m.list).with_context(|| format!("reading the throws for {map}"))?;
    list.tested = m.tested();
    // Without the game there is nothing to compare with.
    list.changed = local::cs2_game_dir().and_then(|csgo| world::version(&csgo, map).ok()).is_some_and(|now| now != list.version);
    let mut throws = Vec::new();
    for m in store.player_matches(steamid, None)?.iter().filter(|m| m.map == map) {
        throws.extend(store.throws(m.match_id)?.map(|t| (m.match_id, t)));
    }
    list.mark(&throws.iter().flat_map(|(id, t)| t.thrown.iter().map(|t| (*id, t))).collect::<Vec<_>>());
    Ok(Some(list))
}

fn which(kind: Kind) -> usize {
    match kind {
        Kind::Smoke => 0,
        Kind::Flash => 1,
        Kind::Fire => 2,
    }
}

/// How many units off a way of throwing counts as, for being harder to do the same again.
fn harder(way: Way) -> f64 {
    let button = if way.strength == 1.0 { 0.0 } else { 6.0 };
    match way.technique {
        Technique::Stand => button,
        Technique::Crouch => 8.0,
        Technique::Jump => 6.0 + button / 3.0,
        Technique::Run(_) | Technique::Walk(_) => 45.0 + 1.5 * button,
        Technique::RunTo(..) => 60.0,
        Technique::RunJump(_) => 70.0,
        Technique::RunJumpTo(..) => 75.0,
    }
}

/// The share of real smokes that came to rest within 40 units of where their
/// place, aim and way alone say, in the sealed test, in percent.
fn lands(how: Move) -> u32 {
    match how {
        Move::Stand => 97,
        Move::Crouch => 98,
        Move::Jump => 97,
        Move::Run => 88,
        Move::RunJump => 84,
    }
}

/// Reads a list a column at a time.
struct Columns<'a>(&'a [u8]);

impl<'a> Columns<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let (column, rest) = self.0.split_at_checked(n).context("the list is cut short")?;
        self.0 = rest;
        Ok(column)
    }

    fn word(&mut self) -> Result<u32> {
        Ok(self.column(1, u32::from_le_bytes)?[0])
    }

    fn column<const N: usize, T>(&mut self, n: usize, read: fn([u8; N]) -> T) -> Result<Vec<T>> {
        Ok(self.bytes(n * N)?.as_chunks::<N>().0.iter().map(|b| read(*b)).collect())
    }
}

impl LineUps {
    fn read(packed: &[u8]) -> Result<Self> {
        let mut data = Vec::new();
        ruzstd::decoding::StreamingDecoder::new(packed).map_err(|e| anyhow::anyhow!("zstd: {e}"))?.read_to_end(&mut data)?;
        let mut c = Columns(&data);
        ensure!(c.bytes(4)? == b"LUP1", "it is no list of throws");
        let version = c.word()?;
        let mut names = Vec::new();
        for _ in 0..c.bytes(1)?[0] {
            let length = c.bytes(1)?[0];
            let name = str::from_utf8(c.bytes(length.into())?)?;
            names.push(if name == "-" { String::new() } else { place_name(name) });
        }
        let n = c.word()? as usize;
        let [x, y, z] = [c.column(n, i32::from_le_bytes)?, c.column(n, i32::from_le_bytes)?, c.column(n, i32::from_le_bytes)?];
        let (holds, places) = (c.bytes(n)?, c.bytes(n)?);
        let named = |places: &[u8]| places.iter().all(|p| usize::from(*p) < names.len());
        ensure!(named(places), "a place has no name");
        let feet = |i: usize| [x[i], y[i], z[i]].map(|v| f64::from(v) / 100.0);
        let spots: Vec<Spot> = (0..n).map(|i| Spot { feet: feet(i), hold: holds[i], place: places[i] }).collect();
        let mut kinds: [(Vec<LineUp>, Vec<View>); 3] = Default::default();
        for (k, (throws, views)) in kinds.iter_mut().enumerate() {
            let n = c.word()? as usize;
            let spot = c.column(n, u16::from_le_bytes)?;
            let ways = c.bytes(n)?;
            let (yaw, pitch) = (c.column(n, u16::from_le_bytes)?, c.column(n, i16::from_le_bytes)?);
            let [x, y, z] = [c.column(n, i16::from_le_bytes)?, c.column(n, i16::from_le_bytes)?, c.column(n, i16::from_le_bytes)?];
            let ticks = c.column(n, u16::from_le_bytes)?;
            let (bounces, loose, places, own) = (c.bytes(n)?, c.bytes(n)?, c.bytes(n)?, c.bytes(n)?);
            let score = c.column(n, i8::from_le_bytes)?;
            let seen = c.bytes(n)?;
            ensure!(spot.iter().all(|s| usize::from(*s) < spots.len()) && ways.iter().all(|w| way(*w).is_some()) && named(places), "a throw doesn't fit");
            let mut first = 0;
            for i in 0..n {
                let views = first..first + u32::from(seen[i]);
                first = views.end;
                throws.push(LineUp {
                    spot: spot[i],
                    way: ways[i],
                    pitch: f64::from(pitch[i]) / 10.0,
                    yaw: f64::from(yaw[i]) / 100.0,
                    at: [x[i], y[i], z[i]].map(f64::from),
                    ticks: ticks[i],
                    bounces: bounces[i],
                    loose: f64::from(loose[i]) / 10.0,
                    place: places[i],
                    own: own[i] != 0,
                    score: f64::from(score[i]) / 10.0,
                    views,
                    rounds: 0,
                });
            }
            let n = c.word()? as usize;
            ensure!(n == first as usize, "the views don't fit");
            if n > 0 {
                let (share, a) = (c.bytes(n)?, c.bytes(n)?);
                // A flash is seen from one place, a view is between two.
                let b = if k == 0 { c.bytes(n)? } else { a };
                ensure!(named(a) && named(b), "a view has no name");
                views.extend((0..n).map(|i| View { share: share[i], places: [a[i], b[i]] }));
            }
        }
        ensure!(c.0.is_empty(), "the list is too long");
        Ok(Self { names, spots, kinds, version, changed: false, tested: String::new() })
    }

    pub fn get(&self, kind: Kind, index: usize) -> &LineUp {
        &self.kinds[which(kind)].0[index]
    }

    pub fn spot(&self, t: &LineUp) -> &Spot {
        &self.spots[usize::from(t.spot)]
    }

    fn way(&self, t: &LineUp) -> Way {
        way(t.way).unwrap_or(WAYS[0])
    }

    /// All throws of a kind.
    pub fn all(&self, kind: Kind) -> &[LineUp] {
        &self.kinds[which(kind)].0
    }

    /// Marks what players of these matches throw in two rounds or more: for
    /// each such throw the one of the list that is most like it, with the
    /// rounds in which somebody stood, aimed and landed as it says.
    fn mark(&mut self, throws: &[(i64, &Thrown)]) {
        for kind in [Kind::Smoke, Kind::Flash, Kind::Fire] {
            let known = Known(throws.iter().filter(|(_, t)| t.kind == kind).copied().collect());
            let list = self.all(kind);
            // Along x, to only look at those that land about there.
            let mut along: Vec<usize> = (0..list.len()).collect();
            along.sort_unstable_by(|a, b| list[*a].at[0].total_cmp(&list[*b].at[0]));
            let upto = |x: f64| along.partition_point(|i| list[*i].at[0] < x);
            let mut marked = Vec::new();
            for (_, t) in &known.0 {
                if known.rounds(t, NO_ROUND) < ROUNDS {
                    continue;
                }
                let near = &along[upto(t.at[0] - LANDED)..upto(t.at[0] + LANDED)];
                let near = near.iter().filter_map(|i| Some((self.unlike(&list[*i], t)?, *i)));
                let Some((_, i)) = near.min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))) else { continue };
                let rounds = known.rounds_with(|t| self.unlike(&list[i], t).is_some(), NO_ROUND);
                if rounds >= ROUNDS {
                    marked.push((i, rounds));
                }
            }
            for (i, rounds) in marked {
                self.kinds[which(kind)].0[i].rounds = rounds;
            }
        }
    }

    /// How far a player's throw is from one of the list, if it can pass for it.
    fn unlike(&self, u: &LineUp, t: &Thrown) -> Option<f64> {
        let landed = away(u.at, t.at);
        if landed >= LANDED {
            return None;
        }
        let how = match t.how {
            How::Stand => Move::Stand,
            How::Crouch => Move::Crouch,
            How::Jump => Move::Jump,
            How::Run | How::Walk => Move::Run,
            How::RunJump => Move::RunJump,
            How::Air => return None,
        };
        let way = self.way(u);
        let turned = (u.yaw - t.yaw + 180.0).rem_euclid(360.0) - 180.0;
        let aimed = (turned * t.pitch.to_radians().cos()).hypot(u.pitch - t.pitch);
        if how != self.moves(u) || aimed >= AIMED || (way.strength - t.strength).abs() >= 0.1 {
            return None;
        }
        let stood = away(way.technique.thrower(self.spot(u).feet, 0.0, u.pitch, u.yaw).feet, t.feet);
        (stood < STOOD).then_some(landed + stood + u.loose)
    }

    /// The best throws for what is asked, best first, by their place in the kind's list.
    pub fn search(&self, q: &Query) -> Vec<usize> {
        if !q.asks() {
            return Vec::new();
        }
        let throws = self.all(q.kind);
        let cell = |v: f64| (v / APART).round() as i32;
        let mut seen = std::collections::HashSet::new();
        // With only a place to stand, where it lands makes the difference.
        let only_from = q.from.filter(|_| q.to.is_none());
        let new = |i: &usize| {
            let t = &throws[*i];
            let feet = self.spot(t).feet;
            let lands = only_from.map(|from| (cell(t.at[0]), cell(t.at[1]), from.level.is_some_and(|level| level.has(t.at))));
            seen.insert((cell(feet[0]), cell(feet[1]), t.way, lands))
        };
        self.ranked(q).into_iter().filter(new).take(MOST).collect()
    }

    /// The best throw that lands at `to`, and at that height if one is given,
    /// and is thrown without running in the place with that name, by its place
    /// in the kind's list.
    pub fn thrown_in(&self, kind: Kind, place: &str, to: Place, height: Option<f64>) -> Option<usize> {
        let place = place_name(place);
        let q = Query { kind, to: Some(to), from: None, between: None, how: None, level: None };
        self.ranked(&q).into_iter().find(|i| {
            let t = self.get(kind, *i);
            let there = height.is_none_or(|height| (t.at[2] - height).abs() < SAME_HEIGHT);
            there && self.name(self.spot(t).place) == place && matches!(self.moves(t), Move::Stand | Move::Crouch | Move::Jump)
        })
    }

    /// How far above the lowest standing place around it on its level a throw lands.
    #[cfg(test)]
    pub fn off_floor(&self, t: &LineUp, level: Option<Level>) -> f64 {
        let around = Place { at: [t.at[0], t.at[1]], level };
        let floors = self.spots.iter().filter(|s| around.away(s.feet).is_some_and(|away| away < 70.0));
        t.at[2] - floors.map(|s| s.feet[2]).fold(t.at[2], f64::min)
    }

    /// How far the nearest standing place is from `at`, seen from above: any,
    /// or one in the place with that name.
    #[cfg(test)]
    pub fn off_ground(&self, place: Option<&str>, at: Place) -> f64 {
        let place = place.map(place_name);
        let spots = self.spots.iter().filter(|s| place.as_deref().is_none_or(|place| self.name(s.place) == place));
        spots.filter_map(|s| at.away(s.feet)).fold(f64::INFINITY, f64::min)
    }

    /// Every throw that fits, best first.
    fn ranked(&self, q: &Query) -> Vec<usize> {
        let (throws, views) = &self.kinds[which(q.kind)];
        let reach = if q.kind == Kind::Flash { FLASH_REACH } else { REACH };
        let level = q.level.filter(|_| q.to.is_none() && q.from.is_none());
        let off = |place: Option<Place>, at| place.map_or(Some(0.0), |place| place.away(at));
        let mut found: Vec<(f64, usize)> = Vec::new();
        for (i, t) in throws.iter().enumerate() {
            let spot = self.spot(t);
            let (Some(to), Some(from)) = (off(q.to, t.at), off(q.from, spot.feet)) else { continue };
            if to > reach || from > STAND_REACH || level.is_some_and(|level| !level.has(t.at)) || q.how.is_some_and(|how| how != self.moves(t)) {
                continue;
            }
            let mut worse = 0.0;
            if let Some([a, b]) = q.view() {
                let closed = views[t.views.start as usize..t.views.end as usize].iter().find(|v| v.places == [a, b] || v.places == [b, a]);
                let Some(v) = closed else { continue };
                worse += (100.0 - f64::from(v.share)) * 1.2;
            }
            worse += if t.own { 60.0 } else { 0.0 } + to * 0.6 + from * 0.2 + [0.0, 8.0, 15.0][usize::from(spot.hold.min(2))];
            worse += t.loose + harder(self.way(t)) - 15.0 * t.score;
            if t.rounds > 0 {
                worse -= 70.0 + 2.0 * t.rounds.min(30) as f64;
            }
            found.push((worse, i));
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        found.into_iter().map(|(_, i)| i).collect()
    }

    /// The views that smokes of this map close, by name: "CT Spawn and Mid Doors".
    pub fn closed(&self) -> Vec<(String, [u8; 2])> {
        let mut out: Vec<(String, [u8; 2])> = Vec::new();
        for v in &self.kinds[0].1 {
            let mut places = v.places;
            places.sort_unstable_by_key(|p| self.name(*p));
            if out.iter().any(|(_, known)| *known == places) || places.iter().any(|p| self.names[usize::from(*p)].is_empty()) {
                continue;
            }
            out.push((format!("{} and {}", self.name(places[0]), self.name(places[1])), places));
        }
        out.sort_unstable();
        out
    }

    fn moves(&self, t: &LineUp) -> Move {
        match self.way(t).technique {
            Technique::Stand => Move::Stand,
            Technique::Crouch => Move::Crouch,
            Technique::Jump => Move::Jump,
            Technique::Run(_) | Technique::RunTo(..) | Technique::Walk(_) => Move::Run,
            Technique::RunJump(_) | Technique::RunJumpTo(..) => Move::RunJump,
        }
    }

    fn name(&self, place: u8) -> &str {
        match self.names[usize::from(place)].as_str() {
            "" => "the map",
            name => name,
        }
    }

    /// "From Long Doors to Bombsite A".
    pub fn title(&self, t: &LineUp) -> String {
        let from = self.name(self.spot(t).place);
        // A flash can go off high over everything that has a name.
        if self.names[usize::from(t.place)].is_empty() { format!("From {from}") } else { format!("From {from} to {}", self.name(t.place)) }
    }

    /// "Jump throw with both buttons · in a corner · thrown in 4 rounds of your matches".
    pub fn about(&self, t: &LineUp) -> String {
        let rounds = if t.rounds > 0 { format!(" · thrown in {} rounds of your matches", t.rounds) } else { String::new() };
        format!("{} · {}{rounds}", way_name(self.way(t)), self.holds(t))
    }

    fn holds(&self, t: &LineUp) -> &'static str {
        ["in a corner", "against a wall", "in the open"][usize::from(self.spot(t).hold.min(2))]
    }

    /// Seconds until it lies still or goes off.
    pub fn seconds(&self, t: &LineUp) -> f64 {
        f64::from(t.ticks) / 64.0
    }

    /// What to do, a step at a time.
    pub fn steps(&self, t: &LineUp) -> Vec<String> {
        let way = self.way(t);
        let hold = format!("Hold {}", button(way));
        let mut steps = vec![format!("Stand {} at the marked place.", self.holds(t))];
        let keep = format!("{hold}, aim, let go, and keep the aim for a moment.");
        let aim = format!("{hold} and aim.");
        let keys = |side: i16| match side {
            90 => "A",
            -90 => "D",
            s if s > 0 => "W and A together",
            _ => "W and D together",
        };
        match way.technique {
            Technique::Stand => steps.extend(["Stand still.".into(), keep]),
            Technique::Crouch => steps.extend(["Crouch all the way down.".into(), keep]),
            Technique::Jump => steps.extend([
                "Stand still and touch no movement key.".into(),
                format!("{hold}, aim, jump and let go at about the same time. Keep the aim until it is out of your hand."),
            ]),
            Technique::Run(0) => steps.extend([aim, "Press W and let go of the button at the same moment. Keep W held.".into()]),
            Technique::Run(_) | Technique::Walk(_) => steps.extend([aim, "Hold W for 0.6 seconds, then let go of the button and keep running.".into()]),
            Technique::RunTo(_, side) => {
                steps.extend([aim, format!("Hold {} alone for 0.6 seconds, then let go of the button and keep running. Don't move the mouse while you run.", keys(side))]);
            }
            Technique::RunJump(0) => steps.extend([aim, "Press W and jump together, and let go of the button.".into()]),
            Technique::RunJump(_) => steps.extend([aim, "Hold W for 0.6 seconds, jump with W still held, and let go of the button.".into()]),
            Technique::RunJumpTo(_, side) => {
                steps.extend([aim, format!("Hold {} for 0.6 seconds, jump with both still held, and let go of the button. Don't move the mouse.", keys(side))]);
            }
        }
        steps
    }

    /// Where it ends, how exact it has to be, and what it does.
    pub fn notes(&self, kind: Kind, t: &LineUp) -> Vec<String> {
        let ends = if kind == Kind::Smoke { "lies still" } else { "goes off" };
        let bounces = if t.bounces == 1 { "1 bounce".into() } else { format!("{} bounces", t.bounces) };
        let lands = lands(self.moves(t));
        let mut notes = vec![
            format!("It {ends} after {:.1} seconds with {bounces}. With the aim a quarter of a degree off, it lands up to {:.0} units away.", self.seconds(t), t.loose),
            format!("Of real smokes thrown this way, {lands}% came to rest within 40 units."),
        ];
        let views = &self.kinds[which(kind)].1[t.views.start as usize..t.views.end as usize];
        let name = |p: u8| self.name(p);
        match kind {
            Kind::Smoke if !views.is_empty() => {
                let closed: Vec<String> = views.iter().map(|v| format!("{} and {} ({}%)", name(v.places[0]), name(v.places[1]), v.share)).collect();
                notes.push(format!("Closes the view between {}.", closed.join(", ")));
            }
            Kind::Flash => {
                if !views.is_empty() {
                    let seen: Vec<String> = views.iter().map(|v| format!("{} ({}%)", name(v.places[0]), v.share)).collect();
                    notes.push(format!("Seen from {}.", seen.join(", ")));
                }
                notes.push(if t.own { "You would see it yourself: turn away." } else { "You are out of its sight." }.into());
            }
            _ => {}
        }
        notes
    }

    /// The console commands to stand there with that aim in a practice match.
    pub fn practice(&self, t: &LineUp) -> String {
        practice(self.spot(t).feet, t.pitch, t.yaw)
    }
}

/// A map's throws without any matches, for tests.
#[cfg(test)]
pub fn listed(map: &str) -> LineUps {
    LineUps::read(MAPS.iter().find(|m| m.name == map).expect("listed").list).expect("a list")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dust2() -> LineUps {
        listed("de_dust2")
    }

    const ASKED: Query = Query { kind: Kind::Smoke, to: None, from: None, between: None, how: None, level: None };

    #[test]
    fn every_list_can_be_read() {
        for m in &MAPS {
            let list = LineUps::read(m.list).unwrap_or_else(|e| panic!("{}: {e:#}", m.name));
            assert!(list.kinds.iter().all(|(throws, _)| throws.len() > 10_000), "{}", m.name);
            println!("{}: {} views", m.name, list.closed().len());
            assert!(list.closed().len() > 5, "{}", m.name);
            assert!(has(m.name));
        }
        assert!(LineUps::read(b"nothing").is_err());
        assert!(!has("de_train"));
    }

    #[test]
    fn says_how_each_map_did() {
        let short: Vec<_> = MAPS.iter().filter(|m| m.tested().contains("just short of the goal")).map(|m| m.name).collect();
        assert_eq!(short, ["de_mirage"]);
        let untested: Vec<_> = MAPS.iter().filter(|m| m.tested().contains("no pro matches")).map(|m| m.name).collect();
        assert_eq!(untested, ["de_cache"]);
    }

    #[test]
    fn the_numbers_are_those_of_the_sealed_test() {
        let exam = concat!(env!("CARGO_MANIFEST_DIR"), "/../../research/grenades/page/exam.json");
        let exam: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(exam).unwrap()).unwrap();
        let row = |rows: &serde_json::Value, map: &Map| rows.as_array().unwrap().iter().find(|r| format!("de_{}", r[0].as_str().unwrap().to_lowercase()) == map.name).cloned();
        for m in &MAPS {
            assert_eq!(row(&exam["landing"], m).unwrap()[1], m.lands, "{}", m.name);
            let found = row(&exam["discovery"]["smokes"], m).map(|r| (r[1].as_u64().unwrap() as u32, r[2].as_u64().unwrap() as u32));
            assert_eq!(found, m.found, "{}", m.name);
        }
        assert_eq!(exam["discovery"]["pass"], GOAL);
        for (name, how) in [("stand", Move::Stand), ("crouch", Move::Crouch), ("jump", Move::Jump), ("run", Move::Run), ("runjump", Move::RunJump)] {
            assert_eq!(exam["recipe"][name][0].as_f64().unwrap().round(), f64::from(lands(how)), "{name}");
        }
    }

    #[test]
    fn says_what_a_throw_forgives() {
        // The lists only hold throws that a small slip moves by less than 20 units.
        let list = dust2();
        assert!(list.kinds.iter().flat_map(|(throws, _)| throws).all(|t| t.loose < 20.0));
        let t = list.get(Kind::Smoke, 0);
        assert!(list.notes(Kind::Smoke, t)[0].ends_with(&format!("lands up to {:.0} units away.", t.loose)));
    }

    #[test]
    fn finds_what_lands_there() {
        let list = dust2();
        assert!(list.search(&ASKED).is_empty(), "nothing asked");
        let to = [-311.0, 1453.0];
        let place = |at| Some(Place { at, level: None });
        let found = list.search(&Query { to: place(to), ..ASKED });
        assert!(!found.is_empty() && found.len() <= MOST);
        for i in &found {
            let t = list.get(Kind::Smoke, *i);
            assert!((t.at[0] - to[0]).hypot(t.at[1] - to[1]) <= REACH);
        }
        let from = list.spot(list.get(Kind::Smoke, found[0])).feet;
        let both = list.search(&Query { to: place(to), from: place([from[0], from[1]]), ..ASKED });
        assert!(both.contains(&found[0]));
        let standing = list.search(&Query { to: place(to), how: Some(Move::Stand), ..ASKED });
        assert!(standing.iter().all(|i| list.moves(list.get(Kind::Smoke, *i)) == Move::Stand));
    }

    #[test]
    fn a_picked_place_is_on_its_own_level() {
        let list = listed("de_nuke");
        // The height its radar gives.
        let split = -495.0;
        let level = |at: [f64; 3]| Level { split, lower: at[2] < split };
        let place = |at: [f64; 3]| Some(Place { at: [at[0], at[1]], level: Some(level(at)) });
        let smokes = list.all(Kind::Smoke);
        let mut crossed = 0;
        for t in smokes.iter().step_by(400).chain(smokes.iter().filter(|t| level(t.at) != level(list.spot(t).feet)).step_by(100)) {
            let feet = list.spot(t).feet;
            // Which level the map shows makes no difference to a place.
            let shown = Some(Level { split, lower: !level(feet).lower });
            for i in list.search(&Query { from: place(feet), level: shown, ..ASKED }) {
                let found = list.get(Kind::Smoke, i);
                assert_eq!(level(list.spot(found).feet), level(feet), "stands on the other level");
                crossed += u32::from(level(found.at) != level(feet));
            }
            for i in list.search(&Query { to: place(t.at), from: place(feet), ..ASKED }) {
                let found = list.get(Kind::Smoke, i);
                assert_eq!((level(list.spot(found).feet), level(found.at)), (level(feet), level(t.at)));
            }
        }
        assert!(crossed > 0, "throws to the other level are found too");
    }

    #[test]
    fn finds_what_closes_a_view() {
        let list = dust2();
        let closed = list.closed();
        assert!(closed.windows(2).all(|w| w[0].0 < w[1].0), "in order, each once");
        for (name, [a, b]) in closed {
            let found = list.search(&Query { between: Some([a, b]), ..ASKED });
            assert!(!found.is_empty(), "{name}");
            assert_eq!(found, list.search(&Query { between: Some([b, a]), ..ASKED }), "either way round");
        }
    }

    #[test]
    fn marks_what_players_throw_twice() {
        let mut list = dust2();
        let index = list.kinds[0].0.iter().position(|t| t.way == 4).expect("a jump throw");
        let u = list.get(Kind::Smoke, index).clone();
        let thrower = Technique::Jump.thrower(list.spot(&u).feet, 0.0, u.pitch, u.yaw);
        let thrown = |round| Thrown {
            steamid: 1,
            kind: Kind::Smoke,
            round,
            tick: 0,
            how: How::Jump,
            feet: thrower.feet,
            eye: thrower.eye,
            speed: thrower.speed,
            pitch: u.pitch,
            yaw: u.yaw - 360.0,
            strength: 1.0,
            at: u.at,
            ticks: 100,
            struck: false,
        };
        let (a, b) = (thrown(1), thrown(2));
        list.mark(&[(1, &a), (1, &a)]);
        assert!(list.kinds[0].0.iter().all(|t| t.rounds == 0), "one round isn't enough");
        let elsewhere = Thrown { yaw: a.yaw + 20.0, ..thrown(3) };
        list.mark(&[(1, &a), (1, &b), (2, &b), (2, &elsewhere)]);
        let marked: Vec<usize> = list.kinds[0].0.iter().map(|t| t.rounds).filter(|r| *r > 0).collect();
        assert_eq!(marked, [3], "not the one with another aim");
    }
}
