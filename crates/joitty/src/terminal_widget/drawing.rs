use pango::prelude::{FontExt, FontMapExt};
use pango::FontDescription;
use pangocairo::functions::{create_layout, show_layout};

use joitty_renderer::{
    box_drawing_primitives, enforce_minimum_contrast, resolve_color, BoxDrawingPrimitive,
    CellMetrics,
};

use super::palette::{fuzzy_matches, palette_entries};
use super::vi_mode::ViVisualMode;
use super::TerminalState;

pub(crate) fn measure_font(font_desc: &FontDescription) -> CellMetrics {
    let font_map = pangocairo::FontMap::default();
    let context = font_map.create_context();
    context.set_font_description(Some(font_desc));

    let metrics = context.metrics(Some(font_desc), None);

    let cell_width = (metrics.approximate_char_width() as f64) / pango::SCALE as f64;
    let ascent = (metrics.ascent() as f64) / pango::SCALE as f64;
    let descent = (metrics.descent() as f64) / pango::SCALE as f64;
    let cell_height = ascent + descent;

    let size = font_desc.size() as f64 / pango::SCALE as f64;

    // Log the resolved font for debugging.
    let resolved_family = context
        .load_font(font_desc)
        .map(|f| f.describe().family().unwrap_or_default().to_string())
        .unwrap_or_default();
    tracing::info!(
        requested = %font_desc.family().unwrap_or_default(),
        resolved = %resolved_family,
        cell_width,
        cell_height,
        ascent,
        descent,
        font_size = size,
        "font metrics computed"
    );

    CellMetrics {
        cell_width,
        cell_height,
        baseline: ascent,
        font_size: size,
    }
}

pub(crate) fn draw_terminal(
    cr: &gtk4::cairo::Context,
    _width: i32,
    _height: i32,
    state: &TerminalState,
) {
    let terminal = &state.terminal;
    let metrics = &state.metrics;

    // Get dynamic default colors from terminal (set via OSC 10/11).
    let dyn_fg = terminal.default_foreground();
    let dyn_bg = terminal.default_background();

    // Draw background.
    let (bg_r, bg_g, bg_b) =
        resolve_color(&joitty_terminal::Color::Default, false, dyn_bg, state.theme);
    cr.set_source_rgb(bg_r, bg_g, bg_b);
    cr.paint().ok();

    // Apply smooth scroll pixel offset.
    let scroll_offset = state.scroll_pixel_offset;
    if scroll_offset.abs() > 0.5 {
        cr.save().ok();
        // Clip to the terminal area so partially-scrolled rows don't bleed.
        let total_h = terminal.rows() as f64 * metrics.cell_height;
        let total_w = terminal.cols() as f64 * metrics.cell_width;
        cr.rectangle(0.0, 0.0, total_w, total_h);
        cr.clip();
        cr.translate(0.0, -scroll_offset);
    }

    let layout = create_layout(cr);
    layout.set_font_description(Some(&state.font_desc));

    // Draw each visible cell (using display_row for scrollback support).
    for row_idx in 0..terminal.rows() {
        let Some(row) = terminal.display_row(row_idx) else {
            continue;
        };

        let y = row_idx as f64 * metrics.cell_height;

        for col_idx in 0..terminal.cols() {
            let Some(cell) = row.cell(col_idx) else {
                continue;
            };

            // Skip spacer cells for wide characters.
            if cell
                .flags
                .contains(joitty_terminal::CellFlags::WIDE_CHAR_SPACER)
            {
                continue;
            }

            let x = col_idx as f64 * metrics.cell_width;

            // Draw cell background if not default.
            let effective_bg = if cell.flags.contains(joitty_terminal::CellFlags::INVERSE) {
                &cell.fg
            } else {
                &cell.bg
            };

            if *effective_bg != joitty_terminal::Color::Default {
                let (r, g, b) = resolve_color(effective_bg, false, dyn_bg, state.theme);
                cr.set_source_rgb(r, g, b);
                // Snap to pixel boundaries to avoid sub-pixel gaps between cells.
                let x0 = x.floor();
                let y0 = y.floor();
                let x1 = (x + metrics.cell_width).ceil();
                let y1 = (y + metrics.cell_height).ceil();
                cr.rectangle(x0, y0, x1 - x0, y1 - y0);
                cr.fill().ok();
            }

            // Draw character.
            if cell.c != ' ' {
                let effective_fg = if cell.flags.contains(joitty_terminal::CellFlags::INVERSE) {
                    &cell.bg
                } else {
                    &cell.fg
                };

                let (mut r, mut g, mut b) = resolve_color(effective_fg, true, dyn_fg, state.theme);
                if cell.flags.contains(joitty_terminal::CellFlags::DIM) {
                    r *= 0.66;
                    g *= 0.66;
                    b *= 0.66;
                }
                // Enforce minimum contrast if configured.
                if let Some(min_ratio) = state.minimum_contrast {
                    let (br, bg_c, bb) = resolve_color(effective_bg, false, dyn_bg, state.theme);
                    (r, g, b) = enforce_minimum_contrast(r, g, b, br, bg_c, bb, min_ratio);
                }
                cr.set_source_rgb(r, g, b);

                // Try custom box-drawing/block element rendering first.
                // Snap cell rectangle to pixel boundaries so adjacent cells
                // share exact edges — eliminates sub-pixel gaps.
                let bx = x.floor();
                let by = y.floor();
                let bw = (x + metrics.cell_width).ceil() - bx;
                let bh = (y + metrics.cell_height).ceil() - by;
                if let Some(primitive) = box_drawing_primitives(cell.c, bx, by, bw, bh) {
                    match primitive {
                        BoxDrawingPrimitive::Lines(ref lines) => {
                            for line in lines {
                                cr.set_line_width(line.thickness);
                                cr.move_to(line.x1, line.y1);
                                cr.line_to(line.x2, line.y2);
                                cr.stroke().ok();
                            }
                        }
                        BoxDrawingPrimitive::Rects(ref rects) => {
                            for rect in rects {
                                if rect.alpha < 1.0 {
                                    cr.set_source_rgba(r, g, b, rect.alpha);
                                }
                                cr.rectangle(rect.x, rect.y, rect.w, rect.h);
                                cr.fill().ok();
                                if rect.alpha < 1.0 {
                                    cr.set_source_rgb(r, g, b);
                                }
                            }
                        }
                        BoxDrawingPrimitive::LinesAndArcs(ref lines, ref arcs) => {
                            for line in lines {
                                cr.set_line_width(line.thickness);
                                cr.move_to(line.x1, line.y1);
                                cr.line_to(line.x2, line.y2);
                                cr.stroke().ok();
                            }
                            for arc in arcs {
                                cr.set_line_width(arc.thickness);
                                cr.arc(arc.cx, arc.cy, arc.radius, arc.angle1, arc.angle2);
                                cr.stroke().ok();
                            }
                        }
                    }
                } else {
                    // Pango text rendering path.
                    // Build text string including any combining characters.
                    if let Some(ref comb) = cell.combining {
                        let mut s = String::with_capacity(4 + comb.len() * 4);
                        s.push(cell.c);
                        for &ch in comb.iter() {
                            s.push(ch);
                        }
                        layout.set_text(&s);
                    } else {
                        let mut text_buf = [0u8; 4];
                        let text = cell.c.encode_utf8(&mut text_buf);
                        layout.set_text(text);
                    }

                    // Apply bold/italic via pango attributes.
                    let attr_list = pango::AttrList::new();
                    if cell.flags.contains(joitty_terminal::CellFlags::BOLD) {
                        attr_list.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
                    }
                    if cell.flags.contains(joitty_terminal::CellFlags::ITALIC) {
                        attr_list.insert(pango::AttrInt::new_style(pango::Style::Italic));
                    }
                    layout.set_attributes(Some(&attr_list));

                    // Check for codepoint_map font override.
                    let codepoint_font = state
                        .font_config
                        .family_for_codepoint(cell.c)
                        .and_then(|family| state.codepoint_font_descs.get(family));

                    // Check if this is a Nerd Font symbol that needs scaling.
                    let needs_scaling = joitty_font::is_nerd_font_symbol(cell.c);

                    if codepoint_font.is_some() || needs_scaling {
                        // Apply font override if present.
                        if let Some(override_desc) = codepoint_font {
                            layout.set_font_description(Some(override_desc));
                        }

                        // Use ink extents for the actual glyph bounds (ignoring
                        // Pango's line spacing which inflates pixel_size()).
                        let (ink_rect, _logical_rect) = layout.pixel_extents();
                        let glyph_w = ink_rect.width() as f64;
                        let glyph_h = ink_rect.height() as f64;

                        if glyph_w > 0.0 && glyph_h > 0.0 {
                            let scale_x = metrics.cell_width / glyph_w;
                            let scale_y = metrics.cell_height / glyph_h;
                            let scale = scale_x.min(scale_y);

                            if scale > 1.05 {
                                let scaled_w = glyph_w * scale;
                                let scaled_h = glyph_h * scale;
                                let offset_x = (metrics.cell_width - scaled_w) / 2.0;
                                let offset_y = (metrics.cell_height - scaled_h) / 2.0;

                                cr.save().ok();
                                cr.translate(
                                    x + offset_x - ink_rect.x() as f64 * scale,
                                    y + offset_y - ink_rect.y() as f64 * scale,
                                );
                                cr.scale(scale, scale);
                                show_layout(cr, &layout);
                                cr.restore().ok();
                            } else {
                                cr.move_to(x, y);
                                show_layout(cr, &layout);
                            }
                        } else {
                            cr.move_to(x, y);
                            show_layout(cr, &layout);
                        }

                        // Restore the default font description if we overrode it.
                        if codepoint_font.is_some() {
                            layout.set_font_description(Some(&state.font_desc));
                        }
                    } else {
                        cr.move_to(x, y);
                        show_layout(cr, &layout);
                    }
                }
            }

            // Draw SGR underline (various styles).
            if cell.flags.contains(joitty_terminal::CellFlags::UNDERLINE) {
                // Use underline color if set, otherwise foreground.
                let ul_color = if cell.underline_color != joitty_terminal::Color::Default {
                    &cell.underline_color
                } else if cell.flags.contains(joitty_terminal::CellFlags::INVERSE) {
                    &cell.bg
                } else {
                    &cell.fg
                };
                let (ur, ug, ub) = resolve_color(ul_color, true, dyn_fg, state.theme);
                cr.set_source_rgb(ur, ug, ub);
                let underline_y = y + metrics.baseline + 1.0;
                let cell_w = metrics.cell_width;

                match cell.underline_style {
                    joitty_terminal::UnderlineStyle::Single => {
                        cr.set_line_width(1.0);
                        cr.move_to(x, underline_y);
                        cr.line_to(x + cell_w, underline_y);
                        cr.stroke().ok();
                    }
                    joitty_terminal::UnderlineStyle::Double => {
                        cr.set_line_width(1.0);
                        cr.move_to(x, underline_y);
                        cr.line_to(x + cell_w, underline_y);
                        cr.stroke().ok();
                        cr.move_to(x, underline_y + 2.0);
                        cr.line_to(x + cell_w, underline_y + 2.0);
                        cr.stroke().ok();
                    }
                    joitty_terminal::UnderlineStyle::Curly => {
                        cr.set_line_width(1.0);
                        let segments = 8;
                        let amplitude = 1.5;
                        let seg_w = cell_w / segments as f64;
                        cr.move_to(x, underline_y);
                        for s in 0..segments {
                            let x0 = x + s as f64 * seg_w;
                            let x1 = x0 + seg_w;
                            let xm = (x0 + x1) / 2.0;
                            let dir = if s % 2 == 0 { -amplitude } else { amplitude };
                            cr.curve_to(
                                xm,
                                underline_y + dir,
                                xm,
                                underline_y + dir,
                                x1,
                                underline_y,
                            );
                        }
                        cr.stroke().ok();
                    }
                    joitty_terminal::UnderlineStyle::Dotted => {
                        cr.set_line_width(1.0);
                        let dot_spacing = 3.0;
                        let mut dx = x + 0.5;
                        while dx < x + cell_w {
                            cr.rectangle(dx, underline_y - 0.5, 1.0, 1.0);
                            dx += dot_spacing;
                        }
                        cr.fill().ok();
                    }
                    joitty_terminal::UnderlineStyle::Dashed => {
                        cr.set_line_width(1.0);
                        cr.set_dash(&[3.0, 2.0], 0.0);
                        cr.move_to(x, underline_y);
                        cr.line_to(x + cell_w, underline_y);
                        cr.stroke().ok();
                        cr.set_dash(&[], 0.0);
                    }
                }
            }

            // Draw strikethrough.
            if cell
                .flags
                .contains(joitty_terminal::CellFlags::STRIKETHROUGH)
            {
                let effective_fg = if cell.flags.contains(joitty_terminal::CellFlags::INVERSE) {
                    &cell.bg
                } else {
                    &cell.fg
                };
                let (sr, sg, sb) = resolve_color(effective_fg, true, dyn_fg, state.theme);
                cr.set_source_rgb(sr, sg, sb);
                cr.set_line_width(1.0);
                let strike_y = y + metrics.cell_height / 2.0;
                cr.move_to(x, strike_y);
                cr.line_to(x + metrics.cell_width, strike_y);
                cr.stroke().ok();
            }

            // Draw underline for hyperlinked cells.
            if cell.hyperlink.is_some() {
                let effective_fg = if cell.flags.contains(joitty_terminal::CellFlags::INVERSE) {
                    &cell.bg
                } else {
                    &cell.fg
                };
                let (r, g, b) = resolve_color(effective_fg, true, dyn_fg, state.theme);
                cr.set_source_rgb(r, g, b);
                cr.set_line_width(1.0);
                let underline_y = y + metrics.baseline + 1.0;
                cr.move_to(x, underline_y);
                cr.line_to(x + metrics.cell_width, underline_y);
                cr.stroke().ok();
            }
        }
    }

    // Draw Kitty graphics image placements.
    for placement in terminal.placements() {
        let Some(img) = terminal.images().get(&placement.image_id) else {
            continue;
        };
        let Some(vis_row) = terminal.abs_row_to_visible(placement.abs_row) else {
            continue;
        };

        let x = placement.col as f64 * metrics.cell_width + placement.x_offset as f64;
        let y = vis_row as f64 * metrics.cell_height + placement.y_offset as f64;

        // Determine display size: use explicit columns/rows if given, else use image pixel size.
        let display_w = if placement.columns > 0 {
            placement.columns as f64 * metrics.cell_width
        } else {
            img.width as f64
        };
        let display_h = if placement.rows > 0 {
            placement.rows as f64 * metrics.cell_height
        } else {
            img.height as f64
        };

        // Cairo expects pre-multiplied alpha in ARGB32 format (native endian).
        // Our data is RGBA (non-premultiplied). Convert to Cairo's format.
        let stride = gtk4::cairo::Format::ARgb32
            .stride_for_width(img.width)
            .unwrap_or(img.width as i32 * 4);
        let mut cairo_data = vec![0u8; (stride as u32 * img.height) as usize];
        for py in 0..img.height {
            for px in 0..img.width {
                let src = (py * img.width + px) as usize * 4;
                let dst = (py as i32 * stride + px as i32 * 4) as usize;
                if src + 3 < img.data.len() && dst + 3 < cairo_data.len() {
                    let r = img.data[src] as u32;
                    let g = img.data[src + 1] as u32;
                    let b = img.data[src + 2] as u32;
                    let a = img.data[src + 3] as u32;
                    // Pre-multiply alpha.
                    let pr = (r * a / 255) as u8;
                    let pg = (g * a / 255) as u8;
                    let pb = (b * a / 255) as u8;
                    // Cairo ARGB32 is stored as native-endian u32: 0xAARRGGBB.
                    let pixel = (a << 24) | ((pr as u32) << 16) | ((pg as u32) << 8) | pb as u32;
                    let bytes = pixel.to_ne_bytes();
                    cairo_data[dst..dst + 4].copy_from_slice(&bytes);
                }
            }
        }

        if let Ok(surface) = gtk4::cairo::ImageSurface::create_for_data(
            cairo_data,
            gtk4::cairo::Format::ARgb32,
            img.width as i32,
            img.height as i32,
            stride,
        ) {
            cr.save().ok();
            cr.translate(x, y);
            let scale_x = display_w / img.width as f64;
            let scale_y = display_h / img.height as f64;
            cr.scale(scale_x, scale_y);
            let _ = cr.set_source_surface(&surface, 0.0, 0.0);
            cr.paint().ok();
            cr.restore().ok();
        }
    }

    // Draw selection highlight.
    if let Some(ref sel) = state.selection {
        // Selection color: semi-transparent white.
        cr.set_source_rgba(0.6, 0.6, 0.8, 0.3);
        for row_idx in 0..terminal.rows() {
            for col_idx in 0..terminal.cols() {
                if sel.contains(row_idx, col_idx, terminal.cols()) {
                    let x = col_idx as f64 * metrics.cell_width;
                    let y = row_idx as f64 * metrics.cell_height;
                    cr.rectangle(x, y, metrics.cell_width, metrics.cell_height);
                }
            }
        }
        cr.fill().ok();
    }

    // Draw search match highlights.
    if state.search.active && !state.search.matches.is_empty() {
        for (i, &(abs_row, col_start, col_end)) in state.search.matches.iter().enumerate() {
            if let Some(vis_row) = terminal.abs_row_to_visible(abs_row) {
                let is_current = i == state.search.current;
                if is_current {
                    // Current match: bright orange highlight.
                    cr.set_source_rgba(1.0, 0.6, 0.0, 0.5);
                } else {
                    // Other matches: yellow highlight.
                    cr.set_source_rgba(1.0, 1.0, 0.0, 0.25);
                }
                let y = vis_row as f64 * metrics.cell_height;
                let x = col_start as f64 * metrics.cell_width;
                let w = (col_end - col_start) as f64 * metrics.cell_width;
                cr.rectangle(x, y, w, metrics.cell_height);
                cr.fill().ok();
            }
        }
    }

    // Draw cursor (respecting blink state).
    let cursor = terminal.cursor();
    let cursor_blink_on = !state.cursor_blink || state.cursor_blink_visible;
    if cursor.visible && cursor_blink_on {
        let cx = cursor.col as f64 * metrics.cell_width;
        let cy = cursor.row as f64 * metrics.cell_height;
        let (r, g, b) = resolve_color(&joitty_terminal::Color::Default, true, dyn_fg, state.theme);

        // Use beam cursor at prompt, otherwise use the cursor's configured shape.
        let shape = if terminal.at_prompt() {
            joitty_terminal::CursorShape::Bar
        } else {
            cursor.shape
        };

        match shape {
            joitty_terminal::CursorShape::Bar => {
                cr.set_source_rgba(r, g, b, 0.8);
                cr.rectangle(cx, cy, 2.0, metrics.cell_height);
                cr.fill().ok();
            }
            joitty_terminal::CursorShape::Underline => {
                cr.set_source_rgba(r, g, b, 0.8);
                cr.rectangle(cx, cy + metrics.cell_height - 2.0, metrics.cell_width, 2.0);
                cr.fill().ok();
            }
            _ => {
                // Block cursor (default).
                cr.set_source_rgba(r, g, b, 0.5);
                cr.rectangle(cx, cy, metrics.cell_width, metrics.cell_height);
                cr.fill().ok();
            }
        }
    }

    // Draw Vi cursor (block highlight at Vi cursor position).
    if state.vi.active {
        if let Some(vis_row) = terminal.abs_row_to_visible(state.vi.cursor_row) {
            let cx = state.vi.cursor_col as f64 * metrics.cell_width;
            let cy = vis_row as f64 * metrics.cell_height;
            // Solid block cursor for Vi mode.
            cr.set_source_rgba(0.4, 0.8, 0.4, 0.6);
            cr.rectangle(cx, cy, metrics.cell_width, metrics.cell_height);
            cr.fill().ok();
            // Border.
            cr.set_source_rgba(0.4, 0.9, 0.4, 0.9);
            cr.set_line_width(1.5);
            cr.rectangle(cx, cy, metrics.cell_width, metrics.cell_height);
            cr.stroke().ok();
        }
    }

    // Restore Cairo state if smooth scroll was applied.
    if scroll_offset.abs() > 0.5 {
        cr.restore().ok();
    }

    // Draw Vi mode indicator bar.
    if state.vi.active {
        let bar_height = metrics.cell_height + 8.0;
        let total_h = terminal.rows() as f64 * metrics.cell_height;
        let total_w = terminal.cols() as f64 * metrics.cell_width;
        let bar_y = if state.vi.search_active {
            // When search is active, draw above the search bar.
            total_h - bar_height * 2.0
        } else {
            total_h - bar_height
        };

        // Background.
        cr.set_source_rgba(0.15, 0.2, 0.15, 0.92);
        cr.rectangle(0.0, bar_y, total_w, bar_height);
        cr.fill().ok();

        let layout = create_layout(cr);
        layout.set_font_description(Some(&state.font_desc));

        // Mode label.
        let mode_text = match state.vi.visual {
            Some(ViVisualMode::Char) => "-- VISUAL --",
            Some(ViVisualMode::Line) => "-- VISUAL LINE --",
            None => "-- NORMAL --",
        };
        cr.set_source_rgb(0.4, 0.9, 0.4);
        layout.set_text(mode_text);
        cr.move_to(4.0, bar_y + 4.0);
        show_layout(cr, &layout);

        // Position info (right side).
        let pos_text = format!("{}:{}", state.vi.cursor_row, state.vi.cursor_col);
        layout.set_text(&pos_text);
        let (pw, _) = layout.pixel_size();
        cr.set_source_rgba(0.6, 0.8, 0.6, 0.8);
        cr.move_to(total_w - pw as f64 - 8.0, bar_y + 4.0);
        show_layout(cr, &layout);
    }

    // Draw Vi search bar.
    if state.vi.active && state.vi.search_active {
        let bar_height = metrics.cell_height + 8.0;
        let total_h = terminal.rows() as f64 * metrics.cell_height;
        let total_w = terminal.cols() as f64 * metrics.cell_width;
        let bar_y = total_h - bar_height;

        cr.set_source_rgba(0.1, 0.1, 0.15, 0.92);
        cr.rectangle(0.0, bar_y, total_w, bar_height);
        cr.fill().ok();

        let layout = create_layout(cr);
        layout.set_font_description(Some(&state.font_desc));

        let prefix = if state.vi.search_forward { "/" } else { "?" };
        let display_text = format!("{}{}", prefix, state.vi.search_query);
        layout.set_text(&display_text);
        cr.set_source_rgb(0.9, 0.9, 0.9);
        cr.move_to(4.0, bar_y + 4.0);
        show_layout(cr, &layout);

        // Cursor.
        let (cursor_w, _) = layout.pixel_size();
        cr.set_source_rgba(0.9, 0.9, 0.9, 0.8);
        cr.rectangle(
            4.0 + cursor_w as f64,
            bar_y + 3.0,
            1.5,
            metrics.cell_height + 2.0,
        );
        cr.fill().ok();
    }

    // Draw search bar overlay at the bottom.
    if state.search.active {
        let bar_height = metrics.cell_height + 8.0;
        let total_h = terminal.rows() as f64 * metrics.cell_height;
        let total_w = terminal.cols() as f64 * metrics.cell_width;
        let bar_y = total_h - bar_height;

        // Semi-transparent dark background.
        cr.set_source_rgba(0.1, 0.1, 0.15, 0.92);
        cr.rectangle(0.0, bar_y, total_w, bar_height);
        cr.fill().ok();

        // Search text.
        let search_layout = create_layout(cr);
        search_layout.set_font_description(Some(&state.font_desc));

        let match_info = if state.search.matches.is_empty() {
            if state.search.query.is_empty() {
                String::new()
            } else {
                " (no matches)".to_string()
            }
        } else {
            format!(
                " ({}/{})",
                state.search.current + 1,
                state.search.matches.len()
            )
        };
        let mode_indicator = if state.search.regex_mode { "[.*] " } else { "" };
        let display_text = format!(
            "Search: {}{}{}",
            mode_indicator, state.search.query, match_info
        );
        search_layout.set_text(&display_text);

        cr.set_source_rgb(0.9, 0.9, 0.9);
        cr.move_to(4.0, bar_y + 4.0);
        show_layout(cr, &search_layout);

        // Draw cursor in search bar.
        let prefix = format!("Search: {}{}", mode_indicator, state.search.query);
        search_layout.set_text(&prefix);
        let (cursor_w, _) = search_layout.pixel_size();
        cr.set_source_rgba(0.9, 0.9, 0.9, 0.8);
        cr.rectangle(
            4.0 + cursor_w as f64,
            bar_y + 3.0,
            1.5,
            metrics.cell_height + 2.0,
        );
        cr.fill().ok();
    }

    // Draw command palette overlay.
    if state.palette.active {
        let total_h = terminal.rows() as f64 * metrics.cell_height;
        let total_w = terminal.cols() as f64 * metrics.cell_width;
        let entries = palette_entries(&state.palette_commands);
        let filtered: Vec<_> = entries
            .iter()
            .filter(|e| fuzzy_matches(&state.palette.query, e.label()))
            .collect();

        let row_h = metrics.cell_height + 4.0;
        let input_h = row_h + 4.0;
        let max_visible = filtered.len().min(12);
        let palette_h = input_h + max_visible as f64 * row_h + 4.0;
        let palette_w = (total_w * 0.6).clamp(250.0, 500.0);
        let palette_x = (total_w - palette_w) / 2.0;
        let palette_y = total_h * 0.15;

        // Background.
        cr.set_source_rgba(0.12, 0.12, 0.16, 0.95);
        cr.rectangle(palette_x, palette_y, palette_w, palette_h);
        cr.fill().ok();

        // Border.
        cr.set_source_rgba(0.4, 0.4, 0.5, 0.6);
        cr.set_line_width(1.0);
        cr.rectangle(palette_x, palette_y, palette_w, palette_h);
        cr.stroke().ok();

        let layout = create_layout(cr);
        layout.set_font_description(Some(&state.font_desc));

        // Input field.
        let input_text = if state.palette.query.is_empty() {
            "> type to filter...".to_string()
        } else {
            format!("> {}", state.palette.query)
        };
        layout.set_text(&input_text);
        if state.palette.query.is_empty() {
            cr.set_source_rgba(0.5, 0.5, 0.6, 0.8);
        } else {
            cr.set_source_rgb(0.9, 0.9, 0.9);
        }
        cr.move_to(palette_x + 8.0, palette_y + 4.0);
        show_layout(cr, &layout);

        // Separator line.
        cr.set_source_rgba(0.4, 0.4, 0.5, 0.4);
        cr.set_line_width(1.0);
        cr.move_to(palette_x, palette_y + input_h);
        cr.line_to(palette_x + palette_w, palette_y + input_h);
        cr.stroke().ok();

        // Entries.
        for (i, entry) in filtered.iter().take(max_visible).enumerate() {
            let ey = palette_y + input_h + i as f64 * row_h + 2.0;

            // Highlight selected row.
            if i == state.palette.selected {
                cr.set_source_rgba(0.3, 0.3, 0.5, 0.5);
                cr.rectangle(palette_x + 1.0, ey - 1.0, palette_w - 2.0, row_h);
                cr.fill().ok();
            }

            // Label.
            layout.set_text(entry.label());
            cr.set_source_rgb(0.85, 0.85, 0.9);
            cr.move_to(palette_x + 12.0, ey + 2.0);
            show_layout(cr, &layout);

            // Shortcut hint (right-aligned).
            let shortcut = entry.shortcut();
            if !shortcut.is_empty() {
                layout.set_text(shortcut);
                let (sw, _) = layout.pixel_size();
                cr.set_source_rgba(0.5, 0.5, 0.6, 0.8);
                cr.move_to(palette_x + palette_w - sw as f64 - 8.0, ey + 2.0);
                show_layout(cr, &layout);
            }
        }
    }

    // Draw visual bell flash overlay.
    if state.bell_flash > 0.0 {
        let total_h = terminal.rows() as f64 * metrics.cell_height;
        let total_w = terminal.cols() as f64 * metrics.cell_width;
        cr.set_source_rgba(1.0, 1.0, 1.0, state.bell_flash * 0.15);
        cr.rectangle(0.0, 0.0, total_w, total_h);
        cr.fill().ok();
    }

    // Draw terminal inspector panel.
    if state.inspector.active {
        let total_h = terminal.rows() as f64 * metrics.cell_height;
        let total_w = terminal.cols() as f64 * metrics.cell_width;

        let panel_w = (total_w * 0.4).clamp(200.0, 350.0);
        let panel_x = total_w - panel_w;
        let panel_y = 0.0;
        let panel_h = total_h;

        // Background.
        cr.set_source_rgba(0.08, 0.08, 0.12, 0.92);
        cr.rectangle(panel_x, panel_y, panel_w, panel_h);
        cr.fill().ok();

        // Left border.
        cr.set_source_rgba(0.4, 0.4, 0.5, 0.6);
        cr.set_line_width(1.0);
        cr.move_to(panel_x, panel_y);
        cr.line_to(panel_x, panel_y + panel_h);
        cr.stroke().ok();

        let layout = create_layout(cr);
        layout.set_font_description(Some(&state.font_desc));
        let line_h = metrics.cell_height + 2.0;
        let left = panel_x + 8.0;
        let mut cy = panel_y + 6.0;

        // Title.
        cr.set_source_rgb(0.9, 0.7, 0.3);
        layout.set_text("Terminal Inspector");
        cr.move_to(left, cy);
        show_layout(cr, &layout);
        cy += line_h + 4.0;

        // Separator.
        cr.set_source_rgba(0.4, 0.4, 0.5, 0.4);
        cr.move_to(panel_x + 4.0, cy);
        cr.line_to(panel_x + panel_w - 4.0, cy);
        cr.stroke().ok();
        cy += 6.0;

        // Grid info.
        let cursor = terminal.cursor();
        let mode = terminal.mode();

        let info_lines = [
            format!("Grid: {}x{}", terminal.cols(), terminal.rows()),
            format!("Cursor: ({}, {})", cursor.col, cursor.row),
            format!(
                "Cursor shape: {:?}{}",
                cursor.shape,
                if terminal.at_prompt() {
                    " (prompt: bar)"
                } else {
                    ""
                }
            ),
            format!("Cursor visible: {}", cursor.visible),
            format!("Display offset: {}", terminal.display_offset()),
            format!("Scrollback: {} lines", terminal.grid().scrollback_len()),
            format!(
                "Alt screen: {}",
                mode.contains(joitty_terminal::TerminalMode::ALT_SCREEN)
            ),
            format!(
                "App cursor: {}",
                mode.contains(joitty_terminal::TerminalMode::APP_CURSOR)
            ),
            format!(
                "Origin mode: {}",
                mode.contains(joitty_terminal::TerminalMode::ORIGIN)
            ),
            format!(
                "Line wrap: {}",
                mode.contains(joitty_terminal::TerminalMode::LINE_WRAP)
            ),
            format!(
                "Bracketed paste: {}",
                mode.contains(joitty_terminal::TerminalMode::BRACKETED_PASTE)
            ),
            format!(
                "Mouse mode: {}",
                if mode.contains(joitty_terminal::TerminalMode::MOUSE_MOTION) {
                    "motion"
                } else if mode.contains(joitty_terminal::TerminalMode::MOUSE_DRAG) {
                    "drag"
                } else if mode.contains(joitty_terminal::TerminalMode::MOUSE_REPORT_CLICK) {
                    "click"
                } else {
                    "off"
                }
            ),
            format!(
                "SGR mouse: {}",
                mode.contains(joitty_terminal::TerminalMode::SGR_MOUSE)
            ),
            format!("Kitty keyboard: flags={}", terminal.kitty_keyboard_flags()),
        ];

        cr.set_source_rgb(0.8, 0.8, 0.85);
        for line in &info_lines {
            layout.set_text(line);
            cr.move_to(left, cy);
            show_layout(cr, &layout);
            cy += line_h;
        }

        // Separator.
        cy += 4.0;
        cr.set_source_rgba(0.4, 0.4, 0.5, 0.4);
        cr.move_to(panel_x + 4.0, cy);
        cr.line_to(panel_x + panel_w - 4.0, cy);
        cr.stroke().ok();
        cy += 6.0;

        // Cell info at cursor position.
        cr.set_source_rgb(0.9, 0.7, 0.3);
        layout.set_text("Cell at cursor:");
        cr.move_to(left, cy);
        show_layout(cr, &layout);
        cy += line_h + 2.0;

        cr.set_source_rgb(0.8, 0.8, 0.85);
        if let Some(row) = terminal.display_row(cursor.row) {
            if let Some(cell) = row.cell(cursor.col) {
                let cell_lines = [
                    format!("Char: {:?} (U+{:04X})", cell.c, cell.c as u32),
                    format!("FG: {:?}", cell.fg),
                    format!("BG: {:?}", cell.bg),
                    format!("Flags: {:?}", cell.flags),
                    if cell.flags.contains(joitty_terminal::CellFlags::UNDERLINE) {
                        format!("Underline: {:?}", cell.underline_style)
                    } else {
                        "Underline: none".to_string()
                    },
                    if let Some(ref comb) = cell.combining {
                        format!("Combining: {:?}", comb)
                    } else {
                        "Combining: none".to_string()
                    },
                    if let Some(ref link) = cell.hyperlink {
                        format!("Link: {}", link)
                    } else {
                        "Link: none".to_string()
                    },
                ];
                for line in &cell_lines {
                    layout.set_text(line);
                    cr.move_to(left, cy);
                    show_layout(cr, &layout);
                    cy += line_h;
                }
            }
        }

        // Font info.
        cy += 4.0;
        cr.set_source_rgba(0.4, 0.4, 0.5, 0.4);
        cr.move_to(panel_x + 4.0, cy);
        cr.line_to(panel_x + panel_w - 4.0, cy);
        cr.stroke().ok();
        cy += 6.0;

        cr.set_source_rgb(0.9, 0.7, 0.3);
        layout.set_text("Font:");
        cr.move_to(left, cy);
        show_layout(cr, &layout);
        cy += line_h + 2.0;

        cr.set_source_rgb(0.8, 0.8, 0.85);
        let font_lines = [
            format!("Family: {}", state.font_desc.family().unwrap_or_default()),
            format!("Size: {:.1}pt", metrics.font_size),
            format!(
                "Cell: {:.1}x{:.1}px",
                metrics.cell_width, metrics.cell_height
            ),
            format!("Baseline: {:.1}px", metrics.baseline),
        ];
        for line in &font_lines {
            layout.set_text(line);
            cr.move_to(left, cy);
            show_layout(cr, &layout);
            cy += line_h;
        }

        // CWD.
        if let Some(ref cwd) = state.cwd {
            cy += 4.0;
            cr.set_source_rgba(0.4, 0.4, 0.5, 0.4);
            cr.move_to(panel_x + 4.0, cy);
            cr.line_to(panel_x + panel_w - 4.0, cy);
            cr.stroke().ok();
            cy += 6.0;

            cr.set_source_rgb(0.8, 0.8, 0.85);
            layout.set_text(&format!("CWD: {}", cwd));
            cr.move_to(left, cy);
            show_layout(cr, &layout);
            cy += line_h;
        }

        // Color palette visualization.
        cy += 4.0;
        cr.set_source_rgba(0.4, 0.4, 0.5, 0.4);
        cr.move_to(panel_x + 4.0, cy);
        cr.line_to(panel_x + panel_w - 4.0, cy);
        cr.stroke().ok();
        cy += 6.0;

        cr.set_source_rgb(0.9, 0.7, 0.3);
        layout.set_text("Color Palette:");
        cr.move_to(left, cy);
        show_layout(cr, &layout);
        cy += line_h + 2.0;

        // Draw the 16 ANSI colors as two rows of 8 swatches.
        let swatch_size = ((panel_w - 24.0) / 8.0).min(20.0);
        let swatch_gap = 2.0;
        for row_i in 0..2u8 {
            for col_i in 0..8u8 {
                let idx = row_i * 8 + col_i;
                let color = joitty_terminal::Color::Indexed(idx);
                let (r, g, b) = resolve_color(&color, true, dyn_fg, state.theme);
                cr.set_source_rgb(r, g, b);
                let sx = left + col_i as f64 * (swatch_size + swatch_gap);
                let sy = cy + row_i as f64 * (swatch_size + swatch_gap);
                cr.rectangle(sx, sy, swatch_size, swatch_size);
                cr.fill().ok();
            }
        }
        cy += 2.0 * (swatch_size + swatch_gap) + 4.0;

        // Show the color names below.
        cr.set_source_rgb(0.6, 0.6, 0.65);
        let color_names = ["blk", "red", "grn", "yel", "blu", "mag", "cyn", "wht"];
        layout.set_text(&color_names.join("  "));
        cr.move_to(left, cy);
        show_layout(cr, &layout);
    }

    // Draw notification toast (config errors, etc.).
    if let Some(ref msg) = state.notification {
        let total_w = terminal.cols() as f64 * metrics.cell_width;
        let layout = create_layout(cr);
        layout.set_font_description(Some(&state.font_desc));
        layout.set_text(msg);
        let (text_w, text_h) = layout.pixel_size();
        let pad = 8.0;
        let box_w = text_w as f64 + pad * 2.0;
        let box_h = text_h as f64 + pad * 2.0;
        let box_x = total_w - box_w - 8.0;
        let box_y = 8.0;
        cr.set_source_rgba(0.6, 0.15, 0.15, 0.92);
        cr.rectangle(box_x, box_y, box_w, box_h);
        cr.fill().ok();
        cr.set_source_rgb(1.0, 0.9, 0.9);
        cr.move_to(box_x + pad, box_y + pad);
        show_layout(cr, &layout);
    }
}

/// Draw UI overlays (vi bar, search bar, palette, inspector, bell flash) via Cairo.
/// Used by the wgpu renderer path where the terminal grid is rendered by the GPU,
/// but overlay text uses Pango for text layout.
pub(crate) fn draw_overlays(cr: &gtk4::cairo::Context, state: &TerminalState) {
    let terminal = &state.terminal;
    let metrics = &state.metrics;
    let dyn_fg = terminal.default_foreground();

    // Draw Vi mode indicator bar.
    if state.vi.active {
        let bar_height = metrics.cell_height + 8.0;
        let total_h = terminal.rows() as f64 * metrics.cell_height;
        let total_w = terminal.cols() as f64 * metrics.cell_width;
        let bar_y = if state.vi.search_active {
            total_h - bar_height * 2.0
        } else {
            total_h - bar_height
        };

        cr.set_source_rgba(0.15, 0.2, 0.15, 0.92);
        cr.rectangle(0.0, bar_y, total_w, bar_height);
        cr.fill().ok();

        let layout = create_layout(cr);
        layout.set_font_description(Some(&state.font_desc));

        let mode_text = match state.vi.visual {
            Some(ViVisualMode::Char) => "-- VISUAL --",
            Some(ViVisualMode::Line) => "-- VISUAL LINE --",
            None => "-- NORMAL --",
        };
        cr.set_source_rgb(0.4, 0.9, 0.4);
        layout.set_text(mode_text);
        cr.move_to(4.0, bar_y + 4.0);
        show_layout(cr, &layout);

        let pos_text = format!("{}:{}", state.vi.cursor_row, state.vi.cursor_col);
        layout.set_text(&pos_text);
        let (pw, _) = layout.pixel_size();
        cr.set_source_rgba(0.6, 0.8, 0.6, 0.8);
        cr.move_to(total_w - pw as f64 - 8.0, bar_y + 4.0);
        show_layout(cr, &layout);
    }

    // Draw Vi search bar.
    if state.vi.active && state.vi.search_active {
        let bar_height = metrics.cell_height + 8.0;
        let total_h = terminal.rows() as f64 * metrics.cell_height;
        let total_w = terminal.cols() as f64 * metrics.cell_width;
        let bar_y = total_h - bar_height;

        cr.set_source_rgba(0.1, 0.1, 0.15, 0.92);
        cr.rectangle(0.0, bar_y, total_w, bar_height);
        cr.fill().ok();

        let layout = create_layout(cr);
        layout.set_font_description(Some(&state.font_desc));

        let prefix = if state.vi.search_forward { "/" } else { "?" };
        let display_text = format!("{}{}", prefix, state.vi.search_query);
        layout.set_text(&display_text);
        cr.set_source_rgb(0.9, 0.9, 0.9);
        cr.move_to(4.0, bar_y + 4.0);
        show_layout(cr, &layout);

        let (cursor_w, _) = layout.pixel_size();
        cr.set_source_rgba(0.9, 0.9, 0.9, 0.8);
        cr.rectangle(
            4.0 + cursor_w as f64,
            bar_y + 3.0,
            1.5,
            metrics.cell_height + 2.0,
        );
        cr.fill().ok();
    }

    // Draw search bar overlay.
    if state.search.active {
        let bar_height = metrics.cell_height + 8.0;
        let total_h = terminal.rows() as f64 * metrics.cell_height;
        let total_w = terminal.cols() as f64 * metrics.cell_width;
        let bar_y = total_h - bar_height;

        cr.set_source_rgba(0.1, 0.1, 0.15, 0.92);
        cr.rectangle(0.0, bar_y, total_w, bar_height);
        cr.fill().ok();

        let search_layout = create_layout(cr);
        search_layout.set_font_description(Some(&state.font_desc));

        let match_info = if state.search.matches.is_empty() {
            if state.search.query.is_empty() {
                String::new()
            } else {
                " (no matches)".to_string()
            }
        } else {
            format!(
                " ({}/{})",
                state.search.current + 1,
                state.search.matches.len()
            )
        };
        let mode_indicator = if state.search.regex_mode { "[.*] " } else { "" };
        let display_text = format!(
            "Search: {}{}{}",
            mode_indicator, state.search.query, match_info
        );
        search_layout.set_text(&display_text);

        cr.set_source_rgb(0.9, 0.9, 0.9);
        cr.move_to(4.0, bar_y + 4.0);
        show_layout(cr, &search_layout);

        let prefix = format!("Search: {}{}", mode_indicator, state.search.query);
        search_layout.set_text(&prefix);
        let (cursor_w, _) = search_layout.pixel_size();
        cr.set_source_rgba(0.9, 0.9, 0.9, 0.8);
        cr.rectangle(
            4.0 + cursor_w as f64,
            bar_y + 3.0,
            1.5,
            metrics.cell_height + 2.0,
        );
        cr.fill().ok();
    }

    // Draw command palette overlay.
    if state.palette.active {
        let total_h = terminal.rows() as f64 * metrics.cell_height;
        let total_w = terminal.cols() as f64 * metrics.cell_width;
        let entries = palette_entries(&state.palette_commands);
        let filtered: Vec<_> = entries
            .iter()
            .filter(|e| fuzzy_matches(&state.palette.query, e.label()))
            .collect();

        let row_h = metrics.cell_height + 4.0;
        let input_h = row_h + 4.0;
        let max_visible = filtered.len().min(12);
        let palette_h = input_h + max_visible as f64 * row_h + 4.0;
        let palette_w = (total_w * 0.6).clamp(250.0, 500.0);
        let palette_x = (total_w - palette_w) / 2.0;
        let palette_y = total_h * 0.15;

        cr.set_source_rgba(0.12, 0.12, 0.16, 0.95);
        cr.rectangle(palette_x, palette_y, palette_w, palette_h);
        cr.fill().ok();

        cr.set_source_rgba(0.4, 0.4, 0.5, 0.6);
        cr.set_line_width(1.0);
        cr.rectangle(palette_x, palette_y, palette_w, palette_h);
        cr.stroke().ok();

        let layout = create_layout(cr);
        layout.set_font_description(Some(&state.font_desc));

        let input_text = if state.palette.query.is_empty() {
            "> type to filter...".to_string()
        } else {
            format!("> {}", state.palette.query)
        };
        layout.set_text(&input_text);
        if state.palette.query.is_empty() {
            cr.set_source_rgba(0.5, 0.5, 0.6, 0.8);
        } else {
            cr.set_source_rgb(0.9, 0.9, 0.9);
        }
        cr.move_to(palette_x + 8.0, palette_y + 4.0);
        show_layout(cr, &layout);

        cr.set_source_rgba(0.4, 0.4, 0.5, 0.4);
        cr.set_line_width(1.0);
        cr.move_to(palette_x, palette_y + input_h);
        cr.line_to(palette_x + palette_w, palette_y + input_h);
        cr.stroke().ok();

        for (i, entry) in filtered.iter().take(max_visible).enumerate() {
            let ey = palette_y + input_h + i as f64 * row_h + 2.0;
            if i == state.palette.selected {
                cr.set_source_rgba(0.3, 0.3, 0.5, 0.5);
                cr.rectangle(palette_x + 1.0, ey - 1.0, palette_w - 2.0, row_h);
                cr.fill().ok();
            }
            layout.set_text(entry.label());
            cr.set_source_rgb(0.85, 0.85, 0.9);
            cr.move_to(palette_x + 12.0, ey + 2.0);
            show_layout(cr, &layout);
            let shortcut = entry.shortcut();
            if !shortcut.is_empty() {
                layout.set_text(shortcut);
                let (sw, _) = layout.pixel_size();
                cr.set_source_rgba(0.5, 0.5, 0.6, 0.8);
                cr.move_to(palette_x + palette_w - sw as f64 - 8.0, ey + 2.0);
                show_layout(cr, &layout);
            }
        }
    }

    // Draw terminal inspector panel.
    if state.inspector.active {
        let total_h = terminal.rows() as f64 * metrics.cell_height;
        let total_w = terminal.cols() as f64 * metrics.cell_width;

        let panel_w = (total_w * 0.4).clamp(200.0, 350.0);
        let panel_x = total_w - panel_w;
        let panel_y = 0.0;
        let panel_h = total_h;

        cr.set_source_rgba(0.08, 0.08, 0.12, 0.92);
        cr.rectangle(panel_x, panel_y, panel_w, panel_h);
        cr.fill().ok();

        cr.set_source_rgba(0.4, 0.4, 0.5, 0.6);
        cr.set_line_width(1.0);
        cr.move_to(panel_x, panel_y);
        cr.line_to(panel_x, panel_y + panel_h);
        cr.stroke().ok();

        let layout = create_layout(cr);
        layout.set_font_description(Some(&state.font_desc));
        let line_h = metrics.cell_height + 2.0;
        let left = panel_x + 8.0;
        let mut cy = panel_y + 6.0;

        cr.set_source_rgb(0.9, 0.7, 0.3);
        layout.set_text("Terminal Inspector");
        cr.move_to(left, cy);
        show_layout(cr, &layout);
        cy += line_h + 4.0;

        cr.set_source_rgba(0.4, 0.4, 0.5, 0.4);
        cr.move_to(panel_x + 4.0, cy);
        cr.line_to(panel_x + panel_w - 4.0, cy);
        cr.stroke().ok();
        cy += 6.0;

        let cursor = terminal.cursor();
        let mode = terminal.mode();
        let renderer_info = if state.wgpu_renderer.is_some() {
            "wgpu"
        } else {
            "cairo"
        };
        let info_lines = [
            format!("Grid: {}x{}", terminal.cols(), terminal.rows()),
            format!("Cursor: ({}, {})", cursor.col, cursor.row),
            format!(
                "Cursor shape: {:?}{}",
                cursor.shape,
                if terminal.at_prompt() {
                    " (prompt: bar)"
                } else {
                    ""
                }
            ),
            format!("Cursor visible: {}", cursor.visible),
            format!("Display offset: {}", terminal.display_offset()),
            format!("Scrollback: {} lines", terminal.grid().scrollback_len()),
            format!(
                "Alt screen: {}",
                mode.contains(joitty_terminal::TerminalMode::ALT_SCREEN)
            ),
            format!(
                "App cursor: {}",
                mode.contains(joitty_terminal::TerminalMode::APP_CURSOR)
            ),
            format!(
                "Line wrap: {}",
                mode.contains(joitty_terminal::TerminalMode::LINE_WRAP)
            ),
            format!(
                "Bracketed paste: {}",
                mode.contains(joitty_terminal::TerminalMode::BRACKETED_PASTE)
            ),
            format!(
                "Mouse mode: {}",
                if mode.contains(joitty_terminal::TerminalMode::MOUSE_MOTION) {
                    "motion"
                } else if mode.contains(joitty_terminal::TerminalMode::MOUSE_DRAG) {
                    "drag"
                } else if mode.contains(joitty_terminal::TerminalMode::MOUSE_REPORT_CLICK) {
                    "click"
                } else {
                    "off"
                }
            ),
            format!(
                "SGR mouse: {}",
                mode.contains(joitty_terminal::TerminalMode::SGR_MOUSE)
            ),
            format!("Kitty keyboard: flags={}", terminal.kitty_keyboard_flags()),
            format!("Renderer: {}", renderer_info),
        ];

        cr.set_source_rgb(0.8, 0.8, 0.85);
        for line in &info_lines {
            layout.set_text(line);
            cr.move_to(left, cy);
            show_layout(cr, &layout);
            cy += line_h;
        }

        cy += 4.0;
        cr.set_source_rgba(0.4, 0.4, 0.5, 0.4);
        cr.move_to(panel_x + 4.0, cy);
        cr.line_to(panel_x + panel_w - 4.0, cy);
        cr.stroke().ok();
        cy += 6.0;

        cr.set_source_rgb(0.9, 0.7, 0.3);
        layout.set_text("Cell at cursor:");
        cr.move_to(left, cy);
        show_layout(cr, &layout);
        cy += line_h + 2.0;

        cr.set_source_rgb(0.8, 0.8, 0.85);
        if let Some(row) = terminal.display_row(cursor.row) {
            if let Some(cell) = row.cell(cursor.col) {
                let cell_lines = [
                    format!("Char: {:?} (U+{:04X})", cell.c, cell.c as u32),
                    format!("FG: {:?}", cell.fg),
                    format!("BG: {:?}", cell.bg),
                    format!("Flags: {:?}", cell.flags),
                    if cell.flags.contains(joitty_terminal::CellFlags::UNDERLINE) {
                        format!("Underline: {:?}", cell.underline_style)
                    } else {
                        "Underline: none".to_string()
                    },
                    if let Some(ref comb) = cell.combining {
                        format!("Combining: {:?}", comb)
                    } else {
                        "Combining: none".to_string()
                    },
                    if let Some(ref link) = cell.hyperlink {
                        format!("Link: {}", link)
                    } else {
                        "Link: none".to_string()
                    },
                ];
                for line in &cell_lines {
                    layout.set_text(line);
                    cr.move_to(left, cy);
                    show_layout(cr, &layout);
                    cy += line_h;
                }
            }
        }

        cy += 4.0;
        cr.set_source_rgba(0.4, 0.4, 0.5, 0.4);
        cr.move_to(panel_x + 4.0, cy);
        cr.line_to(panel_x + panel_w - 4.0, cy);
        cr.stroke().ok();
        cy += 6.0;

        cr.set_source_rgb(0.9, 0.7, 0.3);
        layout.set_text("Font:");
        cr.move_to(left, cy);
        show_layout(cr, &layout);
        cy += line_h + 2.0;

        cr.set_source_rgb(0.8, 0.8, 0.85);
        let font_lines = [
            format!("Family: {}", state.font_desc.family().unwrap_or_default()),
            format!("Size: {:.1}pt", metrics.font_size),
            format!(
                "Cell: {:.1}x{:.1}px",
                metrics.cell_width, metrics.cell_height
            ),
            format!("Baseline: {:.1}px", metrics.baseline),
        ];
        for line in &font_lines {
            layout.set_text(line);
            cr.move_to(left, cy);
            show_layout(cr, &layout);
            cy += line_h;
        }

        if let Some(ref cwd) = state.cwd {
            cy += 4.0;
            cr.set_source_rgba(0.4, 0.4, 0.5, 0.4);
            cr.move_to(panel_x + 4.0, cy);
            cr.line_to(panel_x + panel_w - 4.0, cy);
            cr.stroke().ok();
            cy += 6.0;
            cr.set_source_rgb(0.8, 0.8, 0.85);
            layout.set_text(&format!("CWD: {}", cwd));
            cr.move_to(left, cy);
            show_layout(cr, &layout);
            cy += line_h;
        }

        cy += 4.0;
        cr.set_source_rgba(0.4, 0.4, 0.5, 0.4);
        cr.move_to(panel_x + 4.0, cy);
        cr.line_to(panel_x + panel_w - 4.0, cy);
        cr.stroke().ok();
        cy += 6.0;

        cr.set_source_rgb(0.9, 0.7, 0.3);
        layout.set_text("Color Palette:");
        cr.move_to(left, cy);
        show_layout(cr, &layout);
        cy += line_h + 2.0;

        let swatch_size = ((panel_w - 24.0) / 8.0).min(20.0);
        let swatch_gap = 2.0;
        for row_i in 0..2u8 {
            for col_i in 0..8u8 {
                let idx = row_i * 8 + col_i;
                let color = joitty_terminal::Color::Indexed(idx);
                let (r, g, b) = resolve_color(&color, true, dyn_fg, state.theme);
                cr.set_source_rgb(r, g, b);
                let sx = left + col_i as f64 * (swatch_size + swatch_gap);
                let sy = cy + row_i as f64 * (swatch_size + swatch_gap);
                cr.rectangle(sx, sy, swatch_size, swatch_size);
                cr.fill().ok();
            }
        }
    }

    // Draw notification toast (config errors, etc.).
    if let Some(ref msg) = state.notification {
        let total_w = terminal.cols() as f64 * metrics.cell_width;
        let layout = create_layout(cr);
        layout.set_font_description(Some(&state.font_desc));
        layout.set_text(msg);
        let (text_w, text_h) = layout.pixel_size();
        let pad = 8.0;
        let box_w = text_w as f64 + pad * 2.0;
        let box_h = text_h as f64 + pad * 2.0;
        let box_x = total_w - box_w - 8.0;
        let box_y = 8.0;
        // Background.
        cr.set_source_rgba(0.6, 0.15, 0.15, 0.92);
        cr.rectangle(box_x, box_y, box_w, box_h);
        cr.fill().ok();
        // Text.
        cr.set_source_rgb(1.0, 0.9, 0.9);
        cr.move_to(box_x + pad, box_y + pad);
        pangocairo::functions::show_layout(cr, &layout);
    }
}
