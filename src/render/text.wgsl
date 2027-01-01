// Draws filled rectangles and glyphs from the atlas.

struct Quad {
    @location(0) position: vec2f,
    @location(1) size: vec2f,
    @location(2) atlas: vec2f,
    // sRGB colour; w is 1 for a filled rectangle and 0 for a glyph.
    @location(3) color: vec4f,
}

struct Varying {
    @builtin(position) position: vec4f,
    @location(0) atlas: vec2f,
    @location(1) @interpolate(flat) color: vec3f,
    @location(2) @interpolate(flat) solid: f32,
}

@group(0) @binding(0) var<uniform> surface: vec4f;
@group(0) @binding(1) var atlas: texture_2d<f32>;

fn linear(srgb: vec3f) -> vec3f {
    let low = srgb / 12.92;
    let high = pow((srgb + 0.055) / 1.055, vec3f(2.4));
    return select(high, low, srgb <= vec3f(0.04045));
}

@vertex
fn vertex(@builtin(vertex_index) index: u32, quad: Quad) -> Varying {
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    let pixel = quad.position + corner * quad.size;
    let clip = pixel / surface.xy * 2.0 - 1.0;
    var out: Varying;
    out.position = vec4f(clip.x, -clip.y, 0.0, 1.0);
    out.atlas = quad.atlas + corner * quad.size;
    out.color = linear(quad.color.rgb);
    out.solid = quad.color.w;
    return out;
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4f {
    // Glyphs are drawn pixel by pixel at their own size, so no filtering is needed.
    let coverage = textureLoad(atlas, vec2i(in.atlas), 0).r;
    return vec4f(in.color, max(coverage, in.solid));
}
