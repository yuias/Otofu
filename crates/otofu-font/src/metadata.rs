//! Deserialization of a SMuFL font metadata file (`bravura_metadata.json` and friends).
//!
//! Every length in this module is expressed in staff spaces, as the SMuFL
//! specification requires, and the vertical axis points up.

use rustc_hash::FxHashMap;
use serde::Deserialize;

/// A point in staff spaces, `y` pointing up (SMuFL convention).
pub type Point = [f32; 2];

/// Recommended line thicknesses and distances for a font, in staff spaces.
///
/// SMuFL leaves every field optional, so a font may omit any of them; the
/// accessor methods below supply the specification's recommended value instead
/// of making every caller handle the absence.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EngravingDefaults {
    pub staff_line_thickness: Option<f32>,
    pub stem_thickness: Option<f32>,
    pub beam_thickness: Option<f32>,
    pub beam_spacing: Option<f32>,
    pub leger_line_thickness: Option<f32>,
    pub leger_line_extension: Option<f32>,
    pub thin_barline_thickness: Option<f32>,
    pub thick_barline_thickness: Option<f32>,
    pub barline_separation: Option<f32>,
    pub thin_thick_barline_separation: Option<f32>,
    pub repeat_barline_dot_separation: Option<f32>,
    pub repeat_ending_line_thickness: Option<f32>,
    pub slur_endpoint_thickness: Option<f32>,
    pub slur_midpoint_thickness: Option<f32>,
    pub tie_endpoint_thickness: Option<f32>,
    pub tie_midpoint_thickness: Option<f32>,
    pub bracket_thickness: Option<f32>,
    pub sub_bracket_thickness: Option<f32>,
    pub hairpin_thickness: Option<f32>,
    pub tuplet_bracket_thickness: Option<f32>,
    pub h_bar_thickness: Option<f32>,
    pub text_font_family: Vec<String>,
}

impl EngravingDefaults {
    /// Returns `value` if the font specifies it, otherwise the engraving
    /// convention recommended by the SMuFL specification.
    fn get(value: Option<f32>, fallback: f32) -> f32 {
        value
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(fallback)
    }

    pub fn staff_line(&self) -> f32 {
        Self::get(self.staff_line_thickness, 0.13)
    }

    pub fn stem(&self) -> f32 {
        Self::get(self.stem_thickness, 0.12)
    }

    pub fn beam(&self) -> f32 {
        Self::get(self.beam_thickness, 0.5)
    }

    /// Thickness of the bracket enclosing a tuplet.
    pub fn tuplet_bracket(&self) -> f32 {
        Self::get(self.tuplet_bracket_thickness, 0.16)
    }

    /// Thickness of the bar drawn between the serifs of a multi-measure rest.
    pub fn h_bar(&self) -> f32 {
        Self::get(self.h_bar_thickness, 1.0)
    }

    /// Thickness of a tie or slur at its widest point.
    pub fn tie_midpoint(&self) -> f32 {
        Self::get(self.tie_midpoint_thickness, 0.22)
    }

    /// Vertical gap between two adjacent beams.
    pub fn beam_gap(&self) -> f32 {
        Self::get(self.beam_spacing, 0.25)
    }

    pub fn leger_line(&self) -> f32 {
        Self::get(self.leger_line_thickness, 0.16)
    }

    /// How far a leger line sticks out past the notehead on each side.
    pub fn leger_line_extension(&self) -> f32 {
        Self::get(self.leger_line_extension, 0.4)
    }

    pub fn thin_barline(&self) -> f32 {
        Self::get(self.thin_barline_thickness, 0.16)
    }

    pub fn thick_barline(&self) -> f32 {
        Self::get(self.thick_barline_thickness, 0.5)
    }

    /// Thickness of the lines of a hairpin.
    pub fn hairpin(&self) -> f32 {
        Self::get(self.hairpin_thickness, 0.16)
    }

    /// Thickness of the vertical line of a bracket joining a family of parts.
    pub fn bracket(&self) -> f32 {
        Self::get(self.bracket_thickness, 0.5)
    }

    /// The same for the thinner line of a sub-group, such as divided strings.
    pub fn sub_bracket(&self) -> f32 {
        Self::get(self.sub_bracket_thickness, 0.16)
    }

    /// Distance between the two lines of a double barline.
    pub fn barline_separation(&self) -> f32 {
        Self::get(self.barline_separation, 0.4)
    }

    /// Distance between the thin and thick lines of a final or repeat barline.
    pub fn thin_thick_barline_separation(&self) -> f32 {
        Self::get(self.thin_thick_barline_separation, 0.4)
    }

    /// Distance between a repeat barline's dots and the line beside them.
    pub fn repeat_dot_separation(&self) -> f32 {
        Self::get(self.repeat_barline_dot_separation, 0.16)
    }

    /// Thickness of the bracket over a first- or second-time bar.
    pub fn repeat_ending_line(&self) -> f32 {
        Self::get(self.repeat_ending_line_thickness, 0.16)
    }
}

/// The bounding box of a glyph, in staff spaces relative to the glyph origin.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct GlyphBBox {
    #[serde(rename = "bBoxNE")]
    pub ne: Point,
    #[serde(rename = "bBoxSW")]
    pub sw: Point,
}

impl GlyphBBox {
    pub fn width(&self) -> f32 {
        self.ne[0] - self.sw[0]
    }

    pub fn height(&self) -> f32 {
        self.ne[1] - self.sw[1]
    }
}

/// A font version, which real metadata files write either as a string or as a
/// bare JSON number despite the specification asking for a string.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FontVersion {
    Text(String),
    Number(f64),
}

impl Default for FontVersion {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

impl std::fmt::Display for FontVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => f.write_str(text),
            Self::Number(value) => write!(f, "{value}"),
        }
    }
}

/// Raw contents of a SMuFL font metadata file.
///
/// Only the parts Otofu consumes are modelled; unknown members are ignored so
/// that metadata from any SMuFL-compliant font parses.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FontMetadata {
    pub font_name: String,
    pub font_version: FontVersion,
    pub engraving_defaults: EngravingDefaults,
    pub glyph_advance_widths: FxHashMap<String, f32>,
    pub glyph_b_boxes: FxHashMap<String, GlyphBBox>,
    /// Attachment points such as `stemUpSE`, keyed by glyph name then anchor name.
    pub glyphs_with_anchors: FxHashMap<String, FxHashMap<String, Point>>,
}
