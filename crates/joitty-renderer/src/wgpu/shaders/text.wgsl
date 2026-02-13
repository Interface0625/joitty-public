// Text shader — renders glyphs from the atlas texture with foreground color tinting.

struct Uniforms {
    projection: mat4x4<f32>,
    cell_size: vec2<f32>,
    grid_size: vec2<u32>,
    time: f32,
    scroll_offset: f32,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(1) @binding(0) var atlas_texture: texture_2d<f32>;
@group(1) @binding(1) var atlas_sampler: sampler;

struct VertexInput {
    // Per-vertex: unit quad corners.
    @location(0) vertex_pos: vec2<f32>,
    // Per-instance:
    @location(1) pos: vec2<f32>,        // screen position (px)
    @location(2) glyph_size: vec2<f32>, // glyph size (px)
    @location(3) uv_pos: vec2<f32>,     // atlas UV top-left
    @location(4) uv_size: vec2<f32>,    // atlas UV size
    @location(5) color: vec4<f32>,      // foreground color
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let world_pos = input.pos + input.vertex_pos * input.glyph_size;
    let scrolled = vec2<f32>(world_pos.x, world_pos.y - uniforms.scroll_offset);
    out.position = uniforms.projection * vec4<f32>(scrolled, 0.0, 1.0);
    out.uv = input.uv_pos + input.vertex_pos * input.uv_size;
    out.color = input.color;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let alpha = textureSample(atlas_texture, atlas_sampler, input.uv).r;
    if alpha < 0.01 {
        discard;
    }
    return vec4<f32>(input.color.rgb, input.color.a * alpha);
}
