//! The "Film" group on the match page: makes a one-minute film of one player's
//! match (see `films.rs`), and opens the one made before.

use std::path::PathBuf;

use cs2_analysis::PlayerReport;
use cs2_cli::local;
use cs2_view::format::{file_time, map_name};
use cs2_view::settings::FilmShow as Show;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;

use crate::assets::Lucide;
use crate::films::{Order, voice_dir};
use crate::prelude::*;
use crate::state::{State, toast};
use crate::ui;

/// How much the voice's files take up; `cs2_film::voice` has the list.
const VOICE_BYTES: u64 = 65_051_089;

/// A film that can be made of the match.
struct Film {
    show: Show,
    /// 9:16 instead of 16:9.
    tall: bool,
    file: PathBuf,
    /// The file is there.
    made: bool,
}

pub struct MatchFilm {
    state: Entity<State>,
    steamid: u64,
    map: String,
    demo: Option<PathBuf>,
    /// Each that can be made: every choice in both shapes.
    films: Vec<Film>,
    /// What the film is to be about.
    show: Show,
    /// 9:16 is picked.
    tall: bool,
    /// The voice is still to be downloaded.
    first: bool,
    _changes: Subscription,
}

impl MatchFilm {
    /// `name` gives the name of a film's file, `true` for 9:16.
    pub fn new(state: Entity<State>, steamid: u64, map: String, demo: Option<PathBuf>, name: impl Fn(Show, bool) -> String, cx: &mut Context<Self>) -> Self {
        let changes = cx.observe(&state, |film, _, cx| {
            film.look();
            cx.notify();
        });
        let making = state.read(cx).films.making.as_ref().map(|making| making.out.clone());
        let show = state.read(cx).settings.film_show;
        let mut film = MatchFilm { state, steamid, map, demo, films: every(name), show, tall: false, first: false, _changes: changes };
        film.look();
        // The one being made, or else one that is there, sooner of what was picked last.
        let made = || film.films.iter().filter(|f| f.made);
        let found = film.films.iter().find(|f| making.as_ref() == Some(&f.file)).or_else(|| made().find(|f| f.show == show)).or_else(|| made().next());
        (film.show, film.tall) = found.map_or((show, false), |f| (f.show, f.tall));
        film
    }

    /// The match was read again: what is picked stays so.
    pub fn renew(&mut self, demo: Option<PathBuf>, name: impl Fn(Show, bool) -> String, cx: &mut Context<Self>) {
        (self.demo, self.films) = (demo, every(name));
        self.look();
        cx.notify();
    }

    /// See which files are there.
    fn look(&mut self) {
        self.films.iter_mut().for_each(|film| film.made = film.file.is_file());
        self.first = local::film_dir().is_ok_and(|dir| local::folder_size(&voice_dir(&dir)) < VOICE_BYTES);
    }

    /// The film picked.
    fn picked(&self) -> &Film {
        self.films.iter().find(|f| (f.show, f.tall) == (self.show, self.tall)).expect("every choice is in the list")
    }

    fn file(&self) -> &PathBuf {
        &self.picked().file
    }

    fn make(&mut self, cx: &mut Context<Self>) {
        let Some(demo) = self.demo.clone() else { return };
        let order = Order { demo, map: self.map.clone(), steamid: self.steamid, show: self.show, tall: self.tall, out: self.file().clone() };
        self.state.update(cx, |state, cx| state.make_film(order, cx));
    }

    /// Do something with the film, which may have been moved or deleted since.
    fn with_file(&mut self, act: fn(&App, &std::path::Path), cx: &mut Context<Self>) {
        self.look();
        cx.notify();
        if self.file().is_file() {
            act(cx, self.file());
        } else {
            toast(&self.state, format!("The film is no longer there: {}", self.file().display()), cx);
        }
    }

    /// What there is to do: the choice of what it shows and its shape, and the buttons.
    fn actions(&self, cx: &mut Context<Self>) -> Div {
        let shows = [("Mistakes", Show::Mistakes), ("Good Rounds", Show::Good), ("Both", Show::Both)];
        let show = ui::segments("film-show", shows, self.show, |film: &mut Self, show, cx| {
            film.show = show;
            film.state.update(cx, |state, _| state.remember(|settings| settings.film_show = show));
            cx.notify();
        }, cx);
        let shapes = [("16:9", false), ("9:16", true)];
        let shape = ui::segments("film-shape", shapes, self.tall, |film: &mut Self, tall, cx| {
            film.tall = tall;
            cx.notify();
        }, cx);
        let busy = self.state.read(cx).films.making.is_some();
        let made = self.picked().made;
        let make = Button::new("make-film")
            .small()
            .map(|b| if made { b.ghost().icon(Lucide::RefreshCw).label("Make Again") } else { b.primary().icon(Lucide::Play).label("Make Film") })
            .disabled(busy || self.demo.is_none())
            .on_click(cx.listener(|film, _, _, cx| film.make(cx)));
        let open = made.then(|| {
            Button::new("open-film")
                .primary()
                .small()
                .icon(Lucide::Play)
                .label("Open")
                .on_click(cx.listener(|film, _, _, cx| film.with_file(|cx, file| cx.open_with_system(file), cx)))
        });
        let folder = made.then(|| {
            Button::new("show-film")
                .outline()
                .small()
                .icon(Lucide::FolderOpen)
                .label("Show in Folder")
                .on_click(cx.listener(|film, _, _, cx| film.with_file(|cx, file| cx.reveal_path(file), cx)))
        });
        h_flex().flex_wrap().gap_2().child(show).child(shape).children(open).children(folder).child(make)
    }

    /// The film being made, if it is this match's.
    fn working(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let making = self.state.read(cx).films.making.as_ref().filter(|making| self.films.iter().any(|film| film.file == making.out))?;
        let (step, share, cancelled) = (making.step.clone(), 100.0 * making.share, making.cancelled);
        let cancel = Button::new("cancel-film")
            .outline()
            .small()
            .label("Cancel")
            .disabled(cancelled)
            .on_click(cx.listener(|film, _, _, cx| film.state.update(cx, |state, cx| state.cancel_film(cx))));
        let end = h_flex()
            .gap_3()
            .child(ui::caption(format!("{share:.0}%"), cx).font_features(ui::tnum()))
            .child(div().w(px(120.)).child(Progress::new("film").value(share).accessibility_label("Making the film")))
            .child(cancel);
        Some(ui::row(step, Some("You can go on using the app, but closing it stops the film.".into()), end, cx))
    }
}

impl Render for MatchFilm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = Vec::new();
        if let Some(working) = self.working(cx) {
            rows.push(working);
        } else {
            let failed = self.state.read(cx).films.failed.as_ref().filter(|(out, _)| out == self.file());
            rows.extend(failed.map(|(_, why)| ui::warning("Couldn't make the film", why.clone(), cx)));
            let busy = self.state.read(cx).films.making.is_some();
            let (title, about) = if self.picked().made {
                let name = self.file().file_name().unwrap_or_default().to_string_lossy().into_owned();
                ("The film is ready", name)
            } else {
                let title = match self.show {
                    Show::Mistakes => "One minute in 3D: the mistakes that cost you most",
                    Show::Good => "One minute in 3D: your two best rounds",
                    Show::Both => "One minute in 3D: the best round and the most costly mistake",
                };
                let more = match self.show {
                    Show::Mistakes => "With fewer than two clear ones, it ends on your best round. ",
                    Show::Good => "",
                    Show::Both => "Without a clear mistake, it shows another good round. ",
                };
                let about = if self.demo.is_none() {
                    "This match's demo is no longer saved, and the film is made from it."
                } else if busy {
                    "Another film is being made. This one can follow it."
                } else if self.first {
                    "A coach talks you through it. Making it takes some minutes. The first film downloads the voice, 65 MB."
                } else {
                    "A coach talks you through it. Making it takes some minutes."
                };
                (title, format!("{more}{about}"))
            };
            let text = v_flex().text_sm().child(title).child(ui::caption(about, cx));
            rows.push(v_flex().px_4().py_3().gap_3().child(text).child(self.actions(cx)).into_any_element());
        }
        let about = "Made on this computer: nothing about the match is uploaded. The coach's voice is made by a computer.";
        ui::group("Film", Some(about.into()), ui::boxed(rows, cx), cx)
    }
}

/// Every film that can be made, by the `name` of its file.
fn every(name: impl Fn(Show, bool) -> String) -> Vec<Film> {
    let dir = local::films_dir().unwrap_or_default();
    let choices = [Show::Mistakes, Show::Good, Show::Both].into_iter().flat_map(|show| [(show, false), (show, true)]);
    choices.map(|(show, tall)| Film { show, tall, file: dir.join(name(show, tall)), made: false }).collect()
}

/// The name of the file of a player's film, one of the match's `players`. It
/// goes where the film goes, so nobody is named: `me` has no mark, and the
/// others have a number.
pub fn file_name(map: &str, played_at: i64, steamid: u64, me: Option<u64>, players: &[PlayerReport], show: Show, tall: bool) -> String {
    let number = 1 + players.iter().filter(|p| p.steamid < steamid).count();
    let player = if me == Some(steamid) { String::new() } else { format!(" player {number}") };
    let shape = if tall { "9x16" } else { "16x9" };
    let about = match show {
        Show::Mistakes => " mistakes",
        Show::Good => " good rounds",
        Show::Both => "",
    };
    format!("{} {}{player}{about} {shape}.webm", map_name(map), file_time(played_at))
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    fn player(steamid: u64) -> PlayerReport {
        PlayerReport {
            steamid,
            name: "someone".into(),
            rounds_won: 0,
            rounds_lost: 0,
            result: cs2_analysis::MatchResult::Tie,
            stats: Default::default(),
            metrics: Default::default(),
            insights: Vec::new(),
            rank: None,
            crosshair: None,
        }
    }

    #[test]
    fn a_films_file_names_nobody() {
        let players = [player(30), player(10), player(20)];
        let named = |steamid, show, tall| file_name("de_mirage", 1_700_000_000, steamid, Some(10), &players, show, tall);
        let name = |steamid, tall| named(steamid, Show::Both, tall);
        assert!(name(10, false).starts_with("Mirage 2023-11-1"));
        assert!(!name(10, false).contains("player") && name(10, false).ends_with(" 16x9.webm"));
        assert!(name(20, true).ends_with(" player 2 9x16.webm"));
        assert!(name(30, false).ends_with(" player 3 16x9.webm"));
        assert!(named(10, Show::Mistakes, false).ends_with(" mistakes 16x9.webm"));
        assert!(named(20, Show::Good, true).ends_with(" player 2 good rounds 9x16.webm"));
    }
}
