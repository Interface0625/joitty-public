mod drawing;
mod input;
mod palette;
mod paste;
mod vi_mode;

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{
    DrawingArea, EventControllerKey, EventControllerMotion, EventControllerScroll,
    EventControllerScrollFlags, GestureClick, Widget,
};
use pango::FontDescription;

use joitty_config::Config;
use joitty_font::{FontConfig, FontDiscovery};
use joitty_pty::{Child, Pty, PtySize};
use joitty_renderer::{resolve_color, CellMetrics, Theme, WgpuRenderer};

use joitty_terminal::{Selection, SelectionPoint, SelectionType, Terminal, TerminalEvent};
use joitty_vt::Parser;

use self::drawing::{draw_overlays, draw_terminal, measure_font};
use self::input::{
    encode_mouse_drag, encode_mouse_event, encode_mouse_motion, encode_mouse_release, key_to_bytes,
    keybinding_matches,
};
use self::palette::{
    execute_palette_action, fuzzy_matches, palette_entries, PaletteEntry, PaletteState,
};
use self::paste::{check_paste_suspicious, show_paste_confirmation, write_paste};
use self::vi_mode::{
    vi_ensure_visible, vi_find_matching_bracket, vi_first_nonblank, vi_jump_to_search,
    vi_update_selection, vi_word_backward, vi_word_end, vi_word_forward, ViState, ViVisualMode,
};

/// Shared state for the terminal.
struct TerminalState {
    terminal: Terminal,
    parser: Parser,
    pty: Pty,
    child: Child,
    metrics: CellMetrics,
    font_desc: FontDescription,
    /// Pre-built FontDescriptions for codepoint_map font families.
    codepoint_font_descs: HashMap<String, FontDescription>,
    /// Font configuration for codepoint lookups.
    font_config: FontConfig,
    selection: Option<Selection>,
    /// Left mouse button is currently held (for drag tracking).
    mouse_left_pressed: bool,
    copy_on_select: bool,
    keybindings: Vec<joitty_config::Keybinding>,
    theme: Option<&'static Theme>,
    auto_theme: Option<joitty_config::AutoTheme>,
    minimum_contrast: Option<f64>,
    /// Smooth scroll: accumulated pixel offset (positive = scrolling up into history).
    scroll_pixel_offset: f64,
    exited: bool,
    /// Search state.
    search: SearchState,
    /// Command palette state.
    palette: PaletteState,
    /// Terminal inspector panel state.
    inspector: InspectorState,
    /// Visual bell: remaining flash intensity (0.0 = none, 1.0 = full flash).
    bell_flash: f64,
    /// Bell configuration.
    bell_config: joitty_config::BellConfig,
    /// Flag: request taskbar attention on next tick.
    bell_urgent: bool,
    /// Pending window title update (set by OSC 2, consumed by timer tick).
    pending_title: Option<String>,
    /// Compiled custom link patterns from config.
    link_patterns: Vec<(regex::Regex, String)>,
    /// Current working directory reported via OSC 7.
    cwd: Option<String>,
    /// Custom palette commands from config.
    palette_commands: Vec<joitty_config::PaletteCommand>,
    /// Vi mode state.
    vi: ViState,
    /// wgpu GPU renderer (None = Cairo fallback).
    wgpu_renderer: Option<WgpuRenderer>,
    /// Minimum interval between renders (from max_fps config).
    render_interval_ms: u64,
    /// Timestamp of the last render (monotonic milliseconds).
    last_render_ms: u64,
    /// Reusable PTY read buffer (1MB) to avoid per-tick allocation.
    read_buf: Vec<u8>,
    /// Whether to show a confirmation dialog for suspicious pastes.
    confirm_paste: bool,
    /// Padding in pixels around the terminal grid.
    padding: f64,
    /// Whether custom post-processing shaders are active (needs continuous redraw).
    has_shaders: bool,
    /// Window opacity (0.0–1.0).
    opacity: f64,
    /// Whether cursor blinking is enabled.
    cursor_blink: bool,
    /// Whether cursor is currently visible in the blink cycle.
    cursor_blink_visible: bool,
    /// Monotonic timestamp (ms) of last blink toggle.
    cursor_blink_last_toggle_ms: u64,
    /// Notification message to display (auto-dismissed after timeout).
    notification: Option<String>,
    /// Monotonic timestamp (ms) when the notification was set.
    notification_set_ms: u64,
}

/// State for scrollback search.
#[derive(Default)]
struct SearchState {
    /// Whether the search bar is currently active.
    active: bool,
    /// Current search query.
    query: String,
    /// All matches: (absolute_row, col_start, col_end).
    matches: Vec<(usize, u16, u16)>,
    /// Index of the currently focused match.
    current: usize,
    /// Whether regex mode is active.
    regex_mode: bool,
}

/// State for the terminal inspector panel.
#[derive(Default)]
struct InspectorState {
    active: bool,
}

/// A GTK4 widget that hosts a terminal emulator.
pub struct TerminalWidget {
    drawing_area: DrawingArea,
    /// Child process PID, used to send SIGHUP on window close.
    child_pid: i32,
    /// Shared terminal state (for setting notifications from outside).
    state: Rc<RefCell<TerminalState>>,
}

impl TerminalWidget {
    pub fn new(
        config: &Config,
        config_path: Option<PathBuf>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let cols = config.window.width;
        let rows = config.window.height;
        let scrollback = config.scrollback_limit;

        // Build Pango font description. Pango handles generic families like
        // "Monospace" natively via fontconfig, so we pass the family directly.
        let font_desc = {
            let mut desc = FontDescription::new();
            desc.set_family(&config.font.family);
            desc.set_size((config.font.size * pango::SCALE as f64) as i32);
            desc
        };
        let metrics = measure_font(&font_desc);

        // Create PTY and spawn shell.
        let size = PtySize {
            cols,
            rows,
            pixel_width: (cols as f64 * metrics.cell_width) as u16,
            pixel_height: (rows as f64 * metrics.cell_height) as u16,
        };
        let pty = Pty::open(size)?;

        let cwd = config.working_directory.as_deref();
        let child = if let Some(ref cmd_args) = config.execute {
            // Execute a command directly (no login shell, no shell integration).
            Child::spawn_command(&pty, cmd_args, cwd)?
        } else {
            let shell = config.shell.as_deref();

            // Prepare shell integration env vars if enabled.
            let shell_str = joitty_pty::shell_integration::resolve_shell_path(shell);
            let extra_env = if config.shell_integration {
                joitty_pty::shell_integration::prepare_env(&shell_str).unwrap_or_default()
            } else {
                Vec::new()
            };
            Child::spawn_with_env(&pty, shell, &extra_env, cwd)?
        };

        let child_pid = child.pid();
        let mut terminal = Terminal::new(cols, rows, scrollback);
        terminal.set_cell_pixel_size(metrics.cell_width, metrics.cell_height);
        terminal.set_image_storage_limit(config.graphics_storage_limit);
        terminal.set_scrollback_limit_bytes(config.scrollback_limit_bytes);
        let parser = Parser::new();

        // Build font descriptions for codepoint_map entries.
        let mut codepoint_font_descs = HashMap::new();
        for entry in &config.font.codepoint_map {
            if !codepoint_font_descs.contains_key(&entry.family) {
                let mut desc = FontDescription::new();
                desc.set_family(&entry.family);
                desc.set_size((config.font.size * pango::SCALE as f64) as i32);
                codepoint_font_descs.insert(entry.family.clone(), desc);
            }
        }

        let state = Rc::new(RefCell::new(TerminalState {
            terminal,
            parser,
            pty,
            child,
            metrics,
            font_desc,
            codepoint_font_descs,
            font_config: config.font.clone(),
            selection: None,
            mouse_left_pressed: false,
            copy_on_select: config.mouse.copy_on_select,
            keybindings: config.keybindings.clone(),
            theme: resolve_theme_from_config(config),
            auto_theme: config.colors.auto_theme.clone(),
            minimum_contrast: config.colors.minimum_contrast,
            scroll_pixel_offset: 0.0,
            exited: false,
            search: SearchState::default(),
            palette: PaletteState::default(),
            inspector: InspectorState::default(),
            vi: ViState::default(),
            bell_flash: 0.0,
            bell_config: config.bell.clone(),
            bell_urgent: false,
            pending_title: None,
            link_patterns: config
                .link_patterns
                .iter()
                .filter_map(|lp| {
                    regex::Regex::new(&lp.regex)
                        .ok()
                        .map(|re| (re, lp.action.clone()))
                })
                .collect(),
            cwd: None,
            palette_commands: config.palette_commands.clone(),
            wgpu_renderer: None,
            render_interval_ms: if config.max_fps > 0 {
                1000 / config.max_fps as u64
            } else {
                0
            },
            last_render_ms: 0,
            read_buf: vec![0u8; 1_048_576],
            confirm_paste: config.confirm_paste,
            padding: config.window.padding as f64,
            has_shaders: !config.shader_paths.is_empty(),
            opacity: config.window.opacity,
            cursor_blink: config.cursor.blink,
            cursor_blink_visible: true,
            cursor_blink_last_toggle_ms: 0,
            notification: None,
            notification_set_ms: 0,
        }));

        let pad = config.window.padding as f64;

        // Initialize wgpu renderer if configured.
        {
            let use_wgpu = match config.renderer {
                joitty_config::RendererBackend::Cairo => false,
                _ => true, // Auto or Wgpu
            };
            if use_wgpu {
                let pw = (cols as f64 * metrics.cell_width + pad * 2.0).ceil() as u32;
                let ph = (rows as f64 * metrics.cell_height + pad * 2.0).ceil() as u32;
                match WgpuRenderer::new(pw, ph, &metrics) {
                    Ok(mut renderer) => {
                        // Load fonts into glyph atlas.
                        if let Ok(discovery) = FontDiscovery::new() {
                            if let Ok(font_set) = discovery.resolve_fonts(&config.font) {
                                renderer.load_fonts(
                                    &font_set,
                                    &config.font.features,
                                    &config.font.variations,
                                );
                            }
                            // Load codepoint_map fallback fonts (e.g., Nerd Font symbols).
                            if !config.font.codepoint_map.is_empty() {
                                renderer
                                    .load_codepoint_fonts(&config.font.codepoint_map, &discovery);
                            }
                        }
                        // Load custom shaders.
                        if !config.shader_paths.is_empty() {
                            renderer.load_shaders(&config.shader_paths);
                        }
                        state.borrow_mut().wgpu_renderer = Some(renderer);
                        tracing::info!("wgpu GPU renderer initialized");
                    }
                    Err(e) => {
                        tracing::warn!(
                            "failed to initialize wgpu renderer, using Cairo fallback: {e}"
                        );
                    }
                }
            }
        }

        let pixel_width = (cols as f64 * metrics.cell_width + pad * 2.0).ceil() as i32;
        let pixel_height = (rows as f64 * metrics.cell_height + pad * 2.0).ceil() as i32;

        let drawing_area = DrawingArea::new();
        drawing_area.set_can_focus(true);
        drawing_area.set_focusable(true);
        drawing_area.set_hexpand(true);
        drawing_area.set_vexpand(true);
        drawing_area.set_content_width(pixel_width);
        drawing_area.set_content_height(pixel_height);

        // Set up the draw callback.
        {
            let state = state.clone();
            drawing_area.set_draw_func(move |_area, cr, width, height| {
                let mut state = state.borrow_mut();
                // Try wgpu renderer first, fall back to Cairo.
                // Take renderer out of state to avoid borrow conflicts.
                let used_wgpu = if let Some(mut renderer) = state.wgpu_renderer.take() {
                    let rw = renderer.width() as i32;
                    let rh = renderer.height() as i32;
                    // Render and convert pixels in a scoped block so the
                    // mutable borrow on `renderer` ends before we put it back.
                    let stride = gtk4::cairo::Format::ARgb32
                        .stride_for_width(rw as u32)
                        .unwrap_or(rw * 4);
                    let cairo_data = {
                        let pixels = renderer.render(
                            &state.terminal,
                            &state.metrics,
                            state.theme,
                            state.minimum_contrast,
                            state.selection.as_ref(),
                            &state.search.matches,
                            state.search.current,
                            state.search.active,
                            state.terminal.at_prompt(),
                            state.vi.active,
                            state.vi.cursor_row,
                            state.vi.cursor_col,
                            state.scroll_pixel_offset,
                            state.bell_flash,
                            state.padding,
                            !state.cursor_blink || state.cursor_blink_visible,
                            state.opacity,
                        );

                        // Convert RGBA (wgpu output) to pre-multiplied ARGB32 (Cairo).
                        let mut data = vec![0u8; (stride * rh) as usize];
                        let row_bytes = (rw * 4) as usize;
                        for y in 0..rh as usize {
                            for x in 0..rw as usize {
                                let src = y * row_bytes + x * 4;
                                let dst = y * stride as usize + x * 4;
                                if src + 3 < pixels.len() && dst + 3 < data.len() {
                                    let r = pixels[src] as u32;
                                    let g = pixels[src + 1] as u32;
                                    let b = pixels[src + 2] as u32;
                                    let a = pixels[src + 3] as u32;
                                    let pr = (r * a / 255) as u8;
                                    let pg = (g * a / 255) as u8;
                                    let pb = (b * a / 255) as u8;
                                    let pixel = (a << 24)
                                        | ((pr as u32) << 16)
                                        | ((pg as u32) << 8)
                                        | pb as u32;
                                    data[dst..dst + 4].copy_from_slice(&pixel.to_ne_bytes());
                                }
                            }
                        }
                        data
                    };

                    // Put renderer back.
                    state.wgpu_renderer = Some(renderer);

                    if let Ok(surface) = gtk4::cairo::ImageSurface::create_for_data(
                        cairo_data,
                        gtk4::cairo::Format::ARgb32,
                        rw,
                        rh,
                        stride,
                    ) {
                        let _ = cr.set_source_surface(&surface, 0.0, 0.0);
                        cr.paint().ok();
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };

                if !used_wgpu {
                    // Cairo fallback: draw_terminal includes all overlays.
                    // Apply padding offset so the grid is inset from the edges.
                    let pad = state.padding;
                    if pad > 0.0 {
                        // Fill background behind the padding area.
                        let dyn_bg = state.terminal.default_background();
                        let (bg_r, bg_g, bg_b) = resolve_color(
                            &joitty_terminal::Color::Default,
                            false,
                            dyn_bg,
                            state.theme,
                        );
                        cr.set_source_rgb(bg_r, bg_g, bg_b);
                        cr.paint().ok();
                        cr.save().ok();
                        cr.translate(pad, pad);
                    }
                    draw_terminal(cr, width, height, &state);
                    if pad > 0.0 {
                        cr.restore().ok();
                    }
                } else {
                    // wgpu path: draw UI overlays via Cairo on top of GPU output.
                    let pad = state.padding;
                    if pad > 0.0 {
                        cr.save().ok();
                        cr.translate(pad, pad);
                    }
                    draw_overlays(cr, &state);
                    if pad > 0.0 {
                        cr.restore().ok();
                    }
                }
            });
        }

        // Set up IME (Input Method Editor) for CJK and compose input.
        let im_context = gtk4::IMMulticontext::new();
        {
            let state_ime = state.clone();
            im_context.connect_commit(move |_ctx, text| {
                let state = state_ime.borrow();
                let fd = state.pty.as_raw_fd();
                let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                let _ = file.write_all(text.as_bytes());
            });
        }

        // Set up keyboard input.
        {
            let state = state.clone();
            let key_controller = EventControllerKey::new();
            key_controller.set_im_context(Some(&im_context));
            let da = drawing_area.clone();
            key_controller.connect_key_pressed(move |_ctrl, keyval, _keycode, modifier| {
                use gtk4::gdk::Key as K;

                // Check configurable keybindings.
                let matched_action = {
                    let state = state.borrow();
                    state
                        .keybindings
                        .iter()
                        .find(|kb| keybinding_matches(kb, keyval, modifier))
                        .map(|kb| kb.action.clone())
                };

                if let Some(action) = matched_action {
                    use joitty_config::BindingAction;
                    match action {
                        BindingAction::Copy => {
                            let state = state.borrow();
                            if let Some(ref sel) = state.selection {
                                let text = state.terminal.selected_text(sel);
                                if !text.is_empty() {
                                    if let Some(display) = gtk4::gdk::Display::default() {
                                        display.clipboard().set_text(&text);
                                    }
                                }
                            }
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::Paste => {
                            if let Some(display) = gtk4::gdk::Display::default() {
                                let clipboard = display.clipboard();
                                let state_clone = state.clone();
                                let da_paste = da.clone();
                                clipboard.read_text_async(
                                    gtk4::gio::Cancellable::NONE,
                                    move |result| {
                                        if let Ok(Some(text)) = result {
                                            let state = state_clone.borrow();
                                            let fd = state.pty.as_raw_fd();
                                            let bracketed = state.terminal.mode().contains(
                                                joitty_terminal::TerminalMode::BRACKETED_PASTE,
                                            );
                                            let confirm = state.confirm_paste;
                                            drop(state);
                                            let text = text.to_string();
                                            if confirm {
                                                if let Some(reason) = check_paste_suspicious(&text)
                                                {
                                                    show_paste_confirmation(
                                                        &da_paste,
                                                        reason,
                                                        text,
                                                        move |t| {
                                                            write_paste(fd, &t, bracketed);
                                                        },
                                                    );
                                                    return;
                                                }
                                            }
                                            write_paste(fd, &text, bracketed);
                                        }
                                    },
                                );
                            }
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::ScrollPageUp => {
                            let mut state = state.borrow_mut();
                            let page = state.terminal.rows() as usize;
                            state.terminal.scroll_display_up(page / 2);
                            state.scroll_pixel_offset = 0.0;
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::ScrollPageDown => {
                            let mut state = state.borrow_mut();
                            let page = state.terminal.rows() as usize;
                            state.terminal.scroll_display_down(page / 2);
                            state.scroll_pixel_offset = 0.0;
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::ScrollToTop => {
                            let mut state = state.borrow_mut();
                            let max = state.terminal.grid().scrollback_len();
                            state.terminal.scroll_display_up(max);
                            state.scroll_pixel_offset = 0.0;
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::ScrollToBottom => {
                            let mut state = state.borrow_mut();
                            state.terminal.scroll_display_to_bottom();
                            state.scroll_pixel_offset = 0.0;
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::ToggleSearch => {
                            let mut state = state.borrow_mut();
                            state.search.active = !state.search.active;
                            if !state.search.active {
                                state.search.query.clear();
                                state.search.matches.clear();
                                state.search.current = 0;
                            }
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::SearchForward => {
                            let mut state = state.borrow_mut();
                            if !state.search.matches.is_empty() {
                                state.search.current =
                                    (state.search.current + 1) % state.search.matches.len();
                                let (abs_row, _, _) = state.search.matches[state.search.current];
                                state.terminal.scroll_to_abs_row(abs_row);
                                state.scroll_pixel_offset = 0.0;
                            }
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::SearchBackward => {
                            let mut state = state.borrow_mut();
                            if !state.search.matches.is_empty() {
                                if state.search.current == 0 {
                                    state.search.current = state.search.matches.len() - 1;
                                } else {
                                    state.search.current -= 1;
                                }
                                let (abs_row, _, _) = state.search.matches[state.search.current];
                                state.terminal.scroll_to_abs_row(abs_row);
                                state.scroll_pixel_offset = 0.0;
                            }
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::PrevPrompt => {
                            let mut state = state.borrow_mut();
                            state.terminal.scroll_to_prev_prompt();
                            state.scroll_pixel_offset = 0.0;
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::NextPrompt => {
                            let mut state = state.borrow_mut();
                            state.terminal.scroll_to_next_prompt();
                            state.scroll_pixel_offset = 0.0;
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::NewWindow => {
                            let state = state.borrow();
                            let exe = std::env::current_exe().unwrap_or_else(|_| "joitty".into());
                            let mut cmd = std::process::Command::new(exe);
                            if let Some(ref cwd) = state.cwd {
                                cmd.current_dir(cwd);
                            }
                            let _ = cmd.spawn();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::CommandPalette => {
                            let mut state = state.borrow_mut();
                            state.palette.active = !state.palette.active;
                            if !state.palette.active {
                                state.palette.query.clear();
                                state.palette.selected = 0;
                            }
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::ToggleInspector => {
                            let mut state = state.borrow_mut();
                            state.inspector.active = !state.inspector.active;
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        BindingAction::ToggleViMode => {
                            let mut state = state.borrow_mut();
                            if state.vi.active {
                                // Deactivate vi mode.
                                state.vi.active = false;
                                state.vi.visual = None;
                                state.vi.pending_g = false;
                                state.vi.search_active = false;
                                state.selection = None;
                            } else {
                                // Activate vi mode: place cursor at terminal cursor position.
                                let scrollback = state.terminal.grid().scrollback_len();
                                let cursor_row = state.terminal.cursor().row;
                                let abs_row = if state.terminal.display_offset() == 0 {
                                    scrollback + cursor_row as usize
                                } else {
                                    let visible_start =
                                        scrollback - state.terminal.display_offset();
                                    visible_start + cursor_row as usize
                                };
                                state.vi.active = true;
                                state.vi.cursor_row = abs_row;
                                state.vi.cursor_col = state.terminal.cursor().col;
                                state.vi.visual = None;
                                state.vi.pending_g = false;
                                state.vi.search_active = false;
                            }
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }
                    }
                }

                // F12: dump a debug snapshot (debug builds only).
                // In release builds, F12 is forwarded to the PTY like any other key.
                #[cfg(debug_assertions)]
                if keyval == K::F12 {
                    let state = state.borrow();
                    let term = &state.terminal;
                    let rows = term.rows();
                    let cols = term.cols();
                    if let Ok(mut f) = std::fs::File::create("/tmp/joitty_debug.txt") {
                        use std::io::Write;
                        let _ = writeln!(f, "=== Joitty Debug Snapshot ===");
                        let _ = writeln!(f, "Grid: {}x{}", cols, rows);
                        let cursor = term.cursor();
                        let _ = writeln!(
                            f,
                            "Cursor: row={} col={} visible={}",
                            cursor.row, cursor.col, cursor.visible
                        );
                        let _ = writeln!(f);
                        for row_idx in 0..rows {
                            if let Some(row) = term.display_row(row_idx) {
                                let _ = writeln!(f, "--- Row {} ---", row_idx);
                                for (col_idx, cell) in row.cells().iter().enumerate() {
                                    if cell.c == ' '
                                        && cell.combining.is_none()
                                        && cell.fg == joitty_terminal::Color::Default
                                        && cell.bg == joitty_terminal::Color::Default
                                        && cell.flags.is_empty()
                                    {
                                        continue; // skip boring empty cells
                                    }
                                    let _ = write!(f, "  [{:3}] U+{:04X}", col_idx, cell.c as u32);
                                    if cell.c >= ' ' && cell.c != '\x7f' {
                                        let _ = write!(f, " '{}'", cell.c);
                                    }
                                    if let Some(ref comb) = cell.combining {
                                        let _ = write!(f, " +combining[");
                                        for (i, &ch) in comb.iter().enumerate() {
                                            if i > 0 {
                                                let _ = write!(f, ",");
                                            }
                                            let _ = write!(f, "U+{:04X}", ch as u32);
                                        }
                                        let _ = write!(f, "]");
                                    }
                                    if !cell.flags.is_empty() {
                                        let _ = write!(f, " flags={:?}", cell.flags);
                                    }
                                    if cell.fg != joitty_terminal::Color::Default {
                                        let _ = write!(f, " fg={:?}", cell.fg);
                                    }
                                    if cell.bg != joitty_terminal::Color::Default {
                                        let _ = write!(f, " bg={:?}", cell.bg);
                                    }
                                    let _ = writeln!(f);
                                }
                            }
                        }
                        tracing::info!("Debug snapshot written to /tmp/joitty_debug.txt");
                    }
                    return glib::Propagation::Stop;
                }

                // When search mode is active, intercept keys for the search bar.
                {
                    let search_active = state.borrow().search.active;
                    if search_active {
                        let shift = modifier.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
                        match keyval {
                            K::Escape => {
                                let mut state = state.borrow_mut();
                                state.search.active = false;
                                state.search.query.clear();
                                state.search.matches.clear();
                                state.search.current = 0;
                            }
                            K::Return | K::KP_Enter => {
                                let mut state = state.borrow_mut();
                                if !state.search.matches.is_empty() {
                                    if shift {
                                        // Previous match.
                                        if state.search.current == 0 {
                                            state.search.current = state.search.matches.len() - 1;
                                        } else {
                                            state.search.current -= 1;
                                        }
                                    } else {
                                        // Next match.
                                        state.search.current =
                                            (state.search.current + 1) % state.search.matches.len();
                                    }
                                    let (abs_row, _, _) =
                                        state.search.matches[state.search.current];
                                    state.terminal.scroll_to_abs_row(abs_row);
                                    state.scroll_pixel_offset = 0.0;
                                }
                            }
                            K::BackSpace => {
                                let mut state = state.borrow_mut();
                                state.search.query.pop();
                                // Re-run search.
                                let query = state.search.query.clone();
                                let regex_mode = state.search.regex_mode;
                                state.search.matches =
                                    state.terminal.search(&query, false, regex_mode);
                                state.search.current = state
                                    .search
                                    .current
                                    .min(state.search.matches.len().saturating_sub(1));
                            }
                            _ => {
                                if let Some(c) = keyval.to_unicode() {
                                    if !c.is_control() {
                                        let ctrl = modifier
                                            .contains(gtk4::gdk::ModifierType::CONTROL_MASK);
                                        // Ctrl+R toggles regex mode.
                                        if ctrl && c == 'r' {
                                            let mut state = state.borrow_mut();
                                            state.search.regex_mode = !state.search.regex_mode;
                                            // Re-run search with new mode.
                                            let query = state.search.query.clone();
                                            let regex_mode = state.search.regex_mode;
                                            state.search.matches =
                                                state.terminal.search(&query, false, regex_mode);
                                            state.search.current = state
                                                .search
                                                .current
                                                .min(state.search.matches.len().saturating_sub(1));
                                        } else {
                                            let mut state = state.borrow_mut();
                                            state.search.query.push(c);
                                            // Re-run search.
                                            let query = state.search.query.clone();
                                            let regex_mode = state.search.regex_mode;
                                            state.search.matches =
                                                state.terminal.search(&query, false, regex_mode);
                                            // Jump to last match (nearest to bottom).
                                            if !state.search.matches.is_empty() {
                                                state.search.current =
                                                    state.search.matches.len() - 1;
                                                let (abs_row, _, _) =
                                                    state.search.matches[state.search.current];
                                                state.terminal.scroll_to_abs_row(abs_row);
                                                state.scroll_pixel_offset = 0.0;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        da.queue_draw();
                        return glib::Propagation::Stop;
                    }
                }

                // When command palette is active, intercept keys.
                {
                    let palette_active = state.borrow().palette.active;
                    if palette_active {
                        match keyval {
                            K::Escape => {
                                let mut state = state.borrow_mut();
                                state.palette.active = false;
                                state.palette.query.clear();
                                state.palette.selected = 0;
                            }
                            K::Return | K::KP_Enter => {
                                let selected_entry = {
                                    let state = state.borrow();
                                    let entries = palette_entries(&state.palette_commands);
                                    let filtered: Vec<_> = entries
                                        .into_iter()
                                        .filter(|e| fuzzy_matches(&state.palette.query, e.label()))
                                        .collect();
                                    filtered.into_iter().nth(state.palette.selected)
                                };
                                // Close palette first.
                                {
                                    let mut state = state.borrow_mut();
                                    state.palette.active = false;
                                    state.palette.query.clear();
                                    state.palette.selected = 0;
                                }
                                // Execute the selected entry.
                                if let Some(entry) = selected_entry {
                                    match entry {
                                        PaletteEntry::Action { action, .. } => {
                                            execute_palette_action(&state, &da, action);
                                        }
                                        PaletteEntry::Command { command, .. } => {
                                            let state = state.borrow();
                                            let fd = state.pty.as_raw_fd();
                                            let mut file =
                                                unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                                            let _ = file.write_all(command.as_bytes());
                                            let _ = file.write_all(b"\n");
                                        }
                                    }
                                }
                            }
                            K::Up => {
                                let mut state = state.borrow_mut();
                                if state.palette.selected > 0 {
                                    state.palette.selected -= 1;
                                }
                            }
                            K::Down => {
                                let mut state = state.borrow_mut();
                                let entries = palette_entries(&state.palette_commands);
                                let count = entries
                                    .iter()
                                    .filter(|e| fuzzy_matches(&state.palette.query, e.label()))
                                    .count();
                                if state.palette.selected + 1 < count {
                                    state.palette.selected += 1;
                                }
                            }
                            K::BackSpace => {
                                let mut state = state.borrow_mut();
                                state.palette.query.pop();
                                state.palette.selected = 0;
                            }
                            _ => {
                                if let Some(c) = keyval.to_unicode() {
                                    if !c.is_control() {
                                        let mut state = state.borrow_mut();
                                        state.palette.query.push(c);
                                        state.palette.selected = 0;
                                    }
                                }
                            }
                        }
                        da.queue_draw();
                        return glib::Propagation::Stop;
                    }
                }

                // When Vi mode is active, intercept keys for Vi commands.
                {
                    let vi_active = state.borrow().vi.active;
                    if vi_active {
                        // Vi search input mode: collect search query.
                        let vi_search_active = state.borrow().vi.search_active;
                        if vi_search_active {
                            match keyval {
                                K::Escape => {
                                    let mut state = state.borrow_mut();
                                    state.vi.search_active = false;
                                    state.vi.search_query.clear();
                                }
                                K::Return | K::KP_Enter => {
                                    let mut state = state.borrow_mut();
                                    state.vi.search_active = false;
                                    // Execute the search: find first match from cursor.
                                    vi_jump_to_search(&mut state);
                                }
                                K::BackSpace => {
                                    let mut state = state.borrow_mut();
                                    state.vi.search_query.pop();
                                }
                                _ => {
                                    if let Some(c) = keyval.to_unicode() {
                                        if !c.is_control() {
                                            let mut state = state.borrow_mut();
                                            state.vi.search_query.push(c);
                                        }
                                    }
                                }
                            }
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }

                        let ctrl = modifier.contains(gtk4::gdk::ModifierType::CONTROL_MASK);

                        // Handle 'g' prefix (for gg).
                        let pending_g = state.borrow().vi.pending_g;
                        if pending_g {
                            let mut state = state.borrow_mut();
                            state.vi.pending_g = false;
                            if keyval == K::g {
                                // gg: go to top of scrollback.
                                state.vi.cursor_row = 0;
                                state.vi.cursor_col = 0;
                                state.terminal.scroll_to_abs_row(0);
                                state.scroll_pixel_offset = 0.0;
                                vi_update_selection(&mut state);
                            }
                            da.queue_draw();
                            return glib::Propagation::Stop;
                        }

                        // Main Vi key dispatch.
                        {
                            let mut state = state.borrow_mut();
                            let cols = state.terminal.cols();
                            let rows = state.terminal.rows();
                            let total = state.terminal.grid().total_rows();

                            match keyval {
                                // Exit vi mode.
                                K::Escape | K::i => {
                                    state.vi.active = false;
                                    state.vi.visual = None;
                                    state.vi.pending_g = false;
                                    state.vi.search_active = false;
                                    state.selection = None;
                                    state.terminal.scroll_display_to_bottom();
                                    state.scroll_pixel_offset = 0.0;
                                }

                                // Basic motions.
                                K::h | K::Left => {
                                    state.vi.cursor_col = state.vi.cursor_col.saturating_sub(1);
                                    vi_update_selection(&mut state);
                                }
                                K::l | K::Right => {
                                    state.vi.cursor_col =
                                        (state.vi.cursor_col + 1).min(cols.saturating_sub(1));
                                    vi_update_selection(&mut state);
                                }
                                K::j | K::Down => {
                                    if state.vi.cursor_row + 1 < total {
                                        state.vi.cursor_row += 1;
                                    }
                                    vi_ensure_visible(&mut state);
                                    vi_update_selection(&mut state);
                                }
                                K::k | K::Up => {
                                    state.vi.cursor_row = state.vi.cursor_row.saturating_sub(1);
                                    vi_ensure_visible(&mut state);
                                    vi_update_selection(&mut state);
                                }

                                // Line motions.
                                K::_0 => {
                                    state.vi.cursor_col = 0;
                                    vi_update_selection(&mut state);
                                }
                                K::dollar => {
                                    state.vi.cursor_col = cols.saturating_sub(1);
                                    vi_update_selection(&mut state);
                                }
                                K::asciicircum => {
                                    // ^ : first non-blank.
                                    let col = vi_first_nonblank(&state, state.vi.cursor_row);
                                    state.vi.cursor_col = col;
                                    vi_update_selection(&mut state);
                                }

                                // Word motions.
                                K::w => {
                                    let (r, c) = vi_word_forward(
                                        &state,
                                        state.vi.cursor_row,
                                        state.vi.cursor_col,
                                    );
                                    state.vi.cursor_row = r;
                                    state.vi.cursor_col = c;
                                    vi_ensure_visible(&mut state);
                                    vi_update_selection(&mut state);
                                }
                                K::b => {
                                    let (r, c) = vi_word_backward(
                                        &state,
                                        state.vi.cursor_row,
                                        state.vi.cursor_col,
                                    );
                                    state.vi.cursor_row = r;
                                    state.vi.cursor_col = c;
                                    vi_ensure_visible(&mut state);
                                    vi_update_selection(&mut state);
                                }
                                K::e => {
                                    let (r, c) = vi_word_end(
                                        &state,
                                        state.vi.cursor_row,
                                        state.vi.cursor_col,
                                    );
                                    state.vi.cursor_row = r;
                                    state.vi.cursor_col = c;
                                    vi_ensure_visible(&mut state);
                                    vi_update_selection(&mut state);
                                }

                                // Screen motions.
                                _ if keyval == K::H && !ctrl => {
                                    // H: top of screen.
                                    let scrollback = state.terminal.grid().scrollback_len();
                                    let visible_start = if state.terminal.display_offset() == 0 {
                                        scrollback
                                    } else {
                                        scrollback - state.terminal.display_offset()
                                    };
                                    state.vi.cursor_row = visible_start;
                                    vi_update_selection(&mut state);
                                }
                                _ if keyval == K::M => {
                                    // M: middle of screen.
                                    let scrollback = state.terminal.grid().scrollback_len();
                                    let visible_start = if state.terminal.display_offset() == 0 {
                                        scrollback
                                    } else {
                                        scrollback - state.terminal.display_offset()
                                    };
                                    state.vi.cursor_row = visible_start + (rows as usize / 2);
                                    vi_update_selection(&mut state);
                                }
                                _ if keyval == K::L && !ctrl => {
                                    // L: bottom of screen.
                                    let scrollback = state.terminal.grid().scrollback_len();
                                    let visible_start = if state.terminal.display_offset() == 0 {
                                        scrollback
                                    } else {
                                        scrollback - state.terminal.display_offset()
                                    };
                                    state.vi.cursor_row = visible_start + rows as usize - 1;
                                    state.vi.cursor_row =
                                        state.vi.cursor_row.min(total.saturating_sub(1));
                                    vi_update_selection(&mut state);
                                }

                                // Scroll motions.
                                _ if keyval == K::f && ctrl => {
                                    // Ctrl+F: page down.
                                    let page = rows as usize;
                                    state.vi.cursor_row =
                                        (state.vi.cursor_row + page).min(total.saturating_sub(1));
                                    vi_ensure_visible(&mut state);
                                    vi_update_selection(&mut state);
                                }
                                _ if keyval == K::b && ctrl => {
                                    // Ctrl+B: page up.
                                    let page = rows as usize;
                                    state.vi.cursor_row = state.vi.cursor_row.saturating_sub(page);
                                    vi_ensure_visible(&mut state);
                                    vi_update_selection(&mut state);
                                }
                                _ if keyval == K::d && ctrl => {
                                    // Ctrl+D: half page down.
                                    let half = rows as usize / 2;
                                    state.vi.cursor_row =
                                        (state.vi.cursor_row + half).min(total.saturating_sub(1));
                                    vi_ensure_visible(&mut state);
                                    vi_update_selection(&mut state);
                                }
                                _ if keyval == K::u && ctrl => {
                                    // Ctrl+U: half page up.
                                    let half = rows as usize / 2;
                                    state.vi.cursor_row = state.vi.cursor_row.saturating_sub(half);
                                    vi_ensure_visible(&mut state);
                                    vi_update_selection(&mut state);
                                }

                                // G: go to bottom.
                                _ if keyval == K::G => {
                                    state.vi.cursor_row = total.saturating_sub(1);
                                    state.terminal.scroll_display_to_bottom();
                                    state.scroll_pixel_offset = 0.0;
                                    vi_update_selection(&mut state);
                                }
                                // g: prefix for gg.
                                K::g => {
                                    state.vi.pending_g = true;
                                }

                                // Visual mode.
                                K::v => {
                                    if state.vi.visual == Some(ViVisualMode::Char) {
                                        state.vi.visual = None;
                                        state.selection = None;
                                    } else {
                                        state.vi.visual = Some(ViVisualMode::Char);
                                        state.vi.anchor_row = state.vi.cursor_row;
                                        state.vi.anchor_col = state.vi.cursor_col;
                                        vi_update_selection(&mut state);
                                    }
                                }
                                _ if keyval == K::V => {
                                    if state.vi.visual == Some(ViVisualMode::Line) {
                                        state.vi.visual = None;
                                        state.selection = None;
                                    } else {
                                        state.vi.visual = Some(ViVisualMode::Line);
                                        state.vi.anchor_row = state.vi.cursor_row;
                                        state.vi.anchor_col = state.vi.cursor_col;
                                        vi_update_selection(&mut state);
                                    }
                                }

                                // Yank.
                                K::y => {
                                    if state.vi.visual.is_some() {
                                        if let Some(ref sel) = state.selection {
                                            let text = state.terminal.selected_text(sel);
                                            if !text.is_empty() {
                                                if let Some(display) = gtk4::gdk::Display::default()
                                                {
                                                    display.clipboard().set_text(&text);
                                                    display.primary_clipboard().set_text(&text);
                                                }
                                            }
                                        }
                                        state.vi.visual = None;
                                        state.selection = None;
                                    }
                                }

                                // Search.
                                K::slash => {
                                    state.vi.search_forward = true;
                                    state.vi.search_query.clear();
                                    state.vi.search_active = true;
                                }
                                K::question => {
                                    state.vi.search_forward = false;
                                    state.vi.search_query.clear();
                                    state.vi.search_active = true;
                                }
                                K::n => {
                                    // n: repeat search same direction.
                                    vi_jump_to_search(&mut state);
                                }
                                _ if keyval == K::N => {
                                    // N: repeat search opposite direction.
                                    state.vi.search_forward = !state.vi.search_forward;
                                    vi_jump_to_search(&mut state);
                                    state.vi.search_forward = !state.vi.search_forward;
                                }

                                // Bracket matching.
                                K::percent => {
                                    if let Some((r, c)) = vi_find_matching_bracket(
                                        &state,
                                        state.vi.cursor_row,
                                        state.vi.cursor_col,
                                    ) {
                                        state.vi.cursor_row = r;
                                        state.vi.cursor_col = c;
                                        vi_ensure_visible(&mut state);
                                        vi_update_selection(&mut state);
                                    }
                                }

                                _ => {}
                            }
                        }
                        da.queue_draw();
                        return glib::Propagation::Stop;
                    }
                }

                // Clear selection on regular key input.
                {
                    let mut state = state.borrow_mut();
                    state.selection = None;
                }

                // Scroll to bottom on typing and reset cursor blink.
                {
                    let mut state = state.borrow_mut();
                    state.terminal.scroll_display_to_bottom();
                    state.scroll_pixel_offset = 0.0;
                    state.cursor_blink_visible = true;
                    state.cursor_blink_last_toggle_ms = 0;
                }

                let state = state.borrow();
                if let Some(bytes) = key_to_bytes(keyval, modifier, &state.terminal) {
                    let fd = state.pty.as_raw_fd();
                    let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                    let _ = file.write_all(&bytes);
                }
                da.queue_draw();
                glib::Propagation::Stop
            });
            drawing_area.add_controller(key_controller);
        }

        // Set up mouse click handling (selection + mouse reporting).
        {
            let click = GestureClick::new();
            click.set_button(0); // Listen for all buttons.

            let state_pressed = state.clone();
            let da_pressed = drawing_area.clone();
            click.connect_pressed(move |gesture, n_press, x, y| {
                let mut state = state_pressed.borrow_mut();
                let button = gesture.current_button();
                let x = (x - state.padding).max(0.0);
                let y = (y - state.padding).max(0.0);
                let col = (x / state.metrics.cell_width) as u16;
                let row = (y / state.metrics.cell_height) as u16;

                let in_mouse_mode = state.terminal.mode().intersects(
                    joitty_terminal::TerminalMode::MOUSE_REPORT_CLICK
                        | joitty_terminal::TerminalMode::MOUSE_DRAG
                        | joitty_terminal::TerminalMode::MOUSE_MOTION,
                );

                // Check modifier keys.
                let mods = gesture
                    .current_event()
                    .map(|e| e.modifier_state())
                    .unwrap_or(gtk4::gdk::ModifierType::empty());
                let shift_held = mods.contains(gtk4::gdk::ModifierType::SHIFT_MASK);

                // Track left button state for drag handling in motion events.
                if button == 1 {
                    state.mouse_left_pressed = true;
                }

                // Shift bypasses mouse reporting mode so the user can always
                // select text, even inside apps like vim/less/htop.
                if in_mouse_mode && !shift_held {
                    if let Some(report) = encode_mouse_event(&state, button, false, col, row) {
                        let fd = state.pty.as_raw_fd();
                        let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                        let _ = file.write_all(&report);
                    }
                } else if button == 1 {
                    let ctrl_held = mods.contains(gtk4::gdk::ModifierType::CONTROL_MASK);

                    // Ctrl+Shift+Click: select command output region.
                    if ctrl_held && shift_held {
                        let abs_row = state.terminal.grid().scrollback_len() + row as usize
                            - state.terminal.display_offset();
                        if let Some((start, end)) = state.terminal.command_output_range(abs_row) {
                            let text = state.terminal.text_in_abs_range(start, end);
                            if !text.is_empty() {
                                if let Some(display) = gtk4::gdk::Display::default() {
                                    display.clipboard().set_text(&text);
                                    display.primary_clipboard().set_text(&text);
                                }
                            }
                        }
                        da_pressed.queue_draw();
                        return;
                    }

                    if ctrl_held {
                        // First check OSC 8 hyperlinks.
                        if let Some(display_row) = state.terminal.display_row(row) {
                            if let Some(cell) = display_row.cell(col) {
                                if let Some(ref uri) = cell.hyperlink {
                                    let uri = uri.clone();
                                    drop(state);
                                    let _ =
                                        std::process::Command::new("xdg-open").arg(&*uri).spawn();
                                    da_pressed.queue_draw();
                                    return;
                                }
                            }
                        }
                        // Then check auto-detected URLs in plain text.
                        if let Some((url, _, _)) = state.terminal.detect_url_at(row, col) {
                            drop(state);
                            let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
                            da_pressed.queue_draw();
                            return;
                        }
                        // Then check custom link patterns.
                        if !state.link_patterns.is_empty() {
                            let mut matched_url: Option<String> = None;
                            if let Some(display_row) = state.terminal.display_row(row) {
                                let mut row_text = String::new();
                                let mut col_byte_map: Vec<u16> = Vec::new();
                                for c in 0..display_row.len() {
                                    if let Some(cell) = display_row.cell(c) {
                                        if cell
                                            .flags
                                            .contains(joitty_terminal::CellFlags::WIDE_CHAR_SPACER)
                                        {
                                            continue;
                                        }
                                        let start = row_text.len();
                                        row_text.push(cell.c);
                                        for _ in start..row_text.len() {
                                            col_byte_map.push(c);
                                        }
                                    }
                                }
                                'outer: for (re, action_template) in &state.link_patterns {
                                    for caps in re.captures_iter(&row_text) {
                                        let full = caps.get(0).unwrap();
                                        let col_start =
                                            col_byte_map.get(full.start()).copied().unwrap_or(0);
                                        let col_end = col_byte_map
                                            .get(full.end().saturating_sub(1))
                                            .copied()
                                            .unwrap_or(0);
                                        if col >= col_start && col <= col_end {
                                            let mut url = action_template.clone();
                                            for i in 0..10 {
                                                let placeholder = format!("${}", i);
                                                if let Some(m) = caps.get(i) {
                                                    url = url.replace(&placeholder, m.as_str());
                                                }
                                            }
                                            matched_url = Some(url);
                                            break 'outer;
                                        }
                                    }
                                }
                            }
                            if let Some(url) = matched_url {
                                drop(state);
                                let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
                                da_pressed.queue_draw();
                                return;
                            }
                        }
                    }
                    // Clear any existing selection.
                    state.selection = None;
                    // Left click: start text selection.
                    let sel_type = match n_press {
                        2 => SelectionType::Word,
                        3 => SelectionType::Line,
                        _ => SelectionType::Normal,
                    };
                    let point = SelectionPoint::new(row, col);
                    state.selection = Some(Selection::new(point, sel_type));
                } else if button == 2 {
                    // Middle click: paste from PRIMARY selection.
                    let bracketed = state
                        .terminal
                        .mode()
                        .contains(joitty_terminal::TerminalMode::BRACKETED_PASTE);
                    let fd = state.pty.as_raw_fd();
                    let confirm = state.confirm_paste;
                    drop(state); // Release borrow before async callback.
                    let da_mid = da_pressed.clone();
                    if let Some(display) = gtk4::gdk::Display::default() {
                        let primary = display.primary_clipboard();
                        primary.read_text_async(gtk4::gio::Cancellable::NONE, move |result| {
                            if let Ok(Some(text)) = result {
                                let text = text.to_string();
                                if confirm {
                                    if let Some(reason) = check_paste_suspicious(&text) {
                                        show_paste_confirmation(&da_mid, reason, text, move |t| {
                                            write_paste(fd, &t, bracketed);
                                        });
                                        return;
                                    }
                                }
                                write_paste(fd, &text, bracketed);
                            }
                        });
                    }
                    da_pressed.queue_draw();
                    return;
                } else if button == 3 {
                    // Right click: show context menu.
                    let has_selection = state
                        .selection
                        .as_ref()
                        .map(|sel| !state.terminal.selected_text(sel).is_empty())
                        .unwrap_or(false);
                    let fd = state.pty.as_raw_fd();
                    let bracketed = state
                        .terminal
                        .mode()
                        .contains(joitty_terminal::TerminalMode::BRACKETED_PASTE);
                    let confirm = state.confirm_paste;
                    let cols = state.terminal.cols();
                    let rows = state.terminal.rows();
                    drop(state);

                    let menu = gtk4::gio::Menu::new();
                    menu.append(Some("Copy"), Some("ctx.copy"));
                    menu.append(Some("Paste"), Some("ctx.paste"));
                    menu.append(Some("Select All"), Some("ctx.select-all"));

                    let popover = gtk4::PopoverMenu::from_model(Some(&menu));
                    popover.set_parent(&da_pressed);
                    popover.set_has_arrow(false);
                    popover.set_pointing_to(Some(&gtk4::gdk::Rectangle::new(
                        x as i32, y as i32, 1, 1,
                    )));

                    // Copy action.
                    let copy_action = gtk4::gio::SimpleAction::new("copy", None);
                    copy_action.set_enabled(has_selection);
                    {
                        let state_copy = state_pressed.clone();
                        copy_action.connect_activate(move |_, _| {
                            let state = state_copy.borrow();
                            if let Some(ref sel) = state.selection {
                                let text = state.terminal.selected_text(sel);
                                if !text.is_empty() {
                                    if let Some(display) = gtk4::gdk::Display::default() {
                                        display.clipboard().set_text(&text);
                                    }
                                }
                            }
                        });
                    }

                    // Paste action.
                    let paste_action = gtk4::gio::SimpleAction::new("paste", None);
                    {
                        let da_paste = da_pressed.clone();
                        paste_action.connect_activate(move |_, _| {
                            if let Some(display) = gtk4::gdk::Display::default() {
                                let clipboard = display.clipboard();
                                let da_cb = da_paste.clone();
                                clipboard.read_text_async(
                                    gtk4::gio::Cancellable::NONE,
                                    move |result| {
                                        if let Ok(Some(text)) = result {
                                            let text = text.to_string();
                                            if confirm {
                                                if let Some(reason) = check_paste_suspicious(&text)
                                                {
                                                    show_paste_confirmation(
                                                        &da_cb,
                                                        reason,
                                                        text,
                                                        move |t| {
                                                            write_paste(fd, &t, bracketed);
                                                        },
                                                    );
                                                    return;
                                                }
                                            }
                                            write_paste(fd, &text, bracketed);
                                        }
                                    },
                                );
                            }
                        });
                    }

                    // Select All action.
                    let select_all_action = gtk4::gio::SimpleAction::new("select-all", None);
                    {
                        let state_sel = state_pressed.clone();
                        let da_sel = da_pressed.clone();
                        select_all_action.connect_activate(move |_, _| {
                            let mut state = state_sel.borrow_mut();
                            let start = SelectionPoint::new(0, 0);
                            let end =
                                SelectionPoint::new(rows.saturating_sub(1), cols.saturating_sub(1));
                            let mut sel = Selection::new(start, SelectionType::Normal);
                            sel.end = end;
                            state.selection = Some(sel);
                            da_sel.queue_draw();
                        });
                    }

                    let action_group = gtk4::gio::SimpleActionGroup::new();
                    action_group.add_action(&copy_action);
                    action_group.add_action(&paste_action);
                    action_group.add_action(&select_all_action);
                    da_pressed.insert_action_group("ctx", Some(&action_group));

                    let da_cleanup = da_pressed.clone();
                    popover.connect_closed(move |p| {
                        p.unparent();
                        da_cleanup.insert_action_group("ctx", gtk4::gio::ActionGroup::NONE);
                    });

                    popover.popup();
                    da_pressed.queue_draw();
                    return;
                }
                da_pressed.queue_draw();
            });

            let state_released = state.clone();
            let da_released = drawing_area.clone();
            click.connect_released(move |gesture, _n_press, x, y| {
                let mut state = state_released.borrow_mut();
                let button = gesture.current_button();

                if button == 1 {
                    state.mouse_left_pressed = false;
                }

                let x = (x - state.padding).max(0.0);
                let y = (y - state.padding).max(0.0);
                let col = (x / state.metrics.cell_width) as u16;
                let row = (y / state.metrics.cell_height) as u16;

                let in_mouse_mode = state.terminal.mode().intersects(
                    joitty_terminal::TerminalMode::MOUSE_REPORT_CLICK
                        | joitty_terminal::TerminalMode::MOUSE_DRAG
                        | joitty_terminal::TerminalMode::MOUSE_MOTION,
                );

                let mods = gesture
                    .current_event()
                    .map(|e| e.modifier_state())
                    .unwrap_or(gtk4::gdk::ModifierType::empty());
                let shift_held = mods.contains(gtk4::gdk::ModifierType::SHIFT_MASK);

                if in_mouse_mode && !shift_held {
                    if let Some(report) = encode_mouse_release(&state, button, col, row) {
                        let fd = state.pty.as_raw_fd();
                        let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                        let _ = file.write_all(&report);
                    }
                }
                // Handle left button release.
                if button == 1 && (!in_mouse_mode || shift_held) {
                    // Check if this was a point click (no drag) — anchor == end.
                    let is_point_click = state
                        .selection
                        .as_ref()
                        .map(|sel| sel.anchor == sel.end)
                        .unwrap_or(false);

                    if is_point_click {
                        // Point click on cursor row: move cursor with arrow keys.
                        if state.terminal.display_offset() == 0
                            && row == state.terminal.cursor().row
                            && col != state.terminal.cursor().col
                        {
                            let cursor_col = state.terminal.cursor().col;
                            let fd = state.pty.as_raw_fd();
                            let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                            if col > cursor_col {
                                for _ in 0..(col - cursor_col) {
                                    let _ = file.write_all(b"\x1b[C");
                                }
                            } else {
                                for _ in 0..(cursor_col - col) {
                                    let _ = file.write_all(b"\x1b[D");
                                }
                            }
                        }
                        // Clear point selection (no visible selection to keep).
                        state.selection = None;
                    } else {
                        // Actual selection: copy to PRIMARY (and CLIPBOARD if configured).
                        if let Some(ref sel) = state.selection {
                            let text = state.terminal.selected_text(sel);
                            if !text.is_empty() {
                                if let Some(display) = gtk4::gdk::Display::default() {
                                    display.primary_clipboard().set_text(&text);
                                    if state.copy_on_select {
                                        display.clipboard().set_text(&text);
                                    }
                                }
                            }
                        }
                    }
                }
                da_released.queue_draw();
            });
            drawing_area.add_controller(click);
        }

        // Set up mouse motion handling (selection drag + mouse tracking modes).
        {
            let state_motion = state.clone();
            let da_motion = drawing_area.clone();
            let motion = EventControllerMotion::new();
            motion.connect_motion(move |ctrl, x, y| {
                let mut state = state_motion.borrow_mut();
                let x = (x - state.padding).max(0.0);
                let y = (y - state.padding).max(0.0);
                let col = (x / state.metrics.cell_width) as u16;
                let row = (y / state.metrics.cell_height) as u16;

                // Skip mouse reporting when Shift is held (user is selecting text).
                let shift_held = ctrl
                    .current_event()
                    .map(|e| e.modifier_state())
                    .unwrap_or(gtk4::gdk::ModifierType::empty())
                    .contains(gtk4::gdk::ModifierType::SHIFT_MASK);

                // Handle left-button drag: update selection or forward to terminal app.
                if state.mouse_left_pressed {
                    let col = col.min(state.terminal.cols().saturating_sub(1));
                    let row = row.min(state.terminal.rows().saturating_sub(1));

                    if state.selection.is_some() {
                        // Update local text selection.
                        if let Some(ref mut sel) = state.selection {
                            sel.end = SelectionPoint::new(row, col);
                        }
                        da_motion.queue_draw();
                    } else if !shift_held {
                        // No local selection: forward drag as button-held motion
                        // to the terminal app (e.g. nvim visual mode).
                        if let Some(report) = encode_mouse_drag(&state, 1, col, row) {
                            let fd = state.pty.as_raw_fd();
                            let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                            let _ = file.write_all(&report);
                        }
                    }
                    return;
                }

                let mode = state.terminal.mode();
                if !shift_held
                    && (mode.contains(joitty_terminal::TerminalMode::MOUSE_MOTION)
                        || mode.contains(joitty_terminal::TerminalMode::MOUSE_DRAG))
                {
                    if let Some(report) = encode_mouse_motion(&state, col, row) {
                        let fd = state.pty.as_raw_fd();
                        let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                        let _ = file.write_all(&report);
                    }
                }

                // Link preview tooltip: check for OSC 8 hyperlinks or auto-detected URLs.
                let mut tooltip_url: Option<String> = None;
                if let Some(display_row) = state.terminal.display_row(row) {
                    if let Some(cell) = display_row.cell(col) {
                        if let Some(ref uri) = cell.hyperlink {
                            tooltip_url = Some(uri.to_string());
                        }
                    }
                }
                if tooltip_url.is_none() {
                    if let Some((url, _, _)) = state.terminal.detect_url_at(row, col) {
                        tooltip_url = Some(url);
                    }
                }
                if let Some(url) = tooltip_url {
                    da_motion.set_tooltip_text(Some(&url));
                } else {
                    da_motion.set_tooltip_text(None);
                }
            });
            drawing_area.add_controller(motion);
        }

        // Set up scroll handling.
        {
            let state_scroll = state.clone();
            let da_scroll = drawing_area.clone();
            let scroll = EventControllerScroll::new(EventControllerScrollFlags::VERTICAL);
            scroll.connect_scroll(move |_ctrl, _dx, dy| {
                let mut state = state_scroll.borrow_mut();
                let mode = state.terminal.mode();
                let in_mouse_mode = mode.intersects(
                    joitty_terminal::TerminalMode::MOUSE_REPORT_CLICK
                        | joitty_terminal::TerminalMode::MOUSE_DRAG
                        | joitty_terminal::TerminalMode::MOUSE_MOTION,
                );

                if in_mouse_mode {
                    let button: u8 = if dy < 0.0 { 64 } else { 65 };
                    if mode.contains(joitty_terminal::TerminalMode::SGR_MOUSE) {
                        let report = format!("\x1b[<{};1;1M", button);
                        let fd = state.pty.as_raw_fd();
                        let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                        let _ = file.write_all(report.as_bytes());
                    } else {
                        let report = [b'\x1b', b'[', b'M', button + 32, 1 + 32, 1 + 32];
                        let fd = state.pty.as_raw_fd();
                        let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                        let _ = file.write_all(&report);
                    }
                } else if mode.contains(joitty_terminal::TerminalMode::ALT_SCREEN) {
                    let key = if dy < 0.0 { b"\x1b[A" } else { b"\x1b[B" };
                    let count = dy.abs().ceil() as usize;
                    let fd = state.pty.as_raw_fd();
                    let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                    for _ in 0..count.min(5) {
                        let _ = file.write_all(key);
                    }
                } else {
                    // Normal mode: smooth scroll through scrollback.
                    // Accumulate pixel offset, convert to line scrolls when
                    // the offset exceeds a full cell height.
                    let pixel_delta = dy * state.metrics.cell_height * 3.0;
                    state.scroll_pixel_offset += pixel_delta;

                    let cell_h = state.metrics.cell_height;
                    while state.scroll_pixel_offset >= cell_h {
                        state.scroll_pixel_offset -= cell_h;
                        state.terminal.scroll_display_down(1);
                    }
                    while state.scroll_pixel_offset <= -cell_h {
                        state.scroll_pixel_offset += cell_h;
                        state.terminal.scroll_display_up(1);
                    }
                }
                da_scroll.queue_draw();
                glib::Propagation::Stop
            });
            drawing_area.add_controller(scroll);
        }

        // Set up a timer to read PTY output and redraw.
        {
            let state = state.clone();
            let da = drawing_area.clone();
            glib::timeout_add_local(Duration::from_millis(8), move || {
                let mut state = state.borrow_mut();
                if state.exited {
                    return glib::ControlFlow::Break;
                }
                let mut needs_draw = false;
                if read_pty_and_process(&mut state) {
                    needs_draw = true;
                }
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;

                // Tick animations.
                if state.terminal.tick_animations(now_ms) {
                    needs_draw = true;
                }
                // Decay visual bell flash (~120ms fade at 8ms ticks).
                if state.bell_flash > 0.0 {
                    state.bell_flash -= 0.065;
                    if state.bell_flash < 0.0 {
                        state.bell_flash = 0.0;
                    }
                    needs_draw = true;
                }
                // Cursor blink: toggle visibility every 500ms.
                if state.cursor_blink
                    && now_ms.saturating_sub(state.cursor_blink_last_toggle_ms) >= 500
                {
                    state.cursor_blink_visible = !state.cursor_blink_visible;
                    state.cursor_blink_last_toggle_ms = now_ms;
                    needs_draw = true;
                }
                // Auto-dismiss notification after 5 seconds.
                if state.notification.is_some()
                    && now_ms.saturating_sub(state.notification_set_ms) >= 5000
                {
                    state.notification = None;
                    needs_draw = true;
                }
                // Animated shaders need continuous redraws.
                if state.has_shaders {
                    needs_draw = true;
                }
                // Request taskbar attention if bell_urgent flag is set.
                // GTK4 removed cross-platform urgency hints, so we use
                // notify-send with critical urgency to trigger taskbar
                // attention on most Linux desktop environments.
                if state.bell_urgent {
                    state.bell_urgent = false;
                    let _ = std::process::Command::new("notify-send")
                        .args([
                            "--app-name=Joitty",
                            "--urgency=critical",
                            "--expire-time=2000",
                            "Joitty",
                            "Bell",
                        ])
                        .spawn();
                }
                // Apply pending window title.
                if let Some(title) = state.pending_title.take() {
                    if let Some(window) = da.root().and_then(|r| r.downcast::<gtk4::Window>().ok())
                    {
                        window.set_title(Some(&title));
                    }
                }
                if needs_draw {
                    // Throttle redraws based on max_fps config.
                    let now_ms = {
                        use std::time::Instant;
                        thread_local! {
                            static ANCHOR: Instant = Instant::now();
                        }
                        ANCHOR.with(|a| a.elapsed().as_millis() as u64)
                    };
                    let interval = state.render_interval_ms;
                    if interval == 0 || now_ms.saturating_sub(state.last_render_ms) >= interval {
                        state.last_render_ms = now_ms;
                        da.queue_draw();
                    }
                }
                if state.exited {
                    // Send SIGHUP to give the shell a chance to clean up,
                    // then reap the child process.
                    const SIGHUP: i32 = 1;
                    const SIGKILL: i32 = 9;
                    if state.child.try_wait().is_none() {
                        state.child.signal(SIGHUP);
                        // Give the child a brief moment to exit, then force-kill.
                        std::thread::sleep(Duration::from_millis(50));
                        if state.child.try_wait().is_none() {
                            state.child.signal(SIGKILL);
                            let _ = state.child.try_wait();
                        }
                    }
                    // Close the window when the shell exits.
                    if let Some(window) = da.root().and_then(|r| r.downcast::<gtk4::Window>().ok())
                    {
                        window.close();
                    }
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        }

        // Handle resize.
        {
            let state = state.clone();
            drawing_area.connect_resize(move |_area, width, height| {
                let mut state = state.borrow_mut();
                let pad2 = state.padding * 2.0;
                let inner_w = (width as f64 - pad2).max(1.0);
                let inner_h = (height as f64 - pad2).max(1.0);
                let new_cols = (inner_w / state.metrics.cell_width).floor() as u16;
                let new_rows = (inner_h / state.metrics.cell_height).floor() as u16;

                if new_cols > 0 && new_rows > 0 {
                    let new_cols = new_cols.max(2);
                    let new_rows = new_rows.max(1);
                    state.terminal.resize(new_cols, new_rows);
                    let (cw, ch) = (state.metrics.cell_width, state.metrics.cell_height);
                    state.terminal.set_cell_pixel_size(cw, ch);
                    let size = PtySize {
                        cols: new_cols,
                        rows: new_rows,
                        pixel_width: width as u16,
                        pixel_height: height as u16,
                    };
                    let _ = state.pty.resize(size);
                    // Resize wgpu renderer.
                    if let Some(ref mut renderer) = state.wgpu_renderer {
                        renderer.resize(width as u32, height as u32);
                    }
                    tracing::debug!(new_cols, new_rows, "terminal resized");
                }
            });
        }

        // Grab focus when the widget is mapped and activate IME.
        {
            let im = im_context.clone();
            drawing_area.connect_map(move |da| {
                da.grab_focus();
                im.set_client_widget(Some(da));
                im.focus_in();
            });
        }

        // Focus event reporting (mode 1004): send \e[I on focus-in, \e[O on focus-out.
        {
            let focus_ctrl = gtk4::EventControllerFocus::new();
            let state_focus_in = state.clone();
            focus_ctrl.connect_enter(move |_ctrl| {
                let state = state_focus_in.borrow();
                if state
                    .terminal
                    .mode()
                    .contains(joitty_terminal::TerminalMode::FOCUS_IN_OUT)
                {
                    let fd = state.pty.as_raw_fd();
                    let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                    let _ = file.write_all(b"\x1b[I");
                }
            });
            let state_focus_out = state.clone();
            focus_ctrl.connect_leave(move |_ctrl| {
                let state = state_focus_out.borrow();
                if state
                    .terminal
                    .mode()
                    .contains(joitty_terminal::TerminalMode::FOCUS_IN_OUT)
                {
                    let fd = state.pty.as_raw_fd();
                    let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                    let _ = file.write_all(b"\x1b[O");
                }
            });
            drawing_area.add_controller(focus_ctrl);
        }

        // Set up config file watcher for live reload.
        if let Some(config_path) = config_path {
            let state_reload = state.clone();
            let da_reload = drawing_area.clone();
            let pending = Rc::new(RefCell::new(false));

            // Use a std channel to bridge the notify thread to the GTK main loop.
            let (tx, rx) = std::sync::mpsc::channel::<()>();

            // Poll the channel on a low-frequency timer.
            let pending_clone = pending.clone();
            glib::timeout_add_local(Duration::from_millis(250), move || {
                if rx.try_recv().is_ok() {
                    // Drain any extra signals.
                    while rx.try_recv().is_ok() {}
                    // Debounce: only schedule one reload at a time.
                    if !*pending_clone.borrow() {
                        *pending_clone.borrow_mut() = true;
                        let state_inner = state_reload.clone();
                        let da_inner = da_reload.clone();
                        let pending_inner = pending_clone.clone();
                        glib::timeout_add_local_once(Duration::from_millis(150), move || {
                            *pending_inner.borrow_mut() = false;
                            if let Some(path) = joitty_config::default_config_path() {
                                match joitty_config::load_config(&path) {
                                    Ok(new_config) => {
                                        tracing::info!("config reloaded");
                                        apply_config_reload(&state_inner, &da_inner, &new_config);
                                    }
                                    Err(e) => {
                                        tracing::warn!("config reload error: {}", e);
                                        let now_ms = std::time::SystemTime::now()
                                            .duration_since(std::time::UNIX_EPOCH)
                                            .unwrap_or_default()
                                            .as_millis()
                                            as u64;
                                        let mut st = state_inner.borrow_mut();
                                        st.notification = Some(format!("Config error: {}", e));
                                        st.notification_set_ms = now_ms;
                                        da_inner.queue_draw();
                                    }
                                }
                            }
                        });
                    }
                }
                glib::ControlFlow::Continue
            });

            // Spawn the notify watcher on a background thread.
            std::thread::spawn(move || {
                use notify::{Event, EventKind, RecursiveMode, Watcher};
                let mut watcher = match notify::recommended_watcher(move |res: Result<Event, _>| {
                    if let Ok(event) = res {
                        if matches!(event.kind, EventKind::Modify(_) | EventKind::Create(_)) {
                            let _ = tx.send(());
                        }
                    }
                }) {
                    Ok(w) => w,
                    Err(e) => {
                        tracing::warn!("failed to create config watcher: {}", e);
                        return;
                    }
                };
                // Watch the parent directory (handles editors that write to a
                // temp file and rename).
                let watch_path = config_path.parent().unwrap_or(&config_path);
                if let Err(e) = watcher.watch(watch_path, RecursiveMode::NonRecursive) {
                    tracing::warn!("failed to watch config dir: {}", e);
                    return;
                }
                tracing::info!(?watch_path, "config file watcher started");
                // Keep the watcher alive by parking the thread.
                loop {
                    std::thread::park();
                }
            });
        }

        // Listen for system dark mode changes to auto-switch themes.
        {
            let state_dark = state.clone();
            let da_dark = drawing_area.clone();
            if let Some(settings) = gtk4::Settings::default() {
                settings.connect_gtk_application_prefer_dark_theme_notify(move |settings| {
                    let auto = state_dark.borrow().auto_theme.clone();
                    if let Some(auto) = auto {
                        let is_dark = settings.is_gtk_application_prefer_dark_theme();
                        let name = if is_dark { &auto.dark } else { &auto.light };
                        let theme = Theme::by_name(name);
                        tracing::info!(is_dark, theme = name, "auto-switched theme");
                        state_dark.borrow_mut().theme = theme;
                    }
                    da_dark.queue_draw();
                });
            }
        }

        Ok(TerminalWidget {
            drawing_area,
            child_pid,
            state: state.clone(),
        })
    }

    pub fn widget(&self) -> Widget {
        self.drawing_area.clone().upcast()
    }

    /// Return the child process PID (for sending signals on window close).
    pub fn child_pid(&self) -> i32 {
        self.child_pid
    }

    /// Show a notification toast (auto-dismissed after 5 seconds).
    pub fn notify(&self, msg: String) {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let mut state = self.state.borrow_mut();
        state.notification = Some(msg);
        state.notification_set_ms = now_ms;
        drop(state);
        self.drawing_area.queue_draw();
    }
}

/// Read available data from the PTY and process it through the parser/terminal.
/// Returns true if any data was processed (screen needs redraw).
fn read_pty_and_process(state: &mut TerminalState) -> bool {
    let buf = state.read_buf.as_mut_slice();
    let fd = state.pty.as_raw_fd();
    let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
    let mut any_data = false;

    // Accumulate all parsed actions across reads, then process once.
    // This avoids per-read overhead in terminal.process() (auto-scroll
    // reset, content_generation bump) and produces a single
    // content_generation increment for the entire batch.
    let mut actions = Vec::new();

    // Read in a loop to drain available data.
    loop {
        match file.read(buf) {
            Ok(0) => {
                // EOF: child process closed the PTY.
                state.exited = true;
                break;
            }
            Ok(n) => {
                actions.extend(state.parser.advance(&buf[..n]));
                any_data = true;
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(e) => {
                // EIO (errno 5) means the child exited and the slave PTY closed.
                if e.raw_os_error() == Some(5) {
                    tracing::info!("child process exited");
                } else {
                    tracing::error!(?e, "PTY read error");
                }
                state.exited = true;
                break;
            }
        }
    }

    // Process all accumulated actions in one batch.
    if !actions.is_empty() {
        state.terminal.process(&actions);
    }

    // Process terminal events (DSR responses, title changes, etc.).
    let events = state.terminal.drain_events();
    for event in events {
        match event {
            TerminalEvent::CursorPositionReport { row, col } => {
                let response = format!("\x1b[{};{}R", row, col);
                let _ = file.write_all(response.as_bytes());
            }
            TerminalEvent::DeviceAttributesReport => {
                // Report as VT220 with basic capabilities.
                let _ = file.write_all(b"\x1b[?62;22c");
            }
            TerminalEvent::SecondaryDeviceAttributesReport => {
                // Report: type=1 (VT220), firmware=0, ROM=0.
                let _ = file.write_all(b"\x1b[>1;0;0c");
            }
            TerminalEvent::TerminalVersionReport => {
                // XTVERSION response: DCS > | terminal_name version ST
                let response = format!("\x1bP>|joitty {}\x1b\\", env!("CARGO_PKG_VERSION"));
                let _ = file.write_all(response.as_bytes());
            }
            TerminalEvent::ModeReport {
                mode,
                private,
                value,
            } => {
                if private {
                    let response = format!("\x1b[?{};{}$y", mode, value);
                    let _ = file.write_all(response.as_bytes());
                } else {
                    let response = format!("\x1b[{};{}$y", mode, value);
                    let _ = file.write_all(response.as_bytes());
                }
            }
            TerminalEvent::SetTitle(title) => {
                state.pending_title = Some(title.clone());
            }
            TerminalEvent::Bell => {
                if state.bell_config.visual {
                    state.bell_flash = 1.0;
                }
                if state.bell_config.notification {
                    let _ = std::process::Command::new("notify-send")
                        .args([
                            "--app-name=Joitty",
                            "--expire-time=3000",
                            "Bell",
                            "Terminal bell",
                        ])
                        .spawn();
                }
                if state.bell_config.urgent {
                    state.bell_urgent = true;
                }
            }
            TerminalEvent::Clipboard(data) => {
                // OSC 52: format is "<selection>;<base64>" or "<selection>;?" for query.
                if let Some(semi) = data.find(';') {
                    let selection = &data[..semi];
                    let payload = &data[semi + 1..];

                    // Determine which clipboard to use.
                    // "c" = CLIPBOARD, "p"/"s" = PRIMARY, default to CLIPBOARD.
                    let use_primary = selection.contains('p') || selection.contains('s');

                    if let Some(display) = gtk4::gdk::Display::default() {
                        let clipboard = if use_primary {
                            display.primary_clipboard()
                        } else {
                            display.clipboard()
                        };

                        if payload == "?" {
                            // Query: read clipboard and respond with base64-encoded contents.
                            let fd = state.pty.as_raw_fd();
                            let sel = selection.to_owned();
                            clipboard.read_text_async(
                                gtk4::gio::Cancellable::NONE,
                                move |result| {
                                    use base64::Engine;
                                    if let Ok(Some(text)) = result {
                                        let encoded = base64::engine::general_purpose::STANDARD
                                            .encode(text.as_bytes());
                                        let response = format!("\x1b]52;{};{}\x07", sel, encoded);
                                        let mut f =
                                            unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
                                        let _ = f.write_all(response.as_bytes());
                                    }
                                },
                            );
                        } else {
                            // Set: decode base64 and write to clipboard.
                            use base64::Engine;
                            if let Ok(bytes) =
                                base64::engine::general_purpose::STANDARD.decode(payload)
                            {
                                if let Ok(text) = String::from_utf8(bytes) {
                                    clipboard.set_text(&text);
                                }
                            }
                        }
                    }
                }
            }
            TerminalEvent::SetWorkingDirectory(uri) => {
                // OSC 7 URI format: file://hostname/path
                let path = if let Some(rest) = uri.strip_prefix("file://") {
                    // Strip hostname part (everything up to the next /).
                    rest.find('/').map(|i| &rest[i..]).unwrap_or(rest)
                } else {
                    &uri
                };
                state.cwd = Some(path.to_string());
                tracing::debug!(path, "working directory changed");
            }
            TerminalEvent::KittyKeyboardReport(flags) => {
                let response = format!("\x1b[?{}u", flags);
                let _ = file.write_all(response.as_bytes());
            }
            TerminalEvent::KittyGraphicsResponse(resp) => {
                let _ = file.write_all(resp.as_bytes());
            }
            TerminalEvent::DecrqssResponse { valid, response } => {
                // DCS Ps $ r <data> ST — Ps=1 for valid, Ps=0 for invalid.
                let ps = if valid { 1 } else { 0 };
                let resp = format!("\x1bP{}$r{}\x1b\\", ps, response);
                let _ = file.write_all(resp.as_bytes());
            }
            TerminalEvent::XtgettcapResponse {
                hex_name,
                hex_value,
            } => {
                // DCS 1 + r <hex_name>=<hex_value> ST for known caps,
                // DCS 0 + r ST for unknown.
                let resp = match hex_value {
                    Some(val) => format!("\x1bP1+r{}={}\x1b\\", hex_name, val),
                    None => format!("\x1bP0+r{}\x1b\\", hex_name),
                };
                let _ = file.write_all(resp.as_bytes());
            }
        }
    }

    any_data
}

/// Resolve the active theme from config, considering auto_theme and system preference.
fn resolve_theme_from_config(config: &Config) -> Option<&'static Theme> {
    if let Some(ref auto) = config.colors.auto_theme {
        let is_dark = gtk4::Settings::default()
            .map(|s| s.is_gtk_application_prefer_dark_theme())
            .unwrap_or(true);
        let name = if is_dark { &auto.dark } else { &auto.light };
        Theme::by_name(name)
    } else {
        Theme::by_name(&config.colors.theme)
    }
}

/// Apply hot-reloadable config fields to the running terminal.
fn apply_config_reload(state: &Rc<RefCell<TerminalState>>, da: &DrawingArea, config: &Config) {
    let mut state = state.borrow_mut();

    // Update keybindings.
    state.keybindings = config.keybindings.clone();

    // Update palette commands.
    state.palette_commands = config.palette_commands.clone();

    // Update mouse settings.
    state.copy_on_select = config.mouse.copy_on_select;

    // Update theme, auto_theme, and contrast config.
    state.auto_theme = config.colors.auto_theme.clone();
    state.theme = resolve_theme_from_config(config);
    state.minimum_contrast = config.colors.minimum_contrast;

    // Update font if changed.
    let new_font_desc = {
        let mut desc = FontDescription::new();
        desc.set_family(&config.font.family);
        desc.set_size((config.font.size * pango::SCALE as f64) as i32);
        desc
    };
    if new_font_desc != state.font_desc {
        state.font_desc = new_font_desc;
        state.metrics = measure_font(&state.font_desc);
        // Rebuild codepoint font descs.
        state.codepoint_font_descs.clear();
        for entry in &config.font.codepoint_map {
            if !state.codepoint_font_descs.contains_key(&entry.family) {
                let mut desc = FontDescription::new();
                desc.set_family(&entry.family);
                desc.set_size((config.font.size * pango::SCALE as f64) as i32);
                state
                    .codepoint_font_descs
                    .insert(entry.family.clone(), desc);
            }
        }
        state.font_config = config.font.clone();
        tracing::info!(
            family = %config.font.family,
            size = config.font.size,
            "font updated from config reload"
        );
    }

    // Update colors if overridden in config.
    if let Some(ref fg) = config.colors.foreground {
        if let Some(color) = joitty_terminal::Color::parse_x11_color(fg) {
            state.terminal.set_default_foreground(color);
        }
    }
    if let Some(ref bg) = config.colors.background {
        if let Some(color) = joitty_terminal::Color::parse_x11_color(bg) {
            state.terminal.set_default_background(color);
        }
    }

    // Update cursor color from config.
    if let Some(ref cc) = config.colors.cursor_color {
        if let Some(color) = joitty_terminal::Color::parse_x11_color(cc) {
            state.terminal.set_cursor_color(color);
        }
    }

    // Update bell config.
    state.bell_config = config.bell.clone();

    // Update confirm_paste.
    state.confirm_paste = config.confirm_paste;

    // Update cursor blink.
    state.cursor_blink = config.cursor.blink;

    // Update render interval from max_fps.
    state.render_interval_ms = if config.max_fps == 0 {
        0
    } else {
        1000 / config.max_fps as u64
    };

    // Update opacity.
    state.opacity = config.window.opacity;

    // Update padding.
    state.padding = config.window.padding as f64;

    // Update scrollback limits.
    state
        .terminal
        .set_scrollback_limit_bytes(config.scrollback_limit_bytes);

    // Update graphics storage limit.
    state
        .terminal
        .set_image_storage_limit(config.graphics_storage_limit);

    // Rebuild link patterns.
    let mut patterns = Vec::new();
    for lp in &config.link_patterns {
        if let Ok(re) = regex::Regex::new(&lp.regex) {
            patterns.push((re, lp.action.clone()));
        }
    }
    state.link_patterns = patterns;

    da.queue_draw();
}

/// Helper to borrow a raw fd without taking ownership.
trait FromRawFdBorrowed {
    unsafe fn from_raw_fd_borrowed(fd: i32) -> Self;
}

impl FromRawFdBorrowed for std::fs::File {
    unsafe fn from_raw_fd_borrowed(fd: i32) -> Self {
        use std::os::fd::FromRawFd;
        let file = std::fs::File::from_raw_fd(fd);
        // We need to clone to get an independent handle, then forget the original
        // to avoid closing the fd when dropped.
        let cloned = match file.try_clone() {
            Ok(f) => {
                std::mem::forget(file);
                f
            }
            Err(e) => {
                eprintln!("joitty: failed to clone fd {fd}: {e}");
                std::mem::forget(file);
                // Fall back to /dev/null so writes silently succeed.
                std::fs::File::open("/dev/null").unwrap_or_else(|_| std::fs::File::from_raw_fd(-1))
            }
        };
        cloned
    }
}
