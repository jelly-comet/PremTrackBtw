//! What a frame tells every pass, laid out as `Frame` in common.wgsl.

use cs2_film::render::Scenery;
use cs2_film::render::Setting;
use cs2_film::render::view::View;
use cs2_film::world::{V3, dot, length, sub};

const LAMPS: usize = 24;
const CLOUDS: usize = 12;
const PUFFS: usize = 24;
const PEOPLE: usize = 12;
/// Nothing nearer than this is drawn, in game units.
const NEAR: f32 = 3.0;

/// The background is out of focus while the player is nearer than this.
const SOFT: f32 = 400.0;

type Four = [f32; 4];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Person {
    around: [Four; 6],
    balls: [Four; 4],
    middle: Four,
    more: Four,
    paints: [Four; 15],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Frame {
    eye: Four,
    corner: Four,
    across: Four,
    down: Four,
    ahead: Four,
    size: Four,
    sun_way: Four,
    sun_right: Four,
    sun_up: Four,
    sun: Four,
    zenith: Four,
    horizon: Four,
    glow: Four,
    haze: Four,
    lift: Four,
    gain: Four,
    accent: Four,
    skirting: Four,
    skirting_worn: Four,
    counts: [u32; 4],
    around: [Four; 6],
    lamps: [[Four; 2]; LAMPS],
    clouds: [Four; CLOUDS],
    puffs: [[Four; 3]; PUFFS],
    people: [Person; PEOPLE],
}

fn four([x, y, z]: V3, w: f32) -> Four {
    [x, y, z, w]
}

fn six(around: &[[V3; 2]; 3]) -> [Four; 6] {
    std::array::from_fn(|i| four(around[i / 2][i % 2], 0.0))
}

/// The first `N`, nearest to the eye first when there are more.
fn fit<T: Copy, const N: usize>(all: &[T], eye: V3, at: impl Fn(&T) -> V3, write: impl Fn(&T) -> [Four; 2], out: &mut [[Four; 2]; N]) -> u32 {
    let mut all = all.to_vec();
    if all.len() > N {
        all.sort_by(|a, b| length(sub(at(a), eye)).total_cmp(&length(sub(at(b), eye))));
    }
    out.iter_mut().zip(&all).for_each(|(o, a)| *o = write(a));
    all.len().min(N) as u32
}

impl Frame {
    pub fn new(setting: &Setting, scenery: &Scenery, view: &View, sun_dots: f32) -> Frame {
        let (p, sun) = (&setting.palette, &setting.baked.shadow);
        let (w, h) = (view.width as f32, view.height as f32);
        // 1 over how far ahead the film's player is, when they are close.
        let hero = scenery.people.iter().find(|p| p.hero).map(|p| dot(sub(p.middle, view.eye), view.ahead));
        let focus = hero.filter(|&z| z > 30.0 && z < SOFT).map_or(0.0, |z| 1.0 / z);
        let mut frame = Frame {
            eye: four(view.eye, scenery.second),
            corner: four(view.corner, w.min(h) / 420.0 * hero.map_or(0.0, |z| ((SOFT - z) / 150.0).clamp(0.0, 1.0))),
            across: four(view.across, view.pixel()),
            down: four(view.down, focus),
            ahead: four(view.ahead, NEAR),
            size: [w, h, 1.0 / w, 1.0 / h],
            sun_way: four(sun.way, sun_dots),
            sun_right: four(sun.right, sun.from[0]),
            sun_up: four(sun.up, sun.from[1]),
            sun: four(p.sun, p.exposure * scenery.exposure),
            zenith: four(p.zenith, 0.0),
            horizon: four(p.horizon, 0.0),
            glow: four(p.glow, 0.0),
            haze: four(p.haze, p.sight),
            lift: four(p.lift, 0.0),
            gain: four(p.gain, 0.0),
            accent: four(scenery.accent, scenery.bomb_light),
            skirting: four(p.skirting.colour, f32::from(p.skirting.stuff as u8)),
            skirting_worn: four(p.skirting.worn, 0.0),
            around: six(&scenery.around),
            ..bytemuck::Zeroable::zeroed()
        };
        let mut clouds = [[[0.0; 4]; 2]; CLOUDS];
        let cloud_count = fit(&scenery.clouds, view.eye, |c| c.0, |c| [four(c.0, c.1), [0.0; 4]], &mut clouds);
        frame.clouds = clouds.map(|c| c[0]);
        let lamp_count = fit(&scenery.lamps, view.eye, |l| l.at, |l| [four(l.at, l.reach), four(l.colour, 0.0)], &mut frame.lamps);
        let mut puffs = scenery.puffs.clone();
        puffs.sort_by(|a, b| length(sub(a.at, view.eye)).total_cmp(&length(sub(b.at, view.eye))));
        puffs.truncate(PUFFS);
        for (out, p) in frame.puffs.iter_mut().zip(&puffs) {
            *out = [four(p.at, p.wide), four(p.colour, p.high), [p.thick, f32::from(u8::from(p.burns)), p.clock, p.seed]];
        }
        for (out, p) in frame.people.iter_mut().zip(&scenery.people) {
            *out = Person {
                around: six(&p.around),
                balls: p.balls.map(|(at, size)| four(at, size)),
                middle: [dot(p.middle, sun.right), dot(p.middle, sun.up), dot(p.middle, sun.way), if p.hurt > 0.02 { p.hurt } else { 0.0 }],
                more: [f32::from(u8::from(p.hero)), 0.0, 0.0, 0.0],
                paints: p.paints.map(|c| four(c, 0.0)),
            };
        }
        frame.counts = [scenery.people.len().min(PEOPLE) as u32, lamp_count, cloud_count, puffs.len() as u32];
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_fits_the_smallest_cards() {
        assert!(size_of::<Frame>() <= 16384, "{}", size_of::<Frame>());
    }

    #[test]
    fn of_too_many_the_nearest_are_kept() {
        let all: Vec<V3> = (0..9).map(|i| [9.0 - i as f32, 0.0, 0.0]).collect();
        let mut out = [[[0.0; 4]; 2]; 3];
        assert_eq!(fit(&all, [0.0; 3], |&p| p, |&p| [four(p, 0.0), [0.0; 4]], &mut out), 3);
        assert_eq!(out.map(|o| o[0][0]), [1.0, 2.0, 3.0]);
    }
}
