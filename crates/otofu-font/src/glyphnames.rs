//! The SMuFL glyph name registry (`glyphnames.json`).
//!
//! Font metadata files identify glyphs by canonical name only, so a separate
//! registry is needed to map a name onto the codepoint the font's `cmap` uses.

use std::collections::HashMap;

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
struct GlyphNameEntry {
    /// Formatted as `U+XXXX`.
    codepoint: String,
}

/// Maps canonical SMuFL glyph names onto their codepoints.
#[derive(Debug, Clone, Default)]
pub struct GlyphNames {
    codepoints: HashMap<String, char>,
}

impl GlyphNames {
    /// Parses a `glyphnames.json` document.
    ///
    /// Entries whose codepoint is malformed are skipped rather than failing the
    /// whole load, so a partially broken registry still yields a usable map.
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        let raw: HashMap<String, GlyphNameEntry> = serde_json::from_str(json)?;
        let codepoints = raw
            .into_iter()
            .filter_map(|(name, entry)| Some((name, parse_codepoint(&entry.codepoint)?)))
            .collect();
        Ok(Self { codepoints })
    }

    pub fn codepoint(&self, name: &str) -> Option<char> {
        self.codepoints.get(name).copied()
    }

    pub fn len(&self) -> usize {
        self.codepoints.len()
    }

    pub fn is_empty(&self) -> bool {
        self.codepoints.is_empty()
    }
}

fn parse_codepoint(text: &str) -> Option<char> {
    let hex = text.strip_prefix("U+")?;
    char::from_u32(u32::from_str_radix(hex, 16).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codepoints_and_skips_malformed_entries() {
        let names =
            GlyphNames::parse(r#"{"gClef":{"codepoint":"U+E050"},"broken":{"codepoint":"E050"}}"#)
                .unwrap();
        assert_eq!(names.codepoint("gClef"), Some('\u{E050}'));
        assert_eq!(names.codepoint("broken"), None);
    }
}
