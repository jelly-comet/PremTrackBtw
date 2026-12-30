//! Stand-ins for the parts that aren't here yet. Goes away with them.
use crate::plan::*;

/// As if spoken at an even pace.
pub fn speak(line: &mut Line) -> Mono {
    let mut t = 0.05;
    line.words.clear();
    for w in line.text.split_whitespace() {
        let d = 0.1 + 0.05 * w.len() as f32;
        line.words.push((t, t + d, w.into()));
        t += d + 0.05;
    }
    (line.start, line.end) = (0.0, t);
    let tone = |i: usize| {
        let s = i as f32 / 48000.0;
        let on = line.words.iter().any(|w| s > w.0 && s < w.1);
        if on { (s * 160.0 * 6.283).sin() * 0.12 } else { 0.0 }
    };
    Mono { rate: 48000, samples: (0..(t * 48000.0) as usize).map(tone).collect() }
}

pub fn mix(plan: &Plan, voices: &[(f32, Mono)]) -> crate::sound::Stereo {
    let mut left = vec![0.0f32; (plan.seconds * 48000.0) as usize];
    for (start, v) in voices {
        for (i, s) in v.samples.iter().enumerate() {
            if let Some(o) = left.get_mut((start * 48000.0) as usize + i) {
                *o += s;
            }
        }
    }
    crate::sound::Stereo { rate: 48000, right: left.clone(), left }
}
