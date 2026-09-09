//! Saving and loading, and what a file is not allowed to get away with.

use otofu_document::{Document, DocumentError, VERSION};
use otofu_engrave::EngraveOptions;
use otofu_model::{Event, Score, SpannerKind};

/// A real score, read from the importer's own fixture rather than built by
/// hand, so that what is saved is the shape the rest of the program produces.
fn imported() -> Score {
    otofu_musicxml::parse_score(include_str!(
        "../../otofu-musicxml/tests/fixtures/slurs.musicxml"
    ))
    .expect("the fixture should be readable")
}

fn saved(score: Score) -> String {
    Document::new(score, EngraveOptions::default()).to_json()
}

#[test]
fn a_score_survives_being_written_and_read() {
    let before = imported();
    let read = Document::from_json(&saved(before.clone())).expect("the document should be read");
    assert_eq!(read.score, before);
}

#[test]
fn a_curve_still_names_the_same_notes_after_a_round_trip() {
    let before = imported();
    assert!(
        !before.parts[0].spanners.is_empty(),
        "the fixture is slurred"
    );

    let read = Document::from_json(&saved(before.clone())).expect("the document should be read");

    // Equality asks whether two scores are the same music and ignores ids, so
    // it would pass on a file that renumbered everything. What a spanner names
    // has to be checked for itself.
    assert_eq!(read.score.parts[0].spanners, before.parts[0].spanners);
    for spanner in &read.score.parts[0].spanners {
        assert!(read.score.locate(spanner.from).is_some());
        assert!(read.score.locate(spanner.to).is_some());
    }
}

#[test]
fn the_settings_travel_with_the_score() {
    let mut options = EngraveOptions::default();
    options.staff.space_mm = 2.5;
    let json = Document::new(imported(), options.clone()).to_json();

    let read = Document::from_json(&json).expect("the document should be read");
    assert_eq!(read.options, options);
}

#[test]
fn the_counter_comes_back_without_being_written_down() {
    let json = saved(imported());
    assert!(
        !json.contains("next_id"),
        "the counter is derivable and does not belong in the file"
    );

    let mut read = Document::from_json(&json).expect("the document should be read");
    let fresh = read.score.mint();
    assert!(
        read.score.locate(fresh).is_none(),
        "the counter restarted, so a saved id was handed out a second time"
    );
}

#[test]
fn a_file_from_another_version_is_refused() {
    let json = saved(imported()).replacen(&format!("\"version\": {VERSION}"), "\"version\": 99", 1);
    assert!(matches!(
        Document::from_json(&json),
        Err(DocumentError::Version { found: 99, .. })
    ));
}

#[test]
fn a_curve_ending_on_nothing_is_refused() {
    let mut score = imported();
    let missing = score.mint();
    score.parts[0].spanners[0].from = missing;

    assert!(matches!(
        Document::from_json(&saved(score)),
        Err(DocumentError::DanglingEnd(_))
    ));
}

#[test]
fn a_slur_ending_on_a_note_rather_than_a_chord_is_refused() {
    let mut score = imported();
    assert_eq!(score.parts[0].spanners[0].kind, SpannerKind::Slur);
    let note = match &score.parts[0].staves[0].measures[0].voices[0].events[0] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => unreachable!("a chord opens the fixture"),
    };
    score.parts[0].spanners[0].from = note;

    assert!(matches!(
        Document::from_json(&saved(score)),
        Err(DocumentError::WrongEnd { .. })
    ));
}

#[test]
fn two_things_answering_to_one_id_are_refused() {
    let mut score = imported();
    let measure = score.parts[0].staves[0].measures[0].id;
    score.parts[0].id = measure;

    assert!(matches!(
        Document::from_json(&saved(score)),
        Err(DocumentError::RepeatedId(_))
    ));
}

#[test]
fn something_that_was_never_given_an_id_is_refused() {
    let mut score = imported();
    score.parts[0].staves[0].measures[0].id = otofu_model::Id::UNASSIGNED;

    assert!(matches!(
        Document::from_json(&saved(score)),
        Err(DocumentError::Unassigned)
    ));
}

#[test]
fn a_file_that_is_not_json_at_all_is_refused() {
    assert!(matches!(
        Document::from_json("not a document"),
        Err(DocumentError::Malformed(_))
    ));
}
