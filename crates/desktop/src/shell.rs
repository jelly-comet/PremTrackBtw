//! The window: title bar, sidebar, and the page picked in it or a match.

use std::collections::HashMap;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::sidebar::{Sidebar, SidebarGroup, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::{Icon, IconName, TitleBar, WindowExt as _};

use crate::prelude::*;
use crate::pages::{self, match_detail::MatchPage, replay::ReplayPage};
use crate::state::{Event, State};
use crate::{Back, assets, ui};

/// A page of the sidebar: its name (as the settings save it), title, the
/// heading it is under, and its icon.
pub struct Tab {
    pub name: &'static str,
    pub title: &'static str,
    group: &'static str,
    icon: fn() -> Icon,
}

const YOU: &str = "You";
const SKILLS: &str = "Skills";
const COACHING: &str = "Coaching";
const GROUPS: [&str; 3] = [YOU, SKILLS, COACHING];

const fn tab(group: &'static str, name: &'static str, title: &'static str, icon: fn() -> Icon) -> Tab {
    Tab { name, title, group, icon }
}

pub const TABS: [Tab; 14] = [
    tab(YOU, "overview", "Overview", || Icon::new(Lucide::House)),
    tab(YOU, "matches", "Matches", || Icon::new(Lucide::List)),
    tab(YOU, "maps", "Maps", || Icon::new(Lucide::MapPin)),
    tab(YOU, "weapons", "Weapons", || assets::own("weapons")),
    tab(YOU, "crosshair", "Crosshair", || Icon::new(Lucide::Crosshair)),
    tab(YOU, "gear", "Gear", || Icon::new(Lucide::Mouse)),
    tab(SKILLS, "impact", "Impact", || Icon::new(Lucide::Zap)),
    tab(SKILLS, "aim", "Aim", || Icon::new(Lucide::Target)),
    tab(SKILLS, "utility", "Utility", || Icon::new(Lucide::Bomb)),
    tab(SKILLS, "economy", "Economy", || Icon::new(Lucide::Banknote)),
    tab(SKILLS, "compare", "Compare", || Icon::new(Lucide::Scale)),
    tab(COACHING, "report", "Report", || Icon::new(Lucide::ScrollText)),
    tab(COACHING, "ask", "Ask", || Icon::new(Lucide::CircleQuestionMark)),
    tab(COACHING, "profile", "Profile", || Icon::new(IconName::User)),
];

pub fn find(name: &str) -> &'static Tab {
    TABS.iter().find(|t| t.name == name).unwrap_or(&TABS[0])
}

pub struct Shell {
    state: Entity<State>,
    tab: &'static Tab,
    /// The pages opened so far, by tab.
    pages: HashMap<&'static str, AnyView>,
    /// The match open over the page.
    open: Option<Entity<MatchPage>>,
    /// The replay open over that.
    replay: Option<Entity<ReplayPage>>,
    focus: FocusHandle,
    _events: Subscription,
}

impl Shell {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let events = cx.subscribe_in(&state, window, |shell, _, event, window, cx| match event {
            Event::ShowTab(name) => shell.show(find(name), window, cx),
            Event::OpenMatch(id) => {
                shell.open = Some(cx.new(|cx| MatchPage::new(shell.state.clone(), *id, window, cx)));
                cx.notify();
            }
            Event::Watch(watch) => {
                shell.replay = Some(cx.new(|cx| ReplayPage::new(shell.state.clone(), watch.clone(), window, cx)));
                cx.notify();
            }
            Event::Toast(text) => window.push_notification(text.clone(), cx),
            Event::Reloaded | Event::ModelsChanged => {}
        });
        let saving = state.clone();
        window.on_window_should_close(cx, move |window, cx| {
            let size = window.viewport_size();
            saving.update(cx, |state, _| {
                (state.settings.width, state.settings.height) = (size.width.as_f32() as i32, size.height.as_f32() as i32);
                state.settings.save();
            });
            true
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let tab = find(&state.read(cx).settings.tab);
        let mut shell = Shell { state, tab, pages: HashMap::new(), open: None, replay: None, focus, _events: events };
        shell.show(tab, window, cx);
        shell
    }

    fn show(&mut self, tab: &'static Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        (self.open, self.replay) = (None, None);
        if !self.pages.contains_key(tab.name) {
            let page = pages::open(tab, &self.state, window, cx);
            self.pages.insert(tab.name, page);
        }
        self.state.update(cx, |state, _| state.settings.tab = tab.name.into());
        cx.notify();
    }

    fn back(&mut self, _: &Back, window: &mut Window, cx: &mut Context<Self>) {
        // The replay is over the match, if both are open.
        if self.replay.take().is_none() {
            self.open = None;
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn sidebar(&self, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let groups = GROUPS.map(|group| {
            let items = TABS.iter().filter(|t| t.group == group).map(|t| {
                SidebarMenuItem::new(t.title)
                    .id(t.name)
                    .icon((t.icon)())
                    .active(self.tab.name == t.name)
                    .on_click(cx.listener(move |shell, _, window, cx| shell.show(t, window, cx)))
            });
            SidebarGroup::new(group).child(SidebarMenu::new().children(items))
        });
        Sidebar::new("sidebar").w(ui::SIDEBAR).collapsed(narrow).children(groups)
    }

    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // What is shown, and what is under it to go back to.
        let (title, about) = match (&self.replay, &self.open) {
            (Some(replay), _) => replay.read(cx).title(),
            (None, Some(page)) => page.read(cx).title(),
            (None, None) => (self.tab.title.into(), SharedString::default()),
        };
        let under: Option<SharedString> = match (&self.replay, &self.open) {
            (Some(_), Some(page)) => Some(page.read(cx).title().0),
            (Some(_), None) | (None, Some(_)) => Some(self.tab.title.into()),
            (None, None) => None,
        };
        TitleBar::new().child(
            h_flex()
                .gap_2()
                .text_sm()
                .child(assets::own("logo-symbolic").small())
                .child("PremTrackBtw")
                .child(div().text_color(cx.theme().muted_foreground).child("/"))
                .when_some(under, |bar, under| {
                    bar.child(
                        Button::new("back")
                            .ghost()
                            .xsmall()
                            .icon(IconName::ArrowLeft)
                            .label(under)
                            .tooltip("Back (Esc)")
                            .on_click(cx.listener(|shell, _, window, cx| shell.back(&Back, window, cx))),
                    )
                    .child(div().text_color(cx.theme().muted_foreground).child("/"))
                })
                .child(div().font_semibold().child(title))
                .child(ui::caption(about, cx)),
        )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = window.viewport_size().width < ui::NARROW;
        let page = match (&self.replay, &self.open) {
            (Some(replay), _) => replay.clone().into_any_element(),
            (None, Some(page)) => page.clone().into_any_element(),
            (None, None) => self.pages[self.tab.name].clone().into_any_element(),
        };
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context(if self.open.is_some() || self.replay.is_some() { "Match" } else { "Shell" })
            .on_action(cx.listener(Self::back))
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.title_bar(cx))
            .child(h_flex().flex_1().min_h_0().items_stretch().child(self.sidebar(narrow, cx)).child(div().flex_1().min_w_0().h_full().child(page)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn every_tab_is_under_a_heading_the_sidebar_shows() {
        assert!(TABS.iter().all(|t| GROUPS.contains(&t.group)));
        assert_eq!(find("no such tab").name, "overview");
    }
}
