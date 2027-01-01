//! A map's radar as pictures to paint: under the heatmaps, the guide, the
//! finder and the replay.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use cs2_cli::maps::Radar;
use gpui_kit::component::tab::TabBar;
use image::{Frame, RgbaImage};

use crate::prelude::*;
use crate::ui;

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

    /// Where a point of the game is on the images, as a share of their width and height.
    pub fn place(&self, radar: &Radar, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = radar.to_image(x, y);
        (x / self.size(), y / self.size())
    }

    /// The buttons to change the level shown, on a map with two.
    pub fn switch<V: 'static>(&self, id: &'static str, lower: bool, set: fn(&mut V, bool, &mut Context<V>), cx: &mut Context<V>) -> Option<TabBar> {
        self.lower.is_some().then(|| ui::segments(id, [("Upper level", false), ("Lower level", true)], lower, set, cx))
    }
}

/// Of `marks`, given where they are on a map as a share of its width and
/// height, the one closest to the pointer, if that is within `reach` pixels.
pub fn nearest<T>(area: Bounds<Pixels>, pointer: gpui_kit::Point<Pixels>, marks: impl Iterator<Item = (T, (f32, f32))>, reach: f32) -> Option<T> {
    let at = pointer - area.origin;
    let away = |(x, y): (f32, f32)| (area.size.width.as_f32() * x - at.x.as_f32()).hypot(area.size.height.as_f32() * y - at.y.as_f32());
    let near = marks.map(|(mark, place)| (mark, away(place))).filter(|(_, away)| *away <= reach);
    near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(mark, _)| mark)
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

/// Paint a map to draw on: dimmed by this much, so what goes on it stands out.
pub fn backdrop(window: &mut Window, bounds: Bounds<Pixels>, image: &Arc<RenderImage>, dim: f32) {
    window.paint_quad(fill(bounds, rgb(0x141417)));
    paint(window, bounds, image);
    window.paint_quad(fill(bounds, rgb(0x141417).opacity(dim)));
}

/// Paint `image` over `bounds`.
pub fn paint(window: &mut Window, bounds: Bounds<Pixels>, image: &Arc<RenderImage>) {
    // An image that doesn't fit in the graphics card's memory leaves a hole.
    let _ = window.paint_image(bounds, bounds, Corners::default(), image.clone(), 0, false);
}
