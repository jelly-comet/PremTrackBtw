//! Making the film of a match. The trainer's program does it, as the graphics
//! card's drawing is there: the app starts it, reads how far it is and stops it.

use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context as _, Result, bail};
use cs2_cli::local;
use cs2_view::format::map_name;
use futures::StreamExt as _;
use gpui_kit::{Context, SharedString};

use crate::state::{Event, Failed, State, background};
use crate::sync::maps_dir;
use crate::training::trainer;

/// What the program puts before why there is no film.
const FAILED: &str = "prem-track-trainer film: ";

/// What a film is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    Mistakes,
    Good,
    Both,
}

impl Show {
    pub const ALL: [Show; 3] = [Show::Mistakes, Show::Good, Show::Both];

    /// What the program calls it.
    fn name(self) -> &'static str {
        match self {
            Show::Mistakes => "mistakes",
            Show::Good => "good",
            Show::Both => "both",
        }
    }

    /// What was picked last, for whichever match.
    pub fn last() -> Show {
        kept().map(|file| Show::kept_in(&file)).unwrap_or_default()
    }

    fn kept_in(file: &Path) -> Show {
        let kept = std::fs::read(file).ok().and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok());
        let name = kept.as_ref().and_then(|kept| kept["show"].as_str());
        Show::ALL.into_iter().find(|show| Some(show.name()) == name).unwrap_or_default()
    }

    /// Have the next film start from this. It's picked anew if that fails.
    pub fn keep(self) {
        if let Ok(file) = kept() {
            let _ = self.keep_in(&file);
        }
    }

    fn keep_in(self, file: &Path) -> std::io::Result<()> {
        file.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        std::fs::write(file, serde_json::json!({ "show": self.name() }).to_string())
    }
}

/// Where the last choice is kept.
fn kept() -> Result<PathBuf> {
    Ok(local::config_dir()?.join("film.json"))
}

/// A film to make.
#[derive(Clone, Debug)]
pub struct Order {
    pub demo: PathBuf,
    /// As the game names it: `de_mirage`.
    pub map: String,
    pub steamid: u64,
    pub show: Show,
    /// 9:16 instead of 16:9.
    pub tall: bool,
    /// Its file, which tells it from every other film.
    pub out: PathBuf,
}

/// The film being made.
pub struct Making {
    pub out: PathBuf,
    /// What is being done, and how much of the whole is, 0 to 1.
    pub step: SharedString,
    pub share: f32,
    pub cancelled: bool,
    program: Arc<Mutex<Child>>,
}

/// One film at a time: it takes the whole computer.
#[derive(Default)]
pub struct Films {
    pub making: Option<Making>,
    /// The film that couldn't be made last, and why.
    pub failed: Option<(PathBuf, SharedString)>,
}

impl Films {
    /// Ends the work at once, as the app closes.
    pub fn stop(&self) {
        if let Some(making) = &self.making {
            let _ = end(&making.program);
            clean_up(&making.out);
        }
    }
}

impl State {
    /// Make a film, unless one is being made.
    pub fn make_film(&mut self, order: Order, cx: &mut Context<Self>) {
        if self.films.making.is_some() {
            return;
        }
        self.films.failed = None;
        cx.notify();
        let started = local::data_dir().map(|dir| dir.join("film.log")).and_then(|log| Ok((start(&trainer()?, &log, &order)?, log)));
        let (mut child, log) = match started {
            Ok(started) => started,
            Err(why) => return self.films.failed = Some((order.out, Failed::from(why).0)),
        };
        let printed = child.stdout.take();
        let program = Arc::new(Mutex::new(child));
        let out = order.out;
        self.films.making = Some(Making { out: out.clone(), step: "Starting".into(), share: 0.0, cancelled: false, program: program.clone() });

        let (at, mut steps) = futures::channel::mpsc::unbounded();
        let made = background(cx, move || {
            for line in printed.into_iter().flat_map(|printed| BufReader::new(printed).lines().map_while(Result::ok)) {
                if let Some(step) = step(&line) {
                    let _ = at.unbounded_send(step);
                }
            }
            ended(&program, &log).inspect_err(|_| clean_up(&out))
        });
        cx.spawn(async move |state, cx| {
            // Ends when the program does, and the reader lets go of the sender.
            while let Some((share, step)) = steps.next().await {
                let _ = state.update(cx, |state, cx| {
                    if let Some(making) = &mut state.films.making {
                        (making.share, making.step) = (share, step);
                    }
                    cx.notify();
                });
            }
            let made = made.await;
            let _ = state.update(cx, |state, cx| {
                let Some(making) = state.films.making.take() else { return };
                match made {
                    Ok(_) => cx.emit(Event::Toast("Your film is ready".into())),
                    Err(_) if making.cancelled => {}
                    Err(Failed(why)) => {
                        cx.emit(Event::Toast(format!("Couldn't make the film: {why}").into()));
                        state.films.failed = Some((making.out, why));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn cancel_film(&mut self, cx: &mut Context<Self>) {
        if let Some(making) = &mut self.films.making {
            making.cancelled = true;
            // It has ended already if this fails, which shows by itself.
            let _ = making.program.lock().unwrap_or_else(PoisonError::into_inner).kill();
            cx.notify();
        }
    }
}

/// Delete what the program left half done: a film, or a download. Until they are
/// whole, all of them end in `.part`, or `.part` and a number.
fn clean_up(out: &Path) {
    let _ = std::fs::remove_file(unfinished(out));
    let Ok(film) = local::film_dir() else { return };
    for dir in [voice_dir(&film), film] {
        let files = std::fs::read_dir(dir).into_iter().flatten().filter_map(|file| Some(file.ok()?.path()));
        files.filter(|file| file.extension().is_some_and(|e| e.to_string_lossy().starts_with("part"))).for_each(|file| drop(std::fs::remove_file(file)));
    }
}

fn unfinished(out: &Path) -> PathBuf {
    out.with_extension("part")
}

/// Where the coach's voice is, in [`local::film_dir`].
pub fn voice_dir(film: &Path) -> PathBuf {
    film.join("voice")
}

fn end(program: &Mutex<Child>) -> std::io::Result<()> {
    let mut program = program.lock().unwrap_or_else(PoisonError::into_inner);
    program.kill()?;
    program.wait().map(drop)
}

/// Start the program; what goes wrong in it goes to `log`.
fn start(program: &Path, log: &Path, order: &Order) -> Result<Child> {
    if !program.is_file() {
        bail!("The trainer's program makes the films, and it isn't installed: there is no {}. Install PremTrackBtw again", program.display());
    }
    if !order.demo.is_file() {
        bail!("The match's demo is gone, and the film is made from it: there is no {}", order.demo.display());
    }
    let (maps, film) = (maps_dir()?, local::film_dir()?);
    if !maps.join(format!("{}.mesh", order.map)).is_file() {
        bail!("There is no 3D model of {} on this computer. Press Sync to download it; new maps can take a while to get one", map_name(&order.map));
    }
    for dir in order.out.parent().into_iter().chain(log.parent()) {
        std::fs::create_dir_all(dir).with_context(|| format!("Couldn't create {}", dir.display()))?;
    }
    let printed = File::create(log).with_context(|| format!("creating {}", log.display()))?;
    let mut command = quietly(program);
    command.arg("film").arg(&order.demo).arg(order.steamid.to_string());
    command.arg("--maps").arg(maps).arg("--voice").arg(voice_dir(&film)).arg("--cache").arg(film).arg("--out").arg(&order.out);
    command.arg("--show").arg(order.show.name());
    if order.tall {
        command.arg("--tall");
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(printed)
        .spawn()
        .with_context(|| format!("starting {}", program.display()))
}

/// `program`, letting everything else on the computer go first: it is at work
/// for minutes on every core.
#[cfg(unix)]
fn quietly(program: &Path) -> Command {
    let mut command = Command::new("nice");
    command.arg("-n10").arg(program);
    command
}

#[cfg(windows)]
fn quietly(program: &Path) -> Command {
    use std::os::windows::process::CommandExt as _;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
    let mut command = Command::new(program);
    command.creation_flags(BELOW_NORMAL_PRIORITY_CLASS);
    command
}

/// The share and the step in a line of the program: `0.42 Filming`.
fn step(line: &str) -> Option<(f32, SharedString)> {
    let (share, step) = line.split_once(' ')?;
    Some((share.parse().ok()?, step.to_owned().into()))
}

/// Wait for the program, and say why if it made no film.
fn ended(program: &Mutex<Child>, log: &Path) -> Result<()> {
    let status = program.lock().unwrap_or_else(PoisonError::into_inner).wait()?;
    if status.success() {
        return Ok(());
    }
    let printed = std::fs::read(log).unwrap_or_default();
    let printed = String::from_utf8_lossy(&printed);
    match printed.lines().rev().find_map(|line| line.strip_prefix(FAILED)) {
        Some(why) => bail!(crate::pages::capitalize(why)),
        None => bail!("The program that makes it stopped by itself; why is in {}", log.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn a_line_says_how_far_it_is() {
        assert_eq!(step("0.42 Filming"), Some((0.42, "Filming".into())));
        assert_eq!(step("0.13 Downloading the coach's voice, 3 of 65 MB").unwrap().1, "Downloading the coach's voice, 3 of 65 MB");
        assert_eq!(step("something else"), None);
        assert_eq!(step(""), None);
    }

    #[test]
    fn the_last_choice_is_kept() {
        let file = std::env::temp_dir().join(format!("prem-track-show-{}/film.json", std::process::id()));
        assert_eq!(Show::kept_in(&file), Show::Mistakes);
        for show in Show::ALL {
            show.keep_in(&file).unwrap();
            assert_eq!(Show::kept_in(&file), show);
        }
        std::fs::write(&file, "what?").unwrap();
        assert_eq!(Show::kept_in(&file), Show::Mistakes);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[cfg(unix)]
    mod programs {
        use std::os::unix::fs::PermissionsExt as _;

        use super::*;

        fn order(dir: &Path) -> Order {
            Order { demo: dir.join("a.dem"), map: "de_nowhere".into(), steamid: 1, show: Show::Good, tall: false, out: dir.join("films/a.webm") }
        }

        fn folder(name: &str) -> PathBuf {
            let dir = std::env::temp_dir().join(format!("prem-track-films-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        /// What `script` leads to as the film's program.
        fn run(dir: &Path, script: &str) -> Result<()> {
            let (program, log) = (dir.join("program"), dir.join("log"));
            std::fs::write(&program, format!("#!/bin/sh\n{script}\n"))?;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
            let child = quietly(&program).stderr(File::create(&log)?).spawn()?;
            ended(&Mutex::new(child), &log)
        }

        #[test]
        fn a_film_that_fails_says_why() {
            let dir = folder("fails");
            let why = |script| run(&dir, script).unwrap_err().to_string();
            assert_eq!(why("echo details >&2; echo 'prem-track-trainer film: the disk is full' >&2; exit 1"), "The disk is full");
            assert!(why("echo broken >&2; exit 1").contains("log"));
            assert!(run(&dir, "exit 0").is_ok());
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[test]
        fn what_is_missing_is_said_before_it_starts() {
            let dir = folder("missing");
            let (program, order) = (dir.join("program"), order(&dir));
            let why = || start(&program, &dir.join("log"), &order).unwrap_err().to_string();
            assert!(why().contains("isn't installed"));
            std::fs::write(&program, "").unwrap();
            assert!(why().starts_with("The match's demo is gone"));
            std::fs::write(&order.demo, "").unwrap();
            assert!(why().starts_with("There is no 3D model of Nowhere"));
            std::fs::remove_dir_all(dir).unwrap();
        }

        #[test]
        fn a_stopped_film_leaves_nothing_behind() {
            let dir = folder("stopped");
            let out = dir.join("a.webm");
            std::fs::write(unfinished(&out), "half").unwrap();
            let child = Command::new("sleep").arg("60").spawn().unwrap();
            let program = Arc::new(Mutex::new(child));
            let making = Making { out: out.clone(), step: "Filming".into(), share: 0.5, cancelled: false, program: program.clone() };
            Films { making: Some(making), failed: None }.stop();
            assert!(program.lock().unwrap().try_wait().unwrap().is_some());
            assert!(!unfinished(&out).exists());
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}
