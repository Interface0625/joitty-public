//! Text shaper — uses rustybuzz to shape terminal text runs for ligature support.

use std::collections::HashMap;

use joitty_terminal::{Cell, CellFlags};
use rustybuzz::{Feature, UnicodeBuffer, Variation};
use tracing::warn;

use super::atlas::font_index;

/// A shaped glyph ready for rendering.
#[derive(Debug, Clone)]
pub struct ShapedGlyph {
    /// The glyph ID from the font (0 = notdef / fallback needed).
    pub glyph_id: u16,
    /// Starting column in the terminal grid.
    pub col: u16,
    /// Number of terminal cells this glyph spans (>1 for ligatures).
    pub cell_span: u16,
    /// Horizontal offset in font units (converted to pixels by caller).
    pub x_offset: f32,
    /// Vertical offset in font units (converted to pixels by caller).
    pub y_offset: f32,
    /// Font variant index (0=regular, 1=bold, 2=italic, 3=bold-italic).
    pub font_idx: usize,
    /// The original character (for fallback to char-based rendering).
    pub ch: char,
    /// Whether this glyph should use char-based fallback (box drawing, codepoint override, etc).
    pub use_char_fallback: bool,
    /// Cluster index into the run's char_cols array (for cache remapping).
    cluster_idx: usize,
}

/// Style key for run segmentation — runs break when style changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct RunStyle {
    bold: bool,
    italic: bool,
}

/// A contiguous run of characters with the same style, ready for shaping.
struct ShapingRun {
    /// The text content of this run.
    text: String,
    /// Starting column in the terminal grid.
    start_col: u16,
    /// Per-character column mapping: index i maps to the terminal column of the i-th char.
    char_cols: Vec<u16>,
    /// Per-character original chars (for fallback).
    chars: Vec<char>,
    /// Font variant index.
    font_idx: usize,
}

/// Cache key for shaped runs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ShapingCacheKey {
    text: String,
    font_idx: usize,
}

/// Maximum shaping cache entries before full clear.
const MAX_CACHE_ENTRIES: usize = 4096;

/// Text shaper using rustybuzz for ligature and combining character support.
pub struct TextShaper {
    /// Font data for each style variant (regular/bold/italic/bold-italic).
    font_data: [Option<Vec<u8>>; 4],
    /// Font face index for each variant.
    face_indices: [u32; 4],
    /// Parsed OpenType features.
    features: Vec<Feature>,
    /// Parsed font variations (e.g., wght=500).
    variations: Vec<Variation>,
    /// Shaping result cache: maps (text, font_idx) -> shaped glyphs.
    cache: HashMap<ShapingCacheKey, Vec<ShapedGlyph>>,
    /// Codepoint override ranges (should skip shaping, use fallback).
    codepoint_overrides: Vec<(u32, u32)>,
    /// Font units per em (for coordinate conversion).
    upem: u32,
    /// Font size in pixels.
    font_size_px: f32,
}

impl TextShaper {
    /// Create a new text shaper.
    pub fn new(font_size_px: f32) -> Self {
        Self {
            font_data: [None, None, None, None],
            face_indices: [0; 4],
            features: Vec::new(),
            variations: Vec::new(),
            cache: HashMap::with_capacity(256),
            codepoint_overrides: Vec::new(),
            upem: 1000,
            font_size_px,
        }
    }

    /// Load font data for a style variant.
    pub fn load_font(&mut self, path: &str, face_index: u32, bold: bool, italic: bool) {
        let idx = font_index(bold, italic);
        match std::fs::read(path) {
            Ok(data) => {
                // Read upem from the regular font.
                if idx == 0 {
                    if let Some(face) = rustybuzz::Face::from_slice(&data, face_index) {
                        self.upem = face.units_per_em() as u32;
                    }
                }
                self.font_data[idx] = Some(data);
                self.face_indices[idx] = face_index;
            }
            Err(e) => {
                warn!(path, %e, "failed to load font data for shaper");
            }
        }
    }

    /// Set OpenType features from config strings (e.g., "-calt", "+ss01", "liga").
    pub fn set_features(&mut self, feature_strings: &[String]) {
        self.features.clear();
        for s in feature_strings {
            match s.parse::<Feature>() {
                Ok(f) => self.features.push(f),
                Err(_) => warn!(feature = %s, "failed to parse font feature"),
            }
        }
        self.cache.clear();
    }

    /// Set font variation settings from config strings (e.g., "wght=500", "wdth=90").
    pub fn set_variations(&mut self, variation_strings: &[String]) {
        self.variations.clear();
        for s in variation_strings {
            match s.parse::<Variation>() {
                Ok(v) => self.variations.push(v),
                Err(_) => warn!(variation = %s, "failed to parse font variation"),
            }
        }
        self.cache.clear();
    }

    /// Set codepoint override ranges (characters that should skip shaping).
    pub fn set_codepoint_overrides(&mut self, ranges: Vec<(u32, u32)>) {
        self.codepoint_overrides = ranges;
    }

    /// Update font size (clears cache).
    pub fn set_font_size(&mut self, font_size_px: f32) {
        if (self.font_size_px - font_size_px).abs() > 0.01 {
            self.font_size_px = font_size_px;
            self.cache.clear();
        }
    }

    /// Clear the shaping cache.
    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    /// Shape a row of cells, returning positioned glyphs.
    pub fn shape_row(&mut self, cells: &[Cell], cols: u16) -> Vec<ShapedGlyph> {
        let runs = self.extract_runs(cells, cols);
        let mut result = Vec::with_capacity(cols as usize);

        for run in runs {
            let shaped = self.shape_run(run);
            result.extend(shaped);
        }

        result
    }

    /// Extract shaping runs from a row of cells.
    /// Runs break at: style changes, spaces, null chars, box-drawing chars,
    /// codepoint override ranges.
    fn extract_runs(&self, cells: &[Cell], cols: u16) -> Vec<ShapingRun> {
        let mut runs = Vec::new();
        let mut current_text = String::new();
        let mut current_cols = Vec::new();
        let mut current_chars = Vec::new();
        let mut current_style: Option<RunStyle> = None;
        let mut start_col: u16 = 0;

        for col in 0..cols {
            let cell = match cells.get(col as usize) {
                Some(c) => c,
                None => break,
            };

            // Skip wide char spacers.
            if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                continue;
            }

            let ch = cell.c;

            // Characters that should NOT be shaped — emit as individual fallback glyphs.
            if ch == ' ' || ch == '\0' || is_box_drawing(ch) || self.has_codepoint_override(ch) {
                // Flush current run if any.
                if !current_text.is_empty() {
                    let style = current_style.unwrap_or(RunStyle {
                        bold: false,
                        italic: false,
                    });
                    runs.push(ShapingRun {
                        text: std::mem::take(&mut current_text),
                        start_col,
                        char_cols: std::mem::take(&mut current_cols),
                        chars: std::mem::take(&mut current_chars),
                        font_idx: font_index(style.bold, style.italic),
                    });
                    current_style = None;
                }

                // Emit this cell as a fallback glyph (not shaped).
                if ch != ' ' && ch != '\0' {
                    runs.push(ShapingRun {
                        text: String::new(), // empty text signals fallback
                        start_col: col,
                        char_cols: vec![col],
                        chars: vec![ch],
                        font_idx: font_index(
                            cell.flags.contains(CellFlags::BOLD),
                            cell.flags.contains(CellFlags::ITALIC),
                        ),
                    });
                }
                continue;
            }

            let style = RunStyle {
                bold: cell.flags.contains(CellFlags::BOLD),
                italic: cell.flags.contains(CellFlags::ITALIC),
            };

            // Check if style changed — break the run.
            if let Some(prev_style) = current_style {
                if prev_style != style {
                    // Flush previous run.
                    runs.push(ShapingRun {
                        text: std::mem::take(&mut current_text),
                        start_col,
                        char_cols: std::mem::take(&mut current_cols),
                        chars: std::mem::take(&mut current_chars),
                        font_idx: font_index(prev_style.bold, prev_style.italic),
                    });
                    start_col = col;
                }
            } else {
                start_col = col;
            }

            current_style = Some(style);
            current_cols.push(col);
            current_chars.push(ch);
            current_text.push(ch);

            // Append combining characters.
            // Track them in char_cols/chars so rustybuzz cluster indices
            // map correctly (combining marks share the base char's column).
            if let Some(ref comb) = cell.combining {
                for &combining in comb.iter() {
                    current_text.push(combining);
                    current_cols.push(col);
                    current_chars.push(combining);
                }
            }
        }

        // Flush final run.
        if !current_text.is_empty() {
            let style = current_style.unwrap_or(RunStyle {
                bold: false,
                italic: false,
            });
            runs.push(ShapingRun {
                text: current_text,
                start_col,
                char_cols: current_cols,
                chars: current_chars,
                font_idx: font_index(style.bold, style.italic),
            });
        }

        runs
    }

    /// Shape a single run using rustybuzz (takes ownership to avoid cloning text for cache key).
    fn shape_run(&mut self, mut run: ShapingRun) -> Vec<ShapedGlyph> {
        // Empty text means this is a fallback-only glyph.
        if run.text.is_empty() {
            return run
                .chars
                .iter()
                .zip(run.char_cols.iter())
                .enumerate()
                .map(|(i, (&ch, &col))| ShapedGlyph {
                    glyph_id: 0,
                    col,
                    cell_span: 1,
                    x_offset: 0.0,
                    y_offset: 0.0,
                    font_idx: run.font_idx,
                    ch,
                    use_char_fallback: true,
                    cluster_idx: i,
                })
                .collect();
        }

        // Check cache. We build the key by moving text out of run to avoid cloning.
        // If we get a cache hit, we're done. If not, we proceed with shaping using
        // the text in cache_key.
        let cache_key = ShapingCacheKey {
            text: std::mem::take(&mut run.text),
            font_idx: run.font_idx,
        };

        if let Some(cached) = self.cache.get(&cache_key) {
            // Remap columns from cached result.
            return self.remap_cached(cached, &run);
        }

        // Get font data for this variant.
        let font_data = self.font_data[run.font_idx]
            .as_ref()
            .or(self.font_data[0].as_ref());
        let font_data = match font_data {
            Some(d) => d,
            None => return self.fallback_glyphs(&run),
        };
        let face_index = if self.font_data[run.font_idx].is_some() {
            self.face_indices[run.font_idx]
        } else {
            self.face_indices[0]
        };

        let mut face = match rustybuzz::Face::from_slice(font_data, face_index) {
            Some(f) => f,
            None => return self.fallback_glyphs(&run),
        };

        // Apply font variations (e.g., wght, wdth, slnt).
        if !self.variations.is_empty() {
            face.set_variations(&self.variations);
        }

        // Build shaping buffer.
        // Use explicit character-index clusters instead of push_str() which
        // uses byte offsets. Our char_cols/chars arrays are indexed by character
        // position, so cluster values must be character indices to match.
        let mut buffer = UnicodeBuffer::new();
        for (i, ch) in cache_key.text.chars().enumerate() {
            buffer.add(ch, i as u32);
        }
        buffer.guess_segment_properties();

        // Shape.
        let glyph_buffer = rustybuzz::shape(&face, &self.features, buffer);

        let infos = glyph_buffer.glyph_infos();
        let positions = glyph_buffer.glyph_positions();

        let upem = face.units_per_em() as f32;
        let scale = self.font_size_px / upem;

        // Map glyph clusters back to terminal columns.
        let mut shaped: Vec<ShapedGlyph> = Vec::with_capacity(infos.len());

        for (i, (info, pos)) in infos.iter().zip(positions.iter()).enumerate() {
            let cluster = info.cluster as usize;

            // Map cluster index to terminal column.
            let col = run.char_cols.get(cluster).copied().unwrap_or(run.start_col);
            let ch = run.chars.get(cluster).copied().unwrap_or(' ');

            // Calculate cell span: distance to next cluster's column.
            let next_col = if i + 1 < infos.len() {
                let next_cluster = infos[i + 1].cluster as usize;
                run.char_cols.get(next_cluster).copied().unwrap_or(col + 1)
            } else {
                // Last glyph spans to end of run.
                run.start_col + run.char_cols.len() as u16
            };
            let cell_span = (next_col.saturating_sub(col)).max(1);

            shaped.push(ShapedGlyph {
                glyph_id: info.glyph_id as u16,
                col,
                cell_span,
                x_offset: pos.x_offset as f32 * scale,
                y_offset: pos.y_offset as f32 * scale,
                font_idx: run.font_idx,
                ch,
                use_char_fallback: info.glyph_id == 0,
                cluster_idx: cluster,
            });
        }

        // Cache the result.
        if self.cache.len() >= MAX_CACHE_ENTRIES {
            self.cache.clear();
        }
        self.cache.insert(cache_key, shaped.clone());

        // Remap columns for the actual run position.
        shaped
    }

    /// Remap cached shaped glyphs to match the current run's column positions.
    fn remap_cached(&self, cached: &[ShapedGlyph], run: &ShapingRun) -> Vec<ShapedGlyph> {
        cached
            .iter()
            .map(|g| {
                let new_col = run
                    .char_cols
                    .get(g.cluster_idx)
                    .copied()
                    .unwrap_or(run.start_col + g.cluster_idx as u16);
                let new_ch = run.chars.get(g.cluster_idx).copied().unwrap_or(g.ch);
                ShapedGlyph {
                    col: new_col,
                    ch: new_ch,
                    ..*g
                }
            })
            .collect()
    }

    /// Fallback: produce one glyph per character using char-based rendering.
    fn fallback_glyphs(&self, run: &ShapingRun) -> Vec<ShapedGlyph> {
        run.chars
            .iter()
            .zip(run.char_cols.iter())
            .enumerate()
            .map(|(i, (&ch, &col))| ShapedGlyph {
                glyph_id: 0,
                col,
                cell_span: 1,
                x_offset: 0.0,
                y_offset: 0.0,
                font_idx: run.font_idx,
                ch,
                use_char_fallback: true,
                cluster_idx: i,
            })
            .collect()
    }

    /// Check if a character is in a codepoint override range.
    fn has_codepoint_override(&self, ch: char) -> bool {
        let cp = ch as u32;
        self.codepoint_overrides
            .iter()
            .any(|&(start, end)| cp >= start && cp <= end)
    }
}

/// Check if a character is a box-drawing or block element character.
/// These are rendered by the atlas's custom box-drawing rasterizer, not shaped.
fn is_box_drawing(ch: char) -> bool {
    let cp = ch as u32;
    // Box Drawing: U+2500..U+257F
    // Block Elements: U+2580..U+259F
    // Braille Patterns: U+2800..U+28FF
    // Powerline symbols: U+E0A0..U+E0D4
    (0x2500..=0x259F).contains(&cp)
        || (0x2800..=0x28FF).contains(&cp)
        || (0xE0A0..=0xE0D4).contains(&cp)
}
