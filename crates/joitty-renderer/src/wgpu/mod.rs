//! wgpu-based GPU renderer for Joitty.
//!
//! Renders the terminal grid offscreen, then provides the pixel buffer
//! for blitting onto a GTK4 DrawingArea via Cairo.

pub mod atlas;
pub mod grid;
pub mod images;
pub mod pipeline;
pub mod postprocess;
pub mod shaper;

use std::path::Path;
use std::time::Instant;

use tracing::info;
use wgpu::util::DeviceExt;
use wgpu::*;

use joitty_terminal::Terminal;

use crate::{resolve_color, CellMetrics, Theme};

use atlas::GlyphAtlas;
use images::ImageCache;
use pipeline::*;
use postprocess::PostProcessor;
use shaper::TextShaper;

/// The wgpu GPU renderer.
pub struct WgpuRenderer {
    device: Device,
    queue: Queue,
    // Offscreen render target.
    render_texture: Texture,
    render_view: TextureView,
    staging_buffer: Buffer,
    // Pipelines.
    bg_pipeline: RenderPipeline,
    text_pipeline: RenderPipeline,
    image_pipeline: RenderPipeline,
    // Bind groups and layouts.
    _uniform_layout: BindGroupLayout,
    texture_layout: BindGroupLayout,
    uniform_buffer: Buffer,
    uniform_bind_group: BindGroup,
    // Vertex buffer (shared unit quad).
    vertex_buffer: Buffer,
    // Atlas.
    atlas: GlyphAtlas,
    atlas_texture: Texture,
    atlas_bind_group: BindGroup,
    atlas_sampler: Sampler,
    // Images.
    image_cache: ImageCache,
    image_sampler: Sampler,
    // Text shaper.
    shaper: TextShaper,
    // Post-processing.
    post_processor: PostProcessor,
    // State.
    width: u32,
    height: u32,
    format: TextureFormat,
    start_time: Instant,
    frame_count: u32,
    /// CPU readback buffer.
    readback: Vec<u8>,
    /// Reusable frame data (avoids per-frame vec allocations).
    frame_data: grid::FrameData,
    /// Reusable GPU instance buffers (avoids per-frame GPU buffer allocations).
    bg_gpu_buffer: Option<Buffer>,
    bg_gpu_capacity: usize,
    text_gpu_buffer: Option<Buffer>,
    text_gpu_capacity: usize,
    ul_gpu_buffer: Option<Buffer>,
    ul_gpu_capacity: usize,
    overlay_gpu_buffer: Option<Buffer>,
    overlay_gpu_capacity: usize,
    /// Last rendered content generation (for skipping unchanged frames).
    last_generation: u64,
    /// Whether the last render was skipped (readback still valid).
    has_cached_frame: bool,
    /// Last cursor visibility state (for blink invalidation).
    last_cursor_visible: bool,
}

impl WgpuRenderer {
    /// Create a new wgpu renderer with the given initial size.
    pub fn new(width: u32, height: u32, metrics: &CellMetrics) -> Result<Self, anyhow::Error> {
        let instance = Instance::new(&InstanceDescriptor {
            backends: Backends::VULKAN | Backends::GL,
            ..Default::default()
        });

        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| anyhow::anyhow!("no suitable GPU adapter found"))?;

        info!(
            adapter = adapter.get_info().name,
            backend = ?adapter.get_info().backend,
            "wgpu adapter selected"
        );

        let (device, queue) = pollster::block_on(adapter.request_device(
            &DeviceDescriptor {
                label: Some("joitty_device"),
                required_features: Features::empty(),
                required_limits: Limits::default(),
                memory_hints: MemoryHints::Performance,
            },
            None,
        ))?;

        // Use Rgba8Unorm (not Srgb) because our colors from resolve_color()
        // are already in sRGB space. Using Rgba8UnormSrgb would double-encode
        // gamma, making everything look washed out / too bright.
        let format = TextureFormat::Rgba8Unorm;
        let w = width.max(1);
        let h = height.max(1);

        // Offscreen render target.
        let render_texture = Self::create_render_texture(&device, w, h, format);
        let render_view = render_texture.create_view(&TextureViewDescriptor::default());

        // Staging buffer for CPU readback.
        let bytes_per_row = Self::padded_bytes_per_row(w);
        let staging_size = (bytes_per_row * h) as u64;
        let staging_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("staging_buffer"),
            size: staging_size,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        // Uniform buffer.
        let uniform_layout = create_uniform_bind_group_layout(&device);
        let uniform_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("uniform_buffer"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("uniform_bind_group"),
            layout: &uniform_layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        // Texture bind group layout (for atlas and images).
        let texture_layout = create_texture_bind_group_layout(&device);

        // Pipelines.
        let bg_pipeline = create_bg_pipeline(&device, &uniform_layout, format);
        let text_pipeline = create_text_pipeline(&device, &uniform_layout, &texture_layout, format);
        let image_pipeline =
            create_image_pipeline(&device, &uniform_layout, &texture_layout, format);

        // Vertex buffer (unit quad, shared by all pipelines).
        let vertex_buffer = device.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("vertex_buffer"),
            contents: bytemuck::cast_slice(QUAD_VERTICES),
            usage: BufferUsages::VERTEX,
        });

        // Atlas.
        let font_size_px = metrics.font_size as f32 * 96.0 / 72.0; // pt to px at 96 DPI
        let glyph_atlas = GlyphAtlas::new(
            font_size_px,
            metrics.cell_width as f32,
            metrics.cell_height as f32,
            metrics.baseline as f32,
        );

        let atlas_size = glyph_atlas.size();
        let atlas_texture = device.create_texture(&TextureDescriptor {
            label: Some("glyph_atlas"),
            size: Extent3d {
                width: atlas_size,
                height: atlas_size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let atlas_sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("atlas_sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let atlas_view = atlas_texture.create_view(&TextureViewDescriptor::default());
        let atlas_bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("atlas_bind_group"),
            layout: &texture_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&atlas_view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&atlas_sampler),
                },
            ],
        });

        // Text shaper.
        let shaper = TextShaper::new(font_size_px);

        // Image cache.
        let image_cache = ImageCache::default();
        let image_sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("image_sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });

        // Post-processor.
        let pp_layout = create_postprocess_bind_group_layout(&device);
        let post_processor = PostProcessor::new(&device, pp_layout, format);

        Ok(Self {
            device,
            queue,
            render_texture,
            render_view,
            staging_buffer,
            bg_pipeline,
            text_pipeline,
            image_pipeline,
            _uniform_layout: uniform_layout,
            texture_layout,
            uniform_buffer,
            uniform_bind_group,
            vertex_buffer,
            atlas: glyph_atlas,
            atlas_texture,
            atlas_bind_group,
            atlas_sampler,
            image_cache,
            image_sampler,
            shaper,
            post_processor,
            width: w,
            height: h,
            format,
            start_time: Instant::now(),
            frame_count: 0,
            readback: vec![0u8; (w * h * 4) as usize],
            frame_data: grid::FrameData::default(),
            bg_gpu_buffer: None,
            bg_gpu_capacity: 0,
            text_gpu_buffer: None,
            text_gpu_capacity: 0,
            ul_gpu_buffer: None,
            ul_gpu_capacity: 0,
            overlay_gpu_buffer: None,
            overlay_gpu_capacity: 0,
            last_generation: u64::MAX, // Force first render.
            has_cached_frame: false,
            last_cursor_visible: true,
        })
    }

    /// Load fonts into the glyph atlas and text shaper from resolved font paths.
    pub fn load_fonts(
        &mut self,
        fonts: &joitty_font::FontSet,
        features: &[String],
        variations: &[String],
    ) {
        // Load into atlas.
        self.atlas
            .load_font(&fonts.regular.path, fonts.regular.face_index, false, false);
        if let Some(ref bold) = fonts.bold {
            self.atlas
                .load_font(&bold.path, bold.face_index, true, false);
        }
        if let Some(ref italic) = fonts.italic {
            self.atlas
                .load_font(&italic.path, italic.face_index, false, true);
        }
        if let Some(ref bold_italic) = fonts.bold_italic {
            self.atlas
                .load_font(&bold_italic.path, bold_italic.face_index, true, true);
        }
        self.atlas.precache_ascii();
        self.upload_atlas();

        // Load into shaper.
        self.shaper
            .load_font(&fonts.regular.path, fonts.regular.face_index, false, false);
        if let Some(ref bold) = fonts.bold {
            self.shaper
                .load_font(&bold.path, bold.face_index, true, false);
        }
        if let Some(ref italic) = fonts.italic {
            self.shaper
                .load_font(&italic.path, italic.face_index, false, true);
        }
        if let Some(ref bold_italic) = fonts.bold_italic {
            self.shaper
                .load_font(&bold_italic.path, bold_italic.face_index, true, true);
        }
        self.shaper.set_features(features);

        // Parse and apply font variations.
        if !variations.is_empty() {
            let parsed: Vec<(String, f32)> = variations
                .iter()
                .filter_map(|s| {
                    let (tag, val) = s.split_once('=')?;
                    let val: f32 = val.parse().ok()?;
                    Some((tag.to_string(), val))
                })
                .collect();
            self.atlas.set_variations(parsed);
            self.shaper.set_variations(variations);
        }
    }

    /// Load fallback fonts for codepoint_map entries (e.g., Nerd Font symbols).
    /// Resolves each unique family name via fontconfig and adds it as a fallback.
    pub fn load_codepoint_fonts(
        &mut self,
        codepoint_map: &[joitty_font::CodepointMapEntry],
        discovery: &joitty_font::FontDiscovery,
    ) {
        let mut loaded_families = std::collections::HashSet::new();
        for entry in codepoint_map {
            if loaded_families.contains(&entry.family) {
                continue;
            }
            // Resolve the font by its configured family name via fontconfig.
            let font_config = joitty_font::FontConfig {
                family: entry.family.clone(),
                ..Default::default()
            };
            match discovery.resolve_fonts(&font_config) {
                Ok(font_set) => {
                    info!(
                        family = %entry.family,
                        path = %font_set.regular.path,
                        face_index = font_set.regular.face_index,
                        "resolved codepoint_map font"
                    );
                    self.atlas
                        .load_fallback_font(&font_set.regular.path, font_set.regular.face_index);
                    loaded_families.insert(entry.family.clone());
                }
                Err(e) => {
                    tracing::warn!(
                        family = %entry.family,
                        error = %e,
                        "failed to resolve codepoint_map font"
                    );
                }
            }
        }
        if !loaded_families.is_empty() {
            info!(
                count = loaded_families.len(),
                "loaded codepoint_map fallback fonts"
            );
        }

        // Register codepoint override ranges so the atlas and shaper prefer
        // fallback fonts for these characters instead of the primary font.
        let overrides: Vec<(u32, u32)> = codepoint_map.iter().map(|e| e.range).collect();
        self.atlas.set_codepoint_overrides(overrides.clone());
        self.shaper.set_codepoint_overrides(overrides);
    }

    /// Load custom post-processing shaders.
    pub fn load_shaders(&mut self, paths: &[String]) {
        self.post_processor.load_shaders(&self.device, paths);
        if self.post_processor.has_passes() {
            self.post_processor
                .resize(&self.device, self.width, self.height);
        }
    }

    /// Hot-reload a shader file.
    pub fn reload_shader(&mut self, path: &Path) {
        self.post_processor.reload_shader(&self.device, path);
    }

    /// Resize the offscreen render target.
    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if w == self.width && h == self.height {
            return;
        }
        self.width = w;
        self.height = h;

        self.render_texture = Self::create_render_texture(&self.device, w, h, self.format);
        self.render_view = self
            .render_texture
            .create_view(&TextureViewDescriptor::default());

        let bytes_per_row = Self::padded_bytes_per_row(w);
        let staging_size = (bytes_per_row * h) as u64;
        self.staging_buffer = self.device.create_buffer(&BufferDescriptor {
            label: Some("staging_buffer"),
            size: staging_size,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        self.readback = vec![0u8; (w * h * 4) as usize];
        self.has_cached_frame = false;

        if self.post_processor.has_passes() {
            self.post_processor.resize(&self.device, w, h);
        }
    }

    /// Update cell metrics (rebuilds the atlas if font size changed).
    pub fn update_metrics(&mut self, metrics: &CellMetrics) {
        let font_size_px = metrics.font_size as f32 * 96.0 / 72.0;
        self.atlas.update_metrics(
            font_size_px,
            metrics.cell_width as f32,
            metrics.cell_height as f32,
            metrics.baseline as f32,
        );
        self.shaper.set_font_size(font_size_px);
    }

    /// Rebuild the font atlas (e.g., after font change).
    pub fn invalidate_font(&mut self) {
        self.atlas.rebuild();
        self.shaper.clear_cache();
    }

    /// Render the terminal to the offscreen buffer and return the RGBA pixel data.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        terminal: &Terminal,
        metrics: &CellMetrics,
        theme: Option<&Theme>,
        minimum_contrast: Option<f64>,
        selection: Option<&joitty_terminal::Selection>,
        search_matches: &[(usize, u16, u16)],
        search_current: usize,
        search_active: bool,
        cursor_at_prompt: bool,
        vi_active: bool,
        vi_cursor_row: usize,
        vi_cursor_col: u16,
        scroll_pixel_offset: f64,
        bell_flash: f64,
        padding: f64,
        cursor_visible: bool,
        opacity: f64,
    ) -> &[u8] {
        let current_gen = terminal.content_generation();
        let has_animations = terminal.has_active_animations();
        let has_overlays = bell_flash > 0.0 || search_active || vi_active || selection.is_some();
        let has_pp = self.post_processor.has_passes();
        let cursor_changed = cursor_visible != self.last_cursor_visible;

        // Skip rendering if nothing changed.
        if self.has_cached_frame
            && current_gen == self.last_generation
            && !has_animations
            && !has_overlays
            && !has_pp
            && !cursor_changed
        {
            return &self.readback;
        }
        self.last_generation = current_gen;
        self.last_cursor_visible = cursor_visible;
        self.has_cached_frame = true;

        let time = self.start_time.elapsed().as_secs_f32();
        self.frame_count += 1;

        let cell_w = metrics.cell_width as f32;
        let cell_h = metrics.cell_height as f32;
        let baseline = metrics.baseline as f32;

        // Build frame data from terminal state (reuses vecs).
        let pad = padding as f32;
        grid::build_frame(
            terminal,
            &mut self.atlas,
            &mut self.shaper,
            cell_w,
            cell_h,
            baseline,
            theme,
            minimum_contrast,
            selection,
            search_matches,
            search_current,
            search_active,
            cursor_at_prompt,
            vi_active,
            vi_cursor_row,
            vi_cursor_col,
            scroll_pixel_offset,
            bell_flash,
            pad,
            pad,
            cursor_visible,
            &mut self.frame_data,
        );

        // Upload atlas if dirty.
        if self.atlas.is_dirty() {
            self.upload_atlas();
        }

        // Sync image textures.
        self.image_cache.sync(
            terminal,
            &self.device,
            &self.queue,
            &self.texture_layout,
            &self.image_sampler,
        );

        // Update uniforms.
        let uniforms = Uniforms::ortho(
            self.width as f32,
            self.height as f32,
            cell_w,
            cell_h,
            terminal.cols() as u32,
            terminal.rows() as u32,
            time,
            scroll_pixel_offset as f32,
        );
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        // Determine render target.
        let use_pp = self.post_processor.has_passes();
        let target_view = if use_pp {
            self.post_processor
                .input_view()
                .unwrap_or(&self.render_view)
        } else {
            &self.render_view
        };

        // Update reusable GPU buffers with this frame's data.
        Self::update_instance_buffer(
            &self.device,
            &self.queue,
            "bg_instances",
            &self.frame_data.bg_instances,
            &mut self.bg_gpu_buffer,
            &mut self.bg_gpu_capacity,
        );
        Self::update_instance_buffer(
            &self.device,
            &self.queue,
            "text_instances",
            &self.frame_data.text_instances,
            &mut self.text_gpu_buffer,
            &mut self.text_gpu_capacity,
        );
        Self::update_instance_buffer(
            &self.device,
            &self.queue,
            "ul_instances",
            &self.frame_data.underline_instances,
            &mut self.ul_gpu_buffer,
            &mut self.ul_gpu_capacity,
        );
        Self::update_instance_buffer(
            &self.device,
            &self.queue,
            "overlay_instances",
            &self.frame_data.overlay_instances,
            &mut self.overlay_gpu_buffer,
            &mut self.overlay_gpu_capacity,
        );

        // Image instances (placements + Unicode placeholders).
        let mut image_draws = self
            .image_cache
            .build_instances(terminal, cell_w, cell_h, pad, pad);
        let placeholder_draws = self
            .image_cache
            .build_placeholder_instances(terminal, cell_w, cell_h, pad, pad);
        image_draws.extend(placeholder_draws);

        // Background clear color.
        let dyn_bg = terminal.default_background();
        let (bg_r, bg_g, bg_b) =
            resolve_color(&joitty_terminal::Color::Default, false, dyn_bg, theme);

        // Encode render pass.
        let mut encoder = self
            .device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("render_encoder"),
            });

        {
            let mut rpass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("main_pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(wgpu::Color {
                            r: bg_r * opacity,
                            g: bg_g * opacity,
                            b: bg_b * opacity,
                            a: opacity,
                        }),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });

            // Background pass.
            if !self.frame_data.bg_instances.is_empty() {
                if let Some(ref buf) = self.bg_gpu_buffer {
                    rpass.set_pipeline(&self.bg_pipeline);
                    rpass.set_bind_group(0, &self.uniform_bind_group, &[]);
                    rpass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                    rpass.set_vertex_buffer(1, buf.slice(..));
                    rpass.draw(0..6, 0..self.frame_data.bg_instances.len() as u32);
                }
            }

            // Text pass.
            if !self.frame_data.text_instances.is_empty() {
                if let Some(ref buf) = self.text_gpu_buffer {
                    rpass.set_pipeline(&self.text_pipeline);
                    rpass.set_bind_group(0, &self.uniform_bind_group, &[]);
                    rpass.set_bind_group(1, &self.atlas_bind_group, &[]);
                    rpass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                    rpass.set_vertex_buffer(1, buf.slice(..));
                    rpass.draw(0..6, 0..self.frame_data.text_instances.len() as u32);
                }
            }

            // Image pass.
            for (image_id, instance) in &image_draws {
                if let Some(bind_group) = self.image_cache.bind_group(*image_id) {
                    let img_buf = self.device.create_buffer_init(&util::BufferInitDescriptor {
                        label: Some("image_instance"),
                        contents: bytemuck::bytes_of(instance),
                        usage: BufferUsages::VERTEX,
                    });
                    rpass.set_pipeline(&self.image_pipeline);
                    rpass.set_bind_group(0, &self.uniform_bind_group, &[]);
                    rpass.set_bind_group(1, bind_group, &[]);
                    rpass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                    rpass.set_vertex_buffer(1, img_buf.slice(..));
                    rpass.draw(0..6, 0..1);
                }
            }

            // Underlines and decorations.
            if !self.frame_data.underline_instances.is_empty() {
                if let Some(ref buf) = self.ul_gpu_buffer {
                    rpass.set_pipeline(&self.bg_pipeline);
                    rpass.set_bind_group(0, &self.uniform_bind_group, &[]);
                    rpass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                    rpass.set_vertex_buffer(1, buf.slice(..));
                    rpass.draw(0..6, 0..self.frame_data.underline_instances.len() as u32);
                }
            }

            // Overlays (cursor, selection, search, vi, bell).
            if !self.frame_data.overlay_instances.is_empty() {
                if let Some(ref buf) = self.overlay_gpu_buffer {
                    rpass.set_pipeline(&self.bg_pipeline);
                    rpass.set_bind_group(0, &self.uniform_bind_group, &[]);
                    rpass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
                    rpass.set_vertex_buffer(1, buf.slice(..));
                    rpass.draw(0..6, 0..self.frame_data.overlay_instances.len() as u32);
                }
            }
        }

        // Post-processing.
        if use_pp {
            let cursor = terminal.cursor();
            let pp_uniforms = PostProcessUniforms {
                resolution: [self.width as f32, self.height as f32],
                time,
                frame: self.frame_count,
                cursor_pos: [cursor.col as f32 * cell_w, cursor.row as f32 * cell_h],
                cell_size: [cell_w, cell_h],
            };
            self.post_processor
                .apply(&mut encoder, &self.queue, target_view, &pp_uniforms);
        }

        // Copy render result to staging buffer for CPU readback.
        let bytes_per_row = Self::padded_bytes_per_row(self.width);
        let readback_texture = if use_pp {
            self.post_processor
                .output_texture()
                .unwrap_or(&self.render_texture)
        } else {
            &self.render_texture
        };

        encoder.copy_texture_to_buffer(
            TexelCopyTextureInfo {
                texture: readback_texture,
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            TexelCopyBufferInfo {
                buffer: &self.staging_buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );

        self.queue.submit(std::iter::once(encoder.finish()));

        // Map staging buffer and read back pixels.
        let buffer_slice = self.staging_buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer_slice.map_async(MapMode::Read, move |result| {
            tx.send(result).ok();
        });
        self.device.poll(Maintain::Wait);

        if let Ok(Ok(())) = rx.recv() {
            let data = buffer_slice.get_mapped_range();
            // Copy from padded GPU rows to tightly-packed output buffer.
            let row_bytes = (self.width * 4) as usize;
            let padded_row = bytes_per_row as usize;
            for y in 0..self.height as usize {
                let src = &data[y * padded_row..y * padded_row + row_bytes];
                let dst = &mut self.readback[y * row_bytes..(y + 1) * row_bytes];
                dst.copy_from_slice(src);
            }
            drop(data);
            self.staging_buffer.unmap();
        }

        &self.readback
    }

    /// Get the current render width.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Get the current render height.
    pub fn height(&self) -> u32 {
        self.height
    }

    fn upload_atlas(&mut self) {
        let size = self.atlas.size();
        self.queue.write_texture(
            TexelCopyTextureInfo {
                texture: &self.atlas_texture,
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            self.atlas.pixels(),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size),
                rows_per_image: Some(size),
            },
            Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
        );
        self.atlas.mark_clean();

        // Rebuild the atlas bind group (texture view might have changed).
        let view = self
            .atlas_texture
            .create_view(&TextureViewDescriptor::default());
        self.atlas_bind_group = self.device.create_bind_group(&BindGroupDescriptor {
            label: Some("atlas_bind_group"),
            layout: &self.texture_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&self.atlas_sampler),
                },
            ],
        });
    }

    /// Update a reusable GPU buffer. If the current buffer is large enough,
    /// write data into it; otherwise allocate a new one with extra headroom.
    fn update_instance_buffer<T: bytemuck::Pod>(
        device: &Device,
        queue: &Queue,
        label: &str,
        data: &[T],
        buffer: &mut Option<Buffer>,
        capacity: &mut usize,
    ) {
        if data.is_empty() {
            return;
        }
        let bytes = bytemuck::cast_slice::<T, u8>(data);
        let needed = data.len();
        if needed > *capacity || buffer.is_none() {
            // Allocate with 50% headroom to reduce future reallocations.
            let new_cap = needed + needed / 2;
            let buf_size = (new_cap * std::mem::size_of::<T>()) as u64;
            *buffer = Some(device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size: buf_size,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            *capacity = new_cap;
        }
        if let Some(ref buf) = buffer {
            queue.write_buffer(buf, 0, bytes);
        }
    }

    fn create_render_texture(
        device: &Device,
        width: u32,
        height: u32,
        format: TextureFormat,
    ) -> Texture {
        device.create_texture(&TextureDescriptor {
            label: Some("render_texture"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::COPY_SRC
                | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    }

    /// Calculate the padded bytes per row (wgpu requires 256-byte alignment).
    fn padded_bytes_per_row(width: u32) -> u32 {
        let unpadded = width * 4;
        let align = COPY_BYTES_PER_ROW_ALIGNMENT;
        unpadded.div_ceil(align) * align
    }
}
