//! Reads hand-written EnigmaXML fixtures and checks the score they make.

use std::fs;
use std::path::Path;

use otofu_format::{Format, Imported, SourceLayout, SourceMeasureNumbers};
use otofu_model::{
    Accidental, Arpeggio, Articulation, BarStyle, Barline, BeamAction, Beats, Break, BreathShape,
    CaesuraShape, Chord, ChordKind, Clef, Direction, DirectionKind, Duration, Enclosure,
    EndingStop, Event, Fermata, FermataShape, GlissandoLine, GroupSymbol, Hairpin, Harmony,
    HarmonyNote, Id, Instrument, Key, LineEnd, Lyric, Measure, Note, NotePlacement, NoteValue,
    NoteheadShape, Ornament, OrnamentKind, Pitch, Placement, Rest, SlideLength, SpannerKind,
    StemDirection, Step, Syllabic, TimeSignature, Transpose, Tremolo, TupletBracket, TupletNumber,
    TupletRatio,
};
use otofu_musx::{FORMAT, MusxError, read_enigma};

fn read(name: &str) -> Imported {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{name}.enigmaxml"));
    read_enigma(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn skeleton_reads_staves_measures_metres_and_keys() {
    let score = read("skeleton").score;

    // Staff 2 is listed first; staff 32767 is never listed and holds a gfhold
    // that must not be read.
    assert_eq!(score.parts.len(), 2);
    assert_eq!(score.parts[0].source_id, "2");
    assert_eq!(score.parts[1].source_id, "1");
    let [bass, treble] = [&score.parts[0], &score.parts[1]].map(|part| &part.staves[0].measures);
    assert_eq!(bass[0].attributes.clef, Some(Clef::BASS));
    assert_eq!(treble[0].attributes.clef, Some(Clef::TREBLE));

    assert_eq!(
        treble
            .iter()
            .map(|measure| measure.number)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    // Measure 1 has no key signature, which is C major.
    assert_eq!(treble[0].attributes.key, Some(Key::C_MAJOR));
    assert_eq!(treble[1].attributes.key, Some(Key::Fifths(1)));
    assert_eq!(treble[2].attributes.key, None);
    assert_eq!(treble[0].attributes.time, Some(TimeSignature::new(4, 4)));
    assert_eq!(treble[1].attributes.time, None);
    assert_eq!(treble[2].attributes.time, Some(TimeSignature::new(6, 8)));
    assert_eq!(treble[1].attributes.clef, None);
}

#[test]
fn skeleton_a_display_metre_is_the_printed_one() {
    let score = read("grand_staff").score;
    let measures = &score.parts[0].staves[0].measures;
    // One beat is all the measure holds; the metre it shows is four.
    assert_eq!(measures[1].attributes.time, Some(TimeSignature::new(4, 4)));
}

#[test]
fn score_ignore_time_hides_the_signature() {
    let score = read("hidden_signatures").score;
    let [shown, hidden] = [&score.parts[0], &score.parts[1]].map(|part| &part.staves[0].measures);

    // The metre is in force in the first bar, 19/4 and not 4/4, but is not
    // drawn; the second bar states 4/4 and shows it.
    assert_eq!(shown[0].attributes.time, Some(TimeSignature::new(19, 4)));
    assert!(shown[0].attributes.time_hidden);
    assert_eq!(shown[1].attributes.time, Some(TimeSignature::new(4, 4)));
    assert!(!shown[1].attributes.time_hidden);

    // `ignoreKey` hides the key of its own bar only.
    assert_eq!(
        shown
            .iter()
            .map(|m| m.attributes.key_hidden)
            .collect::<Vec<_>>(),
        [false, false, true]
    );

    // A staff that hides its signatures does so in every bar, whatever the
    // bar itself says.
    assert!(hidden.iter().all(|m| m.attributes.key_hidden));
    assert!(hidden.iter().all(|m| m.attributes.time_hidden));
}

#[test]
fn score_delta_time_hides_a_metre_that_has_not_changed() {
    let score = read("time_delta").score;
    let measures = &score.parts[0].staves[0].measures;

    // The first bar has nothing before it to equal, so it shows its metre;
    // 4/4 again is hidden, 3/4 is a change and is shown, 3/4 again is hidden.
    assert_eq!(
        measures
            .iter()
            .map(|m| m.attributes.time_hidden)
            .collect::<Vec<_>>(),
        [false, true, false, true]
    );
    assert_eq!(measures[2].attributes.time, Some(TimeSignature::new(3, 4)));
}

#[test]
fn skeleton_a_composite_metre_keeps_its_groups() {
    let score = read("grand_staff").score;
    let measures = &score.parts[0].staves[0].measures;
    assert_eq!(
        measures[2].attributes.time,
        Some(TimeSignature::grouped(vec![3, 2], 8))
    );
}

#[test]
fn skeleton_a_grand_staff_is_one_part_with_two_staves() {
    let score = read("grand_staff").score;
    // The piano, two parts under a bracket, and a transposing part.
    assert_eq!(score.parts.len(), 4);
    assert_eq!(score.parts[0].staves.len(), 2);
    assert_eq!(score.parts[1].staves.len(), 1);
    assert_eq!(
        score.parts[0].staves[1].measures[0].attributes.clef,
        Some(Clef::BASS)
    );

    // The piano's own brace is no group; the bracket over the next two parts is.
    assert_eq!(score.groups.len(), 1);
    let group = &score.groups[0];
    assert_eq!((group.first, group.end), (1, 3));
    assert_eq!(group.symbol, GroupSymbol::Bracket);
    assert!(group.barline);

    // Other clefs come from the clef table: an octave below, and an alto.
    assert_eq!(
        score.parts[1].staves[0].measures[0].attributes.clef,
        Some(Clef {
            octave_change: -1,
            ..Clef::TREBLE
        })
    );
    assert_eq!(
        score.parts[2].staves[0].measures[0].attributes.clef,
        Some(Clef::ALTO)
    );
}

#[test]
fn skeleton_a_transposing_staff_carries_its_interval_key_and_clef() {
    let score = read("grand_staff").score;
    let part = &score.parts[3];
    assert_eq!(
        part.transpose,
        Some(Transpose {
            chromatic: -2,
            diatonic: -1,
            octave_change: -1
        })
    );
    let first: &Measure = &part.staves[0].measures[0];
    // Three flats in concert pitch, two sharps further for the written part.
    assert_eq!(first.attributes.key, Some(Key::Fifths(-1)));
    // The staff's gfhold says bass; the written part is in treble.
    assert_eq!(first.attributes.clef, Some(Clef::TREBLE));
    // The other staves keep the concert key.
    assert_eq!(
        score.parts[1].staves[0].measures[0].attributes.key,
        Some(Key::Fifths(-3))
    );
}

#[test]
fn skeleton_an_empty_document_is_refused() {
    let xml = r#"<finale xmlns="http://www.makemusic.com/2012/finale"><others/></finale>"#;
    assert!(matches!(read_enigma(xml), Err(MusxError::Empty)));
}

#[test]
fn skeleton_every_measure_starts_as_a_full_measure_rest() {
    let score = read("grand_staff").score;
    let measure = &score.parts[1].staves[0].measures[0];
    assert_eq!(measure.voices.len(), 1);
    assert!(matches!(
        measure.voices[0].events.as_slice(),
        [Event::Rest(rest)] if rest.duration == Duration::Measure
    ));
}

/// The events of voice 1 in measure `number` (counted from 1) of a part's
/// first staff.
fn events(imported: &Imported, part: usize, number: usize) -> &[Event] {
    &imported.score.parts[part].staves[0].measures[number - 1].voices[0].events
}

fn chord(event: &Event) -> &Chord {
    match event {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

fn rest(event: &Event) -> &Rest {
    match event {
        Event::Rest(rest) => rest,
        Event::Chord(_) => panic!("expected a rest"),
    }
}

#[test]
fn notes_pitches_and_printed_accidentals() {
    let imported = read("notes");

    // F major: the tonic is F4.
    let events = events(&imported, 0, 1);
    let [tonic, natural, sharp, flat] = [0, 1, 2, 3].map(|i| &chord(&events[i]).notes[0]);
    assert_eq!(tonic.pitch(), Some(Pitch::new(Step::F, 0, 4)));
    assert_eq!(tonic.accidental, None);
    // B natural against the key signature's flat, printed because Finale says so.
    assert_eq!(natural.pitch(), Some(Pitch::new(Step::B, 0, 4)));
    assert_eq!(natural.accidental, Some(Accidental::Natural));
    // C sharp, which the conventional rule would print, is not marked.
    assert_eq!(sharp.pitch(), Some(Pitch::new(Step::C, 1, 5)));
    assert_eq!(sharp.accidental, None);
    assert_eq!(flat.pitch(), Some(Pitch::new(Step::G, -1, 4)));
    assert_eq!(flat.accidental, Some(Accidental::Flat));
    assert!(flat.accidental_parentheses);
    assert!(!natural.accidental_parentheses);

    // A minor counts its degrees from A.
    let events = self::events(&imported, 0, 2);
    assert_eq!(
        chord(&events[0]).notes[0].pitch(),
        Some(Pitch::new(Step::A, 0, 4))
    );
    assert_eq!(
        chord(&events[1]).notes[0].pitch(),
        Some(Pitch::new(Step::C, 0, 5))
    );
}

#[test]
fn notes_durations_and_dots() {
    let imported = read("notes");
    let durations = |number| {
        events(&imported, 0, number)
            .iter()
            .map(Event::duration)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        durations(3),
        [
            Duration::dotted(NoteValue::Quarter, 1),
            Duration::new(NoteValue::Eighth),
            Duration::new(NoteValue::Quarter),
            Duration::new(NoteValue::Sixteenth),
            Duration::new(NoteValue::Sixteenth),
            Duration::new(NoteValue::Sixteenth),
            Duration::new(NoteValue::Sixteenth),
        ]
    );
    assert_eq!(
        durations(4),
        [
            Duration::dotted(NoteValue::Half, 2),
            Duration::new(NoteValue::Eighth),
        ]
    );
}

#[test]
fn notes_chords_and_rests() {
    let imported = read("notes");
    let events = events(&imported, 0, 6);
    assert_eq!(events.len(), 4);

    let triad = chord(&events[0]);
    let pitches: Vec<_> = triad.notes.iter().map(|note| note.pitch()).collect();
    assert_eq!(
        pitches,
        [
            Some(Pitch::new(Step::C, 0, 4)),
            Some(Pitch::new(Step::E, 0, 4)),
            Some(Pitch::new(Step::G, 0, 4)),
        ]
    );
    assert!(triad.notes.iter().all(|note| note.visible));

    assert!(rest(&events[1]).visible);
    assert_eq!(rest(&events[1]).duration, Duration::new(NoteValue::Quarter));

    let hidden_chord = chord(&events[2]);
    assert!(hidden_chord.is_hidden());
    assert!(!rest(&events[3]).visible);
}

#[test]
fn notes_a_transposing_staff_reads_written_pitch() {
    let imported = read("notes");
    let staff = &imported.score.parts[1].staves[0].measures[9];
    // B flat major in concert pitch: harmLev -3 is F4, written G4 in C major.
    let note = &chord(&staff.voices[0].events[0]).notes[0];
    assert_eq!(note.pitch(), Some(Pitch::new(Step::G, 0, 4)));
    assert_eq!(note.accidental, None);
    assert_eq!(staff.attributes.key, Some(Key::C_MAJOR));
}

#[test]
fn notes_a_lone_whole_rest_fills_the_measure() {
    let imported = read("notes");
    let events = events(&imported, 0, 7);
    assert_eq!(events.len(), 1);
    assert_eq!(rest(&events[0]).duration, Duration::Measure);
}

#[test]
fn notes_a_legacy_pickup_spacer_becomes_a_hidden_rest() {
    let imported = read("notes");
    let events = events(&imported, 0, 8);
    assert_eq!(events.len(), 2);
    assert!(!rest(&events[0]).visible);
    assert_eq!(
        rest(&events[0]).duration,
        Duration::dotted(NoteValue::Half, 1)
    );
    assert_eq!(
        chord(&events[1]).duration,
        Duration::new(NoteValue::Quarter)
    );
}

#[test]
fn notes_a_frozen_stem_keeps_its_direction() {
    let imported = read("notes");
    let events = events(&imported, 0, 9);
    assert_eq!(chord(&events[0]).stem, StemDirection::Up);
    assert_eq!(chord(&events[1]).stem, StemDirection::Down);
    assert_eq!(chord(&events[2]).stem, StemDirection::Automatic);
}

#[test]
fn notes_a_dummy_entry_reads_like_any_other() {
    let imported = read("notes");
    let events = events(&imported, 0, 9);
    assert_eq!(events.len(), 4);
    assert_eq!(
        chord(&events[3]).duration,
        Duration::new(NoteValue::Quarter)
    );
}

#[test]
fn notes_an_unspellable_length_is_exact() {
    let imported = read("notes");
    let events = events(&imported, 0, 5);
    // A quarter and a sixteenth: no value with dots spells it.
    assert_eq!(events[0].duration(), Duration::Exact(Beats::new(5, 16)));
    assert_eq!(events[1].duration(), Duration::new(NoteValue::Quarter));
    assert_eq!(
        events[2].duration(),
        Duration::dotted(NoteValue::Quarter, 2)
    );
}

#[test]
fn notes_an_empty_measure_is_one_full_measure_rest() {
    let imported = read("notes");
    let events = events(&imported, 0, 10);
    assert_eq!(events.len(), 1);
    assert_eq!(rest(&events[0]).duration, Duration::Measure);
}

#[test]
fn entries_blank_measure_staff_has_a_hidden_rest() {
    // The rest still holds the bar, so the staff keeps its length; it is only
    // not drawn.
    let imported = read("blank_measure");
    for number in 1..=2 {
        let blank = rest(&events(&imported, 0, number)[0]);
        assert_eq!(blank.duration, Duration::Measure);
        assert!(!blank.visible);
        assert!(rest(&events(&imported, 1, number)[0]).visible);
    }
}

/// The places, heads and sounds of a drum chord's notes.
fn drums(event: &Event) -> Vec<(Step, i8, NoteheadShape, u8)> {
    let place = |note: &Note| match note.placement {
        NotePlacement::Unpitched {
            display: Some((step, octave)),
            sound: Some(sound),
        } => (step, octave, note.head, sound),
        placement => panic!("expected a placed drum, not {placement:?}"),
    };
    chord(event).notes.iter().map(place).collect()
}

#[test]
fn percussion_the_staffs_map_places_the_notes() {
    use NoteheadShape::{CircleX, Normal, Triangle, X};
    let imported = read("percussion");

    let first = events(&imported, 0, 1);
    assert_eq!(
        drums(&first[0]),
        [(Step::C, 5, Normal, 38), (Step::G, 5, X, 51)]
    );
    assert_eq!(drums(&first[1]), [(Step::C, 4, Triangle, 76)]);
    // The snare keeps its line and its sound in another key and under another
    // stored degree, and the head follows the note's value.
    let second = events(&imported, 0, 2);
    assert_eq!(drums(&second[0]), [(Step::C, 5, Normal, 38)]);
    assert_eq!(drums(&second[1]), [(Step::G, 5, CircleX, 51)]);
    // The accidental belongs to the stored degree, not to the drum.
    assert_eq!(chord(&first[0]).notes[1].accidental, None);
}

#[test]
fn percussion_a_note_the_map_does_not_list_sits_at_its_stored_degree() {
    let imported = read("percussion");
    let events = events(&imported, 0, 1);
    // Counted from middle C, not from the tonic, B flat. The first is a shaker
    // by its type, the second sounds the key its degree stands for.
    assert_eq!(drums(&events[2]), [(Step::B, 5, NoteheadShape::Normal, 82)]);
    assert_eq!(drums(&events[3]), [(Step::E, 5, NoteheadShape::Normal, 76)]);
}

#[test]
fn percussion_only_the_mapped_staff_loses_its_key() {
    let imported = read("percussion");
    let keys = |part: usize| {
        imported.score.parts[part].staves[0]
            .measures
            .iter()
            .map(|measure| measure.attributes.key.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(0), [None, None]);
    assert_eq!(keys(1), [Some(Key::Fifths(-2)), Some(Key::Fifths(2))]);
    assert_eq!(
        chord(&events(&imported, 1, 1)[0]).notes[0].pitch(),
        Some(Pitch::new(Step::B, -1, 4))
    );
}

/// Whether voice 1 of a measure fills its 4/4 bar exactly.
fn adds_up(imported: &Imported, number: usize) -> bool {
    let time = TimeSignature::new(4, 4);
    imported.score.parts[0].staves[0].measures[number - 1].voices[0].length(&time)
        == time.measure_length()
}

#[test]
fn rhythm_a_triplet_carries_its_ratio_start_and_stop() {
    let imported = read("rhythm");
    let events = events(&imported, 0, 1);
    for event in &events[..3] {
        assert_eq!(
            chord(event).duration,
            Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2))
        );
    }
    let flags = |event: &Event| (chord(event).tuplet_start, chord(event).tuplet_stop);
    assert_eq!(flags(&events[0]), (true, false));
    assert_eq!(flags(&events[1]), (false, false));
    assert_eq!(flags(&events[2]), (false, true));
    assert_eq!(chord(&events[3]).duration.tuplet(), None);
    assert!(adds_up(&imported, 1));
}

#[test]
fn rhythm_a_mixed_value_tuplet_spans_its_written_sum() {
    let imported = read("rhythm");
    let events = events(&imported, 0, 2);
    let ratio = Some(TupletRatio::new(3, 2));
    assert_eq!(chord(&events[0]).duration.value(), Some(NoteValue::Quarter));
    assert_eq!(chord(&events[0]).duration.tuplet(), ratio);
    assert_eq!(chord(&events[1]).duration.value(), Some(NoteValue::Eighth));
    assert_eq!(chord(&events[1]).duration.tuplet(), ratio);
    assert!(chord(&events[0]).tuplet_start && !chord(&events[0]).tuplet_stop);
    assert!(!chord(&events[1]).tuplet_start && chord(&events[1]).tuplet_stop);
    // The dotted half after it is outside the span.
    assert_eq!(chord(&events[2]).duration.tuplet(), None);
    assert!(adds_up(&imported, 2));
}

#[test]
fn rhythm_unequal_units_keep_the_time_exact() {
    let imported = read("rhythm");
    // Two quarters in the time of three eighths.
    let events3 = events(&imported, 0, 3);
    for event in &events3[..2] {
        assert_eq!(chord(event).duration.tuplet(), Some(TupletRatio::new(4, 3)));
    }
    assert!(chord(&events3[0]).tuplet_start && chord(&events3[1]).tuplet_stop);
    assert!(adds_up(&imported, 3));

    // One sixteenth in the time of a quarter.
    let events4 = events(&imported, 0, 4);
    assert_eq!(
        chord(&events4[0]).duration.tuplet(),
        Some(TupletRatio::new(1, 4))
    );
    assert!(chord(&events4[0]).tuplet_start && chord(&events4[0]).tuplet_stop);
    assert!(adds_up(&imported, 4));
}

#[test]
fn rhythm_tuplet_display_flags_set_the_style() {
    let imported = read("rhythm");
    // No `numStyle` and no `brackStyle`: Finale shows nothing.
    let bare = chord(&events(&imported, 0, 5)[0]).tuplet_style;
    assert_eq!(bare.number, TupletNumber::Hidden);
    assert_eq!(bare.bracket, TupletBracket::Hidden);
    assert_eq!(bare.placement, None);

    let styled = chord(&events(&imported, 0, 5)[3]).tuplet_style;
    assert_eq!(styled.number, TupletNumber::Actual);
    assert_eq!(styled.bracket, TupletBracket::Auto);
    assert_eq!(styled.placement, Some(Placement::Above));

    // `hidden` overrides the styles it comes with.
    let hidden = chord(&events(&imported, 0, 6)[0]).tuplet_style;
    assert_eq!(hidden.number, TupletNumber::Hidden);
    assert_eq!(hidden.bracket, TupletBracket::Hidden);
}

#[test]
fn rhythm_beam_groups_follow_the_file() {
    use BeamAction::{BackwardHook, Begin, End};
    let imported = read("rhythm");
    let beams = |measure: usize| -> Vec<Vec<BeamAction>> {
        events(&imported, 0, measure)
            .iter()
            .map(|event| match event {
                Event::Chord(chord) => chord.beams.clone(),
                Event::Rest(_) => Vec::new(),
            })
            .collect()
    };

    // Two groups broken by the flag; a rest inside the second, which beams the
    // chords on both sides of it; a quarter; a lone eighth, which is no group.
    let m7 = events(&imported, 0, 7);
    assert!(matches!(m7[3], Event::Rest(_)));
    assert_eq!(
        beams(7),
        [
            vec![Begin],
            vec![End],
            vec![Begin],
            vec![],
            vec![End],
            vec![],
            vec![]
        ]
    );

    // The quarter ends the first group; the eighths after it carry no flag
    // and still beam together.
    assert_eq!(
        beams(8),
        [
            vec![Begin],
            vec![End],
            vec![],
            vec![Begin],
            vec![End],
            vec![]
        ]
    );

    // The group runs across a hidden eighth, which carries nothing. A dotted
    // eighth and a sixteenth leave the sixteenth's second beam as a stub back.
    assert_eq!(
        beams(9),
        [
            vec![Begin],
            vec![],
            vec![End],
            vec![Begin],
            vec![End, BackwardHook],
            vec![]
        ]
    );
    assert!(chord(&events(&imported, 0, 9)[1]).is_hidden());
}

#[test]
fn rhythm_flat_beams_are_read() {
    let imported = read("rhythm");
    let flat = |measure: usize| -> Vec<bool> {
        events(&imported, 0, measure)
            .iter()
            .map(|event| matches!(event, Event::Chord(chord) if chord.flat_beam))
            .collect()
    };
    // The first group has the flag on every chord, the second on its first
    // alone, which flattens all of it, rest and all. The quarter and the lone
    // eighth after them are under no beam.
    assert_eq!(flat(7), [true, true, true, false, true, false, false]);
    // A flag on a later chord alone says nothing.
    assert_eq!(flat(8), [false; 6]);
}

#[test]
fn rhythm_a_secondary_beam_break() {
    use BeamAction::{Begin, Continue, End};
    let imported = read("rhythm");
    let events = events(&imported, 0, 10);
    // `do16th` on the third sixteenth breaks the second level before it.
    assert_eq!(chord(&events[0]).beams, [Begin, Begin]);
    assert_eq!(chord(&events[1]).beams, [Continue, End]);
    assert_eq!(chord(&events[2]).beams, [Continue, Begin]);
    assert_eq!(chord(&events[3]).beams, [End, End]);
    assert!(chord(&events[4]).beams.is_empty());
}

/// The rhythm fixture with the entries named turned into rests, each flagged
/// to start a beam and hidden as asked, and `options` added.
fn rhythm_with_rests(entries: &[(u32, bool)], options: &str) -> Imported {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rhythm.enigmaxml");
    let mut text = fs::read_to_string(path).unwrap();
    for &(entry, hidden) in entries {
        let start = text.find(&format!("<entry entnum=\"{entry}\"")).unwrap();
        let end = start + text[start..].find("</entry>").unwrap();
        let body = &text[start..end];
        let note = body.find("<note id=").unwrap();
        let note_end = note + body[note..].find("</note>").unwrap() + "</note>".len();
        let flags = if hidden { "<beam/><ignore/>" } else { "" };
        let rest = format!("{}{flags}{}", &body[..note], &body[note_end..])
            .replace("<numNotes>1</numNotes>", "<numNotes>0</numNotes>")
            .replace("<isNote/>", "");
        text.replace_range(start..end, &rest);
    }
    let text = text.replacen("<options>", &format!("<options>{options}"), 1);
    read_enigma(&text).unwrap()
}

#[test]
fn beam_over_rests_is_read_with_only_the_eighth_beam_crossing() {
    use BeamAction::{BackwardHook, Begin, Continue, End};
    let levels = |imported: &Imported| -> Vec<Vec<BeamAction>> {
        events(imported, 0, 10)
            .iter()
            .take(4)
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(chord.beams.clone()),
                Event::Rest(_) => None,
            })
            .collect()
    };
    // Four sixteenths, the third a rest.
    let cut = rhythm_with_rests(&[(47, false)], "");
    assert_eq!(
        levels(&cut),
        [
            vec![Begin, Begin],
            vec![Continue, End],
            vec![End, BackwardHook]
        ]
    );
    // The document can ask for the deeper beams to cross as well.
    let through = rhythm_with_rests(
        &[(47, false)],
        "<beamOptions><extendSecBeamsOverRests/></beamOptions>",
    );
    assert_eq!(
        levels(&through),
        [vec![Begin, Begin], vec![Continue, Continue], vec![End, End]]
    );
}

#[test]
fn beam_over_rests_ends_at_a_hidden_rest_that_starts_a_beam() {
    use BeamAction::{Begin, End};
    let imported = rhythm_with_rests(&[(47, true)], "");
    let events = events(&imported, 0, 10);
    assert_eq!(chord(&events[0]).beams, [Begin, Begin]);
    assert_eq!(chord(&events[1]).beams, [End, End]);
    // The sixteenth after it is left alone.
    assert!(chord(&events[3]).beams.is_empty());
}

/// Voice numbers of a measure (counted from 1) of a part's staff.
fn voice_numbers(imported: &Imported, part: usize, staff: usize, number: usize) -> Vec<u8> {
    imported.score.parts[part].staves[staff].measures[number - 1]
        .voices
        .iter()
        .map(|voice| voice.number)
        .collect()
}

#[test]
fn voices_layers_become_numbered_voices() {
    let imported = read("voices");
    let time = TimeSignature::new(4, 4);

    assert_eq!(voice_numbers(&imported, 0, 0, 1), [1, 2]);
    let upper = &imported.score.parts[0].staves[0].measures[0];
    assert_eq!(upper.voices[0].events.len(), 4);
    assert_eq!(upper.voices[1].events.len(), 2);
    assert!(
        upper
            .voices
            .iter()
            .all(|voice| voice.length(&time) == time.measure_length())
    );

    // The lower staff of the grand staff numbers its layers the same way.
    assert_eq!(voice_numbers(&imported, 0, 1, 1), [1, 2]);
    let lower = &imported.score.parts[0].staves[1].measures[0];
    assert_eq!(
        chord(&lower.voices[1].events[0]).notes[0].pitch(),
        Some(Pitch::new(Step::A, 0, 2))
    );

    // Layer 2 alone leaves voice 2 alone, with no rest made up for layer 1.
    assert_eq!(voice_numbers(&imported, 0, 0, 2), [2]);
    let second = &imported.score.parts[0].staves[0].measures[1];
    assert_eq!(second.voices[0].events.len(), 1);
    assert!(matches!(second.voices[0].events[0], Event::Chord(_)));

    assert!(otofu_document::lint(&imported.score).is_empty());
}

/// The stems of the two voices of the voices fixture's first measure, with
/// `flags` as the settings of layer 2 and `entry` added to its first note.
fn layer_two_stems(flags: &str, entry: &str) -> [Vec<StemDirection>; 2] {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/voices.enigmaxml");
    let atts = format!("<others><layerAtts cmper=\"1\">{flags}</layerAtts>");
    let text = fs::read_to_string(path)
        .unwrap()
        .replacen("<others>", &atts, 1)
        .replacen(
            "<entry entnum=\"5\" prev=\"4\" next=\"6\">",
            &format!("<entry entnum=\"5\" prev=\"4\" next=\"6\">{entry}"),
            1,
        );
    let imported = read_enigma(&text).unwrap();
    let measure = &imported.score.parts[0].staves[0].measures[0];
    [0, 1].map(|voice| {
        measure.voices[voice]
            .events
            .iter()
            .map(|event| chord(event).stem)
            .collect()
    })
}

#[test]
fn voices_a_layer_that_always_freezes_its_stems_gives_them_their_direction() {
    use StemDirection::{Automatic, Down, Up};
    let [first, second] = layer_two_stems("<freezeLayer/><freezeLayUp/>", "");
    assert_eq!((first, second), (vec![Automatic; 4], vec![Up; 2]));
    assert_eq!(layer_two_stems("<freezeLayer/>", "")[1], [Down; 2]);
}

#[test]
fn voices_an_entrys_own_freeze_comes_before_its_layers() {
    use StemDirection::{Down, Up};
    let own = layer_two_stems("<freezeLayer/><freezeLayUp/>", "<freezeStem/>");
    assert_eq!(own[1], [Down, Up]);
}

#[test]
fn voices_a_layer_that_freezes_beside_others_alone_leaves_stems_to_the_voices() {
    use StemDirection::Automatic;
    for flags in [
        "<freezeLayer/><freezeLayUp/><floatLayer/>",
        "<freezeLayUp/>",
    ] {
        assert_eq!(layer_two_stems(flags, "")[1], [Automatic; 2], "{flags}");
    }
}

#[test]
fn voices_second_voice_entries_are_skipped() {
    let imported = read("voices");
    let time = TimeSignature::new(4, 4);
    let measure = &imported.score.parts[0].staves[0].measures[2];
    let voice = &measure.voices[0];
    // The half, and the controller half that launches the second voice.
    assert_eq!(voice.events.len(), 2);
    assert_eq!(voice.length(&time), time.measure_length());
    assert_eq!(
        chord(&voice.events[1]).notes[0].pitch(),
        Some(Pitch::new(Step::D, 0, 4))
    );
}

#[test]
fn graces_fold_onto_the_next_chord_with_value_and_slash() {
    let imported = read("voices");
    let measure = &imported.score.parts[0].staves[0].measures[3];
    let events = &measure.voices[0].events;
    // Graces take no time.
    assert_eq!(events.len(), 4);

    // Two graces keep their order and values, and a pair is not slashed.
    let pair = &chord(&events[0]).graces;
    assert_eq!(
        pair.iter().map(|grace| grace.value).collect::<Vec<_>>(),
        [NoteValue::Eighth, NoteValue::Sixteenth]
    );
    assert_eq!(pair[0].notes[0].pitch(), Some(Pitch::new(Step::F, 0, 4)));
    assert!(pair.iter().all(|grace| !grace.slash));

    // A lone flagged grace is slashed by the file's option.
    let lone = &chord(&events[1]).graces;
    assert_eq!(lone.len(), 1);
    assert_eq!(lone[0].value, NoteValue::Eighth);
    assert!(lone[0].slash);

    // `slashGrace` slashes a grace the option would not, and a lone quarter
    // grace is not flagged.
    let marked = &chord(&events[2]).graces;
    assert_eq!(marked[0].value, NoteValue::Quarter);
    assert!(marked[0].slash);
    let plain = &chord(&events[3]).graces;
    assert_eq!(plain[0].value, NoteValue::Quarter);
    assert!(!plain[0].slash);
    assert!(
        events[1..]
            .iter()
            .all(|event| chord(event).graces.len() == 1)
    );

    // Two eighth graces together are not slashed, and one with no chord after
    // it in the measure is dropped.
    let last = &imported.score.parts[0].staves[0].measures[4].voices[0].events;
    assert_eq!(last.len(), 1);
    assert_eq!(chord(&last[0]).graces.len(), 2);
    assert!(chord(&last[0]).graces.iter().all(|grace| !grace.slash));

    assert!(otofu_document::lint(&imported.score).is_empty());
}

/// Where a note sits: measure number, voice number, event and note.
type Place = (u32, u8, usize, usize);

fn note_place(imported: &Imported, id: Id) -> Place {
    for measure in &imported.score.parts[0].staves[0].measures {
        for voice in &measure.voices {
            for (event, found) in voice.events.iter().enumerate() {
                if let Event::Chord(chord) = found
                    && let Some(note) = chord.notes.iter().position(|note| note.id == id)
                {
                    return (measure.number, voice.number, event, note);
                }
            }
        }
    }
    panic!("no note has id {id:?}");
}

/// Every tie of the first part as (from, to) places, in order.
fn ties(imported: &Imported) -> Vec<(Place, Place)> {
    imported.score.parts[0]
        .spanners
        .iter()
        .inspect(|spanner| assert_eq!(spanner.kind, SpannerKind::Tie))
        .map(|spanner| {
            (
                note_place(imported, spanner.from),
                note_place(imported, spanner.to),
            )
        })
        .collect()
}

#[test]
fn ties_join_notes_across_a_barline() {
    let imported = read("ties");
    let ties = ties(&imported);
    // Layer 1 ties to the first note of the next bar's layer 1, and layer 2 to
    // that bar's layer 2, though both are voices of the same measure.
    assert!(ties.contains(&((1, 1, 3, 0), (2, 1, 0, 0))));
    assert!(ties.contains(&((1, 2, 0, 0), (2, 2, 0, 0))));
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn ties_between_chord_notes_pair_by_pitch() {
    let imported = read("ties");
    let ties = ties(&imported);
    // The chord's lowest and highest notes are tied; the lowest is the next
    // chord's second note, which only the pitch shows.
    assert!(ties.contains(&((3, 1, 0, 0), (3, 1, 1, 1))));
    assert!(ties.contains(&((3, 1, 0, 2), (3, 1, 1, 2))));
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn ties_a_start_with_no_end_is_dropped() {
    let imported = read("ties");
    // Four ties; none for a pitch the next entry lacks, a next entry that is a
    // rest, or the last note of the score.
    assert_eq!(ties(&imported).len(), 4);
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn measure_a_clef_change_lands_on_its_event() {
    let imported = read("measures");
    let measure = &imported.score.parts[0].staves[0].measures[2];
    // Bass at the barline, treble from the third beat.
    assert_eq!(measure.attributes.clef, Some(Clef::BASS));
    let changes: Vec<_> = measure.voices[0]
        .events
        .iter()
        .map(|event| event.clef_change())
        .collect();
    assert_eq!(changes, [None, None, Some(Clef::TREBLE), None]);
}

#[test]
fn measure_a_clef_change_at_a_barline() {
    let imported = read("measures");
    let measures = &imported.score.parts[0].staves[0].measures;
    assert_eq!(measures[0].attributes.clef, Some(Clef::BASS));
    assert_eq!(measures[1].attributes.clef, Some(Clef::TREBLE));
    // Measure 4 states the treble clef measure 3 ended in.
    assert_eq!(measures[3].attributes.clef, None);
    assert_eq!(measures[4].attributes.clef, None);
}

#[test]
fn measure_repeats_and_endings() {
    let imported = read("measures");
    let measures = &imported.score.parts[0].staves[0].measures;

    assert_eq!(measures[4].left_barline, Some(Barline::RepeatStart));
    assert_eq!(measures[3].left_barline, None);

    // A first ending that runs to the measure before the second one, and
    // closes with a hook.
    assert_eq!(measures[5].ending_start, Some(vec![1]));
    assert_eq!(measures[5].ending_stop, None);
    assert_eq!(measures[6].ending_stop, Some(EndingStop::Hooked));
    assert_eq!(measures[6].right_barline, Barline::RepeatEnd);
    assert_eq!(measures[6].repeat_times, Some(3));

    // A second ending that takes no jump is one measure and stays open.
    assert_eq!(measures[7].ending_start, Some(vec![2, 3]));
    assert_eq!(measures[7].ending_stop, Some(EndingStop::Open));

    // No trigger: the repeat always jumps, so there is no count.
    assert_eq!(measures[8].right_barline, Barline::RepeatEnd);
    assert_eq!(measures[8].repeat_times, None);
}

#[test]
fn measure_final_double_and_absent_barlines() {
    let imported = read("measures");
    let measures = &imported.score.parts[0].staves[0].measures;
    assert_eq!(measures[0].right_barline, Barline::Regular);
    assert_eq!(measures[9].right_barline, Barline::Final);
    assert_eq!(measures[10].right_barline, Barline::Double);
    assert_eq!(measures[11].right_barline, Barline::None);
}

#[test]
fn mmrest_a_finale_multimeasure_rest_declares_its_length() {
    let imported = read("mmrest");
    assert_eq!(imported.score.parts.len(), 2);
    for part in &imported.score.parts {
        let runs: Vec<_> = part.staves[0]
            .measures
            .iter()
            .map(|measure| measure.multiple_rest)
            .collect();
        assert_eq!(runs, [None, Some(3), None, None, None, None]);
    }
}

#[test]
fn mmrest_a_linked_part_rest_is_not_read() {
    let imported = read("mmrest");
    assert_eq!(
        imported.score.parts[0].staves[0].measures[0].multiple_rest,
        None
    );
}

/// The articulations and fermata of the event at (measure, event) in the
/// first voice of the articulations fixture's one staff.
fn marks_on(
    imported: &Imported,
    measure: usize,
    event: usize,
) -> (Vec<Articulation>, Option<Fermata>) {
    match &imported.score.parts[0].staves[0].measures[measure].voices[0].events[event] {
        Event::Chord(chord) => (chord.articulations.clone(), chord.fermata),
        Event::Rest(rest) => (Vec::new(), rest.fermata),
    }
}

#[test]
fn marks_articulations_from_maestro_glyphs() {
    let imported = read("articulations");
    // No `fontMain`: the default music font, which is Maestro.
    assert_eq!(marks_on(&imported, 0, 0).0, [Articulation::Staccato]);
    assert_eq!(marks_on(&imported, 0, 1).0, [Articulation::Tenuto]);
    assert_eq!(marks_on(&imported, 0, 2).0, [Articulation::Marcato]);
    assert_eq!(
        marks_on(&imported, 0, 3).0,
        [Articulation::Accent, Articulation::Staccato]
    );
    // The font name has no spaces, and the alternate marcato is a marcato too.
    assert_eq!(marks_on(&imported, 1, 0).0, [Articulation::Accent]);
    assert_eq!(marks_on(&imported, 1, 1).0, [Articulation::Marcato]);
}

#[test]
fn marks_the_font_decides_the_symbol() {
    let imported = read("articulations");
    // Code point 85 is a fermata in Maestro and a letter in Arial.
    assert_eq!(
        marks_on(&imported, 2, 0).1,
        Some(Fermata {
            shape: FermataShape::Normal,
            placement: None
        })
    );
    assert_eq!(marks_on(&imported, 2, 1), (Vec::new(), None));
}

#[test]
fn marks_articulations_from_smufl_glyphs() {
    let imported = read("articulations");
    // The font is named with a space, as Finale writes it.
    assert_eq!(marks_on(&imported, 3, 0).0, [Articulation::Staccato]);
    assert_eq!(
        marks_on(&imported, 3, 1).1,
        Some(Fermata {
            shape: FermataShape::Long,
            placement: None
        })
    );
}

#[test]
fn marks_a_fermata_on_a_rest_and_a_chord() {
    let imported = read("articulations");
    let below = Some(Fermata {
        shape: FermataShape::Normal,
        placement: Some(Placement::Below),
    });
    let above = Some(Fermata {
        shape: FermataShape::Normal,
        placement: None,
    });
    assert_eq!(marks_on(&imported, 4, 0).1, below);
    assert_eq!(marks_on(&imported, 4, 1).1, above);
    assert_eq!(marks_on(&imported, 4, 2).1, above);
    assert!(matches!(
        imported.score.parts[0].staves[0].measures[4].voices[0].events[2],
        Event::Rest(_)
    ));
    // Two fermatas on one chord: the first stays.
    assert_eq!(marks_on(&imported, 5, 1).1, below);
}

#[test]
fn marks_hidden_marks_and_other_marks_on_rests_are_dropped() {
    let imported = read("articulations");
    // A hidden mark goes, and the visible one stacked with it stays.
    assert_eq!(marks_on(&imported, 5, 0).0, [Articulation::Staccato]);
    // An accent on a rest has nowhere to go.
    assert_eq!(marks_on(&imported, 4, 3), (Vec::new(), None));
}

#[test]
fn marks_an_unknown_glyph_is_dropped() {
    let imported = read("articulations");
    // Maestro 200 is in no row.
    assert_eq!(marks_on(&imported, 2, 2), (Vec::new(), None));
    // A definition naming a font with no record, and an assignment naming no
    // definition.
    assert_eq!(marks_on(&imported, 5, 2), (Vec::new(), None));
    assert_eq!(marks_on(&imported, 5, 3), (Vec::new(), None));
}

/// The directions on one event of the expressions fixture: part, measure,
/// voice and event, all as indices.
fn directions(
    imported: &Imported,
    part: usize,
    measure: usize,
    voice: usize,
    event: usize,
) -> &[Direction] {
    imported.score.parts[part].staves[0].measures[measure].voices[voice].events[event].directions()
}

fn words(text: &str, italic: bool, bold: bool) -> DirectionKind {
    DirectionKind::Words {
        text: text.to_owned(),
        italic,
        bold,
        size: None,
    }
}

fn kinds(directions: &[Direction]) -> Vec<&DirectionKind> {
    directions.iter().map(|direction| &direction.kind).collect()
}

#[test]
fn expressions_the_text_is_found_through_its_text_block() {
    let imported = read("expressions");
    // The definition's text key is 7, the text block it names holds text 3, and
    // text 7 is somebody else's.
    let on_second = directions(&imported, 0, 0, 0, 1);
    assert_eq!(kinds(on_second), [&words("dolce", true, false)]);
}

/// The expressions fixture with a page and a system that set the scale to
/// 0.75, and each `(from, to)` replaced, read.
fn expressions_scaled(replacements: &[(&str, &str)]) -> Imported {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/expressions.enigmaxml");
    let mut xml = fs::read_to_string(path).unwrap().replace(
        "</others>",
        "<pageSpec cmper=\"1\"><percent>100</percent><firstSystem>1</firstSystem></pageSpec>\
         <staffSystemSpec cmper=\"1\"><staffHeight>4608</staffHeight>\
         <ssysPercent>100</ssysPercent></staffSystemSpec></others>",
    );
    for (from, to) in replacements {
        assert!(xml.contains(from), "the fixture has no {from}");
        xml = xml.replace(from, to);
    }
    read_enigma(&xml).unwrap()
}

fn words_size(direction: &Direction) -> Option<u16> {
    match direction.kind {
        DirectionKind::Words { size, .. } => size,
        ref other => panic!("not words: {other:?}"),
    }
}

#[test]
fn expressions_a_scaled_size_prints_at_the_staff_scale() {
    let imported = expressions_scaled(&[]);
    // 12 pt at a scale of 0.75, and 14 pt, in hundredths of a point.
    assert_eq!(words_size(&directions(&imported, 0, 0, 0, 1)[0]), Some(900));
    assert_eq!(
        words_size(&directions(&imported, 1, 0, 0, 0)[0]),
        Some(1050)
    );
    // The digit states no size.
    let on_first = directions(&imported, 0, 0, 0, 0);
    let digit = on_first
        .iter()
        .find(|d| d.kind == words("1", false, false))
        .unwrap();
    assert_eq!(words_size(digit), None);
}

#[test]
fn expressions_a_fixed_size_prints_as_stated() {
    let imported = expressions_scaled(&[("^size(12)^nfx(2)dolce", "^size(12)^nfx(66)dolce")]);
    assert_eq!(
        directions(&imported, 0, 0, 0, 1)[0].kind,
        DirectionKind::Words {
            text: "dolce".to_owned(),
            italic: true,
            bold: false,
            size: Some(1200),
        }
    );
}

#[test]
fn expressions_a_size_outside_one_to_a_hundred_points_is_dropped() {
    let imported = expressions_scaled(&[("^size(12)^nfx(2)dolce", "^size(150)^nfx(66)dolce")]);
    assert_eq!(
        directions(&imported, 0, 0, 0, 1)[0].kind,
        words("dolce", true, false)
    );
}

#[test]
fn expressions_without_a_scale_state_no_size() {
    // The fixture has no page or system, so a scaled size is unknown.
    let imported = read("expressions");
    assert_eq!(words_size(&directions(&imported, 0, 0, 0, 1)[0]), None);
}

/// The expressions fixture with Finale's default expression baselines, 144
/// EVPU above and below the staff, and each `(from, to)` replaced, read.
fn expressions_baselined(replacements: &[(&str, &str)]) -> Imported {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/expressions.enigmaxml");
    let mut xml = fs::read_to_string(path).unwrap().replace(
        "</details>",
        "<baselinesExprAboveStaff cmper1=\"0\" cmper2=\"0\"><basedisp>144</basedisp>\
         </baselinesExprAboveStaff>\
         <baselinesExprBelowStaff cmper1=\"0\" cmper2=\"0\"><basedisp>-144</basedisp>\
         </baselinesExprBelowStaff></details>",
    );
    for (from, to) in replacements {
        assert!(xml.contains(from), "the fixture has no {from}");
        xml = xml.replace(from, to);
    }
    read_enigma(&xml).unwrap()
}

/// The side of the fixture's "mf" (a dynamic below the staff or its entry)
/// when it is raised by `vertical` EVPU.
fn mf_side(vertical: i32) -> Option<Placement> {
    let imported = expressions_baselined(&[(
        "<textExprID>2</textExprID>",
        &format!("<textExprID>2</textExprID><vertOff>{vertical}</vertOff>"),
    )]);
    let mf = &directions(&imported, 0, 0, 0, 0)[0];
    assert_eq!(mf.kind, DirectionKind::Dynamic("mf".to_owned()));
    mf.placement
}

#[test]
fn expressions_a_dynamic_raised_over_the_top_line_is_above() {
    // Below the staff its baseline is 192 under the top line.
    assert_eq!(mf_side(300), Some(Placement::Above));
    assert_eq!(mf_side(192), Some(Placement::Above));
}

#[test]
fn expressions_a_dynamic_under_the_bottom_line_is_below() {
    assert_eq!(mf_side(30), Some(Placement::Below));
}

#[test]
fn expressions_a_dynamic_inside_the_staff_keeps_its_side() {
    assert_eq!(mf_side(150), Some(Placement::Below));
}

#[test]
fn expressions_text_lowered_under_the_bottom_line_is_below() {
    // "dolce" is aboveStaffOrEntry, so its baseline is 96 above the top line.
    let imported = expressions_baselined(&[(
        "<horzEduOff>1536</horzEduOff>",
        "<horzEduOff>1536</horzEduOff><vertOff>-300</vertOff>",
    )]);
    let dolce = &directions(&imported, 0, 0, 0, 1)[0];
    assert_eq!(dolce.kind, words("dolce", true, false));
    assert_eq!(dolce.placement, Some(Placement::Below));
}

/// The "mf" raised by 300 EVPU, which the staff baseline alone puts above the
/// staff, aligned to the first entry, whose note is `degree` steps from middle
/// C. The entry's own offset is -300 EVPU.
fn mf_on_entry(degree: i32) -> Option<Placement> {
    let entry = "<entry entnum=\"1\" prev=\"0\" next=\"2\">\n      <dura>1024</dura>\n      \
                 <numNotes>1</numNotes>\n      <isNote/>\n      <note id=\"1\">\n        \
                 <harmLev>0</harmLev>";
    let imported = expressions_baselined(&[
        (
            "<textExprID>2</textExprID>",
            "<textExprID>2</textExprID><vertOff>300</vertOff>",
        ),
        (
            "<vertMeasExprAlign>belowStaffOrEntry</vertMeasExprAlign>",
            "<vertMeasExprAlign>belowStaffOrEntry</vertMeasExprAlign>\
             <horzMeasExprAlign>leftOfPrimaryNotehead</horzMeasExprAlign>\
             <yAdjustEntry>-300</yAdjustEntry>",
        ),
        (
            entry,
            &entry.replace(
                "<harmLev>0</harmLev>",
                &format!("<harmLev>{degree}</harmLev>"),
            ),
        ),
    ]);
    directions(&imported, 0, 0, 0, 0)[0].placement
}

#[test]
fn expressions_a_dynamic_under_a_low_entry_is_set_from_the_entry() {
    // Middle C has its stem up and ends 132 EVPU under the top line, not
    // below the baseline at 192, so the staff baseline decides.
    assert_eq!(mf_on_entry(0), Some(Placement::Above));
    // Three spaces lower, the stem's tail passes the baseline and the
    // dynamic is set 300 EVPU under it, which the raise does not undo.
    assert_eq!(mf_on_entry(-6), Some(Placement::Below));
}

#[test]
fn expressions_a_music_font_dynamic_reads_as_its_letters() {
    let imported = read("expressions");
    let on_first = directions(&imported, 0, 0, 0, 0);
    assert_eq!(on_first[0].kind, DirectionKind::Dynamic("mf".to_owned()));
    assert_eq!(on_first[0].placement, Some(Placement::Below));

    // The words come before the letters, and the category's side applies
    // because the definition asks for it, whatever the definition's own says.
    let on_third = directions(&imported, 0, 0, 0, 2);
    assert_eq!(
        kinds(on_third),
        [&DirectionKind::Dynamic("subito p".to_owned())]
    );
    assert_eq!(on_third[0].placement, Some(Placement::Below));

    // A dynamics text with no dynamic glyph is words.
    assert!(
        on_first
            .iter()
            .any(|d| d.kind == words("swing 's", false, false))
    );
}

#[test]
fn expressions_text_keeps_italic_and_bold() {
    let imported = read("expressions");
    assert_eq!(
        directions(&imported, 0, 0, 0, 1)[0].kind,
        words("dolce", true, false)
    );
    assert_eq!(
        directions(&imported, 1, 0, 0, 0)[0].kind,
        words("Presto", false, true)
    );
    assert_eq!(
        directions(&imported, 1, 0, 0, 0)[0].placement,
        Some(Placement::Above)
    );
}

#[test]
fn expressions_a_measure_position_lands_on_the_event_with_its_offset() {
    let imported = read("expressions");
    // 1536 EDU is a quarter and a half into the bar: the second quarter, an
    // eighth after its onset.
    assert_eq!(
        directions(&imported, 0, 0, 0, 1)[0].offset,
        Beats::new(1, 8)
    );
    assert_eq!(
        directions(&imported, 0, 0, 0, 2)[0].offset,
        Beats::new(0, 1)
    );

    // A measure with no frame has its full-measure rest to take everything.
    assert_eq!(
        directions(&imported, 0, 1, 0, 0)[0].offset,
        Beats::new(1, 2)
    );

    // Staff -1 is the first staff and -2 the last, and layer 2 is voice 2.
    assert!(
        directions(&imported, 0, 0, 0, 0)
            .iter()
            .any(|d| d.kind == words("Allegro", false, false))
    );
    assert_eq!(
        kinds(directions(&imported, 1, 0, 0, 0)),
        [&words("Presto", false, true)]
    );
    assert_eq!(
        imported.score.parts[0].staves[0].measures[0].voices[1].number,
        2
    );
    assert_eq!(
        kinds(directions(&imported, 0, 0, 1, 0)),
        [&words("dolce", true, false)]
    );
    // A layer the measure lacks falls back to voice 1.
    assert_eq!(
        kinds(directions(&imported, 0, 2, 0, 0)),
        [&words("dolce", true, false)]
    );
}

#[test]
fn expressions_a_tempo_mark_reads_words_and_metronome() {
    let imported = read("expressions");
    let on_first = directions(&imported, 0, 0, 0, 0);
    let kinds = kinds(on_first);
    assert!(kinds.contains(&&words("Allegro", false, false)));
    // The metronome stays with its words: the same event, placement and offset.
    let metronome = DirectionKind::Metronome {
        beat: NoteValue::Quarter,
        dots: 0,
        per_minute: "96".to_owned(),
        parentheses: true,
    };
    let commodo = on_first
        .iter()
        .position(|d| d.kind == words("Commodo", false, false))
        .unwrap();
    let rate = on_first.iter().position(|d| d.kind == metronome).unwrap();
    assert_eq!(on_first[commodo].placement, on_first[rate].placement);
    assert_eq!(on_first[commodo].offset, on_first[rate].offset);
    assert_eq!(
        on_first
            .iter()
            .filter(|d| matches!(d.kind, DirectionKind::Metronome { .. }))
            .count(),
        1
    );
    // A single digit in the technique category is words too.
    assert!(kinds.contains(&&words("1", false, false)));
}

#[test]
fn expressions_an_empty_text_is_dropped() {
    let imported = read("expressions");
    // The first event holds exactly the six that have text: the dynamic, the
    // two tempo marks (the third, a lone no-break space, is gone; one of the
    // two is words and a metronome), the dynamics words and the digit. The
    // dynamics text of a lone music-font space adds nothing.
    assert_eq!(directions(&imported, 0, 0, 0, 0).len(), 6);
}

#[test]
fn expressions_hidden_and_part_only_are_dropped() {
    let imported = read("expressions");
    // The scoreOnly one stays on the fourth quarter; the hidden and part-only
    // ones, on the first, do not.
    assert_eq!(
        kinds(directions(&imported, 0, 0, 0, 3)),
        [&words("dolce", true, false)]
    );
    // The rehearsal mark's only character is in a music font, so nothing of
    // it is left on the first event.
    assert!(
        !directions(&imported, 0, 0, 0, 0)
            .iter()
            .any(|d| matches!(d.kind, DirectionKind::Rehearsal { .. }))
    );
    // A grace assignment, an unlisted staff, a missing text block and a shape
    // expression all leave the third measure with its one direction.
    let third = &imported.score.parts[0].staves[0].measures[2];
    let count: usize = third
        .voices
        .iter()
        .flat_map(|v| &v.events)
        .map(|e| e.directions().len())
        .sum();
    assert_eq!(count, 1);
}

fn rehearsal(text: &str, enclosure: Enclosure) -> DirectionKind {
    DirectionKind::Rehearsal {
        text: text.to_owned(),
        enclosure,
    }
}

#[test]
fn rehearsal_marks_print_their_sequence() {
    let imported = read("rehearsal");
    let on = |measure| kinds(directions(&imported, 0, measure, 0, 0));
    let boxed = |text| rehearsal(text, Enclosure::Rectangle);
    // A, then the hidden one takes B and is not shown, the next shows C.
    assert_eq!(on(0), [&boxed("A")]);
    assert!(on(1).is_empty());
    assert_eq!(on(2), [&boxed("C")]);
    // The copy on the second staff shares the value of the first.
    assert_eq!(on(3), [&boxed("D")]);
    assert_eq!(kinds(directions(&imported, 1, 3, 0, 0)), [&boxed("D")]);
    // A part-only mark does not advance the sequence.
    assert!(on(4).is_empty());
    assert_eq!(on(5), [&boxed("E")]);
    // Each definition counts on its own.
    assert_eq!(
        kinds(directions(&imported, 1, 0, 0, 0)),
        [&rehearsal("1", Enclosure::Circle)]
    );
    assert_eq!(
        kinds(directions(&imported, 1, 2, 0, 0)),
        [&rehearsal("2", Enclosure::Circle)]
    );
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn rehearsal_marks_take_their_enclosure() {
    let imported = read("rehearsal");
    let enclosure = |part, measure| match &directions(&imported, part, measure, 0, 0)[0].kind {
        DirectionKind::Rehearsal { enclosure, .. } => *enclosure,
        other => panic!("not a rehearsal mark: {other:?}"),
    };
    // `sides` 1 is a rectangle and 2 an ellipse; a definition without
    // `newEnclosure` (and without a frame character) has none.
    assert_eq!(enclosure(0, 0), Enclosure::Rectangle);
    assert_eq!(enclosure(1, 0), Enclosure::Circle);
    assert_eq!(enclosure(1, 1), Enclosure::None);
}

#[test]
fn rehearsal_mark_frame_character_is_a_box() {
    let imported = read("rehearsal");
    // `~` of Finale Copyist Text is the frame, not text; its definition names
    // an enclosure record but has no `newEnclosure`.
    assert_eq!(
        kinds(directions(&imported, 1, 4, 0, 0)),
        [
            &rehearsal("5", Enclosure::None),
            &rehearsal("A", Enclosure::Rectangle)
        ]
    );
}

#[test]
fn rehearsal_marks_by_measure_number_print_it() {
    let imported = read("rehearsal");
    assert_eq!(
        kinds(directions(&imported, 1, 1, 0, 0)),
        [&rehearsal("2", Enclosure::None)]
    );
    assert!(kinds(directions(&imported, 1, 4, 0, 0)).contains(&&rehearsal("5", Enclosure::None)));
}

#[test]
fn rehearsal_mark_with_literal_text_keeps_it() {
    let imported = read("rehearsal");
    assert_eq!(
        kinds(directions(&imported, 1, 5, 0, 0)),
        [&rehearsal("Intro", Enclosure::None)]
    );
}

#[test]
fn rehearsal_marks_show_on_each_listed_staff() {
    let imported = read("rehearsal");
    for part in [0, 1] {
        assert_eq!(
            kinds(directions(&imported, part, 3, 0, 0)),
            [&rehearsal("D", Enclosure::Rectangle)]
        );
    }
}

/// Where a chord of the shapes fixture's first staff sits: measure number,
/// voice number and event.
type ChordPlace = (u32, u8, usize);

fn chord_place(imported: &Imported, id: Id) -> ChordPlace {
    for measure in &imported.score.parts[0].staves[0].measures {
        for voice in &measure.voices {
            for (event, found) in voice.events.iter().enumerate() {
                if matches!(found, Event::Chord(chord) if chord.id == id) {
                    return (measure.number, voice.number, event);
                }
            }
        }
    }
    panic!("no chord has id {id:?}");
}

/// Every slur of the first part as (from, to, placement), in order.
fn slurs(imported: &Imported) -> Vec<(ChordPlace, ChordPlace, Option<Placement>)> {
    imported.score.parts[0]
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Slur)
        .map(|spanner| {
            (
                chord_place(imported, spanner.from),
                chord_place(imported, spanner.to),
                spanner.placement,
            )
        })
        .collect()
}

#[test]
fn shapes_a_slur_joins_its_chords() {
    let imported = read("shapes");
    let slurs = slurs(&imported);
    // A slurAuto across the barline has no side; a shape with no type is a
    // slur curving down.
    assert!(slurs.contains(&((1, 1, 3), (2, 1, 0), None)));
    assert!(slurs.contains(&((1, 1, 0), (1, 1, 1), Some(Placement::Below))));
    assert!(slurs.contains(&((1, 1, 1), (1, 1, 2), Some(Placement::Above))));
    assert!(slurs.contains(&((2, 1, 0), (2, 1, 2), Some(Placement::Above))));
    // Only the dashSlurUp shape is drawn in dashes.
    let dashed: Vec<_> = imported.score.parts[0]
        .spanners
        .iter()
        .filter(|spanner| spanner.dashed)
        .map(|spanner| chord_place(&imported, spanner.from))
        .collect();
    assert_eq!(dashed, [(2, 1, 0)]);
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn shapes_a_slur_on_a_grace_a_rest_or_two_staves_is_dropped() {
    let imported = read("shapes");
    // Four slurs are read; the ones ending on a grace, on a rest, on another
    // staff or on no entry are not.
    assert_eq!(slurs(&imported).len(), 4);
    assert!(imported.score.parts[1].spanners.is_empty());
    assert!(otofu_document::lint(&imported.score).is_empty());
}

/// The hairpin directions of an event of the shapes fixture's first staff.
fn hairpins(imported: &Imported, measure: usize, event: usize) -> Vec<(&DirectionKind, Beats)> {
    directions(imported, 0, measure, 0, event)
        .iter()
        .filter(|direction| {
            matches!(
                direction.kind,
                DirectionKind::HairpinStart { .. } | DirectionKind::HairpinStop { .. }
            )
        })
        .map(|direction| (&direction.kind, direction.offset))
        .collect()
}

fn start(number: u8, shape: Hairpin) -> DirectionKind {
    DirectionKind::HairpinStart { number, shape }
}

#[test]
fn shapes_overlapping_hairpins_get_their_own_numbers() {
    let imported = read("shapes");
    let none = Beats::from_integer(0);
    // A crescendo opens at the start of the first bar. A second one opens
    // inside it and takes number 2; the hidden hairpin took none.
    assert_eq!(
        hairpins(&imported, 0, 0),
        [
            (&start(1, Hairpin::Crescendo), none),
            (&start(2, Hairpin::Crescendo), Beats::new(1, 8)),
        ]
    );
    assert_eq!(
        hairpins(&imported, 0, 3),
        [(&DirectionKind::HairpinStop { number: 2 }, none)]
    );
    assert_eq!(
        hairpins(&imported, 1, 1),
        [(&DirectionKind::HairpinStop { number: 1 }, none)]
    );
    // Once both have closed the next one is number 1 again.
    assert_eq!(
        hairpins(&imported, 2, 0),
        [(&start(1, Hairpin::Crescendo), none)]
    );
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn shapes_a_hairpin_opens_where_the_last_one_closes() {
    let imported = read("shapes");
    // A crescendo runs into a diminuendo on the same rest. The diminuendo
    // reuses the number and the stop comes before the start.
    assert_eq!(
        hairpins(&imported, 3, 0),
        [
            (&DirectionKind::HairpinStop { number: 1 }, Beats::new(1, 2)),
            (&start(1, Hairpin::Diminuendo), Beats::new(1, 2)),
            (&DirectionKind::HairpinStop { number: 1 }, Beats::new(3, 4)),
        ]
    );
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn shapes_a_measure_anchored_hairpin_lands_on_events() {
    let imported = read("shapes");
    // Position 512 in a bar of quarters is the eighth after the first one.
    let first = hairpins(&imported, 0, 0);
    assert_eq!(first[1].1, Beats::new(1, 8));
    // The fourth bar has no frame: its full-measure rest takes the end, half
    // a whole note in.
    let rest = &imported.score.parts[0].staves[0].measures[3].voices[0].events;
    assert_eq!(rest.len(), 1);
    assert!(matches!(&rest[0], Event::Rest(rest) if rest.duration == Duration::Measure));
    assert_eq!(hairpins(&imported, 3, 0)[0].1, Beats::new(1, 2));
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn shapes_hidden_and_other_shapes_are_not_hairpins() {
    let imported = read("shapes");
    // The staff holds the four hairpins that are read and none of the hidden
    // crescendo, the octave line, the smart line or the two-staff hairpin.
    let count = imported.score.parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .flat_map(|event| event.directions())
        .filter(|direction| matches!(direction.kind, DirectionKind::HairpinStart { .. }))
        .count();
    assert_eq!(count, 4);
    // The hidden slur is not one of the four.
    assert_eq!(slurs(&imported).len(), 4);
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn shapes_a_hairpin_no_measure_mark_names_is_not_read() {
    let imported = read("shapes");
    // The second bar holds a diminuendo from the third to the fourth beat
    // that no measure mark names: Finale does not draw it.
    for event in 0..imported.score.parts[0].staves[0].measures[1].voices[0]
        .events
        .len()
    {
        assert!(
            !hairpins(&imported, 1, event)
                .iter()
                .any(|(kind, _)| matches!(
                    kind,
                    DirectionKind::HairpinStart {
                        shape: Hairpin::Diminuendo,
                        ..
                    }
                )),
            "event {event}"
        );
    }
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn shapes_a_hairpin_adjusted_above_the_staff_is_placed_above() {
    let imported = read("shapes");
    // The crescendo over the third and fourth bars has both ends 40 EVPU
    // above the top line; its stop follows the side its start opened on.
    let start = &directions(&imported, 0, 2, 0, 0)[0];
    assert_eq!(start.kind, self::start(1, Hairpin::Crescendo));
    assert_eq!(start.placement, Some(Placement::Above));
    let stop = &directions(&imported, 0, 3, 0, 0)[0];
    assert_eq!(stop.kind, DirectionKind::HairpinStop { number: 1 });
    assert_eq!(stop.placement, Some(Placement::Above));
}

#[test]
fn shapes_a_hairpin_adjusted_under_the_staff_is_placed_below() {
    let imported = read("shapes");
    // The diminuendo in the last bar has both ends 140 EVPU under the top
    // line, under the bottom line of a 5-line staff of 24-EVPU spaces.
    let on_rest = directions(&imported, 0, 3, 0, 0);
    let diminuendo = on_rest
        .iter()
        .find(|direction| matches!(direction.kind, DirectionKind::HairpinStart { .. }))
        .unwrap();
    assert_eq!(diminuendo.placement, Some(Placement::Below));
}

#[test]
fn shapes_a_hairpin_with_ends_inside_the_staff_has_no_placement() {
    let imported = read("shapes");
    // The crescendo inside the first one has both ends two spaces under the
    // top line, between the lines: the engraver picks the side.
    let nested = directions(&imported, 0, 0, 0, 0)
        .iter()
        .find(|direction| direction.kind == start(2, Hairpin::Crescendo))
        .unwrap();
    assert_eq!(nested.placement, None);
}

/// The directions on an event of the lines fixture's first voice: part,
/// measure and event as indices. Staff 1 is part 0 and staff 2 part 1.
fn line_events(imported: &Imported, part: usize, measure: usize, event: usize) -> &[Direction] {
    directions(imported, part, measure, 0, event)
}

#[test]
fn lines_dashed_text_reads_words_then_dashes() {
    let imported = read("lines");
    // The line starts an eighth after the second quarter and stops on the
    // fourth. Its words sit directly before it, at the same offset and on the
    // same side, which is how the engraver finds the words a line extends.
    let start = line_events(&imported, 0, 0, 1);
    assert_eq!(
        kinds(start),
        [
            &words("rit.", true, false),
            &DirectionKind::DashesStart { number: 1 }
        ]
    );
    for direction in start {
        assert_eq!(direction.offset, Beats::new(1, 8));
        assert_eq!(direction.placement, Some(Placement::Above));
        assert_eq!(direction.shift, 0);
        assert_eq!(direction.align, None);
        assert_eq!(direction.source_height, None);
    }
    let stop = line_events(&imported, 0, 0, 3);
    assert_eq!(kinds(stop), [&DirectionKind::DashesStop { number: 1 }]);
    assert_eq!(stop[0].offset, Beats::from_integer(0));
    assert_eq!(stop[0].placement, Some(Placement::Above));
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn lines_dashes_without_text_have_no_words() {
    let imported = read("lines");
    assert_eq!(
        kinds(line_events(&imported, 0, 1, 0)),
        [&DirectionKind::DashesStart { number: 1 }]
    );
    assert_eq!(
        kinds(line_events(&imported, 0, 1, 2)),
        [&DirectionKind::DashesStop { number: 1 }]
    );
}

#[test]
fn lines_space_line_reads_words_alone() {
    let imported = read("lines");
    // The line is a run of spaces: it draws nothing, so no line follows the
    // words, and its end leaves no mark.
    assert_eq!(
        kinds(line_events(&imported, 0, 1, 3)),
        [&words("let ring", false, false)]
    );
    assert!(line_events(&imported, 0, 2, 0).is_empty());
}

#[test]
fn lines_text_drops_music_glyphs_and_a_dangling_parenthesis() {
    let imported = read("lines");
    // The text ends in a text-font " (" and a music-font run that holds the
    // glyph and the closing parenthesis. The dashed line has a hook at its end,
    // so it is a bracket.
    assert_eq!(
        kinds(line_events(&imported, 0, 2, 1)),
        [
            &words("Natural Harmonic", false, false),
            &DirectionKind::BracketStart {
                number: 1,
                end: LineEnd::None,
                dashed: true,
            }
        ]
    );
    assert_eq!(
        kinds(line_events(&imported, 0, 3, 1)),
        [&DirectionKind::BracketStop {
            number: 1,
            end: LineEnd::Down
        }]
    );
}

#[test]
fn lines_zero_width_line_with_text_reads_words_alone() {
    let imported = read("lines");
    // The style has only a centre text and no line parameters.
    assert_eq!(
        kinds(line_events(&imported, 0, 3, 3)),
        [&words("Fine", false, true)]
    );
}

#[test]
fn lines_zero_width_line_without_text_is_skipped() {
    let imported = read("lines");
    assert!(line_events(&imported, 0, 2, 2).is_empty());
    assert!(line_events(&imported, 0, 2, 3).is_empty());
}

#[test]
fn lines_text_with_nothing_left_is_skipped() {
    let imported = read("lines");
    // The only text is a music-font character, which is dropped.
    assert!(line_events(&imported, 0, 0, 0).is_empty());
}

#[test]
fn lines_placement_follows_end_heights() {
    let imported = read("lines");
    let side = |measure, event| line_events(&imported, 0, measure, event)[0].placement;
    // Both ends at or above the top line, both below the bottom line, one of
    // each, and no adjustment at all, which is the top line.
    assert_eq!(side(0, 1), Some(Placement::Above));
    assert_eq!(side(1, 0), Some(Placement::Below));
    assert_eq!(side(1, 3), None);
    assert_eq!(side(2, 1), Some(Placement::Above));
}

#[test]
fn lines_entry_attached_end_lands_on_its_entry() {
    let imported = read("lines");
    let start = line_events(&imported, 1, 0, 0);
    assert_eq!(
        kinds(start),
        [
            &words("rit.", true, false),
            &DirectionKind::DashesStart { number: 1 }
        ]
    );
    let stop = line_events(&imported, 1, 0, 2);
    assert_eq!(kinds(stop), [&DirectionKind::DashesStop { number: 1 }]);
    // An entry has no height adjustment to read a side from.
    for direction in start.iter().chain(stop) {
        assert_eq!(direction.offset, Beats::from_integer(0));
        assert_eq!(direction.placement, None);
    }
}

#[test]
fn lines_without_a_measure_mark_on_their_start_measure_are_skipped() {
    let imported = read("lines");
    // A dashed line on the second staff, from the second quarter of the third
    // bar to the fourth quarter of the fourth, that no measure mark names.
    assert!(line_events(&imported, 1, 2, 1).is_empty());
    assert!(line_events(&imported, 1, 3, 3).is_empty());
}

#[test]
fn lines_hidden_cross_staff_and_backwards_are_skipped() {
    let imported = read("lines");
    // Hidden: starts on the first event of the third bar.
    assert!(line_events(&imported, 0, 2, 0).is_empty());
    // Across two staves: starts on the third quarter of the first bar and
    // ends on the second staff's second bar.
    assert!(line_events(&imported, 0, 0, 2).is_empty());
    assert!(line_events(&imported, 1, 1, 0).is_empty());
    // Backwards: starts on the last quarter of the third bar and ends in the
    // second bar.
    assert!(line_events(&imported, 0, 2, 3).is_empty());
    assert!(line_events(&imported, 0, 1, 1).is_empty());
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn lines_overlapping_dashes_take_two_numbers() {
    // Without its hook the harmonic line is dashes like the one it overlaps.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lines.enigmaxml");
    let hook = "<lineCapEndHookLength>-640</lineCapEndHookLength>";
    let xml = fs::read_to_string(path).unwrap();
    assert!(xml.contains(hook));
    let imported = read_enigma(&xml.replace(hook, "")).unwrap();
    // The line of the harmonic words is still open when a second one starts.
    assert_eq!(
        kinds(line_events(&imported, 0, 3, 0)),
        [&DirectionKind::DashesStart { number: 2 }]
    );
    assert_eq!(
        kinds(line_events(&imported, 0, 3, 1)),
        [&DirectionKind::DashesStop { number: 1 }]
    );
    assert_eq!(
        kinds(line_events(&imported, 0, 3, 2)),
        [&DirectionKind::DashesStop { number: 2 }]
    );
}

#[test]
fn lines_solid_text_reads_words_then_bracket() {
    let imported = read("lines");
    // The line is a solid one with a hook down at its end only.
    let start = line_events(&imported, 1, 2, 0);
    assert_eq!(
        kinds(start),
        [
            &words("CII", false, false),
            &DirectionKind::BracketStart {
                number: 1,
                end: LineEnd::None,
                dashed: false,
            }
        ]
    );
    for direction in start {
        assert_eq!(direction.offset, Beats::from_integer(0));
        assert_eq!(direction.placement, Some(Placement::Above));
        assert_eq!(direction.shift, 0);
        assert_eq!(direction.align, None);
        assert_eq!(direction.source_height, None);
    }
    assert_eq!(
        kinds(line_events(&imported, 1, 2, 2)),
        [&DirectionKind::BracketStop {
            number: 1,
            end: LineEnd::Down
        }]
    );
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn lines_hook_sign_gives_the_turn() {
    let imported = read("lines");
    // A positive hook length turns the end up.
    assert_eq!(
        kinds(line_events(&imported, 1, 2, 3)),
        [
            &words("IV", false, false),
            &DirectionKind::BracketStart {
                number: 1,
                end: LineEnd::None,
                dashed: false,
            }
        ]
    );
    assert_eq!(
        kinds(line_events(&imported, 1, 3, 0)),
        [&DirectionKind::BracketStop {
            number: 1,
            end: LineEnd::Up
        }]
    );
}

#[test]
fn lines_arrowhead_reads_as_a_plain_end() {
    let imported = read("lines");
    // The arrowhead at the start leaves a plain start; the hook at the end stays.
    assert_eq!(
        kinds(line_events(&imported, 1, 3, 1)),
        [
            &words("4", false, false),
            &DirectionKind::BracketStart {
                number: 1,
                end: LineEnd::None,
                dashed: false,
            }
        ]
    );
    assert_eq!(
        kinds(line_events(&imported, 1, 3, 2)),
        [&DirectionKind::BracketStop {
            number: 1,
            end: LineEnd::Down
        }]
    );
}

#[test]
fn lines_textless_solid_line_reads_a_bare_bracket() {
    let imported = read("lines");
    assert_eq!(
        kinds(line_events(&imported, 1, 1, 1)),
        [&DirectionKind::BracketStart {
            number: 1,
            end: LineEnd::None,
            dashed: false,
        }]
    );
    assert_eq!(
        kinds(line_events(&imported, 1, 1, 3)),
        [&DirectionKind::BracketStop {
            number: 1,
            end: LineEnd::None
        }]
    );
}

#[test]
fn lines_textless_arrow_line_is_skipped() {
    let imported = read("lines");
    // Starts on the last quarter of the first bar and ends on the third
    // quarter of the second; neither end gets a mark.
    assert!(line_events(&imported, 1, 0, 3).is_empty());
    assert!(line_events(&imported, 1, 1, 2).is_empty());
}

/// The directions on an event of the pedal fixture's one staff, by measure and
/// event.
fn pedal_events(imported: &Imported, measure: usize, event: usize) -> &[Direction] {
    directions(imported, 0, measure, 0, event)
}

#[test]
fn pedal_line_reads_down_and_up() {
    let imported = read("pedal");
    // A line of spaces draws nothing, so the pedal goes down as Ped. and the
    // right text's release is what brings it up. Both ends hang under the staff.
    let down = pedal_events(&imported, 0, 0);
    assert_eq!(kinds(down), [&DirectionKind::PedalDown { line: false }]);
    assert_eq!(down[0].offset, Beats::from_integer(0));
    assert_eq!(down[0].placement, Some(Placement::Below));
    let up = pedal_events(&imported, 0, 3);
    assert_eq!(kinds(up), [&DirectionKind::PedalUp]);
    assert_eq!(up[0].offset, Beats::from_integer(0));
    assert_eq!(up[0].placement, Some(Placement::Below));
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn pedal_solid_line_asks_for_the_line() {
    let imported = read("pedal");
    assert_eq!(
        kinds(pedal_events(&imported, 1, 0)),
        [&DirectionKind::PedalDown { line: true }]
    );
    assert_eq!(
        kinds(pedal_events(&imported, 1, 2)),
        [&DirectionKind::PedalUp]
    );
}

#[test]
fn pedal_line_without_release_puts_the_pedal_down_only() {
    let imported = read("pedal");
    assert_eq!(
        kinds(pedal_events(&imported, 2, 1)),
        [&DirectionKind::PedalDown { line: false }]
    );
    assert!(pedal_events(&imported, 2, 3).is_empty());
}

#[test]
fn pedal_articulations_read_on_chords_and_rests() {
    let imported = read("pedal");
    let chord = pedal_events(&imported, 3, 0);
    assert_eq!(kinds(chord), [&DirectionKind::PedalDown { line: false }]);
    assert_eq!(chord[0].placement, None);
    assert_eq!(chord[0].offset, Beats::from_integer(0));
    let events = &imported.score.parts[0].staves[0].measures[3].voices[0].events;
    assert!(
        matches!(&events[1], Event::Rest(rest) if kinds(&rest.directions) == [&DirectionKind::PedalUp])
    );
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn pedal_hidden_articulation_is_dropped() {
    let imported = read("pedal");
    assert!(pedal_events(&imported, 3, 2).is_empty());
    assert!(pedal_events(&imported, 3, 3).is_empty());
}

/// The chord at `event` of voice `voice` of a measure on the octave fixture's
/// staff `part` (staff 1 is part 0, staff 2 part 1).
fn octave_chord(
    imported: &Imported,
    part: usize,
    measure: usize,
    voice: usize,
    event: usize,
) -> &Chord {
    chord(&imported.score.parts[part].staves[0].measures[measure].voices[voice].events[event])
}

fn octave_pitch(
    imported: &Imported,
    part: usize,
    measure: usize,
    voice: usize,
    event: usize,
) -> Pitch {
    octave_chord(imported, part, measure, voice, event).notes[0]
        .pitch()
        .unwrap()
}

#[test]
fn octave_line_spans_the_chords_it_covers() {
    let imported = read("octave");
    // The hidden line and the line across two staves leave one.
    let spanners = &imported.score.parts[0].spanners;
    assert_eq!(spanners.len(), 1);
    assert_eq!(spanners[0].kind, SpannerKind::OctaveLine { octaves: 1 });
    // It starts between the second and third beats of bar 1 and ends on the
    // third beat of bar 2, so the first chord at or after the start is the
    // third beat and the last one at or before the end is the third beat.
    assert_eq!(spanners[0].from, octave_chord(&imported, 0, 0, 0, 2).id);
    assert_eq!(spanners[0].to, octave_chord(&imported, 0, 1, 0, 2).id);
    assert_eq!(spanners[0].placement, None);
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn octave_down_line_has_minus_one() {
    let imported = read("octave");
    let spanners = &imported.score.parts[1].spanners;
    assert_eq!(spanners[0].kind, SpannerKind::OctaveLine { octaves: -1 });
    // Both ends are in the lowest voice, where the upper voice also has a
    // chord at the end.
    assert_eq!(spanners[0].from, octave_chord(&imported, 1, 0, 0, 1).id);
    assert_eq!(spanners[0].to, octave_chord(&imported, 1, 0, 0, 2).id);
    assert_eq!(spanners.len(), 2);
    assert_eq!(spanners[1].kind, SpannerKind::OctaveLine { octaves: 2 });
}

#[test]
fn octave_notes_read_at_sounding_pitch() {
    let imported = read("octave");
    // Stored pitches are the displayed ones; the model holds what sounds.
    let displayed = octave_pitch(&imported, 0, 2, 0, 0);
    let up = Pitch::new(displayed.step, 0, displayed.octave + 1);
    let at = |measure, event| octave_pitch(&imported, 0, measure, 0, event);
    assert_eq!([at(0, 0), at(0, 1)], [displayed; 2]);
    assert_eq!([at(0, 2), at(0, 3)], [up; 2]);
    assert_eq!([at(1, 0), at(1, 1), at(1, 2)], [up; 3]);
    assert_eq!(at(1, 3), displayed);

    // The grace of a covered chord moves with it.
    let graces = &octave_chord(&imported, 0, 1, 0, 0).graces;
    assert_eq!(graces[0].notes[0].pitch(), Some(up));

    // Both voices of the lower staff move down, where they are covered.
    let lower = octave_pitch(&imported, 1, 0, 0, 0);
    let down = |pitch: Pitch| Pitch::new(pitch.step, 0, pitch.octave - 1);
    let at = |voice, event| octave_pitch(&imported, 1, 0, voice, event);
    assert_eq!([at(0, 0), at(0, 3)], [lower; 2]);
    assert_eq!([at(0, 1), at(0, 2)], [down(lower); 2]);
    let second = at(1, 0);
    assert_eq!(at(1, 1), down(second));
    assert_ne!(second, lower);

    // The line of two octaves moves two.
    let at = |event| octave_pitch(&imported, 1, 1, 0, event);
    assert_eq!(at(0), Pitch::new(lower.step, 0, lower.octave + 2));
    assert_eq!(at(1), at(0));
    assert_eq!(at(2), lower);
}

#[test]
fn octave_hidden_and_cross_staff_are_skipped() {
    let imported = read("octave");
    // The hidden line covers bar 3 and the other joins staves in bar 4: both
    // leave their notes where they are.
    let displayed = octave_pitch(&imported, 0, 2, 0, 0);
    for (measure, event) in [(2, 0), (2, 1), (2, 2), (3, 0), (3, 1), (3, 3)] {
        assert_eq!(octave_pitch(&imported, 0, measure, 0, event), displayed);
    }
}

/// The lyrics of an event of the lyrics fixture's one staff.
fn lyrics_on(imported: &Imported, measure: usize, event: usize) -> Vec<Lyric> {
    match &imported.score.parts[0].staves[0].measures[measure].voices[0].events[event] {
        Event::Chord(chord) => chord.lyrics.clone(),
        Event::Rest(_) => Vec::new(),
    }
}

#[test]
fn lyrics_syllables_land_on_their_entries_with_syllabic() {
    let imported = read("lyrics");
    // (text, syllabic) of verse 1 on each quarter of the first two bars.
    let verse = |measure, event| {
        let lyrics = lyrics_on(&imported, measure, event);
        let first = &lyrics[0];
        assert_eq!(first.number, 1);
        (first.text.clone(), first.syllabic)
    };
    let sung: Vec<_> = (0..8).map(|n| verse(n / 4, n % 4)).collect();
    assert_eq!(
        sung,
        [
            ("All".to_owned(), Syllabic::Single),
            ("day,".to_owned(), Syllabic::Single),
            ("an".to_owned(), Syllabic::Begin),
            ("gels".to_owned(), Syllabic::End),
            ("a".to_owned(), Syllabic::Begin),
            ("ve".to_owned(), Syllabic::Middle),
            ("ri".to_owned(), Syllabic::End),
            ("sing".to_owned(), Syllabic::Single),
        ]
    );
    // The underscore separates in verse 2, and the no-break space joins two
    // words under one note.
    let second: Vec<_> = (0..3)
        .map(|n| lyrics_on(&imported, 0, n)[1].text.clone())
        .collect();
    assert_eq!(second, ["fa", "la\u{A0}la", "hey"]);
    // A syllable past the end of the text and a lyric on a rest are dropped.
    assert_eq!(lyrics_on(&imported, 1, 3).len(), 1);
    assert!(matches!(
        imported.score.parts[0].staves[0].measures[2].voices[0].events[0],
        Event::Rest(_)
    ));
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn lyrics_two_verses() {
    let imported = read("lyrics");
    let on_first = lyrics_on(&imported, 0, 0);
    assert_eq!(
        on_first
            .iter()
            .map(|lyric| (lyric.number, lyric.text.as_str()))
            .collect::<Vec<_>>(),
        [(1, "All"), (2, "fa")]
    );
    // The section follows the two verses, so it is the third text.
    let on_fourth = lyrics_on(&imported, 0, 3);
    assert_eq!(
        on_fourth
            .iter()
            .map(|lyric| (lyric.number, lyric.text.as_str()))
            .collect::<Vec<_>>(),
        [(1, "gels"), (3, "Fine")]
    );
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn lyrics_a_held_syllable_extends() {
    let imported = read("lyrics");
    let extends = |measure, event, verse: u8| {
        lyrics_on(&imported, measure, event)
            .iter()
            .find(|lyric| lyric.number == verse)
            .map(|lyric| lyric.extend)
    };
    // Verse 1's "gels" is held to a later entry; "ri" has a shape that ends
    // on its own entry. Verse 2's "fa" is held, and verse 1's "All" on the
    // same entry is not.
    assert_eq!(extends(0, 3, 1), Some(true));
    assert_eq!(extends(1, 2, 1), Some(false));
    assert_eq!(extends(0, 0, 2), Some(true));
    assert_eq!(extends(0, 0, 1), Some(false));
    assert!(otofu_document::lint(&imported.score).is_empty());
}

/// The chord symbols on one event of the harmony fixture's staff `staff`, as
/// (harmony, offset in whole notes).
fn harmonies_on(imported: &Imported, staff: usize, event: usize) -> Vec<(&Harmony, Beats)> {
    imported.score.parts[staff].staves[0].measures[0].voices[0].events[event]
        .directions()
        .iter()
        .filter_map(|direction| match &direction.kind {
            DirectionKind::Harmony(harmony) => Some((harmony, direction.offset)),
            _ => None,
        })
        .collect()
}

fn note(step: Step, alter: i8) -> HarmonyNote {
    HarmonyNote { step, alter }
}

#[test]
fn harmony_root_kind_and_bass_in_the_key() {
    let imported = read("harmony");
    let first = harmonies_on(&imported, 0, 0);
    let second = harmonies_on(&imported, 0, 1);

    // Degree 4 of D major is A, flattened by the alteration; no suffix is a
    // major chord that prints nothing after the root.
    assert_eq!(first[0].0.root, note(Step::A, -1));
    assert_eq!(first[0].0.kind, ChordKind::Major);
    assert_eq!(first[0].0.text, None);
    assert_eq!(first[0].0.bass, None);
    assert_eq!(first[0].1, Beats::new(0, 1));

    // Halfway through a 4/4 measure is the second half note, with no offset;
    // the bass counts because the symbol shows it.
    assert_eq!(second[0].0.root, note(Step::D, 0));
    assert_eq!(second[0].0.kind, ChordKind::MinorSeventh);
    assert_eq!(second[0].0.text.as_deref(), Some("m7"));
    assert_eq!(second[0].0.bass, Some(note(Step::A, 0)));
    assert_eq!(second[0].1, Beats::new(0, 1));

    // A bass the symbol does not show is not read. A position between two
    // onsets lands on the earlier event with the rest as its offset.
    assert_eq!(first[1].0.root, note(Step::G, 0));
    assert_eq!(first[1].0.bass, None);
    assert_eq!(first[1].1, Beats::new(1, 4));
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn harmony_on_a_transposing_staff_reads_written() {
    let imported = read("harmony");
    // The same degree and alteration name a root a tone higher on the staff
    // that is written in E major.
    let on_staff = harmonies_on(&imported, 1, 0);
    assert_eq!(on_staff[0].0.root, note(Step::B, -1));
}

#[test]
fn harmony_a_text_font_209_reads_as_a_flat() {
    let imported = read("harmony");
    // A music-font glyph among the elements is no part of the name.
    let half_diminished = &harmonies_on(&imported, 0, 1)[1].0;
    assert_eq!(half_diminished.root, note(Step::E, 0));
    assert_eq!(half_diminished.kind, ChordKind::HalfDiminished);
    assert_eq!(half_diminished.text.as_deref(), Some("min7(b5)"));
}

#[test]
fn harmony_an_unmapped_suffix_is_other_with_its_text() {
    let imported = read("harmony");
    let unmapped = &harmonies_on(&imported, 0, 0)[1].0;
    assert_eq!(unmapped.kind, ChordKind::Other);
    assert_eq!(unmapped.text.as_deref(), Some("6/9"));
}

#[test]
fn info_every_title_block_field_reads() {
    let info = read("info").score.info;
    // The title and subtitle share one block on page 1, the others have blocks
    // of their own, and the copyright is on page 0. The title's own font
    // command is not part of the text.
    assert_eq!(info.title.as_deref(), Some("A Title"));
    assert_eq!(info.subtitle.as_deref(), Some("A Subtitle"));
    assert_eq!(info.composer.as_deref(), Some("A Composer"));
    assert_eq!(info.arranger.as_deref(), Some("An Arranger"));
    assert_eq!(info.lyricist.as_deref(), Some("A Lyricist"));
    assert_eq!(info.copyright.as_deref(), Some("Copyright 2000 Somebody"));
}

#[test]
fn info_a_field_no_page_text_inserts_is_not_read() {
    // The same file with the composer's and the title's inserts turned into
    // plain text: both are still in the file's information, and no page shows
    // them. A block with an escaped caret before `title()` is no insert.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/info.enigmaxml");
    let xml = fs::read_to_string(path)
        .unwrap()
        .replace("^composer()", "Composer: ")
        .replace("^title()", "Title: ");
    let info = read_enigma(&xml).unwrap().score.info;
    assert_eq!(info.composer, None);
    assert_eq!(info.title, None);
    assert_eq!(info.subtitle.as_deref(), Some("A Subtitle"));
}

#[test]
fn info_part_names_and_abbreviations() {
    let score = read("info").score;
    // A one-staff part is named by its staff; the piano by the staff group
    // its multi-staff instrument names, which draws no second brace.
    let names = |part: usize| {
        (
            score.parts[part].name.as_deref(),
            score.parts[part].abbreviation.as_deref(),
        )
    };
    assert_eq!(names(0), (Some("Flute"), Some("Fl.")));
    assert_eq!(names(1), (Some("Piano"), Some("Pno.")));
    assert_eq!(names(2), (Some("Oboe"), Some("Ob.")));
    // A part with no name block has no name, and prints one all the same.
    assert_eq!(names(3), (None, None));

    // The bracket over the flute and the piano is a group of its own and
    // carries its name; the piano's own group is none.
    assert_eq!(score.groups.len(), 2);
    assert_eq!((score.groups[0].first, score.groups[0].end), (0, 2));
    assert_eq!(score.groups[0].symbol, GroupSymbol::Bracket);
    assert_eq!(score.groups[0].name.as_deref(), Some("Winds"));
    assert_eq!(score.groups[0].abbreviation.as_deref(), Some("Wnd."));
}

#[test]
fn info_a_hidden_name_is_kept_and_not_printed() {
    let score = read("info").score;
    let shown = &score.parts[0];
    assert!(shown.print_name && shown.print_abbreviation);

    let hidden = &score.parts[2];
    assert_eq!(hidden.name.as_deref(), Some("Oboe"));
    assert_eq!(hidden.abbreviation.as_deref(), Some("Ob."));
    assert!(!hidden.print_name && !hidden.print_abbreviation);

    // A group has no flag to say its name is hidden, so it keeps no name.
    assert_eq!((score.groups[1].first, score.groups[1].end), (2, 4));
    assert_eq!(score.groups[1].name, None);
    assert_eq!(score.groups[1].abbreviation, None);
}

#[test]
fn symbols_marks_breath_marks_and_caesuras() {
    let imported = read("missing_symbols");
    let first = events(&imported, 0, 1);
    assert_eq!(
        chord(&first[0]).articulations,
        [Articulation::BreathMark(BreathShape::Comma)]
    );
    // Maestro and Engraver Font Set both draw the caesura as character 34.
    let caesura = [Articulation::Caesura(CaesuraShape::Normal)];
    assert_eq!(chord(&first[1]).articulations, caesura);
    assert_eq!(chord(&first[2]).articulations, caesura);
    // A rest holds no articulation.
    assert_eq!(rest(&first[3]).fermata, None);
}

#[test]
fn symbols_marks_bowings() {
    let imported = read("missing_symbols");
    let second = events(&imported, 0, 2);
    assert_eq!(chord(&second[0]).articulations, [Articulation::UpBow]);
    assert_eq!(chord(&second[1]).articulations, [Articulation::DownBow]);
}

#[test]
fn symbols_marks_tremolo_ornaments_and_arpeggio() {
    let imported = read("missing_symbols");
    let third = events(&imported, 0, 3);
    assert_eq!(chord(&third[0]).tremolo, Some(Tremolo::single(3)));
    // The trill that comes first is kept, with its side.
    assert_eq!(
        chord(&third[1]).ornament,
        Some(Ornament {
            placement: Some(Placement::Below),
            ..Ornament::new(OrnamentKind::Trill)
        })
    );
    assert_eq!(
        chord(&third[2]).ornament,
        Some(Ornament::new(OrnamentKind::Turn))
    );
    assert_eq!(
        chord(&third[3]).arpeggio,
        Some(Arpeggio::Rolled { direction: None })
    );
    // The same glyph with no `copyMode` is not an arpeggio.
    assert_eq!(chord(&events(&imported, 0, 4)[0]).arpeggio, None);
}

#[test]
fn symbols_marks_arial_digits_are_fingering() {
    let imported = read("missing_symbols");
    let fourth = events(&imported, 0, 4);
    // The first digit by stacking order is kept, on the top note only.
    let notes = &chord(&fourth[1]).notes;
    assert_eq!(notes.len(), 3);
    assert_eq!(notes[0].fingering, None);
    assert_eq!(notes[1].fingering, None);
    let finger = notes[2].fingering.as_ref().unwrap();
    assert_eq!((finger.text.as_str(), finger.placement), ("3", None));
    let below = chord(&fourth[2]).notes[2].fingering.as_ref().unwrap();
    assert_eq!(
        (below.text.as_str(), below.placement),
        ("3", Some(Placement::Below))
    );
    assert!(chord(&fourth[0]).notes[0].fingering.is_none());
    assert_eq!(rest(&fourth[3]).fermata, None);
}

#[test]
fn symbols_marks_from_smufl_glyphs() {
    let imported = read("missing_symbols");
    let fifth = events(&imported, 0, 5);
    assert_eq!(
        chord(&fifth[0]).articulations,
        [Articulation::BreathMark(BreathShape::Comma)]
    );
    assert_eq!(
        chord(&fifth[1]).articulations,
        [Articulation::Caesura(CaesuraShape::Normal)]
    );
    assert_eq!(chord(&fifth[2]).articulations, [Articulation::UpBow]);
    assert_eq!(chord(&fifth[3]).tremolo, Some(Tremolo::single(3)));
    assert_eq!(
        chord(&events(&imported, 0, 6)[0]).ornament,
        Some(Ornament::new(OrnamentKind::Trill))
    );
}

/// What each event of a measure holds, a rest holding nothing.
fn playing_marks(imported: &Imported, number: usize) -> Vec<&[Articulation]> {
    events(imported, 0, number)
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.articulations.as_slice(),
            Event::Rest(_) => &[],
        })
        .collect()
}

#[test]
fn symbols_marks_playing_marks_from_legacy_fonts() {
    use Articulation::{HalfStopped, Harmonic, SnapPizzicato, Staccato, Stopped};
    let imported = read("missing_symbols");
    // Maestro, Broadway Copyist, Jazz and Engraver Font Set, in that order.
    assert_eq!(playing_marks(&imported, 7), [[Stopped]; 4]);
    assert_eq!(playing_marks(&imported, 8), [[Harmonic]; 4]);
    // Both snap pizzicato characters, the half-stopped one, and a rest, which
    // holds no mark.
    assert_eq!(
        playing_marks(&imported, 9),
        [&[SnapPizzicato][..], &[SnapPizzicato], &[HalfStopped], &[]]
    );
    // Several on a chord, in the file's order; one that the file moves and
    // flips by hand; the second note of a tie alone.
    assert_eq!(
        playing_marks(&imported, 10),
        [
            &[Staccato, Stopped, Harmonic, SnapPizzicato][..],
            &[Stopped],
            &[],
            &[Harmonic]
        ]
    );
    assert_eq!(chord(&events(&imported, 0, 10)[0]).notes.len(), 3);
    assert!(imported.score.parts[0].spanners.iter().any(|spanner| {
        spanner.kind == SpannerKind::Tie
            && spanner.from == chord(&events(&imported, 0, 10)[2]).notes[0].id
    }));
    // A grace holds no mark and hands none to its principal.
    let principal = chord(&events(&imported, 0, 11)[0]);
    assert_eq!(principal.graces.len(), 1);
    assert_eq!(principal.articulations, []);
    // The same numbers in a text font or in another music font, a SMuFL code
    // point in a legacy font and a legacy number in a SMuFL one, and a drawn
    // shape: none is a mark.
    assert_eq!(
        playing_marks(&imported, 11),
        [[]; 4] as [[Articulation; 0]; 4]
    );
}

#[test]
fn symbols_marks_playing_marks_from_smufl_fonts() {
    use Articulation::{
        DoubleTongue, Fingernails, HalfStopped, Harmonic, Open, OpenString, SnapPizzicato,
        SoftAccent, Spiccato, Stopped, Stress, ThumbPosition, TripleTongue, Unstress,
    };
    let imported = read("missing_symbols");
    // Each note has every code point that means its mark.
    assert_eq!(
        playing_marks(&imported, 12),
        [[Spiccato; 2], [SoftAccent; 2], [Stress; 2], [Unstress; 2]]
    );
    assert_eq!(
        playing_marks(&imported, 13),
        [
            &[Harmonic][..],
            &[OpenString],
            &[ThumbPosition],
            &[SnapPizzicato; 2]
        ]
    );
    assert_eq!(
        playing_marks(&imported, 14),
        [
            &[Fingernails][..],
            &[Stopped; 2],
            &[HalfStopped; 2],
            &[Open]
        ]
    );
    assert_eq!(
        playing_marks(&imported, 15),
        [&[DoubleTongue; 2][..], &[TripleTongue; 2], &[], &[]]
    );
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn symbols_marks_slides() {
    use Articulation::{Doit, Falloff, Plop, Scoop};
    use SlideLength::{Long, Medium, Short};
    let imported = read("missing_symbols");
    // The Jazz library's characters.
    assert_eq!(
        playing_marks(&imported, 16),
        [[Scoop], [Scoop], [Doit(Medium)], [Falloff(Short)]]
    );
    // Two on a note, in the file's order, and a rest, which holds no mark.
    assert_eq!(
        playing_marks(&imported, 17),
        [
            &[Falloff(Short)][..],
            &[Falloff(Medium)],
            &[Scoop, Falloff(Medium)],
            &[]
        ]
    );
    // SMuFL's code points.
    assert_eq!(
        playing_marks(&imported, 18),
        [[Scoop], [Plop], [Doit(Short)], [Doit(Medium)]]
    );
    assert_eq!(
        playing_marks(&imported, 19),
        [
            [Doit(Long)],
            [Falloff(Short)],
            [Falloff(Medium)],
            [Falloff(Long)]
        ]
    );
    // A Jazz number in Maestro and in a text font, a SMuFL code point in a
    // legacy font and a legacy number in a SMuFL one: none is a mark.
    assert_eq!(
        playing_marks(&imported, 20),
        [[]; 4] as [[Articulation; 0]; 4]
    );
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn symbols_cue_a_reduced_entry_is_a_cue() {
    let imported = read("cue_glissando");
    let first = events(&imported, 0, 1);
    let cue = chord(&first[0]);
    assert!(cue.cue && cue.cue_sounds);
    assert!(rest(&first[1]).cue);
    // No `entrySize`, and a full-size one, are ordinary notes.
    for plain in [chord(&first[2]), chord(&first[3])] {
        assert!(!plain.cue && !plain.cue_sounds);
    }
}

/// Every glissando of the first part as (line, from, to), where each end is
/// (measure, event, note) counted from 0.
type GlissandoEnds = (GlissandoLine, (usize, usize, usize), (usize, usize, usize));

fn glissandi(imported: &Imported) -> Vec<GlissandoEnds> {
    let note_place = |id: Id| {
        for (measure, number) in (0..4).zip(1..) {
            for (event, candidate) in events(imported, 0, number).iter().enumerate() {
                if let Event::Chord(chord) = candidate
                    && let Some(note) = chord.notes.iter().position(|note| note.id == id)
                {
                    return (measure, event, note);
                }
            }
        }
        panic!("no note has id {id:?}");
    };
    imported.score.parts[0]
        .spanners
        .iter()
        .map(|spanner| {
            let SpannerKind::Glissando { line } = spanner.kind else {
                panic!("expected a glissando");
            };
            (line, note_place(spanner.from), note_place(spanner.to))
        })
        .collect()
}

#[test]
fn symbols_glissando_joins_its_notes() {
    let imported = read("cue_glissando");
    let glissandi = glissandi(&imported);
    // `solidParams` is a straight line and `charParams` a wavy one; a line
    // style that is missing leaves it straight.
    assert!(glissandi.contains(&(GlissandoLine::Straight, (1, 0, 0), (1, 1, 1))));
    assert!(glissandi.contains(&(GlissandoLine::Wavy, (2, 0, 1), (2, 1, 0))));
    assert!(glissandi.contains(&(GlissandoLine::Straight, (1, 0, 1), (1, 1, 0))));
    assert!(otofu_document::lint(&imported.score).is_empty());
}

#[test]
fn symbols_glissando_with_a_missing_note_is_dropped() {
    let imported = read("cue_glissando");
    // Three more shapes name a note that is not there, end on a grace, or are
    // hidden; none of them is read.
    assert_eq!(glissandi(&imported).len(), 3);
}

fn close(actual: Option<f32>, expected: f32) {
    let actual = actual.expect("the field is set");
    assert!(
        (actual - expected).abs() < 1e-3,
        "{actual} is not {expected}"
    );
}

#[test]
fn layout_page_margins_and_staff_space() {
    let layout = read("layout").layout;

    let page = layout.page.unwrap();
    close(Some(page.width_mm), 215.9);
    close(Some(page.height_mm), 279.4);
    // Page 1's margins; the second page's top is 12.7.
    let margins = layout.margins.unwrap();
    close(Some(margins.top), 15.875);
    close(Some(margins.right), 9.525);
    close(Some(margins.bottom), 19.05);
    close(Some(margins.left), 12.7);
    // Two systems are drawn at 80 % and one at 60 %, so the space is the 80 %
    // one: 24 x 4608 / 6144 x 0.8 = 14.4 page units, not the 10.8 of system 3.
    close(layout.staff_space_mm, 1.27);
    // 144 page units over that space.
    close(layout.first_system_indent, 10.0);
    // The reductions are already in the space.
    assert_eq!(layout.staff_scale, None);
    assert_eq!(layout.even_margins, None);
}

/// The layout fixture with each `(from, to)` replaced, read.
fn layout_with(replacements: &[(&str, &str)]) -> SourceLayout {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/layout.enigmaxml");
    let mut xml = fs::read_to_string(path).unwrap();
    for (from, to) in replacements {
        assert!(xml.contains(from), "the fixture has no {from}");
        xml = xml.replace(from, to);
    }
    read_enigma(&xml).unwrap().layout
}

#[test]
fn layout_lyric_size_scales_with_the_staff_space() {
    // 12 pt in a space of 14.4 of the 24 system units, 0.6 of a page unit each.
    close(read("layout").layout.lyric_size_pt, 7.2);
}

#[test]
fn layout_lyric_size_of_a_fixed_text_is_not_scaled() {
    let text = "^size(12)^nfx(0)la";
    close(
        layout_with(&[(text, "^size(11)^nfx(64)la")]).lyric_size_pt,
        11.0,
    );
    // Other bits of the style do not fix the size.
    close(
        layout_with(&[(text, "^size(11)^nfx(3)la")]).lyric_size_pt,
        6.6,
    );
}

#[test]
fn layout_lyric_size_falls_back_to_the_option() {
    let text = r#"<verse number="1">^fontid(26)^size(12)^nfx(0)la"#;
    let bare = r#"<verse number="1">^fontid(26)^nfx(0)la"#;
    // The text states no size, so the option's 10 pt is scaled.
    let scaled = [
        (text, bare),
        ("<fontSize>12</fontSize>", "<fontSize>10</fontSize>"),
    ];
    close(layout_with(&scaled).lyric_size_pt, 6.0);
    // An absolute option is not scaled.
    let fixed = [
        (text, bare),
        (
            "<fontSize>12</fontSize>",
            "<fontSize>10</fontSize><efx><absolute/></efx>",
        ),
    ];
    close(layout_with(&fixed).lyric_size_pt, 10.0);
}

#[test]
fn layout_distances_are_bottom_to_top_medians() {
    let distances = read("layout").layout.distances;

    // Staves 1 and 2 are one part: (300 - 96) / 24, (324 - 96) / 24 and
    // (300 - 96) / 24, in each system's own spaces. The mean would be 8.83.
    close(distances.staff, 8.5);
    // Staves 2 and 3 are two parts: 10.0, 11.0 and, in the 60 % system, 11.0
    // as well, since a system's staves are counted in its own spaces.
    close(distances.part, 11.0);
    // Systems 1 and 2 share a page: (240 - 96 + 24 + 144) = 312 system units
    // at 0.6 page units each, over 14.4, is 13; without the 24 it would be 12.
    close(distances.system, 13.0);
}

#[test]
fn layout_line_widths_grace_size_and_measure_numbers() {
    let layout = read("layout").layout;

    close(layout.lines.staff_line, 0.125);
    close(layout.lines.stem, 0.0625);
    close(layout.lines.leger_line, 0.1875);
    close(layout.lines.thin_barline, 0.09375);
    close(layout.lines.hairpin, 0.15625);
    close(layout.lines.smart_line, 0.25);
    assert_eq!(layout.lines.dashes, None);
    assert_eq!(layout.lines.octave_line, None);
    assert_eq!(layout.lines.pedal, None);
    close(layout.grace_size, 0.7);
    assert_eq!(layout.measure_numbers, Some(SourceMeasureNumbers::System));
}

#[test]
fn layout_lyric_baseline_gap_and_family() {
    let layout = read("layout").layout;

    // Half the bottom line (-48) + the global and the staff offsets: -210 is
    // 8.75 spaces below the top line. Verse 2 has no staff offset: -264, 11.
    assert_eq!(
        layout.lyric_baselines.len(),
        2,
        "{:?}",
        layout.lyric_baselines
    );
    close(layout.lyric_baselines.first().copied(), 8.75);
    close(layout.lyric_baselines.get(1).copied(), 11.0);
    close(layout.lyric_verse_gap, 2.25);
    // The text names its own font; the option names another.
    assert_eq!(layout.lyric_family.as_deref(), Some("Times New Roman"));
}

#[test]
fn layout_lyric_baselines_keep_each_lyrics_own_depth() {
    // A third verse set above the first, as Finale does for a verse sung in
    // another passage on an earlier verse's row: -48 - 150 is 8.25 spaces. A
    // section, numbered after the verses, by its own record: -48 - 100.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/layout.enigmaxml");
    let enigma = fs::read_to_string(path).unwrap().replace(
        "  </details>",
        r#"    <lyrDataVerse entnum="1" inci="2">
      <lyricNumber>3</lyricNumber>
      <syll>1</syll>
    </lyrDataVerse>
    <baselinesLyricsVerse cmper1="0" cmper2="0" inci="2">
      <basedisp>-150</basedisp>
      <lyricNumber>3</lyricNumber>
    </baselinesLyricsVerse>
    <lyrDataSection entnum="1" inci="0">
      <lyricNumber>1</lyricNumber>
      <syll>1</syll>
    </lyrDataSection>
    <baselinesLyricsSection cmper1="0" cmper2="0" inci="0">
      <basedisp>-100</basedisp>
      <lyricNumber>1</lyricNumber>
    </baselinesLyricsSection>
  </details>"#,
    );
    let enigma = enigma.replace(
        "  </texts>",
        r#"    <verse number="3">^fontid(26)^size(12)^nfx(0)la</verse>
    <section number="1">^fontid(26)^size(12)^nfx(0)la</section>
  </texts>"#,
    );
    let layout = read_enigma(&enigma).unwrap().layout;
    let expected = [8.75, 11.0, 8.25, 148.0 / 24.0];
    let baselines = &layout.lyric_baselines;
    assert_eq!(baselines.len(), expected.len(), "{baselines:?}");
    for (depth, want) in baselines.iter().zip(expected) {
        close(Some(*depth), want);
    }
    // The stated lyrics give no usable step to one past them.
    assert_eq!(layout.lyric_verse_gap, None);
}

#[test]
fn layout_system_and_page_starts_become_source_breaks() {
    let imported = read("layout");

    assert!(imported.layout.system_breaks);
    // Systems start at measures 1, 3 and 5, and the second page at the third.
    for part in &imported.score.parts {
        for staff in &part.staves {
            let breaks: Vec<_> = staff
                .measures
                .iter()
                .map(|measure| measure.system_break)
                .collect();
            assert_eq!(
                breaks,
                [None, None, Some(Break::System), None, Some(Break::Page)]
            );
        }
    }
}

/// Every staff's `Measure::staff_size`, in measure order.
fn staff_sizes(imported: &Imported) -> Vec<Vec<Option<u16>>> {
    imported
        .score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .map(|staff| staff.measures.iter().map(|m| m.staff_size).collect())
        .collect()
}

/// The layout fixture with each `(from, to)` replaced and `extra` records
/// appended to its `others`, imported.
fn layout_imported(replacements: &[(&str, &str)], extra: &str) -> Imported {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/layout.enigmaxml");
    let mut xml = fs::read_to_string(path).unwrap();
    for (from, to) in replacements {
        assert!(xml.contains(from), "the fixture has no {from}");
        xml = xml.replace(from, to);
    }
    read_enigma(&xml.replace("</others>", &format!("{extra}</others>"))).unwrap()
}

#[test]
fn layout_a_page_reduction_is_read_as_a_page_staff_size() {
    // One system per page, all at 100 %; the second page is reduced to 80 %.
    let pages = |second: &'static str| {
        layout_imported(
            &[
                (
                    "<ssysPercent>80</ssysPercent>",
                    "<ssysPercent>100</ssysPercent>",
                ),
                (
                    "<ssysPercent>60</ssysPercent>",
                    "<ssysPercent>100</ssysPercent>",
                ),
                (
                    "<percent>100</percent>\n      <firstSystem>3</firstSystem>",
                    second,
                ),
            ],
            r#"<pageSpec cmper="3"><percent>100</percent><firstSystem>3</firstSystem></pageSpec>"#,
        )
    };
    let reduced = pages("<percent>80</percent>\n      <firstSystem>2</firstSystem>");
    // Systems start at measures 1, 3 and 5.
    for staff in staff_sizes(&reduced) {
        assert_eq!(staff, [None, None, Some(8000), None, Some(10000)]);
    }

    // The reduction is not folded into the score's space.
    let plain = pages("<percent>100</percent>\n      <firstSystem>2</firstSystem>");
    assert!(staff_sizes(&plain).iter().flatten().all(Option::is_none));
    close(
        reduced.layout.staff_space_mm,
        plain.layout.staff_space_mm.unwrap(),
    );
}

#[test]
fn layout_a_page_takes_the_size_most_of_its_systems_have() {
    // Page 1 holds systems at 75, 100 and 100 %, page 2 one at 100 %.
    let imported = layout_imported(
        &[
            (
                "<endMeas>3</endMeas>\n      <ssysPercent>80</ssysPercent>",
                "<endMeas>3</endMeas>\n      <ssysPercent>75</ssysPercent>",
            ),
            (
                "<endMeas>5</endMeas>\n      <ssysPercent>80</ssysPercent>",
                "<endMeas>5</endMeas>\n      <ssysPercent>100</ssysPercent>",
            ),
            (
                "<startMeas>5</startMeas>\n      <endMeas>6</endMeas>\n      <ssysPercent>60</ssysPercent>",
                "<startMeas>4</startMeas>\n      <endMeas>5</endMeas>\n      <ssysPercent>100</ssysPercent>",
            ),
            (
                "<firstSystem>3</firstSystem>",
                "<firstSystem>4</firstSystem>",
            ),
        ],
        r#"<staffSystemSpec cmper="4"><startMeas>5</startMeas><endMeas>6</endMeas>
             <ssysPercent>100</ssysPercent><staffHeight>4608</staffHeight></staffSystemSpec>"#,
    );
    // The first system alone is smaller, which makes page 1 neither.
    for staff in staff_sizes(&imported) {
        assert_eq!(staff, [None; 5]);
    }
}

#[test]
fn layout_an_optimised_system_hides_the_staves_it_leaves_out() {
    let imported = read("optimised_systems");
    let hidden = |part: usize| -> Vec<bool> {
        imported.score.parts[part].staves[0]
            .measures
            .iter()
            .map(|measure| measure.hidden_in_source)
            .collect()
    };
    // Staff 1 is missing from system 1 (measures 1 and 2) only, and a system
    // that lists no staff hides nothing.
    assert_eq!(hidden(0), [true, true, false, false]);
    assert_eq!(hidden(1), [false; 4]);
}

#[test]
fn format_reads_musx_and_writes_nothing() {
    assert_eq!(FORMAT.id(), "musx");
    assert_eq!(FORMAT.reads(), ["musx"]);
    assert!(FORMAT.writes().is_empty());
    let error = FORMAT.read(b"not a zip").unwrap_err();
    assert!(error.to_string().contains(".musx"), "{error}");
}

#[test]
fn a_staff_knows_its_instrument() {
    let score = read("instruments").score;
    // The id says what the staff is, whatever it is called.
    let solo = &score.parts[0];
    assert_eq!(solo.name.as_deref(), Some("Solo"));
    assert_eq!(solo.instrument, Some(Instrument::ClarinetBFlat));
    // Both staves of the piano carry the same id.
    assert_eq!(score.parts[4].staves.len(), 2);
    assert_eq!(score.parts[4].instrument, Some(Instrument::Piano));
}

#[test]
fn a_blank_staff_has_no_instrument() {
    let score = read("instruments").score;
    // Blank Staff, an id the table does not have, no id at all, and two
    // staves of one part that disagree.
    assert_eq!(
        score.parts[1..4]
            .iter()
            .map(|part| part.instrument)
            .collect::<Vec<_>>(),
        [None, None, None]
    );
    assert_eq!(score.parts[5].staves.len(), 2);
    assert_eq!(score.parts[5].instrument, None);
}

#[test]
fn staff_styles_print_bars_in_slashes_or_as_rhythm() {
    let score = read("slash_styles").score;
    let measures = &score.parts[0].staves[0].measures;
    assert_eq!(
        measures
            .iter()
            .map(|measure| measure.style)
            .collect::<Vec<_>>(),
        [
            None,
            Some(BarStyle::Slashes),
            Some(BarStyle::Slashes),
            Some(BarStyle::Rhythm),
            // Slashes over part of a bar would hide the notes beside them.
            None,
        ]
    );
    // Bar 3 has layer 2 alone. The first voice is the one in slashes, so it
    // gets a rest there and layer 2 stays as written.
    let voices = &measures[2].voices;
    assert_eq!(voices.iter().map(|v| v.number).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(rest(&voices[0].events[0]).duration, Duration::Measure);
    assert_eq!(chord(&voices[1].events[0]).notes.len(), 1);
}
