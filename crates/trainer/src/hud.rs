//! What is over the room: the player's crosshair, and the text.

use bevy::prelude::*;
use cs2_analysis::crosshair::{Crosshair, Drawing, Outline, Rect as Part, Shape};
use cs2_drills::{Drill, Number, SPRAYS, Session};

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
    commands.spawn((Middle, middle, Visibility::Hidden, UiTargetCamera(eye.0))).with_child(dot);
    let top = Node { justify_content: JustifyContent::Center, padding: UiRect::top(vh(3)), ..whole() };
    commands.spawn(top).with_child((Top, Text::default(), size(2.2), TextLayout::justify(Justify::Center)));
    let middle = Node { justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..whole() };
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
    let code = trainer.setup.crosshair.as_deref().and_then(Crosshair::decode).unwrap_or(PLAIN);
    let shows = if trainer.running() { Visibility::Inherited } else { Visibility::Hidden };
    visibility.set_if_neq(shows);
    let leaves = code.follow_recoil && trainer.setup.drill == Drill::Spray;
    middle.set_if_neq(if leaves { shows } else { Visibility::Hidden });
    let area = screen::size(&trainer.setup.graphics, &window);
    if drawn.replace(area) != Some(area) {
        commands.entity(entity).despawn_children().with_children(|sight| {
            for (node, color) in parts(&code, area) {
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
) {
    let shows = if trainer.running() { Visibility::Hidden } else { Visibility::Inherited };
    card.set_if_neq(shows);
    if trainer.running() {
        top.set_if_neq(Text(progress(trainer.setup.drill, &trainer.session)));
        return;
    }
    let (heading, about) = match &trainer.stage {
        Stage::Ready | Stage::Running => (trainer.setup.drill.title().to_string(), ready(&trainer)),
        Stage::Paused => ("Paused".into(), "Click to go on.   Esc closes the trainer. A run is only saved once it is over.".into()),
        Stage::Over(ended) => ("Done".into(), result(&trainer.session, ended)),
    };
    title.set_if_neq(Text(heading));
    words.set_if_neq(Text(about));
    top.set_if_neq(Text::default());
}

fn ready(trainer: &Trainer) -> String {
    let setup = &trainer.setup;
    let sensitivity = format!("{:.3}", setup.sensitivity);
    let sensitivity = sensitivity.trim_end_matches('0').trim_end_matches('.');
    // With "follow recoil" it shows where the bullets go, not where the mouse points.
    let crosshair = match setup.crosshair.as_deref().and_then(Crosshair::decode) {
        Some(code) if code.follow_recoil => "Your crosshair moves with the recoil, so follow the ring with the white dot. ",
        _ => "",
    };
    let more = match setup.drill {
        Drill::Spray => format!(
            "{SPRAYS} sprays. The red dots show the way to pull: start in the middle of the circle, hold the trigger and stay in the white ring as it moves. {crosshair}Dark dots are bullets that hit the circle, yellow ones missed it.\n\n"
        ),
        Drill::Fixes | Drill::Flicks => "One minute. The gun has no recoil here.\n\n".into(),
    };
    format!("{}\n{more}Sensitivity {sensitivity}\n\nClick to start.   Esc closes the trainer, F11 leaves full screen.", setup.drill.task())
}

/// The line at the top during a run.
fn progress(drill: Drill, session: &Session) -> String {
    let left = session.left().ceil();
    if drill != Drill::Spray {
        return format!("{left:.0} s    {} heads", session.outcome().cleared);
    }
    let mut lines = vec![format!("Spray {:.0} of {SPRAYS}", (f64::from(SPRAYS) - left + 1.0).min(SPRAYS.into()))];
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

/// "1.2° high, 0.4° left"
fn way([left, below]: [f64; 2]) -> String {
    let up = if below > 0.0 { "low" } else { "high" };
    let side = if left > 0.0 { "left" } else { "right" };
    format!("{:.1}° {up}, {:.1}° {side}", below.abs(), left.abs())
}

/// The numbers of a run, each next to those of the runs before.
fn result(session: &Session, ended: &Ended) -> String {
    let line = |number: Number| {
        let before = ended.before.iter().filter_map(|t| t.outcome.numbers().into_iter().find(|b| b.title == number.title));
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
    lines.push(String::new());
    lines.extend(ended.unsaved.clone());
    lines.push("Click to go again.   Esc closes the trainer.".into());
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
    fn a_result_says_what_got_better() {
        let mut session = Session::new(Setup { drill: Drill::Fixes, ..default() }, 1);
        let first = Ended { at: 0.0, before: vec![], unsaved: Some("Not saved: no disk".into()) };
        assert_eq!(result(&session, &first).lines().take(3).collect::<Vec<_>>(), ["Heads: 0", "", "Not saved: no disk"]);
        // One shot beside the head.
        session.press(1.0);
        let run = |at, cleared, miss| Training { at, outcome: cs2_drills::Outcome { cleared, miss, ..session.outcome().clone() } };
        let after = |before| result(&session, &Ended { at: 0.0, before, unsaved: None });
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
