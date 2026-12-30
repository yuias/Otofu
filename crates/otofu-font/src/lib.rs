//! Loading and querying SMuFL music fonts.
//!
//! A [`SmuflFont`] pairs the font binary with its SMuFL metadata file and the
//! glyph name registry, and exposes everything the engraver needs in staff
//! spaces: recommended thicknesses, glyph bounding boxes, attachment anchors
//! and outlines.
//!
//! # Units and orientation
//!
//! Metrics taken from the metadata file ([`GlyphBBox`], [`SmuflFont::anchor`],
//! [`EngravingDefaults`]) keep the SMuFL convention: staff spaces with `y`
//! pointing **up**. Outlines from [`SmuflFont::outline`] are converted to
//! Otofu's drawing convention instead — staff spaces with `y` pointing
//! **down** — because their only consumer is a render backend.

pub mod glyphnames;
pub mod metadata;
pub mod text;

use std::path::{Path as FsPath, PathBuf};
use std::sync::Mutex;

use otofu_drawlist::{FontSpec, Path, Point, Text, TextAlign};
use rustc_hash::FxHashMap;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

pub use glyphnames::GlyphNames;
pub use metadata::{EngravingDefaults, FontMetadata, GlyphBBox};
pub use text::{
    DEFAULT_TEXT_FAMILIES, NominalText, ShapedGlyph, TextFont, TextMetrics, TextRun,
    choose_text_faces, text_fonts_in,
};

/// How many staff spaces one em of a SMuFL font spans.
///
/// The specification fixes this at the height of a five-line staff, which is
/// what makes a font size of `4 * staff_space` render glyphs at their design
/// size.
pub const STAFF_SPACES_PER_EM: f32 = 4.0;

/// Environment variable that overrides where [`assets_dir`] looks for fonts.
pub const ASSETS_DIR_ENV: &str = "OTOFU_ASSETS_DIR";

#[derive(Debug, thiserror::Error)]
pub enum FontError {
    #[error("failed to read {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse the font file")]
    Face(#[from] ttf_parser::FaceParsingError),
    #[error("failed to parse {what}")]
    Json {
        what: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("the glyph name {0} is not in the SMuFL registry")]
    UnknownGlyphName(String),
    #[error("the font has no glyph for {name} (U+{:04X})", *codepoint as u32)]
    MissingGlyph { name: String, codepoint: char },
}

/// A SMuFL music font together with its metadata.
pub struct SmuflFont {
    data: Vec<u8>,
    units_per_em: f32,
    metadata: FontMetadata,
    names: GlyphNames,
}

impl std::fmt::Debug for SmuflFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmuflFont")
            .field("family", &self.family())
            .field("units_per_em", &self.units_per_em)
            .finish_non_exhaustive()
    }
}

impl SmuflFont {
    /// Builds a font from already-loaded bytes.
    ///
    /// `what_metadata` and `what_names` only name the two JSON sources in error
    /// messages; [`SmuflFont::load`] passes the file paths it read them from.
    pub fn from_parts(
        font_data: Vec<u8>,
        metadata_json: &str,
        glyphnames_json: &str,
        what_metadata: &str,
        what_names: &str,
    ) -> Result<Self, FontError> {
        let units_per_em = Face::parse(&font_data, 0)?.units_per_em() as f32;
        let metadata: FontMetadata =
            serde_json::from_str(metadata_json).map_err(|source| FontError::Json {
                what: what_metadata.to_owned(),
                source,
            })?;
        let names = GlyphNames::parse(glyphnames_json).map_err(|source| FontError::Json {
            what: what_names.to_owned(),
            source,
        })?;
        Ok(Self {
            data: font_data,
            units_per_em,
            metadata,
            names,
        })
    }

    /// Loads a font from separate files.
    pub fn load(font: &FsPath, metadata: &FsPath, glyphnames: &FsPath) -> Result<Self, FontError> {
        let data = read(font)?;
        let metadata_json = read_to_string(metadata)?;
        let glyphnames_json = read_to_string(glyphnames)?;
        Self::from_parts(
            data,
            &metadata_json,
            &glyphnames_json,
            &metadata.display().to_string(),
            &glyphnames.display().to_string(),
        )
    }

    /// Loads Bravura and the SMuFL glyph registry from an asset directory laid
    /// out as [`assets_dir`] describes.
    pub fn load_bravura(assets: &FsPath) -> Result<Self, FontError> {
        Self::load(
            &assets.join("Bravura.otf"),
            &assets.join("bravura_metadata.json"),
            &assets.join("glyphnames.json"),
        )
    }

    /// The raw font file, for backends that embed it.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn family(&self) -> &str {
        &self.metadata.font_name
    }

    pub fn units_per_em(&self) -> f32 {
        self.units_per_em
    }

    pub fn metadata(&self) -> &FontMetadata {
        &self.metadata
    }

    pub fn engraving_defaults(&self) -> &EngravingDefaults {
        &self.metadata.engraving_defaults
    }

    /// Parses a fresh face. Cheap enough to call per glyph, but callers that
    /// walk many glyphs should hoist it out of the loop.
    pub fn face(&self) -> Face<'_> {
        Face::parse(&self.data, 0).expect("font data was validated on construction")
    }

    pub fn codepoint(&self, name: &str) -> Option<char> {
        self.names.codepoint(name)
    }

    /// Resolves a canonical SMuFL glyph name to the font's glyph index.
    pub fn glyph_id(&self, name: &str) -> Result<GlyphId, FontError> {
        let codepoint = self
            .codepoint(name)
            .ok_or_else(|| FontError::UnknownGlyphName(name.to_owned()))?;
        self.face()
            .glyph_index(codepoint)
            .ok_or_else(|| FontError::MissingGlyph {
                name: name.to_owned(),
                codepoint,
            })
    }

    /// The glyph's bounding box in staff spaces, `y` up.
    pub fn bbox(&self, name: &str) -> Option<GlyphBBox> {
        self.metadata.glyph_b_boxes.get(name).copied()
    }

    /// The glyph's advance width in staff spaces.
    ///
    /// Falls back to the font's own horizontal metrics when the metadata file
    /// does not list the glyph.
    pub fn advance_width(&self, name: &str) -> Option<f32> {
        if let Some(width) = self.metadata.glyph_advance_widths.get(name) {
            return Some(*width);
        }
        let id = self.glyph_id(name).ok()?;
        let advance = self.face().glyph_hor_advance(id)? as f32;
        Some(advance / self.units_per_em * STAFF_SPACES_PER_EM)
    }

    /// An attachment point such as `stemUpSE`, in staff spaces with `y` up.
    pub fn anchor(&self, glyph: &str, anchor: &str) -> Option<[f32; 2]> {
        self.metadata
            .glyphs_with_anchors
            .get(glyph)?
            .get(anchor)
            .copied()
    }

    pub fn glyph_id_for_codepoint(&self, codepoint: char) -> Option<GlyphId> {
        self.face().glyph_index(codepoint)
    }

    /// The glyph outline in staff spaces relative to its origin, in Otofu's
    /// drawing convention (`y` down).
    pub fn outline(&self, name: &str) -> Result<Path, FontError> {
        Ok(self.outline_of(self.glyph_id(name)?))
    }

    /// Same as [`SmuflFont::outline`] for an already-resolved glyph index.
    ///
    /// An empty path is a valid result for a glyph with no contours.
    pub fn outline_of(&self, id: GlyphId) -> Path {
        let mut builder = OutlineToPath {
            path: Path::new(),
            scale: STAFF_SPACES_PER_EM / self.units_per_em,
        };
        self.face().outline_glyph(id, &mut builder);
        builder.path
    }
}

/// One glyph of a drawing list's text item, placed on the page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedGlyph {
    /// Index into [`FontLibrary::faces`].
    pub font: usize,
    pub id: GlyphId,
    /// Where the glyph's origin goes, in staff spaces with `y` down: the pen
    /// position moved by the glyph's own shaping offset.
    pub origin: Point,
    /// One em in staff spaces; [`TextFont::outline_of`] answers in ems.
    pub size: f32,
    /// How far shaping moves the pen after this glyph, in ems, for a backend
    /// that sets text with its own pen and has to be told where that differs.
    pub advance: f32,
    /// Where shaping put the glyph relative to the pen, in ems with `y` up,
    /// already included in `origin`. Zero for a glyph that sits on the pen.
    pub offset: (f32, f32),
}

/// SMuFL's own code points. Above them a font fills the private use area as it
/// likes, so a character there does not say which sign is meant.
const MUSIC_CHARACTERS: std::ops::Range<char> = '\u{E000}'..'\u{F400}';

/// SMuFL's accidentals, which it centres on the line of their note.
const ACCIDENTALS: std::ops::Range<char> = '\u{E260}'..'\u{E4A0}';

/// The fonts a render backend may draw with.
///
/// Music fonts are looked up by the family a draw list names. Text fonts are
/// held as a fallback order instead: one face rarely covers both the Latin and
/// the CJK of a score, so each character is set in the first of them that has
/// it. A run can reorder that stack by naming a family it holds, which then
/// goes first; the rest stay behind it, so a character that family lacks still
/// has somewhere to fall. After them all comes the music font, for SMuFL's
/// characters only, which other programs type into words and names.
#[derive(Debug, Default)]
pub struct FontLibrary {
    fonts: std::collections::HashMap<String, SmuflFont>,
    text: Vec<TextFont>,
    /// The music font once more, as a face that text is set in.
    music: Option<TextFont>,
    measured: Mutex<Vec<MeasuredStyle>>,
}

/// What the runs set in one style measured.
///
/// Laying a score out asks for the same few hundred words, syllables and
/// digits many times over, and each answer takes shaping the run.
#[derive(Debug)]
struct MeasuredStyle {
    family: Option<String>,
    italic: bool,
    bold: bool,
    runs: FxHashMap<String, Measured>,
}

#[derive(Debug, Default, Clone, Copy)]
struct Measured {
    width: Option<f32>,
    ink_descent: Option<f32>,
}

impl FontLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `font` under its own family name.
    pub fn insert(&mut self, font: SmuflFont) {
        if self.music.is_none() {
            // The bytes have been parsed once already.
            self.music = TextFont::from_bytes(font.data().to_vec()).ok();
            self.measured = Mutex::default();
        }
        self.fonts.insert(font.family().to_owned(), font);
    }

    /// Appends a text font to the end of the fallback order.
    pub fn insert_text(&mut self, font: TextFont) {
        self.text.push(font);
        // Another face can change which one sets a character.
        self.measured = Mutex::default();
    }

    /// The measurement of a run that `field` picks out of the store, or
    /// `measure`'s answer, which is then stored.
    fn measured(
        &self,
        (family, text, italic, bold): (Option<&str>, &str, bool, bool),
        field: fn(&mut Measured) -> &mut Option<f32>,
        measure: impl FnOnce() -> f32,
    ) -> f32 {
        let lock = || self.measured.lock().expect("nothing panics holding it");
        let is_style = |style: &MeasuredStyle| {
            (style.family.as_deref(), style.italic, style.bold) == (family, italic, bold)
        };
        let known = lock()
            .iter_mut()
            .find(|style| is_style(style))
            .and_then(|style| *field(style.runs.get_mut(text)?));
        if let Some(value) = known {
            return value;
        }
        // Shaped without the lock, so that another thread need not wait for it.
        let value = measure();
        let mut styles = lock();
        let index = styles.iter().position(is_style).unwrap_or_else(|| {
            styles.push(MeasuredStyle {
                family: family.map(str::to_owned),
                italic,
                bold,
                runs: FxHashMap::default(),
            });
            styles.len() - 1
        });
        *field(styles[index].runs.entry(text.to_owned()).or_default()) = Some(value);
        value
    }

    fn measure_width(&self, family: Option<&str>, text: &str, italic: bool, bold: bool) -> f32 {
        let order = self.order(family);
        let Some(&first) = order.first() else {
            return NominalText.width(text, italic, bold);
        };
        // Runs are measured the way they are set: split by the face that
        // covers each character, then shaped, so a kerned pair or a ligature
        // is as narrow here as it will be on the page.
        let mut runs: Vec<(usize, String)> = Vec::new();
        for codepoint in text.chars() {
            let index = self
                .face_in(&order, codepoint, italic, bold)
                .unwrap_or(first);
            match runs.last_mut() {
                Some((other, source)) if *other == index => source.push(codepoint),
                _ => runs.push((index, codepoint.to_string())),
            }
        }
        let ems: f32 = runs
            .iter()
            .map(|(font, source)| {
                self.face(*font)
                    .shape(source)
                    .iter()
                    .map(|glyph| glyph.advance)
                    .sum::<f32>()
            })
            .sum();
        // The caller asks in cap heights, and a run is set at the size the
        // first face's cap height makes that height.
        match self.text[first].cap_height() {
            height if height > 0.0 => ems / height,
            _ => ems,
        }
    }

    fn measure_ink_descent(
        &self,
        family: Option<&str>,
        text: &str,
        italic: bool,
        bold: bool,
    ) -> f32 {
        let order = self.order(family);
        let Some(&first) = order.first() else {
            return NominalText.descent();
        };
        // The runs are the ones that get drawn, so the glyphs measured are the
        // substituted and positioned ones, not the characters' nominal ones.
        let mut lowest = 0.0_f32;
        for run in self.plan_in(family, text, italic, bold) {
            let font = self.face(run.font);
            let face = font.face();
            let units = font.units_per_em();
            for glyph in &run.glyphs {
                if let Some(bounds) = face.glyph_bounding_box(glyph.id) {
                    let bottom = glyph.offset.1 + bounds.y_min as f32 / units;
                    lowest = lowest.min(bottom);
                }
            }
        }
        let depth = -lowest;
        match self.text[first].cap_height() {
            height if height > 0.0 => depth / height,
            _ => depth,
        }
    }

    pub fn get(&self, family: &str) -> Option<&SmuflFont> {
        self.fonts.get(family)
    }

    /// The text fonts, most preferred first.
    pub fn text(&self) -> &[TextFont] {
        &self.text
    }

    /// Every face text is set in, in the order [`TextRun::font`] counts them:
    /// the text fonts, then the music font for the SMuFL characters they lack. Empty
    /// without a text font, which the music font does not stand in for.
    pub fn faces(&self) -> impl Iterator<Item = &TextFont> {
        let music = self.music.iter().filter(|_| !self.text.is_empty());
        self.text.iter().chain(music)
    }

    /// The face at `index` of [`FontLibrary::faces`].
    pub fn face(&self, index: usize) -> &TextFont {
        self.text.get(index).unwrap_or_else(|| {
            self.music
                .as_ref()
                .expect("a run counts past the text fonts only into the music font")
        })
    }

    /// The first text font holding `codepoint`, or the first font at all when
    /// none of them does — something has to be asked to draw the character,
    /// and its own missing-glyph box says more than nothing does.
    pub fn text_for(&self, codepoint: char) -> Option<&TextFont> {
        self.text_for_style(codepoint, false, false)
    }

    /// The same, asking for a cut of the family.
    ///
    /// A face that does not exist falls back to its family's upright regular
    /// rather than to another family: a Japanese face has no italic, and
    /// setting one word of a line in a different typeface would be worse than
    /// setting it upright.
    pub fn text_for_style(&self, codepoint: char, italic: bool, bold: bool) -> Option<&TextFont> {
        self.text_for_style_in(None, codepoint, italic, bold)
    }

    /// [`FontLibrary::text_for_style`] for a run that names `family`: its faces
    /// are tried first, then the rest of the stack in its own order.
    pub fn text_for_style_in(
        &self,
        family: Option<&str>,
        codepoint: char,
        italic: bool,
        bold: bool,
    ) -> Option<&TextFont> {
        let order = self.order(family);
        self.face_in(&order, codepoint, italic, bold)
            .map(|index| self.face(index))
    }

    /// Whether some text face answers to `family`.
    pub fn has_text_family(&self, family: &str) -> bool {
        self.text.iter().any(|font| font.answers_to(family))
    }

    /// The size a run is set by: the cap height of the first face of its
    /// order, which is what [`TextMetrics::width_in`] divides by too. `None`
    /// when the library holds no text face.
    pub fn cap_height_in(&self, family: Option<&str>) -> Option<f32> {
        let first = *self.order(family).first()?;
        Some(self.text[first].cap_height())
    }

    /// Where every glyph of `text` goes: sized so that its capitals stand
    /// `text.size` tall by the first face of its order, shifted by its
    /// alignment, advanced by shaping. Empty where the library holds no text
    /// faces; the caller then falls back to named text.
    ///
    /// Every backend places text through this, so that they agree about where
    /// a run starts and how wide it is.
    pub fn place_text(&self, text: &Text, spec: &FontSpec) -> Vec<PlacedGlyph> {
        let family = Some(spec.family.as_str());
        let Some(cap_height) = self.cap_height_in(family) else {
            return Vec::new();
        };
        // A run names a cap height, but outlines and advances are measured in
        // ems. The whole run takes the first face's, or a line mixing scripts
        // would step up and down mid-word.
        let size = if cap_height > 0.0 {
            text.size / cap_height
        } else {
            text.size
        };

        let runs = self.plan_in(family, &text.content, spec.style.italic, spec.style.bold);
        let advance: f32 = runs.iter().map(TextRun::advance).sum::<f32>() * size;
        let shift = match text.align {
            TextAlign::Start => 0.0,
            TextAlign::Center => advance / 2.0,
            TextAlign::End => advance,
        };

        let mut cursor = text.origin.x - shift;
        let mut placed = Vec::new();
        for run in &runs {
            for glyph in &run.glyphs {
                placed.push(PlacedGlyph {
                    font: run.font,
                    id: glyph.id,
                    origin: Point {
                        x: cursor + glyph.offset.0 * size,
                        y: text.origin.y - glyph.offset.1 * size,
                    },
                    size,
                    advance: glyph.advance,
                    offset: glyph.offset,
                });
                cursor += glyph.advance * size;
            }
        }
        placed
    }

    /// Indexes into `text`: faces answering to `family` first, in their own
    /// order, then every other face in its own order. `None`, or a family no
    /// face answers to, leaves the stack as it is.
    fn order(&self, family: Option<&str>) -> Vec<usize> {
        let named = |font: &TextFont| family.is_some_and(|family| font.answers_to(family));
        // When nothing is named the first half is empty and the second is
        // 0..len, so an unknown family needs no special case.
        let (mut order, rest): (Vec<usize>, Vec<usize>) =
            (0..self.text.len()).partition(|&index| named(&self.text[index]));
        order.extend(rest);
        order
    }

    /// The face to set `codepoint` in, as an index into
    /// [`FontLibrary::faces`]: one of `order`, or the music font for a SMuFL
    /// character that none of those holds.
    fn face_in(&self, order: &[usize], codepoint: char, italic: bool, bold: bool) -> Option<usize> {
        let first = order
            .iter()
            .copied()
            .find(|&index| self.text[index].has(codepoint));
        let Some(first) = first else {
            let music = !order.is_empty()
                && MUSIC_CHARACTERS.contains(&codepoint)
                && self.music.as_ref().is_some_and(|font| font.has(codepoint));
            return match music {
                true => Some(self.text.len()),
                false => order.first().copied(),
            };
        };
        let family = self.text[first].family();
        order
            .iter()
            .copied()
            .filter(|&index| self.text[index].family() == family)
            .filter(|&index| self.text[index].has(codepoint))
            .find(|&index| {
                self.text[index].is_italic() == italic && self.text[index].is_bold() == bold
            })
            .or(Some(first))
    }

    /// Splits a string into runs, each set in the first supplied font that
    /// holds the characters in it, and lays each run out by that font's own
    /// rules.
    ///
    /// The split comes first and the shaping second, one run at a time: a
    /// kerning pair or a ligature only means anything within a single face, so
    /// shaping across a change of font would be shaping against a font that is
    /// not there.
    pub fn plan(&self, content: &str, italic: bool, bold: bool) -> Vec<TextRun> {
        self.plan_in(None, content, italic, bold)
    }

    /// [`FontLibrary::plan`] for a run that names `family`. `TextRun::font`
    /// still counts [`FontLibrary::faces`].
    pub fn plan_in(
        &self,
        family: Option<&str>,
        content: &str,
        italic: bool,
        bold: bool,
    ) -> Vec<TextRun> {
        let order = self.order(family);
        let mut runs: Vec<(usize, String)> = Vec::new();
        for codepoint in content.chars() {
            let Some(index) = self.face_in(&order, codepoint, italic, bold) else {
                continue;
            };
            match runs.last_mut() {
                Some((other, source)) if *other == index => source.push(codepoint),
                _ => runs.push((index, codepoint.to_string())),
            }
        }
        runs.into_iter()
            .map(|(font, source)| {
                let face = self.face(font);
                let mut glyphs = face.shape(&source);
                if font == self.text.len() {
                    stand_accidentals(face, &source, &mut glyphs);
                }
                TextRun {
                    glyphs,
                    font,
                    source,
                }
            })
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty()
    }
}

/// Lifts each accidental of a music font's run until it stands on the
/// baseline, as the letters beside it do.
fn stand_accidentals(font: &TextFont, source: &str, glyphs: &mut [ShapedGlyph]) {
    let face = font.face();
    for glyph in glyphs {
        let character = source
            .get(glyph.cluster as usize..)
            .and_then(|rest| rest.chars().next());
        if !character.is_some_and(|character| ACCIDENTALS.contains(&character)) {
            continue;
        }
        if let Some(bounds) = face.glyph_bounding_box(glyph.id) {
            glyph.offset.1 += f32::from((-bounds.y_min).max(0)) / font.units_per_em();
        }
    }
}

/// Measured against the faces the library actually holds, which is what makes
/// a layout match the page it will be printed on.
impl TextMetrics for FontLibrary {
    fn width(&self, text: &str, italic: bool, bold: bool) -> f32 {
        self.width_in(None, text, italic, bold)
    }

    fn descent(&self) -> f32 {
        self.descent_in(None)
    }

    fn has_family(&self, family: &str) -> bool {
        self.has_text_family(family)
    }

    fn width_in(&self, family: Option<&str>, text: &str, italic: bool, bold: bool) -> f32 {
        self.measured(
            (family, text, italic, bold),
            |measured| &mut measured.width,
            || self.measure_width(family, text, italic, bold),
        )
    }

    fn descent_in(&self, family: Option<&str>) -> f32 {
        let Some(&first) = self.order(family).first() else {
            return NominalText.descent();
        };
        let first = &self.text[first];
        let face = first.face();
        let units = first.units_per_em();
        let descent = -(face.descender() as f32) / units;
        match first.cap_height() {
            height if height > 0.0 => descent / height,
            _ => descent,
        }
    }

    fn music_rise_in(&self, family: Option<&str>, text: &str) -> f32 {
        if !text.chars().any(|each| MUSIC_CHARACTERS.contains(&each)) {
            return 0.0;
        }
        let Some(cap_height) = self.cap_height_in(family).filter(|height| *height > 0.0) else {
            return 0.0;
        };
        let mut highest = 0.0_f32;
        for run in self.plan_in(family, text, false, false) {
            if run.font != self.text.len() {
                continue;
            }
            let font = self.face(run.font);
            let face = font.face();
            for glyph in &run.glyphs {
                if let Some(bounds) = face.glyph_bounding_box(glyph.id) {
                    let top = glyph.offset.1 + f32::from(bounds.y_max) / font.units_per_em();
                    highest = highest.max(top);
                }
            }
        }
        highest / cap_height
    }

    fn ink_descent_in(&self, family: Option<&str>, text: &str, italic: bool, bold: bool) -> f32 {
        self.measured(
            (family, text, italic, bold),
            |measured| &mut measured.ink_descent,
            || self.measure_ink_descent(family, text, italic, bold),
        )
    }
}

/// Collects a `ttf-parser` outline into a [`Path`], scaling font units to staff
/// spaces and flipping the vertical axis.
pub(crate) struct OutlineToPath {
    pub(crate) path: Path,
    pub(crate) scale: f32,
}

impl OutlineToPath {
    fn point(&self, x: f32, y: f32) -> Point {
        Point::new(x * self.scale, -y * self.scale)
    }
}

impl OutlineBuilder for OutlineToPath {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.path.move_to(p.x, p.y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.path.line_to(p.x, p.y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let c = self.point(x1, y1);
        let p = self.point(x, y);
        self.path.quad_to(c.x, c.y, p.x, p.y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let c1 = self.point(x1, y1);
        let c2 = self.point(x2, y2);
        let p = self.point(x, y);
        self.path.cubic_to(c1.x, c1.y, c2.x, c2.y, p.x, p.y);
    }

    fn close(&mut self) {
        self.path.close();
    }
}

/// Locates the directory holding Otofu's font assets.
///
/// Assets are not vendored into the repository; `scripts/fetch-assets.sh`
/// downloads them into `assets/fonts`. The lookup order is the
/// [`ASSETS_DIR_ENV`] override, then `assets/fonts` beneath the current
/// directory, then beside the running executable, then in the `Resources`
/// directory of the macOS app bundle the executable sits in.
pub fn assets_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(ASSETS_DIR_ENV) {
        let dir = PathBuf::from(dir);
        if dir.is_dir() {
            return Some(dir);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("assets").join("fonts"));
    }
    if let Ok(exe) = std::env::current_exe() {
        candidates.extend(
            exe.ancestors()
                .skip(1)
                .take(4)
                .map(|dir| dir.join("assets").join("fonts")),
        );
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("../Resources/assets/fonts"));
        }
    }
    candidates.into_iter().find(|dir| dir.is_dir())
}

pub(crate) fn read(path: &FsPath) -> Result<Vec<u8>, FontError> {
    std::fs::read(path).map_err(|source| FontError::Io {
        path: path.to_owned(),
        source,
    })
}

fn read_to_string(path: &FsPath) -> Result<String, FontError> {
    std::fs::read_to_string(path).map_err(|source| FontError::Io {
        path: path.to_owned(),
        source,
    })
}
