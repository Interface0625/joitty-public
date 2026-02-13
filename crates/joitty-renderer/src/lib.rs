//! Rendering engine for Joitty.
//!
//! Provides both a wgpu GPU renderer (default) and utilities for the
//! Cairo fallback renderer. The wgpu renderer renders offscreen and
//! provides pixel data for blitting onto a GTK4 DrawingArea.

mod box_drawing;
mod theme;
pub mod wgpu;

pub use self::wgpu::WgpuRenderer;
pub use box_drawing::{box_drawing_primitives, BoxDrawingPrimitive};
pub use theme::Theme;

use joitty_terminal::{Color, Terminal};

/// Metrics for a monospace cell grid.
#[derive(Debug, Clone, Copy)]
pub struct CellMetrics {
    /// Cell width in pixels.
    pub cell_width: f64,
    /// Cell height in pixels.
    pub cell_height: f64,
    /// Baseline offset from top of cell.
    pub baseline: f64,
    /// Font size in points.
    pub font_size: f64,
}

impl Default for CellMetrics {
    fn default() -> Self {
        // Reasonable defaults for a ~13pt monospace font.
        Self {
            cell_width: 8.0,
            cell_height: 17.0,
            baseline: 13.0,
            font_size: 13.0,
        }
    }
}

/// Render parameters passed to the drawing callback.
pub struct RenderState<'a> {
    pub terminal: &'a Terminal,
    pub metrics: &'a CellMetrics,
}

/// Resolve a terminal Color to an (r, g, b) tuple in 0.0..1.0 range.
///
/// When `dynamic_default` is `Some`, it overrides the theme default
/// for `Color::Default`. This is used for OSC 10/11 dynamic color changes.
///
/// When `theme` is `Some`, named ANSI colors (0-15) and default colors
/// are resolved using the theme palette. Otherwise falls back to the
/// terminal's built-in palette.
pub fn resolve_color(
    color: &Color,
    is_foreground: bool,
    dynamic_default: Option<Color>,
    theme: Option<&Theme>,
) -> (f64, f64, f64) {
    let (r, g, b) = match color {
        Color::Default => {
            if let Some(dyn_color) = dynamic_default {
                dyn_color.to_rgb()
            } else if let Some(theme) = theme {
                if is_foreground {
                    theme.foreground
                } else {
                    theme.background
                }
            } else if is_foreground {
                (205, 214, 244) // Catppuccin Mocha text
            } else {
                (30, 30, 46) // Catppuccin Mocha base
            }
        }
        Color::Named(named) => {
            if let Some(theme) = theme {
                theme.ansi_color(*named as u8)
            } else {
                color.to_rgb()
            }
        }
        Color::Indexed(idx) if *idx < 16 => {
            if let Some(theme) = theme {
                theme.ansi_color(*idx)
            } else {
                color.to_rgb()
            }
        }
        _ => color.to_rgb(),
    };
    (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0)
}

/// Compute WCAG relative luminance from linear RGB (0.0..1.0 sRGB).
fn relative_luminance(r: f64, g: f64, b: f64) -> f64 {
    // sRGB to linear.
    let linearize = |c: f64| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linearize(r) + 0.7152 * linearize(g) + 0.0722 * linearize(b)
}

/// Compute WCAG contrast ratio between two colors (each in 0.0..1.0 sRGB).
fn contrast_ratio(r1: f64, g1: f64, b1: f64, r2: f64, g2: f64, b2: f64) -> f64 {
    let l1 = relative_luminance(r1, g1, b1);
    let l2 = relative_luminance(r2, g2, b2);
    let (lighter, darker) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (lighter + 0.05) / (darker + 0.05)
}

/// Adjust a foreground color to meet a minimum contrast ratio against a background.
/// Returns the adjusted (r, g, b) in 0.0..1.0 range.
pub fn enforce_minimum_contrast(
    fg_r: f64,
    fg_g: f64,
    fg_b: f64,
    bg_r: f64,
    bg_g: f64,
    bg_b: f64,
    min_ratio: f64,
) -> (f64, f64, f64) {
    if contrast_ratio(fg_r, fg_g, fg_b, bg_r, bg_g, bg_b) >= min_ratio {
        return (fg_r, fg_g, fg_b);
    }

    let bg_lum = relative_luminance(bg_r, bg_g, bg_b);
    // Determine whether to lighten or darken the foreground.
    let lighten = bg_lum < 0.5;

    // Binary search for the right mix factor.
    let (target_r, target_g, target_b) = if lighten {
        (1.0, 1.0, 1.0)
    } else {
        (0.0, 0.0, 0.0)
    };

    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut best = (fg_r, fg_g, fg_b);

    for _ in 0..16 {
        let mid = (lo + hi) / 2.0;
        let mr = fg_r + (target_r - fg_r) * mid;
        let mg = fg_g + (target_g - fg_g) * mid;
        let mb = fg_b + (target_b - fg_b) * mid;
        if contrast_ratio(mr, mg, mb, bg_r, bg_g, bg_b) >= min_ratio {
            best = (mr, mg, mb);
            hi = mid;
        } else {
            lo = mid;
        }
    }

    best
}

/// Compute the required pixel dimensions for the terminal.
pub fn compute_size(terminal: &Terminal, metrics: &CellMetrics) -> (f64, f64) {
    let width = terminal.cols() as f64 * metrics.cell_width;
    let height = terminal.rows() as f64 * metrics.cell_height;
    (width, height)
}
