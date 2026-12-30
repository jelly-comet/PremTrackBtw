// What every pass knows: the frame, and the map's pictures.

struct Lamp {
    // Its reach is the fourth number.
    at: vec4f,
    colour: vec4f,
}

struct Puff {
    // Half its size along the ground is the fourth number, and up that of the colour.
    at: vec4f,
    colour: vec4f,
    // How thick, whether it burns, its clock and its seed.
    more: vec4f,
}

struct Person {
    // The light from ahead and behind along each axis.
    around: array<vec4f, 6>,
    balls: array<vec4f, 4>,
    // The middle in the sun's directions, and how much it was just hurt.
    middle: vec4f,
    // Whether it is the film's player.
    more: vec4f,
    paints: array<vec4f, 15>,
}

struct Frame {
    // The eye, and the film's second.
    eye: vec4f,
    // The way through the picture's top left corner, and from pixel to pixel;
    // the fourth numbers are how many pixels the background spreads out of
    // focus, a pixel's size at distance 1, and 1 over how far is in focus.
    corner: vec4f,
    across: vec4f,
    down: vec4f,
    // Straight ahead, and how near a thing may be.
    ahead: vec4f,
    // Width and height, and 1 over them.
    size: vec4f,
    // Towards the sun, and the dots of its map per unit.
    sun_way: vec4f,
    // The sun's right and up, and where its map starts along them.
    sun_right: vec4f,
    sun_up: vec4f,
    // The sun's light, and the exposure.
    sun: vec4f,
    zenith: vec4f,
    horizon: vec4f,
    glow: vec4f,
    // The air, and how far one sees.
    haze: vec4f,
    lift: vec4f,
    gain: vec4f,
    // The player's colour, and the bomb's light.
    accent: vec4f,
    // What is at the foot of walls: colour and stuff, and the worn colour.
    skirting: vec4f,
    skirting_worn: vec4f,
    // How many people, lamps, clouds and puffs there are.
    counts: vec4u,
    around: array<vec4f, 6>,
    lamps: array<Lamp, 24>,
    clouds: array<vec4f, 12>,
    puffs: array<Puff, 24>,
    people: array<Person, 12>,
}

const PI = 3.14159265;
// Game units that one surface picture covers.
const SPAN = 128.0;
const CLOUDY = 8;

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var charts: texture_2d<f32>;
@group(0) @binding(2) var baked: texture_2d<u32>;
@group(0) @binding(3) var sun_map: texture_2d<f32>;
@group(0) @binding(4) var sun_blocks: texture_2d<f32>;
@group(0) @binding(5) var surfaces: texture_2d_array<f32>;
@group(0) @binding(6) var wrapping: sampler;
@group(0) @binding(7) var haze_noise: texture_3d<f32>;
@group(0) @binding(8) var people_map: texture_2d<f32>;
@group(0) @binding(9) var plain: sampler;

// Places spread evenly over a disc.
const DISC = array<vec2f, 16>(
    vec2f(0.158, 0.080), vec2f(-0.202, 0.185), vec2f(0.031, -0.352), vec2f(0.254, 0.382),
    vec2f(-0.467, -0.083), vec2f(0.443, -0.282), vec2f(-0.150, 0.550), vec2f(-0.282, -0.543),
    vec2f(0.605, 0.223), vec2f(-0.626, 0.293), vec2f(0.281, -0.667), vec2f(0.245, 0.767),
    vec2f(-0.680, -0.397), vec2f(0.859, -0.177), vec2f(-0.455, 0.757), vec2f(0.690, 0.650),
);

fn sky_light(way: vec3f) -> vec3f {
    let up = max(way.z, 0.0);
    let toward = max(dot(way, frame.sun_way.xyz), 0.0);
    let high = 1.0 - pow(1.0 - up, 3.0);
    let near = pow(toward, 6.0) * (1.0 - 0.6 * high);
    return mix(mix(frame.horizon.rgb, frame.zenith.rgb, high), frame.glow.rgb, near);
}

// Where a point is in the sun's map, in dots, and how far towards the sun.
fn sun_place(at: vec3f) -> vec3f {
    return vec3f(
        (dot(at, frame.sun_right.xyz) - frame.sun_right.w) * frame.sun_way.w,
        (dot(at, frame.sun_up.xyz) - frame.sun_up.w) * frame.sun_way.w,
        dot(at, frame.sun_way.xyz),
    );
}

// How much of four neighbouring dots lies behind `z`, evened out between them.
fn lit(map: texture_2d<f32>, dot_: vec2f, z: f32) -> f32 {
    let start = floor(dot_ - 0.5);
    let part = dot_ - 0.5 - start;
    // Left bottom, right bottom, right top, left top.
    let four = vec4f(textureGather(0, map, plain, (start + 1.0) / vec2f(textureDimensions(map))) <= vec4f(z));
    return mix(mix(four.w, four.z, part.x), mix(four.x, four.y, part.x), part.y);
}

// How much sun gets past the map's walls to a spot on a surface facing `normal`.
fn sun_past_walls(at: vec3f, normal_: vec3f) -> f32 {
    let way = frame.sun_way.xyz;
    let toward = dot(normal_, way);
    let normal = select(normal_, -normal_, toward < 0.0);
    var p = sun_place(at + normal);
    p.z += 1.0;
    let side = f32(textureDimensions(sun_map).x);
    if any(p.xy < vec2f(0.0)) || any(p.xy >= vec2f(side)) {
        return 1.0;
    }
    // The farthest and the nearest thing around here.
    let range = textureLoad(sun_blocks, vec2i(p.xy / 8.0), 0).rg;
    if range.y <= p.z {
        return 1.0;
    }
    if range.x > p.z + 90.0 {
        return 0.0;
    }
    // The wall itself comes nearer to the sun on one side of the spot.
    let lean = 1.0 / (max(abs(toward), 0.12) * frame.sun_way.w);
    let slope = -vec2f(dot(normal, frame.sun_right.xyz), dot(normal, frame.sun_up.xyz)) * lean;
    let slack = 0.35 * (abs(slope.x) + abs(slope.y));
    // How far away the walls in the way are.
    var sum = vec2f(0.0);
    var disc = DISC;
    for (var i = 0; i < 16; i += 2) {
        let step_ = disc[i] * 6.0;
        let dot_ = clamp(vec2i(p.xy + step_), vec2i(0), vec2i(i32(side) - 1));
        let far = textureLoad(sun_map, dot_, 0).r - (p.z + dot(step_, slope) + 2.0 * slack);
        if far > 0.0 {
            sum += vec2f(far, 1.0);
        }
    }
    if sum.y == 0.0 {
        return 1.0;
    }
    let wide = clamp(sum.x / sum.y * 0.020 * frame.sun_way.w, 0.8, 9.0);
    var light = 0.0;
    for (var i = 0; i < 16; i++) {
        let step_ = disc[i] * wide;
        light += lit(sun_map, p.xy + step_, p.z + dot(step_, slope) + slack);
    }
    return light / 16.0;
}

// Each person has a square of the shadow picture, this many dots wide.
const TILE = 512.0;
const TILES = 4u;
// Half as many game units as a square covers.
const HALF = 64.0;
const NOTHING = -1e6;

// How much sun gets past people to a spot; `own` is whose body it is on.
fn sun_past_people(at: vec3f, own: u32) -> f32 {
    let place = vec3f(dot(at, frame.sun_right.xyz), dot(at, frame.sun_up.xyz), dot(at, frame.sun_way.xyz));
    var light = 1.0;
    let k = TILE / (2.0 * HALF);
    var disc = DISC;
    for (var i = 0u; i < frame.counts.x; i++) {
        let p = place - frame.people[i].middle.xyz;
        if any(abs(p.xy) >= vec2f(HALF - 1.0)) || p.z > 40.0 || p.z < -500.0 {
            continue;
        }
        let corner = vec2f(f32(i % TILES), f32(i / TILES)) * TILE;
        let middle = (p.xy + HALF) * k;
        let z = p.z + select(1.0, 1.4, own == i);
        let edge = vec2f(1.5);
        var sum = vec2f(0.0);
        for (var j = 0; j < 16; j += 2) {
            let dot_ = clamp(middle + disc[j] * clamp(-p.z * 0.14, 3.0, 14.0), edge, vec2f(TILE) - edge);
            let near = textureLoad(people_map, vec2i(corner + dot_), 0).r;
            if near > z {
                sum += vec2f(near - z, 1.0);
            }
        }
        if sum.y == 0.0 {
            continue;
        }
        let wide = clamp((0.25 + sum.x / sum.y * 0.020) * k, 1.2, 18.0);
        var here = 0.0;
        for (var j = 0; j < 16; j++) {
            here += lit(people_map, corner + clamp(middle + disc[j] * wide, edge, vec2f(TILE) - edge), z);
        }
        light *= here / 16.0;
    }
    return light;
}

// Smooth noise in space, from 0 to 1.
fn noise(p: vec3f) -> f32 {
    let low = floor(p);
    let t = p - low;
    return textureSampleLevel(haze_noise, wrapping, (low + t * t * (3.0 - 2.0 * t) + 0.5) / 32.0, 0.0).r;
}

// A number from 0 to 1 that differs evenly from pixel to pixel.
fn grain(pixel: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2f(0.06711056, 0.00583715))));
}

// Light is kept squeezed below 1 until all of a pixel's parts are together, so
// that an edge against something bright stays even; and beside it 1 over how
// far ahead it comes from.
fn keep(light: vec3f, near: f32) -> vec4f {
    let c = max(light, vec3f(0.0));
    return vec4f(c / (1.0 + max(c.r, max(c.g, c.b))), near);
}

fn unkeep(kept: vec3f) -> vec3f {
    return kept / max(1.0 - max(kept.r, max(kept.g, kept.b)), 0.002);
}
