//! How often smokes miss a line-up, taking all matches of a database as one
//! player's, and how often that is said of one that was meant for somewhere
//! else: of the throws that landed a known line-up, how many would be called a
//! miss of another if theirs wasn't known. Prints no names.
//!
//!     cargo run --release -p prem-track-btw --example line_ups -- CSGO_FOLDER matches.db MAP...
//!

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result, ensure};
use cs2_analysis::thrown::{Kind, Throws, Thrown};
use cs2_cli::smokes::{self, Fix, Known};
use cs2_store::Store;
use cs2_throws::flight;
use cs2_throws::release::Thrower;
use cs2_throws::world::{Shapes, there};

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

fn share(list: &[f64], within: f64) -> f64 {
    100.0 * list.iter().filter(|v| **v <= within).count() as f64 / list.len().max(1) as f64
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ensure!(args.len() > 2, "line_ups CSGO_FOLDER matches.db MAP...");
    let csgo: &std::path::Path = args[0].as_ref();
    let store = Store::open(args[1].as_ref())?;
    for map in &args[2..] {
        let mut all: Vec<(i64, Throws, cs2_analysis::timeline::Timeline)> = Vec::new();
        for id in 1..=store.match_count()? as i64 * 2 {
            let Some(m) = store.stored_match(id)?.filter(|m| m.map == *map) else { continue };
            all.push((m.id, store.throws(id)?.context("no throws")?, store.timeline(id)?.context("no timeline")?));
        }
        let ground = smokes::ground(csgo, map)?;
        let shapes = Shapes::load(csgo, map)?;
        let fresh = shapes.tree(flight::HALF, |p| there(p) && flight::stops(p));
        // Of each match's smokes, how many land on the installed map where they did.
        let lands = |t: &&Thrown| ground.throw(&t.thrower(), t.strength, flight::Kind::Smoke).is_some_and(|l| dist(l.at, t.at) < 20.0);
        let mut same: Vec<f64> = Vec::new();
        for (_, t, _) in &all {
            let smokes: Vec<&Thrown> = t.thrown.iter().filter(|t| t.kind == Kind::Smoke && !t.struck).collect();
            same.push(100.0 * smokes.iter().filter(|t| lands(t)).count() as f64 / smokes.len().max(1) as f64);
        }
        same.sort_by(f64::total_cmp);
        println!("{map}: smokes that land where they did, by match: least {:.0}%, middle {:.0}%", same[0], same[same.len() / 2]);
        let known = Known(all.iter().flat_map(|(id, t, _)| t.thrown.iter().map(move |t| (*id, t))).filter(|(_, t)| t.kind == Kind::Smoke).collect());
        let (next, out) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
        std::thread::scope(|scope| {
            for _ in 0..5 {
                scope.spawn(|| {
                    while let Some(&(id, t)) = known.0.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let (_, throws, timeline) = all.iter().find(|a| a.0 == id).unwrap();
                        let missed = known.missed(&ground, id, t, throws, timeline, 64.0);
                        // What if the line-up it landed weren't known?
                        let landed = known.rounds(t, (id, t.round)) >= 2;
                        let wrongly = landed.then(|| {
                            let same = |o: &Thrown| o.how == t.how && dist(o.feet, t.feet) < 96.0 && dist(o.at, t.at) < 60.0;
                            let rest = Known(known.0.iter().filter(|(_, o)| std::ptr::eq(*o, t) || !same(o)).copied().collect());
                            rest.missed(&ground, id, t, throws, timeline, 64.0)
                        });
                        out.lock().unwrap().push((id, t, missed, wrongly));
                    }
                });
            }
        });
        let out = out.into_inner().unwrap();
        let count = |f: &dyn Fn(&Fix) -> bool| out.iter().filter(|o| o.2.as_ref().is_some_and(|m| f(&m.fix))).count();
        let landed = out.iter().filter(|o| o.3.is_some()).count();
        let wrong: Vec<_> = out.iter().filter_map(|o| Some((o.1, o.3.as_ref()?.as_ref()?))).collect();
        println!("{map}: {} matches, {} smokes, {landed} landed a line-up", all.len(), known.0.len());
        println!(
            "  missed: aim {}, stand still {}, hit an enemy {}, in a fire {}, door or window {}",
            count(&|f| matches!(f, Fix::Aim(_))),
            count(&|f| *f == Fix::StandStill),
            count(&|f| *f == Fix::Struck),
            count(&|f| *f == Fix::Fire),
            count(&|f| *f == Fix::Shut)
        );
        for (id, t, missed, wrongly) in &out {
            for (what, m) in [("miss", missed.as_ref()), ("wrong", wrongly.as_ref().and_then(Option::as_ref))] {
                let Some((m, Fix::Aim(a))) = m.map(|m| (m, m.fix)) else { continue };
                let like = |o: &&(i64, &Thrown)| o.1.how == t.how && (o.1.strength - t.strength).abs() < 0.1 && dist(o.1.feet, m.target.feet) < 48.0;
                let rounds = |f: &dyn Fn(&(i64, &Thrown)) -> bool| {
                    let mut r: Vec<_> = known.0.iter().filter(like).filter(|o| (o.0, o.1.round) != (*id, t.round) && f(o)).map(|o| (o.0, o.1.round)).collect();
                    r.sort_unstable();
                    r.dedup();
                    r.len()
                };
                let own = rounds(&|o| o.1.steamid == t.steamid && dist(o.1.at, m.target.at) < 48.0);
                let ownmatch = rounds(&|o| o.0 == *id && dist(o.1.at, m.target.at) < 48.0);
                let beside = rounds(&|o| dist(o.1.at, t.at) < 48.0 && dist(o.1.feet, t.feet) < 48.0);
                let feet = dist(t.feet, m.target.feet);
                let others = rounds(&|o| (48.0..400.0).contains(&dist(o.1.at, m.target.at)) && dist(o.1.at, t.at) >= 48.0);
                let turn = |o: &Thrown| ((o.yaw - m.target.yaw + 540.0).rem_euclid(360.0) - 180.0).hypot(o.pitch - m.target.pitch);
                let aims = rounds(&|o| turn(o.1) < 8.0 && dist(o.1.at, m.target.at) >= 48.0 && dist(o.1.at, t.at) >= 48.0);
                println!("F {map} {what} {:?} {:.0} {:.2} {} {own} {ownmatch} {beside} {feet:.0} {:.0} {others} {aims}", t.how, m.off, a.left.hypot(a.up), m.rounds, a.loose);
            }
        }
        println!("  said wrongly of {} that landed another ({:.1}%)", wrong.len(), 100.0 * wrong.len() as f64 / landed.max(1) as f64);
        for (t, m) in &wrong {
            let change = if let Fix::Aim(a) = m.fix { a.left.hypot(a.up) } else { 0.0 };
            println!("    WRONG off {:.0} change {change:.2} support {} {:?} {}", m.off, m.rounds, t.how, m.text());
        }
        // The new aims once more, tick by tick, with the doors and windows of a
        // fresh round, and as they are written: to a tenth of a degree.
        let (mut again, mut written) = (Vec::new(), Vec::new());
        for m in out.iter().filter_map(|o| o.2.as_ref()) {
            let Fix::Aim(a) = m.fix else { continue };
            let t = m.throw.thrower();
            let lands = |left: f64, up: f64| {
                let turn = left / t.pitch.to_radians().cos();
                let (sin, cos) = turn.to_radians().sin_cos();
                let [x, y, z] = t.speed;
                let aimed = Thrower { speed: [x * cos - y * sin, x * sin + y * cos, z], pitch: t.pitch - up, yaw: t.yaw + turn, ..t };
                flight::fly(&fresh, flight::Kind::Smoke, aimed.release(m.throw.strength), |_| true, |_, _| ()).at
            };
            let tenth = |v: f64| (v * 10.0).round() / 10.0;
            again.push(dist(lands(a.left, a.up), m.target.at));
            written.push(dist(lands(tenth(a.left), tenth(a.up)), m.target.at));
            println!("    MISS off {:.0} change {:.2} support {} {:?} {}", m.off, a.left.hypot(a.up), m.rounds, m.how, m.text());
        }
        println!("  new aims: {} within 10 {:.0}%, 20 {:.0}%; as written within 20 {:.0}%, 40 {:.0}%", again.len(), share(&again, 10.0), share(&again, 20.0), share(&written, 20.0), share(&written, 40.0));
    }
    Ok(())
}
