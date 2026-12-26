//! Boosted decision trees in the file format of the engine (crates/engine/src/trees.rs), walked eight at
//! a time so that the processor never has to guess where a tree ends.

/// One question: is this number at most `at`? A leaf asks a question that leads back to itself.
#[derive(Clone, Copy)]
struct Node {
    at: f32,
    feature: u32,
    next: [u32; 2],
}

pub struct Trees {
    nodes: Vec<Node>,
    /// What each node is worth, if it is a leaf.
    worth: Vec<f32>,
    /// Trees of similar depth, eight at a time: their first nodes and how deep the deepest goes.
    groups: Vec<([u32; 8], u32)>,
}

impl Trees {
    /// The log-odds that the T side wins.
    pub fn score(&self, values: &[f32]) -> f32 {
        let mut sum = 0.0;
        for (first, depth) in &self.groups {
            let mut at = *first;
            for _ in 0..*depth {
                for i in &mut at {
                    let node = &self.nodes[*i as usize];
                    *i = node.next[usize::from(values[node.feature as usize] > node.at)];
                }
            }
            sum += at.iter().map(|i| self.worth[*i as usize]).sum::<f32>();
        }
        sum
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
        let (mut nodes, mut worth, mut roots) = (vec![], vec![], vec![]);
        for _ in 0..short(take(2)) {
            let n = short(take(2)) as usize;
            let start = nodes.len() as u32;
            let place = |i: i16| start + if i >= 0 { i as u32 } else { n as u32 + !i as u32 };
            for b in take(10 * n).chunks(10) {
                nodes.push(Node { at: float(&b[2..]), feature: short(b) as u32, next: [place(short(&b[6..])), place(short(&b[8..]))] });
                worth.push(0.0);
            }
            for b in take(4 * (n + 1)).chunks(4) {
                let me = nodes.len() as u32;
                nodes.push(Node { at: f32::INFINITY, feature: 0, next: [me; 2] });
                worth.push(float(b));
            }
            roots.push((depth(&nodes, start), start));
        }
        // An empty tree fills the last group.
        let none = nodes.len() as u32;
        nodes.push(Node { at: f32::INFINITY, feature: 0, next: [none; 2] });
        worth.push(0.0);
        roots.sort_unstable();
        let group = |g: &[(u32, u32)]| (std::array::from_fn(|i| g.get(i).map_or(none, |x| x.1)), g.iter().map(|x| x.0).max().unwrap_or(0));
        let groups = roots.chunks(8).map(group).collect();
        Trees { nodes, worth, groups }
    }
}

fn depth(nodes: &[Node], i: u32) -> u32 {
    let next = nodes[i as usize].next;
    if next[0] == i { 0 } else { 1 + depth(nodes, next[0]).max(depth(nodes, next[1])) }
}
