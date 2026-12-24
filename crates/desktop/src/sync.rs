//! Sync: new matches from Steam, in the background. The title bar and the
//! setup show how far it is.

use std::path::PathBuf;

use cs2_cli::local;
use cs2_cli::sync::Step;
use cs2_fetch::config::Config as SteamConfig;
use cs2_view::sync::{SyncEnd, SyncState, sync_report};
use futures::StreamExt as _;
use gpui_kit::Context;

use crate::state::{Event, State, background};

/// What a sync goes by: `fetch.toml`, and your SteamID64.
type SyncSettings = (SteamConfig, Option<u64>);

/// The settings a sync started now would have; `None` if they can't be read.
fn settings_now() -> Option<SyncSettings> {
    let paths = local::fetch_paths().ok()?;
    Some((SteamConfig::read(&paths.config).ok()?, local::my_steamid()))
}

#[derive(Default)]
pub struct Syncing {
    /// How far it is, while one runs.
    pub step: Option<Step>,
    /// How the last one since the app was opened ended.
    end: Option<SyncEnd>,
    /// What the last one started with.
    settings: Option<SyncSettings>,
    /// The running one has settings that were changed since: another one
    /// follows it.
    again: bool,
}

impl Syncing {
    pub fn state(&self) -> SyncState {
        SyncState::of(self.step, self.end.as_ref())
    }
}

impl State {
    pub fn syncing(&self) -> bool {
        self.sync.step.is_some()
    }

    /// The setup's settings were accepted by Steam: how an earlier sync ended
    /// may not be true for them, so it is forgotten. A sync that is running
    /// with other settings is followed by one with these.
    pub fn sync_settings_changed(&mut self, cx: &mut Context<Self>) {
        self.sync.end = None;
        self.sync.again = self.syncing() && self.sync.settings != settings_now();
        cx.notify();
    }

    /// Download new matches from Steam, then reload if anything changed.
    pub fn sync(&mut self, cx: &mut Context<Self>) {
        if self.syncing() {
            return;
        }
        self.sync = Syncing { step: Some(Step::Steam), end: None, settings: settings_now(), again: false };
        cx.notify();
        let (at, mut steps) = futures::channel::mpsc::unbounded();
        let db = self.db.clone();
        let synced = background(cx, move || {
            let maps = match std::env::var_os("PREMTRACK_MAPS") {
                Some(dir) => PathBuf::from(dir),
                None => cs2_cli::maps::default_dir()?,
            };
            cs2_cli::sync::run(&db, &maps, |step| {
                let _ = at.unbounded_send(step);
            })
        });
        cx.spawn(async move |state, cx| {
            // Ends when the sync is done and lets go of the sender.
            while let Some(step) = steps.next().await {
                let _ = state.update(cx, |state, cx| {
                    state.sync.step = Some(step);
                    cx.notify();
                });
            }
            let synced = synced.await;
            let _ = state.update(cx, |state, cx| {
                let (end, changed) = match synced {
                    Ok(synced) => (
                        SyncEnd { fetched: synced.fetched(), lines: sync_report(&synced) },
                        synced.added + synced.updated > 0 || !synced.maps.is_empty(),
                    ),
                    Err(e) => (SyncEnd { fetched: false, lines: vec![format!("Couldn't sync: {}", e.0)] }, false),
                };
                state.sync.step = None;
                let again = std::mem::take(&mut state.sync.again);
                if changed {
                    state.reload(cx);
                }
                if again {
                    // How this one ended says nothing about the settings now.
                    return state.sync(cx);
                }
                // The setup says itself how it ended.
                if !state.setup_open {
                    for line in &end.lines {
                        cx.emit(Event::Toast(line.clone().into()));
                    }
                }
                state.sync.end = Some(end);
                cx.notify();
            });
        })
        .detach();
    }
}
