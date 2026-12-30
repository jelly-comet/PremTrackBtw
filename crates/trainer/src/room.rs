//! The room, what stands in it, and the camera that looks at it.

use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::prelude::*;
use cs2_drills::{Drill, EYE, Figure, HEAD_RADIUS, Point, View};

use crate::{Stage, Trainer};

/// CS2 shows 73.74 degrees up and down at every resolution, and no setting
/// changes that: 90 degrees across at 4:3, 106.26 at 16:9.
pub const FOV: f32 = 73.74;
/// The room's size in game units: how far the walls are from the player, and how high.
const FAR: f32 = 1400.0;
const HIGH: f32 = 480.0;
/// A game unit in the engine's, metres.
const UNIT: f32 = 1.0 / 52.0;
/// How far apart the lines on the floor are, in game units.
const TILE: f32 = 100.0;
/// How large a bullet hole looks, in degrees.
const HOLE: f32 = 0.13;

/// The figure and the bullet holes, drawn anew as they change.
#[derive(Component)]
pub struct Shown;

#[derive(Resource)]
pub struct Look {
    ball: Handle<Mesh>,
    body: Handle<Mesh>,
    /// The head by how many hits are left, from 1.
    head: [Handle<StandardMaterial>; 3],
    clothes: Handle<StandardMaterial>,
    hit: Handle<StandardMaterial>,
    missed: Handle<StandardMaterial>,
    unpulled: Handle<StandardMaterial>,
}

/// A place in the game's axes (ahead, left, up) in Bevy's.
fn place([ahead, left, up]: Point) -> Vec3 {
    Vec3::new(-left as f32, up as f32, -ahead as f32) * UNIT
}

/// The turn of a camera that looks this way.
fn turn(view: View) -> Quat {
    Quat::from_euler(EulerRot::YXZ, view.yaw.to_radians() as f32, -view.pitch.to_radians() as f32, 0.0)
}

/// The player's eyes. How much there is to see across follows from the picture's format.
pub fn camera() -> impl Bundle {
    let lens = PerspectiveProjection { fov: FOV.to_radians(), near: 0.05, ..default() };
    // The colours as they are picked, the crosshair's above all.
    (Camera3d::default(), Tonemapping::None, Projection::Perspective(lens), Transform::from_translation(place(EYE)))
}

pub fn build(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(ClearColor(Color::srgb_u8(0x1b, 0x20, 0x28)));
    commands.insert_resource(GlobalAmbientLight { brightness: 420.0, ..default() });
    let sun = Transform::from_xyz(4.0, 12.0, 9.0).looking_at(Vec3::new(0.0, 0.0, -14.0), Vec3::Y);
    commands.spawn((DirectionalLight { illuminance: 3200.0, shadow_maps_enabled: false, ..default() }, sun));

    let mut plain = |color| materials.add(StandardMaterial { base_color: color, perceptual_roughness: 1.0, reflectance: 0.0, ..default() });
    let (wall, side, floor, line) = (
        plain(Color::srgb_u8(0x70, 0x78, 0x84)),
        plain(Color::srgb_u8(0x62, 0x69, 0x74)),
        plain(Color::srgb_u8(0x58, 0x54, 0x4c)),
        plain(Color::srgb_u8(0x4a, 0x47, 0x41)),
    );
    // Each part: its size and its middle, across, up and ahead, in game units.
    let mut part = |size: [f32; 3], middle: [f32; 3], material: &Handle<StandardMaterial>| {
        let mesh = meshes.add(Cuboid::from_size(Vec3::from(size) * UNIT));
        commands.spawn((Mesh3d(mesh), MeshMaterial3d(material.clone()), Transform::from_translation(Vec3::from(middle) * UNIT)));
    };
    let across = 2.0 * FAR;
    part([across, 2.0, across], [0.0, -1.0, 0.0], &floor);
    for ahead in [-FAR, FAR] {
        part([across, HIGH, 2.0], [0.0, HIGH / 2.0, ahead], &wall);
        part([2.0, HIGH, across], [ahead, HIGH / 2.0, 0.0], &side);
    }
    for i in 1..(across / TILE) as i32 {
        let at = i as f32 * TILE - FAR;
        part([2.0, 0.4, across], [at, 0.0, 0.0], &line);
        part([across, 0.4, 2.0], [0.0, 0.0, at], &line);
    }

    let mut bright = |color| materials.add(StandardMaterial { base_color: color, unlit: true, ..default() });
    let (hit, missed, unpulled) = (bright(Color::srgb_u8(0xff, 0xe0, 0x4d)), bright(Color::srgb_u8(0xff, 0x7a, 0x3c)), bright(Color::srgb_u8(0xb8, 0xc0, 0xcc)));
    let mut plain = |color| materials.add(StandardMaterial { base_color: color, perceptual_roughness: 0.8, ..default() });
    commands.insert_resource(Look {
        ball: meshes.add(Sphere::new(1.0).mesh().uv(32, 18)),
        // From the floor to the neck of someone 64 units high at the eyes.
        body: meshes.add(Capsule3d::new(8.0, 40.0)),
        head: [Color::srgb_u8(0xff, 0x9a, 0x76), Color::srgb_u8(0xf4, 0x69, 0x4b), Color::srgb_u8(0xdb, 0x3a, 0x34)].map(&mut plain),
        clothes: plain(Color::srgb_u8(0x3c, 0x55, 0x78)),
        hit,
        missed,
        unpulled,
    });
}

pub fn look(trainer: Res<Trainer>, mut camera: Single<&mut Transform, With<Camera3d>>) {
    camera.rotation = turn(trainer.session.view());
}

/// Draw the figure and the bullet holes when they changed.
pub fn show(trainer: Res<Trainer>, look: Res<Look>, shown: Query<Entity, With<Shown>>, mut commands: Commands, mut before: Local<Option<(u32, bool)>>) {
    let session = &trainer.session;
    // Before a run and after it the text is what to look at.
    let visible = matches!(trainer.stage, Stage::Running | Stage::Paused);
    // A new run starts at 0 changes again, and there is text between two.
    let state = (session.changes(), visible);
    if before.replace(state) == Some(state) {
        return;
    }
    shown.iter().for_each(|entity| commands.entity(entity).despawn());
    if !visible {
        return;
    }
    let mut draw = |mesh: &Handle<Mesh>, material: &Handle<StandardMaterial>, transform: Transform| {
        commands.spawn((Shown, Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), transform));
    };
    let figure = session.figure();
    let left = (figure.left as usize).clamp(1, look.head.len());
    draw(&look.ball, &look.head[left - 1], Transform::from_translation(place(figure.head)).with_scale(Vec3::splat(HEAD_RADIUS as f32 * UNIT)));
    if figure.body {
        draw(&look.body, &look.clothes, body(&figure));
    }
    if trainer.setup.drill == Drill::Spray {
        for view in session.unpulled() {
            draw(&look.ball, &look.unpulled, hole(view, &figure, 0.6));
        }
    }
    for mark in session.marks() {
        draw(&look.ball, if mark.hit { &look.hit } else { &look.missed }, hole(mark.towards, &figure, 1.0));
    }
}

/// Where a figure's body is: under its head, down to the floor.
fn body(figure: &Figure) -> Transform {
    let [ahead, left, up] = figure.head;
    let neck = up - HEAD_RADIUS;
    // The mesh is 56 units high; someone who crouches is that much shorter.
    Transform::from_translation(place([ahead, left, neck / 2.0])).with_scale(Vec3::new(UNIT, UNIT * neck as f32 / 56.0, UNIT))
}

/// A bullet hole seen this way, just in front of the figure, as large from anywhere.
fn hole(towards: View, figure: &Figure, size: f32) -> Transform {
    let away = 0.9 * figure.head[0].hypot(figure.head[1]);
    let ahead = towards.forward();
    let at = [0, 1, 2].map(|k| EYE[k] + ahead[k] * away);
    Transform::from_translation(place(at)).with_scale(Vec3::splat(HOLE.to_radians().tan() * away as f32 * UNIT * size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_looks_where_the_drill_says() {
        for at in [[600.0, 0.0, 64.0], [500.0, 300.0, 46.0], [400.0, -200.0, 120.0]] {
            let looks = turn(View::towards(EYE, at)) * Vec3::NEG_Z;
            let there = (place(at) - place(EYE)).normalize();
            assert!(looks.distance(there) < 1e-5, "{at:?}: {looks} and {there}");
        }
        assert!(place([0.0, 1.0, 0.0]).x < 0.0, "left is left");
    }

    #[test]
    fn a_hole_is_on_the_line_of_the_bullet() {
        let figure = Figure { head: [600.0, 0.0, 64.0], body: true, left: 1 };
        let view = View { yaw: 2.0, pitch: -3.0 };
        let there = (hole(view, &figure, 1.0).translation - place(EYE)).normalize();
        assert!(there.distance(turn(view) * Vec3::NEG_Z) < 1e-5);
    }

    #[test]
    fn a_body_reaches_from_the_floor_to_the_neck() {
        for up in [64.0, 46.0] {
            let body = body(&Figure { head: [600.0, 0.0, up], body: true, left: 1 });
            let half = 28.0 * body.scale.y;
            assert!((body.translation.y - half).abs() < 1e-5);
            assert!((body.translation.y + half - (up - HEAD_RADIUS) as f32 * UNIT).abs() < 1e-5);
        }
    }
}
