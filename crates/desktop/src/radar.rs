//! A map's radar as pictures to paint: under the heatmaps and the replay.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use cs2_cli::maps::Radar;
use image::{Frame, RgbaImage};

use crate::prelude::*;

/// How far smoke reaches around where it lands, and fire, in the game's units.
pub const SMOKE_RADIUS: f32 = 144.0;
pub const FIRE_RADIUS: f32 = 110.0;

/// A map's radar images: one, or two for maps with two levels (Nuke,
/// Train, Vertigo).
#[derive(Clone)]
pub struct Level {
    pub image: Arc<RenderImage>,
    /// The lower level: anything below this height is drawn on it.
    pub lower: Option<(Arc<RenderImage>, f32)>,
}

impl Level {
    /// Reads and decodes the pictures: not for the window's thread.
    pub fn load(radar: &Radar) -> Result<Level> {
        Ok(Level {
            image: open(&radar.image)?,
            lower: match &radar.lower {
                Some((path, split)) => Some((open(path)?, *split)),
                None => None,
            },
        })
    }

    /// Whether height `z` is on the level shown.
    pub fn shows(&self, z: f32, lower: bool) -> bool {
        self.lower.as_ref().is_none_or(|(_, split)| (z < *split) == lower)
    }

    /// The image of the level shown.
    pub fn image(&self, lower: bool) -> &Arc<RenderImage> {
        match &self.lower {
            Some((image, _)) if lower => image,
            _ => &self.image,
        }
    }

    /// Have the graphics card forget the images, which it keeps until told.
    pub fn release(&self, cx: &mut App) {
        for image in std::iter::once(&self.image).chain(self.lower.as_ref().map(|(image, _)| image)) {
            cx.drop_image(image.clone(), None);
        }
    }

    /// How wide and high the images are, in pixels.
    pub fn size(&self) -> f32 {
        i32::from(self.image.size(0).width) as f32
    }
}

fn open(path: &Path) -> Result<Arc<RenderImage>> {
    let image = image::open(path).with_context(|| format!("loading {}", path.display()))?;
    Ok(picture(image.into_rgba8()))
}

/// A picture GPUI can paint, which it takes as BGRA.
pub fn picture(mut image: RgbaImage) -> Arc<RenderImage> {
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(image)]))
}

/// Paint `image` over `bounds`.
pub fn paint(window: &mut Window, bounds: Bounds<Pixels>, image: &Arc<RenderImage>) {
    // An image that doesn't fit in the graphics card's memory leaves a hole.
    let _ = window.paint_image(bounds, bounds, Corners::default(), image.clone(), 0, false);
}
