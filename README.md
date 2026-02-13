# Joitty

A GPU-accelerated terminal emulator for Linux, written in Rust.

## Features

- **GPU rendering** via wgpu (Vulkan/OpenGL)
- **Font ligatures** and variable font support (rustybuzz + swash)
- **Kitty graphics protocol** (images, animations, unicode placeholders)
- **Kitty keyboard protocol**
- **Post-processing shaders** (CRT, bloom, scanlines, and more)
- **Lua configuration** with live reload
- **Shell integration** (bash, zsh, fish)
- **Vi-mode** navigation and search
- **Command palette**
- **Box drawing / block elements** with pixel-snapped rendering
- **Underline styles** (solid, dashed, dotted, curly)
- **Mouse support** (selection, links, scrolling)
- **Link detection** with tooltip preview
- **Configurable FPS limiting** and damage tracking

## Building

Requires Rust 1.80+ and the following system libraries:

- GTK4
- Pango / PangoCairo
- fontconfig
- freetype2

```sh
# Debug build
cargo build

# Release build (optimized)
cargo build --release

# Run
cargo run --release
```

## Configuration

Joitty is configured via Lua at `~/.config/joitty/config.lua`:

```lua
return {
    font = {
        family = "JetBrains Mono",
        size = 14,
    },
    window = {
        opacity = 0.95,
        padding = 4,
    },
    scrollback_limit = 10000,
    theme = "Catppuccin Mocha",
}
```

See the [type definitions](joitty-types.lua) for all available options.

## CLI

```
joitty [OPTIONS] [-e COMMAND...]

OPTIONS:
    --shell <SHELL>                Shell to run
    -d, --working-directory <DIR>  Starting directory
    -T, --title <TITLE>            Window title
    --font-family <FAMILY>         Font family
    --font-size <SIZE>             Font size in points
    --scrollback <LINES>           Scrollback buffer size
    --columns <COLS>               Initial column count
    --rows <ROWS>                  Initial row count
    -e, --execute <COMMAND...>     Execute command instead of shell
    -V, --version                  Print version
    -h, --help                     Print help
```

## Architecture

Joitty is organized as a Rust workspace with focused crates:

| Crate | Purpose |
|-------|---------|
| `joitty` | GTK4 UI, window management, event handling |
| `joitty-terminal` | Terminal state machine, grid, cursor, modes |
| `joitty-renderer` | GPU rendering, glyph atlas, shaders |
| `joitty-font` | Font discovery, shaping, rasterization |
| `joitty-config` | Lua configuration loading |
| `joitty-pty` | PTY creation, child process management |
| `joitty-vt` | VT escape sequence parser |

## License

MIT
