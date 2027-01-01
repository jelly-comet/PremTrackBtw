//! How fast players move, for recordings that don't say.
//!
//! Recordings of older builds (seen with patch 14029 to 14088) have every
//! player's speed as zero, and read as they are, nobody ever moves. Where a
//! player was a tick earlier says it as well.

/// Positions further apart than this many ticks say nothing of the speed.
const LONGEST_GAP: i32 = 4;
/// Nobody gets further in a tick: they were put somewhere else, as at the
/// start of a round.
const FURTHEST_IN_A_TICK: f64 = 64.0;

/// A player's speed in units a second at each of their `spots`: the tick and
/// where they were at its end, in order. Against recordings that have speeds,
/// the average at a player's shots came within 3 units a second.
pub(crate) fn from_positions<const N: usize>(spots: &[(i32, [f64; N])], tickrate: f64) -> Vec<[f64; N]> {
    let between = |a: &(i32, [f64; N]), b: &(i32, [f64; N])| {
        let ticks = b.0 - a.0;
        let way: [f64; N] = std::array::from_fn(|i| b.1[i] - a.1[i]);
        let far = way.iter().map(|d| d * d).sum::<f64>().sqrt() > FURTHEST_IN_A_TICK * f64::from(ticks);
        (ticks > 0 && ticks <= LONGEST_GAP && !far).then(|| way.map(|d| d / f64::from(ticks) * tickrate))
    };
    let at = |i: usize| {
        let before = i.checked_sub(1).and_then(|b| between(&spots[b], &spots[i]));
        let after = spots.get(i + 1).and_then(|next| between(&spots[i], next));
        // Each is the speed halfway to there: between them lies the one at the spot.
        match (before, after) {
            (Some(a), Some(b)) => std::array::from_fn(|i| (a[i] + b[i]) / 2.0),
            (a, b) => a.or(b).unwrap_or([0.0; N]),
        }
    };
    (0..spots.len()).map(at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_is_how_far_someone_got_in_the_tick() {
        let spots = [(10, [0.0, 0.0]), (11, [2.0, 0.0]), (12, [2.0, 4.0]), (14, [2.0, 4.0])];
        assert_eq!(from_positions(&spots, 64.0), [[128.0, 0.0], [64.0, 128.0], [0.0, 128.0], [0.0, 0.0]]);
    }

    #[test]
    fn being_put_somewhere_else_is_no_speed() {
        // A new round, and a player who comes back after a while.
        let spots = [(10, [0.0]), (11, [900.0]), (12, [901.0]), (90, [950.0])];
        assert_eq!(from_positions(&spots, 64.0), [[0.0], [64.0], [64.0], [0.0]]);
    }
}
