//! Reads what prep.py writes.

use cs2_engine::training::{ROW, read};
use cs2_engine::{Point, Snapshot};

const ROUND: usize = 10;
const FRAME: usize = 3 + ROW;

pub struct Round {
    pub t_won: bool,
    /// Five real players a side at the start.
    pub full: bool,
    pub score: [f32; 2],
    /// What everyone knows about each side's money, as a key below [`KEYS`].
    pub economy: [usize; 2],
    pub equipment: [f32; 2],
    pub frames: std::ops::Range<usize>,
}

pub const KEYS: usize = 25;

pub struct Frame {
    pub over: bool,
    /// Which players the other side has spotted, slots 0-4 T and 5-9 CT.
    pub seen: [bool; 10],
    /// All ten players in slot order, the dead with no health.
    pub now: Snapshot,
}

pub struct Match {
    pub cs2: bool,
    pub rounds: Vec<Round>,
    pub frames: Vec<Frame>,
}

pub fn load(path: &str) -> Match {
    let bytes = std::fs::read(path).unwrap();
    let int = |i: usize| i32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()) as usize;
    let (r, f) = (int(0), int(1));
    let v: Vec<f32> = bytes[8..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let (rounds, frames) = v.split_at(r * ROUND);
    assert_eq!(frames.len(), f * FRAME);
    let round = |v: &[f32]| Round {
        t_won: v[0] > 0.0,
        full: v[1] > 0.0,
        score: [v[2], v[3]],
        economy: [v[4] as usize, v[5] as usize],
        equipment: [v[6], v[7]],
        frames: v[8] as usize..v[9] as usize,
    };
    let mut cs2 = false;
    let frames = frames.chunks(FRAME).map(|v| {
        let (now, new) = read(&v[3..]);
        cs2 = new;
        Frame { over: v[1] > 0.0, seen: std::array::from_fn(|i| v[2] as u32 >> i & 1 == 1), now }
    });
    let frames = frames.collect();
    Match { cs2, rounds: rounds.chunks(ROUND).map(round).collect(), frames }
}

impl Frame {
    pub fn alive(&self, slot: usize) -> bool {
        self.now.players[slot].health > 0.0
    }

    pub fn at(&self, slot: usize) -> Point {
        self.now.players[slot].at
    }
}
