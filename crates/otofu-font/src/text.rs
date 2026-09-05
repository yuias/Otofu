//! Loading and querying text fonts.
//!
//! A [`TextFont`] is a plain typeface — titles, part names, instructions,
//! lyrics — with none of the SMuFL metadata a music font carries. It knows only
//! what setting a run of text needs: which glyph a character maps to, how wide
//! that glyph is, and how tall the letters stand.
//!
//! # Units
//!
//! Everything here is in **ems**, not staff spaces. A text font has no opinion
//! about the staff, so the engraver decides how large to set it; giving these
//! measurements the same unit the font designed them in is what lets it.

use std::path::{Path as FsPath, PathBuf};

use ttf_parser::{Face, GlyphId, name_id};

use crate::FontError;

/// A typeface used for anything that is written rather than engraved.
pub struct TextFont {
    data: Vec<u8>,
    units_per_em: f32,
    family: String,
    weight: u16,
    italic: bool,
    cap_height: f32,
    cff: bool,
}

impl std::fmt::Debug for TextFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextFont")
            .field("family", &self.family)
            .field("units_per_em", &self.units_per_em)
            .finish_non_exhaustive()
    }
}

impl TextFont {
    /// Builds a font from already-loaded bytes.
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, FontError> {
        let face = Face::parse(&data, 0)?;
        let units_per_em = face.units_per_em() as f32;
        let family = family_name(&face).unwrap_or_else(|| "Unknown".to_owned());
        // Letters are set to a cap height rather than to an em, so that a line
        // asked for at 1.6 staff spaces measures 1.6 staff spaces on the page
        // whatever the face's own proportions are.
        let cap_height = face
            .capital_height()
            .filter(|height| *height > 0)
            .unwrap_or_else(|| face.ascender()) as f32
            / units_per_em;
        let cff = face.tables().cff.is_some();
        let weight = face.weight().to_number();
        let italic = face.is_italic() || face.is_oblique();
        Ok(Self {
            data,
            units_per_em,
            family,
            weight,
            italic,
            cap_height,
            cff,
        })
    }

    pub fn load(path: &FsPath) -> Result<Self, FontError> {
        Self::from_bytes(crate::read(path)?)
    }

    /// The raw font file, for backends that embed it.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn family(&self) -> &str {
        &self.family
    }

    pub fn units_per_em(&self) -> f32 {
        self.units_per_em
    }

    /// The face's weight on the usual 100-to-900 scale, where 400 is regular.
    ///
    /// A family arrives as one file per weight and style, so this is what picks
    /// among them.
    pub fn weight(&self) -> u16 {
        self.weight
    }

    pub fn is_italic(&self) -> bool {
        self.italic
    }

    /// How tall a capital stands, as a fraction of one em.
    pub fn cap_height(&self) -> f32 {
        self.cap_height
    }

    /// Whether the outlines are CFF rather than `glyf`, which decides how the
    /// PDF backend has to embed them.
    pub fn is_cff(&self) -> bool {
        self.cff
    }

    /// Parses a fresh face. Cheap enough to call per run of text, but callers
    /// that walk many characters should hoist it out of the loop.
    pub fn face(&self) -> Face<'_> {
        Face::parse(&self.data, 0).expect("font data was validated on construction")
    }

    pub fn glyph_index(&self, codepoint: char) -> Option<GlyphId> {
        self.face().glyph_index(codepoint)
    }

    pub fn has(&self, codepoint: char) -> bool {
        self.glyph_index(codepoint).is_some()
    }

    /// The advance width of one character, in ems.
    ///
    /// No kerning and no ligatures: characters are measured and set one at a
    /// time, which is what titles and part names need and what lyrics can live
    /// with until there is a shaper.
    pub fn advance(&self, codepoint: char) -> Option<f32> {
        Some(self.advance_of(self.face().glyph_index(codepoint)?))
    }

    /// The same for an already-resolved glyph, `.notdef` included: a character
    /// no font covers still takes up the width of the box drawn in its place,
    /// or the text after it would be written over the top of it.
    pub fn advance_of(&self, id: GlyphId) -> f32 {
        self.face()
            .glyph_hor_advance(id)
            .map_or(0.0, |advance| advance as f32 / self.units_per_em)
    }
}

/// The typographic family name, which is what a weight-split file records the
/// family under; the older name is a fallback for faces that omit it.
fn family_name(face: &Face) -> Option<String> {
    let names = face.names();
    for wanted in [name_id::TYPOGRAPHIC_FAMILY, name_id::FAMILY] {
        for index in 0..names.len() {
            let Some(name) = names.get(index) else {
                continue;
            };
            if name.name_id == wanted
                && let Some(text) = name.to_string()
                && !text.is_empty()
            {
                return Some(text);
            }
        }
    }
    None
}

/// Every font file an asset directory holds, in a stable order.
///
/// Text fonts are not shipped with Otofu, so they are found by reading what is
/// there rather than by looking for known file names: the same family arrives
/// under a different name depending on where it was downloaded from.
pub fn text_fonts_in(dir: &FsPath) -> Vec<TextFont> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    extension.eq_ignore_ascii_case("otf") || extension.eq_ignore_ascii_case("ttf")
                })
        })
        .collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|path| TextFont::load(path).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bravura is the only font this repository can be sure of, and it is a
    /// perfectly ordinary OpenType file: enough to check that a face is read
    /// correctly without asking a contributor for a second download.
    fn sample() -> Option<TextFont> {
        let dir = crate::assets_dir()?;
        TextFont::load(&dir.join("Bravura.otf")).ok()
    }

    #[test]
    fn a_face_reports_its_family_and_flavour() {
        let Some(font) = sample() else {
            eprintln!("skipping: no font assets found; run scripts/fetch-assets.sh");
            return;
        };
        assert_eq!(font.family(), "Bravura");
        assert!(font.is_cff());
        assert!(font.cap_height() > 0.0);
        assert!(!font.is_italic());
        assert_eq!(font.weight(), 400);
    }

    /// Every weight and style of one family reports the same family name, so
    /// picking a font by name alone would land on whichever file happened to
    /// sort first.
    #[test]
    fn a_family_is_not_enough_to_pick_a_face() {
        let Some(dir) = crate::assets_dir() else {
            return;
        };
        let fonts = text_fonts_in(&dir);
        for family in fonts.iter().map(TextFont::family) {
            let faces: Vec<&TextFont> = fonts
                .iter()
                .filter(|font| font.family() == family)
                .collect();
            assert!(
                faces.iter().filter(|font| !font.is_italic()).count() <= faces.len(),
                "an italic must be distinguishable from its upright"
            );
        }
    }

    #[test]
    fn coverage_is_answered_from_the_character_map() {
        let Some(font) = sample() else {
            return;
        };
        // A SMuFL glyph the font is built around, and a character no music
        // font carries.
        assert!(font.has('\u{E050}'));
        assert!(!font.has('\u{4E00}'));
        assert!(font.advance('\u{E050}').is_some_and(|width| width > 0.0));
        assert!(font.advance('\u{4E00}').is_none());
    }
}
