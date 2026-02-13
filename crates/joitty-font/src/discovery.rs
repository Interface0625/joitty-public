use fontconfig::Fontconfig;

use crate::config::FontConfig;
use crate::error::FontError;

/// A resolved font file path with metadata.
#[derive(Debug, Clone)]
pub struct ResolvedFont {
    /// The font family name as reported by fontconfig.
    pub family: String,
    /// Path to the font file on disk.
    pub path: String,
    /// Face index within the font file (for TTC/OTC collections).
    pub face_index: u32,
    /// The style variant (Regular, Bold, Italic, Bold Italic).
    pub style: FontStyle,
}

/// Font style variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontStyle {
    Regular,
    Bold,
    Italic,
    BoldItalic,
}

/// Font discovery using fontconfig.
pub struct FontDiscovery {
    fc: Fontconfig,
}

impl FontDiscovery {
    /// Create a new font discovery instance.
    pub fn new() -> Result<Self, FontError> {
        let fc = Fontconfig::new().ok_or(FontError::FontconfigInit)?;
        Ok(Self { fc })
    }

    /// Resolve all four style variants for the given font configuration.
    pub fn resolve_fonts(&self, config: &FontConfig) -> Result<FontSet, FontError> {
        let regular = self.resolve_one(config.family_for_style(false, false), None)?;
        let bold = self.resolve_one(config.family_for_style(true, false), Some("Bold"));
        let italic = self.resolve_one(config.family_for_style(false, true), Some("Italic"));
        let bold_italic =
            self.resolve_one(config.family_for_style(true, true), Some("Bold Italic"));

        Ok(FontSet {
            regular,
            bold: bold.ok(),
            italic: italic.ok(),
            bold_italic: bold_italic.ok(),
        })
    }

    /// Resolve a single font by family and optional style.
    fn resolve_one(&self, family: &str, style: Option<&str>) -> Result<ResolvedFont, FontError> {
        let font = self
            .fc
            .find(family, style)
            .ok_or_else(|| FontError::NotFound {
                family: family.to_string(),
            })?;

        let path = font
            .path
            .to_str()
            .ok_or_else(|| FontError::FileNotReadable {
                path: format!("{:?}", font.path),
            })?
            .to_string();

        let resolved_family = font.name.clone();
        let face_index = font.index.unwrap_or(0) as u32;

        let resolved_style = match style {
            Some(s) if s.contains("Bold") && s.contains("Italic") => FontStyle::BoldItalic,
            Some(s) if s.contains("Bold") => FontStyle::Bold,
            Some(s) if s.contains("Italic") => FontStyle::Italic,
            _ => FontStyle::Regular,
        };

        tracing::info!(
            family = resolved_family,
            path,
            face_index,
            ?resolved_style,
            "resolved font"
        );

        Ok(ResolvedFont {
            family: resolved_family,
            path,
            face_index,
            style: resolved_style,
        })
    }

    /// Find the system's default monospace font family name.
    pub fn default_monospace_family(&self) -> Result<String, FontError> {
        let font = self
            .fc
            .find("monospace", None)
            .ok_or(FontError::NoMonospace)?;
        Ok(font.name.clone())
    }

    /// Find a font file that contains the given character using `fc-match`.
    ///
    /// Returns `(path, face_index)` if found. Uses the `:charset=XXXX`
    /// fontconfig pattern to query for character coverage, which the
    /// `fontconfig` crate's Rust API doesn't expose directly.
    pub fn find_font_for_char(c: char) -> Option<(String, u32)> {
        let cp = c as u32;
        let output = std::process::Command::new("fc-match")
            .args(["-f", "%{file}\n%{index}\n", &format!(":charset={cp:x}")])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut lines = stdout.lines();
        let path = lines.next()?.to_string();
        let index: u32 = lines.next()?.parse().unwrap_or(0);
        if path.is_empty() {
            return None;
        }
        Some((path, index))
    }
}

/// A complete set of font style variants for terminal rendering.
#[derive(Debug, Clone)]
pub struct FontSet {
    /// Regular (default) font.
    pub regular: ResolvedFont,
    /// Bold variant (falls back to regular if unavailable).
    pub bold: Option<ResolvedFont>,
    /// Italic variant (falls back to regular if unavailable).
    pub italic: Option<ResolvedFont>,
    /// Bold italic variant (falls back to bold or regular if unavailable).
    pub bold_italic: Option<ResolvedFont>,
}

impl FontSet {
    /// Get the font for the given style, with fallback.
    pub fn font_for_style(&self, bold: bool, italic: bool) -> &ResolvedFont {
        match (bold, italic) {
            (true, true) => self
                .bold_italic
                .as_ref()
                .or(self.bold.as_ref())
                .unwrap_or(&self.regular),
            (true, false) => self.bold.as_ref().unwrap_or(&self.regular),
            (false, true) => self.italic.as_ref().unwrap_or(&self.regular),
            (false, false) => &self.regular,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_font_discovery() {
        let discovery = FontDiscovery::new().expect("fontconfig should initialize");
        let mono = discovery
            .default_monospace_family()
            .expect("should find a monospace font");
        assert!(
            !mono.is_empty(),
            "monospace family name should not be empty"
        );
        tracing::info!(family = mono, "default monospace font");
    }

    #[test]
    fn test_resolve_default_config() {
        let discovery = FontDiscovery::new().expect("fontconfig should initialize");
        let config = FontConfig::default();
        let fonts = discovery
            .resolve_fonts(&config)
            .expect("should resolve default fonts");
        assert!(!fonts.regular.path.is_empty());
        assert!(!fonts.regular.family.is_empty());
    }

    #[test]
    fn test_font_set_fallback() {
        let regular = ResolvedFont {
            family: "Test".to_string(),
            path: "/test/regular.ttf".to_string(),
            face_index: 0,
            style: FontStyle::Regular,
        };

        let set = FontSet {
            regular: regular.clone(),
            bold: None,
            italic: None,
            bold_italic: None,
        };

        // All styles should fall back to regular.
        assert_eq!(set.font_for_style(true, false).style, FontStyle::Regular);
        assert_eq!(set.font_for_style(false, true).style, FontStyle::Regular);
        assert_eq!(set.font_for_style(true, true).style, FontStyle::Regular);
    }
}
