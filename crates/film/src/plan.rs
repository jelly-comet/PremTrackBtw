//! What the parts hand each other: the plan of a film.
//!
//! Film time is in seconds from the film's first frame. `take` indexes the
//! rounds the film was made from.

use serde::{Deserialize, Serialize};

pub const FPS: u32 = 30;

/// The film's shape.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    /// 16:9, for a desktop screen and YouTube.
    #[default]
    Wide,
    /// 9:16, for TikTok, Reels and Shorts.
    Tall,
}

impl Shape {
    /// Width and height in pixels.
    pub fn size(self) -> [usize; 2] {
        match self {
            Shape::Wide => [1920, 1080],
            Shape::Tall => [1080, 1920],
        }
    }

    /// Width over height.
    pub fn aspect(self) -> f32 {
        let [width, height] = self.size();
        width as f32 / height as f32
    }

    /// The shares of the height, at the top and at the bottom, that the score
    /// and the captions lie over: who matters belongs between them. On a phone
    /// it is what TikTok covers.
    pub fn covered(self) -> [f32; 2] {
        match self {
            Shape::Wide => [0.115, 0.17],
            Shape::Tall => [0.15, 0.22],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Part {
    /// The first seconds, that make people stay.
    Hook,
    Best,
    Mistake,
    Outro,
}

/// A stretch of film that shows one round without a cut in time.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scene {
    pub part: Part,
    pub take: usize,
    pub start: f32,
    pub end: f32,
    /// `(film second, tick)`, straight lines between: speed, slow motion and
    /// freezes. Covers `start` to `end`; ticks never go back.
    pub time: Vec<(f32, f64)>,
}

/// One thing the voice says.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Line {
    pub part_of: Option<Part>,
    pub take: usize,
    /// As shown in the captions, and as given to the voice ("A K").
    pub text: String,
    pub spoken: String,
    /// The tick this line is about: the edit has the picture there while it
    /// is said.
    pub about: Option<i32>,
    pub claims: Vec<crate::claim::Claim>,
    /// How gladly it is left out when there is too much to say: 0 never.
    #[serde(default)]
    pub spare: u8,
    /// The template it was made from, to choose another one.
    #[serde(skip)]
    pub template: &'static str,
    /// Set by the edit. Words are `(start, end, word)` in film time.
    pub start: f32,
    pub end: f32,
    pub words: Vec<(f32, f32, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    /// The film's player, by Steam ID.
    pub hero: u64,
    pub map: String,
    /// Set by [`crate::make`] before the cameras are placed.
    #[serde(default)]
    pub shape: Shape,
    pub scenes: Vec<Scene>,
    pub lines: Vec<Line>,
    pub seconds: f32,
}

impl Plan {
    /// The scene at a film time, and the tick shown then.
    pub fn at(&self, second: f32) -> Option<(&Scene, f64)> {
        let scene = self.scenes.iter().find(|s| second >= s.start && second < s.end).or(self.scenes.last())?;
        let i = scene.time.partition_point(|p| p.0 <= second);
        let tick = match (i.checked_sub(1).map(|i| scene.time[i]), scene.time.get(i)) {
            (Some(a), Some(b)) => a.1 + (b.1 - a.1) * f64::from((second - a.0) / (b.0 - a.0)),
            (Some(a), None) => a.1,
            (None, Some(b)) => b.1,
            (None, None) => return None,
        };
        Some((scene, tick))
    }

    /// Whether a scene goes on with the part and the round of the one before it.
    pub fn goes_on(&self, scene: usize) -> bool {
        let of = |scene: usize| (self.scenes[scene].part, self.scenes[scene].take);
        scene > 0 && of(scene - 1) == of(scene)
    }

    pub fn frames(&self) -> usize {
        (self.seconds * FPS as f32).round() as usize
    }
}

/// Where a frame is filmed from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub eye: [f32; 3],
    /// What the middle of the picture shows.
    pub target: [f32; 3],
    /// Degrees, clockwise.
    pub roll: f32,
    /// Degrees from the picture's top to its bottom.
    pub fov: f32,
}

/// A picture: rows from the top, RGBA, sRGB.
#[derive(Clone)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
}

impl Picture {
    pub fn new(width: usize, height: usize) -> Picture {
        Picture { width, height, pixels: vec![[0, 0, 0, 255]; width * height] }
    }
}

/// Speech or sound, from -1 to 1.
#[derive(Debug, Clone, Default)]
pub struct Mono {
    pub rate: u32,
    pub samples: Vec<f32>,
}

impl Mono {
    pub fn seconds(&self) -> f32 {
        self.samples.len() as f32 / self.rate.max(1) as f32
    }
}
