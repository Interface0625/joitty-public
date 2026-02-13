use joitty_font::FontConfig;
use serde::{Deserialize, Serialize};

/// Top-level configuration for Joitty.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Font configuration.
    #[serde(default)]
    pub font: FontConfig,

    /// Shell command to run (None = use $SHELL or /bin/sh).
    #[serde(default)]
    pub shell: Option<String>,

    /// Command to execute instead of a shell (set via `-e`).
    /// When set, the command is exec'd directly (not as a login shell).
    #[serde(skip)]
    pub execute: Option<Vec<String>>,

    /// Working directory for new terminals.
    #[serde(default)]
    pub working_directory: Option<String>,

    /// Scrollback buffer size in lines.
    #[serde(default = "default_scrollback")]
    pub scrollback_limit: usize,

    /// Optional scrollback memory limit in bytes. When set (non-zero),
    /// scrollback is trimmed if its estimated memory exceeds this value,
    /// even if the line count is under scrollback_limit. 0 = no byte limit.
    #[serde(default)]
    pub scrollback_limit_bytes: usize,

    /// Window configuration.
    #[serde(default)]
    pub window: WindowConfig,

    /// Cursor configuration.
    #[serde(default)]
    pub cursor: CursorConfig,

    /// Color configuration.
    #[serde(default)]
    pub colors: ColorConfig,

    /// Mouse configuration.
    #[serde(default)]
    pub mouse: MouseConfig,

    /// Keybindings.
    #[serde(default = "default_keybindings")]
    pub keybindings: Vec<Keybinding>,

    /// Whether to confirm before closing with running processes.
    #[serde(default = "default_true")]
    pub confirm_close: bool,

    /// Whether to show a confirmation dialog for suspicious pastes
    /// (multiline, contains escape sequences, sudo, pipe-to-shell, etc.).
    #[serde(default = "default_true")]
    pub confirm_paste: bool,

    /// Bell configuration.
    #[serde(default)]
    pub bell: BellConfig,

    /// Custom link patterns for Ctrl+click.
    #[serde(default)]
    pub link_patterns: Vec<LinkPattern>,

    /// Custom command palette entries.
    #[serde(default)]
    pub palette_commands: Vec<PaletteCommand>,

    /// Whether to automatically inject shell integration scripts.
    #[serde(default = "default_true")]
    pub shell_integration: bool,

    /// Renderer backend selection.
    #[serde(default)]
    pub renderer: RendererBackend,

    /// Paths to custom WGSL post-processing shaders.
    #[serde(default)]
    pub shader_paths: Vec<String>,

    /// Maximum memory for Kitty graphics image storage in bytes.
    /// Default is 320 MB (335544320 bytes). Set to 0 to disable the limit.
    #[serde(default = "default_graphics_storage_limit")]
    pub graphics_storage_limit: usize,

    /// Maximum frames per second for rendering. Default is 120.
    /// Lower values reduce GPU/CPU usage. 0 means unlimited (render every tick).
    #[serde(default = "default_max_fps")]
    pub max_fps: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            font: FontConfig::default(),
            shell: None,
            execute: None,
            working_directory: None,
            scrollback_limit: default_scrollback(),
            scrollback_limit_bytes: 0,
            window: WindowConfig::default(),
            cursor: CursorConfig::default(),
            colors: ColorConfig::default(),
            mouse: MouseConfig::default(),
            keybindings: default_keybindings(),
            confirm_close: true,
            confirm_paste: true,
            bell: BellConfig::default(),
            link_patterns: Vec::new(),
            palette_commands: Vec::new(),
            shell_integration: true,
            renderer: RendererBackend::default(),
            shader_paths: Vec::new(),
            graphics_storage_limit: default_graphics_storage_limit(),
            max_fps: default_max_fps(),
        }
    }
}

/// Renderer backend selection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RendererBackend {
    /// Try wgpu first, fall back to Cairo on failure.
    #[default]
    Auto,
    /// Force wgpu GPU renderer.
    Wgpu,
    /// Force Cairo CPU renderer (fallback).
    Cairo,
}

/// Bell configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BellConfig {
    /// Show a visual flash on bell.
    #[serde(default = "default_true")]
    pub visual: bool,
    /// Send a desktop notification on bell.
    #[serde(default)]
    pub notification: bool,
    /// Request window manager attention (urgency hint) on bell.
    #[serde(default = "default_true")]
    pub urgent: bool,
}

impl Default for BellConfig {
    fn default() -> Self {
        Self {
            visual: true,
            notification: false,
            urgent: true,
        }
    }
}

/// A custom link pattern: regex matched on Ctrl+click, with a URL action template.
/// In the `action` string, `$0` is replaced with the full match, `$1`..`$9` with
/// capture groups.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkPattern {
    /// Regex pattern to match against row text.
    pub regex: String,
    /// Action URL template (e.g., `https://jira.example.com/$0`).
    pub action: String,
}

/// A custom command palette entry that runs a shell command.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaletteCommand {
    /// Label shown in the command palette.
    pub label: String,
    /// Shell command to execute (via `sh -c`).
    pub command: String,
}

/// Window configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowConfig {
    /// Initial width in columns.
    #[serde(default = "default_cols")]
    pub width: u16,
    /// Initial height in rows.
    #[serde(default = "default_rows")]
    pub height: u16,
    /// Padding in pixels around the terminal content.
    #[serde(default = "default_padding")]
    pub padding: u16,
    /// Window opacity (0.0 to 1.0).
    #[serde(default = "default_opacity")]
    pub opacity: f64,
    /// Window decorations mode.
    #[serde(default)]
    pub decorations: DecorationMode,
    /// Window title (empty = use shell-reported title).
    #[serde(default)]
    pub title: String,
    /// Startup mode.
    #[serde(default)]
    pub startup_mode: StartupMode,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            width: default_cols(),
            height: default_rows(),
            padding: default_padding(),
            opacity: default_opacity(),
            decorations: DecorationMode::Auto,
            title: String::new(),
            startup_mode: StartupMode::Normal,
        }
    }
}

/// Window decoration mode.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecorationMode {
    #[default]
    Auto,
    Server,
    Client,
    None,
}

/// Window startup mode.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartupMode {
    #[default]
    Normal,
    Maximized,
    Fullscreen,
}

/// Cursor configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CursorConfig {
    /// Cursor style.
    #[serde(default)]
    pub style: CursorStyle,
    /// Whether the cursor blinks.
    #[serde(default = "default_true")]
    pub blink: bool,
}

impl Default for CursorConfig {
    fn default() -> Self {
        Self {
            style: CursorStyle::Block,
            blink: true,
        }
    }
}

/// Cursor style.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorStyle {
    #[default]
    Block,
    Bar,
    Underline,
}

/// Color configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColorConfig {
    /// Color theme name (built-in or custom).
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Auto-switch themes based on system light/dark preference.
    /// When set, overrides `theme` based on the desktop color scheme.
    #[serde(default)]
    pub auto_theme: Option<AutoTheme>,
    /// Foreground color override (hex, e.g., "#cdd6f4").
    #[serde(default)]
    pub foreground: Option<String>,
    /// Background color override (hex, e.g., "#1e1e2e").
    #[serde(default)]
    pub background: Option<String>,
    /// Cursor color override.
    #[serde(default)]
    pub cursor_color: Option<String>,
    /// Selection foreground color override.
    #[serde(default)]
    pub selection_foreground: Option<String>,
    /// Selection background color override.
    #[serde(default)]
    pub selection_background: Option<String>,
    /// Minimum contrast ratio (1.0-21.0) between foreground and background.
    /// When set, foreground colors are adjusted to meet this contrast.
    /// WCAG AA requires 4.5 for normal text, 3.0 for large text.
    #[serde(default)]
    pub minimum_contrast: Option<f64>,
}

/// Auto-theme configuration for light/dark mode switching.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoTheme {
    /// Theme name for light mode.
    pub light: String,
    /// Theme name for dark mode.
    pub dark: String,
}

impl Default for ColorConfig {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            auto_theme: None,
            foreground: None,
            background: None,
            cursor_color: None,
            selection_foreground: None,
            selection_background: None,
            minimum_contrast: None,
        }
    }
}

/// Mouse configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MouseConfig {
    /// Hide mouse cursor while typing.
    #[serde(default = "default_true")]
    pub hide_while_typing: bool,
    /// Scroll multiplier.
    #[serde(default = "default_scroll_multiplier")]
    pub scroll_multiplier: f64,
    /// Copy text on selection.
    #[serde(default)]
    pub copy_on_select: bool,
}

impl Default for MouseConfig {
    fn default() -> Self {
        Self {
            hide_while_typing: true,
            scroll_multiplier: 1.0,
            copy_on_select: false,
        }
    }
}

/// A terminal action that can be bound to a key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingAction {
    Copy,
    Paste,
    ScrollPageUp,
    ScrollPageDown,
    ScrollToTop,
    ScrollToBottom,
    SearchForward,
    SearchBackward,
    ToggleSearch,
    PrevPrompt,
    NextPrompt,
    NewWindow,
    CommandPalette,
    ToggleInspector,
    ToggleViMode,
}

/// A keybinding: key name + modifiers + action.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Keybinding {
    /// Key name (e.g., "c", "v", "page_up", "home", "end").
    pub key: String,
    /// Modifiers (e.g., "ctrl+shift", "shift").
    #[serde(default)]
    pub mods: String,
    /// Action to perform.
    pub action: BindingAction,
}

fn default_keybindings() -> Vec<Keybinding> {
    vec![
        Keybinding {
            key: "c".into(),
            mods: "ctrl+shift".into(),
            action: BindingAction::Copy,
        },
        Keybinding {
            key: "v".into(),
            mods: "ctrl+shift".into(),
            action: BindingAction::Paste,
        },
        Keybinding {
            key: "page_up".into(),
            mods: "shift".into(),
            action: BindingAction::ScrollPageUp,
        },
        Keybinding {
            key: "page_down".into(),
            mods: "shift".into(),
            action: BindingAction::ScrollPageDown,
        },
        Keybinding {
            key: "home".into(),
            mods: "shift".into(),
            action: BindingAction::ScrollToTop,
        },
        Keybinding {
            key: "end".into(),
            mods: "shift".into(),
            action: BindingAction::ScrollToBottom,
        },
        Keybinding {
            key: "f".into(),
            mods: "ctrl+shift".into(),
            action: BindingAction::ToggleSearch,
        },
        Keybinding {
            key: "up".into(),
            mods: "ctrl+shift".into(),
            action: BindingAction::PrevPrompt,
        },
        Keybinding {
            key: "down".into(),
            mods: "ctrl+shift".into(),
            action: BindingAction::NextPrompt,
        },
        Keybinding {
            key: "n".into(),
            mods: "ctrl+shift".into(),
            action: BindingAction::NewWindow,
        },
        Keybinding {
            key: "p".into(),
            mods: "ctrl+shift".into(),
            action: BindingAction::CommandPalette,
        },
        Keybinding {
            key: "i".into(),
            mods: "ctrl+shift".into(),
            action: BindingAction::ToggleInspector,
        },
        Keybinding {
            key: "escape".into(),
            mods: "ctrl+shift".into(),
            action: BindingAction::ToggleViMode,
        },
    ]
}

fn default_scrollback() -> usize {
    10_000
}
fn default_cols() -> u16 {
    80
}
fn default_rows() -> u16 {
    24
}
fn default_padding() -> u16 {
    2
}
fn default_opacity() -> f64 {
    1.0
}
fn default_theme() -> String {
    "catppuccin-mocha".to_string()
}
fn default_true() -> bool {
    true
}
fn default_scroll_multiplier() -> f64 {
    1.0
}
fn default_graphics_storage_limit() -> usize {
    320 * 1024 * 1024 // 320 MB
}
fn default_max_fps() -> u32 {
    60
}

impl Config {
    /// Validate and clamp config values to sensible ranges.
    /// Logs warnings for values that were corrected.
    pub fn validate(&mut self) {
        // Opacity: 0.0–1.0.
        if self.window.opacity < 0.0 || self.window.opacity > 1.0 {
            tracing::warn!(
                "window.opacity {} out of range, clamping to [0.0, 1.0]",
                self.window.opacity
            );
            self.window.opacity = self.window.opacity.clamp(0.0, 1.0);
        }

        // Font size: 1.0–200.0.
        if self.font.size < 1.0 || self.font.size > 200.0 {
            tracing::warn!(
                "font.size {} out of range, clamping to [1.0, 200.0]",
                self.font.size
            );
            self.font.size = self.font.size.clamp(1.0, 200.0);
        }

        // Window dimensions: at least 2x1.
        if self.window.width < 2 {
            tracing::warn!("window.width {} too small, setting to 2", self.window.width);
            self.window.width = 2;
        }
        if self.window.height < 1 {
            tracing::warn!(
                "window.height {} too small, setting to 1",
                self.window.height
            );
            self.window.height = 1;
        }

        // Scrollback limit: cap at 10 million lines.
        if self.scrollback_limit > 10_000_000 {
            tracing::warn!(
                "scrollback_limit {} too large, capping at 10,000,000",
                self.scrollback_limit
            );
            self.scrollback_limit = 10_000_000;
        }

        // max_fps: 1–1000 (or 0 for unlimited).
        if self.max_fps > 1000 {
            tracing::warn!("max_fps {} too large, capping at 1000", self.max_fps);
            self.max_fps = 1000;
        }

        // Minimum contrast: 1.0–21.0 (WCAG range).
        if let Some(mc) = self.colors.minimum_contrast {
            if mc < 1.0 || mc > 21.0 {
                tracing::warn!(
                    "minimum_contrast {} out of range, clamping to [1.0, 21.0]",
                    mc
                );
                self.colors.minimum_contrast = Some(mc.clamp(1.0, 21.0));
            }
        }

        // Scroll multiplier: 0.1–100.0.
        if self.mouse.scroll_multiplier < 0.1 || self.mouse.scroll_multiplier > 100.0 {
            tracing::warn!(
                "mouse.scroll_multiplier {} out of range, clamping to [0.1, 100.0]",
                self.mouse.scroll_multiplier
            );
            self.mouse.scroll_multiplier = self.mouse.scroll_multiplier.clamp(0.1, 100.0);
        }

        // Padding: 0–200.
        if self.window.padding > 200 {
            tracing::warn!(
                "window.padding {} too large, capping at 200",
                self.window.padding
            );
            self.window.padding = 200;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = Config::default();
        assert_eq!(config.font.family, "Monospace");
        assert_eq!(config.font.size, 13.0);
        assert_eq!(config.scrollback_limit, 10_000);
        assert_eq!(config.window.width, 80);
        assert_eq!(config.window.height, 24);
        assert!(config.confirm_close);
    }

    #[test]
    fn test_serde_roundtrip() {
        let config = Config::default();
        let json = serde_json::to_string(&config).unwrap();
        let parsed: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.font.family, config.font.family);
        assert_eq!(parsed.scrollback_limit, config.scrollback_limit);
    }
}
