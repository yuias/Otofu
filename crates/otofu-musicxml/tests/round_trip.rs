//! Writing a score as MusicXML and reading it back gives the same score.
//!
//! Every export goes to `target/round-trip/`, where `scripts/validate-musicxml.sh`
//! checks it against the schema.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use otofu_format::{
    SourceDistances, SourceLayout, SourceLineWidths, SourceMargins, SourceMeasureNumbers,
    SourcePage,
};
use otofu_model::{
    Accidental, Arpeggio, Articulation, BarStyle, Barline, BeamAction, Beats, Break, BreathShape,
    CaesuraShape, Chord, Clef, Direction, DirectionKind, Duration, Enclosure, EndingStop, Event,
    Fermata, FermataShape, Fingering, Grace, Hairpin, Harmony, Id, Instrument, InstrumentSwitch,
    Key, LineEnd, Lyric, LyricAlign, Measure, NameLanguage, Note, NotePlacement, NoteValue,
    Ornament, OrnamentKind, Part, Pitch, Placement, Rest, Score, ScoreInfo, Spanner, SpannerKind,
    Staff, Step, Syllabic, TimeSignature, Transpose, Tremolo, Voice,
};
use otofu_musicxml::{parse_score, parse_score_with_layout, write_score};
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

/// Every number a layout holds, by name, for comparing within a tolerance.
fn layout_numbers(layout: &SourceLayout) -> Vec<(&'static str, Option<f32>)> {
    let SourceLayout {
        page,
        margins,
        staff_space_mm,
        lyric_size_pt,
        distances,
        system_breaks: _,
        states_pages: _,
        first_system_indent,
        lyric_baselines: _,
        lyric_verse_gap,
        lyric_family: _,
        lines,
        grace_size,
        staff_scale,
        measure_numbers: _,
        even_margins,
    } = layout;
    let SourceDistances {
        system,
        staff,
        part,
        top_system,
    } = distances;
    let SourceLineWidths {
        staff_line,
        stem,
        leger_line,
        thin_barline,
        hairpin,
        smart_line,
        dashes,
        octave_line,
        pedal,
    } = lines;
    let margin = |name: [&'static str; 4], margins: &Option<SourceMargins>| {
        let margins = margins.as_ref();
        [
            (name[0], margins.map(|margins| margins.top)),
            (name[1], margins.map(|margins| margins.right)),
            (name[2], margins.map(|margins| margins.bottom)),
            (name[3], margins.map(|margins| margins.left)),
        ]
    };
    let mut numbers = vec![
        (
            "page.width_mm",
            page.map(|SourcePage { width_mm, .. }| width_mm),
        ),
        (
            "page.height_mm",
            page.map(|SourcePage { height_mm, .. }| height_mm),
        ),
        ("staff_space_mm", *staff_space_mm),
        ("lyric_size_pt", *lyric_size_pt),
        ("distances.system", *system),
        ("distances.staff", *staff),
        ("distances.part", *part),
        ("distances.top_system", *top_system),
        ("first_system_indent", *first_system_indent),
        ("lyric_verse_gap", *lyric_verse_gap),
        ("lines.staff_line", *staff_line),
        ("lines.stem", *stem),
        ("lines.leger_line", *leger_line),
        ("lines.thin_barline", *thin_barline),
        ("lines.hairpin", *hairpin),
        ("lines.smart_line", *smart_line),
        ("lines.dashes", *dashes),
        ("lines.octave_line", *octave_line),
        ("lines.pedal", *pedal),
        ("grace_size", *grace_size),
        ("staff_scale", *staff_scale),
    ];
    numbers.extend(margin(
        [
            "margins.top",
            "margins.right",
            "margins.bottom",
            "margins.left",
        ],
        margins,
    ));
    numbers.extend(margin(
        [
            "even_margins.top",
            "even_margins.right",
            "even_margins.bottom",
            "even_margins.left",
        ],
        even_margins,
    ));
    numbers
}

/// The first field in which the layout read back is not the one written. The
/// breaks are score data, so they are as the score has them.
fn layout_difference(
    written: &SourceLayout,
    read: &SourceLayout,
    has_breaks: bool,
) -> Option<String> {
    for ((name, a), (_, b)) in layout_numbers(written)
        .into_iter()
        .zip(layout_numbers(read))
    {
        let same = match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() <= 1e-3,
            (a, b) => a.is_none() == b.is_none(),
        };
        if !same {
            return Some(format!("{name}: {a:?} written, {b:?} read"));
        }
    }
    // A verse past the stated ones sits a step below the deepest, so a layout
    // read back from a score with more verses lists them where the written
    // one leaves them to the step.
    let depth = |layout: &SourceLayout, index: usize| {
        let baselines = &layout.lyric_baselines;
        baselines.get(index).copied().or_else(|| {
            let deepest = baselines.iter().copied().reduce(f32::max)?;
            let past = (index + 1 - baselines.len()) as f32;
            Some(deepest + past * layout.lyric_verse_gap.unwrap_or(0.0))
        })
    };
    let verses = written
        .lyric_baselines
        .len()
        .max(read.lyric_baselines.len());
    for index in 0..verses {
        let (a, b) = (depth(written, index), depth(read, index));
        let same = match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() <= 1e-3,
            (a, b) => a.is_none() == b.is_none(),
        };
        if !same {
            return Some(format!(
                "verse {} baseline: {a:?} written, {b:?} read",
                index + 1
            ));
        }
    }
    if written.lyric_family != read.lyric_family {
        return Some(format!(
            "lyric_family: {:?} written, {:?} read",
            written.lyric_family, read.lyric_family
        ));
    }
    if written.measure_numbers != read.measure_numbers {
        return Some(format!(
            "measure_numbers: {:?} written, {:?} read",
            written.measure_numbers, read.measure_numbers
        ));
    }
    (read.system_breaks != has_breaks).then(|| {
        format!(
            "system_breaks: {has_breaks} in the score, {} read",
            read.system_breaks
        )
    })
}

/// Writes `score` with `layout` to `path`, reads the file back, and says where
/// what it reads differs from `expected` and `layout`.
fn check_round_trip(
    path: &Path,
    name: &str,
    score: &Score,
    layout: &SourceLayout,
    expected: &Score,
) -> Result<String, String> {
    let xml = write_score(score, layout);
    fs::write(path, &xml).expect("write the export");
    let read = parse_score_with_layout(&xml)
        .map_err(|error| format!("{name}: the export does not read back: {error}"))?;
    if let Some(found) = first_difference(&canonical(expected), &canonical(&read.score), "") {
        return Err(format!("{name}: the score read back differs at {found}"));
    }
    let has_breaks = score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .any(|measure| measure.system_break.is_some());
    if let Some(found) = layout_difference(layout, &read.layout, has_breaks) {
        return Err(format!("{name}: the layout read back differs at {found}"));
    }
    Ok(xml)
}

/// Writes `score` with `layout` to the export directory under `name`, reads the
/// file back, and asserts that what it reads is `expected` and `layout`.
fn assert_reads_back_with_layout(
    name: &str,
    score: &Score,
    layout: &SourceLayout,
    expected: &Score,
) -> String {
    let path = export_dir().join(format!("{name}.musicxml"));
    check_round_trip(&path, name, score, layout, expected)
        .unwrap_or_else(|failure| panic!("{failure}"))
}

/// A score written with no layout. It reads back with none either, which is
/// what the area tests that build a score by hand want.
fn assert_reads_back_as(name: &str, score: &Score, expected: &Score) -> String {
    assert_reads_back_with_layout(name, score, &SourceLayout::default(), expected)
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

/// Every fixture is written with the layout it declares, which must read back
/// too. A fixture added later is covered without being listed.
#[test]
fn every_fixture_round_trips() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut paths: Vec<_> = fs::read_dir(&directory)
        .expect("read the fixture directory")
        .map(|entry| entry.expect("read a directory entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "musicxml")
        })
        .collect();
    paths.sort();
    for path in &paths {
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .expect("a UTF-8 file name");
        let xml = fs::read_to_string(path).expect("read the fixture");
        let imported = parse_score_with_layout(&xml)
            .unwrap_or_else(|error| panic!("{name}: the fixture does not read: {error}"));
        assert_reads_back_with_layout(name, &imported.score, &imported.layout, &imported.score);
    }
}

/// Round-trips every MusicXML file in the directories `OTOFU_ROUND_TRIP_SAMPLES`
/// lists, separated by `:`, so that scores outside the repository can be checked.
#[test]
fn samples_round_trip() {
    let Some(directories) = std::env::var_os("OTOFU_ROUND_TRIP_SAMPLES") else {
        println!("OTOFU_ROUND_TRIP_SAMPLES not set");
        return;
    };
    let out = export_dir().join("samples");
    fs::create_dir_all(&out).expect("create the samples export directory");
    let (mut read, mut failures) = (0, Vec::new());
    for directory in std::env::split_paths(&directories) {
        let mut paths: Vec<_> = fs::read_dir(&directory)
            .unwrap_or_else(|error| panic!("{}: {error}", directory.display()))
            .map(|entry| entry.expect("read a directory entry").path())
            .filter(|path| {
                path.extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| {
                        ["musicxml", "xml", "mxl"]
                            .iter()
                            .any(|known| extension.eq_ignore_ascii_case(known))
                    })
            })
            .collect();
        paths.sort();
        for path in paths {
            read += 1;
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .expect("a UTF-8 file name");
            let result = match otofu_musicxml::parse_bytes_with_layout(
                &fs::read(&path).expect("read the sample"),
            ) {
                Ok(imported) => check_round_trip(
                    &out.join(format!("{name}.musicxml")),
                    name,
                    &imported.score,
                    &imported.layout,
                    &imported.score,
                )
                .map(drop),
                Err(error) => Err(format!("{name}: the sample does not read: {error}")),
            };
            if let Err(failure) = result {
                failures.push(failure);
            }
        }
    }
    println!("round-tripped {read} files, {} failed", failures.len());
    for failure in &failures {
        println!("{failure}");
    }
    assert!(failures.is_empty(), "{} samples failed", failures.len());
    assert!(read > 0, "OTOFU_ROUND_TRIP_SAMPLES holds no MusicXML files");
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
fn an_instrument_survives() {
    // Every instrument MusicXML has a name for, in a part called otherwise.
    let parts = Instrument::all()
        .iter()
        .filter(|row| row.sound_id.is_some())
        .enumerate()
        .map(|(index, row)| Part {
            name: Some("Solo".to_owned()),
            instrument: Some(row.instrument),
            ..whole_note_part(&format!("P{}", index + 1))
        })
        .collect();
    let mut score = Score {
        parts,
        ..Score::default()
    };
    score.assign_ids();
    let xml = assert_round_trips("an_instrument_survives", &score);
    assert_eq!(xml.matches("<instrument-sound>").count(), score.parts.len());

    // A drum part declares its drums and nothing else.
    let mut drums = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::PERCUSSION),
        vec![Event::Chord(Chord {
            notes: vec![Note::placed(NotePlacement::Unpitched {
                display: None,
                sound: Some(38),
            })],
            ..note(Step::C, 4, NoteValue::Whole)
        })],
    )])]);
    drums.parts[0].instrument = Some(Instrument::DrumSet);
    let xml = write_score(&drums, &SourceLayout::default());
    assert!(xml.contains("<midi-unpitched>"), "{xml}");
    assert!(!xml.contains("<instrument-sound>"), "{xml}");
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
fn typed_chord_names_round_trip() {
    let measures = [
        "C",
        "bb",
        "Bbb7/F##",
        "F#7(b9)/A#",
        "C7(b9,13)(#11)",
        "Cadd13no3omit5",
        "Co7",
        "C%",
        "C△7",
        "Cm(M7)",
        "C6/9/E",
        "C13sus(b9)",
        "Cm7b5b9",
        "CN6",
        "CTristan",
        "Calt",
        "C,<&\">",
        "Dolce",
        "N.C.",
    ]
    .into_iter()
    .zip(1..)
    .map(|(typed, number)| {
        let mut chord = note(Step::C, 4, NoteValue::Whole);
        chord.directions.push(Direction {
            kind: DirectionKind::Harmony(Harmony::parse(typed).expect("a chord name")),
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        });
        let clef = (number == 1).then_some(Clef::TREBLE);
        measure_of(number, clef, vec![Event::Chord(chord)])
    })
    .collect();
    assert_round_trips(
        "typed_chord_names_round_trip",
        &score_of(vec![Staff::new(measures)]),
    );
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
fn rhythm_unbeamed_cross_staff_notes_round_trip() {
    let shifted = |mut chord: Chord, shift: i8| {
        chord.staff_shift = shift;
        Event::Chord(chord)
    };
    let own = |step, octave, value| shifted(note(step, octave, value), 0);
    let down = |step, octave, value| shifted(note(step, octave, value), 1);
    let up = |step, octave, value| shifted(note(step, octave, value), -1);
    let quarter = NoteValue::Quarter;
    let eighth = NoteValue::Eighth;

    let mut head_and_grace = note(Step::E, 3, quarter);
    head_and_grace
        .notes
        .push(Note::new(Pitch::new(Step::G, 0, 3)));
    head_and_grace
        .graces
        .push(Grace::single(Pitch::new(Step::D, 0, 3), eighth));
    let mut opening = note(Step::C, 3, eighth);
    opening.beams = vec![BeamAction::Begin];
    let mut closing = note(Step::C, 5, eighth);
    closing.beams = vec![BeamAction::End];

    // Crossing quarters, a crossing chord and a single eighth, the first of
    // them opening the bar; a whole voice drawn on the other staff, downwards
    // and then upwards; and a beam that starts on the other staff.
    let upper = [
        vec![
            down(Step::C, 3, quarter),
            own(Step::D, 5, quarter),
            shifted(head_and_grace, 1),
            down(Step::F, 3, eighth),
            own(Step::F, 5, eighth),
        ],
        vec![down(Step::G, 3, NoteValue::Half); 2],
        vec![own(Step::C, 5, NoteValue::Whole)],
        vec![
            shifted(opening, 1),
            Event::Chord(closing),
            own(Step::D, 5, quarter),
            own(Step::E, 5, NoteValue::Half),
        ],
    ];
    let lower = [
        vec![own(Step::C, 2, NoteValue::Half); 2],
        vec![own(Step::D, 2, quarter); 4],
        vec![up(Step::A, 4, NoteValue::Half); 2],
        vec![own(Step::E, 2, NoteValue::Whole)],
    ];
    let staff = |clef: Clef, bars: [Vec<Event>; 4]| {
        Staff::new(
            bars.into_iter()
                .enumerate()
                .map(|(at, events)| measure_of(at as u32 + 1, (at == 0).then_some(clef), events))
                .collect(),
        )
    };
    let score = score_of(vec![staff(Clef::TREBLE, upper), staff(Clef::BASS, lower)]);
    assert_round_trips("rhythm_unbeamed_cross_staff_notes_round_trip", &score);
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
    upper[2].system_break = Some(Break::System);
    lower[2].system_break = Some(Break::System);
    let mut second = measures(Clef::TREBLE);
    second[4].system_break = Some(Break::Page);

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
fn a_kept_system_is_lost_and_a_part_break_is_not_written() {
    let measures = (1..=3)
        .map(|number| {
            let clef = (number == 1).then_some(Clef::TREBLE);
            measure_of(
                number,
                clef,
                vec![Event::Chord(note(Step::C, 4, NoteValue::Whole))],
            )
        })
        .collect();
    let mut score = score_of(vec![Staff::new(measures)]);
    let held = &mut score.parts[0].staves[0].measures;
    held[1].part_break = Some(Break::System);
    held[2].system_break = Some(Break::Never);

    // Not `assert_reads_back_as`: its layout check expects a break to come back.
    let xml = write_score(&score, &SourceLayout::default());
    assert_eq!(
        xml.matches("<print new-system=\"no\"/>").count(),
        1,
        "{xml}"
    );
    assert!(!xml.contains("new-system=\"yes\""), "{xml}");
    let read = parse_score(&xml).expect("the export reads back");
    for measure in &read.parts[0].staves[0].measures {
        assert_eq!((measure.system_break, measure.part_break), (None, None));
    }
}

#[test]
fn page_staff_sizes_are_written() {
    let measures = || -> Vec<Measure> {
        (1..=4)
            .map(|number| {
                let clef = (number == 1).then_some(Clef::TREBLE);
                measure_of(
                    number,
                    clef,
                    vec![Event::Chord(note(Step::C, 4, NoteValue::Whole))],
                )
            })
            .collect()
    };
    // Sizes are set on every staff of every part, as the readers set them.
    let sized = || -> Vec<Measure> {
        let mut measures = measures();
        measures[1].staff_size = Some(9259);
        measures[3].staff_size = Some(10000);
        measures
    };
    let mut score = score_of(vec![Staff::new(sized())]);
    score.parts.push(Part {
        source_id: "P2".to_owned(),
        staves: vec![Staff::new(sized()), Staff::new(sized())],
        ..Part::default()
    });
    score.assign_ids();

    // The staff-size values of one measure number across the parts.
    let sizes = |xml: &str, number: u32| -> Vec<f64> {
        let opening = format!("<measure number=\"{number}\"");
        xml.split(&opening)
            .skip(1)
            .flat_map(|rest| {
                let body = rest.split("</measure>").next().unwrap_or_default();
                body.split("<staff-size>")
                    .skip(1)
                    .map(|tail| {
                        let text = tail.split("</staff-size>").next().unwrap_or_default();
                        text.parse::<f64>().expect("a staff size")
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    };

    let scaled = SourceLayout {
        staff_scale: Some(1.08),
        ..SourceLayout::default()
    };
    let xml = write_score(&score, &scaled);
    for (number, expected) in [(1, 108.0), (2, 100.0), (4, 108.0)] {
        let found = sizes(&xml, number);
        assert_eq!(found.len(), 3, "measure {number}: {xml}");
        for size in found {
            assert!((size - expected).abs() < 0.01, "measure {number}: {size}");
        }
    }
    assert!(sizes(&xml, 3).is_empty(), "{xml}");

    let unscaled = write_score(&score, &SourceLayout::default());
    let found = sizes(&unscaled, 2);
    assert_eq!(found.len(), 3, "{unscaled}");
    for size in found {
        assert!((size - 92.59).abs() < 1e-9, "{size}");
    }
    assert!(sizes(&unscaled, 1).is_empty(), "{unscaled}");
    assert!(sizes(&unscaled, 3).is_empty(), "{unscaled}");
}

#[test]
fn measure_hidden_key_and_time_round_trip() {
    let mut measures: Vec<Measure> = (1..=4)
        .map(|number| {
            measure_of(
                number,
                (number == 1).then_some(Clef::TREBLE),
                vec![Event::Chord(note(Step::C, 4, NoteValue::Whole))],
            )
        })
        .collect();
    // Hidden in the first bar, shown in the second, and a hidden senza misura
    // after that, so that a flag is not carried forward to a later bar.
    measures[0].attributes.key = Some(Key::Fifths(2));
    measures[0].attributes.time = Some(TimeSignature::new(4, 4));
    measures[0].attributes.key_hidden = true;
    measures[0].attributes.time_hidden = true;
    measures[1].attributes.key = Some(Key::Fifths(-1));
    measures[1].attributes.time = Some(TimeSignature::new(4, 4));
    measures[2].attributes.key = Some(Key::Fifths(0));
    measures[2].attributes.time = Some(TimeSignature::Free);
    measures[2].attributes.key_hidden = true;
    measures[2].attributes.time_hidden = true;
    measures[3].attributes.time = Some(TimeSignature::new(4, 4));

    let xml = assert_round_trips(
        "measure_hidden_key_and_time_round_trip",
        &score_of(vec![Staff::new(measures)]),
    );
    assert_eq!(xml.matches("<key print-object=\"no\">").count(), 2, "{xml}");
    assert_eq!(xml.matches("<key>").count(), 1, "{xml}");
    assert_eq!(
        xml.matches("<time print-object=\"no\">").count(),
        2,
        "{xml}"
    );
    assert_eq!(xml.matches("<time>").count(), 2, "{xml}");
}

#[test]
fn measure_key_and_time_hidden_on_one_staff_round_trip() {
    let staff = |hidden: [bool; 3]| {
        let measures = (1..=3)
            .map(|number| {
                let mut measure = measure_of(
                    number,
                    (number == 1).then_some(Clef::TREBLE),
                    vec![Event::Chord(note(Step::C, 4, NoteValue::Whole))],
                );
                let hidden = hidden[number as usize - 1];
                measure.attributes.key = Some(Key::Fifths(2));
                measure.attributes.time = Some(TimeSignature::new(4, 4));
                measure.attributes.key_hidden = hidden;
                measure.attributes.time_hidden = hidden;
                measure
            })
            .collect();
        Staff::new(measures)
    };
    // Bar 1 hides the second staff's signatures only, bar 2 the first
    // staff's only, and bar 3 both, which needs no per-staff element.
    let score = score_of(vec![staff([false, true, true]), staff([true, false, true])]);

    let xml = assert_round_trips(
        "measure_key_and_time_hidden_on_one_staff_round_trip",
        &score,
    );
    assert_eq!(xml.matches("<key number=").count(), 4, "{xml}");
    assert_eq!(xml.matches("<time number=").count(), 4, "{xml}");
    assert_eq!(xml.matches("<key print-object=\"no\">").count(), 1, "{xml}");
    assert_eq!(
        xml.matches("<time print-object=\"no\">").count(),
        1,
        "{xml}"
    );
    assert!(
        xml.contains("<key number=\"2\" print-object=\"no\">"),
        "{xml}"
    );
    assert!(
        xml.contains("<time number=\"2\" print-object=\"no\">"),
        "{xml}"
    );
}

#[test]
fn measure_key_and_time_stated_on_one_staff_only_round_trip() {
    let staff = |changes: bool| {
        let measures = (1..=2)
            .map(|number| {
                let mut measure = measure_of(
                    number,
                    (number == 1).then_some(Clef::TREBLE),
                    vec![Event::Chord(note(Step::C, 4, NoteValue::Whole))],
                );
                if number == 1 {
                    measure.attributes.key = Some(Key::Fifths(0));
                    measure.attributes.time = Some(TimeSignature::new(4, 4));
                } else if changes {
                    measure.attributes.key = Some(Key::Fifths(2));
                    measure.attributes.time = Some(TimeSignature::new(3, 4));
                }
                measure
            })
            .collect();
        Staff::new(measures)
    };
    // Only the second staff changes in bar 2; an unnumbered element there
    // would read back on the first staff too.
    let score = score_of(vec![staff(false), staff(true)]);

    let xml = assert_round_trips("measure_key_and_time_stated_on_one_staff_only", &score);
    assert_eq!(xml.matches("<key>").count(), 1, "{xml}");
    assert_eq!(xml.matches("<time>").count(), 1, "{xml}");
    assert_eq!(xml.matches("<key number=\"2\">").count(), 1, "{xml}");
    assert_eq!(xml.matches("<time number=\"2\">").count(), 1, "{xml}");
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

/// The id of an event of the first part's first measure.
fn event_id(score: &Score, staff: usize, voice: usize, event: usize) -> Id {
    score.parts[0].staves[staff].measures[0].voices[voice].events[event].id()
}

/// The id of one head of a chord of the first part's first measure.
fn head_id(score: &Score, event: usize, head: usize) -> Id {
    let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[event] else {
        panic!("event {event} is not a chord");
    };
    chord.notes[head].id
}

/// The numbers of the starts of `element` in the order they are written.
fn start_numbers(xml: &str, element: &str) -> Vec<u32> {
    xml.split(&format!("<{element} type=\"start\" number=\""))
        .skip(1)
        .map(|rest| {
            rest.split('"')
                .next()
                .and_then(|number| number.parse().ok())
                .expect("a start has a number")
        })
        .collect()
}

#[test]
fn spanner_overlapping_slurs_get_their_own_numbers() {
    let eighths = (0..8)
        .map(|_| Event::Chord(note(Step::C, 5, NoteValue::Eighth)))
        .collect();
    let mut measure = measure_of(1, Some(Clef::TREBLE), eighths);
    let mut second = Voice::new(2);
    second.events = (0..4)
        .map(|_| Event::Chord(note(Step::E, 4, NoteValue::Quarter)))
        .collect();
    measure.voices.push(second);
    let mut score = score_of(vec![Staff::new(vec![measure])]);
    for (voice, from, to) in [(0, 0, 5), (0, 1, 6), (0, 2, 4), (1, 0, 2)] {
        let spanner = Spanner::new(
            SpannerKind::Slur,
            event_id(&score, 0, voice, from),
            event_id(&score, 0, voice, to),
        );
        score.parts[0].spanners.push(spanner);
    }
    score.assign_ids();

    let xml = assert_round_trips("spanner_overlapping_slurs_get_their_own_numbers", &score);
    // The three in the first voice are open together; the one in the second
    // voice is written after they have closed.
    assert_eq!(start_numbers(&xml, "slur"), [1, 2, 3, 1], "{xml}");
}

#[test]
fn spanner_slurs_meeting_on_one_chord_round_trip() {
    let quarters = (0..4)
        .map(|_| Event::Chord(note(Step::C, 5, NoteValue::Quarter)))
        .collect();
    let mut score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        quarters,
    )])]);
    // The first slur stops on the chord where the second starts, and the third
    // opens and closes on one chord.
    for (from, to) in [(0, 2), (2, 3), (1, 1)] {
        let spanner = Spanner::new(
            SpannerKind::Slur,
            event_id(&score, 0, 0, from),
            event_id(&score, 0, 0, to),
        );
        score.parts[0].spanners.push(spanner);
    }
    score.assign_ids();

    let xml = assert_round_trips("spanner_slurs_meeting_on_one_chord_round_trip", &score);
    // The second must not take the number the first frees on that chord, or
    // its start could be paired with the first's stop.
    assert_eq!(start_numbers(&xml, "slur"), [1, 2, 2], "{xml}");
}

#[test]
fn spanner_a_dashed_slur_and_bracket_round_trip() {
    let quarters = (0..4)
        .map(|_| note(Step::C, 5, NoteValue::Quarter))
        .collect::<Vec<_>>();
    let mut events: Vec<Event> = quarters.into_iter().map(Event::Chord).collect();
    // A solid bracket and slur beside the dashed ones, which write no
    // `line-type`.
    for (event, number, dashed) in [(0, 1, true), (2, 2, false)] {
        let end = LineEnd::Down;
        let start = DirectionKind::BracketStart {
            number,
            end,
            dashed,
        };
        let stop = DirectionKind::BracketStop { number, end };
        for (event, kind) in [(event, start), (event + 1, stop)] {
            events[event]
                .directions_mut()
                .push(direction_of(kind, Beats::from_integer(0), 0));
        }
    }
    let mut score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        events,
    )])]);
    for (from, to, dashed) in [(0, 1, true), (2, 3, false)] {
        let slur = Spanner::new(
            SpannerKind::Slur,
            event_id(&score, 0, 0, from),
            event_id(&score, 0, 0, to),
        );
        score.parts[0].spanners.push(Spanner { dashed, ..slur });
    }
    score.assign_ids();

    let xml = assert_round_trips("spanner_a_dashed_slur_and_bracket_round_trip", &score);
    assert_eq!(xml.matches("line-type=\"dashed\"").count(), 2, "{xml}");
    assert_eq!(xml.matches("line-type").count(), 2, "{xml}");
}

/// One staff of 4/4 bars, each holding voice 1 and voice 2.
fn two_voice_score(bars: Vec<[Vec<Event>; 2]>) -> Score {
    let measures = (1..)
        .zip(bars)
        .map(|(number, voices)| {
            let clef = (number == 1).then_some(Clef::TREBLE);
            let mut measure = measure_of(number, clef, Vec::new());
            for (voice_number, events) in (1..).zip(voices) {
                let mut voice = Voice::new(voice_number);
                voice.events = events;
                measure.voices.push(voice);
            }
            measure
        })
        .collect();
    score_of(vec![Staff::new(measures)])
}

fn chord_of(step: Step, octave: i8, value: NoteValue) -> Event {
    Event::Chord(note(step, octave, value))
}

fn rest_of(value: NoteValue) -> Event {
    Event::Rest(Rest::new(Duration::new(value)))
}

/// Adds an 8va line for each pair of `(measure, voice index, event)` ends.
fn add_octave_lines(score: &mut Score, lines: &[[(usize, usize, usize); 2]]) {
    for ends in lines {
        let [from, to] = ends.map(|(measure, voice, event)| {
            score.parts[0].staves[0].measures[measure].voices[voice].events[event].id()
        });
        let line = Spanner::new(SpannerKind::OctaveLine { octaves: 1 }, from, to);
        score.parts[0].spanners.push(line);
    }
    score.assign_ids();
}

#[test]
fn spanner_an_octave_line_ending_in_an_earlier_voice_round_trips() {
    let mut score = two_voice_score(vec![[
        vec![
            rest_of(NoteValue::Half),
            chord_of(Step::F, 5, NoteValue::Half),
        ],
        vec![
            chord_of(Step::C, 4, NoteValue::Quarter),
            rest_of(NoteValue::Quarter),
            rest_of(NoteValue::Half),
        ],
    ]]);
    add_octave_lines(&mut score, &[[(0, 1, 0), (0, 0, 1)]]);
    assert_round_trips(
        "spanner_an_octave_line_ending_in_an_earlier_voice_round_trips",
        &score,
    );
}

#[test]
fn spanner_an_octave_line_ending_in_a_later_voice_round_trips() {
    let mut score = two_voice_score(vec![[
        vec![
            chord_of(Step::F, 5, NoteValue::Half),
            rest_of(NoteValue::Half),
        ],
        vec![
            rest_of(NoteValue::Half),
            chord_of(Step::C, 4, NoteValue::Quarter),
            rest_of(NoteValue::Quarter),
        ],
    ]]);
    add_octave_lines(&mut score, &[[(0, 0, 0), (0, 1, 1)]]);
    assert_round_trips(
        "spanner_an_octave_line_ending_in_a_later_voice_round_trips",
        &score,
    );
}

#[test]
fn spanner_octave_lines_over_bars_change_voice() {
    let upper = || {
        vec![
            chord_of(Step::F, 5, NoteValue::Half),
            chord_of(Step::G, 5, NoteValue::Half),
        ]
    };
    let lower = || {
        vec![
            chord_of(Step::C, 4, NoteValue::Half),
            chord_of(Step::D, 4, NoteValue::Half),
        ]
    };
    let silent = || vec![rest_of(NoteValue::Half), rest_of(NoteValue::Half)];
    let first_half = vec![
        chord_of(Step::F, 5, NoteValue::Half),
        rest_of(NoteValue::Half),
    ];
    let second_half = vec![
        rest_of(NoteValue::Half),
        chord_of(Step::C, 4, NoteValue::Half),
    ];
    let mut score = two_voice_score(vec![
        [upper(), silent()],
        [first_half, second_half],
        [silent(), lower()],
        [upper(), silent()],
    ]);
    // The first ends in a later voice than it starts in; the second starts in
    // a later bar's second voice and ends in an earlier one.
    add_octave_lines(
        &mut score,
        &[[(0, 0, 1), (1, 1, 1)], [(2, 1, 1), (3, 0, 0)]],
    );
    assert_round_trips("spanner_octave_lines_over_bars_change_voice", &score);
}

/// The other voice starts a chord while the last one of the line is sounding,
/// so the line has to be closed before that chord and not where the last one
/// ends.
#[test]
fn spanner_an_octave_line_stops_before_another_voices_next_chord() {
    let mut score = two_voice_score(vec![[
        vec![
            chord_of(Step::F, 5, NoteValue::Half),
            rest_of(NoteValue::Half),
        ],
        vec![
            rest_of(NoteValue::Quarter),
            chord_of(Step::D, 4, NoteValue::Quarter),
            rest_of(NoteValue::Half),
        ],
    ]]);
    add_octave_lines(&mut score, &[[(0, 0, 0), (0, 0, 0)]]);
    assert_round_trips(
        "spanner_an_octave_line_stops_before_another_voices_next_chord",
        &score,
    );
}

/// Both voices sound at the last moment of the line, and the end is the chord
/// of the voice the line did not start in.
#[test]
fn spanner_an_octave_line_keeps_the_voice_of_its_end() {
    let quarters = |step, octave| {
        (0..4)
            .map(|_| chord_of(step, octave, NoteValue::Quarter))
            .collect::<Vec<_>>()
    };
    let mut score = two_voice_score(vec![[quarters(Step::F, 5), quarters(Step::C, 4)]]);
    add_octave_lines(
        &mut score,
        &[[(0, 0, 0), (0, 1, 1)], [(0, 1, 2), (0, 0, 3)]],
    );
    assert_round_trips("spanner_an_octave_line_keeps_the_voice_of_its_end", &score);
}

/// The second line is written first, in voice 1, so numbers given in the order
/// of the file would let the two share one while both are open.
#[test]
fn spanner_overlapping_octave_lines_get_their_own_numbers() {
    let mut score = two_voice_score(vec![[
        vec![
            rest_of(NoteValue::Quarter),
            chord_of(Step::F, 5, NoteValue::Quarter),
            chord_of(Step::G, 5, NoteValue::Half),
        ],
        vec![
            chord_of(Step::C, 4, NoteValue::Quarter),
            rest_of(NoteValue::Quarter),
            chord_of(Step::D, 4, NoteValue::Half),
        ],
    ]]);
    add_octave_lines(
        &mut score,
        &[[(0, 1, 0), (0, 1, 2)], [(0, 0, 1), (0, 0, 1)]],
    );
    assert_round_trips(
        "spanner_overlapping_octave_lines_get_their_own_numbers",
        &score,
    );
}

#[test]
fn spanner_a_tie_between_chord_notes_round_trips() {
    let mut chords: Vec<Event> = (0..3)
        .map(|_| {
            let mut chord = note(Step::C, 4, NoteValue::Quarter);
            chord.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
            chord.notes.push(Note::new(Pitch::new(Step::G, 0, 4)));
            Event::Chord(chord)
        })
        .collect();
    chords.push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    let mut score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        chords,
    )])]);
    // The lowest note is held through all three chords, the highest through
    // the first two, and the middle one is not tied.
    for (head, from, to, placement) in [
        (0, 0, 1, Some(Placement::Below)),
        (0, 1, 2, None),
        (2, 0, 1, Some(Placement::Above)),
    ] {
        let spanner = Spanner::new(
            SpannerKind::Tie,
            head_id(&score, from, head),
            head_id(&score, to, head),
        )
        .with_placement(placement);
        score.parts[0].spanners.push(spanner);
    }
    score.assign_ids();

    let xml = assert_round_trips("spanner_a_tie_between_chord_notes_round_trips", &score);
    assert_eq!(xml.matches("<tie type=\"start\"/>").count(), 3, "{xml}");
    assert_eq!(xml.matches("<tie type=\"stop\"/>").count(), 3, "{xml}");
}

#[test]
fn spanner_a_tied_cue_note_writes_only_tied() {
    // One tied pair is silent cue notes, the other is drawn small but sounds.
    let pair = |step, sounds| {
        (0..2).map(move |_| {
            let mut chord = note(step, 5, NoteValue::Quarter);
            chord.cue = true;
            chord.cue_sounds = sounds;
            Event::Chord(chord)
        })
    };
    let events = pair(Step::C, false).chain(pair(Step::D, true)).collect();
    let mut score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        events,
    )])]);
    for (from, to) in [(0, 1), (2, 3)] {
        let spanner = Spanner::new(
            SpannerKind::Tie,
            head_id(&score, from, 0),
            head_id(&score, to, 0),
        );
        score.parts[0].spanners.push(spanner);
    }
    score.assign_ids();

    let xml = assert_round_trips("spanner_a_tied_cue_note_writes_only_tied", &score);
    assert_eq!(xml.matches("<cue/>").count(), 2, "{xml}");
    assert_eq!(xml.matches("<tied ").count(), 4, "{xml}");
    // Only the sounding pair has `<tie>`.
    assert_eq!(xml.matches("<tie ").count(), 2, "{xml}");
}

fn direction_of(kind: DirectionKind, offset: Beats, shift: i32) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset,
        shift,
        align: None,
    }
}

#[test]
fn direction_every_dynamic_name_is_written_as_its_element() {
    let names = [
        "p", "pp", "ppp", "pppp", "ppppp", "pppppp", "f", "ff", "fff", "ffff", "fffff", "ffffff",
        "mp", "mf", "sf", "sfp", "sfpp", "fp", "rf", "rfz", "sfz", "sffz", "fz", "n", "pf", "sfzp",
    ];
    // One more that no element spells.
    let events = names
        .iter()
        .chain(&["subito p"])
        .map(|name| {
            let mut chord = note(Step::C, 5, NoteValue::Quarter);
            chord.directions.push(direction_of(
                DirectionKind::Dynamic((*name).to_owned()),
                Beats::from_integer(0),
                0,
            ));
            Event::Chord(chord)
        })
        .collect();
    let score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        events,
    )])]);

    let xml = assert_round_trips(
        "direction_every_dynamic_name_is_written_as_its_element",
        &score,
    );
    for name in names {
        assert!(xml.contains(&format!("<{name}/>")), "{name}: {xml}");
    }
    assert_eq!(xml.matches("<other-dynamics>").count(), 1, "{xml}");
}

#[test]
fn direction_shift_and_negative_offsets_round_trip() {
    let at = |kind, offset: Beats, shift| direction_of(kind, offset, shift);
    let dynamic = |text: &str| DirectionKind::Dynamic(text.to_owned());
    let words = |text: &str| DirectionKind::Words {
        text: text.to_owned(),
        italic: true,
        bold: false,
        size: None,
    };
    let zero = Beats::from_integer(0);
    let mut first = note(Step::C, 5, NoteValue::Quarter);
    first.directions = vec![at(dynamic("mf"), zero, 15), at(words("dolce"), zero, -8)];
    let mut third = note(Step::E, 5, NoteValue::Quarter);
    // The third chord starts at a half note, so both fall within the bar.
    third.directions = vec![
        at(dynamic("p"), Beats::new(-1, 8), 0),
        at(words("rit."), Beats::new(-1, 4), 0),
    ];
    let score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        vec![
            Event::Chord(first),
            Event::Chord(note(Step::D, 5, NoteValue::Quarter)),
            Event::Chord(third),
        ],
    )])]);

    let xml = assert_round_trips("direction_shift_and_negative_offsets_round_trip", &score);
    assert_eq!(xml.matches("relative-x=\"15\"").count(), 1, "{xml}");
    assert_eq!(xml.matches("relative-x=\"-8\"").count(), 1, "{xml}");
    assert!(!xml.contains("default-x"), "{xml}");
    assert_eq!(xml.matches("<offset>").count(), 2, "{xml}");
}

#[test]
fn direction_a_hairpin_on_the_last_chord_of_a_second_voice_round_trips() {
    let mut held = note(Step::E, 4, NoteValue::Whole);
    held.directions = vec![
        direction_of(
            DirectionKind::HairpinStart {
                number: 1,
                shape: Hairpin::Crescendo,
            },
            Beats::from_integer(0),
            0,
        ),
        direction_of(
            DirectionKind::HairpinStop { number: 1 },
            Beats::from_integer(1),
            0,
        ),
    ];
    let mut bar = measure_of(
        1,
        Some(Clef::TREBLE),
        vec![Event::Chord(note(Step::C, 5, NoteValue::Quarter)); 4],
    );
    let mut second = Voice::new(2);
    second.events = vec![Event::Chord(held)];
    bar.voices.push(second);

    assert_round_trips(
        "direction_a_hairpin_on_the_last_chord_of_a_second_voice_round_trips",
        &score_of(vec![Staff::new(vec![bar])]),
    );
}

#[test]
fn direction_two_voices_hairpins_under_one_number_round_trip() {
    let zero = Beats::from_integer(0);
    let start = || {
        direction_of(
            DirectionKind::HairpinStart {
                number: 1,
                shape: Hairpin::Crescendo,
            },
            zero,
            0,
        )
    };
    let stop = |offset| direction_of(DirectionKind::HairpinStop { number: 1 }, offset, 0);
    let quarters = |octave, count| vec![note(Step::C, octave, NoteValue::Quarter); count];

    // Voice 1's last quarter is the bar's latest event and has a mark after
    // it, so its marks are written after voice 2, whose hairpin is still open.
    let mut upper = quarters(5, 4);
    upper[0].directions = vec![start()];
    upper[3].directions = vec![stop(zero), start(), stop(Beats::new(1, 4))];
    let mut lower = quarters(4, 2);
    lower.push(note(Step::C, 4, NoteValue::Half));
    lower[2].directions = vec![start()];
    let mut first = measure_of(
        1,
        Some(Clef::TREBLE),
        upper.into_iter().map(Event::Chord).collect(),
    );
    let mut second = Voice::new(2);
    second.events = lower.into_iter().map(Event::Chord).collect();
    first.voices.push(second);
    let mut closing = note(Step::C, 5, NoteValue::Whole);
    closing.directions = vec![stop(zero)];
    let next = measure_of(2, None, vec![Event::Chord(closing)]);

    assert_round_trips(
        "direction_two_voices_hairpins_under_one_number_round_trip",
        &score_of(vec![Staff::new(vec![first, next])]),
    );
}

#[test]
fn direction_a_rehearsal_mark_keeps_its_enclosure() {
    let zero = Beats::from_integer(0);
    let mut chord = note(Step::C, 5, NoteValue::Quarter);
    chord.directions = [
        ("A", Enclosure::Circle),
        ("B", Enclosure::Rectangle),
        ("C", Enclosure::None),
    ]
    .into_iter()
    .map(|(text, enclosure)| {
        direction_of(
            DirectionKind::Rehearsal {
                text: text.to_owned(),
                enclosure,
            },
            zero,
            0,
        )
    })
    .collect();
    let score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        vec![Event::Chord(chord)],
    )])]);

    let xml = assert_round_trips("direction_a_rehearsal_mark_keeps_its_enclosure", &score);
    for enclosure in ["circle", "square", "none"] {
        assert!(xml.contains(&format!("enclosure=\"{enclosure}\"")), "{xml}");
    }
}

#[test]
fn direction_an_offset_after_the_last_note_round_trips() {
    let zero = Beats::from_integer(0);
    // The reader gives what follows the last note of a staff to that staff's
    // latest event, so a direction that falls after it is written there.
    let mut last = note(Step::E, 5, NoteValue::Quarter);
    last.directions = vec![
        direction_of(DirectionKind::Dynamic("f".to_owned()), zero, 0),
        direction_of(
            DirectionKind::Words {
                text: "morendo".to_owned(),
                italic: false,
                bold: true,
                size: None,
            },
            Beats::new(1, 8),
            0,
        ),
    ];
    let upper = measure_of(
        1,
        Some(Clef::TREBLE),
        vec![
            Event::Chord(note(Step::C, 5, NoteValue::Half)),
            Event::Chord(note(Step::D, 5, NoteValue::Quarter)),
            Event::Chord(last),
        ],
    );
    let lower = measure_of(
        1,
        Some(Clef::BASS),
        vec![Event::Chord(note(Step::C, 3, NoteValue::Whole))],
    );
    let score = score_of(vec![Staff::new(vec![upper]), Staff::new(vec![lower])]);

    assert_round_trips(
        "direction_an_offset_after_the_last_note_round_trips",
        &score,
    );
}

#[test]
fn words_font_size_is_written() {
    let mut chord = note(Step::C, 5, NoteValue::Quarter);
    chord.directions = vec![direction_of(
        DirectionKind::Words {
            text: "dolce".to_owned(),
            italic: false,
            bold: false,
            size: Some(999),
        },
        Beats::from_integer(0),
        0,
    )];
    let score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        vec![Event::Chord(chord)],
    )])]);

    let xml = assert_round_trips("words_font_size_is_written", &score);
    assert!(xml.contains("font-size=\"9.99\""), "{xml}");
}

fn lyric(number: u8, text: &str, syllabic: Syllabic, extend: bool, align: LyricAlign) -> Lyric {
    Lyric {
        number,
        text: text.to_owned(),
        syllabic,
        extend,
        align,
    }
}

#[test]
fn text_every_credit_field_round_trips() {
    let mut first = note(Step::C, 4, NoteValue::Half);
    first.lyrics = vec![
        lyric(1, "Mor", Syllabic::Begin, false, LyricAlign::Center),
        lyric(2, "A", Syllabic::Single, true, LyricAlign::Left),
    ];
    // A chord's lyrics are written on its first head only.
    let mut second = note(Step::E, 4, NoteValue::Half);
    second.notes.push(Note::new(Pitch::new(Step::G, 0, 4)));
    second.lyrics = vec![
        lyric(1, "ning", Syllabic::End, false, LyricAlign::Right),
        lyric(2, "men", Syllabic::Middle, false, LyricAlign::Center),
    ];
    let mut score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        vec![Event::Chord(first), Event::Chord(second)],
    )])]);
    score.info = ScoreInfo {
        title: Some("Title".to_owned()),
        subtitle: Some("Subtitle".to_owned()),
        composer: Some("Composer".to_owned()),
        arranger: Some("Arranger".to_owned()),
        lyricist: Some("Lyricist".to_owned()),
        copyright: Some("Rights".to_owned()),
        ..ScoreInfo::default()
    };
    score.assign_ids();

    let xml = assert_round_trips("text_every_credit_field_round_trips", &score);
    for kind in [
        "title", "subtitle", "composer", "arranger", "lyricist", "rights",
    ] {
        assert!(
            xml.contains(&format!("<credit-type>{kind}</credit-type>")),
            "{xml}"
        );
    }
    assert_eq!(xml.matches("<lyric ").count(), 4, "{xml}");
}

#[test]
fn text_a_title_and_a_subtitle_do_not_borrow_each_other() {
    for (title, subtitle) in [
        (None, None),
        (Some("Title"), None),
        (None, Some("Subtitle")),
        (Some("Title"), Some("Subtitle")),
    ] {
        let mut score = score_of(vec![Staff::new(vec![measure_of(
            1,
            Some(Clef::TREBLE),
            vec![Event::Chord(note(Step::C, 4, NoteValue::Whole))],
        )])]);
        score.info.title = title.map(str::to_owned);
        score.info.subtitle = subtitle.map(str::to_owned);
        let name = format!(
            "text_title_{}_subtitle_{}",
            title.is_some(),
            subtitle.is_some()
        );
        let xml = assert_round_trips(&name, &score);
        let read = parse_score(&xml).expect("the export reads back");
        assert_eq!(read.info.title.as_deref(), title, "{name}");
        assert_eq!(read.info.subtitle.as_deref(), subtitle, "{name}");
        // The subtitle is `<movement-title>` only beside a title.
        assert_eq!(
            xml.contains("<movement-title>"),
            title.is_some() && subtitle.is_some(),
            "{name}: {xml}"
        );
    }
}

/// A layout with every field stated, as a front end gives one.
fn full_layout() -> SourceLayout {
    SourceLayout {
        page: Some(SourcePage {
            width_mm: 215.9,
            height_mm: 279.4,
        }),
        margins: Some(SourceMargins {
            top: 10.0,
            right: 14.0,
            bottom: 11.0,
            left: 30.0,
        }),
        staff_space_mm: Some(1.7),
        lyric_size_pt: Some(11.0),
        distances: SourceDistances {
            system: Some(9.0),
            staff: Some(6.5),
            part: Some(8.0),
            top_system: Some(6.5),
        },
        system_breaks: false,
        states_pages: false,
        first_system_indent: Some(4.5),
        lyric_baselines: vec![8.2],
        lyric_verse_gap: Some(2.25),
        lyric_family: Some("Example Serif".to_owned()),
        lines: SourceLineWidths {
            staff_line: Some(0.08),
            stem: Some(0.09),
            leger_line: Some(0.1),
            thin_barline: Some(0.11),
            hairpin: Some(0.12),
            smart_line: Some(0.13),
            dashes: Some(0.14),
            octave_line: Some(0.15),
            pedal: Some(0.16),
        },
        grace_size: Some(0.66),
        // Not 1: a scale of 100 % reads back as none.
        staff_scale: Some(1.08),
        measure_numbers: Some(SourceMeasureNumbers::Measure),
        // The odd pair with its gutter moved to the other side.
        even_margins: Some(SourceMargins {
            top: 10.0,
            right: 30.0,
            bottom: 11.0,
            left: 14.0,
        }),
    }
}

#[test]
fn layout_every_field_round_trips() {
    let mut first = note(Step::C, 4, NoteValue::Whole);
    first.lyrics = vec![
        lyric(1, "one", Syllabic::Single, false, LyricAlign::Center),
        lyric(2, "two", Syllabic::Single, false, LyricAlign::Center),
    ];
    let staff = |event: Chord| {
        Staff::new(vec![measure_of(
            1,
            Some(Clef::TREBLE),
            vec![Event::Chord(event)],
        )])
    };
    let mut score = score_of(vec![
        staff(first),
        staff(note(Step::E, 4, NoteValue::Whole)),
    ]);
    score.info.title = Some("Title".to_owned());
    score.assign_ids();

    let layout = full_layout();
    let xml =
        assert_reads_back_with_layout("layout_every_field_round_trips", &score, &layout, &score);
    // The size is on every staff, and the verses are one step apart below the
    // baseline.
    assert_eq!(
        xml.matches("<staff-size>108</staff-size>").count(),
        2,
        "{xml}"
    );
    assert_eq!(
        xml.matches("<measure-numbering>measure<").count(),
        1,
        "{xml}"
    );
    assert!(xml.contains("number=\"1\" default-y=\"-82\""), "{xml}");
    assert!(xml.contains("number=\"2\" default-y=\"-104.5\""), "{xml}");
    assert!(xml.contains("<page-margins type=\"odd\">"), "{xml}");
    assert!(xml.contains("<page-margins type=\"even\">"), "{xml}");
    // The first system's margin goes in the first measure, not in `<defaults>`.
    assert_eq!(xml.matches("<system-margins>").count(), 1, "{xml}");
    assert!(xml.contains("justify=\"center\""), "{xml}");
}

#[test]
fn layout_a_staff_space_with_five_decimals_round_trips() {
    let score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        vec![Event::Chord(note(Step::C, 4, NoteValue::Whole))],
    )])]);
    // Four staff spaces are 7.11104 mm, which `<millimeters>` states as 7.111;
    // sizes in tenths have to be taken with that scale, or the page drifts by
    // more than a thousandth of a millimetre.
    let layout = SourceLayout {
        page: Some(SourcePage {
            width_mm: 210.0,
            height_mm: 297.0,
        }),
        margins: Some(SourceMargins {
            top: 10.0,
            right: 14.0,
            bottom: 11.0,
            left: 30.0,
        }),
        staff_space_mm: Some(1.77776),
        ..SourceLayout::default()
    };
    assert_reads_back_with_layout(
        "layout_a_staff_space_with_five_decimals_round_trips",
        &score,
        &layout,
        &score,
    );
}

#[test]
fn layout_an_empty_layout_writes_no_defaults() {
    let score = score_of(vec![Staff::new(vec![measure_of(
        1,
        Some(Clef::TREBLE),
        vec![Event::Chord(note(Step::C, 4, NoteValue::Whole))],
    )])]);
    let xml = assert_round_trips("layout_an_empty_layout_writes_no_defaults", &score);
    assert!(!xml.contains("<defaults>"), "{xml}");
    assert!(!xml.contains("<print"), "{xml}");
    let read = parse_score_with_layout(&xml).expect("the export reads back");
    assert_eq!(read.layout, SourceLayout::default());
}

/// Three bars of a `own` part, the second of them given to `theirs`, with a
/// drum on a known sound and one without in the bar of drums.
fn drummed(own: Instrument, theirs: Instrument) -> Score {
    let drums = |instrument: Instrument| instrument.is_drums();
    let mut part = whole_note_part("P1");
    part.instrument = Some(own);
    part.name = Some(own.row().name(NameLanguage::English).to_owned());
    let mut measures: Vec<Measure> = (1..=3)
        .map(|number| {
            let mut measure = part.staves[0].measures[0].clone();
            measure.number = number;
            measure
        })
        .collect();
    for (at, measure) in measures.iter_mut().enumerate() {
        let instrument = if at == 1 { theirs } else { own };
        if at > 0 {
            measure.attributes = Default::default();
            measure.attributes.switch = Some(InstrumentSwitch {
                instrument: Some(instrument),
                transpose: None,
                short: (at == 1).then(|| instrument.row().short_name(NameLanguage::English).into()),
            });
        }
        let was = if at == 2 { theirs } else { own };
        if at == 0 || drums(instrument) != drums(was) {
            measure.attributes.clef = Some(instrument.row().clefs[0]);
            // Drums are in an open key that is not printed, which a part of
            // drums states nowhere.
            let key = match drums(instrument) {
                false => Some((Key::Fifths(2), false)),
                true => (at > 0).then_some((Key::Fifths(0), true)),
            };
            measure.attributes.key_hidden = key.as_ref().is_some_and(|key| key.1);
            measure.attributes.key = key.map(|key| key.0);
        }
        if drums(instrument) {
            let struck = |sound| {
                let mut note = Note::placed(NotePlacement::Unpitched {
                    display: Some((Step::C, 5)),
                    sound,
                });
                note.head = otofu_model::NoteheadShape::Normal;
                note
            };
            let half = Duration::new(NoteValue::Half);
            measure.voices[0].events = [Some(38), None]
                .map(|sound| {
                    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), half);
                    chord.notes = vec![struck(sound)];
                    Event::Chord(chord)
                })
                .to_vec();
        }
    }
    part.staves[0].measures = measures;
    let mut score = Score {
        parts: vec![part],
        ..Score::default()
    };
    score.assign_ids();
    score
}

#[test]
fn switch_to_and_from_drums_survives() {
    for (name, own, theirs) in [
        (
            "drums_in_a_pitched_part",
            Instrument::Timpani,
            Instrument::DrumSet,
        ),
        (
            "pitches_in_a_drum_part",
            Instrument::DrumSet,
            Instrument::Timpani,
        ),
        (
            "pitches_in_a_percussion_part",
            Instrument::Percussion,
            Instrument::Timpani,
        ),
    ] {
        let score = drummed(own, theirs);
        assert_round_trips(name, &score);
    }
    // An instrument without a sound name is declared by nothing, and comes back
    // as the percussion its clef shows.
    let score = drummed(Instrument::Timpani, Instrument::Percussion);
    assert_round_trips("percussion_in_a_pitched_part", &score);
}

#[test]
fn switch_to_percussion_to_the_end_keeps_the_parts_instrument() {
    // Nothing names Percussion, so no change states an instrument, and the
    // name of the part does not tell it either.
    let mut score = drummed(Instrument::Timpani, Instrument::Percussion);
    score.parts[0].name = Some("Solo 1".to_owned());
    for staff in &mut score.parts[0].staves {
        staff.measures.truncate(2);
    }
    assert_round_trips("percussion_to_the_end", &score);
}

#[test]
fn switch_short_name_survives() {
    let mut score = fixture("instrument_switch");
    let flute = &mut score.parts[0].staves[0].measures;
    // A break shares the `<print>` of the name; nothing printed is not the
    // same as the part's own.
    flute[1].system_break = Some(Break::System);
    flute[1]
        .attributes
        .switch
        .as_mut()
        .expect("the piccolo")
        .short = Some(String::new());
    flute[3]
        .attributes
        .switch
        .as_mut()
        .expect("the way back")
        .short = Some("Fl. \u{266d}".to_owned());
    // Concert pitch after a transposing instrument has to be said.
    let clarinet = &mut score.parts[1].staves[0].measures;
    clarinet[3].attributes.switch = Some(InstrumentSwitch {
        instrument: Some(Instrument::Oboe),
        transpose: None,
        short: None,
    });

    let xml = assert_round_trips("instrument_switch_names", &score);
    assert!(xml.contains("<part-abbreviation-display print-object=\"no\"/>"));
    assert!(xml.contains("<chromatic>0</chromatic>"));

    // Without a declared instrument there is nothing for a change to name.
    score.parts[1].instrument = None;
    let xml = write_score(&score, &SourceLayout::default());
    assert_eq!(xml.matches("<instrument-change ").count(), 2);
}

#[test]
fn playing_marks_are_written_in_the_order_they_are_held() {
    use Articulation as A;
    let marked = |step, value, marks: &[Articulation]| {
        let mut chord = note(step, 5, value);
        chord.articulations = marks.to_vec();
        chord
    };
    // Every mark, the two MusicXML groups taking turns.
    let all = [
        A::Harmonic,
        A::Spiccato,
        A::OpenString,
        A::SoftAccent,
        A::ThumbPosition,
        A::Stress,
        A::SnapPizzicato,
        A::Unstress,
        A::Fingernails,
        A::Staccato,
        A::Stopped,
        A::HalfStopped,
        A::Open,
        A::BreathMark(BreathShape::Comma),
        A::DoubleTongue,
        A::TripleTongue,
    ];
    let mut fingered = marked(Step::E, NoteValue::Quarter, &all);
    fingered.notes.push(Note::new(Pitch::new(Step::G, 0, 5)));
    fingered.notes[0].fingering = Some(Fingering {
        text: "3".to_owned(),
        placement: None,
    });
    let mut cue = marked(Step::F, NoteValue::Quarter, &[A::Stopped, A::Stress]);
    cue.cue = true;
    // A note held over the barline keeps its marks where they were put.
    let tied = marked(Step::C, NoteValue::Half, &[A::Harmonic, A::Tenuto]);
    let held = marked(Step::C, NoteValue::Whole, &[A::Open]);
    let mut first = measure_of(
        1,
        Some(Clef::TREBLE),
        vec![
            Event::Chord(fingered),
            Event::Chord(cue),
            Event::Chord(tied),
        ],
    );
    let mut lower = Voice::new(2);
    lower.events.push(Event::Chord(marked(
        Step::A,
        NoteValue::Whole,
        &[A::Fingernails, A::DownBow],
    )));
    first.voices.push(lower);
    let strings = Part {
        source_id: "P1".to_owned(),
        staves: vec![Staff::new(vec![
            first,
            measure_of(2, None, vec![Event::Chord(held)]),
        ])],
        ..Part::default()
    };

    let horn = Part {
        source_id: "P2".to_owned(),
        transpose: Some(Transpose {
            chromatic: -7,
            diatonic: -4,
            octave_change: 0,
        }),
        staves: vec![Staff::new(vec![
            measure_of(
                1,
                Some(Clef::TREBLE),
                vec![Event::Chord(marked(
                    Step::G,
                    NoteValue::Whole,
                    &[A::Stopped, A::Accent, A::TripleTongue],
                ))],
            ),
            measure_of(
                2,
                None,
                vec![Event::Chord(marked(Step::G, NoteValue::Whole, &[A::Open]))],
            ),
        ])],
        ..Part::default()
    };

    let drum = |marks: &[Articulation]| {
        Event::Chord(Chord {
            notes: vec![Note::placed(NotePlacement::Unpitched {
                display: None,
                sound: Some(42),
            })],
            articulations: marks.to_vec(),
            ..note(Step::C, 4, NoteValue::Whole)
        })
    };
    let drums = Part {
        source_id: "P3".to_owned(),
        staves: vec![Staff::new(vec![
            measure_of(1, Some(Clef::PERCUSSION), vec![drum(&[A::Stopped])]),
            measure_of(2, None, vec![drum(&[A::HalfStopped, A::Accent])]),
        ])],
        ..Part::default()
    };

    let mut score = Score {
        parts: vec![strings, horn, drums],
        ..Score::default()
    };
    score.assign_ids();
    let end = |measure: usize, event: usize| {
        score.parts[0].staves[0].measures[measure].voices[0].events[event].ids()[1]
    };
    let tie = Spanner::new(SpannerKind::Tie, end(0, 2), end(1, 0));
    score.parts[0].spanners.push(tie);
    score.assign_ids();
    assert_round_trips(
        "playing_marks_are_written_in_the_order_they_are_held",
        &score,
    );
}

#[test]
fn slash_styles_round_trip() {
    let styled = |number, clef, style| {
        let notes = vec![Event::Chord(note(Step::C, 5, NoteValue::Whole))];
        let mut measure = measure_of(number, clef, notes);
        measure.style = style;
        measure
    };
    let score = score_of(vec![Staff::new(vec![
        styled(1, Some(Clef::TREBLE), Some(BarStyle::Slashes)),
        styled(2, None, Some(BarStyle::Rhythm)),
        styled(3, None, None),
    ])]);
    assert_round_trips("slash_styles_round_trip", &score);
}
