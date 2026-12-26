//! The engine's reader of boosted trees (crates/engine/src/trees.rs), which it keeps to itself.

/// One question: is this number at most `at`?
struct Node {
    feature: usize,
    at: f32,
    /// Where yes and no lead: another node, or `!leaf` for a leaf.
    next: [i16; 2],
}

struct Tree {
    nodes: Vec<Node>,
    leaves: Vec<f32>,
}

pub struct Trees(Vec<Tree>);

impl Trees {
    /// The log-odds that the T side wins.
    pub fn score(&self, values: &[f32]) -> f32 {
        let leaf = |tree: &Tree| {
            let mut i = 0i16;
            while i >= 0 {
                let Some(node) = tree.nodes.get(i as usize) else { return tree.leaves[0] };
                i = node.next[usize::from(values[node.feature] > node.at)];
            }
            tree.leaves[!i as usize]
        };
        self.0.iter().map(leaf).sum()
    }

    /// Reads what `research/win-engine/train/pack.py` writes: for each tree
    /// its number of nodes, the nodes, then one more leaf than nodes.
    pub fn read(mut bytes: &[u8]) -> Trees {
        let mut take = |n: usize| {
            let (head, tail) = bytes.split_at(n);
            bytes = tail;
            head
        };
        let short = |b: &[u8]| i16::from_le_bytes([b[0], b[1]]);
        let float = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let trees = short(take(2));
        let read = |_| {
            let n = short(take(2)) as usize;
            let node = |b: &[u8]| Node { feature: short(b) as usize, at: float(&b[2..]), next: [short(&b[6..]), short(&b[8..])] };
            Tree { nodes: take(10 * n).chunks(10).map(node).collect(), leaves: take(4 * (n + 1)).chunks(4).map(float).collect() }
        };
        Trees((0..trees).map(read).collect())
    }
}
