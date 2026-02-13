// Starfield background — animated stars behind terminal text.
// Ported from ghostty shader collection. Optimized for performance.

struct PostProcessUniforms {
    resolution: vec2<f32>,
    time: f32,
    frame: u32,
    cursor_pos: vec2<f32>,
    cell_size: vec2<f32>,
};

@group(0) @binding(0) var input_texture: texture_2d<f32>;
@group(0) @binding(1) var input_sampler: sampler;
@group(0) @binding(2) var<uniform> uniforms: PostProcessUniforms;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var out: VertexOutput;
    let x = f32(i32(vertex_index & 1u) * 4 - 1);
    let y = f32(i32(vertex_index & 2u) * 2 - 1);
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

const REPEATS: f32 = 30.0;
const LAYERS: f32 = 7.0;
const THRESHOLD: f32 = 0.15;

fn luminance(color: vec3<f32>) -> f32 {
    return dot(color, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn N21(p_in: vec2<f32>) -> f32 {
    var p = fract(p_in * vec2<f32>(233.34, 851.73));
    p += dot(p, p + 23.45);
    return fract(p.x * p.y);
}

fn N22(p: vec2<f32>) -> vec2<f32> {
    let n = N21(p);
    return vec2<f32>(n, N21(p + n));
}

fn stars(uv_in: vec2<f32>, offset: f32) -> vec3<f32> {
    let time_scale = -(uniforms.time * 0.5 + offset) / LAYERS;
    let trans = fract(time_scale);
    let new_rnd = floor(time_scale);

    // Translate UV then scale from center.
    var uv = uv_in - vec2<f32>(0.5);
    uv *= trans;
    uv += vec2<f32>(0.5);

    // Square aspect ratio.
    uv.x *= uniforms.resolution.x / uniforms.resolution.y;

    // Create grid.
    uv *= REPEATS;

    let ipos = floor(uv);
    uv = fract(uv);

    // Random position and size within cell.
    let rnd_xy = N22(new_rnd + ipos * (offset + 1.0)) * 0.9 + 0.05;
    let rnd_size = N21(ipos) * 100.0 + 200.0;

    let j = (rnd_xy - uv) * rnd_size;
    let sparkle = 1.0 / dot(j, j);

    var col = vec3<f32>(1.0) * sparkle;
    col *= smoothstep(1.0, 0.8, trans);
    return col;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let uv = input.uv;

    // Sample terminal content first for early-out.
    let terminal = textureSample(input_texture, input_sampler, uv);
    let lum = luminance(terminal.rgb);

    // If this pixel has visible terminal content, skip star computation.
    if lum >= THRESHOLD {
        return terminal;
    }

    var col = vec3<f32>(0.0);
    for (var i = 0.0; i < LAYERS; i += 1.0) {
        col += stars(uv, i);
    }

    // Blend stars into dark areas.
    let mask = 1.0 - step(THRESHOLD, lum);
    let blended = mix(terminal.rgb, col, mask);

    return vec4<f32>(blended, terminal.a);
}
