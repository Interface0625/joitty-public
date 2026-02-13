# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- CHANGELOG.md for tracking version history
- Repository field in workspace Cargo.toml
- ANSI public modes (SM/RM) support (IRM insert mode)
- Unicode bidi override and invisible character detection in paste validation
- APC buffer size limit (50 MB) to prevent memory exhaustion

### Changed
- Default image storage limit set to 320 MB (was unlimited)

### Fixed
- Path traversal vulnerability in Kitty graphics file transmission
- Path traversal vulnerability in Kitty graphics shared memory transmission
- Symlink TOCTOU race condition in shared memory file handling
- Child process uses `sigaction()` instead of `signal()` for async-signal-safety
- Child process checks `dup2()` return values
- CString construction errors handled gracefully instead of panicking

### Security
- Kitty graphics file paths are validated: must be absolute, no `..` components
- Shared memory names are validated: no path separators or traversal
- Shared memory files opened with `O_NOFOLLOW` to prevent symlink attacks
- Shared memory cleanup checks `symlink_metadata()` before removal
- Paste confirmation now triggers on Unicode bidi overrides, zero-width characters

## [0.1.0] - 2025-02-12

### Added
- GPU-accelerated terminal emulator for Linux using wgpu (Vulkan/OpenGL)
- Cairo/Pango fallback renderer
- Full VT escape sequence support (CSI, OSC, APC, ESC)
- Kitty graphics protocol with animation support
- Kitty keyboard protocol with stack-based flag management
- Font ligature support via rustybuzz (HarfBuzz-compatible shaping)
- Procedural box-drawing and block element rendering (U+2500-U+259F)
- 24-bit true color, 256-color palette, and named ANSI colors
- 9 built-in color themes (Catppuccin, Dracula, Gruvbox, Solarized, Nord, Tokyo Night, etc.)
- Lua-based configuration with live reload
- Shell integration (bash, zsh, fish, elvish)
- Vi mode for scrollback navigation
- Command palette
- Configurable keybindings
- Mouse support (all modern modes: X10, normal, button tracking, any-event, SGR, SGR-Pixels)
- Text selection (click-drag, double-click word, triple-click line)
- URL detection and highlighting
- Bracketed paste mode with suspicious content confirmation
- Search with plain text and regex support
- Window opacity and post-processing shaders
- Prompt-to-prompt navigation (OSC 133)
- Cursor styles (block, bar, underline) with configurable blinking
- Distinct underline styles (single, double, curly, dotted, dashed)
- HiDPI support
- Configurable scrollback (line count and byte limit)
- Image storage with LRU eviction
