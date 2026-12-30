//! Encodes raw RGBA frames from a file with a test sound: `encode_check frames.rgba codec_dir out.mp4`.
use cs2_film::{encode, plan::Picture, sound::Stereo};
use std::io::Read;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let codec = encode::codec(a[2].as_ref())?;
    let mut f = std::fs::File::open(&a[1])?;
    let mut e = encode::Encoder::create(a[3].as_ref(), &codec, 1080, 1920, 30)?;
    let mut raw = vec![0u8; 1080 * 1920 * 4];
    let (mut n, t) = (0, std::time::Instant::now());
    let mut conv = 0.0;
    while f.read_exact(&mut raw).is_ok() {
        let p = Picture { width: 1080, height: 1920, pixels: raw.as_chunks().0.to_vec() };
        let c = std::time::Instant::now();
        e.frame(&p)?;
        conv += c.elapsed().as_secs_f64();
        n += 1;
    }
    let mut wav = Vec::new();
    std::fs::File::open(&a[4])?.read_to_end(&mut wav)?;
    let s: Vec<f32> = wav.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    let s = &s[..(n * 1600 * 2).min(s.len())];
    let stereo = Stereo { rate: 48000, left: s.iter().step_by(2).copied().collect(), right: s.iter().skip(1).step_by(2).copied().collect() };
    e.finish(&stereo)?;
    println!("{n} frames {:.1} ms each, waiting {:.1}", t.elapsed().as_secs_f64() * 1e3 / n as f64, conv * 1e3 / n as f64);
    Ok(())
}
