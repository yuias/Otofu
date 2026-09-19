//! Import tests over hand-written MusicXML fixtures.

use std::collections::HashMap;
use std::path::Path;

use otofu_model::{
    Accidental, Articulation, Barline, BeamAction, Beats, Chord, Clef, ClefShape, Direction,
    DirectionKind, Duration, EndingStop, Event, GroupSymbol, Hairpin, Id, Key, Note, NotePlacement,
    NoteValue, NoteheadShape, Part, Pitch, Placement, Rest, Score, SpannerKind, StemDirection,
    Step, TimeSignature, TimeSymbol, Transpose,
};
use otofu_musicxml::{MusicXmlError, parse_score};

fn common() -> TimeSignature {
    TimeSignature::new(4, 4)
}

fn waltz() -> TimeSignature {
    TimeSignature::new(3, 4)
}

fn parse(xml: &str) -> Score {
    parse_score(xml).expect("the fixture should be readable")
}

/// The pitch of a note the test knows to be pitched.
fn pitched(note: &Note) -> Pitch {
    note.pitch().expect("a pitched note")
}

fn chord(event: &Event) -> &Chord {
    match event {
        Event::Chord(chord) => chord,
        other => panic!("expected a chord, found {other:?}"),
    }
}

/// What a curve draws, the side it takes, and where each of its ends sits: the
/// staff, and the position within that staff's voice.
type Curve = (
    SpannerKind,
    Option<Placement>,
    (usize, usize),
    (usize, usize),
);

/// A part's curves, as the places their ends sit rather than the ids they name.
///
/// A place is the staff and the position within its voice, which is what a
/// test can state; the ids themselves are whatever the score handed out.
fn curves(part: &Part) -> Vec<Curve> {
    let mut at: HashMap<Id, (usize, usize)> = HashMap::new();
    for (staff_index, staff) in part.staves.iter().enumerate() {
        for measure in &staff.measures {
            for voice in &measure.voices {
                for (index, event) in voice.events.iter().enumerate() {
                    let Event::Chord(chord) = event else { continue };
                    let place = (staff_index, index);
                    at.insert(chord.id, place);
                    for note in &chord.notes {
                        at.insert(note.id, place);
                    }
                    for grace in &chord.graces {
                        for note in &grace.notes {
                            at.insert(note.id, place);
                        }
                    }
                }
            }
        }
    }
    let mut found: Vec<_> = part
        .spanners
        .iter()
        .map(|spanner| {
            let place = |id| *at.get(&id).expect("a spanner end that is in the part");
            (
                spanner.kind,
                spanner.placement,
                place(spanner.from),
                place(spanner.to),
            )
        })
        .collect();
    // Gathering order is not something a source states.
    found.sort_by_key(|(kind, _, from, to)| (*from, *to, *kind));
    found
}

fn rest(event: &Event) -> &Rest {
    match event {
        Event::Rest(rest) => rest,
        other => panic!("expected a rest, found {other:?}"),
    }
}

#[test]
fn reads_a_single_staff_single_voice_measure() {
    let score = parse(include_str!("fixtures/single_voice.musicxml"));

    assert_eq!(score.info.title.as_deref(), Some("Study & Prelude"));
    assert_eq!(score.info.composer.as_deref(), Some("A Composer"));

    let part = &score.parts[0];
    assert_eq!(part.source_id, "P1");
    assert_eq!(part.name.as_deref(), Some("Flute"));
    assert_eq!(part.abbreviation.as_deref(), Some("Fl."));
    assert_eq!(part.staves.len(), 1);

    let measure = &part.staves[0].measures[0];
    assert_eq!(measure.number, 1);
    assert_eq!(measure.attributes.clef, Some(Clef::TREBLE));
    assert_eq!(measure.attributes.key, Some(Key::Fifths(2)));
    let time = measure.attributes.time.as_ref().expect("a time signature");
    assert_eq!(
        (time.beats(), time.beat_type(), time.symbol()),
        (4, 4, TimeSymbol::Common)
    );
    assert_eq!(measure.right_barline, Barline::Final);
    assert_eq!(measure.length(&common()), Beats::new(1, 1));

    assert_eq!(measure.voices.len(), 1);
    let voice = &measure.voices[0];
    assert_eq!(voice.number, 1);
    assert_eq!(voice.events.len(), 3);

    let first = chord(&voice.events[0]);
    assert_eq!(first.duration, Duration::new(NoteValue::Quarter));
    assert_eq!(first.notes.len(), 1);
    assert_eq!(pitched(&first.notes[0]).step, Step::C);
    assert_eq!(pitched(&first.notes[0]).octave, 4);

    let third = chord(&voice.events[2]);
    assert_eq!(third.duration, Duration::new(NoteValue::Half));
    assert_eq!(third.stem, StemDirection::Up);

    assert_eq!(
        curves(&score.parts[0]),
        vec![(SpannerKind::Tie, None, (0, 1), (0, 2))]
    );
}

#[test]
fn reads_a_score_from_a_file() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/single_voice.musicxml");
    let score = otofu_musicxml::read_file(&path).expect("the fixture should be readable");
    assert_eq!(score.measure_count(), 1);
    assert_eq!(score.info.composer.as_deref(), Some("A Composer"));
}

#[test]
fn reads_dots_rests_and_accidentals() {
    let score = parse(include_str!("fixtures/dots_rests_accidentals.musicxml"));
    assert_eq!(
        score.info.title.as_deref(),
        Some("Dots, Rests and Accidentals")
    );

    let measures = &score.parts[0].staves[0].measures;
    let first = &measures[0];
    assert_eq!(first.right_barline, Barline::Double);
    assert_eq!(first.length(&waltz()), Beats::new(3, 4));

    let events = &first.voices[0].events;
    // The grace note carries no duration and is dropped.
    assert_eq!(events.len(), 3);

    let dotted = chord(&events[0]);
    assert_eq!(dotted.duration, Duration::dotted(NoteValue::Quarter, 1));
    assert_eq!(dotted.notes[0].accidental, Some(Accidental::Sharp));
    assert_eq!(pitched(&dotted.notes[0]).alter_quarters, 2);
    assert_eq!(pitched(&dotted.notes[0]).step, Step::F);

    let eighth_rest = rest(&events[1]);
    assert_eq!(eighth_rest.duration, Duration::new(NoteValue::Eighth));
    assert_ne!(eighth_rest.duration, Duration::Measure);

    // The last note has no <type>, so its value comes from the tick count.
    let derived = chord(&events[2]);
    assert_eq!(derived.duration, Duration::new(NoteValue::Quarter));
    assert_eq!(derived.notes[0].accidental, Some(Accidental::Flat));

    // A non-numeric measure number falls back to the running counter.
    let second = &measures[1];
    assert_eq!(second.number, 2);
    // The source writes the bar's rest as a half note, which is not how long
    // three quarters is; `measure="yes"` is what it means and what is kept.
    let full_measure = rest(&second.voices[0].events[0]);
    assert_eq!(full_measure.duration, Duration::Measure);
    assert_eq!(second.length(&waltz()), Beats::new(3, 4));
}

#[test]
fn merges_chord_notes_into_one_event() {
    let score = parse(include_str!("fixtures/chord.musicxml"));
    let measure = &score.parts[0].staves[0].measures[0];
    assert_eq!(
        measure.attributes.clef,
        Some(Clef {
            shape: ClefShape::G,
            line: 2,
            octave_change: -1
        })
    );

    let events = &measure.voices[0].events;
    assert_eq!(events.len(), 2);

    let triad = chord(&events[0]);
    assert_eq!(triad.stem, StemDirection::Down);
    let steps: Vec<Step> = triad.notes.iter().map(|note| pitched(note).step).collect();
    assert_eq!(steps, vec![Step::C, Step::E, Step::G]);

    assert_eq!(chord(&events[1]).notes.len(), 1);
    assert_eq!(measure.length(&common()), Beats::new(1, 1));
}

#[test]
fn splits_a_two_staff_part_into_voices() {
    let score = parse(include_str!("fixtures/piano_two_staves.musicxml"));
    let part = &score.parts[0];
    assert_eq!(part.staves.len(), 2);

    let upper = &part.staves[0].measures[0];
    let lower = &part.staves[1].measures[0];
    assert_eq!(upper.attributes.clef, Some(Clef::TREBLE));
    assert_eq!(lower.attributes.clef, Some(Clef::BASS));
    // Key and time apply to the whole part, clefs to one staff each.
    assert_eq!(upper.attributes.key, lower.attributes.key);
    assert_eq!(upper.attributes.key, Some(Key::Fifths(-1)));
    assert_eq!(upper.attributes.time, lower.attributes.time);

    let numbers: Vec<u8> = upper.voices.iter().map(|voice| voice.number).collect();
    assert_eq!(numbers, vec![1, 2]);
    assert_eq!(upper.voices[0].events.len(), 2);
    assert_eq!(upper.voices[1].events.len(), 1);
    assert_eq!(
        chord(&upper.voices[1].events[0]).duration,
        Duration::new(NoteValue::Whole)
    );
    assert_eq!(upper.length(&common()), Beats::new(1, 1));

    let numbers: Vec<u8> = lower.voices.iter().map(|voice| voice.number).collect();
    assert_eq!(numbers, vec![5]);
    assert_eq!(lower.voices[0].events.len(), 2);
    rest(&lower.voices[0].events[0]);
    assert_eq!(
        pitched(&chord(&lower.voices[0].events[1]).notes[0]).alter_quarters,
        -2
    );
}

#[test]
fn pairs_slurs_by_the_number_the_source_numbered_them_with() {
    let score = parse(include_str!("fixtures/slurs.musicxml"));

    // Two curves, the second beginning on the chord the first ends on. The
    // side is taken from the end that opens the curve, which is where a source
    // states it.
    assert_eq!(
        curves(&score.parts[0]),
        vec![
            (SpannerKind::Slur, Some(Placement::Above), (0, 0), (0, 2)),
            (SpannerKind::Slur, None, (0, 2), (0, 3)),
        ]
    );
}

#[test]
fn an_end_whose_partner_never_arrives_makes_no_curve() {
    let score = parse(include_str!("fixtures/orphan_spanners.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];
    assert_eq!(voice.events.len(), 3);

    // The first chord closes a slur that the grace note in front of it opened,
    // and a tie that nothing opened at all. A grace's slur is not read, so
    // neither has a partner and neither becomes a curve; the slur whose two
    // ends both survived is the only one left.
    assert_eq!(
        curves(&score.parts[0]),
        vec![(SpannerKind::Slur, None, (0, 1), (0, 2))]
    );
}

#[test]
fn a_tie_survives_leaving_one_staff_of_a_part_and_landing_on_another() {
    let score = parse(include_str!("fixtures/cross_staff_tie.musicxml"));

    // Ends used to be paired within one staff, so neither of these ever saw
    // its partner and both were dropped: the tie did not survive reading.
    assert_eq!(
        curves(&score.parts[0]),
        vec![(SpannerKind::Tie, None, (0, 0), (1, 1))]
    );
}

#[test]
fn reads_articulations_in_the_order_they_were_written() {
    let score = parse(include_str!("fixtures/articulations.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    assert_eq!(
        chord(&voice.events[0]).articulations,
        vec![Articulation::Staccato, Articulation::Marcato]
    );
    // A mark the model does not describe is skipped, and the rest still read.
    assert_eq!(
        chord(&voice.events[1]).articulations,
        vec![Articulation::Tenuto]
    );
}

#[test]
fn a_moved_cursor_leaves_a_hole_that_is_held_open() {
    let score = parse(include_str!("fixtures/cursor_moves.musicxml"));
    let measure = &score.parts[0].staves[0].measures[0];

    // Voice 1 skips beats two and three with a <forward>, so the notes on
    // either side of the hole have to stay two beats apart.
    let first = &measure.voices[0];
    assert_eq!(first.events.len(), 3);
    assert!(!rest(&first.events[1]).visible);
    assert_eq!(
        rest(&first.events[1]).duration.whole_notes(&common()),
        Beats::new(1, 2)
    );
    assert_eq!(first.length(&common()), Beats::new(1, 1));

    // Voice 2 enters on the third beat, after a backup that stops short of the
    // measure start.
    let second = &measure.voices[1];
    assert_eq!(second.events.len(), 2);
    assert!(!rest(&second.events[0]).visible);
    assert_eq!(
        rest(&second.events[0]).duration.whole_notes(&common()),
        Beats::new(1, 2)
    );
    assert_eq!(second.length(&common()), Beats::new(1, 1));
}

#[test]
fn reads_the_families_a_part_list_brackets() {
    let score = parse(include_str!("fixtures/part_groups.musicxml"));
    assert_eq!(score.parts.len(), 5);
    assert_eq!(score.groups.len(), 2);

    let woodwind = &score.groups[0];
    assert_eq!((woodwind.first, woodwind.end), (0, 2));
    assert_eq!(woodwind.symbol, GroupSymbol::Bracket);
    assert_eq!(woodwind.name.as_deref(), Some("Woodwind"));
    assert!(woodwind.barline);

    // The second group reuses number 1, so it can only be read by walking the
    // list in order rather than by matching the numbers up.
    let keyboards = &score.groups[1];
    assert_eq!((keyboards.first, keyboards.end), (2, 4));
    assert_eq!(keyboards.symbol, GroupSymbol::Brace);
    // MusicXML's default is that barlines stop at each part.
    assert!(!keyboards.barline);

    // The ungrouped part is in nothing.
    assert!(!score.groups.iter().any(|group| group.contains(4)));
}

#[test]
fn reads_directions_onto_the_note_they_stand_in_front_of() {
    let score = parse(include_str!("fixtures/directions.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    assert_eq!(
        chord(&voice.events[0]).directions,
        vec![
            Direction {
                kind: DirectionKind::Words {
                    text: "Andante".into(),
                    italic: false,
                    bold: false,
                },
                placement: Some(Placement::Above),
            },
            Direction {
                kind: DirectionKind::Dynamic("pp".into()),
                placement: Some(Placement::Below),
            },
        ]
    );

    // A hairpin and a dynamic can stand against the same note; the dynamic is
    // spelled out here by `other-dynamics`. The direction written after the
    // last note of the bar has nothing later to wait for, so the end-of-bar
    // rule lands it here too.
    assert_eq!(
        chord(&voice.events[1]).directions,
        vec![
            Direction {
                kind: DirectionKind::HairpinStart {
                    number: 1,
                    shape: Hairpin::Crescendo,
                },
                placement: None,
            },
            Direction {
                kind: DirectionKind::Dynamic("sffz".into()),
                placement: None,
            },
            Direction {
                kind: DirectionKind::Words {
                    text: "nothing follows".into(),
                    italic: false,
                    bold: false,
                },
                placement: None,
            },
        ]
    );

    assert_eq!(voice.events.len(), 2);
}

#[test]
fn a_direction_written_after_the_last_note_lands_on_it() {
    let score = parse(include_str!("fixtures/directions_placed.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];
    assert_eq!(voice.number, 1);

    assert_eq!(
        chord(&voice.events[0]).directions,
        vec![Direction {
            kind: DirectionKind::HairpinStart {
                number: 1,
                shape: Hairpin::Crescendo,
            },
            placement: None,
        }]
    );

    // `<offset>2</offset>` moves the dynamic past C5 and onto D5; `dolce`,
    // written in front of D5 with no offset, lands there too. The hairpin
    // stop, written after D5 with nothing later in the bar, is carried by
    // the end-of-bar rule to the same event: D5 was read before voice 2's
    // F4 at the same onset, so it keeps the staff's `latest` slot.
    assert_eq!(
        chord(&voice.events[1]).directions,
        vec![
            Direction {
                kind: DirectionKind::Dynamic("mf".into()),
                placement: None,
            },
            Direction {
                kind: DirectionKind::Words {
                    text: "dolce".into(),
                    italic: false,
                    bold: false,
                },
                placement: None,
            },
            Direction {
                kind: DirectionKind::HairpinStop { number: 1 },
                placement: None,
            },
        ]
    );
}

#[test]
fn a_direction_is_not_taken_by_a_voice_that_starts_earlier() {
    let score = parse(include_str!("fixtures/directions_placed.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[1];
    assert_eq!(voice.number, 2);
    assert_eq!(voice.events.len(), 2);

    for event in &voice.events {
        assert_eq!(chord(event).directions, Vec::new());
    }
}

#[test]
fn a_direction_on_a_staff_with_nothing_to_mark_waits_for_the_next_bar() {
    let score = parse(include_str!("fixtures/directions_placed.musicxml"));
    let voice = &score.parts[0].staves[1].measures[1].voices[0];
    assert_eq!(voice.number, 5);

    assert_eq!(
        chord(&voice.events[0]).directions,
        vec![Direction {
            kind: DirectionKind::Words {
                text: "sempre".into(),
                italic: false,
                bold: false,
            },
            placement: None,
        }]
    );
}

#[test]
fn a_negative_offset_past_the_bar_start_clamps_to_the_cursor() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type></note>\
        <direction><direction-type><words>late</words></direction-type><offset>-100</offset></direction>\
        <backup><duration>1</duration></backup>\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>2</voice><type>quarter</type></note>\
        <note><pitch><step>F</step><octave>4</octave></pitch><duration>1</duration><voice>2</voice><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let staff = &score.parts[0].staves[0].measures[0];

    // The offset is read with the cursor at 1/4 (after C4); the huge negative
    // value would put it before the bar start, so it clamps to the cursor
    // rather than to zero. Voice 2's E4, read after a `<backup>` back to
    // onset 0, is too early to take it — clamping to zero would have let it;
    // F4, at onset 1/4, is the one that does.
    assert_eq!(chord(&staff.voices[0].events[0]).directions, Vec::new());
    assert_eq!(chord(&staff.voices[1].events[0]).directions, Vec::new());
    assert_eq!(
        chord(&staff.voices[1].events[1]).directions,
        vec![Direction {
            kind: DirectionKind::Words {
                text: "late".into(),
                italic: false,
                bold: false,
            },
            placement: None,
        }]
    );
}

#[test]
fn an_offset_read_before_divisions_is_known_reads_as_zero() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <direction><direction-type><words>early</words></direction-type><offset>4</offset></direction>\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    // The direction is read before any `<divisions>` has been seen, so its
    // offset cannot be converted and reads as zero: it lands on C4, not — as
    // a genuine one-quarter offset would — on D4.
    assert_eq!(
        chord(&voice.events[0]).directions,
        vec![Direction {
            kind: DirectionKind::Words {
                text: "early".into(),
                italic: false,
                bold: false,
            },
            placement: None,
        }]
    );
    assert_eq!(chord(&voice.events[1]).directions, Vec::new());
}

#[test]
fn a_direction_carried_across_two_empty_bars_waits_for_the_staffs_first_note() {
    let xml = "<score-partwise><part id=\"P1\">\
        <measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <direction><direction-type><words>later</words></direction-type><staff>2</staff></direction>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure>\
        <measure number=\"2\">\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure>\
        <measure number=\"3\">\
        <note><staff>2</staff><pitch><step>E</step><octave>3</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure>\
        </part></score-partwise>";
    let score = parse(xml);

    // Staff 2 has nothing in bars 1 or 2, so the direction rides through both
    // untouched and only lands where staff 2 finally produces an event.
    let staff2 = &score.parts[0].staves[1].measures;
    assert!(staff2[0].voices.is_empty());
    assert!(staff2[1].voices.is_empty());
    assert_eq!(
        chord(&staff2[2].voices[0].events[0]).directions,
        vec![Direction {
            kind: DirectionKind::Words {
                text: "later".into(),
                italic: false,
                bold: false,
            },
            placement: None,
        }]
    );
}

#[test]
fn an_absurd_offset_does_not_panic() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        <direction><direction-type><words>huge</words></direction-type>\
        <offset>9223372036854775807</offset></direction>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);

    // The offset is read with the cursor at 1/4 (after C4), the one place an
    // unclamped conversion would land on the same denominator as the cursor
    // and overflow adding them; the clamp keeps this from panicking. Where
    // the direction lands is not the point.
    let voice = &score.parts[0].staves[0].measures[0].voices[0];
    assert_eq!(voice.events.len(), 2);
}

#[test]
fn reads_a_repeated_section_with_two_endings() {
    let score = parse(include_str!("fixtures/repeats.musicxml"));
    let measures = &score.parts[0].staves[0].measures;

    assert_eq!(measures[0].left_barline, Some(Barline::RepeatStart));
    assert_eq!(measures[1].right_barline, Barline::RepeatEnd);
    // The last time is not repeated, so its own barline stands.
    assert_eq!(measures[2].right_barline, Barline::Final);

    // Read as the source states it. Only a backward repeat is played a number
    // of times, so the forward one at the start carries no count.
    assert_eq!(measures[0].repeat_times, None);
    assert_eq!(measures[1].repeat_times, Some(3));
    assert_eq!(measures[2].repeat_times, None);

    let brackets: Vec<(Option<&Vec<u8>>, Option<EndingStop>)> = measures
        .iter()
        .map(|measure| (measure.ending_start.as_ref(), measure.ending_stop))
        .collect();
    assert_eq!(
        brackets,
        vec![
            (None, None),
            (Some(&vec![1]), Some(EndingStop::Hooked)),
            (Some(&vec![2]), Some(EndingStop::Open)),
        ]
    );
}

#[test]
fn reads_a_multiple_rest_over_measures_the_source_left_empty() {
    let score = parse(include_str!("fixtures/multiple_rest.musicxml"));
    let measures = &score.parts[0].staves[0].measures;
    assert_eq!(measures.len(), 6);

    // Declared on the measure the rest starts at, and nowhere else.
    let declared: Vec<Option<u32>> = measures
        .iter()
        .map(|measure| measure.multiple_rest)
        .collect();
    assert_eq!(declared, vec![None, Some(4), None, None, None, None]);

    // The measures it covers hold nothing at all, which is exactly why the
    // declaration has to be read.
    assert!(
        measures[1..5]
            .iter()
            .all(|measure| measure.voices.is_empty())
    );
    assert!(!measures[5].voices.is_empty());
}

#[test]
fn folds_grace_notes_into_the_note_they_ornament() {
    let score = parse(include_str!("fixtures/grace_notes.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    // Two notes, not four: a grace takes no time, so it takes no place in the
    // voice either.
    assert_eq!(voice.events.len(), 2);

    let first = chord(&voice.events[0]);
    assert_eq!(first.graces.len(), 1);
    assert!(first.graces[0].slash);
    assert_eq!(first.graces[0].value, NoteValue::Eighth);
    assert_eq!(pitched(&first.graces[0].notes[0]).step, Step::B);

    // The slur the source wrote from the grace to its principal is consumed:
    // the small slur is drawn either way, and a surviving end would have had
    // no event left to hang on.
    assert!(curves(&score.parts[0]).is_empty());

    let second = chord(&voice.events[1]);
    let graces: Vec<(Step, Option<Accidental>, bool)> = second
        .graces
        .iter()
        .map(|grace| {
            (
                pitched(&grace.notes[0]).step,
                grace.notes[0].accidental,
                grace.slash,
            )
        })
        .collect();
    assert_eq!(
        graces,
        vec![
            (Step::D, Some(Accidental::Sharp), false),
            (Step::E, None, false),
        ]
    );
    assert!(
        second
            .graces
            .iter()
            .all(|grace| grace.value == NoteValue::Sixteenth)
    );

    // A `<chord/>` on a grace adds to the one before it rather than starting
    // another, exactly as it does on a full-sized note.
    let steps: Vec<Step> = second.graces[1]
        .notes
        .iter()
        .map(|note| pitched(note).step)
        .collect();
    assert_eq!(steps, vec![Step::E, Step::G]);
}

#[test]
fn reads_the_pedal_going_down_and_coming_up() {
    let score = parse(include_str!("fixtures/pedal.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    let kinds: Vec<&DirectionKind> = voice
        .events
        .iter()
        .flat_map(|event| &chord(event).directions)
        .map(|direction| &direction.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            &DirectionKind::PedalDown { line: true },
            &DirectionKind::PedalChange,
            &DirectionKind::PedalUp,
        ]
    );
}

#[test]
fn reads_a_triplet_from_a_time_modification() {
    let score = parse(include_str!("fixtures/triplet.musicxml"));
    let measures = &score.parts[0].staves[0].measures;

    let voice = &measures[0].voices[0];
    assert_eq!(voice.events.len(), 3);
    for event in &voice.events {
        let duration = chord(event).duration;
        assert_eq!(duration.value(), Some(NoteValue::Eighth));
        let tuplet = duration.tuplet().expect("a tuplet ratio");
        assert_eq!((tuplet.actual, tuplet.normal), (3, 2));
        assert_eq!(duration.whole_notes(&common()), Beats::new(1, 12));
    }
    assert_eq!(voice.length(&common()), Beats::new(1, 4));

    // The first note of the second measure has no <type>, so the tuplet has to
    // be divided out of its tick count to recover the written value.
    let voice = &measures[1].voices[0];
    assert_eq!(
        chord(&voice.events[0]).duration.value(),
        Some(NoteValue::Eighth)
    );
    assert_eq!(
        chord(&voice.events[1]).duration.value(),
        Some(NoteValue::Quarter)
    );
    assert_eq!(voice.length(&common()), Beats::new(1, 4));
}

#[test]
fn derives_a_value_from_an_unquantised_duration() {
    let score = parse(include_str!("fixtures/unquantised_duration.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    assert_eq!(events.len(), 2);

    // Just short of a quarter note, so the longest value that still fits is an
    // eighth. Recovering the quarter the player meant is quantisation's job.
    assert_eq!(chord(&events[0]).duration, Duration::new(NoteValue::Eighth));
    assert_eq!(
        chord(&events[1]).duration,
        Duration::new(NoteValue::Quarter)
    );
}

#[test]
fn clamps_a_duration_no_written_value_can_express() {
    let score = parse(include_str!("fixtures/short_duration.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    assert_eq!(events.len(), 2);
    for event in events {
        assert_eq!(
            chord(event).duration,
            Duration::new(NoteValue::TwoHundredFiftySixth)
        );
    }
}

#[test]
fn rejects_a_note_that_gives_no_length_at_all() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch></note>\
        </measure></part></score-partwise>";
    let error = parse_score(xml).expect_err("neither a duration nor a type is recoverable");
    assert!(matches!(error, MusicXmlError::NoteWithoutLength { .. }));
    assert!(error.to_string().contains("no <duration>"));
}

#[test]
fn reads_explicit_beams() {
    let score = parse(include_str!("fixtures/beams.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    let beams: Vec<&[BeamAction]> = events
        .iter()
        .map(|event| chord(event).beams.as_slice())
        .collect();
    assert_eq!(
        beams,
        vec![
            &[BeamAction::Begin, BeamAction::Begin][..],
            &[BeamAction::Continue, BeamAction::Continue][..],
            // The missing level 1 beam becomes a continuation, so that position
            // n in the vector is still beam level n + 1.
            &[BeamAction::Continue, BeamAction::Continue][..],
            &[BeamAction::End, BeamAction::End][..],
            &[BeamAction::Begin, BeamAction::ForwardHook][..],
            // The unreadable level 2 beam leaves no level 2 behind.
            &[BeamAction::End][..],
        ]
    );
}

#[test]
fn reads_a_beam_written_on_a_chord_note() {
    let score = parse(include_str!("fixtures/chord_beam.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    assert_eq!(events.len(), 2);

    let triad = chord(&events[0]);
    assert_eq!(triad.notes.len(), 2);
    assert_eq!(triad.beams, vec![BeamAction::Begin]);
    assert_eq!(chord(&events[1]).beams, vec![BeamAction::End]);
}

#[test]
fn leaves_beams_empty_when_the_source_spells_none() {
    let score = parse(include_str!("fixtures/single_voice.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    assert!(chord(&events[0]).beams.is_empty());
}

#[test]
fn rejects_a_timewise_score() {
    let error = parse_score(include_str!("fixtures/timewise.musicxml"))
        .expect_err("score-timewise is not supported");
    assert!(matches!(error, MusicXmlError::TimewiseNotSupported));
    assert!(error.to_string().contains("score-partwise"));
}

#[test]
fn rejects_malformed_xml() {
    let error = parse_score("<score-partwise><part-list></score-partwise>")
        .expect_err("mismatched end tags are not recoverable");
    assert!(matches!(error, MusicXmlError::Xml(_)));
}

#[test]
fn rejects_an_unknown_root_element() {
    let error = parse_score("<opus><opus-link/></opus>").expect_err("an opus is not a score");
    assert!(matches!(error, MusicXmlError::UnexpectedRoot(name) if name == "opus"));
}

#[test]
fn a_hole_no_note_value_expresses_is_held_open_exactly() {
    // A third of a quarter is not any run of note values: padding it with the
    // longest that fits, over and over, always leaves something behind.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">        <attributes><divisions>3</divisions></attributes>        <note><pitch><step>C</step><octave>4</octave></pitch><duration>3</duration></note>        <forward><duration>1</duration></forward>        <note><pitch><step>D</step><octave>4</octave></pitch><duration>3</duration></note>        </measure></part></score-partwise>";
    let score = parse(xml);
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    assert_eq!(voice.length(&common()), Beats::new(7, 12));
    let residual = voice
        .events
        .iter()
        .filter_map(|event| match event.duration() {
            Duration::Exact(beats) => Some(beats),
            _ => None,
        })
        .next()
        .expect("the remainder no value covers");
    assert!(residual > Beats::from_integer(0));
    assert!(residual < NoteValue::TwoHundredFiftySixth.whole_notes());
}

#[test]
fn reads_a_key_that_names_its_own_accidentals() {
    let score = parse(include_str!("fixtures/custom_key.musicxml"));
    let measure = &score.parts[0].staves[0].measures[0];
    assert_eq!(
        measure.attributes.key,
        Some(Key::Custom(vec![
            (Step::B, Accidental::Flat),
            (Step::E, Accidental::Flat),
            (Step::F, Accidental::Sharp),
        ]))
    );
}

#[test]
fn reads_an_unpitched_note_instead_of_dropping_it() {
    let score = parse(include_str!("fixtures/percussion.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];
    assert_eq!(voice.events.len(), 2, "neither drum was dropped");

    let placed = chord(&voice.events[0]).notes[0].placement;
    assert_eq!(
        placed,
        NotePlacement::Unpitched {
            display: Some((Step::C, 5))
        }
    );
    assert_eq!(placed.pitch(), None, "a drum does not sound at a pitch");
    // A cymbal is written with an X, which the note carries and the value does
    // not.
    assert_eq!(chord(&voice.events[0]).notes[0].head, NoteheadShape::X);
    assert_eq!(chord(&voice.events[1]).notes[0].head, NoteheadShape::Normal);

    // A note that says nothing about where it goes takes the middle line.
    assert_eq!(
        chord(&voice.events[1]).notes[0].placement,
        NotePlacement::Unpitched { display: None }
    );
}

#[test]
fn reads_an_additive_metre_and_no_metre_at_all() {
    let score = parse(include_str!("fixtures/metres.musicxml"));
    let measures = &score.parts[0].staves[0].measures;

    let additive = measures[0]
        .attributes
        .time
        .as_ref()
        .expect("a time signature");
    // Written as 3+2, so it stays two groups rather than being flattened to a
    // five that says nothing about where the beats fall.
    assert_eq!(additive.groups(), &[3, 2]);
    assert_eq!(additive.beats(), 5);
    assert_eq!(additive.measure_length(), Beats::new(5, 8));

    let free = measures[1]
        .attributes
        .time
        .as_ref()
        .expect("senza misura is a metre, not the absence of one");
    assert_eq!(*free, TimeSignature::Free);
    assert!(!free.is_printed());
}

#[test]
fn reads_what_a_transposing_part_sounds() {
    let score = parse(include_str!("fixtures/clarinet.musicxml"));
    let clarinet = &score.parts[0];
    let cello = &score.parts[1];

    assert_eq!(
        clarinet.transpose,
        Some(Transpose {
            chromatic: -2,
            diatonic: -1,
            octave_change: 0,
        })
    );
    assert_eq!(cello.transpose, None, "a cello is at concert pitch");

    // The written note is what the model holds; the transposition is asked
    // for, never applied on the way in.
    let written = pitched(&chord(&clarinet.staves[0].measures[0].voices[0].events[0]).notes[0]);
    assert_eq!(written, Pitch::new(Step::C, 0, 4));
    assert_eq!(clarinet.sounding(written), written.midi_number() - 2);
    assert_eq!(cello.sounding(written), written.midi_number());
}

#[test]
fn rejects_a_duration_without_divisions() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <note><rest/><duration>4</duration></note></measure></part></score-partwise>";
    let error = parse_score(xml).expect_err("a tick count without divisions means nothing");
    assert!(matches!(error, MusicXmlError::MissingDivisions { .. }));
}

#[test]
fn rejects_a_truncated_document() {
    let error = parse_score("<score-partwise><part-list>")
        .expect_err("the document ends before the part list closes");
    assert!(matches!(error, MusicXmlError::UnexpectedEof { element } if element == "part-list"));
}

#[test]
fn rejects_an_empty_document() {
    let error = parse_score("<?xml version=\"1.0\"?>").expect_err("there is no score here");
    assert!(matches!(error, MusicXmlError::EmptyDocument));
}

#[test]
fn divisions_may_change_between_bars() {
    let xml = "<score-partwise><part id=\"P1\">\
        <measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure>\
        <measure number=\"2\">\
        <attributes><divisions>4</divisions></attributes>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>4</duration><type>quarter</type></note>\
        <backup><duration>4</duration></backup>\
        <note><voice>2</voice><pitch><step>E</step><octave>4</octave></pitch><duration>4</duration><type>quarter</type></note>\
        </measure>\
        </part></score-partwise>";
    let score = parse(xml);
    let measures = &score.parts[0].staves[0].measures;

    // Bar 1 is read under divisions 1, bar 2 under divisions 4; a quarter note
    // still reads as one quarter either way.
    assert_eq!(measures[0].voices[0].length(&common()), Beats::new(1, 4));
    let second = &measures[1];
    assert_eq!(second.voices[0].length(&common()), Beats::new(1, 4));
    let voice_two = &second.voices[1];
    assert_eq!(voice_two.length(&common()), Beats::new(1, 4));
    // The backup returns the cursor to exactly where voice 2 starts, so
    // nothing pads the front of its only event.
    assert_eq!(voice_two.events.len(), 1);
    assert_eq!(pitched(&chord(&voice_two.events[0]).notes[0]).step, Step::E);
}

#[test]
fn several_attribute_blocks_in_one_bar_merge() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        <attributes><clef number=\"2\"><sign>F</sign><line>4</line></clef></attributes>\
        <note><staff>2</staff><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];
    assert_eq!(part.staves.len(), 2);
    assert_eq!(part.staves[1].measures[0].attributes.clef, Some(Clef::BASS));

    // The note read before the second <attributes> block is still there.
    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 1);
    let written = pitched(&chord(&upper.events[0]).notes[0]);
    assert_eq!((written.step, written.octave), (Step::C, 4));
}

#[test]
fn a_chord_note_after_a_backup_joins_its_own_voice() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        <backup><duration>1</duration></backup>\
        <note><chord/><pitch><step>F</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    // Invalid MusicXML — a <chord/> right after a <backup> — still joins the
    // last event of its own voice rather than starting a new one, and leaves
    // the cursor untouched.
    assert_eq!(voice.events.len(), 2);
    let steps: Vec<Step> = chord(&voice.events[1])
        .notes
        .iter()
        .map(|note| pitched(note).step)
        .collect();
    assert_eq!(steps, vec![Step::D, Step::F]);
    assert_eq!(voice.length(&common()), Beats::new(1, 2));
}

#[test]
fn a_pickup_bar_keeps_its_number_and_length() {
    let xml = "<score-partwise><part id=\"P1\">\
        <measure number=\"0\" implicit=\"yes\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure>\
        <measure number=\"1\">\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>4</duration><type>whole</type></note>\
        </measure>\
        </part></score-partwise>";
    let score = parse(xml);
    let measures = &score.parts[0].staves[0].measures;

    let numbers: Vec<u32> = measures.iter().map(|measure| measure.number).collect();
    assert_eq!(numbers, vec![0, 1]);
    let lengths: Vec<Beats> = measures
        .iter()
        .map(|measure| measure.length(&common()))
        .collect();
    assert_eq!(lengths, vec![Beats::new(1, 4), Beats::new(1, 1)]);
}

#[test]
fn unknown_spellings_fall_back_without_failing() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note>\
        <pitch><step>C</step><octave>4</octave></pitch>\
        <duration>1</duration>\
        <type>maxima-plus</type>\
        <stem>double</stem>\
        <notehead>cluster</notehead>\
        <accidental>sharp-1</accidental>\
        <beam number=\"1\">wobble</beam>\
        </note>\
        <barline><bar-style>tick</bar-style></barline>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let measure = &score.parts[0].staves[0].measures[0];
    let note = chord(&measure.voices[0].events[0]);

    // Every unrecognised spelling falls back rather than failing the import.
    assert_eq!(note.duration, Duration::new(NoteValue::Quarter));
    assert_eq!(note.stem, StemDirection::Automatic);
    assert_eq!(note.notes[0].head, NoteheadShape::Normal);
    assert_eq!(note.notes[0].accidental, None);
    assert!(note.beams.is_empty());
    assert_eq!(measure.right_barline, Barline::Regular);
}
