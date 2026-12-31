//! The "Film" group on the match page: makes a one-minute film of one player's
//! match (see `films.rs`), and opens the one made before.

use std::path::PathBuf;

use cs2_analysis::PlayerReport;
use cs2_cli::local;
use cs2_view::format::{file_time, map_name};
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
/// Cisco's licence asks for the first where its encoder is used, and to show the second.
const ENCODER: &str = "OpenH264 Video Codec provided by Cisco Systems, Inc.";
const ENCODER_LICENCE: &str = "https://www.openh264.org/BINARY_LICENSE.txt";

pub struct MatchFilm {
    state: Entity<State>,
    steamid: u64,
    map: String,
    demo: Option<PathBuf>,
    /// The files of the film in 16:9 and in 9:16.
    files: [PathBuf; 2],
    /// Which of them are there.
    made: [bool; 2],
    /// 9:16 is picked.
    tall: bool,
    /// The voice is still to be downloaded.
    first: bool,
    _changes: Subscription,
}

impl MatchFilm {
    /// `names` are those of the film's files in 16:9 and in 9:16.
    pub fn new(state: Entity<State>, steamid: u64, map: String, demo: Option<PathBuf>, names: [String; 2], cx: &mut Context<Self>) -> Self {
        let changes = cx.observe(&state, |film, _, cx| {
            film.look();
            cx.notify();
        });
        let dir = local::films_dir().unwrap_or_default();
        let files = names.map(|name| dir.join(name));
        let making = state.read(cx).films.making.as_ref().map(|making| making.out.clone());
        let mut film = MatchFilm { state, steamid, map, demo, files, made: [false; 2], tall: false, first: false, _changes: changes };
        film.look();
        film.tall = making.as_ref() == Some(&film.files[1]) || (film.made == [false, true] && making.as_ref() != Some(&film.files[0]));
        film
    }

    /// See which files are there.
    fn look(&mut self) {
        self.made = [0, 1].map(|i| self.files[i].is_file());
        self.first = local::film_dir().is_ok_and(|dir| local::folder_size(&voice_dir(&dir)) < VOICE_BYTES);
    }

    fn file(&self) -> &PathBuf {
        &self.files[usize::from(self.tall)]
    }

    fn make(&mut self, cx: &mut Context<Self>) {
        let Some(demo) = self.demo.clone() else { return };
        let order = Order { demo, map: self.map.clone(), steamid: self.steamid, tall: self.tall, out: self.file().clone() };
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

    /// What there is to do: the choice of its shape, and the buttons.
    fn actions(&self, cx: &mut Context<Self>) -> Div {
        let shapes = [("16:9", false), ("9:16", true)];
        let shape = ui::segments("film-shape", shapes, self.tall, |film: &mut Self, tall, cx| {
            film.tall = tall;
            cx.notify();
        }, cx);
        let busy = self.state.read(cx).films.making.is_some();
        let made = self.made[usize::from(self.tall)];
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
        let show = made.then(|| {
            Button::new("show-film")
                .outline()
                .small()
                .icon(Lucide::FolderOpen)
                .label("Show in Folder")
                .on_click(cx.listener(|film, _, _, cx| film.with_file(|cx, file| cx.reveal_path(file), cx)))
        });
        h_flex().flex_wrap().gap_2().child(shape).children(open).children(show).child(make)
    }

    /// The film being made, if it is this match's.
    fn working(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let making = self.state.read(cx).films.making.as_ref().filter(|making| self.files.contains(&making.out))?;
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
            let (title, about) = if self.made[usize::from(self.tall)] {
                let name = self.file().file_name().unwrap_or_default().to_string_lossy().into_owned();
                ("The film is ready", name)
            } else {
                let about = if self.demo.is_none() {
                    "This match's demo is no longer saved, and the film is made from it."
                } else if busy {
                    "Another film is being made. This one can follow it."
                } else if self.first {
                    "A coach talks through both. Making it takes some minutes. The first film downloads the voice and a video encoder, 66 MB in all."
                } else {
                    "A coach talks through both. Making it takes some minutes."
                };
                ("One minute in 3D: the best round and the most costly mistake", about.into())
            };
            let text = v_flex().text_sm().child(title).child(ui::caption(about, cx));
            rows.push(v_flex().px_4().py_3().gap_3().child(text).child(self.actions(cx)).into_any_element());
        }
        let about = "Made on this computer: nothing about the match is uploaded. The coach's voice is made by a computer.";
        let licence = Button::new("encoder-licence").link().xsmall().label("Its licence").on_click(|_, _, cx| cx.open_url(ENCODER_LICENCE));
        ui::group("Film", Some(about.into()), ui::boxed(rows, cx), cx)
            .child(h_flex().flex_wrap().gap_1().child(ui::caption(ENCODER, cx)).child(licence))
    }
}

/// The name of the file of `r`'s film, one of the match's `players`.
pub fn file_name(map: &str, played_at: i64, r: &PlayerReport, players: &[PlayerReport], tall: bool) -> String {
    let clean = |name: &str| -> String {
        // What Windows doesn't allow in a file's name.
        name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect()
    };
    let mut player = clean(&r.name);
    if players.iter().any(|p| p.steamid != r.steamid && clean(&p.name) == player) {
        player = format!("{player} {:04}", r.steamid % 10_000);
    }
    let shape = if tall { "9x16" } else { "16x9" };
    format!("{} {} {player} {shape}.mp4", map_name(map), file_time(played_at))
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    fn player(steamid: u64, name: &str) -> PlayerReport {
        PlayerReport {
            steamid,
            name: name.into(),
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
    fn a_films_file_has_a_name_every_system_takes() {
        let players = [player(1, "a/b:c?"), player(76_561_190_000_001_234, "a_b_c_"), player(3, "d")];
        let name = |i: usize, tall| file_name("de_mirage", 1_700_000_000, &players[i], &players, tall);
        assert!(name(2, false).starts_with("Mirage 2023-11-1") && name(2, false).ends_with(" d 16x9.mp4"));
        assert!(name(2, true).ends_with(" d 9x16.mp4"));
        // Two players never share a film.
        assert!(name(0, false).ends_with(" a_b_c_ 0001 16x9.mp4"));
        assert!(name(1, false).ends_with(" a_b_c_ 1234 16x9.mp4"));
    }
}
