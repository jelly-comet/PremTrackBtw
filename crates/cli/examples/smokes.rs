//! The smoke tips of every saved match of a player, to look into. It prints
//! no names. `all` takes every player of the matches in turn, with the same
//! line-ups. With maps it takes only the matches on those.
//!
//!     cargo run --release -p prem-track-btw --example smokes -- matches.db STEAMID [all] [MAP...]

use anyhow::{Context, Result};
use cs2_analysis::thrown::{Open, Thrown};
use cs2_cli::smokes::{self, Covering, Fix};
use cs2_store::Store;
use cs2_throws::solid::Tree;
use cs2_throws::world::{Shapes, there};
use cs2_throws::{flight, smoke};

/// The map again, with its doors and windows, and for a view.
struct Trees {
    map: String,
    fresh: Tree,
    smoke: Tree,
    sight: Tree,
}

struct Checked {
    off: f64,
    hides: bool,
    in_time: bool,
    clear: bool,
    tries: usize,
    good: usize,
}

/// Throws a cover again without what the search shortens.
fn check(map: &str, trees: &mut Option<Trees>, c: &Covering, o: &Open) -> Result<Checked> {
    if trees.as_ref().is_none_or(|t| t.map != map) {
        *trees = None;
        let shapes = Shapes::load(&cs2_cli::local::cs2_game_dir().context("no CS2")?, map)?;
        *trees = Some(Trees {
            map: map.into(),
            fresh: shapes.tree(flight::HALF, |p| there(p) && flight::stops(p)),
            smoke: shapes.tree(smoke::HALF, |p| there(p) && !p.breaks && p.class != "prop_door_rotating" && smoke::stops(p)),
            sight: shapes.tree([0.05; 3], |p| there(p) && p.acts_as.is_empty()),
        });
    }
    let t = trees.as_ref().context("just read")?;
    let (victim, killer) = (o.eye.map(f64::from), o.killer_eye.map(f64::from));
    let (tick, feet) = o.been[c.throw.from];
    let feet = feet.map(f64::from);
    let dip = t.fresh.sweep([feet[0], feet[1], feet[2] + 4.0], [0.0, 0.0, -40.0], |_| true).map_or(36.0, |h| 40.0 * h.at + flight::HALF[2] - 4.0);
    let throw = |pitch: f64, yaw: f64| {
        let thrower = c.throw.way.technique.thrower(feet, dip, pitch, yaw);
        flight::fly(&t.fresh, flight::Kind::Smoke, thrower.release(c.throw.way.strength), |_| true, |_, _| ())
    };
    let mut filler = smoke::Filler::default();
    let mut hides = |at| {
        let cloud = filler.fill(at, |p| smoke::solid(&t.smoke, p));
        cloud.blocks(killer, victim) && !cloud.holds(victim)
    };
    let own = throw(c.throw.pitch, c.throw.yaw);
    let (tries, mut good) = (24, 0);
    for i in 0..tries {
        // Spread evenly over the circle, from the middle out.
        let (far, way) = (0.25 * ((i as f64 + 0.5) / tries as f64).sqrt(), i as f64 * 2.399_963);
        let l = throw(c.throw.pitch + far * way.sin(), c.throw.yaw + far * way.cos() / c.throw.pitch.to_radians().cos());
        good += usize::from(dist(l.at, c.throw.landing.at) < 40.0 && hides(l.at));
    }
    let by = std::array::from_fn(|i| victim[i] - killer[i]);
    Ok(Checked {
        off: dist(own.at, c.throw.landing.at),
        hides: hides(own.at),
        // Seven ticks from letting go until it is out.
        in_time: tick + 7 + own.ticks as i32 + smoke::FROM <= o.tick,
        clear: t.sight.sweep(killer, by, |_| true).is_none(),
        tries,
        good,
    })
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let store = Store::open(args.first().context("which database?")?.as_ref())?;
    let me: u64 = args.get(1).context("whose matches?")?.parse()?;
    let all = args.get(2).is_some_and(|a| a == "all");
    let maps = &args[if all { 3 } else { 2 }..];
    let mut trees = None;
    let mut checked = Vec::new();
    let (mut matches, mut missed, mut covers) = (0, 0, 0);
    for (n, m) in store.player_matches(me, None)?.into_iter().filter(|m| maps.is_empty() || maps.contains(&m.map)).enumerate() {
        let players = if all { store.stored_match(m.match_id)?.map(|m| m.players.iter().map(|p| p.steamid).collect()).unwrap_or_default() } else { vec![me] };
        for (i, player) in players.into_iter().enumerate() {
            let start = std::time::Instant::now();
            let s = smokes::smokes_among(&store, me, player, m.match_id)?;
            matches += 1;
            missed += s.missed.len();
            covers += s.covers.len();
            println!("match {n} player {i} {}: {} missed, {} covers, {:.1?} {}", m.map, s.missed.len(), s.covers.len(), start.elapsed(), s.why_not.unwrap_or(""));
            for t in &s.missed {
                let (a, b) = (&t.throw, &t.target);
                println!("  MISS {}\n       {}", t.text(), t.about());
                if let Fix::Aim(m) = t.fix {
                    let (change, off) = (m.left.hypot(m.up), dist(m.landing.at, b.at));
                    println!("       change {change:.2}, lands {off:.1} from it, loose {:.0}, ticks {} against {}", m.loose, m.landing.ticks, b.ticks);
                }
                let fast = |t: &Thrown| t.speed[0].hypot(t.speed[1]);
                println!(
                    "       feet {:.0} apart, aims {:.1} {:.1} against {:.1} {:.1}, speed {:.0} against {:.0}; {:.0?} against {:.0?}; {}",
                    dist(a.feet, b.feet),
                    a.yaw,
                    a.pitch,
                    b.yaw,
                    b.pitch,
                    fast(a),
                    fast(b),
                    a.at,
                    b.at,
                    t.practice.as_deref().unwrap_or("")
                );
            }
            let throws = store.throws(m.match_id)?.unwrap_or_default();
            for c in &s.covers {
                checked.push(check(&m.map, &mut trees, c, throws.open.iter().find(|o| o.death == c.death).context("whose death?")?)?);
                println!(
                    "  COVER round {} {}\n        {}\n        loose {:.0}, along {:.2}, ticks {}, bounces {}; {}",
                    c.round,
                    c.text(),
                    c.about(),
                    c.throw.loose,
                    c.throw.along,
                    c.throw.landing.ticks,
                    c.throw.landing.bounces,
                    c.practice
                );
            }
        }
    }
    let share = |f: &dyn Fn(&Checked) -> bool| 100.0 * checked.iter().filter(|c| f(c)).count() as f64 / checked.len().max(1) as f64;
    println!(
        "of the covers: {:.1}% land within 5 units of the same place tick by tick with doors and windows, {:.1}% hide the player, {:.1}% are there in time; {:.1}% of deaths have a clear view on the map",
        share(&|c| c.off < 5.0),
        share(&|c| c.hides),
        share(&|c| c.in_time),
        share(&|c| c.clear)
    );
    let (tries, good) = checked.iter().fold((0, 0), |a, c| (a.0 + c.tries, a.1 + c.good));
    println!("with the aim up to a quarter of a degree off, {good} of {tries} land within 40 units and still hide the player");
    println!("{matches} players' matches, {missed} missed, {covers} covers");
    Ok(())
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}
