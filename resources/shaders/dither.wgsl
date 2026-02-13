// Dither effect — ordered Bayer dithering to reduce color depth.
// Ported from ghostty shader by moni-dz (CC BY-NC-SA 4.0).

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

const LEVELS: f32 = 2.0;
const INV_LEVELS: f32 = 1.0 / LEVELS;

// 4x4 Bayer matrix values (row-major).
fn bayer4x4(x: i32, y: i32) -> f32 {
    let bx = x & 3;
    let by = y & 3;
    let idx = by * 4 + bx;

    // Standard 4x4 Bayer pattern.
    var val: f32;
    switch idx {
        case 0  { val =  0.0; }
        case 1  { val =  8.0; }
        case 2  { val =  2.0; }
        case 3  { val = 10.0; }
        case 4  { val = 12.0; }
        case 5  { val =  4.0; }
        case 6  { val = 14.0; }
        case 7  { val =  6.0; }
        case 8  { val =  3.0; }
        case 9  { val = 11.0; }
        case 10 { val =  1.0; }
        case 11 { val =  9.0; }
        case 12 { val = 15.0; }
        case 13 { val =  7.0; }
        case 14 { val = 13.0; }
        case 15 { val =  5.0; }
        default { val = 0.0; }
    }
    return val / 16.0;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let color = textureSample(input_texture, input_sampler, input.uv).rgb;

    let frag_coord = input.uv * uniforms.resolution;
    let threshold = bayer4x4(i32(frag_coord.x), i32(frag_coord.y));

    let dithered = floor(color * LEVELS + threshold) * INV_LEVELS;

    return vec4<f32>(dithered, 1.0);
}
