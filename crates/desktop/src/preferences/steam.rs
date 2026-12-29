//! The Steam settings and login. They are on one page in the preferences, and
//! on several in the setup.

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::{Context as _, Result};
use cs2_cli::local;
use cs2_fetch::config::Config as SteamConfig;
use cs2_fetch::gc::{self, CodeSender, CodeWanted, LoginFiles, SavedLoginInfo};
use cs2_view::steam::{id_of, name_of};
use futures::StreamExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogButtonProps, DialogFooter, DialogId};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, WindowExt as _};

use crate::assets::Lucide;
use crate::prelude::*;
use crate::state::{State, background, toast};
use crate::ui;

const API_KEY_PAGE: &str = "https://steamcommunity.com/dev/apikey";
const MATCH_HISTORY_PAGE: &str = "https://help.steampowered.com/en/wizard/HelpWithGameIssue/?appid=730&issueid=128";

/// Why the app needs a Steam login.
const WHY_LOG_IN: &str = "Sync asks CS2's Game Coordinator for your demos' download links, which needs a \
                          Steam account logged in: the one you play on, or a second one. You log in once; the \
                          login is kept for about 200 days, and your password is never stored.";

/// What the SteamID64 is for.
const WHOSE_MATCHES: &str = "Leave this empty to see the matches of the account you log in with. If you log in with a \
                             second account, enter the one you play on here: Sync then fetches its matches without \
                             logging it in, so it also works while you play. The authentication code and the share \
                             code must be from the account entered here.";

/// What the Steam Web API said to the settings.
enum Checked {
    NotYet,
    Asking,
    Said(std::result::Result<&'static str, SharedString>),
}

pub struct Steam {
    state: Entity<State>,
    paths: cs2_fetch::Paths,
    /// The settings as last read or saved, to save only what changed.
    saved: SteamConfig,
    /// The saved Steam login, as last read.
    login: Option<SavedLoginInfo>,
    /// The accounts Steam remembers on this computer: SteamID64 and login name.
    accounts: Vec<(u64, String)>,
    account: Entity<InputState>,
    api_key: Entity<InputState>,
    auth_code: Entity<InputState>,
    share_code: Entity<InputState>,
    steam_id: Entity<InputState>,
    logging_in: bool,
    /// Why the last login failed.
    login_error: Option<SharedString>,
    checked: Checked,
    _typed: Vec<Subscription>,
}

impl Steam {
    /// The settings as saved; an error if they can't be read.
    pub fn open(state: &Entity<State>, window: &mut Window, cx: &mut App) -> Result<Entity<Steam>> {
        let paths = local::fetch_paths()?;
        let saved = SteamConfig::read(&paths.config)?;
        Ok(cx.new(|cx| Steam::new(state.clone(), paths, saved, window, cx)))
    }

    fn new(state: Entity<State>, paths: cs2_fetch::Paths, saved: SteamConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut field = |value: &str, masked: bool| cx.new(|cx| InputState::new(window, cx).masked(masked).default_value(value.to_string()));
        let account = field(&saved.account_name, false);
        let api_key = field(&saved.steam_api_key, true);
        let auth_code = field(&saved.auth_code, false);
        let share_code = field(&saved.known_share_code, false);
        let steam_id = field(&saved.steam_id.map(|id| id.to_string()).unwrap_or_default(), false);
        let typed = [&account, &api_key, &auth_code, &share_code, &steam_id].map(|input| {
            cx.subscribe(input, |steam: &mut Steam, _, event: &InputEvent, cx| match event {
                // The login shown is that of the account typed.
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } | InputEvent::Blur => steam.save_or_say(cx).map_or((), |_| ()),
                InputEvent::Focus => {}
            })
        });
        // Saved as the page closes too.
        cx.on_release(|steam, cx| {
            if let Err(e) = steam.save(cx) {
                steam.say(format!("Not saved: {e:#}"), cx);
            }
        })
        .detach();
        let login = gc::saved_login(&paths.login);
        Steam {
            state,
            paths,
            saved,
            login,
            accounts: local::steam_accounts(),
            account,
            api_key,
            auth_code,
            share_code,
            steam_id,
            logging_in: false,
            login_error: None,
            checked: Checked::NotYet,
            _typed: typed.into(),
        }
    }

    fn say(&self, text: impl Into<SharedString>, cx: &mut App) {
        toast(&self.state, text, cx);
    }

    /// Whether there is a login that still works for the account typed.
    pub fn logged_in(&self, cx: &App) -> bool {
        let account = self.account_name(cx);
        self.login.as_ref().is_some_and(|saved| saved.account_name == account && !expired(saved))
    }

    /// The accounts known by SteamID64 and login name: the saved login's, and
    /// those Steam remembers on this computer.
    fn known_accounts(&self) -> Vec<(u64, String)> {
        let login = self.login.as_ref().and_then(|saved| Some((saved.steam_id?, saved.account_name.clone())));
        login.into_iter().chain(self.accounts.iter().cloned()).collect()
    }

    /// The login name typed, or that of the SteamID64 typed in its place;
    /// one of an unknown account is left as it is.
    fn account_name(&self, cx: &App) -> String {
        name_of(self.account.read(cx).value().trim(), &self.known_accounts())
    }

    /// Fill in the login name if it is empty and Steam remembers a single
    /// account on this computer.
    pub fn suggest_account(&self, window: &mut Window, cx: &mut App) {
        if let ([(_, name)], true) = (self.accounts.as_slice(), self.account.read(cx).value().trim().is_empty()) {
            let name = name.clone();
            self.account.update(cx, |input, cx| input.set_value(name, window, cx));
        }
    }

    /// The SteamID64 typed, or that of the login name typed in its place:
    /// `None` when left empty.
    fn typed_steam_id(&self, cx: &App) -> Result<Option<u64>> {
        id_of(self.steam_id.read(cx).value().trim(), &self.known_accounts())
    }

    /// The settings as typed, with `steam_id`.
    fn typed(&self, steam_id: Option<u64>, cx: &App) -> SteamConfig {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_string();
        SteamConfig {
            steam_api_key: text(&self.api_key),
            auth_code: text(&self.auth_code),
            known_share_code: text(&self.share_code),
            account_name: self.account_name(cx),
            steam_id,
        }
    }

    /// Whether everything [`Steam::check`] needs is filled in, and it isn't
    /// running.
    pub fn ready_to_check(&self, cx: &App) -> bool {
        !self.checking() && self.typed(None, cx).missing_for_web_api().is_empty()
    }

    pub fn checking(&self) -> bool {
        matches!(self.checked, Checked::Asking)
    }

    /// Save the settings if they changed. A SteamID64 that isn't one is an
    /// error, but doesn't hold back the rest: they are saved with the
    /// SteamID64 as it was.
    fn save(&mut self, cx: &mut App) -> Result<SteamConfig> {
        let steam_id = self.typed_steam_id(cx);
        let config = self.typed(*steam_id.as_ref().unwrap_or(&self.saved.steam_id), cx);
        if config != self.saved {
            config.save(&self.paths.config)?;
            self.saved = config.clone();
            self.state.update(cx, |state, cx| state.follow_account(cx));
        }
        steam_id.map(|_| config)
    }

    fn save_or_say(&mut self, cx: &mut Context<Self>) -> Option<SteamConfig> {
        let saved = self.save(cx);
        cx.notify();
        saved.map_err(|e| self.say(format!("Not saved: {e:#}"), cx)).ok()
    }

    /// Read the saved login again, after logging in or out.
    fn reread_login(&mut self, cx: &mut Context<Self>) {
        self.login = gc::saved_login(&self.paths.login);
        // The account is the one logged in with, unless another is set.
        self.state.update(cx, |state, cx| state.follow_account(cx));
        cx.notify();
    }

    fn log_out(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = gc::log_out(&self.paths.login) {
            self.say(format!("Couldn't log out: {e:#}"), cx);
        }
        self.reread_login(cx);
    }

    fn ask_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(config) = self.save_or_say(cx) else { return };
        let account = config.account_name;
        if account.is_empty() || local::is_steamid64(&account) {
            if !account.is_empty() {
                self.say("Steam doesn't remember that account on this computer: type its login name instead", cx);
            }
            return self.account.focus_handle(cx).focus(window, cx);
        }
        let about = format!(
            "As {account}. The password goes to Steam only and isn't stored. Steam may then ask you to approve the \
             login in its mobile app or to type a Steam Guard code."
        );
        let steam = cx.weak_entity();
        ask("Log In to Steam", about, "Password", true, window, cx, move |password, window, cx| {
            let Some(password) = password else { return };
            let _ = steam.update(cx, |steam, cx| steam.log_in(account.clone(), password, window, cx));
        });
    }

    fn log_in(&mut self, account: String, password: String, window: &mut Window, cx: &mut Context<Self>) {
        (self.logging_in, self.login_error) = (true, None);
        cx.notify();
        let (codes, receiver) = gc::code_channel();
        // Held until the login ends or is cancelled, even if the page closes.
        let codes = Rc::new(RefCell::new(Some(codes)));
        let (want, mut wanted) = futures::channel::mpsc::unbounded();
        let files = LoginFiles { token: self.paths.login.token.clone(), guard: self.paths.login.guard.clone() };
        let result = background(cx, move || {
            gc::log_in(&account, &password, &files, receiver, move |kind| {
                let _ = want.unbounded_send(kind);
            })
        });
        let state = self.state.clone();
        cx.spawn_in(window, async move |steam, cx| {
            let asking: Rc<RefCell<Option<DialogId>>> = Rc::default();
            // Ends when the login does and lets go of the sender.
            while let Some(kind) = wanted.next().await {
                let _ = cx.update(|window, cx| {
                    let id = ask_code(kind, codes.clone(), window, cx);
                    asking.replace(Some(id));
                });
            }
            let result = result.await;
            codes.take();
            if let Some(id) = asking.take() {
                let _ = cx.update(|window, cx| window.close_dialog_by_id(id, cx));
            }
            let shown = steam.update(cx, |steam, cx| {
                steam.logging_in = false;
                steam.reread_login(cx);
                match result {
                    Ok(_) => steam.say("Logged in to Steam", cx),
                    Err(e) => steam.login_error = Some(format!("Couldn't log in: {}", e.0).into()),
                }
            });
            if shown.is_err() {
                // The page was closed meanwhile: the others still follow.
                state.update(cx, |state, cx| state.follow_account(cx));
            }
        })
        .detach();
    }

    /// Ask the Steam Web API whether it accepts the settings. True if so.
    pub fn check(&mut self, cx: &mut Context<Self>) -> Task<bool> {
        let config = match self.save(cx).context("Not saved") {
            Ok(config) => config,
            Err(e) => {
                self.checked = Checked::Said(Err(format!("{e:#}").into()));
                cx.notify();
                return Task::ready(false);
            }
        };
        self.checked = Checked::Asking;
        cx.notify();
        let asked = background(cx, move || cs2_fetch::check(&config, local::my_steamid()));
        cx.spawn(async move |steam, cx| {
            let said = match asked.await {
                Ok(more) if *more => Ok("Steam accepts these settings, and there are matches after that share code."),
                Ok(_) => Ok("Steam accepts these settings."),
                Err(e) => Err(e.0),
            };
            let accepted = said.is_ok();
            let _ = steam.update(cx, |steam, cx| {
                steam.checked = Checked::Said(said);
                cx.notify();
            });
            accepted
        })
    }

    /// Why Steam doesn't accept the settings.
    pub fn rejected(&self) -> Option<SharedString> {
        match &self.checked {
            Checked::Said(Err(why)) => Some(why.clone()),
            _ => None,
        }
    }

    // ------------------------------------------------------------ the rows

    fn login_row(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.logging_in {
            let about = "If you use the Steam Guard mobile app, approve the login there.";
            return ui::working("Logging in…", Some(about.into()), cx);
        }
        let account = self.account_name(cx);
        let log_in = |label: &'static str, primary: bool| {
            let button = Button::new("log-in").small().label(label);
            if primary { button.primary() } else { button.outline() }
        };
        let (title, about, button) = match &self.login {
            Some(saved) if saved.account_name == account && expired(saved) => {
                let about = "Sync can't fetch new matches until you log in again.".to_string();
                (format!("The login as {account} has expired"), about, log_in("Log In", true))
            }
            Some(saved) if saved.account_name == account => {
                let mut until = match saved.expires {
                    Some(at) => format!("Until {}", ui::date(at)),
                    None => "Saved on this computer".into(),
                };
                if let Some(id) = saved.steam_id {
                    until.push_str(&format!(" · SteamID64 {id}"));
                }
                (format!("Logged in as {account}"), until, log_in("Log Out", false))
            }
            _ => {
                let about = if account.is_empty() {
                    "Fill in your Steam login name, then log in."
                } else {
                    "Sync can't fetch new matches until you log in."
                };
                ("Not logged in".into(), about.into(), log_in("Log In", true))
            }
        };
        let about = self.login_error.clone().unwrap_or(about.into());
        let button = button.on_click(cx.listener(|steam, _, window, cx| {
            if steam.logged_in(cx) { steam.log_out(cx) } else { steam.ask_password(window, cx) }
        }));
        ui::row(title, Some(about), button, cx)
    }

    /// The login name and the login, under `title`.
    pub fn login_group(&self, title: &'static str, cx: &mut Context<Self>) -> Div {
        const NAME: &str = "Steam login name or SteamID64";
        let name = ui::field(NAME, Input::new(&self.account).aria_label(NAME), None, cx);
        let login = self.login_row(cx);
        ui::group(title, Some(WHY_LOG_IN.into()), ui::boxed([name, login], cx), cx)
    }

    pub fn api_key_row(&self, cx: &App) -> AnyElement {
        const NAME: &str = "Steam Web API key";
        let input = Input::new(&self.api_key).mask_toggle().aria_label(NAME);
        ui::field(NAME, input, Some(link("key-page", API_KEY_PAGE, "Get a key on steamcommunity.com")), cx)
    }

    pub fn code_rows(&self, cx: &App) -> [AnyElement; 2] {
        const AUTH: &str = "Match history authentication code";
        const SHARE: &str = "Share code of a recent match";
        let create = link("code-page", MATCH_HISTORY_PAGE, "Create the code on Steam's match history page");
        let copy = link("share-page", MATCH_HISTORY_PAGE, "Copy one from Steam's match history page");
        [
            ui::field(AUTH, Input::new(&self.auth_code).aria_label(AUTH), Some(create), cx),
            ui::field(SHARE, Input::new(&self.share_code).aria_label(SHARE), Some(copy), cx),
        ]
    }

    /// Whose matches to show, when that isn't the account logged in with.
    pub fn other_account_group(&self, cx: &App) -> Div {
        const NAME: &str = "SteamID64 or login name of the account you play on (optional)";
        let row = ui::field(NAME, Input::new(&self.steam_id).aria_label(NAME), None, cx);
        ui::group("Show another account's matches", Some(WHOSE_MATCHES.into()), ui::boxed([row], cx), cx)
    }

    /// The settings finding new matches needs, and their check.
    pub fn history_group(&self, cx: &mut Context<Self>) -> Div {
        let about = "How Sync finds your new matches. The key, the authentication code and a share code come from the \
                     pages behind the link buttons.";
        let said: SharedString = match &self.checked {
            Checked::NotYet => "Asks the Steam Web API whether it accepts these settings".into(),
            Checked::Asking => "Asking Steam…".into(),
            Checked::Said(Ok(said)) => (*said).into(),
            Checked::Said(Err(why)) => why.clone(),
        };
        let button = Button::new("check")
            .outline()
            .small()
            .label("Check")
            .loading(self.checking())
            .disabled(self.checking())
            .on_click(cx.listener(|steam, _, _, cx| steam.check(cx).detach()));
        let mut rows = vec![self.api_key_row(cx)];
        rows.extend(self.code_rows(cx));
        rows.push(ui::row("Check with Steam", Some(said), button, cx));
        ui::group("Match history", Some(about.into()), ui::boxed(rows, cx), cx)
    }
}

/// Whether a saved login is past the time its token says it works until.
fn expired(saved: &SavedLoginInfo) -> bool {
    saved.expires.is_some_and(|at| cs2_view::data::now().is_ok_and(|now| at < now))
}

fn link(id: &'static str, url: &'static str, about: &'static str) -> AnyElement {
    Button::new(id).ghost().icon(Lucide::ExternalLink).tooltip(about).on_click(move |_, _, cx| cx.open_url(url)).into_any_element()
}

/// Ask for the Steam Guard code; cancelling cancels the login.
fn ask_code(kind: CodeWanted, codes: Rc<RefCell<Option<CodeSender>>>, window: &mut Window, cx: &mut App) -> DialogId {
    let about = match kind {
        CodeWanted::App => "Approve the login in the Steam mobile app, or type the code it shows.",
        CodeWanted::Email => "Steam emailed a code to your account's address. Type it here.",
    };
    ask("Confirm the Login", about.into(), "Steam Guard code", false, window, cx, move |code, _, _| match code {
        Some(code) => {
            if let Some(codes) = codes.borrow().as_ref() {
                codes.send(&code);
            }
        }
        // No code: the login stops.
        None => drop(codes.take()),
    })
}

/// A dialog asking for one line of text, hidden if it is a `secret`.
/// `answer` gets it, or `None` when the dialog is cancelled.
fn ask(
    title: &'static str,
    about: String,
    name: &'static str,
    secret: bool,
    window: &mut Window,
    cx: &mut App,
    answer: impl Fn(Option<String>, &mut Window, &mut App) + 'static,
) -> DialogId {
    let input = cx.new(|cx| InputState::new(window, cx).masked(secret));
    let answer = Rc::new(answer);
    // Takes the text out of the field as it answers.
    let ok = {
        let (input, answer) = (input.clone(), answer.clone());
        move |window: &mut Window, cx: &mut App| {
            let typed = input.read(cx).value().to_string();
            if typed.trim().is_empty() {
                return false;
            }
            input.update(cx, |input, cx| input.set_value("", window, cx));
            answer(Some(typed), window, cx);
            true
        }
    };
    let ok = Rc::new(ok);
    let first = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            input.focus_handle(cx).focus(window, cx);
        }
        let (enter, click) = (ok.clone(), ok.clone());
        let (cancel, close) = (answer.clone(), answer.clone());
        let footer = DialogFooter::new()
            .child(Button::new("cancel").outline().label("Cancel").on_click(move |_, window, cx| {
                window.close_dialog(cx);
                cancel(None, window, cx);
            }))
            .child(Button::new("ok").primary().label("Log In").on_click(move |_, window, cx| {
                if click(window, cx) {
                    window.close_dialog(cx);
                }
            }));
        let buttons = DialogButtonProps::default().on_ok(move |_, window, cx| enter(window, cx)).on_cancel(move |_, window, cx| {
            close(None, window, cx);
            true
        });
        let mut field = Input::new(&input).aria_label(name);
        if secret {
            field = field.mask_toggle();
        }
        dialog
            .title(title)
            .w(px(440.))
            .overlay_closable(false)
            .button_props(buttons)
            .child(v_flex().gap_3().child(ui::dim(about.clone(), cx)).child(ui::caption(name, cx)).child(field))
            .footer(footer)
    })
}
