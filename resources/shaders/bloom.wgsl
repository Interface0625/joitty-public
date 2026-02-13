// Bloom effect — golden spiral sampling for high-quality light bleed.
// Ported from ghostty shader by qwerasd205 (public domain).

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

fn lum(c: vec4<f32>) -> f32 {
    return 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let uv = input.uv;
    var color = textureSample(input_texture, input_sampler, uv);

    let step_size = vec2<f32>(1.414) / uniforms.resolution;

    // Golden spiral sample offsets [x, y, weight].
    let s00 = vec3<f32>(0.169, 0.986, 1.0);
    let s01 = vec3<f32>(-1.333, 0.472, 0.707);
    let s02 = vec3<f32>(-0.846, -1.511, 0.577);
    let s03 = vec3<f32>(1.554, -1.259, 0.5);
    let s04 = vec3<f32>(1.681, 1.474, 0.447);
    let s05 = vec3<f32>(-1.280, 2.089, 0.408);
    let s06 = vec3<f32>(-2.458, -0.980, 0.378);
    let s07 = vec3<f32>(0.587, -2.767, 0.354);
    let s08 = vec3<f32>(2.998, 0.117, 0.333);
    let s09 = vec3<f32>(0.414, 3.135, 0.316);
    let s10 = vec3<f32>(-3.167, 0.984, 0.302);
    let s11 = vec3<f32>(-1.574, -3.086, 0.289);
    let s12 = vec3<f32>(2.888, -2.158, 0.277);
    let s13 = vec3<f32>(2.715, 2.575, 0.267);
    let s14 = vec3<f32>(-2.150, 3.221, 0.258);
    let s15 = vec3<f32>(-3.655, -1.625, 0.25);
    let s16 = vec3<f32>(1.013, -3.997, 0.243);
    let s17 = vec3<f32>(4.230, 0.331, 0.236);
    let s18 = vec3<f32>(0.401, 4.340, 0.229);
    let s19 = vec3<f32>(-4.319, 1.160, 0.224);
    let s20 = vec3<f32>(-1.921, -4.161, 0.218);
    let s21 = vec3<f32>(3.864, -2.659, 0.213);
    let s22 = vec3<f32>(3.349, 3.433, 0.209);
    let s23 = vec3<f32>(-2.877, 3.965, 0.204);

    // Accumulate bloom from each sample point.
    var bloom = vec4<f32>(0.0);

    // Unrolled loop over 24 golden spiral samples.
    var c: vec4<f32>;
    var l: f32;

    c = textureSample(input_texture, input_sampler, uv + s00.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s00.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s01.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s01.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s02.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s02.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s03.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s03.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s04.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s04.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s05.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s05.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s06.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s06.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s07.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s07.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s08.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s08.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s09.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s09.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s10.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s10.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s11.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s11.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s12.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s12.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s13.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s13.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s14.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s14.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s15.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s15.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s16.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s16.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s17.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s17.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s18.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s18.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s19.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s19.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s20.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s20.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s21.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s21.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s22.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s22.z * c * 0.0625; }
    c = textureSample(input_texture, input_sampler, uv + s23.xy * step_size);
    l = lum(c); if l > 0.2 { bloom += l * s23.z * c * 0.0625; }

    return color + bloom;
}
