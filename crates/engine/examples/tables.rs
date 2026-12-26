//! Builds what the engine knows about each map: walking times and sight
//! lines between the cells that research/win-engine/train/places.py picks.
//!
//!     cargo run --release -p cs2-engine --example tables -- PLACES_JSON NAV_DIR MESH_DIR OUT
//!
//! The navigation meshes and map meshes are awpy's, from CS2.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::path::Path;

use awpy::geometry::{Mesh, VisibilityMesh};
use awpy::nav::Nav;
use serde::Deserialize;

/// How fast a player runs with a rifle out, and a tenth of a second's reach.
const SPEED: f32 = 225.0;
const STEP: f32 = SPEED / 10.0;
/// Eyes above the feet, standing.
const EYES: f32 = 64.0;

#[derive(Deserialize)]
struct Place {
    cells: Vec<[f32; 3]>,
    regions: Vec<u8>,
    sites: [[f32; 3]; 2],
}

fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Walking distance from one area to every other.
fn walk(graph: &[Vec<(usize, f32)>], from: usize) -> Vec<f32> {
    let mut best = vec![f32::INFINITY; graph.len()];
    let mut queue = BinaryHeap::from([(Reverse(0u32), from)]);
    best[from] = 0.0;
    while let Some((Reverse(d), i)) = queue.pop() {
        if d as f32 > best[i] + 1.0 {
            continue;
        }
        for &(j, step) in &graph[i] {
            let next = best[i] + step;
            if next < best[j] {
                best[j] = next;
                queue.push((Reverse(next as u32), j));
            }
        }
    }
    best
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [places, navs, meshes, out] = args.as_slice() else { panic!("PLACES_JSON NAV_DIR MESH_DIR OUT") };
    let places: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&std::fs::read(places).unwrap()).unwrap();
    let mut bytes = Vec::new();
    bytes.extend((places.len() as u32).to_le_bytes());
    for (map, place) in places {
        let place: Place = serde_json::from_value(place).unwrap();
        let nav = Nav::from_file(&Path::new(navs).join(format!("{map}.nav"))).unwrap();
        let mesh = VisibilityMesh::build(Mesh::from_file(&Path::new(meshes).join(format!("{map}.mesh"))).unwrap());
        let index: HashMap<u32, usize> = nav.areas.iter().enumerate().map(|(i, a)| (a.area_id, i)).collect();
        let middle: Vec<[f32; 3]> = nav.areas.iter().map(|a| a.centroid()).collect();
        let graph: Vec<Vec<(usize, f32)>> = (nav.areas.iter().enumerate())
            .map(|(i, a)| nav.neighbors(a.area_id).iter().filter_map(|n| index.get(n)).map(|&j| (j, far(middle[i], middle[j]))).collect())
            .collect();
        // The area each cell is in, or the nearest one, and how far off that is.
        let area: Vec<(usize, f32)> = (place.cells.iter())
            .map(|c| {
                let near = |i: usize| {
                    let m = middle[i];
                    let flat = if nav.areas[i].contains_xy(c[0], c[1]) { 0.0 } else { (m[0] - c[0]).hypot(m[1] - c[1]) };
                    flat + 3.0 * (m[2] - c[2]).abs()
                };
                (0..graph.len()).filter(|i| !graph[*i].is_empty()).map(|i| (i, near(i))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap()
            })
            .collect();
        let n = place.cells.len();
        bytes.push(map.len() as u8);
        bytes.extend(map.as_bytes());
        bytes.extend((n as u32).to_le_bytes());
        for p in place.sites.iter().chain(&place.cells) {
            p.iter().for_each(|v| bytes.extend((*v as i16).to_le_bytes()));
        }
        bytes.extend(&place.regions);
        let (mut lost, mut seen) = (0, 0);
        for (i, &(from, _)) in area.iter().enumerate() {
            let best = walk(&graph, from);
            for (j, &(to, _)) in area.iter().enumerate() {
                let straight = far(place.cells[i], place.cells[j]);
                lost += usize::from(best[to].is_infinite());
                bytes.push((best[to].max(straight) / STEP).min(255.0) as u8);
            }
        }
        let eye = |i: usize| [place.cells[i][0], place.cells[i][1], place.cells[i][2] + EYES];
        for i in 0..n {
            for block in (0..n).collect::<Vec<_>>().chunks(8) {
                let mut bits = 0u8;
                for (b, &j) in block.iter().enumerate() {
                    if i == j || mesh.is_visible(eye(i), eye(j)) {
                        bits |= 1 << b;
                        seen += 1;
                    }
                }
                bytes.push(bits);
            }
        }
        let mut off: Vec<f32> = area.iter().map(|a| a.1).collect();
        off.sort_by(f32::total_cmp);
        let share = |k: usize| 100.0 * k as f32 / (n * n) as f32;
        println!(
            "{map}: {} areas; cells off the mesh by {:.0} (median), {:.0} (95%); {:.1}% of pairs unreachable, {:.1}% in sight",
            graph.len(), off[n / 2], off[n * 95 / 100], share(lost), share(seen)
        );
    }
    std::fs::write(out, bytes).unwrap();
}
