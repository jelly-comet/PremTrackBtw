//! The whole sound of a made-up match.

#[path = "../examples/made_up/mod.rs"]
mod made_up;

use cs2_film::plan::{Mono, Part};
use cs2_film::sound::{self, Stereo, dsp, master, music::Score, story::Story};

/// Something as loud and as wide as speech, one piece for every line.
fn speeches() -> Vec<Mono> {
    let mut rng = dsp::Rng(5);
    let talk = |long: f32, rng: &mut dsp::Rng| {
        let mut out: Vec<f32> = (0..(long * 24_000.0) as usize)
            .map(|i| {
                let t = i as f32 / 24_000.0;
                0.2 * (rng.white() * 0.3 + (780.0 * t).sin() + 0.5 * (4400.0 * t).sin()) * (13.0 * t).sin().abs()
            })
            .collect();
        dsp::fade_out(&mut out, 0.02);
        out
    };
    made_up::plan().lines.iter().map(|l| Mono { rate: 24_000, samples: talk(l.end - l.start, &mut rng) }).collect()
}

fn mean(all: &[f32]) -> f32 {
    all.iter().sum::<f32>() / all.len() as f32
}

#[test]
fn the_mix_is_loud_enough_clean_and_the_same_every_time() {
    let (plan, takes) = (made_up::plan(), made_up::takes());
    let cameras = made_up::cameras(&plan, &takes);
    let mix = sound::mix(&plan, &takes, &cameras, &speeches());
    assert_eq!((mix.rate, mix.left.len(), mix.right.len()), (48_000, 48 * 48_000, 48 * 48_000));
    assert!((master::loudness(&mix) + 14.0).abs() < 0.5, "{}", master::loudness(&mix));
    assert!(master::true_peak(&mix) < -1.0);
    assert!(mean(&mix.left).abs() < 1e-3 && mean(&mix.right).abs() < 1e-3);
    assert!(mix.left.last().unwrap().abs() < 0.01, "it ends with a click");
    assert_eq!(mix.left, sound::mix(&plan, &takes, &cameras, &speeches()).left);
}

#[test]
fn the_voice_stays_well_above_everything_else() {
    let (plan, takes) = (made_up::plan(), made_up::takes());
    let stems = sound::stems(&plan, &takes, &made_up::cameras(&plan, &takes), &speeches());
    let mut others = stems.music.clone();
    others.add(0, &stems.effects, 1.0);
    let (voice, others) = (master::momentary(&stems.voice), master::momentary(&others));
    for (i, (v, o)) in voice.iter().zip(&others).enumerate().filter(|(_, (v, _))| **v > -20.0) {
        assert!(v - o > 4.0, "at {:.1} s the voice is only {:.1} LU above the rest", i as f32 * 0.1, v - o);
    }
}

/// The level of one hundredth of a second.
fn level(sound: &Stereo, at: f32) -> f32 {
    let i = dsp::samples(at);
    dsp::peak(&sound.left[i..i + 480]).max(dsp::peak(&sound.right[i..i + 480]))
}

#[test]
fn shots_are_heard_when_they_are_seen() {
    let (plan, takes) = (made_up::plan(), made_up::takes());
    let stems = sound::stems(&plan, &takes, &made_up::cameras(&plan, &takes), &[]);
    let best = plan.scenes.iter().find(|s| s.part == Part::Best).unwrap();
    // The burst that ends with the first kill starts 18 ticks before it.
    let (at, _) = sound::story::shown(best, f64::from(made_up::KILLS[0] - 18), made_up::RATE as f32).unwrap();
    assert!(level(&stems.effects, at) > 3.0 * level(&stems.effects, at - 0.03), "no shot at {at}");
}

#[test]
fn the_music_drops_with_the_decisive_kill() {
    let (plan, takes) = (made_up::plan(), made_up::takes());
    let cameras = made_up::cameras(&plan, &takes);
    let story = Story::of(&plan, &takes, &cameras);
    let decisive: Vec<f32> = story.kills.iter().filter(|k| k.decisive).map(|k| k.at).collect();
    assert_eq!(decisive.len(), 1);
    let score = Score::write(&story);
    assert!(score.beats().iter().any(|b| (b - decisive[0]).abs() < 1e-3));
    let stems = sound::stems(&plan, &takes, &cameras, &[]);
    assert!(level(&stems.music, decisive[0]) > 3.0 * level(&stems.music, decisive[0] - 0.03));
}

/// The edit often starts a line right after the decisive kill.
#[test]
fn the_drop_is_felt_even_under_a_line() {
    let (mut plan, takes) = (made_up::plan(), made_up::takes());
    let drop = Story::of(&plan, &takes, &[]).sections[1].turn.unwrap();
    plan.lines.truncate(1);
    (plan.lines[0].start, plan.lines[0].end) = (drop + 0.1, drop + 3.0);
    let stems = sound::stems(&plan, &takes, &made_up::cameras(&plan, &takes), &speeches());
    let loud = master::momentary(&stems.music);
    let at = |second: f32| loud[(second * 10.0) as usize];
    assert!(at(drop + 0.1) > at(drop + 1.6) + 3.0, "{} then {}", at(drop + 0.1), at(drop + 1.6));
}

#[test]
fn a_film_with_nothing_in_it_is_still_a_sound() {
    let mut plan = made_up::plan();
    let mix = sound::mix(&plan, &[], &[], &[]);
    assert_eq!(mix.left.len(), 48 * 48_000);
    assert!(mix.left.iter().all(|s| s.is_finite()));
    plan.scenes.clear();
    plan.lines.clear();
    plan.seconds = 1.0;
    assert_eq!(sound::mix(&plan, &[], &[], &[]).left.len(), 48_000);
}
