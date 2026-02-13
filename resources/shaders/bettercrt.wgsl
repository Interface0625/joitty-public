// Better CRT effect — curvature, scanlines, vignette.
// Ported from ghostty shader (originally from Shadertoy, CC BY-NC-SA 3.0).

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

const WARP: f32 = 0.25;
const SCAN: f32 = 0.50;

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    var uv = input.uv;

    // Squared distance from center.
    let dc = abs(vec2<f32>(0.5) - uv);
    let dc2 = dc * dc;

    // Warp the fragment coordinates for CRT curvature.
    uv.x -= 0.5;
    uv.x *= 1.0 + dc2.y * 0.3 * WARP;
    uv.x += 0.5;
    uv.y -= 0.5;
    uv.y *= 1.0 + dc2.x * 0.4 * WARP;
    uv.y += 0.5;

    // Clip outside the curved screen area.
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }

    // Scanline darkness.
    let frag_y = input.uv.y * uniforms.resolution.y;
    let apply = abs(sin(frag_y) * 0.25 * SCAN);

    // Sample the texture.
    let color = textureSample(input_texture, input_sampler, uv).rgb;

    // Mix with scanline intensity.
    let result = mix(color, vec3<f32>(0.0), apply);

    // Vignette (darken edges).
    let centered = uv * 2.0 - 1.0;
    let vignette = 1.0 - dot(centered, centered) * 0.2;

    return vec4<f32>(result * vignette, 1.0);
}
