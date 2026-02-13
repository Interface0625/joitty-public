// CRT monitor effect — scanlines, curvature, and vignette.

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

// Barrel distortion for CRT curvature.
fn crt_curve(uv: vec2<f32>) -> vec2<f32> {
    let centered = uv * 2.0 - 1.0;
    let offset = centered.yx / vec2<f32>(6.0, 4.0);
    let curved = centered + centered * offset * offset;
    return curved * 0.5 + 0.5;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let curved_uv = crt_curve(input.uv);

    // Clip outside the curved screen area.
    if curved_uv.x < 0.0 || curved_uv.x > 1.0 || curved_uv.y < 0.0 || curved_uv.y > 1.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }

    var color = textureSample(input_texture, input_sampler, curved_uv);

    // Scanlines.
    let scanline = sin(curved_uv.y * uniforms.resolution.y * 3.14159) * 0.04;
    color = vec4<f32>(color.rgb - scanline, color.a);

    // Vignette (darken edges).
    let centered = curved_uv * 2.0 - 1.0;
    let vignette = 1.0 - dot(centered, centered) * 0.25;
    color = vec4<f32>(color.rgb * vignette, color.a);

    // Subtle RGB separation.
    let sep = 0.5 / uniforms.resolution.x;
    let r = textureSample(input_texture, input_sampler, curved_uv + vec2<f32>(sep, 0.0)).r;
    let b = textureSample(input_texture, input_sampler, curved_uv - vec2<f32>(sep, 0.0)).b;
    color = vec4<f32>(r, color.g, b, color.a);

    return color;
}
