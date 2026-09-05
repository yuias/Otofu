//! Minimal sfnt table lookup.
//!
//! `/FontFile3` with `/Subtype /CIDFontType0C` expects the bare `CFF ` table,
//! not the OpenType container it usually sits in, so both the original font and
//! a subset of it have to be unwrapped. This is done by hand rather than
//! through `ttf-parser` because a PDF-oriented subset is deliberately stripped
//! of tables a general font parser insists on.

/// Returns the contents of the `CFF ` table of an sfnt file, if it has one.
///
/// A font that lacks it has TrueType outlines (or is a font collection, which
/// this does not unwrap) and must not be embedded as a `CIDFontType0`.
pub(crate) fn cff_table(data: &[u8]) -> Option<&[u8]> {
    table(data, b"CFF ")
}

fn table<'a>(data: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    // sfnt header: version, table count, then three fields only used for
    // binary search, followed by 16-byte table records.
    let count = u16::from_be_bytes(data.get(4..6)?.try_into().ok()?) as usize;
    for index in 0..count {
        let record = data.get(12 + index * 16..12 + (index + 1) * 16)?;
        if &record[0..4] != tag {
            continue;
        }
        let offset = u32::from_be_bytes(record[8..12].try_into().ok()?) as usize;
        let length = u32::from_be_bytes(record[12..16].try_into().ok()?) as usize;
        return data.get(offset..offset.checked_add(length)?);
    }
    None
}
