// Glow effect — adds a vivid bloom halo around terminal text.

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
    let texel = 1.0 / uniforms.resolution;
    let original = textureSample(input_texture, input_sampler, input.uv);

    // Two-pass Gaussian-like bloom: a tight inner glow and a wider outer glow.
    var inner_glow = vec3<f32>(0.0);
    var outer_glow = vec3<f32>(0.0);

    // Inner glow: 5x5 samples at radius 1.5px.
    for (var x = -2i; x <= 2i; x++) {
        for (var y = -2i; y <= 2i; y++) {
            let offset = vec2<f32>(f32(x), f32(y)) * texel * 1.5;
            let s = textureSample(input_texture, input_sampler, input.uv + offset);
            let brightness = dot(s.rgb, vec3<f32>(0.299, 0.587, 0.114));
            if brightness > 0.15 {
                let dist = length(vec2<f32>(f32(x), f32(y)));
                let weight = exp(-dist * dist * 0.2);
                inner_glow += s.rgb * weight;
            }
        }
    }
    inner_glow /= 12.0;

    // Outer glow: sparse 9-tap cross pattern at radius 4px for a wider halo.
    let r2 = 4.0;
    for (var i = -4i; i <= 4i; i++) {
        let ox = vec2<f32>(f32(i), 0.0) * texel * r2;
        let oy = vec2<f32>(0.0, f32(i)) * texel * r2;
        let sx = textureSample(input_texture, input_sampler, input.uv + ox);
        let sy = textureSample(input_texture, input_sampler, input.uv + oy);
        let bx = dot(sx.rgb, vec3<f32>(0.299, 0.587, 0.114));
        let by = dot(sy.rgb, vec3<f32>(0.299, 0.587, 0.114));
        let w = exp(-f32(abs(i)) * 0.4);
        if bx > 0.15 { outer_glow += sx.rgb * w; }
        if by > 0.15 { outer_glow += sy.rgb * w; }
    }
    outer_glow /= 10.0;

    // Combine: original + inner bloom + softer outer bloom.
    let result = original.rgb + inner_glow * 0.6 + outer_glow * 0.3;

    // Slight saturation boost to make colored text pop.
    let luma = dot(result, vec3<f32>(0.299, 0.587, 0.114));
    let saturated = mix(vec3<f32>(luma), result, 1.15);

    return vec4<f32>(saturated, original.a);
}
