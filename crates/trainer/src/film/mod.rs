//! `prem-track-trainer film`: makes the match film of one player, drawn on the
//! graphics card. It is part of this program because the card's drawing is.
//!
//!     prem-track-trainer film DEMO STEAMID --maps DIR --voice DIR --cache DIR --out FILM.webm [--show mistakes|good|both] [--tall] [--draft] [--processor]
//!
//! It prints lines a parent can read: `0.42 Filming`, the share that is done
//! and what is being done; the last is `1.00 Done`. When nobody reads them any
//! more it ends, so that it never outlives the app. What goes wrong goes to the
//! error output, its last line for the player, and then it ends with 1.

mod card;
mod drawer;

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use cs2_film::make::{Options, make, plain, prepare};
use cs2_film::pick::Show;
use cs2_film::plan::{FPS, Picture, Shape};

/// Before why there is no film; the app looks for it.
const FAILED: &str = "prem-track-trainer film: ";

/// What the command line asks for.
#[derive(Debug, Default, PartialEq)]
struct Request {
    demo: PathBuf,
    hero: u64,
    maps: PathBuf,
    voice: PathBuf,
    cache: PathBuf,
    out: PathBuf,
    show: Show,
    tall: bool,
    draft: bool,
    /// Leaves the card alone.
    processor: bool,
    /// `--software` takes a card that is only imitated by the processor, and
    /// `--lose 20` loses the card after 20 pictures: for tests.
    trial: drawer::Trial,
    /// Draws only the pictures at these seconds, as `OUT-SECOND.ppm`.
    stills: Vec<f32>,
}

impl Request {
    fn read(arguments: impl IntoIterator<Item = OsString>) -> Result<Request> {
        let mut request = Request::default();
        let mut plain = Vec::new();
        let mut rest = arguments.into_iter();
        while let Some(argument) = rest.next() {
            let name = argument.to_str().filter(|a| a.starts_with("--")).map(str::to_owned);
            let Some(name) = name else {
                plain.push(argument);
                continue;
            };
            let mut value = || rest.next().with_context(|| format!("{name} needs a value"));
            match name.as_str() {
                "--maps" => request.maps = value()?.into(),
                "--voice" => request.voice = value()?.into(),
                "--cache" => request.cache = value()?.into(),
                "--out" => request.out = value()?.into(),
                "--show" => request.show = value()?.to_str().and_then(Show::named).context("--show takes mistakes, good or both")?,
                "--tall" => request.tall = true,
                "--draft" => request.draft = true,
                "--processor" => request.processor = true,
                "--software" => request.trial.software = true,
                "--lose" => request.trial.lose = Some(value()?.to_str().and_then(|n| n.parse().ok()).context("--lose needs a number of pictures")?),
                "--stills" => {
                    let seconds = value()?;
                    let seconds = seconds.to_str().context("--stills needs seconds")?.split(',').map(str::parse);
                    request.stills = seconds.collect::<Result<_, _>>().context("--stills needs seconds, as 3,10.5")?;
                }
                _ => bail!("there is no {name}"),
            }
        }
        let [demo, hero] = <[OsString; 2]>::try_from(plain).ok().context("it takes a demo and a Steam ID")?;
        request.demo = demo.into();
        request.hero = hero.to_str().and_then(|h| h.parse().ok()).context("the Steam ID is a number")?;
        for (name, path) in [("--maps", &request.maps), ("--voice", &request.voice), ("--cache", &request.cache), ("--out", &request.out)] {
            if path.as_os_str().is_empty() {
                bail!("{name} is missing");
            }
        }
        Ok(request)
    }
}

/// Makes the film; gives the number the program ends with.
pub fn run(arguments: impl IntoIterator<Item = OsString>) -> u8 {
    match Request::read(arguments).and_then(film) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("{why:?}");
            eprintln!("{FAILED}{}", plain(&why));
            1
        }
    }
}

fn film(request: Request) -> Result<()> {
    let last = Mutex::new(String::new());
    let trial = request.trial;
    let options = Options {
        maps_dir: request.maps,
        voice_dir: request.voice,
        cache_dir: request.cache,
        out: request.out,
        shape: if request.tall { Shape::Tall } else { Shape::Wide },
        show: request.show,
        drawer: (!request.processor).then(|| Box::new(move |world: &_, map: &str, size, cache: &_| drawer::new(world, map, size, cache, trial)) as _),
        draft: request.draft,
        progress: Box::new(move |what, share| {
            let line = format!("{share:.2} {what}");
            let mut last = last.lock().expect("no one panics here");
            if *last != line {
                use std::io::Write as _;
                if writeln!(std::io::stdout(), "{line}").is_err() {
                    std::process::exit(1);
                }
                *last = line;
            }
        }),
    };
    if request.stills.is_empty() {
        let made = make(&request.demo, request.hero, &options)?;
        for (what, seconds) in &made.timings {
            eprintln!("{seconds:7.2} s  {what}");
        }
        return Ok(());
    }
    let made = prepare(&request.demo, request.hero, &options)?;
    let (overlay, mut painter) = (made.overlay(), made.painter(&options)?);
    for second in request.stills {
        let start = std::time::Instant::now();
        let picture = made.picture(&mut painter, &overlay, (second * FPS as f32) as usize)?;
        eprintln!("{second} s: drawn in {:.0} ms", start.elapsed().as_secs_f32() * 1000.0);
        save(&options.out.with_extension(format!("{second:05.2}.ppm")), &picture)?;
    }
    Ok(())
}

fn save(path: &std::path::Path, picture: &Picture) -> Result<()> {
    let mut data = format!("P6 {} {} 255\n", picture.width, picture.height).into_bytes();
    data.extend(picture.pixels.iter().flat_map(|p| [p[0], p[1], p[2]]));
    std::fs::write(path, data).with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Request> {
        Request::read(line.split(' ').map(OsString::from))
    }

    #[test]
    fn a_film_is_asked_for_with_paths_and_switches() {
        let request = read("a.dem 76561 --maps m --voice v --cache c --out f.webm --show good --tall --stills 3,10.5").unwrap();
        assert_eq!((request.demo, request.hero, request.out), ("a.dem".into(), 76561, "f.webm".into()));
        assert!(request.tall && !request.draft);
        assert_eq!((request.stills, request.show), (vec![3.0, 10.5], Show::Good));
    }

    #[test]
    fn what_is_missing_or_unknown_is_said() {
        for (line, why) in [("a.dem 1 --maps m", "--voice is missing"), ("a.dem", "a Steam ID"), ("a.dem 1 --fast", "no --fast"), ("a.dem 1 --out", "needs a value"), ("a.dem 1 --show all", "--show takes")] {
            assert!(read(line).unwrap_err().to_string().contains(why), "{line}");
        }
    }
}
