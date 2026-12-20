
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use cs2_analysis::ANALYSIS_VERSION;
use cs2_store::{Saved, Store};
use cs2_cli::{ai, compare, deaths, history, local, maps, models, report, review, skills, sync};

#[derive(Parser)]
#[command(name = "prem-track-btw", about = "CS2 demo analyzer", version)]
struct Cli {
    /// Match database. Defaults to ~/.local/share/prem-track-btw/matches.db.
    #[arg(long, global = true, env = "PREMTRACK_DB")]
    db: Option<PathBuf>,
    /// Folder with map meshes. Defaults to ~/.local/share/prem-track-btw/maps.
    #[arg(long, global = true, env = "PREMTRACK_MAPS")]
    maps: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Analyze one demo, print the scoreboard and a detailed player report,
    /// and save it to your match history.
    Analyze {
        /// Demo file. Defaults to the newest demo in your CS2 replays folder.
        demo: Option<PathBuf>,
        /// SteamID64 or part of a name. Defaults to the Steam account logged in on this machine.
        #[arg(short, long)]
        player: Option<String>,
        /// Print the full report as JSON instead.
        #[arg(long)]
        json: bool,
        /// Don't save the match to your history.
        #[arg(long)]
        no_save: bool,
    },
    /// Analyze and save every demo in the given files or folders. Demos already
    /// saved are skipped.
    Import {
        /// Demo files or folders. Defaults to your CS2 replays folder and the
        /// folder `prem-track-btw fetch` downloads to.
        paths: Vec<PathBuf>,
        /// Re-analyze demos that are already saved.
        #[arg(long)]
        force: bool,
    },
    /// List your saved matches, newest first.
    History {
        /// SteamID64 or part of a name. Defaults to the Steam account logged in on this machine.
        #[arg(short, long)]
        player: Option<String>,
        /// How many matches to show.
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: usize,
    },
    /// Compare your recent matches with the ones before, metric by metric.
    Trends {
        /// SteamID64 or part of a name. Defaults to the Steam account logged in on this machine.
        #[arg(short, long)]
        player: Option<String>,
        /// Size of the comparison window, in matches.
        #[arg(short, long, default_value_t = 10)]
        last: usize,
    },
    /// Download your new matchmaking demos from Valve and add them to your
    /// history. Settings live in ~/.config/prem-track-btw/fetch.toml (created on first run).
    Fetch {
        /// Download only; don't analyze and save the demos.
        #[arg(long)]
        no_import: bool,
        /// Instead of new share codes, get every match in CS2's "Your Matches"
        /// list (your last 8) whose demo Valve still keeps.
        #[arg(long, conflicts_with = "from")]
        recent: bool,
        /// Walk forward from this older share code (CSGO-…) to also get the
        /// matches after it that you don't have yet. Valve keeps demos for
        /// about a month.
        #[arg(long, value_name = "SHARE_CODE")]
        from: Option<String>,
    },
    /// Compare your recent matches with the other players in your matches,
    /// or with one player.
    Compare {
        /// SteamID64 or part of a name. Defaults to the Steam account logged in on this machine.
        #[arg(short, long)]
        player: Option<String>,
        /// How many of your recent matches to use.
        #[arg(short, long, default_value_t = 10)]
        last: usize,
        /// Compare with one player's stored matches instead (SteamID64 or part of a name).
        #[arg(long)]
        vs: Option<String>,
    },
    /// Percentiles for every skill against the other players in your
    /// matches, and the areas to work on first.
    Skills {
        /// SteamID64 or part of a name. Defaults to the Steam account logged in on this machine.
        #[arg(short, long)]
        player: Option<String>,
        /// How many of your recent matches to rank (and compare with the same number before).
        #[arg(short, long, default_value_t = 10)]
        last: usize,
    },
    /// How you died in one match: where, to whom, and the situation around
    /// each death (traded or not, who saw whom first, grenades left unused).
    Deaths {
        /// Which match: 1 is your newest, in the order `prem-track-btw history` lists them.
        #[arg(default_value_t = 1)]
        nth: usize,
        /// SteamID64 or part of a name. Defaults to the Steam account logged in on this machine.
        #[arg(short, long)]
        player: Option<String>,
        /// Print the match's rounds and all deaths as JSON instead.
        #[arg(long)]
        json: bool,
    },
    /// An AI coach's review of one match, written by a model on this computer.
    Review {
        /// Which match: 1 is your newest, in the order `prem-track-btw history` lists them.
        #[arg(default_value_t = 1)]
        nth: usize,
        /// SteamID64 or part of a name. Defaults to the Steam account logged in on this machine.
        #[arg(short, long)]
        player: Option<String>,
        /// How many earlier matches make up "your average".
        #[arg(short, long, default_value_t = 10)]
        last: usize,
        /// Who writes it: a model from `prem-track-btw model list`, or a .gguf file.
        /// Defaults to the one set with `prem-track-btw model default`, else the best
        /// installed model.
        #[arg(short, long, env = "PREMTRACK_MODEL")]
        model: Option<String>,
        /// Write a new review even if one is saved for this match and model.
        #[arg(long)]
        fresh: bool,
        /// Print the facts the model would be given, and stop.
        #[arg(long)]
        facts: bool,
        /// Print the review as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Models for `prem-track-btw review`: download, add, test, pick and remove them.
    Model {
        #[command(subcommand)]
        action: ModelAction,
    },
    /// Map data: collision meshes for crosshair placement and time-to-damage,
    /// radar images for the app's 2D replays.
    Maps {
        #[command(subcommand)]
        action: MapsAction,
    },
}

#[derive(Subcommand)]
enum ModelAction {
    /// Show the known models and which are installed.
    List,
    /// Download a model (several GB). An interrupted download continues
    /// where it stopped.
    Pull {
        /// Model name from `prem-track-btw model list`. Defaults to the one suggested
        /// for this computer's graphics card.
        name: Option<String>,
    },
    /// Use a model file of your own, wherever it is.
    Add {
        /// A chat model in GGUF format.
        path: PathBuf,
        /// Give it the full review, like the known models: only for models of
        /// about 12B parameters or more.
        #[arg(long)]
        full: bool,
    },
    /// Check that a model runs with this build's llama.cpp.
    Test {
        /// Model name from `prem-track-btw model list`, or a .gguf file. Defaults to the
        /// default model.
        model: Option<String>,
    },
    /// Show or set the model `prem-track-btw review` and the app use by default.
    Default {
        /// Model name from `prem-track-btw model list`, or a .gguf file.
        model: Option<String>,
        /// Go back to the best installed model.
        #[arg(long, conflicts_with = "model")]
        clear: bool,
    },
    /// Delete a downloaded model, or stop using a file added with `prem-track-btw model add`.
    Remove {
        /// Model name from `prem-track-btw model list`, or the path of an added file.
        name: String,
    },
}

#[derive(Subcommand)]
enum MapsAction {
    /// Download the latest meshes and radars from awpy's data releases on GitHub (~50 MB).
    Update {
        /// Download even if the installed release is current.
        #[arg(long)]
        force: bool,
    },
    /// Show which meshes are installed.
    Status,
}

fn main() -> Result<()> {
    // RUST_LOG=steam_vent=debug shows Steam and Game Coordinator traffic.
    if std::env::var_os("RUST_LOG").is_some() {
        tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .with_writer(std::io::stderr)
            .init();
    }
    let cli = Cli::parse();
    if let Err(e) = local::move_old_folders() {
        eprintln!("prem-track-btw: {e:#}");
    }
    let db_path = match cli.db {
        Some(p) => p,
        None => local::default_db_path()?,
    };
    let open_store = || Store::open(&db_path);
    let maps_dir = match cli.maps {
        Some(p) => p,
        None => maps::default_dir()?,
    };

    match cli.command {
        Command::Analyze { demo, player, json, no_save } => {
            let demo = match demo {
                Some(d) => d,
                None => local::newest_local_demo()?,
            };
            let report = cs2_analysis::analyze(&demo, Some(&maps_dir))?;
            if !report.line_of_sight {
                eprintln!(
                    "note: no map mesh for {}, so crosshair placement and time to damage are skipped; \
                     run `prem-track-btw maps update`",
                    report.map
                );
            }
            if !no_save {
                let mut store = open_store()?;
                let saved = sync::save(&mut store, &demo, &report)?;
                eprintln!("{} match history ({})", match saved {
                    Saved::Inserted(_) => "Saved to",
                    Saved::Replaced(_) => "Updated in",
                }, db_path.display());
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }
            let player = player.or_else(local::local_steamid);
            let focus = player.as_deref().and_then(|q| report.find_player(q));
            if let (Some(q), None) = (&player, focus) {
                eprintln!("note: no player matching {q:?} in this demo");
            }
            println!("{}\n", demo.display());
            report::print_scoreboard(&report, focus.map(|p| p.steamid));
            if let Some(p) = focus {
                report::print_player(p, report.line_of_sight);
            }
        }
        Command::Import { paths, force } => {
            let paths = if paths.is_empty() {
                let mut defaults = vec![local::replays_dir()?];
                let fetched = local::fetched_demos_dir()?;
                if fetched.is_dir() {
                    defaults.push(fetched);
                }
                defaults
            } else {
                paths
            };
            import(&mut open_store()?, &paths, &maps_dir, force)?;
        }
        Command::History { player, limit } => {
            let store = open_store()?;
            let steamid = resolve_player(&store, player)?;
            let matches = store.player_matches(steamid, Some(limit))?;
            let Some(latest) = matches.first() else {
                bail!("no saved matches for {steamid}; run `prem-track-btw import` first");
            };
            history::print_history(&latest.report.name, &matches);
        }
        Command::Trends { player, last } => {
            if last == 0 {
                bail!("--last must be at least 1");
            }
            let store = open_store()?;
            let steamid = resolve_player(&store, player)?;
            let matches = store.player_matches(steamid, None)?;
            let Some(latest) = matches.first() else {
                bail!("no saved matches for {steamid}; run `prem-track-btw import` first");
            };
            history::print_trends(&latest.report.name, &matches, last);
        }
        Command::Fetch { no_import, recent, from } => {
            let paths = local::fetch_paths()?;
            let me = local::local_steamid().and_then(|id| id.parse().ok());
            let ask = || Ok(rpassword::prompt_password("Steam password: ")?);
            let known = open_store()?.valve_match_ids()?;
            let outcome = if recent {
                cs2_fetch::run_recent(&paths, me, &known, ask)?
            } else {
                cs2_fetch::run(&paths, me, from.as_deref(), &known, ask)?
            };
            if !outcome.failed.is_empty() && !recent {
                println!(
                    "{} match(es) couldn't be fetched; they are retried next time (up to {} tries).",
                    outcome.failed.len(),
                    cs2_fetch::config::MAX_ATTEMPTS
                );
            }
            if !no_import && !outcome.downloaded.is_empty() {
                let mut store = open_store()?;
                import(&mut store, &outcome.downloaded, &maps_dir, false)?;
            }
        }
        Command::Compare { player, last, vs } => {
            if last == 0 {
                bail!("--last must be at least 1");
            }
            let store = open_store()?;
            let steamid = resolve_player(&store, player)?;
            let mine = store.player_matches(steamid, Some(last))?;
            let Some(latest) = mine.first() else {
                bail!("no saved matches for {steamid}; run `prem-track-btw fetch` or `prem-track-btw import` first");
            };
            let mode = match vs {
                Some(query) => compare::Mode::Player(resolve_player(&store, Some(query))?),
                None => compare::Mode::Lobbies,
            };
            let b = compare::baselines(&store, steamid, mode)?;
            history::print_compare(&latest.report.name, &mine, &b.title, &b.baseline, b.min_players);
        }
        Command::Skills { player, last } => {
            if last == 0 {
                bail!("--last must be at least 1");
            }
            let store = open_store()?;
            let steamid = resolve_player(&store, player)?;
            let report = skills::report(&store, steamid, last)?;
            history::print_skills(&report);
        }
        Command::Deaths { nth, player, json } => {
            let store = open_store()?;
            let steamid = resolve_player(&store, player)?;
            let m = deaths::load(&store, steamid, review::Which::Nth(nth))?;
            if json {
                println!("{}", serde_json::to_string_pretty(&m.timeline)?);
            } else {
                deaths::print(&m);
            }
        }
        Command::Review { nth, player, last, model, fresh, facts, json } => {
            let store = open_store()?;
            let steamid = resolve_player(&store, player)?;
            let engine = review::Engine::resolve(model.as_deref())?;
            let f = review::facts(&store, steamid, review::Which::Nth(nth), last, engine.depth)?;
            if facts {
                println!("{}", serde_json::to_string_pretty(&f.json)?);
                return Ok(());
            }
            write_review(&store, &f, &engine, fresh, json)?;
        }
        Command::Model { action } => {
            let dir = local::models_dir()?;
            let mut config = ai::Config::load()?;
            match action {
                ModelAction::List => list_models(&dir, &config),
                ModelAction::Pull { name } => {
                    let model = match name {
                        Some(name) => models::find(&name)?,
                        None => models::suggested(local::gpu().as_ref()),
                    };
                    pull_model(&dir, model)?
                }
                ModelAction::Add { path, full } => {
                    let path = std::path::absolute(&path)?;
                    if !path.is_file() {
                        bail!("{} isn't a file", path.display());
                    }
                    config.add_model(path.clone(), full);
                    config.save()?;
                    let depth = if full { "full" } else { "brief" };
                    println!("Added {} ({depth} reviews). `prem-track-btw model test {}` checks that it runs.", path.display(), path.display());
                }
                ModelAction::Test { model } => {
                    let engine = review::Engine::resolve(model.as_deref())?;
                    eprintln!("Loading {}…", engine.path.display());
                    let tested = models::test(&engine.path)?;
                    println!(
                        "{} works: {}. Trained for {} tokens of context.",
                        engine.title(),
                        tested.summary(),
                        tested.trained_context,
                    );
                }
                ModelAction::Default { model: Some(model), .. } => {
                    let engine = review::Engine::resolve_with(&config, &dir, Some(&model))?;
                    if !engine.path.is_file() {
                        bail!("no model file at {}", engine.path.display());
                    }
                    config.default_model = Some(engine.id());
                    config.save()?;
                    println!("Reviews are now written by {} unless you pick another.", engine.title());
                }
                ModelAction::Default { model: None, clear } => {
                    if clear {
                        config.default_model = None;
                        config.save()?;
                    }
                    match review::Engine::resolve_with(&config, &dir, None) {
                        Ok(engine) => println!("{} ({})", engine.title(), engine.path.display()),
                        Err(e) => println!("{e:#}"),
                    }
                }
                ModelAction::Remove { name } => match models::find(&name) {
                    Ok(model) => {
                        let freed = models::remove(&dir, model)?;
                        if config.forget_default(model.name) {
                            config.save()?;
                        }
                        match freed {
                            0 => println!("{} isn't installed.", model.title),
                            freed => println!("Removed {} ({:.1} GB freed).", model.title, freed as f64 / 1e9),
                        }
                    }
                    Err(unknown) => {
                        let path = std::path::absolute(&name)?;
                        if config.custom(&path).is_none() {
                            return Err(unknown);
                        }
                        config.remove_model(&path);
                        config.save()?;
                        println!("No longer using {}; the file itself is still there.", path.display());
                    }
                },
            }
        }
        Command::Maps { action: MapsAction::Update { force } } => maps::update(&maps_dir, force)?,
        Command::Maps { action: MapsAction::Status } => {
            let mut names: Vec<String> = std::fs::read_dir(&maps_dir)
                .map(|d| {
                    d.filter_map(|e| e.ok())
                        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".mesh").map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            names.sort();
            match maps::installed_release(&maps_dir) {
                Some(release) => println!(
                    "{} map meshes from awpy-data release {release} in {}:\n  {}",
                    names.len(),
                    maps_dir.display(),
                    names.join(", ")
                ),
                None => println!("No map meshes installed. Run `prem-track-btw maps update`."),
            }
        }
    }
    Ok(())
}

/// Print the review of a match: the saved one if this engine already wrote
/// one, else a new one, which is then saved.
fn write_review(store: &Store, facts: &review::Facts, engine: &review::Engine, fresh: bool, json: bool) -> Result<()> {
    use std::io::{IsTerminal, Write};

    if !fresh && let Some(saved) = review::saved(store, facts, engine)? {
        print_review(facts, &saved, json)?;
        eprintln!("\nWritten {} by {}; `--fresh` writes a new one", history::date(saved.created_at), engine.title());
        return Ok(());
    }

    let progress = std::io::stderr().is_terminal();
    if progress {
        eprint!("Loading the model…");
    }
    let started = std::time::Instant::now();
    let mut pieces = 0;
    let written = review::write(store, facts, engine, |_| {
        pieces += 1;
        if progress {
            eprint!("\r\x1b[KWriting the review… {pieces} tokens");
            let _ = std::io::stderr().flush();
        }
    });
    if progress {
        eprint!("\r\x1b[K");
    }
    let written = written?;
    print_review(facts, &written, json)?;
    eprintln!("\nWritten by {} in {:.0} s", engine.title(), started.elapsed().as_secs_f32());
    Ok(())
}

fn print_review(facts: &review::Facts, written: &review::Written, json: bool) -> Result<()> {
    let review = &written.review;
    if json {
        println!("{}", serde_json::to_string_pretty(review)?);
        return Ok(());
    }
    let p = &facts.played;
    println!(
        "{} · {} · {} · {}-{}\n",
        facts.player,
        history::date(p.played_at),
        p.map,
        p.report.rounds_won,
        p.report.rounds_lost
    );
    println!("{}\n", review.summary);
    println!("Work on");
    for (i, f) in review.focus.iter().enumerate() {
        let rounds = match f.rounds.as_slice() {
            [] => String::new(),
            [one] => format!(", round {one}"),
            many => format!(", rounds {}", many.iter().map(i32::to_string).collect::<Vec<_>>().join(", ")),
        };
        println!("  {}. {} ({}{rounds})", i + 1, f.title, f.area);
        println!("     {}", f.evidence);
        println!("     → {}", f.advice);
    }
    if !review.strengths.is_empty() {
        println!("\nWent well");
        for s in &review.strengths {
            println!("  + {s}");
        }
    }
    if !review.rewatch.is_empty() {
        println!("\nRewatch");
        for r in &review.rewatch {
            println!("  Round {} at {}: {}", r.round, r.time, r.why);
        }
    }
    if !review.plan.is_empty() {
        println!("\nNext match");
        for (i, step) in review.plan.iter().enumerate() {
            println!("  {}. {step}", i + 1);
        }
    }
    if !written.unsupported.is_empty() {
        println!(
            "\nnote: the review has numbers that aren't in the match facts, so check them: {}",
            written.unsupported.join(", ")
        );
    }
    Ok(())
}

fn list_models(dir: &Path, config: &ai::Config) {
    let default = review::Engine::resolve_with(config, dir, None).ok().map(|e| e.path);
    let gpu = local::gpu();
    let suggested = models::suggested(gpu.as_ref());
    match &gpu {
        Some(gpu) => println!("Graphics card: {} ({:.0} GB)", gpu.name, gpu.gigabytes()),
        None => println!("Graphics card: not found"),
    }
    println!("Models for `prem-track-btw review`, in {}\n", dir.display());
    for m in models::MODELS {
        let mut state = vec![if m.installed(dir) { "installed" } else { "not installed" }];
        if default.as_deref() == Some(&m.path(dir)) {
            state.push("default");
        }
        if m.name == suggested.name {
            state.push("suggested for this computer");
        }
        println!("  {:<13} {:<22} {:>4.1} GB  {}", m.name, m.title, m.size as f64 / 1e9, state.join(", "));
        println!("  {:<13} {}", "", m.note);
    }
    let own = models::own(dir, config);
    if !own.is_empty() {
        println!("\nYour own model files:");
    }
    for path in own {
        let mut state = vec![match config.custom(&path) {
            Some(m) if m.full => "full reviews",
            _ => "brief reviews",
        }];
        if !path.is_file() {
            state.push("missing");
        }
        if default.as_deref() == Some(&path) {
            state.push("default");
        }
        println!("  {}  ({})", path.display(), state.join(", "));
    }
    if default.is_none() {
        println!("\nNone installed yet. Run `prem-track-btw model pull` to get {}.", suggested.title);
    }
}

fn pull_model(dir: &Path, model: &models::Model) -> Result<()> {
    use std::io::{IsTerminal, Write};

    if model.installed(dir) {
        println!("{} is already installed.", model.title);
        return Ok(());
    }
    println!("Downloading {} ({:.1} GB) into {}", model.title, model.size as f64 / 1e9, dir.display());
    let show = std::io::stderr().is_terminal();
    let mut last = std::time::Instant::now();
    let path = models::pull(dir, model, &std::sync::atomic::AtomicBool::new(false), |progress| {
        // Redrawing for every megabyte would flicker.
        if !show || last.elapsed().as_millis() < 200 {
            return;
        }
        last = std::time::Instant::now();
        let (what, done) = match progress {
            models::Progress::Downloading(n) => ("Downloading", n),
            models::Progress::Checking(n) => ("Checking", n),
        };
        eprint!(
            "\r\x1b[K{what}… {:.1} of {:.1} GB ({:.0}%)",
            done as f64 / 1e9,
            model.size as f64 / 1e9,
            100.0 * done as f64 / model.size as f64
        );
        let _ = std::io::stderr().flush();
    });
    if show {
        eprint!("\r\x1b[K");
    }
    println!("Installed {}", path?.display());
    Ok(())
}

fn import(store: &mut Store, paths: &[PathBuf], maps_dir: &Path, force: bool) -> Result<()> {
    let demos = local::find_demos(paths)?;
    let me = local::local_steamid().and_then(|id| id.parse::<u64>().ok());
    let (mut added, mut skipped, mut failed) = (0, 0, 0);
    println!("Found {} demos", demos.len());
    for demo in &demos {
        let name = demo.file_name().unwrap_or_default().to_string_lossy();
        let hash = cs2_store::demo_hash(demo)?;
        if !force && store.analysis_version(&hash)? == Some(ANALYSIS_VERSION) {
            skipped += 1;
            continue;
        }
        let report = match cs2_analysis::analyze(demo, Some(maps_dir)) {
            Ok(r) => r,
            Err(e) => {
                failed += 1;
                println!("  ✗ {name}: {e:#}");
                continue;
            }
        };
        store.save(&hash, &demo.canonicalize()?, &report)?;
        added += 1;
        let mine = me
            .and_then(|id| report.players.iter().find(|p| p.steamid == id))
            .map(|p| {
                format!(
                    "  {}-{}  {}-{}-{}  ADR {:.0}",
                    p.rounds_won, p.rounds_lost, p.stats.kills, p.stats.deaths, p.stats.assists, p.stats.adr
                )
            })
            .unwrap_or_default();
        println!("  + {}  {:<12}{mine}", history::date(report.played_at), report.map);
    }
    let history = match me {
        Some(id) => format!("{} of your matches in history", store.player_match_count(id)?),
        None => format!("{} matches saved", store.match_count()?),
    };
    println!("Imported {added}, skipped {skipped} already saved, {failed} failed · {history}");
    if let Some(dir) = local::leftover_faceit_demos() {
        println!("FACEIT demos are no longer used: you can delete {}", dir.display());
    }
    Ok(())
}

/// The SteamID64 to report on: `--player` as an ID or a name from saved
/// matches, else the Steam account logged in on this machine.
fn resolve_player(store: &Store, query: Option<String>) -> Result<u64> {
    let Some(query) = query.or_else(local::local_steamid) else {
        bail!("couldn't tell which Steam account is yours; pass --player <SteamID64 or name>");
    };
    if let Ok(id) = query.parse::<u64>() {
        return Ok(id);
    }
    store
        .find_player(&query)?
        .map(|(id, _)| id)
        .with_context(|| format!("no saved player matching {query:?}"))
}
