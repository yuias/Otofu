//! Unwraps a compressed `.mxl` container down to the `score-partwise`
//! document inside, which [`parse_score`](crate::parse_score) reads the same
//! as any uncompressed file.

use std::io::{Cursor, Read};

use zip::ZipArchive;
use zip::result::ZipError;

use crate::error::MusicXmlError;
use crate::tree;

/// Finds the score inside an `.mxl` container and reads it as text.
///
/// `META-INF/container.xml` names the score's path when the container has
/// one; some writers omit it, so a `.musicxml` or `.xml` entry outside
/// `META-INF/` is taken instead.
pub(crate) fn score_text(bytes: &[u8]) -> Result<String, MusicXmlError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let path = match rootfile_path(&mut archive)? {
        Some(path) => path,
        None => first_score_entry(&archive).ok_or(MusicXmlError::MxlNoScore)?,
    };
    let mut entry = archive.by_name(&path)?;
    let mut raw = Vec::new();
    entry.read_to_end(&mut raw)?;
    decode_text(&raw)
}

/// The path `META-INF/container.xml` names, if the container has one and it
/// names a `<rootfile>`. `Ok(None)` where the container is absent, empty of
/// rootfiles, or malformed in a way that leaves nothing to trust; the caller
/// falls back to scanning entries.
fn rootfile_path<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<Option<String>, MusicXmlError> {
    let mut container = match archive.by_name("META-INF/container.xml") {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let mut text = String::new();
    container.read_to_string(&mut text)?;
    drop(container);
    let Ok(root) = tree::parse_document(&text) else {
        return Ok(None);
    };
    Ok(root
        .child("rootfiles")
        .and_then(|rootfiles| rootfiles.child("rootfile"))
        .and_then(|rootfile| rootfile.attribute("full-path"))
        .map(str::to_owned))
}

/// The first entry outside `META-INF/` named like a score, used when the
/// container does not point to one itself.
fn first_score_entry<R: Read + std::io::Seek>(archive: &ZipArchive<R>) -> Option<String> {
    archive
        .file_names()
        .find(|name| {
            !name.starts_with("META-INF/")
                && matches!(extension(name).as_deref(), Some("musicxml") | Some("xml"))
        })
        .map(str::to_owned)
}

/// A file name's extension, lower-cased, or nothing if it has none.
fn extension(name: &str) -> Option<String> {
    name.rsplit('.')
        .next()
        .filter(|ext| *ext != name)
        .map(str::to_ascii_lowercase)
}

/// Decodes an entry's bytes as text.
///
/// A byte order mark makes a UTF-16 file cheap to recognise and decode with
/// nothing beyond the standard library; anything else is read as UTF-8, which
/// is what MusicXML files are in practice.
fn decode_text(bytes: &[u8]) -> Result<String, MusicXmlError> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, u16::from_be_bytes);
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| MusicXmlError::MxlEncoding)
}

fn decode_utf16(bytes: &[u8], read: fn([u8; 2]) -> u16) -> Result<String, MusicXmlError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(MusicXmlError::MxlEncoding);
    }
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().copied().map(read).collect();
    String::from_utf16(&units).map_err(|_| MusicXmlError::MxlEncoding)
}
