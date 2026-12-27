//! One line per player of a match with the events behind each of the hand's
//! numbers, for `research/hand-coach/exam.py`. Players are codes made with a
//! secret salt. usage: HAND_SALT=... hand_exam <demo.dem>
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

use cs2_analysis::hand::{flicks, keys, sprays};
use serde_json::json;

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("which demo?"))?;
    let salt = std::env::var("HAND_SALT")?;
    let report = cs2_analysis::analyze(Path::new(&path), None)?;
    for hand in report.hands.iter().flatten() {
        let Some(player) = report.players.iter().find(|p| p.steamid == hand.steamid) else { continue };
        let mut h = DefaultHasher::new();
        (&salt, hand.steamid).hash(&mut h);
        // Each event through the app's own sums.
        let key = |f: fn(&keys::Sums) -> Option<f64>| hand.shots.iter().filter_map(|e| f(&keys::Sums::of(&[*e]))).collect::<Vec<_>>();
        let flick = |f: fn(&flicks::Sums) -> Option<f64>| hand.flicks.iter().filter_map(|e| f(&flicks::Sums::of(&[*e]))).collect::<Vec<_>>();
        // A spray weighs as much as it has bullets.
        let spray = |f: fn(&sprays::Sums) -> Option<f32>| {
            let each = hand.sprays.iter().map(|s| sprays::Sums::of(std::slice::from_ref(s)));
            each.filter_map(|s| Some([f64::from(f(&s)?), s.steps.into()])).collect::<Vec<_>>()
        };
        println!("{}", json!({
            "player": format!("{:012x}", h.finish() >> 16),
            "rating": player.rank.as_ref().and_then(|r| r.premier_before()),
            "mouse": hand.mouse,
            "fast": key(|s| Some(s.fast.into())),
            "prompt": key(|s| Some(s.prompt.into())),
            "wait": key(|s| (s.waits > 0).then_some(s.wait_ms)),
            "late": key(|s| (s.counters > 0).then_some(s.late.into())),
            "low": flick(flicks::Sums::low_share),
            "miss": flick(flicks::Sums::mean_miss),
            "uneven": spray(sprays::Sums::uneven),
            "climb": spray(sprays::Sums::climb),
        }));
    }
    Ok(())
}
