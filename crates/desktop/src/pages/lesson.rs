//! What each of the hand's numbers means, as a short animation: the habit on
//! the left, how it should look on the right. It plays once and then rests on
//! the finished picture.

use std::time::Duration;

use cs2_analysis::hand::{flicks, keys, sprays};
use cs2_analysis::weapons;
use gpui_kit::base::animation::ease_out_cubic;
use gpui_kit::component::button::Button;

use crate::chart;
use crate::prelude::*;

/// How long the animation takes.
const PLAY: Duration = Duration::from_millis(4000);
/// The height of a scene.
const HEIGHT: f32 = 208.0;

/// The stops: how many milliseconds they show, and when the run's key goes up.
const WINDOW: f32 = 480.0;
const RELEASE: f32 = 150.0;
/// The opposite key of a late stop comes this long after.
const GAP: f32 = 60.0;

/// The part of a scene that says what its number counts.
#[derive(Clone, Copy, PartialEq)]
enum Stop {
    /// Where the shot is.
    Shot,
    /// The time after the stop that counts as right away.
    Band,
    /// The time from the stop to the shot.
    Wait,
    /// The time between the two keys.
    Gap,
}

#[derive(Clone, Copy)]
enum Scene {
    /// A run that ends with the opposite key at `press`, and a shot this long
    /// after getting slow enough for it. All in milliseconds.
    Stop { press: f32, shot: f32, shows: Stop },
    /// A flick, in degrees from the head: right and down. With a shot, or
    /// only how far it ends below.
    Flick { from: (f32, f32), to: (f32, f32), shot: bool },
    /// How far each bullet lands above the first, in degrees. It shows how
    /// far they climb, or how far they jump.
    Spray { heights: [f32; 10], climb: bool },
}

#[derive(Clone, Copy)]
struct Side {
    title: &'static str,
    about: &'static str,
    scene: Scene,
}

struct Lesson {
    about: &'static str,
    habit: Side,
    right: Side,
}

/// The lesson for one of the hand's numbers ([`cs2_analysis::hand::coach::NUMBERS`]).
fn lesson(key: &str) -> Option<Lesson> {
    let stop = |press, shot, shows| Scene::Stop { press, shot, shows };
    let steady = [0.0, 0.15, -0.1, 0.1, -0.1, 0.1, 0.2, 0.0, 0.15, 0.05];
    Some(match key {
        "fast" => Lesson {
            about: "A rifle only shoots straight once you have slowed down to about a third of your running speed. This is the share of \
                    your shots that leave before that.",
            habit: Side {
                title: "Too early",
                about: "The shot leaves while you still slide, so it can miss even when you aim well.",
                scene: stop(RELEASE, -35.0, Stop::Shot),
            },
            right: Side {
                title: "Stop, then shoot",
                about: "You are slow enough first. The bullet goes where you aim.",
                scene: stop(RELEASE, 15.0, Stop::Shot),
            },
        },
        "prompt" => Lesson {
            about: "The best moment to shoot is right after you got slow enough. This is the share of your shots in those first 100 ms, \
                    the green band. More is better.",
            habit: Side {
                title: "Outside the band",
                about: "You stand still before you shoot. A shot before the band, while you still slide, doesn't count either.",
                scene: stop(RELEASE, 190.0, Stop::Band),
            },
            right: Side {
                title: "Right on the stop",
                about: "Stop and shot are one move.",
                scene: stop(RELEASE, 35.0, Stop::Band),
            },
        },
        "wait" => Lesson {
            about: "The time from being slow enough to the shot, on average.",
            habit: Side {
                title: "A long wait",
                about: "You stand still and only then aim: an easy target.",
                scene: stop(RELEASE, 210.0, Stop::Wait),
            },
            right: Side {
                title: "A short wait",
                about: "Your crosshair is already where the enemy is, so you shoot as you stop.",
                scene: stop(RELEASE, 60.0, Stop::Wait),
            },
        },
        "late" => Lesson {
            about: "To stop quickly, you let go of one key and press the opposite one. This is the share of your stops with a gap \
                    between the two.",
            habit: Side {
                title: "A gap between the keys",
                about: "With no key down you keep sliding, so it takes longer until you can shoot.",
                scene: stop(RELEASE + GAP, 15.0, Stop::Gap),
            },
            right: Side {
                title: "One key up, the other down",
                about: "Both at the same moment: you are slow enough much sooner.",
                scene: stop(RELEASE, 15.0, Stop::Gap),
            },
        },
        "low" => Lesson {
            about: "A flick is the quick turn onto an enemy. This is the share of your flicks that stop more than 1° below the head.",
            habit: Side {
                title: "Ends on the chest",
                about: "The crosshair starts too low and stays there.",
                scene: Scene::Flick { from: (-8.0, 2.4), to: (0.1, 1.9), shot: false },
            },
            right: Side {
                title: "Ends on the head",
                about: "The crosshair is at head height already and only goes sideways.",
                scene: Scene::Flick { from: (-8.0, 0.2), to: (0.1, 0.1), shot: false },
            },
        },
        "miss" => Lesson {
            about: "How far your crosshair is from the enemy's head when you shoot after a flick, on average.",
            habit: Side {
                title: "Shot next to the head",
                about: "You click before the flick is on the head.",
                scene: Scene::Flick { from: (-8.0, 1.2), to: (-1.5, 0.8), shot: true },
            },
            right: Side {
                title: "Shot on the head",
                about: "The flick arrives first, then you click.",
                scene: Scene::Flick { from: (-8.0, 0.6), to: (0.2, 0.1), shot: true },
            },
        },
        "uneven" => Lesson {
            about: "Each dot is a bullet of one spray. This is how far a bullet lands above or below the one before, on average.",
            habit: Side {
                title: "Up and down",
                about: "You pull down in jerks: too little, then too much.",
                scene: Scene::Spray { heights: [0.0, 0.9, -0.3, 1.0, -0.5, 0.8, -0.6, 0.6, -0.7, 0.5], climb: false },
            },
            right: Side {
                title: "Level",
                about: "You pull down evenly, as fast as the recoil lifts the gun.",
                scene: Scene::Spray { heights: steady, climb: false },
            },
        },
        "climb" => Lesson {
            about: "Each dot is a bullet of one spray. This is how much higher each one lands than the one before, on average. \
                    Below 0, your sprays sink: you pull down too much.",
            habit: Side {
                title: "Climbs over the head",
                about: "You pull down too little or too late, and the recoil lifts the gun.",
                scene: Scene::Spray { heights: [0.0, 0.2, 0.7, 1.0, 1.4, 1.8, 2.1, 2.5, 2.8, 3.1], climb: true },
            },
            right: Side {
                title: "Stays on the head",
                about: "You pull down as much as the recoil lifts the gun.",
                scene: Scene::Spray { heights: steady, climb: true },
            },
        },
        _ => return None,
    })
}

/// The lesson for the number `key`, with the button that plays it again: it
/// starts anew whenever `plays` changes. The scenes are next to each other if
/// there is room for it (`beside`).
pub fn view(key: &'static str, plays: usize, beside: bool, again: Button, cx: &App) -> Option<Div> {
    let Lesson { about, habit, right } = lesson(key)?;
    let ink = Ink {
        text: cx.theme().foreground,
        dim: cx.theme().muted_foreground,
        faint: cx.theme().border,
        good: cx.theme().green,
    };
    let sides = [(habit, cx.theme().yellow), (right, cx.theme().green)];
    let id = SharedString::from(format!("lesson-{key}-{plays}"));
    let play = Animation::new(PLAY).with_max_fps(40.0);
    let scenes = div().flex().when(!beside, |d| d.flex_col()).gap_6().with_animation(id, play, move |d, at| {
        d.children(sides.map(|(side, color)| {
            v_flex()
                .when(beside, |d| d.flex_1().min_w_0())
                .gap_2()
                .child(side.scene.view(at, color, ink))
                .child(
                    v_flex()
                        .child(div().text_sm().font_semibold().text_color(color).child(side.title))
                        .child(div().text_xs().text_color(ink.dim).child(side.about)),
                )
        }))
    });
    let said = format!("{}: {} {}: {}", habit.title, habit.about, right.title, right.about);
    let lesson = v_flex()
        .gap_4()
        .child(h_flex().items_start().gap_4().child(div().flex_1().min_w_0().text_sm().child(about)).child(div().flex_none().child(again)))
        .child(div().id("lesson").role(Role::Image).aria_label(said).child(scenes));
    Some(lesson)
}

/// How far something is that lasts from `from` to `to` of a scene.
fn during(at: f32, from: f32, to: f32) -> f32 {
    ((at - from) / (to - from)).clamp(0.0, 1.0)
}

/// A scene's colours, next to that of its side.
#[derive(Clone, Copy)]
struct Ink {
    text: Hsla,
    dim: Hsla,
    faint: Hsla,
    good: Hsla,
}

/// A place in a scene, from its top left.
type At = (f32, f32);

enum Align {
    Left,
    Middle,
    Right,
}

/// Paints a scene where it is on the page.
struct Pen<'a> {
    area: Bounds<Pixels>,
    window: &'a mut Window,
    cx: &'a mut App,
}

impl Pen<'_> {
    fn width(&self) -> f32 {
        self.area.size.width.as_f32()
    }

    fn on(&self, (x, y): At) -> gpui_kit::Point<Pixels> {
        self.area.origin + point(px(x), px(y))
    }

    fn line(&mut self, points: &[At], width: f32, color: Hsla) {
        let points: Vec<_> = points.iter().map(|at| self.on(*at)).collect();
        chart::line(self.window, &points, width, color, None);
    }

    fn dashed(&mut self, from: At, to: At, color: Hsla) {
        let points = [self.on(from), self.on(to)];
        chart::line(self.window, &points, 1.0, color, Some([4.0, 3.0]));
    }

    fn dot(&mut self, at: At, radius: f32, color: Hsla) {
        let at = self.on(at);
        chart::dot(self.window, at, radius, color, None);
    }

    fn ring(&mut self, at: At, radius: f32, color: Hsla) {
        let at = self.on(at);
        chart::dot(self.window, at, radius, color, Some(1.5));
    }

    fn bar(&mut self, [left, top, right, bottom]: [f32; 4], round: f32, color: Hsla) {
        let bar = Bounds::from_corners(self.on((left, top)), self.on((right, bottom)));
        self.window.paint_quad(fill(bar, color).corner_radii(px(round)));
    }

    /// How wide `text` is.
    fn width_of(&self, text: &str) -> f32 {
        self.shaped(text, transparent_black()).width().as_f32()
    }

    fn shaped(&self, text: &str, color: Hsla) -> ShapedLine {
        chart::shaped(text, 11.0, false, color, self.window)
    }

    /// `text` with its top at `at`, which is its left, its middle or its right.
    fn say(&mut self, text: &str, at: At, align: Align, color: Hsla) {
        let line = self.shaped(text, color);
        let left = match align {
            Align::Left => px(0.),
            Align::Middle => line.width() / 2.,
            Align::Right => line.width(),
        };
        let origin = self.on(at) - point(left, px(0.));
        let _ = line.paint(origin, px(14.), TextAlign::Left, None, self.window, self.cx);
    }

    /// The enemy, seen from the front, with the head at `at`.
    fn enemy(&mut self, (x, y): At, ink: Ink) {
        self.bar([x - 24.0, y + 15.0, x + 24.0, HEIGHT + 20.0], 14.0, ink.dim.opacity(0.35));
        self.dot((x, y), 11.0, ink.dim.opacity(0.6));
    }
}

impl Scene {
    /// The scene at `at`, from 0 to 1, in `color`, as wide as there is room.
    fn view(self, at: f32, color: Hsla, ink: Ink) -> Div {
        let area = canvas(
            |_, _, _| (),
            move |area, _, window, cx| {
                let mut pen = Pen { area, window, cx };
                match self {
                    Scene::Stop { press, shot, shows } => stop(&mut pen, at, (press, shot, shows), color, ink),
                    Scene::Flick { from, to, shot } => flick(&mut pen, at, (from, to, shot), color, ink),
                    Scene::Spray { heights, climb } => spray(&mut pen, at, (&heights, climb), color, ink),
                }
            },
        );
        div().w_full().h(px(HEIGHT)).overflow_hidden().child(area.size_full())
    }
}

/// How fast the run of a stop is at each millisecond shown, and when it is slow enough to shoot straight.
fn run_out(press: f32) -> (Vec<f32>, f32) {
    let (speeds, slow) = keys::run_out(RELEASE.into(), press.into(), WINDOW as usize);
    (speeds, slow.map_or(WINDOW, |ms| ms as f32))
}

/// A run seen from above, how fast it is, and the keys, all at the same time.
fn stop(p: &mut Pen, at: f32, (press, shot, shows): (f32, f32, Stop), color: Hsla, ink: Ink) {
    const LEFT: f32 = 30.0;
    const RIGHT: f32 = 10.0;
    const FEET: f32 = 52.0;
    const TOP: f32 = 84.0;
    const BOTTOM: f32 = 158.0;
    const KEYS: [f32; 2] = [168.0, 189.0];
    const KEY: f32 = 16.0;
    let width = p.width();
    let (speeds, slow) = run_out(press);
    let shot = slow + shot;
    let now = at * WINDOW;
    let x = |ms: f32| LEFT + ms / WINDOW * (width - LEFT - RIGHT);
    let y = |speed: f32| BOTTOM - speed * (BOTTOM - TOP);
    let speed = |ms: f32| speeds[ms as usize];

    // From above: you run past, and shoot at the enemy where a quick stop ends.
    let full: f32 = run_out(RELEASE).0.iter().sum();
    let you = |ms: f32| (LEFT + speeds[..=ms as usize].iter().sum::<f32>() / full * width * 0.5, FEET);
    let enemy = (LEFT + width * 0.5, 12.0);
    p.line(&[(LEFT, FEET), you(now)], 2.0, ink.faint);
    if now >= shot {
        // Off to the side when the gun doesn't shoot straight yet.
        let end = if shot < slow { (enemy.0 - 44.0, 4.0) } else { enemy };
        p.line(&[you(shot), end], 2.0, color);
        let flash = during(now, shot, shot + 50.0);
        p.ring(you(shot), 6.0 + 6.0 * flash, color.opacity(1.0 - flash));
    }
    p.dot(enemy, 6.0, ink.dim);
    p.say("Enemy", (enemy.0 + 12.0, 5.0), Align::Left, ink.dim);
    p.dot(you(now), 6.0, ink.text);
    p.say("You", (you(now).0 + 12.0, FEET - 7.0), Align::Left, ink.text);

    // The speed, down to where the gun shoots straight.
    let straight = y(weapons::ACCURATE_SHARE as f32);
    p.bar([LEFT, straight, width - RIGHT, BOTTOM], 0.0, ink.good.opacity(0.07));
    if shows == Stop::Band {
        let band = [x(slow), TOP, x(slow + keys::PROMPT_MS), BOTTOM];
        p.bar(band, 0.0, ink.good.opacity(0.22));
        p.say(&format!("{:.0} ms", keys::PROMPT_MS), (band[2] + 5.0, TOP + 2.0), Align::Left, ink.good);
    }
    p.dashed((LEFT, straight), (width - RIGHT, straight), ink.dim);
    p.line(&[(LEFT, BOTTOM), (width - RIGHT, BOTTOM)], 1.0, ink.faint);
    p.say("Your speed", (LEFT + 4.0, TOP + 4.0), Align::Left, ink.dim);
    p.say("Slow enough to shoot", (LEFT + 4.0, straight + 5.0), Align::Left, ink.dim);
    let so_far: Vec<At> = (0..now as usize).step_by(4).map(|ms| ms as f32).chain([now]).map(|ms| (x(ms), y(speed(ms)))).collect();
    p.line(&so_far, 2.0, ink.text);
    if now >= shot {
        p.line(&[(x(shot), TOP - 2.0), (x(shot), BOTTOM)], 2.0, color);
        p.say("Shot", (x(shot), TOP - 17.0), Align::Middle, color);
    }
    p.dot((x(now), y(speed(now))), 3.5, ink.text);
    if shows == Stop::Wait && now >= slow {
        let (end, high) = (now.min(shot), TOP + 26.0);
        p.line(&[(x(slow), high), (x(end), high)], 2.0, color);
        for ms in [slow, end] {
            p.line(&[(x(ms), high - 4.0), (x(ms), high + 4.0)], 2.0, color);
        }
        // Beside a short wait, as it is wider than that. Over a long one if
        // the scene is too narrow for the whole time beside it.
        let beside = x(shot) + 6.0;
        let fits = beside + p.width_of(&format!("{:.0} ms", shot - slow)) <= width;
        let (at, align) = if fits { ((beside, high - 7.0), Align::Left) } else { ((x(shot) - 6.0, high - 18.0), Align::Right) };
        p.say(&format!("{:.0} ms", end - slow), at, align, color);
    }

    // The keys: held from here to there.
    let stood = speeds.iter().position(|s| *s <= 0.0).map_or(WINDOW, |ms| ms as f32);
    for (top, name, from, to) in [(KEYS[0], "D", 0.0, RELEASE), (KEYS[1], "A", press, stood)] {
        let held = (from..to).contains(&now);
        p.bar([4.0, top, 4.0 + KEY, top + KEY], 3.0, if held { ink.text } else { ink.faint });
        // Dark on a key that is down, which is as light as the text.
        p.say(name, (4.0 + KEY / 2.0, top + 1.0), Align::Middle, if held { hsla(0.0, 0.0, 0.5, 1.0) } else { ink.dim });
        p.bar([LEFT, top + 6.0, width - RIGHT, top + 10.0], 2.0, ink.faint.opacity(0.5));
        if now > from {
            p.bar([x(from), top + 3.0, x(now.min(to)), top + KEY - 3.0], 3.0, ink.dim);
        }
    }
    if shows == Stop::Gap && now > RELEASE {
        let gap = press - RELEASE;
        for at in [RELEASE, press] {
            p.line(&[(x(at), KEYS[0]), (x(at), KEYS[1] + KEY)], 1.5, color);
        }
        p.bar([x(RELEASE), KEYS[0], x(now.min(press)), KEYS[1] + KEY], 0.0, color.opacity(0.3));
        let text = if gap > 0.0 { format!("{:.0} ms with no key down", (now - RELEASE).min(gap)) } else { "No gap".into() };
        p.say(&text, (x(press) + 8.0, KEYS[0] + 1.0), Align::Left, color);
    }
}

/// What you see: the crosshair turns onto an enemy.
fn flick(p: &mut Pen, at: f32, (from, to, shot): (At, At, bool), color: Hsla, ink: Ink) {
    let width = p.width();
    let head = (width * 0.66, 54.0);
    let degree = (width * 0.58 / 8.0).min(28.0);
    let on = |(x, y): At| (head.0 + x * degree, head.1 + y * degree);
    // Fast at first, then slower onto the target.
    let turned = ease_out_cubic(during(at, 0.1, 0.55));
    let aim = on((from.0 + (to.0 - from.0) * turned, from.1 + (to.1 - from.1) * turned));
    p.enemy(head, ink);
    p.dashed((8.0, head.1), (width - 8.0, head.1), ink.dim);
    p.say("Head height", (8.0, head.1 - 16.0), Align::Left, ink.dim);
    if !shot {
        let low = on((0.0, flicks::LOW)).1;
        p.dashed((8.0, low), (width - 8.0, low), ink.dim.opacity(0.6));
        p.say(&format!("{}° below", flicks::LOW), (8.0, low + 3.0), Align::Left, ink.dim);
    }
    p.line(&[on(from), aim], 2.0, color.opacity(0.5));
    let end = on(to);
    if shot && at >= 0.6 {
        let flash = during(at, 0.6, 0.72);
        p.ring(end, 5.0 + 12.0 * flash, color.opacity(1.0 - flash));
        p.dot(end, 4.5, color);
        p.say("Shot", (end.0, end.1 + 18.0), Align::Middle, color);
    }
    for (x, y) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        p.line(&[(aim.0 + 5.0 * x, aim.1 + 5.0 * y), (aim.0 + 13.0 * x, aim.1 + 13.0 * y)], 2.0, ink.text);
    }
    if at >= 0.7 {
        let level = (end.0, head.1);
        let (target, text, down) = if shot {
            (head, format!("{:.1}° away", to.0.hypot(to.1)), -18.0)
        } else if to.1 > flicks::LOW {
            (level, format!("{:.1}° below", to.1), 34.0)
        } else {
            (level, "On the head".into(), -18.0)
        };
        p.line(&[target, end], 2.0, color);
        p.say(&text, (head.0 + 32.0, head.1 + down), Align::Left, color);
    }
}

/// A spray: the bullets on the enemy, and next to them each at its height.
fn spray(p: &mut Pen, at: f32, (heights, climb): (&[f32; 10], bool), color: Hsla, ink: Ink) {
    const DEGREE: f32 = 23.0;
    /// How much of the recoil to the side the hand leaves, which is no part of these numbers.
    const ASIDE: f32 = 0.2;
    let recoil = sprays::recoil("ak47").unwrap_or_default();
    let width = p.width();
    let head = (width * 0.13, 96.0);
    let fired = ((during(at, 0.05, 0.85) * 10.0) as usize + 1).min(10);
    let x = |i: usize| width * (0.32 + i as f32 / 9.0 * 0.62);
    let y = |i: usize| head.1 - heights[i] * DEGREE;
    p.enemy(head, ink);
    p.dashed((head.0 + 16.0, head.1), (width - 8.0, head.1), ink.dim);
    p.say("1st bullet", (x(0), HEIGHT - 16.0), Align::Middle, ink.dim);
    p.say("10th", (x(9), HEIGHT - 16.0), Align::Middle, ink.dim);
    for i in 1..fired {
        // Along at the height of the last one, then up or down to this one.
        p.line(&[(x(i - 1), y(i - 1)), (x(i), y(i - 1))], 1.0, ink.dim.opacity(0.6));
        p.line(&[(x(i), y(i - 1)), (x(i), y(i))], 3.0, color.opacity(0.55));
    }
    for i in 0..fired {
        p.dot((x(i), y(i)), 4.0, color);
        // The recoil's yaw is positive to the left.
        p.dot((head.0 - recoil[i][1] * ASIDE * DEGREE, y(i)), 2.5, color);
    }
    if at >= 0.9 {
        let sums = sprays::Sums::of_heights(heights);
        let (each, how) = if climb { (sums.climb(), "higher with each bullet") } else { (sums.uneven(), "from one bullet to the next") };
        p.say(&format!("{:.1}° {how}", each.unwrap_or_default()), (width - 8.0, 0.0), Align::Right, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;
    use cs2_analysis::hand::coach::NUMBERS;

    /// How long after getting slow enough a scene's shot is, and how long its
    /// run takes to get there.
    fn stop_of(scene: Scene) -> (f32, f32) {
        let Scene::Stop { press, shot, .. } = scene else { panic!("a stop") };
        (shot, run_out(press).1 - RELEASE)
    }

    #[test]
    fn every_number_has_a_lesson() {
        for n in NUMBERS {
            assert!(lesson(n.key).is_some(), "{}", n.key);
        }
    }

    #[test]
    fn a_habit_counts_as_one_and_the_right_way_does_not() {
        let of = |key| lesson(key).unwrap();
        let (early, _) = stop_of(of("fast").habit.scene);
        assert!(early < 0.0 && stop_of(of("fast").right.scene).0 > 0.0);
        let prompt = 0.0..=keys::PROMPT_MS;
        assert!(!prompt.contains(&stop_of(of("prompt").habit.scene).0) && prompt.contains(&stop_of(of("prompt").right.scene).0));
        assert!(stop_of(of("wait").habit.scene).0 > stop_of(of("wait").right.scene).0);
        assert!(stop_of(of("late").habit.scene).1 > stop_of(of("late").right.scene).1, "a gap makes the stop longer");
        for key in ["fast", "prompt", "wait", "late"] {
            for side in [of(key).habit, of(key).right] {
                let (shot, slow) = stop_of(side.scene);
                assert!(RELEASE + slow + shot < WINDOW, "{key}: the shot shows");
            }
        }
        let below = |scene| if let Scene::Flick { to, .. } = scene { to.1 } else { panic!("a flick") };
        assert!(below(of("low").habit.scene) > flicks::LOW && below(of("low").right.scene) < flicks::LOW);
        let sums = |scene| if let Scene::Spray { heights, .. } = scene { sprays::Sums::of_heights(&heights) } else { panic!("a spray") };
        assert!(sums(of("uneven").habit.scene).uneven().unwrap() > 3.0 * sums(of("uneven").right.scene).uneven().unwrap());
        assert!(sums(of("climb").habit.scene).climb().unwrap() > 0.3 && sums(of("climb").right.scene).climb().unwrap() < 0.05);
    }
}
