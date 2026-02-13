// Scanlines effect — horizontal line pattern with subtle flicker.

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

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    var color = textureSample(input_texture, input_sampler, input.uv);

    // Scanline pattern — every other pixel row is slightly darker.
    let pixel_y = input.uv.y * uniforms.resolution.y;
    let scanline = 1.0 - (step(0.5, fract(pixel_y * 0.5)) * 0.08);

    // Subtle temporal flicker.
    let flicker = 1.0 - sin(uniforms.time * 8.0) * 0.005;

    color = vec4<f32>(color.rgb * scanline * flicker, color.a);
    return color;
}
