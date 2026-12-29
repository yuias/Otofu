//! Saving and loading, and what a file is not allowed to get away with.

use otofu_document::{
    Document, DocumentError, Done, Problem, Sound, Trouble, kept_layouts, kept_sounds, lint,
    part_options, pointer, repair,
};
use otofu_engrave::{EngraveOptions, HideEmptyStaves, Parts};
use otofu_model::{
    Beats, Blank, Break, Clef, Direction, DirectionAlign, DirectionKind, Event, Grace, Id,
    Instrument, InstrumentSwitch, Located, NoteValue, PartGroup, Pitch, Score, SpannerKind, Step,
    TimeSignature,
};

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
fn the_layout_of_a_part_that_is_gone_is_left_out_on_reading() {
    let score = imported();
    let held = EngraveOptions::default().for_part(score.parts[0].id);
    let gone = EngraveOptions::default().for_part(Id::UNASSIGNED);
    let layouts = [held.clone(), gone];
    assert_eq!(kept_layouts(&layouts, &score), std::slice::from_ref(&held));

    let mut document = Document::new(score, EngraveOptions::default());
    document.part_layouts = layouts.to_vec();
    let read = Document::from_json(&document.to_json()).expect("the document should be read");
    assert_eq!(read.part_layouts, [held]);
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

/// The one problem a score has, so that a test can state it in one line.
fn only_problem(score: &Score) -> Problem {
    let mut found = lint(score);
    assert_eq!(found.len(), 1, "expected exactly one problem: {found:?}");
    found.remove(0)
}

#[test]
fn a_curve_ending_on_nothing_is_refused() {
    let mut score = imported();
    let missing = score.mint();
    score.parts[0].spanners[0].from = missing;

    let problem = only_problem(&score);
    assert_eq!(problem.trouble, Trouble::DanglingEnd { end: missing });
    assert_eq!(
        problem.at,
        Located::Spanner {
            part: 0,
            spanner: 0
        }
    );
    assert!(matches!(
        Document::from_json(&saved(score)),
        Err(DocumentError::Invalid(_))
    ));
}

#[test]
fn a_problem_says_where_in_the_file_to_look() {
    let mut score = imported();
    score.parts[0].staves[0].measures[0].voices[0].events[1] =
        score.parts[0].staves[0].measures[0].voices[0].events[0].clone();

    // Cloning an event copies every id inside it, so the chord and its note
    // are both repeated. The report points at each end of each pair.
    let found = lint(&score);
    assert_eq!(found.len(), 2, "the chord and its note: {found:?}");
    let problem = found[0].clone();
    let Trouble::RepeatedId { first, .. } = problem.trouble else {
        panic!("expected a repeated id, found {:?}", problem.trouble)
    };
    assert_eq!(
        pointer(&first),
        "/score/parts/0/staves/0/measures/0/voices/0/events/0/Chord"
    );
    assert_eq!(
        pointer(&problem.at),
        "/score/parts/0/staves/0/measures/0/voices/0/events/1/Chord"
    );
}

#[test]
fn every_problem_is_reported_rather_than_the_first() {
    let mut score = imported();
    let missing = score.mint();
    score.parts[0].spanners[0].from = missing;
    score.parts[0].spanners[1].to = missing;

    assert_eq!(lint(&score).len(), 2);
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
        only_problem(&score).trouble,
        Trouble::WrongEnd { .. }
    ));
}

#[test]
fn an_octave_line_ends_on_chords() {
    let mut score = imported();
    score.parts[0].spanners[0].kind = SpannerKind::OctaveLine { octaves: 1 };
    assert!(
        lint(&score).is_empty(),
        "an octave line ending on chords is accepted"
    );

    let note = match &score.parts[0].staves[0].measures[0].voices[0].events[0] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => unreachable!("a chord opens the fixture"),
    };
    score.parts[0].spanners[0].from = note;

    assert!(matches!(
        only_problem(&score).trouble,
        Trouble::WrongEnd { .. }
    ));
}

#[test]
fn two_things_answering_to_one_id_are_refused() {
    let mut score = imported();
    let measure = score.parts[0].staves[0].measures[0].id;
    score.parts[0].id = measure;

    assert!(matches!(
        only_problem(&score).trouble,
        Trouble::RepeatedId { .. }
    ));
}

#[test]
fn something_that_was_never_given_an_id_is_refused() {
    let mut score = imported();
    score.parts[0].staves[0].measures[0].id = otofu_model::Id::UNASSIGNED;

    assert_eq!(only_problem(&score).trouble, Trouble::Unassigned);
}

#[test]
fn a_file_that_is_not_json_at_all_is_refused() {
    assert!(matches!(
        Document::from_json("not a document"),
        Err(DocumentError::Malformed(_))
    ));
}

/// A score carrying one of every problem the lint knows about.
fn damaged() -> Score {
    let mut score = imported();
    let missing = score.mint();

    // A curve ending on nothing, and one ending on the wrong sort of thing.
    score.parts[0].spanners[0].from = missing;
    let note = match &score.parts[0].staves[0].measures[0].voices[0].events[2] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => unreachable!("a chord sits there"),
    };
    score.parts[0].spanners[1].to = note;

    // Something never given an id, and two things sharing one.
    score.parts[0].staves[0].measures[0].id = otofu_model::Id::UNASSIGNED;
    let part = score.parts[0].id;
    match &mut score.parts[0].staves[0].measures[0].voices[0].events[3] {
        Event::Chord(chord) => chord.id = part,
        Event::Rest(_) => unreachable!("a chord sits there"),
    }
    score
}

#[test]
fn first_aid_puts_right_everything_the_lint_can_see() {
    let mut score = damaged();
    assert_eq!(lint(&score).len(), 4, "one of each: {:?}", lint(&score));

    let done = repair(&mut score);
    assert!(lint(&score).is_empty(), "still unsound after a repair");

    let kinds: Vec<&Done> = done.iter().map(|repair| &repair.done).collect();
    assert!(kinds.iter().any(|done| **done == Done::Identified));
    assert!(kinds.iter().any(|done| **done == Done::Dropped));
    assert!(
        kinds
            .iter()
            .any(|done| matches!(done, Done::Renumbered { .. }))
    );
}

#[test]
fn a_repaired_score_can_then_be_saved_and_read() {
    let mut score = damaged();
    assert!(Document::from_json(&saved(score.clone())).is_err());

    repair(&mut score);
    let read = Document::from_json(&saved(score.clone())).expect("sound after a repair");
    assert_eq!(read.score, score);
}

#[test]
fn first_aid_leaves_a_sound_score_alone() {
    let mut score = imported();
    let before = score.clone();
    assert!(repair(&mut score).is_empty());
    assert_eq!(score, before);
}

#[test]
fn what_a_repair_did_says_where_it_did_it() {
    let mut score = damaged();
    let done = repair(&mut score);
    for repair in &done {
        let report = repair.to_string();
        assert!(
            report.contains("/score/parts/0"),
            "a repair that does not say where: {report}"
        );
    }
}

#[test]
fn a_file_written_before_a_staff_a_group_and_the_title_were_named_is_repairable() {
    // Exactly what an older document looks like now: the three ids the
    // engraver needs to name a staff line, a brace and the title block were
    // added after it was written, so it carries none of them. An id is
    // content, so the file is refused — and `fix` is the way out, which is the
    // path this change leaves behind rather than a silent reading.
    let mut score = imported();
    score.groups.push(PartGroup {
        first: 0,
        end: 1,
        ..PartGroup::default()
    });
    score.assign_ids();

    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score)).expect("what was just written");
    for place in ["/score/info", "/score/parts/0/staves/0", "/score/groups/0"] {
        let held = value.pointer_mut(place).expect(place);
        let object = held.as_object_mut().expect("an object");
        assert!(object.remove("id").is_some(), "{place} should carry an id");
    }
    let json = serde_json::to_string(&value).expect("still a document");

    let Err(DocumentError::Invalid(problems)) = Document::from_json(&json) else {
        panic!("a document with three unnamed things should be refused")
    };
    let where_ = |problems: &[Problem]| -> Vec<String> {
        problems
            .iter()
            .map(|problem| pointer(&problem.at))
            .collect()
    };
    assert_eq!(
        where_(&problems),
        ["/score/info", "/score/parts/0/staves/0", "/score/groups/0"],
        "each should be named, and none of them twice"
    );

    let mut document: Document = serde_json::from_str(&json).expect("readable as JSON");
    assert_eq!(repair(&mut document.score).len(), 3);
    assert!(lint(&document.score).is_empty());
}

/// The document with one field taken out of the first note, as a file written
/// before that field existed would have it.
fn without(field: &str) -> String {
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(imported())).expect("what was just written");
    let note = value
        .pointer_mut("/score/parts/0/staves/0/measures/0/voices/0/events/0/Chord/notes/0")
        .expect("the first note");
    let object = note.as_object_mut().expect("a note is an object");
    assert!(
        object.remove(field).is_some(),
        "the note should carry {field}"
    );
    serde_json::to_string(&value).expect("still a document")
}

#[test]
fn a_file_missing_a_field_that_can_stand_in_for_itself_still_loads() {
    // What a file written before a field existed looks like to a build that
    // has since added one. A field added later is an absence, an emptiness, an
    // off, or a shape nobody asked for — never something that names or
    // measures, because those were there from the start.
    for field in ["head", "filled", "accidental", "visible"] {
        let document =
            Document::from_json(&without(field)).unwrap_or_else(|_| panic!("{field} was refused"));
        if field == "filled" {
            let Event::Chord(chord) =
                &document.score.parts[0].staves[0].measures[0].voices[0].events[0]
            else {
                unreachable!("a chord opens the fixture")
            };
            assert_eq!(
                chord.notes[0].filled, None,
                "a note that recorded no fill leaves it to the value"
            );
        }
        if field == "visible" {
            let Event::Chord(chord) =
                &document.score.parts[0].staves[0].measures[0].voices[0].events[0]
            else {
                unreachable!("a chord opens the fixture")
            };
            assert!(
                chord.notes[0].visible,
                "a note that recorded no choice is shown"
            );
        }
    }
}

/// The document with `spaced_when_hidden` taken out of the first chord, as a
/// file written before that field existed would have it.
fn without_spaced_when_hidden() -> String {
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(imported())).expect("what was just written");
    let chord = value
        .pointer_mut("/score/parts/0/staves/0/measures/0/voices/0/events/0/Chord")
        .expect("the first chord");
    let object = chord.as_object_mut().expect("a chord is an object");
    assert!(
        object.remove("spaced_when_hidden").is_some(),
        "the chord should carry spaced_when_hidden"
    );
    serde_json::to_string(&value).expect("still a document")
}

#[test]
fn a_chord_missing_spaced_when_hidden_still_loads_as_spaced() {
    let document = Document::from_json(&without_spaced_when_hidden())
        .expect("a file without spaced_when_hidden was refused");
    let Event::Chord(chord) = &document.score.parts[0].staves[0].measures[0].voices[0].events[0]
    else {
        unreachable!("a chord opens the fixture")
    };
    assert!(
        chord.spaced_when_hidden,
        "a chord that recorded no choice keeps its column when hidden"
    );
}

#[test]
fn a_hidden_note_round_trips() {
    let mut before = imported();
    let Event::Chord(chord) = &mut before.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!("a chord opens the fixture")
    };
    chord.notes[0].visible = false;
    chord.spaced_when_hidden = false;
    assert!(chord.is_hidden(), "its only note is now unprinted");

    let read = Document::from_json(&saved(before.clone())).expect("the document should be read");
    assert_eq!(read.score, before);
    let Event::Chord(read_chord) = &read.score.parts[0].staves[0].measures[0].voices[0].events[0]
    else {
        unreachable!("a chord opens the fixture")
    };
    assert!(!read_chord.notes[0].visible);
    assert!(!read_chord.spaced_when_hidden);
}

#[test]
fn a_file_missing_an_id_is_refused_with_somewhere_to_look() {
    // An id is content, so a file without one is a file to refuse. It is
    // refused by the lint rather than by the parser, which is the difference
    // between being told where to look and being told a field name.
    let json = without("id");
    let Err(DocumentError::Invalid(problems)) = Document::from_json(&json) else {
        panic!("a note without an id should be refused as unsound")
    };
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].trouble, Trouble::Unassigned);
    assert_eq!(
        pointer(&problems[0].at),
        "/score/parts/0/staves/0/measures/0/voices/0/events/0/Chord/notes/0"
    );

    // And `fix` is the way out of it.
    let mut document: Document = serde_json::from_str(&json).expect("readable as JSON");
    assert!(!repair(&mut document.score).is_empty());
    assert!(lint(&document.score).is_empty());
}

#[test]
fn a_file_missing_something_that_carries_meaning_is_still_refused() {
    let json = saved(imported());
    let gutted = json.replacen("          \"duration\": {\n", "          \"gone\": {\n", 1);
    assert!(matches!(
        Document::from_json(&gutted),
        Err(DocumentError::Malformed(_))
    ));
}

#[test]
fn a_chord_with_no_notes_is_caught_and_becomes_a_rest() {
    let mut score = imported();
    let (id, duration) = match &mut score.parts[0].staves[0].measures[0].voices[0].events[1] {
        Event::Chord(chord) => {
            chord.notes.clear();
            (chord.id, chord.duration)
        }
        Event::Rest(_) => unreachable!("a chord sits there"),
    };
    assert!(
        lint(&score)
            .iter()
            .any(|problem| problem.trouble == Trouble::EmptyChord)
    );

    let done = repair(&mut score);
    assert!(done.iter().any(|repair| repair.done == Done::Silenced));
    match &score.parts[0].staves[0].measures[0].voices[0].events[1] {
        // The rest keeps the chord's length and its id, so the bar is as long
        // as it was and anything holding the id still names something.
        Event::Rest(rest) => assert_eq!((rest.id, rest.duration), (id, duration)),
        Event::Chord(_) => panic!("the empty chord is still a chord"),
    }
}

#[test]
fn a_file_written_before_a_setting_existed_still_opens() {
    // A setting says how the score is drawn, not what it says, so a file that
    // is silent about one gets the default rather than a refusal. Dropping
    // every settings group at once stands for every version of the file that
    // came before a group was added.
    let mut score = imported();
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score)).expect("what was just written");
    let options = value
        .pointer_mut("/options")
        .expect("a document carries its settings")
        .as_object_mut()
        .expect("an object");
    assert!(options.len() > 1, "there should be groups to drop");
    options.clear();
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about its settings");
    assert_eq!(read.options, EngraveOptions::default());
}

#[test]
fn a_file_written_before_a_field_was_added_to_a_group_still_opens() {
    // A field added to a settings group a file already has is as silent-safe
    // as the whole group being missing: the file just predates it.
    let mut score = imported();
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score)).expect("what was just written");
    let system = value
        .pointer_mut("/options/system")
        .expect("a document carries its system settings")
        .as_object_mut()
        .expect("an object");
    assert!(
        system.remove("justify_last_from").is_some(),
        "the field should have been there to remove"
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about the fill fraction");
    assert_eq!(read.options.system, EngraveOptions::default().system);
}

#[test]
fn a_file_written_before_the_lyric_family_still_opens() {
    let mut options = EngraveOptions::default();
    options.lyrics.family = Some("Times New Roman".into());
    options.lyrics.size = 1.5;
    let mut score = imported();
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&Document::new(score, options.clone()).to_json())
            .expect("what was just written");
    let lyrics = value
        .pointer_mut("/options/lyrics")
        .expect("a document carries its lyric settings")
        .as_object_mut()
        .expect("an object");
    assert!(
        lyrics.remove("family").is_some(),
        "the field should have been there to remove"
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about the lyric family");
    assert_eq!(read.options.lyrics.family, None);
    assert_eq!(
        read.options.lyrics,
        otofu_engrave::LyricStyle {
            family: None,
            ..options.lyrics
        }
    );
}

#[test]
fn a_file_written_before_line_widths_still_opens() {
    let mut score = imported();
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score)).expect("what was just written");
    let options = value
        .pointer_mut("/options")
        .expect("a document carries its options")
        .as_object_mut()
        .expect("an object");
    assert!(
        options.remove("lines").is_some(),
        "the field should have been there to remove"
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about line widths");
    assert_eq!(read.options, EngraveOptions::default());
}

#[test]
fn a_file_written_before_grace_sizes_still_opens() {
    let mut score = imported();
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score)).expect("what was just written");
    let options = value
        .pointer_mut("/options")
        .expect("a document carries its options")
        .as_object_mut()
        .expect("an object");
    assert!(
        options.remove("graces").is_some(),
        "the field should have been there to remove"
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about grace sizes");
    assert_eq!(read.options, EngraveOptions::default());
}

#[test]
fn a_file_carrying_the_retired_beam_settings_still_opens() {
    let mut score = imported();
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score)).expect("what was just written");
    let options = value
        .pointer_mut("/options")
        .expect("a document carries its options")
        .as_object_mut()
        .expect("an object");
    options.insert(
        "beams".to_owned(),
        serde_json::json!({"slope": "ShareOfTheRise", "stem_extension": "FromTheSecondBeam"}),
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file naming settings that no longer exist");
    assert_eq!(read.options, EngraveOptions::default());
}

#[test]
fn a_file_carrying_the_retired_spacing_curve_still_opens() {
    // The curve used to be set by a base width and a reference duration. A
    // file saved then still names them; they are ignored, and what the file
    // did set, such as the minimum, is kept.
    let mut score = imported();
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score)).expect("what was just written");
    let options = value
        .pointer_mut("/options")
        .expect("a document carries its options")
        .as_object_mut()
        .expect("an object");
    options.insert(
        "spacing".to_owned(),
        serde_json::json!({"base": 1.5, "reference": [1, 16], "minimum": 1.0}),
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file naming a retired curve");
    let defaults = EngraveOptions::default().spacing;
    assert_eq!(read.options.spacing.quarter, 3.5);
    assert_eq!(read.options.spacing.growth, 1.6179);
    assert_eq!(read.options.spacing.minimum, 1.0);
    assert_eq!(read.options.spacing.rule, defaults.rule);
    assert_eq!(read.options.spacing.clearance, defaults.clearance);
}

#[test]
fn a_file_written_before_systems_could_close_up_still_opens() {
    let mut score = imported();
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score)).expect("what was just written");
    let system = value
        .pointer_mut("/options/system")
        .expect("a document carries its system settings")
        .as_object_mut()
        .expect("an object");
    assert!(
        system.remove("least_gaps").is_some(),
        "the field should have been there to remove"
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about the gap floors");
    assert_eq!(read.options.system, EngraveOptions::default().system);
}

#[test]
fn a_file_carrying_the_retired_gap_scale_still_opens() {
    // The gap floor used to be one fraction of the set gaps. A file saved then
    // still names it; it has to be ignored rather than refused or reapplied.
    let mut score = imported();
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score)).expect("what was just written");
    let system = value
        .pointer_mut("/options/system")
        .expect("a document carries its system settings")
        .as_object_mut()
        .expect("an object");
    system.insert("least_gap_scale".to_owned(), serde_json::json!(0.5));
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file naming a retired setting");
    assert_eq!(read.options.system, EngraveOptions::default().system);
}

#[test]
fn a_file_written_before_measures_could_share_a_system_equally_still_opens() {
    let mut score = imported();
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score)).expect("what was just written");
    let system = value
        .pointer_mut("/options/system")
        .expect("a document carries its system settings")
        .as_object_mut()
        .expect("an object");
    assert!(
        system.remove("measure_widths").is_some(),
        "the field should have been there to remove"
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about how measures share width");
    assert_eq!(read.options.system, EngraveOptions::default().system);
}

#[test]
fn a_file_written_before_hidden_staves_existed_still_loads() {
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(imported())).expect("what was just written");
    let measure = value
        .pointer_mut("/score/parts/0/staves/0/measures/0")
        .expect("the first measure")
        .as_object_mut()
        .expect("a measure is an object");
    assert!(
        measure.remove("hidden_in_source").is_some(),
        "the measure should carry hidden_in_source"
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about hidden staves");
    assert!(!read.score.parts[0].staves[0].measures[0].hidden_in_source);
}

#[test]
fn a_file_written_before_source_breaks_existed_still_loads() {
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(imported())).expect("what was just written");
    let measure = value
        .pointer_mut("/score/parts/0/staves/0/measures/0")
        .expect("the first measure")
        .as_object_mut()
        .expect("a measure is an object");
    assert!(
        measure.remove("system_break").is_some(),
        "the measure should carry system_break"
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about source breaks");
    assert_eq!(read.score.parts[0].staves[0].measures[0].system_break, None);
}

#[test]
fn a_source_break_mark_survives_being_written_and_read() {
    let mut score = imported();
    score.parts[0].staves[0].measures[0].system_break = Some(Break::System);

    let read = Document::from_json(&saved(score.clone())).expect("the document should be read");
    assert_eq!(
        read.score.parts[0].staves[0].measures[0].system_break,
        Some(Break::System)
    );
    assert_eq!(read.score, score);
}

#[test]
fn a_hidden_staff_mark_survives_being_written_and_read() {
    let mut score = imported();
    score.parts[0].staves[0].measures[0].hidden_in_source = true;

    let read = Document::from_json(&saved(score.clone())).expect("the document should be read");
    assert!(read.score.parts[0].staves[0].measures[0].hidden_in_source);
    assert_eq!(read.score, score);
}

#[test]
fn a_file_written_before_staves_could_hide_still_opens() {
    let mut score = imported();
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score)).expect("what was just written");
    let system = value
        .pointer_mut("/options/system")
        .expect("a document carries its system settings")
        .as_object_mut()
        .expect("an object");
    assert!(
        system.remove("hide_empty").is_some(),
        "the field should have been there to remove"
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about hiding empty staves");
    assert_eq!(read.options.system.hide_empty, HideEmptyStaves::AsSource);
}

#[test]
fn a_file_written_before_directions_kept_their_height_still_opens() {
    let mut score = imported();
    let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!("a chord opens the fixture")
    };
    chord.directions.push(Direction {
        kind: DirectionKind::Dynamic("pp".into()),
        placement: None,
        source_height: Some(12),
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    });
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score.clone())).expect("what was just written");
    let direction = value
        .pointer_mut("/score/parts/0/staves/0/measures/0/voices/0/events/0/Chord/directions/0")
        .expect("the direction should be in the file")
        .as_object_mut()
        .expect("an object");
    assert!(
        direction.remove("source_height").is_some(),
        "the field should have been there to remove"
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about the height");
    let Event::Chord(read_chord) = &read.score.parts[0].staves[0].measures[0].voices[0].events[0]
    else {
        unreachable!("a chord opens the fixture")
    };
    assert_eq!(
        read_chord.directions,
        vec![Direction {
            kind: DirectionKind::Dynamic("pp".into()),
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }]
    );
}

#[test]
fn a_file_written_before_directions_kept_their_moment_still_opens() {
    let mut score = imported();
    let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!("a chord opens the fixture")
    };
    chord.directions.push(Direction {
        kind: DirectionKind::Dynamic("pp".into()),
        placement: None,
        source_height: Some(12),
        offset: Beats::new(-1, 32),
        shift: -6,
        align: Some(DirectionAlign::Left),
    });
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score.clone())).expect("what was just written");
    let direction = value
        .pointer_mut("/score/parts/0/staves/0/measures/0/voices/0/events/0/Chord/directions/0")
        .expect("the direction should be in the file")
        .as_object_mut()
        .expect("an object");
    for key in ["offset", "shift", "align"] {
        assert!(
            direction.remove(key).is_some(),
            "{key} should have been there to remove"
        );
    }
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about the moment");
    let Event::Chord(read_chord) = &read.score.parts[0].staves[0].measures[0].voices[0].events[0]
    else {
        unreachable!("a chord opens the fixture")
    };
    assert_eq!(
        read_chord.directions,
        vec![Direction {
            kind: DirectionKind::Dynamic("pp".into()),
            placement: None,
            source_height: Some(12),
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }]
    );
}

#[test]
fn a_grace_saved_before_its_staff_shift_opens_drawn_with_its_chord() {
    let mut score = imported();
    let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!("a chord opens the fixture")
    };
    chord.graces.push(Grace {
        staff_shift: 1,
        ..Grace::single(Pitch::new(Step::G, 0, 3), NoteValue::Eighth)
    });
    score.assign_ids();
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score.clone())).expect("what was just written");
    let grace = value
        .pointer_mut("/score/parts/0/staves/0/measures/0/voices/0/events/0/Chord/graces/0")
        .expect("the grace should be in the file")
        .as_object_mut()
        .expect("an object");
    assert!(
        grace.remove("staff_shift").is_some(),
        "the field should have been there to remove"
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about the grace's staff");
    let Event::Chord(read_chord) = &read.score.parts[0].staves[0].measures[0].voices[0].events[0]
    else {
        unreachable!("a chord opens the fixture")
    };
    assert_eq!(read_chord.graces[0].staff_shift, 0);
    let Event::Chord(written) = &score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!("a chord opens the fixture")
    };
    assert_eq!(
        read_chord.graces[0],
        Grace {
            staff_shift: 0,
            ..written.graces[0].clone()
        }
    );
}

#[test]
fn an_import_keeps_the_page_its_file_declares() {
    let layout = otofu_format::SourceLayout {
        page: Some(otofu_format::SourcePage {
            width_mm: 215.84,
            height_mm: 279.42,
        }),
        staff_space_mm: Some(1.75),
        ..Default::default()
    };
    let document = Document::imported(otofu_format::Imported {
        score: imported(),
        layout,
    });

    // Finale's Letter page is a hair off 215.9 x 279.4, and the fold snaps it.
    assert_eq!(document.options.page.size, otofu_drawlist::PageSize::LETTER);
    assert_eq!(document.options.staff.space_mm, 1.75);

    let plain = Document::imported(otofu_format::Imported {
        score: imported(),
        layout: otofu_format::SourceLayout::default(),
    });
    assert_eq!(plain.options, EngraveOptions::default());
}

#[test]
fn a_saved_file_is_compressed_and_reads_back() {
    let before = imported();
    let file = Document::new(before.clone(), EngraveOptions::default()).to_file();
    assert_eq!(&file[..4], &[0x28, 0xb5, 0x2f, 0xfd], "a zstd frame");
    let text = Document::file_text(&file).expect("the file should decompress");
    assert_eq!(
        Document::from_json(&text).expect("the document").score,
        before
    );
}

#[test]
fn a_plain_json_file_from_an_older_build_still_reads() {
    let json = saved(imported());
    assert_eq!(
        Document::file_text(json.as_bytes()).expect("plain text"),
        json
    );
}

#[test]
fn a_damaged_compressed_file_is_refused() {
    let file = Document::new(imported(), EngraveOptions::default()).to_file();
    assert!(matches!(
        Document::file_text(&file[..file.len() / 2]),
        Err(DocumentError::Undecodable(_))
    ));
    assert!(matches!(
        Document::file_text(&[0xff, 0xfe, 0x00]),
        Err(DocumentError::NotText)
    ));
}

/// A score with two parts, for what a part's own settings are chosen among.
fn two_parts() -> Score {
    otofu_musicxml::parse_score(include_str!(
        "../../otofu-musicxml/tests/fixtures/clarinet.musicxml"
    ))
    .expect("the fixture should be readable")
}

#[test]
fn part_layouts_survive_a_save() {
    let score = two_parts();
    let mut document = Document::new(score.clone(), EngraveOptions::default());
    let mut layout = document.options.for_part(score.parts[1].id);
    layout.staff.space_mm = 2.5;
    document.part_layouts.push(layout);

    let file = document.to_file();
    let text = Document::file_text(&file).expect("the file should decompress");
    let read = Document::from_json(&text).expect("the document");
    assert_eq!(read.part_layouts, document.part_layouts);
}

#[test]
fn a_part_without_settings_of_its_own_follows_the_score() {
    let score = two_parts();
    let (clarinet, cello) = (score.parts[0].id, score.parts[1].id);
    let mut options = EngraveOptions::default();
    options.staff.space_mm = 2.0;

    assert_eq!(
        part_options(&options, &[], cello),
        options.for_part(cello),
        "no entries"
    );

    let mut own = options.for_part(cello);
    own.page.margins.top = 31.0;
    assert_eq!(
        part_options(&options, std::slice::from_ref(&own), cello),
        own,
        "an entry that names the part"
    );
    assert_eq!(
        part_options(&options, std::slice::from_ref(&own), clarinet),
        options.for_part(clarinet),
        "an entry that names another part"
    );

    let mut both = own.clone();
    both.parts = Parts::Only(vec![clarinet, cello]);
    assert_eq!(
        part_options(&options, &[both], cello),
        options.for_part(cello),
        "an entry that names two parts"
    );

    let mut stray = own;
    stray.parts = Parts::Only(vec![score.info.id]);
    assert_eq!(
        part_options(&options, &[stray], cello),
        options.for_part(cello),
        "an entry that names no part"
    );
}

/// The fixture with a words direction of the given size on its first chord.
fn with_words_size(size: Option<u16>) -> Score {
    let mut score = imported();
    let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        panic!("the fixture should open on a chord");
    };
    chord.directions.push(Direction {
        kind: DirectionKind::Words {
            text: "dolce".into(),
            italic: true,
            bold: false,
            size,
        },
        placement: None,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    });
    score
}

fn words_size_of(score: &Score) -> Option<u16> {
    let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        panic!("the fixture should open on a chord");
    };
    match &chord.directions.last().expect("the words were added").kind {
        DirectionKind::Words { size, .. } => *size,
        other => panic!("expected words, found {other:?}"),
    }
}

#[test]
fn a_words_size_survives_save_and_open() {
    let file = Document::new(with_words_size(Some(975)), EngraveOptions::default()).to_file();
    let text = Document::file_text(&file).expect("the file should decompress");
    let opened = Document::open(&text).expect("the document");
    assert_eq!(words_size_of(&opened.document.score), Some(975));
}

#[test]
fn words_without_a_size_key_open_as_none() {
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(with_words_size(Some(975)))).expect("what was just written");
    assert!(
        value["version"].as_u64() >= Some(12),
        "the shape under test is version 12's or later"
    );
    let words = value
        .pointer_mut("/score/parts/0/staves/0/measures/0/voices/0/events/0/Chord/directions")
        .and_then(serde_json::Value::as_array_mut)
        .and_then(|directions| directions.last_mut())
        .and_then(|direction| direction.pointer_mut("/kind/Words"))
        .and_then(serde_json::Value::as_object_mut)
        .expect("the words are written as an object");
    assert!(words.remove("size").is_some(), "the size was written");
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about the size");
    assert_eq!(words_size_of(&read.score), None);
}

/// The fixture with a page staff size on its first measure.
fn with_staff_size(size: Option<u16>) -> Score {
    let mut score = imported();
    score.parts[0].staves[0].measures[0].staff_size = size;
    score
}

#[test]
fn a_page_staff_size_survives_save_and_open() {
    let file = Document::new(with_staff_size(Some(9259)), EngraveOptions::default()).to_file();
    let text = Document::file_text(&file).expect("the file should decompress");
    let opened = Document::open(&text).expect("the document");
    assert_eq!(
        opened.document.score.parts[0].staves[0].measures[0].staff_size,
        Some(9259)
    );
}

#[test]
fn a_measure_without_a_staff_size_key_opens_as_none() {
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(with_staff_size(Some(9259)))).expect("what was just written");
    let measure = value
        .pointer_mut("/score/parts/0/staves/0/measures/0")
        .and_then(serde_json::Value::as_object_mut)
        .expect("a measure is an object");
    assert!(
        measure.remove("staff_size").is_some(),
        "the measure should carry staff_size"
    );
    let json = serde_json::to_string(&value).expect("still a document");

    let read = Document::from_json(&json).expect("a file silent about staff sizes");
    assert_eq!(read.score.parts[0].staves[0].measures[0].staff_size, None);
}

/// Three parts, each with an id.
fn three_parts() -> Score {
    let mut score = otofu_musicxml::parse_score(include_str!(
        "../../otofu-musicxml/tests/fixtures/part_name_display.musicxml"
    ))
    .expect("the fixture should be readable");
    score.assign_ids();
    assert_eq!(score.parts.len(), 3);
    score
}

fn chosen(part: Id, program: Option<u8>, gain_db: f32) -> Sound {
    Sound {
        part,
        program,
        gain_db,
    }
}

/// The document of `score` as JSON, with `sounds` written as `entries`.
fn with_sounds(score: Score, entries: serde_json::Value) -> String {
    let mut value: serde_json::Value =
        serde_json::from_str(&saved(score)).expect("what was just written");
    value["sounds"] = entries;
    value.to_string()
}

#[test]
fn sounds_round_trip() {
    let score = three_parts();
    let ids: Vec<Id> = score.parts.iter().map(|part| part.id).collect();
    let mut document = Document::new(score, EngraveOptions::default());
    document.sounds = vec![
        chosen(ids[2], Some(40), -6.5),
        chosen(ids[0], None, 3.0),
        // A choice equal to what the name would give is still a choice, and
        // so is the program 0.
        chosen(ids[1], Some(0), 0.0),
    ];

    let text = Document::file_text(&document.to_file()).expect("the file decompresses");
    let read = Document::open(&text).expect("the document opens");
    assert_eq!(read.document.sounds, document.sounds);
    let read = Document::from_json(&document.to_json()).expect("the indented text opens");
    assert_eq!(read.sounds, document.sounds);

    // An entry follows the part's id, not its place in the score.
    document.score.parts.reverse();
    let read = Document::from_json(&document.to_json()).expect("the document opens");
    assert_eq!(read.sounds, document.sounds);
}

#[test]
fn sounds_of_a_new_document_are_none_and_written_as_an_empty_list() {
    let document = Document::new(three_parts(), EngraveOptions::default());
    assert!(document.sounds.is_empty());
    let value: serde_json::Value = serde_json::from_str(&document.to_json()).unwrap();
    assert_eq!(value["sounds"], serde_json::json!([]));
}

#[test]
fn sounds_of_a_missing_part_are_dropped() {
    let score = three_parts();
    let ids: Vec<Id> = score.parts.iter().map(|part| part.id).collect();
    let gone = serde_json::to_value(Id::default()).unwrap();
    let largest = serde_json::to_value(ids.iter().max().unwrap()).unwrap();
    let past = largest.as_u64().unwrap() + 100;

    let entries = serde_json::json!([
        {"part": ids[1], "program": 24, "gain_db": -3.0},
        {"part": past, "program": 24, "gain_db": -3.0},
        {"part": gone, "program": 24, "gain_db": -3.0},
    ]);
    let read = Document::from_json(&with_sounds(score.clone(), entries)).expect("it opens");
    assert_eq!(read.sounds, vec![chosen(ids[1], Some(24), -3.0)]);

    // The same rule is what a session writes by: entries come back with the
    // part that they belong to.
    let sounds = vec![chosen(ids[0], Some(1), 0.0), chosen(ids[2], None, 1.0)];
    let mut fewer = score.clone();
    fewer.parts.remove(2);
    assert_eq!(kept_sounds(&sounds, &fewer), vec![sounds[0]]);
    assert_eq!(kept_sounds(&sounds, &score), sounds);
}

#[test]
fn sounds_equal_to_the_default_are_not_kept() {
    let score = three_parts();
    let ids: Vec<Id> = score.parts.iter().map(|part| part.id).collect();
    let entries = serde_json::json!([
        {"part": ids[0], "program": null, "gain_db": 0.0},
        {"part": ids[1]},
        {"part": ids[2], "program": 5},
    ]);
    let read = Document::from_json(&with_sounds(score, entries)).expect("it opens");
    assert_eq!(read.sounds, vec![chosen(ids[2], Some(5), 0.0)]);
}

#[test]
fn sounds_from_a_file_are_checked_one_by_one() {
    let score = three_parts();
    let ids: Vec<Id> = score.parts.iter().map(|part| part.id).collect();
    let entries = serde_json::json!([
        // Not a program: it is not chosen, and the volume stays.
        {"part": ids[0], "program": 128, "gain_db": -3.0},
        {"part": ids[0], "program": 5},
        // Does not fit a byte.
        {"part": ids[1], "program": 300, "gain_db": 2.0},
        // Not numbers: 0 dB.
        {"part": ids[2], "program": "piano", "gain_db": "loud"},
        {"program": 3, "gain_db": 1.0},
        {"part": "flute", "program": 3},
        "text",
    ]);
    let read = Document::from_json(&with_sounds(score.clone(), entries)).expect("it opens");
    // The first entry of a part is the one that counts.
    assert_eq!(
        read.sounds,
        vec![chosen(ids[0], None, -3.0), chosen(ids[1], None, 2.0)]
    );

    // A gain that has no number in JSON, or a number too large to hold, is held
    // to the range, and the score opens either way.
    let entries = serde_json::json!([
        {"part": ids[0], "gain_db": null, "program": 1},
        {"part": ids[1], "gain_db": 1e300},
        {"part": ids[2], "gain_db": -1e300},
    ]);
    let read = Document::from_json(&with_sounds(score.clone(), entries)).expect("it opens");
    assert_eq!(
        read.sounds,
        vec![
            chosen(ids[0], Some(1), 0.0),
            chosen(ids[1], None, Sound::MAX_GAIN_DB),
            chosen(ids[2], None, Sound::MIN_GAIN_DB),
        ]
    );

    for list in [
        serde_json::json!("loud"),
        serde_json::json!({"part": ids[0]}),
        serde_json::json!(null),
    ] {
        let read = Document::from_json(&with_sounds(score.clone(), list)).expect("it opens");
        assert!(read.sounds.is_empty());
    }
}

#[test]
fn sounds_checked_hold_a_program_and_a_gain_to_their_range() {
    let part = three_parts().parts[0].id;
    let wild = chosen(part, Some(200), f32::NAN).checked();
    assert_eq!((wild.program, wild.gain_db), (None, 0.0));
    let limits = [
        (f32::INFINITY, Sound::MAX_GAIN_DB),
        (f32::NEG_INFINITY, Sound::MIN_GAIN_DB),
        (-6.0, -6.0),
    ];
    for (gain, held) in limits {
        assert_eq!(chosen(part, Some(127), gain).checked().gain_db, held);
    }
    assert_eq!(chosen(part, Some(127), 0.0).checked().program, Some(127));
    // The most that controller 7 can give, from 100 at 0 dB up to 127.
    assert!(100.0 * 10f32.powf(Sound::MAX_GAIN_DB / 40.0) <= 127.0);
}

#[test]
fn an_import_keeps_the_page_count_of_its_source() {
    let xml = include_str!("../../otofu-musicxml/tests/fixtures/page_staff_sizes.musicxml");
    let imported = otofu_musicxml::parse_score_with_layout(xml).expect("a readable fixture");
    // Pages start at bars 2, 4 and 6.
    assert_eq!(
        Document::imported(imported).options.page.source_pages,
        Some(4)
    );
}

/// A file of Otofu's own holds the breaks put in by hand and not where every
/// page ends, so their count says nothing of how many pages the score had.
#[test]
fn page_breaks_in_a_file_of_otofus_own_are_no_page_count() {
    let xml = include_str!("../../otofu-musicxml/tests/fixtures/page_staff_sizes.musicxml");
    let document = Document::imported(
        otofu_musicxml::parse_score_with_layout(xml).expect("a readable fixture"),
    );
    let own = otofu_musicxml::write_score(
        &document.score,
        &otofu_document::source_layout_of(&document.options),
    );
    let read = Document::imported(otofu_musicxml::parse_score_with_layout(&own).expect("reads"));
    assert_eq!(
        otofu_engrave::source_pages(&read.score),
        Some(4),
        "the breaks are there"
    );
    assert_eq!(read.options.page.source_pages, None);
}

/// Four empty bars of a part of two staves.
fn two_staves() -> Score {
    Score::blank(&Blank {
        clefs: vec![Clef::TREBLE, Clef::BASS],
        time: TimeSignature::new(4, 4),
        measures: 4,
        ..Blank::default()
    })
}

fn switch_to(instrument: Instrument) -> Option<InstrumentSwitch> {
    Some(InstrumentSwitch {
        instrument: Some(instrument),
        ..InstrumentSwitch::default()
    })
}

/// Where a repair was made, and what was done.
fn made(done: &[otofu_document::Repair]) -> Vec<(Located, &Done)> {
    done.iter()
        .map(|repair| (repair.at, &repair.done))
        .collect()
}

fn bar_at(staff: usize, measure: usize) -> Located {
    Located::Measure {
        part: 0,
        staff,
        measure,
    }
}

#[test]
fn switch_on_the_first_bar_is_repaired() {
    let mut score = two_staves();
    for staff in &mut score.parts[0].staves {
        staff.measures[0].attributes.switch = switch_to(Instrument::Celesta);
    }

    let done = repair(&mut score);

    assert_eq!(
        made(&done),
        [
            (bar_at(0, 0), &Done::Unswitched),
            (bar_at(1, 0), &Done::Unswitched),
        ]
    );
    assert!(!score.parts[0].switches());
    assert!(repair(&mut score).is_empty());
}

#[test]
fn switch_of_the_first_staff_is_every_staffs() {
    let mut score = two_staves();
    let staves = &mut score.parts[0].staves;
    staves[0].measures[1].attributes.switch = switch_to(Instrument::Celesta);
    staves[1].measures[2].attributes.switch = switch_to(Instrument::Harp);

    let done = repair(&mut score);

    assert_eq!(
        made(&done),
        [
            (bar_at(1, 1), &Done::Switched),
            (bar_at(1, 2), &Done::Switched),
        ]
    );
    for staff in &score.parts[0].staves {
        let stated: Vec<_> = staff
            .measures
            .iter()
            .map(|measure| measure.attributes.switch.clone())
            .collect();
        assert_eq!(stated, [None, switch_to(Instrument::Celesta), None, None]);
    }
}

#[test]
fn flat_beams_open_and_older_files_are_as_they_were() {
    let mut score = imported();
    let chord = score.parts[0].staves[0].measures[0].voices[0]
        .events
        .iter_mut()
        .find_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .expect("the fixture has a chord");
    chord.flat_beam = true;
    let flat = saved(score.clone());
    assert_eq!(
        Document::from_json(&flat).expect("the document").score,
        score
    );

    // A file of the version before says nothing of it.
    let mut value: serde_json::Value = serde_json::from_str(&saved(imported())).expect("saved");
    value["version"] = 23.into();
    for measure in value
        .pointer_mut("/score/parts/0/staves/0/measures")
        .and_then(serde_json::Value::as_array_mut)
        .expect("measures")
    {
        for event in measure["voices"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .flat_map(|voice| voice["events"].as_array_mut())
            .flatten()
        {
            if let Some(chord) = event["Chord"].as_object_mut() {
                assert!(chord.remove("flat_beam").is_some());
            }
        }
    }
    let read = Document::open(&value.to_string()).expect("an older file");
    assert_eq!(read.origin, otofu_document::Origin::Older { version: 23 });
    assert_eq!(read.document.score, imported());
}
