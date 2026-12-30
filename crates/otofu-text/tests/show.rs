//! What `show` writes for a score.

use otofu_model::{
    Articulation, BarStyle, Barline, Beats, BreathShape, Chord, ChordKind, Clef, Direction,
    DirectionKind, Duration, Event, Grace, Hairpin, Harmony, HarmonyNote, Instrument,
    InstrumentSwitch, Key, Lyric, LyricAlign, Measure, Note, NotePlacement, NoteValue, Part, Pitch,
    Rest, Score, Spanner, SpannerKind, Staff, Step, Syllabic, TimeSignature, Transpose,
    TupletRatio, Voice,
};
use otofu_session::parts::played;
use otofu_text::form::{PartItem, instruments};
use otofu_text::{from_text, show};

fn chord(step: Step, alter: i8, octave: i8, value: NoteValue) -> Chord {
    Chord::single(Pitch::new(step, alter, octave), Duration::new(value))
}

fn note(step: Step, octave: i8, value: NoteValue) -> Event {
    Event::Chord(chord(step, 0, octave, value))
}

fn quarter(step: Step) -> Event {
    note(step, 4, NoteValue::Quarter)
}

fn rest(duration: Duration) -> Event {
    Event::Rest(Rest::new(duration))
}

fn measure(events: Vec<Event>) -> Measure {
    Measure {
        voices: vec![Voice { number: 1, events }],
        ..Measure::default()
    }
}

/// Parts of one staff each, their bars numbered from 1, with ids handed out so
/// that a test can name notes.
fn score(parts: Vec<Vec<Measure>>) -> Score {
    let mut score = Score::new();
    for (index, mut measures) in parts.into_iter().enumerate() {
        for (number, measure) in measures.iter_mut().enumerate() {
            measure.number = number as u32 + 1;
        }
        score.parts.push(Part {
            source_id: format!("P{}", index + 1),
            staves: vec![Staff::new(measures)],
            ..Part::default()
        });
    }
    score.assign_ids();
    score
}

fn chord_at(score: &mut Score, bar: usize, event: usize) -> &mut Chord {
    match &mut score.parts[0].staves[0].measures[bar].voices[0].events[event] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

/// The lines of `show` from the first bar line on.
fn bars(score: &Score) -> Vec<String> {
    let text = show(score, 0..score.measure_count(), &[]);
    let lines = text.lines().skip_while(|line| !line.starts_with("bar "));
    lines.map(str::to_owned).collect()
}

fn direction(kind: DirectionKind) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }
}

fn words(text: &str, italic: bool, bold: bool) -> Direction {
    direction(DirectionKind::Words {
        text: text.into(),
        italic,
        bold,
        size: None,
    })
}

#[test]
fn show_two_staves_and_voices() {
    let score = otofu_musicxml::parse_score(include_str!(
        "../../otofu-musicxml/tests/fixtures/piano_two_staves.musicxml"
    ))
    .expect("the fixture reads");
    let text = show(&score, 0..1, &[]);
    assert_eq!(
        text,
        "part P1 \"Piano\" clefs=treble,bass short=\"Pno.\"\n\
         bar 1 key=1b time=4/4 line=regular\n\
         P1.1: C5/2 B4\n\
         P1.1v2: G4/1\n\
         P1.2: r/2 Eb3\n"
    );
}

#[test]
fn show_triplets_and_graces() {
    let triplet = |step, start, stop| {
        let mut held = chord(step, 0, 4, NoteValue::Eighth);
        held.duration = held.duration.with_tuplet(TupletRatio::new(3, 2));
        (held.tuplet_start, held.tuplet_stop) = (start, stop);
        Event::Chord(held)
    };
    let mut graced = chord(Step::C, 0, 5, NoteValue::Quarter);
    let grace = |step, octave, value, slash| Grace {
        slash,
        ..Grace::single(Pitch::new(step, 0, octave), value)
    };
    graced.graces = vec![
        grace(Step::D, 5, NoteValue::ThirtySecond, false),
        grace(Step::F, 4, NoteValue::ThirtySecond, false),
        grace(Step::A, 4, NoteValue::Eighth, true),
    ];
    // Without a start or a stop, as some imports have them.
    let unmarked = |step| triplet(step, false, false);
    let score = score(vec![vec![
        measure(vec![
            triplet(Step::C, true, false),
            triplet(Step::D, false, false),
            triplet(Step::E, false, true),
            Event::Chord(graced),
            quarter(Step::D),
            rest(Duration::new(NoteValue::Quarter)),
        ]),
        measure(vec![
            unmarked(Step::C),
            unmarked(Step::D),
            unmarked(Step::E),
            unmarked(Step::F),
            unmarked(Step::G),
            unmarked(Step::A),
            note(Step::B, 4, NoteValue::Half),
        ]),
    ]]);
    assert_eq!(
        bars(&score),
        [
            "bar 1 key=C time=4/4",
            "P1: 3{C4/8 D4 E4} grace{D5/32 F4} slash{A4/8} C5/4 D4 r",
            "bar 2 line=regular",
            "P1: 3{C4/8 D4 E4} 3{F4 G4 A4} B4/2",
            "% P1 also has: a tuplet without number or bracket",
        ]
    );
}

#[test]
fn show_ties_and_slurs_over_a_barline() {
    let mut chorded = chord(Step::C, 0, 4, NoteValue::Half);
    chorded
        .notes
        .insert(0, Note::new(Pitch::new(Step::E, 0, 4)));
    let mut score = score(vec![vec![
        measure(vec![
            Event::Chord(chorded.clone()),
            quarter(Step::G),
            quarter(Step::A),
        ]),
        measure(vec![
            quarter(Step::A),
            quarter(Step::B),
            Event::Chord(chorded),
        ]),
        measure(vec![note(Step::C, 4, NoteValue::Whole)]),
    ]]);
    let note_of = |score: &mut Score, bar, event, step| {
        chord_at(score, bar, event)
            .notes
            .iter()
            .find(|note| note.pitch().is_some_and(|pitch| pitch.step == step))
            .expect("the note")
            .id
    };
    let tie = |score: &mut Score, from, to| {
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, from, to));
    };
    // A over the barline, one pitch of a chord, and every pitch of another.
    let from = note_of(&mut score, 0, 2, Step::A);
    let to = note_of(&mut score, 1, 0, Step::A);
    tie(&mut score, from, to);
    let from = note_of(&mut score, 1, 2, Step::C);
    let to = note_of(&mut score, 2, 0, Step::C);
    tie(&mut score, from, to);
    let (from, to) = (chord_at(&mut score, 0, 1).id, chord_at(&mut score, 1, 1).id);
    let inner = chord_at(&mut score, 0, 2).id;
    for (from, to) in [(from, to), (inner, to)] {
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Slur, from, to));
    }
    assert_eq!(
        bars(&score),
        [
            "bar 1 key=C time=4/4",
            "P1: [C4 E4]/2 G4/4( A4~(",
            "bar 2",
            "P1: A4/4 B4)) [C4~ E4]/2",
            "bar 3 line=regular",
            "P1: C4/1",
        ]
    );
    let text = show(&score, 1..2, &[]);
    assert!(
        text.ends_with("% in force: key=C time=4/4 P1=treble\nbar 2\nP1: A4/4 B4)) [C4~ E4]/2\n"),
        "{text}"
    );
}

#[test]
fn show_lyrics_and_chord_names() {
    let sung = |step, lyrics: &[(u8, &str, Syllabic, bool)]| {
        let mut held = chord(step, 0, 4, NoteValue::Quarter);
        held.lyrics = lyrics
            .iter()
            .map(|&(number, text, syllabic, extend)| Lyric {
                number,
                text: text.into(),
                syllabic,
                extend,
                align: LyricAlign::default(),
            })
            .collect();
        held
    };
    let harmony = |step, bass| {
        direction(DirectionKind::Harmony(Harmony {
            root: HarmonyNote { step, alter: 0 },
            kind: ChordKind::Major,
            text: None,
            bass: bass_of(bass),
            degrees: Vec::new(),
        }))
    };
    fn bass_of(step: Option<Step>) -> Option<HarmonyNote> {
        step.map(|step| HarmonyNote { step, alter: 0 })
    }
    let mut first = sung(
        Step::C,
        &[
            (1, "Twin", Syllabic::Begin, false),
            (2, "Ah", Syllabic::Single, true),
        ],
    );
    first.directions = vec![harmony(Step::C, None)];
    let mut third = sung(Step::G, &[(1, "twin kle_", Syllabic::Single, false)]);
    third.directions = vec![harmony(Step::C, Some(Step::E))];
    let score = score(vec![vec![
        measure(vec![
            Event::Chord(first),
            Event::Chord(sung(Step::C, &[(1, "kle,", Syllabic::End, false)])),
            Event::Chord(third),
            Event::Chord(sung(Step::G, &[])),
        ]),
        measure(vec![
            quarter(Step::A),
            rest(Duration::new(NoteValue::Quarter)),
            Event::Chord(sung(Step::G, &[(1, "-", Syllabic::Single, false)])),
            quarter(Step::F),
        ]),
    ]]);
    assert_eq!(
        bars(&score),
        [
            "bar 1 key=C time=4/4",
            "P1: C4/4 C4 G4 G4",
            "P1 lyrics: Twin- kle, twin~kle_ *",
            "P1 lyrics2: Ah _ _ _",
            "P1 chords: C@1 C/E@3",
            "bar 2 line=regular",
            "P1: A4/4 r G4 F4",
            "P1 lyrics: * \"-\" *",
            // Held over the barline, and no further than the rest.
            "P1 lyrics2: _ * *",
        ]
    );
}

#[test]
fn show_bar_items() {
    let mut first = chord(Step::C, 0, 4, NoteValue::Whole);
    first.directions = vec![
        words("Andante", false, true),
        direction(DirectionKind::Metronome {
            beat: NoteValue::Quarter,
            dots: 0,
            per_minute: "84".into(),
            parentheses: false,
        }),
        direction(DirectionKind::Rehearsal {
            text: "A".into(),
            enclosure: otofu_model::Enclosure::Rectangle,
        }),
        direction(DirectionKind::Segno),
    ];
    let mut pickup = measure(vec![quarter(Step::G)]);
    pickup.attributes.time = Some(TimeSignature::new(3, 4));
    pickup.attributes.key = Some(otofu_model::Key::Fifths(2));
    let mut opening = measure(vec![Event::Chord(first)]);
    opening.attributes.time = Some(TimeSignature::new(4, 4));
    opening.left_barline = Some(Barline::RepeatStart);
    let mut ending = measure(vec![rest(Duration::Measure)]);
    ending.ending_start = Some(vec![1, 2]);
    let mut closing = measure(vec![rest(Duration::Measure)]);
    closing.ending_stop = Some(otofu_model::EndingStop::Hooked);
    closing.right_barline = Barline::RepeatEnd;
    closing.repeat_times = Some(3);
    let mut to_coda = chord(Step::C, 0, 4, NoteValue::Half);
    to_coda.directions = vec![words("rit.", true, false)];
    to_coda.directions[0].placement = Some(otofu_model::Placement::Above);
    let mut fine = chord(Step::C, 0, 4, NoteValue::Half);
    fine.directions = vec![words("D.C. al Fine", false, true)];
    let mut last = measure(vec![Event::Chord(to_coda), Event::Chord(fine)]);
    last.right_barline = Barline::Final;
    let mut score = score(vec![vec![pickup, opening, ending, closing, last]]);
    score.parts[0].staves[0].measures[0].number = 0;
    for (index, measure) in score.parts[0].staves[0].measures.iter_mut().enumerate() {
        measure.number = index as u32;
    }
    assert_eq!(
        bars(&score),
        [
            "bar 0 short key=2# time=3/4",
            "P1: G4/4",
            "bar 1 time=4/4 tempo=\"Andante\" metronome=4:84 rehearsal=\"A\" repeat=start \
             sign=segno",
            "P1: C4/1",
            "bar 2 ending=1,2",
            "P1: r/bar",
            "bar 3 repeat=end times=3 ending=1,2",
            "P1: r/bar",
            "bar 4 tempo-change=\"rit.\" line=final sign@3=dc-fine",
            "P1: C4/2 C4",
        ]
    );
}

#[test]
fn show_key_of_a_transposing_part_is_concert() {
    let keyed = |fifths, step| {
        let mut held = measure(vec![note(step, 4, NoteValue::Whole)]);
        held.attributes.key = Some(otofu_model::Key::Fifths(fifths));
        held
    };
    // A clarinet in B flat above an oboe, in concert G major.
    let mut score = score(vec![vec![keyed(3, Step::A)], vec![keyed(1, Step::G)]]);
    score.parts[0].transpose = Some(Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    });
    let text = show(&score, 0..1, &[]);
    assert_eq!(
        text,
        "part P1 clefs=treble sounds=-M2\n\
         part P2 clefs=treble\n\
         bar 1 key=1# time=4/4 line=regular\n\
         P1: A4/1\n\
         P2: G4/1\n"
    );

    // A staff with a signature the concert key does not give is named.
    score.parts[0].staves[0].measures[0].attributes.key = Some(otofu_model::Key::Fifths(0));
    let text = show(&score, 0..1, &[score.parts[0].id]);
    assert!(
        text.ends_with("P1: A4/1\n% P1 also has: a key signature of its own\n"),
        "{text}"
    );
    assert!(!text.contains("P2"), "{text}");
}

#[test]
fn show_names_what_it_cannot_write() {
    let mut cue = chord(Step::C, 0, 4, NoteValue::Quarter);
    cue.cue = true;
    let mut drum = chord(Step::C, 0, 4, NoteValue::Quarter);
    drum.notes = vec![Note::placed(NotePlacement::Unpitched {
        display: None,
        sound: Some(38),
    })];
    drum.directions = vec![direction(DirectionKind::Dynamic("f".into()))];
    let mut quarter_tone = chord(Step::C, 0, 4, NoteValue::Quarter);
    quarter_tone.notes[0] = Note::new(Pitch::altered(Step::C, 1, 4));
    let mut score = score(vec![vec![
        measure(vec![
            Event::Chord(cue),
            Event::Chord(drum),
            Event::Chord(quarter_tone),
            quarter(Step::C),
        ]),
        measure(vec![note(Step::D, 4, NoteValue::Whole)]),
    ]]);
    let from = chord_at(&mut score, 0, 3).notes[0].id;
    let to = chord_at(&mut score, 1, 0).notes[0].id;
    let line = otofu_model::GlissandoLine::Wavy;
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Glissando { line }, from, to));
    assert_eq!(
        bars(&score),
        [
            "bar 1 key=C time=4/4",
            "P1: C4/4 x/4!f Cq#4 C4",
            "% P1 also has: a glissando, cue notes, drum notes",
            "bar 2 line=regular",
            "P1: D4/1",
        ]
    );
}

#[test]
fn show_names_a_dashed_slur() {
    let mut score = score(vec![vec![measure(vec![
        quarter(Step::C),
        quarter(Step::D),
        quarter(Step::E),
        quarter(Step::F),
    ])]]);
    let from = chord_at(&mut score, 0, 0).id;
    let to = chord_at(&mut score, 0, 1).id;
    let slur = Spanner::new(SpannerKind::Slur, from, to);
    score.parts[0].spanners.push(Spanner {
        dashed: true,
        ..slur
    });
    assert_eq!(
        bars(&score),
        [
            "bar 1 key=C time=4/4 line=regular",
            "P1: C4/4( D4) E4 F4",
            "% P1 also has: a dashed slur",
        ]
    );
}

#[test]
fn show_repeated_numbers_by_position() {
    let mut score = score(vec![vec![
        measure(vec![note(Step::C, 4, NoteValue::Whole)]),
        measure(vec![note(Step::D, 4, NoteValue::Whole)]),
        measure(vec![note(Step::E, 4, NoteValue::Whole)]),
    ]]);
    score.parts[0].staves[0].measures[2].number = 1;
    assert_eq!(
        bars(&score),
        [
            "bar #1 key=C time=4/4",
            "P1: C4/1",
            "bar 2",
            "P1: D4/1",
            "bar #3 line=regular",
            "P1: E4/1",
        ]
    );
}

#[test]
fn show_hairpins_and_clefs() {
    let mark = |kind, sixteenths: i64| Direction {
        offset: Beats::new(sixteenths, 64),
        ..direction(kind)
    };
    let open = |shape| DirectionKind::HairpinStart { number: 1, shape };
    let close = DirectionKind::HairpinStop { number: 1 };

    // From a little before the second note to a little short of the bar's end.
    let mut first = chord(Step::C, 0, 4, NoteValue::Quarter);
    first.directions = vec![mark(open(Hairpin::Crescendo), 15)];
    let mut last = chord(Step::C, 0, 4, NoteValue::Quarter);
    last.directions = vec![mark(close.clone(), 15)];
    // Over one whole note, and swelling within it.
    let mut whole = chord(Step::C, 0, 4, NoteValue::Whole);
    whole.directions = vec![mark(open(Hairpin::Diminuendo), 0), mark(close.clone(), 64)];
    let mut swell = chord(Step::C, 0, 4, NoteValue::Whole);
    swell.directions = vec![mark(open(Hairpin::Crescendo), 0), mark(close, 32)];
    swell.clef_change = Some(Clef::BASS);
    let score = score(vec![vec![
        measure(vec![
            Event::Chord(first),
            quarter(Step::C),
            quarter(Step::C),
            Event::Chord(last),
        ]),
        measure(vec![Event::Chord(whole)]),
        measure(vec![Event::Chord(swell)]),
    ]]);
    assert_eq!(
        bars(&score),
        [
            "bar 1 key=C time=4/4",
            "P1: C4/4 C4!cresc C4 C4!cresc-end=after",
            "bar 2",
            "P1: C4/1!dim!dim-end",
            "bar 3 line=regular",
            "P1: clef=bass C4/1",
            "% P1 also has: a line within one note",
        ]
    );
}

#[test]
fn show_writes_a_rest_of_no_value_as_a_rest() {
    let sixteenths = |count| Duration::Exact(Beats::new(count, 16));
    let mut drum = chord(Step::C, 0, 4, NoteValue::Quarter);
    drum.duration = sixteenths(5);
    let score = score(vec![vec![measure(vec![
        rest(sixteenths(10)),
        Event::Rest(Rest::spacer(sixteenths(1))),
        Event::Chord(drum),
    ])]]);
    assert_eq!(
        bars(&score),
        [
            "bar 1 key=C time=4/4 line=regular",
            "P1: r/5/8 s/16 x/5/16",
            "% P1 also has: a length without a written value",
        ]
    );
}

#[test]
fn show_writes_technique_words_and_positions_with_their_note() {
    let mut first = chord(Step::C, 0, 4, NoteValue::Half);
    first.directions = vec![words("pizz.", true, false)];
    first.directions[0].placement = Some(otofu_model::Placement::Above);
    let mut second = chord(Step::C, 0, 4, NoteValue::Half);
    second.directions = vec![words("VII", false, true)];
    let score = score(vec![vec![measure(vec![
        Event::Chord(first),
        Event::Chord(second),
    ])]]);

    let lines = bars(&score);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(!lines[0].contains("tempo"), "{lines:?}");
    assert!(
        lines[1].contains("pizz.") && lines[1].contains("VII"),
        "{lines:?}"
    );
}

/// The score of the script `show` writes, which shows the same when asked.
fn shown_and_built(score: &Score) -> (String, Score) {
    let text = show(score, 0..score.measure_count(), &[]);
    let built = from_text(&text).unwrap_or_else(|findings| panic!("{findings:?}\n{text}"));
    assert_eq!(show(&built, 0..built.measure_count(), &[]), text);
    (text, built)
}

/// The instrument, sound of the notes and names of each part.
fn played_by(score: &Score) -> Vec<String> {
    (0..score.parts.len())
        .map(|at| {
            let part = &score.parts[at];
            format!(
                "{:?} {:?} {:?} {:?}",
                played(score, at),
                part.transpose,
                part.name,
                part.abbreviation
            )
        })
        .collect()
}

#[test]
fn instrument_item_round_trips() {
    // A part called Melody, one in concert pitch of an instrument that
    // transposes, one without any name, and a choir's bass, which its name alone
    // would make the string bass.
    let mut held = from_text(
        "part M \"Melody\" short=\"\"\npart C \"Solo\" short=\"S.\"\npart N\n\
         part B \"Bass\" clefs=bass\nbar 1\nM: C5/1\nC: C5/1\nN: C5/1\nB: C3/1\n",
    )
    .expect("sound");
    for (part, instrument) in [
        (0, Instrument::Flute),
        (1, Instrument::ClarinetBFlat),
        (2, Instrument::Violin),
        (3, Instrument::Bass),
    ] {
        held.parts[part].instrument = Some(instrument);
    }
    let (text, built) = shown_and_built(&held);
    for line in [
        "part M \"Melody\" clefs=treble short=\"\" instrument=\"Flute\"",
        "part C \"Solo\" clefs=treble short=\"S.\" sounds=+P1 instrument=\"Clarinet in Bb\"",
        "part N \"\" clefs=treble short=\"\" instrument=\"Violin\"",
        "part B \"Bass\" clefs=bass short=\"\" instrument=\"Bass\"",
    ] {
        assert!(text.contains(&format!("{line}\n")), "{line}\n{text}");
    }
    assert_eq!(played_by(&built), played_by(&held));

    // Each instrument is read back from what `show` writes of it.
    for instrument in instruments() {
        let written = PartItem::Instrument(instrument).to_string();
        let built = from_text(&format!("part P \"Melody\" {written}\nbar 1\n")).expect(&written);
        assert_eq!(built.parts[0].instrument, Some(instrument), "{written}");
        let (text, again) = shown_and_built(&built);
        assert!(text.contains(&written), "{written}\n{text}");
        assert_eq!(played_by(&again), played_by(&built), "{written}");
    }
}

#[test]
fn instrument_item_is_left_out_where_the_name_says_it() {
    let built = from_text(
        "part F instrument=Flute\npart C instrument=\"Clarinet in Bb\"\n\
         part P instrument=Piano\npart V \"Violin II\" instrument=Violin\n\
         part D instrument=\"Drum Set\"\nbar 1\n",
    )
    .expect("sound");
    let (text, again) = shown_and_built(&built);
    assert!(!text.contains("instrument="), "{text}");
    assert_eq!(played_by(&again), played_by(&built));
}

#[test]
fn a_bracket_over_singers_has_no_bar_lines_through() {
    let choir = "part S instrument=Soprano\npart A instrument=Alto\n\
                 part V instrument=Violin\npart C instrument=Cello\n\
                 group bracket S-A\ngroup bracket V-C\nbar 1\n";
    let built = from_text(choir).expect("sound");
    let through: Vec<bool> = built.groups.iter().map(|group| group.barline).collect();
    assert_eq!(through, [false, true]);
    let (_, again) = shown_and_built(&built);
    assert_eq!(again.groups.len(), 2);
    assert!(!again.groups[0].barline);
}

/// What a measure states where `instrument` takes the part.
fn switch_to(instrument: Instrument) -> Option<InstrumentSwitch> {
    Some(InstrumentSwitch {
        instrument: Some(instrument),
        transpose: instrument.row().transpose,
        short: None,
    })
}

#[test]
fn switch_is_named_in_a_comment() {
    let bar = || measure(vec![rest(Duration::new(NoteValue::Whole))]);
    let mut score = score(vec![vec![bar(), bar(), bar(), bar()]]);
    let measures = &mut score.parts[0].staves[0].measures;
    // A transposition that no interval names cannot be stated by a line, which
    // an instrument of drums can.
    measures[1].attributes.switch = switch_to(Instrument::DrumSet);
    measures[3].attributes.switch = Some(InstrumentSwitch {
        transpose: Some(Transpose {
            chromatic: 4,
            diatonic: 0,
            octave_change: 0,
        }),
        ..InstrumentSwitch::default()
    });

    let text = show(&score, 0..4, &[]);
    assert!(text.contains("P1 instrument: \"Drum Set\""), "{text}");
    let named: Vec<bool> = text
        .split("\nbar ")
        .skip(1)
        .map(|bar| bar.contains("% P1 also has: a change of instrument"))
        .collect();
    assert_eq!(named, [false, false, false, true], "{text}");
}

/// A clarinet in B flat that takes the one in A in the second of three bars,
/// writing `before` and `after` as its keys.
fn clarinet(before: i8, after: Option<i8>) -> Vec<Measure> {
    let bar = || measure(vec![rest(Duration::new(NoteValue::Whole))]);
    let mut measures = vec![bar(), bar(), bar()];
    measures[0].attributes.key = Some(Key::Fifths(before));
    measures[1].attributes.switch = switch_to(Instrument::ClarinetA);
    measures[1].attributes.key = after.map(Key::Fifths);
    measures
}

/// The `key=` items and the staves said to have a key of their own, with the
/// bar each is in.
fn keys_said(score: &Score) -> Vec<String> {
    let text = show(score, 0..score.measure_count(), &[]);
    let mut said = Vec::new();
    let mut bar = "";
    for line in text.lines() {
        if let Some(head) = line.strip_prefix("bar ") {
            let (number, items) = head.split_once(' ').unwrap_or((head, ""));
            bar = number;
            let keys = items.split(' ').filter(|item| item.starts_with("key="));
            said.extend(keys.map(|key| format!("{bar} {key}")));
        } else if line.contains("a key signature of its own") {
            said.push(format!("{bar} {line}"));
        }
    }
    said
}

#[test]
fn switch_key_is_not_a_key_of_its_own() {
    let bar = || measure(vec![rest(Duration::new(NoteValue::Whole))]);
    let with_a_flute = |after: Option<i8>| {
        let mut held = score(vec![vec![bar(), bar(), bar()], clarinet(2, after)]);
        held.parts[1].transpose = Instrument::ClarinetBFlat.row().transpose;
        held
    };
    assert_eq!(keys_said(&with_a_flute(Some(-3))), ["1 key=C"]);
    // Left as it was, the key sounds a semitone lower on the other clarinet,
    // which is a key of its own.
    assert_eq!(
        keys_said(&with_a_flute(None)),
        ["1 key=C", "2 % P2 also has: a key signature of its own"]
    );

    // Alone, the clarinet tells the concert key itself. It writes D flat major
    // as E flat in B flat and as E in A, which reads as C sharp.
    let mut alone = score(vec![clarinet(-3, Some(4))]);
    alone.parts[0].transpose = Instrument::ClarinetBFlat.row().transpose;
    assert_eq!(keys_said(&alone), ["1 key=5b"]);
}

#[test]
fn switch_line_says_its_clef_where_it_differs() {
    let script = |second: &str, third: &str| {
        format!(
            "part P1 \"Flute\" clefs=treble\nbar 1 key=C time=4/4\nP1: C5/1\nbar 2\n\
             P1 instrument: \"Cello\"\n{second}\nbar 3 line=final\nP1 instrument: \"Flute\"\n{third}\n"
        )
    };
    // Each instrument comes with its own clef, so none is written.
    let text = script("P1: C3/1", "P1: C5/1");
    let score = from_text(&text).expect(&text);
    assert_eq!(show(&score, 0..3, &[]), text);
    let clefs: Vec<Option<Clef>> = score.parts[0].staves[0]
        .measures
        .iter()
        .map(|measure| measure.attributes.clef)
        .collect();
    assert_eq!(
        clefs,
        [Some(Clef::TREBLE), Some(Clef::BASS), Some(Clef::TREBLE)]
    );

    // Another one is, also where it is the clef of the bar before.
    for text in [
        script("P1: clef=treble C4/1", "P1: C5/1"),
        script("P1: clef=tenor C4/1", "P1: clef=bass C3/1"),
    ] {
        let score = from_text(&text).expect(&text);
        assert_eq!(show(&score, 0..3, &[]), text);
    }
}

#[test]
fn a_staff_left_in_the_open_key_after_drums_is_named() {
    let bar = || measure(vec![rest(Duration::new(NoteValue::Whole))]);
    let keyed = || {
        let mut measures = vec![bar(), bar(), bar()];
        measures[0].attributes.key = Some(Key::Fifths(4));
        measures
    };
    // As a file may have it: the upper part is of drums in its second bar,
    // and states no key after them.
    let mut held = score(vec![keyed(), keyed()]);
    let upper = &mut held.parts[0].staves[0].measures;
    upper[1].attributes.clef = Some(Clef::PERCUSSION);
    upper[1].attributes.key = Some(Key::Fifths(0));
    upper[1].attributes.key_hidden = true;
    upper[2].attributes.clef = Some(Clef::TREBLE);

    assert_eq!(
        keys_said(&held),
        ["1 key=4#", "3 % P1 also has: a key signature of its own"]
    );
}

#[test]
fn the_key_is_told_by_a_staff_pitched_in_the_bar() {
    // Drums above a cello that is of drums in the third and fourth bars.
    let script = "part D \"Drum Set\" clefs=percussion\npart C \"Cello\" clefs=bass\n\
                  bar 1 key=1b time=4/4\nbar 2 key=1#\nbar 3\n\
                  C instrument: \"Percussion\"\nbar 4\nbar 5\nC instrument: \"Cello\"\n\
                  bar 6\nD instrument: \"Piano\"\n";
    let held = from_text(script).expect("sound");
    assert_eq!(keys_said(&held), ["1 key=1b", "2 key=1#"]);
    // And the cello reads in it after its drums.
    let keys: Vec<Option<Key>> = held.parts[1].staves[0]
        .measures
        .iter()
        .map(|measure| measure.attributes.key.clone())
        .collect();
    assert_eq!(keys[4], Some(Key::Fifths(1)));
}

#[test]
fn quarter_token_without_a_printed_sign_is_shown_in_the_scores_form() {
    // In bar 2 the second note prints none, as the bar says it; so does the
    // note the tie leads to. Each is written with the token the text does not
    // give it.
    let line = |form: &str, other: &str| {
        let script = format!(
            "part P1\nbar 1 time=2/4\nP1: C{form}5/4 D{form}5~\nbar 2 line=final\n\
             P1: D{other}5/4 C{form}5\nbar 3\nP1: E{form}5/4 E{other}5\n"
        );
        let score = from_text(&script).expect("sound");
        bars(&score)
            .into_iter()
            .filter(|line| line.starts_with("P1"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        line("n^", "q#"),
        ["P1: Cn^5/4 Dn^5~", "P1: Dn^5/4 Cn^5", "P1: En^5/4 En^5"]
    );
    assert_eq!(
        line("q#", "n^"),
        ["P1: Cq#5/4 Dq#5~", "P1: Dq#5/4 Cq#5", "P1: Eq#5/4 Eq#5"]
    );

    // Where the page prints both, the default form.
    let both = from_text("part P1\nbar 1 time=4/4\nP1: Cq#5/4 Dn^5 Cn^5 Dn^5\n").expect("sound");
    assert_eq!(bars(&both)[1], "P1: Cq#5/4 Dn^5 Cq#5 Dq#5");
}

#[test]
fn playing_marks_are_shown_in_the_order_the_document_holds() {
    let mut marked = chord(Step::C, 0, 5, NoteValue::Half);
    marked.articulations = vec![
        Articulation::TripleTongue,
        Articulation::Staccato,
        Articulation::Harmonic,
        Articulation::HalfStopped,
    ];
    // A cue note keeps its marks, though the form cannot say it is small.
    let mut cue = chord(Step::D, 0, 5, NoteValue::Half);
    cue.cue = true;
    cue.articulations = vec![
        Articulation::Open,
        Articulation::BreathMark(BreathShape::Tick),
    ];
    let score = score(vec![vec![measure(vec![
        Event::Chord(marked),
        Event::Chord(cue),
    ])]]);
    assert_eq!(
        bars(&score),
        [
            "bar 1 key=C time=4/4 line=regular",
            "P1: C5/2!triple-tongue!staccato!harmonic!half-muted D5!open",
            "% P1 also has: a breath mark of another shape, cue notes",
        ]
    );
}

#[test]
fn show_names_the_slash_styles() {
    let styled = |style| Measure {
        style: Some(style),
        ..measure(vec![note(Step::C, 4, NoteValue::Whole)])
    };
    let score = score(vec![vec![
        styled(BarStyle::Slashes),
        styled(BarStyle::Rhythm),
    ]]);
    assert_eq!(
        bars(&score),
        [
            "bar 1 key=C time=4/4",
            "P1: C4/1",
            "% P1 also has: slash notation",
            "bar 2 line=regular",
            "P1: C4/1",
            "% P1 also has: rhythmic notation",
        ]
    );
}
