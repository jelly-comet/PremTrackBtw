//! The sounds of hits: made here, not recorded, and mixed as they play.

use std::f32::consts::TAU;
use std::sync::mpsc::{Receiver, Sender, channel};

use bevy::prelude::*;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, FromSample, I24, SampleFormat, SizedSample, SupportedBufferSize};
use cs2_drills::Volume;

use crate::Trainer;

/// As often as an AK-47 shoots, a held trigger ticks on a head to track, in seconds.
const CYCLE: f64 = 0.1;
/// The samples to ask for at a time: about 5 ms, so that a hit sounds as it happens.
const BLOCK: u32 = 256;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tone {
    /// A bullet that hit.
    Tick,
    /// The last one it took.
    Chime,
}

impl Tone {
    /// How loud it is `t` seconds after its start, from -1 to 1.
    fn at(self, t: f32) -> f32 {
        // A soft start: anything sudden clicks.
        let rise = |seconds: f32| (t / seconds).min(1.0);
        let ring = |pitch: f32, fades: f32| (TAU * pitch * t).sin() * (-t / fades).exp();
        match self {
            Tone::Tick => rise(0.003) * 0.14 * ring(1150.0, 0.012),
            // A fifth, the higher note shorter and only just there.
            Tone::Chime => rise(0.01) * (0.11 * ring(880.0, 0.06) + 0.02 * ring(1320.0, 0.035)),
        }
    }

    /// How long until nothing of it is heard, in seconds.
    fn length(self) -> f32 {
        match self {
            Tone::Tick => 0.1,
            Tone::Chime => 0.5,
        }
    }
}

fn gain(volume: Volume) -> f32 {
    match volume {
        Volume::Off => 0.0,
        Volume::Quiet => 0.12,
        Volume::Medium => 0.3,
        Volume::Loud => 0.7,
    }
}

/// The tones that play right now, and those to come.
struct Mixer {
    coming: Receiver<Tone>,
    playing: Vec<(Tone, f32)>,
    gain: f32,
    /// How long a sample is, in seconds.
    step: f32,
}

impl Mixer {
    fn new(coming: Receiver<Tone>, volume: Volume, rate: u32) -> Self {
        Mixer { coming, playing: Vec::with_capacity(16), gain: gain(volume), step: 1.0 / rate as f32 }
    }

    /// Fill a block of samples, the same for every channel.
    fn fill<T: SizedSample + FromSample<f32>>(&mut self, block: &mut [T], channels: usize) {
        self.playing.extend(self.coming.try_iter().map(|tone| (tone, 0.0)));
        for frame in block.chunks_mut(channels.max(1)) {
            let sum: f32 = self.playing.iter().map(|(tone, t)| tone.at(*t)).sum();
            self.playing.iter_mut().for_each(|(_, t)| *t += self.step);
            frame.fill(T::from_sample((sum * self.gain).clamp(-1.0, 1.0)));
        }
        self.playing.retain(|(tone, t)| *t < tone.length());
    }
}

/// Where tones go to be played: nowhere if sound is off or there is none.
#[derive(Resource)]
pub struct Sound(Option<Sender<Tone>>);

impl Sound {
    pub fn open(volume: Volume) -> Self {
        if volume == Volume::Off {
            return Sound(None);
        }
        let (send, coming) = channel();
        // Opening can take a moment, and what is opened stays on its thread.
        std::thread::spawn(move || match stream(coming, volume) {
            Ok(_open) => loop {
                std::thread::park();
            },
            Err(e) => eprintln!("prem-track-trainer: no sound: {e}"),
        });
        Sound(Some(send))
    }

    fn play(&self, tone: Tone) {
        if let Some(send) = &self.0 {
            // Without sound there is nobody to hear it.
            let _ = send.send(tone);
        }
    }
}

/// Start playing on the computer's usual output.
fn stream(coming: Receiver<Tone>, volume: Volume) -> Result<cpal::Stream, Box<dyn std::error::Error>> {
    let device = cpal::default_host().default_output_device().ok_or("there is no output")?;
    let supported = device.default_output_config()?;
    let mut config = supported.config();
    if let SupportedBufferSize::Range { min, max } = *supported.buffer_size() {
        config.buffer_size = BufferSize::Fixed(BLOCK.clamp(min, max.max(min)));
    }
    let mixer = Mixer::new(coming, volume, config.sample_rate);
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, config, mixer),
        SampleFormat::I16 => build::<i16>(&device, config, mixer),
        SampleFormat::I24 => build::<I24>(&device, config, mixer),
        SampleFormat::I32 => build::<i32>(&device, config, mixer),
        SampleFormat::U8 => build::<u8>(&device, config, mixer),
        other => return Err(format!("the output takes {other} samples").into()),
    }?;
    stream.play()?;
    Ok(stream)
}

fn build<T: SizedSample + FromSample<f32>>(device: &cpal::Device, config: cpal::StreamConfig, mut mixer: Mixer) -> Result<cpal::Stream, cpal::Error> {
    let channels = config.channels.into();
    device.build_output_stream(config, move |block: &mut [T], _: &_| mixer.fill(block, channels), |e| eprintln!("prem-track-trainer: sound: {e}"), None)
}

/// What was heard already: the bullets that hit, the heads that are done, and
/// when a held trigger ticks again.
#[derive(Default)]
pub struct Heard {
    landed: u32,
    cleared: u32,
    next: f64,
}

/// Play what hit in this frame.
pub fn play(trainer: Res<Trainer>, sound: Res<Sound>, mut heard: Local<Heard>) {
    if let Some(tone) = heard.new_tone(&trainer) {
        sound.play(tone);
    }
}

impl Heard {
    fn new_tone(&mut self, trainer: &Trainer) -> Option<Tone> {
        let session = &trainer.session;
        let (landed, cleared) = (session.landed(), session.outcome().cleared);
        let tone = if cleared > self.cleared {
            Some(Tone::Chime)
        } else {
            (landed > self.landed).then_some(Tone::Tick)
        };
        (self.landed, self.cleared) = (landed, cleared);
        // A new run starts at 0 again.
        if trainer.clock < self.next - CYCLE {
            self.next = 0.0;
        }
        let tracks = trainer.running() && trainer.held.contains(&true);
        if tracks && trainer.clock >= self.next && session.on_head() {
            self.next = trainer.clock + CYCLE;
            return Some(Tone::Tick);
        }
        tone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MOUSE;
    use bevy::input::ButtonState::Pressed;
    use cs2_drills::{Drill, EYE, Setup, View};

    const RATE: u32 = 48_000;

    fn played(tones: &[Tone], volume: Volume, seconds: f32) -> Vec<f32> {
        let (send, coming) = channel();
        tones.iter().for_each(|tone| send.send(*tone).unwrap());
        let mut mixer = Mixer::new(coming, volume, RATE);
        let mut out = vec![0.0; (seconds * RATE as f32) as usize];
        out.chunks_mut(BLOCK as usize).for_each(|block| mixer.fill(block, 1));
        assert!(mixer.playing.is_empty(), "it ends");
        out
    }

    #[test]
    fn tones_are_soft_and_start_and_end_without_a_click() {
        for tone in [Tone::Tick, Tone::Chime] {
            let out = played(&[tone], Volume::Loud, 0.6);
            let peak = out.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
            assert!((0.05..0.45).contains(&peak), "{tone:?}: {peak}");
            assert_eq!(out[0], 0.0);
            let last = (tone.length() * RATE as f32) as usize - 1;
            assert!(out[last].abs() < 0.001 && out.last() == Some(&0.0), "{tone:?}: {}", out[last]);
        }
        // Many at once don't get louder than the output can.
        assert!(played(&[Tone::Chime; 12], Volume::Loud, 0.6).iter().all(|s| s.abs() <= 1.0));
        assert!(played(&[Tone::Chime], Volume::Off, 0.6).iter().all(|s| *s == 0.0));
    }

    #[test]
    fn every_channel_plays_the_same() {
        let (send, coming) = channel();
        send.send(Tone::Tick).unwrap();
        let mut block = [0i16; 512];
        Mixer::new(coming, Volume::Medium, RATE).fill(&mut block, 2);
        assert!(block.chunks(2).all(|frame| frame[0] == frame[1]) && block.iter().any(|s| *s != 0));
    }

    #[test]
    fn a_24_bit_output_is_as_loud_as_any() {
        let loudest = |mixer: &mut Mixer| {
            let mut block = [I24::new(0).unwrap(); 4800];
            mixer.fill(&mut block, 1);
            block.iter().map(|s| s.inner().abs()).max().unwrap() as f32 / 8_388_608.0
        };
        let (send, coming) = channel();
        send.send(Tone::Tick).unwrap();
        let peak = played(&[Tone::Tick], Volume::Loud, 0.6).iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
        assert!((loudest(&mut Mixer::new(coming, Volume::Loud, RATE)) - peak).abs() < 0.001);
    }

    /// A trainer whose crosshair is on the head at `beside` degrees from it.
    fn aimed(drill: Drill, beside: f64) -> Trainer {
        let mut trainer = Trainer::new(Setup { drill, ..default() });
        trainer.trigger(MOUSE, Pressed, 0.0);
        trainer.trigger(MOUSE, bevy::input::ButtonState::Released, 0.0);
        let head = View::towards(EYE, trainer.session.figure().head);
        trainer.session.turn(-(head.yaw + beside) / 0.022, head.pitch / 0.022);
        trainer
    }

    #[test]
    fn hits_tick_and_the_last_one_chimes() {
        let mut heard = Heard::default();
        let mut trainer = aimed(Drill::Fixes, 0.0);
        let mut shoot = |trainer: &mut Trainer| {
            trainer.clock += 0.2;
            trainer.press(0.0);
            [heard.new_tone(trainer), heard.new_tone(trainer)]
        };
        let tones = [(); 3].map(|()| shoot(&mut trainer));
        assert_eq!(tones, [[Some(Tone::Tick), None], [Some(Tone::Tick), None], [Some(Tone::Chime), None]]);
        assert_eq!(shoot(&mut aimed(Drill::Flicks, 5.0)), [None, None], "beside it");
    }

    #[test]
    fn a_held_trigger_ticks_on_a_head_to_track() {
        let ticks = |beside: f64, holds: bool| {
            let (mut trainer, mut heard) = (aimed(Drill::Track, beside), Heard::default());
            if holds {
                trainer.trigger(MOUSE, Pressed, 0.0);
            }
            // The first frames, before they get anywhere.
            (0..5).filter(|i| {
                trainer.clock = 0.04 * f64::from(*i);
                heard.new_tone(&trainer).is_some()
            }).count()
        };
        assert_eq!((ticks(0.0, true), ticks(5.0, true), ticks(0.0, false)), (2, 0, 0));
    }
}
