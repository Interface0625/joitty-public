use joitty_vt::{
    KittyGraphicsAction, KittyGraphicsCommand, KittyGraphicsDelete, KittyGraphicsFormat,
    KittyGraphicsTransmission,
};

use crate::term::{Terminal, TerminalEvent};

/// A single animation frame.
#[derive(Debug, Clone)]
pub struct AnimationFrame {
    /// Decoded RGBA pixel data for this frame.
    pub data: Vec<u8>,
    /// Gap before the next frame in milliseconds (0 = use default).
    pub gap_ms: i32,
}

/// Animation state for an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationState {
    /// Animation is stopped.
    Stopped,
    /// Loading mode: wait at last frame for new frames.
    Loading,
    /// Normal looping animation.
    Playing,
}

/// A stored image in the Kitty graphics image store.
#[derive(Debug, Clone)]
pub struct StoredImage {
    /// Decoded RGBA pixel data (base frame / frame 1).
    pub data: Vec<u8>,
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Animation frames (frame 2, 3, ...). Frame 1 is `data` above.
    pub frames: Vec<AnimationFrame>,
    /// Current animation state.
    pub anim_state: AnimationState,
    /// Current frame index being displayed (0 = base frame).
    pub current_frame: usize,
    /// Loop count: 0 = not set, 1 = infinite, n = loop n-1 times.
    pub loop_count: u32,
    /// Number of loops completed so far.
    pub loops_done: u32,
    /// Time (in milliseconds since epoch or monotonic) when the current frame was shown.
    pub frame_start_ms: u64,
}

/// A placed image on the terminal grid.
#[derive(Debug, Clone)]
pub struct ImagePlacement {
    /// Image ID in the store.
    pub image_id: u32,
    /// Placement ID (0 = anonymous).
    pub placement_id: u32,
    /// Absolute row where the image is placed (top-left).
    pub abs_row: usize,
    /// Column where the image is placed (top-left).
    pub col: u16,
    /// Display width in columns.
    pub columns: u32,
    /// Display height in rows.
    pub rows: u32,
    /// X offset within the starting cell.
    pub x_offset: u32,
    /// Y offset within the starting cell.
    pub y_offset: u32,
    /// Z-index for layering.
    pub z_index: i32,
}

/// Decode a PNG byte buffer into (width, height, RGBA pixels).
pub(crate) fn decode_png_to_rgba(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let decoder = png::Decoder::new(std::io::Cursor::new(data));
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let width = info.width;
    let height = info.height;
    let color_type = info.color_type;
    let bit_depth = info.bit_depth;

    if bit_depth != png::BitDepth::Eight {
        return None;
    }

    let mut buf = vec![0u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..frame.buffer_size()];

    let rgba = match color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((width * height * 4) as usize);
            for chunk in bytes.chunks(3) {
                out.push(chunk[0]);
                out.push(chunk[1]);
                out.push(chunk[2]);
                out.push(255);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((width * height * 4) as usize);
            for chunk in bytes.chunks(2) {
                out.push(chunk[0]);
                out.push(chunk[0]);
                out.push(chunk[0]);
                out.push(chunk[1]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((width * height * 4) as usize);
            for &g in bytes {
                out.push(g);
                out.push(g);
                out.push(g);
                out.push(255);
            }
            out
        }
        png::ColorType::Indexed => {
            // Palette-based PNG: decode via the reader's output_color_type.
            // The png crate can expand indexed to RGB/RGBA via transformations,
            // but with default settings it outputs raw indexed bytes.
            // For simplicity, return None for indexed PNGs (rare in Kitty protocol).
            return None;
        }
    };

    Some((width, height, rgba))
}

impl Terminal {
    /// Handle a Kitty graphics protocol command.
    pub(crate) fn handle_kitty_graphics(&mut self, cmd: &KittyGraphicsCommand) {
        match cmd.action {
            KittyGraphicsAction::Query => {
                // Respond with OK to indicate support.
                if cmd.quiet < 2 {
                    let id = if cmd.id > 0 { cmd.id } else { 0 };
                    let resp = format!("\x1b_Gi={};OK\x1b\\", id);
                    self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                }
            }
            KittyGraphicsAction::Transmit | KittyGraphicsAction::TransmitAndDisplay => {
                // Determine image ID. For multi-chunk streams with i=0,
                // assign an ID on the first chunk and reuse it for subsequent chunks.
                let id = if cmd.id > 0 {
                    // Explicit ID from client.
                    self.current_stream_id = 0;
                    cmd.id
                } else if self.current_stream_id > 0 {
                    // Continuation of an existing anonymous stream.
                    self.current_stream_id
                } else {
                    // First chunk of a new anonymous stream — assign an ID.
                    let id = self.next_image_id;
                    self.next_image_id += 1;
                    id
                };

                // Accumulate payload chunks.
                // The first chunk carries the real metadata (format, dimensions, etc.).
                // Continuation chunks may have wrong defaults, so we store the first
                // chunk's full command and only append payload from later chunks.
                //
                // Each chunk's payload is independently base64-encoded, so for direct
                // transmissions we decode each chunk immediately and accumulate raw bytes.
                let decoded_chunk = if cmd.transmission == KittyGraphicsTransmission::Direct
                    || self.current_stream_id > 0
                {
                    use base64::Engine;
                    base64::engine::general_purpose::STANDARD
                        .decode(&cmd.payload)
                        .unwrap_or_default()
                } else {
                    // For file/shm transmissions (single-chunk), keep raw payload
                    // for path decoding later.
                    cmd.payload.clone()
                };
                let entry = self.image_chunks.entry(id).or_insert_with(|| {
                    // Clone metadata only (clear the payload to avoid copying bulk data).
                    let mut meta = cmd.clone();
                    meta.payload.clear();
                    (meta, Vec::new())
                });
                entry.1.extend_from_slice(&decoded_chunk);

                if cmd.more_chunks {
                    // Remember the ID for continuation chunks.
                    self.current_stream_id = id;
                    // More data coming; send OK if not quiet.
                    if cmd.quiet < 1 {
                        let resp = format!("\x1b_Gi={};OK\x1b\\", id);
                        self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                    }
                    return;
                }

                // Stream finished.
                self.current_stream_id = 0;

                // All chunks received. Use the first chunk's metadata for decoding.
                let (first_cmd, raw_data) = self.image_chunks.remove(&id).unwrap_or_else(|| {
                    let mut meta = cmd.clone();
                    meta.payload.clear();
                    (meta, Vec::new())
                });
                // Use the first chunk's metadata (format, dimensions, transmission, action).
                let cmd = &first_cmd;

                // For direct transmissions, raw_data is already decoded from base64
                // (each chunk was decoded individually above).
                // For file/shm transmissions, we still need to decode the path.
                let raw_data = match cmd.transmission {
                    KittyGraphicsTransmission::Direct => Some(raw_data),
                    KittyGraphicsTransmission::File | KittyGraphicsTransmission::TempFile => {
                        use base64::Engine;
                        base64::engine::general_purpose::STANDARD
                            .decode(&raw_data)
                            .ok()
                            .and_then(|path_bytes| String::from_utf8(path_bytes).ok())
                            .and_then(|path| {
                                // Reject paths with directory traversal components.
                                let p = std::path::Path::new(&path);
                                if p.components()
                                    .any(|c| matches!(c, std::path::Component::ParentDir))
                                {
                                    tracing::warn!(
                                        "kitty graphics: rejected file path with '..' component"
                                    );
                                    return None;
                                }
                                // Only allow absolute paths or paths under /tmp.
                                if !p.is_absolute() {
                                    tracing::warn!(
                                        "kitty graphics: rejected non-absolute file path"
                                    );
                                    return None;
                                }
                                std::fs::read(p).ok()
                            })
                    }
                    KittyGraphicsTransmission::SharedMemory => {
                        use base64::Engine;
                        base64::engine::general_purpose::STANDARD
                            .decode(&raw_data)
                            .ok()
                            .and_then(|name_bytes| String::from_utf8(name_bytes).ok())
                            .and_then(|name| {
                                // Reject names containing path separators or traversal.
                                if name.contains('/') || name.contains('\\') || name.contains("..")
                                {
                                    tracing::warn!(
                                        "kitty graphics: rejected shm name with path components"
                                    );
                                    return None;
                                }
                                let path = format!("/dev/shm/{}", name);
                                // Use O_NOFOLLOW to prevent symlink attacks.
                                use std::os::unix::fs::OpenOptionsExt;
                                let data = std::fs::OpenOptions::new()
                                    .read(true)
                                    .custom_flags(libc::O_NOFOLLOW)
                                    .open(&path)
                                    .and_then(|f| {
                                        use std::io::Read;
                                        let mut buf = Vec::new();
                                        let mut f = f;
                                        f.read_to_end(&mut buf)?;
                                        Ok(buf)
                                    })
                                    .ok();
                                // Only remove if it's a regular file (not a symlink).
                                if let Ok(meta) = std::fs::symlink_metadata(&path) {
                                    if meta.file_type().is_file() {
                                        let _ = std::fs::remove_file(&path);
                                    }
                                }
                                data
                            })
                    }
                };

                let Some(raw_data) = raw_data else {
                    if cmd.quiet < 2 {
                        let resp = format!("\x1b_Gi={};ENODATA:could not decode payload\x1b\\", id);
                        self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                    }
                    return;
                };

                // Convert to RGBA pixels.
                let (width, height, rgba) = match cmd.format {
                    KittyGraphicsFormat::Png => match decode_png_to_rgba(&raw_data) {
                        Some(result) => result,
                        None => {
                            if cmd.quiet < 2 {
                                let resp =
                                    format!("\x1b_Gi={};ENODATA:PNG decode failed\x1b\\", id);
                                self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                            }
                            return;
                        }
                    },
                    KittyGraphicsFormat::Rgba => {
                        let w = cmd.src_width;
                        let h = cmd.src_height;
                        if w == 0 || h == 0 || raw_data.len() != (w * h * 4) as usize {
                            if cmd.quiet < 2 {
                                let resp =
                                    format!("\x1b_Gi={};EINVAL:bad RGBA dimensions\x1b\\", id);
                                self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                            }
                            return;
                        }
                        (w, h, raw_data)
                    }
                    KittyGraphicsFormat::Rgb => {
                        let w = cmd.src_width;
                        let h = cmd.src_height;
                        if w == 0 || h == 0 || raw_data.len() != (w * h * 3) as usize {
                            if cmd.quiet < 2 {
                                let resp =
                                    format!("\x1b_Gi={};EINVAL:bad RGB dimensions\x1b\\", id);
                                self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                            }
                            return;
                        }
                        // Convert RGB to RGBA.
                        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
                        for chunk in raw_data.chunks(3) {
                            rgba.push(chunk[0]);
                            rgba.push(chunk[1]);
                            rgba.push(chunk[2]);
                            rgba.push(255);
                        }
                        (w, h, rgba)
                    }
                };

                // Store the image (with eviction if over limit).
                self.store_image(
                    id,
                    StoredImage {
                        data: rgba,
                        width,
                        height,
                        frames: Vec::new(),
                        anim_state: AnimationState::Stopped,
                        current_frame: 0,
                        loop_count: 0,
                        loops_done: 0,
                        frame_start_ms: 0,
                    },
                );

                // Place the image if this is TransmitAndDisplay.
                if cmd.action == KittyGraphicsAction::TransmitAndDisplay {
                    self.place_image(id, cmd);
                }

                if cmd.quiet < 1 {
                    let resp = format!("\x1b_Gi={};OK\x1b\\", id);
                    self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                }
            }
            KittyGraphicsAction::Display => {
                let id = cmd.id;
                if self.images.contains_key(&id) {
                    self.place_image(id, cmd);
                    if cmd.quiet < 1 {
                        let resp = format!("\x1b_Gi={};OK\x1b\\", id);
                        self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                    }
                } else if cmd.quiet < 2 {
                    let resp = format!("\x1b_Gi={};ENOENT:image not found\x1b\\", id);
                    self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                }
            }
            KittyGraphicsAction::Delete => {
                if let Some(ref delete) = cmd.delete {
                    match *delete {
                        KittyGraphicsDelete::All { free_data } => {
                            self.placements.clear();
                            if free_data {
                                self.images.clear();
                                self.image_storage_bytes = 0;
                                self.image_insertion_order.clear();
                            }
                        }
                        KittyGraphicsDelete::ById { id, free_data } => {
                            self.placements.retain(|p| p.image_id != id);
                            if free_data {
                                self.remove_image(id);
                            }
                        }
                        KittyGraphicsDelete::AtCursor { free_data } => {
                            let abs_row = self.grid.scrollback_len() + self.cursor.row as usize;
                            let col = self.cursor.col;
                            let mut deleted_ids = Vec::new();
                            self.placements.retain(|p| {
                                if p.abs_row == abs_row && p.col == col {
                                    if free_data {
                                        deleted_ids.push(p.image_id);
                                    }
                                    false
                                } else {
                                    true
                                }
                            });
                            if free_data {
                                for id in deleted_ids {
                                    // Only remove if no other placements reference it.
                                    if !self.placements.iter().any(|p| p.image_id == id) {
                                        self.remove_image(id);
                                    }
                                }
                            }
                        }
                        KittyGraphicsDelete::Column { free_data } => {
                            let col = self.cursor.col;
                            let mut deleted_ids = Vec::new();
                            self.placements.retain(|p| {
                                if p.col == col {
                                    if free_data {
                                        deleted_ids.push(p.image_id);
                                    }
                                    false
                                } else {
                                    true
                                }
                            });
                            if free_data {
                                for id in deleted_ids {
                                    if !self.placements.iter().any(|p| p.image_id == id) {
                                        self.remove_image(id);
                                    }
                                }
                            }
                        }
                        KittyGraphicsDelete::Row { free_data } => {
                            let abs_row = self.grid.scrollback_len() + self.cursor.row as usize;
                            let mut deleted_ids = Vec::new();
                            self.placements.retain(|p| {
                                if p.abs_row == abs_row {
                                    if free_data {
                                        deleted_ids.push(p.image_id);
                                    }
                                    false
                                } else {
                                    true
                                }
                            });
                            if free_data {
                                for id in deleted_ids {
                                    if !self.placements.iter().any(|p| p.image_id == id) {
                                        self.remove_image(id);
                                    }
                                }
                            }
                        }
                        KittyGraphicsDelete::ByZIndex { z, free_data } => {
                            let mut deleted_ids = Vec::new();
                            self.placements.retain(|p| {
                                if p.z_index == z {
                                    if free_data {
                                        deleted_ids.push(p.image_id);
                                    }
                                    false
                                } else {
                                    true
                                }
                            });
                            if free_data {
                                for id in deleted_ids {
                                    if !self.placements.iter().any(|p| p.image_id == id) {
                                        self.remove_image(id);
                                    }
                                }
                            }
                        }
                    }
                } else {
                    // No delete spec: delete all placements.
                    self.placements.clear();
                }
                if cmd.quiet < 1 {
                    let id = cmd.id;
                    let resp = format!("\x1b_Gi={};OK\x1b\\", id);
                    self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                }
            }
            KittyGraphicsAction::TransmitFrame => {
                self.handle_kitty_transmit_frame(cmd);
            }
            KittyGraphicsAction::AnimateControl => {
                self.handle_kitty_animate_control(cmd);
            }
            KittyGraphicsAction::ComposeFrame => {
                // Compose frame (a=c): advanced feature, acknowledge OK.
                if cmd.quiet < 1 {
                    let id = cmd.id;
                    let resp = format!("\x1b_Gi={};OK\x1b\\", id);
                    self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                }
            }
        }
    }

    /// Handle `a=f`: transmit an animation frame and add it to an existing image.
    fn handle_kitty_transmit_frame(&mut self, cmd: &KittyGraphicsCommand) {
        let id = cmd.id;
        if id == 0 {
            return;
        }

        // Decode the frame payload (same as regular transmit).
        let decoded = if !cmd.payload.is_empty() {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD
                .decode(&cmd.payload)
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        // Multi-chunk support for frames.
        let entry = self.image_chunks.entry(id).or_insert_with(|| {
            let mut meta = cmd.clone();
            meta.payload.clear();
            (meta, Vec::new())
        });
        entry.1.extend_from_slice(&decoded);

        if cmd.more_chunks {
            if cmd.quiet < 1 {
                let resp = format!("\x1b_Gi={};OK\x1b\\", id);
                self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
            }
            return;
        }

        // All chunks received.
        let (first_cmd, raw_data) = self.image_chunks.remove(&id).unwrap_or_else(|| {
            let mut meta = cmd.clone();
            meta.payload.clear();
            (meta, Vec::new())
        });

        let Some(image) = self.images.get_mut(&id) else {
            if cmd.quiet < 2 {
                let resp = format!("\x1b_Gi={};ENOENT:image not found\x1b\\", id);
                self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
            }
            return;
        };

        // Decode pixel data. For animation frames, the dimensions default
        // to the base image dimensions if not specified.
        let w = if first_cmd.src_width > 0 {
            first_cmd.src_width
        } else {
            image.width
        };
        let h = if first_cmd.src_height > 0 {
            first_cmd.src_height
        } else {
            image.height
        };

        let rgba = match first_cmd.format {
            KittyGraphicsFormat::Png => match decode_png_to_rgba(&raw_data) {
                Some((_, _, data)) => data,
                None => {
                    if cmd.quiet < 2 {
                        let resp = format!("\x1b_Gi={};ENODATA:PNG decode failed\x1b\\", id);
                        self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                    }
                    return;
                }
            },
            KittyGraphicsFormat::Rgba => {
                if raw_data.len() != (w * h * 4) as usize {
                    if cmd.quiet < 2 {
                        let resp = format!("\x1b_Gi={};EINVAL:bad RGBA dimensions\x1b\\", id);
                        self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                    }
                    return;
                }
                raw_data
            }
            KittyGraphicsFormat::Rgb => {
                if raw_data.len() != (w * h * 3) as usize {
                    if cmd.quiet < 2 {
                        let resp = format!("\x1b_Gi={};EINVAL:bad RGB dimensions\x1b\\", id);
                        self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
                    }
                    return;
                }
                let mut rgba = Vec::with_capacity((w * h * 4) as usize);
                for chunk in raw_data.chunks(3) {
                    rgba.push(chunk[0]);
                    rgba.push(chunk[1]);
                    rgba.push(chunk[2]);
                    rgba.push(255);
                }
                rgba
            }
        };

        // Compose the frame. If background_frame is set, start from that frame's data.
        let frame_data = if first_cmd.background_frame > 0 {
            let bg_idx = first_cmd.background_frame as usize;
            let bg_data = if bg_idx == 1 {
                Some(image.data.clone())
            } else {
                image.frames.get(bg_idx - 2).map(|f| f.data.clone())
            };
            if let Some(mut bg) = bg_data {
                // Alpha-blend the new frame onto the background.
                if first_cmd.composition_mode == 1 {
                    // Replacement mode: just copy.
                    let copy_len = rgba.len().min(bg.len());
                    bg[..copy_len].copy_from_slice(&rgba[..copy_len]);
                } else {
                    // Alpha blending.
                    for (dst, src) in bg.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
                        let sa = src[3] as u32;
                        let inv_sa = 255 - sa;
                        dst[0] = ((src[0] as u32 * sa + dst[0] as u32 * inv_sa) / 255) as u8;
                        dst[1] = ((src[1] as u32 * sa + dst[1] as u32 * inv_sa) / 255) as u8;
                        dst[2] = ((src[2] as u32 * sa + dst[2] as u32 * inv_sa) / 255) as u8;
                        dst[3] = ((sa + dst[3] as u32 * inv_sa / 255).min(255)) as u8;
                    }
                }
                bg
            } else {
                rgba
            }
        } else {
            rgba
        };

        let frame_bytes = frame_data.len();
        let frame = AnimationFrame {
            data: frame_data,
            gap_ms: first_cmd.frame_gap,
        };

        // If editing an existing frame, replace it.
        if first_cmd.edit_frame > 0 {
            let edit_idx = first_cmd.edit_frame as usize;
            if edit_idx == 1 {
                self.image_storage_bytes =
                    self.image_storage_bytes.saturating_sub(image.data.len());
                image.data = frame.data;
                self.image_storage_bytes += image.data.len();
            } else if let Some(existing) = image.frames.get_mut(edit_idx - 2) {
                self.image_storage_bytes =
                    self.image_storage_bytes.saturating_sub(existing.data.len());
                *existing = frame;
                self.image_storage_bytes += frame_bytes;
            }
        } else {
            image.frames.push(frame);
            self.image_storage_bytes += frame_bytes;
        }

        if cmd.quiet < 1 {
            let resp = format!("\x1b_Gi={};OK\x1b\\", id);
            self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
        }
    }

    /// Handle `a=a`: control animation playback.
    fn handle_kitty_animate_control(&mut self, cmd: &KittyGraphicsCommand) {
        let id = cmd.id;
        let Some(image) = self.images.get_mut(&id) else {
            if cmd.quiet < 2 {
                let resp = format!("\x1b_Gi={};ENOENT:image not found\x1b\\", id);
                self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
            }
            return;
        };

        // Set animation state.
        match cmd.anim_state {
            1 => {
                image.anim_state = AnimationState::Stopped;
                image.loops_done = 0;
            }
            2 => {
                image.anim_state = AnimationState::Loading;
            }
            3 => {
                image.anim_state = AnimationState::Playing;
                image.frame_start_ms = 0; // Will be set on next tick.
            }
            _ => {}
        }

        // Set loop count.
        if cmd.loop_count > 0 {
            image.loop_count = cmd.loop_count;
        }

        // Client-driven frame navigation.
        if cmd.background_frame > 0 {
            let frame_idx = cmd.background_frame as usize;
            let total_frames = 1 + image.frames.len();
            if frame_idx <= total_frames {
                image.current_frame = frame_idx - 1;
            }
        }

        // Set gap on an existing frame.
        if cmd.edit_frame > 0 && cmd.frame_gap != 0 {
            let edit_idx = cmd.edit_frame as usize;
            if edit_idx >= 2 {
                if let Some(frame) = image.frames.get_mut(edit_idx - 2) {
                    frame.gap_ms = cmd.frame_gap;
                }
            }
        }

        if cmd.quiet < 1 {
            let resp = format!("\x1b_Gi={};OK\x1b\\", id);
            self.events.push(TerminalEvent::KittyGraphicsResponse(resp));
        }
    }

    /// Advance animations. Called periodically from the render loop.
    /// Returns true if any animation frame changed (needs redraw).
    pub fn tick_animations(&mut self, now_ms: u64) -> bool {
        let mut changed = false;
        for image in self.images.values_mut() {
            if image.anim_state != AnimationState::Playing || image.frames.is_empty() {
                continue;
            }

            // Initialize frame start time.
            if image.frame_start_ms == 0 {
                image.frame_start_ms = now_ms;
                continue;
            }

            // Get the gap for the current frame.
            let gap = if image.current_frame == 0 {
                // Base frame: check first animation frame's gap or use 0.
                image.frames.first().map(|f| f.gap_ms).unwrap_or(0)
            } else {
                image
                    .frames
                    .get(image.current_frame - 1)
                    .map(|f| f.gap_ms)
                    .unwrap_or(0)
            };

            // Skip gapless frames (negative gap) or zero-gap frames.
            if gap <= 0 {
                // Advance to next frame immediately.
                let total_frames = 1 + image.frames.len();
                let next = image.current_frame + 1;
                if next < total_frames {
                    image.current_frame = next;
                    image.frame_start_ms = now_ms;
                    changed = true;
                }
                continue;
            }

            let elapsed = now_ms.saturating_sub(image.frame_start_ms);
            if elapsed >= gap as u64 {
                let total_frames = 1 + image.frames.len();
                let next = image.current_frame + 1;
                if next < total_frames {
                    image.current_frame = next;
                    image.frame_start_ms = now_ms;
                    changed = true;
                } else {
                    // End of frames: check loop.
                    if image.loop_count == 1 {
                        // Infinite loop.
                        image.current_frame = 0;
                        image.frame_start_ms = now_ms;
                        changed = true;
                    } else if image.loop_count > 1 {
                        image.loops_done += 1;
                        if image.loops_done < image.loop_count - 1 {
                            image.current_frame = 0;
                            image.frame_start_ms = now_ms;
                            changed = true;
                        } else {
                            image.anim_state = AnimationState::Stopped;
                        }
                    } else {
                        // loop_count == 0 and no explicit stop: stop at last frame.
                        image.anim_state = AnimationState::Stopped;
                    }
                }
            }
        }
        changed
    }

    /// Get the current display data for an image (accounting for animation frame).
    pub fn image_display_data(&self, image_id: u32) -> Option<&[u8]> {
        let image = self.images.get(&image_id)?;
        if image.current_frame == 0 || image.frames.is_empty() {
            Some(&image.data)
        } else {
            image
                .frames
                .get(image.current_frame - 1)
                .map(|f| f.data.as_slice())
                .or(Some(&image.data))
        }
    }

    /// Check if any images have active animations.
    pub fn has_active_animations(&self) -> bool {
        self.images
            .values()
            .any(|img| img.anim_state == AnimationState::Playing && !img.frames.is_empty())
    }

    /// Compute total bytes used by a stored image (base frame + animation frames).
    pub(crate) fn image_total_bytes(image: &StoredImage) -> usize {
        image.data.len() + image.frames.iter().map(|f| f.data.len()).sum::<usize>()
    }

    /// Store an image and enforce the storage limit by evicting oldest images.
    fn store_image(&mut self, id: u32, image: StoredImage) {
        let new_bytes = Self::image_total_bytes(&image);

        // If replacing an existing image, reclaim its memory first.
        if let Some(old) = self.images.remove(&id) {
            self.image_storage_bytes = self
                .image_storage_bytes
                .saturating_sub(Self::image_total_bytes(&old));
            self.image_insertion_order.retain(|&x| x != id);
        }

        // Evict oldest images until we have room (if limit is set).
        if self.image_storage_limit > 0 {
            while self.image_storage_bytes + new_bytes > self.image_storage_limit {
                if let Some(oldest_id) = self.image_insertion_order.pop_front() {
                    if let Some(evicted) = self.images.remove(&oldest_id) {
                        self.image_storage_bytes = self
                            .image_storage_bytes
                            .saturating_sub(Self::image_total_bytes(&evicted));
                        self.placements.retain(|p| p.image_id != oldest_id);
                    }
                } else {
                    break;
                }
            }
        }

        self.image_storage_bytes += new_bytes;
        self.image_insertion_order.push_back(id);
        self.images.insert(id, image);
    }

    /// Remove an image from storage by ID, reclaiming memory.
    pub(crate) fn remove_image(&mut self, id: u32) {
        if let Some(img) = self.images.remove(&id) {
            self.image_storage_bytes = self
                .image_storage_bytes
                .saturating_sub(Self::image_total_bytes(&img));
            self.image_insertion_order.retain(|&x| x != id);
        }
    }

    /// Place an image on the grid at the current cursor position.
    fn place_image(&mut self, image_id: u32, cmd: &KittyGraphicsCommand) {
        let abs_row = self.grid.scrollback_len() + self.cursor.row as usize;
        let col = self.cursor.col;

        let placement = ImagePlacement {
            image_id,
            placement_id: cmd.placement_id,
            abs_row,
            col,
            columns: cmd.columns,
            rows: cmd.rows,
            x_offset: cmd.x_offset,
            y_offset: cmd.y_offset,
            z_index: cmd.z_index,
        };

        // If placement_id > 0, replace existing placement with same id.
        if cmd.placement_id > 0 {
            self.placements
                .retain(|p| !(p.image_id == image_id && p.placement_id == cmd.placement_id));
        }

        self.placements.push(placement);

        // Move cursor down by the number of rows the image occupies.
        let rows_to_advance = if cmd.rows > 0 {
            cmd.rows
        } else if let Some(img) = self.images.get(&image_id) {
            // Compute from image pixel height and cell height.
            (img.height as f64 / self.cell_pixel_height).ceil() as u32
        } else {
            0
        };
        for _ in 0..rows_to_advance {
            self.linefeed();
        }
    }
}
