//! Unwraps a `.musx` container down to the EnigmaXML text inside.
//!
//! The file is a zip archive. Its `score.dat` entry is gzip data XORed with a
//! keystream, so reading it is: unzip, undo the XOR, gunzip, decode UTF-8.

use std::io::{Cursor, Read};

use flate2::read::GzDecoder;
use zip::ZipArchive;
use zip::result::ZipError;

use crate::MusxError;

/// Keystream generator: a 32-bit linear congruential generator that restarts
/// from `SEED` at the start of every `BLOCK`-byte block of the entry.
const SEED: u32 = 0x2800_6D45;
const MULTIPLIER: u32 = 0x41C6_4E6D;
const INCREMENT: u32 = 0x3039;
const BLOCK: usize = 0x2_0000;

/// XORs `data` with the keystream. The transform is its own inverse, so it
/// scrambles as well as descrambles.
fn descramble(data: &mut [u8]) {
    let mut state = SEED;
    for (index, byte) in data.iter_mut().enumerate() {
        if index % BLOCK == 0 {
            state = SEED;
        }
        state = state.wrapping_mul(MULTIPLIER).wrapping_add(INCREMENT);
        // The high 16 bits, folded so that the value 0xFFFF maps like 0x00FF
        // does: `x + x / 255` truncated to a byte.
        let high = state >> 16;
        *byte ^= (high + high / 255) as u8;
    }
}

/// The EnigmaXML text of a `.musx` file.
pub(crate) fn score_text(bytes: &[u8]) -> Result<String, MusxError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| MusxError::NotMusx("not a zip archive".into()))?;
    let mut raw = Vec::new();
    match archive.by_name("score.dat") {
        Ok(mut entry) => {
            entry
                .read_to_end(&mut raw)
                .map_err(|error| MusxError::NotMusx(format!("score.dat is unreadable: {error}")))?;
        }
        Err(ZipError::FileNotFound) => return Err(MusxError::NotMusx("no score.dat".into())),
        Err(error) => {
            return Err(MusxError::NotMusx(format!(
                "score.dat is unreadable: {error}"
            )));
        }
    }
    descramble(&mut raw);
    let mut xml = Vec::new();
    GzDecoder::new(raw.as_slice())
        .read_to_end(&mut xml)
        .map_err(|error| MusxError::NotMusx(format!("score.dat does not gunzip: {error}")))?;
    String::from_utf8(xml).map_err(|_| MusxError::Encoding)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;
    use std::path::Path;

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;
    use crate::read_musx;

    /// A container holding `xml` as `score.dat`, built the way a reader undoes it.
    fn container(xml: &str) -> Vec<u8> {
        let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
        gzip.write_all(xml.as_bytes()).unwrap();
        let mut scrambled = gzip.finish().unwrap();
        descramble(&mut scrambled);
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("score.dat", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&scrambled).unwrap();
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn container_a_musx_built_in_memory_reads_as_its_enigma() {
        let xml = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/notes.enigmaxml"),
        )
        .unwrap();
        let from_enigma = crate::read_enigma(&xml).unwrap();
        let from_container = read_musx(&container(&xml)).unwrap();
        assert_eq!(from_container.score, from_enigma.score);
        assert_eq!(from_container.layout, from_enigma.layout);
    }

    #[test]
    fn container_bytes_that_are_not_a_musx_are_refused() {
        let text = read_musx(b"<finale/>").unwrap_err();
        assert!(matches!(&text, MusxError::NotMusx(why) if why == "not a zip archive"));

        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("other.dat", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"x").unwrap();
        let without = zip.finish().unwrap().into_inner();
        let error = read_musx(&without).unwrap_err();
        assert!(matches!(&error, MusxError::NotMusx(why) if why == "no score.dat"));
    }

    #[test]
    fn container_a_score_that_does_not_gunzip_is_refused() {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("score.dat", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"plain bytes, not gzip").unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        let error = read_musx(&bytes).unwrap_err();
        assert!(matches!(&error, MusxError::NotMusx(_)));
    }

    #[test]
    fn container_the_keystream_restarts_every_block() {
        let mut data = vec![0u8; BLOCK + 8];
        descramble(&mut data);
        assert_eq!(data[..8], data[BLOCK..]);
        assert_ne!(data[..8], data[8..16]);
    }
}
