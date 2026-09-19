//! Builds small Standard MIDI Files in memory with `midly`'s own writer, then
//! checks what [`otofu_midi::import`] makes of them.

use midly::num::{u4, u7, u15, u28};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};

use otofu_midi::{ImportOptions, KeyChoice, MidiError, StaffLayout, TimeChoice};
use otofu_model::{Accidental, Event, Key, Pitch, Step, TimeSignature};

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
