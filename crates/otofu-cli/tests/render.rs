//! `otofu render` engraves a saved document as it would the file the document
//! was saved from.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use otofu_document::VERSION;

/// A Letter-size score with its own staff size, margins and system distance,
/// so that the document's settings differ from Otofu's defaults.
const LETTER_SCORE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <defaults>
    <scaling><millimeters>6.35</millimeters><tenths>40</tenths></scaling>
    <page-layout>
      <page-height>1760</page-height>
      <page-width>1360</page-width>
      <page-margins type="both">
        <left-margin>80</left-margin>
        <right-margin>80</right-margin>
        <top-margin>80</top-margin>
        <bottom-margin>80</bottom-margin>
      </page-margins>
    </page-layout>
    <system-layout><system-distance>110</system-distance></system-layout>
  </defaults>
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1"><measure number="1">
    <attributes><divisions>1</divisions></attributes>
    <note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration></note>
  </measure></part>
</score-partwise>"#;

fn otofu(args: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args(args)
        .output()
        .expect("the binary must run")
}

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("otofu-render-{name}"))
}

/// Writes the Letter score and a document saved from it; returns both paths.
fn score_and_document(name: &str) -> (PathBuf, PathBuf) {
    let score = scratch(&format!("{name}.musicxml"));
    let document = scratch(&format!("{name}.otofu"));
    std::fs::write(&score, LETTER_SCORE).unwrap();
    let out = otofu(&[Path::new("save"), &score, Path::new("-o"), &document]);
    assert!(out.status.success(), "save refused the score");
    (score, document)
}

fn render(input: &Path, output: &Path, flags: &[&str]) -> Output {
    let flags: Vec<&Path> = flags.iter().map(Path::new).collect();
    let mut args = vec![Path::new("render"), input, Path::new("-o"), output];
    args.extend(flags);
    let out = otofu(&args);
    assert!(
        out.status.success(),
        "render failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn have_assets() -> bool {
    let found = otofu_font::assets_dir().is_some();
    if !found {
        eprintln!("skipping: no font assets; run scripts/fetch-assets.sh");
    }
    found
}

#[test]
fn a_document_renders_as_the_file_it_was_saved_from() {
    if !have_assets() {
        return;
    }
    let (score, document) = score_and_document("parity");
    let from_score = scratch("parity-score.pdf");
    let from_document = scratch("parity-document.pdf");
    render(&score, &from_score, &[]);
    render(&document, &from_document, &[]);
    assert_eq!(
        std::fs::read(&from_score).unwrap(),
        std::fs::read(&from_document).unwrap()
    );
    for path in [score, document, from_score, from_document] {
        let _ = std::fs::remove_file(path);
    }
}

/// A flag changes the document's setting it names and nothing else, which is
/// what the same flag does to the settings read from a file.
#[test]
fn layout_flags_apply_on_top_of_a_document_as_on_a_file() {
    if !have_assets() {
        return;
    }
    let (score, document) = score_and_document("flags");
    let from_score = scratch("flags-score.pdf");
    let from_document = scratch("flags-document.pdf");
    let flags = ["--paper", "a5", "--staff-size", "1.5", "--justify-last"];
    render(&score, &from_score, &flags);
    render(&document, &from_document, &flags);
    assert_eq!(
        std::fs::read(&from_score).unwrap(),
        std::fs::read(&from_document).unwrap()
    );
    for path in [score, document, from_score, from_document] {
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn render_warns_about_a_newer_document() {
    if !have_assets() {
        return;
    }
    let (score, document) = score_and_document("newer");
    let newer = scratch("newer-doc.otofu");
    let pdf = scratch("newer.pdf");
    let mut value: serde_json::Value = serde_json::from_str(
        &otofu_document::Document::file_text(&std::fs::read(&document).unwrap()).unwrap(),
    )
    .unwrap();
    value["version"] = (VERSION + 1).into();
    std::fs::write(&newer, value.to_string()).unwrap();

    let out = render(&newer, &pdf, &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("newer than this build's"),
        "no warning in stderr: {stderr}"
    );
    for path in [score, document, newer, pdf] {
        let _ = std::fs::remove_file(path);
    }
}

/// The fixture lists five parts but holds music for only the first; the rest
/// have no staff in the score.
#[test]
fn a_part_list_longer_than_the_parts_present_still_renders() {
    if !have_assets() {
        return;
    }
    let score = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures/part_groups.musicxml");
    let pdf = scratch("part-groups.pdf");
    render(&score, &pdf, &[]);
    assert!(std::fs::metadata(&pdf).unwrap().len() > 0);
    let _ = std::fs::remove_file(pdf);
}

/// How tall the box round the rehearsal mark `text` is drawn, in staff spaces.
fn rehearsal_box_height(name: &str, text: &str) -> f32 {
    let score = scratch(&format!("{name}.musicxml"));
    let svg = scratch(&format!("{name}.svg"));
    let mark = format!(
        "<direction placement=\"above\"><direction-type><rehearsal enclosure=\"rectangle\">\
         {text}</rehearsal></direction-type></direction><note>"
    );
    std::fs::write(&score, LETTER_SCORE.replace("<note>", &mark)).unwrap();
    render(&score, &svg, &[]);
    let written = std::fs::read_to_string(&svg).unwrap();
    for path in [score, svg] {
        let _ = std::fs::remove_file(path);
    }
    // The only stroked path of this page is the box.
    let outline = written
        .split("<path d=\"")
        .skip(1)
        .map(|rest| rest.split_once("/>").map_or(rest, |(path, _)| path))
        .find(|path| path.contains("fill=\"none\""))
        .expect("the mark is boxed");
    let heights: Vec<f32> = outline
        .split_once('"')
        .expect("the data ends")
        .0
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1)?.parse().ok())
        .collect();
    let top = heights.iter().copied().fold(f32::MAX, f32::min);
    let bottom = heights.iter().copied().fold(f32::MIN, f32::max);
    bottom - top
}

/// A note stands taller than the capitals, which the engraver knows only if it
/// measures with the music font too.
#[test]
fn a_box_encloses_a_music_character_taller_than_the_letters() {
    if !have_assets() {
        return;
    }
    let letter = rehearsal_box_height("box-letter", "A");
    let note = rehearsal_box_height("box-note", "&#xE1D5;");
    assert!(note > letter + 0.3, "{note} against {letter}");
}
