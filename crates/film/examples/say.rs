//! Says lines and writes them to a WAV file, with each word's time.
//!
//! `cargo run --release -p cs2-film --example say -- --out coach.wav "One versus three. Bomb's down."`

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use clap::Parser;
use cs2_film::voice::{self, Coach, Voice};

#[derive(Parser)]
struct Args {
    /// The lines to say, one after the other.
    #[arg(required = true)]
    lines: Vec<String>,
    /// Where the voice is kept; what is missing is downloaded.
    #[arg(long)]
    voice: Option<PathBuf>,
    /// russell, harper or alfie.
    #[arg(long, default_value = "russell")]
    coach: String,
    #[arg(long, default_value = "say.wav")]
    out: PathBuf,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let dir = match args.voice {
        Some(dir) => dir,
        None => std::env::home_dir().context("pass --voice")?.join("film/voice"),
    };
    if !voice::installed(&dir) {
        voice::fetch(&dir, |done, total| eprint!("\rdownloading the voice: {}%", done * 100 / total.max(1)))?;
        eprintln!();
    }
    let coach = Coach::ALL.into_iter().find(|c| c.name() == args.coach).context("no such coach")?;
    let started = Instant::now();
    let voice = Voice::load_coach(&dir, coach)?;
    eprintln!("loaded in {:.2} s", started.elapsed().as_secs_f32());
    let started = Instant::now();
    let (mut samples, mut rate) = (Vec::new(), 1);
    for said in voice.say_all(&args.lines)? {
        rate = said.sound.rate;
        let from = samples.len() as f32 / rate as f32;
        for (start, end, word) in &said.words {
            println!("{:.3}\t{:.3}\t{word}", from + start, from + end);
        }
        samples.extend(said.sound.samples);
        samples.extend(std::iter::repeat_n(0.0, rate as usize / 4));
    }
    let seconds = samples.len() as f32 / rate as f32;
    eprintln!("{seconds:.1} s of speech in {:.1} s", started.elapsed().as_secs_f32());
    ptts::wav::write_wav_file(&args.out, &samples, rate)?;
    Ok(())
}
