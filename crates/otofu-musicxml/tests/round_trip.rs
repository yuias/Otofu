//! Writing a score as MusicXML and reading it back gives the same score.
//!
//! Every export goes to `target/round-trip/`, where `scripts/validate-musicxml.sh`
//! checks it against the schema.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use otofu_format::SourceLayout;
use otofu_model::{
    Accidental, Arpeggio, Articulation, Barline, BeamAction, Beats, BreathShape, CaesuraShape,
    Chord, Clef, Duration, EndingStop, Event, Fermata, FermataShape, Fingering, Grace, Measure,
    Note, NoteValue, Ornament, OrnamentKind, Part, Pitch, Placement, Rest, Score, SourceBreak,
    Staff, Step, TimeSignature, Tremolo, Voice,
};
use otofu_musicxml::{parse_score, write_score};
use serde_json::Value;

/// The score as JSON with everything that is not music taken out: ids are
/// renumbered in the order they are met, a spanner's own id is dropped, its ends
/// are rewritten through the renumbering, and spanners are sorted.
fn canonical(score: &Score) -> Value {
    let mut value = serde_json::to_value(score).expect("a score serialises");
    let mut ids = HashMap::new();
    renumber(&mut value, &mut ids);
    for part in value["parts"].as_array_mut().expect("parts") {
        let Some(spanners) = part["spanners"].as_array_mut() else {
            continue;
        };
        for spanner in spanners.iter_mut() {
            spanner["id"] = 0.into();
            for end in ["from", "to"] {
                let old = spanner[end].as_u64().expect("a spanner end is an id");
                spanner[end] = ids
                    .get(&old)
                    .copied()
                    .expect("a spanner end is an id in the score")
                    .into();
            }
        }
        spanners.sort_by_key(Value::to_string);
    }
    value
}

/// Numbers every `"id"` outside the spanners in the order it is met. Spanners
/// are left for the caller, which needs the finished numbering for their ends.
fn renumber(value: &mut Value, ids: &mut HashMap<u64, u64>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if key == "spanners" {
                    continue;
                }
                match child.as_u64() {
                    Some(old) if key == "id" => {
                        let next = ids.len() as u64 + 1;
                        *child = (*ids.entry(old).or_insert(next)).into();
                    }
                    _ => renumber(child, ids),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| renumber(item, ids)),
        _ => {}
    }
}

/// The JSON pointer of the first place the two values differ.
fn first_difference(written: &Value, read: &Value, pointer: &str) -> Option<String> {
    match (written, read) {
        (Value::Object(written), Value::Object(read)) => {
            for (key, value) in written {
                let at = format!("{pointer}/{key}");
                match read.get(key) {
                    Some(other) => {
                        if let Some(found) = first_difference(value, other, &at) {
                            return Some(found);
                        }
                    }
                    None => return Some(format!("{at} (missing after reading)")),
                }
            }
            read.keys()
                .find(|key| !written.contains_key(*key))
                .map(|key| format!("{pointer}/{key} (only after reading)"))
        }
        (Value::Array(written), Value::Array(read)) => {
            for (index, (value, other)) in written.iter().zip(read).enumerate() {
                if let Some(found) = first_difference(value, other, &format!("{pointer}/{index}")) {
                    return Some(found);
                }
            }
            (written.len() != read.len()).then(|| {
                format!(
                    "{pointer} (length {} written, {} read)",
                    written.len(),
                    read.len()
                )
            })
        }
        _ => (written != read).then(|| format!("{pointer}: {written} written, {read} read")),
    }
}

fn export_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .expect("the target directory has a parent")
        .join("round-trip");
    fs::create_dir_all(&dir).expect("create the export directory");
    dir
}

/// Writes `score` to the export directory under `name`, reads the file back,
/// and asserts that what it reads is `expected`.
fn assert_reads_back_as(name: &str, score: &Score, expected: &Score) -> String {
    let xml = write_score(score, &SourceLayout::default());
    fs::write(export_dir().join(format!("{name}.musicxml")), &xml).expect("write the export");
    let read = parse_score(&xml)
        .unwrap_or_else(|error| panic!("{name}: the export does not read back: {error}"));
    if let Some(found) = first_difference(&canonical(expected), &canonical(&read), "") {
        panic!("{name}: the score read back differs at {found}");
    }
    xml
}

fn assert_round_trips(name: &str, score: &Score) -> String {
    assert_reads_back_as(name, score, score)
}

fn fixture(name: &str) -> Score {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{name}.musicxml"));
    let xml = fs::read_to_string(&path).expect("read the fixture");
    parse_score(&xml).expect("the fixture should be readable")
}

/// A one-measure part holding a single whole note.
fn whole_note_part(source_id: &str) -> Part {
    let mut voice = Voice::new(1);
    voice.events.push(Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 4),
        Duration::new(NoteValue::Whole),
    )));
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.voices.push(voice);
    Part {
        source_id: source_id.to_owned(),
        staves: vec![Staff::new(vec![measure])],
        ..Part::default()
    }
}

#[test]
fn core_fixtures_round_trip() {
    for name in [
        "chord",
        "clarinet",
        "custom_key",
        "metres",
        "part_groups",
        "piano_two_staves",
        "cursor_moves",
        "short_duration",
        "unquantised_duration",
    ] {
        assert_round_trips(name, &fixture(name));
    }
}

#[test]
fn core_writing_is_deterministic() {
    for name in ["piano_two_staves", "part_groups", "clarinet"] {
        let layout = SourceLayout::default();
        assert_eq!(
            write_score(&fixture(name), &layout),
            write_score(&fixture(name), &layout),
            "{name}: the same score gave different bytes"
        );
    }
}

#[test]
fn core_a_part_without_a_usable_id_is_written_as_p_n() {
    let mut score = Score {
        parts: vec![whole_note_part(""), whole_note_part("1x")],
        ..Score::default()
    };
    score.assign_ids();
    // The ids a part cannot keep are the one thing the round trip changes.
    let mut expected = score.clone();
    expected.parts[0].source_id = "P1".to_owned();
    expected.parts[1].source_id = "P2".to_owned();

    let xml = assert_reads_back_as(
        "core_a_part_without_a_usable_id_is_written_as_p_n",
        &score,
        &expected,
    );
    for id in ["P1", "P2"] {
        assert!(xml.contains(&format!("<score-part id=\"{id}\">")), "{xml}");
        assert!(xml.contains(&format!("<part id=\"{id}\">")), "{xml}");
    }
}

#[test]
fn core_an_exact_spacer_round_trips() {
    // Shorter than a 256th, so that the reader can only hold it open as an
    // exact length.
    let remainder = Beats::new(1, 512);
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::spacer(Duration::new(NoteValue::Eighth))));
    voice
        .events
        .push(Event::Rest(Rest::spacer(Duration::Exact(remainder))));
    voice.events.push(Event::Chord(Chord::single(
        Pitch::new(Step::E, 0, 4),
        Duration::new(NoteValue::Quarter),
    )));
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.voices.push(voice);
    let mut score = Score {
        parts: vec![Part {
            source_id: "P1".to_owned(),
            staves: vec![Staff::new(vec![measure])],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();

    let xml = assert_round_trips("core_an_exact_spacer_round_trips", &score);
    assert_eq!(
        xml.matches("<note print-object=\"no\">").count(),
        1,
        "{xml}"
    );
    assert_eq!(xml.matches("<forward>").count(), 1, "{xml}");
    // 1/512 of a whole note is one tick at the 128 divisions the part needs.
    let forward = xml.split("<forward>").nth(1).expect("a forward");
    assert!(
        forward
            .split("</forward>")
            .next()
            .is_some_and(|inside| inside.contains("<duration>1</duration>")),
        "{xml}"
    );
}

#[test]
fn rhythm_fixtures_round_trip() {
    for name in [
        "triplet",
        "beams",
        "chord_beam",
        "percussion",
        "cross_staff_chord",
        "cross_staff_beam",
        "mid_measure_clef",
        "grace_notes",
        "cue_notes",
        "hidden_notes",
    ] {
        assert_round_trips(name, &fixture(name));
    }
}

/// A measure whose first voice holds `events`; a measure with none has no voice.
fn measure_of(number: u32, clef: Option<Clef>, events: Vec<Event>) -> Measure {
    let mut measure = Measure::new(number);
    measure.attributes.clef = clef;
    if !events.is_empty() {
        let mut voice = Voice::new(1);
        voice.events = events;
        measure.voices.push(voice);
    }
    measure
}

fn note(step: Step, octave: i8, value: NoteValue) -> Chord {
    Chord::single(Pitch::new(step, 0, octave), Duration::new(value))
}

fn score_of(staves: Vec<Staff>) -> Score {
    let mut score = Score {
        parts: vec![Part {
            source_id: "P1".to_owned(),
            staves,
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

#[test]
fn rhythm_closing_clef_round_trips() {
    let whole = || vec![Event::Chord(note(Step::C, 4, NoteValue::Whole))];
    let staff = |events: Vec<Event>| {
        let mut last = measure_of(2, None, events);
        last.closing_clef = Some(Clef::BASS);
        Staff::new(vec![measure_of(1, Some(Clef::TREBLE), whole()), last])
    };

    // The first staff closes after its notes, the second has none in the last
    // bar.
    let xml = assert_round_trips(
        "rhythm_closing_clef_round_trips",
        &score_of(vec![staff(whole()), staff(Vec::new())]),
    );
    assert_eq!(xml.matches("<forward>").count(), 0, "{xml}");

    // A staff with no notes before the cursor has moved has nothing to
    // follow, so its clef is written after a forward.
    let xml = assert_round_trips(
        "rhythm_closing_clef_after_a_forward_round_trips",
        &score_of(vec![staff(Vec::new()), staff(whole())]),
    );
    assert_eq!(xml.matches("<forward>").count(), 1, "{xml}");
}

#[test]
fn rhythm_grace_staff_shift_round_trips() {
    let grace = |shift: i8| Grace {
        staff_shift: shift,
        slash: true,
        ..Grace::single(Pitch::new(Step::D, 0, 4), NoteValue::Eighth)
    };
    // On the upper staff, a grace drawn on the lower one before a chord on its
    // own.
    let mut upper = note(Step::E, 4, NoteValue::Quarter);
    upper.graces.push(grace(1));
    // On the lower staff, a cross-staff beam pair. The shift of the second
    // member is what the reader recovers from the beam, and its grace is
    // written relative to where that member is drawn.
    let mut first = note(Step::C, 3, NoteValue::Eighth);
    first.beams = vec![BeamAction::Begin];
    let mut second = note(Step::G, 4, NoteValue::Eighth);
    second.beams = vec![BeamAction::End];
    second.staff_shift = -1;
    second.graces.push(grace(1));

    let score = score_of(vec![
        Staff::new(vec![measure_of(
            1,
            Some(Clef::TREBLE),
            vec![Event::Chord(upper)],
        )]),
        Staff::new(vec![measure_of(
            1,
            Some(Clef::BASS),
            vec![Event::Chord(first), Event::Chord(second)],
        )]),
    ]);
    let xml = assert_round_trips("rhythm_grace_staff_shift_round_trips", &score);
    assert_eq!(xml.matches("<grace slash=\"yes\"/>").count(), 2, "{xml}");
}

#[test]
fn rhythm_cue_notes_write_cue_or_size() {
    let mut silent = note(Step::C, 5, NoteValue::Quarter);
    silent.cue = true;
    let mut sounding = note(Step::D, 5, NoteValue::Quarter);
    sounding.cue = true;
    sounding.cue_sounds = true;
    let mut rest = Rest::new(Duration::new(NoteValue::Half));
    rest.cue = true;
    let score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        vec![
            Event::Chord(silent),
            Event::Chord(sounding),
            Event::Rest(rest),
        ],
    )])]);

    let xml = assert_round_trips("rhythm_cue_notes_write_cue_or_size", &score);
    // The silent chord and the rest are cue notes; the sounding chord is only
    // drawn small.
    assert_eq!(xml.matches("<cue/>").count(), 2, "{xml}");
    assert_eq!(xml.matches("<type size=\"cue\">").count(), 1, "{xml}");
}

#[test]
fn measure_fixtures_round_trip() {
    for name in ["repeats", "multiple_rest"] {
        assert_round_trips(name, &fixture(name));
    }
}

#[test]
fn measure_hidden_staves_and_breaks_round_trip() {
    let measures = |staff_clef: Clef| -> Vec<Measure> {
        (1..=6)
            .map(|number| {
                let clef = (number == 1).then_some(staff_clef);
                measure_of(
                    number,
                    clef,
                    vec![Event::Chord(note(Step::C, 4, NoteValue::Whole))],
                )
            })
            .collect()
    };
    // The second staff is hidden in bars 2 and 3 and again in bar 5, so both
    // the marker that hides and the one that shows it again are needed.
    let mut lower = measures(Clef::BASS);
    for index in [1, 2, 4] {
        lower[index].hidden_in_source = true;
    }
    let mut upper = measures(Clef::TREBLE);
    // Breaks are set per part, on every one of its staves.
    upper[2].source_break = Some(SourceBreak::System);
    lower[2].source_break = Some(SourceBreak::System);
    let mut second = measures(Clef::TREBLE);
    second[4].source_break = Some(SourceBreak::Page);

    let mut score = score_of(vec![Staff::new(upper), Staff::new(lower)]);
    score.parts.push(Part {
        source_id: "P2".to_owned(),
        staves: vec![Staff::new(second)],
        ..Part::default()
    });
    score.assign_ids();

    let xml = assert_round_trips("measure_hidden_staves_and_breaks_round_trip", &score);
    assert_eq!(xml.matches("print-object=\"no\"").count(), 2, "{xml}");
    assert_eq!(xml.matches("print-object=\"yes\"").count(), 2, "{xml}");
    assert_eq!(
        xml.matches("<print new-system=\"yes\"/>").count(),
        1,
        "{xml}"
    );
    assert_eq!(xml.matches("<print new-page=\"yes\"/>").count(), 1, "{xml}");
}

#[test]
fn measure_every_barline_and_ending_round_trips() {
    let mut measures: Vec<Measure> = (1..=5)
        .map(|number| {
            measure_of(
                number,
                (number == 1).then_some(Clef::TREBLE),
                vec![Event::Chord(note(Step::C, 4, NoteValue::Whole))],
            )
        })
        .collect();
    measures[0].left_barline = Some(Barline::RepeatStart);
    measures[0].ending_start = Some(vec![1, 2]);
    measures[0].right_barline = Barline::Double;
    measures[1].right_barline = Barline::None;
    measures[2].right_barline = Barline::RepeatEnd;
    measures[2].repeat_times = Some(3);
    measures[2].ending_stop = Some(EndingStop::Hooked);
    // A bracket that opens and closes in one bar, left open at its end.
    measures[3].ending_start = Some(vec![3]);
    measures[3].ending_stop = Some(EndingStop::Open);
    measures[4].right_barline = Barline::Final;

    let xml = assert_round_trips(
        "measure_every_barline_and_ending_round_trips",
        &score_of(vec![Staff::new(measures)]),
    );
    assert_eq!(
        xml.matches("<barline location=\"right\">").count(),
        5,
        "{xml}"
    );
    assert!(
        xml.contains("<ending number=\"1, 2\" type=\"stop\"/>"),
        "{xml}"
    );
}

#[test]
fn notation_fixtures_round_trip() {
    for name in [
        "articulations",
        "bowing",
        "fermatas",
        "arpeggios",
        "tremolos",
        "tremolo_pairs",
        "ornaments",
        "fingering",
        "breath_marks",
    ] {
        assert_round_trips(name, &fixture(name));
    }
}

#[test]
fn notation_a_tremolo_writes_its_stroke_count_as_text() {
    for name in ["tremolos", "tremolo_pairs"] {
        let score = fixture(name);
        // Each tremolo is one count, and the stop of a pair repeats the count
        // of its first chord.
        let mut expected = Vec::new();
        for part in &score.parts {
            for staff in &part.staves {
                for measure in &staff.measures {
                    for voice in &measure.voices {
                        for (index, event) in voice.events.iter().enumerate() {
                            let Event::Chord(Chord {
                                tremolo: Some(tremolo),
                                ..
                            }) = event
                            else {
                                continue;
                            };
                            expected.push(tremolo.strokes.to_string());
                            if voice.tremolo_partner(index).is_some() {
                                expected.push(tremolo.strokes.to_string());
                            }
                        }
                    }
                }
            }
        }
        assert!(!expected.is_empty(), "{name}: the fixture holds no tremolo");

        let xml = assert_round_trips(&format!("notation_{name}_stroke_counts"), &score);
        let mut written: Vec<String> = xml
            .split("<tremolo ")
            .skip(1)
            .map(|rest| {
                let (_, after) = rest.split_once('>').expect("a tremolo has a start tag");
                after
                    .split("</tremolo>")
                    .next()
                    .expect("a tremolo has text")
                    .to_owned()
            })
            .collect();
        expected.sort();
        written.sort();
        assert_eq!(written, expected, "{name}: {xml}");
    }
}

#[test]
fn notation_marks_keep_their_order_and_their_heads() {
    let mut chord = note(Step::C, 4, NoteValue::Half);
    chord.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
    chord.notes.push(Note::new(Pitch::new(Step::G, 0, 4)));
    // Bowings are written apart from the other marks, and the order of the
    // list has to survive that.
    chord.articulations = vec![
        Articulation::Staccato,
        Articulation::UpBow,
        Articulation::Accent,
        Articulation::BreathMark(BreathShape::Tick),
        Articulation::DownBow,
        Articulation::Caesura(CaesuraShape::Curved),
    ];
    chord.arpeggio = Some(Arpeggio::Together);
    chord.fermata = Some(Fermata {
        shape: FermataShape::VeryLong,
        placement: Some(Placement::Below),
    });
    // With no placement, the accidentals still come back on their own sides.
    chord.ornament = Some(Ornament {
        kind: OrnamentKind::SlashedTurn,
        placement: None,
        accidental_above: Some(Accidental::Sharp),
        accidental_below: Some(Accidental::Flat),
    });
    chord.tremolo = Some(Tremolo::single(2));
    for (index, finger) in ["1", "3", "5"].into_iter().enumerate() {
        chord.notes[index].fingering = Some(Fingering {
            text: finger.to_owned(),
            placement: (index == 1).then_some(Placement::Below),
        });
    }
    let mut grace = Grace::single(Pitch::new(Step::B, 0, 3), NoteValue::Eighth);
    grace.notes[0].fingering = Some(Fingering {
        text: "2".to_owned(),
        placement: None,
    });
    chord.graces.push(grace);
    let mut rest = Rest::new(Duration::new(NoteValue::Half));
    rest.fermata = Some(Fermata {
        shape: FermataShape::Normal,
        placement: Some(Placement::Above),
    });

    let score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        vec![Event::Chord(chord), Event::Rest(rest)],
    )])]);
    let xml = assert_round_trips("notation_marks_keep_their_order_and_their_heads", &score);
    // One arpeggio mark per head, and the bracket's end tells which.
    assert_eq!(
        xml.matches("<non-arpeggiate type=\"bottom\"/>").count(),
        2,
        "{xml}"
    );
    assert_eq!(
        xml.matches("<non-arpeggiate type=\"top\"/>").count(),
        1,
        "{xml}"
    );
}
