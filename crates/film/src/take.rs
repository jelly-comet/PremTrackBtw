//! One round, tick by tick: what the film may show and say.

use cs2_analysis::replay::Replay;

/// One living player at one tick. `player` indexes [`Replay::players`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pose {
    pub player: u8,
    /// Between the feet, as the demo has it, in game units (z is up).
    pub at: [f32; 3],
    pub velocity: [f32; 3],
    /// Degrees: yaw counter-clockwise from +x, pitch positive looking down.
    pub yaw: f32,
    pub pitch: f32,
    /// 0 standing, 1 crouched.
    pub crouch: f32,
    pub on_ground: bool,
    pub health: i32,
    /// As in [`cs2_analysis::replay::State::weapon`].
    pub weapon: Option<&'static str>,
    pub scoped: bool,
    pub blinded: bool,
    /// The map's own name for where they are, spelled for people ("Bombsite A").
    pub place: u16,
}

/// Everyone alive at one recorded tick.
#[derive(Debug, Clone, Default)]
pub struct Instant {
    pub tick: i32,
    pub poses: Vec<Pose>,
}

/// Damage as the demo recorded it, cut to the health that was left.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub tick: i32,
    pub by: Option<u8>,
    pub who: u8,
    pub damage: i32,
    pub weapon: String,
    pub hitgroup: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Blinded {
    pub tick: i32,
    pub by: Option<u8>,
    pub who: u8,
    pub seconds: f32,
}

pub struct Take {
    pub replay: Replay,
    /// Every recorded tick from the round going live to a few seconds after
    /// it is decided, in order.
    pub instants: Vec<Instant>,
    pub places: Vec<String>,
    pub hits: Vec<Hit>,
    pub blinded: Vec<Blinded>,
}
