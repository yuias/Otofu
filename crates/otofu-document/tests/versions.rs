//! Reading a file written by another version of the format.

use std::fs;
use std::path::Path;

use otofu_document::{Document, DocumentError, Origin, VERSION};
use otofu_engrave::EngraveOptions;
use otofu_model::{Beats, Event, Score};

/// A real score, read from the importer's own fixture rather than built by
/// hand, so that what is saved is the shape the rest of the program produces.
fn imported() -> Score {
    otofu_musicxml::parse_score(include_str!(
        "../../otofu-musicxml/tests/fixtures/slurs.musicxml"
    ))
    .expect("the fixture should be readable")
}

/// Today's output with its version number replaced.
fn saved_as_version(version: u32) -> String {
    let mut score = imported();
    score.assign_ids();
    let json = Document::new(score, EngraveOptions::default()).to_json();
    json.replacen(
        &format!("\"version\": {VERSION}"),
        &format!("\"version\": {version}"),
        1,
    )
}

#[test]
fn every_older_fixture_opens_as_migrated() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut opened = 0;
    for entry in fs::read_dir(fixtures).expect("the fixture directory") {
        let path = entry.expect("a directory entry").path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        let Some(version) = name
            .strip_prefix('v')
            .and_then(|rest| rest.strip_suffix(".otofu"))
            .and_then(|number| number.parse::<u32>().ok())
        else {
            continue;
        };
        let json = fs::read_to_string(&path).expect("a readable fixture");
        let read = Document::open(&json).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(read.origin, Origin::Older { version }, "{name}");
        assert_eq!(read.document.version, VERSION, "{name}");
        opened += 1;
    }
    assert!(opened > 0, "there should be a frozen fixture to open");
}

#[test]
fn the_first_step_moves_a_chord_name_offset_to_its_direction() {
    let json =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v1.otofu"))
            .expect("the version 1 fixture");
    let read = Document::open(&json).expect("the version 1 fixture should open");

    // The fixture's second chord name on the first chord is the one written
    // with its offset inside the chord name.
    let Event::Chord(chord) =
        &read.document.score.parts[0].staves[0].measures[0].voices[0].events[0]
    else {
        unreachable!("a chord opens the fixture")
    };
    assert_eq!(chord.directions[1].offset, Beats::new(1, 2));
}

#[test]
fn a_current_document_opens_as_current() {
    let read = Document::open(&saved_as_version(VERSION)).expect("a current document");
    assert_eq!(read.origin, Origin::Current);
    assert_eq!(read.document.version, VERSION);
}

#[test]
fn a_newer_document_opens_as_newer_and_saves_as_this_version() {
    let newer = VERSION + 1;
    let read = Document::open(&saved_as_version(newer)).expect("a newer document");
    assert_eq!(read.origin, Origin::Newer { version: newer });
    assert_eq!(read.document.version, VERSION);
    assert!(
        read.document
            .to_json()
            .contains(&format!("\"version\": {VERSION}"))
    );
}

#[test]
fn json_without_a_version_is_not_a_document() {
    for json in [r#"{"score": {}}"#, r#"{"version": "1.0"}"#] {
        assert!(
            matches!(Document::open(json), Err(DocumentError::NotADocument)),
            "{json}"
        );
    }
}

#[test]
fn the_origin_crosses_as_its_variant_names_it() {
    assert_eq!(
        serde_json::to_string(&Origin::Current).expect("serialises"),
        r#""Current""#
    );
    assert_eq!(
        serde_json::to_string(&Origin::Older { version: 1 }).expect("serialises"),
        r#"{"Older":{"version":1}}"#
    );
}
