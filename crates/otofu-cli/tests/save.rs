//! What `otofu save` writes has to be a document the engine will open.

use std::process::Command;

use otofu_drawlist::PageSize;

/// `Document::from_json` refuses a score it cannot trust — an id missing or
/// used twice, a curve ending on nothing — so what this asks is whether the
/// import path produces a score that passes that check.
#[test]
fn a_saved_import_opens_again() {
    let out = std::env::temp_dir().join("otofu-save-roundtrip.otofu");
    let status = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .args([
            "save",
            "../otofu-musicxml/tests/fixtures/single_voice.musicxml",
        ])
        .arg("-o")
        .arg(&out)
        .status()
        .expect("the binary must run");
    assert!(status.success(), "save refused the fixture");

    let json = std::fs::read_to_string(&out).expect("save wrote nothing");
    let document = otofu_document::Document::from_json(&json).expect("the document must open");
    assert!(document.score.measure_count() > 0);
    let _ = std::fs::remove_file(&out);
}

/// A `<defaults>` as a Finale export of a Letter-size score writes it: a
/// 6.35 mm staff, half-inch margins and its system distance.
const LETTER_DEFAULTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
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

/// A saved document should carry the source file's page and staff size and its
/// system distance, since that is the whole point of importing them: they end
/// up in the settings a saved score keeps, not just in one render.
#[test]
fn a_saved_import_keeps_the_source_layout() {
    let input = std::env::temp_dir().join("otofu-save-source-layout.musicxml");
    std::fs::write(&input, LETTER_DEFAULTS).expect("failed to write the fixture");
    let out = std::env::temp_dir().join("otofu-save-source-layout.otofu");

    let status = Command::new(env!("CARGO_BIN_EXE_otofu"))
        .arg("save")
        .arg(&input)
        .arg("-o")
        .arg(&out)
        .status()
        .expect("the binary must run");
    assert!(status.success(), "save refused the fixture");

    let json = std::fs::read_to_string(&out).expect("save wrote nothing");
    let document = otofu_document::Document::from_json(&json).expect("the document must open");
    assert_eq!(document.options.page.size, PageSize::LETTER);
    assert!((document.options.staff.space_mm - 1.5875).abs() < 0.0001);
    assert!((document.options.system.gap - 11.0).abs() < 0.0001);

    let _ = std::fs::remove_file(&input);
    let _ = std::fs::remove_file(&out);
}
