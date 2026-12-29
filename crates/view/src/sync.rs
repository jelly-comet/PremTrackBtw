//! How far a sync is and what it did, in words.

use cs2_cli::sync::{Step, Synced};

use crate::format::{map_name, plural};

/// A sync's step, under the sidebar's title: short, because the sidebar is
/// narrow.
pub fn sync_step(step: Step) -> String {
    match step {
        Step::Steam => "Checking Steam…".into(),
        Step::Demos { done, total } => format!("Demos: {done} of {total}…"),
        Step::Maps { done, total } => format!("Maps: {done} of {total}…"),
        Step::Analyzing { done, total } => format!("Analyzing {done} of {total}…"),
        Step::Updating { done, total } => format!("Updating {done} of {total}…"),
    }
}

/// The same in full, for the button's tooltip.
pub fn sync_tooltip(step: Step) -> String {
    match step {
        Step::Steam => "Syncing: checking Steam for new matches".into(),
        Step::Demos { done, total } => format!("Syncing: downloading demos, {done} of {total} done"),
        Step::Maps { done, total } => format!("Syncing: downloading new map data, {done} of {total} done"),
        Step::Analyzing { done, total } => format!("Syncing: analyzing new matches, {done} of {total} done"),
        Step::Updating { done, total } => {
            format!("Syncing: analyzing saved matches again after an update, {done} of {total} done")
        }
    }
}

/// What a sync did, a toast per line.
pub fn sync_report(synced: &Synced) -> Vec<String> {
    let mut lines = Vec::new();
    // Why nothing was fetched, if so: the rest of the sync still ran.
    if synced.fetch_skipped {
        lines.push("Close CS2 to fetch new matches: fetching logs your account in and could drop you from a match".to_string());
    } else if let Some(error) = &synced.fetch_error {
        lines.push(format!("Couldn't fetch new matches: {error}"));
    }
    if let Some(error) = &synced.recent_error {
        lines.push(format!("Couldn't fetch your recent matches: {error}"));
    }
    let mut done = Vec::new();
    if synced.added > 0 {
        let mut added = plural(synced.added, "new match", "new matches");
        // The app shows Premier matches only: say so, or they seem lost.
        if synced.added_other_modes > 0 {
            added.push_str(&format!(" ({} not Premier, not shown)", synced.added_other_modes));
        }
        done.push(added);
    }
    if synced.updated > 0 {
        done.push(format!("{} updated", plural(synced.updated, "saved match", "saved matches")));
    }
    if !done.is_empty() {
        lines.push(done.join(" · "));
    } else if lines.is_empty() && synced.failed.is_empty() {
        lines.push("No new matches".to_string());
    }
    if synced.without_map > 0 {
        let without = plural(synced.without_map, "new match has", "new matches have");
        lines.push(format!("{without} no crosshair and reaction stats yet: the map data is downloaded once CS2 is closed, sync again then"));
    }
    if synced.waiting > 0 {
        let waiting = plural(synced.waiting, "saved match is", "saved matches are");
        lines.push(format!("{waiting} updated once CS2 is closed: sync again then"));
    }
    match synced.maps.as_slice() {
        [] => {}
        maps @ ([_] | [_, _] | [_, _, _]) => {
            let names: Vec<String> = maps.iter().map(|m| map_name(m)).collect();
            lines.push(format!("New map data for {}", names.join(", ")));
        }
        maps => lines.push(format!("New map data for {} maps", maps.len())),
    }
    if let Some(error) = &synced.maps_error {
        lines.push(format!("Couldn't check for new map data: {error}"));
    }
    if !synced.failed.is_empty() {
        lines.push(format!(
            "{} couldn't be fetched or analyzed; run `prem-track-btw fetch` for details",
            plural(synced.failed.len(), "match", "matches")
        ));
    }
    lines
}

/// How a sync ended.
pub struct SyncEnd {
    /// Whether it got what there was from Steam (see [`Synced::fetched`]).
    pub fetched: bool,
    /// What it did, a line each (see [`sync_report`]).
    pub lines: Vec<String>,
}

/// Where the first sync is, and what there is to say about it.
pub enum SyncState {
    NotStarted,
    Running(String),
    /// It fetched what there was.
    Done(String),
    Failed(String),
}

impl SyncState {
    /// `step`: how far a running one is; `end`: how the last one ended.
    pub fn of(step: Option<Step>, end: Option<&SyncEnd>) -> SyncState {
        match (step, end) {
            (Some(step), _) => SyncState::Running(sync_tooltip(step)),
            (None, Some(end)) if end.fetched => SyncState::Done(end.lines.join("\n")),
            (None, Some(end)) => SyncState::Failed(end.lines.join("\n")),
            (None, None) => SyncState::NotStarted,
        }
    }

    /// Whether the setup can go on: the sync runs by itself, or is done.
    pub fn goes_on(&self) -> bool {
        matches!(self, SyncState::Running(_) | SyncState::Done(_))
    }

    pub fn button(&self) -> &'static str {
        match self {
            SyncState::NotStarted => "Start the First Sync",
            SyncState::Running(_) | SyncState::Done(_) => "Next",
            SyncState::Failed(_) => "Try Again",
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            SyncState::NotStarted => "Not synced yet",
            SyncState::Running(_) => "The first sync is running",
            SyncState::Done(_) => "The first sync is done",
            SyncState::Failed(_) => "The first sync couldn't fetch your matches",
        }
    }

    pub fn details(&self) -> &str {
        match self {
            SyncState::NotStarted => "Your matches show up in the app once they are analyzed.",
            SyncState::Running(said) | SyncState::Done(said) | SyncState::Failed(said) => said,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sync_says_why_nothing_was_fetched_and_what_it_still_did() {
        let report = |synced: Synced| sync_report(&synced);
        assert_eq!(report(Synced::default()), ["No new matches"]);
        assert_eq!(report(Synced { added: 1, updated: 2, ..Default::default() }), ["1 new match · 2 saved matches updated"]);
        let mixed = Synced { added: 3, added_other_modes: 1, ..Default::default() };
        assert_eq!(report(mixed), ["3 new matches (1 not Premier, not shown)"]);
        let offline = Synced { fetch_error: Some("no network".into()), updated: 1, ..Default::default() };
        assert_eq!(report(offline), ["Couldn't fetch new matches: no network", "1 saved match updated"]);
        let failed = Synced { fetch_error: Some("no network".into()), failed: vec!["a.dem: broken".into()], ..Default::default() };
        assert_eq!(report(failed).len(), 2, "no \"No new matches\" when Steam wasn't asked");
        let failed = Synced { failed: vec!["CSGO-x: no answer".into()], ..Default::default() };
        assert_eq!(report(failed), ["1 match couldn't be fetched or analyzed; run `prem-track-btw fetch` for details"]);
        let unlisted = Synced { recent_error: Some("no answer".into()), added: 1, ..Default::default() };
        assert_eq!(report(unlisted), ["Couldn't fetch your recent matches: no answer", "1 new match"]);
        let maps = |maps: &[&str]| Synced { maps: maps.iter().map(|m| m.to_string()).collect(), ..Default::default() };
        assert_eq!(report(maps(&["de_cache", "de_nuke"])), ["No new matches", "New map data for Cache, Nuke"]);
        assert_eq!(report(maps(&["a", "b", "c", "d"]))[1], "New map data for 4 maps");
        let no_maps = |fetch_error| Synced { maps_error: Some("no network".into()), fetch_error, ..Default::default() };
        assert_eq!(report(no_maps(None)), ["No new matches", "Couldn't check for new map data: no network"]);
        // Whatever kept the matches from being fetched, this is said too.
        assert_eq!(
            report(no_maps(Some("no fetch.toml".into()))),
            ["Couldn't fetch new matches: no fetch.toml", "Couldn't check for new map data: no network"]
        );
        let playing = Synced { fetch_skipped: true, waiting: 3, ..Default::default() };
        let lines = report(playing);
        assert!(lines[0].starts_with("Close CS2"));
        assert_eq!(lines[1], "3 saved matches are updated once CS2 is closed: sync again then");
        let second_account = Synced { added: 1, waiting: 1, ..Default::default() };
        assert_eq!(report(second_account), ["1 new match", "1 saved match is updated once CS2 is closed: sync again then"]);
        let no_map_data = report(Synced { added: 2, without_map: 2, ..Default::default() });
        assert_eq!(no_map_data[0], "2 new matches");
        assert!(no_map_data[1].starts_with("2 new matches have no crosshair and reaction stats yet"));
    }

    #[test]
    fn the_setup_goes_on_while_the_sync_runs_but_not_without_matches() {
        assert!(!SyncState::NotStarted.goes_on());
        assert!(SyncState::Running("Syncing".into()).goes_on());
        assert_eq!(SyncState::Done("3 new matches".into()).button(), "Next");
        let failed = SyncState::Failed("Couldn't fetch new matches: no network".into());
        assert_eq!((failed.goes_on(), failed.button()), (false, "Try Again"));
        assert!(failed.details().contains("no network"), "it says why");
    }
}
