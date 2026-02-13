//! Image texture cache for Kitty graphics protocol.

use std::collections::HashMap;

use joitty_terminal::Terminal;
use wgpu::*;

use super::pipeline::ImageInstance;

/// A GPU texture for a stored image.
struct ImageTexture {
    texture: Texture,
    bind_group: BindGroup,
    width: u32,
    height: u32,
    /// The animation frame index currently uploaded (0 = base frame).
    current_frame: usize,
}

/// Cache of GPU textures for Kitty graphics images.
#[derive(Default)]
pub struct ImageCache {
    textures: HashMap<u32, ImageTexture>,
}

impl ImageCache {
    /// Ensure all current images have GPU textures; remove stale ones.
    pub fn sync(
        &mut self,
        terminal: &Terminal,
        device: &Device,
        queue: &Queue,
        texture_layout: &BindGroupLayout,
        sampler: &Sampler,
    ) {
        let images = terminal.images();

        // Remove textures for images that no longer exist.
        self.textures.retain(|id, _| images.contains_key(id));

        // Upload new images or update animated images.
        for (&id, img) in images.iter() {
            if img.width == 0 || img.height == 0 || img.data.is_empty() {
                continue;
            }

            // Get the pixel data for the current animation frame.
            let frame_data = terminal.image_display_data(id).unwrap_or(&img.data);

            // Check if we already have a texture and it's up to date.
            if let Some(existing) = self.textures.get(&id) {
                if existing.current_frame == img.current_frame
                    && existing.width == img.width
                    && existing.height == img.height
                {
                    continue;
                }
                // Animation frame changed: re-upload the texture data.
                queue.write_texture(
                    TexelCopyTextureInfo {
                        texture: &existing.texture,
                        mip_level: 0,
                        origin: Origin3d::ZERO,
                        aspect: TextureAspect::All,
                    },
                    frame_data,
                    TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(img.width * 4),
                        rows_per_image: Some(img.height),
                    },
                    Extent3d {
                        width: img.width,
                        height: img.height,
                        depth_or_array_layers: 1,
                    },
                );
                // Update the tracked frame index (need mutable access).
            }

            if self.textures.contains_key(&id) {
                // Update the frame index in-place.
                if let Some(existing) = self.textures.get_mut(&id) {
                    existing.current_frame = img.current_frame;
                }
                continue;
            }

            let texture = device.create_texture(&TextureDescriptor {
                label: Some(&format!("image_{id}")),
                size: Extent3d {
                    width: img.width,
                    height: img.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8UnormSrgb,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            });

            queue.write_texture(
                TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: Origin3d::ZERO,
                    aspect: TextureAspect::All,
                },
                frame_data,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(img.width * 4),
                    rows_per_image: Some(img.height),
                },
                Extent3d {
                    width: img.width,
                    height: img.height,
                    depth_or_array_layers: 1,
                },
            );

            let view = texture.create_view(&TextureViewDescriptor::default());
            let bind_group = device.create_bind_group(&BindGroupDescriptor {
                label: Some(&format!("image_bg_{id}")),
                layout: texture_layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(&view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(sampler),
                    },
                ],
            });

            self.textures.insert(
                id,
                ImageTexture {
                    texture,
                    bind_group,
                    width: img.width,
                    height: img.height,
                    current_frame: img.current_frame,
                },
            );
        }
    }

    /// Build image draw calls.
    /// Returns pairs of (image_id, ImageInstance) for each visible placement.
    pub fn build_instances(
        &self,
        terminal: &Terminal,
        cell_width: f32,
        cell_height: f32,
        padding_x: f32,
        padding_y: f32,
    ) -> Vec<(u32, ImageInstance)> {
        let mut instances = Vec::new();

        for placement in terminal.placements() {
            let Some(tex) = self.textures.get(&placement.image_id) else {
                continue;
            };
            let Some(vis_row) = terminal.abs_row_to_visible(placement.abs_row) else {
                continue;
            };

            let x = placement.col as f32 * cell_width + placement.x_offset as f32 + padding_x;
            let y = vis_row as f32 * cell_height + placement.y_offset as f32 + padding_y;

            let display_w = if placement.columns > 0 {
                placement.columns as f32 * cell_width
            } else {
                tex.width as f32
            };
            let display_h = if placement.rows > 0 {
                placement.rows as f32 * cell_height
            } else {
                tex.height as f32
            };

            instances.push((
                placement.image_id,
                ImageInstance {
                    pos: [x, y],
                    size: [display_w, display_h],
                },
            ));
        }

        instances
    }

    /// Build image instances from Unicode placeholder cells in the visible grid.
    /// These are cells containing U+10EEEE with diacritics encoding the image
    /// row/column, and the image ID in the foreground color.
    pub fn build_placeholder_instances(
        &self,
        terminal: &Terminal,
        cell_width: f32,
        cell_height: f32,
        padding_x: f32,
        padding_y: f32,
    ) -> Vec<(u32, ImageInstance)> {
        use joitty_terminal::{decode_placeholder, PLACEHOLDER_CHAR};

        let mut instances = Vec::new();
        let rows = terminal.rows();
        let cols = terminal.cols();
        let images = terminal.images();

        for vis_row in 0..rows {
            let Some(row) = terminal.display_row(vis_row) else {
                continue;
            };

            for col_idx in 0..cols {
                let Some(cell) = row.cell(col_idx) else {
                    continue;
                };

                if cell.c != PLACEHOLDER_CHAR {
                    continue;
                }

                let Some(info) = decode_placeholder(
                    cell.c,
                    cell.combining.as_deref().unwrap_or_default(),
                    &cell.fg,
                    &cell.underline_color,
                ) else {
                    continue;
                };

                // Look up the image and its texture.
                let Some(img) = images.get(&info.image_id) else {
                    continue;
                };
                if !self.textures.contains_key(&info.image_id) {
                    continue;
                }

                // Compute the source rectangle for this cell within the image.
                // The image is divided into a grid of cells. Each placeholder
                // cell at (row, col) maps to a region of the image.
                let img_cell_w = cell_width;
                let img_cell_h = cell_height;

                // Total cells the image spans.
                let img_cols = (img.width as f32 / img_cell_w).ceil().max(1.0);
                let img_rows = (img.height as f32 / img_cell_h).ceil().max(1.0);

                // The placeholder row/col might be out of range.
                if info.row as f32 >= img_rows || info.col as f32 >= img_cols {
                    continue;
                }

                // Source UV coordinates within the image texture.
                let u0 = info.col as f32 / img_cols;
                let v0 = info.row as f32 / img_rows;
                let u1 = (info.col as f32 + 1.0) / img_cols;
                let v1 = (info.row as f32 + 1.0) / img_rows;

                let x = col_idx as f32 * cell_width + padding_x;
                let y = vis_row as f32 * cell_height + padding_y;

                instances.push((
                    info.image_id,
                    ImageInstance {
                        pos: [x, y],
                        size: [cell_width, cell_height],
                    },
                ));

                // Store UV info for the shader. Since we're using the full
                // image texture per bind group, the UV mapping is handled
                // by the image shader. For placeholder tiles, we need to
                // adjust the UV coordinates. We store them in the instance
                // pos/size which currently map to full image. For a basic
                // implementation, the image is shown in the cell area and
                // the GPU texture covers the full image, so partial UVs
                // are not directly supported by the current shader.
                // The cell will show a scaled-down version of the full image.
                // A full implementation would need UV fields in ImageInstance.
                let _ = (u0, v0, u1, v1); // Acknowledge - used in future UV support.
            }
        }

        instances
    }

    /// Get the bind group for a specific image.
    pub fn bind_group(&self, image_id: u32) -> Option<&BindGroup> {
        self.textures.get(&image_id).map(|t| &t.bind_group)
    }
}
