//! The window: title bar, sidebar, and the page picked in it or a match.

use std::collections::HashMap;
use std::time::Duration;

use cs2_view::sync::{sync_step, sync_tooltip};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::sidebar::{Sidebar, SidebarGroup, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::{Icon, IconName, TitleBar, WindowExt as _};

use crate::assets::Lucide;
use crate::pages::{self, match_detail::MatchPage, replay::ReplayPage};
use crate::preferences::{self, Preferences};
use crate::prelude::*;
use crate::setup::{Finished, Setup};
use crate::state::{Event, State};
use crate::{Back, Sync, assets, ui};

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

pub const TABS: [Tab; 17] = [
    tab(YOU, "overview", "Overview", || Icon::new(Lucide::House)),
    tab(YOU, "matches", "Matches", || Icon::new(Lucide::List)),
    tab(YOU, "maps", "Maps", || Icon::new(Lucide::MapPin)),
    tab(YOU, "weapons", "Weapons", || assets::own("weapons")),
    tab(YOU, "crosshair", "Crosshair", || Icon::new(Lucide::Crosshair)),
    tab(YOU, "sensitivity", "Sensitivity", || Icon::new(Lucide::Gauge)),
    tab(YOU, "gear", "Gear", || Icon::new(Lucide::Mouse)),
    tab(SKILLS, "impact", "Impact", || Icon::new(Lucide::Zap)),
    tab(SKILLS, "aim", "Aim", || Icon::new(Lucide::Target)),
    tab(SKILLS, "hand", "Hand", || Icon::new(Lucide::Hand)),
    tab(SKILLS, "utility", "Utility", || Icon::new(Lucide::Bomb)),
    tab(SKILLS, "economy", "Economy", || Icon::new(Lucide::Banknote)),
    tab(SKILLS, "compare", "Compare", || Icon::new(Lucide::Scale)),
    tab(COACHING, "report", "Report", || Icon::new(Lucide::ScrollText)),
    tab(COACHING, "ask", "Ask", || Icon::new(Lucide::CircleQuestionMark)),
    tab(COACHING, "trainer", "Trainer", || Icon::new(Lucide::Dumbbell)),
    tab(COACHING, "profile", "Profile", || Icon::new(IconName::User)),
];

pub fn find(name: &str) -> &'static Tab {
    TABS.iter().find(|t| t.name == name).unwrap_or(&TABS[0])
}

/// A page over the sidebar's, with a way back.
#[derive(Clone)]
enum Over {
    Match(Entity<MatchPage>),
    Replay(Entity<ReplayPage>),
    Preferences(Entity<Preferences>),
    Setup(Entity<Setup>),
}

impl Over {
    /// Its title, and a line about it.
    fn title(&self, cx: &App) -> (SharedString, SharedString) {
        match self {
            Over::Match(page) => page.read(cx).title(),
            Over::Replay(page) => page.read(cx).title(),
            Over::Preferences(_) => ("Preferences".into(), "".into()),
            Over::Setup(_) => ("Set Up".into(), "".into()),
        }
    }

    fn view(&self) -> AnyElement {
        match self {
            Over::Match(page) => page.clone().into_any_element(),
            Over::Replay(page) => page.clone().into_any_element(),
            Over::Preferences(page) => page.clone().into_any_element(),
            Over::Setup(page) => page.clone().into_any_element(),
        }
    }
}

pub struct Shell {
    state: Entity<State>,
    tab: &'static Tab,
    /// The pages opened so far, by tab.
    pages: HashMap<&'static str, AnyView>,
    /// What is open over the page, the one shown last.
    over: Vec<Over>,
    /// Whose matches the open pages show.
    player: Option<u64>,
    focus: FocusHandle,
    _events: [Subscription; 3],
}

impl Shell {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let events = [
            cx.subscribe_in(&state, window, |shell, _, event, window, cx| shell.on(event, window, cx)),
            // A sync gets further.
            cx.observe(&state, |_, _, cx| cx.notify()),
            // Saved as the app quits. A maximized window keeps the size it had before.
            cx.observe_window_bounds(window, |shell, window, cx| {
                let size = window.inner_window_bounds().get_bounds().size;
                shell.state.update(cx, |state, _| {
                    (state.settings.width, state.settings.height) = (size.width.as_f32() as i32, size.height.as_f32() as i32);
                });
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let tab = find(&state.read(cx).settings.tab);
        let player = state.read(cx).player;
        let mut shell = Shell { state, tab, pages: HashMap::new(), over: Vec::new(), player, focus, _events: events };
        shell.show(tab, window, cx);
        shell
    }

    fn on(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) {
        let (state, before) = (self.state.clone(), self.over.len());
        match event {
            Event::ShowTab(name) => {
                self.show(find(name), window, cx);
                return self.focus_shown(window, cx);
            }
            Event::OpenMatch(id) => self.over.push(Over::Match(cx.new(|cx| MatchPage::new(state, *id, window, cx)))),
            Event::Watch(watch) => self.over.push(Over::Replay(cx.new(|cx| ReplayPage::new(state, watch.clone(), window, cx)))),
            Event::Preferences => {
                let open = self.over.iter().find_map(|over| match over {
                    Over::Preferences(open) => Some(open.clone()),
                    _ => None,
                });
                match open {
                    Some(open) => open.update(cx, |open, cx| open.show(preferences::Page::Steam, cx)),
                    None => self.over.push(Over::Preferences(cx.new(|cx| Preferences::new(state, window, cx)))),
                }
            }
            Event::SetUp => {
                if !self.setting_up() {
                    let setup = cx.new(|cx| Setup::new(state, window, cx));
                    cx.subscribe_in(&setup, window, |shell, _, _: &Finished, window, cx| shell.back(&Back, window, cx)).detach();
                    self.over.push(Over::Setup(setup));
                }
            }
            // The setup says itself how a sync ended.
            Event::Synced(_) if self.setting_up() => {}
            Event::Synced(lines) => lines.iter().for_each(|line| window.push_notification(line.clone(), cx)),
            Event::Toast(text) => window.push_notification(text.clone(), cx),
            Event::Reloaded => {
                let player = state.read(cx).player;
                if self.player != player {
                    // A match open for the account before would go on showing
                    // that one as you.
                    self.player = player;
                    self.over.retain(|over| !matches!(over, Over::Match(_) | Over::Replay(_)));
                }
            }
            Event::LastChanged | Event::ModelsChanged => {}
        }
        if self.over.len() != before {
            self.focus_shown(window, cx);
        }
        cx.notify();
    }

    fn setting_up(&self) -> bool {
        self.over.iter().any(|over| matches!(over, Over::Setup(_)))
    }

    fn show(&mut self, tab: &'static Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        if !self.over.is_empty() {
            self.over.clear();
            self.focus_shown(window, cx);
        }
        if !self.pages.contains_key(tab.name) {
            let page = pages::open(tab, &self.state, window, cx);
            self.pages.insert(tab.name, page);
        }
        self.state.update(cx, |state, _| state.settings.tab = tab.name.into());
        cx.notify();
    }

    fn back(&mut self, _: &Back, window: &mut Window, cx: &mut Context<Self>) {
        self.over.pop();
        self.focus_shown(window, cx);
        cx.notify();
    }

    /// Give the page shown now the keyboard. What had it before may be gone
    /// with its page, and Escape with it.
    fn focus_shown(&self, window: &mut Window, cx: &mut App) {
        match self.over.last() {
            Some(Over::Replay(page)) => page.update(cx, |page, cx| page.focus(window, cx)),
            _ => self.focus.focus(window, cx),
        }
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
        let page = (SharedString::from(self.tab.title), SharedString::default());
        let mut titles: Vec<_> = std::iter::once(page).chain(self.over.iter().map(|over| over.title(cx))).collect();
        let (title, about) = titles.pop().expect("the page's own");
        let under = titles.pop().map(|(title, _)| title);
        let step = self.state.read(cx).sync.step;
        // The bar is where Windows drags the window from: without `occlude`, it
        // takes the press of a button there for the start of that.
        let sync = Button::new("sync")
            .occlude()
            .ghost()
            .xsmall()
            .map(|button| match step {
                None => button.icon(Lucide::RefreshCw).label("Sync"),
                Some(step) => button.accessibility_label(sync_step(step)).opacity(0.8).child(turning()).child(sync_step(step)),
            })
            .tooltip(step.map_or_else(|| "New matches from Steam (Ctrl+S)".into(), sync_tooltip))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(Sync), cx));
        let preferences = Button::new("preferences")
            .occlude()
            .ghost()
            .xsmall()
            .icon(Lucide::Settings)
            .tooltip("Preferences (Ctrl+,)")
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::Preferences), cx));
        let about_app = Button::new("about").occlude().ghost().xsmall().icon(Lucide::Info).tooltip("About PremTrackBtw").on_click(|_, window, cx| show_about(window, cx));
        TitleBar::new().child(
            h_flex()
                .w_full()
                .pr_2()
                .gap_2()
                .text_sm()
                .child(assets::own("logo-symbolic").small())
                .child("PremTrackBtw")
                .child(div().text_color(cx.theme().muted_foreground).child("/"))
                .when_some(under, |bar, under| {
                    bar.child(
                        Button::new("back")
                            .occlude()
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
                .child(ui::caption(about, cx))
                .child(div().flex_1())
                .child(sync)
                .child(preferences)
                .child(about_app),
        )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = ui::window_width(window) < ui::NARROW;
        let page = match self.over.last() {
            Some(over) => over.view(),
            None => self.pages[self.tab.name].clone().into_any_element(),
        };
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context(if self.over.is_empty() { "Shell" } else { "Over" })
            .on_action(cx.listener(Self::back))
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.title_bar(cx))
            .child(h_flex().flex_1().min_h_0().items_stretch().child(self.sidebar(narrow, cx)).child(div().flex_1().min_w_0().h_full().child(page)))
    }
}

/// The icon of a sync that is running. The whole window is drawn again for
/// each of its frames, for minutes: it gets fewer than the kit's spinner.
fn turning() -> impl IntoElement {
    let turn = Animation::new(Duration::from_millis(800)).repeat().with_easing(ease_in_out).with_max_fps(15.);
    Icon::new(IconName::Loader).xsmall().with_animation("turning", turn, |icon, done| icon.transform(Transformation::rotate(percentage(done))))
}

/// What the app is, and its version.
fn show_about(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, cx| {
        let about = v_flex()
            .items_center()
            .gap_2()
            .pb_4()
            .child(img("app/logo.svg").size(px(72.)))
            .child(div().text_xl().font_semibold().child("PremTrackBtw"))
            .child(ui::caption(concat!("Version ", env!("CARGO_PKG_VERSION")), cx))
            .child(ui::dim("Your CS2 matches, skills and trends, from your own demos.", cx).text_center())
            .child(ui::caption("MIT licence. Drawn with GPUI and GPUI Kit (Apache-2.0), with icons from Lucide (ISC).", cx).text_center());
        dialog.title("About").w(px(380.)).child(about)
    });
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
