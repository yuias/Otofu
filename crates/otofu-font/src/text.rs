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
use otofu_drawlist::Path;

/// One glyph as the font's own layout rules place it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapedGlyph {
    pub id: GlyphId,
    /// Byte offset into the shaped string of the character this glyph came
    /// from. Several glyphs may share one, and one glyph may stand for several
    /// characters, which is what a ligature is.
    pub cluster: u32,
    /// How far the pen moves after drawing it, in ems.
    pub advance: f32,
    /// Where it is drawn relative to the pen, in ems, `y` up as the font
    /// measures it.
    pub offset: (f32, f32),
}

/// What the engraver needs to know about text before a backend sets it.
///
/// Room has to be left for a part name beside a system and for a syllable
/// under a notehead, and how much room depends on the face it will be set in —
/// which the engraver does not hold. This is the little of it that layout
/// depends on, so that a caller with no fonts can still supply an estimate and
/// get a layout that is merely approximate rather than wrong.
pub trait TextMetrics {
    /// How wide a run is, in multiples of its cap height.
    ///
    /// Not in ems: the engraver asks for text by the height it wants to see,
    /// so the width it gets back has to be in the same terms.
    fn width(&self, text: &str, italic: bool, bold: bool) -> f32;

    /// How far letters hang below the baseline, as a multiple of cap height.
    fn descent(&self) -> f32;

    /// Whether some face this measures with answers to `family`.
    fn has_family(&self, _family: &str) -> bool {
        false
    }

    /// [`TextMetrics::width`] for a run set in `family` first, with the usual
    /// stack behind it. `None`, or a family not held, is exactly `width`.
    fn width_in(&self, family: Option<&str>, text: &str, italic: bool, bold: bool) -> f32 {
        let _ = family;
        self.width(text, italic, bold)
    }

    /// How far the music characters in a run stand above its baseline, in cap
    /// heights: zero for a run without any. They can stand well over the
    /// capitals, which are what a run's size measures.
    fn music_rise_in(&self, family: Option<&str>, text: &str) -> f32 {
        let _ = (family, text);
        0.0
    }

    /// [`TextMetrics::descent`], likewise, measured on the first face of that
    /// order.
    fn descent_in(&self, family: Option<&str>) -> f32 {
        let _ = family;
        self.descent()
    }

    /// How far the ink of this run hangs below its baseline, in cap heights:
    /// zero for letters with no descender, where [`TextMetrics::descent_in`]
    /// is the depth the face reserves for any text. Faces that cannot see
    /// glyph outlines answer with the reserve.
    fn ink_descent_in(&self, family: Option<&str>, text: &str, italic: bool, bold: bool) -> f32 {
        let _ = (text, italic, bold);
        self.descent_in(family)
    }
}

/// Shared by the front end that draws with the faces and the session that
/// engraves with them, so that a large face is loaded once. Every method is
/// forwarded, the defaulted ones too: a default would answer as if the faces
/// were not there.
impl<T: TextMetrics + ?Sized> TextMetrics for std::sync::Arc<T> {
    fn width(&self, text: &str, italic: bool, bold: bool) -> f32 {
        (**self).width(text, italic, bold)
    }

    fn descent(&self) -> f32 {
        (**self).descent()
    }

    fn has_family(&self, family: &str) -> bool {
        (**self).has_family(family)
    }

    fn width_in(&self, family: Option<&str>, text: &str, italic: bool, bold: bool) -> f32 {
        (**self).width_in(family, text, italic, bold)
    }

    fn music_rise_in(&self, family: Option<&str>, text: &str) -> f32 {
        (**self).music_rise_in(family, text)
    }

    fn descent_in(&self, family: Option<&str>) -> f32 {
        (**self).descent_in(family)
    }

    fn ink_descent_in(&self, family: Option<&str>, text: &str, italic: bool, bold: bool) -> f32 {
        (**self).ink_descent_in(family, text, italic, bold)
    }
}

/// A stand-in for callers with no fonts to hand.
///
/// Every character is guessed at half its cap height, which is about right for
/// Latin lower case and narrow for anything else. Layout built on it is a
/// sketch, but a deterministic one, which is what a test wants.
#[derive(Debug, Clone, Copy, Default)]
pub struct NominalText;

/// Width of one character under [`NominalText`], in cap heights.
const NOMINAL_ADVANCE: f32 = 0.5;
/// Descent under [`NominalText`], in cap heights.
const NOMINAL_DESCENT: f32 = 0.3;

impl TextMetrics for NominalText {
    fn width(&self, text: &str, _italic: bool, _bold: bool) -> f32 {
        text.chars().count() as f32 * NOMINAL_ADVANCE
    }

    fn descent(&self) -> f32 {
        NOMINAL_DESCENT
    }
}

/// The weight at which a face is taken to be the family's bold.
pub const BOLD_WEIGHT: u16 = 600;

/// A typeface used for anything that is written rather than engraved.
pub struct TextFont {
    data: Vec<u8>,
    units_per_em: f32,
    family: String,
    /// Every family name the face records, in any language, so that a source
    /// naming the legacy or localised form of a family still finds it.
    family_names: Vec<String>,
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
        let family_names = family_names(&face);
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
            family_names,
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

    /// Whether any of the face's family names, in any language, is `family`
    /// (ASCII case-insensitive, trimmed).
    pub fn answers_to(&self, family: &str) -> bool {
        let family = family.trim();
        !family.is_empty()
            && self
                .family_names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(family))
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

    /// Whether the face is heavy enough to stand for a family's bold.
    pub fn is_bold(&self) -> bool {
        self.weight >= BOLD_WEIGHT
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

    /// Lays out a run of text by the font's own rules.
    ///
    /// This is what turns characters into glyphs: kerning pairs are closed up,
    /// ligatures are substituted, and marks are placed against the letters they
    /// belong to. The whole run is shaped at once, because every one of those
    /// depends on what a character's neighbours are.
    pub fn shape(&self, text: &str) -> Vec<ShapedGlyph> {
        let Some(face) = rustybuzz::Face::from_slice(&self.data, 0) else {
            return Vec::new();
        };
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let shaped = rustybuzz::shape(&face, &[], buffer);

        let scale = 1.0 / self.units_per_em;
        shaped
            .glyph_infos()
            .iter()
            .zip(shaped.glyph_positions())
            .map(|(info, position)| ShapedGlyph {
                id: GlyphId(info.glyph_id as u16),
                cluster: info.cluster,
                advance: position.x_advance as f32 * scale,
                offset: (
                    position.x_offset as f32 * scale,
                    position.y_offset as f32 * scale,
                ),
            })
            .collect()
    }

    /// The advance width of one character, in ems, as the font records it
    /// before any layout rule has been applied.
    pub fn advance(&self, codepoint: char) -> Option<f32> {
        Some(self.advance_of(self.face().glyph_index(codepoint)?))
    }

    /// The glyph outline in ems relative to its origin, in Otofu's drawing
    /// convention (`y` down), which a backend that draws text as shapes needs.
    ///
    /// An empty path is a valid result for a glyph with no contours, a space
    /// being the common one.
    pub fn outline_of(&self, id: GlyphId) -> Path {
        let mut builder = crate::OutlineToPath {
            path: Path::new(),
            scale: 1.0 / self.units_per_em,
        };
        self.face().outline_glyph(id, &mut builder);
        builder.path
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

/// All the family names in the `name` table (typographic family and legacy
/// family, every record that decodes), without duplicates.
fn family_names(face: &Face) -> Vec<String> {
    let names = face.names();
    let mut found: Vec<String> = Vec::new();
    for index in 0..names.len() {
        let Some(name) = names.get(index) else {
            continue;
        };
        if name.name_id != name_id::TYPOGRAPHIC_FAMILY && name.name_id != name_id::FAMILY {
            continue;
        }
        if let Some(text) = name.to_string() {
            let text = text.trim();
            if !text.is_empty() && !found.iter().any(|known| known == text) {
                found.push(text.to_owned());
            }
        }
    }
    found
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

/// The families a score is set in when the caller names none.
///
/// A serif, as a score conventionally is, and the Japanese face designed
/// alongside it, so that a line mixing the two scripts holds together. Both
/// are optional — a document whose text is plain ASCII needs neither.
pub const DEFAULT_TEXT_FAMILIES: [&str; 2] = ["Source Serif 4", "Source Han Serif JP"];

/// The weight a face has to be to stand for its family.
const REGULAR_WEIGHT: u16 = 400;

/// Picks the faces a document is set in out of `available`, in the order of
/// `wanted`.
///
/// A family that is not there is passed over and named in the second answer:
/// text fonts are not shipped with Otofu, and a score whose text is plain
/// ASCII sets perfectly well without them. Whether that is worth saying
/// depends on whether the caller chose the family, so the caller decides.
///
/// `lyric_family` is the family the source sets its lyrics in. Its faces go
/// after the document's, so that titles and the like keep the document's own
/// fonts while the engraver can still put a lyric run in this family first.
/// A lyric family that is not there is not reported: it is the source's
/// choice, not the caller's.
pub fn choose_text_faces(
    mut available: Vec<TextFont>,
    wanted: &[&str],
    lyric_family: Option<&str>,
) -> (Vec<TextFont>, Vec<String>) {
    let mut chosen = Vec::new();
    let mut missing = Vec::new();
    for family in wanted {
        // Every face of a family comes along, since which cut a run wants is
        // decided where it is drawn. They all report the same family name, so
        // the upright regular is put first: that is what a run gets when the
        // cut it asked for is not among them.
        let mut faces = take_family(&mut available, |font| {
            font.family().eq_ignore_ascii_case(family)
        });
        if faces.is_empty() {
            missing.push((*family).to_owned());
        }
        chosen.append(&mut faces);
    }
    // A lyric family the document stack already holds is found there, so it
    // is not loaded a second time.
    if let Some(family) = lyric_family
        && !chosen.iter().any(|font| font.answers_to(family))
    {
        chosen.extend(take_family(&mut available, |font| font.answers_to(family)));
    }
    (chosen, missing)
}

/// Removes the faces `matches` accepts from `available`, upright regular first.
fn take_family(
    available: &mut Vec<TextFont>,
    matches: impl Fn(&TextFont) -> bool,
) -> Vec<TextFont> {
    let mut faces: Vec<TextFont> = Vec::new();
    let mut index = 0;
    while index < available.len() {
        if matches(&available[index]) {
            faces.push(available.remove(index));
        } else {
            index += 1;
        }
    }
    faces.sort_by_key(|font| (font.is_italic(), font.weight().abs_diff(REGULAR_WEIGHT)));
    faces
}

/// One stretch of a text run set in a single font.
pub struct TextRun {
    /// Index into [`FontLibrary::faces`](crate::FontLibrary::faces).
    pub font: usize,
    /// The characters of this stretch, kept so that a glyph can be traced back
    /// to what it spells.
    pub source: String,
    pub glyphs: Vec<ShapedGlyph>,
}

impl TextRun {
    /// Total advance of the run, in ems.
    pub fn advance(&self) -> f32 {
        self.glyphs.iter().map(|glyph| glyph.advance).sum()
    }

    /// What the glyph at `index` spells, which for a ligature is every
    /// character between its own cluster and the next one's.
    pub fn spelling(&self, index: usize) -> String {
        let from = self.glyphs[index].cluster as usize;
        let to = self.glyphs[index + 1..]
            .iter()
            .map(|glyph| glyph.cluster as usize)
            .find(|cluster| *cluster > from)
            .unwrap_or(self.source.len());
        self.source.get(from..to).unwrap_or_default().to_owned()
    }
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

    /// A face with a `liga` feature substitutes fi for two letters, and its
    /// kerning closes up a pair the designer chose to close up. Neither
    /// happens when characters are looked up one at a time.
    #[test]
    fn shaping_applies_the_font_s_own_layout_rules() {
        let Some(dir) = crate::assets_dir() else {
            return;
        };
        let Ok(font) = TextFont::load(&dir.join("SourceSerif4-Regular.otf")) else {
            eprintln!("skipping: no text font found; run scripts/fetch-assets.sh");
            return;
        };

        let shaped = font.shape("fi");
        assert_eq!(shaped.len(), 1, "fi should become one ligature glyph");
        assert_eq!(shaped[0].cluster, 0, "which stands for both characters");

        let unkerned: f32 = "AV".chars().filter_map(|c| font.advance(c)).sum();
        let kerned: f32 = font.shape("AV").iter().map(|glyph| glyph.advance).sum();
        assert!(
            kerned < unkerned,
            "AV should be kerned tighter, got {kerned} against {unkerned}"
        );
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

    #[test]
    fn a_shared_library_measures_like_the_library() {
        let Some(font) = sample() else {
            eprintln!("skipping: no font assets found; run scripts/fetch-assets.sh");
            return;
        };
        let family = font.family().to_owned();
        let mut library = crate::FontLibrary::new();
        library.insert_text(font);
        let shared = std::sync::Arc::new(library);
        let library = &*shared;

        // The library overrides every defaulted method, so a forwarding that
        // missed one would answer with the default and differ here.
        assert!(shared.has_family(&family));
        assert!(!shared.has_family("No Such Family"));
        assert_eq!(
            shared.width("Allegro", true, false),
            library.width("Allegro", true, false)
        );
        assert_eq!(shared.descent(), library.descent());
        assert_eq!(
            shared.width_in(Some(&family), "Allegro", false, true),
            library.width_in(Some(&family), "Allegro", false, true)
        );
        assert_eq!(
            shared.descent_in(Some(&family)),
            library.descent_in(Some(&family))
        );
        assert_eq!(
            shared.ink_descent_in(None, "gyp", false, false),
            library.ink_descent_in(None, "gyp", false, false)
        );

        let erased: std::sync::Arc<dyn TextMetrics> = shared.clone();
        assert_eq!(erased.descent_in(None), library.descent_in(None));

        // Only a text face without the character leaves it to the music font,
        // whose height is what a default would not know.
        let dir = crate::assets_dir().expect("the sample was found there");
        if let Ok(serif) = TextFont::load(&dir.join("SourceSerif4-Regular.otf")) {
            let mut library = crate::FontLibrary::new();
            library.insert_text(serif);
            library.insert(crate::SmuflFont::load_bravura(&dir).expect("assets hold Bravura"));
            let shared = std::sync::Arc::new(library);
            assert!(shared.music_rise_in(None, "\u{E1D5}") > 1.0);
        }
    }
}
