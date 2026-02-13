/// A terminal color theme providing default and ANSI color values.
#[derive(Debug, Clone)]
pub struct Theme {
    pub name: &'static str,
    /// Default foreground color.
    pub foreground: (u8, u8, u8),
    /// Default background color.
    pub background: (u8, u8, u8),
    /// Cursor color (if None, uses foreground).
    pub cursor: Option<(u8, u8, u8)>,
    /// Selection background color (if None, uses a semi-transparent overlay).
    pub selection_bg: Option<(u8, u8, u8)>,
    /// The 16 ANSI colors: [black, red, green, yellow, blue, magenta, cyan, white,
    ///   bright_black, bright_red, bright_green, bright_yellow, bright_blue,
    ///   bright_magenta, bright_cyan, bright_white].
    pub ansi: [(u8, u8, u8); 16],
}

impl Theme {
    /// Look up a built-in theme by name. Returns None if not found.
    pub fn by_name(name: &str) -> Option<&'static Theme> {
        BUILTIN_THEMES.iter().find(|t| t.name == name)
    }

    /// List all built-in theme names.
    pub fn builtin_names() -> &'static [&'static str] {
        &[
            "catppuccin-mocha",
            "catppuccin-latte",
            "dracula",
            "gruvbox-dark",
            "solarized-dark",
            "solarized-light",
            "nord",
            "tokyo-night",
            "nvim-dark",
        ]
    }

    /// Resolve a named ANSI color index (0-15) to RGB using this theme.
    pub fn ansi_color(&self, idx: u8) -> (u8, u8, u8) {
        if (idx as usize) < self.ansi.len() {
            self.ansi[idx as usize]
        } else {
            (255, 255, 255)
        }
    }
}

static BUILTIN_THEMES: &[Theme] = &[
    // Catppuccin Mocha
    Theme {
        name: "catppuccin-mocha",
        foreground: (205, 214, 244),       // #cdd6f4
        background: (30, 30, 46),          // #1e1e2e
        cursor: Some((245, 224, 220)),     // #f5e0dc rosewater
        selection_bg: Some((88, 91, 112)), // #585b70 surface2
        ansi: [
            (69, 71, 90),    // #45475a surface1
            (243, 139, 168), // #f38ba8 red
            (166, 227, 161), // #a6e3a1 green
            (249, 226, 175), // #f9e2af yellow
            (137, 180, 250), // #89b4fa blue
            (245, 194, 231), // #f5c2e7 pink
            (148, 226, 213), // #94e2d5 teal
            (186, 194, 222), // #bac2de subtext1
            (88, 91, 112),   // #585b70 surface2
            (243, 139, 168), // #f38ba8 red
            (166, 227, 161), // #a6e3a1 green
            (249, 226, 175), // #f9e2af yellow
            (137, 180, 250), // #89b4fa blue
            (245, 194, 231), // #f5c2e7 pink
            (148, 226, 213), // #94e2d5 teal
            (205, 214, 244), // #cdd6f4 text
        ],
    },
    // Catppuccin Latte (light)
    Theme {
        name: "catppuccin-latte",
        foreground: (76, 79, 105),           // #4c4f69 text
        background: (239, 241, 245),         // #eff1f5 base
        cursor: Some((220, 138, 120)),       // #dc8a78 rosewater
        selection_bg: Some((172, 176, 190)), // #acb0be surface2
        ansi: [
            (188, 192, 204), // #bcc0cc surface1
            (210, 15, 57),   // #d20f39 red
            (64, 160, 43),   // #40a02b green
            (223, 142, 29),  // #df8e1d yellow
            (30, 102, 245),  // #1e66f5 blue
            (234, 118, 203), // #ea76cb pink
            (23, 146, 153),  // #179299 teal
            (108, 111, 133), // #6c6f85 subtext1
            (172, 176, 190), // #acb0be surface2
            (210, 15, 57),   // #d20f39 red
            (64, 160, 43),   // #40a02b green
            (223, 142, 29),  // #df8e1d yellow
            (30, 102, 245),  // #1e66f5 blue
            (234, 118, 203), // #ea76cb pink
            (23, 146, 153),  // #179299 teal
            (76, 79, 105),   // #4c4f69 text
        ],
    },
    // Dracula
    Theme {
        name: "dracula",
        foreground: (248, 248, 242), // #f8f8f2
        background: (40, 42, 54),    // #282a36
        cursor: Some((248, 248, 242)),
        selection_bg: Some((68, 71, 90)), // #44475a
        ansi: [
            (33, 34, 44),    // #21222c
            (255, 85, 85),   // #ff5555
            (80, 250, 123),  // #50fa7b
            (241, 250, 140), // #f1fa8c
            (189, 147, 249), // #bd93f9
            (255, 121, 198), // #ff79c6
            (139, 233, 253), // #8be9fd
            (248, 248, 242), // #f8f8f2
            (98, 114, 164),  // #6272a4
            (255, 110, 110), // #ff6e6e
            (105, 255, 148), // #69ff94
            (255, 255, 165), // #ffffa5
            (210, 168, 255), // #d2a8ff
            (255, 146, 213), // #ff92d5
            (164, 255, 255), // #a4ffff
            (255, 255, 255), // #ffffff
        ],
    },
    // Gruvbox Dark
    Theme {
        name: "gruvbox-dark",
        foreground: (235, 219, 178), // #ebdbb2
        background: (40, 40, 40),    // #282828
        cursor: Some((235, 219, 178)),
        selection_bg: Some((80, 73, 69)), // #504945
        ansi: [
            (40, 40, 40),    // #282828
            (204, 36, 29),   // #cc241d
            (152, 151, 26),  // #98971a
            (215, 153, 33),  // #d79921
            (69, 133, 136),  // #458588
            (177, 98, 134),  // #b16286
            (104, 157, 106), // #689d6a
            (168, 153, 132), // #a89984
            (146, 131, 116), // #928374
            (251, 73, 52),   // #fb4934
            (184, 187, 38),  // #b8bb26
            (250, 189, 47),  // #fabd2f
            (131, 165, 152), // #83a598
            (211, 134, 155), // #d3869b
            (142, 192, 124), // #8ec07c
            (235, 219, 178), // #ebdbb2
        ],
    },
    // Solarized Dark
    Theme {
        name: "solarized-dark",
        foreground: (131, 148, 150), // #839496 base0
        background: (0, 43, 54),     // #002b36 base03
        cursor: Some((131, 148, 150)),
        selection_bg: Some((7, 54, 66)), // #073642 base02
        ansi: [
            (7, 54, 66),     // #073642 base02
            (220, 50, 47),   // #dc322f red
            (133, 153, 0),   // #859900 green
            (181, 137, 0),   // #b58900 yellow
            (38, 139, 210),  // #268bd2 blue
            (211, 54, 130),  // #d33682 magenta
            (42, 161, 152),  // #2aa198 cyan
            (238, 232, 213), // #eee8d5 base2
            (0, 43, 54),     // #002b36 base03
            (203, 75, 22),   // #cb4b16 orange
            (88, 110, 117),  // #586e75 base01
            (101, 123, 131), // #657b83 base00
            (131, 148, 150), // #839496 base0
            (108, 113, 196), // #6c71c4 violet
            (147, 161, 161), // #93a1a1 base1
            (253, 246, 227), // #fdf6e3 base3
        ],
    },
    // Solarized Light
    Theme {
        name: "solarized-light",
        foreground: (101, 123, 131), // #657b83 base00
        background: (253, 246, 227), // #fdf6e3 base3
        cursor: Some((101, 123, 131)),
        selection_bg: Some((238, 232, 213)), // #eee8d5 base2
        ansi: [
            (238, 232, 213), // #eee8d5 base2
            (220, 50, 47),   // #dc322f red
            (133, 153, 0),   // #859900 green
            (181, 137, 0),   // #b58900 yellow
            (38, 139, 210),  // #268bd2 blue
            (211, 54, 130),  // #d33682 magenta
            (42, 161, 152),  // #2aa198 cyan
            (7, 54, 66),     // #073642 base02
            (253, 246, 227), // #fdf6e3 base3
            (203, 75, 22),   // #cb4b16 orange
            (88, 110, 117),  // #586e75 base01
            (101, 123, 131), // #657b83 base00
            (131, 148, 150), // #839496 base0
            (108, 113, 196), // #6c71c4 violet
            (147, 161, 161), // #93a1a1 base1
            (0, 43, 54),     // #002b36 base03
        ],
    },
    // Nord
    Theme {
        name: "nord",
        foreground: (216, 222, 233), // #d8dee9 nord4
        background: (46, 52, 64),    // #2e3440 nord0
        cursor: Some((216, 222, 233)),
        selection_bg: Some((67, 76, 94)), // #434c5e nord2
        ansi: [
            (59, 66, 82),    // #3b4252 nord1
            (191, 97, 106),  // #bf616a nord11
            (163, 190, 140), // #a3be8c nord14
            (235, 203, 139), // #ebcb8b nord13
            (129, 161, 193), // #81a1c1 nord9
            (180, 142, 173), // #b48ead nord15
            (136, 192, 208), // #88c0d0 nord8
            (229, 233, 240), // #e5e9f0 nord5
            (76, 86, 106),   // #4c566a nord3
            (191, 97, 106),  // #bf616a nord11
            (163, 190, 140), // #a3be8c nord14
            (235, 203, 139), // #ebcb8b nord13
            (129, 161, 193), // #81a1c1 nord9
            (180, 142, 173), // #b48ead nord15
            (143, 188, 187), // #8fbcbb nord7
            (236, 239, 244), // #eceff4 nord6
        ],
    },
    // Tokyo Night
    Theme {
        name: "tokyo-night",
        foreground: (169, 177, 214),      // #a9b1d6
        background: (26, 27, 38),         // #1a1b26
        cursor: Some((192, 202, 245)),    // #c0caf5
        selection_bg: Some((51, 59, 91)), // #333b5b
        ansi: [
            (65, 72, 104),   // #414868
            (247, 118, 142), // #f7768e
            (158, 206, 106), // #9ece6a
            (224, 175, 104), // #e0af68
            (122, 162, 247), // #7aa2f7
            (187, 154, 247), // #bb9af7
            (125, 207, 255), // #7dcfff
            (169, 177, 214), // #a9b1d6
            (84, 93, 134),   // #545c86
            (255, 117, 127), // #ff757f
            (195, 232, 141), // #c3e88d
            (255, 199, 119), // #ffc777
            (130, 170, 255), // #82aaff
            (192, 153, 255), // #c099ff
            (134, 225, 252), // #86e1fc
            (192, 202, 245), // #c0caf5
        ],
    },
    // Nvim Dark (Neovim default dark colorscheme)
    Theme {
        name: "nvim-dark",
        foreground: (224, 226, 234),      // #e0e2ea
        background: (20, 22, 27),         // #14161b
        cursor: Some((155, 158, 164)),    // #9b9ea4
        selection_bg: Some((79, 82, 88)), // #4f5258
        ansi: [
            (7, 8, 13),      // #07080d
            (255, 192, 185), // #ffc0b9
            (179, 246, 192), // #b3f6c0
            (252, 224, 148), // #fce094
            (166, 219, 255), // #a6dbff
            (255, 202, 255), // #ffcaff
            (140, 248, 247), // #8cf8f7
            (238, 241, 248), // #eef1f8
            (79, 82, 88),    // #4f5258
            (255, 192, 185), // #ffc0b9
            (179, 246, 192), // #b3f6c0
            (252, 224, 148), // #fce094
            (166, 219, 255), // #a6dbff
            (255, 202, 255), // #ffcaff
            (140, 248, 247), // #8cf8f7
            (238, 241, 248), // #eef1f8
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lookup_by_name() {
        let theme = Theme::by_name("catppuccin-mocha");
        assert!(theme.is_some());
        assert_eq!(theme.unwrap().foreground, (205, 214, 244));
    }

    #[test]
    fn test_lookup_unknown() {
        assert!(Theme::by_name("nonexistent").is_none());
    }

    #[test]
    fn test_all_builtin_names_resolve() {
        for name in Theme::builtin_names() {
            assert!(Theme::by_name(name).is_some(), "theme '{}' not found", name);
        }
    }

    #[test]
    fn test_ansi_color() {
        let theme = Theme::by_name("dracula").unwrap();
        assert_eq!(theme.ansi_color(1), (255, 85, 85)); // dracula red
        assert_eq!(theme.ansi_color(4), (189, 147, 249)); // dracula purple/blue
    }
}
