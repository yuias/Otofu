//! Font-derived measurements used throughout engraving.
//!
//! Everything the engraver needs from a music font goes through here, so that
//! a missing glyph degrades into a sensible fallback instead of a panic and so
//! that the rest of the engine never touches font metadata directly.

use otofu_font::{SmuflFont, TextMetrics};
use otofu_model::{Accidental, NoteValue};

use crate::plan::{LineStyle, StaffStyle, points_to_cap_height};

/// Cached engraving thicknesses plus lookups into a SMuFL font.
pub struct Metrics<'a> {
    font: &'a SmuflFont,
    /// How wide and how deep written text sets, which layout needs before any
    /// backend has seen it.
    pub text: &'a dyn TextMetrics,
    pub staff_line: f32,
    pub stem: f32,
    pub beam: f32,
    pub beam_gap: f32,
    pub tie_thickness: f32,
    pub tuplet_bracket: f32,
    pub leger_line: f32,
    pub leger_extension: f32,
    pub hairpin: f32,
    /// Words dashes, octave lines and pedal lines each have a width of their
    /// own because a source states them apart from the hairpin; without one
    /// they take the source's smart-line width, and without that the
    /// engraver's own smart-line width. A glissando has no width of its own
    /// to state, so it always takes the smart-line width.
    pub dashes_line: f32,
    pub octave_line: f32,
    pub pedal_line: f32,
    pub glissando_line: f32,
    /// A line bracket takes the smart-line width as a glissando does.
    pub line_bracket: f32,
    /// A rehearsal mark's box takes the smart-line width too.
    pub rehearsal_box: f32,
    pub h_bar: f32,
    pub bracket: f32,
    pub sub_bracket: f32,
    pub thin_barline: f32,
    pub thick_barline: f32,
    pub barline_separation: f32,
    pub thin_thick_barline_separation: f32,
    pub repeat_dot_separation: f32,
    pub repeat_ending_line: f32,
    /// How large a grace note is drawn beside a full-sized one.
    pub grace_scale: f32,
    /// How large a cue note is drawn beside a full-sized one.
    pub cue_scale: f32,
    /// The cap height of text set at one point, in staff spaces, against the
    /// staff space the score's source sizes are converted at.
    pub point: f32,
}

/// Line thicknesses the reference engraver draws, in staff spaces, measured
/// from its PDFs: thinner stems and heavier ledger lines and barlines than
/// the music font's own defaults. They set much of how dark a page looks.
const STAFF_LINE: f32 = 0.125;
const STEM: f32 = 0.0833;
const LEGER_LINE: f32 = 0.1875;
const THIN_BARLINE: f32 = 0.1875;
/// How far a ledger line reaches past its notehead on each side: the
/// reference engraver's document setting, which with its wider noteheads
/// makes the 1.79-space ledger lines in its PDFs.
const LEGER_EXTENSION: f32 = 0.25;
/// How thick a slur or tie is at its middle: Finale's 6 EVPU between its
/// two control points, three quarters of which the apex shows (its PDFs
/// draw 0.19-0.20).
const CURVE_MIDPOINT: f32 = 0.1875;
/// Hairpin and smart-line widths for a source that states none: the medians
/// (also the modes) of the `wedge` and `ending` widths in the reference
/// engraver's exports, 0.957 and 0.8333 tenths. Smart lines are the words
/// dashes, octave lines and pedal lines.
const HAIRPIN: f32 = 0.0957;
const SMART_LINE: f32 = 0.0833;

/// The conventional reduction for a grace note, and this project's own value
/// for a source that states none: no reference to hand carries a grace note to
/// measure against.
const GRACE_SCALE: f32 = 0.6;

/// How large the reference engraver draws a cue note, measured in its PDFs and
/// its file's note-entry sizes. Its MusicXML states the cue size as the grace
/// size, so reading that would draw every cue note at the wrong one.
const CUE_SCALE: f32 = 0.75;

impl<'a> Metrics<'a> {
    pub fn new(font: &'a SmuflFont, text: &'a dyn TextMetrics) -> Self {
        Self::with_lines(font, text, &LineStyle::default())
    }

    /// Metrics whose line thicknesses are the ones `lines` sets, and the
    /// engraver's own where it sets none.
    pub fn with_lines(font: &'a SmuflFont, text: &'a dyn TextMetrics, lines: &LineStyle) -> Self {
        let defaults = font.engraving_defaults();
        // Finale's one smart-line width is exported as its `ending` type, so
        // octave and pedal lines share it with the dashes unless the source
        // states them; that they match is an assumption, as no source does.
        let smart = lines.smart_line.unwrap_or(SMART_LINE);
        Self {
            font,
            text,
            staff_line: lines.staff_line.unwrap_or(STAFF_LINE),
            stem: lines.stem.unwrap_or(STEM),
            beam: defaults.beam(),
            beam_gap: defaults.beam_gap(),
            tie_thickness: CURVE_MIDPOINT,
            tuplet_bracket: defaults.tuplet_bracket(),
            leger_line: lines.leger_line.unwrap_or(LEGER_LINE),
            leger_extension: LEGER_EXTENSION,
            hairpin: lines.hairpin.unwrap_or(HAIRPIN),
            dashes_line: lines.dashes.unwrap_or(smart),
            octave_line: lines.octave_line.unwrap_or(smart),
            pedal_line: lines.pedal.unwrap_or(smart),
            glissando_line: smart,
            line_bracket: smart,
            rehearsal_box: smart,
            h_bar: defaults.h_bar(),
            bracket: defaults.bracket(),
            sub_bracket: defaults.sub_bracket(),
            thin_barline: lines.thin_barline.unwrap_or(THIN_BARLINE),
            thick_barline: defaults.thick_barline(),
            barline_separation: defaults.barline_separation(),
            thin_thick_barline_separation: defaults.thin_thick_barline_separation(),
            repeat_dot_separation: defaults.repeat_dot_separation(),
            repeat_ending_line: defaults.repeat_ending_line(),
            grace_scale: GRACE_SCALE,
            cue_scale: CUE_SCALE,
            point: points_to_cap_height(1.0, StaffStyle::default().space_mm),
        }
    }

    /// These metrics with a point of text sized against a staff space of
    /// `space_mm`, the reference a source's point sizes are converted at.
    pub fn with_text_space(mut self, space_mm: f32) -> Self {
        self.point = points_to_cap_height(1.0, space_mm);
        self
    }

    /// These metrics with grace notes drawn at `size` of a full-sized note's,
    /// or at the engraver's own size where it is `None`.
    pub fn with_grace_size(mut self, size: Option<f32>) -> Self {
        self.grace_scale = size.unwrap_or(GRACE_SCALE);
        self
    }

    /// These metrics with cue notes drawn at `size` of a full-sized note's,
    /// or at the engraver's own size where it is `None`.
    pub fn with_cue_size(mut self, size: Option<f32>) -> Self {
        self.cue_scale = size.unwrap_or(CUE_SCALE);
        self
    }

    pub fn font(&self) -> &'a SmuflFont {
        self.font
    }

    /// Advance width of a glyph, falling back to a notehead-sized guess so an
    /// unusual glyph missing from the font cannot collapse the layout.
    pub fn width(&self, glyph: &str) -> f32 {
        self.font.advance_width(glyph).unwrap_or(1.18)
    }

    /// How far a sign's glyph takes room left and right of its origin.
    ///
    /// The advance alone is not enough: some arrowheads reach left of the
    /// origin or past the advance, into whatever stands beside the sign.
    pub fn accidental_sides(&self, glyph: &str) -> (f32, f32) {
        let (left, right) = self.horizontal_extent(glyph);
        ((-left).max(0.0), right.max(self.width(glyph)))
    }

    /// An attachment point converted to the engraver's downward `y` axis.
    pub fn anchor(&self, glyph: &str, anchor: &str) -> Option<(f32, f32)> {
        self.font.anchor(glyph, anchor).map(|[x, y]| (x, -y))
    }

    /// Horizontal extent of a glyph either side of its origin.
    ///
    /// The ink, not the advance width: a clef's shape is a good deal narrower
    /// than the room the engraver leaves after it.
    pub fn horizontal_extent(&self, glyph: &str) -> (f32, f32) {
        match self.font.bbox(glyph) {
            Some(bbox) => (bbox.sw[0], bbox.ne[0]),
            None => (0.0, self.width(glyph)),
        }
    }

    /// Vertical extent of a glyph above and below its origin, `y` down.
    pub fn vertical_extent(&self, glyph: &str) -> (f32, f32) {
        match self.font.bbox(glyph) {
            Some(bbox) => (-bbox.ne[1], -bbox.sw[1]),
            None => (-0.5, 0.5),
        }
    }
}

/// The SMuFL flag for `value`, or `None` when the value carries no flag.
pub fn flag_glyph(value: NoteValue, stem_up: bool) -> Option<&'static str> {
    const UP: [&str; 6] = [
        "flag8thUp",
        "flag16thUp",
        "flag32ndUp",
        "flag64thUp",
        "flag128thUp",
        "flag256thUp",
    ];
    const DOWN: [&str; 6] = [
        "flag8thDown",
        "flag16thDown",
        "flag32ndDown",
        "flag64thDown",
        "flag128thDown",
        "flag256thDown",
    ];
    let flags = value.flag_count();
    if flags == 0 {
        return None;
    }
    let index = usize::from(flags - 1);
    Some(if stem_up { UP[index] } else { DOWN[index] })
}

/// The SMuFL glyph for a time signature digit.
pub fn time_digit_glyph(digit: u8) -> &'static str {
    const DIGITS: [&str; 10] = [
        "timeSig0", "timeSig1", "timeSig2", "timeSig3", "timeSig4", "timeSig5", "timeSig6",
        "timeSig7", "timeSig8", "timeSig9",
    ];
    DIGITS[usize::from(digit.min(9))]
}

/// The accidental a key signature of `fifths` is built from.
pub fn tuplet_digit_glyph(digit: u8) -> &'static str {
    const DIGITS: [&str; 10] = [
        "tuplet0", "tuplet1", "tuplet2", "tuplet3", "tuplet4", "tuplet5", "tuplet6", "tuplet7",
        "tuplet8", "tuplet9",
    ];
    DIGITS[usize::from(digit.min(9))]
}

/// The accidental a key signature is built from.
pub fn key_accidental(fifths: i8) -> Accidental {
    if fifths < 0 {
        Accidental::Flat
    } else {
        Accidental::Sharp
    }
}
