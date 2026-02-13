/// Sorted array of (start, end) inclusive ranges for Nerd Font PUA codepoints.
const NERD_FONT_RANGES: &[(u32, u32)] = &[
    (0xE000, 0xE00A),   // Seti-UI + custom
    (0xE0A0, 0xE0A3),   // Powerline
    (0xE0B0, 0xE0C8),   // Powerline Extra
    (0xE0CA, 0xE0CA),   // Powerline Extra (single)
    (0xE0CC, 0xE0D7),   // Powerline Extra cont.
    (0xE200, 0xE2A9),   // Devicons
    (0xE300, 0xE3E3),   // Weather Icons
    (0xE5FA, 0xE6B7),   // Seti-UI
    (0xE700, 0xE8EF),   // Material Design
    (0xEA60, 0xEC1E),   // Codicons
    (0xED00, 0xF2FF),   // Font Awesome + extras
    (0xEE00, 0xEE0B),   // Font Logos
    (0xF300, 0xF381),   // Octicons
    (0xF400, 0xF533),   // Pomicons + more
    (0xF0001, 0xF1AF0), // Material Design Icons extended
];

/// Returns true if `c` falls within a known Nerd Font PUA range.
pub fn is_nerd_font_symbol(c: char) -> bool {
    let cp = c as u32;
    match NERD_FONT_RANGES.binary_search_by(|&(start, _)| start.cmp(&cp)) {
        Ok(_) => true,
        Err(0) => false,
        Err(i) => {
            let (_, end) = NERD_FONT_RANGES[i - 1];
            cp <= end
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_powerline_arrows() {
        assert!(is_nerd_font_symbol('\u{E0B0}'));
        assert!(is_nerd_font_symbol('\u{E0B2}'));
    }

    #[test]
    fn test_material_design() {
        assert!(is_nerd_font_symbol('\u{E700}'));
        assert!(is_nerd_font_symbol('\u{E8EF}'));
    }

    #[test]
    fn test_extended_range() {
        assert!(is_nerd_font_symbol('\u{F0001}'));
        assert!(is_nerd_font_symbol('\u{F1AF0}'));
    }

    #[test]
    fn test_non_nerd_font() {
        assert!(!is_nerd_font_symbol('A'));
        assert!(!is_nerd_font_symbol(' '));
        assert!(!is_nerd_font_symbol('\u{D7FF}'));
        assert!(!is_nerd_font_symbol('\u{E00B}'));
    }

    #[test]
    fn test_range_boundaries() {
        assert!(is_nerd_font_symbol('\u{E000}'));
        assert!(is_nerd_font_symbol('\u{E00A}'));
        assert!(!is_nerd_font_symbol('\u{E00B}'));

        assert!(is_nerd_font_symbol('\u{E0CA}'));
        assert!(!is_nerd_font_symbol('\u{E0CB}'));

        assert!(is_nerd_font_symbol('\u{F533}'));
        assert!(!is_nerd_font_symbol('\u{F534}'));
    }
}
