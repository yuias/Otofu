//! Import tests over `.mxl` containers built in memory.

use std::io::Cursor;

use otofu_musicxml::{MusicXmlError, parse_mxl, parse_score};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const SCORE: &str = include_str!("fixtures/single_voice.musicxml");

/// A zip built from `(name, contents)` pairs, as `.mxl` bytes.
fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    for (name, contents) in entries {
        writer.start_file(*name, options).expect("start entry");
        std::io::Write::write_all(&mut writer, contents).expect("write entry");
    }
    writer.finish().expect("finish archive").into_inner()
}

fn container_xml(rootfile: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<container>
  <rootfiles>
    <rootfile full-path="{rootfile}" media-type="application/vnd.recordare.musicxml+xml"/>
  </rootfiles>
</container>"#
    )
}

#[test]
fn reads_a_container_named_by_container_xml() {
    let bytes = zip(&[
        (
            "META-INF/container.xml",
            container_xml("score.xml").as_bytes(),
        ),
        ("score.xml", SCORE.as_bytes()),
    ]);
    let from_mxl = parse_mxl(&bytes).expect("the container should be readable");
    let from_plain = parse_score(SCORE).expect("the plain fixture should be readable");
    assert_eq!(format!("{from_mxl:?}"), format!("{from_plain:?}"));
}

#[test]
fn reads_a_container_with_no_container_xml() {
    // Some writers skip `META-INF/container.xml`; the only score-shaped entry
    // is then taken instead.
    let bytes = zip(&[("score.musicxml", SCORE.as_bytes())]);
    let from_mxl = parse_mxl(&bytes).expect("the container should be readable");
    let from_plain = parse_score(SCORE).expect("the plain fixture should be readable");
    assert_eq!(format!("{from_mxl:?}"), format!("{from_plain:?}"));
}

#[test]
fn rejects_a_container_naming_a_rootfile_that_is_not_there() {
    let bytes = zip(&[(
        "META-INF/container.xml",
        container_xml("missing.xml").as_bytes(),
    )]);
    let error = parse_mxl(&bytes).expect_err("the named rootfile is not in the archive");
    assert!(matches!(error, MusicXmlError::Zip(_)));
}

#[test]
fn rejects_a_container_with_no_musicxml_entry_at_all() {
    let bytes = zip(&[("README.txt", b"not a score")]);
    let error = parse_mxl(&bytes).expect_err("nothing in the container is a score");
    assert!(matches!(error, MusicXmlError::MxlNoScore));
}
