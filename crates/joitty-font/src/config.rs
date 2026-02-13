use serde::{Deserialize, Serialize};

/// A mapping from a Unicode codepoint range to a specific font family.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodepointMapEntry {
    /// Inclusive codepoint range `[start, end]`.
    pub range: (u32, u32),
    /// Font family to use for codepoints in this range.
    pub family: String,
}

/// Font configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FontConfig {
    /// Primary font family name (e.g., "JetBrains Mono").
    pub family: String,
    /// Font size in points.
    pub size: f64,
    /// Bold font family override (defaults to primary family).
    pub bold_family: Option<String>,
    /// Italic font family override (defaults to primary family).
    pub italic_family: Option<String>,
    /// Bold italic font family override (defaults to primary family).
    pub bold_italic_family: Option<String>,
    /// OpenType font features to enable/disable (e.g., ["-calt", "+ss01"]).
    pub features: Vec<String>,
    /// Font variation settings (e.g., ["wght=500", "wdth=90"]).
    /// Applied to variable fonts. Non-variable fonts ignore these.
    pub variations: Vec<String>,
    /// Whether to thicken font strokes (useful on low-DPI displays).
    pub thicken: bool,
    /// Map specific codepoint ranges to different font families.
    pub codepoint_map: Vec<CodepointMapEntry>,
}

impl Default for FontConfig {
    fn default() -> Self {
        Self {
            family: "Monospace".to_string(),
            size: 13.0,
            bold_family: None,
            italic_family: None,
            bold_italic_family: None,
            features: Vec::new(),
            variations: Vec::new(),
            thicken: false,
            codepoint_map: Vec::new(),
        }
    }
}

impl FontConfig {
    /// Find the font family override for a given codepoint, if any.
    pub fn family_for_codepoint(&self, c: char) -> Option<&str> {
        let cp = c as u32;
        self.codepoint_map
            .iter()
            .find(|entry| cp >= entry.range.0 && cp <= entry.range.1)
            .map(|entry| entry.family.as_str())
    }

    /// Get the family name for a given style variant.
    pub fn family_for_style(&self, bold: bool, italic: bool) -> &str {
        match (bold, italic) {
            (true, true) => self.bold_italic_family.as_deref().unwrap_or(&self.family),
            (true, false) => self.bold_family.as_deref().unwrap_or(&self.family),
            (false, true) => self.italic_family.as_deref().unwrap_or(&self.family),
            (false, false) => &self.family,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = FontConfig::default();
        assert_eq!(config.family, "Monospace");
        assert_eq!(config.size, 13.0);
    }

    #[test]
    fn test_family_for_style() {
        let config = FontConfig {
            family: "JetBrains Mono".to_string(),
            bold_family: Some("JetBrains Mono Bold".to_string()),
            ..Default::default()
        };

        assert_eq!(config.family_for_style(false, false), "JetBrains Mono");
        assert_eq!(config.family_for_style(true, false), "JetBrains Mono Bold");
        // Falls back to primary for italic since no override set.
        assert_eq!(config.family_for_style(false, true), "JetBrains Mono");
    }

    #[test]
    fn test_codepoint_map_lookup() {
        let config = FontConfig {
            codepoint_map: vec![CodepointMapEntry {
                range: (0xE000, 0xE00A),
                family: "Symbols Nerd Font".to_string(),
            }],
            ..Default::default()
        };
        assert_eq!(
            config.family_for_codepoint('\u{E005}'),
            Some("Symbols Nerd Font")
        );
        assert_eq!(
            config.family_for_codepoint('\u{E000}'),
            Some("Symbols Nerd Font")
        );
        assert_eq!(
            config.family_for_codepoint('\u{E00A}'),
            Some("Symbols Nerd Font")
        );
        assert_eq!(config.family_for_codepoint('\u{E00B}'), None);
        assert_eq!(config.family_for_codepoint('A'), None);
    }

    #[test]
    fn test_empty_codepoint_map() {
        let config = FontConfig::default();
        assert_eq!(config.family_for_codepoint('\u{E000}'), None);
    }
}
