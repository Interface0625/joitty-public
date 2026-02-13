//! Grid rendering — builds instance buffers from terminal state.

use joitty_terminal::{CellFlags, Color, Terminal, UnderlineStyle, PLACEHOLDER_CHAR};

use crate::{enforce_minimum_contrast, resolve_color, Theme};

use super::atlas::{GlyphAtlas, GlyphKey, ShapedGlyphKey};
use super::pipeline::{BgInstance, TextInstance};
use super::shaper::TextShaper;

/// Overlay quad types for cursor, selection, search highlights.
#[derive(Debug, Clone, Copy)]
pub enum OverlayKind {
    Selection,
    SearchMatch,
    SearchCurrent,
    Cursor,
    ViCursor,
    ViBorder,
}

/// Collected render data for one frame.
///
/// Vecs are reused across frames to avoid per-frame allocations.
#[derive(Default)]
pub struct FrameData {
    pub bg_instances: Vec<BgInstance>,
    pub text_instances: Vec<TextInstance>,
    pub overlay_instances: Vec<BgInstance>,
    pub underline_instances: Vec<BgInstance>,
}

impl FrameData {
    /// Clear all vecs for reuse, keeping their allocated capacity.
    pub fn clear(&mut self) {
        self.bg_instances.clear();
        self.text_instances.clear();
        self.overlay_instances.clear();
        self.underline_instances.clear();
    }
}

/// Build all instance data from the current terminal state.
///
/// The `frame` parameter is reused across frames to avoid per-frame allocations.
#[allow(clippy::too_many_arguments)]
pub fn build_frame(
    terminal: &Terminal,
    atlas: &mut GlyphAtlas,
    shaper: &mut TextShaper,
    cell_width: f32,
    cell_height: f32,
    baseline: f32,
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
    _scroll_pixel_offset: f64,
    bell_flash: f64,
    padding_x: f32,
    padding_y: f32,
    cursor_visible: bool,
    frame: &mut FrameData,
) {
    frame.clear();

    let rows = terminal.rows();
    let cols = terminal.cols();

    let dyn_fg = terminal.default_foreground();
    let dyn_bg = terminal.default_background();

    // Snap cell positions to pixel boundaries to eliminate subpixel gaps
    // between adjacent cells (visible as hairline lines in block art).
    let snap_x = |col: u16| -> f32 { (col as f32 * cell_width + padding_x).floor() };
    let snap_y = |row: u16| -> f32 { (row as f32 * cell_height + padding_y).floor() };

    // Build cell instances: backgrounds, decorations, and shaped text.
    for row_idx in 0..rows {
        let Some(row) = terminal.display_row(row_idx) else {
            continue;
        };
        let y = snap_y(row_idx);
        let ch = snap_y(row_idx + 1) - y;

        // Background + decoration pass (cell-by-cell, unchanged).
        for col_idx in 0..cols {
            let Some(cell) = row.cell(col_idx) else {
                continue;
            };

            if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                continue;
            }

            let x = snap_x(col_idx);
            let cw = snap_x(col_idx + 1) - x;

            let inverted = cell.flags.contains(CellFlags::INVERSE);
            let effective_bg = if inverted { &cell.fg } else { &cell.bg };
            let effective_fg = if inverted { &cell.bg } else { &cell.fg };

            // Background.
            if *effective_bg != Color::Default {
                let (r, g, b) = resolve_color(effective_bg, false, dyn_bg, theme);
                frame.bg_instances.push(BgInstance {
                    pos: [x, y],
                    size: [cw, ch],
                    color: [r as f32, g as f32, b as f32, 1.0],
                });
            }

            // Underlines.
            if cell.flags.contains(CellFlags::UNDERLINE) {
                let ul_color = if cell.underline_color != Color::Default {
                    &cell.underline_color
                } else {
                    effective_fg
                };
                let (ur, ug, ub) = resolve_color(ul_color, true, dyn_fg, theme);
                let underline_y = y + baseline + 1.0;

                let ul_color = [ur as f32, ug as f32, ub as f32, 1.0];
                match cell.underline_style {
                    UnderlineStyle::Single => {
                        frame.underline_instances.push(BgInstance {
                            pos: [x, underline_y],
                            size: [cw, 1.0],
                            color: ul_color,
                        });
                    }
                    UnderlineStyle::Double => {
                        frame.underline_instances.push(BgInstance {
                            pos: [x, underline_y],
                            size: [cw, 1.0],
                            color: ul_color,
                        });
                        frame.underline_instances.push(BgInstance {
                            pos: [x, underline_y + 2.0],
                            size: [cw, 1.0],
                            color: ul_color,
                        });
                    }
                    UnderlineStyle::Curly => {
                        // Approximate a wave with small rectangles at
                        // alternating heights across the cell width.
                        let seg = 2.0_f32;
                        let mut px = x;
                        let mut phase = 0u32;
                        while px < x + cw {
                            let w = seg.min(x + cw - px);
                            let dy = match phase % 4 {
                                0 => 0.0,
                                1 => -1.0,
                                2 => 0.0,
                                _ => 1.0,
                            };
                            frame.underline_instances.push(BgInstance {
                                pos: [px, underline_y + dy],
                                size: [w, 1.0],
                                color: ul_color,
                            });
                            px += seg;
                            phase += 1;
                        }
                    }
                    UnderlineStyle::Dotted => {
                        // 1px dots with 1px gaps.
                        let mut px = x;
                        let mut on = true;
                        while px < x + cw {
                            if on {
                                frame.underline_instances.push(BgInstance {
                                    pos: [px, underline_y],
                                    size: [1.0, 1.0],
                                    color: ul_color,
                                });
                            }
                            px += 1.0;
                            on = !on;
                        }
                    }
                    UnderlineStyle::Dashed => {
                        // 3px dashes with 2px gaps.
                        let dash = 3.0_f32;
                        let gap = 2.0_f32;
                        let mut px = x;
                        while px < x + cw {
                            let w = dash.min(x + cw - px);
                            frame.underline_instances.push(BgInstance {
                                pos: [px, underline_y],
                                size: [w, 1.0],
                                color: ul_color,
                            });
                            px += dash + gap;
                        }
                    }
                }
            }

            // Strikethrough.
            if cell.flags.contains(CellFlags::STRIKETHROUGH) {
                let (sr, sg, sb) = resolve_color(effective_fg, true, dyn_fg, theme);
                let strike_y = y + cell_height / 2.0;
                frame.underline_instances.push(BgInstance {
                    pos: [x, strike_y],
                    size: [cw, 1.0],
                    color: [sr as f32, sg as f32, sb as f32, 1.0],
                });
            }

            // Hyperlink underline.
            if cell.hyperlink.is_some() {
                let (hr, hg, hb) = resolve_color(effective_fg, true, dyn_fg, theme);
                let hy = y + baseline + 1.0;
                frame.underline_instances.push(BgInstance {
                    pos: [x, hy],
                    size: [cw, 1.0],
                    color: [hr as f32, hg as f32, hb as f32, 1.0],
                });
            }
        }

        // Text pass: shape the row and emit glyph instances.
        let shaped_glyphs = shaper.shape_row(row.cells(), cols);
        for glyph in &shaped_glyphs {
            // Look up the cell to get color info.
            let cell = match row.cell(glyph.col) {
                Some(c) => c,
                None => continue,
            };

            if cell.c == ' ' || cell.c == '\0' || cell.c == PLACEHOLDER_CHAR {
                continue;
            }

            let inverted = cell.flags.contains(CellFlags::INVERSE);
            let effective_fg = if inverted { &cell.bg } else { &cell.fg };
            let effective_bg = if inverted { &cell.fg } else { &cell.bg };

            let (mut r, mut g, mut b) = resolve_color(effective_fg, true, dyn_fg, theme);

            if cell.flags.contains(CellFlags::DIM) {
                r *= 0.66;
                g *= 0.66;
                b *= 0.66;
            }

            if let Some(min_ratio) = minimum_contrast {
                let (br, bg_c, bb) = resolve_color(effective_bg, false, dyn_bg, theme);
                (r, g, b) = enforce_minimum_contrast(r, g, b, br, bg_c, bb, min_ratio);
            }

            let x = glyph.col as f32 * cell_width + padding_x;
            let color = [r as f32, g as f32, b as f32, 1.0];

            // Use shaped glyph ID or fall back to char-based rendering.
            let entry = if glyph.use_char_fallback {
                let key = GlyphKey {
                    ch: glyph.ch,
                    bold: cell.flags.contains(CellFlags::BOLD),
                    italic: cell.flags.contains(CellFlags::ITALIC),
                };
                atlas.get(key).copied()
            } else {
                let key = ShapedGlyphKey {
                    glyph_id: glyph.glyph_id,
                    font_idx: glyph.font_idx,
                };
                atlas.get_shaped(key).copied()
            };

            if let Some(entry) = entry {
                if entry.size[0] > 0.0 && entry.size[1] > 0.0 {
                    // Snap box-drawing/block element quads to pixel-aligned
                    // cell boundaries so they tile without gaps.
                    let cp = glyph.ch as u32;
                    let is_box = (0x2500..=0x259F).contains(&cp);
                    let (pos, glyph_size) = if is_box {
                        let sx = snap_x(glyph.col);
                        let sw = snap_x(glyph.col + 1) - sx;
                        ([sx, y], [sw, ch])
                    } else {
                        (
                            [
                                x + entry.offset[0] + glyph.x_offset,
                                y + entry.offset[1] - glyph.y_offset,
                            ],
                            entry.size,
                        )
                    };
                    frame.text_instances.push(TextInstance {
                        pos,
                        glyph_size,
                        uv_pos: [entry.uv[0], entry.uv[1]],
                        uv_size: [entry.uv[2], entry.uv[3]],
                        color,
                    });
                }
            }
        }
    }

    // Selection overlay.
    if let Some(sel) = selection {
        for row_idx in 0..rows {
            let sy = snap_y(row_idx);
            let sh = snap_y(row_idx + 1) - sy;
            for col_idx in 0..cols {
                if sel.contains(row_idx, col_idx, cols) {
                    let sx = snap_x(col_idx);
                    let sw = snap_x(col_idx + 1) - sx;
                    frame.overlay_instances.push(BgInstance {
                        pos: [sx, sy],
                        size: [sw, sh],
                        color: [0.6, 0.6, 0.8, 0.3],
                    });
                }
            }
        }
    }

    // Search match highlights.
    if search_active {
        for (i, &(abs_row, col_start, col_end)) in search_matches.iter().enumerate() {
            if let Some(vis_row) = terminal.abs_row_to_visible(abs_row) {
                let is_current = i == search_current;
                let color = if is_current {
                    [1.0, 0.6, 0.0, 0.5]
                } else {
                    [1.0, 1.0, 0.0, 0.25]
                };
                let x = snap_x(col_start);
                let y = snap_y(vis_row);
                let w = snap_x(col_end) - x;
                let h = snap_y(vis_row + 1) - y;
                frame.overlay_instances.push(BgInstance {
                    pos: [x, y],
                    size: [w, h],
                    color,
                });
            }
        }
    }

    // Cursor.
    let cursor = terminal.cursor();
    if cursor.visible && cursor_visible {
        let cx = snap_x(cursor.col);
        let cy = snap_y(cursor.row);
        let ccw = snap_x(cursor.col + 1) - cx;
        let cch = snap_y(cursor.row + 1) - cy;
        let (r, g, b) = resolve_color(&Color::Default, true, dyn_fg, theme);

        let shape = if cursor_at_prompt {
            joitty_terminal::CursorShape::Bar
        } else {
            cursor.shape
        };

        let (cw, ch, cx_off, cy_off) = match shape {
            joitty_terminal::CursorShape::Bar => (2.0, cch, 0.0, 0.0),
            joitty_terminal::CursorShape::Underline => (ccw, 2.0, 0.0, cch - 2.0),
            _ => (ccw, cch, 0.0, 0.0),
        };
        let alpha = match shape {
            joitty_terminal::CursorShape::Bar | joitty_terminal::CursorShape::Underline => 0.8,
            _ => 0.5,
        };
        frame.overlay_instances.push(BgInstance {
            pos: [cx + cx_off, cy + cy_off],
            size: [cw, ch],
            color: [r as f32, g as f32, b as f32, alpha],
        });
    }

    // Vi cursor.
    if vi_active {
        if let Some(vis_row) = terminal.abs_row_to_visible(vi_cursor_row) {
            let cx = snap_x(vi_cursor_col);
            let cy = snap_y(vis_row);
            let vcw = snap_x(vi_cursor_col + 1) - cx;
            let vch = snap_y(vis_row + 1) - cy;
            // Fill.
            frame.overlay_instances.push(BgInstance {
                pos: [cx, cy],
                size: [vcw, vch],
                color: [0.4, 0.8, 0.4, 0.6],
            });
            // Border (top, bottom, left, right edges).
            let bw = 1.5;
            for &(bx, by, bwidth, bheight) in &[
                (cx, cy, vcw, bw),
                (cx, cy + vch - bw, vcw, bw),
                (cx, cy, bw, vch),
                (cx + vcw - bw, cy, bw, vch),
            ] {
                frame.overlay_instances.push(BgInstance {
                    pos: [bx, by],
                    size: [bwidth, bheight],
                    color: [0.4, 0.9, 0.4, 0.9],
                });
            }
        }
    }

    // Visual bell flash (covers entire surface including padding).
    if bell_flash > 0.0 {
        let total_w = cols as f32 * cell_width + padding_x * 2.0;
        let total_h = rows as f32 * cell_height + padding_y * 2.0;
        frame.overlay_instances.push(BgInstance {
            pos: [0.0, 0.0],
            size: [total_w, total_h],
            color: [1.0, 1.0, 1.0, bell_flash as f32 * 0.15],
        });
    }
}
