//! Draws the pictures: a round in 3D on an ordinary processor.
//!
//! [`Renderer::new`] works out a map's light once and keeps it on disk;
//! [`Stage`] looks over a round and gives the [`Moment`] at any tick;
//! [`Renderer::draw`] draws it. The same moment and camera give the same
//! picture to the last bit.
//!
//! A graphics card draws from the same parts: a [`Setting`] is what a map
//! needs, a [`Scenery`] what one frame adds to it. Whatever draws, people and
//! things are in the same places.
//!
//! Here a picture is drawn in small squares, each on its own: find the nearest
//! wall in four places of every pixel ([`view`]), shade it with baked light,
//! sun and shadows ([`shade`]), then lay smoke, fire and flashes over all
//! ([`effects`]).

/// Runs a function with the processor's wide instructions, where it has them.
macro_rules! widely {
    ($name:ident, $wide:ident, $body:ident, ($($arg:ident: $type:ty),*)) => {
        #[allow(clippy::too_many_arguments)]
        fn $name($($arg: $type),*) {
            #[cfg(target_arch = "x86_64")]
            if is_x86_feature_detected!("avx2") {
                // SAFETY: the processor was just asked.
                return unsafe { $wide($($arg),*) };
            }
            $body($($arg),*)
        }
        #[cfg(target_arch = "x86_64")]
        #[target_feature(enable = "avx2")]
        fn $wide($($arg: $type),*) {
            $body($($arg),*)
        }
    };
}
use widely;

pub mod bake;
pub mod effects;
pub mod figure;
pub mod moment;
pub mod palette;
pub mod shade;
pub mod texture;
pub mod view;
mod wide;

use std::path::Path;

use cs2_analysis::replay::{GrenadeKind, Side};
use rayon::prelude::*;

pub use figure::Bones;
pub use moment::{Burst, Cloud, Figure, Fire, Foot, Hold, Moment, PlantedBomb, Stage, Thrown, Tracer};

use crate::plan::{Camera, Picture};
use crate::world::{V3, World, add, cross, dot, length, scale, sub, unit};
use effects::{Light, Puff, Spark};
use figure::{Mesh, PAINTS, Paint};
use palette::{Palette, ink};
use shade::{Desk, Lamp, MOVING, Person, Silhouette};
use view::{TILE, Tile, View};

/// The bright colour of the film's player.
const ACCENT: u32 = 0xd4ff3a;
/// The light around someone in an open street, which needs no help.
const USUAL: f32 = 0.45;
const CT: [u32; 2] = [0x3f7fe0, 0x6fb4ff];
const T: [u32; 2] = [0xe07a2c, 0xffb347];

/// What a map needs to be drawn, whatever happens on it.
pub struct Setting {
    pub world: World,
    pub palette: Palette,
    pub baked: bake::Baked,
    pub textures: texture::Textures,
    pub haze: effects::Haze,
}

/// What one frame adds to its map: bodies, lights and all that flies.
pub struct Scenery {
    /// Bodies, weapons, things in the air.
    pub mesh: Mesh,
    pub people: Vec<Person>,
    pub lamps: Vec<Lamp>,
    /// Smoke clouds, which throw a shadow: middle and half their size.
    pub clouds: Vec<(V3, f32)>,
    pub puffs: Vec<Puff>,
    pub sparks: Vec<Spark>,
    /// The colour of the film's player.
    pub accent: V3,
    /// Seconds into the film.
    pub second: f32,
    /// The light around things that belong to nobody.
    pub around: [[V3; 2]; 3],
    pub bomb_light: f32,
    /// How much brighter than usual the picture is developed: more in dark
    /// rooms, as an eye gets used to them.
    pub exposure: f32,
}

pub struct Renderer {
    setting: Setting,
    owners: Vec<u32>,
    light: Light,
}

/// The colour of a paint on a side's people.
pub fn paint(paint: Paint, side: Option<Side>, accent: V3) -> V3 {
    let ct = side == Some(Side::Ct);
    let two = |a: u32, b: u32| ink(if ct { a } else { b });
    match paint {
        Paint::Skin => ink(0xd39a72),
        Paint::Shirt => two(CT[0], T[0]),
        Paint::Trousers => two(0x4a5a80, 0x7a6547),
        Paint::Vest => two(0x2f4270, 0x54412f),
        Paint::Pouch => two(0x42598a, 0x725a3e),
        Paint::Boot => two(0x35415a, 0x4d3b2d),
        Paint::Glove => two(0x2b364c, 0x443325),
        Paint::Helmet => two(0x3568b8, 0xd96a24),
        Paint::Band => two(0x1f2a40, 0x8a4a22),
        Paint::Lens => two(0x182a44, 0x202020),
        Paint::Gun => ink(0x23262b),
        Paint::GunLight => ink(0x4a4f57),
        Paint::Wood => ink(0x9a5a2e),
        Paint::Mark => if side.is_some() { two(CT[1], T[1]) } else { accent },
        Paint::BombLight => ink(0xff3018),
    }
}

/// One square: what is seen, then its light.
#[inline(always)]
fn square_body(stage: &shade::Stage, world: &World, people: &[(V3, V3)], tile: &mut Tile, desk: &mut Desk, x: usize, y: usize) {
    tile.start(stage.view, x, y);
    // People first: they hide walls behind them.
    let mesh = stage.mesh;
    for piece in &mesh.pieces {
        if let Some(b) = people.get(piece.owner as usize) {
            if !tile.sees(stage.view, b.0, b.1) {
                continue;
            }
        }
        if !tile.sees(stage.view, piece.low, piece.high) {
            continue;
        }
        for i in piece.first..piece.first + piece.count {
            let corners = mesh.triangles[i as usize].corners.map(|c| sub(mesh.points[c as usize], stage.view.eye));
            // Closed shapes: the far side is never seen.
            if dot(cross(sub(corners[1], corners[0]), sub(corners[2], corners[0])), corners[0]) < 0.0 {
                tile.triangle(stage.view, corners, MOVING + i, 1.0);
            }
        }
    }
    tile.walls(stage.view, world, |i| stage.baked.faces[i as usize].nearer);
    stage.square(tile, desk);
}
widely!(square, square_wide, square_body, (stage: &shade::Stage, world: &World, people: &[(V3, V3)], tile: &mut Tile, desk: &mut Desk, x: usize, y: usize));

impl Renderer {
    /// Gets a map ready. The first time this works out its light, which
    /// takes a while; `cache` keeps the result for the next time.
    pub fn new(world: &World, map: &str, cache: &Path) -> Renderer {
        Renderer { setting: Setting::new(world, map, cache), owners: Vec::new(), light: Light { width: 0, height: 0, dots: Vec::new() } }
    }

    /// Draws one frame. The picture's size is free.
    pub fn draw(&mut self, scene: &Moment, camera: &Camera, out: &mut Picture) {
        let (width, height) = (out.width, out.height);
        let view = View::new(camera, width, height);
        if self.light.dots.len() != width * height || self.light.width != width {
            self.light = Light { width, height, dots: vec![[0.0; 4]; width * height] };
        }
        let mut lap = Lap::new();
        let setting = &self.setting;
        let scenery = setting.scenery(scene, camera);
        let mesh = &scenery.mesh;
        self.owners.clear();
        self.owners.resize(mesh.triangles.len(), u32::MAX);
        let mut boxes = vec![([f32::MAX; 3], [f32::MIN; 3]); scene.figures.len()];
        for p in &mesh.pieces {
            self.owners[p.first as usize..(p.first + p.count) as usize].fill(p.owner);
            if let Some(b) = boxes.get_mut(p.owner as usize) {
                *b = ([0, 1, 2].map(|i| b.0[i].min(p.low[i])), [0, 1, 2].map(|i| b.1[i].max(p.high[i])));
            }
        }
        let silhouettes: Vec<Silhouette> =
            scenery.people.par_iter().enumerate().map(|(i, p)| Silhouette::new(p.middle, i as u32, mesh, &setting.baked.shadow)).collect();
        lap.end("scenery");
        let stage = shade::Stage {
            view: &view,
            palette: &setting.palette,
            baked: &setting.baked,
            textures: &setting.textures,
            mesh,
            owners: &self.owners,
            people: &scenery.people,
            silhouettes: &silhouettes,
            lamps: &scenery.lamps,
            clouds: &scenery.clouds,
            accent: scenery.accent,
            second: scenery.second,
            around: scenery.around,
            bomb_light: scenery.bomb_light,
        };
        let world = &setting.world;
        self.light.dots.par_chunks_mut(width * TILE).enumerate().for_each_init(
            || (Tile::new(), Desk::new()),
            |(tile, desk), (row, dots)| {
                for x in (0..width).step_by(TILE) {
                    square(&stage, world, &boxes, tile, desk, x, row * TILE);
                    let wide = TILE.min(width - x);
                    for (y, line) in dots.chunks_exact_mut(width).enumerate() {
                        for (i, dot) in line[x..x + wide].iter_mut().enumerate() {
                            let l = shade::Stage::pixel(desk, y * TILE + i);
                            *dot = [l[0], l[1], l[2], tile.near[1][y][i / wide::LANES].0[i % wide::LANES]];
                        }
                    }
                }
            },
        );
        lap.end("squares");
        effects::puffs(&mut self.light, &view, &setting.palette, &setting.haze, &scenery.puffs, &scenery.lamps);
        for spark in &scenery.sparks {
            match *spark {
                Spark::Glow { at, size, colour, sharp } => effects::glow(&mut self.light, &view, at, size, colour, sharp),
                Spark::Streak { from, to, size, colours } => effects::streak(&mut self.light, &view, from, to, size, colours),
            }
        }
        lap.end("airy");
        effects::finish(&self.light, &setting.palette, scenery.exposure, out);
        lap.end("finish");
    }
}

impl Setting {
    /// Gets a map ready. The first time this works out its light, which
    /// takes a while; `cache` keeps the result for the next time.
    pub fn new(world: &World, map: &str, cache: &Path) -> Setting {
        let palette = palette::of(map);
        let baked = bake::bake(world, &palette, map, cache);
        Setting { world: world.clone(), palette, baked, textures: texture::Textures::new(), haze: effects::Haze::new() }
    }

    /// Puts everything of a moment in its place.
    pub fn scenery(&self, scene: &Moment, camera: &Camera) -> Scenery {
        let accent = ink(ACCENT);
        let mut mesh = Mesh::default();
        let bones: Vec<figure::Bones> = scene.figures.iter().map(|f| figure::bones(f, &self.world)).collect();
        for (i, (f, b)) in scene.figures.iter().zip(&bones).enumerate() {
            // Through someone's own eyes one does not see their head.
            if length(sub(b.head.at, camera.eye)) > 16.0 {
                figure::build(&mut mesh, f, b, i as u32);
            }
        }
        if let Some(bomb) = scene.bomb.filter(|b| b.exploded.is_none()) {
            figure::planted(&mut mesh, bomb.at);
        }
        for t in &scene.thrown {
            figure::grenade(&mut mesh, t.at, scene.seconds * 11.0);
        }
        mesh.round_off();
        let shots = self.shots(scene, &bones);
        let people: Vec<Person> = scene.figures.par_iter().zip(&bones).map(|(f, b)| self.person(f, b, accent)).collect();
        let hero = scene.figures.iter().position(|f| f.hero);
        Scenery {
            mesh,
            exposure: self.exposure(camera, hero.map(|i| &people[i].around)),
            people,
            lamps: lamps(scene, &shots),
            clouds: scene.clouds.iter().map(|c| (add(c.at, [0.0, 0.0, 55.0]), 125.0 * c.grown * c.left.sqrt())).collect(),
            puffs: puffs(scene, camera.eye),
            sparks: sparks(scene, &bones, &shots, accent),
            accent,
            second: scene.second,
            around: self.around(scene.bomb.map(|b| b.at).or(scene.thrown.first().map(|t| t.at)).unwrap_or(camera.target)),
            bomb_light: scene.bomb.map_or((scene.seconds * 1.2).fract(), |b| b.light),
        }
    }

    /// The light that comes to a point from ahead and behind along each axis.
    fn around(&self, at: V3) -> [[V3; 2]; 3] {
        const RAYS: usize = 96;
        let mut sum = [[[0.0; 3]; 2]; 3];
        let mut all = [[0.0f32; 2]; 3];
        for i in 0..RAYS {
            let way = effects::all_ways(i, RAYS);
            let light = self.seen(at, way);
            for k in 0..3 {
                let side = usize::from(way[k] < 0.0);
                let share = way[k] * way[k];
                sum[k][side] = add(sum[k][side], scale(light, share));
                all[k][side] += share;
            }
        }
        // A floor of light, so that nobody disappears in a dark corner.
        let least = scale(self.palette.indoors, 0.9);
        [0, 1, 2].map(|k| [0, 1].map(|s| add(scale(sum[k][s], 1.0 / all[k][s].max(1e-6)), least)))
    }

    /// How much brighter the picture is developed: by the light around the
    /// camera and around the film's player.
    fn exposure(&self, camera: &Camera, hero: Option<&[[V3; 2]; 3]>) -> f32 {
        let bright = |around: &[[V3; 2]; 3]| around.iter().flatten().map(|&l| dot(l, [0.3, 0.55, 0.15])).sum::<f32>() / 6.0;
        let here = bright(&self.around(camera.eye));
        let mean = (here * hero.map_or(here, bright)).sqrt();
        if std::env::var_os("LOOK_TIMES").is_some() { eprintln!("bright {mean}"); }
        (USUAL / mean.max(1e-3)).powf(0.45).clamp(1.0, 2.4)
    }

    /// What light comes back from one way.
    fn seen(&self, from: V3, way: V3) -> V3 {
        let Some(stop) = self.world.ray(from, way, 4000.0) else { return self.palette.sky(way) };
        self.baked.shine(stop.triangle, add(from, scale(way, stop.distance)), way, &self.palette)
    }

    fn person(&self, f: &Figure, b: &figure::Bones, accent: V3) -> Person {
        let mut paints = PAINTS.map(|p| paint(p, Some(f.side), accent));
        if f.hero {
            paints[Paint::Mark as usize] = accent;
        }
        if f.fallen.is_some() {
            // The dead lose some of their colour.
            for p in &mut paints {
                let grey = dot(*p, [0.3, 0.5, 0.2]);
                *p = p.map(|v| (v * 0.45 + grey * 0.55) * 0.75);
            }
        }
        // Closeness darkens the ground: feet, hips and belly.
        let sole = |i: usize| add(b.ankle[i], add(scale(b.foot[i].up, -1.5), scale(b.foot[i].front, 1.5)));
        Person {
            around: self.around(add(b.chest.at, [0.0, 0.0, 2.0])),
            hero: f.hero && f.fallen.is_none(),
            balls: [(sole(0), 5.4), (sole(1), 5.4), (b.hips.at, 8.5), (b.chest.at, 8.0)],
            middle: scale(add(b.hips.at, b.chest.at), 0.5),
            paints,
            hurt: f.hurt,
        }
    }

    /// Where each shot starts and stops.
    fn shots(&self, scene: &Moment, bones: &[figure::Bones]) -> Vec<(V3, V3, Tracer)> {
        scene
            .tracers
            .iter()
            .filter_map(|t| {
                let i = scene.figures.iter().position(|f| f.player == t.player)?;
                let from = figure::muzzle(scene.figures[i].hold, &bones[i].gun);
                let to = t.hit.unwrap_or_else(|| {
                    let eye = add(scene.figures[i].at, [0.0, 0.0, 64.0 - 18.0 * scene.figures[i].crouch]);
                    let (sin, cos) = t.pitch.to_radians().sin_cos();
                    let flat = moment::ahead(t.yaw);
                    let way = [flat[0] * cos, flat[1] * cos, -sin];
                    add(eye, scale(way, self.world.ray(eye, way, 6000.0).map_or(6000.0, |s| s.distance)))
                });
                Some((from, to, *t))
            })
            .collect()
    }
}

/// What shines on everything around it.
fn lamps(scene: &Moment, shots: &[(V3, V3, Tracer)]) -> Vec<Lamp> {
    let mut lamps = Vec::new();
    for (from, _, t) in shots {
        let k = (-t.age * 45.0).exp();
        if k > 0.05 {
            lamps.push(Lamp { at: *from, colour: scale([3.4, 2.1, 1.0], k), reach: 170.0 });
        }
    }
    for f in &scene.fires {
        let k = f.grown * f.left * (1.0 + 0.12 * (scene.seconds * 23.0).sin() + 0.08 * (scene.seconds * 37.0).sin());
        lamps.push(Lamp { at: add(f.at, [0.0, 0.0, 34.0]), colour: scale([3.6, 1.2, 0.24], k), reach: 360.0 });
    }
    for b in &scene.bursts {
        let k = (-b.age * if b.flash { 11.0 } else { 8.0 }).exp();
        if k > 0.02 {
            let colour = if b.flash { [9.0, 9.5, 11.0] } else { [12.0, 6.0, 2.0] };
            lamps.push(Lamp { at: add(b.at, [0.0, 0.0, 12.0]), colour: scale(colour, k * 2.2), reach: 700.0 });
        }
    }
    if let Some(b) = scene.bomb {
        match b.exploded {
            None if b.light > 0.03 => {
                lamps.push(Lamp { at: add(b.at, [0.0, 0.0, 9.0]), colour: scale([3.2, 0.12, 0.05], b.light), reach: 150.0 });
            }
            Some(age) if age < 2.5 => {
                let k = (-age * 1.6).exp();
                lamps.push(Lamp { at: add(b.at, [0.0, 0.0, 120.0]), colour: scale([16.0, 7.5, 2.4], k * 3.0), reach: 2200.0 });
            }
            _ => {}
        }
    }
    lamps
}

/// Smoke this deep before somebody, in game units, still lets them be seen.
const SEEN_THROUGH: f32 = 9.0;
/// Who is this near the camera is who the picture is about; further away than
/// the second, they are not.
const CLOSE_BY: [f32; 2] = [290.0, 420.0];

/// How thick smoke may be so that the hero, and whoever the camera is close to,
/// can be seen through it: 1 where none is in the way. It follows the camera
/// without a jump.
fn thinness(scene: &Moment, eye: V3, clouds: &[Puff]) -> f32 {
    let share = |f: &Figure| {
        let chest = add(f.at, [0.0, 0.0, if f.fallen.is_some() { 14.0 } else { 44.0 }]);
        let way = sub(chest, eye);
        let far = length(way);
        let near = if f.hero { 1.0 } else { ((CLOSE_BY[1] - far) / (CLOSE_BY[1] - CLOSE_BY[0])).clamp(0.0, 1.0) };
        let deep: f32 = clouds.iter().map(|c| c.thick * c.depth(eye, scale(way, 1.0 / far.max(1.0)), far)).sum();
        1.0 - near * (1.0 - (SEEN_THROUGH / deep.max(1e-3)).min(1.0))
    };
    scene.figures.iter().map(share).fold(1.0, f32::min)
}

/// Smoke, flames and what is left of a blast, seen from `eye`.
fn puffs(scene: &Moment, eye: V3) -> Vec<Puff> {
    let mut puffs = Vec::new();
    for c in &scene.clouds {
        let grown = c.grown;
        puffs.push(Puff {
            at: add(c.at, [0.0, 0.0, 44.0 * grown]),
            wide: 30.0 + 122.0 * grown + 10.0 * (1.0 - c.left),
            high: 24.0 + 72.0 * grown,
            thick: c.left * c.left,
            colour: [0.80, 0.81, 0.83],
            burns: false,
            clock: c.age,
            seed: (c.at[0] * 0.13).fract() * 9.0,
        });
    }
    let thin = thinness(scene, eye, &puffs);
    puffs.iter_mut().for_each(|p| p.thick *= thin);
    for f in &scene.fires {
        puffs.push(Puff {
            at: add(f.at, [0.0, 0.0, 2.0]),
            wide: 40.0 + 85.0 * f.grown,
            high: 62.0,
            thick: f.grown * f.left,
            colour: [1.0; 3],
            burns: true,
            clock: scene.seconds,
            seed: (f.at[0] * 0.17).fract() * 9.0,
        });
    }
    let blast = |at: V3, age: f32, size: f32, last: f32| {
        let t = age / last;
        Puff {
            at: add(at, [0.0, 0.0, size * (0.3 + 0.5 * t)]),
            wide: size * (0.55 + 0.55 * t.sqrt()),
            high: size * (0.5 + 0.6 * t.sqrt()),
            thick: ((1.0 - t) * 1.1).clamp(0.0, 1.0).powi(2),
            colour: [0.30, 0.27, 0.25],
            burns: false,
            clock: age * 8.0,
            seed: (at[1] * 0.11).fract() * 9.0,
        }
    };
    for b in scene.bursts.iter().filter(|b| b.age < 1.2) {
        puffs.push(Puff { colour: if b.flash { [0.8; 3] } else { [0.3, 0.27, 0.25] }, ..blast(b.at, b.age, if b.flash { 34.0 } else { 80.0 }, 1.2) });
    }
    if let Some(age) = scene.bomb.and_then(|b| b.exploded).filter(|&a| a < 6.0) {
        puffs.push(blast(scene.bomb.expect("just looked").at, age, 420.0, 6.0));
    }
    puffs
}

/// Everything thin that shines: streaks, flashes and glows.
fn sparks(scene: &Moment, bones: &[figure::Bones], shots: &[(V3, V3, Tracer)], accent: V3) -> Vec<Spark> {
    let sparks = std::cell::RefCell::new(Vec::new());
    let glow = |at, size, colour, sharp| sparks.borrow_mut().push(Spark::Glow { at, size, colour, sharp });
    let streak = |from, to, size, colours| sparks.borrow_mut().push(Spark::Streak { from, to, size, colours });
    for t in &scene.thrown {
        let colour = match t.kind {
            GrenadeKind::Smoke | GrenadeKind::Decoy => [0.8, 0.9, 1.0],
            GrenadeKind::Flash => [1.0, 1.0, 0.8],
            GrenadeKind::Fire => [1.6, 0.6, 0.15],
            GrenadeKind::He => [1.4, 0.35, 0.25],
        };
        for (i, pair) in t.trail.windows(2).enumerate() {
            let k = |i: usize| 0.9 * (1.0 - i as f32 / t.trail.len() as f32).powi(2);
            streak(pair[0], pair[1], 1.3, [scale(colour, k(i)), scale(colour, k(i + 1))]);
        }
        glow(t.at, 9.0, scale(colour, 0.6), 2);
    }
    for (from, to, t) in shots {
        let i = scene.figures.iter().position(|f| f.player == t.player);
        let hero = i.is_some_and(|i| scene.figures[i].hero);
        let far = length(sub(*to, *from));
        let way = unit(sub(*to, *from));
        // The streak runs ahead and its tail catches up.
        let head = (t.age * 16_000.0 + 260.0).min(far);
        let tail = ((t.age - 0.02).max(0.0) * 9_000.0).min(far);
        let k = (1.0 - t.age / 0.16).max(0.0);
        let colour = if hero { add(scale(accent, 1.8), [0.5; 3]) } else { [2.6, 1.5, 0.6] };
        if head > tail {
            streak(add(*from, scale(way, tail)), add(*from, scale(way, head)), 0.8, [scale(colour, 0.25 * k), scale(colour, 1.5 * k)]);
        }
        let flash = (-t.age * 40.0).exp();
        if flash > 0.04 {
            let ahead = i.map_or(way, |i| bones[i].gun.front);
            glow(add(*from, scale(ahead, 4.0)), 13.0, scale([2.6, 1.4, 0.5], flash), 5);
            glow(add(*from, scale(ahead, 2.0)), 4.5, scale([7.0, 5.0, 2.6], flash), 2);
            streak(*from, add(*from, scale(ahead, 19.0)), 2.3, [scale([8.0, 5.0, 2.0], flash), [0.0; 3]]);
            for s in [-1.0, 1.0] {
                let side = i.map_or([0.0; 3], |i| scale(bones[i].gun.right, s));
                streak(*from, add(*from, add(scale(side, 8.0), scale(ahead, 6.0))), 1.2, [scale([6.0, 3.4, 1.2], flash), [0.0; 3]]);
            }
        }
        if t.age > 0.01 && far > 60.0 {
            // Where it hits: a spark and dust.
            let k = (-t.age * 22.0).exp();
            let colour = if t.hit.is_some() { [3.0, 0.5, 0.25] } else { [2.0, 1.4, 0.8] };
            glow(add(*to, scale(way, -2.0)), if t.hit.is_some() { 9.0 } else { 6.0 }, scale(colour, k), 3);
        }
    }
    for b in &scene.bursts {
        let k = (-b.age * 13.0).exp();
        let (colour, size) = if b.flash { ([5.0, 5.4, 6.2], 260.0) } else { ([7.0, 3.2, 0.9], 170.0) };
        glow(b.at, size, scale(colour, k), 4);
        glow(b.at, size * 0.28, scale(colour, 4.0 * k), 2);
    }
    for f in &scene.fires {
        // Embers rise from it, each on its own way, over and over.
        for i in 0..26u32 {
            let own = |n: u32| (((i * 7919 + n * 104_729 + 13) % 997) as f32 / 997.0 + f.at[0] * 0.013).rem_euclid(1.0);
            let life = 0.9 + 1.3 * own(1);
            let t = (scene.seconds / life + own(2)).fract();
            let (angle, far) = (own(3) * std::f32::consts::TAU, 105.0 * own(4).sqrt() * f.grown);
            let sway = (scene.seconds * (3.0 + 4.0 * own(5)) + 6.0 * own(6)).sin() * 7.0 * t;
            let at = add(f.at, [angle.cos() * far + sway, angle.sin() * far - sway, 12.0 + (60.0 + 90.0 * own(7)) * t]);
            let hot = (1.0 - t).powi(2) * (t * 12.0).min(1.0) * f.left;
            glow(at, 1.5 + 1.2 * own(8), scale([9.0, 3.0, 0.6], hot), 1);
        }
        glow(add(f.at, [0.0, 0.0, 26.0]), 170.0, scale([0.22, 0.06, 0.008], f.grown * f.left), 2);
    }
    if let Some(b) = scene.bomb {
        match b.exploded {
            None => glow(add(b.at, [2.0, 3.0, 4.6]), 22.0, scale([2.4, 0.10, 0.05], b.light), 4),
            Some(age) => glow(add(b.at, [0.0, 0.0, 140.0]), 900.0, scale([9.0, 4.4, 1.5], (-age * 2.6).exp()), 3),
        }
    }
    sparks.into_inner()
}

/// Tells how long each step takes, when `LOOK_TIMES` is set.
struct Lap(Option<std::time::Instant>);
impl Lap {
    fn new() -> Lap {
        Lap(std::env::var_os("LOOK_TIMES").map(|_| std::time::Instant::now()))
    }
    fn end(&mut self, step: &str) {
        if let Some(start) = &mut self.0 {
            eprint!("{step} {:.1} ms  ", start.elapsed().as_secs_f32() * 1000.0);
            *start = std::time::Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_never_hides_the_hero() {
        let figure = |x: f32, hero: bool| Figure { at: [x, 0.0, 0.0], hero, ..Figure::default() };
        let cloud = |x: f32| Cloud { at: [x, 0.0, 0.0], age: 5.0, grown: 1.0, left: 1.0 };
        let thick = |figures: Vec<Figure>, clouds: Vec<Cloud>| {
            let eye = [0.0, 0.0, 60.0];
            let puffs = puffs(&Moment { figures, clouds, ..Moment::default() }, eye);
            let way = [1.0, 0.0, 0.0];
            (puffs[0].thick, puffs.iter().map(|p| p.thick * p.depth(eye, way, 600.0)).sum::<f32>())
        };
        // Behind the hero, or before an enemy far away, it is as thick as it was.
        assert_eq!(thick(vec![figure(160.0, true)], vec![cloud(900.0)]).0, 1.0);
        assert_eq!(thick(vec![figure(160.0, true), figure(1500.0, false)], vec![cloud(900.0)]).0, 1.0);
        // Between the camera and the hero, or around the camera, it lets them through.
        assert!(thick(vec![figure(600.0, true)], vec![cloud(300.0), cloud(350.0)]).1 < 1.2 * SEEN_THROUGH);
        assert!(thick(vec![figure(160.0, true)], vec![cloud(0.0)]).0 < 0.1);
        assert!(thick(vec![figure(160.0, false)], vec![cloud(0.0)]).0 < 0.1);
    }
}
