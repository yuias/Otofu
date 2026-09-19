//! Import tests over a file's raw bytes, whatever encoding or container they
//! arrive in.

use std::io::Cursor;

use otofu_musicxml::{MusicXmlError, parse_bytes, parse_score};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const SCORE: &str = include_str!("fixtures/single_voice.musicxml");

fn utf16(text: &str, bom: [u8; 2], unit: fn(u16) -> [u8; 2]) -> Vec<u8> {
    let mut bytes = bom.to_vec();
    for code in text.encode_utf16() {
        bytes.extend(unit(code));
    }
    bytes
}

fn same_as_plain(bytes: &[u8]) {
    let from_bytes = parse_bytes(bytes).expect("the bytes should be readable");
    let from_plain = parse_score(SCORE).expect("the plain fixture should be readable");
    assert_eq!(format!("{from_bytes:?}"), format!("{from_plain:?}"));
}

#[test]
fn reads_utf8_text() {
    same_as_plain(SCORE.as_bytes());
}

#[test]
fn reads_utf16_text_in_either_byte_order() {
    // Finale writes some plain `.musicxml` files as UTF-16 with a byte order
    // mark, in both byte orders.
    same_as_plain(&utf16(SCORE, [0xFF, 0xFE], u16::to_le_bytes));
    same_as_plain(&utf16(SCORE, [0xFE, 0xFF], u16::to_be_bytes));
}

#[test]
fn reads_a_compressed_container() {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("score.musicxml", SimpleFileOptions::default())
        .expect("start entry");
    std::io::Write::write_all(&mut writer, SCORE.as_bytes()).expect("write entry");
    same_as_plain(&writer.finish().expect("finish archive").into_inner());
}

#[test]
fn rejects_bytes_that_are_not_text() {
    let error = parse_bytes(&[0x3C, 0xFF, 0xFF, 0x3E]).expect_err("not UTF-8");
    assert!(matches!(error, MusicXmlError::Encoding));
}
