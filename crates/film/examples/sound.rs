//! Writes every effect and a full mix as WAV files, and measures the mix.
//!
//! `cargo run --release -p cs2-film --example sound -- --out DIR [--voice WAV] [--demo DEMO --map MESH --player N [--coach DIR]]`

#[path = "made_up/mod.rs"]
mod made_up;

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use cs2_analysis::replay::Demo;
use cs2_film::plan::{Camera, Mono, Plan};
use cs2_film::sound::{self, Stereo, dsp, master, music::Score, story::Story};
use cs2_film::take::Take;
use cs2_film::voice::Voice;
use cs2_film::world::World;
use cs2_film::{camera, edit, pick, script};

#[derive(Parser)]
struct Args {
    #[arg(long)]
    out: PathBuf,
    /// Someone speaking, 16 bits in one channel: cut into lines at its pauses.
    #[arg(long)]
    voice: Option<PathBuf>,
    /// Film a real match instead of the made-up one; needs its map's mesh.
    #[arg(long, requires = "map")]
    demo: Option<PathBuf>,
    #[arg(long)]
    map: Option<PathBuf>,
    /// Whose film, from 0.
    #[arg(long, default_value_t = 0)]
    player: usize,
    /// Holds the coach's voice, to have the real one in a real match's film.
    #[arg(long, requires = "demo")]
    coach: Option<PathBuf>,
}

struct Film {
    plan: Plan,
    takes: Vec<Take>,
    cameras: Vec<Camera>,
    /// What the coach says, a piece for every line. Empty without him.
    speeches: Vec<Mono>,
}

fn main() -> Result<()> {
    let args = Args::parse();
    std::fs::create_dir_all(&args.out)?;
    for (name, sound) in sound::catalogue(1) {
        write(&args.out.join(format!("effect-{name}.wav")), &sound)?;
    }
    let spoken = args.voice.as_deref().map(sentences).transpose()?.unwrap_or_default();
    let film = match (&args.demo, &args.map) {
        (Some(demo), Some(map)) => real(demo, map, args.player, &spoken, args.coach.as_deref())?,
        _ => {
            let (plan, takes) = (made_up::plan(), made_up::takes());
            Film { cameras: made_up::cameras(&plan, &takes), plan, takes, speeches: vec![] }
        }
    };
    let Film { plan, takes, cameras, speeches } = film;
    // Or a sentence for every line, cut to the time the line has.
    let sentences = plan
        .lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let said = spoken.get(i % spoken.len().max(1)).cloned().unwrap_or_default();
            let long = ((line.end - line.start) * said.rate as f32) as usize;
            Mono { rate: said.rate.max(1), samples: said.samples.into_iter().take(long).collect() }
        });
    let speeches: Vec<Mono> = if speeches.is_empty() { sentences.collect() } else { speeches };
    let start = Instant::now();
    let mix = sound::mix(&plan, &takes, &cameras, &speeches);
    println!("mixed {:.1} s in {:.2} s", plan.seconds, start.elapsed().as_secs_f32());
    println!("loudness {:.2} LUFS, true peak {:.2} dBTP", master::loudness(&mix), master::true_peak(&mix));
    write(&args.out.join("mix.wav"), &mix)?;
    let stems = sound::stems(&plan, &takes, &cameras, &speeches);
    for (name, stem) in [("voice", &stems.voice), ("effects", &stems.effects), ("music", &stems.music)] {
        write(&args.out.join(format!("stem-{name}.wav")), stem)?;
    }
    clearness(&plan, &stems);
    let story = Story::of(&plan, &takes, &cameras);
    let score = Score::write(&story);
    println!("{} BPM, key {}", score.bpm, score.root);
    let momentary = master::momentary(&mix);
    for span in &score.spans {
        let loud = &momentary[(10.0 * span.start) as usize..((10.0 * span.end()) as usize).min(momentary.len())];
        let mean = loud.iter().sum::<f32>() / loud.len().max(1) as f32;
        println!("  {:?} from {:.2} to {:.2}, {} beats at {:.1} BPM, {mean:.1} LUFS", span.mood, span.start, span.end(), span.steps / 4, 15.0 / span.step);
    }
    let beats = score.beats();
    let near = |at: f32| beats.iter().map(|b| b - at).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(9.0);
    println!("kills, and the nearest beat in ms: {:?}", story.kills.iter().map(|k| (k.at, (1000.0 * near(k.at)) as i32, k.decisive)).collect::<Vec<_>>());
    println!("cuts, and the nearest beat in ms: {:?}", story.cuts.iter().map(|&c| (c, (1000.0 * near(c)) as i32)).collect::<Vec<_>>());
    Ok(())
}

/// How far the voice is above all else in each line, in LU.
fn clearness(plan: &Plan, stems: &sound::Stems) {
    let mut others = stems.music.clone();
    others.add(0, &stems.effects, 1.0);
    let (voice, others) = (master::momentary(&stems.voice), master::momentary(&others));
    for line in &plan.lines {
        let mut gaps: Vec<f32> = (0..voice.len().min(others.len()))
            .filter(|&i| i as f32 * 0.1 >= line.start && i as f32 * 0.1 + 0.4 <= line.end && voice[i] > -24.0)
            .map(|i| voice[i] - others[i])
            .collect();
        gaps.sort_by(f32::total_cmp);
        if let (Some(least), Some(middle)) = (gaps.first(), gaps.get(gaps.len() / 2)) {
            println!("line at {:.1}: voice over the rest by {middle:.1} LU, at worst {least:.1}", line.start);
        }
    }
}

/// The film of a real match's player, with lines as long as the sentences given.
fn real(demo: &Path, map: &Path, player: usize, spoken: &[Mono], coach: Option<&Path>) -> Result<Film> {
    let (demo, world) = (Demo::open(demo)?, World::read(map)?);
    let hero = demo.round(1)?.players.get(player).context("no such player")?.steamid;
    let moments = pick::moments(&demo, Some(&world), hero, Default::default())?;
    let mut lines = script::write(&moments, &Default::default()).lines;
    for (i, line) in lines.iter_mut().enumerate() {
        line.end = spoken.get(i % spoken.len().max(1)).map_or(3.0, |s| s.samples.len() as f32 / s.rate as f32);
    }
    let mut said = std::collections::HashMap::new();
    if let Some(dir) = coach {
        let texts: Vec<String> = lines.iter().map(|l| l.text.clone()).collect();
        for (line, speech) in lines.iter_mut().zip(Voice::load(dir)?.say_all(&texts)?) {
            (line.end, line.words) = (speech.sound.seconds(), speech.words);
            said.insert(line.text.clone(), speech.sound);
        }
    }
    let plan = edit::plan(hero, demo.map(), &moments.takes, &edit::stretches(&moments), lines);
    let speeches = plan.lines.iter().filter_map(|l| said.remove(&l.text)).collect();
    let cameras = camera::cameras(&plan, &moments.takes, &world);
    Ok(Film { plan, takes: moments.takes, cameras, speeches })
}

/// Cuts a recording at its pauses, into pieces of one to six seconds.
fn sentences(path: &Path) -> Result<Vec<Mono>> {
    let data = std::fs::read(path)?;
    ensure!(data.len() > 44 && &data[..4] == b"RIFF" && data[22] == 1 && data[34] == 16, "not a 16-bit WAV in one channel");
    let rate = u32::from_le_bytes(data[24..28].try_into()?);
    let start = data.windows(4).position(|w| w == b"data").context("no data in the WAV")? + 8;
    let samples: Vec<f32> = data[start..].as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect();
    let hop = rate as usize / 50;
    let quiet: Vec<bool> = samples.chunks(hop).map(|c| dsp::peak(c) < 0.015).collect();
    let (mut out, mut from) = (vec![], 0);
    for i in 0..quiet.len() {
        let long = (i - from) as f32 / 50.0;
        let pause = quiet[i..].iter().take(12).all(|q| *q);
        if quiet[from] && !quiet[i] && long < 0.5 {
            from = i;
        }
        if pause && long > 1.0 || long > 6.0 || i + 1 == quiet.len() {
            out.push(Mono { rate, samples: samples[from * hop..(i * hop).min(samples.len())].to_vec() });
            from = i;
        }
    }
    out.retain(|m| m.samples.len() > rate as usize);
    Ok(out)
}

/// Writes 16-bit PCM.
fn write(path: &Path, sound: &Stereo) -> Result<()> {
    let bytes = sound.len() as u32 * 4;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 2, 0]);
    out.extend(sound.rate.to_le_bytes());
    out.extend((sound.rate * 4).to_le_bytes());
    out.extend([4, 0, 16, 0]);
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for (l, r) in sound.left.iter().zip(&sound.right) {
        for s in [l, r] {
            out.extend(((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
        }
    }
    std::fs::write(path, out).with_context(|| format!("writing {}", path.display()))
}
