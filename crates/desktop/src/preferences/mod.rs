//! Preferences (Ctrl+,): the Steam settings fetching needs, the Steam login
//! and the demos fetched, and the models AI reviews are written with.

mod demos;
pub mod models;
pub mod steam;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tab::TabBar;

use self::demos::Demos;
use self::models::Models;
use self::steam::Steam;
use crate::assets::Lucide;
use crate::pages::COACHING_WIDTH;
use crate::prelude::*;
use crate::state::{Event, PreferencesPage, State};
use crate::{ai, ui};

pub struct Preferences {
    page: PreferencesPage,
    /// Why the Steam settings can't be read, if so.
    steam: std::result::Result<Entity<Steam>, SharedString>,
    demos: Entity<Demos>,
    models: Entity<Models>,
}

impl Preferences {
    pub fn new(state: Entity<State>, page: PreferencesPage, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Preferences {
            page,
            steam: Steam::open(&state, window, cx).map_err(|e| format!("{e:#}").into()),
            demos: cx.new(|cx| Demos::new(state.clone(), cx)),
            models: cx.new(|cx| Models::new(state, true, cx)),
        }
    }

    pub fn show(&mut self, page: PreferencesPage, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }
}

impl Render for Preferences {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = TabBar::new("pages")
            .segmented()
            .selected_index(self.page as usize)
            .children(["Steam", "AI Models"])
            .on_click(cx.listener(|page, i: &usize, _, cx| page.show([PreferencesPage::Steam, PreferencesPage::Models][*i], cx)));
        let content = v_flex().gap_6().child(h_flex().justify_between().child(ui::title("Preferences")).child(tabs));
        match self.page {
            PreferencesPage::Steam => {
                let steam = match &self.steam {
                    Ok(steam) => {
                        let (login, history) = steam.update(cx, |steam, cx| (steam.login_group("Login", cx), steam.history_group(cx)));
                        v_flex().gap_6().child(login).child(history)
                    }
                    Err(why) => {
                        let about = "Fix the file by hand, or delete it to start over, then open the preferences again.";
                        let row = ui::row("The Steam settings can't be read", Some(why.clone()), div(), cx);
                        let row = ai::with_icon(gpui_kit::component::IconName::TriangleAlert, cx.theme().yellow, row);
                        ui::group("Steam settings", Some(about.into()), ui::boxed([row], cx), cx)
                    }
                };
                ui::page("steam", COACHING_WIDTH, content.child(steam).child(self.demos.clone()))
            }
            PreferencesPage::Models => ui::page("models", COACHING_WIDTH, content.child(self.models.clone())),
        }
    }
}

/// A button that opens a folder.
fn folder_button(state: &Entity<State>, dir: std::path::PathBuf) -> Button {
    let state = state.clone();
    Button::new("open-folder").ghost().small().icon(Lucide::FolderOpen).tooltip("Open the folder").on_click(move |_, _, cx| {
        if let Err(e) = ui::open_folder(&dir, cx) {
            state.update(cx, |_, cx| cx.emit(Event::Toast(format!("Couldn't open it: {e:#}").into())));
        }
    })
}
