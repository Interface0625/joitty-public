//! Custom rendering of box-drawing characters (U+2500-U+257F) and
//! block elements (U+2580-U+259F) using geometric primitives instead
//! of font glyphs. This eliminates gaps between adjacent cells caused
//! by Pango's text metrics not tiling perfectly.

/// A line segment to stroke.
#[derive(Debug, Clone)]
pub struct DrawLine {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub thickness: f64,
}

/// A filled rectangle.
#[derive(Debug, Clone)]
pub struct DrawRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// 1.0 for solid fills, <1.0 for shading characters.
    pub alpha: f64,
}

/// An arc segment (quarter circle).
#[derive(Debug, Clone)]
pub struct DrawArc {
    /// Center X of the arc circle.
    pub cx: f64,
    /// Center Y of the arc circle.
    pub cy: f64,
    /// Radius.
    pub radius: f64,
    /// Start angle in radians.
    pub angle1: f64,
    /// End angle in radians.
    pub angle2: f64,
    /// Line thickness.
    pub thickness: f64,
}

/// Drawing commands for a single cell.
#[derive(Debug)]
pub enum BoxDrawingPrimitive {
    Lines(Vec<DrawLine>),
    Rects(Vec<DrawRect>),
    /// Lines followed by arcs (for rounded corners).
    LinesAndArcs(Vec<DrawLine>, Vec<DrawArc>),
}

/// Compute drawing primitives for a box-drawing or block element character.
/// Returns `None` if the character is not handled (falls through to Pango).
pub fn box_drawing_primitives(
    c: char,
    x: f64,
    y: f64,
    cw: f64,
    ch: f64,
) -> Option<BoxDrawingPrimitive> {
    let cp = c as u32;
    match cp {
        0x2500..=0x257F => box_drawing_lines(cp, x, y, cw, ch),
        0x2580..=0x259F => block_element_rects(cp, x, y, cw, ch),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Box Drawing Characters (U+2500-U+257F)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum W {
    N, // None
    L, // Light
    H, // Heavy
    D, // Double
}

/// Definition: (right, down, left, up) line weights from cell center.
type BoxDef = (W, W, W, W);

/// Lookup table for U+2500-U+257F (128 entries).
/// Index = codepoint - 0x2500.
/// Order: (right, down, left, up).
#[rustfmt::skip]
const BOX_DEFS: [BoxDef; 128] = [
    // U+2500-U+250F: Lines and corners
    (W::L, W::N, W::L, W::N), // 2500 ─  Light horizontal
    (W::H, W::N, W::H, W::N), // 2501 ━  Heavy horizontal
    (W::N, W::L, W::N, W::L), // 2502 │  Light vertical
    (W::N, W::H, W::N, W::H), // 2503 ┃  Heavy vertical
    (W::L, W::N, W::L, W::N), // 2504 ┄  Light triple dash horizontal (drawn as dashes)
    (W::H, W::N, W::H, W::N), // 2505 ┅  Heavy triple dash horizontal
    (W::N, W::L, W::N, W::L), // 2506 ┆  Light triple dash vertical
    (W::N, W::H, W::N, W::H), // 2507 ┇  Heavy triple dash vertical
    (W::L, W::N, W::L, W::N), // 2508 ┈  Light quadruple dash horizontal
    (W::H, W::N, W::H, W::N), // 2509 ┉  Heavy quadruple dash horizontal
    (W::N, W::L, W::N, W::L), // 250A ┊  Light quadruple dash vertical
    (W::N, W::H, W::N, W::H), // 250B ┋  Heavy quadruple dash vertical
    (W::L, W::L, W::N, W::N), // 250C ┌  Light down and right
    (W::H, W::L, W::N, W::N), // 250D ┍  Down light and right heavy
    (W::L, W::H, W::N, W::N), // 250E ┎  Down heavy and right light
    (W::H, W::H, W::N, W::N), // 250F ┏  Heavy down and right

    // U+2510-U+251F
    (W::N, W::L, W::L, W::N), // 2510 ┐  Light down and left
    (W::N, W::L, W::H, W::N), // 2511 ┑  Down light and left heavy
    (W::N, W::H, W::L, W::N), // 2512 ┒  Down heavy and left light
    (W::N, W::H, W::H, W::N), // 2513 ┓  Heavy down and left
    (W::L, W::N, W::N, W::L), // 2514 └  Light up and right
    (W::H, W::N, W::N, W::L), // 2515 ┕  Up light and right heavy
    (W::L, W::N, W::N, W::H), // 2516 ┖  Up heavy and right light
    (W::H, W::N, W::N, W::H), // 2517 ┗  Heavy up and right
    (W::N, W::N, W::L, W::L), // 2518 ┘  Light up and left
    (W::N, W::N, W::H, W::L), // 2519 ┙  Up light and left heavy
    (W::N, W::N, W::L, W::H), // 251A ┚  Up heavy and left light
    (W::N, W::N, W::H, W::H), // 251B ┛  Heavy up and left
    (W::L, W::L, W::N, W::L), // 251C ├  Light vertical and right
    (W::H, W::L, W::N, W::L), // 251D ┝  Vertical light and right heavy
    (W::L, W::H, W::N, W::L), // 251E ┞  Up light and right down heavy (*)
    (W::L, W::L, W::N, W::H), // 251F ┟  Down light and right up heavy (*)

    // U+2520-U+252F
    (W::L, W::H, W::N, W::H), // 2520 ┠  Heavy vertical and right light
    (W::H, W::H, W::N, W::L), // 2521 ┡  Down light and right up heavy (*)
    (W::H, W::L, W::N, W::H), // 2522 ┢  Up light and right down heavy (*)
    (W::H, W::H, W::N, W::H), // 2523 ┣  Heavy vertical and right
    (W::N, W::L, W::L, W::L), // 2524 ┤  Light vertical and left
    (W::N, W::L, W::H, W::L), // 2525 ┥  Vertical light and left heavy
    (W::N, W::H, W::L, W::L), // 2526 ┦  Up light and left down heavy (*)
    (W::N, W::L, W::L, W::H), // 2527 ┧  Down light and left up heavy (*)
    (W::N, W::H, W::L, W::H), // 2528 ┨  Heavy vertical and left light
    (W::N, W::H, W::H, W::L), // 2529 ┩  Down light and left up heavy (*)
    (W::N, W::L, W::H, W::H), // 252A ┪  Up light and left down heavy (*)
    (W::N, W::H, W::H, W::H), // 252B ┫  Heavy vertical and left
    (W::L, W::L, W::L, W::N), // 252C ┬  Light down and horizontal
    (W::L, W::L, W::H, W::N), // 252D ┭  Left heavy and right down light
    (W::H, W::L, W::L, W::N), // 252E ┮  Right heavy and left down light
    (W::H, W::L, W::H, W::N), // 252F ┯  Down light and horizontal heavy

    // U+2530-U+253F
    (W::L, W::H, W::L, W::N), // 2530 ┰  Down heavy and horizontal light
    (W::L, W::H, W::H, W::N), // 2531 ┱  Right light and left down heavy
    (W::H, W::H, W::L, W::N), // 2532 ┲  Left light and right down heavy
    (W::H, W::H, W::H, W::N), // 2533 ┳  Heavy down and horizontal
    (W::L, W::N, W::L, W::L), // 2534 ┴  Light up and horizontal
    (W::L, W::N, W::H, W::L), // 2535 ┵  Left heavy and right up light
    (W::H, W::N, W::L, W::L), // 2536 ┶  Right heavy and left up light
    (W::H, W::N, W::H, W::L), // 2537 ┷  Up light and horizontal heavy
    (W::L, W::N, W::L, W::H), // 2538 ┸  Up heavy and horizontal light
    (W::L, W::N, W::H, W::H), // 2539 ┹  Right light and left up heavy
    (W::H, W::N, W::L, W::H), // 253A ┺  Left light and right up heavy
    (W::H, W::N, W::H, W::H), // 253B ┻  Heavy up and horizontal
    (W::L, W::L, W::L, W::L), // 253C ┼  Light vertical and horizontal
    (W::L, W::L, W::H, W::L), // 253D ┽  Left heavy and right vertical light
    (W::H, W::L, W::L, W::L), // 253E ┾  Right heavy and left vertical light
    (W::H, W::L, W::H, W::L), // 253F ┿  Vertical light and horizontal heavy

    // U+2540-U+254F
    (W::L, W::L, W::L, W::H), // 2540 ╀  Up heavy and down horizontal light
    (W::L, W::H, W::L, W::L), // 2541 ╁  Down heavy and up horizontal light
    (W::L, W::H, W::L, W::H), // 2542 ╂  Heavy vertical and horizontal light
    (W::L, W::H, W::H, W::L), // 2543 ╃  Left up heavy and right down light
    (W::H, W::H, W::L, W::L), // 2544 ╄  Right up heavy and left down light
    (W::H, W::L, W::H, W::H), // 2545 ╅  Left down heavy and right up light (*)
    (W::H, W::L, W::L, W::H), // 2546 ╆  Right down heavy and left up light (*)
    (W::H, W::H, W::H, W::L), // 2547 ╇  Down light and up horizontal heavy
    (W::H, W::H, W::L, W::H), // 2548 ╈  (*)
    (W::L, W::H, W::H, W::H), // 2549 ╉  Right light and left vertical heavy
    (W::H, W::H, W::L, W::H), // 254A ╊  Left light and right vertical heavy (*)
    (W::H, W::H, W::H, W::H), // 254B ╋  Heavy vertical and horizontal
    (W::L, W::N, W::L, W::N), // 254C ╌  Light double dash horizontal (dashes)
    (W::H, W::N, W::H, W::N), // 254D ╍  Heavy double dash horizontal
    (W::N, W::L, W::N, W::L), // 254E ╎  Light double dash vertical
    (W::N, W::H, W::N, W::H), // 254F ╏  Heavy double dash vertical

    // U+2550-U+255F: Double lines
    (W::D, W::N, W::D, W::N), // 2550 ═  Double horizontal
    (W::N, W::D, W::N, W::D), // 2551 ║  Double vertical
    (W::L, W::D, W::N, W::N), // 2552 ╒  Down single and right double (*)
    (W::D, W::L, W::N, W::N), // 2553 ╓  Down double and right single (*)
    (W::D, W::D, W::N, W::N), // 2554 ╔  Double down and right
    (W::N, W::D, W::L, W::N), // 2555 ╕  Down single and left double (*)
    (W::N, W::L, W::D, W::N), // 2556 ╖  Down double and left single (*)
    (W::N, W::D, W::D, W::N), // 2557 ╗  Double down and left
    (W::L, W::N, W::N, W::D), // 2558 ╘  Up single and right double (*)
    (W::D, W::N, W::N, W::L), // 2559 ╙  Up double and right single (*)
    (W::D, W::N, W::N, W::D), // 255A ╚  Double up and right
    (W::N, W::N, W::L, W::D), // 255B ╛  Up single and left double (*)
    (W::N, W::N, W::D, W::L), // 255C ╜  Up double and left single (*)
    (W::N, W::N, W::D, W::D), // 255D ╝  Double up and left
    (W::L, W::D, W::N, W::D), // 255E ╞  Vertical single and right double (*)
    (W::D, W::L, W::N, W::L), // 255F ╟  Vertical double and right single (*)

    // U+2560-U+256F
    (W::D, W::D, W::N, W::D), // 2560 ╠  Double vertical and right
    (W::N, W::D, W::L, W::D), // 2561 ╡  Vertical single and left double (*)
    (W::N, W::L, W::D, W::L), // 2562 ╢  Vertical double and left single (*)
    (W::N, W::D, W::D, W::D), // 2563 ╣  Double vertical and left
    (W::L, W::L, W::L, W::N), // 2564 ╤  (reuse) Down single and horizontal double (*)
    (W::D, W::L, W::D, W::N), // 2565 ╥  (*)
    (W::D, W::D, W::D, W::N), // 2566 ╦  Double down and horizontal
    (W::L, W::N, W::L, W::L), // 2567 ╧  (*)
    (W::D, W::N, W::D, W::L), // 2568 ╨  (*)
    (W::D, W::N, W::D, W::D), // 2569 ╩  Double up and horizontal
    (W::L, W::L, W::L, W::L), // 256A ╪  (*)
    (W::D, W::L, W::D, W::L), // 256B ╫  (*)
    (W::D, W::D, W::D, W::D), // 256C ╬  Double vertical and horizontal
    (W::N, W::N, W::N, W::N), // 256D ╭  Arc down and right (deferred)
    (W::N, W::N, W::N, W::N), // 256E ╮  Arc down and left (deferred)
    (W::N, W::N, W::N, W::N), // 256F ╯  Arc up and left (deferred)

    // U+2570-U+257F
    (W::N, W::N, W::N, W::N), // 2570 ╰  Arc up and right (deferred)
    (W::N, W::N, W::N, W::N), // 2571 ╱  Diagonal (special case)
    (W::N, W::N, W::N, W::N), // 2572 ╲  Diagonal (special case)
    (W::N, W::N, W::N, W::N), // 2573 ╳  Diagonal cross (special case)
    (W::N, W::L, W::L, W::N), // 2574 ╴  Light left
    (W::N, W::N, W::N, W::L), // 2575 ╵  Light up
    (W::L, W::N, W::N, W::N), // 2576 ╶  Light right
    (W::N, W::L, W::N, W::N), // 2577 ╷  Light down
    (W::N, W::H, W::H, W::N), // 2578 ╸  Heavy left
    (W::N, W::N, W::N, W::H), // 2579 ╹  Heavy up
    (W::H, W::N, W::N, W::N), // 257A ╺  Heavy right
    (W::N, W::H, W::N, W::N), // 257B ╻  Heavy down
    (W::H, W::N, W::L, W::N), // 257C ╼  Light left and heavy right
    (W::N, W::H, W::N, W::L), // 257D ╽  Light up and heavy down
    (W::L, W::N, W::H, W::N), // 257E ╾  Heavy left and light right
    (W::N, W::L, W::N, W::H), // 257F ╿  Heavy up and light down
];

/// Compute line thickness for light and heavy strokes.
fn line_thicknesses(cell_width: f64) -> (f64, f64) {
    let light = (cell_width / 8.0).max(1.0).round();
    let heavy = (light * 2.0).max(2.0);
    (light, heavy)
}

/// Snap a coordinate to half-pixel for crisp 1px lines.
fn snap_half(v: f64) -> f64 {
    v.floor() + 0.5
}

fn box_drawing_lines(cp: u32, x: f64, y: f64, cw: f64, ch: f64) -> Option<BoxDrawingPrimitive> {
    // Handle diagonal lines as special cases.
    if (0x2571..=0x2573).contains(&cp) {
        return diagonal_lines(cp, x, y, cw, ch);
    }

    // Handle dashed lines.
    if is_dashed(cp) {
        return dashed_lines(cp, x, y, cw, ch);
    }

    // Handle rounded corners (arcs).
    if (0x256D..=0x2570).contains(&cp) {
        return arc_corners(cp, x, y, cw, ch);
    }

    let idx = (cp - 0x2500) as usize;
    let def = BOX_DEFS[idx];

    // Skip characters with no lines (shouldn't happen after above checks).
    if def == (W::N, W::N, W::N, W::N) {
        return None;
    }

    let (light, heavy) = line_thicknesses(cw);
    let gap = light; // gap between double lines

    // Cell center.
    let cx = snap_half(x + cw / 2.0);
    let cy = snap_half(y + ch / 2.0);

    // Cell edges. The caller is expected to pass pixel-snapped coordinates
    // (floor/ceil) so adjacent cells share exact pixel edges.
    let x_left = x;
    let x_right = x + cw;
    let y_top = y;
    let y_bottom = y + ch;

    let mut lines = Vec::with_capacity(8);

    // Optimization: when both left and right (or up and down) have the same
    // weight, draw a single full-span line instead of two half-lines meeting
    // at center. This eliminates any sub-pixel gap at the cell center and
    // ensures the line extends fully to both cell edges.
    if def.0 != W::N && def.0 == def.2 {
        // Full horizontal line.
        add_horizontal_segment(&mut lines, x_left, x_right, cy, def.0, light, heavy, gap);
    } else {
        // Right: center → right edge.
        if def.0 != W::N {
            add_horizontal_segment(&mut lines, cx, x_right, cy, def.0, light, heavy, gap);
        }
        // Left: left edge → center.
        if def.2 != W::N {
            add_horizontal_segment(&mut lines, x_left, cx, cy, def.2, light, heavy, gap);
        }
    }

    if def.1 != W::N && def.1 == def.3 {
        // Full vertical line.
        add_vertical_segment(&mut lines, y_top, y_bottom, cx, def.1, light, heavy, gap);
    } else {
        // Down: center → bottom edge.
        if def.1 != W::N {
            add_vertical_segment(&mut lines, cy, y_bottom, cx, def.1, light, heavy, gap);
        }
        // Up: top edge → center.
        if def.3 != W::N {
            add_vertical_segment(&mut lines, y_top, cy, cx, def.3, light, heavy, gap);
        }
    }

    Some(BoxDrawingPrimitive::Lines(lines))
}

#[allow(clippy::too_many_arguments)]
fn add_horizontal_segment(
    lines: &mut Vec<DrawLine>,
    x1: f64,
    x2: f64,
    cy: f64,
    weight: W,
    light: f64,
    heavy: f64,
    gap: f64,
) {
    match weight {
        W::N => {}
        W::L => lines.push(DrawLine {
            x1,
            y1: cy,
            x2,
            y2: cy,
            thickness: light,
        }),
        W::H => lines.push(DrawLine {
            x1,
            y1: cy,
            x2,
            y2: cy,
            thickness: heavy,
        }),
        W::D => {
            let off = (gap + light) / 2.0;
            lines.push(DrawLine {
                x1,
                y1: snap_half(cy - off),
                x2,
                y2: snap_half(cy - off),
                thickness: light,
            });
            lines.push(DrawLine {
                x1,
                y1: snap_half(cy + off),
                x2,
                y2: snap_half(cy + off),
                thickness: light,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_vertical_segment(
    lines: &mut Vec<DrawLine>,
    y1: f64,
    y2: f64,
    cx: f64,
    weight: W,
    light: f64,
    heavy: f64,
    gap: f64,
) {
    match weight {
        W::N => {}
        W::L => lines.push(DrawLine {
            x1: cx,
            y1,
            x2: cx,
            y2,
            thickness: light,
        }),
        W::H => lines.push(DrawLine {
            x1: cx,
            y1,
            x2: cx,
            y2,
            thickness: heavy,
        }),
        W::D => {
            let off = (gap + light) / 2.0;
            lines.push(DrawLine {
                x1: snap_half(cx - off),
                y1,
                x2: snap_half(cx - off),
                y2,
                thickness: light,
            });
            lines.push(DrawLine {
                x1: snap_half(cx + off),
                y1,
                x2: snap_half(cx + off),
                y2,
                thickness: light,
            });
        }
    }
}

fn is_dashed(cp: u32) -> bool {
    matches!(
        cp,
        0x2504..=0x250B | 0x254C..=0x254F
    )
}

fn dashed_lines(cp: u32, x: f64, y: f64, cw: f64, ch: f64) -> Option<BoxDrawingPrimitive> {
    let (light, heavy) = line_thicknesses(cw);
    let cx = snap_half(x + cw / 2.0);
    let cy = snap_half(y + ch / 2.0);

    // num_gaps is one less than the number of dashes:
    //   "triple dash" = 3 dashes, 2 gaps
    //   "quadruple dash" = 4 dashes, 3 gaps
    //   "double dash" = 2 dashes, 1 gap
    let (is_horizontal, thickness, num_gaps) = match cp {
        0x2504 => (true, light, 2),  // ┄ Light triple dash horizontal
        0x2505 => (true, heavy, 2),  // ┅ Heavy triple dash horizontal
        0x2506 => (false, light, 2), // ┆ Light triple dash vertical
        0x2507 => (false, heavy, 2), // ┇ Heavy triple dash vertical
        0x2508 => (true, light, 3),  // ┈ Light quadruple dash horizontal
        0x2509 => (true, heavy, 3),  // ┉ Heavy quadruple dash horizontal
        0x250A => (false, light, 3), // ┊ Light quadruple dash vertical
        0x250B => (false, heavy, 3), // ┋ Heavy quadruple dash vertical
        0x254C => (true, light, 1),  // ╌ Light double dash horizontal
        0x254D => (true, heavy, 1),  // ╍ Heavy double dash horizontal
        0x254E => (false, light, 1), // ╎ Light double dash vertical
        0x254F => (false, heavy, 1), // ╏ Heavy double dash vertical
        _ => return None,
    };

    let num_dashes = num_gaps + 1;
    let mut lines = Vec::with_capacity(num_dashes);

    // Gap is 1/8 of the cell dimension; dashes fill the remaining space.
    // First dash starts at the cell edge and last dash ends at the opposite
    // edge, so adjacent cells tile without visible seams.
    if is_horizontal {
        let gap_len = (cw / 8.0).max(1.0);
        let dash_len = ((cw - gap_len * num_gaps as f64) / num_dashes as f64).max(1.0);
        for i in 0..num_dashes {
            let dx = x + i as f64 * (dash_len + gap_len);
            let dx_end = (dx + dash_len).min(x + cw);
            lines.push(DrawLine {
                x1: dx,
                y1: cy,
                x2: dx_end,
                y2: cy,
                thickness,
            });
        }
    } else {
        let gap_len = (ch / 8.0).max(1.0);
        let dash_len = ((ch - gap_len * num_gaps as f64) / num_dashes as f64).max(1.0);
        for i in 0..num_dashes {
            let dy = y + i as f64 * (dash_len + gap_len);
            let dy_end = (dy + dash_len).min(y + ch);
            lines.push(DrawLine {
                x1: cx,
                y1: dy,
                x2: cx,
                y2: dy_end,
                thickness,
            });
        }
    }

    Some(BoxDrawingPrimitive::Lines(lines))
}

fn diagonal_lines(cp: u32, x: f64, y: f64, cw: f64, ch: f64) -> Option<BoxDrawingPrimitive> {
    let (light, _) = line_thicknesses(cw);
    let mut lines = Vec::with_capacity(2);

    if cp == 0x2571 || cp == 0x2573 {
        // ╱ or ╳: bottom-left to top-right
        lines.push(DrawLine {
            x1: x,
            y1: y + ch,
            x2: x + cw,
            y2: y,
            thickness: light,
        });
    }
    if cp == 0x2572 || cp == 0x2573 {
        // ╲ or ╳: top-left to bottom-right
        lines.push(DrawLine {
            x1: x,
            y1: y,
            x2: x + cw,
            y2: y + ch,
            thickness: light,
        });
    }

    Some(BoxDrawingPrimitive::Lines(lines))
}

/// Rounded corner arcs (U+256D-U+2570).
///
/// Each corner draws a quarter-circle arc from one cell edge to an adjacent
/// edge, plus line stubs from the arc endpoints to the actual cell edges.
/// The arc radius is the smaller of cell_width/2 and cell_height/2.
fn arc_corners(cp: u32, x: f64, y: f64, cw: f64, ch: f64) -> Option<BoxDrawingPrimitive> {
    use std::f64::consts::PI;

    let (light, _) = line_thicknesses(cw);
    let cx = x + cw / 2.0;
    let cy = y + ch / 2.0;
    let radius = (cw / 2.0).min(ch / 2.0);

    let mut lines = Vec::new();

    // Each corner: arc center is at a cell corner offset by radius,
    // and we draw stubs from where the arc ends to the cell edges.
    let (arc_cx, arc_cy, angle1, angle2) = match cp {
        // ╭ Down and right: arc center at (cx, cy), curve from right-edge to bottom-edge
        // Arc center is at bottom-right of the corner area
        0x256D => {
            let acx = cx + radius;
            let acy = cy + radius;
            // Stub: from center to where arc starts on the right side
            if cy + radius < y + ch {
                lines.push(DrawLine {
                    x1: snap_half(cx),
                    y1: cy + radius,
                    x2: snap_half(cx),
                    y2: y + ch,
                    thickness: light,
                });
            }
            // Stub: from where arc ends on bottom to right edge
            if cx + radius < x + cw {
                lines.push(DrawLine {
                    x1: cx + radius,
                    y1: snap_half(cy),
                    x2: x + cw,
                    y2: snap_half(cy),
                    thickness: light,
                });
            }
            (acx, acy, PI, 1.5 * PI)
        }
        // ╮ Down and left: arc center at left side
        0x256E => {
            let acx = cx - radius;
            let acy = cy + radius;
            if cy + radius < y + ch {
                lines.push(DrawLine {
                    x1: snap_half(cx),
                    y1: cy + radius,
                    x2: snap_half(cx),
                    y2: y + ch,
                    thickness: light,
                });
            }
            if cx - radius > x {
                lines.push(DrawLine {
                    x1: x,
                    y1: snap_half(cy),
                    x2: cx - radius,
                    y2: snap_half(cy),
                    thickness: light,
                });
            }
            (acx, acy, 1.5 * PI, 2.0 * PI)
        }
        // ╯ Up and left: arc center at top-left area
        0x256F => {
            let acx = cx - radius;
            let acy = cy - radius;
            if cy - radius > y {
                lines.push(DrawLine {
                    x1: snap_half(cx),
                    y1: y,
                    x2: snap_half(cx),
                    y2: cy - radius,
                    thickness: light,
                });
            }
            if cx - radius > x {
                lines.push(DrawLine {
                    x1: x,
                    y1: snap_half(cy),
                    x2: cx - radius,
                    y2: snap_half(cy),
                    thickness: light,
                });
            }
            (acx, acy, 0.0, 0.5 * PI)
        }
        // ╰ Up and right: arc center at top-right area
        0x2570 => {
            let acx = cx + radius;
            let acy = cy - radius;
            if cy - radius > y {
                lines.push(DrawLine {
                    x1: snap_half(cx),
                    y1: y,
                    x2: snap_half(cx),
                    y2: cy - radius,
                    thickness: light,
                });
            }
            if cx + radius < x + cw {
                lines.push(DrawLine {
                    x1: cx + radius,
                    y1: snap_half(cy),
                    x2: x + cw,
                    y2: snap_half(cy),
                    thickness: light,
                });
            }
            (acx, acy, 0.5 * PI, PI)
        }
        _ => return None,
    };

    let arc = DrawArc {
        cx: arc_cx,
        cy: arc_cy,
        radius,
        angle1,
        angle2,
        thickness: light,
    };

    Some(BoxDrawingPrimitive::LinesAndArcs(lines, vec![arc]))
}

// ---------------------------------------------------------------------------
// Block Elements (U+2580-U+259F)
// ---------------------------------------------------------------------------

fn block_element_rects(cp: u32, x: f64, y: f64, cw: f64, ch: f64) -> Option<BoxDrawingPrimitive> {
    // Pixel-snap helper: compute snapped rectangle from fractional cell portion.
    let snap_rect = |fx: f64, fy: f64, fw: f64, fh: f64, alpha: f64| -> DrawRect {
        let x0 = fx.floor();
        let y0 = fy.floor();
        let x1 = (fx + fw).ceil();
        let y1 = (fy + fh).ceil();
        DrawRect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
            alpha,
        }
    };

    let rect = match cp {
        // Upper half block
        0x2580 => snap_rect(x, y, cw, ch / 2.0, 1.0),
        // Lower blocks (1/8 to 7/8)
        0x2581 => snap_rect(x, y + ch * 7.0 / 8.0, cw, ch / 8.0, 1.0),
        0x2582 => snap_rect(x, y + ch * 3.0 / 4.0, cw, ch / 4.0, 1.0),
        0x2583 => snap_rect(x, y + ch * 5.0 / 8.0, cw, ch * 3.0 / 8.0, 1.0),
        0x2584 => snap_rect(x, y + ch / 2.0, cw, ch / 2.0, 1.0),
        0x2585 => snap_rect(x, y + ch * 3.0 / 8.0, cw, ch * 5.0 / 8.0, 1.0),
        0x2586 => snap_rect(x, y + ch / 4.0, cw, ch * 3.0 / 4.0, 1.0),
        0x2587 => snap_rect(x, y + ch / 8.0, cw, ch * 7.0 / 8.0, 1.0),
        // Full block
        0x2588 => snap_rect(x, y, cw, ch, 1.0),
        // Left blocks (7/8 to 1/8)
        0x2589 => snap_rect(x, y, cw * 7.0 / 8.0, ch, 1.0),
        0x258A => snap_rect(x, y, cw * 3.0 / 4.0, ch, 1.0),
        0x258B => snap_rect(x, y, cw * 5.0 / 8.0, ch, 1.0),
        0x258C => snap_rect(x, y, cw / 2.0, ch, 1.0),
        0x258D => snap_rect(x, y, cw * 3.0 / 8.0, ch, 1.0),
        0x258E => snap_rect(x, y, cw / 4.0, ch, 1.0),
        0x258F => snap_rect(x, y, cw / 8.0, ch, 1.0),
        // Right half block
        0x2590 => snap_rect(x + cw / 2.0, y, cw / 2.0, ch, 1.0),
        // Shading characters
        0x2591 => snap_rect(x, y, cw, ch, 0.25), // Light shade
        0x2592 => snap_rect(x, y, cw, ch, 0.50), // Medium shade
        0x2593 => snap_rect(x, y, cw, ch, 0.75), // Dark shade
        // Upper 1/8 block
        0x2594 => snap_rect(x, y, cw, ch / 8.0, 1.0),
        // Right 1/8 block
        0x2595 => snap_rect(x + cw * 7.0 / 8.0, y, cw / 8.0, ch, 1.0),
        // Quadrant characters
        0x2596 => snap_rect(x, y + ch / 2.0, cw / 2.0, ch / 2.0, 1.0), // Quadrant lower left
        0x2597 => snap_rect(x + cw / 2.0, y + ch / 2.0, cw / 2.0, ch / 2.0, 1.0), // Quadrant lower right
        0x2598 => snap_rect(x, y, cw / 2.0, ch / 2.0, 1.0), // Quadrant upper left
        0x2599 => {
            // Quadrant upper left and lower left and lower right
            return Some(BoxDrawingPrimitive::Rects(vec![
                snap_rect(x, y, cw / 2.0, ch, 1.0),
                snap_rect(x + cw / 2.0, y + ch / 2.0, cw / 2.0, ch / 2.0, 1.0),
            ]));
        }
        0x259A => {
            // Quadrant upper left and lower right
            return Some(BoxDrawingPrimitive::Rects(vec![
                snap_rect(x, y, cw / 2.0, ch / 2.0, 1.0),
                snap_rect(x + cw / 2.0, y + ch / 2.0, cw / 2.0, ch / 2.0, 1.0),
            ]));
        }
        0x259B => {
            // Quadrant upper left and upper right and lower left
            return Some(BoxDrawingPrimitive::Rects(vec![
                snap_rect(x, y, cw, ch / 2.0, 1.0),
                snap_rect(x, y + ch / 2.0, cw / 2.0, ch / 2.0, 1.0),
            ]));
        }
        0x259C => {
            // Quadrant upper left and upper right and lower right
            return Some(BoxDrawingPrimitive::Rects(vec![
                snap_rect(x, y, cw, ch / 2.0, 1.0),
                snap_rect(x + cw / 2.0, y + ch / 2.0, cw / 2.0, ch / 2.0, 1.0),
            ]));
        }
        0x259D => snap_rect(x + cw / 2.0, y, cw / 2.0, ch / 2.0, 1.0), // Quadrant upper right
        0x259E => {
            // Quadrant upper right and lower left
            return Some(BoxDrawingPrimitive::Rects(vec![
                snap_rect(x + cw / 2.0, y, cw / 2.0, ch / 2.0, 1.0),
                snap_rect(x, y + ch / 2.0, cw / 2.0, ch / 2.0, 1.0),
            ]));
        }
        0x259F => {
            // Quadrant upper right and lower left and lower right
            return Some(BoxDrawingPrimitive::Rects(vec![
                snap_rect(x + cw / 2.0, y, cw / 2.0, ch / 2.0, 1.0),
                snap_rect(x, y + ch / 2.0, cw, ch / 2.0, 1.0),
            ]));
        }
        _ => return None,
    };

    Some(BoxDrawingPrimitive::Rects(vec![rect]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_range_detection() {
        // Box-drawing and block element ranges should return Some.
        assert!(box_drawing_primitives('─', 0.0, 0.0, 10.0, 20.0).is_some()); // U+2500
        assert!(box_drawing_primitives('│', 0.0, 0.0, 10.0, 20.0).is_some()); // U+2502
        assert!(box_drawing_primitives('╬', 0.0, 0.0, 10.0, 20.0).is_some()); // U+256C
        assert!(box_drawing_primitives('█', 0.0, 0.0, 10.0, 20.0).is_some()); // U+2588
        assert!(box_drawing_primitives('▀', 0.0, 0.0, 10.0, 20.0).is_some()); // U+2580
        assert!(box_drawing_primitives('▟', 0.0, 0.0, 10.0, 20.0).is_some()); // U+259F
                                                                              // Outside ranges should return None.
        assert!(box_drawing_primitives('A', 0.0, 0.0, 10.0, 20.0).is_none());
        assert!(box_drawing_primitives(' ', 0.0, 0.0, 10.0, 20.0).is_none());
        assert!(box_drawing_primitives('\u{24FF}', 0.0, 0.0, 10.0, 20.0).is_none());
        assert!(box_drawing_primitives('\u{25A0}', 0.0, 0.0, 10.0, 20.0).is_none());
    }

    #[test]
    fn test_light_horizontal() {
        // ─ (U+2500) should produce a single full-span line (left+right same weight).
        let prim = box_drawing_primitives('─', 0.0, 0.0, 10.0, 20.0);
        assert!(prim.is_some());
        if let Some(BoxDrawingPrimitive::Lines(lines)) = prim {
            assert_eq!(lines.len(), 1);
        }
    }

    #[test]
    fn test_light_vertical() {
        // │ (U+2502) should produce a single full-span line (up+down same weight).
        let prim = box_drawing_primitives('│', 0.0, 0.0, 10.0, 20.0);
        assert!(prim.is_some());
        if let Some(BoxDrawingPrimitive::Lines(lines)) = prim {
            assert_eq!(lines.len(), 1);
        }
    }

    #[test]
    fn test_corner() {
        // ┌ (U+250C) should produce 2 lines: right + down.
        let prim = box_drawing_primitives('┌', 0.0, 0.0, 10.0, 20.0);
        assert!(prim.is_some());
        if let Some(BoxDrawingPrimitive::Lines(lines)) = prim {
            assert_eq!(lines.len(), 2);
        }
    }

    #[test]
    fn test_cross() {
        // ┼ (U+253C) should produce 2 full-span lines (left=right, up=down).
        let prim = box_drawing_primitives('┼', 0.0, 0.0, 10.0, 20.0);
        assert!(prim.is_some());
        if let Some(BoxDrawingPrimitive::Lines(lines)) = prim {
            assert_eq!(lines.len(), 2);
        }
    }

    #[test]
    fn test_double_horizontal() {
        // ═ (U+2550) should produce 2 full-span parallel lines (left=right same weight).
        let prim = box_drawing_primitives('═', 0.0, 0.0, 10.0, 20.0);
        assert!(prim.is_some());
        if let Some(BoxDrawingPrimitive::Lines(lines)) = prim {
            assert_eq!(lines.len(), 2);
        }
    }

    #[test]
    fn test_full_block() {
        let prim = box_drawing_primitives('█', 0.0, 0.0, 10.0, 20.0);
        assert!(prim.is_some());
        if let Some(BoxDrawingPrimitive::Rects(rects)) = prim {
            assert_eq!(rects.len(), 1);
            assert!((rects[0].alpha - 1.0).abs() < f64::EPSILON);
        }
    }

    #[test]
    fn test_shade_alpha() {
        // Light shade = 25%
        if let Some(BoxDrawingPrimitive::Rects(rects)) =
            box_drawing_primitives('░', 0.0, 0.0, 10.0, 20.0)
        {
            assert!((rects[0].alpha - 0.25).abs() < f64::EPSILON);
        }
        // Medium shade = 50%
        if let Some(BoxDrawingPrimitive::Rects(rects)) =
            box_drawing_primitives('▒', 0.0, 0.0, 10.0, 20.0)
        {
            assert!((rects[0].alpha - 0.50).abs() < f64::EPSILON);
        }
    }

    #[test]
    fn test_quadrant() {
        // U+259A: upper left + lower right = 2 rects
        if let Some(BoxDrawingPrimitive::Rects(rects)) =
            box_drawing_primitives('\u{259A}', 0.0, 0.0, 10.0, 20.0)
        {
            assert_eq!(rects.len(), 2);
        }
    }

    #[test]
    fn test_diagonal() {
        // ╳ (U+2573) diagonal cross = 2 lines
        if let Some(BoxDrawingPrimitive::Lines(lines)) =
            box_drawing_primitives('╳', 0.0, 0.0, 10.0, 20.0)
        {
            assert_eq!(lines.len(), 2);
        }
    }

    #[test]
    fn test_arc_corners() {
        // Arc characters should return LinesAndArcs.
        for c in ['╭', '╮', '╯', '╰'] {
            let prim = box_drawing_primitives(c, 0.0, 0.0, 10.0, 20.0);
            assert!(prim.is_some(), "Arc char {} should return Some", c);
            if let Some(BoxDrawingPrimitive::LinesAndArcs(lines, arcs)) = prim {
                assert_eq!(arcs.len(), 1, "Arc char {} should have 1 arc", c);
                assert!(!lines.is_empty(), "Arc char {} should have stub lines", c);
            } else {
                panic!("Arc char {} should return LinesAndArcs", c);
            }
        }
    }

    #[test]
    fn test_non_box_drawing_returns_none() {
        assert!(box_drawing_primitives('A', 0.0, 0.0, 10.0, 20.0).is_none());
    }

    #[test]
    fn test_dashed() {
        // ┄ (U+2504) triple dash = 3 line segments
        if let Some(BoxDrawingPrimitive::Lines(lines)) =
            box_drawing_primitives('┄', 0.0, 0.0, 10.0, 20.0)
        {
            assert_eq!(lines.len(), 3);
        }
    }
}
