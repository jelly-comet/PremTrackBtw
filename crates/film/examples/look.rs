//! Draws made-up scenes, to judge how the film looks.
//!
//!     cargo run --release -p cs2-film --example look -- <maps> <out> <map> <shot>...
//!
//! A shot is `name:x,y,z,yaw,view`: people are placed around that spot, and
//! `view` is `eye`, `chase`, `high` or `wide`.

use std::path::Path;
use std::time::Instant;

use cs2_analysis::replay::{GrenadeKind, Side};
use cs2_film::plan::{Camera, Picture, Shape};
use cs2_film::render::*;
use cs2_film::world::{V3, World, add, scale, sub};

fn save(path: &Path, p: &Picture) -> anyhow::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut e = png::Encoder::new(file, p.width as u32, p.height as u32);
    e.set_color(png::ColorType::Rgba);
    e.set_compression(png::Compression::Fast);
    e.write_header()?.write_image_data(p.pixels.as_flattened())?;
    Ok(())
}

/// Seconds this program has kept processors busy; unlike the clock, it does
/// not count what others do on the machine.
fn busy() -> f32 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let fields: Vec<&str> = stat.rsplit(')').next().unwrap_or("").split_whitespace().collect();
    [11, 12].iter().filter_map(|&i| fields.get(i)?.parse::<f32>().ok()).sum::<f32>() / 100.0
}

fn floor(world: &World, p: V3) -> V3 {
    let from = [p[0], p[1], p[2] + 30.0];
    world.ray(from, [0.0, 0.0, -1.0], 400.0).map_or(p, |s| [p[0], p[1], from[2] - s.distance])
}

fn someone(world: &World, player: u8, side: Side, at: V3, yaw: f32, hold: Hold) -> Figure {
    let at = floor(world, at);
    let left = moment::left_of(yaw);
    let ahead = moment::ahead(yaw);
    let foot = |s: f32| Foot { at: floor(world, add(at, add(scale(left, 5.6 * s), scale(ahead, 3.2 * s)))), yaw: yaw + 14.0 * s - 6.0, heel: 0.0 };
    Figure { player, side, at, yaw, hips: yaw - 10.0, feet: [foot(1.0), foot(-1.0)], hold, ..Figure::default() }
}

fn crowd(world: &World, at: V3, yaw: f32) -> Moment {
    let ahead = moment::ahead(yaw);
    let left = moment::left_of(yaw);
    let spot = |a: f32, l: f32| add(at, add(scale(ahead, a), scale(left, l)));
    let mut hero = someone(world, 0, Side::T, at, yaw, Hold::Wooden);
    hero.hero = true;
    hero.recoil = 0.8;
    let mut kneeling = someone(world, 1, Side::Ct, spot(300.0, 60.0), yaw + 170.0, Hold::Rifle);
    kneeling.crouch = 1.0;
    let standing = someone(world, 2, Side::Ct, spot(420.0, -70.0), yaw + 185.0, Hold::Sniper);
    let friend = someone(world, 3, Side::T, spot(120.0, 90.0), yaw + 20.0, Hold::Pistol);
    let mut dead = someone(world, 4, Side::Ct, spot(200.0, -60.0), yaw + 160.0, Hold::Rifle);
    dead.fallen = Some((5.0, yaw + 20.0));
    let mut m = Moment { figures: vec![hero, kneeling, standing, friend, dead], second: 3.0, seconds: 20.0, ..Moment::default() };
    m.tracers.push(Tracer { player: 0, yaw, pitch: 0.0, age: 0.008, hit: None });
    m
}

fn camera(at: V3, yaw: f32, kind: &str) -> Camera {
    let ahead = moment::ahead(yaw);
    let left = moment::left_of(yaw);
    let see = |back: f32, side: f32, up: f32, on: f32, high: f32, fov: f32| Camera {
        eye: add(at, add(scale(ahead, -back), add(scale(left, side), [0.0, 0.0, up]))),
        target: add(at, add(scale(ahead, on), [0.0, 0.0, high])),
        roll: 0.0,
        fov,
    };
    match kind {
        "eye" => see(-10.0, 0.0, 64.0, 200.0, 60.0, 75.0),
        "high" => see(520.0, 260.0, 620.0, 150.0, 20.0, 50.0),
        "wide" => see(1500.0, 700.0, 1500.0, 300.0, 0.0, 50.0),
        "close" => see(-120.0, 45.0, 62.0, 0.0, 42.0, 45.0),
        "side" => see(0.0, 150.0, 50.0, 20.0, 38.0, 45.0),
        "front" => see(-170.0, -30.0, 45.0, 0.0, 38.0, 40.0),
        _ => see(125.0, -38.0, 92.0, 160.0, 48.0, 62.0),
    }
}

/// Open places on a map with a long view, best first: where and which way.
fn views(world: &World, nav: &awpy::nav::Nav, areas: u32) -> Vec<(V3, f32)> {
    let mut found: Vec<(f32, V3, f32)> = Vec::new();
    for area in (0..areas).filter_map(|i| nav.area(i)).filter(|a| a.size() > 9000.0) {
        let c = area.centroid();
        let at = floor(world, c);
        let far = |yaw: f32, back: f32| {
            let from = add(at, [0.0, 0.0, 60.0]);
            world.ray(from, scale(moment::ahead(yaw), back), 1500.0).map_or(1500.0, |s| s.distance)
        };
        for yaw in (0..360).step_by(20).map(|y| y as f32) {
            let ahead = [-24.0, -12.0, 0.0, 12.0, 24.0].iter().map(|d| far(yaw + d, 1.0)).sum::<f32>() / 5.0;
            if far(yaw, -1.0) > 150.0 && far(yaw + 90.0, 1.0) > 70.0 && far(yaw - 90.0, 1.0) > 70.0 {
                // Walls near the view are nicer than an empty plain.
                found.push((ahead - 0.25 * (far(yaw + 45.0, 1.0) + far(yaw - 45.0, 1.0)), at, yaw));
            }
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<(V3, f32)> = Vec::new();
    for (_, at, yaw) in found {
        if out.iter().all(|o| cs2_film::world::length(sub(o.0, at)) > 700.0) {
            out.push((at, yaw));
        }
    }
    out
}

/// A camera kept out of walls.
fn free(world: &World, mut camera: Camera, on: V3) -> Camera {
    let way = sub(camera.eye, on);
    let far = cs2_film::world::length(way);
    let way = scale(way, 1.0 / far);
    if let Some(s) = world.ray(on, way, far + 10.0) {
        camera.eye = add(on, scale(way, (s.distance - 10.0).max(20.0)));
    }
    camera
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [maps, out, map, shots @ ..] = args.as_slice() else { anyhow::bail!("look <maps> <out> <map> [demo] <shot>...") };
    let (maps, out) = (Path::new(maps), Path::new(out));
    std::fs::create_dir_all(out)?;
    let clock = Instant::now();
    let world = World::read(&maps.join(format!("{map}.mesh")))?;
    println!("map read in {:.2} s", clock.elapsed().as_secs_f32());
    let clock = Instant::now();
    let mut renderer = Renderer::new(&world, map, &out.join("cache"));
    println!("light ready in {:.2} s, {:.1} s of work", clock.elapsed().as_secs_f32(), busy());
    let nav = awpy::nav::Nav::from_file(&maps.join(format!("{map}.nav")))?;
    let places = if shots.iter().any(|s| s.contains(":auto")) { views(&world, &nav, 20_000) } else { Vec::new() };
    let demo = shots.iter().find(|s| s.ends_with(".dem")).map(|p| cs2_analysis::replay::Demo::open(Path::new(p))).transpose()?;
    let mut takes: Vec<(i32, cs2_film::take::Take, Stage)> = Vec::new();
    let mut picture = Picture::new(Shape::Tall.size()[0], Shape::Tall.size()[1]);
    for shot in shots.iter().filter(|s| !s.ends_with(".dem")) {
        let (name, rest) = shot.split_once(':').unwrap_or(("shot", shot));
        let parts: Vec<&str> = rest.split(',').collect();
        let number = |i: usize| parts.get(i).and_then(|p| p.trim_start_matches('@').parse::<f32>().ok()).unwrap_or(0.0);
        // `@round,seconds,player,view[,frames]` shows a round of the demo.
        if parts[0].starts_with('@') {
            let (Some(demo), round) = (&demo, number(0) as i32) else { anyhow::bail!("a round needs a demo") };
            if !takes.iter().any(|t| t.0 == round) {
                let take = cs2_film::take::Take::read(demo, round)?;
                let stage = Stage::new(&take);
                takes.push((round, take, stage));
            }
            let (_, take, stage) = takes.iter().find(|t| t.0 == round).expect("just read");
            let frames = (number(4) as usize).max(1);
            let rate = f64::from(take.replay.tickrate) / 30.0;
            let start = f64::from(take.replay.live_tick) + f64::from(number(1)) * f64::from(take.replay.tickrate);
            let (clock, work) = (Instant::now(), busy());
            for frame in (0..frames).step_by(if parts.contains(&"half") { 2 } else { 1 }) {
                let scene = stage.moment(take, start + frame as f64 * rate, number(2) as u8, frame as f32 / 30.0);
                let Some(hero) = scene.figures.iter().find(|f| f.hero).or(scene.figures.first()) else { continue };
                let on = add(hero.at, [0.0, 0.0, 60.0]);
                let shown = free(&world, camera(hero.at, if parts.contains(&"still") { 90.0 } else { hero.yaw }, parts[3]), on);
                renderer.draw(&scene, &shown, &mut picture);
                let file = if frames > 1 { format!("{map}-{name}-{frame:04}.png") } else { format!("{map}-{name}.png") };
                save(&out.join(file), &picture)?;
            }
            println!("{name}: {:.0} ms, {:.0} ms of work a frame, with writing it", clock.elapsed().as_secs_f32() * 1000.0 / frames as f32, (busy() - work) * 1000.0 / frames as f32);
            continue;
        }
        let (at, yaw, view) = match parts[0].strip_prefix("auto") {
            Some(n) => {
                let (at, yaw) = places[n.parse::<usize>()? % places.len()];
                (at, yaw, parts[1])
            }
            None => (floor(&world, [number(0), number(1), number(2)]), number(3), parts[4]),
        };
        let mut scene = crowd(&world, at, yaw);
        let ahead = moment::ahead(yaw);
        if parts.contains(&"smoke") {
            scene.clouds.push(Cloud { at: floor(&world, add(at, scale(ahead, 520.0))), age: 6.0, grown: 1.0, left: 1.0 });
            scene.fires.push(Fire { at: floor(&world, add(at, add(scale(ahead, 260.0), scale(moment::left_of(yaw), -150.0)))), age: 2.0, grown: 1.0, left: 1.0 });
            let trail = (0..14).map(|i| add(at, add(scale(ahead, 200.0 - 12.0 * i as f32), [0.0, 0.0, 130.0 - 0.3 * (i * i) as f32]))).collect();
            scene.thrown.push(Thrown { kind: GrenadeKind::Flash, at: add(at, add(scale(ahead, 200.0), [0.0, 0.0, 130.0])), trail });
        }
        let camera = camera(at, yaw, view);
        let (clock, work) = (Instant::now(), busy());
        for _ in 0..4 {
            renderer.draw(&scene, &camera, &mut picture);
        }
        println!("{name}: {:.0} ms, {:.0} ms of work at {at:.0?} {yaw}", clock.elapsed().as_secs_f32() * 250.0, (busy() - work) * 250.0);
        save(&out.join(format!("{map}-{name}.png")), &picture)?;
    }
    Ok(())
}
