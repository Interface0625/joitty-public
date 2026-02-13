//! Post-processing shader support — loads custom WGSL shaders and applies them
//! as fullscreen passes over the rendered terminal frame.

use std::path::{Path, PathBuf};

use tracing::{info, warn};
use wgpu::*;

use super::pipeline::{create_postprocess_pipeline, PostProcessUniforms};

/// A loaded and compiled post-processing shader.
struct PostProcessPass {
    pipeline: RenderPipeline,
    path: PathBuf,
}

/// Manages post-processing shader loading, compilation, and hot-reload.
pub struct PostProcessor {
    passes: Vec<PostProcessPass>,
    pp_layout: BindGroupLayout,
    format: TextureFormat,
    /// Ping-pong textures for multi-pass post-processing.
    ping_texture: Option<Texture>,
    pong_texture: Option<Texture>,
    ping_view: Option<TextureView>,
    pong_view: Option<TextureView>,
    ping_bind_group: Option<BindGroup>,
    pong_bind_group: Option<BindGroup>,
    sampler: Sampler,
    uniform_buffer: Buffer,
    width: u32,
    height: u32,
}

impl PostProcessor {
    pub fn new(device: &Device, pp_layout: BindGroupLayout, format: TextureFormat) -> Self {
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("postprocess_sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });

        let uniform_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("postprocess_uniforms"),
            size: std::mem::size_of::<PostProcessUniforms>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            passes: Vec::new(),
            pp_layout,
            format,
            ping_texture: None,
            pong_texture: None,
            ping_view: None,
            pong_view: None,
            ping_bind_group: None,
            pong_bind_group: None,
            sampler,
            uniform_buffer,
            width: 0,
            height: 0,
        }
    }

    /// Load shader files from the given paths. Logs warnings on compile failure.
    pub fn load_shaders(&mut self, device: &Device, paths: &[String]) {
        self.passes.clear();

        for path_str in paths {
            let path = PathBuf::from(path_str);
            match self.compile_shader(device, &path) {
                Ok(pipeline) => {
                    info!(path = %path.display(), "loaded custom shader");
                    self.passes.push(PostProcessPass { pipeline, path });
                }
                Err(e) => {
                    warn!(path = %path.display(), error = %e, "failed to compile custom shader");
                }
            }
        }
    }

    /// Reload a specific shader file (for hot-reload). Returns true if successful.
    pub fn reload_shader(&mut self, device: &Device, path: &Path) -> bool {
        // Compile first to avoid borrow conflict with self.passes
        let compiled = self.compile_shader_inner(device, path);

        for pass in &mut self.passes {
            if pass.path == path {
                match compiled {
                    Ok(pipeline) => {
                        info!(path = %path.display(), "hot-reloaded custom shader");
                        pass.pipeline = pipeline;
                        return true;
                    }
                    Err(e) => {
                        warn!(path = %path.display(), error = %e, "failed to reload shader, keeping previous version");
                        return false;
                    }
                }
            }
        }
        false
    }

    /// Whether any post-processing passes are loaded.
    pub fn has_passes(&self) -> bool {
        !self.passes.is_empty()
    }

    /// Resize the ping-pong textures.
    pub fn resize(&mut self, device: &Device, width: u32, height: u32) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;

        self.ping_texture = Some(self.create_pp_texture(device, "ping"));
        self.pong_texture = Some(self.create_pp_texture(device, "pong"));

        self.ping_view = self
            .ping_texture
            .as_ref()
            .map(|t| t.create_view(&TextureViewDescriptor::default()));
        self.pong_view = self
            .pong_texture
            .as_ref()
            .map(|t| t.create_view(&TextureViewDescriptor::default()));

        // Bind groups: each binds the opposite texture as input.
        if let Some(ref ping_view) = self.ping_view {
            self.ping_bind_group = Some(device.create_bind_group(&BindGroupDescriptor {
                label: Some("pp_ping_bg"),
                layout: &self.pp_layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(ping_view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&self.sampler),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: self.uniform_buffer.as_entire_binding(),
                    },
                ],
            }));
        }
        if let Some(ref pong_view) = self.pong_view {
            self.pong_bind_group = Some(device.create_bind_group(&BindGroupDescriptor {
                label: Some("pp_pong_bg"),
                layout: &self.pp_layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(pong_view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&self.sampler),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: self.uniform_buffer.as_entire_binding(),
                    },
                ],
            }));
        }
    }

    /// Apply all post-processing passes.
    /// `input_view` is the rendered terminal frame. Returns the view to read back.
    /// If no passes, returns `input_view` unchanged.
    pub fn apply<'a>(
        &'a self,
        encoder: &mut CommandEncoder,
        queue: &Queue,
        input_view: &'a TextureView,
        uniforms: &PostProcessUniforms,
    ) -> &'a TextureView {
        if self.passes.is_empty() {
            return self.ping_view.as_ref().unwrap_or(input_view);
        }

        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(uniforms));

        // First, copy input to ping texture.
        // We'll read from ping (bind_group: ping_bind_group) and write to pong.
        // Then swap for each subsequent pass.

        // For pass 0: read input_view, write to ping.
        // For pass 1: read ping, write to pong.
        // For pass 2: read pong, write to ping. etc.

        // We need a bind group for input_view too.
        // Actually, let's use a simpler approach: copy input to ping first,
        // then alternate. But we can't easily create a bind group for input_view
        // here without the device. Instead, we'll render pass 0 reading from
        // input via a temporary approach.

        // Simpler: we render pass[0] reading input -> pong,
        //          pass[1] reading pong -> ping,
        //          pass[2] reading ping -> pong, etc.
        // The initial input bind group uses input_view, subsequent ones alternate.

        let views = [
            self.ping_view.as_ref().unwrap(),
            self.pong_view.as_ref().unwrap(),
        ];
        let bind_groups = [
            self.ping_bind_group.as_ref().unwrap(),
            self.pong_bind_group.as_ref().unwrap(),
        ];

        // For the first pass, the input is the main render target.
        // We need to copy it to ping first, then use ping as input.
        // This is simplest done with a copy.
        // But we don't have the texture reference — only the view.
        // Let's just use ping_bind_group for the first pass
        // (it already binds ping_view).
        // Caller should have rendered into ping_texture directly.

        // Actually, let's simplify the contract:
        // The caller renders to self.input_texture() (which is ping).
        // Then we apply passes: read ping->pong, read pong->ping, etc.
        // Return whichever was written last.

        let mut current_input = 0usize; // 0 = ping, 1 = pong
        for pass in &self.passes {
            let output = 1 - current_input;
            let bg = bind_groups[current_input];
            let target = views[output];

            let mut rpass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("postprocess_pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });

            rpass.set_pipeline(&pass.pipeline);
            rpass.set_bind_group(0, bg, &[]);
            rpass.draw(0..3, 0..1); // fullscreen triangle
            drop(rpass);

            current_input = output;
        }

        views[current_input]
    }

    /// The texture that the main renderer should render into when post-processing is active.
    /// Returns ping_view, which is the starting point of the post-process chain.
    pub fn input_view(&self) -> Option<&TextureView> {
        self.ping_view.as_ref()
    }

    /// Returns the texture that contains the final post-processed output.
    /// Call after `apply()`. With N passes the output alternates between
    /// pong (odd pass count) and ping (even pass count).
    pub fn output_texture(&self) -> Option<&Texture> {
        if self.passes.is_empty() {
            return None;
        }
        // apply() starts at current_input=0 (ping) and toggles each pass.
        // After N passes, the last write went to index (N % 2):
        //   1 pass  → wrote to pong (index 1)
        //   2 passes → wrote to ping (index 0)
        if self.passes.len() % 2 == 1 {
            self.pong_texture.as_ref()
        } else {
            self.ping_texture.as_ref()
        }
    }

    fn compile_shader(&self, device: &Device, path: &Path) -> Result<RenderPipeline, String> {
        self.compile_shader_inner(device, path)
    }

    fn compile_shader_inner(&self, device: &Device, path: &Path) -> Result<RenderPipeline, String> {
        let source = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read shader file: {e}"))?;
        let label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("custom_shader");
        create_postprocess_pipeline(device, &self.pp_layout, self.format, &source, label)
    }

    fn create_pp_texture(&self, device: &Device, label: &str) -> Texture {
        device.create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d {
                width: self.width.max(1),
                height: self.height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: self.format,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }
}
