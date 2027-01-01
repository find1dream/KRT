// The CRT: afterglow, glow, glass and scanlines. All passes cover the whole target.
//
// Colours are light, alpha is how much the glass hides of what is behind the window. They are
// independent: light adds to the background instead of covering it.

struct Settings {
    // Size of the target surface in pixels.
    size: vec2f,
    seconds: f32,
    // Height of one scanline in pixels.
    period: f32,
    bulge: f32,
    scanlines: f32,
    glow: f32,
    vignette: f32,
    noise: f32,
    flicker: f32,
    // What the afterglow loses besides a factor.
    loss: f32,
    mask: f32,
    // Part of the glass that the picture covers while the tube is switched on or off.
    beam: vec2f,
    brightness: f32,
    unused: f32,
    // What a collapsed picture looks like.
    line: vec4f,
}

@group(0) @binding(0) var<uniform> settings: Settings;
// The picture a pass works on.
@group(0) @binding(1) var picture: texture_2d<f32>;
// The glow.
@group(0) @binding(2) var other: texture_2d<f32>;
@group(0) @binding(3) var smooth_sampler: sampler;

struct Varying {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

// One triangle that is larger than the target.
@vertex
fn cover(@builtin(vertex_index) index: u32) -> Varying {
    let uv = vec2f(f32(index & 1u), f32(index >> 1u)) * 2.0;
    return Varying(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

// ----- Afterglow -----

// Fixed functions of the GPU combine these with the last afterglow, in its own texture. First
// it gets darker: old * decay - loss.
@fragment
fn fade() -> @location(0) vec4f {
    return vec4f(vec3f(settings.loss), 0.0);
}

// Then what is lit now is added where it is brighter.
@fragment
fn light(in: Varying) -> @location(0) vec4f {
    return textureLoad(picture, vec2i(in.position.xy), 0);
}

// ----- Glow -----

// Averages 4x4 pixels: each bilinear tap covers 2x2 of them.
@fragment
fn shrink(in: Varying) -> @location(0) vec4f {
    let pixel = 1.0 / vec2f(textureDimensions(picture));
    var sum = vec3f(0.0);
    for (var i = 0u; i < 4u; i++) {
        let offset = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
        sum += textureSampleLevel(picture, smooth_sampler, in.uv + offset * pixel, 0.0).rgb;
    }
    return vec4f(sum / 4.0, 1.0);
}

// Gaussian blur along one axis, wider for larger text. Takes every pixel into account, as
// gaps would show up as ridges.
fn blur(uv: vec2f, axis: vec2f) -> vec4f {
    let pixel = axis / vec2f(textureDimensions(picture));
    let sigma = clamp(settings.period * 0.75, 1.5, 9.0);
    let reach = i32(ceil(sigma * 2.7));
    var sum = vec3f(0.0);
    var weights = 0.0;
    for (var i = -reach; i <= reach; i++) {
        let x = f32(i);
        let weight = exp(-x * x / (2.0 * sigma * sigma));
        sum += weight * textureSampleLevel(picture, smooth_sampler, uv + x * pixel, 0.0).rgb;
        weights += weight;
    }
    return vec4f(sum / weights, 1.0);
}

@fragment
fn blur_x(in: Varying) -> @location(0) vec4f {
    return blur(in.uv, vec2f(1.0, 0.0));
}

@fragment
fn blur_y(in: Varying) -> @location(0) vec4f {
    return blur(in.uv, vec2f(0.0, 1.0));
}

// ----- Glass -----

// Must match `Curvature::to_picture` in `geometry.rs`.
fn to_picture(window: vec2f) -> vec2f {
    let p = window * 2.0 - 1.0;
    return (p * (1.0 + settings.bulge * p.yx * p.yx) + 1.0) / 2.0;
}

// Integer hash, the same on every GPU.
fn random(a: u32, b: u32, c: u32) -> f32 {
    var x = a * 0x9e3779b1u ^ b * 0x85ebca77u ^ c * 0xc2b2ae3du;
    x = (x ^ x >> 15u) * 0x2c1b3c6du;
    x = (x ^ x >> 12u) * 0x297a2d39u;
    return f32((x ^ x >> 15u) >> 8u) / 16777216.0;
}

@fragment
fn glass(in: Varying) -> @location(0) vec4f {
    let pixel = vec2u(in.position.xy);
    var uv = in.uv;
    var inside = 1.0;
    var lit = 1.0;
    var surface: vec4f;
    let moving = settings.beam.x < 1.0 || settings.beam.y < 1.0;
    if settings.bulge > 0.0 || moving {
        uv = to_picture(in.uv);
        // Distance to the edge of the picture in pixels, for a smooth border.
        let edge = min(uv, 1.0 - uv) * settings.size;
        inside = clamp(min(edge.x, edge.y) + 0.5, 0.0, 1.0);
        if moving {
            uv = (uv - 0.5) / max(settings.beam, vec2f(1e-4)) + 0.5;
            let size = settings.size * settings.beam;
            let side = min(min(uv, 1.0 - uv) * size + 0.5, size);
            lit = clamp(min(side.x, side.y), 0.0, 1.0);
        }
        surface = textureSampleLevel(picture, smooth_sampler, uv, 0.0);
    } else {
        surface = textureLoad(picture, pixel, 0);
    }
    var light = surface.rgb;

    // Scanlines follow the pixels of the monitor, not the curvature: text stays sharp and
    // no moire appears.
    if settings.scanlines > 0.0 {
        let phase = (f32(pixel.y % u32(settings.period)) + 0.5) / settings.period;
        let beam = 0.5 - 0.5 * cos(6.2831853 * phase);
        light *= 1.0 + settings.scanlines * mix(-0.75, 0.15, beam);
    }

    var bezel = vec3f(0.006);
    if settings.glow > 0.0 {
        let halo = textureSampleLevel(other, smooth_sampler, uv, 0.0).rgb * lit;
        light += halo * settings.glow * 0.9;
        bezel += halo * settings.glow * 0.08;
    }

    // Stripes in the three colours, a third of a scanline wide. They belong to the glass, so the
    // halo behind it has them too.
    if settings.mask > 0.0 {
        let stripe = pixel.x / max(u32(settings.period / 3.0 + 0.5), 1u) % 3u;
        var tint = vec3f(1.0 - 0.6 * settings.mask);
        tint[stripe] = 1.0 + 0.6 * settings.mask;
        light *= tint;
    }

    if settings.vignette > 0.0 {
        let p = uv * 2.0 - 1.0;
        let distance = dot(p, p) / 2.0;
        light *= max(1.0 - 0.75 * settings.vignette * distance * distance, 0.0);
    }

    let tick = u32(settings.seconds * 30.0);
    if settings.flicker > 0.0 {
        light *= 1.0 - 0.15 * settings.flicker * random(tick, 7u, 13u);
    }
    if settings.noise > 0.0 {
        let grain = random(pixel.x, pixel.y, tick) - 0.5;
        light += (light * 0.5 + 0.01) * grain * settings.noise;
    }
    if moving {
        // All the light of the picture is in the line that is left of it.
        light = (light + settings.line.rgb * pow(1.0 - settings.beam.y, 8.0)) * settings.brightness;
        // There is only background around it. The margin of the picture always is.
        light *= lit;
        surface.a = mix(textureLoad(picture, vec2i(0), 0).a, surface.a, lit);
    }
    return mix(vec4f(bezel, 1.0), vec4f(light, surface.a), inside);
}
