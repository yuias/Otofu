//! Embedding a font as a PDF composite font.
//!
//! Every font goes into the file as a `/Type0` font with `/Identity-H`
//! encoding over a single descendant. Which descendant depends on the
//! outlines: CFF becomes a `/CIDFontType0` whose program is the bare `CFF `
//! table, and `glyf` a `/CIDFontType2` carrying the whole subsetted file.
//! Music fonts are always the former; a text font may be either, since the two
//! flavours are equally common outside music.

use std::collections::{BTreeMap, BTreeSet};

use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Finish, Name, Pdf, Rect, Str};
use subsetter::GlyphRemapper;

use crate::sfnt::cff_table;
use crate::{FontRefs, PdfError};

/// What a font is being embedded for, which decides how a viewer is told to
/// treat its character set.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// A music font, whose glyphs are outside the Adobe standard Latin set.
    Music,
    /// A text font, whose glyphs are ordinary writing.
    Text,
}

/// PDF glyph space is fixed at 1000 units per em, whatever the font uses.
const PDF_UNITS_PER_EM: f32 = 1000.0;

/// A font ready to be written into a document, with the glyphs a draw list uses
/// mapped to the character ids the content streams address them by.
pub(crate) struct EmbeddedFont {
    family: String,
    base_font: String,
    /// The font program that goes into `/FontFile3` or `/FontFile2`.
    program: Vec<u8>,
    /// Whether that program is a bare `CFF ` table rather than a whole file.
    cff: bool,
    purpose: Purpose,
    /// Original glyph index to the CID the embedded program addresses it by.
    cids: BTreeMap<u16, u16>,
    /// Advance widths in PDF glyph space, ordered by CID.
    widths: Vec<(u16, f32)>,
    /// What each CID spells, so that the text stays copyable and searchable.
    /// A string rather than a character because a ligature glyph stands for
    /// several. Empty for a music font, whose glyphs spell nothing.
    text: BTreeMap<u16, String>,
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
    /// Prepares a font file for embedding, keeping only `glyphs`.
    ///
    /// `text` says what each of those glyphs spells where that is known, which
    /// is what a `/ToUnicode` map needs; a music font has nothing to say there
    /// and passes an empty map.
    pub(crate) fn build(
        data: &[u8],
        family: &str,
        purpose: Purpose,
        glyphs: &BTreeSet<u16>,
        text: &BTreeMap<u16, String>,
    ) -> Result<Self, PdfError> {
        let family = family.to_owned();
        let ordered: Vec<u16> = glyphs.iter().copied().collect();
        let remapper = GlyphRemapper::new_from_glyphs_sorted(&ordered);
        let subset = subsetter::subset(data, 0, &remapper).map_err(|source| PdfError::Subset {
            family: family.clone(),
            source,
        })?;
        // A CFF-flavoured font is embedded as its bare outline table; anything
        // else keeps the whole file, which is what `/FontFile2` expects.
        let (program, cff) = match cff_table(&subset) {
            Some(table) => (table.to_vec(), true),
            None => (subset.to_vec(), false),
        };

        // Both the subsetted CFF's charset and a `glyf` subset's glyph order
        // are the identity over the remapped indices, so the remapped glyph
        // index doubles as the character id.
        let cids: BTreeMap<u16, u16> = ordered
            .iter()
            .filter_map(|glyph| remapper.get(*glyph).map(|cid| (*glyph, cid)))
            .collect();
        let text = text
            .iter()
            .filter_map(|(glyph, spelt)| Some((*cids.get(glyph)?, spelt.clone())))
            .collect();

        let face = ttf_parser::Face::parse(data, 0).map_err(|source| PdfError::Face {
            family: family.clone(),
            source,
        })?;
        let scale = PDF_UNITS_PER_EM / face.units_per_em() as f32;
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
            cff,
            purpose,
            cids,
            widths,
            text,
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

    /// The advance the font records for a glyph, in ems, which is what a PDF
    /// viewer moves the pen by unless it is told otherwise.
    pub(crate) fn natural_advance(&self, glyph: u16) -> f32 {
        let cid = self.cid_for(glyph);
        self.widths
            .iter()
            .find(|(other, _)| *other == cid)
            .map_or(0.0, |(_, width)| width / PDF_UNITS_PER_EM)
    }

    /// Writes the four objects this font consists of.
    pub(crate) fn write(&self, pdf: &mut Pdf, ids: &FontRefs) {
        let base_font = Name(self.base_font.as_bytes());

        let mut type0 = pdf.type0_font(ids.type0);
        type0
            .base_font(base_font)
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(ids.cid);
        if let Some(id) = ids.to_unicode {
            type0.to_unicode(id);
        }
        type0.finish();

        let mut cid = pdf.cid_font(ids.cid);
        cid.subtype(if self.cff {
            CidFontType::Type0
        } else {
            CidFontType::Type2
        })
        .base_font(base_font)
        .system_info(SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"Identity"),
            supplement: 0,
        })
        .font_descriptor(ids.descriptor)
        .default_width(0.0);
        if !self.cff {
            // `/CIDToGIDMap` does not apply to a CIDFontType0 — the CFF's own
            // charset carries the mapping — but a CIDFontType2 has to be told
            // that the subsetter left glyph order and character ids the same.
            cid.cid_to_gid_map_predefined(Name(b"Identity"));
        }
        let mut widths = cid.widths();
        for (first, run) in consecutive_runs(&self.widths) {
            widths.consecutive(first, run.iter().copied());
        }
        widths.finish();
        cid.finish();

        let mut descriptor = pdf.font_descriptor(ids.descriptor);
        descriptor
            .name(base_font)
            .flags(match self.purpose {
                Purpose::Music => FontFlags::SYMBOLIC,
                Purpose::Text => FontFlags::NON_SYMBOLIC,
            })
            .bbox(self.metrics.bbox)
            .italic_angle(0.0)
            .ascent(self.metrics.ascent)
            .descent(self.metrics.descent)
            .cap_height(self.metrics.cap_height)
            // The face exposes no stem width; this is the value font tools
            // assume for an upright regular weight.
            .stem_v(80.0);
        if self.cff {
            descriptor.font_file3(ids.file);
        } else {
            descriptor.font_file2(ids.file);
        }
        descriptor.finish();

        let mut stream = pdf.stream(ids.file, &self.program);
        if self.cff {
            stream.pair(Name(b"Subtype"), Name(b"CIDFontType0C"));
        }
        stream.finish();

        // Without this a viewer can show the text but neither search nor copy
        // it: `/Identity-H` says which glyph to draw and nothing about what it
        // spells.
        if let Some(id) = ids.to_unicode {
            let mut cmap = UnicodeCmap::new(
                Name(b"Identity-H"),
                SystemInfo {
                    registry: Str(b"Adobe"),
                    ordering: Str(b"Identity"),
                    supplement: 0,
                },
            );
            for (cid, spelt) in &self.text {
                cmap.pair_with_multiple(*cid, spelt.chars());
            }
            pdf.cmap(id, &cmap.finish());
        }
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
