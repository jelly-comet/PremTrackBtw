//! Writes the film as WebM: AV1 pictures and Opus sound, the index first, so
//! that it plays while it is still loading.
//!
//! All of it is open and free for any use, paid too, and built into the program:
//! - Pictures: SVT-AV1 (BSD, with the patent licence of the Alliance for Open
//!   Media), see `cs2-av1`. rav1e is plain Rust, but took 6 to 15 times as long.
//! - Sound: libopus (BSD, with free patent licences from its makers).
//! - The file: written here, by RFC 9559 (Matroska), WebM's own rules and "AV1
//!   in Matroska".

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow, ensure};
use rayon::prelude::*;

use crate::plan::Picture;
use crate::sound::Stereo;

/// How hard the encoder tries, from 0 to 13: 8 takes a fifth longer, for a file
/// as large and a look hardly better.
const PRESET: i32 = 9;
/// How good the pictures look, from 1, the best, to 63.
const QUALITY: u32 = 30;
/// Pictures from one that stands on its own to the next, for seeking: some two
/// seconds, and one more than the two groups of 32 that the encoder thinks in.
const KEY_EVERY: u32 = 65;
const SOUND_BITS: i32 = 160_000;
/// Opus takes sound in pieces of 20 ms, always at 48,000 samples a second.
const OPUS_RATE: u32 = 48_000;
const PIECE: usize = 960;
/// Pictures waiting to be encoded, at 3 MB each.
const WAITING: usize = 8;

/// A picture as the encoder takes it: 4:2:0, BT.709, 16 to 235.
struct Yuv {
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

impl Yuv {
    fn of(picture: &Picture) -> Yuv {
        let (width, height) = (picture.width, picture.height);
        let mut yuv = Yuv { y: vec![0; width * height], u: vec![0; width * height / 4], v: vec![0; width * height / 4] };
        let pairs = picture.pixels.par_chunks_exact(2 * width);
        let luma = yuv.y.par_chunks_exact_mut(2 * width);
        let chroma = yuv.u.par_chunks_exact_mut(width / 2).zip(yuv.v.par_chunks_exact_mut(width / 2));
        pairs.zip(luma).zip(chroma).for_each(|((rgb, y), (u, v))| {
            // The matrix in 1/65536ths, with the 219/255 and 224/255 of video.
            for (y, [r, g, b, _]) in y.iter_mut().zip(rgb) {
                let [r, g, b] = [r, g, b].map(|&c| i32::from(c));
                *y = ((11966 * r + 40254 * g + 4064 * b + (16 << 16) + (1 << 15)) >> 16) as u8;
            }
            let (above, below) = rgb.split_at(width);
            for (i, (u, v)) in u.iter_mut().zip(v).enumerate() {
                let four = [above[2 * i], above[2 * i + 1], below[2 * i], below[2 * i + 1]];
                let [r, g, b] = [0, 1, 2].map(|c| four.iter().map(|p| i32::from(p[c])).sum::<i32>());
                let level = |sum: i32| ((sum + (128 << 18) + (1 << 17)) >> 18).clamp(0, 255) as u8;
                *u = level(-6596 * r - 22189 * g + 28785 * b);
                *v = level(28785 * r - 26145 * g - 2640 * b);
            }
        });
        yuv
    }
}

/// An encoded picture or piece of sound, and when it starts.
struct Sample {
    data: Vec<u8>,
    ms: u64,
    /// It stands on its own.
    key: bool,
}

/// Encodes the pictures as they come, beside whoever draws them.
fn encode_pictures((width, height): (usize, usize), fps: u32, pictures: Receiver<Yuv>) -> Result<Vec<Sample>> {
    // With more cores it would take 0.7 GB more, for the same film no sooner.
    let parallel = if std::thread::available_parallelism().is_ok_and(|n| n.get() > 11) { 4 } else { 0 };
    let settings = cs2_av1::Settings { width, height, fps, preset: PRESET, quality: QUALITY, key_every: KEY_EVERY, parallel };
    let mut encoder = cs2_av1::Encoder::new(settings)?;
    let mut samples = Vec::new();
    let (mut sent, mut all) = (0, false);
    while !all {
        match pictures.recv() {
            Ok(yuv) => {
                encoder.send(&yuv.y, &yuv.u, &yuv.v)?;
                sent += 1;
            }
            Err(_) => {
                encoder.close()?;
                all = true;
            }
        }
        while let Some(packet) = encoder.receive()? {
            ensure!(packet.number == samples.len() as i64, "the encoder mixed up the pictures");
            let ms = (packet.number as u64 * 1000 + u64::from(fps) / 2) / u64::from(fps);
            samples.push(Sample { data: without_delimiters(&packet.data)?, ms, key: packet.key });
        }
    }
    ensure!(samples.len() == sent, "the encoder dropped a picture");
    Ok(samples)
}

/// A unit (OBU) of AV1 data: what kind, all of it, and what is in it.
type Unit<'a> = (u8, &'a [u8], &'a [u8]);

fn units(mut data: &[u8]) -> Result<Vec<Unit<'_>>> {
    let mut units = Vec::new();
    while let Some(&head) = data.first() {
        // Every unit says how long it is, in 7 bits a byte, the lowest first.
        ensure!(head & 2 != 0, "an AV1 unit without its size");
        let start = 1 + usize::from(head >> 2 & 1);
        let (mut size, mut at) = (0usize, start);
        loop {
            let byte = *data.get(at).context("an AV1 unit is cut off")?;
            size |= usize::from(byte & 127) << (7 * (at - start));
            at += 1;
            if byte < 128 {
                break;
            }
            ensure!(at - start < 5, "an AV1 unit too large");
        }
        let unit = data.get(..at + size).context("an AV1 unit is cut off")?;
        units.push((head >> 3 & 15, unit, &unit[at..]));
        data = &data[unit.len()..];
    }
    Ok(units)
}

/// The mark between pictures, which Matroska has its own way for.
const DELIMITER: u8 = 2;
const SEQUENCE: u8 = 1;

fn without_delimiters(data: &[u8]) -> Result<Vec<u8>> {
    Ok(units(data)?.into_iter().filter(|u| u.0 != DELIMITER).flat_map(|u| u.1).copied().collect())
}

/// What a player has to know before the first picture ("av1C").
fn av1_settings(first: &[u8]) -> Result<Vec<u8>> {
    let units = units(first)?;
    let (_, whole, inside) = units.iter().find(|u| u.0 == SEQUENCE).context("the video doesn't say what it is")?;
    let mut at = 0;
    let mut bits = |count: usize| {
        (0..count).try_fold(0u32, |sum, _| {
            let byte = inside.get(at / 8)?;
            at += 1;
            Some(sum << 1 | u32::from(byte >> (7 - (at - 1) % 8) & 1))
        })
    };
    let mut read = || -> Option<[u32; 4]> {
        let profile = bits(3)?;
        let still = bits(1)? + bits(1)?;
        let timed = bits(1)? == 1;
        if timed {
            // How long a picture is, in two numbers, and that all are as long.
            bits(32)?;
            bits(32)?;
            if bits(1)? == 1 {
                let zeros = (0..32).take_while(|_| bits(1) == Some(0)).count();
                bits(zeros)?;
            }
        }
        // A model of the decoder's buffers changes what follows: ours has none.
        let model = if timed { bits(1)? } else { 0 };
        bits(1)?;
        // Operating points less one: our film has one, for all of it.
        let points = bits(5)?;
        bits(12)?;
        let level = bits(5)?;
        let tier = if level > 7 { bits(1)? } else { 0 };
        Some([profile, still + model + points, level, tier])
    };
    let [profile, other, level, tier] = read().context("the video's description is cut off")?;
    ensure!(profile == 0 && other == 0, "the video's description isn't the one expected");
    // 8 bits, and colours at half the size both ways.
    let mut settings = vec![0x81, (profile << 5 | level) as u8, (tier << 7) as u8 | 0b1100, 0];
    settings.extend(*whole);
    Ok(settings)
}

struct Audio {
    samples: Vec<Sample>,
    /// Sound the decoder makes before the first real sample.
    lead: usize,
    /// Silence after the last one, to fill the last piece.
    spare: usize,
}

fn encode_sound(sound: &Stereo) -> Result<Audio> {
    ensure!(sound.rate == OPUS_RATE, "the sound must have {OPUS_RATE} samples a second");
    let mut encoder = opus::Encoder::new(OPUS_RATE, opus::Channels::Stereo, opus::Application::Audio)?;
    encoder.set_bitrate(opus::Bitrate::Bits(SOUND_BITS))?;
    encoder.set_complexity(10)?;
    let lead = encoder.get_lookahead()? as usize;
    let length = sound.left.len().min(sound.right.len());
    if length == 0 {
        return Ok(Audio { samples: Vec::new(), lead, spare: 0 });
    }
    let pieces = (lead + length).div_ceil(PIECE);
    let mut samples = Vec::with_capacity(pieces);
    let mut both = vec![0.0f32; 2 * PIECE];
    for piece in 0..pieces {
        for (i, pair) in both.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let at = piece * PIECE + i;
            *pair = if at < length { [sound.left[at], sound.right[at]] } else { [0.0; 2] };
        }
        samples.push(Sample { data: encoder.encode_vec_float(&both, 4000)?, ms: piece as u64 * 20, key: true });
    }
    Ok(Audio { samples, lead, spare: pieces * PIECE - lead - length })
}

pub struct Encoder {
    path: PathBuf,
    size: (usize, usize),
    fps: u32,
    pictures: Option<SyncSender<Yuv>>,
    worker: Option<JoinHandle<Result<Vec<Sample>>>>,
}

impl Encoder {
    /// `width` and `height` must be even.
    pub fn create(path: &Path, width: usize, height: usize, fps: u32) -> Result<Encoder> {
        ensure!(width.is_multiple_of(2) && height.is_multiple_of(2), "a film's sides must be even");
        let (send, receive) = sync_channel(WAITING);
        let worker = std::thread::Builder::new().name("film encoder".into()).spawn(move || encode_pictures((width, height), fps, receive))?;
        Ok(Encoder { path: path.to_owned(), size: (width, height), fps, pictures: Some(send), worker: Some(worker) })
    }

    pub fn frame(&mut self, picture: &Picture) -> Result<()> {
        ensure!((picture.width, picture.height) == self.size, "a picture of another size than the film");
        let sent = self.pictures.as_ref().map(|to| to.send(Yuv::of(picture)));
        if !matches!(sent, Some(Ok(()))) {
            self.video()?;
            return Err(anyhow!("the encoder stopped early"));
        }
        Ok(())
    }

    fn video(&mut self) -> Result<Vec<Sample>> {
        self.pictures = None;
        let worker = self.worker.take().context("the film is finished already")?;
        worker.join().map_err(|_| anyhow!("the encoder crashed"))?
    }

    /// Encodes the sound and writes the file.
    pub fn finish(mut self, sound: &Stereo) -> Result<()> {
        let audio = encode_sound(sound)?;
        let video = self.video()?;
        ensure!(!video.is_empty(), "a film without pictures");
        let part = self.path.with_extension("part");
        let mut file = BufWriter::new(File::create(&part).with_context(|| format!("writing {}", part.display()))?);
        webm(&mut file, self.size, self.fps, &video, &audio)?;
        file.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        std::fs::rename(&part, &self.path)
            .with_context(|| format!("{} can't be replaced: is it open in a player?", self.path.display()))
    }
}

/// An element of the file: its name, its size and what is in it.
fn element(name: u32, inside: &[u8]) -> Vec<u8> {
    let mut out = named(name);
    out.extend(size(inside.len()));
    out.extend(inside);
    out
}

/// A name without the zero bytes before it: a name's first bits say its length.
fn named(name: u32) -> Vec<u8> {
    name.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect()
}

/// Always in 8 bytes, so that nothing moves when a number changes.
fn size(bytes: usize) -> [u8; 8] {
    (1 << 56 | bytes as u64).to_be_bytes()
}

fn number(name: u32, value: u64) -> Vec<u8> {
    element(name, &value.to_be_bytes())
}

fn group(name: u32, parts: &[Vec<u8>]) -> Vec<u8> {
    element(name, &parts.concat())
}

const PICTURES: u8 = 1;
const SOUND: u8 = 2;
const SEEK_HEAD: u32 = 0x114D_9B74;
const INFO: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const CUES: u32 = 0x1C53_BB6B;
const CLUSTER: u32 = 0x1F43_B675;

fn nanoseconds(samples: usize) -> u64 {
    samples as u64 * 1_000_000_000 / u64::from(OPUS_RATE)
}

fn tracks((width, height): (usize, usize), fps: u32, video: &[Sample], audio: &Audio) -> Result<Vec<u8>> {
    let track = |id: u8, kind: u64, codec: &str, settings: &[u8], more: &[Vec<u8>]| {
        let parts = [
            number(0xD7, id.into()),
            number(0x73C5, id.into()),
            number(0x83, kind),
            // No lacing, and no language.
            number(0x9C, 0),
            element(0x22_B59C, b"und"),
            element(0x86, codec.as_bytes()),
            element(0x63A2, settings),
        ];
        group(0xAE, &[parts.concat(), more.concat()])
    };
    // BT.709 throughout, 16 to 235.
    let colour = group(0x55B0, &[number(0x55B1, 1), number(0x55B9, 1), number(0x55BA, 1), number(0x55BB, 1)]);
    let picture = group(0xE0, &[number(0xB0, width as u64), number(0xBA, height as u64), number(0x9A, 2), colour]);
    let each = number(0x23_E383, 1_000_000_000 / u64::from(fps));
    let mut all = vec![track(PICTURES, 1, "V_AV1", &av1_settings(&video[0].data)?, &[each, picture])];
    if !audio.samples.is_empty() {
        // "OpusHead", RFC 7845: version, channels, what to skip, rate, gain, order.
        let mut head = b"OpusHead\x01\x02".to_vec();
        head.extend((audio.lead as u16).to_le_bytes());
        head.extend(OPUS_RATE.to_le_bytes());
        head.extend([0, 0, 0]);
        let sound = group(0xE1, &[element(0xB5, &f64::from(OPUS_RATE).to_be_bytes()), number(0x9F, 2)]);
        // What to skip at the start, and what to decode before a place to seek to.
        let skip = [number(0x56AA, nanoseconds(audio.lead)), number(0x56BB, 80_000_000)];
        all.push(track(SOUND, 2, "A_OPUS", &head, &[skip.concat(), sound]));
    }
    Ok(group(TRACKS, &all))
}

/// The pictures and sounds from one picture that stands on its own to the next.
fn cluster(start: u64, samples: &[(u8, &Sample)], spare: Option<u64>) -> Vec<u8> {
    let mut inside = number(0xE7, start);
    for (i, (track, sample)) in samples.iter().enumerate() {
        let mut block = vec![0x80 | track];
        block.extend(((sample.ms - start) as i16).to_be_bytes());
        match spare {
            // Only the last piece of sound has some to throw away.
            Some(spare) if i + 1 == samples.len() => {
                block.push(0);
                block.extend(&sample.data);
                inside.extend(group(0xA0, &[element(0xA1, &block), number(0x75A2, spare)]));
            }
            _ => {
                block.push(if sample.key { 0x80 } else { 0 });
                block.extend(&sample.data);
                inside.extend(element(0xA3, &block));
            }
        }
    }
    element(CLUSTER, &inside)
}

/// Writes the whole file: what is in it and where first, then the clusters.
fn webm(out: &mut impl Write, size_of: (usize, usize), fps: u32, video: &[Sample], audio: &Audio) -> Result<()> {
    let starts: Vec<u64> = video.iter().filter(|s| s.key).map(|s| s.ms).collect();
    ensure!(starts.first() == Some(&0), "the film doesn't start with a whole picture");
    let mut all: Vec<(u8, &Sample)> = video.iter().map(|s| (PICTURES, s)).chain(audio.samples.iter().map(|s| (SOUND, s))).collect();
    all.sort_by_key(|(track, sample)| (sample.ms, *track));
    let last_sound = all.iter().rposition(|(track, _)| *track == SOUND);
    let mut clusters = Vec::new();
    let mut from = 0;
    for (i, &start) in starts.iter().enumerate() {
        let to = starts.get(i + 1).map_or(all.len(), |&next| all.partition_point(|(_, s)| s.ms < next));
        // The block with the sound to throw away closes its cluster.
        match last_sound.filter(|at| audio.spare > 0 && (from..to).contains(at)) {
            Some(at) => {
                all[at..to].rotate_left(1);
                clusters.push((start, cluster(start, &all[from..to], Some(nanoseconds(audio.spare)))));
            }
            None => clusters.push((start, cluster(start, &all[from..to], None))),
        }
        from = to;
    }

    let pictures = video.len() as f64 * 1000.0 / f64::from(fps);
    let sounds = (audio.samples.len() * PIECE - audio.lead.min(audio.samples.len() * PIECE) - audio.spare) as f64 * 1000.0 / f64::from(OPUS_RATE);
    let app = |name: u32| element(name, b"PremTrackBtw");
    // Times are in milliseconds.
    let info = group(INFO, &[number(0x2A_D7B1, 1_000_000), element(0x4489, &pictures.max(sounds).to_be_bytes()), app(0x4D80), app(0x5741)]);
    let tracks = tracks(size_of, fps, video, audio)?;
    let cues = |mut at: usize| {
        let points: Vec<Vec<u8>> = clusters
            .iter()
            .map(|(start, cluster)| {
                let place = group(0xB7, &[number(0xF7, PICTURES.into()), number(0xF1, at as u64)]);
                at += cluster.len();
                group(0xBB, &[number(0xB3, *start), place])
            })
            .collect();
        group(CUES, &points)
    };
    let seek = |places: [(u32, usize); 3]| {
        let one = |(name, at): (u32, usize)| group(0x4DBB, &[element(0x53AB, &named(name)), number(0x53AC, at as u64)]);
        group(SEEK_HEAD, &places.map(one))
    };
    // Both are as long whatever the places in them are, which count from here.
    let info_at = seek([(INFO, 0), (TRACKS, 0), (CUES, 0)]).len();
    let tracks_at = info_at + info.len();
    let cues_at = tracks_at + tracks.len();
    let first = cues_at + cues(0).len();
    let front = [seek([(INFO, info_at), (TRACKS, tracks_at), (CUES, cues_at)]), info, tracks, cues(first)].concat();

    // Version 1 of EBML, names up to 4 bytes and sizes up to 8; WebM version 4,
    // which one that knows version 2 can read.
    let versions = [(0x4286, 1), (0x42F7, 1), (0x42F2, 4), (0x42F3, 8)].map(|(name, value)| number(name, value)).concat();
    let kind = [element(0x4282, b"webm"), number(0x4287, 4), number(0x4285, 2)].concat();
    out.write_all(&group(0x1A45_DFA3, &[versions, kind]))?;
    out.write_all(&named(0x1853_8067))?;
    out.write_all(&size(front.len() + clusters.iter().map(|(_, c)| c.len()).sum::<usize>()))?;
    out.write_all(&front)?;
    for (_, cluster) in &clusters {
        out.write_all(cluster)?;
    }
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grey_white_and_colours_become_video_levels() {
        let yuv = |rgb: [u8; 3]| {
            let mut p = Picture::new(2, 2);
            p.pixels.fill([rgb[0], rgb[1], rgb[2], 255]);
            let yuv = Yuv::of(&p);
            (yuv.y[0], yuv.u[0], yuv.v[0])
        };
        assert_eq!(yuv([0, 0, 0]), (16, 128, 128));
        assert_eq!(yuv([255, 255, 255]), (235, 128, 128));
        assert_eq!(yuv([255, 0, 0]), (63, 102, 240));
        assert_eq!(yuv([0, 0, 255]), (32, 240, 118));
    }

    /// Names, and where what is in each starts and ends.
    fn inside(file: &[u8], (mut at, end): (usize, usize)) -> Vec<(u32, (usize, usize))> {
        let mut found = Vec::new();
        while at < end {
            let long = file[at].leading_zeros() as usize + 1;
            let name = file[at..at + long].iter().fold(0, |sum, b| sum << 8 | u32::from(*b));
            let start = at + long + 8;
            let size = u64::from_be_bytes(file[start - 8..start].try_into().unwrap()) & !(1 << 56);
            at = start + size as usize;
            found.push((name, (start, at)));
        }
        assert_eq!(at, end, "everything ends where what it is in does");
        found
    }

    #[test]
    fn the_index_comes_first_and_says_where_everything_is() {
        // A sequence header as our films have: profile 0, level 4.0.
        let header = [0x0A, 4, 0, 0, 0, 0x40];
        let video: Vec<Sample> = (0..100).map(|i| Sample { data: header.to_vec(), ms: i * 1000 / 30, key: i % 65 == 0 }).collect();
        let samples = (0..170).map(|i| Sample { data: vec![b'A'; 40], ms: i * 20, key: true }).collect();
        let audio = Audio { samples, lead: 312, spare: 500 };
        let mut file = Vec::new();
        webm(&mut file, (1080, 1920), 30, &video, &audio).unwrap();
        let whole = inside(&file, (0, file.len()));
        let segment = whole[1].1;
        let parts = inside(&file, segment);
        assert_eq!(parts.iter().map(|p| p.0).collect::<Vec<_>>(), [SEEK_HEAD, INFO, TRACKS, CUES, CLUSTER, CLUSTER]);
        let value = |(from, to): (usize, usize)| file[from..to].iter().fold(0usize, |sum, b| sum << 8 | usize::from(*b));
        // Where an element's name is: 4 bytes of it and 8 of size before its inside.
        let begins: Vec<usize> = parts.iter().map(|p| p.1.0 - 12 - segment.0).collect();
        let seeks: Vec<usize> = inside(&file, parts[0].1).iter().map(|s| value(inside(&file, s.1)[1].1)).collect();
        assert_eq!(seeks, begins[1..4]);
        let cues: Vec<usize> = inside(&file, parts[3].1).iter().map(|c| value(inside(&file, inside(&file, c.1)[1].1)[1].1)).collect();
        assert_eq!(cues, begins[4..]);
        let blocks: usize = parts[4..].iter().map(|c| inside(&file, c.1).len() - 1).sum();
        assert_eq!(blocks, 270, "every picture and every sound is in it");
        let last = inside(&file, parts[5].1).last().unwrap().1;
        assert_eq!(value(inside(&file, last)[1].1), 10_416_666, "500 samples to throw away");
    }

    #[test]
    fn a_film_is_whole_from_its_pictures_to_its_file() {
        let path = std::env::temp_dir().join(format!("cs2-film-encode-{}.webm", std::process::id()));
        let mut film = Encoder::create(&path, 320, 180, 30).unwrap();
        for i in 0..70u8 {
            let mut picture = Picture::new(320, 180);
            picture.pixels.fill([i, 2 * i, 90, 255]);
            film.frame(&picture).unwrap();
        }
        let tone: Vec<f32> = (0..112_000).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        film.finish(&Stereo { rate: 48_000, left: tone.clone(), right: tone }).unwrap();
        let file = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let parts = inside(&file, inside(&file, (0, file.len()))[1].1);
        assert_eq!(parts.iter().filter(|p| p.0 == CLUSTER).count(), 2);
    }

    #[test]
    fn units_know_their_size() {
        let two = [0x12, 0, 0x0A, 0x81, 0x00, 7];
        assert_eq!(without_delimiters(&two).unwrap(), [0x0A, 0x81, 0x00, 7]);
        assert!(units(&[0x0A, 9, 1]).is_err());
    }
}
