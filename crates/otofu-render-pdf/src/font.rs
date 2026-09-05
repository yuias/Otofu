//! Embedding a SMuFL font as a PDF composite font.
//!
//! Music fonts are CFF-flavoured OpenType, so they go into the file as a
//! `/Type0` font with `/Identity-H` encoding over a single `/CIDFontType0`
//! descendant whose program is the bare `CFF ` table.

use std::collections::{BTreeMap, BTreeSet};

use otofu_font::SmuflFont;
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo};
use pdf_writer::{Finish, Name, Pdf, Rect, Str};
use subsetter::GlyphRemapper;

use crate::sfnt::cff_table;
use crate::{FontRefs, PdfError};

/// PDF glyph space is fixed at 1000 units per em, whatever the font uses.
const PDF_UNITS_PER_EM: f32 = 1000.0;

/// A font ready to be written into a document, with the glyphs a draw list uses
/// mapped to the character ids the content streams address them by.
pub(crate) struct EmbeddedFont {
    family: String,
    base_font: String,
    /// The bare `CFF ` table that goes into `/FontFile3`.
    program: Vec<u8>,
    /// Original glyph index to the CID the embedded program addresses it by.
    cids: BTreeMap<u16, u16>,
    /// Advance widths in PDF glyph space, ordered by CID.
    widths: Vec<(u16, f32)>,
    metrics: Metrics,
}

/// The parts of `/FontDescriptor` taken from the face, in PDF glyph space.
struct Metrics {
    bbox: Rect,
    ascent: f32,
    descent: f32,
    cap_height: f32,
}

impl EmbeddedFont {
    /// Prepares `font` for embedding, keeping only `glyphs`.
    pub(crate) fn build(font: &SmuflFont, glyphs: &BTreeSet<u16>) -> Result<Self, PdfError> {
        let family = font.family().to_owned();
        // Checked before subsetting so that a TrueType-flavoured font is
        // rejected with a message about embedding rather than about subsetting.
        if cff_table(font.data()).is_none() {
            return Err(PdfError::NotCffFlavoured(family.clone()));
        }

        let ordered: Vec<u16> = glyphs.iter().copied().collect();
        let remapper = GlyphRemapper::new_from_glyphs_sorted(&ordered);
        let subset =
            subsetter::subset(font.data(), 0, &remapper).map_err(|source| PdfError::Subset {
                family: family.clone(),
                source,
            })?;
        let program = cff_table(&subset)
            .ok_or_else(|| PdfError::NotCffFlavoured(family.clone()))?
            .to_vec();

        // The subsetter always emits a CID-keyed CFF with an identity charset,
        // so the remapped glyph index doubles as the character id.
        let cids: BTreeMap<u16, u16> = ordered
            .iter()
            .filter_map(|glyph| remapper.get(*glyph).map(|cid| (*glyph, cid)))
            .collect();

        let face = font.face();
        let scale = PDF_UNITS_PER_EM / font.units_per_em();
        let widths = remapper
            .remapped_gids()
            .enumerate()
            .map(|(cid, glyph)| {
                let advance = face
                    .glyph_hor_advance(ttf_parser::GlyphId(glyph))
                    .unwrap_or(0);
                (cid as u16, advance as f32 * scale)
            })
            .collect();

        let box_ = face.global_bounding_box();
        let metrics = Metrics {
            bbox: Rect::new(
                box_.x_min as f32 * scale,
                box_.y_min as f32 * scale,
                box_.x_max as f32 * scale,
                box_.y_max as f32 * scale,
            ),
            ascent: face.ascender() as f32 * scale,
            descent: face.descender() as f32 * scale,
            cap_height: face.capital_height().unwrap_or(face.ascender()) as f32 * scale,
        };

        Ok(Self {
            base_font: format!("{}+{}", subset_tag(&ordered), sanitize(&family)),
            family,
            program,
            cids,
            widths,
            metrics,
        })
    }

    pub(crate) fn family(&self) -> &str {
        &self.family
    }

    /// The character id a content stream must show to get `glyph`.
    ///
    /// Unknown glyphs fall back to `.notdef`, which is never absent.
    pub(crate) fn cid_for(&self, glyph: u16) -> u16 {
        self.cids.get(&glyph).copied().unwrap_or(0)
    }

    /// Writes the four objects this font consists of.
    pub(crate) fn write(&self, pdf: &mut Pdf, ids: &FontRefs) {
        let base_font = Name(self.base_font.as_bytes());

        pdf.type0_font(ids.type0)
            .base_font(base_font)
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(ids.cid);

        let mut cid = pdf.cid_font(ids.cid);
        cid.subtype(CidFontType::Type0)
            .base_font(base_font)
            // `/CIDToGIDMap` does not apply to CIDFontType0; the CFF's own
            // charset carries the mapping, and the subsetter makes it the
            // identity.
            .system_info(SystemInfo {
                registry: Str(b"Adobe"),
                ordering: Str(b"Identity"),
                supplement: 0,
            })
            .font_descriptor(ids.descriptor)
            .default_width(0.0);
        let mut widths = cid.widths();
        for (first, run) in consecutive_runs(&self.widths) {
            widths.consecutive(first, run.iter().copied());
        }
        widths.finish();
        cid.finish();

        pdf.font_descriptor(ids.descriptor)
            .name(base_font)
            // A music font covers none of the Adobe standard Latin set.
            .flags(FontFlags::SYMBOLIC)
            .bbox(self.metrics.bbox)
            .italic_angle(0.0)
            .ascent(self.metrics.ascent)
            .descent(self.metrics.descent)
            .cap_height(self.metrics.cap_height)
            // The face exposes no stem width; this is the value font tools
            // assume for an upright regular weight.
            .stem_v(80.0)
            .font_file3(ids.file);

        pdf.stream(ids.file, &self.program)
            .pair(Name(b"Subtype"), Name(b"CIDFontType0C"));
    }
}

/// Groups `(cid, width)` pairs, sorted by cid, into runs of consecutive cids so
/// that `/W` stays compact.
fn consecutive_runs(widths: &[(u16, f32)]) -> Vec<(u16, Vec<f32>)> {
    let mut runs: Vec<(u16, Vec<f32>)> = Vec::new();
    for (cid, width) in widths {
        match runs.last_mut() {
            Some((first, run)) if *first as usize + run.len() == *cid as usize => run.push(*width),
            _ => runs.push((*cid, vec![*width])),
        }
    }
    runs
}

/// Builds the six-letter tag that marks a `/BaseFont` name as a subset.
///
/// Two different subsets of the same font must not share a tag, so it is
/// derived from the glyph set; deriving rather than counting also keeps the
/// output byte-for-byte reproducible.
fn subset_tag(glyphs: &[u16]) -> String {
    // FNV-1a, chosen only because it is short and needs no dependency.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for glyph in glyphs {
        for byte in glyph.to_be_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    (0..6)
        .map(|index| {
            let letter = (hash >> (index * 5)) % 26;
            (b'A' + letter as u8) as char
        })
        .collect()
}

/// Reduces a family name to characters that are safe in a PDF name object.
fn sanitize(family: &str) -> String {
    family
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}
