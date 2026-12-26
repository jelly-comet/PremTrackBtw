//! Snapshots as flat rows of numbers, which is how the training data is kept.
//! `research/win-engine/train/extract.py` writes the same layout.

use crate::{Bomb, Player, Point, Primary, Side, Snapshot};

/// The maps in the order a row's first number counts them.
pub const MAPS: [&str; 11] =
    ["de_ancient", "de_dust2", "de_inferno", "de_mirage", "de_nuke", "de_overpass", "de_train", "de_vertigo", "de_anubis", "de_cache", "other"];
const HEAD: usize = 57;
const PLAYER: usize = 20;
pub const ROW: usize = HEAD + 10 * PLAYER;

/// Added to the map's number in a row from CS2.
const CS2: usize = 100;

/// Reads one row of [`ROW`] numbers, and whether it is from CS2.
pub fn read(row: &[f32]) -> (Snapshot, bool) {
    let map = row[0] as usize;
    let at = [row[4], row[5], row[6]];
    let points = |from: usize| -> Vec<Point> { row[from + 1..].chunks(3).take(row[from] as usize).map(|p| [p[0], p[1], p[2]]).collect() };
    let player = |(i, p): (usize, &[f32])| Player {
        side: if i < 5 { Side::T } else { Side::Ct },
        health: p[0],
        armor: p[1],
        helmet: p[2] > 0.0,
        kit: p[3] > 0.0,
        equipment: p[4],
        primary: [Primary::None, Primary::Close, Primary::Rifle, Primary::Scout, Primary::Sniper][p[5] as usize],
        smoke: p[6] as u8,
        flash: p[7] as u8,
        he: p[8] as u8,
        fire: p[9] as u8,
        bomb: p[10] > 0.0,
        blinded: p[11] > 0.0,
        scoped: p[12] > 0.0,
        defusing: p[13] > 0.0,
        at: [p[14], p[15], p[16]],
        yaw: p[17],
        velocity: [p[18], p[19]],
    };
    let now = Snapshot {
        map: MAPS[map % CS2].into(),
        seconds: row[1],
        bomb: match row[2] as u8 {
            0 => Bomb::Carried,
            1 => Bomb::Dropped { at },
            _ => Bomb::Planted { at, seconds: row[3] },
        },
        smokes: points(7),
        fires: points(32),
        players: row[HEAD..].chunks(PLAYER).enumerate().map(player).collect(),
    };
    (now, map >= CS2)
}
