//! What is over the room: the player's crosshair, and the text.

use std::mem::{Discriminant, discriminant};

use bevy::prelude::*;
use cs2_analysis::crosshair::{Crosshair, Drawing, Outline, Rect as Part, Shape};
use cs2_analysis::hand::keys::{Event, LATE_MS};
use cs2_analysis::weapons::ACCURATE_SHARE;
use cs2_drills::{Drill, Number, SPRAYS, Session, finder, trimmed};

use crate::room::FOV;
use crate::screen::{self, Eye};
use crate::{Ended, Stage, Trainer};

/// The crosshair of someone whose own isn't known: a small green cross.
const PLAIN: Crosshair = Crosshair {
    screen_height: 1080,
    style: 4,
    follow_recoil: false,
    center_dot: false,
    t_style: false,
    color: [0, 255, 0, 255],
    outline_color: [0, 0, 0, 255],
    outline: Outline::Full,
    thickness: 2,
    gap: 3,
    length: 6,
};

/// What the crosshair's parts are in: it moves as one with the recoil.
#[derive(Component)]
pub struct Sight;

/// The middle of the picture, where the mouse points, for a crosshair that leaves it.
#[derive(Component)]
pub struct Middle;

/// The text in the middle and its background, and the line at the top.
#[derive(Component)]
pub struct Card;
#[derive(Component)]
pub struct Title;
#[derive(Component)]
pub struct Words;
#[derive(Component)]
pub struct Top;

/// The bar that shows how fast the player runs, and what is filled of it.
#[derive(Component)]
pub struct Speed;
#[derive(Component)]
pub struct Filled;

fn size(share: f32) -> TextFont {
    TextFont { font_size: FontSize::Vh(share), ..default() }
}

pub fn build(eye: Res<Eye>, mut fonts: ResMut<Assets<Font>>, mut commands: Commands) -> Result {
    // What text is written in unless it says otherwise.
    fonts.insert(AssetId::default(), Font::from_bytes(include_bytes!("../../desktop/assets/fonts/NotoSans-Regular.ttf").to_vec()))?;
    let whole = || Node { position_type: PositionType::Absolute, width: percent(100), height: percent(100), ..default() };
    // In the game's picture, so that it is stretched with it, as in the game.
    commands.spawn((Sight, whole(), UiTargetCamera(eye.0)));
    let middle = Node { justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..whole() };
    let dot = (Node { width: vh(0.4), height: vh(0.4), ..default() }, BackgroundColor(Color::WHITE));
    commands.spawn((Middle, middle.clone(), Visibility::Hidden, UiTargetCamera(eye.0))).with_child(dot);
    let top = Node { justify_content: JustifyContent::Center, padding: UiRect::top(vh(3)), ..whole() };
    commands.spawn(top).with_child((Top, Text::default(), size(2.2), TextLayout::justify(Justify::Center)));
    let bottom = Node { justify_content: JustifyContent::Center, align_items: AlignItems::End, padding: UiRect::bottom(vh(6)), ..whole() };
    commands.spawn((Speed, bottom, Visibility::Hidden)).with_children(|bottom| {
        let bar = Node { width: vh(36), height: vh(1.2), ..default() };
        bottom.spawn((bar, BackgroundColor(Color::srgba(0.05, 0.06, 0.08, 0.7)))).with_children(|bar| {
            bar.spawn((Filled, Node { width: percent(0), height: percent(100), ..default() }, BackgroundColor(SLOW)));
            // Up to here the gun shoots straight.
            let edge = percent(100.0 * ACCURATE_SHARE as f32);
            let line = Node { position_type: PositionType::Absolute, left: edge, top: vh(-0.4), width: vh(0.3), height: vh(2.0), ..default() };
            bar.spawn((line, BackgroundColor(Color::WHITE)));
        });
    });
    commands.spawn((Card, middle)).with_children(|middle| {
        let card = Node { flex_direction: FlexDirection::Column, row_gap: vh(2), padding: UiRect::all(vh(4)), max_width: vh(100), ..default() };
        middle.spawn((card, BackgroundColor(Color::srgba(0.05, 0.06, 0.08, 0.92)))).with_children(|card| {
            card.spawn((Title, Text::default(), size(4.0)));
            card.spawn((Words, Text::default(), size(2.2), TextColor(Color::srgb(0.85, 0.87, 0.9))));
        });
    });
    Ok(())
}

/// Draw the crosshair in the middle of the picture, as large as the game
/// draws it there, and move it with the recoil if the player has it so.
pub fn crosshair(
    trainer: Res<Trainer>,
    window: Single<&Window>,
    sight: Single<(Entity, &mut Node, &mut Visibility), With<Sight>>,
    mut middle: Single<&mut Visibility, (With<Middle>, Without<Sight>)>,
    mut commands: Commands,
    mut drawn: Local<Option<Vec2>>,
) {
    let (entity, mut node, mut visibility) = sight.into_inner();
    let code = trainer.crosshair.as_ref().unwrap_or(&PLAIN);
    let shows = if trainer.running() { Visibility::Inherited } else { Visibility::Hidden };
    visibility.set_if_neq(shows);
    let leaves = code.follow_recoil && trainer.setup.drill.sprays();
    middle.set_if_neq(if leaves { shows } else { Visibility::Hidden });
    let area = screen::size(&trainer.setup.graphics, &window);
    if drawn.replace(area) != Some(area) {
        commands.entity(entity).despawn_children().with_children(|sight| {
            for (node, color) in parts(code, area) {
                // A ring has no inside; anything else is all inside.
                if node.border == UiRect::DEFAULT {
                    sight.spawn((node, BackgroundColor(color)));
                } else {
                    sight.spawn((node, BorderColor::all(color)));
                }
            }
        });
    }
    // To where a bullet would go now, seen from the picture's middle.
    let (goes, middle) = (trainer.session.view(), trainer.session.camera());
    let [up, left] = trainer.session.push();
    let off = [goes.pitch + up - middle.pitch, goes.yaw + left - middle.yaw];
    let [x, y] = moved(if code.follow_recoil { off } else { [0.0; 2] }, area.y);
    if (node.left, node.top) != (px(x), px(y)) {
        (node.left, node.top) = (px(x), px(y));
    }
}

/// Slow enough to shoot straight, and too fast.
const SLOW: Color = Color::srgb(0.36, 0.8, 0.45);
const FAST: Color = Color::srgb(0.95, 0.55, 0.25);

/// Show how fast the player runs.
pub fn speed(trainer: Res<Trainer>, mut bar: Single<&mut Visibility, With<Speed>>, filled: Single<(&mut Node, &mut BackgroundColor), With<Filled>>) {
    let speed = trainer.session.speed().filter(|_| trainer.running());
    bar.set_if_neq(if speed.is_some() { Visibility::Inherited } else { Visibility::Hidden });
    let Some(speed) = speed else { return };
    let (mut node, mut color) = filled.into_inner();
    let width = percent((100.0 * speed.min(1.0)) as f32);
    if node.width != width {
        node.width = width;
        color.set_if_neq(BackgroundColor(if speed > ACCURATE_SHARE { FAST } else { SLOW }));
    }
}

/// How many pixels right and down something this many degrees below and left
/// of the middle is, in a picture this high.
fn moved([below, left]: [f64; 2], height: f32) -> [f32; 2] {
    let depth = height / 2.0 / (FOV / 2.0).to_radians().tan();
    let pixels = |degrees: f64| (degrees.to_radians().tan() as f32 * depth).round();
    // Not the -0 of no kick at all.
    [-pixels(left) + 0.0, pixels(below)]
}

/// The boxes and rings a crosshair is made of, in the order they are drawn.
fn parts(code: &Crosshair, area: Vec2) -> Vec<(Node, Color)> {
    let drawing = Drawing::of(code, (area.x / 2.0).floor().into(), (area.y / 2.0).floor().into(), f64::from(area.y) / 1080.0);
    let color = |[r, g, b, a]: [u8; 4]| Color::srgba_u8(r, g, b, a);
    let (inner, edge) = (color(code.color), color(code.outline_color));
    let at = |(x, y, w, h): Part| Node {
        position_type: PositionType::Absolute,
        left: px(x as f32),
        top: px(y as f32),
        width: px(w as f32),
        height: px(h as f32),
        ..default()
    };
    let wider = |(x, y, w, h): Part, by: f64| (x - by, y - by, w + 2.0 * by, h + 2.0 * by);
    let mut parts = Vec::new();
    if let Some(((x, y), radius, shape)) = drawing.ring {
        let r = radius + drawing.thick / 2.0;
        let ring = |by: f64| Node {
            border: UiRect::all(px((drawing.thick + 2.0 * by) as f32)),
            border_radius: if shape == Shape::Circle { BorderRadius::MAX } else { BorderRadius::ZERO },
            ..at(wider((x - r, y - r, 2.0 * r, 2.0 * r), by))
        };
        if drawing.outline > 0.0 {
            parts.push((ring(drawing.outline), edge));
        }
        parts.push((ring(0.0), inner));
    }
    if drawing.outline > 0.0 {
        parts.extend(drawing.rects.iter().map(|&rect| (at(wider(rect, drawing.outline)), edge)));
    }
    parts.extend(drawing.rects.iter().map(|&rect| (at(rect), inner)));
    parts
}

/// Write the texts that changed.
pub fn text(
    trainer: Res<Trainer>,
    mut card: Single<&mut Visibility, With<Card>>,
    mut title: Single<&mut Text, (With<Title>, Without<Words>, Without<Top>)>,
    mut words: Single<&mut Text, (With<Words>, Without<Top>)>,
    mut top: Single<&mut Text, With<Top>>,
    mut written: Local<Option<Discriminant<Stage>>>,
) {
    let shows = if trainer.running() { Visibility::Hidden } else { Visibility::Inherited };
    card.set_if_neq(shows);
    if trainer.running() {
        *written = None;
        let playlist = &trainer.setup.playlist;
        let place = if playlist.is_empty() { String::new() } else { format!("Drill {} of {}    ", trainer.place + 1, playlist.len()) };
        top.set_if_neq(Text(place + &progress(&trainer.session)));
        return;
    }
    // Between runs it stays as it is, and a result takes a while to put together.
    let stage = discriminant(&trainer.stage);
    if written.replace(stage) == Some(stage) {
        return;
    }
    let (heading, about) = match &trainer.stage {
        Stage::Ready | Stage::Running => (trainer.setup.drill.title().to_string(), ready(&trainer)),
        Stage::Paused => ("Paused".into(), "Click to go on.   Esc closes the trainer. A run is only saved once it is over.".into()),
        Stage::Over(ended) => (format!("{}: done", trainer.setup.drill.title()), format!("{}\n{}", result(&trainer.session, ended), next(&trainer))),
    };
    title.set_if_neq(Text(heading));
    words.set_if_neq(Text(about));
    top.set_if_neq(Text::default());
}

/// What a click does after a run.
fn next(trainer: &Trainer) -> String {
    let place = format!("{} of {}", trainer.place + 2, trainer.setup.playlist.len());
    match trainer.coming() {
        Some(drill) if drill == trainer.setup.drill => format!("Next, {place}: the same again.\n\nClick to start it.   Esc closes the trainer."),
        Some(drill) => {
            let about = about(drill, trainer.crosshair.as_ref());
            format!("Next, {place}: {}\n{}\n{about}Click to start it.   Esc closes the trainer.", drill.title(), drill.task())
        }
        None if !trainer.setup.playlist.is_empty() => "That was the last drill. Click to play them all again.   Esc closes the trainer.".into(),
        None => "Click to go again.   Esc closes the trainer.".into(),
    }
}

fn ready(trainer: &Trainer) -> String {
    let setup = &trainer.setup;
    let sensitivity = trimmed(setup.sensitivity, 3);
    let list = match setup.playlist.len() {
        0 => String::new(),
        drills => format!("The first of {drills} drills, one after the other. Each is saved as it ends, so you can stop after any of them.\n\n"),
    };
    let (task, more) = (setup.drill.task(), about(setup.drill, trainer.crosshair.as_ref()));
    format!("{list}{task}\n{more}Sensitivity {sensitivity}\n\nClick to start.   Ctrl shoots like the left button. Esc closes the trainer, F11 leaves full screen.")
}

/// What else there is to know before a drill.
fn about(drill: Drill, crosshair: Option<&Crosshair>) -> String {
    // With "follow recoil" it shows where the bullets go, not where the mouse points.
    let crosshair = match crosshair {
        Some(code) if code.follow_recoil => "Your crosshair moves with the recoil, so follow the ring with the white dot. ",
        _ => "",
    };
    match drill {
        Drill::Spray => format!(
            "{SPRAYS} sprays. The red dots show the way to pull: start in the middle of the circle, hold the trigger and stay in the white ring as it moves. {crosshair}Dark dots are bullets that hit the circle, yellow ones missed it.\n\n"
        ),
        Drill::Fixes | Drill::Flicks => "One minute. The gun has no recoil here.\n\n".into(),
        Drill::Finder => format!(
            "{} rounds of {:.0} seconds, about {:.0} minutes. It only says at the end which round had which sensitivity. \
             Misses cost time, so don't rush. Escape pauses.\n\n",
            finder::ROUNDS,
            finder::ROUND,
            drill.minutes(),
        ),
        Drill::Strafes => "One minute. Run to the wall's bright edge: that is where the next player shows. The bar at the bottom is your speed: \
                           left of the white line the gun shoots straight, right of it a shot never hits.\n\n"
            .into(),
        Drill::Angles => "One minute. Your crosshair can already wait where the head will be. One in four crouches. The time runs from \
                          when the head shows.\n\n"
            .into(),
        Drill::Moving => "One minute. Wait for the moment they turn, or shoot as they run into your crosshair.\n\n".into(),
        Drill::Many => "One minute. The gun has no recoil here.\n\n".into(),
        Drill::Track => "One minute, with another player every ten seconds. The first moment of each is yours to find them. If you hold the trigger, it ticks while you are on the head.\n\n".into(),
    }
}

/// The line at the top during a run.
fn progress(session: &Session) -> String {
    let run = session.outcome();
    let done = match run.drill {
        Drill::Spray => return sprays(session),
        Drill::Finder => return round(session),
        Drill::Track => String::new(),
        Drill::Angles => format!("    {} of {} peeks hit", run.cleared, run.peeks),
        Drill::Fixes | Drill::Flicks | Drill::Strafes | Drill::Moving | Drill::Many => format!("    {} heads", run.cleared),
    };
    let mut lines = vec![format!("{:.0} s{done}", session.left().ceil())];
    lines.extend(session.last_hit().map(|ms| format!("Hit after {ms:.0} ms")));
    lines.extend(session.note().map(String::from).or_else(|| session.last_stop().map(stop)));
    lines.join("\n")
}

/// Which round of the finder it is.
fn round(session: &Session) -> String {
    let round = format!("Round {} of {}", session.round() + 1, finder::ROUNDS);
    let seconds = (session.left() % (finder::ROUND + finder::REST)).ceil();
    match session.resting() {
        true => format!("{round}\nAnother sensitivity: move your mouse to get a feel for it"),
        false => format!("{round}    {seconds:.0} s"),
    }
}

/// Which spray it is, and how the last one was.
fn sprays(session: &Session) -> String {
    let mut lines = vec![format!("Spray {:.0} of {SPRAYS}", (f64::from(SPRAYS) - session.left() + 1.0).min(SPRAYS.into()))];
    if let Some(note) = session.note() {
        lines.push(note.into());
    } else if let Some(sums) = session.last_spray().filter(|_| !session.is_spraying()) {
        // Between two sprays: how the last one was, and where to look at it.
        let (marks, jumps) = (session.marks(), sums.uneven());
        lines.push(format!("{} of {} bullets in the circle", marks.iter().filter(|m| m.hit).count(), marks.len()));
        if let Some(jumps) = jumps {
            lines.push(format!("Jumps {jumps:.2}° per bullet in the first ten"));
        }
        if let Some((bullet, off)) = session.furthest() {
            lines.push(format!("Bullet {bullet} landed furthest from the first: {}", way(off)));
        }
    }
    lines.join("\n")
}

/// How a shot after a run went: its timing, then that of the keys.
fn stop(shot: &Event) -> String {
    let speed = format!("{:.0}% of top speed", 100.0 * shot.speed);
    let Some(stop) = shot.stop else { return format!("Shot while still running, at {speed}") };
    let when = match stop.wait {
        Some(wait) if shot.fast() && wait <= -1.0 => format!("Shot {:.0} ms too early, at {speed}", -wait),
        Some(wait) if !shot.fast() => format!("Shot {:.0} ms after the stop", wait.max(0.0)),
        _ => format!("Shot too fast, at {speed}"),
    };
    let keys = match stop.gap {
        None => "without the opposite key".to_string(),
        Some(gap) if gap > LATE_MS => format!("opposite key {gap:.0} ms late"),
        Some(gap) if gap < -LATE_MS => format!("both keys down for {:.0} ms", -gap),
        Some(_) => "opposite key on time".into(),
    };
    format!("{when}, {keys}")
}

/// "1.2° high, 0.4° left"
fn way([left, below]: [f64; 2]) -> String {
    let up = if below > 0.0 { "low" } else { "high" };
    let side = if left > 0.0 { "left" } else { "right" };
    format!("{:.1}° {up}, {:.1}° {side}", below.abs(), left.abs())
}

/// The numbers of a run, each next to those of the runs before.
fn result(session: &Session, ended: &Ended) -> String {
    let runs = ended.before.as_deref().unwrap_or_default();
    let line = |number: Number| {
        let before = runs.iter().filter_map(|t| t.outcome.numbers().into_iter().find(|b| b.title == number.title));
        let before: Vec<Number> = before.collect();
        let best = before.iter().copied().reduce(|best, n| if n.beats(&best) { n } else { best });
        let compared = match (best, before.first()) {
            (Some(best), _) if number.beats(&best) => format!("   Your best yet! It was {}.", best.text()),
            (Some(best), Some(last)) => format!("   Last time {}, your best {}.", last.text(), best.text()),
            _ => String::new(),
        };
        format!("{}: {}{compared}", number.title, number.text())
    };
    let mut lines: Vec<String> = session.outcome().numbers().into_iter().map(line).collect();
    let rounds = [session.outcome()].into_iter().chain(runs.iter().map(|t| &t.outcome)).map(|o| (o.sensitivity, o.rounds.as_slice()));
    if let Some(found) = finder::find(rounds) {
        lines.push(String::new());
        lines.extend(found.tried.iter().map(|(sensitivity, seconds)| format!("{}: {seconds:.2} s per head", finder::short(*sensitivity))));
        lines.push(format!("\n{}", found.text()));
    }
    let frame = session.frame_ms();
    if session.outcome().drill == Drill::Strafes && frame > LATE_MS.into() {
        lines.push(format!("\nKeys are timed once a picture, here every {frame:.0} ms. V-Sync off or a lower resolution makes it finer."));
    }
    lines.push(String::new());
    lines.extend(ended.before.as_ref().err().cloned());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_drills::Setup;
    use cs2_store::Training;

    #[test]
    fn a_crosshair_is_drawn_around_the_middle() {
        let boxes = parts(&PLAIN, Vec2::new(1920.0, 1080.0));
        assert_eq!(boxes.len(), 8, "four arms and their outlines");
        assert!(boxes[..4].iter().all(|(_, color)| *color == Color::srgba_u8(0, 0, 0, 255)), "outlines go below");
        let left = |i: usize| boxes[i].0.left;
        // The hole from 957 to 963 has the middle, 960, at its middle.
        assert_eq!((left(4), left(5)), (px(963), px(951)));
        let ring = parts(&Crosshair { style: 3, ..PLAIN }, Vec2::new(1920.0, 1080.0));
        assert!(ring.len() == 2 && ring.iter().all(|(node, _)| node.border != UiRect::DEFAULT));
    }

    #[test]
    fn the_crosshair_follows_the_bullets_on_the_screen() {
        // Half the picture's height is half its field of view.
        assert_eq!(moved([f64::from(FOV) / 2.0, 0.0], 1080.0), [0.0, 540.0]);
        let [x, y] = moved([-5.0, 2.0], 1080.0);
        assert!(x < 0.0 && y < 0.0, "up and to the left");
    }

    #[test]
    fn a_playlist_says_what_comes_next() {
        let mut trainer = Trainer::new(Setup { playlist: vec![Drill::Track, Drill::Many, Drill::Many], ..Default::default() });
        assert!(ready(&trainer).starts_with("The first of 3 drills"));
        assert!(next(&trainer).starts_with("Next, 2 of 3: Many heads\nShoot the six heads"));
        trainer.go_on();
        assert!(next(&trainer).starts_with("Next, 3 of 3: the same again."));
        trainer.go_on();
        assert!(next(&trainer).starts_with("That was the last drill."));
        assert!(next(&Trainer::new(Setup::default())).starts_with("Click to go again."));
    }

    #[test]
    fn the_finder_says_what_it_found_and_not_before() {
        let setup = Setup { drill: Drill::Finder, sensitivity: 1.25, ..Default::default() };
        let mut session = Session::new(setup, 1);
        assert_eq!(progress(&session), "Round 1 of 15\nAnother sensitivity: move your mouse to get a feel for it");
        session.advance(3.0);
        assert_eq!(progress(&session), "Round 1 of 15    20 s");
        session.advance(25.9);
        assert!(progress(&session).starts_with("Round 2 of 15\n"));
        let mut outcome = session.outcome().clone();
        outcome.rounds = (0..15).map(|i| finder::Round { sensitivity: [1.0, 1.25, 1.5][i % 3], hits: 10, logs: 0.0 }).collect();
        let before = vec![Training { at: 1, outcome }];
        let said = result(&session, &Ended { at: 0.0, before: Ok(before) });
        assert!(said.contains("1: 1.00 s per head\n1.25: 1.00 s per head\n1.5: 1.00 s per head\n\nNot clear yet after one run"), "{said}");
    }

    #[test]
    fn a_stop_says_what_went_wrong() {
        let shot = |speed, wait, gap| {
            let end = cs2_analysis::hand::keys::Stop { key: 0, began: 90.0, gap, held: None, wait };
            stop(&Event { tick: 0, when: 0.0, speed, stop: Some(end) })
        };
        assert_eq!(shot(0.2, Some(34.0), Some(12.0)), "Shot 34 ms after the stop, opposite key 12 ms late");
        assert_eq!(shot(0.6, Some(-28.0), Some(0.5)), "Shot 28 ms too early, at 60% of top speed, opposite key on time");
        assert_eq!(shot(0.6, Some(50.0), Some(-20.0)), "Shot too fast, at 60% of top speed, both keys down for 20 ms");
        assert_eq!(shot(0.1, Some(9.0), None), "Shot 9 ms after the stop, without the opposite key");
        assert_eq!(stop(&Event { tick: 0, when: 0.0, speed: 1.0, stop: None }), "Shot while still running, at 100% of top speed");
    }

    #[test]
    fn a_result_says_what_got_better() {
        let mut session = Session::new(Setup { drill: Drill::Fixes, ..default() }, 1);
        let first = Ended { at: 0.0, before: Err("Not saved: no disk".into()) };
        assert_eq!(result(&session, &first).lines().take(3).collect::<Vec<_>>(), ["Heads: 0", "", "Not saved: no disk"]);
        // One shot beside the head.
        session.press(1.0);
        let run = |at, cleared, miss| Training { at, outcome: cs2_drills::Outcome { cleared, miss, ..session.outcome().clone() } };
        let after = |before| result(&session, &Ended { at: 0.0, before: Ok(before) });
        let text = after(vec![run(2, 12, 80.0), run(1, 20, 90.0)]);
        assert!(text.contains("Heads: 0   Last time 12, your best 20."), "{text}");
        assert!(text.contains("Your best yet! It was 80"), "{text}");
        assert!(!after(vec![]).contains("best"));
    }

    #[test]
    fn says_which_way_a_bullet_went() {
        assert_eq!(way([0.4, -1.23]), "1.2° high, 0.4° left");
        assert_eq!(way([-0.4, 1.0]), "1.0° low, 0.4° right");
    }
}
