//! The room, what stands in it, and the camera that looks at it.

use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::prelude::*;
use cs2_drills::{EYE, Figure, HEAD_RADIUS, Kind, Mark, Point, TARGET, View, away, peek};

use crate::{Stage, Trainer};

/// CS2 shows 73.74 degrees up and down at every resolution, and no setting
/// changes that: 90 degrees across at 4:3, 106.26 at 16:9.
pub const FOV: f32 = 73.74;
/// The room's size in game units: how far the walls are from the player, and how high.
const FAR: f32 = 1400.0;
const HIGH: f32 = 480.0;
/// How far away the wall behind the target of a spray is, all of whose guide is on it.
const BEHIND: f32 = 400.0;
/// How high the wall is that players stand behind.
const SCREEN: f32 = 160.0;
/// A game unit in the engine's, metres.
const UNIT: f32 = 1.0 / 52.0;
/// How far apart the lines on the floor are, in game units.
const TILE: f32 = 100.0;
/// How large a bullet hole looks, in degrees, and the dots and the ring of the guide.
const HOLE: f32 = 0.2;
const DOT: f32 = 0.15;
const RING: f32 = 0.55;
/// How far away they are drawn, in game units: in front of the figure and,
/// for what is far below it, of the floor.
const NEAR: f64 = 150.0;

/// The parts of a body under its head, all of them capsules: how far from its
/// middle, from where to where above the floor, and how thick, in game units
/// for someone who stands. As large as a player's in CS2.
const BODY: [(f32, [f32; 2], f32); 7] = [
    // The neck and the chest, then the arms and the legs.
    (0.0, [50.0, 61.0], 2.6),
    (-3.2, [31.0, 57.0], 5.8),
    (3.2, [31.0, 57.0], 5.8),
    (-9.4, [30.0, 56.0], 2.6),
    (9.4, [30.0, 56.0], 2.6),
    (-4.6, [0.0, 38.0], 4.2),
    (4.6, [0.0, 38.0], 4.2),
];
/// The head, as a [`Part`].
const HEAD: usize = BODY.len();
/// Which of them are the legs.
const LEGS: usize = 5;

/// The figure and the bullet holes, drawn anew as they change.
#[derive(Component)]
pub struct Shown;

/// A part of someone who may run: which of [`BODY`], or [`HEAD`].
#[derive(Component)]
pub struct Part(usize);

/// The ring that moves along the guide.
#[derive(Component)]
pub struct Lead;

#[derive(Resource)]
pub struct Look {
    ball: Handle<Mesh>,
    /// As [`BODY`].
    body: [Handle<Mesh>; BODY.len()],
    /// The head by how many hits are left, from 1.
    head: [Handle<StandardMaterial>; 3],
    clothes: Handle<StandardMaterial>,
    trousers: Handle<StandardMaterial>,
    hit: Handle<StandardMaterial>,
    missed: Handle<StandardMaterial>,
    guide: Handle<StandardMaterial>,
    /// The walls some drills have: the one behind a spray, and the one that players stand behind.
    behind: (Handle<Mesh>, Handle<StandardMaterial>),
    screen: (Handle<Mesh>, Handle<StandardMaterial>),
    /// The bright edge of the wall that somebody stands behind.
    edge: (Handle<Mesh>, Handle<StandardMaterial>),
    /// The rings of a round target, from the outer one in: mesh, colour and size.
    target: [(Handle<Mesh>, Handle<StandardMaterial>, f32); 3],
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
    let (wall, side, floor, line, screen) = (
        plain(Color::srgb_u8(0x70, 0x78, 0x84)),
        plain(Color::srgb_u8(0x62, 0x69, 0x74)),
        plain(Color::srgb_u8(0x58, 0x54, 0x4c)),
        plain(Color::srgb_u8(0x4a, 0x47, 0x41)),
        plain(Color::srgb_u8(0x8a, 0x7a, 0x62)),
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
    let (hit, missed) = (bright(Color::srgb_u8(0x1d, 0x22, 0x2b)), bright(Color::srgb_u8(0xff, 0xd8, 0x3d)));
    let (guide, ring) = (bright(Color::srgb_u8(0xff, 0x1e, 0x1e)), bright(Color::WHITE));
    let lead = Mesh3d(meshes.add(Annulus::new(0.8, 1.0)));
    commands.spawn((Lead, lead, MeshMaterial3d(ring), Transform::default(), Visibility::Hidden));
    let (ring, disc) = (meshes.add(Annulus::new(0.93, 1.0)), meshes.add(Circle::new(1.0)));
    let target = [
        (ring.clone(), bright(Color::srgb_u8(0xc9, 0x52, 0x52)), TARGET as f32),
        (ring, bright(Color::srgb_u8(0x4f, 0xa3, 0x5c)), 1.0),
        (disc, bright(Color::srgb_u8(0x4c, 0x62, 0xe0)), 0.4),
    ];
    let behind = (meshes.add(Cuboid::new(across, HIGH, 2.0)), wall);
    let screen = (meshes.add(Cuboid::new(2.0 * peek::HALF as f32, SCREEN, 2.0)), screen);
    let edge = (meshes.add(Cuboid::new(5.0, SCREEN, 1.0)), bright(Color::srgb_u8(0x5c, 0xd0, 0xff)));
    let mut plain = |color| materials.add(StandardMaterial { base_color: color, perceptual_roughness: 0.8, ..default() });
    commands.insert_resource(Look {
        ball: meshes.add(Sphere::new(1.0).mesh().uv(32, 18)),
        body: BODY.map(|(_, [from, to], thick)| meshes.add(Capsule3d::new(thick, to - from - 2.0 * thick))),
        head: [Color::srgb_u8(0xff, 0x9a, 0x76), Color::srgb_u8(0xf4, 0x69, 0x4b), Color::srgb_u8(0xdb, 0x3a, 0x34)].map(&mut plain),
        clothes: plain(Color::srgb_u8(0x3c, 0x55, 0x78)),
        trousers: plain(Color::srgb_u8(0x2c, 0x38, 0x4c)),
        hit,
        missed,
        guide,
        behind,
        screen,
        edge,
        target,
    });
}

pub fn look(trainer: Res<Trainer>, mut camera: Single<&mut Transform, With<Camera3d>>) {
    camera.translation = place(trainer.session.eye());
    camera.rotation = turn(trainer.session.camera());
}

/// Draw the figure and the bullet holes when they changed.
pub fn show(trainer: Res<Trainer>, look: Res<Look>, shown: Query<Entity, With<Shown>>, mut commands: Commands, mut before: Local<Option<(u32, bool)>>, mut drawn: Local<usize>) {
    let session = &trainer.session;
    // Before a run and after it the text is what to look at.
    let visible = matches!(trainer.stage, Stage::Running | Stage::Paused);
    let dot = |mark: &Mark| {
        let material = if mark.hit { &look.hit } else { &look.missed };
        (Shown, Mesh3d(look.ball.clone()), MeshMaterial3d(material.clone()), hole(mark.at))
    };
    let holes = drawn.min(session.marks().len());
    *drawn = session.marks().len();
    // A new run starts at 0 changes again, and there is text between two.
    let state = (session.changes(), visible);
    if before.replace(state) == Some(state) {
        // All that a spray adds from bullet to bullet.
        session.marks()[holes..].iter().for_each(|mark| {
            commands.spawn(dot(mark));
        });
        return;
    }
    shown.iter().for_each(|entity| commands.entity(entity).despawn());
    let mut draw = |mesh: &Handle<Mesh>, material: &Handle<StandardMaterial>, transform: Transform| {
        commands.spawn((Shown, Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), transform));
    };
    // Walls stay as they are while there is text.
    let mut wall = |(mesh, material): &(Handle<Mesh>, Handle<StandardMaterial>), high: f32, ahead: f64| {
        draw(mesh, material, Transform::from_translation(place([ahead, 0.0, f64::from(high) / 2.0])).with_scale(Vec3::splat(UNIT)));
    };
    let drill = trainer.setup.drill;
    if drill.sprays() {
        wall(&look.behind, HIGH, BEHIND.into());
    } else if drill.walled() {
        // Its front is what hides them, and it is too thin to do so any longer.
        wall(&look.screen, SCREEN, peek::AHEAD + 1.0);
    }
    if !visible || session.resting() {
        return;
    }
    let figure = session.figure();
    let left = (figure.left as usize).clamp(1, look.head.len());
    if figure.kind == Kind::Target {
        let at = View::towards(EYE, figure.head);
        for (i, (mesh, material, size)) in look.target.iter().enumerate() {
            // Behind the dots, and each before the one around it.
            draw(mesh, material, seen(at, *size, NEAR * (1.05 - 0.01 * i as f64)).with_rotation(turn(at)));
        }
    } else if figure.kind == Kind::Head {
        for figure in session.others().iter().chain([&figure]) {
            draw(&look.ball, &look.head[left - 1], head(figure));
        }
    }
    if session.side() != 0.0 {
        // Just in front of it.
        let at = place([peek::AHEAD - 1.0, session.side() * (peek::HALF - 2.5), f64::from(SCREEN) / 2.0]);
        draw(&look.edge.0, &look.edge.1, Transform::from_translation(at).with_scale(Vec3::splat(UNIT)));
    }
    for view in session.guide() {
        draw(&look.ball, &look.guide, seen(view, DOT, NEAR));
    }
    for mark in session.marks() {
        commands.spawn(dot(mark));
    }
    if figure.kind == Kind::Player {
        // Each part known, to be moved without drawing all anew.
        commands.spawn((Shown, Part(HEAD), Mesh3d(look.ball.clone()), MeshMaterial3d(look.head[left - 1].clone()), head(&figure)));
        for (i, (mesh, at)) in look.body.iter().zip(body(&figure)).enumerate() {
            let material = if i < LEGS { &look.clothes } else { &look.trousers };
            commands.spawn((Shown, Part(i), Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), at));
        }
    }
}

/// Move someone who runs.
pub fn follow(trainer: Res<Trainer>, mut parts: Query<(&Part, &mut Transform)>) {
    if parts.is_empty() {
        return;
    }
    let figure = trainer.session.figure();
    let body = body(&figure);
    for (part, mut at) in &mut parts {
        at.set_if_neq(if part.0 == HEAD { head(&figure) } else { body[part.0] });
    }
}

fn head(figure: &Figure) -> Transform {
    Transform::from_translation(place(figure.head)).with_scale(Vec3::splat(HEAD_RADIUS as f32 * UNIT))
}

/// Move the ring to where the guide is right now.
pub fn lead(trainer: Res<Trainer>, ring: Single<(&mut Transform, &mut Visibility), With<Lead>>) {
    let (mut at, mut visibility) = ring.into_inner();
    let lead = trainer.session.lead().filter(|_| matches!(trainer.stage, Stage::Running | Stage::Paused));
    visibility.set_if_neq(if lead.is_some() { Visibility::Inherited } else { Visibility::Hidden });
    if let Some(view) = lead {
        at.set_if_neq(seen(view, RING, NEAR).with_rotation(turn(view)));
    }
}

/// Where the parts of a figure's body are: under its head, down to the floor, facing the player.
fn body(figure: &Figure) -> [Transform; BODY.len()] {
    let [ahead, left, up] = figure.head;
    let facing = Quat::from_rotation_y(left.atan2(ahead) as f32);
    // Someone who crouches is that much shorter.
    let short = (up / EYE[2]) as f32;
    BODY.map(|(side, [from, to], _)| {
        let middle = Vec3::new(side, (from + to) / 2.0 * short, 0.0) * UNIT;
        Transform::from_translation(place([ahead, left, 0.0]) + facing * middle)
            .with_rotation(facing)
            .with_scale(Vec3::new(UNIT, UNIT * short, UNIT))
    })
}

/// A bullet hole there, as large from the start wherever it is.
fn hole(at: Point) -> Transform {
    Transform::from_translation(place(at)).with_scale(Vec3::splat(HOLE.to_radians().tan() * away(at, EYE) as f32 * UNIT))
}

/// Something round seen this way and this far away, reaching this many degrees from its middle.
fn seen(towards: View, size: f32, away: f64) -> Transform {
    Transform::from_translation(place(towards.along(EYE, away))).with_scale(Vec3::splat(size.to_radians().tan() * away as f32 * UNIT))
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
        let view = View { yaw: 2.0, pitch: -3.0 };
        let there = (seen(view, HOLE, NEAR).translation - place(EYE)).normalize();
        assert!(there.distance(turn(view) * Vec3::NEG_Z) < 1e-5);
    }

    #[test]
    fn the_guide_is_on_the_wall_to_its_end() {
        for gun in cs2_drills::GUNS {
            let session = cs2_drills::Session::new(cs2_drills::Setup { gun: gun.into(), ..default() }, 1);
            let guide = session.guide();
            let floor = (EYE[2] / f64::from(BEHIND)).atan().to_degrees();
            assert!(guide.iter().all(|view| view.pitch < floor));
            assert!(guide[9].pitch > guide[0].pitch + 2.0, "it goes down");
        }
    }

    #[test]
    fn a_body_reaches_from_the_floor_to_the_head() {
        for up in [64.0, 46.0] {
            let figure = Figure { head: [600.0, 0.0, up], kind: Kind::Player, left: 1 };
            let ends = |i: usize, at: &Transform| {
                let half = (BODY[i].1[1] - BODY[i].1[0]) / 2.0 * at.scale.y;
                [at.translation.y - half, at.translation.y + half]
            };
            let ends: Vec<f32> = body(&figure).iter().enumerate().flat_map(|(i, at)| ends(i, at)).collect();
            let (low, high) = (ends.iter().copied().fold(f32::MAX, f32::min), ends.iter().copied().fold(f32::MIN, f32::max));
            assert!(low.abs() < 1e-5);
            // Into the head, but not through it.
            let head = up as f32 * UNIT;
            assert!(high < head && high > head - HEAD_RADIUS as f32 * UNIT, "{high} and {head}");
        }
    }

    #[test]
    fn a_body_faces_the_player() {
        let [.., left, right] = body(&Figure { head: [300.0, 300.0, 64.0], kind: Kind::Player, left: 1 });
        let (left, right) = (left.translation, right.translation);
        assert!((left.length() - right.length()).abs() < 1e-4, "{left} and {right}");
    }
}
