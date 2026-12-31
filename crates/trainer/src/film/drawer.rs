//! Hands the film its pictures from the graphics card, several at once under
//! way; when no card works, or one stops working, the processor draws.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use bevy::tasks::block_on;
use cs2_film::make::Drawer;
use cs2_film::plan::{Camera, Picture};
use cs2_film::render::{Moment, Renderer, Setting};
use cs2_film::world::World;

use super::card::Card;

/// Pictures under way at once: one being drawn, one on its way back and one
/// being got ready.
const AHEAD: usize = 3;
/// As the numbers of a [`Picture`] are.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The film draws with the very copy of `wgpu` that Bevy has: this compiles
/// only while they are the same.
const _: fn(wgpu::Device) -> bevy::render::renderer::RenderDevice = bevy::render::renderer::RenderDevice::new;

/// Gets the best card ready for a map. Without one it fails, and says why.
/// `software` takes one that is only imitated, too.
pub fn new(world: &World, map: &str, size: [usize; 2], cache: &Path, software: bool) -> Result<Box<dyn Drawer>> {
    let about = wgpu::InstanceDescriptor { backends: wgpu::Backends::PRIMARY | wgpu::Backends::GL, ..wgpu::InstanceDescriptor::new_without_display_handle_from_env() };
    let instance = wgpu::Instance::new(about);
    let mut adapters = block_on(instance.enumerate_adapters(wgpu::Backends::from_env().unwrap_or(wgpu::Backends::all())));
    // An imitation is slower than the film's own drawing on the processor.
    adapters.retain(|a| software || a.get_info().device_type != wgpu::DeviceType::Cpu);
    adapters.sort_by_key(|a| {
        let about = a.get_info();
        let kind = match about.device_type {
            wgpu::DeviceType::DiscreteGpu => 0,
            wgpu::DeviceType::IntegratedGpu => 1,
            _ => 2,
        };
        (kind, about.backend == wgpu::Backend::Gl)
    });
    if adapters.is_empty() {
        bail!("there is no graphics card with Vulkan, Direct3D 12 or OpenGL");
    }
    let setting = Setting::new(world, map, cache);
    let size = size.map(|n| n as u32);
    let mut whys = Vec::new();
    for adapter in adapters {
        let about = adapter.get_info();
        let name = format!("{} ({})", about.name, about.backend);
        match OnCard::open(&adapter, &setting, size) {
            Ok(on_card) => {
                eprintln!("Drawn by {name}");
                return Ok(Box::new(Films { setting, size, on_card: Some(on_card), asked: VecDeque::new(), instead: None, map: map.into(), cache: cache.into() }));
            }
            Err(why) => whys.push(format!("{name}: {why:#}")),
        }
    }
    bail!("no graphics card works: {}", whys.join("; "))
}

/// Draws on the card, and on the processor from the moment that fails.
struct Films {
    setting: Setting,
    size: [u32; 2],
    on_card: Option<OnCard>,
    /// What was asked for and not yet given, to draw it again if need be.
    asked: VecDeque<(Moment, Camera)>,
    instead: Option<Renderer>,
    map: String,
    cache: std::path::PathBuf,
}

impl Drawer for Films {
    fn ask(&mut self, moment: Moment, camera: &Camera) -> Result<()> {
        if let Some(on_card) = &mut self.on_card {
            on_card.ask(&self.setting, &moment, camera);
        }
        self.asked.push_back((moment, *camera));
        Ok(())
    }

    fn next(&mut self) -> Result<Picture> {
        let (moment, camera) = self.asked.pop_front().context("no picture was asked for")?;
        if let Some(on_card) = &mut self.on_card {
            match on_card.next() {
                Ok(picture) => return Ok(picture),
                Err(why) => {
                    eprintln!("The card stopped, the processor goes on: {why:#}");
                    self.on_card = None;
                }
            }
        }
        let renderer = self.instead.get_or_insert_with(|| Renderer::new(&self.setting.world, &self.map, &self.cache));
        let mut picture = Picture::new(self.size[0] as usize, self.size[1] as usize);
        renderer.draw(&moment, &camera, &mut picture);
        Ok(picture)
    }

    fn ahead(&self) -> usize {
        AHEAD
    }
}

impl Drop for Films {
    fn drop(&mut self) {
        if let Some(on_card) = &self.on_card {
            on_card.report();
        }
    }
}

/// A picture on its way back.
struct Coming {
    buffer: wgpu::Buffer,
    submission: wgpu::SubmissionIndex,
    ready: Receiver<Result<(), wgpu::BufferAsyncError>>,
}

struct OnCard {
    device: wgpu::Device,
    queue: wgpu::Queue,
    card: Card,
    picture: wgpu::Texture,
    coming: VecDeque<Coming>,
    /// Buffers that are free again.
    free: Vec<wgpu::Buffer>,
    /// Seconds spent on putting things in their places, on telling the card
    /// what to do, on waiting for it and on taking its pictures.
    spent: [f32; 4],
    /// The first thing that went wrong.
    wrong: Arc<Mutex<Option<String>>>,
}

impl OnCard {
    fn open(adapter: &wgpu::Adapter, setting: &Setting, size: [u32; 2]) -> Result<OnCard> {
        let has = adapter.limits();
        // What every card that Bevy runs on has, and textures as large as this one allows.
        let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(has.clone()).using_alignment(has.clone());
        let limits = wgpu::Limits { max_buffer_size: has.max_buffer_size, max_texture_array_layers: has.max_texture_array_layers.min(256), ..limits };
        let about = wgpu::DeviceDescriptor { label: Some("film"), required_limits: limits, ..Default::default() };
        let (device, queue) = block_on(adapter.request_device(&about))?;
        let wrong = Arc::new(Mutex::new(None));
        let note = |wrong: &Arc<Mutex<Option<String>>>| {
            let wrong = wrong.clone();
            move |why: String| {
                wrong.lock().expect("no one panics here").get_or_insert(why);
            }
        };
        let (error, lost) = (note(&wrong), note(&wrong));
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| error(e.to_string())));
        device.set_device_lost_callback(move |_, why| lost(why));
        let card = Card::new(&device, &queue, setting, size, FORMAT);
        let picture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let on_card = OnCard { device, queue, card, picture, coming: VecDeque::new(), free: Vec::new(), spent: [0.0; 4], wrong };
        on_card.device.poll(wgpu::PollType::wait_indefinitely())?;
        on_card.check()?;
        Ok(on_card)
    }

    /// What took how long, for whoever looks into it.
    fn report(&self) {
        let [scenery, commands, waiting, copying] = self.spent;
        eprintln!("The card: {scenery:.2} s for the scenery, {commands:.2} s for its commands, {waiting:.2} s waiting, {copying:.2} s copying");
    }

    fn check(&self) -> Result<()> {
        match &*self.wrong.lock().expect("no one panics here") {
            Some(why) => Err(anyhow!("{why}")),
            None => Ok(()),
        }
    }

    /// Bytes from one row to the next in a buffer.
    fn row(&self) -> u32 {
        (self.picture.width() * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
    }

    fn ask(&mut self, setting: &Setting, moment: &Moment, camera: &Camera) {
        let start = Instant::now();
        let scenery = setting.scenery(moment, camera);
        self.spent[0] += start.elapsed().as_secs_f32();
        let start = Instant::now();
        let mut commands = self.device.create_command_encoder(&Default::default());
        self.card.draw(setting, &scenery, camera, &mut commands, &self.picture.create_view(&Default::default()));
        let buffer = self.free.pop().unwrap_or_else(|| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("coming back"),
                size: u64::from(self.row() * self.picture.height()),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        });
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.row()), rows_per_image: None };
        commands.copy_texture_to_buffer(self.picture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout }, self.picture.size());
        let submission = self.queue.submit([commands.finish()]);
        let (send, ready) = channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |done| drop(send.send(done)));
        self.coming.push_back(Coming { buffer, submission, ready });
        self.spent[1] += start.elapsed().as_secs_f32();
    }

    fn next(&mut self) -> Result<Picture> {
        let Coming { buffer, submission, ready } = self.coming.pop_front().context("no picture is coming")?;
        let start = Instant::now();
        let done = self.device.poll(wgpu::PollType::Wait { submission_index: Some(submission), timeout: Some(Duration::from_secs(20)) });
        self.check()?;
        done?;
        ready.recv()??;
        self.spent[2] += start.elapsed().as_secs_f32();
        let start = Instant::now();
        let (width, height) = (self.picture.width() as usize, self.picture.height() as usize);
        let mut pixels = Vec::with_capacity(width * height);
        for row in buffer.get_mapped_range(..)?.chunks_exact(self.row() as usize) {
            pixels.extend_from_slice(bytemuck::cast_slice(&row[..width * 4]));
        }
        buffer.unmap();
        self.free.push(buffer);
        self.spent[3] += start.elapsed().as_secs_f32();
        Ok(Picture { width, height, pixels })
    }
}

#[cfg(test)]
mod tests {
    use cs2_film::render::Figure;
    use cs2_film::world::V3;

    use super::*;

    /// A square yard with a wall across it.
    fn yard() -> World {
        let (mut points, mut triangles) = (vec![], vec![]);
        let mut square = |p: [V3; 4]| {
            let n = points.len() as u32;
            points.extend(p);
            triangles.extend([[n, n + 1, n + 2], [n, n + 2, n + 3]]);
        };
        square([[-600.0, -600.0, 0.0], [600.0, -600.0, 0.0], [600.0, 600.0, 0.0], [-600.0, 600.0, 0.0]]);
        square([[300.0, 200.0, 0.0], [300.0, -200.0, 0.0], [300.0, -200.0, 150.0], [300.0, 200.0, 150.0]]);
        World::new(points, triangles)
    }

    fn mean(picture: &Picture, rows: std::ops::Range<usize>) -> [f32; 3] {
        let part = &picture.pixels[rows.start * picture.width..rows.end * picture.width];
        [0, 1, 2].map(|c| part.iter().map(|p| f32::from(p[c])).sum::<f32>() / part.len() as f32)
    }

    #[test]
    fn a_card_draws_what_the_processor_does() {
        let cache = std::env::temp_dir().join(format!("prem-track-film-{}", std::process::id()));
        let (world, size) = (yard(), [320, 180]);
        let camera = Camera { eye: [-200.0, 30.0, 90.0], target: [100.0, 0.0, 40.0], roll: 0.0, fov: 60.0 };
        let moment = Moment { figures: vec![Figure { hero: true, ..Figure::default() }], ..Moment::default() };
        let Ok(mut card) = new(&world, "de_test", size, &cache, true) else {
            eprintln!("no card here, not even an imitated one: nothing to compare");
            return;
        };
        // Twice at once: they come back in order, and the same.
        card.ask(moment.clone(), &camera).unwrap();
        card.ask(moment.clone(), &camera).unwrap();
        let (one, two) = (card.next().unwrap(), card.next().unwrap());
        assert!(one.pixels == two.pixels);
        assert!(card.next().is_err());

        let mut slow = Picture::new(size[0], size[1]);
        Renderer::new(&world, "de_test", &cache).draw(&moment, &camera, &mut slow);
        for rows in [0..60, 60..120, 120..180] {
            let (a, b) = (mean(&one, rows.clone()), mean(&slow, rows.clone()));
            assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 16.0), "{rows:?}: {a:?} {b:?}");
        }
        std::fs::remove_dir_all(cache).unwrap();
    }
}
