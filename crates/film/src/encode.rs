//! Writes the film as the mp4 that TikTok takes best: H.264 pictures and
//! AAC-LC sound, the index first ("faststart").
//!
//! What is used, and why (looked up on 30 Dec 2026):
//! - Pictures: OpenH264. Its source is BSD, but H.264 is still under patents in
//!   some countries (the USA into 2027 and later). Cisco pays the patent pool
//!   for its own build when it is downloaded to the user's computer apart from
//!   the app, the user can turn it off, and the app shows the words in
//!   [`CREDIT`] and Cisco's licence there
//!   (<https://www.openh264.org/BINARY_LICENSE.txt>). It covers a consumer's
//!   personal, unpaid use of the film. So nothing of it is in the app:
//!   [`codec`] fetches it. x264 is GPL, and AV1 (rav1e, SVT-AV1) isn't among
//!   the formats TikTok's upload guide lists.
//! - Sound: `ruaac` (MIT, plain Rust). AAC-LC dates from 1997 and its patents
//!   have run out by age, unlike the later HE-AAC, which this doesn't use.
//!   fdk-aac's licence grants no patents and is not a standard free licence.

use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::JoinHandle;

use anyhow::{Context, Result, anyhow, ensure};
use openh264::encoder::{
    BitRate, Complexity, EncoderConfig, FrameRate, FrameType, IntraFramePeriod, Level, Profile, QpRange, RateControlMode, UsageType,
    VuiConfig,
};
use openh264::formats::YUVSource;
use rayon::prelude::*;

use crate::plan::Picture;
use crate::sound::Stereo;

/// Cisco's licence asks for these words where the user can turn the codec off.
pub const CREDIT: &str = "OpenH264 Video Codec provided by Cisco Systems, Inc.";

/// Keeps a minute of film under 60 MB; at 1920x1080 the codec's own loss is
/// then about 41 dB PSNR (SSIM 0.97), against 42.5 dB at 10 million.
const VIDEO_BITS: u32 = 7_500_000;
const AUDIO_BITS: u32 = 192_000;
/// A picture that stands on its own every two seconds, for seeking.
const KEY_SECONDS: u32 = 2;
/// OpenH264's `ENCODER_OPTION_TRACE_LEVEL`, which its crate keeps to itself.
const TRACE_LEVEL: i32 = 25;
/// Pictures waiting to be encoded, at 3 MB each.
const WAITING: usize = 8;

/// The file name of Cisco's build for this computer.
fn codec_name() -> Result<&'static str> {
    Ok(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "openh264-2.7.0-win64.dll",
        ("windows", "aarch64") => "openh264-2.7.0-win-arm64.dll",
        ("linux", "x86_64") => "libopenh264-2.7.0-linux64.8.so",
        ("linux", "aarch64") => "libopenh264-2.7.0-linux-arm64.8.so",
        ("macos", "aarch64") => "libopenh264-2.7.0-mac-arm64.dylib",
        ("macos", "x86_64") => "libopenh264-2.7.0-mac-x64.dylib",
        (os, arch) => return Err(anyhow!("there is no OpenH264 for {os} on {arch}")),
    })
}

/// Cisco's OpenH264 in `dir`, downloaded from Cisco the first time. Loading it
/// checks it against the known builds.
pub fn codec(dir: &Path) -> Result<PathBuf> {
    let name = codec_name()?;
    // Windows looks for a library of a relative path in other places first.
    let dir = &std::path::absolute(dir)?;
    let path = dir.join(name);
    if path.exists() {
        return Ok(path);
    }
    std::fs::create_dir_all(dir)?;
    let url = format!("http://ciscobinary.openh264.org/{name}.bz2");
    let mut response = ureq::get(&url).call().with_context(|| format!("downloading {url}"))?;
    let mut library = Vec::new();
    let packed = response.body_mut().as_reader();
    bzip2::read::BzDecoder::new(packed).take(32 << 20).read_to_end(&mut library).context("unpacking OpenH264")?;
    let part = dir.join(format!("{name}.part"));
    std::fs::write(&part, library)?;
    openh264::OpenH264API::from_blob_path(&part).context("Cisco's OpenH264 came broken")?;
    std::fs::rename(&part, &path)?;
    Ok(path)
}

/// A picture as the codec takes it: 4:2:0, BT.709, 16 to 235.
struct Yuv {
    width: usize,
    height: usize,
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

impl YUVSource for Yuv {
    fn dimensions(&self) -> (usize, usize) {
        (self.width, self.height)
    }
    fn strides(&self) -> (usize, usize, usize) {
        (self.width, self.width / 2, self.width / 2)
    }
    fn y(&self) -> &[u8] {
        &self.y
    }
    fn u(&self) -> &[u8] {
        &self.u
    }
    fn v(&self) -> &[u8] {
        &self.v
    }
}

impl Yuv {
    fn of(picture: &Picture) -> Yuv {
        let (width, height) = (picture.width, picture.height);
        let mut yuv = Yuv { width, height, y: vec![0; width * height], u: vec![0; width * height / 4], v: vec![0; width * height / 4] };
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

/// One encoded picture or stretch of sound.
struct Sample {
    data: Vec<u8>,
    key: bool,
}

struct Video {
    samples: Vec<Sample>,
    sps: Vec<u8>,
    pps: Vec<u8>,
}

/// Encodes the pictures as they come, beside whoever draws them.
fn encode_pictures(codec: &Path, fps: u32, pictures: Receiver<Yuv>) -> Result<Video> {
    let api = openh264::OpenH264API::from_blob_path(codec).with_context(|| format!("loading {}", codec.display()))?;
    let config = EncoderConfig::new()
        .bitrate(BitRate::from_bps(VIDEO_BITS))
        .max_frame_rate(FrameRate::from_hz(fps as f32))
        .rate_control_mode(RateControlMode::Quality)
        .skip_frames(false)
        .usage_type(UsageType::CameraVideoRealTime)
        .profile(Profile::High)
        .level(Level::Level_4_2)
        .complexity(Complexity::Medium)
        .qp(QpRange::new(10, 40))
        .intra_frame_period(IntraFramePeriod::from_num_frames(KEY_SECONDS * fps))
        .background_detection(false)
        .num_threads(1)
        .vui(VuiConfig::bt709());
    let mut encoder = openh264::encoder::Encoder::with_api_config(api, config)?;
    // It warns on the error output about settings it corrects by itself, and
    // does so before the crate tells it to be quiet, at the first picture.
    let mut quiet = 0i32;
    // SAFETY: this option takes a pointer to an int, reads it at once, and can
    // be set before the encoder is started.
    unsafe {
        let _ = encoder.raw_api().set_option(TRACE_LEVEL, (&raw mut quiet).cast());
    }
    let mut video = Video { samples: Vec::new(), sps: Vec::new(), pps: Vec::new() };
    for yuv in pictures {
        let coded = encoder.encode(&yuv)?;
        let key = matches!(coded.frame_type(), FrameType::IDR);
        let mut data = Vec::new();
        for layer in (0..coded.num_layers()).filter_map(|l| coded.layer(l)) {
            for unit in (0..layer.nal_count()).filter_map(|n| layer.nal_unit(n)) {
                // Without the start code, 00 00 01 or 00 00 00 01.
                let start = unit.iter().position(|&b| b == 1).map_or(0, |i| i + 1);
                let unit = &unit[start..];
                match unit.first().map(|b| b & 31) {
                    Some(7) => video.sps = unit.to_vec(),
                    Some(8) => video.pps = unit.to_vec(),
                    _ => {
                        data.extend((unit.len() as u32).to_be_bytes());
                        data.extend(unit);
                    }
                }
            }
        }
        ensure!(!data.is_empty(), "the codec dropped a picture");
        video.samples.push(Sample { data, key });
    }
    Ok(video)
}

struct Audio {
    samples: Vec<Sample>,
    config: Vec<u8>,
    /// Sound the decoder makes before the first real sample.
    lead: usize,
    /// Real samples.
    length: usize,
    rate: u32,
}

fn encode_sound(sound: &Stereo) -> Result<Audio> {
    let options = ruaac::EncoderOptions::new(sound.rate, 2).bitrate(AUDIO_BITS).bandwidth(19_000);
    let mut encoder = ruaac::AacEncoder::new(&options).map_err(|e| anyhow!("{e:?}"))?;
    let config = encoder.config().to_bytes().to_vec();
    let length = sound.left.len().min(sound.right.len());
    let (mut samples, mut unit, mut both) = (Vec::new(), Vec::new(), vec![0.0f32; 2048]);
    for start in (0..length).step_by(1024) {
        for (part, channel) in both.chunks_exact_mut(1024).zip([&sound.left, &sound.right]) {
            let some = &channel[start..length.min(start + 1024)];
            part.fill(0.0);
            part[..some.len()].copy_from_slice(some);
        }
        if encoder.encode(&both, &mut unit).map_err(|e| anyhow!("{e:?}"))? {
            samples.push(Sample { data: std::mem::take(&mut unit), key: true });
        }
    }
    while encoder.finish(&mut unit).map_err(|e| anyhow!("{e:?}"))? {
        samples.push(Sample { data: std::mem::take(&mut unit), key: true });
    }
    Ok(Audio { samples, config, lead: encoder.priming(), length, rate: sound.rate })
}

pub struct Encoder {
    path: PathBuf,
    size: (usize, usize),
    fps: u32,
    pictures: Option<SyncSender<Yuv>>,
    worker: Option<JoinHandle<Result<Video>>>,
}

impl Encoder {
    /// `codec` is what [`codec`] returned. `width` and `height` must be even.
    pub fn create(path: &Path, codec: &Path, width: usize, height: usize, fps: u32) -> Result<Encoder> {
        ensure!(width % 2 == 0 && height % 2 == 0, "a film's sides must be even");
        let (send, receive) = sync_channel(WAITING);
        let codec = codec.to_owned();
        let worker = std::thread::Builder::new().name("film encoder".into()).spawn(move || encode_pictures(&codec, fps, receive))?;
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

    fn video(&mut self) -> Result<Video> {
        self.pictures = None;
        let worker = self.worker.take().context("the film is finished already")?;
        worker.join().map_err(|_| anyhow!("the encoder crashed"))?
    }

    /// Encodes the sound and writes the file.
    pub fn finish(mut self, sound: &Stereo) -> Result<()> {
        let audio = encode_sound(sound)?;
        let video = self.video()?;
        ensure!(!video.samples.is_empty(), "a film without pictures");
        let part = self.path.with_extension("part");
        let mut file = BufWriter::new(File::create(&part).with_context(|| format!("writing {}", part.display()))?);
        mp4(&mut file, self.size, self.fps, &video, &audio)?;
        file.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        std::fs::rename(&part, &self.path)
            .with_context(|| format!("{} can't be replaced: is it open in a player?", self.path.display()))
    }
}

/// An mp4 box: its size, its name and what is in it.
fn boxed(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let size = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    out.extend((size as u32).to_be_bytes());
    out.extend(name);
    parts.iter().for_each(|p| out.extend(*p));
    out
}

/// Numbers of 32 bits, highest byte first.
fn words(numbers: &[u32]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_be_bytes()).collect()
}

/// The film's own clock, in ticks a second.
const CLOCK: u32 = 1000;
const UNTURNED: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

/// A track, before it is known where its chunks lie.
struct Track<'a> {
    id: u32,
    samples: &'a [Sample],
    /// Samples per chunk: about half a second, so both tracks lie side by side.
    chunk: usize,
    /// The track's clock, and how long a sample is in it.
    clock: u32,
    each: u32,
    /// What to leave out at the start, and how long to play after, in its clock.
    skip: u32,
    play: u64,
    /// `hdlr` type and name, media header, sample description.
    kind: &'static [u8; 4],
    media: Vec<u8>,
    entry: Vec<u8>,
    size: (u32, u32),
}

impl Track<'_> {
    fn chunks(&self) -> impl Iterator<Item = &[Sample]> {
        self.samples.chunks(self.chunk)
    }

    fn seconds(&self) -> f64 {
        self.play as f64 / f64::from(self.clock)
    }

    fn boxes(&self, offsets: &[u32]) -> Vec<u8> {
        let count = self.samples.len() as u32;
        let list = |numbers: &[u32]| [words(&[0, numbers.len() as u32]), words(numbers)].concat();
        let film_ticks = (self.seconds() * f64::from(CLOCK)).round() as u32;
        let mut head = words(&[7, 0, 0, self.id, 0, film_ticks, 0, 0, 0, if self.kind == b"soun" { 0x0100_0000 } else { 0 }]);
        head.extend(words(&UNTURNED));
        head.extend(words(&[self.size.0 << 16, self.size.1 << 16]));
        let edit = boxed(b"edts", &[&boxed(b"elst", &[&words(&[0, 1, film_ticks, self.skip, 0x10000])])]);
        // "und": no language.
        let media_head = boxed(b"mdhd", &[&words(&[0, 0, 0, self.clock, count * self.each, 0x55C4_0000])]);
        let handler = boxed(b"hdlr", &[&words(&[0, 0]), self.kind, &words(&[0, 0, 0]), b"PremTrackBtw\0"]);
        let here = boxed(b"dinf", &[&boxed(b"dref", &[&words(&[0, 1]), &boxed(b"url ", &[&words(&[1])])])]);
        let mut runs: Vec<u32> = Vec::new();
        for (i, chunk) in self.chunks().enumerate() {
            let same = runs.last_chunk::<3>().is_some_and(|run| run[1] == chunk.len() as u32);
            if !same {
                runs.extend([i as u32 + 1, chunk.len() as u32, 1]);
            }
        }
        let sizes: Vec<u32> = self.samples.iter().map(|s| s.data.len() as u32).collect();
        let mut table = vec![
            boxed(b"stsd", &[&words(&[0, 1]), &self.entry]),
            boxed(b"stts", &[&words(&[0, 1, count, self.each])]),
            boxed(b"stsc", &[&words(&[0, runs.len() as u32 / 3]), &words(&runs)]),
            boxed(b"stsz", &[&words(&[0, 0, count]), &words(&sizes)]),
            boxed(b"stco", &[&list(offsets)]),
        ];
        if self.samples.iter().any(|s| !s.key) {
            let keys: Vec<u32> = (1..).zip(self.samples).filter(|(_, s)| s.key).map(|(i, _)| i).collect();
            table.push(boxed(b"stss", &[&list(&keys)]));
        }
        let information = boxed(b"minf", &[&self.media, &here, &boxed(b"stbl", &[&table.concat()])]);
        boxed(b"trak", &[&boxed(b"tkhd", &[&head]), &edit, &boxed(b"mdia", &[&media_head, &handler, &information])])
    }
}

fn video_track(video: &Video, (width, height): (usize, usize), fps: u32) -> Track<'_> {
    let (sps, pps) = (&video.sps, &video.pps);
    let mut config = vec![1, sps[1], sps[2], sps[3], 0xFF, 0xE1];
    config.extend((sps.len() as u16).to_be_bytes());
    config.extend(sps);
    config.push(1);
    config.extend((pps.len() as u16).to_be_bytes());
    config.extend(pps);
    if sps[1] == 100 {
        // High profile says its colour format again: 4:2:0, 8 bits.
        config.extend([0xFD, 0xF8, 0xF8, 0]);
    }
    let mut entry = words(&[0, 1, 0, 0, 0, 0, (width as u32) << 16 | height as u32, 0x48_0000, 0x48_0000, 0]);
    entry.extend([0, 1]);
    entry.extend([0; 32]);
    entry.extend([0, 24, 0xFF, 0xFF]);
    let colour = [b"nclx".as_slice(), &[0, 1, 0, 1, 0, 1, 0]].concat();
    Track {
        id: 1,
        samples: &video.samples,
        chunk: fps as usize / 2,
        clock: fps * 512,
        each: 512,
        skip: 0,
        play: video.samples.len() as u64 * 512,
        kind: b"vide",
        media: boxed(b"vmhd", &[&words(&[1, 0, 0])]),
        entry: boxed(b"avc1", &[&entry, &boxed(b"avcC", &[&config]), &boxed(b"colr", &[&colour])]),
        size: (width as u32, height as u32),
    }
}

fn audio_track(audio: &Audio) -> Track<'_> {
    // The nested descriptions of MPEG-4 part 1: stream, decoder, its settings.
    let described = |tag: u8, inside: Vec<u8>| [vec![tag, inside.len() as u8], inside].concat();
    let bits = AUDIO_BITS.to_be_bytes();
    let decoder = [vec![0x40, 0x15, 0, 0x18, 0], bits.to_vec(), bits.to_vec(), described(5, audio.config.clone())].concat();
    let stream = [vec![0, 2, 0], described(4, decoder), described(6, vec![2])].concat();
    let mut entry = words(&[0, 1, 0, 0, 0x0002_0010, 0]);
    entry.extend(words(&[audio.rate << 16]));
    Track {
        id: 2,
        samples: &audio.samples,
        chunk: audio.rate as usize / 2 / 1024,
        clock: audio.rate,
        each: 1024,
        skip: audio.lead as u32,
        play: audio.length as u64,
        kind: b"soun",
        media: boxed(b"smhd", &[&words(&[0, 0])]),
        entry: boxed(b"mp4a", &[&entry, &boxed(b"esds", &[&words(&[0]), &described(3, stream)])]),
        size: (0, 0),
    }
}

/// Writes the whole file: the index first, then half a second of pictures, half
/// a second of sound, and so on.
fn mp4(out: &mut impl Write, size: (usize, usize), fps: u32, video: &Video, audio: &Audio) -> Result<()> {
    let mut tracks = vec![video_track(video, size, fps)];
    if !audio.samples.is_empty() {
        tracks.push(audio_track(audio));
    }
    let most = tracks.iter().map(|t| t.chunks().count()).max().unwrap_or(0);
    let order: Vec<(usize, &[Sample])> =
        (0..most).flat_map(|i| tracks.iter().enumerate().filter_map(move |(t, track)| Some((t, track.chunks().nth(i)?)))).collect();
    let bytes = |chunk: &[Sample]| chunk.iter().map(|s| s.data.len()).sum::<usize>();
    let total: usize = order.iter().map(|(_, chunk)| bytes(chunk)).sum();
    ensure!(total < 4_000_000_000, "the film is too large for its index");
    let kind = boxed(b"ftyp", &[b"isom", &words(&[0x200]), b"isomiso2avc1mp41"]);
    let index = |start: u32| {
        let mut offsets = vec![Vec::new(); tracks.len()];
        let mut at = start;
        for (track, chunk) in &order {
            offsets[*track].push(at);
            at += bytes(chunk) as u32;
        }
        let longest = tracks.iter().map(Track::seconds).fold(0.0, f64::max);
        let mut head = words(&[0, 0, 0, CLOCK, (longest * f64::from(CLOCK)).round() as u32, 0x10000, 0x0100_0000, 0, 0]);
        head.extend(words(&UNTURNED));
        head.extend(words(&[0, 0, 0, 0, 0, 0, tracks.len() as u32 + 1]));
        let inside: Vec<Vec<u8>> = tracks.iter().zip(&offsets).map(|(t, o)| t.boxes(o)).collect();
        boxed(b"moov", &[&boxed(b"mvhd", &[&head]), &inside.concat()])
    };
    // The index is as long whatever the offsets in it are.
    let start = kind.len() + index(0).len() + 8;
    out.write_all(&kind)?;
    out.write_all(&index(start as u32))?;
    out.write_all(&(total as u32 + 8).to_be_bytes())?;
    out.write_all(b"mdat")?;
    for sample in order.iter().flat_map(|(_, chunk)| chunk.iter()) {
        out.write_all(&sample.data)?;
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

    #[test]
    fn the_index_comes_first_and_says_where_everything_is() {
        let samples = |mark: u8, count: usize| (0..count).map(|i| Sample { data: vec![mark; 40 + i], key: i % 60 == 0 }).collect::<Vec<_>>();
        let video = Video { samples: samples(b'V', 100), sps: vec![0x67, 100, 0, 42, 1], pps: vec![0x68, 1] };
        let audio = Audio { samples: samples(b'A', 160), config: vec![0x11, 0x90], lead: 1024, length: 160_000, rate: 48_000 };
        let mut file = Vec::new();
        mp4(&mut file, (1080, 1920), 30, &video, &audio).unwrap();
        let find = |name: &[u8]| file.windows(4).enumerate().filter(|(_, w)| *w == name).map(|(i, _)| i).collect::<Vec<_>>();
        let word = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        assert!(find(b"moov")[0] < find(b"mdat")[0]);
        for (table, mark) in find(b"stco").into_iter().zip([b'V', b'A']) {
            for i in 0..word(table + 8) {
                let at = word(table + 12 + 4 * i);
                assert_eq!(file[at], mark, "chunk {i} starts with its own sample");
                assert_ne!(file[at - 1], mark, "chunk {i} starts where it starts");
            }
        }
    }

    #[test]
    fn a_box_knows_its_size() {
        assert_eq!(boxed(b"free", &[b"ab", b"c"]), b"\0\0\0\x0bfreeabc");
    }
}
