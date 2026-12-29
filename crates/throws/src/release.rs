//! From what a player does to how the grenade leaves their hand, as measured
//! in demos: see `research/grenades/PHYSICS.md`.

use crate::flight::{State, TICK};
use crate::solid::Tree;
use crate::{Vec3, length};

/// Units per second a grenade is thrown at with the left button alone.
pub const FASTEST: f64 = 675.0;
/// The share of [`FASTEST`] that is left with the right button alone.
const SLOWEST: f64 = 0.3;
/// How much of the player's own movement the grenade gets.
pub const CARRIED: f64 = 1.25;
/// How far in front of the eye the grenade starts.
pub const REACH: f64 = 16.0;
/// How much lower it starts with the right button alone.
const LOWER: f64 = 12.0;
/// Degrees a level throw goes higher than the aim. Straight up or down, none.
const LIFT: f64 = 10.0;
/// A strength this close to a half is a half.
const NEAR_HALF: f64 = 0.1;

/// Seconds from letting go of the button until the grenade leaves the hand,
/// at the end of the tick in which they are over.
pub const DELAY: f64 = 0.1;
/// Seconds after a jump at which the game notes the player's place, movement
/// and aim. A jump throw starts from there, whenever the button was let go.
pub const NOTED: f64 = 0.1;
/// For how many seconds after that the note is used.
pub const NOTE_KEPT: f64 = 0.2;

/// How high the eye is over the feet, standing and ducked.
pub const STANDING: f64 = 64.0;
pub const DUCKED: f64 = 46.0;
/// The feet of a player on level ground are this far above it, and so much
/// lower is the eye.
const HOVER: f64 = 1.0 / 32.0;
/// The share of a dip under the feet by which the eye is lower. It differs from
/// 0.4 to 0.9 with how the player got there.
const SINKS: f64 = 0.75;
/// Where the ground is further down than this, the player stands on an edge.
const EDGE: f64 = 20.0;

/// Units per second a jump starts with.
const JUMP: f64 = 298.868;
/// Units per second a player in the air loses each second.
const FALL: f64 = 800.0;

/// A player's top speed with a grenade in hand, in units a second.
const RUN: f64 = 245.0;
/// The share of it that is left when walking, and what the game takes that
/// share of when it speeds up a player who walks.
const WALK_SHARE: f64 = 0.52;
const WALK_FROM: f64 = 250.0;
const ACCELERATION: f64 = 5.5;
const AIR_ACCELERATION: f64 = 12.0;
/// In the air, a key gives no more speed in its direction than this.
const AIR_TOP: f64 = 30.0;
const FRICTION: f64 = 5.2;
/// Friction doesn't get weaker below this speed.
const STOP: f64 = 80.0;

/// A player at the moment that counts for their throw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thrower {
    pub feet: Vec3,
    /// How high the eye is over the feet.
    pub eye: f64,
    pub speed: Vec3,
    /// Where they look, in degrees. Down is positive.
    pub pitch: f64,
    pub yaw: f64,
}

impl Thrower {
    /// The way the grenade goes, without the player's own movement.
    pub fn forward(&self) -> Vec3 {
        let pitch = self.pitch - LIFT * (90.0 - self.pitch.abs()) / 90.0;
        let ((sp, cp), (sy, cy)) = (pitch.to_radians().sin_cos(), self.yaw.to_radians().sin_cos());
        [cp * cy, cp * sy, -sp]
    }

    /// The grenade as it leaves the hand. `strength` is 1 for the left button,
    /// 0 for the right one and a half for both: see [`strength`].
    pub fn release(&self, strength: f64) -> State {
        let forward = self.forward();
        let [x, y, z] = self.feet;
        let from = [x, y, z + self.eye - LOWER * (1.0 - strength)];
        let fast = FASTEST * (SLOWEST + (1.0 - SLOWEST) * strength);
        State {
            at: std::array::from_fn(|i| from[i] + REACH * forward[i]),
            speed: std::array::from_fn(|i| fast * forward[i] + CARRIED * self.speed[i]),
        }
    }

    /// Whether the map leaves room for the hand. In 28,000 throws, none came
    /// from so close to a wall that it was in the way, so what the game does
    /// then isn't known. `tree` is for the grenade's box.
    pub fn has_room(&self, strength: f64, tree: &Tree) -> bool {
        let [x, y, z] = self.feet;
        let from = [x, y, z + self.eye - LOWER * (1.0 - strength)];
        tree.sweep(from, self.forward().map(|v| v * REACH), |_| true).is_none()
    }

    /// The player `time` seconds later in the air, at most a tick. `keys` are
    /// the held movement keys: forward and left, from -1 to 1.
    pub fn in_the_air(&self, time: f64, keys: [f64; 2]) -> Thrower {
        let mut next = *self;
        if keys != [0.0; 2] {
            let (sin, cos) = self.yaw.to_radians().sin_cos();
            let way = [cos * keys[0] - sin * keys[1], sin * keys[0] + cos * keys[1], 0.0];
            let way = way.map(|v| v / length(way));
            let missing = AIR_TOP - crate::dot(self.speed, way);
            let gain = missing.min(AIR_ACCELERATION * RUN * time).max(0.0);
            next.speed = std::array::from_fn(|i| self.speed[i] + gain * way[i]);
        }
        next.speed[2] -= FALL * time;
        next.feet[0] += next.speed[0] * time;
        next.feet[1] += next.speed[1] * time;
        next.feet[2] += (self.speed[2] + next.speed[2]) / 2.0 * time;
        next
    }
}

/// The strength a throw gets from what the game has at the time
/// (`m_flThrowStrength`). It moves towards the held buttons' strength by 1.3 a
/// second, so that both buttons need not be let go in the same instant.
pub fn strength(raw: f64) -> f64 {
    if (raw - 0.5).abs() <= NEAR_HALF { 0.5 } else { raw }
}

/// How high the eye of a player who stands still is over their feet. `dip` is
/// how far below the feet's middle the ground is. Exact on level ground; else
/// off by 0.1 units in the middle and by 3 at worst in nine of ten.
pub fn eye(ducked: bool, dip: f64) -> f64 {
    let full = if ducked { DUCKED } else { STANDING };
    let dip = if dip < EDGE { (dip - HOVER).max(0.0) } else { 0.0 };
    full - HOVER - SINKS * dip
}

/// A way to throw that a player can do the same again. Movement is straight
/// ahead, with the forward key alone, unless it says otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Technique {
    /// Stand still, aim, let go of the button.
    Stand,
    /// The same, fully ducked.
    Crouch,
    /// Stand still, aim, pull the pin, jump, and let go of the button between
    /// 0.1 seconds before and 0.18 seconds after the jump. Keep the aim until
    /// the grenade is out.
    Jump,
    /// Hold forward for so many ticks (64 a second) and let go of the button,
    /// still holding forward.
    Run(u32),
    /// The same with the walk key held.
    Walk(u32),
    /// Hold forward for so many ticks, then jump, still holding it, and let go
    /// of the button as in [`Technique::Jump`]. With 0 ticks, forward and jump
    /// are pressed together.
    RunJump(u32),
    /// [`Technique::Run`] with other keys: so many degrees to the left of the
    /// aim, 90 with the left key alone, 45 with forward and left, less than 0 to
    /// the right.
    RunTo(u32, i16),
    /// [`Technique::RunJump`] with other keys, held in the air too.
    RunJumpTo(u32, i16),
}

/// Ticks from letting go of the button until the grenade is out: 6.4, and on to
/// the end of that tick.
const OUT: u32 = 7;

impl Technique {
    /// How far along the ground the player gets before the grenade is out or
    /// they jump, and how fast they are then.
    pub fn walks(self) -> (f64, f64) {
        let (ticks, top, from) = match self {
            Technique::Stand | Technique::Crouch | Technique::Jump => return (0.0, 0.0),
            Technique::Run(n) | Technique::RunTo(n, _) => (n + OUT, RUN, RUN),
            Technique::Walk(n) => (n + OUT, RUN * WALK_SHARE, WALK_FROM * WALK_SHARE),
            Technique::RunJump(n) | Technique::RunJumpTo(n, _) => (n, RUN, RUN),
        };
        speed_up(ticks, top, from)
    }

    /// How many degrees to the left of the aim the player moves.
    pub fn side(self) -> f64 {
        match self {
            Technique::RunTo(_, side) | Technique::RunJumpTo(_, side) => side.into(),
            _ => 0.0,
        }
    }

    /// The player at the moment that counts, if they start with their feet at
    /// `spot`, over ground `dip` below them, and walk on level ground with
    /// nothing in the way: whether that is so is up to the caller.
    pub fn thrower(self, spot: Vec3, dip: f64, pitch: f64, yaw: f64) -> Thrower {
        let (far, fast) = self.walks();
        let (sin, cos) = (yaw + self.side()).to_radians().sin_cos();
        let feet = [spot[0] + far * cos, spot[1] + far * sin, spot[2]];
        let speed = [fast * cos, fast * sin, 0.0];
        let on_ground = Thrower { feet, eye: eye(self == Technique::Crouch, dip), speed, pitch, yaw };
        let keys = match self {
            Technique::Jump => [0.0; 2],
            Technique::RunJump(_) => [1.0, 0.0],
            Technique::RunJumpTo(_, side) => [f64::from(side).to_radians().cos(), f64::from(side).to_radians().sin()],
            _ => return on_ground,
        };
        // In the air the eye is back at its full height before the note.
        let mut air = Thrower { eye: STANDING, speed: [speed[0], speed[1], JUMP], ..on_ground };
        let mut left = NOTED;
        while left > 1e-9 {
            let time = left.min(TICK);
            air = air.in_the_air(time, keys);
            left -= time;
        }
        air
    }
}

/// How far a player gets on the ground in so many ticks from standing, and how
/// fast they are then.
fn speed_up(ticks: u32, top: f64, from: f64) -> (f64, f64) {
    let (mut far, mut fast) = (0.0, 0.0);
    for _ in 0..ticks {
        let before = fast;
        if fast > 0.0 {
            fast = (fast - f64::max(fast, STOP) * FRICTION * TICK).max(0.0);
        }
        fast += (top - fast).min(ACCELERATION * from * TICK);
        far += (before + fast) / 2.0 * TICK;
    }
    (far, fast)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Throws of real matches: what the thrower did, and the projectile's
    /// `m_vInitialPosition` and `m_vInitialVelocity`.
    fn same(got: State, at: Vec3, speed: Vec3, near: f64, close: f64) {
        for i in 0..3 {
            assert!((got.at[i] - at[i]).abs() < near && (got.speed[i] - speed[i]).abs() < close, "{got:?}");
        }
    }

    #[test]
    fn standing_still() {
        let feet = [-1934.8708, -840.4922, 24.0312];
        let t = Technique::Stand.thrower(feet, HOVER, -3.871994, 61.971817);
        same(t.release(strength(1.0)), [-1927.5583, -826.7556, 91.7193], [308.4983, 579.5115, 156.9086], 0.001, 0.01);
    }

    #[test]
    fn ducked_and_moving_with_both_buttons() {
        let t = Thrower { feet: [821.8536, -694.7233, 61.6484], eye: 40.4531, speed: [42.9219, 9.1406, 0.0], pitch: -20.512848, yaw: 12.050629 };
        // One of the two was let go a tick earlier.
        same(t.release(strength(0.4796875)), [835.6393, -691.7803, 103.6707], [431.6912, 92.1445, 207.5584], 0.001, 0.03);
    }

    #[test]
    fn running_with_the_right_button() {
        let t = Thrower { feet: [-266.6407, 1008.4570, 67.0313], eye: 64.0, speed: [-184.0781, 127.2969, 0.0], pitch: -47.625732, yaw: 174.28918 };
        same(t.release(0.0), [-276.3691, 1009.4298, 131.6966], [-353.2160, 171.4251, 160.2959], 0.001, 0.03);
    }

    #[test]
    fn a_jump_throw_from_the_ground() {
        let spot = [-624.2924, -2128.0313, -153.2896];
        let t = Technique::Jump.thrower(spot, HOVER, -30.907974, 86.82736);
        same(t.release(1.0), [-623.5896, -2115.3525, -53.6719], [29.6472, 534.8818, 684.2771], 0.02, 0.05);
    }

    #[test]
    fn running_to_the_side() {
        // The same run, seen by a player who looks another way.
        for side in [90, -90, 45] {
            let turned = 30.0 - f64::from(side);
            for (to, ahead) in [(Technique::RunTo(40, side), Technique::Run(40)), (Technique::RunJumpTo(40, side), Technique::RunJump(40))] {
                let (a, b) = (to.thrower([1.0, 2.0, 3.0], HOVER, -20.0, turned), ahead.thrower([1.0, 2.0, 3.0], HOVER, -20.0, 30.0));
                assert!((0..3).all(|i| (a.feet[i] - b.feet[i]).abs() < 1e-6 && (a.speed[i] - b.speed[i]).abs() < 1e-6), "{a:?} {b:?}");
                assert_eq!(a.yaw, turned);
            }
        }
    }

    #[test]
    fn speeding_up() {
        // From standing with forward held, measured at every tick's end.
        for (ticks, fast) in [(1, 21.1), (10, 142.5), (40, 245.0)] {
            assert!((Technique::RunJump(ticks).walks().1 - fast).abs() < 1.5, "{ticks}: {:?}", Technique::RunJump(ticks).walks());
        }
        let walked = Technique::Walk(60).walks();
        assert!((walked.1 - 127.4).abs() < 0.1, "{walked:?}");
        // With no run-up, the air gives only a little.
        let t = Technique::RunJump(0).thrower([0.0; 3], HOVER, 0.0, 0.0);
        assert!((t.speed[0] - AIR_TOP).abs() < 1e-9 && t.speed[1] == 0.0, "{t:?}");
    }
}
