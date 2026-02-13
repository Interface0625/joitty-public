--- Joitty terminal emulator — Lua config type definitions.
--- Place this file alongside your config or add it to your LuaLS workspace
--- for autocompletion and type checking.
---
--- Config file location: ~/.config/joitty/config.lua
--- The config file must return a table matching the JoittyConfig shape.

------------------------------------------------------------------------
-- Enums
------------------------------------------------------------------------

--- @alias RendererBackend "auto" | "wgpu" | "cairo"
--- @alias CursorStyle "block" | "bar" | "underline"
--- @alias DecorationMode "auto" | "server" | "client" | "none"
--- @alias StartupMode "normal" | "maximized" | "fullscreen"
--- @alias BindingAction
--- | "copy"
--- | "paste"
--- | "scroll_page_up"
--- | "scroll_page_down"
--- | "scroll_to_top"
--- | "scroll_to_bottom"
--- | "search_forward"
--- | "search_backward"
--- | "toggle_search"
--- | "prev_prompt"
--- | "next_prompt"
--- | "new_window"
--- | "command_palette"
--- | "toggle_inspector"
--- | "toggle_vi_mode"

------------------------------------------------------------------------
-- Sub-config classes
------------------------------------------------------------------------

--- A mapping from a Unicode codepoint range to a specific font family.
--- @class CodepointMapEntry
--- @field range integer[] Inclusive codepoint range {start, end} (e.g. {0xE000, 0xF1AF0}).
--- @field family string Font family to use for codepoints in this range.

--- Font configuration.
--- @class FontConfig
--- @field family? string Primary font family name (default: "Monospace").
--- @field size? number Font size in points (default: 13.0).
--- @field bold_family? string Bold font family override.
--- @field italic_family? string Italic font family override.
--- @field bold_italic_family? string Bold-italic font family override.
--- @field features? string[] OpenType features to enable/disable (e.g. {"-calt", "+ss01"}).
--- @field variations? string[] Font variation axis settings (e.g. {"wght=500", "wdth=90"}).
--- @field thicken? boolean Thicken font strokes for low-DPI displays (default: false).
--- @field codepoint_map? CodepointMapEntry[] Map codepoint ranges to different font families.

--- Window configuration.
--- @class WindowConfig
--- @field width? integer Initial width in columns (default: 80).
--- @field height? integer Initial height in rows (default: 24).
--- @field padding? integer Padding in pixels around terminal content (default: 2).
--- @field opacity? number Window opacity 0.0–1.0 (default: 1.0).
--- @field decorations? DecorationMode Window decoration mode (default: "auto").
--- @field title? string Window title; empty = use shell-reported title (default: "").
--- @field startup_mode? StartupMode Startup window mode (default: "normal").

--- Cursor configuration.
--- @class CursorConfig
--- @field style? CursorStyle Cursor shape (default: "block").
--- @field blink? boolean Whether the cursor blinks (default: true).

--- Auto-theme configuration for light/dark mode switching.
--- @class AutoTheme
--- @field light string Theme name for light mode.
--- @field dark string Theme name for dark mode.

--- Color configuration.
--- @class ColorConfig
--- @field theme? string Color theme name (default: "catppuccin-mocha").
--- @field auto_theme? AutoTheme Auto-switch themes based on system preference.
--- @field foreground? string Foreground color override (hex, e.g. "#cdd6f4").
--- @field background? string Background color override (hex, e.g. "#1e1e2e").
--- @field cursor_color? string Cursor color override.
--- @field selection_foreground? string Selection foreground color override.
--- @field selection_background? string Selection background color override.
--- @field minimum_contrast? number Minimum contrast ratio 1.0–21.0 (WCAG AA = 4.5).

--- Mouse configuration.
--- @class MouseConfig
--- @field hide_while_typing? boolean Hide cursor while typing (default: true).
--- @field scroll_multiplier? number Scroll speed multiplier (default: 1.0).
--- @field copy_on_select? boolean Copy text to clipboard on selection (default: false).

--- Bell configuration.
--- @class BellConfig
--- @field visual? boolean Show visual flash on bell (default: true).
--- @field notification? boolean Send desktop notification on bell (default: false).
--- @field urgent? boolean Request window manager urgency hint (default: true).

--- A keybinding definition.
--- @class Keybinding
--- @field key string Key name (e.g. "c", "v", "page_up", "home", "escape").
--- @field mods? string Modifiers (e.g. "ctrl+shift", "shift", "ctrl").
--- @field action BindingAction Action to perform.

--- A custom link pattern for Ctrl+click.
--- In the `action` string, `$0` is the full match, `$1`–`$9` are capture groups.
--- @class LinkPattern
--- @field regex string Regex pattern to match against row text.
--- @field action string URL template (e.g. "https://jira.example.com/$0").

--- A custom command palette entry.
--- @class PaletteCommand
--- @field label string Label shown in the command palette.
--- @field command string Shell command to execute (via sh -c).

------------------------------------------------------------------------
-- Top-level config
------------------------------------------------------------------------

--- Top-level Joitty configuration table.
--- @class JoittyConfig
--- @field font? FontConfig Font configuration.
--- @field shell? string Shell to run (default: $SHELL or /bin/sh).
--- @field working_directory? string Working directory for new terminals.
--- @field scrollback_limit? integer Scrollback buffer size in lines (default: 10000).
--- @field scrollback_limit_bytes? integer Scrollback memory limit in bytes; 0 = unlimited (default: 0).
--- @field window? WindowConfig Window configuration.
--- @field cursor? CursorConfig Cursor configuration.
--- @field colors? ColorConfig Color configuration.
--- @field mouse? MouseConfig Mouse configuration.
--- @field keybindings? Keybinding[] Key bindings (replaces defaults when set).
--- @field confirm_close? boolean Confirm before closing with running processes (default: true).
--- @field confirm_paste? boolean Confirm suspicious pastes (default: true).
--- @field bell? BellConfig Bell configuration.
--- @field link_patterns? LinkPattern[] Custom link patterns for Ctrl+click.
--- @field palette_commands? PaletteCommand[] Custom command palette entries.
--- @field shell_integration? boolean Inject shell integration scripts (default: true).
--- @field renderer? RendererBackend Renderer backend (default: "auto").
--- @field shader_paths? string[] Paths to custom WGSL post-processing shaders.
--- @field graphics_storage_limit? integer Max Kitty graphics memory in bytes (default: 335544320 = 320 MB).
--- @field max_fps? integer Max frames per second (default: 60). 0 = unlimited.

------------------------------------------------------------------------
-- joitty module (global)
------------------------------------------------------------------------

--- @class JoittyModule
--- @field target_triple string Build target triple (e.g. "x86_64-linux-unix").
local joitty = {}

--- Get the system hostname.
--- @return string
function joitty.hostname() end

--- Read a whitelisted environment variable.
--- Allowed: HOME, USER, SHELL, TERM, LANG, LC_ALL, XDG_CONFIG_HOME,
--- XDG_DATA_HOME, XDG_SESSION_TYPE, WAYLAND_DISPLAY, DISPLAY.
--- @param name string Environment variable name.
--- @return string|nil
function joitty.env(name) end

--- @type JoittyConfig
local config = {}

return config
