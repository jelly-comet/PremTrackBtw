//! How the picture gets to the screen: drawn at the resolution picked, then
//! stretched over the window or put between black bars.

use bevy::camera::RenderTarget;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::window::PresentMode;
use cs2_drills::Graphics;

use crate::{Trainer, room};

/// The camera in the room. What is drawn on it is part of the game's picture.
#[derive(Resource)]
pub struct Eye(pub Entity);

/// The picture on the screen, where it has a resolution of its own.
#[derive(Component)]
pub struct Picture;

pub fn present_mode(graphics: &Graphics) -> PresentMode {
    // Without V-Sync there is the least delay between the mouse and the picture.
    if graphics.vsync { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync }
}

pub fn build(trainer: Res<Trainer>, mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let graphics = &trainer.setup.graphics;
    let msaa = if graphics.smooth { Msaa::Sample4 } else { Msaa::Off };
    let mut eye = commands.spawn((room::camera(), msaa));
    match graphics.resolution {
        None => {
            eye.insert(IsDefaultUiCamera);
        }
        Some([width, height]) => {
            // More than any graphics card can draw, or nothing, would stop the program.
            let [width, height] = [width, height].map(|n| n.clamp(200, 8192));
            let image = images.add(Image::new_target_texture(width, height, TextureFormat::Rgba8UnormSrgb, None));
            eye.insert(RenderTarget::Image(image.clone().into()));
        }
    }
    let eye = eye.id();
    commands.insert_resource(Eye(eye));
}

/// The camera that shows the picture, once there is one to show.
pub fn show(eye: Res<Eye>, targets: Query<&RenderTarget>, mut commands: Commands) {
    let Some(image) = targets.get(eye.0).ok().and_then(RenderTarget::as_image).cloned() else { return };
    // After the camera in the room, so that it shows this frame's picture and not the one before.
    let camera = Camera { order: 1, clear_color: Color::BLACK.into(), ..default() };
    commands.spawn((Camera2d, camera, Msaa::Off, IsDefaultUiCamera));
    let whole = Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        height: percent(100),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    };
    // Under the text.
    commands.spawn((whole, GlobalZIndex(-1))).with_child((
        Picture,
        Node { width: percent(100), height: percent(100), ..default() },
        ImageNode { image, image_mode: NodeImageMode::Stretch, ..default() },
    ));
}

/// Fit the picture to the window as that changes its size.
pub fn fit(window: Single<&Window>, trainer: Res<Trainer>, picture: Option<Single<&mut Node, With<Picture>>>) {
    let (Some(picture), Some(resolution)) = (picture, trainer.setup.graphics.resolution) else { return };
    let mut node = picture.into_inner();
    let size = if trainer.setup.graphics.black_bars { inside(resolution, window.size()) } else { window.size() };
    let (width, height) = (px(size.x), px(size.y));
    if (node.width, node.height) != (width, height) {
        (node.width, node.height) = (width, height);
    }
}

/// The largest size of this resolution's format that fits into `area`.
fn inside([width, height]: [u32; 2], area: Vec2) -> Vec2 {
    let picture = Vec2::new(width as f32, height as f32);
    (picture * (area / picture).min_element()).round()
}

/// How large the game's picture is, in its own pixels.
pub fn size(graphics: &Graphics, window: &Window) -> Vec2 {
    graphics.resolution.map_or(window.size(), |[width, height]| Vec2::new(width as f32, height as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_bars_are_beside_or_above_the_picture() {
        assert_eq!(inside([1280, 960], Vec2::new(1920.0, 1080.0)), Vec2::new(1440.0, 1080.0));
        assert_eq!(inside([1920, 1080], Vec2::new(1920.0, 1200.0)), Vec2::new(1920.0, 1080.0));
        assert_eq!(inside([1280, 720], Vec2::new(2560.0, 1440.0)), Vec2::new(2560.0, 1440.0), "no bars for its own format");
    }
}
