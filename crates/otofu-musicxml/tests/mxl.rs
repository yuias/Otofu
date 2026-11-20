//! Tests over `.mxl` containers: built in memory to be read, and written to be
//! checked.

use std::io::{Cursor, Read};
use std::path::Path;

use otofu_format::SourceLayout;
use otofu_musicxml::{MusicXmlError, parse_mxl, parse_score, write_mxl, write_score};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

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

#[test]
fn an_mxl_export_reads_as_the_same_score() {
    let score = parse_score(SCORE).expect("the plain fixture should be readable");
    let layout = SourceLayout::default();
    let from_mxl = parse_mxl(&write_mxl(&score, &layout)).expect("the export should be readable");
    let from_text =
        parse_score(&write_score(&score, &layout)).expect("the text export should be readable");
    assert_eq!(from_mxl, from_text);
    assert_eq!(from_mxl, score);
}

#[test]
fn the_mxl_container_names_its_score() {
    let score = parse_score(SCORE).expect("the plain fixture should be readable");
    let layout = SourceLayout::default();
    let bytes = write_mxl(&score, &layout);
    assert_eq!(bytes, write_mxl(&score, &layout), "two writes differ");

    // The directory `scripts/validate-musicxml.sh` is run over for every export.
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .expect("the target directory has a parent")
        .join("round-trip");
    std::fs::create_dir_all(&directory).expect("create the export directory");
    std::fs::write(directory.join("the_mxl_container.mxl"), &bytes).expect("write the archive");

    let mut archive = ZipArchive::new(Cursor::new(bytes)).expect("the export is a zip archive");
    let names: Vec<_> = archive.file_names().map(str::to_owned).collect();
    assert_eq!(
        names,
        ["mimetype", "META-INF/container.xml", "score.musicxml"]
    );

    let mut mimetype = archive.by_name("mimetype").expect("mimetype is present");
    assert_eq!(mimetype.compression(), CompressionMethod::Stored);
    assert!(mimetype.extra_data().is_none_or(<[u8]>::is_empty));
    let mut content = Vec::new();
    mimetype.read_to_end(&mut content).expect("read mimetype");
    drop(mimetype);
    assert_eq!(content, b"application/vnd.recordare.musicxml");
    assert_eq!(content.len(), 34);

    let mut container = String::new();
    archive
        .by_name("META-INF/container.xml")
        .expect("container.xml is present")
        .read_to_string(&mut container)
        .expect("read container.xml");
    assert!(
        container.contains(
            r#"<rootfile full-path="score.musicxml" media-type="application/vnd.recordare.musicxml+xml"/>"#
        ),
        "{container}"
    );
}
