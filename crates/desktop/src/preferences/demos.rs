//! The folder Sync downloads demos to, and deleting the analyzed ones.

use std::collections::HashSet;
use std::sync::Arc;

use cs2_cli::{local, sync};
use cs2_view::format::{plural, size as bytes};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::Button;

use super::folder_button;
use crate::prelude::*;
use crate::state::{Event, Load, State, background, load};
use crate::ui;

pub struct Demos {
    state: Entity<State>,
    /// The demos in the download folder, and the size of all in it.
    counted: Load<Arc<(sync::Downloaded, u64)>>,
    deleting: bool,
    _load: Task<()>,
}

impl Demos {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        let mut demos = Demos { state, counted: Load::Loading, deleting: false, _load: Task::ready(()) };
        demos.count(cx);
        demos
    }

    fn count(&mut self, cx: &mut Context<Self>) {
        let db = self.state.read(cx).db.clone();
        let counted = background(cx, move || {
            let dir = local::fetched_demos_dir()?;
            let demos = if db.exists() {
                sync::Downloaded::find(&dir, &cs2_store::Store::open(&db)?)?
            } else {
                sync::Downloaded::find_with(&dir, &HashSet::new(), |_| Ok(false))?
            };
            Ok((demos, local::folder_size(&dir)))
        });
        self._load = load(cx, counted, |demos, counted, _| demos.counted = counted);
    }

    fn ask_clean(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Load::Ready(counted) = &self.counted else { return };
        let about = format!(
            "This deletes {} and frees {}. Their matches stay in your history, but can't be replayed, watched in CS2 or \
             updated any more. Valve keeps demos for a few weeks only, so older ones can't be downloaded again.",
            plural(counted.0.analyzed.len(), "demo", "demos"),
            bytes(counted.0.analyzed_size())
        );
        let demos = cx.entity();
        ui::confirm("Delete the Analyzed Demos?", about, "Delete", true, window, cx, move |_, cx| demos.update(cx, |demos, cx| demos.clean(cx)));
    }

    /// Delete the analyzed demos as last counted.
    fn clean(&mut self, cx: &mut Context<Self>) {
        let state = self.state.clone();
        // A sync may be analyzing one of them right now.
        if state.read(cx).syncing() {
            return state.update(cx, |_, cx| cx.emit(Event::Toast("Wait until the sync is done".into())));
        }
        let Load::Ready(counted) = &self.counted else { return };
        let counted = counted.clone();
        self.deleting = true;
        cx.notify();
        let deleted = background(cx, move || sync::remove_demos(&counted.0.analyzed));
        cx.spawn(async move |demos, cx| {
            let said = match deleted.await {
                Ok(deleted) => format!("Deleted {}, freeing {}", plural(deleted.0, "demo", "demos"), bytes(deleted.1)),
                Err(e) => format!("Couldn't delete them all: {}", e.0),
            };
            state.update(cx, |state, cx| {
                cx.emit(Event::Toast(said.into()));
                // Replays are no longer offered for those matches.
                state.reload(cx);
            });
            let _ = demos.update(cx, |demos, cx| {
                demos.deleting = false;
                demos.count(cx);
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Demos {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let about = "Sync downloads your matches' demos here. A match keeps its stats and reviews without its demo, but \
                     replaying it, watching it in CS2 and updating it when the analysis improves need the demo.";
        let (said, total, any): (SharedString, String, bool) = match &self.counted {
            _ if self.deleting => ("Deleting…".into(), "".into(), false),
            Load::Loading => ("Counting…".into(), "".into(), false),
            Load::Failed(why) => (format!("Couldn't count them: {why}").into(), "".into(), false),
            Load::Ready(counted) => {
                let (demos, total) = &**counted;
                let mut said = match demos.analyzed.len() {
                    0 => "None".to_string(),
                    n => format!("{} · {}", plural(n, "demo", "demos"), bytes(demos.analyzed_size())),
                };
                if demos.unanalyzed > 0 {
                    let kept = if demos.unanalyzed == 1 { "is kept" } else { "are kept" };
                    said.push_str(&format!(" · {} not analyzed yet {kept}", demos.unanalyzed));
                }
                (said.into(), bytes(*total), !demos.analyzed.is_empty())
            }
        };
        let folder = match local::fetched_demos_dir() {
            Ok(dir) => {
                let end = h_flex().gap_2().child(ui::dim(total, cx)).child(folder_button(&self.state, dir.clone()));
                ui::row("Folder", Some(dir.display().to_string().into()), end, cx)
            }
            Err(e) => ui::row("Folder", Some(format!("{e:#}").into()), div(), cx),
        };
        let clean = Button::new("clean")
            .outline()
            .small()
            .label("Clean Up…")
            .disabled(!any)
            .on_click(cx.listener(|demos, _, window, cx| demos.ask_clean(window, cx)));
        ui::group("Demos", Some(about.into()), ui::boxed([folder, ui::row("Analyzed demos", Some(said), clean, cx)], cx), cx)
    }
}
