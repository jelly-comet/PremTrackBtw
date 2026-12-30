//! Draws a match film's scene with a graphics card: the same light, colours
//! and places as `cs2_film`'s own renderer for the processor, with better
//! edges, shadows and smoke.
//!
//! It knows a map ([`Setting`]), a frame ([`Scenery`]) and a camera, and draws
//! into any picture it is given, in a window or not. It uses `wgpu`, which
//! Bevy itself draws with, in seven steps: people as the sun sees them, walls
//! and bodies and sky, smoke and sunbeams at half the size, everything
//! together with streaks and glows, and the spill of bright light on ever
//! smaller pictures and back, then the finished picture. No step needs more than the oldest cards that
//! Bevy runs on have.

mod frame;
mod map;

use cs2_film::plan::Camera;
use cs2_film::render::effects::Spark;
use cs2_film::render::view::View;
use cs2_film::render::{Scenery, Setting};
use cs2_film::world::{V3, add, cross, dot, scale, sub};
use wgpu::util::DeviceExt as _;

use map::Map;

/// The light between the steps, and how far away it comes from.
const LIGHT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// How open corners are.
const OPEN: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Places looked at in every pixel.
const SAMPLES: u32 = 4;
/// How often a picture is halved for the spill.
const SPILLS: usize = 7;
/// The people's shadow picture: 4 by 3 squares, as in common.wgsl.
const PEOPLE: [u32; 2] = [2048, 1536];

const COMMON: &str = include_str!("common.wgsl");
/// What the steps run, each behind [`COMMON`].
const SHADERS: [(&str, &str); 3] = [("people", include_str!("people.wgsl")), ("solid", include_str!("solid.wgsl")), ("airy", include_str!("airy.wgsl"))];

/// A drawer for one map and one size of picture.
pub struct Card {
    device: wgpu::Device,
    queue: wgpu::Queue,
    size: [u32; 2],
    map: Map,
    frame: wgpu::Buffer,
    /// The frame's numbers alone, and those with the map's pictures.
    alone: wgpu::BindGroup,
    all: wgpu::BindGroup,
    bodies: Grown,
    corners: Grown,
    sparks: Grown,
    pipelines: Pipelines,
    pictures: Pictures,
    /// What the last picture took.
    pub counts: Counts,
}

/// How much was drawn for a picture.
#[derive(Debug, Clone, Copy, Default)]
pub struct Counts {
    pub draws: u32,
    pub triangles: u32,
    pub written: u64,
}

struct Pipelines {
    people: wgpu::RenderPipeline,
    walls: wgpu::RenderPipeline,
    bodies: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    haze: wgpu::RenderPipeline,
    even_haze: wgpu::RenderPipeline,
    openness: wgpu::RenderPipeline,
    even_open: wgpu::RenderPipeline,
    together: wgpu::RenderPipeline,
    focus: wgpu::RenderPipeline,
    sparks: wgpu::RenderPipeline,
    spill: wgpu::RenderPipeline,
    smaller: wgpu::RenderPipeline,
    larger: wgpu::RenderPipeline,
    develop: wgpu::RenderPipeline,
}

/// What is drawn into on the way, and those pictures as the next step reads them.
struct Pictures {
    people: wgpu::TextureView,
    people_depth: wgpu::TextureView,
    many: wgpu::TextureView,
    depth: wgpu::TextureView,
    solid: wgpu::TextureView,
    haze: [wgpu::TextureView; 2],
    open: [wgpu::TextureView; 2],
    light: [wgpu::TextureView; 2],
    down: Vec<wgpu::TextureView>,
    up: Vec<wgpu::TextureView>,
    read_solid: wgpu::BindGroup,
    read_haze: wgpu::BindGroup,
    read_open: wgpu::BindGroup,
    read_together: wgpu::BindGroup,
    read_light: [wgpu::BindGroup; 2],
    read_down: Vec<wgpu::BindGroup>,
    read_up: Vec<wgpu::BindGroup>,
    read_all: wgpu::BindGroup,
}

/// A buffer that grows when it has to hold more.
struct Grown {
    buffer: wgpu::Buffer,
    usage: wgpu::BufferUsages,
}

impl Grown {
    fn new(device: &wgpu::Device, usage: wgpu::BufferUsages, size: u64) -> Grown {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        Grown { buffer: device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false }), usage }
    }

    fn fill<T: bytemuck::NoUninit>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[T]) -> u64 {
        let data: &[u8] = bytemuck::cast_slice(data);
        if data.len() as u64 > self.buffer.size() {
            *self = Grown::new(device, self.usage, (data.len() as u64 * 3 / 2).next_multiple_of(4));
        }
        queue.write_buffer(&self.buffer, 0, data);
        data.len() as u64
    }
}

/// A corner of a body: place, direction, and whose it is, its paint and how
/// much sky it sees.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BodyCorner {
    at: V3,
    normal: [i16; 4],
    what: [u8; 4],
}

/// A streak or a glow, as `spark_corner` in airy.wgsl reads it.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Shine {
    ends: [f32; 4],
    more: [f32; 4],
    one: [f32; 4],
    two: [f32; 4],
}

/// A direction in whole numbers.
fn small(n: V3) -> [i16; 4] {
    let [x, y, z] = n.map(|v| (v * 32767.0).round() as i16);
    [x, y, z, 0]
}

impl Card {
    /// Gets the card ready for a map. `format` is that of the pictures it
    /// will draw into: the plain one, without a conversion to sRGB.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, setting: &Setting, size: [u32; 2], format: wgpu::TextureFormat) -> Card {
        let map = Map::new(device, queue, setting);
        let layouts = Layouts::new(device);
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame"),
            size: size_of::<frame::Frame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pictures = Pictures::new(device, &layouts, size);
        let alone = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame"),
            layout: &layouts.alone,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() }],
        });
        let all = map.bind(device, &layouts.all, &frame, &pictures.people);
        let pipelines = Pipelines::new(device, &layouts, format);
        let vertex = wgpu::BufferUsages::VERTEX;
        Card {
            device: device.clone(),
            queue: queue.clone(),
            size,
            map,
            frame,
            alone,
            all,
            bodies: Grown::new(device, vertex, 1 << 21),
            corners: Grown::new(device, wgpu::BufferUsages::INDEX, 1 << 20),
            sparks: Grown::new(device, vertex, 1 << 14),
            pipelines,
            pictures,
            counts: Counts::default(),
        }
    }

    /// Draws a frame into `out`, which has the size and format given to [`Card::new`].
    pub fn draw(&mut self, setting: &Setting, scenery: &Scenery, camera: &Camera, commands: &mut wgpu::CommandEncoder, out: &wgpu::TextureView) {
        let view = View::new(camera, self.size[0] as usize, self.size[1] as usize);
        let frame = frame::Frame::new(setting, scenery, &view, self.map.sun_dots);
        self.queue.write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        let (points, corners) = bodies(scenery);
        let sparks: Vec<Shine> = scenery.sparks.iter().filter_map(|s| shine(s, &view)).collect();
        self.counts = Counts { draws: 0, triangles: 0, written: size_of::<frame::Frame>() as u64 };
        self.counts.written += self.bodies.fill(&self.device, &self.queue, &points);
        self.counts.written += self.corners.fill(&self.device, &self.queue, &corners);
        self.counts.written += self.sparks.fill(&self.device, &self.queue, &sparks);
        let corners = 0..corners.len() as u32;

        let (pipes, pics) = (&self.pipelines, &self.pictures);
        if !scenery.people.is_empty() {
            let mut pass = begin(commands, "people", &pics.people, None, Some(&pics.people_depth), Some(NOTHING));
            pass.set_bind_group(0, &self.alone, &[]);
            pass.set_pipeline(&pipes.people);
            pass.set_vertex_buffer(0, self.bodies.buffer.slice(..));
            pass.set_index_buffer(self.corners.buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(corners.clone(), 0, 0..1);
            self.counts.add(corners.len());
        }
        {
            let mut pass = begin(commands, "solid", &pics.many, Some(&pics.solid), Some(&pics.depth), Some(wgpu::Color::TRANSPARENT));
            pass.set_bind_group(0, &self.all, &[]);
            pass.set_pipeline(&pipes.bodies);
            pass.set_vertex_buffer(0, self.bodies.buffer.slice(..));
            pass.set_index_buffer(self.corners.buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(corners.clone(), 0, 0..1);
            self.counts.add(corners.len());
            pass.set_pipeline(&pipes.walls);
            pass.set_vertex_buffer(0, self.map.walls.slice(..));
            for group in seen(&self.map.groups, &view) {
                pass.draw(group.first * 3..(group.first + group.count) * 3, 0..1);
                self.counts.add(group.count as usize * 3);
            }
            pass.set_pipeline(&pipes.sky);
            pass.draw(0..3, 0..1);
            self.counts.add(3);
        }
        let mut sheet = |commands: &mut wgpu::CommandEncoder, name: &str, pipe: &wgpu::RenderPipeline, from: &wgpu::BindGroup, to: &wgpu::TextureView| {
            let mut pass = begin(commands, name, to, None, None, None);
            pass.set_bind_group(0, &self.all, &[]);
            pass.set_bind_group(1, from, &[]);
            pass.set_pipeline(pipe);
            pass.draw(0..3, 0..1);
            self.counts.add(3);
        };
        sheet(commands, "haze", &pipes.haze, &pics.read_solid, &pics.haze[0]);
        sheet(commands, "even haze", &pipes.even_haze, &pics.read_haze, &pics.haze[1]);
        sheet(commands, "open", &pipes.openness, &pics.read_solid, &pics.open[0]);
        sheet(commands, "even open", &pipes.even_open, &pics.read_open, &pics.open[1]);
        sheet(commands, "together", &pipes.together, &pics.read_together, &pics.light[0]);
        if !sparks.is_empty() {
            let mut pass = commands.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sparks"),
                color_attachments: &[Some(attach(&pics.light[0], None, None))],
                ..Default::default()
            });
            pass.set_bind_group(0, &self.all, &[]);
            pass.set_bind_group(1, &pics.read_solid, &[]);
            pass.set_pipeline(&pipes.sparks);
            pass.set_vertex_buffer(0, self.sparks.buffer.slice(..));
            pass.draw(0..4, 0..sparks.len() as u32);
            self.counts.draws += 1;
            self.counts.triangles += 2 * sparks.len() as u32;
        }
        let mut sheet = |commands: &mut wgpu::CommandEncoder, name: &str, pipe: &wgpu::RenderPipeline, from: &wgpu::BindGroup, to: &wgpu::TextureView| {
            let mut pass = begin(commands, name, to, None, None, None);
            pass.set_bind_group(0, &self.all, &[]);
            pass.set_bind_group(1, from, &[]);
            pass.set_pipeline(pipe);
            pass.draw(0..3, 0..1);
            self.counts.add(3);
        };
        sheet(commands, "focus", &pipes.focus, &pics.read_light[0], &pics.light[1]);
        sheet(commands, "spill", &pipes.spill, &pics.read_light[1], &pics.down[0]);
        for i in 1..pics.down.len() {
            sheet(commands, "smaller", &pipes.smaller, &pics.read_down[i - 1], &pics.down[i]);
        }
        for i in (0..pics.up.len()).rev() {
            sheet(commands, "larger", &pipes.larger, &pics.read_up[i], &pics.up[i]);
        }
        sheet(commands, "develop", &pipes.develop, &pics.read_all, out);
    }
}

impl Counts {
    fn add(&mut self, corners: usize) {
        self.draws += 1;
        self.triangles += corners as u32 / 3;
    }
}

/// Farther from the sun than anything.
const NOTHING: wgpu::Color = wgpu::Color { r: -1e6, g: 0.0, b: 0.0, a: 0.0 };

fn attach<'a>(to: &'a wgpu::TextureView, resolve: Option<&'a wgpu::TextureView>, clear: Option<wgpu::Color>) -> wgpu::RenderPassColorAttachment<'a> {
    let load = clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear);
    // Of a picture with many samples only their mean is kept.
    let store = if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store };
    wgpu::RenderPassColorAttachment { view: to, depth_slice: None, resolve_target: resolve, ops: wgpu::Operations { load, store } }
}

fn begin<'a>(
    commands: &'a mut wgpu::CommandEncoder,
    name: &str,
    to: &wgpu::TextureView,
    resolve: Option<&wgpu::TextureView>,
    depth: Option<&wgpu::TextureView>,
    clear: Option<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    commands.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(name),
        color_attachments: &[Some(attach(to, resolve, Some(clear.unwrap_or(wgpu::Color::TRANSPARENT))))],
        depth_stencil_attachment: depth.map(|view| wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

/// The groups of walls the camera may see, near ones first, so that they hide
/// what is behind them before it costs anything.
fn seen(groups: &[cs2_film::world::Group], view: &View) -> Vec<cs2_film::world::Group> {
    let (w, h) = (view.width as f32, view.height as f32);
    let ways = [view.way(0.0, 0.0), view.way(w, 0.0), view.way(w, h), view.way(0.0, h)];
    // Planes through the eye with the picture on their inner side.
    let sides = [0, 1, 2, 3].map(|i| {
        let side = cross(ways[i], ways[(i + 1) % 4]);
        if dot(side, view.ahead) < 0.0 { scale(side, -1.0) } else { side }
    });
    let mut out: Vec<(f32, cs2_film::world::Group)> = groups
        .iter()
        .filter(|g| {
            let farthest = |way: V3| (0..3).map(|i| way[i] * (if way[i] > 0.0 { g.high[i] } else { g.low[i] } - view.eye[i])).sum::<f32>();
            farthest(view.ahead) > 0.0 && sides.iter().all(|&s| farthest(s) >= 0.0)
        })
        .map(|g| ((0..3).map(|i| (g.low[i] - view.eye[i]).max(view.eye[i] - g.high[i]).max(0.0).powi(2)).sum(), *g))
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.into_iter().map(|g| g.1).collect()
}

/// The corners of all bodies, and the triangles between them.
fn bodies(scenery: &Scenery) -> (Vec<BodyCorner>, Vec<u32>) {
    let mesh = &scenery.mesh;
    let mut points: Vec<BodyCorner> = (0..mesh.points.len())
        .map(|i| BodyCorner { at: mesh.points[i], normal: small(mesh.normals[i]), what: [255, 0, (mesh.open[i] * 255.0) as u8, 0] })
        .collect();
    for piece in &mesh.pieces {
        for t in &mesh.triangles[piece.first as usize..(piece.first + piece.count) as usize] {
            for c in t.corners {
                points[c as usize].what[0] = piece.owner.min(255) as u8;
                points[c as usize].what[1] = t.paint as u8;
            }
        }
    }
    (points, mesh.triangles.iter().flat_map(|t| t.corners).collect())
}

/// Where a spark is in the picture, if it is ahead.
fn shine(spark: &Spark, view: &View) -> Option<Shine> {
    let [r, g, b] = [0, 1, 2];
    match *spark {
        Spark::Glow { at, size, colour, sharp } => {
            let (x, y, z) = view.place(at)?;
            let wide = size / (z * view.pixel());
            (wide >= 0.3).then_some(Shine {
                ends: [x, y, wide, 0.0],
                more: [z, 0.0, size, 0.0],
                one: [colour[r], colour[g], colour[b], sharp as f32],
                two: [0.0; 4],
            })
        }
        Spark::Streak { from, to, size, colours } => {
            // Cut off what lies behind the camera.
            let ahead = |p: V3| dot(sub(p, view.eye), view.ahead) - 4.0;
            let (a, b_) = (ahead(from), ahead(to));
            if a < 0.0 && b_ < 0.0 {
                return None;
            }
            let (mut ends, mut colours) = ([from, to], colours);
            if a < 0.0 || b_ < 0.0 {
                let mix = |p: [V3; 2]| add(p[0], scale(sub(p[1], p[0]), a / (a - b_)));
                let behind = usize::from(a >= 0.0);
                (ends[behind], colours[behind]) = (mix(ends), mix(colours));
            }
            let [p, q] = ends.map(|p| view.place(add(p, scale(view.ahead, 0.01))));
            let (p, q) = (p?, q?);
            let widest = (size / (p.2.min(q.2) * view.pixel())).clamp(0.9, 4.0) * 2.0 + 1.0;
            let four = |c: V3| [c[r], c[g], c[b], 0.0];
            Some(Shine { ends: [p.0, p.1, q.0, q.1], more: [1.0 / p.2, 1.0 / q.2, size, widest], one: four(colours[0]), two: four(colours[1]) })
        }
    }
}

/// How the passes are given what they read.
struct Layouts {
    alone: wgpu::BindGroupLayout,
    all: wgpu::BindGroupLayout,
    /// Three pictures and how to smooth them.
    trio: wgpu::BindGroupLayout,
}

impl Layouts {
    fn new(device: &wgpu::Device) -> Layouts {
        use wgpu::BindingType as Is;
        use wgpu::TextureSampleType::{Float, Uint};
        use wgpu::TextureViewDimension::{D2, D2Array, D3};
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let layout = |name, all: &[Is]| {
            let entries: Vec<_> =
                all.iter().enumerate().map(|(i, &ty)| wgpu::BindGroupLayoutEntry { binding: i as u32, visibility: if i == 0 { both } else { wgpu::ShaderStages::FRAGMENT }, ty, count: None }).collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(name), entries: &entries })
        };
        let frame = Is::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let picture = |sample_type, view_dimension| Is::Texture { sample_type, view_dimension, multisampled: false };
        let (exact, smooth) = (Float { filterable: false }, Float { filterable: true });
        let sampler = Is::Sampler;
        Layouts {
            alone: layout("frame", &[frame]),
            all: layout(
                "map",
                &[
                    frame,
                    picture(exact, D2),
                    picture(Uint, D2),
                    picture(exact, D2),
                    picture(exact, D2),
                    picture(smooth, D2Array),
                    sampler(wgpu::SamplerBindingType::Filtering),
                    picture(smooth, D3),
                    picture(exact, D2),
                    sampler(wgpu::SamplerBindingType::NonFiltering),
                ],
            ),
            trio: layout("trio", &[picture(smooth, D2), picture(smooth, D2), picture(smooth, D2), sampler(wgpu::SamplerBindingType::Filtering)]),
        }
    }
}

impl Pipelines {
    fn new(device: &wgpu::Device, layouts: &Layouts, format: wgpu::TextureFormat) -> Pipelines {
        let [people, solid, airy] = SHADERS.map(|(name, own)| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(format!("{COMMON}{own}").into()) })
        });
        let layout = |groups: &[&wgpu::BindGroupLayout]| {
            let groups: Vec<_> = groups.iter().map(|&g| Some(g)).collect();
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &groups, immediate_size: 0 })
        };
        let (alone, all, trio) = (layout(&[&layouts.alone]), layout(&[&layouts.all]), layout(&[&layouts.all, &layouts.trio]));

        use wgpu::VertexFormat::*;
        let body = wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm16x4, 2 => Uint8x4];
        let wall = wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm16x4, 2 => Float32x3, 3 => Uint32];
        let spark = [0, 1, 2, 3].map(|i| wgpu::VertexAttribute { format: Float32x4, offset: 16 * i, shader_location: i as u32 });
        let corners = |size: usize, attributes| wgpu::VertexBufferLayout { array_stride: size as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes };
        let bodies = corners(size_of::<BodyCorner>(), &body);
        let walls = corners(size_of::<map::WallCorner>(), &wall);
        let sparks = wgpu::VertexBufferLayout { step_mode: wgpu::VertexStepMode::Instance, ..corners(size_of::<Shine>(), &spark) };

        /// What differs from one pipeline to the next.
        struct Made<'a> {
            layout: &'a wgpu::PipelineLayout,
            module: &'a wgpu::ShaderModule,
            entries: [&'a str; 2],
            buffer: Option<wgpu::VertexBufferLayout<'a>>,
            format: wgpu::TextureFormat,
            samples: u32,
            depth: Option<wgpu::CompareFunction>,
            closed: bool,
            adds: bool,
        }
        let make = |m: Made| {
            let one = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(m.entries[1]),
                layout: Some(m.layout),
                vertex: wgpu::VertexState { module: m.module, entry_point: Some(m.entries[0]), compilation_options: Default::default(), buffers: &[m.buffer.clone()][..usize::from(m.buffer.is_some())] },
                primitive: wgpu::PrimitiveState {
                    topology: if m.adds { wgpu::PrimitiveTopology::TriangleStrip } else { wgpu::PrimitiveTopology::TriangleList },
                    cull_mode: m.closed.then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: m.depth.map(|compare| wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: m.samples, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: m.module,
                    entry_point: Some(m.entries[1]),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: m.format,
                        blend: m.adds.then_some(wgpu::BlendState { color: one, alpha: one }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        // Near things have the greater depth.
        let nearer = Some(wgpu::CompareFunction::GreaterEqual);
        let on_solid = |entries, buffer, closed| make(Made { layout: &all, module: &solid, entries, buffer, format: LIGHT, samples: SAMPLES, depth: nearer, closed, adds: false });
        let sheet = |entry, format| make(Made { layout: &trio, module: &airy, entries: ["sheet", entry], buffer: None, format, samples: 1, depth: None, closed: false, adds: false });
        Pipelines {
            people: make(Made {
                layout: &alone,
                module: &people,
                entries: ["corner", "near"],
                buffer: Some(bodies.clone()),
                format: wgpu::TextureFormat::R32Float,
                samples: 1,
                depth: nearer,
                closed: false,
                adds: false,
            }),
            walls: on_solid(["wall_corner", "wall"], Some(walls), false),
            bodies: on_solid(["body_corner", "body"], Some(bodies), true),
            sky: on_solid(["sky_corner", "sky"], None, false),
            haze: sheet("haze", LIGHT),
            even_haze: sheet("even_out", LIGHT),
            openness: sheet("openness", OPEN),
            even_open: sheet("even_out", OPEN),
            together: sheet("together", LIGHT),
            focus: sheet("focus", LIGHT),
            sparks: make(Made { layout: &trio, module: &airy, entries: ["spark_corner", "spark"], buffer: Some(sparks), format: LIGHT, samples: 1, depth: None, closed: false, adds: true }),
            spill: sheet("spill", LIGHT),
            smaller: sheet("smaller", LIGHT),
            larger: sheet("larger", LIGHT),
            develop: sheet("develop", format),
        }
    }
}

impl Pictures {
    fn new(device: &wgpu::Device, layouts: &Layouts, [width, height]: [u32; 2]) -> Pictures {
        use wgpu::TextureUsages as Usage;
        let picture = |name: &str, [width, height]: [u32; 2], format, samples| {
            let usage = if samples > 1 || format == DEPTH { Usage::RENDER_ATTACHMENT } else { Usage::RENDER_ATTACHMENT | Usage::TEXTURE_BINDING };
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(name),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            });
            texture.create_view(&Default::default())
        };
        let part = |n: u32| [width.div_ceil(n), height.div_ceil(n)];
        let size = [width, height];
        let solid = picture("solid", size, LIGHT, 1);
        let haze = [picture("haze", part(2), LIGHT, 1), picture("even haze", part(2), LIGHT, 1)];
        let open = [picture("open", part(2), OPEN, 1), picture("even open", part(2), OPEN, 1)];
        let light = [picture("light", size, LIGHT, 1), picture("focused", size, LIGHT, 1)];
        let down: Vec<_> = (1..=SPILLS).map(|i| picture("smaller", part(1 << i), LIGHT, 1)).collect();
        let up: Vec<_> = (1..SPILLS).map(|i| picture("larger", part(1 << i), LIGHT, 1)).collect();
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let read = |first: &wgpu::TextureView, second: &wgpu::TextureView, third: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layouts.trio,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(first) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(second) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(third) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&sampler) },
                ],
            })
        };
        Pictures {
            people: picture("people", PEOPLE, wgpu::TextureFormat::R32Float, 1),
            people_depth: picture("people depth", PEOPLE, DEPTH, 1),
            many: picture("many", size, LIGHT, SAMPLES),
            depth: picture("depth", size, DEPTH, SAMPLES),
            read_solid: read(&solid, &solid, &solid),
            read_haze: read(&solid, &haze[0], &solid),
            read_open: read(&solid, &open[0], &solid),
            read_together: read(&solid, &haze[1], &open[1]),
            read_light: [read(&light[0], &light[0], &light[0]), read(&light[1], &light[1], &light[1])],
            read_down: down.iter().map(|d| read(d, d, d)).collect(),
            read_up: (0..up.len()).map(|i| read(if i + 1 < up.len() { &up[i + 1] } else { &down[i + 1] }, &down[i], &down[i])).collect(),
            read_all: read(&light[1], &up[0], &up[0]),
            solid,
            haze,
            open,
            light,
            down,
            up,
        }
    }
}

/// A picture filled at once.
fn filled(device: &wgpu::Device, queue: &wgpu::Queue, name: &str, size: wgpu::Extent3d, levels: u32, format: wgpu::TextureFormat, data: &[u8]) -> wgpu::TextureView {
    let dimension = if name == "noise" { wgpu::TextureDimension::D3 } else { wgpu::TextureDimension::D2 };
    let about = wgpu::TextureDescriptor {
        label: Some(name),
        size,
        mip_level_count: levels,
        sample_count: 1,
        dimension,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    device.create_texture_with_data(queue, &about, wgpu::util::TextureDataOrder::LayerMajor, data).create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use naga::back::{glsl, hlsl, spv};
    use naga::valid::{Capabilities, ValidationFlags, Validator};

    use super::*;

    #[test]
    fn every_kind_of_driver_gets_shaders_it_can_take() {
        for (name, own) in SHADERS {
            let source = format!("{COMMON}{own}");
            let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&source)));
            let info = Validator::new(ValidationFlags::all(), Capabilities::empty()).validate(&module).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&source)));
            spv::write_vec(&module, &info, &spv::Options::default(), None).unwrap();
            for entry in &module.entry_points {
                let (stage, called) = (entry.stage, entry.name.clone());
                // Direct3D 12 with the oldest shaders it knows, and OpenGL ES 3.1.
                let part = hlsl::PipelineOptions { entry_point: Some((stage, called.clone())) };
                hlsl::Writer::new(&mut String::new(), &Default::default(), &part).write(&module, &info, None).unwrap_or_else(|e| panic!("{called}: {e}"));
                let part = glsl::PipelineOptions { shader_stage: stage, entry_point: called.clone(), multiview: None };
                let mut out = String::new();
                glsl::Writer::new(&mut out, &module, &info, &Default::default(), &part, Default::default()).and_then(|mut w| w.write()).unwrap_or_else(|e| panic!("{called}: {e}"));
            }
        }
    }

    #[test]
    fn walls_beside_and_behind_the_camera_are_left_out() {
        let camera = Camera { eye: [0.0; 3], target: [100.0, 0.0, 0.0], roll: 0.0, fov: 60.0 };
        let view = View::new(&camera, 160, 90);
        let group = |x: f32, y: f32| cs2_film::world::Group { first: x as u32, count: 1, low: [x, y, -1.0], high: [x + 5.0, y + 5.0, 1.0] };
        let seen = seen(&[group(500.0, 0.0), group(100.0, 0.0), group(100.0, 400.0)], &view);
        assert_eq!(seen.iter().map(|g| g.first).collect::<Vec<_>>(), [100, 500]);
    }

    #[test]
    fn a_streak_from_behind_the_camera_starts_before_it() {
        let camera = Camera { eye: [0.0; 3], target: [100.0, 0.0, 0.0], roll: 0.0, fov: 60.0 };
        let view = View::new(&camera, 160, 90);
        let streak = |from| Spark::Streak { from, to: [100.0, 0.0, 0.0], size: 1.0, colours: [[1.0; 3]; 2] };
        let shown = shine(&streak([-100.0, 10.0, 0.0]), &view).unwrap();
        assert!(shown.ends.iter().all(|v| v.is_finite()) && shown.more[0] > 0.2, "{shown:?}");
        assert!(shine(&Spark::Glow { at: [-10.0, 0.0, 0.0], size: 5.0, colour: [1.0; 3], sharp: 2 }, &view).is_none());
    }
}
