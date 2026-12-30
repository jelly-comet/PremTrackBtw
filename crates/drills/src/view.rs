//! Where the player looks, and where things are from there.

use cs2_analysis::hand::{turn, wrap};

/// A place in game units: ahead, left and up.
pub type Point = [f64; 3];

/// Where the player looks, in degrees as the game counts them: yaw to the
/// left, without jumps at half a turn, and pitch down.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct View {
    pub yaw: f64,
    pub pitch: f64,
}

impl View {
    /// Turned by a mouse that moved this many counts right and down.
    pub fn turned(self, right: f64, down: f64, sensitivity: f64, m_yaw: f64) -> View {
        View {
            yaw: self.yaw - right * sensitivity * m_yaw,
            pitch: (self.pitch + down * sensitivity * turn::UNIT).clamp(-89.0, 89.0),
        }
    }

    /// From `eye` towards `at`.
    pub fn towards(eye: Point, at: Point) -> View {
        let [x, y, z] = [0, 1, 2].map(|k| at[k] - eye[k]);
        View { yaw: y.atan2(x).to_degrees(), pitch: -z.atan2(x.hypot(y)).to_degrees() }
    }

    /// The direction, one unit long.
    pub fn forward(self) -> Point {
        let ((sy, cy), (sp, cp)) = (self.yaw.to_radians().sin_cos(), self.pitch.to_radians().sin_cos());
        [cp * cy, cp * sy, -sp]
    }

    /// How far left of and below `at` this is, in degrees as they look from here.
    pub fn off(self, at: View) -> [f64; 2] {
        [wrap(self.yaw - at.yaw) * self.pitch.to_radians().cos(), self.pitch - at.pitch]
    }

    /// How far from `at` this is, in degrees as they look from here.
    pub fn apart(self, at: View) -> f64 {
        let [left, below] = self.off(at);
        left.hypot(below)
    }

    /// What is this far `away` from `eye`, seen this way.
    pub fn along(self, eye: Point, away: f64) -> Point {
        let ahead = self.forward();
        [0, 1, 2].map(|k| eye[k] + ahead[k] * away)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_as_far_as_the_game_does() {
        // 360 degrees at sensitivity 1.25 are 360 / (1.25 * 0.022) counts.
        let v = View::default().turned(-360.0 / (1.25 * 0.022), 0.0, 1.25, 0.022);
        assert!((v.yaw - 360.0).abs() < 1e-9, "{v:?}");
        // A changed m_yaw is only for sideways.
        let v = View::default().turned(100.0, 100.0, 2.0, 0.0165);
        assert!((v.yaw + 3.3).abs() < 1e-9 && (v.pitch - 4.4).abs() < 1e-9, "{v:?}");
        assert_eq!(v.turned(0.0, 1e6, 1.0, 0.022).pitch, 89.0);
    }

    #[test]
    fn looks_where_it_says() {
        let v = View::towards([0.0, 0.0, 64.0], [100.0, 100.0, 64.0]);
        assert!((v.yaw - 45.0).abs() < 1e-9 && v.pitch.abs() < 1e-9);
        let f = View::towards([0.0; 3], [0.0, 0.0, -5.0]).forward();
        assert!((f[2] + 1.0).abs() < 1e-9, "down is down: {f:?}");
        let [left, below] = View { yaw: 365.0, pitch: 2.0 }.off(View { yaw: 4.0, pitch: 1.0 });
        assert!((left - 1.0).abs() < 1e-3 && (below - 1.0).abs() < 1e-9);
    }
}
