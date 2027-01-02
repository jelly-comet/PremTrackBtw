//! Makes the film of one player's match:
//! `film DEMO [STEAMID] [--out film.webm]`, with `film.json` for the checkers beside it.
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;
use cs2_film::make::{Options, make, prepare};
use cs2_film::pick::Show;
use cs2_film::plan::Shape;

#[derive(Parser)]
struct Args {
    demo: PathBuf,
    /// Without one, the player with the most kills.
    steamid: Option<u64>,
    #[arg(long, default_value = "film.webm")]
    out: PathBuf,
    /// Holds maps, the voice and what is downloaded once. Default: ~/film.
    #[arg(long)]
    data: Option<PathBuf>,
    /// What it is about: both, mistakes or good.
    #[arg(long, default_value = "both")]
    show: String,
    /// 9:16, for a phone.
    #[arg(long)]
    tall: bool,
    /// Half the detail in a quarter of the time.
    #[arg(long)]
    draft: bool,
    /// Decides everything and writes `film.json`, without drawing.
    #[arg(long)]
    plan: bool,
    /// Only draws the pictures at these seconds, as `OUT-SECOND.ppm`.
    #[arg(long, value_delimiter = ',')]
    stills: Vec<f32>,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let data = args.data.or_else(|| Some(std::env::home_dir()?.join("film"))).context("no home folder: give --data")?;
    let hero = match args.steamid {
        Some(id) => id,
        None => most_kills(&args.demo)?,
    };
    let last = std::sync::Mutex::new(String::new());
    let options = Options {
        maps_dir: data.join("maps"),
        voice_dir: data.join("voice"),
        cache_dir: data.join("light"),
        out: args.out.clone(),
        shape: if args.tall { Shape::Tall } else { Shape::Wide },
        show: Show::named(&args.show).context("--show takes both, mistakes or good")?,
        drawer: None,
        draft: args.draft,
        progress: Box::new(move |what, share| {
            let now = format!("{:3.0}%  {what}", (share * 20.0).floor() * 5.0);
            let mut last = last.lock().expect("no one panics here");
            if *last != now {
                eprintln!("{now}");
                *last = now;
            }
        }),
    };
    let start = std::time::Instant::now();
    if !args.stills.is_empty() {
        let made = prepare(&args.demo, hero, &options)?;
        let (overlay, mut painter) = (made.overlay(), made.painter(&options)?);
        println!("{:.1} s of film, ready after {:.1} s", made.plan.seconds, start.elapsed().as_secs_f32());
        for line in &made.plan.lines {
            println!("{:5.1}-{:4.1} {}", line.start, line.end, line.text);
        }
        for second in args.stills {
            let start = std::time::Instant::now();
            let picture = made.picture(&mut painter, &overlay, (second * 30.0) as usize)?;
            println!("{second} s: drawn in {:.0} ms", start.elapsed().as_secs_f32() * 1000.0);
            let rgb: Vec<u8> = picture.pixels.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
            let head = format!("P6 {} {} 255\n", picture.width, picture.height);
            std::fs::write(args.out.with_extension(format!("{second:05.2}.ppm")), [head.as_bytes(), &rgb].concat())?;
        }
        return Ok(());
    }
    if args.plan {
        let made = prepare(&args.demo, hero, &options)?;
        std::fs::write(args.out.with_extension("json"), serde_json::to_string(&made.record()?)?)?;
        return Ok(());
    }
    let made = make(&args.demo, hero, &options)?;
    for (what, seconds) in &made.timings {
        println!("{seconds:7.2} s  {what}");
    }
    println!("{:7.2} s  for {:.1} s of film: {}", start.elapsed().as_secs_f32(), made.plan.seconds, args.out.display());
    std::fs::write(args.out.with_extension("json"), serde_json::to_string(&made.record()?)?)?;
    Ok(())
}

fn most_kills(demo: &std::path::Path) -> Result<u64> {
    let demo = cs2_analysis::replay::Demo::open(demo)?;
    let mut kills = std::collections::BTreeMap::new();
    for killer in demo.events().kills.iter().filter_map(|k| k.attacker_steamid) {
        *kills.entry(killer).or_insert(0) += 1;
    }
    kills.into_iter().max_by_key(|k| k.1).map(|k| k.0).context("a match without kills")
}
