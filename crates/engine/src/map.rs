//! What the engine knows about a map: a few hundred cells spread over where
//! players go, how long the walk between any two takes, and which see each
//! other. Built by `examples/tables.rs`.

use crate::Point;

/// Walking time between places with no way between them, in seconds.
pub const FAR: f32 = 25.5;

pub struct Map {
    pub name: String,
    /// The middle of bomb sites A and B.
    pub sites: [Point; 2],
    pub cells: Vec<Point>,
    /// The region each cell is in, below [`REGIONS`].
    pub regions: Vec<u8>,
    /// Tenths of a second from cell to cell, row by row.
    times: Vec<u8>,
    /// One bit for each pair of cells, rows padded to a byte.
    sight: Vec<u8>,
}

pub const REGIONS: usize = 24;

/// Straight distance, with height counting double: another floor is far.
pub fn apart(a: Point, b: Point) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + 4.0 * (a[2] - b[2]).powi(2)).sqrt()
}

impl Map {
    /// The cell a point is in.
    pub fn cell(&self, at: Point) -> usize {
        (0..self.cells.len()).min_by(|a, b| apart(self.cells[*a], at).total_cmp(&apart(self.cells[*b], at))).unwrap_or(0)
    }

    /// Seconds to run from one cell to every other.
    pub fn times(&self, from: usize) -> &[u8] {
        &self.times[from * self.cells.len()..][..self.cells.len()]
    }

    /// Seconds to run between two cells.
    pub fn time(&self, from: usize, to: usize) -> f32 {
        f32::from(self.times(from)[to]) / 10.0
    }

    /// Whether players standing in two cells can see each other.
    pub fn sees(&self, a: usize, b: usize) -> bool {
        self.sight[a * self.cells.len().div_ceil(8) + b / 8] >> (b % 8) & 1 == 1
    }

    /// Reads the maps in a table file.
    pub fn read(bytes: &[u8]) -> Vec<Map> {
        let mut rest = bytes;
        let mut take = |n: usize| {
            let (head, tail) = rest.split_at(n);
            rest = tail;
            head
        };
        let number = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
        let point = |b: &[u8]| [0, 2, 4].map(|i| f32::from(i16::from_le_bytes([b[i], b[i + 1]])));
        let maps = number(take(4));
        (0..maps)
            .map(|_| {
                let length = usize::from(take(1)[0]);
                let name = String::from_utf8_lossy(take(length)).into_owned();
                let n = number(take(4));
                let sites = [point(take(6)), point(take(6))];
                let cells = take(6 * n).chunks(6).map(point).collect();
                let regions = take(n).to_vec();
                let times = take(n * n).to_vec();
                Map { name, sites, cells, regions, times, sight: take(n * n.div_ceil(8)).to_vec() }
            })
            .collect()
    }
}
