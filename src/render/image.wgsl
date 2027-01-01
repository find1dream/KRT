// Draws images among the text.

struct Settings {
    // Size of the target in pixels.
    surface: vec2f,
    // 1 if images are shown in the light of the phosphor only.
    mono: f32,
    unused: f32,
    // Linear light.
    phosphor: vec4f,
}

struct Picture {
    // On the target, in pixels.
    @location(0) position: vec2f,
    @location(1) size: vec2f,
    // Part of the image, in its pixels.
    @location(2) source: vec2f,
    @location(3) source_size: vec2f,
    // 0: blends with everything around, 1: only within the part, 2: nearest pixel.
    @location(4) sampling: u32,
}

struct Varying {
    @builtin(position) position: vec4f,
    @location(0) at: vec2f,
    @location(1) @interpolate(flat) source: vec4f,
    // Pixels of the image per pixel of the target.
    @location(2) @interpolate(flat) ratio: vec2f,
    @location(3) @interpolate(flat) sampling: u32,
}

@group(0) @binding(0) var<uniform> settings: Settings;
@group(0) @binding(1) var smooth_sampler: sampler;
// Premultiplied.
@group(1) @binding(0) var image: texture_2d<f32>;

@vertex
fn vertex(@builtin(vertex_index) index: u32, picture: Picture) -> Varying {
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    let clip = (picture.position + corner * picture.size) / settings.surface * 2.0 - 1.0;
    var out: Varying;
    out.position = vec4f(clip.x, -clip.y, 0.0, 1.0);
    out.at = picture.source + corner * picture.source_size;
    out.source = vec4f(picture.source, picture.source + picture.source_size);
    out.ratio = picture.source_size / picture.size;
    out.sampling = picture.sampling;
    return out;
}

// Averages the pixels of the image that fall on one of the target: one tap for each, up to 8 in
// both directions. An image that is shrunk further than that may lose fine lines.
fn average(in: Varying) -> vec4f {
    let whole = vec2f(textureDimensions(image));
    let taps = vec2i(clamp(ceil(in.ratio), vec2f(1.0), vec2f(8.0)));
    var from_edge = vec2f(0.5);
    var to_edge = whole - 0.5;
    if in.sampling == 1u {
        from_edge = min(floor(in.source.xy) + 0.5, to_edge);
        to_edge = max(ceil(in.source.zw) - 0.5, from_edge);
    }
    var sum = vec4f(0.0);
    for (var y = 0; y < taps.y; y++) {
        for (var x = 0; x < taps.x; x++) {
            let offset = (vec2f(vec2i(x, y)) + 0.5) / vec2f(taps) - 0.5;
            // Enlarged images are blended, not averaged, so there is one tap at the centre.
            let at = clamp(in.at + offset * in.ratio, from_edge, to_edge);
            sum += textureSampleLevel(image, smooth_sampler, at / whole, 0.0);
        }
    }
    return sum / f32(taps.x * taps.y);
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4f {
    var color: vec4f;
    if in.sampling == 2u {
        let last = vec2i(in.source.zw) - 1;
        color = textureLoad(image, clamp(vec2i(in.at), vec2i(in.source.xy), last), 0);
    } else {
        color = average(in);
    }
    if settings.mono > 0.0 {
        let light = dot(color.rgb, vec3f(0.2126, 0.7152, 0.0722));
        color = vec4f(settings.phosphor.rgb * light, color.a);
    }
    return color;
}
