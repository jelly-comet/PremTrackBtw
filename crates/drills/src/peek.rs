//! The wall of [`crate::Drill::Strafes`] and [`crate::Drill::Angles`], and
//! where the players of the first stand: behind it, so that there is a run
//! before each shot. In the other one they come out from it by themselves.
//!
//! The player runs along a line, and the wall hides what is behind it until
//! they are far enough to one side. Sideways is positive to the left.

use crate::view::View;

/// How far ahead the wall is, and from its middle to either edge, in game units.
pub const AHEAD: f64 = 300.0;
pub const HALF: f64 = 90.0;
/// How far away the players behind it are, straight ahead.
pub const DISTANCE: std::ops::Range<f64> = 500.0..750.0;
/// How far from the wall's middle one comes into sight.
pub const SIGHT: std::ops::Range<f64> = 30.0..90.0;
/// The shortest run to there: enough to be about as fast as one gets.
const RUN: f64 = 90.0;
/// From the middle of a player's body to the arms' outside.
const ARMS: f64 = 12.0;

/// Where someone `distance` ahead stands, whose head comes into sight at the
/// wall's edge on the `side` (1 left, -1 right) once the player ran there
/// from `from`: around `sight` from the middle, but far enough to run, and
/// not so far that they'd show at the other edge now.
pub fn stand(from: f64, side: f64, sight: f64, distance: f64) -> f64 {
    let near = AHEAD / distance;
    let longest = (2.0 * HALF - 2.0 * ARMS * near) / (1.0 - near);
    let run = (sight - side * from).clamp(RUN, longest);
    let at = from + side * run;
    at + (side * HALF - at) / near
}

/// Whether the wall is between the player and where this view leads.
pub fn is_blocked(from: f64, towards: View) -> bool {
    (from + AHEAD * towards.yaw.to_radians().tan()).abs() < HALF
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether some point this far left of someone's middle is hidden from `from`.
    fn hidden(from: f64, stands: f64, distance: f64) -> bool {
        is_blocked(from, View::towards([0.0, from, 0.0], [distance, stands, 0.0]))
    }

    #[test]
    fn nobody_shows_before_a_run_to_the_other_side() {
        for from in [-300.0, -140.0, -60.0, 0.0, 45.0, 120.0, 260.0] {
            for side in [-1.0, 1.0] {
                for (sight, distance) in [(30.0, 500.0), (90.0, 500.0), (30.0, 749.0), (90.0, 749.0)] {
                    let stands = stand(from, side, sight, distance);
                    let all = [-ARMS, 0.0, ARMS].iter().all(|arm| hidden(from, stands + arm, distance));
                    assert!(all, "{from} {side} {sight} {distance}: seen at once");
                    assert!(hidden(from + side * (RUN - 1.0), stands, distance), "{from} {side} {sight} {distance}: too short a run");
                    assert!(!hidden(from + side * 400.0, stands, distance), "{from} {side} {sight} {distance}: never seen");
                }
            }
        }
        // From where one comes to a stand, it is as far as asked for.
        let stands = stand(-80.0, 1.0, 50.0, 600.0);
        assert!(hidden(49.0, stands, 600.0) && !hidden(51.0, stands, 600.0));
    }
}
