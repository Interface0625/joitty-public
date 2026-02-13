//! Glyph atlas — rasterizes glyphs with swash and packs them into a GPU texture.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use etagere::{size2, AllocId, AtlasAllocator};
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Format, Vector};
use swash::{CacheKey, FontRef};
use tracing::{info, warn};

use crate::box_drawing::{box_drawing_primitives, BoxDrawingPrimitive};

/// Atlas texture size (2048x2048 is sufficient for most terminal usage).
const ATLAS_SIZE: u32 = 2048;

/// Result of rasterizing a single glyph (before packing into atlas).
struct RasterizedGlyph {
    data: Vec<u8>,
    width: u32,
    height: u32,
    offset_x: f32,
    offset_y: f32,
}

/// Rasterize a glyph from a font reference (free function to avoid borrow conflicts).
fn rasterize_glyph(
    scale_ctx: &mut ScaleContext,
    font_ref: FontRef<'_>,
    glyph_id: u16,
    font_size_px: f32,
    baseline: f32,
    variations: &[(String, f32)],
) -> Option<RasterizedGlyph> {
    let mut builder = scale_ctx.builder(font_ref).hint(true).size(font_size_px);
    if !variations.is_empty() {
        let settings: Vec<(&str, f32)> = variations
            .iter()
            .map(|(tag, val)| (tag.as_str(), *val))
            .collect();
        builder = builder.variations(settings.iter().copied());
    }
    let mut scaler = builder.build();

    let image = Render::new(&[
        Source::ColorOutline(0),
        Source::Outline,
        Source::Bitmap(StrikeWith::BestFit),
    ])
    .format(Format::Alpha)
    .offset(Vector::new(0.0, 0.0))
    .render(&mut scaler, glyph_id)?;

    Some(RasterizedGlyph {
        data: image.data,
        width: image.placement.width,
        height: image.placement.height,
        offset_x: image.placement.left as f32,
        offset_y: baseline - image.placement.top as f32,
    })
}

/// Padding between glyphs in the atlas to avoid sampling bleeding.
const GLYPH_PAD: u32 = 1;

/// Key for looking up a cached glyph in the atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    pub ch: char,
    pub bold: bool,
    pub italic: bool,
}

/// Key for looking up a shaped glyph (by glyph ID rather than character).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShapedGlyphKey {
    pub glyph_id: u16,
    /// Index into the font array: 0=regular, 1=bold, 2=italic, 3=bold-italic.
    pub font_idx: usize,
}

/// A glyph's location and metrics within the atlas.
#[derive(Debug, Clone, Copy)]
pub struct GlyphEntry {
    /// UV rect in normalized [0,1] coordinates: (x, y, width, height).
    pub uv: [f32; 4],
    /// Pixel offset from cell origin to glyph origin (bearing).
    pub offset: [f32; 2],
    /// Glyph pixel size.
    pub size: [f32; 2],
}

/// Font data for a single style variant (regular/bold/italic/bold-italic).
struct FontData {
    data: Vec<u8>,
    offset: u32,
    _key: CacheKey,
}

impl FontData {
    fn load(path: &str, face_index: u32) -> Option<Self> {
        let data = std::fs::read(Path::new(path)).ok()?;
        let font_ref = FontRef::from_index(&data, face_index as usize)?;
        let cache_key = font_ref.key;
        let offset = font_ref.offset;
        Some(Self {
            data,
            offset,
            _key: cache_key,
        })
    }

    fn as_ref(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(&self.data, self.offset as usize)
    }
}

/// Glyph atlas manager: rasterizes glyphs on demand and packs them into a GPU texture.
pub struct GlyphAtlas {
    allocator: AtlasAllocator,
    cache: HashMap<GlyphKey, GlyphEntry>,
    shaped_cache: HashMap<ShapedGlyphKey, GlyphEntry>,
    alloc_ids: HashMap<GlyphKey, AllocId>,
    shaped_alloc_ids: HashMap<ShapedGlyphKey, AllocId>,
    /// CPU-side atlas pixel data (R8 format, single channel alpha).
    pixels: Vec<u8>,
    /// Whether the atlas texture needs re-uploading to the GPU.
    dirty: bool,
    /// Font data for each style variant.
    fonts: [Option<FontData>; 4], // [regular, bold, italic, bold-italic]
    /// Fallback fonts for glyphs missing from primary fonts (e.g., Nerd Font symbols).
    fallback_fonts: Vec<FontData>,
    /// Font paths already loaded as fallback (to avoid duplicates).
    fallback_paths: HashSet<String>,
    /// Codepoint ranges that should prefer fallback fonts over the primary font.
    /// Each entry is (start, end) inclusive.
    codepoint_overrides: Vec<(u32, u32)>,
    /// Font variation settings for variable fonts (tag, value pairs for swash).
    variations: Vec<(String, f32)>,
    /// Swash scale context (reusable).
    scale_ctx: ScaleContext,
    /// Font size in pixels.
    font_size_px: f32,
    /// Cell metrics.
    cell_width: f32,
    cell_height: f32,
    baseline: f32,
}

impl GlyphAtlas {
    /// Create a new glyph atlas.
    pub fn new(font_size_px: f32, cell_width: f32, cell_height: f32, baseline: f32) -> Self {
        Self {
            allocator: AtlasAllocator::new(size2(ATLAS_SIZE as i32, ATLAS_SIZE as i32)),
            cache: HashMap::with_capacity(512),
            shaped_cache: HashMap::with_capacity(256),
            alloc_ids: HashMap::with_capacity(512),
            shaped_alloc_ids: HashMap::with_capacity(256),
            pixels: vec![0u8; (ATLAS_SIZE * ATLAS_SIZE) as usize],
            dirty: true,
            fonts: [None, None, None, None],
            fallback_fonts: Vec::new(),
            fallback_paths: HashSet::new(),
            codepoint_overrides: Vec::new(),
            variations: Vec::new(),
            scale_ctx: ScaleContext::new(),
            font_size_px,
            cell_width,
            cell_height,
            baseline,
        }
    }

    /// Load font data for a style variant.
    pub fn load_font(&mut self, path: &str, face_index: u32, bold: bool, italic: bool) {
        let idx = font_index(bold, italic);
        self.fonts[idx] = FontData::load(path, face_index);
        if self.fonts[idx].is_none() {
            warn!(path, bold, italic, "failed to load font for atlas");
        }
        // Track path so we don't load it again as a fallback.
        self.fallback_paths.insert(path.to_string());
    }

    /// Set codepoint ranges that should prefer fallback fonts over the primary.
    pub fn set_codepoint_overrides(&mut self, ranges: Vec<(u32, u32)>) {
        self.codepoint_overrides = ranges;
    }

    /// Set font variation settings (triggers atlas rebuild).
    pub fn set_variations(&mut self, variations: Vec<(String, f32)>) {
        self.variations = variations;
        self.rebuild();
    }

    /// Check if a character has a codepoint_map override (should use fallback font).
    fn has_codepoint_override(&self, ch: char) -> bool {
        let cp = ch as u32;
        self.codepoint_overrides
            .iter()
            .any(|&(start, end)| cp >= start && cp <= end)
    }

    /// Load a fallback font by path. Skips if already loaded or same as primary.
    pub fn load_fallback_font(&mut self, path: &str, face_index: u32) {
        if self.fallback_paths.contains(path) {
            return;
        }
        if let Some(font_data) = FontData::load(path, face_index) {
            info!(path, "loaded fallback font for atlas");
            self.fallback_paths.insert(path.to_string());
            self.fallback_fonts.push(font_data);
        }
    }

    /// Pre-cache printable ASCII glyphs for all loaded font variants.
    pub fn precache_ascii(&mut self) {
        for ch in ' '..='~' {
            for bold in [false, true] {
                for italic in [false, true] {
                    let key = GlyphKey { ch, bold, italic };
                    self.rasterize_and_cache(key);
                }
            }
        }
    }

    /// Get the glyph entry for a character, rasterizing on demand if needed.
    pub fn get(&mut self, key: GlyphKey) -> Option<&GlyphEntry> {
        if !self.cache.contains_key(&key) {
            self.rasterize_and_cache(key);
        }
        self.cache.get(&key)
    }

    /// Whether the atlas texture needs re-uploading.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Mark the atlas as uploaded (no longer dirty).
    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    /// Raw pixel data (R8 format).
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Atlas texture size.
    pub fn size(&self) -> u32 {
        ATLAS_SIZE
    }

    /// Update cell metrics (triggers atlas rebuild).
    pub fn update_metrics(
        &mut self,
        font_size_px: f32,
        cell_width: f32,
        cell_height: f32,
        baseline: f32,
    ) {
        if (self.font_size_px - font_size_px).abs() < 0.01
            && (self.cell_width - cell_width).abs() < 0.01
            && (self.cell_height - cell_height).abs() < 0.01
        {
            return;
        }
        self.font_size_px = font_size_px;
        self.cell_width = cell_width;
        self.cell_height = cell_height;
        self.baseline = baseline;
        self.rebuild();
    }

    /// Clear and rebuild the entire atlas.
    pub fn rebuild(&mut self) {
        self.allocator = AtlasAllocator::new(size2(ATLAS_SIZE as i32, ATLAS_SIZE as i32));
        self.cache.clear();
        self.shaped_cache.clear();
        self.alloc_ids.clear();
        self.shaped_alloc_ids.clear();
        self.pixels.fill(0);
        self.dirty = true;
        self.precache_ascii();
    }

    /// Get the glyph entry for a shaped glyph (by glyph ID), rasterizing on demand.
    pub fn get_shaped(&mut self, key: ShapedGlyphKey) -> Option<&GlyphEntry> {
        if !self.shaped_cache.contains_key(&key) {
            self.rasterize_shaped(key);
        }
        self.shaped_cache.get(&key)
    }

    /// Rasterize a glyph by its glyph ID directly (for shaped output from rustybuzz).
    fn rasterize_shaped(&mut self, key: ShapedGlyphKey) {
        let font_data = self.fonts[key.font_idx].as_ref().or(self.fonts[0].as_ref());
        let font_data = match font_data {
            Some(f) => f,
            None => return,
        };
        let font_ref = match font_data.as_ref() {
            Some(f) => f,
            None => return,
        };

        if let Some(raster) = rasterize_glyph(
            &mut self.scale_ctx,
            font_ref,
            key.glyph_id,
            self.font_size_px,
            self.baseline,
            &self.variations,
        ) {
            if raster.width == 0 || raster.height == 0 {
                self.shaped_cache.insert(
                    key,
                    GlyphEntry {
                        uv: [0.0; 4],
                        offset: [0.0; 2],
                        size: [0.0; 2],
                    },
                );
                return;
            }
            if let Some(entry) = self.pack_glyph_raw(
                &raster.data,
                raster.width,
                raster.height,
                raster.offset_x,
                raster.offset_y,
            ) {
                self.shaped_cache.insert(key, entry);
            }
        }
    }

    fn rasterize_and_cache(&mut self, key: GlyphKey) {
        // Try box-drawing first.
        if let Some(entry) = self.rasterize_box_drawing(key) {
            self.cache.insert(key, entry);
            return;
        }

        // Rasterize with swash.
        if let Some(entry) = self.rasterize_swash(key) {
            self.cache.insert(key, entry);
        }
    }

    fn rasterize_box_drawing(&mut self, key: GlyphKey) -> Option<GlyphEntry> {
        let cw = self.cell_width as f64;
        let ch = self.cell_height as f64;
        let prims = box_drawing_primitives(key.ch, 0.0, 0.0, cw, ch)?;

        let w = cw.ceil() as u32;
        let h = ch.ceil() as u32;
        if w == 0 || h == 0 {
            return None;
        }

        // Render box-drawing into a small RGBA buffer, then extract alpha.
        let mut buf = vec![0u8; (w * h) as usize];

        match prims {
            BoxDrawingPrimitive::Lines(ref lines) => {
                for line in lines {
                    draw_line_aa(
                        &mut buf,
                        w,
                        h,
                        line.x1,
                        line.y1,
                        line.x2,
                        line.y2,
                        line.thickness,
                    );
                }
            }
            BoxDrawingPrimitive::Rects(ref rects) => {
                for rect in rects {
                    let alpha = (rect.alpha * 255.0) as u8;
                    fill_rect(&mut buf, w, rect.x, rect.y, rect.w, rect.h, alpha);
                }
            }
            BoxDrawingPrimitive::LinesAndArcs(ref lines, ref arcs) => {
                for line in lines {
                    draw_line_aa(
                        &mut buf,
                        w,
                        h,
                        line.x1,
                        line.y1,
                        line.x2,
                        line.y2,
                        line.thickness,
                    );
                }
                for arc in arcs {
                    draw_arc_aa(
                        &mut buf,
                        w,
                        h,
                        arc.cx,
                        arc.cy,
                        arc.radius,
                        arc.angle1,
                        arc.angle2,
                        arc.thickness,
                    );
                }
            }
        }

        self.pack_glyph(key, &buf, w, h, 0.0, 0.0)
    }

    fn rasterize_swash(&mut self, key: GlyphKey) -> Option<GlyphEntry> {
        // If this codepoint has a codepoint_map override, try fallback fonts first.
        if self.has_codepoint_override(key.ch) {
            if let Some(entry) = self.rasterize_from_fallback(key) {
                return Some(entry);
            }
        }

        let font_idx = font_index(key.bold, key.italic);
        // Fall back to regular if specific style not loaded.
        let font_data = self.fonts[font_idx].as_ref().or(self.fonts[0].as_ref())?;
        let font_ref = font_data.as_ref()?;

        let glyph_id = font_ref.charmap().map(key.ch);
        if glyph_id != 0 {
            let entry = rasterize_glyph(
                &mut self.scale_ctx,
                font_ref,
                glyph_id,
                self.font_size_px,
                self.baseline,
                &self.variations,
            );
            if let Some(entry) = entry {
                return self.pack_glyph_entry(key, entry);
            }
        }

        // Glyph not in primary font and no override — try fallback fonts.
        self.rasterize_from_fallback(key)
    }

    /// Try to rasterize a glyph from loaded fallback fonts, or auto-discover
    /// a fallback via fontconfig if none have the glyph.
    fn rasterize_from_fallback(&mut self, key: GlyphKey) -> Option<GlyphEntry> {
        // Try existing fallback fonts first.
        for i in 0..self.fallback_fonts.len() {
            if let Some(font_ref) = self.fallback_fonts[i].as_ref() {
                let glyph_id = font_ref.charmap().map(key.ch);
                if glyph_id != 0 {
                    let entry = rasterize_glyph(
                        &mut self.scale_ctx,
                        font_ref,
                        glyph_id,
                        self.font_size_px,
                        self.baseline,
                        &[],
                    );
                    if let Some(entry) = entry {
                        return self.pack_glyph_entry(key, entry);
                    }
                }
            }
        }

        // Auto-discover a fallback font via fc-match.
        if let Some((path, face_index)) = joitty_font::FontDiscovery::find_font_for_char(key.ch) {
            self.load_fallback_font(&path, face_index);
            // Try the newly loaded font.
            let last_idx = self.fallback_fonts.len().saturating_sub(1);
            if let Some(font_ref) = self.fallback_fonts.get(last_idx).and_then(|f| f.as_ref()) {
                let glyph_id = font_ref.charmap().map(key.ch);
                if glyph_id != 0 {
                    let entry = rasterize_glyph(
                        &mut self.scale_ctx,
                        font_ref,
                        glyph_id,
                        self.font_size_px,
                        self.baseline,
                        &[],
                    );
                    if let Some(entry) = entry {
                        return self.pack_glyph_entry(key, entry);
                    }
                }
            }
        }

        None
    }

    /// Pack a rasterized glyph image into the atlas.
    fn pack_glyph_entry(&mut self, key: GlyphKey, raster: RasterizedGlyph) -> Option<GlyphEntry> {
        if raster.width == 0 || raster.height == 0 {
            return Some(GlyphEntry {
                uv: [0.0; 4],
                offset: [0.0; 2],
                size: [0.0; 2],
            });
        }
        self.pack_glyph(
            key,
            &raster.data,
            raster.width,
            raster.height,
            raster.offset_x,
            raster.offset_y,
        )
    }

    /// Core packing: allocate space in the atlas and copy glyph pixel data.
    fn pack_glyph_raw(
        &mut self,
        data: &[u8],
        w: u32,
        h: u32,
        offset_x: f32,
        offset_y: f32,
    ) -> Option<GlyphEntry> {
        let padded_w = w + GLYPH_PAD * 2;
        let padded_h = h + GLYPH_PAD * 2;
        let alloc = self
            .allocator
            .allocate(size2(padded_w as i32, padded_h as i32))?;

        let rect = alloc.rectangle;
        let atlas_x = rect.min.x as u32 + GLYPH_PAD;
        let atlas_y = rect.min.y as u32 + GLYPH_PAD;

        // Copy glyph pixels into atlas.
        for row in 0..h {
            let src_start = (row * w) as usize;
            let src_end = src_start + w as usize;
            if src_end > data.len() {
                break;
            }
            let dst_start = ((atlas_y + row) * ATLAS_SIZE + atlas_x) as usize;
            let dst_end = dst_start + w as usize;
            if dst_end > self.pixels.len() {
                break;
            }
            self.pixels[dst_start..dst_end].copy_from_slice(&data[src_start..src_end]);
        }

        self.dirty = true;

        let atlas_f = ATLAS_SIZE as f32;
        Some(GlyphEntry {
            uv: [
                atlas_x as f32 / atlas_f,
                atlas_y as f32 / atlas_f,
                w as f32 / atlas_f,
                h as f32 / atlas_f,
            ],
            offset: [offset_x, offset_y],
            size: [w as f32, h as f32],
        })
    }

    fn pack_glyph(
        &mut self,
        _key: GlyphKey,
        data: &[u8],
        w: u32,
        h: u32,
        offset_x: f32,
        offset_y: f32,
    ) -> Option<GlyphEntry> {
        self.pack_glyph_raw(data, w, h, offset_x, offset_y)
    }
}

/// Compute font array index from bold/italic flags.
pub fn font_index(bold: bool, italic: bool) -> usize {
    match (bold, italic) {
        (false, false) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (true, true) => 3,
    }
}

/// Simple anti-aliased line rasterizer for box-drawing characters.
#[allow(clippy::too_many_arguments)]
fn draw_line_aa(
    buf: &mut [u8],
    w: u32,
    h: u32,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    thickness: f64,
) {
    let half_t = thickness / 2.0;
    // Axis-aligned lines (most common for box-drawing).
    if (y1 - y2).abs() < 0.01 {
        // Horizontal line.
        let y_min = ((y1 - half_t).floor().max(0.0)) as u32;
        let y_max = ((y1 + half_t).ceil() as u32).min(h);
        let x_min = (x1.min(x2).floor().max(0.0)) as u32;
        let x_max = (x1.max(x2).ceil() as u32).min(w);
        for py in y_min..y_max {
            for px in x_min..x_max {
                let idx = (py * w + px) as usize;
                if idx < buf.len() {
                    buf[idx] = 255;
                }
            }
        }
    } else if (x1 - x2).abs() < 0.01 {
        // Vertical line.
        let x_min = ((x1 - half_t).floor().max(0.0)) as u32;
        let x_max = ((x1 + half_t).ceil() as u32).min(w);
        let y_min = (y1.min(y2).floor().max(0.0)) as u32;
        let y_max = (y1.max(y2).ceil() as u32).min(h);
        for py in y_min..y_max {
            for px in x_min..x_max {
                let idx = (py * w + px) as usize;
                if idx < buf.len() {
                    buf[idx] = 255;
                }
            }
        }
    }
}

/// Fill a rectangle in the alpha buffer.
fn fill_rect(buf: &mut [u8], stride: u32, x: f64, y: f64, rw: f64, rh: f64, alpha: u8) {
    let x0 = x.floor().max(0.0) as u32;
    let y0 = y.floor().max(0.0) as u32;
    let x1 = (x + rw).ceil() as u32;
    let y1 = (y + rh).ceil() as u32;
    for py in y0..y1 {
        for px in x0..x1 {
            let idx = (py * stride + px) as usize;
            if idx < buf.len() {
                // Alpha compositing: max blend.
                buf[idx] = buf[idx].max(alpha);
            }
        }
    }
}

/// Simple arc rasterizer for rounded box-drawing corners.
#[allow(clippy::too_many_arguments)]
fn draw_arc_aa(
    buf: &mut [u8],
    w: u32,
    h: u32,
    cx: f64,
    cy: f64,
    radius: f64,
    angle1: f64,
    angle2: f64,
    thickness: f64,
) {
    let half_t = thickness / 2.0;
    let steps = (radius * (angle2 - angle1).abs() * 4.0).ceil() as usize;
    let steps = steps.clamp(8, 64);
    for i in 0..=steps {
        let t = angle1 + (angle2 - angle1) * (i as f64 / steps as f64);
        let px = cx + radius * t.cos();
        let py = cy + radius * t.sin();
        // Stamp a small filled circle at each point.
        let x_min = ((px - half_t).floor().max(0.0)) as u32;
        let x_max = ((px + half_t).ceil() as u32).min(w);
        let y_min = ((py - half_t).floor().max(0.0)) as u32;
        let y_max = ((py + half_t).ceil() as u32).min(h);
        for sy in y_min..y_max {
            for sx in x_min..x_max {
                let idx = (sy * w + sx) as usize;
                if idx < buf.len() {
                    buf[idx] = 255;
                }
            }
        }
    }
}
