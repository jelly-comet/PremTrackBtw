// The people as the sun sees them, each in a square of one picture.

struct Seen {
    @builtin(position) clip: vec4f,
    @location(0) place: vec3f,
}

@vertex
fn corner(@location(0) at: vec3f, @location(2) what: vec4u) -> Seen {
    let owner = what.x;
    if owner >= frame.counts.x {
        return Seen(vec4f(9.0, 9.0, 9.0, 1.0), vec3f(9.0));
    }
    let place = vec3f(dot(at, frame.sun_right.xyz), dot(at, frame.sun_up.xyz), dot(at, frame.sun_way.xyz)) - frame.people[owner].middle.xyz;
    let square = vec2f(f32(owner % TILES), f32(owner / TILES));
    let part = (square + place.xy / HALF * 0.5 + 0.5) / vec2f(4.0, 3.0);
    return Seen(vec4f(part.x * 2.0 - 1.0, 1.0 - part.y * 2.0, clamp(place.z / 400.0 + 0.5, 0.0, 1.0), 1.0), place);
}

@fragment
fn near(in: Seen) -> @location(0) vec4f {
    // A long barrel must not reach into someone else's square.
    if any(abs(in.place.xy) > vec2f(HALF)) {
        discard;
    }
    return vec4f(in.place.z, 0.0, 0.0, 1.0);
}
