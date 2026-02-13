// Spotlight effect — a moving spotlight illuminates the terminal.
// Ported from ghostty shader by Paul Robello.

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
    let uv = input.uv;
    let tex_color = textureSample(input_texture, input_sampler, uv);

    // Aspect ratio correction.
    let ratio = vec2<f32>(uniforms.resolution.x / uniforms.resolution.y, 1.0);

    // Spotlight center moves in a smooth Lissajous pattern.
    let t = uniforms.time;
    let spotlight_center = vec2<f32>(
        0.5 + 0.4 * sin(t * 1.0),
        0.5 + 0.4 * sin(t * 1.3 + 3.14159)
    );

    // Distance from spotlight center (aspect-corrected).
    let dist = distance(uv * ratio, spotlight_center * ratio);

    // Spotlight intensity.
    let radius = 0.25;
    let softness = 20.0;
    let intensity = smoothstep(radius, radius - 1.0 / softness, dist);

    // Ambient light level.
    let ambient = 0.5;

    let lit = tex_color.rgb * mix(vec3<f32>(ambient), vec3<f32>(1.0), intensity);

    return vec4<f32>(lit, tex_color.a);
}
