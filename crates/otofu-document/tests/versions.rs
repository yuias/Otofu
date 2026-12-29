//! Reading a file written by another version of the format.

use std::fs;
use std::path::Path;

use otofu_document::{Document, DocumentError, Opened, Origin, VERSION};
use otofu_engrave::{EngraveOptions, HideEmptyStaves, Parts, SystemBreaks};
use otofu_model::{
    Accidental, Articulation, Beats, Break, Chord, DirectionKind, Enclosure, Event, Instrument,
    InstrumentSwitch, Key, Note, Pitch, Score, Step, Transpose,
};
use serde_json::{Value, json};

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
        let json = Document::file_text(&fs::read(&path).expect("a readable fixture"))
            .expect("a fixture `otofu save` wrote");
        let read = Document::open(&json).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(read.origin, Origin::Older { version }, "{name}");
        assert_eq!(read.document.version, VERSION, "{name}");
        opened += 1;
    }
    assert!(opened > 0, "there should be a frozen fixture to open");
}

#[test]
fn the_first_step_moves_a_chord_name_offset_to_its_direction() {
    let json = Document::file_text(
        &fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v1.otofu")).unwrap(),
    )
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
fn the_ninth_step_turns_a_rehearsal_mark_s_box_flag_into_an_enclosure() {
    let json = Document::file_text(
        &fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v8.otofu")).unwrap(),
    )
    .expect("the version 8 fixture");
    assert!(json.contains(r#""boxed":true"#) && json.contains(r#""boxed":false"#));
    let read = Document::open(&json).expect("the version 8 fixture should open");

    // The fixture's three marks are written boxed, unboxed and, with a circle
    // that version 8 drew as a box, boxed.
    let enclosures = read.document.score.parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices[0].events)
        .filter_map(|event| match event {
            Event::Chord(chord) => chord.directions.first(),
            _ => None,
        })
        .filter_map(|direction| match direction.kind {
            DirectionKind::Rehearsal { enclosure, .. } => Some(enclosure),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        enclosures,
        [Enclosure::Rectangle, Enclosure::None, Enclosure::Rectangle]
    );
}

#[test]
fn the_step_to_version_10_names_parts_by_id() {
    let json = Document::file_text(
        &fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v9.otofu")).unwrap(),
    )
    .expect("the version 9 fixture");
    assert!(json.contains(r#""parts":{"Only":[1]}"#));
    let read = Document::open(&json).expect("the version 9 fixture should open");

    // Version 9 named the second part, the oboe, by its position.
    let parts = &read.document.score.parts;
    assert_eq!(parts[1].source_id, "P2");
    assert_ne!(parts[1].id.number(), 1);
    assert_eq!(read.document.options.parts, Parts::Only(vec![parts[1].id]));
}

#[test]
fn the_step_to_version_14_lists_the_first_verse_baseline() {
    let json = Document::file_text(
        &fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v13.otofu")).unwrap(),
    )
    .expect("the version 13 fixture");
    assert!(json.contains(r#""first_baseline":8.2"#));
    let read = Document::open(&json).expect("the version 13 fixture should open");

    // Verse 1 at 8.2 and verse 2 one step of 2.2 below it, as version 13 put them.
    let lyrics = &read.document.options.lyrics;
    assert_eq!(lyrics.verse_baselines, vec![8.2]);
    assert_eq!(lyrics.verse_gap, 2.2);
    assert_eq!(lyrics.fixed_depth(2), Some(8.2 + 2.2));
}

#[test]
fn sounds_are_empty_in_version_14() {
    let json = Document::file_text(
        &fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v14.otofu")).unwrap(),
    )
    .expect("the version 14 fixture");
    assert!(!json.contains("\"sounds\""), "version 14 has no sounds");
    let read = Document::open(&json).expect("the version 14 fixture should open");
    assert_eq!(read.origin, Origin::Older { version: 14 });
    assert!(read.document.sounds.is_empty());
}

#[test]
fn an_instrument_is_kept_and_an_older_file_has_none() {
    // A part with no instrument is written as version 16 wrote it.
    let json = saved_as_version(16);
    assert!(!json.contains("\"instrument\""));
    let older = Document::open(&json).expect("a version 16 document");
    assert_eq!(older.origin, Origin::Older { version: 16 });
    let mut document = older.document;
    assert!(
        document
            .score
            .parts
            .iter()
            .all(|part| part.instrument.is_none())
    );

    document.score.parts[0].instrument = Some(Instrument::Flute);
    let read = Document::open(&document.to_json()).expect("a current document");
    assert_eq!(read.origin, Origin::Current);
    assert_eq!(
        read.document.score.parts[0].instrument,
        Some(Instrument::Flute)
    );
}

#[test]
fn switch_is_kept_and_an_older_file_has_none() {
    // A score with no change of instrument is written as version 19 wrote it.
    let json = saved_as_version(19);
    assert!(!json.contains("\"switch\""));
    let older = Document::open(&json).expect("a version 19 document");
    assert_eq!(older.origin, Origin::Older { version: 19 });
    assert!(
        older
            .document
            .score
            .parts
            .iter()
            .all(|part| !part.switches())
    );
    assert_eq!(older.document.to_json(), saved_as_version(VERSION));

    // A score with a second bar, for the first states no change.
    let mut score = otofu_musicxml::parse_score(include_str!(
        "../../otofu-musicxml/tests/fixtures/rehearsal.musicxml"
    ))
    .expect("the fixture should be readable");
    score.assign_ids();
    let mut document = Document::new(score, EngraveOptions::default());

    let plain = document.score.clone();
    let switch = InstrumentSwitch {
        instrument: Some(Instrument::Piccolo),
        transpose: Some(Transpose {
            octave_change: 1,
            ..Transpose::default()
        }),
        short: Some("Picc.".to_owned()),
    };
    for staff in &mut document.score.parts[0].staves {
        staff.measures[1].attributes.switch = Some(switch.clone());
    }
    assert_ne!(document.score, plain, "a switch is part of the music");

    let read = Document::open(&document.to_json()).expect("a current document");
    assert_eq!(read.origin, Origin::Current);
    assert_eq!(read.document.score.parts[0].switch_at(1), Some(&switch));
    assert_eq!(read.document.score, document.score);
}

#[test]
fn quarter_signs_open_and_older_files_are_as_they_were() {
    let older = Document::open(&saved_as_version(20)).expect("a version 20 document");
    assert_eq!(older.origin, Origin::Older { version: 20 });
    assert_eq!(older.document.to_json(), saved_as_version(VERSION));

    let signs = [
        Accidental::QuarterSharp,
        Accidental::ThreeQuarterSharp,
        Accidental::QuarterFlat,
        Accidental::ThreeQuarterFlat,
        Accidental::NaturalUp,
        Accidental::NaturalDown,
        Accidental::SharpUp,
        Accidental::SharpDown,
        Accidental::FlatUp,
        Accidental::FlatDown,
    ];
    let mut score = imported();
    // A chord of one note for each sign, and the first of them in the key too.
    let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!("a chord opens the fixture")
    };
    chord.notes.extend((3..).zip(signs).map(|(octave, sign)| {
        let mut note = Note::new(Pitch::altered(Step::D, sign.quarters(), octave));
        note.accidental = Some(sign);
        note
    }));
    score.assign_ids();
    score.parts[0].staves[0].measures[0].attributes.key =
        Some(Key::Custom(vec![(Step::F, signs[0])]));
    let document = Document::new(score, EngraveOptions::default());

    let read = Document::open(&document.to_json()).expect("a current document");
    assert_eq!(read.origin, Origin::Current);
    assert_eq!(read.document.score, document.score);

    // A version 20 file could hold the pitch and no sign: none is made up.
    let mut plain: Value = serde_json::from_str(&saved_as_version(20)).expect("JSON");
    let pitch = format!("{FIRST_CHORD}/notes/0/placement/Pitched/alter_quarters");
    *plain.pointer_mut(&pitch).expect("a pitched note") = json!(1);
    let older = Document::open(&plain.to_string()).expect("a version 20 document");
    let Event::Chord(chord) =
        &older.document.score.parts[0].staves[0].measures[0].voices[0].events[0]
    else {
        unreachable!("a chord opens the fixture")
    };
    assert_eq!(chord.notes[0].accidental, None);

    // A sign of a later version is left out, and the pitch stays.
    let opened = open_newer("directions", |value| {
        *value.pointer_mut(&pitch).expect("a pitched note") = json!(1);
        value
            .pointer_mut(&format!("{FIRST_CHORD}/notes/0"))
            .expect("a note")["accidental"] = json!("SixthSharp");
    })
    .expect("a newer document opens");
    let note = &first_chord(&opened).notes[0];
    assert_eq!(note.accidental, None);
    assert_eq!(note.pitch().map(|pitch| pitch.alter_quarters), Some(1));
    assert_eq!(
        opened.origin,
        Origin::Newer {
            version: VERSION + 1
        }
    );

    // Over an ornament the sign goes and the ornament stays. A key holding one
    // falls back as a whole, to what was in force before it.
    let opened = open_newer("directions", |value| {
        let chord = value.pointer_mut(FIRST_CHORD).expect("a chord");
        chord["ornament"] = json!({"kind": "Turn", "accidental_above": "SixthSharp"});
        value["score"]["parts"][0]["staves"][0]["measures"][0]["attributes"]["key"] =
            json!({"Custom": [["F", "SixthSharp"]]});
    })
    .expect("a newer document opens");
    let ornament = first_chord(&opened)
        .ornament
        .as_ref()
        .expect("the ornament");
    assert_eq!(ornament.accidental_above, None);
    let measure = &opened.document.score.parts[0].staves[0].measures[0];
    assert_eq!(measure.attributes.key, None);
}

#[test]
fn playing_marks_open_and_older_files_are_as_they_were() {
    let older = Document::open(&saved_as_version(21)).expect("a version 21 document");
    assert_eq!(older.origin, Origin::Older { version: 21 });
    assert_eq!(older.document.to_json(), saved_as_version(VERSION));

    let marks = [
        Articulation::Spiccato,
        Articulation::SoftAccent,
        Articulation::Stress,
        Articulation::Unstress,
        Articulation::Harmonic,
        Articulation::OpenString,
        Articulation::ThumbPosition,
        Articulation::SnapPizzicato,
        Articulation::Fingernails,
        Articulation::Stopped,
        Articulation::HalfStopped,
        Articulation::Open,
        Articulation::DoubleTongue,
        Articulation::TripleTongue,
    ];
    let mut document = older.document;
    let chord = document.score.parts[0].staves[0]
        .measures
        .iter_mut()
        .flat_map(|measure| &mut measure.voices)
        .flat_map(|voice| &mut voice.events)
        .find_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .expect("the fixture has a chord");
    chord.articulations = marks.to_vec();

    let read = Document::open(&document.to_json()).expect("a current document");
    assert_eq!(read.origin, Origin::Current);
    assert_eq!(read.document.score, document.score);
}

#[test]
fn slides_open_and_older_files_are_as_they_were() {
    let older = Document::open(&saved_as_version(22)).expect("a version 22 document");
    assert_eq!(older.origin, Origin::Older { version: 22 });
    assert_eq!(older.document.to_json(), saved_as_version(VERSION));

    use otofu_model::SlideLength::{Long, Medium, Short};
    let marks = [
        Articulation::Scoop,
        Articulation::Plop,
        Articulation::Doit(Short),
        Articulation::Doit(Medium),
        Articulation::Falloff(Long),
    ];
    let mut document = older.document;
    let chord = document.score.parts[0].staves[0]
        .measures
        .iter_mut()
        .flat_map(|measure| &mut measure.voices)
        .flat_map(|voice| &mut voice.events)
        .find_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .expect("the fixture has a chord");
    chord.articulations = marks.to_vec();

    let read = Document::open(&document.to_json()).expect("a current document");
    assert_eq!(read.origin, Origin::Current);
    assert_eq!(read.document.score, document.score);

    // A length this build does not know costs that mark alone, as the whole
    // mark costs an older build.
    let newer = open_newer("rehearsal", |value| {
        value["score"]["parts"][0]["staves"][0]["measures"][0]["voices"][0]["events"][0]["Chord"]
            ["articulations"] = json!(["Scoop", {"Falloff": "Endless"}, "Accent"]);
    })
    .expect("only the mark is unknown");
    assert!(matches!(newer.origin, Origin::Newer { .. }));
    assert_eq!(
        first_chord(&newer).articulations,
        [Articulation::Scoop, Articulation::Accent]
    );
}

#[test]
fn switch_with_an_unknown_instrument_keeps_its_transposition() {
    let opened = open_newer("rehearsal", |value| {
        value["score"]["parts"][0]["staves"][0]["measures"][1]["attributes"]["switch"] = json!({
            "instrument": "Theremin",
            "transpose": { "chromatic": -2, "diatonic": -1 },
            "short": "Th.",
        });
    })
    .expect("a newer document opens");

    let part = &opened.document.score.parts[0];
    assert_eq!(
        part.switch_at(1),
        Some(&InstrumentSwitch {
            instrument: None,
            transpose: Some(Transpose {
                chromatic: -2,
                diatonic: -1,
                octave_change: 0,
            }),
            short: Some("Th.".to_owned()),
        })
    );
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

const FIRST_CHORD: &str = "/score/parts/0/staves/0/measures/0/voices/0/events/0/Chord";

/// A fixture saved as a newer version and then edited as JSON, the way a later
/// build's output would differ from this one's, and opened.
fn open_newer(fixture: &str, edit: impl FnOnce(&mut Value)) -> Result<Opened, DocumentError> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../otofu-musicxml/tests/fixtures")
        .join(format!("{fixture}.musicxml"));
    let mut score =
        otofu_musicxml::parse_score(&fs::read_to_string(path).expect("a readable fixture"))
            .expect("the fixture should be readable");
    score.assign_ids();
    let mut value = serde_json::to_value(Document::new(score, EngraveOptions::default()))
        .expect("a document serialises");
    value["version"] = (VERSION + 1).into();
    edit(&mut value);
    Document::open(&value.to_string())
}

fn first_chord(opened: &Opened) -> &Chord {
    let Event::Chord(chord) =
        &opened.document.score.parts[0].staves[0].measures[0].voices[0].events[0]
    else {
        unreachable!("a chord opens the fixture")
    };
    chord
}

fn unreadable_at(result: Result<Opened, DocumentError>) -> String {
    match result {
        Err(DocumentError::Unreadable { at, .. }) => at,
        other => panic!("expected an unreadable document, got {other:?}"),
    }
}

#[test]
fn a_newer_document_drops_a_direction_it_cannot_read() {
    let opened = open_newer("directions", |value| {
        *value
            .pointer_mut(&format!("{FIRST_CHORD}/directions/0/kind"))
            .expect("the first chord carries a direction") = json!({"Fingering": {"finger": 1}});
    })
    .expect("a newer document opens");

    let chord = first_chord(&opened);
    assert_eq!(chord.directions.len(), 1);
    assert!(matches!(
        chord.directions[0].kind,
        DirectionKind::Dynamic(_)
    ));
}

#[test]
fn an_unknown_instrument_of_a_newer_file_is_dropped() {
    let opened = open_newer("directions", |value| {
        value["score"]["parts"][0]["instrument"] = json!("Theremin");
    })
    .expect("a newer document opens");

    let part = &opened.document.score.parts[0];
    assert_eq!(part.instrument, None);
    assert!(!part.staves[0].measures.is_empty(), "the music stays");
}

#[test]
fn a_newer_document_resets_an_ornament_it_cannot_read() {
    let opened = open_newer("directions", |value| {
        *value
            .pointer_mut(&format!("{FIRST_CHORD}/ornament"))
            .expect("a chord has an ornament field") = json!({"kind": "NewTurn"});
    })
    .expect("a newer document opens");

    assert!(first_chord(&opened).ornament.is_none());
}

#[test]
fn a_newer_document_drops_the_tie_on_a_note_it_cannot_read() {
    let whole = open_newer("tie_placement", |_| {}).expect("a newer document opens");
    let opened = open_newer("tie_placement", |value| {
        // The last chord holds the note the previous one is tied to.
        *value
            .pointer_mut(
                "/score/parts/0/staves/0/measures/0/voices/0/events/2/Chord/notes/0/placement",
            )
            .expect("the last chord has a note") = json!({"Microtonal": {}});
    })
    .expect("a newer document opens");

    let spanners = |opened: &Opened| opened.document.score.parts[0].spanners.len();
    assert_eq!(spanners(&opened), spanners(&whole) - 1);
}

#[test]
fn a_newer_setting_falls_back_to_its_default() {
    let opened = open_newer("directions", |value| {
        value["options"]["system"]["hide_empty"] = json!("Sometimes");
    })
    .expect("a newer document opens");

    assert_eq!(
        opened.document.options.system.hide_empty,
        HideEmptyStaves::AsSource
    );
}

#[test]
fn a_newer_part_layout_setting_falls_back_to_its_default() {
    let opened = open_newer("clarinet", |value| {
        let cello = value["score"]["parts"][1]["id"].clone();
        let mut layout =
            serde_json::to_value(EngraveOptions::default()).expect("settings serialise");
        layout["parts"] = json!({ "Only": [cello] });
        layout["system"]["hide_empty"] = json!("Sometimes");
        value["part_layouts"] = json!([layout]);
    })
    .expect("a newer document opens");

    let document = opened.document;
    let [layout] = document.part_layouts.as_slice() else {
        panic!("the entry should stay");
    };
    assert_eq!(layout.system.hide_empty, HideEmptyStaves::AsSource);
    assert_eq!(layout.parts, Parts::Only(vec![document.score.parts[1].id]));
}

#[test]
fn a_newer_event_kind_is_unreadable() {
    let at = unreadable_at(open_newer("tie_placement", |value| {
        *value
            .pointer_mut("/score/parts/0/staves/0/measures/0/voices/0/events/1")
            .expect("the voice has a second event") = json!({"Tuplet": {}});
    }));

    assert_eq!(at, "/score/parts/0/staves/0/measures/0/voices/0/events/1");
}

#[test]
fn a_newer_field_is_ignored() {
    let whole = open_newer("directions", |_| {}).expect("a newer document opens");
    let opened = open_newer("directions", |value| {
        value
            .pointer_mut(&format!("{FIRST_CHORD}/notes/0"))
            .and_then(Value::as_object_mut)
            .expect("the first chord has a note")
            .insert("colour".to_owned(), json!("red"));
    })
    .expect("a newer document opens");

    assert_eq!(opened.document, whole.document);
}

#[test]
fn a_newer_chord_missing_its_duration_is_unreadable() {
    let at = unreadable_at(open_newer("tie_placement", |value| {
        value
            .pointer_mut(FIRST_CHORD)
            .and_then(Value::as_object_mut)
            .expect("the first event is a chord")
            .remove("duration");
    }));

    assert_eq!(at, "/score/parts/0/staves/0/measures/0/voices/0/events/0");
}

#[test]
fn a_newer_offset_falls_back_to_zero() {
    let opened = open_newer("directions", |value| {
        *value
            .pointer_mut(&format!("{FIRST_CHORD}/directions/0/offset"))
            .expect("the first direction has an offset") = json!(["x", 2]);
    })
    .expect("a newer document opens");

    let chord = first_chord(&opened);
    assert_eq!(chord.directions.len(), 2);
    assert_eq!(chord.directions[0].offset, Beats::new(0, 1));
}

#[test]
fn a_newer_metre_is_unreadable() {
    let at = unreadable_at(open_newer("tie_placement", |value| {
        *value
            .pointer_mut("/score/parts/0/staves/0/measures/0/attributes/time")
            .expect("the first measure states its metre") = json!({"Additive": {}});
    }));

    assert_eq!(at, "/score/parts/0/staves/0/measures/0/attributes/time");
}

#[test]
fn sounds_in_a_newer_file_are_read_leniently() {
    let part = |opened: &Opened, at: usize| opened.document.score.parts[at].id;
    let plain = open_newer("clarinet", |_| {}).expect("a newer document opens");
    let (first, second) = (part(&plain, 0), part(&plain, 1));

    let opened = open_newer("clarinet", |value| {
        value["sounds"] = json!([
            {"part": first, "program": 40, "gain_db": -2.0, "pan": 0.5},
            {"part": second, "program": {"Named": "Cello"}, "gain_db": -1.0},
        ]);
    })
    .expect("a newer document opens");
    let sounds = &opened.document.sounds;
    assert_eq!(sounds.len(), 2);
    assert_eq!((sounds[0].part, sounds[0].program), (first, Some(40)));
    assert_eq!((sounds[1].part, sounds[1].program), (second, None));
    assert_eq!(sounds[1].gain_db, -1.0);

    // Saving it writes this version with the sounds that were read.
    let saved = Document::open(&opened.document.to_json()).expect("what was written opens");
    assert_eq!(saved.origin, Origin::Current);
    assert_eq!(saved.document.sounds, opened.document.sounds);

    // A list in a shape of its own is not a reason to refuse the music.
    let opened = open_newer("clarinet", |value| {
        value["sounds"] = json!({"by_part": {}});
    })
    .expect("a newer document opens");
    assert!(opened.document.sounds.is_empty());
}

/// The version 17 fixture after `edit`, opened. Its file follows the source's
/// breaks: a page break at bars 2, 4 and 6, a system break at bar 3, and page
/// staff sizes at bars 2, 4 and 6.
fn open_version_17(edit: impl FnOnce(&mut Value)) -> Document {
    let json = Document::file_text(
        &fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v17.otofu")).unwrap(),
    )
    .expect("the version 17 fixture");
    assert!(json.contains(r#""breaks":"AsSource""#));
    let mut value: Value = serde_json::from_str(&json).expect("a document");
    edit(&mut value);
    Document::open(&value.to_string())
        .expect("the version 17 fixture should open")
        .document
}

/// Every measure's score break and page staff size, staff by staff.
fn marks(document: &Document) -> Vec<Vec<(Option<Break>, Option<u16>)>> {
    document
        .score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .map(|staff| {
            staff
                .measures
                .iter()
                .map(|measure| (measure.system_break, measure.staff_size))
                .collect()
        })
        .collect()
}

#[test]
fn the_step_to_version_18_keeps_followed_breaks_as_the_scores_own() {
    let document = open_version_17(|_| {});
    let expected = vec![
        (None, None),
        (Some(Break::Page), Some(9259)),
        (Some(Break::System), None),
        (Some(Break::Page), Some(10000)),
        (None, None),
        (Some(Break::Page), Some(9259)),
    ];
    assert_eq!(marks(&document), vec![expected; 3]);
    assert_eq!(document.options.system.breaks, SystemBreaks::Written);
    assert_eq!(document.options.page.source_pages, Some(4));
    // The other setting spelled `AsSource` is not the break setting.
    assert_eq!(
        document.options.system.hide_empty,
        HideEmptyStaves::AsSource
    );
}

#[test]
fn the_step_to_version_18_counts_a_page_at_a_staff_size_without_a_break() {
    let size = |value: &mut Value, measure: usize| {
        value["score"]["parts"][0]["staves"][0]["measures"][measure]["staff_size"] = 8000.into();
    };
    let document = open_version_17(|value| {
        // The first bar starts the first page whatever it carries.
        size(value, 0);
        size(value, 4);
    });
    assert_eq!(document.options.page.source_pages, Some(5));
}

#[test]
fn the_step_to_version_18_drops_breaks_that_were_not_followed() {
    let own = open_version_17(|value| value["options"]["system"]["breaks"] = "Own".into());
    // A file silent about the setting meant `Own` too.
    let silent = open_version_17(|value| {
        let system = value["options"]["system"].as_object_mut().unwrap();
        system.remove("breaks");
    });
    for document in [own, silent] {
        assert!(
            marks(&document)
                .iter()
                .flatten()
                .all(|mark| *mark == (None, None))
        );
        assert_eq!(document.options.system.breaks, SystemBreaks::Written);
        assert_eq!(document.options.page.source_pages, None);
    }
}

#[test]
fn the_step_to_version_18_gives_part_layouts_the_parts_own_breaks() {
    let document = open_version_17(|value| {
        let ids: Vec<Value> = value["score"]["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|part| part["id"].clone())
            .collect();
        let mut full = value["options"].clone();
        full["parts"] = json!({ "Only": [ids[0]] });
        full["system"]["breaks"] = "Own".into();
        let sparse = json!({ "parts": { "Only": [ids[1]] } });
        value["part_layouts"] = json!([full, sparse]);
    });
    let breaks: Vec<SystemBreaks> = document
        .part_layouts
        .iter()
        .map(|layout| layout.system.breaks)
        .collect();
    assert_eq!(breaks, [SystemBreaks::Part; 2]);
}
