//! `cs2a faceit`: import FACEIT demos with every player's skill level, and
//! list match rooms to download demos from.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cs2_analysis::ANALYSIS_VERSION;
use cs2_fetch::faceit::{Faceit, match_id_from_file_name};
use cs2_fetch::unpack;
use cs2_store::{MatchMeta, Store};

use crate::{history, local};

/// Where levels and Elo collected outside the API (e.g. from match rooms in a
/// browser) are kept; see [`cs2_fetch::faceit::load_manifest`].
pub fn manifest_path() -> Result<PathBuf> {
    Ok(local::faceit_demos_dir()?.join("matches.json"))
}

fn client() -> Result<Faceit> {
    let config = local::fetch_paths()?.config;
    match cs2_fetch::config::faceit_api_key(&config)? {
        Some(key) => Ok(Faceit::new(key)),
        None => bail!(
            "no FACEIT API key. Create a server-side key at https://developers.faceit.com \
             (App Studio → API Keys) and add `faceit_api_key = \"…\"` to {}",
            config.display()
        ),
    }
}

/// FACEIT demos among `paths` (folders searched one level deep), with their match IDs.
fn find_faceit_demos(paths: &[PathBuf]) -> Result<Vec<(PathBuf, String)>> {
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            for entry in std::fs::read_dir(path).with_context(|| format!("reading {}", path.display()))? {
                files.push(entry?.path());
            }
        } else if path.exists() {
            files.push(path.clone());
        } else {
            bail!("{} does not exist", path.display());
        }
    }
    files.sort();
    let mut demos = Vec::new();
    for file in files.into_iter().filter(|f| f.is_file() && unpack::is_demo(f)) {
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match match_id_from_file_name(&name) {
            Some(id) => demos.push((file, id)),
            None if !paths.iter().any(|p| p.is_dir()) => {
                eprintln!("  skipping {name}: its name has no FACEIT match ID (1-xxxxxxxx-…)");
            }
            None => {} // Other demos in a scanned folder aren't FACEIT's.
        }
    }
    Ok(demos)
}

pub fn import(store: &mut Store, paths: &[PathBuf], maps_dir: &Path, force: bool) -> Result<()> {
    let paths = if paths.is_empty() {
        vec![dirs::download_dir().context("no Downloads folder found; pass the demo files")?]
    } else {
        paths.to_vec()
    };
    let demos = find_faceit_demos(&paths)?;
    if demos.is_empty() {
        println!(
            "No FACEIT demos found in {}. Download one from a FACEIT match room \
             (Watch demo) and pass the file, or list rooms with `cs2a faceit matches <nickname>`.",
            paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
        );
        return Ok(());
    }
    let manifest = cs2_fetch::faceit::load_manifest(&manifest_path()?)?;
    let mut faceit = None;
    let unpack_dir = local::faceit_demos_dir()?;
    let (mut added, mut skipped, mut failed) = (0, 0, 0);
    println!("Found {} FACEIT demo(s)", demos.len());
    for (file, match_id) in &demos {
        let result = (|| -> Result<Option<String>> {
            let demo = unpack::unpacked(file, &unpack_dir, match_id)?;
            let hash = cs2_store::demo_hash(&demo)?;
            if !force
                && store.analysis_version(&hash)? == Some(ANALYSIS_VERSION)
                && store.faceit_match_id(&hash)?.flatten().is_some()
            {
                return Ok(None);
            }
            let players = match manifest.get(match_id) {
                Some(players) => players.clone(),
                None => {
                    if faceit.is_none() {
                        faceit = Some(client()?);
                    }
                    faceit.as_ref().expect("set above").match_players(match_id)?
                }
            };
            let mut report = cs2_analysis::analyze(&demo, Some(maps_dir))?;
            if let Some(started) = players.started_at {
                report.played_at = started;
            }
            let meta = MatchMeta {
                faceit_match_id: Some(match_id.clone()),
                faceit_levels: players.levels,
                faceit_elos: players.elos,
            };
            let known = report.players.iter().filter_map(|p| meta.faceit_levels.get(&p.steamid)).count();
            let avg = report.players.iter().filter_map(|p| meta.faceit_levels.get(&p.steamid)).map(|&l| f64::from(l)).sum::<f64>()
                / known.max(1) as f64;
            store.save(&hash, &demo.canonicalize()?, &report, &meta)?;
            Ok(Some(format!(
                "{}  {:<12} {known}/{} players with levels, average level {avg:.1}",
                history::date(report.played_at),
                report.map,
                report.players.len()
            )))
        })();
        match result {
            Ok(Some(line)) => {
                added += 1;
                println!("  + {line}");
            }
            Ok(None) => skipped += 1,
            Err(e) => {
                failed += 1;
                println!("  ✗ {}: {e:#}", file.display());
            }
        }
    }
    println!("Imported {added}, skipped {skipped} already saved, {failed} failed");
    print_samples(store)?;
    Ok(())
}

pub fn matches(store: &Store, nickname: &str, limit: u32) -> Result<()> {
    let faceit = client()?;
    let player = faceit.player(nickname)?;
    println!(
        "{} · FACEIT level {} · {} elo",
        player.nickname,
        player.level.map_or("?".into(), |l| l.to_string()),
        player.elo.map_or("?".into(), |e| e.to_string())
    );
    println!("Open a room, click \"Watch demo\" to download it, then run `cs2a faceit import`.\n");
    for m in faceit.recent_matches(&player.player_id, limit)? {
        let imported = store.faceit_match_imported(&m.match_id)?;
        println!(
            "  {} {}  {}",
            if imported { "✓" } else { " " },
            m.started_at.map_or("          ".into(), history::date),
            m.room_url
        );
    }
    Ok(())
}

pub fn print_samples(store: &Store) -> Result<()> {
    let samples = store.level_samples()?;
    if samples.is_empty() {
        return Ok(());
    }
    let parts: Vec<String> = samples
        .iter()
        .map(|s| format!("L{} {} players / {} matches", s.level, s.players, s.matches))
        .collect();
    println!("Baseline data: {}", parts.join(" · "));
    Ok(())
}
