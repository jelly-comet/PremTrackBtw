// What has no surface: smoke, flames, sunbeams, streaks and glows; and the
// last steps from light to a picture.

@group(1) @binding(0) var first: texture_2d<f32>;
@group(1) @binding(1) var second: texture_2d<f32>;
@group(1) @binding(2) var third: texture_2d<f32>;
@group(1) @binding(3) var smooth_: sampler;

struct Sheet {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn sheet(@builtin(vertex_index) i: u32) -> Sheet {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Sheet(vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), uv);
}

fn way_through(pixel: vec2f) -> vec3f {
    return frame.corner.xyz + frame.across.xyz * pixel.x + frame.down.xyz * pixel.y;
}

// How thick a puff is at a point, from 0 to 1.
fn density(p: Puff, at: vec3f) -> f32 {
    let d = at - p.at.xyz;
    let q = d / vec3f(p.at.ww, p.colour.w);
    let r = length(q);
    if q.z < -0.35 || r > 1.35 {
        return 0.0;
    }
    let clock = p.more.z;
    let seed = p.more.w;
    if p.more.y > 0.5 {
        let s = vec3f(d.x * 0.052 + seed, d.y * 0.052, d.z * 0.026 - clock * 2.1);
        let n = 0.55 * noise(s) + 0.30 * noise(s * 2.7) + 0.15 * noise(s * 6.1);
        // Tongues: high where the noise is high, and bare ground between them.
        let tongue = noise(vec3f(d.x * 0.047 + seed, d.y * 0.047 + 7.0, clock * 0.9));
        let tall = (0.10 + 2.0 * tongue * tongue * tongue) * sqrt(max(1.15 - length(q.xy), 0.0));
        let bare = smoothstep(0.22, 0.42, tongue);
        return clamp((n - 0.40 - 0.46 * pow(max(q.z, 0.0) / max(tall, 0.05), 0.8)) * 7.0, 0.0, 1.0) * bare;
    }
    let s = vec3f(d.x * 0.026 + seed, d.y * 0.026 + 0.13 * clock, d.z * 0.030 - 0.10 * clock);
    var n = noise(s) - 0.5;
    // The fine noise only matters near the edge.
    if abs(r - 0.85 + 0.6 * n) < 0.42 {
        n += 0.50 * (noise(s * 2.3) - 0.5) + 0.27 * (noise(s * 5.1) - 0.5) + 0.15 * (noise(s * 11.3) - 0.5);
    }
    return clamp((0.98 - r + 0.62 * n) * 4.5, 0.0, 1.0);
}

// Where a way enters and leaves the egg around a puff; no way when equal.
fn span(p: Puff, way: vec3f) -> vec2f {
    let over = 1.0 / vec3f(p.at.ww, p.colour.w);
    let o = (frame.eye.xyz - p.at.xyz) * over;
    let d = way * over;
    let a = dot(d, d);
    let b = dot(o, d);
    let root = b * b - a * (dot(o, o) - 1.35 * 1.35);
    if root <= 0.0 {
        return vec2f(0.0);
    }
    return max((vec2f(-b) + vec2f(-1.0, 1.0) * sqrt(root)) / a, vec2f(0.0));
}

const STEPS = 22.0;
// How near something must be to darken a corner, in game units.
const REACH = 34.0;
// How far off a place may be, as a share of its distance: the picture keeps 1
// over the distance in 16 bits. Without room for that, flat walls get stripes.
const ROUNDED = 1.0 / 2048.0;
// So many pixels apart are the places that tell which way a surface faces.
const ASIDE = 8;

// How much light the air throws back along a way: only where the sun gets
// past the walls, so that beams stand in windows and doors.
fn beams(way: vec3f, stretch: f32, most: f32, shift: f32) -> vec3f {
    let end = min(most, 1500.0 / stretch);
    let side = f32(textureDimensions(sun_map).x) - 1.0;
    var light = 0.0;
    for (var i = 0; i < 16; i++) {
        let t = end * (f32(i) + shift) / 16.0;
        let p = sun_place(frame.eye.xyz + way * t);
        let near = textureLoad(sun_map, vec2i(clamp(p.xy, vec2f(0.0), vec2f(side))), 0).r;
        light += select(0.0, 1.0, near <= p.z + 2.0);
    }
    let toward = max(dot(way, frame.sun_way.xyz) / stretch, 0.0);
    return frame.glow.rgb * light / 16.0 * (1.0 - exp(-end * stretch / 2600.0)) * (0.045 + 0.30 * pow(toward, 4.0));
}

// The light of smoke and sunbeams along a way, and how much passes through.
@fragment
fn haze(in: Sheet) -> @location(0) vec4f {
    let pixel = floor(in.clip.xy);
    let place = vec2i(pixel) * 2;
    // Of the four pixels behind this one, the farthest: near things have
    // their edge drawn sharply over it later.
    let near = textureLoad(first, place, 0).a;
    let way = way_through(vec2f(place) + 1.0);
    let stretch = length(way);
    let most = select(1e5, 1.0 / max(near, 1e-6), near > 0.0);
    let shift = grain(pixel);
    var sum = vec3f(0.0);
    var through = 1.0;

    // The puffs from near to far.
    var before = -1.0;
    for (var n = 0u; n < frame.counts.w; n++) {
        var next = 1e9;
        var which = 99u;
        var edge = vec2f(0.0);
        for (var i = 0u; i < frame.counts.w; i++) {
            let s = span(frame.puffs[i], way);
            // Puffs that start at the same place take turns by a hair.
            let start = max(s.x, 2.0) + f32(i) * 0.001;
            if s.y > s.x && start > before && start < next {
                next = start;
                which = i;
                edge = s;
            }
        }
        if which == 99u || through < 0.02 {
            break;
        }
        before = next;
        let puff = frame.puffs[which];
        let burns = puff.more.y > 0.5;
        let begin = max(edge.x, 2.0);
        let end = min(edge.y, most);
        if end <= begin {
            continue;
        }
        let step_ = max((end - begin) / STEPS, select(4.0, 2.0, burns));
        for (var t = begin + step_ * shift; t < end && through > 0.02; t += step_) {
            let at = frame.eye.xyz + way * t;
            let thick = density(puff, at) * puff.more.x;
            if thick < 0.004 {
                continue;
            }
            let far = step_ * stretch;
            let up = (at.z - puff.at.z) / puff.colour.w;
            if burns {
                // Hot and pale at the heart, red at the tips; what is in front
                // hides what burns behind.
                let heat = thick * (1.0 - 0.6 * clamp(up, 0.0, 1.0));
                let k = 1.0 - exp(-thick * far * 0.085);
                sum += mix(vec3f(1.5, 0.12, 0.01), vec3f(4.4, 1.35, 0.16), heat * heat) * k * through;
                through *= 1.0 - k * 0.9;
                continue;
            }
            let k = 1.0 - exp(-thick * far * 0.075);
            // The sun comes through a little less from deeper in.
            let toward = density(puff, at + frame.sun_way.xyz * puff.at.w * 0.22);
            let deep = density(puff, at + frame.sun_way.xyz * puff.at.w * 0.55);
            let sun = exp(-(toward * 1.5 + deep * 1.7));
            let sky = 0.30 + 0.45 * clamp(up * 0.5 + 0.5, 0.0, 1.0);
            var light = frame.sun.rgb * 0.23 * sun + (frame.zenith.rgb * 0.6 + frame.horizon.rgb * 0.4) * sky * 0.75;
            for (var i = 0u; i < frame.counts.y; i++) {
                let lamp = frame.lamps[i];
                let near_ = max(1.0 - distance(lamp.at.xyz, at) / lamp.at.w, 0.0);
                light += lamp.colour.rgb * 0.35 * near_ * near_;
            }
            sum += puff.colour.rgb * light * k * through;
            through *= 1.0 - k;
        }
    }
    return vec4f(sum + beams(way, stretch, most, shift) * mix(through, 1.0, 0.3), through);
}

fn alike(a: f32, b: f32) -> f32 {
    let off = abs(a - b) / max(max(a, b), 1e-5);
    return 1.0 / (0.02 + off * off * 40.0);
}

// Where the solid thing in a pixel is, from the eye.
fn solid_at(pixel: vec2i) -> vec3f {
    let last = vec2i(frame.size.xy) - 1;
    let p = clamp(pixel, vec2i(0), last);
    return way_through(vec2f(p) + 0.5) / max(textureLoad(first, p, 0).a, 1e-5);
}

// How open the corner between things is around a place, from 0 to 1.
@fragment
fn openness(in: Sheet) -> @location(0) vec4f {
    let pixel = vec2i(in.clip.xy) * 2;
    let near = textureLoad(first, pixel, 0).a;
    if near < 1.0 / 3000.0 {
        return vec4f(1.0);
    }
    let at = solid_at(pixel);
    // Of the neighbours on both sides, the ones on the same surface.
    let right = solid_at(pixel + vec2i(ASIDE, 0)) - at;
    let left = at - solid_at(pixel - vec2i(ASIDE, 0));
    let below = solid_at(pixel + vec2i(0, ASIDE)) - at;
    let above = at - solid_at(pixel - vec2i(0, ASIDE));
    let across = select(left, right, dot(right, right) < dot(left, left));
    let down = select(above, below, dot(below, below) < dot(above, above));
    var normal = normalize(cross(down, across));
    if dot(normal, at) > 0.0 {
        normal = -normal;
    }
    let slack = abs(dot(normal, at)) * ROUNDED;
    let reach = REACH * near / frame.across.w;
    let turn = grain(in.clip.xy) * PI / 3.0;
    let shift = fract(grain(in.clip.xy + 17.0) + 0.5);
    var hidden = 0.0;
    for (var i = 0; i < 6; i++) {
        let angle = turn + f32(i) * PI / 3.0;
        let way = vec2f(cos(angle), sin(angle)) * min(reach, 160.0);
        var most = 0.0;
        for (var j = 0; j < 4; j++) {
            let part = (f32(j) + shift + 0.15) / 4.0;
            let to = solid_at(pixel + vec2i(way * part * part + sign(way) * 1.5)) - at;
            let far = length(to);
            most = max(most, ((dot(to, normal) - slack) / max(far, 0.01) - 0.10) * clamp(1.0 - far / REACH, 0.0, 1.0));
        }
        hidden += most;
    }
    return vec4f(clamp(1.0 - hidden / 6.0 * 1.7, 0.0, 1.0));
}

// Evens out the grain between neighbours that see equally far.
@fragment
fn even_out(in: Sheet) -> @location(0) vec4f {
    let pixel = vec2i(in.clip.xy);
    let last = vec2i(textureDimensions(second)) - 1;
    let near = textureLoad(first, pixel * 2, 0).a;
    var sum = vec4f(0.0);
    var all_ = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let p = clamp(pixel + vec2i(x, y), vec2i(0), last);
            let k = exp(-f32(x * x + y * y) * 0.35) * alike(near, textureLoad(first, p * 2, 0).a);
            sum += textureLoad(second, p, 0) * k;
            all_ += k;
        }
    }
    return sum / all_;
}

// The solid world, dark in its corners, with smoke before it.
@fragment
fn together(in: Sheet) -> @location(0) vec4f {
    let pixel = vec2i(in.clip.xy);
    let kept = textureLoad(first, pixel, 0);
    let place = (in.clip.xy - 1.0) / 2.0;
    let low = vec2i(floor(place));
    let part = place - floor(place);
    let last = vec2i(textureDimensions(second)) - 1;
    var sum = vec4f(0.0);
    var open = 0.0;
    var all_ = 0.0;
    for (var i = 0; i < 4; i++) {
        let step_ = vec2i(i & 1, i >> 1u);
        let p = clamp(low + step_, vec2i(0), last);
        let share = mix(1.0 - part, part, vec2f(step_));
        let k = (share.x * share.y + 0.02) * alike(kept.a, textureLoad(first, p * 2, 0).a);
        sum += textureLoad(second, p, 0) * k;
        open += textureLoad(third, p, 0).r * k;
        all_ += k;
    }
    sum /= all_;
    var light = unkeep(kept.rgb);
    // Lamps and the sun reach into corners that the sky does not.
    let bright = dot(light, vec3f(0.3, 0.55, 0.15));
    light *= mix(1.0, open / all_, 0.9 / (1.0 + 0.8 * bright));
    return vec4f(light * sum.a + sum.rgb, kept.a);
}

// What is behind the film's player is a little out of focus when they are
// close to the camera.
@fragment
fn focus(in: Sheet) -> @location(0) vec4f {
    let pixel = vec2i(in.clip.xy);
    let here = textureLoad(first, pixel, 0);
    let sharp = frame.down.w;
    let wide = blur(here.a, sharp);
    if wide < 0.4 {
        return here;
    }
    var sum = here.rgb;
    var all_ = 1.0;
    let turn = grain(in.clip.xy) * 2.0 * PI;
    let spin = mat2x2f(cos(turn), sin(turn), -sin(turn), cos(turn));
    var disc = DISC;
    for (var i = 0; i < 16; i++) {
        let c = textureSampleLevel(first, smooth_, in.uv + spin * disc[i] * wide * frame.size.zw, 0.0);
        // Sharp things in front keep their light to themselves.
        let k = clamp(blur(c.a, sharp) * 2.0, 0.0, 1.0);
        let bright = 1.0 / (1.0 + max(c.r, max(c.g, c.b)) * 0.2);
        sum += c.rgb * k * bright;
        all_ += k * bright;
    }
    return vec4f(sum / all_, here.a);
}

// How many pixels wide the light of a point spreads.
fn blur(near: f32, sharp: f32) -> f32 {
    return clamp(1.0 - near / max(sharp, 1e-6) * 1.35, 0.0, 1.0) * frame.corner.w;
}

struct Spark {
    @builtin(position) clip: vec4f,
    @location(0) pixel: vec2f,
    // A glow's middle and radius in pixels, how far it is and its size; or a
    // streak's ends in pixels and 1 over how far each is.
    @location(1) @interpolate(flat) ends: vec4f,
    @location(2) @interpolate(flat) near: vec2f,
    @location(3) @interpolate(flat) size: f32,
    // The fourth of `one` is a glow's sharpness, 0 for a streak.
    @location(4) @interpolate(flat) one: vec4f,
    @location(5) @interpolate(flat) two: vec4f,
}

@vertex
fn spark_corner(@builtin(vertex_index) i: u32, @location(0) ends: vec4f, @location(1) more: vec4f, @location(2) one: vec4f, @location(3) two: vec4f) -> Spark {
    let corner = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
    var pixel = ends.xy + corner * ends.z;
    if one.w == 0.0 {
        let along = (ends.zw - ends.xy) / max(distance(ends.xy, ends.zw), 1e-3);
        let wide = more.w;
        pixel = select(ends.xy, ends.zw, corner.x > 0.0) + (along * corner.x + vec2f(-along.y, along.x) * corner.y) * wide;
    }
    let clip = pixel * frame.size.zw * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
    return Spark(vec4f(clip, 0.0, 1.0), pixel, ends, more.xy, more.z, one, two);
}

@fragment
fn spark(in: Spark) -> @location(0) vec4f {
    let near = textureLoad(first, vec2i(in.clip.xy), 0).a;
    if in.one.w > 0.0 {
        let d = (in.pixel - in.ends.xy) / in.ends.z;
        let d2 = dot(d, d);
        // Fades out where it meets a wall instead of being cut.
        let room = select(1.0, clamp((1.0 / max(near, 1e-6) - in.near.x) / (in.size * 0.6) + 0.6, 0.0, 1.0), near > 0.0);
        return vec4f(in.one.rgb * pow(max(1.0 - d2, 0.0), in.one.w) * room, 0.0);
    }
    let along = in.ends.zw - in.ends.xy;
    let t = clamp(dot(in.pixel - in.ends.xy, along) / max(dot(along, along), 1e-3), 0.0, 1.0);
    let here = mix(in.near.x, in.near.y, t);
    // Dimmed over a little distance where it goes behind something.
    let room = 1.0 - smoothstep(1.0, 1.01, near / here);
    let half_ = in.size * here / frame.across.w;
    let d = distance(in.pixel, in.ends.xy + along * t) / clamp(half_, 0.9, 4.0);
    let k = max(1.0 - d * d * 0.25, 0.0);
    // How far along the streak this is, in space rather than in the picture.
    let s = t * in.near.y / here;
    return vec4f(mix(in.one.rgb, in.two.rgb, s) * k * k * k * clamp(half_ / 0.9, 0.35, 1.0) * room, 0.0);
}

// What is very bright spills over what is around it. First what spills, at
// half the size, then ever smaller pictures, then up again.
@fragment
fn spill(in: Sheet) -> @location(0) vec4f {
    let step_ = frame.size.zw;
    var sum = vec3f(0.0);
    for (var i = 0; i < 4; i++) {
        let c = textureSampleLevel(first, smooth_, in.uv + (vec2f(vec2i(i & 1, i >> 1u)) * 2.0 - 1.0) * step_, 0.0).rgb;
        let most = max(c.r, max(c.g, c.b));
        sum += c * max((most - 1.1) / max(most + 0.6, 0.1), 0.0) * 0.25 * (8.0 / max(most, 8.0));
    }
    return vec4f(sum, 1.0);
}

@fragment
fn smaller(in: Sheet) -> @location(0) vec4f {
    let step_ = 1.0 / vec2f(textureDimensions(first));
    var sum = textureSampleLevel(first, smooth_, in.uv, 0.0).rgb * 0.25;
    for (var i = 0; i < 4; i++) {
        let corner = vec2f(vec2i(i & 1, i >> 1u)) * 2.0 - 1.0;
        sum += textureSampleLevel(first, smooth_, in.uv + corner * step_, 0.0).rgb * 0.125;
        sum += textureSampleLevel(first, smooth_, in.uv + corner * step_ * 1.9, 0.0).rgb * 0.0625;
    }
    return vec4f(sum, 1.0);
}

// Adds the next smaller picture, softly; `second` is this size's own.
@fragment
fn larger(in: Sheet) -> @location(0) vec4f {
    let step_ = 1.0 / vec2f(textureDimensions(first));
    var sum = vec3f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let k = f32((2 - abs(x)) * (2 - abs(y))) / 16.0;
            sum += textureSampleLevel(first, smooth_, in.uv + vec2f(f32(x), f32(y)) * step_, 0.0).rgb * k;
        }
    }
    return vec4f(sum * 0.72 + textureSampleLevel(second, smooth_, in.uv, 0.0).rgb * 0.28, 1.0);
}

// From light to a picture: spill, exposure, a film's soft shoulder, the map's
// grade and a darker rim. The numbers come out as they are to be shown.
@fragment
fn develop(in: Sheet) -> @location(0) vec4f {
    let pixel = vec2u(in.clip.xy);
    var c = max(textureLoad(first, vec2i(pixel), 0).rgb, vec3f(0.0));
    let off = in.uv - 0.5;
    let rim = 1.0 - min(off.x * off.x * 0.9 + off.y * off.y * 0.75, 0.5);
    c = (c + textureSampleLevel(second, smooth_, in.uv, 0.0).rgb * 0.55) * rim * frame.sun.w * 0.62;
    let film = (c * (c * 2.51 + 0.03)) / (c * (c * 2.43 + 0.59) + 0.14);
    let v = clamp(film * frame.gain.rgb, vec3f(0.0), vec3f(1.0));
    let a = sqrt(v);
    let b = sqrt(a);
    var shown = a * 0.5851224 + b * 0.78314036 - sqrt(b) * 0.36826274;
    shown += (1.0 - shown) * frame.lift.rgb;
    // A little richer than life.
    let grey = dot(shown, vec3f(0.30, 0.55, 0.15));
    shown = mix(vec3f(grey), shown, 1.10);
    // A half step to and fro keeps slow gradients free of bands.
    var h = (pixel.x * 0x9E3779B1u) ^ (pixel.y * 0x85EBCA77u);
    h = (h ^ (h >> 15u)) * 0x2C1B3C6Du;
    let to_and_fro = f32(h >> 16u) / 65536.0 - 0.5;
    return vec4f(clamp(shown, vec3f(0.0), vec3f(1.0)) * (254.4 / 255.0) + to_and_fro / 255.0, 1.0);
}
