//! A map on the card: its walls, its baked light and what its surfaces look like.

use cs2_film::render::effects::CELLS;
use cs2_film::render::texture::{KINDS, LEVELS, SIDE};
use cs2_film::render::{Setting, bake};
use cs2_film::world::{Group, V3, cross, dot, length, sub};
use wgpu::util::DeviceExt as _;

use super::filled;

/// The most triangles drawn or left out together.
const MOST: u32 = 1500;
/// Charts in one row of their picture, and how many dots each takes.
const ROW: usize = 256;
const EACH: usize = 4;
/// How wide the picture is that holds the baked light, row after row.
const WIDE: usize = 4096;

pub struct Map {
    pub walls: wgpu::Buffer,
    pub groups: Vec<Group>,
    /// Dots of the sun's map per game unit.
    pub sun_dots: f32,
    charts: wgpu::TextureView,
    baked: wgpu::TextureView,
    sun: wgpu::TextureView,
    blocks: wgpu::TextureView,
    surfaces: wgpu::TextureView,
    noise: wgpu::TextureView,
    wrapping: wgpu::Sampler,
    plain: wgpu::Sampler,
}

/// A corner of a wall: where it is, which way it faces, how far it is from
/// each side of its triangle that shows a worn rim, its chart, and how much
/// nearer it counts.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct WallCorner {
    at: V3,
    normal: [i16; 4],
    rims: V3,
    chart: u32,
    nearer: f32,
}

fn flat(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d { width, height, depth_or_array_layers: 1 }
}

impl Map {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, setting: &Setting) -> Map {
        use wgpu::TextureFormat::{R8Unorm, R32Float, Rg32Float, Rgba8Unorm, Rgba16Uint, Rgba32Float};
        let baked = &setting.baked;
        let walls = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("walls"),
            contents: bytemuck::cast_slice(&walls(setting)),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let picture = |name: &str, width: usize, height: usize, format, data: &[u8]| filled(device, queue, name, flat(width as u32, height as u32), 1, format, data);

        let mut charts: Vec<[f32; 4]> = baked.charts.iter().flat_map(chart).collect();
        charts.resize(charts.len().next_multiple_of(ROW * EACH).max(ROW * EACH), [0.0; 4]);
        let mut light = baked.light.clone();
        light.resize(light.len().next_multiple_of(WIDE).max(WIDE), [0; 4]);
        let sun = &baked.shadow;
        let side = sun.near.len().isqrt();
        let blocks = sun.blocks.len().isqrt();

        let surfaces: Vec<u32> = (0..KINDS).flat_map(|kind| (0..LEVELS).flat_map(move |level| setting.textures.level(kind, level).iter().copied())).collect();
        let layers = wgpu::Extent3d { width: SIDE as u32, height: SIDE as u32, depth_or_array_layers: KINDS as u32 };
        let noise: Vec<u8> = setting.haze.dots.iter().map(|v| (v * 255.0).round() as u8).collect();
        let cells = wgpu::Extent3d { width: CELLS as u32, height: CELLS as u32, depth_or_array_layers: CELLS as u32 };
        let linear = wgpu::FilterMode::Linear;
        let again = wgpu::AddressMode::Repeat;
        Map {
            walls,
            groups: setting.world.groups(MOST),
            sun_dots: sun.dots,
            charts: picture("charts", ROW * EACH, charts.len() / (ROW * EACH), Rgba32Float, bytemuck::cast_slice(&charts)),
            baked: picture("baked", WIDE, light.len() / WIDE, Rgba16Uint, bytemuck::cast_slice(&light)),
            sun: picture("sun", side, side, R32Float, bytemuck::cast_slice(&sun.near)),
            blocks: picture("blocks", blocks, blocks, Rg32Float, bytemuck::cast_slice(&sun.blocks)),
            surfaces: filled(device, queue, "surfaces", layers, LEVELS as u32, Rgba8Unorm, bytemuck::cast_slice(&surfaces)),
            noise: filled(device, queue, "noise", cells, 1, R8Unorm, &noise),
            wrapping: device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: again,
                address_mode_v: again,
                address_mode_w: again,
                mag_filter: linear,
                min_filter: linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: 8,
                ..Default::default()
            }),
            plain: device.create_sampler(&Default::default()),
        }
    }

    /// Everything a pass may read, as common.wgsl lists it.
    pub fn bind(&self, device: &wgpu::Device, layout: &wgpu::BindGroupLayout, frame: &wgpu::Buffer, people: &wgpu::TextureView) -> wgpu::BindGroup {
        use wgpu::BindingResource::{Sampler, TextureView};
        let all = [
            frame.as_entire_binding(),
            TextureView(&self.charts),
            TextureView(&self.baked),
            TextureView(&self.sun),
            TextureView(&self.blocks),
            TextureView(&self.surfaces),
            Sampler(&self.wrapping),
            TextureView(&self.noise),
            TextureView(people),
            Sampler(&self.plain),
        ];
        let entries: Vec<_> = all.into_iter().enumerate().map(|(i, resource)| wgpu::BindGroupEntry { binding: i as u32, resource }).collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("map"), layout, entries: &entries })
    }
}

/// A chart in four dots, as `wall` in solid.wgsl reads them.
fn chart(c: &bake::Chart) -> [[f32; 4]; EACH] {
    let ([r, g, b], [wr, wg, wb]) = (c.coat.colour, c.coat.worn);
    [
        [c.from[0], c.from[1], c.dots, c.foot],
        // Split, as a large number would lose its end.
        [(c.first % WIDE as u32) as f32, (c.first / WIDE as u32) as f32, c.wide as f32, c.high as f32],
        [r, g, b, f32::from(c.coat.stuff as u8)],
        [wr, wg, wb, f32::from(c.axis * 2 + u8::from(c.turned))],
    ]
}

fn walls(setting: &Setting) -> Vec<WallCorner> {
    let (world, baked) = (&setting.world, &setting.baked);
    let mut out = Vec::with_capacity(world.order.len() * 3);
    for (&t, face) in world.order.iter().zip(&baked.faces) {
        let corners = world.corners(t);
        let area = length(cross(sub(corners[1], corners[0]), sub(corners[2], corners[0])));
        for (i, &at) in corners.iter().enumerate() {
            // A corner is on two sides, and as far as can be from the third.
            let rims = [0, 1, 2].map(|side| {
                let (a, b) = (corners[side], corners[(side + 1) % 3]);
                let far = area / length(sub(b, a)).max(1e-6);
                let stands_out = face.rims[side][2] < 1e5 || face.rims[side][0] != 0.0 || face.rims[side][1] != 0.0;
                match (stands_out, i == (side + 2) % 3) {
                    (false, _) => 1e4,
                    (true, true) => far,
                    (true, false) => 0.0,
                }
            });
            out.push(WallCorner { at, normal: super::small(face.normal), rims, chart: face.chart, nearer: face.nearer });
        }
    }
    debug_assert!(out.iter().all(|c| dot(c.at, c.at).is_finite()));
    out
}
