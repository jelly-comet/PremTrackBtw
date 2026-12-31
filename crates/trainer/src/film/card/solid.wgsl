// Walls, bodies and the sky.

fn clip(from_eye: vec3f) -> vec4f {
    let k = 2.0 / (frame.across.w * frame.across.w);
    return vec4f(
        dot(from_eye, frame.across.xyz) * k * frame.size.z,
        -dot(from_eye, frame.down.xyz) * k * frame.size.w,
        // Near things count more; the far end is 0.
        frame.ahead.w,
        dot(from_eye, frame.ahead.xyz),
    );
}

struct Wall {
    @invariant @builtin(position) clip: vec4f,
    @location(0) from_eye: vec3f,
    // How far each worn side is away.
    @location(1) rims: vec3f,
    @location(2) @interpolate(flat) normal: vec3f,
    @location(3) @interpolate(flat) chart: u32,
}

@vertex
fn wall_corner(@location(0) at: vec3f, @location(1) normal: vec4f, @location(2) rims: vec3f, @location(3) chart: u32, @location(4) nearer: f32) -> Wall {
    let from_eye = at - frame.eye.xyz;
    var place = clip(from_eye);
    place.z *= nearer;
    return Wall(place, from_eye, rims, normal.xyz, chart);
}

// The air between a wall and the eye.
fn air(shine: vec3f, look: vec3f, distance: f32) -> vec3f {
    let near_sun = pow(clamp(dot(look, frame.sun_way.xyz), 0.0, 1.0), 3.0);
    let gone = 1.0 - exp(-max(distance - 250.0, 0.0) / frame.haze.w);
    return mix(shine, mix(frame.haze.rgb, frame.glow.rgb, near_sun * 0.8), gone * 0.92);
}

fn lamps_on_wall(at: vec3f, normal: vec3f) -> vec3f {
    var light = vec3f(0.0);
    for (var i = 0u; i < frame.counts.y; i++) {
        let lamp = frame.lamps[i];
        let to = lamp.at.xyz - at;
        let d2 = dot(to, to);
        let edge = max(1.0 - d2 / (lamp.at.w * lamp.at.w), 0.0);
        let toward = abs(dot(normal, to)) / max(sqrt(d2), 1.0);
        light += lamp.colour.rgb * edge * edge / (1.0 + d2 / 1600.0) * (0.25 + toward * 0.75);
    }
    return light;
}

// The baked light at a place on a chart, and how the wall faces the sun
// there; the last is 0 in the shade, 1 in the sun, 2 where it changes.
struct Baked {
    sky: vec3f,
    facing: f32,
    state: u32,
}

fn baked_at(place: vec2f, spread: vec4f) -> Baked {
    let p = clamp(place, vec2f(0.0), spread.zw - 1.001);
    let low = floor(p);
    let part = p - low;
    let wide = u32(textureDimensions(baked).x);
    let first = u32(spread.x) + u32(spread.y) * wide + u32(low.y) * u32(spread.z) + u32(low.x);
    let below = first + u32(spread.z);
    let a = textureLoad(baked, vec2u(first % wide, first / wide), 0);
    let b = textureLoad(baked, vec2u((first + 1u) % wide, (first + 1u) / wide), 0);
    let c = textureLoad(baked, vec2u(below % wide, below / wide), 0);
    let d = textureLoad(baked, vec2u((below + 1u) % wide, (below + 1u) / wide), 0);
    let even = mix(mix(vec4f(vec4u(a.xyz, a.w >> 2)), vec4f(vec4u(b.xyz, b.w >> 2)), part.x), mix(vec4f(vec4u(c.xyz, c.w >> 2)), vec4f(vec4u(d.xyz, d.w >> 2)), part.x), part.y);
    let light = even.xyz / 65535.0;
    let states = vec4u(a.w, b.w, c.w, d.w) & vec4u(3u);
    return Baked(light * light * 4.0, even.w * (2.0 / 16383.0) - 1.0, select(2u, states.x, all(states == states.xxxx)));
}

@fragment
fn wall(in: Wall) -> @location(0) vec4f {
    let at = in.from_eye + frame.eye.xyz;
    let ahead = dot(in.from_eye, frame.ahead.xyz);
    let distance = length(in.from_eye);
    let look = in.from_eye / distance;
    let normal = in.normal;

    let row = vec2i(i32(in.chart % 256u) * 4, i32(in.chart / 256u));
    let place = textureLoad(charts, row, 0);
    let spread = textureLoad(charts, row + vec2i(1, 0), 0);
    var coat = textureLoad(charts, row + vec2i(2, 0), 0);
    var worn = textureLoad(charts, row + vec2i(3, 0), 0);
    let axis = u32(worn.w) / 2u;
    let turned = u32(worn.w) % 2u == 1u;

    // Its two coordinates along the wall.
    let uv = select(select(at.xz, at.yz, axis == 0u), at.xy, axis == 2u);
    let light = baked_at((uv - place.xy) * place.z, spread);

    // What the wall is made of here.
    let height = at.z - place.w;
    if height < 38.0 {
        coat = frame.skirting;
        worn = frame.skirting_worn;
    }
    let grazing = max(abs(dot(normal, look)), 0.12);
    let size = ahead * frame.across.w;
    let slow = textureSample(surfaces, wrapping, uv / 2400.0, CLOUDY).rg * (255.0 / vec2f(128.0, 255.0)) - vec2f(1.0, 0.0);
    let lay = select(uv, uv.yx, turned) / SPAN;
    let dots = textureSample(surfaces, wrapping, lay, i32(coat.w));
    var tone = dots.r * (255.0 / 128.0) - 1.0;
    var bare = dots.g;
    var lean = (dots.ba * 255.0 - 128.0) / 90.0;
    // Up close the surface has a finer grain of its own.
    let fine = textureSample(surfaces, wrapping, lay.yx * 6.7 + 0.31, 0);
    let close = 1.0 - smoothstep(60.0, 420.0, distance);
    tone += (fine.r * (255.0 / 128.0) - 1.0) * 1.1 * close;
    lean += (fine.ba * 255.0 - 128.0) / 90.0 * 0.45 * close;
    // Plaster falls off low down and where the slow noise says so.
    if coat.w < 0.5 {
        bare *= 0.30 + 0.70 * clamp((slow.y - 0.62) * 9.0 + max(60.0 - max(height, 0.0), 0.0) * 0.012, 0.0, 1.0);
    }
    // A thin ledge above the skirting, lit from above and dark below.
    var ledge = 0.0;
    if height > 30.0 && height < 44.0 {
        let soft = clamp((height - vec3f(34.6, 36.2, 38.0)) / max(size / sqrt(grazing), 0.4) + 0.5, vec3f(0.0), vec3f(1.0));
        ledge = (soft.y - soft.z) * 0.35 - (soft.x - soft.y) * 0.35;
    }
    var colour = mix(coat.rgb, worn.rgb, bare) * (1.0 + tone) * (1.0 + slow.x * 0.30);

    // The worn, bright rim where a wall ends.
    let side = min(abs(in.rims.x), min(abs(in.rims.y), abs(in.rims.z)));
    let rim_wide = max(size, 0.55);
    let rim = (1.0 - clamp(side / rim_wide - 0.6, 0.0, 1.0)) * min(0.8 / rim_wide, 1.0);

    // The sun.
    let sun_way = frame.sun_way.xyz;
    let sun_uv = select(select(sun_way.xz, sun_way.yz, axis == 0u), sun_way.xy, axis == 2u);
    lean = select(lean, lean.yx, turned);
    let flat = max(light.facing, 0.0);
    let bump = dot(lean, sun_uv) * 0.55;
    var sun = 0.0;
    if light.facing > 0.0 && light.state != 0u {
        sun = 1.0;
        if light.state == 2u {
            sun = sun_past_walls(at, normal);
        }
        if sun > 0.0 {
            sun *= sun_past_people(at, 99u);
        }
    }
    let sunny = sun;
    sun *= clamp(flat + bump * smoothstep(0.0, 0.25, flat), 0.0, 1.1) + rim * flat * 0.35;

    // The sky, kept off by people standing near and by smoke.
    var open = 1.0;
    for (var i = 0u; i < frame.counts.z; i++) {
        let cloud = frame.clouds[i];
        let to = cloud.xyz - at;
        let along = dot(to, sun_way);
        let d2 = dot(to, to);
        let beside = sqrt(max(d2 - along * along, 0.0));
        sun *= 1.0 - 0.9 * (1.0 - smoothstep(cloud.w * 0.55, cloud.w * 1.05, beside)) * smoothstep(-cloud.w, 0.0, along);
        open *= 0.5 + 0.5 * smoothstep(cloud.w * 0.6, cloud.w * 1.6, sqrt(d2));
    }
    for (var i = 0u; i < frame.counts.x; i++) {
        let far = frame.people[i].balls[2].xyz - at;
        if dot(far, far) > 10000.0 {
            continue;
        }
        for (var j = 0; j < 4; j++) {
            let ball = frame.people[i].balls[j];
            let to = ball.xyz - at;
            let r2 = ball.w * ball.w;
            let d2 = max(dot(to, to), r2 * 0.5);
            let toward = clamp(abs(dot(normal, to)) / sqrt(d2), 0.0, 1.0);
            open *= 1.0 - min(1.35 * toward * r2 / d2, 0.88);
        }
    }
    let relief = 1.0 + select(lean.y * 0.35, 0.0, axis == 2u) - bare * 0.12 + rim * 0.30 + ledge;
    let sky = light.sky * max(relief, 0.0) * open;
    var shine = colour * (sky + frame.sun.rgb * sun / PI + lamps_on_wall(at, normal));

    // A sheen of sky and sun on what is smooth, mostly seen at a low angle.
    var gloss = 0.0;
    switch u32(coat.w) {
        case 1u: { gloss = 0.30; }
        case 2u, 4u: { gloss = 0.35; }
        case 3u: { gloss = 0.22; }
        case 7u: { gloss = 0.3; }
        default: { gloss = 0.05; }
    }
    gloss *= 1.0 - bare;
    var bumped = normal;
    if axis == 0u { bumped += vec3f(0.0, lean) * 0.35; } else if axis == 1u { bumped += vec3f(lean.x, 0.0, lean.y) * 0.35; } else { bumped += vec3f(lean, 0.0) * 0.35; }
    // A rough map shows some walls from their back.
    bumped = normalize(bumped) * select(1.0, -1.0, dot(normal, look) > 0.0);
    let slant = max(-dot(bumped, look), 0.0);
    let mirror = 0.03 + 0.55 * pow(1.0 - slant, 5.0);
    let seen = sky_light(reflect(look, bumped));
    // Where little of the sky's light arrives, little of it is mirrored.
    let bright = clamp(dot(light.sky, vec3f(0.5)) / max(dot(frame.horizon.rgb, vec3f(0.33)), 0.01), 0.0, 1.0);
    shine += seen * mirror * gloss * bright * bright * open;
    let half_way = normalize(sun_way - look);
    shine += frame.sun.rgb * sunny * pow(max(dot(bumped, half_way), 0.0), 40.0) * gloss * 0.10 * smoothstep(0.0, 0.25, light.facing);
    return keep(air(shine, look, distance), 1.0 / ahead);
}

struct Body {
    @invariant @builtin(position) clip: vec4f,
    @location(0) from_eye: vec3f,
    @location(1) normal: vec3f,
    // How much sky it sees.
    @location(2) open: f32,
    // Whose it is, and its paint.
    @location(3) @interpolate(flat) what: vec2u,
}

@vertex
fn body_corner(@location(0) at: vec3f, @location(1) normal: vec4f, @location(2) what: vec4u) -> Body {
    let from_eye = at - frame.eye.xyz;
    return Body(clip(from_eye), from_eye, normal.xyz, f32(what.z) / 255.0, what.xy);
}

const HELMET = 7u;
const LENS = 9u;
const GUN = 10u;
const GUN_LIGHT = 11u;
const MARK = 13u;
const BOMB_LIGHT = 14u;

@fragment
fn body(in: Body) -> @location(0) vec4f {
    let at = in.from_eye + frame.eye.xyz;
    let distance = length(in.from_eye);
    let look = in.from_eye / distance;
    var normal = normalize(in.normal);
    let facing_eye = dot(normal, look);
    if facing_eye > 0.0 {
        // Smoothed over an edge it may turn away a little.
        normal = normalize(normal - look * facing_eye * 1.05);
    }
    let owner = in.what.x;
    let paint = in.what.y;
    let someone = owner < frame.counts.x;
    var colour = things(paint);
    var around = frame.around;
    var hero = false;
    var hurt = 0.0;
    if someone {
        colour = frame.people[owner].paints[paint].rgb;
        around = frame.people[owner].around;
        hero = frame.people[owner].more.x > 0.5;
        hurt = frame.people[owner].middle.w;
    }

    // Cloth lets the light creep a little around the edge of the shade.
    let sun_way = frame.sun_way.xyz;
    let wrapped = max((dot(normal, sun_way) + 0.18) / 1.18, 0.0);
    var sun = 0.0;
    if wrapped > 0.0 {
        sun = sun_past_walls(at + sun_way, sun_way);
        if sun > 0.0 {
            sun *= sun_past_people(at + normal * 0.7, owner);
        }
    }
    let n2 = normal * normal;
    let sky = around[select(0, 1, normal.x < 0.0)].rgb * n2.x + around[select(2, 3, normal.y < 0.0)].rgb * n2.y + around[select(4, 5, normal.z < 0.0)].rgb * n2.z;
    var light = sky * in.open + frame.sun.rgb * sun * wrapped / PI;
    for (var i = 0u; i < frame.counts.y; i++) {
        let lamp = frame.lamps[i];
        let to = lamp.at.xyz - at;
        let far = length(to);
        let edge = max(1.0 - far * far / (lamp.at.w * lamp.at.w), 0.0);
        light += lamp.colour.rgb * edge * edge / (1.0 + far * far / 1600.0) * max(0.35 + 0.65 * dot(normal, to) / max(far, 1.0), 0.0);
    }
    var shine = colour * light;

    // A sheen, and light around the outline against the sun and sky.
    var gloss = vec2f(0.03, 6.0);
    switch paint {
        case 9u: { gloss = vec2f(1.4, 60.0); }
        case 10u, 11u: { gloss = vec2f(0.45, 24.0); }
        case 7u: { gloss = vec2f(0.22, 18.0); }
        case 5u, 6u: { gloss = vec2f(0.10, 10.0); }
        default: {}
    }
    let half_way = normalize(sun_way - look);
    shine += frame.sun.rgb * 0.5 * pow(max(dot(normal, half_way), 0.0), gloss.y) * gloss.x * sun;
    let edge = 1.0 - abs(dot(normal, look));
    let rim = edge * edge * edge * (0.35 + 0.65 * max(normal.z, 0.0)) * in.open;
    shine += sky_light(look + normal * 1.2) * rim * 0.55;
    if hero {
        // The film's player has a bright outline of their own.
        let band = clamp((edge - 0.68) / 0.30, 0.0, 1.0);
        shine += frame.accent.rgb * band * band * 0.80;
    }
    if paint == MARK {
        shine += colour * select(0.30, 0.9, hero);
    }
    if paint == BOMB_LIGHT {
        shine += vec3f(3.0, 0.12, 0.05) * frame.accent.w;
    }
    shine += vec3f(1.0, 0.12, 0.06) * hurt * (0.04 + 0.5 * edge * edge);
    let gone = 1.0 - exp(-max(distance - 250.0, 0.0) / frame.haze.w);
    return keep(mix(shine, frame.haze.rgb, gone * 0.8), 1.0 / dot(in.from_eye, frame.ahead.xyz));
}

// The colour of what belongs to nobody: grenades and the planted bomb.
fn things(paint: u32) -> vec3f {
    switch paint {
        case 10u: { return vec3f(0.0129, 0.0157, 0.0194); }
        case 11u: { return vec3f(0.0656, 0.0759, 0.0934); }
        case 12u: { return vec3f(0.3291, 0.1006, 0.0275); }
        case 14u: { return vec3f(1.0, 0.0295, 0.0091); }
        default: { return vec3f(0.2); }
    }
}

struct Sky {
    @builtin(position) clip: vec4f,
    @location(0) way: vec3f,
}

@vertex
fn sky_corner(@builtin(vertex_index) i: u32) -> Sky {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    let way = frame.corner.xyz + frame.across.xyz * uv.x * frame.size.x + frame.down.xyz * uv.y * frame.size.y;
    return Sky(vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), way);
}

fn thin_cloud(at: vec2f, blur: f32) -> f32 {
    return textureSampleLevel(surfaces, wrapping, at / SPAN, CLOUDY, log2(max(blur * 4.8, 1.0))).r * (255.0 / 128.0) - 1.0;
}

@fragment
fn sky(in: Sky) -> @location(0) vec4f {
    let way = normalize(in.way);
    var light = sky_light(way);
    let toward = dot(way, frame.sun_way.xyz);
    if way.z > 0.015 {
        // Two layers of thin, drawn-out cloud.
        let k = 420.0 / (way.z + 0.10);
        let at = way.xy * k + vec2f(frame.eye.w * 1.2, 0.0);
        let blur = 0.9 / (way.z + 0.10);
        let a = thin_cloud(at * vec2f(0.21, 0.45), blur * 0.5);
        let b = thin_cloud(at * vec2f(0.65, 1.3) + vec2f(90.0, 31.0), blur);
        let thick = smoothstep(0.0, 1.0, (a + 0.35 * b - 0.03) * 4.2) * min((way.z - 0.015) * 5.0, 1.0) * 0.6;
        let bright = 1.0 + 0.8 * pow(max(toward, 0.0), 4.0);
        light = mix(light, 0.55 * (frame.glow.rgb + frame.horizon.rgb) * bright, thick);
    }
    // The far haze reaches up a little.
    let low = 1.0 - clamp(way.z / 0.22, 0.0, 1.0);
    let near_sun = pow(max(toward, 0.0), 3.0) * 0.8;
    light = mix(light, mix(frame.haze.rgb, frame.glow.rgb, near_sun), low * low * 0.92);
    let disc = clamp((toward - 0.99935) / 0.00025, 0.0, 1.0);
    light += frame.sun.rgb * (disc * 5.0 + pow(max(toward, 0.0), 300.0) * 0.8);
    return keep(light, 0.0);
}
