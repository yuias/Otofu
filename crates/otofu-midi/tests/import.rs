//! Builds small Standard MIDI Files in memory with `midly`'s own writer, then
//! checks what [`otofu_midi::import`] makes of them.

use midly::num::{u4, u7, u15, u28};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};

use otofu_format::{Format as _, SourceLayout};
use otofu_midi::{
    ClefChoice, ImportOptions, KeyChoice, KeyRange, MidiError, PercussionOptions, Split,
    StaffLayout, StaffMapping, TimeChoice,
};
use otofu_model::{
    Accidental, Beats, Clef, Duration, Event, Key, NotePlacement, NoteValue, NoteheadShape, Pitch,
    StemDirection, Step, TimeSignature, Transpose,
};
use otofu_quantise::{GraceNotes, Settings};

const PPQ: u16 = 480;
const QUARTER: u32 = PPQ as u32;

fn event(delta: u32, kind: TrackEventKind<'static>) -> TrackEvent<'static> {
    TrackEvent {
        delta: u28::from(delta),
        kind,
    }
}

fn note_on(delta: u32, channel: u8, key: u8, vel: u8) -> TrackEvent<'static> {
    event(
        delta,
        TrackEventKind::Midi {
            channel: u4::from(channel),
            message: MidiMessage::NoteOn {
                key: u7::from(key),
                vel: u7::from(vel),
            },
        },
    )
}

fn note_off(delta: u32, channel: u8, key: u8) -> TrackEvent<'static> {
    event(
        delta,
        TrackEventKind::Midi {
            channel: u4::from(channel),
            message: MidiMessage::NoteOff {
                key: u7::from(key),
                vel: u7::from(0),
            },
        },
    )
}

fn end_of_track(delta: u32) -> TrackEvent<'static> {
    event(delta, TrackEventKind::Meta(MetaMessage::EndOfTrack))
}

fn track_name(delta: u32, name: &'static str) -> TrackEvent<'static> {
    event(
        delta,
        TrackEventKind::Meta(MetaMessage::TrackName(name.as_bytes())),
    )
}

fn time_signature(delta: u32, numerator: u8, denominator_power: u8) -> TrackEvent<'static> {
    event(
        delta,
        TrackEventKind::Meta(MetaMessage::TimeSignature(
            numerator,
            denominator_power,
            24,
            8,
        )),
    )
}

fn key_signature(delta: u32, fifths: i8) -> TrackEvent<'static> {
    event(
        delta,
        TrackEventKind::Meta(MetaMessage::KeySignature(fifths, false)),
    )
}

fn bytes_timed(format: Format, timing: Timing, tracks: Vec<Vec<TrackEvent<'static>>>) -> Vec<u8> {
    let smf = Smf {
        header: Header::new(format, timing),
        tracks,
    };
    let mut out = Vec::new();
    smf.write_std(&mut out)
        .expect("writing an in-memory Smf cannot fail");
    out
}

fn bytes(format: Format, tracks: Vec<Vec<TrackEvent<'static>>>) -> Vec<u8> {
    bytes_timed(format, Timing::Metrical(u15::from(PPQ)), tracks)
}

/// A quarter note (`note_on`/`note_off` a quarter apart) at the given key.
fn quarter(channel: u8, key: u8) -> Vec<TrackEvent<'static>> {
    vec![
        note_on(0, channel, key, 80),
        note_off(QUARTER, channel, key),
    ]
}

fn first_chord_pitch(score: &otofu_model::Score, part: usize, staff: usize) -> Pitch {
    for measure in &score.parts[part].staves[staff].measures {
        for voice in &measure.voices {
            for e in &voice.events {
                if let Event::Chord(chord) = e {
                    return chord.notes[0].pitch().expect("a pitched note");
                }
            }
        }
    }
    panic!("no chord found");
}

fn first_chord_accidental(
    score: &otofu_model::Score,
    part: usize,
    staff: usize,
) -> Option<Accidental> {
    for measure in &score.parts[part].staves[staff].measures {
        for voice in &measure.voices {
            for e in &voice.events {
                if let Event::Chord(chord) = e {
                    return chord.notes[0].accidental;
                }
            }
        }
    }
    panic!("no chord found");
}

/// Every chord's first note's pitch, in performed order.
fn chord_pitches(score: &otofu_model::Score, part: usize, staff: usize) -> Vec<Pitch> {
    score.parts[part].staves[staff]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices[0].events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord.notes[0].pitch().expect("a pitched note")),
            Event::Rest(_) => None,
        })
        .collect()
}

/// The key at every measure that carries one, as `build` wrote it — the same
/// shape [`otofu_midi::inferred_keys`] returns.
fn key_changes(score: &otofu_model::Score, part: usize, staff: usize) -> Vec<(usize, Key)> {
    score.parts[part].staves[staff]
        .measures
        .iter()
        .enumerate()
        .filter_map(|(index, measure)| measure.attributes.key.clone().map(|key| (index, key)))
        .collect()
}

/// Every chord in voice 1 of a staff, across every measure, in performed
/// order.
fn staff_chords(score: &otofu_model::Score, part: usize, staff: usize) -> Vec<&otofu_model::Chord> {
    score.parts[part].staves[staff]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices[0].events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .collect()
}

/// A note's drum display and notehead, for a chord written on a percussion
/// staff.
fn drum_display(note: &otofu_model::Note) -> (Option<(Step, i8)>, NoteheadShape) {
    let display = match note.placement {
        NotePlacement::Unpitched { display, .. } => display,
        NotePlacement::Pitched(_) => panic!("expected an unpitched note on a percussion staff"),
    };
    (display, note.head)
}

/// Import options with Include Voice Two turned on.
fn voice_two_options() -> ImportOptions {
    ImportOptions {
        quantisation: Settings {
            include_voice_two: true,
            ..Settings::default()
        },
        ..ImportOptions::default()
    }
}

/// Import options with Create Percussion Staves turned on, channel 10 as
/// General MIDI states.
fn percussion_options() -> ImportOptions {
    ImportOptions {
        percussion: PercussionOptions {
            create: true,
            channels: vec![9],
        },
        ..ImportOptions::default()
    }
}

/// [`percussion_options`] with Include Voice Two also turned on.
fn percussion_voice_two_options() -> ImportOptions {
    ImportOptions {
        quantisation: Settings {
            include_voice_two: true,
            ..Settings::default()
        },
        ..percussion_options()
    }
}

/// Import options set to the given grace-note handling, with the
/// remove-threshold off so a very short note reaches grace extraction rather
/// than being dropped before it.
fn grace_options(grace_notes: GraceNotes) -> ImportOptions {
    ImportOptions {
        quantisation: Settings {
            grace_notes,
            remove_notes_smaller_than: Beats::from_integer(0),
            ..Settings::default()
        },
        ..ImportOptions::default()
    }
}

/// As [`grace_options`], with Include Voice Two also turned on.
fn grace_and_voice_two_options(grace_notes: GraceNotes) -> ImportOptions {
    ImportOptions {
        quantisation: Settings {
            include_voice_two: true,
            ..grace_options(grace_notes).quantisation
        },
        ..ImportOptions::default()
    }
}

/// Every chord in one measure of the given voice, in performed order.
fn chords(
    score: &otofu_model::Score,
    part: usize,
    staff: usize,
    measure: usize,
    voice_number: u8,
) -> Vec<&otofu_model::Chord> {
    score.parts[part].staves[staff].measures[measure]
        .voices
        .iter()
        .find(|voice| voice.number == voice_number)
        .map(|voice| {
            voice
                .events
                .iter()
                .filter_map(|event| match event {
                    Event::Chord(chord) => Some(chord),
                    Event::Rest(_) => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A whole note at key 48 held under four quarters (72, 74, 76, 77), one at a
/// time, all starting together at the top of a 4/4 bar.
fn held_bass_under_quarters() -> Vec<u8> {
    let events = vec![
        time_signature(0, 4, 2),
        note_on(0, 0, 48, 80),
        note_on(0, 0, 72, 80),
        note_off(QUARTER, 0, 72),
        note_on(0, 0, 74, 80),
        note_off(QUARTER, 0, 74),
        note_on(0, 0, 76, 80),
        note_off(QUARTER, 0, 76),
        note_on(0, 0, 77, 80),
        note_off(QUARTER, 0, 77),
        note_off(0, 0, 48),
        end_of_track(0),
    ];
    bytes(Format::SingleTrack, vec![events])
}

#[test]
fn a_format_0_scale_writes_two_bars_of_quarters_and_lints_clean() {
    let scale = [60u8, 62, 64, 65, 67, 69, 71, 72];
    let mut events = vec![time_signature(0, 4, 2)];
    for &key in &scale {
        events.extend(quarter(0, key));
    }
    events.push(end_of_track(0));

    let data = bytes(Format::SingleTrack, vec![events]);
    let score = otofu_midi::import(&data, &ImportOptions::default()).expect("a well-formed scale");

    assert_eq!(score.parts.len(), 1);
    let staff = &score.parts[0].staves[0];
    assert_eq!(staff.measures.len(), 2);
    for measure in &staff.measures {
        assert_eq!(measure.voices[0].events.len(), 4);
    }

    let problems = otofu_document::lint(&score);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn a_source_spanning_both_registers_becomes_a_grand_staff_split_at_f3() {
    let events = vec![
        note_on(0, 0, 40, 80),
        note_off(QUARTER, 0, 40),
        note_on(0, 0, 80, 80),
        note_off(QUARTER, 0, 80),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);
    let score = otofu_midi::import(&data, &ImportOptions::default()).expect("spanning notes");

    let part = &score.parts[0];
    assert_eq!(part.staves.len(), 2);
    assert_eq!(
        part.staves[0].measures[0].attributes.clef,
        Some(otofu_model::Clef::TREBLE)
    );
    assert_eq!(
        part.staves[1].measures[0].attributes.clef,
        Some(otofu_model::Clef::BASS)
    );
    assert_eq!(part.staves[0].measures.len(), part.staves[1].measures.len());

    let problems = otofu_document::lint(&score);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn a_time_and_key_signature_spell_and_bar_the_file() {
    let events = vec![
        time_signature(0, 3, 2),
        key_signature(0, 2),
        note_on(0, 0, 66, 80), // F#/Gb
        note_off(QUARTER, 0, 66),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);
    let score =
        otofu_midi::import(&data, &ImportOptions::default()).expect("a 3/4 bar with one note");

    let measure = &score.parts[0].staves[0].measures[0];
    assert_eq!(measure.attributes.time, Some(TimeSignature::new(3, 4)));
    assert_eq!(measure.attributes.key, Some(Key::Fifths(2)));

    let pitch = first_chord_pitch(&score, 0, 0);
    assert_eq!(pitch.step, Step::F);
    assert_eq!(pitch.alter_quarters, 2);
}

#[test]
fn a_note_held_across_a_barline_ties() {
    // 4/4 at a quarter = 480 ticks, so the bar is 1920 ticks long; a note
    // starting on the last beat and lasting a half note crosses it.
    let events = vec![
        time_signature(0, 4, 2),
        note_on(3 * QUARTER, 0, 60, 80),
        note_off(2 * QUARTER, 0, 60),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);
    let score =
        otofu_midi::import(&data, &ImportOptions::default()).expect("a note crossing a barline");

    assert_eq!(score.parts[0].spanners.len(), 1);
    assert_eq!(
        score.parts[0].spanners[0].kind,
        otofu_model::SpannerKind::Tie
    );

    let problems = otofu_document::lint(&score);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn a_velocity_zero_note_on_closes_the_note() {
    let events = vec![
        time_signature(0, 4, 2),
        note_on(0, 0, 60, 80),
        note_on(4 * QUARTER, 0, 60, 0), // closes as a note-off would
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);
    let score = otofu_midi::import(&data, &ImportOptions::default()).expect("a velocity-0 close");

    let measure = &score.parts[0].staves[0].measures[0];
    assert_eq!(measure.voices[0].events.len(), 1);
    assert!(matches!(measure.voices[0].events[0], Event::Chord(_)));
}

#[test]
fn two_named_tracks_become_two_named_parts() {
    let mut piano = vec![track_name(0, "Piano")];
    piano.extend(quarter(0, 60));
    piano.push(end_of_track(0));

    let mut bass = vec![track_name(0, "Bass")];
    bass.extend(quarter(0, 40));
    bass.push(end_of_track(0));

    let data = bytes(Format::Parallel, vec![piano, bass]);
    let score = otofu_midi::import(&data, &ImportOptions::default()).expect("two named tracks");

    assert_eq!(score.parts.len(), 2);
    assert_eq!(score.parts[0].name.as_deref(), Some("Piano"));
    assert_eq!(score.parts[1].name.as_deref(), Some("Bass"));
}

#[test]
fn channels_become_staves_merges_two_tracks_on_one_channel() {
    let one = vec![
        note_on(0, 0, 60, 80),
        note_off(QUARTER, 0, 60),
        end_of_track(0),
    ];
    let two = vec![
        note_on(2 * QUARTER, 0, 64, 80),
        note_off(QUARTER, 0, 64),
        end_of_track(0),
    ];
    let data = bytes(Format::Parallel, vec![one, two]);

    let options = ImportOptions {
        layout: StaffLayout::ChannelsBecomeStaves,
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("two tracks on one channel");

    assert_eq!(score.parts.len(), 1);
    assert_eq!(score.parts[0].name.as_deref(), Some("Channel 1"));
    let events: usize = score.parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices[0].events)
        .filter(|e| matches!(e, Event::Chord(_)))
        .count();
    assert_eq!(events, 2);
}

#[test]
fn set_key_and_time_override_the_file() {
    let events = vec![
        time_signature(0, 3, 2),
        key_signature(0, 2),
        note_on(0, 0, 60, 80),
        note_off(QUARTER, 0, 60),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        key: KeyChoice::Set(Key::Fifths(-1)),
        time: TimeChoice::Set(TimeSignature::new(4, 4)),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("overridden key and time");

    let measure = &score.parts[0].staves[0].measures[0];
    assert_eq!(measure.attributes.time, Some(TimeSignature::new(4, 4)));
    assert_eq!(measure.attributes.key, Some(Key::Fifths(-1)));
}

#[test]
fn a_sharp_in_c_major_prints_a_sharp() {
    let events = vec![
        time_signature(0, 4, 2),
        note_on(0, 0, 68, 80), // G#4, in the file's default key of C major
        note_off(QUARTER, 0, 68),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);
    let score = otofu_midi::import(&data, &ImportOptions::default()).expect("a G# in C major");

    let pitch = first_chord_pitch(&score, 0, 0);
    assert_eq!(pitch.step, Step::G);
    assert_eq!(pitch.alter_quarters, 2);
    assert_eq!(
        first_chord_accidental(&score, 0, 0),
        Some(Accidental::Sharp)
    );
}

#[test]
fn a_natural_against_a_sharp_signature_prints_a_natural() {
    let events = vec![
        time_signature(0, 4, 2),
        key_signature(0, 1),   // G major
        note_on(0, 0, 65, 80), // F4 natural, sharp by the signature
        note_off(QUARTER, 0, 65),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);
    let score =
        otofu_midi::import(&data, &ImportOptions::default()).expect("an F natural in G major");

    let pitch = first_chord_pitch(&score, 0, 0);
    assert_eq!(pitch.step, Step::F);
    assert_eq!(pitch.alter_quarters, 0);
    assert_eq!(
        first_chord_accidental(&score, 0, 0),
        Some(Accidental::Natural)
    );
}

#[test]
fn smpte_division_is_not_supported() {
    let events = vec![
        note_on(0, 0, 60, 80),
        note_off(QUARTER, 0, 60),
        end_of_track(0),
    ];
    let data = bytes_timed(
        Format::SingleTrack,
        Timing::Timecode(midly::Fps::Fps25, 40),
        vec![events],
    );

    let error = otofu_midi::import(&data, &ImportOptions::default()).unwrap_err();
    assert!(matches!(error, MidiError::SmpteTiming));
}

#[test]
fn include_voice_two_splits_a_held_bass_from_a_moving_melody() {
    let data = held_bass_under_quarters();
    let score = otofu_midi::import(&data, &voice_two_options())
        .expect("a held bass under four moving quarters");

    assert_eq!(score.parts.len(), 1);
    assert_eq!(
        score.parts[0].staves.len(),
        1,
        "every key is at or above 48, so this stays one treble staff"
    );

    let measure = &score.parts[0].staves[0].measures[0];
    assert_eq!(measure.voices.len(), 2);

    let voice_one = chords(&score, 0, 0, 0, 1);
    assert_eq!(voice_one.len(), 4, "the four moving quarters");
    for chord in &voice_one {
        assert_eq!(chord.stem, StemDirection::Up);
    }

    let voice_two = chords(&score, 0, 0, 0, 2);
    assert_eq!(voice_two.len(), 1, "the held bass, unbroken");
    assert_eq!(voice_two[0].notes[0].pitch().unwrap().midi_number(), 48);
    assert_eq!(voice_two[0].duration, Duration::new(NoteValue::Whole));
    assert_eq!(voice_two[0].stem, StemDirection::Down);

    let problems = otofu_document::lint(&score);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn without_include_voice_two_the_held_bass_stays_one_voice() {
    let data = held_bass_under_quarters();
    let score = otofu_midi::import(&data, &ImportOptions::default())
        .expect("a held bass under four moving quarters, single-voice by default");

    let measure = &score.parts[0].staves[0].measures[0];
    assert_eq!(measure.voices.len(), 1);
    for event in &measure.voices[0].events {
        if let Event::Chord(chord) = event {
            assert_eq!(chord.stem, StemDirection::Automatic);
        }
    }
}

#[test]
fn a_held_bass_starting_in_the_second_bar_splits_only_from_there() {
    // Bar 1 is a single quarter with nothing to overlap it; bar 2 starts a
    // bass note held across into bar 3 under four moving quarters, so this
    // also exercises resolving a tie that lies entirely in voice 2.
    let events = vec![
        time_signature(0, 4, 2),
        note_on(0, 0, 60, 80),
        note_off(QUARTER, 0, 60),
        note_on(3 * QUARTER, 0, 48, 80),
        note_on(0, 0, 72, 80),
        note_off(QUARTER, 0, 72),
        note_on(0, 0, 74, 80),
        note_off(QUARTER, 0, 74),
        note_on(0, 0, 76, 80),
        note_off(QUARTER, 0, 76),
        note_on(0, 0, 77, 80),
        note_off(QUARTER, 0, 77),
        note_off(2 * QUARTER, 0, 48),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);
    let score = otofu_midi::import(&data, &voice_two_options())
        .expect("a bar of melody followed by a bass held under moving quarters");

    let staff = &score.parts[0].staves[0];
    assert_eq!(
        staff.measures[0].voices.len(),
        1,
        "bar 1 has no overlap yet"
    );
    assert_eq!(
        staff.measures[1].voices.len(),
        2,
        "bar 2 splits into two voices"
    );

    assert_eq!(score.parts[0].spanners.len(), 1);
    assert_eq!(
        score.parts[0].spanners[0].kind,
        otofu_model::SpannerKind::Tie
    );

    let problems = otofu_document::lint(&score);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn voice_two_accidentals_are_tracked_independently_of_voice_one() {
    let events = vec![
        time_signature(0, 4, 2),
        note_on(0, 0, 61, 80), // held bass, C#4
        note_on(0, 0, 73, 80), // melody, C#5
        note_off(QUARTER, 0, 73),
        note_on(0, 0, 74, 80), // melody, D5 natural
        note_off(QUARTER, 0, 74),
        note_on(0, 0, 73, 80), // melody, C#5 again — already in force
        note_off(QUARTER, 0, 73),
        note_on(0, 0, 76, 80), // melody, E5
        note_off(QUARTER, 0, 76),
        note_off(0, 0, 61),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);
    let score = otofu_midi::import(&data, &voice_two_options())
        .expect("a held sharp bass under a melody that repeats a sharp");

    let voice_one = chords(&score, 0, 0, 0, 1);
    let voice_two = chords(&score, 0, 0, 0, 2);
    assert_eq!(voice_one[0].notes[0].accidental, Some(Accidental::Sharp));
    assert_eq!(voice_one[1].notes[0].accidental, None);
    assert_eq!(voice_one[2].notes[0].accidental, None);
    assert_eq!(voice_two[0].notes[0].accidental, Some(Accidental::Sharp));

    let problems = otofu_document::lint(&score);
    assert!(problems.is_empty(), "{problems:?}");
}

/// A 20-tick F#4 (well under the default sixteenth-note grid at PPQ 480)
/// immediately followed by a quarter note at C4.
fn short_note_before_a_quarter() -> Vec<u8> {
    let events = vec![
        time_signature(0, 4, 2),
        note_on(0, 0, 66, 80),
        note_off(20, 0, 66),
        note_on(0, 0, 60, 80),
        note_off(QUARTER, 0, 60),
        end_of_track(0),
    ];
    bytes(Format::SingleTrack, vec![events])
}

#[test]
fn allow_grace_notes_attaches_a_slashed_eighth_that_carries_its_own_accidental() {
    let data = short_note_before_a_quarter();
    let score = otofu_midi::import(&data, &grace_options(GraceNotes::Allow))
        .expect("a short note before a quarter, with grace notes allowed");

    let voice = chords(&score, 0, 0, 0, 1);
    assert_eq!(
        voice.len(),
        1,
        "the short note becomes a grace, not an event of its own"
    );

    let quarter = voice[0];
    assert_eq!(quarter.notes[0].pitch().unwrap().midi_number(), 60);
    assert_eq!(quarter.graces.len(), 1);
    let grace = &quarter.graces[0];
    assert!(grace.slash);
    assert_eq!(grace.value, NoteValue::Eighth);
    let grace_pitch = grace.notes[0].pitch().unwrap();
    assert_eq!(grace_pitch.step, Step::F);
    assert_eq!(grace_pitch.alter_quarters, 2);
    assert_eq!(grace.notes[0].accidental, Some(Accidental::Sharp));

    let problems = otofu_document::lint(&score);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn remove_grace_notes_drops_the_short_note_without_an_extra_event() {
    let data = short_note_before_a_quarter();
    let score = otofu_midi::import(&data, &grace_options(GraceNotes::Remove))
        .expect("a short note before a quarter, with grace notes removed");

    let voice = chords(&score, 0, 0, 0, 1);
    assert_eq!(voice.len(), 1, "the dropped note leaves no event behind");
    assert_eq!(voice[0].notes[0].pitch().unwrap().midi_number(), 60);
    assert!(voice[0].graces.is_empty());
}

#[test]
fn a_grace_in_voice_two_attaches_to_its_principal_there() {
    // A whole note (72) holds across the bar in voice 1 while four quarters
    // (48, 50, 52, 53) move in voice 2; a short note just before the second
    // quarter is a grace candidate whose principal (50) lands in voice 2, so
    // that is where the grace must end up.
    let events = vec![
        time_signature(0, 4, 2),
        note_on(0, 0, 72, 80),
        note_on(0, 0, 48, 80),
        note_on(QUARTER - 20, 0, 49, 80),
        note_off(20, 0, 49),
        note_off(0, 0, 48),
        note_on(0, 0, 50, 80),
        note_off(QUARTER, 0, 50),
        note_on(0, 0, 52, 80),
        note_off(QUARTER, 0, 52),
        note_on(0, 0, 53, 80),
        note_off(QUARTER, 0, 53),
        note_off(0, 0, 72),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);
    let score = otofu_midi::import(&data, &grace_and_voice_two_options(GraceNotes::Allow))
        .expect("a held whole note against four moving quarters with a grace among them");

    let voice_one = chords(&score, 0, 0, 0, 1);
    assert_eq!(voice_one.len(), 1, "the held whole note, unbroken");
    assert!(voice_one[0].graces.is_empty());

    let voice_two = chords(&score, 0, 0, 0, 2);
    assert_eq!(voice_two.len(), 4, "the four moving quarters");
    assert_eq!(voice_two[0].graces.len(), 0);
    assert_eq!(
        voice_two[1].graces.len(),
        1,
        "the grace's principal is the first note after it, 50"
    );

    let problems = otofu_document::lint(&score);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn default_import_options_serialise_to_todays_shape() {
    let json = serde_json::to_value(ImportOptions::default()).unwrap();
    assert_eq!(json["layout"], serde_json::json!("TracksBecomeStaves"));
    assert_eq!(json["key"], serde_json::json!("UseTheFiles"));
    assert_eq!(
        json["percussion"],
        serde_json::json!({"create": false, "channels": [9]})
    );
}

#[test]
fn options_saved_before_percussion_existed_still_load_with_todays_default() {
    let empty: ImportOptions = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, ImportOptions::default());

    // A pre-existing options object never carried a `percussion` field.
    let mut pre_existing = serde_json::to_value(ImportOptions::default()).unwrap();
    pre_existing.as_object_mut().unwrap().remove("percussion");
    let pre_existing: ImportOptions = serde_json::from_value(pre_existing).unwrap();
    assert_eq!(pre_existing, ImportOptions::default());
}

#[test]
fn a_set_track_to_staff_list_round_trips_through_serde() {
    let layout = StaffLayout::SetTrackToStaffList(vec![StaffMapping {
        tracks: vec![0, 1],
        channels: vec![2],
        filter: Some(KeyRange { low: 40, high: 80 }),
        split: Split::Fixed(vec![KeyRange { low: 60, high: 127 }]),
        name: Some("Strings".to_string()),
        transpose: Some(Transpose {
            chromatic: -2,
            diatonic: -1,
            octave_change: 0,
        }),
        clef: ClefChoice::Clef(Clef::ALTO),
        percussion: true,
    }]);

    let json = serde_json::to_string(&layout).unwrap();
    let round_tripped: StaffLayout = serde_json::from_str(&json).unwrap();
    assert_eq!(round_tripped, layout);
}

/// Pins the exact JSON shape of every type the Track/Channel Mapping dialog
/// crosses to TypeScript as, so the hand-written types in `commands.ts` do
/// not silently drift from what serde actually produces.
#[test]
fn mapping_types_serialise_to_the_shape_the_web_types_expect() {
    assert_eq!(
        serde_json::to_value(KeyRange { low: 40, high: 80 }).unwrap(),
        serde_json::json!({"low": 40, "high": 80})
    );

    assert_eq!(serde_json::to_value(Split::None).unwrap(), "None");
    assert_eq!(
        serde_json::to_value(Split::Fixed(vec![KeyRange { low: 60, high: 127 }])).unwrap(),
        serde_json::json!({"Fixed": [{"low": 60, "high": 127}]})
    );
    assert_eq!(
        serde_json::to_value(Split::Multiple(3)).unwrap(),
        serde_json::json!({"Multiple": 3})
    );
    assert_eq!(
        serde_json::to_value(Split::HandWidth { span: 14 }).unwrap(),
        serde_json::json!({"HandWidth": {"span": 14}})
    );

    assert_eq!(
        serde_json::to_value(Clef::ALTO).unwrap(),
        serde_json::json!({"shape": "C", "line": 3, "octave_change": 0})
    );

    assert_eq!(
        serde_json::to_value(ClefChoice::ByRegister).unwrap(),
        "ByRegister"
    );
    assert_eq!(
        serde_json::to_value(ClefChoice::Clef(Clef::TREBLE)).unwrap(),
        serde_json::json!({"Clef": {"shape": "G", "line": 2, "octave_change": 0}})
    );

    assert_eq!(
        serde_json::to_value(Transpose {
            chromatic: -2,
            diatonic: -1,
            octave_change: 0,
        })
        .unwrap(),
        serde_json::json!({"chromatic": -2, "diatonic": -1, "octave_change": 0})
    );

    let mapping = StaffMapping {
        tracks: vec![0, 1],
        channels: vec![2],
        filter: Some(KeyRange { low: 40, high: 80 }),
        split: Split::Fixed(vec![KeyRange { low: 60, high: 127 }]),
        name: Some("Strings".to_string()),
        transpose: Some(Transpose {
            chromatic: -2,
            diatonic: -1,
            octave_change: 0,
        }),
        clef: ClefChoice::Clef(Clef::ALTO),
        percussion: true,
    };
    assert_eq!(
        serde_json::to_value(&mapping).unwrap(),
        serde_json::json!({
            "tracks": [0, 1],
            "channels": [2],
            "filter": {"low": 40, "high": 80},
            "split": {"Fixed": [{"low": 60, "high": 127}]},
            "name": "Strings",
            "transpose": {"chromatic": -2, "diatonic": -1, "octave_change": 0},
            "clef": {"Clef": {"shape": "C", "line": 3, "octave_change": 0}},
            "percussion": true,
        })
    );

    assert_eq!(
        serde_json::to_value(StaffLayout::SetTrackToStaffList(vec![mapping])).unwrap()["SetTrackToStaffList"]
            [0]["tracks"],
        serde_json::json!([0, 1])
    );
}

#[test]
fn summary_reports_every_track_that_has_notes_and_skips_one_that_does_not() {
    let mut piano = vec![track_name(0, "Piano")];
    piano.extend(quarter(0, 60));
    piano.extend(quarter(0, 72));
    piano.push(end_of_track(0));

    let mut unnamed = vec![
        note_on(0, 0, 40, 80),
        note_off(QUARTER, 0, 40),
        note_on(0, 9, 38, 80),
        note_off(QUARTER, 9, 38),
    ];
    unnamed.push(end_of_track(0));

    let silent = vec![end_of_track(0)];

    let data = bytes(Format::Parallel, vec![piano, unnamed, silent]);
    let summary = otofu_midi::summary(&data).expect("a two-track file with notes");

    assert_eq!(summary.tracks.len(), 2, "the silent track is not listed");

    assert_eq!(summary.tracks[0].index, 0);
    assert_eq!(summary.tracks[0].name.as_deref(), Some("Piano"));
    assert_eq!(summary.tracks[0].channels, vec![0]);
    assert_eq!(summary.tracks[0].lowest, 60);
    assert_eq!(summary.tracks[0].highest, 72);
    assert_eq!(summary.tracks[0].notes, 2);

    assert_eq!(summary.tracks[1].index, 1);
    assert_eq!(summary.tracks[1].name, None);
    assert_eq!(summary.tracks[1].channels, vec![0, 9]);
    assert_eq!(summary.tracks[1].lowest, 38);
    assert_eq!(summary.tracks[1].highest, 40);
    assert_eq!(summary.tracks[1].notes, 2);
}

/// A C major scale, written with no key signature meta event, so the file's
/// own default (Use the File's, which opens in C major) and an inferred key
/// agree without either being a special case of the other.
fn c_major_scale_bytes() -> Vec<u8> {
    let scale = [60u8, 62, 64, 65, 67, 69, 71, 72];
    let mut events = vec![time_signature(0, 4, 2)];
    for &key in &scale {
        events.extend(quarter(0, key));
    }
    events.push(end_of_track(0));
    bytes(Format::SingleTrack, vec![events])
}

#[test]
fn inferring_a_c_major_scale_matches_the_files_own_default_key() {
    let data = c_major_scale_bytes();

    let default_score =
        serde_json::to_value(otofu_midi::import(&data, &ImportOptions::default()).unwrap())
            .unwrap();

    let infer_options = ImportOptions {
        key: KeyChoice::InferFromTheFile,
        ..ImportOptions::default()
    };
    let infer_score =
        serde_json::to_value(otofu_midi::import(&data, &infer_options).unwrap()).unwrap();
    assert_eq!(infer_score, default_score);
}

/// An empty `SetTrackToStaffList` has no row to match any note, so it yields
/// the same "nothing to write" error as a silent file — no fallback to
/// Tracks Become Staves.
#[test]
fn a_set_track_to_staff_list_with_no_rows_yields_no_notes() {
    let data = c_major_scale_bytes();

    let list_options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![]),
        ..ImportOptions::default()
    };
    let error = otofu_midi::import(&data, &list_options).unwrap_err();
    assert!(matches!(error, MidiError::NoNotes));
}

/// `bars` bars of 4/4 quarters cycling through `scale`, on channel 0.
fn bars_of_scale(scale: &[u8], bars: usize) -> Vec<TrackEvent<'static>> {
    let mut events = Vec::new();
    for i in 0..bars * 4 {
        events.extend(quarter(0, scale[i % scale.len()]));
    }
    events
}

/// Import options with Key Signature set to Infer from the File.
fn infer_options() -> ImportOptions {
    ImportOptions {
        key: KeyChoice::InferFromTheFile,
        ..ImportOptions::default()
    }
}

#[test]
fn a_c_major_scale_over_two_bars_infers_fifths_zero_with_no_other_change() {
    let scale = [60u8, 62, 64, 65, 67, 69, 71, 72];
    let mut events = vec![time_signature(0, 4, 2)];
    events.extend(bars_of_scale(&scale, 2));
    events.push(end_of_track(0));
    let data = bytes(Format::SingleTrack, vec![events]);

    let score = otofu_midi::import(&data, &infer_options()).expect("a C major scale");
    assert_eq!(key_changes(&score, 0, 0), vec![(0, Key::Fifths(0))]);
}

#[test]
fn a_g_major_scale_infers_one_sharp() {
    let scale = [67u8, 69, 71, 72, 74, 76, 78, 79]; // G A B C D E F# G
    let mut events = vec![time_signature(0, 4, 2)];
    events.extend(bars_of_scale(&scale, 2));
    events.push(end_of_track(0));
    let data = bytes(Format::SingleTrack, vec![events]);

    let score = otofu_midi::import(&data, &infer_options()).expect("a G major scale");
    assert_eq!(key_changes(&score, 0, 0), vec![(0, Key::Fifths(1))]);
}

#[test]
fn an_f_major_scale_infers_one_flat_and_spells_its_b_flat() {
    let scale = [65u8, 67, 69, 70, 72, 74, 76, 77]; // F G A Bb C D E F
    let mut events = vec![time_signature(0, 4, 2)];
    events.extend(bars_of_scale(&scale, 2));
    events.push(end_of_track(0));
    let data = bytes(Format::SingleTrack, vec![events]);

    let score = otofu_midi::import(&data, &infer_options()).expect("an F major scale");
    assert_eq!(key_changes(&score, 0, 0), vec![(0, Key::Fifths(-1))]);

    let pitches = chord_pitches(&score, 0, 0);
    let b_flat = pitches[3]; // the fourth scale degree, key 70
    assert_eq!(b_flat.step, Step::B);
    assert_eq!(b_flat.alter_quarters, -2);
}

#[test]
fn an_a_natural_minor_scale_infers_its_relative_majors_signature() {
    let scale = [57u8, 59, 60, 62, 64, 65, 67, 69]; // A B C D E F G A
    let mut events = vec![time_signature(0, 4, 2)];
    events.extend(bars_of_scale(&scale, 2));
    events.push(end_of_track(0));
    let data = bytes(Format::SingleTrack, vec![events]);

    let score = otofu_midi::import(&data, &infer_options()).expect("an A minor scale");
    assert_eq!(key_changes(&score, 0, 0), vec![(0, Key::Fifths(0))]);
}

#[test]
fn a_b_major_scale_infers_five_sharps() {
    let scale = [71u8, 73, 75, 76, 78, 80, 82, 83]; // B C# D# E F# G# A# B
    let mut events = vec![time_signature(0, 4, 2)];
    events.extend(bars_of_scale(&scale, 2));
    events.push(end_of_track(0));
    let data = bytes(Format::SingleTrack, vec![events]);

    let score = otofu_midi::import(&data, &infer_options()).expect("a B major scale");
    assert_eq!(key_changes(&score, 0, 0), vec![(0, Key::Fifths(5))]);
}

#[test]
fn an_f_sharp_major_scale_folds_to_six_sharps_never_seven_flats() {
    let scale = [66u8, 68, 70, 71, 73, 75, 77, 78]; // F# G# A# B C# D# E# F#
    let mut events = vec![time_signature(0, 4, 2)];
    events.extend(bars_of_scale(&scale, 2));
    events.push(end_of_track(0));
    let data = bytes(Format::SingleTrack, vec![events]);

    let score = otofu_midi::import(&data, &infer_options()).expect("an F# major scale");
    assert_eq!(key_changes(&score, 0, 0), vec![(0, Key::Fifths(6))]);
}

/// `bars_each` bars of a C major scale followed by `bars_each` bars of an E
/// major scale, in 4/4 — long enough on each side that the change-detection
/// margin and hold have room to confirm a real modulation.
fn c_then_e_bytes(bars_each: usize) -> Vec<u8> {
    let c_major = [60u8, 62, 64, 65, 67, 69, 71, 72];
    let e_major = [64u8, 66, 68, 69, 71, 73, 75, 76]; // E F# G# A B C# D# E
    let mut events = vec![time_signature(0, 4, 2)];
    events.extend(bars_of_scale(&c_major, bars_each));
    events.extend(bars_of_scale(&e_major, bars_each));
    events.push(end_of_track(0));
    bytes(Format::SingleTrack, vec![events])
}

#[test]
fn a_long_modulation_from_c_to_e_major_changes_once_around_the_seam() {
    let data = c_then_e_bytes(24);

    let score = otofu_midi::import(&data, &infer_options()).expect("a modulation from C to E");
    let changes = key_changes(&score, 0, 0);
    assert_eq!(changes.len(), 2, "one change beside measure 0's own key");
    assert_eq!(changes[0], (0, Key::Fifths(0)));
    assert_eq!(changes[1].1, Key::Fifths(4));
    assert!(
        (24..=26).contains(&changes[1].0),
        "expected the change around the seam (measure 24), got {}",
        changes[1].0
    );
}

/// `c_bars` bars of a C major scale followed by `e_bars` bars of an E major
/// scale — an uneven-length sibling of [`c_then_e_bytes`] for the
/// end-of-piece rule, whose short second run needs enough bars past the seam
/// to leave a confirmed streak, not just an equal split.
fn c_then_e_bytes_uneven(c_bars: usize, e_bars: usize) -> Vec<u8> {
    let c_major = [60u8, 62, 64, 65, 67, 69, 71, 72];
    let e_major = [64u8, 66, 68, 69, 71, 73, 75, 76]; // E F# G# A B C# D# E
    let mut events = vec![time_signature(0, 4, 2)];
    events.extend(bars_of_scale(&c_major, c_bars));
    events.extend(bars_of_scale(&e_major, e_bars));
    events.push(end_of_track(0));
    bytes(Format::SingleTrack, vec![events])
}

#[test]
fn a_short_modulation_that_reaches_the_end_is_written_anyway() {
    // The window straddling the seam (measure 8's own window still carries
    // real weight from the C major side) keeps measure 8 itself from
    // clearing the change margin, so an even 8+8 split confirms only 7
    // measures of E; one more bar past the seam is enough to leave a
    // confirmed run of 8 that still reaches the last measure.
    let data = c_then_e_bytes_uneven(8, 9);

    let score = otofu_midi::import(&data, &infer_options()).expect("a short modulation to E");
    let changes = key_changes(&score, 0, 0);
    assert_eq!(
        changes.len(),
        2,
        "the E major run reaches the last measure with at least 8 confirmed, so it is \
         written even though it never reaches the 16-measure hold"
    );
    assert_eq!(changes[0], (0, Key::Fifths(0)));
    assert_eq!(changes[1].1, Key::Fifths(4));
    assert!(
        (7..=10).contains(&changes[1].0),
        "expected the change around the seam (measure 8), got {}",
        changes[1].0
    );
}

/// 16 bars of a C major scale, 8 bars of an E major scale, then 16 more bars
/// of C major: a bridge that returns before the piece ends.
fn c_bridge_e_bytes(c_bars: usize, bridge_bars: usize) -> Vec<u8> {
    let c_major = [60u8, 62, 64, 65, 67, 69, 71, 72];
    let e_major = [64u8, 66, 68, 69, 71, 73, 75, 76]; // E F# G# A B C# D# E
    let mut events = vec![time_signature(0, 4, 2)];
    events.extend(bars_of_scale(&c_major, c_bars));
    events.extend(bars_of_scale(&e_major, bridge_bars));
    events.extend(bars_of_scale(&c_major, c_bars));
    events.push(end_of_track(0));
    bytes(Format::SingleTrack, vec![events])
}

#[test]
fn a_bridge_shorter_than_the_hold_writes_no_change() {
    let data = c_bridge_e_bytes(16, 8);

    let score = otofu_midi::import(&data, &infer_options()).expect("a 16+8+16 bridge");
    assert_eq!(
        key_changes(&score, 0, 0),
        vec![(0, Key::Fifths(0))],
        "the bridge is shorter than the 16-measure hold and C major retakes the lead \
         well before the piece ends, so nothing beside measure 0 is written"
    );
}

#[test]
fn two_silent_bars_then_g_major_infers_the_key_at_measure_zero() {
    let scale = [67u8, 69, 71, 72, 74, 76, 78, 79]; // G A B C D E F# G
    let mut events = vec![time_signature(0, 4, 2)];
    // Two bars of silence: the first note starts eight quarters in.
    let silent_ticks = 2 * 4 * QUARTER;
    let mut scale_events = bars_of_scale(&scale, 1);
    scale_events[0].delta = u28::from(silent_ticks);
    events.extend(scale_events);
    events.push(end_of_track(0));
    let data = bytes(Format::SingleTrack, vec![events]);

    let score = otofu_midi::import(&data, &infer_options()).expect("two silent bars then G major");
    assert_eq!(key_changes(&score, 0, 0), vec![(0, Key::Fifths(1))]);
}

#[test]
fn percussion_only_notes_infer_c_major() {
    let mut events = vec![time_signature(0, 4, 2)];
    events.extend(
        bars_of_scale(&[36u8, 38, 42, 46, 41, 43, 45, 49], 2)
            .into_iter()
            .map(|mut event| {
                if let TrackEventKind::Midi { channel, .. } = &mut event.kind {
                    *channel = u4::from(9);
                }
                event
            }),
    );
    events.push(end_of_track(0));
    let data = bytes(Format::SingleTrack, vec![events]);

    let score = otofu_midi::import(&data, &infer_options()).expect("channel-9-only notes");
    assert_eq!(key_changes(&score, 0, 0), vec![(0, Key::Fifths(0))]);
}

#[test]
fn inferred_keys_matches_what_build_wrote() {
    let data = c_then_e_bytes(24);

    let options = infer_options();
    let score = otofu_midi::import(&data, &options).expect("a modulation from C to E");
    let from_build = key_changes(&score, 0, 0);

    let from_public_fn = otofu_midi::inferred_keys(&data, &options).expect("the same file");
    assert_eq!(from_public_fn, from_build);
}

#[test]
fn a_channel_ten_track_becomes_a_percussion_staff_with_the_tables_heads() {
    let mut piano = vec![track_name(0, "Piano")];
    piano.extend(quarter(0, 60));
    piano.push(end_of_track(0));

    let mut drums = vec![track_name(0, "Drums")];
    for key in [36u8, 42, 46, 80] {
        drums.extend(quarter(9, key));
    }
    drums.push(end_of_track(0));

    let data = bytes(Format::Parallel, vec![piano, drums]);
    let score =
        otofu_midi::import(&data, &percussion_options()).expect("a piano track and a drum track");

    assert_eq!(score.parts.len(), 2);
    assert_eq!(score.parts[1].staves.len(), 1, "one five-line staff");
    assert_eq!(
        score.parts[1].staves[0].measures[0].attributes.clef,
        Some(Clef::PERCUSSION)
    );

    let drum_chords = staff_chords(&score, 1, 0);
    assert_eq!(drum_chords.len(), 4);
    let displays: Vec<_> = drum_chords
        .iter()
        .map(|chord| drum_display(&chord.notes[0]))
        .collect();
    assert_eq!(
        displays,
        vec![
            (Some((Step::F, 4)), NoteheadShape::Normal), // 36, bass drum
            (Some((Step::G, 5)), NoteheadShape::X),      // 42, closed hi-hat
            (Some((Step::G, 5)), NoteheadShape::CircleX), // 46, open hi-hat
            (None, NoteheadShape::X),                    // 80, unlisted
        ]
    );

    let problems = otofu_document::lint(&score);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn without_create_percussion_a_channel_ten_track_stays_pitched() {
    let mut piano = vec![track_name(0, "Piano")];
    piano.extend(quarter(0, 60));
    piano.push(end_of_track(0));

    let mut drums = vec![track_name(0, "Drums")];
    drums.extend(quarter(9, 36));
    drums.push(end_of_track(0));

    let data = bytes(Format::Parallel, vec![piano, drums]);
    let score = otofu_midi::import(&data, &ImportOptions::default())
        .expect("a piano track and a drum track, percussion off");

    assert_eq!(
        score.parts.len(),
        2,
        "one part per track, today's behaviour"
    );
    for part_index in 0..score.parts.len() {
        for chord in staff_chords(&score, part_index, 0) {
            assert!(
                chord.notes[0].pitch().is_some(),
                "every channel is read as pitched by default"
            );
        }
    }
}

#[test]
fn a_format_0_file_with_channel_ten_notes_writes_pitched_then_percussion() {
    let mut events = vec![time_signature(0, 4, 2)];
    events.extend(quarter(0, 60));
    events.extend(quarter(9, 38));
    events.push(end_of_track(0));

    let data = bytes(Format::SingleTrack, vec![events]);
    let score = otofu_midi::import(&data, &percussion_options())
        .expect("a format-0 file with a channel-10 note");

    assert_eq!(score.parts.len(), 2);
    assert_ne!(
        score.parts[0].staves[0].measures[0].attributes.clef,
        Some(Clef::PERCUSSION),
        "the pitched part comes first"
    );
    assert_eq!(
        score.parts[1].staves[0].measures[0].attributes.clef,
        Some(Clef::PERCUSSION)
    );
}

#[test]
fn a_set_key_signature_is_not_drawn_on_the_percussion_staff() {
    let mut piano = vec![track_name(0, "Piano")];
    piano.extend(quarter(0, 60));
    piano.extend(quarter(0, 62));
    piano.push(end_of_track(0));

    let mut drums = vec![track_name(0, "Drums")];
    drums.extend(quarter(9, 36));
    drums.extend(quarter(9, 38));
    drums.push(end_of_track(0));

    let data = bytes(Format::Parallel, vec![piano, drums]);
    let options = ImportOptions {
        key: KeyChoice::Set(Key::Fifths(3)),
        ..percussion_options()
    };
    let score = otofu_midi::import(&data, &options).expect("a piano track and a drum track");

    assert_eq!(
        score.parts[0].staves[0].measures[0].attributes.key,
        Some(Key::Fifths(3))
    );
    for measure in &score.parts[1].staves[0].measures {
        assert_eq!(
            measure.attributes.key, None,
            "a percussion staff never carries a key signature"
        );
    }
}

#[test]
fn a_track_with_only_percussion_notes_yields_one_named_percussion_part() {
    let mut piano = vec![track_name(0, "Piano")];
    piano.extend(quarter(0, 60));
    piano.push(end_of_track(0));

    let mut drums = vec![track_name(0, "Drums")];
    drums.extend(quarter(9, 36));
    drums.push(end_of_track(0));

    let data = bytes(Format::Parallel, vec![piano, drums]);
    let score = otofu_midi::import(&data, &percussion_options())
        .expect("a piano track and a drum-only track");

    assert_eq!(
        score.parts.len(),
        2,
        "the drum track yields no pitched part of its own"
    );
    assert_eq!(score.parts[1].name.as_deref(), Some("Drums"));
    assert_eq!(
        score.parts[1].staves[0].measures[0].attributes.clef,
        Some(Clef::PERCUSSION)
    );
}

#[test]
fn a_hi_hat_pattern_outranks_a_held_bass_drum_and_takes_voice_one() {
    const EIGHTH: u32 = QUARTER / 2;
    let events = vec![
        time_signature(0, 4, 2),
        note_on(0, 9, 36, 80), // held bass drum, a half note
        note_on(0, 9, 42, 80),
        note_off(EIGHTH, 9, 42),
        note_on(0, 9, 42, 80),
        note_off(EIGHTH, 9, 42),
        note_on(0, 9, 42, 80),
        note_off(EIGHTH, 9, 42),
        note_on(0, 9, 42, 80),
        note_off(EIGHTH, 9, 42),
        note_off(0, 9, 36),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);
    let score = otofu_midi::import(&data, &percussion_voice_two_options())
        .expect("a hi-hat pattern over a held bass drum");

    let voice_one = chords(&score, 0, 0, 0, 1);
    assert_eq!(voice_one.len(), 4, "the four hi-hat eighths");
    for chord in &voice_one {
        assert_eq!(
            drum_display(&chord.notes[0]),
            (Some((Step::G, 5)), NoteheadShape::X)
        );
    }

    let voice_two = chords(&score, 0, 0, 0, 2);
    assert_eq!(voice_two.len(), 1, "the held bass drum");
    assert_eq!(
        drum_display(&voice_two[0].notes[0]),
        (Some((Step::F, 4)), NoteheadShape::Normal)
    );

    let problems = otofu_document::lint(&score);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn a_row_merges_two_tracks_onto_one_part() {
    let one = vec![
        note_on(0, 0, 60, 80),
        note_off(QUARTER, 0, 60),
        end_of_track(0),
    ];
    let two = vec![
        note_on(2 * QUARTER, 0, 64, 80),
        note_off(QUARTER, 0, 64),
        end_of_track(0),
    ];
    let data = bytes(Format::Parallel, vec![one, two]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            tracks: vec![0, 1],
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("two tracks merged by one row");

    assert_eq!(score.parts.len(), 1);
    assert_eq!(
        staff_chords(&score, 0, 0).len(),
        2,
        "both tracks' notes land on the merged staff"
    );
}

#[test]
fn a_row_per_channel_splits_a_track_by_channel() {
    let events = vec![
        note_on(0, 0, 60, 80),
        note_off(QUARTER, 0, 60),
        note_on(0, 1, 64, 80),
        note_off(QUARTER, 1, 64),
        end_of_track(0),
    ];
    let data = bytes(Format::Parallel, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![
            StaffMapping {
                channels: vec![0],
                ..StaffMapping::default()
            },
            StaffMapping {
                channels: vec![1],
                ..StaffMapping::default()
            },
        ]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("one row per channel");

    assert_eq!(score.parts.len(), 2);
    assert_eq!(first_chord_pitch(&score, 0, 0).midi_number(), 60);
    assert_eq!(first_chord_pitch(&score, 1, 0).midi_number(), 64);
}

#[test]
fn a_filter_drops_a_note_outside_its_range() {
    let events = vec![
        note_on(0, 0, 48, 80),
        note_off(QUARTER, 0, 48),
        note_on(0, 0, 64, 80),
        note_off(QUARTER, 0, 64),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            filter: Some(KeyRange { low: 60, high: 72 }),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a filtered row");

    let pitches: Vec<_> = chord_pitches(&score, 0, 0)
        .iter()
        .map(|pitch| pitch.midi_number())
        .collect();
    assert_eq!(
        pitches,
        vec![64],
        "the key below the filter's low bound is dropped"
    );
}

#[test]
fn a_row_matching_nothing_yields_no_part_beside_one_that_matches() {
    let data = c_major_scale_bytes();

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![
            StaffMapping {
                // Channel 5 matches nothing on a single-channel file.
                channels: vec![5],
                ..StaffMapping::default()
            },
            StaffMapping::default(),
        ]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("one empty row beside one full row");

    assert_eq!(score.parts.len(), 1, "the empty row yields no part");
}

#[test]
fn an_explicit_clef_is_written_on_measure_zero() {
    let data = c_major_scale_bytes();

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            clef: ClefChoice::Clef(Clef::ALTO),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a row with an explicit clef");

    assert_eq!(
        score.parts[0].staves[0].measures[0].attributes.clef,
        Some(Clef::ALTO)
    );
}

#[test]
fn by_register_still_splits_a_wide_range_row_at_f3() {
    let events = vec![
        note_on(0, 0, 40, 80),
        note_off(QUARTER, 0, 40),
        note_on(0, 0, 76, 80),
        note_off(QUARTER, 0, 76),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping::default()]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a wide-range row");

    assert_eq!(
        score.parts[0].staves.len(),
        2,
        "ByRegister still splits at F3"
    );
    assert_eq!(
        score.parts[0].staves[0].measures[0].attributes.clef,
        Some(Clef::TREBLE)
    );
    assert_eq!(
        score.parts[0].staves[1].measures[0].attributes.clef,
        Some(Clef::BASS)
    );
}

#[test]
fn a_percussion_row_writes_an_unpitched_staff_with_no_key_signature() {
    let events = vec![
        note_on(0, 9, 38, 80),
        note_off(QUARTER, 9, 38),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        key: KeyChoice::Set(Key::Fifths(2)),
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            percussion: true,
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a percussion row");

    assert_eq!(
        score.parts[0].staves[0].measures[0].attributes.clef,
        Some(Clef::PERCUSSION)
    );
    for chord in staff_chords(&score, 0, 0) {
        assert!(matches!(
            chord.notes[0].placement,
            NotePlacement::Unpitched { .. }
        ));
    }
    for measure in &score.parts[0].staves[0].measures {
        assert_eq!(
            measure.attributes.key, None,
            "a percussion staff never carries a key signature"
        );
    }
}

#[test]
fn a_percussion_rows_split_lays_its_notes_across_percussion_staves() {
    let events = vec![
        note_on(0, 9, 46, 80), // open hi-hat, higher
        note_on(0, 9, 36, 80), // bass drum, lower
        note_off(QUARTER, 9, 46),
        note_off(0, 9, 36),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            channels: vec![9],
            percussion: true,
            split: Split::Multiple(2),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a split percussion row");

    assert_eq!(score.parts[0].staves.len(), 2, "one staff per split range");
    for staff in 0..2 {
        assert_eq!(
            score.parts[0].staves[staff].measures[0].attributes.clef,
            Some(Clef::PERCUSSION)
        );
        let chord = &staff_chords(&score, 0, staff)[0];
        assert!(matches!(
            chord.notes[0].placement,
            NotePlacement::Unpitched { .. }
        ));
    }
    assert_eq!(
        drum_display(&staff_chords(&score, 0, 0)[0].notes[0]),
        (Some((Step::G, 5)), NoteheadShape::CircleX),
        "the higher drum key (46, open hi-hat) goes to the top staff, same as a pitched \
         Multiple split"
    );
    assert_eq!(
        drum_display(&staff_chords(&score, 0, 1)[0].notes[0]),
        (Some((Step::F, 4)), NoteheadShape::Normal),
        "36, bass drum"
    );
}

#[test]
fn a_rows_name_overrides_the_tracks_own() {
    let mut track = vec![track_name(0, "Violoncello")];
    track.extend(quarter(0, 48));
    track.push(end_of_track(0));
    let data = bytes(Format::SingleTrack, vec![track]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            name: Some("Cello".to_string()),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a named row");

    assert_eq!(score.parts[0].name.as_deref(), Some("Cello"));
}

#[test]
fn an_invalid_row_fails_with_a_mapping_error() {
    let data = c_major_scale_bytes();

    let bad_layouts = [
        StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::Fixed(vec![]),
            ..StaffMapping::default()
        }]),
        StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::Multiple(1),
            ..StaffMapping::default()
        }]),
        StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            filter: Some(KeyRange { low: 70, high: 60 }),
            ..StaffMapping::default()
        }]),
    ];

    for layout in bad_layouts {
        let options = ImportOptions {
            layout,
            ..ImportOptions::default()
        };
        let error = otofu_midi::import(&data, &options).unwrap_err();
        assert!(matches!(error, MidiError::Mapping(_)));
    }
}

#[test]
fn a_transposed_row_shifts_notes_and_the_key_signature() {
    let data = c_major_scale_bytes();
    let transpose = Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    };

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            transpose: Some(transpose),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a transposed row");

    assert_eq!(score.parts[0].transpose, Some(transpose));
    assert_eq!(
        key_changes(&score, 0, 0),
        vec![(0, Key::Fifths(2))],
        "concert C written a semitone flat reads as D major"
    );
    let first = first_chord_pitch(&score, 0, 0);
    assert_eq!(first.step, Step::D);
    assert_eq!(first.octave, 4);
    assert_eq!(
        first.alter_quarters, 0,
        "the scale's first note, sounding 60, is written D4"
    );
}

#[test]
fn an_alto_transposition_writes_three_sharps() {
    let data = c_major_scale_bytes();

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            transpose: Some(Transpose {
                chromatic: -9,
                diatonic: -5,
                octave_change: 0,
            }),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("an alto-transposed row");

    assert_eq!(key_changes(&score, 0, 0), vec![(0, Key::Fifths(3))]);
}

#[test]
fn a_written_key_past_seven_sharps_wraps_to_its_flat_mirror() {
    let events = vec![
        note_on(0, 0, 60, 80),
        note_off(QUARTER, 0, 60),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        key: KeyChoice::Set(Key::Fifths(6)), // F-sharp major
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            transpose: Some(Transpose {
                chromatic: -2, // a B-flat instrument
                diatonic: -1,
                octave_change: 0,
            }),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("F# major written for a B-flat row");

    assert_eq!(
        key_changes(&score, 0, 0),
        vec![(0, Key::Fifths(-4))],
        "8 sharps wraps to 4 flats (A-flat major), not clamping at 7"
    );
}

#[test]
fn a_written_key_past_seven_flats_wraps_the_other_way() {
    let events = vec![
        note_on(0, 0, 60, 80),
        note_off(QUARTER, 0, 60),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        key: KeyChoice::Set(Key::Fifths(5)), // B major
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            transpose: Some(Transpose {
                chromatic: -9, // an E-flat alto instrument
                diatonic: -5,
                octave_change: 0,
            }),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("B major written for an E-flat row");

    assert_eq!(key_changes(&score, 0, 0), vec![(0, Key::Fifths(-4))]);
}

#[test]
fn an_octave_change_shifts_notes_but_leaves_the_key_alone() {
    let events = vec![
        note_on(0, 0, 48, 80),
        note_off(QUARTER, 0, 48),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            transpose: Some(Transpose {
                chromatic: 0,
                diatonic: 0,
                octave_change: -1,
            }),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("an octave-shifted row");

    assert_eq!(
        key_changes(&score, 0, 0),
        vec![(0, Key::Fifths(0))],
        "no chromatic shift, so the key is untouched"
    );
    let pitch = first_chord_pitch(&score, 0, 0);
    assert_eq!(pitch.step, Step::C);
    assert_eq!(
        pitch.octave, 4,
        "sounding 48 written an octave up reads as C4"
    );
}

#[test]
fn a_note_transposed_outside_the_midi_range_is_dropped() {
    let events = vec![
        note_on(0, 0, 0, 80),
        note_off(QUARTER, 0, 0),
        note_on(0, 0, 127, 80),
        note_off(QUARTER, 0, 127),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            transpose: Some(Transpose {
                chromatic: 0,
                diatonic: 0,
                octave_change: -1,
            }),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("one note stays in range");

    assert_eq!(
        chord_pitches(&score, 0, 0).len(),
        1,
        "the note written at 139 falls outside 0..=127 and is dropped"
    );
}

#[test]
fn a_percussion_rows_transposition_is_ignored() {
    let events = vec![
        note_on(0, 9, 38, 80),
        note_off(QUARTER, 9, 38),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            percussion: true,
            transpose: Some(Transpose {
                chromatic: -2,
                diatonic: -1,
                octave_change: 0,
            }),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a percussion row with a transposition");

    let chord = &staff_chords(&score, 0, 0)[0];
    assert_eq!(
        chord.notes[0].placement,
        NotePlacement::Unpitched {
            display: Some((Step::C, 5)),
            sound: Some(38),
        },
        "the drum table reads the untransposed key 38, still a snare"
    );
}

/// Three single-note quarters, one to a range.
fn three_registered_notes() -> Vec<u8> {
    let events = vec![
        note_on(0, 0, 72, 80),
        note_off(QUARTER, 0, 72),
        note_on(0, 0, 55, 80),
        note_off(QUARTER, 0, 55),
        note_on(0, 0, 40, 80),
        note_off(QUARTER, 0, 40),
        end_of_track(0),
    ];
    bytes(Format::SingleTrack, vec![events])
}

#[test]
fn a_fixed_split_lays_out_three_registers_top_to_bottom() {
    let data = three_registered_notes();

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::Fixed(vec![
                KeyRange { low: 60, high: 127 },
                KeyRange { low: 48, high: 59 },
                KeyRange { low: 0, high: 47 },
            ]),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a three-way fixed split");

    assert_eq!(score.parts[0].staves.len(), 3);
    assert_eq!(first_chord_pitch(&score, 0, 0).midi_number(), 72);
    assert_eq!(first_chord_pitch(&score, 0, 1).midi_number(), 55);
    assert_eq!(first_chord_pitch(&score, 0, 2).midi_number(), 40);
    assert_eq!(
        score.parts[0].staves[0].measures[0].attributes.clef,
        Some(Clef::TREBLE)
    );
    assert_eq!(
        score.parts[0].staves[1].measures[0].attributes.clef,
        Some(Clef::TREBLE),
        "55 sits at or above 48, so its own staff reads treble"
    );
    assert_eq!(
        score.parts[0].staves[2].measures[0].attributes.clef,
        Some(Clef::BASS)
    );
}

#[test]
fn a_fixed_splits_ranges_sort_high_to_low_however_they_are_listed() {
    let data = three_registered_notes();

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            // Listed low-first; the staves still come out top to bottom.
            split: Split::Fixed(vec![
                KeyRange { low: 0, high: 47 },
                KeyRange { low: 48, high: 59 },
                KeyRange { low: 60, high: 127 },
            ]),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("ranges given low-first");

    assert_eq!(first_chord_pitch(&score, 0, 0).midi_number(), 72);
    assert_eq!(first_chord_pitch(&score, 0, 1).midi_number(), 55);
    assert_eq!(first_chord_pitch(&score, 0, 2).midi_number(), 40);
}

#[test]
fn a_note_in_no_fixed_range_goes_to_the_nearer_bound() {
    let events = vec![
        note_on(0, 0, 55, 80),
        note_off(QUARTER, 0, 55),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::Fixed(vec![
                KeyRange { low: 60, high: 127 },
                KeyRange { low: 0, high: 47 },
            ]),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a note between two ranges");

    assert_eq!(
        first_chord_pitch(&score, 0, 0).midi_number(),
        55,
        "55 is 5 from the upper range's low bound and 8 from the lower range's high bound"
    );
    for measure in &score.parts[0].staves[1].measures {
        for event in &measure.voices[0].events {
            assert!(
                matches!(event, Event::Rest(_)),
                "the range 55 did not land in still has a staff, filled with rests"
            );
        }
    }
}

#[test]
fn a_multiple_split_assigns_a_chord_top_to_bottom_and_overflows_to_the_last_staff() {
    let events = vec![
        note_on(0, 0, 60, 80),
        note_on(0, 0, 64, 80),
        note_on(0, 0, 67, 80),
        note_on(0, 0, 72, 80),
        note_off(QUARTER, 0, 60),
        note_off(0, 0, 64),
        note_off(0, 0, 67),
        note_off(0, 0, 72),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::Multiple(3),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a three-way multiple split");

    assert_eq!(score.parts[0].staves.len(), 3);
    assert_eq!(first_chord_pitch(&score, 0, 0).midi_number(), 72);
    assert_eq!(first_chord_pitch(&score, 0, 1).midi_number(), 67);
    let overflow = &staff_chords(&score, 0, 2)[0];
    let mut overflow_keys: Vec<_> = overflow
        .notes
        .iter()
        .map(|note| note.pitch().expect("pitched").midi_number())
        .collect();
    overflow_keys.sort_unstable();
    assert_eq!(
        overflow_keys,
        vec![60, 64],
        "the two lowest notes overflow onto the last staff, together"
    );
}

#[test]
fn a_multiple_split_group_of_one_note_leaves_the_other_staves_resting() {
    let events = vec![
        note_on(0, 0, 65, 80),
        note_off(QUARTER, 0, 65),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::Multiple(3),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a lone note under a multiple split");

    assert_eq!(first_chord_pitch(&score, 0, 0).midi_number(), 65);
    for staff in 1..3 {
        assert!(
            staff_chords(&score, 0, staff).is_empty(),
            "a staff no note reached stays a rest"
        );
    }
}

#[test]
fn a_multiple_splits_onset_group_tolerates_a_few_ticks_of_jitter() {
    let events = vec![
        note_on(0, 0, 60, 80),
        note_on(3, 0, 64, 80),
        note_off(QUARTER - 3, 0, 60),
        note_off(0, 0, 64),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::Multiple(2),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("two notes a few ticks apart");

    assert_eq!(
        first_chord_pitch(&score, 0, 0).midi_number(),
        64,
        "3 ticks is well inside one sixteenth-note step, so both notes are one group"
    );
    assert_eq!(first_chord_pitch(&score, 0, 1).midi_number(), 60);
}

#[test]
fn onset_grouping_anchors_at_the_earliest_onset_rather_than_a_fixed_grid() {
    // 478 and 482 straddle the sixteenth-note grid line at 480 (PPQ 480), so
    // flooring `onset / step` puts them in different sixteenths even though
    // they are 4 ticks apart; anchoring at the first onset keeps them one
    // group.
    let events = vec![
        note_on(478, 0, 60, 80),
        note_on(4, 0, 64, 80),
        note_off(QUARTER - 4, 0, 60),
        note_off(0, 0, 64),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::Multiple(2),
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options)
        .expect("onsets 478 and 482, either side of a grid line");

    assert_eq!(
        first_chord_pitch(&score, 0, 0).midi_number(),
        64,
        "one group of two, the higher note on top"
    );
    assert_eq!(first_chord_pitch(&score, 0, 1).midi_number(), 60);
}

#[test]
fn eighth_notes_do_not_pair_up_under_a_quarter_note_step() {
    const EIGHTH: u32 = QUARTER / 2;
    let events = vec![
        note_on(0, 0, 60, 80),
        note_off(EIGHTH, 0, 60),
        note_on(0, 0, 64, 80),
        note_off(EIGHTH, 0, 64),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::Multiple(2),
            ..StaffMapping::default()
        }]),
        quantisation: Settings {
            smallest_note_value: NoteValue::Quarter,
            ..Settings::default()
        },
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("two eighths a quarter-note step apart");

    assert!(
        staff_chords(&score, 0, 1).is_empty(),
        "each eighth anchors its own group under a quarter-note step, so nothing ever \
         reaches the lower staff"
    );
    assert_eq!(
        staff_chords(&score, 0, 0).len(),
        2,
        "two separate one-note events, not one two-note chord"
    );
}

/// A chord's notes at one staff, sorted for order-independent comparison.
fn sorted_chord_midi_numbers(chord: &otofu_model::Chord) -> Vec<i32> {
    let mut numbers: Vec<i32> = chord
        .notes
        .iter()
        .map(|note| note.pitch().expect("pitched").midi_number())
        .collect();
    numbers.sort_unstable();
    numbers
}

#[test]
fn a_hand_width_split_keeps_a_melody_above_an_alberti_bass() {
    const EIGHTH: u32 = QUARTER / 2;
    let events = vec![
        note_on(0, 0, 64, 80), // melody E4
        note_on(0, 0, 48, 80), // bass, eighth 1
        note_off(EIGHTH, 0, 48),
        note_on(0, 0, 55, 80), // bass, eighth 2
        note_off(EIGHTH, 0, 64),
        note_on(0, 0, 67, 80), // melody G4
        note_off(0, 0, 55),
        note_on(0, 0, 52, 80), // bass, eighth 3
        note_off(EIGHTH, 0, 52),
        note_on(0, 0, 55, 80), // bass, eighth 4
        note_off(EIGHTH, 0, 67),
        note_off(0, 0, 55),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::HandWidth { span: 14 },
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a melody over an Alberti bass");

    let top: Vec<i32> = chord_pitches(&score, 0, 0)
        .iter()
        .map(|pitch| pitch.midi_number())
        .collect();
    let bottom: Vec<i32> = chord_pitches(&score, 0, 1)
        .iter()
        .map(|pitch| pitch.midi_number())
        .collect();
    assert_eq!(
        top,
        vec![64, 67],
        "every melody note stays on the top staff"
    );
    assert_eq!(
        bottom,
        vec![48, 55, 52, 55],
        "every bass note stays on the bottom staff"
    );
}

#[test]
fn a_hand_width_split_puts_a_low_note_of_a_chord_on_the_bottom_staff_alone() {
    let events = vec![
        note_on(0, 0, 48, 80),
        note_on(0, 0, 64, 80),
        note_on(0, 0, 67, 80),
        note_on(0, 0, 72, 80),
        note_off(QUARTER, 0, 48),
        note_off(0, 0, 64),
        note_off(0, 0, 67),
        note_off(0, 0, 72),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::HandWidth { span: 14 },
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("one chord split by hand");

    assert_eq!(
        sorted_chord_midi_numbers(staff_chords(&score, 0, 1)[0]),
        vec![48],
        "48 is far nearer the left hand's rest than the right's"
    );
    assert_eq!(
        sorted_chord_midi_numbers(staff_chords(&score, 0, 0)[0]),
        vec![64, 67, 72]
    );
}

#[test]
fn a_hand_width_split_of_a_chromatic_scale_divides_near_the_middle() {
    let mut events = Vec::new();
    for key in 48..=72u8 {
        events.extend(quarter(0, key));
    }
    events.push(end_of_track(0));
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::HandWidth { span: 14 },
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a chromatic scale split by hand");

    let bottom: Vec<i32> = chord_pitches(&score, 0, 1)
        .iter()
        .map(|pitch| pitch.midi_number())
        .collect();
    let top: Vec<i32> = chord_pitches(&score, 0, 0)
        .iter()
        .map(|pitch| pitch.midi_number())
        .collect();
    assert_eq!(
        bottom,
        (48..=63).collect::<Vec<i32>>(),
        "the left centre clamps at 55, so 63 is still nearer it than the right's rest at 72"
    );
    assert_eq!(
        top,
        (64..=72).collect::<Vec<i32>>(),
        "64 is the first key nearer the right hand's rest than the clamped left centre"
    );
}

#[test]
fn a_hand_width_splits_reach_moves_a_note_held_too_far_from_a_chord() {
    let events = vec![
        note_on(0, 0, 79, 80), // a whole-note G5, alone
        note_on(QUARTER, 0, 60, 80),
        note_on(0, 0, 64, 80),
        note_off(QUARTER, 0, 60),
        note_off(0, 0, 64),
        note_off(2 * QUARTER, 0, 79),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::HandWidth { span: 14 },
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a chord under a held note");

    assert_eq!(
        sorted_chord_midi_numbers(staff_chords(&score, 0, 1)[0]),
        vec![60, 64],
        "64 first goes to the right hand (step 1), but 79 and 64 span 15, so reach moves it (step 3)"
    );
}

#[test]
fn a_hand_width_splits_overflow_loop_terminates_on_an_unsatisfiable_chord() {
    // Every pair among 40, 60 and 80 already spans 20 or more, so no
    // two-hand partition of this chord fits inside span 14 — step 2 sheds a
    // note from whichever hand is too wide, which can put the *other* hand
    // over span in turn. This chord cycles back to its starting split after
    // one full round, which is what the loop's termination guard exists for.
    let events = vec![
        note_on(0, 0, 40, 80),
        note_on(0, 0, 60, 80),
        note_on(0, 0, 80, 80),
        note_off(QUARTER, 0, 40),
        note_off(0, 0, 60),
        note_off(0, 0, 80),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::HandWidth { span: 14 },
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("an unsatisfiable chord terminates");

    let mut all_keys: Vec<i32> = sorted_chord_midi_numbers(staff_chords(&score, 0, 0)[0]);
    all_keys.extend(sorted_chord_midi_numbers(staff_chords(&score, 0, 1)[0]));
    all_keys.sort_unstable();
    assert_eq!(
        all_keys,
        vec![40, 60, 80],
        "every note still lands on one staff or the other"
    );
    assert_eq!(
        sorted_chord_midi_numbers(staff_chords(&score, 0, 1)[0]),
        vec![40],
        "40 is nearest the left hand's rest and never contested"
    );
    assert_eq!(
        sorted_chord_midi_numbers(staff_chords(&score, 0, 0)[0]),
        vec![60, 80],
        "60 and 80 both end up on the right hand — 20 apart, over span 14, since no pairing \
         of this chord avoids it"
    );
}

#[test]
fn a_hand_width_split_with_zero_span_fails_validation() {
    let data = c_major_scale_bytes();

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::HandWidth { span: 0 },
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let error = otofu_midi::import(&data, &options).unwrap_err();
    assert!(matches!(error, MidiError::Mapping(_)));
}

#[test]
fn a_hand_width_splits_untouched_hand_still_has_a_staff() {
    let events = vec![
        note_on(0, 0, 70, 80),
        note_off(QUARTER, 0, 70),
        note_on(0, 0, 74, 80),
        note_off(QUARTER, 0, 74),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::HandWidth { span: 14 },
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("two notes taken by one hand");

    assert_eq!(score.parts[0].staves.len(), 2);
    assert!(
        staff_chords(&score, 0, 1).is_empty(),
        "the left hand plays nothing, but its staff still exists, filled with rests"
    );
}

#[test]
fn a_hand_width_row_under_by_register_is_treble_over_bass_whatever_the_notes() {
    let events = vec![
        note_on(0, 0, 70, 80),
        note_off(QUARTER, 0, 70),
        note_on(0, 0, 74, 80),
        note_off(QUARTER, 0, 74),
        end_of_track(0),
    ];
    let data = bytes(Format::SingleTrack, vec![events]);

    let options = ImportOptions {
        layout: StaffLayout::SetTrackToStaffList(vec![StaffMapping {
            split: Split::HandWidth { span: 14 },
            clef: ClefChoice::ByRegister,
            ..StaffMapping::default()
        }]),
        ..ImportOptions::default()
    };
    let score = otofu_midi::import(&data, &options).expect("a hand-width row under ByRegister");

    assert_eq!(
        score.parts[0].staves[0].measures[0].attributes.clef,
        Some(Clef::TREBLE)
    );
    assert_eq!(
        score.parts[0].staves[1].measures[0].attributes.clef,
        Some(Clef::BASS),
        "the empty left staff still reads bass, unlike the other splits' empty-staff rule"
    );
}

#[test]
fn the_midi_format_reads_with_default_options() {
    let mut events = quarter(0, 60);
    events.push(end_of_track(0));
    let data = bytes(Format::SingleTrack, vec![events]);

    assert_eq!(otofu_midi::FORMAT.reads(), ["mid", "midi"]);
    assert!(otofu_midi::FORMAT.writes().is_empty());

    let imported = otofu_midi::FORMAT
        .read(&data)
        .expect("the format should read the file");
    let direct = otofu_midi::import(&data, &ImportOptions::default()).expect("a readable file");
    assert_eq!(format!("{:?}", imported.score), format!("{direct:?}"));
    assert_eq!(imported.layout, SourceLayout::default());
}

/// A track that sounds `channels` and has one note on each.
fn track_on(channels: &[u8]) -> Vec<TrackEvent<'static>> {
    let mut events = Vec::new();
    for &channel in channels {
        events.extend(quarter(channel, 60));
    }
    events.push(end_of_track(0));
    events
}

#[test]
fn default_mapping_gives_a_format_zero_file_one_row_per_channel() {
    let data = bytes(Format::SingleTrack, vec![track_on(&[0, 3])]);
    let summary = otofu_midi::summary(&data).expect("a format 0 file");

    let rows = otofu_midi::default_mapping(&summary);

    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].tracks, vec![0]);
    assert_eq!(rows[0].channels, vec![0]);
    assert_eq!(rows[1].tracks, vec![0]);
    assert_eq!(rows[1].channels, vec![3]);
    assert!(rows.iter().all(|row| !row.percussion));
}

#[test]
fn default_mapping_makes_a_channel_ten_track_percussion() {
    let mut piano = vec![track_name(0, "Piano")];
    piano.extend(track_on(&[0]));
    let mut drums = vec![track_name(0, "Drums")];
    drums.extend(track_on(&[9]));
    let mut mixed = track_on(&[0, 9]);
    mixed.insert(0, track_name(0, "Mixed"));
    let data = bytes(Format::Parallel, vec![piano, drums, mixed]);
    let summary = otofu_midi::summary(&data).expect("a three-track file");

    let rows = otofu_midi::default_mapping(&summary);

    assert_eq!(rows.len(), 3, "one row a track, channels left open");
    assert_eq!(rows[0].name.as_deref(), Some("Piano"));
    assert!(!rows[0].percussion);
    assert_eq!(rows[1].tracks, vec![1]);
    assert!(rows[1].channels.is_empty());
    assert!(rows[1].percussion);
    assert!(
        !rows[2].percussion,
        "channel 10 shared with another channel"
    );
}
