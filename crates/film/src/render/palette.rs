//! The colours of each map: its light, sky, air and what its walls are made
//! of. A map without its own gets the sandstone afternoon.

use crate::world::{V3, unit};

/// A colour as written in a drawing program, turned into light.
pub fn ink(hex: u32) -> V3 {
    [16, 8, 0].map(|s| ((hex >> s & 255) as f32 / 255.0).powf(2.2))
}

/// How a surface is made. The numbers are the rows of
/// [`super::texture::Textures`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Stuff {
    Plaster,
    Paving,
    Tiles,
    Planks,
    Concrete,
    Blocks,
    Earth,
    Metal,
}

/// A material: its stuff and colour, and the colour of what is worn away or
/// lies between the stones.
#[derive(Debug, Clone, Copy)]
pub struct Coat {
    pub stuff: Stuff,
    pub colour: V3,
    pub worn: V3,
}

fn coat(stuff: Stuff, colour: u32, worn: u32) -> Coat {
    Coat { stuff, colour: ink(colour), worn: ink(worn) }
}

pub struct Palette {
    /// Towards the sun, 1 long.
    pub sun_way: V3,
    pub sun: V3,
    /// The sky's light overhead, at the horizon away from the sun, and near it.
    pub zenith: V3,
    pub horizon: V3,
    pub glow: V3,
    /// Light that reaches rooms the sky does not.
    pub indoors: V3,
    /// The air: its colour far away, how far one sees, and how high it lies.
    pub haze: V3,
    pub sight: f32,
    pub walls: [Coat; 4],
    /// The foot of outdoor walls.
    pub skirting: Coat,
    pub floor: Coat,
    /// Rough slopes, and floors larger than `plain` square units.
    pub wild: Coat,
    pub plain: f32,
    pub flat_roof: Coat,
    pub roof: Coat,
    pub ceiling: Coat,
    pub props: [Coat; 4],
    /// Pipes, rails and lamp posts.
    pub thin: Coat,
    pub exposure: f32,
    /// Added to the shadows and multiplied with the lights at the very end.
    pub lift: V3,
    pub gain: V3,
}

/// From a compass direction and a height above the horizon, in degrees.
fn towards(yaw: f32, height: f32) -> V3 {
    let (y, h) = (yaw.to_radians(), height.to_radians());
    unit([y.cos() * h.cos(), y.sin() * h.cos(), h.sin()])
}

fn times(c: V3, k: f32) -> V3 {
    c.map(|v| v * k)
}

pub fn of(map: &str) -> Palette {
    use Stuff::*;
    let sandstone = Palette {
        sun_way: towards(215.0, 38.0),
        sun: times(ink(0xffe0b4), 5.0),
        zenith: times(ink(0x5299dc), 1.35),
        horizon: times(ink(0xbfe0e6), 1.25),
        glow: times(ink(0xffd9a8), 1.7),
        indoors: times(ink(0xe8c8a8), 0.30),
        haze: times(ink(0xc9d9d8), 1.0),
        sight: 9000.0,
        walls: [
            coat(Plaster, 0xe9cfa4, 0xb98a5c),
            coat(Plaster, 0xdcae7c, 0xa8744a),
            coat(Plaster, 0xf0e2c8, 0xc3a27a),
            coat(Blocks, 0xd8b483, 0xa98458),
        ],
        skirting: coat(Blocks, 0xb98f66, 0x8f6a48),
        floor: coat(Paving, 0xcfb594, 0x99805f),
        wild: coat(Earth, 0xcdaa7c, 0xb08a5e),
        plain: f32::MAX,
        flat_roof: coat(Plaster, 0xe6cfa6, 0xb8935f),
        roof: coat(Tiles, 0xc8703f, 0x8c4526),
        ceiling: coat(Planks, 0x9a6d47, 0x5b3d28),
        props: [
            coat(Planks, 0xb87a44, 0x6e4526),
            coat(Planks, 0xc99a5e, 0x7d5733),
            coat(Metal, 0x2f8f8c, 0x1f5f60),
            coat(Metal, 0xc4573a, 0x833422),
        ],
        thin: coat(Metal, 0x5a5d60, 0x7a5a42),
        exposure: 0.92,
        lift: [0.010, 0.012, 0.024],
        gain: [1.03, 1.0, 0.96],
    };
    match map.trim_end_matches("_night") {
        "de_mirage" => Palette {
            walls: [
                coat(Plaster, 0xf0d3a6, 0xc08c5c),
                coat(Plaster, 0xdca683, 0xa5694c),
                coat(Plaster, 0xf6e6cc, 0xcaa67c),
                coat(Blocks, 0xdcb788, 0xad8559),
            ],
            props: [
                coat(Planks, 0xb87a44, 0x6e4526),
                coat(Planks, 0xc99a5e, 0x7d5733),
                coat(Metal, 0x2a9a98, 0x1b6163),
                coat(Planks, 0x3f7f92, 0x28505e),
            ],
            ..sandstone
        },
        "de_dust2" => Palette {
            sun_way: towards(300.0, 42.0),
            sun: times(ink(0xffdfa6), 5.6),
            zenith: times(ink(0x3f95d6), 1.15),
            walls: [
                coat(Blocks, 0xe0b578, 0xae8048),
                coat(Plaster, 0xeac794, 0xb98d58),
                coat(Blocks, 0xd6a565, 0xa2743f),
                coat(Plaster, 0xd99a62, 0xa06a3c),
            ],
            floor: coat(Paving, 0xdcb986, 0xab8452),
            wild: coat(Earth, 0xd9b27c, 0xbd925a),
            props: [
                coat(Planks, 0xa9713f, 0x664025),
                coat(Metal, 0x4b8f6d, 0x2f5f49),
                coat(Planks, 0xc6935a, 0x7a5430),
                coat(Metal, 0x3c7fb0, 0x264f70),
            ],
            ..sandstone
        },
        "de_inferno" => Palette {
            sun_way: towards(150.0, 34.0),
            sun: times(ink(0xffcf94), 5.4),
            zenith: times(ink(0x5a9ad2), 1.1),
            horizon: times(ink(0xd3e0dc), 1.2),
            glow: times(ink(0xffcf9a), 1.8),
            haze: times(ink(0xd6d3c6), 0.95),
            walls: [
                coat(Plaster, 0xf2d6a0, 0xb98a5a),
                coat(Plaster, 0xe8a872, 0xa9683f),
                coat(Plaster, 0xf3e4cb, 0xc2a07c),
                coat(Plaster, 0xd98d6a, 0x9a5638),
            ],
            skirting: coat(Blocks, 0xa79683, 0x75685a),
            floor: coat(Paving, 0xb3a595, 0x776a5e),
            wild: coat(Earth, 0x9fa36a, 0x7f8250),
            flat_roof: coat(Tiles, 0xbd7252, 0x854935),
            roof: coat(Tiles, 0xbd6a48, 0x83452f),
            ceiling: coat(Planks, 0x8a6244, 0x523927),
            props: [
                coat(Planks, 0xa87044, 0x613d25),
                coat(Planks, 0xc79a63, 0x795632),
                coat(Metal, 0x4f8a5a, 0x335b3c),
                coat(Planks, 0x7f9a4e, 0x546833),
            ],
            ..sandstone
        },
        "de_nuke" => Palette {
            sun_way: towards(230.0, 40.0),
            sun: times(ink(0xffe6c4), 5.0),
            zenith: times(ink(0x4c8fd0), 1.1),
            horizon: times(ink(0xc4dcea), 1.25),
            glow: times(ink(0xfff0d8), 1.6),
            indoors: times(ink(0xdfe8ea), 0.42),
            haze: times(ink(0xbfd3df), 1.0),
            walls: [
                coat(Concrete, 0xbfc2bd, 0x868b88),
                coat(Metal, 0x6f9fb4, 0x47707f),
                coat(Concrete, 0xd2cdbf, 0x98948a),
                coat(Metal, 0xcf9440, 0x8f6326),
            ],
            skirting: coat(Concrete, 0xa7aca9, 0x767d7c),
            floor: coat(Concrete, 0x8d918e, 0x626866),
            wild: coat(Earth, 0x7f9152, 0x647340),
            plain: 5e6,
            flat_roof: coat(Concrete, 0xb3b4ab, 0x85888a),
            roof: coat(Metal, 0xc7523c, 0x893425),
            ceiling: coat(Concrete, 0xbfc4c0, 0x8a918e),
            props: [
                coat(Metal, 0xd0573a, 0x8a3522),
                coat(Metal, 0x3f86b4, 0x285a7c),
                coat(Metal, 0xe0b23c, 0x967321),
                coat(Planks, 0xb98a56, 0x72522f),
            ],
            lift: [0.008, 0.013, 0.022],
            gain: [1.01, 1.0, 0.99],
            ..sandstone
        },
        "de_ancient" | "de_cbble" => Palette {
            sun_way: towards(130.0, 44.0),
            sun: times(ink(0xffe7b4), 4.8),
            zenith: times(ink(0x5fa3b8), 1.1),
            horizon: times(ink(0xcfe3d2), 1.2),
            haze: times(ink(0xb5cfbd), 0.95),
            sight: 6000.0,
            walls: [
                coat(Blocks, 0xb9b79a, 0x6f7a55),
                coat(Blocks, 0xa3a987, 0x64724a),
                coat(Blocks, 0xc9c0a0, 0x857f5c),
                coat(Plaster, 0xc98a62, 0x7f7a50),
            ],
            skirting: coat(Blocks, 0x7e8a62, 0x55633e),
            floor: coat(Paving, 0xa9a184, 0x66704a),
            wild: coat(Earth, 0x7f9450, 0x647539),
            flat_roof: coat(Blocks, 0xb0b08c, 0x6c7850),
            roof: coat(Tiles, 0xa9764c, 0x6e4a2d),
            ..sandstone
        },
        "de_anubis" => Palette {
            sun_way: towards(240.0, 40.0),
            zenith: times(ink(0x3fa0c8), 1.15),
            walls: [
                coat(Blocks, 0xe8cf9f, 0xb4905f),
                coat(Plaster, 0xefd9b4, 0xc09b6c),
                coat(Blocks, 0xd9b17c, 0xa67d4c),
                coat(Plaster, 0x6fb0a6, 0x477d76),
            ],
            floor: coat(Paving, 0xd9bf94, 0xa1825a),
            ..sandstone
        },
        "de_overpass" | "de_train" | "de_vertigo" | "cs_office" | "de_cache" => Palette {
            sun_way: towards(205.0, 36.0),
            sun: times(ink(0xffdcae), 5.0),
            zenith: times(ink(0x5b97cc), 1.1),
            horizon: times(ink(0xcddde2), 1.2),
            indoors: times(ink(0xe2ddd4), 0.36),
            haze: times(ink(0xc6d3d8), 1.0),
            walls: [
                coat(Concrete, 0xd9d3c6, 0x9d978c),
                coat(Blocks, 0xc9785a, 0x8a4c38),
                coat(Plaster, 0xe9dcc2, 0xb09c7e),
                coat(Concrete, 0xb9c4c4, 0x7f8c8f),
            ],
            skirting: coat(Concrete, 0x9ea19c, 0x6f7470),
            floor: coat(Paving, 0xb5b0a5, 0x7c786f),
            wild: coat(Earth, 0xa3a45c, 0x828446),
            flat_roof: coat(Concrete, 0xd8d3c8, 0xa19c92),
            roof: coat(Metal, 0xb65a40, 0x78382a),
            ceiling: coat(Concrete, 0xb8b6ae, 0x85837c),
            props: [
                coat(Metal, 0xcf6a3c, 0x8a4324),
                coat(Metal, 0x3f7fa6, 0x285470),
                coat(Planks, 0xb98a56, 0x72522f),
                coat(Metal, 0x5c9468, 0x3b6245),
            ],
            ..sandstone
        },
        _ => sandstone,
    }
}

impl Palette {
    /// The sky's light from a direction 1 long, without clouds or the sun's disc.
    pub fn sky(&self, way: V3) -> V3 {
        let up = way[2].max(0.0);
        let sun = crate::world::dot(way, self.sun_way).max(0.0);
        let high = 1.0 - (1.0 - up).powi(3);
        let near = sun.powi(6) * (1.0 - 0.6 * high);
        [0, 1, 2].map(|i| {
            let base = self.horizon[i] + (self.zenith[i] - self.horizon[i]) * high;
            base + (self.glow[i] - base) * near
        })
    }
}
