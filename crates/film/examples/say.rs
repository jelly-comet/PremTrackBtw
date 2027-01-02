//! Says lines and writes them to a WAV file, with each word's time.
//!
//! `cargo run --release -p cs2-film --example say -- --out coach.wav "One versus three. Bomb's down."`

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use clap::Parser;
use cs2_film::voice::{self, Voice};

#[derive(Parser)]
struct Args {
    /// The lines to say, one after the other.
    lines: Vec<String>,
    /// A file with more lines to say, one on each of its own.
    #[arg(long)]
    from: Option<PathBuf>,
    /// A folder for each line by itself: `000.wav` and its words' times in
    /// `000.tsv`.
    #[arg(long)]
    apart: Option<PathBuf>,
    /// Where the voice is kept; what is missing is downloaded.
    #[arg(long)]
    voice: Option<PathBuf>,
    #[arg(long, default_value = "say.wav")]
    out: PathBuf,
}

fn main() -> Result<()> {
    let mut args = Args::parse();
    if let Some(file) = &args.from {
        args.lines.extend(std::fs::read_to_string(file)?.lines().map(String::from));
    }
    let dir = match args.voice {
        Some(dir) => dir,
        None => std::env::home_dir().context("pass --voice")?.join("film/voice"),
    };
    if !voice::installed(&dir) {
        voice::fetch(&dir, |done, total| eprint!("\rdownloading the voice: {}%", done * 100 / total.max(1)))?;
        eprintln!();
    }
    let started = Instant::now();
    let voice = Voice::load(&dir)?;
    eprintln!("loaded in {:.2} s", started.elapsed().as_secs_f32());
    let started = Instant::now();
    let (mut samples, mut rate) = (Vec::new(), 1);
    for (i, said) in voice.say_all(&args.lines)?.into_iter().enumerate() {
        rate = said.sound.rate;
        let times = |from: f32| -> String {
            said.words.iter().map(|(start, end, word)| format!("{:.3}\t{:.3}\t{word}\n", from + start, from + end)).collect()
        };
        print!("{}", times(samples.len() as f32 / rate as f32));
        if let Some(dir) = &args.apart {
            std::fs::write(dir.join(format!("{i:03}.tsv")), times(0.0))?;
            ptts::wav::write_wav_file(&dir.join(format!("{i:03}.wav")), &said.sound.samples, rate)?;
        }
        samples.extend(said.sound.samples);
        samples.extend(std::iter::repeat_n(0.0, rate as usize / 4));
    }
    let seconds = samples.len() as f32 / rate as f32;
    eprintln!("{seconds:.1} s of speech in {:.1} s", started.elapsed().as_secs_f32());
    ptts::wav::write_wav_file(&args.out, &samples, rate)?;
    Ok(())
}
