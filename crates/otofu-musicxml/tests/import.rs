//! Import tests over hand-written MusicXML fixtures.

use std::collections::HashMap;
use std::path::Path;

use otofu_model::{
    Accidental, Arpeggio, Articulation, BarStyle, Barline, BeamAction, Beats, Break, BreathShape,
    CaesuraShape, Chord, ChordKind, Clef, ClefShape, Degree, DegreeKind, Direction, DirectionAlign,
    DirectionKind, Duration, Enclosure, EndingStop, Event, Fermata, FermataShape, GlissandoLine,
    GroupSymbol, Hairpin, Harmony, HarmonyNote, Id, Instrument, InstrumentSwitch, Key, LineEnd,
    LyricAlign, Note, NotePlacement, NoteValue, NoteheadShape, Ornament, OrnamentKind, Part, Pitch,
    Placement, Rest, RollDirection, Score, SlideLength, Spanner, SpannerKind, StemDirection, Step,
    TREMOLO_PAIR_RATIO, TimeSignature, TimeSymbol, Transpose, Tremolo, TupletBracket, TupletNumber,
    TupletRatio, TupletStyle,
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
fn print_object_and_print_spacing_read_onto_a_note() {
    let score = parse(include_str!("fixtures/hidden_notes.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    assert_eq!(events.len(), 3);

    // No `print-spacing`: MusicXML's own default is to keep the column.
    let unhidden_spacing = chord(&events[0]);
    assert!(unhidden_spacing.is_hidden());
    assert!(unhidden_spacing.spaced_when_hidden);

    // `print-spacing="no"` alongside `print-object="no"`: no column either.
    let unspaced = chord(&events[1]);
    assert!(unspaced.is_hidden());
    assert!(!unspaced.spaced_when_hidden);

    // One hidden note joins a chord whose base note is printed: the chord as
    // a whole is still drawn.
    let mixed = chord(&events[2]);
    assert!(!mixed.is_hidden());
    assert!(mixed.notes[0].visible);
    assert!(!mixed.notes[1].visible);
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
fn slurs_in_two_voices_do_not_cross_pair() {
    let score = parse(include_str!("fixtures/slurs_two_voices.musicxml"));
    let part = &score.parts[0];

    // `curves()` keys by staff and position within a voice, so two voices'
    // events collide under it; look a spanner's ends up by voice number and
    // measure instead.
    let mut at: HashMap<Id, (u8, usize)> = HashMap::new();
    for staff in &part.staves {
        for (measure_index, measure) in staff.measures.iter().enumerate() {
            for voice in &measure.voices {
                for event in &voice.events {
                    let Event::Chord(chord) = event else { continue };
                    at.insert(chord.id, (voice.number, measure_index));
                    for note in &chord.notes {
                        at.insert(note.id, (voice.number, measure_index));
                    }
                }
            }
        }
    }

    assert_eq!(part.spanners.len(), 2);
    for spanner in &part.spanners {
        assert_eq!(spanner.kind, SpannerKind::Slur);
        let from = at[&spanner.from];
        let to = at[&spanner.to];
        // Each voice's slur starts in measure 1 and stops in measure 2; a
        // spanner joining a start from one voice to a stop of the other
        // would show up here as mismatched voice numbers.
        assert_eq!(from.0, to.0, "a slur must not cross voices");
        assert_eq!((from.1, to.1), (0, 1));
    }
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
fn reads_the_side_a_tie_was_given() {
    let score = parse(include_str!("fixtures/tie_placement.musicxml"));

    assert_eq!(
        curves(&score.parts[0]),
        vec![
            (SpannerKind::Tie, Some(Placement::Above), (0, 0), (0, 1)),
            (SpannerKind::Tie, Some(Placement::Below), (0, 1), (0, 2)),
        ]
    );
}

/// The middle note of a chain closes one tie and opens the next, and the side
/// its `<tied>` states is the next one's.
#[test]
fn a_tie_given_no_side_does_not_take_the_next_one_s() {
    let source = include_str!("fixtures/tie_placement.musicxml");
    let score = parse(&source.replace(r#" orientation="over""#, ""));

    assert_eq!(
        curves(&score.parts[0]),
        vec![
            (SpannerKind::Tie, None, (0, 0), (0, 1)),
            (SpannerKind::Tie, Some(Placement::Below), (0, 1), (0, 2)),
        ]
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
    assert_eq!(
        chord(&voice.events[1]).articulations,
        vec![Articulation::Tenuto, Articulation::Spiccato]
    );
}

#[test]
fn a_fermata_lands_on_its_note_or_rest() {
    let score = parse(include_str!("fixtures/fermatas.musicxml"));
    let part = &score.parts[0];

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(
        chord(&upper.events[0]).fermata,
        Some(Fermata {
            shape: FermataShape::Normal,
            placement: Some(Placement::Above),
        })
    );

    let lower = &part.staves[1].measures[0].voices[0];
    let whole_rest = rest(&lower.events[0]);
    assert_eq!(
        whole_rest.fermata,
        Some(Fermata {
            shape: FermataShape::Normal,
            placement: Some(Placement::Above),
        })
    );
    // A whole note written as the whole bar in 4/4 is already the correct
    // length, so the whole-bar-rest heuristic never promotes it to
    // `Duration::Measure`; only a bar shorter than a whole note needs that.
    assert_eq!(whole_rest.duration, Duration::new(NoteValue::Whole));
}

#[test]
fn a_fermata_on_a_chord_head_belongs_to_the_chord() {
    let score = parse(include_str!("fixtures/fermatas.musicxml"));
    let upper = &score.parts[0].staves[0].measures[0].voices[0];

    // The chord's first head carries no fermata; its second, a `<chord/>`
    // head, carries an inverted, angled one — the chord takes that value.
    let two_head_chord = chord(&upper.events[1]);
    assert_eq!(two_head_chord.notes.len(), 2);
    assert_eq!(
        two_head_chord.fermata,
        Some(Fermata {
            shape: FermataShape::Short,
            placement: Some(Placement::Below),
        })
    );
}

#[test]
fn a_barline_fermata_is_skipped() {
    let score = parse(include_str!("fixtures/fermatas.musicxml"));
    let part = &score.parts[0];

    // Bar 2's plain notes, beside the barline fermata, carry none.
    let upper = &part.staves[0].measures[1].voices[0];
    assert_eq!(chord(&upper.events[0]).fermata, None);
    let lower = &part.staves[1].measures[1].voices[0];
    assert_eq!(rest(&lower.events[0]).fermata, None);

    // Exactly the three fermatas bar 1 wrote made it into the score.
    let count = part
        .staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter(|event| event.fermata().is_some())
        .count();
    assert_eq!(count, 3);
}

#[test]
fn every_rolled_head_makes_one_rolled_chord() {
    let score = parse(include_str!("fixtures/arpeggios.musicxml"));
    let upper = &score.parts[0].staves[0].measures[0].voices[0];

    // Every head of the first chord carries `<arpeggiate>` with no
    // direction, the Finale shape for a plain roll.
    let rolled = chord(&upper.events[0]);
    assert_eq!(rolled.notes.len(), 3);
    assert_eq!(rolled.arpeggio, Some(Arpeggio::Rolled { direction: None }));

    // The closing plain quarter carries no roll at all.
    assert_eq!(chord(&upper.events[3]).arpeggio, None);
}

#[test]
fn an_arrow_on_the_base_rolls_the_chord_down() {
    let score = parse(include_str!("fixtures/arpeggios.musicxml"));
    let upper = &score.parts[0].staves[0].measures[0].voices[0];

    // Only the base head carries the arrow; the chord still takes it.
    let chord = chord(&upper.events[1]);
    assert_eq!(chord.notes.len(), 2);
    assert_eq!(
        chord.arpeggio,
        Some(Arpeggio::Rolled {
            direction: Some(RollDirection::Down)
        })
    );
}

#[test]
fn non_arpeggiate_reads_as_together() {
    let score = parse(include_str!("fixtures/arpeggios.musicxml"));
    let upper = &score.parts[0].staves[0].measures[0].voices[0];

    let chord = chord(&upper.events[2]);
    assert_eq!(chord.notes.len(), 2);
    assert_eq!(chord.arpeggio, Some(Arpeggio::Together));
}

#[test]
fn two_staves_rolled_at_once_are_two_arpeggios() {
    let score = parse(include_str!("fixtures/arpeggios.musicxml"));
    let part = &score.parts[0];

    // Staff 1's first chord and staff 2's chord share the same onset, but
    // each staff's roll is independent — the `number` attribute never pairs
    // them, per the reader's rule.
    let upper = chord(&part.staves[0].measures[0].voices[0].events[0]);
    let lower = chord(&part.staves[1].measures[0].voices[0].events[0]);
    assert_eq!(upper.arpeggio, Some(Arpeggio::Rolled { direction: None }));
    assert_eq!(lower.arpeggio, Some(Arpeggio::Rolled { direction: None }));
}

#[test]
fn a_single_tremolo_counts_its_strokes() {
    let score = parse(include_str!("fixtures/tremolos.musicxml"));

    // `type="single"` and an explicit count.
    let bar1 = &score.parts[0].staves[0].measures[0].voices[0];
    assert_eq!(chord(&bar1.events[0]).tremolo, Some(Tremolo::single(3)));

    // A bare `<tremolo>`, no `type` at all, still reads as a single-note
    // tremolo with its own count.
    let bar2 = &score.parts[0].staves[0].measures[1].voices[0];
    assert_eq!(chord(&bar2.events[0]).tremolo, Some(Tremolo::single(2)));
}

#[test]
fn a_tremolo_with_no_count_has_three() {
    let score = parse(include_str!("fixtures/tremolos.musicxml"));
    let voice = &score.parts[0].staves[0].measures[1].voices[0];

    // `type="single"` with no text falls back to MusicXML's default of 3.
    assert_eq!(chord(&voice.events[1]).tremolo, Some(Tremolo::single(3)));
}

#[test]
fn an_unmeasured_or_empty_tremolo_is_skipped() {
    let score = parse(include_str!("fixtures/tremolos.musicxml"));
    let voice = &score.parts[0].staves[0].measures[2].voices[0];

    assert_eq!(chord(&voice.events[0]).tremolo, None);
    assert_eq!(chord(&voice.events[1]).tremolo, None);
}

#[test]
fn a_two_chord_tremolo_marks_its_first_chord() {
    let score = parse(include_str!("fixtures/tremolo_pairs.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];
    let paired = Duration::Written {
        value: NoteValue::Half,
        dots: 0,
        tuplet: Some(TREMOLO_PAIR_RATIO),
    };

    assert_eq!(
        chord(&voice.events[0]).tremolo,
        Some(Tremolo::alternating(3))
    );
    assert_eq!(chord(&voice.events[1]).tremolo, None);
    assert_eq!(chord(&voice.events[0]).duration, paired);
    assert_eq!(chord(&voice.events[1]).duration, paired);
    assert_eq!(voice.tremolo_partner(0), Some(1));
}

#[test]
fn a_two_chord_tremolo_on_a_chord_head_belongs_to_the_chord() {
    let score = parse(include_str!("fixtures/tremolo_pairs.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    // The pair's `start`/`stop` and a stray `<tuplet>` both sit on the
    // second head (the `<chord/>` note) — the mark still lands on the
    // chord, and the tuplet mark is cleared rather than opening a bracket.
    let first = chord(&voice.events[2]);
    let second = chord(&voice.events[3]);
    assert_eq!(first.tremolo, Some(Tremolo::alternating(3)));
    assert_eq!(second.tremolo, None);
    assert!(!first.tuplet_start);
    assert!(!first.tuplet_stop);
    assert!(!second.tuplet_start);
    assert!(!second.tuplet_stop);
    assert_eq!(voice.tremolo_partner(2), Some(3));
}

#[test]
fn a_whole_note_pair_reads() {
    let score = parse(include_str!("fixtures/tremolo_pairs.musicxml"));
    let voice = &score.parts[0].staves[0].measures[1].voices[0];
    let paired = Duration::Written {
        value: NoteValue::Whole,
        dots: 0,
        tuplet: Some(TREMOLO_PAIR_RATIO),
    };

    assert_eq!(
        chord(&voice.events[0]).tremolo,
        Some(Tremolo::alternating(1))
    );
    assert_eq!(chord(&voice.events[1]).tremolo, None);
    assert_eq!(chord(&voice.events[0]).duration, paired);
    assert_eq!(chord(&voice.events[1]).duration, paired);
    assert_eq!(voice.tremolo_partner(0), Some(1));
}

#[test]
fn a_start_with_no_partner_is_kept_but_unpaired() {
    let score = parse(include_str!("fixtures/tremolo_pairs.musicxml"));
    let voice = &score.parts[0].staves[0].measures[2].voices[0];

    // The half `start` at index 2 is followed by a plain quarter that
    // carries neither a `stop` nor the tremolo's 2:1 ratio, so it cannot be
    // this chord's partner; the flag is saved anyway, unpaired.
    assert_eq!(
        chord(&voice.events[2]).tremolo,
        Some(Tremolo::alternating(3))
    );
    assert_eq!(voice.tremolo_partner(2), None);
}

#[test]
fn reads_ornaments() {
    let score = parse(include_str!("fixtures/ornaments.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    assert_eq!(
        chord(&voice.events[0]).ornament,
        Some(Ornament {
            kind: OrnamentKind::Trill,
            placement: Some(Placement::Above),
            accidental_above: None,
            accidental_below: None,
        })
    );
    assert_eq!(
        chord(&voice.events[1]).ornament,
        Some(Ornament::new(OrnamentKind::Mordent))
    );
    assert_eq!(
        chord(&voice.events[2]).ornament,
        Some(Ornament::new(OrnamentKind::InvertedMordent))
    );
    assert_eq!(
        chord(&voice.events[3]).ornament,
        Some(Ornament {
            kind: OrnamentKind::Turn,
            placement: Some(Placement::Below),
            accidental_above: None,
            accidental_below: None,
        })
    );
    assert_eq!(
        chord(&voice.events[4]).ornament,
        Some(Ornament::new(OrnamentKind::InvertedTurn))
    );

    // The base head carries no ornament; the `<chord/>` head's mordent
    // still lands on the chord as a whole.
    let two_head_chord = chord(&voice.events[5]);
    assert_eq!(two_head_chord.notes.len(), 2);
    assert_eq!(
        two_head_chord.ornament,
        Some(Ornament::new(OrnamentKind::Mordent))
    );

    // No `placement` on either element: the mark's `default-y` (14) is
    // below the turn's (34), so it alters the lower auxiliary.
    assert_eq!(
        chord(&voice.events[6]).ornament,
        Some(Ornament {
            kind: OrnamentKind::Turn,
            placement: None,
            accidental_above: None,
            accidental_below: Some(Accidental::Natural),
        })
    );

    assert_eq!(
        chord(&voice.events[7]).ornament,
        Some(Ornament {
            kind: OrnamentKind::InvertedTurn,
            placement: None,
            accidental_above: Some(Accidental::Flat),
            accidental_below: Some(Accidental::Sharp),
        })
    );

    // No `placement` on the `delayed-turn` itself, so `Ornament::placement`
    // is `None`; no `default-y` on either element puts the accidental above.
    assert_eq!(
        chord(&voice.events[8]).ornament,
        Some(Ornament {
            kind: OrnamentKind::DelayedTurn,
            placement: None,
            accidental_above: Some(Accidental::Sharp),
            accidental_below: None,
        })
    );
    assert_eq!(
        chord(&voice.events[9]).ornament,
        Some(Ornament::new(OrnamentKind::DelayedInvertedTurn))
    );
    assert_eq!(
        chord(&voice.events[10]).ornament,
        Some(Ornament::new(OrnamentKind::SlashedTurn))
    );

    // `shake` is not a mark this model draws, so it is simply skipped.
    assert_eq!(chord(&voice.events[11]).ornament, None);

    // `Rest` has no ornament field at all: the trill mark on this rest is
    // simply not read, and the rest itself still comes through untouched.
    assert_eq!(voice.events.len(), 13);
    let _ = rest(&voice.events[12]);
}

#[test]
fn a_lyrics_justification_is_read() {
    let note = |justify: &str| {
        format!(
            "<note><pitch><step>C</step><octave>5</octave></pitch><duration>1</duration>             <voice>1</voice><type>quarter</type><lyric number=\"1\"{justify}>             <syllabic>single</syllabic><text>la</text></lyric></note>"
        )
    };
    let score = parse(&format!(
        "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\">         <part-name>Voice</part-name></score-part></part-list><part id=\"P1\">         <measure number=\"1\"><attributes><divisions>1</divisions>         <time><beats>4</beats><beat-type>4</beat-type></time>         <clef><sign>G</sign><line>2</line></clef></attributes>{}{}{}{}</measure></part>         </score-partwise>",
        note(" justify=\"left\""),
        note(" justify=\"right\""),
        note(" justify=\"center\""),
        note(""),
    ));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];
    let aligns: Vec<LyricAlign> = voice
        .events
        .iter()
        .map(|event| chord(event).lyrics[0].align)
        .collect();
    assert_eq!(
        aligns,
        vec![
            LyricAlign::Left,
            LyricAlign::Right,
            LyricAlign::Center,
            LyricAlign::Center
        ]
    );
}

#[test]
fn reads_spellings_the_reader_used_to_skip() {
    let score = parse(include_str!("fixtures/spellings.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    // `<detached-legato>` is a staccato dot and a tenuto dash together, the
    // dot nearest the head.
    assert_eq!(
        chord(&voice.events[0]).articulations,
        vec![Articulation::Staccato, Articulation::Tenuto]
    );

    // A dynamic written inside <notations> rather than as its own
    // <direction> still reads as one.
    assert_eq!(
        chord(&voice.events[1]).directions,
        vec![Direction {
            kind: DirectionKind::Dynamic("sfz".to_owned()),
            placement: Some(Placement::Below),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }]
    );

    // `type="start"` opens a melisma; `type="stop"` closes it rather than
    // opening another.
    assert!(chord(&voice.events[2]).lyrics[0].extend);
    let last = chord(&voice.events[3]);
    assert!(!last.lyrics[0].extend);
    assert_eq!(
        last.directions,
        vec![Direction {
            kind: DirectionKind::PedalDown { line: true },
            placement: Some(Placement::Below),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }]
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

/// Finale labels one staff that holds two players with a group of that one
/// part, so the name survives although the group draws no symbol.
#[test]
fn keeps_a_named_group_of_one_part() {
    let score = parse(include_str!("fixtures/one_part_group.musicxml"));
    assert_eq!(score.parts.len(), 2);
    assert_eq!(score.groups.len(), 1);
    let group = &score.groups[0];
    assert_eq!((group.first, group.end), (0, 1));
    assert_eq!(group.symbol, GroupSymbol::None);
    assert_eq!(group.name.as_deref(), Some("1 / 2"));
}

/// A brace around one part would be drawn beside the part's own brace, so the
/// group keeps only its name.
#[test]
fn reads_a_named_group_of_one_part_with_no_symbol() {
    let xml = include_str!("fixtures/one_part_group.musicxml").replace(
        "<group-symbol>none</group-symbol>",
        "<group-symbol>brace</group-symbol>",
    );
    let score = parse(&xml);
    assert_eq!(score.groups.len(), 1);
    assert_eq!(score.groups[0].symbol, GroupSymbol::None);
    assert_eq!(score.groups[0].name.as_deref(), Some("1 / 2"));
}

#[test]
fn drops_an_unnamed_group_of_one_part() {
    let xml = include_str!("fixtures/one_part_group.musicxml").replace(
        "<group-name-display><display-text>1 / 2</display-text></group-name-display>",
        "",
    );
    assert!(parse(&xml).groups.is_empty());
}

#[test]
fn directions_keep_the_height_the_source_drew_them_at() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <direction><direction-type><words default-y=\"-6\">|</words></direction-type></direction>\
        <direction><direction-type><dynamics default-y=\"10\"><pp/></dynamics></direction-type></direction>\
        <direction><direction-type><words default-y=\"12.5\">dolce</words></direction-type></direction>\
        <direction><direction-type><wedge type=\"crescendo\" default-y=\"-57\"/></direction-type></direction>\
        <direction><direction-type><words>poco</words></direction-type></direction>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type>\
        <notations><dynamics default-y=\"-80\"><f/></dynamics></notations></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    let heights: Vec<_> = chord(&voice.events[0])
        .directions
        .iter()
        .map(|direction| direction.source_height)
        .collect();
    assert_eq!(
        heights,
        vec![Some(-6), Some(10), Some(13), None, None, Some(-80)]
    );
}

/// One bar of the given content on a single staff, at eight ticks a quarter.
fn bar(content: &str) -> String {
    format!(
        "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>8</divisions></attributes>{content}\
        </measure></part></score-partwise>"
    )
}

const QUARTER: &str = "<pitch><step>C</step><octave>4</octave></pitch>\
    <duration>8</duration><type>quarter</type>";

#[test]
fn direction_a_drifted_offset_lands_on_the_next_event() {
    // Quarter notes of 5, 5 and 6 ticks at four ticks a quarter: the model's
    // onsets (0, 1/4, 1/2) run behind the source's (0, 5/16, 5/8). The chord
    // name is written after the first note, so it falls on the second at 5/16,
    // which is a sixteenth after that note's onset in the model. A positive
    // offset there has no form in MusicXML, where it is read onto the next
    // note; it is put there already.
    let note = |ticks: u8| {
        format!(
            "<note><pitch><step>C</step><octave>4</octave></pitch>\
            <duration>{ticks}</duration><type>quarter</type></note>"
        )
    };
    let score = parse(&format!(
        "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>4</divisions></attributes>{}\
        <harmony><root><root-step>C</root-step></root><kind>major</kind></harmony>{}{}\
        </measure></part></score-partwise>",
        note(5),
        note(5),
        note(6),
    ));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;

    assert!(events[0].directions().is_empty());
    assert!(events[1].directions().is_empty());
    let [name] = events[2].directions() else {
        panic!("the chord name is on the third note")
    };
    assert!(matches!(name.kind, DirectionKind::Harmony(_)));
    assert_eq!(name.offset, Beats::new(-3, 16));
}

#[test]
fn a_direction_written_between_notes_keeps_its_moment() {
    let score = parse(&bar(&format!(
        "<note>{QUARTER}</note>\
        <direction><direction-type><words>dim.</words></direction-type><offset>-1</offset></direction>\
        <note>{QUARTER}</note>\
        <direction><direction-type><wedge type=\"stop\"/></direction-type><offset>-1</offset></direction>"
    )));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    let words = &voice.events[1].directions()[0];
    assert_eq!(words.offset, Beats::new(-1, 32));

    // The stop is written after the bar's last note, so the end-of-bar rule
    // lands it on that note; its moment is still just before the barline.
    let stop = &voice.events[1].directions()[1];
    assert_eq!(
        Beats::new(1, 4) + stop.offset,
        Beats::new(1, 2) - Beats::new(1, 32)
    );
}

/// Voice 1 sounds four quarters of a 4/4 bar; `rest` is the voiceless
/// content written after the backup to the bar's start.
fn after_a_backup(rest: &str) -> Vec<otofu_model::Voice> {
    let quarter = |step: &str| {
        format!(
            "<note><pitch><step>{step}</step><octave>5</octave></pitch>\
            <duration>1</duration><voice>1</voice><type>quarter</type></note>"
        )
    };
    let score = parse(&format!(
        "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>{}{}{}{}\
        <backup><duration>4</duration></backup>{rest}\
        </measure></part></score-partwise>",
        quarter("C"),
        quarter("D"),
        quarter("E"),
        quarter("F"),
    ));
    score.parts[0].staves[0].measures[0].voices.clone()
}

#[test]
fn a_voiceless_direction_after_a_backup_goes_to_the_event_at_its_moment() {
    // Voice 2 only starts sounding at the half, so the crescendo written at
    // the bar's start would otherwise hang on that later note.
    let voices = after_a_backup(
        "<direction><direction-type><wedge type=\"crescendo\"/></direction-type></direction>\
        <forward><duration>2</duration></forward>\
        <note><pitch><step>C</step><octave>4</octave></pitch>\
        <duration>2</duration><voice>2</voice><type>half</type></note>",
    );
    let [first, second] = &voices[..] else {
        panic!("two voices")
    };

    let [start] = first.events[0].directions() else {
        panic!("the crescendo is on voice 1's first note")
    };
    assert!(matches!(start.kind, DirectionKind::HairpinStart { .. }));
    assert_eq!(start.offset, Beats::from_integer(0));
    assert!(second.events[0].directions().is_empty());
}

#[test]
fn a_voiceless_direction_after_a_voice_ends_goes_to_the_event_at_its_moment() {
    // Voice 2's half note ends at the half, where nothing of voice 2 follows,
    // so the stop would otherwise fall back on the staff's latest event.
    let voices = after_a_backup(
        "<note><pitch><step>C</step><octave>4</octave></pitch>\
        <duration>2</duration><voice>2</voice><type>half</type></note>\
        <direction><direction-type><wedge type=\"stop\"/></direction-type></direction>",
    );

    let [stop] = voices[0].events[2].directions() else {
        panic!("the stop is on voice 1's third note, which starts at the half")
    };
    assert!(matches!(stop.kind, DirectionKind::HairpinStop { .. }));
    assert_eq!(stop.offset, Beats::from_integer(0));
    assert!(voices[0].events[3].directions().is_empty());
}

/// The ends of the hairpins of `voices`, as (voice, event,
/// opens, offset).
fn hairpin_ends(voices: &[otofu_model::Voice]) -> Vec<(u8, usize, bool, Beats)> {
    let mut ends = Vec::new();
    for voice in voices {
        for (index, event) in voice.events.iter().enumerate() {
            for direction in event.directions() {
                let opens = matches!(direction.kind, DirectionKind::HairpinStart { .. });
                ends.push((voice.number, index, opens, direction.offset));
            }
        }
    }
    ends
}

#[test]
fn a_hairpin_closed_after_the_last_note_of_a_second_voice_keeps_its_stop() {
    let wedge = |kind: &str| {
        format!("<direction><direction-type><wedge type=\"{kind}\"/></direction-type></direction>")
    };
    let note = |ticks: u8, kind: &str| {
        format!(
            "<note><pitch><step>C</step><octave>4</octave></pitch>\
            <duration>{ticks}</duration><voice>2</voice><type>{kind}</type></note>"
        )
    };
    let zero = Beats::from_integer(0);

    // Voice 1's last quarter starts later than the whole note, or no earlier
    // than voice 2's last, and is read before the start.
    let whole = after_a_backup(&format!(
        "{}{}{}",
        wedge("crescendo"),
        note(4, "whole"),
        wedge("stop")
    ));
    assert_eq!(
        hairpin_ends(&whole),
        [(2, 0, true, zero), (2, 0, false, Beats::from_integer(1))]
    );
    let quarters = after_a_backup(&format!(
        "{}{}{}",
        wedge("crescendo"),
        note(1, "quarter").repeat(4),
        wedge("stop")
    ));
    assert_eq!(
        hairpin_ends(&quarters),
        [(2, 0, true, zero), (2, 3, false, Beats::new(1, 4))]
    );
    // Voice 1 has a note where this one stops.
    let half = after_a_backup(&format!(
        "{}{}{}",
        wedge("crescendo"),
        note(2, "half"),
        wedge("stop")
    ));
    assert_eq!(
        hairpin_ends(&half),
        [(2, 0, true, zero), (2, 0, false, Beats::new(1, 2))]
    );
}

#[test]
fn hairpins_of_two_voices_under_one_number_keep_their_own_stops() {
    let wedge = |kind: &str| {
        format!("<direction><direction-type><wedge type=\"{kind}\"/></direction-type></direction>")
    };
    let quarters = |voice: u8, count: usize| {
        format!(
            "<note><pitch><step>C</step><octave>4</octave></pitch>\
            <duration>1</duration><voice>{voice}</voice><type>quarter</type></note>"
        )
        .repeat(count)
    };
    let zero = Beats::from_integer(0);

    // Voice 1's hairpin is closed before voice 2 opens its own.
    for (before, during, after) in [(0, 2, 2), (1, 1, 2)] {
        let score = parse(&format!(
            "<score-partwise><part id=\"P1\"><measure number=\"1\">\
            <attributes><divisions>1</divisions></attributes>{}{}{}\
            <backup><duration>4</duration></backup>{}{}{}{}{}\
            </measure></part></score-partwise>",
            wedge("crescendo"),
            quarters(1, 4),
            wedge("stop"),
            quarters(2, before),
            wedge("diminuendo"),
            quarters(2, during),
            wedge("stop"),
            quarters(2, after),
        ));
        let expected = [
            (1, 0, true, zero),
            (1, 3, false, Beats::new(1, 4)),
            (2, before, true, zero),
            (2, 2, false, zero),
        ];
        let voices = |score: &Score| score.parts[0].staves[0].measures[0].voices.clone();
        assert_eq!(hairpin_ends(&voices(&score)), expected);
        let again = parse(&otofu_musicxml::write_score(
            &score,
            &otofu_format::SourceLayout::default(),
        ));
        assert_eq!(hairpin_ends(&voices(&again)), expected);
    }
}

#[test]
fn a_relative_x_is_a_shift() {
    let score = parse(&bar(&format!(
        "<direction><direction-type><words relative-x=\"-104\">Ob. Viol.</words></direction-type></direction>\
        <note>{QUARTER}</note>"
    )));
    let direction = &score.parts[0].staves[0].measures[0].voices[0].events[0].directions()[0];

    assert_eq!(direction.shift, -104);
    assert_eq!(direction.align, None);
}

#[test]
fn a_default_x_is_read_against_the_note_it_marks() {
    let score = parse(&bar(&format!(
        "<direction><direction-type><dynamics default-x=\"115\" halign=\"left\"><p/></dynamics></direction-type></direction>\
        <note default-x=\"121\">{QUARTER}</note>"
    )));
    let direction = &score.parts[0].staves[0].measures[0].voices[0].events[0].directions()[0];

    assert_eq!(direction.shift, -6);
    assert_eq!(direction.align, Some(DirectionAlign::Left));

    // Written over the rest but offset onto the note, the same `default-x` as
    // the note's own is no shift at all.
    let score = parse(&bar(&format!(
        "<direction><direction-type><dynamics default-x=\"60\"><p/></dynamics></direction-type><offset>8</offset></direction>\
        <note default-x=\"10\"><rest/><duration>8</duration><type>quarter</type></note>\
        <note default-x=\"60\">{QUARTER}</note>"
    )));
    let direction = &score.parts[0].staves[0].measures[0].voices[0].events[1].directions()[0];

    assert_eq!(direction.offset, Beats::from_integer(0));
    assert_eq!(direction.shift, 0);
}

#[test]
fn a_musescore_default_x_counts_from_the_direction_itself() {
    // MuseScore writes a dynamic's `default-x` as the distance from its own
    // moment, so the note's x must not be subtracted from it.
    let xml = format!(
        "<score-partwise><identification><encoding><software>MuseScore 2.2.0</software></encoding></identification>\
        <part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>8</divisions></attributes>\
        <note default-x=\"20\">{QUARTER}</note>\
        <direction><direction-type><dynamics default-x=\"3.29\"><sf/></dynamics></direction-type></direction>\
        <note default-x=\"80\">{QUARTER}</note>\
        </measure></part></score-partwise>"
    );
    let score = parse(&xml);
    let direction = &score.parts[0].staves[0].measures[0].voices[0].events[1].directions()[0];

    assert_eq!(direction.shift, 3);
}

#[test]
fn a_default_x_between_notes_is_read_against_the_interpolated_x() {
    let score = parse(&bar(&format!(
        "<direction><direction-type><dynamics default-x=\"30\"><p/></dynamics></direction-type><offset>1</offset></direction>\
        <note default-x=\"16\"><rest/><duration>4</duration><type>eighth</type></note>\
        <note default-x=\"48\">{QUARTER}</note>"
    )));
    let direction = &score.parts[0].staves[0].measures[0].voices[0].events[1].directions()[0];

    // A quarter of the way from 16 to 48 is 24, and 30 stands 6 past it.
    assert_eq!(direction.offset, Beats::new(-3, 32));
    assert_eq!(direction.shift, 6);
}

/// A quarter chord of two notes in the fifth octave, written in the order
/// given as (step, `default-x`) with `stem` between them, under a dynamic
/// written at `dynamic_x`.
fn second_chord(stem: &str, first: (&str, u32), member: (&str, u32), dynamic_x: u32) -> Score {
    let note = |(step, x): (&str, u32), chord: &str| {
        format!(
            "<note default-x=\"{x}\">{chord}<pitch><step>{step}</step><octave>{octave}</octave></pitch>\
            <duration>8</duration>{stem}<type>quarter</type></note>",
            octave = 5
        )
    };
    parse(&bar(&format!(
        "<direction><direction-type><dynamics default-x=\"{dynamic_x}\" halign=\"left\"><p/></dynamics></direction-type></direction>{}{}",
        note(first, ""),
        note(member, "<chord/>")
    )))
}

fn first_shift(score: &Score) -> i32 {
    score.parts[0].staves[0].measures[0].voices[0].events[0].directions()[0].shift
}

#[test]
fn a_direction_over_a_second_is_read_from_the_head_on_the_stems_side() {
    // A stem down moves the lower head left, and the source wrote it first.
    // The direction stands 9 tenths past the head the stem hangs from.
    let down = second_chord("<stem>down</stem>", ("C", 25), ("D", 41), 50);
    assert_eq!(first_shift(&down), 9);

    // A stem up moves the upper head right, and the source wrote it last.
    let up = second_chord("<stem>up</stem>", ("C", 25), ("D", 41), 34);
    assert_eq!(first_shift(&up), 9);

    // Written upper head first, the stem down leaves the first note regular.
    let down_upper_first = second_chord("<stem>down</stem>", ("D", 41), ("C", 25), 50);
    assert_eq!(first_shift(&down_upper_first), 9);
}

#[test]
fn a_chord_with_no_stem_written_is_read_from_the_stem_it_would_have() {
    // C5 and D5 stand above the treble staff's middle line, so the stem
    // would point down and the lower head would be the displaced one.
    let above = second_chord("", ("C", 25), ("D", 41), 50);
    assert_eq!(first_shift(&above), 9);
}

#[test]
fn heads_not_a_second_apart_keep_the_smallest_x() {
    // A third apart, so neither head is displaced whatever the stem.
    let third = second_chord("<stem>down</stem>", ("C", 25), ("E", 27), 34);
    assert_eq!(first_shift(&third), 9);
}

#[test]
fn right_aligned_words_keep_their_alignment() {
    let score = parse(&bar(&format!(
        "<direction><direction-type><words default-x=\"82\" halign=\"right\">rit.</words></direction-type></direction>\
        <note default-x=\"76\">{QUARTER}</note>"
    )));
    let direction = &score.parts[0].staves[0].measures[0].voices[0].events[0].directions()[0];

    assert_eq!(direction.shift, 6);
    assert_eq!(direction.align, Some(DirectionAlign::Right));
}

#[test]
fn a_direction_carried_into_the_next_bar_keeps_only_its_relative_shift() {
    // The lower staff plays nothing in the first bar, so the words wait for
    // its first note in the second. Their `default-x` named a spot in the
    // first bar, which means nothing there.
    let xml = format!(
        "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>8</divisions><staves>2</staves></attributes>\
        <direction><direction-type><words default-x=\"90\" relative-x=\"3\">sempre</words></direction-type><staff>2</staff></direction>\
        <note default-x=\"40\">{QUARTER}<staff>1</staff></note>\
        </measure><measure number=\"2\">\
        <note default-x=\"40\">{QUARTER}<staff>2</staff></note>\
        </measure></part></score-partwise>"
    );
    let score = parse(&xml);
    let direction = &score.parts[0].staves[1].measures[1].voices[0].events[0].directions()[0];

    assert_eq!(direction.shift, 3);
}

#[test]
fn a_dynamic_under_a_note_reads_its_x_from_the_note() {
    let score = parse(&bar(&format!(
        "<note default-x=\"40\">{QUARTER}\
        <notations><dynamics default-x=\"5\" relative-x=\"-2\" halign=\"center\"><f/></dynamics></notations></note>"
    )));
    let direction = &score.parts[0].staves[0].measures[0].voices[0].events[0].directions()[0];

    assert_eq!(direction.shift, 3);
    assert_eq!(direction.align, Some(DirectionAlign::Center));
}

#[test]
fn an_absurd_x_is_ignored() {
    let score = parse(&bar(&format!(
        "<direction><direction-type><words relative-x=\"5000\">far</words></direction-type></direction>\
        <note>{QUARTER}</note>"
    )));
    let direction = &score.parts[0].staves[0].measures[0].voices[0].events[0].directions()[0];

    assert_eq!(direction.shift, 0);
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
                    size: None,
                },
                placement: Some(Placement::Above),
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            },
            Direction {
                kind: DirectionKind::Dynamic("pp".into()),
                placement: Some(Placement::Below),
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            },
        ]
    );

    // A hairpin and a dynamic can stand against the same note; the dynamic is
    // spelled out here by `other-dynamics`. The direction written after the
    // last note of the bar has nothing later to wait for, so the end-of-bar
    // rule lands it here too, keeping the quarter note it was written after.
    assert_eq!(
        chord(&voice.events[1]).directions,
        vec![
            Direction {
                kind: DirectionKind::HairpinStart {
                    number: 1,
                    shape: Hairpin::Crescendo,
                },
                placement: None,
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            },
            Direction {
                kind: DirectionKind::Dynamic("sffz".into()),
                placement: None,
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            },
            Direction {
                kind: DirectionKind::Words {
                    text: "nothing follows".into(),
                    italic: false,
                    bold: false,
                    size: None,
                },
                placement: None,
                source_height: None,
                offset: Beats::new(1, 4),
                shift: 0,
                align: None,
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
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }]
    );

    // `<offset>2</offset>` moves the dynamic past C5 and onto D5; `dolce`,
    // written in front of D5 with no offset, lands there too. The hairpin
    // stop, written after D5 with nothing later in the bar, is carried by
    // the end-of-bar rule to the same event: D5 was read before voice 2's
    // F4 at the same onset, so it keeps the staff's `latest` slot. It was
    // written a quarter after D5, and keeps that distance.
    assert_eq!(
        chord(&voice.events[1]).directions,
        vec![
            Direction {
                kind: DirectionKind::Dynamic("mf".into()),
                placement: None,
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            },
            Direction {
                kind: DirectionKind::Words {
                    text: "dolce".into(),
                    italic: false,
                    bold: false,
                    size: None,
                },
                placement: None,
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            },
            Direction {
                kind: DirectionKind::HairpinStop { number: 1 },
                placement: None,
                source_height: None,
                offset: Beats::new(1, 4),
                shift: 0,
                align: None,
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
                size: None,
            },
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }]
    );
}

#[test]
fn reads_dashes_after_their_words() {
    let score = parse(include_str!("fixtures/dashes.musicxml"));
    let measures = &score.parts[0].staves[0].measures;
    let direction = |kind: DirectionKind, placement, offset| Direction {
        kind,
        placement,
        source_height: None,
        offset,
        shift: 0,
        align: None,
    };

    // The words and the dashes are two `direction-type`s of one `<direction>`,
    // so they land on the same event in that order.
    assert_eq!(
        chord(&measures[0].voices[0].events[0]).directions,
        vec![
            direction(
                DirectionKind::Words {
                    text: "cresc.".into(),
                    italic: true,
                    bold: false,
                    size: None,
                },
                Some(Placement::Above),
                Beats::from_integer(0),
            ),
            direction(
                DirectionKind::DashesStart { number: 1 },
                Some(Placement::Above),
                Beats::from_integer(0),
            ),
        ]
    );

    // The `continue` reads as nothing, and the stop keeps its missing
    // placement and its `<offset>` (1/16 of a beat back).
    assert_eq!(
        chord(&measures[1].voices[0].events[2]).directions,
        vec![direction(
            DirectionKind::DashesStop { number: 1 },
            None,
            Beats::new(-1, 16),
        )]
    );

    // Written after the last note of the bar, the stop lands on that note by
    // the end-of-bar rule and keeps the quarter it was written after it.
    let bar = &measures[2].voices[0];
    assert_eq!(
        chord(&bar.events[1]).directions,
        vec![direction(
            DirectionKind::DashesStart { number: 2 },
            Some(Placement::Below),
            Beats::from_integer(0),
        )]
    );
    assert_eq!(
        chord(&bar.events[3]).directions,
        vec![direction(
            DirectionKind::DashesStop { number: 2 },
            Some(Placement::Below),
            Beats::new(1, 4),
        )]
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
                size: None,
            },
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }]
    );
}

#[test]
fn a_direction_after_an_untyped_hidden_note_keeps_its_source_moment() {
    // 5 ticks of 24 per quarter fit no written value, so the note is read as
    // a shorter one: the voice's model onsets then lag the source's ticks.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>24</divisions></attributes>\
        <note print-object=\"no\"><pitch><step>C</step><octave>4</octave></pitch><duration>5</duration><voice>1</voice></note>\
        <direction><direction-type><words>mid</words></direction-type></direction>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>24</duration><voice>1</voice><type>quarter</type></note>\
        <direction><direction-type><words>end</words></direction-type></direction>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    let hidden = events[0].whole_notes(&common());
    assert_ne!(hidden, Beats::new(5, 96), "the hidden note must be drifted");

    // The first direction lands on the next note as it is read, the second on
    // the last event at the bar's end; both must stand at their source moment.
    let directions = &chord(&events[1]).directions;
    assert_eq!(directions.len(), 2);
    assert_eq!(hidden + directions[0].offset, Beats::new(5, 96));
    assert_eq!(hidden + directions[1].offset, Beats::new(29, 96));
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
                size: None,
            },
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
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
                size: None,
            },
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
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

/// One measure of three triplet eighths whose first note opens the tuplet with
/// the given `<tuplet>` attributes. `first` is `note` for a pitched note or
/// `rest` for a rest.
fn triplet_with(first: &str, attributes: &str) -> Score {
    let note = |body: &str, notations: &str| {
        format!(
            "<note>{body}<duration>1</duration><voice>1</voice><type>eighth</type>             <time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes>             </time-modification>{notations}</note>"
        )
    };
    let pitch = "<pitch><step>C</step><octave>5</octave></pitch>";
    let opening = note(
        if first == "rest" { "<rest/>" } else { pitch },
        &format!("<notations><tuplet type=\"start\" {attributes}/></notations>"),
    );
    let middle = note(pitch, "");
    let closing = note(pitch, "<notations><tuplet type=\"stop\"/></notations>");
    parse(&format!(
        "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\">         <part-name>Clarinet</part-name></score-part></part-list><part id=\"P1\">         <measure number=\"1\"><attributes><divisions>3</divisions>         <time><beats>1</beats><beat-type>4</beat-type></time>         <clef><sign>G</sign><line>2</line></clef></attributes>         {opening}{middle}{closing}</measure></part></score-partwise>"
    ))
}

fn first_chord_style(score: &Score) -> TupletStyle {
    let voice = &score.parts[0].staves[0].measures[0].voices[0];
    chord(&voice.events[0]).tuplet_style
}

#[test]
fn a_tuplets_hidden_number_and_bracket_are_read() {
    let score = triplet_with("note", "bracket=\"no\" show-number=\"none\"");
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    assert!(chord(&voice.events[0]).tuplet_start);
    assert_eq!(
        first_chord_style(&score),
        TupletStyle {
            number: TupletNumber::Hidden,
            bracket: TupletBracket::Hidden,
            placement: None,
        }
    );
    assert_eq!(chord(&voice.events[1]).tuplet_style, TupletStyle::default());
    assert_eq!(chord(&voice.events[2]).tuplet_style, TupletStyle::default());
}

#[test]
fn a_tuplet_without_display_attributes_keeps_the_default() {
    let score = triplet_with("note", "");

    assert!(chord(&score.parts[0].staves[0].measures[0].voices[0].events[0]).tuplet_start);
    assert_eq!(first_chord_style(&score), TupletStyle::default());
}

#[test]
fn a_tuplets_ratio_number_reads_as_the_actual_number() {
    let score = triplet_with("note", "show-number=\"both\"");

    assert_eq!(first_chord_style(&score).number, TupletNumber::Actual);
    assert_eq!(first_chord_style(&score).bracket, TupletBracket::Auto);
}

#[test]
fn a_tuplets_placement_is_read() {
    assert_eq!(
        first_chord_style(&triplet_with("note", "placement=\"above\"")).placement,
        Some(Placement::Above)
    );
    assert_eq!(
        first_chord_style(&triplet_with("note", "placement=\"below\"")).placement,
        Some(Placement::Below)
    );
    assert_eq!(first_chord_style(&triplet_with("note", "")).placement, None);
}

#[test]
fn a_forced_bracket_is_read() {
    let score = triplet_with("note", "bracket=\"yes\"");

    assert_eq!(
        first_chord_style(&score),
        TupletStyle {
            number: TupletNumber::Actual,
            bracket: TupletBracket::Shown,
            placement: None,
        }
    );
}

#[test]
fn a_tuplet_opening_on_a_rest_keeps_its_style() {
    let score = triplet_with("rest", "bracket=\"no\" show-number=\"none\"");
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    let Event::Rest(opening) = &voice.events[0] else {
        panic!("expected a rest, found {:?}", voice.events[0]);
    };
    assert!(opening.tuplet_start);
    assert_eq!(
        opening.tuplet_style,
        TupletStyle {
            number: TupletNumber::Hidden,
            bracket: TupletBracket::Hidden,
            placement: None,
        }
    );
}

#[test]
fn derives_a_value_from_an_unquantised_duration() {
    let score = parse(include_str!("fixtures/unquantised_duration.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    assert_eq!(events.len(), 2);

    // Both ends are moved to the nearest sixteenth, which gives back the
    // two quarters played and keeps the bar of 2/4 full.
    for event in events {
        assert_eq!(chord(event).duration, Duration::new(NoteValue::Quarter));
    }
}

/// A one-part score of one bar in `beats`/4 at `divisions` to the quarter,
/// with no `<type>` unless `content` writes one.
fn untyped_bar(divisions: u32, beats: u32, content: &str) -> Score {
    parse(&format!(
        "<score-partwise><part id=\"P1\"><measure number=\"1\">\
         <attributes><divisions>{divisions}</divisions>\
         <time><beats>{beats}</beats><beat-type>4</beat-type></time></attributes>{content}\
         </measure></part></score-partwise>"
    ))
}

fn untyped(step: char, duration: u32) -> String {
    format!(
        "<note><pitch><step>{step}</step><octave>4</octave></pitch>\
         <duration>{duration}</duration></note>"
    )
}

fn voice_one(score: &Score) -> &[Event] {
    &score.parts[0].staves[0].measures[0].voices[0].events
}

fn durations(score: &Score) -> Vec<Duration> {
    voice_one(score).iter().map(Event::duration).collect()
}

#[test]
fn reads_the_dots_of_a_note_without_a_type_from_its_length() {
    let notes = untyped('C', 3) + &untyped('D', 1) + &untyped('E', 4);
    assert_eq!(
        durations(&untyped_bar(2, 4, &notes)),
        [
            Duration::dotted(NoteValue::Quarter, 1),
            Duration::new(NoteValue::Eighth),
            Duration::new(NoteValue::Half),
        ]
    );
    // Seven sixteenths are one note with two dots.
    let notes = untyped('C', 7) + &untyped('D', 9);
    assert_eq!(
        durations(&untyped_bar(4, 4, &notes))[0],
        Duration::dotted(NoteValue::Quarter, 2)
    );
}

#[test]
fn ties_a_length_no_single_value_has() {
    // Five eighths, as a chord with a slur to them, then three eighths.
    let notes = "<note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration>\
        <notations><slur type=\"start\"/></notations></note>\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>5</duration>\
        <notations><slur type=\"stop\"/><fermata/></notations></note>\
        <note><chord/><pitch><step>G</step><octave>4</octave></pitch><duration>5</duration></note>"
        .to_owned()
        + &untyped('D', 2);
    let score = untyped_bar(2, 4, &notes);
    let events = voice_one(&score);
    assert_eq!(
        durations(&score),
        [
            Duration::new(NoteValue::Eighth),
            Duration::new(NoteValue::Eighth),
            Duration::new(NoteValue::Quarter),
            Duration::new(NoteValue::Quarter),
            Duration::new(NoteValue::Quarter),
        ]
    );
    assert_eq!(chord(&events[3]).notes.len(), 2);
    assert!(chord(&events[1]).fermata.is_none());
    assert!(chord(&events[3]).fermata.is_some());
    let found = curves(&score.parts[0]);
    let ends: Vec<_> = found
        .iter()
        .map(|(kind, _, from, to)| (*kind, from.1, to.1))
        .collect();
    // Split at the beats: both heads are tied from piece to piece, and the
    // slur closes where the note now ends.
    assert_eq!(
        ends,
        [
            (SpannerKind::Slur, 0, 3),
            (SpannerKind::Tie, 1, 2),
            (SpannerKind::Tie, 1, 2),
            (SpannerKind::Tie, 2, 3),
            (SpannerKind::Tie, 2, 3),
        ]
    );
}

#[test]
fn splits_a_rest_no_single_value_has_into_rests() {
    let notes = "<note><rest/><duration>5</duration></note>".to_owned() + &untyped('C', 3);
    let score = untyped_bar(2, 4, &notes);
    assert_eq!(
        durations(&score)[..2],
        [
            Duration::new(NoteValue::Half),
            Duration::new(NoteValue::Eighth)
        ]
    );
    assert!(score.parts[0].spanners.is_empty());
}

#[test]
fn takes_an_untyped_rest_that_fills_the_bar_for_the_bar_rest() {
    for (beats, ticks) in [(3, 6), (4, 8)] {
        let notes = format!("<note><rest/><duration>{ticks}</duration></note>");
        assert_eq!(
            durations(&untyped_bar(2, beats, &notes)),
            [Duration::Measure]
        );
    }
}

#[test]
fn reads_thirds_of_a_beat_without_a_time_modification_as_a_triplet() {
    let notes = untyped('C', 1) + &untyped('D', 1) + &untyped('E', 1) + &untyped('F', 3);
    let score = untyped_bar(3, 2, &notes);
    let triplet = Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio {
        actual: 3,
        normal: 2,
    });
    assert_eq!(durations(&score)[..3], [triplet; 3]);
    let marks: Vec<_> = voice_one(&score)
        .iter()
        .map(|event| (chord(event).tuplet_start, chord(event).tuplet_stop))
        .collect();
    assert_eq!(
        marks,
        [(true, false), (false, false), (false, true), (false, false)]
    );
}

#[test]
fn keeps_the_bar_full_where_lengths_were_captured_from_a_performance() {
    let notes = untyped('B', 1379) + &untyped('C', 8701);
    let score = untyped_bar(3360, 3, &notes);
    let total: Beats = voice_one(&score)
        .iter()
        .map(|event| event.whole_notes(&waltz()))
        .sum();
    assert_eq!(total, Beats::new(3, 4));
}

#[test]
fn does_not_start_a_triplet_by_chance_in_a_captured_bar() {
    // A sixteenth as played, a note that happens to end a twelfth of a whole
    // note after it, and the rest of 2/4.
    let notes = untyped('C', 839) + &untyped('D', 1121) + &untyped('E', 4760);
    let score = untyped_bar(3360, 2, &notes);
    assert!(
        durations(&score)
            .iter()
            .all(|duration| duration.tuplet().is_none())
    );
    let total: Beats = voice_one(&score)
        .iter()
        .map(|event| event.whole_notes(&waltz()))
        .sum();
    assert_eq!(total, Beats::new(1, 2));
}

/// Each tie of the first part, by the event and head at either end.
fn tied_places(score: &Score) -> Vec<[(usize, usize); 2]> {
    let mut at = HashMap::new();
    for (event, chord) in voice_one(score).iter().map(chord).enumerate() {
        for (head, note) in chord.notes.iter().enumerate() {
            at.insert(note.id, (event, head));
        }
    }
    let mut ties: Vec<_> = score.parts[0]
        .spanners
        .iter()
        .map(|tie| [at[&tie.from], at[&tie.to]])
        .collect();
    ties.sort();
    ties
}

#[test]
fn ties_two_heads_of_one_pitch_as_an_export_reads_back() {
    // Several pieces of a chord that holds its C twice.
    let second = untyped('C', 13).replace("<note>", "<note><chord/>");
    let notes = untyped('D', 1) + &untyped('C', 13) + &second + &untyped('D', 2);
    let score = untyped_bar(4, 4, &notes);
    let ties = tied_places(&score);
    assert!(ties.len() >= 4, "{ties:?}");
    assert!(ties.iter().all(|[from, to]| from.0 + 1 == to.0), "{ties:?}");
    let exported = otofu_musicxml::write_score(&score, &Default::default());
    assert_eq!(tied_places(&parse(&exported)), ties);
}

#[test]
fn keeps_a_direction_inside_the_bar_when_its_note_moves_earlier() {
    // The first note is cut from 2677 ticks to the three sixteenths before the
    // second, which a direction after it points back from to near the barline.
    let notes = untyped('C', 2677)
        + "<direction><direction-type><words>x</words></direction-type>\
           <offset>-2600</offset></direction>"
        + &untyped('D', 10763);
    let score = untyped_bar(3360, 4, &notes);
    let mut onset = Beats::from_integer(0);
    for event in voice_one(&score) {
        for direction in event.directions() {
            assert!(onset + direction.offset >= Beats::from_integer(0));
        }
        onset += event.whole_notes(&common());
    }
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
fn reads_a_timewise_score_as_its_partwise_equivalent() {
    let partwise = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
  <part-list>
    <score-part id="P1"><part-name>Violin</part-name></score-part>
  </part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>1</divisions></attributes>
      <note>
        <pitch><step>G</step><octave>3</octave></pitch>
        <duration>4</duration>
        <type>whole</type>
      </note>
    </measure>
  </part>
</score-partwise>"#;
    let timewise = parse(include_str!("fixtures/timewise.musicxml"));
    assert_eq!(
        serde_json::to_value(&timewise).unwrap(),
        serde_json::to_value(parse(partwise)).unwrap()
    );
}

#[test]
fn regroups_timewise_measures_by_part_in_document_order() {
    let timewise = r#"<score-timewise version="4.0">
  <part-list>
    <score-part id="P1"><part-name>Flute</part-name></score-part>
    <score-part id="P2"><part-name>Cello</part-name></score-part>
  </part-list>
  <measure number="1">
    <part id="P1">
      <attributes><divisions>1</divisions></attributes>
      <note><pitch><step>C</step><octave>5</octave></pitch><duration>4</duration><type>whole</type></note>
    </part>
    <part id="P2">
      <attributes><divisions>1</divisions><clef><sign>F</sign><line>4</line></clef></attributes>
      <note><pitch><step>C</step><octave>3</octave></pitch><duration>4</duration><type>whole</type></note>
    </part>
  </measure>
  <measure number="2" implicit="yes" width="120">
    <part id="P1">
      <note><pitch><step>D</step><octave>5</octave></pitch><duration>4</duration><type>whole</type></note>
    </part>
    <part id="P2">
      <note><pitch><step>D</step><octave>3</octave></pitch><duration>4</duration><type>whole</type></note>
    </part>
  </measure>
</score-timewise>"#;
    let partwise = r#"<score-partwise version="4.0">
  <part-list>
    <score-part id="P1"><part-name>Flute</part-name></score-part>
    <score-part id="P2"><part-name>Cello</part-name></score-part>
  </part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>1</divisions></attributes>
      <note><pitch><step>C</step><octave>5</octave></pitch><duration>4</duration><type>whole</type></note>
    </measure>
    <measure number="2" implicit="yes" width="120">
      <note><pitch><step>D</step><octave>5</octave></pitch><duration>4</duration><type>whole</type></note>
    </measure>
  </part>
  <part id="P2">
    <measure number="1">
      <attributes><divisions>1</divisions><clef><sign>F</sign><line>4</line></clef></attributes>
      <note><pitch><step>C</step><octave>3</octave></pitch><duration>4</duration><type>whole</type></note>
    </measure>
    <measure number="2" implicit="yes" width="120">
      <note><pitch><step>D</step><octave>3</octave></pitch><duration>4</duration><type>whole</type></note>
    </measure>
  </part>
</score-partwise>"#;
    let score = parse(timewise);
    assert_eq!(score.parts.len(), 2);
    assert_eq!(score.parts[1].name.as_deref(), Some("Cello"));
    assert_eq!(score.parts[1].staves[0].measures.len(), 2);
    assert_eq!(
        serde_json::to_value(&score).unwrap(),
        serde_json::to_value(parse(partwise)).unwrap()
    );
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
            display: Some((Step::C, 5)),
            // Written as 39: MusicXML counts the keys from 1.
            sound: Some(38)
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
        NotePlacement::Unpitched {
            display: None,
            sound: None
        }
    );
}

#[test]
fn a_parts_only_instrument_is_its_notes_drum() {
    let text = include_str!("fixtures/percussion.musicxml")
        .replace("<instrument id=\"P1-I1\"/>", "")
        .replace("<instrument id=\"P1-I2\"/>", "");
    let sounds = |text: &str| {
        let score = parse(text);
        let events = &score.parts[0].staves[0].measures[0].voices[0].events;
        [0, 1].map(|event| match chord(&events[event]).notes[0].placement {
            NotePlacement::Unpitched { sound, .. } => sound,
            NotePlacement::Pitched(_) => panic!("expected a drum"),
        })
    };
    assert_eq!(sounds(&text), [None, None], "one of two is not known");
    let alone = text.replace(
        "<score-instrument id=\"P1-I2\">",
        "<score-instrument id=\"P1-I1\">",
    );
    assert_eq!(sounds(&alone), [Some(38), Some(38)]);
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
    assert_eq!(
        Transpose::sounding_quarters(clarinet.transpose, written).div_euclid(2),
        written.midi_number() - 2
    );
    assert_eq!(
        Transpose::sounding_quarters(cello.transpose, written).div_euclid(2),
        written.midi_number()
    );
}

#[test]
fn rejects_a_duration_without_divisions() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <note><rest/><duration>4</duration></note></measure></part></score-partwise>";
    let error = parse_score(xml).expect_err("a tick count without divisions means nothing");
    assert!(matches!(error, MusicXmlError::MissingDivisions { .. }));
}

#[test]
fn reads_decimal_divisions_and_durations() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1.5</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1.5</duration></note>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>0.75</duration></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    // Neither note carries a `<type>`, so its value is recovered from the
    // decimal tick count read against a decimal `<divisions>` — MusicXML
    // permits both to be fractional, even though none of the four exporters
    // this reader targets write them that way.
    assert_eq!(
        chord(&voice.events[0]).duration,
        Duration::new(NoteValue::Quarter)
    );
    assert_eq!(
        chord(&voice.events[1]).duration,
        Duration::new(NoteValue::Eighth)
    );
}

#[test]
fn a_whole_rest_filling_a_short_bar_is_the_bar_rest() {
    // Finale writes a 3/8 bar's rest as a whole rest lasting the bar, without
    // `measure="yes"`. The second bar's whole rest does not start the bar, and
    // the 4/4 bar's lasts exactly a whole note, so both stay written wholes.
    let xml = "<score-partwise><part id=\"P1\">\
        <measure number=\"1\"><attributes><divisions>2</divisions>\
        <time><beats>3</beats><beat-type>8</beat-type></time></attributes>\
        <note><rest/><duration>3</duration><type>whole</type></note></measure>\
        <measure number=\"2\">\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>eighth</type></note>\
        <note><rest/><duration>2</duration><type>whole</type></note></measure>\
        <measure number=\"3\"><attributes><time><beats>4</beats><beat-type>4</beat-type></time></attributes>\
        <note><rest/><duration>8</duration><type>whole</type></note></measure>\
        </part></score-partwise>";
    let score = parse(xml);
    let rest = |measure: usize, event: usize| match &score.parts[0].staves[0].measures[measure]
        .voices[0]
        .events[event]
    {
        Event::Rest(rest) => rest.duration,
        other => panic!("expected a rest, found {other:?}"),
    };
    assert_eq!(rest(0, 0), Duration::Measure);
    assert_eq!(rest(1, 1), Duration::new(NoteValue::Whole));
    assert_eq!(rest(2, 0), Duration::new(NoteValue::Whole));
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
    // Read past the bar's start, but the staff has no clef yet, so it is the
    // staff's opening clef rather than a change.
    assert_eq!(part.staves[1].measures[0].attributes.clef, Some(Clef::BASS));
    let lower = &part.staves[1].measures[0].voices[0];
    assert!(
        lower
            .events
            .iter()
            .all(|event| event.clef_change().is_none())
    );

    // The note read before the second <attributes> block is still there.
    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 1);
    let written = pitched(&chord(&upper.events[0]).notes[0]);
    assert_eq!((written.step, written.octave), (Step::C, 4));
}

#[test]
fn a_chord_note_on_the_other_staff_joins_nothing_it_should_not() {
    let score = parse(include_str!("fixtures/cross_staff_chord.musicxml"));
    let part = &score.parts[0];

    // Measure 1: C3 opens the lower staff, E4 the upper staff, then <chord/>
    // G3 lands back on the lower staff — the head it continues, E4, sits on
    // the other staff, so G3 gets an event of its own on the lower staff, at
    // E4's onset and after C3, rather than merging into C3's chord or
    // advancing the cursor.
    let lower = &part.staves[1].measures[0].voices[0];
    assert_eq!(lower.events.len(), 2);
    for event in &lower.events {
        assert_eq!(chord(event).notes.len(), 1);
    }
    let steps: Vec<Step> = lower
        .events
        .iter()
        .map(|event| pitched(&chord(event).notes[0]).step)
        .collect();
    assert_eq!(steps, vec![Step::C, Step::G]);
    assert_eq!(lower.length(&common()), Beats::new(1, 2));

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 3);
    assert!(!rest(&upper.events[0]).visible);
    assert_eq!(pitched(&chord(&upper.events[1]).notes[0]).step, Step::E);
    assert_eq!(pitched(&chord(&upper.events[2]).notes[0]).step, Step::F);
    assert_eq!(upper.length(&common()), Beats::new(1, 1));

    // Measure 2: the upper staff opens this time, so the cross-staff join
    // must not depend on which staff is read first in the bar.
    let upper = &part.staves[0].measures[1].voices[0];
    let steps: Vec<Step> = upper
        .events
        .iter()
        .map(|event| pitched(&chord(event).notes[0]).step)
        .collect();
    assert_eq!(steps, vec![Step::E, Step::F]);
    assert_eq!(upper.length(&common()), Beats::new(1, 2));

    let lower = &part.staves[1].measures[1].voices[0];
    assert_eq!(lower.events.len(), 1);
    assert_eq!(pitched(&chord(&lower.events[0]).notes[0]).step, Step::C);
}

#[test]
fn a_second_head_returning_to_a_staff_joins_the_one_the_chord_already_put_there() {
    // A voicing split 2 and 2 across the hands: C3+G3 on the lower staff,
    // E4+G4 on the upper one. The upper staff's first head, E4, has no event
    // of its own to join and starts one; G4 must join that event rather than
    // starting a second one beside it, or the upper staff would run to twice
    // the bar's length and push D4 a quarter late.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <note><chord/><pitch><step>G</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let lower = &part.staves[1].measures[0].voices[0];
    assert_eq!(lower.events.len(), 1);
    let steps: Vec<Step> = chord(&lower.events[0])
        .notes
        .iter()
        .map(|note| pitched(note).step)
        .collect();
    assert_eq!(steps, vec![Step::C, Step::G]);

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 2);
    let steps: Vec<Step> = chord(&upper.events[0])
        .notes
        .iter()
        .map(|note| pitched(note).step)
        .collect();
    assert_eq!(steps, vec![Step::E, Step::G]);
    assert_eq!(pitched(&chord(&upper.events[1]).notes[0]).step, Step::D);
    assert_eq!(upper.length(&common()), Beats::new(1, 2));
}

#[test]
fn a_fermata_on_a_head_that_crosses_into_another_chord_belongs_to_that_chord() {
    // E4 opens the upper staff; its two `<chord/>` heads are both written on
    // the lower staff, so neither has an event of its own to join there — the
    // first, G3, starts one and the second, C3, joins it (the same join this
    // shape exercises without a fermata in the test above). The fermata sits
    // on C3 alone: the source wrote one chord, but the reader splits it into
    // two, and the mark must follow the head into the chord it actually
    // lands in rather than staying with the one it was written under.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <note><chord/><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff>\
            <notations><fermata type=\"inverted\"/></notations></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 1);
    assert_eq!(chord(&upper.events[0]).fermata, None);

    let lower = &part.staves[1].measures[0].voices[0];
    assert_eq!(lower.events.len(), 1);
    let joined = chord(&lower.events[0]);
    let steps: Vec<Step> = joined.notes.iter().map(|note| pitched(note).step).collect();
    assert_eq!(steps, vec![Step::G, Step::C]);
    assert_eq!(
        joined.fermata,
        Some(Fermata {
            shape: FermataShape::Normal,
            placement: Some(Placement::Below),
        })
    );
}

#[test]
fn a_head_returning_to_a_different_voice_does_not_fall_through_to_the_cursor() {
    // The chord's three heads land in three different (staff, voice) pairs:
    // E4 opens staff 1 voice 1; G3 crosses to staff 2 voice 5, a voice this
    // bar has not used before; C3 crosses to staff 2 voice 1 instead — a
    // voice number the chord has not put a head on yet either, even though
    // its own staff already has (via G3). None of that may fall through to
    // the ordinary, cursor-driven path, which would pad staff 2 voice 1 with
    // a spacer it does not need and leave the bar too long.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>3</octave></pitch><duration>1</duration><voice>5</voice><type>quarter</type><staff>2</staff></note>\
        <note><chord/><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <note><pitch><step>F</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 2);
    assert_eq!(pitched(&chord(&upper.events[0]).notes[0]).step, Step::E);
    let steps: Vec<Step> = chord(&upper.events[1])
        .notes
        .iter()
        .map(|note| pitched(note).step)
        .collect();
    assert_eq!(steps, vec![Step::F, Step::G]);
    assert_eq!(upper.length(&common()), Beats::new(1, 2));

    let lower = &part.staves[1].measures[0];
    let voice_one = lower
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the lower staff");
    assert_eq!(voice_one.events.len(), 1);
    assert_eq!(pitched(&chord(&voice_one.events[0]).notes[0]).step, Step::C);
    // No spacer: the head landed exactly where it sounds, not after a
    // cursor-driven gap.
    assert_eq!(voice_one.length(&common()), Beats::new(1, 4));

    let voice_five = lower
        .voices
        .iter()
        .find(|voice| voice.number == 5)
        .expect("voice 5 on the lower staff");
    assert_eq!(voice_five.events.len(), 1);
    assert_eq!(
        pitched(&chord(&voice_five.events[0]).notes[0]).step,
        Step::G
    );
    assert_eq!(voice_five.length(&common()), Beats::new(1, 4));
}

#[test]
fn a_head_landing_inside_another_note_of_its_voice_takes_a_free_voice() {
    // C3 (half) already occupies the lower staff's own voice 1 for the whole
    // bar when a `<backup>` rewinds to let the upper staff write E4 and F4;
    // the chord's second head, G3, is written back on the lower staff at
    // F4's onset (beat 2), which sits inside C3's still-sounding half. That
    // voice is not free there, so the head takes a voice of its own on the
    // same staff instead of overlapping C3 or displacing it.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>2</duration><voice>1</voice><type>half</type><staff>2</staff></note>\
        <backup><duration>2</duration></backup>\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><pitch><step>F</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 2);
    assert_eq!(upper.length(&common()), Beats::new(1, 2));

    let lower = &part.staves[1].measures[0];
    let voice_one = lower
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the lower staff");
    assert_eq!(voice_one.events.len(), 1);
    assert_eq!(pitched(&chord(&voice_one.events[0]).notes[0]).step, Step::C);
    assert_eq!(voice_one.length(&common()), Beats::new(1, 2));

    let voice_two = lower
        .voices
        .iter()
        .find(|voice| voice.number == 2)
        .expect("the head to have taken a free voice");
    assert_eq!(voice_two.events.len(), 2);
    assert!(!rest(&voice_two.events[0]).visible);
    assert_eq!(pitched(&chord(&voice_two.events[1]).notes[0]).step, Step::G);
    assert_eq!(voice_two.length(&common()), Beats::new(1, 2));
}

#[test]
fn a_head_at_the_onset_of_an_equal_note_in_its_voice_joins_it_and_otherwise_takes_a_free_voice() {
    // m1: C3 is a whole note, so its voice is not free anywhere in the bar,
    // but the chord's other head, E4, opens at beat 1 on the upper staff —
    // exactly where C3 itself starts — so the crossing head joins C3 rather
    // than needing a voice of its own. m2 repeats the shape with E4 and G3
    // as quarters instead: G3 now lands at beat 1 too, but C3's own event
    // has already claimed that voice at that same onset with a different
    // length, so joining does not apply and the head takes a free voice.
    let xml = "<score-partwise><part id=\"P1\">\
        <measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>4</duration><voice>1</voice><type>whole</type><staff>2</staff></note>\
        <backup><duration>4</duration></backup>\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>4</duration><voice>1</voice><type>whole</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>3</octave></pitch><duration>4</duration><voice>1</voice><type>whole</type><staff>2</staff></note>\
        </measure>\
        <measure number=\"2\">\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>4</duration><voice>1</voice><type>whole</type><staff>2</staff></note>\
        <backup><duration>4</duration></backup>\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        </measure>\
        </part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let lower = &part.staves[1].measures[0];
    assert_eq!(lower.voices.len(), 1);
    let voice_one = &lower.voices[0];
    assert_eq!(voice_one.events.len(), 1);
    let steps: Vec<Step> = chord(&voice_one.events[0])
        .notes
        .iter()
        .map(|note| pitched(note).step)
        .collect();
    assert_eq!(steps, vec![Step::C, Step::G]);
    assert_eq!(
        chord(&voice_one.events[0]).duration,
        Duration::new(NoteValue::Whole)
    );
    assert_eq!(voice_one.length(&common()), Beats::new(1, 1));

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 1);
    assert_eq!(pitched(&chord(&upper.events[0]).notes[0]).step, Step::E);

    let lower = &part.staves[1].measures[1];
    let voice_one = lower
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the lower staff");
    assert_eq!(voice_one.events.len(), 1);
    assert_eq!(pitched(&chord(&voice_one.events[0]).notes[0]).step, Step::C);
    assert_eq!(
        chord(&voice_one.events[0]).duration,
        Duration::new(NoteValue::Whole)
    );

    let voice_two = lower
        .voices
        .iter()
        .find(|voice| voice.number == 2)
        .expect("the head to have taken a free voice");
    assert_eq!(voice_two.events.len(), 1);
    assert_eq!(pitched(&chord(&voice_two.events[0]).notes[0]).step, Step::G);
    assert_eq!(voice_two.length(&common()), Beats::new(1, 4));

    let upper = &part.staves[0].measures[1].voices[0];
    assert_eq!(upper.events.len(), 1);
    assert_eq!(upper.length(&common()), Beats::new(1, 4));
}

#[test]
fn a_head_crossing_onto_a_rest_leaves_the_rest_and_the_cursor_alone() {
    // The upper staff's own voice 1 opens with a whole rest, which occupies
    // the whole bar. The lower staff's chord — base E3, with heads G4 and B3
    // — crosses two heads there: the first, G4, lands on the same staff as
    // the rest and must not join it — a rest never accepts a chord note —
    // nor may it displace the rest by moving the cursor, so it takes a free
    // voice instead. The second, B3, returns to the same onset as E3 on the
    // lower staff's own voice and joins it normally.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><rest/><duration>4</duration><voice>1</voice><type>whole</type><staff>1</staff></note>\
        <backup><duration>4</duration></backup>\
        <note><pitch><step>E</step><octave>3</octave></pitch><duration>4</duration><voice>1</voice><type>whole</type><staff>2</staff></note>\
        <note><chord/><pitch><step>G</step><octave>4</octave></pitch><duration>4</duration><voice>1</voice><type>whole</type><staff>1</staff></note>\
        <note><chord/><pitch><step>B</step><octave>3</octave></pitch><duration>4</duration><voice>1</voice><type>whole</type><staff>2</staff></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let upper = &part.staves[0].measures[0];
    let voice_one = upper
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the upper staff");
    assert_eq!(voice_one.events.len(), 1);
    assert!(rest(&voice_one.events[0]).visible);
    assert_eq!(voice_one.length(&common()), Beats::new(1, 1));

    let voice_two = upper
        .voices
        .iter()
        .find(|voice| voice.number == 2)
        .expect("the head to have taken a free voice rather than the rest");
    assert_eq!(voice_two.events.len(), 1);
    assert_eq!(pitched(&chord(&voice_two.events[0]).notes[0]).step, Step::G);
    assert_eq!(voice_two.length(&common()), Beats::new(1, 1));

    let lower = &part.staves[1].measures[0].voices[0];
    assert_eq!(lower.events.len(), 1);
    let steps: Vec<Step> = chord(&lower.events[0])
        .notes
        .iter()
        .map(|note| pitched(note).step)
        .collect();
    assert_eq!(steps, vec![Step::E, Step::B]);
    assert_eq!(lower.length(&common()), Beats::new(1, 1));
}

#[test]
fn a_head_joins_the_chord_at_its_onset_not_the_last_one_in_the_voice() {
    // m1: staff 1 voice 1 writes four quarters before the chord's crossing
    // head, G4, returns to that staff at C4's onset — the first of the four,
    // not the last — so it must find and join that first event rather than
    // whichever one happens to be last in the voice. m2 repeats the shape at
    // the same onset but with a longer head, which no longer matches C4's
    // ticks and so takes a free voice instead of joining it.
    let xml = "<score-partwise><part id=\"P1\">\
        <measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><pitch><step>F</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <backup><duration>4</duration></backup>\
        <note><pitch><step>E</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <note><chord/><pitch><step>G</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        </measure>\
        <measure number=\"2\">\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><pitch><step>F</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <backup><duration>4</duration></backup>\
        <note><pitch><step>E</step><octave>3</octave></pitch><duration>4</duration><voice>1</voice><type>whole</type><staff>2</staff></note>\
        <note><chord/><pitch><step>G</step><octave>4</octave></pitch><duration>4</duration><voice>1</voice><type>whole</type><staff>1</staff></note>\
        </measure>\
        </part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 4);
    let steps: Vec<Step> = chord(&upper.events[0])
        .notes
        .iter()
        .map(|note| pitched(note).step)
        .collect();
    assert_eq!(steps, vec![Step::C, Step::G]);
    assert_eq!(pitched(&chord(&upper.events[1]).notes[0]).step, Step::D);
    assert_eq!(pitched(&chord(&upper.events[2]).notes[0]).step, Step::E);
    assert_eq!(pitched(&chord(&upper.events[3]).notes[0]).step, Step::F);
    assert_eq!(upper.length(&common()), Beats::new(1, 1));

    let lower = &part.staves[1].measures[0].voices[0];
    assert_eq!(lower.events.len(), 1);
    assert_eq!(pitched(&chord(&lower.events[0]).notes[0]).step, Step::E);

    let upper = &part.staves[0].measures[1];
    let voice_one = upper
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the upper staff");
    assert_eq!(voice_one.events.len(), 4);
    for event in &voice_one.events {
        assert_eq!(chord(event).notes.len(), 1);
    }
    assert_eq!(voice_one.length(&common()), Beats::new(1, 1));

    let voice_two = upper
        .voices
        .iter()
        .find(|voice| voice.number == 2)
        .expect("the longer head to have taken a free voice instead of joining C4");
    assert_eq!(voice_two.events.len(), 1);
    assert_eq!(pitched(&chord(&voice_two.events[0]).notes[0]).step, Step::G);
    assert_eq!(voice_two.length(&common()), Beats::new(1, 1));

    let lower = &part.staves[1].measures[1].voices[0];
    assert_eq!(lower.events.len(), 1);
    assert_eq!(pitched(&chord(&lower.events[0]).notes[0]).step, Step::E);
    assert_eq!(lower.length(&common()), Beats::new(1, 1));
}

#[test]
fn a_head_placed_before_its_staff_writes_its_own_note_leaves_that_note_room() {
    // m1: the chord's head crosses onto the lower staff before that staff
    // has written anything of its own this bar; only the pre-scan can say
    // that its own voice 1 will hold C3 at that same onset once the
    // `<backup>` lets it write it, so the head must take a free voice rather
    // than the one C3 is about to need. m2 repeats the shape with a head and
    // an own note both lasting a half, to prove the room is left for a
    // length, not just a point.
    let xml = "<score-partwise><part id=\"P1\">\
        <measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <backup><duration>1</duration></backup>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        </measure>\
        <measure number=\"2\">\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>2</duration><voice>1</voice><type>half</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>3</octave></pitch><duration>2</duration><voice>1</voice><type>half</type><staff>2</staff></note>\
        <backup><duration>2</duration></backup>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <note><pitch><step>D</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        </measure>\
        </part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 1);
    assert_eq!(upper.length(&common()), Beats::new(1, 4));

    let lower = &part.staves[1].measures[0];
    let voice_one = lower
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the lower staff");
    assert_eq!(voice_one.events.len(), 1);
    assert_eq!(pitched(&chord(&voice_one.events[0]).notes[0]).step, Step::C);
    assert_eq!(voice_one.length(&common()), Beats::new(1, 4));

    let voice_two = lower
        .voices
        .iter()
        .find(|voice| voice.number == 2)
        .expect("the head to have left room for the staff's own note");
    assert_eq!(voice_two.events.len(), 1);
    assert_eq!(pitched(&chord(&voice_two.events[0]).notes[0]).step, Step::G);
    assert_eq!(voice_two.length(&common()), Beats::new(1, 4));

    let lower = &part.staves[1].measures[1];
    let voice_one = lower
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the lower staff");
    assert_eq!(voice_one.events.len(), 2);
    assert_eq!(pitched(&chord(&voice_one.events[0]).notes[0]).step, Step::C);
    assert_eq!(pitched(&chord(&voice_one.events[1]).notes[0]).step, Step::D);
    assert_eq!(voice_one.length(&common()), Beats::new(1, 2));

    let voice_two = lower
        .voices
        .iter()
        .find(|voice| voice.number == 2)
        .expect("the head to have left room for the staff's own notes");
    assert_eq!(voice_two.events.len(), 1);
    assert_eq!(pitched(&chord(&voice_two.events[0]).notes[0]).step, Step::G);
    assert_eq!(voice_two.length(&common()), Beats::new(1, 2));

    let upper = &part.staves[0].measures[1].voices[0];
    assert_eq!(upper.events.len(), 1);
    assert_eq!(upper.length(&common()), Beats::new(1, 2));
}

#[test]
fn a_crossed_head_leaves_room_for_an_own_note_that_sounds_earlier_but_is_read_later() {
    // The base chord sits on staff 1 at beat 3; its crossing head, G3, lands
    // on staff 2, where a `<backup>` lets C3 write at beat 1 — before the
    // head's own onset, but only read afterwards, since events are only ever
    // appended. Placing G3 in staff 2's own voice 1 would not, on its own,
    // overlap C3's span, but it would still put G3 ahead of C3 in that
    // voice's event order once C3 is finally read — behind where it sounds.
    // The head must take a free voice instead, leaving voice 1 exactly what
    // C3 itself wrote.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><rest/><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><rest/><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <note><rest/><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <backup><duration>4</duration></backup>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let lower = &part.staves[1].measures[0];
    let voice_one = lower
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the lower staff");
    assert_eq!(voice_one.events.len(), 1);
    assert_eq!(pitched(&chord(&voice_one.events[0]).notes[0]).step, Step::C);
    assert_eq!(voice_one.length(&common()), Beats::new(1, 4));

    let voice_two = lower
        .voices
        .iter()
        .find(|voice| voice.number == 2)
        .expect("the head to have taken a free voice");
    assert_eq!(voice_two.events.len(), 2);
    assert!(!rest(&voice_two.events[0]).visible);
    assert_eq!(pitched(&chord(&voice_two.events[1]).notes[0]).step, Step::G);
    // No voice, including the one the head took, runs longer than the bar.
    assert_eq!(voice_two.length(&common()), Beats::new(3, 4));

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.length(&common()), Beats::new(1, 1));
}

#[test]
fn a_crossed_head_leaves_room_for_an_own_note_read_later_even_when_a_second_one_follows_it() {
    // The same shape as the previous test, except staff 2's own voice 1
    // writes a second note, D3, after a `<forward>` — both C3 and D3 sound
    // before the crossing head is done being placed but are read after it.
    // The head must still find them both unread and take a free voice,
    // leaving voice 1 to hold C3 and D3 exactly as their own onsets say.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><rest/><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><rest/><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <note><rest/><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <backup><duration>4</duration></backup>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <forward><duration>2</duration></forward>\
        <note><pitch><step>D</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let lower = &part.staves[1].measures[0];
    let voice_one = lower
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the lower staff");
    assert_eq!(voice_one.events.len(), 3);
    assert_eq!(pitched(&chord(&voice_one.events[0]).notes[0]).step, Step::C);
    assert!(!rest(&voice_one.events[1]).visible);
    assert_eq!(pitched(&chord(&voice_one.events[2]).notes[0]).step, Step::D);
    assert_eq!(voice_one.length(&common()), Beats::new(1, 1));

    let voice_two = lower
        .voices
        .iter()
        .find(|voice| voice.number == 2)
        .expect("the head to have taken a free voice");
    assert_eq!(voice_two.events.len(), 2);
    assert!(!rest(&voice_two.events[0]).visible);
    assert_eq!(pitched(&chord(&voice_two.events[1]).notes[0]).step, Step::G);
    assert_eq!(voice_two.length(&common()), Beats::new(3, 4));

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.length(&common()), Beats::new(1, 1));
}

#[test]
fn a_direction_left_after_a_crossed_head_lands_on_it_at_the_end_of_the_bar() {
    // The lower staff's only event this bar is a head that crossed from the
    // upper staff's chord; a direction written on the lower staff afterwards,
    // with nothing else there to take it, must still land on that event by
    // the end-of-measure rule rather than carrying into the next bar as if
    // the staff had produced nothing at all.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <direction><direction-type><words>niente</words></direction-type><staff>2</staff></direction>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let voice = &score.parts[0].staves[1].measures[0].voices[0];

    assert_eq!(voice.events.len(), 1);
    assert_eq!(
        chord(&voice.events[0]).directions,
        vec![Direction {
            kind: DirectionKind::Words {
                text: "niente".into(),
                italic: false,
                bold: false,
                size: None,
            },
            placement: None,
            source_height: None,
            offset: Beats::new(1, 4),
            shift: 0,
            align: None,
        }]
    );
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
fn a_chord_note_after_a_rest_starts_a_new_chord_and_a_second_head_joins_it() {
    // A `<chord/>` whose base turned out to be a rest has nothing to join,
    // so — same voice as the rest or not — it starts a fresh event of its
    // own, at the cursor. Falling through never updates `placed`, so a
    // second head returning to the same voice still sees the rest as the
    // last thing it placed, tries to join it the same way, fails the same
    // way, and falls through to the cursor again — which by now sits on the
    // chord the first head started, not the rest, so it joins that instead.
    // The result is one new chord holding both notes, not two chords of one
    // note each.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><rest/><duration>1</duration><type>quarter</type></note>\
        <note><chord/><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let voice = &score.parts[0].staves[0].measures[0].voices[0];

    assert_eq!(voice.events.len(), 2);
    assert!(matches!(voice.events[0], Event::Rest(_)));
    let steps: Vec<Step> = chord(&voice.events[1])
        .notes
        .iter()
        .map(|note| pitched(note).step)
        .collect();
    assert_eq!(steps, vec![Step::C, Step::E]);
    assert_eq!(voice.length(&common()), Beats::new(1, 2));
}

#[test]
fn a_crossed_heads_grace_and_its_tie_follow_it_to_the_free_voice_it_takes() {
    // The base of the chord, E4, is on staff 1; its crossing head, G3, is
    // written on staff 2 voice 1 — the same voice a grace immediately before
    // it also names — but staff 2 voice 1 is not free there: C3 already
    // occupies it for the whole span the head would need. The head must
    // take voice 2 instead, and its grace, which was waiting on voice 1
    // where the source wrote it, has to follow it there, tie and all, or
    // the tie's end would resolve nowhere and the curve would vanish.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>2</duration><voice>1</voice><type>half</type><staff>2</staff></note>\
        <backup><duration>2</duration></backup>\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><grace/><pitch><step>G</step><octave>3</octave></pitch><voice>1</voice><type>eighth</type><staff>2</staff><tie type=\"start\"/></note>\
        <note><chord/><pitch><step>G</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <note><pitch><step>G</step><octave>3</octave></pitch><duration>1</duration><voice>2</voice><type>quarter</type><staff>2</staff><tie type=\"stop\"/></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 1);

    let lower = &part.staves[1].measures[0];
    let voice_one = lower
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the lower staff");
    assert_eq!(voice_one.events.len(), 1);
    assert_eq!(pitched(&chord(&voice_one.events[0]).notes[0]).step, Step::C);

    let voice_two = lower
        .voices
        .iter()
        .find(|voice| voice.number == 2)
        .expect("the head to have taken a free voice");
    assert_eq!(voice_two.events.len(), 2);
    let head = chord(&voice_two.events[0]);
    assert_eq!(pitched(&head.notes[0]).step, Step::G);
    assert_eq!(head.graces.len(), 1);
    let grace_note = &head.graces[0].notes[0];
    assert_eq!(pitched(grace_note).step, Step::G);
    assert_eq!(pitched(grace_note).octave, 3);

    // The tie the grace started resolves to the later, explicitly-written
    // G3 in the same voice, proving the grace followed the head to voice 2
    // rather than being left behind on voice 1 with nothing to hang on.
    assert_eq!(curves(part), vec![(SpannerKind::Tie, None, (1, 0), (1, 1))]);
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

#[test]
fn a_notehead_fill_is_read_as_an_override_of_the_value() {
    let note = |value: &str, notehead: &str| {
        format!(
            "<note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration>\
             <type>{value}</type>{notehead}</note>"
        )
    };
    let xml = format!(
        "<score-partwise><part id=\"P1\"><measure number=\"1\">\
         <attributes><divisions>4</divisions></attributes>{}{}{}{}{}</measure></part></score-partwise>",
        note("16th", "<notehead filled=\"no\">normal</notehead>"),
        note("half", "<notehead filled=\"yes\">normal</notehead>"),
        note("16th", "<notehead filled=\"no\">diamond</notehead>"),
        note("16th", "<notehead filled=\"auto\">normal</notehead>"),
        note("16th", "<notehead>normal</notehead>"),
    );
    let score = parse(&xml);
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    let filled: Vec<Option<bool>> = events
        .iter()
        .map(|event| chord(event).notes[0].filled)
        .collect();
    assert_eq!(
        filled,
        vec![Some(false), Some(true), Some(false), None, None]
    );
    assert_eq!(chord(&events[2]).notes[0].head, NoteheadShape::Diamond);
}

#[test]
fn joins_text_runs_and_ignores_later_pages() {
    let score = parse(include_str!("fixtures/text_runs.musicxml"));

    // The page-2 credit repeats the title as a running head; only page 1 is
    // the score's own title, split here across two runs joined by a space.
    assert_eq!(score.info.title.as_deref(), Some("Sonata in C"));

    let voice = &score.parts[0].staves[0].measures[0].voices[0];
    assert_eq!(
        chord(&voice.events[0]).directions,
        vec![Direction {
            kind: DirectionKind::Words {
                text: "Allegro ma non troppo".into(),
                italic: false,
                bold: true,
                size: None,
            },
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }]
    );
}

#[test]
fn words_font_size_is_read_in_hundredths_of_a_point() {
    let score = parse(include_str!("fixtures/words_size.musicxml"));

    let sizes: Vec<Option<u16>> = score.parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices[0].events)
        .flat_map(|event| &chord(event).directions)
        .map(|direction| match direction.kind {
            DirectionKind::Words { size, .. } => size,
            ref other => panic!("expected words, found {other:?}"),
        })
        .collect();
    // A keyword size and a missing one read as none; the last direction takes
    // the size of its only run that has text.
    assert_eq!(
        sizes,
        [Some(975), Some(1050), None, None, Some(800)],
        "{sizes:?}"
    );
}

#[test]
fn a_line_break_in_a_title_credit_starts_the_subtitle() {
    let xml = "<score-partwise><part-list><score-part id=\"P1\"><part-name>Piano</part-name></score-part></part-list>\
        <credit page=\"1\">\
        <credit-type>title</credit-type>\
        <credit-words>An die ferne Geliebte</credit-words>\
        <credit-words xml:space=\"preserve\">&#160;\n</credit-words>\
        <credit-words>Op. 98</credit-words>\
        </credit>\
        <part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);

    // The middle run is nothing but a non-breaking space and a line break —
    // Finale's way of putting the subtitle on its own line inside one
    // `<credit>`. Joining every run with a space, as a plain title is, would
    // have swallowed that break.
    assert_eq!(score.info.title.as_deref(), Some("An die ferne Geliebte"));
    assert_eq!(score.info.subtitle.as_deref(), Some("Op. 98"));
}

#[test]
fn untyped_credits_are_read_by_position() {
    let score = parse(include_str!("fixtures/untyped_credits.musicxml"));

    // Every credit here has no <credit-type>; only its position on the page
    // says what it is. `<work-title>` and the composer `<creator>` are wrong
    // on purpose, to prove the credits win once they are placed.
    assert_eq!(score.info.title.as_deref(), Some("An die ferne Geliebte"));
    assert_eq!(score.info.subtitle.as_deref(), Some("Op. 98"));
    assert_eq!(score.info.lyricist.as_deref(), Some("Aloys Jeitteles"));
    assert_eq!(score.info.composer.as_deref(), Some("Ludwig van Beethoven"));
    assert_eq!(score.info.copyright.as_deref(), Some("Copyright 1816"));
}

#[test]
fn a_part_name_marked_print_object_no_is_kept_but_not_printed() {
    let note = "<measure number=\"1\"><attributes><divisions>1</divisions></attributes>        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>        </measure>";
    let xml = format!(
        "<score-partwise><part-list>         <score-part id=\"P1\"><part-name print-object=\"no\">Guitar</part-name>         <part-abbreviation>Gtr.</part-abbreviation></score-part>         <score-part id=\"P2\"><part-name>Voice</part-name>         <part-abbreviation print-object=\"no\">Vc.</part-abbreviation></score-part>         </part-list><part id=\"P1\">{note}</part><part id=\"P2\">{note}</part></score-partwise>"
    );
    let score = parse(&xml);

    let guitar = &score.parts[0];
    assert_eq!(guitar.name.as_deref(), Some("Guitar"));
    assert_eq!(guitar.abbreviation.as_deref(), Some("Gtr."));
    assert!(!guitar.print_name);
    assert!(guitar.print_abbreviation);

    let voice = &score.parts[1];
    assert_eq!(voice.name.as_deref(), Some("Voice"));
    assert_eq!(voice.abbreviation.as_deref(), Some("Vc."));
    assert!(voice.print_name);
    assert!(!voice.print_abbreviation);
}

#[test]
fn untyped_centred_credits_extend_a_typed_title() {
    let xml = "<score-partwise><part-list><score-part id=\"P1\"><part-name>Voice</part-name></score-part></part-list>\
        <defaults><page-layout><page-height>1760</page-height><page-width>1360</page-width></page-layout></defaults>\
        <credit page=\"1\"><credit-type>title</credit-type><credit-words>Ave Maria</credit-words></credit>\
        <credit page=\"1\"><credit-words default-y=\"1680\" justify=\"center\">(Ellen's Gesang III)</credit-words></credit>\
        <credit page=\"1\"><credit-words default-y=\"1580\" justify=\"center\">D. 839</credit-words></credit>\
        <part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);

    // A typed title credit already names the title, so no untyped credit is
    // elected in its place; both untyped centred credits become subtitle
    // lines instead, top to bottom.
    assert_eq!(score.info.title.as_deref(), Some("Ave Maria"));
    assert_eq!(
        score.info.subtitle.as_deref(),
        Some("(Ellen's Gesang III) D. 839")
    );
}

#[test]
fn a_superscript_ordinal_credit_run_is_glued_to_its_number() {
    let xml = "<score-partwise><part-list><score-part id=\"P1\"><part-name>Piano</part-name></score-part></part-list>\
        <defaults><page-layout><page-height>1760</page-height><page-width>1360</page-width></page-layout></defaults>\
        <credit page=\"1\"><credit-type>title</credit-type><credit-words>Sonata</credit-words></credit>\
        <credit page=\"1\"><credit-words default-y=\"1580\" justify=\"center\">3\n</credit-words>\
        <credit-words>rd\n</credit-words><credit-words> Movement\n</credit-words>\
        <credit-words>Opus 1</credit-words></credit>\
        <part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);

    // The ordinal is its own run on its own line, so the line join would
    // otherwise read "3 rd Movement".
    assert_eq!(score.info.subtitle.as_deref(), Some("3rd Movement Opus 1"));
}

#[test]
fn a_clef_change_inside_a_bar_lands_on_the_note_after_it() {
    let score = parse(include_str!("fixtures/mid_measure_clef.musicxml"));
    let lower = &score.parts[0].staves[1].measures[0];

    assert_eq!(lower.attributes.clef, Some(Clef::BASS));
    assert_eq!(lower.voices[0].events[0].clef_change(), None);
    assert_eq!(lower.voices[0].events[1].clef_change(), Some(Clef::TREBLE));
}

#[test]
fn a_clef_change_after_the_last_note_opens_the_next_bar() {
    let score = parse(include_str!("fixtures/mid_measure_clef.musicxml"));
    let lower_bar2 = &score.parts[0].staves[1].measures[1];
    let lower_bar3 = &score.parts[0].staves[1].measures[2];

    for event in &lower_bar2.voices[0].events {
        assert_eq!(event.clef_change(), None);
    }
    assert_eq!(lower_bar3.attributes.clef, Some(Clef::BASS));
}

#[test]
fn a_clef_change_after_the_last_note_of_the_part_closes_its_last_bar() {
    // Nothing is left to open with it, so the last bar of that staff carries it.
    let note = |staff: u8, step: &str, octave: u8| {
        format!(
            "<note><pitch><step>{step}</step><octave>{octave}</octave></pitch>\
             <duration>4</duration><voice>{staff}</voice><type>whole</type>\
             <staff>{staff}</staff></note>"
        )
    };
    let xml = format!(
        "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\">\
         <part-name>Piano</part-name></score-part></part-list><part id=\"P1\">\
         <measure number=\"1\"><attributes><divisions>1</divisions>\
         <time><beats>4</beats><beat-type>4</beat-type></time><staves>2</staves>\
         <clef number=\"1\"><sign>G</sign><line>2</line></clef>\
         <clef number=\"2\"><sign>F</sign><line>4</line></clef></attributes>\
         {a}<backup><duration>4</duration></backup>{b}</measure>\
         <measure number=\"2\">{a}<backup><duration>4</duration></backup>{b}\
         <attributes><clef number=\"2\"><sign>G</sign><line>2</line></clef>\
         </attributes></measure></part></score-partwise>",
        a = note(1, "C", 5),
        b = note(2, "C", 3),
    );
    let score = parse(&xml);
    let staves = &score.parts[0].staves;

    assert_eq!(staves[1].measures[1].closing_clef, Some(Clef::TREBLE));
    assert_eq!(staves[1].measures[1].attributes.clef, None);
    assert_eq!(staves[0].measures[1].closing_clef, None);
    assert_eq!(staves[1].measures[0].closing_clef, None);
}

#[test]
fn a_clef_change_after_a_mid_score_bar_is_not_a_closing_clef() {
    let score = parse(include_str!("fixtures/mid_measure_clef.musicxml"));

    for measure in &score.parts[0].staves[1].measures {
        assert_eq!(measure.closing_clef, None);
    }
}

#[test]
fn a_clef_at_the_bars_start_is_still_the_bars_clef() {
    // A `<clef>` read at cursor 0 keeps setting the measure's own clef, exactly
    // as before this reader learned to hold one mid-measure.
    let score = parse(include_str!("fixtures/piano_two_staves.musicxml"));
    let upper = &score.parts[0].staves[0].measures[0];
    let lower = &score.parts[0].staves[1].measures[0];

    assert_eq!(upper.attributes.clef, Some(Clef::TREBLE));
    assert_eq!(lower.attributes.clef, Some(Clef::BASS));
    for voice in &upper.voices {
        for event in &voice.events {
            assert_eq!(event.clef_change(), None);
        }
    }
}

#[test]
fn a_beam_crossing_staves_stays_in_one_voice() {
    let score = parse(include_str!("fixtures/cross_staff_beam.musicxml"));
    let part = &score.parts[0];

    // The first group's base is written on the upper staff; two of its four
    // members cross to the lower one, but the whole group stays in the
    // upper staff's own voice 1 rather than splitting across staves.
    let upper = part.staves[0].measures[0]
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the upper staff");
    assert_eq!(upper.events.len(), 4);
    let shifts: Vec<i8> = upper
        .events
        .iter()
        .map(|event| chord(event).staff_shift)
        .collect();
    assert_eq!(shifts, vec![0, 1, 1, 0]);
    let beams: Vec<Vec<BeamAction>> = upper
        .events
        .iter()
        .map(|event| chord(event).beams.clone())
        .collect();
    assert_eq!(
        beams,
        vec![
            vec![BeamAction::Begin],
            vec![BeamAction::Continue],
            vec![BeamAction::Continue],
            vec![BeamAction::End],
        ]
    );

    // The second group's base is written on the lower staff and starts a
    // half note later than the first — the bar's first half belongs to the
    // first group even though two of its notes are drawn here — and its own
    // 3rd member crosses the other way.
    let lower = &part.staves[1].measures[0];
    let lower_v1 = lower
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the lower staff");
    assert_eq!(lower_v1.events.len(), 5);
    assert!(!rest(&lower_v1.events[0]).visible);
    assert_eq!(
        rest(&lower_v1.events[0]).duration,
        Duration::new(NoteValue::Half)
    );
    let shifts: Vec<i8> = lower_v1.events[1..]
        .iter()
        .map(|event| chord(event).staff_shift)
        .collect();
    assert_eq!(shifts, vec![0, 0, -1, 0]);

    // The backed-up whole note in the lower staff's own voice 2 is read
    // exactly as it would be without any crossing nearby.
    let lower_v2 = lower
        .voices
        .iter()
        .find(|voice| voice.number == 2)
        .expect("voice 2 on the lower staff");
    assert_eq!(lower_v2.events.len(), 1);
    assert_eq!(chord(&lower_v2.events[0]).staff_shift, 0);
}

#[test]
fn a_group_left_open_at_the_bar_end_still_crosses() {
    let score = parse(include_str!("fixtures/cross_staff_beam.musicxml"));
    let lower = &score.parts[0].staves[1].measures[1];
    let voice = lower
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the lower staff");
    // The bar's last group begins on the lower staff and is closed only by
    // the bar's end, with no `<beam>` ever saying `end`; its crossed member
    // still gets the shift it would have gotten from an explicit close.
    assert_eq!(voice.events.len(), 4);
    let shifts: Vec<i8> = voice
        .events
        .iter()
        .map(|event| chord(event).staff_shift)
        .collect();
    assert_eq!(shifts, vec![0, -1, 0, -1]);
}

#[test]
fn a_crossed_head_inside_a_crossed_group_follows_its_base() {
    let score = parse(include_str!("fixtures/cross_staff_beam.musicxml"));
    let lower = &score.parts[0].staves[1].measures[1];
    let voice = lower
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the lower staff");
    // The base is read into the lower staff's voice and drawn on the upper
    // one; the `<chord/>` head under it is written on the lower staff
    // itself, so read independently it would look unshifted, but it joins
    // the base's event and so is drawn with the base's own shift.
    let base = chord(&voice.events[1]);
    assert_eq!(base.notes.len(), 2);
    assert_eq!(base.staff_shift, -1);
    assert_eq!(pitched(&base.notes[0]).step, Step::C);
    assert_eq!(pitched(&base.notes[1]).step, Step::G);
}

#[test]
fn a_rest_with_no_beam_inside_a_crossed_group_neither_extends_nor_closes_it() {
    let score = parse(include_str!("fixtures/cross_staff_beam.musicxml"));
    let part = &score.parts[0];

    // The group still runs from its first note to its last: the rest in the
    // middle, carrying no `<beam>`, neither joins it nor cuts it short. (The
    // model still pads the home voice for the time the rest occupies
    // elsewhere, so an invisible rest lands between the two chords.)
    let upper = &part.staves[0].measures[2];
    let voice = upper
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the upper staff");
    let chords: Vec<&Chord> = voice
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .collect();
    assert_eq!(chords.len(), 3);
    assert_eq!(
        chords
            .iter()
            .map(|chord| chord.staff_shift)
            .collect::<Vec<_>>(),
        vec![0, 1, 1]
    );
    assert_eq!(
        chords
            .iter()
            .map(|chord| chord.beams.clone())
            .collect::<Vec<_>>(),
        vec![
            vec![BeamAction::Begin],
            vec![BeamAction::Continue],
            vec![BeamAction::End],
        ]
    );

    // The rest keeps its own written staff rather than following the group.
    let lower = &part.staves[1].measures[2];
    let lower_voice = lower
        .voices
        .iter()
        .find(|voice| voice.number == 1)
        .expect("voice 1 on the lower staff");
    let written = lower_voice
        .events
        .iter()
        .find_map(|event| match event {
            Event::Rest(rest) if rest.visible => Some(rest),
            _ => None,
        })
        .expect("the written rest");
    assert_eq!(written.duration, Duration::new(NoteValue::Eighth));
}

#[test]
fn a_chord_head_under_an_unshifted_beamed_base_is_not_swept_into_crossing() {
    // The beam group itself never crosses staves — both its members are
    // staff 2 — only a `<chord/>` head under the base names the other staff.
    // Counting that head as a group member would make the group look like it
    // crosses and fold the head into the base's chord on the lower staff,
    // leaving a right hand written this way drawn in the bass.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>eighth</type><staff>2</staff><beam number=\"1\">begin</beam></note>\
        <note><chord/><pitch><step>G</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>eighth</type><staff>1</staff></note>\
        <note><pitch><step>D</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>eighth</type><staff>2</staff><beam number=\"1\">end</beam></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let lower = &part.staves[1].measures[0].voices[0];
    assert_eq!(lower.events.len(), 2);
    assert_eq!(chord(&lower.events[0]).staff_shift, 0);
    assert_eq!(chord(&lower.events[1]).staff_shift, 0);
    let steps: Vec<Step> = lower
        .events
        .iter()
        .map(|event| pitched(&chord(event).notes[0]).step)
        .collect();
    assert_eq!(steps, vec![Step::C, Step::D]);
    assert_eq!(chord(&lower.events[0]).beams, vec![BeamAction::Begin]);
    assert_eq!(chord(&lower.events[1]).beams, vec![BeamAction::End]);

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 1);
    assert_eq!(chord(&upper.events[0]).staff_shift, 0);
    assert_eq!(pitched(&chord(&upper.events[0]).notes[0]).step, Step::G);
}

#[test]
fn every_head_of_the_chord_closing_a_crossed_group_follows_its_base() {
    // The group is homed on staff 2 and closes on a three-note chord written
    // on staff 1. The heads after the closing base name staff 1 as well, not
    // the home staff, so only following the base keeps them in its chord.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>eighth</type><staff>2</staff><beam number=\"1\">begin</beam></note>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>eighth</type><staff>1</staff><beam number=\"1\">end</beam></note>\
        <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>eighth</type><staff>1</staff></note>\
        <note><chord/><pitch><step>G</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>eighth</type><staff>1</staff></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let lower = &part.staves[1].measures[0].voices[0];
    assert_eq!(lower.events.len(), 2);
    let closing = chord(&lower.events[1]);
    assert_eq!(closing.staff_shift, -1);
    let steps: Vec<Step> = closing
        .notes
        .iter()
        .map(|note| pitched(note).step)
        .collect();
    assert_eq!(steps, vec![Step::C, Step::E, Step::G]);

    // Nothing is left behind on the upper staff.
    assert!(part.staves[0].measures[0].voices.is_empty());
}

#[test]
fn a_voice_moving_between_staves_without_a_collision_keeps_the_staff_each_note_names() {
    // No beam says where the voice belongs. The lower staff's note of the
    // same number sounds after the one that moved down, so nothing is in its
    // way and each note is read on the staff it names.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>5</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        <note><pitch><step>D</step><octave>5</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <backup><duration>3</duration></backup>\
        <forward><duration>3</duration></forward>\
        <note><pitch><step>G</step><octave>2</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>2</staff></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 3);
    assert_eq!(chord(&upper.events[0]).staff_shift, 0);
    assert!(!rest(&upper.events[1]).visible);
    assert_eq!(chord(&upper.events[2]).staff_shift, 0);

    let lower = &part.staves[1].measures[0].voices[0];
    assert_eq!(lower.events.len(), 4);
    assert!(!rest(&lower.events[0]).visible);
    assert!(!rest(&lower.events[2]).visible);
    for (at, step) in [(1, Step::C), (3, Step::G)] {
        let chord = chord(&lower.events[at]);
        assert_eq!(chord.staff_shift, 0);
        assert_eq!(pitched(&chord.notes[0]).step, step);
    }
}

#[test]
fn colliding_voices_with_a_staff_to_spare_take_the_staves_their_notes_name() {
    // Two voices numbered 1 on three staves. The first crosses down to the
    // third, where the second already sounds; they belong to the first and
    // third staves, which most of their notes name.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>3</staves></attributes>\
        <note><pitch><step>C</step><octave>5</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>1</staff></note>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>quarter</type><staff>3</staff></note>\
        <backup><duration>2</duration></backup>\
        <note><pitch><step>C</step><octave>2</octave></pitch><duration>2</duration><voice>1</voice><type>half</type><staff>3</staff></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let top = &part.staves[0].measures[0].voices[0];
    assert_eq!(top.events.len(), 2);
    assert_eq!(chord(&top.events[1]).staff_shift, 2);
    assert!(part.staves[1].measures[0].voices.is_empty());
    let bottom = &part.staves[2].measures[0].voices[0];
    assert_eq!(bottom.events.len(), 1);
    assert_eq!(chord(&bottom.events[0]).staff_shift, 0);
}

#[test]
fn a_grace_before_a_crossed_note_waits_under_the_homes_staff() {
    // The grace is written on the staff its note is drawn on (staff 1), but
    // the beamed group that note belongs to is homed on staff 2; the grace
    // must wait there too, or `push_chord` never finds it once the note
    // lands.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>eighth</type><staff>2</staff><beam number=\"1\">begin</beam></note>\
        <note><grace/><pitch><step>G</step><octave>4</octave></pitch><type>eighth</type><voice>1</voice><staff>1</staff></note>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>eighth</type><staff>1</staff><beam number=\"1\">end</beam></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let lower = &part.staves[1].measures[0].voices[0];
    assert_eq!(lower.events.len(), 2);
    let second = chord(&lower.events[1]);
    assert_eq!(second.staff_shift, -1);
    assert_eq!(pitched(&second.notes[0]).step, Step::D);
    assert_eq!(second.graces.len(), 1);
    assert_eq!(pitched(&second.graces[0].notes[0]).step, Step::G);
    assert_eq!(second.graces[0].staff_shift, 0);
}

#[test]
fn a_grace_on_the_home_staff_of_a_beam_crossed_note_stays_there() {
    // Same group as above, but the grace is written on staff 2, the staff
    // the group is homed on while its note is drawn on staff 1: the chord is
    // shifted up, and the grace is drawn one staff below it.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><voice>1</voice><type>eighth</type><staff>2</staff><beam number=\"1\">begin</beam></note>\
        <note><grace/><pitch><step>G</step><octave>3</octave></pitch><type>eighth</type><voice>1</voice><staff>2</staff></note>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><voice>1</voice><type>eighth</type><staff>1</staff><beam number=\"1\">end</beam></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let lower = &part.staves[1].measures[0].voices[0];
    assert_eq!(lower.events.len(), 2);
    let second = chord(&lower.events[1]);
    assert_eq!(second.staff_shift, -1);
    assert_eq!(second.graces.len(), 1);
    assert_eq!(second.graces[0].staff_shift, 1);
}

#[test]
fn a_grace_on_the_other_staff_ornaments_the_next_note_of_its_voice() {
    // A slashed grace written on the lower staff leads into a note on the
    // upper one, in the same voice; the lower staff keeps only its own rest.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>8</divisions><time><beats>6</beats><beat-type>8</beat-type></time><staves>2</staves></attributes>\
        <note><grace slash=\"yes\"/><pitch><step>G</step><octave>3</octave></pitch><voice>1</voice><type>eighth</type><staff>2</staff><notations><slur type=\"start\" number=\"1\"/></notations></note>\
        <note><pitch><step>G</step><octave>4</octave></pitch><duration>36</duration><voice>1</voice><type>half</type><dot/><staff>1</staff><notations><slur type=\"stop\" number=\"1\"/><fermata/></notations></note>\
        <backup><duration>36</duration></backup>\
        <note><rest measure=\"yes\"/><duration>36</duration><voice>2</voice><staff>2</staff><notations><fermata/></notations></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let upper = &part.staves[0].measures[0].voices[0];
    assert_eq!(upper.events.len(), 1);
    let note = chord(&upper.events[0]);
    assert_eq!(pitched(&note.notes[0]).step, Step::G);
    assert_eq!(note.graces.len(), 1);
    let grace = &note.graces[0];
    assert_eq!(pitched(&grace.notes[0]).step, Step::G);
    assert_eq!(pitched(&grace.notes[0]).octave, 3);
    assert!(grace.slash);
    assert_eq!(grace.staff_shift, 1);

    let lower = &part.staves[1].measures[0];
    assert_eq!(lower.voices.len(), 1);
    assert_eq!(lower.voices[0].number, 2);
    assert_eq!(lower.voices[0].events.len(), 1);
    rest(&lower.voices[0].events[0]);
    assert!(part.spanners.is_empty());
}

#[test]
fn a_grace_above_the_note_it_ornaments_carries_a_negative_shift() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><grace/><pitch><step>E</step><octave>5</octave></pitch><type>eighth</type><voice>1</voice><staff>1</staff></note>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>4</duration><voice>1</voice><type>whole</type><staff>2</staff></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let lower = &part.staves[1].measures[0].voices[0];
    let note = chord(&lower.events[0]);
    assert_eq!(note.graces.len(), 1);
    assert_eq!(note.graces[0].staff_shift, -1);
}

#[test]
fn a_grace_does_not_reach_past_a_backup() {
    // The grace ends the upper staff's voice 1; the lower staff's voice 1,
    // written after the `<backup>`, is another line and takes nothing.
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>5</octave></pitch><duration>2</duration><voice>1</voice><type>half</type><staff>1</staff></note>\
        <note><grace/><pitch><step>E</step><octave>5</octave></pitch><type>eighth</type><voice>1</voice><staff>1</staff></note>\
        <backup><duration>2</duration></backup>\
        <note><pitch><step>C</step><octave>3</octave></pitch><duration>2</duration><voice>1</voice><type>half</type><staff>2</staff></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);
    let part = &score.parts[0];

    let lower = &part.staves[1].measures[0].voices[0];
    assert!(chord(&lower.events[0]).graces.is_empty());
}

/// The octave line among a part's spanners whose `from` is `from`, if any.
fn octave_line(part: &Part, from: Id) -> Option<&Spanner> {
    part.spanners.iter().find(|spanner| {
        matches!(spanner.kind, SpannerKind::OctaveLine { .. }) && spanner.from == from
    })
}

#[test]
fn an_octave_shift_spans_the_chords_it_covers() {
    let score = parse(include_str!("fixtures/octave_shift.musicxml"));
    let part = &score.parts[0];
    let bar1 = &part.staves[0].measures[0].voices[0];
    let d5 = chord(&bar1.events[1]).id;
    let a5 = chord(&bar1.events[5]).id;

    // The eighth rest at the bar's start is read before the shift's start
    // even exists (the `<direction>` follows it), so there is nothing yet
    // for it to take; the D5 chord after it is the first candidate. The
    // closing direction stands after the bar's last note (B5) with a
    // negative offset that lands back inside the note before it (A5), the
    // shape Finale writes; B5 follows A5 precisely so that ignoring the
    // offset would resolve the stop to B5 instead of A5.
    let line = octave_line(part, d5).expect("an octave line starting on the D5 chord");
    assert_eq!(line.kind, SpannerKind::OctaveLine { octaves: 1 });
    assert_eq!(line.to, a5);
}

#[test]
fn an_octave_shift_stopped_before_a_note_ends_on_the_one_before() {
    let score = parse(include_str!("fixtures/octave_shift.musicxml"));
    let part = &score.parts[0];
    let bar2 = &part.staves[0].measures[1].voices[0];
    let c4 = chord(&bar2.events[0]).id;
    let d4 = chord(&bar2.events[1]).id;
    let e4 = chord(&bar2.events[2]).id;
    let f4 = chord(&bar2.events[3]).id;

    // The stop is written before the fourth note (F4) with no offset of its
    // own, so it stands where F4 starts and the line ends on the chord before,
    // E4. The slur reuses the same
    // `number` as the line but is a different `EndKey` variant, so the two
    // pair independently: 1st note to 4th for the slur, 2nd to 3rd for the
    // line.
    let line = octave_line(part, d4).expect("an octave line starting on the D4 chord");
    assert_eq!(line.kind, SpannerKind::OctaveLine { octaves: -2 });
    assert_eq!(line.to, e4);

    let slur = part
        .spanners
        .iter()
        .find(|spanner| spanner.kind == SpannerKind::Slur)
        .expect("the slur from the 1st note to the 4th");
    assert_eq!(slur.from, c4);
    assert_eq!(slur.to, f4);
}

#[test]
fn an_octave_shift_waits_for_the_next_chord() {
    let score = parse(include_str!("fixtures/octave_shift.musicxml"));
    let part = &score.parts[0];
    let bar4 = &part.staves[0].measures[3].voices[0];
    let c5 = chord(&bar4.events[0]).id;
    let d5 = chord(&bar4.events[1]).id;

    // Bar 3 opens the line over nothing but rests; it carries forward,
    // untouched, until the first chord of bar 4 finally takes it, rather
    // than being dropped for want of a chord in its own bar or wrongly
    // landing on the rest that precedes it.
    let line = octave_line(part, c5).expect("an octave line starting on bar 4's first chord");
    assert_eq!(line.kind, SpannerKind::OctaveLine { octaves: 1 });
    assert_eq!(line.to, d5);
}

#[test]
fn an_octave_shift_prefers_the_voice_it_started_in() {
    let score = parse(include_str!("fixtures/octave_shift.musicxml"));
    let part = &score.parts[0];
    let bar5 = &part.staves[0].measures[4];
    let voice2 = bar5
        .voices
        .iter()
        .find(|voice| voice.number == 2)
        .expect("voice 2");
    let c4 = chord(&voice2.events[0]).id;
    let d4 = chord(&voice2.events[1]).id;

    // Voice 1's last quarter, E6, starts with voice 2's D4. Of the two the
    // line ends on the one in voice 2, where it started: the stop names no
    // voice.
    let line = octave_line(part, c4).expect("an octave line starting on the voice 2 C4 chord");
    assert_eq!(line.kind, SpannerKind::OctaveLine { octaves: 1 });
    assert_eq!(line.to, d4);
}

#[test]
fn an_octave_shift_stop_falls_back_to_the_previous_bars_last_chord() {
    let score = parse(include_str!("fixtures/octave_shift.musicxml"));
    let part = &score.parts[0];
    let bar6 = &part.staves[0].measures[5].voices[0];
    let f5 = chord(&bar6.events[0]).id;
    let g5 = chord(&bar6.events[1]).id;

    // Bar 6's own last event is a rest, not the G5 chord before it, so the
    // fallback this staff offers must be found by searching the bar's own
    // chords rather than trusting whichever event happened to be pushed
    // last. The stop, written at the very start of bar 7 before anything
    // there has sounded, resolves to G5 rather than a chord left over from
    // bar 5's unrelated line.
    let line = octave_line(part, f5).expect("an octave line starting on the F5 chord");
    assert_eq!(line.kind, SpannerKind::OctaveLine { octaves: 1 });
    assert_eq!(line.to, g5);
}

#[test]
fn an_octave_shift_offset_clamps_at_the_bars_start() {
    let score = parse(include_str!("fixtures/octave_shift.musicxml"));
    let part = &score.parts[0];
    let bar8 = &part.staves[0].measures[7];
    let voice2 = bar8
        .voices
        .iter()
        .find(|voice| voice.number == 2)
        .expect("voice 2");
    let c4 = chord(&voice2.events[0]).id;

    // The offset is negative enough to push the shift's start before the
    // bar even begins; clamped at zero rather than reset to where the
    // direction stood (after B5), it still waits at the bar's start and the
    // `<backup>` that follows reveals voice 2's C4, still early enough to
    // take it.
    octave_line(part, c4).expect("an octave line starting on the voice 2 C4 chord");
}

/// One 4/4 bar at one division to the quarter, with `body` as its content.
fn one_bar(body: &str) -> Score {
    parse(&format!(
        "<score-partwise><part id=\"P1\"><measure number=\"1\">\
         <attributes><divisions>1</divisions></attributes>{body}</measure></part></score-partwise>"
    ))
}

fn quarter(step: &str, voice: u8) -> String {
    format!(
        "<note><pitch><step>{step}</step><octave>5</octave></pitch><duration>1</duration>\
         <voice>{voice}</voice><type>quarter</type></note>"
    )
}

fn shift(kind: &str, offset: i32) -> String {
    format!(
        "<direction><direction-type><octave-shift type=\"{kind}\" size=\"8\"/></direction-type>\
         <offset>{offset}</offset></direction>"
    )
}

/// The voice and event of each end of the only octave line.
fn octave_line_ends(score: &Score) -> [(u8, usize); 2] {
    let part = &score.parts[0];
    let [line] = part.spanners.as_slice() else {
        panic!("one octave line, not {}", part.spanners.len());
    };
    [line.from, line.to].map(|id| {
        part.staves[0].measures[0]
            .voices
            .iter()
            .find_map(|voice| {
                let event = voice.events.iter().position(|event| event.id() == id)?;
                Some((voice.number, event))
            })
            .expect("an end in the first bar")
    })
}

#[test]
fn an_octave_shift_is_placed_by_its_moment_not_its_voice() {
    // Voice 1 is written whole before voice 2, which holds the first chord of
    // the line; its stop comes first in the file.
    let score = one_bar(&format!(
        "<forward><duration>1</duration></forward>{}{}<backup><duration>2</duration></backup>{}{}",
        quarter("F", 1),
        shift("stop", 0),
        shift("down", 0),
        quarter("C", 2),
    ));
    assert_eq!(octave_line_ends(&score), [(2, 0), (1, 1)]);
}

#[test]
fn an_octave_shift_starts_at_the_earliest_chord_of_any_voice() {
    let score = one_bar(&format!(
        "{}<forward><duration>2</duration></forward>{}{}<backup><duration>3</duration></backup>\
         <forward><duration>1</duration></forward>{}",
        shift("down", 0),
        quarter("F", 1),
        shift("stop", 0),
        quarter("C", 2),
    ));
    assert_eq!(octave_line_ends(&score), [(2, 1), (1, 1)]);
}

#[test]
fn an_octave_shift_stop_with_an_offset_covers_the_notes_before_that_moment() {
    // Written before the last note, but placed after it.
    let score = one_bar(&format!(
        "{}{}{}{}",
        shift("down", 0),
        quarter("C", 1),
        shift("stop", 1),
        quarter("D", 1),
    ));
    assert_eq!(octave_line_ends(&score), [(1, 0), (1, 1)]);
}

#[test]
fn an_octave_shift_stop_offset_onto_the_note_before_it_covers_that_note() {
    let score = one_bar(&format!(
        "{}{}{}{}",
        shift("down", 0),
        quarter("C", 1),
        quarter("D", 1),
        shift("stop", -1),
    ));
    assert_eq!(octave_line_ends(&score), [(1, 0), (1, 1)]);
}

#[test]
fn an_octave_shift_start_offset_does_not_reach_the_note_before_it() {
    let score = one_bar(&format!(
        "{}{}{}{}",
        quarter("C", 1),
        shift("down", -1),
        quarter("D", 1),
        shift("stop", 0),
    ));
    assert_eq!(octave_line_ends(&score), [(1, 1), (1, 1)]);
}

#[test]
fn an_octave_shift_closed_where_it_opened_is_dropped() {
    let score = one_bar(&format!(
        "{}{}{}{}",
        quarter("C", 1),
        shift("down", 0),
        shift("stop", 0),
        quarter("D", 1),
    ));
    assert!(score.parts[0].spanners.is_empty());
}

#[test]
fn reads_wavy_lines() {
    let score = parse(include_str!("fixtures/wavy_lines.musicxml"));
    let part = &score.parts[0];

    let bar1 = &part.staves[0].measures[0].voices[0];
    let c5 = chord(&bar1.events[0]);
    assert_eq!(c5.ornament, Some(Ornament::new(OrnamentKind::Trill)));

    let bar2 = &part.staves[0].measures[1].voices[0];
    let d5 = chord(&bar2.events[0]).id;

    let bar3 = &part.staves[0].measures[2].voices[0];
    let f5 = chord(&bar3.events[0]).id;

    // The whole note's wavy line (number defaults to 1) and its slur, which
    // reuses that same number, pair independently rather than crossing.
    let trill_line = part
        .spanners
        .iter()
        .find(|spanner| spanner.kind == SpannerKind::TrillLine && spanner.from == c5.id)
        .expect("a wavy line from the whole note");
    assert_eq!(trill_line.to, d5);
    assert_eq!(trill_line.placement, None);

    let slur = part
        .spanners
        .iter()
        .find(|spanner| spanner.kind == SpannerKind::Slur && spanner.from == c5.id)
        .expect("a slur from the whole note, kept separate from the wavy line");
    assert_eq!(slur.to, d5);

    // The quarter note's own start and stop (number 2, placed below) pair
    // with each other: a spanner whose ends are the same chord.
    let self_line = part
        .spanners
        .iter()
        .find(|spanner| spanner.kind == SpannerKind::TrillLine && spanner.from == f5)
        .expect("a wavy line starting and stopping on the quarter note");
    assert_eq!(self_line.to, f5);
    assert_eq!(self_line.placement, Some(Placement::Below));

    // The `continue` on the next quarter opens and closes nothing, so only
    // the two lines above and the one slur exist: nothing extra was paired.
    assert_eq!(
        part.spanners
            .iter()
            .filter(|spanner| spanner.kind == SpannerKind::TrillLine)
            .count(),
        2
    );
    assert_eq!(
        part.spanners
            .iter()
            .filter(|spanner| spanner.kind == SpannerKind::Slur)
            .count(),
        1
    );
}

/// The chord name a direction holds, panicking on anything else: every
/// direction the chord-name tests build is expected to be one.
fn harmony(direction: &Direction) -> &Harmony {
    match &direction.kind {
        DirectionKind::Harmony(harmony) => harmony,
        other => panic!("expected a chord name, found {other:?}"),
    }
}

/// Every chord name landed on an event of `measure`, across every staff and
/// voice, in no particular order — landing order depends on read order and
/// the end-of-bar rule, which is not what these tests check.
fn harmonies_in_measure(part: &Part, measure: usize) -> Vec<&Harmony> {
    part.staves
        .iter()
        .flat_map(|staff| &staff.measures[measure].voices)
        .flat_map(|voice| &voice.events)
        .flat_map(|event| match event {
            Event::Chord(chord) => chord.directions.iter(),
            Event::Rest(rest) => rest.directions.iter(),
        })
        .filter_map(|direction| match &direction.kind {
            DirectionKind::Harmony(harmony) => Some(harmony),
            _ => None,
        })
        .collect()
}

#[test]
fn a_chord_name_is_read_onto_the_note_it_stands_before() {
    let score = parse(include_str!("fixtures/harmony.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];
    let whole_note = chord(&voice.events[0]);
    assert_eq!(whole_note.directions.len(), 2);

    let name = harmony(&whole_note.directions[0]);
    assert_eq!(
        name,
        &Harmony {
            root: HarmonyNote {
                step: Step::B,
                alter: -1,
            },
            kind: ChordKind::MajorSeventh,
            text: None,
            bass: Some(HarmonyNote {
                step: Step::D,
                alter: 0,
            }),
            degrees: Vec::new(),
        }
    );
    assert_eq!(whole_note.directions[0].offset, Beats::from_integer(0));
}

#[test]
fn a_chord_name_inside_a_held_note_keeps_its_position() {
    let score = parse(include_str!("fixtures/harmony.musicxml"));
    let voice = &score.parts[0].staves[0].measures[0].voices[0];
    let whole_note = chord(&voice.events[0]);

    // The whole note is the only event staff 1 produces this bar, so a chord
    // name written mid-bar (a `<backup>` puts it halfway through the note)
    // lands on it too, through the end-of-bar rule, with an offset that
    // remembers where it was actually written.
    let name = harmony(&whole_note.directions[1]);
    assert_eq!(
        name,
        &Harmony {
            root: HarmonyNote {
                step: Step::E,
                alter: -1,
            },
            kind: ChordKind::Dominant,
            text: Some("7".to_owned()),
            bass: None,
            degrees: vec![Degree {
                value: 9,
                alter: -1,
                kind: DegreeKind::Add,
                printed: true,
            }],
        }
    );
    let onset = Beats::from_integer(0);
    assert_eq!(onset + whole_note.directions[1].offset, Beats::new(1, 2));
}

#[test]
fn a_chord_name_follows_its_staff_and_offset() {
    let score = parse(include_str!("fixtures/harmony.musicxml"));
    let part = &score.parts[0];
    let voice = &part.staves[1].measures[1].voices[0];
    assert_eq!(voice.number, 2);

    // Nothing else stands on this event: the `<offset>` lands the chord name
    // exactly on the second quarter's onset, a quarter into the bar.
    let onset = Beats::new(1, 4);
    let second_quarter = chord(&voice.events[1]);
    assert_eq!(second_quarter.directions.len(), 1);
    let name = harmony(&second_quarter.directions[0]);
    assert_eq!(
        name.root,
        HarmonyNote {
            step: Step::G,
            alter: 0
        }
    );
    assert_eq!(
        onset + second_quarter.directions[0].offset,
        Beats::new(1, 4)
    );
}

#[test]
fn hidden_and_rootless_chord_names_are_skipped() {
    let score = parse(include_str!("fixtures/harmony.musicxml"));
    let part = &score.parts[0];

    // `print-object="no"` (root A) and the rootless one (`<function>`, no
    // `<root>`) are the two skipped; the staff-2 one, the one carrying a
    // `<frame>` (root F) and the unknown-kind one (root E) all survive.
    let names = harmonies_in_measure(part, 1);
    assert_eq!(names.len(), 3);
    assert!(names.iter().all(|name| name.root.step != Step::A));
    assert!(names.iter().any(|name| name.root
        == HarmonyNote {
            step: Step::G,
            alter: 0
        }));
    assert!(names.iter().any(|name| name.root
        == HarmonyNote {
            step: Step::F,
            alter: 0
        }));
    assert!(names.iter().any(|name| name.root
        == HarmonyNote {
            step: Step::E,
            alter: 0
        }));
}

#[test]
fn an_unknown_chord_kind_reads_as_other() {
    let score = parse(include_str!("fixtures/harmony.musicxml"));
    let part = &score.parts[0];
    let names = harmonies_in_measure(part, 1);
    let unknown = names
        .iter()
        .find(|name| {
            name.root
                == HarmonyNote {
                    step: Step::E,
                    alter: 0,
                }
        })
        .expect("the seventh-flat-five chord name");
    assert_eq!(unknown.kind, ChordKind::Other);
    assert_eq!(unknown.text, None);
}

#[test]
fn a_new_system_mark_in_one_part_only_sets_it_on_that_parts_measure() {
    let xml = "<score-partwise>\
        <part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure><measure number=\"2\">\
        <print new-system=\"yes\"/>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part>\
        <part id=\"P2\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure><measure number=\"2\">\
        <note><pitch><step>F</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part>\
        </score-partwise>";
    let score = parse(xml);

    assert_eq!(
        score.parts[0].staves[0].measures[1].system_break,
        Some(Break::System)
    );
    assert_eq!(score.parts[1].staves[0].measures[1].system_break, None);
}

#[test]
fn a_new_system_mark_reaches_every_staff_of_a_two_staff_part() {
    let xml = "<score-partwise><part id=\"P1\">\
        <measure number=\"1\">\
        <attributes><divisions>1</divisions><staves>2</staves></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        <backup><duration>1</duration></backup>\
        <note><staff>2</staff><pitch><step>C</step><octave>3</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure><measure number=\"2\">\
        <print new-system=\"yes\"/>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        <backup><duration>1</duration></backup>\
        <note><staff>2</staff><pitch><step>D</step><octave>3</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);

    assert_eq!(
        score.parts[0].staves[0].measures[1].system_break,
        Some(Break::System)
    );
    assert_eq!(
        score.parts[0].staves[1].measures[1].system_break,
        Some(Break::System)
    );
}

#[test]
fn a_new_page_mark_gives_a_page_break_rather_than_a_system_one() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure><measure number=\"2\">\
        <print new-page=\"yes\"/>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);

    assert_eq!(
        score.parts[0].staves[0].measures[1].system_break,
        Some(Break::Page)
    );
}

#[test]
fn no_print_or_an_explicit_no_leaves_the_break_unset() {
    let xml = "<score-partwise><part id=\"P1\"><measure number=\"1\">\
        <attributes><divisions>1</divisions></attributes>\
        <print new-system=\"yes\"/>\
        <note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure><measure number=\"2\">\
        <print new-system=\"no\"/>\
        <note><pitch><step>D</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure><measure number=\"3\">\
        <note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>\
        </measure></part></score-partwise>";
    let score = parse(xml);

    // The first measure never carries a break, however the source marks it.
    assert_eq!(score.parts[0].staves[0].measures[0].system_break, None);
    assert_eq!(score.parts[0].staves[0].measures[1].system_break, None);
    assert_eq!(score.parts[0].staves[0].measures[2].system_break, None);
}

#[test]
fn cue_notes_are_read_as_cue_sized() {
    let score = parse(include_str!("fixtures/cue_notes.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    assert_eq!(events.len(), 6);

    // Two beamed eighths, a rest, a two-note chord: `<cue/>` makes each cue
    // sized, and none of them sounds.
    for index in [0, 1, 3] {
        let cue = chord(&events[index]);
        assert!(cue.cue && !cue.cue_sounds, "event {index}");
    }
    assert_eq!(chord(&events[3]).notes.len(), 2);
    assert!(rest(&events[2]).cue);

    // `size="cue"` alone is a sounding note drawn small.
    let small = chord(&events[4]);
    assert!(small.cue && small.cue_sounds);

    // An explicit full size wins over `<cue/>`.
    let full = chord(&events[5]);
    assert!(!full.cue && !full.cue_sounds);
}

#[test]
fn rest_positions_are_read() {
    let score = parse(include_str!("fixtures/rest_positions.musicxml"));
    let treble = &score.parts[0].staves[0].measures;
    let bass = &score.parts[1].staves[0].measures;

    assert_eq!(
        rest(&treble[0].voices[0].events[0]).position,
        Some((Step::A, 5))
    );
    // A step without its octave is no position.
    assert_eq!(rest(&treble[0].voices[0].events[1]).position, None);
    assert_eq!(rest(&treble[0].voices[0].events[2]).position, None);
    let whole = rest(&treble[1].voices[0].events[0]);
    assert_eq!(whole.duration, Duration::Measure);
    assert_eq!(whole.position, Some((Step::D, 5)));
    assert_eq!(
        rest(&bass[0].voices[0].events[0]).position,
        Some((Step::D, 3))
    );
}

#[test]
fn fingerings_are_read_onto_their_notes() {
    let score = parse(include_str!("fixtures/fingering.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    assert_eq!(events.len(), 4);
    fn fingering(note: &Note) -> Option<(&str, Option<Placement>)> {
        note.fingering
            .as_ref()
            .map(|fingering| (fingering.text.as_str(), fingering.placement))
    }

    assert_eq!(
        fingering(&chord(&events[0]).notes[0]),
        Some(("3", Some(Placement::Above)))
    );

    // Each note of a chord keeps its own finger.
    let fingered_chord: Vec<_> = chord(&events[1]).notes.iter().map(fingering).collect();
    assert_eq!(
        fingered_chord,
        vec![Some(("1", None)), Some(("3", None)), Some(("5", None))]
    );

    // A substitution is a second number for the same note and is not kept.
    assert_eq!(fingering(&chord(&events[2]).notes[0]), Some(("2", None)));

    assert_eq!(fingering(&chord(&events[3]).notes[0]), None);
}

#[test]
fn bowing_marks_are_read() {
    let score = parse(include_str!("fixtures/bowing.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    let marks: Vec<_> = events
        .iter()
        .map(|event| chord(event).articulations.clone())
        .collect();
    assert_eq!(
        marks,
        vec![
            vec![Articulation::UpBow],
            vec![Articulation::Staccato, Articulation::DownBow],
            vec![],
        ]
    );

    // A fingering beside a bowing mark in one `<technical>` is still read.
    let fingering = chord(&events[1]).notes[0].fingering.as_ref();
    assert_eq!(fingering.map(|f| f.text.as_str()), Some("2"));
}

#[test]
fn breath_marks_and_caesuras_are_read() {
    let score = parse(include_str!("fixtures/breath_marks.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    let marks: Vec<_> = events
        .iter()
        .map(|event| chord(event).articulations.clone())
        .collect();
    assert_eq!(
        marks,
        vec![
            vec![
                Articulation::Staccato,
                Articulation::BreathMark(BreathShape::Comma)
            ],
            vec![Articulation::BreathMark(BreathShape::Tick)],
            vec![Articulation::Caesura(CaesuraShape::Normal)],
            vec![Articulation::Caesura(CaesuraShape::Curved)],
        ]
    );
}

#[test]
fn line_brackets_are_read_as_directions() {
    let score = parse(include_str!("fixtures/line_brackets.musicxml"));
    let measures = &score.parts[0].staves[0].measures;
    let directions = |measure: usize, event: usize| {
        chord(&measures[measure].voices[0].events[event])
            .directions
            .iter()
            .map(|direction| (direction.kind.clone(), direction.placement))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        directions(0, 0),
        vec![(
            DirectionKind::BracketStart {
                number: 1,
                end: LineEnd::Down,
                dashed: false,
            },
            Some(Placement::Above)
        )]
    );
    assert_eq!(
        directions(0, 2),
        vec![(
            DirectionKind::BracketStart {
                number: 2,
                end: LineEnd::Up,
                dashed: false,
            },
            Some(Placement::Below)
        )]
    );
    // `both` has no turned end to draw, so it reads as a plain one.
    assert_eq!(
        directions(1, 0),
        vec![(
            DirectionKind::BracketStop {
                number: 2,
                end: LineEnd::None
            },
            Some(Placement::Below)
        )]
    );
    assert_eq!(
        directions(1, 2),
        vec![(
            DirectionKind::BracketStop {
                number: 1,
                end: LineEnd::Down
            },
            Some(Placement::Above)
        )]
    );
}

#[test]
fn a_dotted_bracket_is_read_as_dashed() {
    let solid = "line-type=\"solid\"";
    let xml = include_str!("fixtures/line_brackets.musicxml");
    assert!(xml.contains(solid));
    let score = parse(&xml.replace(solid, "line-type=\"dotted\""));
    let start = chord(&score.parts[0].staves[0].measures[0].voices[0].events[0]);
    assert!(matches!(
        start.directions[0].kind,
        DirectionKind::BracketStart { dashed: true, .. }
    ));
}

#[test]
fn line_bracket_ends_keep_their_own_source_heights() {
    let score = parse(include_str!("fixtures/line_brackets_slanted.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    let heights = |event: usize| {
        chord(&events[event])
            .directions
            .iter()
            .map(|direction| direction.source_height)
            .collect::<Vec<_>>()
    };

    // Each end has its own `default-y`, which is what slants the line; an end
    // without one reads as none.
    assert_eq!(heights(0), vec![Some(20)]);
    assert_eq!(heights(1), vec![None]);
    assert_eq!(heights(2), vec![Some(35)]);
    assert_eq!(heights(3), vec![None]);
}

#[test]
fn segno_and_coda_are_read_as_directions() {
    let score = parse(include_str!("fixtures/segno_coda.musicxml"));
    let staff = &score.parts[0].staves[0];

    let segno = &chord(&staff.measures[0].voices[0].events[0]).directions;
    assert_eq!(segno.len(), 1);
    assert_eq!(segno[0].kind, DirectionKind::Segno);
    assert_eq!(segno[0].placement, Some(Placement::Above));

    // The words beside a coda stay words: "D.S." is not read as a jump.
    let coda = &chord(&staff.measures[1].voices[0].events[0]).directions;
    assert_eq!(coda.len(), 2);
    assert_eq!(coda[0].kind, DirectionKind::Coda);
    assert_eq!(coda[0].placement, None);
    assert_eq!(
        coda[1].kind,
        DirectionKind::Words {
            text: "D.S. al Coda".to_owned(),
            italic: false,
            bold: false,
            size: None,
        }
    );
}

#[test]
fn a_glissando_keeps_its_line_through_a_round_trip() {
    let source = include_str!("fixtures/glissando.musicxml");
    for (written, line) in [
        ("solid", GlissandoLine::Straight),
        ("wavy", GlissandoLine::Wavy),
        ("dashed", GlissandoLine::Dashed),
        ("dotted", GlissandoLine::Dotted),
    ] {
        let named = format!(r#"line-type="{written}""#);
        let xml = source.replace(r#"line-type="wavy""#, &named);
        assert!(xml.contains(&named));
        let score = parse(&xml);
        let kinds = |score: &Score| -> Vec<SpannerKind> {
            let spanners = &score.parts[0].spanners;
            spanners.iter().map(|spanner| spanner.kind).collect()
        };
        assert!(kinds(&score).contains(&SpannerKind::Glissando { line }));
        let back = parse(&otofu_musicxml::write_score(&score, &Default::default()));
        assert_eq!(kinds(&back), kinds(&score), "{written}");
    }
}

#[test]
fn glissandi_and_slides_pair_their_notes() {
    let score = parse(include_str!("fixtures/glissando.musicxml"));
    let part = &score.parts[0];
    let events = &part.staves[0].measures[0].voices[0].events;
    assert_eq!(events.len(), 6);
    let note_id = |index: usize| chord(&events[index]).notes[0].id;

    let mut glissandi: Vec<_> = part
        .spanners
        .iter()
        .filter(|spanner| matches!(spanner.kind, SpannerKind::Glissando { .. }))
        .collect();
    glissandi.sort_by_key(|spanner| spanner.from);
    let found: Vec<_> = glissandi
        .iter()
        .map(|spanner| (spanner.kind, spanner.from, spanner.to))
        .collect();
    // An explicit wavy line, a slide (straight by default), and a glissando
    // (wavy by default) that shares its first note and its number with a slur.
    assert_eq!(
        found,
        vec![
            (
                SpannerKind::Glissando {
                    line: GlissandoLine::Wavy
                },
                note_id(0),
                note_id(1)
            ),
            (
                SpannerKind::Glissando {
                    line: GlissandoLine::Straight
                },
                note_id(2),
                note_id(3)
            ),
            (
                SpannerKind::Glissando {
                    line: GlissandoLine::Wavy
                },
                note_id(4),
                note_id(5)
            ),
        ]
    );

    let slurs: Vec<_> = part
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Slur)
        .collect();
    assert_eq!(slurs.len(), 1);
    assert_eq!(
        (slurs[0].from, slurs[0].to),
        (chord(&events[4]).id, chord(&events[5]).id)
    );
}

#[test]
fn part_name_displays_are_read() {
    let score = parse(include_str!("fixtures/part_name_display.musicxml"));
    let parts = &score.parts;

    assert_eq!(
        parts[0].name_display.as_deref(),
        Some("Clarinet in B\u{266d}")
    );
    assert_eq!(parts[0].name.as_deref(), Some("Clarinet in Bb"));
    assert_eq!(parts[0].abbreviation_display, None);

    assert_eq!(parts[1].name_display.as_deref(), Some("1\n2"));
    assert_eq!(parts[1].abbreviation_display.as_deref(), Some("1\n2"));
    assert_eq!(parts[1].name.as_deref(), Some("1 2"));

    // A name restated in `<print>` is not read.
    assert_eq!(parts[2].name_display, None);
    assert_eq!(parts[2].abbreviation_display, None);
}

#[test]
fn metronome_marks_are_read() {
    let score = parse(include_str!("fixtures/metronome.musicxml"));
    let measures = &score.parts[0].staves[0].measures;
    let directions = |measure: usize| {
        chord(&measures[measure].voices[0].events[0])
            .directions
            .iter()
            .map(|direction| direction.kind.clone())
            .collect::<Vec<_>>()
    };
    let mark = |beat, dots, per_minute: &str, parentheses| DirectionKind::Metronome {
        beat,
        dots,
        per_minute: per_minute.to_owned(),
        parentheses,
    };

    assert_eq!(directions(0), vec![mark(NoteValue::Quarter, 0, "85", true)]);
    assert_eq!(
        directions(1),
        vec![mark(NoteValue::Quarter, 1, "126", false)]
    );
    // Float noise from the exporter is rounded away.
    assert_eq!(directions(2), vec![mark(NoteValue::Half, 0, "115", false)]);
    // A metric modulation has no rate to show.
    assert_eq!(directions(3), vec![]);
}

#[test]
fn rehearsal_marks_are_read() {
    let score = parse(include_str!("fixtures/rehearsal.musicxml"));
    let measures = &score.parts[0].staves[0].measures;
    let directions = |measure: usize| {
        chord(&measures[measure].voices[0].events[0])
            .directions
            .iter()
            .map(|direction| direction.kind.clone())
            .collect::<Vec<_>>()
    };
    let mark = |text: &str, enclosure| DirectionKind::Rehearsal {
        text: text.to_owned(),
        enclosure,
    };

    assert_eq!(directions(0), vec![mark("A", Enclosure::Rectangle)]);
    assert_eq!(directions(1), vec![mark("B", Enclosure::None)]);
    assert_eq!(directions(2), vec![mark("C", Enclosure::Circle)]);
    assert_eq!(directions(3), vec![]);
}

#[test]
fn a_rehearsal_enclosure_the_engraver_does_not_draw_reads_as_the_nearest_shape() {
    let xml = |enclosure: &str| {
        format!(
            r#"<score-partwise><part-list><score-part id="P1"><part-name>V</part-name></score-part></part-list>
<part id="P1"><measure number="1"><attributes><divisions>1</divisions></attributes>
<direction><direction-type><rehearsal enclosure="{enclosure}">A</rehearsal></direction-type></direction>
<note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration><type>whole</type></note>
</measure></part></score-partwise>"#
        )
    };
    for (written, expected) in [
        ("square", Enclosure::Rectangle),
        ("rectangle", Enclosure::Rectangle),
        ("circle", Enclosure::Circle),
        ("oval", Enclosure::Circle),
        ("diamond", Enclosure::Rectangle),
        ("none", Enclosure::None),
    ] {
        let score = parse(&xml(written));
        let direction =
            &chord(&score.parts[0].staves[0].measures[0].voices[0].events[0]).directions[0];
        assert_eq!(
            direction.kind,
            DirectionKind::Rehearsal {
                text: "A".to_owned(),
                enclosure: expected
            },
            "{written}"
        );
    }
}

#[test]
fn parenthesised_accidentals_are_read() {
    let score = parse(include_str!("fixtures/accidental_parentheses.musicxml"));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    let parentheses = |event: usize| {
        chord(&events[event])
            .notes
            .iter()
            .map(|note| note.accidental_parentheses)
            .collect::<Vec<_>>()
    };

    assert_eq!(parentheses(0), vec![true]);
    assert_eq!(parentheses(1), vec![false, true]);
    assert_eq!(parentheses(2), vec![false]);
    // `cautionary` alone does not enclose the accidental.
    assert_eq!(parentheses(3), vec![false]);
}

#[test]
fn keeps_short_captured_notes_without_overfilling_the_bar() {
    // Thirty-seconds a little early and late, too close for a grid of
    // sixteenths, before a note that fills the rest of 1/4.
    let notes = untyped('C', 431) + &untyped('D', 409) + &untyped('E', 2520);
    let score = untyped_bar(3360, 1, &notes);
    let total: Beats = voice_one(&score)
        .iter()
        .map(|event| event.whole_notes(&waltz()))
        .sum();
    assert_eq!(total, Beats::new(1, 4));
    assert_eq!(
        durations(&score)[..2],
        [Duration::new(NoteValue::ThirtySecond); 2]
    );
}

#[test]
fn keeps_fine_values_of_an_untyped_file_that_was_notated() {
    // A 64th, five 128ths as one length, then the rest of 1/4.
    let notes = untyped('C', 2) + &untyped('D', 5) + &untyped('E', 25);
    let score = untyped_bar(32, 1, &notes);
    let ends: Vec<Beats> = voice_one(&score)
        .iter()
        .scan(Beats::from_integer(0), |at, event| {
            *at += event.whole_notes(&waltz());
            Some(*at)
        })
        .collect();
    assert!(ends.contains(&Beats::new(7, 128)), "{ends:?}");
    assert_eq!(ends.last(), Some(&Beats::new(1, 4)));
}

#[test]
fn keeps_the_length_of_an_untyped_rest_in_free_time() {
    let score = parse(
        "<score-partwise><part id=\"P1\"><measure number=\"1\">\
         <attributes><divisions>2</divisions><time><senza-misura/></time></attributes>\
         <note><rest/><duration>5</duration></note>\
         </measure></part></score-partwise>",
    );
    assert_eq!(
        durations(&score),
        [
            Duration::new(NoteValue::Half),
            Duration::new(NoteValue::Eighth)
        ]
    );
}

/// The ties of the first part, as the ids of the notes each joins.
fn ties(score: &Score) -> Vec<(Id, Id)> {
    let mut ties: Vec<(Id, Id)> = score.parts[0]
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Tie)
        .map(|spanner| (spanner.from, spanner.to))
        .collect();
    ties.sort();
    ties
}

#[test]
fn a_tie_from_a_lower_staff_reaches_a_later_note_of_the_upper_one() {
    let note = |voice: u8, staff: u8, duration: u8, value: &str, tie: &str| {
        format!(
            "<note><pitch><step>E</step><octave>4</octave></pitch>\
             <duration>{duration}</duration><voice>{voice}</voice><type>{value}</type>\
             <staff>{staff}</staff><notations><tied type=\"{tie}\"/></notations></note>"
        )
    };
    let xml = format!(
        "<score-partwise><part id=\"P1\"><measure number=\"1\">\
         <attributes><divisions>4</divisions><staves>2</staves></attributes>{}\
         <backup><duration>1</duration></backup><forward><duration>1</duration></forward>{}\
         </measure></part></score-partwise>",
        note(2, 2, 1, "16th", "start"),
        note(1, 1, 4, "quarter", "stop"),
    );
    let score = parse(&xml);
    let part = &score.parts[0];
    let id = |staff: usize| {
        part.staves[staff].measures[0].voices[0]
            .events
            .iter()
            .find_map(|event| match event {
                Event::Chord(chord) => Some(chord.notes[0].id),
                Event::Rest(_) => None,
            })
            .expect("a note on the staff")
    };
    assert_eq!(ties(&score), [(id(1), id(0))]);
}

#[test]
fn a_grace_tied_to_its_own_note_is_not_paired_with_the_next_bar_s() {
    let bar = |number: u8| {
        format!(
            "<measure number=\"{number}\"><attributes><divisions>1</divisions></attributes>\
             <note><grace/><pitch><step>F</step><octave>4</octave></pitch><type>eighth</type>\
             <notations><tied type=\"start\"/></notations></note>\
             <note><pitch><step>F</step><octave>4</octave></pitch><duration>1</duration>\
             <type>quarter</type><notations><tied type=\"stop\"/></notations></note></measure>"
        )
    };
    let score = parse(&format!(
        "<score-partwise><part id=\"P1\">{}{}</part></score-partwise>",
        bar(1),
        bar(2),
    ));
    let own: Vec<(Id, Id)> = score.parts[0].staves[0]
        .measures
        .iter()
        .map(|measure| {
            let note = chord(&measure.voices[0].events[0]);
            (note.graces[0].notes[0].id, note.notes[0].id)
        })
        .collect();
    assert_eq!(ties(&score), own);
}

/// Two bars of G major for one part: F sharp, F natural and two C sharps, then
/// a C sharp tied over the barline and struck again. `sign` is written on the
/// F sharp.
fn unsigned_part(id: &str, sign: &str) -> String {
    let note = |step: char, alter: i8, sign: &str, tie: &str| {
        format!(
            "<note><pitch><step>{step}</step><alter>{alter}</alter><octave>4</octave></pitch>\
             <duration>1</duration><type>quarter</type>{sign}<notations>{tie}</notations></note>"
        )
    };
    let tied = |kind: &str| format!("<tied type=\"{kind}\"/>");
    format!(
        "<part id=\"{id}\"><measure number=\"1\">\
         <attributes><divisions>1</divisions><key><fifths>1</fifths></key></attributes>\
         {}{}{}{}</measure><measure number=\"2\">{}{}</measure></part>",
        note('F', 1, sign, ""),
        note('F', 0, "", ""),
        note('C', 1, "", ""),
        note('C', 1, "", &tied("start")),
        note('C', 1, "", &tied("stop")),
        note('C', 1, "", ""),
    )
}

fn signs(part: &Part) -> Vec<Option<Accidental>> {
    part.staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices[0].events)
        .map(|event| chord(event).notes[0].accidental)
        .collect()
}

#[test]
fn writes_the_signs_of_a_file_that_states_none() {
    let score = parse(&format!(
        "<score-partwise>{}</score-partwise>",
        unsigned_part("P1", "")
    ));
    assert_eq!(
        signs(&score.parts[0]),
        [
            None,
            Some(Accidental::Natural),
            Some(Accidental::Sharp),
            None,
            // Tied to: the sign before the barline covers it.
            None,
            Some(Accidental::Sharp),
        ]
    );
}

#[test]
fn leaves_a_file_that_states_a_sign_as_it_is() {
    let score = parse(&format!(
        "<score-partwise>{}{}</score-partwise>",
        unsigned_part("P1", ""),
        unsigned_part("P2", "<accidental>sharp</accidental>"),
    ));
    assert_eq!(signs(&score.parts[0]), [None; 6]);
    let mut stated = [None; 6];
    stated[0] = Some(Accidental::Sharp);
    assert_eq!(signs(&score.parts[1]), stated);
}

#[test]
fn takes_the_signs_of_an_export_of_its_own_as_they_are() {
    // An export states what the score prints, a missing sign included.
    let score = parse(&format!(
        "<score-partwise><identification><encoding><software>Otofu</software></encoding>\
         </identification>{}</score-partwise>",
        unsigned_part("P1", "")
    ));
    assert_eq!(signs(&score.parts[0]), [None; 6]);
}

/// A quarter of voice 1, or of the voice `extra` names, with the `<tied>`
/// marks given.
fn tied_quarter(pitch: &str, ties: &[&str], extra: &str) -> String {
    let mut letters = pitch.chars();
    let step = letters.next().unwrap();
    let alter = match letters.next() {
        Some('#') => "<alter>1</alter>",
        Some('b') => "<alter>-1</alter>",
        _ => "",
    };
    let ties: String = ties
        .iter()
        .map(|kind| format!("<tied type=\"{kind}\"/>"))
        .collect();
    let voice = if extra.contains("<voice>") {
        ""
    } else {
        "<voice>1</voice>"
    };
    format!(
        "<note>{extra}<pitch><step>{step}</step>{alter}<octave>4</octave></pitch>\
         <duration>1</duration>{voice}<type>quarter</type><notations>{ties}</notations></note>"
    )
}

/// The pitches each tie of bars in quarters joins, in the order they sound.
fn tied_pitches(bars: &[String]) -> Vec<String> {
    let body: String = bars
        .iter()
        .enumerate()
        .map(|(index, notes)| {
            format!(
                "<measure number=\"{}\"><attributes><divisions>1</divisions></attributes>\
                 {notes}</measure>",
                index + 1
            )
        })
        .collect();
    let score = parse(&format!(
        "<score-partwise><part id=\"P1\">{body}</part></score-partwise>"
    ));
    let mut names = HashMap::new();
    let measures = &score.parts[0].staves[0].measures;
    for event in measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
    {
        let Event::Chord(chord) = event else { continue };
        for note in &chord.notes {
            let pitch = pitched(note);
            let sign = match pitch.alter_quarters {
                2 => "#",
                -2 => "b",
                _ => "",
            };
            names.insert(note.id, format!("{:?}{sign}", pitch.step));
        }
    }
    ties(&score)
        .iter()
        .map(|(from, to)| format!("{}-{}", names[from], names[to]))
        .collect()
}

#[test]
fn joins_a_tie_to_another_pitch_on_the_next_note() {
    let note = |pitch: &str, ties: &[&str]| tied_quarter(pitch, ties, "");
    let chord = |pitch: &str, ties: &[&str]| tied_quarter(pitch, ties, "<chord/>");
    let one = |bar: String| tied_pitches(&[bar]);

    assert_eq!(
        one(note("F#", &["start"]) + &note("G", &["stop"])),
        ["F#-G"]
    );
    // Two spellings of one sound, in chords where no order of pitches tells.
    assert_eq!(
        one(note("F#", &["start"])
            + &chord("A#", &["start"])
            + &note("Gb", &["stop"])
            + &chord("Bb", &["stop"])),
        ["F#-Gb", "A#-Bb"]
    );
    // A head that found its own leaves the others one to one.
    assert_eq!(
        one(note("C", &["start"])
            + &chord("E", &["start"])
            + &note("D", &["stop"])
            + &chord("E", &["stop"])),
        ["C-D", "E-E"]
    );
    // Over a barline, and along a chain.
    assert_eq!(
        tied_pitches(&[note("C", &["start"]), note("D", &["stop"])]),
        ["C-D"]
    );
    assert_eq!(
        one(note("C", &["start"]) + &note("D", &["stop", "start"]) + &note("D", &["stop"])),
        ["C-D", "D-D"]
    );
}

#[test]
fn drops_a_stray_tie_that_nothing_follows_at_once() {
    let note = |pitch: &str, ties: &[&str]| tied_quarter(pitch, ties, "");
    let none = |bars: &[String]| assert_eq!(tied_pitches(bars), Vec::<String>::new(), "{bars:?}");
    let rest = "<note><rest/><duration>1</duration><voice>1</voice></note>";
    none(&[note("C", &["start"]) + rest + &note("D", &["stop"])]);
    none(&[note("C", &["start"]) + &note("E", &[]) + &note("D", &["stop"])]);
    // Left to ring, and said as an open start that nothing answers.
    none(&[note("C", &["let-ring"]) + &note("D", &["stop"])]);
    none(&[note("C", &["start"]) + &note("D", &[])]);
    // In another voice.
    none(&[note("C", &["start"]) + &tied_quarter("D", &["stop"], "<voice>2</voice>")]);
    // Two stops and one start leave open which is meant.
    none(&[note("C", &["start"])
        + &note("D", &["stop"])
        + &tied_quarter("F", &["stop"], "<chord/>")]);
    // A grace note sounds between them.
    none(&[note("C", &["start"])
        + "<note><grace/><pitch><step>B</step><octave>4</octave></pitch><voice>1</voice>\
           <type>eighth</type></note>"
        + &note("D", &["stop"])]);
    // The bar after a repeat or under another ending need not follow in time.
    let barline = |location: &str, content: &str| {
        format!("<barline location=\"{location}\">{content}</barline>")
    };
    let first = barline("right", "<ending number=\"1\" type=\"stop\"/>");
    let second = barline("left", "<ending number=\"2\" type=\"start\"/>");
    let back = barline("right", "<repeat direction=\"backward\"/>");
    let again = barline("left", "<repeat direction=\"forward\"/>");
    for (before, after) in [
        (first, second),
        (back, String::new()),
        (String::new(), again),
    ] {
        none(&[
            note("C", &["start"]) + &before,
            after + &note("D", &["stop"]),
        ]);
    }
}

#[test]
fn writes_the_sign_of_a_note_tied_to_under_another_name() {
    let score = parse(&format!(
        "<score-partwise><part id=\"P1\"><measure number=\"1\">\
         <attributes><divisions>1</divisions></attributes>{}{}</measure></part></score-partwise>",
        tied_quarter("F#", &["start"], ""),
        tied_quarter("Gb", &["stop"], ""),
    ));
    assert_eq!(ties(&score).len(), 1);
    assert_eq!(
        signs(&score.parts[0]),
        [Some(Accidental::Sharp), Some(Accidental::Flat)]
    );
}

#[test]
fn an_instrument_sound_is_read() {
    let sound = |name: &str| {
        format!("<score-instrument><instrument-sound>{name}</instrument-sound></score-instrument>")
    };
    let unsounded =
        "<score-instrument><instrument-name>Flute</instrument-name></score-instrument>".to_owned();
    let flute = sound("wind.flutes.flute");
    let cases = [
        (flute.clone(), Some(Instrument::Flute)),
        (flute.repeat(2), Some(Instrument::Flute)),
        (sound("drum.group.set").repeat(2), Some(Instrument::DrumSet)),
        // Several sounds, or one beside none, are no single instrument.
        (flute.clone() + &sound("wind.reed.oboe"), None),
        (flute.clone() + &unsounded, None),
        (unsounded.clone() + &flute, None),
        // Only the exact name counts, and never the instrument's name.
        (sound("wind.reed.clarinet"), None),
        (unsounded, None),
        (
            "<score-instrument><instrument-sound/></score-instrument>".to_owned(),
            None,
        ),
        (String::new(), None),
    ];
    for (declared, expected) in cases {
        let score = parse(&format!(
            "<score-partwise><part-list><score-part id=\"P1\"><part-name>Solo</part-name>\
             {declared}</score-part></part-list></score-partwise>"
        ));
        assert_eq!(score.parts[0].instrument, expected, "{declared}");
    }
}

/// A one-part score whose measures hold `bars`, each after the last one's
/// number.
fn one_part(name: &str, bars: &[String]) -> Score {
    let measures: String = bars
        .iter()
        .enumerate()
        .map(|(at, bar)| format!("<measure number=\"{}\">{bar}</measure>", at + 1))
        .collect();
    parse(&format!(
        "<score-partwise><part-list><score-part id=\"P1\"><part-name>{name}</part-name>\
         </score-part></part-list><part id=\"P1\">{measures}</part></score-partwise>"
    ))
}

const WHOLE_C: &str =
    "<note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration></note>";

fn transposed_by(diatonic: i8, chromatic: i8, staff: &str) -> String {
    format!(
        "<attributes><divisions>1</divisions><transpose{staff}><diatonic>{diatonic}</diatonic>\
         <chromatic>{chromatic}</chromatic></transpose></attributes>"
    )
}

fn changes_to(sound: &str) -> String {
    format!(
        "<sound><instrument-change id=\"P1-I1\"><instrument-sound>{sound}</instrument-sound>\
         </instrument-change></sound>"
    )
}

/// The changes of instrument a staff states, by measure index.
fn switches(part: &Part, staff: usize) -> Vec<(usize, InstrumentSwitch)> {
    part.staves[staff]
        .measures
        .iter()
        .enumerate()
        .filter_map(|(at, measure)| Some((at, measure.attributes.switch.clone()?)))
        .collect()
}

fn switch(instrument: Option<Instrument>, transpose: Option<(i8, i8)>) -> InstrumentSwitch {
    InstrumentSwitch {
        instrument,
        transpose: transpose.map(|(diatonic, chromatic)| Transpose {
            diatonic,
            chromatic,
            octave_change: 0,
        }),
        short: None,
    }
}

#[test]
fn switch_is_read_from_a_second_transpose() {
    let note = WHOLE_C.to_owned();
    let score = one_part(
        "Clarinet",
        &[
            format!(
                "<attributes><divisions>1</divisions><staves>2</staves></attributes>{}{note}",
                transposed_by(-1, -2, "")
            ),
            // Said again, so nothing changes.
            transposed_by(-1, -2, "") + &note,
            transposed_by(-2, -3, "") + &note,
            // For the second staff alone, which the model cannot hold.
            transposed_by(-4, -7, " number=\"2\"") + &note,
            transposed_by(-1, -2, " number=\"1\"") + &note,
        ],
    );
    let part = &score.parts[0];
    let b_flat = switch(None, Some((-1, -2)));
    assert_eq!(part.transpose, b_flat.transpose);
    let expected = vec![(2, switch(None, Some((-2, -3)))), (4, b_flat)];
    assert_eq!(switches(part, 0), expected);
    assert_eq!(switches(part, 1), expected);
    // Only the sound changes.
    for measure in &part.staves[0].measures {
        let note = &chord(&measure.voices[0].events[0]).notes[0];
        assert_eq!(pitched(note), Pitch::new(Step::C, 0, 4));
    }

    // A first transposition further on is not the whole part's: it plays at
    // concert pitch up to there.
    let late = one_part(
        "Clarinet",
        &[
            format!("<attributes><divisions>1</divisions></attributes>{WHOLE_C}"),
            transposed_by(-1, -2, "") + WHOLE_C,
        ],
    );
    assert_eq!(late.parts[0].transpose, None);
    assert_eq!(
        switches(&late.parts[0], 0),
        vec![(1, switch(None, Some((-1, -2))))]
    );
}

#[test]
fn switch_is_read_from_an_instrument_change() {
    let score = parse(include_str!("fixtures/instrument_switch.musicxml"));
    let (flute, clarinet) = (&score.parts[0], &score.parts[1]);
    let piccolo = InstrumentSwitch {
        instrument: Some(Instrument::Piccolo),
        transpose: Some(Transpose {
            chromatic: 0,
            diatonic: 0,
            octave_change: 1,
        }),
        short: Some("Picc.".to_owned()),
    };
    assert_eq!(
        switches(flute, 0),
        vec![(1, piccolo), (3, switch(Some(Instrument::Flute), None))]
    );
    let in_a = InstrumentSwitch {
        short: Some("A Cl.".to_owned()),
        ..switch(Some(Instrument::ClarinetA), Some((-2, -3)))
    };
    let back = switch(Some(Instrument::ClarinetBFlat), Some((-1, -2)));
    assert_eq!(switches(clarinet, 0), vec![(2, in_a), (4, back)]);

    // A short name alone is no change, and a way back that writes the part's
    // own name out keeps following it.
    let restated = include_str!("fixtures/instrument_switch.musicxml");
    let named_at = |xml: &str, measure: &str, name: &str| {
        let display = format!(
            "{measure}<print><part-abbreviation-display><display-text>{name}</display-text>\
             </part-abbreviation-display></print>"
        );
        xml.replace(measure, &display)
    };
    let restated = named_at(restated, "<measure number=\"2\">", "Elsewhere");
    let restated = named_at(&restated, "<measure number=\"5\">", "Cl.");
    let restated = parse(&restated);
    assert_eq!(switches(&restated.parts[1], 0), switches(clarinet, 0));

    let sounding = |part: &Part, at: usize| {
        let note = &chord(&part.staves[0].measures[at].voices[0].events[0]).notes[0];
        Transpose::sounding_quarters(part.transpose_at(at), pitched(note)).div_euclid(2)
    };
    // G4, E5, C5 written, then G4 (B flat), G4 (A), A4 (B flat).
    assert_eq!([0, 1, 3].map(|at| sounding(flute, at)), [67, 88, 72]);
    assert_eq!([1, 2, 4].map(|at| sounding(clarinet, at)), [65, 64, 67]);

    // Inside a direction, with no transposition, in a part that states no
    // sound of its own: the way back has to name what the part's name told.
    let changed = |sound: &str| format!("<direction>{}</direction>{WHOLE_C}", changes_to(sound));
    let named = one_part(
        "Flute",
        &[
            format!("<attributes><divisions>1</divisions></attributes>{WHOLE_C}"),
            changed("wind.flutes.flute.piccolo"),
            changed("wind.flutes.flute"),
            changed("wind.flutes.flute"),
        ],
    );
    let part = &named.parts[0];
    assert_eq!(part.instrument, Some(Instrument::Flute));
    assert_eq!(
        switches(part, 0),
        vec![
            (1, switch(Some(Instrument::Piccolo), None)),
            (2, switch(Some(Instrument::Flute), None)),
        ]
    );

    // In the first measure it is the part's own.
    let own = one_part(
        "Solo",
        &[format!(
            "<attributes><divisions>1</divisions></attributes>{}{WHOLE_C}",
            changes_to("wind.reed.oboe")
        )],
    );
    assert_eq!(own.parts[0].instrument, Some(Instrument::Oboe));
    assert!(!own.parts[0].switches());
}

#[test]
fn switch_inside_a_bar_holds_from_the_next() {
    let divisions = "<attributes><divisions>1</divisions></attributes>";
    let score = one_part(
        "Clarinet",
        &[
            transposed_by(-1, -2, "") + WHOLE_C,
            format!("{WHOLE_C}{}", transposed_by(-2, -3, "")),
            divisions.to_owned() + WHOLE_C,
            // The offset puts the sound past the barline it is written at.
            format!(
                "<sound><instrument-change id=\"P1-I1\"><instrument-sound>wind.reed.oboe\
                 </instrument-sound></instrument-change><offset>1</offset></sound>{WHOLE_C}"
            ),
            divisions.to_owned() + WHOLE_C,
            // A direction's offset moves the sound only where it says so.
            format!(
                "<direction><offset sound=\"yes\">1</offset>{}</direction>{WHOLE_C}",
                changes_to("wind.reed.bassoon")
            ),
            format!(
                "<direction><offset>1</offset>{}</direction>{WHOLE_C}",
                changes_to("wind.flutes.flute")
            ),
            // No bar follows for this one to hold from.
            format!("{WHOLE_C}{}", transposed_by(0, 0, "")),
        ],
    );
    assert_eq!(
        switches(&score.parts[0], 0),
        vec![
            (2, switch(None, Some((-2, -3)))),
            (4, switch(Some(Instrument::Oboe), Some((-2, -3)))),
            (6, switch(Some(Instrument::Flute), Some((-2, -3)))),
        ]
    );
}

#[test]
fn switch_is_not_made_of_instruments_that_play_together() {
    let declared: String = [("I1", "wind.flutes.flute"), ("I2", "wind.reed.oboe")]
        .iter()
        .map(|(id, sound)| {
            format!(
                "<score-instrument id=\"P1-{id}\"><instrument-name>x</instrument-name>\
                 <instrument-sound>{sound}</instrument-sound></score-instrument>"
            )
        })
        .collect();
    let played_by = |id: &str| {
        format!(
            "<note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration>\
             <instrument id=\"P1-{id}\"/></note>"
        )
    };
    let score = parse(&format!(
        "<score-partwise><part-list><score-part id=\"P1\"><part-name>Winds</part-name>\
         {declared}</score-part></part-list><part id=\"P1\">\
         <measure number=\"1\"><attributes><divisions>1</divisions></attributes>{}</measure>\
         <measure number=\"2\">{}</measure></part></score-partwise>",
        played_by("I1"),
        played_by("I2")
    ));
    assert_eq!(score.parts[0].instrument, None);
    assert!(!score.parts[0].switches());

    // A change for one of several declared instruments is not the part's, in
    // the first measure or later.
    let one_of_them = changes_to("wind.reed.bassoon");
    for (first, second) in [("", one_of_them.as_str()), (one_of_them.as_str(), "")] {
        let score = parse(&format!(
            "<score-partwise><part-list><score-part id=\"P1\"><part-name>Winds</part-name>\
             {declared}</score-part></part-list><part id=\"P1\">\
             <measure number=\"1\"><attributes><divisions>1</divisions></attributes>{first}{WHOLE_C}\
             </measure><measure number=\"2\">{second}{WHOLE_C}</measure></part></score-partwise>"
        ));
        assert_eq!(score.parts[0].instrument, None);
        assert!(!score.parts[0].switches());
    }

    // Nor of one `<sound>` that changes two instruments to different sounds.
    let both = changes_to("wind.reed.oboe").replace("</sound>", "")
        + &changes_to("wind.reed.bassoon").replace("<sound>", "");
    let score = one_part(
        "Winds",
        &[
            format!("<attributes><divisions>1</divisions></attributes>{WHOLE_C}"),
            both + WHOLE_C,
        ],
    );
    assert!(!score.parts[0].switches());
}

const QUARTER_C: &str =
    "<note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration></note>";

/// Back to the start of a 4/4 bar, for what a second voice states.
const BACK: &str = "<backup><duration>4</duration></backup>";

#[test]
fn switch_in_a_bass_part_starts_from_the_string_bass() {
    let bars = |first: &str| {
        one_part(
            "Bass",
            &[
                format!("<attributes><divisions>1</divisions></attributes>{first}"),
                changes_to("brass.tuba") + WHOLE_C,
            ],
        )
    };
    // With nothing to sing, the name means the instrument.
    let played = bars(WHOLE_C);
    assert_eq!(played.parts[0].instrument, Some(Instrument::DoubleBass));
    let words = "<lyric><text>la</text></lyric></note>";
    let sung = bars(&WHOLE_C.replace("</note>", words));
    assert_eq!(sung.parts[0].instrument, Some(Instrument::Bass));
}

#[test]
fn switch_stated_later_in_a_bar_wins() {
    let quarters = |count: usize| QUARTER_C.repeat(count);
    let oboe_late = "<sound><instrument-change id=\"P1-I1\"><instrument-sound>wind.reed.oboe\
                     </instrument-sound></instrument-change><offset>3</offset></sound>";
    let bassoon_early = oboe_late
        .replace("oboe", "bassoon")
        .replace("<offset>3", "<offset>1");
    let score = one_part(
        "Clarinet",
        &[
            transposed_by(-1, -2, "") + WHOLE_C,
            // At the fourth beat, then at the second in another voice.
            quarters(3)
                + &transposed_by(-5, -9, "")
                + &quarters(1)
                + BACK
                + &quarters(1)
                + &transposed_by(-2, -3, "")
                + &quarters(3),
            format!("{oboe_late}{bassoon_early}{WHOLE_C}"),
            WHOLE_C.to_owned(),
        ],
    );
    assert_eq!(
        switches(&score.parts[0], 0),
        vec![
            (2, switch(None, Some((-5, -9)))),
            (3, switch(Some(Instrument::Oboe), Some((-5, -9)))),
        ]
    );
}

#[test]
fn switch_is_chosen_alike_in_the_first_bar() {
    let second = " number=\"2\"";
    let both = transposed_by(-5, -9, second) + &transposed_by(-1, -2, " number=\"1\"");
    let b_flat = switch(None, Some((-1, -2))).transpose;
    let score = one_part("Clarinet", &[both.clone() + WHOLE_C, both + WHOLE_C]);
    assert_eq!(score.parts[0].transpose, b_flat);
    assert_eq!(switches(&score.parts[0], 0), Vec::new());

    // With none for the first staff, another's stands for the part.
    let other = transposed_by(-5, -9, second);
    let score = one_part("Clarinet", &[other.clone() + WHOLE_C, other + WHOLE_C]);
    assert_eq!(
        score.parts[0].transpose,
        switch(None, Some((-5, -9))).transpose
    );
    assert_eq!(switches(&score.parts[0], 0), Vec::new());

    // The part's own is what stands at the start, not what the file has first.
    let score = one_part(
        "Clarinet",
        &[
            "<attributes><divisions>1</divisions></attributes>".to_owned()
                + &QUARTER_C.repeat(2)
                + &transposed_by(-5, -9, "")
                + &QUARTER_C.repeat(2)
                + BACK
                + &transposed_by(-1, -2, "")
                + WHOLE_C,
            WHOLE_C.to_owned(),
        ],
    );
    assert_eq!(score.parts[0].transpose, b_flat);
    assert_eq!(
        switches(&score.parts[0], 0),
        vec![(1, switch(None, Some((-5, -9))))]
    );
}

#[test]
fn switch_is_not_made_of_a_drum_part_that_restates_its_transposition() {
    let bar = |number: u32| {
        format!(
            "<measure number=\"{number}\"><attributes><divisions>1</divisions>{}\
             <transpose><chromatic>0</chromatic></transpose></attributes>\
             <note><unpitched><display-step>C</display-step><display-octave>5</display-octave>\
             </unpitched><duration>4</duration><type>whole</type></note></measure>",
            if number == 1 {
                "<time><beats>4</beats><beat-type>4</beat-type></time>\
                 <clef><sign>percussion</sign></clef>"
            } else {
                ""
            }
        )
    };
    let xml = format!(
        "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\">\
         <part-name>Reed 1</part-name></score-part></part-list><part id=\"P1\">{}{}</part>\
         </score-partwise>",
        bar(1),
        bar(2)
    );
    let score = parse(&xml);
    assert!(!score.parts[0].switches());
}

/// One note on the treble staff, a quarter long. `alter` is left out where
/// empty, and `extra` follows the type: a sign, then notations.
fn altered_note(step: char, alter: &str, extra: &str) -> String {
    let alter = match alter {
        "" => String::new(),
        alter => format!("<alter>{alter}</alter>"),
    };
    format!(
        "<note><pitch><step>{step}</step>{alter}<octave>4</octave></pitch>\
         <duration>1</duration><type>quarter</type>{extra}</note>"
    )
}

fn sign(value: &str) -> String {
    format!("<accidental>{value}</accidental>")
}

/// A one-part score of the bars' contents, under `attributes` from the first.
fn bars(attributes: &str, bars: &[String]) -> String {
    let measures: String = bars
        .iter()
        .enumerate()
        .map(|(index, body)| {
            let attributes = match index {
                0 => {
                    format!("<attributes><divisions>1</divisions>{attributes}</attributes>")
                }
                _ => String::new(),
            };
            format!(
                "<measure number=\"{}\">{attributes}{body}</measure>",
                index + 1
            )
        })
        .collect();
    format!("<score-partwise><part id=\"P1\">{measures}</part></score-partwise>")
}

/// The alteration in quarter tones and the sign of every note of a part's first
/// staff, graces ahead of their chord.
fn quarter_notes(part: &Part) -> Vec<(i8, Option<Accidental>)> {
    part.staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            _ => None,
        })
        .flat_map(|chord| {
            chord
                .graces
                .iter()
                .flat_map(|grace| &grace.notes)
                .chain(&chord.notes)
        })
        .map(|note| (pitched(note).alter_quarters, note.accidental))
        .collect()
}

const QUARTER_SIGNS: [(&str, Accidental, &str, i8); 10] = [
    ("quarter-sharp", Accidental::QuarterSharp, "0.5", 1),
    (
        "three-quarters-sharp",
        Accidental::ThreeQuarterSharp,
        "1.5",
        3,
    ),
    ("quarter-flat", Accidental::QuarterFlat, "-0.5", -1),
    (
        "three-quarters-flat",
        Accidental::ThreeQuarterFlat,
        "-1.5",
        -3,
    ),
    ("natural-up", Accidental::NaturalUp, "0.5", 1),
    ("natural-down", Accidental::NaturalDown, "-0.5", -1),
    ("sharp-up", Accidental::SharpUp, "1.5", 3),
    ("sharp-down", Accidental::SharpDown, "0.5", 1),
    ("flat-up", Accidental::FlatUp, "-0.5", -1),
    ("flat-down", Accidental::FlatDown, "-1.5", -3),
];

#[test]
fn quarter_signs_are_read() {
    let body: String = QUARTER_SIGNS
        .iter()
        .map(|(value, _, alter, _)| altered_note('C', alter, &sign(value)))
        .collect();
    let score = parse(&bars("", &[body]));
    let expected: Vec<_> = QUARTER_SIGNS
        .iter()
        .map(|&(_, accidental, _, quarters)| (quarters, Some(accidental)))
        .collect();
    assert_eq!(quarter_notes(&score.parts[0]), expected);

    // On a grace and a cue, in parentheses and over an ornament as a sharp is.
    let score = parse(include_str!("fixtures/quarter_tones.musicxml"));
    let flute = &score.parts[0].staves[0].measures;
    let grace = &chord(&flute[2].voices[0].events[1]).graces[0].notes[0];
    assert_eq!(grace.accidental, Some(Accidental::QuarterSharp));
    let courtesy = &chord(&flute[3].voices[0].events[1]).notes[0];
    assert!(courtesy.accidental_parentheses);
    assert_eq!(courtesy.accidental, Some(Accidental::QuarterSharp));
    let cue = chord(&flute[3].voices[0].events[2]);
    assert!(cue.cue);
    assert_eq!(cue.notes[0].accidental, Some(Accidental::QuarterFlat));
    let trill = chord(&flute[3].voices[0].events[3]).ornament;
    assert_eq!(
        trill.and_then(|ornament| ornament.accidental_above),
        Some(Accidental::QuarterSharp)
    );
}

#[test]
fn quarter_signs_not_ours_are_read_by_the_pitch() {
    // One value of each kind MusicXML has and Otofu does not, and what is left
    // without a sign: past a double sharp or flat, and finer than a quarter.
    let cases = [
        ("natural-sharp", "1", 2, Some(Accidental::Sharp)),
        ("natural-flat", "-1", -2, Some(Accidental::Flat)),
        (
            "double-sharp-down",
            "1.5",
            3,
            Some(Accidental::ThreeQuarterSharp),
        ),
        (
            "flat-flat-up",
            "-1.5",
            -3,
            Some(Accidental::ThreeQuarterFlat),
        ),
        ("arrow-up", "0.5", 1, Some(Accidental::QuarterSharp)),
        (
            "slash-quarter-sharp",
            "0.33",
            1,
            Some(Accidental::QuarterSharp),
        ),
        ("sori", "0.25", 1, Some(Accidental::QuarterSharp)),
        ("koron", "-0.5", -1, Some(Accidental::QuarterFlat)),
        ("other", "-2", -4, Some(Accidental::DoubleFlat)),
        ("double-sharp-up", "2.5", 5, None),
        ("triple-flat", "-3", -6, None),
        ("sharp-1", "0.11", 0, None),
        ("arrow-down", "", 0, None),
    ];
    let body: String = cases
        .iter()
        .map(|(value, alter, ..)| altered_note('C', alter, &sign(value)))
        .collect();
    let score = parse(&bars("", &[body]));
    let expected: Vec<_> = cases
        .iter()
        .map(|&(_, _, quarters, accidental)| (quarters, accidental))
        .collect();
    assert_eq!(quarter_notes(&score.parts[0]), expected);

    // Only a printed sign is replaced, also where the key covers the note: the
    // third has none. A drum
    // and an ornament's mark get nothing for a value that is not ours.
    let body = altered_note(
        'D',
        "0",
        "<notations><ornaments><trill-mark/><accidental-mark>sori</accidental-mark>\
         </ornaments></notations>",
    ) + &altered_note('F', "1", &sign("natural-sharp"))
        + &altered_note('F', "1", "")
        + "<note><unpitched/><duration>1</duration><type>quarter</type>\
           <accidental>sori</accidental></note>";
    let score = parse(&bars("<key><fifths>1</fifths></key>", &[body]));
    let events = &score.parts[0].staves[0].measures[0].voices[0].events;
    assert_eq!(
        chord(&events[1]).notes[0].accidental,
        Some(Accidental::Sharp)
    );
    assert_eq!(chord(&events[2]).notes[0].accidental, None);
    assert_eq!(chord(&events[3]).notes[0].accidental, None);
    let trill = chord(&events[0]).ornament.expect("a trill");
    assert_eq!(
        (trill.accidental_above, trill.accidental_below),
        (None, None)
    );
}

#[test]
fn quarter_tones_without_any_sign_get_them() {
    let body = altered_note('C', "0.5", "")
        + &altered_note('C', "0.5", "")
        + &altered_note('C', "0", "")
        + &altered_note('D', "-1.5", "");
    let score = parse(&bars("", &[body]));
    assert_eq!(
        quarter_notes(&score.parts[0]),
        [
            (1, Some(Accidental::QuarterSharp)),
            (1, None),
            (0, Some(Accidental::Natural)),
            (-3, Some(Accidental::ThreeQuarterFlat)),
        ]
    );
}

#[test]
fn quarter_tone_key_is_read() {
    let score = parse(include_str!("fixtures/quarter_tone_key.musicxml"));
    let measure = &score.parts[0].staves[0].measures[0];
    assert_eq!(
        measure.attributes.key,
        Some(Key::Custom(vec![
            (Step::B, Accidental::QuarterFlat),
            (Step::F, Accidental::NaturalUp),
        ]))
    );
    let notes: Vec<_> = measure.voices[0]
        .events
        .iter()
        .map(|event| {
            let note = &chord(event).notes[0];
            (pitched(note).alter_quarters, note.accidental)
        })
        .collect();
    assert_eq!(
        notes,
        [
            (-1, None),
            (1, None),
            (0, Some(Accidental::Natural)),
            (1, None)
        ]
    );

    // With no symbol named, the decimal alteration names one. The file states
    // no sign, so the note the key covers gets none.
    let key = "<key><key-step>E</key-step><key-alter>-1.5</key-alter></key>";
    let score = parse(&bars(key, &[altered_note('E', "-1.5", "")]));
    assert_eq!(
        score.parts[0].staves[0].measures[0].attributes.key,
        Some(Key::Custom(vec![(Step::E, Accidental::ThreeQuarterFlat)]))
    );
    assert_eq!(quarter_notes(&score.parts[0]), [(-3, None)]);
}

#[test]
fn quarter_key_sign_over_whole_semitones_names_the_pitch() {
    // B states a whole flat under its quarter flat, and F no alteration at all
    // under its quarter sharp.
    let key = "<key><key-step>B</key-step><key-alter>-1</key-alter>\
        <key-accidental>quarter-flat</key-accidental><key-step>F</key-step>\
        <key-accidental>quarter-sharp</key-accidental></key>";
    let high = altered_note('B', "-1", "").replace("<octave>4", "<octave>5");
    let tie = |kind: &str| format!("<notations><tied type=\"{kind}\"/></notations>");
    let first = [
        altered_note('B', "-1", ""),
        high,
        altered_note('F', "", ""),
        // Another alteration than the key states is the note's own.
        altered_note('B', "0", ""),
        // After a sign on its line a note reads as that, not as the key.
        altered_note('B', "0", &sign("natural")),
        altered_note('B', "-1", ""),
    ]
    .concat();
    let second = altered_note('B', "-1", &tie("start"));
    let third = "<attributes><key><fifths>-1</fifths></key></attributes>".to_owned()
        + &altered_note('B', "-1", &tie("stop"))
        + &altered_note('B', "-1", "")
        + &altered_note('F', "", "");
    let xml = bars(key, &[first, second, third]);
    assert_eq!(
        quarter_notes(&parse(&xml).parts[0]),
        [
            (-1, None),
            (-1, None),
            (1, None),
            (0, None),
            (0, Some(Accidental::Natural)),
            (-2, None),
            (-1, None),
            // Tied to a note the key named; the new key names no other.
            (-1, None),
            (-2, None),
            (0, None),
        ]
    );

    // A file with no sign anywhere gets none for what the key now covers.
    let body = altered_note('B', "-1", "") + &altered_note('F', "", "");
    let score = parse(&bars(key, std::slice::from_ref(&body)));
    assert_eq!(quarter_notes(&score.parts[0]), [(-1, None), (1, None)]);

    // An export of Otofu's is read as written.
    let xml = bars(key, &[body]).replace(
        "<score-partwise>",
        "<score-partwise><identification><encoding><software>Otofu</software>\
         </encoding></identification>",
    );
    assert_eq!(
        quarter_notes(&parse(&xml).parts[0]),
        [(-2, None), (0, None)]
    );
}

#[test]
fn quarter_sign_does_not_reach_a_note_with_a_sign_of_another_system() {
    let tie = |kind: &str| format!("<notations><tied type=\"{kind}\"/></notations>");
    let other = sign("other");
    let body = [
        altered_note('C', "", &sign("quarter-sharp")),
        altered_note('C', "", &other),
        // Nor the note after it, which reads as that sign and not as ours.
        altered_note('C', "", ""),
        altered_note('D', "", &(sign("quarter-flat") + &tie("start"))),
        altered_note('D', "", &(sign("sori") + &tie("stop"))),
        // Nor does a key.
        altered_note('F', "", &other),
        altered_note('F', "", ""),
    ]
    .concat();
    let key = "<key><key-step>F</key-step><key-accidental>quarter-sharp</key-accidental></key>";
    let score = parse(&bars(key, &[body]));
    assert_eq!(
        quarter_notes(&score.parts[0]),
        [
            (1, Some(Accidental::QuarterSharp)),
            (0, None),
            (0, None),
            (-1, Some(Accidental::QuarterFlat)),
            (0, None),
            (0, None),
            (0, None),
        ]
    );
    let bracketed = |score: &Score| {
        score.parts[0].staves[0].measures[0].voices[0]
            .events
            .iter()
            .any(|event| chord(event).notes[0].accidental_parentheses)
    };
    assert!(
        !bracketed(&score),
        "a sign that is not there has no parentheses"
    );

    // Nor where the file claims to be an export of Otofu's, whose pitches are
    // taken as written.
    let xml = bars("", &[altered_note('C', "", &other)]).replace(
        "<score-partwise>",
        "<score-partwise><identification><encoding><software>Otofu</software>\
         </encoding></identification>",
    );
    assert!(!bracketed(&parse(&xml)));
}

#[test]
fn quarter_sign_without_an_alter_names_the_pitch() {
    for alter in ["", "0"] {
        let body: String = QUARTER_SIGNS
            .iter()
            .zip(['C', 'D', 'E', 'F', 'G', 'A', 'B', 'C', 'D', 'E'])
            .map(|(&(value, ..), step)| altered_note(step, alter, &sign(value)))
            .collect();
        let score = parse(&bars("", &[body]));
        let expected: Vec<_> = QUARTER_SIGNS
            .iter()
            .map(|&(_, accidental, _, quarters)| (quarters, Some(accidental)))
            .collect();
        assert_eq!(quarter_notes(&score.parts[0]), expected, "alter {alter:?}");
    }

    // The signs of whole semitones say nothing about the pitch, as before.
    let body = altered_note('C', "", &sign("sharp"))
        + &altered_note(
            'F',
            "0",
            "<accidental parentheses=\"yes\">sharp</accidental>",
        )
        + &altered_note('F', "", "");
    let score = parse(&bars("<key><fifths>1</fifths></key>", &[body]));
    assert_eq!(
        quarter_notes(&score.parts[0]),
        [
            (0, Some(Accidental::Sharp)),
            (0, Some(Accidental::Sharp)),
            (0, None),
        ]
    );
}

#[test]
fn quarter_sign_named_pitch_holds_through_its_ties_and_its_bar() {
    let tie = |kinds: &[&str]| {
        let ties: String = kinds
            .iter()
            .map(|kind| format!("<tied type=\"{kind}\"/>"))
            .collect();
        format!("<notations>{ties}</notations>")
    };
    let first = [
        altered_note('C', "", &(sign("quarter-sharp") + &tie(&["start"]))),
        altered_note('C', "", &tie(&["stop"])),
        // Unsigned, so read as the sign before it, in either voice.
        altered_note('C', "", ""),
        altered_note('D', "", &(sign("natural-down") + &tie(&["start"]))),
        "<backup><duration>1</duration></backup>".to_owned(),
        altered_note('D', "", "<voice>2</voice>"),
    ]
    .concat();
    let second = [
        // A chain over the barline.
        altered_note('D', "", &tie(&["stop", "start"])),
        altered_note('D', "", &tie(&["stop"])),
        // The sign covered the tied notes alone.
        altered_note('D', "", ""),
        altered_note('E', "", &sign("flat-up")),
        altered_note('E', "", &sign("natural")),
        altered_note('E', "", ""),
    ]
    .concat();
    let score = parse(&bars("", &[first, second]));
    let notes = |measure: usize, voice: usize| -> Vec<i8> {
        score.parts[0].staves[0].measures[measure].voices[voice]
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(pitched(&chord.notes[0]).alter_quarters),
                _ => None,
            })
            .collect()
    };
    assert_eq!(notes(0, 0), [1, 1, 1, -1]);
    assert_eq!(notes(0, 1), [-1]);
    assert_eq!(notes(1, 0), [-1, -1, 0, -1, 0, 0]);
    assert_eq!(score.parts[0].tied_to().len(), 3);

    // The same for the chord a tied grace leads to.
    let grace = "<note><grace/><pitch><step>G</step><octave>4</octave></pitch>\
        <type>eighth</type><accidental>sharp-up</accidental>\
        <notations><tied type=\"start\"/></notations></note>";
    let body = grace.to_owned() + &altered_note('G', "", &tie(&["stop"]));
    let score = parse(&bars("", &[body]));
    assert_eq!(
        quarter_notes(&score.parts[0]),
        [(3, Some(Accidental::SharpUp)), (3, None)]
    );
}

#[test]
fn quarter_sign_over_whole_semitones_names_the_pitch() {
    let tie = |kind: &str| format!("<notations><tied type=\"{kind}\"/></notations>");
    let first = [
        altered_note('C', "1", &(sign("sharp-up") + &tie("start"))),
        altered_note('C', "1", &tie("stop")),
        // What an unsigned note states otherwise is left to it.
        altered_note('C', "0", ""),
        altered_note('C', "1", ""),
    ]
    .concat();
    let second = altered_note('D', "1", &sign("sharp-down"))
        + &altered_note('E', "-1", &sign("flat-down"))
        + &altered_note('F', "2", &sign("quarter-sharp"));
    let score = parse(&bars("", &[first, second]));
    assert_eq!(
        quarter_notes(&score.parts[0]),
        [
            (3, Some(Accidental::SharpUp)),
            (3, None),
            (0, None),
            (3, None),
            (1, Some(Accidental::SharpDown)),
            (-3, Some(Accidental::FlatDown)),
            (1, Some(Accidental::QuarterSharp)),
        ]
    );
}

#[test]
fn quarter_sign_beside_another_quarter_tone_is_kept_as_written() {
    // Both state a quarter tone, so both are taken as they stand and nothing is
    // carried on from the note.
    let body = altered_note('C', "1.5", &sign("quarter-sharp")) + &altered_note('C', "", "");
    let score = parse(&bars("", &[body]));
    assert_eq!(
        quarter_notes(&score.parts[0]),
        [(3, Some(Accidental::QuarterSharp)), (0, None)]
    );
}

#[test]
fn quarter_sign_in_an_export_of_otofus_is_read_as_written() {
    // An export states every alteration, so a sign on a natural is what the
    // score held.
    let xml = bars("", &[altered_note('C', "", &sign("natural-up"))]).replace(
        "<score-partwise>",
        "<score-partwise><identification><encoding><software>Otofu</software>\
         </encoding></identification>",
    );
    assert_eq!(
        quarter_notes(&parse(&xml).parts[0]),
        [(0, Some(Accidental::NaturalUp))]
    );
}

/// The marks of each event of the first staff's first voice, bar after bar, a
/// rest holding none.
fn marks_by_bar(score: &Score) -> Vec<Vec<Vec<Articulation>>> {
    score.parts[0].staves[0]
        .measures
        .iter()
        .map(|measure| {
            measure.voices[0]
                .events
                .iter()
                .map(|event| match event {
                    Event::Chord(chord) => chord.articulations.clone(),
                    Event::Rest(_) => Vec::new(),
                })
                .collect()
        })
        .collect()
}

/// The marks of a player's part of MusicXML that are read from this element
/// of `<technical>` or `<articulations>`.
const PLAYING_MARKS: [(&str, &str, Articulation); 14] = [
    ("articulations", "spiccato", Articulation::Spiccato),
    ("articulations", "soft-accent", Articulation::SoftAccent),
    ("articulations", "stress", Articulation::Stress),
    ("articulations", "unstress", Articulation::Unstress),
    ("technical", "harmonic", Articulation::Harmonic),
    ("technical", "open-string", Articulation::OpenString),
    ("technical", "thumb-position", Articulation::ThumbPosition),
    ("technical", "snap-pizzicato", Articulation::SnapPizzicato),
    ("technical", "fingernails", Articulation::Fingernails),
    ("technical", "stopped", Articulation::Stopped),
    ("technical", "half-muted", Articulation::HalfStopped),
    ("technical", "open", Articulation::Open),
    ("technical", "double-tongue", Articulation::DoubleTongue),
    ("technical", "triple-tongue", Articulation::TripleTongue),
];

/// A `<note>` of one division with `inside` before its pitch and `notations`
/// after its type.
fn marked(inside: &str, step: &str, notations: &str) -> String {
    format!(
        "<note>{inside}<pitch><step>{step}</step><octave>5</octave></pitch><duration>1</duration>\
         <type>quarter</type><notations>{notations}</notations></note>"
    )
}

#[test]
fn playing_marks_are_read() {
    use Articulation as A;
    let score = parse(include_str!("fixtures/playing_marks.musicxml"));
    assert_eq!(
        marks_by_bar(&score),
        [
            // A harmonic with any child is the circle, unless it is hidden.
            vec![
                vec![A::Harmonic],
                vec![A::Harmonic],
                vec![A::Harmonic],
                vec![]
            ],
            vec![
                vec![A::Harmonic],
                vec![A::Harmonic],
                vec![A::OpenString],
                vec![A::ThumbPosition]
            ],
            // A side and a glyph of the file's own are not taken.
            vec![
                vec![A::SnapPizzicato],
                vec![A::Fingernails],
                vec![A::Stopped],
                vec![A::HalfStopped]
            ],
            vec![
                vec![A::Open],
                vec![A::DoubleTongue],
                vec![A::TripleTongue],
                vec![A::Spiccato]
            ],
            vec![
                vec![A::SoftAccent],
                vec![A::Stress],
                vec![A::Unstress],
                vec![A::Harmonic, A::Accent]
            ],
            // Several at once come in the order of the file, and the chord
            // has its first note's.
            vec![
                vec![A::Stopped, A::Harmonic, A::Tenuto, A::Stress],
                vec![A::Staccato, A::Open, A::SoftAccent, A::SnapPizzicato],
                vec![A::Harmonic],
                vec![A::UpBow, A::ThumbPosition]
            ],
        ]
    );
    // A finger number beside a mark is still the note's.
    let open = chord(&score.parts[0].staves[0].measures[1].voices[0].events[2]);
    assert_eq!(open.notes[0].fingering.as_ref().unwrap().text, "0");
}

#[test]
fn playing_marks_leave_out_a_harmonic_that_is_not_printed() {
    let harmonic = |attributes: &str, pitch: &str| {
        marked(
            "",
            "C",
            &format!(
                "<technical><harmonic{attributes}><artificial/>{pitch}</harmonic><stopped/></technical>"
            ),
        )
    };
    let score = one_bar(&format!(
        "{}{}{}{}",
        harmonic(" print-object=\"no\"", ""),
        harmonic(
            " print-object=\"yes\" placement=\"below\"",
            "<sounding-pitch/>"
        ),
        harmonic("", "<base-pitch/>"),
        harmonic("", "<touching-pitch/>"),
    ));
    assert_eq!(
        marks_by_bar(&score),
        [vec![
            vec![Articulation::Stopped],
            vec![Articulation::Harmonic, Articulation::Stopped],
            vec![Articulation::Stopped],
            vec![Articulation::Stopped],
        ]]
    );
}

#[test]
fn playing_marks_skip_what_is_not_known() {
    let unknown = "<technical><pluck>p</pluck><tap>T</tap><hole><hole-closed>yes</hole-closed></hole>\
                   <heel/><toe/><brass-bend/><flip/><smear/><golpe/>\
                   <other-technical>bend</other-technical></technical>\
                   <articulations><other-articulation>x</other-articulation></articulations>";
    let score = one_bar(&format!(
        "{}{}",
        marked("", "C", unknown),
        marked(
            "",
            "D",
            &format!("{unknown}<technical><fingernails/></technical>")
        ),
    ));
    assert_eq!(
        marks_by_bar(&score),
        [vec![vec![], vec![Articulation::Fingernails]]]
    );
}

#[test]
fn playing_marks_are_read_from_the_first_note_of_a_chord_alone() {
    for (group, element, mark) in PLAYING_MARKS {
        for stem in ["up", "down"] {
            let notations = format!("<{group}><{element}/></{group}>");
            let stem = format!("<stem>{stem}</stem>");
            let note = |chord: &str, step: &str, notations: &str| {
                marked(chord, step, notations).replace("<notations>", &format!("{stem}<notations>"))
            };
            // As an up-bow, a mark on a later note of a chord is not kept.
            let score = one_bar(&format!(
                "{}{}{}{}",
                note("", "C", &notations),
                note("<chord/>", "E", ""),
                note("", "C", ""),
                note("<chord/>", "E", &notations),
            ));
            assert_eq!(
                marks_by_bar(&score),
                [vec![vec![mark], vec![]]],
                "{element}"
            );
        }
    }
}

#[test]
fn playing_marks_are_read_on_drum_cue_and_split_notes() {
    let open = "<notations><technical><open/></technical></notations>";
    // A drum, a cue note, then a rest and a grace note, which hold no marks.
    let score = one_bar(&format!(
        "<note><unpitched><display-step>G</display-step><display-octave>5</display-octave>\
         </unpitched><duration>1</duration><type>quarter</type>{open}</note>\
         <note><cue/><pitch><step>C</step><octave>5</octave></pitch><duration>1</duration>\
         <type>quarter</type>{open}</note>\
         <note><rest/><duration>1</duration><type>quarter</type>{open}</note>\
         <note><grace/><pitch><step>D</step><octave>5</octave></pitch><type>eighth</type>{open}</note>\
         {}",
        quarter("E", 1)
    ));
    let events = voice_one(&score);
    assert_eq!(chord(&events[0]).articulations, [Articulation::Open]);
    assert!(chord(&events[1]).cue);
    assert_eq!(chord(&events[1]).articulations, [Articulation::Open]);
    assert!(matches!(events[2], Event::Rest(_)));
    assert_eq!(chord(&events[3]).graces.len(), 1);
    assert_eq!(chord(&events[3]).articulations, []);

    // Five eighths are no one value: the first of the tied pieces has the mark.
    let long = untyped('C', 5).replace("</note>", &format!("{open}</note>"));
    let score = untyped_bar(2, 4, &format!("{long}{}", untyped('D', 3)));
    let events = voice_one(&score);
    assert_eq!(chord(&events[0]).articulations, [Articulation::Open]);
    assert!(
        score.parts[0]
            .spanners
            .iter()
            .any(|spanner| spanner.kind == SpannerKind::Tie)
    );
    assert_eq!(chord(&events[1]).articulations, []);
}

#[test]
fn slides_are_read_with_their_lengths() {
    use Articulation as A;
    use SlideLength::{Long, Medium, Short};
    let score = parse(include_str!("fixtures/slides.musicxml"));
    let comma = A::BreathMark(BreathShape::Comma);
    assert_eq!(
        marks_by_bar(&score),
        [
            vec![
                vec![A::Scoop],
                vec![A::Plop],
                vec![A::Doit(Short)],
                vec![A::Falloff(Short)]
            ],
            vec![
                vec![A::Doit(Medium)],
                vec![A::Doit(Long)],
                vec![A::Falloff(Medium)],
                vec![A::Falloff(Long)]
            ],
            // What is no length is short, and a curve into a note has none.
            vec![
                vec![A::Doit(Short)],
                vec![A::Falloff(Long)],
                vec![A::Scoop],
                vec![A::Doit(Short)]
            ],
            // In the order of the file, a player's sign coming first there.
            vec![
                vec![A::Scoop, A::Falloff(Long)],
                vec![A::Plop, A::Doit(Medium), comma],
                vec![A::Stopped, A::Falloff(Short), A::Accent, A::Scoop],
                vec![A::Doit(Short), A::Caesura(CaesuraShape::Normal)]
            ],
            // Neither the later note of a chord nor a grace note gives any.
            vec![vec![A::Falloff(Medium)], vec![], vec![], vec![]],
            vec![vec![], vec![A::Scoop]],
            vec![vec![A::Falloff(Long)], vec![]],
        ]
    );
}

#[test]
fn slides_go_to_the_ends_of_a_note_that_is_split() {
    use Articulation as A;
    // Five eighths are no one value, so the note becomes two tied pieces.
    let split = |notations: &str| {
        let notations =
            format!("<notations><articulations>{notations}</articulations></notations>");
        let long = untyped('C', 5).replace("</note>", &format!("{notations}</note>"));
        let score = untyped_bar(2, 4, &format!("{long}{}", untyped('D', 3)));
        let events = voice_one(&score);
        assert!(
            score.parts[0]
                .spanners
                .iter()
                .any(|spanner| spanner.kind == SpannerKind::Tie)
        );
        [&events[0], &events[1]].map(|event| chord(event).articulations.clone())
    };
    let long = A::Falloff(SlideLength::Long);
    let comma = A::BreathMark(BreathShape::Comma);
    assert_eq!(
        split("<falloff line-length=\"long\"/>"),
        [vec![], vec![long]]
    );
    assert_eq!(
        split("<doit/>"),
        [vec![], vec![A::Doit(SlideLength::Short)]]
    );
    assert_eq!(split("<scoop/>"), [vec![A::Scoop], vec![]]);
    assert_eq!(split("<plop/>"), [vec![A::Plop], vec![]]);
    assert_eq!(
        split("<scoop/><falloff line-length=\"long\"/><breath-mark/>"),
        [vec![A::Scoop], vec![long, comma]]
    );
}

#[test]
fn a_slash_style_holds_on_its_staff_from_its_start_to_its_stop() {
    let bar = |number: u32, attributes: &str| {
        format!(
            "<measure number=\"{number}\"><attributes>{attributes}</attributes>\
             <note><rest measure=\"yes\"/><duration>4</duration><staff>1</staff></note>\
             <backup><duration>4</duration></backup>\
             <note><rest measure=\"yes\"/><duration>4</duration><staff>2</staff></note>\
             </measure>"
        )
    };
    let style = |kind: &str| {
        format!("<measure-style number=\"2\"><slash type=\"{kind}\"/></measure-style>")
    };
    let score = parse(&format!(
        "<score-partwise><part-list><score-part id=\"P1\"><part-name/></score-part></part-list>\
         <part id=\"P1\">{}{}{}{}</part></score-partwise>",
        bar(1, "<divisions>1</divisions><staves>2</staves>"),
        bar(2, &style("start")),
        bar(3, ""),
        bar(4, &style("stop")),
    ));

    let styles: Vec<Vec<Option<BarStyle>>> = score.parts[0]
        .staves
        .iter()
        .map(|staff| staff.measures.iter().map(|measure| measure.style).collect())
        .collect();
    let slashes = Some(BarStyle::Slashes);
    assert_eq!(styles, [[None; 4], [None, slashes, slashes, None]]);
}
