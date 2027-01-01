// Draws filled rectangles and glyphs from the atlas.

struct Quad {
    @location(0) position: vec2f,
    @location(1) size: vec2f,
    @location(2) atlas: vec2f,
    // sRGB colour; w is the kind, see `fragment`.
    @location(3) color: vec4f,
}

struct Varying {
    @builtin(position) position: vec4f,
    @location(0) atlas: vec2f,
    @location(1) @interpolate(flat) color: vec3f,
    @location(2) @interpolate(flat) kind: u32,
    // Distance of the channels of a coloured glyph in the atlas.
    @location(3) @interpolate(flat) width: i32,
}

struct Uniforms {
    // Width and height in pixels.
    surface: vec4f,
    // Light and alpha where nothing is drawn.
    background: vec4f,
}

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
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
    let clip = pixel / uniforms.surface.xy * 2.0 - 1.0;
    var out: Varying;
    out.position = vec4f(clip.x, -clip.y, 0.0, 1.0);
    out.atlas = quad.atlas + corner * quad.size;
    out.color = linear(quad.color.rgb);
    out.kind = u32(quad.color.w * 3.0 + 0.5);
    out.width = i32(quad.size.x);
    return out;
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4f {
    // Glyphs are drawn pixel by pixel at their own size, so no filtering is needed.
    let at = vec2i(in.atlas);
    let first = textureLoad(atlas, at, 0).r;
    switch in.kind {
        case 0u: {
            return vec4f(in.color, first);
        }
        case 3u: {
            return vec4f(in.color, 1.0);
        }
        default: {
            let green = textureLoad(atlas, at + vec2i(in.width, 0), 0).r;
            let blue = textureLoad(atlas, at + vec2i(2 * in.width, 0), 0).r;
            let coverage = textureLoad(atlas, at + vec2i(3 * in.width, 0), 0).r;
            let color = vec3f(first, green, blue);
            if in.kind == 1u {
                return vec4f(linear(color), coverage);
            }
            // Bright parts glow more than dark ones, which stay visible.
            let luma = dot(color, vec3f(0.2126, 0.7152, 0.0722));
            return vec4f(in.color, coverage * (0.25 + 0.75 * luma));
        }
    }
}

// One triangle that is larger than the target.
@vertex
fn cover(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    return vec4f(corner * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn clear() -> @location(0) vec4f {
    return uniforms.background;
}
