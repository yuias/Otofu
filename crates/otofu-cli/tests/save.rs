//! What `otofu save` writes has to be a document the engine will open.

use std::process::Command;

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
