//! `otofu export` writes a score in another program's format and reads back as
//! the score it was given.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const FIXTURE: &str = "../otofu-musicxml/tests/fixtures/single_voice.musicxml";

fn otofu(args: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args(args)
        .output()
        .expect("the binary must run")
}

/// The score a file holds, read through the registry as the binary does.
fn read_score(path: &Path) -> otofu_model::Score {
    let bytes = std::fs::read(path).expect("the file must exist");
    otofu_formats::reader("musicxml")
        .expect("this build reads MusicXML")
        .read(&bytes)
        .expect("the file must read")
        .score
}

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("otofu-export-{name}"))
}

/// Saves the fixture as a document and returns the document's path.
fn saved_fixture(name: &str) -> PathBuf {
    let document = scratch(&format!("{name}.otofu"));
    let output = otofu(&[
        Path::new("save"),
        Path::new(FIXTURE),
        Path::new("-o"),
        &document,
    ]);
    assert!(output.status.success(), "save refused the fixture");
    document
}

#[test]
fn export_writes_a_document_as_musicxml_that_reads_back() {
    let document = saved_fixture("document");
    let exported = scratch("document.musicxml");
    let output = otofu(&[Path::new("export"), &document, Path::new("-o"), &exported]);
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("measures)"));

    let saved = otofu_document::Document::from_json(
        &otofu_document::Document::file_text(
            &std::fs::read(&document).expect("save wrote the document"),
        )
        .expect("a document file"),
    )
    .expect("the document must open");
    let read = read_score(&exported);
    assert_eq!(read, saved.score);
    let _ = std::fs::remove_file(&document);
    let _ = std::fs::remove_file(&exported);
}

#[test]
fn export_writes_mxl() {
    let document = saved_fixture("mxl");
    let exported = scratch("mxl.mxl");
    let output = otofu(&[Path::new("export"), &document, Path::new("-o"), &exported]);
    assert!(output.status.success(), "{output:?}");

    let bytes = std::fs::read(&exported).expect("export wrote nothing");
    assert!(bytes.starts_with(b"PK\x03\x04"), "not a zip archive");
    let saved = otofu_document::Document::from_json(
        &otofu_document::Document::file_text(
            &std::fs::read(&document).expect("save wrote the document"),
        )
        .expect("a document file"),
    )
    .expect("the document must open");
    let read = read_score(&exported);
    assert_eq!(read, saved.score);
    let _ = std::fs::remove_file(&document);
    let _ = std::fs::remove_file(&exported);
}

#[test]
fn export_reads_musicxml_directly() {
    let exported = scratch("direct.musicxml");
    let output = otofu(&[
        Path::new("export"),
        Path::new(FIXTURE),
        Path::new("-o"),
        &exported,
    ]);
    assert!(output.status.success(), "{output:?}");

    let source = read_score(Path::new(FIXTURE));
    let read = read_score(&exported);
    assert_eq!(read, source);
    let _ = std::fs::remove_file(&exported);
}

#[test]
fn export_refuses_otofu_and_unwritable_extensions() {
    let document = scratch("refused.otofu");
    let output = otofu(&[
        Path::new("export"),
        Path::new(FIXTURE),
        Path::new("-o"),
        &document,
    ]);
    assert!(!output.status.success(), "export wrote .otofu");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("otofu save"), "stderr: {stderr}");
    assert!(!document.exists(), "a refused export left a file");

    let output = otofu(&[
        Path::new("export"),
        Path::new(FIXTURE),
        Path::new("-o"),
        &scratch("refused.pdf"),
    ]);
    assert!(!output.status.success(), "export wrote .pdf");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(".pdf"), "stderr: {stderr}");
    assert!(stderr.contains(".musicxml"), "stderr: {stderr}");
    assert!(stderr.contains(".mxl"), "stderr: {stderr}");
}

#[test]
fn export_applies_a_layout_flag_to_a_document() {
    let document = saved_fixture("paper");
    let exported = scratch("paper.musicxml");
    let output = otofu(&[
        Path::new("export"),
        &document,
        Path::new("-o"),
        &exported,
        Path::new("--paper"),
        Path::new("a5"),
    ]);
    assert!(output.status.success(), "{output:?}");

    let inspected = otofu(&[Path::new("inspect"), &exported]);
    assert!(
        String::from_utf8_lossy(&inspected.stdout).contains("page     148.0 x 210.0 mm"),
        "{inspected:?}"
    );
    let _ = std::fs::remove_file(&document);
    let _ = std::fs::remove_file(&exported);
}

#[test]
fn export_writes_one_part_alone() {
    let source = Path::new("../otofu-musicxml/tests/fixtures/part_groups.musicxml");
    let exported = scratch("part.musicxml");
    let output = otofu(&[
        Path::new("export"),
        source,
        Path::new("--part"),
        Path::new("P3"),
        Path::new("-o"),
        &exported,
    ]);
    assert!(output.status.success(), "{output:?}");

    let inspected = otofu(&[Path::new("inspect"), &exported]);
    let stdout = String::from_utf8_lossy(&inspected.stdout);
    let parts: Vec<&str> = stdout
        .lines()
        .filter(|line| line.starts_with("part "))
        .collect();
    assert_eq!(parts.len(), 1, "{stdout}");
    assert!(
        parts[0].contains("P3") && parts[0].contains("Harp"),
        "{stdout}"
    );

    let refused = scratch("refused-part.musicxml");
    let output = otofu(&[
        Path::new("export"),
        source,
        Path::new("--part"),
        Path::new("P9"),
        Path::new("-o"),
        &refused,
    ]);
    assert!(
        !output.status.success(),
        "export took a part that is not there"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("P1, P2, P3, P4, P5"), "stderr: {stderr}");
    assert!(!refused.exists(), "a refused export left a file");
    let _ = std::fs::remove_file(&exported);
}
